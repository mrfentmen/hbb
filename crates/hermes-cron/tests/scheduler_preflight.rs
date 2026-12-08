//! Parity tests for `cron.scheduler_preflight` @ a6d60ed (Hermes cron lane).
//!
//! Upstream behavior tests: `tests/cron/test_cron_multiplex_profile_route_preflight.py`,
//! `tests/cron/test_cron_multiplex_shared_route_delivery.py`,
//! `tests/cron/test_preflight_managed_routes.py`,
//! `tests/cron/test_preflight_credential_verdict_names_home.py`, and
//! `tests/gateway/outbound/test_send_message_shared_bot_route_gate.py`.
//!
//! Tier 1 = pure decision; tier 2 = injected live state; tier 3 = orchestration.
//! All checks deferred to CI (agent execution disabled, RULES §0.1).

use std::cell::Cell;
use std::collections::HashSet;
use std::io::ErrorKind;
use std::path::Path;

use hermes_cron::scheduler_preflight::{
    cron_default_provider, cron_preflight_enabled, delivery_platform_routed_from_primary_gateway,
    empty_requested_mcp_toolsets, has_credential_platform, is_transient_provider_resolve_error,
    parse_profile_routes, preflight_check_delivery, preflight_check_provider_key,
    preflight_check_skills, preflight_job_config, prepare_no_agent_delivery, primary_route_tables,
    profile_routes_from_layers, shared_route_serves, CheckResult, CredentialScope, DeliveryContext,
    DeliveryTarget, ProviderResolution, ResolveErrorFrame, SharedRouteAdapters,
};
use serde_json::json;

fn target(platform: &str, chat_id: &str, thread_id: Option<&str>) -> DeliveryTarget {
    DeliveryTarget {
        platform: platform.to_owned(),
        chat_id: Some(chat_id.to_owned()),
        thread_id: thread_id.map(str::to_owned),
    }
}

fn delivery_context() -> DeliveryContext {
    let mut known_platforms = HashSet::new();
    for platform in ["telegram", "slack", "discord"] {
        known_platforms.insert(platform.to_owned());
    }
    let connected = HashSet::from(["telegram".to_owned()]);
    DeliveryContext {
        known_platforms,
        connected_platforms: Some(connected),
        ..DeliveryContext::default()
    }
}

// Tier 1 — transient provider-resolution classification.

#[test]
fn transient_provider_resolve_errors_include_cause_chain() {
    // PARITY: scheduler_preflight.py:43-79, fallback must see transport blips.
    let by_name = ResolveErrorFrame {
        type_name: "ConnectError",
        message: "connect failed",
        ..ResolveErrorFrame::default()
    };
    assert!(is_transient_provider_resolve_error(&[by_name.clone()]));

    let http = ResolveErrorFrame {
        type_name: "APIStatusError",
        module: "httpx._exceptions",
        message: "Connection refused",
        ..ResolveErrorFrame::default()
    };
    assert!(is_transient_provider_resolve_error(&[http]));

    let dns = ResolveErrorFrame {
        type_name: "OSError",
        message: "temporary failure in name resolution",
        kind: Some(ErrorKind::HostUnreachable),
        ..ResolveErrorFrame::default()
    };
    assert!(is_transient_provider_resolve_error(&[dns]));

    let gaierror = ResolveErrorFrame {
        type_name: "gaierror",
        message: "Name or service not known",
        is_gaierror: true,
        eai_code: Some(-2),
        ..ResolveErrorFrame::default()
    };
    assert!(is_transient_provider_resolve_error(&[gaierror]));

    let bare = ResolveErrorFrame {
        type_name: "Exception",
        message: "nodename nor servname provided, not known",
        ..ResolveErrorFrame::default()
    };
    assert!(is_transient_provider_resolve_error(&[bare]));

    let wrapped = ResolveErrorFrame {
        type_name: "RuntimeError",
        message: "provider resolution failed",
        ..ResolveErrorFrame::default()
    };
    assert!(is_transient_provider_resolve_error(&[wrapped, by_name]));
    assert!(!is_transient_provider_resolve_error(&[ResolveErrorFrame {
        type_name: "ValueError",
        message: "invalid credential",
        ..ResolveErrorFrame::default()
    }]));
    // Never mix gaierror EAI_* and plain OSError errno namespaces.
    assert!(!is_transient_provider_resolve_error(&[ResolveErrorFrame {
        type_name: "OSError",
        message: "ok",
        kind: Some(ErrorKind::PermissionDenied),
        ..ResolveErrorFrame::default()
    }]));
}

// Tier 1 — config switches and credential verdicts.

#[test]
fn preflight_is_on_unless_literally_false() {
    // PARITY: scheduler_preflight.py:82-91.
    assert!(cron_preflight_enabled(&json!({})));
    assert!(cron_preflight_enabled(&json!({"cron": "bad"})));
    assert!(cron_preflight_enabled(&json!({"cron": {"preflight": null}})));
    assert!(!cron_preflight_enabled(&json!({"cron": {"preflight": false}})));
    assert_eq!(
        cron_default_provider(&json!({"cron": {"model_provider": " openai-codex "}})),
        "openai-codex"
    );
    assert_eq!(cron_default_provider(&json!({"cron": {}})), "");
}

#[test]
fn missing_credential_verdict_names_profile_and_home() {
    // PARITY: tests/cron/test_preflight_credential_verdict_names_home.py.
    let scope = CredentialScope {
        profile: "alpha",
        home: Path::new("/tmp/root/profiles/alpha"),
    };
    let job = json!({"id": "7a6ae427c1d8", "provider": "openai-codex", "model": "gpt-5.6-sol"});
    let reason = preflight_check_provider_key(
        &job,
        &json!({"cron": {}}),
        "",
        Some(false),
        &scope,
        |requested, model, base_url| {
            assert_eq!(requested, Some("openai-codex"));
            assert_eq!(model, "gpt-5.6-sol");
            assert_eq!(base_url, None);
            Err(ProviderResolution::MissingCredential {
                message: "No credentials stored".to_owned(),
            })
        },
    )
    .expect("missing credential blocks");
    assert!(reason.starts_with(
        "provider credential missing: No credentials stored [profile 'alpha', HERMES_HOME \
         /tmp/root/profiles/alpha]."
    ));
    assert!(reason.contains("hermes cron edit 7a6ae427c1d8 --provider <p>"));
}

#[test]
fn fallback_and_rate_limit_never_block_on_a_key() {
    // PARITY: scheduler_preflight.py:94-128 (auth fallback / quota hold).
    let job = json!({"id": "j1", "base_url": "https://example.invalid/v1"});
    let cfg = json!({"cron": {"model_provider": "openai-codex"}});
    let scope = CredentialScope {
        profile: "",
        home: Path::new("/root/.hermes"),
    };

    assert_eq!(
        preflight_check_provider_key(&job, &cfg, "gpt-5", Some(true), &scope, |_, _, _| {
            panic!("fallback chain must skip the credential probe")
        }),
        None
    );
    assert_eq!(
        preflight_check_provider_key(&job, &cfg, "gpt-5", None, &scope, |_, _, _| {
            panic!("a failed fallback lookup fails open")
        }),
        None
    );
    assert_eq!(
        preflight_check_provider_key(&job, &cfg, "gpt-5", Some(false), &scope, |requested,
                                                                                model,
                                                                                base_url| {
            assert_eq!(requested, Some("openai-codex"));
            assert_eq!(model, "gpt-5");
            assert_eq!(base_url, Some("https://example.invalid/v1"));
            Err(ProviderResolution::RateLimited)
        }),
        None
    );
}

// Tier 1 — profile routes and the shared adapter view.

#[test]
fn route_parsing_sorts_by_specificity_and_skips_invalid_entries() {
    // PARITY: gateway/profile_routing.py:140-178.
    let routes = parse_profile_routes(Some(&json!([
        {"name": "chat", "platform": "telegram", "chat_id": "-100", "profile": "sat"},
        {"name": "dm", "platform": "telegram", "user_id": "399611999", "profile": "sat"},
        {"name": "bad", "platform": "telegram", "profile": "../etc"},
        {"name": "off", "platform": "telegram", "chat_id": "1", "profile": "sat", "enabled": false},
        {"name": "nouser", "platform": "telegram", "user_id": "", "profile": "sat"}
    ])));
    assert_eq!(routes.len(), 3);
    assert_eq!(routes[0].name, "dm");
    assert_eq!(routes[0].specificity(), 16);
    assert_eq!(routes[1].name, "chat");
    assert_eq!(routes[2].name, "off");
    assert!(!routes[2].enabled);
}

#[test]
fn managed_route_layers_replace_user_file_routes() {
    // PARITY: tests/cron/test_preflight_managed_routes.py.
    let user = json!({"gateway": {"profile_routes": [
        {"platform": "telegram", "chat_id": "-100", "profile": "sat"}
    ]}});
    let managed = json!({"gateway": {"profile_routes": [
        {"platform": "whatsapp", "chat_id": "123@g.us", "profile": "sat"}
    ]}});
    let routes = profile_routes_from_layers(Some(&user), Some(&managed));
    assert_eq!(routes.len(), 1);
    assert_eq!(routes[0].platform, "whatsapp");
    assert!(delivery_platform_routed_from_primary_gateway("whatsapp", &routes));
    assert!(!delivery_platform_routed_from_primary_gateway("telegram", &routes));
}

#[test]
fn route_tables_fail_closed_when_the_read_failed() {
    // PARITY: scheduler_preflight.py:160-181.
    let routes = parse_profile_routes(Some(&json!([
        {"platform": "telegram", "chat_id": "C1", "profile": "sat"},
        {"platform": "discord", "chat_id": "C2", "profile": "other"}
    ])));
    let (own, dispatch) = primary_route_tables(&routes, "sat", false, true);
    assert_eq!(own.len(), 1);
    assert_eq!(dispatch.expect("read ok").len(), 2);
    assert_eq!(primary_route_tables(&routes, "sat", true, true).0.len(), 0);
    assert_eq!(primary_route_tables(&routes, "sat", false, false).1, None);
}

#[test]
fn shared_view_is_falsy_without_routes_or_adapters() {
    // PARITY: test_cron_multiplex_shared_route_delivery.py:108-110.
    let empty: SharedRouteAdapters<&str> = SharedRouteAdapters::new(Vec::new(), Vec::new(), None);
    assert!(!empty.is_usable());
    let no_routes = SharedRouteAdapters::new([("discord".to_owned(), "primary")], vec![], None);
    assert_eq!(no_routes.get("discord", Some(&target("discord", "C1", None)), None), None);
}

#[test]
fn exact_enabled_route_lends_the_primary_adapter_only() {
    // PARITY: test_cron_multiplex_shared_route_delivery.py:76-104.
    let routes = parse_profile_routes(Some(&json!([
        {"platform": "discord", "guild_id": "G1", "chat_id": "C1", "profile": "fitness"},
        {"platform": "discord", "chat_id": "999", "profile": "fitness", "enabled": false},
        {"platform": "discord", "chat_id": "777", "profile": "other"}
    ])));
    let shared = SharedRouteAdapters::new(
        [("discord".to_owned(), "primary")],
        routes,
        Some(Vec::new()),
    );
    assert_eq!(
        shared.get("discord", Some(&target("discord", "C1", None)), None),
        Some(&"primary")
    );
    for chat in ["424242", "999", "777"] {
        assert_eq!(
            shared.get("discord", Some(&target("discord", chat, None)), None),
            None
        );
    }
    assert_eq!(shared.get("discord", None, None), None);
    assert_eq!(
        shared.get("discord", Some(&target("discord", "C1", None)), Some(&"fallback")),
        Some(&"fallback")
    );
    // The primary's dispatch table comes from one read; a failed read refuses all.
    let failed = SharedRouteAdapters::new(
        [("discord".to_owned(), "primary")],
        parse_profile_routes(Some(&json!([
            {"platform": "discord", "chat_id": "C1", "profile": "fitness"}
        ]))),
        None,
    );
    assert_eq!(failed.get("discord", Some(&target("discord", "C1", None)), None), None);
}

#[test]
fn telegram_user_id_only_dm_routes_are_target_exact() {
    // PARITY: test_cron_multiplex_shared_route_delivery.py:223-252 / #146336.
    let telegram = parse_profile_routes(Some(&json!([
        {"platform": "telegram", "user_id": "399611999", "profile": "sat"}
    ])));
    let shared = SharedRouteAdapters::new(
        [("telegram".to_owned(), "primary")],
        telegram,
        Some(Vec::new()),
    );
    assert_eq!(
        shared.get("telegram", Some(&target("telegram", "399611999", None)), None),
        Some(&"primary")
    );
    for chat in ["42", "-1001234"] {
        assert_eq!(
            shared.get("telegram", Some(&target("telegram", chat, None)), None),
            None
        );
    }
    let discord = parse_profile_routes(Some(&json!([
        {"platform": "discord", "user_id": "399611999", "profile": "sat"}
    ])));
    let other = SharedRouteAdapters::new(
        [("discord".to_owned(), "primary")],
        discord,
        Some(Vec::new()),
    );
    assert_eq!(
        other.get("discord", Some(&target("discord", "399611999", None)), None),
        None
    );
}

#[test]
fn dispatch_winner_protects_threads_pinned_to_another_profile() {
    // PARITY: test_send_message_shared_bot_route_gate.py:299-324 / #147602.
    let routes = parse_profile_routes(Some(&json!([
        {"name": "chat", "platform": "telegram", "chat_id": "-100222", "profile": "sec"},
        {"name": "pinned", "platform": "telegram", "chat_id": "-100222", "thread_id": "7",
         "profile": "other"}
    ])));
    let shared = SharedRouteAdapters::new(
        [("telegram".to_owned(), "primary")],
        routes.clone(),
        Some(routes),
    );
    assert_eq!(
        shared.get("telegram", Some(&target("telegram", "-100222", Some("7"))), None),
        None
    );
    assert_eq!(
        shared.get("telegram", Some(&target("telegram", "-100222", Some("8"))), None),
        Some(&"primary")
    );
    assert_eq!(
        shared.get("telegram", Some(&target("telegram", "-100222", None)), None),
        Some(&"primary")
    );

    // Discord thread ids are global: a chat route cannot reach a foreign thread.
    let discord_routes = parse_profile_routes(Some(&json!([
        {"platform": "discord", "chat_id": "C1", "profile": "sat"}
    ])));
    let discord = SharedRouteAdapters::new(
        [("discord".to_owned(), "primary")],
        discord_routes,
        Some(Vec::new()),
    );
    assert_eq!(
        discord.get("discord", Some(&target("discord", "C1", Some("foreign"))), None),
        None
    );
}

#[test]
fn shared_route_serves_honors_own_bots_and_failed_config_reads() {
    // PARITY: scheduler_preflight.py:327-340.
    let routes = parse_profile_routes(Some(&json!([
        {"platform": "telegram", "chat_id": "C1", "profile": "sat"}
    ])));
    let routed_target = target("telegram", "C1", None);
    assert!(shared_route_serves(
        &routed_target,
        &routes,
        Some(&[]),
        Some(&HashSet::new())
    ));
    let connected = HashSet::from(["telegram".to_owned()]);
    assert!(!shared_route_serves(
        &routed_target,
        &routes,
        Some(&[]),
        Some(&connected)
    ));
    // Config unavailable: the route decides, not the satellite's bot list.
    assert!(shared_route_serves(&routed_target, &routes, Some(&[]), None));
    assert!(!has_credential_platform(["local"], None));
    assert!(has_credential_platform(["local", "telegram"], None));
    assert!(has_credential_platform(Vec::<&str>::new(), Some("sat")));
}

// Tier 2 — delivery preflight with live platform state injected.

#[test]
fn delivery_preflight_checks_platform_resolution_and_credentials() {
    // PARITY: scheduler_preflight.py:343-420.
    let ctx = delivery_context();
    assert_eq!(preflight_check_delivery(&json!({"deliver": "local"}), &ctx), None);
    assert_eq!(preflight_check_delivery(&json!({"deliver": "inbox"}), &ctx), None);
    assert_eq!(
        preflight_check_delivery(&json!({"deliver": "bot-chat:sat,inbox"}), &ctx),
        None
    );
    assert_eq!(
        preflight_check_delivery(&json!({"deliver": "telegram:-100:14"}), &ctx),
        None
    );
    assert_eq!(
        preflight_check_delivery(&json!({"deliver": "discord:12345"}), &ctx),
        Some("delivery platform 'discord' has no gateway credentials configured (not connected). \
               Configure it via `hermes setup` or change the job's `deliver` target.".to_owned())
    );
    assert_eq!(
        preflight_check_delivery(&json!({"deliver": "carrier-pigeon"}), &ctx),
        Some("delivery platform 'carrier-pigeon' is not a known cron delivery target. Fix the job's \
               `deliver` value or configure the platform's gateway credentials.".to_owned())
    );
    assert_eq!(
        preflight_check_delivery(&json!({"deliver": "carrier-pigeon:123"}), &ctx),
        Some("delivery target 'carrier-pigeon:123': Unknown or unregistered plugin platform: \
               carrier-pigeon".to_owned())
    );
    // Gateway config load failure fails open.
    let no_config = DeliveryContext {
        connected_platforms: None,
        ..delivery_context()
    };
    assert_eq!(
        preflight_check_delivery(&json!({"deliver": "discord:12345"}), &no_config),
        None
    );
}

#[test]
fn delivery_preflight_honors_failure_lanes_relay_and_master_routes() {
    // PARITY: #97476, NS-788, tests/cron/test_cron_relay_delivery_guards.py:108-134.
    let mut ctx = delivery_context();
    ctx.relay_fronted_platforms.insert("slack".to_owned());
    ctx.connected_platforms = Some(HashSet::from(["relay".to_owned()]));
    assert_eq!(preflight_check_delivery(&json!({"deliver": "slack:D0BJTDCSR7C"}), &ctx), None);
    assert!(preflight_check_delivery(&json!({"deliver": "discord:12345"}), &ctx).is_some());

    // An unresolved failure-only destination never blocks the run.
    let failure_only = json!({"deliver": "local", "failure_deliver": "ghost:chat"});
    assert_eq!(preflight_check_delivery(&failure_only, &ctx), None);

    // A primary route rescues a platform unconnected in the satellite home.
    let routed = parse_profile_routes(Some(&json!([
        {"platform": "telegram", "chat_id": "-100", "profile": "sat"}
    ])));
    let master = DeliveryContext {
        connected_platforms: Some(HashSet::new()),
        routed_platforms: routed,
        ..delivery_context()
    };
    assert_eq!(
        preflight_check_delivery(&json!({"deliver": "telegram:-100"}), &master),
        None
    );
}

#[test]
fn moved_platform_targets_name_the_install_hint() {
    // PARITY: cron/scheduler_delivery.py:437-451 (left-core plugin platforms).
    let mut ctx = delivery_context();
    ctx.moved_platforms.insert(
        "slack".to_owned(),
        ". Install the plugin (`hermes plugins list`)".to_owned(),
    );
    let reason = preflight_check_delivery(&json!({"deliver": "slack:D0BJTDCSR7C"}), &ctx)
        .expect("moved platform blocked");
    assert!(reason.starts_with(
        "delivery target 'slack:D0BJTDCSR7C': Unknown or unregistered plugin platform: slack"
    ));
    assert!(reason.contains("hermes plugins list"));
}

#[test]
fn skill_and_mcp_checks_block_only_on_affirmative_verdicts() {
    // PARITY: scheduler_preflight.py:423-457, 464-511.
    let job = json!({"skills": ["s1"]});
    let reason = preflight_check_skills(&job, |name| {
        assert_eq!(name, "s1");
        Some(
            json!({"success": true, "setup_needed": true,
                   "missing_required_environment_variables": ["FOO"],
                   "missing_required_commands": ["bar"]})
            .to_string(),
        )
    })
    .expect("unready skill blocks");
    assert_eq!(
        reason,
        "attached skill 's1' is not ready: missing env FOO, command 'bar'. Provide the missing \
         prerequisites or detach the skill from this job."
    );
    assert_eq!(preflight_check_skills(&job, |_| Some("not json".to_owned())), None);
    assert_eq!(
        preflight_check_skills(&job, |_| Some(json!({"success": false}).to_string())),
        None
    );
    assert_eq!(
        preflight_check_skills(
            &json!({"skill": "legacy"}),
            |_| Some(json!({"success": true, "readiness_status": "setup_needed"}).to_string())
        ),
        Some("attached skill 'legacy' is not ready: missing required setup incomplete. Provide the \
              missing prerequisites or detach the skill from this job.".to_owned())
    );

    let job = json!({"id": "j1", "enabled_toolsets": ["m1", "m2", "m3"]});
    let enabled = HashSet::from(["m1".to_owned(), "m2".to_owned(), "m3".to_owned()]);
    let empty = HashSet::from(["m1".to_owned(), "m2".to_owned()]);
    let reconnecting = HashSet::from(["m2".to_owned()]);
    let reason = empty_requested_mcp_toolsets(&job, &enabled, &empty, &reconnecting)
        .expect("never-connected toolset blocks");
    assert!(reason.contains("MCP server(s) m1 named in this job's enabled_toolsets"));
    assert!(!reason.contains("m2"));
    assert!(reason.contains("clears by itself"));
}

// Tier 3 — orchestration.

#[test]
fn preflight_config_stops_at_first_block_and_fails_open_on_check_errors() {
    // PARITY: scheduler_preflight.py:537-556.
    assert_eq!(
        preflight_job_config(
            || Ok(Some("first".to_owned())),
            || -> CheckResult { panic!("later checks must not run") },
            || -> CheckResult { panic!("later checks must not run") },
        ),
        Some("first".to_owned())
    );
    assert_eq!(
        preflight_job_config(
            || Err(()),
            || Ok(Some("second".to_owned())),
            || -> CheckResult { panic!("later checks must not run") },
        ),
        Some("second".to_owned())
    );
    assert_eq!(
        preflight_job_config(|| Ok(None), || Ok(None), || Ok(None)),
        None
    );
}

#[test]
fn no_agent_delivery_dry_run_survives_both_failures() {
    // PARITY: scheduler_preflight.py:514-535.
    let dotenv_called = Cell::new(false);
    let dry_run_called = Cell::new(false);
    prepare_no_agent_delivery(
        "j1",
        || {
            dotenv_called.set(true);
            Err(())
        },
        || {
            dry_run_called.set(true);
            Ok(())
        },
    );
    assert!(dotenv_called.get());
    assert!(dry_run_called.get());
}

