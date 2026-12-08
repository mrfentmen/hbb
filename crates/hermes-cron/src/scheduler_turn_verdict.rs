//! Turn-level failure evidence shared by cron execution and receipt recovery.
//! Port of `cron/scheduler_turn_verdict.py` at pin `a6d60ed`.

/// `CRON_FAILURE_MARKER` — exact standalone first line that declares failure.
pub const CRON_FAILURE_MARKER: &str = "[CRON_FAILURE]";

/// Evidence used when the marker line carries no text after it.
pub const DEFAULT_FAILURE_EVIDENCE: &str = "Cron agent reported failure.";

/// Verdict returned when every attempted tool call was refused.
pub const REFUSED_TURN_ERROR: &str = "Every tool call in this run was refused before it ran \
(by a plugin, guardrail, scope, terminal guard or approval policy); no work was done.";

/// The tool tally exported by the agent turn (`tool_calls_attempted`,
/// `tool_calls_refused`, `tool_calls_refused_names`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TurnToolTally {
    pub tool_calls_attempted: Option<i64>,
    pub tool_calls_refused: Option<i64>,
    pub tool_calls_refused_names: Vec<String>,
}

/// Python-compatible `str.splitlines()` over the line boundaries the verdict
/// recognizes; a trailing break does not add an empty line.
fn splitlines(text: &str) -> Vec<&str> {
    fn is_break(ch: char) -> bool {
        matches!(
            ch,
            '\n' | '\r'
                | '\u{000B}'
                | '\u{000C}'
                | '\u{001C}'
                | '\u{001D}'
                | '\u{001E}'
                | '\u{0085}'
                | '\u{2028}'
                | '\u{2029}'
        )
    }

    let mut lines = Vec::new();
    let mut start = 0;
    let mut chars = text.char_indices().peekable();
    while let Some((idx, ch)) = chars.next() {
        if is_break(ch) {
            lines.push(&text[start..idx]);
            start = idx + ch.len_utf8();
            if ch == '\r' && chars.peek().is_some_and(|(_, next)| *next == '\n') {
                let (lf_idx, lf) = chars.next().expect("peeked newline");
                start = lf_idx + lf.len_utf8();
            }
        }
    }
    if start < text.len() {
        lines.push(&text[start..]);
    }
    lines
}

/// `_cron_failure_marker_error`: only an exact, standalone first line
/// declares failure; the remaining lines are kept as trimmed evidence.
pub fn cron_failure_marker_error(text: Option<&str>) -> Option<String> {
    let lines = splitlines(text.unwrap_or(""));
    let first = lines.first()?;
    if first.trim_end() != CRON_FAILURE_MARKER {
        return None;
    }
    let evidence = lines[1..].join("\n");
    let evidence = evidence.trim();
    Some(if evidence.is_empty() {
        DEFAULT_FAILURE_EVIDENCE.to_owned()
    } else {
        evidence.to_owned()
    })
}

/// `refused_turn_error`: only positive refusals of every attempt declare a
/// failed turn. An agent-declared failure wins over this verdict.
pub fn refused_turn_error(result: &TurnToolTally, final_response: Option<&str>) -> Option<String> {
    if cron_failure_marker_error(final_response).is_some() {
        return None;
    }
    let (attempted, refused) = (result.tool_calls_attempted, result.tool_calls_refused);
    if attempted.is_none_or(|n| n <= 0) || refused != attempted {
        return None;
    }
    log::info!(
        "Cron turn refused tools: {:?}",
        result.tool_calls_refused_names
    );
    Some(REFUSED_TURN_ERROR.to_owned())
}
