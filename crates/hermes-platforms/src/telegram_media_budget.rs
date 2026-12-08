//! Size-scaled budgets for one Telegram media upload, shared by the gateway
//! adapter and the standalone sender.
//!
//! PARITY: `plugins/platforms/telegram/telegram_media_budget.py` @ a6d60ed,
//! with the two `gateway/platforms/helpers.py` functions it imports. A
//! self-hosted Bot API server answers `sendDocument`/`sendVideo` only after the
//! whole body reached Telegram, so the transfer is part of time-to-first-byte;
//! fixed budgets cancel an upload that is still draining and the user retries
//! into a duplicate. Only payloads with an on-disk size get more time.

use std::collections::HashMap;
use std::fs::{self, File};
use std::path::PathBuf;

/// Slowest uplink the budgets still cover, in bytes per second.
pub const MIN_UPLOAD_RATE: f64 = 128.0 * 1024.0;
/// Wall-clock ceiling for a widened send deadline, in seconds.
pub const DEADLINE_MAX: f64 = 3600.0;
/// `sendVideo` transcodes before answering, outlasting the 20s general read timeout.
pub const MEDIA_READ_TIMEOUT: f64 = 60.0;
/// Matches `telegram_network.ptb_request_kwargs()["media_write_timeout"]`.
pub const MEDIA_WRITE_TIMEOUT: f64 = 60.0;

/// Bot API media payload keys, in upstream order; caption and filename are excluded.
const MEDIA_KEYS: [&str; 9] = [
    "animation",
    "audio",
    "document",
    "photo",
    "sticker",
    "video",
    "video_note",
    "voice",
    "thumbnail",
];

/// One payload value of a Bot API media call.
#[derive(Debug)]
pub enum MediaSource {
    /// Local path: its metadata size is the transfer size.
    Path(PathBuf),
    /// Open file handle: its `fstat` size is the transfer size.
    File(File),
    /// URL, Telegram file id, or in-memory buffer: no on-disk size.
    Opaque,
}

impl MediaSource {
    fn on_disk_bytes(&self) -> u64 {
        match self {
            Self::Path(path) => fs::metadata(path).map_or(0, |meta| meta.len()),
            Self::File(file) => file.metadata().map_or(0, |meta| meta.len()),
            Self::Opaque => 0,
        }
    }
}

/// Per-request timeout kwargs; `write_timeout` is absent when nothing is on disk.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MediaTimeouts {
    pub read_timeout: f64,
    pub write_timeout: Option<f64>,
}

/// Payload values of a media call, in `MEDIA_KEYS` order, with `None` for
/// missing keys. Caption and filename never appear.
pub fn media_sources(kwargs: &HashMap<String, MediaSource>) -> Vec<Option<&MediaSource>> {
    MEDIA_KEYS.iter().map(|key| kwargs.get(*key)).collect()
}

/// `(per-request timeouts, wall-clock deadline)` for one upload of `sources`.
/// The on-disk total at [`MIN_UPLOAD_RATE`] widens both budgets and the
/// deadline by 1.5x that transfer time, capped at [`DEADLINE_MAX`].
pub fn scaled_budgets(
    sources: impl IntoIterator<Item = Option<&MediaSource>>,
    deadline: f64,
    read_timeout: f64,
) -> (MediaTimeouts, f64) {
    let bytes: u64 = sources
        .into_iter()
        .map(|source| source.map_or(0, MediaSource::on_disk_bytes))
        .sum();
    let extra = bytes as f64 / MIN_UPLOAD_RATE;
    if extra <= 0.0 {
        return (
            MediaTimeouts {
                read_timeout,
                write_timeout: None,
            },
            deadline,
        );
    }
    (
        MediaTimeouts {
            read_timeout: read_timeout + extra,
            write_timeout: Some(MEDIA_WRITE_TIMEOUT + extra),
        },
        deadline.max((deadline + 1.5 * extra).min(DEADLINE_MAX)),
    )
}
