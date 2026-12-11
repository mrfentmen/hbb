//! Parity oracles for
//! `optional-skills/creative/comfyui/scripts/health_check.py` @ a6d60ed.
//!
//! Upstream ships no dedicated test; the contract below is the script's own
//! observable behavior: URL routing, CLI probing, server/checkpoint status
//! mapping, smoke workflow shape, verdict table, and exit codes.
//!
//! Evidence tier: unit. Command: cargo test -p hermes-tools --test parity_comfyui_health_check
//! (deferred to CI — agent execution disabled).

use std::collections::HashMap;

use hermes_tools::comfyui_health_check::{
    build_cloud_aware_url, build_report, checkpoint_status_from, checkpoint_status_with_fetch,
    cloud_endpoint, comfy_cli_status_with_which, decide_verdict, exit_code_for, expand_workflow_path,
    headers_for, is_api_format, is_cloud_host, parse_args, parse_model_list, read_workflow_file,
    resolve_api_key_with_env, resolve_url, resolve_url_for_cloud, server_status_from,
    server_status_with_fetch, smoke_test_with_hooks, smoke_workflow_template,
    smoke_workflow_with_checkpoint, truncate_preview, unwrap_workflow, CheckpointStatus,
    ComfyCliStatus, HealthCheckArgs, HttpOutcome, ServerStatus, SmokeResult, SubmitOutcome,
    Verdict, WorkflowCheck, DEFAULT_LOCAL_HOST,
};
use serde_json::json;

fn headers() -> HashMap<String, String> {
    HashMap::new()
}

fn ok_outcome(body: &str) -> HttpOutcome {
    HttpOutcome {
        status: 200,
        body: body.as_bytes().to_vec(),
    }
}

// ---------------------------------------------------------------------------
// Cloud routing
// ---------------------------------------------------------------------------

#[test]
fn cloud_host_detection_matches_common() {
    assert!(is_cloud_host("https://cloud.comfy.org"));
    assert!(is_cloud_host("https://foo.comfy.org"));
    assert!(is_cloud_host("foo.comfy.org"));
    assert!(is_cloud_host("https://foo.comfy.org:443"));
    assert!(is_cloud_host("https://CLOUD.COMFY.ORG"));
    assert!(!is_cloud_host("http://127.0.0.1:8188"));
    assert!(!is_cloud_host("http://localhost:8188"));
    assert!(!is_cloud_host("http://192.168.1.2:8188"));
}

#[test]
fn cloud_endpoint_renames_match_common() {
    assert_eq!(
        cloud_endpoint("/models/checkpoints"),
        "/experiment/models/checkpoints"
    );
    assert_eq!(cloud_endpoint("/models"), "/experiment/models");
    assert_eq!(cloud_endpoint("/history/abc"), "/history_v2/abc");
    assert_eq!(cloud_endpoint("/history_v2/abc"), "/history_v2/abc");
    assert_eq!(cloud_endpoint("/system_stats"), "/system_stats");
}

#[test]
fn cloud_aware_url_adds_api_prefix_only_for_cloud() {
    assert_eq!(
        build_cloud_aware_url("https://cloud.comfy.org/", "/system_stats", true),
        "https://cloud.comfy.org/api/system_stats"
    );
    assert_eq!(
        build_cloud_aware_url("https://cloud.comfy.org", "system_stats", true),
        "https://cloud.comfy.org/api/system_stats"
    );
    assert_eq!(
        build_cloud_aware_url("https://cloud.comfy.org", "/api/system_stats", true),
        "https://cloud.comfy.org/api/system_stats"
    );
    assert_eq!(
        build_cloud_aware_url("http://127.0.0.1:8188/", "/system_stats", false),
        "http://127.0.0.1:8188/system_stats"
    );
}

#[test]
fn resolve_url_matches_upstream_probes() {
    assert_eq!(
        resolve_url("http://127.0.0.1:8188", "/system_stats"),
        "http://127.0.0.1:8188/system_stats"
    );
    assert_eq!(
        resolve_url("http://127.0.0.1:8188", "/models/checkpoints"),
        "http://127.0.0.1:8188/models/checkpoints"
    );
    assert_eq!(
        resolve_url("https://cloud.comfy.org", "/system_stats"),
        "https://cloud.comfy.org/api/system_stats"
    );
    assert_eq!(
        resolve_url("https://cloud.comfy.org", "/models/checkpoints"),
        "https://cloud.comfy.org/api/experiment/models/checkpoints"
    );
    assert_eq!(
        resolve_url_for_cloud("http://h", "/models/clip", true),
        "http://h/api/experiment/models/clip"
    );
}

// ---------------------------------------------------------------------------
// API key + headers + model list + workflow format
// ---------------------------------------------------------------------------

#[test]
fn api_key_resolution_strips_quotes_and_whitespace() {
    assert_eq!(
        resolve_api_key_with_env(Some("  abc  "), None),
        Some("abc".to_string())
    );
    assert_eq!(
        resolve_api_key_with_env(Some("'abc'"), None),
        Some("abc".to_string())
    );
    assert_eq!(
        resolve_api_key_with_env(Some("\"abc\""), None),
        Some("abc".to_string())
    );
    assert_eq!(resolve_api_key_with_env(Some("   "), None), None);
    assert_eq!(resolve_api_key_with_env(Some("''"), None), None);
    assert_eq!(
        resolve_api_key_with_env(None, Some("ENVKEY")),
        Some("ENVKEY".to_string())
    );
    assert_eq!(resolve_api_key_with_env(None, None), None);
    assert_eq!(resolve_api_key_with_env(None, Some("")), None);
    // Explicit wins over env.
    assert_eq!(
        resolve_api_key_with_env(Some("FLAG"), Some("ENV")),
        Some("FLAG".to_string())
    );
}

#[test]
fn headers_carry_api_key_only_when_set() {
    assert!(headers_for(None).is_empty());
    let hdrs = headers_for(Some("K"));
    assert_eq!(hdrs.get("X-API-Key").map(String::as_str), Some("K"));
}

#[test]
fn model_list_parses_local_and_cloud_shapes() {
    let local = json!(["a.safetensors", "b.safetensors"]);
    let parsed = parse_model_list(&local);
    assert!(parsed.contains("a.safetensors"));
    assert!(parsed.contains("b.safetensors"));
    assert_eq!(parsed.len(), 2);

    let cloud = json!([
        {"name": "c.safetensors", "pathIndex": 0},
        {"filename": "d.safetensors"},
        {"path": "e.safetensors"},
        {"other": "ignored"},
        42
    ]);
    let parsed = parse_model_list(&cloud);
    assert!(parsed.contains("c.safetensors"));
    assert!(parsed.contains("d.safetensors"));
    assert!(parsed.contains("e.safetensors"));
    assert_eq!(parsed.len(), 3);

    assert!(parse_model_list(&json!({"not": "a list"})).is_empty());
    assert!(parse_model_list(&json!(null)).is_empty());
}

#[test]
fn workflow_format_detection_matches_common() {
    let api = json!({"3": {"class_type": "KSampler", "inputs": {}}});
    assert!(is_api_format(&api));
    assert!(unwrap_workflow(&api).unwrap() == api);

    let wrapped = json!({"prompt": {"3": {"class_type": "KSampler", "inputs": {}}}});
    assert!(!is_api_format(&wrapped));
    assert!(unwrap_workflow(&wrapped).unwrap() == api);

    let editor = json!({"nodes": [], "links": []});
    assert!(!is_api_format(&editor));
    let err = unwrap_workflow(&editor).unwrap_err();
    assert!(err.contains("editor format"));

    let bad = json!({"3": {"inputs": {}}});
    let err = unwrap_workflow(&bad).unwrap_err();
    assert!(err.contains("API format"));
}

#[test]
fn preview_truncates_to_200_chars() {
    let long = "x".repeat(500);
    assert_eq!(truncate_preview(&long).chars().count(), 200);
    assert_eq!(truncate_preview("short"), "short");
}

// ---------------------------------------------------------------------------
// comfy_cli_status
// ---------------------------------------------------------------------------

#[test]
fn cli_status_prefers_comfy_then_uvx_then_missing() {
    let found = comfy_cli_status_with_which(&|name| {
        if name == "comfy" {
            Some("/usr/local/bin/comfy".to_string())
        } else {
            None
        }
    });
    assert_eq!(
        found,
        ComfyCliStatus {
            available: true,
            method: Some("comfy".to_string()),
            path: Some("/usr/local/bin/comfy".to_string()),
            hint: None,
        }
    );

    let uvx = comfy_cli_status_with_which(&|name| {
        if name == "uvx" {
            Some("/usr/local/bin/uvx".to_string())
        } else {
            None
        }
    });
    assert!(uvx.available);
    assert_eq!(uvx.method.as_deref(), Some("uvx"));
    assert!(uvx.path.is_none());
    assert_eq!(
        uvx.hint.as_deref(),
        Some("Invoke as `uvx --from comfy-cli comfy ...`")
    );

    let missing = comfy_cli_status_with_which(&|_| None);
    assert!(!missing.available);
    assert_eq!(
        missing.hint.as_deref(),
        Some("Install with: pipx install comfy-cli (or `pip install comfy-cli`)")
    );
}

// ---------------------------------------------------------------------------
// server_status
// ---------------------------------------------------------------------------

#[test]
fn server_reachable_carries_stats() {
    let url = "http://127.0.0.1:8188/system_stats";
    let status = server_status_from(Ok(ok_outcome(r#"{"system": {"os": "linux"}}"#)), url);
    assert!(status.reachable);
    assert_eq!(status.url, url);
    assert_eq!(status.stats, Some(json!({"system": {"os": "linux"}})));
}

#[test]
fn server_reachable_with_invalid_json_gives_empty_stats() {
    let status = server_status_from(Ok(ok_outcome("not json")), "http://h/system_stats");
    assert!(status.reachable);
    assert_eq!(status.stats, Some(json!({})));
    // Upstream `r.json() or {}`: null / empty list fall back to {}.
    let status = server_status_from(Ok(ok_outcome("null")), "http://h/system_stats");
    assert_eq!(status.stats, Some(json!({})));
    let status = server_status_from(Ok(ok_outcome("[]")), "http://h/system_stats");
    assert_eq!(status.stats, Some(json!({})));
    // Non-empty non-object JSON is preserved like upstream.
    let status = server_status_from(Ok(ok_outcome("[1]")), "http://h/system_stats");
    assert_eq!(status.stats, Some(json!([1])));
}

#[test]
fn server_http_error_carries_status_and_preview() {
    let long = "e".repeat(500);
    let outcome = HttpOutcome {
        status: 500,
        body: long.as_bytes().to_vec(),
    };
    let status = server_status_from(Ok(outcome), "http://h/system_stats");
    assert!(!status.reachable);
    assert_eq!(status.http_status, Some(500));
    assert_eq!(status.body.as_ref().unwrap().chars().count(), 200);
}

#[test]
fn server_transport_error_carries_message() {
    let status = server_status_from(Err("connection refused".to_string()), "http://h/system_stats");
    assert!(!status.reachable);
    assert_eq!(status.error.as_deref(), Some("connection refused"));
}

#[test]
fn server_status_builds_cloud_url_for_fetch() {
    let seen = std::cell::RefCell::new(String::new());
    let status = server_status_with_fetch(
        "https://cloud.comfy.org",
        &headers(),
        &|url, _| {
            *seen.borrow_mut() = url.to_string();
            Ok(ok_outcome("{}"))
        },
    );
    assert!(status.reachable);
    assert_eq!(*seen.borrow(), "https://cloud.comfy.org/api/system_stats");
}

// ---------------------------------------------------------------------------
// checkpoint_status
// ---------------------------------------------------------------------------

#[test]
fn checkpoints_sort_and_cap_first_few() {
    let outcome = Ok(ok_outcome(
        r#"["z.safetensors", "a.safetensors", "m.safetensors", "b.safetensors", "c.safetensors", "d.safetensors"]"#,
    ));
    let status = checkpoint_status_from(outcome, "http://h/models/checkpoints");
    assert!(status.queryable);
    assert_eq!(status.count, Some(6));
    assert_eq!(
        status.first_few,
        vec![
            "a.safetensors".to_string(),
            "b.safetensors".to_string(),
            "c.safetensors".to_string(),
            "d.safetensors".to_string(),
            "m.safetensors".to_string(),
        ]
    );
}

#[test]
fn checkpoints_cloud_dicts_parse() {
    let outcome = Ok(ok_outcome(r#"[{"name": "b.safetensors"}, "a.safetensors"]"#));
    let status = checkpoint_status_from(outcome, "http://h/models/checkpoints");
    assert!(status.queryable);
    assert_eq!(status.count, Some(2));
    assert_eq!(
        status.first_few,
        vec!["a.safetensors".to_string(), "b.safetensors".to_string()]
    );
}

#[test]
fn checkpoints_http_error_and_transport_error() {
    let bad = HttpOutcome {
        status: 404,
        body: "missing".as_bytes().to_vec(),
    };
    let status = checkpoint_status_from(Ok(bad), "http://h/models/checkpoints");
    assert!(!status.queryable);
    assert_eq!(status.http_status, Some(404));
    assert_eq!(status.url.as_deref(), Some("http://h/models/checkpoints"));
    assert_eq!(status.body.as_deref(), Some("missing"));

    let status = checkpoint_status_from(Err("dns fail".to_string()), "http://h/x");
    assert!(!status.queryable);
    assert_eq!(status.error.as_deref(), Some("dns fail"));
    assert_eq!(status.count, None);
}

#[test]
fn checkpoints_invalid_json_stays_queryable_empty() {
    let status = checkpoint_status_from(Ok(ok_outcome("nope")), "http://h/models/checkpoints");
    assert!(status.queryable);
    assert_eq!(status.count, Some(0));
    assert!(status.first_few.is_empty());
}

#[test]
fn checkpoints_fetch_uses_cloud_rename() {
    let seen = std::cell::RefCell::new(String::new());
    let status = checkpoint_status_with_fetch(
        "https://cloud.comfy.org",
        &headers(),
        &|url, _| {
            *seen.borrow_mut() = url.to_string();
            Ok(ok_outcome("[]"))
        },
    );
    assert!(status.queryable);
    assert_eq!(
        *seen.borrow(),
        "https://cloud.comfy.org/api/experiment/models/checkpoints"
    );
}

// ---------------------------------------------------------------------------
// smoke workflow + smoke test
// ---------------------------------------------------------------------------

#[test]
fn smoke_template_matches_upstream_shape() {
    let wf = smoke_workflow_template();
    assert_eq!(
        wf.get("4")
            .and_then(|n| n.get("inputs"))
            .and_then(|i| i.get("ckpt_name"))
            .and_then(|v| v.as_str()),
        Some("REPLACE_ME")
    );
    let sampler = &wf["3"]["inputs"];
    assert_eq!(sampler["steps"], json!(1));
    assert_eq!(sampler["cfg"], json!(7.0));
    assert_eq!(sampler["sampler_name"], json!("euler"));
    assert_eq!(sampler["scheduler"], json!("normal"));
    assert_eq!(wf["5"]["inputs"]["width"], json!(256));
    assert_eq!(wf["5"]["inputs"]["height"], json!(256));
    assert_eq!(wf["6"]["inputs"]["text"], json!("test"));
    assert_eq!(wf["9"]["inputs"]["filename_prefix"], json!("smoke"));

    let filled = smoke_workflow_with_checkpoint("my.safetensors");
    assert_eq!(
        filled["4"]["inputs"]["ckpt_name"],
        json!("my.safetensors")
    );
    // Template keeps the placeholder.
    assert_eq!(wf["4"]["inputs"]["ckpt_name"], json!("REPLACE_ME"));
}

#[test]
fn smoke_without_checkpoint_does_not_run() {
    let wf = smoke_workflow_template();
    let result = smoke_test_with_hooks(None, &wf, &|_| panic!("must not submit"), &|_| panic!("must not cancel"));
    assert!(!result.ran);
    assert_eq!(result.reason.as_deref(), Some("no checkpoint available"));
    assert_eq!(result.submitted, None);
}

#[test]
fn smoke_http_error_is_not_submitted() {
    let wf = smoke_workflow_with_checkpoint("a.safetensors");
    let result = smoke_test_with_hooks(
        Some("a.safetensors"),
        &wf,
        &|_| SubmitOutcome::HttpError {
            status: 500,
            body: json!({"error": "busy"}),
        },
        &|_| panic!("must not cancel"),
    );
    assert!(result.ran);
    assert_eq!(result.submitted, Some(false));
    assert_eq!(result.http_status, Some(500));
    assert_eq!(result.body, Some(json!({"error": "busy"})));
}

#[test]
fn smoke_missing_prompt_id_is_not_submitted() {
    let wf = smoke_workflow_with_checkpoint("a.safetensors");
    let result = smoke_test_with_hooks(
        Some("a.safetensors"),
        &wf,
        &|_| SubmitOutcome::Rejected {
            response: json!({"weird": 1}),
        },
        &|_| panic!("must not cancel"),
    );
    assert!(result.ran);
    assert_eq!(result.submitted, Some(false));
    assert_eq!(result.response, Some(json!({"weird": 1})));
}

#[test]
fn smoke_accepted_cancels_and_notes() {
    let wf = smoke_workflow_with_checkpoint("a.safetensors");
    let result = smoke_test_with_hooks(
        Some("a.safetensors"),
        &wf,
        &|_| SubmitOutcome::Accepted {
            prompt_id: "pid-1".to_string(),
        },
        &|pid| {
            assert_eq!(pid, "pid-1");
            true
        },
    );
    assert!(result.ran);
    assert_eq!(result.submitted, Some(true));
    assert_eq!(result.prompt_id.as_deref(), Some("pid-1"));
    assert_eq!(result.cancelled_after_submit, Some(true));
    assert_eq!(
        result.note.as_deref(),
        Some("Submission accepted; cancelled to avoid running the full pipeline.")
    );
}

// ---------------------------------------------------------------------------
// verdict + exit codes + report
// ---------------------------------------------------------------------------

fn passing_server() -> ServerStatus {
    ServerStatus {
        reachable: true,
        url: "http://h/system_stats".to_string(),
        stats: Some(json!({})),
        http_status: None,
        body: None,
        error: None,
    }
}

fn failing_server() -> ServerStatus {
    ServerStatus {
        reachable: false,
        url: "http://h/system_stats".to_string(),
        stats: None,
        http_status: None,
        body: None,
        error: Some("down".to_string()),
    }
}

fn cli_ok() -> ComfyCliStatus {
    ComfyCliStatus {
        available: true,
        method: Some("comfy".to_string()),
        path: Some("/bin/comfy".to_string()),
        hint: None,
    }
}

fn cli_missing() -> ComfyCliStatus {
    ComfyCliStatus {
        available: false,
        method: None,
        path: None,
        hint: Some("Install with: pipx install comfy-cli (or `pip install comfy-cli`)".to_string()),
    }
}

#[test]
fn verdict_pass_when_everything_healthy() {
    let ckpts = CheckpointStatus {
        queryable: true,
        count: Some(2),
        first_few: vec!["a".to_string()],
        http_status: None,
        url: None,
        body: None,
        error: None,
    };
    let (verdict, reasons) = decide_verdict(
        &passing_server(),
        Some(&ckpts),
        &WorkflowCheck::Report {
            is_ready: true,
            node_check_skipped: false,
        },
        None,
        &cli_ok(),
    );
    assert_eq!(verdict, Verdict::Pass);
    assert!(reasons.is_empty());
}

#[test]
fn verdict_fail_when_server_down() {
    let (verdict, reasons) = decide_verdict(
        &failing_server(),
        None,
        &WorkflowCheck::Absent,
        None,
        &cli_ok(),
    );
    assert_eq!(verdict, Verdict::Fail);
    assert_eq!(reasons, vec!["server unreachable".to_string()]);
}

#[test]
fn verdict_warn_when_no_checkpoints() {
    let ckpts = CheckpointStatus {
        queryable: true,
        count: Some(0),
        first_few: Vec::new(),
        http_status: None,
        url: None,
        body: None,
        error: None,
    };
    let (verdict, reasons) = decide_verdict(
        &passing_server(),
        Some(&ckpts),
        &WorkflowCheck::Absent,
        None,
        &cli_ok(),
    );
    assert_eq!(verdict, Verdict::Warn);
    assert_eq!(reasons, vec!["no checkpoints installed".to_string()]);
}

#[test]
fn verdict_fail_for_workflow_error_and_missing_deps() {
    let (verdict, reasons) = decide_verdict(
        &passing_server(),
        None,
        &WorkflowCheck::Error("boom".to_string()),
        None,
        &cli_ok(),
    );
    assert_eq!(verdict, Verdict::Fail);
    assert_eq!(reasons, vec!["workflow check failed: boom".to_string()]);

    let (verdict, reasons) = decide_verdict(
        &passing_server(),
        None,
        &WorkflowCheck::Report {
            is_ready: false,
            node_check_skipped: false,
        },
        None,
        &cli_ok(),
    );
    assert_eq!(verdict, Verdict::Fail);
    assert_eq!(reasons, vec!["workflow has missing deps".to_string()]);
}

#[test]
fn verdict_keeps_node_skipped_as_reason_only() {
    let (verdict, reasons) = decide_verdict(
        &passing_server(),
        None,
        &WorkflowCheck::Report {
            is_ready: false,
            node_check_skipped: true,
        },
        None,
        &cli_ok(),
    );
    assert_eq!(verdict, Verdict::Pass);
    assert_eq!(
        reasons,
        vec!["node check skipped (cloud free tier)".to_string()]
    );
}

#[test]
fn verdict_fail_when_smoke_not_submitted() {
    let smoke = SmokeResult {
        ran: true,
        submitted: Some(false),
        prompt_id: None,
        cancelled_after_submit: None,
        http_status: Some(500),
        body: None,
        response: None,
        reason: None,
        note: None,
    };
    let (verdict, reasons) = decide_verdict(
        &passing_server(),
        None,
        &WorkflowCheck::Absent,
        Some(&smoke),
        &cli_ok(),
    );
    assert_eq!(verdict, Verdict::Fail);
    assert_eq!(reasons, vec!["smoke-test submission failed".to_string()]);
}

#[test]
fn verdict_warn_when_cli_missing_but_otherwise_pass() {
    let (verdict, reasons) = decide_verdict(
        &passing_server(),
        None,
        &WorkflowCheck::Absent,
        None,
        &cli_missing(),
    );
    assert_eq!(verdict, Verdict::Warn);
    assert_eq!(
        reasons,
        vec!["comfy-cli not on PATH (lifecycle commands won't work)".to_string()]
    );
}

#[test]
fn verdict_cli_missing_does_not_downgrade_fail() {
    let (verdict, reasons) = decide_verdict(
        &failing_server(),
        None,
        &WorkflowCheck::Absent,
        None,
        &cli_missing(),
    );
    assert_eq!(verdict, Verdict::Fail);
    assert!(reasons.contains(&"server unreachable".to_string()));
    assert!(reasons.contains(&"comfy-cli not on PATH (lifecycle commands won't work)".to_string()));
}

#[test]
fn exit_codes_match_main() {
    assert_eq!(exit_code_for(Verdict::Pass, false), 0);
    assert_eq!(exit_code_for(Verdict::Pass, true), 0);
    assert_eq!(exit_code_for(Verdict::Warn, false), 0);
    assert_eq!(exit_code_for(Verdict::Warn, true), 1);
    assert_eq!(exit_code_for(Verdict::Fail, false), 1);
    assert_eq!(exit_code_for(Verdict::Fail, true), 1);
}

#[test]
fn report_shape_matches_upstream_keys() {
    let server = passing_server();
    let cli = cli_ok();
    let report = build_report(
        "http://h",
        &cli,
        &server,
        None,
        &WorkflowCheck::Absent,
        None,
        Verdict::Pass,
        &[],
    );
    assert_eq!(report["verdict"], json!("pass"));
    assert_eq!(report["host"], json!("http://h"));
    assert_eq!(report["comfy_cli"]["available"], json!(true));
    assert_eq!(report["server"]["reachable"], json!(true));
    assert!(report["checkpoints"].is_null());
    assert!(report["workflow_check"].is_null());
    assert!(report["smoke_test"].is_null());
    assert_eq!(report["reasons"], json!([]));
}

// ---------------------------------------------------------------------------
// args + workflow file
// ---------------------------------------------------------------------------

#[test]
fn args_default_to_localhost() {
    let parsed = parse_args(&[]).expect("defaults");
    assert_eq!(
        parsed,
        HealthCheckArgs {
            host: DEFAULT_LOCAL_HOST.to_string(),
            api_key: None,
            workflow: None,
            smoke_test: false,
            strict: false,
        }
    );
}

#[test]
fn args_parse_all_flags() {
    let argv = vec![
        "--host".to_string(),
        "https://cloud.comfy.org".to_string(),
        "--api-key".to_string(),
        "K".to_string(),
        "--workflow".to_string(),
        "my.json".to_string(),
        "--smoke-test".to_string(),
        "--strict".to_string(),
    ];
    let parsed = parse_args(&argv).expect("parses");
    assert_eq!(parsed.host, "https://cloud.comfy.org");
    assert_eq!(parsed.api_key.as_deref(), Some("K"));
    assert_eq!(parsed.workflow.as_deref(), Some("my.json"));
    assert!(parsed.smoke_test);
    assert!(parsed.strict);

    let equals = parse_args(&["--host=https://x".to_string()]).expect("equals");
    assert_eq!(equals.host, "https://x");
    assert!(parse_args(&["--nope".to_string()]).is_err());
}

#[test]
fn workflow_file_missing_is_typed() {
    let err = read_workflow_file(std::path::Path::new("/definitely/not/here.json")).unwrap_err();
    assert_eq!(err, "workflow file not found");
}

#[test]
fn workflow_file_rejects_bad_json_and_editor_format() {
    let dir = tempfile::tempdir().expect("tempdir");
    let bad = dir.path().join("bad.json");
    std::fs::write(&bad, "{oops").expect("write");
    let err = read_workflow_file(&bad).unwrap_err();
    assert!(!err.is_empty());
    assert_ne!(err, "workflow file not found");
    assert!(!err.contains("editor format"));

    let editor = dir.path().join("editor.json");
    std::fs::write(&editor, r#"{"nodes": [], "links": []}"#).expect("write");
    let err = read_workflow_file(&editor).unwrap_err();
    assert!(err.contains("editor format"));

    let api = dir.path().join("api.json");
    std::fs::write(&api, r#"{"3": {"class_type": "KSampler", "inputs": {}}}"#).expect("write");
    let wf = read_workflow_file(&api).expect("api loads");
    assert!(is_api_format(&wf));
}

#[test]
fn workflow_path_expands_tilde() {
    let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".to_string());
    let expanded = expand_workflow_path("~/my.json");
    assert_eq!(
        expanded,
        std::path::PathBuf::from(format!("{home}/my.json"))
    );
    assert_eq!(
        expand_workflow_path("/abs/my.json"),
        std::path::PathBuf::from("/abs/my.json")
    );
}
