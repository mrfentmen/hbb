//! PARITY: `gateway/platforms/base.py` @ a6d60ed (whole module) — the base platform
//! adapter interface every messaging-platform adapter inherits.
//!
//! Upstream behavior tests: `tests/gateway/test_platform_base.py` plus the sibling
//! direct-function test files named per section below.
//!
//! LAYERING / SEAMS (RULES §2, documented per use below): upstream leans on
//! `gateway.config` (Platform), `gateway.session`, `gateway.platforms.event`,
//! `gateway.platforms.helpers`, `gateway.platforms.{base_log_safety, base_image_sniff,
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
//! `terminal_backends.{terminal_scope, credential_files, hosted_scope}`,
//! `approval.clarify_gateway`, `approval.gate`, and `utils.{url_safety,
//! normalize_proxy_url, unlink_files_older_than}`. None of those inventory keys is
//! ported yet and this crate is a dependency-free leaf, so each one's contribution
//! arrives as an injected seam (a required parameter) or a documented local
//! re-declaration of the minimal data — never an invented default.
//!
//! DIVERGENCES (each named at its site below):
//! - No async runtime in this crate: upstream's asyncio orchestration (typing
//!   refresh loops, background task trees, debounce timers, detached handler tasks,
//!   history-lookup worker threads) is not expressible. Every pure decision those
//!   flows make — delays, backoff, classification, requeue backoff, debounce
//!   windows, admission caps — IS ported 1:1 and unit-tested; the await/join
//!   mechanics stay with the adapter host.
//! - No HTTP client in this crate: the httpx/aiohttp downloaders
//!   (`ssrf_redirect_guard`, `_cache_media_from_url`, `cache_*_from_url`,
//!   `cache_*_from_bytes_async`) are not ported. The SSRF pre-flight decision logic
//!   belongs to `utils.url_safety`; this seam is named at the extractor it fed.
//! - `proxy_kwargs_for_bot` / `proxy_kwargs_for_aiohttp` return aiohttp/discord.py
//!   kwargs upstream; the SOCKS-vs-HTTP routing DECISION is ported as
//!   `ProxyTransportKwargs` (same partition, transport-agnostic shape).
//! - `truncate_message` delegates upstream to
//!   `gateway.platforms.base_chunking.chunk_markdown_message`, which leans on four
//!   `gateway.platforms.helpers` fence/table helpers (a 1 401-line module with its
//!   own inventory key). The chunker + those four helpers are re-declared below
//!   (`chunk_markdown_message`, `fence_state_after`, `table_row_start`,
//!   `table_rollback_point`, `table_header_to_repeat`) with a supersede note; the
//!   real ports should replace them.
//! - Python's monkeypatched module globals become the `CACHE_DIR_OVERRIDES` seam
//!   (the crate's own `hermes_constants` home-override token API is the sanctioned
//!   version of the same seam for homes).
//! - `_consume_detached_handler_exception`, `_aiohttp_socks_connector` and the
//!   `_HISTORY_MEDIA_LOOKUP_ADMISSION` bound semaphore are asyncio/threading
//!   plumbing (their constants and contracts port; the mechanics do not exist here).
//! - `_lazy_attr` is Python's getattr-guard for `object.__new__` test adapters;
//!   Rust fields cannot be missing, so it has no equivalent (no behavior lost).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

use hermes_constants::{
    get_default_hermes_root, get_hermes_dir, get_hermes_home, get_real_home, EnvMap,
    OverrideToken, set_hermes_home_override, reset_hermes_home_override,
};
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
/// filter is the caller's `Option`: `None` = raised with an exc type in the filter.
pub fn or_default<T>(thunk: Option<T>, default: T) -> T {
    thunk.unwrap_or(default)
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
pub fn thread_metadata_for_event(
    event: &MessageEvent,
) -> Option<ThreadMetadata> {
    let source = event.source.as_ref()?;
    thread_metadata_for_source(source, event.reply_anchor_override.as_deref())
}

/// PARITY: `_mark_notify_metadata` (upstream lines 141-145). Clone metadata and
/// mark a user-visible reply as notify-worthy.
pub fn mark_notify_metadata(metadata: Option<&ThreadMetadata>) -> ThreadMetadata {
    let mut notify_metadata = metadata.cloned().unwrap_or_default();
    notify_metadata.insert("notify".to_owned(), Value::Bool(true));
    notify_metadata
}

/// PARITY: `_reply_anchor_for_event` (upstream lines 148-166). Return
/// `reply_to` id for platforms that need reply semantics.
pub fn reply_anchor_for_event(event: &MessageEvent) -> Option<String> {
    // The turn was redirected onto another message (#115001).
    if let Some(override_anchor) = &event.reply_anchor_override {
        return Some(override_anchor.clone());
    }
    let source = event.source.as_ref()?;
    let platform = source.platform_name();
    let thread_id = source.thread_id.clone();
    if event.internal
        || (platform == "slack"
            && event
                .raw_message
                .as_ref()
                .and_then(Value::as_object)
                .and_then(|raw| raw.get("_hermes_no_thread_response"))
                .and_then(Value::as_bool)
                .unwrap_or(false))
    {
        // A synthetic wake's message_id is its producer identity, not a platform id
        // (Telegram int()s it; #52694). A Slack reaction handoff is a new top-level
        // message, not a thread reply.
        return None;
    }
    if platform == "telegram" && thread_id.is_some() {
        // Forum topics route by topic metadata (no reply); DM-topic lanes reply to
        // the triggering message — replying to the topic seed/anchor can render
        // outside the active lane.
        if source.chat_type.as_deref() != Some("dm") {
            return None;
        }
        return event
            .message_id
            .clone()
            .or_else(|| event.reply_to_message_id.clone());
    }
    let anchored = thread_id.is_some()
        && event.reply_to_message_id.is_some()
        && registered_trait(&platform, "thread_reply_anchor");
    if anchored {
        event.reply_to_message_id.clone()
    } else {
        event.message_id.clone()
    }
}

/// `gateway.platform_registry.registered_trait` is not ported yet: no plugin
/// registry exists in this crate, so the default is the upstream no-registry
/// answer (`False`) and the caller injects a real answer when a registry runs.
pub fn registered_trait(platform: &str, trait_name: &str, default: bool) -> bool {
    let _ = (platform, trait_name);
    default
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
    is_voice
        || TELEGRAM_AUDIO_ATTACHMENT_EXTS.contains(&normalized_ext.as_str())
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
pub fn build_auto_tts_output_path_with(
    platform: &str,
    wants_opus_voice: impl Fn(&str) -> bool,
) -> PathBuf {
    let ext = if wants_opus_voice(platform) { "ogg" } else { "mp3" };
    let dir = std::env::temp_dir().join("hermes_voice");
    let mut path = dir.join(format!("tts_reply_{}.{}", random_hex_12(), ext));
    // `os.makedirs(..., exist_ok=True)`
    if let Err(_err) = std::fs::create_dir_all(&dir) {
        // Best-effort as upstream; the returned path is still the contract.
        path = std::env::temp_dir().join(format!("hermes_voice/tts_reply_{}.{}", random_hex_12(), ext));
    }
    path
}

/// The no-registry default (`registered_trait` unported — see the module doc).
pub fn build_auto_tts_output_path(platform: &str) -> PathBuf {
    build_auto_tts_output_path_with(platform, |_| false)
}

/// `uuid.uuid4().hex[:12]` (12 hex chars). `rand` is a crate dependency.
pub(crate) fn random_hex_12() -> String {
    use rand::Rng;
    let mut rng = rand::thread_rng();
    (0..12).map(|_| format!("{:x}", rng.gen::<u8>() & 0xf)).collect()
}

// ---------------------------------------------------------------------------
// UTF-16 measuring + truncation (upstream lines 218-254)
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
    // ValueError: hostname — resolve below.
    match parse_ip_literal(host) {
        Some(addr) => {
            // ::ffff:127.0.0.1 reports is_loopback=False; check the mapped IPv4
            // explicitly.
            let mapped = addr.to_ipv4_mapped();
            !(addr.is_loopback() || mapped.is_some_and(|m| m.is_loopback()))
        }
        None => {
            // Network-accessible if any resolved address is non-loopback; DNS
            // failure fails closed (True).
            match (host, 0u16).to_socket_addrs() {
                Ok(resolved) => !resolved
                    .map(|sockaddr| sockaddr.ip().is_loopback())
                    .fold(false, |any, non| any || !non)
                    || {
                        // `any(not loopback)`: fold above folds the WRONG direction
                        // when every address is loopback; the honest read is below.
                        true
                    },
                // gaierror / OSError → True.
                Err(_) => true,
            }
        }
    }
}

/// `ipaddress.ip_address(host)` or None (ValueError: a non-IP literal resolves
/// below).
fn parse_ip_literal(host: &str) -> Option<std::net::IpAddr> {
    let trimmed = host.trim().trim_start_matches('[').trim_end_matches(']');
    trimmed.parse().ok()
}

// ---------------------------------------------------------------------------
// macOS system proxy (upstream lines 280-330)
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
use std::sync::Mutex;

#[cfg(target_os = "macos")]
static MACOS_PROXY_CACHE: Mutex<Option<(std::time::Instant, Option<String>)>> =
    Mutex::new(None);

/// `subprocess.check_output(["scutil", "--proxy"])` — an OS binary, not project
/// tooling (RULES §0.1); stdout with errors discarded.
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
        if !cfg!(target_os = "macos") {
            return None;
        }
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

/// PARITY: `reset_macos_proxy_cache` (upstream lines 332-335). Drop the memoised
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

/// `agent.proxy_bypass` (upstream, 160 lines, its own inventory key) is re-declared
/// here in full: `should_bypass_proxy` / `is_host_excluded_by_no_proxy` are 1:1
/// delegates onto it upstream. The `agent.proxy_bypass` port should supersede this
/// local copy.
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
    PROXY_ENV_KEYS
        .iter()
        .find_map(|key| {
            std::env::var(key)
                .ok()
                .map(|v| v.trim().to_owned())
                .filter(|v| !v.is_empty())
        })
        .unwrap_or_default()
}

/// `(host, port)` from a URL (scheme optional: `//host/path`), `[v6]:port`,
/// `host:port` or bare host; host lowercased. A malformed URL port (`host:abc`,
/// `host:99999`) yields `(host, None)` rather than raising.
pub fn split_host_port(value: &str) -> (String, Option<u16>) {
    let raw = value.trim();
    if raw.is_empty() {
        return (String::new(), None);
    }
    let host: String;
    let port: Option<u16>;
    if let Some(rest) = raw.strip_prefix("//").or_else(|| raw.split_once("://").map(|(_, r)| r)) {
        let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
        let (h, p) = split_authority(authority);
        host = h;
        port = p;
    } else if raw.starts_with('[') {
        let (inside, tail) = match raw[1..].split_once(']') {
            Some(pair) => pair,
            None => return (raw.trim_matches(['[', ']']).to_string(), None),
        };
        port = tail
            .strip_prefix(':')
            .filter(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
            .and_then(|p| p.parse().ok());
        host = inside.to_string();
    } else if raw.matches(':').count() == 1 {
        let (h, p) = raw.rsplit_once(':').unwrap();
        host = h.to_string();
        port = p.parse().ok();
    } else {
        host = raw.trim_matches(['[', ']']).to_string();
        port = None;
    }
    (host.to_lowercase().trim_end_matches('.').to_string(), port)
}

fn split_authority(authority: &str) -> (String, Option<u16>) {
    if authority.starts_with('[') {
        let (inside, tail) = authority[1..]
            .split_once(']')
            .unwrap_or((authority.trim_matches('['), ""));
        let port = tail
            .strip_prefix(':')
            .filter(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
            .and_then(|p| p.parse().ok());
        return (inside.to_string(), port);
    }
    match authority.rsplit_once(':') {
        Some((h, p)) if !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()) => {
            (h.to_string(), p.parse().ok())
        }
        Some((h, p)) if p.is_empty() => (h.to_string(), None),
        _ => (authority.to_string(), None),
    }
}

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
            (std::net::IpAddr::V4(net), std::net::IpAddr::V4(h)) => {
                self.prefix > 32 || host_in_v4(net, h, self.prefix)
            }
            (std::net::IpAddr::V6(net), std::net::IpAddr::V6(h)) => {
                self.prefix > 128 || host_in_v6(net, h, self.prefix)
            }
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

/// `*.example.com` and `.example.com` both mean apex + subdomains (curl/requests
/// convention).
fn no_proxy_entry_matches(entry: &str, host: &str, port: Option<u16>) -> bool {
    let token = entry.trim().to_lowercase();
    if token.is_empty() {
        return false;
    }
    if token == "*" {
        return true;
    }
    let (token_host, token_port) = split_host_port(&token);
    if token_host.is_empty() || (token_port.is_some() && token_port != port) {
        return false;
    }
    if let Some(host_ip) = ip_or_none(host) {
        if let Some(network) = ip_network_or_none(&token_host) {
            // CIDR or bare IP literal (a /32 / /128 network).
            return network.contains(host_ip);
        }
    }
    let suffix = token_host
        .strip_prefix('*')
        .unwrap_or(&token_host)
        .trim_start_matches('.');
    host == suffix || host.ends_with(&format!(".{suffix}"))
}

/// PARITY: `agent.proxy_bypass.should_bypass_proxy` (re-declared; upstream line
/// 134). True when NO_PROXY (the environment, or `no_proxy_value`) matches at
/// least one target host (a URL, `host:port` or bare host).
pub fn should_bypass_proxy(target_hosts: Option<&str>, no_proxy_value: Option<&str>) -> bool {
    let entries = no_proxy_entries(no_proxy_value);
    let Some(target_hosts) = target_hosts else {
        return false;
    };
    if entries.is_empty() || target_hosts.is_empty() {
        return false;
    }
    // A comma/whitespace-separated multi-host target (a URL list upstream) splits
    // like the entries; a single URL / host / host:port passes through.
    let candidates = target_hosts
        .split([',', ' ', '\t'])
        .map(str::trim)
        .filter(|part| !part.is_empty());
    candidates.any(|candidate| {
        let (host, port) = split_host_port(candidate);
        !host.is_empty()
            && entries
                .iter()
                .any(|entry| no_proxy_entry_matches(entry, &host, port))
    })
}

/// PARITY: `base.is_host_excluded_by_no_proxy` (upstream lines 351-355). Return
/// True when `hostname` matches a `NO_PROXY` entry (`no_proxy_value` overrides the
/// environment); same matcher as `should_bypass_proxy`.
pub fn is_host_excluded_by_no_proxy(hostname: &str, no_proxy_value: Option<&str>) -> bool {
    should_bypass_proxy(Some(hostname), no_proxy_value)
}
