//! CDP-attached HAR capture plan, ported from
//! `optional-skills/web-development/har-derived-api-client/scripts/har_capture_cdp.py`
//! @ a6d60ed (135 LOC).
//!
//! Pure part: action-spec parsing (the same `split(":", 2)` five-kind grammar
//! as the sibling `har_capture` script), capture-config defaults
//! (`--wait 3.0`), the minimal `_har_entry` builder (request/response shape,
//! UTF-8-else-base64 body, empty `queryString`), and the
//! `{"log": {"version": "1.2", ...}}` envelope.
//!
//! Executor seam: `connect_over_cdp`, context/page picking, `request`/
//! `response` listeners, `domcontentloaded` + `networkidle` waits, and
//! `resp.body()` all need a real Playwright/CDP browser backend that the
//! frozen `crates/hermes-tools/Cargo.toml` cannot provide. A future executor
//! owns that backend and drives it through [`CdpPageDriver`]; this module
//! never touches a browser. Two load-bearing semantics live here so the
//! executor cannot get them wrong: a failing action aborts before any HAR
//! flush ([`run_actions`] returns `Err` on the first driver error), and the
//! executor must never close the browser (we attached to someone else's).
//!
//! Relationship to the sibling `har_capture` module (row 118, launched-local
//! capture): that script launches its own Chromium and records via
//! `record_har_path`/`record_har_content="embed"`, flushing on
//! `context.close()`. This script attaches to an existing browser over CDP
//! (`connect_over_cdp`), where `record_har` is unavailable, so it assembles
//! entries by hand from `request`/`response` events and leaves the browser
//! open. The action grammar is intentionally duplicated, not shared: upstream
//! duplicates `run_action` across both scripts.

use serde_json::{Value, json};

/// Default trailing idle seconds (`--wait 3.0`) so late XHRs land in the HAR.
pub const DEFAULT_WAIT_SECS: f64 = 3.0;
/// `page.wait_for_load_state("networkidle", timeout=15000)` per action.
pub const NETWORK_IDLE_TIMEOUT_MS: u64 = 15_000;
/// `har["log"]["version"]`.
pub const HAR_VERSION: &str = "1.2";
/// `har["log"]["creator"]["name"]`.
pub const CREATOR_NAME: &str = "har_capture_cdp";
/// `har["log"]["creator"]["version"]`.
pub const CREATOR_VERSION: &str = "0.1";

/// One parsed `--action` spec. Mirrors `run_action`'s five kinds.
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    /// `fill:SELECTOR:TEXT`
    Fill { selector: String, text: String },
    /// `press:SELECTOR:KEY`
    Press { selector: String, key: String },
    /// `click:SELECTOR`
    Click { selector: String },
    /// `goto:URL` (the URL is rejoined, so `http://...` survives).
    Goto { url: String },
    /// `sleep:SECONDS`
    Sleep { seconds: f64 },
}

/// Typed failures for action parsing, config validation, and driver errors.
#[derive(Debug, thiserror::Error, PartialEq)]
pub enum HarCaptureCdpError {
    /// Upstream `raise ValueError(f"unknown action: {spec}")`.
    #[error("unknown action: {0}")]
    UnknownAction(String),
    /// Upstream `IndexError` from `parts[1]`/`parts[2]` on a short spec.
    #[error("action '{spec}' of kind '{kind}' is missing its argument")]
    MissingField { kind: String, spec: String },
    /// Upstream `float(parts[1])` failure inside `sleep:`.
    #[error("action '{spec}' has an invalid sleep duration '{value}'")]
    InvalidSleep { spec: String, value: String },
    /// `--wait` must be finite and non-negative (`time.sleep` rejects else).
    #[error("invalid wait seconds: {0}")]
    InvalidWait(f64),
    /// A driver (browser) call failed; aborts the run before any HAR flush.
    #[error("driver failed: {0}")]
    Driver(String),
}

/// Parse one `--action` spec with upstream's `split(":", 2)` semantics.
pub fn parse_action_spec(spec: &str) -> Result<Action, HarCaptureCdpError> {
    let mut parts = spec.splitn(3, ':');
    let kind = parts.next().unwrap_or("");
    match kind {
        "fill" => {
            let selector = parts
                .next()
                .ok_or_else(|| HarCaptureCdpError::MissingField {
                    kind: kind.to_string(),
                    spec: spec.to_string(),
                })?;
            let text = parts
                .next()
                    .ok_or_else(|| HarCaptureCdpError::MissingField {
                        kind: kind.to_string(),
                        spec: spec.to_string(),
                    })?;
            Ok(Action::Fill {
                selector: selector.to_string(),
                text: text.to_string(),
            })
        }
        "press" => {
            let selector = parts
                .next()
                .ok_or_else(|| HarCaptureCdpError::MissingField {
                    kind: kind.to_string(),
                    spec: spec.to_string(),
                })?;
            let key = parts
                .next()
                    .ok_or_else(|| HarCaptureCdpError::MissingField {
                        kind: kind.to_string(),
                        spec: spec.to_string(),
                    })?;
            Ok(Action::Press {
                selector: selector.to_string(),
                key: key.to_string(),
            })
        }
        "click" => {
            let selector = parts
                .next()
                .ok_or_else(|| HarCaptureCdpError::MissingField {
                    kind: kind.to_string(),
                    spec: spec.to_string(),
                })?;
            Ok(Action::Click {
                selector: selector.to_string(),
            })
        }
        "goto" => {
            let first = parts
                .next()
                    .ok_or_else(|| HarCaptureCdpError::MissingField {
                        kind: kind.to_string(),
                        spec: spec.to_string(),
                    })?;
            let url = match parts.next() {
                Some(rest) => format!("{first}:{rest}"),
                None => first.to_string(),
            };
            Ok(Action::Goto { url })
        }
        "sleep" => {
            let raw = parts
                .next()
                .ok_or_else(|| HarCaptureCdpError::MissingField {
                    kind: kind.to_string(),
                    spec: spec.to_string(),
                })?;
            let seconds: f64 = raw.parse().map_err(|_| HarCaptureCdpError::InvalidSleep {
                        spec: spec.to_string(),
                        value: raw.to_string(),
                    })?;
            Ok(Action::Sleep { seconds })
        }
        _ => Err(HarCaptureCdpError::UnknownAction(spec.to_string())),
    }
}

/// Validated capture plan: positional `cdp_url` + `har_path`, optional
/// `--goto`, `--wait`, and the parsed `--action` list in order.
#[derive(Debug, Clone, PartialEq)]
pub struct CdpCaptureConfig {
    pub cdp_url: String,
    pub har_path: String,
    pub goto: Option<String>,
    pub wait_secs: f64,
    pub actions: Vec<Action>,
}

impl CdpCaptureConfig {
    /// Build a plan; parses every action spec in order. `wait_secs=None`
    /// selects upstream's `--wait 3.0` default.
    pub fn new(
        cdp_url: impl Into<String>,
        har_path: impl Into<String>,
        goto: Option<String>,
        wait_secs: Option<f64>,
        action_specs: &[&str],
    ) -> Result<Self, HarCaptureCdpError> {
        let wait_secs = wait_secs.unwrap_or(DEFAULT_WAIT_SECS);
        if !wait_secs.is_finite() || wait_secs < 0.0 {
            return Err(HarCaptureCdpError::InvalidWait(wait_secs));
        }
        let mut actions = Vec::with_capacity(action_specs.len());
        for spec in action_specs {
            actions.push(parse_action_spec(spec)?);
        }
        Ok(Self {
            cdp_url: cdp_url.into(),
            har_path: har_path.into(),
            goto,
            wait_secs,
            actions,
        })
    }
}

/// Executor seam for the attached browser. The future CDP/Playwright owner
/// implements this; `connect_over_cdp`, context/page picking,
/// `request`/`response` listener attach/detach, `domcontentloaded` +
/// `networkidle` waits, the trailing `time.sleep(wait)`, and the HAR write
/// all live there, not here. The executor must not close the browser.
pub trait CdpPageDriver {
    fn fill(&mut self, selector: &str, text: &str) -> Result<(), HarCaptureCdpError>;
    fn press(&mut self, selector: &str, key: &str) -> Result<(), HarCaptureCdpError>;
    fn click(&mut self, selector: &str) -> Result<(), HarCaptureCdpError>;
    fn goto(&mut self, url: &str) -> Result<(), HarCaptureCdpError>;
    fn sleep_secs(&mut self, seconds: f64) -> Result<(), HarCaptureCdpError>;
    /// `wait_for_load_state("networkidle")`; failures are swallowed by
    /// [`run_actions`] because some pages never fully idle.
    fn wait_for_network_idle(&mut self) -> Result<(), HarCaptureCdpError>;
}

/// Run the parsed actions in order. Mirrors upstream's loop: each action,
/// then a best-effort `networkidle` wait. The first action/driver error
/// aborts with `Err` (no HAR flush); idle-wait errors are ignored.
pub fn run_actions(
    driver: &mut impl CdpPageDriver,
    actions: &[Action],
) -> Result<(), HarCaptureCdpError> {
    for action in actions {
        match action {
            Action::Fill { selector, text } => driver.fill(selector, text)?,
            Action::Press { selector, key } => driver.press(selector, key)?,
            Action::Click { selector } => driver.click(selector)?,
            Action::Goto { url } => driver.goto(url)?,
            Action::Sleep { seconds } => driver.sleep_secs(*seconds)?,
        }
        let _ = driver.wait_for_network_idle();
    }
    Ok(())
}

/// Observed request side of one `request`/`response` event pair. `headers`
/// keeps wire order; `post_data` carries upstream's
/// `{"mimeType": content-type, "text": post}` pair.
#[derive(Debug, Clone, PartialEq)]
pub struct ObservedRequest {
    pub resource_type: String,
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub post_data: Option<PostedData>,
}

/// Upstream `postData`: present only when `req.post_data` is truthy.
#[derive(Debug, Clone, PartialEq)]
pub struct PostedData {
    pub mime_type: String,
    pub text: String,
}

/// Observed response side. `body=None` means `resp.body()` raised, which
/// upstream maps to empty text with no encoding.
#[derive(Debug, Clone, PartialEq)]
pub struct ObservedResponse {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub content_type: String,
    pub body: Option<Vec<u8>>,
}

/// Encode a response body exactly like `_har_entry`: UTF-8 decodes as text,
/// otherwise standard-base64 text with `encoding="base64"`.
pub fn encode_body(raw: &[u8]) -> (String, Option<&'static str>) {
    match std::str::from_utf8(raw) {
        Ok(text) => (text.to_string(), None),
        Err(_) => (base64_encode(raw), Some("base64")),
    }
}

/// Standard RFC 4648 base64 (inline: `base64` lives in dev-dependencies only,
/// so production code cannot depend on it).
fn base64_encode(raw: &[u8]) -> String {
    const TABLE: &[u8; 64] =
        b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity((raw.len() + 2) / 3 * 4);
    for chunk in raw.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 63) as usize] as char);
        out.push(TABLE[((triple >> 12) & 63) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((triple >> 6) & 63) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(triple & 63) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

/// Build one minimal HAR entry from a Playwright request/response pair,
/// mirroring `_har_entry` field for field. `resp=None` is a request with no
/// response (status 0, empty headers/content); `queryString` stays empty
/// because `har_to_client.py` re-parses the URL.
pub fn build_har_entry(req: &ObservedRequest, resp: Option<&ObservedResponse>) -> Value {
    let (body_text, encoding) = match resp.and_then(|r| r.body.as_deref()) {
        Some(raw) => {
            let (text, enc) = encode_body(raw);
            (text, enc.map(str::to_string))
        }
        None => (String::new(), None),
    };
    let request_headers: Vec<Value> = req
        .headers
        .iter()
        .map(|(k, v)| json!({"name": k, "value": v}))
        .collect();
    let (status, response_headers, mime_type) = match resp {
        Some(r) => (
            Value::from(r.status),
            r.headers
                .iter()
                .map(|(k, v)| json!({"name": k, "value": v}))
                .collect::<Vec<Value>>(),
            r.content_type.clone(),
        ),
        None => (Value::from(0), Vec::new(), String::new()),
    };
    let mut content = json!({"mimeType": mime_type, "text": body_text});
    if let Some(enc) = encoding {
        content["encoding"] = Value::from(enc);
    }
    json!({
        "_resourceType": req.resource_type,
        "request": {
            "method": req.method,
            "url": req.url,
            "headers": request_headers,
            "queryString": [],
            "postData": match &req.post_data {
                Some(p) => json!({"mimeType": p.mime_type, "text": p.text}),
                None => json!({}),
            },
        },
        "response": {
            "status": status,
            "headers": response_headers,
            "content": content,
        },
    })
}

/// Build the HAR envelope upstream writes: version `1.2`, creator
/// `har_capture_cdp 0.1`, and the collected entries.
pub fn build_har_log(entries: Vec<Value>) -> Value {
    json!({
        "log": {
            "version": HAR_VERSION,
            "creator": {"name": CREATOR_NAME, "version": CREATOR_VERSION},
            "entries": entries,
        }
    })
}
