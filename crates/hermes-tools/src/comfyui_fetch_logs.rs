//! Fetch workflow execution diagnostics from a ComfyUI server.
//!
//! PARITY: `optional-skills/creative/comfyui/scripts/fetch_logs.py` @ a6d60ed
//! (157 LOC, ported 1:1).
//!
//! URL routing (`is_cloud_host`, `cloud_endpoint`, `build_cloud_aware_url`,
//! `resolve_url`) and API-key lookup (`resolve_api_key`) are vendored from
//! `optional-skills/creative/comfyui/scripts/_common.py` @ a6d60ed, since
//! `fetch_logs.py` imports them. Behavior matches `test_common.py`:
//! exact `cloud.comfy.org`, any `*.comfy.org` subdomain, no-scheme hosts,
//! `/history` -> `/history_v2` and `/models*` -> `/experiment/models*`
//! renames on cloud, `/api` prefixing without double-prefix, trailing-slash
//! stripping, and explicit-then-env key lookup with whitespace/quote
//! stripping.
//!
//! PORT SEAMS (documented, not invented behavior):
//! - Transport uses the workspace `reqwest` blocking client with the same
//!   `User-Agent`, per-call timeouts (30s history, 15s queue) and `retries=2`
//!   as the upstream calls. Retries repeat on transport errors and on
//!   `RETRY_STATUS_CODES`, exactly the replayable-GET branch of
//!   `_common._may_resend`. Upstream sleeps with jittered backoff between
//!   attempts; this port retries immediately so CLI use stays fast and tests
//!   stay deterministic.
//! - Upstream strips `X-API-Key` on cross-host redirects
//!   (`_StripSensitiveOnRedirectSession`); `reqwest` only strips
//!   `Authorization`. A history/queue fetch that redirects cross-host could
//!   resend the key. Callers must only fetch trusted ComfyUI hosts.
//! - `emit_json` returns the pretty string instead of printing, so the CLI
//!   layer owns stdout and tests can assert on it.
//! - `argparse` has no port (would need a new CLI dependency). Option
//!   selection lives in [`FetchLogsOptions`]; exit-code and JSON shaping live
//!   in [`render_result`] and [`exit_code_for_diag`], which mirror
//!   `main()` lines 132-153 exactly.

use std::collections::HashMap;
use std::time::Duration;

use serde_json::{json, Value};

/// Local ComfyUI default (`_common.DEFAULT_LOCAL_HOST`).
pub const DEFAULT_LOCAL_HOST: &str = "http://127.0.0.1:8188";
/// Env var holding the cloud key (`_common.ENV_API_KEY`; name only).
pub const ENV_API_KEY: &str = "COMFY_CLOUD_API_KEY";
/// `User-Agent` set by `_common.http_request`.
pub const USER_AGENT: &str = "hermes-comfyui-skill/5.0";

const CLOUD_EXACT: &str = "cloud.comfy.org";
const CLOUD_SUFFIX: &str = ".comfy.org";

/// Upstream `_common.RETRY_STATUS_CODES` (replayable-GET branch).
pub const RETRY_STATUS_CODES: [u16; 8] = [408, 429, 500, 502, 503, 504, 522, 524];

/// CLI-equivalent options for `fetch_logs.py::main` (no CLI dependency).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FetchLogsOptions {
    pub prompt_id: Option<String>,
    pub host: String,
    pub api_key: Option<String>,
    pub raw: bool,
    pub tail_queue: bool,
}

impl Default for FetchLogsOptions {
    fn default() -> Self {
        Self {
            prompt_id: None,
            host: DEFAULT_LOCAL_HOST.to_string(),
            api_key: None,
            raw: false,
            tail_queue: false,
        }
    }
}

/// Missing-prompt stderr text (`main`: `Error: prompt_id is required ...`).
pub fn missing_prompt_error() -> String {
    "Error: prompt_id is required (or use --tail-queue)".to_string()
}

fn hostname_of(host: &str) -> String {
    let after_scheme = match host.find("://") {
        Some(i) => &host[i + 3..],
        None => host,
    };
    let end = after_scheme
        .find(|c| c == '/' || c == '?' || c == '#')
        .unwrap_or(after_scheme.len());
    let mut authority = &after_scheme[..end];
    if let Some(at) = authority.rfind('@') {
        authority = &authority[at + 1..];
    }
    if authority.starts_with('[') {
        if let Some(close) = authority.find(']') {
            return authority[1..close].to_lowercase();
        }
    }
    match authority.find(':') {
        Some(i) => authority[..i].to_lowercase(),
        None => authority.to_lowercase(),
    }
}

/// `_common.is_cloud_host`: exact `cloud.comfy.org` or any `*.comfy.org`.
pub fn is_cloud_host(host: &str) -> bool {
    let h = hostname_of(host);
    h == CLOUD_EXACT || h.ends_with(CLOUD_SUFFIX)
}

/// `_common.cloud_endpoint`: cloud path renames (`/history*`, `/models*`).
pub fn cloud_endpoint(path: &str) -> String {
    if path.starts_with("/history") && !path.starts_with("/history_v2") {
        return format!("/history_v2{}", &path["/history".len()..]);
    }
    if let Some(rest) = path.strip_prefix("/models/") {
        return format!("/experiment/models/{rest}");
    }
    if path == "/models" {
        return "/experiment/models".to_string();
    }
    path.to_string()
}

/// `_common.build_cloud_aware_url`: strip trailing `/`, ensure leading `/`,
/// add `/api` once when targeting cloud.
pub fn build_cloud_aware_url(base: &str, path: &str, force_cloud: Option<bool>) -> String {
    let trimmed = base.trim_end_matches('/');
    let cloud = force_cloud.unwrap_or_else(|| is_cloud_host(base));
    let mut p = if path.starts_with('/') {
        path.to_string()
    } else {
        format!("/{path}")
    };
    if cloud && !p.starts_with("/api/") {
        p = format!("/api{p}");
    }
    format!("{trimmed}{p}")
}

/// `_common.resolve_url`: cloud rename then `/api` prefix as needed.
pub fn resolve_url(base: &str, path: &str, is_cloud: Option<bool>) -> String {
    let cloud = is_cloud.unwrap_or_else(|| is_cloud_host(base));
    let routed = if cloud {
        cloud_endpoint(path)
    } else {
        path.to_string()
    };
    build_cloud_aware_url(base, &routed, Some(cloud))
}

/// Pure core of `_common.resolve_api_key` (explicit wins when non-empty).
pub fn resolve_api_key_with(explicit: Option<&str>, env_val: Option<&str>) -> Option<String> {
    let val = match explicit {
        Some(s) if !s.is_empty() => Some(s),
        _ => env_val,
    }?;
    let trimmed = val.trim().trim_matches(|c| c == '\'' || c == '"');
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

/// `_common.resolve_api_key`: CLI flag, else `$COMFY_CLOUD_API_KEY`.
pub fn resolve_api_key(explicit: Option<&str>) -> Option<String> {
    let env_val = std::env::var(ENV_API_KEY).ok();
    resolve_api_key_with(explicit, env_val.as_deref())
}

/// First `limit` characters (mirrors Python `text[:500]` codepoint slicing).
pub fn truncate_chars(s: &str, limit: usize) -> String {
    if s.chars().count() <= limit {
        s.to_string()
    } else {
        s.chars().take(limit).collect()
    }
}

fn json_truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                i != 0
            } else if let Some(u) = n.as_u64() {
                u != 0
            } else if let Some(f) = n.as_f64() {
                f != 0.0
            } else {
                true
            }
        }
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(m) => !m.is_empty(),
    }
}

/// `fetch_logs.extract_diagnostics`: status, log, errors, output census.
pub fn extract_diagnostics(entry: &Value) -> Value {
    let status = entry.get("status").and_then(|v| v.as_object());
    let status_str = status
        .and_then(|m| m.get("status_str"))
        .cloned()
        .unwrap_or(Value::Null);
    let completed = status
        .and_then(|m| m.get("completed"))
        .cloned()
        .unwrap_or(Value::Null);
    let messages: Vec<Value> = status
        .and_then(|m| m.get("messages"))
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();

    let mut log = Vec::with_capacity(messages.len());
    for msg in &messages {
        if let Some(arr) = msg.as_array() {
            if arr.len() >= 2 {
                log.push(json!({"type": arr[0], "data": arr[1]}));
                continue;
            }
        }
        log.push(msg.clone());
    }

    let mut errors = Vec::new();
    for msg in &messages {
        if let Some(arr) = msg.as_array() {
            if arr.len() >= 2 && arr[0] == json!("execution_error") {
                errors.push(arr[1].clone());
            }
        }
    }

    let mut diag = serde_json::Map::new();
    diag.insert("status_str".to_string(), status_str);
    diag.insert("completed".to_string(), completed);
    diag.insert("execution_log".to_string(), Value::Array(log));
    if !errors.is_empty() {
        diag.insert("errors".to_string(), Value::Array(errors));
    }
    if let Some(outputs) = entry.get("outputs") {
        if let Some(map) = outputs.as_object() {
            let ids: Vec<Value> = map.keys().map(|k| Value::String(k.clone())).collect();
            let mut total: usize = 0;
            for node_output in map.values() {
                if let Some(inner) = node_output.as_object() {
                    for v in inner.values() {
                        if let Some(arr) = v.as_array() {
                            total += arr.len();
                        }
                    }
                }
            }
            diag.insert("output_node_ids".to_string(), Value::Array(ids));
            diag.insert("output_count".to_string(), json!(total));
        } else {
            diag.insert("output_node_ids".to_string(), Value::Array(vec![]));
            diag.insert("output_count".to_string(), json!(0));
        }
    }
    Value::Object(diag)
}

/// `_common.emit_json` as a return value (pretty, `indent=2`).
pub fn emit_json(value: &Value) -> String {
    serde_json::to_string_pretty(value).unwrap_or_else(|_| "{}".to_string())
}

/// Minimal snapshot of `_common.HTTPResponse` for this script.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpSnapshot {
    pub status: u16,
    pub body: Vec<u8>,
}

impl HttpSnapshot {
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }

    pub fn json_value(&self) -> Option<Value> {
        serde_json::from_slice(&self.body).ok()
    }
}

fn is_retryable_status(status: u16) -> bool {
    RETRY_STATUS_CODES.contains(&status)
}

fn map_transport_error(error: &reqwest::Error) -> String {
    if error.is_timeout() {
        return "request timed out".to_string();
    }
    if error.is_connect() {
        return "connection failed".to_string();
    }
    let first = error.to_string();
    let first = first.lines().next().unwrap_or("request failed");
    let cut = match first.find("http") {
        Some(i) => first[..i].trim_end().to_string(),
        None => first.to_string(),
    };
    let cut = cut.trim();
    if cut.is_empty() {
        return "request failed".to_string();
    }
    cut.chars().take(200).collect()
}

fn http_get_live(
    url: &str,
    headers: &HashMap<String, String>,
    timeout_secs: u64,
    retries: u32,
) -> Result<HttpSnapshot, String> {
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(timeout_secs))
        .redirect(reqwest::redirect::Policy::limited(10))
        .build()
        .map_err(|e| format!("request failed: {e}"))?;
    let attempts = retries.max(1);
    for attempt in 0..attempts {
        let last = attempt + 1 >= attempts;
        let mut req = client.get(url).header("User-Agent", USER_AGENT);
        for (k, v) in headers {
            req = req.header(k.as_str(), v.as_str());
        }
        match req.send() {
            Ok(resp) => {
                let status = resp.status().as_u16();
                if is_retryable_status(status) && !last {
                    continue;
                }
                let body = resp
                    .bytes()
                    .map_err(|e| map_transport_error(&e))?
                    .to_vec();
                return Ok(HttpSnapshot { status, body });
            }
            Err(e) => {
                if !last {
                    continue;
                }
                return Err(map_transport_error(&e));
            }
        }
    }
    Err("request failed: retries exhausted".to_string())
}

/// Headers for history/queue calls (`X-API-Key` only when set).
pub fn headers_for(api_key: Option<&str>) -> HashMap<String, String> {
    let mut headers = HashMap::new();
    if let Some(key) = resolve_api_key(api_key) {
        headers.insert("X-API-Key".to_string(), key);
    }
    headers
}

/// Testable core of `fetch_history_entry` with an injected GET.
pub fn fetch_history_entry_with(
    host: &str,
    headers: &HashMap<String, String>,
    prompt_id: &str,
    is_cloud: bool,
    get: impl Fn(&str, &HashMap<String, String>) -> Result<HttpSnapshot, String>,
) -> Result<Value, String> {
    if is_cloud {
        let jobs_url = resolve_url(host, &format!("/jobs/{prompt_id}"), Some(true));
        let first = get(&jobs_url, headers)?;
        if first.status == 200 {
            if let Some(data) = first.json_value() {
                return Ok(json!({"ok": true, "entry": data, "source": "/api/jobs"}));
            }
        }
        let hist_url = resolve_url(host, &format!("/history/{prompt_id}"), Some(true));
        let second = get(&hist_url, headers)?;
        let data = second.json_value();
        if second.status == 200 && data.as_ref().is_some_and(json_truthy) {
            return Ok(
                json!({"ok": true, "entry": data.unwrap_or(Value::Null), "source": "/api/history_v2"}),
            );
        }
        return Ok(json!({
            "ok": false,
            "http_status": second.status,
            "body": truncate_chars(&second.text(), 500),
        }));
    }

    let url = resolve_url(host, &format!("/history/{prompt_id}"), Some(false));
    let resp = get(&url, headers)?;
    if resp.status != 200 {
        return Ok(json!({
            "ok": false,
            "http_status": resp.status,
            "body": truncate_chars(&resp.text(), 500),
        }));
    }
    let data = match resp.json_value() {
        Some(v) => v,
        None => return Ok(json!({"ok": false, "reason": "non-JSON response"})),
    };
    let map = match data.as_object() {
        Some(m) => m,
        None => {
            return Ok(json!({
                "ok": false,
                "reason": "prompt_id not found in history",
                "history_keys": [],
            }));
        }
    };
    if let Some(entry) = map.get(prompt_id) {
        return Ok(json!({"ok": true, "entry": entry, "source": "/history"}));
    }
    let keys: Vec<Value> = map.keys().take(5).map(|k| Value::String(k.clone())).collect();
    Ok(json!({
        "ok": false,
        "reason": "prompt_id not found in history",
        "history_keys": keys,
    }))
}

/// Live `fetch_history_entry` (`retries=2`, 30s timeout per GET).
pub fn fetch_history_entry(
    host: &str,
    headers: &HashMap<String, String>,
    prompt_id: &str,
    is_cloud: bool,
) -> Result<Value, String> {
    fetch_history_entry_with(host, headers, prompt_id, is_cloud, |url, h| {
        http_get_live(url, h, 30, 2)
    })
}

/// Testable core of `fetch_queue` with an injected GET.
pub fn fetch_queue_with(
    host: &str,
    headers: &HashMap<String, String>,
    get: impl Fn(&str, &HashMap<String, String>) -> Result<HttpSnapshot, String>,
) -> Result<Value, String> {
    let url = resolve_url(host, "/queue", None);
    let resp = get(&url, headers)?;
    let data = resp
        .json_value()
        .unwrap_or_else(|| json!({"raw": truncate_chars(&resp.text(), 500)}));
    Ok(json!({"http_status": resp.status, "data": data}))
}

/// Live `fetch_queue` (`retries=2`, 15s timeout).
pub fn fetch_queue(
    host: &str,
    headers: &HashMap<String, String>,
) -> Result<Value, String> {
    fetch_queue_with(host, headers, |url, h| http_get_live(url, h, 15, 2))
}

/// `main` lines 140-153: shape the history result and pick the exit code.
pub fn render_result(fetch_result: &Value, prompt_id: &str, raw: bool) -> (Value, i32) {
    if fetch_result.get("ok") != Some(&Value::Bool(true)) {
        return (fetch_result.clone(), 1);
    }
    if raw {
        return (fetch_result.clone(), 0);
    }
    let entry = fetch_result
        .get("entry")
        .cloned()
        .unwrap_or(Value::Null);
    let mut diag = extract_diagnostics(&entry);
    if let Value::Object(ref mut map) = diag {
        if let Some(source) = fetch_result.get("source").cloned() {
            map.insert("source".to_string(), source);
        }
        map.insert("prompt_id".to_string(), Value::String(prompt_id.to_string()));
    }
    let code = exit_code_for_diag(&diag);
    (diag, code)
}

/// `main` line 153: error status exits 1, everything else exits 0.
pub fn exit_code_for_diag(diag: &Value) -> i32 {
    if diag.get("status_str") == Some(&json!("error")) {
        1
    } else {
        0
    }
}
