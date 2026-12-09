//! Parity oracles for
//! `optional-skills/research/osint-investigation/scripts/entity_resolution.py`
//! @ a6d60ed.
//! Upstream has no dedicated test file; the contract is the script itself
//! (228 LOC): three normalization tiers, Jaccard overlap, index passes,
//! `QUOTE_MINIMAL` CSV with `\r\n`, and the missing-column message.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use hermes_tools::osint_entity_resolution::{
    build_index, confidence_for, escape_csv_field, missing_column_message, name_tokens,
    normalize_aggressive, normalize_name, parse_csv_records, read_named_csv, resolve,
    resolve_records, rows_to_csv, token_overlap_ratio, wrote_message, NamedRow, ResolveOptions,
    FIELDNAMES,
};

fn row(fields: &[(&str, &str)], index: usize) -> NamedRow {
    NamedRow {
        fields: fields
            .iter()
            .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
            .collect(),
        index,
    }
}

fn opts(skip_overlap: bool) -> ResolveOptions {
    ResolveOptions {
        overlap_threshold: 0.60,
        min_shared: 2,
        skip_overlap,
    }
}

fn write_csv(path: &std::path::Path, header: &str, rows: &[&str]) {
    let mut text = String::from(header);
    text.push('\n');
    for r in rows {
        text.push_str(r);
        text.push('\n');
    }
    std::fs::write(path, text).expect("write csv");
}

// ── Normalization ─────────────────────────────────────────────────────

#[test]
fn normalize_strips_suffixes_and_punctuation() {
    assert_eq!(normalize_name("Acme Corp"), "ACME");
    assert_eq!(normalize_name("acme corporation"), "ACME");
    assert_eq!(normalize_name("Foo-Bar, Inc."), "FOO BAR");
    assert_eq!(normalize_name("O'Reilly"), "O REILLY");
    assert_eq!(normalize_name(""), "");
    assert_eq!(normalize_name("LLC"), "");
    assert_eq!(normalize_name("  Beta   Alpha  "), "BETA ALPHA");
}

#[test]
fn aggressive_sorts_unique_tokens() {
    assert_eq!(normalize_aggressive("Beta Alpha Beta"), "ALPHA BETA");
    assert_eq!(normalize_aggressive("Acme Corp"), "ACME");
    assert_eq!(normalize_aggressive(""), "");
    assert_eq!(normalize_aggressive("LLC"), "");
}

#[test]
fn tokens_filter_short_words() {
    let toks = name_tokens("A B C Foo", 4);
    assert_eq!(toks, HashSet::from(["FOO".to_string()]));
    let toks = name_tokens("Acme Trade", 4);
    assert_eq!(
        toks,
        HashSet::from(["ACME".to_string(), "TRADE".to_string()])
    );
    assert!(name_tokens("", 4).is_empty());
    assert!(name_tokens("LLC Group", 4).is_empty());
}

#[test]
fn overlap_ratio_is_jaccard() {
    let (ratio, shared) = token_overlap_ratio("Alpha Beta Gamma Delta", "Alpha Beta Gamma Epsilon");
    assert_eq!(shared, 3);
    assert!((ratio - 0.6).abs() < 1e-9);
    assert_eq!(token_overlap_ratio("", "Alpha Beta"), (0.0, 0));
    assert_eq!(token_overlap_ratio("Alpha Beta", "Gamma Delta"), (0.0, 0));
    // Suffix-only names have no tokens.
    assert_eq!(token_overlap_ratio("LLC", "Inc"), (0.0, 0));
}

#[test]
fn confidence_labels_match_upstream_dict() {
    assert_eq!(confidence_for("exact"), "high");
    assert_eq!(confidence_for("fuzzy"), "medium");
    assert_eq!(confidence_for("token_overlap"), "low");
}

#[test]
fn fieldnames_keep_upstream_order() {
    assert_eq!(
        FIELDNAMES,
        [
            "match_type",
            "confidence",
            "left_name",
            "right_name",
            "left_normalized",
            "right_normalized",
            "left_row",
            "right_row",
            "overlap_ratio",
            "shared_tokens",
        ]
    );
}

// ── Index + tiers ─────────────────────────────────────────────────────

#[test]
fn exact_and_fuzzy_both_fire_on_same_pair() {
    let left = vec![row(&[("name", "Acme Corp")], 0)];
    let right = vec![row(&[("name", "ACME")], 0)];
    let matches = resolve_records(&left, "name", &right, "name", opts(true));
    let types: Vec<&str> = matches.iter().map(|m| m.match_type.as_str()).collect();
    assert!(types.contains(&"exact"));
    assert!(types.contains(&"fuzzy"));
    assert_eq!(matches.len(), 2);
    let exact = matches.iter().find(|m| m.match_type == "exact").unwrap();
    assert_eq!(exact.confidence, "high");
    assert_eq!(exact.left_normalized, "ACME");
    assert_eq!(exact.right_normalized, "ACME");
    assert_eq!(exact.overlap_ratio, "");
    assert_eq!(exact.shared_tokens, "");
    let fuzzy = matches.iter().find(|m| m.match_type == "fuzzy").unwrap();
    assert_eq!(fuzzy.confidence, "medium");
}

#[test]
fn fuzzy_only_when_word_order_differs() {
    let left = vec![row(&[("name", "Beta Alpha")], 0)];
    let right = vec![row(&[("name", "Alpha Beta")], 0)];
    let matches = resolve_records(&left, "name", &right, "name", opts(true));
    assert_eq!(matches.len(), 1);
    assert_eq!(matches[0].match_type, "fuzzy");
    assert_eq!(matches[0].confidence, "medium");
}

#[test]
fn token_overlap_needs_threshold_and_shared() {
    let left = vec![row(&[("name", "Alpha Beta Gamma Delta")], 0)];
    let right = vec![row(&[("name", "Alpha Beta Gamma Epsilon")], 0)];
    let matches = resolve_records(&left, "name", &right, "name", opts(false));
    let token: Vec<_> = matches
        .iter()
        .filter(|m| m.match_type == "token_overlap")
        .collect();
    assert_eq!(token.len(), 1);
    assert_eq!(token[0].confidence, "low");
    assert_eq!(token[0].overlap_ratio, "0.600");
    assert_eq!(token[0].shared_tokens, "3");

    // Skipping the O(N*M) pass removes it.
    let skipped = resolve_records(&left, "name", &right, "name", opts(true));
    assert!(skipped.iter().all(|m| m.match_type != "token_overlap"));

    // Raising the threshold filters it out.
    let strict = resolve_records(
        &left,
        "name",
        &right,
        "name",
        ResolveOptions {
            overlap_threshold: 0.61,
            min_shared: 2,
            skip_overlap: false,
        },
    );
    assert!(strict.iter().all(|m| m.match_type != "token_overlap"));

    // Requiring more shared tokens filters it out.
    let strict = resolve_records(
        &left,
        "name",
        &right,
        "name",
        ResolveOptions {
            overlap_threshold: 0.60,
            min_shared: 4,
            skip_overlap: false,
        },
    );
    assert!(strict.iter().all(|m| m.match_type != "token_overlap"));
}

#[test]
fn empty_names_never_match() {
    let left = vec![row(&[("name", "LLC")], 0)];
    let right = vec![row(&[("name", "LLC")], 0)];
    assert!(resolve_records(&left, "name", &right, "name", opts(false)).is_empty());
}

#[test]
fn left_row_indices_follow_dictreader_order() {
    let left = vec![
        row(&[("name", "Alpha Beta")], 0),
        row(&[("name", "Alpha Beta")], 1),
    ];
    let right = vec![row(&[("name", "Alpha Beta")], 0)];
    let matches = resolve_records(&left, "name", &right, "name", opts(true));
    let mut left_rows: Vec<usize> = matches
        .iter()
        .filter(|m| m.match_type == "exact")
        .map(|m| m.left_row)
        .collect();
    left_rows.sort_unstable();
    assert_eq!(left_rows, vec![0, 1]);
}

// ── CSV + file contract ───────────────────────────────────────────────

#[test]
fn index_maps_both_forms() {
    let rows = vec![row(&[("name", "Acme Corp")], 0)];
    let (exact, aggressive) = build_index(&rows, "name");
    assert_eq!(exact.get("ACME"), Some(&vec![0]));
    assert_eq!(aggressive.get("ACME"), Some(&vec![0]));
}

#[test]
fn csv_parser_handles_quotes_and_commas() {
    let recs = parse_csv_records("a,b\n\"x,y\",z\n");
    assert_eq!(recs[0], vec!["a".to_string(), "b".to_string()]);
    assert_eq!(recs[1], vec!["x,y".to_string(), "z".to_string()]);
    assert_eq!(escape_csv_field("a,b"), "\"a,b\"");
    assert_eq!(escape_csv_field("say \"hi\""), "\"say \"\"hi\"\"\"");
    assert_eq!(escape_csv_field("plain"), "plain");
}

#[test]
fn rows_to_csv_uses_header_and_crlf() {
    let left = vec![row(&[("name", "Alpha Beta Gamma Delta")], 0)];
    let right = vec![row(&[("name", "Alpha Beta Gamma Epsilon")], 0)];
    let matches = resolve_records(&left, "name", &right, "name", opts(false));
    let csv = rows_to_csv(&matches);
    assert!(csv.starts_with("match_type,confidence,left_name,right_name,left_normalized,right_normalized,left_row,right_row,overlap_ratio,shared_tokens\r\n"));
    assert!(csv.ends_with("\r\n"));
    assert!(csv.contains("token_overlap,low,"));
}

#[test]
fn missing_column_message_matches_systemexit_text() {
    let msg = missing_column_message("name", "left.csv", Some(&["id".to_string()]));
    assert_eq!(msg, "Column 'name' not in left.csv. Available: ['id']");
    let msg = missing_column_message("name", "left.csv", None);
    assert_eq!(msg, "Column 'name' not in left.csv. Available: None");
}

#[test]
fn missing_column_errors_on_read() {
    let dir = tempfile::tempdir().expect("tempdir");
    let left = dir.path().join("left.csv");
    write_csv(&left, "id", &["1"]);
    let err = read_named_csv(&left, "name").unwrap_err();
    assert!(err.to_string().contains("Column 'name' not in"));
    assert!(err.to_string().contains("Available: ['id']"));
}

#[test]
fn file_resolve_writes_matches_and_counts() {
    let dir = tempfile::tempdir().expect("tempdir");
    let left = dir.path().join("left.csv");
    let right = dir.path().join("right.csv");
    let out = dir.path().join("out.csv");
    write_csv(&left, "name", &["Acme Corp", "Alpha Beta Gamma Delta"]);
    write_csv(
        &right,
        "name",
        &["ACME", "Alpha Beta Gamma Epsilon"],
    );
    let n = resolve(&left, "name", &right, "name", &out, opts(false)).expect("resolve");
    // Pair 0 yields exact + fuzzy; pair 1 yields token_overlap.
    assert_eq!(n, 3);
    let raw = std::fs::read_to_string(&out).expect("read out");
    assert!(raw.contains("exact,high,Acme Corp,ACME,ACME,ACME,0,0,,\r\n"));
    assert!(raw.contains("token_overlap,low,"));
    assert_eq!(
        wrote_message(n, &out),
        format!("Wrote 3 match rows to {}", PathBuf::from(&out).display())
    );
}

#[test]
fn file_resolve_skip_overlap_writes_fewer_rows() {
    let dir = tempfile::tempdir().expect("tempdir");
    let left = dir.path().join("left.csv");
    let right = dir.path().join("right.csv");
    let full = dir.path().join("full.csv");
    let skipped = dir.path().join("skipped.csv");
    write_csv(&left, "name", &["Alpha Beta Gamma Delta"]);
    write_csv(&right, "name", &["Alpha Beta Gamma Epsilon"]);
    let n_full = resolve(&left, "name", &right, "name", &full, opts(false)).expect("full");
    let n_skip = resolve(&left, "name", &right, "name", &skipped, opts(true)).expect("skip");
    assert_eq!(n_full, 1);
    assert_eq!(n_skip, 0);
    let raw = std::fs::read_to_string(&skipped).expect("read");
    assert_eq!(
        raw,
        "match_type,confidence,left_name,right_name,left_normalized,right_normalized,left_row,right_row,overlap_ratio,shared_tokens\r\n"
    );
}
