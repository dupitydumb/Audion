// Scanner module for file walking, metadata extraction, and cover storage
pub mod walker;
pub mod cue;
pub mod metadata;
pub mod tags;
pub mod cover_storage;
pub mod artist_parser;
pub mod watcher;
pub mod reconcile;

pub use walker::scan_directory;
pub use metadata::extract_metadata;
#[allow(unused_imports)]
pub use artist_parser::{split_artists, join_artists_for_display};