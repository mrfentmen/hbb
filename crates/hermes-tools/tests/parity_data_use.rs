//! Parity oracle for `tools/connectors/data_use.py` @ a6d60ed.
//! Upstream has no unit test for the module itself. Its contract is in
//! `agent/tool_executor.py:764-769` (collect around one dispatch, then freeze
//! the sink onto tool state) and
//! `tests/agent/test_tool_call_incremental_persistence.py:508-537` (dispatch
//! records `["no_training"]`; it lands on message metadata, not content).

use hermes_tools::data_use::{collect_data_use, record_data_use};
use std::collections::BTreeSet;
use std::panic::{catch_unwind, AssertUnwindSafe};

fn requirements(items: &[&str]) -> BTreeSet<String> {
    items.iter().map(|item| item.to_string()).collect()
}

#[test]
fn record_outside_dispatch_is_a_noop() {
    record_data_use(["no_training"]);
    // A fresh dispatch sink starts empty: the out-of-context call did nothing.
    let sink = collect_data_use();
    assert!(sink.requirements().is_empty());
}

#[test]
fn recorded_requirements_union_into_the_dispatch_sink() {
    let sink = collect_data_use();
    record_data_use(["no_training"]);
    record_data_use(vec![String::from("pii"), String::from("no_training")]);
    record_data_use(std::iter::empty::<&str>());
    assert_eq!(sink.requirements(), requirements(&["no_training", "pii"]));
}

#[test]
fn nested_dispatch_gets_a_fresh_sink_and_restores_the_parent() {
    let outer = collect_data_use();
    record_data_use(["outer"]);
    {
        let inner = collect_data_use();
        assert!(inner.requirements().is_empty());
        record_data_use(["inner"]);
        assert_eq!(inner.requirements(), requirements(&["inner"]));
        assert_eq!(outer.requirements(), requirements(&["outer"]));
    }
    record_data_use(["later"]);
    assert_eq!(outer.requirements(), requirements(&["later", "outer"]));
}

#[test]
fn unwinding_restores_the_parent_sink() {
    let outer = collect_data_use();
    record_data_use(["outer"]);
    let result = catch_unwind(AssertUnwindSafe(|| {
        let inner = collect_data_use();
        record_data_use(["inner"]);
        panic!("dispatch failed");
    }));
    assert!(result.is_err());
    record_data_use(["after_unwind"]);
    assert_eq!(
        outer.requirements(),
        requirements(&["after_unwind", "outer"])
    );
}
