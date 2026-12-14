//! Parity oracles for `osint_fetch_opencorporates` @ a6d60ed.
//!
//! Mirrors `optional-skills/research/osint-investigation/scripts/fetch_opencorporates.py`
//! (191 LOC): API/HTML URL shapes, JSON + HTML parsing, API/HTML row mapping,
//! limit truncation, CSV output, and user-facing messages.
//!
//! Checks deferred to CI — agent execution disabled (RULES §0.1).

use hermes_tools::osint_fetch_opencorporates::{
    api_companies_to_rows, api_company_to_row, api_fallback_message, build_api_url,
    build_html_url, csv_escape, done_message, html_company_to_row, parse_api_companies,
    parse_html_companies, py_repr, resolve_token, rows_to_csv_string, str_field,
    token_missing_message, write_rows_to_csv, zero_matches_message, CompanyRow, HtmlCompany,
    COLUMNS,
};
use serde_json::json;
use std::path::PathBuf;

fn html_hit(name: &str, path: &str, jur: &str, num: &str) -> HtmlCompany {
    HtmlCompany {
        name: name.to_string(),
        opencorporates_url: format!("https://opencorporates.com{path}"),
        jurisdiction_code: jur.to_string(),
        company_number: num.to_string(),
    }
}

#[test]
fn api_url_orders_params_and_caps_per_page() {
    let url = build_api_url("acme ltd", Some("us_ny"), "tok", 50);
    assert!(url.starts_with("https://api.opencorporates.com/v0.4/companies/search?"));
    let query = url.split('?').nth(1).unwrap();
    let parts: Vec<&str> = query.split('&').collect();
    assert_eq!(parts[0], "q=acme+ltd");
    assert_eq!(parts[1], "api_token=tok");
    assert_eq!(parts[2], "per_page=50");
    assert_eq!(parts[3], "jurisdiction_code=us_ny");
    // per_page caps at 100.
    assert!(build_api_url("x", None, "tok", 500).contains("per_page=100"));
    // No jurisdiction param when absent/empty.
    assert!(!build_api_url("x", None, "tok", 10).contains("jurisdiction_code"));
    assert!(!build_api_url("x", Some(""), "tok", 10).contains("jurisdiction_code"));
}

#[test]
fn api_url_encodes_specials_quote_plus() {
    let url = build_api_url("a&b=c d", None, "t+k", 10);
    assert!(url.contains("q=a%26b%3Dc+d"));
    assert!(url.contains("api_token=t%2Bk"));
}

#[test]
fn html_url_encodes_query_and_checkmark() {
    let url = build_html_url("acme ltd");
    assert_eq!(
        url,
        "https://opencorporates.com/companies?q=acme+ltd&utf8=%E2%9C%93"
    );
}

#[test]
fn parse_api_companies_extracts_company_dicts() {
    let payload = json!({
        "results": {
            "companies": [
                {"company": {"name": "Acme", "company_number": "1"}},
                {"company": {"name": "Beta"}},
                "not-a-dict",
                {"no_company": true},
                {"company": null},
            ]
        }
    });
    let companies = parse_api_companies(&payload);
    // Non-dict list entries are skipped; dict entries always yield a company
    // object (missing/null normalizes to {}).
    assert_eq!(companies.len(), 4);
    assert_eq!(companies[0].get("name").unwrap(), "Acme");
    assert_eq!(companies[2].as_object().unwrap().len(), 0);
}

#[test]
fn parse_api_companies_rejects_non_dict_payloads() {
    for payload in [json!([]), json!("x"), json!(null), json!({"results": {}})] {
        assert!(parse_api_companies(&payload).is_empty());
    }
    assert!(parse_api_companies(&json!({"results": {"companies": {}}})).is_empty());
}

#[test]
fn parse_html_companies_extracts_full_hit() {
    let body = r#"<ul><li class="company search-result"><a href="/companies/us_ny/12345">Acme Ltd</a><span class="jurisdiction">US NY</span><dt>Company Number</dt><dd>12345</dd></li></ul>"#;
    let hits = parse_html_companies(body, 50);
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].name, "Acme Ltd");
    assert_eq!(
        hits[0].opencorporates_url,
        "https://opencorporates.com/companies/us_ny/12345"
    );
    assert_eq!(hits[0].jurisdiction_code, "US NY");
    assert_eq!(hits[0].company_number, "12345");
}

#[test]
fn parse_html_companies_tolerates_missing_optionals_and_caps_limit() {
    let body = r#"<li CLASS="Company"><A HREF="/companies/gb/1">One</A></li><li class="company"><a href="/companies/gb/2">Two</a></li>"#;
    let hits = parse_html_companies(body, 10);
    assert_eq!(hits.len(), 2);
    assert_eq!(hits[0].jurisdiction_code, "");
    assert_eq!(hits[0].company_number, "");
    let capped = parse_html_companies(body, 1);
    assert_eq!(capped.len(), 1);
    assert_eq!(capped[0].name, "One");
    assert!(parse_html_companies(body, 0).is_empty());
}

#[test]
fn api_row_maps_all_columns_with_fallbacks() {
    let company = json!({
        "name": "Acme",
        "company_number": "42",
        "jurisdiction_code": "us_de",
        "incorporation_date": "2001-02-03",
        "dissolution_date": "",
        "company_type": "llc",
        "current_status": "",
        "inactive": "Dissolved",
        "registered_address_in_full": "1 Main St",
        "opencorporates_url": "https://opencorporates.com/companies/us_de/42",
        "officers": {"total_count": 3},
    });
    let row = api_company_to_row(&company, "api");
    assert_eq!(row.name, "Acme");
    assert_eq!(row.company_number, "42");
    assert_eq!(row.jurisdiction_code, "us_de");
    assert_eq!(row.jurisdiction_name, "");
    assert_eq!(row.incorporation_date, "2001-02-03");
    assert_eq!(row.company_type, "llc");
    // Empty current_status falls back to inactive.
    assert_eq!(row.status, "Dissolved");
    assert_eq!(row.registered_address, "1 Main St");
    assert_eq!(row.officers_count, "3");
    assert_eq!(row.source, "api");
    // current_status wins when present.
    let preferred = json!({"current_status": "Active", "inactive": "Dissolved"});
    assert_eq!(api_company_to_row(&preferred, "api").status, "Active");
    // Missing/empty officers yields "".
    for officers in [json!(null), json!({}), json!({"other": 1})] {
        let c = json!({"officers": officers});
        assert_eq!(api_company_to_row(&c, "api").officers_count, "");
    }
}

#[test]
fn html_row_keeps_limited_fields_rest_empty() {
    let hit = html_hit("Acme", "/companies/gb/9", "GB", "9");
    let row = html_company_to_row(&hit, "html");
    assert_eq!(row.name, "Acme");
    assert_eq!(row.company_number, "9");
    assert_eq!(row.jurisdiction_code, "GB");
    assert_eq!(row.opencorporates_url, "https://opencorporates.com/companies/gb/9");
    assert_eq!(row.source, "html");
    assert_eq!(row.jurisdiction_name, "");
    assert_eq!(row.incorporation_date, "");
    assert_eq!(row.status, "");
    assert_eq!(row.registered_address, "");
    assert_eq!(row.officers_count, "");
}

#[test]
fn api_rows_truncate_to_limit() {
    let companies = vec![json!({"name": "a"}), json!({"name": "b"}), json!({"name": "c"})];
    let rows = api_companies_to_rows(&companies, "api", 2);
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].name, "a");
    assert_eq!(rows[1].name, "b");
}

#[test]
fn str_field_stringifies_scalars_and_blanks_rest() {
    assert_eq!(str_field(Some(&json!("x"))), "x");
    assert_eq!(str_field(Some(&json!(3))), "3");
    assert_eq!(str_field(Some(&json!(true))), "true");
    assert_eq!(str_field(Some(&json!(null))), "");
    assert_eq!(str_field(None), "");
    assert_eq!(str_field(Some(&json!({"a": 1}))), "");
}

#[test]
fn csv_header_matches_columns_and_quotes_minimal() {
    let rows: Vec<CompanyRow> = vec![];
    let text = rows_to_csv_string(&rows);
    assert_eq!(text, format!("{}\r\n", COLUMNS.join(",")));
    assert_eq!(csv_escape("plain"), "plain");
    assert_eq!(csv_escape("a,b"), "\"a,b\"");
    assert_eq!(csv_escape("say \"hi\""), "\"say \"\"hi\"\"\"");
    assert_eq!(csv_escape("a\nb"), "\"a\nb\"");
    let row = CompanyRow {
        name: "Acme, Ltd".to_string(),
        company_number: "1".to_string(),
        jurisdiction_code: "".to_string(),
        jurisdiction_name: "".to_string(),
        incorporation_date: "".to_string(),
        dissolution_date: "".to_string(),
        company_type: "".to_string(),
        status: "".to_string(),
        registered_address: "".to_string(),
        opencorporates_url: "u".to_string(),
        officers_count: "".to_string(),
        source: "api".to_string(),
    };
    let text = rows_to_csv_string(&[row]);
    assert!(text.contains("\"Acme, Ltd\",1,,,,,,,,u,,api\r\n"));
}

#[test]
fn write_csv_creates_parents_and_roundtrips() {
    let dir = tempfile::tempdir().unwrap();
    let out: PathBuf = dir.path().join("nested").join("out.csv");
    let hit = html_hit("Acme", "/companies/gb/1", "GB", "1");
    let rows = vec![html_company_to_row(&hit, "html")];
    write_rows_to_csv(&out, &rows).unwrap();
    let text = std::fs::read_to_string(&out).unwrap();
    assert!(text.starts_with(&COLUMNS.join(",")));
    assert!(text.contains("Acme,1,GB,,,,,,,https://opencorporates.com/companies/gb/1,,html"));
}

#[test]
fn messages_match_upstream_wording() {
    assert_eq!(done_message(2, "out.csv"), "Wrote 2 OpenCorporates rows to out.csv");
    assert_eq!(py_repr("acme"), "'acme'");
    assert_eq!(
        zero_matches_message("acme", None),
        "OpenCorporates: 0 matches for query='acme'."
    );
    assert_eq!(
        zero_matches_message("acme", Some("us_ny")),
        "OpenCorporates: 0 matches for query='acme' jurisdiction='us_ny'."
    );
    assert_eq!(
        zero_matches_message("acme", Some("")),
        "OpenCorporates: 0 matches for query='acme'."
    );
    assert!(token_missing_message().contains("OPENCORPORATES_API_TOKEN not set"));
    assert!(token_missing_message().contains("https://opencorporates.com/api_accounts/new"));
    assert_eq!(
        api_fallback_message("boom"),
        "OpenCorporates API call failed (boom); falling back to HTML."
    );
}

#[test]
fn resolve_token_prefers_explicit_then_env() {
    assert_eq!(
        resolve_token(Some("tok")).as_deref(),
        Some("tok")
    );
    assert_eq!(resolve_token(Some("")), resolve_token(None));
}
