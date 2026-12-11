//! Dialog capture + response half of the CDP supervisor.
//!
//! PARITY: `browser/supervisor_dialogs.py` @ a6d60ed (whole module, 307
//! lines). Two capture paths feed one pending-dialog queue: native
//! `Page.javascriptDialogOpening` events (answered with
//! `Page.handleJavaScriptDialog`), and the injected *dialog bridge* — a page
//! script rewriting alert/confirm/prompt into a sync XHR to a magic host we
//! intercept via the CDP `Fetch` domain and answer with
//! `Fetch.fulfillRequest`. `DialogSupervisionMixin` relies on state
//! `CDPSupervisor.__init__` sets.
//!
//! PORT SEAMS (live in `browser/supervisor.py`, PENDING — not this crate):
//! the supervisor loop, `_state_lock`, `_cdp` transport, `_cdp_quiet`
//! best-effort wrapper, asyncio watchdog handles (`call_later`), and the
//! `EVENT_HANDLERS` bound-method table. This module ports the pure
//! decision/param layer as values: dialog records, policy validation, the
//! pending/recent queue transitions, bridge URL parsing, CDP param builders,
//! and the install-bridge call list. The supervisor executes the returned
//! [`CdpCall`]s and arms the timeouts; [`AdmitOutcome`] tells it whether a
//! CDP response is due.
//!
//! DIVERGENCE: upstream `_redact_supervisor_text` calls
//! `agent.redact.redact_sensitive_text(value, force=True)`. That crate is not
//! a dependency here (no new deps), so page-originated text is redacted with
//! the crate's own boundary redactor
//! ([`crate::guard::redact_secrets`]) — same boundary (snapshot dicts only),
//! narrower pattern list (key=value, bearer, well-known token shapes).

use indexmap::IndexMap;
use serde_json::{json, Value};

/// PARITY: `DIALOG_POLICY_MUST_RESPOND` (upstream line 46).
pub const DIALOG_POLICY_MUST_RESPOND: &str = "must_respond";
/// PARITY: `DIALOG_POLICY_AUTO_DISMISS` (upstream line 47).
pub const DIALOG_POLICY_AUTO_DISMISS: &str = "auto_dismiss";
/// PARITY: `DIALOG_POLICY_AUTO_ACCEPT` (upstream line 48).
pub const DIALOG_POLICY_AUTO_ACCEPT: &str = "auto_accept";

/// PARITY: `DEFAULT_DIALOG_POLICY` (upstream line 52).
pub const DEFAULT_DIALOG_POLICY: &str = DIALOG_POLICY_MUST_RESPOND;
/// PARITY: `DEFAULT_DIALOG_TIMEOUT_S` (upstream line 53).
pub const DEFAULT_DIALOG_TIMEOUT_S: f64 = 300.0;

/// PARITY: `RECENT_DIALOGS_MAX` (upstream line 57).
pub const RECENT_DIALOGS_MAX: usize = 20;

/// PARITY: `DIALOG_BRIDGE_HOST` (upstream line 61).
pub const DIALOG_BRIDGE_HOST: &str = "hermes-dialog-bridge.invalid";
/// PARITY: `DIALOG_BRIDGE_URL_PATTERN` (upstream line 62).
pub const DIALOG_BRIDGE_URL_PATTERN: &str = "http://hermes-dialog-bridge.invalid/*";

/// PARITY: `_DIALOG_BRIDGE_SCRIPT` (upstream lines 68-107), byte-exact.
pub const DIALOG_BRIDGE_SCRIPT: &str = r#"
(() => {
  if (window.__hermesDialogBridgeInstalled) return;
  window.__hermesDialogBridgeInstalled = true;
  const ENDPOINT = "http://hermes-dialog-bridge.invalid/";
  function ask(kind, message, defaultPrompt) {
    try {
      const xhr = new XMLHttpRequest();
      const params = new URLSearchParams({
        kind: String(kind || ""),
        message: String(message == null ? "" : message),
        default_prompt: String(defaultPrompt == null ? "" : defaultPrompt),
      });
      xhr.open("GET", ENDPOINT + "?" + params.toString(), false);  // sync
      xhr.send(null);
      if (xhr.status !== 200) return null;
      let parsed;
      try { parsed = JSON.parse(xhr.responseText || ""); } catch (e) { return null; }
      if (kind === "alert") return undefined;
      if (kind === "confirm") return Boolean(parsed && parsed.accept);
      if (kind === "prompt") {
        if (!parsed || !parsed.accept) return null;
        return parsed.prompt_text == null ? "" : String(parsed.prompt_text);
      }
      return null;
    } catch (e) {
      return null;
    }
  }
  window.alert   = function(message) { ask("alert",   message, ""); };
  window.confirm = function(message) {
    const r = ask("confirm", message, "");
    return r === null ? false : Boolean(r);
  };
  window.prompt  = function(message, def) {
    const r = ask("prompt", message, def == null ? "" : def);
    return r === null ? null : String(r);
  };
})();
"#;

/// PARITY: `_VALID_POLICIES` (upstream lines 49-51).
pub fn is_valid_dialog_policy(policy: &str) -> bool {
    matches!(
        policy,
        DIALOG_POLICY_MUST_RESPOND | DIALOG_POLICY_AUTO_DISMISS | DIALOG_POLICY_AUTO_ACCEPT
    )
}

/// PARITY: the `CDPSupervisor.__init__` policy gate
/// (`browser/supervisor.py` lines 109-110):
/// `raise ValueError(f"Invalid dialog_policy {policy!r}; must be one of
/// {sorted(_VALID_POLICIES)}")`. `sorted` order is
/// `['auto_accept', 'auto_dismiss', 'must_respond']`.
pub fn validate_dialog_policy(policy: &str) -> Result<(), String> {
    if is_valid_dialog_policy(policy) {
        Ok(())
    } else {
        Err(format!(
            "Invalid dialog_policy '{policy}'; must be one of ['auto_accept', 'auto_dismiss', 'must_respond']"
        ))
    }
}

/// PARITY: `validate_dialog_action` mirrors the `respond_to_dialog` gate
/// (`browser/supervisor.py` line 194):
/// `if action not in {"accept", "dismiss"}: return _fail(...)`.
/// Returns the `accept` bool on success.
pub fn validate_dialog_action(action: &str) -> Result<bool, String> {
    match action {
        "accept" => Ok(true),
        "dismiss" => Ok(false),
        _ => Err(format!(
            "action must be 'accept' or 'dismiss', got '{action}'"
        )),
    }
}

/// Redact page-originated text before exposing supervisor snapshots.
///
/// PARITY: `_redact_supervisor_text` (upstream lines 26-30). See the module
/// divergence note for the redactor substitution.
pub fn redact_supervisor_text(value: &str) -> String {
    crate::guard::redact_secrets(value)
}

/// PARITY: `_trim_ring` (upstream lines 33-35): cap a ring buffer at `keep`
/// entries once it overflows to 2x (slack reduces churn). Exact Python
/// semantics: below (or at) `keep * 2` the buffer is returned whole —
/// including the `keep == 0` quirk (`events[-0:]` is the whole list).
pub fn trim_ring<T: Clone>(events: Vec<T>, keep: usize) -> Vec<T> {
    if events.len() > keep.saturating_mul(2) {
        if keep == 0 {
            return events;
        }
        events[events.len() - keep..].to_vec()
    } else {
        events
    }
}

/// A JS dialog currently open on some frame's session.
///
/// PARITY: `PendingDialog` (upstream lines 110-125). Field `type` is
/// `dialog_type` here (`type` is reserved); `to_dict` still emits `"type"`.
#[derive(Debug, Clone, PartialEq)]
pub struct PendingDialog {
    pub id: String,
    pub dialog_type: String,
    pub message: String,
    pub default_prompt: String,
    pub opened_at: f64,
    pub cdp_session_id: String,
    pub frame_id: Option<String>,
    /// Bridge XHR path: respond via Fetch.fulfillRequest, NOT
    /// Page.handleJavaScriptDialog.
    pub bridge_request_id: Option<String>,
}

impl PendingDialog {
    /// PARITY: `PendingDialog.to_dict` (upstream lines 124-125): snapshot of
    /// `("id", "type", "message", "default_prompt", "opened_at",
    /// "frame_id")` with page-originated text fields redacted. `None`
    /// `frame_id` serializes as null.
    pub fn to_dict(&self) -> Value {
        json!({
            "id": self.id,
            "type": self.dialog_type,
            "message": redact_supervisor_text(&self.message),
            "default_prompt": redact_supervisor_text(&self.default_prompt),
            "opened_at": self.opened_at,
            "frame_id": self.frame_id,
        })
    }
}

/// A dialog that was opened and then handled (kept in `recent_dialogs`).
///
/// PARITY: `DialogRecord` (upstream lines 128-141).
#[derive(Debug, Clone, PartialEq)]
pub struct DialogRecord {
    pub id: String,
    pub dialog_type: String,
    pub message: String,
    pub opened_at: f64,
    pub closed_at: f64,
    pub closed_by: String,
    pub frame_id: Option<String>,
}

impl DialogRecord {
    /// PARITY: `DialogRecord.to_dict` (upstream lines 140-141).
    pub fn to_dict(&self) -> Value {
        json!({
            "id": self.id,
            "type": self.dialog_type,
            "message": redact_supervisor_text(&self.message),
            "opened_at": self.opened_at,
            "closed_at": self.closed_at,
            "closed_by": self.closed_by,
            "frame_id": self.frame_id,
        })
    }
}

/// One CDP call the supervisor must issue (transport lives on the
/// supervisor loop; cf. `_cdp_quiet`).
#[derive(Debug, Clone, PartialEq)]
pub struct CdpCall {
    pub method: &'static str,
    pub params: Value,
    pub timeout_s: f64,
    pub what: String,
}

/// PARITY: `_install_dialog_bridge` (upstream lines 155-170). Idempotent at
/// the CDP level (Chromium de-dupes identical add-script calls; Fetch.enable
/// replaces prior patterns). `session_id` is truncated to 16 chars for the
/// `what` label (`(session_id or "")[:16]`).
pub fn install_dialog_bridge_calls(session_id: &str) -> [CdpCall; 3] {
    let sid: String = session_id.chars().take(16).collect();
    let what = format!("dialog bridge sid={sid}");
    [
        CdpCall {
            method: "Page.addScriptToEvaluateOnNewDocument",
            params: json!({"source": DIALOG_BRIDGE_SCRIPT, "runImmediately": true}),
            timeout_s: 5.0,
            what: what.clone(),
        },
        CdpCall {
            method: "Fetch.enable",
            params: json!({"patterns": [{"urlPattern": DIALOG_BRIDGE_URL_PATTERN, "requestStage": "Request"}],
                           "handleAuthRequests": false}),
            timeout_s: 5.0,
            what: what.clone(),
        },
        CdpCall {
            method: "Runtime.evaluate",
            params: json!({"expression": DIALOG_BRIDGE_SCRIPT, "returnByValue": true}),
            timeout_s: 3.0,
            what,
        },
    ]
}

/// Whether a Fetch-paused URL is a dialog-bridge XHR.
///
/// PARITY: `DIALOG_BRIDGE_HOST not in url` (upstream line 188).
pub fn is_bridge_url(url: &str) -> bool {
    url.contains(DIALOG_BRIDGE_HOST)
}

/// Decode `%XX` and `+` (application/x-www-form-urlencoded: the bridge sends
/// query params via `URLSearchParams`, and upstream parses with `parse_qs`).
fn percent_decode(input: &str) -> String {
    let mut bytes: Vec<u8> = Vec::with_capacity(input.len());
    let raw = input.as_bytes();
    let mut i = 0;
    while i < raw.len() {
        match raw[i] {
            b'+' => {
                bytes.push(b' ');
                i += 1;
            }
            b'%' if i + 3 <= raw.len() => {
                let hex = &raw[i + 1..i + 3];
                match std::str::from_utf8(hex)
                    .ok()
                    .and_then(|h| u8::from_str_radix(h, 16).ok())
                {
                    Some(byte) => {
                        bytes.push(byte);
                        i += 3;
                    }
                    None => {
                        bytes.push(b'%');
                        i += 1;
                    }
                }
            }
            b => {
                bytes.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

/// First value wins (upstream `parse_qs` returns lists; `{k: v[0] ...}`).
fn first_query_value(query: &str, name: &str) -> Option<String> {
    for pair in query.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (k, v) = match pair.find('=') {
            Some(idx) => (&pair[..idx], &pair[idx + 1..]),
            None => (pair, ""),
        };
        if percent_decode(k) == name {
            return Some(percent_decode(v));
        }
    }
    None
}

/// Parsed dialog-bridge XHR query.
///
/// PARITY: `_on_fetch_paused` bridge branch (upstream lines 191-196):
/// `q = {k: v[0] for k, v in parse_qs(urlparse(url).query).items()}`,
/// `type=q.get("kind") or "alert"`, `message=q.get("message", "")`,
/// `default_prompt=q.get("default_prompt", "")`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeQuery {
    pub kind: String,
    pub message: String,
    pub default_prompt: String,
}

impl BridgeQuery {
    pub fn parse(url: &str) -> Self {
        let query = url.find('?').map(|idx| &url[idx + 1..]).unwrap_or("");
        let query = query.split('#').next().unwrap_or("");
        let kind = first_query_value(query, "kind")
            .filter(|k| !k.is_empty())
            .unwrap_or_else(|| "alert".to_string());
        let message = first_query_value(query, "message").unwrap_or_default();
        let default_prompt = first_query_value(query, "default_prompt").unwrap_or_default();
        BridgeQuery {
            kind,
            message,
            default_prompt,
        }
    }
}

/// PARITY: `Fetch.continueRequest` passthrough (upstream lines 189-190).
pub fn continue_request_params(request_id: &str) -> Value {
    json!({"requestId": request_id})
}

/// The `prompt_text` carried in a bridge fulfill body.
///
/// PARITY: `_respond` bridge branch (upstream line 233):
/// `(prompt_text or "") if dialog.type == "prompt" else ""`.
pub fn bridge_prompt_text<'a>(prompt_text: Option<&'a str>, dialog_type: &str) -> &'a str {
    if dialog_type == "prompt" {
        prompt_text.unwrap_or("")
    } else {
        ""
    }
}

/// Standard base64 (RFC 4648, padded). `Fetch.fulfillRequest` takes the body
/// base64-encoded (upstream line 239: `base64.b64encode(body).decode()`).
/// Implemented on std only so production gains no dependency.
pub fn base64_encode(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] =
        b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(ALPHABET[((triple >> 18) & 63) as usize] as char);
        out.push(ALPHABET[((triple >> 12) & 63) as usize] as char);
        if chunk.len() > 1 {
            out.push(ALPHABET[((triple >> 6) & 63) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(ALPHABET[(triple & 63) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

/// PARITY: `_respond` bridge branch (upstream lines 231-241): fulfill body
/// `{"accept", "dialog_id", "prompt_text"}` JSON-encoded then base64'd, with
/// `Content-Type: application/json` + `Access-Control-Allow-Origin: *`.
pub fn fetch_fulfill_params(
    request_id: &str,
    dialog: &PendingDialog,
    accept: bool,
    prompt_text: Option<&str>,
) -> Value {
    let body = json!({
        "accept": accept,
        "dialog_id": dialog.id,
        "prompt_text": bridge_prompt_text(prompt_text, &dialog.dialog_type),
    });
    let encoded = base64_encode(body.to_string().as_bytes());
    json!({
        "requestId": request_id,
        "responseCode": 200,
        "responseHeaders": [
            {"name": "Content-Type", "value": "application/json"},
            {"name": "Access-Control-Allow-Origin", "value": "*"},
        ],
        "body": encoded,
    })
}

/// PARITY: `_respond` native branch (upstream lines 243-246): `{"accept"}`
/// plus `promptText` only when `prompt_text is not None and
/// dialog.type == "prompt"`.
pub fn handle_dialog_params(
    accept: bool,
    prompt_text: Option<&str>,
    dialog_type: &str,
) -> Value {
    let mut params = json!({"accept": accept});
    if prompt_text.is_some() && dialog_type == "prompt" {
        params["promptText"] = Value::String(prompt_text.unwrap_or("").to_string());
    }
    params
}

/// PARITY: `_dialog_timeout_expired` warning (upstream lines 268-269):
/// `"CDP supervisor %s: dialog %s (%s) auto-dismissed after %ss timeout"`.
/// The timeout renders with Python float formatting (`300.0`, not `300`).
pub fn timeout_warning(task_id: &str, dialog_id: &str, dialog_type: &str, timeout_s: f64) -> String {
    format!(
        "CDP supervisor {task_id}: dialog {dialog_id} ({dialog_type}) auto-dismissed after {}s timeout",
        format_python_float(timeout_s)
    )
}

/// Python `str(float)`: integral values keep one decimal (`300.0`).
fn format_python_float(value: f64) -> String {
    if value.is_finite() && value.fract() == 0.0 {
        format!("{value:.1}")
    } else {
        format!("{value}")
    }
}

/// Python `repr(list[str])`: `['d-1', 'd-2']` (single quotes).
fn format_str_list(items: &[&str]) -> String {
    let mut out = String::from("[");
    for (i, item) in items.iter().enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        out.push('\'');
        out.push_str(item);
        out.push('\'');
    }
    out.push(']');
    out
}

/// What `_admit_dialog` decided: queue the dialog (supervisor arms the
/// watchdog) or answer immediately under an auto policy (already archived as
/// `auto_policy`; the supervisor only performs the CDP response).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AdmitOutcome {
    Queued { id: String },
    AutoRespond { id: String, accept: bool, prompt_text: String },
}

/// Pure port of the supervisor's dialog queue (the fields
/// `CDPSupervisor.__init__` sets, minus the loop/thread/transport).
/// Insertion order is load-bearing (`_on_dialog_closed` retires the *oldest*
/// native dialog on a session), hence `IndexMap`.
#[derive(Debug)]
pub struct DialogState {
    seq: u64,
    policy: String,
    timeout_s: f64,
    page_session_id: String,
    pending: IndexMap<String, PendingDialog>,
    recent: Vec<DialogRecord>,
}

impl DialogState {
    /// PARITY: `CDPSupervisor.__init__` dialog fields
    /// (`browser/supervisor.py` lines 107-141): invalid policy raises.
    pub fn new(
        policy: &str,
        timeout_s: f64,
        page_session_id: Option<&str>,
    ) -> Result<Self, String> {
        validate_dialog_policy(policy)?;
        Ok(DialogState {
            seq: 0,
            policy: policy.to_string(),
            timeout_s,
            page_session_id: page_session_id.unwrap_or("").to_string(),
            pending: IndexMap::new(),
            recent: Vec::new(),
        })
    }

    pub fn pending_len(&self) -> usize {
        self.pending.len()
    }

    /// The auto-dismiss watchdog delay the supervisor arms per queued dialog
    /// (`dialog_timeout_s`); the transport lives on the supervisor loop.
    pub fn timeout_s(&self) -> f64 {
        self.timeout_s
    }

    pub fn pending_ids(&self) -> Vec<String> {
        self.pending.keys().cloned().collect()
    }

    pub fn get_pending(&self, id: &str) -> Option<&PendingDialog> {
        self.pending.get(id)
    }

    pub fn recent(&self) -> &[DialogRecord] {
        &self.recent
    }

    pub fn pending_snapshot(&self) -> Vec<&PendingDialog> {
        self.pending.values().collect()
    }

    /// Last `RECENT_DIALOGS_MAX` records, as `snapshot()` exposes them.
    pub fn recent_for_snapshot(&self) -> &[DialogRecord] {
        let len = self.recent.len();
        &self.recent[len.saturating_sub(RECENT_DIALOGS_MAX)..]
    }

    fn archive_locked(&mut self, dialog: &PendingDialog, closed_by: &str, closed_at: f64) {
        let record = DialogRecord {
            id: dialog.id.clone(),
            dialog_type: dialog.dialog_type.clone(),
            message: dialog.message.clone(),
            opened_at: dialog.opened_at,
            closed_at,
            closed_by: closed_by.to_string(),
            frame_id: dialog.frame_id.clone(),
        };
        let mut next = Vec::with_capacity(self.recent.len() + 1);
        next.extend(self.recent.iter().cloned());
        next.push(record);
        self.recent = trim_ring(next, RECENT_DIALOGS_MAX);
    }

    /// PARITY: `_admit_dialog` (upstream lines 198-222). Auto policies
    /// archive FIRST (tagged `auto_policy`) so the `closed` event that
    /// follows our own response is never re-archived as `remote`; the
    /// supervisor performs the actual `_respond_quiet`. Otherwise the dialog
    /// is queued and the supervisor arms `dialog_timeout_s`.
    #[allow(clippy::too_many_arguments)]
    pub fn admit_dialog(
        &mut self,
        dialog_type: &str,
        message: &str,
        default_prompt: &str,
        session_id: Option<&str>,
        frame_id: Option<&str>,
        bridge_request_id: Option<&str>,
        opened_at: f64,
    ) -> AdmitOutcome {
        self.seq += 1;
        let dialog = PendingDialog {
            id: format!("d-{}", self.seq),
            dialog_type: dialog_type.to_string(),
            message: message.to_string(),
            default_prompt: default_prompt.to_string(),
            opened_at,
            cdp_session_id: session_id
                .filter(|s| !s.is_empty())
                .unwrap_or(&self.page_session_id)
                .to_string(),
            frame_id: frame_id.map(str::to_string),
            bridge_request_id: bridge_request_id.map(str::to_string),
        };
        // PARITY: `auto = {AUTO_DISMISS: (False, ""), AUTO_ACCEPT: (True,
        // default_prompt)}.get(self.dialog_policy)` (upstream lines 209-210).
        let auto = match self.policy.as_str() {
            s if s == DIALOG_POLICY_AUTO_DISMISS => Some((false, String::new())),
            s if s == DIALOG_POLICY_AUTO_ACCEPT => {
                Some((true, dialog.default_prompt.clone()))
            }
            _ => None,
        };
        if let Some((accept, prompt_text)) = auto {
            self.archive_locked(&dialog, "auto_policy", opened_at);
            return AdmitOutcome::AutoRespond {
                id: dialog.id,
                accept,
                prompt_text,
            };
        }
        let id = dialog.id.clone();
        self.pending.insert(id.clone(), dialog);
        AdmitOutcome::Queued { id }
    }

    /// PARITY: `_retire_dialog` queue half (upstream lines 276-284): remove
    /// a pending dialog, archiving it with `closed_by`. Watchdog-handle
    /// cancellation lives on the supervisor loop. Returns true when a
    /// dialog was retired.
    pub fn retire_dialog(&mut self, dialog_id: &str, closed_by: &str, closed_at: f64) -> bool {
        match self.pending.shift_remove(dialog_id) {
            Some(dialog) => {
                self.archive_locked(&dialog, closed_by, closed_at);
                true
            }
            None => false,
        }
    }

    /// PARITY: `_dialog_timeout_expired` queue half (upstream lines 263-272):
    /// archive with the `watchdog` tag BEFORE unblocking the page; the
    /// supervisor logs [`timeout_warning`] and performs `_respond_quiet`.
    /// Returns the retired dialog for the response, or `None` when already
    /// gone.
    pub fn timeout_expired(&mut self, dialog_id: &str, now: f64) -> Option<PendingDialog> {
        let dialog = self.pending.get(dialog_id)?.clone();
        self.retire_dialog(dialog_id, "watchdog", now);
        Some(dialog)
    }

    /// PARITY: `_on_dialog_closed` (upstream lines 292-300):
    /// `Page.javascriptDialogClosed` carries only result/userInput — match by
    /// session id and clear the *oldest* native dialog on it (the JS thread
    /// blocks while a dialog is up, so at most one is in flight). Bridge
    /// dialogs resolve via Fetch. Returns the retired id, if any.
    pub fn closed_by_remote(&mut self, session_id: Option<&str>, now: f64) -> Option<String> {
        let Some(session_id) = session_id else {
            return None;
        };
        let candidate = self
            .pending
            .values()
            .find(|d| d.cdp_session_id == session_id && d.bridge_request_id.is_none())
            .map(|d| d.id.clone())?;
        self.retire_dialog(&candidate, "remote", now);
        Some(candidate)
    }

    /// PARITY: the pending-selection half of `respond_to_dialog`
    /// (`browser/supervisor.py` lines 196-209). Supervisor-active and
    /// loop-availability gates live with the supervisor; the error strings
    /// here are verbatim.
    pub fn select_for_response(&self, dialog_id: Option<&str>) -> Result<String, String> {
        if self.pending.is_empty() {
            return Err("no dialog is currently open".to_string());
        }
        if let Some(wanted) = dialog_id {
            return match self.pending.get(wanted) {
                Some(dialog) => Ok(dialog.id.clone()),
                None => {
                    let mut known: Vec<&str> =
                        self.pending.keys().map(String::as_str).collect();
                    known.sort_unstable();
                    Err(format!(
                        "dialog_id '{wanted}' not found (known: {})",
                        format_str_list(&known)
                    ))
                }
            };
        }
        if self.pending.len() > 1 {
            let candidates: Vec<&str> = self.pending.values().map(|d| d.id.as_str()).collect();
            return Err(format!(
                "{} pending dialogs; specify dialog_id. Candidates: {}",
                self.pending.len(),
                format_str_list(&candidates)
            ));
        }
        Ok(self.pending.values().next().map(|d| d.id.clone()).unwrap_or_default())
    }
}

/// Current wall-clock seconds (port of `time.time()` call sites).
pub fn now_seconds() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

/// PARITY: `EVENT_HANDLERS` keys (upstream lines 303-307) — CDP event to
/// handler; the bound-method table itself lives on the supervisor.
pub const EVENT_HANDLER_NAMES: [&str; 3] = [
    "Page.javascriptDialogOpening",
    "Page.javascriptDialogClosed",
    "Fetch.requestPaused",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_vectors() {
        assert_eq!(base64_encode(b""), "");
        assert_eq!(base64_encode(b"f"), "Zg==");
        assert_eq!(base64_encode(b"fo"), "Zm8=");
        assert_eq!(base64_encode(b"foo"), "Zm9v");
        assert_eq!(base64_encode(b"foobar"), "Zm9vYmFy");
    }
}
