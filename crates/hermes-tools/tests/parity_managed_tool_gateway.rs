//! Parity oracles for the managed tool gateway, mirroring upstream
//! tests/tools/test_managed_tool_gateway.py @ a6d60ed.
//!
//! Evidence tier: unit. Command: cargo test -p hermes-tools --test parity_managed_tool_gateway
//!
//! Upstream patches `managed_nous_tools_enabled` and
//! `hermes_cli.auth.resolve_nous_access_token` with monkeypatch; the Rust
//! port names the same seams (`set_nous_entitlement_for_test`,
//! `set_resolve_hook_for_test`) and drives them with recording closures.
//! The `managed_gateway_auth` cases in the upstream file belong to a different
//! module and are not ported here.

use std::sync::{Arc, Mutex};

use hermes_tools::managed_tool_gateway::{
    auth_json_path, build_vendor_gateway_url, get_tool_gateway_scheme,
    held_connectors_token, is_guest_state, is_managed_tool_gateway_ready,
    peek_nous_access_token, read_nous_access_token, read_nous_provider_state,
    resolve_free_search_gateway, resolve_managed_tool_gateway, set_ensure_portal_hook_for_test,
    set_guest_allowed_for_test, set_provider_state_for_test, set_resolve_hook_for_test,
    ResolveError,
};
use hermes_tools::tool_backend_helpers::set_nous_entitlement_for_test;
use serde_json::json;

static ENV_LOCK: Mutex<()> = Mutex::new(());

fn with_env(key: &str, value: Option<&str>, f: impl FnOnce()) {
    let old = std::env::var(key).ok();
    match value {
        Some(v) => std::env::set_var(key, v),
        None => std::env::remove_var(key),
    }
    f();
    match old {
        Some(v) => std::env::set_var(key, v),
        None => std::env::remove_var(key),
    }
}

fn clear_seams() {
    set_nous_entitlement_for_test(None);
    set_guest_allowed_for_test(None);
    set_provider_state_for_test(None);
    set_resolve_hook_for_test(None);
    set_ensure_portal_hook_for_test(None);
}

fn write_auth_json(home: &std::path::Path, body: &serde_json::Value) {
    std::fs::create_dir_all(home).unwrap();
    std::fs::write(home.join("auth.json"), serde_json::to_string(body).unwrap()).unwrap();
}

// ---------------------------------------------------------------------------
// resolve_managed_tool_gateway
// ---------------------------------------------------------------------------

#[test]
fn resolve_derives_vendor_origin_from_shared_domain() {
    let _guard = ENV_LOCK.lock().unwrap();
    clear_seams();
    set_nous_entitlement_for_test(Some(true));
    let token_reader = || Some("nous-token".to_string());
    with_env("TOOL_GATEWAY_DOMAIN", Some("nousresearch.com"), || {
        with_env("TOOL_GATEWAY_SCHEME", None, || {
            with_env("FIRECRAWL_GATEWAY_URL", None, || {
                let result = resolve_managed_tool_gateway(
                    "firecrawl",
                    None,
                    Some(&token_reader as &hermes_tools::managed_tool_gateway::TokenReader),
                )
                .unwrap();
                let config = result.expect("expected gateway config");
                assert_eq!(config.gateway_origin, "https://firecrawl-gateway.nousresearch.com");
                assert_eq!(config.nous_user_token, "nous-token");
                assert!(config.managed_mode);
                assert_eq!(config.vendor, "firecrawl");
            });
        });
    });
    clear_seams();
}

#[test]
fn resolve_uses_vendor_specific_override() {
    let _guard = ENV_LOCK.lock().unwrap();
    clear_seams();
    set_nous_entitlement_for_test(Some(true));
    let token_reader = || Some("nous-token".to_string());
    with_env(
        "BROWSER_USE_GATEWAY_URL",
        Some("http://browser-use-gateway.localhost:3009/"),
        || {
            let result = resolve_managed_tool_gateway(
                "browser-use",
                None,
                Some(&token_reader as &hermes_tools::managed_tool_gateway::TokenReader),
            )
            .unwrap();
            let config = result.expect("expected gateway config");
            assert_eq!(
                config.gateway_origin,
                "http://browser-use-gateway.localhost:3009"
            );
        },
    );
    with_env("BROWSER_USE_GATEWAY_URL", None, || {});
    clear_seams();
}

#[test]
fn resolve_inactive_without_nous_token() {
    let _guard = ENV_LOCK.lock().unwrap();
    clear_seams();
    set_nous_entitlement_for_test(Some(true));
    let token_reader = || None;
    with_env("TOOL_GATEWAY_DOMAIN", Some("nousresearch.com"), || {
        let result = resolve_managed_tool_gateway(
            "firecrawl",
            None,
            Some(&token_reader as &hermes_tools::managed_tool_gateway::TokenReader),
        )
        .unwrap();
        assert!(result.is_none());
    });
    clear_seams();
}

#[test]
fn resolve_disabled_without_subscription() {
    let _guard = ENV_LOCK.lock().unwrap();
    clear_seams();
    set_nous_entitlement_for_test(Some(false));
    let token_reader = || Some("nous-token".to_string());
    with_env("TOOL_GATEWAY_DOMAIN", Some("nousresearch.com"), || {
        let result = resolve_managed_tool_gateway(
            "firecrawl",
            None,
            Some(&token_reader as &hermes_tools::managed_tool_gateway::TokenReader),
        )
        .unwrap();
        assert!(result.is_none());
    });
    clear_seams();
}

#[test]
fn free_search_bypasses_entitlement_gate() {
    let _guard = ENV_LOCK.lock().unwrap();
    clear_seams();
    // Even with no entitlement the perplexity fast-search route resolves when
    // a token is available (upstream never checks the gate here).
    set_nous_entitlement_for_test(Some(false));
    let token_reader = || Some("nous-token".to_string());
    with_env("TOOL_GATEWAY_DOMAIN", Some("nousresearch.com"), || {
        with_env("TOOL_GATEWAY_SCHEME", None, || {
            let result = resolve_free_search_gateway(Some(
                &token_reader as &hermes_tools::managed_tool_gateway::TokenReader,
            ))
            .unwrap()
            .expect("free search must resolve without entitlement");
            assert_eq!(
                result.gateway_origin,
                "https://perplexity-gateway.nousresearch.com"
            );
            assert_eq!(result.nous_user_token, "nous-token");
            assert!(result.managed_mode);
        });
    });
    clear_seams();
}

// ---------------------------------------------------------------------------
// read_nous_access_token / is_managed_tool_gateway_ready
// ---------------------------------------------------------------------------

fn iso_in(seconds_from_now: i64) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
        + seconds_from_now;
    let dt = chrono::DateTime::from_timestamp(now, 0).unwrap();
    dt.to_rfc3339_opts(chrono::SecondsFormat::AutoSi, false)
}

#[test]
fn read_refreshes_expiring_cached_token() {
    let _guard = ENV_LOCK.lock().unwrap();
    clear_seams();
    let home = tempfile::TempDir::new().unwrap();
    with_env("HERMES_HOME", Some(home.path().to_str().unwrap()), || {
        with_env("TOOL_GATEWAY_USER_TOKEN", None, || {
            // Expires in 30s: inside the 120s skew, so the held token is not
            // fresh and the resolver must be consulted.
            write_auth_json(
                home.path(),
                &json!({"providers": {"nous": {
                    "access_token": "stale-token",
                    "refresh_token": "refresh-token",
                    "expires_at": iso_in(30),
                }}}),
            );
            let hook: Arc<hermes_tools::managed_tool_gateway::ResolveHook> =
                Arc::new(|_skew| Ok("fresh-token".to_string()));
            set_resolve_hook_for_test(Some(hook));
            assert_eq!(read_nous_access_token().as_deref(), Some("fresh-token"));
        });
    });
    clear_seams();
}

#[test]
fn ready_skips_refresh_for_expired_cached_token() {
    let _guard = ENV_LOCK.lock().unwrap();
    clear_seams();
    let home = tempfile::TempDir::new().unwrap();
    with_env("HERMES_HOME", Some(home.path().to_str().unwrap()), || {
        with_env("TOOL_GATEWAY_USER_TOKEN", None, || {
            with_env("TOOL_GATEWAY_DOMAIN", Some("nousresearch.com"), || {
                set_nous_entitlement_for_test(Some(true));
                write_auth_json(
                    home.path(),
                    &json!({"providers": {"nous": {
                        "access_token": "expired-token",
                        "refresh_token": "refresh-token",
                        "expires_at": iso_in(-30),
                    }}}),
                );
                let calls = Arc::new(Mutex::new(Vec::<i64>::new()));
                let probe = calls.clone();
                let hook: Arc<hermes_tools::managed_tool_gateway::ResolveHook> =
                    Arc::new(move |skew| {
                        probe.lock().unwrap().push(skew);
                        Ok("fresh-token".to_string())
                    });
                set_resolve_hook_for_test(Some(hook));
                // peek (skew None) still holds the expired token, so readiness
                // must be true without touching the refresh path.
                assert!(is_managed_tool_gateway_ready("modal", None, None)
                    .unwrap());
                assert!(calls.lock().unwrap().is_empty());
            });
        });
    });
    clear_seams();
}

// ---------------------------------------------------------------------------
// provider-state fallback / pure helpers
// ---------------------------------------------------------------------------

#[test]
fn provider_state_falls_back_to_global_root_for_share_auth_profiles() {
    let _guard = ENV_LOCK.lock().unwrap();
    clear_seams();
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path().join(".hermes");
    let profile = root.join("profiles").join("work");
    std::fs::create_dir_all(&profile).unwrap();
    write_auth_json(
        &root,
        &json!({"version": 1, "providers": {"nous": {"auth_method": "anonymous", "access_token": "tok"}}}),
    );
    with_env("HERMES_HOME", Some(profile.to_str().unwrap()), || {
        let state = read_nous_provider_state().expect("share-auth profile must see root identity");
        assert_eq!(
            state.get("auth_method").and_then(|v| v.as_str()),
            Some("anonymous")
        );
    });
    clear_seams();
}

#[test]
fn guest_state_counts_only_while_guests_allowed() {
    let _guard = ENV_LOCK.lock().unwrap();
    clear_seams();
    let guest = json!({"auth_method": "anonymous", "access_token": "tok"});
    assert!(is_guest_state(&guest));
    assert!(!is_guest_state(&json!({"auth_method": "oauth"})));
    // Forced provider state honors the guest gate.
    set_provider_state_for_test(Some(Some(guest.clone())));
    set_guest_allowed_for_test(Some(false));
    assert!(read_nous_provider_state().is_none());
    set_guest_allowed_for_test(Some(true));
    assert_eq!(read_nous_provider_state().unwrap(), guest);
    clear_seams();
}

#[test]
fn peek_prefers_env_override_over_store() {
    let _guard = ENV_LOCK.lock().unwrap();
    clear_seams();
    let home = tempfile::TempDir::new().unwrap();
    with_env("HERMES_HOME", Some(home.path().to_str().unwrap()), || {
        write_auth_json(
            home.path(),
            &json!({"providers": {"nous": {"access_token": "store-token"}}}),
        );
        with_env("TOOL_GATEWAY_USER_TOKEN", Some("  override-token  "), || {
            assert_eq!(peek_nous_access_token().as_deref(), Some("override-token"));
            assert_eq!(read_nous_access_token().as_deref(), Some("override-token"));
        });
        with_env("TOOL_GATEWAY_USER_TOKEN", Some("   "), || {
            // Blank override counts as unset; the store token shows through.
            assert_eq!(peek_nous_access_token().as_deref(), Some("store-token"));
        });
    });
    clear_seams();
}

#[test]
fn held_token_prefers_live_over_expiring() {
    let state = json!({
        "access_token": "expiring",
        "expires_at": iso_in(10),
    });
    // Skew 120: expiring within the window, no live token.
    assert!(held_connectors_token(&state, Some(120)).is_none());
    // Skew None (probe): the held token still counts.
    assert_eq!(
        held_connectors_token(&state, None).as_deref(),
        Some("expiring")
    );
    let fresh = json!({
        "access_token": "fresh",
        "expires_at": iso_in(3600),
    });
    assert_eq!(
        held_connectors_token(&fresh, Some(120)).as_deref(),
        Some("fresh")
    );
}

#[test]
fn dead_credential_without_replacement_yields_none() {
    let _guard = ENV_LOCK.lock().unwrap();
    clear_seams();
    let home = tempfile::TempDir::new().unwrap();
    with_env("HERMES_HOME", Some(home.path().to_str().unwrap()), || {
        with_env("TOOL_GATEWAY_USER_TOKEN", None, || {
            write_auth_json(
                home.path(),
                &json!({"providers": {"nous": {
                    "access_token": "stale",
                    "expires_at": iso_in(-60),
                }}}),
            );
            let hook: Arc<hermes_tools::managed_tool_gateway::ResolveHook> =
                Arc::new(|_skew| Err(ResolveError::Dead("anon_credential_dead".to_string())));
            set_resolve_hook_for_test(Some(hook));
            // No portal hook installed: retired identity is retired, never
            // silently replaced.
            assert!(read_nous_access_token().is_none());
        });
    });
    clear_seams();
}

#[test]
fn scheme_defaults_and_rejects() {
    let _guard = ENV_LOCK.lock().unwrap();
    with_env("TOOL_GATEWAY_SCHEME", None, || {
        assert_eq!(get_tool_gateway_scheme().unwrap(), "https");
    });
    with_env("TOOL_GATEWAY_SCHEME", Some("  HTTP "), || {
        assert_eq!(get_tool_gateway_scheme().unwrap(), "http");
    });
    with_env("TOOL_GATEWAY_SCHEME", Some("gopher"), || {
        assert!(get_tool_gateway_scheme().is_err());
    });
}

#[test]
fn vendor_url_trims_domain_and_override_slashes() {
    let _guard = ENV_LOCK.lock().unwrap();
    with_env("TOOL_GATEWAY_SCHEME", Some("https"), || {
        with_env("TOOL_GATEWAY_DOMAIN", Some("  /nousresearch.com/ "), || {
            with_env("TOOL_GATEWAY_URL", None, || {
                with_env("FIRECRAWL_GATEWAY_URL", None, || {
                    assert_eq!(
                        build_vendor_gateway_url("firecrawl").unwrap(),
                        "https://firecrawl-gateway.nousresearch.com"
                    );
                });
            });
        });
    });
}

#[test]
fn auth_json_path_follows_hermes_home() {
    let _guard = ENV_LOCK.lock().unwrap();
    let home = tempfile::TempDir::new().unwrap();
    with_env("HERMES_HOME", Some(home.path().to_str().unwrap()), || {
        assert_eq!(auth_json_path(), home.path().join("auth.json"));
    });
}
