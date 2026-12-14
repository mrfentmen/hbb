//! Parity oracles for
//! `optional-skills/research/osint-investigation/scripts/fetch_gdelt.py` @ a6d60ed.
//! Upstream has no dedicated test file; the contract is the script itself
//! (161 LOC): URL construction, datetime scrub, `seendate` reformat, title
//! cleaning, tone stringify, `articles[:limit]` mapping, `QUOTE_MINIMAL` CSV
//! with `\r\n`, parent-dir creation, 3-attempt 429 backoff, and stderr texts.

use std::cell::RefCell;
use std::path::PathBuf;

use hermes_tools::osint_fetch_gdelt::{
    articles_to_rows, build_query_url, clean_title, csv_escape_field, empty_rows_message,
    encode_component, fetch_articles_with, fetch_to_csv_with, format_seen_date, gdelt_error_message,
    host_of, is_valid_mode, python_repr, sanitize_gdelt_datetime, throttle_message, tone_to_string,
    write_rows_csv, FetchOptions, COLUMNS,
};
use serde_json::{json, Value};

fn opts(query: &str) -> FetchOptions {
    FetchOptions::new(query, "out.csv")
}

#[test]
fn url_keeps_param_order_and_defaults() {
    let url = build_query_url(&opts("climate change"));
    assert!(url.starts_with("https://api.gdeltproject.org/api/v2/doc/doc?"));
    let query_part = url.split_once('?').unwrap().1;
    let keys: Vec<&str> = query_part
        .split('&')
        .map(|p| p.split_once('=').unwrap().0)
        .collect();
    assert_eq!(
        keys,
        vec!["query", "mode", "format", "maxrecords", "sort"]
    );
    assert!(url.contains("query=climate+change"));
    assert!(url.contains("mode=ArtList"));
    assert!(url.contains("format=json"));
    assert!(url.contains("maxrecords=100"));
    assert!(url.contains("sort=datedesc"));
}

#[test]
fn url_caps_maxrecords_and_scrubs_datetimes() {
    let mut o = opts("test");
    o.limit = 500;
    o.timespan = Some("1w".to_string());
    o.start_datetime = Some("2026-01-02T10:00:00".to_string());
    o.end_datetime = Some("2026-01-03 11:22:33".to_string());
    o.source_country = Some("US".to_string());
    o.source_lang = Some("English".to_string());
    let url = build_query_url(&o);
    assert!(url.contains("maxrecords=250"));
    assert!(url.contains("timespan=1w"));
    assert!(url.contains("startdatetime=20260102T100000"));
    assert!(url.contains("enddatetime=20260103T112233"));
    assert!(url.contains("sourcecountry=US"));
    assert!(url.contains("sourcelang=English"));
    let keys: Vec<&str> = url.split_once('?').unwrap().1
        .split('&')
        .map(|p| p.split_once('=').unwrap().0)
        .collect();
    assert_eq!(
        keys,
        vec![
            "query",
            "mode",
            "format",
            "maxrecords",
            "sort",
            "timespan",
            "startdatetime",
            "enddatetime",
            "sourcecountry",
            "sourcelang"
        ]
    );
}

#[test]
fn sanitize_and_modes_match_argparse() {
    assert_eq!(sanitize_gdelt_datetime("2026-01-02"), "20260102");
    assert_eq!(
        sanitize_gdelt_datetime("2026-01-02T10:00:00"),
        "20260102T100000"
    );
    assert!(is_valid_mode("ArtList"));
    assert!(is_valid_mode("ToneChart"));
    assert!(!is_valid_mode("Articles"));
    assert!(!is_valid_mode(""));
    assert_eq!(encode_component("a b+c"), "a+b%2Bc");
    assert_eq!(host_of("https://api.gdeltproject.org/api/v2/doc/doc?x=1"), "api.gdeltproject.org");
}

#[test]
fn seen_date_reformats_only_16char_t_form() {
    assert_eq!(format_seen_date("20260319T083000Z"), "2026-03-19 08:30:00Z");
    assert_eq!(format_seen_date(""), "");
    assert_eq!(format_seen_date("2026-03-19"), "2026-03-19");
    assert_eq!(format_seen_date("20260319083000"), "20260319083000");
}

#[test]
fn title_cleaning_and_tone_stringify_match_python() {
    assert_eq!(clean_title("  hello\nworld\n "), "hello world");
    assert_eq!(tone_to_string(None), "");
    assert_eq!(tone_to_string(Some(&Value::Null)), "");
    assert_eq!(tone_to_string(Some(&json!("-2.5"))), "-2.5");
    assert_eq!(tone_to_string(Some(&json!(3))), "3");
    assert_eq!(tone_to_string(Some(&json!(1.5))), "1.5");
    assert_eq!(tone_to_string(Some(&json!(true))), "True");
}

#[test]
fn articles_map_fields_and_respect_limit() {
    let payload = json!({
        "articles": [
            {
                "title": "hello\nworld ",
                "url": "https://example.com/a",
                "seendate": "20260319T083000Z",
                "domain": "example.com",
                "language": "English",
                "sourcecountry": "United States",
                "tone": -2.5,
                "socialimage": "https://example.com/i.png"
            },
            {"title": "second", "url": "https://example.com/b"},
            {"title": "third"}
        ]
    });
    let rows = articles_to_rows(&payload, 2);
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].title, "hello world");
    assert_eq!(rows[0].seen_date, "2026-03-19 08:30:00Z");
    assert_eq!(rows[0].domain, "example.com");
    assert_eq!(rows[0].tone, "-2.5");
    assert_eq!(rows[0].social_image, "https://example.com/i.png");
    assert_eq!(rows[1].title, "second");
    assert_eq!(rows[1].seen_date, "");
    assert_eq!(rows[1].tone, "");
    assert_eq!(articles_to_rows(&payload, 10).len(), 3);
    assert!(articles_to_rows(&json!([1, 2]), 10).is_empty());
    assert!(articles_to_rows(&json!({"nope": []}), 10).is_empty());
}

#[test]
fn csv_uses_minimal_quoting_and_crlf() {
    assert_eq!(COLUMNS.len(), 8);
    assert_eq!(csv_escape_field("plain"), "plain");
    assert_eq!(csv_escape_field("a,b"), "\"a,b\"");
    assert_eq!(csv_escape_field("say \"hi\""), "\"say \"\"hi\"\"\"");
    let dir = tempfile::tempdir().expect("tempdir");
    let path: PathBuf = dir.path().join("nested").join("gdelt.csv");
    let rows = articles_to_rows(
        &json!({"articles": [{
            "title": "a,b \"quoted\"",
            "url": "https://example.com",
            "seendate": "20260319T083000Z",
            "domain": "example.com",
            "language": "English",
            "sourcecountry": "US",
            "tone": "1",
            "socialimage": ""
        }]}),
        10,
    );
    write_rows_csv(&path, &rows).expect("write csv");
    let raw = std::fs::read_to_string(&path).expect("read csv");
    assert!(raw.starts_with("title,url,seen_date,domain,language,source_country,tone,social_image\r\n"));
    assert!(raw.contains("\"a,b \"\"quoted\"\"\",https://example.com,2026-03-19 08:30:00Z,example.com,English,US,1,\r\n"));
}

#[test]
fn retry_sleeps_on_429_then_succeeds() {
    let calls = RefCell::new(0);
    let sleeps = RefCell::new(0);
    let mut warns = Vec::new();
    let mut warn = |m: String| warns.push(m);
    let payload = json!({"articles": [{"title": "ok"}]});
    let rows = fetch_articles_with(
        &opts("q"),
        |_| {
            let mut c = calls.borrow_mut();
            *c += 1;
            if *c == 1 {
                Err("HTTP 429 rate-limited by api.gdeltproject.org".to_string())
            } else {
                Ok(payload.clone())
            }
        },
        || *sleeps.borrow_mut() += 1,
        &mut warn,
    );
    assert_eq!(rows.len(), 1);
    assert_eq!(*calls.borrow(), 2);
    assert_eq!(*sleeps.borrow(), 1);
    assert_eq!(warns, vec![throttle_message(1)]);
}

#[test]
fn persistent_429_warns_twice_then_fails() {
    let calls = RefCell::new(0);
    let sleeps = RefCell::new(0);
    let mut warns = Vec::new();
    let rows = fetch_articles_with(
        &opts("q"),
        |_| {
            *calls.borrow_mut() += 1;
            Err::<Value, String>("HTTP 429 boom".to_string())
        },
        || *sleeps.borrow_mut() += 1,
        &mut warns,
    );
    assert!(rows.is_empty());
    assert_eq!(*calls.borrow(), 3);
    assert_eq!(*sleeps.borrow(), 2);
    assert_eq!(
        warns,
        vec![
            throttle_message(1),
            throttle_message(2),
            gdelt_error_message("HTTP 429 boom")
        ]
    );
}

#[test]
fn generic_error_warns_once_without_sleep() {
    let mut warns = Vec::new();
    let mut slept = 0;
    let rows = fetch_articles_with(
        &opts("q"),
        |_| Err::<Value, String>("connection reset".to_string()),
        || slept += 1,
        &mut warns,
    );
    assert!(rows.is_empty());
    assert_eq!(slept, 0);
    assert_eq!(warns, vec!["GDELT error: connection reset".to_string()]);
}

#[test]
fn empty_result_writes_header_and_names_query() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("empty.csv");
    let mut o = opts("nope corp");
    o.out_path = path.to_string_lossy().to_string();
    let mut warns = Vec::new();
    let n = fetch_to_csv_with(
        &o,
        |_| Ok(json!({"articles": []})),
        || panic!("must not sleep on empty payload"),
        &mut warns,
    )
    .expect("write succeeds");
    assert_eq!(n, 0);
    let raw = std::fs::read_to_string(&path).expect("read csv");
    assert_eq!(raw, "title,url,seen_date,domain,language,source_country,tone,social_image\r\n");
    assert_eq!(warns.len(), 1);
    assert_eq!(warns[0], empty_rows_message("nope corp"));
    assert!(warns[0].contains("'nope corp'"));
    assert!(warns[0].contains("~2015"));
    assert_eq!(python_repr("a'b"), "'a\\'b'");
}
