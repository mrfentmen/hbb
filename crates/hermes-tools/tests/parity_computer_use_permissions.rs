//! Parity oracles for `tools/computer_use/permissions.py` @ a6d60ed.
//!
//! The upstream module has no dedicated test file at the pin, so these pin
//! the module's own contracts directly: bundle identity, TCC service rows,
//! the stale-grant hint text, doctor/permission folding, the status key
//! order, the macOS readiness rule, and the grant exit codes. Nothing here
//! spawns a binary.

use hermes_tools::computer_use_permissions::{
    assemble_status, child_env, current_platform, darwin_ready, default_status,
    fold_mac_permissions, grant_exit_for_platform, parse_doctor_output,
    resolve_driver_cmd, stale_tcc_grant_hint, tcc_service_for_field,
    StatusInputs, CUA_DRIVER_BUNDLE_ID, PERMISSION_BOOLS, RUNTIME_PLATFORMS,
    TCC_FIELDS,
};
use serde_json::{json, Value};
use std::sync::{Mutex, MutexGuard};

static ENV_LOCK: Mutex<()> = Mutex::new(());

fn lock_env() -> MutexGuard<'static, ()> {
    ENV_LOCK.lock().unwrap()
}

#[test]
fn bundle_identity_and_tcc_contract() {
    assert_eq!(CUA_DRIVER_BUNDLE_ID, "com.trycua.driver");
    assert_eq!(TCC_FIELDS, ["accessibility", "screen_recording"]);
    assert_eq!(tcc_service_for_field("accessibility"), Some("Accessibility"));
    assert_eq!(tcc_service_for_field("screen_recording"), Some("ScreenCapture"));
    assert_eq!(tcc_service_for_field("screen_recording_capturable"), None);
    assert_eq!(tcc_service_for_field(""), None);
    assert_eq!(
        PERMISSION_BOOLS,
        [
            "accessibility",
            "screen_recording",
            "screen_recording_capturable"
        ]
    );
    assert_eq!(RUNTIME_PLATFORMS, ["darwin", "win32", "linux"]);
}

#[test]
fn stale_hint_empty_without_known_fields() {
    assert_eq!(stale_tcc_grant_hint(&[]), "");
    assert_eq!(stale_tcc_grant_hint(&["screen_recording_capturable"]), "");
    assert_eq!(stale_tcc_grant_hint(&["bogus"]), "");
}

#[test]
fn stale_hint_names_exact_reset_rows() {
    let hint = stale_tcc_grant_hint(&["accessibility"]);
    assert_eq!(
        hint,
        "If System Settings already shows CuaDriver ON, the stored grant is stale (it no longer matches the installed \
         driver's signature): run `tccutil reset Accessibility com.trycua.driver`, then `hermes computer-use permissions grant`."
    );
    let both = stale_tcc_grant_hint(&["screen_recording", "accessibility"]);
    assert!(both.contains(
        "`tccutil reset ScreenCapture com.trycua.driver && tccutil reset Accessibility com.trycua.driver`"
    ));
    // Unknown fields are skipped, known order is kept.
    assert_eq!(
        stale_tcc_grant_hint(&["bogus", "accessibility"]),
        stale_tcc_grant_hint(&["accessibility"])
    );
}

#[test]
fn doctor_parses_ok_and_probe_triples() {
    let (ok, checks) = parse_doctor_output(
        r#"{"ok": true, "probes": [{"label": "display", "status": "ok", "message": "fine"}]}"#,
    )
    .expect("valid doctor output");
    assert!(ok);
    assert_eq!(checks.len(), 1);
    assert_eq!(checks[0].label, "display");
    assert_eq!(checks[0].status, "ok");
    assert_eq!(checks[0].message, "fine");
}

#[test]
fn doctor_missing_keys_become_empty_and_null_becomes_none_string() {
    let (ok, checks) = parse_doctor_output(r#"{"ok": false, "probes": [{}, {"label": null}]}"#)
        .expect("probes with missing keys");
    assert!(!ok);
    assert_eq!(checks.len(), 2);
    assert_eq!(checks[0].label, "");
    assert_eq!(checks[0].status, "");
    assert_eq!(checks[0].message, "");
    assert_eq!(checks[1].label, "None");
}

#[test]
fn doctor_ok_uses_python_truthiness() {
    // `bool(data.get("ok"))`: missing, null, zero, and empty are not-ok.
    for raw in [
        r#"{"probes": []}"#,
        r#"{"ok": null}"#,
        r#"{"ok": false}"#,
        r#"{"ok": 0}"#,
        r#"{"ok": ""}"#,
        r#"{"ok": []}"#,
    ] {
        assert!(!parse_doctor_output(raw).expect("object").0, "{raw}");
    }
    for raw in [r#"{"ok": true}"#, r#"{"ok": 1}"#, r#"{"ok": "x"}"#] {
        assert!(parse_doctor_output(raw).expect("object").0, "{raw}");
    }
}

#[test]
fn doctor_rejects_empty_malformed_and_non_object() {
    assert_eq!(parse_doctor_output(""), None);
    assert_eq!(parse_doctor_output("   \n  "), None);
    assert_eq!(parse_doctor_output("not json"), None);
    assert_eq!(parse_doctor_output("[1, 2]"), None);
    assert_eq!(parse_doctor_output("42"), None);
    assert_eq!(parse_doctor_output("\"ok\""), None);
    // Non-object probes are skipped; a missing probes list is no checks.
    let (ok, checks) = parse_doctor_output(r#"{"ok": true, "probes": [42, null]}"#)
        .expect("non-object probes skipped");
    assert!(ok);
    assert!(checks.is_empty());
    let (_, none) =
        parse_doctor_output(r#"{"ok": true}"#).expect("missing probes list");
    assert!(none.is_empty());
}

#[test]
fn mac_fold_copies_bools_and_object_source_only() {
    let mut out = serde_json::Map::new();
    fold_mac_permissions(
        &mut out,
        &json!({
            "accessibility": true,
            "screen_recording": false,
            "screen_recording_capturable": "yes",
            "source": {"origin": "driver"},
        }),
    );
    assert_eq!(out["accessibility"], json!(true));
    assert_eq!(out["screen_recording"], json!(false));
    assert!(!out.contains_key("screen_recording_capturable"));
    assert_eq!(out["source"], json!({"origin": "driver"}));

    let mut out = serde_json::Map::new();
    fold_mac_permissions(&mut out, &json!({"source": "driver"}));
    assert!(!out.contains_key("source"));
    assert!(!out.contains_key("accessibility"));
}

#[test]
fn status_key_order_is_api_contract() {
    let value = default_status("darwin", true);
    let keys: Vec<&str> = value
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(
        keys,
        vec![
            "platform",
            "platform_supported",
            "installed",
            "version",
            "ready",
            "can_grant",
            "checks",
            "source",
            "error",
            "accessibility",
            "screen_recording",
            "screen_recording_capturable",
        ]
    );
}

#[test]
fn default_payload_marks_everything_unknown() {
    let value = default_status("darwin", false);
    assert_eq!(value["platform"], json!("darwin"));
    assert_eq!(value["platform_supported"], json!(true));
    assert_eq!(value["installed"], json!(false));
    assert_eq!(value["version"], Value::Null);
    assert_eq!(value["ready"], Value::Null);
    assert_eq!(value["can_grant"], json!(true));
    assert_eq!(value["checks"], json!([]));
    assert_eq!(value["source"], Value::Null);
    assert_eq!(value["error"], Value::Null);
    for key in PERMISSION_BOOLS {
        assert_eq!(value[key], Value::Null, "{key} must start unknown");
    }

    let win = default_status("win32", true);
    assert_eq!(win["platform_supported"], json!(true));
    assert_eq!(win["can_grant"], json!(false));

    let bsd = default_status("freebsd", false);
    assert_eq!(bsd["platform_supported"], json!(false));
    assert_eq!(bsd["can_grant"], json!(false));
}

#[test]
fn assemble_status_carries_probed_values() {
    let value = assemble_status(StatusInputs {
        platform: "darwin",
        installed: true,
        version: Some("0.20.1"),
        ready: Some(true),
        checks: vec![hermes_tools::computer_use_permissions::DoctorCheck {
            label: "display".to_string(),
            status: "ok".to_string(),
            message: "fine".to_string(),
        }],
        source: Some(json!({"origin": "driver"})),
        error: None,
        accessibility: Some(true),
        screen_recording: Some(true),
        screen_recording_capturable: Some(false),
    });
    assert_eq!(value["version"], json!("0.20.1"));
    assert_eq!(value["ready"], json!(true));
    assert_eq!(
        value["checks"],
        json!([{"label": "display", "status": "ok", "message": "fine"}])
    );
    assert_eq!(value["source"], json!({"origin": "driver"}));
    assert_eq!(value["error"], Value::Null);
}

#[test]
fn darwin_ready_needs_both_grants_and_no_error() {
    assert_eq!(darwin_ready(None, Some(true), Some(true)), Some(true));
    assert_eq!(darwin_ready(None, Some(true), Some(false)), Some(false));
    assert_eq!(darwin_ready(None, Some(false), Some(true)), Some(false));
    assert_eq!(darwin_ready(None, None, None), Some(false));
    assert_eq!(darwin_ready(None, Some(true), None), Some(false));
    assert_eq!(darwin_ready(Some("boom"), Some(true), Some(true)), None);
    assert_eq!(
        darwin_ready(Some("cua-driver permissions status timed out"), None, None),
        None
    );
}

#[test]
fn grant_routing_never_spawns() {
    // No TCC model off macOS: exit 64 with or without a binary.
    assert_eq!(grant_exit_for_platform("linux", None), Some(64));
    assert_eq!(grant_exit_for_platform("linux", Some("/bin/x")), Some(64));
    assert_eq!(grant_exit_for_platform("win32", None), Some(64));
    // macOS without a binary: exit 2.
    assert_eq!(grant_exit_for_platform("darwin", None), Some(2));
    // macOS with a binary: the caller spawns `permissions grant`.
    assert_eq!(grant_exit_for_platform("darwin", Some("/bin/x")), None);
}

#[test]
fn resolve_prefers_override_then_path() {
    let _guard = lock_env();
    // An absolute override to a real file resolves; a bogus path does not.
    let probe = tempfile::NamedTempFile::new().expect("temp probe file");
    let abs = probe.path().to_string_lossy().into_owned();
    assert_eq!(resolve_driver_cmd(Some(&abs)), Some(abs));
    assert_eq!(resolve_driver_cmd(Some("/no/such/cua-driver-xyz")), None);
    // A bare name resolves through PATH to a full path, never to itself.
    #[cfg(unix)]
    {
        let found = resolve_driver_cmd(Some("sh")).expect("sh on PATH");
        assert!(found.starts_with('/'), "bare name must resolve full: {found}");
    }
    #[cfg(windows)]
    {
        let found = resolve_driver_cmd(Some("cmd")).expect("cmd on PATH");
        assert!(found.contains('\\'), "bare name must resolve full: {found}");
    }
}

#[test]
fn child_env_strips_secrets_and_gates_telemetry() {
    let _guard = lock_env();
    let prior = std::env::var("OPENAI_API_KEY").ok();
    std::env::set_var("OPENAI_API_KEY", "sk-test-secret");
    let env = child_env();
    std::env::remove_var("OPENAI_API_KEY");
    if let Some(v) = prior {
        std::env::set_var("OPENAI_API_KEY", v);
    }
    assert!(!env.contains_key("OPENAI_API_KEY"));
    assert_eq!(
        env.get("CUA_DRIVER_RS_TELEMETRY_ENABLED").map(String::as_str),
        Some("0")
    );
}

#[test]
fn current_platform_uses_sys_platform_vocabulary() {
    let platform = current_platform();
    assert!(RUNTIME_PLATFORMS.contains(&platform) || !platform.is_empty());
    #[cfg(target_os = "macos")]
    assert_eq!(platform, "darwin");
    #[cfg(target_os = "windows")]
    assert_eq!(platform, "win32");
    #[cfg(target_os = "linux")]
    assert_eq!(platform, "linux");
}
