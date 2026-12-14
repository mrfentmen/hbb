//! Parity oracles for `bots/dm_outcome.py` @ a6d60ed, reached via the
//! `tools/bot_mode_dm_outcome.py` shim.
//! Upstream oracle: `tests/tools/test_bot_mode_dm_outcomes.py:92-101`
//! (`test_every_dead_request_reads_as_never_answered_with_its_reason`).

use hermes_tools::bot_mode_dm_outcome::{combined_summary, outcome_line, DmOutcomeEntry};

fn entry(
    status: &str,
    reply: Option<&str>,
    error: Option<&str>,
    detail: Option<&str>,
    target_state: Option<&str>,
    to: Option<&str>,
) -> DmOutcomeEntry {
    DmOutcomeEntry {
        status: if status.is_empty() {
            None
        } else {
            Some(status.to_string())
        },
        reply: reply.map(str::to_string),
        error: error.map(str::to_string),
        detail: detail.map(str::to_string),
        target_state: target_state.map(str::to_string),
        to: to.map(str::to_string),
    }
}

#[test]
fn settled_with_reply_answers() {
    let e = entry("settled", Some("x"), None, None, None, None);
    assert_eq!(outcome_line("@beta", &e), "@beta answered.");
}

#[test]
fn settled_without_reply_names_silent_turn() {
    for reply in [None, Some("")] {
        let e = entry("settled", reply, None, None, None, None);
        assert_eq!(
            outcome_line("@beta", &e),
            "@beta finished its turn without replying."
        );
    }
}

#[test]
fn cancelled_names_cancellation() {
    let e = entry("cancelled", None, None, None, None, None);
    assert_eq!(
        outcome_line("@beta", &e),
        "@beta never answered: the request was cancelled."
    );
}

#[test]
fn pending_states_tell_user_not_to_resend() {
    for state in ["unreachable", "working", "mystery"] {
        let e = entry("claimed", None, None, None, Some(state), None);
        let line = outcome_line("@beta", &e);
        assert!(
            line.starts_with("@beta never answered within the wait: "),
            "unexpected: {line}"
        );
        assert!(line.contains("tell your user, do not resend."), "{line}");
    }
    let e = entry("claimed", None, None, None, Some("unreachable"), None);
    assert!(
        outcome_line("@beta", &e)
            .starts_with("@beta never answered within the wait: its gateway is not reachable."),
    );
}

#[test]
fn ambiguous_says_unknown_and_no_resend() {
    let e = entry("ambiguous", None, Some("outcome unknown"), None, None, None);
    let line = outcome_line("@gamma", &e);
    assert!(line.contains("whether it received the request is unknown (outcome unknown)"), "{line}");
    assert!(line.contains("do not resend"), "{line}");
}

#[test]
fn not_sent_failure_may_resend() {
    let e = entry(
        "failed",
        None,
        Some("x — the message was NOT sent"),
        None,
        None,
        None,
    );
    assert!(outcome_line("@gamma", &e).ends_with("you may resend."));
}

#[test]
fn ordinary_failure_warns_against_blind_resend() {
    let e = entry("failed", None, Some("boom."), None, None, None);
    assert_eq!(
        outcome_line("@gamma", &e),
        "@gamma never answered: boom. Do not resend blindly."
    );
}

#[test]
fn empty_reason_defaults_to_delivery_failed() {
    let e = entry("failed", None, None, None, None, None);
    assert_eq!(
        outcome_line("@gamma", &e),
        "@gamma never answered: the delivery failed. Do not resend blindly."
    );
}

#[test]
fn error_beats_detail_and_dots_strip() {
    let e = entry("failed", None, Some(""), Some("No outcome..."), None, None);
    assert!(outcome_line("@g", &e).contains("No outcome."));
}

#[test]
fn combined_summary_answers_first() {
    let pending = entry("pending", None, None, Some("No outcome"), None, Some("@gamma"));
    let answered = entry("settled", Some("y"), None, None, None, Some("@beta"));
    let summary = combined_summary(&[pending, answered]);
    assert!(summary.starts_with("@beta answered. @gamma never answered within the wait"), "{summary}");
}

#[test]
fn combined_summary_defaults_missing_recipient() {
    let e = entry("settled", Some("y"), None, None, None, None);
    assert!(combined_summary(std::slice::from_ref(&e)).starts_with("a teammate answered."));
}
