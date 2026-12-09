//! Classic CLI `/undo`: the read-only line naming the files the
//! undone turns changed and pointing at `/rollback`.
//!
//! PARITY: `hermes_cli/cli_undo_hint.py` @ a6d60ed (whole module).
//!
//! The in-process CLI asks its agent's checkpoint manager over the
//! same cwd its `/rollback` lists; a CLI rewired onto the shared
//! gateway asks the owner (`rollback.list` with `undo_since`), whose
//! tools took the checkpoints. Either way the line is advisory: any
//! failure prints nothing.
//!
//! The user-turn predicate (`_user_turn_indices` over
//! `session_rules.turns`) and the checkpoint payload
//! (`agent.checkpoints.undo_hint`) belong to other lanes; they enter
//! as the injected [`UndoHintSource`] seam. The span computation and
//! the gateway-first / local-fallback choice are this module's.

use serde_json::Value;

/// A message (`Value::Object` in practice) with a `timestamp`, as the
/// history rows carry.
pub type HistoryMessage = Value;

/// Whether a history row is a real user-originated turn (upstream
/// `_user_turn_indices` over `session_rules.turns`) — injected; the
/// predicate itself is that lane's.
pub trait UserTurnIndices {
    /// Indices of the real user turns in `history`: ephemeral
    /// scaffolding, display-kind timeline rows and compaction
    /// handoffs excluded.
    fn user_turn_indices(&self, history: &[HistoryMessage]) -> Vec<usize>;
}

/// The checkpoint payload doors (`agent.checkpoints.undo_hint` +
/// the gateway's `rollback.list`).
pub trait UndoHintSource {
    /// The `undo_hint` payload's text, if the owner computes one:
    /// `rollback.list(session_id, undo_since=...)`'s `undo_hint`,
    /// suppressed as printed upstream (an older owner refusing the
    /// param means no line, as on main).
    fn gateway_hint_text(&self, session_id: &str, undo_since: f64) -> Option<String>;
    /// The in-process checkpoint manager's hint text for the span
    /// (`undo_hint_payload(mgr, cwd, undo_span_start(...))`).
    fn local_hint_text(&self, cwd: &str, undo_since: f64) -> Option<String>;
    /// Whether this CLI is rewired onto the shared gateway
    /// (`connection_for(cli) is not None`).
    fn on_gateway(&self) -> bool;
}

/// `(target stamp, kept prefix)` of the oldest undone user turn in
/// the pre-undo history.
///
/// PARITY: `_undone_span` — no user turns, or fewer than one turn
/// undone, is `(None, [])`; otherwise the cut is the oldest undone
/// turn's index, clamped at the first user turn.
pub fn undone_span(
    indices: &dyn UserTurnIndices,
    before: &[HistoryMessage],
    turns_undone: usize,
) -> (Option<Value>, Vec<HistoryMessage>) {
    let indices = indices.user_turn_indices(before);
    if indices.is_empty() || turns_undone < 1 {
        return (None, Vec::new());
    }
    let cut = indices[indices.len().saturating_sub(turns_undone)];
    let target = before.get(cut).and_then(|m| m.get("timestamp").cloned());
    let kept = before[..cut].to_vec();
    (target, kept)
}

/// `undo_span_start`: when the undone span began — the undone user
/// message's stamp, or the newest kept message's when that is later.
///
/// PARITY: `agent.checkpoints.undo_hint.undo_span_start` — a summary
/// row is stamped when the compaction ran, not when its turns did, so
/// compaction summaries never bound the span. The summary predicate
/// is injected.
pub fn undo_span_start(
    target_timestamp: &Value,
    kept_history: &[HistoryMessage],
    is_summary: &dyn Fn(&HistoryMessage) -> bool,
) -> Option<f64> {
    let mut start = epoch(target_timestamp);
    for message in kept_history {
        if !message.is_object() || is_summary(message) {
            continue;
        }
        if let Some(when) = message.get("timestamp").and_then(epoch_of) {
            start = Some(match start {
                None => when,
                Some(s) => s.max(when),
            });
        }
    }
    start
}

fn epoch_of(value: &Value) -> Option<f64> {
    epoch(value)
}

/// Upstream `_epoch`: a positive finite number, or an ISO-8601 string
/// that parses to one; bool and everything else is `None`.
fn epoch(value: &Value) -> Option<f64> {
    match value {
        Value::Bool(_) => None,
        Value::Number(n) => n.as_f64().filter(|v| v.is_finite() && *v > 0.0),
        Value::String(s) if !s.trim().is_empty() => chrono::DateTime::parse_from_rfc3339(s.trim())
            .ok()
            .map(|dt| dt.timestamp() as f64),
        _ => None,
    }
}

/// Print the undo rollback hint line, if one computes.
///
/// PARITY: `print_undo_rollback_hint` — advisory only: no span, or no
/// hint text, prints nothing. A gateway- willing CLI asks the owner
/// first (suppressed failures print nothing); an in-process CLI asks
/// its checkpoint manager over `TERMINAL_CWD` or the cwd. The printed
/// line is the hint text under two leading spaces.
pub fn print_undo_rollback_hint(
    source: &dyn UndoHintSource,
    indices: &dyn UserTurnIndices,
    session_id: &str,
    before: &[HistoryMessage],
    turns_undone: usize,
    cwd: &str,
    is_summary: &dyn Fn(&HistoryMessage) -> bool,
) -> Option<String> {
    let (target, kept) = undone_span(indices, before, turns_undone);
    let target = target?;
    let since = undo_span_start(&target, &kept, is_summary)?;
    let text = if source.on_gateway() {
        source.gateway_hint_text(session_id, since)
    } else {
        source.local_hint_text(cwd, since)
    };
    let text = text?;
    if text.is_empty() {
        return None;
    }
    let line = format!("  {text}");
    println!("{line}");
    Some(line)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    struct RealTurns;
    impl UserTurnIndices for RealTurns {
        fn user_turn_indices(&self, history: &[HistoryMessage]) -> Vec<usize> {
            history
                .iter()
                .enumerate()
                .filter(|(_, m)| m.get("role").and_then(Value::as_str) == Some("user"))
                .map(|(i, _)| i)
                .collect()
        }
    }

    struct FakeSource {
        gateway: Option<String>,
        local: Option<String>,
        on_gateway: bool,
    }

    impl UndoHintSource for FakeSource {
        fn gateway_hint_text(&self, _session_id: &str, _undo_since: f64) -> Option<String> {
            self.gateway.clone()
        }
        fn local_hint_text(&self, _cwd: &str, _undo_since: f64) -> Option<String> {
            self.local.clone()
        }
        fn on_gateway(&self) -> bool {
            self.on_gateway
        }
    }

    fn history() -> Vec<HistoryMessage> {
        vec![
            json!({"role": "user", "timestamp": 100.0}),
            json!({"role": "assistant", "timestamp": 110.0}),
            json!({"role": "user", "timestamp": 200.0}),
            json!({"role": "assistant", "timestamp": 210.0}),
            json!({"role": "user", "timestamp": 300.0}),
        ]
    }

    fn no_summary(_: &HistoryMessage) -> bool {
        false
    }

    #[test]
    fn undone_span_cuts_at_oldest_undone_turn() {
        let (target, kept) = undone_span(&RealTurns, &history(), 2);
        assert_eq!(target, Some(json!(200.0)));
        assert_eq!(kept.len(), 2);
        // Undoing more turns than exist clamps at the first user turn.
        let (target, kept) = undone_span(&RealTurns, &history(), 99);
        assert_eq!(target, Some(json!(100.0)));
        assert!(kept.is_empty());
    }

    #[test]
    fn undone_span_needs_a_turn_and_a_positive_count() {
        assert_eq!(undone_span(&RealTurns, &history(), 0), (None, vec![]));
        let empty: Vec<HistoryMessage> = vec![json!({"role": "assistant"})];
        assert_eq!(undone_span(&RealTurns, &empty, 1), (None, vec![]));
    }

    #[test]
    fn span_start_is_newest_stamp_but_skips_summaries() {
        let kept = history()[..3].to_vec();
        let start = undo_span_start(&json!(200.0), &kept, &no_summary).unwrap();
        assert_eq!(start, 200.0);
        // A later kept timestamp (a prompt queued while the previous
        // turn ran) bounds the checkpoints out.
        let kept = vec![json!({"role": "user", "timestamp": 250.0})];
        assert_eq!(undo_span_start(&json!(200.0), &kept, &no_summary), Some(250.0));
        // A compaction summary row never bounds the span.
        let is_summary = |m: &HistoryMessage| m.get("summary").is_some();
        let kept = vec![
            json!({"role": "user", "timestamp": 150.0}),
            json!({"summary": true, "timestamp": 999.0}),
        ];
        assert_eq!(undo_span_start(&json!(200.0), &kept, &is_summary), Some(200.0));
    }

    #[test]
    fn epoch_rejects_bool_zero_and_garbage() {
        assert_eq!(epoch(&json!(true)), None);
        assert_eq!(epoch(&json!(0)), None);
        assert_eq!(epoch(&json!(-5)), None);
        assert_eq!(epoch(&json!("garbage")), None);
        assert_eq!(epoch(&json!(42)), Some(42.0));
    }

    #[test]
    fn no_span_prints_nothing() {
        let source = FakeSource {
            gateway: Some("changed 2 files".into()),
            local: Some("changed 2 files".into()),
            on_gateway: false,
        };
        assert_eq!(
            print_undo_rollback_hint(&source, &RealTurns, "s", &history(), 0, "/tmp", &no_summary),
            None
        );
    }

    #[test]
    fn local_hint_prints_two_space_line() {
        let source = FakeSource {
            gateway: None,
            local: Some("changed 2 files; run /rollback".into()),
            on_gateway: false,
        };
        let line =
            print_undo_rollback_hint(&source, &RealTurns, "s", &history(), 1, "/tmp", &no_summary)
                .unwrap();
        assert_eq!(line, "  changed 2 files; run /rollback");
    }

    #[test]
    fn gateway_cli_asks_owner_not_local_manager() {
        let source = FakeSource {
            gateway: Some("owner hint".into()),
            local: Some("local hint".into()),
            on_gateway: true,
        };
        let line =
            print_undo_rollback_hint(&source, &RealTurns, "s", &history(), 1, "/tmp", &no_summary)
                .unwrap();
        assert_eq!(line, "  owner hint");
    }

    #[test]
    fn empty_hint_text_prints_nothing() {
        let source = FakeSource {
            gateway: None,
            local: Some(String::new()),
            on_gateway: false,
        };
        assert_eq!(
            print_undo_rollback_hint(&source, &RealTurns, "s", &history(), 1, "/tmp", &no_summary),
            None
        );
    }
}
