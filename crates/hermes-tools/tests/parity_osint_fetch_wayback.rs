//! Parity oracles for
//! `optional-skills/research/osint-investigation/scripts/fetch_wayback.py`
//! @ a6d60ed (142 lines).
//!
//! Upstream ships no dedicated test file; every case below is derived from
//! the module body (`fetch`, `main`, `_http.get_json` via `get`) and the
//! `wayback.md` reference. No executable check is run by the agent:
//! `cargo test` is deferred to CI.
//!
//! `src/lib.rs` declarations route through the owning lane, so this test
//! includes the source directly instead of editing it.

// `src/lib.rs` is owned by another lane; include the module directly.
#[path = "../src/osint_fetch_wayback.rs"]
mod osint_fetch_wayback;

use osint_fetch_wayback::{
    BASE, COLUMNS, DEFAULT_UA, FetchWaybackParams, VALID_MATCH_TYPES, build_cdx_url,
    captures_to_csv, format_csv, format_wrote_message, format_zero_captures_message,
    is_valid_match_type, normalize_date_arg, python_repr, rows_from_payload, user_agent,
    wayback_url_for, write_capture_csv,
};
use serde_json::json;
use std::path::PathBuf;

fn params<'a>(
    url_or_host: &'a str,
    match_type: &'a str,
    limit: i64,
) -> FetchWaybackParams<'a> {
    FetchWaybackParams {
        url_or_host,
        match_type,
        from_date: None,
        to_date: None,
        status: None,
        mime: None,
        collapse: None,
        limit,
    }
}

fn tmp_path(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!(
        "hermes_wayback_{}_{}",
        std::process::id(),
        name
    ))
}

#[test]
fn base_and_columns_match_upstream() {
    assert_eq!(BASE, "https://web.archive.org/cdx/search/cdx");
    assert_eq!(
        COLUMNS,
        [
            "url",
            "timestamp",
            "wayback_url",
            "mimetype",
            "status",
            "digest",
            "length"
        ]
    );
    assert_eq!(
        DEFAULT_UA,
        "hermes-osint-investigation/0.2 (+https://github.com/NousResearch/hermes-agent; set HERMES_OSINT_UA env var to identify yourself per Wikimedia / SEC fair-use guidance)"
    );
}

#[test]
fn match_type_choices_match_argparse() {
    assert_eq!(VALID_MATCH_TYPES, ["exact", "prefix", "host", "domain"]);
    assert!(is_valid_match_type("exact"));
    assert!(is_valid_match_type("prefix"));
    assert!(is_valid_match_type("host"));
    assert!(is_valid_match_type("domain"));
    assert!(!is_valid_match_type("fuzzy"));
    assert!(!is_valid_match_type(""));
}

#[test]
fn minimal_url_has_inserted_param_order() {
    let url = build_cdx_url(&params("https://example.com/page", "exact", 200));
    assert_eq!(
        url,
        "https://web.archive.org/cdx/search/cdx?url=https%3A%2F%2Fexample.com%2Fpage&matchType=exact&output=json&limit=200"
    );
}

#[test]
fn dates_strip_dashes_like_upstream_replace() {
    let mut p = params("example.com", "host", 200);
    p.from_date = Some("2020-01-01");
    p.to_date = Some("2023-12-31");
    let url = build_cdx_url(&p);
    assert!(url.contains("from=20200101"));
    assert!(url.contains("to=20231231"));
    assert!(!url.contains("2020-01-01"));
    assert_eq!(normalize_date_arg("2020-01-01"), "20200101");
}

#[test]
fn status_filter_uses_statuscode_key() {
    let mut p = params("example.com", "host", 50);
    p.status = Some("200");
    let url = build_cdx_url(&p);
    assert!(url.contains("filter=statuscode%3A200"));
}

#[test]
fn mime_filter_overwrites_status_filter_upstream_bug() {
    // fetch_wayback.py sets params["filter"] twice; the second assignment
    // wins, so status is dropped when mime is also present.
    let mut p = params("example.com", "host", 200);
    p.status = Some("200");
    p.mime = Some("text/html");
    let url = build_cdx_url(&p);
    assert!(url.contains("filter=mimetype%3Atext%2Fhtml"));
    assert!(!url.contains("statuscode"));
}

#[test]
fn collapse_and_limit_round_trip() {
    let mut p = params("example.com", "domain", 10);
    p.collapse = Some("digest");
    let url = build_cdx_url(&p);
    assert!(url.contains("collapse=digest"));
    assert!(url.contains("limit=10"));
    assert!(url.contains("matchType=domain"));
}

#[test]
fn query_values_use_quote_plus() {
    let mut p = params("example.com", "host", 200);
    p.mime = Some("text/html");
    let url = build_cdx_url(&p);
    // `/` is %2F, `:` is %3A; a space would become `+`.
    assert!(url.contains("mimetype%3Atext%2Fhtml"));
    let spaced = build_cdx_url(&params("a b", "exact", 1));
    assert!(spaced.contains("url=a+b"));
}

#[test]
fn empty_and_header_only_payloads_yield_no_rows() {
    assert!(rows_from_payload(&json!([])).is_empty());
    assert!(rows_from_payload(&json!({})).is_empty());
    assert!(rows_from_payload(&json!(null)).is_empty());
    assert!(
        rows_from_payload(&json!([["timestamp", "original"]])).is_empty()
    );
    assert!(rows_from_payload(&json!("oops")).is_empty());
}

#[test]
fn rows_map_cdx_header_to_csv_columns() {
    let payload = json!([
        ["urlkey", "timestamp", "original", "mimetype", "statuscode", "digest", "length"],
        [
            "com,example)/page",
            "20230102030405",
            "https://example.com/page",
            "text/html",
            "200",
            "ABC123",
            "4567"
        ]
    ]);
    let rows = rows_from_payload(&payload);
    assert_eq!(rows.len(), 1);
    let row = &rows[0];
    assert_eq!(row.url, "https://example.com/page");
    assert_eq!(row.timestamp, "20230102030405");
    assert_eq!(
        row.wayback_url,
        "https://web.archive.org/web/20230102030405/https://example.com/page"
    );
    assert_eq!(row.mimetype, "text/html");
    assert_eq!(row.status, "200");
    assert_eq!(row.digest, "ABC123");
    assert_eq!(row.length, "4567");
}

#[test]
fn wayback_url_is_empty_without_both_parts() {
    assert_eq!(wayback_url_for("", "https://example.com"), "");
    assert_eq!(wayback_url_for("20230102030405", ""), "");
    assert_eq!(wayback_url_for("", ""), "");
    assert_eq!(
        wayback_url_for("20230102030405", "https://example.com"),
        "https://web.archive.org/web/20230102030405/https://example.com"
    );
}

#[test]
fn missing_columns_read_as_empty_strings() {
    let payload = json!([
        ["timestamp", "original"],
        ["20230102030405", "https://example.com/page"]
    ]);
    let rows = rows_from_payload(&payload);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].mimetype, "");
    assert_eq!(rows[0].status, "");
    assert_eq!(rows[0].digest, "");
    assert_eq!(rows[0].length, "");
    assert_eq!(
        rows[0].wayback_url,
        "https://web.archive.org/web/20230102030405/https://example.com/page"
    );
}

#[test]
fn short_rows_read_missing_cells_as_empty() {
    let payload = json!([
        ["timestamp", "original", "mimetype", "statuscode"],
        ["20230102030405"]
    ]);
    let rows = rows_from_payload(&payload);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].timestamp, "20230102030405");
    assert_eq!(rows[0].url, "");
    assert_eq!(rows[0].wayback_url, "");
    assert_eq!(rows[0].mimetype, "");
    assert_eq!(rows[0].status, "");
}

#[test]
fn header_order_does_not_matter() {
    let payload = json!([
        ["original", "digest", "timestamp", "statuscode", "mimetype", "length"],
        ["https://example.com/", "D1", "20200101000000", "404", "text/html", "12"]
    ]);
    let rows = rows_from_payload(&payload);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].url, "https://example.com/");
    assert_eq!(rows[0].status, "404");
    assert_eq!(rows[0].digest, "D1");
}

#[test]
fn csv_header_uses_crlf_like_dictwriter() {
    let text = format_csv(&[]);
    assert_eq!(text, "url,timestamp,wayback_url,mimetype,status,digest,length\r\n");
}

#[test]
fn csv_quotes_minimal_like_python() {
    let payload = json!([
        ["timestamp", "original", "mimetype", "statuscode", "digest", "length"],
        ["20230102030405", "https://example.com/a,b", "text/html", "200", "D\"Q", "7"]
    ]);
    let rows = rows_from_payload(&payload);
    let text = format_csv(&rows);
    assert!(text.contains("\"https://example.com/a,b\""));
    assert!(text.contains("\"D\"\"Q\""));
}

#[test]
fn write_creates_missing_parents_and_round_trips() {
    let dir = tmp_path("parents");
    let out = dir.join("nested").join("wb.csv");
    let _ = std::fs::remove_dir_all(&dir);
    let payload = json!([
        ["timestamp", "original", "mimetype", "statuscode", "digest", "length"],
        ["20230102030405", "https://example.com/", "text/html", "200", "D1", "100"]
    ]);
    let count = captures_to_csv(&payload, &out).unwrap();
    assert_eq!(count, 1);
    let text = std::fs::read_to_string(&out).unwrap();
    assert!(text.starts_with("url,timestamp,wayback_url,mimetype,status,digest,length\r\n"));
    assert!(text.contains("https://example.com/"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn empty_payload_still_writes_header() {
    let out = tmp_path("empty.csv");
    let _ = std::fs::remove_file(&out);
    let count = captures_to_csv(&json!([]), &out).unwrap();
    assert_eq!(count, 0);
    let text = std::fs::read_to_string(&out).unwrap();
    assert_eq!(text, "url,timestamp,wayback_url,mimetype,status,digest,length\r\n");
    let _ = std::fs::remove_file(&out);
}

#[test]
fn write_capture_csv_overwrites_existing_file() {
    let out = tmp_path("overwrite.csv");
    std::fs::write(&out, "stale").unwrap();
    write_capture_csv(&out, &[]).unwrap();
    let text = std::fs::read_to_string(&out).unwrap();
    assert_eq!(text, "url,timestamp,wayback_url,mimetype,status,digest,length\r\n");
    let _ = std::fs::remove_file(&out);
}

#[test]
fn zero_capture_and_wrote_messages_match_upstream() {
    assert_eq!(
        format_zero_captures_message("example.com", "host"),
        "Wayback Machine: 0 captures for 'example.com' matchType=host."
    );
    assert_eq!(
        format_wrote_message(3, "data/wb.csv"),
        "Wrote 3 Wayback capture rows to data/wb.csv"
    );
    assert_eq!(python_repr("example.com"), "'example.com'");
}

#[test]
fn user_agent_prefers_env_with_default_fallback() {
    let saved = std::env::var("HERMES_OSINT_UA").ok();
    unsafe {
        std::env::remove_var("HERMES_OSINT_UA");
    }
    assert_eq!(user_agent(), DEFAULT_UA);
    unsafe {
        std::env::set_var("HERMES_OSINT_UA", "test-agent/1.0");
    }
    assert_eq!(user_agent(), "test-agent/1.0");
    unsafe {
        std::env::set_var("HERMES_OSINT_UA", "");
    }
    assert_eq!(user_agent(), DEFAULT_UA);
    unsafe {
        match saved {
            Some(value) => std::env::set_var("HERMES_OSINT_UA", value),
            None => std::env::remove_var("HERMES_OSINT_UA"),
        }
    }
}
