//! Parity oracles for
//! `optional-skills/research/osint-investigation/scripts/fetch_senate_ld.py`
//! @ a6d60ed (146 LOC) and the `_http.get_json` contract it rides on.
//!
//! Every expectation below traces to a line in the upstream script: the
//! endpoint/columns, first-page params, `Token` auth, the per-filing fold
//! (`sorted(set(...))` lobbyists/entities, ordered issue descriptions,
//! `dt_posted[:10]`), `next`-URL pagination with the 1.0 s / 0.3 s delays, the
//! stderr line on page errors, and the `QUOTE_MINIMAL` `\r\n` CSV the
//! `csv.DictWriter` emits. No test touches the network: the [`StubHttp`]
//! below serves recorded-shape payloads through the [`SenateHttp`] seam.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::time::Duration;

use hermes_tools::osint_fetch_senate_ld::{
    authorization_header, fetch_to_csv, filing_to_row, initial_url, rows_to_csv,
    validate_filters, ANON_PAGE_DELAY, COLUMNS, ENDPOINT, TOKEN_PAGE_DELAY,
    FetchParams, SenateFetchError, SenateHttp,
};

/// Fixture filing shaped like one `lda.senate.gov/api/v1/filings/` result.
fn filing_fixture() -> serde_json::Value {
    serde_json::json!({
        "filing_uuid": "uuid-1",
        "filing_type": "LD-2",
        "filing_year": 2024,
        "filing_period": "Q1",
        "registrant": {"name": "Acme Lobby LLC", "id": 42},
        "client": {"name": "Globex, Inc.", "id": 7, "general_description": "Energy \"and\" tech"},
        "income": 50000,
        "expenses": None,
        "dt_posted": "2024-04-15T10:00:00",
        "lobbying_activities": [
            {
                "description": "Clean energy credits",
                "lobbyists": [
                    {"lobbyist": {"first_name": "Jane", "last_name": "Doe"}},
                    {"lobbyist": {"first_name": "", "last_name": "Solo"}},
                    {"lobbyist": {"first_name": "Jane", "last_name": "Doe"}}
                ],
                "government_entities": [{"name": "Senate"}, {"name": "House"}, {"name": "Senate"}]
            },
            {
                "description": "Grid reliability",
                "lobbyists": [{"lobbyist": {"first_name": "Al", "last_name": ""}}],
                "government_entities": [{"name": "DOE"}]
            }
        ]
    })
}

struct StubHttp {
    responses: RefCell<VecDeque<Result<serde_json::Value, String>>>,
    seen_urls: RefCell<Vec<String>>,
}

impl StubHttp {
    fn pages(pages: Vec<serde_json::Value>) -> Self {
        Self {
            responses: RefCell::new(pages.into_iter().map(Ok).collect()),
            seen_urls: RefCell::new(Vec::new()),
        }
    }

    fn failing_on_second(first: serde_json::Value) -> Self {
        Self {
            responses: RefCell::new(
                [Ok(first), Err("boom".to_string())].into_iter().collect(),
            ),
            seen_urls: RefCell::new(Vec::new()),
        }
    }
}

impl SenateHttp for StubHttp {
    fn get_json(&self, url: &str) -> Result<serde_json::Value, SenateFetchError> {
        self.seen_urls.borrow_mut().push(url.to_string());
        self.responses
            .borrow_mut()
            .pop_front()
            .expect("stub ran out of pages")
            .map_err(SenateFetchError::Transport)
    }
}

fn page(results: Vec<serde_json::Value>, next: Option<&str>) -> serde_json::Value {
    serde_json::json!({"results": results, "next": next})
}

fn params() -> FetchParams {
    FetchParams {
        client: Some("Globex".to_string()),
        registrant: None,
        year: 2024,
        token: None,
        page_size: 100,
        max_pages: 25,
    }
}

#[test]
fn endpoint_and_columns_match_upstream() {
    assert_eq!(ENDPOINT, "https://lda.senate.gov/api/v1/filings/");
    assert_eq!(
        COLUMNS,
        [
            "filing_uuid",
            "filing_type",
            "filing_year",
            "filing_period",
            "registrant_name",
            "registrant_id",
            "client_name",
            "client_id",
            "client_general_description",
            "income",
            "expenses",
            "lobbyists",
            "issues",
            "government_entities",
            "filing_date",
        ]
    );
}

#[test]
fn initial_url_carries_year_page_size_and_filters() {
    let url = initial_url(&params());
    assert!(url.starts_with("https://lda.senate.gov/api/v1/filings/?"));
    assert!(url.contains("filing_year=2024"));
    assert!(url.contains("page_size=100"));
    assert!(url.contains("client_name=Globex"));
    assert!(!url.contains("registrant_name"));
}

#[test]
fn initial_url_quote_plus_encodes_names() {
    let p = FetchParams {
        client: Some("Acme & Sons, LLC".to_string()),
        registrant: Some("Hill Firm".to_string()),
        ..params()
    };
    let url = initial_url(&p);
    // urllib urlencode: space -> +, &/, encoded, letters and .~- bare.
    assert!(url.contains("client_name=Acme+%26+Sons%2C+LLC"));
    assert!(url.contains("registrant_name=Hill+Firm"));
}

#[test]
fn authorization_header_uses_token_scheme() {
    assert_eq!(
        authorization_header(Some("abc")).as_deref(),
        Some("Token abc")
    );
    assert_eq!(authorization_header(None), None);
    assert_eq!(authorization_header(Some("")), None);
}

#[test]
fn missing_filters_rejected_with_upstream_message() {
    let err = validate_filters(None, None).expect_err("both filters absent");
    assert_eq!(
        err.to_string(),
        "must supply at least one of --client / --registrant"
    );
    assert!(validate_filters(Some("x"), None).is_ok());
    assert!(validate_filters(None, Some("y")).is_ok());
    assert!(validate_filters(Some(""), Some("")).is_err());
}

#[test]
fn filing_row_folds_activities_like_upstream() {
    let row = filing_to_row(&filing_fixture(), 2024);
    assert_eq!(row.len(), 15);
    assert_eq!(row[0], "uuid-1");
    assert_eq!(row[2], "2024");
    assert_eq!(row[4], "Acme Lobby LLC");
    assert_eq!(row[5], "42");
    assert_eq!(row[6], "Globex, Inc.");
    assert_eq!(row[7], "7");
    assert_eq!(row[9], "50000");
    assert_eq!(row[10], "");
    // sorted(set(...)) lobbyists; Solo has last name only.
    assert_eq!(row[11], "Al; Jane Doe; Solo");
    // Issues keep encounter order, no dedup/sort.
    assert_eq!(row[12], "Clean energy credits; Grid reliability");
    // sorted(set(...)) entities.
    assert_eq!(row[13], "DOE; House; Senate");
    // (dt_posted or "")[:10].
    assert_eq!(row[14], "2024-04-15");
}

#[test]
fn filing_row_falls_back_to_year_and_empty_objects() {
    let filing = serde_json::json!({"filing_uuid": "u", "dt_posted": "2023-01-02"});
    let row = filing_to_row(&filing, 2024);
    assert_eq!(row[2], "2024");
    assert_eq!(row[4], "");
    assert_eq!(row[6], "");
    assert_eq!(row[11], "");
    assert_eq!(row[14], "2023-01-02");

    let null_year = serde_json::json!({"filing_year": None});
    assert_eq!(filing_to_row(&null_year, 2024)[2], "2024");
}

#[test]
fn csv_uses_minimal_quoting_and_crlf() {
    let rows = vec![vec![
        "plain".to_string(),
        "Globex, Inc.".to_string(),
        "Energy \"and\" tech".to_string(),
        "line1\nline2".to_string(),
    ]];
    let csv = rows_to_csv(&rows);
    assert!(csv.starts_with("filing_uuid,filing_type,filing_year,"));
    assert!(csv.contains("\"Globex, Inc.\""));
    assert!(csv.contains("\"Energy \"\"and\"\" tech\""));
    assert!(csv.contains("\"line1\nline2\""));
    // Python csv writer: \r\n terminators on header and every row.
    assert!(csv.contains("\r\n"));
    assert!(!csv.contains(",\n"));
}

#[test]
fn pagination_follows_next_and_sleeps_anonymous_delay() {
    let dir = tempfile::tempdir().expect("tempdir");
    let out: PathBuf = dir.path().join("sub").join("senate.csv");
    let http = StubHttp::pages(vec![
        page(vec![filing_fixture()], Some("https://lda.senate.gov/api/v1/filings/?page=2")),
        page(vec![filing_fixture()], None),
    ]);
    let delays = RefCell::new(Vec::new());
    let n = fetch_to_csv(&params(), &out, &http, &|d| {
        delays.borrow_mut().push(d);
    })
    .expect("fetch");
    assert_eq!(n, 2);
    // First request carries params; second follows next verbatim.
    let seen = http.seen_urls.borrow();
    assert_eq!(seen.len(), 2);
    assert!(seen[0].contains("filing_year=2024"));
    assert_eq!(seen[1], "https://lda.senate.gov/api/v1/filings/?page=2");
    assert_eq!(*delays.borrow(), vec![ANON_PAGE_DELAY]);
    assert_eq!(ANON_PAGE_DELAY, Duration::from_secs(1));
    let body = std::fs::read_to_string(&out).expect("csv written");
    assert!(body.contains("uuid-1"));
}

#[test]
fn token_uses_short_delay_and_stops_at_max_pages() {
    let dir = tempfile::tempdir().expect("tempdir");
    let out: PathBuf = dir.path().join("senate.csv");
    let p = FetchParams {
        token: Some("t".to_string()),
        max_pages: 1,
        ..params()
    };
    let http = StubHttp::pages(vec![page(
        vec![filing_fixture()],
        Some("https://lda.senate.gov/api/v1/filings/?page=2"),
    )]);
    let delays = RefCell::new(Vec::new());
    let n = fetch_to_csv(&p, &out, &http, &|d| {
        delays.borrow_mut().push(d);
    })
    .expect("fetch");
    assert_eq!(n, 1);
    assert_eq!(http.seen_urls.borrow().len(), 1);
    // Sleep fires after following next, before the capped loop exits.
    assert_eq!(*delays.borrow(), vec![TOKEN_PAGE_DELAY]);
    assert_eq!(TOKEN_PAGE_DELAY, Duration::from_millis(300));
}

#[test]
fn page_error_keeps_rows_so_far_and_still_writes_csv() {
    let dir = tempfile::tempdir().expect("tempdir");
    let out: PathBuf = dir.path().join("senate.csv");
    let http = StubHttp::failing_on_second(page(vec![filing_fixture()], Some("https://next")));
    let n = fetch_to_csv(&params(), &out, &http, &|_| {}).expect("partial fetch ok");
    assert_eq!(n, 1);
    let body = std::fs::read_to_string(&out).expect("csv written");
    assert!(body.contains("uuid-1"));
}

#[test]
fn non_object_payload_stops_pagination() {
    let dir = tempfile::tempdir().expect("tempdir");
    let out: PathBuf = dir.path().join("senate.csv");
    let http = StubHttp::pages(vec![serde_json::json!([1, 2, 3])]);
    let n = fetch_to_csv(&params(), &out, &http, &|_| {}).expect("fetch ok");
    assert_eq!(n, 0);
    let body = std::fs::read_to_string(&out).expect("csv written");
    assert!(body.starts_with("filing_uuid,"));
}

#[test]
fn zero_max_pages_writes_header_only() {
    let dir = tempfile::tempdir().expect("tempdir");
    let out: PathBuf = dir.path().join("senate.csv");
    let p = FetchParams {
        max_pages: 0,
        ..params()
    };
    let http = StubHttp::pages(vec![]);
    let n = fetch_to_csv(&p, &out, &http, &|_| panic!("no sleep expected")).expect("fetch ok");
    assert_eq!(n, 0);
    let body = std::fs::read_to_string(&out).expect("csv written");
    assert_eq!(body.lines().count(), 1);
}
