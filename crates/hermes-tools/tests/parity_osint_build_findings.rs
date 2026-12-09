//! Parity oracles for
//! `optional-skills/research/osint-investigation/scripts/build_findings.py`
//! @ a6d60ed.
//! Upstream has no dedicated test file; the contract is the script itself
//! (221 LOC): match grouping, bundled heuristic, timing findings, the
//! severity → confidence → id sort, metadata shape, and the written file.

use std::collections::HashMap;
use std::path::PathBuf;

use hermes_tools::osint_build_findings::{
    assemble_findings, build_findings, confidence_rank, finding_id, is_truthy,
    parse_cross_links_csv, py_scalar, severity_rank, wrote_message, CrossLinkRow,
};
use serde_json::{json, Value};

fn row(pairs: &[(&str, &str)]) -> CrossLinkRow {
    pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect::<HashMap<_, _>>()
}

fn findings(payload: &Value) -> &[Value] {
    payload
        .get("findings")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .expect("payload has findings array")
}

#[test]
fn ranks_match_upstream_orders() {
    assert_eq!(confidence_rank("high"), 0);
    assert_eq!(confidence_rank("medium"), 1);
    assert_eq!(confidence_rank("low"), 2);
    assert_eq!(confidence_rank(""), 3);
    assert_eq!(severity_rank("HIGH"), 0);
    assert_eq!(severity_rank("MEDIUM"), 1);
    assert_eq!(severity_rank("LOW"), 2);
    assert_eq!(severity_rank("bogus"), 3);
    assert_eq!(finding_id(1), "F0001");
    assert_eq!(finding_id(42), "F0042");
    assert_eq!(wrote_message(2, "findings.json"), "Wrote 2 findings to findings.json");
}

#[test]
fn csv_parser_maps_header_quotes_and_blanks() {
    let rows = parse_cross_links_csv(
        "left_name,left_normalized,right_name,right_normalized,match_type,confidence,overlap_ratio,shared_tokens\n\
         \"Acme, Inc\",acme,Acme Corp,acme_corp,exact,high,1.0,\"a|b\"\n\
         \n\
         Beta,beta,Gamma,gamma,fuzzy,low,,\n",
    );
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["left_name"], "Acme, Inc");
    assert_eq!(rows[0]["shared_tokens"], "a|b");
    // Missing trailing fields default to "".
    assert_eq!(rows[1]["overlap_ratio"], "");
    assert_eq!(rows[1]["shared_tokens"], "");
}

#[test]
fn csv_parser_unescapes_doubled_quotes() {
    let rows = parse_cross_links_csv("left_name,left_normalized\n\"say \"\"hi\"\"\",x\n");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["left_name"], "say \"hi\"");
}

#[test]
fn match_groups_skip_empty_norms_and_pick_best_confidence() {
    let rows = vec![
        row(&[
            ("left_name", "Alice"),
            ("left_normalized", "alice"),
            ("right_name", "Acme"),
            ("right_normalized", "acme"),
            ("match_type", "fuzzy"),
            ("confidence", "low"),
            ("overlap_ratio", "0.5"),
            ("shared_tokens", "a"),
        ]),
        row(&[
            ("left_name", "Alice"),
            ("left_normalized", "alice"),
            ("right_name", "Acme"),
            ("right_normalized", "acme"),
            ("match_type", "exact"),
            ("confidence", "high"),
            ("overlap_ratio", "1.0"),
            ("shared_tokens", "a|b"),
        ]),
        // Empty normalized key: skipped, like upstream.
        row(&[
            ("left_name", "Nobody"),
            ("left_normalized", ""),
            ("right_name", "Acme"),
            ("right_normalized", "acme"),
            ("match_type", "exact"),
            ("confidence", "high"),
        ]),
    ];
    let payload = assemble_findings(&rows, None, "cross_links.csv", None, 3);
    let fs = findings(&payload);
    assert_eq!(fs.len(), 1);
    assert_eq!(fs[0]["id"], "F0001");
    assert_eq!(fs[0]["title"], "Entity match: Alice \u{2194} Acme");
    // Best confidence is high → MEDIUM severity.
    assert_eq!(fs[0]["severity"], "MEDIUM");
    assert_eq!(fs[0]["confidence"], "high");
    assert_eq!(
        fs[0]["summary"],
        "2 cross-link record(s) tie 'Alice' to 'Acme' (best tier: exact)."
    );
    assert_eq!(fs[0]["sources"], json!(["cross_links.csv"]));
    let evidence = fs[0]["evidence"].as_array().expect("evidence array");
    assert_eq!(evidence.len(), 2);
    assert_eq!(evidence[0]["source"], "cross_links.csv");
    assert_eq!(evidence[0]["row"], 0);
    assert_eq!(evidence[0]["fields"]["match_type"], "fuzzy");
    assert_eq!(evidence[1]["row"], 1);
    // Low-confidence-only group degrades to LOW.
    let low = vec![row(&[
        ("left_name", "Bob"),
        ("left_normalized", "bob"),
        ("right_name", "Beta"),
        ("right_normalized", "beta"),
        ("match_type", "fuzzy"),
        ("confidence", "low"),
    ])];
    let payload = assemble_findings(&low, None, "cross_links.csv", None, 3);
    assert_eq!(findings(&payload)[0]["severity"], "LOW");
}

#[test]
fn bundled_heuristic_counts_distinct_left_names() {
    let mut rows = Vec::new();
    for (i, name) in ["A", "B", "C"].iter().enumerate() {
        rows.push(row(&[
            ("left_name", name),
            ("left_normalized", &format!("l{i}")),
            ("right_name", "Big Corp"),
            ("right_normalized", "big_corp"),
            ("match_type", "fuzzy"),
            ("confidence", "low"),
        ]));
    }
    // Duplicate left name does not widen the distinct set.
    rows.push(row(&[
        ("left_name", "A"),
        ("left_normalized", "l9"),
        ("right_name", "Big Corp"),
        ("right_normalized", "big_corp"),
        ("match_type", "fuzzy"),
        ("confidence", "low"),
    ]));
    let payload = assemble_findings(&rows, None, "cross_links.csv", None, 3);
    let bundled: Vec<&Value> = findings(&payload)
        .iter()
        .filter(|f| {
            f["title"]
                .as_str()
                .is_some_and(|t| t.starts_with("Bundled cross-links"))
        })
        .collect();
    assert_eq!(bundled.len(), 1);
    assert_eq!(
        bundled[0]["title"],
        "Bundled cross-links: 3 distinct left entities \u{2194} 'Big Corp'"
    );
    assert_eq!(bundled[0]["severity"], "HIGH");
    assert_eq!(bundled[0]["confidence"], "medium");
    assert_eq!(bundled[0]["evidence"].as_array().unwrap().len(), 4);
    assert_eq!(
        bundled[0]["evidence"][0]["fields"],
        json!({"left_name": "A", "match_type": "fuzzy"})
    );
    // Threshold gate: 3 distinct lefts with threshold 4 → no bundle.
    let payload = assemble_findings(&rows, None, "cross_links.csv", None, 4);
    assert!(
        findings(&payload)
            .iter()
            .all(|f| !f["title"].as_str().unwrap_or("").starts_with("Bundled"))
    );
}

#[test]
fn timing_filters_insignificant_and_grades_p_value() {
    let timing = json!({
        "results": [
            {
                "donor": "Donor A",
                "recipient": "Official B",
                "observed_mean_days": 3.5,
                "null_mean_days": 20.0,
                "p_value": 0.005,
                "effect_size_sd": 1.2,
                "n_donations": 10,
                "n_award_dates": 4,
                "significant": true,
            },
            {
                "donor": "Donor C",
                "recipient": "Official D",
                "observed_mean_days": 8.0,
                "null_mean_days": 20.0,
                "p_value": 0.04,
                "effect_size_sd": 0.6,
                "n_donations": 6,
                "n_award_dates": 3,
                "significant": true,
            },
            {"donor": "Quiet", "recipient": "Nobody", "p_value": 0.0, "significant": false},
        ],
    });
    let payload = assemble_findings(&[], Some(&timing), "cross_links.csv", Some("timing.json"), 3);
    let fs = findings(&payload);
    assert_eq!(fs.len(), 2);
    // Sorted HIGH before MEDIUM.
    assert_eq!(fs[0]["severity"], "HIGH");
    assert_eq!(
        fs[0]["title"],
        "Donation timing significantly clusters near awards: Donor A \u{2194} Official B"
    );
    assert_eq!(
        fs[0]["summary"],
        "Mean nearest-award distance 3.5 days (null 20.0 days). p=0.005, effect size 1.2 SD. 10 donations, 4 awards."
    );
    assert_eq!(fs[0]["evidence"][0]["source"], "timing.json");
    assert_eq!(fs[0]["evidence"][0]["row"], Value::Null);
    assert_eq!(fs[1]["severity"], "MEDIUM");
    // p == 0.01 is not < 0.01 → MEDIUM.
    let edge = json!({"results": [{
        "donor": "E", "recipient": "F", "observed_mean_days": 1,
        "null_mean_days": 2, "p_value": 0.01, "effect_size_sd": 0.1,
        "n_donations": 2, "n_award_dates": 1, "significant": true,
    }]});
    let payload = assemble_findings(&[], Some(&edge), "c", Some("t"), 3);
    assert_eq!(findings(&payload)[0]["severity"], "MEDIUM");
}

#[test]
fn sort_orders_severity_confidence_then_id() {
    let rows = vec![
        row(&[
            ("left_name", "Low One"),
            ("left_normalized", "low1"),
            ("right_name", "R1"),
            ("right_normalized", "r1"),
            ("match_type", "fuzzy"),
            ("confidence", "low"),
        ]),
        row(&[
            ("left_name", "High Conf"),
            ("left_normalized", "hc"),
            ("right_name", "R2"),
            ("right_normalized", "r2"),
            ("match_type", "exact"),
            ("confidence", "high"),
        ]),
    ];
    let timing = json!({"results": [{
        "donor": "D", "recipient": "R", "observed_mean_days": 1,
        "null_mean_days": 9, "p_value": 0.001, "effect_size_sd": 2.0,
        "n_donations": 5, "n_award_dates": 2, "significant": true,
    }]});
    let payload = assemble_findings(&rows, Some(&timing), "cross_links.csv", Some("t.json"), 99);
    let ids: Vec<&str> = findings(&payload)
        .iter()
        .map(|f| f["id"].as_str().unwrap())
        .collect();
    let sevs: Vec<&str> = findings(&payload)
        .iter()
        .map(|f| f["severity"].as_str().unwrap())
        .collect();
    // HIGH timing first, then MEDIUM match, then LOW match.
    assert_eq!(sevs, vec!["HIGH", "MEDIUM", "LOW"]);
    assert_eq!(ids, vec!["F0003", "F0002", "F0001"]);
}

#[test]
fn metadata_records_inputs_and_counts() {
    let payload = assemble_findings(&[], None, "cross_links.csv", None, 3);
    assert_eq!(payload["metadata"], json!({
        "n_findings": 0,
        "cross_links_path": "cross_links.csv",
        "timing_path": null,
        "bundled_threshold": 3,
    }));
    assert_eq!(findings(&payload).len(), 0);
}

#[test]
fn py_scalar_and_truthiness_mirror_python() {
    assert_eq!(py_scalar(&Value::Null), "None");
    assert_eq!(py_scalar(&json!(true)), "True");
    assert_eq!(py_scalar(&json!(1.5)), "1.5");
    assert_eq!(py_scalar(&json!("x")), "x");
    assert!(!is_truthy(None));
    assert!(!is_truthy(Some(&Value::Null)));
    assert!(!is_truthy(Some(&json!(false))));
    assert!(!is_truthy(Some(&json!(0))));
    assert!(!is_truthy(Some(&json!(""))));
    assert!(is_truthy(Some(&json!(true))));
    assert!(is_truthy(Some(&json!(1))));
    assert!(is_truthy(Some(&json!("x"))));
}

#[test]
fn end_to_end_writes_findings_json_and_skips_missing_timing() {
    let dir = tempfile::tempdir().expect("tempdir");
    let cross: PathBuf = dir.path().join("cross_links.csv");
    let out: PathBuf = dir.path().join("findings.json");
    std::fs::write(
        &cross,
        "left_name,left_normalized,right_name,right_normalized,match_type,confidence,overlap_ratio,shared_tokens\n\
         Alice,alice,Acme,acme,exact,high,1.0,a\n",
    )
    .expect("write csv");
    let missing = dir.path().join("no-timing.json");
    let payload = build_findings(&cross, Some(&missing), &out, 3).expect("build succeeds");
    assert_eq!(payload["metadata"]["n_findings"], 1);
    assert_eq!(
        payload["metadata"]["timing_path"],
        json!(missing.to_string_lossy())
    );
    let raw = std::fs::read_to_string(&out).expect("read findings");
    let reparsed: Value = serde_json::from_str(&raw).expect("valid json");
    assert_eq!(reparsed, payload);
    assert_eq!(findings(&reparsed).len(), 1);
}
