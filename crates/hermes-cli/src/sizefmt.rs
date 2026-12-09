//! Small shared size-formatting helpers for CLI/agent output.
//!
//! PARITY: `hermes_cli/sizefmt.py` @ a6d60ed (whole module).
//! Sibling of `hermes_cli.timefmt`: a tiny purpose-named module lightweight
//! consumers can import without the CLI surface.

/// Byte-size input accepted by [`format_bytes`].
///
/// Upstream accepts numbers and numeric strings (`float(n)`), and renders
/// `"?"` for `None`/unparseable input so display call sites never raise.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BytesInput<'a> {
    /// Numeric input (`None` in upstream renders as `"?"` via [`BytesInput::None`]).
    Number(f64),
    /// Text input, parsed like Python `float(...)` (numeric strings accepted).
    Text(&'a str),
    /// `None`/unparseable sentinel.
    None,
}

/// Format a byte count as e.g. `1.2 MB`.
///
/// PARITY: `format_bytes` (upstream lines 9-20). Below 1024 the integer byte
/// count renders (`int(size)`); KB/MB/GB render one decimal; the tail tier
/// is always TB (the deliberate change vs the old per-module copies that
/// rendered 1 TiB as `1024.0 GB`).
pub fn format_bytes(n: BytesInput<'_>) -> String {
    let size = match n {
        BytesInput::Number(v) => v,
        BytesInput::Text(s) => match parse_python_float(s) {
            Some(v) => v,
            None => return "?".to_string(),
        },
        BytesInput::None => return "?".to_string(),
    };
    if size < 1024.0 {
        return format!("{} B", size as i64);
    }
    let mut size = size;
    for unit in ["KB", "MB", "GB"] {
        size /= 1024.0;
        if size < 1024.0 {
            return format!("{size:.1} {unit}");
        }
    }
    format!("{:.1} TB", size / 1024.0)
}

/// Python `float(str)` subset: optional sign, decimal digits with optional
/// fraction/exponent, surrounding whitespace. `inf`/`nan` spellings parse in
/// Python; callers only feed counts, so reject non-finite text here.
fn parse_python_float(s: &str) -> Option<f64> {
    let t = s.trim();
    if t.is_empty() {
        return None;
    }
    let v: f64 = t.parse().ok()?;
    if v.is_finite() {
        Some(v)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tiers_match_upstream_parametrize() {
        // PARITY: tests/hermes_cli/test_sizefmt.py::test_format_bytes_tiers
        let cases: &[(f64, &str)] = &[
            (0.0, "0 B"),
            (1.0, "1 B"),
            (512.0, "512 B"),
            (1023.0, "1023 B"),
            (1024.0, "1.0 KB"),
            (1536.0, "1.5 KB"),
            (1024.0 * 1024.0, "1.0 MB"),
            (1_234_567.0, "1.2 MB"),
            (1024.0 * 1024.0 * 1024.0, "1.0 GB"),
            (1024.0 * 1024.0 * 1024.0 * 1024.0, "1.0 TB"),
            (2.0 * 1024.0 * 1024.0 * 1024.0 * 1024.0, "2.0 TB"),
        ];
        for (n, expected) in cases {
            assert_eq!(format_bytes(BytesInput::Number(*n)), *expected, "n={n}");
        }
    }

    #[test]
    fn tb_tier_not_gb_overflow() {
        let out = format_bytes(BytesInput::Number(1024.0 * 1024.0 * 1024.0 * 1024.0));
        assert!(out.contains("TB"), "got {out}");
        assert!(!out.contains("1024"), "got {out}");
    }

    #[test]
    fn never_raises_on_garbage() {
        assert_eq!(format_bytes(BytesInput::None), "?");
        assert_eq!(format_bytes(BytesInput::Text("garbage")), "?");
        assert_eq!(format_bytes(BytesInput::Text("2048")), "2.0 KB");
    }
}
