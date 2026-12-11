//! Parity oracles for
//! `optional-skills/devops/watchers/scripts/watch_github.py` @ a6d60ed.
//! Upstream has no dedicated test file; the contract is the script plus
//! `_watermark.py` (validate/url/flatten/baseline/cap/format/exit-2 mapping).
//! Offline only: every case below calls the pure functions; [`tick`] and
//! [`fetch_github`] (network) are never invoked.

use hermes_tools::watch_github::{
    build_request_url, cap_new_items, decode_json_bytes, extract_flat_items,
    flatten_commit, flatten_issue_or_release, format_items_as_markdown, id_string,
    is_valid_repo, is_valid_scope, items_path_for, json_type_name, poll_bytes,
    render_new_items, url_quote, validate_target, validate_watcher_name, WatchedItem,
    WatchConfig, WatchGithubError, Watermark, DEFAULT_MAX_ITEMS, DEFAULT_PER_PAGE,
    DEFAULT_TIMEOUT_SECS, MAX_BODY_CHARS,
};
use serde_json::json;

fn item(id: &str, title: &str, url: &str, body: &str) -> WatchedItem {
    WatchedItem::new(id, title, url, body)
}

fn temp_watermark(name: &str) -> (tempfile::TempDir, Watermark) {
    let dir = tempfile::tempdir().expect("tempdir");
    let wm = Watermark::load_in_dir(
        name,
        dir.path().to_path_buf(),
        hermes_tools::watch_github::MAX_SEEN_IDS,
    )
    .expect("load");
    (dir, wm)
}

#[test]
fn repo_validation_matches_upstream_fullmatch() {
    assert!(is_valid_repo("NousResearch/hermes-agent"));
    assert!(is_valid_repo("a.b_c-d/e.f_g-h"));
    for bad in [
        "",
        "noslash",
        "/name",
        "owner/",
        "a/b/c",
        "has space/repo",
        "owner/semi;colon",
        "owner/name!",
    ] {
        assert!(!is_valid_repo(bad), "must reject {bad:?}");
    }
}

#[test]
fn target_validation_matches_upstream_early_exits() {
    let err = validate_target("", "").expect_err("must fail");
    assert_eq!(err, WatchGithubError::MissingTarget);
    assert_eq!(err.exit_code(), 2);
    assert_eq!(
        err.to_string(),
        "watch_github: one of --repo or --search is required"
    );
    let err = validate_target("bad repo!", "").expect_err("must fail");
    assert_eq!(
        err.to_string(),
        "watch_github: --repo must be owner/name (got 'bad repo!')"
    );
    assert_eq!(err.exit_code(), 2);
    assert!(validate_target("o/n", "").is_ok());
    assert!(validate_target("", "q").is_ok());
}

#[test]
fn scope_gate_lists_upstream_scopes() {
    assert!(is_valid_scope("issues"));
    assert!(is_valid_scope("pulls"));
    assert!(is_valid_scope("releases"));
    assert!(is_valid_scope("commits"));
    assert!(!is_valid_scope("tags"));
    assert!(!is_valid_scope(""));
}

#[test]
fn urls_match_upstream_branches_and_search_quoting() {
    assert_eq!(
        build_request_url("o/n", "issues", "", 30),
        "https://api.github.com/repos/o/n/issues?per_page=30&state=all"
    );
    assert_eq!(
        build_request_url("o/n", "pulls", "", 30),
        "https://api.github.com/repos/o/n/pulls?per_page=30&state=all"
    );
    assert_eq!(
        build_request_url("o/n", "releases", "", 30),
        "https://api.github.com/repos/o/n/releases?per_page=30&state=all"
    );
    assert_eq!(
        build_request_url("o/n", "commits", "", 30),
        "https://api.github.com/repos/o/n/commits?per_page=30"
    );
    assert_eq!(
        build_request_url("o/n", "issues", "repo:o/n hello/world", 10),
        "https://api.github.com/search/issues?q=repo%3Ao/n%20hello/world&per_page=10"
    );
    assert_eq!(items_path_for(""), None);
    assert_eq!(items_path_for("q"), Some("items"));
    // `quote(safe='/')`: slash stays, space and colon encode.
    assert_eq!(url_quote("a/b c:d"), "a/b%20c%3Ad");
}

#[test]
fn flatten_commit_splits_title_body_and_suffixes_author() {
    let data = json!({
        "sha": "abc123",
        "html_url": "https://github.com/o/n/commit/abc123",
        "author": {"login": "octo"},
        "commit": {
            "message": "Fix bug\n\nLonger body here\n",
            "author": {"name": "fallback", "date": "2026-01-01T00:00:00Z"}
        }
    });
    let flat = flatten_commit(&data);
    assert_eq!(flat.id, "abc123");
    assert_eq!(flat.title, "Fix bug  (octo)");
    assert_eq!(flat.url, "https://github.com/o/n/commit/abc123");
    assert_eq!(flat.body, "Longer body here");
    assert_eq!(flat.created_at.as_deref(), Some("2026-01-01T00:00:00Z"));
}

#[test]
fn flatten_commit_falls_back_to_commit_author_name_and_bare_title() {
    let data = json!({
        "sha": "def",
        "commit": {"message": "Solo", "author": {"name": "sam", "date": ""}}
    });
    let flat = flatten_commit(&data);
    assert_eq!(flat.title, "Solo  (sam)");
    assert_eq!(flat.url, "");
    let bare = json!({"sha": "g", "commit": {"message": "No author"}});
    assert_eq!(flatten_commit(&bare).title, "No author");
}

#[test]
fn flatten_issue_prefers_title_then_name_and_strips_body() {
    let data = json!({
        "id": 42,
        "title": "Bug",
        "name": "Release",
        "html_url": "https://github.com/o/n/issues/1",
        "url": "https://api.github.com/x",
        "body": "  hello  ",
        "state": "open",
        "user": {"login": "amy"},
        "created_at": "2026-02-02T00:00:00Z"
    });
    let flat = flatten_issue_or_release(&data);
    assert_eq!(flat.id, "42");
    assert_eq!(flat.title, "Bug");
    assert_eq!(flat.url, "https://github.com/o/n/issues/1");
    assert_eq!(flat.body, "hello");
    assert_eq!(flat.state.as_deref(), Some("open"));
    assert_eq!(flat.author.as_deref(), Some("amy"));
    // Empty title falls back to name; url falls back to `url`.
    let data = json!({"id": 7, "title": "", "name": "v1", "url": "https://u"});
    let flat = flatten_issue_or_release(&data);
    assert_eq!(flat.title, "v1");
    assert_eq!(flat.url, "https://u");
}

#[test]
fn decode_rejects_bad_utf8_and_bad_json() {
    let err = decode_json_bytes(b"\xff\xfe").expect_err("must fail");
    assert!(matches!(err, WatchGithubError::InvalidJson(_)));
    assert_eq!(err.exit_code(), 2);
    assert!(err
        .to_string()
        .starts_with("watch_github: response is not valid JSON: "));
    let err = decode_json_bytes(b"{nope").expect_err("must fail");
    assert!(matches!(err, WatchGithubError::InvalidJson(_)));
    assert_eq!(decode_json_bytes(br#"{"a":1}"#).unwrap(), json!({"a": 1}));
}

#[test]
fn type_names_and_id_spelling_match_python() {
    assert_eq!(json_type_name(&json!([1])), "list");
    assert_eq!(json_type_name(&json!({"a": 1})), "dict");
    assert_eq!(json_type_name(&json!("s")), "str");
    assert_eq!(json_type_name(&json!(true)), "bool");
    assert_eq!(json_type_name(&json!(1)), "int");
    assert_eq!(json_type_name(&json!(1.5)), "float");
    assert_eq!(json_type_name(&json!(null)), "NoneType");
    assert_eq!(id_string(&json!(null)), "None");
    assert_eq!(id_string(&json!(true)), "True");
    assert_eq!(id_string(&json!(42)), "42");
}

#[test]
fn extract_keeps_dicts_drops_empty_ids_and_checks_list_shape() {
    let data = json!([{"id": 1, "title": "A"}, "skip", 7, {"noid": true}]);
    let items = extract_flat_items(&data, None, false).expect("ok");
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].id, "1");
    // Search path drills into `items`.
    let data = json!({"items": [{"id": 9, "title": "S"}]});
    let items = extract_flat_items(&data, Some("items"), false).expect("ok");
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].title, "S");
    // Non-list (and missing path) report the Python type name.
    let err = extract_flat_items(&json!({"items": {"id": 1}}), Some("items"), false)
        .expect_err("must fail");
    assert_eq!(
        err.to_string(),
        "watch_github: expected a list of items; got dict"
    );
    assert_eq!(err.exit_code(), 2);
    let err =
        extract_flat_items(&json!({"other": []}), Some("items"), false).expect_err("must fail");
    assert_eq!(
        err.to_string(),
        "watch_github: expected a list of items; got NoneType"
    );
}

#[test]
fn first_run_records_baseline_and_emits_nothing() {
    let (_dir, mut wm) = temp_watermark("gh");
    assert!(wm.is_first_run());
    let batch = vec![
        item("a", "A", "https://x/a", ""),
        item("b", "B", "https://x/b", ""),
    ];
    assert_eq!(render_new_items(&batch, &mut wm, 20, false), "");
    assert!(!wm.is_first_run());
    assert_eq!(wm.seen().len(), 2);
    let next = vec![
        item("b", "B", "https://x/b", ""),
        item("c", "C", "https://x/c", ""),
    ];
    let out = render_new_items(&next, &mut wm, 20, false);
    assert!(out.contains("## C"));
    assert!(!out.contains("## B"));
}

#[test]
fn max_cap_limits_output_but_watermark_records_everything() {
    let (_dir, mut wm) = temp_watermark("cap");
    render_new_items(&[item("seen", "S", "https://x/s", "")], &mut wm, 20, false);
    let batch: Vec<WatchedItem> = (0..5)
        .map(|i| {
            item(
                &format!("n{i}"),
                &format!("T{i}"),
                &format!("https://x/{i}"),
                "",
            )
        })
        .collect();
    let fresh = {
        let all = wm.filter_new(&batch);
        assert_eq!(all.len(), 5);
        cap_new_items(all, 2)
    };
    assert_eq!(fresh.len(), 2);
    assert!(wm.filter_new(&batch).is_empty());
    assert_eq!(cap_new_items(batch.clone(), 0).len(), 5);
}

#[test]
fn markdown_format_matches_upstream_shape_and_empty_is_silent() {
    assert_eq!(format_items_as_markdown(&[], false), "");
    let items = vec![item("a", "Hello", "https://x/1", "Body line")];
    assert_eq!(
        format_items_as_markdown(&items, false),
        "## Hello\nhttps://x/1\n"
    );
    assert_eq!(
        format_items_as_markdown(&items, true),
        "## Hello\nhttps://x/1\n\nBody line\n"
    );
    assert_eq!(
        format_items_as_markdown(&[item("a", "", "", "")], false),
        "## (no title)\n"
    );
    let long = "x".repeat(MAX_BODY_CHARS + 50);
    let out = format_items_as_markdown(&[item("a", "T", "https://x", &long)], true);
    assert!(out.ends_with("…\n"));
}

#[test]
fn watermark_persists_across_loads() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().to_path_buf();
    let mut wm = Watermark::load_in_dir("persist", path.clone(), 500).expect("load");
    assert_eq!(
        render_new_items(&[item("a", "A", "https://x/a", "")], &mut wm, 20, false),
        ""
    );
    wm.save().expect("save");
    let mut wm2 = Watermark::load_in_dir("persist", path, 500).expect("reload");
    assert!(!wm2.is_first_run());
    let out = render_new_items(&[item("a", "A", "https://x/a", "")], &mut wm2, 20, false);
    assert_eq!(out, "");
}

#[test]
fn poll_bytes_dedups_and_renders_offline() {
    let (_dir, mut wm) = temp_watermark("poll");
    let raw = br#"[{"id":1,"title":"A"},{"id":2,"title":"B"}]"#;
    assert_eq!(poll_bytes(raw, None, false, &mut wm, 20, false).unwrap(), "");
    let raw2 = br#"[{"id":2,"title":"B"},{"id":3,"title":"C","html_url":"https://c"}]"#;
    assert_eq!(
        poll_bytes(raw2, None, false, &mut wm, 20, false).unwrap(),
        "## C\nhttps://c\n"
    );
}

#[test]
fn rejects_bad_watcher_names_like_upstream() {
    assert!(validate_watcher_name("gh-feed_1").is_ok());
    for bad in ["", "has space", "semi;colon", "slash/name"] {
        let err = validate_watcher_name(bad).expect_err("must reject");
        assert!(matches!(err, WatchGithubError::BadName(_)));
        assert_eq!(err.exit_code(), 2);
    }
}

#[test]
fn http_error_carries_exit_two_and_upstream_text() {
    let err = WatchGithubError::HttpStatus {
        status: 403,
        url: "https://api.github.com/x".to_string(),
    };
    assert_eq!(err.exit_code(), 2);
    assert_eq!(
        err.to_string(),
        "watch_github: HTTP 403 from https://api.github.com/x"
    );
    let err = WatchGithubError::Network("dns failed".to_string());
    assert_eq!(err.exit_code(), 2);
    assert_eq!(err.to_string(), "watch_github: network error: dns failed");
}

#[test]
fn watch_config_defaults_match_argparse() {
    let cfg = WatchConfig::new("gh", "o/n");
    assert_eq!(cfg.scope, "issues");
    assert_eq!(cfg.per_page, DEFAULT_PER_PAGE);
    assert_eq!(cfg.max_items, DEFAULT_MAX_ITEMS);
    assert!(!cfg.with_body);
    assert_eq!(cfg.timeout.as_secs_f64(), DEFAULT_TIMEOUT_SECS);
}
