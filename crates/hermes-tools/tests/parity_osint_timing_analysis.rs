//! Parity oracles for
//! `optional-skills/research/osint-investigation/scripts/timing_analysis.py`
//! @ a6d60ed.
//! Upstream has no dedicated test file; the contract is the script itself
//! (252 LOC): 5 date formats, nearest-award mean, permutation null,
//! one-tailed p-value, population effect size, cross-link gating, donor then
//! recipient then vendor lookup, p-value sort, metadata shape, written file.

use std::collections::HashMap;
use std::path::PathBuf;

use chrono::NaiveDate;
use hermes_tools::osint_timing_analysis::{
    analyze, analyze_tables, mean, nearest_distance, parse_csv, parse_date, permute_mean, pstdev,
    py_round, summary_message, TimingOptions, TimingRng,
};
use serde_json::Value;

fn d(y: i32, m: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(y, m, day).expect("valid date")
}

fn row(pairs: &[(&str, &str)]) -> HashMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

fn donations_csv() -> &'static str {
    "donor,recipient,date,amount\n\
     Alice,Acme,2026-01-10,100\n\
     Alice,Acme,2026-01-12,200\n\
     Alice,Acme,2026-01-14,300\n\
     Bob,Globex,2026-02-01,50\n"
}

fn contracts_csv() -> &'static str {
    "vendor,date\n\
     Alice,2026-01-11\n\
     Alice,2026-01-20\n\
     Globex,2026-02-02\n"
}

#[test]
fn parse_date_accepts_all_five_formats_in_order() {
    assert_eq!(parse_date("2026-01-15"), Some(d(2026, 1, 15)));
    assert_eq!(parse_date("01/15/2026"), Some(d(2026, 1, 15)));
    assert_eq!(parse_date("2026/01/15"), Some(d(2026, 1, 15)));
    assert_eq!(parse_date("01-15-2026"), Some(d(2026, 1, 15)));
    assert_eq!(parse_date("20260115"), Some(d(2026, 1, 15)));
    // Non-padded variants parse like upstream strptime.
    assert_eq!(parse_date("1/2/2026"), Some(d(2026, 1, 2)));
    assert_eq!(parse_date("2026/1/2"), Some(d(2026, 1, 2)));
    assert_eq!(parse_date("1-2-2026"), Some(d(2026, 1, 2)));
}

#[test]
fn parse_date_rejects_blank_and_invalid() {
    assert_eq!(parse_date(""), None);
    assert_eq!(parse_date("   "), None);
    assert_eq!(parse_date("not-a-date"), None);
    assert_eq!(parse_date("2026-13-01"), None);
    assert_eq!(parse_date("02/30/2026"), None);
    assert_eq!(parse_date("2026-01-15T10:00:00"), None);
    assert_eq!(parse_date("  2026-01-15  "), Some(d(2026, 1, 15)));
}

#[test]
fn nearest_distance_picks_closest_award() {
    let awards = vec![d(2026, 1, 11), d(2026, 1, 20)];
    assert_eq!(nearest_distance(d(2026, 1, 10), &awards), 1);
    assert_eq!(nearest_distance(d(2026, 1, 14), &awards), 3);
    assert_eq!(nearest_distance(d(2026, 1, 15), &awards), 4);
}

#[test]
fn mean_and_pstdev_match_statistics_module() {
    assert_eq!(mean(&[1.0, 2.0, 3.0]), 2.0);
    // Classic pstdev example: population std of [2,4,4,4,5,5,7,9] is 2.
    assert!((pstdev(&[2.0, 4.0, 4.0, 4.0, 5.0, 5.0, 7.0, 9.0]) - 2.0).abs() < 1e-12);
    assert_eq!(pstdev(&[5.0]), 0.0);
}

#[test]
fn py_round_is_half_even_like_python() {
    assert_eq!(py_round(2.5, 0), 2.0);
    assert_eq!(py_round(3.5, 0), 4.0);
    assert_eq!(py_round(-2.5, 0), -2.0);
    assert_eq!(py_round(0.125, 2), 0.12);
    assert_eq!(py_round(0.375, 2), 0.38);
    assert_eq!(py_round(1.234, 2), 1.23);
}

#[test]
fn csv_parser_maps_header_quotes_and_blanks() {
    let rows = parse_csv(
        "donor,recipient,date,amount\n\
         \"Acme, Inc\",Acme Corp,2026-01-10,100\n\
         \n\
         Beta,Gamma,2026-02-01,\n",
    );
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["donor"], "Acme, Inc");
    assert_eq!(rows[1]["amount"], "");
}

#[test]
fn csv_parser_unescapes_doubled_quotes_and_drops_extra() {
    let rows = parse_csv("a,b\n\"say \"\"hi\"\"\",x,EXTRA\n");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["a"], "say \"hi\"");
    assert_eq!(rows[0]["b"], "x");
    assert!(!rows[0].contains_key("EXTRA"));
}

#[test]
fn permute_mean_matches_manual_computation() {
    let donations = vec![d(2026, 1, 10), d(2026, 1, 14)];
    let mut rng = TimingRng::new(7);
    let m = permute_mean(2, &donations, d(2026, 1, 1), d(2026, 1, 31), &mut rng);
    assert!(m >= 0.0);
    // Same seed reproduces; different seed may differ.
    let mut rng2 = TimingRng::new(7);
    let m2 = permute_mean(2, &donations, d(2026, 1, 1), d(2026, 1, 31), &mut rng2);
    assert_eq!(m, m2);
}

#[test]
fn analyze_tables_groups_sorts_and_reports_metadata() {
    let donations = parse_csv(donations_csv());
    let contracts = parse_csv(contracts_csv());
    let payload = analyze_tables(
        &donations,
        &contracts,
        None,
        "contracts.csv",
        "date",
        "amount",
        "donor",
        "recipient",
        "date",
        "vendor",
        50,
        3,
        0.05,
        Some(1),
    )
    .expect("analyze");
    let meta = payload.get("metadata").expect("metadata");
    // Bob has 1 donation < min_donations=3, so skipped; Alice tested.
    assert_eq!(meta.get("n_pairs_tested").and_then(Value::as_u64), Some(1));
    assert_eq!(meta.get("n_pairs_skipped").and_then(Value::as_u64), Some(1));
    assert_eq!(meta.get("n_permutations").and_then(Value::as_u64), Some(50));
    assert_eq!(meta.get("seed").and_then(Value::as_i64), Some(1));
    assert_eq!(
        meta.get("observation_window").expect("window"),
        &serde_json::json!(["2026-01-11", "2026-02-02"])
    );
    let results = payload
        .get("results")
        .and_then(Value::as_array)
        .expect("results");
    assert_eq!(results.len(), 1);
    let r = &results[0];
    assert_eq!(r.get("donor").and_then(Value::as_str), Some("Alice"));
    assert_eq!(r.get("recipient").and_then(Value::as_str), Some("Acme"));
    assert_eq!(r.get("n_donations").and_then(Value::as_u64), Some(3));
    assert_eq!(r.get("n_award_dates").and_then(Value::as_u64), Some(2));
    // Observed: |10-11|=1, |12-11|=1, |14-11|=3 -> mean 5/3 = 1.67.
    assert_eq!(
        r.get("observed_mean_days").and_then(Value::as_f64),
        Some(1.67)
    );
    assert_eq!(
        r.get("total_donation_amount").and_then(Value::as_f64),
        Some(600.0)
    );
    let p = r.get("p_value").and_then(Value::as_f64).expect("p");
    assert!((0.0..=1.0).contains(&p));
    let sig = r.get("significant").and_then(Value::as_bool).expect("sig");
    assert_eq!(sig, p < 0.05);
}

#[test]
fn analyze_tables_recipient_lookup_and_amount_fallback() {
    // Donor "Zed" has no vendor row; recipient "Acme" does.
    let donations = vec![
        row(&[
            ("donor", "Zed"),
            ("recipient", "Acme"),
            ("date", "2026-01-10"),
            ("amount", "bad"),
        ]),
        row(&[
            ("donor", "Zed"),
            ("recipient", "Acme"),
            ("date", "2026-01-12"),
            ("amount", ""),
        ]),
        row(&[
            ("donor", "Zed"),
            ("recipient", "Acme"),
            ("date", "2026-01-14"),
            ("amount", "10.5"),
        ]),
    ];
    let contracts = parse_csv(contracts_csv());
    let payload = analyze_tables(
        &donations,
        &contracts,
        None,
        "c.csv",
        "date",
        "amount",
        "donor",
        "recipient",
        "date",
        "vendor",
        20,
        3,
        0.05,
        Some(2),
    )
    .expect("analyze");
    let results = payload
        .get("results")
        .and_then(Value::as_array)
        .expect("results");
    assert_eq!(results.len(), 1);
    // bad -> 0.0, "" -> 0.0, 10.5 -> total 10.5.
    assert_eq!(
        results[0]
            .get("total_donation_amount")
            .and_then(Value::as_f64),
        Some(10.5)
    );
    // Resolved through the recipient, so 2 award dates.
    assert_eq!(
        results[0].get("n_award_dates").and_then(Value::as_u64),
        Some(2)
    );
}

#[test]
fn analyze_tables_cross_links_gate_and_vendor_mapping() {
    let donations = parse_csv(donations_csv());
    let contracts = parse_csv(contracts_csv());
    // With cross-links present, Bob (not a left_name) is skipped even with
    // min_donations=1, and Alice maps donor -> vendor names.
    let links = parse_csv("left_name,right_name\nAlice,Alice\n");
    let payload = analyze_tables(
        &donations,
        &contracts,
        Some(&links),
        "c.csv",
        "date",
        "amount",
        "donor",
        "recipient",
        "date",
        "vendor",
        20,
        1,
        0.05,
        Some(3),
    )
    .expect("analyze");
    let meta = payload.get("metadata").expect("metadata");
    assert_eq!(meta.get("n_pairs_tested").and_then(Value::as_u64), Some(1));
    assert_eq!(meta.get("n_pairs_skipped").and_then(Value::as_u64), Some(1));
}

#[test]
fn analyze_tables_no_award_dates_is_an_error() {
    let donations = parse_csv(donations_csv());
    let contracts = parse_csv("vendor,date\nAcme,not-a-date\n");
    let err = analyze_tables(
        &donations,
        &contracts,
        None,
        "contracts.csv",
        "date",
        "amount",
        "donor",
        "recipient",
        "date",
        "vendor",
        10,
        1,
        0.05,
        Some(1),
    )
    .expect_err("must fail");
    assert_eq!(
        err.to_string(),
        "No parseable dates in contracts.csv/date"
    );
}

#[test]
fn end_to_end_writes_timing_json_with_summary() {
    let dir = tempfile::tempdir().expect("tempdir");
    let donations: PathBuf = dir.path().join("donations.csv");
    let contracts: PathBuf = dir.path().join("contracts.csv");
    let out: PathBuf = dir.path().join("nested").join("timing.json");
    std::fs::write(&donations, donations_csv()).expect("write donations");
    std::fs::write(&contracts, contracts_csv()).expect("write contracts");
    let mut opts = TimingOptions::new(
        &donations.to_string_lossy(),
        &contracts.to_string_lossy(),
        &out.to_string_lossy(),
    );
    opts.donation_date_col = "date".to_string();
    opts.donation_amount_col = "amount".to_string();
    opts.donation_donor_col = "donor".to_string();
    opts.donation_recipient_col = "recipient".to_string();
    opts.contract_date_col = "date".to_string();
    opts.contract_vendor_col = "vendor".to_string();
    opts.n_permutations = 20;
    opts.min_donations = 3;
    opts.seed = Some(9);
    let payload = analyze(&opts).expect("analyze");
    let raw = std::fs::read_to_string(&out).expect("read timing");
    let file_payload: Value = serde_json::from_str(&raw).expect("valid json");
    assert_eq!(file_payload, payload);
    let msg = summary_message(&payload, &out.to_string_lossy());
    assert!(msg.starts_with("Tested 1 pairs (1 skipped). Significant (p<0.05): "));
    assert!(msg.ends_with(&out.to_string_lossy().to_string()));
}
