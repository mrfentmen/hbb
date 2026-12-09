//! Bot short description as an opt-in online/offline indicator (@ `a6d60ed`).
//!
//! PARITY: `plugins/platforms/telegram/telegram_status_indicator.py` — the operator's own short
//! description is captured once, before the first status write, and kept per bot in a JSON file
//! in the adapter's profile home. A crash leaves a status text live; a later boot must not mistake
//! it for the operator's text. Turning the indicator off restores the captured text once.
//!
//! Divergences: upstream is async and logs through the adapter logger; here the bot seam is
//! synchronous, errors are swallowed by [`set_status_indicator`], and the caller owns logging.
//! `read_json_or_empty` and `atomic_json_write` are rebuilt from std (BOM-tolerant object read,
//! temp file + fsync + rename); no crate env reads are needed — the caller passes the home path.

use serde_json::{Map, Value};
use std::collections::BTreeSet;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// Upstream `_STATE_FILE`, kept in the adapter's `_update_receipt_dir`.
pub const STATE_FILE: &str = "telegram_status_description.json";
/// Upstream `_TELEGRAM_SHORT_DESCRIPTION_CAP`: Telegram's short-description limit.
pub const DESCRIPTION_CAP: usize = 120;

/// The bot API surface this module touches: identity plus the short description.
/// Errors carry already-redacted text; the caller never puts credentials in them.
pub trait ShortDescriptionBot {
    fn key(&self) -> String;
    fn get_short_description(&self) -> Result<String, String>;
    fn set_short_description(&self, text: &str) -> Result<(), String>;
}

/// Upstream adapter fields the hook reads, plus the per-instance capture flag.
pub struct StatusIndicator {
    pub state_dir: PathBuf,
    pub enabled: bool,
    pub online_text: String,
    pub offline_text: String,
    capture_saved: bool,
}

impl StatusIndicator {
    pub fn new(state_dir: impl Into<PathBuf>, enabled: bool) -> Self {
        Self {
            state_dir: state_dir.into(),
            enabled,
            online_text: "Online".to_string(),
            offline_text: "Offline".to_string(),
            capture_saved: false,
        }
    }

    fn state_path(&self) -> PathBuf {
        self.state_dir.join(STATE_FILE)
    }

    fn text(&self, online: bool) -> String {
        let raw = if online {
            &self.online_text
        } else {
            &self.offline_text
        };
        truncate(raw)
    }

    fn is_ours(&self, entry: &Map<String, Value>, live: &str) -> bool {
        let written = entry
            .get("written")
            .and_then(Value::as_array)
            .is_some_and(|texts| texts.iter().any(|text| text.as_str() == Some(live)));
        written || live == self.text(true) || live == self.text(false)
    }

    /// Upstream `_capture_original`: remember the operator's text, then record both status
    /// strings before writing either one. A failed read or save leaves no write behind.
    fn capture_original(&self, bot: &dyn ShortDescriptionBot) -> Result<(), String> {
        let live = bot.get_short_description()?;
        let key = bot.key();
        let mut data = read_captures(&self.state_path());
        let mut entry = data
            .get(&key)
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        if !self.is_ours(&entry, &live) {
            entry.insert("original".to_string(), Value::String(live));
        }
        let mut written = BTreeSet::new();
        if let Some(texts) = entry.get("written").and_then(Value::as_array) {
            for text in texts {
                if let Some(text) = text.as_str() {
                    written.insert(text.to_string());
                }
            }
        }
        written.insert(self.text(true));
        written.insert(self.text(false));
        entry.insert(
            "written".to_string(),
            Value::Array(written.into_iter().map(Value::String).collect()),
        );
        data.insert(key, Value::Object(entry));
        write_captures(&self.state_path(), &data)
    }

    /// Upstream `_restore_original`: put the captured text back once, unless the operator
    /// replaced it in BotFather since; then forget the capture either way.
    fn restore_original(&self, bot: &dyn ShortDescriptionBot) -> Result<(), String> {
        let key = bot.key();
        let mut data = read_captures(&self.state_path());
        let entry = match data.get(&key).and_then(Value::as_object) {
            Some(entry) => entry.clone(),
            None => return Ok(()),
        };
        let live = bot.get_short_description()?;
        if let Some(original) = entry.get("original").and_then(Value::as_str) {
            if self.is_ours(&entry, &live) {
                bot.set_short_description(&truncate(original))?;
            }
        }
        data.remove(&key);
        write_captures(&self.state_path(), &data)
    }
}

/// Python `str[:120]` counts characters, not bytes.
fn truncate(text: &str) -> String {
    text.chars().take(DESCRIPTION_CAP).collect()
}

/// Upstream `read_json_or_empty`: `{}` for a missing, unreadable, malformed or non-object file,
/// with a UTF-8 BOM tolerated.
fn read_captures(path: &Path) -> Map<String, Value> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(_) => return Map::new(),
    };
    let text = match String::from_utf8(bytes) {
        Ok(text) => text,
        Err(_) => return Map::new(),
    };
    let text = text.strip_prefix('\u{feff}').unwrap_or(text.as_str());
    serde_json::from_str::<Value>(text)
        .ok()
        .and_then(|value| value.as_object().cloned())
        .unwrap_or_default()
}

static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// Upstream `atomic_json_write` (indent 2): same-directory temp file, fsync, then rename.
fn write_captures(path: &Path, data: &Map<String, Value>) -> Result<(), String> {
    let text = serde_json::to_string_pretty(data).map_err(|error| error.to_string())?;
    let name = format!(
        ".{}_{}-{}.tmp",
        STATE_FILE.trim_end_matches(".json"),
        std::process::id(),
        TEMP_SEQ.fetch_add(1, Ordering::Relaxed)
    );
    let temp = path.parent().unwrap_or_else(|| Path::new(".")).join(name);
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let write = (|| -> Result<(), String> {
        let mut file = options.open(&temp).map_err(|error| error.to_string())?;
        file.write_all(text.as_bytes())
            .map_err(|error| error.to_string())?;
        file.sync_all().map_err(|error| error.to_string())?;
        drop(file);
        fs::rename(&temp, path).map_err(|error| error.to_string())
    })();
    if write.is_err() {
        let _ = fs::remove_file(&temp);
    }
    write
}

/// Best-effort connect/disconnect hook: never raises. No status text is written in a run whose
/// capture failed, so the only copy of the operator's text is never overwritten.
pub fn set_status_indicator(
    indicator: &mut StatusIndicator,
    bot: &dyn ShortDescriptionBot,
    online: bool,
) {
    if !indicator.enabled {
        if online {
            let _ = indicator.restore_original(bot);
        }
        return;
    }
    // Re-read before Offline too: a BotFather edit made while connected is saved, not overwritten.
    if online || indicator.capture_saved {
        indicator.capture_saved = false;
        if indicator.capture_original(bot).is_err() {
            return;
        }
        indicator.capture_saved = true;
    }
    if !indicator.capture_saved {
        return;
    }
    let text = indicator.text(online);
    let _ = bot.set_short_description(&text);
}
