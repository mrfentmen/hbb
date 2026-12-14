//! Rust parity test for `agent/transports/__init__.py` +
//! `agent/transports/base.py` @ a6d60ed.
//!
//! Source-as-oracle: the registry's contract (register/get/discover,
//! `map_finish_reason`'s unknown->stop fallback, the validate/cache-stats
//! defaults) derives from the module source; the transport modules
//! themselves (anthropic/codex/chat_completions/bedrock) are separate rows.

use hermes_agent::transports::{
    discover_transports, get_transport, map_finish_reason_free, register_transport,
    registered_api_modes, ProviderTransport,
};
use serde_json::{json, Value};
use std::sync::Arc;

struct FakeTransport {
    mode: &'static str,
    stop_map: Option<Vec<(&'static str, &'static str)>>,
}

impl ProviderTransport for FakeTransport {
    fn api_mode(&self) -> &'static str {
        self.mode
    }
    fn convert_messages(&self, messages: &[Value]) -> Value {
        json!({ "native": messages.len() })
    }
    fn convert_tools(&self, tools: &[Value]) -> Value {
        json!({ "native_tools": tools.len() })
    }
    fn build_kwargs(&self, model: &str, messages: &[Value], tools: Option<&[Value]>) -> Value {
        json!({ "model": model, "messages": messages.len(), "tools": tools.map(|t| t.len()) })
    }
    fn normalize_response(&self, response: &Value) -> Value {
        json!({ "normalized_from": response })
    }
    fn stop_reason_map(&self) -> Option<&[(&str, &str)]> {
        self.stop_map.as_deref()
    }
}

fn constructor() -> Arc<dyn ProviderTransport> {
    Arc::new(FakeTransport { mode: "test_mode", stop_map: None })
}

fn mapped_constructor() -> Arc<dyn ProviderTransport> {
    Arc::new(FakeTransport {
        mode: "mapped_mode",
        stop_map: Some(vec![("max_tokens", "length")]),
    })
}

// TIER: unit — register + get round-trip; an unknown api_mode returns None so
// callers can fall back to the legacy path; a miss triggers re-discovery
// without failing.
// PARITY: agent/transports/__init__.py lines 26-32
#[test]
fn register_and_get_transport() {
    register_transport("test_mode", constructor);
    let transport = get_transport("test_mode").expect("registered");
    assert_eq!(transport.api_mode(), "test_mode");
    assert!(get_transport("never_registered_mode").is_none());
}

// TIER: unit — map_finish_reason: no map = passthrough; a mapped provider's
// known reason maps; an unknown reason falls back to "stop".
// PARITY: agent/transports/base.py lines 46-53
#[test]
fn map_finish_reason_passes_through_or_maps_to_stop() {
    let plain = constructor();
    assert_eq!(plain.map_finish_reason("max_tokens"), "max_tokens");
    let mapped = mapped_constructor();
    assert_eq!(mapped.map_finish_reason("max_tokens"), "length");
    assert_eq!(mapped.map_finish_reason("server_disconnect"), "stop");
    assert_eq!(map_finish_reason_free(None, "end_turn"), "end_turn");
    assert_eq!(map_finish_reason_free(Some(&[]), "whatever"), "stop");
}

// TIER: unit — the optional hooks default to accept-all and no stats; the
// data path methods carry the conversion contract.
// PARITY: agent/transports/base.py lines 40-46
#[test]
fn default_hooks_accept_and_the_data_path_converts() {
    let transport = constructor();
    let messages = vec![json!({"role": "user", "content": "hi"})];
    assert!(transport.validate_response(&json!({})));
    assert_eq!(transport.extract_cache_stats(&json!({})), None);
    assert_eq!(transport.convert_messages(&messages), json!({"native": 1}));
    assert_eq!(
        transport.build_kwargs("m", &messages, Some(&[json!({})])),
        json!({"model": "m", "messages": 1, "tools": 1})
    );
}

// TIER: unit — registered_api_modes discovers first (a cold registry never
// reports empty) and lists the registered modes sorted; the in-tree names
// without registrations are only debug-noted, not errors.
// PARITY: agent/transports/__init__.py lines 43-56
#[test]
fn registered_api_modes_discovers_first() {
    register_transport("test_mode", constructor);
    let modes = registered_api_modes();
    assert!(modes.contains(&"test_mode".to_owned()), "{modes:?}");
    discover_transports();
    let modes = registered_api_modes();
    assert!(modes.contains(&"test_mode".to_owned()), "{modes:?}");
    // Sorted output: every mode precedes its successor lexicographically.
    for pair in modes.windows(2) {
        assert!(pair[0] <= pair[1], "{pair:?}");
    }
}
