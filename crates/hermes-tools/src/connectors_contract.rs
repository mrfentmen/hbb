//! Connection contract: the states a target moves through, who may cause each
//! move, and the reasons an operation settles.
//!
//! Ported from `tools/connectors/contract.py` @ a6d60ed (74 LOC, 1:1
//! observable behavior). `operation.py` enforces it; the desktop reads a
//! generated copy.
//!
//! Module name: `connectors_contract` (the leaf `contract` is too generic in
//! a crate with 70+ modules; no `contract`/`connectors` module existed, so
//! there is no collision — the name just keeps the upstream path visible).
//!
//! A `str` enum upstream, so payloads serialise to the bare value and the
//! TypeScript side sees literal unions. Here each enum has `as_str` +
//! `Display` (bare value) + `FromStr` (exact value, nothing else).
//!
//! Documented divergence: upstream builds `TRANSITIONS` as a dict and
//! generates the `plugin`/`skill` rows by copying the `mcp` rows in a loop;
//! here the same edges are spelled out in one `match` in [`allowed`], so the
//! copy rule is visible at the edge it produces instead of hidden in a loop.
//! [`allowed`] is the only query upstream exposes, so no map is exported.

use std::fmt;
use std::str::FromStr;

/// A target's lifecycle state. `NotConnected` is stamped by `settle()` on
/// every unresolved target; it is never a transition target.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TargetState {
    Pending,
    Initiated,
    Connected,
    Skipped,
    Failed,
    Expired,
    NotConnected,
}

impl TargetState {
    /// The bare wire value (`TargetState.pending.value` upstream).
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Initiated => "initiated",
            Self::Connected => "connected",
            Self::Skipped => "skipped",
            Self::Failed => "failed",
            Self::Expired => "expired",
            Self::NotConnected => "not_connected",
        }
    }
}

impl fmt::Display for TargetState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Who may cause a transition: the user (card), the backend watcher (account
/// list, install/enable/OAuth worker), or the clock (deadline).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Actor {
    User,
    BackendWatcher,
    Clock,
}

impl Actor {
    /// The bare wire value.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::User => "user",
            Self::BackendWatcher => "backend_watcher",
            Self::Clock => "clock",
        }
    }
}

impl fmt::Display for Actor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Why an operation settled.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SettleReason {
    AllResolved,
    Continue,
    Deadline,
    Interrupt,
}

impl SettleReason {
    /// The bare wire value (`continue_` upstream: `continue` is a keyword).
    pub fn as_str(self) -> &'static str {
        match self {
            Self::AllResolved => "all_resolved",
            Self::Continue => "continue",
            Self::Deadline => "deadline",
            Self::Interrupt => "interrupt",
        }
    }
}

impl fmt::Display for SettleReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Rejection for a wire value that names no variant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnknownVariant {
    /// The value that failed to parse.
    pub value: String,
}

impl fmt::Display for UnknownVariant {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "unknown variant {:?}", self.value)
    }
}

impl std::error::Error for UnknownVariant {}

impl FromStr for TargetState {
    type Err = UnknownVariant;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "pending" => Ok(Self::Pending),
            "initiated" => Ok(Self::Initiated),
            "connected" => Ok(Self::Connected),
            "skipped" => Ok(Self::Skipped),
            "failed" => Ok(Self::Failed),
            "expired" => Ok(Self::Expired),
            "not_connected" => Ok(Self::NotConnected),
            other => Err(UnknownVariant {
                value: other.to_string(),
            }),
        }
    }
}

impl FromStr for Actor {
    type Err = UnknownVariant;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "user" => Ok(Self::User),
            "backend_watcher" => Ok(Self::BackendWatcher),
            "clock" => Ok(Self::Clock),
            other => Err(UnknownVariant {
                value: other.to_string(),
            }),
        }
    }
}

impl FromStr for SettleReason {
    type Err = UnknownVariant;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "all_resolved" => Ok(Self::AllResolved),
            "continue" => Ok(Self::Continue),
            "deadline" => Ok(Self::Deadline),
            "interrupt" => Ok(Self::Interrupt),
            other => Err(UnknownVariant {
                value: other.to_string(),
            }),
        }
    }
}

/// The target kinds the contract knows, in upstream order.
pub const KINDS: [&str; 4] = ["connector", "mcp", "plugin", "skill"];

/// Done states for the base kinds. `plugin`/`skill` rows additionally count
/// `Failed` as done (see [`resolves`]).
pub const RESOLVED_STATES: [TargetState; 2] = [TargetState::Connected, TargetState::Skipped];

/// Whether `state` counts as resolved for `kind`. A failed catalog row is
/// done as well for `plugin`/`skill`: the host already ran the install and
/// the row carries the reason; counting it as open held the model's turn
/// until the deadline while nobody clicked.
pub fn resolves(kind: &str, state: TargetState) -> bool {
    if matches!(kind, "plugin" | "skill") {
        matches!(
            state,
            TargetState::Connected | TargetState::Skipped | TargetState::Failed
        )
    } else {
        matches!(state, TargetState::Connected | TargetState::Skipped)
    }
}

/// The only actor allowed to move `current` to `to` for `kind`, or `None`
/// when the move is not in the contract. Every `connected` is witnessed by
/// the backend; the card can only skip a target or ask for a failed one to
/// be run again. `manage_catalog` rows install like an MCP entry, so
/// `plugin`/`skill` share the `mcp` edges exactly.
pub fn allowed(kind: &str, current: TargetState, to: TargetState) -> Option<Actor> {
    use Actor as A;
    use TargetState as S;
    match (kind, current, to) {
        // ("connector", pending)
        ("connector", S::Pending, S::Initiated) => Some(A::BackendWatcher),
        ("connector", S::Pending, S::Failed) => Some(A::BackendWatcher),
        ("connector", S::Pending, S::Skipped) => Some(A::User),
        // ("connector", initiated): the only edge the clock may cause.
        ("connector", S::Initiated, S::Connected) => Some(A::BackendWatcher),
        ("connector", S::Initiated, S::Failed) => Some(A::BackendWatcher),
        ("connector", S::Initiated, S::Expired) => Some(A::Clock),
        ("connector", S::Initiated, S::Skipped) => Some(A::User),
        // ("connector", failed) and ("connector", expired): Try again / skip.
        ("connector", S::Failed, S::Initiated) => Some(A::User),
        ("connector", S::Failed, S::Skipped) => Some(A::User),
        ("connector", S::Expired, S::Initiated) => Some(A::User),
        ("connector", S::Expired, S::Skipped) => Some(A::User),
        // "mcp", "plugin" and "skill" share these edges; note: no expiry.
        ("mcp" | "plugin" | "skill", S::Pending, S::Initiated) => Some(A::BackendWatcher),
        ("mcp" | "plugin" | "skill", S::Pending, S::Failed) => Some(A::BackendWatcher),
        ("mcp" | "plugin" | "skill", S::Pending, S::Skipped) => Some(A::User),
        ("mcp" | "plugin" | "skill", S::Initiated, S::Connected) => Some(A::BackendWatcher),
        ("mcp" | "plugin" | "skill", S::Initiated, S::Failed) => Some(A::BackendWatcher),
        ("mcp" | "plugin" | "skill", S::Initiated, S::Skipped) => Some(A::User),
        ("mcp" | "plugin" | "skill", S::Failed, S::Initiated) => Some(A::User),
        ("mcp" | "plugin" | "skill", S::Failed, S::Skipped) => Some(A::User),
        _ => None,
    }
}
