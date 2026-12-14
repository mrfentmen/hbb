//! Parity oracles for `scripts/ci/check_catalog_cors.py` @ a6d60ed.
//! Upstream oracle: `tests/ci/test_check_catalog_cors.py` (loopback docs
//! host: `/bare` 301s without a CORS header, `/allowed` 301s with one, both
//! landing on `/plugins.json` with a 1-row array).

use hermes_tools::check_catalog_cors::{
    ATTEMPTS, MAX_HOPS, blocked_here, blocked_line, cors_allows, decide_hop, is_redirect,
    ok_line, resolve_redirect, status_is_unreachable, summarize, too_many_redirects,
    unreachable_line, validate_body, CheckError, HopOutcome,
};

#[test]
fn redirect_statuses_match_upstream_tuple() {
    for status in [301, 302, 303, 307, 308] {
        assert!(is_redirect(status), "{status} must step");
    }
    for status in [200, 204, 304, 305, 400, 404, 500] {
        assert!(!is_redirect(status), "{status} must not step");
    }
}

#[test]
fn only_star_and_null_origin_pass() {
    assert!(cors_allows(Some("*")));
    assert!(cors_allows(Some("null")));
    assert!(!cors_allows(None));
    assert!(!cors_allows(Some("")));
    assert!(!cors_allows(Some("https://example.com")));
}

#[test]
fn blocked_message_matches_python_repr() {
    // Python: f"{status} from {url} sends Access-Control-Allow-Origin {allowed!r}, ...".
    let err = blocked_here(301, "http://h/bare", None);
    assert_eq!(
        err.to_string(),
        "301 from http://h/bare sends Access-Control-Allow-Origin None, so a browser blocks the fetch here"
    );
    assert_eq!(err.exit_code(), 1);
    assert!(!err.is_retryable());
}

#[test]
fn redirect_without_cors_header_is_blocked() {
    // test_redirect_without_cors_header_fails_the_probe: /bare 301, no header.
    let err = decide_hop(301, None, Some("/plugins.json"), "http://h/bare", None)
        .expect_err("browser must block");
    assert!(matches!(err, CheckError::Blocked(_)));
    assert_eq!(err.exit_code(), 1);
    let line = blocked_line(&err);
    assert!(line.starts_with("blocked: 301 from ") && line.contains("/bare"));
}

#[test]
fn redirect_with_cors_header_reaches_catalog() {
    // test_redirect_with_cors_header_reaches_the_catalog: /allowed 301 with
    // `*`, then 200 with a 1-row array -> "ok: 1 rows after 1 redirect(s)".
    let next = decide_hop(
        301,
        Some("*"),
        Some("/plugins.json"),
        "http://h/allowed",
        None,
    )
    .expect("allowed redirect must step");
    assert_eq!(
        next,
        HopOutcome::Follow("http://h/plugins.json".to_string())
    );
    let done = decide_hop(
        200,
        Some("*"),
        None,
        "http://h/plugins.json",
        Some(r#"[{"name":"fish-audio"}]"#),
    )
    .expect("catalog body must validate");
    assert_eq!(done, HopOutcome::Done(1));
    assert_eq!(ok_line(&summarize(1, 1)), "ok: 1 rows after 1 redirect(s)");
}

#[test]
fn redirect_without_location_falls_through_to_status() {
    let err = decide_hop(301, Some("*"), None, "http://h/x", None).expect_err("no hop");
    assert_eq!(err.to_string(), "http://h/x answered 301");
}

#[test]
fn final_body_must_be_non_empty_json_array() {
    let url = "http://h/plugins.json";
    assert_eq!(validate_body(url, r#"[{"name":"a"},{"name":"b"}]"#).unwrap(), 2);
    for bad in ["", "not json", "{}", r#"{"rows":[]}"#, "[]", "[1,2", "null"] {
        assert!(validate_body(url, bad).is_err(), "{bad:?} must be rejected");
    }
    // Invalid JSON names the URL; empty array names the shape.
    assert!(validate_body(url, "oops").unwrap_err().to_string().contains(url));
    assert_eq!(
        validate_body(url, "[]").unwrap_err().to_string(),
        format!("{url} is not a non-empty JSON array")
    );
}

#[test]
fn non_200_final_is_blocked_not_unreachable() {
    let err = decide_hop(404, Some("*"), None, "http://h/missing", None).expect_err("404");
    assert_eq!(err.to_string(), "http://h/missing answered 404");
    assert_eq!(err.exit_code(), 1);
    assert!(!err.is_retryable());
}

#[test]
fn server_errors_are_unreachable_and_retried() {
    assert!(status_is_unreachable(500));
    assert!(status_is_unreachable(503));
    assert!(!status_is_unreachable(404));
    let err = CheckError::Unreachable("http://h answered 503".to_string());
    assert_eq!(err.exit_code(), 2);
    assert!(err.is_retryable());
    assert_eq!(ATTEMPTS, 3);
    assert_eq!(
        unreachable_line("http://h", &err),
        "unreachable: http://h: http://h answered 503"
    );
}

#[test]
fn too_many_redirects_names_the_cap() {
    assert_eq!(
        too_many_redirects().to_string(),
        format!("more than {MAX_HOPS} redirects")
    );
}

#[test]
fn redirect_resolution_matches_urljoin_shapes() {
    assert_eq!(
        resolve_redirect("http://h/allowed", "https://cdn.example/p.json"),
        "https://cdn.example/p.json"
    );
    assert_eq!(
        resolve_redirect("http://h:8000/allowed", "/plugins.json"),
        "http://h:8000/plugins.json"
    );
    assert_eq!(
        resolve_redirect("http://h/a/b", "c.json"),
        "http://h/a/c.json"
    );
}
