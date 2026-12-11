//! Parity oracles for
//! `optional-skills/research/osint-investigation/scripts/fetch_nyc_acris.py`
//! @ a6d60ed (203 lines) and the `_http.get_json` contract it rides on.
//!
//! Every expectation below traces to a line in the upstream script: the
//! Socrata endpoints/columns, the upper-cased `LIKE` filters with `''`
//! escaping, the `party_type` guard, `$where`-then-`$limit` URL order, the
//! 100-id master batches, the row fold (`party_role`, borough names,
//! `[:10]` dates, `filing_url`), the `QUOTE_MINIMAL` `\r\n` CSV, the
//! missing-filter and unexpected-payload errors, the per-chunk stderr line,
//! and the zero-row NYC-only notice. No test touches the network: the
//! [`StubHttp`] below serves recorded-shape payloads through the
//! [`AcrisHttp`] seam. Executable checks are deferred to CI: `cargo test`
//! is not run by the agent (RULES §0.1).

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;

use hermes_tools::osint_fetch_nyc_acris::{
    borough_name, build_master_url, build_parties_url, build_where_clause, cell_text,
    chunk_doc_ids, collect_masters, doc_ids_from_parties, escape_like_term, fetch_to_csv,
    filing_url_for, format_master_chunk_error, format_unexpected_response,
    format_zero_records_message, format_wrote_message, is_valid_party_type, party_role,
    party_to_row, python_repr, python_value_repr, quote_plus, rows_from_parties, rows_to_csv,
    user_agent, validate_filters, write_csv, AcrisError, AcrisHttp, AcrisRow, FetchParams,
    COLUMNS, DEFAULT_LIMIT, DEFAULT_UA, MASTER_CHUNK_SIZE, MASTER_LIMIT, MASTER_URL,
    PARTIES_URL, VALID_PARTY_TYPES,
};

struct StubHttp {
    responses: RefCell<VecDeque<Result<serde_json::Value, AcrisError>>>,
    seen_urls: RefCell<Vec<String>>,
}

impl StubHttp {
    fn script(responses: Vec<Result<serde_json::Value, AcrisError>>) -> Self {
        Self {
            responses: RefCell::new(responses.into_iter().collect()),
            seen_urls: RefCell::new(Vec::new()),
        }
    }
}

impl AcrisHttp for StubHttp {
    fn get_json(&self, url: &str) -> Result<serde_json::Value, AcrisError> {
        self.seen_urls.borrow_mut().push(url.to_string());
        self.responses
            .borrow_mut()
            .pop_front()
            .expect("stub ran out of responses")
    }
}

fn params() -> FetchParams {
    FetchParams {
        name: Some("Smith".to_string()),
        address: None,
        party_type: None,
        limit: 200,
        enrich: true,
    }
}

fn party_fixture() -> serde_json::Value {
    serde_json::json!({
        "document_id": "2023010101",
        "name": "SMITH JOHN",
        "party_type": "2",
        "address_1": "1 MAIN ST",
        "address_2": "APT 2",
        "city": "NEW YORK",
        "state": "NY",
        "zip": "10001",
        "country": "US"
    })
}

fn master_fixture() -> serde_json::Value {
    serde_json::json!({
        "document_id": "2023010101",
        "doc_type": "DEED",
        "document_date": "2023-01-15T00:00:00.000",
        "recorded_datetime": "2023-02-01T00:00:00.000",
        "recorded_borough": "1",
        "document_amt": "500000"
    })
}

#[test]
fn endpoints_columns_and_defaults_match_upstream() {
    assert_eq!(PARTIES_URL, "https://data.cityofnewyork.us/resource/636b-3b5g.json");
    assert_eq!(MASTER_URL, "https://data.cityofnewyork.us/resource/bnx9-e6tj.json");
    assert_eq!(
        COLUMNS,
        [
            "document_id",
            "name",
            "party_type",
            "party_role",
            "address_1",
            "address_2",
            "city",
            "state",
            "zip",
            "country",
            "doc_type",
            "doc_date",
            "recorded_date",
            "borough",
            "amount",
            "filing_url",
        ]
    );
    assert_eq!(VALID_PARTY_TYPES, ["1", "2", "3"]);
    assert_eq!(MASTER_CHUNK_SIZE, 100);
    assert_eq!(MASTER_LIMIT, "100");
    assert_eq!(DEFAULT_LIMIT, 200);
    assert_eq!(
        DEFAULT_UA,
        "hermes-osint-investigation/0.2 (+https://github.com/NousResearch/hermes-agent; set HERMES_OSINT_UA env var to identify yourself per Wikimedia / SEC fair-use guidance)"
    );
}

#[test]
fn missing_filters_rejected_with_upstream_message() {
    let err = validate_filters(None, None).expect_err("both filters absent");
    assert_eq!(err.to_string(), "must supply --name or --address");
    assert!(matches!(err, AcrisError::MissingFilter));
    assert!(validate_filters(Some("x"), None).is_ok());
    assert!(validate_filters(None, Some("y")).is_ok());
    assert!(validate_filters(Some(""), Some("")).is_err());
    assert!(validate_filters(Some(""), None).is_err());
}

#[test]
fn build_parties_url_requires_a_filter() {
    let err = build_parties_url(&FetchParams::default()).expect_err("no filter");
    assert_eq!(err.to_string(), "must supply --name or --address");
}

#[test]
fn like_terms_uppercase_and_double_single_quotes() {
    assert_eq!(escape_like_term("o'brien"), "O''BRIEN");
    assert_eq!(escape_like_term("Main St"), "MAIN ST");
    let clause =
        build_where_clause(Some("o'brien"), Some("5th ave"), Some("2")).expect("clauses");
    assert_eq!(
        clause,
        "upper(name) like '%O''BRIEN%' AND upper(address_1) like '%5TH AVE%' AND party_type='2'"
    );
}

#[test]
fn party_type_clause_only_for_valid_choices() {
    assert!(is_valid_party_type("1"));
    assert!(is_valid_party_type("2"));
    assert!(is_valid_party_type("3"));
    assert!(!is_valid_party_type("9"));
    assert!(!is_valid_party_type(""));
    let clause = build_where_clause(Some("smith"), None, Some("9")).expect("clause");
    assert_eq!(clause, "upper(name) like '%SMITH%'");
    assert!(build_where_clause(None, None, Some("1")).is_none());
}

#[test]
fn parties_url_encodes_where_then_limit() {
    let url = build_parties_url(&params()).expect("url");
    assert!(url.starts_with("https://data.cityofnewyork.us/resource/636b-3b5g.json?"));
    // `$where` / `$limit` keys are quote_plus-encoded; value keeps LIKE syntax.
    assert!(url.contains("%24where=upper%28name%29+like+%27%25SMITH%25%27"));
    assert!(url.contains("%24limit=200"));
    let where_pos = url.find("%24where=").expect("where");
    let limit_pos = url.find("%24limit=").expect("limit");
    assert!(where_pos < limit_pos);
}

#[test]
fn quote_plus_matches_urlencode() {
    assert_eq!(quote_plus("a b"), "a+b");
    assert_eq!(quote_plus("O''BRIEN"), "O%27%27BRIEN");
    assert_eq!(quote_plus("a,b/c:d"), "a%2Cb%2Fc%3Ad");
    assert_eq!(quote_plus("AZaz09-_.~"), "AZaz09-_.~");
}

#[test]
fn doc_ids_sorted_unique_and_skip_empty() {
    let parties = vec![
        serde_json::json!({"document_id": "b"}),
        serde_json::json!({"document_id": "a"}),
        serde_json::json!({"document_id": "b"}),
        serde_json::json!({"document_id": ""}),
        serde_json::json!({}),
        serde_json::json!({"document_id": None}),
    ];
    assert_eq!(doc_ids_from_parties(&parties), vec!["a", "b"]);
}

#[test]
fn master_batches_hold_100_ids_with_in_list() {
    let ids: Vec<String> = (0..250).map(|i| format!("id{i:03}")).collect();
    let chunks = chunk_doc_ids(&ids);
    assert_eq!(chunks.len(), 3);
    assert_eq!(chunks[0].len(), 100);
    assert_eq!(chunks[1].len(), 100);
    assert_eq!(chunks[2].len(), 50);
    let url = build_master_url(&chunks[0]);
    assert!(url.starts_with("https://data.cityofnewyork.us/resource/bnx9-e6tj.json?"));
    assert!(url.contains("%24limit=100"));
    assert!(url.contains("document_id+in+"));
    assert!(url.contains("%27id000%27"));
    let single = build_master_url(&["x".to_string()]);
    assert!(single.contains("document_id+in+%28%27x%27%29"));
}

#[test]
fn lookup_tables_match_upstream() {
    assert_eq!(party_role("1"), "grantor (seller / mortgagor / debtor)");
    assert_eq!(party_role("2"), "grantee (buyer / mortgagee / creditor)");
    assert_eq!(party_role("3"), "other party");
    assert_eq!(party_role("9"), "");
    assert_eq!(party_role(""), "");
    assert_eq!(borough_name("1"), "Manhattan");
    assert_eq!(borough_name("2"), "Bronx");
    assert_eq!(borough_name("3"), "Brooklyn");
    assert_eq!(borough_name("4"), "Queens");
    assert_eq!(borough_name("5"), "Staten Island");
    // BOROUGH.get(code, code): unknown codes pass through.
    assert_eq!(borough_name("9"), "9");
    assert_eq!(borough_name(""), "");
    assert_eq!(
        filing_url_for("2023010101"),
        "https://a836-acris.nyc.gov/DS/DocumentSearch/DocumentImageView?doc_id=2023010101"
    );
    assert_eq!(filing_url_for(""), "");
}

#[test]
fn cell_text_collapses_falsy_like_upstream_or() {
    assert_eq!(cell_text(None), "");
    assert_eq!(cell_text(Some(&serde_json::json!(None))), "");
    assert_eq!(cell_text(Some(&serde_json::json!(""))), "");
    assert_eq!(cell_text(Some(&serde_json::json!("x"))), "x");
    assert_eq!(cell_text(Some(&serde_json::json!(0))), "");
    assert_eq!(cell_text(Some(&serde_json::json!(0.0))), "");
    assert_eq!(cell_text(Some(&serde_json::json!(42))), "42");
    assert_eq!(cell_text(Some(&serde_json::json!(true))), "True");
    assert_eq!(cell_text(Some(&serde_json::json!(false))), "");
}

#[test]
fn row_fold_matches_upstream_join() {
    let mut masters = HashMap::new();
    masters.insert("2023010101".to_string(), master_fixture());
    let row = party_to_row(&party_fixture(), &masters);
    assert_eq!(row.document_id, "2023010101");
    assert_eq!(row.name, "SMITH JOHN");
    assert_eq!(row.party_type, "2");
    assert_eq!(row.party_role, "grantee (buyer / mortgagee / creditor)");
    assert_eq!(row.address_1, "1 MAIN ST");
    assert_eq!(row.doc_type, "DEED");
    assert_eq!(row.doc_date, "2023-01-15");
    assert_eq!(row.recorded_date, "2023-02-01");
    assert_eq!(row.borough, "Manhattan");
    assert_eq!(row.amount, "500000");
    assert_eq!(
        row.filing_url,
        "https://a836-acris.nyc.gov/DS/DocumentSearch/DocumentImageView?doc_id=2023010101"
    );
    assert_eq!(row.to_fields().len(), 16);
}

#[test]
fn row_without_master_reads_empty_enrichment() {
    let row = party_to_row(&party_fixture(), &HashMap::new());
    assert_eq!(row.doc_type, "");
    assert_eq!(row.doc_date, "");
    assert_eq!(row.recorded_date, "");
    assert_eq!(row.borough, "");
    assert_eq!(row.amount, "");
    assert!(!row.filing_url.is_empty());
}

#[test]
fn collect_masters_skips_empty_and_lets_later_win() {
    let mut masters = HashMap::new();
    collect_masters(
        &[
            serde_json::json!({"document_id": "", "doc_type": "SKIP"}),
            serde_json::json!({"document_id": "a", "doc_type": "FIRST"}),
            serde_json::json!({"document_id": "a", "doc_type": "SECOND"}),
        ],
        &mut masters,
    );
    assert_eq!(masters.len(), 1);
    assert_eq!(masters["a"].get("doc_type").and_then(|v| v.as_str()), Some("SECOND"));
}

#[test]
fn rows_keep_payload_order() {
    let parties = vec![
        serde_json::json!({"document_id": "b", "name": "B"}),
        serde_json::json!({"document_id": "a", "name": "A"}),
    ];
    let rows = rows_from_parties(&parties, &HashMap::new());
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].document_id, "b");
    assert_eq!(rows[1].document_id, "a");
}

#[test]
fn csv_uses_minimal_quoting_and_crlf() {
    let row = AcrisRow {
        document_id: "1".to_string(),
        name: "Smith, John".to_string(),
        party_type: "2".to_string(),
        party_role: "grantee (buyer / mortgagee / creditor)".to_string(),
        address_1: "He said \"hi\"".to_string(),
        address_2: "".to_string(),
        city: "NEW YORK".to_string(),
        state: "NY".to_string(),
        zip: "10001".to_string(),
        country: "US".to_string(),
        doc_type: "DEED".to_string(),
        doc_date: "2023-01-15".to_string(),
        recorded_date: "2023-02-01".to_string(),
        borough: "Manhattan".to_string(),
        amount: "500000".to_string(),
        filing_url: "https://example.com/?doc_id=1".to_string(),
    };
    let csv = rows_to_csv(&[row]);
    assert!(csv.starts_with("document_id,name,party_type,"));
    assert!(csv.contains("\"Smith, John\""));
    assert!(csv.contains("\"He said \"\"hi\"\"\""));
    assert!(csv.contains("\r\n"));
    assert!(!csv.contains(",\n"));
}

#[test]
fn write_creates_missing_parents_and_round_trips() {
    let dir: PathBuf = std::env::temp_dir().join(format!(
        "hermes_acris_{}_parents",
        std::process::id()
    ));
    let out = dir.join("nested").join("acris.csv");
    let _ = std::fs::remove_dir_all(&dir);
    write_csv(&out, &[]).expect("write header");
    let text = std::fs::read_to_string(&out).expect("csv written");
    assert!(text.starts_with("document_id,name,party_type,"));
    assert!(text.contains("filing_url\r\n"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn fetch_to_csv_enriches_and_writes_rows() {
    let dir: PathBuf = std::env::temp_dir().join(format!(
        "hermes_acris_{}_fetch",
        std::process::id()
    ));
    let out = dir.join("acris.csv");
    let _ = std::fs::remove_dir_all(&dir);
    let http = StubHttp::script(vec![
        Ok(serde_json::json!([party_fixture()])),
        Ok(serde_json::json!([master_fixture()])),
    ]);
    let n = fetch_to_csv(&params(), &out, &http).expect("fetch");
    assert_eq!(n, 1);
    assert_eq!(http.seen_urls.borrow().len(), 2);
    assert!(http.seen_urls.borrow()[0].contains("636b-3b5g"));
    assert!(http.seen_urls.borrow()[1].contains("bnx9-e6tj"));
    let body = std::fs::read_to_string(&out).expect("csv written");
    assert!(body.contains("SMITH JOHN"));
    assert!(body.contains("Manhattan"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn fetch_without_enrich_skips_master_request() {
    let dir: PathBuf = std::env::temp_dir().join(format!(
        "hermes_acris_{}_noenrich",
        std::process::id()
    ));
    let out = dir.join("acris.csv");
    let _ = std::fs::remove_dir_all(&dir);
    let no_enrich = FetchParams {
        enrich: false,
        ..params()
    };
    let http = StubHttp::script(vec![Ok(serde_json::json!([party_fixture()]))]);
    let n = fetch_to_csv(&no_enrich, &out, &http).expect("fetch");
    assert_eq!(n, 1);
    assert_eq!(http.seen_urls.borrow().len(), 1);
    let body = std::fs::read_to_string(&out).expect("csv written");
    assert!(body.contains("SMITH JOHN"));
    assert!(!body.contains("Manhattan"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn master_chunk_failure_continues_with_party_rows() {
    let dir: PathBuf = std::env::temp_dir().join(format!(
        "hermes_acris_{}_chunkfail",
        std::process::id()
    ));
    let out = dir.join("acris.csv");
    let _ = std::fs::remove_dir_all(&dir);
    let http = StubHttp::script(vec![
        Ok(serde_json::json!([party_fixture()])),
        Err(AcrisError::Transport("HTTP 503 error from data.cityofnewyork.us".to_string())),
    ]);
    let n = fetch_to_csv(&params(), &out, &http).expect("partial fetch ok");
    assert_eq!(n, 1);
    let body = std::fs::read_to_string(&out).expect("csv written");
    assert!(body.contains("SMITH JOHN"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn non_list_parties_rejected_with_upstream_message() {
    let dir: PathBuf = std::env::temp_dir().join(format!(
        "hermes_acris_{}_unexpected",
        std::process::id()
    ));
    let out = dir.join("acris.csv");
    let http = StubHttp::script(vec![Ok(serde_json::json!({"error": true}))]);
    let err = fetch_to_csv(&params(), &out, &http).expect_err("non-list parties");
    assert!(matches!(err, AcrisError::UnexpectedResponse(_)));
    assert!(err.to_string().starts_with("Unexpected ACRIS response: "));
    assert_eq!(
        format_unexpected_response(&serde_json::json!({"a": 1})),
        "Unexpected ACRIS response: {'a': 1}"
    );
    assert_eq!(python_value_repr(&serde_json::json!(None)), "None");
}

#[test]
fn empty_parties_writes_header_only() {
    let dir: PathBuf = std::env::temp_dir().join(format!(
        "hermes_acris_{}_empty",
        std::process::id()
    ));
    let out = dir.join("acris.csv");
    let _ = std::fs::remove_dir_all(&dir);
    let http = StubHttp::script(vec![Ok(serde_json::json!([]))]);
    let n = fetch_to_csv(&params(), &out, &http).expect("fetch ok");
    assert_eq!(n, 0);
    let body = std::fs::read_to_string(&out).expect("csv written");
    assert!(body.starts_with("document_id,name,party_type,"));
    assert_eq!(body.lines().count(), 1);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn messages_match_upstream_wording() {
    assert_eq!(
        format_zero_records_message(Some("smith"), None),
        "NYC ACRIS: 0 records for name='smith'. ACRIS covers ONLY NYC (5 boroughs). For property records elsewhere, search the relevant county recorder directly."
    );
    assert_eq!(
        format_zero_records_message(Some("a"), Some("b")),
        "NYC ACRIS: 0 records for name='a', address='b'. ACRIS covers ONLY NYC (5 boroughs). For property records elsewhere, search the relevant county recorder directly."
    );
    assert_eq!(
        format_wrote_message(3, "data/acris.csv"),
        "Wrote 3 NYC ACRIS rows to data/acris.csv"
    );
    assert_eq!(
        format_master_chunk_error("boom"),
        "ACRIS master lookup failed for chunk: boom"
    );
    assert_eq!(python_repr("o'brien"), "'o\\'brien'");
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
