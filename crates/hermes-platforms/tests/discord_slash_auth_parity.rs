//! Parity for `plugins/platforms/discord/adapter_slash_auth.py` @ `a6d60ed`.
//!
//! Exact verdicts and reason strings from
//! `tests/gateway/test_discord_slash_auth.py`. Checks deferred — agent
//! execution disabled (RULES §0.1).

use std::collections::BTreeSet;

use hermes_platforms::discord_slash_auth::{
    allow_user_or_role, evaluate_slash_authorization, slash_role_grant, AuthVerdict, ChannelKind,
    SlashAuthGates, SlashInteraction, REASON_CHANNEL_ID_MISSING, REASON_CHANNEL_IGNORED,
    REASON_CHANNEL_NOT_ALLOWED, REASON_MISSING_USER, REASON_MISSING_USER_ALLOWLIST,
    REASON_USER_NOT_ALLOWED,
};

fn set(values: &[&str]) -> BTreeSet<String> {
    values.iter().map(|v| v.to_string()).collect()
}

fn interaction(user: Option<&str>, channel: Option<&str>, kind: ChannelKind) -> SlashInteraction {
    SlashInteraction {
        channel_kind: kind,
        resolved_channel_id: channel.map(str::to_string),
        parent_channel_id: None,
        channel_keys: channel.map(|c| set(&[c])).unwrap_or_default(),
        user_id: user.map(str::to_string),
        in_guild: kind != ChannelKind::Dm,
    }
}

fn evaluate(i: &SlashInteraction, g: &SlashAuthGates) -> AuthVerdict {
    evaluate_slash_authorization(i, g, &|uid, interaction| {
        allow_user_or_role(uid, interaction, g)
    })
}

#[test]
fn no_allowlist_allows_with_gateway_allow_all() {
    let i = interaction(Some("999999999"), Some("12345"), ChannelKind::Guild);
    let g = SlashAuthGates::default();
    assert_eq!(evaluate(&i, &g), AuthVerdict::Allowed);
}

#[test]
fn allowed_user_and_role_pass() {
    let g = SlashAuthGates {
        allowed_users: set(&["100200300"]),
        ..Default::default()
    };
    let i = interaction(Some("100200300"), Some("12345"), ChannelKind::Guild);
    assert_eq!(evaluate(&i, &g), AuthVerdict::Allowed);

    let g = SlashAuthGates {
        allowed_roles: set(&["1234"]),
        ..Default::default()
    };
    let i = interaction(Some("999999999"), Some("12345"), ChannelKind::Guild);
    assert_eq!(evaluate(&i, &g), AuthVerdict::Allowed);
    assert!(slash_role_grant(&i, &g, &|uid, i| allow_user_or_role(
        uid, i, &g
    )));
}

#[test]
fn channel_not_in_allowlist_is_rejected() {
    let g = SlashAuthGates {
        allowed_channels: set(&["1111", "2222"]),
        ..Default::default()
    };
    let i = interaction(Some("100200300"), Some("9999"), ChannelKind::Guild);
    assert_eq!(
        evaluate(&i, &g),
        AuthVerdict::Denied(REASON_CHANNEL_NOT_ALLOWED)
    );
}

#[test]
fn thread_parent_in_allowlist_passes() {
    let g = SlashAuthGates {
        allowed_channels: set(&["5555"]),
        ..Default::default()
    };
    let mut i = interaction(Some("100200300"), Some("9999"), ChannelKind::Thread);
    i.parent_channel_id = Some("5555".to_string());
    i.channel_keys.insert("5555".to_string());
    assert_eq!(evaluate(&i, &g), AuthVerdict::Allowed);
}

#[test]
fn ignored_beats_allowed() {
    let g = SlashAuthGates {
        allowed_channels: set(&["1111"]),
        ignored_channels: set(&["1111"]),
        ..Default::default()
    };
    let i = interaction(Some("100200300"), Some("1111"), ChannelKind::Guild);
    assert_eq!(
        evaluate(&i, &g),
        AuthVerdict::Denied(REASON_CHANNEL_IGNORED)
    );
}

#[test]
fn missing_user_is_fail_closed_even_with_allow_all_or_allowlist() {
    let no_allowlist = SlashAuthGates::default();
    let i = interaction(None, Some("12345"), ChannelKind::Guild);
    assert_eq!(
        evaluate(&i, &no_allowlist),
        AuthVerdict::Denied(REASON_MISSING_USER)
    );

    let with_allowlist = SlashAuthGates {
        allowed_users: set(&["100200300"]),
        ..Default::default()
    };
    assert_eq!(
        evaluate(&i, &with_allowlist),
        AuthVerdict::Denied(REASON_MISSING_USER_ALLOWLIST)
    );
}

#[test]
fn missing_channel_id_with_channel_policy_fails_closed() {
    let g = SlashAuthGates {
        allowed_channels: set(&["1111"]),
        ..Default::default()
    };
    let i = interaction(Some("100200300"), None, ChannelKind::Guild);
    assert_eq!(
        evaluate(&i, &g),
        AuthVerdict::Denied(REASON_CHANNEL_ID_MISSING)
    );
}

#[test]
fn wildcard_allow_and_ignore() {
    let allowed = SlashAuthGates {
        allowed_channels: set(&["*"]),
        ..Default::default()
    };
    let i = interaction(Some("100200300"), Some("9999"), ChannelKind::Guild);
    assert_eq!(evaluate(&i, &allowed), AuthVerdict::Allowed);

    let ignored = SlashAuthGates {
        ignored_channels: set(&["*"]),
        ..Default::default()
    };
    assert_eq!(
        evaluate(&i, &ignored),
        AuthVerdict::Denied(REASON_CHANNEL_IGNORED)
    );
}

#[test]
fn dm_skips_channel_scope_but_keeps_the_user_gate() {
    let g = SlashAuthGates {
        allowed_channels: set(&["1111"]),
        ..Default::default()
    };
    let i = interaction(Some("100200300"), None, ChannelKind::Dm);
    assert_eq!(evaluate(&i, &g), AuthVerdict::Allowed);

    let g = SlashAuthGates {
        allowed_users: set(&["999"]),
        ..Default::default()
    };
    assert_eq!(
        evaluate(&i, &g),
        AuthVerdict::Denied(REASON_USER_NOT_ALLOWED)
    );
}

#[test]
fn role_grant_requires_a_role_allowlist_and_a_passing_actor() {
    let g = SlashAuthGates {
        allowed_roles: set(&["1234"]),
        ..Default::default()
    };
    let allowed_actor = interaction(Some("999999999"), Some("12345"), ChannelKind::Guild);
    assert!(slash_role_grant(&allowed_actor, &g, &|uid, i| {
        allow_user_or_role(uid, i, &g)
    }));

    let mut denied_actor = allowed_actor.clone();
    denied_actor.in_guild = false; // cross-guild DM bypass must not mint a grant
    assert!(!slash_role_grant(&denied_actor, &g, &|uid, i| {
        allow_user_or_role(uid, i, &g)
    }));

    let no_roles = SlashAuthGates::default();
    let i = interaction(Some("999999999"), Some("12345"), ChannelKind::Guild);
    assert!(!slash_role_grant(&i, &no_roles, &|uid, i| {
        allow_user_or_role(uid, i, &no_roles)
    }));
}
