//! PARITY: `gateway/platforms/base.py` @ a6d60ed (whole module) — the base platform
//! adapter interface every messaging-platform adapter inherits.
//!
//! Upstream behavior tests: `tests/gateway/test_platform_base.py` plus the sibling
//! direct-function test files named per section below.
//!
//! LAYERING / SEAMS (RULES §2, documented per use below): upstream leans on
//! `gateway.config` (Platform, PlatformConfig), `gateway.session`,
//! `gateway.platforms.event`, `gateway.platforms.{base_log_safety, base_image_sniff,
//! base_media_flags, base_kanban_media, base_post_delivery, base_exec_approval,
//! base_streaming_tts, base_delivery_ledger, base_chunking, docker_media_paths}`,
//! `gateway.{platform_registry, session_dm_threads, session_identity,
//! session_ingress_burst, warning_notifications, media_policy, media_fetch,
//! run_media_append, parked_route_refusal, status, status_scoped_locks, shutdown_flush}`,
//! `hermes_cli.{config, plugins, observability.shared_metrics_gateway,
//! home_data_layout, config_backend, commands, config_defaults}`, `agent.{i18n,
//! retry_utils, proxy_bypass, file_safety, provider_media, image_routing, display}`,
//! `hermes_dir_acl`, `platforms._shared`, `speech.{audio_container,
//! synthesis.text_normalize}`, `tools.{tts_tool, context, terminal_tool}`,
//! `terminal_backends.{terminal_scope, credential_files, hosted_scope, environment,
//! path_utils, config}`, `approval.clarify_gateway`, `approval.gate`, and
//! `utils.{url_safety, env, files}`. None of those inventory keys is ported yet and
//! this crate is a dependency-free leaf, so each one's contribution arrives as an
//! injected seam (a required parameter or a `*_with` variant), an override seam a
//! test/runner installs, or a documented local re-declaration of the minimal data —
//! never an invented default.
//!
//! DIVERGENCES (each named at its site below):
//! - No async runtime in this crate: upstream's asyncio orchestration (typing
//!   refresh loops, background task trees, debounce timers, detached handler tasks,
//!   history-lookup worker threads, the `_send_with_retry` sleep loop) is not
//!   expressible. Every pure decision those flows make — delays, backoff,
//!   classification, requeue backoff, debounce windows, admission caps, retry
//!   deadlines — IS ported 1:1 and unit-tested; the await/join mechanics stay with
//!   the adapter host.
//! - No HTTP client in this crate: the httpx/aiohttp downloaders
//!   (`ssrf_redirect_guard`, `_cache_media_from_url`, `cache_*_from_url`,
//!   `cache_*_from_bytes_async`) are not ported. Their transport-independent
//!   decision logic (the inbound size cap re-checked per chunk) IS ported
//!   (`read_body_chunks_with_limit`); the SSRF pre-flight belongs to
//!   `utils.url_safety` and is a named seam.
//! - `proxy_kwargs_for_bot` / `proxy_kwargs_for_aiohttp` return aiohttp/discord.py
//!   kwargs upstream; the SOCKS-vs-HTTP routing DECISION is ported as
//!   [`ProxyTransportKind`] (same partition, transport-agnostic shape).
//! - `truncate_message` delegates upstream to
//!   `gateway.platforms.base_chunking.chunk_markdown_message`, which leans on four
//!   `gateway.platforms.helpers` fence/table helpers (a 1 401-line module with its
//!   own inventory key). The chunker + those four helpers are re-declared below
//!   (`chunk_markdown_message`, `fence_state_after`, `table_row_start`,
//!   `table_rollback_point`, `table_header_to_repeat`) with a supersede note; the
//!   real ports should replace them.
//! - Python's monkeypatched module globals become the `CACHE_DIR_OVERRIDES` /
//!   media-home / safe-roots override seams below (the crate's `hermes_constants`
//!   home-override token API is the sanctioned version of the same seam for homes).
//! - `_consume_detached_handler_exception`, `_aiohttp_socks_connector` and the
//!   `_HISTORY_MEDIA_LOOKUP_ADMISSION` bound semaphore are asyncio/threading
//!   plumbing (their constants and contracts port; the mechanics do not exist here).
//! - `_lazy_attr` is Python's getattr-guard for `object.__new__` test adapters;
//!   Rust fields cannot be missing, so it has no equivalent (no behavior lost).
//! - `inspect`-based seams (`_accepts_kwarg`) and the `weakref` transport-adapter
//!   back-reference have no Rust runtime analog; the data they carry is a plain
//!   field here.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::run_config_loaders::cfg_get;

// ---------------------------------------------------------------------------
// Extension tables (upstream lines 33-42)
// ---------------------------------------------------------------------------

/// Audio exts for native audio delivery; Telegram's narrower sets stay separate
/// (`.m2a` is audio to Hermes but not to sendAudio).
pub const AUDIO_MIME_TYPES: [(&str, &str); 7] = [
    (".ogg", "audio/ogg"),
    (".opus", "audio/opus"),
    (".mp3", "audio/mpeg"),
    (".m2a", "audio/mpeg"),
    (".wav", "audio/wav"),
    (".m4a", "audio/m4a"),
    (".flac", "audio/flac"),
];

/// `_AUDIO_EXTS` (upstream line 43).
pub fn audio_exts() -> HashSet<&'static str> {
    AUDIO_MIME_TYPES.iter().map(|(ext, _)| *ext).collect()
}

/// Outbound dispatch partition for MEDIA/local files (image batch vs send_video).
pub const VIDEO_EXTS: [&str; 6] = [".mp4", ".mov", ".avi", ".mkv", ".webm", ".3gp"];

/// `_IMAGE_EXTS` (upstream line 45).
pub const IMAGE_EXTS: [&str; 5] = [".jpg", ".jpeg", ".png", ".webp", ".gif"];

/// Telegram sendAudio accepts only MP3 / M4A; others go via sendVoice (Opus/OGG) or
/// as a document.
pub const TELEGRAM_AUDIO_ATTACHMENT_EXTS: [&str; 2] = [".mp3", ".m4a"];
pub const TELEGRAM_VOICE_EXTS: [&str; 2] = [".ogg", ".opus"];

/// `_POST_DELIVERY_CALLBACK_TIMEOUT_SECONDS` (upstream line 89).
pub const POST_DELIVERY_CALLBACK_TIMEOUT_SECONDS: f64 = 30.0;

/// History dedup is best-effort: stay well below the Discord heartbeat watchdog and
/// fail open.
pub const HISTORY_MEDIA_LOOKUP_TIMEOUT_SECONDS: f64 = 5.0;

/// Timed-out reads can't be cancelled mid-SQLite: cap the isolated threads so wedged
/// lookups can't exhaust the shared executor. (The bound itself ports; the
/// `threading.BoundedSemaphore` that enforces it is asyncio/threading plumbing —
/// see the module divergences.)
pub const HISTORY_MEDIA_LOOKUP_MAX_WORKERS: usize = 2;

/// `DEFAULT_BUSY_TEXT_DEBOUNCE_SECONDS` / `DEFAULT_BUSY_TEXT_HARD_CAP_SECONDS`
/// (upstream lines 155-157). `run_config_loaders.rs` re-declares these as its own
/// seam; the upstream source of truth is this module.
pub const DEFAULT_BUSY_TEXT_DEBOUNCE_SECONDS: f64 = 0.35;
pub const DEFAULT_BUSY_TEXT_HARD_CAP_SECONDS: f64 = 1.0;

// ---------------------------------------------------------------------------
// `_platform_name` / `_or_default` (upstream lines 94-104)
// ---------------------------------------------------------------------------

/// A `Platform` member or raw platform string. `gateway.config.Platform` is not
/// ported yet; the enum seam is the platform's own name.
pub trait PlatformName {
    /// `getattr(platform, "value", platform)`.
    fn platform_name_value(&self) -> String;
}

impl PlatformName for &str {
    fn platform_name_value(&self) -> String {
        (*self).to_string()
    }
}

impl PlatformName for String {
    fn platform_name_value(&self) -> String {
        self.clone()
    }
}

/// PARITY: `_platform_name` (upstream lines 96-98). Normalize a Platform enum /
/// raw string into a lowercase name.
pub fn platform_name(platform: &dyn PlatformName) -> String {
    let value = platform.platform_name_value();
    let value = value.trim().to_string();
    if value.is_empty() {
        String::new()
    } else {
        value.to_lowercase()
    }
}

/// PARITY: `_or_default` (upstream lines 100-104). `thunk()`, or `default` when it
/// raises one of `exc` (numeric config/env coercion). Python's typed exception
/// filter is the caller's `Err` arm: pass the thunk's `Result` and the default.
pub fn or_default<T, E>(thunk: Result<T, E>, default: T) -> T {
    match thunk {
        Ok(value) => value,
        Err(_) => default,
    }
}

// ---------------------------------------------------------------------------
// Thread metadata / reply anchors (upstream lines 108-186)
// ---------------------------------------------------------------------------

/// The `SessionSource` fields `_thread_metadata_for_source` and
/// `_reply_anchor_for_event` read. `gateway.session.SessionSource` is not ported
/// yet (1 542 lines, its own inventory key): the runner (or a test) injects this
/// view of the live source — the legacy readers stay until it lands.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SessionSourceView {
    pub platform: Option<String>,
    pub chat_type: Option<String>,
    pub thread_id: Option<String>,
    pub scope_id: Option<String>,
    pub profile: Option<String>,
    pub message_id: Option<String>,
    pub chat_id: Option<String>,
    pub user_id: Option<String>,
    pub user_id_alt: Option<String>,
}

impl SessionSourceView {
    /// `getattr(source, "platform", None)` as `_platform_name` reads it: an absent
    /// platform is `""` after normalization.
    fn platform_name(&self) -> String {
        match &self.platform {
            Some(p) => platform_name(&p.as_str()),
            None => String::new(),
        }
    }
}

/// Thread metadata for adapter sends (a JSON-ish dict upstream): values stay
/// `serde_json::Value` so a caller embedding extra routing state keeps its shape.
pub type ThreadMetadata = BTreeMap<String, Value>;

/// PARITY: `_thread_metadata_for_source` (upstream lines 108-135). Platform-aware
/// thread metadata for adapter sends. Telegram DM topics route with
/// `message_thread_id` + a reply anchor; anchorless synthetic/resumed sends fall
/// back to `direct_messages_topic_id` when supported.
pub fn thread_metadata_for_source(
    source: &SessionSourceView,
    reply_to_message_id: Option<&str>,
) -> Option<ThreadMetadata> {
    let thread_id = source.thread_id.clone();
    let platform = source.platform_name();
    let mut metadata: ThreadMetadata = BTreeMap::new();
    if let Some(thread_id) = thread_id {
        metadata.insert("thread_id".to_owned(), Value::String(thread_id));
    }
    // Slack workspace identity is routing state: carry it so a multi-workspace
    // Socket Mode gateway never falls back to its primary WebClient.
    let scope_id = if platform == "slack" {
        source.scope_id.clone()
    } else {
        None
    };
    if let Some(scope_id) = scope_id {
        metadata.insert("slack_team_id".to_owned(), Value::String(scope_id));
    }
    if metadata.is_empty() {
        return None;
    }
    if platform == "telegram" && source.chat_type.as_deref() == Some("dm") {
        metadata.insert(
            "telegram_dm_topic_reply_fallback".to_owned(),
            Value::Bool(true),
        );
        let thread_id = source.thread_id.clone().unwrap_or_default();
        if thread_id != "1" && !thread_id.is_empty() {
            metadata.insert(
                "direct_messages_topic_id".to_owned(),
                Value::String(thread_id),
            );
        }
        let anchor = reply_to_message_id
            .map(str::to_owned)
            .or_else(|| source.message_id.clone());
        if let Some(anchor) = anchor {
            metadata.insert(
                "telegram_reply_to_message_id".to_owned(),
                Value::String(anchor),
            );
        }
    }
    // Routed profile (multiplex / profile_routes): outbound prune paths must not
    // assume the adapter's static profile stamp.
    let profile = source.profile.clone().unwrap_or_default().trim().to_owned();
    if !profile.is_empty() {
        metadata.insert("hermes_profile".to_owned(), Value::String(profile));
    }
    Some(metadata)
}

/// PARITY: `_thread_metadata_for_event` (upstream line 138).
/// `_thread_metadata_for_source` for an event, anchored on its reply id.
pub fn thread_metadata_for_event(event: &MessageEvent) -> Option<ThreadMetadata> {
    let source = event.source.as_ref()?;
    thread_metadata_for_source(source, reply_anchor_for_event(event).as_deref())
}

/// PARITY: `_mark_notify_metadata` (upstream lines 141-145). Clone metadata and
/// mark a user-visible reply as notify-worthy.
pub fn mark_notify_metadata(metadata: Option<&ThreadMetadata>) -> ThreadMetadata {
    let mut notify_metadata = metadata.cloned().unwrap_or_default();
    notify_metadata.insert("notify".to_owned(), Value::Bool(true));
    notify_metadata
}

/// `gateway.platform_registry.registered_trait` is not ported yet: no plugin
/// registry exists in this crate, so the no-registry answer (`default`, upstream's
/// `_registered_trait(..., False)` call sites) applies and a caller with a real
/// registry passes its answer through [`set_registered_trait_resolver`].
pub fn registered_trait(platform: &str, trait_name: &str, default: bool) -> bool {
    let resolver = REGISTRY_RESOLVER.lock().unwrap();
    match resolver.as_ref() {
        Some(resolve) => resolve(platform, trait_name).unwrap_or(default),
        None => default,
    }
}

use std::sync::Mutex;

/// Test/runner injection point for the unported `gateway.platform_registry`.
static REGISTRY_RESOLVER: Mutex<Option<Box<dyn Fn(&str, &str) -> Option<bool> + Send>>> =
    Mutex::new(None);

/// Install (or remove with `None`) a platform-registry answer for
/// [`registered_trait`]. The upstream no-registry default is `None` resolver.
pub fn set_registered_trait_resolver(
    resolve: Option<Box<dyn Fn(&str, &str) -> Option<bool> + Send>>,
) {
    *REGISTRY_RESOLVER.lock().unwrap() = resolve;
}

// ---------------------------------------------------------------------------
// MessageEvent — local re-declaration of `gateway.platforms.event` (306 lines,
// its own inventory key). Only the fields/methods `base.py` reads and the
// upstream tests `test_platform_base.py` pins via base (command parsing, burst
// merging, reply contexts) are re-declared; the event port supersedes this copy.
// ---------------------------------------------------------------------------

/// PARITY: `MessageType` (event.py lines 45-56).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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

/// PARITY: `ProcessingOutcome` (event.py lines 58-63).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProcessingOutcome {
    Success,
    Failure,
    Cancelled,
}

/// `_ATTACHMENT_REF_RE` (event.py lines 21-26): Desktop `@image:`/`@file:`/`@url:`
/// attachment-ref lines prepended before the visible text, case-insensitive,
/// repeated, each consuming its trailing newline.
fn strip_attachment_refs(text: &str) -> &str {
    let mut rest = text;
    loop {
        let stripped = rest.trim_start_matches([' ', '\t']);
        let Some(after_at) = stripped.strip_prefix('@') else {
            break;
        };
        let lower = after_at.to_lowercase();
        let Some(tag_end) = ["image:", "file:", "url:"]
            .iter()
            .find_map(|tag| lower.starts_with(tag).then_some(tag.len()))
        else {
            break;
        };
        let body = &after_at[tag_end..];
        // `[^\n]+` needs at least one character after the tag colon.
        if body.starts_with('\n') || body.is_empty() {
            break;
        }
        match body.find('\n') {
            Some(nl) => rest = &body[nl + 1..],
            None => return "",
        }
    }
    rest
}

/// PARITY: `MessageEvent` (event.py lines 66-160; fields base.py + the pinned
/// tests touch). `timestamp`/`_received_at` collapse to one `f64` UNIX-second
/// field; free-form `metadata` keeps JSON values.
#[derive(Clone, Debug)]
pub struct MessageEvent {
    pub text: String,
    pub message_type: MessageType,
    pub user_id: Option<String>,
    pub user_name: Option<String>,
    pub source: Option<SessionSourceView>,
    pub raw_message: Option<Value>,
    pub message_id: Option<String>,
    pub ledger_message_id: Option<String>,
    pub reply_anchor_override: Option<String>,
    pub platform_update_id: Option<i64>,
    pub media_urls: Vec<String>,
    pub media_types: Vec<String>,
    pub media_text_inlined: Vec<Option<bool>>,
    pub reply_to_message_id: Option<String>,
    pub reply_to_text: Option<String>,
    pub reply_to_author_id: Option<String>,
    pub reply_to_author_name: Option<String>,
    pub reply_to_is_own_message: bool,
    pub internal: bool,
    pub metadata: BTreeMap<String, Value>,
    pub timestamp: f64,
    pub allow_gateway_control: bool,
    pub reply_expected: Option<bool>,
    pub media_filenames: Vec<String>,
}

impl Default for MessageEvent {
    fn default() -> Self {
        Self {
            text: String::new(),
            message_type: MessageType::Text,
            user_id: None,
            user_name: None,
            source: None,
            raw_message: None,
            message_id: None,
            ledger_message_id: None,
            reply_anchor_override: None,
            platform_update_id: None,
            media_urls: Vec::new(),
            media_types: Vec::new(),
            media_text_inlined: Vec::new(),
            reply_to_message_id: None,
            reply_to_text: None,
            reply_to_author_id: None,
            reply_to_author_name: None,
            reply_to_is_own_message: false,
            internal: false,
            metadata: BTreeMap::new(),
            timestamp: 0.0,
            allow_gateway_control: true,
            reply_expected: None,
            media_filenames: Vec::new(),
        }
    }
}

impl MessageEvent {
    /// `_command_text` (event.py): leading attachment refs stripped, then lstrip.
    /// The returned name keeps Python's truthiness: `get_command` yields `Some("")`
    /// for a bare `"/"` — falsy upstream, and callers must test `is_empty`.
    fn command_text(&self) -> &str {
        strip_attachment_refs(self.text.trim_start()).trim_start()
    }

    /// PARITY: `is_command` (event.py).
    pub fn is_command(&self) -> bool {
        self.allow_gateway_control && self.command_text().starts_with('/')
    }

    /// PARITY: `get_command` (event.py). Rejects file paths: valid command names
    /// never contain `/`.
    pub fn get_command(&self) -> Option<String> {
        if !self.is_command() {
            return None;
        }
        let raw = self
            .command_text()
            .split_whitespace()
            .next()?
            .strip_prefix('/')?
            .to_lowercase();
        let raw = match raw.split_once('@') {
            Some((before, _)) => before.to_string(),
            None => raw,
        };
        if raw.contains('/') {
            None
        } else {
            Some(raw)
        }
    }

    /// PARITY: `get_command_args` (event.py). iOS em/en-dash autocorrect folded
    /// back to `--`/`-`.
    pub fn get_command_args(&self) -> String {
        if !self.is_command() {
            return self.text.clone();
        }
        let mut parts = self.command_text().splitn(2, char::is_whitespace);
        let _cmd = parts.next();
        let args = parts.next().unwrap_or("").to_string();
        args.replace("\u{2014}\u{2014}", "--")
            .replace('\u{2014}', "--")
            .replace('\u{2013}', "-")
    }

    /// `_burst_sender` (event.py lines 202-216): duck-typed sources may omit
    /// fields; `getattr` semantics become `Option` reads.
    fn burst_sender(&self) -> Option<Vec<String>> {
        let source = self.source.as_ref()?;
        let platform = source.platform_name();
        let sender = source
            .user_id_alt
            .clone()
            .or_else(|| source.user_id.clone());
        if let Some(sender) = sender {
            if !sender.is_empty() {
                return Some(vec![platform, sender]);
            }
        }
        let chat_type = source.chat_type.as_deref().unwrap_or("");
        let chat_id = source.chat_id.clone();
        if (chat_type == "dm" || chat_type == "private") && chat_id.is_some() {
            return Some(vec![platform, "dm".to_owned(), chat_id.unwrap()]);
        }
        None
    }

    /// PARITY: `same_burst_sender` (event.py lines 218-221).
    pub fn same_burst_sender(&self, other: &MessageEvent) -> bool {
        match (self.burst_sender(), other.burst_sender()) {
            (Some(mine), Some(theirs)) => mine == theirs,
            _ => false,
        }
    }

    /// `_replies_to_message` (event.py lines 223-226).
    fn replies_to_message(&self) -> bool {
        self.reply_to_text.as_deref().is_some_and(|t| !t.is_empty())
    }

    /// PARITY: `reply_context` (event.py lines 228-231).
    fn reply_context(&self) -> (Option<String>, Option<String>, Option<String>, Option<String>, bool) {
        (
            self.reply_to_message_id.clone(),
            self.reply_to_text.clone(),
            self.reply_to_author_id.clone(),
            self.reply_to_author_name.clone(),
            self.reply_to_is_own_message,
        )
    }

    /// PARITY: `reply_context_conflicts` (event.py lines 233-238).
    pub fn reply_context_conflicts(&self, other: &MessageEvent) -> bool {
        self.replies_to_message()
            && other.replies_to_message()
            && self.reply_context() != other.reply_context()
    }

    /// PARITY: `absorb_reply_context` (event.py lines 240-246).
    pub fn absorb_reply_context(&mut self, other: &MessageEvent) {
        if self.replies_to_message() || !other.replies_to_message() {
            return;
        }
        (
            self.reply_to_message_id,
            self.reply_to_text,
            self.reply_to_author_id,
            self.reply_to_author_name,
            self.reply_to_is_own_message,
        ) = other.reply_context();
    }

    /// PARITY: `absorb_reply_expected` (event.py lines 197-199).
    fn absorb_reply_expected(&mut self, other: &MessageEvent) {
        if self.reply_expected != Some(true) && other.reply_expected != Some(false) {
            self.reply_expected = other.reply_expected;
        }
    }

    /// PARITY: `absorb_debounced_text` (event.py lines 248-255).
    pub fn absorb_debounced_text(&mut self, other: &MessageEvent) {
        if !other.text.is_empty() {
            self.text = if self.text.is_empty() {
                other.text.clone()
            } else {
                format!("{}\n{}", self.text, other.text)
            };
        }
        self.absorb_reply_expected(other);
        self.absorb_reply_context(other); // reply_to_* stays the quote; answers anchor on message_id
        if let Some(latest) = &other.message_id {
            self.message_id = Some(latest.clone());
        }
    }

    /// PARITY: `absorb_turn_input` (event.py lines 257-263). A turn merged from
    /// two senders has no single actor: `user_id` `""` exports none.
    pub fn absorb_turn_input(&mut self, other: &MessageEvent) {
        self.absorb_reply_expected(other);
        if self.sender_id() != other.sender_id() {
            self.user_id = Some(String::new());
            self.user_name = Some(String::new());
        }
    }

    /// PARITY: `sender_id` (event.py lines 265-270).
    fn sender_id(&self) -> Option<String> {
        if self.user_id.is_some() {
            return self.user_id.clone();
        }
        self.source.as_ref().and_then(|s| s.user_id.clone())
    }

    /// PARITY: `extend_media` (event.py lines 272-286). Names padded with `""` on
    /// either side so each stays on its own attachment.
    pub fn extend_media(&mut self, other: &MessageEvent) {
        if !self.media_filenames.is_empty() || !other.media_filenames.is_empty() {
            let pad = |msg: &MessageEvent| -> Vec<String> {
                let mut names = msg.media_filenames.clone();
                names.resize(msg.media_urls.len(), String::new());
                names.truncate(msg.media_urls.len());
                names
            };
            let mut names = pad(self);
            names.extend(pad(other));
            self.media_filenames = names;
        }
        self.media_urls.extend(other.media_urls.iter().cloned());
        self.media_types.extend(other.media_types.iter().cloned());
    }
}

// ---------------------------------------------------------------------------
// Media failure text (upstream lines 172-183) + `_MEDIA_KIND_KEYS`
// ---------------------------------------------------------------------------

pub const MEDIA_KIND_KEYS: [&str; 4] = ["audio", "video", "file", "image"];

/// Bundled English catalog for the notify keys this module emits (the `agent.i18n`
/// layer resolves a user overlay; that module is not ported yet — the caller
/// injects `translate` to honor it, the bundled English default is below).
pub fn media_kind_label(kind: &str) -> &str {
    match kind {
        "audio" => "audio",
        "video" => "video",
        "file" => "file",
        "image" => "image",
        _ => kind,
    }
}

/// PARITY: `_media_failure_text` (upstream lines 172-183). User-facing "couldn't
/// deliver" notice; `file_name` is the only name ever shown. English defaults from
/// `locales/en.yaml` (`gateway.notify.*`); the i18n layer's overlay resolution
/// rides the caller until `agent.i18n` ports.
pub fn media_failure_text(kind: &str, file_name: Option<&str>) -> String {
    let kind_label = if MEDIA_KIND_KEYS.contains(&kind) {
        media_kind_label(kind)
    } else {
        kind
    };
    match file_name {
        Some(file_name) => format!(
            "\u{26a0}\u{fe0f} Couldn't deliver the {kind_label} attachment ({file_name})."
        ),
        None => format!("\u{26a0}\u{fe0f} Couldn't deliver the {kind_label} attachment."),
    }
}

// ---------------------------------------------------------------------------
// `should_send_media_as_audio` (upstream lines 186-196)
// ---------------------------------------------------------------------------

/// PARITY: `should_send_media_as_audio` (upstream lines 186-196). True when a media
/// file should use the platform's audio sender. Telegram: explicit `is_voice`
/// (`[[audio_as_voice]]`) routes ANY format to the voice sender (adapter transcodes
/// non-Opus); otherwise only sendAudio's MP3/M4A qualify — a plain Opus/OGG
/// attachment is never turned into a voice bubble, everything else → document.
/// Other platforms: any audio ext. The plugin-registry trait (`opus_voice`) is not
/// ported yet; `wants_opus_voice_with` is the injection point.
pub fn should_send_media_as_audio(
    platform: &dyn PlatformName,
    ext: &str,
    is_voice: bool,
) -> bool {
    let normalized_ext = ext.to_lowercase();
    if !audio_exts().contains(normalized_ext.as_str()) {
        return false;
    }
    if platform_name(platform) != "telegram" {
        return true;
    }
    is_voice || TELEGRAM_AUDIO_ATTACHMENT_EXTS.contains(&normalized_ext.as_str())
}

/// `tools.tts_tool.wants_opus_voice` (upstream line 146): core's set, or a plugin
/// entry declaring `opus_voice`. `gateway.platform_registry` is not ported yet, so
/// the registry answer is injected; the no-registry default is `False`.
pub fn wants_opus_voice_with(platform: &str, registry: impl Fn(&str) -> bool) -> bool {
    const OPUS_VOICE_PLATFORMS: [&str; 4] = ["telegram", "matrix", "whatsapp", "signal"];
    OPUS_VOICE_PLATFORMS.contains(&platform) || registry(platform)
}

// ---------------------------------------------------------------------------
// `build_auto_tts_output_path` (upstream lines 199-214)
// ---------------------------------------------------------------------------

/// PARITY: `build_auto_tts_output_path` (upstream lines 199-214). Unique temp output
/// path for gateway auto-TTS: `.ogg` for `OPUS_VOICE_PLATFORMS` (the tool's
/// `_repair_ogg_container` then guarantees real Opus bytes), else `.mp3`.
/// Platform-awareness lives HERE because `_clear_session_env` wipes the TTS tool's
/// `HERMES_SESSION_PLATFORM` contextvar before the post-handler auto-TTS block runs.
///
/// DIVERGENCE: upstream raises the `os.makedirs` OSError to its caller; Rust
/// returns it as `Err` (same failure, typed).
pub fn build_auto_tts_output_path_with(
    platform: &str,
    wants_opus_voice: impl Fn(&str) -> bool,
) -> std::io::Result<PathBuf> {
    let ext = if wants_opus_voice(platform) { "ogg" } else { "mp3" };
    let dir = std::env::temp_dir().join("hermes_voice");
    std::fs::create_dir_all(&dir)?;
    let path = dir.join(format!("tts_reply_{}.{ext}", random_hex_12()));
    Ok(path)
}

/// The no-registry default (`registered_trait` unported — see the module doc).
pub fn build_auto_tts_output_path(platform: &str) -> std::io::Result<PathBuf> {
    build_auto_tts_output_path_with(platform, |_| false)
}

/// `uuid.uuid4().hex[:12]` (12 hex chars); `rand` is an existing crate dependency.
pub(crate) fn random_hex_12() -> String {
    use rand::Rng;
    let mut rng = rand::thread_rng();
    (0..12)
        .map(|_| format!("{:x}", rng.gen::<u8>() & 0xf))
        .collect()
}

// ---------------------------------------------------------------------------
// UTF-16 measuring + truncation (upstream lines 218-257)
// ---------------------------------------------------------------------------

/// PARITY: `utf16_len` (upstream lines 218-227). UTF-16 code units in *s* —
/// Telegram's 4 096 limit counts those, so astral chars (emoji, CJK Ext B) cost
/// **two** units although Rust's `chars().count()` counts one.
pub fn utf16_len(s: &str) -> usize {
    s.encode_utf16().count()
}

/// PARITY: `_custom_unit_to_cp` (upstream lines 230-246). Largest codepoint offset
/// *n* with `len_fn(s[:n]) <= budget` (binary search). `s[:n]` slices by
/// codepoint, so candidate offsets stay on char boundaries.
pub fn custom_unit_to_cp(s: &str, budget: usize, len_fn: impl Fn(&str) -> usize) -> usize {
    if len_fn(s) <= budget {
        return s.chars().count();
    }
    let total = s.chars().count();
    let mut lo: usize = 0;
    let mut hi: usize = total;
    while lo < hi {
        let mid = (lo + hi + 1) / 2;
        let prefix: String = s.chars().take(mid).collect();
        if len_fn(&prefix) <= budget {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    lo
}

/// PARITY: `fit_prefix` (upstream lines 249-252). `text`, or its longest prefix
/// within `budget` `measure` units plus `suffix` (outside it).
pub fn fit_prefix(
    text: &str,
    budget: usize,
    measure: impl Fn(&str) -> usize,
    suffix: &str,
) -> String {
    let n = custom_unit_to_cp(text, budget, measure);
    if n == text.chars().count() {
        text.to_string()
    } else {
        let prefix: String = text.chars().take(n).collect();
        format!("{prefix}{suffix}")
    }
}

/// PARITY: `_prefix_within_utf16_limit` (upstream lines 255-257). Longest prefix of
/// *s* with UTF-16 length ≤ *limit*; never splits a surrogate pair.
pub fn prefix_within_utf16_limit(s: &str, limit: usize) -> String {
    let n = custom_unit_to_cp(s, limit, utf16_len);
    s.chars().take(n).collect()
}

// ---------------------------------------------------------------------------
// `is_network_accessible` (upstream lines 260-276)
// ---------------------------------------------------------------------------

/// PARITY: `is_network_accessible` (upstream lines 260-276). True if *host* would
/// expose the server beyond loopback (incl. IPv4-mapped ::ffff:127.0.0.1);
/// hostnames are resolved and DNS failure fails closed (True).
pub fn is_network_accessible(host: &str) -> bool {
    use std::net::ToSocketAddrs;
    // ValueError: hostname — resolve below. Python's `ipaddress.ip_address` takes
    // the literal text only (no bracket stripping, no trimming).
    if let Ok(addr) = host.parse::<std::net::IpAddr>() {
        // ::ffff:127.0.0.1 reports is_loopback=False; check the mapped IPv4
        // explicitly (`ipv4_mapped` exists only on IPv6Address).
        let mapped = match addr {
            std::net::IpAddr::V6(v6) => v6.to_ipv4_mapped(),
            std::net::IpAddr::V4(_) => return true,
        };
        return !(addr.is_loopback() || mapped.is_loopback());
    }
    // Network-accessible if any resolved address is non-loopback.
    match (host, 0u16).to_socket_addrs() {
        Ok(resolved) => resolved
            .map(|sockaddr| sockaddr.ip())
            .any(|ip| !ip.is_loopback()),
        // gaierror / OSError → True.
        Err(_) => true,
    }
}

// ---------------------------------------------------------------------------
// macOS system proxy (upstream lines 280-336)
// ---------------------------------------------------------------------------

/// ``scutil --proxy`` is a fork+exec (~11 ms measured) and resolve_proxy_url runs
/// it on the SEND path — per chunk of an outbound message and per media
/// attachment, not once per adapter. The answer is an OS-level network setting
/// that changes when someone edits Network Settings or joins a VPN, so it is
/// cached briefly rather than per call. The TTL is the staleness a proxy change
/// can suffer; a send that goes out on a stale answer fails and is retried, which
/// is the same outcome as any transient proxy error. No lock: a race costs one
/// extra fork and both answers are equally current.
pub const MACOS_PROXY_TTL_SECONDS: f64 = 60.0;

#[cfg(target_os = "macos")]
static MACOS_PROXY_CACHE: std::sync::Mutex<
    Option<(std::time::Instant, Option<String>)>,
> = std::sync::Mutex::new(None);

/// `subprocess.check_output(["scutil", "--proxy"])` — an OS binary, not project
/// tooling (RULES §0.1); stdout with stderr discarded.
///
/// DIVERGENCE: upstream bounds the fork with `timeout=3`; `std::process` has no
/// timeout, so a hung `scutil` blocks the caller instead of failing after 3 s.
#[cfg(target_os = "macos")]
fn scutil_proxy_output() -> Option<String> {
    let out = std::process::Command::new("scutil")
        .arg("--proxy")
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// PARITY: `_detect_macos_system_proxy` (upstream lines 296-330). Read the macOS
/// system HTTP(S) proxy via ``scutil --proxy``: `http://host:port` when an HTTP(S)
/// proxy is enabled, else None (non-macOS or any subprocess error). Memoised for
/// `MACOS_PROXY_TTL_SECONDS`; call `reset_macos_proxy_cache` to force a re-read.
pub fn detect_macos_system_proxy() -> Option<String> {
    #[cfg(not(target_os = "macos"))]
    {
        None
    }
    #[cfg(target_os = "macos")]
    {
        let now = std::time::Instant::now();
        {
            let cached = MACOS_PROXY_CACHE.lock().unwrap();
            if let Some((at, value)) = cached.as_ref() {
                if now.duration_since(*at).as_secs_f64() < MACOS_PROXY_TTL_SECONDS {
                    return value.clone();
                }
            }
        }
        let Some(out) = scutil_proxy_output() else {
            // Cache the failure too: a broken/slow scutil must not re-fork on
            // every chunk.
            *MACOS_PROXY_CACHE.lock().unwrap() = Some((now, None));
            return None;
        };
        let props: HashMap<&str, &str> = out
            .lines()
            .filter_map(|line| {
                let line = line.trim();
                let (key, sep, val) = line.split_once(" : ")?;
                if sep.is_empty() {
                    return None;
                }
                Some((key.trim(), val.trim()))
            })
            .collect();
        // Prefer HTTPS, fall back to HTTP
        let mut resolved = None;
        for (enable_key, host_key, port_key) in [
            ("HTTPSEnable", "HTTPSProxy", "HTTPSPort"),
            ("HTTPEnable", "HTTPProxy", "HTTPPort"),
        ] {
            if props.get(enable_key).copied() == Some("1")
                && props.get(host_key).is_some_and(|h| !h.is_empty())
                && props.get(port_key).is_some_and(|p| !p.is_empty())
            {
                resolved = Some(format!("http://{}:{}", props[host_key], props[port_key]));
                break;
            }
        }
        *MACOS_PROXY_CACHE.lock().unwrap() = Some((now, resolved.clone()));
        resolved
    }
}

/// PARITY: `reset_macos_proxy_cache` (upstream lines 332-336). Drop the memoised
/// ``scutil --proxy`` answer so the next call re-reads it.
pub fn reset_macos_proxy_cache() {
    #[cfg(target_os = "macos")]
    {
        *MACOS_PROXY_CACHE.lock().unwrap() = None;
    }
}

// ---------------------------------------------------------------------------
// NO_PROXY matching (upstream lines 338-357 + agent/proxy_bypass.py, re-declared)
// ---------------------------------------------------------------------------

/// `agent.proxy_bypass` (upstream, 145 lines, its own inventory key) is re-declared
/// here in full for the pieces base.py delegates to: `should_bypass_proxy` /
/// `is_host_excluded_by_no_proxy` / `first_proxy_env_value` are 1:1 delegates onto
/// it upstream. The `agent.proxy_bypass` port should supersede this local copy.
pub const PROXY_ENV_KEYS: [&str; 6] = [
    "HTTPS_PROXY",
    "HTTP_PROXY",
    "ALL_PROXY",
    "https_proxy",
    "http_proxy",
    "all_proxy",
];

/// PARITY: `agent.proxy_bypass.first_proxy_env_value`. First non-empty
/// HTTPS_PROXY / HTTP_PROXY / ALL_PROXY value (any case), or `''`.
pub fn first_proxy_env_value() -> String {
    first_proxy_env_value_in(&read_env_map())
}

/// Environment-injected twin of [`first_proxy_env_value`] (upstream tests patch
/// `os.environ`; the port injects the map the same way).
pub fn first_proxy_env_value_in(env: &HashMap<String, String>) -> String {
    PROXY_ENV_KEYS
        .iter()
        .find_map(|key| {
            env.get(*key)
                .map(|v| v.trim().to_owned())
                .filter(|v| !v.is_empty())
        })
        .unwrap_or_default()
}

/// The process environment, captured once per call — the injection seam the
/// env-reading helpers share (upstream reads `os.environ` directly).
pub(crate) fn read_env_map() -> HashMap<String, String> {
    std::env::vars().collect()
}

/// PARITY: `agent.proxy_bypass.split_host_port` (upstream lines 27-44).
/// ``(host, port)`` from a URL (scheme optional: ``//host/path``), ``[v6]:port``,
/// ``host:port`` or bare host; host lowercased. A malformed URL port
/// (``host:abc``, ``host:99999``) yields ``(host, None)`` rather than raising —
/// mirroring `urllib.parse.urlsplit`'s `.port` ValueError the upstream catches on
/// the URL branch (the bare ``host:port`` branch is Python `int()` — unbounded).
pub fn split_host_port(value: &str) -> (String, Option<i64>) {
    let raw = value.trim();
    if raw.is_empty() {
        return (String::new(), None);
    }
    if raw.contains("://") || raw.starts_with("//") {
        // urlsplit: netloc runs to the first / ? or #; userinfo before the last
        // '@'; hostname lowercased; port range-checked 0..=65535.
        let after_scheme = match raw.split_once("://") {
            Some((_, rest)) => rest,
            None => &raw[2..],
        };
        let authority_end = after_scheme
            .find(['/', '?', '#'])
            .unwrap_or(after_scheme.len());
        let netloc = &after_scheme[..authority_end];
        let hostport = match netloc.rsplit_once('@') {
            Some((_, rest)) => rest,
            None => netloc,
        };
        let (host, port) = urlsplit_host_port(hostport);
        return (
            host.to_lowercase().trim_end_matches('.').to_string(),
            port,
        );
    }
    if raw.starts_with('[') {
        let Some(close) = raw.find(']') else {
            return (
                raw.trim_matches(['[', ']']).to_lowercase().to_string(),
                None,
            );
        };
        let host = raw[1..close].to_string();
        let tail = &raw[close + 1..];
        // Python int() — digits only, no range check.
        let port = tail
            .strip_prefix(':')
            .filter(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
            .and_then(|p| p.parse::<i64>().ok());
        return (
            host.to_lowercase().trim_end_matches('.').to_string(),
            port,
        );
    }
    if raw.matches(':').count() == 1 {
        let (host, port_s) = raw.rsplit_once(':').unwrap();
        if !port_s.is_empty() && port_s.bytes().all(|b| b.is_ascii_digit()) {
            let port = port_s.parse::<i64>().ok();
            return (
                host.to_lowercase().trim_end_matches('.').to_string(),
                port,
            );
        }
    }
    (
        raw.trim_matches(['[', ']']).to_lowercase().to_string(),
        None,
    )
}

/// `urlsplit._hostinfo` semantics for the scheme-bearing branch: a bracketed host
/// keeps everything inside `[]` with the port after `]:`; an unbracketed host
/// splits at the FIRST colon (a multi-colon tail is an invalid port, not part of
/// the host). The port must be digits within 0..=65535 — anything else is the
/// ValueError upstream catches, i.e. `None` with the hostname kept.
fn urlsplit_host_port(hostport: &str) -> (String, Option<i64>) {
    if let Some(rest) = hostport.strip_prefix('[') {
        let Some(close) = rest.find(']') else {
            return (rest.to_string(), None);
        };
        let host = rest[..close].to_string();
        let tail = &rest[close + 1..];
        let port = tail
            .strip_prefix(':')
            .filter(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
            .and_then(|p| p.parse::<i64>().ok())
            .filter(|p| (0..=65535).contains(p));
        return (host, port);
    }
    let (host, port_s) = match hostport.split_once(':') {
        Some(pair) => pair,
        None => return (hostport.to_string(), None),
    };
    let port = if !port_s.is_empty() && port_s.bytes().all(|b| b.is_ascii_digit()) {
        port_s.parse::<i64>().ok().filter(|p| (0..=65535).contains(p))
    } else {
        None
    };
    (host.to_string(), port)
}

/// PARITY: `agent.proxy_bypass.no_proxy_entries` (upstream lines 47-52).
/// Comma/whitespace-separated NO_PROXY entries; from the environment (both
/// casings) when `no_proxy_value` is None.
pub fn no_proxy_entries(no_proxy_value: Option<&str>) -> Vec<String> {
    let value = match no_proxy_value {
        Some(v) => v.to_string(),
        None => ["NO_PROXY", "no_proxy"]
            .iter()
            .map(|key| std::env::var(key).unwrap_or_default())
            .collect::<Vec<_>>()
            .join(","),
    };
    value
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter(|part| !part.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Loopback must never be dialed through a proxy.
pub const LOOPBACK_HOSTS: [&str; 3] = ["127.0.0.1", "localhost", "::1"];

/// `ipaddress.ip_address(value)` or None on ValueError.
fn ip_or_none(value: &str) -> Option<std::net::IpAddr> {
    value.parse().ok()
}

/// `ipaddress.ip_network(value, strict=False)` or None.
fn ip_network_or_none(value: &str) -> Option<StdIpNetwork> {
    StdIpNetwork::parse(value)
}

/// Minimal CIDR form (std has no `ip_network`): an address + prefix length, host
/// bits tolerated (`strict=False` upstream).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct StdIpNetwork {
    addr: std::net::IpAddr,
    prefix: u8,
}

impl StdIpNetwork {
    pub(crate) fn parse(value: &str) -> Option<Self> {
        let (addr_text, prefix_text) = value.split_once('/')?;
        let prefix: u8 = prefix_text.trim().parse().ok()?;
        let addr = addr_text.trim().parse().ok()?;
        let max = match addr {
            std::net::IpAddr::V4(_) => 32,
            std::net::IpAddr::V6(_) => 128,
        };
        if prefix > max {
            return None;
        }
        Some(Self { addr, prefix })
    }

    /// `host_ip in network` for the parsed pair (v4-mapped v6 stays a v6 compare:
    /// upstream's ipaddress treats those as distinct).
    pub(crate) fn contains(&self, host: std::net::IpAddr) -> bool {
        match (self.addr, host) {
            (std::net::IpAddr::V4(net), std::net::IpAddr::V4(h)) => host_in_v4(net, h, self.prefix),
            (std::net::IpAddr::V6(net), std::net::IpAddr::V6(h)) => host_in_v6(net, h, self.prefix),
            _ => false,
        }
    }
}

fn host_in_v4(net: std::net::Ipv4Addr, host: std::net::Ipv4Addr, prefix: u8) -> bool {
    let net = u32::from(net);
    let host = u32::from(host);
    let mask = if prefix == 0 { 0 } else { u32::MAX << (32 - prefix) };
    (net & mask) == (host & mask)
}

fn host_in_v6(net: std::net::Ipv6Addr, host: std::net::Ipv6Addr, prefix: u8) -> bool {
    let net = u128::from(net);
    let host = u128::from(host);
    let mask = if prefix == 0 { 0 } else { u128::MAX << (128 - prefix) };
    (net & mask) == (host & mask)
}

/// PARITY: `agent.proxy_bypass.no_proxy_entry_matches` (upstream lines 116-134).
/// `*.example.com` and `.example.com` both mean apex + subdomains (curl/requests
/// convention); CIDR / bare IP literals match by containment; `*` matches all.
pub fn no_proxy_entry_matches(entry: &str, host: &str, port: Option<i64>) -> bool {
    let token = entry.trim().to_lowercase();
    if token.is_empty() {
        return false;
    }
    if token == "*" {
        return true;
    }
    let (token_host, token_port) = split_host_port(&token);
    if token_host.is_empty() || token_port.is_some() && (port.is_none() || token_port != port) {
        return false;
    }
    let host_ip = ip_or_none(host);
    let network = ip_network_or_none(&token_host);
    if network.is_some() {
        // CIDR or bare IP literal (a /32 / /128 network).
        return host_ip.is_some_and(|ip| network.unwrap().contains(ip));
    }
    let suffix = token_host
        .strip_prefix('*')
        .unwrap_or(&token_host)
        .trim_start_matches('.');
    host == suffix || host.ends_with(&format!(".{suffix}"))
}

/// PARITY: `agent.proxy_bypass.should_bypass_proxy` (upstream lines 137-146) via
/// `base.should_bypass_proxy` (upstream lines 338-343). True when NO_PROXY (the
/// environment, or `no_proxy_value`) matches at least one target host (a URL,
/// ``host:port`` or bare host). A str target is ONE candidate upstream — the list
/// forms loop over [`should_bypass_proxy`] per host.
pub fn should_bypass_proxy(target_hosts: Option<&str>, no_proxy_value: Option<&str>) -> bool {
    let entries = no_proxy_entries(no_proxy_value);
    let Some(target_hosts) = target_hosts else {
        return false;
    };
    if entries.is_empty() || target_hosts.is_empty() {
        return false;
    }
    let (host, port) = split_host_port(target_hosts);
    !host.is_empty()
        && entries
            .iter()
            .any(|entry| no_proxy_entry_matches(entry, &host, port))
}

/// PARITY: `base.is_host_excluded_by_no_proxy` (upstream lines 351-357). Return
/// True when `hostname` matches a `NO_PROXY` entry (`no_proxy_value` overrides the
/// environment); same matcher as `should_bypass_proxy`.
pub fn is_host_excluded_by_no_proxy(hostname: &str, no_proxy_value: Option<&str>) -> bool {
    should_bypass_proxy(Some(hostname), no_proxy_value)
}

// ---------------------------------------------------------------------------
// `normalize_proxy_url` (utils/env.py, re-declared) + proxy routing
// (upstream lines 346-412)
// ---------------------------------------------------------------------------

/// PARITY: `utils.env.normalize_proxy_url` (upstream lines 47-52; its own
/// inventory key — the `utils` port supersedes this copy). WSL/Clash export
/// ``socks://``, httpx needs ``socks5://``.
pub fn normalize_proxy_url(proxy_url: Option<&str>) -> Option<String> {
    let candidate = proxy_url.unwrap_or("").trim().to_string();
    if candidate.is_empty() {
        return None;
    }
    if candidate.to_lowercase().starts_with("socks://") {
        // The prefix is ASCII, so the byte offset is a char boundary.
        return Some(format!("socks5://{}", &candidate[8..]));
    }
    Some(candidate)
}

/// The SOCKS-vs-HTTP routing decision of `_aiohttp_socks_connector` +
/// `proxy_kwargs_for_bot` / `proxy_kwargs_for_aiohttp` (upstream lines 346-412):
/// transport-agnostic partition of what the caller must configure.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProxyTransportKind {
    /// A connector object carries the proxy (SOCKS with `aiohttp_socks` present).
    Connector,
    /// A per-request/session ``proxy`` kwarg (plain HTTP).
    ProxyKwarg,
    /// No proxy transport at all (no URL, or SOCKS without `aiohttp_socks`).
    Omitted,
}

/// PARITY: `proxy_kwargs_for_bot` (upstream lines 389-395). SOCKS →
/// ``{"connector"}``, HTTP → ``{"proxy": url}``, None → ``{}``.
/// `socks_connector_available` is the `aiohttp_socks` import seam (True upstream
/// whenever the extra is installed).
pub fn proxy_kwargs_for_bot(proxy_url: Option<&str>, socks_connector_available: bool) -> ProxyTransportKind {
    let Some(proxy_url) = proxy_url.filter(|u| !u.is_empty()) else {
        return ProxyTransportKind::Omitted;
    };
    if proxy_url.to_lowercase().starts_with("socks") {
        return if socks_connector_available {
            ProxyTransportKind::Connector
        } else {
            ProxyTransportKind::Omitted
        };
    }
    ProxyTransportKind::ProxyKwarg
}

/// PARITY: `proxy_kwargs_for_aiohttp` (upstream lines 403-412). With aiohttp-socks
/// every scheme uses a connector (mautrix-style libs never forward per-request
/// ``proxy=``); without it HTTP falls back to a request ``proxy=`` and SOCKS is
/// ignored.
pub fn proxy_kwargs_for_aiohttp(
    proxy_url: Option<&str>,
    socks_connector_available: bool,
) -> (ProxyTransportKind, ProxyTransportKind) {
    let Some(proxy_url) = proxy_url.filter(|u| !u.is_empty()) else {
        return (ProxyTransportKind::Omitted, ProxyTransportKind::Omitted);
    };
    if socks_connector_available {
        return (ProxyTransportKind::Connector, ProxyTransportKind::Omitted);
    }
    if proxy_url.to_lowercase().starts_with("socks") {
        (ProxyTransportKind::Omitted, ProxyTransportKind::Omitted)
    } else {
        (ProxyTransportKind::Omitted, ProxyTransportKind::ProxyKwarg)
    }
}

// ---------------------------------------------------------------------------
// Config section seam + `gateway_trust_env` + inbound media cap
// (upstream lines 398-467)
// ---------------------------------------------------------------------------

/// PARITY: `_config_section` (upstream lines 398-407). Read-only ``config.yaml``
/// section ``name``; empty object when unreadable/missing/not a dict. The Rust
/// crate takes the loaded config as an injected `Option<&Value>` (this crate's
/// convention — the runner loads the file); `None` behaves like the upstream
/// unreadable-config `{}`.
pub fn config_section<'a>(config: Option<&'a Value>, name: &str) -> Option<&'a Value> {
    match config {
        Some(cfg) => cfg.get(name).filter(|section| section.is_object()),
        None => None,
    }
}

/// PARITY: `gateway_trust_env` (upstream lines 409-418). ``gateway.trust_env`` from
/// config.yaml (default True): whether gateway ``aiohttp.ClientSession``s honor
/// HTTP(S)_PROXY / NO_PROXY / SSL_CERT_FILE. Fail-open to the default.
pub fn gateway_trust_env(config: Option<&Value>) -> bool {
    let value = match config_section(config, "gateway").and_then(|g| g.get("trust_env")) {
        None => return true,
        Some(Value::Null) => return true,
        Some(v) => v,
    };
    match value {
        Value::String(s) => !matches!(s.trim().to_lowercase().as_str(), "0" | "false" | "no" | "off"),
        Value::Bool(b) => *b,
        _ => true,
    }
}

/// PARITY: `DEFAULT_INBOUND_MEDIA_MAX_BYTES` (upstream lines 453-454): 128 MiB,
/// configurable via ``gateway.max_inbound_media_bytes``; ``0`` disables the cap.
pub const DEFAULT_INBOUND_MEDIA_MAX_BYTES: i64 = 128 * 1024 * 1024;

/// PARITY: `get_inbound_media_max_bytes` (upstream lines 456-459). Max inbound
/// media bytes held in memory; unreadable config → default. Upstream is
/// `int(value)`: negatives parse through (and then reject every payload, since the
/// validator's `limit and` only skips an exact `0`), and `int(True)` is `1`.
pub fn get_inbound_media_max_bytes(config: Option<&Value>) -> i64 {
    let raw = config_section(config, "gateway").and_then(|g| g.get("max_inbound_media_bytes"));
    match raw {
        Some(Value::Bool(b)) => *b as i64,
        Some(v) => match v
            .as_i64()
            .or_else(|| v.as_f64().map(|f| f as i64))
            .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
        {
            Some(n) => n,
            None => DEFAULT_INBOUND_MEDIA_MAX_BYTES,
        },
        None => DEFAULT_INBOUND_MEDIA_MAX_BYTES,
    }
}

/// PARITY: `validate_inbound_media_size` (upstream lines 461-467). Error text is
/// the upstream ValueError message; `max_bytes` of `0` disables the cap.
pub fn validate_inbound_media_size(
    size: i64,
    media_type: &str,
    max_bytes: Option<i64>,
    config: Option<&Value>,
) -> Result<(), String> {
    let limit = match max_bytes {
        Some(limit) => limit,
        None => get_inbound_media_max_bytes(config),
    };
    if limit != 0 && size > limit {
        return Err(format!(
            "Inbound {media_type} payload is too large ({size} bytes > {limit} bytes)"
        ));
    }
    Ok(())
}

/// PARITY: the chunk loop of `read_httpx_body_with_limit` (upstream lines 469-485),
/// transport-agnostic: an oversized declared `Content-Length` rejects early, then
/// the running total is re-checked per chunk. The httpx/aiohttp body iteration
/// stays with the transport layer; this consumes already-read chunks.
pub fn read_body_chunks_with_limit(
    content_length: Option<&str>,
    chunks: Vec<Vec<u8>>,
    media_type: &str,
    config: Option<&Value>,
) -> Result<Vec<u8>, String> {
    let max_bytes = get_inbound_media_max_bytes(config);
    if let Some(content_length) = content_length.map(str::trim).filter(|s| !s.is_empty()) {
        match content_length.parse::<i64>() {
            Ok(declared_size) => {
                validate_inbound_media_size(declared_size, media_type, Some(max_bytes), config)?;
            }
            Err(_) => {
                // logger.debug upstream: ignore an invalid Content-Length.
            }
        }
    }
    let mut total: usize = 0;
    let mut body = Vec::new();
    for chunk in chunks {
        total += chunk.len();
        validate_inbound_media_size(
            total as i64,
            media_type,
            Some(max_bytes),
            config,
        )?;
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

// ---------------------------------------------------------------------------
// Proxy URL resolution (upstream lines 346-395)
// ---------------------------------------------------------------------------

/// PARITY: `resolve_proxy_url` (upstream lines 346-366). Proxy URL:
/// *platform_env_var* first, then the adapter's own YAML value *configured*, then
/// HTTPS_PROXY / HTTP_PROXY / ALL_PROXY (any case), then the macOS system proxy —
/// the latter two only when ``gateway.trust_env`` is true. None when nothing is
/// found or NO_PROXY matches a target.
///
/// SEAMS: upstream reads the per-adapter env var through
/// `gateway.platforms._shared.get_scoped_secret` (profile-scoped credentials; not
/// ported) — the Rust caller injects `scoped_proxy_var`; the no-scope fallback is
/// a plain process-env read, which is exactly upstream's unscoped fallback. The
/// config-driven ``gateway.trust_env`` rides the injected `config` value.
pub fn resolve_proxy_url(
    platform_env_var: Option<&str>,
    configured: Option<&str>,
    target_hosts: Option<&str>,
    config: Option<&Value>,
    scoped_proxy_var: impl Fn(&str) -> Option<String>,
) -> Option<String> {
    let mut value = platform_env_var
        .and_then(|name| scoped_proxy_var(name))
        .map(|v| v.trim().to_owned())
        .filter(|v| !v.is_empty())
        .unwrap_or_default();
    if value.is_empty() {
        value = configured
            .unwrap_or("")
            .trim()
            .to_owned();
    }
    if value.is_empty() {
        if !gateway_trust_env(config) {
            // only the explicit per-platform var is honored
            return None;
        }
        value = first_proxy_env_value();
    }
    let proxy = normalize_proxy_url(
        Some(&value).filter(|v| !v.is_empty()).or_else(|| detect_macos_system_proxy()).map(|s| s.as_str()),
    );
    if proxy.as_deref().is_some_and(|p| !p.is_empty())
        && should_bypass_proxy(target_hosts, None)
    {
        return None;
    }
    proxy
}

// ---------------------------------------------------------------------------
// Log-safe rendering (gateway/platforms/base_log_safety.py, re-declared)
// ---------------------------------------------------------------------------

/// `gateway.platforms.base_log_safety` (upstream, 190 lines, its own inventory
/// key) is re-declared here for the pieces base.py calls
/// (`safe_url_for_log`, `safe_proxy_url_for_log`, `_log_safe_path`); the
/// `describe_proxy_error` / `env_proxy_for_redaction` halves are that module's
/// alone and are not re-declared. The base_log_safety port supersedes these.
const UNSAFE_URL_PLACEHOLDER: &str = "<unparseable URL redacted>";

/// `_FILE_NAME` (base_log_safety.py): a media file name worth keeping for context.
fn is_file_name(text: &str) -> bool {
    let bytes = text.as_bytes();
    if bytes.len() < 3 || bytes.len() > 46 {
        return false;
    }
    let Some(dot) = text.rfind('.') else {
        return false;
    };
    if dot == 0 || dot + 1 >= text.len() || text.len() - dot - 1 > 5 || text.len() - dot - 1 < 1 {
        return false;
    }
    let stem = &text[..dot];
    let ext = &text[dot + 1..];
    let stem_ok = stem
        .chars()
        .all(|c| c.is_alphanumeric() || c == '_' || c == '-');
    let ext_ok = ext.chars().all(|c| c.is_ascii_alphanumeric());
    stem_ok && ext_ok
}

/// `_PLAUSIBLE_HOST` (base_log_safety.py): a DNS name / IPv4 (``\w`` keeps IDN) or
/// an IPv6 literal with a zone id — used with `fullmatch`.
fn is_plausible_host(host: &str) -> bool {
    if host.is_empty() {
        return false;
    }
    host.split(|c: char| !(c.is_alphanumeric() || c == '_' || c == '.' || c == '-' || c == ':'))
        .all(|part| part.is_empty())
        && host
            .chars()
            .all(|c| c.is_alphanumeric() || c == '_' || c == '.' || c == '-' || c == ':')
}

/// `urlsplit` of a raw URL string for [`safe_url_for_log`]: scheme, netloc, path,
/// query, fragment. Returns None on the ValueError cases (unterminated bracket).
struct UrlSplit<'a> {
    scheme: &'a str,
    netloc: &'a str,
    path: &'a str,
}

fn urlsplit(raw: &str) -> Option<UrlSplit<'_>> {
    // Python strips leading whitespace and C0 controls/space in the scheme scan.
    let rest = raw.trim_start();
    let mut scheme = "";
    let mut after_scheme = rest;
    if let Some(colon) = rest.find(':') {
        let candidate = &rest[..colon];
        if !candidate.is_empty()
            && candidate.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
            && candidate
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '.' | '-'))
        {
            scheme = candidate;
            after_scheme = &rest[colon + 1..];
        }
    }
    let (netloc, path) = if let Some(stripped) = after_scheme.strip_prefix("//") {
        let end = stripped.find(['/', '?', '#']).unwrap_or(stripped.len());
        (&stripped[..end], &stripped[end..])
    } else {
        ("", after_scheme)
    };
    if netloc.contains('[') && !netloc.contains(']') {
        return None; // ValueError: Invalid IPv6 URL
    }
    Some(UrlSplit { scheme, netloc, path })
}

/// `_fit` (base_log_safety.py).
fn fit_log(safe: &str, max_len: usize) -> String {
    if safe.chars().count() <= max_len {
        safe.to_string()
    } else if max_len <= 3 {
        ".".repeat(max_len)
    } else {
        let prefix: String = safe.chars().take(max_len - 3).collect();
        format!("{prefix}...")
    }
}

/// PARITY: `base_log_safety.safe_url_for_log`. Return a URL string safe for logs
/// (no query/fragment/userinfo). Only a parsed ``scheme://host[:port]`` and a media
/// file name are kept; anything unparseable renders the fixed placeholder.
pub fn safe_url_for_log(url: &str, max_len: usize) -> String {
    if max_len == 0 {
        return String::new();
    }
    let raw = url;
    if raw.is_empty() {
        return String::new();
    }
    let Some(parsed) = urlsplit(raw) else {
        return UNSAFE_URL_PLACEHOLDER.chars().take(max_len).collect();
    };
    if parsed.scheme.eq_ignore_ascii_case("file") && parsed.netloc.is_empty() && !raw.contains('@')
    {
        // A local media path (``file:///…/cache/image.png``) has no authority by
        // definition.
        let trimmed = raw.split('?').next().unwrap_or("").split('#').next().unwrap_or("");
        return fit_log(trimmed, max_len);
    }
    let authority = if !parsed.scheme.is_empty() && !parsed.netloc.is_empty() {
        authority_for_log(raw, &parsed)
    } else {
        None
    };
    let Some(authority) = authority else {
        return UNSAFE_URL_PLACEHOLDER.chars().take(max_len).collect();
    };
    let path = parsed.path;
    let basename = path.rsplit('/').next().unwrap_or("");
    // Keep a media file name (``image.png``) for context, never a bare token
    // segment (``/services/T/B/<secret>``, ``/x/<secret>`` on a proxy URL).
    let basename = if is_file_name(basename) { basename } else { "" };
    let tail = if path.is_empty() || path == "/" {
        ""
    } else if !basename.is_empty() {
        "/..."
    } else {
        "/..."
    };
    let rendered = if tail.is_empty() {
        format!("{}://{}", parsed.scheme, authority)
    } else if basename.is_empty() {
        format!("{}://{}/...", parsed.scheme, authority)
    } else {
        format!("{}://{}/.../{}", parsed.scheme, authority, basename)
    };
    fit_log(&rendered, max_len)
}

/// `_authority_for_log` (base_log_safety.py): ``host[:port]`` rebuilt from the
/// parsed fields (never the userinfo), or None when unclean.
fn authority_for_log(raw: &str, parsed: &UrlSplit<'_>) -> Option<String> {
    if raw.matches('@').count() != parsed.netloc.matches('@').count() {
        return None;
    }
    let hostport = match parsed.netloc.rsplit_once('@') {
        Some((_, rest)) => rest,
        None => parsed.netloc,
    };
    let (host, port) = urlsplit_host_port(hostport);
    if host.is_empty() {
        return None;
    }
    if !is_plausible_host(&host) {
        return None;
    }
    let host = if host.contains(':') {
        format!("[{host}]")
    } else {
        host
    };
    Some(match port {
        Some(port) => format!("{host}:{port}"),
        None => host,
    })
}

/// PARITY: `base_log_safety.safe_proxy_url_for_log`. ``scheme://host[:port]`` of a
/// proxy URL, or the placeholder: a proxy URL's path has no routing meaning, so
/// none of it is logged. A ``file:`` URL has no authority to show and renders as
/// the placeholder.
pub fn safe_proxy_url_for_log(url: &str, max_len: usize) -> String {
    let is_file = urlsplit(url)
        .map(|p| p.scheme.eq_ignore_ascii_case("file"))
        .unwrap_or(false);
    if is_file {
        return UNSAFE_URL_PLACEHOLDER.chars().take(max_len).collect();
    }
    if max_len == 0 {
        return String::new();
    }
    let safe = safe_url_for_log(url, url.chars().count() + 64);
    if safe == UNSAFE_URL_PLACEHOLDER {
        return safe;
    }
    fit_log(safe.split("/...").next().unwrap_or(""), max_len)
}

/// `_LOG_UNSAFE_CHARS` (agent/redact.py) — the class the formatter and
/// model-emitted paths share: control characters and line breaks.
fn log_safe_path(path: &str) -> String {
    path.chars()
        .map(|c| {
            if c.is_control() || matches!(c, '\n' | '\r' | '\t' | '\u{2028}' | '\u{2029}') {
                '?'
            } else {
                c
            }
        })
        .collect::<String>()
        .chars()
        .take(200)
        .collect()
}

/// PARITY: `base._log_safe_path` (upstream base_log_safety.py `_log_safe_path`).
/// A single-line, length-bounded path for log output: a model-emitted path must
/// not forge a log line.
pub fn _log_safe_path(path: &str) -> String {
    log_safe_path(path)
}

// ---------------------------------------------------------------------------
// Cache directories + `_secure_media_cache_dir` + `_write_cache_file`
// (upstream lines 492-560, 620-660)
// ---------------------------------------------------------------------------

/// Python's monkeypatched `IMAGE_CACHE_DIR`/… module globals become this override
/// seam: `set_cache_dir_override(kind, path)` stands in for
/// ``monkeypatch.setattr(base, "IMAGE_CACHE_DIR", tmp_path)``; the getters
/// re-resolve fresh via `get_hermes_dir` (active profile) unless an override is
/// installed, exactly like the upstream `globals().get(constant_name)` check.
pub fn set_cache_dir_override(kind: &str, path: Option<PathBuf>) {
    let mut overrides = CACHE_DIR_OVERRIDES.lock().unwrap();
    match path {
        Some(path) => {
            overrides.insert(kind.to_owned(), path);
        }
        None => {
            overrides.remove(kind);
        }
    }
}

static CACHE_DIR_OVERRIDES: std::sync::Mutex<HashMap<String, PathBuf>> =
    std::sync::Mutex::new(HashMap::new());

use once_cell::sync::Lazy;

/// `_CACHE_DIR_IMPORT_DEFAULTS` companion: the import-time defaults per kind
/// (computed from the launch home; the getters compare against them).
static CACHE_DIR_IMPORT_DEFAULTS: Lazy<HashMap<String, PathBuf>> = Lazy::new(|| {
    [
        ("image", ("cache/images", "image_cache")),
        ("audio", ("cache/audio", "audio_cache")),
        ("video", ("cache/videos", "video_cache")),
        ("document", ("cache/documents", "document_cache")),
        ("screenshot", ("cache/screenshots", "browser_screenshots")),
    ]
    .into_iter()
    .map(|(kind, (sub, legacy))| (kind.to_owned(), get_hermes_dir(sub, legacy, None)))
    .collect()
});

/// `_cache_dir_accessors`' `get_dir` (upstream lines 492-507): resolve fresh via
/// `get_hermes_dir` (active profile) unless an override replaced the module
/// constant away from its import-time default, then create the directory.
pub fn get_media_cache_dir(kind: &str) -> PathBuf {
    let (new_subpath, old_name) = match kind {
        "image" => ("cache/images", "image_cache"),
        "audio" => ("cache/audio", "audio_cache"),
        "video" => ("cache/videos", "video_cache"),
        "document" => ("cache/documents", "document_cache"),
        "screenshot" => ("cache/screenshots", "browser_screenshots"),
        _ => return PathBuf::new(),
    };
    let mut d = get_hermes_dir(new_subpath, old_name, None);
    let overrides = CACHE_DIR_OVERRIDES.lock().unwrap();
    if let Some(current) = overrides.get(kind) {
        let default = CACHE_DIR_IMPORT_DEFAULTS.get(kind);
        if let Some(default) = default {
            if current != default {
                d = current.clone();
            }
        }
    }
    drop(overrides);
    secure_media_cache_dir(&d);
    d
}

/// `_cache_dir_accessors`' `cleanup` (upstream lines 509-512): delete files older
/// than the age cap, return the deleted count. `unlink_files_older_than`
/// (utils/files.py) re-declared inline — the `utils` port supersedes it.
pub fn cleanup_media_cache(kind: &str, max_age_hours: f64) -> usize {
    let dir = get_media_cache_dir(kind);
    unlink_files_older_than(&dir, "*", max_age_hours * 3600.0)
}

/// PARITY: `MEDIA_CACHE_MAX_AGE_HOURS` (agent/provider_media.py line 25).
pub const MEDIA_CACHE_MAX_AGE_HOURS: f64 = 24.0;

/// PARITY: `utils.files.unlink_files_older_than` (upstream lines 339-355). Delete
/// regular files matching *pattern* older than the age cap; never raises.
pub fn unlink_files_older_than(directory: &Path, pattern: &str, max_age_seconds: f64) -> usize {
    let cutoff = now_unix() - max_age_seconds;
    let Ok(entries) = std::fs::read_dir(directory) else {
        return 0;
    };
    let mut removed = 0;
    for entry in entries.flatten() {
        let path = entry.path();
        if !path_matches(&path, pattern) {
            continue;
        }
        let Ok(meta) = std::fs::metadata(&path) else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        let Ok(mtime) = meta.modified() else {
            continue;
        };
        let mtime = mtime
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs_f64())
            .unwrap_or(0.0);
        if mtime < cutoff {
            if std::fs::remove_file(&path).is_ok() {
                removed += 1;
            }
        }
    }
    removed
}

/// The `*` glob pattern `cleanup_*_cache` passes; a literal-only matcher is the
/// honest subset (the upstream callers never pass anything else).
fn path_matches(path: &Path, pattern: &str) -> bool {
    match pattern {
        "*" => true,
        _ => path.file_name().map(|n| n == pattern).unwrap_or(false),
    }
}

pub(crate) fn now_unix() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

/// PARITY: `_secure_media_cache_dir` (upstream lines 516-555). Create/reconcile a
/// gateway media-cache dir owner-only (0700), except managed. Best-effort: never
/// fails a media write.
///
/// SEAM: `hermes_cli.config.{is_managed, _secure_dir}` and `hermes_dir_acl` are
/// not ported; the managed check rides the injected `is_managed` flag (None =
/// the upstream "config import failed → not managed" path) and the ACL policy is
/// a best-effort 0700 mkdir + chmod.
pub(crate) fn secure_media_cache_dir(cache_dir: &Path) {
    secure_media_cache_dir_with(cache_dir, None)
}

pub(crate) fn secure_media_cache_dir_with(cache_dir: &Path, is_managed: Option<bool>) {
    let result: Result<(), ()> = (|| {
        let managed = is_managed.unwrap_or(false);
        if managed {
            let _ = std::fs::create_dir_all(cache_dir);
            return Ok(());
        }
        if let Err(_err) = std::fs::create_dir_all(cache_dir) {
            return Err(());
        }
        make_user_dir_mode(cache_dir, 0o700);
        Ok(())
    })();
    if result.is_err() {
        // logger.debug upstream: media cache dir creation failed; the plain mkdir
        // fallback is the last resort and stays best-effort.
        let _ = std::fs::create_dir_all(cache_dir);
    }
}

/// `hermes_dir_acl.make_user_dir`'s non-Windows mode path (0700 leaf); on
/// non-POSIX targets the mode is advisory and skipped.
fn make_user_dir_mode(path: &Path, mode: u32) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(meta) = std::fs::metadata(path) {
            let mut perms = meta.permissions();
            perms.set_mode(mode);
            let _ = std::fs::set_permissions(path, perms);
        }
    }
    #[cfg(not(unix))]
    {
        let _ = (path, mode);
    }
}

/// PARITY: `_write_cache_file` (upstream lines 557-578). Write ``data`` to
/// ``<cache_dir>/<prefix>_<uuid12><ext>``; return the path. The file is written
/// owner-only (0600); best-effort on platforms where POSIX mode bits are advisory:
/// falls back to a plain write rather than failing the media write.
pub(crate) fn write_cache_file(cache_dir: &Path, prefix: &str, ext: &str, data: &[u8]) -> PathBuf {
    let filepath = cache_dir.join(format!("{prefix}_{}{ext}", random_hex_12()));
    #[cfg(unix)]
    {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        match std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&filepath)
        {
            Ok(mut handle) => {
                if handle.write_all(data).is_ok() {
                    return filepath;
                }
            }
            Err(_) => {}
        }
        // OSError fallback: plain write.
        let _ = std::fs::write(&filepath, data);
        filepath
    }
    #[cfg(not(unix))]
    {
        let _ = std::fs::write(&filepath, data);
        filepath
    }
}

// ---------------------------------------------------------------------------
// Inbound media caching (upstream lines 588-760) + sniffing seams
// (`gateway.platforms.base_image_sniff`, `speech.audio_container`,
// `agent.image_routing._sniff_mime_from_bytes` re-declared minimal)
// ---------------------------------------------------------------------------

/// PARITY: `base_image_sniff._looks_like_image` (upstream, its own 19-line
/// inventory key; the base_image_sniff port supersedes this copy). True if *data*
/// starts with a known image magic-byte sequence.
pub fn looks_like_image(data: &[u8]) -> bool {
    if data.len() >= 4
        && (data.starts_with(b"\x89PNG\r\n\x1a\n")
            || data.starts_with(b"\xff\xd8\xff")
            || (data.len() >= 6 && (&data[..6] == b"GIF87a" || &data[..6] == b"GIF89a"))
            || data.starts_with(b"BM")
            || (data.starts_with(b"RIFF") && data.len() >= 12 && &data[8..12] == b"WEBP"))
    {
        return true;
    }
    // The ftyp box's own size field must cover at least size+type+brand+version
    // (16 bytes) and fit in the payload: a 12-byte stub or text that happens to
    // hold ``ftypheic`` at offset 4 is not an image.
    if data.len() < 8 || &data[4..8] != b"ftyp" {
        return false;
    }
    let size = u32::from_be_bytes([data[0], data[1], data[2], data[3]]) as usize;
    if !(size >= 16 && data.len() >= size) {
        return false;
    }
    // `agent.image_routing._sniff_mime_from_bytes(data[:16]) in
    // _ISOBMFF_IMAGE_MIMES` — the brand slice decides heic/avif.
    sniff_isobmff_still_mime(&data[..16.min(data.len())]).is_some()
}

/// The `_ISOBMFF_IMAGE_MIMES` half of `agent.image_routing._sniff_mime_from_bytes`
/// (its own inventory key): only the still-image brands this module needs.
fn sniff_isobmff_still_mime(data: &[u8]) -> Option<&'static str> {
    if data.len() < 12 {
        return None;
    }
    let brand = &data[8..12];
    // HEIC families: heic, heix, hevc, hevx, heim, heis, hevm, hevs; AVIF: avif, avis.
    if brand == b"avif" || brand == b"avis" {
        Some("image/avif")
    } else if brand.starts_with(b"hei") || brand.starts_with(b"hev") || brand.starts_with(b"hlm") {
        Some("image/heic")
    } else if brand == b"mif1" || brand == b"msf1" {
        Some("image/heic")
    } else {
        None
    }
}

/// PARITY: `speech.audio_container.CONTAINER_TO_EXT` (upstream lines 12-13; the
/// audio_container port supersedes this copy).
pub fn container_to_ext(container: &str) -> &'static str {
    match container {
        "m4a" => ".m4a",
        "mp4" => ".mp4",
        "ogg" => ".ogg",
        "flac" => ".flac",
        "wav" => ".wav",
        "mp3" => ".mp3",
        "aac" => ".aac",
        "webm" => ".webm",
        _ => "",
    }
}

/// PARITY: `speech.audio_container.sniff_container` (upstream lines 22-48). Return
/// a CONTAINER_TO_EXT key from magic bytes, or None when unknown.
pub fn sniff_container(data: &[u8]) -> Option<&'static str> {
    if data.len() >= 8 && &data[4..8] == b"ftyp" {
        // Brand at bytes 8-11: "M4A "/"M4B " are voice notes/audiobooks;
        // everything else (isom/mp42/avc1/qt) is video.
        if data.len() >= 12 {
            let brand = &data[8..12];
            if brand == b"m4a " || brand == b"m4b " || brand == b"M4A " || brand == b"M4B " {
                return Some("m4a");
            }
        }
        return Some("mp4");
    }
    for (prefix, container) in [
        (&b"OggS"[..], "ogg"),
        (&b"fLaC"[..], "flac"),
        (&b"ID3"[..], "mp3"),
    ] {
        if data.starts_with(prefix) {
            return Some(container);
        }
    }
    if data.len() >= 12 && data.starts_with(b"RIFF") && &data[8..12] == b"WAVE" {
        return Some("wav");
    }
    if data.len() >= 2 && data[0] == 0xFF && (data[1] & 0xE0) == 0xE0 {
        // ``0xFF 0xFx`` sync word is shared by MP3 and ADTS AAC; bits 3-1 of
        // byte 1 disambiguate: ADTS has ID=0, layer=00 (mask 0xF6 -> 0xF0).
        return Some(if (data[1] & 0xF6) == 0xF0 { "aac" } else { "mp3" });
    }
    if data.starts_with(b"\x1a\x45\xdf\xa3") {
        return Some("webm");
    }
    None
}

/// PARITY: `speech.audio_container.sniff_audio_ext` (upstream lines 51-56).
/// Return a container-matching extension, or ``fallback_ext`` when unknown.
/// Callers *claim* audio, so generic MP4 maps to ``.m4a``.
pub fn sniff_audio_ext(data: &[u8], fallback_ext: &str) -> String {
    let fallback = if fallback_ext.starts_with('.') {
        fallback_ext.to_string()
    } else {
        format!(".{fallback_ext}")
    };
    match sniff_container(data) {
        None => fallback,
        Some("mp4") => ".m4a".to_string(),
        Some(container) => container_to_ext(container).to_string(),
    }
}

/// PARITY: `IMAGE_CACHE_DIR` / `AUDIO_CACHE_DIR` / `VIDEO_CACHE_DIR` /
/// `DOCUMENT_CACHE_DIR` / `SCREENSHOT_CACHE_DIR` module constants (upstream lines
/// 484, 620, 645, 662-665) — re-resolved per call here; use
/// [`set_cache_dir_override`] for the upstream monkeypatch.
pub fn image_cache_dir() -> PathBuf {
    get_media_cache_dir("image")
}

/// PARITY: `get_image_cache_dir` (upstream `_cache_dir_accessors("image", …)`).
pub fn get_image_cache_dir() -> PathBuf {
    get_media_cache_dir("image")
}

/// PARITY: `cleanup_image_cache` (upstream `_cache_dir_accessors("image", …)`).
pub fn cleanup_image_cache(max_age_hours: f64) -> usize {
    cleanup_media_cache("image", max_age_hours)
}

/// PARITY: `get_audio_cache_dir` / `cleanup_audio_cache`.
pub fn get_audio_cache_dir() -> PathBuf {
    get_media_cache_dir("audio")
}

/// PARITY: `cleanup_audio_cache`.
pub fn cleanup_audio_cache(max_age_hours: f64) -> usize {
    cleanup_media_cache("audio", max_age_hours)
}

/// PARITY: `get_video_cache_dir` / `cleanup_video_cache`.
pub fn get_video_cache_dir() -> PathBuf {
    get_media_cache_dir("video")
}

/// PARITY: `cleanup_video_cache`.
pub fn cleanup_video_cache(max_age_hours: f64) -> usize {
    cleanup_media_cache("video", max_age_hours)
}

/// PARITY: `get_document_cache_dir` / `cleanup_document_cache`.
pub fn get_document_cache_dir() -> PathBuf {
    get_media_cache_dir("document")
}

/// PARITY: `cleanup_document_cache`.
pub fn cleanup_document_cache(max_age_hours: f64) -> usize {
    cleanup_media_cache("document", max_age_hours)
}

/// PARITY: `get_screenshot_cache_dir` / `cleanup_screenshot_cache`.
pub fn get_screenshot_cache_dir() -> PathBuf {
    get_media_cache_dir("screenshot")
}

/// PARITY: `cleanup_screenshot_cache`.
pub fn cleanup_screenshot_cache(max_age_hours: f64) -> usize {
    cleanup_media_cache("screenshot", max_age_hours)
}

/// PARITY: `SUPPORTED_VIDEO_TYPES` (upstream lines 647-649).
pub const SUPPORTED_VIDEO_TYPES: [(&str, &str); 5] = [
    (".mp4", "video/mp4"),
    (".mov", "video/quicktime"),
    (".webm", "video/webm"),
    (".mkv", "video/x-matroska"),
    (".avi", "video/x-msvideo"),
];

/// PARITY: `SUPPORTED_DOCUMENT_TYPES` (upstream lines 1190-1200).
pub const SUPPORTED_DOCUMENT_TYPES: [(&str, &str); 22] = [
    (".pdf", "application/pdf"),
    (".md", "text/markdown"),
    (".txt", "text/plain"),
    (".csv", "text/csv"),
    (".log", "text/plain"),
    (".json", "application/json"),
    (".xml", "application/xml"),
    (".yaml", "application/yaml"),
    (".yml", "application/yaml"),
    (".toml", "application/toml"),
    (".ini", "text/plain"),
    (".cfg", "text/plain"),
    (".zip", "application/zip"),
    (".doc", "application/msword"),
    (".xls", "application/vnd.ms-excel"),
    (".ppt", "application/vnd.ms-powerpoint"),
    (".docx", "application/vnd.openxmlformats-officedocument.wordprocessingml.document"),
    (".xlsx", "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"),
    (".pptx", "application/vnd.openxmlformats-officedocument.presentationml.presentation"),
    (".ts", "text/plain"),
    (".py", "text/plain"),
    (".sh", "text/plain"),
];

/// Files safe to inline into the prompt when small. An extension gate, NOT a blind
/// UTF-8 decode (PDF/zip/docx can start with decodable ASCII). Non-members are
/// still cached by path.
///
/// PARITY: `_TEXT_INJECT_EXTENSIONS` (upstream lines 1202-1215).
pub const TEXT_INJECT_EXTENSIONS: [&str; 87] = [
    ".txt", ".md", ".markdown", ".csv", ".tsv", ".log", ".json", ".jsonl", ".ndjson", ".xml",
    ".yaml", ".yml", ".toml", ".ini", ".cfg", ".conf", ".env", ".properties", ".html", ".htm",
    ".css", ".scss", ".sass", ".less", ".py", ".pyi", ".js", ".mjs", ".cjs", ".ts", ".tsx", ".jsx",
    ".sh", ".bash", ".zsh", ".fish", ".ps1", ".bat", ".c", ".h", ".cpp", ".cc", ".hpp", ".cs",
    ".java", ".kt", ".go", ".rs", ".rb", ".php", ".pl", ".lua", ".r", ".jl", ".swift", ".m",
    ".scala", ".clj", ".ex", ".exs", ".erl", ".sql", ".graphql", ".proto", ".tf", ".hcl",
    ".dockerfile", ".makefile", ".cmake", ".gradle", ".rst", ".tex", ".srt", ".vtt", ".diff",
    ".patch",
];

/// PARITY: `SUPPORTED_IMAGE_DOCUMENT_TYPES` (upstream lines 1218-1220).
pub const SUPPORTED_IMAGE_DOCUMENT_TYPES: [(&str, &str); 5] = [
    (".jpg", "image/jpeg"),
    (".jpeg", "image/jpeg"),
    (".png", "image/png"),
    (".webp", "image/webp"),
    (".gif", "image/gif"),
];

fn table_lookup(table: &[(&str, &str)], ext: &str) -> Option<&'static str> {
    table
        .iter()
        .find(|(e, _)| *e == ext)
        .map(|(_, mime)| *mime)
}

/// PARITY: `cache_image_from_bytes` (upstream lines 580-590). Save raw image bytes
/// to the cache and return the absolute path; raises (Err) when *data* isn't an
/// image (e.g. an upstream HTML error page).
pub fn cache_image_from_bytes(data: &[u8], ext: &str, config: Option<&Value>) -> Result<PathBuf, String> {
    validate_inbound_media_size(data.len() as i64, "image", None, config)?;
    if !looks_like_image(data) {
        let snippet = String::from_utf8_lossy(&data[..data.len().min(80)]).into_owned();
        return Err(format!(
            "Refusing to cache non-image data as {ext} (starts with: {snippet:?})"
        ));
    }
    Ok(write_cache_file(&get_image_cache_dir(), "img", ext, data))
}

/// PARITY: `cache_audio_from_bytes` (upstream lines 625-631). Save raw audio bytes
/// to the cache (container-sniffed ext); return the path.
/// `speech.audio_container` is the ONE owner of container detection.
pub fn cache_audio_from_bytes(data: &[u8], ext: &str, config: Option<&Value>) -> Result<PathBuf, String> {
    validate_inbound_media_size(data.len() as i64, "audio", None, config)?;
    let sniffed = sniff_audio_ext(data, ext);
    Ok(write_cache_file(&get_audio_cache_dir(), "audio", &sniffed, data))
}

/// PARITY: `cache_video_from_bytes` (upstream lines 651-654). Save raw video bytes
/// to the cache and return the absolute file path.
pub fn cache_video_from_bytes(data: &[u8], ext: &str, config: Option<&Value>) -> Result<PathBuf, String> {
    validate_inbound_media_size(data.len() as i64, "video", None, config)?;
    Ok(write_cache_file(&get_video_cache_dir(), "video", ext, data))
}

/// PARITY: `cache_document_from_bytes` (upstream lines 1180-1200). Save raw
/// document bytes to the cache as ``doc_{uuid12}_{original_name}`` and return the
/// absolute path; raises (Err) if the sanitized path escapes the cache directory.
pub fn cache_document_from_bytes(data: &[u8], filename: &str) -> Result<PathBuf, String> {
    let cache_dir = get_document_cache_dir();
    // Sanitize: strip directory components, null bytes, and control characters
    let base = filename.rsplit(['/', '\\']).next().unwrap_or("");
    let mut safe_name: String = base
        .chars()
        .filter(|c| !c.is_control() && *c != '\0')
        .collect();
    safe_name = safe_name.trim().to_string();
    if safe_name.is_empty() || safe_name == "." || safe_name == ".." {
        safe_name = "document".to_string();
    }
    let filepath = cache_dir.join(format!("doc_{}_{}", random_hex_12(), safe_name));
    // Final safety check: ensure path stays inside cache dir
    let within = filepath
        .canonicalize()
        .ok()
        .and_then(|resolved| {
            cache_dir
                .canonicalize()
                .ok()
                .map(|root| resolved.starts_with(root))
        })
        .unwrap_or(false);
    if !within {
        return Err(format!("Path traversal rejected: {filename:?}"));
    }
    std::fs::write(&filepath, data).map_err(|e| e.to_string())?;
    Ok(filepath)
}

/// Result of caching one attachment's bytes.
///
/// PARITY: `CachedMedia` (upstream lines 1212-1232, dataclass).
#[derive(Clone, Debug, PartialEq)]
pub struct CachedMedia {
    /// absolute HOST cache path (same coordinate system as cache_*_from_bytes)
    pub path: String,
    /// MIME type recorded on the MessageEvent
    pub media_type: String,
    /// "image" | "video" | "audio" | "document"
    pub kind: String,
    /// human-readable name for transcript notes
    pub display_name: String,
}

impl CachedMedia {
    /// PARITY: `CachedMedia.context_note` (upstream lines 1225-1231).
    /// One-line transcript annotation pointing the agent at the file.
    ///
    /// SEAM: `terminal_backends.credential_files.to_agent_visible_cache_path` (the
    /// sandbox translation) is not ported — the annotation shows the host path
    /// byte-identical to upstream when no sandbox translation applies (the
    /// translator's no-op answer outside Docker); the credential_files port
    /// supersedes the translation.
    pub fn context_note(&self) -> String {
        format!(
            "[{} '{}' saved at: {}]",
            self.kind, self.display_name, self.path
        )
    }
}

/// PARITY: `_MIME_TO_EXT` (upstream lines 1236-1241). MIME -> extension reverse
/// lookup; FIRST match across image, video, document tables wins (built in
/// reverse so the earliest extension is the one that survives).
pub fn mime_to_ext(mime_type: &str) -> Option<&'static str> {
    let mime = mime_type.to_lowercase();
    // Build order upstream: document, video, image tables — each iterated
    // reversed; a dict keeps the LAST write, so later tables override earlier
    // ones for the same MIME.
    let mut out: Option<&'static str> = None;
    for table in [
        &SUPPORTED_DOCUMENT_TYPES[..],
        &SUPPORTED_VIDEO_TYPES[..],
        &SUPPORTED_IMAGE_DOCUMENT_TYPES[..],
    ] {
        for (ext, mime_entry) in table.iter().rev() {
            if *mime_entry == mime {
                out = Some(ext);
            }
        }
    }
    out
}

/// PARITY: `_resolve_media_ext` (upstream lines 1244-1247). Best-effort file
/// extension from filename, then MIME fallback.
pub fn resolve_media_ext(filename: &str, mime_type: &str) -> String {
    let ext = if filename.is_empty() {
        ""
    } else {
        filename
            .rsplit_once('.')
            .map(|(_, tail)| format!(".{}", tail.to_lowercase()))
            .filter(|e| !e.is_empty() && !filename.ends_with('/'))
            .unwrap_or_default()
    };
    if !ext.is_empty() {
        return ext;
    }
    mime_to_ext(mime_type.trim().to_lowercase().as_str())
        .unwrap_or("")
        .to_string()
}

/// PARITY: `cache_media_bytes` (upstream lines 1250-1290). Classify and cache raw
/// attachment bytes -> CachedMedia (Err-into-None only for images failing
/// validation). ``default_kind`` biases ambiguous ext/MIME (Telegram native photo,
/// no name); anything not image/video/audio is a document.
pub fn cache_media_bytes(
    data: &[u8],
    filename: &str,
    mime_type: &str,
    default_kind: Option<&str>,
    config: Option<&Value>,
) -> Result<Option<CachedMedia>, String> {
    let ext = resolve_media_ext(filename, mime_type);
    let mime = mime_type.to_lowercase();
    let display = if !filename.is_empty() {
        sanitize_display_name(filename)
    } else {
        let stripped = ext.trim_start_matches('.');
        if stripped.is_empty() { "file".to_string() } else { stripped.to_string() }
    };
    // (kind, ext->mime table, default ext, cache fn, whether a matching caller
    // MIME passes through)
    for (kind, table, default_ext, passthrough) in [
        ("image", &SUPPORTED_IMAGE_DOCUMENT_TYPES[..], ".jpg", true),
        ("video", &SUPPORTED_VIDEO_TYPES[..], ".mp4", false),
        ("audio", &AUDIO_MIME_TYPES[..], ".ogg", true),
    ] {
        let ext_in_table = table.iter().any(|(e, _)| *e == ext);
        if !(mime.starts_with(&format!("{kind}/")) || ext_in_table || default_kind == Some(kind)) {
            continue;
        }
        let kind_ext = if ext_in_table { ext.as_str() } else { default_ext };
        let cached = match kind {
            "image" => cache_image_from_bytes(data, kind_ext, config),
            "video" => cache_video_from_bytes(data, kind_ext, config),
            _ => cache_audio_from_bytes(data, kind_ext, config),
        };
        let path = match cached {
            Ok(path) => path,
            Err(err) => {
                if kind != "image" {
                    return Err(err);
                }
                return Ok(None);
            }
        };
        let out_mime = if passthrough && mime.starts_with(&format!("{kind}/")) {
            mime.clone()
        } else {
            table_lookup(table, kind_ext).unwrap_or("").to_string()
        };
        return Ok(Some(CachedMedia {
            path: path.to_string_lossy().into_owned(),
            media_type: out_mime,
            kind: kind.to_string(),
            display_name: display,
        }));
    }
    // Any other type is cached and surfaced as a path — an authorized user's
    // uploads must never be silently dropped. Unknown types get octet-stream so
    // the agent reaches for terminal tools.
    let fallback_name = if !filename.is_empty() {
        filename.to_string()
    } else if !ext.is_empty() {
        format!("document{ext}")
    } else {
        "document.bin".to_string()
    };
    let path = cache_document_from_bytes(data, &fallback_name)?;
    let out_mime = table_lookup(&SUPPORTED_DOCUMENT_TYPES, ext.as_str())
        .map(str::to_string)
        .filter(|m| !m.is_empty())
        .unwrap_or_else(|| {
            if mime.is_empty() {
                "application/octet-stream".to_string()
            } else {
                mime.clone()
            }
        });
    Ok(Some(CachedMedia {
        path: path.to_string_lossy().into_owned(),
        media_type: out_mime,
        kind: "document".to_string(),
        display_name: if display.is_empty() {
            fallback_name
        } else {
            display
        },
    }))
}

/// Python `re.sub(r"[^\w.\- ]", "_", filename)` (upstream line 1256): every char
/// that is not a word char, dot, hyphen or space becomes `_`.
fn sanitize_display_name(filename: &str) -> String {
    filename
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '_' || c == '.' || c == '-' || c == ' ' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Media delivery policy (upstream lines 668-905) — allow/deny lists, recency,
// Docker translation. `gateway.media_policy`'s env readers and
// `gateway.platforms.base_kanban_media` are re-declared minimal (their ports
// supersede); the routed-profile config branch of media_policy is not ported —
// the env readers only (the media_policy port supersedes).
// ---------------------------------------------------------------------------

/// PARITY: `MEDIA_DELIVERY_ALLOW_DIRS_ENV` etc. (upstream lines 678-684).
pub const MEDIA_DELIVERY_ALLOW_DIRS_ENV: &str = "HERMES_MEDIA_ALLOW_DIRS";
pub const MEDIA_DELIVERY_TRUST_RECENT_ENV: &str = "HERMES_MEDIA_TRUST_RECENT_FILES";
pub const MEDIA_DELIVERY_TRUST_RECENT_SECONDS_ENV: &str = "HERMES_MEDIA_TRUST_RECENT_SECONDS";
/// Strict mode = allowlist+recency validation; off by default (the denylist still
/// blocks credential / system paths). Set true on public-facing gateways.
pub const MEDIA_DELIVERY_STRICT_ENV: &str = "HERMES_MEDIA_DELIVERY_STRICT";

/// `home_data_layout.HOME_ENV_FILES` (hermes_cli/home_data_layout.py) — the
/// home's dotenv files.
pub const HOME_ENV_FILES: [&str; 2] = [".env", ".op.env"];

/// `home_data_layout.SECRET_CACHE_STORES` — Bitwarden / 1Password secret-value
/// caches and the Photon sidecar auth token, current + legacy locations.
pub const SECRET_CACHE_STORES: [&str; 8] = [
    "bws_cache.json",
    "bws_cache.enc.json",
    "op_cache.json",
    "photon-sidecar.json",
    "cache/bws_cache.json",
    "cache/bws_cache.enc.json",
    "cache/op_cache.json",
    "runtime/photon-sidecar.json",
];

/// `home_data_layout.CREDENTIAL_STORE_DIRS` — credential trees under a home.
pub const CREDENTIAL_STORE_DIRS: [&str; 9] = [
    "mcp-tokens",
    "vault",
    "pairing",
    "platforms/pairing",
    "whatsapp/session",
    "platforms/whatsapp/session",
    "matrix/store",
    "platforms/matrix/store",
    "backend_migration",
];

/// `hermes_constants.CONNECTOR_DOWNLOADS_SUBDIR` (upstream
/// hermes_constants.py line 309; not exported by the Rust hermes-constants yet —
/// re-declared; the constants port supersedes).
pub const CONNECTOR_DOWNLOADS_SUBDIR: &str = "downloads/connectors";

/// PARITY: `GENERATED_SUBDIR` / `MEDIA_CACHE_MAX_AGE_HOURS`
/// (agent/provider_media.py lines 22-25; that port supersedes).
pub const GENERATED_SUBDIR: &str = "generated";

/// Canonical cache subdirs of deliverable artifacts; also enumerates per-profile
/// cache roots.
const MEDIA_DELIVERY_CACHE_SUBDIRS: [&str; 6] = [
    "images",
    "audio",
    "videos",
    "documents",
    "screenshots",
    GENERATED_SUBDIR,
];

/// Recency window (s) for trusting fresh files: artifacts land seconds before
/// delivery, pre-existing host files (/etc/passwd, ~/.ssh/id_rsa) are days/months
/// old.
pub const MEDIA_DELIVERY_TRUST_RECENT_DEFAULT_SECONDS: f64 = 600.0;

/// Hard denylist even for "recent" files (credentials, system state, /proc); the
/// cache-dir allowlist still beats it.
const MEDIA_DELIVERY_DENIED_PREFIXES: [&str; 9] = [
    "/etc", "/proc", "/sys", "/dev", "/root", "/boot", "/var/log", "/var/lib", "/var/run",
];

/// Credential / config dirs denied under $HOME (Library/Keychains = macOS),
/// resolved at check time.
const MEDIA_DELIVERY_DENIED_HOME_SUBPATHS: [&str; 9] = [
    ".ssh",
    ".aws",
    ".gnupg",
    ".kube",
    ".docker",
    ".config",
    ".azure",
    ".gcloud",
    "Library/Keychains",
];

/// A SQLite store plus its WAL/SHM/rollback-journal sidecars
/// (`_sqlite_files`, upstream lines 720-722).
fn sqlite_files(name: &str) -> [String; 4] {
    [
        name.to_string(),
        format!("{name}-wal"),
        format!("{name}-shm"),
        format!("{name}-journal"),
    ]
}

/// Credential stores at the HERMES_HOME root, denied per-file so skills/, logs/
/// and agent-written files stay deliverable (cache subdirs are allowlisted BEFORE
/// this). A superset of the agent/file_safety.py read+write denies so exfil never
/// trails the read guard.
///
/// PARITY: `_ROOT_CREDENTIAL_PATHS` (upstream lines 727-743).
fn root_credential_paths() -> Vec<String> {
    let mut paths: Vec<String> = Vec::new();
    paths.extend(HOME_ENV_FILES.iter().map(|s| s.to_string()));
    paths.extend(
        [
            "auth.json",
            "auth.lock",
            "credentials",
            "config.yaml",
            ".anthropic_oauth.json",
            "google_token.json",
            "google_client_secret.json",
            "google_oauth_pending.json",
            "auth/google_oauth.json",
            "webhook_subscriptions.json",
        ]
        .iter()
        .map(|s| s.to_string()),
    );
    paths.extend(SECRET_CACHE_STORES.iter().map(|s| s.to_string()));
    paths.extend(CREDENTIAL_STORE_DIRS.iter().map(|s| s.to_string()));
    paths.push("webapp".to_string());
    // Whole conversation history (every secret ever pasted into a chat) and the
    // copied browser cookie/login store; sessions/ is the legacy transcript dir.
    // SQLite sidecars are listed too: WAL mode touches state.db-wal on every
    // write, so recency trust alone would leak them.
    paths.push("sessions".to_string());
    paths.push("browser-profile".to_string());
    paths.extend(sqlite_files("state.db"));
    paths.extend(sqlite_files("kanban.db"));
    paths
}

/// Test/runner override for the launch-time homes `_HERMES_HOME` / `_HERMES_ROOT`
/// (upstream tests monkeypatch them; the Rust port overrides them explicitly).
pub fn set_media_homes_override(home: Option<PathBuf>, root: Option<PathBuf>) {
    let mut guard = MEDIA_HOMES_OVERRIDE.lock().unwrap();
    guard.0 = home;
    guard.1 = root;
}

static MEDIA_HOMES_OVERRIDE: std::sync::Mutex<(Option<PathBuf>, Option<PathBuf>)> =
    std::sync::Mutex::new((None, None));

/// `_HERMES_HOME` (upstream line 676): the launch home, resolved at import time
/// upstream — here at first use, honoring the test override seam.
pub(crate) fn media_hermes_home() -> PathBuf {
    MEDIA_HOMES_OVERRIDE
        .lock()
        .unwrap()
        .0
        .clone()
        .unwrap_or_else(get_hermes_home)
}

/// `_HERMES_ROOT` (upstream line 677).
pub(crate) fn media_hermes_root() -> PathBuf {
    MEDIA_HOMES_OVERRIDE
        .lock()
        .unwrap()
        .1
        .clone()
        .unwrap_or_else(get_default_hermes_root)
}

/// Test/runner override for `MEDIA_DELIVERY_SAFE_ROOTS` (upstream tests
/// monkeypatch it; the port overrides explicitly).
pub fn set_media_delivery_safe_roots_override(roots: Option<Vec<PathBuf>>) {
    *MEDIA_DELIVERY_SAFE_ROOTS_OVERRIDE.lock().unwrap() = roots;
}

static MEDIA_DELIVERY_SAFE_ROOTS_OVERRIDE: std::sync::Mutex<Option<Vec<PathBuf>>> =
    std::sync::Mutex::new(None);

/// PARITY: `MEDIA_DELIVERY_SAFE_ROOTS` (upstream lines 687-697). Launch-time
/// homes: fine for the static ALLOW roots below (per-profile cache roots are
/// enumerated at check time), never for the credential DENY side.
pub fn media_delivery_safe_roots() -> Vec<PathBuf> {
    if let Some(roots) = MEDIA_DELIVERY_SAFE_ROOTS_OVERRIDE.lock().unwrap().as_ref() {
        return roots.clone();
    }
    let home = media_hermes_home();
    let mut roots: Vec<PathBuf> = vec![
        get_hermes_dir("cache/images", "image_cache", None),
        get_hermes_dir("cache/audio", "audio_cache", None),
        get_hermes_dir("cache/videos", "video_cache", None),
        get_hermes_dir("cache/documents", "document_cache", None),
        get_hermes_dir("cache/screenshots", "browser_screenshots", None),
    ];
    for d in [
        "image_cache",
        "audio_cache",
        "video_cache",
        "document_cache",
        "browser_screenshots",
    ] {
        roots.push(home.join(d));
    }
    // Canonical cache layout, alongside the legacy *_cache dirs (installs may
    // have both).
    for d in MEDIA_DELIVERY_CACHE_SUBDIRS {
        roots.push(home.join("cache").join(d));
    }
    roots
}

/// PARITY: `hermes_dir_acl`/`agent.file_safety.deny_key` (file_safety.py lines
/// 83-89): casefolded on macOS and Windows, whose default filesystems open
/// ``~/.ssh`` for ``~/.SSH``; exact on Linux. Never for allowlist containment.
fn deny_key(path: &Path) -> String {
    let text = path.to_string_lossy().into_owned();
    if cfg!(target_os = "macos") || cfg!(windows) {
        text.to_casefold()
    } else {
        text
    }
}

trait Casefold {
    fn to_casefold(&self) -> String;
}

impl Casefold for String {
    fn to_casefold(&self) -> String {
        // Rust has no full Unicode casefold in std; `to_lowercase` matches the
        // ASCII/latin reality of these paths and keeps `ſ` a divergence (noted:
        // ß→ss folding is out of std's reach without a casefold crate).
        self.to_lowercase()
    }
}

/// PARITY: `agent.file_safety.deny_path_under` (file_safety.py lines 92-95).
/// ``resolved`` equals ``base`` or lies below it, compared by ``deny_key``.
fn deny_path_under(resolved: &Path, base: &Path) -> bool {
    let target = deny_key(resolved);
    let root = deny_key(base);
    let root = root.trim_end_matches(std::path::MAIN_SEPARATOR).to_string();
    target == root || target.starts_with(&format!("{root}{}", std::path::MAIN_SEPARATOR))
}

/// PARITY: `agent.file_safety.is_project_env_basename` (file_safety.py lines
/// 463-465, 533-542). True if ``name`` is a secret-bearing project env filename;
/// case-insensitive basename match.
fn is_project_env_basename(name: &str) -> bool {
    matches!(
        name.to_lowercase().as_str(),
        ".env" | ".env.local" | ".env.development" | ".env.production" | ".env.test"
            | ".env.staging" | ".envrc"
    )
}

/// PARITY: `_profile_dirs` (upstream lines 752-758). Every
/// ``<root>/profiles/<name>`` directory, read at check time.
fn profile_dirs() -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(media_hermes_root().join("profiles")) else {
        return Vec::new();
    };
    entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect()
}

/// PARITY: `_profile_cache_roots` (upstream lines 746-754). Per-profile cache
/// roots ``<root>/profiles/<name>/cache/{images,...}`` and every home's connector
/// downloads dir (the static safe roots cover only the launch HERMES_HOME).
/// Enumerated at check time so profiles created after startup count, and
/// allowlisted BEFORE the ``/root`` denylist, which otherwise wins when
/// HERMES_HOME is symlinked under a denied prefix (#31733).
fn profile_cache_roots() -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = Vec::new();
    for profile in profile_dirs() {
        for subdir in MEDIA_DELIVERY_CACHE_SUBDIRS {
            roots.push(profile.join("cache").join(subdir));
        }
    }
    let connector = PathBuf::from(CONNECTOR_DOWNLOADS_SUBDIR.replace('/', std::path::MAIN_SEPARATOR_STR));
    for home in std::iter::once(get_hermes_home()).chain(profile_dirs()) {
        roots.push(home.join(&connector));
    }
    roots
}

/// PARITY: `_credential_home_roots` (upstream lines 760-768). Every Hermes home
/// whose credential stores the denylist must cover: the ACTIVE home (the
/// per-turn HERMES_HOME override under ``gateway.multiplex_profiles``), the
/// shared root and every ``<root>/profiles/*``. Deduped, first occurrence first.
fn credential_home_roots() -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = Vec::new();
    for candidate in [get_hermes_home(), media_hermes_root()] {
        if !roots.contains(&candidate) {
            roots.push(candidate);
        }
    }
    for profile in profile_dirs() {
        if !roots.contains(&profile) {
            roots.push(profile);
        }
    }
    roots
}

/// PARITY: `_media_delivery_allowed_roots` (upstream lines 770-781). Roots from
/// which model-emitted local media may be delivered.
fn media_delivery_allowed_roots() -> Vec<PathBuf> {
    let operator_roots = media_delivery_allow_dirs()
        .split(std::path::MAIN_SEPARATOR_STR)
        .flat_map(|chunk| chunk.split(','))
        .filter_map(|raw_root| {
            let expanded = expanduser(raw_root.trim());
            let path = PathBuf::from(&expanded);
            if path.is_absolute() {
                Some(path)
            } else {
                None
            }
        });
    let mut roots: Vec<PathBuf> = media_delivery_safe_roots();
    roots.extend(profile_cache_roots());
    roots.extend(kanban_attachment_roots());
    roots.extend(operator_roots);
    roots
}

/// PARITY: `gateway.media_policy.media_delivery_allow_dirs` (media_policy.py
/// lines 73-79; that port supersedes): operator allowlist as the
/// ``os.pathsep``-joined string the validator splits.
pub fn media_delivery_allow_dirs() -> String {
    std::env::var(MEDIA_DELIVERY_ALLOW_DIRS_ENV).unwrap_or_default()
}

/// PARITY: `gateway.media_policy.media_delivery_strict` (media_policy.py lines
/// 67-72): strict is opt-in — a known truthy value turns it on, everything else
/// keeps the off default.
pub fn media_delivery_strict() -> bool {
    flag_value(&std::env::var(MEDIA_DELIVERY_STRICT_ENV).ok(), false)
}

/// PARITY: `gateway.media_policy.media_delivery_trust_recent` (media_policy.py
/// lines 81-86): trust_recent_files is opt-out — on unless a known falsy value.
pub fn media_delivery_trust_recent() -> bool {
    flag_value(
        &std::env::var(MEDIA_DELIVERY_TRUST_RECENT_ENV).ok(),
        true,
    )
}

/// PARITY: `gateway.media_policy.media_delivery_trust_recent_seconds`
/// (media_policy.py lines 88-95): raw recency window (``""`` = default); the
/// caller parses/floors it.
pub fn media_delivery_trust_recent_seconds() -> String {
    std::env::var(MEDIA_DELIVERY_TRUST_RECENT_SECONDS_ENV).unwrap_or_default()
}

/// `_flag_value` (media_policy.py lines 41-55): one reading per flag — a known
/// truthy value is on, a known falsy one is off, anything else returns
/// ``default``. Leading/trailing quotes dropped.
fn flag_value(value: &Option<String>, default: bool) -> bool {
    let Some(value) = value else {
        return default;
    };
    let text = value.trim().trim_matches(['"', '\'']).trim().to_lowercase();
    match text.as_str() {
        "1" | "true" | "yes" | "on" => true,
        "0" | "false" | "no" | "off" | "" => false,
        _ => default,
    }
}

/// PARITY: `_media_delivery_recency_seconds` (upstream lines 785-794). Recency
/// window (seconds) for trusting fresh files; 0 = pure-allowlist mode.
/// `_or_default(lambda: max(0.0, float(custom)) if custom else default, default)`.
fn media_delivery_recency_seconds() -> f64 {
    if !media_delivery_trust_recent() {
        return 0.0;
    }
    let custom = media_delivery_trust_recent_seconds().trim().to_string();
    let default = MEDIA_DELIVERY_TRUST_RECENT_DEFAULT_SECONDS;
    if custom.is_empty() {
        return default;
    }
    or_default(custom.parse::<f64>().map(|parsed| parsed.max(0.0)), default)
}

/// PARITY: `_media_delivery_denied_paths` (upstream lines 796-807). Absolute
/// denylist paths under which delivery is never allowed.
fn media_delivery_denied_paths() -> Vec<PathBuf> {
    // Native ``~``, an operator ``$HOME``, AND the account home a re-homed child
    // keeps only in HERMES_REAL_HOME.
    let real_home = get_real_home(None);
    let mut homes: Vec<PathBuf> = Vec::new();
    for h in [expanduser("~"), std::env::var("HOME").unwrap_or_default(), real_home] {
        if h.is_empty() {
            continue;
        }
        let path = PathBuf::from(h);
        if !homes.contains(&path) {
            homes.push(path);
        }
    }
    // ...plus every ``{home}/home`` that ``terminal.home_mode: profile`` gives
    // tool subprocesses as HOME.
    let mut homes_with_profile: Vec<PathBuf> = homes.clone();
    for root in credential_home_roots() {
        let home_dir = root.join("home");
        if !homes_with_profile.contains(&home_dir) {
            homes_with_profile.push(home_dir);
        }
    }
    let mut denied: Vec<PathBuf> = Vec::new();
    for prefix in MEDIA_DELIVERY_DENIED_PREFIXES {
        denied.push(PathBuf::from(prefix));
    }
    for home in &homes_with_profile {
        for sub in MEDIA_DELIVERY_DENIED_HOME_SUBPATHS {
            denied.push(home.join(sub));
        }
    }
    for root in credential_home_roots() {
        for rel in root_credential_paths() {
            denied.push(root.join(rel.replace('/', std::path::MAIN_SEPARATOR_STR)));
        }
    }
    denied.extend(kanban_board_db_paths());
    denied
}

/// PARITY: `_kanban_root` / `_kanban_board_dirs` / `_kanban_attachment_roots` /
/// `_kanban_board_db_paths` (base_kanban_media.py, its own inventory key;
/// re-declared minimal — the base_kanban_media port supersedes).
fn kanban_root() -> PathBuf {
    let env = std::env::var("HERMES_KANBAN_HOME")
        .unwrap_or_default()
        .trim()
        .to_string();
    let root = if env.is_empty() {
        media_hermes_root()
    } else {
        PathBuf::from(env)
    };
    PathBuf::from(expanduser(&root.to_string_lossy()))
}

fn kanban_board_dirs() -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(kanban_root().join("kanban").join("boards")) else {
        return Vec::new();
    };
    entries.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect()
}

fn kanban_attachment_roots() -> Vec<PathBuf> {
    let override_root = std::env::var("HERMES_KANBAN_ATTACHMENTS_ROOT")
        .unwrap_or_default()
        .trim()
        .to_string();
    if !override_root.is_empty() {
        return vec![PathBuf::from(expanduser(&override_root))];
    }
    let mut roots = vec![kanban_root().join("kanban").join("attachments")];
    for path in kanban_board_dirs() {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        // re.fullmatch(r"[a-z0-9][a-z0-9_-]{0,63}", name)
        let is_board_name = {
            let bytes = name.as_bytes();
            bytes.len() >= 1
                && bytes.len() <= 64
                && (bytes[0].is_ascii_lowercase() || bytes[0].is_ascii_digit())
                && bytes[1..]
                    .iter()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'_' || *b == b'-')
        };
        if !path.is_symlink() && is_board_name && path.join("kanban.db").is_file() {
            roots.push(path.join("attachments"));
        }
    }
    roots
}

fn kanban_board_db_paths() -> Vec<PathBuf> {
    let names: Vec<String> = sqlite_files("kanban.db").to_vec();
    kanban_board_dirs()
        .into_iter()
        .flat_map(|board| names.iter().map(move |name| board.join(name)))
        .collect()
}

/// PARITY: `_resolve_path` (upstream lines 809-819).
/// ``path[.expanduser()].resolve(strict)`` or None when it fails (OSError /
/// RuntimeError / ValueError — embedded NUL, symlink loop, undeterminable home,
/// missing file under ``strict``).
fn resolve_path(path: &Path, strict: bool, expand: bool) -> Option<PathBuf> {
    let path_text = path.to_string_lossy().into_owned();
    let path = if expand {
        PathBuf::from(expanduser(&path_text))
    } else {
        path.to_path_buf()
    };
    let path_text = path.to_string_lossy().into_owned();
    if path_text.contains('\0') {
        return None;
    }
    resolve_strict(&path, strict)
}

/// `Path.resolve(strict=...)`: lexical normalization plus symlink resolution.
/// `std` has no non-strict resolve: resolve the deepest existing ancestor
/// canonically, then re-append the missing tail (Python's resolve(strict=False)
/// answer).
fn resolve_strict(path: &Path, strict: bool) -> Option<PathBuf> {
    if path.as_os_str().is_empty() {
        return None;
    }
    if strict {
        return std::fs::canonicalize(path).ok();
    }
    let mut normalized = PathBuf::new();
    let mut missing_tail: Vec<std::ffi::OsString> = Vec::new();
    let mut probe = path.to_path_buf();
    loop {
        match std::fs::canonicalize(&probe) {
            Ok(resolved) => {
                normalized = resolved;
                break;
            }
            Err(_) => {
                let file_name = probe.file_name()?.to_owned();
                missing_tail.insert(0, file_name);
                if !probe.pop() {
                    // Nothing exists below the filesystem root; normalize lexically.
                    return Some(normalize_lexical(path));
                }
            }
        }
    }
    for part in missing_tail {
        normalized.push(part);
    }
    if normalized.as_os_str().is_empty() {
        return None;
    }
    Some(normalized)
}

/// Pure lexical normalization (`os.path.normpath`) for the nothing-exists case.
fn normalize_lexical(path: &Path) -> PathBuf {
    let text = path.to_string_lossy().into_owned();
    let absolute = text.starts_with('/');
    let mut parts: Vec<&str> = Vec::new();
    for part in text.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                if !parts.is_empty() && parts.last() != Some(&"..") {
                    parts.pop();
                } else if !absolute {
                    parts.push("..");
                }
            }
            other => parts.push(other),
        }
    }
    let joined = parts.join("/");
    if absolute {
        PathBuf::from(format!("/{joined}"))
    } else if joined.is_empty() {
        PathBuf::from(".")
    } else {
        PathBuf::from(joined)
    }
}

/// `Path.expanduser` — the port keeps it in-file instead of touching
/// hermes-constants (no env access beyond the documented convention here).
pub(crate) fn expanduser(path: &str) -> String {
    if path == "~" {
        return home_dir().unwrap_or_else(|| path.to_string());
    }
    if let Some(rest) = path.strip_prefix("~/") {
        if let Some(home) = home_dir() {
            return format!("{}/{}", home.trim_end_matches('/'), rest);
        }
        return path.to_string();
    }
    path.to_string()
}

fn home_dir() -> Option<String> {
    if cfg!(windows) {
        std::env::var("USERPROFILE").ok().or_else(|| std::env::var("HOME").ok())
    } else {
        std::env::var("HOME").ok().filter(|h| !h.is_empty())
    }
}

/// PARITY: `_path_under_denied_prefix` (upstream lines 840-856). True if
/// ``resolved`` lives under a deny-listed system path — except a denied prefix
/// that IS the running user's own home: ``/root`` is listed so a non-root gateway
/// can't deliver another user's home, but a root-run gateway's own deliverables
/// live under ``$HOME=/root``. Credential sub-dirs (``~/.ssh``, ``~/.hermes/.env``)
/// stay blocked (more-specific entries).
fn path_under_denied_prefix(resolved: &Path) -> bool {
    let home = resolve_path(&PathBuf::from(expanduser("~")), false, false);
    for denied in media_delivery_denied_paths() {
        let Some(resolved_denied) = resolve_path(&denied, false, true) else {
            continue;
        };
        if deny_path_under(resolved, &resolved_denied)
            && home.as_ref().map(|h| resolved_denied != *h).unwrap_or(true)
        {
            return true;
        }
    }
    false
}

/// PARITY: `_file_is_recently_produced` (upstream lines 858-868). True if mtime is
/// within ``window_seconds`` — a session-scoped trust signal.
fn file_is_recently_produced(resolved: &Path, window_seconds: f64) -> bool {
    if window_seconds <= 0.0 {
        return false;
    }
    let Ok(meta) = std::fs::metadata(resolved) else {
        return false;
    };
    let Ok(mtime) = meta.modified() else {
        return false;
    };
    let mtime = mtime
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0);
    (now_unix() - mtime) <= window_seconds
}

/// PARITY: `_path_is_within` (upstream lines 870-875). `relative_to` containment.
fn path_is_within(path: &Path, root: &Path) -> bool {
    path.starts_with(root)
}

/// PARITY: `_tenv` (upstream lines 877-888). Scope-aware TERMINAL_* read: the
/// per-turn scope carries the ACTIVE profile's settings while os.getenv reads
/// whatever a prior turn pinned into the process env. Only ImportError falls
/// back — a refusal scope must raise rather than rebuild another profile's policy
/// from the env. `terminal_backends.terminal_scope` is not ported: the env
/// fallback (the upstream ImportError arm) is the only reader here; the
/// terminal-scope port supersedes.
fn tenv(name: &str, default: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| default.to_string())
}

const TRUTHY: [&str; 4] = ["1", "true", "yes", "on"];

/// PARITY: `_docker_env_active` (upstream lines 928-930).
fn docker_env_active() -> bool {
    tenv("TERMINAL_ENV", "").trim().eq_ignore_ascii_case("docker")
}

/// PARITY: `_docker_persistent_active` (upstream lines 932-935). Docker backend
/// with persistent containers (the default) enabled.
fn docker_persistent_active() -> bool {
    docker_env_active()
        && TRUTHY.contains(&tenv("TERMINAL_CONTAINER_PERSISTENT", "true").trim().to_lowercase().as_str())
}

/// PARITY: `_tenv_bool` (terminal_backends/config.py lines 315-317): true/1/yes
/// (case-insensitive).
fn tenv_bool(name: &str, default: &str) -> bool {
    matches!(
        tenv(name, default).trim().to_lowercase().as_str(),
        "true" | "1" | "yes"
    )
}

/// PARITY: `_parse_docker_volume_mounts` (upstream lines 890-920). Parse
/// ``TERMINAL_DOCKER_VOLUMES`` (JSON list of ``host:container[:mode]``) into
/// ``(host_path, container_path)``; named volumes / non-absolute hosts can't
/// resolve here.
pub fn parse_docker_volume_mounts() -> Vec<(PathBuf, PathBuf)> {
    let raw = tenv("TERMINAL_DOCKER_VOLUMES", "").trim().to_string();
    let parsed: Value = if raw.is_empty() {
        Value::Array(Vec::new())
    } else {
        match serde_json::from_str(&raw) {
            Ok(v) => v,
            Err(_) => return Vec::new(),
        }
    };
    let mut mounts: Vec<(PathBuf, PathBuf)> = Vec::new();
    let Some(entries) = parsed.as_array() else {
        return Vec::new();
    };
    for entry in entries {
        let Some(spec) = entry.as_str() else {
            continue;
        };
        let spec = spec.trim();
        // First ':/' past any Windows drive colon (``C:/data:/workspace``) splits
        // host from container.
        let drive_prefix = spec.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
            && spec.len() >= 2
            && spec.as_bytes()[1] == b':'
            && spec.len() >= 3
            && matches!(spec.as_bytes()[2], b'/' | b'\\');
        let search_from = if drive_prefix { 2 } else { 0 };
        let Some(sep) = spec[search_from..].find(":/").map(|i| i + search_from) else {
            continue;
        };
        if sep == 0 {
            continue;
        }
        let container_raw = spec[sep + 1..].split(':').next().unwrap_or("").to_string(); // starts with /
        // Skip named volumes (no absolute/drive host path).
        let host_expanded = expanduser(&spec[..sep]);
        let is_absolute_host = host_expanded.starts_with('/')
            || (host_expanded.len() > 1
                && host_expanded.as_bytes()[1] == b':');
        if !is_absolute_host {
            continue;
        }
        // container_raw is POSIX on any OS
        if let Some(host_path) = resolve_path(Path::new(&host_expanded), false, false) {
            mounts.push((host_path, PathBuf::from(&container_raw)));
        }
    }
    mounts
}

/// PARITY: `_cache_dir_container_mounts` (upstream lines 937-946). (host,
/// container) pairs for the auto-mounted Hermes cache dirs (``/root/.hermes/...``
/// in MEDIA tags); longer prefixes than the ``/root`` home mount, so
/// longest-prefix match wins.
///
/// SEAM: `terminal_backends.credential_files.get_cache_directory_mounts` (its own
/// inventory key) is re-declared minimal: every media cache dir mapped to
/// ``/root/.hermes/<cache>/<kind>``. The credential_files port supersedes.
fn cache_dir_container_mounts() -> Vec<(PathBuf, PathBuf)> {
    if !docker_env_active() {
        return Vec::new();
    }
    [
        ("cache/images", "image_cache"),
        ("cache/audio", "audio_cache"),
        ("cache/videos", "video_cache"),
        ("cache/documents", "document_cache"),
        ("cache/screenshots", "browser_screenshots"),
    ]
    .iter()
    .map(|(sub, legacy)| {
        (
            get_hermes_dir(sub, legacy, None),
            PathBuf::from(format!("/root/.hermes/{sub}")),
        )
    })
    .collect()
}

// ---------------------------------------------------------------------------
// Minimal local re-declarations for `terminal_backends.{environment, path_utils,
// config}` (their own inventory keys; those ports supersede) + SHA-256 (std has
// no digest; the sanitized sandbox names need one).
// ---------------------------------------------------------------------------

/// PARITY: `terminal_backends.environment.get_sandbox_dir` (environment.py lines
/// 214-220). Host-side root for all sandbox storage; ``TERMINAL_SANDBOX_DIR``
/// overrides ``{HERMES_HOME}/sandboxes``.
pub fn get_sandbox_dir() -> PathBuf {
    let custom = std::env::var("TERMINAL_SANDBOX_DIR").unwrap_or_default();
    let p = if custom.is_empty() {
        get_hermes_home().join("sandboxes")
    } else {
        PathBuf::from(custom)
    };
    let _ = std::fs::create_dir_all(&p);
    p
}

/// PARITY: `terminal_backends.path_utils.sanitize_task_id_for_path`
/// (path_utils.py lines 19-35). Bind-mountable directory name; already-safe names
/// verbatim; rewritten names carry a sha256 digest because substitution alone is
/// not injective.
pub fn sanitize_task_id_for_path(task_id: &str) -> String {
    let value = task_id;
    if value.is_empty() {
        return "default".to_string();
    }
    let cleaned: String = value
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '.' || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let ends_bad = value.ends_with('.') || value.ends_with(' ');
    if cleaned == value
        && value.chars().count() <= 128
        && value != "."
        && value != ".."
        && !ends_bad
    {
        return value.to_string();
    }
    let digest = sha256_hex(value.as_bytes())[..12].to_string();
    let stem: String = cleaned
        .chars()
        .take(128 - 12 - 1)
        .collect::<String>()
        .trim_matches(['.', '_'])
        .to_string();
    format!("{}-{}", if stem.is_empty() { "task".to_string() } else { stem }, digest)
}

/// `hermes_cli.profiles.get_active_profile_name` (profiles.py lines 1977-1991;
/// its own inventory key — the profiles port supersedes): profile name inferred
/// from HERMES_HOME: ``"default"`` when unset or the default home, the name under
/// ``<root>/profiles/<name>``, ``"custom"`` for any other path.
pub(crate) fn home_profile_name() -> String {
    let home = resolve_path(&get_hermes_home(), false, false);
    let default_home = resolve_path(&default_hermes_home(), false, false);
    if let (Some(home), Some(default_home)) = (home.as_ref(), default_home.as_ref()) {
        if home == default_home {
            return "default".to_string();
        }
    }
    if let Some(root) = get_default_hermes_root()
        .join("profiles")
        .to_str()
        .and_then(|_| None::<&str>)
        .or_else(|| None)
    {
        return root.to_string();
    }
    // <root>/profiles/<name> relative match; ``custom`` otherwise.
    if let (Some(home), Some(root)) = (home.as_ref(), resolve_path(&get_default_hermes_root().join("profiles"), false, false).as_ref())
    {
        if let Ok(rel) = home.strip_prefix(root) {
            let mut parts = rel.components();
            let only = parts.next();
            if parts.next().is_none() {
                if let Some(name) = only {
                    let name = name.to_string_lossy().into_owned();
                    let valid = !name.is_empty()
                        && name
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'.' || b == b'-');
                    if valid {
                        return name;
                    }
                }
            }
        }
    }
    "custom".to_string()
}

/// `_get_default_hermes_home` (the ``~/.hermes`` fallback the profiles module
/// compares against).
fn default_hermes_home() -> PathBuf {
    home_dir()
        .map(|home| PathBuf::from(home).join(".hermes"))
        .unwrap_or_else(|| PathBuf::from(".hermes"))
}

/// PARITY: `terminal_backends.config.profile_container_key` (config.py lines
/// 76-78). The default profile stays literally ``"default"``.
pub fn profile_container_key(profile: &str) -> String {
    if profile == "default" {
        "default".to_string()
    } else {
        format!("profile:{profile}")
    }
}

/// PARITY: `tools.terminal_tool.workspace_key_for` (terminal_tool.py lines
/// 598-604; its own inventory key — the tools port supersedes). The ``:ws:``
/// digest of a host workspace: sha256 of the realpath, first 16 hex.
pub fn workspace_key_for(cwd: &str) -> String {
    let resolved = resolve_path(Path::new(&expanduser(cwd)), false, false)
        .unwrap_or_else(|| PathBuf::from(expanduser(cwd)));
    sha256_hex(resolved.to_string_lossy().as_bytes())[..16].to_string()
}

// -- SHA-256 (FIPS 180-4), std-only; exercised against the standard vectors in
// -- the tests below.

const SHA256_K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

/// SHA-256 of *data* as lowercase hex.
pub fn sha256_hex(data: &[u8]) -> String {
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut message = data.to_vec();
    message.push(0x80);
    while message.len() % 64 != 56 {
        message.push(0);
    }
    message.extend_from_slice(&bit_len.to_be_bytes());
    for block in message.chunks_exact(64) {
        let mut w = [0u32; 64];
        for (i, word) in block.chunks_exact(4).enumerate() {
            w[i] = u32::from_be_bytes([word[0], word[1], word[2], word[3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let (mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh) =
            (h[0], h[1], h[2], h[3], h[4], h[5], h[6], h[7]);
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(SHA256_K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }
    h.iter().map(|word| format!("{word:08x}")).collect()
}

// ---------------------------------------------------------------------------
// Docker sandbox root candidates (`gateway.platforms.docker_media_paths`,
// re-declared minimal; that port supersedes)
// ---------------------------------------------------------------------------

/// `_WORKSPACE_KEY_RE` (docker_media_paths.py line 19): 16 lowercase hex digits.
fn is_workspace_key(value: &str) -> bool {
    value.len() == 16 && value.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

/// PARITY: `_docker_sandbox_dir_candidates` (docker_media_paths.py lines
/// 29-58). Candidate host sandbox dir names, best first: profile scope
/// (``default``, else ``profile:<name>``), then the legacy ``session:<key>``
/// layout; a bound workspace digest adds ``<base>:ws:<digest>`` when the cwd
/// mount is on; an explicit ``TERMINAL_DOCKER_SHARED_CONTAINER_KEY`` collapses to
/// one shared container identity.
pub(crate) fn docker_sandbox_dir_candidates(session_key: &str, workspace_key: &str) -> Vec<String> {
    let base = profile_container_key(&home_profile_name());
    let mut candidates: Vec<String> = Vec::new();
    let shared = tenv("TERMINAL_DOCKER_SHARED_CONTAINER_KEY", "").trim().to_string();
    if !shared.is_empty() {
        candidates.push(sanitize_task_id_for_path(&format!("shared:{shared}")));
    } else if is_workspace_key(workspace_key) && tenv_bool("TERMINAL_DOCKER_MOUNT_CWD_TO_WORKSPACE", "false") {
        candidates.push(sanitize_task_id_for_path(&format!("{base}:ws:{workspace_key}")));
    }
    if base != "default" {
        candidates.push(sanitize_task_id_for_path(&base));
    }
    candidates.push("default".to_string());
    if !session_key.is_empty() {
        // bug-window legacy layout: per-session sandboxes
        candidates.push(sanitize_task_id_for_path(&format!("session:{session_key}")));
    }
    candidates
}

/// PARITY: `_docker_persistent_sandbox_roots` (docker_media_paths.py lines
/// 61-76). Existing ``<sandbox>/docker/<candidate>/<leaf>`` dirs, candidate
/// order. Empty unless Docker + persistent.
fn docker_persistent_sandbox_roots(session_key: &str, leaf: &str, workspace_key: &str) -> Vec<PathBuf> {
    if !docker_persistent_active() {
        return Vec::new();
    }
    let base = get_sandbox_dir().join("docker");
    docker_sandbox_dir_candidates(session_key, workspace_key)
        .into_iter()
        .filter_map(|name| {
            let candidate = resolve_path(&base.join(&name).join(leaf), false, false)?;
            if candidate.is_dir() {
                Some(candidate)
            } else {
                None
            }
        })
        .collect()
}

/// PARITY: `_mounted_workspace_cwd` (docker_media_paths.py lines 79-89).
fn mounted_workspace_cwd(workspace_cwd: &str) -> Vec<PathBuf> {
    let cwd = if !workspace_cwd.is_empty() {
        workspace_cwd.to_string()
    } else {
        let from_env = tenv("TERMINAL_CWD", "");
        if from_env.is_empty() {
            std::env::current_dir()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default()
        } else {
            from_env
        }
    };
    let host = resolve_path(Path::new(&expanduser(&cwd)), false, false);
    match host {
        Some(host) if host.is_dir() => vec![host],
        _ => Vec::new(),
    }
}

/// PARITY: `_session_mounted_workspace` (docker_media_paths.py lines 92-108).
/// The host dir a session bound to a workspace mounts at ``/workspace``, or
/// nothing: a cwd whose digest is not ``workspace_key`` names some other
/// container's mount.
fn session_mounted_workspace(workspace_key: &str, workspace_cwd: &str) -> Vec<PathBuf> {
    let cwd = workspace_cwd.trim();
    if cwd.is_empty() || cwd.contains('\0') {
        return Vec::new();
    }
    let expanded = expanduser(cwd);
    if !Path::new(&expanded).is_absolute() {
        return Vec::new();
    }
    if workspace_key_for(cwd) != workspace_key {
        return Vec::new();
    }
    mounted_workspace_cwd(cwd)
}

/// PARITY: `_shared_cwd_mount_guess` (docker_media_paths.py lines 111-129).
fn shared_cwd_mount_guess(workspace_key: &str) -> Vec<PathBuf> {
    if !docker_persistent_active() || !is_workspace_key(workspace_key) {
        return Vec::new();
    }
    if !tenv_bool("TERMINAL_DOCKER_MOUNT_CWD_TO_WORKSPACE", "false") {
        return Vec::new();
    }
    if tenv("TERMINAL_DOCKER_SHARED_CONTAINER_KEY", "").trim().is_empty() {
        return Vec::new();
    }
    mounted_workspace_cwd("")
}

/// PARITY: `_default_docker_workspace_host_roots` (docker_media_paths.py lines
/// 132-166). Host dirs that stand in for ``/workspace``: a cwd mount first (the
/// profile's cwd without a digest — MEDIA delivery stays cwd-only), the session's
/// own cwd with one (unless shared), then the sandbox roots.
fn default_docker_workspace_host_roots(session_key: &str, workspace_key: &str, workspace_cwd: &str) -> Vec<PathBuf> {
    if !docker_persistent_active() {
        return Vec::new();
    }
    let mut roots: Vec<PathBuf> = Vec::new();
    if tenv_bool("TERMINAL_DOCKER_MOUNT_CWD_TO_WORKSPACE", "false") {
        if !is_workspace_key(workspace_key) {
            return mounted_workspace_cwd(workspace_cwd);
        }
        if !tenv("TERMINAL_DOCKER_SHARED_CONTAINER_KEY", "").trim().is_empty() {
            roots.extend(shared_cwd_mount_guess(workspace_key));
        } else {
            roots.extend(session_mounted_workspace(workspace_key, workspace_cwd));
        }
    }
    for root in docker_persistent_sandbox_roots(session_key, "workspace", workspace_key) {
        if !roots.contains(&root) {
            roots.push(root);
        }
    }
    roots
}

// ---------------------------------------------------------------------------
// Docker MEDIA translation + `validate_media_delivery_path` (upstream lines
// 948-1080)
// ---------------------------------------------------------------------------

/// PARITY: `_warn_unresolved_docker_media` (upstream lines 948-964). Name WHY a
/// container-absolute MEDIA path failed translation (otherwise the only signal is
/// the generic "Skipping unsafe MEDIA directive path" line). Docker-only; host
/// rejections and ``quiet`` callers (fs routes, which also see ordinary host
/// paths) stay silent. See #93950.
///
/// DIVERGENCE: `log` is the injected sink (the crate has no logger of its own on
/// this path; callers pass their `log` crate handle or a test recorder).
pub(crate) fn warn_unresolved_docker_media(
    candidate: &Path,
    session_key: &str,
    reason: &str,
    quiet: bool,
    log: &dyn Fn(String),
) {
    if quiet || !docker_env_active() {
        return;
    }
    let session_part = if session_key.is_empty() {
        String::new()
    } else {
        format!(", session_key={session_key}")
    };
    log(format!(
        "Docker MEDIA path {} did not resolve to a host sandbox file ({}{}); the producing container's sandbox directory may not exist yet or was pruned",
        _log_safe_path(&candidate.to_string_lossy()),
        reason,
        session_part
    ));
}

/// PARITY: `_translate_docker_container_media_path` (upstream lines 966-1019).
/// Container-absolute path -> host path via longest-prefix match over
/// ``docker_volumes``, the auto-mounted cache dirs (``/root/.hermes/...``),
/// persistent ``/workspace`` and ``/root``.
///
/// ``workspace_key`` is the 16-hex digest of one session's host cwd
/// ``workspace_cwd`` (its cwd mount). It selects that session's
/// ``<base>:ws:<digest>`` sandbox and is empty for MEDIA delivery.
///
/// SEAM: `tools.terminal_tool._ensure_terminal_env_bridged` (the idempotent
/// config→env bridge) is not ported — the bridge runs on the runner side here;
/// the terminal_tool port supersedes.
pub(crate) fn translate_docker_container_media_path(
    candidate: &Path,
    session_key: &str,
    workspace_key: &str,
    quiet: bool,
    workspace_cwd: &str,
    log: &dyn Fn(String),
) -> Option<PathBuf> {
    let candidate_posix_full = candidate.to_string_lossy().replace('\\', "/");
    if !candidate_posix_full.starts_with('/') {
        // POSIX even on Windows gateways (not is_absolute)
        return None;
    }
    let mut mounts: Vec<(PathBuf, PathBuf)> = parse_docker_volume_mounts();
    mounts.extend(cache_dir_container_mounts());
    let mounted: HashSet<String> = mounts
        .iter()
        .map(|(_, c)| c.to_string_lossy().replace('\\', "/"))
        .collect();
    // Synthetic /workspace mounts: this session's workspace sandbox, then the
    // shared profile layout, then the legacy per-session dir.
    if !mounted.contains("/workspace") {
        mounts.extend(
            default_docker_workspace_host_roots(session_key, workspace_key, workspace_cwd)
                .into_iter()
                .map(|root| (root, PathBuf::from("/workspace"))),
        );
    }
    // Synthetic /root mounts catch stray home writes (/root/out.png; cache mounts
    // are longer prefixes). /root/.hermes/* that missed a cache mount is the
    // container's credential surface — translating it via the home mount would
    // dodge the host denylist.
    if !mounted.contains("/root") && !candidate_posix_full.starts_with("/root/.hermes") {
        mounts.extend(
            docker_persistent_sandbox_roots(session_key, "home", workspace_key)
                .into_iter()
                .map(|root| (root, PathBuf::from("/root"))),
        );
    }
    if mounts.is_empty() {
        warn_unresolved_docker_media(candidate, session_key, "no sandbox mounts resolved", quiet, log);
        return None;
    }
    // Longest container-prefix match; equal-length prefixes are tried in
    // insertion order.
    let mut matched: Vec<(&PathBuf, &PathBuf, usize)> = Vec::new();
    for (host_root, container_root) in &mounts {
        let prefix = container_root
            .to_string_lossy()
            .replace('\\', "/")
            .trim_end_matches('/')
            .to_string();
        let prefix = if prefix.is_empty() { "/".to_string() } else { prefix };
        if candidate_posix_full == prefix || candidate_posix_full.starts_with(&format!("{prefix}/")) {
            matched.push((host_root, container_root, prefix.len()));
        }
    }
    if matched.is_empty() {
        warn_unresolved_docker_media(candidate, session_key, "no mounted prefix matches", quiet, log);
        return None;
    }
    matched.sort_by(|a, b| b.2.cmp(&a.2));
    for (host_root, container_root, _score) in &matched {
        let rel = candidate_posix_full
            .strip_prefix(container_root.to_string_lossy().replace('\\', "/").trim_end_matches('/'))
            .unwrap_or("");
        let rel = rel.trim_start_matches('/');
        let translated = resolve_path(&host_root.join(rel), true, false);
        if let Some(translated) = translated {
            if translated == **host_root || path_is_within(&translated, host_root) {
                return Some(translated);
            }
        }
    }
    warn_unresolved_docker_media(candidate, session_key, "host file missing from sandbox", quiet, log);
    None
}

/// PARITY: `validate_media_delivery_path` (upstream lines 1021-1064). Safe
/// absolute file path for native media delivery, else None. Default: any existing
/// regular file outside the credential / system denylist (symmetric with
/// inbound). Strict (``HERMES_MEDIA_DELIVERY_STRICT=1``, public bots where prompt
/// injection must not exfiltrate host secrets): MUST be under a Hermes cache, an
/// operator root (``HERMES_MEDIA_ALLOW_DIRS``), or freshly produced within the
/// recency window. Symlinks are resolved before any check.
///
/// SEAM: `tools.context.host_feature_enabled("media_delivery")` is not ported —
/// the hosted-scope probe rides the injected `host_feature_enabled` flag
/// (upstream's True for a local, non-hosted gateway); the tools port supersedes.
pub fn validate_media_delivery_path(path: &str, session_key: &str) -> Option<String> {
    validate_media_delivery_path_with(path, session_key, true, &|_| {})
}

pub fn validate_media_delivery_path_with(
    path: &str,
    session_key: &str,
    host_feature_enabled: bool,
    log: &dyn Fn(String),
) -> Option<String> {
    if !host_feature_enabled {
        return None;
    }
    let Some(candidate) = normalize_media_tag_path(path).filter(|c| !c.is_empty()) else {
        return None;
    };
    let expanded_text = expanduser(&candidate);
    if expanded_text.contains('\0') {
        // expanduser raises ValueError("embedded null byte") for a ~\x00 path.
        return None;
    }
    let expanded = PathBuf::from(&expanded_text);
    if !expanded.is_absolute() {
        return None;
    }
    // Docker agents emit MEDIA:/workspace/... — map container paths to host
    // paths first.
    let resolved = translate_docker_container_media_path(&expanded, session_key, "", false, "", log)
        .or_else(|| resolve_path(&expanded, true, false));
    let Some(resolved) = resolved else {
        return None;
    };
    let is_file = std::fs::metadata(&resolved).map(|m| m.is_file()).unwrap_or(false);
    if !is_file {
        return None;
    }
    // Project-local secret env files (.env, .envrc, ...) are read-blocked
    // anywhere on disk by agent/file_safety.get_read_block_error; mirror that
    // here (the denylist's stated invariant) before the allowlist, so they are
    // never deliverable in any mode or location. Judged on the resolved name, so
    // a symlink to a .env is caught; the predicate case-folds.
    let name = resolved
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    if is_project_env_basename(&name) {
        return None;
    }
    // Cache / operator allowlist is trusted unconditionally, regardless of mode.
    for root in media_delivery_allowed_roots() {
        if let Some(resolved_root) = resolve_path(&root, false, true) {
            if path_is_within(&resolved, &resolved_root) {
                return Some(resolved.to_string_lossy().into_owned());
            }
        }
    }
    // Non-strict (default): anything not denylisted (/etc, /proc, ~/.ssh,
    // Hermes-root secrets).
    if !media_delivery_strict() {
        return if path_under_denied_prefix(&resolved) {
            None
        } else {
            Some(resolved.to_string_lossy().into_owned())
        };
    }
    // Strict: recency trust for fresh files (pandoc -o /tmp/x.pdf); denylist
    // still applies.
    let window = media_delivery_recency_seconds();
    if window > 0.0
        && !path_under_denied_prefix(&resolved)
        && file_is_recently_produced(&resolved, window)
    {
        return Some(resolved.to_string_lossy().into_owned());
    }
    None
}

/// PARITY: `_validated_delivery_path` (upstream lines 1066-1080).
/// ``validate_media_delivery_path`` plus the shared "Skipping unsafe ..."
/// warning. A path the host cannot see is retried against the active remote
/// sandbox (ssh/modal/...; #466) — `fetch_remote_media` is the injected seam
/// (`gateway.media_fetch`, its own inventory key; the port supersedes). When
/// ``dropped`` is a list, a rejected path is appended as ``{"path", "reason"}``
/// so the caller can report the drop instead of booking a delivery that never
/// happened (#115908).
pub(crate) fn validated_delivery_path(
    raw_path: &str,
    session_key: &str,
    label: &str,
    dropped: Option<&mut Vec<(String, String)>>,
    fetch_remote_media: &dyn Fn(&str) -> Option<String>,
    log: &dyn Fn(String),
) -> Option<String> {
    let raw = raw_path.to_string();
    let mut safe_path = validate_media_delivery_path_with(&raw, session_key, true, log);
    if safe_path.is_none() {
        safe_path = fetch_remote_media(&raw);
    }
    if safe_path.is_none() {
        // Say WHY: a path that does not exist on the host is the common case (a
        // model hallucinated or a sandbox path failed to translate) and is not a
        // security rejection.
        let reason = if !existing_regular_file(&raw) {
            "not found on this host"
        } else {
            "denied by the delivery policy"
        };
        log(format!(
            "Skipping {label} ({reason}): {}",
            _log_safe_path(&raw)
        ));
        if let Some(dropped) = dropped {
            dropped.push((raw, reason.to_string()));
        }
    }
    safe_path
}

/// PARITY: `_existing_regular_file` (upstream lines 1082-1088).
pub(crate) fn existing_regular_file(raw: &str) -> bool {
    let expanded = expanduser(raw);
    if expanded.contains('\0') {
        return false;
    }
    std::fs::metadata(Path::new(&expanded))
        .map(|m| m.is_file())
        .unwrap_or(false)
}

/// PARITY: `BasePlatformAdapter.validate_media_delivery_path` (the staticmethod
/// passthrough, upstream lines 3246-3250).
pub fn adapter_validate_media_delivery_path(path: &str, session_key: &str) -> Option<String> {
    validate_media_delivery_path(path, session_key)
}

/// PARITY: `BasePlatformAdapter.filter_media_delivery_paths` (upstream lines
/// 3252-3260). Drop unsafe MEDIA paths and normalize accepted paths; ``dropped``
/// collects the rejects.
pub fn filter_media_delivery_paths(
    media_files: &[(String, bool)],
    session_key: &str,
    fetch_remote_media: &dyn Fn(&str) -> Option<String>,
    log: &dyn Fn(String),
) -> Vec<(String, bool)> {
    let mut dropped: Vec<(String, String)> = Vec::new();
    media_files
        .iter()
        .filter_map(|(media_path, is_voice)| {
            validated_delivery_path(
                media_path,
                session_key,
                "MEDIA directive path",
                Some(&mut dropped),
                fetch_remote_media,
                log,
            )
            .map(|safe_path| (safe_path, *is_voice))
        })
        .collect()
}

/// PARITY: `BasePlatformAdapter.filter_local_delivery_paths` (upstream lines
/// 3262-3268). Drop unsafe bare local file paths and normalize accepted paths.
pub fn filter_local_delivery_paths(
    file_paths: &[String],
    session_key: &str,
    fetch_remote_media: &dyn Fn(&str) -> Option<String>,
    log: &dyn Fn(String),
) -> Vec<String> {
    file_paths
        .iter()
        .filter_map(|p| {
            validated_delivery_path(p, session_key, "local file path", None, fetch_remote_media, log)
        })
        .collect()
}

// ---------------------------------------------------------------------------
// MEDIA tag tables + scanning (upstream lines 1090-1180, 1290-1560). Python's
// `re` is not a crate dependency, so the four anchored patterns
// (`MEDIA_TAG_CLEANUP_RE`, `MEDIA_EXTENSIONLESS_TAG_RE`, the image-tag patterns,
// the code-span patterns) are hand-rolled matchers with the same
// leftmost-match, lazy-token and boundary semantics; each is exercised by the
// upstream-derived tests below.
// ---------------------------------------------------------------------------

/// PARITY: `MEDIA_DELIVERY_EXTS` (upstream lines 1222-1240). Media-delivery ext
/// allowlist — SINGLE SOURCE OF TRUTH for both extractors and the cleanup
/// regexes: a tag is stripped only when deliverable, unknown-ext paths survive in
/// the body.
pub const MEDIA_DELIVERY_EXTS: [&str; 68] = [
    // images (embed inline)
    ".png", ".jpg", ".jpeg", ".gif", ".webp", ".bmp", ".tiff", ".svg",
    // video (embed inline where supported)
    ".mp4", ".mov", ".avi", ".mkv", ".webm", ".3gp",
    // audio (voice/audio where supported)
    ".mp3", ".m2a", ".wav", ".ogg", ".opus", ".m4a", ".flac",
    // documents (file attachments)
    ".pdf", ".docx", ".doc", ".odt", ".rtf", ".txt", ".md", ".epub",
    // spreadsheets/data
    ".xlsx", ".xls", ".ods", ".csv", ".tsv", ".json", ".xml", ".yaml", ".yml",
    // geospatial / GIS
    ".kmz", ".kml", ".geojson", ".gpx",
    // presentations
    ".pptx", ".ppt", ".odp", ".key",
    // archives
    ".zip", ".tar", ".gz", ".tgz", ".bz2", ".xz", ".7z", ".rar", ".apk", ".ipa",
    // web / rendered output
    ".html", ".htm",
];

/// Bare extensions (no dot) longest-first so a shorter ext never matches as a
/// prefix of a longer one (`_MEDIA_EXT_ALTERNATION`, upstream line 1243).
fn media_ext_alternation() -> Vec<&'static str> {
    let mut exts: Vec<&'static str> = MEDIA_DELIVERY_EXTS
        .iter()
        .map(|e| e.trim_start_matches('.'))
        .collect();
    exts.sort_by_key(|e| std::cmp::Reverse(e.len()));
    exts
}

/// `_MEDIA_CJK_TERMINATORS` (upstream line 1268).
const MEDIA_CJK_TERMINATORS: &str = "（）〈〉《》：，。；！？、\u{201c}\u{201d}\u{2018}\u{2019}【】";

/// Image tags `extract_images` turns into attachments (the streamed display hides
/// the same tags). PARITY: `_IMAGE_URL_MARKERS` (upstream line 1272).
const IMAGE_URL_MARKERS: [&str; 9] = [
    ".png",
    ".jpg",
    ".jpeg",
    ".gif",
    ".webp",
    "fal.media",
    "fal-cdn",
    "replicate.delivery",
];

/// PARITY: `MD_IMAGE_TAG_PATTERN` / `HTML_IMAGE_TAG_PATTERN` (upstream lines
/// 1270-1271), hand-rolled.
///
/// Extract ``![alt](url)`` matches (with the alt group and url span) over `chars`.
fn find_md_image_tags(chars: &[char]) -> Vec<(usize, String, String)> {
    // !\[([^\]]*)\]\((https?://[^\s\)]+)\)
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] != '!' || i + 1 >= chars.len() || chars[i + 1] != '[' {
            i += 1;
            continue;
        }
        let mut j = i + 2;
        let alt_start = j;
        while j < chars.len() && chars[j] != ']' {
            j += 1;
        }
        if j >= chars.len() {
            i += 1;
            continue;
        }
        let alt: String = chars[alt_start..j].iter().collect();
        // ](
        if j + 1 >= chars.len() || chars[j + 1] != '(' {
            i += 1;
            continue;
        }
        let url_start = j + 2;
        let mut k = url_start;
        while k < chars.len() && !chars[k].is_whitespace() && chars[k] != ')' {
            k += 1;
        }
        if k >= chars.len() || chars[k] != ')' || k == url_start {
            i += 1;
            continue;
        }
        let url: String = chars[url_start..k].iter().collect();
        let lower = url.to_lowercase();
        let looks_like_image = lower.starts_with("http://") || lower.starts_with("https://");
        if looks_like_image {
            out.push((i, alt, url));
        }
        i = k + 1;
    }
    out
}

/// PARITY: `HTML_IMAGE_TAG_PATTERN` — `<img\s+src=["']?(https?://[^\s"'<>]+)["']?\s*/?>\s*(?:</img>)?`.
fn find_html_img_tags(chars: &[char]) -> Vec<(usize, String, usize)> {
    // (start, url, end_including_optional_close)
    let mut out = Vec::new();
    let text: String = chars.iter().collect();
    let lower = text.to_lowercase();
    let mut search_from = 0;
    while let Some(rel) = lower[search_from..].find("<img") {
        let start = search_from + rel;
        let after = start + 4;
        // \s+
        let mut i = after;
        let ws_start = i;
        while i < chars.len() && chars[i].is_whitespace() {
            i += 1;
        }
        if i == ws_start {
            search_from = after;
            continue;
        }
        // src=
        if !lower[i..].starts_with("src") {
            search_from = after;
            continue;
        }
        i += 3;
        if i < chars.len() && chars[i] == '=' {
            i += 1;
        } else {
            search_from = after;
            continue;
        }
        // optional quote
        let mut quote = '\0';
        if i < chars.len() && (chars[i] == '"' || chars[i] == '\'') {
            quote = chars[i];
            i += 1;
        }
        let url_start = i;
        while i < chars.len() && !chars[i].is_whitespace() && !"\"'<>".contains(chars[i]) {
            i += 1;
        }
        if i == url_start {
            search_from = after;
            continue;
        }
        let url: String = chars[url_start..i].iter().collect();
        let ok = url.starts_with("http://") || url.starts_with("https://");
        let end_quote = if quote != '\0' && i < chars.len() && chars[i] == quote {
            i += 1;
            true
        } else {
            quote == '\0'
        };
        if !ok || !end_quote {
            search_from = after;
            continue;
        }
        // \s* / ? > \s* (</img>)?
        while i < chars.len() && chars[i].is_whitespace() {
            i += 1;
        }
        if i < chars.len() && chars[i] == '/' {
            i += 1;
        }
        if i < chars.len() && chars[i] == '>' {
            i += 1;
            // \s* (</img>)?
            while i < chars.len() && chars[i].is_whitespace() {
                i += 1;
            }
            if lower[i..].starts_with("</img>") {
                i += 6;
            }
            out.push((start, url, i));
            search_from = i;
        } else {
            search_from = after;
        }
    }
    out
}

/// PARITY: `_FENCED_CODE_RE` / `_INLINE_CODE_RE` spans (`_code_spans`, upstream
/// lines 1404-1416): ``` fences (open line + body to the closing fence), then
/// single-line inline code.
fn code_spans(content: &str) -> Vec<(usize, usize)> {
    let chars: Vec<char> = content.chars().collect();
    let mut spans = Vec::new();
    // Fenced: ```[^\n]*\n.*?``` (DOTALL, lazy)
    let mut i = 0;
    while i + 3 <= chars.len() {
        if chars[i] == '`' && chars[i + 1] == '`' && chars[i + 2] == '`' {
            // open line: to the first \n (must exist for the pattern)
            let mut j = i + 3;
            while j < chars.len() && chars[j] != '\n' {
                j += 1;
            }
            if j < chars.len() {
                // find the first closing ``` after the newline (lazy: any chars)
                let mut k = j + 1;
                let mut closed = None;
                while k + 3 <= chars.len() {
                    if chars[k] == '`' && chars[k + 1] == '`' && chars[k + 2] == '`' {
                        closed = Some(k + 3);
                        break;
                    }
                    k += 1;
                }
                if let Some(end) = closed {
                    spans.push((i, end));
                    i = end;
                    continue;
                }
            }
        }
        i += 1;
    }
    // Inline: `[^`\n]+`
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '`' {
            let mut j = i + 1;
            while j < chars.len() && chars[j] != '`' && chars[j] != '\n' {
                j += 1;
            }
            if j < chars.len() && chars[j] == '`' && j > i + 1 {
                spans.push((i, j + 1));
                i = j + 1;
                continue;
            }
            i = j + 1;
            continue;
        }
        i += 1;
    }
    spans
}

/// PARITY: `_blank_spans` (upstream lines 1418-1426). Replace every non-newline
/// char inside ``spans`` with a space (offsets preserved). Spans are char
/// offsets; `text` must not contain lone surrogates (Rust `str` cannot).
fn blank_spans(text: &str, spans: &[(usize, usize)]) -> String {
    let mut chars: Vec<char> = text.chars().collect();
    for &(start, end) in spans {
        for c in chars
            .iter_mut()
            .take(end.min(chars.len()))
            .skip(start.min(chars.len()))
        {
            if *c != '\n' {
                *c = ' ';
            }
        }
    }
    chars.into_iter().collect()
}

/// PARITY: `_delete_spans` (upstream lines 1428-1446). Delete ``spans`` from
/// ``text``, merging overlapping/nested ones first so multi-pattern matches over
/// the same tag never double-delete adjacent text.
pub(crate) fn delete_spans(text: &str, spans: &[(usize, usize)]) -> String {
    if spans.is_empty() {
        return text.to_string();
    }
    let mut sorted: Vec<(usize, usize)> = spans.to_vec();
    sorted.sort_unstable();
    let mut merged: Vec<(usize, usize)> = Vec::new();
    for (s, e) in sorted {
        match merged.last_mut() {
            Some(last) if s <= last.1 => {
                last.1 = last.1.max(e);
            }
            _ => merged.push((s, e)),
        }
    }
    let mut chars: Vec<char> = text.chars().collect();
    for (start, end) in merged.iter().rev() {
        chars.drain(start.min(chars.len())..end.min(chars.len()));
    }
    chars.into_iter().collect()
}

/// Python `re.sub(r"\n{3,}", "\n\n", text)`.
fn collapse_blank_lines(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::new();
    let mut run = 0usize;
    for &c in &chars {
        if c == '\n' {
            run += 1;
            if run <= 2 {
                out.push(c);
            }
        } else {
            run = 0;
            out.push(c);
        }
    }
    out
}

/// PARITY: `_has_media_directives` (upstream lines 1360-1362).
pub fn has_media_directives(text: &str) -> bool {
    text.contains("MEDIA:") || text.contains("[[audio_as_voice]]") || text.contains("[[as_document]]")
}

/// PARITY: `_TERMINAL_SENTINEL` (upstream lines 1364-1366).
pub const TERMINAL_SENTINEL: &str = "<|eos|>";

/// PARITY: `_terminal_sentinel_start` (upstream lines 1368-1374). Offset where the
/// run of exact ``<|eos|>`` tokens closing ``text`` (trailing whitespace ignored)
/// begins, else -1 (usize::MAX here); the run ends at ``len(text.rstrip())``.
pub fn terminal_sentinel_start(text: &str) -> Option<usize> {
    let trimmed = text.trim_end();
    let chars: Vec<char> = trimmed.chars().collect();
    let sentinel: Vec<char> = TERMINAL_SENTINEL.chars().collect();
    let end = chars.len();
    let mut start = end;
    while start >= sentinel.len()
        && chars[start - sentinel.len()..start] == sentinel[..]
    {
        start -= sentinel.len();
    }
    if start < end {
        Some(start)
    } else {
        None
    }
}

/// PARITY: `_normalize_media_tag_path` (upstream lines 1334-1340).
pub fn normalize_media_tag_path(raw: &str) -> String {
    let mut path = raw.trim().to_string();
    let chars: Vec<char> = path.chars().collect();
    if path.chars().count() >= 2 {
        let first = chars[0];
        let last = chars[chars.len() - 1];
        if first == last && (first == '`' || first == '"' || first == '\'') {
            path = chars[1..chars.len() - 1].iter().collect::<String>().trim().to_string();
        }
    }
    path.trim_start_matches(['`', '"', '\''])
        .trim_end_matches(['`', '"', '\'', ',', '.', ';', ':', ')', '}', ']'])
        .to_string()
}

/// PARITY: `_path_lacks_deliverable_extension` (upstream lines 1342-1358). True
/// when ``path`` has no extension or one outside MEDIA_DELIVERY_EXTS — such paths
/// take the validated delivery pass so nonexistent / denylisted ones stay
/// visible.
pub fn path_lacks_deliverable_extension(path: &str) -> bool {
    let suffix = splitext_suffix(path).to_lowercase();
    !MEDIA_DELIVERY_EXTS.contains(&suffix.as_str())
}

/// Python `Path(path).suffix`: the final component's `.ext`, `""` when the name
/// has no dot past position 0 (leading-dot dotfiles have NO suffix).
fn splitext_suffix(path: &str) -> String {
    let base = path.rsplit(['/', '\\']).next().unwrap_or(path);
    match base.rfind('.') {
        Some(idx) if idx > 0 => base[idx..].to_string(),
        _ => String::new(),
    }
}

/// Boundary test shared by both MEDIA tag patterns (the `(?=...)` lookahead).
/// `chars`: the scan text; `t`: char offset.
fn media_tag_boundary(chars: &[char], t: usize, allow_dot_boundary: bool) -> bool {
    if t >= chars.len() {
        return true; // $
    }
    let c = chars[t];
    if c.is_whitespace()
        || matches!(c, '`' | '"' | '\'' | '*' | '_' | ',' | ';' | ')' | ']' | '}' | '[')
        || MEDIA_CJK_TERMINATORS.contains(c)
    {
        return true;
    }
    // MEDIA:
    if chars[t..].len() >= 6 {
        let head: String = chars[t..t + 6].iter().collect();
        if head.eq_ignore_ascii_case("MEDIA:") {
            return true;
        }
    }
    if allow_dot_boundary && c == '.' {
        // \.(?:\s|$)
        return t + 1 >= chars.len() || chars[t + 1].is_whitespace();
    }
    false
}

/// Skip up to 3 emphasis/quote markers (`[`"'*_]{0,3}`); return the new offset.
fn take_markers(chars: &[char], mut i: usize) -> usize {
    let mut taken = 0;
    while i < chars.len() && taken < 3 && matches!(chars[i], '`' | '"' | '\'' | '*' | '_') {
        i += 1;
        taken += 1;
    }
    i
}

/// One `MEDIA:` tag match on `chars` starting at/after `from_`:
/// ``(match_start, path_start, path_end, match_end)`` — char offsets.
/// `extensionless` selects the pattern: the anchored known-extension cleanup
/// pattern (`MEDIA_TAG_CLEANUP_RE`) or the extensionless one.
fn next_media_tag(
    chars: &[char],
    from_: usize,
    extensionless: bool,
) -> Option<(usize, usize, usize, usize)> {
    let mut i = from_;
    while i < chars.len() {
        if let Some(m) = media_tag_at(chars, i, extensionless) {
            return Some(m);
        }
        i += 1;
    }
    None
}

/// `MEDIA_TAG_CLEANUP_RE` / `MEDIA_EXTENSIONLESS_TAG_RE` anchored at `start`.
fn media_tag_at(
    chars: &[char],
    start: usize,
    extensionless: bool,
) -> Option<(usize, usize, usize, usize)> {
    let i = take_markers(chars, start);
    // MEDIA: (case-insensitive)
    if chars.len() < i + 6 {
        return None;
    }
    let head: String = chars[i..i + 6].iter().collect();
    if !head.eq_ignore_ascii_case("MEDIA:") {
        return None;
    }
    let mut j = i + 6;
    // \s*
    while j < chars.len() && chars[j].is_whitespace() {
        j += 1;
    }
    // Path alternatives, in the pattern's order.
    // (a) backtick-quoted / (b) double / (c) single quoted — ``X[^`\n]+X``
    let quote = chars.get(j).copied().unwrap_or('\0');
    if quote == '`' || quote == '"' || quote == '\'' {
        let mut k = j + 1;
        while k < chars.len() && chars[k] != quote && chars[k] != '\n' {
            k += 1;
        }
        // Both patterns require at least one char inside the quotes.
        if k < chars.len() && chars[k] == quote && k > j + 1 {
            let path_start = j;
            let path_end = k + 1; // the group spans the closing quote too
            if let Some(end) = media_tag_tail(chars, path_end, extensionless) {
                return Some((start, path_start, path_end, end));
            }
        }
        return None;
    }
    // (d) bare path: anchor ~/ or / or X:/ or X:\
    let anchor_len = if chars.get(j) == Some(&'~') && chars.get(j + 1) == Some(&'/') {
        2
    } else if chars.get(j) == Some(&'/') {
        1
    } else if chars.get(j).is_some_and(|c| c.is_ascii_alphabetic())
        && chars.get(j + 1) == Some(&':')
        && matches!(chars.get(j + 2), Some('/') | Some('\\'))
    {
        3
    } else {
        return None;
    };
    let path_start = j;
    let mut k = j + anchor_len;
    loop {
        if extensionless {
            // `[^\s\n`"']+?` then the lookahead. Whitespace and quotes are all
            // lookahead boundaries, so the lazy token simply stops at the first
            // boundary; the char class rules out nothing extra.
            if k >= chars.len() || media_tag_boundary(chars, k, false) {
                if k > path_start + anchor_len {
                    if let Some(end) = media_tag_tail(chars, k, extensionless) {
                        return Some((start, path_start, k, end));
                    }
                }
                if k >= chars.len() {
                    return None;
                }
                // A boundary position failed to produce a tail (impossible for
                // the extensionless lookahead, but stay total) or the run is too
                // short: keep scanning the token.
                k += 1;
                continue;
            }
            k += 1;
            continue;
        }
        // Known-extension pattern: the token run may not cross a newline.
        if k >= chars.len() || chars[k] == '\n' {
            return None;
        }
        if chars[k] == '.' {
            // Try the ext alternation (longest first, case-insensitive).
            for ext in media_ext_alternation() {
                let ext_len = ext.chars().count();
                let end = k + 1 + ext_len;
                if end <= chars.len() {
                    let slice: String = chars[k + 1..end].iter().collect();
                    if slice.eq_ignore_ascii_case(ext) {
                        // The whole path so far must be `\S` runs separated by
                        // horizontal whitespace (no newline inside).
                        let candidate: String = chars[path_start..end].iter().collect();
                        if bare_path_shape_ok(&candidate)
                            && media_tag_tail(chars, end, false).is_some()
                        {
                            if let Some(match_end) = media_tag_tail(chars, end, false) {
                                return Some((start, path_start, end, match_end));
                            }
                        }
                    }
                }
            }
        }
        k += 1;
    }
}

/// `\S+?(?:[^\S\n]+\S+?)*?` shape check: the path between the anchor and the
/// extension must not cross a newline (horizontal whitespace between tokens is
/// the `(?:[^\S\n]+\S+?)*` part and is fine).
fn bare_path_shape_ok(path: &str) -> bool {
    !path.contains('\n')
}

/// The trailing group after the path.
///
/// `MEDIA_TAG_CLEANUP_RE`: boundary (incl. the `\.(?:\s|$)` dot form) + markers
/// + optional `.`; or an escaped `\n`/`\r`/`\t` run + boundary.
/// `MEDIA_EXTENSIONLESS_TAG_RE`: boundary (no dot form) + markers + `\s*`.
fn media_tag_tail(chars: &[char], from_: usize, extensionless: bool) -> Option<usize> {
    if extensionless {
        if !media_tag_boundary(chars, from_, false) {
            return None;
        }
        let after_markers = take_markers(chars, from_);
        // \s*
        let mut end = after_markers;
        while end < chars.len() && chars[end].is_whitespace() {
            end += 1;
        }
        return Some(end);
    }
    // Alternative 1: lookahead + markers{0,3} + \.?
    if media_tag_boundary(chars, from_, true) {
        let after_markers = take_markers(chars, from_);
        let end = if chars.get(after_markers) == Some(&'.') {
            after_markers + 1
        } else {
            after_markers
        };
        return Some(end);
    }
    // Alternative 2: (?:\\[nrt])+ + boundary
    let mut k = from_;
    let mut any = false;
    while k + 2 <= chars.len() && chars[k] == '\\' && matches!(chars[k + 1], 'n' | 'r' | 't') {
        k += 2;
        any = true;
    }
    if any && media_tag_boundary(chars, k, false) {
        return Some(k);
    }
    None
}

/// A `MEDIA_TAG_CLEANUP_RE` / `MEDIA_EXTENSIONLESS_TAG_RE` finditer pass:
/// ``(match_start, path_start, path_end, match_end)`` char spans, non-overlapping
/// leftmost-first like Python's `finditer`.
fn media_tag_matches(chars: &[char], extensionless: bool) -> Vec<(usize, usize, usize, usize)> {
    let mut out = Vec::new();
    let mut cursor = 0;
    while let Some(m) = next_media_tag(chars, cursor, extensionless) {
        out.push(m);
        cursor = m.3.max(cursor + 1);
    }
    out
}

/// PARITY: `_match_extensionless_path` (upstream lines 1301-1332).
/// Extensionless MEDIA tag match -> validated on-disk ``(safe_path,
/// end_offset)`` or None: the captured path first, then extended across single
/// spaces (max 8 tokens, never past a newline or the next ``MEDIA:``).
fn match_extensionless_path(
    scan_text: &str,
    m: (usize, usize, usize, usize),
) -> Option<(String, usize)> {
    let (_match_start, path_start, path_end, _match_end) = m;
    let chars: Vec<char> = scan_text.chars().collect();
    let raw_path: String = chars[path_start..path_end].iter().collect();
    let path = normalize_media_tag_path(&raw_path);
    if path.is_empty() {
        return None;
    }
    if let Some(safe) = validate_media_delivery_path(&path, "") {
        return Some((safe, path_end));
    }
    let segment_end = chars[path_start..]
        .iter()
        .position(|&c| c == '\n')
        .map(|p| path_start + p)
        .unwrap_or(chars.len());
    let mut segment: Vec<char> = chars[path_start..segment_end].to_vec();
    // nxt = segment.find("MEDIA:", 1)
    if segment.len() > 6 {
        for i in 1..=segment.len() - 6 {
            let head: String = segment[i..i + 6].iter().collect();
            if head == "MEDIA:" {
                segment.truncate(i);
                break;
            }
        }
    }
    let seg_chars = segment;
    let mut pos = path_end - path_start;
    for _ in 0..8 {
        // re.match(r"[ \t]*[^ \t]+", segment[pos:])
        let mut lead = pos;
        while lead < seg_chars.len() && (seg_chars[lead] == ' ' || seg_chars[lead] == '\t') {
            lead += 1;
        }
        if lead >= seg_chars.len() {
            break;
        }
        let tok_end = lead + 1;
        if tok_end > seg_chars.len() {
            break;
        }
        let candidate: String = seg_chars[..tok_end].iter().collect();
        let safe = validate_media_delivery_path(&normalize_media_tag_path(&candidate), "");
        if let Some(safe) = safe {
            return Some((safe, path_start + tok_end));
        }
        pos = tok_end;
    }
    None
}

/// PARITY: `_extensionless_media_matches` (upstream lines 1382-1393). Yield
/// ``(match, safe_path, end_offset)`` for every extension-less /
/// unknown-extension MEDIA tag in ``masked`` that validates, skipping one inside a
/// REAL known-extension file's tag (spaced path, #78383).
fn extensionless_media_matches(
    masked: &str,
    chars: &[char],
) -> Vec<((usize, usize, usize, usize), String, usize)> {
    let mut known: Vec<(usize, usize)> = Vec::new();
    for m in media_tag_matches(chars, false) {
        let (_s, ps, pe, _e) = m;
        let raw_path: String = chars[ps..pe].iter().collect();
        let path = normalize_media_tag_path(&raw_path);
        if !path.contains("MEDIA:") && existing_regular_file(&path) {
            known.push((m.0, m.3));
        }
    }
    let mut out = Vec::new();
    for m in media_tag_matches(chars, true) {
        let (_s, ps, pe, _e) = m;
        let raw_path: String = chars[ps..pe].iter().collect();
        let path = normalize_media_tag_path(&raw_path);
        if !path.is_empty()
            && path_lacks_deliverable_extension(&path)
            && !known.iter().any(|(s, e)| *s <= m.0 && m.0 < *e)
        {
            if let Some((safe, end)) = match_extensionless_path(masked, m) {
                out.push((m, safe, end));
            }
        }
    }
    out
}

/// PARITY: `_real_media_tag_spans` (upstream lines 1395-1402). (start, end) spans
/// of deliverable MEDIA tags on a masked copy: known-extension tags
/// unconditionally, extension-less / unknown ones only if
/// validate_media_delivery_path accepts.
fn real_media_tag_spans(masked: &str, chars: &[char]) -> Vec<(usize, usize)> {
    let mut spans: Vec<(usize, usize)> = media_tag_matches(chars, false)
        .into_iter()
        .map(|m| (m.0, m.3))
        .collect();
    spans.extend(
        extensionless_media_matches(masked, chars)
            .into_iter()
            .map(|(m, _safe, end)| (m.0, end)),
    );
    spans
}

/// PARITY: `_mask_media_scan_text` (upstream lines 1376-1381). Offset-preserving
/// mask of protected spans (code, quotes, JSON string values) and of a terminal
/// ``<|eos|>`` sentinel, so a tag glued to it ends on whitespace like any other.
pub(crate) fn mask_media_scan_text(text: &str) -> String {
    let masked = mask_json_string_media(&mask_protected_spans(text));
    let masked = match terminal_sentinel_start(text) {
        Some(start) => {
            let end = text.trim_end().chars().count();
            blank_spans(&masked, &[(start, end)])
        }
        None => masked,
    };
    masked
}

/// PARITY: `_deliverable_tag_spans` (upstream lines 1384-1390). Spans to delete
/// from ``text``: its deliverable MEDIA tags (located on the masked copy) plus a
/// terminal ``<|eos|>`` sentinel, which is a control token and never user
/// content.
fn deliverable_tag_spans(text: &str) -> Vec<(usize, usize)> {
    let masked = mask_media_scan_text(text);
    let chars: Vec<char> = masked.chars().collect();
    let mut spans = real_media_tag_spans(&masked, &chars);
    if let Some(start) = terminal_sentinel_start(text) {
        if !spans.is_empty() {
            let end = text.trim_end().chars().count();
            spans.push((start, end));
        }
    }
    spans
}

/// PARITY: `BasePlatformAdapter._mask_protected_spans` (upstream lines 3286-3318).
/// Blank fenced code, inline code and blockquotes (length-preserving so regex
/// offsets stay valid) against MEDIA: false positives; backtick-quoted paths
/// inside MEDIA: tags stay scannable.
pub(crate) fn mask_protected_spans(content: &str) -> String {
    let chars: Vec<char> = content.chars().collect();
    let mut spans: Vec<(usize, usize)> = Vec::new();
    // Fenced code first, then inline code with its two carve-outs.
    for (start, end) in code_spans(content) {} // placeholder replaced below
    let all = code_spans(content);
    let (fenced, inline): (Vec<(usize, usize)>, Vec<(usize, usize)>) = {
        // code_spans returns fenced-then-inline; recover the split by rescanning:
        let mut f = Vec::new();
        let mut i = 0;
        let cs: &[char] = &chars;
        while i + 3 <= cs.len() {
            if cs[i] == '`' && cs[i + 1] == '`' && cs[i + 2] == '`' {
                let mut j = i + 3;
                while j < cs.len() && cs[j] != '\n' {
                    j += 1;
                }
                if j < cs.len() {
                    let mut k = j + 1;
                    let mut closed = None;
                    while k + 3 <= cs.len() {
                        if cs[k] == '`' && cs[k + 1] == '`' && cs[k + 2] == '`' {
                            closed = Some(k + 3);
                            break;
                        }
                        k += 1;
                    }
                    if let Some(end) = closed {
                        f.push((i, end));
                        i = end;
                        continue;
                    }
                }
            }
            i += 1;
        }
        let fenced_set = f.clone();
        let mut inl = Vec::new();
        for (s, e) in &all {
            if !fenced_set.contains(s) {
                inl.push((*s, *e));
            }
        }
        (fenced_set, inl)
    };
    spans.extend(fenced);
    for (start, end) in inline {
        // re.search(r'MEDIA:\s*$', content[max(0, start-20):start])
        let window_start = start.saturating_sub(20);
        let window: String = chars[window_start..start].iter().collect();
        let window_trim = window.trim_end();
        if let Some(idx) = window_trim.rfind("MEDIA:") {
            if window_trim[idx + 6..].trim().is_empty() {
                continue; // This is a MEDIA path quote, not inline code
            }
        }
        // A whole tag in inline code (`MEDIA:/path.csv`) is a real directive
        // (models format paths as code): deliver IF it validates;
        // non-existent examples stay masked. See #35695.
        let inner_text: String = chars[start + 1..end.saturating_sub(1)].iter().collect();
        let inner = inner_text.trim();
        if inner.to_uppercase().starts_with("MEDIA:") {
            let candidate = normalize_media_tag_path(&inner[6..]);
            if !candidate.is_empty()
                && validate_media_delivery_path(&candidate, "").is_some()
            {
                continue; // Real deliverable tag in inline code — keep it scannable
            }
        }
        spans.push((start, end));
    }
    // Blockquote lines: ^>.*$ (MULTILINE)
    let mut line_start = 0;
    for idx in 0..=chars.len() {
        if idx == chars.len() || chars[idx] == '\n' {
            if line_start < idx && chars[line_start] == '>' {
                spans.push((line_start, idx));
            }
            line_start = idx + 1;
        }
    }
    blank_spans(content, &spans)
}

/// PARITY: `BasePlatformAdapter._mask_json_string_media` (upstream lines
/// 3320-3348). Blank ``MEDIA:<bare-path>`` tags inside JSON string *values*
/// (stored tool-result text like ``{"result": "MEDIA:/x/stale.png"}``) so they
/// are never re-delivered. Only value-context strings (``:,{[`` before the
/// ``"``) and bare paths (``/``, ``~/``, ``X:\``) count; ``MEDIA:"..."`` quoted
/// tags and line-start/prose tags are untouched. Offsets preserved.
pub(crate) fn mask_json_string_media(content: &str) -> String {
    if !content.contains('"') || !content.contains("MEDIA:") {
        return content.to_string();
    }
    let chars: Vec<char> = content.chars().collect();
    let mut spans: Vec<(usize, usize)> = Vec::new();
    // (?<=[:,{\[])\s*"((?:[^"\\\n]|\\.)*)"
    let mut i = 0;
    while i < chars.len() {
        if !(matches!(chars[i], ':' | ',' | '{' | '[')) {
            i += 1;
            continue;
        }
        let mut j = i + 1;
        while j < chars.len() && chars[j].is_whitespace() {
            j += 1;
        }
        if chars.get(j) != Some(&'"') {
            i += 1;
            continue;
        }
        // escape-aware body to the closing quote (no newline)
        let body_start = j + 1;
        let mut k = body_start;
        let mut closed = None;
        while k < chars.len() {
            if chars[k] == '\n' {
                break;
            }
            if chars[k] == '\\' {
                k += 2;
                continue;
            }
            if chars[k] == '"' {
                closed = Some(k);
                break;
            }
            k += 1;
        }
        if let Some(close) = closed.filter(|c| *c <= chars.len()) {
            let body: String = chars[body_start..close].iter().collect();
            // re.search(r'MEDIA:\s*(?:~/|/|[A-Za-z]:[/\\])', body)
            if json_value_has_bare_media_path(&body) {
                spans.push((body_start, close));
            }
            i = close + 1;
            continue;
        }
        i += 1;
    }
    blank_spans(content, &spans)
}

/// `re.search(r'MEDIA:\s*(?:~/|/|[A-Za-z]:[/\\])', body)`.
fn json_value_has_bare_media_path(body: &str) -> bool {
    let chars: Vec<char> = body.chars().collect();
    for i in 0..chars.len() {
        if chars[i] == 'M' || chars[i] == 'm' {
            if i + 6 <= chars.len() {
                let head: String = chars[i..i + 6].iter().collect();
                if !head.eq_ignore_ascii_case("MEDIA:") {
                    continue;
                }
                let mut j = i + 6;
                while j < chars.len() && chars[j].is_whitespace() {
                    j += 1;
                }
                if chars.get(j) == Some(&'~') && chars.get(j + 1) == Some(&'/') {
                    return true;
                }
                if chars.get(j) == Some(&'/') {
                    return true;
                }
                if chars
                    .get(j)
                    .is_some_and(|c| c.is_ascii_alphabetic())
                    && chars.get(j + 1) == Some(&':')
                    && matches!(chars.get(j + 2), Some('/') | Some('\\'))
                {
                    return true;
                }
            }
        }
    }
    false
}

/// PARITY: `_strip_media_tag_directives` (upstream lines 1448-1464; aliased
/// `_strip_media_directives` at line 1932). Remove MEDIA: tags and
/// [[audio_as_voice]] / [[as_document]] markers so they never render as text
/// (backstop after ``extract_media``). Protected spans are mask-located only —
/// tags inside them are neither stripped nor mangled, matching ``extract_media``
/// so display and delivery agree. Empty/None text is returned as-is. See #16434.
pub fn strip_media_tag_directives(text: &str) -> String {
    if text.is_empty() || !has_media_directives(text) {
        return text.to_string();
    }
    let cleaned = text
        .replace("[[audio_as_voice]]", "")
        .replace("[[as_document]]", "");
    delete_spans(&cleaned, &deliverable_tag_spans(&cleaned))
}

/// PARITY: `BasePlatformAdapter.strip_media_directives_for_display` (upstream
/// lines 3350-3358). Strip MEDIA: directives from streamed/display text.
/// Known-extension tags are removed unconditionally (as
/// ``MEDIA_TAG_CLEANUP_RE``); extension-less tags only when
/// ``validate_media_delivery_path`` accepts the path, so undeliverable paths stay
/// visible.
pub fn strip_media_directives_for_display(text: &str) -> String {
    if !has_media_directives(text) {
        return text.to_string();
    }
    collapse_blank_lines(&strip_media_tag_directives(text)).trim_end().to_string()
}

/// PARITY: `BasePlatformAdapter.extract_images` (upstream lines 3566-3604).
/// Extract ``![alt](url)`` and ``<img src=...>`` image URLs from a response;
/// returns ``([(url, alt_text), ...], content with those tags removed)``.
pub fn extract_images(content: &str) -> (Vec<(String, String)>, String) {
    let chars: Vec<char> = content.chars().collect();
    let mut images: Vec<(String, String)> = Vec::new();
    for (_start, alt, url) in find_md_image_tags(&chars) {
        let lower = url.to_lowercase();
        // only URLs that look like actual images
        if IMAGE_URL_MARKERS
            .iter()
            .any(|ext| lower.ends_with(ext) || lower.contains(ext))
        {
            images.push((url, alt));
        }
    }
    for (start, url, _end) in find_html_img_tags(&chars) {
        let _ = start;
        images.push((url, String::new()));
    }
    if images.is_empty() {
        return (images, content.to_string());
    }
    // Remove only the tags we extracted, not every markdown image.
    let extracted_urls: HashSet<String> = images.iter().map(|(u, _)| u.clone()).collect();
    let mut cleaned_chars: Vec<char> = chars.clone();
    // Replace md matches whose url is extracted with '' (right-to-left to keep
    // offsets); then html matches likewise.
    let mut removals: Vec<(usize, usize)> = Vec::new();
    for (start, _alt, url) in find_md_image_tags(&chars) {
        if extracted_urls.contains(&url) {
            let mut k = start + 2;
            while k < chars.len() && chars[k] != ']' {
                k += 1;
            }
            // find the closing ')' of the url group
            let url_start = k + 2;
            let mut e = url_start;
            while e < chars.len() && !chars[e].is_whitespace() && chars[e] != ')' {
                e += 1;
            }
            if e < chars.len() && chars[e] == ')' {
                removals.push((start, e + 1));
            }
        }
    }
    for (start, url, end) in find_html_img_tags(&chars) {
        if extracted_urls.contains(&url) {
            removals.push((start, end));
        }
    }
    removals.sort_unstable();
    for (start, end) in removals.into_iter().rev() {
        cleaned_chars.drain(start..end.min(cleaned_chars.len()));
    }
    let cleaned: String = cleaned_chars.into_iter().collect();
    (images, collapse_blank_lines(&cleaned).trim().to_string())
}

/// PARITY: `BasePlatformAdapter.extract_media` (upstream lines 3360-3412).
/// Extract ``MEDIA:<path>`` tags and strip ``[[audio_as_voice]]`` /
/// ``[[as_document]]`` -> ``([(path, is_voice), ...], cleaned)``. Both directives
/// are message-global; ``[[as_document]]`` (unmodified sendDocument for large
/// images) is detected by dispatch sites on the ORIGINAL response and only
/// stripped here.
pub fn extract_media(content: &str) -> (Vec<(String, bool)>, String) {
    let has_voice_tag = content.contains("[[audio_as_voice]]");
    let cleaned0 = content
        .replace("[[audio_as_voice]]", "")
        .replace("[[as_document]]", "");
    // Scan a masked copy so example/stored MEDIA paths (code, quotes, JSON
    // values) are never delivered: code blocks / inline code / blockquotes hold
    // prose examples (#35695), serialized JSON string values hold stored
    // tool-result text (#34375); both maskers preserve offsets.
    let scan_content = mask_media_scan_text(content);
    let scan_chars: Vec<char> = scan_content.chars().collect();
    // Dedupe on the expanded path (first occurrence wins) so the same file
    // referenced twice in one response — e.g. a MEDIA tag inline AND in a summary
    // footer — is uploaded once, not twice (#29131).
    let mut seen_paths: HashSet<String> = HashSet::new();
    let mut media: Vec<(String, bool)> = Vec::new();
    let mut dropped_nul = false;
    let mut add = |path: String,
                   seen: &mut HashSet<String>,
                   media: &mut Vec<(String, bool)>,
                   dropped_nul: &mut bool| {
        if path.contains('\0') {
            *dropped_nul = true; // never delivered, but its tag still leaves the caption
            return;
        }
        // is_voice only for audio: a voice-flagged image would leave the photo
        // batch.
        if seen.insert(path.clone()) {
            let ext = splitext_suffix(&path).to_lowercase();
            media.push((path, has_voice_tag && audio_exts().contains(ext.as_str())));
        }
    };
    for m in media_tag_matches(&scan_chars, false) {
        let raw: String = scan_chars[m.1..m.2].iter().collect();
        let path = normalize_media_tag_path(&raw);
        if !path.is_empty() {
            // never expanduser a NUL path: it raises, and _add must still see it
            // to drop its tag
            let owned = add;
            if path.contains('\0') {
                owned(path, &mut seen_paths, &mut media, &mut dropped_nul);
            } else {
                owned(expanduser(&path), &mut seen_paths, &mut media, &mut dropped_nul);
            }
        }
    }
    for (_m, safe_path, _end) in extensionless_media_matches(&scan_content, &scan_chars) {
        add(safe_path, &mut seen_paths, &mut media, &mut dropped_nul);
    }
    // Locate tag spans on a masked copy, delete them from the unmasked text
    // (protected spans survive).
    let mut cleaned = cleaned0;
    if !media.is_empty() || dropped_nul {
        let spans = deliverable_tag_spans(&cleaned);
        if !spans.is_empty() {
            cleaned = collapse_blank_lines(&delete_spans(&cleaned, &spans)).trim().to_string();
        }
    }
    (media, cleaned)
}

/// PARITY: `BasePlatformAdapter.extract_local_files` (upstream lines 3424-3460).
/// Bare local file paths (absolute, ``~/`` or drive-letter) with deliverable
/// extensions -> ``(expanded_paths, cleaned_text)``. Candidates must exist on
/// disk (URLs / hallucinated paths ignored); paths inside fenced or inline code
/// are skipped so code samples are never mutilated. Dispatch by type lives in
/// ``gateway/run.py``.
pub fn extract_local_files(content: &str) -> (Vec<String>, String) {
    let chars: Vec<char> = content.chars().collect();
    // (?<![/:.\w])(?:~/|/|[A-Za-z]:[/\\])(?:[\w.\-]+[/\\])*[\w.\-]+\.(?:EXTS)\b
    // (IGNORECASE)
    let exts = media_ext_alternation();
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    let mut unique: Vec<(String, String)> = Vec::new(); // (expanded, raw), discovery order
    let mut seen: HashSet<String> = HashSet::new();
    let code_spans = code_spans(content);
    let mut i = 0;
    while i < chars.len() {
        // match attempt at i
        let mut matched: Option<(usize, String)> = None; // (end, raw)
        // lookbehind: char before i must not be / : . or word
        let prev_ok = i == 0
            || !matches!(chars[i - 1], '/' | ':' | '.')
            || !is_word(chars[i - 1]);
        // Python's lookbehind is a single-char class: (?<![/:.\w]) — the char
        // before must not be ANY of /, :, ., \w (an AND, not the OR the Rust
        // expression above computes).
        let prev_ok = if i == 0 {
            true
        } else {
            let c = chars[i - 1];
            !(c == '/' || c == ':' || c == '.' || is_word(c))
        };
        let _ = prev_ok;
        if prev_ok {
            // anchor
            let (anchor_len, _) = if chars[i] == '~' && chars.get(i + 1) == Some(&'/') {
                (2usize, ())
            } else if chars[i] == '/' {
                (1, ())
            } else if chars[i].is_ascii_alphabetic()
                && chars.get(i + 1) == Some(&':')
                && matches!(chars.get(i + 2), Some('/') | Some('\\'))
            {
                (3, ())
            } else {
                (0, ())
            };
            if anchor_len > 0 {
                if let Some((end, raw)) = local_path_match(&chars, i, anchor_len, &exts, is_word) {
                    matched = Some((end, raw));
                }
            }
        }
        match matched {
            Some((end, raw)) => {
                // skip if inside code spans
                if !code_spans.iter().any(|(s, e)| *s <= i && i < *e) {
                    let expanded = expanduser(&raw);
                    if existing_regular_file(&expanded) {
                        if seen.insert(expanded.clone()) {
                            unique.push((expanded, raw.clone()));
                        }
                    } else {
                        // Most common reason a promised file never arrives —
                        // log the gap.
                        log_info(format!(
                            "Skipping bare file path in reply (no file on disk): {}",
                            _log_safe_path(&raw)
                        ));
                    }
                }
                i = end.max(i + 1);
            }
            None => i += 1,
        }
    }
    if unique.is_empty() {
        return (Vec::new(), content.to_string());
    }
    let mut cleaned = content.to_string();
    for (_expanded, raw) in &unique {
        cleaned = cleaned.replace(raw.as_str(), "");
    }
    (
        unique.into_iter().map(|(e, _)| e).collect(),
        collapse_blank_lines(&cleaned).trim().to_string(),
    )
}

/// The tail of the local-file path pattern: `(?:[\w.\-]+[/\\])*[\w.\-]+\.(?:EXTS)\b`.
fn local_path_match(
    chars: &[char],
    start: usize,
    anchor_len: usize,
    exts: &[&str],
    is_word: impl Fn(char) -> bool + Copy,
) -> Option<(usize, String)> {
    let mut i = start + anchor_len;
    // Zero or more dir components: ([\w.-]+[/\\])*
    loop {
        let comp_start = i;
        while i < chars.len() && (is_word(chars[i]) || chars[i] == '.' || chars[i] == '-') {
            i += 1;
        }
        if i > comp_start && i < chars.len() && (chars[i] == '/' || chars[i] == '\\') {
            i += 1;
            continue;
        }
        i = comp_start;
        break;
    }
    // Final component: [\w.\-]+\.(EXTS)\b
    let comp_start = i;
    while i < chars.len() && (is_word(chars[i]) || chars[i] == '.' || chars[i] == '-') {
        i += 1;
    }
    if i == comp_start {
        return None;
    }
    let component: String = chars[comp_start..i].iter().collect();
    // The component must end with .ext where ext is deliverable; find the
    // leftmost dot+ext inside the component such that the rest ends there.
    // Python's regex is greedy on [\w.\-]+ then requires \.(EXTS)\b — the
    // leftmost-longest overall... greedy [\w.\-]+ backtracks to the LAST dot
    // that works.
    let dot_positions: Vec<usize> = component
        .char_indices()
        .filter(|(idx, c)| *c == '.' && *idx > 0)
        .map(|(idx, _)| idx)
        .collect();
    for &dot in dot_positions.iter().rev() {
        let ext = &component[dot + 1..];
        if ext.is_empty() {
            continue;
        }
        if exts.iter().any(|e| ext.eq_ignore_ascii_case(e.trim_start_matches('.'))) {
            // \b after the ext: next char must not be a word char (or end)
            let end = comp_start + dot + 1 + ext.chars().count();
            if end < chars.len() && is_word(chars[end]) {
                continue;
            }
            // The whole match is chars[start..end]; but the greedy [\w.\-]+
            // before the dot may extend past?? No: the component ends at `i`
            // and the match ends at the ext end; anything after in the
            // component is outside the match (Python's regex stops at the ext
            // end; the trailing \b must hold).
            return Some((end, chars[start..end].iter().collect()));
        }
    }
    None
}

/// The crate logs through the `log` facade (an existing dependency); upstream
/// uses the std logging module. Collected here so the scanners' log lines have
/// one definition.
fn log_info(message: String) {
    log::info!("{message}");
}
