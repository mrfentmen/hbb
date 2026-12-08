// Tier: unit — mirrors `tests/hermes_cli/test_gateway_runtime.py`
// ::test_start_decisions_do_not_turn_uncertainty_into_another_owner (all ten
// oracle cases, plus the invalid-state error and the pause-before-validation
// ordering the oracle implies).

use hermes_gateway::runtime_contract::{next_start_action, RuntimeObservation};

#[test]
fn start_decisions_match_upstream_cases() {
    let cases = [
        (RuntimeObservation::new("ready"), "attach"),
        (RuntimeObservation::new("starting"), "wait-owner"),
        (RuntimeObservation::new("draining"), "wait-owner"),
        (RuntimeObservation::new("incompatible"), "reject-version"),
        (RuntimeObservation::new("inaccessible"), "reject-access"),
        (RuntimeObservation::new("conflict"), "reject-conflict"),
        (RuntimeObservation::new("absent"), "spawn-unmanaged"),
        (
            RuntimeObservation {
                installed_service: true,
                ..RuntimeObservation::new("absent")
            },
            "start-service",
        ),
        (
            RuntimeObservation {
                service_may_start: true,
                ..RuntimeObservation::new("absent")
            },
            "wait-service",
        ),
        (
            RuntimeObservation {
                update_paused: true,
                ..RuntimeObservation::new("ready")
            },
            "wait-update",
        ),
    ];
    for (observation, expected) in cases {
        assert_eq!(
            next_start_action(&observation),
            Ok(expected),
            "{observation:?}"
        );
    }
}

#[test]
fn invalid_state_is_rejected() {
    assert_eq!(
        next_start_action(&RuntimeObservation::new("invalid")),
        Err("unknown runtime state")
    );
    // Upstream checks `update_paused` before validating the state.
    assert_eq!(
        next_start_action(&RuntimeObservation {
            update_paused: true,
            ..RuntimeObservation::new("invalid")
        }),
        Ok("wait-update")
    );
}
