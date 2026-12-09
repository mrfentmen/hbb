//! Native attachment routing for cron's live-adapter lane
//! (`cron/scheduler_delivery_media.py` @ a6d60ed).
//!
//! The upstream module chooses a sender method from the file extension, reports
//! paths the media policy dropped, and turns a send outcome into either a
//! per-file error or an ambiguous-ack flag. Gateway adapter methods and the
//! asyncio loop are not in this crate, so a caller supplies them through
//! [`MediaDispatcher`]; nothing is defaulted or faked here. The path filter
//! runs in the gateway and its surviving paths are passed in as
//! [`MediaSendRequest::filtered_paths`].

use std::collections::HashSet;
use std::path::Path;

use serde_json::{Map, Value};

/// `_VIDEO_EXTS` (`cron/scheduler_delivery_media.py:8`).
const VIDEO_EXTS: [&str; 6] = [".mp4", ".mov", ".avi", ".mkv", ".webm", ".3gp"];
/// `_IMAGE_EXTS` (`cron/scheduler_delivery_media.py:9`).
const IMAGE_EXTS: [&str; 5] = [".jpg", ".jpeg", ".png", ".webp", ".gif"];
/// `_AUDIO_EXTS` (`gateway/platforms/base.py:49-52`).
const AUDIO_EXTS: [&str; 7] = [".ogg", ".opus", ".mp3", ".m2a", ".wav", ".m4a", ".flac"];
/// `_TELEGRAM_AUDIO_ATTACHMENT_EXTS` (`gateway/platforms/base.py:57`).
const TELEGRAM_AUDIO_ATTACHMENT_EXTS: [&str; 2] = [".mp3", ".m4a"];

/// Which adapter sender receives one attachment, and the keyword it takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaRoute {
    /// `send_voice` with `audio_path`, plus the `is_voice` flag.
    Voice { is_voice: bool },
    /// `send_video` with `video_path`.
    Video,
    /// `send_image_file` with `image_path`.
    Image,
    /// `send_document` with `file_path` (also used for forced documents).
    Document,
}

impl MediaRoute {
    /// Upstream adapter method name.
    pub fn method(&self) -> &'static str {
        match self {
            MediaRoute::Voice { .. } => "send_voice",
            MediaRoute::Video => "send_video",
            MediaRoute::Image => "send_image_file",
            MediaRoute::Document => "send_document",
        }
    }

    /// Keyword the adapter method takes for the path.
    pub fn path_key(&self) -> &'static str {
        match self {
            MediaRoute::Voice { .. } => "audio_path",
            MediaRoute::Video => "video_path",
            MediaRoute::Image => "image_path",
            MediaRoute::Document => "file_path",
        }
    }
}

/// Lower-cased `Path(path).suffix`, including the leading dot.
pub fn extension(path: &str) -> String {
    Path::new(path)
        .extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| format!(".{}", ext.to_ascii_lowercase()))
        .unwrap_or_default()
}

fn platform_name(platform: Option<&str>) -> String {
    platform.unwrap_or("").to_ascii_lowercase()
}

/// `should_send_media_as_audio` (`gateway/platforms/base.py:198-208`).
pub fn should_send_media_as_audio(platform: Option<&str>, ext: &str, is_voice: bool) -> bool {
    let ext = ext.to_ascii_lowercase();
    if !AUDIO_EXTS.contains(&ext.as_str()) {
        return false;
    }
    if platform_name(platform) != "telegram" {
        return true;
    }
    is_voice || TELEGRAM_AUDIO_ATTACHMENT_EXTS.contains(&ext.as_str())
}

/// Extension routing from the send loop (`scheduler_delivery_media.py:42-50`).
pub fn route_media(
    platform: Option<&str>,
    path: &str,
    is_voice: bool,
    force_document: bool,
) -> MediaRoute {
    let ext = extension(path);
    if should_send_media_as_audio(platform, &ext, is_voice) {
        MediaRoute::Voice { is_voice }
    } else if VIDEO_EXTS.contains(&ext.as_str()) {
        MediaRoute::Video
    } else if IMAGE_EXTS.contains(&ext.as_str()) && !force_document {
        MediaRoute::Image
    } else {
        MediaRoute::Document
    }
}

/// Outcome of one native attachment send.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SendResult {
    pub success: bool,
    pub error: Option<String>,
    /// The send landed but its acknowledgement was lost; never retry it.
    pub ambiguous_ack: bool,
}

/// Gateway-side adapter and event-loop seam. `None` means the loop is gone and
/// no further attachment may be dispatched (upstream's `future is None`).
pub trait MediaDispatcher {
    fn platform(&self) -> Option<&str>;

    fn dispatch(
        &self,
        route: MediaRoute,
        chat_id: &str,
        media_path: &str,
        is_voice: bool,
        metadata: Option<&Map<String, Value>>,
    ) -> Option<SendResult>;
}

/// Inputs to one delivery, grouped to keep the send function small.
pub struct MediaSendRequest<'a> {
    pub chat_id: &'a str,
    pub media_files: &'a [(String, bool)],
    pub metadata: Option<&'a Map<String, Value>>,
    /// Explicit platform wins; otherwise the dispatcher's platform is used.
    pub platform: Option<&'a str>,
    /// `[[as_document]]`: send images as documents, unrecompressed.
    pub force_document: bool,
    /// Paths that survived the gateway's media path filter.
    pub filtered_paths: &'a HashSet<String>,
}

fn note_target_error(job_id: &str, message: &str, errors: &mut Vec<String>) {
    log::warn!("Job '{job_id}': {message}");
    errors.push(message.to_owned());
}

/// Port of `_send_media_via_adapter`. Returns one error string per dropped or
/// failed attachment, and stamps `job["_media_ack_lost"]` on an ambiguous ack.
pub fn send_media_via_adapter(
    dispatcher: &dyn MediaDispatcher,
    request: &MediaSendRequest<'_>,
    job: &mut Map<String, Value>,
) -> Vec<String> {
    let job_id = job
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or("?")
        .to_owned();
    let mut errors = Vec::new();
    for (raw_path, _) in request.media_files {
        if !request.filtered_paths.contains(raw_path) {
            errors.push(format!(
                "attachment dropped by media path policy: {raw_path}"
            ));
        }
    }
    let route_platform = request.platform.or_else(|| dispatcher.platform());
    for (media_path, is_voice) in request.media_files {
        if !request.filtered_paths.contains(media_path) {
            continue;
        }
        let route = route_media(
            route_platform,
            media_path,
            *is_voice,
            request.force_document,
        );
        let Some(result) = dispatcher.dispatch(
            route,
            request.chat_id,
            media_path,
            *is_voice,
            request.metadata,
        ) else {
            note_target_error(
                &job_id,
                &format!("cannot send media {media_path}: gateway loop unavailable"),
                &mut errors,
            );
            return errors;
        };
        if result.success && result.ambiguous_ack {
            job.insert("_media_ack_lost".to_owned(), Value::Bool(true));
        } else if !result.success {
            let detail = result.error.unwrap_or_else(|| "unknown".to_owned());
            note_target_error(
                &job_id,
                &format!("media send failed for {media_path}: {detail}"),
                &mut errors,
            );
        }
    }
    errors
}
