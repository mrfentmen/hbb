//! Parity oracles for `tools/connectors/account.py` @ a6d60ed.
//! Observable contract is in the module plus
//! `tests/tools/test_connector_accounts.py`: the 31s prepare bound, the
//! `account:` session key, connector-kind targets carrying alias/repair_id,
//! alias-scoped reuse, and the shared-operation mismatch error.

use std::time::Duration;

use hermes_tools::connectors_account::{
    account_session_key, account_targets, match_open_operation, prepare_wait_timeout,
    target_matches_account, AccountStart, MISMATCH_MESSAGE, PREPARE_WAIT_SECONDS,
};

#[test]
fn prepare_wait_is_thirty_one_seconds() {
    assert_eq!(PREPARE_WAIT_SECONDS, 31.0);
    assert_eq!(prepare_wait_timeout(), Duration::from_secs(31));
}

#[test]
fn session_key_carries_account_prefix() {
    let key = account_session_key("abc123");
    assert_eq!(key, "account:abc123");
    assert!(key.starts_with("account:"));
}

#[test]
fn targets_carry_connector_kind_action_and_scope() {
    let targets = account_targets(
        &["gmail".to_string(), "drive".to_string()],
        "connect",
        Some("work"),
        None,
    );
    assert_eq!(targets.len(), 2);
    for target in &targets {
        assert_eq!(target.kind, "connector");
        assert_eq!(target.action, "connect");
        assert_eq!(target.alias.as_deref(), Some("work"));
        assert_eq!(target.repair_id, None);
    }
    assert_eq!(targets[0].name, "gmail");
    assert_eq!(targets[1].name, "drive");
}

#[test]
fn repair_targets_name_the_repaired_account() {
    let targets = account_targets(&["gmail".to_string()], "reconnect", None, Some("ca_a"));
    assert_eq!(targets.len(), 1);
    assert_eq!(targets[0].repair_id.as_deref(), Some("ca_a"));
    assert_eq!(targets[0].alias, None);
}

#[test]
fn scope_match_requires_same_alias_and_repair_id() {
    // test_connector_accounts.py: an open repair of one account is not
    // reused for another; an open op for one account is not reused for
    // another alias.
    assert!(target_matches_account("connector", None, None, None, None));
    assert!(target_matches_account(
        "connector",
        Some("work"),
        None,
        Some("work"),
        None
    ));
    assert!(!target_matches_account(
        "connector",
        None,
        None,
        Some("work"),
        None
    ));
    assert!(!target_matches_account(
        "connector",
        Some("home"),
        None,
        Some("work"),
        None
    ));
    assert!(!target_matches_account(
        "connector",
        None,
        Some("ca_a"),
        None,
        Some("ca_b")
    ));
    assert!(!target_matches_account(
        "connector",
        Some("work"),
        Some("ca_a"),
        Some("work"),
        None
    ));
    assert!(!target_matches_account(
        "mcp", None, None, None, None
    ));
}

#[test]
fn match_open_operation_returns_first_hit() {
    assert_eq!(match_open_operation::<u64>(&[None, None]), Ok(None));
    assert_eq!(match_open_operation(&[None, Some(7u64)]), Ok(Some(7)));
    assert_eq!(
        match_open_operation(&[Some(7u64), Some(7), None]),
        Ok(Some(7))
    );
}

#[test]
fn match_open_operation_rejects_two_different_ops_verbatim() {
    // account.py: raise ValueError("requested connectors do not share one
    // open operation").
    let err = match_open_operation(&[Some(1u64), Some(2)]).expect_err("must reject");
    assert_eq!(err.to_string(), MISMATCH_MESSAGE);
    assert_eq!(
        MISMATCH_MESSAGE,
        "requested connectors do not share one open operation"
    );
}

#[test]
fn start_flags_distinguish_reuse_from_fresh_mint() {
    let reused = AccountStart::reused();
    assert!(!reused.started);
    assert!(!reused.failed);
    let fresh = AccountStart::fresh();
    assert!(fresh.started);
    assert!(!fresh.failed);
}
