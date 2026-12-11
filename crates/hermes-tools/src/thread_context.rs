//! Propagate agent-turn context into worker threads that dispatch Hermes tools.
//!
//! PARITY: tools/thread_context.py @ a6d60ed (34 LOC shim; the behavior lives
//! in the worker-thread section of tools/context.py:
//! `prompt_callback_accessors`, `capture_thread_callbacks`,
//! `propagate_context_to_thread`).
//!
//! A bare `std::thread` / `ThreadPoolExecutor` worker starts with no tool
//! context: the approval session/platform ContextVars and the thread-local
//! prompt callbacks are lost, so gateway sessions could fall into
//! non-interactive auto-approve and dangerous commands could run without
//! prompting. This helper factors out that capture/install/clear lifecycle.
//!
//! Usage — call [`propagate_context_to_thread`] **on the parent thread** (it
//! snapshots the parent's callbacks at call time) and use the returned
//! callable as the worker's target:
//!
//! ```text
//! thread::spawn(propagate_context_to_thread(worker_fn));
//! // or
//! executor.submit(propagate_context_to_thread(worker_fn));
//! ```
//!
//! All seven upstream prompt slots are installed for the worker's lifetime
//! and always cleared on exit (via an RAII guard — the Rust equivalent of
//! upstream's `finally`), so a recycled thread never holds a stale reference
//! to a disposed CLI instance. Rust has no `*args`/`**kwargs`; callers with
//! several arguments pack them into one tuple or struct (see the
//! multiple-argument test), which the wrapper forwards unchanged.
//!
//! SEAMS (documented):
//!  * Callback slots: upstream reads/writes `tools.terminal_tool`'s
//!    thread-local `_callback_tls`, `agent.vault_backends.unlock`'s prompt
//!    thread-locals, and `hermes_cli.plugins`' thread-local tool whitelist.
//!    None of those modules are ported yet; the slots below live here and
//!    expose the same accessor functions, which those ports will re-export
//!    (or move) when they land.
//!  * ContextVars: upstream copies `contextvars.Context`; the approval
//!    /gateway contextvars layer will install a snapshot factory via
//!    [`set_context_snapshot_factory`]. Until then the context is empty and
//!    `run` is identity — matching a process with no ContextVars registered.

use std::any::Any;
use std::cell::RefCell;
use std::collections::HashSet;
use std::sync::{Arc, Mutex, OnceLock};

/// Opaque terminal-tool callback payload (approval / sudo password prompt).
/// thread_context only carries these between threads; the terminal_tool port
/// defines the concrete callable types and downcasts on use.
pub type ToolCallback = dyn Any + Send + Sync;

thread_local! {
    static APPROVAL_CB: RefCell<Option<Arc<ToolCallback>>> = const { RefCell::new(None) };
    static SUDO_CB: RefCell<Option<Arc<ToolCallback>>> = const { RefCell::new(None) };
    static UNLOCK_CB: RefCell<Option<Arc<ToolCallback>>> = const { RefCell::new(None) };
    static SAVE_LOGIN_CB: RefCell<Option<Arc<ToolCallback>>> = const { RefCell::new(None) };
    static CODE_CB: RefCell<Option<Arc<ToolCallback>>> = const { RefCell::new(None) };
    static SESSION_ID: RefCell<Option<Arc<String>>> = const { RefCell::new(None) };
    static TOOL_WHITELIST: RefCell<Option<Arc<ToolWhitelist>>> = const { RefCell::new(None) };
}

/// Current thread's approval-prompt callback (mirrors
/// `terminal_tool._get_approval_callback()`).
pub fn get_approval_callback() -> Option<Arc<ToolCallback>> {
    APPROVAL_CB.with(|slot| slot.borrow().clone())
}

/// Current thread's sudo-password-prompt callback (mirrors
/// `terminal_tool._get_sudo_password_callback()`).
pub fn get_sudo_password_callback() -> Option<Arc<ToolCallback>> {
    SUDO_CB.with(|slot| slot.borrow().clone())
}

/// Register (or clear) the current thread's approval callback (mirrors
/// `terminal_tool.set_approval_callback`).
pub fn set_approval_callback(cb: Option<Arc<ToolCallback>>) {
    APPROVAL_CB.with(|slot| *slot.borrow_mut() = cb);
}

/// Register (or clear) the current thread's sudo-password callback (mirrors
/// `terminal_tool.set_sudo_password_callback`).
pub fn set_sudo_password_callback(cb: Option<Arc<ToolCallback>>) {
    SUDO_CB.with(|slot| *slot.borrow_mut() = cb);
}

/// Current thread's password-manager unlock-prompt callback (mirrors
/// `vault_unlock.get_unlock_prompt_callback()`).
pub fn get_unlock_prompt_callback() -> Option<Arc<ToolCallback>> {
    UNLOCK_CB.with(|slot| slot.borrow().clone())
}

/// Register (or clear) the current thread's unlock-prompt callback (mirrors
/// `vault_unlock.set_unlock_prompt_callback`).
pub fn set_unlock_prompt_callback(cb: Option<Arc<ToolCallback>>) {
    UNLOCK_CB.with(|slot| *slot.borrow_mut() = cb);
}

/// Current thread's save-login-prompt callback (mirrors
/// `vault_unlock.get_save_login_prompt_callback()`).
pub fn get_save_login_prompt_callback() -> Option<Arc<ToolCallback>> {
    SAVE_LOGIN_CB.with(|slot| slot.borrow().clone())
}

/// Register (or clear) the current thread's save-login-prompt callback
/// (mirrors `vault_unlock.set_save_login_prompt_callback`).
pub fn set_save_login_prompt_callback(cb: Option<Arc<ToolCallback>>) {
    SAVE_LOGIN_CB.with(|slot| *slot.borrow_mut() = cb);
}

/// Current thread's one-time-code-prompt callback (mirrors
/// `vault_unlock.get_code_prompt_callback()`).
pub fn get_code_prompt_callback() -> Option<Arc<ToolCallback>> {
    CODE_CB.with(|slot| slot.borrow().clone())
}

/// Register (or clear) the current thread's code-prompt callback (mirrors
/// `vault_unlock.set_code_prompt_callback`).
pub fn set_code_prompt_callback(cb: Option<Arc<ToolCallback>>) {
    CODE_CB.with(|slot| *slot.borrow_mut() = cb);
}

/// Current thread's vault owner session id (mirrors
/// `vault_unlock.get_current_session_id()`).
pub fn get_current_session_id() -> Option<Arc<String>> {
    SESSION_ID.with(|slot| slot.borrow().clone())
}

/// Register (or clear) the current thread's vault owner session id (mirrors
/// `vault_unlock.set_current_session_id`).
pub fn set_current_session_id(id: Option<Arc<String>>) {
    SESSION_ID.with(|slot| *slot.borrow_mut() = id);
}

/// Dispatch-side tool whitelist for the current thread: the allowlist a
/// background fork enforces on its parallel workers (mirrors the
/// `hermes_cli.plugins` thread-local checked by
/// `_get_pre_tool_call_directive_details`). Absent means unrestricted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolWhitelist {
    /// Tool names the thread may dispatch.
    pub allowed: HashSet<String>,
    /// Denial message template; `{tool_name}` is replaced with the blocked
    /// tool's name (mirrors the upstream `deny_msg_fmt`).
    pub deny_fmt: String,
}

/// Default denial template (mirrors the upstream `set_thread_tool_whitelist`
/// default).
pub const DEFAULT_WHITELIST_DENY_FMT: &str =
    "Tool '{tool_name}' denied: not in this thread's tool whitelist";

/// Current thread's tool whitelist, or `None` when unrestricted (mirrors the
/// upstream `_get_tool_whitelist` empty case).
pub fn get_thread_tool_whitelist() -> Option<Arc<ToolWhitelist>> {
    TOOL_WHITELIST.with(|slot| slot.borrow().clone())
}

/// Restrict the current thread to *allowed* (mirrors
/// `hermes_cli.plugins.set_thread_tool_whitelist`; `None` clears back to
/// unrestricted, and a missing format falls back to
/// [`DEFAULT_WHITELIST_DENY_FMT`]).
pub fn set_thread_tool_whitelist(allowed: Option<HashSet<String>>, deny_fmt: Option<&str>) {
    match allowed {
        None => clear_thread_tool_whitelist(),
        Some(allowed) => TOOL_WHITELIST.with(|slot| {
            *slot.borrow_mut() = Some(Arc::new(ToolWhitelist {
                allowed,
                deny_fmt: match deny_fmt {
                    Some(fmt) => fmt.to_owned(),
                    None => DEFAULT_WHITELIST_DENY_FMT.to_owned(),
                },
            }));
        }),
    }
}

/// Lift the current thread's tool restriction (mirrors
/// `hermes_cli.plugins.clear_thread_tool_whitelist`).
pub fn clear_thread_tool_whitelist() {
    TOOL_WHITELIST.with(|slot| *slot.borrow_mut() = None);
}

/// Denial message when *tool_name* is outside the current thread's whitelist,
/// or `None` when the call is allowed (mirrors the whitelist half of the
/// upstream `_get_pre_tool_call_directive_details` block/allow answer).
pub fn check_thread_tool_whitelist(tool_name: &str) -> Option<String> {
    let slot = get_thread_tool_whitelist()?;
    if slot.allowed.contains(tool_name) {
        None
    } else {
        Some(slot.deny_fmt.replace("{tool_name}", tool_name))
    }
}

/// The current thread's installed prompt callbacks, captured as one value
/// (mirrors upstream `capture_thread_callbacks`, which returns the
/// `(setter, callback)` pairs whose callback is not `None` for the
/// elicitation consent hop over `asyncio.to_thread`).
#[derive(Clone, Default)]
pub struct CapturedThreadCallbacks {
    /// Parent's approval callback (`None` when unset — never installed).
    pub approval: Option<Arc<ToolCallback>>,
    /// Parent's sudo-password callback.
    pub sudo: Option<Arc<ToolCallback>>,
    /// Parent's vault unlock-prompt callback.
    pub unlock: Option<Arc<ToolCallback>>,
    /// Parent's vault save-login-prompt callback.
    pub save_login: Option<Arc<ToolCallback>>,
    /// Parent's vault one-time-code-prompt callback.
    pub code: Option<Arc<ToolCallback>>,
    /// Parent's vault owner session id.
    pub session_id: Option<Arc<String>>,
    /// Parent's dispatch-side tool whitelist.
    pub whitelist: Option<Arc<ToolWhitelist>>,
}

impl CapturedThreadCallbacks {
    /// Whether no callback was installed (mirrors an empty capture tuple).
    pub fn is_empty(&self) -> bool {
        self.approval.is_none()
            && self.sudo.is_none()
            && self.unlock.is_none()
            && self.save_login.is_none()
            && self.code.is_none()
            && self.session_id.is_none()
            && self.whitelist.is_none()
    }

    /// Install every non-`None` entry on the current thread (mirrors the
    /// upstream install loop, which skips `None` callbacks).
    pub fn install_non_none(&self) {
        if let Some(cb) = &self.approval {
            set_approval_callback(Some(cb.clone()));
        }
        if let Some(cb) = &self.sudo {
            set_sudo_password_callback(Some(cb.clone()));
        }
        if let Some(cb) = &self.unlock {
            set_unlock_prompt_callback(Some(cb.clone()));
        }
        if let Some(cb) = &self.save_login {
            set_save_login_prompt_callback(Some(cb.clone()));
        }
        if let Some(cb) = &self.code {
            set_code_prompt_callback(Some(cb.clone()));
        }
        if let Some(id) = &self.session_id {
            set_current_session_id(Some(id.clone()));
        }
        if let Some(list) = &self.whitelist {
            TOOL_WHITELIST.with(|slot| *slot.borrow_mut() = Some(list.clone()));
        }
    }
}

/// `(setter, callback)` snapshot of the *current* thread's prompt callbacks:
/// every installed callback, the session id, and the tool whitelist
/// (mirrors `capture_thread_callbacks`; empty when none are installed).
pub fn capture_thread_callbacks() -> CapturedThreadCallbacks {
    CapturedThreadCallbacks {
        approval: get_approval_callback(),
        sudo: get_sudo_password_callback(),
        unlock: get_unlock_prompt_callback(),
        save_login: get_save_login_prompt_callback(),
        code: get_code_prompt_callback(),
        session_id: get_current_session_id(),
        whitelist: get_thread_tool_whitelist(),
    }
}

/// Clear every propagated slot on the current thread (mirrors the upstream
/// `finally` loop, which resets all installers so a recycled worker keeps
/// nothing from a previous call).
pub fn clear_propagated_callbacks() {
    set_approval_callback(None);
    set_sudo_password_callback(None);
    set_unlock_prompt_callback(None);
    set_save_login_prompt_callback(None);
    set_code_prompt_callback(None);
    set_current_session_id(None);
    clear_thread_tool_whitelist();
}

/// Clears all propagated callbacks on drop — the Rust equivalent of
/// upstream's `finally:` so the worker thread is cleaned even when the
/// target panics.
struct CallbackClearGuard;

impl Drop for CallbackClearGuard {
    fn drop(&mut self) {
        clear_propagated_callbacks();
    }
}

/// A captured parent-thread context, mirror of `contextvars.copy_context()`.
/// Implementors must not leak the context past `run`'s return (like
/// `Context.run`'s enter/exit discipline).
pub trait ContextSnapshot: Send + Sync {
    /// Run `f` under this snapshot's context.
    fn run(&self, f: Box<dyn FnOnce() + Send>);
}

/// Factory seam: produces the calling thread's context snapshot (mirror of
/// `contextvars.copy_context()`).
pub type SnapshotFactory = dyn Fn() -> Arc<dyn ContextSnapshot> + Send + Sync;

static SNAPSHOT_FACTORY: OnceLock<Mutex<Option<Arc<SnapshotFactory>>>> = OnceLock::new();

/// Install (or clear) the context-snapshot factory. The approval/gateway
/// contextvars layer installs one; without it the context is empty.
pub fn set_context_snapshot_factory(factory: Option<Arc<SnapshotFactory>>) {
    let cell = SNAPSHOT_FACTORY.get_or_init(|| Mutex::new(None));
    *cell.lock().unwrap() = factory;
}

/// Empty context snapshot: run is identity (no ContextVars registered).
struct EmptySnapshot;

impl ContextSnapshot for EmptySnapshot {
    fn run(&self, f: Box<dyn FnOnce() + Send>) {
        f();
    }
}

fn capture_snapshot() -> Arc<dyn ContextSnapshot> {
    if let Some(cell) = SNAPSHOT_FACTORY.get() {
        if let Ok(guard) = cell.lock() {
            if let Some(factory) = &*guard {
                return factory();
            }
        }
    }
    Arc::new(EmptySnapshot)
}

/// Wrap *target* for execution on a worker thread with the *current* thread's
/// ContextVars and per-thread prompt callbacks propagated (approval, sudo,
/// vault unlock prompts, owner session id, tool whitelist).
///
/// Call this on the parent thread; pass the returned callable as the
/// thread/executor target. The target (and its captures) must be
/// `Send + Sync`: it is owned by the wrapper and is invoked from a worker
/// thread, where Python's GIL would otherwise mask shared mutable state. The returned callable forwards its argument to
/// *target* and returns its result. It is callable multiple times (each call
/// reinstalls the captured callbacks and clears them on exit).
///
/// Fail-closed semantics are preserved structurally: callbacks the parent did
/// not install stay `None` on the worker, so dangerous commands are denied by
/// `prompt_dangerous_approval` and the gateway approval queue blocks. The
/// upstream defensive try/except branches around capture/install/clear cover
/// import and setter failures that cannot happen with the built-in
/// thread-local slots, so they are unreachable and are not repeated here.
pub fn propagate_context_to_thread<F, A, R>(target: F) -> impl Fn(A) -> R + Send + 'static
where
    F: Fn(A) -> R + Send + Sync + 'static,
    A: Send + 'static,
    R: Send + 'static,
{
    // Parent-thread capture (mirrors contextvars.copy_context() +
    // capture_thread_callbacks()).
    let ctx = capture_snapshot();
    let installs = capture_thread_callbacks();
    let target = Arc::new(target);

    move |args: A| {
        let result_slot = Arc::new(Mutex::new(None::<R>));
        let slot = result_slot.clone();
        let target = target.clone();
        let installs = installs.clone();

        let run_body: Box<dyn FnOnce() + Send> = Box::new(move || {
            // Install propagated callbacks for the worker's lifetime; only
            // non-None callbacks are installed (mirrors upstream).
            installs.install_non_none();
            // Cleared on exit (even on panic) so a recycled thread never
            // holds a stale reference to a disposed CLI instance.
            let _clear_guard = CallbackClearGuard;

            let result = (*target)(args);
            *slot.lock().unwrap() = Some(result);
        });

        ctx.run(run_body);
        // Bind before the block ends so the MutexGuard (and its borrow of
        // result_slot) drops inside the same scope as the Arc.
        {
            let mut guard = result_slot.lock().unwrap();
            guard
                .take()
                .expect("propagate_context_to_thread: worker target must run exactly once")
        }
    }
}
