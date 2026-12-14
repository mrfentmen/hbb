//! Discord platform package entry (P4).
//!
//! PARITY: `plugins/platforms/discord/__init__.py` @ 5d59366 (whole module):
//! `from .adapter import register` + `__all__ = ["register"]`. Values are
//! independent literals from the adapter's `register()`.
//! Adapter body is a separate missing row; `register` records the entry
//! contract only.

use crate::{PlatformRegistration, PluginCtx};

/// Upstream `plugins/platforms/discord/send_targets.py`.
#[path = "discord_send_targets.rs"]
pub mod send_targets;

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

// PARITY: `plugins/platforms/discord/dashboard_card.py` @ a6d60ed (8 LOC).
// Channels-page card fields register() spreads in, kept out of the
// adapter facade upstream (over its size cap).
pub mod dashboard_card {
    /// PARITY: `DASHBOARD_CARD["dashboard_description"]`.
    pub const DASHBOARD_DESCRIPTION: &str = "Connect Hermes to Discord DMs, channels, and threads.";

    /// PARITY: `DASHBOARD_CARD["docs_url"]`.
    pub const DOCS_URL: &str = "https://discord.com/developers/applications";

    /// PARITY: `DASHBOARD_CARD["dashboard_env_vars"]` — tuple order kept.
    pub const DASHBOARD_ENV_VARS: [&str; 2] = ["DISCORD_BOT_TOKEN", "DISCORD_ALLOWED_USERS"];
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
    fn gate_csv_set(raw: Option<&GateValue>) -> Vec<String> {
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

/// Keep a Hermes auto-thread title rename out of the pinned session-context prompt (@ `a6d60ed`).
///
/// PARITY: `plugins/platforms/discord/adapter_thread_titles.py`. A record is installed before the
/// REST edit (gateway events can overtake the response), retired on any rename other than Hermes's
/// own `replaced -> title` step, and consumed once the title is rendered back as the replaced name.
/// Records are memory-only: after a restart each renamed thread renders once.
pub mod adapter_thread_titles {
    use std::collections::{HashMap, VecDeque};

    pub const MAX_RECORDS: usize = 2000;

    #[derive(Debug, Clone, PartialEq, Eq)]
    struct TitleRename {
        replaced: String,
        title: String,
        last_event_name: String,
        title_seen: bool,
        generation: u64,
    }

    #[derive(Debug, Clone, Default)]
    pub struct SemanticThreadRenames {
        records: HashMap<String, TitleRename>,
        order: VecDeque<String>,
        next_generation: u64,
    }

    #[derive(Debug, Clone, Default, PartialEq, Eq)]
    pub struct ThreadView {
        pub id: String,
        pub name: String,
        pub parent_name: Option<String>,
        pub guild_name: Option<String>,
        pub forum_parent: bool,
        pub topic: Option<String>,
    }

    #[derive(Debug, Clone, Default, PartialEq, Eq)]
    pub struct ChannelView {
        pub id: String,
        pub name: String,
        pub guild_name: Option<String>,
        pub topic: Option<String>,
    }

    /// A guild channel or thread as a message posted there sees it.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub enum ChannelRef {
        Thread(ThreadView),
        Guild(ChannelView),
    }

    impl SemanticThreadRenames {
        fn remove(&mut self, thread_id: &str) {
            self.records.remove(thread_id);
            self.order.retain(|id| id != thread_id);
        }

        /// Install a record before the REST edit and drop it if the edit fails. A newer nested
        /// attempt owns a different record, so an older failure cannot retire it.
        pub fn attempt<T, E, F>(
            &mut self,
            thread_id: &str,
            replaced: &str,
            title: &str,
            edit: F,
        ) -> Result<T, E>
        where
            F: FnOnce(&mut Self) -> Result<T, E>,
        {
            self.next_generation += 1;
            let generation = self.next_generation;
            self.remove(thread_id); // re-insert last: eviction is oldest first
            self.records.insert(
                thread_id.to_owned(),
                TitleRename {
                    replaced: replaced.to_owned(),
                    title: title.to_owned(),
                    last_event_name: replaced.to_owned(),
                    title_seen: false,
                    generation,
                },
            );
            self.order.push_back(thread_id.to_owned());
            while self.records.len() > MAX_RECORDS {
                if let Some(oldest) = self.order.pop_front() {
                    self.records.remove(&oldest);
                }
            }
            match edit(self) {
                Ok(value) => Ok(value),
                Err(error) => {
                    if self
                        .records
                        .get(thread_id)
                        .is_some_and(|record| record.generation == generation)
                    {
                        self.remove(thread_id);
                    }
                    Err(error)
                }
            }
        }

        /// One gateway rename event. Repeated names are not edits; only Hermes's own step keeps
        /// the record.
        pub fn observe_event(&mut self, thread_id: &str, name: &str) {
            let own_step = match self.records.get(thread_id) {
                Some(record) if name != record.last_event_name => {
                    record.last_event_name == record.replaced && name == record.title
                }
                _ => return,
            };
            if own_step {
                if let Some(record) = self.records.get_mut(thread_id) {
                    record.last_event_name = name.to_owned();
                }
            } else {
                self.remove(thread_id);
            }
        }

        /// The name to render for a thread currently called `name`.
        pub fn display_name(&mut self, thread_id: &str, name: &str) -> String {
            let retire = match self.records.get_mut(thread_id) {
                Some(record) if name == record.title => {
                    record.title_seen = true;
                    return record.replaced.clone();
                }
                Some(record) => record.title_seen || name != record.replaced,
                None => return name.to_owned(),
            };
            if retire {
                self.remove(thread_id);
            }
            name.to_owned()
        }

        /// A readable chat name for a thread, including forum and guild context when available.
        pub fn format_thread_chat_name(&mut self, thread: &ThreadView) -> String {
            let fallback = if thread.id.is_empty() {
                "thread".to_owned()
            } else {
                thread.id.clone()
            };
            let raw_name = if thread.name.is_empty() {
                fallback
            } else {
                thread.name.clone()
            };
            let name = self.display_name(&thread.id, &raw_name);
            match (&thread.parent_name, &thread.guild_name, thread.forum_parent) {
                (Some(parent), Some(guild), true) => {
                    format!("{guild} / {parent} / {name}")
                }
                (Some(parent), Some(guild), false) => {
                    format!("{guild} / #{parent} / {name}")
                }
                (Some(parent), None, _) => format!("{parent} / {name}"),
                (None, _, _) => name,
            }
        }

        /// `(chat_name, chat_topic)` for a guild channel or thread.
        pub fn guild_channel_labels(&mut self, channel: &ChannelRef) -> (String, Option<String>) {
            match channel {
                ChannelRef::Thread(thread) => {
                    (self.format_thread_chat_name(thread), thread.topic.clone())
                }
                ChannelRef::Guild(channel) => {
                    let name = if channel.name.is_empty() {
                        channel.id.clone()
                    } else {
                        channel.name.clone()
                    };
                    let chat_name = match &channel.guild_name {
                        Some(guild) => format!("{guild} / #{name}"),
                        None => name,
                    };
                    (chat_name, channel.topic.clone())
                }
            }
        }
    }
}

// PARITY: `plugins/platforms/discord/adapter_hint.py` @ a6d60ed (12 LOC).
// System-prompt platform hint bytes, kept out of the adapter facade
// upstream. These bytes land in every cached system prompt for this
// platform: edit deliberately (upstream warning kept).
pub mod adapter_hint {
    /// PARITY: `PLATFORM_HINT` — appended to the Discord system prompt verbatim.
    pub const PLATFORM_HINT: &str = "You are in a Discord server or group chat communicating with your user. Discord renders standard markdown natively (bold, italic, code blocks, links); tables are NOT supported — use bullet lists or labeled lines. You can send media files natively: include MEDIA:/absolute/path/to/file in your response. Images (.png, .jpg, .webp) are sent as photo attachments, audio as file attachments. You can also include image URLs in markdown format ![alt](url) and they will be sent as attachments.";
}

// PARITY: `plugins/platforms/discord/gateway_env.py` @ a6d60ed (21 LOC).
// Discord env → gateway config bridge (`PlatformEntry.env_overrides`). The
// EnvCred/home/reply steps themselves are the gateway.platform_env seam; this
// inline module ports the declaration surface (exact names and values) without
// reading the process environment, per the bluebubbles precedent.
pub mod gateway_env {
    /// Upstream `Platform.DISCORD` / plugin name.
    pub const PLATFORM_NAME: &str = "discord";

    /// Upstream `ENV_ENABLE_CREDENTIALS`.
    pub const ENV_ENABLE_CREDENTIALS: [&str; 1] = ["DISCORD_BOT_TOKEN"];

    /// Upstream EnvCred `token="DISCORD_BOT_TOKEN"` (same name as the
    /// credential env; kept separate because the step and the gate read it
    /// independently).
    pub const CREDENTIAL_TOKEN_ENV: &str = "DISCORD_BOT_TOKEN";

    /// Upstream `home_step(Platform.DISCORD, "DISCORD_HOME_CHANNEL")`.
    pub const HOME_CHANNEL_ENV: &str = "DISCORD_HOME_CHANNEL";

    /// Upstream `reply_mode_step(Platform.DISCORD, "DISCORD_REPLY_TO_MODE")`.
    /// Read BEFORE the reply mode may create the config entry.
    pub const REPLY_MODE_ENV: &str = "DISCORD_REPLY_TO_MODE";

    /// Upstream `AUTHZ` field names on `PlatformEntry` plus the allowlist rule.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct Authz {
        pub allowed_users_env: &'static str,
        pub allow_all_env: &'static str,
        pub allow_bots_env: &'static str,
        pub allowlist_suppresses_pairing: bool,
    }

    /// Upstream `AUTHZ`, read by the gateway when the plugin is absent.
    pub const AUTHZ: Authz = Authz {
        allowed_users_env: "DISCORD_ALLOWED_USERS",
        allow_all_env: "DISCORD_ALLOW_ALL_USERS",
        allow_bots_env: "DISCORD_ALLOW_BOTS",
        allowlist_suppresses_pairing: true,
    };
}
