//! One plain sentence per `message_agent` request outcome, for the sender's wake-up.
//!
//! PARITY: `bots/dm_outcome.py` @ a6d60ed (whole module: `outcome_line`,
//! `combined_summary`, `_NOT_YET`). `tools/bot_mode_dm_outcome.py` @ a6d60ed
//! is a generated shim that forwards to `bots.dm_outcome`; this module ports
//! the real behavior from the shim target, not the shim.
//!
//! A receipt saying `status: ambiguous` or `queued` plus a delivery id reads
//! as "not delivered" or "still coming"; every runner that ends a request's
//! wait leads its output with `outcome`: the teammate answered, or
//! "<who> never answered: <why>", plus whether resending is safe.

/// Final record for one request (`status` plus `reply`/`error`/`detail`).
///
/// Mirrors the upstream dict keys read by `outcome_line`; `to` is carried here
/// so `combined_summary` can default it to `"a teammate"` like upstream's
/// `e.get("to") or "a teammate"`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DmOutcomeEntry {
    pub status: Option<String>,
    pub reply: Option<String>,
    pub error: Option<String>,
    pub detail: Option<String>,
    pub target_state: Option<String>,
    pub to: Option<String>,
}

impl DmOutcomeEntry {
    pub fn new() -> Self {
        Self::default()
    }
}

/// Upstream `_NOT_YET = ("queued", "claimed", "pending")`.
fn is_not_yet(status: &str) -> bool {
    matches!(status, "queued" | "claimed" | "pending")
}

/// Upstream `str(state or "")` lookup; unknown states fall back to
/// `"it has not finished"`.
fn waiting_where(state: &str) -> &'static str {
    match state {
        "unreachable" => "its gateway is not reachable",
        "waiting_approval" => "it is waiting for its own user to approve a command",
        "waiting_clarify" => "it is waiting for its own user to answer a question",
        "paused" => "it is not starting new turns (restarting or updating)",
        "working" => "its turn is still running",
        _ => "it has not finished",
    }
}

/// First truthy of `error` / `detail`, stripped like upstream's
/// `str(...).strip().rstrip(".")`: trim whitespace, then trailing dots.
fn why_text(entry: &DmOutcomeEntry) -> String {
    let raw = [entry.error.as_deref(), entry.detail.as_deref()]
        .into_iter()
        .flatten()
        .find(|s| !s.is_empty())
        .unwrap_or("");
    raw.trim().trim_end_matches('.').to_string()
}

/// The sentence for one request's final record.
pub fn outcome_line(to: &str, entry: &DmOutcomeEntry) -> String {
    let status = entry.status.as_deref().unwrap_or("");
    if status == "settled" {
        let replied = entry.reply.as_deref().is_some_and(|r| !r.is_empty());
        if replied {
            return format!("{to} answered.");
        }
        return format!("{to} finished its turn without replying.");
    }
    if status == "cancelled" {
        return format!("{to} never answered: the request was cancelled.");
    }
    if is_not_yet(status) {
        let state = entry.target_state.as_deref().unwrap_or("");
        let where_ = waiting_where(state);
        return format!(
            "{to} never answered within the wait: {where_}. The request is still on their side and its \
             answer will NOT wake you; tell your user, do not resend."
        );
    }
    if status == "ambiguous" {
        let why = why_text(entry);
        return format!(
            "{to} never answered: whether it received the request is unknown ({why}). It may still run \
             once their gateway is back; do not resend."
        );
    }
    let why = why_text(entry);
    let safe = why.contains("NOT sent") || why.contains("safe to resend");
    let reason = if why.is_empty() {
        "the delivery failed".to_string()
    } else {
        why
    };
    if safe {
        format!("{to} never answered: {reason}. Nothing reached them; you may resend.")
    } else {
        format!("{to} never answered: {reason}. Do not resend blindly.")
    }
}

/// The fan-out join's lead line: every teammate's sentence, answered ones first.
///
/// Stable: lines without `" never answered"` keep their relative order first,
/// then the never-answered lines in order (Python `sorted` is stable).
pub fn combined_summary(entries: &[DmOutcomeEntry]) -> String {
    let mut lines: Vec<String> = entries
        .iter()
        .map(|e| {
            let to = e.to.as_deref().unwrap_or("");
            let to = if to.is_empty() { "a teammate" } else { to };
            outcome_line(to, e)
        })
        .collect();
    lines.sort_by_key(|line| line.contains(" never answered"));
    lines.join(" ")
}
