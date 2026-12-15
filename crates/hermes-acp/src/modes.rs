//! ACP edit modes, one table for the in-process server and the gateway path.
//!
//! PARITY: `acp_adapter/modes.py` @ a6d60ed (ids, policies, names and
//! descriptions verbatim, in picker order). The edit policy stays the
//! session's own on the owner (`session.mutate edit_policy`) and is enforced
//! where the edit runs; sensitive paths always ask.
//!
//! The effort-picker projection comes from
//! `acp_adapter/gateway_session_meta.py` @ a6d60ed (`config_options`), pinned
//! by `tests/acp_adapter/test_gateway_config_options.py`.

/// The session mode used when no edit policy is set.
pub const DEFAULT_MODE: &str = "default";
/// The edit approval policy of [`DEFAULT_MODE`].
pub const DEFAULT_EDIT_APPROVAL_POLICY: &str = "ask";
/// Session config id carrying the edit mode's policy.
pub const EDIT_APPROVAL_POLICY_CONFIG_ID: &str = "edit_approval_policy";

/// One edit mode: id -> edit approval policy, display name, description.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Mode {
    pub id: &'static str,
    pub edit_approval_policy: &'static str,
    pub name: &'static str,
    pub description: &'static str,
}

/// Upstream `MODES`; table order is the editor's picker order.
pub const MODES: &[Mode] = &[
    Mode {
        id: "default",
        edit_approval_policy: "ask",
        name: "Default",
        description: "Ask before edits.",
    },
    Mode {
        id: "accept_edits",
        edit_approval_policy: "workspace_session",
        name: "Accept Edits",
        description: "Auto-allow workspace and temp-dir edits; still asks for sensitive paths.",
    },
    Mode {
        id: "dont_ask",
        edit_approval_policy: "session",
        name: "Don't Ask",
        description: "Auto-allow file edits for this session except sensitive paths.",
    },
];

/// Upstream `MODE_TO_EDIT_APPROVAL_POLICY`: `None` for an unknown mode id.
pub fn mode_to_edit_approval_policy(mode_id: &str) -> Option<&'static str> {
    MODES
        .iter()
        .find(|mode| mode.id == mode_id)
        .map(|mode| mode.edit_approval_policy)
}

/// Upstream `EDIT_APPROVAL_POLICY_TO_MODE`: an unknown policy asks.
pub fn edit_approval_policy_to_mode(policy: &str) -> &'static str {
    MODES
        .iter()
        .find(|mode| mode.edit_approval_policy == policy)
        .map_or(DEFAULT_MODE, |mode| mode.id)
}

/// Levels the owner can force; `default` hands the level back to the profile.
/// PARITY: `hermes_constants.VALID_REASONING_EFFORTS` @ a6d60ed plus `none`.
pub const REASONING_LEVELS: &[&str] = &[
    "none", "minimal", "low", "medium", "high", "xhigh", "max", "ultra",
];

/// `REASONING_LEVELS` prefixed with the reset value.
const EFFORT_CHOICES_RESET: &[&str] = &[
    "default", "none", "minimal", "low", "medium", "high", "xhigh", "max", "ultra",
];

/// Project the effort picker as `(current_value, choices)`. `session.info`
/// reports the level in force, never `default`, so offering the reset while a
/// level is set would make the picked value jump to another choice.
pub fn effort_picker(level: Option<&str>) -> (&str, &[&str]) {
    match level {
        Some(set) if REASONING_LEVELS.contains(&set) => (set, REASONING_LEVELS),
        _ => ("default", EFFORT_CHOICES_RESET),
    }
}
