// Music folder management and scanner cleanup helpers
use rusqlite::{params, Connection, Result};
use std::path::Path;

// Music folder operations
pub fn add_music_folder(conn: &Connection, path: &str) -> Result<i64> {
    conn.execute(
        "INSERT OR IGNORE INTO music_folders (path, last_scanned) VALUES (?1, CURRENT_TIMESTAMP)",
        [path],
    )?;
    Ok(conn.last_insert_rowid())
}

/// Returns true if the folder was registered, false if it was already covered.
pub fn register_music_folder(conn: &Connection, path: &str) -> Result<bool> {
    let existing = {
        let mut stmt = conn.prepare("SELECT path FROM music_folders")?;
        let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
        let mut v = Vec::new();
        for r in rows { v.push(r?); }
        v
    };

    // If any existing folder is a parent
    if existing.iter().any(|f| Path::new(path).starts_with(Path::new(f))) {
        return Ok(false);
    }

    // Remove any existing folders that are subfolders of the new path
    for f in existing.iter().filter(|f| Path::new(f).starts_with(Path::new(path))) {
        conn.execute("DELETE FROM music_folders WHERE path = ?1", [f])?;
    }

    conn.execute(
        "INSERT OR IGNORE INTO music_folders (path, last_scanned) VALUES (?1, CURRENT_TIMESTAMP)",
        [path],
    )?;

    Ok(true)
}

pub fn get_music_folders(conn: &Connection) -> Result<Vec<String>> {
    let mut stmt = conn.prepare("SELECT path FROM music_folders ORDER BY path")?;
    let rows = stmt.query_map([], |row| row.get(0))?;
    let mut folders = Vec::new();
    for folder in rows {
        folders.push(folder?);
    }
    Ok(folders)
}

pub fn remove_music_folder(conn: &Connection, path: &str) -> Result<()> {
    conn.execute("DELETE FROM music_folders WHERE path = ?1", [path])?;
    Ok(())
}

/// remove a registered music folder and delete every track under it
/// plus albums left with no remaining tracks
/// a single transaction with one bulk DELETE
/// returns the number of tracks deleted
pub fn remove_folder_with_tracks(conn: &Connection, folder_path: &str) -> Result<usize> {
    // escape existing SQL LIKE wildcards in the folder path itself
    // then match either the folder exactly or anything under it via a path separator boundary
    fn escape_like(s: &str) -> String {
        s.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_")
    }
    let escaped = escape_like(folder_path);
    let pattern_children = format!("{}/%", escaped);
    // under ESCAPE '\', a bare "\%" is read as an escaped literal
    // percent sign, not "backslash + wildcard" => so the separator
    // backslash itself must be escaped (\\) to keep % as a wildcard
    let pattern_children_win = format!("{}\\\\%", escaped);

    let tx = conn.unchecked_transaction()?;

    let deleted = tx.execute(
        "DELETE FROM tracks WHERE path = ?1 \
         OR path LIKE ?2 ESCAPE '\\' \
         OR path LIKE ?3 ESCAPE '\\'",
        params![folder_path, pattern_children, pattern_children_win],
    )?;

    tx.execute(
        "DELETE FROM music_folders WHERE path = ?1",
        params![folder_path],
    )?;

    cleanup_empty_albums(&tx)?;

    tx.commit()?;

    Ok(deleted)
}

pub fn update_folder_last_scanned(conn: &Connection, path: &str) -> Result<()> {
    conn.execute(
        "UPDATE music_folders SET last_scanned = CURRENT_TIMESTAMP WHERE path = ?1",
        [path],
    )?;
    Ok(())
}

fn escape_like_pattern(s: &str) -> String {
    s.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_")
}

// Cleanup local tracks that no longer exist on filesystem
pub fn cleanup_deleted_tracks(conn: &Connection, folder_paths: &[String]) -> Result<usize> {
    if folder_paths.is_empty() {
        return Ok(0);
    }

    // Match each folder using escaped LIKE patterns with path separator boundaries
    // and restrict strictly to local tracks so external/streaming tracks are never purged.
    let mut conditions = Vec::with_capacity(folder_paths.len());
    let mut params = Vec::with_capacity(folder_paths.len() * 3);
    for (i, folder) in folder_paths.iter().enumerate() {
        let trimmed = folder.trim_end_matches(|c| c == '/' || c == '\\');
        let escaped = escape_like_pattern(trimmed);
        let idx = i * 3 + 1;
        conditions.push(format!(
            "(path = ?{} OR path LIKE ?{} ESCAPE '\\' OR path LIKE ?{} ESCAPE '\\')",
            idx,
            idx + 1,
            idx + 2
        ));
        params.push(trimmed.to_string());
        params.push(format!("{}/%", escaped));
        params.push(format!("{}\\\\%", escaped));
    }
    let query = format!(
        "SELECT id, path FROM tracks WHERE (source_type IS NULL OR source_type = 'local') AND ({})",
        conditions.join(" OR ")
    );

    let mut stmt = conn.prepare(&query)?;
    let track_rows = stmt.query_map(rusqlite::params_from_iter(params.iter()), |row| {
        Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
    })?;

    let mut deleted_count = 0;
    for track_result in track_rows {
        let (id, path) = track_result?;
        if !std::path::Path::new(&path).exists() {
            // Track file doesn't exist, remove it
            conn.execute("DELETE FROM tracks WHERE id = ?1", [id])?;
            deleted_count += 1;
        }
    }

    Ok(deleted_count)
}

/// Cleanup albums that have no tracks associated with them
pub fn cleanup_empty_albums(conn: &Connection) -> Result<usize> {
    let deleted = conn.execute(
        "DELETE FROM albums WHERE id NOT IN (SELECT DISTINCT album_id FROM tracks WHERE album_id IS NOT NULL)",
        [],
    )?;
    Ok(deleted)
}

/// clears every album's artist column (and its album_artists rows)
/// via db::artists::sync_album_artists_for_album's own DELETE, triggered as each album gets re touched during re import) 
/// so the next scan rederives album artist using whatever AlbumArtistMode/split rules are currently active
/// call this once at the start of a rescan (alongside cleanup_deleted_tracks/cleanup_empty_albums)
pub fn reset_album_artist_assignments(conn: &Connection) -> Result<usize> {
    let updated = conn.execute("UPDATE albums SET artist = NULL", [])?;
    Ok(updated)
}

// ─── SQLite-backed Folder Browser Queries ────────────────────────────────────

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct FolderChildEntry {
    pub name: String,
    pub key: String,
    pub path: String,
    pub fs_path: String,
    pub total_tracks: usize,
    pub subfolder_count: usize,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct FolderBreadcrumb {
    pub name: String,
    pub key: String,
    pub path: String,
    pub fs_path: String,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct FolderChildrenResult {
    pub valid_trail: Vec<String>,
    pub breadcrumbs: Vec<FolderBreadcrumb>,
    pub current_name: String,
    pub current_fs_path: String,
    pub subfolders: Vec<FolderChildEntry>,
    pub tracks: Vec<super::models::Track>,
    pub total_tracks: usize,
    pub library_local_tracks: usize,
    pub hidden_remote_count: usize,
    pub downloaded_external_count: usize,
    pub total_library_tracks: usize,
}

struct ParsedFsPath {
    segments: Vec<String>,
    is_windows: bool,
    is_unc: bool,
    is_posix_absolute: bool,
}

struct InternalFolderNode {
    name: String,
    key: String,
    path: String,
    fs_path: String,
    subfolders: std::collections::HashMap<String, InternalFolderNode>,
    track_ids: Vec<i64>,
    total_tracks: usize,
}

fn is_uri_path(raw: &str) -> bool {
    let trimmed = raw.trim();
    if let Some(pos) = trimmed.find("://") {
        if pos > 0 {
            let scheme = &trimmed[..pos];
            let mut chars = scheme.chars();
            if let Some(first) = chars.next() {
                if first.is_ascii_alphabetic()
                    && chars.all(|c| c.is_ascii_alphanumeric() || c == '+' || c == '.' || c == '-')
                {
                    return true;
                }
            }
        }
    }
    false
}

fn is_windows_drive(s: &str) -> bool {
    let bytes = s.as_bytes();
    if bytes.len() < 2 || !bytes[0].is_ascii_alphabetic() || bytes[1] != b':' {
        return false;
    }
    bytes.len() == 2 || bytes[2] == b'/' || bytes[2] == b'\\'
}

fn parse_directory_path(raw_path: &str) -> ParsedFsPath {
    let mut cleaned = raw_path.trim().to_string();
    if cleaned.starts_with(r"\\?\UNC\") || cleaned.starts_with(r"\\?\unc\") {
        cleaned = format!(r"\\{}", &cleaned[8..]);
    } else if cleaned.starts_with(r"\\?\") {
        cleaned = cleaned[4..].to_string();
    }

    let is_unc = cleaned.starts_with(r"\\") || cleaned.starts_with("//");
    let is_win_drive = is_windows_drive(&cleaned);
    let is_windows = is_unc || is_win_drive || cleaned.contains('\\');
    let is_posix_absolute = !is_unc && !is_win_drive && cleaned.starts_with('/');

    let norm = if is_unc {
        let stripped = cleaned.trim_start_matches(|c| c == '\\' || c == '/');
        let replaced = stripped.replace('\\', "/");
        let collapsed = replaced
            .split('/')
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("/");
        format!("//{}", collapsed)
    } else {
        let replaced = cleaned.replace('\\', "/");
        let mut out = String::with_capacity(replaced.len());
        let mut prev_slash = false;
        for ch in replaced.chars() {
            if ch == '/' {
                if !prev_slash {
                    out.push('/');
                }
                prev_slash = true;
            } else {
                out.push(ch);
                prev_slash = false;
            }
        }
        out
    };

    let last_slash = match norm.rfind('/') {
        Some(idx) => idx,
        None => {
            return ParsedFsPath {
                segments: vec!["Root".to_string()],
                is_windows,
                is_unc,
                is_posix_absolute,
            };
        }
    };

    if is_posix_absolute && last_slash == 0 {
        return ParsedFsPath {
            segments: vec!["/".to_string()],
            is_windows: false,
            is_unc: false,
            is_posix_absolute: true,
        };
    }

    let dir = if is_unc {
        if last_slash <= 2 { "" } else { &norm[2..last_slash] }
    } else {
        &norm[..last_slash]
    };

    let mut parts: Vec<String> = dir
        .split('/')
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .collect();

    if parts.is_empty() {
        return ParsedFsPath {
            segments: vec![if is_posix_absolute { "/" } else { "Root" }.to_string()],
            is_windows,
            is_unc,
            is_posix_absolute,
        };
    }

    if is_unc && !parts.is_empty() {
        parts[0] = format!("//{}", parts[0]);
    }

    ParsedFsPath {
        segments: parts,
        is_windows,
        is_unc,
        is_posix_absolute,
    }
}

fn build_fs_path(segments: &[String], meta: &ParsedFsPath) -> String {
    if segments.is_empty() {
        return String::new();
    }
    if meta.is_unc {
        let server = segments[0].trim_start_matches("//");
        let mut all = Vec::with_capacity(segments.len());
        all.push(server);
        for seg in &segments[1..] {
            all.push(seg.as_str());
        }
        return format!(r"\\{}", all.join(r"\"));
    }
    if meta.is_windows {
        if segments.len() == 1 && segments[0].len() == 2 && segments[0].ends_with(':') {
            return format!(r"{}\", segments[0]);
        }
        return segments.join(r"\");
    }
    if meta.is_posix_absolute {
        if segments.len() == 1 && segments[0] == "/" {
            return "/".to_string();
        }
        return format!("/{}", segments.join("/"));
    }
    segments.join("/")
}

fn normalize_root_key_path(raw: &str) -> Option<String> {
    let trimmed = raw.trim().trim_end_matches(|c| c == '/' || c == '\\');
    if trimmed.is_empty() || is_uri_path(trimmed) {
        return None;
    }
    let parsed = parse_directory_path(&format!("{}/__placeholder__", trimmed));
    let key_path = parsed
        .segments
        .iter()
        .map(|s| if parsed.is_windows { s.to_lowercase() } else { s.clone() })
        .collect::<Vec<_>>()
        .join("/");
    Some(key_path)
}

fn build_lightweight_folder_tree(
    conn: &Connection,
    include_downloaded: bool,
) -> Result<(InternalFolderNode, usize, usize, usize)> {
    let registered_roots = get_music_folders(conn).unwrap_or_default();
    let registered_key_paths: std::collections::HashSet<String> = registered_roots
        .iter()
        .filter_map(|r| normalize_root_key_path(r))
        .collect();

    let mut root = InternalFolderNode {
        name: "Folders".to_string(),
        key: String::new(),
        path: String::new(),
        fs_path: String::new(),
        subfolders: std::collections::HashMap::new(),
        track_ids: Vec::new(),
        total_tracks: 0,
    };

    let mut total_library_tracks: usize = 0;
    let mut downloaded_external_count: usize = 0;

    let mut stmt = conn.prepare("SELECT id, path, source_type, local_src FROM tracks")?;
    let rows = stmt.query_map([], |row| {
        Ok((
            row.get::<_, i64>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, Option<String>>(2)?,
            row.get::<_, Option<String>>(3)?,
        ))
    })?;

    for row_res in rows {
        let (id, path, source_type, local_src) = row_res?;
        total_library_tracks += 1;

        let is_local = match source_type.as_deref() {
            None | Some("") | Some("local") => true,
            _ => false,
        };

        let effective_path: Option<String> = if is_local {
            let p = path.trim();
            if p.is_empty() || is_uri_path(p) {
                None
            } else {
                Some(p.to_string())
            }
        } else if let Some(ref lsrc) = local_src {
            let p = lsrc.trim();
            if !p.is_empty() && !is_uri_path(p) {
                downloaded_external_count += 1;
                if include_downloaded {
                    Some(p.to_string())
                } else {
                    None
                }
            } else {
                None
            }
        } else {
            None
        };

        let Some(fs_path_str) = effective_path else {
            continue;
        };

        let parsed = parse_directory_path(&fs_path_str);
        let mut cursor = &mut root;
        cursor.total_tracks += 1;
        let mut acc_key_path = String::new();
        let mut acc_display_segs: Vec<String> = Vec::with_capacity(parsed.segments.len());

        for seg in &parsed.segments {
            let seg_key = if parsed.is_windows {
                seg.to_lowercase()
            } else {
                seg.clone()
            };
            if acc_key_path.is_empty() {
                acc_key_path = seg_key.clone();
            } else {
                acc_key_path.push('/');
                acc_key_path.push_str(&seg_key);
            }
            acc_display_segs.push(seg.clone());

            let next_fs_path = build_fs_path(&acc_display_segs, &parsed);
            cursor = cursor
                .subfolders
                .entry(seg_key.clone())
                .or_insert_with(|| InternalFolderNode {
                    name: seg.clone(),
                    key: seg_key,
                    path: acc_key_path.clone(),
                    fs_path: next_fs_path,
                    subfolders: std::collections::HashMap::new(),
                    track_ids: Vec::new(),
                    total_tracks: 0,
                });
            cursor.total_tracks += 1;
        }
        cursor.track_ids.push(id);
    }

    // Collapse redundant single-child root chains unless a registered music root is reached
    let mut effective_root = root;
    while effective_root.track_ids.is_empty() && effective_root.subfolders.len() == 1 {
        if !effective_root.path.is_empty() && registered_key_paths.contains(&effective_root.path) {
            break;
        }
        let only_key = effective_root.subfolders.keys().next().cloned().unwrap();
        let child = effective_root.subfolders.remove(&only_key).unwrap();
        effective_root = child;
    }

    let hidden_remote_count = total_library_tracks.saturating_sub(effective_root.total_tracks);
    Ok((
        effective_root,
        total_library_tracks,
        hidden_remote_count,
        downloaded_external_count,
    ))
}

fn resolve_node<'a>(
    root: &'a InternalFolderNode,
    trail: &[String],
) -> (&'a InternalFolderNode, Vec<String>, Vec<FolderBreadcrumb>) {
    let mut cursor = root;
    let mut valid_trail = Vec::new();
    let mut breadcrumbs = Vec::new();
    for key in trail {
        if let Some(next) = cursor.subfolders.get(key) {
            valid_trail.push(key.clone());
            breadcrumbs.push(FolderBreadcrumb {
                name: next.name.clone(),
                key: next.key.clone(),
                path: next.path.clone(),
                fs_path: next.fs_path.clone(),
            });
            cursor = next;
        } else {
            break;
        }
    }
    (cursor, valid_trail, breadcrumbs)
}

fn collect_recursive_ids(node: &InternalFolderNode, out: &mut Vec<i64>) {
    out.extend_from_slice(&node.track_ids);
    let mut children: Vec<&InternalFolderNode> = node.subfolders.values().collect();
    children.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    for child in children {
        collect_recursive_ids(child, out);
    }
}

/// Query only the direct subfolders and direct tracks for a given folder trail without hydrating the entire library.
pub fn get_folder_children(
    conn: &Connection,
    trail: &[String],
    include_downloaded: bool,
) -> Result<FolderChildrenResult> {
    let (root, total_library_tracks, hidden_remote_count, downloaded_external_count) =
        build_lightweight_folder_tree(conn, include_downloaded)?;

    let library_local_tracks = root.total_tracks;
    let (current, valid_trail, breadcrumbs) = resolve_node(&root, trail);

    let mut subfolders: Vec<FolderChildEntry> = current
        .subfolders
        .values()
        .map(|child| FolderChildEntry {
            name: child.name.clone(),
            key: child.key.clone(),
            path: child.path.clone(),
            fs_path: child.fs_path.clone(),
            total_tracks: child.total_tracks,
            subfolder_count: child.subfolders.len(),
        })
        .collect();
    subfolders.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));

    let tracks = super::tracks::get_tracks_by_ids(conn, &current.track_ids)?;

    Ok(FolderChildrenResult {
        valid_trail,
        breadcrumbs,
        current_name: current.name.clone(),
        current_fs_path: current.fs_path.clone(),
        subfolders,
        tracks,
        total_tracks: current.total_tracks,
        library_local_tracks,
        hidden_remote_count,
        downloaded_external_count,
        total_library_tracks,
    })
}

/// Fetch all tracks recursively under a given folder trail (used for Play All / Shuffle / Queue / Context Menu).
pub fn get_folder_tracks_recursive(
    conn: &Connection,
    trail: &[String],
    include_downloaded: bool,
) -> Result<Vec<super::models::Track>> {
    let (root, _, _, _) = build_lightweight_folder_tree(conn, include_downloaded)?;
    let (current, _, _) = resolve_node(&root, trail);
    let mut ids = Vec::with_capacity(current.total_tracks);
    collect_recursive_ids(current, &mut ids);
    super::tracks::get_tracks_by_ids(conn, &ids)
}
