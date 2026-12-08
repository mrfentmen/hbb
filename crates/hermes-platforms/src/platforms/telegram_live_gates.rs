//! Telegram allowlists that follow `config.yaml` without a reconnect.
//!
//! PARITY: `plugins/platforms/telegram/telegram_live_gates.py` @ a6d60ed and
//! the `refresh_live_gate_extra` seam in `gateway/platforms/_shared.py`.
//! Each adapter builds its gates at connect; here [`LiveGates`] holds that
//! per-profile snapshot and re-reads the owning profile's config only when
//! its stat signature changes. An operator value in `TELEGRAM_ALLOWED_USERS`
//! still wins over the edited YAML.

use std::collections::BTreeSet;
use std::fmt;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

/// `extra` keys an intake verdict reads.
pub const LIVE_GATE_EXTRA_KEYS: [&str; 6] = [
    "allow_from",
    "group_allow_from",
    "allowed_chats",
    "group_allowed_chats",
    "allowed_topics",
    "allow_bots",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GateError {
    /// Config file is missing or unreadable; last good lists stay in force.
    Unreadable,
    /// No `telegram:` block in the file: not a usable Telegram gate config.
    NoTelegramSection,
}

impl fmt::Display for GateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unreadable => write!(f, "config.yaml unreadable; keeping the current allowlists"),
            Self::NoTelegramSection => {
                write!(
                    f,
                    "config.yaml has no telegram section; keeping the current allowlists"
                )
            }
        }
    }
}

impl std::error::Error for GateError {}

/// The live portion of `PlatformConfig.extra` for Telegram.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GateSets {
    pub allow_from: BTreeSet<String>,
    pub group_allow_from: BTreeSet<String>,
    pub allowed_chats: BTreeSet<String>,
    pub group_allowed_chats: BTreeSet<String>,
    pub allowed_topics: BTreeSet<String>,
    pub allow_bots: Option<String>,
}

impl GateSets {
    fn set_key(&mut self, key: &str, values: Vec<String>) {
        match key {
            "allow_from" => self.allow_from = values.into_iter().collect(),
            "group_allow_from" => self.group_allow_from = values.into_iter().collect(),
            "allowed_chats" => self.allowed_chats = values.into_iter().collect(),
            "group_allowed_chats" => self.group_allowed_chats = values.into_iter().collect(),
            "allowed_topics" => self.allowed_topics = values.into_iter().collect(),
            "allow_bots" => self.allow_bots = values.into_iter().next(),
            _ => {}
        }
    }
}

fn scalar(value: &str) -> String {
    value.trim().trim_matches(['\'', '"']).trim().to_string()
}

fn list_value(value: &str) -> Vec<String> {
    let value = value.trim();
    if value.is_empty() {
        return Vec::new();
    }
    let items = value
        .strip_prefix('[')
        .and_then(|rest| rest.strip_suffix(']'))
        .map_or_else(|| vec![value], |inner| inner.split(',').collect());
    items
        .into_iter()
        .map(scalar)
        .filter(|item| !item.is_empty())
        .collect()
}

/// Index and indent of the `telegram:` block that owns these gates. A
/// top-level block wins over the bridge copy under `platforms:`.
fn telegram_section(lines: &[&str]) -> Option<(usize, usize)> {
    let mut nested = None;
    for (index, line) in lines.iter().enumerate() {
        let indent = line.len() - line.trim_start().len();
        let Some((key, value)) = line.trim().split_once(':') else {
            continue;
        };
        if key.trim() != "telegram" || !value.trim().is_empty() {
            continue;
        }
        if indent == 0 {
            return Some((index, indent));
        }
        if nested.is_none() && indent > 0 {
            nested = Some((index, indent));
        }
    }
    nested
}

/// Parse the gate keys of `config.yaml`. Supports the inline and block
/// list spellings the upstream YAML loader accepts for these keys.
pub fn parse_telegram_gates(config: &str) -> Result<GateSets, GateError> {
    let lines: Vec<&str> = config.lines().collect();
    let Some((start, indent)) = telegram_section(&lines) else {
        return Err(GateError::NoTelegramSection);
    };
    let mut sets = GateSets::default();
    let mut index = start + 1;
    while index < lines.len() {
        let line = lines[index].trim_end();
        let current_indent = line.len() - line.trim_start().len();
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            index += 1;
            continue;
        }
        if current_indent <= indent {
            break;
        }
        if let Some((key, value)) = trimmed.split_once(':') {
            let key = key.trim();
            if LIVE_GATE_EXTRA_KEYS.contains(&key) {
                let mut values = list_value(value);
                let mut lookahead = index + 1;
                while lookahead < lines.len() {
                    let next = lines[lookahead].trim_end();
                    let next_indent = next.len() - next.trim_start().len();
                    let next_trimmed = next.trim();
                    if next_trimmed.is_empty() {
                        lookahead += 1;
                        continue;
                    }
                    if next_indent <= current_indent && !next_trimmed.starts_with("- ") {
                        break;
                    }
                    if let Some(item) = next_trimmed.strip_prefix("- ") {
                        values.push(scalar(item));
                    }
                    lookahead += 1;
                }
                sets.set_key(key, values);
            }
        }
        index += 1;
    }
    Ok(sets)
}

fn signature(path: &Path) -> Option<(u64, u64)> {
    let meta = std::fs::metadata(path).ok()?;
    let modified = meta
        .modified()
        .ok()?
        .duration_since(UNIX_EPOCH)
        .ok()?
        .as_nanos() as u64;
    Some((modified, meta.len()))
}

/// One adapter's gate snapshot, bound to one profile home.
#[derive(Debug)]
pub struct LiveGates {
    home: PathBuf,
    signature: Option<(u64, u64)>,
    reloads: usize,
    sets: GateSets,
}

impl LiveGates {
    /// Build the gate snapshot at connect time.
    pub fn at_connect(home: impl Into<PathBuf>) -> Result<Self, GateError> {
        let mut gates = Self {
            home: home.into(),
            signature: None,
            reloads: 0,
            sets: GateSets::default(),
        };
        gates.refresh()?;
        Ok(gates)
    }

    /// Re-read config.yaml when its stat signature changed. A failed read
    /// or parse keeps the last good lists and reports the error.
    pub fn refresh(&mut self) -> Result<bool, GateError> {
        let path = self.home.join("config.yaml");
        let signature = signature(&path).ok_or(GateError::Unreadable)?;
        if self.signature == Some(signature) {
            return Ok(false);
        }
        let text = std::fs::read_to_string(&path).map_err(|_| GateError::Unreadable)?;
        let sets = parse_telegram_gates(&text)?;
        self.sets = sets;
        self.signature = Some(signature);
        self.reloads += 1;
        Ok(true)
    }

    /// Number of config reloads, for callers that check unchanged files
    /// cost only a stat.
    pub fn reloads(&self) -> usize {
        self.reloads
    }

    pub fn sets(&self) -> &GateSets {
        &self.sets
    }

    /// Intake verdict for one user id: operator env wins over YAML.
    pub fn is_user_authorized(&self, user_id: &str, get: &impl Fn(&str) -> Option<String>) -> bool {
        env_allowlist_decision(user_id, get).unwrap_or_else(|| {
            self.sets
                .allow_from
                .iter()
                .any(|id| id == "*" || id == user_id)
        })
    }
}

/// `TELEGRAM_ALLOWED_USERS` decision; `None` when no allowlist is set.
pub fn env_allowlist_decision(
    user_id: &str,
    get: &impl Fn(&str) -> Option<String>,
) -> Option<bool> {
    let csv = get("TELEGRAM_ALLOWED_USERS")?;
    let csv = csv.trim();
    if csv.is_empty() {
        return None;
    }
    let ids: BTreeSet<&str> = csv
        .split(',')
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .collect();
    Some(ids.contains("*") || ids.contains(user_id))
}
