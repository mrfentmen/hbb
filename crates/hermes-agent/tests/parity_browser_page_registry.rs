//! Rust parity tests for `agent/browser_page_registry.py` @ a6d60ed.
//!
//! Upstream `tests/tools/test_browser_vault_page_backend.py` registers one fake
//! page backend and asserts the vault never touches CDP while it holds the page;
//! this module tests the registry seam that decision rests on.

use std::sync::Arc;

use hermes_agent::browser_page_registry::{
    backend_for_task, list_providers, register_provider, reset_for_tests, BrowserPageBackend,
};

#[derive(Clone, Copy)]
enum Probe {
    Page(bool),
    Fail(&'static str),
}

struct FakeBackend {
    name: &'static str,
    probe: Probe,
}

impl BrowserPageBackend for FakeBackend {
    fn name(&self) -> &str {
        self.name
    }

    fn has_page(&self, _task_id: &str) -> Result<bool, String> {
        match self.probe {
            Probe::Page(has_page) => Ok(has_page),
            Probe::Fail(message) => Err(message.to_owned()),
        }
    }
}

fn backend(name: &'static str, probe: Probe) -> Arc<dyn BrowserPageBackend> {
    Arc::new(FakeBackend { name, probe })
}

// TIER: unit — registration, probing, error skipping and CDP fallback.
// PARITY: agent/browser_page_registry.py @ a6d60ed (backend_for_task)
#[test]
fn backend_for_task_probes_in_order_skips_failures_and_falls_back() {
    reset_for_tests();

    // No registered backend: the vault caller uses its CDP supervisor.
    assert!(backend_for_task("task-42").is_none());

    register_provider(backend("", Probe::Page(true)));
    assert!(list_providers().is_empty());

    register_provider(backend("zeta", Probe::Page(false)));
    assert!(backend_for_task("task-42").is_none());

    register_provider(backend("boom", Probe::Fail("detached page")));
    assert!(backend_for_task("task-42").is_none());

    // Same-name re-registration replaces in place, like a hot reload.
    register_provider(backend("zeta", Probe::Page(true)));
    register_provider(backend("alpha", Probe::Page(true)));
    let chosen = backend_for_task("task-42").expect("a backend holds the page");
    assert_eq!(chosen.name(), "zeta");

    let providers = list_providers();
    assert_eq!(providers.len(), 3);
    assert_eq!(providers[0].name(), "zeta");
    assert_eq!(providers[1].name(), "boom");
    assert_eq!(providers[2].name(), "alpha");

    // A failing probe is skipped, not fatal: a later backend still wins.
    reset_for_tests();
    register_provider(backend("boom", Probe::Fail("detached page")));
    register_provider(backend("alpha", Probe::Page(true)));
    let chosen = backend_for_task("task-42").expect("later backend still wins");
    assert_eq!(chosen.name(), "alpha");

    reset_for_tests();
    assert!(list_providers().is_empty());
    assert!(backend_for_task("task-42").is_none());
}

// TIER: unit — the evaluate ABC row: a backend that carries the contract
// returns the expression's own value; the default fails closed so a backend
// that does not implement evaluate can never pretend to.
// PARITY: agent/browser_page_backend.py @ a6d60ed lines 24-42
struct EvaluatingBackend;

impl BrowserPageBackend for EvaluatingBackend {
    fn name(&self) -> &str {
        "camofox"
    }

    fn has_page(&self, _task_id: &str) -> Result<bool, String> {
        Ok(true)
    }

    fn evaluate(
        &self,
        task_id: &str,
        expression: &str,
        _secret: bool,
    ) -> Result<serde_json::Value, String> {
        // The secret contract is the transport's (loopback/HTTPS only, never
        // argv, never a redirect, never logged); core wraps the script and
        // discards exception text on this path.
        Ok(serde_json::json!({ "task": task_id, "verdict": expression }))
    }
}

#[test]
fn evaluate_returns_the_expression_value_and_defaults_fail_closed() {
    reset_for_tests();
    register_provider(Arc::new(EvaluatingBackend));
    let registered = backend_for_task("task-7").expect("registered");
    assert_eq!(
        registered
            .evaluate("task-7", "document.title", false)
            .expect("the backend evaluates"),
        serde_json::json!({ "task": "task-7", "verdict": "document.title" })
    );

    reset_for_tests();
    register_provider(backend("bare", Probe::Page(true)));
    let bare = backend_for_task("task-7").expect("registered");
    let error = bare
        .evaluate("task-7", "1+1", true)
        .expect_err("the default fails closed");
    assert!(error.contains("does not implement evaluate"), "{error}");
    assert!(!error.contains("1+1"), "no expression echo: {error}");
}
