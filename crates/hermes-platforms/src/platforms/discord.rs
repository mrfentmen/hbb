//! Discord platform package entry (P4).
//!
//! PARITY: `plugins/platforms/discord/__init__.py` @ 5d59366 (whole module):
//! `from .adapter import register` + `__all__ = ["register"]`. Values are
//! independent literals from the adapter's `register()`.
//! Adapter body is a separate missing row; `register` records the entry
//! contract only.

use crate::{PlatformRegistration, PluginCtx};

/// Upstream `register_platform(name="discord", …)`.
pub const PLATFORM_NAME: &str = "discord";

// PARITY: `register(ctx)` entry point.
/// Package entry point — registers Discord with the plugin system.
pub fn register(ctx: &dyn PluginCtx) {
    ctx.register_platform(PlatformRegistration {
        name: PLATFORM_NAME.to_string(),
        label: "Discord".to_string(),
        required_env: vec!["DISCORD_BOT_TOKEN".to_string()],
        install_hint: "Run `hermes setup` to install Discord support.".to_string(),
    });
}

// PARITY: `plugins/platforms/discord/adapter_authorization.py` @ a6d60ed (55 LOC).
// Author classification and fresh membership checks for owner-held durable native inputs.
// This crate never reads the process environment or opens sockets: callers inject the
// profile-scoped gate env, the config the loader built, and the live Discord client.
pub mod adapter_authorization {
    use serde_json::Value;
    use std::collections::{BTreeMap, BTreeSet};
    use std::time::Duration;

    /// Upstream `DISCORD_ALLOWED_ROLES`: scoped env beats config extra.
    pub const ALLOWED_ROLES_ENV: &str = "DISCORD_ALLOWED_ROLES";
    /// Upstream `allowed_roles` on the current Discord `PlatformConfig.extra`.
    pub const ALLOWED_ROLES_KEY: &str = "allowed_roles";
    /// Upstream `asyncio.wait_for(guild.fetch_member(uid), timeout=10)`.
    pub const FETCH_TIMEOUT: Duration = Duration::from_secs(10);

    /// Author flags the classification reads. `bot` is optional on webhook posts.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct Author {
        pub bot: bool,
    }

    /// Message shape `is_automated_message` reads.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct Message {
        pub author: Option<Author>,
        pub webhook_id: Option<u64>,
    }

    /// True for bot- or webhook-authored messages. `webhook_id` is load-bearing:
    /// Discord only guarantees it on webhook posts, where `author.bot` may be
    /// absent, so `bot` alone admits a flagless webhook as a person.
    pub fn is_automated_message(message: &Message) -> bool {
        message.author.is_some_and(|a| a.bot) || message.webhook_id.is_some()
    }

    /// One gate value from `PlatformConfig.extra` (YAML scalar or list).
    #[derive(Debug, Clone, PartialEq)]
    pub enum GateValue {
        Text(String),
        List(Vec<String>),
    }

    /// Observable half of the Discord `PlatformConfig` the gate resolver reads.
    #[derive(Debug, Clone, Default, PartialEq)]
    pub struct DiscordPlatformConfig {
        pub extra: BTreeMap<String, GateValue>,
    }

    /// Ingress source subset role re-authorization reads.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct AuthSource {
        pub chat_type: String,
        pub scope_id: Option<String>,
        pub user_id: String,
    }

    /// Upstream `policy()`'s `(roles, guild_id)` pair. Equality here is the
    /// post-fetch revocation check: a changed role set or guild fails closed.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct AuthorizationPolicy {
        pub roles: BTreeSet<u64>,
        pub guild_id: Option<u64>,
    }

    /// Upstream `_gate_csv_set`: decode a JSON list literal, else comma-split.
    pub(crate) fn gate_csv_set(raw: Option<&GateValue>) -> Vec<String> {
        match raw {
            None => Vec::new(),
            Some(GateValue::List(items)) => items
                .iter()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect(),
            Some(GateValue::Text(raw)) => {
                let trimmed = raw.trim();
                if trimmed.starts_with('[') {
                    if let Ok(parts) = serde_json::from_str::<Vec<Value>>(trimmed) {
                        return parts
                            .iter()
                            .map(|v| {
                                v.as_str()
                                    .map(str::to_string)
                                    .unwrap_or_else(|| v.to_string())
                            })
                            .map(|s| s.trim().to_string())
                            .filter(|s| !s.is_empty())
                            .collect();
                    }
                }
                trimmed
                    .split(',')
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect()
            }
        }
    }

    /// Resolve the gate the way ingress does: current transport-scoped env first,
    /// then the current Discord config's `extra`. No process env read: the caller
    /// supplies the owning profile's scoped value. DMs read the opted-in
    /// `discord.dm_role_auth_guild`; groups use `source.scope_id`.
    pub fn resolve_policy(
        config: &DiscordPlatformConfig,
        gate_env: &dyn Fn(&str) -> Option<String>,
        dm_role_auth_guild: Option<i64>,
        source: &AuthSource,
    ) -> AuthorizationPolicy {
        let raw = gate_env(ALLOWED_ROLES_ENV)
            .filter(|v| !v.is_empty())
            .map(GateValue::Text)
            .or_else(|| config.extra.get(ALLOWED_ROLES_KEY).cloned());

        let roles = gate_csv_set(raw.as_ref())
            .into_iter()
            .filter(|item| item.chars().all(|c| c.is_ascii_digit()))
            .filter_map(|item| item.parse::<u64>().ok())
            .collect();

        let guild_id = if source.chat_type == "dm" {
            dm_role_auth_guild.filter(|&id| id > 0).map(|id| id as u64)
        } else {
            source
                .scope_id
                .as_deref()
                .map(str::trim)
                .and_then(|id| id.parse::<u64>().ok())
        };

        AuthorizationPolicy { roles, guild_id }
    }

    /// A guild member as returned by `guild.fetch_member(uid)`.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct GuildMember {
        pub id: u64,
        pub guild_id: u64,
        pub role_ids: Vec<u64>,
    }

    /// HTTP, timeout, and OS errors from the SDK all fail closed.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum FetchError {
        Http,
        Timeout,
        Io,
    }

    /// Live seams re-authorization needs. Implement over the real Discord client
    /// and config loader; tests use a local double.
    pub trait NativeRoleAuthority {
        /// Fresh policy, resolved like ingress from the current config and env.
        fn current_policy(&self, source: &AuthSource) -> AuthorizationPolicy;
        /// Live client identity. `None` means disconnected; a swap during the
        /// fetch fails the post-I/O re-check.
        fn client_id(&self) -> Option<u64>;
        /// `guild.fetch_member(uid)` under `FETCH_TIMEOUT`.
        fn fetch_member(
            &self,
            guild_id: u64,
            user_id: u64,
            timeout: Duration,
        ) -> Result<GuildMember, FetchError>;
    }

    /// Re-check durable native role auth after an SDK round-trip. Fails closed on
    /// an empty allowlist, a missing or malformed id, a disconnected client, a
    /// failed fetch, a client swap, or a policy change during the fetch (the
    /// `.env`/YAML revocation race the upstream post-I/O reload closes).
    pub fn reauthorize_native_roles<A: NativeRoleAuthority>(
        authority: &A,
        source: &AuthSource,
    ) -> bool {
        let policy = authority.current_policy(source);
        let (roles, guild_id) = match (policy.roles.is_empty(), policy.guild_id) {
            (false, Some(guild_id)) => (&policy.roles, guild_id),
            _ => return false,
        };
        if authority.client_id().is_none() {
            return false;
        }
        let uid = match source.user_id.trim().parse::<u64>() {
            Ok(uid) => uid,
            Err(_) => return false,
        };
        let client = authority.client_id();
        let member = match authority.fetch_member(guild_id, uid, FETCH_TIMEOUT) {
            Ok(member) => member,
            Err(_) => return false,
        };
        // Entry-time policy is a secret snapshot; re-read the same transport
        // home after SDK I/O so an intervening config/.env edit revokes at once.
        if authority.client_id() != client || authority.current_policy(source) != policy {
            return false;
        }
        member.id == uid
            && member.guild_id == guild_id
            && member.role_ids.iter().any(|role| roles.contains(role))
    }
}

/// Discord allowlists that follow config.yaml edits without a reconnect (@ `a6d60ed`).
///
/// PARITY: `plugins/platforms/discord/adapter_live_gates.py`. Each adapter keeps a copy of its
/// gate built in the owning profile's scope; every intake path re-derives it when the profile's
/// config changed since. Connect-time-only facts (the Server Members intent and username-to-id
/// resolution) stay with the caller.
///
/// Divergence: this crate has no profile-scoped env, YAML loader or mautrix gateway. The caller
/// supplies the scoped environment, the already-loaded config extra, and a config fingerprint;
/// all file I/O, logging and reconnect behavior stay host-side. No process env is read here.
pub mod adapter_live_gates {
    use super::adapter_authorization::{gate_csv_set, GateValue};
    use std::collections::{BTreeMap, BTreeSet};

    /// The `extra` keys upstream refreshes together so env and extra never disagree.
    pub const LIVE_GATE_EXTRA_KEYS: [&str; 9] = [
        "allow_from",
        "allowed_users",
        "allowed_roles",
        "allowed_channels",
        "ignored_channels",
        "no_thread_channels",
        "free_response_channels",
        "allow_all_users",
        "allow_bots",
    ];
    pub const USERS_ENV: &str = "DISCORD_ALLOWED_USERS";
    pub const ROLES_ENV: &str = "DISCORD_ALLOWED_ROLES";
    pub const USERS_KEY: &str = "allow_from";
    pub const USERS_FALLBACK_KEY: &str = "allowed_users";
    pub const ROLES_KEY: &str = "allowed_roles";

    /// Profile-scoped gate values: the env snapshot for this adapter and the config extra the
    /// loader built. Both are caller-owned; a refresh reads them under the owning profile's scope.
    #[derive(Debug, Clone, Default, PartialEq)]
    pub struct GateSources {
        pub env: BTreeMap<String, String>,
        pub extra: BTreeMap<String, GateValue>,
    }

    #[derive(Debug, Clone, Default, PartialEq, Eq)]
    pub struct LiveGateState {
        pub allowed_user_ids: BTreeSet<String>,
        pub allowed_role_ids: BTreeSet<u64>,
        /// Usernames this adapter resolved while connected; a fresh connect clears the map.
        pub username_to_id: BTreeMap<String, String>,
        /// The resolved ids that are still listed after a refresh.
        pub username_resolved_ids: BTreeSet<String>,
        snapshot: BTreeMap<String, String>,
        baseline: Option<u64>,
    }

    fn gate_text(value: &GateValue) -> String {
        match value {
            GateValue::Text(text) => text.clone(),
            GateValue::List(items) => items.join(","),
        }
    }

    /// Strip pasted Discord id forms: `<@123>`, `<@!123>`, `user:123`.
    fn clean_discord_id(entry: &str) -> String {
        let mut value = entry.trim();
        if value.starts_with("<@") && value.ends_with('>') {
            value = value
                .trim_start_matches(&['<', '@', '!'][..])
                .trim_end_matches('>');
        }
        if value.to_ascii_lowercase().starts_with("user:") {
            value = &value[5..];
        }
        value.trim().to_owned()
    }

    fn cleaned_csv(raw: Option<&GateValue>) -> Vec<String> {
        gate_csv_set(raw)
            .iter()
            .map(|entry| clean_discord_id(entry))
            .filter(|entry| !entry.is_empty())
            .collect()
    }

    impl LiveGateState {
        pub fn baseline(&self) -> Option<u64> {
            self.baseline
        }

        fn snapshot_env(&mut self, sources: &GateSources) {
            self.snapshot = sources.env.clone();
        }

        fn raw_for(
            &self,
            sources: &GateSources,
            extra_key: &str,
            env_key: &str,
        ) -> Option<GateValue> {
            self.snapshot
                .get(env_key)
                .filter(|value| !value.is_empty())
                .map(|value| GateValue::Text(value.clone()))
                .or_else(|| sources.extra.get(extra_key).cloned())
        }

        fn derive_users(&self, sources: &GateSources) -> BTreeSet<String> {
            let raw = self
                .raw_for(sources, USERS_KEY, USERS_ENV)
                .or_else(|| sources.extra.get(USERS_FALLBACK_KEY).cloned());
            cleaned_csv(raw.as_ref())
                .into_iter()
                .map(|entry| {
                    self.username_to_id
                        .get(&entry.to_ascii_lowercase())
                        .cloned()
                        .unwrap_or(entry)
                })
                .filter(|entry| !entry.is_empty())
                .collect()
        }

        fn derive_roles(&self, sources: &GateSources) -> BTreeSet<u64> {
            let raw = self.raw_for(sources, ROLES_KEY, ROLES_ENV);
            cleaned_csv(raw.as_ref())
                .into_iter()
                .filter(|entry| entry.chars().all(|c| c.is_ascii_digit()))
                .filter_map(|entry| entry.parse::<u64>().ok())
                .collect()
        }

        /// `connect()`'s gate. A fresh connection resolves configured usernames again, so the map
        /// starts empty; only a repeated on_ready on one connection may repopulate it later.
        pub fn derive_connect_gates(
            sources: &GateSources,
            fingerprint: u64,
            multiplexed: bool,
            bridge_owns_users_env: bool,
        ) -> Self {
            let mut state = Self::default();
            state.snapshot_env(sources);
            if let Some(configured) = sources
                .extra
                .get(USERS_KEY)
                .filter(|_| !multiplexed && bridge_owns_users_env)
            {
                state
                    .snapshot
                    .insert(USERS_ENV.to_owned(), gate_text(configured));
            }
            state.username_to_id.clear();
            state.allowed_user_ids = state.derive_users(sources);
            state.allowed_role_ids = state.derive_roles(sources);
            state.baseline = Some(fingerprint);
            state
        }

        /// Re-derive only when the owning profile's config changed. `None` is a failed read: keep
        /// the last good lists and the old baseline, so the next intake retries the same edit.
        pub fn refresh(&mut self, sources: Option<&GateSources>, fingerprint: u64) -> bool {
            let Some(sources) = sources else {
                return false;
            };
            if self.baseline == Some(fingerprint) {
                return false;
            }
            self.snapshot_env(sources);
            self.allowed_user_ids = self.derive_users(sources);
            self.allowed_role_ids = self.derive_roles(sources);
            let resolved: BTreeSet<String> = self.username_to_id.values().cloned().collect();
            self.username_resolved_ids = resolved
                .intersection(&self.allowed_user_ids)
                .cloned()
                .collect();
            self.baseline = Some(fingerprint);
            true
        }

        /// `(user_ids, role_ids)` as of now, for component views built before an edit.
        pub fn current_gate_sets(
            &mut self,
            sources: Option<&GateSources>,
            fingerprint: u64,
        ) -> (BTreeSet<String>, BTreeSet<u64>) {
            self.refresh(sources, fingerprint);
            (self.allowed_user_ids.clone(), self.allowed_role_ids.clone())
        }
    }
}
