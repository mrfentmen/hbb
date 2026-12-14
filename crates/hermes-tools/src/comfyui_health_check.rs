//! One-stop ComfyUI environment health check, ported from
//! `optional-skills/creative/comfyui/scripts/health_check.py` @ a6d60ed
//! (223 LOC, missing).
//!
//! Upstream is a stdlib-only CLI that runs the verification checklist:
//! comfy-cli on PATH, server reachable (`/system_stats`), at least one
//! checkpoint installed, optional workflow deps via `check_deps`, and an
//! optional tiny submit-and-cancel smoke test via `ComfyRunner`.
//!
//! SEAM (documented): the live HTTP fetch is behind caller-supplied
//! closures. `server_status` / `checkpoint_status` / `smoke_test` use the
//! workspace `reqwest` blocking client; the `*_with_*` variants take a
//! `fetch` / `submit` / `cancel` closure so tests use recorded fixtures and
//! never touch the network. The `check_deps` / `ComfyRunner` sibling imports
//! are likewise caller-supplied (`WorkflowCheck`, `SubmitOutcome`); this
//! module never imports another lane.
//!
//! DOCUMENTED DIVERGENCES:
//! - Upstream `shutil.which` PATH probing is matched with an executable-bit
//!   check on unix (same rule as `working_diff` / `env_probe`).
//! - Upstream `r.text()[:200]` slices 200 chars; [`truncate_preview`] takes
//!   200 chars on char boundaries.
//! - Upstream `json.loads(... )` failure in `checkpoint_status` falls back
//!   to an empty set while staying queryable; [`checkpoint_status_from`]
//!   does the same.
//! - `client_id` for submit uses the same `/dev/urandom` v4 UUID helper as
//!   `debug_helpers` (no `uuid` crate in this crate).

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{json, Value};

/// Upstream `DEFAULT_LOCAL_HOST`.
pub const DEFAULT_LOCAL_HOST: &str = "http://127.0.0.1:8188";
/// Upstream `ENV_API_KEY` (name only, never a secret value).
pub const ENV_API_KEY: &str = "COMFY_CLOUD_API_KEY";
/// Upstream `http_get(..., retries=2, timeout=10)` for `/system_stats`.
pub const SERVER_TIMEOUT_SECS: u64 = 10;
/// Upstream `http_get(..., retries=2, timeout=15)` for `/models/checkpoints`.
pub const CHECKPOINT_TIMEOUT_SECS: u64 = 15;
/// Upstream `ComfyRunner.submit` POST timeout (run_workflow.py).
pub const SUBMIT_TIMEOUT_SECS: u64 = 120;
/// Upstream `ComfyRunner.cancel` POST path (default 60 s timeout in _common).
pub const CANCEL_TIMEOUT_SECS: u64 = 60;
/// Upstream GET retry count used by both probes.
pub const PROBE_RETRIES: u32 = 2;
/// Upstream `r.text()[:200]` body preview length.
pub const BODY_PREVIEW_CHARS: usize = 200;
/// Upstream `sorted(models)[:5]`.
pub const FIRST_FEW_LIMIT: usize = 5;

/// Cloud suffixes from `_common.py` @ a6d60ed.
pub const CLOUD_DOMAIN_SUFFIX: &str = ".comfy.org";
/// Cloud exact host from `_common.py` @ a6d60ed.
pub const CLOUD_DOMAIN_EXACT: &str = "cloud.comfy.org";

// ---------------------------------------------------------------------------
// URL helpers (port of _common.resolve_url family, scoped to health_check)
// ---------------------------------------------------------------------------

fn hostname_of(host: &str) -> String {
    let with_scheme = if host.contains("://") {
        host.to_string()
    } else {
        format!("http://{host}")
    };
    let after_scheme = with_scheme.split_once("://").map(|(_, r)| r).unwrap_or("");
    let hostport = after_scheme
        .split_once('/')
        .map(|(h, _)| h)
        .unwrap_or(after_scheme);
    let hostname = hostport
        .split_once('@')
        .map(|(_, h)| h)
        .unwrap_or(hostport);
    let hostname = hostname.split_once(':').map(|(h, _)| h).unwrap_or(hostname);
    hostname.to_lowercase()
}

/// Port of `_common.is_cloud_host`.
pub fn is_cloud_host(host: &str) -> bool {
    let hostname = hostname_of(host);
    if hostname == CLOUD_DOMAIN_EXACT {
        return true;
    }
    hostname.ends_with(CLOUD_DOMAIN_SUFFIX)
}

/// Port of `_common.cloud_endpoint` (rename map only).
pub fn cloud_endpoint(path: &str) -> String {
    if path.starts_with("/history") && !path.starts_with("/history_v2") {
        return format!("/history_v2{}", &path["/history".len()]);
    }
    if path.starts_with("/models/") {
        return format!("/experiment/models/{}", &path["/models/".len()]);
    }
    if path == "/models" {
        return "/experiment/models".to_string();
    }
    path.to_string()
}

/// Port of `_common.build_cloud_aware_url` with an explicit cloud flag.
pub fn build_cloud_aware_url(base: &str, path: &str, cloud: bool) -> String {
    let base = base.trim_end_matches('/');
    let mut p = path.to_string();
    if !p.starts_with('/') {
        p.insert(0, '/');
    }
    if cloud && !p.starts_with("/api/") {
        p = format!("/api{p}");
    }
    format!("{base}{p}")
}

/// Port of `_common.resolve_url` with an explicit cloud flag.
pub fn resolve_url_for_cloud(base: &str, path: &str, is_cloud: bool) -> String {
    let mut p = path.to_string();
    if is_cloud {
        p = cloud_endpoint(&p);
    }
    build_cloud_aware_url(base, &p, is_cloud)
}

/// Port of `_common.resolve_url` (auto cloud detection).
pub fn resolve_url(base: &str, path: &str) -> String {
    let cloud = is_cloud_host(base);
    resolve_url_for_cloud(base, path, cloud)
}

// ---------------------------------------------------------------------------
// API key + headers
// ---------------------------------------------------------------------------

/// Pure core of `_common.resolve_api_key`: explicit flag wins, otherwise the
/// env value; strips whitespace and surrounding single/double quotes.
pub fn resolve_api_key_with_env(
    explicit: Option<&str>,
    env_value: Option<&str>,
) -> Option<String> {
    let val = match explicit {
        Some(v) => Some(v.to_string()),
        None => env_value.map(str::to_string),
    }?;
    let val = val.trim().trim_matches('\'').trim_matches('"').trim();
    if val.is_empty() {
        return None;
    }
    Some(val.to_string())
}

/// Read the key like upstream: CLI flag else `$COMFY_CLOUD_API_KEY`.
pub fn resolve_api_key(explicit: Option<&str>) -> Option<String> {
    if let Some(v) = explicit {
        return resolve_api_key_with_env(Some(v), None);
    }
    let env = std::env::var(ENV_API_KEY).ok();
    resolve_api_key_with_env(None, env.as_deref())
}

/// Headers dict upstream builds (`{"X-API-Key": key}` when set).
pub fn headers_for(api_key: Option<&str>) -> HashMap<String, String> {
    let mut headers = HashMap::new();
    if let Some(key) = api_key {
        headers.insert("X-API-Key".to_string(), key.to_string());
    }
    headers
}

// ---------------------------------------------------------------------------
// Model list + workflow format helpers
// ---------------------------------------------------------------------------

/// Port of `_common.parse_model_list`: local list of strings vs cloud list
/// of `{name|filename|path}` dicts; non-lists yield the empty set.
pub fn parse_model_list(payload: &Value) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let list = match payload.as_array() {
        Some(list) => list,
        None => return out,
    };
    for item in list {
        if let Some(s) = item.as_str() {
            out.insert(s.to_string());
        } else if let Some(obj) = item.as_object() {
            for key in ["name", "filename", "path"] {
                if let Some(s) = obj.get(key).and_then(|v| v.as_str()) {
                    out.insert(s.to_string());
                    break;
                }
            }
        }
    }
    out
}

/// Port of `_common.is_api_format`.
pub fn is_api_format(workflow: &Value) -> bool {
    let obj = match workflow.as_object() {
        Some(obj) => obj,
        None => return false,
    };
    if obj.contains_key("nodes") && obj.contains_key("links") {
        return false;
    }
    obj.values().any(|v| {
        v.as_object()
            .is_some_and(|node| node.contains_key("class_type"))
    })
}

/// Port of `_common.unwrap_workflow` with verbatim error text.
pub fn unwrap_workflow(payload: &Value) -> Result<Value, String> {
    if is_api_format(payload) {
        return Ok(payload.clone());
    }
    if let Some(obj) = payload.as_object() {
        if let Some(prompt) = obj.get("prompt") {
            if is_api_format(prompt) {
                return Ok(prompt.clone());
            }
        }
        if obj.contains_key("nodes") && obj.contains_key("links") {
            return Err("Workflow is in editor format (has top-level 'nodes' and 'links' arrays). Re-export from ComfyUI using 'Workflow → Export (API)' (newer UI) or 'Save (API Format)' (older UI).".to_string());
        }
    }
    Err(
        "Workflow is not in API format. Each top-level entry must have a 'class_type' field."
            .to_string(),
    )
}

/// Upstream `r.text()[:200]` on char boundaries.
pub fn truncate_preview(text: &str) -> String {
    text.chars().take(BODY_PREVIEW_CHARS).collect()
}

// ---------------------------------------------------------------------------
// HTTP outcome + CLI status
// ---------------------------------------------------------------------------

/// Minimal GET outcome used by the status builders.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpOutcome {
    pub status: u16,
    pub body: Vec<u8>,
}

impl HttpOutcome {
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }

    pub fn json(&self) -> Result<Value, String> {
        serde_json::from_slice(&self.body).map_err(|e| e.to_string())
    }
}

fn real_http_get(
    url: &str,
    headers: &HashMap<String, String>,
    timeout_secs: u64,
    retries: u32,
) -> Result<HttpOutcome, String> {
    let attempts = retries.max(1);
    let mut last_err = String::new();
    for _ in 0..attempts {
        match real_http_get_once(url, headers, timeout_secs) {
            Ok(outcome) => return Ok(outcome),
            Err(e) => {
                last_err = e;
            }
        }
    }
    Err(last_err)
}

fn real_http_get_once(
    url: &str,
    headers: &HashMap<String, String>,
    timeout_secs: u64,
) -> Result<HttpOutcome, String> {
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(timeout_secs))
        .build()
        .map_err(|e| truncate_preview(&e.to_string()))?;
    let mut request = client.get(url);
    for (key, value) in headers {
        request = request.header(key.as_str(), value.as_str());
    }
    let response = request.send().map_err(|e| truncate_preview(&e.to_string()))?;
    let status = response.status().as_u16();
    let body = response
        .bytes()
        .map(|b| b.to_vec())
        .unwrap_or_default();
    Ok(HttpOutcome { status, body })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComfyCliStatus {
    pub available: bool,
    pub method: Option<String>,
    pub path: Option<String>,
    pub hint: Option<String>,
}

impl ComfyCliStatus {
    pub fn to_json(&self) -> Value {
        let mut obj = serde_json::Map::new();
        obj.insert("available".to_string(), Value::Bool(self.available));
        if let Some(method) = &self.method {
            obj.insert("method".to_string(), Value::String(method.clone()));
        }
        if let Some(path) = &self.path {
            obj.insert("path".to_string(), Value::String(path.clone()));
        }
        if let Some(hint) = &self.hint {
            obj.insert("hint".to_string(), Value::String(hint.clone()));
        }
        Value::Object(obj)
    }
}

fn which_binary(binary: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        let cand = dir.join(binary);
        if cand.is_file() {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let exec = std::fs::metadata(&cand)
                    .map(|m| m.permissions().mode() & 0o111 != 0)
                    .unwrap_or(false);
                if exec {
                    return Some(cand);
                }
            }
            #[cfg(not(unix))]
            {
                return Some(cand);
            }
        }
    }
    None
}

/// Port of `comfy_cli_status` with an injectable `which` probe.
pub fn comfy_cli_status_with_which(
    which: &dyn Fn(&str) -> Option<String>,
) -> ComfyCliStatus {
    if let Some(path) = which("comfy") {
        return ComfyCliStatus {
            available: true,
            method: Some("comfy".to_string()),
            path: Some(path),
            hint: None,
        };
    }
    if which("uvx").is_some() {
        return ComfyCliStatus {
            available: true,
            method: Some("uvx".to_string()),
            path: None,
            hint: Some("Invoke as `uvx --from comfy-cli comfy ...`".to_string()),
        };
    }
    ComfyCliStatus {
        available: false,
        method: None,
        path: None,
        hint: Some("Install with: pipx install comfy-cli (or `pip install comfy-cli`)".to_string()),
    }
}

/// Live `comfy_cli_status` (real PATH probe).
pub fn comfy_cli_status() -> ComfyCliStatus {
    comfy_cli_status_with_which(&|name| which_binary(name).map(|p| p.to_string_lossy().into_owned()))
}

// ---------------------------------------------------------------------------
// Server + checkpoint status
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub struct ServerStatus {
    pub reachable: bool,
    pub url: String,
    pub stats: Option<Value>,
    pub http_status: Option<u16>,
    pub body: Option<String>,
    pub error: Option<String>,
}

impl ServerStatus {
    pub fn to_json(&self) -> Value {
        let mut obj = serde_json::Map::new();
        obj.insert("reachable".to_string(), Value::Bool(self.reachable));
        obj.insert("url".to_string(), Value::String(self.url.clone()));
        if let Some(stats) = &self.stats {
            obj.insert("stats".to_string(), stats.clone());
        }
        if let Some(status) = self.http_status {
            obj.insert("http_status".to_string(), json!(status));
        }
        if let Some(body) = &self.body {
            obj.insert("body".to_string(), Value::String(body.clone()));
        }
        if let Some(error) = &self.error {
            obj.insert("error".to_string(), Value::String(error.clone()));
        }
        Value::Object(obj)
    }
}

/// Pure core of `server_status` over an already-fetched outcome.
pub fn server_status_from(outcome: Result<HttpOutcome, String>, url: &str) -> ServerStatus {
    match outcome {
        Ok(response) => {
            if response.status == 200 {
                let parsed = response.json().unwrap_or_else(|_| json!({}));
                // Upstream `r.json() or {}`: None / null / empty dict / empty
                // list fall back to {}.
                let stats = match &parsed {
                    Value::Null => json!({}),
                    Value::Object(map) if map.is_empty() => json!({}),
                    Value::Array(vec) if vec.is_empty() => json!({}),
                    other => other.clone(),
                };
                ServerStatus {
                    reachable: true,
                    url: url.to_string(),
                    stats: Some(stats),
                    http_status: None,
                    body: None,
                    error: None,
                }
            } else {
                ServerStatus {
                    reachable: false,
                    url: url.to_string(),
                    stats: None,
                    http_status: Some(response.status),
                    body: Some(truncate_preview(&response.text())),
                    error: None,
                }
            }
        }
        Err(error) => ServerStatus {
            reachable: false,
            url: url.to_string(),
            stats: None,
            http_status: None,
            body: None,
            error: Some(error),
        },
    }
}

/// Port of `server_status` with an injectable fetch closure.
pub fn server_status_with_fetch(
    host: &str,
    headers: &HashMap<String, String>,
    fetch: &dyn Fn(&str, &HashMap<String, String>) -> Result<HttpOutcome, String>,
) -> ServerStatus {
    let url = resolve_url(host, "/system_stats");
    let outcome = fetch(&url, headers);
    server_status_from(outcome, &url)
}

/// Live `server_status` (real GET, retries=2, timeout=10).
pub fn server_status(host: &str, headers: &HashMap<String, String>) -> ServerStatus {
    server_status_with_fetch(host, headers, &|url, hdrs| {
        real_http_get(url, hdrs, SERVER_TIMEOUT_SECS, PROBE_RETRIES)
    })
}

#[derive(Debug, Clone, PartialEq)]
pub struct CheckpointStatus {
    pub queryable: bool,
    pub count: Option<usize>,
    pub first_few: Vec<String>,
    pub http_status: Option<u16>,
    pub url: Option<String>,
    pub body: Option<String>,
    pub error: Option<String>,
}

impl CheckpointStatus {
    pub fn to_json(&self) -> Value {
        let mut obj = serde_json::Map::new();
        obj.insert("queryable".to_string(), Value::Bool(self.queryable));
        if let Some(count) = self.count {
            obj.insert("count".to_string(), json!(count));
        }
        if self.queryable {
            obj.insert(
                "first_few".to_string(),
                Value::Array(self.first_few.iter().map(|s| Value::String(s.clone())).collect()),
            );
        }
        if let Some(status) = self.http_status {
            obj.insert("http_status".to_string(), json!(status));
        }
        if let Some(url) = &self.url {
            obj.insert("url".to_string(), Value::String(url.clone()));
        }
        if let Some(body) = &self.body {
            obj.insert("body".to_string(), Value::String(body.clone()));
        }
        if let Some(error) = &self.error {
            obj.insert("error".to_string(), Value::String(error.clone()));
        }
        Value::Object(obj)
    }
}

/// Pure core of `checkpoint_status` over an already-fetched outcome.
pub fn checkpoint_status_from(
    outcome: Result<HttpOutcome, String>,
    url: &str,
) -> CheckpointStatus {
    match outcome {
        Err(error) => CheckpointStatus {
            queryable: false,
            count: None,
            first_few: Vec::new(),
            http_status: None,
            url: None,
            body: None,
            error: Some(error),
        },
        Ok(response) => {
            if response.status != 200 {
                return CheckpointStatus {
                    queryable: false,
                    count: None,
                    first_few: Vec::new(),
                    http_status: Some(response.status),
                    url: Some(url.to_string()),
                    body: Some(truncate_preview(&response.text())),
                    error: None,
                };
            }
            let models = response
                .json()
                .map(|v| parse_model_list(&v))
                .unwrap_or_default();
            let mut sorted: Vec<String> = models.into_iter().collect();
            sorted.sort();
            sorted.truncate(FIRST_FEW_LIMIT);
            let count = {
                let full = response
                    .json()
                    .map(|v| parse_model_list(&v))
                    .unwrap_or_default();
                full.len()
            };
            CheckpointStatus {
                queryable: true,
                count: Some(count),
                first_few: sorted,
                http_status: None,
                url: None,
                body: None,
                error: None,
            }
        }
    }
}

/// Port of `checkpoint_status` with an injectable fetch closure.
pub fn checkpoint_status_with_fetch(
    host: &str,
    headers: &HashMap<String, String>,
    fetch: &dyn Fn(&str, &HashMap<String, String>) -> Result<HttpOutcome, String>,
) -> CheckpointStatus {
    let url = resolve_url(host, "/models/checkpoints");
    let outcome = fetch(&url, headers);
    checkpoint_status_from(outcome, &url)
}

/// Live `checkpoint_status` (real GET, retries=2, timeout=15).
pub fn checkpoint_status(host: &str, headers: &HashMap<String, String>) -> CheckpointStatus {
    checkpoint_status_with_fetch(host, headers, &|url, hdrs| {
        real_http_get(url, hdrs, CHECKPOINT_TIMEOUT_SECS, PROBE_RETRIES)
    })
}

// ---------------------------------------------------------------------------
// Smoke workflow + smoke test
// ---------------------------------------------------------------------------

/// Upstream `SMOKE_WORKFLOW` with `ckpt_name == "REPLACE_ME"`.
pub fn smoke_workflow_template() -> Value {
    json!({
        "3": {
            "class_type": "KSampler",
            "inputs": {
                "seed": 1, "steps": 1, "cfg": 7.0,
                "sampler_name": "euler", "scheduler": "normal", "denoise": 1.0,
                "model": ["4", 0], "positive": ["6", 0], "negative": ["7", 0],
                "latent_image": ["5", 0]
            }
        },
        "4": {"class_type": "CheckpointLoaderSimple", "inputs": {"ckpt_name": "REPLACE_ME"}},
        "5": {"class_type": "EmptyLatentImage", "inputs": {"width": 256, "height": 256, "batch_size": 1}},
        "6": {"class_type": "CLIPTextEncode", "inputs": {"text": "test", "clip": ["4", 1]}},
        "7": {"class_type": "CLIPTextEncode", "inputs": {"text": "", "clip": ["4", 1]}},
        "9": {"class_type": "SaveImage", "inputs": {"filename_prefix": "smoke", "images": ["3", 0]}}
    })
}

/// `SMOKE_WORKFLOW` with the checkpoint name injected (deep copy upstream).
pub fn smoke_workflow_with_checkpoint(ckpt_name: &str) -> Value {
    let mut wf = smoke_workflow_template();
    if let Some(node) = wf.get_mut("4") {
        if let Some(inputs) = node.get_mut("inputs") {
            if let Some(map) = inputs.as_object_mut() {
                map.insert("ckpt_name".to_string(), Value::String(ckpt_name.to_string()));
            }
        }
    }
    wf
}

/// Outcome of the `ComfyRunner.submit` step, mirroring the dict shapes
/// `smoke_test` branches on (`_http_error`, `prompt_id`, other).
#[derive(Debug, Clone, PartialEq)]
pub enum SubmitOutcome {
    HttpError { status: u16, body: Value },
    Accepted { prompt_id: String },
    Rejected { response: Value },
}

#[derive(Debug, Clone, PartialEq)]
pub struct SmokeResult {
    pub ran: bool,
    pub submitted: Option<bool>,
    pub prompt_id: Option<String>,
    pub cancelled_after_submit: Option<bool>,
    pub http_status: Option<u16>,
    pub body: Option<Value>,
    pub response: Option<Value>,
    pub reason: Option<String>,
    pub note: Option<String>,
}

impl SmokeResult {
    pub fn not_run(reason: &str) -> Self {
        Self {
            ran: false,
            submitted: None,
            prompt_id: None,
            cancelled_after_submit: None,
            http_status: None,
            body: None,
            response: None,
            reason: Some(reason.to_string()),
            note: None,
        }
    }

    pub fn to_json(&self) -> Value {
        let mut obj = serde_json::Map::new();
        obj.insert("ran".to_string(), Value::Bool(self.ran));
        if let Some(submitted) = self.submitted {
            obj.insert("submitted".to_string(), Value::Bool(submitted));
        }
        if let Some(prompt_id) = &self.prompt_id {
            obj.insert("prompt_id".to_string(), Value::String(prompt_id.clone()));
        }
        if let Some(cancelled) = self.cancelled_after_submit {
            obj.insert("cancelled_after_submit".to_string(), Value::Bool(cancelled));
        }
        if let Some(status) = self.http_status {
            obj.insert("http_status".to_string(), json!(status));
        }
        if let Some(body) = &self.body {
            obj.insert("body".to_string(), body.clone());
        }
        if let Some(response) = &self.response {
            obj.insert("response".to_string(), response.clone());
        }
        if let Some(reason) = &self.reason {
            obj.insert("reason".to_string(), Value::String(reason.clone()));
        }
        if let Some(note) = &self.note {
            obj.insert("note".to_string(), Value::String(note.clone()));
        }
        Value::Object(obj)
    }
}

fn new_client_id() -> String {
    use std::io::Read;
    let mut bytes = [0u8; 16];
    let mut rng = std::fs::File::open("/dev/urandom").expect("open /dev/urandom");
    rng.read_exact(&mut bytes).expect("read /dev/urandom");
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    )
}

fn real_submit(host: &str, api_key: Option<&str>, workflow: &Value) -> SubmitOutcome {
    let url = resolve_url(host, "/prompt");
    let headers = headers_for(api_key);
    let client = match reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(SUBMIT_TIMEOUT_SECS))
        .build()
    {
        Ok(client) => client,
        Err(e) => {
            return SubmitOutcome::HttpError {
                status: 0,
                body: Value::String(truncate_preview(&e.to_string())),
            }
        }
    };
    let mut request = client.post(url.as_str());
    for (key, value) in &headers {
        request = request.header(key.as_str(), value.as_str());
    }
    let payload = json!({"prompt": workflow, "client_id": new_client_id()});
    let response = match request.json(&payload).send() {
        Ok(response) => response,
        Err(e) => {
            return SubmitOutcome::HttpError {
                status: 0,
                body: Value::String(truncate_preview(&e.to_string())),
            }
        }
    };
    let status = response.status().as_u16();
    let body: Value = response.json().unwrap_or_else(|_| json!({"raw": ""}));
    if status != 200 {
        return SubmitOutcome::HttpError { status, body };
    }
    if let Some(prompt_id) = body.get("prompt_id").and_then(|v| v.as_str()) {
        return SubmitOutcome::Accepted {
            prompt_id: prompt_id.to_string(),
        };
    }
    SubmitOutcome::Rejected { response: body }
}

fn real_cancel(host: &str, api_key: Option<&str>, prompt_id: &str) -> bool {
    let url = resolve_url(host, "/queue");
    let headers = headers_for(api_key);
    let client = match reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(CANCEL_TIMEOUT_SECS))
        .build()
    {
        Ok(client) => client,
        Err(_) => return false,
    };
    let mut request = client.post(url.as_str());
    for (key, value) in &headers {
        request = request.header(key.as_str(), value.as_str());
    }
    match request.json(&json!({"delete": [prompt_id]})).send() {
        Ok(response) => response.status().as_u16() == 200,
        Err(_) => false,
    }
}

/// Port of `smoke_test` with injectable submit/cancel hooks.
pub fn smoke_test_with_hooks(
    ckpt_name: Option<&str>,
    workflow: &Value,
    submit: &dyn Fn(&Value) -> SubmitOutcome,
    cancel: &dyn Fn(&str) -> bool,
) -> SmokeResult {
    let ckpt = match ckpt_name {
        Some(name) => name,
        None => return SmokeResult::not_run("no checkpoint available"),
    };
    let _ = ckpt;
    match submit(workflow) {
        SubmitOutcome::HttpError { status, body } => SmokeResult {
            ran: true,
            submitted: Some(false),
            prompt_id: None,
            cancelled_after_submit: None,
            http_status: Some(status),
            body: Some(body),
            response: None,
            reason: None,
            note: None,
        },
        SubmitOutcome::Rejected { response } => SmokeResult {
            ran: true,
            submitted: Some(false),
            prompt_id: None,
            cancelled_after_submit: None,
            http_status: None,
            body: None,
            response: Some(response),
            reason: None,
            note: None,
        },
        SubmitOutcome::Accepted { prompt_id } => {
            let cancelled = cancel(prompt_id.as_str());
            SmokeResult {
                ran: true,
                submitted: Some(true),
                prompt_id: Some(prompt_id),
                cancelled_after_submit: Some(cancelled),
                http_status: None,
                body: None,
                response: None,
                reason: None,
                note: Some(
                    "Submission accepted; cancelled to avoid running the full pipeline.".to_string(),
                ),
            }
        }
    }
}

/// Live `smoke_test`: builds the tiny workflow for the first checkpoint,
/// submits it, then cancels immediately.
pub fn smoke_test(
    host: &str,
    headers: &HashMap<String, String>,
    ckpt_name: Option<&str>,
) -> SmokeResult {
    let ckpt = match ckpt_name {
        Some(name) => name.to_string(),
        None => return SmokeResult::not_run("no checkpoint available"),
    };
    let workflow = smoke_workflow_with_checkpoint(ckpt.as_str());
    let api_key = headers.get("X-API-Key").map(String::as_str);
    let host_owned = host.to_string();
    let api_owned = api_key.map(str::to_string);
    smoke_test_with_hooks(
        Some(ckpt.as_str()),
        &workflow,
        &|wf| real_submit(host_owned.as_str(), api_owned.as_deref(), wf),
        &|prompt_id| real_cancel(host_owned.as_str(), api_owned.as_deref(), prompt_id),
    )
}

// ---------------------------------------------------------------------------
// Verdict + report + CLI args
// ---------------------------------------------------------------------------

/// Workflow dependency outcome as seen by the verdict block: absent (no
/// `--workflow`), an `{"error": ...}` dict, or a `check_deps` report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorkflowCheck {
    Absent,
    Error(String),
    Report {
        is_ready: bool,
        node_check_skipped: bool,
    },
}

impl WorkflowCheck {
    pub fn to_json(&self) -> Value {
        match self {
            WorkflowCheck::Absent => Value::Null,
            WorkflowCheck::Error(error) => json!({"error": error}),
            WorkflowCheck::Report {
                is_ready,
                node_check_skipped,
            } => json!({"is_ready": is_ready, "node_check_skipped": node_check_skipped}),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Pass,
    Warn,
    Fail,
}

impl Verdict {
    pub fn as_str(&self) -> &'static str {
        match self {
            Verdict::Pass => "pass",
            Verdict::Warn => "warn",
            Verdict::Fail => "fail",
        }
    }
}

/// Port of the verdict block in `main` (lines 178-201).
pub fn decide_verdict(
    server: &ServerStatus,
    checkpoints: Option<&CheckpointStatus>,
    workflow: &WorkflowCheck,
    smoke: Option<&SmokeResult>,
    cli: &ComfyCliStatus,
) -> (Verdict, Vec<String>) {
    let mut verdict = Verdict::Pass;
    let mut reasons: Vec<String> = Vec::new();

    if !server.reachable {
        verdict = Verdict::Fail;
        reasons.push("server unreachable".to_string());
    }
    if let Some(ckpts) = checkpoints {
        if ckpts.queryable && ckpts.count == Some(0) {
            if verdict == Verdict::Pass {
                verdict = Verdict::Warn;
            }
            reasons.push("no checkpoints installed".to_string());
        }
    }
    match workflow {
        WorkflowCheck::Error(error) => {
            verdict = Verdict::Fail;
            reasons.push(format!("workflow check failed: {error}"));
        }
        WorkflowCheck::Report {
            is_ready,
            node_check_skipped,
        } => {
            if !is_ready {
                if *node_check_skipped {
                    reasons.push("node check skipped (cloud free tier)".to_string());
                } else {
                    verdict = Verdict::Fail;
                    reasons.push("workflow has missing deps".to_string());
                }
            }
        }
        WorkflowCheck::Absent => {}
    }
    if let Some(smoke) = smoke {
        if smoke.ran && smoke.submitted != Some(true) {
            verdict = Verdict::Fail;
            reasons.push("smoke-test submission failed".to_string());
        }
    }
    if !cli.available {
        if verdict == Verdict::Pass {
            verdict = Verdict::Warn;
        }
        reasons.push("comfy-cli not on PATH (lifecycle commands won't work)".to_string());
    }

    (verdict, reasons)
}

/// Port of the exit-code mapping in `main`.
pub fn exit_code_for(verdict: Verdict, strict: bool) -> i32 {
    match verdict {
        Verdict::Pass => 0,
        Verdict::Warn => {
            if strict {
                1
            } else {
                0
            }
        }
        Verdict::Fail => 1,
    }
}

/// Port of the `report` dict + `emit_json` payload shape.
pub fn build_report(
    host: &str,
    cli: &ComfyCliStatus,
    server: &ServerStatus,
    checkpoints: Option<&CheckpointStatus>,
    workflow: &WorkflowCheck,
    smoke: Option<&SmokeResult>,
    verdict: Verdict,
    reasons: &[String],
) -> Value {
    json!({
        "verdict": verdict.as_str(),
        "reasons": reasons,
        "host": host,
        "comfy_cli": cli.to_json(),
        "server": server.to_json(),
        "checkpoints": checkpoints.map(|c| c.to_json()).unwrap_or(Value::Null),
        "workflow_check": workflow.to_json(),
        "smoke_test": smoke.map(|s| s.to_json()).unwrap_or(Value::Null),
    })
}

/// Upstream CLI flags for `health_check.py`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HealthCheckArgs {
    pub host: String,
    pub api_key: Option<String>,
    pub workflow: Option<String>,
    pub smoke_test: bool,
    pub strict: bool,
}

impl Default for HealthCheckArgs {
    fn default() -> Self {
        Self {
            host: DEFAULT_LOCAL_HOST.to_string(),
            api_key: None,
            workflow: None,
            smoke_test: false,
            strict: false,
        }
    }
}

/// Minimal `--host/--api-key/--workflow/--smoke-test/--strict` parser matching
/// upstream `argparse` defaults. Unknown flags are an error.
pub fn parse_args(argv: &[String]) -> Result<HealthCheckArgs, String> {
    let mut args = HealthCheckArgs::default();
    let mut index = 0;
    while index < argv.len() {
        match argv[index].as_str() {
            "--host" => {
                index += 1;
                args.host = argv
                    .get(index)
                    .ok_or_else(|| "missing value for --host".to_string())?
                    .clone();
            }
            s if s.starts_with("--host=") => {
                args.host = s["--host=".len()..].to_string();
            }
            "--api-key" => {
                index += 1;
                args.api_key = Some(
                    argv.get(index)
                        .ok_or_else(|| "missing value for --api-key".to_string())?
                        .clone(),
                );
            }
            s if s.starts_with("--api-key=") => {
                args.api_key = Some(s["--api-key=".len()..].to_string());
            }
            "--workflow" => {
                index += 1;
                args.workflow = Some(
                    argv.get(index)
                        .ok_or_else(|| "missing value for --workflow".to_string())?
                        .clone(),
                );
            }
            s if s.starts_with("--workflow=") => {
                args.workflow = Some(s["--workflow=".len()..].to_string());
            }
            "--smoke-test" => {
                args.smoke_test = true;
            }
            "--strict" => {
                args.strict = true;
            }
            other => {
                return Err(format!("unknown argument: {other}"));
            }
        }
        index += 1;
    }
    Ok(args)
}

/// Read a workflow file like upstream `main`: missing file, BOM-stripped
/// UTF-8 JSON, then [`unwrap_workflow`]. Returns the API-format workflow or
/// the exact report error string.
pub fn read_workflow_file(path: &Path) -> Result<Value, String> {
    if !path.exists() {
        return Err("workflow file not found".to_string());
    }
    let raw = std::fs::read(path).map_err(|e| e.to_string())?;
    let mut text = String::from_utf8_lossy(&raw).into_owned();
    if let Some(stripped) = text.strip_prefix('\u{FEFF}') {
        text = stripped.to_string();
    }
    let payload: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    unwrap_workflow(&payload).map_err(|e| e.to_string())
}

/// Expand a leading `~` like `Path.expanduser` for `--workflow` paths.
pub fn expand_workflow_path(raw: &str) -> PathBuf {
    if raw == "~" || raw.starts_with("~/") {
        if let Some(home) = std::env::var_os("HOME") {
            let mut base = PathBuf::from(home);
            let rest = raw.strip_prefix('~').unwrap_or("");
            let rest = rest.strip_prefix('/').unwrap_or(rest);
            if !rest.is_empty() {
                base.push(rest);
            }
            return base;
        }
    }
    PathBuf::from(raw)
}
