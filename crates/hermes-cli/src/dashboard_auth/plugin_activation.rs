//! The backend process credential authorizes only the cross-process
//! activation POST.
//!
//! PARITY: `hermes_cli/dashboard_auth/plugin_activation.py` @ a6d60ed
//! (whole module).

/// The one route machine activation is admitted on.
///
/// PARITY: the `"/api/dashboard/agent-plugins/activate"` path check.
pub const PLUGIN_ACTIVATION_PATH: &str = "/api/dashboard/agent-plugins/activate";

/// Whether this request carries the backend process's activation
/// credential: a POST to the activation route, no `Origin` header
/// (browser requests never activate plugins), exactly one session-token
/// header value, non-empty, constant-time equal to the server token.
///
/// PARITY: `has_plugin_activation_token`. Machine activation stays
/// separate from provider sessions and other machine routes.
pub fn has_plugin_activation_token(
    method: &str,
    path: &str,
    has_origin_header: bool,
    token_header_values: &[String],
    session_token: &str,
) -> bool {
    if method != "POST" || path != PLUGIN_ACTIVATION_PATH || has_origin_header {
        return false;
    }
    token_header_values.len() == 1
        && !token_header_values[0].is_empty()
        && !session_token.is_empty()
        && constant_time_eq(token_header_values[0].as_bytes(), session_token.as_bytes())
}

/// Length-and-content constant-time comparison (`hmac.compare_digest`
/// over the encoded values upstream; no early exit on a mismatch).
fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    let mut diff = (a.len() ^ b.len()) as u32;
    for i in 0..a.len().max(b.len()) {
        let x = a.get(i).copied().unwrap_or(0);
        let y = b.get(i).copied().unwrap_or(0);
        diff |= (x ^ y) as u32;
    }
    diff == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(method: &str, path: &str, origin: bool, tokens: &[&str], server: &str) -> bool {
        has_plugin_activation_token(
            method,
            path,
            origin,
            &tokens.iter().map(|t| t.to_string()).collect::<Vec<_>>(),
            server,
        )
    }

    #[test]
    fn exact_credential_on_exact_route_admits() {
        assert!(check("POST", PLUGIN_ACTIVATION_PATH, false, &["tok"], "tok"));
    }

    #[test]
    fn every_deviation_refuses() {
        assert!(!check("GET", PLUGIN_ACTIVATION_PATH, false, &["tok"], "tok"));
        assert!(!check("POST", "/api/other", false, &["tok"], "tok"));
        assert!(!check("POST", PLUGIN_ACTIVATION_PATH, true, &["tok"], "tok"));
        assert!(!check("POST", PLUGIN_ACTIVATION_PATH, false, &[], "tok"));
        assert!(!check("POST", PLUGIN_ACTIVATION_PATH, false, &["tok", "tok"], "tok"));
        assert!(!check("POST", PLUGIN_ACTIVATION_PATH, false, &[""], "tok"));
        assert!(!check("POST", PLUGIN_ACTIVATION_PATH, false, &["tok"], ""));
        assert!(!check("POST", PLUGIN_ACTIVATION_PATH, false, &["tok"], "other"));
        assert!(!check("POST", PLUGIN_ACTIVATION_PATH, false, &["tok2"], "tok"));
    }
}
