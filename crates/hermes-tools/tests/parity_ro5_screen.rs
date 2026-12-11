//! Parity tests for `ro5_screen` (`optional-skills/research/drug-discovery/
//! scripts/ro5_screen.py` @ a6d60ed).
//!
//! Oracle: the upstream script (44 LOC, no dedicated test file). Thresholds,
//! report formatting, URL shape, and stdin/argv selection are transcribed
//! from the script source; the live PubChem fetch is the caller's job and is
//! not exercised here.

use hermes_tools::ro5_screen::{
    PUBCHEM_BASE, PUBCHEM_PROPS, REQUEST_DELAY_MS, Ro5Input, encode_compound_name,
    evaluate, evaluate_input, evaluate_json, header, normalize_name, property_url,
    reads_from_stdin, report_line, split_stdin_lines, summary,
};

/// Aspirin-like values: zero Ro5 violations, Veber met (upstream `check`).
#[test]
fn clean_compound_passes_both_rules() {
    let r = evaluate(180.16, 1.19, 1, 4, 3, 63.6);
    assert_eq!(r.violations, 0);
    assert!(r.ro5);
    assert!(r.veber);
    assert!(r.ok);
}

/// One violation keeps `ro5` true; two violations fail it (upstream `v <= 1`).
#[test]
fn violation_count_drives_ro5() {
    let one = evaluate(600.0, 1.0, 1, 4, 3, 63.6);
    assert_eq!(one.violations, 1);
    assert!(one.ro5);
    assert!(one.ok);
    let two = evaluate(600.0, 6.0, 1, 4, 3, 63.6);
    assert_eq!(two.violations, 2);
    assert!(!two.ro5);
    assert!(!two.ok);
}

/// Veber fails on TPSA > 140 or rotatable bonds > 10 (upstream `and`).
#[test]
fn veber_fails_on_tpsa_or_rotatable_bonds() {
    assert!(!evaluate(180.0, 1.0, 1, 4, 3, 141.0).veber);
    assert!(!evaluate(180.0, 1.0, 1, 4, 11, 63.6).veber);
    assert!(!evaluate(180.0, 1.0, 1, 4, 3, 141.0).ok);
}

/// Cutoffs are inclusive (upstream strict `>` comparisons).
#[test]
fn boundary_values_pass() {
    let r = evaluate(500.0, 5.0, 5, 10, 10, 140.0);
    assert_eq!(r.violations, 0);
    assert!(r.ro5 && r.veber && r.ok);
}

/// Struct entry point matches the positional one.
#[test]
fn input_struct_matches_positional() {
    let input = Ro5Input {
        mw: 180.16,
        logp: 1.19,
        hbd: 1,
        hba: 4,
        rot: 3,
        tpsa: 63.6,
    };
    assert_eq!(evaluate_input(&input), evaluate(180.16, 1.19, 1, 4, 3, 63.6));
}

/// JSON object evaluation: numeric values, missing keys default to 0
/// (upstream `.get(..., 0)`), numeric strings parse, `null` is 0.
#[test]
fn json_properties_evaluate_with_defaults() {
    let props: serde_json::Value = serde_json::json!({
        "MolecularWeight": 180.16,
        "XLogP": 1.19,
        "HBondDonorCount": 1,
        "HBondAcceptorCount": 4,
        "RotatableBondCount": 3,
        "TPSA": 63.6,
    });
    let r = evaluate_json(&props);
    assert_eq!(r.mw, 180.16);
    assert_eq!((r.hbd, r.hba, r.rot), (1, 4, 3));
    assert!(r.ok);

    let empty = evaluate_json(&serde_json::json!({}));
    assert_eq!(empty.violations, 0);
    assert!(empty.ok);

    let strings = evaluate_json(&serde_json::json!({
        "MolecularWeight": "180.16",
        "HBondDonorCount": "1",
        "HBondAcceptorCount": "4",
        "RotatableBondCount": "3",
        "XLogP": "1.19",
        "TPSA": "63.6",
    }));
    assert!(strings.ok);

    let nulls = evaluate_json(&serde_json::json!({
        "MolecularWeight": null,
        "XLogP": null,
        "HBondDonorCount": null,
        "HBondAcceptorCount": null,
        "RotatableBondCount": null,
        "TPSA": null,
    }));
    assert_eq!(nulls.violations, 0);
    assert!(nulls.ok);
}

/// URL shape: base + quoted name + property list + JSON (upstream `fetch`).
#[test]
fn property_url_shape_and_encoding() {
    assert_eq!(
        property_url("aspirin"),
        format!("{PUBCHEM_BASE}/aspirin/property/{PUBCHEM_PROPS}/JSON")
    );
    assert_eq!(encode_compound_name("vitamin c"), "vitamin%20c");
    assert_eq!(encode_compound_name("a/b"), "a/b");
    assert!(property_url("aspirin").contains(PUBCHEM_PROPS));
    assert_eq!(REQUEST_DELAY_MS, 300);
}

/// Report lines mirror the upstream f-strings, including both flags.
#[test]
fn report_lines_match_upstream_format() {
    let pass = evaluate(180.16, 1.19, 1, 4, 3, 63.6);
    let line = report_line("aspirin", Some(&pass));
    assert!(line.starts_with("✓ PASS"));
    assert!(line.contains("MW=180"));
    assert!(line.contains("LogP=1.19"));
    assert!(line.contains("HBD=1 HBA=4"));
    assert!(!line.contains("[Ro5 violations:"));
    assert!(!line.contains("[Veber fail]"));

    let fail = evaluate(600.0, 6.0, 1, 4, 3, 63.6);
    let line = report_line("biglogp", Some(&fail));
    assert!(line.starts_with("✗ FAIL"));
    assert!(line.contains("[Ro5 violations:2]"));
    assert!(!line.contains("[Veber fail]"));

    let veber = evaluate(180.0, 1.0, 1, 4, 11, 63.6);
    assert!(report_line("flex", Some(&veber)).contains("[Veber fail]"));

    assert_eq!(
        report_line("unknown-xyz", None),
        format!("✗ {:30} — not found", "unknown-xyz")
    );
}

/// Header and summary match the upstream f-strings exactly.
#[test]
fn header_and_summary_match_upstream() {
    assert_eq!(
        header(),
        format!(
            "\n{:8} {:30} {}\n{}",
            "Status",
            "Compound",
            "Properties",
            "-".repeat(85)
        )
    );
    assert_eq!(summary(2, 3), "\nSummary: 2/3 passed Ro5 + Veber.\n");
}

/// Input selection and name trimming (upstream argv/stdin handling).
#[test]
fn input_selection_and_normalization() {
    assert!(reads_from_stdin(&[]));
    assert!(reads_from_stdin(&["-".to_string()]));
    assert!(!reads_from_stdin(&["aspirin".to_string()]));
    assert_eq!(normalize_name("  aspirin\n"), "aspirin");
    assert_eq!(
        split_stdin_lines("aspirin\nibuprofen\n"),
        vec!["aspirin".to_string(), "ibuprofen".to_string()]
    );
}
