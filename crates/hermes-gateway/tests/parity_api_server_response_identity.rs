//! Parity tests for `gateway/platforms/api_server_response_identity.py`
//! @ a6d60ed (whole module). Upstream has no dedicated unit-test file;
//! these cases derive from the module and from the Responses API output
//! prefix contract in `tests/gateway/test_api_server.py`.
//!
//! Checks deferred to CI (agent execution disabled).

use hermes_gateway::api_server_response_identity::{
    durable_response_id, identify_output, next_item_id, ItemCounters,
};
use serde_json::json;

/// FIPS 180-4 vector for `sha256("abc")`, used to pin the 28-hex prefix.
const ABC_SHA256: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

#[test]
fn durable_response_id_is_sha256_prefix_of_request_key() {
    assert_eq!(durable_response_id("abc"), format!("resp_{}", &ABC_SHA256[..28]));
    assert_eq!(durable_response_id("abc"), durable_response_id("abc"));
    assert_ne!(durable_response_id("abc"), durable_response_id("abd"));
    assert_eq!(durable_response_id("abc").len(), 33);
}

#[test]
fn next_item_id_is_deterministic_and_kind_prefixed() {
    let mut counters = ItemCounters::new();
    let call = next_item_id("resp_abc", &mut counters, "function_call", Some("call_1"), false)
        .unwrap();
    let mut replay = ItemCounters::new();
    assert_eq!(
        call,
        next_item_id("resp_abc", &mut replay, "function_call", Some("call_1"), false).unwrap()
    );
    assert!(call.starts_with("fc_"));
    assert_eq!(call.len(), 27);
    assert!(next_item_id("resp_abc", &mut counters, "function_call_output", Some("call_1"), false)
        .unwrap()
        .starts_with("fco_"));
    assert!(next_item_id("resp_abc", &mut counters, "reasoning", None, false)
        .unwrap()
        .starts_with("rs_"));
    assert!(next_item_id("resp_abc", &mut counters, "message", None, false)
        .unwrap()
        .starts_with("msg_"));
}

#[test]
fn occurrence_is_keyed_by_kind_call_id_and_commentary() {
    let mut counters = ItemCounters::new();
    let first = next_item_id("r", &mut counters, "message", None, false).unwrap();
    let second = next_item_id("r", &mut counters, "message", None, false).unwrap();
    assert_ne!(first, second);

    let call_1 = next_item_id("r", &mut counters, "function_call", Some("call_1"), false).unwrap();
    let call_2 = next_item_id("r", &mut counters, "function_call", Some("call_2"), false).unwrap();
    assert_ne!(call_1, call_2);
    assert_ne!(
        call_1,
        next_item_id("r", &mut counters, "function_call", Some("call_1"), false).unwrap()
    );

    // Python JSON null and the literal string "null" hash differently.
    let missing = next_item_id("r", &mut counters, "function_call", None, false).unwrap();
    let string_null =
        next_item_id("r", &mut counters, "function_call", Some("null"), false).unwrap();
    assert_ne!(missing, string_null);

    // Final message is distinct from live commentary, and response id is in the digest.
    let final_id = next_item_id("r", &mut counters, "message", None, false).unwrap();
    let commentary = next_item_id("r", &mut counters, "message", None, true).unwrap();
    assert_ne!(final_id, commentary);
    assert_ne!(
        final_id,
        next_item_id("r2", &mut counters, "message", None, false).unwrap()
    );
}

#[test]
fn identify_output_replaces_ids_and_preserves_items() {
    let items = vec![
        json!({"type": "function_call", "name": "calculator", "call_id": "call_1"}),
        json!({"type": "function_call_output", "call_id": "call_1", "output": "42"}),
        json!({"type": "message", "content": [{"type": "output_text", "text": "done"}]}),
    ];
    let out = identify_output(&items, "resp_abc").unwrap();
    assert_eq!(out.len(), 3);
    for (item, prefix) in out.iter().zip(["fc_", "fco_", "msg_"]) {
        let id = item["id"].as_str().unwrap();
        assert!(id.starts_with(prefix), "{id} does not start with {prefix}");
    }
    assert_eq!(out[0]["name"], "calculator");
    assert_eq!(out[1]["output"], "42");
    assert_eq!(out[2]["content"][0]["text"], "done");
    assert_eq!(out, identify_output(&items, "resp_abc").unwrap());
}

#[test]
fn identify_output_keeps_commentary_and_final_apart() {
    let items = vec![
        json!({"type": "message", "phase": "commentary"}),
        json!({"type": "message"}),
    ];
    let out = identify_output(&items, "resp_abc").unwrap();
    assert_ne!(out[0]["id"], out[1]["id"]);
}

#[test]
fn unknown_kind_is_rejected_without_consuming_an_occurrence() {
    let mut counters = ItemCounters::new();
    assert_eq!(next_item_id("r", &mut counters, "unknown", None, false), None);
    assert!(counters.is_empty());
    assert_eq!(identify_output(&[json!({"type": "unknown"})], "r"), None);
    assert_eq!(identify_output(&[json!({"id": "msg_x"})], "r"), None);
}
