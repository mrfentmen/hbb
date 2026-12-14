//! Parity oracles for
//! `optional-skills/devops/watchers/scripts/watch_rss.py` @ a6d60ed.
//! Upstream has no dedicated test file; the contract is the script plus
//! `_watermark.py` (baseline/filter/cap/format/exit-2 mapping).

use hermes_tools::watch_rss::{
    cap_new_items, format_items_as_markdown, parse_feed, render_new_items, validate_watcher_name,
    FeedItem, WatchConfig, WatchRssError, Watermark,
};

fn item(id: &str, title: &str, url: &str, summary: &str) -> FeedItem {
    FeedItem::new(id, title, url, summary)
}

fn temp_watermark(name: &str) -> (tempfile::TempDir, Watermark) {
    let dir = tempfile::tempdir().expect("tempdir");
    let wm =
        Watermark::load_in_dir(name, dir.path().to_path_buf(), hermes_tools::watch_rss::MAX_SEEN_IDS)
            .expect("load");
    (dir, wm)
}

#[test]
fn parses_rss_items_with_guid_title_link_and_description() {
    let xml = br#"<?xml version="1.0"?><rss version="2.0"><channel>
      <item><guid>abc</guid><title>Hello</title><link>https://ex.test/1</link>
      <description>Body text</description></item>
    </channel></rss>"#;
    let entries = parse_feed(xml).expect("parse");
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].id, "abc");
    assert_eq!(entries[0].title, "Hello");
    assert_eq!(entries[0].url, "https://ex.test/1");
    assert_eq!(entries[0].summary, "Body text");
}

#[test]
fn parses_atom_entries_with_id_href_and_summary() {
    let xml = br#"<?xml version="1.0"?><feed xmlns="http://www.w3.org/2005/Atom">
      <entry><id>urn:1</id><title>Atom title</title>
      <link href="https://ex.test/a"/><summary>Sum</summary></entry>
    </feed>"#;
    let entries = parse_feed(xml).expect("parse");
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].id, "urn:1");
    assert_eq!(entries[0].url, "https://ex.test/a");
    assert_eq!(entries[0].summary, "Sum");
}

#[test]
fn guid_falls_back_to_link_and_skips_entries_with_no_identity() {
    let xml = br#"<rss><channel>
      <item><title>No guid</title><link>https://ex.test/fallback</link></item>
      <item><title>Ghost</title></item>
    </channel></rss>"#;
    let entries = parse_feed(xml).expect("parse");
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].id, "https://ex.test/fallback");
}

#[test]
fn invalid_xml_maps_to_typed_error_and_exit_two() {
    let err = parse_feed(b"<rss><unclosed>").expect_err("must fail");
    assert!(matches!(err, WatchRssError::InvalidXml(_)));
    assert_eq!(err.exit_code(), 2);
    assert!(err.to_string().starts_with("watch_rss: invalid XML:"));
}

#[test]
fn first_run_records_baseline_and_emits_nothing() {
    let (_dir, mut wm) = temp_watermark("hn");
    assert!(wm.is_first_run());
    let batch = vec![item("a", "A", "https://ex.test/a", ""), item("b", "B", "https://ex.test/b", "")];
    let out = render_new_items(&batch, &mut wm, 10, false);
    assert_eq!(out, "");
    assert!(!wm.is_first_run());
    assert_eq!(wm.seen().len(), 2);
    // Second tick emits only unseen ids.
    let next = vec![item("b", "B", "https://ex.test/b", ""), item("c", "C", "https://ex.test/c", "")];
    let out = render_new_items(&next, &mut wm, 10, false);
    assert!(out.contains("## C"));
    assert!(!out.contains("## B"));
}

#[test]
fn max_cap_limits_output_but_watermark_records_everything() {
    let (_dir, mut wm) = temp_watermark("cap");
    // Baseline first.
    render_new_items(&[item("seen", "S", "https://ex.test/s", "")], &mut wm, 10, false);
    let batch: Vec<FeedItem> = (0..5)
        .map(|i| item(&format!("n{i}"), &format!("T{i}"), &format!("https://ex.test/{i}"), ""))
        .collect();
    let fresh = {
        let all = wm.filter_new(&batch);
        assert_eq!(all.len(), 5);
        cap_new_items(all, 2)
    };
    assert_eq!(fresh.len(), 2);
    // Watermark recorded all five, so a repeat emits nothing.
    let again = wm.filter_new(&batch);
    assert!(again.is_empty());
}

#[test]
fn markdown_format_matches_upstream_shape_and_empty_is_silent() {
    assert_eq!(format_items_as_markdown(&[], false), "");
    let items = vec![item("a", "Hello", "https://ex.test/1", "Body line")];
    assert_eq!(
        format_items_as_markdown(&items, false),
        "## Hello\nhttps://ex.test/1\n"
    );
    assert_eq!(
        format_items_as_markdown(&items, true),
        "## Hello\nhttps://ex.test/1\n\nBody line\n"
    );
    let long = "x".repeat(600);
    let out = format_items_as_markdown(&[item("a", "T", "https://ex.test/1", &long)], true);
    assert!(out.ends_with("…\n"));
    assert!(out.len() < long.len() + 100);
}

#[test]
fn rejects_bad_watcher_names_like_upstream() {
    assert!(validate_watcher_name("hn-feed_1").is_ok());
    for bad in ["", "has space", "semi;colon", "slash/name"] {
        let err = validate_watcher_name(bad).expect_err("must reject");
        assert!(matches!(err, WatchRssError::BadName(_)));
        assert_eq!(err.exit_code(), 2);
    }
}

#[test]
fn http_and_network_errors_carry_exit_two_and_upstream_text() {
    let http = WatchRssError::HttpStatus {
        status: 503,
        url: "https://ex.test/rss".to_string(),
    };
    assert_eq!(http.exit_code(), 2);
    assert_eq!(http.to_string(), "watch_rss: HTTP 503 from https://ex.test/rss");
    let net = WatchRssError::Network("dns failed".to_string());
    assert_eq!(net.exit_code(), 2);
    assert_eq!(net.to_string(), "watch_rss: network error: dns failed");
}

#[test]
fn watch_config_defaults_match_argparse() {
    let cfg = WatchConfig::new("hn", "https://ex.test/rss");
    assert_eq!(cfg.max_items, 10);
    assert!(!cfg.with_summary);
    assert_eq!(cfg.timeout.as_secs_f64(), 20.0);
}
