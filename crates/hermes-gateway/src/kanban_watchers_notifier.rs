//! Per-subscription collection and delivery of terminal Kanban task events.
//!
//! PARITY: `gateway/kanban_watchers_notifier.py` @ a6d60ed (whole module).
//!
//! The tick loop itself belongs to the gateway runner (upstream
//! `GatewayKanbanWatchersMixin._kanban_notifier_watcher`); this module owns the
//! per-tick claim policy and the per-subscription delivery state machine.
//! Database claims, adapter sends and wake admission are boundary operations,
//! so they arrive through [`NotifierOps`]; the policy decisions stay here.
//!
//! DIVERGENCE: upstream `t()` renders from the user's locale. This crate has no
//! i18n layer yet, so the English strings are the bundled `locales/en.yaml`
//! values at the pin. Profile scopes, adapter credentials and the async
//! event loop are owned by the gateway layer, not by this leaf.

use std::any::Any;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use serde_json::Value;

/// Opaque adapter handle; the gateway layer casts it to its concrete adapter.
pub type AdapterHandle = Arc<dyn Any + Send + Sync>;
/// Identifies one subscription's failure counter, as upstream `sub_key`.
pub type SubscriptionKey = (String, String, String, String);

/// PARITY: `TERMINAL_KINDS` (upstream line 47).
pub const TERMINAL_KINDS: &[&str] = &[
    "completed",
    "blocked",
    "gave_up",
    "crashed",
    "timed_out",
    "status",
    "archived",
    "unblocked",
    "block_loop_detected",
    "review_requested",
    "changes_requested",
];
/// PARITY: `_WAKE_KINDS` (upstream line 50), in the order wake status is built.
pub const WAKE_KINDS: &[&str] = &[
    "completed",
    "gave_up",
    "crashed",
    "timed_out",
    "blocked",
    "review_requested",
    "changes_requested",
    "block_loop_detected",
];
/// PARITY: `MAX_SEND_FAILURES` (upstream line 75): 12 ticks at 5s ≈ one minute.
pub const MAX_SEND_FAILURES: u32 = 12;
/// PARITY: `_THREAD_CHAT_TYPES` (upstream line 122).
pub const THREAD_CHAT_TYPES: &[&str] = &[
    "thread",
    "forum",
    "forum_post",
    "forum-post",
    "topic",
];

/// PARITY: membership in `TERMINAL_KINDS`.
pub fn is_terminal_kind(kind: &str) -> bool {
    TERMINAL_KINDS.contains(&kind)
}

/// PARITY: membership in `_WAKE_KINDS`.
pub fn is_wake_kind(kind: &str) -> bool {
    WAKE_KINDS.contains(&kind)
}

/// PARITY: `diagnostic_event` (upstream lines 53-59). Infrastructure
/// attention is distinct from an explicit owner decision.
pub fn diagnostic_event(kind: &str, payload: Option<&Value>) -> bool {
    match kind {
        "crashed" | "timed_out" | "gave_up" => true,
        "blocked" | "block_loop_detected" => {
            payload
                .and_then(|value| value.get("kind"))
                .and_then(Value::as_str)
                != Some("needs_input")
        }
        "status" => matches!(
            payload
                .and_then(|value| value.get("status"))
                .and_then(Value::as_str),
            Some("blocked" | "triage")
        ),
        _ => false,
    }
}

fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(flag) => *flag,
        Value::Number(number) => number.as_f64().is_some_and(|number| number != 0.0),
        Value::String(text) => !text.is_empty(),
        Value::Array(items) => !items.is_empty(),
        Value::Object(items) => !items.is_empty(),
    }
}

/// PARITY: `_payload` (upstream line 393) — present and truthy only.
fn payload_value<'a>(event: &'a Event, key: &str) -> Option<&'a Value> {
    event
        .payload
        .as_ref()
        .and_then(|payload| payload.get(key))
        .filter(|value| truthy(value))
}

fn payload_text(event: &Event, key: &str) -> Option<String> {
    payload_value(event, key).map(|value| match value {
        Value::String(text) => text.clone(),
        other => other.to_string(),
    })
}

fn payload_i64(event: &Event, key: &str) -> Option<i64> {
    match payload_value(event, key)? {
        Value::Number(number) => number.as_i64().or_else(|| number.as_f64().map(|n| n as i64)),
        Value::String(text) => text.trim().parse().ok(),
        _ => None,
    }
}

fn known_prefix_at(chars: &[char], index: usize) -> Option<usize> {
    const PREFIXES: &[&str] = &[
        "github_pat_",
        "glpat-",
        "xoxb-",
        "xoxp-",
        "xoxa-",
        "xoxs-",
        "ghp_",
        "gho_",
        "ghu_",
        "ghs_",
        "AKIA",
        "ASIA",
        "AIza",
        "sk-",
    ];
    let rest: String = chars[index..].iter().collect();
    PREFIXES
        .iter()
        .find(|prefix| rest.starts_with(**prefix))
        .map(|prefix| prefix.len())
}

fn is_token_char(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.' | '/' | '+' | '=')
}

fn is_secret_key(key: &str) -> bool {
    let key = key.to_ascii_lowercase();
    [
        "token",
        "secret",
        "password",
        "passwd",
        "api_key",
        "apikey",
        "api-key",
        "credential",
        "authorization",
    ]
    .iter()
    .any(|needle| key.contains(needle))
}

/// A narrow, real redaction pass for the fields this module sends externally.
/// It covers credential shapes, credential-named assignments and URL userinfo;
/// the full upstream redactor lives in a different crate.
fn redact_credentials(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut masked = String::new();
    let mut index = 0;
    while index < chars.len() {
        if let Some(prefix_len) = known_prefix_at(&chars, index) {
            let mut end = index + prefix_len;
            while end < chars.len() && is_token_char(chars[end]) {
                end += 1;
            }
            masked.push_str("[redacted]");
            index = end;
            continue;
        }
        masked.push(chars[index]);
        index += 1;
    }

    // Assignment redaction runs on the prefix-masked text so a key-named
    // field whose value had no recognizable prefix is still masked.
    let chars: Vec<char> = masked.chars().collect();
    let mut out = String::new();
    let mut index = 0;
    while index < chars.len() {
        let mut key_end = index;
        while key_end < chars.len()
            && (chars[key_end].is_ascii_alphanumeric() || matches!(chars[key_end], '_' | '-'))
        {
            key_end += 1;
        }
        if key_end > index
            && key_end + 1 < chars.len()
            && chars[key_end] == '='
            && is_secret_key(&chars[index..key_end].iter().collect::<String>())
        {
            let value_start = key_end + 1;
            let mut end = value_start;
            while end < chars.len() && !chars[end].is_whitespace() && !matches!(chars[end], ',' | ';') {
                end += 1;
            }
            for ch in &chars[index..=key_end] {
                out.push(*ch);
            }
            out.push_str("[redacted]");
            index = end;
            continue;
        }
        out.push(chars[index]);
        index += 1;
    }

    // URL userinfo (`scheme://user:pass@host`) — never echo the credential.
    if let Some(scheme_end) = out.find("://") {
        let authority_start = scheme_end + 3;
        if let Some(relative_at) = out[authority_start..].find('@') {
            let at = authority_start + relative_at;
            let authority = &out[authority_start..at];
            if authority.contains(':') {
                out.replace_range(authority_start..at, "***:***");
            }
        }
    }
    out
}

fn starts_with_local_path(chars: &[char]) -> bool {
    const ROOTS: &[&str] = &[
        "/Users/",
        "/home/",
        "/private/",
        "/tmp/",
        "/var/",
        "/etc/",
        "/workspace/",
    ];
    let rest: String = chars.iter().collect();
    ROOTS.iter().any(|root| rest.starts_with(root))
        || (chars.len() > 2
            && chars[0].is_ascii_alphabetic()
            && chars[1] == ':'
            && chars[2] == '\\')
}

fn mask_local_paths(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::new();
    let mut index = 0;
    while index < chars.len() {
        let preceded_by_word = index > 0
            && (chars[index - 1].is_alphanumeric()
                || matches!(chars[index - 1], '_' | ':' | '/'));
        if !preceded_by_word && starts_with_local_path(&chars[index..]) {
            let mut end = index;
            while end < chars.len()
                && !chars[end].is_whitespace()
                && !matches!(chars[end], ',' | ';')
            {
                end += 1;
            }
            out.push_str("[local path]");
            index = end;
            continue;
        }
        out.push(chars[index]);
        index += 1;
    }
    out
}

/// PARITY: `_safe_review_reason` (upstream lines 80-88): redact, replace local
/// paths, collapse whitespace, then truncate to `limit` characters.
pub fn safe_review_reason(value: Option<&str>, limit: usize) -> String {
    let reason = value.unwrap_or("");
    let reason = mask_local_paths(&redact_credentials(reason));
    let reason = reason.split_whitespace().collect::<Vec<_>>().join(" ");
    let count = reason.chars().count();
    if count > limit {
        let mut clipped: String = reason.chars().take(limit.saturating_sub(1)).collect();
        clipped = clipped.trim_end().to_string();
        clipped.push('…');
        clipped
    } else {
        reason
    }
}

/// PARITY: `_wake_scope_id` (upstream lines 91-115). Persisted metadata wins;
/// the adapter lookup is a seam and a lookup failure yields no scope.
pub fn wake_scope_id<F>(
    metadata: Option<&Value>,
    chat_id: &str,
    resolver: F,
) -> Option<String>
where
    F: Fn(&str) -> Result<Option<String>, String>,
{
    if let Some(object) = metadata.and_then(Value::as_object) {
        for key in ["scope_id", "guild_id", "slack_team_id", "team_id"] {
            if let Some(value) = object.get(key).filter(|value| truthy(value)) {
                return Some(match value {
                    Value::String(text) => text.clone(),
                    other => other.to_string(),
                });
            }
        }
    }
    match resolver(chat_id) {
        Ok(Some(scope)) if !scope.is_empty() => Some(scope),
        Ok(_) => None,
        Err(error) => {
            log::debug!("kanban notifier: scope lookup failed for chat {}: {}", chat_id, error);
            None
        }
    }
}

/// PARITY: `_chat_type_of` (upstream lines 125-127).
pub fn chat_type_of(sub: &Subscription, metadata: Option<&Value>) -> String {
    let stored = sub.chat_type.as_deref().filter(|text| !text.is_empty());
    let from_metadata = metadata
        .and_then(|value| value.get("chat_type"))
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty());
    stored
        .or(from_metadata)
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase()
}

fn is_thread_chat_type(chat_type: &str) -> bool {
    THREAD_CHAT_TYPES.contains(&chat_type)
}

fn thread_like(sub: &Subscription, metadata: Option<&Value>) -> bool {
    sub.thread_id.as_deref().is_some_and(|id| !id.is_empty())
        || is_thread_chat_type(&chat_type_of(sub, metadata))
}

/// PARITY: `_ANCHORLESS_WARNED` / `_UNROUTABLE_WARNED` (upstream lines 118-162):
/// one warning per subscription row, not one per tick.
#[derive(Default)]
pub struct WarnOnce {
    seen: HashSet<SubscriptionKey>,
}

impl WarnOnce {
    /// PARITY: `_warn_anchorless_thread_sub_once`.
    pub fn anchorless_thread(&mut self, sub: &Subscription, platform: &str) -> bool {
        let metadata = sub.delivery_metadata.as_ref();
        let parent = metadata
            .and_then(|value| value.get("parent_chat_id"))
            .and_then(Value::as_str)
            .unwrap_or("");
        if !thread_like(sub, metadata) || !parent.is_empty() {
            return false;
        }
        if !self.seen.insert(subscription_key(sub, platform)) {
            return false;
        }
        log::warn!(
            "kanban notifier: subscription for {} on {} thread {} has no parent_chat_id anchor and matched no profile route; it will not be delivered. Re-subscribe with `hermes kanban notify-subscribe ... --parent-chat-id <channel id> [--guild-id <guild id>]`.",
            sub.task_id,
            platform,
            sub.chat_id
        );
        true
    }

    /// PARITY: `_warn_unroutable_sub_once`; `detail` is already a formatted
    /// part of the message because upstream passes a format string with args.
    pub fn unroutable(&mut self, sub: &Subscription, platform: &str, detail: &str) -> bool {
        if !self.seen.insert(subscription_key(sub, platform)) {
            return false;
        }
        log::warn!(
            "kanban notifier: subscription for {} on {} chat {} {}.",
            sub.task_id,
            platform,
            sub.chat_id,
            detail
        );
        true
    }

    pub fn len(&self) -> usize {
        self.seen.len()
    }

    pub fn is_empty(&self) -> bool {
        self.seen.is_empty()
    }
}

/// PARITY: `subscription_key` built in `_KanbanNotification.__init__` (line 535)
/// and used for per-subscription failure counts.
pub fn subscription_key(sub: &Subscription, platform: &str) -> SubscriptionKey {
    (
        sub.task_id.clone(),
        platform.to_string(),
        sub.chat_id.clone(),
        sub.thread_id.clone().unwrap_or_default(),
    )
}

/// PARITY: `_platform_names` (upstream line 165): lower-cased platform names.
pub fn platform_names<S: AsRef<str>>(names: impl IntoIterator<Item = S>) -> HashSet<String> {
    names
        .into_iter()
        .map(|name| name.as_ref().to_ascii_lowercase())
        .collect()
}

fn metadata_text(metadata: Option<&Value>, key: &str) -> Option<String> {
    metadata
        .and_then(|value| value.get(key))
        .filter(|value| truthy(value))
        .map(|value| match value {
            Value::String(text) => text.clone(),
            other => other.to_string(),
        })
}

fn bot_profile_key(profile: Option<&str>) -> Option<&str> {
    let name = profile.unwrap_or("").trim();
    if name.is_empty() || name == "default" {
        None
    } else {
        Some(name)
    }
}

fn is_whatsapp_non_user_chat(chat_id: &str) -> bool {
    ["@g.us", "@broadcast", "@newsletter"]
        .iter()
        .any(|suffix| chat_id.trim().to_ascii_lowercase().ends_with(suffix))
}

fn normalized_whatsapp_id(id: &str) -> &str {
    let id = id.trim();
    let id = id.strip_prefix('+').unwrap_or(id);
    id.split(':').next().unwrap_or(id).split('@').next().unwrap_or(id)
}

/// PARITY: `profile_routing._whatsapp_user_chat_ids_match` (upstream lines
/// 32-48). LID-to-phone mapping files are owned by the WhatsApp bridge and are
/// not part of this crate; only normalized identity is compared here.
fn whatsapp_user_ids_match(platform: &str, left: &str, right: &str) -> bool {
    if !["whatsapp", "whatsapp_cloud"].contains(&platform)
        || is_whatsapp_non_user_chat(left)
        || is_whatsapp_non_user_chat(right)
    {
        return false;
    }
    normalized_whatsapp_id(left) == normalized_whatsapp_id(right)
}

/// The discriminator bundle `ProfileRoute.matches` checks.
#[derive(Clone, Copy, Debug, Default)]
pub struct RouteMatch<'a> {
    pub platform: &'a str,
    pub guild_id: Option<&'a str>,
    pub chat_id: Option<&'a str>,
    pub thread_id: Option<&'a str>,
    pub parent_chat_id: Option<&'a str>,
    pub adapter_profile: Option<&'a str>,
    pub user_id: Option<&'a str>,
}

/// PARITY: `ProfileRoute.matches` (upstream `profile_routing.py` lines 81-108).
#[derive(Clone, Debug)]
pub struct ProfileRoute {
    pub name: String,
    pub platform: String,
    pub profile: String,
    pub guild_id: Option<String>,
    pub chat_id: Option<String>,
    pub thread_id: Option<String>,
    pub user_id: Option<String>,
    pub enabled: bool,
    pub bot_profile: Option<String>,
}

impl ProfileRoute {
    pub fn matches(&self, criteria: &RouteMatch<'_>) -> bool {
        if !self.enabled || self.platform != criteria.platform {
            return false;
        }
        if bot_profile_key(self.bot_profile.as_deref())
            != bot_profile_key(criteria.adapter_profile)
        {
            return false;
        }
        if let Some(expected) = self.user_id.as_deref() {
            if expected.trim().is_empty() || Some(expected) != criteria.user_id {
                return false;
            }
        }
        if let Some(expected) = self.thread_id.as_deref().filter(|id| !id.is_empty()) {
            if Some(expected) != criteria.thread_id {
                return false;
            }
        }
        if let Some(expected) = self.chat_id.as_deref().filter(|id| !id.is_empty()) {
            let exact = Some(expected) == criteria.chat_id
                || Some(expected) == criteria.parent_chat_id;
            let aliased = criteria
                .chat_id
                .is_some_and(|id| whatsapp_user_ids_match(criteria.platform, expected, id))
                || criteria.parent_chat_id.is_some_and(|id| {
                    whatsapp_user_ids_match(criteria.platform, expected, id)
                });
            if !exact && !aliased {
                return false;
            }
        }
        !self
            .guild_id
            .as_deref()
            .filter(|id| !id.is_empty())
            .is_some_and(|expected| Some(expected) != criteria.guild_id)
    }

    /// PARITY: `ProfileRoute.specificity` (upstream line 79) for sorted routes.
    pub fn specificity(&self) -> u32 {
        2 * u32::from(self.guild_id.is_some())
            + 4 * u32::from(self.chat_id.is_some())
            + 8 * u32::from(self.thread_id.is_some())
            + 16 * u32::from(self.user_id.is_some())
    }
}

/// The resolved adapters for a destination: upstream's authorization adapter
/// and the platform's primary adapter, both supplied by the gateway layer.
pub struct AdapterChoices {
    pub authorized: Option<AdapterHandle>,
    pub primary: Option<AdapterHandle>,
}

/// The runner facts `_adapter_for_subscription` reads. Cheap values are
/// precomputed by the caller; the credential and state-store lookups stay
/// boundary operations in that layer.
pub struct RouteContext<'a> {
    pub multiplex: bool,
    pub routes: &'a [ProfileRoute],
    pub profile_adapters: &'a HashMap<String, HashSet<String>>,
    pub notifier_profile: Option<&'a str>,
    pub primary_profile: &'a str,
    pub served_profiles: &'a HashSet<String>,
    pub session_owned_by_profile: bool,
}

fn non_empty<'a>(value: Option<&'a str>) -> Option<&'a str> {
    value.filter(|text| !text.is_empty())
}

/// PARITY: `_adapter_for_subscription` (upstream lines 170-239). Resolve a
/// durable route without turning a missing secondary bot into primary
/// authority.
pub fn adapter_for_subscription(
    choices: AdapterChoices,
    platform: &str,
    sub: &Subscription,
    owner_profile: Option<&str>,
    context: &RouteContext<'_>,
    warns: &mut WarnOnce,
) -> Option<AdapterHandle> {
    let authorized = choices.authorized;
    let primary = choices.primary;
    if let Some(adapter) = authorized
        .as_ref()
        .filter(|adapter| primary.as_ref().is_none_or(|p| !Arc::ptr_eq(adapter, p)))
    {
        return Some(Arc::clone(adapter));
    }
    if !context.multiplex {
        return authorized;
    }

    let profile = non_empty(owner_profile)
        .or_else(|| non_empty(context.notifier_profile))
        .unwrap_or(context.primary_profile);
    let own_adapters = context.profile_adapters.get(profile);
    if own_adapters.is_some_and(|platforms| platforms.contains(platform)) {
        return None;
    }

    let metadata = sub.delivery_metadata.as_ref();
    let guild = metadata_text(metadata, "scope_id").or_else(|| metadata_text(metadata, "guild_id"));
    let parent = metadata_text(metadata, "parent_chat_id");
    let user_id = non_empty(sub.user_id.as_deref()).map(str::to_string);
    let thread_like = thread_like(sub, metadata);
    let stated_type = metadata
        .and_then(|value| value.get("chat_type"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    let hosted_parent = if thread_like
        && !stated_type.is_empty()
        && !is_thread_chat_type(&stated_type)
    {
        Some(sub.chat_id.clone())
    } else {
        None
    };

    for route in context.routes {
        if route.matches(&RouteMatch {
            platform,
            guild_id: guild.as_deref(),
            chat_id: Some(&sub.chat_id),
            thread_id: sub.thread_id.as_deref(),
            parent_chat_id: parent.as_deref(),
            adapter_profile: None,
            user_id: user_id.as_deref(),
        }) {
            if route.profile != profile {
                warns.unroutable(
                    sub,
                    platform,
                    &format!(
                        "is stamped with profile {} but a profile_routes entry pins that chat to profile {}; it will not be delivered. Re-subscribe with `hermes kanban notify-subscribe ... --notifier-profile {}`",
                        profile, route.profile, route.profile
                    ),
                );
                return None;
            }
            return if context.served_profiles.contains(profile) {
                primary.clone()
            } else {
                None
            };
        }
        let fallback_parent = parent
            .as_deref()
            .or(hosted_parent.as_deref())
            .or_else(|| if thread_like { route.chat_id.as_deref() } else { None });
        let fallback_guild = guild.as_deref().or(route.guild_id.as_deref());
        let fallback_user = user_id.as_deref().or(route.user_id.as_deref());
        if route.matches(&RouteMatch {
            platform,
            guild_id: fallback_guild,
            chat_id: Some(&sub.chat_id),
            thread_id: sub.thread_id.as_deref(),
            parent_chat_id: fallback_parent,
            adapter_profile: None,
            user_id: fallback_user,
        }) {
            return None;
        }
    }

    if profile != context.primary_profile
        && platform == "api_server"
        && context.session_owned_by_profile
    {
        return primary;
    }
    if profile == context.primary_profile {
        return primary;
    }
    None
}

/// Inputs to one notifier tick's claim policy.
pub struct CollectorConfig {
    pub notifier_profile: Option<String>,
    pub include_unowned: bool,
    pub gc_due: bool,
    pub gc_retention_days: u32,
}

/// PARITY: `_Collector.__init__` (upstream lines 248-269).
pub fn notifier_profiles(
    config: &CollectorConfig,
    profile_adapters: &HashMap<String, HashSet<String>>,
    multiplex: bool,
    routes: &[ProfileRoute],
    primary_platforms: &HashSet<String>,
) -> HashSet<String> {
    let mut profiles = HashSet::new();
    if let Some(profile) = non_empty(config.notifier_profile.as_deref()) {
        profiles.insert(profile.to_string());
    }
    for profile in profile_adapters.keys() {
        if !profile.trim().is_empty() {
            profiles.insert(profile.trim().to_string());
        }
    }
    if multiplex {
        for route in routes {
            if route.enabled
                && route.platform != "api_server"
                && primary_platforms.contains(&route.platform.to_ascii_lowercase())
            {
                profiles.insert(route.profile.clone());
            }
        }
    }
    profiles
}

/// PARITY: `_Collector.active_platforms` (upstream lines 268-269).
pub fn active_platforms(
    primary_platforms: &HashSet<String>,
    profile_adapters: &HashMap<String, HashSet<String>>,
) -> HashSet<String> {
    let mut platforms = primary_platforms.clone();
    for secondary in profile_adapters.values() {
        platforms.extend(secondary.iter().map(|name| name.to_ascii_lowercase()));
    }
    platforms
}

/// A board returned by `_list_boards`.
#[derive(Clone, Debug)]
pub struct BoardMeta {
    pub slug: String,
    pub db_path: Option<String>,
}

fn expand_home(path: &str) -> String {
    if path == "~" {
        std::env::var("HOME").unwrap_or_else(|_| "~".to_string())
    } else if let Some(rest) = path.strip_prefix("~/") {
        let home = std::env::var("HOME").unwrap_or_else(|_| "~".to_string());
        format!("{home}/{rest}")
    } else {
        path.to_string()
    }
}

/// PARITY: `collect()`'s pin-first dedup (upstream lines 279-293): one poll per
/// resolved DB path, never one per slug when `HERMES_KANBAN_DB` pins the board.
pub fn resolve_board_paths(
    boards: &[BoardMeta],
    default_path: impl Fn(&str) -> Option<String>,
) -> Vec<(String, String)> {
    let mut seen = HashSet::new();
    let mut resolved = Vec::new();
    for board in boards {
        let slug = if board.slug.is_empty() {
            "default".to_string()
        } else {
            board.slug.clone()
        };
        let path = board
            .db_path
            .as_deref()
            .map(expand_home)
            .or_else(|| default_path(&slug).map(|path| expand_home(&path)));
        let full = match path {
            Some(path) => {
                let candidate = Path::new(&path).to_path_buf();
                if candidate.is_absolute() {
                    path
                } else {
                    std::env::current_dir()
                        .unwrap_or_default()
                        .join(candidate)
                        .to_string_lossy()
                        .into_owned()
                }
            }
            None => format!("slug:{slug}"),
        };
        if seen.insert(full.clone()) {
            resolved.push((slug, full));
        } else {
            log::debug!("kanban notifier: skipping duplicate board slug {} for DB {}", slug, full);
        }
    }
    resolved
}

/// PARITY: `_board_has_subs` (upstream lines 296-309): a zero count means no
/// writable connect; a failed read-only probe falls back to the writable open.
pub fn board_needs_writable_open(subscription_count: Result<usize, ()>) -> bool {
    match subscription_count {
        Ok(count) => count != 0,
        Err(_) => true,
    }
}

/// PARITY: `_claim_for_sub` (upstream lines 321-332).
pub enum ClaimGate {
    Claim,
    InactivePlatform,
    NoAdapter,
}

/// PARITY: the pre-claim gates in `_claim_for_sub`.
pub fn claim_gate(sub: &Subscription, platforms: &HashSet<String>, has_adapter: bool) -> ClaimGate {
    let platform = sub.platform.to_ascii_lowercase();
    if !platforms.contains(&platform) {
        let shown = if platform.is_empty() {
            "<missing>"
        } else {
            platform.as_str()
        };
        log::debug!(
            "kanban notifier: subscription for {} on {} skipped; adapter not connected",
            sub.task_id,
            shown
        );
        return ClaimGate::InactivePlatform;
    }
    if !has_adapter {
        return ClaimGate::NoAdapter;
    }
    ClaimGate::Claim
}

/// One task record as the notifier reads it.
#[derive(Clone, Debug, Default)]
pub struct Task {
    pub id: String,
    pub title: String,
    pub assignee: String,
    pub session_id: String,
    pub result: String,
    pub status: String,
}

/// One terminal event claimed for a subscription.
#[derive(Clone, Debug)]
pub struct Event {
    pub id: i64,
    pub kind: String,
    pub payload: Option<Value>,
}

impl Event {
    pub fn new(id: i64, kind: impl Into<String>, payload: Option<Value>) -> Self {
        Self {
            id,
            kind: kind.into(),
            payload,
        }
    }
}

/// One subscription row, with the fields the notifier reads.
#[derive(Clone, Debug, Default)]
pub struct Subscription {
    pub task_id: String,
    pub platform: String,
    pub chat_id: String,
    pub thread_id: Option<String>,
    pub user_id: Option<String>,
    pub user_id_alt: Option<String>,
    pub chat_type: Option<String>,
    pub notifier_profile: Option<String>,
    pub delivery_mode: Option<String>,
    pub last_ping_event_id: i64,
    pub delivery_metadata: Option<Value>,
}

impl Subscription {
    fn wake_agent(&self) -> bool {
        matches!(self.delivery_mode.as_deref(), Some("notify+wake" | "wake"))
    }

    fn send_passive(&self) -> bool {
        self.delivery_mode.as_deref() != Some("wake")
    }
}

/// One claimed batch, produced by the collector and consumed by delivery.
#[derive(Clone, Debug)]
pub struct Claim {
    pub sub: Subscription,
    pub events: Vec<Event>,
    pub task: Option<Task>,
    pub board: Option<String>,
    pub cursor: i64,
    pub old_cursor: i64,
}

/// Header parts shared by ping and wake rendering.
#[derive(Clone, Debug, Default)]
pub struct NotificationView {
    pub head: String,
    pub title: String,
    pub board_tag: String,
    pub task_id: String,
}

impl NotificationView {
    /// PARITY: `_KanbanNotification.__init__` (upstream lines 523-535).
    pub fn from_claim(claim: &Claim) -> Self {
        let board_tag = claim
            .board
            .as_deref()
            .map(|board| format!("[{board}] "))
            .unwrap_or_default();
        let title = claim
            .task
            .as_ref()
            .map(|task| task.title.clone())
            .unwrap_or_else(|| claim.sub.task_id.clone());
        let title: String = title.chars().take(120).collect();
        let assignee_tag = claim
            .task
            .as_ref()
            .filter(|task| !task.assignee.is_empty())
            .map(|task| format!("@{} ", task.assignee))
            .unwrap_or_default();
        Self {
            head: format!("{board_tag}{assignee_tag}Kanban {}", claim.sub.task_id),
            title,
            board_tag,
            task_id: claim.sub.task_id.clone(),
        }
    }
}

/// PARITY: the wake fields accumulated by `format_event`.
#[derive(Clone, Debug, Default)]
pub struct FormatState {
    pub handoff: Option<String>,
    pub review_detail: Option<String>,
}

fn first_line(text: &str, limit: usize) -> String {
    let trimmed = text.trim();
    let line = trimmed.lines().next().unwrap_or("");
    line.chars().take(limit).collect()
}

fn clip(
    event: &Event,
    key: &str,
    template: &str,
    limit: usize,
) -> String {
    payload_text(event, key)
        .map(|value| template.replace("{value}", &value.chars().take(limit).collect::<String>()))
        .unwrap_or_default()
}

fn python_round_minutes(seconds: i64) -> i64 {
    let minutes = seconds / 60;
    let remainder = seconds % 60;
    match remainder.cmp(&30) {
        std::cmp::Ordering::Less => minutes,
        std::cmp::Ordering::Greater => minutes + 1,
        std::cmp::Ordering::Equal => {
            if minutes % 2 == 0 {
                minutes
            } else {
                minutes + 1
            }
        }
    }
}

/// PARITY: `format_event` and `_EVENT_FORMATTERS` (upstream lines 411-504,
/// 581-591). `None` means a silent kind. Strings are `locales/en.yaml` @
/// a6d60ed.
pub fn format_event(
    event: &Event,
    view: &NotificationView,
    state: &mut FormatState,
    task_result: &str,
) -> Option<String> {
    let mut handoff = None;
    let mut review_detail = None;
    let message = match event.kind.as_str() {
        "completed" => {
            let summary = payload_text(event, "summary").filter(|text| !text.is_empty());
            let wake = summary
                .map(|summary| first_line(&summary, 200))
                .or_else(|| (!task_result.is_empty()).then(|| first_line(task_result, 160)));
            let displayed = wake
                .as_ref()
                .map(|handoff| format!("\n{handoff}"))
                .unwrap_or_default();
            handoff = wake;
            format!("✔ {} done — {}{}", view.head, view.title, displayed)
        }
        "review_requested" => {
            if let Some(summary) = payload_text(event, "summary") {
                let clipped: String = summary.chars().take(200).collect();
                handoff = Some(first_line(&summary, 200));
                format!("👀 {} ready for review — {}\n{}", view.head, view.title, clipped)
            } else {
                format!("👀 {} ready for review — {}", view.head, view.title)
            }
        }
        "changes_requested" => {
            let payload = event.payload.as_ref();
            let reason = safe_review_reason(
                payload
                    .and_then(|value| value.get("reason"))
                    .and_then(|value| match value {
                        Value::String(text) => Some(text.as_str()),
                        _ => None,
                    }),
                160,
            );
            let reason = if reason.is_empty() {
                "reviewer feedback requires changes".to_string()
            } else {
                reason
            };
            let reviewer = safe_review_reason(
                payload
                    .and_then(|value| value.get("reviewer"))
                    .and_then(Value::as_str),
                48,
            );
            let implementer = safe_review_reason(
                payload
                    .and_then(|value| value.get("implementer"))
                    .and_then(Value::as_str),
                48,
            );
            let mut provenance = String::new();
            if !reviewer.is_empty() {
                provenance.push_str(&format!(" — reviewer @{reviewer}"));
            }
            if !implementer.is_empty() {
                provenance.push_str(&format!(" → implementer @{implementer}"));
            }
            review_detail = Some(reason.clone());
            format!(
                "🛑 {}Kanban {} review requested changes/BLOCK: {}{}",
                view.board_tag, view.task_id, reason, provenance
            )
        }
        "block_loop_detected" => {
            let decision = payload_value(event, "kind").and_then(Value::as_str) == Some("needs_input");
            let why = if decision {
                "needs a human decision"
            } else {
                "for orchestration attention"
            };
            format!(
                "🛑 {} routed to TRIAGE — {}{}{}",
                view.head,
                why,
                clip(event, "recurrences", " (blocked {value}x for the same cause)", 200),
                clip(event, "reason", ": {value}", 160)
            )
        }
        "gave_up" => {
            let count = payload_i64(event, "failures")
                .map(|count| format!("it failed {count} times in a row"))
                .unwrap_or_else(|| "it kept failing".to_string());
            let last = clip(event, "error", " (last: {value})", 160);
            format!(
                "⛔ {} is now blocked: {}{}. Fix the cause, then `hermes kanban unblock {}` (or `hermes kanban reassign {}`). Logs: `hermes kanban log {}`.",
                view.head, count, last, view.task_id, view.task_id, view.task_id
            )
        }
        "timed_out" => {
            let seconds = payload_i64(event, "limit_seconds").unwrap_or(0);
            let minutes = if seconds > 0 {
                python_round_minutes(seconds).max(1)
            } else {
                0
            };
            let span = if minutes > 0 {
                format!("its {minutes}-minute limit")
            } else {
                "its time limit".to_string()
            };
            format!("⏱ {} ran past {} and was stopped; it will be retried automatically.", view.head, span)
        }
        "blocked" => format!(
            "⏸ {} blocked{}",
            view.head,
            clip(event, "reason", ": {value}", 160)
        ),
        "crashed" => format!(
            "✖ {} — its worker stopped unexpectedly; it will be retried automatically.",
            view.head
        ),
        "status" => format!(
            "🔄 {} → {}",
            view.head,
            payload_text(event, "status").unwrap_or_default()
        ),
        // archived / unblocked are claimed but intentionally silent.
        _ => return None,
    };
    if let Some(value) = handoff {
        state.handoff = Some(value);
    }
    if let Some(value) = review_detail {
        state.review_detail = Some(value);
    }
    Some(message)
}

/// The synthetic wake source, rebuilt from persisted subscription data.
#[derive(Clone, Debug, Default)]
pub struct WakeSource {
    pub platform: String,
    pub chat_id: String,
    pub chat_type: String,
    pub thread_id: String,
    pub user_id: String,
    pub user_id_alt: String,
    pub profile: String,
    pub scope_id: String,
    pub parent_chat_id: String,
}

/// The wake turn produced by `build_wake_text` (upstream lines 593-621).
#[derive(Clone, Debug)]
pub struct WakePlan {
    pub kinds: Vec<String>,
    pub diagnostic: bool,
    pub session_key: String,
    pub text: String,
    pub display_text: String,
    pub category: &'static str,
    pub source: WakeSource,
}

/// PARITY: `build_wake_text` and `wake` source construction (upstream lines
/// 593-693). `scope_id` is resolved once at collection and carried on the row.
pub fn build_wake_plan(
    claim: &Claim,
    events: &[Event],
    view: &NotificationView,
    state: &FormatState,
    is_push: bool,
    scope_id: Option<&str>,
) -> WakePlan {
    let mut kinds: Vec<String> = Vec::new();
    for kind in WAKE_KINDS {
        if events.iter().any(|event| event.kind == *kind) {
            kinds.push((*kind).to_string());
        }
    }
    let relevant = events
        .iter()
        .filter(|event| is_wake_kind(&event.kind))
        .collect::<Vec<_>>();
    let diagnostic = relevant
        .iter()
        .all(|event| diagnostic_event(&event.kind, event.payload.as_ref()));
    let mut plan = WakePlan {
        kinds,
        diagnostic,
        session_key: String::new(),
        text: String::new(),
        display_text: String::new(),
        category: if diagnostic { "diagnostic" } else { "result" },
        source: WakeSource::default(),
    };
    if plan.kinds.is_empty() || !claim.sub.wake_agent() {
        plan.kinds.clear();
        return plan;
    }
    let metadata = claim.sub.delivery_metadata.as_ref();
    let chat_type = chat_type_of(&claim.sub, metadata);
    let chat_type = if chat_type.is_empty() {
        "group".to_string()
    } else {
        chat_type
    };
    plan.source = WakeSource {
        platform: claim.sub.platform.to_ascii_lowercase(),
        chat_id: claim.sub.chat_id.clone(),
        chat_type,
        thread_id: claim.sub.thread_id.clone().unwrap_or_default(),
        user_id: claim.sub.user_id.clone().unwrap_or_default(),
        user_id_alt: claim.sub.user_id_alt.clone().unwrap_or_default(),
        profile: non_empty(claim.sub.notifier_profile.as_deref())
            .unwrap_or("")
            .to_string(),
        scope_id: scope_id.unwrap_or("").to_string(),
        parent_chat_id: metadata_text(metadata, "parent_chat_id").unwrap_or_default(),
    };
    plan.session_key = if is_push {
        claim
            .task
            .as_ref()
            .map(|task| task.session_id.clone())
            .unwrap_or_default()
    } else {
        let chat = &claim.sub.chat_id;
        if chat.is_empty() {
            claim
                .task
                .as_ref()
                .map(|task| task.session_id.clone())
                .unwrap_or_default()
        } else {
            chat.clone()
        }
    };
    let status = plan.kinds.join(", ");
    let mut text = format!(
        "[kanban] Task {} {}.\nTitle: {}\nAssignee: @{}\nBoard: {}\n\nCheck the result or decide the next step.",
        claim.sub.task_id,
        status,
        view.title,
        claim.task.as_ref().map(|task| task.assignee.as_deref()).unwrap_or(""),
        claim.board.as_deref().unwrap_or("")
    );
    if let Some(handoff) = state.handoff.as_ref().filter(|text| !text.is_empty()) {
        text.push_str(&format!("\nResult: {handoff}"));
    }
    if let Some(reason) = state.review_detail.as_ref().filter(|text| !text.is_empty()) {
        text.push_str(&format!(
            "\nReview feedback: {reason}\nInspect the existing card and its current review run; return work to the same implementation task. Do not treat this BLOCK as approval and do not create a duplicate task."
        ));
    }
    text.push_str(
        "\n\nThis is an automatic task-status notification, not a request to decompose the task again. Inspect the current board before creating follow-up tasks; do not recreate tasks or graphs that already exist.",
    );
    plan.text = text.clone();
    plan.display_text = text.split('\n').next().unwrap_or("").to_string();
    plan
}

/// A text ping result: suppressed by the warning presenter, or delivered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SendOutcome {
    Suppressed,
    Delivered,
}

/// PARITY: `WakeNotAccepted` versus any other wake exception.
#[derive(Clone, Debug)]
pub enum WakeError {
    NotAccepted,
    Failed(String),
}

/// The delivery request handed to the gateway layer's wake transport.
#[derive(Clone, Debug)]
pub struct WakeRequest {
    pub text: String,
    pub display_text: String,
    pub session_key: String,
    pub category: &'static str,
    pub source: WakeSource,
    pub is_push: bool,
    pub profile_scope: Option<String>,
}

/// Boundary operations the collector/delivery policy needs from the gateway.
/// Every method performs real work in the owning layer; none of them has a
/// default success path here.
pub trait NotifierOps {
    fn is_known_platform(&self, platform: &str) -> bool;
    fn adapter_for(
        &self,
        platform: &str,
        sub: &Subscription,
        owner_profile: Option<&str>,
    ) -> Option<AdapterHandle>;
    fn supports_push(&self, adapter: &AdapterHandle) -> bool;
    /// PARITY: `adapter.scope_id_for_chat`, which fails open to no scope.
    fn scope_id_for_chat(&self, chat_id: &str) -> Result<Option<String>, String>;
    /// PARITY: `hermes_cli.profiles.profile_exists` for a wake target profile.
    fn profile_exists(&self, profile: &str) -> bool;
    fn warning_notifications_enabled(&self, platform: &str) -> bool;
    fn multiplex_profiles(&self) -> bool;
    fn send_ping(
        &self,
        adapter: &AdapterHandle,
        sub: &Subscription,
        text: &str,
        metadata: &Value,
    ) -> Result<SendOutcome, String>;
    fn record_ping(&self, board: Option<&str>, sub: &Subscription, event_id: i64);
    fn deliver_artifacts(
        &self,
        adapter: &AdapterHandle,
        sub: &Subscription,
        event: &Event,
        task: Option<&Task>,
    ) -> Result<(), String>;
    fn deliver_wake(&self, request: &WakeRequest) -> Result<(), WakeError>;
    fn rewind(&self, claim: &Claim);
    fn advance(&self, claim: &Claim);
    fn unsubscribe(&self, claim: &Claim);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FailureAction {
    Rewound,
    Dropped,
}

/// PARITY: `delivery_failed` (upstream lines 563-577): bump the counter, drop
/// the dead destination at the cap, otherwise rewind for the next tick.
pub fn delivery_failed<O: NotifierOps>(
    ops: &O,
    claim: &Claim,
    key: &SubscriptionKey,
    fail_counts: &mut HashMap<SubscriptionKey, u32>,
    error: &str,
) -> FailureAction {
    let fails = fail_counts.entry(key.clone()).or_insert(0);
    *fails += 1;
    let fails = *fails;
    log::warn!(
        "kanban notifier: delivery for {} on {} failed (attempt {}/{})",
        claim.sub.task_id,
        claim.sub.platform.to_ascii_lowercase(),
        fails,
        MAX_SEND_FAILURES
    );
    log::debug!("kanban notifier: delivery error: {}", error);
    if fails >= MAX_SEND_FAILURES {
        log::warn!(
            "kanban notifier: dropping subscription {} on {} after {} consecutive failures",
            claim.sub.task_id,
            claim.sub.platform.to_ascii_lowercase(),
            fails
        );
        ops.unsubscribe(claim);
        fail_counts.remove(key);
        FailureAction::Dropped
    } else {
        ops.rewind(claim);
        FailureAction::Rewound
    }
}

/// PARITY: `_send_pings` (upstream lines 695-766) plus `_send_event`
/// (lines 695-729): checkpointed pings, suppressed sends, non-push and
/// wake-only skips, artifact uploads, and the failure path.
fn send_pings<O: NotifierOps>(
    ops: &O,
    claim: &Claim,
    view: &NotificationView,
    adapter: &AdapterHandle,
    is_push: bool,
    fail_counts: &mut HashMap<SubscriptionKey, u32>,
    key: &SubscriptionKey,
) -> Option<FailureAction> {
    let mut metadata = claim
        .sub
        .delivery_metadata
        .as_ref()
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    if let Some(thread_id) = non_empty(claim.sub.thread_id.as_deref()) {
        if !metadata.contains_key("thread_id") {
            metadata.insert("thread_id".to_string(), Value::String(thread_id.to_string()));
        }
    }
    let task_result = claim
        .task
        .as_ref()
        .map(|task| task.result.as_str())
        .unwrap_or("");
    let mut state = FormatState::default();
    for event in &claim.events {
        let Some(message) = format_event(event, view, &mut state, task_result) else {
            continue;
        };
        if !is_push && claim.sub.wake_agent() {
            log::debug!(
                "kanban notifier: adapter has no push channel; skipping text ping for {}, relying on wake self-post instead",
                claim.sub.task_id
            );
            continue;
        }
        if !claim.sub.send_passive() {
            continue;
        }
        if event.id <= claim.sub.last_ping_event_id {
            continue;
        }
        let send = ops.send_ping(adapter, &claim.sub, &message, &Value::Object(metadata.clone()));
        match send {
            Ok(SendOutcome::Suppressed) => continue,
            Err(error) => {
                return Some(delivery_failed(
                    ops,
                    claim,
                    key,
                    fail_counts,
                    &format!("adapter send() reported failure: {error}"),
                ));
            }
            Ok(SendOutcome::Delivered) => {}
        }
        ops.record_ping(claim.board.as_deref(), &claim.sub, event.id);
        fail_counts.remove(key);
        if matches!(event.kind.as_str(), "completed" | "review_requested") {
            let _ = ops.deliver_artifacts(adapter, &claim.sub, event, claim.task.as_ref());
        }
    }
    None
}

/// The result of one delivery attempt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeliverOutcome {
    UnknownPlatform,
    AdapterRewound,
    Failed,
    Complete,
}

/// PARITY: `_KanbanNotification.deliver` (upstream lines 768-856): route
/// recheck, pings, grouped wakes, cursor advance and archive-only unsubscribe.
pub fn deliver<O: NotifierOps>(
    claim: &Claim,
    ops: &O,
    fail_counts: &mut HashMap<SubscriptionKey, u32>,
) -> DeliverOutcome {
    let platform = claim.sub.platform.to_ascii_lowercase();
    if !ops.is_known_platform(&platform) {
        ops.advance(claim);
        return DeliverOutcome::UnknownPlatform;
    }
    let key = subscription_key(&claim.sub, &platform);
    let Some(adapter) = ops.adapter_for(
        &platform,
        &claim.sub,
        non_empty(claim.sub.notifier_profile.as_deref()),
    ) else {
        log::debug!(
            "kanban notifier: adapter {} disconnected before delivery for {}; rewinding claim",
            platform,
            claim.sub.task_id
        );
        ops.rewind(claim);
        return DeliverOutcome::AdapterRewound;
    };
    let is_push = ops.supports_push(&adapter);
    let view = NotificationView::from_claim(claim);
    if let Some(action) = send_pings(
        ops,
        claim,
        &view,
        &adapter,
        is_push,
        fail_counts,
        &key,
    ) {
        let _ = action;
        return DeliverOutcome::Failed;
    }

    let scope_id = wake_scope_id(
        claim.sub.delivery_metadata.as_ref(),
        &claim.sub.chat_id,
        ops.scope_id_for_chat,
    );
    let split = !ops.warning_notifications_enabled(&platform);
    let groups: Vec<Vec<Event>> = if split {
        vec![
            claim
                .events
                .iter()
                .filter(|event| diagnostic_event(&event.kind, event.payload.as_ref()))
                .cloned()
                .collect(),
            claim
                .events
                .iter()
                .filter(|event| !diagnostic_event(&event.kind, event.payload.as_ref()))
                .cloned()
                .collect(),
        ]
    } else {
        vec![claim.events.clone()]
    };
    let task_result = claim
        .task
        .as_ref()
        .map(|task| task.result.as_str())
        .unwrap_or("");
    let mut plans = Vec::new();
    for events in groups {
        if events.is_empty() {
            continue;
        }
        let mut state = FormatState::default();
        for event in &events {
            let _ = format_event(event, &view, &mut state, task_result);
        }
        let plan = build_wake_plan(claim, &events, &view, &state, is_push, scope_id.as_deref());
        if !plan.kinds.is_empty() {
            plans.push(plan);
        }
    }

    let profile_scope = if ops.multiplex_profiles() {
        non_empty(claim.sub.notifier_profile.as_deref()).map(str::to_string)
    } else {
        None
    };
    for plan in plans {
        if is_push
            && profile_scope
                .as_deref()
                .is_some_and(|profile| !ops.profile_exists(profile))
        {
            let _ = delivery_failed(
                ops,
                claim,
                &key,
                fail_counts,
                "Kanban wake profile no longer exists",
            );
            return DeliverOutcome::Failed;
        }
        let request = WakeRequest {
            text: plan.text,
            display_text: plan.display_text,
            session_key: plan.session_key,
            category: plan.category,
            source: plan.source,
            is_push,
            profile_scope: profile_scope.clone(),
        };
        match ops.deliver_wake(&request) {
            Ok(()) => {}
            Err(WakeError::NotAccepted) => {
                ops.rewind(claim);
                return DeliverOutcome::AdapterRewound;
            }
            Err(WakeError::Failed(error)) => {
                let _ = delivery_failed(ops, claim, &key, fail_counts, &error);
                return DeliverOutcome::Failed;
            }
        }
    }
    fail_counts.remove(&key);
    ops.advance(claim);
    if !is_push {
        fail_counts.remove(&key);
    }
    if claim.task.as_ref().is_some_and(|task| task.status == "archived") {
        ops.unsubscribe(claim);
    }
    DeliverOutcome::Complete
}
