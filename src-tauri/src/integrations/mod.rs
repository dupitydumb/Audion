#[cfg(desktop)]
pub mod cli;
#[cfg(desktop)]
pub mod context_menu;
#[cfg(desktop)]
pub mod discord;
#[cfg(target_os = "ios")]
pub mod ios_audio;
#[cfg(target_os = "ios")]
pub mod ios_folder;
#[cfg(target_os = "linux")]
pub mod linux;
#[cfg(desktop)]
pub mod notifications;
#[cfg(desktop)]
pub mod smtc;
#[cfg(desktop)]
pub mod window;
#[cfg(desktop)]
pub mod windows_thumbar;