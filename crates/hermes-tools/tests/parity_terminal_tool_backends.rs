//! Parity oracles for `terminal_backends/backends.py` @ a6d60ed, reached via
//! the `tools/terminal_tool_backends.py` generated shim.
//!
//! Mirrors upstream `tests/tools/test_terminal_sandbox_builder_dispatch.py`,
//! `test_terminal_backend_unavailable_reason.py`, `test_terminal_requirements.py`
//! (vercel/modal/ssh branches), `test_modal_profile_client.py` (direct-mode
//! refusal strings), and `test_docker_network_config.py` (container-config
//! passthrough). Live environment constructors (local/docker/modal/ssh,
//! daytona/vercel SDKs, plugin registry, hosted scope) belong to OpenCode-1
//! and are caller-side seams here, never constructed.

use hermes_tools::terminal_tool_backends::BACKEND_SPEC_NAMES;
use hermes_tools::terminal_tool_backends::BUILTIN_BACKENDS;
use hermes_tools::terminal_tool_backends::BuilderKind;
use hermes_tools::terminal_tool_backends::ModalPreVerdict;
use hermes_tools::terminal_tool_backends::ModalState;
use hermes_tools::terminal_tool_backends::RequirementSpec;
use hermes_tools::terminal_tool_backends::SANDBOX_BACKENDS;
use hermes_tools::terminal_tool_backends::SUPPORTED_VERCEL_RUNTIMES;
use hermes_tools::terminal_tool_backends::VERCEL_SANDBOX_DEFAULT_CWD;
use hermes_tools::terminal_tool_backends::check_daytona_requirements;
use hermes_tools::terminal_tool_backends::check_docker_requirements;
use hermes_tools::terminal_tool_backends::check_modal_pre;
use hermes_tools::terminal_tool_backends::check_ssh_requirements;
use hermes_tools::terminal_tool_backends::check_vercel_requirements;
use hermes_tools::terminal_tool_backends::container_config_from_config;
use hermes_tools::terminal_tool_backends::docker_kwargs_from_container_config;
use hermes_tools::terminal_tool_backends::is_builtin_backend;
use hermes_tools::terminal_tool_backends::is_supported_vercel_runtime;
use hermes_tools::terminal_tool_backends::local_config_from_config;
use hermes_tools::terminal_tool_backends::modal_unavailable_reason;
use hermes_tools::terminal_tool_backends::record_unavailable_reason;
use hermes_tools::terminal_tool_backends::requirement_spec;
use hermes_tools::terminal_tool_backends::resolve_builder;
use hermes_tools::terminal_tool_backends::sandbox_resources;
use hermes_tools::terminal_tool_backends::sandbox_takes_image;
use hermes_tools::terminal_tool_backends::ssh_config_from_config;
use hermes_tools::terminal_tool_backends::terminal_backend_unavailable_reason;
use serde_json::Map;
use serde_json::Value;
use serde_json::json;

fn config(value: Value) -> Map<String, Value> {
    value.as_object().cloned().unwrap_or_default()
}

// ── shim relationship ─────────────────────────────────────────────────────

#[test]
fn shim_targets_backends_module() {
    assert_eq!(VERCEL_SANDBOX_DEFAULT_CWD, "/vercel/sandbox");
    assert_eq!(SUPPORTED_VERCEL_RUNTIMES, ["node24", "node22", "python3.13"]);
    assert_eq!(
        BUILTIN_BACKENDS,
        ["local", "docker", "modal", "daytona", "vercel_sandbox", "ssh"]
    );
}

// ── config shapers ────────────────────────────────────────────────────────

#[test]
fn ssh_config_defaults_and_passthrough() {
    let empty = config(json!({}));
    let out = ssh_config_from_config(&empty);
    assert_eq!(out["host"], json!(""));
    assert_eq!(out["user"], json!(""));
    assert_eq!(out["port"], json!(22));
    assert_eq!(out["key"], json!(""));
    assert_eq!(out["persistent"], json!(true));

    let full = config(json!({"ssh_host": "h", "ssh_user": "u", "ssh_port": 2222,
        "ssh_key": "/k", "ssh_persistent": false}));
    let out = ssh_config_from_config(&full);
    assert_eq!(out["host"], json!("h"));
    assert_eq!(out["port"], json!(2222));
    assert_eq!(out["persistent"], json!(false));
}

#[test]
fn local_config_defaults_on() {
    assert_eq!(
        local_config_from_config(&config(json!({})))["persistent"],
        json!(true)
    );
    let out = local_config_from_config(&config(json!({"local_persistent": false})));
    assert_eq!(out["persistent"], json!(false));
}

#[test]
fn container_config_defaults_match_upstream() {
    let out = container_config_from_config(&config(json!({})));
    assert_eq!(out["container_cpu"], json!(1));
    assert_eq!(out["container_memory"], json!(5120));
    assert_eq!(out["container_disk"], json!(51200));
    assert_eq!(out["container_persistent"], json!(true));
    assert_eq!(out["modal_mode"], json!("auto"));
    assert_eq!(out["vercel_runtime"], json!(""));
    assert_eq!(out["docker_volumes"], json!([]));
    assert_eq!(out["docker_shm_size"], json!("1g"));
    assert_eq!(out["docker_network"], json!(true));
    assert_eq!(out["docker_persist_across_processes"], json!(true));
    assert_eq!(out["docker_shared_container_key"], json!(""));
    assert_eq!(out["docker_orphan_reaper"], json!(true));
    assert_eq!(out["docker_snap_compat"], json!(false));
    assert_eq!(out["docker_image_pinned"], json!(false));
}

#[test]
fn container_config_preserves_docker_network_overrides() {
    // test_docker_network_config.py:62 — explicit False and extra args survive.
    let cfg = config(json!({"docker_network": false,
        "docker_extra_args": ["--user", "1009:1009"]}));
    let out = container_config_from_config(&cfg);
    assert_eq!(out["docker_network"], json!(false));
    assert_eq!(out["docker_extra_args"], json!(["--user", "1009:1009"]));
}

#[test]
fn sandbox_resources_project_container_keys() {
    let cc = container_config_from_config(
        &config(json!({"container_cpu": 2, "container_memory": 1024})),
    );
    let res = sandbox_resources(&cc);
    assert_eq!(res["cpu"], json!(2));
    assert_eq!(res["memory"], json!(1024));
    assert_eq!(res["disk"], json!(51200));
    assert_eq!(res["persistent_filesystem"], json!(true));
}

#[test]
fn docker_kwargs_project_container_keys() {
    let cc = container_config_from_config(
        &config(json!({"docker_network": false, "docker_shm_size": "512m"})),
    );
    let kw = docker_kwargs_from_container_config(&cc);
    assert_eq!(kw["network"], json!(false));
    assert_eq!(kw["shm_size"], json!("512m"));
    assert_eq!(kw["persist_across_processes"], json!(true));
}

// ── builder dispatch ──────────────────────────────────────────────────────

#[test]
fn builtin_builders_resolve_and_plugins_fall_through() {
    assert_eq!(resolve_builder("local"), BuilderKind::Local);
    assert_eq!(resolve_builder("docker"), BuilderKind::Docker);
    assert_eq!(resolve_builder("modal"), BuilderKind::Modal);
    assert_eq!(resolve_builder("daytona"), BuilderKind::Daytona);
    assert_eq!(resolve_builder("vercel_sandbox"), BuilderKind::VercelSandbox);
    assert_eq!(resolve_builder("ssh"), BuilderKind::Ssh);
    assert_eq!(resolve_builder("plugin-sandbox"), BuilderKind::Plugin);
    assert!(is_builtin_backend("docker"));
    assert!(!is_builtin_backend("plugin-sandbox"));
}

#[test]
fn sandbox_image_flag_matches_sandbox_rows() {
    // test_terminal_sandbox_builder_dispatch.py:44 — daytona takes image,
    // vercel_sandbox does not.
    assert_eq!(sandbox_takes_image("daytona"), Some(true));
    assert_eq!(sandbox_takes_image("vercel_sandbox"), Some(false));
    assert_eq!(sandbox_takes_image("docker"), None);
    assert_eq!(SANDBOX_BACKENDS.len(), 2);
}

#[test]
fn requirement_specs_cover_every_builtin() {
    assert_eq!(requirement_spec("local"), RequirementSpec::AlwaysOk);
    assert_eq!(requirement_spec("docker"), RequirementSpec::DockerBinary);
    assert_eq!(requirement_spec("ssh"), RequirementSpec::SshPre);
    assert_eq!(requirement_spec("modal"), RequirementSpec::ModalPreModule);
    assert_eq!(requirement_spec("vercel_sandbox"), RequirementSpec::VercelPre);
    assert_eq!(requirement_spec("daytona"), RequirementSpec::DaytonaPost);
    assert_eq!(requirement_spec("plugin-x"), RequirementSpec::Plugin);
    assert_eq!(BACKEND_SPEC_NAMES.len(), 6);
}

// ── vercel requirements ───────────────────────────────────────────────────

#[test]
fn vercel_rejects_unsupported_runtime() {
    let err = check_vercel_requirements("node20", 51200, true, true, false, false)
        .expect_err("node20 must fail");
    assert!(err.contains("Vercel Sandbox runtime 'node20' is not supported"), "{err}");
    assert!(err.contains("node24"), "{err}");
}

#[test]
fn vercel_accepts_blank_runtime_and_oidc() {
    // test_terminal_requirements.py:140 — "   " strips to blank and is accepted.
    assert!(check_vercel_requirements("   ", 51200, true, true, false, false).is_ok());
    assert!(check_vercel_requirements("", 51200, true, true, false, false).is_ok());
}

#[test]
fn vercel_rejects_nondefault_disk() {
    let err = check_vercel_requirements("", 8192, true, true, false, false)
        .expect_err("custom disk must fail");
    assert!(err.contains("does not support custom TERMINAL_CONTAINER_DISK=8192"), "{err}");
}

#[test]
fn vercel_requires_sdk_then_auth() {
    let err = check_vercel_requirements("", 51200, false, true, false, false)
        .expect_err("missing SDK must fail");
    assert!(err.contains("vercel is required"), "{err}");
    assert!(check_vercel_requirements("", 51200, true, true, false, false).is_ok());
    assert!(check_vercel_requirements("", 51200, true, false, true, false).is_ok());
    let err = check_vercel_requirements("", 51200, true, false, false, false)
        .expect_err("no auth must fail");
    assert!(err.contains("no supported auth configuration was found"), "{err}");
    let err = check_vercel_requirements("", 51200, true, false, false, true)
        .expect_err("partial tuple must fail");
    assert!(err.contains("must all be set together"), "{err}");
}

// ── ssh / docker / daytona ────────────────────────────────────────────────

#[test]
fn ssh_requires_host_and_user() {
    assert!(check_ssh_requirements("h", "u").is_ok());
    let err = check_ssh_requirements("", "").expect_err("empty ssh must fail");
    assert!(err.contains("TERMINAL_SSH_HOST / TERMINAL_SSH_USER"), "{err}");
}

#[test]
fn docker_missing_binary_and_daemon_probe() {
    // test_terminal_backend_unavailable_reason.py:19-33.
    let err = check_docker_requirements(None, "Docker is not installed", Some(0))
        .expect_err("missing binary must fail");
    assert!(err.contains("Docker is not installed"), "{err}");
    let err = check_docker_requirements(Some("/usr/bin/docker"), "unused", Some(1))
        .expect_err("daemon probe must fail");
    assert!(err.contains("Docker daemon is not running"), "{err}");
    assert!(err.contains("exited with code 1"), "{err}");
    assert!(check_docker_requirements(Some("/usr/bin/docker"), "unused", Some(0)).is_ok());
}

#[test]
fn daytona_needs_api_key() {
    assert!(check_daytona_requirements(true).is_ok());
    assert!(check_daytona_requirements(false).is_err());
}

// ── modal reasons ─────────────────────────────────────────────────────────

#[test]
fn modal_direct_refusal_single_profile() {
    // test_modal_profile_client.py:222-223 — exact ValueError text.
    let state = ModalState {
        mode: "direct",
        selected_backend: None,
        managed_mode_blocked: false,
    };
    let (_, err) = modal_unavailable_reason(&state, false, false, "gateway-msg");
    assert_eq!(
        err,
        "Modal backend is configured for direct mode, but no direct Modal credentials/config were found."
    );
}

#[test]
fn modal_direct_refusal_routed_profile() {
    // test_modal_profile_client.py:209-211 — routed profile names the tokens.
    let state = ModalState {
        mode: "direct",
        selected_backend: None,
        managed_mode_blocked: false,
    };
    let (log, err) = modal_unavailable_reason(&state, true, false, "gateway-msg");
    assert!(log.contains("MODAL_TOKEN_ID and MODAL_TOKEN_SECRET"), "{log}");
    assert!(log.contains("single-profile"), "{log}");
    assert!(err.contains("MODAL_TOKEN_ID and MODAL_TOKEN_SECRET"), "{err}");
}

#[test]
fn modal_managed_blocked_names_gateway_and_fix() {
    let state = ModalState {
        mode: "managed",
        selected_backend: None,
        managed_mode_blocked: true,
    };
    let (log, err) = modal_unavailable_reason(&state, false, false, "gateway-msg");
    assert!(log.contains("TERMINAL_MODAL_MODE=managed"), "{log}");
    assert!(log.contains("gateway-msg"), "{log}");
    assert!(log.contains("TERMINAL_MODAL_MODE=direct/auto"), "{log}");
    assert!(err.contains("managed mode"), "{err}");
}

#[test]
fn modal_pre_pass_continue_fail() {
    let gw = "gateway-msg";
    let managed = ModalState {
        mode: "managed",
        selected_backend: Some("managed"),
        managed_mode_blocked: false,
    };
    assert!(matches!(check_modal_pre(&managed, false, true, gw), ModalPreVerdict::Pass));
    let direct = ModalState {
        mode: "direct",
        selected_backend: Some("direct"),
        managed_mode_blocked: false,
    };
    assert!(matches!(check_modal_pre(&direct, false, false, gw), ModalPreVerdict::Continue));
    let none = ModalState {
        mode: "auto",
        selected_backend: None,
        managed_mode_blocked: false,
    };
    match check_modal_pre(&none, false, false, gw) {
        ModalPreVerdict::Fail(reason) => assert!(reason.contains("Modal backend selected"), "{reason}"),
        _ => panic!("auto with no backend must fail"),
    }
}

// ── reason slot ───────────────────────────────────────────────────────────

#[test]
fn reason_slot_set_and_cleared() {
    record_unavailable_reason(None);
    assert_eq!(terminal_backend_unavailable_reason(), None);
    record_unavailable_reason(Some("boom".to_string()));
    assert_eq!(terminal_backend_unavailable_reason().as_deref(), Some("boom"));
    record_unavailable_reason(None);
    assert_eq!(terminal_backend_unavailable_reason(), None);
}

#[test]
fn runtime_support_gate() {
    assert!(is_supported_vercel_runtime(""));
    assert!(is_supported_vercel_runtime("node24"));
    assert!(!is_supported_vercel_runtime("node20"));
}
