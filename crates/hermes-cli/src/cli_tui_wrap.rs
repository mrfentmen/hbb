//! Row-wrapping helpers for the classic CLI's prompt_toolkit panels
//! (moved from `cli_tui_mixin`).
//!
//! PARITY: `hermes_cli/cli_tui_wrap.py` @ a6d60ed (whole module).
//!
//! The upstream `wrap` callable is `textwrap.wrap` (or a prompt_toolkit
//! wrapper with the same shape): `wrap(text, width, subsequent_indent=…)`
//! returning wrapped lines. Callers pass such a closure here.

/// `(index, wrapped_line)` pairs so selected styling can be re-applied
/// per row.
///
/// PARITY: `_wrap_rows`. `wrap` takes `(text, width, subsequent_indent)`.
pub fn wrap_rows<F>(wrap: F, items: &[String], width: usize, indent: &str) -> Vec<(usize, String)>
where
    F: Fn(&str, usize, &str) -> Vec<String>,
{
    items
        .iter()
        .enumerate()
        .flat_map(|(i, label)| {
            wrap(label, width, indent)
                .into_iter()
                .map(move |w| (i, w))
        })
        .collect()
}

/// Wrap `label`, then prefix the rows with `first_prefix` / `indent`.
///
/// PARITY: `_prefix_wrapped_rows`. The prefix is applied *after* wrapping
/// on purpose. Folding it into the string handed to the wrapper charges
/// those columns against the label's own width budget — so a selected row
/// wraps one line early and strands the `❯` cursor on a row of its own —
/// and whitespace-trimming wrappers drop the leading indent entirely,
/// leaving long unselected labels flush against the panel border, out of
/// alignment with every other row.
///
/// `wrap` here is the two-argument form `wrap(text, width)`.
pub fn prefix_wrapped_rows<F>(
    wrap: F,
    label: &str,
    width: usize,
    first_prefix: &str,
    indent: &str,
) -> Vec<String>
where
    F: Fn(&str, usize) -> Vec<String>,
{
    wrap(label, width)
        .into_iter()
        .enumerate()
        .map(|(i, row)| {
            if i == 0 {
                format!("{first_prefix}{row}")
            } else {
                format!("{indent}{row}")
            }
        })
        .collect()
}
