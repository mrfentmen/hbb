//! Rust parity tests for `hermes_cli.shared_profile_warning` @ a6d60ed.
//!
//! The upstream suite drives real subprocesses and ledger files; these cases
//! pin the pure decision over the same verified-entry inputs.

use hermes_cli::shared_profile_warning::{shared_profile_warning, LedgerEntry, WARNING};

fn entry(install: &str, home: &str) -> LedgerEntry {
    LedgerEntry {
        install: Some(install.to_string()),
        hermes_home: Some(home.to_string()),
    }
}

#[test]
fn another_install_in_the_same_home_warns() {
    let entries = [entry("canary", "home-key")];
    assert_eq!(
        shared_profile_warning("stable", "home-key", &entries),
        WARNING
    );
}

#[test]
fn the_same_install_does_not_warn() {
    let entries = [entry("stable", "home-key")];
    assert_eq!(shared_profile_warning("stable", "home-key", &entries), "");
}

#[test]
fn another_install_in_a_different_home_does_not_warn() {
    let entries = [entry("canary", "other-home")];
    assert_eq!(shared_profile_warning("stable", "home-key", &entries), "");
}

#[test]
fn empty_or_missing_install_ids_are_not_proof() {
    let empty = [entry("", "home-key")];
    assert_eq!(shared_profile_warning("stable", "home-key", &empty), "");
    let missing = [LedgerEntry {
        install: None,
        hermes_home: Some("home-key".to_string()),
    }];
    assert_eq!(shared_profile_warning("stable", "home-key", &missing), "");
}

#[test]
fn missing_home_key_is_not_a_match() {
    let entries = [LedgerEntry {
        install: Some("canary".to_string()),
        hermes_home: None,
    }];
    assert_eq!(shared_profile_warning("stable", "home-key", &entries), "");
}

#[test]
fn one_matching_entry_among_many_warns() {
    let entries = [
        entry("stable", "home-key"),
        entry("canary", "other-home"),
        entry("other", "home-key"),
    ];
    assert_eq!(
        shared_profile_warning("stable", "home-key", &entries),
        WARNING
    );
}

#[test]
fn warning_text_names_the_shared_profile_risk() {
    assert!(WARNING.contains("Another Hermes installation"));
    assert!(WARNING.contains("share"));
    assert!(WARNING.contains("conflict"));
}
