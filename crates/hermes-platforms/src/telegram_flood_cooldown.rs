//! Port of `plugins/platforms/telegram/telegram_flood_cooldown.py` (pinned `a6d60ed`).
//!
//! A 429 `retry_after` arms a per-chat send window. Inside it `send()` and the
//! other Bot API paths fail closed locally instead of feeding a penalty that
//! Telegram lengthens while it keeps getting hit. Each window is also written
//! to `telegram_flood_cooldown_<bot id>.json` in the adapter's own profile home
//! so a gateway restart does not forget it. Deadlines already past are dropped
//! on load and a far-future on-disk deadline is clamped to [`MAX_WINDOW_SECONDS`],
//! so a restored copy or a wall-clock jump cannot turn minutes into hours of
//! silence.
//!
//! Divergence: upstream is async and coalesces writes through the adapter's
//! event loop. Here callers supply both clocks ([`Now`]) and invoke [`flush`]
//! when the adapter disconnects; the write is a real temp-file + rename with a
//! file sync, not a background task.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// Longest window one refusal may arm; longer penalties stay with the delivery ledger's timer.
pub const MAX_WINDOW_SECONDS: f64 = 300.0;

/// The two clocks upstream reads: a monotonic loop clock for live deadlines and
/// a wall clock for the persisted copy. Callers pass the values so windows are
/// testable without sleeping or waiting for real time.
#[derive(Debug, Clone, Copy)]
pub struct Now {
    pub loop_secs: f64,
    pub wall_secs: f64,
}

/// Observable half of upstream `SendResult` that a locally refused send returns.
#[derive(Debug, Clone, PartialEq)]
pub struct FloodSendResult {
    pub success: bool,
    pub error: Option<String>,
    pub retry_after: Option<f64>,
}

/// Numeric bot id prefix of the token, or `None` when there is no numeric id.
/// The id is public token text; this never touches the network.
pub fn bot_id(token: &str) -> Option<&str> {
    let head = token.split_once(':').map_or(token, |(head, _)| head);
    (!head.is_empty() && head.bytes().all(|byte| byte.is_ascii_digit())).then_some(head)
}

/// `home/telegram_flood_cooldown_<bot id>.json`, or `None` without a home or id.
pub fn store_path(home: Option<&Path>, token: &str) -> Option<PathBuf> {
    let id = bot_id(token)?;
    home.map(|home| home.join(format!("telegram_flood_cooldown_{id}.json")))
}

/// Bot API-compatible chat id: numeric values become a canonical decimal
/// string, anything else (e.g. `@username`) stays as trimmed text.
pub fn normalize_chat_id(chat_id: &str) -> String {
    let text = chat_id.trim();
    text.parse::<i128>()
        .map_or_else(|_| text.to_string(), |id| id.to_string())
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Persisted {
    #[serde(default)]
    until: HashMap<String, f64>,
}

/// One adapter's per-chat send window. Live deadlines use the loop clock; the
/// file holds wall-clock deadlines so a new process can carry them over.
#[derive(Debug, Default)]
pub struct TelegramFloodCooldown {
    path: Option<PathBuf>,
    until: HashMap<String, f64>,
    loaded: bool,
    dirty: bool,
}

impl TelegramFloodCooldown {
    /// Adapter home and token determine this bot's store; both are required.
    pub fn new(home: Option<PathBuf>, token: &str) -> Self {
        Self {
            path: store_path(home.as_deref(), token),
            ..Self::default()
        }
    }

    /// Seed the live map once from this bot's file. A missing file is silent;
    /// an unreadable one is ignored with a warning. Only future wall-clock
    /// deadlines survive, clamped to the window cap.
    fn load(&mut self, now: Now) {
        if self.loaded {
            return;
        }
        self.loaded = true;
        let Some(path) = self.path.clone() else {
            return;
        };
        let raw = match fs::read(&path) {
            Ok(raw) => raw,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return,
            Err(error) => {
                eprintln!(
                    "[Telegram] Ignoring unreadable flood windows at {}: {error}",
                    path.display()
                );
                return;
            }
        };
        let text = String::from_utf8_lossy(&raw);
        let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
        let saved: Value = match serde_json::from_str(text) {
            Ok(saved) => saved,
            Err(error) => {
                eprintln!(
                    "[Telegram] Ignoring unreadable flood windows at {}: {error}",
                    path.display()
                );
                return;
            }
        };
        let Some(until) = saved.get("until").and_then(Value::as_object) else {
            return;
        };
        for (chat, deadline) in until {
            let Some(deadline) = deadline.as_f64() else {
                continue;
            };
            if deadline <= now.wall_secs {
                continue;
            }
            let resumed = now.loop_secs + (deadline - now.wall_secs).min(MAX_WINDOW_SECONDS);
            let previous = self.until.get(chat).copied().unwrap_or(0.0);
            self.until.insert(chat.clone(), previous.max(resumed));
            eprintln!(
                "[Telegram] Flood window for chat {chat} carried over from the previous run ({}s left)",
                resumed - now.loop_secs
            );
        }
    }

    /// A send refused with `retry_after=wait` arms this chat's window. The same
    /// `flood_control:<s>` result keeps ledger recognition and redelivery timing
    /// unchanged. The effective window is clamped to `[1, MAX_WINDOW_SECONDS]`;
    /// the reported `retry_after` stays the server's raw value.
    pub fn record_send_flood_cooldown(
        &mut self,
        chat_id: &str,
        wait: f64,
        now: Now,
    ) -> FloodSendResult {
        self.load(now);
        let key = normalize_chat_id(chat_id);
        let window = wait.max(1.0).min(MAX_WINDOW_SECONDS);
        self.until.insert(key, now.loop_secs + window);
        self.dirty = true;
        FloodSendResult {
            success: false,
            error: Some(format!("flood_control:{}", python_float(wait))),
            retry_after: Some(wait),
        }
    }

    /// Seconds left in this chat's flood window, or `None` when a send may go
    /// out. An elapsed deadline is removed.
    pub fn send_flood_cooldown_remaining(&mut self, chat_id: &str, now: Now) -> Option<f64> {
        self.load(now);
        let key = normalize_chat_id(chat_id);
        let deadline = *self.until.get(&key)?;
        let remaining = deadline - now.loop_secs;
        if remaining > 0.0 {
            Some(remaining)
        } else {
            self.until.remove(&key);
            None
        }
    }

    /// Disconnect seam: snapshot live windows to wall-clock deadlines and
    /// write them atomically. A failed write is best-effort; the in-memory
    /// window still holds for this process.
    pub fn flush(&mut self, now: Now) -> io::Result<()> {
        let Some(path) = self.path.clone() else {
            self.dirty = false;
            return Ok(());
        };
        self.load(now);
        if !self.dirty {
            return Ok(());
        }
        let mut until = HashMap::new();
        for (chat, deadline) in &self.until {
            if *deadline > now.loop_secs {
                until.insert(chat.clone(), now.wall_secs + (*deadline - now.loop_secs));
            }
        }
        let body = serde_json::to_vec(&Persisted { until })
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("cooldown");
        let temp = path.with_file_name(format!(
            ".{name}.tmp-{}",
            NEXT_TEMP.fetch_add(1, Ordering::Relaxed)
        ));
        let mut file = fs::File::create(&temp)?;
        file.write_all(&body)?;
        file.sync_all()?;
        drop(file);
        if let Err(error) = fs::rename(&temp, &path) {
            let _ = fs::remove_file(&temp);
            return Err(error);
        }
        self.dirty = false;
        Ok(())
    }
}

/// Python's `str(float)` keeps a `.0` on integral values; serde's float
/// serializer does the same, so the `flood_control:<s>` text matches upstream.
fn python_float(value: f64) -> String {
    serde_json::to_string(&value).unwrap_or_else(|_| value.to_string())
}
