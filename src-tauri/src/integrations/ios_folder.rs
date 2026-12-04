//! iOS UIDocumentPickerViewController (UTTypeFolder) + security-scoped bookmark bridge.

use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_void};
use tokio::sync::oneshot;

type FolderPickCallback = extern "C" fn(context: *mut c_void, path: *const c_char);

unsafe extern "C" {
    fn audion_ios_pick_folder(context: *mut c_void, callback: FolderPickCallback);
    fn audion_ios_restore_folder_bookmarks();
    fn audion_ios_release_folder_bookmark(path: *const c_char);
}

extern "C" fn on_folder_picked(context: *mut c_void, path: *const c_char) {
    if context.is_null() {
        return;
    }
    let tx = unsafe { Box::from_raw(context as *mut oneshot::Sender<Option<String>>) };
    let selected = if path.is_null() {
        None
    } else {
        let s = unsafe { CStr::from_ptr(path) }.to_string_lossy().into_owned();
        if s.is_empty() { None } else { Some(s) }
    };
    let _ = tx.send(selected);
}

/// Restore security-scoped access for all previously picked music folders on iOS startup.
pub fn init() {
    unsafe {
        audion_ios_restore_folder_bookmarks();
    }
    tracing::info!("[iOS Folder] Restored security-scoped folder bookmarks");
}

/// Present the native iOS UIDocumentPickerViewController configured for folder selection.
pub async fn pick_folder() -> Result<Option<String>, String> {
    let (tx, rx) = oneshot::channel::<Option<String>>();
    let ctx = Box::into_raw(Box::new(tx)) as *mut c_void;
    unsafe {
        audion_ios_pick_folder(ctx, on_folder_picked);
    }
    rx.await
        .map_err(|_| "iOS folder picker channel closed unexpectedly".to_string())
}

/// Remove a saved security-scoped bookmark when a music folder is removed.
pub fn release_folder_bookmark(path: &str) {
    if let Ok(c_path) = CString::new(path) {
        unsafe {
            audion_ios_release_folder_bookmark(c_path.as_ptr());
        }
    }
}
