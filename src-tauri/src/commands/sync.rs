// Tauri IPC commands for account sync
//
// These commands are exposed to the SvelteKit frontend via `invoke()`.
// They handle: auth state, OAuth callback, sync trigger, sync status, logout.

use crate::db::Database;
use crate::sync::{self, auth, SyncState};
use tauri::{Emitter, State};
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

static CONSUMED_REFRESH_TOKENS: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
static AUTH_LOGGED_OUT: AtomicBool = AtomicBool::new(false);

pub fn is_auth_logged_out() -> bool {
    AUTH_LOGGED_OUT.load(Ordering::SeqCst)
}

pub fn is_token_consumed(refresh_token: &str) -> bool {
    let set = CONSUMED_REFRESH_TOKENS.get_or_init(|| Mutex::new(HashSet::new()));
    let guard = set.lock().unwrap();
    guard.contains(refresh_token)
}

pub fn mark_token_consumed(refresh_token: &str) {
    let set = CONSUMED_REFRESH_TOKENS.get_or_init(|| Mutex::new(HashSet::new()));
    let mut guard = set.lock().unwrap();
    guard.insert(refresh_token.to_string());
}

#[tauri::command]
pub fn sync_reset_logout_state() {
    AUTH_LOGGED_OUT.store(false, Ordering::SeqCst);
}

/// Get the current authentication state (logged in? user profile?).
#[tauri::command]
pub async fn sync_get_auth_state(db: State<'_, Database>) -> Result<auth::AuthState, String> {
    auth::get_auth_state(&db)
}

async fn complete_cloud_login(
    app_handle: &tauri::AppHandle,
    db: &Database,
    sync_state: &SyncState,
    access_token: &str,
    refresh_token: &str,
) -> Result<auth::AuthState, String> {
    // 1. Store tokens
    auth::store_auth_tokens(db, access_token, refresh_token)?;

    // 2. Fetch user profile from server
    let server_url = sync_state.server_url.lock().unwrap().clone();
    let auth_state = auth::fetch_and_store_profile(db, &server_url, access_token).await?;

    // 3. Ensure device ID exists
    auth::get_or_create_device_id(db)?;

    // Restart shared SSE listener after authentication and device ID setup
    sync::start_sse_listener(sync_state, db.clone());

    // 4. Trigger initial full sync in background using the managed SyncState
    let db_clone = db.clone();
    let sync_state_clone = sync_state.clone();
    let handle = app_handle.clone();
    tokio::spawn(async move {
        match sync::perform_full_sync(&db_clone, &sync_state_clone).await {
            Ok(status) => {
                tracing::info!("Initial full sync completed");
                let _ = handle.emit("sync://status-changed", &status);
            }
            Err(e) => {
                tracing::error!("Initial full sync failed: {}", e);
                if let Ok(status) = sync::get_sync_status(&db_clone, &sync_state_clone) {
                    let _ = handle.emit("sync://status-changed", &status);
                }
            }
        }
    });

    Ok(auth_state)
}

#[derive(Debug, serde::Deserialize)]
struct ServerErrorBody {
    error: Option<String>,
    message: Option<String>,
    code: Option<String>,
}

fn parse_server_error(status: reqwest::StatusCode, body: &str) -> String {
    if let Ok(parsed) = serde_json::from_str::<ServerErrorBody>(body) {
        let msg = parsed
            .error
            .or(parsed.message)
            .unwrap_or_else(|| format!("Request failed ({})", status));
        if let Some(code) = parsed.code {
            if code == "EMAIL_NOT_VERIFIED" {
                return format!("EMAIL_NOT_VERIFIED::{}", msg);
            }
        }
        return msg;
    }
    let trimmed = body.trim();
    if trimmed.is_empty() {
        format!("Request failed ({})", status)
    } else {
        trimmed.chars().take(240).collect()
    }
}

#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub struct EmailRegisterResult {
    pub ok: bool,
    pub requires_verification: bool,
    pub message: String,
}

#[tauri::command]
pub async fn sync_register_with_email(
    email: String,
    password: String,
    name: Option<String>,
    sync_state: State<'_, SyncState>,
) -> Result<EmailRegisterResult, String> {
    let server_url = sync_state.server_url.lock().unwrap().clone();
    let url = format!("{}/auth/register", server_url.trim_end_matches('/'));
    let client = auth::http_client()?;

    let payload = serde_json::json!({
        "email": email,
        "password": password,
        "name": name,
    });

    let resp = client
        .post(&url)
        .timeout(std::time::Duration::from_secs(20))
        .json(&payload)
        .send()
        .await
        .map_err(|e| format!("Failed to reach Audion Cloud: {}", e))?;

    let status = resp.status();
    let body = resp.text().await.unwrap_or_default();

    if !status.is_success() {
        return Err(parse_server_error(status, &body));
    }

    #[derive(serde::Deserialize)]
    struct RegisterResponse {
        #[serde(default)]
        ok: bool,
        #[serde(rename = "requiresVerification", default)]
        requires_verification: bool,
        message: Option<String>,
    }

    let parsed: RegisterResponse = serde_json::from_str(&body)
        .map_err(|e| format!("Failed to parse registration response: {}", e))?;

    Ok(EmailRegisterResult {
        ok: parsed.ok,
        requires_verification: parsed.requires_verification,
        message: parsed.message.unwrap_or_else(|| {
            "Account created. Please check your email to verify your address before signing in."
                .to_string()
        }),
    })
}

#[tauri::command]
pub async fn sync_login_with_password(
    email: String,
    password: String,
    app_handle: tauri::AppHandle,
    db: State<'_, Database>,
    sync_state: State<'_, SyncState>,
) -> Result<auth::AuthState, String> {
    AUTH_LOGGED_OUT.store(false, Ordering::SeqCst);

    let device_id = auth::get_or_create_device_id(&db)?;
    let device_name = format!("Audion ({})", std::env::consts::OS);
    let server_url = sync_state.server_url.lock().unwrap().clone();
    let url = format!("{}/auth/login", server_url.trim_end_matches('/'));
    let client = auth::http_client()?;

    let payload = serde_json::json!({
        "email": email,
        "password": password,
        "deviceId": device_id,
        "deviceName": device_name,
    });

    let resp = client
        .post(&url)
        .timeout(std::time::Duration::from_secs(20))
        .json(&payload)
        .send()
        .await
        .map_err(|e| format!("Failed to reach Audion Cloud: {}", e))?;

    let status = resp.status();
    let body = resp.text().await.unwrap_or_default();

    if !status.is_success() {
        return Err(parse_server_error(status, &body));
    }

    #[derive(serde::Deserialize)]
    struct CloudLoginResponse {
        access_token: Option<String>,
        token: Option<String>,
        refresh_token: Option<String>,
        #[serde(rename = "refreshToken")]
        refresh_token_camel: Option<String>,
    }

    let parsed: CloudLoginResponse = serde_json::from_str(&body)
        .map_err(|e| format!("Failed to parse login response: {}", e))?;

    let access_token = parsed
        .access_token
        .or(parsed.token)
        .ok_or_else(|| "Missing access token in login response".to_string())?;
    let refresh_token = parsed
        .refresh_token
        .or(parsed.refresh_token_camel)
        .ok_or_else(|| "Missing refresh token in login response".to_string())?;

    complete_cloud_login(
        &app_handle,
        db.inner(),
        sync_state.inner(),
        &access_token,
        &refresh_token,
    )
    .await
}

#[tauri::command]
pub async fn sync_resend_verification(
    email: String,
    sync_state: State<'_, SyncState>,
) -> Result<String, String> {
    let server_url = sync_state.server_url.lock().unwrap().clone();
    let url = format!("{}/auth/resend-verification", server_url.trim_end_matches('/'));
    let client = auth::http_client()?;

    let resp = client
        .post(&url)
        .timeout(std::time::Duration::from_secs(20))
        .json(&serde_json::json!({ "email": email }))
        .send()
        .await
        .map_err(|e| format!("Failed to reach Audion Cloud: {}", e))?;

    let status = resp.status();
    let body = resp.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(parse_server_error(status, &body));
    }

    #[derive(serde::Deserialize)]
    struct MsgResp {
        message: Option<String>,
    }
    let parsed = serde_json::from_str::<MsgResp>(&body).ok();
    Ok(parsed.and_then(|p| p.message).unwrap_or_else(|| {
        "If an unverified account exists for that email, a verification link has been sent."
            .to_string()
    }))
}

#[tauri::command]
pub async fn sync_forgot_password(
    email: String,
    sync_state: State<'_, SyncState>,
) -> Result<String, String> {
    let server_url = sync_state.server_url.lock().unwrap().clone();
    let url = format!("{}/auth/forgot-password", server_url.trim_end_matches('/'));
    let client = auth::http_client()?;

    let resp = client
        .post(&url)
        .timeout(std::time::Duration::from_secs(20))
        .json(&serde_json::json!({ "email": email }))
        .send()
        .await
        .map_err(|e| format!("Failed to reach Audion Cloud: {}", e))?;

    let status = resp.status();
    let body = resp.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(parse_server_error(status, &body));
    }

    #[derive(serde::Deserialize)]
    struct MsgResp {
        message: Option<String>,
    }
    let parsed = serde_json::from_str::<MsgResp>(&body).ok();
    Ok(parsed.and_then(|p| p.message).unwrap_or_else(|| {
        "If an account with that email exists, a password reset link has been sent.".to_string()
    }))
}

/// Handle the OAuth callback — store tokens, fetch profile, trigger initial sync.
/// Called from the deep-link handler after `audion://auth/callback?access_token=...&refresh_token=...`
#[tauri::command]
pub async fn sync_handle_auth_callback(
    access_token: String,
    refresh_token: String,
    app_handle: tauri::AppHandle,
    db: State<'_, Database>,
    sync_state: State<'_, SyncState>,
) -> Result<auth::AuthState, String> {
    tracing::info!("Handling OAuth callback — validating and storing tokens");

    // Enforce logout and one-time-use checks before store_auth_tokens
    if is_auth_logged_out() {
        return Err("Cannot restore authentication: session was logged out".to_string());
    }

    if is_token_consumed(&refresh_token) {
        return Err("Auth callback token has already been consumed".to_string());
    }
    mark_token_consumed(&refresh_token);

    complete_cloud_login(
        &app_handle,
        db.inner(),
        sync_state.inner(),
        &access_token,
        &refresh_token,
    )
    .await
}

/// Log out — revoke the refresh token on the server, clear local auth data.
#[tauri::command]
pub async fn sync_logout(
    db: State<'_, Database>,
    sync_state: State<'_, SyncState>,
) -> Result<(), String> {
    tracing::info!("Logging out — revoking tokens");

    // Stop SSE sync listener if running
    crate::sync::stop_sse_listener(&sync_state);
    AUTH_LOGGED_OUT.store(true, Ordering::SeqCst);

    // Try to revoke refresh token on server (best-effort)
    if let Ok(Some(refresh_token)) = auth::get_refresh_token(&db) {
        let body = serde_json::json!({ "refresh_token": refresh_token }).to_string();
        let server_url = sync_state.server_url.lock().unwrap().clone();

        // Fire-and-forget: don't block logout on network issues
        tokio::spawn(async move {
            if let Ok(client) = auth::http_client()
            {
                let _ = client
                    .post(format!("{}/auth/logout", server_url.trim_end_matches('/')))
                    .header("Content-Type", "application/json")
                    .timeout(std::time::Duration::from_secs(10))
                    .body(body)
                    .send()
                    .await;
            }
        });
    }

    // Clear all local auth data + sync queue (best-effort: don't fail logout
    // if the database is missing/corrupted — the frontend will reset UI state regardless)
    if let Err(e) = auth::clear_auth(&db) {
        tracing::warn!(
            "Failed to clear auth data during logout (database may be missing): {}",
            e
        );
    }

    Ok(())
}

/// Trigger a sync — full sync if initial sync hasn't completed, otherwise delta.
#[tauri::command]
pub async fn sync_trigger(
    db: State<'_, Database>,
    sync_state: State<'_, SyncState>,
) -> Result<sync::SyncStatus, String> {
    // Check if logged in first
    let auth_state = auth::get_auth_state(&db)?;
    if !auth_state.is_logged_in {
        return Err("Not logged in".to_string());
    }

    let mode = *sync_state.provider_mode.lock().unwrap();
    if mode == crate::sync::provider::ProviderMode::Server {
        // Custom servers are live streams and do not use the background sync protocol
        return Ok(sync::SyncStatus {
            is_syncing: false,
            last_sync_at: Some(chrono::Utc::now().to_rfc3339()),
            pending_changes: 0,
            failed_changes: 0,
            last_error: None,
        });
    }

    // If the initial full sync never completed, retry it instead of doing a delta sync
    let full_sync_done = {
        let conn = db.conn.lock().map_err(|e| e.to_string())?;
        crate::db::queries::get_sync_meta(&conn, "full_sync_done")
            .map_err(|e| e.to_string())?
            .map(|v| v == "true")
            .unwrap_or(false)
    };

    if full_sync_done {
        sync::perform_sync(&db, &sync_state).await
    } else {
        tracing::info!("Full sync not yet completed — running full sync instead of delta");
        sync::perform_full_sync(&db, &sync_state).await
    }
}

/// Get the current sync status (pending changes, last sync time, errors).
#[tauri::command]
pub async fn sync_get_status(
    db: State<'_, Database>,
    sync_state: State<'_, SyncState>,
) -> Result<sync::SyncStatus, String> {
    let mode = *sync_state.provider_mode.lock().unwrap();
    if mode == crate::sync::provider::ProviderMode::Server {
        return Ok(sync::SyncStatus {
            is_syncing: false,
            last_sync_at: Some(chrono::Utc::now().to_rfc3339()),
            pending_changes: 0,
            failed_changes: 0,
            last_error: None,
        });
    }
    sync::get_sync_status(&db, &sync_state)
}

/// Reset failed sync queue items (`retry_count >= MAX_RETRY_COUNT`) and immediately run sync.
#[tauri::command]
pub async fn sync_retry_failed(
    db: State<'_, Database>,
    sync_state: State<'_, SyncState>,
) -> Result<sync::SyncStatus, String> {
    let auth_state = auth::get_auth_state(&db)?;
    if !auth_state.is_logged_in {
        return Err("Not logged in".to_string());
    }

    {
        let conn = db.conn.lock().map_err(|e| e.to_string())?;
        let reset_count =
            crate::db::queries::reset_failed_sync_queue_entries(&conn, sync::MAX_RETRY_COUNT)
                .map_err(|e| e.to_string())?;
        tracing::info!("Reset {} failed sync queue items for retry", reset_count);
    }

    sync_trigger(db, sync_state).await
}

/// Permanently discard sync queue items that exhausted all retries.
#[tauri::command]
pub async fn sync_discard_failed(
    db: State<'_, Database>,
    sync_state: State<'_, SyncState>,
) -> Result<sync::SyncStatus, String> {
    {
        let conn = db.conn.lock().map_err(|e| e.to_string())?;
        let discarded =
            crate::db::queries::discard_failed_sync_queue_entries(&conn, sync::MAX_RETRY_COUNT)
                .map_err(|e| e.to_string())?;
        tracing::info!("Discarded {} permanently failed sync queue items", discarded);
    }

    let status = sync::get_sync_status(&db, &sync_state)?;
    sync::emit_sync_status(&sync_state, &status);
    Ok(status)
}

/// Force a full resync from the server (pulling full snapshot + pushing any unmapped local items
/// and draining pending delta queue changes).
#[tauri::command]
pub async fn sync_force_full(
    db: State<'_, Database>,
    sync_state: State<'_, SyncState>,
) -> Result<sync::SyncStatus, String> {
    let auth_state = auth::get_auth_state(&db)?;
    if !auth_state.is_logged_in {
        return Err("Not logged in".to_string());
    }

    let mode = *sync_state.provider_mode.lock().unwrap();
    if mode == crate::sync::provider::ProviderMode::Server {
        return Ok(sync::SyncStatus {
            is_syncing: false,
            last_sync_at: Some(chrono::Utc::now().to_rfc3339()),
            pending_changes: 0,
            failed_changes: 0,
            last_error: None,
        });
    }

    // Best-effort cleanup of any exact duplicate playlists on the server before pulling full state
    sync::deduplicate_server_playlists(&db, &sync_state).await;

    // Reset any previously exhausted queue entries so Full Resync retries them too
    {
        let conn = db.conn.lock().map_err(|e| e.to_string())?;
        let reset = crate::db::queries::reset_failed_sync_queue_entries(&conn, sync::MAX_RETRY_COUNT)
            .map_err(|e| e.to_string())?;
        if reset > 0 {
            tracing::info!("Full resync reset {} previously failed sync queue items for retry", reset);
        }
    }

    let mut status = sync::perform_full_sync(&db, &sync_state).await?;
    if status.pending_changes > 0 {
        status = sync::perform_sync(&db, &sync_state).await?;
    }
    Ok(status)
}

/// Get the server URL for OAuth login (so frontend knows where to open browser).
#[tauri::command]
pub async fn sync_get_server_url(sync_state: State<'_, SyncState>) -> Result<String, String> {
    Ok(sync_state.server_url.lock().unwrap().clone())
}

/// Enqueue a sync change from the frontend (e.g., when a setting changes).
#[tauri::command]
pub async fn sync_enqueue_change(
    entity_type: String,
    entity_id: String,
    operation: String,
    payload: Option<String>,
    db: State<'_, Database>,
) -> Result<(), String> {
    // Only enqueue if logged in
    let auth_state = auth::get_auth_state(&db)?;
    if !auth_state.is_logged_in {
        return Ok(()); // Silently skip if not logged in
    }

    let conn = db.conn.lock().map_err(|e| e.to_string())?;
    crate::db::queries::enqueue_sync_change(
        &conn,
        &entity_type,
        &entity_id,
        &operation,
        payload.as_deref(),
    )
    .map_err(|e| e.to_string())?;

    Ok(())
}

/// Delete the user's account from the server (GDPR).
#[tauri::command]
pub async fn sync_delete_account(
    db: State<'_, Database>,
    sync_state: State<'_, SyncState>,
) -> Result<(), String> {
    tracing::warn!("User requested account deletion (GDPR)");

    let server_url = sync_state.server_url.lock().unwrap().clone();
    auth::authenticated_request(&db, &server_url, "DELETE", "/sync/account", None)
        .await?;

    // Clear local data
    auth::clear_auth(&db)?;

    Ok(())
}

/// Mint a short-lived single-use web portal handoff URL when signed in, or return base /subscribe URL.
#[tauri::command]
pub async fn sync_get_subscribe_url(
    db: State<'_, Database>,
    sync_state: State<'_, SyncState>,
) -> Result<String, String> {
    let server_url = sync_state.server_url.lock().unwrap().clone();
    let fallback_url = format!("{}/subscribe", server_url.trim_end_matches('/'));

    let auth_state = auth::get_auth_state(&db)?;
    if !auth_state.is_logged_in {
        return Ok(fallback_url);
    }

    #[derive(serde::Deserialize)]
    struct HandoffResponse {
        url: String,
    }

    match auth::authenticated_request(&db, &server_url, "POST", "/auth/web-handoff", Some("{}")).await {
        Ok(resp_str) => match serde_json::from_str::<HandoffResponse>(&resp_str) {
            Ok(parsed) if !parsed.url.trim().is_empty() => Ok(parsed.url),
            _ => Ok(fallback_url),
        },
        Err(err) => {
            tracing::warn!("Web handoff request failed, falling back to /subscribe: {}", err);
            Ok(fallback_url)
        }
    }
}

/// Reconcile supporter status from the server and return the refreshed local AuthState.
#[tauri::command]
pub async fn sync_refresh_auth_state(
    db: State<'_, Database>,
    sync_state: State<'_, SyncState>,
) -> Result<auth::AuthState, String> {
    let server_url = sync_state.server_url.lock().unwrap().clone();
    auth::refresh_profile_with_server_reconcile(&db, &server_url).await
}

/// Link a Ko-fi donation email to the current account (Flow B — email mismatch).
/// Calls POST /auth/link-kofi via the auth-aware HTTP client (auto-refreshes token).
/// On success, updates locally stored is_supporter + supporter_until and returns
/// the new AuthState so the frontend can update reactively.
#[tauri::command]
pub async fn sync_link_kofi(
    kofi_email: String,
    db: State<'_, Database>,
    sync_state: State<'_, SyncState>,
) -> Result<auth::AuthState, String> {
    let body = serde_json::json!({ "kofi_email": kofi_email }).to_string();

    let server_url = sync_state.server_url.lock().unwrap().clone();
    let resp_str = auth::authenticated_request(
        &db,
        &server_url,
        "POST",
        "/auth/link-kofi",
        Some(&body),
    )
    .await?;

    // Parse the response to extract the new access token + supporter status
    #[derive(serde::Deserialize)]
    struct LinkKofiResponse {
        access_token: String,
        is_supporter: bool,
        supporter_until: Option<String>,
    }

    let resp: LinkKofiResponse = serde_json::from_str(&resp_str)
        .map_err(|e| format!("Failed to parse link-kofi response: {}", e))?;

    // Store the new access token (it carries updated is_supporter claim)
    {
        let conn = db.conn.lock().map_err(|e| e.to_string())?;
        crate::db::queries::set_sync_meta(&conn, "access_token", &resp.access_token)
            .map_err(|e| e.to_string())?;
    }

    // Update locally stored supporter status
    {
        let conn = db.conn.lock().map_err(|e| e.to_string())?;
        crate::db::queries::set_sync_meta(
            &conn,
            "is_supporter",
            if resp.is_supporter { "true" } else { "false" },
        )
        .map_err(|e| e.to_string())?;
        if let Some(ref until_str) = resp.supporter_until {
            // supporter_until is ISO 8601 string, convert to unix ms
            if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(until_str) {
                let ms = dt.timestamp_millis();
                crate::db::queries::set_sync_meta(&conn, "supporter_until", &ms.to_string())
                    .map_err(|e| e.to_string())?;
            }
        }
    }

    // Return updated auth state
    auth::get_auth_state(&db)
}

/// Get the current access token for WebSocket authentication.
/// If the token is missing or expired, it will attempt to refresh it.
#[tauri::command]
pub async fn sync_get_access_token(
    db: State<'_, Database>,
    sync_state: State<'_, SyncState>,
) -> Result<Option<String>, String> {
    // Check if we have a refresh token (implies we're logged in)
    let rt = auth::get_refresh_token(&db)?;
    if rt.is_none() {
        return Ok(None);
    }

    // Attempt to refresh the access token only if missing or expired.
    let access_token = auth::get_access_token(&db)?;
    if let Some(token) = &access_token {
        if !auth::is_token_expired(token) {
            return Ok(Some(token.clone()));
        }
    }

    // Attempt to refresh the access token to ensure it's valid for the WS connection.
    // If it's already fresh, the server should return a new one or the same one.
    // This is better than returning a potentially expired token and getting a WS 401.
    let server_url = sync_state.server_url.lock().unwrap().clone();
    match auth::refresh_access_token(&db, &server_url).await {
        Ok(token) => Ok(Some(token)),
        Err(e) => {
            tracing::warn!("Failed to refresh token for WebSocket: {}", e);
            // Fallback to current token if refresh fails (might still work if it's not expired)
            Ok(auth::get_access_token(&db)?)
        }
    }
}

/// Get the device ID for identification.
#[tauri::command]
pub async fn sync_get_device_id(db: State<'_, Database>) -> Result<String, String> {
    auth::get_or_create_device_id(&db)
}

#[tauri::command]
pub async fn server_test_connection(
    url: String,
    username: String,
    password: String,
) -> Result<(), String> {
    let url = url.trim_end_matches('/').to_string();

    let client = auth::http_client()?;

    let login_url = format!("{}/api/auth/login", url);
    let payload = serde_json::json!({
        "username": username,
        "password": password,
    });

    let resp = client.post(&login_url)
        .timeout(std::time::Duration::from_secs(10))
        .json(&payload)
        .send()
        .await
        .map_err(|e| format!("Failed to connect to server: {}", e))?;

    if !resp.status().is_success() {
        let status = resp.status();
        let body = resp.text().await.unwrap_or_default();
        return Err(format!("Login failed ({}): {}", status, body));
    }

    #[derive(serde::Deserialize)]
    struct LoginResponse {
        token: String,
        user: UserResponse,
    }
    #[derive(serde::Deserialize)]
    struct UserResponse {
        id: String,
        username: String,
    }

    let _login_res: LoginResponse = resp.json().await
        .map_err(|e| format!("Failed to parse login response: {}", e))?;

    Ok(())
}

#[tauri::command]
pub async fn server_connect(
    url: String,
    username: String,
    password: String,
    db: State<'_, Database>,
    sync_state: State<'_, SyncState>,
) -> Result<(), String> {
    let url = url.trim_end_matches('/').to_string();

    let client = auth::http_client()?;
    let login_url = format!("{}/api/auth/login", url);
    let payload = serde_json::json!({
        "username": username,
        "password": password,
    });

    let resp = client.post(&login_url)
        .timeout(std::time::Duration::from_secs(10))
        .json(&payload)
        .send()
        .await
        .map_err(|e| format!("Failed to connect to server: {}", e))?;

    if !resp.status().is_success() {
        let status = resp.status();
        let body = resp.text().await.unwrap_or_default();
        return Err(format!("Login failed ({}): {}", status, body));
    }

    #[derive(serde::Deserialize)]
    struct LoginResponse {
        token: Option<String>,
        access_token: Option<String>,
        refresh_token: Option<String>,
        #[serde(rename = "refreshToken")]
        refresh_token_camel: Option<String>,
        user: UserResponse,
    }
    #[derive(serde::Deserialize)]
    struct UserResponse {
        id: String,
        username: String,
    }

    let login_res: LoginResponse = resp.json().await
        .map_err(|e| format!("Failed to parse login response: {}", e))?;
    let login_token = login_res
        .token
        .or(login_res.access_token)
        .ok_or_else(|| "Missing access token in login response".to_string())?;
    let login_refresh = login_res.refresh_token.or(login_res.refresh_token_camel);

    auth::store_auth_tokens_optional(&db, &login_token, login_refresh.as_deref())?;
    auth::store_user_profile(
        &db,
        &login_res.user.id,
        &login_res.user.username,
        Some(&login_res.user.username),
        None,
        true,
        None,
        None,
    )?;

    {
        let conn = db.conn.lock().map_err(|e| e.to_string())?;
        crate::db::queries::set_sync_meta(&conn, "server_url", &url).map_err(|e| e.to_string())?;
    }

    *sync_state.server_url.lock().unwrap() = url;
    *sync_state.provider_mode.lock().unwrap() = crate::sync::provider::ProviderMode::Server;
    sync_state.is_connected.store(true, std::sync::atomic::Ordering::SeqCst);

    sync::start_sse_listener(&sync_state, db.inner().clone());

    Ok(())
}

#[tauri::command]
pub async fn server_disconnect(
    db: State<'_, Database>,
    sync_state: State<'_, SyncState>,
) -> Result<(), String> {
    sync::stop_sse_listener(&sync_state);

    auth::clear_auth(&db)?;

    *sync_state.provider_mode.lock().unwrap() = crate::sync::provider::ProviderMode::Local;
    sync_state.is_connected.store(false, std::sync::atomic::Ordering::SeqCst);

    Ok(())
}

#[derive(serde::Serialize)]
pub struct ServerStatus {
    pub connected: bool,
    pub url: String,
    pub user: Option<String>,
}

#[tauri::command]
pub async fn server_get_status(
    db: State<'_, Database>,
    sync_state: State<'_, SyncState>,
) -> Result<ServerStatus, String> {
    let mode = *sync_state.provider_mode.lock().unwrap();
    let connected = mode == crate::sync::provider::ProviderMode::Server
        && sync_state.is_connected.load(std::sync::atomic::Ordering::SeqCst);
    let url = sync_state.server_url.lock().unwrap().clone();
    
    let user = {
        let conn = db.conn.lock().map_err(|e| e.to_string())?;
        crate::db::queries::get_sync_meta(&conn, "user_name").unwrap_or(None)
    };

    Ok(ServerStatus {
        connected,
        url,
        user,
    })
}

#[tauri::command]
pub async fn server_get_track_lyrics(
    track_id: i64,
    db: State<'_, Database>,
    sync_state: State<'_, SyncState>,
) -> Result<Option<String>, String> {
    let mode = *sync_state.provider_mode.lock().unwrap();
    if mode != crate::sync::provider::ProviderMode::Server {
        return Ok(None);
    }
    let server_url = sync_state.server_url.lock().unwrap().clone();
    let path = format!("/api/tracks/{}/lyrics", track_id);
    let resp = auth::authenticated_request(&db, &server_url, "GET", &path, None).await?;
    #[derive(serde::Deserialize)]
    struct ServerLyricsResponse {
        lyrics: Option<String>,
    }
    let parsed: ServerLyricsResponse =
        serde_json::from_str(&resp).map_err(|e| format!("Failed to parse server lyrics: {}", e))?;
    Ok(parsed.lyrics)
}

#[tauri::command]
pub async fn server_trigger_scan(
    db: State<'_, Database>,
    sync_state: State<'_, SyncState>,
) -> Result<(), String> {
    let mode = *sync_state.provider_mode.lock().unwrap();
    if mode != crate::sync::provider::ProviderMode::Server {
        return Err("Not connected to a custom server".to_string());
    }
    let server_url = sync_state.server_url.lock().unwrap().clone();
    let _ = auth::authenticated_request(&db, &server_url, "POST", "/api/library/scan", None).await?;
    Ok(())
}

#[tauri::command]
pub async fn server_get_stats(
    db: State<'_, Database>,
    sync_state: State<'_, SyncState>,
) -> Result<serde_json::Value, String> {
    let mode = *sync_state.provider_mode.lock().unwrap();
    if mode != crate::sync::provider::ProviderMode::Server {
        return Err("Not connected to a custom server".to_string());
    }
    let server_url = sync_state.server_url.lock().unwrap().clone();
    let resp = auth::authenticated_request(&db, &server_url, "GET", "/api/stats", None).await?;
    serde_json::from_str(&resp).map_err(|e| format!("Failed to parse server stats: {}", e))
}
