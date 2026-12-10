//! What any caller may read of a gateway's status: platform entries cut to
//! bounded values, and the exit reason as a code.
//!
//! PARITY: `gateway/status_report/public.py` @ a6d60ed (whole module, 52 LOC).
//!
//! One projection serves the two readers that get no more than that: an
//! unverified `/api/status` caller and the deployment a status report goes to.
//! An adapter's `error_message` is exception text (endpoint URLs, response
//! bodies, credential names), and any other key is adapter-chosen, so the
//! projection is an allowlist, never a denylist (#90700).
//!
//! Upstream borrows `normalize_updated_at` from `gateway.status`. Only its
//! string branch is reachable here (`public_platform_entry` calls it for
//! strings alone), so the numeric-epoch branch is intentionally not ported.

use serde_json::{json, Map, Value};

/// PARITY: `_PUBLIC_PLATFORM_STATES` (upstream lines 20-21).
const PUBLIC_PLATFORM_STATES: &[&str] = &[
    "connected",
    "connecting",
    "disabled",
    "disconnected",
    "fatal",
    "paused",
    "retrying",
    "running",
    "ok",
];

/// PARITY: `_PUBLIC_CODE_RE.fullmatch` — `[a-z][a-z0-9_]{0,63}` (line 24).
fn is_public_code(value: &str) -> bool {
    let mut chars = value.chars();
    match chars.next() {
        Some(first) if first.is_ascii_lowercase() => {}
        _ => return false,
    }
    let mut len = 1;
    for ch in chars {
        if len >= 64 || !(ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '_') {
            return false;
        }
        len += 1;
    }
    true
}

/// Allowlisted, value-validated view of one platform entry for an unverified
/// caller. PARITY: `public_platform_entry` (upstream lines 27-44).
pub fn public_platform_entry(value: &Value) -> Value {
    let Some(entry) = value.as_object() else {
        return Value::Object(Map::new());
    };
    let mut out = Map::new();

    // `state is not None` — an explicit JSON null is omitted, other wrong
    // shapes (including booleans) collapse to "unknown".
    if let Some(state) = entry.get("state") {
        if !state.is_null() {
            let bounded = match state.as_str() {
                Some(text) if PUBLIC_PLATFORM_STATES.contains(&text) => text,
                _ => "unknown",
            };
            out.insert("state".into(), json!(bounded));
        }
    }
    if let Some(code) = entry.get("error_code").and_then(Value::as_str) {
        if is_public_code(code) {
            out.insert("error_code".into(), json!(code));
        }
    }
    if let Some(attention) = entry.get("needs_attention").and_then(Value::as_bool) {
        out.insert("needs_attention".into(), json!(attention));
    }
    for key in ["retrying_since", "updated_at"] {
        if let Some(stamp) = entry
            .get(key)
            .and_then(Value::as_str)
            .and_then(normalize_updated_at)
        {
            out.insert(key.into(), json!(stamp));
        }
    }
    Value::Object(out)
}

/// *reason* when it is None or already a bounded code, else the code its free
/// text classifies as. PARITY: `public_exit_reason` (upstream lines 47-52).
pub fn public_exit_reason(reason: Option<&Value>, state: Option<&Value>) -> Value {
    match reason {
        None | Some(Value::Null) => Value::Null,
        Some(Value::String(code)) if is_public_code(code) => Value::String(code.clone()),
        Some(raw) => Value::String(classify_exit_reason(raw, state)),
    }
}

/// `str(value or "")` in Python: falsy values collapse to the empty string,
/// every other JSON shape gets its Python-like string form.
fn python_text(value: Option<&Value>) -> String {
    match value {
        None | Some(Value::Null) => String::new(),
        Some(Value::Bool(false)) => String::new(),
        Some(Value::String(text)) if text.is_empty() => String::new(),
        Some(Value::Number(number)) if number.as_f64() == Some(0.0) => String::new(),
        Some(Value::Array(items)) if items.is_empty() => String::new(),
        Some(Value::Object(fields)) if fields.is_empty() => String::new(),
        Some(Value::String(text)) => text.clone(),
        Some(other) => other.to_string(),
    }
}

fn lower_text(value: Option<&Value>) -> String {
    python_text(value).to_lowercase()
}

/// Ordered rules, first match wins. PARITY: `classify_gateway_error`
/// (`agent/monitoring/gateway_health.py` lines 68-70).
fn classify_gateway_error(raw: Option<&Value>) -> String {
    let text = lower_text(raw);
    let any = |needles: &[&str]| needles.iter().any(|needle| text.contains(needle));
    if any(&["auth", "token", "unauthorized", "forbidden", "401", "403"]) {
        return "auth_failed".to_string();
    }
    if text.contains("rate") && text.contains("limit") {
        return "rate_limited".to_string();
    }
    if any(&["timeout", "timed out"]) {
        return "timeout".to_string();
    }
    if any(&[
        "network",
        "connection",
        "dns",
        "socket",
        "connect call failed",
        "failed to connect",
        "cannot connect",
        "unreachable",
        "name resolution",
    ]) {
        return "network_error".to_string();
    }
    if any(&["config", "missing", "invalid"]) {
        return "invalid_config".to_string();
    }
    if text.contains("startup") {
        return "startup_failed".to_string();
    }
    if text.contains("fatal") {
        return "platform_fatal".to_string();
    }
    "unknown".to_string()
}

/// PARITY: `classify_exit_reason` with `restart_requested=False`
/// (`agent/monitoring/gateway_health.py` lines 73-88).
fn classify_exit_reason(raw: &Value, state: Option<&Value>) -> String {
    let state_name = lower_text(state);
    let text = lower_text(Some(raw));
    let classified = classify_gateway_error(Some(raw));
    if state_name == "startup_failed" {
        return if classified == "unknown" {
            "startup_failed".to_string()
        } else {
            classified
        };
    }
    if text.contains("signal") || text.contains("sigterm") || text.contains("sigint") {
        return "signal".to_string();
    }
    if state_name == "stopped" && (text.contains("shutdown") || text.contains("stop")) {
        return "planned_stop".to_string();
    }
    classified
}

fn parse_digits(digits: &str) -> Option<u32> {
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}

fn days_in_month(year: i32, month: u32) -> Option<u32> {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => Some(31),
        4 | 6 | 9 | 11 => Some(30),
        2 => {
            let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
            Some(if leap { 29 } else { 28 })
        }
        _ => None,
    }
}

/// Read either `YYYY-MM-DD` or basic `YYYYMMDD`; returns the byte offset just
/// past the date. PARITY: the date forms accepted by `datetime.fromisoformat`.
fn parse_date(raw: &str) -> Option<(usize, i32, u32, u32)> {
    let bytes = raw.as_bytes();
    if bytes.len() >= 10 && bytes[4] == b'-' && bytes[7] == b'-' {
        return Some((
            10,
            parse_digits(&raw[0..4])? as i32,
            parse_digits(&raw[5..7])?,
            parse_digits(&raw[8..10])?,
        ));
    }
    if bytes.len() >= 8 {
        return Some((
            8,
            parse_digits(&raw[0..4])? as i32,
            parse_digits(&raw[4..6])?,
            parse_digits(&raw[6..8])?,
        ));
    }
    None
}

/// Read `HH`, `HH:MM`, `HH:MM:SS[.fraction]` (or their basic forms) after the
/// optional date/time separator. Returns the offset of the timezone suffix.
fn parse_time(time: &str, basic: bool) -> Option<(u32, u32, u32, u32, usize)> {
    let bytes = time.as_bytes();
    let start = if basic && bytes.first().is_some_and(u8::is_ascii_digit) {
        0
    } else {
        1
    };
    if start >= bytes.len() {
        return None;
    }
    let mut pos = start;
    let hour = parse_digits(time.get(pos..pos + 2)?)?;
    if hour > 23 {
        return None;
    }
    pos += 2;

    let mut minute = 0;
    let mut second = 0;
    if pos < bytes.len() {
        let extended = bytes[pos] == b':';
        if extended {
            pos += 1;
        }
        let has_minutes =
            pos + 2 <= bytes.len() && bytes[pos..pos + 2].iter().all(u8::is_ascii_digit);
        if has_minutes {
            minute = parse_digits(&time[pos..pos + 2])?;
            if minute > 59 {
                return None;
            }
            pos += 2;
            let has_seconds = pos < bytes.len()
                && (bytes[pos] == b':' || (basic && bytes[pos].is_ascii_digit()))
                && pos + 2 <= bytes.len();
            if has_seconds {
                if bytes[pos] == b':' {
                    pos += 1;
                }
                if pos + 2 <= bytes.len() && bytes[pos..pos + 2].iter().all(u8::is_ascii_digit) {
                    second = parse_digits(&time[pos..pos + 2])?;
                    if second > 59 {
                        return None;
                    }
                    pos += 2;
                }
            }
        } else if extended {
            return None;
        }
    }
    if pos > start && bytes[pos - 1] == b':' {
        return None;
    }

    let mut micros = 0;
    if pos < bytes.len() && (bytes[pos] == b'.' || bytes[pos] == b',') {
        pos += 1;
        let frac_start = pos;
        while pos < bytes.len() && bytes[pos].is_ascii_digit() {
            pos += 1;
        }
        if pos == frac_start {
            return None;
        }
        let kept: String = time[frac_start..pos].chars().take(6).collect();
        micros = parse_digits(&kept)?;
        for _ in kept.len()..6 {
            micros *= 10;
        }
    }
    Some((hour, minute, second, micros, pos))
}

/// Parse `+HH`, `+HHMM` or `+HH:MM[:SS]` (`-` alike); empty means naive.
fn parse_offset(suffix: &str) -> Option<i32> {
    if suffix.is_empty() {
        return Some(0);
    }
    let bytes = suffix.as_bytes();
    let negative = match bytes[0] {
        b'+' => false,
        b'-' => true,
        _ => return None,
    };
    let body = &suffix[1..];
    let b = body.as_bytes();
    let (hh, mm, ss) = if b.len() == 2 && b.iter().all(u8::is_ascii_digit) {
        (parse_digits(body)?, 0, 0)
    } else if b.len() == 4 && b.iter().all(u8::is_ascii_digit) {
        (parse_digits(&body[0..2])?, parse_digits(&body[2..4])?, 0)
    } else if b.len() == 6 && b.iter().all(u8::is_ascii_digit) {
        (
            parse_digits(&body[0..2])?,
            parse_digits(&body[2..4])?,
            parse_digits(&body[4..6])?,
        )
    } else if b.len() == 5 && b[2] == b':' {
        (parse_digits(&body[0..2])?, parse_digits(&body[3..5])?, 0)
    } else if b.len() == 8 && b[2] == b':' && b[5] == b':' {
        (
            parse_digits(&body[0..2])?,
            parse_digits(&body[3..5])?,
            parse_digits(&body[6..8])?,
        )
    } else {
        return None;
    };
    if hh > 23 || mm > 59 || ss > 59 {
        return None;
    }
    let total = hh * 3600 + mm * 60 + ss;
    if total >= 24 * 3600 {
        return None;
    }
    Some(if negative { -(total as i32) } else { total as i32 })
}

/// Coerce a persisted string timestamp to the RFC3339 `string | null` that
/// `/api/status` promises. PARITY: `normalize_updated_at` string branch
/// (`gateway/status.py` lines 346-360).
///
/// shortcut: `fromisoformat` week dates and fractional timezone offsets are
/// not recognized; runtime writers emit extended RFC3339 — upgrade if a
/// writer starts producing those forms.
pub fn normalize_updated_at(value: &str) -> Option<String> {
    let trimmed = value.trim();
    let raw = match trimmed.strip_suffix('Z').or_else(|| trimmed.strip_suffix('z')) {
        Some(head) => format!("{head}+00:00"),
        None => trimmed.to_string(),
    };
    let (date_end, year, month, day) = parse_date(&raw)?;
    if !(1..=9999).contains(&year) || day == 0 || day > days_in_month(year, month)? {
        return None;
    }
    let rest = &raw[date_end..];
    let (hour, minute, second, micros, tz_start) = if rest.is_empty() {
        (0, 0, 0, 0, 0)
    } else {
        parse_time(rest, date_end == 8)?
    };
    let offset = parse_offset(&rest[tz_start..])?;

    let sign = if offset < 0 { '-' } else { '+' };
    let abs = offset.unsigned_abs();
    let (oh, om, os) = (abs / 3600, (abs % 3600) / 60, abs % 60);
    let offset_text = if os == 0 {
        format!("{sign}{oh:02}:{om:02}")
    } else {
        format!("{sign}{oh:02}:{om:02}:{os:02}")
    };
    let fraction = if micros == 0 {
        String::new()
    } else {
        format!(".{micros:06}")
    };
    Some(format!(
        "{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}{fraction}{offset_text}"
    ))
}
