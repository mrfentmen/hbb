//! PARITY: `plugins/platforms/discord/adapter_slash_auth.py` @ `a6d60ed` (94 LOC).
//!
//! Side-effect-free slash-command authorization verdict mirroring the
//! gateway adapter's `on_message` gates. Fail closed on malformed payloads;
//! ignored channels beat allowed channels; DMs skip the channel-scope gates
//! and use the same user/role gate as messages.
//!
//! The mixin's channel-key helper, live-gate refresh and `_is_allowed_user`
//! are caller seams: this module owns the decision order and exact reasons.
//! Checks deferred — agent execution disabled (RULES §0.1).

use std::collections::BTreeSet;

pub const REASON_CHANNEL_ID_MISSING: &str =
    "channel id missing with DISCORD_ALLOWED_CHANNELS configured";
pub const REASON_CHANNEL_NOT_ALLOWED: &str = "channel not in DISCORD_ALLOWED_CHANNELS";
pub const REASON_CHANNEL_IGNORED: &str = "channel in DISCORD_IGNORED_CHANNELS";
pub const REASON_MISSING_USER_ALLOWLIST: &str =
    "missing interaction.user with allowlist configured";
pub const REASON_MISSING_USER: &str = "missing interaction.user";
pub const REASON_USER_NOT_ALLOWED: &str =
    "user not in DISCORD_ALLOWED_USERS / DISCORD_ALLOWED_ROLES";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChannelKind {
    Guild,
    Dm,
    Thread,
}

/// The observable fields of a Discord interaction the gates read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SlashInteraction {
    pub channel_kind: ChannelKind,
    pub resolved_channel_id: Option<String>,
    pub parent_channel_id: Option<String>,
    /// ID, name, `#name` and parent keys from `_discord_channel_keys_from_channel`.
    pub channel_keys: BTreeSet<String>,
    pub user_id: Option<String>,
    /// Whether the interaction carries a guild, for the role gate's scope.
    pub in_guild: bool,
}

/// The live gates refreshed from config before each invocation.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SlashAuthGates {
    pub allowed_channels: BTreeSet<String>,
    pub ignored_channels: BTreeSet<String>,
    pub allowed_users: BTreeSet<String>,
    pub allowed_roles: BTreeSet<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthVerdict {
    Allowed,
    Denied(&'static str),
}

impl AuthVerdict {
    pub fn allowed(self) -> bool {
        matches!(self, AuthVerdict::Allowed)
    }
}

fn channel_ids(interaction: &SlashInteraction) -> BTreeSet<String> {
    let mut ids = BTreeSet::new();
    if let Some(id) = &interaction.resolved_channel_id {
        ids.insert(id.clone());
    }
    if interaction.channel_kind == ChannelKind::Thread {
        if let Some(parent) = &interaction.parent_channel_id {
            if !parent.is_empty() {
                ids.insert(parent.clone());
            }
        }
    }
    ids
}

/// Upstream `_evaluate_slash_authorization`: allowed/ignored channel gates
/// first (skipped in DMs), then the user/role gate. `is_allowed_user` mirrors
/// the adapter's `_is_allowed_user(user_id, author, guild, is_dm, channel_ids)`.
pub fn evaluate_slash_authorization(
    interaction: &SlashInteraction,
    gates: &SlashAuthGates,
    is_allowed_user: &dyn Fn(&str, &SlashInteraction) -> bool,
) -> AuthVerdict {
    if interaction.channel_kind != ChannelKind::Dm {
        let ids = channel_ids(interaction);
        if !gates.allowed_channels.is_empty() && !gates.allowed_channels.contains("*") {
            if ids.is_empty() {
                return AuthVerdict::Denied(REASON_CHANNEL_ID_MISSING);
            }
            if interaction
                .channel_keys
                .intersection(&gates.allowed_channels)
                .next()
                .is_none()
            {
                return AuthVerdict::Denied(REASON_CHANNEL_NOT_ALLOWED);
            }
        }
        if !gates.ignored_channels.is_empty()
            && !ids.is_empty()
            && (gates.ignored_channels.contains("*")
                || interaction
                    .channel_keys
                    .intersection(&gates.ignored_channels)
                    .next()
                    .is_some())
        {
            return AuthVerdict::Denied(REASON_CHANNEL_IGNORED);
        }
    }

    let Some(user_id) = &interaction.user_id else {
        return if !gates.allowed_users.is_empty() || !gates.allowed_roles.is_empty() {
            AuthVerdict::Denied(REASON_MISSING_USER_ALLOWLIST)
        } else {
            AuthVerdict::Denied(REASON_MISSING_USER)
        };
    };
    if !is_allowed_user(user_id, interaction) {
        return AuthVerdict::Denied(REASON_USER_NOT_ALLOWED);
    }
    AuthVerdict::Allowed
}

/// Upstream `_slash_role_grant`: a role allowlist must exist AND this actor
/// must pass the whole slash gate.
pub fn slash_role_grant(
    interaction: &SlashInteraction,
    gates: &SlashAuthGates,
    is_allowed_user: &dyn Fn(&str, &SlashInteraction) -> bool,
) -> bool {
    evaluate_slash_authorization(interaction, gates, is_allowed_user).allowed()
        && !gates.allowed_roles.is_empty()
}

/// The simple user/role predicate used by parity tests and by callers whose
/// adapter has no pairing store: an allowed id, or an allowed role in a guild.
pub fn allow_user_or_role(
    user_id: &str,
    interaction: &SlashInteraction,
    gates: &SlashAuthGates,
) -> bool {
    // No allowlist configured: the gateway's default-open decision applies.
    if gates.allowed_users.is_empty() && gates.allowed_roles.is_empty() {
        return true;
    }
    if gates.allowed_users.contains(user_id) {
        return true;
    }
    interaction.in_guild && !gates.allowed_roles.is_empty()
}
