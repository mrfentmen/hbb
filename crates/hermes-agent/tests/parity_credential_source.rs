//! Rust parity test for `agent/credential_source.py` @ a6d60ed.
//!
//! Mirrors the module's table contract: the four known sources resolve to
//! their i18n label keys, and an untagged/unknown source gets the neutral
//! label — never another vendor's name. The tag mechanics (setattr/getattr)
//! are Python-only (documented divergence in the module).

use hermes_agent::credential_source::{
    credential_source, source_label_key, ENTRA_ID, KEY_CMD, MINIMAX_OAUTH, SOURCE_ATTR,
    SOURCE_LABEL_KEYS, UNKNOWN_LABEL_KEY, VERTEX_OAUTH,
};

// TIER: unit — the four known sources resolve through the one table.
// PARITY: agent/credential_source.py lines 23-28
#[test]
fn known_sources_resolve_to_their_label_keys() {
    assert_eq!(
        source_label_key(Some(ENTRA_ID)),
        "cli.config.microsoft_entra_id"
    );
    assert_eq!(
        source_label_key(Some(VERTEX_OAUTH)),
        "cli.config.google_vertex_oauth"
    );
    assert_eq!(source_label_key(Some(KEY_CMD)), "cli.config.key_cmd_token");
    assert_eq!(
        source_label_key(Some(MINIMAX_OAUTH)),
        "cli.config.minimax_oauth"
    );
}

// TIER: unit — an untagged (None) or unknown source gets the NEUTRAL label —
// never another vendor's name.
// PARITY: agent/credential_source.py lines 29, 57
#[test]
fn unknown_source_gets_the_neutral_label() {
    assert_eq!(source_label_key(None), UNKNOWN_LABEL_KEY);
    assert_eq!(source_label_key(Some("minimax-oauth2")), UNKNOWN_LABEL_KEY);
    assert_eq!(source_label_key(Some("")), UNKNOWN_LABEL_KEY);
    assert_eq!(UNKNOWN_LABEL_KEY, "cli.config.token_provider");
}

// TIER: unit — credential_source passes through only a source the table
// knows; anything else (including a string key's absence of a tag) is None.
// PARITY: agent/credential_source.py lines 43-48
#[test]
fn credential_source_recognizes_only_known_tags() {
    assert_eq!(credential_source(Some(KEY_CMD)), Some(KEY_CMD));
    assert_eq!(credential_source(Some("vertex_oauth")), None);
    assert_eq!(credential_source(None), None);
}

// TIER: unit — the table carries exactly the four rows, keyed by the source
// constants; SOURCE_ATTR stays the documented Python-side tag name.
// PARITY: agent/credential_source.py lines 14-20, 23-28
#[test]
fn table_and_attr_constants_match_upstream() {
    assert_eq!(SOURCE_LABEL_KEYS.len(), 4);
    for (name, key) in SOURCE_LABEL_KEYS {
        assert_eq!(credential_source(Some(name)), Some(*name));
        assert!(key.starts_with("cli.config."));
    }
    assert_eq!(SOURCE_ATTR, "hermes_credential_source");
}
