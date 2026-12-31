// Activity-related Tauri commands (liked tracks + play history)
use crate::db::{queries, Database};
use tauri::State;

// ============================================================================
// Liked Tracks commands
// ============================================================================

#[tauri::command]
pub async fn like_track(
    track_id: i64,
    sync_state: State<'_, crate::sync::SyncState>,
) -> Result<(), String> {
    let provider = sync_state.active_provider();
    provider.like_track(track_id).await
}

#[tauri::command]
pub async fn unlike_track(
    track_id: i64,
    sync_state: State<'_, crate::sync::SyncState>,
) -> Result<(), String> {
    let provider = sync_state.active_provider();
    provider.unlike_track(track_id).await
}

#[tauri::command]
pub async fn is_track_liked(
    track_id: i64,
    sync_state: State<'_, crate::sync::SyncState>,
) -> Result<bool, String> {
    let provider = sync_state.active_provider();
    provider.is_track_liked(track_id).await
}

#[tauri::command]
pub async fn get_liked_track_ids(
    sync_state: State<'_, crate::sync::SyncState>,
) -> Result<Vec<i64>, String> {
    let provider = sync_state.active_provider();
    provider.get_liked_track_ids().await
}

#[tauri::command]
pub async fn get_liked_tracks(
    sync_state: State<'_, crate::sync::SyncState>,
) -> Result<Vec<queries::Track>, String> {
    let provider = sync_state.active_provider();
    provider.get_liked_tracks().await
}

// ============================================================================
// Play History commands
// ============================================================================

#[tauri::command]
pub async fn record_play(
    track_id: i64,
    album_id: Option<i64>,
    duration_played: i64,
    db: State<'_, Database>,
) -> Result<(), String> {
    let conn = db.conn.lock().map_err(|e| e.to_string())?;
    let played_at = chrono::Utc::now();
    let sqlite_played_at = played_at.format("%Y-%m-%d %H:%M:%S").to_string();

    // Logged-in plays get a stable UUID so the local row and the pushed event
    // share one identity across devices.
    let remote_id = if queries::is_logged_in(&conn) {
        Some(format!("play_{}", uuid::Uuid::new_v4()))
    } else {
        None
    };

    match remote_id.as_deref() {
        Some(id) => queries::record_play_with_remote(
            &conn,
            track_id,
            album_id,
            duration_played,
            id,
            &sqlite_played_at,
        )
        .map_err(|e| e.to_string())?,
        None => queries::record_play(&conn, track_id, album_id, duration_played)
            .map_err(|e| e.to_string())?,
    }

    // Enqueue sync change
    if let Some(remote_id) = remote_id {
        if let Ok(Some(track)) = queries::get_track_by_id(&conn, track_id) {
            let track_hash = queries::build_track_hash_str(
                track.title.as_deref(),
                track.artist.as_deref(),
                track.album.as_deref(),
            );
            let payload = serde_json::json!({
                "trackHash": track_hash,
                "title": track.title,
                "artist": track.artist,
                "album": track.album,
                "duration": track.duration,
                "durationPlayed": duration_played,
                "sourceType": track.source_type,
                "externalId": track.external_id,
                "playedAt": played_at.to_rfc3339(),
                "coverUrl": queries::sanitize_sync_cover_url(track.cover_url.as_deref()),
            });

            let _ = queries::enqueue_sync_change(
                &conn,
                "play_history",
                &remote_id,
                "create",
                Some(&payload.to_string()),
            );
        }
    }

    Ok(())
}

#[tauri::command]
pub async fn get_top_tracks(
    limit: i32,
    db: State<'_, Database>,
    sync_state: State<'_, crate::sync::SyncState>,
) -> Result<Vec<queries::TrackWithCount>, String> {
    if let crate::sync::provider::ProviderMode::Server = *sync_state.provider_mode.lock().unwrap() {
        return Ok(vec![]);
    }
    let conn = db.conn.lock().map_err(|e| e.to_string())?;
    let mut tracks = queries::get_top_tracks(&conn, limit).map_err(|e| e.to_string())?;
    let server_url = sync_state.server_url.lock().unwrap().clone();
    let token = queries::get_sync_meta(&conn, "access_token").ok().flatten();
    for t in &mut tracks {
        crate::sync::provider::resolve_track(&mut t.track, &server_url, token.as_deref());
    }
    Ok(tracks)
}

#[tauri::command]
pub async fn get_top_albums(
    limit: i32,
    db: State<'_, Database>,
    sync_state: State<'_, crate::sync::SyncState>,
) -> Result<Vec<queries::AlbumWithCount>, String> {
    if let crate::sync::provider::ProviderMode::Server = *sync_state.provider_mode.lock().unwrap() {
        return Ok(vec![]);
    }
    let conn = db.conn.lock().map_err(|e| e.to_string())?;
    let mut albums = queries::get_top_albums(&conn, limit).map_err(|e| e.to_string())?;
    let server_url = sync_state.server_url.lock().unwrap().clone();
    let token = queries::get_sync_meta(&conn, "access_token").ok().flatten();
    for a in &mut albums {
        crate::sync::provider::resolve_album(&mut a.album, &server_url, token.as_deref());
    }
    Ok(albums)
}

#[tauri::command]
pub async fn get_recently_played(
    limit: i32,
    db: State<'_, Database>,
    sync_state: State<'_, crate::sync::SyncState>,
) -> Result<Vec<queries::Track>, String> {
    if let crate::sync::provider::ProviderMode::Server = *sync_state.provider_mode.lock().unwrap() {
        return Ok(vec![]);
    }
    let conn = db.conn.lock().map_err(|e| e.to_string())?;
    let mut tracks = queries::get_recently_played(&conn, limit).map_err(|e| e.to_string())?;
    let server_url = sync_state.server_url.lock().unwrap().clone();
    let token = queries::get_sync_meta(&conn, "access_token").ok().flatten();
    crate::sync::provider::resolve_tracks(&mut tracks, &server_url, token.as_deref());
    Ok(tracks)
}

#[tauri::command]
pub async fn get_top_artists(
    limit: i32,
    db: State<'_, Database>,
    sync_state: State<'_, crate::sync::SyncState>,
) -> Result<Vec<queries::ArtistWithCount>, String> {
    if let crate::sync::provider::ProviderMode::Server = *sync_state.provider_mode.lock().unwrap() {
        return Ok(vec![]);
    }
    let conn = db.conn.lock().map_err(|e| e.to_string())?;
    queries::get_top_artists(&conn, limit).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn get_stats_summary(
    db: State<'_, Database>,
    sync_state: State<'_, crate::sync::SyncState>,
) -> Result<queries::StatsSummary, String> {
    if let crate::sync::provider::ProviderMode::Server = *sync_state.provider_mode.lock().unwrap() {
        return Ok(queries::StatsSummary {
            total_plays: 0,
            total_duration_seconds: 0,
            top_artist: None,
            top_genre: None,
        });
    }
    let conn = db.conn.lock().map_err(|e| e.to_string())?;
    queries::get_stats_summary(&conn).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn get_track_affinity(
    track_ids: Vec<i64>,
    db: State<'_, Database>,
    sync_state: State<'_, crate::sync::SyncState>,
) -> Result<Vec<queries::TrackAffinity>, String> {
    if let crate::sync::provider::ProviderMode::Server = *sync_state.provider_mode.lock().unwrap() {
        return Ok(vec![]);
    }
    let conn = db.conn.lock().map_err(|e| e.to_string())?;
    queries::get_track_affinity(&conn, &track_ids).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn get_listening_insights(
    range: String,
    db: State<'_, Database>,
    sync_state: State<'_, crate::sync::SyncState>,
) -> Result<queries::ListeningInsights, String> {
    if let crate::sync::provider::ProviderMode::Server = *sync_state.provider_mode.lock().unwrap() {
        return Ok(queries::ListeningInsights {
            range,
            total_plays: 0,
            total_duration_seconds: 0,
            prev_plays: 0,
            prev_duration_seconds: 0,
            top_artist: None,
            top_artist_plays: 0,
            top_artists: vec![],
            daily_counts: vec![],
            hourly_counts: vec![0; 24],
            streak_days: 0,
            unique_artists: 0,
            new_artists_count: 0,
        });
    }
    let conn = db.conn.lock().map_err(|e| e.to_string())?;
    queries::get_listening_insights(&conn, &range).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn get_continue_listening(
    limit: i32,
    db: State<'_, Database>,
    sync_state: State<'_, crate::sync::SyncState>,
) -> Result<Vec<queries::Track>, String> {
    if let crate::sync::provider::ProviderMode::Server = *sync_state.provider_mode.lock().unwrap() {
        return Ok(vec![]);
    }
    let conn = db.conn.lock().map_err(|e| e.to_string())?;
    let mut tracks = queries::get_continue_listening(&conn, limit).map_err(|e| e.to_string())?;
    let server_url = sync_state.server_url.lock().unwrap().clone();
    let token = queries::get_sync_meta(&conn, "access_token").ok().flatten();
    crate::sync::provider::resolve_tracks(&mut tracks, &server_url, token.as_deref());
    Ok(tracks)
}

#[tauri::command]
pub async fn get_recently_added_albums(
    limit: i32,
    db: State<'_, Database>,
    sync_state: State<'_, crate::sync::SyncState>,
) -> Result<Vec<queries::Album>, String> {
    if let crate::sync::provider::ProviderMode::Server = *sync_state.provider_mode.lock().unwrap() {
        return Ok(vec![]);
    }
    let conn = db.conn.lock().map_err(|e| e.to_string())?;
    let mut albums = queries::get_recently_added_albums(&conn, limit).map_err(|e| e.to_string())?;
    let server_url = sync_state.server_url.lock().unwrap().clone();
    let token = queries::get_sync_meta(&conn, "access_token").ok().flatten();
    for a in &mut albums {
        crate::sync::provider::resolve_album(a, &server_url, token.as_deref());
    }
    Ok(albums)
}
