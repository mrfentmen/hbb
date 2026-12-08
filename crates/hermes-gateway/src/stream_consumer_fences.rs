//! Code-fence helpers shared by the stream consumer and the gateway final send.
//!
//! PARITY: `gateway/stream_consumer_fences.py` @ a6d60ed (whole module, lines
//! 1-49). The two `re.sub` calls in `ensure_closed_code_fences` are expressed
//! as scans below so this stays a stdlib-only leaf crate.

/// PARITY: `escape_code_fences_for_display` (upstream lines 8-13). Escape
/// every ``` in reasoning text that will be wrapped in an outer ``` block.
pub fn escape_code_fences_for_display(text: &str) -> String {
    text.replace("```", "\\`\\`\\`")
}

/// PARITY: `open_code_fence_span` (upstream lines 16-24). `upto` is a
/// character offset, as in Python; the returned offsets are character offsets
/// too. The opener line is read from the whole text so a cut inside the
/// language tag still yields the full tag.
pub fn open_code_fence_span(text: &str, upto: usize) -> Option<(usize, usize)> {
    let head_end = text
        .char_indices()
        .nth(upto)
        .map(|(byte, _)| byte)
        .unwrap_or(text.len());
    let head = &text[..head_end];
    if head.matches("```").count() % 2 == 0 {
        return None;
    }

    let byte_start = head.rfind("```")?;
    let start = text[..byte_start].chars().count();
    let end = match text[byte_start..].find('\n') {
        Some(rel) => start + text[byte_start..byte_start + rel].chars().count(),
        None => text.chars().count(),
    };
    Some((start, end))
}

/// PARITY: `ensure_closed_code_fences` (upstream lines 27-49). Close orphaned
/// fences so truncation cannot render the rest of a message as one code span.
pub fn ensure_closed_code_fences(text: &str) -> String {
    if text.is_empty() {
        return String::new();
    }

    let mut result = if text.matches("```").count() % 2 == 1 {
        let mut closed = String::with_capacity(text.len() + 4);
        closed.push_str(text.trim_end_matches('\n'));
        closed.push_str("\n```");
        closed
    } else {
        text.to_string()
    };

    // re.sub(r"```.*?```", "", DOTALL), then re.sub(r"```[^`]*$", "", ...):
    // backticks inside complete regions must not affect the standalone count.
    let stripped = remove_complete_fences(&result);
    let without_fences = remove_trailing_open_fence(&stripped);
    if without_fences.matches('`').count() % 2 == 1 {
        result.push('`');
    }
    result
}

/// `re.sub(r"```.*?```", "", text, flags=DOTALL)` without the regex crate:
/// pair each opener with the nearest later closing fence, then resume after
/// that pair; an unpaired opener advances one character, as the regex engine
/// does.
fn remove_complete_fences(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut copy_from = 0;
    let mut search_from = 0;
    while let Some(rel) = text[search_from..].find("```") {
        let start = search_from + rel;
        match text[start + 3..].find("```") {
            Some(close_rel) => {
                let end = start + 3 + close_rel + 3;
                out.push_str(&text[copy_from..start]);
                copy_from = end;
                search_from = end;
            }
            None => search_from = start + 1,
        }
    }
    out.push_str(&text[copy_from..]);
    out
}

/// `re.sub(r"```[^`]*$", "", text)`: the leftmost opener whose tail holds no
/// backtick. The search advances one character at a time so overlapping runs
/// such as ```` are handled like the regex engine.
fn remove_trailing_open_fence(text: &str) -> &str {
    let mut search_from = 0;
    while let Some(rel) = text[search_from..].find("```") {
        let start = search_from + rel;
        if !text[start + 3..].contains('`') {
            return &text[..start];
        }
        search_from = start + 1;
    }
    text
}
