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

// PARITY: `plugins/platforms/discord/adapter_component_auth.py` @ a6d60ed (100 LOC).
// Shared user-or-role authorization for Discord component (button) clicks. The crate never
// reads process env or opens a pairing store: the caller binds the owning profile's scoped
// gate env and pairing check, exactly like the adapter_authorization seam above.
pub mod adapter_component_auth {
    use serde_json::{Map, Value};
    use std::collections::HashSet;

    /// Upstream's three scoped env reads.
    pub const DISCORD_ALLOW_ALL_USERS: &str = "DISCORD_ALLOW_ALL_USERS";
    pub const GATEWAY_ALLOW_ALL_USERS: &str = "GATEWAY_ALLOW_ALL_USERS";
    pub const GATEWAY_ALLOWED_USERS: &str = "GATEWAY_ALLOWED_USERS";

    /// A guild presence marker: `None` is upstream's `interaction.guild is None` (a DM).
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct Guild;

    /// The clicker as far as authorization reads it. `role_ids: None` is upstream's missing
    /// `user.roles` (DM Member / raw User) and fails closed when a role policy exists.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct ComponentUser {
        pub id: Option<String>,
        pub role_ids: Option<Vec<String>>,
    }

    /// Observable shape of the Python interaction the three helpers read. `channel_is_thread`
    /// is the caller's `isinstance(channel, thread_cls)` answer.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct ComponentInteraction {
        pub user: Option<ComponentUser>,
        pub channel_id: Option<String>,
        pub guild: Option<Guild>,
        pub channel_is_thread: bool,
    }

    /// Upstream `(chat_type, chat_id, thread_id)`.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct ChatContext {
        pub chat_type: &'static str,
        pub chat_id: Option<String>,
        pub thread_id: Option<String>,
    }

    /// `component_chat_context`: a click in a thread gets the thread's verdict, not the
    /// channel's; a DM has no thread id. Missing channel id yields `None` for both ids.
    pub fn component_chat_context(interaction: &ComponentInteraction) -> ChatContext {
        let chat_id = interaction.channel_id.clone();
        if interaction.guild.is_none() {
            return ChatContext {
                chat_type: "dm",
                chat_id,
                thread_id: None,
            };
        }
        if interaction.channel_is_thread {
            return ChatContext {
                chat_type: "thread",
                chat_id: chat_id.clone(),
                thread_id: chat_id,
            };
        }
        ChatContext {
            chat_type: "group",
            chat_id,
            thread_id: None,
        }
    }

    /// The gateway's per-call check: `None` means unwired, `None`/`true` admit a snapshot
    /// match, and an explicit `false` vetoes it.
    pub type LiveAuth<'a> = dyn Fn(&ComponentInteraction) -> Option<bool> + 'a;

    /// Upstream's truthy spelling after `.strip().lower()`.
    fn allow_all(raw: Option<String>) -> bool {
        raw.is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "true" | "1" | "yes"))
    }

    /// `_component_check_auth`: user-or-role OR authorization for component button clicks.
    /// Allow on an explicit allow-all, a snapshot/global user match confirmed by `live_auth`,
    /// a role match, or pairing approval. Only an explicit `Some(false)` from the live check
    /// vetoes a snapshot admission; role policy with no role data fails closed before pairing.
    pub fn check_auth(
        interaction: &ComponentInteraction,
        allowed_user_ids: &[String],
        allowed_role_ids: &[String],
        gate_env: &dyn Fn(&str) -> Option<String>,
        live_auth: Option<&LiveAuth<'_>>,
        pairing_approved: &dyn Fn(&str, &str) -> bool,
    ) -> bool {
        let Some(user) = interaction.user.as_ref() else {
            return false;
        };
        let Some(id) = user.id.as_ref() else {
            return false;
        };

        if allow_all(gate_env(DISCORD_ALLOW_ALL_USERS))
            || allow_all(gate_env(GATEWAY_ALLOW_ALL_USERS))
        {
            return true;
        }

        let mut users: HashSet<String> = allowed_user_ids
            .iter()
            .map(|uid| uid.trim())
            .filter(|uid| !uid.is_empty())
            .map(str::to_string)
            .collect();
        if let Some(raw) = gate_env(GATEWAY_ALLOWED_USERS) {
            users.extend(
                raw.split(',')
                    .map(str::trim)
                    .filter(|uid| !uid.is_empty())
                    .map(str::to_string),
            );
        }
        // Upstream keeps role ids raw; only the user allowlist is normalized.
        let roles: HashSet<&str> = allowed_role_ids.iter().map(String::as_str).collect();

        if !users.is_empty()
            && (users.contains("*") || (!id.is_empty() && users.contains(id)))
            && live_auth.is_none_or(|check| check(interaction) != Some(false))
        {
            return true;
        }

        if !roles.is_empty() {
            let Some(user_roles) = user.role_ids.as_ref() else {
                return false;
            };
            if user_roles.iter().any(|role| roles.contains(role.as_str())) {
                return true;
            }
        }

        !id.is_empty() && pairing_approved("discord", id)
    }

    /// The view shape `opener_refusal` reads. A present callback token represents upstream's
    /// `view.on_model_selected` / `view.on_choice_selected`; `answer_extra` is `view.answer_extra or {}`.
    #[derive(Debug, Clone, PartialEq)]
    pub struct ComponentView {
        pub answer_extra: Value,
        pub on_model_selected: Option<Value>,
        pub on_choice_selected: Option<Value>,
        pub is_update_prompt: bool,
    }

    /// Seams over `gateway.approval_actor` (a separate lane): the picker/update authority
    /// resolver returns a refusal name or `None`, and `text` localizes that name.
    pub struct RefusalResolvers<'a> {
        pub picker: &'a dyn Fn(&Value, &str, &Value) -> Option<String>,
        pub update_prompt: &'a dyn Fn(&str, &Value) -> Option<String>,
        pub text: &'a dyn Fn(&str) -> String,
    }

    /// `opener_refusal`: the localized "only X can answer" note for a picker card or the
    /// `/update` prompt, and `None` for every other view or an allowed clicker.
    pub fn opener_refusal(
        view: &ComponentView,
        interaction: &ComponentInteraction,
        r: &RefusalResolvers<'_>,
    ) -> Option<String> {
        let actor = interaction
            .user
            .as_ref()
            .and_then(|u| u.id.as_deref())
            .unwrap_or("");
        let empty_extra = Value::Object(Map::new());
        let extra = if view.answer_extra.is_null() {
            &empty_extra
        } else {
            &view.answer_extra
        };
        let on_selected = view
            .on_model_selected
            .as_ref()
            .or(view.on_choice_selected.as_ref());
        let requester = if let Some(cb) = on_selected {
            (r.picker)(cb, actor, extra)
        } else if view.is_update_prompt {
            (r.update_prompt)(actor, extra)
        } else {
            return None;
        };
        requester
            .filter(|name| !name.is_empty())
            .map(|name| (r.text)(&name))
    }
}
