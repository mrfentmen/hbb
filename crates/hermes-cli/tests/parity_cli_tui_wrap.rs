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
    }
    rows
}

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
        ]
    );
}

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
}
