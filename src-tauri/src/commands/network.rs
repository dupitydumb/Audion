// Network commands for CORS-free HTTP requests
// These commands allow the frontend/plugins to make HTTP requests through the Rust backend,
// bypassing browser CORS restrictions.

use reqwest::header::{HeaderMap, HeaderName, HeaderValue, AUTHORIZATION, COOKIE, PROXY_AUTHORIZATION};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::time::Duration;

const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_RESPONSE_BYTES: usize = 50 * 1024 * 1024; // 50 MB
const MAX_REDIRECTS: usize = 10;

/// Returns true if an IP address is loopback, private, link-local, unspecified,
/// multicast, broadcast, CGNAT, reserved/benchmark/documentation, or an IPv6
/// transition address (IPv4-mapped, ::/96, NAT64, 6to4, Teredo) wrapping a blocked IPv4.
fn is_blocked_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let octets = v4.octets();
            let is_cgnat = octets[0] == 100 && (octets[1] & 0b1100_0000) == 64;
            let is_reserved_240 = octets[0] >= 240; // 240.0.0.0/4 (includes broadcast)
            v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || v4.is_unspecified()
                || v4.is_multicast()
                || v4.is_broadcast()
                || is_cgnat
                || is_reserved_240
        }
        IpAddr::V6(v6) => {
            if v6.is_loopback() || v6.is_unspecified() || v6.is_multicast() {
                return true;
            }
            let segs = v6.segments();
            // ::/96 (deprecated IPv4-compatible) and ::ffff:0:0/96 (IPv4-mapped)
            let is_v4_compat = segs[0] == 0
                && segs[1] == 0
                && segs[2] == 0
                && segs[3] == 0
                && segs[4] == 0
                && segs[5] == 0;
            if is_v4_compat {
                return true;
            }
            if let Some(v4) = v6.to_ipv4() {
                return is_blocked_ip(IpAddr::V4(v4));
            }
            if let Some(mapped_v4) = v6.to_ipv4_mapped() {
                return is_blocked_ip(IpAddr::V4(mapped_v4));
            }
            // NAT64: 64:ff9b::/96 and 64:ff9b:1::/48
            let is_nat64_well_known = segs[0] == 0x0064
                && segs[1] == 0xff9b
                && segs[2] == 0
                && segs[3] == 0
                && segs[4] == 0
                && segs[5] == 0;
            let is_nat64_local = segs[0] == 0x0064 && segs[1] == 0xff9b && segs[2] == 0x0001;
            // 6to4: 2002::/16
            let is_6to4 = segs[0] == 0x2002;
            // Teredo: 2001::/32
            let is_teredo = segs[0] == 0x2001 && segs[1] == 0x0000;
            let is_unique_local = (segs[0] & 0xfe00) == 0xfc00;
            let is_link_local = (segs[0] & 0xffc0) == 0xfe80;
            is_nat64_well_known
                || is_nat64_local
                || is_6to4
                || is_teredo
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

async fn build_hop_client(url: &reqwest::Url) -> Result<reqwest::Client, String> {
    let (host, resolved_addrs) = validate_url_and_resolve(url).await?;

    let mut builder = reqwest::Client::builder()
        .connect_timeout(CONNECT_TIMEOUT)
        .timeout(REQUEST_TIMEOUT)
        // Disable automatic redirects so every hop is re-validated and DNS-pinned manually.
        .redirect(reqwest::redirect::Policy::none());

    // Pin DNS resolution to the validated addresses for this hop to prevent DNS rebinding
    if !resolved_addrs.is_empty() {
        let bare_host = host.trim_start_matches('[').trim_end_matches(']');
        if bare_host.parse::<IpAddr>().is_err() {
            builder = builder.resolve_to_addrs(&host, &resolved_addrs);
        }
    }

    builder
        .build()
        .map_err(|e| format!("Failed to build HTTP client: {}", e))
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

fn build_multipart_form(parts: &[FormPart]) -> Result<reqwest::multipart::Form, String> {
    use base64::{engine::general_purpose::STANDARD, Engine};

    let mut form = reqwest::multipart::Form::new();
    for part in parts {
        if let Some(data_b64) = &part.data_base64 {
            let bytes = STANDARD
                .decode(data_b64)
                .map_err(|e| format!("Invalid base64 in form part '{}': {}", part.name, e))?;

            let mut mp = reqwest::multipart::Part::bytes(bytes);
            if let Some(filename) = &part.filename {
                mp = mp.file_name(filename.clone());
            }
            if let Some(ct) = &part.content_type {
                mp = mp
                    .mime_str(ct)
                    .map_err(|e| format!("Invalid MIME type in part '{}': {}", part.name, e))?;
            }
            form = form.part(part.name.clone(), mp);
        } else if let Some(value) = &part.value {
            form = form.text(part.name.clone(), value.clone());
        }
    }
    Ok(form)
}

async fn send_with_safe_redirects(
    url_str: &str,
    mut method: reqwest::Method,
    mut header_map: HeaderMap,
    mut body: Option<String>,
    mut form_data: Option<Vec<FormPart>>,
) -> Result<reqwest::Response, String> {
    let mut current_url =
        reqwest::Url::parse(url_str).map_err(|e| format!("Invalid URL: {}", e))?;

    for hop in 0..=MAX_REDIRECTS {
        let client = build_hop_client(&current_url).await?;
        let mut req_builder = client
            .request(method.clone(), current_url.clone())
            .headers(header_map.clone());

        if let Some(ref parts) = form_data {
            req_builder = req_builder.multipart(build_multipart_form(parts)?);
        } else if let Some(ref b) = body {
            req_builder = req_builder.body(b.clone());
        }

        let response = req_builder
            .send()
            .await
            .map_err(|e| format!("Request failed: {}", e))?;

        if !response.status().is_redirection() {
            return Ok(response);
        }

        let Some(location_hdr) = response.headers().get(reqwest::header::LOCATION) else {
            return Ok(response);
        };

        if hop >= MAX_REDIRECTS {
            return Err("Too many redirects".to_string());
        }

        let location_str = location_hdr
            .to_str()
            .map_err(|_| "Invalid redirect Location header".to_string())?;
        let next_url = current_url
            .join(location_str)
            .map_err(|e| format!("Invalid redirect URL '{}': {}", location_str, e))?;

        if next_url.origin() != current_url.origin() {
            header_map.remove(AUTHORIZATION);
            header_map.remove(COOKIE);
            header_map.remove(PROXY_AUTHORIZATION);
        }

        let status = response.status();
        if status != reqwest::StatusCode::TEMPORARY_REDIRECT
            && status != reqwest::StatusCode::PERMANENT_REDIRECT
            && method != reqwest::Method::GET
            && method != reqwest::Method::HEAD
        {
            method = reqwest::Method::GET;
            body = None;
            form_data = None;
        }

        current_url = next_url;
    }

    Err("Too many redirects".to_string())
}

/// Proxy fetch command - makes HTTP requests from the Rust backend to bypass CORS
#[tauri::command]
pub async fn proxy_fetch(request: ProxyFetchRequest) -> Result<ProxyFetchResponse, String> {
    let method = request.method.unwrap_or_else(|| "GET".to_string());
    let method = method
        .parse::<reqwest::Method>()
        .map_err(|e| format!("Invalid HTTP method: {}", e))?;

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

    let response = send_with_safe_redirects(
        &request.url,
        method,
        header_map,
        request.body,
        request.form_data,
    )
    .await?;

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

    let mut header_map = HeaderMap::new();
    header_map.insert(
        "User-Agent",
        HeaderValue::from_static("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36"),
    );

    let response =
        send_with_safe_redirects(&url, reqwest::Method::GET, header_map, None, None).await?;

    if !response.status().is_success() {
        return Err(format!("HTTP error: {}", response.status()));
    }

    let bytes = read_body_limited(response).await?;

    tokio::task::spawn_blocking(move || STANDARD.encode(bytes))
        .await
        .map_err(|e| format!("Failed to encode response: {}", e))
}

#[cfg(desktop)]
#[tauri::command]
pub async fn open_youtube_login(app: tauri::AppHandle) -> Result<Option<String>, String> {
    use tauri::Manager;

    for (existing_label, existing_win) in app.webview_windows() {
        if existing_label.starts_with("youtube-login") {
            let _ = existing_win.close();
        }
    }
    let label = format!("youtube-login-{}", chrono::Utc::now().timestamp_millis());

    let login_url: tauri::Url =
        "https://accounts.google.com/ServiceLogin?service=youtube&continue=https%3A%2F%2Fmusic.youtube.com"
            .parse()
            .map_err(|e| format!("Invalid login URL: {}", e))?;
    let music_url: tauri::Url = "https://music.youtube.com"
        .parse()
        .map_err(|e| format!("Invalid music URL: {}", e))?;

    let window = tauri::WebviewWindowBuilder::new(&app, &label, tauri::WebviewUrl::External(login_url))
        .title("Sign in to YouTube Music")
        .inner_size(520.0, 720.0)
        .center()
        .build()
        .map_err(|e| format!("Failed to open login window: {}", e))?;

    // Poll until the user finishes signing in and lands on music.youtube.com with auth cookies,
    // or closes the login window.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(300);
    loop {
        tokio::time::sleep(Duration::from_millis(450)).await;
        if tokio::time::Instant::now() >= deadline {
            let _ = window.close();
            return Err("YouTube sign-in timed out".to_string());
        }

        let Some(win) = app.get_webview_window(&label) else {
            return Ok(None);
        };

        let on_music = win
            .url()
            .ok()
            .and_then(|u| u.host_str().map(|h| h.eq_ignore_ascii_case("music.youtube.com")))
            .unwrap_or(false);
        if !on_music {
            continue;
        }

        if let Ok(cookies) = win.cookies_for_url(music_url.clone()) {
            let has_sapisid = cookies.iter().any(|c| {
                matches!(
                    c.name(),
                    "SAPISID" | "__Secure-3PAPISID" | "__Secure-1PAPISID"
                )
            });
            let has_sid = cookies.iter().any(|c| {
                matches!(c.name(), "SID" | "__Secure-3PSID" | "__Secure-1PSID")
            });

            if has_sapisid && has_sid {
                let cookie_header = cookies
                    .iter()
                    .map(|c| format!("{}={}", c.name(), c.value()))
                    .collect::<Vec<_>>()
                    .join("; ");
                let _ = win.close();
                return Ok(Some(cookie_header));
            }
        }
    }
}

#[cfg(not(desktop))]
#[tauri::command]
pub async fn open_youtube_login(_app: tauri::AppHandle) -> Result<Option<String>, String> {
    Err("In-app YouTube sign-in is only supported on desktop. Use the manual Cookie fallback on mobile.".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_is_blocked_ip_v4_and_v6_transitions() {
        assert!(is_blocked_ip("127.0.0.1".parse().unwrap()));
        assert!(is_blocked_ip("10.0.0.1".parse().unwrap()));
        assert!(is_blocked_ip("100.64.0.1".parse().unwrap()));
        assert!(is_blocked_ip("240.0.0.1".parse().unwrap()));
        assert!(is_blocked_ip("255.255.255.255".parse().unwrap()));
        assert!(is_blocked_ip("::127.0.0.1".parse().unwrap()));
        assert!(is_blocked_ip("::10.0.0.1".parse().unwrap()));
        assert!(is_blocked_ip("::ffff:127.0.0.1".parse().unwrap()));
        assert!(is_blocked_ip("64:ff9b::127.0.0.1".parse().unwrap()));
        assert!(is_blocked_ip("64:ff9b:1::1".parse().unwrap()));
        assert!(is_blocked_ip("2002:7f00:0001::1".parse().unwrap()));
        assert!(is_blocked_ip("2001:0000:4136:e378:8000:63bf:3fff:fdd2".parse().unwrap()));

        assert!(!is_blocked_ip("8.8.8.8".parse().unwrap()));
        assert!(!is_blocked_ip("1.1.1.1".parse().unwrap()));
        assert!(!is_blocked_ip("2606:4700:4700::1111".parse().unwrap()));
    }
}
