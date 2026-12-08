//! Tier: unit — parity tests for `gateway/session_info_route.py` @ a6d60ed.
//!
//! Mirrors `tests/gateway/test_session_info.py::TestChannelOverrideSessionInfo`
//! and the named-provider/endpoint cases in
//! `tests/gateway/test_channel_override_displays.py`. Runtime credential
//! resolution is injected: `gateway.run` and
//! `hermes_cli.runtime_provider_custom` are separate upstream modules, not
//! part of this port.

use hermes_gateway::session_info_route::{
    channel_override_route, ChannelOverride, GatewayChannelConfig, PlatformChannelConfig,
    ResolvedRuntime, SessionSourceInfo,
};

fn source(chat: Option<&str>, thread: Option<&str>, parent: Option<&str>) -> SessionSourceInfo {
    SessionSourceInfo {
        platform: "telegram".to_owned(),
        chat_id: chat.map(str::to_owned),
        thread_id: thread.map(str::to_owned),
        parent_chat_id: parent.map(str::to_owned),
    }
}

fn config(entries: &[(&str, Option<&str>, Option<&str>)]) -> GatewayChannelConfig {
    let mut platform = PlatformChannelConfig::default();
    for (key, model, provider) in entries {
        platform.channel_overrides.insert(
            (*key).to_owned(),
            ChannelOverride {
                model: model.map(str::to_owned),
                provider: provider.map(str::to_owned),
            },
        );
    }
    let mut config = GatewayChannelConfig::default();
    config.platforms.insert("telegram".to_owned(), platform);
    config
}

fn no_resolve(_provider: &str, _model: Option<&str>) -> Result<ResolvedRuntime, &'static str> {
    panic!("resolver must not be called")
}

#[test]
fn no_source_or_no_config_uses_base_model() {
    let cfg = config(&[("123", Some("override-model"), Some("anthropic"))]);
    assert_eq!(
        channel_override_route(Some(&cfg), None, no_resolve),
        (None, None, None)
    );
    assert_eq!(
        channel_override_route(None, Some(&source(Some("123"), None, None)), no_resolve),
        (None, None, None)
    );
}

#[test]
fn unmatched_or_empty_chat_has_no_override() {
    let cfg = config(&[("777", Some("override-model"), Some("anthropic"))]);
    assert_eq!(
        channel_override_route(
            Some(&cfg),
            Some(&source(Some("888"), None, None)),
            no_resolve
        ),
        (None, None, None)
    );
    // Upstream: `str(source.chat_id) if source.chat_id else ""`.
    assert_eq!(
        channel_override_route(Some(&cfg), Some(&source(Some(""), None, None)), no_resolve),
        (None, None, None)
    );
}

#[test]
fn model_only_override_reports_model_without_route() {
    let cfg = config(&[("123", Some("pinned/lane-model"), None)]);
    assert_eq!(
        channel_override_route(
            Some(&cfg),
            Some(&source(Some("123"), None, None)),
            no_resolve
        ),
        (Some("pinned/lane-model".to_owned()), None, None)
    );
}

#[test]
fn unresolvable_provider_forces_its_name() {
    let cfg = config(&[("123", Some("override-model"), Some("anthropic"))]);
    let (model, route, forced) = channel_override_route(
        Some(&cfg),
        Some(&source(Some("123"), None, None)),
        |provider, target| {
            assert_eq!(provider, "anthropic");
            assert_eq!(target, Some("override-model"));
            Err::<ResolvedRuntime, _>("no creds")
        },
    );
    assert_eq!(model.as_deref(), Some("override-model"));
    assert_eq!(route, None);
    assert_eq!(forced.as_deref(), Some("anthropic"));
}

#[test]
fn resolved_route_uses_override_runtime_not_global() {
    let cfg = config(&[("123", Some("override-model"), Some("anthropic"))]);
    let (model, route, forced) = channel_override_route(
        Some(&cfg),
        Some(&source(Some("123"), None, None)),
        |provider, target| {
            assert_eq!(provider, "anthropic");
            assert_eq!(target, Some("override-model"));
            Ok::<_, ()>(ResolvedRuntime {
                provider: Some("anthropic".to_owned()),
                base_url: Some("http://127.0.0.1:4000/v1".to_owned()),
                api_key: Some("override-key".to_owned()),
                model: None,
            })
        },
    );
    assert_eq!(model.as_deref(), Some("override-model"));
    let route = route.expect("route");
    assert_eq!(route["provider"].as_str(), Some("anthropic"));
    assert_eq!(route["base_url"].as_str(), Some("http://127.0.0.1:4000/v1"));
    assert_eq!(route["api_key"].as_str(), Some("override-key"));
    assert_eq!(route["_runtime_resolved"].as_bool(), Some(true));
    assert_eq!(forced, None);
}

#[test]
fn runtime_model_and_override_provider_identity_fill_gaps() {
    // Upstream: `model or runtime.get("model") or None`, and the identity
    // result falls back to `ch.provider` (`custom:<name>` here).
    let cfg = config(&[("123", None, Some("custom:channel-local"))]);
    let (model, route, forced) = channel_override_route(
        Some(&cfg),
        Some(&source(Some("123"), None, None)),
        |provider, target| {
            assert_eq!(provider, "custom:channel-local");
            assert_eq!(target, None);
            Ok::<_, ()>(ResolvedRuntime {
                provider: None,
                base_url: Some("http://127.0.0.1:7/v1".to_owned()),
                api_key: Some("k-channel".to_owned()),
                model: Some("shared-model".to_owned()),
            })
        },
    );
    assert_eq!(model.as_deref(), Some("shared-model"));
    let route = route.expect("route");
    assert_eq!(route["provider"].as_str(), Some("custom:channel-local"));
    assert_eq!(route["base_url"].as_str(), Some("http://127.0.0.1:7/v1"));
    assert_eq!(route["api_key"].as_str(), Some("k-channel"));
    assert_eq!(forced, None);
}

#[test]
fn lookup_prefers_chat_then_thread_then_parent() {
    let chat_only = config(&[
        ("123", Some("chat-model"), None),
        ("999", Some("thread-model"), None),
        ("777", Some("parent-model"), None),
    ]);
    let src = source(Some("123"), Some("999"), Some("777"));
    assert_eq!(
        channel_override_route(Some(&chat_only), Some(&src), no_resolve).0,
        Some("chat-model".to_owned())
    );

    let thread = config(&[
        ("999", Some("thread-model"), None),
        ("777", Some("parent-model"), None),
    ]);
    assert_eq!(
        channel_override_route(Some(&thread), Some(&src), no_resolve).0,
        Some("thread-model".to_owned())
    );

    let parent = config(&[("777", Some("parent-model"), None)]);
    assert_eq!(
        channel_override_route(Some(&parent), Some(&src), no_resolve).0,
        Some("parent-model".to_owned())
    );
}

#[test]
fn lookup_keys_are_deduplicated() {
    // `_channel_override_lookup_keys` uses `dict.fromkeys`; a repeated id
    // must be tried once even when it has no override.
    let cfg = config(&[("777", Some("parent-model"), None)]);
    let src = source(Some("555"), Some("555"), Some("777"));
    assert_eq!(
        channel_override_route(Some(&cfg), Some(&src), no_resolve).0,
        Some("parent-model".to_owned())
    );
}
