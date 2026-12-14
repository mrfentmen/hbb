//! Account-scoped connector operation start, ported from
//! `tools/connectors/account.py` @ a6d60ed (94 LOC).
//!
//! Upstream `find_or_start_operation` either reuses the one open operation
//! that already connects the requested account (`started=False`) or mints a
//! fresh `ConnectionOperation` of connector targets and drives it on a daemon
//! thread (`started=True`). The live registry (`live.open`/`live.close`),
//! the thread hop with its session context, and the managed
//! `drive_operation` call belong to their own lanes; this module owns the
//! parts that are pure data: the prepare timeout, the `account:` session-key
//! shape, the per-name target construction, the alias/`repair_id` scoping
//! rule that keeps one account's open operation from being reused for
//! another, and the mismatch error raised when names resolve to two
//! different operations.
//!
//! DOCUMENTED DIVERGENCES:
//! - `live.open`/`live.close`, the `threading.Thread` spawn, the
//!   `contextvars` hop, and `managed.managed_client`/`drive_operation`
//!   are executor seams owned by the live-registry and managed-client
//!   lanes, not reimplemented here.
//! - `AccountOperationStart.done` (`threading.Event`) has no equivalent
//!   here; callers wait on their own primitive bounded by
//!   [`prepare_wait_timeout`]. `wait_for_prepare` itself is therefore the
//!   timeout value, not a blocking call.

use std::fmt;
use std::time::Duration;

/// `wait_for_prepare` bound: `_PREPARE_WAIT_SECONDS = 31.0`.
pub const PREPARE_WAIT_SECONDS: f64 = 31.0;

/// Session-key prefix minted for a fresh account operation
/// (`f"account:{uuid.uuid4().hex}"`).
pub const ACCOUNT_SESSION_PREFIX: &str = "account:";

/// Raised when requested names resolve to two different open operations.
/// Upstream `ValueError("requested connectors do not share one open
/// operation")`; the message is verbatim.
pub const MISMATCH_MESSAGE: &str = "requested connectors do not share one open operation";

/// One entry of the fresh operation's target list:
/// `Target(name, "connector", action, alias=alias, repair_id=repair_id)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountTarget {
    pub name: String,
    pub kind: String,
    pub action: String,
    pub alias: Option<String>,
    pub repair_id: Option<String>,
}

/// Whether this start reused an open operation (`started=False`, the
/// `_matching_open_operation` hit) or minted a fresh one (`started=True`).
/// `failed` is set by the driver thread when `drive_operation` raises;
/// it starts `false` on both paths.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AccountStart {
    pub started: bool,
    pub failed: bool,
}

impl AccountStart {
    /// The `_matching_open_operation` hit: no new operation was minted.
    pub fn reused() -> Self {
        Self {
            started: false,
            failed: false,
        }
    }

    /// A fresh operation was minted and its driver thread started.
    pub fn fresh() -> Self {
        Self {
            started: true,
            failed: false,
        }
    }
}

/// Thrown by `_matching_open_operation` when names resolve to two different
/// open operations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MismatchedOperations;

impl fmt::Display for MismatchedOperations {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(MISMATCH_MESSAGE)
    }
}

impl std::error::Error for MismatchedOperations {}

/// `wait_for_prepare` bound as a `Duration`.
pub fn prepare_wait_timeout() -> Duration {
    Duration::from_millis((PREPARE_WAIT_SECONDS * 1000.0) as u64)
}

/// Fresh-operation session key: `account:<hex>`.
pub fn account_session_key(suffix_hex: &str) -> String {
    format!("{ACCOUNT_SESSION_PREFIX}{suffix_hex}")
}

/// Fresh-operation target list: one `"connector"` target per name, each
/// carrying the caller's `action`, `alias`, and `repair_id`.
pub fn account_targets(
    names: &[String],
    action: &str,
    alias: Option<&str>,
    repair_id: Option<&str>,
) -> Vec<AccountTarget> {
    names
        .iter()
        .map(|name| AccountTarget {
            name: name.clone(),
            kind: "connector".to_string(),
            action: action.to_string(),
            alias: alias.map(str::to_string),
            repair_id: repair_id.map(str::to_string),
        })
        .collect()
}

/// The `live.find_target` scoping predicate for one candidate target:
/// the connector `name` must match (checked by the caller via the lookup)
/// and the stored `alias`/`repair_id` must equal the requested ones, so an
/// open operation for one account is never reused for another of the same
/// connector. `kind` must be `"connector"`.
pub fn target_matches_account(
    target_kind: &str,
    target_alias: Option<&str>,
    target_repair_id: Option<&str>,
    want_alias: Option<&str>,
    want_repair_id: Option<&str>,
) -> bool {
    target_kind == "connector" && target_alias == want_alias && target_repair_id == want_repair_id
}

/// Pure form of `_matching_open_operation`: fold the per-name lookup
/// results (each `Some` identity for a hit, `None` for a miss) into the
/// shared open operation. Returns the first hit, or `None` when nothing
/// is open. Errors verbatim when two names resolve to different
/// operations.
pub fn match_open_operation<T: PartialEq + Copy>(
    matches: &[Option<T>],
) -> Result<Option<T>, MismatchedOperations> {
    let mut first: Option<T> = None;
    for candidate in matches.iter().flatten() {
        match first {
            None => first = Some(*candidate),
            Some(open) if open != *candidate => return Err(MismatchedOperations),
            _ => {}
        }
    }
    Ok(first)
}
