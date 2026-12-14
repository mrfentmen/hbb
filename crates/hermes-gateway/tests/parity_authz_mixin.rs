//! Rust parity test for `gateway/authz_mixin.py` @ a6d60ed.
//!
//! Mirrors the upstream allowlist tests without booting a gateway: the
//! scoped env reader, identity aliases and adapter config are supplied as
//! data. Every default is fail-closed.

use hermes_gateway::authz_mixin::{
    allows, coerce_allow_set, env_truthy, group_chat_env, normalize_nostr_allow_entries,
    npub_to_hex, principal_matches_allowlist, space_has_thread_of_another_profile,
    unauthorized_dm_behavior, DmBehaviorFacts, IdentityAliases, Route, TELEGRAM_GROUP_CHAT_ENV,
};
use serde_json::json;
use std::collections::BTreeSet;

const SELF_PUBKEY: &str = "9fd5c7ba6d3ef224da78f541e0fcb9c50f72cc63edb19aae76ac6a0474dfa860";
const SELF_NPUB: &str = "npub1nl2u0wnd8mezfknc74q7pl9ec58h9nrrakce4tnk434qgaxl4psqe5twr6";
const OTHER_PUBKEY: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

fn set(entries: &[&str]) -> BTreeSet<String> {
    entries.iter().map(|entry| (*entry).to_owned()).collect()
}

fn no_expand(_id: &str) -> Vec<String> {
    Vec::new()
}

fn no_normalize(_id: &str) -> Option<String> {
    None
}

fn no_aliases() -> IdentityAliases<'static> {
    IdentityAliases {
        expand: &no_expand,
        normalize: &no_normalize,
    }
}

// TIER: source-derived unit — a valid npub decodes to the hex pubkey inbound
// Buzz events carry; invalid or hex input has no npub decoding.
// PARITY: test_npub_to_hex_roundtrip (lines 119-125) and uppercase case (102-106).
#[test]
fn npub_decodes_to_the_hex_pubkey() {
    assert_eq!(npub_to_hex(SELF_NPUB).as_deref(), Some(SELF_PUBKEY));
    assert_eq!(
        npub_to_hex(&SELF_NPUB.to_ascii_uppercase()).as_deref(),
        Some(SELF_PUBKEY)
    );
    assert!(npub_to_hex(SELF_PUBKEY).is_none());
    assert!(npub_to_hex("npub1garbage!!").is_none());
    assert!(npub_to_hex("").is_none());
}

// TIER: behavior — npub allowlist entries gain their hex form; hex entries and
// invalid entries are kept, so an existing allowlist never loses a grant.
// PARITY: test_normalize_nostr_allow_entries (lines 109-116).
#[test]
fn nostr_allow_entries_gain_hex_without_dropping_originals() {
    let entries = set(&[SELF_NPUB, OTHER_PUBKEY, "not-a-key"]);
    let expanded = normalize_nostr_allow_entries(&entries);
    assert!(expanded.contains(SELF_PUBKEY));
    assert!(expanded.contains(SELF_NPUB));
    assert!(expanded.contains(OTHER_PUBKEY));
    assert!(expanded.contains("not-a-key"));
}

// TIER: behavior — either spelling of a Buzz identity authorizes the same
// sender, while an unrelated pubkey stays denied.
// PARITY: test_npub_only_allowlist_authorizes_hex_identity (74-78),
// test_hex_only_allowlist_still_authorizes (81-85), mixed (88-92),
// denies-other (95-99), uppercase (102-106).
#[test]
fn buzz_allowlist_accepts_npub_and_hex_without_failing_open() {
    let aliases = no_aliases();
    let hex_user = |allowed: &BTreeSet<String>| {
        principal_matches_allowlist(Some("buzz"), SELF_PUBKEY, allowed, &aliases)
    };
    assert!(hex_user(&set(&[SELF_NPUB])));
    assert!(hex_user(&set(&[SELF_PUBKEY])));
    assert!(hex_user(&set(&[SELF_NPUB, SELF_PUBKEY])));
    assert!(hex_user(&set(&[SELF_NPUB.to_ascii_uppercase().as_str()])));
    assert!(!hex_user(&set(&[OTHER_PUBKEY])));
}

// TIER: behavior — a bare localpart cannot admit a sender-controlled domain,
// but WhatsApp's dedicated alias expansion still matches a phone entry.
// PARITY: test_bare_localpart_entry_admits_no_foreign_domain (41-51) and
// test_whatsapp_bare_phone_entry_still_matches_jid (62-63).
#[test]
fn allowlist_matches_qualified_ids_and_whatsapp_aliases() {
    let aliases = no_aliases();
    let allowed = set(&["alice", "bob@corp.example"]);
    assert!(!principal_matches_allowlist(
        Some("email"),
        "alice@evil.example",
        &allowed,
        &aliases
    ));
    assert!(!principal_matches_allowlist(
        Some("email"),
        "bob@evil.example",
        &allowed,
        &aliases
    ));
    assert!(principal_matches_allowlist(
        Some("email"),
        "bob@corp.example",
        &allowed,
        &aliases
    ));

    let expand = |id: &str| {
        let base = id
            .split('@')
            .next()
            .unwrap_or(id)
            .split(':')
            .next()
            .unwrap_or(id);
        vec![base.to_owned()]
    };
    let normalize = |id: &str| {
        Some(
            id.split('@')
                .next()
                .unwrap_or(id)
                .split(':')
                .next()
                .unwrap_or(id)
                .to_owned(),
        )
    };
    let whatsapp = IdentityAliases {
        expand: &expand,
        normalize: &normalize,
    };
    let phone = set(&["15550000001"]);
    assert!(principal_matches_allowlist(
        Some("whatsapp"),
        "15550000001@s.whatsapp.net",
        &phone,
        &whatsapp
    ));
    assert!(principal_matches_allowlist(
        Some("whatsapp_cloud"),
        "15550000001:47@s.whatsapp.net",
        &phone,
        &whatsapp
    ));
}

// TIER: unit — allowlist parsing accepts YAML lists, JSON list literals and
// comma-separated scalars; malformed JSON keeps the legacy path.
// PARITY: `_coerce_allow_set` (lines 88-95) and its JSON literal decoder.
#[test]
fn allowlist_parsing_keeps_json_and_comma_forms_distinct() {
    assert!(coerce_allow_set(None).is_empty());
    assert!(coerce_allow_set(Some(&json!(""))).is_empty());
    assert_eq!(
        coerce_allow_set(Some(&json!(["-100", "-200", " "]))),
        set(&["-100", "-200"])
    );
    assert_eq!(
        coerce_allow_set(Some(&json!("[\"-100\",\"-200\"]"))),
        set(&["-100", "-200"])
    );
    assert_eq!(
        coerce_allow_set(Some(&json!("alice, bob,, "))),
        set(&["alice", "bob"])
    );
    assert_eq!(coerce_allow_set(Some(&json!(123))), set(&["123"]));
    let malformed = coerce_allow_set(Some(&json!("[\"broken\"")));
    assert!(malformed.contains("[\"broken\""));
}

// TIER: unit — the wildcard is the only broad grant; an empty list denies.
// PARITY: `_allows` (lines 98-100).
#[test]
fn wildcard_only_grants_when_explicit() {
    assert!(allows(&set(&["*"]), None));
    assert!(allows(&set(&["*"]), Some("anyone")));
    assert!(!allows(&BTreeSet::new(), Some("anyone")));
    assert!(allows(&set(&["alice"]), Some("alice")));
    assert!(!allows(&set(&["alice"]), Some("alice@evil.example")));
}

// TIER: unit — gate flags use the shared truthy grammar through the scoped
// reader, never the launch process's environment.
// PARITY: `_env_truthy` (lines 56-57) and `_TRUTHY` (line 28).
#[test]
fn gate_flags_use_the_scoped_truthy_grammar() {
    for value in ["true", "TRUE", "1", "yes"] {
        assert!(env_truthy("FLAG", |_name| value.to_owned()));
    }
    for value in ["", "0", "false", "yes please"] {
        assert!(!env_truthy("FLAG", |_name| value.to_owned()));
    }
}

// TIER: unit — the group-chat allowlist env is the platform entry's field,
// with Telegram's bundled declaration as the fallback.
// PARITY: `_group_chat_env` (lines 66-71) and `_GROUP_USER_ENV` (line 36).
#[test]
fn group_chat_env_uses_the_platform_declaration() {
    assert_eq!(group_chat_env(None, None), "");
    assert_eq!(
        group_chat_env(Some("telegram"), None),
        TELEGRAM_GROUP_CHAT_ENV
    );
    assert_eq!(
        group_chat_env(Some("telegram"), Some("CUSTOM_CHATS")),
        "CUSTOM_CHATS"
    );
    assert_eq!(group_chat_env(Some("discord"), None), "");
}

// TIER: unit — a Google Chat space whose thread belongs to another profile
// cannot be treated as this profile's route.
// PARITY: `_space_has_thread_of_another_profile` (lines 45-53).
#[test]
fn another_profiles_thread_blocks_the_space() {
    let route = Route {
        platform: "google_chat",
        chat_id: "spaces/AAA",
        thread_id: Some("spaces/AAA/threads/t1"),
        profile: "coder",
    };
    assert!(space_has_thread_of_another_profile(
        std::slice::from_ref(&route),
        "spaces/AAA",
        "default"
    ));
    assert!(!space_has_thread_of_another_profile(
        std::slice::from_ref(&route),
        "spaces/AAA",
        "coder"
    ));
    let same_chat_other_space = Route {
        chat_id: "spaces/OTHER",
        ..route.clone()
    };
    assert!(space_has_thread_of_another_profile(
        &[same_chat_other_space],
        "spaces/AAA",
        "default"
    ));
    let other_platform = Route {
        platform: "telegram",
        ..route.clone()
    };
    assert!(!space_has_thread_of_another_profile(
        &[other_platform],
        "spaces/AAA",
        "default"
    ));
    let threadless = Route {
        thread_id: None,
        ..route
    };
    assert!(!space_has_thread_of_another_profile(
        &[threadless],
        "spaces/AAA",
        "default"
    ));
}

fn dm_facts<'a>(platform: Option<&'a str>) -> DmBehaviorFacts<'a> {
    DmBehaviorFacts {
        platform,
        per_platform_override: None,
        global_override: None,
        dm_policy: "open",
        allowlist_suppresses_pairing: false,
        allowed_users_env: None,
        group_user_env: None,
        group_chat_declared: None,
        is_telegram: false,
    }
}

// TIER: policy — explicit config and restrictive adapter policies win; an
// allowlist suppresses pairing only where the platform opts in; no allowlist
// leaves the pairing default.
// PARITY: test_get_unauthorized_dm_behavior_no_allowlist_returns_pair (375-385),
// email (388-397), allowlist (357-372), test_platform_entry_authz_fields (76-82)
// and test_config_driven_access_policy (280-292).
#[test]
fn unauthorized_dm_behavior_is_fail_closed_and_ordered() {
    let empty_env = |_name: &str| String::new();
    assert_eq!(
        unauthorized_dm_behavior(&dm_facts(Some("signal")), empty_env),
        "pair"
    );
    assert_eq!(
        unauthorized_dm_behavior(&dm_facts(Some("email")), empty_env),
        "ignore"
    );

    let mut configured = dm_facts(Some("signal"));
    configured.per_platform_override = Some("decline");
    assert_eq!(unauthorized_dm_behavior(&configured, empty_env), "decline");

    let mut global = dm_facts(Some("signal"));
    global.global_override = Some("ignore");
    assert_eq!(unauthorized_dm_behavior(&global, empty_env), "ignore");

    let mut pairing = dm_facts(Some("signal"));
    pairing.dm_policy = "pairing";
    assert_eq!(unauthorized_dm_behavior(&pairing, empty_env), "pair");
    pairing.dm_policy = "allowlist";
    assert_eq!(unauthorized_dm_behavior(&pairing, empty_env), "ignore");

    let mut allowlisted = dm_facts(Some("signal"));
    // Signal's platform entry declares allowlist_suppresses_pairing: true.
    allowlisted.allowlist_suppresses_pairing = true;
    allowlisted.allowed_users_env = Some("SIGNAL_ALLOWED_USERS");
    assert_eq!(
        unauthorized_dm_behavior(&allowlisted, |name| {
            if name == "SIGNAL_ALLOWED_USERS" {
                "+15550000001".to_owned()
            } else {
                String::new()
            }
        }),
        "ignore"
    );

    // A group-only allowlist silences DM pairing only for opted-in platforms.
    let mut group = dm_facts(Some("grpprobe"));
    group.allowlist_suppresses_pairing = true;
    group.group_chat_declared = Some("GRPPROBE_GROUP_CHATS");
    let group_env = |name: &str| {
        if name == "GRPPROBE_GROUP_CHATS" {
            "g1".to_owned()
        } else {
            String::new()
        }
    };
    assert_eq!(unauthorized_dm_behavior(&group, group_env), "ignore");
    group.allowlist_suppresses_pairing = false;
    assert_eq!(unauthorized_dm_behavior(&group, group_env), "pair");
}
