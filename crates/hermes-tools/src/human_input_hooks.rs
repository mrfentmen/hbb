//! Plugin observers for every point where the agent blocks on a human.
//!
//! PARITY: `approval/human_input_hooks.py` @ a6d60ed (72 lines, ported 1:1
//! for observable behavior). `tools/human_input_hooks.py` @ a6d60ed (34
//! lines) is a generated shim — it only forwards to
//! `approval.human_input_hooks` (see `hermes_agent/compat/moves.py`:
//! `"tools.human_input_hooks": "approval.human_input_hooks"`) — so this
//! module ports the real behavior from the `approval` target and documents
//! the shim relationship here instead of duplicating it.
//!
//! Upstream contract (`tests/tools/test_human_input_hooks.py`,
//! `tests/tui_gateway/test_human_input_hooks_tui.py`,
//! `tests/tools/test_approval_plugin_hooks.py`):
//! - `human_input_request(kind, prompt, session_key, **extra)` fires
//!   `on_human_input_request` before the human wait and exactly one
//!   `on_human_input_resolved` after, sharing `kind`, `request_id`,
//!   `session_id`, `session_key`, `platform`, `prompt`, and `extra`.
//! - The request payload carries no `outcome`; the resolved payload carries
//!   `outcome` as `str(request.outcome or "error")` — an exception escaping
//!   the block, or a block that never sets `outcome`, resolves as `error`.
//! - Observers only: return values ignored, a failing plugin never affects
//!   the prompt, and dispatch failures are swallowed with a debug log.
//! - Payloads never carry what the human typed (password, answers); `prompt`
//!   is force-redacted with hidden characters shown, and a redaction failure
//!   yields `""` — never the raw text.
//! - Identity lookup failure yields empty strings and never breaks the
//!   prompt. `platform` falls back to `"cli"` on the success path.
//!
//! PORT SEAMS (documented divergences):
//! - Upstream redaction is `agent.redact.redact_approval_display(force=True)`
//!   plus `sanitize_command_for_display` (pattern passes, blank-glyph and
//!   padding markers). The default here applies the crate's real secret
//!   redactor (`crate::guard::redact_secrets`: shaped tokens, bearer, and
//!   `key=value` credentials) plus control-character escaping so hidden
//!   bytes stay visible. Platforms needing the full pass inject it with
//!   [`set_redact_hook`]; a hook error or panic fails closed to `""`.
//! - Upstream identity reads `approval.context` session state plus
//!   `gateway.session_context` env. Those layers are unported, so the
//!   default reads `HERMES_PLATFORM` (else `"cli"`) with empty session ids;
//!   platforms inject the full lookup with [`set_identity_hook`]. A hook
//!   failure fails closed to empty strings.
//! - Upstream dispatch is `hermes_cli.lifecycle.invoke_hook`; here it is an
//!   injectable [`InvokeHook`] (default: no-op). Panics are caught and
//!   swallowed so observers can never break a human prompt.
//! - Upstream `human_input_request` is a `@contextmanager`; here it is an
//!   explicit begin/finish pair plus [`with_human_input_request`], which
//!   runs the closure and always fires the resolved hook — including when
//!   the closure panics (the panic resumes after the `error` resolution,
//!   mirroring the `finally`).

use std::collections::BTreeMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Mutex, OnceLock};

use serde_json::Value;

/// Hook fired before the human wait.
pub const ON_HUMAN_INPUT_REQUEST: &str = "on_human_input_request";
/// Hook fired exactly once when the wait ends.
pub const ON_HUMAN_INPUT_RESOLVED: &str = "on_human_input_resolved";
/// Both hooks; mirrors `hermes_cli.plugins.VALID_HOOKS` membership.
pub const HUMAN_INPUT_HOOKS: [&str; 2] = [ON_HUMAN_INPUT_REQUEST, ON_HUMAN_INPUT_RESOLVED];
/// Outcome used when the block raised or never set one.
pub const ERROR_OUTCOME: &str = "error";
/// Platform fallback on the success path (upstream `"cli"`).
pub const FALLBACK_PLATFORM: &str = "cli";

/// Who is waiting, and where. Empty strings on lookup failure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HumanInputIdentity {
    pub session_id: String,
    pub session_key: String,
    pub platform: String,
}

impl HumanInputIdentity {
    pub fn empty() -> Self {
        Self {
            session_id: String::new(),
            session_key: String::new(),
            platform: String::new(),
        }
    }
}

/// Handle yielded by [`begin_request`]; set `outcome` before the block ends.
///
/// Upstream `HumanInputRequest` dataclass (`request_id`, `outcome = ""`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HumanInputRequest {
    pub request_id: String,
    pub outcome: String,
}

impl HumanInputRequest {
    pub fn new(request_id: impl Into<String>) -> Self {
        Self {
            request_id: request_id.into(),
            outcome: String::new(),
        }
    }

    pub fn set_outcome(&mut self, outcome: impl Into<String>) {
        self.outcome = outcome.into();
    }

    /// `str(request.outcome or "error")`: empty stays `error`.
    pub fn resolved_outcome(&self) -> String {
        resolve_outcome(&self.outcome)
    }
}

/// One hook payload. The request form has `outcome: None`; the resolved
/// form has `outcome: Some(_)`. `extra` carries upstream `**extra`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HumanInputPayload {
    pub kind: String,
    pub request_id: String,
    pub session_id: String,
    pub session_key: String,
    pub platform: String,
    pub prompt: String,
    pub outcome: Option<String>,
    pub extra: BTreeMap<String, Value>,
}

/// Force-redact hook: full `redact_approval_display(force=True)` equivalent.
/// `Err` (or panic) fails closed to `""` — never the raw text.
pub type RedactHook = dyn Fn(&str) -> Result<String, String> + Send + Sync;
/// Full session-identity lookup hook. Failure fails closed to empty strings.
pub type IdentityHook = dyn Fn() -> HumanInputIdentity + Send + Sync;
/// Observer dispatch hook (`invoke_hook` equivalent). Panics swallowed.
pub type InvokeHook = dyn Fn(&str, &HumanInputPayload) + Send + Sync;

static REDACT_HOOK: OnceLock<Mutex<Option<Arc<RedactHook>>>> = OnceLock::new();
static IDENTITY_HOOK: OnceLock<Mutex<Option<Arc<IdentityHook>>>> = OnceLock::new();
static INVOKE_HOOK: OnceLock<Mutex<Option<Arc<InvokeHook>>>> = OnceLock::new();

/// Install (or clear with `None`) the prompt redaction hook.
pub fn set_redact_hook(hook: Option<Arc<RedactHook>>) {
    *REDACT_HOOK
        .get_or_init(|| Mutex::new(None))
        .lock()
        .expect("redact hook lock") = hook;
}

/// Install (or clear with `None`) the identity lookup hook.
pub fn set_identity_hook(hook: Option<Arc<IdentityHook>>) {
    *IDENTITY_HOOK
        .get_or_init(|| Mutex::new(None))
        .lock()
        .expect("identity hook lock") = hook;
}

/// Install (or clear with `None`) the observer dispatch hook.
pub fn set_invoke_hook(hook: Option<Arc<InvokeHook>>) {
    *INVOKE_HOOK
        .get_or_init(|| Mutex::new(None))
        .lock()
        .expect("invoke hook lock") = hook;
}

fn redact_hook() -> Option<Arc<RedactHook>> {
    REDACT_HOOK
        .get()
        .and_then(|m| m.lock().ok())
        .and_then(|guard| guard.clone())
}

fn identity_hook() -> Option<Arc<IdentityHook>> {
    IDENTITY_HOOK
        .get()
        .and_then(|m| m.lock().ok())
        .and_then(|guard| guard.clone())
}

fn invoke_hook() -> Option<Arc<InvokeHook>> {
    INVOKE_HOOK
        .get()
        .and_then(|m| m.lock().ok())
        .and_then(|guard| guard.clone())
}

/// `uuid.uuid4().hex`: 32 lowercase hex chars from the OS CSPRNG.
pub fn new_request_id_hex() -> String {
    use std::io::Read;
    let mut bytes = [0u8; 16];
    let mut rng = std::fs::File::open("/dev/urandom").expect("open /dev/urandom");
    rng.read_exact(&mut bytes).expect("read /dev/urandom");
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Empty outcome resolves as `"error"`; anything else passes through
/// unchanged (Python truthiness: only `""` is falsy).
pub fn resolve_outcome(outcome: &str) -> String {
    if outcome.is_empty() {
        ERROR_OUTCOME.to_string()
    } else {
        outcome.to_string()
    }
}

/// Make hidden bytes visible: keep `\t`/`\n`, escape other controls as
/// `\u{...}`. Ordinary non-ASCII text passes through untouched, so clean
/// text comes back unchanged.
pub fn escape_hidden_for_display(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        if ch == '\t' || ch == '\n' {
            out.push(ch);
        } else if ch.is_control() {
            out.push_str(&ch.escape_unicode().to_string());
        } else {
            out.push(ch);
        }
    }
    out
}

/// Default force-redact: shaped-secret redaction, then hidden-byte
/// escaping. Never fails and never returns unredacted secrets.
pub fn default_redact_prompt(text: &str) -> String {
    escape_hidden_for_display(&crate::guard::redact_secrets(text))
}

/// Redact `text`, failing closed to `""` on hook error or panic.
pub fn redact_prompt(text: &str) -> String {
    let Some(hook) = redact_hook() else {
        return default_redact_prompt(text);
    };
    match catch_unwind(AssertUnwindSafe(|| hook(text))) {
        Ok(Ok(redacted)) => redacted,
        Ok(Err(_)) | Err(_) => {
            log::debug!("human-input hook prompt redaction failed");
            String::new()
        }
    }
}

/// Default identity: `HERMES_PLATFORM` or `"cli"`, empty session ids.
pub fn default_identity() -> HumanInputIdentity {
    let platform = std::env::var("HERMES_PLATFORM")
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| FALLBACK_PLATFORM.to_string());
    HumanInputIdentity {
        session_id: String::new(),
        session_key: String::new(),
        platform,
    }
}

/// Resolve identity, failing closed to empty strings on hook panic.
pub fn resolve_identity() -> HumanInputIdentity {
    let Some(hook) = identity_hook() else {
        return default_identity();
    };
    match catch_unwind(AssertUnwindSafe(|| hook())) {
        Ok(identity) => identity,
        Err(_) => {
            log::debug!("human-input hook identity lookup failed");
            HumanInputIdentity::empty()
        }
    }
}

/// Pure builder: request payload from already-redacted prompt and identity.
/// `session_key_override` wins over the identity's key (upstream
/// `session_key is not None` branch). No hooks fire here.
pub fn build_request_payload(
    kind: &str,
    redacted_prompt: &str,
    identity: &HumanInputIdentity,
    request_id: &str,
    session_key_override: Option<&str>,
    extra: BTreeMap<String, Value>,
) -> HumanInputPayload {
    HumanInputPayload {
        kind: kind.to_string(),
        request_id: request_id.to_string(),
        session_id: identity.session_id.clone(),
        session_key: session_key_override
            .unwrap_or(&identity.session_key)
            .to_string(),
        platform: identity.platform.clone(),
        prompt: redacted_prompt.to_string(),
        outcome: None,
        extra,
    }
}

/// Pure builder: resolved payload shares every request field and adds
/// `outcome` (`""` becomes `"error"`).
pub fn build_resolved_payload(
    request_payload: &HumanInputPayload,
    outcome: &str,
) -> HumanInputPayload {
    HumanInputPayload {
        kind: request_payload.kind.clone(),
        request_id: request_payload.request_id.clone(),
        session_id: request_payload.session_id.clone(),
        session_key: request_payload.session_key.clone(),
        platform: request_payload.platform.clone(),
        prompt: request_payload.prompt.clone(),
        outcome: Some(resolve_outcome(outcome)),
        extra: request_payload.extra.clone(),
    }
}

/// Dispatch one hook call; panics swallowed so observers never break a
/// human prompt. `None` hook is a no-op.
pub fn dispatch_with(
    hook_name: &str,
    payload: &HumanInputPayload,
    hook: Option<&Arc<InvokeHook>>,
) {
    if let Some(hook) = hook {
        if catch_unwind(AssertUnwindSafe(|| hook(hook_name, payload))).is_err() {
            log::debug!("{hook_name} dispatch failed");
        }
    }
}

/// Dispatch through the registered global hook (swallows panics).
pub fn fire(hook_name: &str, payload: &HumanInputPayload) {
    dispatch_with(hook_name, payload, invoke_hook().as_ref());
}

/// Begin a human wait: new id, redacted prompt, resolved identity, and the
/// `on_human_input_request` fire. Returns the fired payload plus the live
/// request handle whose `outcome` the caller sets before finishing.
pub fn begin_request(
    kind: &str,
    prompt: &str,
    session_key_override: Option<&str>,
    extra: BTreeMap<String, Value>,
) -> (HumanInputPayload, HumanInputRequest) {
    let identity = resolve_identity();
    let redacted = redact_prompt(prompt);
    let request = HumanInputRequest::new(new_request_id_hex());
    let payload = build_request_payload(
        kind,
        &redacted,
        &identity,
        &request.request_id,
        session_key_override,
        extra,
    );
    fire(ON_HUMAN_INPUT_REQUEST, &payload);
    (payload, request)
}

/// Finish a human wait: build the resolved payload from the request's
/// outcome, fire `on_human_input_resolved`, and return what was fired.
pub fn finish_request(
    request_payload: &HumanInputPayload,
    request: &HumanInputRequest,
) -> HumanInputPayload {
    let resolved = build_resolved_payload(request_payload, &request.outcome);
    fire(ON_HUMAN_INPUT_RESOLVED, &resolved);
    resolved
}

/// Run `f` as the human wait: fires request, runs the block, then fires
/// exactly one resolved payload. A panicking block still resolves as
/// `error` before the panic resumes (mirrors the `finally`).
pub fn with_human_input_request<R>(
    kind: &str,
    prompt: &str,
    session_key_override: Option<&str>,
    extra: BTreeMap<String, Value>,
    f: impl FnOnce(&mut HumanInputRequest) -> R,
) -> (R, HumanInputPayload) {
    let (payload, mut request) = begin_request(kind, prompt, session_key_override, extra);
    let result = catch_unwind(AssertUnwindSafe(|| f(&mut request)));
    match result {
        Ok(value) => {
            let resolved = finish_request(&payload, &request);
            (value, resolved)
        }
        Err(panic) => {
            request.outcome = String::new();
            let resolved = finish_request(&payload, &request);
            std::panic::resume_unwind(panic);
        }
    }
}
