//! History-reuse budgets for native vision embeds (config section `vision`).
//!
//! PARITY: tools/vision_tools_history_budget.py @ a6d60ed (180 LOC, ported 1:1).
//!
//! A native `vision_analyze` result bakes the image into conversation history,
//! where it is re-sent on every later API call. Two knobs bound that cost:
//! `vision.embed_target_bytes` (how large one embed may be) and
//! `vision.max_calls_per_image` (how often the same image may be embedded per
//! session).
//!
//! CONFIG SEAM (deferred): upstream reads `from hermes_cli.config import
//! load_config`. The hermes-config crate is not wired here yet, so this module
//! exposes an injectable loader hook (`set_config_loader`) exactly like
//! `tool_output_limits.rs`. Until the config crate lands the defaults are
//! returned. The loader's observable contract matches the slice of
//! `load_config()` upstream consumes here: an optional full-config JSON
//! mapping whose `vision` section is read when it is an object.
//!
//! DELEGATION / SESSION SEAMS: upstream reads
//! `agent.delegation_context.is_delegated_child_process_context()` (a
//! ContextVar plus `HERMES_DELEGATED_CHILD_CONTEXT`) and
//! `gateway.session_context.get_session_env("HERMES_SESSION_ID", "")`
//! (ContextVar, else `os.environ`). The Rust port keeps both as per-thread
//! overrides with the same env fallback (`set_session_id_override`,
//! `set_delegated_child_override`); the gateway layer installs the real
//! per-session values the way `desktop_ui.rs` installs its sid provider.
//! `os.environ` reads are re-read per call so tests can toggle them.
//!
//! NATIVE-TURN SEAM: upstream scopes attached images through a ContextVar
//! (`native_turn_images` contextmanager). The Rust port keeps the same set in
//! thread-local storage and returns an RAII [`NativeTurnGuard`] that restores
//! the previous set on drop (nesting-safe, panic-safe).

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use indexmap::IndexMap;
use once_cell::sync::Lazy;
use serde_json::Value;
use sha2::{Digest, Sha256};

/// Default per-embed budget: 256 KiB keeps a 1568px screenshot cheap enough
/// to ride the session; the clamp keeps one setting from turning every later
/// request into a multi-megabyte resend or a useless thumbnail.
/// PARITY: `_DEFAULT_EMBED_TARGET_BYTES`.
pub const DEFAULT_EMBED_TARGET_BYTES: usize = 256 * 1024;
/// PARITY: `_MIN_EMBED_TARGET_BYTES` (64 KiB).
pub const MIN_EMBED_TARGET_BYTES: usize = 64 * 1024;
/// PARITY: `_MAX_EMBED_TARGET_BYTES` (4 MiB).
pub const MAX_EMBED_TARGET_BYTES: usize = 4 * 1024 * 1024;

/// Delegated subagents run unattended and cannot be steered mid-loop, so they
/// get a cap by default; the main agent stays unlimited unless configured.
/// PARITY: `_SUBAGENT_REPEAT_CAP`.
pub const SUBAGENT_REPEAT_CAP: usize = 3;
/// Bound for long-lived gateway memory: oldest (session, image) entries evicted.
/// PARITY: `_REPEAT_COUNTS_MAX_KEYS`.
pub const REPEAT_COUNTS_MAX_KEYS: usize = 4096;

static REPEAT_COUNTS: Lazy<Mutex<IndexMap<(String, String), usize>>> =
    Lazy::new(|| Mutex::new(IndexMap::new()));

/// Config reader hook, wired by the hermes-config crate when it lands.
///
/// Mirrors the upstream `from hermes_cli.config import load_config` call site:
/// an optional full-config JSON mapping. `None` means "no config available"
/// (missing file, parse error, reader raising — all upstream paths that land
/// on defaults).
pub type ConfigLoader = fn() -> Option<Value>;

static CONFIG_LOADER: Lazy<Mutex<Option<ConfigLoader>>> = Lazy::new(|| Mutex::new(None));

static NATIVE_HANDLE_RE: Lazy<regex::Regex> = Lazy::new(|| {
    regex::Regex::new(r"(?m)^\[Image attached(?: at)?: (.+?)\]\s*$")
        .expect("native handle regex")
});

thread_local! {
    static DELEGATED_OVERRIDE: Cell<Option<bool>> = const { Cell::new(None) };
    static SESSION_ID_OVERRIDE: RefCell<Option<String>> = const { RefCell::new(None) };
    static NATIVE_TURN_IMAGES: RefCell<HashSet<String>> = RefCell::new(HashSet::new());
}

/// Wire the config reader (owned by hermes-config when that crate lands).
pub fn set_config_loader(loader: ConfigLoader) {
    *CONFIG_LOADER
        .lock()
        .unwrap_or_else(|e| e.into_inner()) = Some(loader);
}

/// Clear the injected config reader (restores built-in defaults).
pub fn clear_config_loader() {
    *CONFIG_LOADER.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// Install (or clear with `None`) the per-thread session-id override.
/// Falls back to `HERMES_SESSION_ID` from the environment, else `""`.
pub fn set_session_id_override(id: Option<String>) {
    SESSION_ID_OVERRIDE.with(|c| *c.borrow_mut() = id);
}

/// Install (or clear with `None`) the per-thread delegated-child override.
/// Falls back to `HERMES_DELEGATED_CHILD_CONTEXT` from the environment.
pub fn set_delegated_child_override(v: Option<bool>) {
    DELEGATED_OVERRIDE.with(|c| c.set(v));
}

/// Clear the calling thread's native-turn image set (test seam; the
/// [`NativeTurnGuard`] normally restores the previous set on drop).
pub fn clear_native_turn_images() {
    NATIVE_TURN_IMAGES.with(|c| c.borrow_mut().clear());
}

/// Current session id: thread override, else `HERMES_SESSION_ID`, else `""`.
/// PARITY: `gateway.session_context.get_session_env("HERMES_SESSION_ID", "")`.
pub fn get_session_id() -> String {
    if let Some(id) = SESSION_ID_OVERRIDE.with(|c| c.borrow().clone()) {
        return id;
    }
    std::env::var("HERMES_SESSION_ID").unwrap_or_default()
}

/// True inside a delegated child process or a delegated in-process context.
/// PARITY: `agent.delegation_context.is_delegated_child_process_context()`.
pub fn is_delegated_child_process_context() -> bool {
    if let Some(v) = DELEGATED_OVERRIDE.with(|c| c.get()) {
        return v;
    }
    match std::env::var("HERMES_DELEGATED_CHILD_CONTEXT") {
        Ok(v) => !v.is_empty(),
        Err(_) => false,
    }
}

fn load_full_config() -> Option<Value> {
    let loader = match CONFIG_LOADER.lock() {
        Ok(g) => *g,
        Err(p) => *p.into_inner(),
    }?;
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(loader)) {
        Ok(v) => v,
        Err(_) => None,
    }
}

fn vision_value(key: &str) -> Option<Value> {
    let cfg = load_full_config()?;
    match cfg {
        Value::Object(map) => match map.get("vision") {
            Some(Value::Object(vision)) => vision.get(key).cloned(),
            _ => None,
        },
        _ => None,
    }
}

/// Python `int(value)` over the JSON values a YAML config can yield:
/// integers pass, floats truncate toward zero, numeric strings parse
/// (whitespace-tolerant, like Python), bools and all other shapes are
/// invalid (`None`). Non-finite floats are invalid.
fn parse_int_like(v: &Value) -> Option<i128> {
    match v {
        Value::Null => None,
        Value::Bool(_) => None,
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                Some(i as i128)
            } else if let Some(u) = n.as_u64() {
                Some(u as i128)
            } else if let Some(f) = n.as_f64() {
                if !f.is_finite() {
                    return None;
                }
                Some(f.trunc() as i128)
            } else {
                None
            }
        }
        Value::String(s) => {
            let t = s.trim();
            if t.is_empty() {
                return None;
            }
            t.parse::<i128>().ok()
        }
        Value::Array(_) | Value::Object(_) => None,
    }
}

/// `vision.embed_target_bytes` clamped to 64 KiB..4 MiB; the 256 KB default
/// on a missing or bad value.
/// PARITY: `resolve_embed_target_bytes`.
pub fn resolve_embed_target_bytes() -> usize {
    let target = match vision_value("embed_target_bytes").as_ref().and_then(parse_int_like) {
        Some(v) => v,
        None => return DEFAULT_EMBED_TARGET_BYTES,
    };
    if target < MIN_EMBED_TARGET_BYTES as i128 {
        MIN_EMBED_TARGET_BYTES
    } else if target > MAX_EMBED_TARGET_BYTES as i128 {
        MAX_EMBED_TARGET_BYTES
    } else {
        target as usize
    }
}

/// Per-image embed cap for this session; 0 = unlimited.
///
/// `vision.max_calls_per_image` unset (or unparseable) → [`SUBAGENT_REPEAT_CAP`]
/// inside a delegated subagent, unlimited for the main agent. An explicit
/// value applies everywhere.
/// PARITY: `resolve_repeat_cap`.
pub fn resolve_repeat_cap() -> usize {
    if let Some(raw) = vision_value("max_calls_per_image") {
        if let Some(v) = parse_int_like(&raw) {
            if v <= 0 {
                return 0;
            }
            if v as u128 > usize::MAX as u128 {
                return usize::MAX;
            }
            return v as usize;
        }
    }
    if is_delegated_child_process_context() {
        SUBAGENT_REPEAT_CAP
    } else {
        0
    }
}

/// Python `Path.resolve()`-tolerant resolution (non-strict): absolute-ify
/// relative paths against the cwd, canonicalize what exists, keep the rest
/// lexical.
fn resolve_tolerant(path: &Path) -> PathBuf {
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map(|cwd| cwd.join(path))
            .unwrap_or_else(|_| path.to_path_buf())
    };
    if let Ok(c) = std::fs::canonicalize(&abs) {
        return c;
    }
    let mut existing = PathBuf::new();
    let mut failed = false;
    let mut rest: Vec<std::ffi::OsString> = Vec::new();
    for comp in abs.components() {
        if failed {
            rest.push(comp.as_os_str().to_os_string());
            continue;
        }
        existing.push(comp);
        if !existing.exists() {
            failed = true;
            existing.pop();
            rest.push(comp.as_os_str().to_os_string());
        }
    }
    let mut out = if existing.as_os_str().is_empty() {
        abs
    } else {
        std::fs::canonicalize(&existing).unwrap_or(existing)
    };
    for r in rest {
        out.push(r);
    }
    out
}

/// Stable identity for an image source: local paths resolve (symlinks, `~`,
/// `file://`), URLs drop their fragment, data URLs hash. Region crops are NOT
/// part of the key — full loads and crops of the same file share one counter.
/// PARITY: `_image_key`.
pub fn image_key(image_url: &str) -> String {
    if image_url.starts_with("data:") {
        let digest = Sha256::digest(image_url.as_bytes());
        let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
        return format!("data:{}", &hex[..32]);
    }
    let stripped = image_url.split('#').next().unwrap_or(image_url);
    let stripped = stripped.strip_prefix("file://").unwrap_or(stripped);
    if stripped.contains("://") {
        return format!("url:{stripped}");
    }
    let expanded = shellexpand::tilde(stripped).to_string();
    let resolved = resolve_tolerant(Path::new(&expanded));
    format!("file:{}", resolved.display())
}

fn count_key(image_url: &str) -> (String, String) {
    (get_session_id(), image_key(image_url))
}

fn record_locked(map: &mut IndexMap<(String, String), usize>, key: (String, String)) {
    if let Some(c) = map.get_mut(&key) {
        *c += 1;
    } else {
        map.insert(key, 1);
    }
    while map.len() > REPEAT_COUNTS_MAX_KEYS {
        let _ = map.shift_remove_index(0);
    }
}

/// Reserve one native embed of `image_url` for the current session; tool-error
/// JSON when the per-session cap is already spent, else `None`. Check and
/// count are ONE lock section: a parallel tool batch on the same image must
/// not all pass a check taken before any of them recorded. Callers
/// [`release_embed`] when the embed then fails.
/// PARITY: `repeat_refusal`.
pub fn repeat_refusal(image_url: &str) -> Option<String> {
    let cap = resolve_repeat_cap();
    if cap == 0 {
        return None;
    }
    let key = count_key(image_url);
    let count = {
        let mut guard = REPEAT_COUNTS
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let count = guard.get(&key).copied().unwrap_or(0);
        if count < cap {
            record_locked(&mut guard, key);
            return None;
        }
        count
    };
    let message = format!(
        "vision_analyze refused: this image has already been loaded into context {count} time(s) \
in this session (region crops of the same file count too), and every native load re-sends \
the full image on each later API call. Answer from what you can already see, or ask the \
user. (vision.max_calls_per_image = {cap}; 0 = unlimited)"
    );
    Some(crate::registry::tool_error(
        message,
        &[("success".to_string(), serde_json::json!(false))],
    ))
}

/// Count one successful native embed of `image_url` for the current session
/// (uncapped sessions only — capped ones are counted by the reservation in
/// [`repeat_refusal`]).
/// PARITY: `record_embed`.
pub fn record_embed(image_url: &str) {
    let key = count_key(image_url);
    let mut guard = REPEAT_COUNTS
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    record_locked(&mut guard, key);
}

/// Give back a slot reserved by [`repeat_refusal`] when the embed did not happen.
/// PARITY: `release_embed`.
pub fn release_embed(image_url: &str) {
    let key = count_key(image_url);
    let mut guard = REPEAT_COUNTS
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    match guard.get_mut(&key) {
        Some(c) if *c > 1 => *c -= 1,
        Some(_) => {
            let _ = guard.shift_remove(&key);
        }
        None => {}
    }
}

/// Clear all (session, image) counts. Test seam mirroring the upstream tests'
/// direct `_repeat_counts.clear()`; production code never clears.
pub fn clear_repeat_counts() {
    REPEAT_COUNTS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clear();
}

/// Number of tracked (session, image) entries.
pub fn repeat_counts_len() -> usize {
    REPEAT_COUNTS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .len()
}

/// Reserved/ recorded count for (`session_id`, `image_url`). Zero when absent.
pub fn get_repeat_count(session_id: &str, image_url: &str) -> usize {
    let key = (session_id.to_string(), image_key(image_url));
    REPEAT_COUNTS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&key)
        .copied()
        .unwrap_or(0)
}

/// Images riding the ACTIVE user turn as native content parts: one
/// `[Image attached at: <path>]` / `[Image attached: <url>]` handle per image
/// in the text part. Scoped for the turn by [`native_turn_images`].
/// PARITY: `_native_turn_keys`.
pub fn native_turn_keys(parts: &[Value]) -> HashSet<String> {
    let has_image = parts.iter().any(|p| match p {
        Value::Object(m) => m.get("type").and_then(|t| t.as_str()) == Some("image_url"),
        _ => false,
    });
    if !has_image {
        return HashSet::new();
    }
    let mut text = String::new();
    for p in parts {
        if let Value::Object(m) = p {
            if m.get("type").and_then(|t| t.as_str()) != Some("text") {
                continue;
            }
            if let Some(s) = m.get("text").and_then(|t| t.as_str()) {
                if !text.is_empty() {
                    text.push('\n');
                }
                text.push_str(s);
            }
        }
    }
    let mut out = HashSet::new();
    for cap in NATIVE_HANDLE_RE.captures_iter(&text) {
        if let Some(m) = cap.get(1) {
            let s = m.as_str().trim();
            if !s.is_empty() {
                out.insert(image_key(s));
            }
        }
    }
    out
}

/// RAII scope for [`native_turn_images`]: restores the previous set on drop.
pub struct NativeTurnGuard {
    prev: HashSet<String>,
}

impl Drop for NativeTurnGuard {
    fn drop(&mut self) {
        NATIVE_TURN_IMAGES.with(|c| *c.borrow_mut() = std::mem::take(&mut self.prev));
    }
}

/// Scope the images natively attached to `user_message` to the running turn.
/// PARITY: `native_turn_images` contextmanager.
pub fn native_turn_images(parts: &[Value]) -> NativeTurnGuard {
    let keys = native_turn_keys(parts);
    let prev = NATIVE_TURN_IMAGES.with(|c| std::mem::replace(&mut *c.borrow_mut(), keys));
    NativeTurnGuard { prev }
}

/// Text tool result when `image_url` already rides the active user turn
/// natively, else `None`. A `region` crop still embeds because it returns new
/// detail.
/// PARITY: `native_turn_duplicate`.
pub fn native_turn_duplicate(image_url: &str, region: Option<&Value>) -> Option<String> {
    if region.is_some() {
        return None;
    }
    let key = image_key(image_url);
    let dup = NATIVE_TURN_IMAGES.with(|c| c.borrow().contains(&key));
    if !dup {
        return None;
    }
    let payload = serde_json::json!({
        "success": true,
        "already_in_context": true,
        "message": "This image is already attached natively to the current user message — you can see it now. Answer with your built-in vision; pass a `region` to zoom into part of it.",
    });
    Some(serde_json::to_string(&payload).unwrap_or_default())
}
