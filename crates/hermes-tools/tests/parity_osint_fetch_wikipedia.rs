//! Parity oracles for `osint_fetch_wikipedia`, mirroring
//! `optional-skills/research/osint-investigation/scripts/fetch_wikipedia.py`
//! @ a6d60ed (266 LOC) plus the `_http.py` transport it rides on.
//!
//! All cases are offline: recorded JSON fixtures drive the pure parsers and
//! `fetch_with` (the `get_json` seam); no test touches the network.

use std::collections::HashMap;
use std::path::Path;

use hermes_tools::osint_fetch_wikipedia::{
    apply_label_batch, build_row, claims_url, collect_claim_facts, dedup_facts, escape_csv_field,
    fetch_with, labels_url, opensearch_url, parse_qid_for_title, parse_wp_search, qid_lookup_url,
    render_csv, summary_url, wikidata_date, write_csv_rows, WikiError, WikiRow, COLUMNS,
    DEFAULT_UA, WD_ACTION, WP_OPENSEARCH, WP_SUMMARY,
};
use serde_json::{json, Value};

// ── Constants ─────────────────────────────────────────────────────────────

#[test]
fn columns_match_upstream_order() {
    assert_eq!(
        COLUMNS,
        &[
            "source",
            "label",
            "description",
            "qid",
            "wikipedia_title",
            "wikipedia_url",
            "wikidata_url",
            "instance_of",
            "country",
            "occupation",
            "employer",
            "date_of_birth",
            "place_of_birth",
            "summary",
        ]
    );
}

#[test]
fn endpoints_and_user_agent_match_http_helper() {
    assert_eq!(WP_OPENSEARCH, "https://en.wikipedia.org/w/api.php");
    assert_eq!(
        WP_SUMMARY,
        "https://en.wikipedia.org/api/rest_v1/page/summary/"
    );
    assert_eq!(WD_ACTION, "https://www.wikidata.org/w/api.php");
    assert!(DEFAULT_UA.contains("hermes-osint-investigation/0.2"));
    assert!(DEFAULT_UA.contains("HERMES_OSINT_UA"));
}

// ── URL builders ──────────────────────────────────────────────────────────

#[test]
fn opensearch_url_encodes_and_clamps_to_20() {
    let url = opensearch_url("Alan Turing", 5);
    assert!(url.starts_with("https://en.wikipedia.org/w/api.php?"));
    assert!(url.contains("action=opensearch"));
    assert!(url.contains("search=Alan+Turing"));
    assert!(url.contains("limit=5"));
    assert!(url.contains("format=json"));
    let clamped = opensearch_url("x", 99);
    assert!(clamped.contains("limit=20"));
}

#[test]
fn summary_url_underscores_spaces_then_quotes() {
    assert_eq!(
        summary_url("Alan Turing"),
        "https://en.wikipedia.org/api/rest_v1/page/summary/Alan_Turing"
    );
    // `/` stays unquoted (urllib quote default safe="/"); non-ASCII is UTF-8 encoded.
    assert_eq!(
        summary_url("A/B C"),
        "https://en.wikipedia.org/api/rest_v1/page/summary/A/B_C"
    );
    assert!(summary_url("Müller").contains("%C3%BC"));
}

#[test]
fn qid_lookup_url_carries_pageprops_params() {
    let url = qid_lookup_url("Alan Turing");
    assert!(url.contains("action=query"));
    assert!(url.contains("prop=pageprops"));
    assert!(url.contains("ppprop=wikibase_item"));
    assert!(url.contains("titles=Alan+Turing"));
    assert!(url.contains("redirects=1"));
}

#[test]
fn claims_and_labels_urls_shape() {
    let claims = claims_url("Q7259");
    assert!(claims.contains("action=wbgetentities"));
    assert!(claims.contains("ids=Q7259"));
    assert!(claims.contains("props=claims"));
    let labels = labels_url(&["Q5", "Q7259"]);
    assert!(labels.contains("props=labels"));
    assert!(labels.contains("languages=en"));
    // `|` is percent-encoded by urlencode, as upstream sends it.
    assert!(labels.contains("ids=Q5%7CQ7259"));
}

// ── OpenSearch parsing ────────────────────────────────────────────────────

#[test]
fn parse_search_hits_with_padding() {
    let data = json!([
        "q",
        ["Ada Lovelace", "Alan Turing"],
        ["d1"],
        ["u1", "u2", "u3"]
    ]);
    let hits = parse_wp_search(&data);
    assert_eq!(hits.len(), 2);
    assert_eq!(hits[0].title, "Ada Lovelace");
    assert_eq!(hits[0].description, "d1");
    assert_eq!(hits[0].url, "u1");
    // Missing desc/url pads to "" (upstream indexes guarded by length check).
    assert_eq!(hits[1].description, "");
    assert_eq!(hits[1].url, "u2");
}

#[test]
fn parse_search_rejects_short_or_object_payloads() {
    assert!(parse_wp_search(&json!(["q", ["A"]])).is_empty());
    assert!(parse_wp_search(&json!({"error": 1})).is_empty());
    assert!(parse_wp_search(&Value::Null).is_empty());
}

// ── QID parsing ───────────────────────────────────────────────────────────

#[test]
fn parse_qid_returns_first_wikibase_item() {
    let data = json!({
        "query": {"pages": {
            "123": {"pageprops": {"wikibase_item": "Q7259"}},
            "124": {"pageprops": {"wikibase_item": "Q42"}}
        }}
    });
    assert_eq!(parse_qid_for_title(&data), "Q7259");
}

#[test]
fn parse_qid_miss_yields_empty() {
    assert_eq!(parse_qid_for_title(&json!({"query": {"pages": {}}})), "");
    assert_eq!(
        parse_qid_for_title(&json!({"query": {"pages": {"1": {"missing": true}}}})),
        ""
    );
    assert_eq!(parse_qid_for_title(&json!({})), "");
}

// ── Dates and claim facts ─────────────────────────────────────────────────

#[test]
fn wikidata_date_extracts_iso_day() {
    assert_eq!(
        wikidata_date("+1955-10-28T00:00:00Z"),
        Some("1955-10-28".to_string())
    );
    assert_eq!(
        wikidata_date("-0044-03-15T00:00:00Z"),
        Some("0044-03-15".to_string())
    );
    assert_eq!(wikidata_date("nope"), None);
}

#[test]
fn collect_claims_routes_slots_and_defers_qids() {
    let claims = json!({
        "P31": [{"mainsnak": {"datavalue": {"type": "wikibase-entityid", "value": {"id": "Q5"}}}}],
        "P17": [{"mainsnak": {"datavalue": {"type": "wikibase-entityid", "value": {"id": "Q29"}}}}],
        "P27": [{"mainsnak": {"datavalue": {"type": "wikibase-entityid", "value": {"id": "Q29"}}}}],
        "P106": [{"mainsnak": {"datavalue": {"type": "wikibase-entityid", "value": {"id": "Q901"}}}}],
        "P569": [{"mainsnak": {"datavalue": {"type": "time", "value": {"time": "+1912-06-23T00:00:00Z"}}}}],
        "P108": [{"mainsnak": {"datavalue": {"type": "string", "value": "Bletchley Park"}}}],
        "P999": [{"mainsnak": {"datavalue": {"type": "string", "value": "ignored"}}}]
    });
    let map = claims.as_object().unwrap();
    let (facts, qid_to_slots) = collect_claim_facts(map);
    // Dates and strings land immediately; QIDs wait for labels.
    assert_eq!(facts["date_of_birth"], vec!["1912-06-23".to_string()]);
    assert_eq!(facts["employer"], vec!["Bletchley Park".to_string()]);
    assert!(!facts.contains_key("instance_of"));
    // P17 + P27 share the country slot for one QID.
    assert_eq!(qid_to_slots["Q29"], vec!["country".to_string()]);
    assert_eq!(qid_to_slots["Q5"], vec!["instance_of".to_string()]);
    // Unknown properties never leak into any slot.
    assert!(!facts.values().any(|v| v.contains(&"ignored".to_string())));
}

#[test]
fn labels_resolve_with_qid_fallback_then_dedup() {
    let claims = json!({
        "P31": [
            {"mainsnak": {"datavalue": {"type": "wikibase-entityid", "value": {"id": "Q5"}}}},
            {"mainsnak": {"datavalue": {"type": "wikibase-entityid", "value": {"id": "Q5"}}}}
        ],
        "P19": [{"mainsnak": {"datavalue": {"type": "wikibase-entityid", "value": {"id": "Q84"}}}}]
    });
    let (mut facts, slots) = collect_claim_facts(claims.as_object().unwrap());
    let entities = json!({
        "Q5": {"labels": {"en": {"value": "human"}}},
        "Q84": {}
    });
    apply_label_batch(&mut facts, &slots, entities.as_object().unwrap());
    // Q84 has no English label: the QID itself is the value.
    assert_eq!(facts["place_of_birth"], vec!["Q84".to_string()]);
    dedup_facts(&mut facts);
    // Duplicate Q5 references collapse to one label, order kept.
    assert_eq!(facts["instance_of"], vec!["human".to_string()]);
}

// ── Row building ──────────────────────────────────────────────────────────

fn sample_facts() -> hermes_tools::osint_fetch_wikipedia::Facts {
    let mut facts = hermes_tools::osint_fetch_wikipedia::Facts::new();
    facts.insert("instance_of".to_string(), vec!["human".to_string()]);
    facts.insert("country".to_string(), vec!["United Kingdom".to_string()]);
    facts.insert("date_of_birth".to_string(), vec!["1912-06-23".to_string()]);
    facts
}

#[test]
fn build_row_prefers_summary_description_and_trims() {
    let summary = json!({"description": "  mathematician  ", "extract": "a\nb"});
    let row = build_row(
        "Alan Turing",
        "hit desc",
        "https://x",
        &summary,
        "Q7259",
        &sample_facts(),
    );
    assert_eq!(row.source, "wikipedia+wikidata");
    assert_eq!(row.description, "mathematician");
    assert_eq!(row.wikidata_url, "https://www.wikidata.org/wiki/Q7259");
    assert_eq!(row.summary, "a b");
}

#[test]
fn build_row_falls_back_without_qid_or_summary() {
    let row = build_row("X", "  hit desc ", "u", &json!({}), "", &sample_facts());
    assert_eq!(row.source, "wikipedia");
    assert_eq!(row.description, "hit desc");
    assert_eq!(row.wikidata_url, "");
    // Dates present upstream are sliced to 10 chars of the joined string.
    assert_eq!(row.date_of_birth, "1912-06-23");
}

#[test]
fn build_row_truncates_joined_dates_and_long_extract() {
    let mut facts = hermes_tools::osint_fetch_wikipedia::Facts::new();
    facts.insert(
        "date_of_birth".to_string(),
        vec!["1912-06-23".to_string(), "1912-06-24".to_string()],
    );
    let row = build_row(
        "X",
        "d",
        "u",
        &json!({"extract": "z".repeat(2000)}),
        "Q1",
        &facts,
    );
    assert_eq!(row.date_of_birth, "1912-06-23");
    assert_eq!(row.summary.chars().count(), 1000);
}

#[test]
fn build_row_empty_facts_yields_empty_slots() {
    let row = build_row(
        "X",
        "d",
        "u",
        &json!({}),
        "",
        &hermes_tools::osint_fetch_wikipedia::Facts::new(),
    );
    assert_eq!(row.date_of_birth, "");
    assert_eq!(row.instance_of, "");
    assert_eq!(row.summary, "");
}

// ── CSV ───────────────────────────────────────────────────────────────────

#[test]
fn csv_escape_minimal_quoting() {
    assert_eq!(escape_csv_field("plain"), "plain");
    assert_eq!(escape_csv_field("a,b"), "\"a,b\"");
    assert_eq!(escape_csv_field("say \"hi\""), "\"say \"\"hi\"\"\"");
    assert_eq!(escape_csv_field("a\nb"), "\"a\nb\"");
}

#[test]
fn render_csv_header_and_crlf_endings() {
    let out = render_csv(&[]);
    assert_eq!(out, format!("{}\r\n", COLUMNS.join(",")));
    let row = WikiRow {
        source: "wikipedia".to_string(),
        label: "A,B".to_string(),
        description: "d".to_string(),
        qid: "".to_string(),
        wikipedia_title: "A,B".to_string(),
        wikipedia_url: "u".to_string(),
        wikidata_url: "".to_string(),
        instance_of: "".to_string(),
        country: "".to_string(),
        occupation: "".to_string(),
        employer: "".to_string(),
        date_of_birth: "".to_string(),
        place_of_birth: "".to_string(),
        summary: "s".to_string(),
    };
    let out = render_csv(&[row]);
    let lines: Vec<&str> = out.split("\r\n").collect();
    assert_eq!(lines.len(), 3); // header, row, trailing empty after final CRLF
    assert!(lines[1].contains("\"A,B\""));
}

#[test]
fn write_csv_creates_parents() {
    let dir = tempfile::TempDir::new().unwrap();
    let path = dir.path().join("sub").join("out.csv");
    write_csv_rows(&path, &[]).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.starts_with(&COLUMNS.join(",")));
}

// ── fetch_with fixtures ───────────────────────────────────────────────────

fn search_fixture() -> Value {
    json!([
        "ada",
        ["Ada Lovelace", ""],
        ["mathematician", ""],
        ["https://en.wikipedia.org/wiki/Ada_Lovelace", ""]
    ])
}

fn get_for_full() -> HashMap<String, Value> {
    let mut m = HashMap::new();
    m.insert("search".to_string(), search_fixture());
    m.insert(
        "summary".to_string(),
        json!({"description": "mathematician", "extract": "first\nsecond"}),
    );
    m.insert(
        "qid".to_string(),
        json!({"query": {"pages": {"1": {"pageprops": {"wikibase_item": "Q7259"}}}}}),
    );
    m.insert(
        "claims".to_string(),
        json!({"entities": {"Q7259": {"claims": {
            "P31": [{"mainsnak": {"datavalue": {"type": "wikibase-entityid", "value": {"id": "Q5"}}}}],
            "P569": [{"mainsnak": {"datavalue": {"type": "time", "value": {"time": "+1815-12-10T00:00:00Z"}}}}]
        }}}}),
    );
    m.insert(
        "labels".to_string(),
        json!({"entities": {"Q5": {"labels": {"en": {"value": "human"}}}}}),
    );
    m
}

fn route(map: &HashMap<String, Value>) -> impl Fn(&str) -> Result<Value, WikiError> + '_ {
    move |url: &str| {
        if url.contains("action=opensearch") {
            Ok(map["search"].clone())
        } else if url.contains("/page/summary/") {
            Ok(map["summary"].clone())
        } else if url.contains("prop=pageprops") {
            Ok(map["qid"].clone())
        } else if url.contains("props=claims") {
            Ok(map["claims"].clone())
        } else if url.contains("props=labels") {
            Ok(map["labels"].clone())
        } else {
            Err(WikiError::Http("unexpected url".to_string()))
        }
    }
}

fn read_rows(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap()
}

#[test]
fn fetch_with_writes_enriched_row() {
    let map = get_for_full();
    let dir = tempfile::TempDir::new().unwrap();
    let out = dir.path().join("wiki.csv");
    let n = fetch_with("ada", 5, false, &out, &route(&map)).unwrap();
    assert_eq!(n, 1);
    let text = read_rows(&out);
    assert!(text.starts_with(&COLUMNS.join(",")));
    assert!(text.contains("Ada Lovelace"));
    assert!(text.contains("wikipedia+wikidata"));
    assert!(text.contains("Q7259"));
    assert!(text.contains("https://www.wikidata.org/wiki/Q7259"));
    assert!(text.contains("human"));
    assert!(text.contains("1815-12-10"));
    assert!(text.contains("first second"));
}

#[test]
fn fetch_with_no_wikidata_skips_qid_and_wikidata() {
    let map = get_for_full();
    let dir = tempfile::TempDir::new().unwrap();
    let out = dir.path().join("wiki.csv");
    let seen = std::cell::RefCell::new(Vec::<String>::new());
    let get = |url: &str| {
        seen.borrow_mut().push(url.to_string());
        route(&map)(url)
    };
    let n = fetch_with("ada", 5, true, &out, &get).unwrap();
    assert_eq!(n, 1);
    let urls = seen.borrow().join("\n");
    assert!(!urls.contains("pageprops"));
    assert!(!urls.contains("wbgetentities"));
    let text = read_rows(&out);
    assert!(text.contains("wikipedia,"));
    assert!(!text.contains("Q7259"));
}

#[test]
fn fetch_with_skips_empty_titles_and_empty_rows() {
    let mut map = get_for_full();
    map.insert(
        "search".to_string(),
        json!(["q", ["", "Ada Lovelace"], ["", "d"], ["", "u"]]),
    );
    let dir = tempfile::TempDir::new().unwrap();
    let out = dir.path().join("wiki.csv");
    let n = fetch_with("q", 5, true, &out, &route(&map)).unwrap();
    assert_eq!(n, 1);
}

#[test]
fn fetch_with_empty_search_writes_header_only() {
    let mut map = get_for_full();
    map.insert("search".to_string(), json!(["q", [], [], []]));
    let dir = tempfile::TempDir::new().unwrap();
    let out = dir.path().join("wiki.csv");
    let n = fetch_with("nobody-xyz", 5, false, &out, &route(&map)).unwrap();
    assert_eq!(n, 0);
    assert_eq!(read_rows(&out), format!("{}\r\n", COLUMNS.join(",")));
}

#[test]
fn fetch_with_propagates_search_failure() {
    let dir = tempfile::TempDir::new().unwrap();
    let out = dir.path().join("wiki.csv");
    let err = fetch_with("ada", 5, false, &out, &|_: &str| {
        Err(WikiError::Http("down".to_string()))
    })
    .unwrap_err();
    assert!(err.to_string().contains("down"));
    assert!(!out.exists());
}

#[test]
fn fetch_with_summary_failure_still_writes_row() {
    let map = get_for_full();
    let dir = tempfile::TempDir::new().unwrap();
    let out = dir.path().join("wiki.csv");
    let get = |url: &str| {
        if url.contains("/page/summary/") {
            return Err(WikiError::Http("flaky".to_string()));
        }
        route(&map)(url)
    };
    let n = fetch_with("ada", 5, true, &out, &get).unwrap();
    assert_eq!(n, 1);
    let text = read_rows(&out);
    // Hit description survives when the summary lookup fails.
    assert!(text.contains("mathematician"));
}
