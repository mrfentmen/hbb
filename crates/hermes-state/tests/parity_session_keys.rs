//! Source-derived parity oracle for `session_keys.py` @ a6d60ed.
//!
//! Tier: unit. No dedicated upstream test file exists for this module, so the
//! pinned source's branches are the oracle.

use hermes_state::session_keys::{profile_from_session_key, profile_from_session_key_namespace};

#[test]
fn namespace_mapping_matches_the_gateway_contract() {
    assert_eq!(profile_from_session_key_namespace("main"), "default");
    assert_eq!(profile_from_session_key_namespace("main~"), "main");
    assert_eq!(profile_from_session_key_namespace("work"), "work");
    assert_eq!(profile_from_session_key_namespace(""), "");
}

#[test]
fn parser_accepts_agent_keys_and_defaults_an_empty_namespace() {
    assert_eq!(
        profile_from_session_key(Some("agent:main:telegram:1")),
        Some("default".to_owned())
    );
    assert_eq!(
        profile_from_session_key(Some("agent:main~:telegram:1")),
        Some("main".to_owned())
    );
    assert_eq!(
        profile_from_session_key(Some("agent:work:telegram:1")),
        Some("work".to_owned())
    );
    assert_eq!(
        profile_from_session_key(Some("agent::telegram:1")),
        Some("default".to_owned())
    );
    // The upstream parser accepts a two-part key; it only needs the slot.
    assert_eq!(
        profile_from_session_key(Some("agent:research")),
        Some("research".to_owned())
    );
}

#[test]
fn parser_rejects_keyless_and_foreign_keys() {
    assert_eq!(profile_from_session_key(None), None);
    assert_eq!(profile_from_session_key(Some("")), None);
    assert_eq!(profile_from_session_key(Some("agent")), None);
    assert_eq!(
        profile_from_session_key(Some("agent:")),
        Some("default".to_owned())
    );
    assert_eq!(profile_from_session_key(Some("not-agent:main:x")), None);
    assert_eq!(profile_from_session_key(Some(":main:x")), None);
}
