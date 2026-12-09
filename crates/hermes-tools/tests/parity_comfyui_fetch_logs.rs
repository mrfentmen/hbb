//! Parity oracles for `optional-skills/creative/comfyui/scripts/fetch_logs.py`
//! @ a6d60ed (157 LOC).
//! Upstream ships no dedicated `fetch_logs` test; URL expectations are taken
//! from `optional-skills/creative/comfyui/tests/test_common.py` (cloud
//! detection, endpoint renames, `resolve_url`) and every other assertion is
//! derived line-by-line from `fetch_logs.py`: history/queue branching,
//! `extract_diagnostics` shaping, and `main` exit codes.

use std::collections::HashMap;

use hermes_tools::comfyui_fetch_logs::{
    build_cloud_aware_url, cloud_endpoint, exit_code_for_diag, extract_diagnostics,
    fetch_history_entry_with, fetch_queue_with, headers_for, is_cloud_host, missing_prompt_error,
    render_result, resolve_api_key_with, resolve_url, truncate_chars, HttpSnapshot, DEFAULT_LOCAL_HOST,
    ENV_API_KEY,
};
use serde_json::{json, Value};

fn snapshot(status: u16, body: &str) -> HttpSnapshot {
    HttpSnapshot {
        status,
        body: body.as_bytes().to_vec(),
    }
}

fn headers() -> HashMap<String, String> {
    HashMap::new()
}

// --- _common URL routing (test_common.py) ---

#[test]
fn cloud_host_exact_and_paths() {
    assert!(is_cloud_host("https://cloud.comfy.org"));
    assert!(is_cloud_host("https://cloud.comfy.org/foo/bar"));
}

#[test]
fn cloud_host_subdomain() {
    assert!(is_cloud_host("https://staging.cloud.comfy.org"));
    assert!(is_cloud_host("https://api.cloud.comfy.org"));
}

#[test]
fn local_hosts_are_not_cloud() {
    assert!(!is_cloud_host("http://127.0.0.1:8188"));
    assert!(!is_cloud_host("http://localhost:8188"));
    assert!(!is_cloud_host("http://my-server.local:8188"));
}

#[test]
fn host_without_scheme_defaults_to_http() {
    assert!(is_cloud_host("cloud.comfy.org"));
    assert!(!is_cloud_host("127.0.0.1:8188"));
}

#[test]
fn cloud_endpoint_renames() {
    assert_eq!(cloud_endpoint("/history"), "/history_v2");
    assert_eq!(cloud_endpoint("/history/abc-123"), "/history_v2/abc-123");
    assert_eq!(cloud_endpoint("/history_v2"), "/history_v2");
    assert_eq!(cloud_endpoint("/models"), "/experiment/models");
    assert_eq!(
        cloud_endpoint("/models/checkpoints"),
        "/experiment/models/checkpoints"
    );
    assert_eq!(cloud_endpoint("/models/loras"), "/experiment/models/loras");
    assert_eq!(cloud_endpoint("/prompt"), "/prompt");
    assert_eq!(cloud_endpoint("/queue"), "/queue");
}

#[test]
fn resolve_url_routing() {
    assert_eq!(
        resolve_url("http://127.0.0.1:8188", "/prompt", None),
        "http://127.0.0.1:8188/prompt"
    );
    assert_eq!(
        resolve_url("https://cloud.comfy.org", "/prompt", None),
        "https://cloud.comfy.org/api/prompt"
    );
    assert_eq!(
        resolve_url("https://cloud.comfy.org", "/history/abc", None),
        "https://cloud.comfy.org/api/history_v2/abc"
    );
    assert_eq!(
        resolve_url("https://cloud.comfy.org", "/models/loras", None),
        "https://cloud.comfy.org/api/experiment/models/loras"
    );
    assert_eq!(
        resolve_url("https://cloud.comfy.org", "/api/prompt", None),
        "https://cloud.comfy.org/api/prompt"
    );
    assert_eq!(
        resolve_url("http://127.0.0.1:8188/", "/prompt", None),
        "http://127.0.0.1:8188/prompt"
    );
}

#[test]
fn build_url_adds_leading_slash_without_double_api() {
    assert_eq!(
        build_cloud_aware_url("https://cloud.comfy.org", "prompt", Some(true)),
        "https://cloud.comfy.org/api/prompt"
    );
    assert_eq!(
        build_cloud_aware_url("https://cloud.comfy.org/", "/prompt", Some(true)),
        "https://cloud.comfy.org/api/prompt"
    );
}

// --- api key + small helpers ---

#[test]
fn api_key_prefers_explicit_and_strips() {
    assert_eq!(
        resolve_api_key_with(Some("  secret  "), Some("env")),
        Some("secret".to_string())
    );
    assert_eq!(
        resolve_api_key_with(Some("'quoted'"), None),
        Some("quoted".to_string())
    );
    assert_eq!(
        resolve_api_key_with(Some("\"quoted\""), None),
        Some("quoted".to_string())
    );
    assert_eq!(resolve_api_key_with(Some(""), Some("env")), Some("env".to_string()));
    assert_eq!(resolve_api_key_with(None, Some("env")), Some("env".to_string()));
    assert_eq!(resolve_api_key_with(None, None), None);
    assert_eq!(resolve_api_key_with(Some("   "), None), None);
    assert_eq!(resolve_api_key_with(Some("''"), None), None);
    assert_eq!(ENV_API_KEY, "COMFY_CLOUD_API_KEY");
    assert_eq!(DEFAULT_LOCAL_HOST, "http://127.0.0.1:8188");
}

#[test]
fn truncate_chars_cuts_at_500_codepoints() {
    let long = "é".repeat(600);
    assert_eq!(truncate_chars(&long, 500).chars().count(), 500);
    assert_eq!(truncate_chars("short", 500), "short");
}

#[test]
fn headers_carry_exact_key_name() {
    let h = headers_for(Some("k123"));
    assert_eq!(h.get("X-API-Key").map(String::as_str), Some("k123"));
    assert_eq!(missing_prompt_error(), "Error: prompt_id is required (or use --tail-queue)");
}

// --- extract_diagnostics ---

#[test]
fn diagnostics_pull_status_and_execution_log() {
    let entry = json!({
        "status": {
            "status_str": "success",
            "completed": true,
            "messages": [
                ["execution_start", {"prompt_id": "p1"}],
                "a raw line",
                ["short"],
            ],
        },
    });
    let diag = extract_diagnostics(&entry);
    assert_eq!(diag["status_str"], json!("success"));
    assert_eq!(diag["completed"], json!(true));
    assert_eq!(
        diag["execution_log"],
        json!([
            {"type": "execution_start", "data": {"prompt_id": "p1"}},
            "a raw line",
            ["short"],
        ])
    );
    assert!(diag.get("errors").is_none());
}

#[test]
fn diagnostics_collect_execution_errors() {
    let entry = json!({
        "status": {
            "status_str": "error",
            "completed": true,
            "messages": [
                ["execution_error", {"node_id": "7", "exception_message": "boom"}],
                ["executing", {"node": "7"}],
            ],
        },
    });
    let diag = extract_diagnostics(&entry);
    assert_eq!(
        diag["errors"],
        json!([{"node_id": "7", "exception_message": "boom"}])
    );
    assert_eq!(exit_code_for_diag(&diag), 1);
}

#[test]
fn diagnostics_count_output_files() {
    let entry = json!({
        "status": {"status_str": "success", "completed": true, "messages": []},
        "outputs": {
            "9": {"images": [{"filename": "a.png"}], "gifs": []},
            "10": "not-a-dict",
            "11": {"images": [{"filename": "b.png"}, {"filename": "c.png"}]},
        },
    });
    let diag = extract_diagnostics(&entry);
    let mut ids: Vec<String> = diag["output_node_ids"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_string())
        .collect();
    ids.sort();
    assert_eq!(ids, vec!["10", "11", "9"]);
    assert_eq!(diag["output_count"], json!(3));
}

#[test]
fn diagnostics_non_dict_outputs_yield_empty_census() {
    let entry = json!({
        "status": {"status_str": "success", "completed": false, "messages": []},
        "outputs": ["x"],
    });
    let diag = extract_diagnostics(&entry);
    assert_eq!(diag["output_node_ids"], json!([]));
    assert_eq!(diag["output_count"], json!(0));
}

#[test]
fn diagnostics_missing_status_uses_nulls() {
    let diag = extract_diagnostics(&json!({}));
    assert_eq!(diag["status_str"], Value::Null);
    assert_eq!(diag["completed"], Value::Null);
    assert_eq!(diag["execution_log"], json!([]));
    assert_eq!(exit_code_for_diag(&diag), 0);
}

// --- fetch_history_entry branches ---

#[test]
fn local_history_hit_returns_history_source() {
    let res = fetch_history_entry_with(
        "http://127.0.0.1:8188",
        &headers(),
        "p1",
        false,
        |url, _| {
            assert!(url.ends_with("/history/p1"));
            assert!(!url.contains("/api/"));
            Ok(snapshot(200, r#"{"p1": {"status": {"status_str": "success"}}}"#))
        },
    )
    .unwrap();
    assert_eq!(res["ok"], json!(true));
    assert_eq!(res["source"], json!("/history"));
    assert_eq!(res["entry"]["status"]["status_str"], json!("success"));
}

#[test]
fn local_history_non_200_reports_status_and_body_prefix() {
    let body = "x".repeat(600);
    let res = fetch_history_entry_with(
        "http://127.0.0.1:8188",
        &headers(),
        "p1",
        false,
        |_, _| Ok(snapshot(404, &body)),
    )
    .unwrap();
    assert_eq!(res["ok"], json!(false));
    assert_eq!(res["http_status"], json!(404));
    assert_eq!(res["body"].as_str().unwrap().chars().count(), 500);
}

#[test]
fn local_history_non_json_reports_reason() {
    let res = fetch_history_entry_with(
        "http://127.0.0.1:8188",
        &headers(),
        "p1",
        false,
        |_, _| Ok(snapshot(200, "not json")),
    )
    .unwrap();
    assert_eq!(res, json!({"ok": false, "reason": "non-JSON response"}));
}

#[test]
fn local_history_missing_prompt_lists_first_five_keys() {
    let res = fetch_history_entry_with(
        "http://127.0.0.1:8188",
        &headers(),
        "missing",
        false,
        |_, _| {
            Ok(snapshot(
                200,
                r#"{"a":{},"b":{},"c":{},"d":{},"e":{},"f":{},"g":{}}"#,
            ))
        },
    )
    .unwrap();
    assert_eq!(res["ok"], json!(false));
    assert_eq!(res["reason"], json!("prompt_id not found in history"));
    assert_eq!(res["history_keys"], json!(["a", "b", "c", "d", "e"]));
}

#[test]
fn transport_errors_propagate_instead_of_fake_success() {
    let err = fetch_history_entry_with(
        "http://127.0.0.1:8188",
        &headers(),
        "p1",
        false,
        |_, _| Err("connection failed".to_string()),
    )
    .unwrap_err();
    assert_eq!(err, "connection failed");
}

#[test]
fn cloud_prefers_jobs_then_falls_back_to_history_v2() {
    let res = fetch_history_entry_with(
        "https://cloud.comfy.org",
        &headers(),
        "p9",
        true,
        |url, _| {
            if url.contains("/api/jobs/") {
                return Ok(snapshot(200, r#"{"outputs": {}}"#));
            }
            panic!("should not hit history when jobs succeeds: {url}");
        },
    )
    .unwrap();
    assert_eq!(res["source"], json!("/api/jobs"));

    let res = fetch_history_entry_with(
        "https://cloud.comfy.org",
        &headers(),
        "p9",
        true,
        |url, _| {
            if url.contains("/api/jobs/") {
                return Ok(snapshot(200, "not json"));
            }
            assert!(url.contains("/api/history_v2/p9"));
            Ok(snapshot(200, r#"{"status": {"status_str": "success"}}"#))
        },
    )
    .unwrap();
    assert_eq!(res["source"], json!("/api/history_v2"));
}

#[test]
fn cloud_history_miss_reports_second_response() {
    let res = fetch_history_entry_with(
        "https://cloud.comfy.org",
        &headers(),
        "p9",
        true,
        |url, _| {
            if url.contains("/api/jobs/") {
                return Ok(snapshot(404, "nope"));
            }
            Ok(snapshot(500, "bad"))
        },
    )
    .unwrap();
    assert_eq!(res["ok"], json!(false));
    assert_eq!(res["http_status"], json!(500));
    assert_eq!(res["body"], json!("bad"));
}

// --- fetch_queue ---

#[test]
fn queue_returns_json_data() {
    let res = fetch_queue_with("http://127.0.0.1:8188", &headers(), |url, _| {
        assert!(url.ends_with("/queue"));
        Ok(snapshot(200, r#"{"queue_running": [], "queue_pending": []}"#))
    })
    .unwrap();
    assert_eq!(res["http_status"], json!(200));
    assert_eq!(res["data"], json!({"queue_running": [], "queue_pending": []}));
}

#[test]
fn queue_non_json_falls_back_to_raw_prefix() {
    let res = fetch_queue_with("http://127.0.0.1:8188", &headers(), |_, _| {
        Ok(snapshot(200, "oops"))
    })
    .unwrap();
    assert_eq!(res["data"], json!({"raw": "oops"}));
}

// --- main result shaping ---

#[test]
fn failed_fetch_stays_failed_with_exit_1() {
    let res = json!({"ok": false, "http_status": 404, "body": "x"});
    let (out, code) = render_result(&res, "p1", false);
    assert_eq!(out, res);
    assert_eq!(code, 1);
}

#[test]
fn raw_mode_returns_entry_unmodified_with_exit_0() {
    let res = json!({"ok": true, "entry": {"a": 1}, "source": "/history"});
    let (out, code) = render_result(&res, "p1", true);
    assert_eq!(out, res);
    assert_eq!(code, 0);
}

#[test]
fn digest_mode_adds_source_and_prompt_id() {
    let res = json!({
        "ok": true,
        "source": "/history",
        "entry": {"status": {"status_str": "success", "completed": true, "messages": []}},
    });
    let (out, code) = render_result(&res, "p1", false);
    assert_eq!(out["source"], json!("/history"));
    assert_eq!(out["prompt_id"], json!("p1"));
    assert_eq!(out["status_str"], json!("success"));
    assert_eq!(code, 0);

    let err_res = json!({
        "ok": true,
        "source": "/history",
        "entry": {"status": {"status_str": "error", "completed": true, "messages": []}},
    });
    let (_, code) = render_result(&err_res, "p1", false);
    assert_eq!(code, 1);
}
