//! Typed dispatch seam over the `hermes-tools` tool registry.
//!
//! This is the agent-side dispatch seam (the C3 "dispatch over the tools
//! registry" slice) that `hermes-agent` never had: it adds three things on
//! top of the existing [`hermes_tools::ToolRegistry`] without modifying it —
//!
//! - **Typed errors.** [`DispatchError`] variants carry the tool name only,
//!   never arguments or results, so a dispatch failure cannot leak secrets
//!   into `Debug`, logs, or `Display` output (RULES §8).
//! - **Timeouts.** [`Dispatcher::route`] runs the handler on a worker thread
//!   and bounds the caller's wait with `recv_timeout`, instead of hanging on
//!   a stuck handler forever.
//! - **Aliases.** The [`Dispatcher`] owns its own alias table. The registry's
//!   toolset aliases are a different surface and stay untouched, and the
//!   registry's own `ToolRegistry::dispatch` keeps its stringly JSON error
//!   contract for parity — this seam is strictly additive.
//!
//! # Ordering guarantees (task 85)
//!
//! 1. [`Dispatcher::resolve`] checks the registry for an **exact tool name
//!    first**, then the **alias table**. A registered tool whose name equals
//!    an alias always shadows that alias.
//! 2. Alias collisions are deterministic: **first registration wins**
//!    (task 82). `register_alias` on an already-registered alias is a no-op,
//!    so the winner depends only on registration order, never on hashing or
//!    map iteration.
//! 3. Name matching is verbatim end to end: the registry lookup itself does
//!    no case or whitespace normalization (that guarantee lives in
//!    `hermes-tools::registry` and is pinned there).
//!
//! For [`DispatchError::Timeout`] and [`DispatchError::HandlerFailed`] the
//! carried name is the resolved registry tool name; for
//! [`DispatchError::UnknownTool`] it is the requested name (resolution
//! failed, so there is no other).
//!
//! Task 89 (no-mock audit for dispatch code) and task 90 (secret scan for
//! dispatch fixtures) are owned by the CI xtask scanners; this module passes
//! both by construction — production code here is real, and the only
//! non-production code is the `#[cfg(test)]` handler doubles at the bottom.

use std::collections::HashMap;
use std::sync::{mpsc, RwLock};
use std::time::Duration;

use hermes_tools::{ToolRegistry, ToolResult};
use serde_json::Value;

/// Typed dispatch failure. Every variant carries the tool name only — never
/// arguments or results (task 87) — so any `Debug`/`Display` rendering of a
/// dispatch error is safe to log.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DispatchError {
    /// No exact tool and no alias resolved to a registry entry (covers the
    /// empty registry, task 83).
    #[error("unknown tool: {tool}")]
    UnknownTool { tool: String },
    /// The handler did not produce a result within the caller's timeout.
    #[error("tool timed out: {tool}")]
    Timeout { tool: String },
    /// The worker thread running the handler panicked.
    #[error("tool handler failed: {tool}")]
    HandlerFailed { tool: String },
}

/// Agent-side dispatcher: alias table + typed, timeout-bounded routing over
/// the shared tool registry.
pub struct Dispatcher {
    aliases: RwLock<HashMap<String, String>>,
}

impl Default for Dispatcher {
    fn default() -> Self {
        Self::new()
    }
}

impl Dispatcher {
    pub fn new() -> Self {
        Dispatcher {
            aliases: RwLock::new(HashMap::new()),
        }
    }

    /// Register `alias` -> `tool`. First registration wins: an alias that is
    /// already registered keeps its original target and the new mapping is
    /// ignored (task 82 — deterministic collision resolution).
    pub fn register_alias(&self, alias: &str, tool: &str) {
        let mut aliases = self.aliases.write().expect("alias lock");
        aliases
            .entry(alias.to_string())
            .or_insert_with(|| tool.to_string());
    }

    /// Snapshot of the alias table (alias -> target tool name).
    pub fn aliases(&self) -> HashMap<String, String> {
        self.aliases.read().expect("alias lock").clone()
    }

    /// Resolve `name` to a registry tool name: exact name first, then the
    /// alias table (task 85). Returns the resolved registry name.
    pub fn resolve(&self, registry: &ToolRegistry, name: &str) -> Option<String> {
        if registry.get_entry(name).is_some() {
            return Some(name.to_string());
        }
        self.aliases.read().expect("alias lock").get(name).cloned()
    }

    /// Route `name` (exact or alias) to its registry handler and run it with
    /// a timeout.
    pub fn route(
        &self,
        registry: &ToolRegistry,
        name: &str,
        args: Value,
        task_id: Option<&str>,
        user_task: Option<&str>,
        timeout: Duration,
    ) -> Result<Value, DispatchError> {
        let resolved = self
            .resolve(registry, name)
            .ok_or_else(|| DispatchError::UnknownTool {
                tool: name.to_string(),
            })?;
        // Re-fetch under the resolved name: an alias target could have been
        // deregistered between resolve and here.
        let Some(entry) = registry.get_entry(&resolved) else {
            return Err(DispatchError::UnknownTool {
                tool: name.to_string(),
            });
        };
        let handler = entry.handler.clone();
        let (tx, rx) = mpsc::channel();
        let task_id = task_id.map(str::to_string);
        let user_task = user_task.map(str::to_string);
        let handle = std::thread::spawn(move || {
            let result = handler.call(args, task_id.as_deref(), user_task.as_deref());
            // Send fails only after a caller timeout dropped the receiver;
            // discarding the result then is the timeout contract.
            let _ = tx.send(result);
        });
        // shortcut: timeout leaks the worker thread until the handler
        // returns; upgrade when the tool contract supports cancellation.
        match rx.recv_timeout(timeout) {
            Ok(ToolResult::Text(text)) => Ok(Value::String(text)),
            Ok(ToolResult::Multimodal(envelope)) => Ok(envelope),
            Err(mpsc::RecvTimeoutError::Timeout) => Err(DispatchError::Timeout { tool: resolved }),
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                // The sender lives only inside the worker, so a disconnect
                // while we are still waiting means it panicked before send.
                let _ = handle.join();
                Err(DispatchError::HandlerFailed { tool: resolved })
            }
        }
    }
}

#[cfg(test)]
mod tests {
    // Task 88: no test in this module touches a live provider, a socket, or
    // the environment — every handler is a local struct defined below, and
    // the registry is a fresh `ToolRegistry::new()` per test. The no-mock
    // audit (task 89) and the secret scan (task 90) are CI xtask scanners;
    // this module passes them by construction.

    use serde_json::json;
    use std::sync::Arc;

    use super::*;
    use hermes_tools::ToolHandler;

    /// Returns a fixed payload so tests can tell which handler ran.
    struct Fixed(&'static str);

    impl ToolHandler for Fixed {
        fn call(&self, _: Value, _: Option<&str>, _: Option<&str>) -> ToolResult {
            ToolResult::Text(self.0.to_string())
        }
    }

    /// Sleeps past any sane test timeout, then answers (task 84).
    struct Sleeper;

    impl ToolHandler for Sleeper {
        fn call(&self, _: Value, _: Option<&str>, _: Option<&str>) -> ToolResult {
            std::thread::sleep(Duration::from_millis(250));
            ToolResult::Text("late".to_string())
        }
    }

    /// Always panics — exercises the HandlerFailed arm (task 87).
    struct Panics;

    impl ToolHandler for Panics {
        fn call(&self, _: Value, _: Option<&str>, _: Option<&str>) -> ToolResult {
            panic!("handler exploded");
        }
    }

    fn register(reg: &ToolRegistry, name: &str, handler: Arc<dyn ToolHandler>) {
        reg.register(
            name,
            "test",
            json!({"description": "test tool", "properties": {}}),
            handler,
            None,
            None,
            vec![],
            None,
            None,
            None,
            None,
            None,
            false,
        )
        .expect("register");
    }

    const TIMEOUT: Duration = Duration::from_secs(1);

    // Tasks 81, 83: unknown tool name on an empty registry is a typed
    // UnknownTool, and a populated registry answers the same for a name it
    // never saw.
    #[test]
    fn unknown_tool_is_typed_unknown() {
        let reg = ToolRegistry::new();
        let dispatcher = Dispatcher::new();
        assert_eq!(
            dispatcher.route(&reg, "nope", json!({}), None, None, TIMEOUT),
            Err(DispatchError::UnknownTool {
                tool: "nope".to_string()
            })
        );
        register(&reg, "real", Arc::new(Fixed("real")));
        assert_eq!(
            dispatcher.route(&reg, "still-nope", json!({}), None, None, TIMEOUT),
            Err(DispatchError::UnknownTool {
                tool: "still-nope".to_string()
            })
        );
    }

    // Task 82: an alias collision is won by the FIRST registration, not by
    // hashing or iteration order.
    #[test]
    fn alias_collision_first_registration_wins() {
        let reg = ToolRegistry::new();
        register(&reg, "t1", Arc::new(Fixed("t1")));
        register(&reg, "t2", Arc::new(Fixed("t2")));

        let first = Dispatcher::new();
        first.register_alias("a", "t1");
        first.register_alias("a", "t2");
        assert_eq!(
            first.route(&reg, "a", json!({}), None, None, TIMEOUT),
            Ok(json!("t1"))
        );

        // Reversed order resolves the other way: the winner is the first
        // registration, not a property of the name.
        let second = Dispatcher::new();
        second.register_alias("a", "t2");
        second.register_alias("a", "t1");
        assert_eq!(
            second.route(&reg, "a", json!({}), None, None, TIMEOUT),
            Ok(json!("t2"))
        );
    }

    // Task 84: a handler that does not answer in time is a typed Timeout.
    #[test]
    fn slow_handler_times_out() {
        let reg = ToolRegistry::new();
        register(&reg, "slow", Arc::new(Sleeper));
        let dispatcher = Dispatcher::new();
        assert_eq!(
            dispatcher.route(
                &reg,
                "slow",
                json!({}),
                None,
                None,
                Duration::from_millis(50)
            ),
            Err(DispatchError::Timeout {
                tool: "slow".to_string()
            })
        );
    }

    // Task 86: snapshot of the routing table — alias map contents plus the
    // resolution order (exact name before alias, task 85).
    #[test]
    fn routing_table_snapshot() {
        let reg = ToolRegistry::new();
        register(&reg, "alpha", Arc::new(Fixed("alpha")));
        register(&reg, "beta", Arc::new(Fixed("beta")));
        let dispatcher = Dispatcher::new();
        dispatcher.register_alias("x", "alpha");
        dispatcher.register_alias("y", "beta");
        // Collides with the exact tool name "alpha" on purpose.
        dispatcher.register_alias("alpha", "beta");

        assert_eq!(
            dispatcher.aliases(),
            HashMap::from([
                ("x".to_string(), "alpha".to_string()),
                ("y".to_string(), "beta".to_string()),
                ("alpha".to_string(), "beta".to_string()),
            ])
        );
        // Exact name before alias: "alpha" runs the alpha tool, never the
        // alias that points at beta.
        assert_eq!(
            dispatcher.route(&reg, "alpha", json!({}), None, None, TIMEOUT),
            Ok(json!("alpha"))
        );
        // Plain aliases resolve to their first-registered target.
        assert_eq!(
            dispatcher.route(&reg, "x", json!({}), None, None, TIMEOUT),
            Ok(json!("alpha"))
        );
        assert_eq!(
            dispatcher.route(&reg, "y", json!({}), None, None, TIMEOUT),
            Ok(json!("beta"))
        );
        // And the resolution function agrees with the routing.
        assert_eq!(dispatcher.resolve(&reg, "alpha"), Some("alpha".to_string()));
        assert_eq!(dispatcher.resolve(&reg, "x"), Some("alpha".to_string()));
        assert_eq!(dispatcher.resolve(&reg, "zzz"), None);
    }

    // Task 87: dispatch errors carry the tool name only — the planted secret
    // in the arguments must never appear in any rendering of the error.
    #[test]
    fn errors_never_leak_arguments() {
        const SECRET: &str = "test-secret-value";
        let reg = ToolRegistry::new();
        register(&reg, "fail", Arc::new(Panics));
        let dispatcher = Dispatcher::new();
        let leaky_args = json!({"token": SECRET});

        let unknown = dispatcher
            .route(&reg, "sink-tool", leaky_args.clone(), None, None, TIMEOUT)
            .unwrap_err();
        let failed = dispatcher
            .route(&reg, "fail", leaky_args.clone(), None, None, TIMEOUT)
            .unwrap_err();

        assert_eq!(
            unknown,
            DispatchError::UnknownTool {
                tool: "sink-tool".to_string()
            }
        );
        assert_eq!(
            failed,
            DispatchError::HandlerFailed {
                tool: "fail".to_string()
            }
        );
        for err in [&unknown, &failed] {
            let rendered = format!("{err:?} {err}");
            assert!(
                !rendered.contains(SECRET),
                "dispatch error leaked arguments: {rendered}"
            );
        }
    }
}
