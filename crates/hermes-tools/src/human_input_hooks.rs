//! Observer hooks for every point where the agent blocks waiting on a human.
//!
//! PARITY: `approval/human_input_hooks.py` @ `a6d60ed` (72 lines), consumed
//! through the `tools/human_input_hooks.py` shim (which only forwards the
//! import to `approval.human_input_hooks`). Ported 1:1 on observable
//! behavior: hook names, payload keys, pairing, redaction, and outcomes.
//!
//! Contract (upstream docs `website/docs/user-guide/features/hooks.md`):
//! `on_human_input_request` fires right before a prompt is shown (`kind` is
//! `"sudo"`, `"clarify"`, `"approval"`, or later kinds such as
//! `"elicitation"`); `on_human_input_resolved` fires exactly once when the
//! wait ends with the same `request_id` plus an `outcome`. Return values are
//! ignored. Payloads never carry what the human typed (passwords, answers);
//! `prompt` is force-redacted so credentials in a command never reach a
//! plugin.
//!
//! | `kind`       | `outcome` values                                            |
//! |--------------|-------------------------------------------------------------|
//! | `"sudo"`     | `"provided"`, `"skipped"`, `"timeout"`, `"cancelled"`, `"error"` |
//! | `"clarify"`  | surface outcome (`"submitted"`, `"timed_out"`, `"cancelled"`, ...) or `"error"` |
//! | `"approval"` | `"once"`, `"session"`, `"always"`, `"deny"`, `"timeout"`, `"cancelled"`, `"notify_failed"`, `"transport_<failure>"`, `"error"` |
//!
//! PORT SEAMS (documented divergences):
//! - Python is a `@contextlib.contextmanager`; here it is
//!   [`with_human_input_request`], which takes the blocked closure. The
//!   resolved hook fires from a `finally` equivalent (`catch_unwind` +
//!   `resume_unwind`), so a panicking block still resolves exactly once.
//! - `uuid.uuid4().hex` is 16 OS-random bytes as 32 lowercase hex without
//!   pulling the `uuid` crate (same `/dev/urandom` shape as
//!   `debug_helpers::new_uuid4_string`), with a time/pid/counter-hash
//!   fallback where `/dev/urandom` is absent. No `Cargo.toml` change.
//! - `_identity()` reads approval ContextVars with an env fallback. Here the
//!   owning approval/gateway layer installs per-thread overrides via
//!   [`set_identity_override`]; unset fields fall back to the process env
//!   (`HERMES_SESSION_ID`, `HERMES_PLATFORM` > `HERMES_SESSION_PLATFORM` >
//!   `HERMES_SESSION_SOURCE` > `"cli"`, `HERMES_SESSION_KEY`). Env reads are
//!   fail-open (`""` on missing/non-Unicode). Under multiplex the process env
//!   holds the launch profile, so a secondary profile's turn must install its
//!   override first (same caution as `thread_context`).
//! - `_redacted()` calls the full `agent.redact` display redactor, which is
//!   unported. The default here is [`crate::guard::redact_secrets`], which
//!   covers the token shapes the upstream pair tests assert on (`ghp_…`,
//!   `Bearer`, `key=value`). A redactor panic (or a failing override) yields
//!   `""`, never the raw text. Install the full display redactor with
//!   [`set_prompt_redactor`] when it lands.
//! - `_fire()` calls `hermes_cli.lifecycle.invoke_hook`. `hermes-tools`
//!   cannot depend on `hermes-cli` (cycle), so the platform installs its
//!   dispatcher per thread with [`set_hook_dispatcher`]; unset means no-op.
//!   Dispatch is fail-open: a missing dispatcher or a panicking observer is
//!   swallowed (`log::debug!`) and the prompt always proceeds.

use std::cell::RefCell;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::Value;

/// Hook fired right before the human wait starts.
pub const HOOK_REQUEST: &str = "on_human_input_request";
/// Hook fired exactly once when the human wait ends.
pub const HOOK_RESOLVED: &str = "on_human_input_resolved";
/// Both hooks of the pair, in fire order.
pub const HOOKS: [&str; 2] = [HOOK_REQUEST, HOOK_RESOLVED];

/// Who the wait belongs to (upstream `_identity()` dict).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identity {
    pub session_id: String,
    pub session_key: String,
    pub platform: String,
}

/// Handle yielded to the blocked closure; set [`HumanInputRequest::outcome`]
/// before it returns. An unset (or empty) outcome resolves as `"error"`.
#[derive(Debug, Clone)]
pub struct HumanInputRequest {
    pub request_id: String,
    pub outcome: String,
}

impl HumanInputRequest {
    /// PARITY: `HumanInputRequest(payload["request_id"])` — outcome starts `""`.
    pub fn new(request_id: String) -> Self {
        Self {
            request_id,
            outcome: String::new(),
        }
    }

    /// PARITY: `str(request.outcome or "error")` — Python truthiness on the
    /// string, so only `""` falls back; whitespace passes through verbatim.
    pub fn resolve_outcome(&self) -> String {
        if self.outcome.is_empty() {
            "error".to_string()
        } else {
            self.outcome.clone()
        }
    }
}

/// Observer dispatch: `(hook_name, payload)`. Return values are ignored.
pub type HookFn = dyn Fn(&str, &Value) + Send + Sync;
/// Prompt redactor override. The default is `guard::redact_secrets`.
pub type RedactFn = dyn Fn(&str) -> String + Send + Sync;

thread_local! {
    static HOOK_DISPATCHER: RefCell<Option<Arc<HookFn>>> = const { RefCell::new(None) };
    static REDACTOR: RefCell<Option<Arc<RedactFn>>> = const { RefCell::new(None) };
    static IDENTITY_OVERRIDE: RefCell<IdentityOverride> = const { RefCell::new(IdentityOverride::none()) };
}

#[derive(Clone, Default)]
struct IdentityOverride {
    session_id: Option<String>,
    session_key: Option<String>,
    platform: Option<String>,
}

impl IdentityOverride {
    const fn none() -> Self {
        Self {
            session_id: None,
            session_key: None,
            platform: None,
        }
    }
}

/// Install the current thread's hook dispatcher (the platform's
/// `invoke_hook`). Unset (default) means no observers: both fires are
/// no-ops.
pub fn set_hook_dispatcher<F>(f: F)
where
    F: Fn(&str, &Value) + Send + Sync + 'static,
{
    HOOK_DISPATCHER.with(|slot| *slot.borrow_mut() = Some(Arc::new(f)));
}

/// Clear the current thread's hook dispatcher.
pub fn clear_hook_dispatcher() {
    HOOK_DISPATCHER.with(|slot| *slot.borrow_mut() = None);
}

/// Install a prompt-redactor override (used by the full display redactor
/// once ported, and by tests to prove the fail-closed `""` path).
pub fn set_prompt_redactor<F>(f: F)
where
    F: Fn(&str) -> String + Send + Sync + 'static,
{
    REDACTOR.with(|slot| *slot.borrow_mut() = Some(Arc::new(f)));
}

/// Clear the redactor override, restoring `guard::redact_secrets`.
pub fn clear_prompt_redactor() {
    REDACTOR.with(|slot| *slot.borrow_mut() = None);
}

/// Install per-thread identity fields for the calling thread. `None` leaves
/// that field on its env-fallback chain. Mirrors the approval ContextVars.
pub fn set_identity_override(
    session_id: Option<&str>,
    session_key: Option<&str>,
    platform: Option<&str>,
) {
    IDENTITY_OVERRIDE.with(|slot| {
        *slot.borrow_mut() = IdentityOverride {
            session_id: session_id.map(str::to_string),
            session_key: session_key.map(str::to_string),
            platform: platform.map(str::to_string),
        };
    });
}

/// Clear the current thread's identity override.
pub fn clear_identity_override() {
    IDENTITY_OVERRIDE.with(|slot| *slot.borrow_mut() = IdentityOverride::none());
}

/// Fail-open env read: `""` when missing or non-Unicode. Never panics.
fn env_var(name: &str) -> String {
    std::env::var(name).unwrap_or_default()
}

/// Pure platform chain (upstream `_identity()` platform line): the first
/// non-empty value wins, else `"cli"`. Split out so tests pin the order
/// without touching the process env.
pub fn resolve_platform(
    hermes_platform: &str,
    session_platform: &str,
    session_source: &str,
) -> String {
    for candidate in [hermes_platform, session_platform, session_source] {
        if !candidate.is_empty() {
            return candidate.to_string();
        }
    }
    "cli".to_string()
}

/// Current thread's identity: overrides win, then the env chain. Infallible
/// by construction (every lookup maps failure to `""`), mirroring the
/// upstream `except → {"", "", ""}` without a catch site.
pub fn current_identity() -> Identity {
    let over = IDENTITY_OVERRIDE.with(|slot| slot.borrow().clone());
    Identity {
        session_id: over
            .session_id
            .unwrap_or_else(|| env_var("HERMES_SESSION_ID")),
        session_key: over
            .session_key
            .unwrap_or_else(|| env_var("HERMES_SESSION_KEY")),
        platform: over.platform.unwrap_or_else(|| {
            resolve_platform(
                &env_var("HERMES_PLATFORM"),
                &env_var("HERMES_SESSION_PLATFORM"),
                &env_var("HERMES_SESSION_SOURCE"),
            )
        }),
    }
}

/// Redact `text` for the `prompt` field. Never returns the raw text on
/// failure and never panics (upstream `_redacted` catch-all → `""`).
pub fn redact_prompt(text: &str) -> String {
    let custom = REDACTOR.with(|slot| slot.borrow().clone());
    if let Some(redact) = custom {
        // A panicking override maps to `""` — never the raw text.
        return catch_unwind(AssertUnwindSafe(|| (*redact)(text))).unwrap_or_default();
    }
    // guard::redact_secrets is infallible, but keep the same fail-closed
    // shape so a future panic still cannot leak the raw command.
    match catch_unwind(AssertUnwindSafe(|| crate::guard::redact_secrets(text))) {
        Ok(out) => out,
        Err(_) => {
            log::debug!("human-input hook prompt redaction failed");
            String::new()
        }
    }
}

/// Fire one hook; observability must never break a human prompt. Missing
/// dispatcher and panicking observers are swallowed with a debug log, and
/// return values are ignored.
fn fire_hook(hook_name: &str, payload: &Value) {
    let dispatcher = HOOK_DISPATCHER.with(|slot| slot.borrow().clone());
    let Some(dispatch) = dispatcher else {
        return; // plugin system unavailable (bare tool-only import path)
    };
    if catch_unwind(AssertUnwindSafe(|| (*dispatch)(hook_name, payload))).is_err() {
        log::debug!("{hook_name} dispatch failed");
    }
}

static REQUEST_COUNTER: AtomicU64 = AtomicU64::new(0);

/// `uuid.uuid4().hex`: 32 lowercase hex chars, unique per prompt.
pub fn new_request_id() -> String {
    if let Some(hex) = os_random_hex() {
        return hex;
    }
    fallback_hex()
}

fn os_random_hex() -> Option<String> {
    use std::io::Read;
    let mut bytes = [0u8; 16];
    std::fs::File::open("/dev/urandom")
        .ok()?
        .read_exact(&mut bytes)
        .ok()?;
    bytes[6] = (bytes[6] & 0x0f) | 0x40; // version 4
    bytes[8] = (bytes[8] & 0x3f) | 0x80; // variant 10xx
    Some(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

fn fallback_hex() -> String {
    use std::hash::{Hash, Hasher};
    let n = REQUEST_COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let pid = std::process::id();
    let mut h1 = std::collections::hash_map::DefaultHasher::new();
    (nanos, pid, n, 0u8).hash(&mut h1);
    let mut h2 = std::collections::hash_map::DefaultHasher::new();
    (nanos, pid, n, 1u8).hash(&mut h2);
    format!("{:016x}{:016x}", h1.finish(), h2.finish())
}

/// Build the request payload and its handle. `extra` entries merge over the
/// base keys (mirroring `**extra` last); an explicit `session_key` wins over
/// both (mirroring the `if session_key is not None` override).
pub fn request_payload(
    kind: &str,
    prompt: &str,
    session_key: Option<&str>,
    extra: &[(&str, Value)],
) -> (HumanInputRequest, Value) {
    let generated = new_request_id();
    let identity = current_identity();
    let mut map = serde_json::Map::with_capacity(6 + extra.len());
    map.insert("kind".to_string(), Value::String(kind.to_string()));
    map.insert(
        "request_id".to_string(),
        Value::String(generated.clone()),
    );
    map.insert(
        "session_id".to_string(),
        Value::String(identity.session_id),
    );
    map.insert(
        "session_key".to_string(),
        Value::String(identity.session_key),
    );
    map.insert(
        "platform".to_string(),
        Value::String(identity.platform),
    );
    map.insert(
        "prompt".to_string(),
        Value::String(redact_prompt(prompt)),
    );
    for (key, value) in extra {
        map.insert((*key).to_string(), value.clone());
    }
    if let Some(session_key) = session_key {
        map.insert(
            "session_key".to_string(),
            Value::String(session_key.to_string()),
        );
    }
    let request_id = map
        .get("request_id")
        .and_then(Value::as_str)
        .unwrap_or(&generated)
        .to_string();
    (HumanInputRequest::new(request_id), Value::Object(map))
}

/// Fire `on_human_input_request`, run the human wait, then fire
/// `on_human_input_resolved` exactly once — even when `run` panics (the
/// panic resumes after the resolved hook, mirroring `try/finally`).
///
/// `run` sets `request.outcome` to how the wait ended (`"provided"`,
/// `"submitted"`, `"once"`, …); an empty outcome — including a block that
/// never sets one or one that panics first — resolves as `"error"`.
pub fn with_human_input_request<R>(
    kind: &str,
    prompt: &str,
    session_key: Option<&str>,
    extra: &[(&str, Value)],
    run: impl FnOnce(&mut HumanInputRequest) -> R,
) -> R {
    let (mut request, payload) = request_payload(kind, prompt, session_key, extra);
    fire_hook(HOOK_REQUEST, &payload);
    let result = catch_unwind(AssertUnwindSafe(|| run(&mut request)));
    let mut resolved = payload.clone();
    if let Value::Object(ref mut map) = resolved {
        map.insert(
            "outcome".to_string(),
            Value::String(request.resolve_outcome()),
        );
    }
    fire_hook(HOOK_RESOLVED, &resolved);
    match result {
        Ok(value) => value,
        Err(panic) => resume_unwind(panic),
    }
}
