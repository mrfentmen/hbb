//! Per-turn terminal scope: profile-scoped `TERMINAL_*` policy.
//!
//! PARITY: `tools/terminal_scope.py` @ a6d60ed is a generated shim (34 lines)
//! that forwards to `terminal_backends/terminal_scope.py` (313 lines). This
//! module ports the shim target's scope-isolation core: the per-turn policy
//! replaces ambient process-env reads, and an unresolvable policy fails
//! closed instead of inheriting the launch profile's authority (#68559).
//!
//! DOCUMENTED DIVERGENCES (same names as in module docs):
//! - Scope storage is a thread-local stack. Upstream keeps the policy in the
//!   `hermes_scope` ContextVar (`current_state().terminal`); each worker
//!   thread here carries its own stack, so a scope must be installed on the
//!   thread that reads it (same reason `env_probe` resolves the backend in
//!   the caller's context).
//! - Cross-profile checks (`ScopeSwitchRefused`, `owns_bound_scope`,
//!   `legacy_switch`) belong to the runtime-scope lane and are not enforced
//!   here: this module stores the installed policy, it never moves a scope.
//! - Profile construction (`build_profile_terminal_scope`,
//!   `default_terminal_scope`, `install_profile_terminal_scope`, the managed
//!   overlay, and the gateway cwd-placeholder resolution) reads
//!   `hermes_cli.config`, `managed_scope`, and gateway state owned by the
//!   config/gateway lanes. Callers install the prepared map with
//!   [`set_terminal_scope`] / [`install_scope`]; [`tool_level_defaults`],
//!   [`policy_insert`], and [`terminal_env_value`] carry the pure mapping
//!   rules so those lanes encode values exactly like upstream.

use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, Mutex};

/// Upstream `TerminalPolicyUnavailable`: the routed profile's policy exists
/// but cannot be read/parsed. Reads under a refusal scope fail closed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerminalPolicyUnavailable {
    message: String,
}

impl TerminalPolicyUnavailable {
    /// Build the error carrying only the human-readable reason.
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }

    /// Upstream `str(exc)`: the constructor message, nothing else.
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for TerminalPolicyUnavailable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for TerminalPolicyUnavailable {}

/// Upstream `TerminalPolicyRefusal`: marker scope installed when policy
/// resolution failed. Carries only the reason; the policy map itself is
/// empty, so no ambient value can leak through it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerminalPolicyRefusal {
    reason: String,
}

impl TerminalPolicyRefusal {
    /// Mark the scope refused with the resolution failure reason.
    pub fn new(reason: impl Into<String>) -> Self {
        Self {
            reason: reason.into(),
        }
    }

    /// Why the policy could not be resolved.
    pub fn reason(&self) -> &str {
        &self.reason
    }
}

/// The installed per-turn scope: a complete `TERMINAL_*` policy, or the
/// refusal marker when resolution failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ActiveScope {
    /// Complete policy: omitted keys yield the caller default, never the
    /// process environment.
    Policy(HashMap<String, String>),
    /// Resolution failed: every read fails closed.
    Refusal(TerminalPolicyRefusal),
}

/// A profile policy built on its first read, not when the scope is bound
/// (upstream `DeferredTerminalPolicy`). Building the policy inside the
/// config load it reads from would deadlock; callers that never run a
/// terminal never pay for the read. Never fails: an unresolvable policy
/// resolves to the refusal scope.
pub struct DeferredTerminalPolicy {
    build: Mutex<Option<Box<dyn Fn() -> Result<HashMap<String, String>, String> + Send + Sync>>>,
    cached: Mutex<Option<ActiveScope>>,
}

impl DeferredTerminalPolicy {
    /// Hold a trusted builder; nothing runs until the first
    /// [`DeferredTerminalPolicy::resolve`].
    pub fn new(
        build: impl Fn() -> Result<HashMap<String, String>, String> + Send + Sync + 'static,
    ) -> Self {
        Self {
            build: Mutex::new(Some(Box::new(build))),
            cached: Mutex::new(None),
        }
    }

    /// The cached policy, building it once. Build failures and panics
    /// become the refusal scope (fail closed), never ambient authority.
    pub fn resolve(&self) -> ActiveScope {
        if let Some(scope) = self.cached.lock().expect("terminal-scope cache").clone() {
            return scope;
        }
        let build = self.build.lock().expect("terminal-scope build").take();
        let built = match build {
            Some(build) => {
                match std::panic::catch_unwind(std::panic::AssertUnwindSafe(build)) {
                    Ok(result) => result,
                    Err(_) => Err("terminal policy builder panicked".to_string()),
                }
            }
            None => Ok(HashMap::new()),
        };
        let scope = match built {
            Ok(policy) => ActiveScope::Policy(policy),
            Err(reason) => {
                log::warn!("terminal policy unavailable: {reason}");
                ActiveScope::Refusal(TerminalPolicyRefusal::new(reason))
            }
        };
        *self.cached.lock().expect("terminal-scope cache") = Some(scope.clone());
        scope
    }
}

impl fmt::Debug for DeferredTerminalPolicy {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("DeferredTerminalPolicy(..)")
    }
}

#[derive(Debug, Clone)]
enum StoredScope {
    Ready(ActiveScope),
    Deferred(Arc<DeferredTerminalPolicy>),
}

thread_local! {
    static SCOPE_STACK: RefCell<Vec<StoredScope>> = RefCell::new(Vec::new());
}

/// Token returned by the `set_*` installers; pass back to
/// [`reset_terminal_scope`]. Prefer [`install_scope`] for RAII.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScopeToken {
    depth: usize,
}

fn push_scope(stored: StoredScope) -> ScopeToken {
    SCOPE_STACK.with(|stack| {
        let mut stack = stack.borrow_mut();
        let token = ScopeToken { depth: stack.len() };
        stack.push(stored);
        token
    })
}

/// Install *mapping* as the current context's terminal policy.
pub fn set_terminal_scope(mapping: HashMap<String, String>) -> ScopeToken {
    push_scope(StoredScope::Ready(ActiveScope::Policy(mapping)))
}

/// Install the refusal scope directly (resolution already failed elsewhere).
pub fn set_refusal_scope(reason: impl Into<String>) -> ScopeToken {
    push_scope(StoredScope::Ready(ActiveScope::Refusal(
        TerminalPolicyRefusal::new(reason),
    )))
}

/// Install a lazily built policy; it resolves on the first read.
pub fn set_deferred_scope(policy: Arc<DeferredTerminalPolicy>) -> ScopeToken {
    push_scope(StoredScope::Deferred(policy))
}

/// Restore the stack to the depth held by *token*.
pub fn reset_terminal_scope(token: ScopeToken) {
    SCOPE_STACK.with(|stack| {
        let mut stack = stack.borrow_mut();
        stack.truncate(token.depth.min(stack.len()));
    });
}

fn resolve_stored(stored: &StoredScope) -> ActiveScope {
    match stored {
        StoredScope::Ready(scope) => scope.clone(),
        StoredScope::Deferred(deferred) => deferred.resolve(),
    }
}

/// The active scope mapping/refusal, or `None` when no scope is bound.
/// A deferred entry resolves (and caches) on this read.
pub fn get_terminal_scope() -> Option<ActiveScope> {
    SCOPE_STACK.with(|stack| stack.borrow().last().map(resolve_stored))
}

/// Raise when the active scope is a refusal scope (fail closed).
/// Non-scoped and policy-scoped contexts pass silently.
pub fn enforce_no_refusal() -> Result<(), TerminalPolicyUnavailable> {
    match get_terminal_scope() {
        Some(ActiveScope::Refusal(refusal)) => Err(refusal_error(refusal.reason())),
        _ => Ok(()),
    }
}

fn refusal_error(reason: &str) -> TerminalPolicyUnavailable {
    TerminalPolicyUnavailable::new(format!(
        "terminal policy unavailable for this profile: {reason}"
    ))
}

/// Authoritative read of a `TERMINAL_*` variable. No scope: process env,
/// then *default*. Refusal scope: fail closed. Policy scope: ONLY the
/// policy; a missing key yields *default*, never `os.environ`.
pub fn terminal_env(name: &str, default: &str) -> Result<String, TerminalPolicyUnavailable> {
    match get_terminal_scope() {
        None => Ok(std::env::var(name).unwrap_or_else(|_| default.to_string())),
        Some(ActiveScope::Policy(policy)) => {
            Ok(policy.get(name).cloned().unwrap_or_else(|| default.to_string()))
        }
        Some(ActiveScope::Refusal(refusal)) => Err(refusal_error(refusal.reason())),
    }
}

/// RAII guard for a bounded turn/fire: installs the policy and resets it on
/// drop, mirroring `install_and_reset_profile_terminal_scope`.
pub struct ScopeGuard {
    token: ScopeToken,
}

impl ScopeGuard {
    fn new(token: ScopeToken) -> Self {
        Self { token }
    }
}

impl Drop for ScopeGuard {
    fn drop(&mut self) {
        reset_terminal_scope(self.token);
    }
}

/// Install *mapping* for a bounded scope; resets when the guard drops.
pub fn install_scope(mapping: HashMap<String, String>) -> ScopeGuard {
    ScopeGuard::new(set_terminal_scope(mapping))
}

/// Install the refusal scope for a bounded scope; resets on drop.
pub fn install_refusal_scope(reason: impl Into<String>) -> ScopeGuard {
    ScopeGuard::new(set_refusal_scope(reason))
}

/// Tool-level policy defaults (`_TOOL_LEVEL_DEFAULTS`): keys whose default
/// lives in the terminal tool, winning over `DEFAULT_CONFIG` on overlap.
/// Values are stringified (`22`, `true`, `300`); the config lane maps each
/// cfg key to its `TERMINAL_*` var.
pub fn tool_level_defaults() -> [(&'static str, &'static str); 11] {
    [
        ("cwd", "."),
        ("ssh_host", ""),
        ("ssh_user", ""),
        ("ssh_port", "22"),
        ("ssh_key", ""),
        ("docker_orphan_reaper", "true"),
        ("docker_persist_across_processes", "true"),
        ("sandbox_dir", ""),
        ("lifetime_seconds", "300"),
        ("docker_shared_container_key", ""),
        ("home_mode", "auto"),
    ]
}

/// Insert one mapped `TERMINAL_*` entry (`_apply_terminal_mapping` rule):
/// `None` values are skipped, and `cwd` placeholders (`auto`, `cwd`, `.`)
/// are not policy values — they resolve per-surface later.
pub fn policy_insert(scope: &mut HashMap<String, String>, env_var: &str, value: Option<&str>) {
    let Some(value) = value else { return };
    if env_var == "TERMINAL_CWD" && ["auto", "cwd", "."].contains(&value.trim()) {
        return;
    }
    scope.insert(env_var.to_string(), value.to_string());
}

/// Encode one config value the way `_terminal_env_value` does: lists and
/// dicts become JSON (never Python repr), everything else its plain string.
/// `Null` is the caller-skipped `None`, reported as `None` here.
pub fn terminal_env_value(value: &serde_json::Value) -> Option<String> {
    match value {
        serde_json::Value::Null => None,
        serde_json::Value::String(s) => Some(s.clone()),
        _ => Some(serde_json::to_string(value).unwrap_or_default()),
    }
}
