//! Row-wrapping helpers for the classic CLI's prompt panels.
//!
//! PARITY: `hermes_cli/cli_tui_wrap.py` @ a6d60ed (`_wrap_rows`,
//! `_prefix_wrapped_rows`). PORT SEAM: the caller's Python `wrap(...)`
//! callable is a Rust closure; it receives `subsequent_indent` as an
//! `Option<&str>` (`None` for the prefix helper, which passes no keyword).

/// `(index, wrapped_line)` pairs so selected styling can be re-applied per
/// row.
pub fn wrap_rows<F>(
    items: &[&str],
    width: usize,
    indent: &str,
    mut wrap: F,
) -> Vec<(usize, String)>
where
    F: FnMut(&str, usize, Option<&str>) -> Vec<String>,
{
    items
        .iter()
        .enumerate()
        .flat_map(|(i, label)| {
            wrap(label, width, Some(indent))
                .into_iter()
                .map(move |line| (i, line))
        })
        .collect()
}

/// Wrap `label`, then prefix the rows with `first_prefix` / `indent`.
///
/// The prefix is applied after wrapping on purpose: folding it into the
/// label charges those columns against the label's own width budget.
pub fn prefix_wrapped_rows<F>(
    label: &str,
    width: usize,
    first_prefix: &str,
    indent: &str,
    mut wrap: F,
) -> Vec<String>
where
    F: FnMut(&str, usize) -> Vec<String>,
{
    wrap(label, width)
        .into_iter()
        .enumerate()
        .map(|(i, row)| {
            let prefix = if i == 0 { first_prefix } else { indent };
            format!("{prefix}{row}")
        })
        .collect()
}
