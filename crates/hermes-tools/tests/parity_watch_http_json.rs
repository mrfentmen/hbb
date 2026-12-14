//! Parity oracles for `optional-skills/devops/watchers/scripts/watch_http_json.py`
//! @ a6d60ed (plus `_watermark.py` filter/render contract). Offline only:
//! every case below calls the pure functions; the [`ReqwestFetch`] executor
//! seam is never invoked.

use hermes_tools::watch_http_json::{
    apply_max, decode_json_bytes, dig, extract_items, format_items_as_markdown,
    id_string, json_type_name, parse_header, poll_bytes, SeenState, WatchConfig,
    WatchError, MAX_BODY_CHARS,
};
use serde_json::json;

#[test]
fn dig_returns_whole_value_on_empty_path() {
    let data = json!({"a": {"b": [1, 2]}});
    assert_eq!(dig(&data, ""), Some(&data));
}

#[test]
fn dig_resolves_dotted_path_and_misses() {
    let data = json!({"a": {"b": [1, 2]}});
    assert_eq!(dig(&data, "a.b"), Some(&json!([1, 2])));
    assert_eq!(dig(&data, "a.missing"), None);
    assert_eq!(dig(&data, "a.b.c"), None);
}

#[test]
fn parse_header_splits_and_strips() {
    assert_eq!(
        parse_header("Authorization: Bearer x").unwrap(),
        ("Authorization".to_string(), "Bearer x".to_string())
    );
    assert_eq!(
        parse_header("X-A:  b:c ").unwrap(),
        ("X-A".to_string(), "b:c".to_string())
    );
}

#[test]
fn parse_header_rejects_missing_colon() {
    let err = parse_header("no-colon").unwrap_err();
    assert_eq!(err, "--header expects 'KEY: VALUE' (got 'no-colon')");
}

#[test]
fn type_names_match_python_dunder_names() {
    assert_eq!(json_type_name(&json!([1])), "list");
    assert_eq!(json_type_name(&json!({"a": 1})), "dict");
    assert_eq!(json_type_name(&json!("s")), "str");
    assert_eq!(json_type_name(&json!(true)), "bool");
    assert_eq!(json_type_name(&json!(1)), "int");
    assert_eq!(json_type_name(&json!(1.5)), "float");
    assert_eq!(json_type_name(&json!(null)), "NoneType");
}

#[test]
fn id_strings_use_python_spelling() {
    assert_eq!(id_string(&json!(null)), "None");
    assert_eq!(id_string(&json!(true)), "True");
    assert_eq!(id_string(&json!(false)), "False");
    assert_eq!(id_string(&json!("abc")), "abc");
    assert_eq!(id_string(&json!(7)), "7");
}

#[test]
fn decode_rejects_bad_utf8_and_bad_json() {
    let err = decode_json_bytes(b"\xff\xfe").unwrap_err();
    assert!(matches!(err, WatchError::InvalidJson(_)));
    assert_eq!(err.exit_code(), 2);
    assert!(err.to_string().starts_with("watch_http_json: response is not valid JSON: "));
    let err = decode_json_bytes(b"{nope").unwrap_err();
    assert!(matches!(err, WatchError::InvalidJson(_)));
    assert_eq!(decode_json_bytes(br#"{"a":1}"#).unwrap(), json!({"a": 1}));
}

#[test]
fn extract_items_accepts_top_level_and_dotted_lists() {
    let data = json!([{"id": 1}]);
    assert_eq!(extract_items(&data, "").unwrap().len(), 1);
    let data = json!({"data": {"events": [{"id": 1}, "skip", 7]}});
    let items = extract_items(&data, "data.events").unwrap();
    // Bare strings/numbers are filtered so filter_new cannot crash.
    assert_eq!(items.len(), 1);
    assert_eq!(items[0], &json!({"id": 1}));
}

#[test]
fn extract_items_rejects_non_list_with_upstream_line() {
    let data = json!({"data": {"events": {"id": 1}}});
    let err = extract_items(&data, "data.events").unwrap_err();
    assert_eq!(
        err.to_string(),
        "watch_http_json: items_path='data.events' did not resolve to a list (got dict)"
    );
    assert_eq!(err.exit_code(), 2);
    let data = json!({"a": 1});
    let err = extract_items(&data, "missing.path").unwrap_err();
    assert!(err.to_string().contains("did not resolve to a list (got NoneType)"));
}

#[test]
fn watermark_first_run_baselines_second_run_emits_new() {
    let mut seen = SeenState::new("api").unwrap();
    assert!(seen.is_first_run());
    let batch = vec![json!({"id": "a"}), json!({"id": "b"})];
    assert!(seen.filter_new(&batch, "id").is_empty());
    assert!(!seen.is_first_run());
    let batch2 = vec![json!({"id": "b"}), json!({"id": "c"})];
    let fresh = seen.filter_new(&batch2, "id");
    assert_eq!(fresh, vec![json!({"id": "c"})]);
}

#[test]
fn watermark_skips_missing_ids_and_bounds_seen() {
    let mut seen = SeenState::with_max_seen("api", 2).unwrap();
    assert!(seen.filter_new(&[json!({"id": "a"})], "id").is_empty());
    // Missing id never enters the watermark.
    assert!(seen.filter_new(&[json!({"noid": 1})], "id").is_empty());
    assert_eq!(seen.seen(), vec!["a".to_string()]);
    // Bound keeps only the newest ids.
    assert!(seen.filter_new(&[json!({"id": "b"}), json!({"id": "c"})], "id").len() == 2);
    assert_eq!(seen.seen(), vec!["b".to_string(), "c".to_string()]);
}

#[test]
fn watermark_rejects_bad_names() {
    assert!(SeenState::new("bad name!").is_err());
    assert!(SeenState::new("ok-name_1").is_ok());
}

#[test]
fn markdown_empty_stays_empty_for_cron_hush() {
    assert_eq!(format_items_as_markdown(&[], "title", "url", None), "");
}

#[test]
fn markdown_renders_title_url_and_body_snippet() {
    let items = vec![json!({"title": "T", "url": "https://x", "body": "hello"})];
    let out = format_items_as_markdown(&items, "title", "url", Some("body"));
    assert_eq!(out, "## T\nhttps://x\n\nhello\n");
    // Missing title falls back; missing url omits the line.
    let items = vec![json!({"id": 1})];
    assert_eq!(
        format_items_as_markdown(&items, "title", "url", None),
        "## (no title)\n"
    );
}

#[test]
fn markdown_truncates_long_body_with_ellipsis() {
    let long = "x".repeat(MAX_BODY_CHARS + 50);
    let items = vec![json!({"title": "T", "body": long})];
    let out = format_items_as_markdown(&items, "title", "url", Some("body"));
    let snippet = out.lines().last().unwrap();
    assert!(snippet.ends_with('…'));
    assert!(snippet.chars().count() <= MAX_BODY_CHARS + 1);
}

#[test]
fn apply_max_caps_only_when_positive() {
    let items = vec![json!({"id": 1}), json!({"id": 2}), json!({"id": 3})];
    assert_eq!(apply_max(items.clone(), 2).len(), 2);
    assert_eq!(apply_max(items.clone(), 0).len(), 3);
    assert_eq!(apply_max(items.clone(), -1).len(), 3);
}

#[test]
fn poll_bytes_dedups_and_renders_offline() {
    let mut seen = SeenState::new("api").unwrap();
    let mut config = WatchConfig::new("api", "https://api.example.com/events");
    config.items_path = "data.events".to_string();
    let raw = br#"{"data":{"events":[{"id":"a","title":"A"},{"id":"b","title":"B"}]}}"#;
    // First poll baselines: nothing emitted.
    assert_eq!(poll_bytes(raw, &config, &mut seen).unwrap(), "");
    let raw2 = br#"{"data":{"events":[{"id":"b","title":"B"},{"id":"c","title":"C","url":"https://c"}]}}"#;
    let out = poll_bytes(raw2, &config, &mut seen).unwrap();
    assert_eq!(out, "## C\nhttps://c\n");
}
