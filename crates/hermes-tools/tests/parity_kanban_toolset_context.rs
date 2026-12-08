//! Parity oracles for tools/kanban_toolset_context.py @ a6d60ed.
//!
//! Upstream oracle: tests/tools/test_kanban_toolset_opt_in.py
//! (`test_selection_is_scoped_and_preserves_worker_and_deny_boundaries`).
//! The disabled-toolset and legacy-config arms of that test belong to the
//! caller's selection logic, not to this context holder.
//!
//! Evidence tier: unit. Command: cargo test -p hermes-tools --test
//! parity_kanban_toolset_context — deferred to CI (agent execution disabled).

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::thread;

use hermes_tools::kanban_toolset_context::{
    kanban_toolset_requested, scoped_kanban_toolset_selection,
};

#[test]
fn none_outside_schema_assembly() {
    assert_eq!(kanban_toolset_requested(), None);
}

#[test]
fn explicit_kanban_is_requested() {
    let _scope = scoped_kanban_toolset_selection(Some("kanban"));
    assert_eq!(kanban_toolset_requested(), Some(true));

    let _also = scoped_kanban_toolset_selection(["file", "kanban"]);
    assert_eq!(kanban_toolset_requested(), Some(true));
}

#[test]
fn default_all_empty_and_other_selections_are_not_opt_ins() {
    for toolsets in [
        vec![],
        vec!["all".to_string()],
        vec!["hermes-cli".to_string()],
        vec!["Kanban".to_string()],
    ] {
        let _scope = scoped_kanban_toolset_selection(toolsets);
        assert_eq!(kanban_toolset_requested(), Some(false));
    }

    let _scope = scoped_kanban_toolset_selection(None::<String>);
    assert_eq!(kanban_toolset_requested(), Some(false));
}

#[test]
fn nested_scopes_restore_the_previous_selection() {
    {
        let _outer = scoped_kanban_toolset_selection(["kanban"]);
        assert_eq!(kanban_toolset_requested(), Some(true));
        {
            let _inner = scoped_kanban_toolset_selection(["terminal"]);
            assert_eq!(kanban_toolset_requested(), Some(false));
        }
        assert_eq!(kanban_toolset_requested(), Some(true));
        {
            let _inner = scoped_kanban_toolset_selection(["kanban"]);
            assert_eq!(kanban_toolset_requested(), Some(true));
        }
        assert_eq!(kanban_toolset_requested(), Some(true));
    }
    assert_eq!(kanban_toolset_requested(), None);
}

#[test]
fn unwind_restores_the_previous_selection() {
    let _outer = scoped_kanban_toolset_selection(["kanban"]);
    let failed = catch_unwind(AssertUnwindSafe(|| {
        let _inner = scoped_kanban_toolset_selection(["terminal"]);
        assert_eq!(kanban_toolset_requested(), Some(false));
        panic!("schema build failed");
    }));
    assert!(failed.is_err());
    assert_eq!(kanban_toolset_requested(), Some(true));
}

#[test]
fn selection_does_not_leak_between_threads() {
    let _main = scoped_kanban_toolset_selection(["kanban"]);
    let worker = thread::spawn(|| {
        let before = kanban_toolset_requested();
        let _local = scoped_kanban_toolset_selection(["hermes-cli"]);
        (before, kanban_toolset_requested())
    });
    let (before, during) = worker.join().expect("worker");
    assert_eq!(before, None);
    assert_eq!(during, Some(false));
    assert_eq!(kanban_toolset_requested(), Some(true));
}
