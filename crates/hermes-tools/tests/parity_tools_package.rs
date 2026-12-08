//! Parity tests for the `tools` package facade @ `a6d60ed`.
//!
//! // PARITY: tools/__init__.py @ a6d60ed
//! // PARITY: tests/tools/test_terminal_tool_requirements.py
//!          (test_subagent_keeps_file_tools_through_docker_flake)

use std::sync::atomic::{AtomicUsize, Ordering};

use hermes_tools::registry::{CheckFn, ToolRegistry};
use hermes_tools::{check_file_requirements, package};

struct FlakyTerminalCheck {
    calls: AtomicUsize,
}

impl CheckFn for FlakyTerminalCheck {
    fn check(&self) -> bool {
        self.calls.fetch_add(1, Ordering::SeqCst) == 0
    }
}

// TIER: unit — facade surface matches __all__ and stays side-effect free.
// PARITY: tools/__init__.py (__all__, no import-time tool loading) @ a6d60ed
#[test]
fn unit_facade_surface_has_no_registry_side_effects() {
    let registry = ToolRegistry::new();
    assert_eq!(package::ALL.len(), 1);
    assert_eq!(package::ALL[0], "check_file_requirements");
    assert!(registry.get_all_tool_names().is_empty());

    let probe = FlakyTerminalCheck {
        calls: AtomicUsize::new(0),
    };
    assert!(check_file_requirements(&probe));
    assert_eq!(registry.registered_count(), 0);
    assert!(registry.get_schema("read_file").is_none());
}

// TIER: unit — delegation happens on every call, so a later probe result is
// observed without reloading the namespace.
// PARITY: tests/tools/test_terminal_tool_requirements.py
//         (test_subagent_keeps_file_tools_through_docker_flake) @ a6d60ed
#[test]
fn unit_file_requirements_delegate_to_terminal_probe() {
    let probe = FlakyTerminalCheck {
        calls: AtomicUsize::new(0),
    };
    assert!(check_file_requirements(&probe));
    assert!(!check_file_requirements(&probe));
    assert_eq!(probe.calls.load(Ordering::SeqCst), 2);
}
