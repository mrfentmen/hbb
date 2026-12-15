//! Delegated child agents: routing, building and running them, and tracking each one afterwards.
//!
//! PARITY: `agent/subagents/__init__.py` @ a6d60ed (whole module).
//!
//! Upstream's facade is a docstring with no executable code. Its entire
//! contract is the list of submodules the package exposes and each one's job.
//! Rust has no package-object namespace to publish that list on, so the same
//! contract is exposed as [`MODULES`] and [`description`] — a real, queryable
//! catalog of the documented surface, not a re-export shim. The catalog is
//! read-only data: importing this module has no side effects and runs no
//! child-agent code. Sibling topics stay in their own modules.

/// One submodule named by the upstream facade, with its documented job.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SubagentModule {
    pub name: &'static str,
    pub description: &'static str,
}

/// The facade's documented submodules, in upstream order.
pub const MODULES: &[SubagentModule] = &[
    SubagentModule {
        name: "spawn",
        description: "`delegate_task`; routes one call's tasks, builds each child `AIAgent` and runs a single child.",
    },
    SubagentModule {
        name: "batch",
        description: "runs a call's children joined in the call or as detached background units.",
    },
    SubagentModule {
        name: "child_run",
        description: "one pre-built child's run: heartbeat, workspace, timeout, result entry and cleanup.",
    },
    SubagentModule {
        name: "config",
        description: "the `delegation.*` settings and a child's credential and provider resolution.",
    },
    SubagentModule {
        name: "routes",
        description: "per-task routes from the active delegation provider.",
    },
    SubagentModule {
        name: "tuning",
        description: "a child's speed tier.",
    },
    SubagentModule {
        name: "toolsets",
        description: "which tools a child may use.",
    },
    SubagentModule {
        name: "prefix_gate",
        description: "holds sibling children until the prompt cache they share is warm.",
    },
    SubagentModule {
        name: "worktree",
        description: "a git worktree per child.",
    },
    SubagentModule {
        name: "registry",
        description: "live children, and the list, steer and stop actions on them.",
    },
    SubagentModule {
        name: "progress",
        description: "progress relay to the parent, failure text and the child's system prompt.",
    },
    SubagentModule {
        name: "results",
        description: "summary budget, tool-trace summaries, stop hooks and cost rollup.",
    },
    SubagentModule {
        name: "redaction",
        description: "redacted copies of child output.",
    },
    SubagentModule {
        name: "output_schema",
        description: "per-task structured output: the contract text, validation and the one retry.",
    },
    SubagentModule {
        name: "live_log",
        description: "a tail-able transcript per child.",
    },
    SubagentModule {
        name: "sessions",
        description: "a child's stored session, found by its `subagent_id`.",
    },
    SubagentModule {
        name: "background",
        description: "background units, their ledger and the delivery of their results.",
    },
    SubagentModule {
        name: "worker_ledger",
        description: "a worker process's delegation ledger, kept on its owner.",
    },
    SubagentModule {
        name: "recovery_hints",
        description: "what an abandoned unit's recovery notice says about where its child got to.",
    },
    SubagentModule {
        name: "resumable",
        description: "the durable records a stopped child is continued from.",
    },
    SubagentModule {
        name: "continuation",
        description: "`action='continue'`; a finished child runs again on its own conversation.",
    },
    SubagentModule {
        name: "auto_resume",
        description: "continues stopped children without a person.",
    },
];

/// Return the documented job of an upstream submodule, or `None` if the name
/// is not part of the facade.
pub fn description(name: &str) -> Option<&'static str> {
    MODULES
        .iter()
        .find(|module| module.name == name)
        .map(|module| module.description)
}
