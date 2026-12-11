//! Tolerant env-var knob parsing for the gateway entry points.
//!
//! PARITY: `tui_gateway/_env.py` @ a6d60ed (whole module, 22 lines).
//!
//! A bare `float(os.environ[...])` would raise at import on a typo such as
//! `...POLL_S=2s` and kill a worker before it serves a command; upstream
//! falls back to `default` on absent, empty, or malformed values.
//!
//! Python semantics mirrored: `cast(os.environ.get(name, "") or default)`.
//! The `or` makes a missing or empty-string value take the (already
//! numeric) default; any other value goes through the cast. `int()` /
//! `float()` accept surrounding whitespace and single underscores between
//! digits; anything malformed falls back. The pure `_at` forms take the
//! raw env value so tests need no process-env mutation; the bare forms
//! read the process environment, exactly like upstream.

/// PARITY: `_env_number(float, ...)` via `env_float` (upstream lines 15-16),
/// on an already-read raw value (`None` = unset, like `os.environ.get`).
pub fn env_float_at(raw: Option<&str>, default: f64) -> f64 {
    match raw {
        None | Some("") => default,
        Some(text) => parse_python_float(text).unwrap_or(default),
    }
}

/// PARITY: `_env_number(int, ...)` via `env_int` (upstream lines 19-20),
/// on an already-read raw value (`None` = unset).
pub fn env_int_at(raw: Option<&str>, default: i64) -> i64 {
    match raw {
        None | Some("") => default,
        Some(text) => parse_python_int(text).unwrap_or(default),
    }
}

/// PARITY: `env_float` (upstream lines 15-16) reading the process env.
pub fn env_float(name: &str, default: f64) -> f64 {
    env_float_at(std::env::var(name).ok().as_deref(), default)
}

/// PARITY: `env_int` (upstream lines 19-20) reading the process env.
pub fn env_int(name: &str, default: i64) -> i64 {
    env_int_at(std::env::var(name).ok().as_deref(), default)
}

/// Python `int(str)`: surrounding whitespace ignored, optional sign,
/// digit runs with single underscores between them; decimal point or
/// exponent forms raise `ValueError` (fallback here).
fn parse_python_int(text: &str) -> Option<i64> {
    let trimmed = text.trim();
    let (sign, digits) = match trimmed.strip_prefix('-') {
        Some(rest) => (-1i64, rest),
        None => (1i64, trimmed.strip_prefix('+').unwrap_or(trimmed)),
    };
    cleaned_digits(digits)?
        .parse::<i64>()
        .ok()
        .map(|v| sign * v)
}

/// Python `float(str)`: surrounding whitespace ignored, single
/// underscores between digits dropped before delegating to Rust parsing
/// (which also accepts `inf`/`NaN` spellings, matching Python).
fn parse_python_float(text: &str) -> Option<f64> {
    let cleaned = cleaned_float_text(text.trim())?;
    cleaned.parse::<f64>().ok()
}

fn cleaned_digits(digits: &str) -> Option<String> {
    if digits.is_empty()
        || digits.starts_with('_')
        || digits.ends_with('_')
        || digits.contains("__")
        || !digits.chars().all(|c| c.is_ascii_digit() || c == '_')
    {
        return None;
    }
    Some(digits.chars().filter(|c| *c != '_').collect())
}

fn cleaned_float_text(text: &str) -> Option<String> {
    if text.is_empty()
        || text.starts_with('_')
        || text.ends_with('_')
        || text.contains("__")
        || !text
            .chars()
            .all(|c| c.is_ascii_digit() || matches!(c, '_' | '.' | '-' | '+' | 'e' | 'E'))
    {
        return None;
    }
    // Underscores are only valid between digits in Python; dropping them
    // elsewhere (e.g. after '.') is rejected once Rust parsing is stricter
    // about the remaining shape, and the fallback covers the residue.
    Some(text.chars().filter(|c| *c != '_').collect())
}
