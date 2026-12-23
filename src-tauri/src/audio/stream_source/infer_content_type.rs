use crate::audio::stream_source::is_http_url;

pub fn infer_content_type_extension(ct: &stream_download::http::ContentType) -> Option<String> {
    let ty = ct.r#type.to_ascii_lowercase();
    let subtype = ct.subtype.to_ascii_lowercase();
    match subtype.as_str() {
        "mp4" => Some(if ty == "video" { "mp4" } else { "m4a" }.to_string()),
        "m4a" | "x-m4a" | "m4b" | "quicktime" => Some("m4a".to_string()),
        "webm" => Some("webm".to_string()),
        "ogg" => Some("ogg".to_string()),
        "opus" => Some("opus".to_string()),
        "mpeg" => Some("mp3".to_string()),
        "flac" | "x-flac" => Some("flac".to_string()),
        "wav" | "x-wav" => Some("wav".to_string()),
        "matroska" | "x-matroska" => Some("mkv".to_string()),
        _ => None,
    }
}

/// HTTP streams that carry a muxed video track (e.g. YouTube itag 18). These are
/// opened progressively so playback can start before the whole video is downloaded.
pub fn is_muxed_video_stream(path_or_url: &str) -> bool {
    if !is_http_url(path_or_url) {
        return false;
    }
    let lower = path_or_url.to_ascii_lowercase();
    lower.contains("mime=video%2fmp4") || lower.contains("mime=video/mp4")
}