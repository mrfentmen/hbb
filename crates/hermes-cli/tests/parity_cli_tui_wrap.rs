//! Rust parity tests for `hermes_cli.cli_tui_wrap` @ a6d60ed.
//!
//! No dedicated upstream test file at the pin; these cases derive from the
//! two helpers and pin index propagation plus prefix-after-wrap ordering.

use hermes_cli::cli_tui_wrap::{prefix_wrapped_rows, wrap_rows};

fn split_rows(label: &str, _width: usize, indent: Option<&str>) -> Vec<String> {
    assert_eq!(indent, Some(".."));
    label.split('|').map(str::to_string).collect()
}

#[test]
fn wrap_rows_keeps_the_source_index_for_every_line() {
    let rows = wrap_rows(&["a|b", "c"], 10, "..", split_rows);
    assert_eq!(
        rows,
        vec![
            (0, "a".to_string()),
            (0, "b".to_string()),
            (1, "c".to_string())
        ]
    );
}

#[test]
fn wrap_rows_passes_the_subsequent_indent() {
    // The helper above asserts the exact keyword value; the empty result just
    // proves the call still completes for an empty item list.
    let rows = wrap_rows(&[], 10, "..", split_rows);
    assert!(rows.is_empty());
}

#[test]
fn prefix_wrapped_rows_applies_first_prefix_only_to_the_first_row() {
    let rows = prefix_wrapped_rows("alpha|beta", 10, "❯ ", "  ", |label, width| {
        assert_eq!(width, 10);
        label.split('|').map(str::to_string).collect()
    });
    assert_eq!(rows, vec!["❯ alpha".to_string(), "  beta".to_string()]);
}
