//! Session `/yolo` toggle / restore / carry contract.
//!
//! PARITY: `approval.yolo` @ a6d60ed, reached through the generated shim
//! `tools/approval_yolo.py` (34 LOC). Every surface calls this one contract;
//! the live bypass is process-local and the surface persists it where its
//! session identity lives (the caller supplies `persist`).
//!
//! PARITY: the live bypass set, the launch-seed marker set, and the frozen
//! process flag come from `approval.gate` upstream. They live here until the
//! gate module lands; `clear_session`, `enable_session_yolo`,
//! `disable_session_yolo`, and `is_session_yolo_enabled` are the gate calls
//! this module needs. Gate side effects on a flip (permission-mode dependent
//! release, notify leases) belong to their owning modules.
//!
//! Divergence: upstream `transfer_session_yolo` also calls
//! `tools.mcp.costs.transfer_session` to carry MCP spend with the chat. That
//! module is not ported; this function moves only the live bypass and does not
//! stub the cost transfer.

use once_cell::sync::Lazy;
use parking_lot::Mutex;
use serde_json::{Map, Value};
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};

/// PARITY: `approval.yolo.Persist` — a failed write is an `Err` here where
/// upstream raises; the live flag stays authoritative either way.
pub type Persist<'a> = Option<&'a mut dyn FnMut(bool) -> Result<(), String>>;

#[derive(Default)]
struct YoloState {
    session_yolo: HashSet<String>,
    launch_yolo_applied: HashSet<String>,
}

static STATE: Lazy<Mutex<YoloState>> = Lazy::new(|| Mutex::new(YoloState::default()));
static YOLO_MODE_FROZEN: Lazy<AtomicBool> =
    Lazy::new(|| AtomicBool::new(truthy_env(std::env::var("HERMES_YOLO_MODE").ok().as_deref())));

fn state() -> &'static Mutex<YoloState> {
    &STATE
}

/// PARITY: `utils.env.is_truthy_value` on a string: trimmed, lowercased,
/// true for `1`, `true`, `yes`, `on` only.
fn truthy_env(value: Option<&str>) -> bool {
    matches!(
        value.map(str::trim).map(str::to_ascii_lowercase).as_deref(),
        Some("1" | "true" | "yes" | "on")
    )
}

/// PARITY: `approval.gate.is_session_yolo_enabled`.
pub fn is_session_yolo_enabled(session_key: &str) -> bool {
    !session_key.is_empty() && state().lock().session_yolo.contains(session_key)
}

/// PARITY: `approval.gate.enable_session_yolo`.
pub fn enable_session_yolo(session_key: &str) {
    if session_key.is_empty() {
        return;
    }
    state().lock().session_yolo.insert(session_key.to_owned());
}

/// PARITY: `approval.gate.disable_session_yolo`.
pub fn disable_session_yolo(session_key: &str) {
    if !session_key.is_empty() {
        state().lock().session_yolo.remove(session_key);
    }
}

/// PARITY: `approval.gate.clear_session` — a new process / session boundary
/// starts with both sets empty.
pub fn clear_session(session_key: &str) {
    if session_key.is_empty() {
        return;
    }
    let mut state = state().lock();
    state.session_yolo.remove(session_key);
    state.launch_yolo_applied.remove(session_key);
}

/// PARITY: `approval.gate._YOLO_MODE_FROZEN` (frozen process `--yolo`).
pub fn is_yolo_mode_frozen() -> bool {
    YOLO_MODE_FROZEN.load(Ordering::Relaxed)
}

/// PARITY: assignment to `approval.gate._YOLO_MODE_FROZEN` by the CLI
/// bootstrap and by tests.
pub fn set_yolo_mode_frozen(frozen: bool) {
    YOLO_MODE_FROZEN.store(frozen, Ordering::Relaxed);
}

/// PARITY: `approval.yolo._persist` — best effort, before the live flip.
fn persist_yolo(persist: Persist<'_>, enabled: bool, session_key: &str) {
    if let Some(write) = persist {
        if let Err(err) = write(enabled) {
            log::warn!("failed to persist session yolo={enabled} for {session_key}: {err}");
        }
    }
}

/// PARITY: `approval.yolo.toggle_session_yolo` — flip (`enabled=None`) or set
/// the bypass and return the new state. `persisted` is the stored flag, so a
/// restart that only restored the stored copy toggles OFF. The write runs
/// before the live flip.
pub fn toggle_session_yolo(
    session_key: &str,
    enabled: Option<bool>,
    persisted: bool,
    persist: Persist<'_>,
) -> bool {
    let enabled = enabled.unwrap_or(!(persisted || is_session_yolo_enabled(session_key)));
    persist_yolo(persist, enabled, session_key);
    let apply: fn(&str) = if enabled {
        enable_session_yolo
    } else {
        disable_session_yolo
    };
    apply(session_key);
    enabled
}

/// PARITY: `approval.yolo.restore_session_yolo` — re-arm in a fresh process;
/// True only when this call turned it on. Skipped under frozen `--yolo`.
pub fn restore_session_yolo(session_key: &str, persisted: bool) -> bool {
    if session_key.is_empty()
        || !persisted
        || is_yolo_mode_frozen()
        || is_session_yolo_enabled(session_key)
    {
        return false;
    }
    enable_session_yolo(session_key);
    true
}

/// PARITY: `approval.yolo.apply_launch_yolo` — seed a gateway-owned route
/// once per session boundary; a later `/yolo` off then sticks.
pub fn apply_launch_yolo(session_key: &str) {
    if session_key.is_empty() || is_yolo_mode_frozen() {
        return;
    }
    {
        let mut state = state().lock();
        if !state.launch_yolo_applied.insert(session_key.to_owned()) {
            return;
        }
    }
    enable_session_yolo(session_key);
}

/// PARITY: `approval.yolo.restore_gateway_yolo` — restore the authoritative
/// routing value, including OFF, before frozen launch seeding. `None` means
/// nobody toggled: only then does `launch` seed the policy.
pub fn restore_gateway_yolo(session_key: &str, persisted: Option<bool>, launch: bool) {
    if session_key.is_empty() {
        return;
    }
    match persisted {
        None => {
            if launch {
                apply_launch_yolo(session_key);
            }
        }
        Some(enabled) => {
            let mut state = state().lock();
            if state.launch_yolo_applied.contains(session_key) {
                return;
            }
            state.launch_yolo_applied.insert(session_key.to_owned());
            if enabled {
                state.session_yolo.insert(session_key.to_owned());
            } else {
                state.session_yolo.remove(session_key);
            }
        }
    }
}

/// PARITY: `approval.yolo.transfer_session_yolo` — move the live bypass when
/// a conversation continues under a new id (compression rotation, `/branch`).
/// The new row already records it at creation via `with_session_yolo`.
pub fn transfer_session_yolo(old_key: &str, new_key: &str) {
    if old_key.is_empty()
        || new_key.is_empty()
        || old_key == new_key
        || !is_session_yolo_enabled(old_key)
    {
        return;
    }
    let mut state = state().lock();
    if state.session_yolo.remove(old_key) {
        state.session_yolo.insert(new_key.to_owned());
    }
}

/// PARITY: `approval.yolo.with_session_yolo` — `model_config` for a lazily
/// created session row, carrying a toggle made before the row existed.
pub fn with_session_yolo(
    model_config: Option<&Map<String, Value>>,
    session_key: &str,
) -> Option<Map<String, Value>> {
    if !is_session_yolo_enabled(session_key) {
        return model_config.cloned();
    }
    let mut config = model_config.cloned().unwrap_or_default();
    config.insert("yolo_mode".to_owned(), Value::Bool(true));
    Some(config)
}
