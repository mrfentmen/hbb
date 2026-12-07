<<<<<<< HEAD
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
=======
//! Rust parity tests for `hermes_cli.cli_tui_wrap` @ a6d60ed.
//!
//! // PARITY: hermes_cli/cli_tui_wrap.py @ a6d60ed
//!
//! The upstream `wrap` callable is injected; tests supply a deterministic
//! word wrapper the way upstream tests would patch it.

use hermes_cli::{prefix_wrapped_rows, wrap_rows};

fn wrap(label: &str, width: usize, subsequent_indent: &str) -> Vec<String> {
    let mut rows = Vec::new();
    let mut current = String::new();
    for word in label.split_whitespace() {
        if !current.is_empty() && current.len() + 1 + word.len() > width {
            rows.push(current);
            current = format!("{subsequent_indent}{word}");
        } else if current.is_empty() {
            current = word.to_string();
        } else {
            current.push(' ');
            current.push_str(word);
        }
    }
    if !current.is_empty() {
        rows.push(current);
>>>>>>> 654ff1c5 (port(cli): key notices, tui wrap and gateway timeouts at a6d60ed)
    }
    rows
}

<<<<<<< HEAD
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
=======
// TIER: unit — row pairs keep the source index so selection styling can be reapplied.
#[test]
fn unit_wrap_rows_keeps_indices() {
    let rows = wrap_rows(
        |label, width, indent| wrap(label, width, indent),
        &["aa bb", "cc"],
        2,
        "  ",
    );
    assert_eq!(
        rows,
        vec![
            (0, "aa".to_string()),
            (0, "  bb".to_string()),
            (1, "cc".to_string()),
>>>>>>> 654ff1c5 (port(cli): key notices, tui wrap and gateway timeouts at a6d60ed)
        ]
    );
}

<<<<<<< HEAD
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
=======
// TIER: unit — prefixes are applied after wrapping: first row gets the cursor,
// later rows get the alignment indent, and the cursor never strands alone.
#[test]
fn unit_prefix_after_wrapping() {
    let rows = prefix_wrapped_rows(
        |label, width| wrap(label, width, ""),
        "aa bb cc",
        2,
        "❯ ",
        "  ",
    );
    assert_eq!(rows, vec!["❯ aa", "  bb", "  cc"]);
}

// TIER: unit — a label that fits stays a single prefixed row.
#[test]
fn unit_short_label_single_row() {
    let rows = prefix_wrapped_rows(
        |label, width| wrap(label, width, ""),
        "ok",
        20,
        "❯ ",
        "  ",
    );
    assert_eq!(rows, vec!["❯ ok"]);
>>>>>>> 654ff1c5 (port(cli): key notices, tui wrap and gateway timeouts at a6d60ed)
}
