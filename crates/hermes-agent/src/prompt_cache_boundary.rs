//! Builder-declared stable prefixes for Anthropic prompt caching.
//!
//! PARITY: `agent/prompt_cache_boundary.py` @ a6d60ed (whole module, lines
//! 1-59). Skill/webhook/cron builders concatenate a large static scaffold
//! with a small volatile tail into one user-message string. Only the builder
//! knows where the tail begins, so it registers the stable prefix here and
//! the cache planner places a breakpoint at that boundary. Re-parsing marker
//! strings at request time is deliberately avoided: markers can legitimately
//! appear inside skill bodies, and any delimiter heuristic then shrinks the
//! cached prefix or absorbs volatile bytes. Process-local by design: any
//! miss falls back to the whole-message policy.

use std::sync::{LazyLock, Mutex, MutexGuard, PoisonError};

/// A couple dozen active scaffolds is generous for one gateway process.
/// PARITY: `_MAX_ENTRIES` (upstream line 16).
pub const MAX_ENTRIES: usize = 32;

/// Entries hold whole expanded skill bodies, so also bound total retained
/// chars. PARITY: `_MAX_CHARS` (upstream line 18).
pub const MAX_CHARS: usize = 4 * 1024 * 1024;

/// The insertion-ordered prefix set (upstream `_prefixes: OrderedDict[str,
/// None]` + `_lock`); the LRU position = the vec tail.
static PREFIXES: LazyLock<Mutex<Vec<String>>> = LazyLock::new(|| Mutex::new(Vec::new()));

fn prefixes() -> MutexGuard<'static, Vec<String>> {
    PREFIXES.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Record `prefix` as the stable scaffold of a just-built message.
///
/// PARITY: `register_stable_prefix` (upstream lines 22-32): an empty prefix
/// is ignored; a re-registration moves to the end (most recent); past
/// [`MAX_ENTRIES`] the oldest drops, and past [`MAX_CHARS`] the oldest drops
/// while more than one entry remains (the newest is always kept so one
/// oversized scaffold still gets a boundary).
pub fn register_stable_prefix(prefix: &str) {
    if prefix.is_empty() {
        return;
    }
    let mut prefixes = prefixes();
    if let Some(at) = prefixes.iter().position(|entry| entry == prefix) {
        let entry = prefixes.remove(at);
        prefixes.push(entry);
    } else {
        prefixes.push(prefix.to_owned());
    }
    while prefixes.len() > MAX_ENTRIES {
        prefixes.remove(0);
    }
    while prefixes.len() > 1 && prefixes.iter().map(|entry| entry.len()).sum::<usize>() > MAX_CHARS
    {
        prefixes.remove(0);
    }
}

/// Longest registered *proper* prefix of `content` with a non-whitespace
/// tail.
///
/// PARITY: `find_stable_prefix` (upstream lines 35-59). The tail must be
/// non-whitespace so the split never yields an empty text block (Anthropic
/// rejects it with HTTP 400); an exact match or a whitespace-only tail
/// returns None. A hit refreshes the entry's LRU position — after the scan,
/// never mid-iteration — so a scaffold fired every minute by cron is not
/// evicted by a burst of one-off skill invocations.
pub fn find_stable_prefix(content: &str) -> Option<String> {
    let mut prefixes = prefixes();
    let mut best: Option<String> = None;
    for prefix in prefixes.iter() {
        if content.starts_with(prefix.as_str())
            && !content[prefix.len()..].trim().is_empty()
            && best.as_ref().is_none_or(|known| prefix.len() > known.len())
        {
            best = Some(prefix.clone());
        }
    }
    if let Some(best) = &best {
        if let Some(at) = prefixes.iter().position(|entry| entry == best) {
            let entry = prefixes.remove(at);
            prefixes.push(entry);
        }
    }
    best
}

/// Test reset: clear the registry (the upstream fixture clears under the
/// lock before and after every test).
#[doc(hidden)]
pub fn _reset_for_tests() {
    prefixes().clear();
}
