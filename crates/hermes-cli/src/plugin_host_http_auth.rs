//! Carry route-local admission over the private plugin-host channel,
//! without credentials.
//!
//! PARITY: `hermes_cli/plugin_host_http_auth.py` @ a6d60ed (whole
//! module). The token guard (`web_server._require_token`, 401 on
//! refusal) is the web-server lane's door; it enters as the injected
//! guard closure. The ASGI scope/state plumbing is plain map surgery
//! over `serde_json::Value` scopes.

use serde_json::{Map, Value};

/// The guard's refusal: an HTTP status (401 for a missing/bad token).
///
/// PARITY: the `HTTPException` `_require_token` raises.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HttpRefusal {
    pub status: u16,
}

/// Preserve the normal guard's decision without changing unguarded
/// plugin routes: admitted when the guard passes, refused exactly on a
/// 401, any other refusal propagates to the caller as upstream re-raises.
///
/// PARITY: `admitted_for_sensitive_route`.
pub fn admitted_for_sensitive_route(
    guard: &dyn Fn() -> Result<(), HttpRefusal>,
) -> Result<bool, HttpRefusal> {
    match guard() {
        Ok(()) => Ok(true),
        Err(refusal) if refusal.status == 401 => Ok(false),
        Err(refusal) => Err(refusal),
    }
}

/// Clone the scope with `state.hosted_http_authenticated` set to
/// `authenticated is True` — admission belongs to this IPC request,
/// never to the cached plugin app.
///
/// PARITY: `with_hosted_admission`'s `scoped` wrapper (the ASGI call
/// itself is the caller's transport).
pub fn scoped_scope(scope: &Value, authenticated: bool) -> Value {
    let mut scoped = scope.clone();
    let mut scope_map = match scoped.as_object() {
        Some(map) => map.clone(),
        None => Map::new(),
    };
    let mut state = scope_map
        .get("state")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    state.insert(
        "hosted_http_authenticated".into(),
        Value::Bool(authenticated),
    );
    scope_map.insert("state".into(), Value::Object(state));
    scoped = Value::Object(scope_map);
    scoped
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn guard_pass_admits_and_401_refuses() {
        assert_eq!(admitted_for_sensitive_route(&|| Ok(())), Ok(true));
        assert_eq!(
            admitted_for_sensitive_route(&|| Err(HttpRefusal { status: 401 })),
            Ok(false)
        );
    }

    #[test]
    fn non_401_refusal_propagates_unchanged() {
        // PARITY: `if exc.status_code != 401: raise`.
        assert_eq!(
            admitted_for_sensitive_route(&|| Err(HttpRefusal { status: 503 })),
            Err(HttpRefusal { status: 503 })
        );
    }

    #[test]
    fn scope_state_carries_admission_without_touching_other_state() {
        let scope = json!({"type": "http", "state": {"request_id": "r1"}});
        let scoped = scoped_scope(&scope, true);
        assert_eq!(scoped["state"]["hosted_http_authenticated"], json!(true));
        assert_eq!(scoped["state"]["request_id"], json!("r1"));
        assert_eq!(scoped["type"], json!("http"));
        // Original scope untouched — admission is per-request.
        assert!(scope["state"].get("hosted_http_authenticated").is_none());
        let denied = scoped_scope(&scope, false);
        assert_eq!(denied["state"]["hosted_http_authenticated"], json!(false));
    }

    #[test]
    fn scopeless_or_stateless_input_gets_fresh_state() {
        assert_eq!(
            scoped_scope(&json!({}), true)["state"]["hosted_http_authenticated"],
            json!(true)
        );
        assert_eq!(
            scoped_scope(&Value::Null, true)["state"]["hosted_http_authenticated"],
            json!(true)
        );
    }
}
