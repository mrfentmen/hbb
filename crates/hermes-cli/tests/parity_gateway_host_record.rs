//! Rust parity tests for `hermes_cli.gateway_host_record` @ a6d60ed.
//!
//! The upstream module has no dedicated test file at the pin; these cases pin
//! the role argument and the fail-open arms over the same callback inputs.

use hermes_cli::gateway_host_record::{
    discard_dead_host_record, forget_host_gateway_probe, ROLE_GATEWAY,
};
use std::cell::Cell;

type DiscardFn = fn(&str) -> Result<bool, String>;
type ProbeInvalidator = fn() -> Result<(), String>;

#[test]
fn discard_passes_the_gateway_role_and_returns_its_boolean() {
    let called = Cell::new(false);
    let result = discard_dead_host_record(Some(|role: &str| {
        assert_eq!(role, ROLE_GATEWAY);
        called.set(true);
        Ok(true)
    }));
    assert!(result);
    assert!(called.get());
    assert!(!discard_dead_host_record(Some(|_: &str| Ok(false))));
}

#[test]
fn discard_fails_open_when_the_seam_errors_or_is_missing() {
    assert!(!discard_dead_host_record(Some(|_: &str| Err(
        "rendezvous unavailable".to_string()
    ))));
    let missing: Option<DiscardFn> = None;
    assert!(!discard_dead_host_record(missing));
}

#[test]
fn probe_invalidation_runs_and_fails_open() {
    let called = Cell::new(false);
    forget_host_gateway_probe(Some(|| {
        called.set(true);
        Ok(())
    }));
    assert!(called.get());
    forget_host_gateway_probe(Some(|| Err("probe unavailable".to_string())));
    let missing: Option<ProbeInvalidator> = None;
    forget_host_gateway_probe(missing);
}
