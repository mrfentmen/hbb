//! Host memory gate for the headed desktop, ported from
//! `bots/desktop/resources.py` @ a6d60ed (reached via the
//! `tools/bot_desktop/resources.py` shim, which only forwards to
//! `bots.desktop.resources`).
//!
//! Upstream refuses `runtime.start()` while the host cannot spare
//! `bot_desktop.min_free_memory_mb` (default 1536 MiB; 0 disables the gate).
//! "Available" is the tighter of the cgroup working set (`limit - usage`,
//! usage minus reclaimable `inactive_file`, v2 with a v1 fallback) and the
//! kernel's `MemAvailable`. A host we cannot read is never treated as small.
//!
//! Module name: `bot_desktop_resources` (not bare `resources`) to avoid
//! colliding with the generic name while keeping the full inventory key
//! `tools.bot_desktop.resources` traceable here.
//!
//! SEAM (documented): `min_free_mb()` reads
//! `hermes_cli.config.load_config_readonly()["bot_desktop"]`, owned by the
//! Vibe-2 `hermes-config` lane. Until that crate lands, this port degrades to
//! `DEFAULT_MIN_FREE_MB` unless a test override is installed via
//! [`set_min_free_mb_for_test`] — the same degrade-plus-override shape as
//! `tool_backend_helpers::prefers_gateway`. No config file is read here and
//! no other lane is stubbed.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::Path;

use serde_json::Value;

/// `bot_desktop.min_free_memory_mb` default; 0 disables the gate.
pub const DEFAULT_MIN_FREE_MB: i64 = 1536;

/// Bytes per MiB.
const MIB: i64 = 1024 * 1024;

/// v1 "unlimited" sentinel: a limit at or above this means no limit.
const V1_UNLIMITED: i64 = 1 << 60;

const CGROUP_V2: &str = "/sys/fs/cgroup";
const CGROUP_V1: &str = "/sys/fs/cgroup/memory";
const MEMINFO: &str = "/proc/meminfo";

/// Upstream `MemoryInfo` dataclass: MiB figures, `None` when unreadable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MemoryInfo {
    pub available_mb: Option<i64>,
    pub limit_mb: Option<i64>,
}

thread_local! {
    static MIN_FREE_OVERRIDE: RefCell<Option<Value>> = const { RefCell::new(None) };
}

/// Test seam: force the raw `min_free_memory_mb` config value.
/// `None` clears the override. Mirrors upstream tests monkeypatching
/// `resources.min_free_mb`.
#[doc(hidden)]
pub fn set_min_free_mb_for_test(raw: Option<Value>) {
    MIN_FREE_OVERRIDE.with(|slot| *slot.borrow_mut() = raw);
}

fn is_digits(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit())
}

fn strip_bom(text: &str) -> &str {
    text.strip_prefix('\u{FEFF}').unwrap_or(text)
}

/// Upstream `_read_int`: file text stripped; digits parse, `"max"` → None.
fn read_int_file(path: &Path) -> Option<i64> {
    let text = std::fs::read_to_string(path).ok()?;
    let text = strip_bom(&text).trim();
    if !is_digits(text) {
        return None;
    }
    text.parse::<i64>().ok()
}

/// Upstream `_meminfo`: `{key: bytes}` with kB values scaled to bytes.
fn meminfo_map(path: &Path) -> HashMap<String, i64> {
    let mut out = HashMap::new();
    let Ok(text) = std::fs::read_to_string(path) else {
        return out;
    };
    for line in strip_bom(&text).lines() {
        let (key, rest) = line.split_once(':').unwrap_or((line, ""));
        let first = rest.split_whitespace().next().unwrap_or("");
        if !first.is_empty() && is_digits(first) {
            if let Ok(n) = first.parse::<i64>() {
                out.insert(key.to_string(), n * 1024);
            }
        }
    }
    out
}

/// Upstream `_stat_value`: one `<key> <bytes>` line out of `memory.stat`.
fn stat_value(path: &Path, key: &str) -> Option<i64> {
    let text = std::fs::read_to_string(path).ok()?;
    for line in text.lines() {
        let Some((name, rest)) = line.split_once(' ') else {
            continue;
        };
        if name == key {
            return rest.trim().parse::<i64>().ok();
        }
    }
    None
}

/// Upstream `_cgroup_limit_and_usage` against explicit directories.
fn cgroup_limit_and_usage_from(v2: &Path, v1: &Path) -> (Option<i64>, Option<i64>) {
    let mut limit = read_int_file(&v2.join("memory.max"));
    let mut usage = read_int_file(&v2.join("memory.current"));
    let mut cache = stat_value(&v2.join("memory.stat"), "inactive_file");
    if limit.is_none() && usage.is_none() {
        limit = read_int_file(&v1.join("memory.limit_in_bytes"));
        usage = read_int_file(&v1.join("memory.usage_in_bytes"));
        cache = stat_value(&v1.join("memory.stat"), "total_inactive_file");
        if let Some(n) = limit {
            if n >= V1_UNLIMITED {
                limit = None;
            }
        }
    }
    if let (Some(u), Some(c)) = (usage, cache) {
        usage = Some((u - c).max(0));
    }
    (limit, usage)
}

fn memory_info_from_parts(
    info: &HashMap<String, i64>,
    limit: Option<i64>,
    usage: Option<i64>,
) -> MemoryInfo {
    let host_available = info.get("MemAvailable").copied();
    let host_total = info.get("MemTotal").copied();
    let cgroup_available = match (limit, usage) {
        (Some(l), Some(u)) => Some(l - u),
        _ => None,
    };
    let available = [host_available, cgroup_available]
        .into_iter()
        .flatten()
        .min();
    let limit_bytes = limit.or(host_total);
    MemoryInfo {
        available_mb: available.map(|b| 0.max(b / MIB)),
        limit_mb: limit_bytes.map(|b| b / MIB),
    }
}

/// Upstream `memory_info()` against explicit paths (test seam for the
/// module-level `/sys` and `/proc` constants upstream tests monkeypatch).
pub fn memory_info_from_paths(v2: &Path, v1: &Path, meminfo: &Path) -> MemoryInfo {
    let info = meminfo_map(meminfo);
    let (limit, usage) = cgroup_limit_and_usage_from(v2, v1);
    memory_info_from_parts(&info, limit, usage)
}

/// Upstream `memory_info()`: tighter of cgroup working set and host.
pub fn memory_info() -> MemoryInfo {
    memory_info_from_paths(Path::new(CGROUP_V2), Path::new(CGROUP_V1), Path::new(MEMINFO))
}

/// Upstream `min_free_mb` coercion: `max(0, int(...))`, invalid → default.
pub fn resolve_min_free_mb(raw: Option<&Value>) -> i64 {
    let Some(raw) = raw else {
        return DEFAULT_MIN_FREE_MB;
    };
    let parsed = match raw {
        Value::Null => None,
        Value::Bool(b) => Some(i64::from(*b)),
        Value::Number(n) => n
            .as_i64()
            .or_else(|| n.as_f64().map(|f| f as i64)),
        Value::String(s) => s.trim().parse::<i64>().ok(),
        _ => None,
    };
    parsed.map(|n| n.max(0)).unwrap_or(DEFAULT_MIN_FREE_MB)
}

/// Upstream `min_free_mb()`: `bot_desktop.min_free_memory_mb`, 0 disables.
pub fn min_free_mb() -> i64 {
    let raw = MIN_FREE_OVERRIDE.with(|slot| slot.borrow().clone());
    if let Some(raw) = raw.as_ref() {
        return resolve_min_free_mb(Some(raw));
    }
    // Seam: hermes_cli.config lives in the Vibe-2 lane; default holds.
    DEFAULT_MIN_FREE_MB
}

/// Upstream `tight_headroom_mb`: warn band above the floor.
pub fn tight_headroom_mb(floor: Option<i64>) -> i64 {
    let floor = floor.unwrap_or_else(min_free_mb);
    floor + floor / 3
}

/// Pure gate verdict used by [`memory_blocker`].
pub fn memory_blocker_for(info: &MemoryInfo, need: i64) -> Option<String> {
    if need == 0 {
        return None;
    }
    match info.available_mb {
        None => None,
        Some(available) if available >= need => None,
        Some(available) => {
            let limit = match info.limit_mb {
                Some(n) if n != 0 => format!(" of {n} MB"),
                _ => String::new(),
            };
            Some(format!(
                "Not enough free memory for a desktop: {available} MB available{limit}, \
                 {need} MB needed (bot_desktop.min_free_memory_mb)"
            ))
        }
    }
}

/// Upstream `memory_blocker`: why the screen must not start, or None.
/// Unknown memory never blocks. `need` lets a caller that also reads
/// `tight_headroom_mb` load the floor once instead of twice.
pub fn memory_blocker(info: Option<MemoryInfo>, need: Option<i64>) -> Option<String> {
    let need = need.unwrap_or_else(min_free_mb);
    let info = info.unwrap_or_else(memory_info);
    memory_blocker_for(&info, need)
}
