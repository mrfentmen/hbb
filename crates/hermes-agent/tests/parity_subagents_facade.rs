//! Parity tests for the `agent/subagents/__init__.py` facade @ a6d60ed.
//!
//! Upstream has no dedicated test file: the whole module is a docstring that
//! names each subagent submodule and its job. These cases take that docstring
//! as the oracle.

use hermes_agent::subagents::{description, MODULES};

/// The facade docstring's module list, in upstream order.
const EXPECTED: &[(&str, &str)] = &[
    (
        "spawn",
        "`delegate_task`; routes one call's tasks, builds each child `AIAgent` and runs a single child.",
    ),
    (
        "batch",
        "runs a call's children joined in the call or as detached background units.",
    ),
    (
        "child_run",
        "one pre-built child's run: heartbeat, workspace, timeout, result entry and cleanup.",
    ),
    (
        "config",
        "the `delegation.*` settings and a child's credential and provider resolution.",
    ),
    (
        "routes",
        "per-task routes from the active delegation provider.",
    ),
    ("tuning", "a child's speed tier."),
    ("toolsets", "which tools a child may use."),
    (
        "prefix_gate",
        "holds sibling children until the prompt cache they share is warm.",
    ),
    ("worktree", "a git worktree per child."),
    (
        "registry",
        "live children, and the list, steer and stop actions on them.",
    ),
    (
        "progress",
        "progress relay to the parent, failure text and the child's system prompt.",
    ),
    (
        "results",
        "summary budget, tool-trace summaries, stop hooks and cost rollup.",
    ),
    ("redaction", "redacted copies of child output."),
    (
        "output_schema",
        "per-task structured output: the contract text, validation and the one retry.",
    ),
    ("live_log", "a tail-able transcript per child."),
    (
        "sessions",
        "a child's stored session, found by its `subagent_id`.",
    ),
    (
        "background",
        "background units, their ledger and the delivery of their results.",
    ),
    (
        "worker_ledger",
        "a worker process's delegation ledger, kept on its owner.",
    ),
    (
        "recovery_hints",
        "what an abandoned unit's recovery notice says about where its child got to.",
    ),
    (
        "resumable",
        "the durable records a stopped child is continued from.",
    ),
    (
        "continuation",
        "`action='continue'`; a finished child runs again on its own conversation.",
    ),
    (
        "auto_resume",
        "continues stopped children without a person.",
    ),
];

// TIER: unit — the facade publishes exactly the upstream submodule list.
// PARITY: agent/subagents/__init__.py docstring @ a6d60ed
#[test]
fn unit_facade_lists_documented_submodules_in_order() {
    assert_eq!(MODULES.len(), EXPECTED.len());
    for (module, (name, doc)) in MODULES.iter().zip(EXPECTED.iter()) {
        assert_eq!(module.name, *name, "submodule name");
        assert_eq!(module.description, *doc, "job of {name}");
    }
}

// TIER: unit — lookup is the runtime form of the facade's documented surface.
// PARITY: agent/subagents/__init__.py docstring @ a6d60ed
#[test]
fn unit_facade_lookup_returns_documented_job() {
    for (name, doc) in EXPECTED {
        assert_eq!(description(*name), Some(*doc), "lookup of {name}");
    }
    assert_eq!(description("missing"), None);
    assert_eq!(description(""), None);
    assert_eq!(description("SPAWN"), None);
}
