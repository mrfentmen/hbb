//! WebSocket RelayTransport: gateway-to-connector newline-delimited JSON frames.
//!
//! PARITY: `gateway/relay/ws_transport.py` @ a6d60ed. Upstream behavior tests:
//! `tests/gateway/relay/test_ws_transport.py` and
//! `tests/gateway/relay/test_ws_transport_hardening.py`.
//!
//! This crate owns the wire contract: dial URL normalization, hello frames,
//! inbound frame decoding, request/response correlation, descriptor negotiation,
//! the 4401 expired-vs-revoked state machine, disconnect/reader-exit settlement,
//! and the redial-hold gates. The actual socket, upgrade-token minting, command
//! manifest, inbound handlers and connector provisioning status are supplied by
//! the gateway lane; no transport implementation or fixture is selected here.
//!
//! Divergences (RULES §2):
//! - The Python async socket loop is a synchronous state machine here. The
//!   caller drives dials, reads and timeouts and applies the returned actions;
//!   no async runtime is a dependency of this crate.
//! - `requestId` is supplied by the caller (real uuid in production) instead of
//!   minted inside the crate, so correlation is reproducible in tests.
//! - `MessageEvent`/`SessionSource`/`CapabilityDescriptor` carry the fields this
//!   contract reads; the gateway lane maps them onto its full runtime types.
//! - Slash-command mapping and upgrade-token creation are caller-supplied data.
//! - Attachment names filter ASCII controls plus common Unicode format marks;
//!   upstream uses the full Unicode `Cc`/`Cf` category table.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::env;
use std::sync::Mutex;

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use once_cell::sync::Lazy;
use serde_json::{json, Map, Value};

/// `websockets` ping interval: 30s/60s tolerates WAN latency that the library
/// default 20s pong deadline closed as `1011 keepalive ping timeout`.
pub const KEEPALIVE_PING_INTERVAL_S: u64 = 30;
pub const KEEPALIVE_PING_TIMEOUT_S: u64 = 60;
pub const HAPPY_EYEBALLS_DELAY_S: f64 = 0.25;

pub const HANDSHAKE_TIMEOUT_S: f64 = 30.0;
pub const OUTBOUND_TIMEOUT_S: f64 = 30.0;
pub const TEARDOWN_AWAIT_TIMEOUT_S: f64 = 1.0;
pub const DISCONNECT_DRAIN_GRACE_S: f64 = 5.0;
pub const REDIAL_HOLD_MAX_S: f64 = 60.0;
pub const RELAY_UNAUTHORIZED_CLOSE_CODE: i64 = 4401;
pub const RELAY_EXPIRED_CLOSE_REASON: &str = "expired";
pub const DEFAULT_MAX_MESSAGE_LENGTH: i64 = 4096;
pub const DISCONNECT_TIMEOUT_ENV: &str = "HERMES_GATEWAY_ADAPTER_DISCONNECT_TIMEOUT";

/// Ops whose reader-exit settlement is "possibly delivered" rather than failed.
pub const AMBIGUOUS_ON_READER_EXIT_OPS: [&str; 1] = ["send_media"];
/// Legacy capability set when a connector sends no `supported_ops`.
pub const LEGACY_OPS: [&str; 4] = ["send", "edit", "typing", "follow_up"];

static CREDENTIALS_REQUIRED_URLS: Lazy<Mutex<HashSet<String>>> =
    Lazy::new(|| Mutex::new(HashSet::new()));

/// `gateway.platforms.event.MessageType`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MessageType {
    Text,
    Location,
    Photo,
    Video,
    Audio,
    Voice,
    Document,
    Sticker,
    Command,
}

impl MessageType {
    pub fn from_wire(raw: &str) -> Self {
        match raw {
            "location" => Self::Location,
            "photo" => Self::Photo,
            "video" => Self::Video,
            "audio" => Self::Audio,
            "voice" => Self::Voice,
            "document" => Self::Document,
            "sticker" => Self::Sticker,
            "command" => Self::Command,
            _ => Self::Text,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Text => "text",
            Self::Location => "location",
            Self::Photo => "photo",
            Self::Video => "video",
            Self::Audio => "audio",
            Self::Voice => "voice",
            Self::Document => "document",
            Self::Sticker => "sticker",
            Self::Command => "command",
        }
    }
}

/// `gateway.session.SessionSource`, limited to fields the relay wire carries.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SessionSource {
    pub platform: String,
    pub chat_id: String,
    pub chat_type: String,
    pub chat_name: Option<String>,
    pub user_id: Option<String>,
    pub user_name: Option<String>,
    pub thread_id: Option<String>,
    pub chat_topic: Option<String>,
    pub user_id_alt: Option<String>,
    pub chat_id_alt: Option<String>,
    pub scope_id: Option<String>,
    pub parent_chat_id: Option<String>,
    pub message_id: Option<String>,
    pub profile: Option<String>,
    pub auto_thread_created: bool,
    pub auto_thread_initial_name: Option<String>,
    pub prospective_thread_id: Option<String>,
    pub delivered_via_upstream_relay: bool,
}

/// `gateway.platforms.event.MessageEvent`, limited to relay wire fields.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MessageEvent {
    pub text: String,
    pub message_type: MessageType,
    pub source: SessionSource,
    pub message_id: Option<String>,
    pub reply_to_message_id: Option<String>,
    pub reply_to_text: Option<String>,
    pub reply_to_author_name: Option<String>,
    pub reply_to_is_own_message: bool,
    pub media_urls: Vec<String>,
    pub media_types: Vec<String>,
    pub media_filenames: Vec<String>,
    pub channel_context: Option<String>,
    pub prompt_response: Option<Map<String, Value>>,
}

impl Default for MessageType {
    fn default() -> Self {
        Self::Text
    }
}

/// A connector-forwarded passthrough-plane request (§5.1 of the contract).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PassthroughForward {
    pub platform: String,
    pub bot_id: String,
    pub method: String,
    pub path: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    pub profile: Option<String>,
}

/// The negotiated handshake descriptor, normalized at the trust boundary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CapabilityDescriptor {
    pub contract_version: i64,
    pub platform: String,
    pub label: String,
    pub max_message_length: i64,
    pub supports_draft_streaming: bool,
    pub supports_edit: bool,
    pub supports_threads: bool,
    pub markdown_dialect: String,
    pub len_unit: String,
    pub supported_ops: Vec<String>,
}

impl CapabilityDescriptor {
    /// `CapabilityDescriptor.from_json`: unknown keys ignored, non-positive
    /// `max_message_length` normalized to 4096, malformed ops become legacy.
    pub fn from_wire(raw: &Value) -> Self {
        let number = |key: &str| -> i64 {
            raw.get(key)
                .and_then(Value::as_i64)
                .or_else(|| {
                    raw.get(key)
                        .and_then(Value::as_str)
                        .and_then(|s| s.parse().ok())
                })
                .unwrap_or_default()
        };
        let boolean =
            |key: &str| -> bool { raw.get(key).and_then(Value::as_bool).unwrap_or(false) };
        let text = |key: &str| -> String {
            raw.get(key)
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned()
        };
        let mut max_message_length = number("max_message_length");
        if max_message_length <= 0 {
            max_message_length = DEFAULT_MAX_MESSAGE_LENGTH;
        }
        let supported_ops = match raw.get("supported_ops") {
            Some(Value::Array(ops)) => ops
                .iter()
                .filter_map(Value::as_str)
                .filter(|op| !op.is_empty())
                .map(str::to_owned)
                .collect(),
            _ => LEGACY_OPS.iter().map(|op| (*op).to_owned()).collect(),
        };
        Self {
            contract_version: number("contract_version"),
            platform: text("platform"),
            label: text("label"),
            max_message_length,
            supports_draft_streaming: boolean("supports_draft_streaming"),
            supports_edit: boolean("supports_edit"),
            supports_threads: boolean("supports_threads"),
            markdown_dialect: text("markdown_dialect"),
            len_unit: text("len_unit"),
            supported_ops,
        }
    }

    pub fn supports_op(&self, op: &str) -> bool {
        self.supported_ops.iter().any(|known| known == op)
    }
}

/// A socket close shape normalized from websockets' `ConnectionClosed`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CloseFrame {
    pub code: Option<i64>,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CloseError {
    pub rcvd: Option<CloseFrame>,
    pub sent: Option<CloseFrame>,
    pub code: Option<i64>,
    pub reason: Option<String>,
}

/// Prefer the received close frame, then the sent one, then deprecated fields.
pub fn close_code_of(error: &CloseError) -> Option<i64> {
    error
        .rcvd
        .as_ref()
        .and_then(|frame| frame.code)
        .or_else(|| error.sent.as_ref().and_then(|frame| frame.code))
        .or(error.code)
}

pub fn close_reason_of(error: &CloseError) -> Option<&str> {
    error
        .rcvd
        .as_ref()
        .and_then(|frame| frame.reason.as_deref())
        .or_else(|| {
            error
                .sent
                .as_ref()
                .and_then(|frame| frame.reason.as_deref())
        })
        .or(error.reason.as_deref())
}

/// Normalize a configured connector base URL to its `/relay` dial target.
pub fn ws_dial_url(url: &str) -> String {
    let mut raw = url.trim().to_owned();
    if let Some(rest) = raw.strip_prefix("https://") {
        raw = format!("wss://{rest}");
    } else if let Some(rest) = raw.strip_prefix("http://") {
        raw = format!("ws://{rest}");
    }
    let raw = raw.trim_end_matches('/');
    if raw.ends_with("/relay") {
        raw.to_owned()
    } else {
        format!("{raw}/relay")
    }
}

/// The runner's adapter-disconnect budget, mirrored without importing the runner.
pub fn env_disconnect_budget_s() -> f64 {
    let raw = env::var(DISCONNECT_TIMEOUT_ENV).unwrap_or_default();
    let raw = raw.trim();
    if raw.is_empty() {
        return 5.0;
    }
    raw.parse::<f64>().map(|v| v.max(0.0)).unwrap_or(5.0)
}

/// Effective drain grace: clamped to the remaining budget minus three
/// sequential teardown awaits and a 0.5s margin.
pub fn disconnect_drain_grace_s(budget_s: Option<f64>) -> f64 {
    let budget = budget_s
        .map(|v| v.max(0.0))
        .unwrap_or_else(env_disconnect_budget_s);
    let reserved = 3.0 * TEARDOWN_AWAIT_TIMEOUT_S + 0.5;
    DISCONNECT_DRAIN_GRACE_S.min(budget - reserved).max(0.0)
}

pub fn forget_credentials_refusal(url: &str) {
    if let Ok(mut urls) = CREDENTIALS_REQUIRED_URLS.lock() {
        urls.remove(&ws_dial_url(url));
    }
}

pub fn mark_credentials_required(url: &str) {
    if let Ok(mut urls) = CREDENTIALS_REQUIRED_URLS.lock() {
        urls.insert(ws_dial_url(url));
    }
}

pub fn credentials_required(url: &str) -> bool {
    CREDENTIALS_REQUIRED_URLS
        .lock()
        .is_ok_and(|urls| urls.contains(&ws_dial_url(url)))
}

pub fn credentials_missing_message(problem: Option<&str>) -> String {
    let base = "relay not connected: the connector requires per-gateway credentials and none were issued; self-provision keeps retrying";
    match problem.filter(|p| !p.is_empty()) {
        Some(problem) => format!("{base} (last provision error: {problem})"),
        None => base.to_owned(),
    }
}

/// `agent.redact`-independent filename cleanup at the wire boundary.
pub fn clean_attachment_filename(name: &str) -> String {
    let normalized = name.replace('\\', "/");
    let base = normalized.rsplit('/').next().unwrap_or("");
    let filtered: String = base
        .chars()
        .filter(|ch| {
            !ch.is_control()
                && !matches!(
                    *ch,
                    '\u{200b}'..='\u{200f}'
                        | '\u{202a}'..='\u{202e}'
                        | '\u{2066}'..='\u{2069}'
                        | '\u{feff}'
                )
        })
        .collect();
    let base = filtered.trim();
    if base.is_empty() || base == "." || base == ".." {
        return String::new();
    }
    if base.chars().count() <= 255 {
        return base.to_owned();
    }
    let (stem, extension) = match base.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() && ext.chars().count() <= 16 => {
            (stem, format!(".{ext}"))
        }
        _ => (base, String::new()),
    };
    let stem: String = stem.chars().take(255 - extension.chars().count()).collect();
    format!("{stem}{extension}")
}

fn json_string(value: Option<&Value>) -> Option<String> {
    value
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

/// Flatten the connector's `context` list into the channel-history string.
pub fn render_relay_context(context: Option<&Value>) -> Option<String> {
    let items = context?.as_array()?;
    let mut lines = Vec::new();
    for item in items {
        let Some(object) = item.as_object() else {
            continue;
        };
        let Some(text) = json_string(object.get("text")) else {
            continue;
        };
        let source = object.get("source").and_then(Value::as_object);
        let author = source
            .and_then(|src| {
                json_string(src.get("user_name")).or_else(|| json_string(src.get("user_id")))
            })
            .unwrap_or_default();
        lines.push(if author.is_empty() {
            text
        } else {
            format!("{author}: {text}")
        });
    }
    if lines.is_empty() {
        None
    } else {
        Some(format!("[Recent channel messages]\n{}", lines.join("\n")))
    }
}

/// `media[].<key>` aligned to `media_urls` by URL lookup, never by position.
pub fn per_url_from_wire(raw: &Map<String, Value>, key: &str) -> Vec<String> {
    let Some(urls) = raw.get("media_urls").and_then(Value::as_array) else {
        return Vec::new();
    };
    if urls.is_empty() {
        return Vec::new();
    }
    let mut by_url: HashMap<String, String> = HashMap::new();
    if let Some(media) = raw.get("media").and_then(Value::as_array) {
        for entry in media.iter().filter_map(Value::as_object) {
            let Some(url) = json_string(entry.get("url")) else {
                continue;
            };
            let value = entry
                .get(key)
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned();
            by_url.insert(url, value);
        }
    }
    urls.iter()
        .map(|url| {
            url.as_str()
                .and_then(|u| by_url.get(u))
                .cloned()
                .unwrap_or_default()
        })
        .collect()
}

pub fn media_types_from_wire(raw: &Map<String, Value>) -> Vec<String> {
    per_url_from_wire(raw, "mime")
}

pub fn media_filenames_from_wire(raw: &Map<String, Value>) -> Vec<String> {
    per_url_from_wire(raw, "filename")
        .iter()
        .map(|name| clean_attachment_filename(name))
        .collect()
}

/// Mirror native Slack `/hermes` routing using the caller's command map.
pub fn normalize_slack_parent_command(
    text: &str,
    message_type: MessageType,
    command_map: &BTreeMap<String, String>,
) -> (String, MessageType) {
    let mut parts = text.trim().splitn(2, char::is_whitespace);
    let Some(parent) = parts.next() else {
        return (text.to_owned(), message_type);
    };
    if parent != "/hermes" {
        return (text.to_owned(), message_type);
    }
    let payload = parts.next().unwrap_or("").trim();
    let first_word = payload.split_whitespace().next().unwrap_or("");
    let normalized = if let Some(target) = command_map.get(first_word) {
        let rest = payload.strip_prefix(first_word).unwrap_or("").trim();
        format!("{target} {rest}").trim().to_owned()
    } else if payload.is_empty() {
        "/help".to_owned()
    } else {
        payload.to_owned()
    };
    let kind = if normalized.starts_with('/') {
        MessageType::Command
    } else {
        MessageType::Text
    };
    (normalized, kind)
}

/// `_event_from_wire`: rebuild a MessageEvent from a normalized inbound payload.
pub fn event_from_wire(
    raw: &Map<String, Value>,
    slack_commands: &BTreeMap<String, String>,
) -> MessageEvent {
    let source_raw = raw.get("source").and_then(Value::as_object);
    let get =
        |key: &str| -> Option<String> { source_raw.and_then(|src| json_string(src.get(key))) };
    let platform = get("platform").unwrap_or_else(|| "relay".to_owned());
    let known_platforms = [
        "relay",
        "telegram",
        "discord",
        "slack",
        "whatsapp",
        "signal",
        "matrix",
        "irc",
        "qqbot",
        "feishu",
        "dingtalk",
        "wecom",
        "api_server",
        "web",
        "inbox",
        "ntfy",
        "raft",
        "a2a",
    ];
    let platform = if known_platforms.contains(&platform.as_str()) {
        platform
    } else {
        "relay".to_owned()
    };
    let source = SessionSource {
        platform: platform.clone(),
        chat_id: get("chat_id").unwrap_or_default(),
        chat_type: get("chat_type").unwrap_or_else(|| "dm".to_owned()),
        chat_name: get("chat_name"),
        user_id: get("user_id"),
        user_name: get("user_display_name")
            .or_else(|| get("user_name"))
            .or_else(|| get("user_handle")),
        thread_id: get("thread_id"),
        chat_topic: get("chat_topic"),
        user_id_alt: get("user_id_alt"),
        chat_id_alt: get("chat_id_alt"),
        scope_id: get("scope_id"),
        parent_chat_id: get("parent_chat_id"),
        message_id: get("message_id"),
        profile: get("profile"),
        auto_thread_created: source_raw
            .and_then(|src| src.get("auto_thread_created"))
            .and_then(Value::as_bool)
            .unwrap_or(false),
        auto_thread_initial_name: get("auto_thread_initial_name"),
        prospective_thread_id: get("prospective_thread_id"),
        delivered_via_upstream_relay: true,
    };
    let raw_type = raw
        .get("message_type")
        .and_then(Value::as_str)
        .unwrap_or("text");
    let mut message_type = MessageType::from_wire(raw_type);
    let mut text = raw
        .get("text")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    if platform == "slack" {
        (text, message_type) = normalize_slack_parent_command(&text, message_type, slack_commands);
    }
    let reply_to = raw.get("reply_to").and_then(Value::as_object);
    let media_urls = raw
        .get("media_urls")
        .and_then(Value::as_array)
        .map(|urls| {
            urls.iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    MessageEvent {
        text,
        message_type,
        source,
        message_id: json_string(raw.get("message_id")),
        reply_to_message_id: json_string(raw.get("reply_to_message_id")),
        reply_to_text: reply_to.and_then(|r| json_string(r.get("text"))),
        reply_to_author_name: reply_to.and_then(|r| json_string(r.get("author"))),
        reply_to_is_own_message: reply_to
            .and_then(|r| r.get("is_own"))
            .and_then(Value::as_bool)
            .unwrap_or(false),
        media_types: media_types_from_wire(raw),
        media_filenames: media_filenames_from_wire(raw),
        media_urls,
        channel_context: render_relay_context(raw.get("context")),
        prompt_response: raw
            .get("prompt_response")
            .and_then(Value::as_object)
            .cloned(),
    }
}

/// `_passthrough_from_wire`: the connector is the trust boundary, no verification here.
pub fn passthrough_from_wire(raw: &Map<String, Value>) -> PassthroughForward {
    let body = raw
        .get("bodyB64")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    let body = STANDARD.decode(body).unwrap_or_default();
    let headers = raw
        .get("headers")
        .and_then(Value::as_array)
        .map(|pairs| {
            pairs
                .iter()
                .filter_map(Value::as_array)
                .filter(|pair| pair.len() == 2)
                .map(|pair| (pair[0].to_string(), pair[1].to_string()))
                .collect()
        })
        .unwrap_or_default();
    let text = |key: &str| -> String { json_string(raw.get(key)).unwrap_or_default() };
    PassthroughForward {
        platform: text("platform"),
        bot_id: text("botId"),
        method: text("method"),
        path: text("path"),
        headers,
        body,
        profile: json_string(raw.get("profile")),
    }
}

/// Why a dial or request must not proceed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransportError {
    CredentialsMissing,
    HandshakeBeforeConnect,
    HandshakeTimeout,
    ReaderGoneDuringHello,
    NotConnected,
}

/// The result dict every outbound call returns, even on failure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutboundResult {
    pub success: bool,
    pub error: String,
    pub ambiguous: bool,
}

impl OutboundResult {
    fn failure(error: &str) -> Self {
        Self {
            success: false,
            error: error.to_owned(),
            ambiguous: false,
        }
    }

    pub fn to_value(&self) -> Value {
        let mut result = json!({"success": self.success, "error": self.error});
        if self.ambiguous {
            result["ambiguous"] = json!(true);
        }
        result
    }
}

/// What the caller must do after a frame or lifecycle transition.
#[derive(Debug, Clone, PartialEq)]
pub enum FrameAction {
    Ignored,
    Malformed,
    Descriptor(CapabilityDescriptor),
    Inbound(MessageEvent, Option<String>),
    OutboundResult(String, Value),
    GoingIdleAck,
    InterruptInbound(String, String),
    PassthroughForward(PassthroughForward, Option<String>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CloseDisposition {
    Ignore,
    CredentialsRequired,
    ExpiredToken,
    FreshTokenRetry,
    AuthRevoked,
    Reconnect,
    Terminal,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DormantDecision {
    NotConnected,
    StayConnected,
    Close,
}

/// Caller-supplied configuration. No runtime object is constructed here.
#[derive(Debug, Clone)]
pub struct TransportOptions {
    pub platform: String,
    pub bot_id: String,
    pub identities: Vec<(String, String)>,
    pub connect_timeout_s: f64,
    pub outbound_timeout_s: f64,
    pub reconnect: bool,
    pub reconnect_backoff_s: f64,
    pub reconnect_max_backoff_s: f64,
    pub dormant_redial_s: f64,
    pub redial_hold_max_s: f64,
    pub command_manifest: Option<Value>,
}

impl TransportOptions {
    pub fn new(platform: &str, bot_id: &str) -> Self {
        Self {
            platform: platform.to_owned(),
            bot_id: bot_id.to_owned(),
            identities: Vec::new(),
            connect_timeout_s: HANDSHAKE_TIMEOUT_S,
            outbound_timeout_s: OUTBOUND_TIMEOUT_S,
            reconnect: false,
            reconnect_backoff_s: 1.0,
            reconnect_max_backoff_s: 30.0,
            dormant_redial_s: 1.0,
            redial_hold_max_s: REDIAL_HOLD_MAX_S,
            command_manifest: None,
        }
    }
}

/// The transport's observable state. The caller owns sockets, tasks and timers.
#[derive(Debug)]
pub struct RelayTransportState {
    pub url: String,
    pub options: TransportOptions,
    pub connected: bool,
    pub closing: bool,
    pub dormant: bool,
    pub dial_generation: u64,
    pub handshake_succeeded: bool,
    pub auth_revoked: bool,
    pub auth_retry_pending: bool,
    pub auth_retry_generation: Option<u64>,
    pub dialed_without_credentials: bool,
    pub descriptor: Option<CapabilityDescriptor>,
    pub descriptors_by_platform: BTreeMap<String, CapabilityDescriptor>,
    pub handshake_ready: bool,
    pub pending: BTreeMap<String, String>,
    pub going_idle_ack_pending: bool,
    pub dialer_running: bool,
    pub redial_held: bool,
    pub slack_commands: BTreeMap<String, String>,
}

impl RelayTransportState {
    pub fn new(url: &str, options: TransportOptions) -> Self {
        Self {
            url: ws_dial_url(url),
            options,
            connected: false,
            closing: false,
            dormant: false,
            dial_generation: 0,
            handshake_succeeded: false,
            auth_revoked: false,
            auth_retry_pending: false,
            auth_retry_generation: None,
            dialed_without_credentials: false,
            descriptor: None,
            descriptors_by_platform: BTreeMap::new(),
            handshake_ready: false,
            pending: BTreeMap::new(),
            going_idle_ack_pending: false,
            dialer_running: false,
            redial_held: false,
            slack_commands: BTreeMap::new(),
        }
    }

    fn identities(&self) -> Vec<(String, String)> {
        if self.options.identities.is_empty() {
            vec![(self.options.platform.clone(), self.options.bot_id.clone())]
        } else {
            self.options.identities.clone()
        }
    }

    /// One hello per fronted identity; Discord may carry the caller's manifest.
    pub fn hello_frames(&self) -> Vec<Value> {
        self.identities()
            .into_iter()
            .map(|(platform, bot_id)| {
                let mut hello = json!({"type": "hello", "platform": platform, "botId": bot_id});
                if platform == "discord" {
                    if let Some(manifest) = &self.options.command_manifest {
                        hello["command_manifest"] = manifest.clone();
                    }
                }
                hello
            })
            .collect()
    }

    /// `_dial_and_start` state transition. `headers_present` covers upgrade auth.
    pub fn begin_dial(
        &mut self,
        headers_present: bool,
        credentials_already_required: bool,
    ) -> Result<Vec<Value>, TransportError> {
        if !headers_present && !self.handshake_succeeded && credentials_already_required {
            return Err(TransportError::CredentialsMissing);
        }
        self.dialed_without_credentials = !headers_present;
        self.dial_generation += 1;
        self.handshake_ready = true;
        self.descriptor = None;
        self.descriptors_by_platform.clear();
        self.dormant = false;
        if self.auth_retry_pending {
            self.auth_retry_generation = Some(self.dial_generation);
            self.auth_retry_pending = false;
        }
        Ok(self.hello_frames())
    }

    pub fn dial_finished_with_dead_reader(&mut self) -> Result<(), TransportError> {
        if !self.connected {
            Err(TransportError::ReaderGoneDuringHello)
        } else {
            Ok(())
        }
    }

    pub fn upgrade_headers(&self, token: Option<&str>) -> Vec<(String, String)> {
        match token.filter(|token| !token.is_empty()) {
            Some(token) => vec![("Authorization".to_owned(), format!("Bearer {token}"))],
            None => Vec::new(),
        }
    }

    pub fn handshake(&self) -> Result<&CapabilityDescriptor, TransportError> {
        if let Some(descriptor) = &self.descriptor {
            return Ok(descriptor);
        }
        if !self.handshake_ready {
            return Err(TransportError::HandshakeBeforeConnect);
        }
        if self.handshake_succeeded {
            Ok(self
                .descriptor
                .as_ref()
                .expect("handshake succeeded with a descriptor"))
        } else {
            Err(TransportError::HandshakeTimeout)
        }
    }

    pub fn descriptor_for_platform(&self, platform: &str) -> Option<&CapabilityDescriptor> {
        self.descriptors_by_platform.get(platform)
    }

    pub fn bot_id_for(&self, platform: Option<&str>) -> Option<String> {
        let platform = platform?;
        self.identities()
            .into_iter()
            .find(|(candidate, _)| candidate == platform)
            .map(|(_, bot_id)| bot_id)
    }

    /// `_request_response` registration. Caller supplies the request id and
    /// decides when the frame write and ack actually happen.
    pub fn begin_outbound(
        &mut self,
        action: &Value,
        platform: Option<&str>,
        request_id: &str,
    ) -> Result<Value, OutboundResult> {
        if self.closing {
            return Err(OutboundResult::failure("relay transport closed"));
        }
        if !self.connected {
            return Err(OutboundResult::failure("relay transport not connected"));
        }
        let op = action
            .get("op")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned();
        self.pending.insert(request_id.to_owned(), op);
        let mut frame = json!({"type": "outbound", "requestId": request_id, "action": action});
        if let Some(platform) = platform {
            frame["platform"] = json!(platform);
            if let Some(bot_id) = self.bot_id_for(Some(platform)) {
                frame["botId"] = json!(bot_id);
            }
        }
        Ok(frame)
    }

    pub fn outbound_send_failed(
        &mut self,
        request_id: &str,
        frame_sent: bool,
        error: &str,
    ) -> OutboundResult {
        self.pending.remove(request_id);
        let mut result = OutboundResult::failure(&format!("relay send failed: {error}"));
        result.ambiguous = frame_sent;
        result
    }

    pub fn outbound_timed_out(&mut self, request_id: &str) -> OutboundResult {
        self.pending.remove(request_id);
        let mut result = OutboundResult::failure("relay outbound timed out");
        result.ambiguous = true;
        result
    }

    pub fn on_outbound_result(&mut self, frame: &Map<String, Value>) -> Option<(String, Value)> {
        let request_id = frame.get("requestId")?.as_str()?.to_owned();
        if self.pending.remove(&request_id).is_none() {
            return None;
        }
        Some((
            request_id,
            frame.get("result").cloned().unwrap_or_else(|| json!({})),
        ))
    }

    fn settle_pending(&mut self, error: &str, ambiguous_ops: bool) -> Vec<OutboundResult> {
        let mut results = Vec::new();
        for (_, op) in std::mem::take(&mut self.pending) {
            let mut result = OutboundResult::failure(error);
            if ambiguous_ops && AMBIGUOUS_ON_READER_EXIT_OPS.contains(&op.as_str()) {
                result.ambiguous = true;
            }
            results.push(result);
        }
        results
    }

    /// Reader-exit settlement: dict results, never exceptions, so callers never
    /// wait the full outbound timeout for a dead reader.
    pub fn fail_pending_on_reader_exit(&mut self) -> Vec<OutboundResult> {
        self.settle_pending("relay transport connection lost", true)
    }

    pub fn fail_pending_on_disconnect(&mut self) -> Vec<OutboundResult> {
        self.settle_pending("relay transport closed", false)
    }

    /// `disconnect()` sets the closing flag and fails all in-flight waiters.
    pub fn disconnect(&mut self, _budget_s: Option<f64>) -> Vec<OutboundResult> {
        self.closing = true;
        self.connected = false;
        self.going_idle_ack_pending = false;
        self.fail_pending_on_disconnect()
    }

    pub fn begin_go_idle(&mut self) -> Option<Value> {
        if !self.connected {
            return None;
        }
        self.going_idle_ack_pending = true;
        Some(json!({"type": "going_idle"}))
    }

    pub fn on_going_idle_ack(&mut self) -> bool {
        if self.going_idle_ack_pending {
            self.going_idle_ack_pending = false;
            true
        } else {
            false
        }
    }

    /// A missed ack must NOT close: nothing will suspend, so keep serving.
    pub fn go_dormant(&mut self, acked: bool) -> DormantDecision {
        if !self.connected {
            return DormantDecision::NotConnected;
        }
        if !acked {
            return DormantDecision::StayConnected;
        }
        self.dormant = true;
        DormantDecision::Close
    }

    /// `_handle_frame`: malformed and gateway-to-connector frame types are ignored.
    pub fn handle_frame(&mut self, line: &str) -> FrameAction {
        let Ok(Value::Object(frame)) = serde_json::from_str::<Value>(line) else {
            return FrameAction::Malformed;
        };
        match frame.get("type").and_then(Value::as_str) {
            Some("descriptor") => {
                let descriptor = CapabilityDescriptor::from_wire(
                    frame.get("descriptor").unwrap_or(&Value::Null),
                );
                if !descriptor.platform.is_empty() {
                    self.descriptors_by_platform
                        .insert(descriptor.platform.clone(), descriptor.clone());
                }
                if self.descriptor.is_none() {
                    // First descriptor of this generation is the session default.
                    self.descriptor = Some(descriptor.clone());
                }
                self.handshake_succeeded = true;
                FrameAction::Descriptor(descriptor)
            }
            Some("inbound") => {
                let event = event_from_wire(
                    frame
                        .get("event")
                        .and_then(Value::as_object)
                        .unwrap_or(&Map::new()),
                    &self.slack_commands,
                );
                let buffer_id = json_string(frame.get("bufferId"));
                FrameAction::Inbound(event, buffer_id)
            }
            Some("outbound_result") => self
                .on_outbound_result(&frame)
                .map(|(id, result)| FrameAction::OutboundResult(id, result))
                .unwrap_or(FrameAction::Ignored),
            Some("going_idle_ack") => {
                if self.on_going_idle_ack() {
                    FrameAction::GoingIdleAck
                } else {
                    FrameAction::Ignored
                }
            }
            Some("interrupt_inbound") => FrameAction::InterruptInbound(
                json_string(frame.get("session_key")).unwrap_or_default(),
                json_string(frame.get("chat_id")).unwrap_or_default(),
            ),
            Some("passthrough_forward") => FrameAction::PassthroughForward(
                passthrough_from_wire(
                    frame
                        .get("forward")
                        .and_then(Value::as_object)
                        .unwrap_or(&Map::new()),
                ),
                json_string(frame.get("bufferId")),
            ),
            _ => FrameAction::Ignored,
        }
    }

    pub fn inbound_ack_frame(buffer_id: &str) -> Value {
        json!({"type": "inbound_ack", "bufferId": buffer_id})
    }

    /// Classify a post-handshake close, updating the one-shot auth retry state.
    pub fn classify_close(&mut self, error: &CloseError) -> CloseDisposition {
        if close_code_of(error) != Some(RELAY_UNAUTHORIZED_CLOSE_CODE) {
            return if self.options.reconnect && !self.auth_revoked {
                CloseDisposition::Reconnect
            } else {
                CloseDisposition::Terminal
            };
        }
        if !self.handshake_succeeded && self.dialed_without_credentials {
            mark_credentials_required(&self.url);
            return CloseDisposition::CredentialsRequired;
        }
        if !self.handshake_succeeded {
            return CloseDisposition::Terminal;
        }
        if close_reason_of(error) == Some(RELAY_EXPIRED_CLOSE_REASON) {
            return CloseDisposition::ExpiredToken;
        }
        if self.auth_retry_generation == Some(self.dial_generation) {
            self.auth_revoked = true;
            return CloseDisposition::AuthRevoked;
        }
        self.auth_retry_pending = true;
        CloseDisposition::FreshTokenRetry
    }

    /// A 4401 on the fresh-token retry is the second strike; `expired` never is.
    pub fn latch_if_fresh_token_refused(&mut self, error: &CloseError) -> bool {
        if !self.auth_retry_pending || close_code_of(error) != Some(RELAY_UNAUTHORIZED_CLOSE_CODE) {
            return false;
        }
        self.auth_retry_pending = false;
        if close_reason_of(error) == Some(RELAY_EXPIRED_CLOSE_REASON) {
            return false;
        }
        self.auth_revoked = true;
        true
    }

    pub fn hold_redial(&mut self) {
        self.redial_held = true;
    }

    pub fn release_redial(&mut self) {
        self.redial_held = false;
    }

    /// Bounded hold: a suspend that never lands must not strand the reconnect.
    pub fn redial_hold_elapsed(&mut self, elapsed_s: f64) -> bool {
        if !self.redial_held {
            return false;
        }
        if elapsed_s >= self.options.redial_hold_max_s {
            self.redial_held = false;
        }
        self.redial_held
    }

    pub fn reconnect_backoff(current_s: f64, max_s: f64, dormant: bool) -> f64 {
        let start = if dormant { 1.0 } else { current_s.max(0.0) };
        (start * 2.0).min(max_s).max(0.0)
    }

    pub fn initial_backoff(&self) -> f64 {
        if self.dormant {
            self.options.dormant_redial_s
        } else {
            self.options.reconnect_backoff_s
        }
    }
}
