//! Small shared size-formatting helper for CLI/agent output.
//!
//! PARITY: `hermes_cli/sizefmt.py` @ a6d60ed (whole module; sibling of
//! `hermes_cli.timefmt`). Consolidates six near-identical formatters
//! (backup, checkpoints, doctor, update_cmd, context_references,
//! curator_backup); the TB tier is a deliberate change vs the old copies,
//! which topped out at GB and rendered 1 TiB as `1024.0 GB`.

/// Untyped size input, mirroring Python `float(n)` coercion at display
/// call sites: numbers and numeric strings parse, everything else renders
/// as `"?"` and never raises (upstream `test_sizefmt.py` contract).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SizeInput<'a> {
    /// `None` upstream.
    Empty,
    /// Numbers upstream.
    Number(f64),
    /// Numeric strings upstream (`float("2048")`).
    Text(&'a str),
}

impl SizeInput<'_> {
    fn coerce(self) -> Option<f64> {
        match self {
            SizeInput::Empty => None,
            SizeInput::Number(n) => Some(n),
            SizeInput::Text(s) => s.trim().parse::<f64>().ok(),
        }
    }
}

impl From<f64> for SizeInput<'_> {
    fn from(n: f64) -> Self {
        SizeInput::Number(n)
    }
}

impl From<i64> for SizeInput<'_> {
    fn from(n: i64) -> Self {
        SizeInput::Number(n as f64)
    }
}

impl<'a> From<&'a str> for SizeInput<'a> {
    fn from(s: &'a str) -> Self {
        SizeInput::Text(s)
    }
}

/// Format a byte count (e.g. `1234567 -> "1.2 MB"`).
///
/// PARITY: `format_bytes` (upstream `sizefmt.py` lines 4-15). Integer
/// bytes below 1024, one decimal above; B/KB/MB/GB/TB tiers. Returns
/// `"?"` for `None` or unparseable input so display call sites never
/// raise. Negative values fall into the first tier (`int(size)`),
/// matching Python.
pub fn format_bytes<'a>(n: impl Into<SizeInput<'a>>) -> String {
    let Some(mut size) = n.into().coerce() else {
        return "?".to_string();
    };
    if size < 1024.0 {
        return format!("{} B", size as i64);
    }
    for unit in ["KB", "MB", "GB"] {
        size /= 1024.0;
        if size < 1024.0 {
            return format!("{size:.1} {unit}");
        }
    }
    format!("{:.1} TB", size / 1024.0)
}
