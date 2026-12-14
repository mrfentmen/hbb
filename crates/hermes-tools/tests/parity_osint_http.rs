//! Parity oracles for `optional-skills/research/osint-investigation/scripts/_http.py`
//! @ a6d60ed. Upstream ships no dedicated test; the contract below is read
//! off the module itself (82 LOC) and its `fetch_*.py` callers. All tests
//! are pure (URL building, retry decisions, messages, JSON decoding):
//! no live network.

use std::time::Duration;

use hermes_tools::osint_http::{
    backoff_delay, build_url, decode_json_bytes, host_of, merge_headers,
    parse_retry_after_seconds, rate_limit_message, resolve_user_agent_with_env,
    retry_delay_for_status, should_retry_transport, GetOptions, OsintHttpError,
    DEFAULT_BACKOFF_SECS, DEFAULT_MAX_RETRIES, DEFAULT_TIMEOUT, DEFAULT_UA,
    RATE_LIMIT_BODY_CAP, RATE_LIMIT_SNIPPET_CHARS, UA_ENV_VAR,
};

#[test]
fn default_user_agent_is_byte_identical_to_upstream() {
    assert_eq!(
        DEFAULT_UA,
        "hermes-osint-investigation/0.2 \
        (+https://github.com/NousResearch/hermes-agent; \
        set HERMES_OSINT_UA env var to identify yourself per \
        Wikimedia / SEC fair-use guidance)"
    );
    assert_eq!(UA_ENV_VAR, "HERMES_OSINT_UA");
}

#[test]
fn defaults_match_upstream_signature() {
    let options = GetOptions::default();
    assert!(options.params.is_empty());
    assert!(options.headers.is_empty());
    assert_eq!(options.user_agent, None);
    assert_eq!(options.max_retries, DEFAULT_MAX_RETRIES);
    assert_eq!(options.max_retries, 3);
    assert!((options.backoff_secs - DEFAULT_BACKOFF_SECS).abs() < f64::EPSILON);
    assert!((options.backoff_secs - 1.5).abs() < f64::EPSILON);
    assert_eq!(options.timeout, DEFAULT_TIMEOUT);
    assert_eq!(options.timeout, Duration::from_secs(30));
}

#[test]
fn explicit_user_agent_wins_over_env() {
    assert_eq!(
        resolve_user_agent_with_env(Some("custom/1.0"), Some("env-ua")),
        "custom/1.0"
    );
}

#[test]
fn env_user_agent_wins_over_default() {
    assert_eq!(
        resolve_user_agent_with_env(None, Some("env-ua")),
        "env-ua"
    );
}

#[test]
fn default_user_agent_when_nothing_set() {
    assert_eq!(resolve_user_agent_with_env(None, None), DEFAULT_UA);
}

#[test]
fn empty_params_leave_url_untouched() {
    assert_eq!(
        build_url("https://example.com/api", &[]),
        "https://example.com/api"
    );
}

#[test]
fn params_use_question_mark_or_ampersand() {
    let params = vec![("q".to_string(), "x".to_string())];
    assert_eq!(
        build_url("https://example.com/api", &params),
        "https://example.com/api?q=x"
    );
    assert_eq!(
        build_url("https://example.com/api?a=1", &params),
        "https://example.com/api?a=1&q=x"
    );
}

#[test]
fn params_encode_like_urlencode_quote_plus() {
    let params = vec![
        ("q".to_string(), "a b+c&d=e".to_string()),
        ("k~".to_string(), "ü".to_string()),
    ];
    assert_eq!(
        build_url("https://example.com/api", &params),
        "https://example.com/api?q=a+b%2Bc%26d%3De&k~=%C3%BC"
    );
}

#[test]
fn host_extraction_matches_urlsplit_netloc() {
    assert_eq!(host_of("https://api.example.com:8443/v1?q=1"), "api.example.com:8443");
    assert_eq!(host_of("https://example.com"), "example.com");
    assert_eq!(host_of("not a url"), "");
}

#[test]
fn merge_headers_exact_user_agent_wins() {
    let merged = merge_headers(
        "default-ua",
        &[("User-Agent".to_string(), "caller-ua".to_string())],
    );
    assert_eq!(merged.len(), 1);
    assert_eq!(merged[0].1, "caller-ua");

    let merged = merge_headers("default-ua", &[("X-Key".to_string(), "v".to_string())]);
    assert_eq!(merged.len(), 2);
    assert_eq!(merged[0], ("User-Agent".to_string(), "default-ua".to_string()));
}

#[test]
fn rate_limit_message_names_host_and_snippets_body() {
    let err = OsintHttpError::rate_limited("https://api.example.com/v1?q=secret", b"OVER_RATE_LIMIT");
    assert_eq!(
        err.to_string(),
        "HTTP 429 rate-limited by api.example.com. \
        Slow down or supply a real API key. Body: OVER_RATE_LIMIT"
    );
    assert!(!err.to_string().contains("q=secret"));
}

#[test]
fn rate_limit_body_capped_at_2048_bytes_and_300_chars() {
    let big = vec![b'x'; RATE_LIMIT_BODY_CAP + 500];
    let message = rate_limit_message("https://h.example/", &big);
    let snippet = message.rsplit("Body: ").next().unwrap_or("");
    assert_eq!(snippet.chars().count(), RATE_LIMIT_SNIPPET_CHARS);
}

#[test]
fn retryable_statuses_wait_while_others_stop() {
    for status in [500u16, 502, 503, 504] {
        assert_eq!(
            retry_delay_for_status(status, None, 1.5, 0, 3),
            Some(Duration::from_secs_f64(1.5))
        );
    }
    for status in [200u16, 400, 404, 429, 418] {
        assert_eq!(retry_delay_for_status(status, None, 1.5, 0, 3), None);
    }
    assert_eq!(retry_delay_for_status(500, None, 1.5, 3, 3), None);
}

#[test]
fn numeric_retry_after_wins_over_backoff() {
    assert_eq!(
        retry_delay_for_status(503, Some("7"), 1.5, 0, 3),
        Some(Duration::from_secs(7))
    );
    assert_eq!(
        retry_delay_for_status(503, Some("Wed, 21 Oct 2015 07:28:00 GMT"), 1.5, 0, 3),
        Some(Duration::from_secs_f64(1.5))
    );
    assert_eq!(
        retry_delay_for_status(503, Some("1.5"), 1.5, 0, 3),
        Some(Duration::from_secs_f64(1.5))
    );
}

#[test]
fn retry_after_parses_digits_only() {
    assert_eq!(parse_retry_after_seconds(Some("0")), Some(0));
    assert_eq!(parse_retry_after_seconds(Some("30")), Some(30));
    assert_eq!(parse_retry_after_seconds(None), None);
    assert_eq!(parse_retry_after_seconds(Some("")), None);
    assert_eq!(parse_retry_after_seconds(Some(" 5")), None);
    assert_eq!(parse_retry_after_seconds(Some("-1")), None);
}

#[test]
fn backoff_grows_exponentially_per_attempt() {
    assert_eq!(backoff_delay(1.5, 0), Duration::from_secs_f64(1.5));
    assert_eq!(backoff_delay(1.5, 1), Duration::from_secs_f64(2.25));
    assert_eq!(backoff_delay(2.0, 2), Duration::from_secs_f64(8.0));
}

#[test]
fn transport_retries_while_attempts_remain() {
    assert!(should_retry_transport(0, 3));
    assert!(should_retry_transport(2, 3));
    assert!(!should_retry_transport(3, 3));
}

#[test]
fn json_decode_is_strict_utf8_then_json() {
    assert_eq!(
        decode_json_bytes(br#"{"a": 1}"#).unwrap(),
        serde_json::json!({"a": 1})
    );
    assert_eq!(
        decode_json_bytes(b"[1, 2]").unwrap(),
        serde_json::json!([1, 2])
    );
    assert_eq!(
        decode_json_bytes(&[0xFF, 0xFE]).unwrap_err(),
        OsintHttpError::InvalidUtf8
    );
    assert!(matches!(
        decode_json_bytes(b"not json"),
        Err(OsintHttpError::InvalidJson(_))
    );
}
