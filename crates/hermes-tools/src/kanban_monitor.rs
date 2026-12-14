//! Kanban video-production monitor.
//!
//! PARITY: `optional-skills/creative/kanban-video-orchestrator/scripts/monitor.py`
//! @ a6d60ed (195 LOC, whole module).
//!
//! Best-effort observability over `hermes kanban list` / `show` for one
//! tenant: poll, print a periodic snapshot to stdout, and surface stuck
//! tasks, over-cap runs, and repeated retries as stderr alerts. It never
//! auto-restarts tasks; intervention stays human/AI-overseen.
//!
//! Subprocess I/O lives in [`kanban_list`], [`kanban_show`], and
//! [`snapshot`]; every parsing, detection, and rendering rule is a pure
//! function so tests pin it without spawning processes.
//!
//! DIVERGENCES (same observable behavior):
//! - Non-numeric `max_runtime_s` / `retries` values are skipped (treated as
//!   absent/0) instead of raising `TypeError`; the script is best-effort and
//!   its callers only ever emit numbers.
//! - A negative `--interval` is rejected at parse time; upstream accepts it
//!   in argparse and then fails in `time.sleep`.
//! - When the `hermes` binary cannot be spawned, the list/show wrappers
//!   return empty/`None`; upstream's `main` gates on `hermes_available`
//!   first, so a direct call can never succeed there either.

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::path::PathBuf;
use std::process::{Command, Stdio};

use chrono::NaiveDateTime;
use serde_json::Value;

/// What `main` prints to stderr and exits 1 with when `hermes` is absent.
pub const MISSING_HERMES_ERROR: &str = "ERROR: 'hermes' CLI not found in PATH";

/// What `main` prints after `KeyboardInterrupt`.
pub const STOPPED_MESSAGE: &str = "\nStopped.";

/// Seconds without a heartbeat before a running task counts as stuck
/// (upstream `timedelta(minutes=2)`).
const STUCK_AFTER_SECS: f64 = 120.0;

/// One row of `hermes kanban list`. The JSON form keeps whatever fields the
/// CLI emitted (missing strings fall back exactly like the script's
/// `dict.get` defaults); the text fallback fills the timestamps and the cap
/// with `None` and `retries` with `0`, exactly like upstream.
#[derive(Debug, Clone, PartialEq)]
pub struct KanbanTask {
    pub id: String,
    pub status: String,
    pub assignee: String,
    pub title: String,
    pub started_at: Option<String>,
    pub heartbeat_at: Option<String>,
    pub max_runtime_s: Option<f64>,
    pub retries: i64,
}

impl KanbanTask {
    /// A text-fallback row: `started_at`, `heartbeat_at`, and
    /// `max_runtime_s` are `None`, `retries` is `0`.
    pub fn from_text_row(id: &str, status: &str, assignee: &str, title: &str) -> Self {
        Self {
            id: id.to_string(),
            status: status.to_string(),
            assignee: assignee.to_string(),
            title: title.to_string(),
            started_at: None,
            heartbeat_at: None,
            max_runtime_s: None,
            retries: 0,
        }
    }
}

/// Parsed `monitor.py` CLI arguments (`--tenant` required, `--interval`
/// default 30, `--once` flag).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MonitorArgs {
    pub tenant: String,
    pub interval_secs: u64,
    pub once: bool,
}

/// Upstream `shutil.which("hermes") is not None`.
pub fn hermes_available() -> bool {
    match std::env::var_os("PATH") {
        Some(path) => find_on_path("hermes", &path).is_some(),
        None => false,
    }
}

/// `shutil.which` over an explicit `PATH` value (the testable core of
/// [`hermes_available`]).
pub fn find_on_path(binary: &str, path_env: &OsStr) -> Option<PathBuf> {
    for dir in std::env::split_paths(path_env) {
        let cand = dir.join(binary);
        if is_executable_file(&cand) {
            return Some(cand);
        }
        #[cfg(windows)]
        for ext in ["exe", "bat", "cmd", "com"] {
            let with_ext = dir.join(format!("{binary}.{ext}"));
            if with_ext.is_file() {
                return Some(with_ext);
            }
        }
    }
    None
}

fn is_executable_file(path: &std::path::Path) -> bool {
    if !path.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(path)
            .map(|m| m.permissions().mode() & 0o111 != 0)
            .unwrap_or(false)
    }
    #[cfg(not(unix))]
    {
        true
    }
}

fn task_from_value(v: &Value) -> KanbanTask {
    let get_str = |key: &str, default: &str| -> String {
        v.get(key)
            .and_then(Value::as_str)
            .map(str::to_string)
            .unwrap_or_else(|| default.to_string())
    };
    KanbanTask {
        id: get_str("id", "?"),
        status: get_str("status", "?"),
        assignee: get_str("assignee", "?"),
        title: get_str("title", ""),
        started_at: v.get("started_at").and_then(Value::as_str).map(str::to_string),
        heartbeat_at: v.get("heartbeat_at").and_then(Value::as_str).map(str::to_string),
        max_runtime_s: v.get("max_runtime_s").and_then(Value::as_f64),
        retries: v.get("retries").and_then(Value::as_i64).unwrap_or(0),
    }
}

/// Parse the `--json` list output. Returns `None` unless the text starts
/// with `[` (after leading whitespace) and decodes as a JSON array —
/// mirroring the `startswith("[")` + `json.loads` gate (a decode failure
/// falls through to the text fallback, so it is `None` here too).
pub fn parse_kanban_json(stdout: &str) -> Option<Vec<KanbanTask>> {
    if !stdout.trim_start().starts_with('[') {
        return None;
    }
    let value: Value = serde_json::from_str(stdout).ok()?;
    value.as_array().map(|rows| rows.iter().map(task_from_value).collect())
}

/// Parse the plain-text `hermes kanban list` fallback: skip blanks, `#`
/// comments, and `STATUS` header lines; keep whitespace-split rows of 4+
/// fields whose id starts with `t_`.
pub fn parse_kanban_text(stdout: &str) -> Vec<KanbanTask> {
    let mut rows = Vec::new();
    for raw in stdout.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') || line.to_uppercase().contains("STATUS") {
            continue;
        }
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() >= 4 && parts[0].starts_with("t_") {
            rows.push(KanbanTask::from_text_row(
                parts[0],
                parts[1],
                parts[2],
                &parts[3..].join(" "),
            ));
        }
    }
    rows
}

/// Parse one `hermes kanban show --json` body (`None` on decode failure,
/// mirroring the `JSONDecodeError -> None` arm; the nonzero-exit `None`
/// lives in [`kanban_show`]).
pub fn parse_kanban_show(stdout: &str) -> Option<Value> {
    serde_json::from_str(stdout).ok()
}

/// Upstream `datetime.fromisoformat(str(v).rstrip("Z"))`: strip trailing
/// `Z`s, accept RFC 3339 offsets, else naive `YYYY-MM-DD[T ]HH:MM:SS[.f]`.
/// Unparseable input is `None` (the `ValueError -> continue` arms).
fn parse_task_instant(raw: &str) -> Option<NaiveDateTime> {
    if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(raw) {
        return Some(dt.naive_utc());
    }
    let s = raw.trim_end_matches('Z').trim();
    for fmt in [
        "%Y-%m-%dT%H:%M:%S%.f",
        "%Y-%m-%dT%H:%M:%S",
        "%Y-%m-%d %H:%M:%S%.f",
        "%Y-%m-%d %H:%M:%S",
    ] {
        if let Ok(dt) = NaiveDateTime::parse_from_str(s, fmt) {
            return Some(dt);
        }
    }
    for fmt in ["%Y-%m-%dT%H:%M:%S%.f%+", "%Y-%m-%dT%H:%M:%S%+"] {
        if let Ok(dt) = chrono::DateTime::parse_from_str(s, fmt) {
            return Some(dt.naive_utc());
        }
    }
    None
}

/// Render a `max_runtime_s` cap the way Python's `f"{max_rt}s"` does:
/// integral floats print without a decimal point.
fn format_cap(cap: f64) -> String {
    if cap.is_finite() && cap.fract() == 0.0 && cap.abs() < i64::MAX as f64 {
        format!("{}", cap as i64)
    } else {
        format!("{cap}")
    }
}

fn is_running(status: &str) -> bool {
    status == "running" || status == "RUNNING"
}

/// Upstream `detect_issues`: stuck heartbeats (>120 s), over-cap runs,
/// and `retries >= 2`, in that order. `now` is the injected `datetime.now()`.
pub fn detect_issues(tasks: &[KanbanTask], now: NaiveDateTime) -> Vec<String> {
    let mut issues = Vec::new();
    for t in tasks.iter().filter(|t| is_running(&t.status)) {
        let hb_dt = t.heartbeat_at.as_deref().and_then(parse_task_instant);
        if let Some(hb_dt) = hb_dt {
            let secs = (now - hb_dt).num_milliseconds() as f64 / 1000.0;
            if secs > STUCK_AFTER_SECS {
                issues.push(format!(
                    "STUCK: {} ({}) — no heartbeat in {secs:.0}s",
                    t.id, t.assignee
                ));
            }
        }
    }
    for t in tasks.iter().filter(|t| is_running(&t.status)) {
        let start_dt = t.started_at.as_deref().and_then(parse_task_instant);
        if let (Some(start_dt), Some(cap)) = (start_dt, t.max_runtime_s) {
            let elapsed = (now - start_dt).num_milliseconds() as f64 / 1000.0;
            if elapsed > cap {
                issues.push(format!(
                    "OVERTIME: {} ({}) — running {elapsed:.0}s, cap was {}s",
                    t.id,
                    t.assignee,
                    format_cap(cap)
                ));
            }
        }
    }
    for t in tasks {
        if t.retries >= 2 {
            issues.push(format!(
                "FLAPPING: {} ({}) — retried {}× — fix root cause before next run",
                t.id, t.assignee, t.retries
            ));
        }
    }
    issues
}

fn status_bar(status: &str) -> &str {
    match status.to_lowercase().as_str() {
        "done" => "✓",
        "running" => "▶",
        "ready" => "·",
        "failed" => "✗",
        _ => "?",
    }
}

/// Upstream `print_snapshot` stdout: `\n[HH:MM:SS] Total: N | <sorted
/// counts>` then one `  <bar> <id:14> <assignee:20>  <title[:60]>` line per
/// task. `hms` is the injected `strftime('%H:%M:%S')`.
pub fn render_snapshot(tasks: &[KanbanTask], hms: &str) -> String {
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for t in tasks {
        *counts.entry(t.status.to_lowercase()).or_insert(0) += 1;
    }
    let summary = counts
        .iter()
        .map(|(k, v)| format!("{k}: {v}"))
        .collect::<Vec<_>>()
        .join(" | ");
    let mut out = format!("\n[{hms}] Total: {} | {summary}\n", tasks.len());
    for t in tasks {
        let title: String = t.title.chars().take(60).collect();
        out.push_str(&format!(
            "  {} {:14} {:20}  {title}\n",
            status_bar(&t.status),
            t.id,
            t.assignee
        ));
    }
    out
}

/// Upstream `print_snapshot` stderr: `"\n  ⚠  ISSUES:\n"` plus one
/// `"     <issue>\n"` per issue, or empty when there are none.
pub fn render_issues(issues: &[String]) -> String {
    if issues.is_empty() {
        return String::new();
    }
    let mut out = String::from("\n  ⚠  ISSUES:\n");
    for issue in issues {
        out.push_str(&format!("     {issue}\n"));
    }
    out
}

/// `Monitoring tenant '<tenant>' every <interval>s. Ctrl-C to exit.`
pub fn monitoring_banner(tenant: &str, interval_secs: u64) -> String {
    format!("Monitoring tenant '{tenant}' every {interval_secs}s. Ctrl-C to exit.")
}

/// `--once` exit status: 0 when clean, 2 when issues were found.
pub fn once_exit_code(issues: &[String]) -> i32 {
    if issues.is_empty() {
        0
    } else {
        2
    }
}

fn usage_error(prog: &str) -> String {
    format!(
        "Usage: {prog} --tenant <project-slug> [--interval <seconds>] [--once]\n\
         error: the following arguments are required: --tenant"
    )
}

/// Parse `std::env::args()`-style argv (program name at index 0):
/// `--tenant <slug>` (required), `--interval <seconds>` (default 30),
/// `--once`. Both `--flag value` and `--flag=value` forms are accepted.
pub fn parse_monitor_args(argv: &[String]) -> Result<MonitorArgs, String> {
    let prog = argv.first().map_or("monitor", String::as_str);
    let mut tenant: Option<String> = None;
    let mut interval_secs: u64 = 30;
    let mut once = false;
    let mut rest = argv.get(1..).unwrap_or(&[]).iter().peekable();
    while let Some(arg) = rest.next() {
        let (flag, inline) = match arg.split_once('=') {
            Some((f, v)) => (f, Some(v)),
            None => (arg.as_str(), None),
        };
        match flag {
            "--tenant" => {
                if let Some(v) = inline {
                    tenant = Some(v.to_string());
                } else if let Some(v) = rest.next() {
                    tenant = Some((*v).clone());
                } else {
                    return Err(format!("error: --tenant expects a value\n{prog}"));
                }
            }
            "--interval" => {
                let raw = if let Some(v) = inline {
                    v.to_string()
                } else if let Some(v) = rest.next() {
                    (*v).clone()
                } else {
                    return Err(format!("error: --interval expects a value\n{prog}"));
                };
                match raw.parse::<i64>() {
                    Ok(n) if n >= 0 => interval_secs = n as u64,
                    _ => {
                        return Err(format!(
                            "error: --interval '{raw}': expected a non-negative integer\n{prog}"
                        ));
                    }
                }
            }
            "--once" => {
                if inline.is_some() {
                    return Err(format!("error: --once takes no value\n{prog}"));
                }
                once = true;
            }
            "-h" | "--help" => return Err(usage_error(prog)),
            _ => return Err(format!("error: unexpected argument '{arg}'\n{prog}")),
        }
    }
    match tenant {
        Some(tenant) => Ok(MonitorArgs {
            tenant,
            interval_secs,
            once,
        }),
        None => Err(usage_error(prog)),
    }
}

fn run_hermes(args: &[&str]) -> Option<std::process::Output> {
    let mut cmd = Command::new("hermes");
    cmd.args(args).stdin(Stdio::null());
    cmd.output().ok()
}

/// Upstream `kanban_list`: try `--json` first (only when the exit status is
/// 0 and stdout starts with `[`), else fall back to the text parse.
pub fn kanban_list(tenant: &str) -> Vec<KanbanTask> {
    if let Some(out) = run_hermes(&["kanban", "list", "--tenant", tenant, "--json"]) {
        if out.status.success() {
            let text = String::from_utf8_lossy(&out.stdout);
            if let Some(tasks) = parse_kanban_json(&text) {
                return tasks;
            }
        }
    }
    match run_hermes(&["kanban", "list", "--tenant", tenant]) {
        Some(out) => parse_kanban_text(&String::from_utf8_lossy(&out.stdout)),
        None => Vec::new(),
    }
}

/// Upstream `kanban_show`: `None` on nonzero exit or decode failure.
pub fn kanban_show(task_id: &str) -> Option<Value> {
    let out = run_hermes(&["kanban", "show", task_id, "--json"])?;
    if !out.status.success() {
        return None;
    }
    parse_kanban_show(&String::from_utf8_lossy(&out.stdout))
}

/// Upstream `snapshot`: list the tenant, then detect issues against the
/// current local time.
pub fn snapshot(tenant: &str) -> (Vec<KanbanTask>, Vec<String>) {
    let tasks = kanban_list(tenant);
    let now = chrono::Local::now().naive_local();
    let issues = detect_issues(&tasks, now);
    (tasks, issues)
}
