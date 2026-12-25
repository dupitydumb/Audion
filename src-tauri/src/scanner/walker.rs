// Directory walking and file discovery
use std::path::Path;
use walkdir::WalkDir;

// only containers symphonia can demux with the features in Cargo.toml
// formats without a decoder (ape, wv, mpc, spx, wma, dsf...) are left out on purpose
pub const SUPPORTED_EXTENSIONS: &[&str] = &[
    // mpeg audio
    "mp3", "mp2", "mp1",
    // lossless
    "flac", "alac", "wav", "wave", "aiff", "aif", "aifc", "afc", "caf",
    // ogg family
    "ogg", "oga", "opus",
    // mp4 family
    "m4a", "m4b", "m4p", "m4r", "mp4", "mov",
    // raw adts
    "aac",
    // matroska audio and webm
    "mka", "webm",
];

pub struct ScanResult {
    pub audio_files: Vec<String>,
    pub total_scanned: usize,
    pub errors: Vec<String>,
}

pub fn scan_directory(path: &str) -> ScanResult {
    use std::collections::HashSet;

    let mut raw_audio_files = Vec::new();
    let mut cue_files = Vec::new();
    let mut errors = Vec::new();
    let mut total_scanned = 0;

    for entry in WalkDir::new(path).follow_links(true) {
        let entry = match entry {
            Ok(entry) => entry,
            Err(e) => {
                // unreadable dir or file, link loop...
                tracing::warn!("[SCAN] walk error: {}", e);
                errors.push(format!("Walk error: {}", e));
                continue;
            }
        };
        let path = entry.path();
        
        if path.is_file() {
            total_scanned += 1;

            let is_cue = path
                .extension()
                .and_then(|ext| ext.to_str())
                .map(|ext| ext.eq_ignore_ascii_case("cue"))
                .unwrap_or(false);

            if is_cue {
                cue_files.push(path.to_path_buf());
            } else if is_supported_audio_file(path) {
                match path.to_str() {
                    Some(path_str) => raw_audio_files.push(path_str.to_string()),
                    None => errors.push(format!("Invalid path encoding: {:?}", path)),
                }
            }
        }
    }

    // Expand `.cue` sheets into virtual tracks and hide the monolithic parent image files
    // from duplicate indexing.
    let mut cue_covered_parents: HashSet<String> = HashSet::new();
    let mut cue_virtual_paths: Vec<String> = Vec::new();
    for cue_path in cue_files {
        match super::cue::parse_cue_file(&cue_path) {
            Ok(tracks) if !tracks.is_empty() => {
                for t in tracks {
                    let parent_key = t
                        .audio_file
                        .canonicalize()
                        .unwrap_or_else(|_| t.audio_file.clone())
                        .to_string_lossy()
                        .to_ascii_lowercase();
                    cue_covered_parents.insert(parent_key);
                    cue_virtual_paths.push(t.virtual_path.clone());
                    super::cue::cache_cue_track(t);
                }
            }
            Ok(_) => {}
            Err(e) => {
                tracing::warn!("[SCAN] CUE parse error for {:?}: {}", cue_path, e);
            }
        }
    }

    let mut audio_files: Vec<String> = if cue_covered_parents.is_empty() {
        raw_audio_files
    } else {
        raw_audio_files
            .into_iter()
            .filter(|f| {
                let key = Path::new(f)
                    .canonicalize()
                    .unwrap_or_else(|_| Path::new(f).to_path_buf())
                    .to_string_lossy()
                    .to_ascii_lowercase();
                !cue_covered_parents.contains(&key)
            })
            .collect()
    };
    audio_files.extend(cue_virtual_paths);

    ScanResult {
        audio_files,
        total_scanned,
        errors,
    }
}

pub fn is_supported_audio_file(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| SUPPORTED_EXTENSIONS.contains(&ext.to_lowercase().as_str()))
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_is_supported_audio_file() {
        assert!(is_supported_audio_file(Path::new("song.flac")));
        assert!(is_supported_audio_file(Path::new("song.FLAC")));
        assert!(is_supported_audio_file(Path::new("song.mp3")));
        assert!(is_supported_audio_file(Path::new("song.wav")));
        assert!(is_supported_audio_file(Path::new("song.ogg")));
        assert!(is_supported_audio_file(Path::new("song.m4a")));
        assert!(is_supported_audio_file(Path::new("song.M4A")));
        assert!(is_supported_audio_file(Path::new("song.aac")));
        assert!(is_supported_audio_file(Path::new("song.AAC")));
        assert!(is_supported_audio_file(Path::new("song.alac")));
        assert!(is_supported_audio_file(Path::new("song.ALAC")));
        for ext in ["mp2", "mp1", "wave", "aiff", "AIF", "aifc", "caf", "oga", "m4b", "mp4", "mov", "mka", "webm"] {
            assert!(is_supported_audio_file(Path::new(&format!("song.{ext}"))), "{ext}");
        }
        for ext in ["txt", "jpg", "cue", "m3u", "ape", "wv", "wma", "mkv"] {
            assert!(!is_supported_audio_file(Path::new(&format!("song.{ext}"))), "{ext}");
        }
        assert!(!is_supported_audio_file(Path::new("noext")));
    }
}
