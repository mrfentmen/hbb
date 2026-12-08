//! Cron pre-run preflight decisions (`cron/scheduler_preflight.py` @ a6d60ed).
//!
//! PARITY: upstream behavior tests include
//! `tests/cron/test_cron_multiplex_profile_route_preflight.py`,
//! `tests/cron/test_cron_multiplex_shared_route_delivery.py`,
//! `tests/cron/test_preflight_managed_routes.py`,
//! `tests/cron/test_preflight_credential_verdict_names_home.py`, and
//! `tests/gateway/outbound/test_send_message_shared_bot_route_gate.py`.
//!
//! Python late-bound imports and monkeypatching seams become injected data here.
//! Nothing in this module reads the network, credentials, or a config file: the
//! caller supplies the resolver verdicts, parsed route tables, and connected
//! platform set, so no fixture path can become a production default.
//!
//! Divergences from the Python module (RULES §2):
//! - Route YAML loading, managed-scope overlays, secret-scope binding, and
//!   `HERMES_HOME` resolution stay with the gateway config/profile lanes; this
//!   module consumes parsed route tables. `None` for the dispatch table carries
//!   the upstream "route read failed — refuse every target" state.
//! - `serde_json::Value` replaces Python config/job dicts. YAML route layers
//!   are converted to JSON by the caller.
//! - OS errnos are consumed as `std::io::ErrorKind`; `socket.gaierror` codes
//!   are passed by the caller (the runtime socket module owns EAI_* values).
//! - WhatsApp number/JID/LID equivalence uses id normalization only; bridge
//!   `lid-mapping-*.json` aliases are read by the WhatsApp identity lane.
//! - `log` records go to target `cron.scheduler`, matching upstream's logger.

use std::collections::{HashMap, HashSet};
use std::io::ErrorKind;
use std::path::Path;
use std::sync::{Mutex, OnceLock};

use log::{debug, info, warn};
use serde_json::Value;

/// Error-string prefixes consumed by `run_one_job` for `last_status` and the
/// alert-once dedup. Silent means already alerted on a previous tick.
pub const BLOCKED_CONFIG_MARKER: &str = "[blocked_config]";
pub const BLOCKED_CONFIG_SILENT_MARKER: &str = "[blocked_config:silent]";

const TRANSIENT_EXC_NAMES: &[&str] = &[
    "ConnectError",
    "ConnectTimeout",
    "ReadTimeout",
    "WriteTimeout",
    "PoolTimeout",
    "NetworkError",
    "TimeoutException",
    "ClientConnectorError",
    "ClientConnectorDNSError",
    "ServerTimeoutError",
    "ClientOSError",
];
const DNS_FAILURE_NEEDLES: &[&str] = &["nodename nor servname", "name or service not known"];
const TRANSIENT_OSERROR_NEEDLES: &[&str] = &[
    "nodename nor servname",
    "name or service not known",
    "temporary failure in name resolution",
    "network is unreachable",
];
const TRANSIENT_HTTP_NEEDLES: &[&str] = &[
    "nodename nor servname",
    "name or service not known",
    "temporary failure in name resolution",
    "network is unreachable",
    "failed to resolve",
    "connection refused",
    "timed out",
    "timeout",
];

/// One link of a Python exception cause chain, as observed by the caller.
#[derive(Debug, Clone, Default)]
pub struct ResolveErrorFrame<'a> {
    pub type_name: &'a str,
    pub module: &'a str,
    pub message: &'a str,
    pub kind: Option<ErrorKind>,
    pub is_gaierror: bool,
    /// The runtime's `socket.EAI_*` value, when this is a `gaierror`.
    pub eai_code: Option<i32>,
}

fn transient_os_error(kind: Option<ErrorKind>) -> bool {
    matches!(
        kind,
        Some(
            ErrorKind::ConnectionRefused
                | ErrorKind::ConnectionReset
                | ErrorKind::HostUnreachable
                | ErrorKind::NetworkUnreachable
                | ErrorKind::NetworkDown
                | ErrorKind::TimedOut
                | ErrorKind::WouldBlock
        )
    )
}

/// `_is_transient_provider_resolve_error` (`scheduler_preflight.py:43-79`).
/// Walk the whole cause chain; a DNS blip must stay eligible for
/// `fallback_providers` instead of killing the job before its first model call.
pub fn is_transient_provider_resolve_error(chain: &[ResolveErrorFrame<'_>]) -> bool {
    chain.iter().any(|frame| {
        if TRANSIENT_EXC_NAMES.contains(&frame.type_name) {
            return true;
        }
        let message = frame.message.to_lowercase();
        let http_module = ["httpx", "httpcore", "aiohttp"]
            .iter()
            .any(|name| frame.module.contains(*name));
        if http_module && TRANSIENT_HTTP_NEEDLES.iter().any(|needle| message.contains(*needle)) {
            return true;
        }
        if (frame.is_gaierror || frame.kind.is_some())
            && (transient_os_error(frame.kind)
                || frame
                    .eai_code
                    .is_some_and(|code| (-4..=-2).contains(&code))
                || TRANSIENT_OSERROR_NEEDLES
                    .iter()
                    .any(|needle| message.contains(*needle)))
        {
            return true;
        }
        // Bare exceptions carrying raw DNS text (format_runtime_provider_error).
        DNS_FAILURE_NEEDLES.iter().any(|needle| message.contains(*needle))
    })
}

/// `_cron_preflight_enabled` (`scheduler_preflight.py:82-85`): on unless
/// `cron.preflight` is literally `false`. A non-object `cron` value never
/// disables preflight.
pub fn cron_preflight_enabled(cfg: &Value) -> bool {
    match cfg.get("cron") {
        Some(Value::Object(cron)) => !matches!(cron.get("preflight"), Some(Value::Bool(false))),
        _ => true,
    }
}

fn python_str(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Bool(true) => "True".to_owned(),
        Value::Bool(false) => "False".to_owned(),
        Value::Null => "".to_owned(),
        other => other.to_string(),
    }
}

fn truthy_string(value: Option<&Value>) -> Option<String> {
    match value {
        Some(Value::String(s)) if !s.is_empty() => Some(s.clone()),
        Some(Value::Bool(true)) => Some("True".to_owned()),
        Some(Value::Number(n)) if n.as_f64().is_some_and(|n| n != 0.0) => Some(n.to_string()),
        _ => None,
    }
}

/// `cron_default_provider` (`scheduler_preflight.py:88-91`).
pub fn cron_default_provider(cfg: &Value) -> String {
    cfg.get("cron")
        .and_then(Value::as_object)
        .and_then(|cron| cron.get("model_provider"))
        .map(python_str)
        .unwrap_or_default()
        .trim()
        .to_owned()
}

/// The profile + home the credential check actually read. Upstream names this
/// in the verdict so a gateway home different from the shell's is visible.
#[derive(Debug, Clone, Copy)]
pub struct CredentialScope<'a> {
    pub profile: &'a str,
    pub hermes_home: &'a Path,
}

impl CredentialScope<'_> {
    pub fn label(&self) -> String {
        let profile = if self.profile.is_empty() {
            "default"
        } else {
            self.profile
        };
        format!(
            "[profile '{}', HERMES_HOME {}]",
            profile,
            self.hermes_home.display()
        )
    }
}

/// Outcome of the injected, read-only runtime-provider resolution.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProviderResolution {
    Ok,
    RateLimited,
    MissingCredential { message: String },
}

/// `_preflight_check_provider_key` (`scheduler_preflight.py:94-128`).
///
/// `fallback_chain`: `None` when the upstream lookup raised (fail open),
/// `Some(true)` when an auth fallback rung may rescue a missing primary key.
/// The resolver receives `(requested provider, target model, explicit base URL)`.
pub fn preflight_check_provider_key<F>(
    job: &Value,
    cfg: &Value,
    env_model: &str,
    fallback_chain: Option<bool>,
    scope: &CredentialScope<'_>,
    resolve: F,
) -> Option<String>
where
    F: FnOnce(Option<&str>, &str, Option<&str>) -> ProviderResolution,
{
    if fallback_chain == Some(true) {
        return None;
    }
    let requested = truthy_string(job.get("provider")).or_else(|| {
        let pinned = cron_default_provider(cfg);
        (!pinned.is_empty()).then_some(pinned)
    });
    let model = truthy_string(job.get("model")).unwrap_or_else(|| env_model.to_owned());
    let base_url = truthy_string(job.get("base_url"));

    match resolve(requested.as_deref(), &model, base_url.as_deref()) {
        ProviderResolution::MissingCredential { message } => {
            let job_id = python_str(job.get("id").unwrap_or(&Value::Null));
            Some(format!(
                "provider credential missing: {message} {}. Set the provider API key in .env (or \
                 `hermes setup`) for that home, or pin a working provider via `hermes cron edit \
                 {job_id} --provider <p>`.",
                scope.label()
            ))
        }
        ProviderResolution::RateLimited | ProviderResolution::Ok => None,
    }
}

/// A single `gateway.profile_routes` entry (`gateway/profile_routing.py:62-108`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileRoute {
    pub name: String,
    pub platform: String,
    pub profile: String,
    pub guild_id: Option<String>,
    pub chat_id: Option<String>,
    pub thread_id: Option<String>,
    pub user_id: Option<String>,
    pub enabled: bool,
    /// `None` is the default profile's shared bot.
    pub bot_profile: Option<String>,
}

impl ProfileRoute {
    /// Additive specificity: user 16, thread 8, chat 4, guild 2.
    pub fn specificity(&self) -> u8 {
        2 * u8::from(self.guild_id.is_some())
            + 4 * u8::from(self.chat_id.is_some())
            + 8 * u8::from(self.thread_id.is_some())
            + 16 * u8::from(self.user_id.is_some())
    }

    /// Conjunctive match (`gateway/profile_routing.py:81-108`).
    pub fn matches(&self, platform: &str, target: &RouteMatch) -> bool {
        if !self.enabled || self.platform != platform {
            return false;
        }
        if bot_profile_key(self.bot_profile.as_deref()) != bot_profile_key(target.adapter_profile) {
            return false;
        }
        if let Some(user_id) = &self.user_id {
            if user_id.trim().is_empty()
                || Some(user_id.as_str()) != target.user_id.as_deref()
            {
                return false;
            }
        }
        if let Some(thread_id) = &self.thread_id {
            if Some(thread_id.as_str()) != target.thread_id.as_deref() {
                return false;
            }
        }
        if let Some(chat_id) = &self.chat_id {
            if Some(chat_id.as_str()) != target.chat_id.as_deref()
                && Some(chat_id.as_str()) != target.parent_chat_id.as_deref()
                && !whatsapp_user_ids_match(platform, chat_id, target.chat_id.as_deref())
                && !whatsapp_user_ids_match(platform, chat_id, target.parent_chat_id.as_deref())
            {
                return false;
            }
        }
        !(self
            .guild_id
            .as_ref()
            .is_some_and(|guild| Some(guild.as_str()) != target.guild_id.as_deref()))
    }
}

/// Discriminators dispatched to one route. `guild_id` is overridden per
/// candidate by the dispatch-winner scan, as upstream does.
#[derive(Debug, Clone, Default)]
pub struct RouteMatch {
    pub guild_id: Option<String>,
    pub chat_id: Option<String>,
    pub thread_id: Option<String>,
    pub parent_chat_id: Option<String>,
    pub adapter_profile: Option<String>,
    pub user_id: Option<String>,
}

fn bot_profile_key(name: Option<&str>) -> Option<&str> {
    let trimmed = name.unwrap_or("").trim();
    if trimmed.is_empty() || trimmed == "default" {
        None
    } else {
        Some(trimmed)
    }
}

fn route_id(value: Option<&Value>) -> Option<String> {
    match value {
        Some(Value::String(s)) => Some(s.clone()),
        Some(Value::Number(n)) => Some(n.to_string()),
        _ => None,
    }
}

fn normalize_profile_name(name: &str) -> Option<String> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.eq_ignore_ascii_case("default") {
        return Some("default".to_owned());
    }
    let lower = trimmed.to_lowercase();
    let valid = lower.len() <= 64
        && lower
            .bytes()
            .next()
            .is_some_and(|b| b.is_ascii_alphanumeric())
        && lower
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
    valid.then_some(lower)
}

fn whatsapp_user_id(id: Option<&str>) -> Option<&str> {
    let id = id?;
    if ["@g.us", "@broadcast", "@newsletter"]
        .iter()
        .any(|suffix| id.to_lowercase().ends_with(*suffix))
    {
        return None;
    }
    let (user, domain) = match id.split_once('@') {
        Some((user, domain)) => (user, domain.to_lowercase()),
        None => (id, String::new()),
    };
    if !domain.is_empty() && domain != "s.whatsapp.net" && domain != "lid" {
        return None;
    }
    (!user.is_empty() && user.bytes().all(|b| b.is_ascii_digit())).then_some(user)
}

fn whatsapp_user_ids_match(platform: &str, left: &str, right: Option<&str>) -> bool {
    let platform = platform.trim().to_lowercase();
    if platform != "whatsapp" && platform != "whatsapp_cloud" {
        return false;
    }
    match (whatsapp_user_id(Some(left)), whatsapp_user_id(right)) {
        (Some(left), Some(right)) => left == right,
        _ => false,
    }
}

/// `parse_profile_routes` (`gateway/profile_routing.py:140-178`). Routes come
/// in as JSON so this crate needs no YAML dependency.
pub fn parse_profile_routes(raw: Option<&Value>) -> Vec<ProfileRoute> {
    let Some(entries) = raw.and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut routes = Vec::new();
    for entry in entries {
        let Some(obj) = entry.as_object() else {
            continue;
        };
        let name = python_str(obj.get("name").unwrap_or(&Value::Null));
        let platform = python_str(obj.get("platform").unwrap_or(&Value::Null));
        let raw_profile = python_str(obj.get("profile").unwrap_or(&Value::Null));
        if platform.is_empty() || raw_profile.is_empty() {
            warn!("Skipping profile route {name}: missing platform or profile");
            continue;
        }
        let Some(profile) = normalize_profile_name(&raw_profile) else {
            warn!("Skipping profile route {name}: invalid profile name {raw_profile:?}");
            continue;
        };
        if obj.get("user_id").is_some_and(|id| {
            id.is_null()
                || id
                    .as_str()
                    .is_some_and(|id| id.trim().is_empty())
        }) {
            warn!("Skipping profile route {name}: user_id cannot be null or empty");
            continue;
        }
        routes.push(ProfileRoute {
            name,
            platform,
            profile,
            guild_id: route_id(obj.get("guild_id")),
            chat_id: route_id(obj.get("chat_id")),
            thread_id: route_id(obj.get("thread_id")),
            user_id: route_id(obj.get("user_id")),
            enabled: obj
                .get("enabled")
                .map(|value| value.as_bool().unwrap_or(true))
                .unwrap_or(true),
            bot_profile: obj
                .get("bot_profile")
                .and_then(Value::as_str)
                .and_then(bot_profile_key)
                .map(str::to_owned),
        });
    }
    routes.sort_by(|left, right| right.specificity().cmp(&left.specificity()));
    debug!("Loaded {} profile routes (most-specific-first)", routes.len());
    routes
}

/// Read `profile_routes` from the primary's config layers. The managed
/// overlay replaces the user file when it carries routes
/// (`tests/cron/test_preflight_managed_routes.py`).
pub fn profile_routes_from_layers(
    user: Option<&Value>,
    managed: Option<&Value>,
) -> Vec<ProfileRoute> {
    let routes_in = |cfg: Option<&Value>| -> Option<&Value> {
        let cfg = cfg?;
        cfg.get("profile_routes").or_else(|| cfg.get("gateway")?.get("profile_routes"))
    };
    if let Some(routes) = routes_in(managed) {
        return parse_profile_routes(Some(routes));
    }
    parse_profile_routes(routes_in(user))
}

/// `(this profile's routes, the shared bot's dispatch routes)` from one read.
/// `None` dispatch means the primary read failed: no route may lend the bot.
pub fn primary_route_tables(
    all: &[ProfileRoute],
    current_profile: &str,
    is_primary_home: bool,
    read_ok: bool,
) -> (Vec<ProfileRoute>, Option<Vec<ProfileRoute>>) {
    if is_primary_home {
        return (Vec::new(), Some(Vec::new()));
    }
    if !read_ok {
        return (Vec::new(), None);
    }
    let profile = normalize_profile_name(current_profile);
    (
        all.iter()
            .filter(|route| route.enabled && profile.as_deref() == Some(route.profile.as_str()))
            .cloned()
            .collect(),
        Some(
            all.iter()
                .filter(|route| route.enabled && route.bot_profile.is_none())
                .cloned()
                .collect(),
        ),
    )
}

/// Thread ids scoped to their chat: a chat-only route matches every thread of
/// that chat (`scheduler_preflight.py:225`).
const CHAT_SCOPED_THREAD_PLATFORMS: &[&str] =
    &["telegram", "slack", "matrix", "mattermost"];

/// A cron job's concrete delivery target, as resolved by the delivery lane.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeliveryTarget {
    pub platform: String,
    pub chat_id: Option<String>,
    pub thread_id: Option<String>,
}

/// Read-only adapter view lent to a credentialless satellite profile
/// (`scheduler_preflight.py:231-308`). Every target must be authorized by an
/// exact, enabled route that dispatch would also pick for this profile.
pub struct SharedRouteAdapters<A> {
    primary: HashMap<String, A>,
    routes: Vec<ProfileRoute>,
    /// `None` means the primary route read failed: refuse every target.
    dispatch_routes: Option<Vec<ProfileRoute>>,
}

impl<A> SharedRouteAdapters<A> {
    pub fn new(
        primary: impl IntoIterator<Item = (String, A)>,
        routes: Vec<ProfileRoute>,
        dispatch_routes: Option<Vec<ProfileRoute>>,
    ) -> Self {
        Self {
            primary: primary
                .into_iter()
                .map(|(platform, adapter)| (platform.to_lowercase(), adapter))
                .collect(),
            routes,
            dispatch_routes,
        }
    }

    /// Upstream `__bool__`: a view is usable only with both adapters and routes.
    pub fn is_usable(&self) -> bool {
        !self.primary.is_empty() && !self.routes.is_empty()
    }

    /// `get(platform, target, default)`: a target-less lookup is always a miss.
    pub fn get(
        &self,
        platform: &str,
        target: Option<&DeliveryTarget>,
        default: Option<&A>,
    ) -> Option<&A> {
        let adapter = self.primary.get(&platform.to_lowercase())?;
        match target {
            Some(target) if self.serves(platform, target) => Some(adapter),
            _ => default,
        }
    }

    /// `serves`: exact route match plus the dispatch winner naming this profile.
    pub fn serves(&self, platform: &str, target: &DeliveryTarget) -> bool {
        let Some(dispatch_routes) = &self.dispatch_routes else {
            return false;
        };
        let chat_id = target.chat_id.as_deref().unwrap_or("");
        if chat_id.is_empty() {
            return false;
        }
        let platform_key = platform.to_lowercase();
        let thread_id = target
            .thread_id
            .as_deref()
            .filter(|id| !id.is_empty())
            .map(str::to_owned);
        let thread_escapes = thread_id.is_some()
            && !CHAT_SCOPED_THREAD_PLATFORMS.contains(&platform_key.as_str());

        for route in &self.routes {
            if route.platform.to_lowercase() != platform_key {
                continue;
            }
            if route.chat_id.is_none() && route.thread_id.is_none() && route.user_id.is_none() {
                continue; // guild-only routes are not target-exact
            }
            if thread_escapes && route.thread_id != thread_id {
                continue;
            }
            // A Telegram DM's chat id is its sender's user id for every bot.
            let route_user_id = (route.user_id.is_some() && platform_key == "telegram")
                .then(|| chat_id.to_owned());
            let matched = RouteMatch {
                guild_id: route.guild_id.clone(),
                chat_id: Some(chat_id.to_owned()),
                thread_id: thread_id.clone(),
                user_id: route_user_id,
                ..RouteMatch::default()
            };
            if !route.matches(&route.platform, &matched) {
                continue;
            }
            if self
                .dispatch_winner(route, &matched, dispatch_routes)
                .profile
                == route.profile
            {
                return true;
            }
        }
        false
    }

    fn dispatch_winner<'a>(
        &self,
        route: &'a ProfileRoute,
        matched: &RouteMatch,
        dispatch_routes: &'a [ProfileRoute],
    ) -> &'a ProfileRoute {
        let mut candidates: Vec<&ProfileRoute> =
            dispatch_routes.iter().chain(&self.routes).collect();
        candidates.sort_by(|left, right| right.specificity().cmp(&left.specificity()));
        let mut candidate_match = matched.clone();
        if route.platform.to_lowercase() == "telegram" {
            candidate_match.user_id = candidate_match.chat_id.clone();
        }
        for candidate in candidates {
            candidate_match.guild_id = candidate.guild_id.clone();
            if candidate.matches(&route.platform, &candidate_match) {
                return candidate;
            }
        }
        route
    }
}

/// `has_credential_platform` (`scheduler_preflight.py:317-325`). `LOCAL` holds
/// no platform credential; `owned` is the profile's own bot platforms.
pub fn has_credential_platform<'a>(
    platforms: impl IntoIterator<Item = &'a str>,
    owned: Option<&str>,
) -> bool {
    owned.is_some_and(|name| !name.is_empty())
        || platforms.into_iter().any(|platform| platform != "local")
}

/// `shared_route_serves` (`scheduler_preflight.py:327-340`). A failed
/// gateway-config read fails open: the route decides.
pub fn shared_route_serves(
    target: &DeliveryTarget,
    routes: &[ProfileRoute],
    dispatch_routes: Option<&[ProfileRoute]>,
    connected: Option<&HashSet<String>>,
) -> bool {
    let view = SharedRouteAdapters::new(
        std::iter::empty::<(String, ())>(),
        routes.to_vec(),
        dispatch_routes.map(<[ProfileRoute]>::to_vec),
    );
    if !view.serves(&target.platform, target) {
        return false;
    }
    match connected {
        None => true,
        Some(connected) => {
            !has_credential_platform(connected.iter().map(String::as_str), None)
        }
    }
}

/// `_delivery_platform_routed_from_primary_gateway` (`scheduler_preflight.py:211-220`).
pub fn delivery_platform_routed_from_primary_gateway(
    platform: &str,
    routes: &[ProfileRoute],
) -> bool {
    let platform = platform.to_lowercase();
    routes
        .iter()
        .any(|route| route.enabled && route.platform.to_lowercase() == platform)
}

fn normalize_deliver_value(value: Option<&Value>) -> Vec<String> {
    match value {
        None | Some(Value::Null) => vec!["local".to_owned()],
        Some(Value::String(s)) if s.is_empty() => vec!["local".to_owned()],
        Some(Value::Array(values)) => {
            let parts: Vec<String> = values
                .iter()
                .map(python_str)
                .map(|part| part.trim().to_owned())
                .filter(|part| !part.is_empty())
                .collect();
            if parts.is_empty() {
                vec!["local".to_owned()]
            } else {
                parts
            }
        }
        Some(value) => vec![python_str(value)],
    }
}

fn is_inbox_token(part: &str) -> bool {
    part.trim().eq_ignore_ascii_case("inbox")
}

fn parse_bot_chat_token(part: &str) -> Option<String> {
    let raw = part.trim();
    if raw.eq_ignore_ascii_case("bot-chat") {
        return Some(String::new());
    }
    let prefix = "bot-chat:";
    raw.len() >= prefix.len() && raw[..prefix.len()].eq_ignore_ascii_case(prefix)
        .then(|| raw[prefix.len()..].trim().to_owned())
}

fn parse_room_token(part: &str) -> Option<String> {
    let prefix = "room:";
    let raw = part.trim();
    if raw.len() < prefix.len() || !raw[..prefix.len()].eq_ignore_ascii_case(prefix) {
        return None;
    }
    let rest = raw[prefix.len()..].trim();
    let (room, profile) = match rest.split_once('@') {
        Some((room, profile)) => (room, Some(profile)),
        None => (rest, None),
    };
    let room_ok = room
        .bytes()
        .next()
        .is_some_and(|b| b.is_ascii_alphanumeric())
        && room
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b':' | b'-'));
    let profile_ok = profile.is_none_or(|profile| {
        !profile.is_empty()
            && profile
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    });
    Some(if room_ok && profile_ok {
        rest.to_owned()
    } else {
        String::new()
    })
}

/// Live platform state needed by the delivery preflight. `None` for
/// `connected_platforms` means the gateway config read failed (fail open).
#[derive(Debug, Clone, Default)]
pub struct DeliveryContext {
    pub known_platforms: HashSet<String>,
    pub home_channels: HashMap<String, String>,
    pub connected_platforms: Option<HashSet<String>>,
    pub relay_fronted_platforms: HashSet<String>,
    pub routed_platforms: HashSet<String>,
    /// Platform name -> install hint (`moved_platform_hint` text).
    pub moved_platforms: HashMap<String, String>,
    /// Enabled routes for this profile, used only by the moved-platform check.
    pub shared_routes: Vec<ProfileRoute>,
    pub shared_dispatch_routes: Option<Vec<ProfileRoute>>,
}

fn resolve_delivery_target(
    job: &Value,
    token: &str,
    ctx: &DeliveryContext,
    from_broadcast: bool,
) -> Result<Option<DeliveryTarget>, String> {
    if token.eq_ignore_ascii_case("local") {
        return Ok(None);
    }
    if is_inbox_token(token) {
        return Ok(Some(DeliveryTarget {
            platform: "inbox".to_owned(),
            chat_id: None,
            thread_id: None,
        }));
    }
    if let Some(room) = parse_room_token(token) {
        if room.is_empty() {
            return Err("malformed room delivery target".to_owned());
        }
        return Ok(Some(DeliveryTarget {
            platform: "room".to_owned(),
            chat_id: Some(room),
            thread_id: None,
        }));
    }
    if let Some(profile) = parse_bot_chat_token(token) {
        return Ok(Some(DeliveryTarget {
            platform: "bot-chat".to_owned(),
            chat_id: Some(profile),
            thread_id: None,
        }));
    }

    let origin = job.get("origin").and_then(Value::as_object);
    if token == "origin" {
        if let (Some(platform), Some(chat_id)) = (
            origin.and_then(|o| o.get("platform")).and_then(Value::as_str),
            origin.and_then(|o| o.get("chat_id")),
        ) {
            return Ok(Some(DeliveryTarget {
                platform: platform.to_owned(),
                chat_id: Some(python_str(chat_id)),
                thread_id: origin
                    .and_then(|o| o.get("thread_id"))
                    .and_then(|value| match value {
                        Value::Null => None,
                        value => Some(python_str(value)),
                    }),
            }));
        }
        let mut homes: Vec<&String> = ctx.home_channels.keys().collect();
        homes.sort();
        return Ok(homes.into_iter().next().map(|platform| DeliveryTarget {
            platform: platform.as_str().to_owned(),
            chat_id: ctx.home_channels.get(platform).cloned(),
            thread_id: None,
        }));
    }

    if let Some((platform, rest)) = token.split_once(':') {
        let key = platform.trim().to_lowercase();
        let (chat_id, thread_id) = if ["telegram", "slack"].contains(&key.as_str()) {
            match rest.split_once(':') {
                Some((chat, thread)) => (chat, Some(thread.to_owned())),
                None => (rest, None),
            }
        } else {
            (rest, None)
        };
        if chat_id.is_empty() {
            return Err("invalid delivery target: empty chat id".to_owned());
        }
        if !ctx.known_platforms.contains(&key)
            && !ctx.moved_platforms.contains_key(&key)
            && !delivery_platform_routed_from_primary_gateway(platform, &ctx.routed_platforms)
        {
            return Err(format!("Unknown or unregistered plugin platform: {platform}"));
        }
        return Ok(Some(DeliveryTarget {
            platform: platform.trim().to_owned(),
            chat_id: Some(chat_id.to_owned()),
            thread_id,
        }));
    }

    let key = token.trim().to_lowercase();
    if let Some(chat_id) = ctx.home_channels.get(&key) {
        return Ok(Some(DeliveryTarget {
            platform: token.to_owned(),
            chat_id: Some(chat_id.clone()),
            thread_id: if from_broadcast {
                None
            } else {
                origin
                    .and_then(|o| o.get("thread_id"))
                    .and_then(|value| match value {
                        Value::Null => None,
                        value => Some(python_str(value)),
                    })
            },
        }));
    }
    if origin.and_then(|o| o.get("platform")).and_then(Value::as_str) == Some(token) {
        if let Some(chat_id) = origin.and_then(|o| o.get("chat_id")) {
            return Ok(Some(DeliveryTarget {
                platform: token.to_owned(),
                chat_id: Some(python_str(chat_id)),
                thread_id: None,
            }));
        }
    }
    Ok(None)
}

/// `_preflight_check_delivery` (`scheduler_preflight.py:343-420`).
/// Every destination is dry-run through the same resolver delivery uses;
/// unknown platforms always block, unconnected ones block only when config
/// loaded, and a config read failure fails open.
pub fn preflight_check_delivery(job: &Value, ctx: &DeliveryContext) -> Option<String> {
    let deliver = normalize_deliver_value(job.get("deliver"));
    let failure_deliver = job
        .get("failure_deliver")
        .map(|value| normalize_deliver_value(Some(value)))
        .unwrap_or_else(|| deliver.clone());
    let mut lanes = vec![(deliver, false)];
    if failure_deliver != lanes[0].0 {
        lanes.push((failure_deliver, true));
    }

    let mut platform_parts: Vec<String> = Vec::new();
    for (lane, failure_only) in lanes {
        for part in lane {
            let part = part.trim();
            if part.is_empty() || part.eq_ignore_ascii_case("local") {
                continue;
            }
            if parse_bot_chat_token(part).is_some()
                || parse_room_token(part).is_some()
                || is_inbox_token(part)
            {
                continue;
            }
            let tokens: Vec<String> = if part.eq_ignore_ascii_case("all") {
                let mut names: Vec<&String> = ctx.home_channels.keys().collect();
                names.sort();
                names
                    .into_iter()
                    .filter(|name| ctx.home_channels.get(*name).is_some_and(|c| !c.is_empty()))
                    .cloned()
                    .collect()
            } else {
                vec![part.to_owned()]
            };
            for token in tokens {
                let from_broadcast = part.eq_ignore_ascii_case("all");
                let resolved = resolve_delivery_target(job, &token, ctx, from_broadcast);
                let (target, error) = match resolved {
                    Ok(target) => (target, None),
                    Err(error) => (None, Some(error)),
                };
                let platform_token = token.split(':', 1)[0].trim().to_owned();
                let moved_hint = ctx
                    .moved_platforms
                    .get(&platform_token.to_lowercase());
                let error = if error.is_none()
                    && moved_hint.is_some()
                    && !target.as_ref().is_some_and(|target| {
                        shared_route_serves(
                            target,
                            &ctx.shared_routes,
                            ctx.shared_dispatch_routes.as_deref(),
                            None,
                        )
                    })
                {
                    Some(format!(
                        "Unknown or unregistered plugin platform: {platform_token}{}",
                        moved_hint.expect("checked above")
                    ))
                } else {
                    error
                };
                if let Some(error) = error {
                    if failure_only {
                        info!("preflight: failure destination '{token}' unresolved: {error}");
                        continue;
                    }
                    return Some(format!("delivery target '{token}': {error}"));
                }
                let moved = moved_hint.is_some()
                    && target.as_ref().is_some_and(|target| {
                        shared_route_serves(
                            target,
                            &ctx.shared_routes,
                            ctx.shared_dispatch_routes.as_deref(),
                            None,
                        )
                    });
                if token == part
                    && !matches!(part.to_lowercase().as_str(), "origin" | "all")
                    && !moved
                {
                    platform_parts.push(platform_token);
                }
            }
        }
    }
    if platform_parts.is_empty() {
        return None;
    }

    let mut connected: Option<HashSet<String>> = None;
    for platform_name in platform_parts {
        let key = platform_name.to_lowercase();
        if !ctx.known_platforms.contains(&key) {
            return Some(format!(
                "delivery platform '{platform_name}' is not a known cron delivery target. Fix the job's \
                 `deliver` value or configure the platform's gateway credentials."
            ));
        }
        if connected.is_none() {
            let mut platforms = ctx.connected_platforms.clone()?;
            platforms.extend(ctx.relay_fronted_platforms.iter().cloned());
            connected = Some(platforms);
        }
        let connected = connected.as_ref().expect("initialized above");
        if !connected.contains(&key)
            && !delivery_platform_routed_from_primary_gateway(&platform_name, &ctx.routed_platforms)
        {
            return Some(format!(
                "delivery platform '{platform_name}' has no gateway credentials configured (not \
                 connected). Configure it via `hermes setup` or change the job's `deliver` target."
            ));
        }
    }
    None
}

/// `skill_view` payload fields naming missing prerequisites.
const SKILL_MISSING_FIELDS: &[(&str, &str)] = &[
    ("missing_required_environment_variables", "env {}"),
    ("missing_required_commands", "command '{}'"),
    ("missing_credential_files", "credential file {}"),
];

fn skill_names(job: &Value) -> Vec<String> {
    let skills = match job.get("skills") {
        Some(value) => value.clone(),
        None => match job.get("skill") {
            Some(Value::Array(values)) => Value::Array(values.clone()),
            Some(value) => Value::Array(vec![value.clone()]),
            None => Value::Null,
        },
    };
    let values = match &skills {
        Value::Array(values) => values.clone(),
        Value::String(name) => vec![Value::String(name.clone())],
        _ => Vec::new(),
    };
    values
        .iter()
        .map(python_str)
        .map(|name| name.trim().to_owned())
        .filter(|name| !name.is_empty())
        .collect()
}

/// `_preflight_check_skills` (`scheduler_preflight.py:430-457`).
/// The callback returns the raw `skill_view` JSON; unreadable or unsuccessful
/// payloads fail open to the prompt builder's skipped-skill handling.
pub fn preflight_check_skills<F>(job: &Value, skill_view: F) -> Option<String>
where
    F: Fn(&str) -> Option<String>,
{
    for name in skill_names(job) {
        let Some(raw) = skill_view(&name) else {
            continue;
        };
        let Ok(payload) = serde_json::from_str::<Value>(&raw) else {
            continue;
        };
        if payload.get("success") != Some(&Value::Bool(true)) {
            continue;
        }
        let setup_needed = payload.get("setup_needed") == Some(&Value::Bool(true))
            || payload.get("readiness_status").and_then(Value::as_str)
                == Some("setup_needed");
        if !setup_needed {
            continue;
        }
        let missing: Vec<String> = SKILL_MISSING_FIELDS
            .iter()
            .flat_map(|(key, fmt)| {
                payload
                    .get(*key)
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .map(python_str)
                    .map(|name| fmt.replace("{}", &name))
            })
            .collect();
        let detail = if missing.is_empty() {
            "required setup incomplete".to_owned()
        } else {
            missing.join(", ")
        };
        return Some(format!(
            "attached skill '{name}' is not ready: missing {detail}. Provide the missing prerequisites \
             or detach the skill from this job."
        ));
    }
    None
}

fn reconnecting_warnings() -> &'static Mutex<HashSet<(String, String)>> {
    static WARNED: OnceLock<Mutex<HashSet<(String, String)>>> = OnceLock::new();
    WARNED.get_or_init(|| Mutex::new(HashSet::new()))
}

/// `_empty_requested_mcp_toolsets` (`scheduler_preflight.py:464-511`).
/// Only servers the job explicitly named are judged; reconnecting servers are
/// warned once per job/server per outage and do not block.
pub fn empty_requested_mcp_toolsets(
    job: &Value,
    enabled_servers: &HashSet<String>,
    empty_toolsets: &HashSet<String>,
    reconnecting: &HashSet<String>,
) -> Option<String> {
    let requested: Vec<String> = job
        .get("enabled_toolsets")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(python_str)
        .collect();
    if requested.is_empty() {
        return None;
    }
    let mut missing: Vec<String> = requested
        .into_iter()
        .filter(|name| enabled_servers.contains(name) && empty_toolsets.contains(name))
        .collect();
    let mut reconnecting: Vec<String> = missing
        .iter()
        .filter(|name| reconnecting.contains(*name))
        .cloned()
        .collect();
    reconnecting.sort();

    let job_id = python_str(job.get("id").unwrap_or(&Value::String("?".to_owned())));
    if let Ok(mut warned) = reconnecting_warnings().lock() {
        warned.retain(|(id, _)| id != &job_id);
        let unwarned: Vec<&String> = reconnecting
            .iter()
            .filter(|name| !warned.contains(&(job_id.clone(), (**name).clone())))
            .collect();
        if !unwarned.is_empty() {
            for name in &unwarned {
                warned.insert((job_id.clone(), (**name).clone()));
            }
            warn!(
                "Job '{job_id}': MCP server(s) {} named in enabled_toolsets are reconnecting — running \
                 without their tools until they recover (a server parked on a permanent error blocks \
                 the job instead)",
                unwarned.iter().map(String::as_str).collect::<Vec<_>>().join(", ")
            );
        }
    }
    missing.retain(|name| !reconnecting.contains(name));
    if missing.is_empty() {
        return None;
    }
    missing.sort();
    Some(format!(
        "MCP server(s) {} named in this job's enabled_toolsets resolved to zero tools for this profile \
         (never connected for this profile, or connected for another profile only). If the server is \
         only temporarily unreachable this clears by itself — the check re-runs on every dispatch and \
         the job resumes once the server reconnects. If the name is wrong or belongs to another profile, \
         fix the server or remove it from the job's toolsets.",
        missing.join(", ")
    ))
}

/// Outcome of one preflight check: `Err` means the check itself failed and
/// must fail open, as upstream's `except Exception: continue` does.
pub type CheckResult = Result<Option<String>, ()>;

fn check_outcome(name: &str, result: CheckResult) -> Option<String> {
    match result {
        Ok(Some(reason)) => Some(reason),
        Ok(None) => None,
        Err(()) => {
            debug!("preflight check {name} raised — failing open");
            None
        }
    }
}

/// `_preflight_job_config` (`scheduler_preflight.py:537-556`): first
/// affirmative reason wins; each check is independent and fails open. Checks
/// run lazily so a blocked job never builds later check machinery.
pub fn preflight_job_config<P, S, D>(provider_key: P, skills: S, delivery: D) -> Option<String>
where
    P: FnOnce() -> CheckResult,
    S: FnOnce() -> CheckResult,
    D: FnOnce() -> CheckResult,
{
    if let Some(reason) = check_outcome("provider_key", provider_key()) {
        return Some(reason);
    }
    if let Some(reason) = check_outcome("skills", skills()) {
        return Some(reason);
    }
    check_outcome("delivery", delivery())
}

/// `prepare_no_agent_delivery` (`scheduler_preflight.py:514-535`): a script-only
/// job reloads its dotenv and dry-runs the destination resolver on the tree
/// this process booted on. Both failures are non-fatal for the run.
pub fn prepare_no_agent_delivery<E, D>(job_id: &str, reload_dotenv: E, dry_run: D)
where
    E: FnOnce() -> Result<(), ()>,
    D: FnOnce() -> Result<(), ()>,
{
    if reload_dotenv().is_err() {
        debug!("Job '{job_id}': no_agent .env reload failed");
    }
    if dry_run().is_err() {
        debug!("Job '{job_id}': no_agent delivery dry run failed");
    }
}
