//! Parity oracles for `approval/detection/hermes_store.py` @ a6d60ed.
//!
//! Upstream has no unit test for the fragment builders themselves; the
//! observable contract is `tests/approval/test_approval_hermes_home_floor.py`:
//! destructive verbs on the home or a protected store prompt, reads and
//! copies OUT stay clean, neighbours (`state.db.bak`, `sessions-old.tar`)
//! stay clean, and overwrites inside credential trees prompt while new
//! transcript files stay clean. These tests pin the same boundaries at the
//! fragment level (the verb tables that consume them live in the gate).

use hermes_tools::hermes_store::{
    hermes_home_bare_pattern, hermes_store_file_pattern, hermes_store_path_pattern,
    hermes_store_root_pattern, is_home_bare, is_store_file, is_store_path, is_store_root,
    HERMES_PROTECTED_SUBPATHS,
};

#[test]
fn protected_subpaths_match_upstream_pin() {
    assert_eq!(
        HERMES_PROTECTED_SUBPATHS,
        &[
            "state.db",
            "sessions",
            "browser-profile",
            "webapp",
            "mcp-tokens",
            "vault",
            "pairing",
            "platforms/pairing",
            "whatsapp/session",
            "platforms/whatsapp/session",
            "matrix/store",
            "platforms/matrix/store",
            "backend_migration",
        ]
    );
}

#[test]
fn file_fragment_escapes_db_dot_and_covers_sidecars() {
    let pat = hermes_store_file_pattern();
    assert!(pat.contains(r"state\.db(?:-wal|-shm|-journal)?"), "{pat}");
    assert!(pat.contains("sessions(?:/"), "{pat}");
    assert!(pat.contains("vault(?:/"), "{pat}");
    assert!(pat.contains("platforms/pairing"), "{pat}");
}

#[test]
fn root_fragment_gives_sessions_bare_root_only() {
    let pat = hermes_store_root_pattern();
    // sessions is the only directory store whose overwrite target is the root.
    assert!(pat.contains("sessions/?"), "{pat}");
    assert!(pat.contains(r"state\.db(?:-wal|-shm|-journal)?"), "{pat}");
}

#[test]
fn path_fragment_wraps_file_and_bare() {
    let pat = hermes_store_path_pattern();
    assert!(pat.starts_with("(?:"));
    assert!(pat.contains(&hermes_store_file_pattern()));
    assert!(pat.contains(&hermes_home_bare_pattern()));
}

#[test]
fn store_file_matches_stores_and_sidecars() {
    for text in [
        "~/.hermes/state.db",
        "~/.hermes/state.db-wal",
        "~/.hermes/state.db-shm",
        "~/.hermes/state.db-journal",
        "~/.hermes/sessions/x.jsonl",
        "~/.hermes/vault/vault.key",
        "~/.hermes/mcp-tokens/fixture.json",
        "~/.hermes/browser-profile/Cookies",
        "$HERMES_HOME/state.db",
        "${HERMES_HOME}/sessions/a.jsonl",
        "$home/.hermes/state.db",
        "${home}/.hermes/vault/vault.key",
    ] {
        assert!(is_store_file(text), "{text}");
        assert!(is_store_path(text), "{text}");
    }
}

#[test]
fn store_file_rejects_neighbours() {
    for text in [
        "~/.hermes/state.db.bak",
        "~/.hermes/state.db.backup-20261101",
        "~/.hermes/sessions-old.tar",
        "~/.hermes/skills/x",
        "~/.hermes/vaultish/x",
        "~/.hermes/vault.md",
        "~/.hermes2/state.db",
        "~/.hermes-backup/state.db",
    ] {
        assert!(!is_store_file(text), "{text}");
    }
}

#[test]
fn store_root_matches_overwrites_but_not_new_transcripts() {
    for text in [
        "~/.hermes/state.db",
        "~/.hermes/state.db-wal",
        "~/.hermes/sessions",
        "~/.hermes/sessions/",
        "~/.hermes/vault/vault.key",
        "~/.hermes/vault/vault.json.enc",
        "~/.hermes/mcp-tokens/fixture.json",
        "\"$HERMES_HOME/vault/key\"",
    ] {
        assert!(is_store_root(text), "{text}");
    }
    for text in [
        "~/.hermes/sessions/new.jsonl",
        "~/.hermes/skills/x",
        "~/.hermes/vaultish/x",
        "~/.hermes/vault.md",
        "~/.hermes/state.db.bak",
        "~/.hermes/sessions-old.tar",
    ] {
        assert!(!is_store_root(text), "{text}");
    }
}

#[test]
fn home_bare_matches_home_only() {
    for text in ["~/.hermes", "~/.hermes/", "~/.hermes/*", "$HERMES_HOME"] {
        assert!(is_home_bare(text), "{text}");
        assert!(is_store_path(text), "{text}");
    }
    for text in ["~/.hermes2", "~/.hermes-backup/state.db", "~/.hermes/skills/x"] {
        assert!(!is_home_bare(text), "{text}");
    }
}
