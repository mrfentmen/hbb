//! Rust parity for `tests/cron/test_scheduler_turn_verdict.py` at pin `a6d60ed`.
//! A cron run whose every tool call was refused is booked as a failure.

use hermes_cron::scheduler_turn_verdict::{
    cron_failure_marker_error, refused_turn_error, TurnToolTally, CRON_FAILURE_MARKER,
    DEFAULT_FAILURE_EVIDENCE, REFUSED_TURN_ERROR,
};

fn refused(names: &[&str]) -> TurnToolTally {
    TurnToolTally {
        tool_calls_attempted: Some(names.len() as i64),
        tool_calls_refused: Some(names.len() as i64),
        tool_calls_refused_names: names.iter().map(|name| (*name).to_owned()).collect(),
    }
}

fn partial(attempted: i64, refused_count: i64) -> TurnToolTally {
    TurnToolTally {
        tool_calls_attempted: Some(attempted),
        tool_calls_refused: Some(refused_count),
        tool_calls_refused_names: Vec::new(),
    }
}

#[test]
fn only_an_all_refused_turn_fails_the_run() {
    // Upstream parametrization: nine (tally, answer, refused) cases, in order.
    // The first three model a blocked tool, a denied terminal envelope and a
    // guard-blocked terminal result — all export attempted == refused.
    let cases: Vec<(TurnToolTally, &str, bool)> = vec![
        (refused(&["terminal"]), "done", true),
        (refused(&["terminal"]), "done", true),
        (refused(&["terminal"]), "done", true),
        // Cached result: attempted but not refused.
        (partial(1, 0), "done", false),
        // One refusal plus one success.
        (partial(2, 1), "done", false),
        // Terminal exit code 1 with no error is not a refusal.
        (partial(1, 0), "done", false),
        // kanban_block's blocked status with ok=True is not a refusal.
        (partial(1, 0), "done", false),
        // An agent-declared failure wins over the refusal verdict.
        (
            refused(&["terminal"]),
            "[CRON_FAILURE]\nchild failed",
            false,
        ),
        // No outcomes: the tally is not exported, so both counts are absent.
        (TurnToolTally::default(), "hello", false),
    ];
    for (result, answer, fails) in cases {
        let expected = fails.then(|| REFUSED_TURN_ERROR.to_owned());
        assert_eq!(
            refused_turn_error(&result, Some(answer)),
            expected,
            "{answer}"
        );
    }
}

#[test]
fn marker_error_uses_only_exact_standalone_first_line() {
    assert_eq!(CRON_FAILURE_MARKER, "[CRON_FAILURE]");
    assert_eq!(cron_failure_marker_error(None), None);
    assert_eq!(cron_failure_marker_error(Some("")), None);
    assert_eq!(
        cron_failure_marker_error(Some("[CRON_FAILURE]\nchild failed")),
        Some("child failed".to_owned())
    );
    assert_eq!(
        cron_failure_marker_error(Some(CRON_FAILURE_MARKER)),
        Some(DEFAULT_FAILURE_EVIDENCE.to_owned())
    );
    // Trailing whitespace on the marker line is ignored; evidence is trimmed.
    assert_eq!(
        cron_failure_marker_error(Some("[CRON_FAILURE]   \t\n\n evidence \n")),
        Some("evidence".to_owned())
    );
    // CR, CRLF and other Python splitlines boundaries are all line breaks.
    assert_eq!(
        cron_failure_marker_error(Some("[CRON_FAILURE]\r\nchild failed")),
        Some("child failed".to_owned())
    );
    assert_eq!(
        cron_failure_marker_error(Some("[CRON_FAILURE]\rchild failed")),
        Some("child failed".to_owned())
    );
    // Internal newlines in the evidence survive; outer whitespace does not.
    assert_eq!(
        cron_failure_marker_error(Some("[CRON_FAILURE]\n first \n second \n")),
        Some("first \n second".to_owned())
    );
    for quoted in [
        "The child documentation says [CRON_FAILURE], but this run recovered.",
        "[CRON_FAILURE] extra",
        " [CRON_FAILURE]\nchild",
        "[cron_failure]\nchild",
    ] {
        assert_eq!(cron_failure_marker_error(Some(quoted)), None, "{quoted}");
    }
}

#[test]
fn quoted_marker_does_not_hide_an_all_refused_verdict() {
    let all_refused = refused(&["terminal"]);
    assert_eq!(
        refused_turn_error(
            &all_refused,
            Some("The child documentation says [CRON_FAILURE], but this run recovered.")
        ),
        Some(REFUSED_TURN_ERROR.to_owned())
    );
    // Missing/zero/negative attempts never fail the turn.
    assert_eq!(refused_turn_error(&partial(0, 0), Some("done")), None);
    assert_eq!(refused_turn_error(&partial(-1, -1), Some("done")), None);
    assert_eq!(
        refused_turn_error(
            &TurnToolTally {
                tool_calls_attempted: Some(1),
                tool_calls_refused: None,
                tool_calls_refused_names: Vec::new(),
            },
            Some("done")
        ),
        None
    );
}
