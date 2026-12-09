//! Advisory only: simultaneous installs share profile data, not ownership.
//!
//! PARITY: `hermes_cli/shared_profile_warning.py` @ a6d60ed (whole
//! module). The install ledger and the home key come from
//! `hermes_cli.process_identity` / `hermes_constants`, other modules;
//! here they are inputs, so the decision — another install verified on
//! this home — is this module's own.

/// One verified install-ledger entry, as far as the warning reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LedgerEntry {
    pub install: Option<String>,
    pub hermes_home: Option<String>,
}

/// The advisory text, or `""` when no other installation is verified on
/// this home.
///
/// PARITY: `shared_profile_warning` — an old stamp or a profile name
/// alone cannot prove concurrent use; only a verified ledger entry for
/// a *different* install under the same home key warns.
pub fn shared_profile_warning(
    own_install: &str,
    home_key: &str,
    entries: &[LedgerEntry],
) -> String {
    let other_active = entries.iter().any(|entry| {
        entry.install.as_deref().is_some_and(|install| install != own_install)
            && entry.hermes_home.as_deref() == Some(home_key)
    });
    if other_active {
        "Another Hermes installation is using this profile. Both installations share \
         its settings and data, so changes can conflict. You can continue, or close \
         the other installation before making changes."
            .to_string()
    } else {
        String::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(install: Option<&str>, home: Option<&str>) -> LedgerEntry {
        LedgerEntry {
            install: install.map(str::to_string),
            hermes_home: home.map(str::to_string),
        }
    }

    #[test]
    fn other_install_on_same_home_warns() {
        let entries = vec![entry(Some("install-b"), Some("home-key"))];
        let warning = shared_profile_warning("install-a", "home-key", &entries);
        assert!(warning.starts_with("Another Hermes installation is using this profile."));
        assert!(warning.contains("share its settings and data"));
    }

    #[test]
    fn own_install_or_other_home_stays_silent() {
        let entries = vec![
            entry(Some("install-a"), Some("home-key")),
            entry(Some("install-b"), Some("other-home")),
            entry(None, Some("home-key")),
            entry(Some("install-b"), None),
        ];
        assert_eq!(shared_profile_warning("install-a", "home-key", &entries), "");
        assert_eq!(shared_profile_warning("install-a", "home-key", &[]), "");
    }
}
