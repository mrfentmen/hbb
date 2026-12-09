//! Rust parity test for `agent/browser_provider.py` @ a6d60ed.
//!
//! Source-as-oracle: upstream has no dedicated test file for the ABC itself
//! (its subclasses are plugin-side), so the tests pin the trait contract the
//! dispatcher relies on: the metadata shape, close_session's never-raise
//! bool, and emergency_cleanup's tolerate-anything teardown.

use hermes_agent::browser_provider::BrowserCloudProvider;
use serde_json::{json, Value};

struct FakeCloud {
    fail_close: bool,
}

impl BrowserCloudProvider for FakeCloud {
    fn name(&self) -> &str {
        "browserbase"
    }

    fn is_available(&self) -> bool {
        true
    }

    fn create_session(&self, task_id: &str) -> Result<Value, String> {
        if self.fail_close {
            return Err("BROWSERBASE_API_KEY is not set".to_owned());
        }
        // The session metadata contract from the module docs, verbatim keys.
        Ok(json!({
            "session_name": format!("session-{task_id}"),
            "bb_session_id": "bb-123",
            "cdp_url": "wss://cdn.example/session",
            "expires_at": "2026-12-09T00:00:00Z",
            "features": {},
        }))
    }

    fn close_session(&self, _session_id: &str) -> bool {
        !self.fail_close
    }

    fn emergency_cleanup(&self, _session_id: &str) {
        // Best-effort: tolerates missing credentials and network errors;
        // must not raise.
    }
}

// TIER: unit — create_session returns the documented metadata shape; the
// legacy bb_session_id key name is kept verbatim regardless of provider.
// PARITY: agent/browser_provider.py lines 9-19, 38-43
#[test]
fn create_session_returns_the_documented_metadata_shape() {
    let meta = FakeCloud { fail_close: false }
        .create_session("task-9")
        .expect("session");
    assert_eq!(meta["session_name"], "session-task-9");
    assert_eq!(meta["bb_session_id"], "bb-123");
    assert_eq!(meta["cdp_url"], "wss://cdn.example/session");
    assert!(meta["expires_at"].is_string());
    assert!(meta["features"].is_object());
}

// TIER: unit — create_session failures surface to the user (missing
// credentials vs network); close_session reports a bool and never raises;
// emergency_cleanup is best-effort silent.
// PARITY: agent/browser_provider.py lines 44-57
#[test]
fn lifecycle_contract() {
    let failing = FakeCloud { fail_close: true };
    let error = failing.create_session("task-9").expect_err("no credentials");
    assert_eq!(error, "BROWSERBASE_API_KEY is not set");
    assert!(!failing.close_session("bb-123"));
    failing.emergency_cleanup("bb-123");

    let healthy = FakeCloud { fail_close: false };
    assert!(healthy.close_session("bb-123"));
    healthy.emergency_cleanup("bb-123");
}

// TIER: unit — is_available is the cheap check (registration-time + every
// tools paint); the name is the browser.cloud_provider selector value.
// PARITY: agent/browser_provider.py lines 30-36
#[test]
fn availability_is_cheap_and_name_selects() {
    let provider = FakeCloud { fail_close: false };
    assert!(provider.is_available());
    assert_eq!(provider.name(), "browserbase");
}
