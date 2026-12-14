//! Strict CI aggregate gate shared by `ci.yaml` and the stable orchestrator.
//!
//! PARITY: `scripts/ci/required_results.py` @ a6d60ed (261 LOC, whole module).
//! Behavior tests: upstream `tests/ci/test_required_results.py`.
//!
//! Input is the JSON `toJSON(needs)` of the all-checks-pass job. Failures
//! always fail. A skipped or missing update/E2E consumer also fails whenever
//! `detect.outputs` selects its lane. Other skips additionally fail in
//! release mode unless the job is in [`EXCLUDED_JOBS`] (the deferred Desktop
//! E2E). The OSV scan is advisory in its findings only — its execution is
//! required.
//!
//! `--allow-superseded` (pull_request runs only, never release): delegation
//! only points forward to a run that started strictly later
//! (`run_started_at`, ties broken by the higher run id), so it is acyclic.
//! Only a run's first executed attempt may delegate: attempt 1, or attempt 2
//! of a fork run whose attempt 1 only waited for approval.
//!
//! DOCUMENTED DIVERGENCES:
//! - Network I/O lives behind a caller-supplied `fetch` closure; the default
//!   [`github_get`] uses the workspace `reqwest` blocking client (rustls,
//!   30s timeout, `Accept: application/vnd.github+json`, `Bearer` token from
//!   `GH_TOKEN`/`GITHUB_TOKEN`) where Python uses `urllib`. Headers, timeout,
//!   JSON decoding, and fail-closed errors match the observable contract.
//! - There is no process `main` here; stdin/stdout/`GITHUB_OUTPUT` handling
//!   is split into [`parse_needs`], [`evaluate_gate`], [`compact_json`],
//!   [`needs_json_line`], [`append_github_output_line`], [`render_report`],
//!   [`visible_report_lines`], [`duplicate_notice`], [`success_line`], and
//!   [`gate_exit_code`] so the CI wrapper owns I/O. Strings and exit codes
//!   match upstream `main`.
//! - [`compact_json`] renders with Python `json.dumps` separators (`, ` and
//!   `: `) instead of `serde_json`'s compact form; object key order follows
//!   the sorted map (JSON object order is insignificant; `failed` and
//!   `allowed_skips` are sorted exactly like upstream).
//! - A null/missing `result` maps to `""` in [`compact_results`] (the
//!   annotated `str` contract) and to `"unknown"` in [`render_report`]
//!   (the upstream missing-key default); an explicit JSON null can never
//!   pass as success or as an allowed skip, the same fail-closed outcome.
//! - Query encoding is minimal RFC 3986 (unreserved only); `head_sha` and
//!   `event` values are safe, so the bytes match `urllib.parse.urlencode`.
//! - GitHub numeric ids use `i64`; a boolean id never qualifies (ids are
//!   never booleans on the wire).

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

/// The deferred Desktop E2E: the only skip a strict run tolerates.
pub const DEFERRED_JOBS: &[&str] = &["e2e-desktop"];

/// Skips tolerated in release mode (equals [`DEFERRED_JOBS`]).
pub const EXCLUDED_JOBS: &[&str] = &["e2e-desktop"];

/// `GITHUB_OUTPUT` / stdout key carrying the compact `{job: result}` JSON.
pub const NEEDS_JSON_OUTPUT: &str = "needs-json";

/// Jobs whose skip/miss fails only when `detect.outputs` selects their lane.
pub const UPDATE_CONSUMER_LANES: &[(&str, &[&str])] = &[
    ("tests", &["python", "e2e", "e2e_upgrade"]),
    (
        "tests-os",
        &["python", "desktop_updater", "e2e", "e2e_upgrade"],
    ),
    ("e2e-desktop-update", &["e2e_desktop_update"]),
    ("remote-backends", &["remote_backends"]),
    ("catalog-tests", &["catalog"]),
];

/// Statuses that count as a live twin for `--allow-superseded`.
pub const LIVE_STATUSES: &[&str] = &["queued", "in_progress", "waiting", "pending", "requested"];

/// Reusable-workflow runs read per page; at most [`MAX_RUN_PAGES`] pages.
pub const RUNS_PER_PAGE: usize = 100;

/// Page bound for the duplicate-run listing.
pub const MAX_RUN_PAGES: u32 = 10;

/// One `needs` entry: the job result plus the `detect.outputs` lane map.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct JobEntry {
    /// The GitHub `result` string (`None` when missing, null, or non-string).
    pub result: Option<String>,
    /// `outputs` object; empty when missing or not an object.
    pub outputs: BTreeMap<String, Value>,
}

impl JobEntry {
    /// Build from a decoded JSON value (`null`/non-object becomes empty,
    /// mirroring Python's `(info or {})`).
    pub fn from_value(value: &Value) -> Self {
        match value {
            Value::Object(map) => {
                let result = map
                    .get("result")
                    .and_then(|v| v.as_str())
                    .map(str::to_string);
                let outputs = match map.get("outputs") {
                    Some(Value::Object(out)) => {
                        out.iter().map(|(k, v)| (k.clone(), v.clone())).collect()
                    }
                    _ => BTreeMap::new(),
                };
                Self { result, outputs }
            }
            _ => Self::default(),
        }
    }

    /// Convenience constructor for tests and wrappers.
    pub fn with_result(result: Option<&str>, outputs: BTreeMap<String, Value>) -> Self {
        Self {
            result: result.map(str::to_string),
            outputs,
        }
    }
}

/// Verdict for a `needs` context.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Verdict {
    pub ok: bool,
    /// Every non-success, non-allowed entry, sorted.
    pub failed: Vec<String>,
    /// Skips tolerated by the mode, sorted.
    pub allowed_skips: Vec<String>,
}

/// Parse a decoded `toJSON(needs)` value into entries (`null`/non-object is
/// the empty map, which fails closed as `<no-needs>`).
pub fn parse_needs(value: &Value) -> BTreeMap<String, JobEntry> {
    match value {
        Value::Object(map) => map
            .iter()
            .map(|(k, v)| (k.clone(), JobEntry::from_value(v)))
            .collect(),
        _ => BTreeMap::new(),
    }
}

/// Whether a `detect.outputs` value selects its lane (`"true"` or `true`).
fn is_lane_selected(value: Option<&Value>) -> bool {
    matches!(value, Some(Value::String(s)) if s == "true")
        || matches!(value, Some(Value::Bool(true)))
}

/// Verdict for a `needs` context; see the module docs.
pub fn evaluate_gate(needs: &BTreeMap<String, JobEntry>, release: bool) -> Verdict {
    let lanes: BTreeMap<String, Value> = needs
        .get("detect")
        .map(|entry| entry.outputs.clone())
        .unwrap_or_default();
    let mut required: BTreeSet<String> = BTreeSet::new();
    for (job, keys) in UPDATE_CONSUMER_LANES {
        if keys.iter().any(|key| is_lane_selected(lanes.get(*key))) {
            required.insert((*job).to_string());
        }
    }
    let mut failed: Vec<String> = Vec::new();
    let mut allowed_skips: Vec<String> = Vec::new();
    if needs.is_empty() {
        failed.push("<no-needs>".to_string());
    }
    for job in &required {
        if !needs.contains_key(job) {
            failed.push(job.clone());
        }
    }
    for (name, entry) in needs {
        match entry.result.as_deref() {
            Some("success") => {}
            Some("skipped")
                if !required.contains(name)
                    && (!release || EXCLUDED_JOBS.contains(&name.as_str())) =>
            {
                allowed_skips.push(name.clone());
            }
            _ => failed.push(name.clone()),
        }
    }
    failed.sort();
    allowed_skips.sort();
    let ok = failed.is_empty();
    Verdict {
        ok,
        failed,
        allowed_skips,
    }
}

/// Evaluate a decoded JSON `needs` value directly (stdin-shaped).
pub fn evaluate_value_needs(value: &Value, release: bool) -> Verdict {
    evaluate_gate(&parse_needs(value), release)
}

/// True when the gate failed solely because jobs were `cancelled`.
pub fn only_cancellations(needs: &BTreeMap<String, JobEntry>, verdict: &Verdict) -> bool {
    !verdict.failed.is_empty()
        && verdict.failed.iter().all(|name| {
            needs
                .get(name)
                .and_then(|entry| entry.result.as_deref())
                == Some("cancelled")
        })
}

/// `{job_name: result}` for every entry, for the PR comment assembler.
pub fn compact_results(needs: &BTreeMap<String, JobEntry>) -> BTreeMap<String, String> {
    needs
        .iter()
        .map(|(name, entry)| (name.clone(), entry.result.clone().unwrap_or_default()))
        .collect()
}

/// Python `json.dumps` rendering of the compact map (`", "`/`": "`).
pub fn compact_json(compact: &BTreeMap<String, String>) -> String {
    let mut out = String::from("{");
    let mut first = true;
    for (key, value) in compact {
        if !first {
            out.push_str(", ");
        }
        first = false;
        let key_json = serde_json::to_string(key).unwrap_or_else(|_| "\"\"".to_string());
        let value_json = serde_json::to_string(value).unwrap_or_else(|_| "\"\"".to_string());
        out.push_str(&key_json);
        out.push_str(": ");
        out.push_str(&value_json);
    }
    out.push('}');
    out
}

/// The `needs-json=<json>` line printed to stdout and `GITHUB_OUTPUT`.
pub fn needs_json_line(compact: &BTreeMap<String, String>) -> String {
    format!("{NEEDS_JSON_OUTPUT}={}", compact_json(compact))
}

/// Append the `needs-json` line to `$GITHUB_OUTPUT` when set and non-empty.
pub fn append_github_output_line(line: &str) -> std::io::Result<()> {
    if let Ok(path) = std::env::var("GITHUB_OUTPUT") {
        if !path.is_empty() {
            use std::io::Write as _;
            let mut file = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(path)?;
            file.write_all(line.as_bytes())?;
            if !line.ends_with('\n') {
                file.write_all(b"\n")?;
            }
        }
    }
    Ok(())
}

/// Per-job lines plus `::error::` annotations for the failed set.
pub fn render_report(needs: &BTreeMap<String, JobEntry>, verdict: &Verdict) -> Vec<String> {
    let mut lines: Vec<String> = Vec::with_capacity(needs.len() + 1);
    for (name, entry) in needs {
        let result = entry.result.as_deref().unwrap_or("unknown");
        let icon = match result {
            "success" => "✅",
            "skipped" => "⏭️",
            _ => "❌",
        };
        lines.push(format!("{icon} {name}: {result}"));
    }
    if !verdict.failed.is_empty() {
        lines.push(format!(
            "::error::{} job(s) failed: {}",
            verdict.failed.len(),
            verdict.failed.join(", ")
        ));
    }
    lines
}

/// Report lines with `::error::` lines suppressed once a duplicate carries
/// the verdict (upstream `main` print loop).
pub fn visible_report_lines(report: &[String], duplicate: Option<i64>) -> Vec<String> {
    if duplicate.is_none() {
        return report.to_vec();
    }
    report
        .iter()
        .filter(|line| !line.starts_with("::error::"))
        .cloned()
        .collect()
}

/// `::notice::` line for a delegated pass.
pub fn duplicate_notice(duplicate: i64) -> String {
    format!(
        "::notice::Cancelled duplicate run: run {duplicate} on the same head SHA \
carries the required verdict"
    )
}

/// Success line printed when the verdict passes without delegation.
pub fn success_line(release: bool) -> &'static str {
    if release {
        "All checks passed"
    } else {
        "All checks passed (or were skipped)"
    }
}

/// CLI flags for the gate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GateArgs {
    pub release: bool,
    pub allow_superseded: bool,
}

/// Parse `--release` / `--allow-superseded` (`Err` maps to exit 2).
pub fn parse_gate_args(args: &[String]) -> Result<GateArgs, String> {
    let mut release = false;
    let mut allow_superseded = false;
    for arg in args {
        match arg.as_str() {
            "--release" => release = true,
            "--allow-superseded" => allow_superseded = true,
            other => return Err(format!("unexpected argument: {other}")),
        }
    }
    if release && allow_superseded {
        return Err("--allow-superseded never applies to release runs".to_string());
    }
    Ok(GateArgs {
        release,
        allow_superseded,
    })
}

/// Process exit code for a verdict with an optional superseding duplicate.
pub fn gate_exit_code(verdict: &Verdict, duplicate: Option<i64>) -> i32 {
    if duplicate.is_some() || verdict.ok {
        0
    } else {
        1
    }
}

/// Lookup failure line printed before the report (fail-closed path).
pub fn lookup_failure_message(error: &impl std::fmt::Display) -> String {
    format!("Superseding-run lookup failed, keeping the failure: {error}")
}

fn json_i64(value: &Value) -> Option<i64> {
    value.as_i64().or_else(|| {
        value
            .as_u64()
            .and_then(|v| i64::try_from(v).ok())
    })
}

/// When the run's current attempt entered the concurrency group (ties: higher id).
pub fn entry_order(run: &Value) -> Option<(String, i64)> {
    let started = run.get("run_started_at")?.as_str()?.to_string();
    let id = json_i64(run.get("id")?)?;
    Some((started, id))
}

/// The pushed branch and repository; both duplicates of one push share them.
pub fn head_identity(run: &Value) -> Option<(String, i64)> {
    let branch = run.get("head_branch")?.as_str()?.to_string();
    let repo = run.get("head_repository")?;
    let repo_id = match repo {
        Value::Object(map) => json_i64(map.get("id")?)?,
        _ => return None,
    };
    Some((branch, repo_id))
}

/// Id of a later live or successful run of `own`'s workflow on its head SHA.
pub fn find_superseding_run(own: &Value, runs: &[Value]) -> Option<i64> {
    let own_order = entry_order(own)?;
    let own_head = head_identity(own)?;
    for run in runs {
        let order = match entry_order(run) {
            Some(order) if order > own_order => order,
            _ => continue,
        };
        if ["workflow_id", "head_sha", "event"]
            .iter()
            .any(|key| run.get(*key) != own.get(*key))
        {
            continue;
        }
        if head_identity(run) != Some(own_head.clone()) {
            continue;
        }
        let status = run.get("status").and_then(|v| v.as_str()).unwrap_or("");
        if LIVE_STATUSES.contains(&status) {
            return Some(order.1);
        }
        if status == "completed"
            && run
                .get("conclusion")
                .and_then(|v| v.as_str())
                == Some("success")
        {
            return Some(order.1);
        }
    }
    None
}

/// Transport failures for the GitHub API fetch.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum FetchError {
    /// HTTP/client failure (never carries the token).
    #[error("transport: {0}")]
    Transport(String),
    /// Non-2xx response.
    #[error("http status {0}: {1}")]
    Status(u16, String),
    /// JSON decode failure.
    #[error("json: {0}")]
    Json(String),
}

/// Fail-closed lookup failures for the duplicate-run search.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LookupError {
    /// Required `GITHUB_*` variable missing.
    #[error("missing env: {0}")]
    Env(String),
    /// `GITHUB_RUN_ID` is not an integer.
    #[error("invalid run id: {0}")]
    RunId(String),
    /// API fetch failure.
    #[error("fetch: {0}")]
    Fetch(#[from] FetchError),
    /// Unexpected response shape.
    #[error("shape: {0}")]
    Shape(String),
}

fn url_encode(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// Look up this run and its duplicates for `repo`/`run_id`.
///
/// Runs are filtered server-side to this head SHA and event and read page by
/// page (at most [`MAX_RUN_PAGES`]) until a successor qualifies or they end.
pub fn superseding_run_id_for<F>(
    repo: &str,
    run_id: i64,
    fetch: F,
) -> Result<Option<i64>, LookupError>
where
    F: Fn(&str) -> Result<Value, FetchError>,
{
    let own = fetch(&format!("repos/{repo}/actions/runs/{run_id}"))?;
    if !own.is_object() {
        return Err(LookupError::Shape("own run is not an object".to_string()));
    }
    let own_id = own
        .get("id")
        .and_then(json_i64)
        .ok_or_else(|| LookupError::Shape("own run missing id".to_string()))?;
    let run_attempt = own
        .get("run_attempt")
        .and_then(json_i64)
        .ok_or_else(|| LookupError::Shape("own run missing run_attempt".to_string()))?;
    if run_attempt != 1 {
        if run_attempt != 2 {
            return Ok(None);
        }
        let attempt1 =
            fetch(&format!("repos/{repo}/actions/runs/{own_id}/attempts/1"))?;
        let conclusion = attempt1
            .get("conclusion")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        if conclusion != "action_required" {
            return Ok(None);
        }
    }
    let workflow_id = own
        .get("workflow_id")
        .and_then(json_i64)
        .ok_or_else(|| LookupError::Shape("own run missing workflow_id".to_string()))?;
    let head_sha = own
        .get("head_sha")
        .and_then(|v| v.as_str())
        .ok_or_else(|| LookupError::Shape("own run missing head_sha".to_string()))?;
    let event = own
        .get("event")
        .and_then(|v| v.as_str())
        .ok_or_else(|| LookupError::Shape("own run missing event".to_string()))?;
    let base = format!("repos/{repo}/actions/workflows/{workflow_id}/runs");
    for page in 1..=MAX_RUN_PAGES {
        let query = format!(
            "head_sha={}&event={}&per_page={}&page={}",
            url_encode(head_sha),
            url_encode(event),
            RUNS_PER_PAGE,
            page
        );
        let page_value = fetch(&format!("{base}?{query}"))?;
        if !page_value.is_object() {
            return Err(LookupError::Shape(
                "runs page is not an object".to_string(),
            ));
        }
        let runs: Vec<Value> = match page_value.get("workflow_runs") {
            None | Some(Value::Null) => Vec::new(),
            Some(Value::Array(items)) => items.clone(),
            Some(_) => {
                return Err(LookupError::Shape(
                    "workflow_runs is not a list".to_string(),
                ));
            }
        };
        if let Some(found) = find_superseding_run(&own, &runs) {
            return Ok(Some(found));
        }
        if runs.len() < RUNS_PER_PAGE {
            break;
        }
    }
    Ok(None)
}

/// Look up this run (`GITHUB_REPOSITORY`/`GITHUB_RUN_ID`) and its duplicates.
pub fn superseding_run_id<F>(fetch: F) -> Result<Option<i64>, LookupError>
where
    F: Fn(&str) -> Result<Value, FetchError>,
{
    let repo = std::env::var("GITHUB_REPOSITORY")
        .map_err(|_| LookupError::Env("GITHUB_REPOSITORY".to_string()))?;
    let run_id_text = std::env::var("GITHUB_RUN_ID")
        .map_err(|_| LookupError::Env("GITHUB_RUN_ID".to_string()))?;
    let run_id: i64 = run_id_text
        .trim()
        .parse()
        .map_err(|_| LookupError::RunId(run_id_text.clone()))?;
    superseding_run_id_for(&repo, run_id, fetch)
}

/// Default GitHub API fetch (`GITHUB_API_URL`, `GH_TOKEN`/`GITHUB_TOKEN`).
///
/// Errors never carry the token; only the URL and status are reported.
pub fn github_get(path: &str) -> Result<Value, FetchError> {
    let api = std::env::var("GITHUB_API_URL")
        .unwrap_or_else(|_| "https://api.github.com".to_string());
    let api = api.trim_end_matches('/').to_string();
    let url = format!("{api}/{}", path.trim_start_matches('/'));
    let client = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(30))
        .build()
        .map_err(|e| FetchError::Transport(e.to_string()))?;
    let mut request = client
        .get(&url)
        .header("Accept", "application/vnd.github+json");
    let token = std::env::var("GH_TOKEN")
        .ok()
        .filter(|v| !v.is_empty())
        .or_else(|| {
            std::env::var("GITHUB_TOKEN")
                .ok()
                .filter(|v| !v.is_empty())
        });
    if let Some(token) = token {
        request = request.header("Authorization", format!("Bearer {token}"));
    }
    let response = request
        .send()
        .map_err(|e| FetchError::Transport(e.to_string()))?;
    let status = response.status();
    if !status.is_success() {
        return Err(FetchError::Status(
            status.as_u16(),
            format!("GET {url} failed: {status}"),
        ));
    }
    response
        .json::<Value>()
        .map_err(|e| FetchError::Json(e.to_string()))
}
