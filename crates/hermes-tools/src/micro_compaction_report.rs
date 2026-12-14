//! Summarize micro-compaction telemetry from Hermes logs.
//!
//! PARITY: `scripts/micro_compaction_report.py` @ a6d60ed (172 LOC, ported 1:1).
//!
//! Reads the content-free JSON lines emitted by
//! `ContextCompressor._emit_micro_compaction_telemetry` and reports what the
//! feature bought: occupancy (window fullness as a percentage of the batch
//! threshold), batch-compaction frequency, per-session activity, and net
//! tokens saved (least interesting; a session can save nothing and still win
//! because stalls disappeared).
//!
//! DIVERGENCE (documented): upstream `report()` prints to stdout and returns
//! an exit code; here [`report()`] returns `(exit_code, stdout_text)` with
//! the exact same lines so binary callers print the text and tests assert on
//! it without capturing stdout.

use std::path::{Path, PathBuf};

use indexmap::IndexMap;
use serde_json::Value;

/// Log-line marker for micro-compaction passes.
pub const MICRO_MARKER: &str = "micro compaction telemetry: ";
/// Log-line marker for batch-compaction attempts.
pub const BATCH_MARKER: &str = "context compression attempt telemetry: ";

/// Default log path: `$HERMES_HOME/logs/agent.log`, else `~/.hermes/logs/agent.log`.
pub fn default_log() -> PathBuf {
    let home = std::env::var("HERMES_HOME")
        .ok()
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            if let Ok(home) = std::env::var("HOME") {
                if !home.is_empty() {
                    return PathBuf::from(home).join(".hermes");
                }
            }
            PathBuf::from(".hermes")
        });
    home.join("logs").join("agent.log")
}

/// Scan one log text chunk, mirroring the per-line loop in upstream `load()`.
fn scan_text(text: &str, micro: &mut Vec<Value>, batch_raw: &mut Vec<Value>) {
    // Python opens with utf-8-sig: strip a leading BOM the same way.
    let text = text.strip_prefix('\u{FEFF}').unwrap_or(text);
    for line in text.lines() {
        if let Some(idx) = line.find(MICRO_MARKER) {
            if let Ok(value) = serde_json::from_str::<Value>(&line[idx + MICRO_MARKER.len()..]) {
                micro.push(value);
            }
            continue;
        }
        if let Some(idx) = line.find(BATCH_MARKER) {
            if let Ok(value) = serde_json::from_str::<Value>(&line[idx + BATCH_MARKER.len()..]) {
                batch_raw.push(value);
            }
        }
    }
}

/// Parse log text into `(micro, committed_batch)`, mirroring `load()` minus I/O.
pub fn parse_log_text(text: &str) -> (Vec<Value>, Vec<Value>) {
    let mut micro = Vec::new();
    let mut batch_raw = Vec::new();
    scan_text(text, &mut micro, &mut batch_raw);
    let batch = batch_raw
        .into_iter()
        .filter(|b| b.get("commit_status").and_then(Value::as_str) == Some("committed"))
        .collect();
    (micro, batch)
}

/// Read log files into `(micro, committed_batch)`, mirroring upstream `load()`.
///
/// Unreadable files warn on stderr and are skipped. Only batch attempts with
/// `commit_status == "committed"` are kept; blocked/skipped/refused attempts
/// are not compactions.
pub fn load<P: AsRef<Path>>(paths: &[P]) -> (Vec<Value>, Vec<Value>) {
    let mut micro = Vec::new();
    let mut batch_raw: Vec<Value> = Vec::new();
    for path in paths {
        let path = path.as_ref();
        let bytes = match std::fs::read(path) {
            Ok(bytes) => bytes,
            Err(err) => {
                eprintln!("warning: cannot read {}: {err}", path.display());
                continue;
            }
        };
        // Python errors="replace": lossy decode never fails the load.
        let text = String::from_utf8_lossy(&bytes);
        scan_text(&text, &mut micro, &mut batch_raw);
    }
    let batch = batch_raw
        .into_iter()
        .filter(|b| b.get("commit_status").and_then(Value::as_str) == Some("committed"))
        .collect();
    (micro, batch)
}

/// `(min, median, max)` with the upper median (`ordered[len / 2]`), else `None`.
pub fn pct(values: &[f64]) -> Option<(f64, f64, f64)> {
    if values.is_empty() {
        return None;
    }
    let mut ordered = values.to_vec();
    ordered.sort_by(|a, b| a.total_cmp(b));
    Some((ordered[0], ordered[ordered.len() / 2], ordered[ordered.len() - 1]))
}

fn group_commas(digits: &str) -> String {
    if digits.len() <= 3 {
        return digits.to_string();
    }
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    let rem = digits.len() % 3;
    let (head, tail) = digits.split_at(rem);
    out.push_str(head);
    let mut first = head.is_empty();
    for chunk in tail.as_bytes().chunks(3) {
        if !first {
            out.push(',');
        }
        first = false;
        out.push_str(std::str::from_utf8(chunk).unwrap_or(""));
    }
    out
}

fn format_int(n: i64) -> String {
    if n < 0 {
        format!("-{}", group_commas(&(-(n as i128) as u64).to_string()))
    } else {
        group_commas(&(n as u64).to_string())
    }
}

fn format_signed(n: i64) -> String {
    if n < 0 {
        format!("-{}", group_commas(&(-(n as i128) as u64).to_string()))
    } else {
        format!("+{}", group_commas(&(n as u64).to_string()))
    }
}

/// `"-"` for `None`, else thousands-separated ints (mirrors upstream `fmt`).
pub fn fmt(n: Option<i64>) -> String {
    match n {
        None => "-".to_string(),
        Some(n) => format_int(n),
    }
}

fn session_key(event: &Value) -> String {
    event
        .get("session_id")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .unwrap_or("(unknown)")
        .to_string()
}

fn outcome_name(event: &Value) -> String {
    event
        .get("outcome")
        .and_then(Value::as_str)
        .unwrap_or("?")
        .to_string()
}

fn occupancy_of(event: &Value) -> Option<f64> {
    event.get("occupancy_pct").and_then(Value::as_f64)
}

fn int_or_zero(event: &Value, key: &str) -> i64 {
    match event.get(key) {
        Some(Value::Number(n)) => {
            if let Some(i) = n.as_i64() {
                i
            } else if let Some(u) = n.as_u64() {
                i64::try_from(u).unwrap_or(i64::MAX)
            } else if let Some(f) = n.as_f64() {
                f as i64
            } else {
                0
            }
        }
        _ => 0,
    }
}

/// Render the upstream `report()` stdout text; returns `(exit_code, text)`.
///
/// Exit code `1` with the three-line hint when no micro events exist, else `0`.
/// Field widths, comma grouping, `+` signs, and section headers match the
/// Python f-strings exactly.
pub fn report(micro: &[Value], batch: &[Value], per_session: bool) -> (i32, String) {
    if micro.is_empty() {
        let mut out = String::new();
        out.push_str("No micro-compaction telemetry found.\n");
        out.push_str("It may be disabled (compression.micro_compact), or no session\n");
        out.push_str("has run long enough to trigger a pass yet.\n");
        return (1, out);
    }

    let mut by_session: IndexMap<String, Vec<&Value>> = IndexMap::new();
    for event in micro {
        by_session.entry(session_key(event)).or_default().push(event);
    }
    let mut outcomes: IndexMap<String, usize> = IndexMap::new();
    for event in micro {
        *outcomes.entry(outcome_name(event)).or_insert(0) += 1;
    }
    let occupancies: Vec<f64> = micro.iter().filter_map(occupancy_of).collect();
    let saved: i64 = micro.iter().map(|e| -int_or_zero(e, "tokens_delta")).sum();
    let absorbed: Vec<&Value> = micro
        .iter()
        .filter(|e| e.get("outcome").and_then(Value::as_str) == Some("absorbed"))
        .collect();
    let durations: Vec<i64> = micro.iter().map(|e| int_or_zero(e, "duration_ms")).collect();

    let mut out = String::new();
    if per_session {
        out.push_str(&format!(
            "{:<26} {:>6} {:>18} {:>6} {:>10}\n",
            "session", "passes", "occupancy%", "batch", "saved"
        ));
        out.push_str(&format!("{}\n", "-".repeat(72)));
        let mut batch_by_session: IndexMap<String, usize> = IndexMap::new();
        for b in batch {
            *batch_by_session.entry(session_key(b)).or_insert(0) += 1;
        }
        let mut sessions: Vec<(&String, &Vec<&Value>)> = by_session.iter().collect();
        sessions.sort_by(|a, b| b.1.len().cmp(&a.1.len()));
        for (sid, events) in sessions {
            let occ: Vec<f64> = events.iter().filter_map(|e| occupancy_of(e)).collect();
            let occ_s = match pct(&occ) {
                Some((lo, med, hi)) => format!("{lo:.0}-{hi:.0} (med {med:.0})"),
                None => "-".to_string(),
            };
            let s: i64 = events.iter().map(|e| -int_or_zero(e, "tokens_delta")).sum();
            let shown: String = sid.chars().take(26).collect();
            out.push_str(&format!(
                "{:<26} {:>6} {:>18} {:>6} {:>10}\n",
                shown,
                events.len(),
                occ_s,
                batch_by_session.get(sid).copied().unwrap_or(0),
                format_signed(s)
            ));
        }
        out.push('\n');
    }

    out.push_str("-- headroom ----------------------------------\n");
    match pct(&occupancies) {
        Some((lo, med, hi)) => {
            out.push_str(&format!(
                "context occupancy       min {lo:.0}%  median {med:.0}%  max {hi:.0}%\n"
            ));
            out.push_str("                        (% of the batch-compaction threshold)\n");
        }
        None => {
            out.push_str("context occupancy       unavailable (window not resolved when logged)\n");
        }
    }
    out.push_str(&format!("batch compactions       {}\n", format_int(batch.len() as i64)));
    if batch.is_empty() {
        out.push_str("  none fired -- the long pause never happened in this log\n");
    } else {
        #[allow(clippy::cast_precision_loss)]
        let ratio = micro.len() as f64 / batch.len() as f64;
        out.push_str(&format!("  micro passes each     {ratio:.1}\n"));
    }

    out.push('\n');
    out.push_str("-- activity ----------------------------------\n");
    out.push_str(&format!("sessions                {}\n", format_int(by_session.len() as i64)));
    out.push_str(&format!("passes                  {}\n", format_int(micro.len() as i64)));
    let mut outcome_rows: Vec<(&String, &usize)> = outcomes.iter().collect();
    outcome_rows.sort_by(|a, b| b.1.cmp(a.1));
    for (name, count) in outcome_rows {
        out.push_str(&format!("  {:<20}  {}\n", name, format_int(*count as i64)));
    }
    if !durations.is_empty() {
        let mut ordered = durations.clone();
        ordered.sort_unstable();
        let median = ordered[ordered.len() / 2];
        let max = ordered[ordered.len() - 1];
        out.push_str(&format!(
            "pass duration           median {} ms  max {} ms\n",
            format_int(median),
            format_int(max)
        ));
    }

    out.push('\n');
    out.push_str("-- tokens (least interesting) ----------------\n");
    out.push_str(&format!("net tokens saved        {}\n", format_signed(saved)));
    if !absorbed.is_empty() {
        let total: i64 = absorbed.iter().map(|e| int_or_zero(e, "exchange_tokens")).sum();
        #[allow(clippy::cast_possible_truncation)]
        let mean = total / absorbed.len() as i64;
        out.push_str(&format!(
            "exchanges absorbed      {}  (mean {} tokens each)\n",
            format_int(absorbed.len() as i64),
            format_int(mean)
        ));
    }
    out.push_str("note: the first pass in a session costs ~400 tokens of marker\n");
    out.push_str("scaffolding; it pays back from the second pass on.\n");
    (0, out)
}
