//! Parity oracles for `scripts/observability/gateway_health_export_probe.py`
//! @ a6d60ed (92 LOC). Upstream has no unit test; the contract is the script
//! body: argparse defaults, the inline smoke config, the five
//! `write_runtime_status` calls, and the capture-log tail that requires
//! `/v1/traces`, `/v1/logs`, and `/v1/metrics`.

use hermes_tools::gateway_health_export_probe::{
    ensure_exporter_enabled, parse_capture_log, probe_status_sequence, run_probe_validation,
    sorted_unique_paths, validate_required_paths, ProbeArgs, ProbeError, SmokeExportConfig,
    DEFAULT_ENDPOINT, DEFAULT_WAIT_SECS, EXPORT_INTERVAL_SECS, LOGS_EXPORT_INTERVAL_SECS,
    PROBE_FATAL_MESSAGE, PROBE_WARNING_MESSAGE, REQUIRED_PATHS, SMOKE_DEPLOYMENT_ENV,
    SMOKE_SERVICE_NAME,
};

#[test]
fn argparse_defaults_match_upstream() {
    let args = ProbeArgs::with_defaults("/tmp/capture.jsonl");
    assert_eq!(args.endpoint, DEFAULT_ENDPOINT);
    assert_eq!(args.endpoint, "http://127.0.0.1:4318/v1/traces");
    assert_eq!(args.wait_secs, DEFAULT_WAIT_SECS);
    assert_eq!(args.wait_secs, 7.0);
    assert!(args.validate().is_ok());
}

#[test]
fn args_reject_missing_log_bad_endpoint_and_bad_wait() {
    assert_eq!(
        ProbeArgs::new(DEFAULT_ENDPOINT, "  ", 7.0).validate(),
        Err(ProbeError::MissingLogPath)
    );
    assert!(matches!(
        ProbeArgs::new("notaurl", "/tmp/x.jsonl", 7.0).validate(),
        Err(ProbeError::InvalidEndpoint(_))
    );
    assert!(matches!(
        ProbeArgs::new(DEFAULT_ENDPOINT, "/tmp/x.jsonl", -1.0).validate(),
        Err(ProbeError::InvalidWait(_))
    ));
}

#[test]
fn smoke_config_matches_inline_dict() {
    let cfg = SmokeExportConfig::smoke(DEFAULT_ENDPOINT);
    assert!(cfg.metrics_enabled);
    assert!(cfg.diagnostic_events_enabled);
    assert!(cfg.warning_error_events_enabled);
    assert_eq!(cfg.export_interval_secs, EXPORT_INTERVAL_SECS);
    assert_eq!(cfg.logs_export_interval_secs, LOGS_EXPORT_INTERVAL_SECS);
    assert_eq!(cfg.service_name, SMOKE_SERVICE_NAME);
    assert_eq!(cfg.deployment_env, SMOKE_DEPLOYMENT_ENV);
    assert_eq!(cfg.service_name, "hermes-gateway-smoke");
    assert_eq!(cfg.deployment_env, "local-smoke");
    assert!(cfg.otlp_enabled);
    assert!(cfg.is_enabled());
}

#[test]
fn disabled_exporter_reports_reason() {
    assert!(ensure_exporter_enabled(true, "enabled").is_ok());
    assert_eq!(
        ensure_exporter_enabled(false, "otlp_unavailable"),
        Err(ProbeError::ExporterDisabled("otlp_unavailable".to_string()))
    );
}

#[test]
fn status_sequence_has_five_calls_in_order() {
    let seq = probe_status_sequence();
    assert_eq!(seq.len(), 5);
    assert_eq!(seq[0].gateway_state.as_deref(), Some("starting"));
    assert_eq!(seq[0].active_agents, Some(0));
    assert_eq!(seq[1].gateway_state.as_deref(), Some("running"));
    assert_eq!(seq[1].active_agents, Some(2));
    assert_eq!(seq[2].platform.as_deref(), Some("slack"));
    assert_eq!(seq[2].platform_state.as_deref(), Some("running"));
    assert_eq!(seq[3].platform.as_deref(), Some("slack"));
    assert_eq!(seq[3].platform_state.as_deref(), Some("fatal"));
    assert_eq!(seq[3].error_code.as_deref(), Some("auth_failed"));
    assert_eq!(seq[3].error_message.as_deref(), Some(PROBE_FATAL_MESSAGE));
    assert_eq!(seq[4].gateway_state.as_deref(), Some("stopped"));
    assert_eq!(seq[4].active_agents, Some(0));
}

#[test]
fn probe_messages_carry_redacted_token_only() {
    assert!(PROBE_WARNING_MESSAGE.contains("***"));
    assert!(PROBE_FATAL_MESSAGE.contains("***"));
    assert!(PROBE_FATAL_MESSAGE.contains("Bearer *** rejected"));
}

#[test]
fn parse_skips_blanks_strips_bom_and_keeps_order() {
    let text = "\u{FEFF}\n{\"path\": \"/v1/traces\"}\n   \n{\"path\": \"/v1/logs\"}\n{\"path\": \"/v1/traces\"}\n";
    let records = parse_capture_log(text).expect("parse");
    assert_eq!(records.len(), 3);
    let paths = sorted_unique_paths(&records);
    assert_eq!(paths, vec!["/v1/logs".to_string(), "/v1/traces".to_string()]);
}

#[test]
fn parse_rejects_row_without_path() {
    let err = parse_capture_log("{\"nope\": 1}\n").expect_err("must fail");
    assert!(matches!(err, ProbeError::MalformedRow { line: 1, .. }));
    let err = parse_capture_log("not json\n").expect_err("must fail");
    assert!(matches!(err, ProbeError::MalformedRow { line: 1, .. }));
}

#[test]
fn validation_requires_traces_logs_metrics_in_order() {
    assert_eq!(
        validate_required_paths(&[]),
        Err(ProbeError::MissingPath("/v1/traces".to_string()))
    );
    assert_eq!(
        validate_required_paths(&["/v1/traces".to_string()]),
        Err(ProbeError::MissingPath("/v1/logs".to_string()))
    );
    assert_eq!(
        validate_required_paths(&["/v1/traces".to_string(), "/v1/logs".to_string()]),
        Err(ProbeError::MissingPath("/v1/metrics".to_string()))
    );
    let full: Vec<String> = REQUIRED_PATHS.iter().map(|s| s.to_string()).collect();
    assert!(validate_required_paths(&full).is_ok());
}

#[test]
fn full_validation_counts_rows_and_sorts_paths() {
    let text = "{\"path\": \"/v1/metrics\"}\n{\"path\": \"/v1/logs\"}\n{\"path\": \"/v1/traces\"}\n{\"path\": \"/v1/traces\"}\n";
    let summary = run_probe_validation("/tmp/hermes-otel-smoke", text).expect("valid");
    assert_eq!(summary.hermes_home, "/tmp/hermes-otel-smoke");
    assert_eq!(summary.requests, 4);
    assert_eq!(summary.paths, vec!["/v1/logs", "/v1/metrics", "/v1/traces"]);
    let json: serde_json::Value =
        serde_json::from_str(&summary.to_json()).expect("summary is JSON");
    assert_eq!(json["requests"], 4);
    assert_eq!(json["hermes_home"], "/tmp/hermes-otel-smoke");
}
