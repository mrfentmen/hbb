//! Real-time ComfyUI WebSocket monitor helpers.
//!
//! PARITY: `optional-skills/creative/comfyui/scripts/ws_monitor.py` @ a6d60ed
//! (270 LOC, ported 1:1 for observable behavior).
//!
//! Upstream connects to `/ws` with `websocket-client`, pretty-prints execution
//! events (node start/finish, sampling progress, cached nodes, errors), and
//! optionally writes preview frames to disk. The network transport itself
//! (`websocket.create_connection`) is a caller seam: this module owns the
//! binary-frame codec, the WS-URL builder, the ANSI formatter, and the exact
//! text-event rendering so the behavior is oracle-testable without a socket.
//!
//! SEAMS (documented, not stubs):
//! * The blocking `websocket-client` I/O loop is driven by the caller through
//!   [`render_text_message`] / [`parse_binary_frame`]. A live
//!   socket is never opened here, mirroring how `fal_common` seams the
//!   third-party client.
//! * `new_client_id` reads 16 bytes from `/dev/urandom` (same shape as
//!   `debug_helpers::new_uuid4_string`); the caller may supply `--client-id`.
//! * `stdout.isatty()` is a caller input via [`color_enabled`]; log lines go
//!   to stderr via [`format_log`].

use serde_json::Value;

// ---------------------------------------------------------------------------
// Constants (same values as upstream)
// ---------------------------------------------------------------------------

/// `DEFAULT_LOCAL_HOST` from `_common.py`.
pub const DEFAULT_LOCAL_HOST: &str = "http://127.0.0.1:8188";
/// Env var name carrying the Comfy Cloud API key (name only, not a secret).
pub const ENV_API_KEY: &str = "COMFY_CLOUD_API_KEY";
/// Default `--timeout` seconds (hard cap on monitor duration).
pub const DEFAULT_TIMEOUT_SECS: f64 = 600.0;

/// Binary frame types from the ComfyUI WebSocket protocol.
pub const BINARY_PREVIEW_IMAGE: u32 = 1;
pub const BINARY_TEXT: u32 = 3;
pub const BINARY_PREVIEW_IMAGE_WITH_METADATA: u32 = 4;

/// Image type codes inside `PREVIEW_IMAGE`.
pub const IMAGE_TYPE_JPEG: u32 = 1;
pub const IMAGE_TYPE_PNG: u32 = 2;

/// ANSI escapes (work on most modern terminals).
pub const RESET: &str = "\x1b[0m";
pub const DIM: &str = "\x1b[2m";
pub const BOLD: &str = "\x1b[1m";
pub const GREEN: &str = "\x1b[32m";
pub const YELLOW: &str = "\x1b[33m";
pub const RED: &str = "\x1b[31m";
pub const CYAN: &str = "\x1b[36m";

/// `GREEN + BOLD` used for the success line.
pub const GREEN_BOLD: &str = "\x1b[32m\x1b[1m";
/// `RED + BOLD` used for the error line.
pub const RED_BOLD: &str = "\x1b[31m\x1b[1m";

/// Keys summarized on `executed` (same order as upstream).
pub const EXECUTED_SUMMARY_KEYS: [&str; 6] =
    ["images", "video", "videos", "gifs", "audio", "files"];

// ---------------------------------------------------------------------------
// Small helpers
// ---------------------------------------------------------------------------

/// `fmt_color(s, color, color_on=...)`: wrap in color only when enabled.
pub fn fmt_color(s: &str, color: &str, color_on: bool) -> String {
    if color_on {
        format!("{color}{s}{RESET}")
    } else {
        s.to_string()
    }
}

/// `not args.no_color and stdout.isatty()` — the caller supplies `isatty`.
pub fn color_enabled(no_color: bool, stdout_is_tty: bool) -> bool {
    !no_color && stdout_is_tty
}

/// `log(msg)`: stderr line with the shared `[comfyui-skill]` prefix so JSON
/// stdout stays clean.
pub fn format_log(msg: &str) -> String {
    format!("[comfyui-skill] {msg}")
}

/// Missing-`websocket-client` fallback payload:
/// `{"error": ..., "install": "pip install websocket-client"}`.
pub fn missing_websocket_error() -> Value {
    Value::Object(
        [
            (
                "error".to_string(),
                Value::String("websocket-client not installed".to_string()),
            ),
            (
                "install".to_string(),
                Value::String("pip install websocket-client".to_string()),
            ),
        ]
        .into_iter()
        .collect(),
    )
}

/// RFC 4122 v4 UUID, `uuid.uuid4()` equivalent without a new dependency.
/// Same `/dev/urandom` approach as `debug_helpers`.
pub fn new_client_id() -> String {
    use std::io::Read;
    let mut bytes = [0u8; 16];
    let mut rng =
        std::fs::File::open("/dev/urandom").expect("open /dev/urandom");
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

/// Python `str(value)` for JSON scalars: `None` -> `"None"`,
/// `True`/`False` for bools, raw text for strings, JSON for the rest.
pub fn py_str(value: Option<&Value>) -> String {
    match value {
        None | Some(Value::Null) => "None".to_string(),
        Some(Value::String(s)) => s.clone(),
        Some(Value::Bool(true)) => "True".to_string(),
        Some(Value::Bool(false)) => "False".to_string(),
        Some(v) => v.to_string(),
    }
}

/// Python truthiness for `if node:` / `if out.get(key):` style checks.
pub fn py_truthy(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => {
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
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Array(a)) => !a.is_empty(),
        Some(Value::Object(m)) => !m.is_empty(),
    }
}

/// Python `len(value)` for the `executed` summary.
pub fn py_len(value: &Value) -> usize {
    match value {
        Value::Array(a) => a.len(),
        Value::String(s) => s.chars().count(),
        Value::Object(m) => m.len(),
        _ => 1,
    }
}

fn num_f64(value: Option<&Value>) -> f64 {
    match value {
        Some(Value::Number(n)) => n.as_f64().unwrap_or(0.0),
        _ => 0.0,
    }
}

fn num_display(value: Option<&Value>, default: &str) -> String {
    match value {
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::String(s)) => s.clone(),
        Some(Value::Bool(true)) => "True".to_string(),
        Some(Value::Bool(false)) => "False".to_string(),
        Some(Value::Null) | None => default.to_string(),
        Some(v) => v.to_string(),
    }
}

/// Python `[...]` repr for the `progress_state` running list.
pub fn py_str_list(items: &[String]) -> String {
    let inner: Vec<String> = items.iter().map(|s| format!("'{s}'")).collect();
    format!("[{}]", inner.join(", "))
}

/// Truncate to `n` chars (upstream slices the JSON dump at 200 chars).
pub fn truncate_chars(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        return s.to_string();
    }
    s.chars().take(n).collect()
}

/// Python `str(600.0)` -> `"600.0"` (Rust would print `"600"`).
pub fn py_float_str(v: f64) -> String {
    if v.is_finite() && v.fract() == 0.0 {
        format!("{v:.1}")
    } else {
        format!("{v}")
    }
}

// ---------------------------------------------------------------------------
// Cloud / key helpers (same rules as `_common.py`)
// ---------------------------------------------------------------------------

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
    authority
        .split(':')
        .next()
        .unwrap_or("")
        .to_lowercase()
}

/// `is_cloud_host`: exact `cloud.comfy.org` or any `*.comfy.org` hostname.
pub fn is_cloud_host(host: &str) -> bool {
    let hostname = hostname_of(host);
    if hostname == "cloud.comfy.org" {
        return true;
    }
    hostname.ends_with(".comfy.org")
}

/// Pure core of `resolve_api_key`: CLI flag wins, else env; strip whitespace
/// then surrounding single/double quotes; empty means `None`.
pub fn resolve_api_key_value(
    explicit: Option<&str>,
    env_val: Option<&str>,
) -> Option<String> {
    let raw = match explicit {
        Some(s) if !s.is_empty() => Some(s),
        _ => env_val,
    }?;
    let trimmed = raw.trim().trim_matches(|c| c == '\'' || c == '"');
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

/// `resolve_api_key` reading the real environment.
pub fn resolve_api_key(explicit: Option<&str>) -> Option<String> {
    let env_val = std::env::var(ENV_API_KEY).ok();
    resolve_api_key_value(explicit, env_val.as_deref())
}

// ---------------------------------------------------------------------------
// URL building (preserves any base-path component)
// ---------------------------------------------------------------------------

/// Split `host` into `(scheme, netloc, path)` like `urllib.parse.urlparse`,
/// prepending `http://` when no scheme is present.
pub fn split_host(host: &str) -> (String, String, String) {
    let effective = if host.contains("://") {
        host.to_string()
    } else {
        format!("http://{host}")
    };
    let scheme_end = effective.find("://").unwrap_or(0);
    let scheme = effective[..scheme_end].to_string();
    let rest = &effective[scheme_end + 3..];
    let auth_end = rest
        .find(|c| c == '/' || c == '?' || c == '#')
        .unwrap_or(rest.len());
    let netloc = rest[..auth_end].to_string();
    let remainder = &rest[auth_end..];
    let path_end = remainder
        .find(|c| c == '?' || c == '#')
        .unwrap_or(remainder.len());
    let path = remainder[..path_end].to_string();
    (scheme, netloc, path)
}

/// Build the WS URL: `ws(s)://netloc{base_path}/ws?clientId=...`, appending
/// `&token=api_key` only for cloud hosts with a key.
pub fn build_ws_url(host: &str, client_id: &str, api_key: Option<&str>) -> String {
    let (scheme, netloc, path) = split_host(host);
    let ws_scheme = if scheme == "https" { "wss" } else { "ws" };
    let base_path = path.trim_end_matches('/');
    let mut url =
        format!("{ws_scheme}://{netloc}{base_path}/ws?clientId={client_id}");
    if is_cloud_host(host) {
        if let Some(key) = api_key {
            if !key.is_empty() {
                url.push_str("&token=");
                url.push_str(key);
            }
        }
    }
    url
}

/// The userinfo-stripped authority used in the stderr diagnostic.
pub fn host_part_of(netloc: &str) -> &str {
    match netloc.rfind('@') {
        Some(i) => &netloc[i + 1..],
        None => netloc,
    }
}

/// `Connecting to {scheme}://{host_part}{base_path}/ws (client_id=...)`.
pub fn connect_diagnostic(
    ws_scheme: &str,
    netloc: &str,
    base_path: &str,
    client_id: &str,
) -> String {
    format!(
        "Connecting to {ws_scheme}://{}{base_path}/ws (client_id={client_id})",
        host_part_of(netloc)
    )
}

// ---------------------------------------------------------------------------
// Binary frames
// ---------------------------------------------------------------------------

/// Decoded ComfyUI binary WS frame (same `kind` strings as upstream dicts).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BinaryFrame {
    Preview {
        image_type: u32,
        ext: String,
        image_bytes: Vec<u8>,
    },
    PreviewWithMetadata {
        metadata: Value,
        image_bytes: Vec<u8>,
    },
    Text {
        node_id: String,
        text: String,
    },
    Unknown {
        type_code: u32,
        size: usize,
    },
}

fn read_u32_be(data: &[u8], at: usize) -> u32 {
    u32::from_be_bytes([data[at], data[at + 1], data[at + 2], data[at + 3]])
}

/// `parse_binary_frame(data)`: `None` only for truncated frames, exactly like
/// upstream returning `None` for too-short buffers.
pub fn parse_binary_frame(data: &[u8]) -> Option<BinaryFrame> {
    if data.len() < 8 {
        return None;
    }
    let type_code = read_u32_be(data, 0);
    if type_code == BINARY_PREVIEW_IMAGE {
        let image_type = read_u32_be(data, 4);
        let ext = if image_type == IMAGE_TYPE_JPEG {
            "jpg"
        } else if image_type == IMAGE_TYPE_PNG {
            "png"
        } else {
            "bin"
        }
        .to_string();
        return Some(BinaryFrame::Preview {
            image_type,
            ext,
            image_bytes: data[8..].to_vec(),
        });
    }
    if type_code == BINARY_PREVIEW_IMAGE_WITH_METADATA {
        if data.len() < 12 {
            return None;
        }
        let meta_len = read_u32_be(data, 4) as usize;
        let meta_end = 8usize.saturating_add(meta_len);
        if data.len() < meta_end {
            return None;
        }
        let meta_bytes = &data[8..meta_end];
        let metadata = serde_json::from_slice::<Value>(meta_bytes).unwrap_or_else(|_| {
            let raw: String = String::from_utf8_lossy(
                &meta_bytes[..meta_bytes.len().min(200)],
            )
            .into_owned();
            Value::Object(
                [(String::from("raw"), Value::String(raw))]
                    .into_iter()
                    .collect(),
            )
        });
        return Some(BinaryFrame::PreviewWithMetadata {
            metadata,
            image_bytes: data[meta_end..].to_vec(),
        });
    }
    if type_code == BINARY_TEXT {
        let nid_len = read_u32_be(data, 4) as usize;
        let nid_end = 8usize.saturating_add(nid_len);
        if data.len() < nid_end {
            return None;
        }
        return Some(BinaryFrame::Text {
            node_id: String::from_utf8_lossy(&data[8..nid_end]).into_owned(),
            text: String::from_utf8_lossy(&data[nid_end..]).into_owned(),
        });
    }
    Some(BinaryFrame::Unknown {
        type_code,
        size: data.len(),
    })
}

/// Extension reported for a decoded preview frame (`png` default for the
/// metadata variant, matching upstream).
pub fn preview_ext(frame: &BinaryFrame) -> &str {
    match frame {
        BinaryFrame::Preview { ext, .. } => ext,
        BinaryFrame::PreviewWithMetadata { .. } => "png",
        BinaryFrame::Text { .. } => "",
        BinaryFrame::Unknown { .. } => "",
    }
}

/// `preview_{counter:05d}.{ext}` for `--previews` saves.
pub fn preview_filename(counter: usize, ext: &str) -> String {
    format!("preview_{counter:05}.{ext}")
}

/// `  [preview] saved {name} ({len} bytes)` stderr line.
pub fn preview_saved_line(name: &str, len: usize) -> String {
    format!("  [preview] saved {name} ({len} bytes)")
}

// ---------------------------------------------------------------------------
// Text events
// ---------------------------------------------------------------------------

/// Keep this message given `--prompt-id` filtering: a missing `prompt_id`
/// always passes; otherwise it must equal the filter.
pub fn should_keep_message(
    prompt_filter: Option<&str>,
    pid: Option<&str>,
) -> bool {
    match (prompt_filter, pid) {
        (Some(filter), Some(pid)) => filter == pid,
        _ => true,
    }
}

/// Rendered text event: lines for stdout plus an optional process exit code
/// (set only when `--prompt-id` filtering hit a terminal state).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenderedMessage {
    pub lines: Vec<String>,
    pub exit_code: Option<i32>,
}

/// Render one JSON text message exactly like upstream `main`'s big `if` chain.
/// Returns `None` when the message is filtered out or carries no output
/// (bad JSON is skipped by the caller; empty `progress_state`/`cached` print
/// nothing).
pub fn render_text_message(
    mtype: &str,
    mdata: &Value,
    prompt_filter: Option<&str>,
    color_on: bool,
) -> Option<RenderedMessage> {
    let pid = mdata.get("prompt_id").and_then(|v| v.as_str());
    if !should_keep_message(prompt_filter, pid) {
        return None;
    }
    let pid_s = py_str(mdata.get("prompt_id"));
    let out = match mtype {
        "status" => {
            let qr = mdata
                .get("status")
                .and_then(|s| s.get("exec_info"))
                .and_then(|e| e.get("queue_remaining"))
                .map(|v| py_str(Some(v)))
                .unwrap_or_else(|| "?".to_string());
            vec![fmt_color(
                &format!("[status] queue_remaining={qr}"),
                DIM,
                color_on,
            )]
        }
        "execution_start" => vec![fmt_color(
            &format!("[start] prompt_id={pid_s}"),
            BOLD,
            color_on,
        )],
        "executing" => {
            let node = mdata.get("node");
            if py_truthy(node) {
                vec![fmt_color(
                    &format!("  [executing] node={}", py_str(node)),
                    CYAN,
                    color_on,
                )]
            } else {
                vec![fmt_color(
                    &format!("  [executing] (workflow done) prompt_id={pid_s}"),
                    DIM,
                    color_on,
                )]
            }
        }
        "progress" => {
            let v = num_f64(mdata.get("value"));
            let m = num_f64(mdata.get("max"));
            let pct = if m != 0.0 { v / m * 100.0 } else { 0.0 };
            let v_s = num_display(mdata.get("value"), "0");
            let m_s = num_display(mdata.get("max"), "0");
            vec![format!(
                "    [progress] {v_s}/{m_s} ({pct:5.1}%) node={}",
                py_str(mdata.get("node"))
            )]
        }
        "progress_state" => {
            let mut running: Vec<String> = Vec::new();
            if let Some(Value::Object(nodes)) = mdata.get("nodes") {
                let mut keys: Vec<&String> = nodes.keys().collect();
                keys.sort();
                for k in keys {
                    let running_flag = nodes.get(k).and_then(|n| {
                        n.get("running").filter(|r| py_truthy(Some(r)))
                    });
                    if running_flag.is_some() {
                        running.push(k.clone());
                    }
                }
            }
            if running.is_empty() {
                return None;
            }
            vec![fmt_color(
                &format!("    [progress_state] running={}", py_str_list(&running)),
                DIM,
                color_on,
            )]
        }
        "executed" => {
            let node_s = py_str(mdata.get("node"));
            let output = mdata.get("output");
            let mut parts: Vec<String> = Vec::new();
            for key in EXECUTED_SUMMARY_KEYS {
                let v = output.and_then(|o| o.get(key));
                if py_truthy(v) {
                    // unwrap: truthy implies Some
                    let len = py_len(v.unwrap());
                    parts.push(format!("{key}={len}"));
                }
            }
            let summary = if parts.is_empty() {
                "(no files)".to_string()
            } else {
                parts.join(", ")
            };
            vec![fmt_color(
                &format!("  [executed] node={node_s} {summary}"),
                GREEN,
                color_on,
            )]
        }
        "execution_cached" => {
            let empty = Vec::new();
            let cached = mdata
                .get("nodes")
                .and_then(|v| v.as_array())
                .unwrap_or(&empty);
            if cached.is_empty() {
                return None;
            }
            vec![fmt_color(
                &format!("  [cached] {} nodes skipped", cached.len()),
                DIM,
                color_on,
            )]
        }
        "execution_success" => {
            let line = fmt_color(
                &format!("[success] prompt_id={pid_s}"),
                GREEN_BOLD,
                color_on,
            );
            let exit_code = prompt_filter.map(|_| 0);
            return Some(RenderedMessage {
                lines: vec![line],
                exit_code,
            });
        }
        "execution_error" => {
            let exc_type = match mdata.get("exception_type") {
                None => "?".to_string(),
                Some(v) => py_str(Some(v)),
            };
            let exc_msg = match mdata.get("exception_message") {
                None => "?".to_string(),
                Some(v) => py_str(Some(v)),
            };
            let mut lines = vec![fmt_color(
                &format!("[error] {exc_type}: {exc_msg}"),
                RED_BOLD,
                color_on,
            )];
            if let Some(tb) = mdata.get("traceback") {
                match tb {
                    Value::Array(items) => {
                        for item in items {
                            lines.push(fmt_color(
                                &format!("  {}", py_str(Some(item))),
                                RED,
                                color_on,
                            ));
                        }
                    }
                    _ => lines.push(fmt_color(
                        &format!("  {}", py_str(Some(tb))),
                        RED,
                        color_on,
                    )),
                }
            }
            let exit_code = prompt_filter.map(|_| 1);
            return Some(RenderedMessage { lines, exit_code });
        }
        "execution_interrupted" => {
            let line = fmt_color(
                &format!("[interrupted] prompt_id={pid_s}"),
                YELLOW,
                color_on,
            );
            let exit_code = prompt_filter.map(|_| 1);
            return Some(RenderedMessage {
                lines: vec![line],
                exit_code,
            });
        }
        "notification" => {
            let v = mdata
                .get("value")
                .map(|x| py_str(Some(x)))
                .unwrap_or_default();
            vec![fmt_color(&format!("[notification] {v}"), DIM, color_on)]
        }
        _ => {
            let dump =
                serde_json::to_string(mdata).unwrap_or_else(|_| "{}".to_string());
            vec![fmt_color(
                &format!("[{mtype}] {}", truncate_chars(&dump, 200)),
                DIM,
                color_on,
            )]
        }
    };
    Some(RenderedMessage {
        lines: out,
        exit_code: None,
    })
}

/// Parse-then-render helper for a raw WS text frame: `None` for unparsable
/// JSON (upstream `continue`s), otherwise [`render_text_message`].
pub fn render_text_frame(
    raw: &str,
    prompt_filter: Option<&str>,
    color_on: bool,
) -> Option<RenderedMessage> {
    let payload: Value = serde_json::from_str(raw).ok()?;
    let mtype = payload.get("type").and_then(|v| v.as_str()).unwrap_or("");
    let mdata = payload.get("data").unwrap_or(&Value::Null);
    let data_obj = if mdata.is_null() {
        &Value::Object(Default::default())
    } else {
        mdata
    };
    render_text_message(mtype, data_obj, prompt_filter, color_on)
}

// ---------------------------------------------------------------------------
// Monitor configuration
// ---------------------------------------------------------------------------

/// CLI surface of `ws_monitor.py` (`--host/--api-key/--client-id/--prompt-id/`
/// `--previews/--no-color/--timeout`).
#[derive(Debug, Clone)]
pub struct WsMonitorConfig {
    pub host: String,
    pub api_key: Option<String>,
    pub client_id: String,
    pub prompt_id: Option<String>,
    pub previews_dir: Option<String>,
    pub no_color: bool,
    pub timeout_secs: f64,
}

impl WsMonitorConfig {
    pub fn new(
        host: String,
        api_key: Option<String>,
        client_id: Option<String>,
        prompt_id: Option<String>,
        previews_dir: Option<String>,
        no_color: bool,
        timeout_secs: f64,
    ) -> Self {
        Self {
            host,
            api_key,
            client_id: client_id.unwrap_or_else(new_client_id),
            prompt_id,
            previews_dir,
            no_color,
            timeout_secs,
        }
    }

    /// Resolved API key (`--api-key` flag wins over the env var).
    pub fn resolved_api_key(&self) -> Option<String> {
        resolve_api_key(self.api_key.as_deref())
    }

    /// WS URL for this monitor run.
    pub fn ws_url(&self) -> String {
        build_ws_url(&self.host, &self.client_id, self.resolved_api_key().as_deref())
    }
}
