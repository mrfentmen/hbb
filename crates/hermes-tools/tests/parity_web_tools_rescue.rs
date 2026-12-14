//! Parity oracles for `tools/web_tools_rescue.py` @ a6d60ed (159 lines).
//! Upstream oracle: `tests/tools/test_web_keyless_rescue.py` @ a6d60ed —
//! eligibility, search-rescue annotation, statelessness (caller re-dispatches,
//! so the one-shot property is a caller loop over [`apply_search_rescue`]),
//! managed-fallback gating, and whole-batch extract rescue. The ring I/O
//! (`search_with_failover` / `extract_with_failover`) is caller-performed;
//! these tests drive the pure plan/fold with the same doubles the oracle uses.

use hermes_tools::web_tools_rescue::{
    apply_extract_rescue, apply_managed_fallback, apply_search_rescue, is_ring_vendor,
    keyless_rescue_enabled, plan_extract_rescue, policy_blocked_result, rescue_eligible,
    ring_key_var, should_attempt_managed_fallback, use_keyless_auto, KEYLESS_RING,
};
use serde_json::{json, Value};

fn entry(url: &str, error: &str) -> Value {
    if error.is_empty() {
        json!({"url": url, "title": "A", "content": "x", "raw_content": "x", "metadata": {}})
    } else {
        json!({"url": url, "title": "", "content": "", "error": error})
    }
}

#[test]
fn ring_key_vars_match_upstream() {
    // web_tools_rescue.py:14-17.
    assert_eq!(ring_key_var("exa"), Some("EXA_API_KEY"));
    assert_eq!(ring_key_var("parallel"), Some("PARALLEL_API_KEY"));
    assert_eq!(ring_key_var("firecrawl"), Some("FIRECRAWL_API_KEY"));
    assert_eq!(ring_key_var("keenable"), Some("KEENABLE_API_KEY"));
    assert_eq!(ring_key_var("searxng"), None);
    assert_eq!(ring_key_var(""), None);
    assert_eq!(KEYLESS_RING, ["exa", "parallel", "firecrawl", "keenable"]);
    for vendor in KEYLESS_RING {
        assert!(is_ring_vendor(vendor));
    }
    assert!(!is_ring_vendor("searxng"));
}

#[test]
fn keyed_ring_vendor_is_eligible() {
    // oracle TestEligibility::test_keyed_ring_vendor_is_eligible.
    assert!(rescue_eligible(Some("keenable"), true, Some(false)));
}

#[test]
fn keyless_mode_ring_vendor_not_eligible() {
    // oracle test_keyless_mode_ring_vendor_not_eligible: no key ⇒ walked ring.
    assert!(!rescue_eligible(Some("keenable"), true, Some(true)));
}

#[test]
fn non_ring_backend_is_eligible() {
    // oracle test_non_ring_backend_is_eligible.
    assert!(rescue_eligible(Some("searxng"), true, None));
}

#[test]
fn no_provider_is_not_eligible() {
    // _rescue_eligible: `provider is None` ⇒ False.
    assert!(!rescue_eligible(None, true, Some(false)));
}

#[test]
fn probe_failure_fails_closed() {
    // _rescue_eligible except path ⇒ False (never rescue on unknown state).
    assert!(!rescue_eligible(Some("keenable"), true, None));
}

#[test]
fn config_gate_disables() {
    // oracle test_config_gate_disables (keyless_rescue: false).
    assert!(!keyless_rescue_enabled(Some(false), Some(true)));
    assert!(!rescue_eligible(
        Some("keenable"),
        keyless_rescue_enabled(Some(false), Some(true)),
        Some(false)
    ));
}

#[test]
fn keyless_tier_off_disables() {
    // oracle test_keyless_fallback_off_disables; read failure also disables.
    assert!(!keyless_rescue_enabled(None, Some(false)));
    assert!(!keyless_rescue_enabled(None, None));
    assert!(keyless_rescue_enabled(None, Some(true)));
    assert!(keyless_rescue_enabled(Some(true), Some(true)));
    assert!(!rescue_eligible(
        Some("keenable"),
        keyless_rescue_enabled(None, Some(false)),
        Some(false)
    ));
}

#[test]
fn use_keyless_auto_needs_no_key_and_tier() {
    // plugins/web/keyless_mcp.py:136-142 auto branch.
    assert!(use_keyless_auto("", true));
    assert!(!use_keyless_auto("kn-real", true));
    assert!(!use_keyless_auto("", false));
}

#[test]
fn failure_result_rescued_and_annotated() {
    // oracle test_failure_result_rescued_and_annotated.
    let ring = json!({"success": true, "data": {"web": [{"url": "https://exa.example"}]}});
    let out = apply_search_rescue("keenable", "HTTP 500 upstream exploded", ring);
    assert_eq!(out["success"], true);
    assert_eq!(out["data"]["rescued_from"], "keenable");
    let backend_error = out["data"]["backend_error"].as_str().expect("backend_error");
    assert!(backend_error.contains("HTTP 500"), "{backend_error}");
    assert!(backend_error.to_lowercase().contains("next call"), "{backend_error}");
}

#[test]
fn raised_exception_rescued() {
    // oracle test_raised_exception_rescued ("connection reset by peer").
    let ring = json!({"success": true, "data": {}});
    let out = apply_search_rescue("keenable", "connection reset by peer", ring);
    assert_eq!(out["success"], true);
    assert!(out["data"]["backend_error"]
        .as_str()
        .unwrap()
        .contains("connection reset"));
}

#[test]
fn gateway_firecrawl_failure_rescued() {
    // oracle test_gateway_selected_firecrawl_failure_is_rescued.
    let ring = json!({"success": true, "data": {}});
    let out = apply_search_rescue("firecrawl", "HTTP 500", ring);
    assert_eq!(out["success"], true);
    assert_eq!(out["data"]["rescued_from"], "firecrawl");
}

#[test]
fn rescue_failure_keeps_original_error() {
    // oracle test_rescue_failure_keeps_original_error.
    let ring = json!({"success": false, "error": "all throttled"});
    let out = apply_search_rescue("keenable", "HTTP 500 upstream exploded", ring);
    assert_eq!(out["success"], false);
    let error = out["error"].as_str().expect("error");
    assert!(error.contains("HTTP 500 upstream exploded"), "{error}");
    assert!(error.contains("keyless rescue also failed"), "{error}");
}

#[test]
fn rescue_failure_without_original_names_search_failed() {
    // `original_error or "search failed"` arm.
    let ring = json!({"success": false, "error": "ring dead"});
    let out = apply_search_rescue("keenable", "", ring);
    assert!(out["error"].as_str().unwrap().starts_with("search failed"));
}

#[test]
fn search_backend_error_truncates_to_300_chars() {
    let long = "e".repeat(500);
    let ring = json!({"success": true, "data": {}});
    let out = apply_search_rescue("keenable", &long, ring);
    let backend_error = out["data"]["backend_error"].as_str().unwrap();
    assert!(backend_error.contains(&"e".repeat(300)));
    assert!(!backend_error.contains(&"e".repeat(301)));
}

#[test]
fn managed_fallback_gate_only_perplexity_without_key() {
    // _managed_search_fallback: perplexity + no key + managed + gateway ready.
    assert!(should_attempt_managed_fallback("perplexity", "", true, true));
    assert!(!should_attempt_managed_fallback("keenable", "", true, true));
    assert!(!should_attempt_managed_fallback("perplexity", "px-key", true, true));
    assert!(!should_attempt_managed_fallback("perplexity", "", false, true));
    assert!(!should_attempt_managed_fallback("perplexity", "", true, false));
}

#[test]
fn managed_fallback_success_annotated() {
    let fallback = json!({"success": true, "data": {}});
    let out = apply_managed_fallback("boom", fallback).expect("managed success");
    assert_eq!(out["data"]["fallback_from"], "managed_primary");
    let backend_error = out["data"]["backend_error"].as_str().unwrap();
    assert!(backend_error.contains("boom"));
    assert!(backend_error.to_lowercase().contains("next call"));
}

#[test]
fn managed_fallback_failure_returns_none() {
    let fallback = json!({"success": false, "error": "denied"});
    assert!(apply_managed_fallback("boom", fallback).is_none());
}

#[test]
fn policy_blocked_entries_never_rescued() {
    // _policy_blocked_result: flag or "blocked by website policy".
    assert!(policy_blocked_result(&json!({"blocked_by_policy": true})));
    assert!(policy_blocked_result(
        &json!({"error": "Blocked by website policy"})
    ));
    assert!(policy_blocked_result(
        &json!({"error": "BLOCKED BY WEBSITE POLICY: host denied"})
    ));
    assert!(!policy_blocked_result(&json!({"error": "HTTP 500"})));
    assert!(!policy_blocked_result(&json!({})));
}

#[test]
fn rescue_extract_annotates_results() {
    // oracle test_rescue_extract_annotates_results.
    let urls = vec!["https://a".to_string()];
    let failed = vec![entry("https://a", "HTTP 500")];
    let plan = plan_extract_rescue(&urls, &failed).expect("plan");
    assert_eq!(plan.rescue_urls, urls);
    assert_eq!(plan.original_error, "HTTP 500");
    let good = vec![
        json!({"url": "https://a", "title": "A", "content": "x", "raw_content": "x", "metadata": {"sourceURL": "https://a"}}),
    ];
    let out = apply_extract_rescue("keenable", failed, &plan, good);
    assert_eq!(out[0]["metadata"]["rescued_from"], "keenable");
    assert!(out[0]["metadata"]["backend_error"]
        .as_str()
        .unwrap()
        .contains("HTTP 500"));
}

#[test]
fn whole_batch_failure_rescued() {
    // oracle test_whole_batch_failure_rescued.
    let urls = vec!["https://a".to_string(), "https://b".to_string()];
    let failed = vec![entry("https://a", "HTTP 500"), entry("https://b", "HTTP 500")];
    let plan = plan_extract_rescue(&urls, &failed).expect("plan");
    assert_eq!(plan.rescue_indices, vec![0, 1]);
    let good = vec![entry("https://a", ""), entry("https://b", "")];
    let out = apply_extract_rescue("keenable", failed, &plan, good);
    assert!(out.iter().all(|r| r.get("error").is_none()));
}

#[test]
fn policy_only_batch_has_no_plan() {
    // `if not rescue_idx: return results` — every failure intentional.
    let urls = vec!["https://a".to_string()];
    let blocked = vec![json!({"url": "https://a", "error": "blocked by website policy"})];
    assert!(plan_extract_rescue(&urls, &blocked).is_none());
}

#[test]
fn order_parity_mismatch_replaces_wholesale() {
    // Provider broke url/result parity: the ring list replaces the batch.
    let urls = vec!["https://a".to_string(), "https://b".to_string()];
    let short = vec![entry("https://a", "HTTP 500")];
    let plan = plan_extract_rescue(&urls, &short).expect("parity-break plan");
    assert!(!plan.parity);
    assert_eq!(plan.rescue_urls, urls);
    let ring = vec![entry("https://a", ""), entry("https://b", "")];
    let out = apply_extract_rescue("keenable", short, &plan, ring.clone());
    assert_eq!(out.len(), 2);
}

#[test]
fn rescue_failure_keeps_original_errors() {
    // oracle test_rescue_failure_keeps_original_errors.
    let urls = vec!["https://a".to_string(), "https://b".to_string()];
    let failed = vec![entry("https://a", "HTTP 500"), entry("https://b", "HTTP 500")];
    let plan = plan_extract_rescue(&urls, &failed).expect("plan");
    let still_bad = vec![entry("https://a", "ring dead"), entry("https://b", "ring dead")];
    let out = apply_extract_rescue("keenable", failed, &plan, still_bad);
    assert!(out.iter().all(|r| r["error"].as_str().unwrap().contains("HTTP 500")));
}

#[test]
fn partial_policy_batch_preserves_blocked_verbatim() {
    let urls = vec!["https://a".to_string(), "https://b".to_string()];
    let results = vec![
        entry("https://a", "HTTP 500"),
        json!({"url": "https://b", "error": "blocked by website policy"}),
    ];
    let plan = plan_extract_rescue(&urls, &results).expect("plan");
    assert_eq!(plan.rescue_indices, vec![0]);
    let ring = vec![entry("https://a", "")];
    let out = apply_extract_rescue("keenable", results, &plan, ring);
    assert!(out[0].get("error").is_none());
    assert_eq!(out[1]["error"], "blocked by website policy");
}
