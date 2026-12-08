//! Advisory only: simultaneous installs share profile data, not ownership.
//!
//! PARITY: `hermes_cli/shared_profile_warning.py` @ a6d60ed. PORT SEAM: the
//! caller supplies the launch install id, active home key, and verified ledger
//! entries; the process/ledger readers live outside this crate.

/// One verified ledger entry from another live installation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LedgerEntry {
    pub install: Option<String>,
    pub hermes_home: Option<String>,
}

/// The advisory shown when another live installation shares this profile.
pub const WARNING: &str = concat!(
    "Another Hermes installation is using this profile. Both installations share ",
    "its settings and data, so changes can conflict. You can continue, or close ",
    "the other installation before making changes."
);

/// Return the advisory when a verified entry belongs to another install in the
/// same home; otherwise `""`.
pub fn shared_profile_warning(
    own_install: &str,
    home_key: &str,
    entries: &[LedgerEntry],
) -> String {
    let another = entries.iter().any(|entry| {
        entry
            .install
            .as_deref()
            .is_some_and(|install| !install.is_empty() && install != own_install)
            && entry.hermes_home.as_deref() == Some(home_key)
    });
    if another {
        WARNING.to_string()
    } else {
        String::new()
    }
}
