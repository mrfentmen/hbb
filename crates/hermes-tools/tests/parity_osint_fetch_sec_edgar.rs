//! Parity oracles for
//! `optional-skills/research/osint-investigation/scripts/fetch_sec_edgar.py`
//! @ a6d60ed.
//!
//! Oracle: source-as-oracle (the upstream script ships no dedicated test
//! file). Every expectation below traces to a line in the 184-LOC upstream
//! script: `SEC_USER_AGENT` enforcement, atom resolve URL + `CIK=` / title
//! parsing, `zfill(10)` + `int(cik)` filing URLs, type/`since` filters,
//! `QUOTE_MINIMAL` `\r\n` CSV, the empty-match warning + insider heuristic,
//! and the exact stderr/stdout wordings. No test touches the network.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::path::PathBuf;

use hermes_tools::osint_fetch_sec_edgar::{
    build_resolve_url, build_rows, build_type_set, csv_escape_field, cik_int_part,
    empty_match_warning, extract_cik, extract_recent, extract_resolved_name, fetch_to_csv_with,
    filing_url, format_histogram, format_types_repr, host_of, individual_filer_note,
    looks_like_individual, missing_ua_message, must_supply_message, pad_cik, parse_resolve_body,
    python_repr, quote_plus, render_csv, resolve_error_notice, resolve_failure_message,
    resolved_message, split_types, submissions_url, top_form_types, type_matches,
    unexpected_shape_message, user_agent_from, write_empty_csv, write_rows_csv, wrote_message,
    FetchRequest, SecEdgarError, COLUMNS, COMPANY_TYPES, RESOLVE_URL, SUBMISSIONS_URL_TEMPLATE,
};
use serde_json::json;

fn req(cik: Option<&str>, company: Option<&str>) -> FetchRequest {
    let mut r = FetchRequest::new("out.csv");
    r.cik = cik.map(|s| s.to_string());
    r.company = company.map(|s| s.to_string());
    r
}

#[test]
fn columns_and_endpoints_keep_upstream_shape() {
    assert_eq!(
        COLUMNS,
        [
            "cik",
            "company_name",
            "form_type",
            "filing_date",
            "accession_number",
            "primary_document",
            "filing_url",
            "reporting_period"
        ]
    );
    assert_eq!(
        SUBMISSIONS_URL_TEMPLATE,
        "https://data.sec.gov/submissions/CIK{cik}.json"
    );
    assert_eq!(
        RESOLVE_URL,
        "https://www.sec.gov/cgi-bin/browse-edgar"
    );
    assert_eq!(
        COMPANY_TYPES,
        ["10-K", "10-Q", "8-K", "20-F", "DEF 14A", "S-1"]
    );
    assert_eq!(submissions_url("0000320193"), "https://data.sec.gov/submissions/CIK0000320193.json");
    assert_eq!(host_of("https://data.sec.gov/submissions/CIK1.json?x=1"), "data.sec.gov");
    assert_eq!(host_of("https://www.sec.gov/Archives/x"), "www.sec.gov");
}

#[test]
fn user_agent_requires_contact_value() {
    assert_eq!(
        missing_ua_message(),
        "SEC requires a User-Agent with contact info. Set SEC_USER_AGENT='Your Name your@email'."
    );
    assert_eq!(
        user_agent_from(Some("Research me@example.com")).unwrap(),
        "Research me@example.com"
    );
    assert_eq!(user_agent_from(Some("  padded  ")).unwrap(), "padded");
    assert!(matches!(
        user_agent_from(None),
        Err(SecEdgarError::MissingUserAgent)
    ));
    assert!(matches!(
        user_agent_from(Some("   ")),
        Err(SecEdgarError::MissingUserAgent)
    ));
    assert_eq!(
        SecEdgarError::MissingUserAgent.to_string(),
        missing_ua_message()
    );
    assert_eq!(
        SecEdgarError::MustSupply.to_string(),
        "must supply --cik or --company"
    );
    assert_eq!(must_supply_message(), "must supply --cik or --company");
}

#[test]
fn quote_plus_matches_urlencode() {
    assert_eq!(quote_plus("Apple Inc"), "Apple+Inc");
    assert_eq!(quote_plus("a/b&c=d"), "a%2Fb%26c%3Dd");
    assert_eq!(quote_plus("A-_ .~09"), "A-_+.~09");
}

#[test]
fn resolve_url_keeps_param_order_and_encoding() {
    let url = build_resolve_url("Apple Inc");
    assert_eq!(
        url,
        "https://www.sec.gov/cgi-bin/browse-edgar?action=getcompany&company=Apple+Inc&output=atom&owner=include"
    );
    let query = url.split_once('?').unwrap().1;
    let keys: Vec<&str> = query
        .split('&')
        .map(|p| p.split_once('=').unwrap().0)
        .collect();
    assert_eq!(keys, vec!["action", "company", "output", "owner"]);
    assert!(build_resolve_url("a/b").contains("company=a%2Fb"));
}

#[test]
fn cik_extraction_finds_first_ten_digits() {
    assert_eq!(
        extract_cik("blah CIK=0000320193 blah"),
        Some("0000320193".to_string())
    );
    assert_eq!(extract_cik("no cik here"), None);
    assert_eq!(extract_cik("CIK=123 short"), None);
    // First occurrence wins.
    assert_eq!(
        extract_cik("CIK=0000320193 then CIK=0000789019"),
        Some("0000320193".to_string())
    );
    // Short match is skipped, later full match still counts.
    assert_eq!(extract_cik("CIK=12 CIK=0000789019"), Some("0000789019".to_string()));
}

#[test]
fn resolved_name_parses_first_titled_cik() {
    let body = "<feed><title>Apple Inc. (0000320193)</title><entry><title>other</title></entry></feed>";
    assert_eq!(extract_resolved_name(body), "Apple Inc.");
    assert_eq!(extract_resolved_name("<feed><title>plain</title></feed>"), "");
    assert_eq!(extract_resolved_name("no titles"), "");
    // Whitespace before the paren group is trimmed like upstream `\s*`.
    assert_eq!(
        extract_resolved_name("<title>Acme   (0000000001)</title>"),
        "Acme"
    );
    assert_eq!(
        parse_resolve_body(body),
        Some(("0000320193".to_string(), "Apple Inc.".to_string()))
    );
    assert_eq!(parse_resolve_body("nothing"), None);
}

#[test]
fn resolve_messages_match_upstream_wording() {
    assert_eq!(
        resolve_failure_message("Apple"),
        "Could not resolve CIK for company='Apple'"
    );
    assert_eq!(python_repr("a'b"), "'a\\'b'");
    assert_eq!(
        resolve_error_notice("Could not resolve CIK for company='X'"),
        "SEC EDGAR: Could not resolve CIK for company='X'"
    );
    assert_eq!(
        resolved_message("Apple", "0000320193", "Apple Inc."),
        "Resolved company='Apple' → CIK 0000320193 (Apple Inc.)"
    );
    assert_eq!(
        unexpected_shape_message("0000320193"),
        "Unexpected EDGAR response shape for CIK 0000320193"
    );
    assert_eq!(
        SecEdgarError::UnexpectedShape("0000320193".to_string()).to_string(),
        "Unexpected EDGAR response shape for CIK 0000320193"
    );
    assert_eq!(wrote_message(3, "out.csv"), "Wrote 3 EDGAR filing rows to out.csv");
}

#[test]
fn cik_padding_and_filing_urls_match_python() {
    assert_eq!(pad_cik("320193"), "0000320193");
    assert_eq!(pad_cik("0000320193"), "0000320193");
    assert_eq!(pad_cik("0000320193123"), "0000320193123");
    assert_eq!(cik_int_part("0000320193"), "320193");
    assert_eq!(cik_int_part("0000000000"), "0");
    assert_eq!(
        filing_url("0000320193", "0000320193-26-000001", "aapl-10k.htm"),
        "https://www.sec.gov/Archives/edgar/data/320193/000032019326000001/aapl-10k.htm"
    );
    assert_eq!(filing_url("0000320193", "", "a.htm"), "");
    assert_eq!(filing_url("0000320193", "0001-0001", ""), "");
}

#[test]
fn type_splitting_and_matching_match_python() {
    // Raw pieces kept when their strip is non-empty (upstream keeps `t`).
    assert_eq!(split_types(""), Vec::<String>::new());
    assert_eq!(split_types("10-K,10-Q"), vec!["10-K".to_string(), "10-Q".to_string()]);
    assert_eq!(
        split_types(" 10-K , ,10-Q "),
        vec![" 10-K ".to_string(), "10-Q ".to_string()]
    );
    assert!(build_type_set(&[]).is_none());
    let set = build_type_set(&[" 10-k ".to_string(), "10-Q".to_string()]).unwrap();
    assert!(set.contains("10-K"));
    assert!(set.contains("10-Q"));
    assert!(type_matches(None, "anything"));
    assert!(type_matches(Some(&set), "10-k"));
    assert!(type_matches(Some(&set), "10-Q"));
    assert!(!type_matches(Some(&set), "8-K"));
    // Upstream does not strip the filing-side value before `.upper()`.
    assert!(!type_matches(Some(&set), " 10-K "));
    assert_eq!(format_types_repr(&["10-K".to_string()]), "['10-K']");
    assert_eq!(format_types_repr(&[]), "[]");
}

#[test]
fn rows_filter_by_type_and_since_and_build_urls() {
    let forms = vec!["10-K".to_string(), "10-Q".to_string(), "8-K".to_string()];
    let dates = vec![
        "2026-01-01".to_string(),
        "2026-02-01".to_string(),
        "2025-01-01".to_string(),
    ];
    let acc = vec!["0001-0001".to_string(), "0002-0002".to_string(), "0003-0003".to_string()];
    let docs = vec!["a.htm".to_string(), "b.htm".to_string(), "c.htm".to_string()];
    let periods = vec!["2025-12-31".to_string(), "".to_string(), "".to_string()];
    let set: HashSet<String> = HashSet::from(["10-K".to_string(), "10-Q".to_string()]);
    let rows = build_rows(
        "Apple Inc.",
        "0000320193",
        &forms,
        &dates,
        &acc,
        &docs,
        &periods,
        Some(&set),
        Some("2026-01-15"),
    );
    // 10-K too old for `since`, 8-K filtered by type: only the 10-Q survives.
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].form_type, "10-Q");
    assert_eq!(rows[0].cik, "0000320193");
    assert_eq!(rows[0].company_name, "Apple Inc.");
    assert_eq!(rows[0].filing_date, "2026-02-01");
    assert_eq!(
        rows[0].filing_url,
        "https://www.sec.gov/Archives/edgar/data/320193/00020002/b.htm"
    );
    assert_eq!(rows[0].reporting_period, "");
    // No filters: all rows, missing cells default to empty.
    let all = build_rows("N", "0000000001", &forms, &[], &[], &[], &[], None, None);
    assert_eq!(all.len(), 3);
    assert_eq!(all[0].filing_url, "");
    assert_eq!(all[0].accession_number, "");
}

#[test]
fn recent_extraction_defaults_to_empty() {
    let (name, forms, dates, acc, docs, periods) = extract_recent(&json!({"nope": 1}));
    assert_eq!(name, "");
    assert!(forms.is_empty() && dates.is_empty() && acc.is_empty() && docs.is_empty() && periods.is_empty());
    let payload = json!({
        "name": "Apple Inc.",
        "filings": {"recent": {
            "form": ["10-K"],
            "filingDate": ["2026-01-01"],
            "accessionNumber": ["0001-0001"],
            "primaryDocument": ["a.htm"],
            "reportDate": ["2025-12-31"]
        }}
    });
    let (name, forms, _, _, _, periods) = extract_recent(&payload);
    assert_eq!(name, "Apple Inc.");
    assert_eq!(forms, vec!["10-K".to_string()]);
    assert_eq!(periods, vec!["2025-12-31".to_string()]);
    // Null `filings`/`recent` behave like upstream `or {}`.
    let (name, forms, _, _, _, _) = extract_recent(&json!({"name": "X", "filings": null}));
    assert_eq!(name, "X");
    assert!(forms.is_empty());
}

#[test]
fn histogram_top_and_warnings_match_upstream() {
    let forms = vec![
        "10-K".to_string(),
        "4".to_string(),
        "4".to_string(),
        "3".to_string(),
    ];
    let top = top_form_types(&forms, 8);
    assert_eq!(
        top,
        vec![
            ("4".to_string(), 2),
            ("10-K".to_string(), 1),
            ("3".to_string(), 1),
        ]
    );
    assert_eq!(format_histogram(&top), "4=2, 10-K=1, 3=1");
    let msg = empty_match_warning(
        "0000320193",
        "Apple Inc.",
        4,
        &["S-1".to_string()],
        &format_histogram(&top),
    );
    assert_eq!(
        msg,
        "Warning: SEC EDGAR CIK 0000320193 (Apple Inc.) has 4 recent filings but NONE match types=['S-1']. Available form types: 4=2, 10-K=1, 3=1."
    );
    assert!(!looks_like_individual(&forms));
    assert!(looks_like_individual(&["4".to_string(), "3".to_string(), "5".to_string()]));
    assert_eq!(
        individual_filer_note("0001234567", Some("John Doe")),
        "Note: CIK 0001234567 appears to be an INDIVIDUAL filer (insider Form 3/4/5 only), not a corporate registrant. The resolver may have matched an officer/director named 'John Doe' rather than a company."
    );
    assert!(individual_filer_note("0001234567", None).contains("named None rather than a company."));
}

#[test]
fn csv_uses_minimal_quoting_and_crlf() {
    assert_eq!(COLUMNS.len(), 8);
    assert_eq!(csv_escape_field("plain"), "plain");
    assert_eq!(csv_escape_field("a,b"), "\"a,b\"");
    assert_eq!(csv_escape_field("say \"hi\""), "\"say \"\"hi\"\"\"");
    let dir = tempfile::tempdir().expect("tempdir");
    let path: PathBuf = dir.path().join("nested").join("edgar.csv");
    write_empty_csv(&path).expect("write header");
    let raw = std::fs::read_to_string(&path).expect("read csv");
    assert_eq!(
        raw,
        "cik,company_name,form_type,filing_date,accession_number,primary_document,filing_url,reporting_period\r\n"
    );
    let rows = build_rows(
        "Acme, Inc.",
        "0000000001",
        &["10-K".to_string()],
        &["2026-01-01".to_string()],
        &["0001-0001".to_string()],
        &["a.htm".to_string()],
        &["2025-12-31".to_string()],
        None,
        None,
    );
    write_rows_csv(&path, &rows).expect("write rows");
    let raw = std::fs::read_to_string(&path).expect("read csv");
    assert!(raw.starts_with("cik,company_name,form_type,filing_date,accession_number,primary_document,filing_url,reporting_period\r\n"));
    assert!(raw.contains("\"Acme, Inc.\",10-K,2026-01-01,0001-0001,a.htm,https://www.sec.gov/Archives/edgar/data/1/00010001/a.htm,2025-12-31\r\n"));
    assert_eq!(render_csv(&[]), "cik,company_name,form_type,filing_date,accession_number,primary_document,filing_url,reporting_period\r\n");
}

#[test]
fn fetch_rejects_missing_ua_and_missing_ids() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut r = req(None, None);
    r.out_path = dir.path().join("o.csv").to_string_lossy().to_string();
    let warns = RefCell::new(Vec::<String>::new());
    let mut warn = |m: String| warns.borrow_mut().push(m);
    let err = fetch_to_csv_with(
        &r,
        "",
        |_| panic!("no network on usage error"),
        |_| panic!("no network on usage error"),
        &mut warn,
    )
    .unwrap_err();
    assert!(matches!(err, SecEdgarError::MissingUserAgent));
    let err = fetch_to_csv_with(
        &r,
        "UA",
        |_| panic!("no network on usage error"),
        |_| panic!("no network on usage error"),
        &mut warn,
    )
    .unwrap_err();
    assert!(matches!(err, SecEdgarError::MustSupply));
    assert!(warns.borrow().is_empty());
}

#[test]
fn fetch_rejects_non_object_submissions_payload() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut r = req(Some("320193"), None);
    r.out_path = dir.path().join("o.csv").to_string_lossy().to_string();
    let warns = RefCell::new(Vec::<String>::new());
    let mut warn = |m: String| warns.borrow_mut().push(m);
    let err = fetch_to_csv_with(
        &r,
        "UA",
        |_| panic!("resolve must not run for direct CIK"),
        |_| Ok(json!([1, 2, 3])),
        &mut warn,
    )
    .unwrap_err();
    assert!(matches!(err, SecEdgarError::UnexpectedShape(_)));
    assert_eq!(err.to_string(), "Unexpected EDGAR response shape for CIK 0000320193");
}

#[test]
fn fetch_resolve_failure_writes_header_and_returns_zero() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("missing.csv");
    let mut r = req(None, Some("No Such Corp"));
    r.out_path = path.to_string_lossy().to_string();
    let warns = RefCell::new(Vec::<String>::new());
    let mut warn = |m: String| warns.borrow_mut().push(m);
    let n = fetch_to_csv_with(
        &r,
        "UA",
        |url| {
            assert!(url.contains("company=No+Such+Corp"));
            Ok("<feed><title>no match</title></feed>".to_string())
        },
        |_| panic!("submissions must not run after failed resolve"),
        &mut warn,
    )
    .expect("resolve failure is Ok(0)");
    assert_eq!(n, 0);
    assert_eq!(
        warns.borrow().as_slice(),
        ["SEC EDGAR: Could not resolve CIK for company='No Such Corp'".to_string()].as_slice()
    );
    let raw = std::fs::read_to_string(&path).expect("read csv");
    assert_eq!(
        raw,
        "cik,company_name,form_type,filing_date,accession_number,primary_document,filing_url,reporting_period\r\n"
    );
}

#[test]
fn fetch_resolves_then_filters_and_warns_on_empty_match() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("edgar.csv");
    let mut r = req(None, Some("Apple"));
    r.types = vec!["S-1".to_string()];
    r.out_path = path.to_string_lossy().to_string();
    let warns = RefCell::new(Vec::<String>::new());
    let mut warn = |m: String| warns.borrow_mut().push(m);
    let seen_resolve = Cell::new(false);
    let seen_submissions = Cell::new(false);
    let n = fetch_to_csv_with(
        &r,
        "UA",
        |url| {
            seen_resolve.set(true);
            assert!(url.starts_with("https://www.sec.gov/cgi-bin/browse-edgar?"));
            Ok("<feed><title>Apple Inc. (0000320193)</title>CIK=0000320193</feed>".to_string())
        },
        |url| {
            seen_submissions.set(true);
            assert_eq!(url, "https://data.sec.gov/submissions/CIK0000320193.json");
            Ok(json!({
                "name": "Apple Inc.",
                "filings": {"recent": {
                    "form": ["4", "4", "3"],
                    "filingDate": ["2026-01-01", "2026-01-02", "2026-01-03"],
                    "accessionNumber": ["a", "b", "c"],
                    "primaryDocument": ["d1", "d2", "d3"],
                    "reportDate": ["", "", ""]
                }}
            }))
        },
        &mut warn,
    )
    .expect("fetch succeeds");
    assert!(seen_resolve.get() && seen_submissions.get());
    assert_eq!(n, 0);
    {
        let warns = warns.borrow();
        assert_eq!(
            warns[0],
            "Resolved company='Apple' → CIK 0000320193 (Apple Inc.)"
        );
        assert_eq!(
            warns[1],
            "Warning: SEC EDGAR CIK 0000320193 (Apple Inc.) has 3 recent filings but NONE match types=['S-1']. Available form types: 4=2, 3=1."
        );
        assert_eq!(
            warns[2],
            "Note: CIK 0000320193 appears to be an INDIVIDUAL filer (insider Form 3/4/5 only), not a corporate registrant. The resolver may have matched an officer/director named 'Apple' rather than a company."
        );
        assert_eq!(warns.len(), 3);
    }
    let raw = std::fs::read_to_string(&path).expect("read csv");
    assert_eq!(
        raw,
        "cik,company_name,form_type,filing_date,accession_number,primary_document,filing_url,reporting_period\r\n"
    );
}

#[test]
fn fetch_direct_cik_writes_matching_rows_without_warnings() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("direct.csv");
    let mut r = req(Some("320193"), None);
    r.types = vec!["10-K".to_string()];
    r.since = Some("2026-01-01".to_string());
    r.out_path = path.to_string_lossy().to_string();
    let warns = RefCell::new(Vec::<String>::new());
    let mut warn = |m: String| warns.borrow_mut().push(m);
    let n = fetch_to_csv_with(
        &r,
        "UA",
        |_| panic!("resolve must not run for direct CIK"),
        |_| {
            Ok(json!({
                "name": "Apple Inc.",
                "filings": {"recent": {
                    "form": ["10-K", "10-Q"],
                    "filingDate": ["2026-03-01", "2025-01-01"],
                    "accessionNumber": ["0000320193-26-000001", "0000320193-25-000002"],
                    "primaryDocument": ["aapl-10k.htm", "aapl-10q.htm"],
                    "reportDate": ["2025-12-31", "2025-09-30"]
                }}
            }))
        },
        &mut warn,
    )
    .expect("fetch succeeds");
    // Type filter keeps 10-K; `since` is satisfied: exactly one row, no warns.
    assert_eq!(n, 1);
    assert!(warns.borrow().is_empty());
    let raw = std::fs::read_to_string(&path).expect("read csv");
    assert!(raw.contains("0000320193,Apple Inc.,10-K,2026-03-01,0000320193-26-000001,aapl-10k.htm,https://www.sec.gov/Archives/edgar/data/320193/000032019326000001/aapl-10k.htm,2025-12-31\r\n"));
    assert!(!raw.contains("10-Q"));
}

#[test]
fn fetch_propagates_transport_errors() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut r = req(Some("1"), None);
    r.out_path = dir.path().join("o.csv").to_string_lossy().to_string();
    let warns = RefCell::new(Vec::<String>::new());
    let mut warn = |m: String| warns.borrow_mut().push(m);
    let err = fetch_to_csv_with(
        &r,
        "UA",
        |_| panic!("resolve must not run"),
        |_| Err("HTTP 429 rate-limited by data.sec.gov".to_string()),
        &mut warn,
    )
    .unwrap_err();
    assert!(matches!(err, SecEdgarError::Transport(_)));
    assert_eq!(err.to_string(), "HTTP 429 rate-limited by data.sec.gov");
}
