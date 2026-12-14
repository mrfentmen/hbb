//! Parity oracles for tools/web_tools_extract.py @ a6d60ed.
//!
//! Upstream tests live alongside the module (mocking
//! `agent.web_search_registry`, `agent.redact`, `tools.web_tools`,
//! `tools.web_result_cache`, `tools.website_policy`,
//! `plugins.web._common`, and `tools.web_tools_rescue`); the Rust port
//! drives the same seams through the injected hooks documented in the
//! module: the provider snapshot, the disabled-plugin hook, and the
//! timeout-config loader, plus `tool_backend_helpers::set_load_config_for_test`
//! for the stored-selection (`selection_exists`) paths.
//!
//! Deferred (unported subsystems, async dispatch only): the vendor dispatch
//! itself, the disk cache, keyless rescue, and the website-policy/SSRF
//! re-gate — covered here through their pure decision cores
//! (`needs_final_url_gate`, `final_url_refusal_entry`, `cache_slot_for_fetch`,
//! `should_cache_fetch`, `fetch_gate_content`).

use std::collections::{HashMap, HashSet};

use hermes_tools::tool_backend_helpers::set_load_config_for_test;
use hermes_tools::web_tools_extract::{
    ExtractProviderInfo, ExtractResolution, PolicyBlock, backend_failed_whole_batch,
    cache_slot_for_fetch, disabled_plugin_error, extract_error_json, extract_timeout_seconds,
    fetch_gate_content, final_url_refusal_entry, invalid_item_error, merge_in_order,
    needs_final_url_gate, no_provider_error, percent_decode, resolve_extract_provider, result_entry,
    set_disabled_web_plugin_hook_for_test, set_extract_providers_for_test,
    set_extract_timeout_loader, should_cache_fetch, strict_selection_error, url_contains_secret,
    validate_extract_urls, web_extract_url, DEFAULT_EXTRACT_TIMEOUT_S, EXTRACT_BACKENDS_HINT,
    NO_RESULT_ERROR, SECRET_URL_REFUSAL,
};
use serde_json::{Value, json};

static TEST_SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn requested(urls: &[&str]) -> HashSet<String> {
    urls.iter().map(|u| u.to_string()).collect()
}

fn clear_hooks() {
    set_extract_providers_for_test(None);
    set_disabled_web_plugin_hook_for_test(None);
    set_extract_timeout_loader(None);
    set_load_config_for_test(None);
}

// ── web_extract_url ─────────────────────────────────────────────────────────

#[test]
fn extract_url_plain_string_passes_through_trimmed() {
    assert_eq!(
        web_extract_url(&json!("  https://example.com/a  ")),
        Some("https://example.com/a".to_string())
    );
}

#[test]
fn extract_url_unusable_shapes_are_none() {
    assert_eq!(web_extract_url(&json!("")), None);
    assert_eq!(web_extract_url(&json!("   ")), None);
    assert_eq!(web_extract_url(&Value::Null), None);
    assert_eq!(web_extract_url(&json!(42)), None);
    assert_eq!(web_extract_url(&json!(true)), None);
    assert_eq!(web_extract_url(&json!([])), None);
    assert_eq!(web_extract_url(&json!({})), None);
}

#[test]
fn extract_url_dict_prefers_url_then_href() {
    assert_eq!(
        web_extract_url(&json!({"url": "https://u.example", "href": "https://h.example"})),
        Some("https://u.example".to_string())
    );
    assert_eq!(
        web_extract_url(&json!({"href": "https://h.example"})),
        Some("https://h.example".to_string())
    );
    // Empty url falls through to href (upstream `or`).
    assert_eq!(
        web_extract_url(&json!({"url": "", "href": "https://h.example"})),
        Some("https://h.example".to_string())
    );
}

#[test]
fn extract_url_dict_non_string_is_none_without_href_fallthrough() {
    // Upstream: a truthy non-string `url` is kept, then fails isinstance.
    assert_eq!(web_extract_url(&json!({"url": 42})), None);
    assert_eq!(web_extract_url(&json!({"url": 42, "href": "https://h.example"})), None);
    assert_eq!(web_extract_url(&json!({"url": "   "})), None);
    assert_eq!(web_extract_url(&json!({"other": "https://h.example"})), None);
}

// ── error constructors ──────────────────────────────────────────────────────

#[test]
fn disabled_plugin_error_names_vendor_and_reenable() {
    let error = disabled_plugin_error("extract", "plugins/web");
    assert_eq!(
        error,
        "web.extract_backend is set to 'web', but its plugin ('plugins/web') is disabled \
in config. Re-enable it with `hermes plugins enable plugins/web` \
(or remove it from plugins.disabled)."
    );
}

#[test]
fn no_provider_error_prefers_disabled_plugin() {
    let _guard = TEST_SERIAL.lock().unwrap();
    set_disabled_web_plugin_hook_for_test(Some(|_: &str| Some("plugins/web".to_string())));
    let error = no_provider_error("extract", "fallback");
    assert!(error.contains("plugins/web"), "{error}");
    assert!(error.contains("hermes plugins enable"), "{error}");
    set_disabled_web_plugin_hook_for_test(None);
    assert_eq!(no_provider_error("extract", "fallback"), "fallback");
    clear_hooks();
}

#[test]
fn strict_selection_error_is_selection_error_shaped() {
    let _guard = TEST_SERIAL.lock().unwrap();
    clear_hooks();
    let error = strict_selection_error("extract", "bogus");
    assert!(error.contains("no registered web extract provider has that name"), "{error}");
    assert!(error.contains("hermes tools"), "{error}");
    clear_hooks();
}

#[test]
fn result_entry_and_envelopes() {
    let entry = result_entry("https://example.com", None);
    assert_eq!(entry["url"], json!("https://example.com"));
    assert_eq!(entry["title"], json!(""));
    assert_eq!(entry["content"], json!(""));
    assert!(entry["error"].is_null());
    let failed = result_entry("https://example.com", Some("boom"));
    assert_eq!(failed["error"], json!("boom"));
    let envelope: Value =
        serde_json::from_str(&extract_error_json("boom")).expect("valid json");
    assert_eq!(envelope, json!({"success": false, "error": "boom"}));
    assert_eq!(NO_RESULT_ERROR, "Extract backend returned no result for this URL");
    assert!(invalid_item_error(3).contains("index 3"));
}

// ── merge_in_order ──────────────────────────────────────────────────────────

#[test]
fn merge_in_order_rebuilds_total_list() {
    let mut fixed = HashMap::new();
    fixed.insert(0, result_entry("https://a.example", Some("policy")));
    let positions = vec![1usize, 2];
    let fetch = vec!["https://b.example".to_string(), "https://c.example".to_string()];
    let results = vec![
        result_entry("https://b.example", None),
        result_entry("https://c.example", None),
    ];
    let merged = merge_in_order(3, &fixed, &positions, &fetch, &results);
    assert_eq!(merged.len(), 3);
    assert_eq!(merged[0]["error"], json!("policy"));
    assert_eq!(merged[1]["url"], json!("https://b.example"));
    assert_eq!(merged[2]["url"], json!("https://c.example"));
}

#[test]
fn merge_in_order_short_provider_list_yields_no_result_entries() {
    let fixed = HashMap::new();
    let positions = vec![0usize, 1];
    let fetch = vec!["https://b.example".to_string(), "https://c.example".to_string()];
    let merged = merge_in_order(2, &fixed, &positions, &fetch, &[]);
    assert_eq!(merged[0]["error"], json!(NO_RESULT_ERROR));
    assert_eq!(merged[0]["url"], json!("https://b.example"));
    assert_eq!(merged[1]["error"], json!(NO_RESULT_ERROR));
    assert_eq!(merged[1]["url"], json!("https://c.example"));
}

// ── percent_decode ──────────────────────────────────────────────────────────

#[test]
fn percent_decode_unquotes_without_plus() {
    assert_eq!(percent_decode("a%20b+c%2Fd"), "a b+c/d");
    assert_eq!(percent_decode("ghp_%41414141414141414141"), "ghp_AAAAAAAAAAA");
    assert_eq!(percent_decode("100%"), "100%");
    assert_eq!(percent_decode("%zz"), "%zz");
    assert_eq!(percent_decode(""), "");
}

// ── secret gate ─────────────────────────────────────────────────────────────

#[test]
fn secret_gate_refuses_vendor_tokens() {
    assert!(url_contains_secret("https://example.com/?q=ghp_abcdefghij1234"));
    assert!(url_contains_secret("https://example.com/sk-abcdefghijklmnop"));
    assert!(url_contains_secret("https://example.com/?api_key=AKIAIOSFODNN7EXAMPLE"));
}

#[test]
fn secret_gate_refuses_key_value_assignments() {
    assert!(url_contains_secret("https://example.com/?OPENAI_API_KEY=abc123"));
    assert!(url_contains_secret("https://example.com/?openai_key=abc123"));
}

#[test]
fn secret_gate_allows_benign_urls() {
    assert!(!url_contains_secret("https://example.com/docs?page=2"));
    assert!(!url_contains_secret("https://example.com/search?q=token+economy+news"));
}

// ── validate_extract_urls ───────────────────────────────────────────────────

#[test]
fn validate_passes_normal_urls_with_positions() {
    let out = validate_extract_urls(&[
        json!("https://example.com/a"),
        json!({"url": "https://example.com/b"}),
    ]);
    assert_eq!(out.blocked_json, None);
    assert_eq!(out.normalized_urls.len(), 2);
    assert_eq!(out.normalized_indices, vec![0, 1]);
    assert!(out.invalid.is_empty());
}

#[test]
fn validate_collects_invalid_items_without_fetching() {
    let out = validate_extract_urls(&[json!("https://example.com/a"), json!(42)]);
    assert_eq!(out.blocked_json, None);
    assert_eq!(out.normalized_urls.len(), 1);
    assert_eq!(out.normalized_indices, vec![0]);
    assert_eq!(out.invalid.len(), 1);
    let entry = &out.invalid[&1];
    assert_eq!(entry["url"], json!(""));
    assert!(entry["error"].as_str().unwrap_or("").contains("index 1"), "{entry}");
}

#[test]
fn validate_refuses_whole_call_on_secret_url() {
    let out = validate_extract_urls(&[
        json!("https://example.com/a"),
        json!("https://example.com/?q=ghp_abcdefghij1234"),
    ]);
    let blocked = out.blocked_json.expect("must refuse");
    let envelope: Value = serde_json::from_str(&blocked).expect("valid json");
    assert_eq!(
        envelope,
        json!({"success": false, "error": SECRET_URL_REFUSAL})
    );
    assert!(out.normalized_urls.is_empty());
    assert!(out.invalid.is_empty());
}

#[test]
fn validate_refuses_percent_encoded_secret() {
    let out = validate_extract_urls(&[json!(
        "https://example.com/?q=ghp_%41414141414141414141"
    )]);
    assert!(out.blocked_json.is_some());
}

// ── provider resolution ─────────────────────────────────────────────────────

fn provider(name: &str, display: &str, supports_extract: bool) -> ExtractProviderInfo {
    ExtractProviderInfo {
        name: name.to_string(),
        display_name: display.to_string(),
        supports_extract,
    }
}

#[test]
fn resolve_named_extract_provider() {
    let _guard = TEST_SERIAL.lock().unwrap();
    clear_hooks();
    set_extract_providers_for_test(Some(vec![provider("firecrawl", "Firecrawl", true)]));
    assert_eq!(
        resolve_extract_provider("firecrawl"),
        ExtractResolution::Provider(provider("firecrawl", "Firecrawl", true))
    );
    clear_hooks();
}

#[test]
fn resolve_search_only_backend_is_typed_error() {
    let _guard = TEST_SERIAL.lock().unwrap();
    clear_hooks();
    set_extract_providers_for_test(Some(vec![provider("tavily-search", "Tavily", false)]));
    match resolve_extract_provider("tavily-search") {
        ExtractResolution::ErrorJson(envelope) => {
            let parsed: Value = serde_json::from_str(&envelope).expect("valid json");
            let error = parsed["error"].as_str().unwrap_or("");
            assert!(error.contains("search-only backend"), "{error}");
            assert!(error.contains(EXTRACT_BACKENDS_HINT), "{error}");
        }
        other => panic!("expected error json, got {other:?}"),
    }
    clear_hooks();
}

#[test]
fn resolve_unregistered_backend_with_selection_is_strict_error() {
    let _guard = TEST_SERIAL.lock().unwrap();
    clear_hooks();
    set_extract_providers_for_test(Some(vec![]));
    set_load_config_for_test(Some(json!({"web": {"backend": "bogus"}})));
    match resolve_extract_provider("bogus") {
        ExtractResolution::ErrorJson(envelope) => {
            let parsed: Value = serde_json::from_str(&envelope).expect("valid json");
            let error = parsed["error"].as_str().unwrap_or("");
            assert!(error.contains("no registered web extract provider has that name"), "{error}");
        }
        other => panic!("expected error json, got {other:?}"),
    }
    clear_hooks();
}

#[test]
fn resolve_falls_back_to_active_provider_without_selection() {
    let _guard = TEST_SERIAL.lock().unwrap();
    clear_hooks();
    set_extract_providers_for_test(Some(vec![provider("exa", "Exa", true)]));
    assert_eq!(
        resolve_extract_provider("unknown-backend"),
        ExtractResolution::Provider(provider("exa", "Exa", true))
    );
    clear_hooks();
}

#[test]
fn resolve_without_anything_is_no_provider_error() {
    let _guard = TEST_SERIAL.lock().unwrap();
    clear_hooks();
    set_extract_providers_for_test(Some(vec![]));
    match resolve_extract_provider("") {
        ExtractResolution::ErrorJson(envelope) => {
            let parsed: Value = serde_json::from_str(&envelope).expect("valid json");
            let error = parsed["error"].as_str().unwrap_or("");
            assert!(error.contains("No web extract provider configured"), "{error}");
            assert!(error.contains(EXTRACT_BACKENDS_HINT), "{error}");
        }
        other => panic!("expected error json, got {other:?}"),
    }
    clear_hooks();
}

// ── timeout ─────────────────────────────────────────────────────────────────

#[test]
fn timeout_defaults_without_loader() {
    let _guard = TEST_SERIAL.lock().unwrap();
    clear_hooks();
    assert_eq!(extract_timeout_seconds(), DEFAULT_EXTRACT_TIMEOUT_S);
    assert_eq!(DEFAULT_EXTRACT_TIMEOUT_S, 120.0);
    clear_hooks();
}

#[test]
fn timeout_coercion_matches_float_semantics() {
    let _guard = TEST_SERIAL.lock().unwrap();
    for (config, expected) in [
        (json!({"extract_timeout": 30}), 30.0),
        (json!({"extract_timeout": "45"}), 45.0),
        (json!({"extract_timeout": "  7.5  "}), 7.5),
        (json!({"extract_timeout": true}), 1.0),
        (json!({"extract_timeout": false}), 0.0),
        (json!({"extract_timeout": 0}), 0.0),
        (json!({"extract_timeout": -5}), -5.0),
    ] {
        set_extract_timeout_loader(None);
        // Route through a leaking static slot like the house pattern: the
        // production slot is a fn pointer, so each case installs a thunk.
        install_timeout_loader(config);
        assert_eq!(extract_timeout_seconds(), expected, "timeout coercion");
    }
    clear_hooks();
}

static TIMEOUT_VALUE: std::sync::Mutex<Option<Value>> = std::sync::Mutex::new(None);

fn timeout_thunk() -> Option<Value> {
    TIMEOUT_VALUE.lock().unwrap().clone()
}

fn install_timeout_loader(config: Value) {
    *TIMEOUT_VALUE.lock().unwrap() = Some(config);
    set_extract_timeout_loader(Some(timeout_thunk));
}

#[test]
fn timeout_invalid_values_fall_back_to_default() {
    let _guard = TEST_SERIAL.lock().unwrap();
    for config in [
        json!({"extract_timeout": "soon"}),
        json!({"extract_timeout": Value::Null}),
        json!({"extract_timeout": []}),
        json!({"extract_timeout": {}}),
        json!("not a dict"),
        json!({}),
    ] {
        install_timeout_loader(config);
        assert_eq!(extract_timeout_seconds(), DEFAULT_EXTRACT_TIMEOUT_S);
    }
    clear_hooks();
}

// ── whole-batch predicate ───────────────────────────────────────────────────

fn never_origin(_: &str) -> bool {
    false
}

fn origin_when_http(error: &str) -> bool {
    error.contains("HTTP 404")
}

#[test]
fn whole_batch_true_only_for_full_non_origin_failure() {
    assert!(backend_failed_whole_batch(
        &[result_entry("https://a.example", Some("dial failed"))],
        &never_origin
    ));
    assert!(!backend_failed_whole_batch(&[], &never_origin));
    // One success breaks the batch verdict.
    assert!(!backend_failed_whole_batch(
        &[
            result_entry("https://a.example", Some("dial failed")),
            result_entry("https://b.example", None),
        ],
        &never_origin
    ));
    // An origin HTTP error is the page's own answer, not an outage.
    assert!(!backend_failed_whole_batch(
        &[result_entry("https://a.example", Some("HTTP 404 from origin"))],
        &origin_when_http
    ));
}

// ── redirect re-gating cores ────────────────────────────────────────────────

#[test]
fn needs_gate_only_for_unrequested_clean_urls() {
    let req = requested(&["https://a.example"]);
    assert!(!needs_final_url_gate(&result_entry("https://a.example", None), &req));
    assert!(needs_final_url_gate(&result_entry("https://b.example", None), &req));
    assert!(!needs_final_url_gate(&result_entry("https://b.example", Some("x")), &req));
    assert!(!needs_final_url_gate(&result_entry("", None), &req));
}

#[test]
fn refusal_entry_shapes_match_vendor_redirect_recheck() {
    let plain = final_url_refusal_entry("https://b.example", "T", "boom", None);
    assert_eq!(
        plain,
        json!({"url": "https://b.example", "title": "T", "content": "", "raw_content": "", "error": "boom"})
    );
    let block = PolicyBlock {
        host: "b.example".to_string(),
        rule: "deny".to_string(),
        source: "test".to_string(),
        message: "Blocked by website policy".to_string(),
    };
    let gated = final_url_refusal_entry("https://b.example", "T", &block.message, Some(&block));
    assert_eq!(gated["error"], json!("Blocked by website policy"));
    assert_eq!(
        gated["blocked_by_policy"],
        json!({"host": "b.example", "rule": "deny", "source": "test"})
    );
}

#[test]
fn cache_slot_never_uses_list_position() {
    let req = requested(&["https://a.example"]);
    // Redirect target reported in `url`, requested URL in sourceURL.
    assert_eq!(
        cache_slot_for_fetch(Some("https://cdn.example/x"), Some("https://a.example"), &req),
        Some("https://a.example".to_string())
    );
    assert_eq!(
        cache_slot_for_fetch(Some("https://a.example"), None, &req),
        Some("https://a.example".to_string())
    );
    // Names no requested URL: serve but never cache.
    assert_eq!(cache_slot_for_fetch(Some("https://other.example"), None, &req), None);
    assert_eq!(cache_slot_for_fetch(None, None, &req), None);
}

#[test]
fn should_cache_fetch_requires_slot_content_and_no_error() {
    let req = requested(&["https://a.example"]);
    let mut hit = result_entry("https://a.example", None);
    hit["raw_content"] = json!("body");
    assert_eq!(should_cache_fetch(&hit, &req), Some("https://a.example".to_string()));
    let mut content_only = result_entry("https://a.example", None);
    content_only["content"] = json!("body");
    assert_eq!(
        should_cache_fetch(&content_only, &req),
        Some("https://a.example".to_string())
    );
    let mut errored = result_entry("https://a.example", Some("boom"));
    errored["raw_content"] = json!("body");
    assert_eq!(should_cache_fetch(&errored, &req), None);
    let empty = result_entry("https://a.example", None);
    assert_eq!(should_cache_fetch(&empty, &req), None);
    let mut unkeyed = result_entry("https://other.example", None);
    unkeyed["raw_content"] = json!("body");
    assert_eq!(should_cache_fetch(&unkeyed, &req), None);
}

#[test]
fn fetch_gate_content_prefers_raw_content() {
    let mut page = result_entry("https://a.example", None);
    page["content"] = json!("text");
    page["raw_content"] = json!("raw");
    assert_eq!(fetch_gate_content(&page), "raw");
    let mut text_only = result_entry("https://a.example", None);
    text_only["content"] = json!("text");
    assert_eq!(fetch_gate_content(&text_only), "text");
    assert_eq!(fetch_gate_content(&result_entry("https://a.example", None)), "");
}
