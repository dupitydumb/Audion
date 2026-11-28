// Network commands for CORS-free HTTP requests
// These commands allow the frontend/plugins to make HTTP requests through the Rust backend,
// bypassing browser CORS restrictions.

use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr, ToSocketAddrs};
use std::time::Duration;

const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_RESPONSE_BYTES: usize = 50 * 1024 * 1024; // 50 MB
const MAX_REDIRECTS: usize = 10;

/// Returns true if an IP address is loopback, private, link-local, unspecified,
/// multicast, broadcast, CGNAT, or IPv4-mapped to any of those.
fn is_blocked_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let octets = v4.octets();
            let is_cgnat = octets[0] == 100 && (octets[1] & 0b1100_0000) == 64;
            v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || v4.is_unspecified()
                || v4.is_multicast()
                || v4.is_broadcast()
                || is_cgnat
        }
        IpAddr::V6(v6) => {
            if let Some(mapped_v4) = v6.to_ipv4_mapped() {
                return is_blocked_ip(IpAddr::V4(mapped_v4));
            }
            let seg0 = v6.segments()[0];
            let is_unique_local = (seg0 & 0xfe00) == 0xfc00;
            let is_link_local = (seg0 & 0xffc0) == 0xfe80;
            v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || is_unique_local
                || is_link_local
        }
    }
}

fn validate_scheme_and_host(url: &reqwest::Url) -> Result<(String, u16), String> {
    match url.scheme() {
        "http" | "https" => {}
        other => return Err(format!("Unsupported URL scheme: {}", other)),
    }

    let host = url
        .host_str()
        .ok_or_else(|| "URL is missing a host".to_string())?
        .to_string();

    let port = url
        .port_or_known_default()
        .ok_or_else(|| "URL is missing a valid port".to_string())?;

    Ok((host, port))
}

fn validate_url_sync(url: &reqwest::Url) -> Result<(), String> {
    let (host, port) = validate_scheme_and_host(url)?;

    // Check IP literals directly (strip brackets for IPv6)
    let bare_host = host.trim_start_matches('[').trim_end_matches(']');
    if let Ok(ip) = bare_host.parse::<IpAddr>() {
        if is_blocked_ip(ip) {
            return Err(format!("Blocked IP address: {}", ip));
        }
        return Ok(());
    }

    let addrs: Vec<SocketAddr> = (host.as_str(), port)
        .to_socket_addrs()
        .map_err(|e| format!("DNS resolution failed for {}: {}", host, e))?
        .collect();

    if addrs.is_empty() {
        return Err(format!("No addresses resolved for {}", host));
    }

    for addr in &addrs {
        if is_blocked_ip(addr.ip()) {
            return Err(format!(
                "Blocked resolved IP address {} for host {}",
                addr.ip(),
                host
            ));
        }
    }

    Ok(())
}

async fn validate_url_and_resolve(url: &reqwest::Url) -> Result<(String, Vec<SocketAddr>), String> {
    let (host, port) = validate_scheme_and_host(url)?;

    let bare_host = host.trim_start_matches('[').trim_end_matches(']');
    if let Ok(ip) = bare_host.parse::<IpAddr>() {
        if is_blocked_ip(ip) {
            return Err(format!("Blocked IP address: {}", ip));
        }
        return Ok((host, vec![SocketAddr::new(ip, port)]));
    }

    let addrs: Vec<SocketAddr> = tokio::net::lookup_host((host.as_str(), port))
        .await
        .map_err(|e| format!("DNS resolution failed for {}: {}", host, e))?
        .collect();

    if addrs.is_empty() {
        return Err(format!("No addresses resolved for {}", host));
    }

    for addr in &addrs {
        if is_blocked_ip(addr.ip()) {
            return Err(format!(
                "Blocked resolved IP address {} for host {}",
                addr.ip(),
                host
            ));
        }
    }

    Ok((host, addrs))
}

async fn build_safe_client(url_str: &str) -> Result<(reqwest::Client, reqwest::Url), String> {
    let url = reqwest::Url::parse(url_str)
        .map_err(|e| format!("Invalid URL: {}", e))?;

    let (host, resolved_addrs) = validate_url_and_resolve(&url).await?;

    let redirect_policy = reqwest::redirect::Policy::custom(|attempt| {
        if attempt.previous().len() >= MAX_REDIRECTS {
            return attempt.error("Too many redirects");
        }
        if let Err(reason) = validate_url_sync(attempt.url()) {
            return attempt.error(reason);
        }
        attempt.follow()
    });

    let mut builder = reqwest::Client::builder()
        .connect_timeout(CONNECT_TIMEOUT)
        .timeout(REQUEST_TIMEOUT)
        .redirect(redirect_policy);

    // Pin initial DNS resolution to the validated addresses to prevent DNS rebinding
    if !resolved_addrs.is_empty() {
        let bare_host = host.trim_start_matches('[').trim_end_matches(']');
        if bare_host.parse::<IpAddr>().is_err() {
            builder = builder.resolve_to_addrs(&host, &resolved_addrs);
        }
    }

    let client = builder
        .build()
        .map_err(|e| format!("Failed to build HTTP client: {}", e))?;

    Ok((client, url))
}

async fn read_body_limited(mut response: reqwest::Response) -> Result<Vec<u8>, String> {
    if let Some(len) = response.content_length() {
        if len > MAX_RESPONSE_BYTES as u64 {
            return Err(format!(
                "Response body too large ({} bytes, max {} MB)",
                len,
                MAX_RESPONSE_BYTES / (1024 * 1024)
            ));
        }
    }

    let mut buf = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|e| format!("Failed to read response body: {}", e))?
    {
        if buf.len() + chunk.len() > MAX_RESPONSE_BYTES {
            return Err(format!(
                "Response body exceeds {} MB limit",
                MAX_RESPONSE_BYTES / (1024 * 1024)
            ));
        }
        buf.extend_from_slice(&chunk);
    }

    Ok(buf)
}

// represents one field in a multipart/form-data body
// Text fields: set value, leave filename/content_type/data_base64 as None
// File fields: set filename, content_type, and data_base64 (base64-encoded bytes)
#[derive(Debug, Deserialize)]
pub struct FormPart {
    pub name: String,
    // for text parts
    pub value: Option<String>,
    // for file/blob parts
    pub filename: Option<String>,
    pub content_type: Option<String>,
    pub data_base64: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct ProxyFetchRequest {
    pub url: String,
    pub method: Option<String>,
    pub headers: Option<HashMap<String, String>>,
    pub body: Option<String>,
    pub form_data: Option<Vec<FormPart>>, // multipart/form-data parts
}

#[derive(Debug, Serialize)]
pub struct ProxyFetchResponse {
    pub status: u16,
    pub headers: HashMap<String, String>,
    pub body: String,
}

/// Proxy fetch command - makes HTTP requests from the Rust backend to bypass CORS
#[tauri::command]
pub async fn proxy_fetch(request: ProxyFetchRequest) -> Result<ProxyFetchResponse, String> {
    let (client, parsed_url) = build_safe_client(&request.url).await?;

    let method = request.method.unwrap_or_else(|| "GET".to_string());
    let method = method
        .parse::<reqwest::Method>()
        .map_err(|e| format!("Invalid HTTP method: {}", e))?;

    let mut req_builder = client.request(method, parsed_url);

    // Build a HeaderMap so custom headers override defaults
    // do not set Content-Type here when sending multipart as reqwest sets it
    // automatically with the correct boundary after .multipart is called
    let mut header_map = HeaderMap::new();
    header_map.insert("User-Agent",      HeaderValue::from_static("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36"));
    header_map.insert("Accept",          HeaderValue::from_static("application/json, text/plain, */*"));
    header_map.insert("Accept-Language", HeaderValue::from_static("en-US,en;q=0.9"));
    header_map.insert("Cache-Control",   HeaderValue::from_static("no-cache"));

    // Custom headers override defaults (replaces existing keys)
    if let Some(headers) = request.headers {
        for (key, value) in headers {
            // skip Content-Type when multipart is present as reqwest owns that header
            if request.form_data.is_some() {
                let lower = key.to_lowercase();
                if lower == "content-type" {
                    continue;
                }
            }
            if let (Ok(name), Ok(val)) = (
                HeaderName::from_bytes(key.as_bytes()),
                HeaderValue::from_str(&value),
            ) {
                header_map.insert(name, val);
            }
        }
    }

    req_builder = req_builder.headers(header_map);

    // multipart body takes priority over plain string body
    if let Some(parts) = request.form_data {
        use base64::{engine::general_purpose::STANDARD, Engine};

        let mut form = reqwest::multipart::Form::new();

        for part in parts {
            if let Some(data_b64) = part.data_base64 {
                // File/blob part
                let bytes = STANDARD
                    .decode(&data_b64)
                    .map_err(|e| format!("Invalid base64 in form part '{}': {}", part.name, e))?;

                let mut mp = reqwest::multipart::Part::bytes(bytes);

                if let Some(filename) = part.filename {
                    mp = mp.file_name(filename);
                }
                if let Some(ct) = part.content_type {
                    mp = mp.mime_str(&ct)
                        .map_err(|e| format!("Invalid MIME type in part '{}': {}", part.name, e))?;
                }

                form = form.part(part.name, mp);
            } else if let Some(value) = part.value {
                // plain text part
                form = form.text(part.name, value);
            }
            // if neither value nor data_base64 is set, skip the part
        }

        req_builder = req_builder.multipart(form);
    } else if let Some(body) = request.body {
        req_builder = req_builder.body(body);
    }

    let response = req_builder
        .send()
        .await
        .map_err(|e| format!("Request failed: {}", e))?;

    let status = response.status().as_u16();

    // Collect response headers
    let mut headers = HashMap::new();
    for (key, value) in response.headers() {
        if let Ok(v) = value.to_str() {
            headers.insert(key.to_string(), v.to_string());
        }
    }

    let bytes = read_body_limited(response).await?;
    let body = String::from_utf8_lossy(&bytes).into_owned();

    Ok(ProxyFetchResponse {
        status,
        headers,
        body,
    })
}

#[tauri::command]
pub async fn proxy_fetch_bytes(url: String) -> Result<String, String> {
    use base64::{engine::general_purpose::STANDARD, Engine};

    let (client, parsed_url) = build_safe_client(&url).await?;
    let response = client
        .get(parsed_url)
        .header("User-Agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36")
        .send()
        .await
        .map_err(|e| format!("Request failed: {}", e))?;

    if !response.status().is_success() {
        return Err(format!("HTTP error: {}", response.status()));
    }

    let bytes = read_body_limited(response).await?;

    Ok(STANDARD.encode(bytes))
}
