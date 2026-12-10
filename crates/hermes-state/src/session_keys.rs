//! The profile namespace of a gateway session key.
//!
//! PARITY: `session_keys.py` @ a6d60ed (whole module, 15 lines). A gateway key
//! is `agent:<ns>:...`; the namespace slot is `main` for the default profile
//! and `main~` for a profile literally named `main`.
//!
//! The namespace helper is also the inverse of
//! `gateway.session._session_key_namespace` from `persistence/core/keys.py`.

/// `"default"` for `main`, `"main"` for the marked `main~`, else the slot.
///
/// PARITY: `profile_from_session_key_namespace` (`persistence/core/keys.py`).
pub fn profile_from_session_key_namespace(namespace: &str) -> String {
    match namespace {
        "main" => "default".to_owned(),
        "main~" => "main".to_owned(),
        other => other.to_owned(),
    }
}

/// Profile namespace encoded in an `agent:<ns>:...` gateway session key, else
/// `None`. A missing namespace slot defaults to `main`; an empty key or a key
/// another producer minted is rejected.
///
/// PARITY: `profile_from_session_key` (`session_keys.py` @ a6d60ed).
pub fn profile_from_session_key(session_key: Option<&str>) -> Option<String> {
    let session_key = session_key.filter(|key| !key.is_empty())?;
    let mut parts = session_key.split(':');
    if parts.next() != Some("agent") {
        return None;
    }
    let namespace = parts.next()?;
    Some(profile_from_session_key_namespace(
        if namespace.is_empty() {
            "main"
        } else {
            namespace
        },
    ))
}
