//! Parity oracles for
//! `optional-skills/web-development/har-derived-api-client/scripts/har_to_client.py`
//! @ a6d60ed.
//! Upstream coverage: `tests/skills/test_har_derived_api_client_skill.py`
//! (derive + filter + UA hint, path template ids).

use hermes_tools::har_to_client::{
    HarOptions, is_api_entry, path_template, split_url, summarize_har, trunc,
};
use serde_json::{json, Value};

fn upstream_har() -> Value {
    json!({
        "log": {
            "entries": [
                {
                    "_resourceType": "fetch",
                    "request": {
                        "method": "GET",
                        "url": "https://api.example.com/v1/items/12345/reviews?limit=5",
                        "queryString": [{"name": "limit", "value": "5"}],
                        "headers": [
                            {"name": "User-Agent", "value": "Mozilla/5.0 TestBrowser/1.0"},
                            {"name": "accept", "value": "application/json"},
                            {"name": "referer", "value": "https://example.com/"}
                        ]
                    },
                    "response": {
                        "status": 200,
                        "content": {"mimeType": "application/json", "text": "{\"reviews\":[{\"id\":1}]}"}
                    }
                },
                {
                    "_resourceType": "script",
                    "request": {
                        "method": "GET",
                        "url": "https://cdn.example.com/app.js",
                        "queryString": [],
                        "headers": [{"name": "User-Agent", "value": "Mozilla/5.0 TestBrowser/1.0"}]
                    },
                    "response": {"status": 200, "content": {"mimeType": "application/javascript"}}
                }
            ]
        }
    })
}

#[test]
fn derives_endpoint_and_filters_static() {
    let har = upstream_har();
    let opts = HarOptions {
        include_static: false,
        host: Some("example.com".to_string()),
        max_body: 600,
    };
    let (out, rc) = summarize_har(&har, &opts);
    assert_eq!(rc, 0);
    assert!(
        out.contains("GET https://api.example.com/v1/items/{id}/reviews"),
        "id collapsed:\n{out}"
    );
    assert!(out.contains("limit = 5"), "query surfaced:\n{out}");
    assert!(!out.contains("app.js"), "static filtered:\n{out}");
    assert!(!out.contains("referer"), "boring header dropped:\n{out}");
    assert!(
        out.contains("User-Agent (send this): Mozilla/5.0 TestBrowser/1.0"),
        "UA hint:\n{out}"
    );
}

#[test]
fn path_template_collapses_ids() {
    assert_eq!(path_template("/v1/items/12345/x"), "/v1/items/{id}/x");
    assert_eq!(path_template("/v1/items/abc/x"), "/v1/items/abc/x");
}

#[test]
fn path_template_collapses_uuid_and_long_hex() {
    assert_eq!(
        path_template("/v1/123e4567-e89b-12d3-a456-426614174000/x"),
        "/v1/{id}/x"
    );
    assert_eq!(
        path_template("/v1/abcdef0123456789/x"),
        "/v1/{id}/x"
    );
    assert_eq!(path_template("/v1/abc123/x"), "/v1/abc123/x");
    assert_eq!(path_template("/"), "/");
    assert_eq!(path_template(""), "");
}

#[test]
fn trunc_keeps_short_and_marks_long_with_char_count() {
    assert_eq!(trunc("abc", 600), "abc");
    assert_eq!(trunc("abc", 3), "abc");
    let long = "x".repeat(10);
    assert_eq!(trunc(&long, 6), "xxxxxx... [10 chars total]");
    // Multibyte chars count as chars, cut stays on a boundary.
    let uni = "é".repeat(5);
    let cut = trunc(&uni, 3);
    assert_eq!(cut, "ééé... [5 chars total]");
}

#[test]
fn split_url_extracts_scheme_host_path() {
    let (scheme, host, path) =
        split_url("https://api.example.com:8443/v1/a?x=1#frag").expect("parsed");
    assert_eq!(scheme, "https");
    assert_eq!(host, "api.example.com:8443");
    assert_eq!(path, "/v1/a");
    assert!(split_url("not-a-url").is_none());
}

#[test]
fn is_api_entry_matches_upstream_branches() {
    // xhr/fetch always counts.
    let xhr = json!({
        "request": {"method": "GET", "url": "https://h.test/app.js"},
        "response": {"content": {"mimeType": "text/html"}},
        "_resourceType": "fetch",
    });
    assert!(is_api_entry(&xhr));
    // JSON mime counts even without xhr.
    let json_mime = json!({
        "request": {"method": "GET", "url": "https://h.test/page"},
        "response": {"content": {"mimeType": "application/json"}},
    });
    assert!(is_api_entry(&json_mime));
    // Non-GET on non-static path counts.
    let post = json!({
        "request": {"method": "POST", "url": "https://h.test/api/submit"},
        "response": {"content": {"mimeType": "text/plain"}},
    });
    assert!(is_api_entry(&post));
    // Plain GET without JSON mime does not.
    let get = json!({
        "request": {"method": "GET", "url": "https://h.test/page"},
        "response": {"content": {"mimeType": "text/html"}},
    });
    assert!(!is_api_entry(&get));
    // POST to a static asset does not.
    let post_static = json!({
        "request": {"method": "POST", "url": "https://h.test/bundle.js"},
        "response": {"content": {"mimeType": "text/plain"}},
    });
    assert!(!is_api_entry(&post_static));
}

#[test]
fn boring_and_pseudo_headers_dropped_custom_kept() {
    let har = json!({
        "log": {"entries": [{
            "_resourceType": "fetch",
            "request": {
                "method": "GET",
                "url": "https://api.example.com/v1/things",
                "queryString": [],
                "headers": [
                    {"name": "X-Custom-Token", "value": "abc"},
                    {"name": ":authority", "value": "api.example.com"},
                    {"name": "Referer", "value": "https://example.com/"},
                    {"name": "Accept", "value": "application/json"}
                ]
            },
            "response": {"status": 200, "content": {"mimeType": "application/json", "text": "{}"}}
        }]}
    });
    let (out, rc) = summarize_har(&har, &HarOptions::default());
    assert_eq!(rc, 0);
    assert!(out.contains("x-custom-token: abc"), "custom kept:\n{out}");
    assert!(!out.contains("referer"), "boring dropped:\n{out}");
    assert!(!out.contains("authority"), "pseudo dropped:\n{out}");
    assert!(!out.contains("accept:"), "boring accept dropped:\n{out}");
    // Token-bearing header also triggers the auth replay hint.
    assert!(
        out.contains("Authorization/token header present"),
        "auth hint:\n{out}"
    );
}

#[test]
fn cookie_hint_and_group_count_and_response_shape() {
    let entry = |id: &str| {
        json!({
            "_resourceType": "fetch",
            "request": {
                "method": "GET",
                "url": format!("https://api.example.com/v1/items/{id}/reviews"),
                "queryString": [],
                "headers": [
                    {"name": "User-Agent", "value": "UA/1.0"},
                    {"name": "Cookie", "value": "sid=1"}
                ]
            },
            "response": {"status": 200, "content": {"mimeType": "application/json", "text": "{\"ok\":true}"}}
        })
    };
    let har = json!({"log": {"entries": [entry("11"), entry("22")]}});
    let (out, rc) = summarize_har(&har, &HarOptions::default());
    assert_eq!(rc, 0);
    assert!(
        out.contains("GET https://api.example.com/v1/items/{id}/reviews  (x2)"),
        "grouped count:\n{out}"
    );
    assert!(out.contains("response: 200 application/json"), "response line:\n{out}");
    assert!(out.contains("{\"ok\":true}"), "body sample:\n{out}");
    assert!(out.contains("Cookies present"), "cookie hint:\n{out}");
    assert!(out.contains("1 distinct endpoints."), "count line:\n{out}");
}

#[test]
fn empty_groups_return_one_with_static_hint() {
    let har = upstream_har();
    // Host filter excludes everything.
    let opts = HarOptions {
        host: Some("no-such-host.invalid".to_string()),
        ..HarOptions::default()
    };
    let (out, rc) = summarize_har(&har, &opts);
    assert_eq!(rc, 1);
    assert_eq!(
        out,
        "No API-looking entries found. Re-run with --include-static to see everything.\n"
    );
}

#[test]
fn include_static_surfaces_static_asset() {
    let har = upstream_har();
    let opts = HarOptions {
        include_static: true,
        ..HarOptions::default()
    };
    let (out, rc) = summarize_har(&har, &opts);
    assert_eq!(rc, 0);
    assert!(out.contains("app.js"), "static shown:\n{out}");
    assert!(out.contains("2 distinct endpoints."), "count:\n{out}");
}

#[test]
fn host_filter_and_scheme_filter() {
    let har = json!({
        "log": {"entries": [
            {
                "_resourceType": "fetch",
                "request": {"method": "GET", "url": "https://api.example.com/v1/a",
                    "queryString": [], "headers": []},
                "response": {"status": 200, "content": {"mimeType": "application/json", "text": "{}"}}
            },
            {
                "_resourceType": "fetch",
                "request": {"method": "GET", "url": "ftp://api.example.com/v1/b",
                    "queryString": [], "headers": []},
                "response": {"status": 200, "content": {"mimeType": "application/json", "text": "{}"}}
            }
        ]}
    });
    let (out, rc) = summarize_har(
        &har,
        &HarOptions {
            host: Some("other.invalid".to_string()),
            ..HarOptions::default()
        },
    );
    assert_eq!(rc, 1);
    let (out, rc) = summarize_har(&har, &HarOptions::default());
    assert_eq!(rc, 0);
    assert!(out.contains("/v1/a"), "http kept:\n{out}");
    assert!(!out.contains("/v1/b"), "ftp skipped:\n{out}");
}

#[test]
fn max_body_truncates_samples_with_total() {
    let big = "y".repeat(50);
    let har = json!({
        "log": {"entries": [{
            "_resourceType": "fetch",
            "request": {
                "method": "POST",
                "url": "https://api.example.com/v1/submit",
                "queryString": [],
                "headers": [],
                "postData": {"mimeType": "application/json", "text": big}
            },
            "response": {"status": 201, "content": {"mimeType": "application/json", "text": big}}
        }]}
    });
    let opts = HarOptions {
        max_body: 10,
        ..HarOptions::default()
    };
    let (out, rc) = summarize_har(&har, &opts);
    assert_eq!(rc, 0);
    assert!(out.contains("yyyyyyyyyy... [50 chars total]"), "truncated:\n{out}");
    assert!(out.contains("request body (application/json):"), "req label:\n{out}");
    assert!(out.contains("response: 201 application/json"), "resp label:\n{out}");
}

#[test]
fn first_body_wins_repeat_calls_share_group() {
    let har = json!({
        "log": {"entries": [
            {
                "_resourceType": "fetch",
                "request": {
                    "method": "POST", "url": "https://api.example.com/v1/submit",
                    "queryString": [], "headers": [],
                    "postData": {"mimeType": "text/plain", "text": "first"}
                },
                "response": {"status": 200, "content": {"mimeType": "text/plain", "text": "r1"}}
            },
            {
                "_resourceType": "fetch",
                "request": {
                    "method": "POST", "url": "https://api.example.com/v1/submit",
                    "queryString": [], "headers": [],
                    "postData": {"mimeType": "text/plain", "text": "second"}
                },
                "response": {"status": 500, "content": {"mimeType": "text/plain", "text": "r2"}}
            }
        ]}
    });
    let (out, rc) = summarize_har(&har, &HarOptions::default());
    assert_eq!(rc, 0);
    assert!(out.contains("(x2)"), "count:\n{out}");
    assert!(out.contains("first"), "first body kept:\n{out}");
    assert!(!out.contains("second"), "second body ignored:\n{out}");
    assert!(out.contains("response: 200"), "first response kept:\n{out}");
}
