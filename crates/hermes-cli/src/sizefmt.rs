//! Small shared size-formatting helpers for CLI/agent output.
//!
//! PARITY: `hermes_cli/sizefmt.py` @ a6d60ed (whole module).

use serde_json::Value;

/// `1234567 -> "1.2 MB"` (B/KB/MB/GB/TB; integer bytes, one decimal above).
/// Returns `"?"` for null or unparseable input so display call sites never
/// raise.
pub fn format_bytes(n: &Value) -> String {
    let size = match n {
        Value::Number(number) => number.as_f64(),
        Value::String(text) => text.trim().parse::<f64>().ok(),
        Value::Bool(true) => Some(1.0),
        Value::Bool(false) => Some(0.0),
        _ => None,
    };
    let Some(mut size) = size else {
        return "?".to_string();
    };
    // Python int() cannot represent NaN/infinity. Fail open like the other
    // unparseable values instead of rendering a bogus byte count.
    if !size.is_finite() {
        return "?".to_string();
    }
    if size < 1024.0 {
        return format!("{} B", size.trunc() as i64);
    }
    for unit in ["KB", "MB", "GB"] {
        size /= 1024.0;
        if size < 1024.0 {
            return format!("{size:.1} {unit}");
        }
    }
    format!("{:.1} TB", size / 1024.0)
}
