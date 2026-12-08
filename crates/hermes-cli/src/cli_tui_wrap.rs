//! Row-wrapping helpers for prompt_toolkit-style CLI panels.
//!
//! PARITY: hermes_cli/cli_tui_wrap.py @ a6d60ed (`_wrap_rows`,
//! `_prefix_wrapped_rows`).
//! PORT SEAM: the injected `wrap` callable keeps its upstream shape — a
//! function of `(label, width)` or `(label, width, subsequent_indent)`.

/// `(index, wrapped_line)` pairs so selection styling can be reapplied per row.
pub fn wrap_rows<F>(wrap: F, items: &[&str], width: usize, indent: &str) -> Vec<(usize, String)>
where
    F: Fn(&str, usize, &str) -> Vec<String>,
{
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

/// Wrap `label`, then prefix rows with `first_prefix` / `indent`.
///
/// The prefix is applied after wrapping on purpose: folding it into the
/// string handed to the wrapper would charge those columns against the
/// label's width, strand the cursor on its own row, or let a trimming wrapper
/// drop the indent entirely.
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
        .map(|(index, row)| format!("{}{row}", if index == 0 { first_prefix } else { indent }))
        .collect()
}
