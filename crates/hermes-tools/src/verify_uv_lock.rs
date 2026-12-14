//! Fail when `uv.lock` is out of sync with `pyproject.toml`, telling a registry outage apart.
//!
//! PARITY: `scripts/ci/verify_uv_lock.py` @ `a6d60ed` (whole module, 161 lines).
//!
//! Run by the `Verify uv.lock is up-to-date` step of
//! `.github/workflows/repo-guards.yml`. The check re-resolves against PyPI
//! (network), so it is retried: a registry blip must not read as "lockfile
//! stale", while a genuinely stale lockfile fails every attempt
//! (deterministic). The backoff is 5/15/45s rather than a flat 10s, because
//! three attempts inside ~20s all land in the same blip.
//!
//! The check says "Request failed after N retries" when it cannot reach the
//! registry and "lockfile needs to be updated" when the lock is stale. Only
//! the second is the contributor's to fix, so an unreachable registry says so
//! instead of sending them to `hermes pm lock` with nothing to regenerate.
//! Writes the `uv-lockfile` review status (the `review_status.py` shape).
//!
//! An attempt that outlives the timeout is stopped, its partial log is still
//! printed, and it reports a timeout without retrying: three more such
//! attempts would outlive the job.
//!
//! Exit codes: 0 = in sync, 1 = stale lockfile, registry unreachable, or timed out.
//!
//! DIVERGENCES (test seams, same observable behavior):
//! - `run_check_with` / `verify_with` / `run_guard` take the check command,
//!   the output writer, the sleep function, the timeout, and the CI paths
//!   explicitly. The thin `run_check` / `verify` wrappers use the default
//!   command and process stdout, matching upstream's implicit
//!   `subprocess` / `sys.stdout` / `time.sleep`.
//! - A spawn failure (upstream would raise) is recorded in the log and
//!   reported as exit 1; the log text does not match the registry pattern,
//!   so `verify` treats it as deterministic (stale), fail-closed.
//! - `try_wait` I/O failure kills the child and reports exit 1.
//! - The timeout error line reports the passed timeout (`timeout.as_secs()`);
//!   upstream's `main` always passes the default, so the default run prints
//!   the same `600s` text.
//! - Review-status JSON is rendered with `serde_json` (compact, no spaces).
//!   All status strings are ASCII-only, so this matches Python's
//!   `json.dumps(..., separators=(",", ":"), ensure_ascii=True)` byte for byte.

use once_cell::sync::Lazy;
use regex::Regex;
use serde_json::Value;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// `python -m pm.build_env --source . --check-lock` as argv.
pub const CHECK_COMMAND: [&str; 6] =
    ["python", "-m", "pm.build_env", "--source", ".", "--check-lock"];

/// The check command as printed in warnings, errors, and the stale summary.
pub const CHECK_TEXT: &str = "python -m pm.build_env --source . --check-lock";

/// Backoff between attempts (upstream `RETRY_DELAYS = (5, 15, 45)`).
/// Only the first two entries are used: the third attempt breaks instead of
/// sleeping, matching upstream's `if attempt == ATTEMPTS: break`.
pub const RETRY_DELAYS_SECS: [u64; 3] = [5, 15, 45];

/// Upstream `ATTEMPTS = 3`.
pub const ATTEMPTS: usize = 3;

/// Under the job's 15-minute cap; the check itself takes seconds to a minute.
pub const CHECK_TIMEOUT: Duration = Duration::from_secs(600);

/// Review-status artifact name (upstream `ARTIFACT = "uv-lockfile"`).
pub const ARTIFACT: &str = "uv-lockfile";

static REGISTRY_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(
        r"(?i)Request failed after|Failed to fetch|error sending request|connection (reset|closed)|timed out",
    )
    .expect("registry unreachable regex")
});

/// True when check output shows the registry could not be reached
/// (upstream `REGISTRY_UNREACHABLE.search(...)`), case-insensitive.
pub fn is_registry_unreachable(text: &str) -> bool {
    REGISTRY_RE.is_match(text)
}

/// Upstream `CHECK_COMMAND` as an owned argv vector.
pub fn default_check_command() -> Vec<String> {
    CHECK_COMMAND.iter().map(|s| s.to_string()).collect()
}

/// Upstream verdict strings: `IN_SYNC, STALE, UNREACHABLE, TIMED_OUT`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    InSync,
    Stale,
    Unreachable,
    TimedOut,
}

impl Verdict {
    /// Upstream string value (`"in-sync"`, `"stale"`, `"unreachable"`, `"timed-out"`).
    pub fn as_str(self) -> &'static str {
        match self {
            Verdict::InSync => "in-sync",
            Verdict::Stale => "stale",
            Verdict::Unreachable => "unreachable",
            Verdict::TimedOut => "timed-out",
        }
    }
}

impl std::fmt::Display for Verdict {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Upstream `STALE_SUMMARY` (f-string with `{CHECK_TEXT}` interpolated).
pub fn stale_summary() -> String {
    format!(
        r#"## ❌ uv.lock is out of sync with pyproject.toml

**If this is a PR:** this check runs against the merged state
(your branch + current `main`), not just your branch.  If
`{}` passes locally, your branch is likely behind
`main` — recent changes to `pyproject.toml` on `main` aren't
reflected in your branch's `uv.lock` yet.

To fix, sync with main and regenerate the lockfile:

```bash
git fetch origin main
git rebase origin/main   # or `git merge origin/main`
hermes pm lock                  # regenerate against new pyproject.toml
git add uv.lock
git commit -m "chore: refresh uv.lock after syncing with main"
git push --force-with-lease  # drop --force-with-lease if you merged
```

**If you only changed pyproject.toml:** run `hermes pm lock` locally
and commit the result.

This check is blocking because the Docker image build uses
`uv sync --frozen --extra all`, which rejects stale lockfiles
— catching it here avoids a ~15 min failed docker run
on `main` post-merge.
"#,
        CHECK_TEXT
    )
}

/// One `{"kind": "action_required", ...}` result (upstream `review_status.action_required`
/// result dict; key order `kind, title, summary, [detail,] how_to_fix`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReviewResult {
    pub kind: String,
    pub title: String,
    pub summary: String,
    pub detail: Option<String>,
    pub how_to_fix: String,
}

/// One `{"source": ..., "results": [...]}` group.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReviewStatus {
    pub source: String,
    pub results: Vec<ReviewResult>,
}

/// Upstream `review_status.action_required(source, title, summary, how_to_fix, detail)`.
pub fn action_required(
    source: &str,
    title: &str,
    summary: &str,
    how_to_fix: &str,
    detail: Option<&str>,
) -> Vec<ReviewStatus> {
    vec![ReviewStatus {
        source: source.to_string(),
        results: vec![ReviewResult {
            kind: "action_required".to_string(),
            title: title.to_string(),
            summary: summary.to_string(),
            detail: detail.map(str::to_string),
            how_to_fix: how_to_fix.to_string(),
        }],
    }]
}

/// Upstream `UNREACHABLE_STATUS`.
pub fn unreachable_status() -> Vec<ReviewStatus> {
    action_required(
        "uv.lock check",
        "uv.lock check could not reach PyPI",
        &format!(
            "`{CHECK_TEXT}` could not reach the package registry after 3 attempts. \
             This is an infrastructure failure, not a stale lockfile."
        ),
        "Re-run the failed job. No change to `uv.lock` is needed.",
        None,
    )
}

/// Upstream `TIMEOUT_STATUS`.
pub fn timeout_status() -> Vec<ReviewStatus> {
    action_required(
        "uv.lock check",
        "uv.lock check timed out",
        &format!(
            "`{CHECK_TEXT}` ran longer than {}s and was stopped. \
             This is an infrastructure failure, not a stale lockfile.",
            CHECK_TIMEOUT.as_secs()
        ),
        "Re-run the failed job. No change to `uv.lock` is needed.",
        None,
    )
}

/// Upstream `STALE_STATUS`.
pub fn stale_status() -> Vec<ReviewStatus> {
    action_required(
        "uv.lock check",
        "uv.lock out of sync",
        "uv.lock is out of sync with pyproject.toml.",
        "Run `hermes pm lock` locally and commit the result. If on a PR, sync with main first:\n\
         ```\ngit fetch origin main\ngit rebase origin/main\nhermes pm lock\ngit add uv.lock\n\
         git commit -m \"chore: refresh uv.lock\"\n```\n",
        None,
    )
}

fn status_value(status: &[ReviewStatus]) -> Value {
    let groups: Vec<Value> = status
        .iter()
        .map(|group| {
            let results: Vec<Value> = group
                .results
                .iter()
                .map(|result| {
                    let mut obj = serde_json::Map::new();
                    obj.insert(
                        "kind".to_string(),
                        Value::String(result.kind.clone()),
                    );
                    obj.insert(
                        "title".to_string(),
                        Value::String(result.title.clone()),
                    );
                    obj.insert(
                        "summary".to_string(),
                        Value::String(result.summary.clone()),
                    );
                    if let Some(detail) = &result.detail {
                        obj.insert(
                            "detail".to_string(),
                            Value::String(detail.clone()),
                        );
                    }
                    obj.insert(
                        "how_to_fix".to_string(),
                        Value::String(result.how_to_fix.clone()),
                    );
                    Value::Object(obj)
                })
                .collect();
            let mut group_obj = serde_json::Map::new();
            group_obj.insert(
                "source".to_string(),
                Value::String(group.source.clone()),
            );
            group_obj.insert("results".to_string(), Value::Array(results));
            Value::Object(group_obj)
        })
        .collect();
    Value::Array(groups)
}

/// Upstream `review_status.status_line`: `review_status=<compact json>\n`.
pub fn status_line(status: &[ReviewStatus]) -> String {
    format!(
        "review_status={}\n",
        serde_json::to_string(&status_value(status)).expect("review status serializes")
    )
}

/// Upstream `review_status.publish(status, artifact)`: append the status line
/// to `$GITHUB_OUTPUT` and write it as the artifact file
/// `$RUNNER_TEMP/review-status/<artifact>/review-status.json`.
pub fn publish(
    status: &[ReviewStatus],
    artifact: &str,
    github_output: &Path,
    runner_temp: &Path,
) -> std::io::Result<()> {
    let line = status_line(status);
    {
        let mut fh = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(github_output)?;
        fh.write_all(line.as_bytes())?;
    }
    let dir = runner_temp.join("review-status").join(artifact);
    std::fs::create_dir_all(&dir)?;
    std::fs::write(dir.join("review-status.json"), line.as_bytes())?;
    Ok(())
}

/// Read the check log like upstream's
/// `log.read_text(encoding="utf-8-sig", errors="replace")`: strip a UTF-8
/// BOM, decode lossily.
fn read_log_lossy(log: &Path) -> String {
    match std::fs::read(log) {
        Ok(bytes) => {
            let slice: &[u8] = &bytes;
            let stripped = slice
                .strip_prefix(&[0xEFu8, 0xBB, 0xBF][..])
                .unwrap_or(slice);
            String::from_utf8_lossy(stripped).into_owned()
        }
        Err(_) => String::new(),
    }
}

/// One check attempt: exit code, or `None` when it timed out. Output goes to
/// `log` (truncated, stdout+stderr merged, stdin null), then the log bytes are
/// written to `out` (upstream prints the log to stdout either way).
pub fn run_check_with(
    log: &Path,
    timeout: Duration,
    command: &[String],
    out: &mut dyn Write,
) -> Option<i32> {
    let (program, args) = match command.split_first() {
        Some((program, args)) => (program, args),
        None => {
            let _ = std::fs::write(log, "verify_uv_lock: empty check command\n");
            let _ = out.write_all(b"verify_uv_lock: empty check command\n");
            let _ = out.flush();
            return Some(1);
        }
    };
    let log_file = match std::fs::File::create(log) {
        Ok(file) => file,
        Err(err) => {
            let _ = writeln!(
                out,
                "verify_uv_lock: cannot open log {}: {err}",
                log.display()
            );
            let _ = out.flush();
            return Some(1);
        }
    };
    let stderr_file = match log_file.try_clone() {
        Ok(file) => file,
        Err(err) => {
            let _ = writeln!(out, "verify_uv_lock: cannot clone log handle: {err}");
            let _ = out.flush();
            return Some(1);
        }
    };
    let mut cmd = Command::new(program);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::from(log_file))
        .stderr(Stdio::from(stderr_file));
    let mut child = match cmd.spawn() {
        Ok(child) => child,
        Err(err) => {
            let msg = format!("failed to spawn {}: {err}\n", command.join(" "));
            let _ = std::fs::write(log, msg.as_bytes());
            let _ = out.write_all(msg.as_bytes());
            let _ = out.flush();
            return Some(1);
        }
    };
    let deadline = Instant::now() + timeout;
    let code: Option<i32> = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status.code().unwrap_or(-1)),
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    break None;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                break Some(1);
            }
        }
    };
    if let Ok(bytes) = std::fs::read(log) {
        let _ = out.write_all(&bytes);
    }
    let _ = out.flush();
    code
}

/// Upstream `run_check` with the default command and process stdout.
pub fn run_check(log: &Path, timeout: Duration) -> Option<i32> {
    let command = default_check_command();
    let stdout = std::io::stdout();
    let mut handle = stdout.lock();
    run_check_with(log, timeout, &command, &mut handle)
}

/// Upstream `verify`: `IN_SYNC`, `STALE`, `UNREACHABLE`, or `TIMED_OUT` after
/// up to three attempts. Registry failures print a `::warning::` and sleep
/// before retrying; a deterministic failure returns stale immediately.
pub fn verify_with(
    log: &Path,
    command: &[String],
    out: &mut dyn Write,
    sleep: &mut dyn FnMut(Duration),
    timeout: Duration,
) -> Verdict {
    for attempt in 1..=ATTEMPTS {
        match run_check_with(log, timeout, command, out) {
            None => return Verdict::TimedOut,
            Some(0) => return Verdict::InSync,
            Some(_) => {
                if !is_registry_unreachable(&read_log_lossy(log)) {
                    return Verdict::Stale;
                }
                if attempt == ATTEMPTS {
                    break;
                }
                let delay_secs = RETRY_DELAYS_SECS[attempt - 1];
                let _ = writeln!(
                    out,
                    "::warning::{CHECK_TEXT} could not reach the registry (attempt {attempt}); retrying in {delay_secs}s"
                );
                let _ = out.flush();
                sleep(Duration::from_secs(delay_secs));
            }
        }
    }
    Verdict::Unreachable
}

/// Upstream `verify` with the default command and process stdout.
pub fn verify(
    log: &Path,
    sleep: &mut dyn FnMut(Duration),
    timeout: Duration,
) -> Verdict {
    let command = default_check_command();
    let stdout = std::io::stdout();
    let mut handle = stdout.lock();
    verify_with(log, &command, &mut handle, sleep, timeout)
}

/// Upstream `main` with explicit CI paths: returns the process exit code
/// (0 = in sync, 1 = stale, unreachable, or timed out).
pub fn run_guard(
    runner_temp: &Path,
    step_summary: &Path,
    github_output: &Path,
    out: &mut dyn Write,
    sleep: &mut dyn FnMut(Duration),
    timeout: Duration,
    command: &[String],
) -> i32 {
    let log = runner_temp.join("lock-check.log");
    match verify_with(&log, command, out, sleep, timeout) {
        Verdict::TimedOut => {
            let _ = writeln!(
                out,
                "::error title=uv.lock check timed out::Stopped after {}s — infrastructure failure, not a stale lockfile. Re-run the job.",
                timeout.as_secs()
            );
            let _ = out.flush();
            let _ = publish(&timeout_status(), ARTIFACT, github_output, runner_temp);
            1
        }
        Verdict::Unreachable => {
            let _ = writeln!(
                out,
                "::error title=uv.lock check could not reach PyPI::Registry unreachable after 3 attempts — infrastructure failure, not a stale lockfile. Re-run the job."
            );
            let _ = out.flush();
            let _ = publish(&unreachable_status(), ARTIFACT, github_output, runner_temp);
            1
        }
        Verdict::Stale => {
            if let Ok(mut fh) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(step_summary)
            {
                let _ = fh.write_all(stale_summary().as_bytes());
            }
            let _ = writeln!(
                out,
                "::error title=uv.lock out of sync::Run `hermes pm lock` locally and commit the result. If on a PR, sync with main first."
            );
            let _ = out.flush();
            let _ = publish(&stale_status(), ARTIFACT, github_output, runner_temp);
            1
        }
        Verdict::InSync => {
            let _ = publish(&[], ARTIFACT, github_output, runner_temp);
            0
        }
    }
}
