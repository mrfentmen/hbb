//! Quote-aware pipeline/sequence splitting for command classifiers.
//!
//! PARITY: `agent/redact_command_segments.py` @ a6d60ed (whole module).
//! Original Hermes Agent copyright Nous Research; MIT. Splits only on
//! unquoted `|`, `;` and `&`, so a quoted `awk`/`grep` program stays one
//! segment. Backslash is not an escape, so Windows paths such as
//! `C:\Users\...` stay intact.

/// Pipeline/sequence segments of `command`, split only on unquoted `|`, `;`
/// and `&`. Empty segments are dropped; kept segments are trimmed.
///
/// PARITY: `_command_segments` (upstream lines 4-31).
pub fn command_segments(command: &str) -> Vec<String> {
    let mut segments = Vec::new();
    let mut buf = String::new();
    let mut quote: Option<char> = None;

    for ch in command.chars() {
        if let Some(q) = quote {
            buf.push(ch);
            if ch == q {
                quote = None;
            }
            continue;
        }
        if ch == '\'' || ch == '"' {
            quote = Some(ch);
            buf.push(ch);
            continue;
        }
        if matches!(ch, '|' | ';' | '&') {
            let seg = buf.trim();
            if !seg.is_empty() {
                segments.push(seg.to_string());
            }
            buf.clear();
            continue;
        }
        buf.push(ch);
    }

    let seg = buf.trim();
    if !seg.is_empty() {
        segments.push(seg.to_string());
    }
    segments
}
