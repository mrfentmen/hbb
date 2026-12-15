//! Cron expression parsing and matching (contract §61,
//! `cron/jobs.py:774-784` + the croniter semantics it delegates to).
//!
//! Subset implemented (documented divergence, lib.rs): standard 5-field
//! expressions plus croniter's 6-field seconds-first extension, fields
//! `[A-Za-z\d*-,/]` with `* , - /` and named months/weekdays. croniter
//! extras (`@macros`, `L`, `W`, `#`, `?`) are rejected at parse.

use chrono::{Datelike, Duration, NaiveDateTime, Timelike, Utc};
use chrono_tz::Tz;
use std::str::FromStr;

use crate::error::{invalid_schedule, CronError};

/// Field ranges (minute, hour, dom, month, dow); the optional 6th is seconds
/// 0–59, prepended per croniter's seconds-first mode.
const RANGES: [(&str, u32, u32); 6] = [
    ("second", 0, 59),
    ("minute", 0, 59),
    ("hour", 0, 23),
    ("day of month", 1, 31),
    ("month", 1, 12),
    ("day of week", 0, 7),
];

/// Names accepted for month / day-of-week fields (croniter accepts the
/// English short names; `cron/jobs.py:813-818` — "named months/weekdays
/// allowed").
const MONTH_NAMES: [&str; 12] = [
    "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
];
const DOW_NAMES: [&str; 7] = ["sun", "mon", "tue", "wed", "thu", "fri", "sat"];

/// A validated, compiled cron expression.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CronExpr {
    fields: [Vec<u32>; 6],
}

/// Parse and validate a cron expression (`cron/jobs.py:813-818`,
/// `_cron_schedule` `:774-784`).
pub fn parse_cron_expr(expr: &str) -> Result<CronExpr, CronError> {
    let raw = expr.split_whitespace().collect::<Vec<_>>();
    if raw.len() == 5 {
        return parse_cron_expr(&format!("0 {expr}"));
    }
    if raw.len() != 6 {
        return Err(invalid_schedule(expr));
    }
    for ch in expr.chars() {
        if !ch.is_ascii_alphanumeric()
            && !matches!(ch, '*' | ',' | '-' | '/')
            && !ch.is_whitespace()
        {
            return Err(invalid_schedule(expr));
        }
    }
    let mut fields: [Vec<u32>; 6] = Default::default();
    for (i, tok) in raw.iter().enumerate() {
        fields[i] = parse_field(i, tok, expr)?;
    }
    Ok(CronExpr { fields })
}

/// Parse one field into its accepted values, expanding `*`, lists, ranges
/// and steps. DOW 7 is normalized to 0 (Sunday).
fn parse_field(idx: usize, tok: &str, expr: &str) -> Result<Vec<u32>, CronError> {
    let (name, min, max) = RANGES[idx];
    let names: &[&str] = if name == "month" {
        &MONTH_NAMES
    } else if name == "day of week" {
        &DOW_NAMES
    } else {
        &[]
    };
    let resolve = |s: &str| -> Option<u32> {
        if names.is_empty() {
            return None;
        }
        let lower = s.to_ascii_lowercase();
        names
            .iter()
            .position(|n| *n == lower)
            .map(|p| p as u32 + if name == "month" { 1 } else { 0 })
    };
    let mut out = Vec::new();
    for part in tok.split(',') {
        let (range_part, step) = match part.split_once('/') {
            Some((r, s)) => {
                let step: u32 = s.parse().map_err(|_| invalid_schedule(expr))?;
                if step == 0 {
                    return Err(invalid_schedule(expr));
                }
                (r, step)
            }
            None => (part, 1),
        };
        let (lo, hi) = if range_part == "*" {
            (min, max)
        } else if let Some((a, b)) = range_part.split_once('-') {
            let parse = |s: &str| -> Option<u32> { s.parse::<u32>().ok().or_else(|| resolve(s)) };
            (
                parse(a).ok_or_else(|| invalid_schedule(expr))?,
                parse(b).ok_or_else(|| invalid_schedule(expr))?,
            )
        } else {
            let v = range_part
                .parse::<u32>()
                .ok()
                .or_else(|| resolve(range_part))
                .ok_or_else(|| invalid_schedule(expr))?;
            // Bare value with a step (`5/15`): croniter reads it as
            // `5-max/15`; without a step it is a single value.
            if step > 1 {
                (v, max)
            } else {
                (v, v)
            }
        };
        if !(min..=max).contains(&lo) || !(min..=max).contains(&hi) || lo > hi {
            return Err(invalid_schedule(expr));
        }
        let mut v = lo;
        while v <= hi {
            // DOW 7 == Sunday (0); keep 0, drop 7.
            if !(name == "day of week" && v == 7) {
                out.push(v);
            }
            v += step;
        }
    }
    out.sort_unstable();
    out.dedup();
    Ok(out)
}

impl CronExpr {
    /// The next wall-clock time strictly after `naive` matching the
    /// expression, or None when no match exists within the search bound.
    pub fn next_after(&self, naive: NaiveDateTime) -> Option<NaiveDateTime> {
        let [_, minutes, hours, doms, months, dows] = &self.fields;
        let dom_any = self.fields[3].len() == 31;
        let dow_any = self.fields[5].len() == 7;
        let month_any = self.fields[4].len() == 12;
        // Search bound: 4 years (covers the Feb-29 cycle).
        let bound = naive + Duration::days(366 * 4);
        let mut day = naive.date();
        let start_time = naive.time();
        let mut first = true;
        while day <= bound.date() {
            if !month_any && !months.contains(&day.month()) {
                day = day.succ_opt()?;
                continue;
            }
            let dom_hit = doms.contains(&day.day());
            let dow_hit = dows.contains(&day.weekday().num_days_from_sunday());
            // croniter's AND/OR rule: when both fields are restricted, a day
            // matches on either; when one is `*`, only the other decides.
            let day_hit = if dom_any && dow_any {
                true
            } else if dom_any {
                dow_hit
            } else if dow_any {
                dom_hit
            } else {
                dom_hit || dow_hit
            };
            if day_hit {
                let after = if first {
                    start_time
                } else {
                    chrono::NaiveTime::MIN
                };
                if let Some(t) = next_time_on(day, after, minutes, hours) {
                    return Some(day.and_time(t));
                }
            }
            first = false;
            day = day.succ_opt()?;
        }
        None
    }
}

/// The next matching time-of-day on `day` strictly after `after`.
fn next_time_on(
    day: chrono::NaiveDate,
    after: chrono::NaiveTime,
    minutes: &[u32],
    hours: &[u32],
) -> Option<chrono::NaiveTime> {
    let cur = (after.hour(), after.minute(), after.second());
    for &h in hours {
        for &m in minutes {
            if (h, m, 0) > cur {
                return day.and_hms_opt(h, m, 0).map(|d| d.time());
            }
        }
    }
    None
}

/// Parse a cron schedule into a zone-resolved instant via fold probing:
/// each candidate wall clock resolves through both folds and the earliest
/// instant strictly after `base` wins (`cron/jobs.py:1246-1261`).
pub fn next_in_zone(
    expr: &str,
    base: chrono::DateTime<Utc>,
    zone: &Tz,
) -> Option<(chrono::DateTime<Utc>, chrono::FixedOffset)> {
    let compiled = parse_cron_expr(expr).ok()?;
    let naive = base.with_timezone(zone).naive_local();
    let cand = compiled.next_after(naive)?;
    let mut best: Option<(chrono::DateTime<Utc>, chrono::FixedOffset)> = None;
    for f in crate::tz::Zone::Iana(*zone)
        .candidates(cand)
        .into_iter()
        .flatten()
    {
        if f.instant > base && best.map(|(b, _)| f.instant < b).unwrap_or(true) {
            best = Some((f.instant, f.offset));
        }
    }
    best.or_else(|| {
        // Both folds landed at/below base (fold=1 base inside a repeated
        // hour): step to the next occurrence after this candidate.
        let next_cand = compiled.next_after(cand + Duration::seconds(1))?;
        crate::tz::Zone::Iana(*zone).candidates(next_cand)[0]
            .filter(|f| f.instant > base)
            .map(|f| (f.instant, f.offset))
    })
}

/// Validate a cron expression parses, without keeping the compiled form.
pub fn validate(expr: &str) -> Result<(), CronError> {
    parse_cron_expr(expr).map(|_| ())
}

impl FromStr for CronExpr {
    type Err = CronError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        parse_cron_expr(s)
    }
}
