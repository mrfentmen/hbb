//! Rust parity test for `agent/monitoring/policy.py` @ a6d60ed.
//!
//! Mirrors the upstream contract exercised by
//! `tests/monitoring/test_gateway_health_export.py` (a fresh install mints,
//! persists, and a second load returns the same id) plus the fail-open and
//! existing-id paths. No file I/O: persistence is a recorded closure.

use hermes_agent::monitoring::policy::ensure_install_id;
use std::cell::RefCell;

// TIER: unit — mirrors the upstream test's shape: the first call mints and
// persists; a second load finds the persisted id and returns it unchanged,
// without persisting again.
// PARITY: tests/monitoring/test_gateway_health_export.py lines 187-192
#[test]
fn first_call_mints_and_persists_second_call_reuses_it() {
    let persisted = RefCell::new(None::<String>);
    let first = ensure_install_id(
        None,
        |id| {
            *persisted.borrow_mut() = Some(id.to_owned());
            Ok(())
        },
        || "test-uuid-0001".to_owned(),
    );
    assert_eq!(first, "test-uuid-0001");

    // A fresh load (a new gateway process) reads the persisted id back.
    let second = ensure_install_id(
        persisted.borrow().as_deref(),
        |_| panic!("an existing id must never be re-persisted"),
        || panic!("an existing id must never be re-minted"),
    );
    assert_eq!(second, first);
}

// TIER: unit — an existing non-blank id returns as-is (untrimmed), touching
// neither persist nor mint.
// PARITY: agent/monitoring/policy.py lines 24-25
#[test]
fn existing_id_returns_as_is() {
    let existing = ensure_install_id(
        Some("existing-install-id"),
        |_| panic!("must not persist"),
        || panic!("must not mint"),
    );
    assert_eq!(existing, "existing-install-id");
}

// TIER: unit — a blank or whitespace-only id is treated as absent: mint and
// persist run. PARITY: agent/monitoring/policy.py line 24 (the strip check)
#[test]
fn blank_existing_id_is_absent() {
    let minted = ensure_install_id(
        Some("   "),
        |id| {
            assert_eq!(id, "minted-1");
            Ok(())
        },
        || "minted-1".to_owned(),
    );
    assert_eq!(minted, "minted-1");
}

// TIER: unit — fail-open: a failed persist (read-only home, managed scope)
// still returns the minted id.
// PARITY: agent/monitoring/policy.py lines 32-35
#[test]
fn failed_persist_fails_open_with_the_minted_id() {
    let minted = ensure_install_id(
        None,
        |_| Err("read-only home".to_owned()),
        || "ephemeral-1".to_owned(),
    );
    assert_eq!(minted, "ephemeral-1");
}
