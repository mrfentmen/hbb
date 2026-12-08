// Tier: unit — mirrors `agent/checkpoints/refs.py` @ a6d60ed.
// Upstream has no dedicated test module; these cases come from its docstring
// and the caller contracts in `hermes_cli/cli_session_mixin.py` and
// `tests/gateway/test_session_tui_ops.py`.

use hermes_agent::checkpoint_refs::{resolve_checkpoint_ref, InvalidCheckpointNumber, MIN_HASH_LEN};
use serde_json::{json, Value};

fn checkpoints() -> Vec<Value> {
    vec![
        json!({"hash": "aaa111", "short_hash": "aaa111", "reason": "newest"}),
        json!({"hash": "bbb222", "reason": "older"}),
        json!({"reason": "row without a hash"}),
    ]
}

#[test]
fn list_numbers_resolve_newest_first_and_fall_back_to_the_ref() {
    // Upstream: `checkpoints[int(ref) - 1].get("hash", ref)`.
    assert_eq!(resolve_checkpoint_ref(&checkpoints(), "1").unwrap(), "aaa111");
    assert_eq!(resolve_checkpoint_ref(&checkpoints(), "2").unwrap(), "bbb222");
    assert_eq!(resolve_checkpoint_ref(&checkpoints(), "3").unwrap(), "3");
}

#[test]
fn short_out_of_range_digits_raise_the_invalid_number_error() {
    for raw in ["0", "01", "4", "9", " 9 "] {
        let err = resolve_checkpoint_ref(&checkpoints(), raw).unwrap_err();
        assert_eq!(err, InvalidCheckpointNumber { count: 3 });
        assert_eq!(err.to_string(), "Invalid checkpoint number. Use 1-3.");
    }
}

#[test]
fn long_digits_out_of_range_pass_through_as_hashes() {
    // The minimum hash length makes an out-of-range 4+ digit ref a hash.
    assert_eq!(MIN_HASH_LEN, 4);
    assert_eq!(resolve_checkpoint_ref(&checkpoints(), "9999").unwrap(), "9999");
    // A leading zero is never a list number, but 4+ chars are still a hash.
    assert_eq!(resolve_checkpoint_ref(&checkpoints(), "0001").unwrap(), "0001");
    // Python's arbitrary-precision int also falls through when far out of range.
    let huge = "9".repeat(64);
    assert_eq!(resolve_checkpoint_ref(&checkpoints(), &huge).unwrap(), huge);
}

#[test]
fn in_range_four_digit_number_beats_the_hash_interpretation() {
    let rows: Vec<Value> = (0..5).map(|i| json!({"hash": format!("h{i}")})).collect();
    assert_eq!(resolve_checkpoint_ref(&rows, "4").unwrap(), "h3");
    assert_eq!(resolve_checkpoint_ref(&rows, "5").unwrap(), "h4");
    assert_eq!(resolve_checkpoint_ref(&rows, "6").unwrap(), "6");
}

#[test]
fn non_digits_and_whitespace_pass_through_trimmed() {
    assert_eq!(resolve_checkpoint_ref(&checkpoints(), "deadbeef").unwrap(), "deadbeef");
    assert_eq!(resolve_checkpoint_ref(&checkpoints(), "  ab12  ").unwrap(), "ab12");
    assert_eq!(resolve_checkpoint_ref(&checkpoints(), "").unwrap(), "");
}

#[test]
fn copied_hash_survives_a_new_checkpoint_but_a_list_number_does_not() {
    let before = checkpoints();
    let copied = resolve_checkpoint_ref(&before, "2").unwrap();

    let mut after = vec![json!({"hash": "ccc333"})];
    after.extend(before);

    assert_eq!(resolve_checkpoint_ref(&after, &copied).unwrap(), "bbb222");
    assert_eq!(resolve_checkpoint_ref(&after, "1").unwrap(), "ccc333");
    assert_eq!(resolve_checkpoint_ref(&after, "2").unwrap(), "aaa111");
}

#[test]
fn empty_list_still_reports_count_zero() {
    let rows: Vec<Value> = Vec::new();
    let err = resolve_checkpoint_ref(&rows, "1").unwrap_err();
    assert_eq!(err.to_string(), "Invalid checkpoint number. Use 1-0.");
    assert_eq!(resolve_checkpoint_ref(&rows, "0000").unwrap(), "0000");
}
