//! Parity tests for `optional-skills/social-media/reddit-reading/scripts/reddit.py`
//! @ a6d60ed (311 LOC).
//!
//! Evidence tier: unit. Command: cargo test -p hermes-tools --test parity_reddit
//!
//! Upstream has no checked-in test file for this script; every case below is
//! derived from the pinned script body (docstring backends, `strip_html`,
//! `_reset_seconds`, `parse_thread_url`, `_post_from_api`,
//! `_flatten_comments`, `api_listing`/`api_thread` shaping, `_entries`/
//! `atom_thread` shaping, `render`, and the `main` argparse surface).

use std::collections::HashMap;
use std::sync::Mutex;

use serde_json::json;

use hermes_tools::reddit::{
    api_url, atom_thread_from_entries, atom_url, base64_encode, encode_params,
    entries_from_atom_xml, flatten_comments, oauth_credentials, parse_cli, parse_thread_url,
    post_from_api, posts_from_listing, py_take, quote_plus, render_atom_thread, render_doctor,
    render_listing, render_listing_row, render_thread, reset_seconds, strip_html, thread_from_api,
    time_param_for_sort, truncate_chars, user_child_to_comment_or_post, EitherPostOrComment,
    ANONYMOUS_THREAD_NOTE, BODY_TRUNC, LISTING_LIMIT_DEFAULT, OAUTH, SEARCH_SORT_DEFAULT,
    SEARCH_TIME_DEFAULT, SUB_SORT_DEFAULT, SUB_TIME_DEFAULT, THREAD_LIMIT_DEFAULT, TIMEOUT_SECS,
    USER_AGENT, WWW,
};

static ENV_LOCK: Mutex<()> = Mutex::new(());

fn headers(pairs: &[(&str, &str)]) -> HashMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

// ---------------------------------------------------------------------------
// constants + small helpers
// ---------------------------------------------------------------------------

#[test]
fn constants_match_upstream() {
    assert_eq!(
        USER_AGENT,
        "hermes-agent/1.0 (reddit-reading skill; +https://github.com/NousResearch/hermes-agent)"
    );
    assert_eq!(TIMEOUT_SECS, 25);
    assert_eq!(WWW, "https://www.reddit.com");
    assert_eq!(OAUTH, "https://oauth.reddit.com");
    assert_eq!(BODY_TRUNC, 4000);
    assert_eq!(SUB_SORT_DEFAULT, "hot");
    assert_eq!(SEARCH_SORT_DEFAULT, "relevance");
    assert_eq!(SUB_TIME_DEFAULT, "week");
    assert_eq!(SEARCH_TIME_DEFAULT, "all");
    assert_eq!(LISTING_LIMIT_DEFAULT, 15);
    assert_eq!(THREAD_LIMIT_DEFAULT, 40);
    assert!(ANONYMOUS_THREAD_NOTE.contains("REDDIT_CLIENT_ID/REDDIT_CLIENT_SECRET"));
}

#[test]
fn truncate_chars_counts_characters_not_bytes() {
    assert_eq!(truncate_chars("abcdef", 3), "abc");
    assert_eq!(truncate_chars("ab", 5), "ab");
    // Emoji are one Python char each.
    assert_eq!(truncate_chars("a💬b💬c", 3), "a💬b");
}

#[test]
fn py_take_matches_python_slice_for_comment_limits() {
    let items = vec![1, 2, 3, 4];
    assert_eq!(py_take(&items, 2), vec![1, 2]);
    assert_eq!(py_take(&items, 0), Vec::<i32>::new());
    assert_eq!(py_take(&items, 40), vec![1, 2, 3, 4]);
    // list[:-1] drops the last element.
    assert_eq!(py_take(&items, -1), vec![1, 2, 3]);
    assert_eq!(py_take(&items, -10), Vec::<i32>::new());
}

#[test]
fn quote_plus_and_encode_params_skip_none_like_urlencode() {
    assert_eq!(quote_plus("hermes agent"), "hermes+agent");
    assert_eq!(quote_plus("a/b?c"), "a%2Fb%3Fc");
    assert_eq!(quote_plus("~ok-_.x"), "~ok-_.x");
    let q = encode_params(&[
        ("q", Some("hermes agent".to_string())),
        ("restrict_sr", None),
    ]);
    assert_eq!(q, "q=hermes+agent");
}

#[test]
fn base64_encode_matches_basic_auth_vector() {
    // `echo -n "id:secret" | base64`.
    assert_eq!(base64_encode(b"id:secret"), "aWQ6c2VjcmV0");
    assert_eq!(base64_encode(b"f"), "Zg==");
    assert_eq!(base64_encode(b""), "");
}

#[test]
fn time_param_only_sent_for_top_sort() {
    assert_eq!(time_param_for_sort("top", "week"), Some("week".to_string()));
    assert_eq!(time_param_for_sort("hot", "week"), None);
    assert_eq!(time_param_for_sort("new", "day"), None);
}

#[test]
fn api_and_atom_urls_match_upstream_shapes() {
    let url = api_url(
        "/r/x/hot",
        &[("limit", Some("15".to_string())), ("t", None)],
    );
    assert_eq!(url, "https://oauth.reddit.com/r/x/hot?raw_json=1&limit=15");
    let url = atom_url(
        "/r/x/hot",
        &[("limit", Some("15".to_string())), ("t", None)],
    );
    assert_eq!(url, "https://www.reddit.com/r/x/hot.rss?limit=15");
}

// ---------------------------------------------------------------------------
// strip_html
// ---------------------------------------------------------------------------

#[test]
fn strip_html_none_and_empty_yield_empty() {
    assert_eq!(strip_html(None), "");
    assert_eq!(strip_html(Some("")), "");
}

#[test]
fn strip_html_removes_tags_footer_and_collapses_whitespace() {
    let raw = "<table><tr><td>Hello <b>world</b></td></tr></table> submitted by /u/someone [link] [comments]";
    assert_eq!(strip_html(Some(raw)), "Hello world");
    assert_eq!(strip_html(Some("a &amp; b")), "a & b");
    // Upstream `strip_html` (reddit.py:54-56) unescapes, strips tags once,
    // then unescapes again: &amp;lt; -> &lt; -> <, so the second pass yields <b>
    // and there is no second tag strip.
    assert_eq!(strip_html(Some("&amp;lt;b&amp;gt;")), "<b>");
    assert_eq!(strip_html(Some("a\n\t  b")), "a b");
}

// ---------------------------------------------------------------------------
// reset_seconds
// ---------------------------------------------------------------------------

#[test]
fn reset_seconds_prefers_ratelimit_header_then_retry_after() {
    assert_eq!(
        reset_seconds(&headers(&[("x-ratelimit-reset", "12.7")])),
        13
    );
    assert_eq!(reset_seconds(&headers(&[("retry-after", "5")])), 6);
    // First present key wins.
    assert_eq!(
        reset_seconds(&headers(&[
            ("x-ratelimit-reset", "3"),
            ("retry-after", "50")
        ])),
        4
    );
}

#[test]
fn reset_seconds_clamps_and_defaults_to_61() {
    assert_eq!(reset_seconds(&headers(&[])), 61);
    assert_eq!(
        reset_seconds(&headers(&[("x-ratelimit-reset", "bogus")])),
        61
    );
    assert_eq!(reset_seconds(&headers(&[("retry-after", "500")])), 120);
    assert_eq!(reset_seconds(&headers(&[("retry-after", "0")])), 1);
    // Case-insensitive like email.message.Message.get.
    assert_eq!(reset_seconds(&headers(&[("X-Ratelimit-Reset", "9")])), 10);
}

// ---------------------------------------------------------------------------
// parse_thread_url
// ---------------------------------------------------------------------------

#[test]
fn parse_thread_url_extracts_sub_and_id() {
    let (sub, id) =
        parse_thread_url("https://www.reddit.com/r/rust/comments/abc123/title_here/").unwrap();
    assert_eq!((sub.as_str(), id.as_str()), ("rust", "abc123"));
    // Query strings and old.reddit hosts still match (substring regex).
    let (sub, id) =
        parse_thread_url("https://old.reddit.com/r/LocalLLaMA/comments/XYZ789?sort=top").unwrap();
    assert_eq!((sub.as_str(), id.as_str()), ("LocalLLaMA", "XYZ789"));
}

#[test]
fn parse_thread_url_rejects_non_thread_urls() {
    let err = parse_thread_url("https://www.reddit.com/r/rust/").unwrap_err();
    assert_eq!(
        err.to_string(),
        "not a Reddit thread URL: https://www.reddit.com/r/rust/"
    );
}

// ---------------------------------------------------------------------------
// oauth_credentials
// ---------------------------------------------------------------------------

#[test]
fn oauth_credentials_need_both_vars() {
    let _guard = ENV_LOCK.lock().unwrap();
    std::env::set_var("REDDIT_CLIENT_ID", "id");
    std::env::set_var("REDDIT_CLIENT_SECRET", "secret");
    assert_eq!(
        oauth_credentials(),
        Some(("id".to_string(), "secret".to_string()))
    );
    std::env::remove_var("REDDIT_CLIENT_SECRET");
    assert_eq!(oauth_credentials(), None);
    std::env::set_var("REDDIT_CLIENT_SECRET", "secret");
    std::env::remove_var("REDDIT_CLIENT_ID");
    assert_eq!(oauth_credentials(), None);
    std::env::remove_var("REDDIT_CLIENT_SECRET");
}

// ---------------------------------------------------------------------------
// API shaping
// ---------------------------------------------------------------------------

#[test]
fn post_from_api_maps_fields_and_truncates_selftext() {
    let child = json!({
        "kind": "t3",
        "data": {
            "title": "T", "author": "u1", "subreddit": "rust",
            "score": 12, "num_comments": 3, "created_utc": 1700000000.0,
            "permalink": "/r/rust/comments/abc/t/", "url": "https://example.com/x",
            "is_self": false, "selftext": "hello"
        }
    });
    let post = post_from_api(&child).unwrap();
    assert_eq!(post.title.as_deref(), Some("T"));
    assert_eq!(post.author.as_deref(), Some("u1"));
    assert_eq!(post.subreddit.as_deref(), Some("rust"));
    assert_eq!(post.score, Some(12));
    assert_eq!(post.num_comments, Some(3));
    assert_eq!(post.created_utc, Some(1700000000.0));
    assert_eq!(
        post.url.as_deref(),
        Some("https://www.reddit.com/r/rust/comments/abc/t/")
    );
    assert_eq!(post.external_url.as_deref(), Some("https://example.com/x"));
    assert_eq!(post.body, "hello");

    // Self posts have no external URL; permalink wins over url.
    let child =
        json!({"data": {"is_self": true, "selftext": "x", "permalink": "/r/a/comments/1/t/"}});
    let post = post_from_api(&child).unwrap();
    assert_eq!(post.external_url, None);
    assert_eq!(
        post.url.as_deref(),
        Some("https://www.reddit.com/r/a/comments/1/t/")
    );

    // Bodies truncate at 4000 chars.
    let long = "y".repeat(5000);
    let child = json!({"data": {"selftext": long}});
    assert_eq!(post_from_api(&child).unwrap().body.len(), 4000);
}

#[test]
fn posts_from_listing_keeps_only_t3() {
    let data = json!({"data": {"children": [
        {"kind": "t3", "data": {"title": "keep", "selftext": ""}},
        {"kind": "t1", "data": {"body": "skip"}},
        {"kind": "more", "data": {}},
    ]}});
    let posts = posts_from_listing(&data).unwrap();
    assert_eq!(posts.len(), 1);
    assert_eq!(posts[0].title.as_deref(), Some("keep"));
}

#[test]
fn flatten_comments_recurses_depth_and_skips_kinds() {
    let children = json!([
        {"kind": "t3", "data": {"title": "not a comment"}},
        {"kind": "t1", "data": {
            "author": "a", "score": 5, "created_utc": 1.0, "body": "top",
            "permalink": "/r/x/comments/1/a/b/",
            "replies": {"data": {"children": [
                {"kind": "t1", "data": {
                    "author": "b", "score": 2, "created_utc": 2.0,
                    "body": "nested", "replies": ""
                }}
            ]}}
        }},
    ]);
    let flat = flatten_comments(&children);
    assert_eq!(flat.len(), 2);
    assert_eq!(flat[0].author.as_deref(), Some("a"));
    assert_eq!(flat[0].depth, 0);
    assert_eq!(
        flat[0].url.as_deref(),
        Some("https://www.reddit.com/r/x/comments/1/a/b/")
    );
    assert_eq!(flat[1].author.as_deref(), Some("b"));
    assert_eq!(flat[1].depth, 1);
    assert_eq!(flat[1].body, "nested");
}

#[test]
fn thread_from_api_splits_post_and_limited_comments() {
    let data = json!([
        {"data": {"children": [{"kind": "t3", "data": {"title": "P", "selftext": "b", "permalink": "/r/s/comments/1/p/"}}]}},
        {"data": {"children": [
            {"kind": "t1", "data": {"author": "a", "body": "one", "replies": ""}},
            {"kind": "t1", "data": {"author": "b", "body": "two", "replies": ""}},
        ]}},
    ]);
    let (post, comments) = thread_from_api(&data, 1).unwrap();
    assert_eq!(post.title.as_deref(), Some("P"));
    assert_eq!(comments.len(), 1);
    assert_eq!(comments[0].author.as_deref(), Some("a"));
}

#[test]
fn user_child_routes_t3_to_post_and_t1_to_comment() {
    let post_child = json!({"kind": "t3", "data": {"title": "T", "selftext": ""}});
    assert!(matches!(
        user_child_to_comment_or_post(&post_child).unwrap(),
        EitherPostOrComment::Post(_)
    ));
    let comment_child = json!({"kind": "t1", "data": {"author": "a", "body": "hi", "replies": ""}});
    let mapped = user_child_to_comment_or_post(&comment_child).unwrap();
    match mapped {
        EitherPostOrComment::Comment(c) => assert_eq!(c.author.as_deref(), Some("a")),
        EitherPostOrComment::Post(_) => panic!("t1 must map to a comment"),
    }
}

// ---------------------------------------------------------------------------
// Atom shaping
// ---------------------------------------------------------------------------

const SAMPLE_FEED: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<feed xmlns="http://www.w3.org/2005/Atom">
<entry><title>First &amp; post</title><author><name>/u/alice</name></author>
<updated>2026-01-01T00:00:00+00:00</updated>
<link href="https://www.reddit.com/r/x/comments/1/first/"/>
<content type="html">&lt;table&gt;&lt;tr&gt;&lt;td&gt;body one&lt;/td&gt;&lt;/tr&gt;&lt;/table&gt;</content></entry>
<entry><title>comment</title><author><name></name></author>
<updated>2026-01-01T01:00:00+00:00</updated>
<link href="https://www.reddit.com/r/x/comments/1/first/c/"/>
<content type="html">reply body</content></entry>
</feed>"#;

#[test]
fn entries_from_atom_xml_strips_html_and_author_prefix() {
    let entries = entries_from_atom_xml(SAMPLE_FEED).unwrap();
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].title, "First & post");
    assert_eq!(entries[0].author.as_deref(), Some("alice"));
    assert_eq!(
        entries[0].created.as_deref(),
        Some("2026-01-01T00:00:00+00:00")
    );
    assert_eq!(
        entries[0].url.as_deref(),
        Some("https://www.reddit.com/r/x/comments/1/first/")
    );
    assert_eq!(entries[0].body, "body one");
    // Empty author becomes None (upstream `or None`).
    assert_eq!(entries[1].author, None);
    assert_eq!(entries[1].body, "reply body");
}

#[test]
fn atom_thread_needs_at_least_one_entry() {
    assert!(atom_thread_from_entries(&[]).is_err());
    let entries = entries_from_atom_xml(SAMPLE_FEED).unwrap();
    let (post, comments) = atom_thread_from_entries(&entries).unwrap();
    assert_eq!(post.title, "First & post");
    assert_eq!(comments.len(), 1);
}

// ---------------------------------------------------------------------------
// rendering
// ---------------------------------------------------------------------------

#[test]
fn render_listing_row_matches_upstream_shape() {
    let row = render_listing_row(
        Some("T"),
        "body text here",
        Some(12),
        Some(3),
        Some("u1"),
        Some("https://u"),
    );
    assert_eq!(row, "- T ↑12 💬3  — u/u1\n  https://u\n  body text here");
    // No score/comments renders without markers; title falls back to body head.
    let row = render_listing_row(None, "hello world", None, None, Some("a"), Some("u"));
    assert_eq!(row, "- hello world  — u/a\n  u");
    assert_eq!(render_listing(&[]), "(no results)");
    assert_eq!(render_listing(&["- x".to_string()]), "- x");
}

#[test]
fn render_thread_indents_nested_comments_and_marks_unknown_scores() {
    let comments = vec![hermes_tools::reddit::RedditComment {
        author: Some("bob".to_string()),
        score: None,
        depth: 1,
        created_utc: None,
        created: None,
        body: "hi".to_string(),
        url: None,
    }];
    let text = render_thread(
        Some("T"),
        Some("op"),
        Some(7),
        Some("https://post"),
        "post body",
        &comments,
        None,
    );
    assert!(text.starts_with("# T  — u/op  score=7  https://post"));
    assert!(text.contains("  - u/bob (score ?): hi"));
    let atom = entries_from_atom_xml(SAMPLE_FEED).unwrap();
    let text = render_atom_thread(&atom[0], &atom[1..], Some(ANONYMOUS_THREAD_NOTE));
    assert!(text.contains("score=?"));
    assert!(text.contains("[anonymous feed:"));
}

#[test]
fn render_doctor_joins_k_v_lines_in_order() {
    let text = render_doctor(&[
        ("active_backend", "anonymous-atom".to_string()),
        ("anonymous_feed", "ok".to_string()),
    ]);
    assert_eq!(text, "active_backend: anonymous-atom\nanonymous_feed: ok");
}

// ---------------------------------------------------------------------------
// CLI parsing
// ---------------------------------------------------------------------------

fn argv(words: &[&str]) -> Vec<String> {
    words.iter().map(|s| s.to_string()).collect()
}

#[test]
fn parse_cli_defaults_and_json_flag() {
    let a = parse_cli(&argv(&["sub", "LocalLLaMA"])).unwrap();
    assert!(!a.json);
    match a.command {
        hermes_tools::reddit::RedditCommand::Sub {
            name,
            sort,
            time,
            limit,
        } => {
            assert_eq!(
                (name.as_str(), sort.as_str(), time.as_str(), limit),
                ("LocalLLaMA", "hot", "week", 15)
            );
        }
        _ => panic!("wrong command"),
    }
    let a = parse_cli(&argv(&[
        "--json",
        "thread",
        "https://www.reddit.com/r/x/comments/abc123/t/",
        "--limit",
        "5",
    ]))
    .unwrap();
    assert!(a.json);
    match a.command {
        hermes_tools::reddit::RedditCommand::Thread { url, limit } => {
            assert_eq!(limit, 5);
            assert!(url.contains("abc123"));
        }
        _ => panic!("wrong command"),
    }
    let a = parse_cli(&argv(&[
        "search",
        "hermes agent",
        "--sub",
        "x",
        "--sort",
        "top",
    ]))
    .unwrap();
    match a.command {
        hermes_tools::reddit::RedditCommand::Search {
            query,
            sub,
            sort,
            time,
            limit,
        } => {
            assert_eq!(query, "hermes agent");
            assert_eq!(sub.as_deref(), Some("x"));
            assert_eq!(sort, "top");
            assert_eq!(time, "all");
            assert_eq!(limit, 15);
        }
        _ => panic!("wrong command"),
    }
    let a = parse_cli(&argv(&["user", "spez", "--limit", "7"])).unwrap();
    match a.command {
        hermes_tools::reddit::RedditCommand::User { name, limit } => {
            assert_eq!((name.as_str(), limit), ("spez", 7));
        }
        _ => panic!("wrong command"),
    }
    assert!(matches!(
        parse_cli(&argv(&["doctor"])).unwrap().command,
        hermes_tools::reddit::RedditCommand::Doctor
    ));
}

#[test]
fn parse_cli_rejects_bad_choices_and_missing_positionals() {
    assert!(parse_cli(&argv(&["sub", "x", "--sort", "nope"])).is_err());
    assert!(parse_cli(&argv(&["search", "q", "--sort", "hot"])).is_err());
    assert!(parse_cli(&argv(&["sub"])).is_err());
    assert!(parse_cli(&argv(&["frobnicate"])).is_err());
    assert!(parse_cli(&argv(&["doctor", "--limit", "1"])).is_err());
}
