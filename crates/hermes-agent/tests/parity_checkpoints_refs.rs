//! Rust parity tests for `agent.checkpoints.refs` @ a6d60ed.
//!
//! PARITY: `agent/checkpoints/refs.py` @ a6d60ed (whole module).
//!
//! No dedicated upstream test module for this resolver exists in the
//! pinned tree; these cases are derived from its documented contract
//! (list number vs hash reading, short-digit error) and make no oracle
//! claim beyond the module's documented behavior.

use hermes_agent::checkpoints::resolve_checkpoint_ref;
use serde_json::{json, Map, Value};

fn checkpoints() -> Vec<Map<String, Value>> {
    vec![
        json!({"hash": "c3c3c3c"}).as_object().unwrap().clone(),
        json!({"hash": "b2b2b2b"}).as_object().unwrap().clone(),
        json!({"hash": "a1a1a1a"}).as_object().unwrap().clone(),
    ]
}

// TIER: unit — in-range list numbers resolve newest-first (1-based).
#[test]
fn unit_in_range_list_numbers_resolve_newest_first() {
    let list = checkpoints();
    assert_eq!(
        resolve_checkpoint_ref(&list, "1").unwrap(),
        Value::String("c3c3c3c".into())
    );
    assert_eq!(
        resolve_checkpoint_ref(&list, "3").unwrap(),
        Value::String("a1a1a1a".into())
    );
}

// TIER: unit — surrounding whitespace is stripped before reading.
#[test]
fn unit_surrounding_whitespace_is_stripped() {
    let list = checkpoints();
    assert_eq!(
        resolve_checkpoint_ref(&list, "  2 ").unwrap(),
        Value::String("b2b2b2b".into())
    );
}

// TIER: unit — any other 4+ char string passes through as a hash.
#[test]
fn unit_hash_strings_pass_through() {
    let list = checkpoints();
    assert_eq!(
        resolve_checkpoint_ref(&list, "deadbeef").unwrap(),
        Value::String("deadbeef".into())
    );
    // Leading-zero digit strings are never list numbers.
    assert_eq!(
        resolve_checkpoint_ref(&list, "0123").unwrap(),
        Value::String("0123".into())
    );
    // A 4+ digit string out of range is a hash, not an error.
    assert_eq!(
        resolve_checkpoint_ref(&list, "9999").unwrap(),
        Value::String("9999".into())
    );
}

// TIER: unit — short out-of-range digits raise the upstream error verbatim.
#[test]
fn unit_short_out_of_range_digits_error_verbatim() {
    let list = checkpoints();
    for reference in ["0", "4", "99", "001"] {
        let error = resolve_checkpoint_ref(&list, reference).unwrap_err();
        assert_eq!(error.message, "Invalid checkpoint number. Use 1-3.");
    }
    let empty: Vec<Map<String, Value>> = Vec::new();
    let error = resolve_checkpoint_ref(&empty, "1").unwrap_err();
    assert_eq!(error.message, "Invalid checkpoint number. Use 1-0.");
}

// TIER: unit — non-digit and empty refs pass through after stripping.
#[test]
fn unit_non_digit_and_empty_refs_pass_through() {
    let list = checkpoints();
    assert_eq!(
        resolve_checkpoint_ref(&list, "").unwrap(),
        Value::String(String::new())
    );
    assert_eq!(
        resolve_checkpoint_ref(&list, "abc").unwrap(),
        Value::String("abc".into())
    );
    assert_eq!(
        resolve_checkpoint_ref(&list, "12a").unwrap(),
        Value::String("12a".into())
    );
}

// TIER: unit — `dict.get("hash", ref)`: absent key falls back to the ref,
// a present key passes its value through as-is (even null).
#[test]
fn unit_missing_hash_key_falls_back_to_ref() {
    let list = vec![json!({"other": 1}).as_object().unwrap().clone()];
    assert_eq!(
        resolve_checkpoint_ref(&list, "1").unwrap(),
        Value::String("1".into())
    );
    let null_hash = vec![json!({"hash": null}).as_object().unwrap().clone()];
    assert_eq!(
        resolve_checkpoint_ref(&null_hash, "1").unwrap(),
        Value::Null
    );
}
