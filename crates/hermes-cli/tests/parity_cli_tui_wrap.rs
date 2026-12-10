//! Parity tests for `hermes_cli.cli_tui_wrap`.
//!
//! No upstream test module exists for this file (checked @ a6d60ed);
//! these assert the documented contract with a fixed chunking wrapper
//! standing in for `textwrap.wrap`. The load-bearing parity point is
//! prefix-after-wrap: with a width budget of 10 and a 2-char prefix, a
//! 10-char label must stay on one row (prefix not charged to width).

use hermes_cli::cli_tui_wrap::{prefix_wrapped_rows, wrap_rows};

/// Chunk `text` into pieces of at most `width` chars; `indent` is
/// prepended to continuation rows like `textwrap` subsequent_indent.
fn chunk_wrap(text: &str, width: usize, subsequent_indent: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    if chars.is_empty() {
        return vec![String::new()];
    }
    let mut rows = Vec::new();
    let mut start = 0;
    while start < chars.len() {
        let end = (start + width).min(chars.len());
        let piece: String = chars[start..end].iter().collect();
        if rows.is_empty() {
            rows.push(piece);
        } else {
            rows.push(format!("{subsequent_indent}{piece}"));
        }
        start = end;
    }
    rows
}

#[test]
fn wrap_rows_pairs_each_wrapped_line_with_item_index() {
    let items = vec!["abcdefgh".to_string(), "xy".to_string()];
    let rows = wrap_rows(chunk_wrap, &items, 4, "--");
    assert_eq!(
        rows,
        vec![
            (0, "abcd".to_string()),
            (0, "--efgh".to_string()),
            (1, "xy".to_string()),
        ]
    );
}

#[test]
fn prefix_applied_after_wrap_not_charged_to_width() {
    // Parity point: label exactly fills width 10; prefix must not push
    // it onto two rows.
    let rows = prefix_wrapped_rows(
        |text: &str, width: usize| chunk_wrap(text, width, ""),
        "0123456789",
        10,
        "❯ ",
        "  ",
    );
    assert_eq!(rows, vec!["❯ 0123456789".to_string()]);
}

#[test]
fn prefix_wrapped_rows_uses_first_prefix_then_indent() {
    let rows = prefix_wrapped_rows(
        |text: &str, width: usize| chunk_wrap(text, width, ""),
        "abcdefghij",
        4,
        "> ",
        "  ",
    );
    assert_eq!(
        rows,
        vec![
            "> abcd".to_string(),
            "  efgh".to_string(),
            "  ij".to_string()
        ]
    );
}
