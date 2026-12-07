//! Small shared size-formatting helper for CLI/agent output.
//!
//! PARITY: hermes_cli/sizefmt.py @ a6d60ed (`format_bytes`).
//! PORT SEAM: upstream accepts any object; Rust takes `Option<&str>`, where
//! `None` is the "?" case and numeric strings are parsed like Python floats.

/// `1234567 -> "1.2 MB"` (B/KB/MB/GB/TB; integer bytes, one decimal above).
/// Returns `"?"` for a missing or unparseable value.
pub fn format_bytes(value: Option<&str>) -> String {
    let Some(raw) = value else {
        return "?".to_string();
    };
    let Ok(mut size) = raw.trim().parse::<f64>() else {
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
