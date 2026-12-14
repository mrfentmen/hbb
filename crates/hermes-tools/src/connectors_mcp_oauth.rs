//! Connection-card OAuth worker and callback receiver.
//!
//! PARITY: `tools/connectors/mcp_oauth.py` @ a6d60ed (whole module, 360 lines).
//!
//! The MCP SDK keeps discovery, DCR, PKCE, state validation and token
//! exchange. This module only moves the human/browser callbacks from a
//! loopback listener into the card flow, with rollback around the probe:
//! failures before `initialize` restore the pre-attempt token snapshot and
//! the removed server entry; a cancel parked inside the token request is
//! enforced at the single commit point (`_COMMIT_GUARD`).
//!
//! Seams (same behavior, caller-provided IO until those crates land):
//! - token files (`HermesTokenStorage`), the server-entry manager
//!   (`tools.mcp.oauth_manager`), the config probe/save
//!   (`hermes_cli.mcp_config`), the live reconnect
//!   (`tools.mcp.loop.reconnect_mcp_server`), secret/home scopes and the
//!   dashboard flow context arrive as traits/closures — no new deps.
//! - the loopback HTTP serve lives with the session bridge
//!   (`tui_gateway.mcp_oauth_sessions`); here the receiver only allocates
//!   the ephemeral 127.0.0.1 port and formats `redirect_uri`, and the
//!   request classification (`callback` vs 404 vs reject) is pure so the
//!   bridge and the tests share it.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use thiserror::Error;

/// PARITY: `URL_TIMEOUT_SECONDS = 30.0` (start waits this long for the SDK
/// authorization URL).
pub const URL_TIMEOUT_SECONDS: f64 = 30.0;

/// Filename -> bytes of the pre-attempt token state
/// (`HermesTokenStorage.snapshot`, upstream `dict[str, bytes]`).
pub type TokenBackup = BTreeMap<String, Vec<u8>>;

/// One discovered tool (`{"name", "description"}` upstream).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolEntry {
    pub name: String,
    pub description: String,
}

impl ToolEntry {
    pub fn new(name: impl Into<String>, description: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            description: description.into(),
        }
    }
}

/// The user canceled before commit; nothing is kept (upstream
/// `AttemptCanceled(RuntimeError)`).
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("canceled")]
pub struct AttemptCanceled;

/// `client_redirect_uri` failed the RFC 8252 loopback allowlist (upstream
/// `ValueError`).
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error(
    "client_redirect_uri must be a loopback http URL like http://127.0.0.1:<port>/callback"
)]
pub struct RedirectUriError {
    pub uri: String,
}

/// Commit outcome (upstream `_commit` raises).
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum CommitError {
    #[error("canceled")]
    Canceled,
    #[error("'{0}' was rejected: suspicious command/args configuration")]
    Rejected(String),
}

/// Flow-level errors mirroring the dashboard bridge raises.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum FlowError {
    #[error("OAuth authorization URL did not include state")]
    MissingState,
    #[error("OAuth flow already ended")]
    AlreadyEnded,
    #[error("OAuth callback already received")]
    CallbackAlreadyReceived,
    #[error("OAuth callback state mismatch")]
    StateMismatch,
    #[error("OAuth callback did not include code or error")]
    MissingCodeOrError,
    #[error("Timed out waiting for MCP authorization URL")]
    TimedOutWaitingForAuthorizationUrl,
    #[error("MCP OAuth flow ended before authorization: {0}")]
    EndedBeforeAuthorization(String),
    #[error("OAuth authorization failed: {0}")]
    AuthorizationFailed(String),
    #[error("OAuth callback did not include an authorization code")]
    MissingAuthorizationCode,
}

/// Probe failure (upstream `_probe_single_server` raise + `details`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProbeError {
    pub message: String,
    pub initialized: bool,
    pub failure_class: Option<String>,
}

impl ProbeError {
    pub fn new(message: impl Into<String>, initialized: bool) -> Self {
        Self {
            message: message.into(),
            initialized,
            failure_class: None,
        }
    }
}

/// `probe_with_rollback` terminal failures.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ProbeRollbackError {
    #[error("{0}")]
    AuthRequired(String),
    #[error("canceled")]
    Canceled,
    #[error("{0}")]
    Failed(String),
    #[error("'{0}' was rejected: suspicious command/args configuration")]
    Rejected(String),
}

/// `start` validation / wait failures.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum StartError {
    #[error("'{0}' is not a configured MCP server")]
    UnknownServer(String),
    #[error("'{0}' is a stdio server: it takes env keys, not OAuth")]
    StdioServer(String),
    #[error(transparent)]
    Redirect(#[from] RedirectUriError),
    #[error("timed out waiting for the authorization URL for '{0}'")]
    UrlTimeout(String),
    #[error("{0}")]
    FlowFailed(String),
}

/// Seams: token files on disk.
pub trait TokenStore {
    fn snapshot(&self) -> TokenBackup;
    fn restore(&mut self, backup: &TokenBackup);
    fn remove(&mut self);
}

/// Seams: the server-entry manager (`get_manager()`).
pub trait EntryStore {
    fn remove_entry(&mut self, server: &str, hermes_home: &str) -> Option<Value>;
    fn restore_entry(&mut self, server: &str, entry: Option<Value>, hermes_home: &str);
}

/// Seams: `hermes_cli.mcp_config._probe_single_server`.
pub trait ServerProber {
    fn probe(&self, server: &str, cfg: &Value) -> Result<Vec<ToolEntry>, ProbeError>;
}

/// Seams: `hermes_cli.mcp_config._save_mcp_server`.
pub trait ServerSaver {
    fn save(&self, server: &str, cfg: &Value) -> bool;
}

/// Seams: `tools.mcp.loop.reconnect_mcp_server`.
pub trait Reconnector {
    fn reconnect(&self, server: &str);
}

/// Live flow state (upstream `DashboardOAuthFlow` fields touched here plus
/// the card extras: backup, committed/cancelled, tools, discovery_error).
#[derive(Debug, Clone)]
pub struct FlowState {
    pub flow_id: String,
    pub server_name: String,
    pub hermes_home: String,
    pub redirect_uri: String,
    pub reconnect_live: bool,
    pub status: String,
    pub authorization_url: Option<String>,
    pub error: Option<String>,
    pub tools: Vec<ToolEntry>,
    pub discovery_error: String,
    pub cancelled: bool,
    pub committed: bool,
    pub worker_done: bool,
    pub backup: Option<TokenBackup>,
    pub inherited_backup: Option<TokenBackup>,
    pub failure_class: Option<String>,
    expected_state: Option<String>,
    callback: Option<(String, Option<String>, Option<String>)>,
    callback_error: Option<String>,
    callback_ready: bool,
}

impl FlowState {
    pub fn new(flow_id: &str, server_name: &str, hermes_home: &str, redirect_uri: &str) -> Self {
        Self {
            flow_id: flow_id.to_string(),
            server_name: server_name.to_string(),
            hermes_home: hermes_home.to_string(),
            redirect_uri: redirect_uri.to_string(),
            reconnect_live: false,
            status: "starting".to_string(),
            authorization_url: None,
            error: None,
            tools: Vec::new(),
            discovery_error: String::new(),
            cancelled: false,
            committed: false,
            worker_done: false,
            backup: None,
            inherited_backup: None,
            failure_class: None,
            expected_state: None,
            callback: None,
            callback_error: None,
            callback_ready: false,
        }
    }

    pub fn snapshot(&self) -> Value {
        json!({
            "flow_id": self.flow_id,
            "server_name": self.server_name,
            "status": self.status,
            "authorization_url": self.authorization_url,
            "error": self.error,
        })
    }

    /// PARITY: `publish_authorization_url` (pins `state`, re-mint closed).
    pub fn publish_authorization_url(&mut self, url: &str) -> Result<(), FlowError> {
        let state = parse_query_param(url, "state").ok_or(FlowError::MissingState)?;
        if self.cancelled {
            return Err(FlowError::AlreadyEnded);
        }
        if self.status == "approved" || self.status == "error" {
            // PARITY: `_reopen_ended_attempt` — drop the spent URL/state.
            self.authorization_url = None;
            self.expected_state = None;
            self.callback = None;
            self.callback_error = None;
            self.callback_ready = false;
            self.error = None;
            self.status = "starting".to_string();
        }
        self.expected_state = Some(state);
        self.authorization_url = Some(url.to_string());
        self.status = "authorization_required".to_string();
        Ok(())
    }

    /// PARITY: `deliver_callback` (exact state match, single receipt).
    pub fn deliver_callback(
        &mut self,
        code: Option<&str>,
        state: Option<&str>,
        error: Option<&str>,
        iss: Option<&str>,
    ) -> Result<(), FlowError> {
        if self.callback_ready {
            return Err(FlowError::CallbackAlreadyReceived);
        }
        let ok = self
            .expected_state
            .as_ref()
            .zip(state)
            .map(|(e, s)| constant_time_eq(e, s))
            .unwrap_or(false);
        if !ok {
            return Err(FlowError::StateMismatch);
        }
        if let Some(error) = error {
            self.callback_error = Some(error.to_string());
        } else if let Some(code) = code {
            self.callback = Some((
                code.to_string(),
                state.map(str::to_string),
                iss.map(str::to_string),
            ));
        } else {
            self.callback_error =
                Some("OAuth callback did not include code or error".to_string());
        }
        self.callback_ready = true;
        Ok(())
    }

    /// PARITY: `mark_approved`.
    pub fn mark_approved(&mut self) -> Result<(), FlowError> {
        if self.status == "error" {
            return Err(FlowError::AlreadyEnded);
        }
        self.status = "approved".to_string();
        self.error = None;
        Ok(())
    }

    /// PARITY: `mark_error(error, cancelled=)` — first reason wins, wakes
    /// waiters, cancelled outranks an ended record.
    pub fn mark_error(&mut self, error: &str, cancelled: bool) {
        self.cancelled = self.cancelled || cancelled;
        if self.status == "approved" || self.status == "error" {
            return;
        }
        self.status = "error".to_string();
        self.error = Some(if error.is_empty() {
            "MCP OAuth flow failed before the callback was received (empty error message)"
                .to_string()
        } else {
            error.to_string()
        });
        if self.callback.is_none() && self.callback_error.is_none() {
            self.callback_error = self.error.clone();
        }
        self.callback_ready = true;
    }

    pub fn mark_worker_done(&mut self) {
        self.worker_done = true;
    }
}

/// Shared handle (the flow is touched from the worker and the HTTP thread).
#[derive(Clone)]
pub struct FlowHandle {
    inner: Arc<Mutex<FlowState>>,
    signal: Arc<Condvar>,
}

impl FlowHandle {
    pub fn new(state: FlowState) -> Self {
        Self {
            inner: Arc::new(Mutex::new(state)),
            signal: Arc::new(Condvar::new()),
        }
    }

    pub fn with_lock<R>(&self, f: impl FnOnce(&mut FlowState) -> R) -> R {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let out = f(&mut guard);
        self.signal.notify_all();
        out
    }

    pub fn snapshot(&self) -> Value {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .snapshot()
    }
}

fn commit_guard() -> &'static Mutex<()> {
    static GUARD: OnceLock<Mutex<()>> = OnceLock::new();
    GUARD.get_or_init(|| Mutex::new(()))
}

fn active_registry() -> &'static Mutex<HashMap<(String, String), String>> {
    static ACTIVE: OnceLock<Mutex<HashMap<(String, String), String>>> = OnceLock::new();
    ACTIVE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Test/bridge seam: clear the process `(home, server) -> flow_id` map.
pub fn clear_active_registry() {
    active_registry().lock().unwrap().clear();
}

pub fn active_insert(hermes_home: &str, server: &str, flow_id: &str) -> Option<String> {
    active_registry()
        .lock()
        .unwrap()
        .insert(
            (hermes_home.to_string(), server.to_string()),
            flow_id.to_string(),
        )
}

pub fn active_get(hermes_home: &str, server: &str) -> Option<String> {
    active_registry()
        .lock()
        .unwrap()
        .get(&(hermes_home.to_string(), server.to_string()))
        .cloned()
}

pub fn active_remove_if_match(hermes_home: &str, server: &str, flow_id: &str) {
    let mut map = active_registry().lock().unwrap();
    if map.get(&(hermes_home.to_string(), server.to_string()))
        == Some(&flow_id.to_string())
    {
        map.remove(&(hermes_home.to_string(), server.to_string()));
    }
}

/// PARITY: `cancel_attempt` — True when already committed (auth stays).
pub fn cancel_attempt(flow: &FlowHandle) -> bool {
    let already_committed = {
        let _guard = commit_guard().lock().unwrap();
        let mut done = false;
        flow.with_lock(|s| {
            if s.committed {
                done = true;
            } else {
                s.cancelled = true;
            }
        });
        done
    };
    if already_committed {
        return true;
    }
    // Wakes a worker parked on the browser; a cancelled flow is never re-minted.
    flow.with_lock(|s| s.mark_error("canceled", true));
    false
}

/// PARITY: `_commit` — the single cancel/commit ordering point.
pub fn commit(
    server_name: &str,
    cfg: &Value,
    on_commit: Option<&dyn Fn()>,
    flow: Option<&FlowHandle>,
    saver: &dyn ServerSaver,
) -> Result<(), CommitError> {
    let _guard = commit_guard().lock().unwrap();
    if let Some(flow) = flow {
        let cancelled = flow.inner.lock().unwrap().cancelled;
        if cancelled {
            return Err(CommitError::Canceled);
        }
    }
    if !saver.save(server_name, cfg) {
        return Err(CommitError::Rejected(server_name.to_string()));
    }
    if let Some(cb) = on_commit {
        cb();
    }
    if let Some(flow) = flow {
        flow.with_lock(|s| {
            s.committed = true;
        });
    }
    Ok(())
}

/// PARITY: `probe_with_rollback` — rollback through initialize, commit
/// authorization before tool discovery.
#[allow(clippy::too_many_arguments)]
pub fn probe_with_rollback(
    server_name: &str,
    cfg: &Value,
    hermes_home: &str,
    flow: &FlowHandle,
    reconnect_live: bool,
    storage: &mut dyn TokenStore,
    manager: &mut dyn EntryStore,
    prober: &dyn ServerProber,
    saver: &dyn ServerSaver,
    reconnector: &dyn Reconnector,
    tokens_present: &dyn Fn() -> bool,
    on_commit: Option<&dyn Fn()>,
) -> Result<(), ProbeRollbackError> {
    // A replaced still-running attempt starts from the older snapshot.
    let backup = flow.with_lock(|s| {
        s.inherited_backup.clone().or_else(|| {
            let snap = storage.snapshot();
            s.backup = Some(snap.clone());
            Some(snap)
        })
    });
    // `flow.backup` mirrors upstream even when inherited.
    if let Some(ref snap) = backup {
        flow.with_lock(|s| {
            s.backup = Some(snap.clone());
        });
    }
    let undo = |flow: &FlowHandle, storage: &mut dyn TokenStore, manager: &mut dyn EntryStore, previous: &Option<Value>, backup: &Option<TokenBackup>| {
        let current = active_get(hermes_home, server_name);
        let mine = flow.snapshot()["flow_id"].as_str().unwrap_or("").to_string();
        if current.is_some() && current.as_deref() != Some(mine.as_str()) {
            // A newer attempt owns the token files; an older one must not write over it.
            return;
        }
        if let Some(snap) = backup {
            storage.restore(snap);
        }
        manager.restore_entry(server_name, previous.clone(), hermes_home);
    };

    let previous_entry = manager.remove_entry(server_name, hermes_home);
    let mut tools: Vec<ToolEntry> = Vec::new();
    let mut discovery_error = String::new();
    match prober.probe(server_name, cfg) {
        Ok(found) => {
            // Upstream fills `details["initialized"]` inside the probe;
            // success counts as initialized — only missing tokens roll back.
            tools = found;
            if !tokens_present() {
                let msg = "The server responded, but no OAuth token was obtained — this provider may require a manually-registered OAuth client.".to_string();
                undo(flow, storage, manager, &previous_entry, &backup);
                return Err(ProbeRollbackError::AuthRequired(msg));
            }
        }
        Err(err) => {
            if !err.initialized {
                undo(flow, storage, manager, &previous_entry, &backup);
                return Err(ProbeRollbackError::Failed(exception_message(
                    &err.message,
                    "RuntimeError",
                )));
            }
            tools = Vec::new();
            discovery_error = exception_message(&err.message, "RuntimeError");
        }
    }
    match commit(server_name, cfg, on_commit, Some(flow), saver) {
        Err(CommitError::Canceled) => {
            undo(flow, storage, manager, &previous_entry, &backup);
            return Err(ProbeRollbackError::Canceled);
        }
        Err(CommitError::Rejected(_)) => {
            // Upstream `_commit` raises; the save-reject propagates without
            // undo (only `AttemptCanceled` rolls back here).
            return Err(ProbeRollbackError::Rejected(server_name.to_string()));
        }
        Ok(()) => {}
    }
    flow.with_lock(|s| {
        s.tools = tools.clone();
        s.discovery_error = discovery_error.clone();
        let _ = s.mark_approved();
    });
    if !discovery_error.is_empty() {
        return Ok(());
    }
    if reconnect_live {
        reconnector.reconnect(server_name);
    }
    Ok(())
}

/// PARITY: `_reuse_saved_authorization` — connect with on-disk tokens, no
/// browser step; any failure falls through to the interactive flow.
pub fn reuse_saved_authorization(
    server_name: &str,
    cfg: &Value,
    flow: &FlowHandle,
    on_commit: Option<&dyn Fn()>,
    tokens_present: &dyn Fn() -> bool,
    probe_suppressed: &dyn Fn() -> Result<Vec<ToolEntry>, ProbeError>,
    saver: &dyn ServerSaver,
) -> bool {
    if !tokens_present() {
        return false;
    }
    let tools = match probe_suppressed() {
        Ok(tools) => tools,
        Err(_) => return false,
    };
    if commit(server_name, cfg, on_commit, Some(flow), saver).is_err() {
        return false;
    }
    flow.with_lock(|s| {
        s.tools = tools;
        s.discovery_error = String::new();
        let _ = s.mark_approved();
    });
    true
}

/// `str(exc)`, or the type name when empty (so `mark_error` never blanks).
pub fn exception_message(message: &str, type_name: &str) -> String {
    if message.is_empty() {
        type_name.to_string()
    } else {
        message.to_string()
    }
}

/// `Could not connect to '<server>' (...)` wrapper for bare connect failures.
pub fn format_connect_failed(server_name: &str, message: &str) -> String {
    if server_name.is_empty() || message.contains(server_name) {
        message.to_string()
    } else {
        format!(
            "Could not connect to '{server_name}' ({message}). Check its URL and that this machine can reach it."
        )
    }
}

/// Apply the worker error arm (`run_worker` except): humanize fallback,
/// connect_failed prefix, class rides on the flow.
pub fn apply_worker_error(
    flow: &FlowHandle,
    server_name: &str,
    failure_class: &str,
    message: &str,
    humanized: Option<&str>,
) {
    let mut msg = humanized.unwrap_or(message).to_string();
    if msg.is_empty() {
        msg = "RuntimeError".to_string();
    }
    if failure_class == "connect_failed" {
        msg = format_connect_failed(server_name, &msg);
    }
    flow.with_lock(|s| {
        s.failure_class = Some(failure_class.to_string());
        s.mark_error(&msg, false);
    });
}

/// Worker finally arm: mark done, release the per-server slot, run `on_done`.
pub fn finish_worker(
    hermes_home: &str,
    server_name: &str,
    flow: &FlowHandle,
    on_done: Option<&dyn Fn()>,
) {
    let flow_id = flow.snapshot()["flow_id"]
        .as_str()
        .unwrap_or("")
        .to_string();
    flow.with_lock(|s| s.mark_worker_done());
    {
        let _guard = commit_guard().lock().unwrap();
        active_remove_if_match(hermes_home, server_name, &flow_id);
    }
    if let Some(cb) = on_done {
        cb();
    }
}

/// Accept only plain-http loopback URLs (RFC 8252).
pub fn validate_client_redirect_uri(uri: &str) -> Result<String, RedirectUriError> {
    let trimmed = uri.trim();
    let failed = || RedirectUriError {
        uri: uri.to_string(),
    };
    let (scheme, rest) = trimmed.split_once("://").ok_or_else(failed)?;
    if scheme.to_ascii_lowercase() != "http" {
        return Err(failed());
    }
    // Authority is up to the first `/`, `?` or `#`.
    let auth_end = rest
        .find(|c| c == '/' || c == '?' || c == '#')
        .unwrap_or(rest.len());
    let authority = &rest[..auth_end];
    let mut path = if auth_end < rest.len() {
        // Keep only the path part (drop query/fragment like `urlparse().path`).
        let after = &rest[auth_end..];
        if after.starts_with('/') {
            let path_end = after.find(|c| c == '?' || c == '#').unwrap_or(after.len());
            &after[..path_end]
        } else {
            ""
        }
    } else {
        ""
    };
    if path.is_empty() {
        path = "/callback";
    }
    if authority.contains('@') {
        // `username`/`password` must both be absent.
        return Err(failed());
    }
    let (host, port): (String, u16) = if authority.starts_with('[') {
        let close = authority.find(']').ok_or_else(failed)?;
        let host = authority[1..close].to_ascii_lowercase();
        let tail = &authority[close + 1..];
        let port_str = tail.strip_prefix(':').ok_or_else(failed)?;
        if port_str.is_empty() || !port_str.bytes().all(|b| b.is_ascii_digit()) {
            return Err(failed());
        }
        let port: u16 = port_str.parse().map_err(|_| failed())?;
        if port == 0 {
            return Err(failed());
        }
        (host, port)
    } else {
        let (host_part, port_str) = authority.rsplit_once(':').ok_or_else(failed)?;
        if host_part.is_empty() || port_str.is_empty() {
            return Err(failed());
        }
        if !port_str.bytes().all(|b| b.is_ascii_digit()) {
            return Err(failed());
        }
        let port: u16 = port_str.parse().map_err(|_| failed())?;
        if port == 0 {
            return Err(failed());
        }
        (host_part.to_ascii_lowercase(), port)
    };
    if host != "127.0.0.1" && host != "localhost" && host != "::1" {
        return Err(failed());
    }
    let display_host = if host.contains(':') {
        format!("[{host}]")
    } else {
        host
    };
    Ok(format!("http://{display_host}:{port}{path}"))
}

fn oauth_object(cfg: &Value) -> Option<&serde_json::Map<String, Value>> {
    cfg.get("oauth")?.as_object()
}

fn value_is_truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_i64().is_some_and(|i| i != 0) || n.as_f64().is_some_and(|f| f != 0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

/// A pre-registered client owns its pinned loopback listener inside the SDK.
pub fn pinned_loopback(cfg: &Value) -> bool {
    let Some(oauth) = oauth_object(cfg) else {
        return false;
    };
    oauth
        .get("client_id")
        .is_some_and(value_is_truthy)
        && oauth.get("redirect_port").is_some_and(value_is_truthy)
}

/// `http://{host}:{port}/callback` for a pinned client.
pub fn pinned_redirect_uri(cfg: &Value) -> Option<String> {
    let oauth = oauth_object(cfg)?;
    let port = oauth.get("redirect_port")?.as_u64()?;
    if port == 0 || port > 65535 {
        return None;
    }
    let host = oauth
        .get("redirect_host")
        .and_then(|h| h.as_str())
        .filter(|h| !h.is_empty())
        .unwrap_or("127.0.0.1");
    Some(format!("http://{host}:{port}/callback"))
}

/// Allocated backend-hosted one-shot receiver (port + redirect URI).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoopbackReceiver {
    pub port: u16,
    pub redirect_uri: String,
}

/// Bind the single backend-hosted one-shot receiver (no serve: the session
/// bridge owns the accept loop; the port + URI contract is what the flow
/// pins).
pub fn start_loopback_receiver() -> std::io::Result<LoopbackReceiver> {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0))?;
    let port = listener.local_addr()?.port();
    drop(listener);
    Ok(LoopbackReceiver {
        port,
        redirect_uri: format!("http://127.0.0.1:{port}/callback"),
    })
}

/// Set the redirect consumed by the SDK and return the optional backend
/// receiver (None for pinned/client URIs, which bind nothing).
pub fn choose_callback_receiver(
    flow: &FlowHandle,
    cfg: &Value,
    client_redirect_uri: Option<&str>,
) -> Result<Option<LoopbackReceiver>, RedirectUriError> {
    choose_callback_receiver_with_port(flow, cfg, client_redirect_uri, start_loopback_receiver)
}

pub fn choose_callback_receiver_with_port(
    flow: &FlowHandle,
    cfg: &Value,
    client_redirect_uri: Option<&str>,
    allocate: impl FnOnce() -> std::io::Result<LoopbackReceiver>,
) -> Result<Option<LoopbackReceiver>, RedirectUriError> {
    if pinned_loopback(cfg) {
        let uri = pinned_redirect_uri(cfg).ok_or_else(|| RedirectUriError {
            uri: format!("{cfg}"),
        })?;
        flow.with_lock(|s| s.redirect_uri = uri);
        return Ok(None);
    }
    if let Some(uri) = client_redirect_uri {
        let validated = validate_client_redirect_uri(uri)?;
        flow.with_lock(|s| s.redirect_uri = validated);
        return Ok(None);
    }
    let receiver = allocate().map_err(|_| RedirectUriError {
        uri: "<loopback bind failed>".to_string(),
    })?;
    flow.with_lock(|s| s.redirect_uri = receiver.redirect_uri.clone());
    Ok(Some(receiver))
}

/// `code/state/error/iss` from a redirect query string (upstream
/// `_parse_redirect_query`: `parse_qs` drops blanks, `+` is space,
/// first value wins; `iss` rides through for RFC 9207).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RedirectQuery {
    pub code: Option<String>,
    pub state: Option<String>,
    pub error: Option<String>,
    pub iss: Option<String>,
}

pub fn parse_redirect_query(query: &str) -> RedirectQuery {
    let mut out = RedirectQuery::default();
    let mut seen = std::collections::HashSet::new();
    let q = query.strip_prefix('?').unwrap_or(query);
    for pair in q.split('&') {
        if pair.is_empty() || !pair.contains('=') {
            continue;
        }
        let (k, v) = pair.split_once('=').unwrap_or(("", ""));
        if v.is_empty() || seen.contains(k) {
            // `parse_qs` drops blank values; first wins.
            if v.is_empty() {
                continue;
            }
            if seen.contains(k) {
                continue;
            }
        }
        seen.insert(k.to_string());
        let decoded = percent_decode(v);
        match k {
            "code" => out.code = Some(decoded),
            "state" => out.state = Some(decoded),
            "error" => out.error = Some(decoded),
            "iss" => out.iss = Some(decoded),
            _ => {}
        }
    }
    out
}

fn percent_decode(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'+' {
            out.push(b' ');
            i += 1;
            continue;
        }
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let h = hex_val(bytes[i + 1]);
            let l = hex_val(bytes[i + 2]);
            if let (Some(h), Some(l)) = (h, l) {
                out.push(h * 16 + l);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn parse_query_param(url: &str, key: &str) -> Option<String> {
    let query = url.split_once('?')?.1.split('#').next()?;
    let mut values: std::collections::VecDeque<String> = std::collections::VecDeque::new();
    for pair in query.split('&') {
        let (k, v) = pair.split_once('=')?;
        if k == key && !v.is_empty() {
            values.push_back(percent_decode(v));
        }
    }
    values.pop_front()
}

fn constant_time_eq(a: &str, b: &str) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.bytes().zip(b.bytes()) {
        diff |= x ^ y;
    }
    diff == 0
}

/// Classify a loopback GET: 404 for a non-callback path, else the deliver
/// outcome (200 received / 400 rejected). Bodies match upstream exactly.
pub fn loopback_response_for(
    path: &str,
    deliver: Result<(), FlowError>,
) -> (u16, Option<&'static str>) {
    // Upstream: `parsed.path.rstrip("/") not in ("/callback", "")`.
    let stripped = path.trim_end_matches('/');
    if stripped != "/callback" && !stripped.is_empty() {
        return (404, None);
    }
    match deliver {
        Ok(()) => (
            200,
            Some("<h1>Authorization received</h1><p>You can close this tab and return to Hermes.</p>"),
        ),
        Err(_) => (
            400,
            Some("<h1>OAuth callback rejected</h1><p>The callback was invalid or already used.</p>"),
        ),
    }
}

/// Returns true for the serving paths ("" behaves like "/callback").
pub fn is_loopback_callback_path(path: &str) -> bool {
    let stripped = path.trim_end_matches('/');
    stripped.is_empty() || stripped == "/callback"
}

const SSH_HINT_LOOPBACK: &str = "Remote session detected. After you authorize, the provider redirects to\n    http://{host}:{port}/callback\n  which only the listener on THIS machine can receive. Two options:\n\n    1. Easiest — when your browser shows a connection error after\n       authorizing, copy the full URL from the address bar and paste\n       it at the prompt below. The pasted ``code=...&state=...`` is\n       enough to complete the flow.\n\n    2. Or forward the port first in a separate terminal:\n         ssh -N -L {port}:127.0.0.1:{port} <user>@<this-host>\n       then open the URL above and let it redirect normally.\n\n  See: https://hermes-agent.nousresearch.com/docs/guides/oauth-over-ssh";

/// Pure hint for explicit env values (upstream `_ssh_detail`).
pub fn ssh_detail_for_env(
    redirect_uri: &str,
    ssh_client: Option<&str>,
    ssh_tty: Option<&str>,
) -> String {
    let remote = ssh_client.is_some_and(|v| !v.is_empty())
        || ssh_tty.is_some_and(|v| !v.is_empty());
    if !remote || redirect_uri.is_empty() {
        return String::new();
    }
    let (host, port) = parse_host_port(redirect_uri).unwrap_or(("127.0.0.1".to_string(), 0));
    SSH_HINT_LOOPBACK
        .replace("{host}", &host)
        .replace("{port}", &port.to_string())
        .trim()
        .to_string()
}

/// Live `_ssh_detail`: reads `SSH_CLIENT`/`SSH_TTY` from the process.
pub fn ssh_detail(redirect_uri: &str) -> String {
    let client = std::env::var("SSH_CLIENT").ok();
    let tty = std::env::var("SSH_TTY").ok();
    ssh_detail_for_env(redirect_uri, client.as_deref(), tty.as_deref())
}

fn parse_host_port(uri: &str) -> Option<(String, u16)> {
    let rest = uri.split_once("://")?.1;
    let auth_end = rest
        .find(|c| c == '/' || c == '?' || c == '#')
        .unwrap_or(rest.len());
    let authority = &rest[..auth_end];
    let authority = authority.rsplit('@').next().unwrap_or(authority);
    if let Some(stripped) = authority.strip_prefix('[') {
        let close = stripped.find(']')?;
        let host = stripped[..close].to_string();
        let port: u16 = stripped[close + 1..].strip_prefix(':')?.parse().ok()?;
        Some((host, port))
    } else {
        let (host, port) = authority.rsplit_once(':')?;
        Some((host.to_string(), port.parse().ok()?))
    }
}

/// One flow in flight (upstream `OAuthAttempt` dataclass).
#[derive(Clone)]
pub struct OAuthAttempt {
    pub auth_url: String,
    pub flow: FlowHandle,
    pub detail: String,
}

impl OAuthAttempt {
    pub fn new(auth_url: impl Into<String>, flow: FlowHandle, detail: impl Into<String>) -> Self {
        Self {
            auth_url: auth_url.into(),
            flow,
            detail: detail.into(),
        }
    }

    /// PARITY: `poll()` — raw status maps to pending unless approved/error;
    /// tools and discovery_error only ride on approved.
    pub fn poll(&self) -> Value {
        let snap = self.flow.snapshot();
        let raw = snap.get("status").and_then(|v| v.as_str()).unwrap_or("");
        let status = if raw == "approved" || raw == "error" {
            raw
        } else {
            "pending"
        };
        let tools: Vec<Value> = self
            .flow
            .inner
            .lock()
            .unwrap()
            .tools
            .iter()
            .map(|t| Value::String(t.name.clone()))
            .filter(|v| v.as_str().is_some_and(|s| !s.is_empty()))
            .collect();
        let discovery = self.flow.inner.lock().unwrap().discovery_error.clone();
        let error_text = snap
            .get("error")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        json!({
            "status": status,
            "error": error_text,
            "tools": if status == "approved" { Value::Array(tools) } else { Value::Array(Vec::new()) },
            "discovery_error": if status == "approved" { discovery } else { String::new() },
        })
    }
}

/// Validate a `start` server config (upstream `start` head): unknown server
/// and stdio-without-URL rejects with the exact messages.
///
/// `cfg` is the already-resolved per-server dict.
pub fn validate_start_cfg(server_name: &str, cfg: &Value) -> Result<(), StartError> {
    let empty = cfg.as_object().is_none_or(|o| o.is_empty());
    if empty {
        return Err(StartError::UnknownServer(server_name.to_string()));
    }
    let has_url = cfg
        .get("url")
        .and_then(|v| v.as_str())
        .is_some_and(|s| !s.is_empty());
    if !has_url {
        return Err(StartError::StdioServer(server_name.to_string()));
    }
    Ok(())
}

/// Poll a starting flow until the SDK publishes its URL (upstream `start`
/// 50 ms loop): approved with no URL means the saved grant still works.
pub fn poll_for_authorization(
    flow: &FlowHandle,
    url_timeout: f64,
    ssh_paste_detail: bool,
) -> Result<OAuthAttempt, StartError> {
    let deadline = Instant::now() + Duration::from_secs_f64(url_timeout.max(0.0));
    loop {
        let snap = flow.snapshot();
        let status = snap.get("status").and_then(|v| v.as_str()).unwrap_or("");
        if status == "approved" {
            return Ok(OAuthAttempt::new("", flow.clone(), ""));
        }
        if let Some(url) = snap.get("authorization_url").and_then(|v| v.as_str()) {
            if !url.is_empty() {
                let detail = if ssh_paste_detail {
                    let redirect = flow.inner.lock().unwrap().redirect_uri.clone();
                    ssh_detail(&redirect)
                } else {
                    String::new()
                };
                return Ok(OAuthAttempt::new(url, flow.clone(), detail));
            }
        }
        if status == "error" {
            let msg = snap
                .get("error")
                .and_then(|v| v.as_str())
                .unwrap_or("the OAuth flow failed before authorization");
            let failure_class = flow.inner.lock().unwrap().failure_class.clone();
            let err = StartError::FlowFailed(if msg.is_empty() {
                "the OAuth flow failed before authorization".to_string()
            } else {
                msg.to_string()
            });
            // The class rides for `start` callers (upstream sets
            // `failed.failure_class`); keep it on the flow record.
            let _ = failure_class;
            return Err(err);
        }
        if Instant::now() >= deadline {
            let server = flow.inner.lock().unwrap().server_name.clone();
            flow.with_lock(|s| {
                s.mark_error("Timed out waiting for MCP authorization URL", false);
            });
            return Err(StartError::UrlTimeout(server));
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}
