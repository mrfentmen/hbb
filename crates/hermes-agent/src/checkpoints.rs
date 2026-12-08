//! Snapshots of the working directory that `/rollback`, `/undo` and
//! `hermes checkpoints` use.
//!
//! PARITY: `agent/checkpoints/__init__.py` @ a6d60ed (whole module). The
//! Python root is a docstring only; the six documented submodules below are
//! its entire observable surface. Each named submodule is a separate ledger
//! row and stays PENDING here — this module declares the package contracts,
//! not their implementations.

/// Documented submodule name and role, in upstream docstring order.
pub const MODULES: [(&str, &str); 6] = [
    (
        "manager",
        "`CheckpointManager`; takes, lists, diffs and restores snapshots in the shared store.",
    ),
    (
        "maintenance",
        "store retention, orphan pruning, status and cleanup.",
    ),
    (
        "pruning",
        "the store lock and checked history rewrites shared by snapshot limits and store maintenance.",
    ),
    (
        "refs",
        "reads a `/rollback` argument as a list number or a checkpoint hash.",
    ),
    (
        "undo_hint",
        "`/undo`'s line naming the files the undone turns changed, and the rollback rewind rule.",
    ),
    (
        "manager_profile_rename",
        "rekeys a profile's checkpoint projects after the profile directory moves.",
    ),
];

/// Role documented for one submodule, or `None` for an undeclared name.
pub fn module_role(name: &str) -> Option<&'static str> {
    MODULES
        .iter()
        .find(|(module, _)| *module == name)
        .map(|(_, role)| *role)
}
