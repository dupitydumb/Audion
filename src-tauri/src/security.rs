// Security utilities for file operations
// Provides path validation, safe deletion (trash), and audit logging

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// Allowed directories for file operations
/// These are populated at runtime from the database music_folders table
static ALLOWED_DIRS: OnceLock<Vec<PathBuf>> = OnceLock::new();

/// Initialize allowed directories from music folders
pub fn init_allowed_dirs(dirs: Vec<PathBuf>) {
    let _ = ALLOWED_DIRS.set(dirs);
}

/// Add a directory to the allowed list (called when user adds a music folder)
pub fn add_allowed_dir(dir: PathBuf) {
    // Note: OnceLock doesn't support mutation, so we validate against DB instead
    log::info!("[SECURITY] Music folder added: {:?}", dir);
}

/// Validate that a path is within allowed directories
/// Returns true if the path is safe to operate on
pub fn is_safe_path(path: &Path) -> Result<bool, String> {
    // Canonicalize the path to resolve symlinks and ../ traversals
    let canonical = path.canonicalize().map_err(|e| {
        format!("Failed to canonicalize path {:?}: {}", path, e)
    })?;

    // Get allowed directories from the static, or return true if not initialized
    // (fallback for backward compatibility during transition)
    let allowed = match ALLOWED_DIRS.get() {
        Some(dirs) => dirs,
        None => {
            log::warn!("[SECURITY] Allowed directories not initialized, allowing operation");
            return Ok(true);
        }
    };

    // Check if the canonical path starts with any allowed directory
    for allowed_dir in allowed {
        if let Ok(allowed_canonical) = allowed_dir.canonicalize() {
            if canonical.starts_with(&allowed_canonical) {
                return Ok(true);
            }
        }
    }

    log::warn!(
        "[SECURITY] Path validation failed: {:?} is not within allowed directories",
        path
    );
    Ok(false)
}

/// Validate that a path is within a given list of allowed directories.
/// Returns true if the path is safe to operate on.
pub fn is_safe_path_in_dirs(path: &Path, allowed_dirs: &[PathBuf]) -> Result<bool, String> {
    if allowed_dirs.is_empty() {
        log::warn!("[SECURITY] No music folders configured; refusing path {:?}", path);
        return Ok(false);
    }

    let canonical = path.canonicalize().map_err(|e| {
        format!("Failed to canonicalize path {:?}: {}", path, e)
    })?;

    for allowed_dir in allowed_dirs {
        if let Ok(allowed_canonical) = allowed_dir.canonicalize() {
            if canonical.starts_with(&allowed_canonical) {
                return Ok(true);
            }
        }
    }

    log::warn!(
        "[SECURITY] Path validation failed: {:?} is not within allowed directories",
        path
    );
    Ok(false)
}

/// Safely delete a file by moving it to trash, validating against `allowed_dirs`.
/// Returns Ok(true) if successfully trashed, Ok(false) if file didn't exist.
pub fn safe_delete_file_in_dirs(path: &Path, allowed_dirs: &[PathBuf]) -> Result<bool, String> {
    if !path.exists() {
        log::debug!("[SECURITY] File does not exist, skipping deletion: {:?}", path);
        return Ok(false);
    }

    if !is_safe_path_in_dirs(path, allowed_dirs)? {
        return Err(format!(
            "Security: Cannot delete file outside configured music folders: {:?}",
            path
        ));
    }

    move_to_trash_or_delete(path)
}

fn move_to_trash_or_delete(path: &Path) -> Result<bool, String> {
    // Log the deletion attempt
    log::info!(
        "[AUDIT] File deletion requested: {:?} (moving to trash)",
        path
    );

    // On desktop, move to trash (never silently permanently delete if trash fails)
    #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
    {
        trash::delete(path).map_err(|e| {
            log::error!("[AUDIT] Failed to move file to trash: {:?} - {}", path, e);
            format!("Failed to move file to trash {:?}: {}", path, e)
        })?;
        log::info!("[AUDIT] File successfully moved to trash: {:?}", path);
        Ok(true)
    }

    // On Android, try SAF-scoped delete first, then fall back to std::fs::remove_file
    #[cfg(target_os = "android")]
    {
        match crate::android_auto::jni_bridge::delete_via_saf(path) {
            Some(true) => {
                log::info!("[AUDIT] File deleted via Android SAF: {:?}", path);
                return Ok(true);
            }
            Some(false) => {
                return Err(format!(
                    "Failed to delete file via Android SAF (not under a granted tree or permission denied): {:?}",
                    path
                ));
            }
            None => {}
        }
        std::fs::remove_file(path).map_err(|e| {
            format!("Failed to delete file {:?}: {}", path, e)
        })?;
        log::info!("[AUDIT] File permanently deleted: {:?}", path);
        Ok(true)
    }

    // On iOS (and other non-desktop, non-Android targets), delete directly - no trash API
    #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux", target_os = "android")))]
    {
        std::fs::remove_file(path).map_err(|e| {
            format!("Failed to delete file {:?}: {}", path, e)
        })?;
        log::info!("[AUDIT] File permanently deleted: {:?}", path);
        Ok(true)
    }
}

/// Safely delete a file by moving it to trash instead of permanent deletion
/// Returns Ok(true) if successfully trashed, Ok(false) if file didn't exist
pub fn safe_delete_file(path: &Path) -> Result<bool, String> {
    if !path.exists() {
        log::debug!("[SECURITY] File does not exist, skipping deletion: {:?}", path);
        return Ok(false);
    }

    // Validate path is within allowed directories
    if !is_safe_path(path)? {
        return Err(format!(
            "Security: Cannot delete file outside allowed directories: {:?}",
            path
        ));
    }

    move_to_trash_or_delete(path)
}

/// Batch validate multiple paths
pub fn validate_paths(paths: &[&Path]) -> Result<(), String> {
    for path in paths {
        if !is_safe_path(path)? {
            return Err(format!(
                "Security: Path {:?} is outside allowed directories",
                path
            ));
        }
    }
    Ok(())
}

/// Initialize the logger for audit trail
pub fn init_logger() {
    let _ = env_logger::builder()
        .filter_level(log::LevelFilter::Info)
        .filter_module("audion_lib::security", log::LevelFilter::Debug)
        .try_init();
}
