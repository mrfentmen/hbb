//! Parity oracles for `optional-skills/research/drug-discovery/scripts/
//! chembl_target.py` @ a6d60ed. Upstream ships no tests for this script, so
//! the oracles below pin the script's own observable contract: endpoint
//! shapes, `.get()` fallbacks, first-target selection, molecule dedupe, and
//! the exact table layout.

use hermes_tools::chembl_target::{
    activity_endpoint, dedupe_activities, parse_activities, parse_targets, quote_query,
    render_report, run, target_search_endpoint, ChemblActivity, ChemblError, ChemblFetch,
    ChemblTarget, CHEMBL_BASE, DEFAULT_LIMIT, DEFAULT_MIN_PCHEMBL,
};
use serde_json::json;

/// Fixture fetcher: recorded JSON per URL substring. Lives in `tests/`, so
/// production never touches it.
struct FixtureFetch {
    search: serde_json::Value,
    activity: serde_json::Value,
    fail_on: Option<&'static str>,
}

impl ChemblFetch for FixtureFetch {
    fn get_json(&self, url: &str) -> Result<serde_json::Value, ChemblError> {
        if self.fail_on.is_some_and(|m| url.contains(m)) {
            return Err(ChemblError::Api("boom".to_string()));
        }
        if url.contains("/target/search") {
            Ok(self.search.clone())
        } else {
            Ok(self.activity.clone())
        }
    }
}

fn egfr_search() -> serde_json::Value {
    json!({
        "targets": [{
            "target_chembl_id": "CHEMBL203",
            "pref_name": "EGFR",
            "target_type": "SINGLE PROTEIN",
            "organism": "Homo sapiens"
        }]
    })
}

fn two_activities_dup() -> serde_json::Value {
    json!({
        "activities": [
            {"molecule_chembl_id": "CHEMBL100", "pchembl_value": 8.1,
             "standard_type": "IC50", "standard_value": 7.9, "standard_units": "nM"},
            {"molecule_chembl_id": "CHEMBL100", "pchembl_value": 7.0,
             "standard_type": "IC50", "standard_value": 100.0, "standard_units": "nM"},
            {"molecule_chembl_id": "CHEMBL101", "pchembl_value": 7.5,
             "standard_type": "Ki", "standard_value": 30.0, "standard_units": "nM"}
        ]
    })
}

#[test]
fn defaults_match_argparse() {
    assert_eq!(DEFAULT_MIN_PCHEMBL, 6.0);
    assert_eq!(DEFAULT_LIMIT, 10);
}

#[test]
fn target_endpoint_quotes_like_urllib_with_safe_slash() {
    let ep = target_search_endpoint("EGFR").expect("valid target");
    assert_eq!(ep, "/target/search?q=EGFR&limit=5&format=json");
    // `urllib.parse.quote("A B/C")` keeps `/`, escapes the space.
    assert_eq!(quote_query("A B/C"), "A%20B/C");
    let ep = target_search_endpoint("A B/C").expect("valid target");
    assert!(ep.contains("q=A%20B/C"), "unexpected endpoint: {ep}");
}

#[test]
fn empty_target_is_typed() {
    assert_eq!(
        target_search_endpoint("").unwrap_err(),
        ChemblError::EmptyTarget
    );
}

#[test]
fn activity_endpoint_pins_assay_order_and_format() {
    let ep = activity_endpoint("CHEMBL203", 7.0, 20);
    assert_eq!(
        ep,
        "/activity?target_chembl_id=CHEMBL203&pchembl_value__gte=7.0&assay_type=B\
         &limit=20&order_by=-pchembl_value&format=json"
    );
}

#[test]
fn parse_targets_takes_first_with_get_defaults() {
    let value = json!({
        "targets": [
            {"target_chembl_id": "CHEMBL203", "pref_name": "EGFR"},
            {"target_chembl_id": "CHEMBL204"}
        ]
    });
    let targets = parse_targets(&value);
    assert_eq!(targets.len(), 2);
    assert_eq!(targets[0].target_chembl_id, "CHEMBL203");
    assert_eq!(targets[0].pref_name.as_deref(), Some("EGFR"));
    assert_eq!(targets[0].organism, None);
    assert_eq!(parse_targets(&json!({})), Vec::new());
    assert_eq!(parse_targets(&json!({"targets": []})), Vec::new());
}

#[test]
fn parse_activities_defaults_missing_to_none_and_id_to_na() {
    let acts = parse_activities(&json!({"activities": [{}]}));
    assert_eq!(acts.len(), 1);
    assert_eq!(acts[0].molecule_chembl_id, "N/A");
    assert_eq!(acts[0].pchembl_value, None);
    // Numbers render shortest-form like Python `!s`.
    let acts = parse_activities(&two_activities_dup());
    assert_eq!(acts[0].pchembl_value.as_deref(), Some("8.1"));
    assert_eq!(acts[0].standard_value.as_deref(), Some("7.9"));
}

#[test]
fn dedupe_keeps_first_seen_order() {
    let deduped = dedupe_activities(parse_activities(&two_activities_dup()));
    let ids: Vec<&str> = deduped
        .iter()
        .map(|a| a.molecule_chembl_id.as_str())
        .collect();
    assert_eq!(ids, vec!["CHEMBL100", "CHEMBL101"]);
    assert_eq!(deduped[0].pchembl_value.as_deref(), Some("8.1"));
}

#[test]
fn report_layout_matches_script() {
    let target = ChemblTarget {
        target_chembl_id: "CHEMBL203".to_string(),
        pref_name: Some("EGFR".to_string()),
        target_type: Some("SINGLE PROTEIN".to_string()),
        organism: Some("Homo sapiens".to_string()),
    };
    let report = render_report(
        &target,
        6.0,
        &dedupe_activities(parse_activities(&two_activities_dup())),
    );
    assert!(report.contains("Target: EGFR (CHEMBL203)"));
    assert!(report.contains("Type: SINGLE PROTEIN | Organism: Homo sapiens"));
    assert!(report.contains("pChEMBL \u{2265} 6.0"));
    assert!(report.contains("Molecule             pChEMBL"));
    assert!(report.contains(&"-".repeat(65)));
    assert!(report.contains("CHEMBL100"));
    assert!(report.contains("Total: 2 unique molecules"));
}

#[test]
fn run_happy_path_uses_base_and_first_target() {
    let fetch = FixtureFetch {
        search: egfr_search(),
        activity: two_activities_dup(),
        fail_on: None,
    };
    let out = run(&fetch, "EGFR", 6.0, 10).expect("happy path");
    assert!(out.contains("Target: EGFR (CHEMBL203)"));
    assert!(out.contains("Total: 2 unique molecules"));
    let _ = CHEMBL_BASE;
}

#[test]
fn run_no_targets_is_typed() {
    let fetch = FixtureFetch {
        search: json!({"targets": []}),
        activity: json!({}),
        fail_on: None,
    };
    assert_eq!(run(&fetch, "ZZZ", 6.0, 10).unwrap_err(), ChemblError::NoTargets);
}

#[test]
fn run_no_activities_returns_sentence() {
    let fetch = FixtureFetch {
        search: egfr_search(),
        activity: json!({"activities": []}),
        fail_on: None,
    };
    assert_eq!(
        run(&fetch, "EGFR", 9.9, 10).expect("exit 0 upstream"),
        "No activities found."
    );
}

#[test]
fn run_transport_failure_maps_to_api_error() {
    let fetch = FixtureFetch {
        search: egfr_search(),
        activity: two_activities_dup(),
        fail_on: Some("/activity"),
    };
    let err = run(&fetch, "EGFR", 6.0, 10).unwrap_err();
    assert!(matches!(err, ChemblError::Api(_)));
    assert!(err.to_string().starts_with("API error: "));
}

#[test]
fn activity_helpers_reachable() {
    let a = ChemblActivity {
        molecule_chembl_id: "CHEMBL1".to_string(),
        pchembl_value: None,
        standard_type: None,
        standard_value: None,
        standard_units: None,
    };
    assert_eq!(a.molecule_chembl_id, "CHEMBL1");
}
