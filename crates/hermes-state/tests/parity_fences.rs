//! Parity oracles for `persistence.core.fences`
//! (`persistence/core/fences.py` @ a6d60ed, whole module).

use hermes_state::fences::{AuthorityEpoch, ExecutionGeneration, SessionRevision};

#[test]
fn counters_round_trip_verbatim() {
    for value in [0, 1, 7, -1, i64::MAX, i64::MIN] {
        assert_eq!(AuthorityEpoch::new(value).get(), value);
        assert_eq!(SessionRevision::new(value).get(), value);
        assert_eq!(ExecutionGeneration::new(value).get(), value);
    }
}

#[test]
fn equality_is_value_equality() {
    assert_eq!(AuthorityEpoch::new(42), AuthorityEpoch::new(42));
    assert_ne!(AuthorityEpoch::new(42), AuthorityEpoch::new(43));
    assert_eq!(SessionRevision::new(0), SessionRevision::new(0));
    assert_ne!(SessionRevision::new(0), SessionRevision::new(1));
    assert_eq!(ExecutionGeneration::new(9), ExecutionGeneration::new(9));
    assert_ne!(ExecutionGeneration::new(9), ExecutionGeneration::new(8));
}

#[test]
fn counters_are_copy() {
    let epoch = AuthorityEpoch::new(5);
    let carried = epoch;
    assert_eq!(epoch, carried);
}
