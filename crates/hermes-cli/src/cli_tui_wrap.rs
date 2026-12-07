<<<<<<< HEAD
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
=======
//! Row-wrapping helpers for prompt_toolkit-style CLI panels.
//!
//! PARITY: hermes_cli/cli_tui_wrap.py @ a6d60ed (`_wrap_rows`,
//! `_prefix_wrapped_rows`).
//! PORT SEAM: the injected `wrap` callable keeps its upstream shape — a
//! function of `(label, width)` or `(label, width, subsequent_indent)`.

/// `(index, wrapped_line)` pairs so selection styling can be reapplied per row.
pub fn wrap_rows<F>(wrap: F, items: &[&str], width: usize, indent: &str) -> Vec<(usize, String)>
>>>>>>> 654ff1c5 (port(cli): key notices, tui wrap and gateway timeouts at a6d60ed)
where
    F: Fn(&str, usize, &str) -> Vec<String>,
{
    items
        .iter()
        .enumerate()
<<<<<<< HEAD
        .flat_map(|(i, label)| wrap(label, width, indent).into_iter().map(move |w| (i, w)))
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
=======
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
>>>>>>> 654ff1c5 (port(cli): key notices, tui wrap and gateway timeouts at a6d60ed)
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
<<<<<<< HEAD
        .map(|(i, row)| {
            if i == 0 {
                format!("{first_prefix}{row}")
            } else {
                format!("{indent}{row}")
            }
        })
=======
        .map(|(index, row)| format!("{}{row}", if index == 0 { first_prefix } else { indent }))
>>>>>>> 654ff1c5 (port(cli): key notices, tui wrap and gateway timeouts at a6d60ed)
        .collect()
}
