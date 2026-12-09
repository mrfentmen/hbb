//! Port of `plugins/platforms/discord/adapter_media.py` (pinned `a6d60ed`).
//!
//! PARITY: Discord's local/remote media delivery rules — the 20 MiB attachment floor with a
//! boost-raised guild cap, the preflight that rejects a doomed upload before it reaches the
//! channel, Ogg/Opus duration from page granules, native voice messages (flags 8192) when the
//! bytes are or become Ogg/Opus, plain named attachments otherwise, and the image-batch skip of
//! oversized local files so their siblings still reach the channel.
//!
//! Divergences: upstream is async and calls discord.py/aiohttp/ffmpeg directly. This crate has
//! no such dependencies in its frozen manifest, so the network/file/transcode edges are
//! caller-supplied seams ([`plan_voice`] takes a transcoder; [`VoicePayload::json`] builds the
//! raw POST body the transport sends). No seam has a default success path. The two English
//! notices are carried verbatim from `locales/en.yaml`, which upstream resolves through i18n.

use serde_json::json;
use std::path::{Path, PathBuf};

/// Discord's platform-wide attachment default since 2026-09-03 (issue #50846).
pub const DISCORD_DEFAULT_UPLOAD_LIMIT_BYTES: u64 = 20 * 1024 * 1024;
/// A long reply file stays below the smallest attachment cap Discord has had (8 MiB).
pub const DISCORD_REPLY_FILE_MAX_BYTES: u64 = 7 * 1024 * 1024;
/// Ogg/Opus granule positions always count 48 kHz samples (RFC 7845 §4).
const OPUS_GRANULE_RATE: f64 = 48_000.0;

const UPLOAD_TOO_LARGE: &str = "⚠️ Could not attach `{filename}` — {size_mb} MB exceeds Discord's {limit_mb} MB upload limit for this channel. Compress the file or share a link instead.";
const IMAGE_SKIPPED_TOO_LARGE: &str =
    "⚠️ Skipped `{filename}` — {size_mb} MB exceeds Discord's {limit_mb} MB upload limit.";

fn le_i64(data: &[u8]) -> i64 {
    let mut bytes = [0u8; 8];
    bytes.copy_from_slice(&data[..8]);
    i64::from_le_bytes(bytes)
}

fn le_u16(data: &[u8]) -> u16 {
    u16::from_le_bytes([data[0], data[1]])
}

/// Playback seconds of an Ogg/Opus stream: the last page granule minus the OpusHead pre-skip.
/// Page headers are walked by their segment tables, so an `OggS` byte run inside packet data is
/// never mistaken for a page. `None` for anything that is not Ogg/Opus or has no usable granule.
pub fn ogg_opus_duration(data: &[u8]) -> Option<f64> {
    if data.len() < 27 || &data[..4] != b"OggS" {
        return None;
    }
    let head = 27 + data[26] as usize;
    if data.get(head..head + 8) != Some(&b"OpusHead"[..]) || data.len() < head + 12 {
        return None;
    }
    let pre_skip = le_u16(&data[head + 10..head + 12]) as i64;
    let mut granule = None;
    let mut pos = 0usize;
    while data.get(pos..pos + 4) == Some(&b"OggS"[..]) && pos + 27 <= data.len() {
        let body_start = pos + 27 + data[pos + 26] as usize;
        if body_start > data.len() {
            break;
        }
        let page_granule = le_i64(&data[pos + 6..pos + 14]);
        if page_granule != -1 {
            granule = Some(page_granule);
        }
        pos = body_start
            + data[pos + 27..body_start]
                .iter()
                .map(|&n| n as usize)
                .sum::<usize>();
    }
    let secs = (granule? - pre_skip) as f64 / OPUS_GRANULE_RATE;
    (secs > 0.0).then_some(secs)
}

/// Effective attachment cap: a boost-aware guild value, never below the platform default.
pub fn upload_limit_bytes(guild_filesize_limit: Option<u64>) -> u64 {
    guild_filesize_limit
        .filter(|limit| *limit > 0)
        .map_or(DISCORD_DEFAULT_UPLOAD_LIMIT_BYTES, |limit| {
            limit.max(DISCORD_DEFAULT_UPLOAD_LIMIT_BYTES)
        })
}

/// The failed preflight result: the caller-facing error and the in-channel notice.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UploadReject {
    pub error: String,
    pub notice: String,
}

fn mb(value: u64) -> f64 {
    value as f64 / (1024.0 * 1024.0)
}

fn fill(template: &str, filename: &str, size_mb: f64, limit_mb: f64) -> String {
    template
        .replace("{filename}", filename)
        .replace("{size_mb}", &format!("{size_mb:.1}"))
        .replace("{limit_mb}", &format!("{limit_mb:.0}"))
}

/// `Some` when the file cannot be uploaded: no doomed 413 round-trip, with a notice that names
/// the file, its size and the channel limit. `None` when the file may be uploaded.
pub fn preflight_upload(file_size: u64, filename: &str, limit: u64) -> Option<UploadReject> {
    if file_size <= limit {
        return None;
    }
    let size_mb = mb(file_size);
    let limit_mb = mb(limit);
    Some(UploadReject {
        error: format!(
            "File too large for Discord upload: {filename} is {size_mb:.1} MB (limit {limit_mb:.0} MB)"
        ),
        notice: fill(UPLOAD_TOO_LARGE, filename, size_mb, limit_mb),
    })
}

/// Skip notice for one oversized image in a batch; siblings are still uploaded.
pub fn image_skipped_notice(filename: &str, size: u64, limit: u64) -> String {
    fill(IMAGE_SKIPPED_TOO_LARGE, filename, mb(size), mb(limit))
}

/// Number of `send(content)` messages the formatted reply becomes at `max_len` per message.
pub fn reply_message_count(formatted_len: usize, max_len: usize) -> usize {
    if formatted_len <= max_len {
        1
    } else {
        formatted_len.div_ceil(max_len)
    }
}

const BASE64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Standard base64 with padding (upstream `base64.b64encode`); no dependency needed for the
/// 256-byte constant waveform and the small voice payloads this module builds.
fn base64(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = chunk.get(1).copied().unwrap_or(0) as u32;
        let b2 = chunk.get(2).copied().unwrap_or(0) as u32;
        let word = (b0 << 16) | (b1 << 8) | b2;
        out.push(BASE64[((word >> 18) & 63) as usize] as char);
        out.push(BASE64[((word >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 {
            BASE64[((word >> 6) & 63) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            BASE64[(word & 63) as usize] as char
        } else {
            '='
        });
    }
    out
}

/// The raw `POST /channels/{id}/messages` body for a native voice message.
#[derive(Debug, Clone, PartialEq)]
pub struct VoicePayload {
    pub data: Vec<u8>,
    pub duration_secs: f64,
    pub waveform: String,
    pub reply_to: Option<String>,
}

impl VoicePayload {
    pub fn new(data: Vec<u8>, duration_secs: f64, reply_to: Option<&str>) -> Self {
        Self {
            data,
            duration_secs: (duration_secs * 100.0).round() / 100.0,
            waveform: base64(&[128; 256]),
            reply_to: reply_to.map(str::to_string),
        }
    }

    /// `payload_json` exactly as upstream builds it (voice flag 8192, attachment id "0").
    pub fn json(&self) -> String {
        let mut payload = json!({
            "flags": 8192,
            "attachments": [{
                "id": "0",
                "filename": "voice-message.ogg",
                "duration_secs": self.duration_secs,
                "waveform": self.waveform,
            }],
        });
        if let Some(reply_to) = &self.reply_to {
            payload["message_reference"] = json!({
                "message_id": reply_to,
                "fail_if_not_exists": false,
            });
        }
        payload.to_string()
    }
}

/// What the adapter must hand to the transport after reading the audio path.
#[derive(Debug, Clone, PartialEq)]
pub enum VoicePlan {
    /// Plain audio: keep the real name and bytes; Discord renders its own inline player.
    Attachment { path: PathBuf, filename: String },
    /// Voice intent with Ogg/Opus bytes: post a native voice message.
    Voice(VoicePayload),
}

/// Decide how audio is delivered. `is_voice = Some(false)` is a media dispatch's plain audio
/// attachment; `Some(true)` (or `None`, auto-TTS) is voice intent. When the bytes are not Ogg/Opus
/// the caller's transcoder is tried; no transcode leaves a named attachment, never a mislabelled
/// voice note. The caller owns cleanup of any temporary transcode file.
pub fn plan_voice(
    is_voice: Option<bool>,
    path: &Path,
    reply_to: Option<&str>,
    transcode: impl FnOnce(&Path) -> Option<Vec<u8>>,
) -> Result<VoicePlan, String> {
    if !path.exists() {
        return Err(format!("Audio file not found: {}", path.display()));
    }
    let data = std::fs::read(path).map_err(|e| e.to_string())?;
    let filename = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    if is_voice == Some(false) {
        return Ok(VoicePlan::Attachment {
            path: path.to_path_buf(),
            filename,
        });
    }
    if let Some(duration) = ogg_opus_duration(&data) {
        return Ok(VoicePlan::Voice(VoicePayload::new(
            data, duration, reply_to,
        )));
    }
    if let Some(converted) = transcode(path) {
        if let Some(duration) = ogg_opus_duration(&converted) {
            return Ok(VoicePlan::Voice(VoicePayload::new(
                converted, duration, reply_to,
            )));
        }
    }
    Ok(VoicePlan::Attachment {
        path: path.to_path_buf(),
        filename,
    })
}

/// One existing local image and its real byte size (the caller stats the path).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalImage {
    pub path: PathBuf,
    pub size: u64,
}

/// Per-chunk outcome for local `file://` images: accepted paths and the skip notices that must
/// still reach the channel so an oversized image is never dropped silently.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImagePlan {
    pub accepted: Vec<PathBuf>,
    pub skipped: Vec<String>,
}

/// Skip an oversized local image before a 413 can drop it and its siblings into the fallback
/// path. Missing/unreadable paths are filtered by the caller and do not produce a notice.
pub fn plan_local_images(images: &[LocalImage], limit: u64) -> ImagePlan {
    let mut accepted = Vec::new();
    let mut skipped = Vec::new();
    for image in images {
        let filename = image
            .path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        if image.size > limit {
            skipped.push(image_skipped_notice(&filename, image.size, limit));
        } else {
            accepted.push(image.path.clone());
        }
    }
    ImagePlan { accepted, skipped }
}
