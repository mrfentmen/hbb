//! Parity tests for
//! `optional-skills/research/osint-investigation/scripts/fetch_courtlistener.py`
//! @ a6d60ed.
//!
//! Oracle: source-as-oracle (the upstream script ships no dedicated test
//! file). Every expectation below is derived line-by-line from the 149-LOC
//! upstream `fetch` / mapping / CSV block: type-code mapping with
//! pass-through, initial-URL parameter order and `quote_plus` encoding,
//! per-record `or`-chain fallbacks, date `[:10]`, citation list join,
//! snippet newline-flatten + 500-char cap, relative-URL rooting, pagination
//! via `next` with `limit`, per-page error swallow, header-only CSV on zero
//! rows, and the exact stderr/stdout wordings.

use std::collections::VecDeque;
use std::path::PathBuf;

use hermes_tools::osint_fetch_courtlistener::{
    auth_header_value, build_initial_url, empty_results_message, encode_query_value,
    escape_csv_field, fetch_with_get_json, map_record, render_csv, search_type_code,
    write_rows_csv, wrote_message, BASE, COLUMNS, SEARCH_TYPES,
};
use serde_json::{json, Value};

/// `SEARCH_TYPES` keeps the upstream five names in order.
#[test]
fn search_type_table_shape() {
    assert_eq!(
        SEARCH_TYPES,
        &[
            ("opinions", "o"),
            ("dockets", "r"),
            ("oral", "oa"),
            ("people", "p"),
            ("recap", "r"),
        ]
    );
}

/// Known names map; unknown values pass through as the v4 code.
#[test]
fn search_type_code_mapping_and_passthrough() {
    assert_eq!(search_type_code("opinions"), "o");
    assert_eq!(search_type_code("dockets"), "r");
    assert_eq!(search_type_code("oral"), "oa");
    assert_eq!(search_type_code("people"), "p");
    assert_eq!(search_type_code("recap"), "r");
    assert_eq!(search_type_code("o"), "o");
    assert_eq!(search_type_code("custom-type"), "custom-type");
}

/// `quote_plus` encoding: alphanumerics and `-_.~` kept, space → `+`.
#[test]
fn query_value_encoding_matches_urlencode() {
    assert_eq!(encode_query_value("Smith v. Jones"), "Smith+v.+Jones");
    assert_eq!(encode_query_value("a/b&c=d"), "a%2Fb%26c%3Dd");
    assert_eq!(encode_query_value("nysd"), "nysd");
}

/// Initial URL keeps upstream parameter order and encodes values.
#[test]
fn initial_url_parameter_order_and_encoding() {
    let url = build_initial_url("Smith v. Jones", "opinions", Some("nysd"), Some("2020-01-01"), None);
    assert!(url.starts_with(&format!("{BASE}?")), "{url}");
    let query = url.split_once('?').unwrap().1;
    let parts: Vec<&str> = query.split('&').collect();
    assert_eq!(parts[0], "q=Smith+v.+Jones");
    assert_eq!(parts[1], "type=o");
    assert_eq!(parts[2], "court=nysd");
    assert_eq!(parts[3], "filed_after=2020-01-01");
    assert_eq!(parts.len(), 4);
}

/// Optional filters are omitted when unset; unknown types pass through.
#[test]
fn initial_url_omits_unset_filters() {
    let url = build_initial_url("q", "custom", None, None, Some("2021-12-31"));
    assert_eq!(
        url,
        format!("{BASE}?q=q&type=custom&filed_before=2021-12-31")
    );
}

/// Full record mapping: camelCase wins, dates truncate, citations join.
#[test]
fn map_record_full_camel_case() {
    let raw = json!({
        "caseName": "Smith v. Jones",
        "court": "SDNY",
        "court_id": "nysd",
        "dateFiled": "2020-05-01T00:00:00Z",
        "docketNumber": "1:20-cv-123",
        "judge": "Hon. X",
        "citation": ["1 F. Supp. 1", "2 F. Supp. 2"],
        "snippet": "line1\nline2",
        "absolute_url": "/opinion/1/smith-v-jones/",
    });
    let row = map_record(&raw, "opinions");
    assert_eq!(row.case_name, "Smith v. Jones");
    assert_eq!(row.court, "SDNY");
    assert_eq!(row.court_id, "nysd");
    assert_eq!(row.date_filed, "2020-05-01");
    assert_eq!(row.docket_number, "1:20-cv-123");
    assert_eq!(row.judge, "Hon. X");
    assert_eq!(row.citation, "1 F. Supp. 1; 2 F. Supp. 2");
    assert_eq!(row.result_type, "opinions");
    assert_eq!(row.snippet, "line1 line2");
    assert_eq!(
        row.absolute_url,
        "https://www.courtlistener.com/opinion/1/smith-v-jones/"
    );
}

/// snake_case fallbacks and `or ""` empties.
#[test]
fn map_record_snake_case_fallbacks_and_empties() {
    let raw = json!({
        "case_name": "Fallback",
        "date_filed": "2019-11-30",
        "docket_number": "9:19-cv-9",
        "citation": "Single cite",
        "absolute_url": "https://example.com/x",
    });
    let row = map_record(&raw, "dockets");
    assert_eq!(row.case_name, "Fallback");
    assert_eq!(row.court, "");
    assert_eq!(row.court_id, "");
    assert_eq!(row.date_filed, "2019-11-30");
    assert_eq!(row.docket_number, "9:19-cv-9");
    assert_eq!(row.judge, "");
    assert_eq!(row.citation, "Single cite");
    assert_eq!(row.result_type, "dockets");
    assert_eq!(row.absolute_url, "https://example.com/x");
}

/// Missing citation / URL / snippet degrade to `""`, not nulls.
#[test]
fn map_record_missing_fields_are_empty() {
    let row = map_record(&json!({}), "oral");
    assert_eq!(row.case_name, "");
    assert_eq!(row.citation, "");
    assert_eq!(row.snippet, "");
    assert_eq!(row.absolute_url, "");
    assert_eq!(row.result_type, "oral");
}

/// Snippet keeps only `\n` → space and caps at 500 chars.
#[test]
fn map_record_snippet_truncation() {
    let long = format!("a\n{}", "b".repeat(600));
    let row = map_record(&json!({"snippet": long}), "opinions");
    assert_eq!(row.snippet.len(), 500);
    assert!(!row.snippet.contains('\n'));
    assert!(row.snippet.starts_with("a b"));
}

/// Minimal CSV quoting: commas, quotes, and newlines quote; `"` doubles.
#[test]
fn csv_field_quoting_is_minimal() {
    assert_eq!(escape_csv_field("plain"), "plain");
    assert_eq!(escape_csv_field("a,b"), "\"a,b\"");
    assert_eq!(escape_csv_field("say \"hi\""), "\"say \"\"hi\"\"\"");
    assert_eq!(escape_csv_field("l1\nl2"), "\"l1\nl2\"");
}

/// Header order matches upstream `COLUMNS`; lines end with `\r\n`.
#[test]
fn render_csv_header_order_and_crlf() {
    let text = render_csv(&[]);
    assert_eq!(
        text,
        "case_name,court,court_id,date_filed,docket_number,judge,citation,result_type,snippet,absolute_url\r\n"
    );
    assert_eq!(COLUMNS.len(), 10);
}

/// Rows serialize in column order with quoting applied.
#[test]
fn render_csv_row_order() {
    let raw = json!({
        "caseName": "A, B",
        "court": "C",
        "absolute_url": "/x/",
    });
    let row = map_record(&raw, "people");
    let text = render_csv(std::slice::from_ref(&row));
    let lines: Vec<&str> = text.split("\r\n").collect();
    assert_eq!(lines.len(), 3);
    assert!(lines[1].starts_with("\"A, B\",C,,,"));
    assert!(lines[1].ends_with(",people,,https://www.courtlistener.com/x/"));
}

/// Auth header keeps the upstream `Token {token}` shape.
#[test]
fn auth_header_shape() {
    assert_eq!(auth_header_value("abc"), "Token abc");
}

/// Zero-rows and success messages keep upstream wording.
#[test]
fn notice_messages_wording() {
    let message = empty_results_message("opinions", "John Doe");
    assert_eq!(
        message,
        "CourtListener: 0 results for type='opinions' q='John Doe'. Most private individuals don't appear in published court records unless they were party to a federal or state appellate case."
    );
    assert_eq!(
        wrote_message(2, &PathBuf::from("out.csv")),
        "Wrote 2 CourtListener rows to out.csv"
    );
}

fn page(results: Vec<Value>, next: Option<&str>) -> Value {
    json!({
        "results": results,
        "next": next,
    })
}

/// Pagination follows `next` and stops at `limit`.
#[test]
fn fetch_follows_next_and_enforces_limit() {
    let dir = tempfile::tempdir().expect("tempdir");
    let out = dir.path().join("nested").join("rows.csv");
    let first = page(
        vec![
            json!({"caseName": "One", "absolute_url": "/1/"}),
            json!({"caseName": "Two", "absolute_url": "/2/"}),
        ],
        Some("https://next/page2"),
    );
    let second = page(vec![json!({"caseName": "Three"})], None);
    let mut pages: VecDeque<Result<Value, String>> =
        VecDeque::from([Ok(first), Ok(second)]);
    let mut seen: Vec<String> = Vec::new();
    let count = fetch_with_get_json(
        "q",
        "opinions",
        None,
        None,
        None,
        None,
        2,
        &out,
        &mut |url: &str, _token: Option<&str>| {
            seen.push(url.to_string());
            pages.pop_front().expect("stub page")
        },
    )
    .expect("fetch");
    assert_eq!(count, 2);
    // Second page is never fetched once the limit is reached.
    assert_eq!(seen.len(), 1);
    assert!(seen[0].contains("type=o"));
    let text = std::fs::read_to_string(&out).expect("csv");
    assert!(text.contains("One"));
    assert!(text.contains("Two"));
    assert!(!text.contains("Three"));
}

/// A page failure stops the walk with rows collected so far.
#[test]
fn fetch_page_error_keeps_partial_rows() {
    let dir = tempfile::tempdir().expect("tempdir");
    let out = dir.path().join("rows.csv");
    let first = page(vec![json!({"caseName": "Kept"})], Some("https://next"));
    let mut calls = 0;
    let count = fetch_with_get_json(
        "q",
        "opinions",
        None,
        None,
        None,
        Some("tok"),
        100,
        &out,
        &mut |_url: &str, token: Option<&str>| {
            calls += 1;
            assert_eq!(token, Some("tok"));
            if calls == 1 {
                Ok(first.clone())
            } else {
                Err("boom".to_string())
            }
        },
    )
    .expect("fetch");
    assert_eq!(count, 1);
    let text = std::fs::read_to_string(&out).expect("csv");
    assert!(text.contains("Kept"));
}

/// Non-object payloads and missing `results` stop cleanly with a header.
#[test]
fn fetch_non_object_payload_writes_header_only() {
    let dir = tempfile::tempdir().expect("tempdir");
    let out = dir.path().join("rows.csv");
    let count = fetch_with_get_json(
        "q",
        "recap",
        Some("scotus"),
        None,
        None,
        None,
        100,
        &out,
        &mut |_url: &str, _token: Option<&str>| Ok(json!([1, 2, 3])),
    )
    .expect("fetch");
    assert_eq!(count, 0);
    let text = std::fs::read_to_string(&out).expect("csv");
    assert_eq!(
        text,
        "case_name,court,court_id,date_filed,docket_number,judge,citation,result_type,snippet,absolute_url\r\n"
    );
}

/// `write_rows_csv` creates parents and writes rows via std only.
#[test]
fn write_rows_csv_creates_parents() {
    let dir = tempfile::tempdir().expect("tempdir");
    let out = dir.path().join("a").join("b").join("rows.csv");
    let row = map_record(&json!({"caseName": "X"}), "opinions");
    write_rows_csv(&out, std::slice::from_ref(&row)).expect("write");
    let text = std::fs::read_to_string(&out).expect("read");
    assert!(text.starts_with("case_name,"));
    assert!(text.contains(",opinions,"));
}
