//! Rust parity test for `agent/api_error_summary.py` @ a6d60ed.
//!
//! Source-as-oracle: upstream's only dedicated files are
//! `tests/agent/test_summarize_api_error.py` (empty-body #36109 fallback,
//! offline-hint network markers, unreadable-streaming-response fallback) and
//! `tests/agent/test_turn_api_error_stream_parse.py` (jiter SSE `ValueError`
//! markers route through `_is_local_validation_error`, which consults the same
//! marker table). Every other arm below derives from the module source
//! (`agent/api_error_summary.py` lines 37-271) and from
//! `agent/timeout_error_summary.py` (lines 29-63), which `_summarize_api_error`
//! calls. No test reads Python source; inputs are built (never bound as string
//! constants holding secrets), and redaction passes secret-free text through.
//!
//! NOTE: needs `pub mod api_error_summary;` in `crates/hermes-agent/src/lib.rs`
//! (not added here — lib.rs is owned by another lane).

use hermes_agent::api_error_summary::{
    ApiErrorShape, PROVIDER_STREAM_PARSE_MARKERS, clean_error_message,
    coerce_api_error_detail, decorate_xai_entitlement_error, http_prefix,
    is_entitlement_failure, is_provider_stream_parse_error, mask_api_key_for_logs,
    summarize_api_error, summarize_timeout_error, timeout_phase,
};
use serde_json::{Map, Value, json};

fn shape<'a>(
    message: &'a str,
    status_code: Option<i64>,
    response_text: Option<&'a str>,
) -> ApiErrorShape<'a> {
    ApiErrorShape {
        message,
        is_value_error: false,
        is_unicode_encode_error: false,
        is_json_decode_error: false,
        cause_chain_texts: &[],
        cause_type_names: &[],
        status_code,
        type_name: "Exception",
        body: None,
        response_text,
    }
}

fn ctx(pairs: &[(&str, Value)]) -> Map<String, Value> {
    pairs
        .iter()
        .map(|(key, value)| ((*key).to_string(), value.clone()))
        .collect()
}

// ── is_provider_stream_parse_error ─────────────────────────────────────────

#[test]
fn every_stream_parse_marker_classifies() {
    // PARITY: agent/api_error_summary.py lines 18-40 (whole marker table).
    assert_eq!(PROVIDER_STREAM_PARSE_MARKERS.len(), 15);
    for marker in PROVIDER_STREAM_PARSE_MARKERS {
        let message = format!("broken frame {marker} 1 column 5");
        assert!(
            is_provider_stream_parse_error(&message, true, false, false),
            "{marker}"
        );
    }
}

#[test]
fn stream_parse_match_is_case_insensitive() {
    // PARITY: upstream line 40 lowers str(error) before matching.
    assert!(is_provider_stream_parse_error(
        "EOF WHILE PARSING A VALUE AT LINE 1 COLUMN 5",
        true,
        false,
        false
    ));
}

#[test]
fn stream_parse_exclusions_and_non_value_errors_stay_local() {
    // PARITY: upstream lines 39-40 (UnicodeEncodeError / JSONDecodeError
    // carve-outs) + tests/agent/test_turn_api_error_stream_parse.py.
    assert!(!is_provider_stream_parse_error(
        "expected ident at line 1 column 5",
        false,
        false,
        false
    ));
    assert!(!is_provider_stream_parse_error(
        "expected ident at line 1 column 5",
        true,
        true,
        false
    ));
    assert!(!is_provider_stream_parse_error(
        "expected ident at line 1 column 5",
        true,
        false,
        true
    ));
    assert!(!is_provider_stream_parse_error(
        "bad config at line 3 column 1",
        true,
        false,
        false
    ));
}

// ── offline hint (network chain walk) ──────────────────────────────────────

#[test]
fn every_network_marker_surfaces_the_offline_hint() {
    // PARITY: tests/agent/test_summarize_api_error.py (parametrized network
    // markers) + agent/api_error_summary.py lines 180-189.
    for marker in [
        "Temporary failure in name resolution",
        "Name or service not known",
        "nodename nor servname provided, or not known",
        "getaddrinfo failed",
        "No address associated with hostname",
        "Network is unreachable",
    ] {
        let chain = [marker];
        let shape = ApiErrorShape {
            cause_chain_texts: &chain,
            ..shape(marker, None, None)
        };
        let summary = summarize_api_error(&shape, None);
        assert!(summary.contains("You may be offline"), "{summary}");
        assert!(!summary.to_lowercase().contains("name resolution"), "{summary}");
    }
}

#[test]
fn wrapped_dns_failure_reports_offline_not_the_wrapper() {
    // PARITY: tests/agent/test_summarize_api_error.py
    // (test_wrapped_dns_resolution_failure_gets_the_same_friendly_message).
    let chain = [
        "Connection error.",
        "Temporary failure in name resolution",
    ];
    let shape = ApiErrorShape {
        message: "Connection error.",
        cause_chain_texts: &chain,
        ..shape("Connection error.", None, None)
    };
    let summary = summarize_api_error(&shape, None);
    assert!(summary.contains("You may be offline"), "{summary}");
    assert!(!summary.contains("Connection error"), "{summary}");
}

// ── timeout phase ──────────────────────────────────────────────────────────

#[test]
fn timeout_phase_names_connect_read_or_nothing() {
    // PARITY: agent/timeout_error_summary.py lines 29-45.
    assert_eq!(timeout_phase(&["ConnectTimeout"]), Some("connect"));
    assert_eq!(
        timeout_phase(&["APITimeoutError", "ReadTimeout"]),
        Some("read")
    );
    // Connect wins even after a read timeout was seen.
    assert_eq!(
        timeout_phase(&["ReadTimeout", "ConnectTimeoutError"]),
        Some("connect")
    );
    // Pooled/upload timeouts keep the caller's summary.
    assert_eq!(timeout_phase(&["ReadTimeout", "PoolTimeout"]), None);
    assert_eq!(timeout_phase(&["WriteTimeout"]), None);
    // A non-timeout link stops the walk.
    assert_eq!(timeout_phase(&["ValueError"]), None);
    assert_eq!(timeout_phase(&[]), None);
}

#[test]
fn timeout_summary_names_phase_and_setting() {
    // PARITY: agent/timeout_error_summary.py lines 55-63.
    let connect = summarize_timeout_error(&["ConnectTimeout"], Some("openai")).unwrap();
    assert!(connect.contains("before it was established"), "{connect}");
    let read =
        summarize_timeout_error(&["APITimeoutError"], Some("openai")).unwrap();
    assert!(read.contains("timed out"), "{read}");
    assert!(
        read.contains("providers.openai.request_timeout_seconds"),
        "{read}"
    );
    // Blank/absent provider reads as the placeholder.
    let blank = summarize_timeout_error(&["ReadTimeout"], Some("  ")).unwrap();
    assert!(blank.contains("providers.<provider>."), "{blank}");
    let missing = summarize_timeout_error(&["ReadTimeout"], None).unwrap();
    assert!(missing.contains("providers.<provider>."), "{missing}");
    assert_eq!(summarize_timeout_error(&["PoolTimeout"], None), None);
    assert_eq!(summarize_timeout_error(&["ValueError"], None), None);
}

#[test]
fn offline_hint_beats_timeout_in_summary_order() {
    // PARITY: upstream lines 180-194 (network walk runs before the timeout
    // import arm).
    let chain = ["Network is unreachable"];
    let types = ["ConnectTimeout"];
    let shape = ApiErrorShape {
        cause_chain_texts: &chain,
        cause_type_names: &types,
        ..shape("Network is unreachable", None, None)
    };
    assert!(summarize_api_error(&shape, None).contains("You may be offline"));
}

// ── is_entitlement_failure ─────────────────────────────────────────────────

#[test]
fn entitlement_shapes_detected_only_on_auth_status() {
    // PARITY: upstream lines 116-128 (#29344 disambiguator).
    let context = ctx(&[(
        "message",
        json!("do not have an active Grok subscription"),
    )]);
    assert!(is_entitlement_failure(Some(&context), Some(401)));
    assert!(is_entitlement_failure(Some(&context), Some(403)));
    assert!(is_entitlement_failure(Some(&context), None));
    assert!(!is_entitlement_failure(Some(&context), Some(500)));
    assert!(!is_entitlement_failure(None, Some(403)));
    assert!(!is_entitlement_failure(Some(&Map::new()), Some(403)));
}

#[test]
fn stale_token_signals_route_to_refresh_not_entitlement() {
    // PARITY: upstream lines 126-127 (the [WKE=unauthenticated:] suffix and
    // the OAuth2 validation phrasing both force False).
    let wke = ctx(&[(
        "error",
        json!("The caller does not have permission [WKE=unauthenticated:tok]"),
    )]);
    assert!(!is_entitlement_failure(Some(&wke), Some(403)));
    let oauth = ctx(&[(
        "message",
        json!("OAuth2 access token could not be validated"),
    )]);
    assert!(!is_entitlement_failure(Some(&oauth), Some(401)));
}

#[test]
fn entitlement_synonyms_need_grok() {
    // PARITY: upstream lines 65-69.
    let exhausted = ctx(&[(
        "message",
        json!("out of available resources for Grok"),
    )]);
    assert!(is_entitlement_failure(Some(&exhausted), Some(403)));
    let permission = ctx(&[(
        "code",
        json!("does not have permission for grok model"),
    )]);
    assert!(is_entitlement_failure(Some(&permission), Some(403)));
    // Same permission shape without Grok is a different failure.
    let other = ctx(&[("code", json!("does not have permission"))]);
    assert!(!is_entitlement_failure(Some(&other), Some(403)));
    // The reason-key shape feeds the same haystack.
    let reason = ctx(&[(
        "reason",
        json!("DO NOT HAVE AN ACTIVE GROK SUBSCRIPTION"),
    )]);
    assert!(is_entitlement_failure(Some(&reason), Some(401)));
}

// ── decorate_xai_entitlement_error ─────────────────────────────────────────

#[test]
fn xai_hint_appended_once_and_only_for_entitlement() {
    // PARITY: upstream lines 130-143.
    assert_eq!(decorate_xai_entitlement_error(""), "");
    assert_eq!(decorate_xai_entitlement_error("plain 403"), "plain 403");
    let decorated =
        decorate_xai_entitlement_error("do not have an active Grok subscription");
    assert!(decorated.contains("X Premium+ does NOT include"), "{decorated}");
    assert!(decorated.contains("https://grok.com/?_s=usage"), "{decorated}");
    assert_eq!(decorate_xai_entitlement_error(&decorated), decorated);
}

// ── coerce_api_error_detail ────────────────────────────────────────────────

#[test]
fn coerce_prefers_first_non_blank_key_then_recurses_then_json() {
    // PARITY: upstream lines 146-169.
    assert_eq!(
        coerce_api_error_detail(&json!("boom")),
        "boom".to_string()
    );
    assert_eq!(coerce_api_error_detail(&Value::Null), "".to_string());
    assert_eq!(
        coerce_api_error_detail(&json!(true)),
        "True".to_string()
    );
    assert_eq!(coerce_api_error_detail(&json!(5)), "5".to_string());
    // First non-blank string across the key order wins.
    let detail = json!({"detail": "  ", "error": "picked"});
    assert_eq!(coerce_api_error_detail(&detail), "picked".to_string());
    // No direct string: recurse into the first coercible value.
    let nested = json!({"message": {"detail": "deep"}});
    assert_eq!(coerce_api_error_detail(&nested), "deep".to_string());
    // Nothing coercible: sorted-key JSON.
    let fallback = json!({"b": 1, "a": 2});
    assert_eq!(
        coerce_api_error_detail(&fallback),
        "{\"a\": 1, \"b\": 2}".to_string()
    );
    // Lists join non-blank items; blanks drop out.
    let list = json!(["a", "", {"message": "b"}, null]);
    assert_eq!(coerce_api_error_detail(&list), "a; b".to_string());
}

// ── http_prefix ────────────────────────────────────────────────────────────

#[test]
fn http_prefix_only_for_truthy_status() {
    // PARITY: upstream lines 72-74.
    assert_eq!(http_prefix(Some(400)), "HTTP 400: ".to_string());
    assert_eq!(http_prefix(None), "".to_string());
    assert_eq!(http_prefix(Some(0)), "".to_string());
}

// ── summarize_api_error ────────────────────────────────────────────────────

#[test]
fn empty_body_falls_back_to_response_json() {
    // PARITY: tests/agent/test_summarize_api_error.py (the #36109 trigger:
    // an empty parsed SDK body with the real payload in httpx response.text).
    let empty_body: Map<String, Value> = Map::new();
    let shape = ApiErrorShape {
        message: "",
        body: Some(&empty_body),
        status_code: Some(400),
        response_text: Some(
            "{\"error\": {\"message\": \"model `foo` does not exist\", \"type\": \"invalid_request_error\"}}",
        ),
        ..shape("", None, None)
    };
    let summary = summarize_api_error(&shape, None);
    assert!(summary.contains("HTTP 400"), "{summary}");
    assert!(summary.contains("model `foo` does not exist"), "{summary}");
}

#[test]
fn unreadable_response_falls_back_to_message() {
    // PARITY: tests/agent/test_summarize_api_error.py (raising response.text
    // maps to None — upstream swallows read failures).
    let summary = summarize_api_error(
        &shape("Gemini HTTP 429: quota exceeded", Some(429), None),
        None,
    );
    assert!(summary.contains("HTTP 429"), "{summary}");
    assert!(summary.contains("Gemini HTTP 429: quota exceeded"), "{summary}");
}

#[test]
fn stream_parse_value_error_uses_malformed_prefix() {
    // PARITY: upstream lines 196-198 (full marker table, not just the one
    // marker the run_agent.py pin checks).
    let shape = ApiErrorShape {
        message: "key must be a string at line 1 column 2",
        is_value_error: true,
        ..shape("key must be a string at line 1 column 2", None, None)
    };
    let summary = summarize_api_error(&shape, None);
    assert!(
        summary.starts_with("Malformed provider streaming response: "),
        "{summary}"
    );
    // Same text from a non-ValueError takes the fallback path instead.
    let plain = summarize_api_error(
        &shape("key must be a string at line 1 column 2", None, None),
        None,
    );
    assert!(!plain.contains("Malformed"), "{plain}");
}

#[test]
fn timeout_chain_summarized_with_provider_key() {
    // PARITY: upstream lines 191-194.
    let types = ["APITimeoutError", "ReadTimeout"];
    let shape = ApiErrorShape {
        message: "Request timed out.",
        cause_type_names: &types,
        ..shape("Request timed out.", None, None)
    };
    let summary = summarize_api_error(&shape, Some("anthropic"));
    assert!(summary.contains("providers.anthropic.request_timeout_seconds"), "{summary}");
}

#[test]
fn html_page_collapses_to_title_and_ray() {
    // PARITY: upstream lines 200-209.
    let html = "<html><head><title>Example Domain</title></head><body>Cloudflare Ray ID: <strong>abc123</strong></body></html>";
    assert_eq!(
        summarize_api_error(&shape(html, Some(503), None), None),
        "HTTP 503 — Example Domain — Ray abc123".to_string()
    );
    let no_title = "<!DOCTYPE html><html><head></head><body>x</body></html>";
    let summary = summarize_api_error(&shape(no_title, Some(403), None), None);
    assert!(summary.contains("HTML error page (title not found)"), "{summary}");
    assert!(!summary.to_lowercase().contains("<html"), "{summary}");
}

#[test]
fn gemini_error_passes_through_redacted() {
    // PARITY: upstream lines 211-213 (pre-composed message, never re-extracted).
    let shape = ApiErrorShape {
        message: "quota exceeded",
        type_name: "GeminiAPIError",
        ..shape("quota exceeded", None, None)
    };
    assert_eq!(summarize_api_error(&shape, None), "quota exceeded".to_string());
}

#[test]
fn body_dict_coerces_and_decorates() {
    // PARITY: upstream lines 215-221.
    let body = ctx(&[(
        "error",
        json!({"message": "do not have an active Grok subscription"}),
    )]);
    let shape = ApiErrorShape {
        message: "ignored",
        body: Some(&body),
        status_code: Some(401),
        ..shape("ignored", None, None)
    };
    let summary = summarize_api_error(&shape, None);
    assert!(
        summary.starts_with("HTTP 401: do not have an active Grok subscription"),
        "{summary}"
    );
    assert!(summary.contains("X Premium+ does NOT include"), "{summary}");
    // A dict `error` with a falsy message skips the whole arm (no second
    // lookup at the top `message`); a non-dict `error` routes to it.
    let skipped = ctx(&[
        ("error", json!({"message": ""})),
        ("message", json!("top")),
    ]);
    let shape = ApiErrorShape {
        message: "ignored",
        body: Some(&skipped),
        ..shape("ignored", None, None)
    };
    assert_eq!(summarize_api_error(&shape, None), "ignored".to_string());
    let routed = ctx(&[("error", json!("boom")), ("message", json!("top"))]);
    let shape = ApiErrorShape {
        message: "ignored",
        body: Some(&routed),
        ..shape("ignored", None, None)
    };
    assert_eq!(summarize_api_error(&shape, None), "top".to_string());
}

#[test]
fn response_text_json_arms_read_error_then_top_message() {
    // PARITY: upstream lines 228-245.
    let shape = shape(
        "HTTP 400",
        Some(400),
        Some("{\"error\": {\"message\": \"bad key\"}}"),
    );
    assert_eq!(
        summarize_api_error(&shape, None),
        "HTTP 400: bad key".to_string()
    );
    let shape = shape("HTTP 400", Some(400), Some("{\"message\": \"top level\"}"));
    assert_eq!(
        summarize_api_error(&shape, None),
        "HTTP 400: top level".to_string()
    );
    // Non-string message renders in repr spelling.
    let shape = shape("HTTP 400", Some(400), Some("{\"error\": {\"message\": 5}}"));
    assert_eq!(
        summarize_api_error(&shape, None),
        "HTTP 400: 5".to_string()
    );
    // Non-JSON payload: truncated snippet with prefix.
    let shape = shape("HTTP 502", Some(502), Some("  Bad Gateway  "));
    assert_eq!(
        summarize_api_error(&shape, None),
        "HTTP 502: Bad Gateway".to_string()
    );
}

#[test]
fn fallback_decorates_and_truncates_raw() {
    // PARITY: upstream lines 247-248 (500-char room, xAI decoration).
    let long = "x".repeat(600);
    let summary = summarize_api_error(&shape(&long, None, None), None);
    assert_eq!(summary.len(), 500, "{summary}");
    let summary =
        summarize_api_error(&shape("plain failure", Some(0), Some("   ")), None);
    assert_eq!(summary, "plain failure".to_string());
    let summary = summarize_api_error(
        &shape("do not have an active Grok subscription", None, None),
        None,
    );
    assert!(summary.contains("X Premium+ does NOT include"), "{summary}");
}

// ── mask_api_key_for_logs ──────────────────────────────────────────────────

#[test]
fn key_masking_matches_falsy_short_and_long_shapes() {
    // PARITY: upstream lines 250-258.
    assert_eq!(mask_api_key_for_logs(None), None);
    assert_eq!(mask_api_key_for_logs(Some("")), None);
    assert_eq!(
        mask_api_key_for_logs(Some("short")),
        Some("***".to_string())
    );
    assert_eq!(
        mask_api_key_for_logs(Some("123456789012")),
        Some("***".to_string())
    );
    assert_eq!(
        mask_api_key_for_logs(Some("1234567890123")),
        Some("12345678...0123".to_string())
    );
}

// ── clean_error_message ────────────────────────────────────────────────────

#[test]
fn error_cleanup_collapses_html_and_truncates() {
    // PARITY: upstream lines 260-271.
    assert_eq!(clean_error_message(""), "Unknown error".to_string());
    assert_eq!(
        clean_error_message("<!DOCTYPE html><html><body>down</body></html>"),
        "Service temporarily unavailable (HTML error page returned)".to_string()
    );
    assert_eq!(
        clean_error_message("  too\n  much\t space "),
        "too much space".to_string()
    );
    let long = "y".repeat(151);
    assert_eq!(
        clean_error_message(&long),
        format!("{}...", "y".repeat(150))
    );
    let exact = "z".repeat(150);
    assert_eq!(clean_error_message(&exact), exact);
}
