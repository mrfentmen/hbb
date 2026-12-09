//! Bulk prune while the gateway is up: the owner applies it, this
//! process never writes.
//!
//! PARITY: `hermes_cli/sessions_owner.py` @ a6d60ed (whole module).
//!
//! The one always-on gateway owns `state.db`; a CLI rewriting it
//! underneath is the second writer the held-store refusal exists to
//! stop. So when a ready owner serves this home, `hermes sessions
//! prune` reads its preview from a read-only view and sends the
//! selected filters to the owner (`session.prune`), which deletes
//! through the same `retire_prunable` path housekeeping uses. With no
//! gateway, prune stays the local command it always was (holder scan,
//! `--force`). Discovery only: never starts a gateway.
//!
//! The discovery and the gateway client belong to the gateway lanes;
//! they enter as the injected [`GatewayDiscovery`] / [`PruneRpc`]
//! seams. The budget, the ready check and the failure line are this
//! module's.

use std::path::Path;

use serde_json::{Map, Value};

/// A cron-heavy store prunes tens of thousands of rows in one
/// transaction; the owner shields the write, so a short client budget
/// would only misreport a prune that still commits.
///
/// PARITY: `PRUNE_RPC_TIMEOUT` (seconds).
pub const PRUNE_RPC_TIMEOUT: u64 = 600;

/// Gateway endpoint discovery (`hermes_cli.gateway_runtime`).
pub trait GatewayDiscovery {
    /// The endpoint serving `home` when the gateway there is ready,
    /// else `None` (`found.endpoint if found.state == "ready"`).
    fn ready_endpoint(&self, home: &Path) -> Option<String>;
}

/// The `session.prune` RPC (`hermes_cli.gateway_client.connect_gateway`).
pub trait PruneRpc {
    /// Run one `session.prune` on `endpoint`; `Err(message)` is the
    /// client's refusal/loss, as `GatewayClientError` upstream.
    fn session_prune(&self, endpoint: &str, params: &Map<String, Value>) -> Result<Value, String>;
}

/// The ready gateway endpoint serving this home, else `None`.
/// Discovery only: never starts one.
///
/// PARITY: `live_owner` — discovery runs on the resolved Hermes home,
/// and only a `ready` gateway answers.
pub fn live_owner(discovery: &dyn GatewayDiscovery, home: &Path) -> Option<String> {
    discovery.ready_endpoint(home)
}

/// Run one `session.prune` on `endpoint`.
///
/// PARITY: `owner_prune` — one `session.prune` RPC with the
/// [`PRUNE_RPC_TIMEOUT`] budget; the client's refusal or loss raises.
pub fn owner_prune(
    rpc: &dyn PruneRpc,
    endpoint: &str,
    params: &Map<String, Value>,
) -> Result<Value, String> {
    rpc.session_prune(endpoint, params)
}

/// Print the owner-failure line and return the process exit code.
///
/// PARITY: `report_owner_failure` — prints the exact line naming the
/// failure and the `--dry-run` recovery, returns 1.
pub fn report_owner_failure(exc: &str) -> i32 {
    println!(
        "Error: the gateway did not complete the prune ({exc}). Run `hermes sessions prune --dry-run` \
         with the same filters to see what is left."
    );
    1
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::cell::RefCell;

    struct FakeDiscovery {
        ready: Option<String>,
        asked: RefCell<Vec<String>>,
    }

    impl GatewayDiscovery for FakeDiscovery {
        fn ready_endpoint(&self, home: &Path) -> Option<String> {
            self.asked.borrow_mut().push(home.display().to_string());
            self.ready.clone()
        }
    }

    struct FakeRpc {
        result: Result<Value, String>,
        calls: RefCell<Vec<(String, Map<String, Value>)>>,
    }

    impl PruneRpc for FakeRpc {
        fn session_prune(&self, endpoint: &str, params: &Map<String, Value>) -> Result<Value, String> {
            self.calls.borrow_mut().push((endpoint.to_string(), params.clone()));
            self.result.clone()
        }
    }

    #[test]
    fn prune_rpc_budget_is_ten_minutes() {
        assert_eq!(PRUNE_RPC_TIMEOUT, 600);
    }

    #[test]
    fn live_owner_answers_only_a_ready_gateway() {
        let ready = FakeDiscovery {
            ready: Some("unix:/run/hermes.sock".to_string()),
            asked: RefCell::new(Vec::new()),
        };
        assert_eq!(
            live_owner(&ready, Path::new("/home/u/.hermes")),
            Some("unix:/run/hermes.sock".to_string())
        );
        assert_eq!(ready.asked.borrow().as_slice(), ["/home/u/.hermes"]);

        let none = FakeDiscovery {
            ready: None,
            asked: RefCell::new(Vec::new()),
        };
        assert_eq!(live_owner(&none, Path::new("/home/u/.hermes")), None);
    }

    #[test]
    fn owner_prune_sends_one_session_prune_with_the_filters() {
        let rpc = FakeRpc {
            result: Ok(json!({"pruned": 3})),
            calls: RefCell::new(Vec::new()),
        };
        let params = json!({"older_than_days": 30}).as_object().unwrap().clone();
        let out = owner_prune(&rpc, "unix:/sock", &params).unwrap();
        assert_eq!(out, json!({"pruned": 3}));
        let calls = rpc.calls.borrow();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].0, "unix:/sock");
        assert_eq!(calls[0].1, params);
    }

    #[test]
    fn owner_prune_refusal_surfaces() {
        let rpc = FakeRpc {
            result: Err("held by owner".to_string()),
            calls: RefCell::new(Vec::new()),
        };
        assert_eq!(
            owner_prune(&rpc, "unix:/sock", &Map::new()),
            Err("held by owner".to_string())
        );
    }

    #[test]
    fn report_owner_failure_returns_one() {
        assert_eq!(report_owner_failure("connection lost"), 1);
    }
}
