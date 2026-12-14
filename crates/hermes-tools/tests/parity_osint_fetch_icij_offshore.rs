//! Parity oracles for
//! `optional-skills/research/osint-investigation/scripts/fetch_icij_offshore.py`
//! @ a6d60ed (234 LOC).
//!
//! Upstream has no dedicated test file; the contract is the script itself:
//! query normalization, substring matching, per-target needle skip, first
//! CSV per pattern, name + jurisdiction filtering, `sourceID`/`source`
//! fallback, `entity_url` shape, `QUOTE_MINIMAL` CSV with `\r\n`, parent-dir
//! creation, 30-day cache reuse, and stderr texts.
//!
//! Checks deferred to CI — agent execution disabled (RULES §0.1).

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use hermes_tools::osint_fetch_icij_offshore::{
    build_needles, cache_dir_from_env, collect_matches, csv_escape_field, downloading_message,
    empty_matches_message, fetch_to_csv_with, has_search_target, host_of, map_record,
    must_supply_message, needle_matches, normalize_jurisdiction, normalize_query, parse_csv,
    python_repr, render_csv, select_csv_index, should_reuse_zip, write_rows_csv, FetchOptions,
    IcijOffshoreError, NamedCsv, BULK_URL, COLUMNS, TARGETS, USER_AGENT,
};

fn csv(name: &str, text: &str) -> NamedCsv {
    NamedCsv {
        name: name.to_string(),
        text: text.to_string(),
    }
}

const ENTITIES: &str = "node_id,name,jurisdiction_description,countries,country_codes,incorporation_date,inactivation_date,sourceID,source\n\
100,Acme Holdings Ltd,British Virgin Islands,British Virgin Islands,VGB,2007-03-01,,Panama Papers,\n\
101,,Panama,Panama,PAN,2009-01-01,,,\n\
102,Beta Corp,Panama,Panama,PAN,2010-05-05,2019-01-01,,Paradise Papers\n";

const OFFICERS: &str = "node_id,name,jurisdiction_description,countries,country_codes\n\
200,John Smith,British Virgin Islands,British Virgin Islands,VGB\n\
201,Acme Holdings Ltd,,United States,USA\n";

const INTERMEDIARIES: &str =
    "node_id,name,jurisdiction_description,countries,country_codes,sourceID\n\
300,Acme Agent,Panama,Panama,PAN,Offshore Leaks\n";

fn all_csvs() -> Vec<NamedCsv> {
    vec![
        csv("full-oldb/Nodes - entities.csv", ENTITIES),
        csv("full-oldb/Nodes_officers.CSV", OFFICERS),
        csv("full-oldb/nodes-INTERMEDIARIES.csv", INTERMEDIARIES),
    ]
}

fn opts(out: &Path) -> FetchOptions {
    FetchOptions::new(out.to_string_lossy().to_string(), PathBuf::from("/cache"))
}

fn stub_ok(out: &Path) -> FetchOptions {
    opts(out)
}

#[test]
fn normalize_uppercases_and_collapses_punctuation() {
    assert_eq!(normalize_query("Acme Corp."), "ACME CORP");
    assert_eq!(normalize_query("  hello\tworld\n"), "HELLO WORLD");
    assert_eq!(normalize_query("o'brien-smith"), "O BRIEN SMITH");
    assert_eq!(
        normalize_query("caf\u{e9} M\u{fc}ller!"),
        "CAF\u{c9} M\u{dc}LLER"
    );
    assert_eq!(normalize_query(""), "");
}

#[test]
fn needle_match_is_case_insensitive_substring() {
    assert!(needle_matches("ACME", "xx acme yy"));
    assert!(needle_matches("ACME", "xx AcMe yy"));
    assert!(!needle_matches("ACME", "xx acm yy"));
    assert!(!needle_matches("BETA", ""));
}

#[test]
fn python_repr_single_quotes_and_escapes() {
    assert_eq!(python_repr("abc"), "'abc'");
    assert_eq!(python_repr("a'b"), "'a\\'b'");
    assert_eq!(python_repr("a\\b"), "'a\\\\b'");
    assert_eq!(python_repr("a\nb\rc\td"), "'a\\nb\\rc\\td'");
    assert_eq!(
        empty_matches_message(Some("X"), None, Some("Panama")),
        "ICIJ: 0 matches for entity='X', jurisdiction='Panama'. The bulk database covers offshore leaks (Panama, Paradise, Pandora, Bahamas, Offshore Leaks). Most private US individuals are NOT in it."
    );
    assert!(empty_matches_message(None, Some("O'B"), None).contains("officer='O\\'B'"));
}

#[test]
fn needles_skip_empty_filters_and_jurisdiction_shape() {
    assert!(build_needles(None, None).is_empty());
    assert!(build_needles(Some(""), Some("")).is_empty());
    let n = build_needles(Some("Acme Ltd."), Some("Smith"));
    assert_eq!(
        n,
        vec![
            ("Entity".to_string(), "ACME LTD".to_string()),
            ("Officer".to_string(), "SMITH".to_string()),
        ]
    );
    assert_eq!(normalize_jurisdiction(None), None);
    assert_eq!(normalize_jurisdiction(Some("")), None);
    assert_eq!(
        normalize_jurisdiction(Some("British Virgin Islands")),
        Some("BRITISH VIRGIN ISLANDS".to_string())
    );
    assert!(!has_search_target(None, None, None));
    assert!(!has_search_target(Some(""), Some(""), Some("")));
    assert!(has_search_target(Some("x"), None, None));
    assert!(has_search_target(None, None, Some("Panama")));
    assert_eq!(
        must_supply_message(),
        "must supply at least one of --entity / --officer / --jurisdiction"
    );
}

#[test]
fn cache_dir_prefers_env_and_reuse_needs_fresh_file() {
    assert_eq!(
        cache_dir_from_env(Some("/tmp/c"), Path::new("/home/u")),
        PathBuf::from("/tmp/c/icij")
    );
    assert_eq!(
        cache_dir_from_env(Some(""), Path::new("/home/u")),
        PathBuf::from("/home/u/.cache/hermes-osint/icij")
    );
    assert_eq!(
        cache_dir_from_env(None, Path::new("/home/u")),
        PathBuf::from("/home/u/.cache/hermes-osint/icij")
    );
    assert!(should_reuse_zip(true, false, 29.9));
    assert!(!should_reuse_zip(true, false, 30.0));
    assert!(!should_reuse_zip(true, false, 45.0));
    assert!(!should_reuse_zip(true, true, 1.0));
    assert!(!should_reuse_zip(false, false, 1.0));
    assert_eq!(
        downloading_message(Path::new("/c/icij/full-oldb.zip")),
        "Downloading ICIJ bulk database (~70 MB) to /c/icij/full-oldb.zip"
    );
    assert_eq!(host_of(BULK_URL), "offshoreleaks-data.icij.org");
    assert_eq!(USER_AGENT, "hermes-agent osint-investigation skill");
    assert_eq!(COLUMNS.len(), 11);
    assert_eq!(TARGETS.len(), 3);
}

#[test]
fn select_csv_is_first_case_insensitive_match() {
    let names = [
        "a/NODES-Entities.csv",
        "b/nodes-entities2.csv",
        "c/notes.txt",
    ];
    let lower: Vec<&str> = names.to_vec();
    assert_eq!(select_csv_index(&lower, "nodes-entities"), Some(0));
    assert_eq!(select_csv_index(&lower, "NODES-OFFICERS"), None);
    assert_eq!(
        select_csv_index(&["x/nodes-officers.txt"], "nodes-officers"),
        None
    );
}

#[test]
fn csv_parses_quotes_commas_and_newlines() {
    let text = "a,b,c\r\n1,\"x, y\",\"p\"\"q\"\r\n2,\"multi\nline\",z\r\n";
    let (header, maps) = parse_csv(text);
    assert_eq!(
        header,
        vec!["a".to_string(), "b".to_string(), "c".to_string()]
    );
    assert_eq!(maps.len(), 2);
    assert_eq!(maps[0]["b"], "x, y");
    assert_eq!(maps[0]["c"], "p\"q");
    assert_eq!(maps[1]["b"], "multi\nline");
    let (h2, m2) = parse_csv("a,b\n1\n2,3,4\n");
    assert_eq!(h2, vec!["a".to_string(), "b".to_string()]);
    assert_eq!(m2[0]["a"], "1");
    assert_eq!(m2[0]["b"], "");
    assert_eq!(m2[1]["b"], "3");
    assert_eq!(csv_escape_field("plain"), "plain");
    assert_eq!(csv_escape_field("a,b"), "\"a,b\"");
    assert_eq!(csv_escape_field("say \"hi\""), "\"say \"\"hi\"\"\"");
    assert_eq!(csv_escape_field("a\nb"), "\"a\nb\"");
}

#[test]
fn record_maps_fallbacks_and_skips_empty_names() {
    let mut rec = HashMap::new();
    rec.insert("node_id".to_string(), " 42 ".to_string());
    rec.insert("name".to_string(), "Acme".to_string());
    rec.insert("jurisdiction_description".to_string(), "".to_string());
    rec.insert("country_codes".to_string(), "VGB".to_string());
    rec.insert("sourceID".to_string(), "".to_string());
    rec.insert("source".to_string(), "Leak".to_string());
    let row = map_record("Entity", &rec).expect("row");
    assert_eq!(row.node_id, "42");
    assert_eq!(row.jurisdiction, "VGB");
    assert_eq!(row.source, "Leak");
    assert_eq!(row.entity_url, "https://offshoreleaks.icij.org/nodes/42");
    assert_eq!(row.connections, "");
    rec.insert("name".to_string(), "   ".to_string());
    assert!(map_record("Entity", &rec).is_none());
    let mut no_id = HashMap::new();
    no_id.insert("name".to_string(), "No Id".to_string());
    let row = map_record("Officer", &no_id).expect("row");
    assert_eq!(row.entity_url, "");
    assert_eq!(row.node_type, "Officer");
}

#[test]
fn entity_only_search_skips_officers_and_intermediaries() {
    let needles = build_needles(Some("Acme"), None);
    let rows = collect_matches(&all_csvs(), &needles, None, 500);
    // Entities row 100 only: officers row 201 and intermediaries row 300
    // hold the needle but their targets are skipped without a jurisdiction.
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].node_id, "100");
    assert_eq!(rows[0].node_type, "Entity");
    assert_eq!(rows[0].source, "Panama Papers");
    assert_eq!(
        rows[0].entity_url,
        "https://offshoreleaks.icij.org/nodes/100"
    );
}

#[test]
fn officer_only_search_skips_entities() {
    let needles = build_needles(None, Some("Smith"));
    let rows = collect_matches(&all_csvs(), &needles, None, 500);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].node_id, "200");
    assert_eq!(rows[0].node_type, "Officer");
}

#[test]
fn entity_plus_officer_still_skips_intermediaries() {
    let needles = build_needles(Some("Acme"), Some("Smith"));
    let rows = collect_matches(&all_csvs(), &needles, None, 500);
    // Officer target uses its own needle only (`applicable or relevant`),
    // so officers row 201 (entity-name match) is missed — upstream quirk.
    let ids: Vec<&str> = rows.iter().map(|r| r.node_id.as_str()).collect();
    assert_eq!(ids, vec!["100", "200"]);
}

#[test]
fn jurisdiction_filter_opens_all_targets_and_checks_countries() {
    let needles = build_needles(Some("Acme"), None);
    let rows = collect_matches(&all_csvs(), &needles, Some("Panama"), 500);
    // Entities 100 is BVI (jurisdiction + countries both miss) → dropped;
    // officers 201 matches via the Entity needle on the countries fallback
    // (empty jurisdiction_description, countries="United States" misses
    // Panama) → dropped; intermediaries 300 matches needle + jurisdiction.
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].node_id, "300");
    assert_eq!(rows[0].node_type, "Intermediary");
    assert_eq!(rows[0].source, "Offshore Leaks");
}

#[test]
fn jurisdiction_only_sweep_matches_everything_in_jurisdiction() {
    let rows = collect_matches(&all_csvs(), &[], Some("Panama"), 500);
    let ids: Vec<&str> = rows.iter().map(|r| r.node_id.as_str()).collect();
    assert_eq!(ids, vec!["102", "300"]);
}

#[test]
fn limit_truncates_across_files_in_target_order() {
    let needles = build_needles(Some("Acme"), Some("Smith"));
    let rows = collect_matches(&all_csvs(), &needles, None, 1);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].node_id, "100");
    // Jurisdiction sweep hits entities before intermediaries: limit 1 pins
    // the first target file (inner + outer break, like upstream).
    let rows = collect_matches(&all_csvs(), &[], Some("Panama"), 1);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].node_id, "102");
}

#[test]
fn write_renders_header_crlf_and_creates_parents() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("nested").join("icij.csv");
    let needles = build_needles(Some("Beta"), None);
    let rows = collect_matches(&all_csvs(), &needles, None, 500);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].inactivation_date, "2019-01-01");
    assert_eq!(rows[0].source, "Paradise Papers");
    write_rows_csv(&path, &rows).expect("write");
    let raw = std::fs::read_to_string(&path).expect("read");
    assert!(raw.starts_with("node_id,name,node_type,country_codes,countries,jurisdiction,incorporation_date,inactivation_date,source,entity_url,connections\r\n"));
    assert!(raw.contains("102,Beta Corp,Entity"));
}

#[test]
fn render_quotes_fields_minimally() {
    let needles = build_needles(Some("Beta"), None);
    let mut rows = collect_matches(&all_csvs(), &needles, None, 500);
    rows[0].name = "Beta, \"Quoted\" Corp".to_string();
    let text = render_csv(&rows);
    assert!(text.contains("\"Beta, \"\"Quoted\"\" Corp\""));
    assert!(text.ends_with("\r\n"));
}

#[test]
fn fetch_with_stubs_writes_csv_and_counts_rows() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("out.csv");
    let mut o = stub_ok(&path);
    o.entity = Some("Acme".to_string());
    let mut warns = Vec::new();
    let n = fetch_to_csv_with(
        &o,
        |_, _, _| Ok::<_, String>(PathBuf::from("/cache/icij/full-oldb.zip")),
        |_| Ok::<_, String>(all_csvs()),
        &mut |m: String| warns.push(m),
    )
    .expect("fetch");
    assert_eq!(n, 1);
    assert!(warns.is_empty());
    let raw = std::fs::read_to_string(&path).expect("read");
    assert!(raw.contains("Acme Holdings Ltd"));
}

#[test]
fn fetch_empty_result_writes_header_and_warns() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("empty.csv");
    let mut o = stub_ok(&path);
    o.officer = Some("Nobody Here".to_string());
    let mut warns = Vec::new();
    let n = fetch_to_csv_with(
        &o,
        |_, _, _| Ok::<_, String>(PathBuf::from("/cache/icij/full-oldb.zip")),
        |_| Ok::<_, String>(all_csvs()),
        &mut |m: String| warns.push(m),
    )
    .expect("fetch");
    assert_eq!(n, 0);
    let raw = std::fs::read_to_string(&path).expect("read");
    assert_eq!(raw, "node_id,name,node_type,country_codes,countries,jurisdiction,incorporation_date,inactivation_date,source,entity_url,connections\r\n");
    assert_eq!(warns.len(), 1);
    assert_eq!(
        warns[0],
        "ICIJ: 0 matches for officer='Nobody Here'. The bulk database covers offshore leaks (Panama, Paradise, Pandora, Bahamas, Offshore Leaks). Most private US individuals are NOT in it."
    );
}

#[test]
fn fetch_rejects_missing_filters_and_propagates_seam_errors() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("out.csv");
    let o = stub_ok(&path);
    let mut warns = Vec::new();
    let err = fetch_to_csv_with(
        &o,
        |_, _, _| Ok::<_, String>(PathBuf::from("/z.zip")),
        |_| Ok::<_, String>(all_csvs()),
        &mut |m: String| warns.push(m),
    )
    .expect_err("must supply");
    assert!(matches!(err, IcijOffshoreError::MustSupply));
    assert_eq!(
        err.to_string(),
        "must supply at least one of --entity / --officer / --jurisdiction"
    );
    let mut o2 = stub_ok(&path);
    o2.entity = Some("Acme".to_string());
    let err = fetch_to_csv_with(
        &o2,
        |_, _, _| Err::<PathBuf, String>("boom".to_string()),
        |_| Ok::<_, String>(all_csvs()),
        &mut |m: String| warns.push(m),
    )
    .expect_err("transport");
    assert!(matches!(err, IcijOffshoreError::Transport(_)));
    assert_eq!(err.to_string(), "boom");
    let err = fetch_to_csv_with(
        &o2,
        |_, _, _| Ok::<_, String>(PathBuf::from("/z.zip")),
        |_| Err::<Vec<NamedCsv>, String>("bad zip".to_string()),
        &mut |m: String| warns.push(m),
    )
    .expect_err("zip");
    assert!(matches!(err, IcijOffshoreError::Zip(_)));
    assert_eq!(err.to_string(), "cannot read ICIJ bulk ZIP: bad zip");
}
