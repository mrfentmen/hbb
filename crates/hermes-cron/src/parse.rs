//! Schedule parsing (contract §61, `parse_schedule` `cron/jobs.py:791-864`)
//! plus its helpers: `parse_duration` (`:681-690`), the weekday map
//! (`:695-710`), the clock parser (`:713-735`), and
//! `_natural_every_to_cron` (`:738-771`).

use chrono::{DateTime, Duration, FixedOffset, NaiveDateTime, Offset, TimeZone, Utc};
use chrono_tz::Tz;

use crate::error::{invalid_schedule, CronError};
use crate::schedule::Schedule;

/// `parse_duration` (`cron/jobs.py:681-690`): `<num><m|h|d>`, bare number = 1
/// unit. Returns minutes.
pub fn parse_duration(spec: &str) -> Option<f64> {
    let s = spec.trim().to_ascii_lowercase();
    let (num, unit) = s.split_at(s.find(|c: char| c.is_ascii_alphabetic())?);
    let value: f64 = num.trim().parse().ok()?;
    let minutes = match unit {
        "m" => value,
        "h" => value * 60.0,
        "d" => value * 1440.0,
        _ => return None,
    };
    Some(minutes)
}

/// Weekday map (`cron/jobs.py:695-710`).
pub fn weekday_number(name: &str) -> Option<u32> {
    match name.trim().to_ascii_lowercase().as_str() {
        "monday" | "mon" => Some(1),
        "tuesday" | "tue" | "tues" => Some(2),
        "wednesday" | "wed" => Some(3),
        "thursday" | "thu" | "thurs" => Some(4),
        "friday" | "fri" => Some(5),
        "saturday" | "sat" => Some(6),
        "sunday" | "sun" => Some(0),
        _ => None,
    }
}

/// One clock time: hour + minute, 24h clock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClockTime {
    pub hour: u32,
    pub minute: u32,
}

/// Clock parser (`cron/jobs.py:713-735`): `9am`, `9:30pm`, `14:00`, bare
/// `7`, `noon`, `midnight`.
pub fn parse_clock(spec: &str) -> Option<ClockTime> {
    let s = spec.trim().to_ascii_lowercase();
    match s.as_str() {
        "noon" => {
            return Some(ClockTime {
                hour: 12,
                minute: 0,
            })
        }
        "midnight" => return Some(ClockTime { hour: 0, minute: 0 }),
        _ => {}
    }
    let (body, pm) = if let Some(b) = s.strip_suffix("am") {
        (b, false)
    } else if let Some(b) = s.strip_suffix("pm") {
        (b, true)
    } else {
        (s.as_str(), false)
    };
    let (h, m) = match body.split_once(':') {
        Some((h, m)) => (h.parse::<u32>().ok()?, m.parse::<u32>().ok()?),
        None => (body.parse::<u32>().ok()?, 0),
    };
    if m > 59 || h > (if pm || !body.contains(':') { 12 } else { 23 }) {
        return None;
    }
    let hour = if pm && h < 12 {
        h + 12
    } else if !pm && h == 12 && s.ends_with("am") {
        0
    } else {
        h
    };
    Some(ClockTime { hour, minute: m })
}

/// `_natural_every_to_cron` (`cron/jobs.py:738-771`): `every monday 9am`,
/// `weekdays at 9am`, `monday, wed at 9am` → `{minute} {hour} * * {dow}`.
pub fn natural_to_cron(spec: &str) -> Option<String> {
    let s = spec.trim().to_ascii_lowercase();
    let rest = match s
        .strip_prefix("every ")
        .or_else(|| s.strip_prefix("weekly on "))
    {
        Some(r) => r,
        None => s.as_str(),
    };
    let (day_part, time_part) = match rest.rsplit_once(" at ") {
        Some((d, t)) => (d, t),
        // "every monday 9am" — trailing clock token without "at".
        None => match rest.rsplit_once(' ') {
            Some((d, t))
                if parse_clock(t).is_some() && t != "day" && weekday_number(t).is_none() =>
            {
                (d, t)
            }
            _ => (rest, ""),
        },
    };
    let time = if time_part.is_empty() {
        ClockTime { hour: 9, minute: 0 }
    } else {
        parse_clock(time_part)?
    };
    let dows: Vec<String> = day_part
        .split(',')
        .filter_map(|d| {
            let d = d.trim();
            if d == "weekdays" {
                Some("1-5".to_string())
            } else if d == "weekends" {
                Some("0,6".to_string())
            } else if d == "day" || d == "daily" {
                Some("*".to_string())
            } else {
                weekday_number(d).map(|n| n.to_string())
            }
        })
        .collect();
    if dows.is_empty() {
        return None;
    }
    Some(format!(
        "{} {} * * {}",
        time.minute,
        time.hour,
        dows.join(",")
    ))
}

/// The configured-zone context `parse_schedule` needs for naive ISO stamps
/// (`cron/jobs.py:820-839`: naive stamps made aware in the CONFIGURED zone
/// at parse time).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ParseContext {
    /// The configured (profile) zone, when one resolves.
    pub configured_zone: Option<Tz>,
}

/// Parse a schedule string into the persisted dict shape
/// (`cron/jobs.py:791-864`).
///
/// `now` is injected instead of read from the clock (upstream
/// `datetime.now(UTC)`); `in Nm/Nh` anchors on it.
pub fn parse_schedule(
    input: &str,
    now: DateTime<Utc>,
    ctx: &ParseContext,
) -> Result<Schedule, CronError> {
    let s = input.trim();
    if s.is_empty() {
        return Err(invalid_schedule(input));
    }

    // `in 30m` / `in 2h` — one-shot by elapsed duration from now
    // (`cron/jobs.py:843-853`).
    if let Some(rest) = s
        .strip_prefix("in ")
        .or_else(|| s.strip_prefix("in\t"))
        .map(str::trim)
    {
        let minutes = parse_duration(rest).ok_or_else(|| invalid_schedule(input))?;
        if minutes <= 0.0 {
            return Err(invalid_schedule(input));
        }
        let run_at = now + Duration::minutes(minutes.round() as i64);
        return Ok(Schedule::Once {
            run_at: run_at.to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
        });
    }

    // Bare duration or `every <duration>` — interval
    // (`cron/jobs.py:800-811,841-855`).
    let every = s.strip_prefix("every ").map(str::trim).unwrap_or(s);
    if is_duration_like(every) {
        let minutes = parse_duration(every).ok_or_else(|| invalid_schedule(input))?;
        if minutes <= 0.0 {
            return Err(invalid_schedule(input));
        }
        return Ok(Schedule::Interval {
            minutes: minutes.round() as i64,
        });
    }

    // Natural language (`cron/jobs.py:738-771`).
    if let Some(expr) = natural_to_cron(s) {
        crate::cron_expr::validate(&expr)?;
        return Ok(Schedule::Cron { expr });
    }

    // Cron expression, 5–6 fields (`cron/jobs.py:813-818`).
    let looks_cron = s.contains(' ') && !s.contains(':') && !s.contains('T');
    if looks_cron {
        crate::cron_expr::validate(s)?;
        return Ok(Schedule::Cron {
            expr: s.to_string(),
        });
    }

    // ISO timestamp — `once` (`cron/jobs.py:820-839`); a naive stamp is
    // made aware in the configured zone at parse time.
    if s.contains('T') || looks_like_date(s) {
        return parse_once(s, ctx).map(|_| Schedule::Once {
            run_at: s.to_string(),
        });
    }

    Err(invalid_schedule(input))
}

/// `every 2h` / `30m` shape (digits + optional unit).
fn is_duration_like(s: &str) -> bool {
    !s.is_empty()
        && s.chars()
            .next()
            .map(|c| c.is_ascii_digit())
            .unwrap_or(false)
        && s.chars()
            .all(|c| c.is_ascii_digit() || matches!(c, 'm' | 'h' | 'd' | '.' | ' '))
}

fn looks_like_date(s: &str) -> bool {
    s.len() >= 10
        && s.as_bytes()[..10].iter().enumerate().all(|(i, b)| {
            if i == 4 || i == 7 {
                *b == b'-'
            } else {
                b.is_ascii_digit()
            }
        })
}

/// Parse the `once` run_at stamp. Naive stamps become aware in the
/// configured zone (fallback UTC — upstream: server local, `cron/jobs.py:820-839`).
/// Returns the aware instant; the stored string stays verbatim.
pub fn parse_once(s: &str, ctx: &ParseContext) -> Result<DateTime<FixedOffset>, CronError> {
    let owned;
    let text = if !s.contains('T') && s.len() == 10 {
        owned = format!("{s}T00:00:00");
        owned.as_str()
    } else {
        s
    };
    let naive: NaiveDateTime = NaiveDateTime::parse_from_str(text, "%Y-%m-%dT%H:%M:%S%.f")
        .or_else(|_| {
            // Space-separated or offset-bearing strings: try fromisoformat-
            // style parses.
            DateTime::parse_from_rfc3339(s).map(|dt| dt.naive_utc())
        })
        .map_err(|_| invalid_schedule(s))?;
    if let Ok(aware) = DateTime::parse_from_rfc3339(s) {
        return Ok(aware);
    }
    let zone = ctx.configured_zone;
    // Offset at the target wall clock, not now.
    let off: FixedOffset = match zone {
        Some(tz) => probe_offset(tz, naive),
        None => Utc.fix(),
    };
    Ok(TimeZone::from_utc_datetime(&Utc, &naive).with_timezone(&off))
}

/// The zone's offset for a naive wall clock (single/earliest resolution).
fn probe_offset(tz: Tz, naive: NaiveDateTime) -> FixedOffset {
    use chrono::MappedLocalTime;
    match naive.and_local_timezone(tz) {
        MappedLocalTime::Single(dt) => dt.offset().fix(),
        MappedLocalTime::Ambiguous(a, _) => a.offset().fix(),
        MappedLocalTime::None => tz.from_utc_datetime(&naive).offset().fix(),
    }
}
