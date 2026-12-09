//! The profile a gateway session key names.
//!
//! PARITY: `persistence/core/keys.py` @ a6d60ed (whole module).
//!
//! A gateway session key is `agent:<ns>:...`; the `<ns>` slot is the
//! profile namespace, `main` for the default profile and the marked
//! `main~` for a profile literally named `main`.

/// Inverse of `gateway.session._session_key_namespace` for the `<ns>` slot.
///
/// PARITY: `profile_from_session_key_namespace` (upstream lines 12-19):
/// `"default"` for `main`, `"main"` for the marked `main~`, else the slot
/// is the profile id.
pub fn profile_from_session_key_namespace(namespace: &str) -> &str {
    match namespace {
        "main" => "default",
        "main~" => "main",
        other => other,
    }
}

/// Profile encoded in an `agent:<ns>:…` gateway key (`default` for
/// `main`), or `None` for a keyless row (CLI/subagent lineage) or a key
/// another producer minted (hosted rooms, tests).
///
/// PARITY: `session_key_profile` (upstream lines 22-29). Non-string keys
/// are `None` upstream (`isinstance` check); callers with untyped keys map
/// non-strings to `""` here, which also yields `None`.
pub fn session_key_profile(session_key: &str) -> Option<&str> {
    let mut parts = session_key.split(':');
    let first = parts.next()?;
    let namespace = parts.next()?;
    // len(parts) < 3 check upstream: at least one more ':'-field must exist.
    parts.next()?;
    if first != "agent" || namespace.is_empty() {
        return None;
    }
    Some(profile_from_session_key_namespace(namespace))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn namespace_mapping() {
        assert_eq!(profile_from_session_key_namespace("main"), "default");
        assert_eq!(profile_from_session_key_namespace("main~"), "main");
        assert_eq!(profile_from_session_key_namespace("work"), "work");
        assert_eq!(profile_from_session_key_namespace(""), "");
    }

    #[test]
    fn profile_from_gateway_keys() {
        assert_eq!(session_key_profile("agent:main:slack:D1"), Some("default"));
        assert_eq!(session_key_profile("agent:main~:slack:D1"), Some("main"));
        assert_eq!(session_key_profile("agent:work:cli"), Some("work"));
    }

    #[test]
    fn keyless_and_foreign_keys_are_none() {
        assert_eq!(session_key_profile(""), None);
        assert_eq!(session_key_profile("agent:main"), None);
        assert_eq!(session_key_profile("agent::x"), None);
        assert_eq!(session_key_profile("room:main:x"), None);
        assert_eq!(session_key_profile("main"), None);
    }
}
