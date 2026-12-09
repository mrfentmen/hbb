//! Row-wrapping helpers for the classic CLI's prompt_toolkit panels.
//!
//! PARITY: `hermes_cli/cli_tui_wrap.py` @ a6d60ed (whole module).
//! The `wrap` callable is the caller's text wrapper (prompt_toolkit's
//! `wrap` upstream); these helpers own only the row bookkeeping.

/// `(index, wrapped_line)` pairs so selected styling can be re-applied
/// per row.
///
/// PARITY: `_wrap_rows` — every item wrapped at *width* with
/// *indent* as subsequent indent, item index preserved per row.
pub fn wrap_rows(
    wrap: &dyn Fn(&str, usize, &str) -> Vec<String>,
    items: &[String],
    width: usize,
    indent: &str,
) -> Vec<(usize, String)> {
    items
        .iter()
        .enumerate()
        .flat_map(|(index, label)| {
            wrap(label, width, indent)
                .into_iter()
                .map(move |line| (index, line))
        })
        .collect()
}

/// Wrap *label*, then prefix the rows with *first_prefix* / *indent*.
///
/// PARITY: `_prefix_wrapped_rows`. The prefix is applied *after*
/// wrapping on purpose: folding it into the string handed to the
/// wrapper charges those columns against the label's own width budget
/// — so a selected row wraps one line early and strands the `❯` cursor
/// on a row of its own — and whitespace-trimming wrappers drop the
/// leading indent entirely, leaving long unselected labels flush
/// against the panel border, out of alignment with every other row.
pub fn prefix_wrapped_rows(
    wrap: &dyn Fn(&str, usize) -> Vec<String>,
    label: &str,
    width: usize,
    first_prefix: &str,
    indent: &str,
) -> Vec<String> {
    wrap(label, width)
        .into_iter()
        .enumerate()
        .map(|(index, row)| {
            let prefix = if index == 0 { first_prefix } else { indent };
            format!("{prefix}{row}")
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chunk_wrap(label: &str, width: usize, indent: &str) -> Vec<String> {
        // Subsequent lines carry the wrapper's indent, as prompt_toolkit's does.
        let _ = indent;
        label
            .as_bytes()
            .chunks(width.max(1))
            .map(|chunk| String::from_utf8_lossy(chunk).into_owned())
            .collect()
    }

    #[test]
    fn wrap_rows_preserves_item_index_per_row() {
        let rows = wrap_rows(&chunk_wrap, &["abcd".into(), "xy".into()], 2, "  ");
        assert_eq!(
            rows,
            vec![
                (0, "ab".to_string()),
                (0, "cd".to_string()),
                (1, "xy".to_string()),
            ]
        );
        assert!(wrap_rows(&chunk_wrap, &[], 2, "").is_empty());
    }

    #[test]
    fn prefixes_apply_after_wrapping() {
        // Width 2 wraps "abcd" into two rows *before* any prefix is charged.
        let wrap = |label: &str, width: usize| chunk_wrap(label, width, "");
        let rows = prefix_wrapped_rows(&wrap, "abcd", 2, "❯ ", "  ");
        assert_eq!(rows, vec!["❯ ab".to_string(), "  cd".to_string()]);
        let single = prefix_wrapped_rows(&wrap, "ab", 2, "❯ ", "  ");
        assert_eq!(single, vec!["❯ ab".to_string()]);
    }
}
