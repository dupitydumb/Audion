// Sync auth — token management (store/retrieve/refresh access & refresh tokens)
//
// Tokens are stored in the local SQLite `sync_metadata` table.
// Keys: "access_token", "refresh_token", "user_id", "user_email",
//        "user_name", "user_avatar", "device_id"

use crate::db::Database;
use base64::Engine;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use std::time::Duration;
use std::sync::OnceLock;
use tokio::time::sleep;

static HTTP_CLIENT: OnceLock<Client> = OnceLock::new();
static SSE_HTTP_CLIENT: OnceLock<Client> = OnceLock::new();
static REFRESH_LOCK: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();

const TRANSIENT_MAX_ATTEMPTS: u32 = 3;

fn refresh_lock() -> &'static tokio::sync::Mutex<()> {
    REFRESH_LOCK.get_or_init(|| tokio::sync::Mutex::new(()))
}

/// Get or initialize a shared HTTP client with proper timeouts and TLS config.
/// This avoids the overhead of a fresh TLS handshake for every single request
/// and prevents connection hangs on Windows by reusing the connection pool.
pub(crate) fn http_client() -> Result<Client, String> {
    if let Some(client) = HTTP_CLIENT.get() {
        return Ok(client.clone());
    }

    let client = Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(30))
        .pool_max_idle_per_host(2)
        .gzip(true)
        .brotli(true)
        .build()
        .map_err(|e| format!("Failed to build HTTP client: {}", e))?;

    // Try to set the global client. If another thread already set it,
    // set() returns an error and we just use the existing one.
    match HTTP_CLIENT.set(client.clone()) {
        Ok(_) => Ok(client),
        Err(_) => Ok(HTTP_CLIENT.get().unwrap().clone()),
    }
}

/// Dedicated HTTP client for long-lived Server-Sent Events streams.
/// Intentionally omits `.timeout(...)` because reqwest's request timeout bounds
/// the entire streaming body lifetime and would kill idle SSE streams every 30s.
pub(crate) fn sse_http_client() -> Result<Client, String> {
    if let Some(client) = SSE_HTTP_CLIENT.get() {
        return Ok(client.clone());
    }

    let client = Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .tcp_keepalive(Duration::from_secs(30))
        .pool_max_idle_per_host(2)
        .build()
        .map_err(|e| format!("Failed to build SSE HTTP client: {}", e))?;

    match SSE_HTTP_CLIENT.set(client.clone()) {
        Ok(_) => Ok(client),
        Err(_) => Ok(SSE_HTTP_CLIENT.get().unwrap().clone()),
    }
}

fn is_retryable_status(status: reqwest::StatusCode) -> bool {
    matches!(
        status.as_u16(),
        429 | 500 | 502 | 503 | 504 | 520..=524
    )
}

fn parse_retry_after_secs(headers: &reqwest::header::HeaderMap) -> Option<u64> {
    let raw = headers.get(reqwest::header::RETRY_AFTER)?.to_str().ok()?.trim();
    let secs = raw.parse::<u64>().ok()?;
    Some(secs.clamp(1, 30))
}

pub(crate) fn jitter_ms(max_jitter_ms: u64) -> u64 {
    if max_jitter_ms == 0 {
        return 0;
    }
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos() as u64)
        .unwrap_or(0);
    nanos % (max_jitter_ms + 1)
}

fn transient_backoff_duration(attempt: u32, retry_after_secs: Option<u64>) -> Duration {
    if let Some(secs) = retry_after_secs {
        return Duration::from_secs(secs) + Duration::from_millis(jitter_ms(250));
    }
    let shift = attempt.saturating_sub(1).min(4);
    let base_ms = 500u64.saturating_mul(1u64 << shift);
    let spread = (base_ms / 5).max(1);
    let offset = jitter_ms(spread * 2);
    Duration::from_millis(base_ms.saturating_sub(spread).saturating_add(offset))
}

fn format_reqwest_error(context: &str, url: &str, e: &reqwest::Error) -> String {
    let kind = if e.is_timeout() {
        "timeout"
    } else if e.is_connect() {
        "connect"
    } else if e.is_request() {
        "request"
    } else if e.is_status() {
        "status"
    } else {
        "other"
    };

    format!("{} [{}] for {}: {} ({:?})", context, kind, url, e, e)
}

// ─── Constants ───────────────────────────────────────────────────────────────

const META_ACCESS_TOKEN: &str = "access_token";
const META_REFRESH_TOKEN: &str = "refresh_token";
const META_USER_ID: &str = "user_id";
const META_USER_EMAIL: &str = "user_email";
const META_USER_NAME: &str = "user_name";
const META_USER_AVATAR: &str = "user_avatar";
const META_DEVICE_ID: &str = "device_id";
const META_SYNC_CURSOR: &str = "sync_cursor";
const META_IS_SUPPORTER: &str = "is_supporter";
const META_SUPPORTER_UNTIL: &str = "supporter_until";
const META_TRIAL_STARTED_AT: &str = "trial_started_at";

// ─── Types ───────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuthState {
    pub is_logged_in: bool,
    pub user_id: Option<String>,
    pub email: Option<String>,
    pub name: Option<String>,
    pub avatar_url: Option<String>,
    pub is_supporter: bool,
    /// Unix timestamp in milliseconds. None = no expiry (active subscription).
    pub supporter_until: Option<i64>,
    /// Unix timestamp in milliseconds. None = no trial (pre-feature user or already paid).
    pub trial_started_at: Option<i64>,
}

#[derive(Debug, Deserialize)]
pub struct UserProfile {
    pub user: UserProfileInner,
}

fn deserialize_optional_timestamp_ms<'de, D>(deserializer: D) -> Result<Option<i64>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let val: Option<serde_json::Value> = Option::deserialize(deserializer)?;
    match val {
        None | Some(serde_json::Value::Null) => Ok(None),
        Some(serde_json::Value::Number(n)) => Ok(n.as_i64()),
        Some(serde_json::Value::String(s)) => Ok(chrono::DateTime::parse_from_rfc3339(&s)
            .ok()
            .map(|dt| dt.timestamp_millis())),
        Some(_) => Ok(None),
    }
}

#[derive(Debug, Deserialize)]
pub struct UserProfileInner {
    pub id: String,
    pub email: String,
    pub name: Option<String>,
    #[serde(rename = "avatarUrl")]
    pub avatar_url: Option<String>,
    #[serde(rename = "isSupporter", default)]
    pub is_supporter: bool,
    /// Unix timestamp in milliseconds or ISO 8601 string.
    #[serde(rename = "supporterUntil", default, deserialize_with = "deserialize_optional_timestamp_ms")]
    pub supporter_until: Option<i64>,
    /// Unix timestamp in milliseconds (server sends as number)
    #[serde(rename = "trialStartedAt")]
    pub trial_started_at: Option<i64>,
}

#[derive(Debug, Deserialize)]
struct RefreshResponse {
    // Cloud server sends both "token" and "access_token"; avoid serde alias duplicate-field error
    token: Option<String>,
    access_token: Option<String>,
    refresh_token: Option<String>,
    #[serde(rename = "refreshToken")]
    refresh_token_camel: Option<String>,
}

impl RefreshResponse {
    fn rotated_access_token(&self) -> Option<&str> {
        self.access_token.as_deref().or(self.token.as_deref())
    }

    fn rotated_refresh_token(&self) -> Option<&str> {
        self.refresh_token
            .as_deref()
            .or(self.refresh_token_camel.as_deref())
    }
}

#[derive(Debug, Deserialize)]
struct JwtClaims {
    sub: Option<String>,
    email: Option<String>,
    name: Option<String>,
    picture: Option<String>,
    #[serde(rename = "avatarUrl")]
    avatar_url: Option<String>,
    #[serde(rename = "is_supporter", default)]
    is_supporter: bool,
    /// Unix timestamp in milliseconds. None = no expiry.
    #[serde(rename = "supporter_until")]
    supporter_until: Option<i64>,
    exp: Option<i64>,
}

pub fn is_token_expired(access_token: &str) -> bool {
    let payload = match access_token.split('.').nth(1) {
        Some(p) => p,
        None => return true,
    };
    let decoded = match base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(payload)
        .or_else(|_| base64::engine::general_purpose::URL_SAFE.decode(payload.as_bytes()))
    {
        Ok(d) => d,
        Err(_) => return true,
    };
    let claims: Result<JwtClaims, _> = serde_json::from_slice(&decoded);
    match claims {
        Ok(c) => match c.exp {
            Some(exp) => {
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_secs() as i64;
                // Add a 60 second buffer
                now + 60 >= exp
            }
            None => false, // no expiry claim means it doesn't expire
        },
        Err(_) => true,
    }
}

fn auth_state_from_access_token(db: &Database, access_token: &str) -> Result<AuthState, String> {
    let payload = access_token
        .split('.')
        .nth(1)
        .ok_or_else(|| "JWT access token is missing payload".to_string())?;

    let decoded = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(payload)
        .or_else(|_| base64::engine::general_purpose::URL_SAFE.decode(payload.as_bytes()))
        .map_err(|e| format!("Failed to decode JWT payload: {}", e))?;

    let claims: JwtClaims = serde_json::from_slice(&decoded)
        .map_err(|e| format!("Failed to parse JWT claims: {}", e))?;

    let user_id = claims
        .sub
        .ok_or_else(|| "JWT claims missing 'sub'".to_string())?;
    let email = claims
        .email
        .ok_or_else(|| "JWT claims missing 'email'".to_string())?;
    let avatar = claims.avatar_url.or(claims.picture);

    store_user_profile(
        db,
        &user_id,
        &email,
        claims.name.as_deref(),
        avatar.as_deref(),
        claims.is_supporter,
        claims.supporter_until,
        None, // trial_started_at not in JWT
    )?;

    Ok(AuthState {
        is_logged_in: true,
        user_id: Some(user_id),
        email: Some(email),
        name: claims.name,
        avatar_url: avatar,
        is_supporter: claims.is_supporter,
        supporter_until: claims.supporter_until,
        trial_started_at: None, // not in JWT; fetched separately from /auth/me
    })
}

// ─── Token storage ──────────────────────────────────────────────────────────

/// Store tokens and user info after successful OAuth callback.
pub fn store_auth_tokens(
    db: &Database,
    access_token: &str,
    refresh_token: &str,
) -> Result<(), String> {
    store_auth_tokens_optional(db, access_token, Some(refresh_token))
}

/// Store access token and an optional refresh token (clearing any stale refresh token if None).
pub fn store_auth_tokens_optional(
    db: &Database,
    access_token: &str,
    refresh_token: Option<&str>,
) -> Result<(), String> {
    let conn = db.conn.lock().map_err(|e| e.to_string())?;
    crate::db::queries::set_sync_meta(&conn, META_ACCESS_TOKEN, access_token)
        .map_err(|e| e.to_string())?;
    match refresh_token {
        Some(rt) => crate::db::queries::set_sync_meta(&conn, META_REFRESH_TOKEN, rt)
            .map_err(|e| e.to_string())?,
        None => crate::db::queries::delete_sync_meta(&conn, META_REFRESH_TOKEN)
            .map_err(|e| e.to_string())?,
    }
    Ok(())
}

/// Store user profile info fetched from the server.
#[allow(clippy::too_many_arguments)]
pub fn store_user_profile(
    db: &Database,
    user_id: &str,
    email: &str,
    name: Option<&str>,
    avatar_url: Option<&str>,
    is_supporter: bool,
    supporter_until: Option<i64>,
    trial_started_at: Option<i64>,
) -> Result<(), String> {
    let conn = db.conn.lock().map_err(|e| e.to_string())?;
    crate::db::queries::set_sync_meta(&conn, META_USER_ID, user_id).map_err(|e| e.to_string())?;
    crate::db::queries::set_sync_meta(&conn, META_USER_EMAIL, email).map_err(|e| e.to_string())?;
    if let Some(name) = name {
        crate::db::queries::set_sync_meta(&conn, META_USER_NAME, name)
            .map_err(|e| e.to_string())?;
    }
    if let Some(avatar) = avatar_url {
        crate::db::queries::set_sync_meta(&conn, META_USER_AVATAR, avatar)
            .map_err(|e| e.to_string())?;
    }
    crate::db::queries::set_sync_meta(&conn, META_IS_SUPPORTER, if is_supporter { "true" } else { "false" })
        .map_err(|e| e.to_string())?;
    match supporter_until {
        Some(until) => {
            crate::db::queries::set_sync_meta(&conn, META_SUPPORTER_UNTIL, &until.to_string())
                .map_err(|e| e.to_string())?;
        }
        None => {
            crate::db::queries::delete_sync_meta(&conn, META_SUPPORTER_UNTIL)
                .map_err(|e| e.to_string())?;
        }
    }
    match trial_started_at {
        Some(trial) => {
            crate::db::queries::set_sync_meta(&conn, META_TRIAL_STARTED_AT, &trial.to_string())
                .map_err(|e| e.to_string())?;
        }
        None => {
            crate::db::queries::delete_sync_meta(&conn, META_TRIAL_STARTED_AT)
                .map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

/// Get the current access token (may be expired).
pub fn get_access_token(db: &Database) -> Result<Option<String>, String> {
    let conn = db.conn.lock().map_err(|e| e.to_string())?;
    crate::db::queries::get_sync_meta(&conn, META_ACCESS_TOKEN).map_err(|e| e.to_string())
}

/// Get the refresh token.
pub fn get_refresh_token(db: &Database) -> Result<Option<String>, String> {
    let conn = db.conn.lock().map_err(|e| e.to_string())?;
    crate::db::queries::get_sync_meta(&conn, META_REFRESH_TOKEN).map_err(|e| e.to_string())
}

/// Get the current auth state (whether user is logged in + profile info).
pub fn get_auth_state(db: &Database) -> Result<AuthState, String> {
    let conn = db.conn.lock().map_err(|e| e.to_string())?;

    let user_id =
        crate::db::queries::get_sync_meta(&conn, META_USER_ID).map_err(|e| e.to_string())?;
    let email =
        crate::db::queries::get_sync_meta(&conn, META_USER_EMAIL).map_err(|e| e.to_string())?;
    let name =
        crate::db::queries::get_sync_meta(&conn, META_USER_NAME).map_err(|e| e.to_string())?;
    let avatar =
        crate::db::queries::get_sync_meta(&conn, META_USER_AVATAR).map_err(|e| e.to_string())?;
    let has_token = crate::db::queries::get_sync_meta(&conn, META_ACCESS_TOKEN)
        .map_err(|e| e.to_string())?
        .is_some();
    let is_supporter = crate::db::queries::get_sync_meta(&conn, META_IS_SUPPORTER)
        .map_err(|e| e.to_string())?
        .map(|v| v == "true")
        .unwrap_or(false);
    let supporter_until = crate::db::queries::get_sync_meta(&conn, META_SUPPORTER_UNTIL)
        .map_err(|e| e.to_string())?
        .and_then(|v| v.parse::<i64>().ok());
    let trial_started_at = crate::db::queries::get_sync_meta(&conn, META_TRIAL_STARTED_AT)
        .map_err(|e| e.to_string())?
        .and_then(|v| v.parse::<i64>().ok());

    Ok(AuthState {
        is_logged_in: has_token && user_id.is_some(),
        user_id,
        email,
        name,
        avatar_url: avatar,
        is_supporter,
        supporter_until,
        trial_started_at,
    })
}

/// Get or generate a stable device ID for this installation.
pub fn get_or_create_device_id(db: &Database) -> Result<String, String> {
    let conn = db.conn.lock().map_err(|e| e.to_string())?;

    if let Some(id) =
        crate::db::queries::get_sync_meta(&conn, META_DEVICE_ID).map_err(|e| e.to_string())?
    {
        return Ok(id);
    }

    let id = uuid::Uuid::new_v4().to_string();
    crate::db::queries::set_sync_meta(&conn, META_DEVICE_ID, &id).map_err(|e| e.to_string())?;
    Ok(id)
}

/// Get the current sync cursor (last known server change ID).
pub fn get_sync_cursor(db: &Database) -> Result<i64, String> {
    let conn = db.conn.lock().map_err(|e| e.to_string())?;
    let cursor_str =
        crate::db::queries::get_sync_meta(&conn, META_SYNC_CURSOR).map_err(|e| e.to_string())?;
    Ok(cursor_str.and_then(|s| s.parse::<i64>().ok()).unwrap_or(0))
}

/// Update the sync cursor after a successful sync.
pub fn set_sync_cursor(db: &Database, cursor: i64) -> Result<(), String> {
    let conn = db.conn.lock().map_err(|e| e.to_string())?;
    crate::db::queries::set_sync_meta(&conn, META_SYNC_CURSOR, &cursor.to_string())
        .map_err(|e| e.to_string())
}



/// Clear auth tokens and session metadata while preserving `sync_queue` and `sync_id_map`
/// so offline user edits are never lost when a session expires.
pub fn clear_auth_tokens(db: &Database) -> Result<(), String> {
    let conn = db.conn.lock().map_err(|e| e.to_string())?;
    for key in [
        META_ACCESS_TOKEN,
        META_REFRESH_TOKEN,
        META_USER_ID,
        META_USER_EMAIL,
        META_USER_NAME,
        META_USER_AVATAR,
        META_IS_SUPPORTER,
        META_SUPPORTER_UNTIL,
        META_TRIAL_STARTED_AT,
    ] {
        crate::db::queries::delete_sync_meta(&conn, key).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Clear all auth data (on explicit logout or account deletion).
pub fn clear_auth(db: &Database) -> Result<(), String> {
    let conn = db.conn.lock().map_err(|e| e.to_string())?;
    crate::db::queries::clear_sync_metadata(&conn).map_err(|e| e.to_string())?;
    crate::db::queries::clear_sync_queue(&conn).map_err(|e| e.to_string())?;
    crate::db::queries::clear_sync_id_map(&conn).map_err(|e| e.to_string())?;
    Ok(())
}

// ─── Token refresh ──────────────────────────────────────────────────────────

/// Refresh the access token using the refresh token.
/// Serialized with a single-flight mutex so concurrent 401s do not race token rotation.
pub async fn refresh_access_token(db: &Database, server_url: &str) -> Result<String, String> {
    refresh_access_token_with_hint(db, server_url, None).await
}

async fn refresh_access_token_with_hint(
    db: &Database,
    server_url: &str,
    failed_access_token: Option<&str>,
) -> Result<String, String> {
    let token_before_lock = get_access_token(db)?;
    let _guard = refresh_lock().lock().await;

    // Re-check if another concurrent task already rotated the access token while we waited.
    if let Some(current_token) = get_access_token(db)? {
        let changed_from_failed =
            failed_access_token.is_some_and(|failed| current_token != failed);
        let changed_while_waiting = token_before_lock
            .as_ref()
            .is_some_and(|before| &current_token != before);
        if (changed_from_failed || changed_while_waiting) && !is_token_expired(&current_token) {
            tracing::debug!("Access token already refreshed by another in-flight request");
            return Ok(current_token);
        }
    }

    let refresh_token =
        get_refresh_token(db)?.ok_or_else(|| "No refresh token available".to_string())?;

    let is_custom_server = {
        let conn = db.conn.lock().map_err(|e| e.to_string())?;
        crate::db::queries::get_sync_meta(&conn, "server_url")
            .ok()
            .flatten()
            .is_some()
    };

    let refresh_path = if is_custom_server {
        "/api/auth/refresh"
    } else {
        "/auth/refresh"
    };

    let client = http_client()?;
    // Server reads the token from the Bearer header, not from a JSON body
    let resp = client
        .post(format!("{}{}", server_url.trim_end_matches('/'), refresh_path))
        .header("Authorization", format!("Bearer {}", refresh_token))
        .send()
        .await
        .map_err(|e| format!("Failed to refresh token: {}", e))?;

    if !resp.status().is_success() {
        let status = resp.status();
        let body = resp.text().await.unwrap_or_default();
        // If refresh token is invalid/expired, clear auth tokens (but preserve sync_queue!)
        if status.as_u16() == 401 {
            tracing::warn!("Refresh token expired or revoked, clearing auth tokens (preserving sync queue)");
            let _ = clear_auth_tokens(db);
        }
        return Err(format!("Token refresh failed ({}): {}", status, preview_body(&body)));
    }

    let body_text = read_json_response_body(resp, "POST", refresh_path).await?;
    let data: RefreshResponse = serde_json::from_str(&body_text).map_err(|e| {
        format!(
            "Failed to parse refresh response: {} — Preview: {}",
            e,
            preview_body(&body_text)
        )
    })?;

    let new_access_token = data
        .rotated_access_token()
        .map(str::to_string)
        .ok_or_else(|| "Missing token in refresh response".to_string())?;
    let rotated_refresh = data.rotated_refresh_token().map(str::to_string);

    // Store the new access token (and rotated refresh token if returned, or for custom server single-token JWT)
    {
        let conn = db.conn.lock().map_err(|e| e.to_string())?;
        crate::db::queries::set_sync_meta(&conn, META_ACCESS_TOKEN, &new_access_token)
            .map_err(|e| e.to_string())?;
        if let Some(ref rotated_refresh) = rotated_refresh {
            crate::db::queries::set_sync_meta(&conn, META_REFRESH_TOKEN, rotated_refresh)
                .map_err(|e| e.to_string())?;
        } else if is_custom_server {
            crate::db::queries::set_sync_meta(&conn, META_REFRESH_TOKEN, &new_access_token)
                .map_err(|e| e.to_string())?;
        }
    }

    Ok(new_access_token)
}

/// Fetch the user profile from the server and store it locally.
pub async fn fetch_and_store_profile(
    db: &Database,
    server_url: &str,
    access_token: &str,
) -> Result<AuthState, String> {
    let is_custom_server = {
        let conn = db.conn.lock().map_err(|e| e.to_string())?;
        crate::db::queries::get_sync_meta(&conn, "server_url")
            .ok()
            .flatten()
            .is_some()
    };

    let profile_url = if is_custom_server {
        format!("{}/api/auth/me", server_url.trim_end_matches('/'))
    } else {
        format!("{}/auth/me", server_url.trim_end_matches('/'))
    };
    tracing::info!("Fetching profile from {}", profile_url);
    let client = http_client()?;

    let mut last_error: Option<String> = None;
    let mut resp_opt = None;

    for attempt in 1..=3 {
        match client
            .get(&profile_url)
            .header("Authorization", format!("Bearer {}", access_token))
            .send()
            .await
        {
            Ok(resp) => {
                resp_opt = Some(resp);
                break;
            }
            Err(e) => {
                let msg = format_reqwest_error("Failed to fetch profile", &profile_url, &e);
                tracing::error!("{} (attempt {}/3)", msg, attempt);
                last_error = Some(msg);

                if attempt < 3 {
                    sleep(Duration::from_millis(400 * attempt)).await;
                }
            }
        }
    }

    let resp = match resp_opt {
        Some(resp) => resp,
        None => {
            let network_error = last_error
                .unwrap_or_else(|| "Failed to fetch profile: unknown network error".to_string());

            tracing::warn!(
                "Profile request failed due to network issue. Falling back to JWT claims. Error: {}",
                network_error
            );

            return auth_state_from_access_token(db, access_token).map_err(|fallback_err| {
                format!(
                    "{} | JWT fallback also failed: {}",
                    network_error, fallback_err
                )
            });
        }
    };

    if !resp.status().is_success() {
        return Err(format!("Profile fetch failed: {}", resp.status()));
    }

    if is_custom_server {
        #[derive(Debug, Deserialize)]
        struct DockerUserResponse {
            id: String,
            username: String,
        }
        let body_text = resp.text().await.map_err(|e| format!("Failed to read profile response: {}", e))?;
        let docker_user: DockerUserResponse = serde_json::from_str(&body_text)
            .map_err(|e| format!("Failed to parse custom server profile: {}", e))?;
        store_user_profile(
            db,
            &docker_user.id,
            &docker_user.username,
            Some(&docker_user.username),
            None,
            true,
            None,
            None,
        )?;
        return Ok(AuthState {
            is_logged_in: true,
            user_id: Some(docker_user.id),
            email: Some(docker_user.username.clone()),
            name: Some(docker_user.username),
            avatar_url: None,
            is_supporter: true,
            supporter_until: None,
            trial_started_at: None,
        });
    }

    // Parse the profile — if the body fails to decode (e.g. unexpected field types),
    // fall back to extracting what we need from the JWT claims so the user is never stuck.
    let profile: UserProfile = match resp.json().await {
        Ok(p) => p,
        Err(e) => {
            tracing::warn!(
                "Profile JSON parse failed: {} — falling back to JWT claims",
                e
            );
            return auth_state_from_access_token(db, access_token);
        }
    };

    let supporter_until_ms = profile.user.supporter_until;

    store_user_profile(
        db,
        &profile.user.id,
        &profile.user.email,
        profile.user.name.as_deref(),
        profile.user.avatar_url.as_deref(),
        profile.user.is_supporter,
        supporter_until_ms,
        profile.user.trial_started_at,
    )?;

    Ok(AuthState {
        is_logged_in: true,
        user_id: Some(profile.user.id),
        email: Some(profile.user.email),
        name: profile.user.name,
        avatar_url: profile.user.avatar_url,
        is_supporter: profile.user.is_supporter,
        supporter_until: supporter_until_ms,
        trial_started_at: profile.user.trial_started_at,
    })
}

/// Reconcile supporter state on the server (?refresh=1), force-rotate access token claims, and persist locally.
pub async fn refresh_profile_with_server_reconcile(
    db: &Database,
    server_url: &str,
) -> Result<AuthState, String> {
    let is_custom_server = {
        let conn = db.conn.lock().map_err(|e| e.to_string())?;
        crate::db::queries::get_sync_meta(&conn, "server_url")
            .ok()
            .flatten()
            .is_some()
    };

    if is_custom_server {
        let access_token = get_access_token(db)?.ok_or_else(|| "Not logged in".to_string())?;
        return fetch_and_store_profile(db, server_url, &access_token).await;
    }

    let body = authenticated_request(db, server_url, "GET", "/auth/me?refresh=1", None).await?;
    let profile: UserProfile = serde_json::from_str(&body)
        .map_err(|e| format!("Failed to parse refreshed profile: {}", e))?;

    let supporter_until_ms = profile.user.supporter_until;
    store_user_profile(
        db,
        &profile.user.id,
        &profile.user.email,
        profile.user.name.as_deref(),
        profile.user.avatar_url.as_deref(),
        profile.user.is_supporter,
        supporter_until_ms,
        profile.user.trial_started_at,
    )?;

    // Force-rotate the access token so cached JWT claims immediately reflect updated supporter status
    if let Ok(Some(current_access)) = get_access_token(db) {
        if let Err(err) = refresh_access_token_with_hint(db, server_url, Some(&current_access)).await {
            tracing::debug!("Post-reconcile access token refresh skipped: {}", err);
        }
    }

    Ok(AuthState {
        is_logged_in: true,
        user_id: Some(profile.user.id),
        email: Some(profile.user.email),
        name: profile.user.name,
        avatar_url: profile.user.avatar_url,
        is_supporter: profile.user.is_supporter,
        supporter_until: supporter_until_ms,
        trial_started_at: profile.user.trial_started_at,
    })
}

fn preview_body(body: &str) -> String {
    let trimmed = body.trim();
    if trimmed.is_empty() {
        return "<empty>".to_string();
    }
    let mut chars = trimmed.chars();
    let preview: String = chars.by_ref().take(200).collect();
    if chars.next().is_some() {
        format!("{}...", preview)
    } else {
        preview
    }
}

async fn read_json_response_body(
    resp: reqwest::Response,
    method: &str,
    url: &str,
) -> Result<String, String> {
    let status = resp.status();
    if status == reqwest::StatusCode::NO_CONTENT {
        return Ok(String::new());
    }

    let content_type = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_string());

    let text = resp
        .text()
        .await
        .map_err(|e| format!("Failed to read response from {} {}: {}", method, url, e))?;

    if let Some(ref ct) = content_type {
        if !ct.to_ascii_lowercase().contains("json") {
            return Err(format!(
                "Expected JSON response from {} {} (status {}, Content-Type '{}'), got: {}",
                method,
                url,
                status,
                ct,
                preview_body(&text)
            ));
        }
    }

    if text.trim().is_empty() {
        return Err(format!(
            "Empty response body (status {}) from {} {}",
            status, method, url
        ));
    }

    if let Err(e) = serde_json::from_str::<serde_json::Value>(&text) {
        return Err(format!(
            "Invalid JSON response from {} {} (status {}): {} — Preview: {}",
            method,
            url,
            status,
            e,
            preview_body(&text)
        ));
    }

    Ok(text)
}

fn build_authed_request(
    client: &Client,
    method: &str,
    url: &str,
    token: &str,
    body: Option<&str>,
) -> Result<reqwest::RequestBuilder, String> {
    let mut request = match method {
        "GET" => client.get(url),
        "POST" => client.post(url),
        "DELETE" => client.delete(url),
        "PUT" => client.put(url),
        _ => return Err(format!("Unsupported HTTP method: {}", method)),
    };

    request = request.header("Authorization", format!("Bearer {}", token));

    if let Some(body) = body {
        request = request
            .header("Content-Type", "application/json")
            .body(body.to_string());
    }

    Ok(request)
}

/// Make an authenticated request, auto-refreshing the token on 401.
/// GET requests automatically retry transient network/429/5xx failures; use
/// `authenticated_request_idempotent` for idempotent POST/PUT requests (e.g. `/sync/push`
/// with an `idempotencyKey`).
pub async fn authenticated_request(
    db: &Database,
    server_url: &str,
    method: &str,
    path: &str,
    body: Option<&str>,
) -> Result<String, String> {
    let retry_transient = matches!(method, "GET");
    authenticated_request_inner(db, server_url, method, path, body, retry_transient).await
}

/// Make an authenticated request that is safe to retry on transient network, 429, or 5xx errors
/// (for example `POST /sync/push` carrying an idempotency key or an empty pull-only batch).
pub async fn authenticated_request_idempotent(
    db: &Database,
    server_url: &str,
    method: &str,
    path: &str,
    body: Option<&str>,
) -> Result<String, String> {
    authenticated_request_inner(db, server_url, method, path, body, true).await
}

async fn authenticated_request_inner(
    db: &Database,
    server_url: &str,
    method: &str,
    path: &str,
    body: Option<&str>,
    retry_transient: bool,
) -> Result<String, String> {
    let client = http_client()?;
    let trimmed_server_url = server_url.trim_end_matches('/');
    let url = format!("{}{}", trimmed_server_url, path);

    let max_attempts = if retry_transient { TRANSIENT_MAX_ATTEMPTS } else { 1 };
    let mut refreshed_token_once = false;

    for attempt in 1..=max_attempts {
        let access_token = get_access_token(db)?.ok_or_else(|| "Not logged in".to_string())?;
        let request = build_authed_request(&client, method, &url, &access_token, body)?;

        tracing::debug!("[Sync] Request {} {} (attempt {}/{})", method, url, attempt, max_attempts);
        let resp = match request.send().await {
            Ok(resp) => resp,
            Err(e) => {
                let err_msg = format_reqwest_error("Request failed", &url, &e);
                if retry_transient && attempt < max_attempts {
                    let delay = transient_backoff_duration(attempt, None);
                    tracing::warn!(
                        "{} (attempt {}/{}) — retrying in {:?}",
                        err_msg,
                        attempt,
                        max_attempts,
                        delay
                    );
                    sleep(delay).await;
                    continue;
                }
                return Err(err_msg);
            }
        };

        let status = resp.status();
        tracing::debug!("[Sync] Response status: {}", status);

        // If 401, refresh the token once and retry
        if status.as_u16() == 401 && !refreshed_token_once {
            refreshed_token_once = true;
            tracing::info!("Access token expired, attempting refresh");
            let new_token =
                refresh_access_token_with_hint(db, trimmed_server_url, Some(&access_token)).await?;

            let retry_request = build_authed_request(&client, method, &url, &new_token, body)?;
            let retry_resp = match retry_request.send().await {
                Ok(r) => r,
                Err(e) => {
                    let err_msg = format_reqwest_error("Retry request failed", &url, &e);
                    if retry_transient && attempt < max_attempts {
                        let delay = transient_backoff_duration(attempt, None);
                        tracing::warn!(
                            "{} after token refresh (attempt {}/{}) — retrying in {:?}",
                            err_msg,
                            attempt,
                            max_attempts,
                            delay
                        );
                        sleep(delay).await;
                        continue;
                    }
                    return Err(err_msg);
                }
            };

            let retry_status = retry_resp.status();
            if retry_status.is_success() {
                return read_json_response_body(retry_resp, method, &url).await;
            }

            if retry_transient && attempt < max_attempts && is_retryable_status(retry_status) {
                let retry_after = parse_retry_after_secs(retry_resp.headers());
                let delay = transient_backoff_duration(attempt, retry_after);
                tracing::warn!(
                    "Sync request returned {} after token refresh (attempt {}/{}) — retrying in {:?}",
                    retry_status,
                    attempt,
                    max_attempts,
                    delay
                );
                sleep(delay).await;
                continue;
            }

            let resp_body = retry_resp.text().await.unwrap_or_default();
            tracing::error!(
                "Sync request failed even after token refresh! Status: {} — Body: {}",
                retry_status,
                preview_body(&resp_body)
            );
            return Err(format!(
                "Request failed after token refresh: {} — {}",
                retry_status,
                preview_body(&resp_body)
            ));
        }

        if status.is_success() {
            return read_json_response_body(resp, method, &url).await;
        }

        if retry_transient && attempt < max_attempts && is_retryable_status(status) {
            let retry_after = parse_retry_after_secs(resp.headers());
            let delay = transient_backoff_duration(attempt, retry_after);
            tracing::warn!(
                "Transient sync HTTP {} for {} {} (attempt {}/{}) — retrying in {:?}",
                status,
                method,
                url,
                attempt,
                max_attempts,
                delay
            );
            sleep(delay).await;
            continue;
        }

        let resp_body = resp.text().await.unwrap_or_default();
        return Err(format!(
            "Request failed: {} — {}",
            status,
            preview_body(&resp_body)
        ));
    }

    Err(format!("Request failed after {} attempts for {}", max_attempts, url))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refresh_response_accepts_token_and_access_token_aliases() {
        let r1: RefreshResponse =
            serde_json::from_str(r#"{"token":"t1"}"#).expect("parse token");
        assert_eq!(r1.rotated_access_token(), Some("t1"));
        assert!(r1.rotated_refresh_token().is_none());

        let r2: RefreshResponse =
            serde_json::from_str(r#"{"access_token":"t2","refresh_token":"rt2"}"#)
                .expect("parse access_token + refresh_token");
        assert_eq!(r2.rotated_access_token(), Some("t2"));
        assert_eq!(r2.rotated_refresh_token(), Some("rt2"));

        let r3: RefreshResponse =
            serde_json::from_str(r#"{"access_token":"t3","refreshToken":"rt3"}"#)
                .expect("parse camelCase refreshToken");
        assert_eq!(r3.rotated_access_token(), Some("t3"));
        assert_eq!(r3.rotated_refresh_token(), Some("rt3"));
    }

    #[test]
    fn retry_status_and_retry_after_header_classification() {
        assert!(is_retryable_status(reqwest::StatusCode::TOO_MANY_REQUESTS));
        assert!(is_retryable_status(reqwest::StatusCode::INTERNAL_SERVER_ERROR));
        assert!(is_retryable_status(reqwest::StatusCode::BAD_GATEWAY));
        assert!(is_retryable_status(reqwest::StatusCode::SERVICE_UNAVAILABLE));
        assert!(is_retryable_status(reqwest::StatusCode::GATEWAY_TIMEOUT));
        assert!(!is_retryable_status(reqwest::StatusCode::BAD_REQUEST));
        assert!(!is_retryable_status(reqwest::StatusCode::UNAUTHORIZED));
        assert!(!is_retryable_status(reqwest::StatusCode::FORBIDDEN));
        assert!(!is_retryable_status(reqwest::StatusCode::NOT_FOUND));

        let mut headers = reqwest::header::HeaderMap::new();
        headers.insert(reqwest::header::RETRY_AFTER, "7".parse().unwrap());
        assert_eq!(parse_retry_after_secs(&headers), Some(7));

        headers.insert(reqwest::header::RETRY_AFTER, "120".parse().unwrap());
        assert_eq!(parse_retry_after_secs(&headers), Some(30));

        headers.insert(reqwest::header::RETRY_AFTER, "0".parse().unwrap());
        assert_eq!(parse_retry_after_secs(&headers), Some(1));
    }

    #[test]
    fn clear_auth_tokens_preserves_sync_queue_and_id_map() {
        let db = Database::new_in_memory();
        store_auth_tokens(&db, "acc_1", "ref_1").unwrap();
        store_user_profile(&db, "u1", "u@example.com", Some("User"), None, false, None, None)
            .unwrap();
        set_sync_cursor(&db, 42).unwrap();

        {
            let conn = db.conn.lock().unwrap();
            crate::db::queries::enqueue_sync_change(
                &conn,
                "playlist",
                "local_1",
                "create",
                Some(r#"{"name":"Offline"}"#),
            )
            .unwrap();
            crate::db::queries::store_id_mapping(&conn, "1", "playlist", "srv-pl-1").unwrap();
        }

        clear_auth_tokens(&db).unwrap();

        assert!(get_access_token(&db).unwrap().is_none());
        assert!(get_refresh_token(&db).unwrap().is_none());
        assert!(!get_auth_state(&db).unwrap().is_logged_in);
        assert_eq!(get_sync_cursor(&db).unwrap(), 42);

        let conn = db.conn.lock().unwrap();
        assert_eq!(crate::db::queries::get_sync_queue_count(&conn).unwrap(), 1);
        assert_eq!(
            crate::db::queries::get_server_id(&conn, "1", "playlist")
                .unwrap()
                .as_deref(),
            Some("srv-pl-1")
        );
    }
}
