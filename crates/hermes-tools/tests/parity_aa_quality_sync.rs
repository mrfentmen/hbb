//! Parity oracles for `scripts/aa_quality_sync.py` @ a6d60ed.
//! Upstream has no direct test for this authoring helper; the observable
//! contract is the script body (97 LOC), the `quality` field comment in
//! `hermes_cli/local_runtime/catalog.py:120`, and the footer pointer at
//! `tests/hermes_cli/test_local_recommendation.py`.

use std::collections::HashMap;

use hermes_tools::aa_quality_sync::{
    aa_slug_for_entry, catalog_path, format_row, header_row, intelligence_index_of,
    normalize_api_key, parse_aa_models, propose, proposed_quality, python_round, separator,
    ATTRIBUTION_FOOTER, AA_API_KEY_ENV, AA_TIMEOUT_SECS, AA_URL, CATALOG_REL_PATH,
    MISSING_API_KEY_EXIT, MISSING_API_KEY_MESSAGE, NO_VALUE_CELL, REVIEW_FOOTER, QualityProposal,
};
use serde_json::json;

fn aa_doc() -> serde_json::Value {
    json!({
        "data": [
            {
                "slug": "qwen3-8-27b",
                "evaluations": {"artificial_analysis_intelligence_index": 90.4}
            },
            {
                "slug": "qwen3-8-flash-next",
                "evaluations": {"artificial_analysis_intelligence_index": 95.5}
            },
            {"slug": "deepseek-v4-flash", "evaluations": {}},
            {
                "slug": "stray-model",
                "evaluations": {"artificial_analysis_intelligence_index": 10.0}
            },
        ]
    })
}

fn aa_map() -> HashMap<String, serde_json::Value> {
    parse_aa_models(&aa_doc())
}

#[test]
fn slug_map_covers_four_entries_and_nothing_else() {
    assert_eq!(aa_slug_for_entry("qwen3.8-27b"), Some("qwen3-8-27b"));
    assert_eq!(
        aa_slug_for_entry("qwen3.8-flash-next"),
        Some("qwen3-8-flash-next")
    );
    assert_eq!(aa_slug_for_entry("qwen3.6-35b-a3b"), Some("qwen3-6-35b-a3b"));
    assert_eq!(
        aa_slug_for_entry("deepseek-v4-flash"),
        Some("deepseek-v4-flash")
    );
    assert_eq!(aa_slug_for_entry("qwen3.8-27b "), None);
    assert_eq!(aa_slug_for_entry("unknown-entry"), None);
    assert_eq!(aa_slug_for_entry(""), None);
}

#[test]
fn api_key_blank_means_exit_two() {
    assert_eq!(normalize_api_key(""), None);
    assert_eq!(normalize_api_key("   "), None);
    assert_eq!(normalize_api_key("  k  "), Some("k".to_string()));
    assert_eq!(MISSING_API_KEY_EXIT, 2);
    assert_eq!(AA_API_KEY_ENV, "AA_API_KEY");
    assert!(MISSING_API_KEY_MESSAGE.contains("AA_API_KEY not set"));
    assert!(MISSING_API_KEY_MESSAGE.contains("https://artificialanalysis.ai"));
}

#[test]
fn python_round_uses_half_even_ties() {
    assert_eq!(python_round(90.4), 90);
    assert_eq!(python_round(90.6), 91);
    assert_eq!(python_round(2.5), 2);
    assert_eq!(python_round(3.5), 4);
    assert_eq!(python_round(95.5), 96);
}

#[test]
fn index_extraction_mirrors_or_empty_dict() {
    assert_eq!(intelligence_index_of(&json!({})), None);
    let null_evals = json!({"evaluations": null});
    assert_eq!(intelligence_index_of(&null_evals), None);
    let empty_evals = json!({"evaluations": {}});
    assert_eq!(intelligence_index_of(&empty_evals), None);
    let numeric = json!({"evaluations": {"artificial_analysis_intelligence_index": 90.4}});
    assert_eq!(intelligence_index_of(&numeric), Some(90.4));
    let textual = json!({"evaluations": {"artificial_analysis_intelligence_index": "91.2"}});
    assert_eq!(intelligence_index_of(&textual), Some(91.2));
    let bad = json!({"evaluations": {"artificial_analysis_intelligence_index": "nope"}});
    assert_eq!(intelligence_index_of(&bad), None);
    assert_eq!(proposed_quality(None), None);
    assert_eq!(proposed_quality(Some(f64::INFINITY)), None);
    assert_eq!(proposed_quality(Some(90.4)), Some(90));
}

#[test]
fn parse_builds_slug_map_and_skips_slugless_rows() {
    let doc = json!({"data": [{"slug": "a", "x": 1}, {"no-slug": true}]});
    let map = parse_aa_models(&doc);
    assert_eq!(map.len(), 1);
    assert!(map.contains_key("a"));
    assert!(parse_aa_models(&json!({})).is_empty());
    assert!(parse_aa_models(&json!({"data": "nope"})).is_empty());
}

#[test]
fn propose_covers_all_four_branches() {
    let aa = aa_map();
    assert_eq!(
        propose("editorial-only-entry", 80, &aa),
        QualityProposal::EditorialOnly
    );
    assert_eq!(
        propose("qwen3.6-35b-a3b", 80, &aa),
        QualityProposal::NotInAa {
            slug: "qwen3-6-35b-a3b"
        }
    );
    assert_eq!(
        propose("deepseek-v4-flash", 80, &aa),
        QualityProposal::LacksIndex
    );
    assert_eq!(
        propose("qwen3.8-27b", 90, &aa),
        QualityProposal::Scored { proposed: 90 }
    );
    assert_eq!(
        propose("qwen3.8-flash-next", 80, &aa),
        QualityProposal::Scored { proposed: 96 }
    );
    assert!(!propose("qwen3.8-27b", 90, &aa).proposes_change(90));
    assert!(propose("qwen3.8-flash-next", 80, &aa).proposes_change(80));
    assert!(!propose("unknown", 80, &aa).proposes_change(80));
}

#[test]
fn rows_match_upstream_text_and_marker_rule() {
    let header = header_row();
    assert!(header.starts_with("entry"));
    assert!(header.contains("catalog q"));
    assert!(header.contains("AA index"));
    assert!(header.ends_with("note"));
    assert_eq!(separator(), "-".repeat(70));

    let scored_same = QualityProposal::Scored { proposed: 90 };
    let same = format_row("qwen3.8-27b", 90, &scored_same);
    assert!(same.starts_with("qwen3.8-27b"));
    assert!(same.contains("90"));
    assert!(!same.contains("proposes change"));

    let scored_changed = QualityProposal::Scored { proposed: 96 };
    let changed = format_row("qwen3.8-flash-next", 80, &scored_changed);
    assert!(changed.ends_with("  <-- proposes change"));

    let editorial = format_row("some-model", 80, &QualityProposal::EditorialOnly);
    assert!(editorial.contains(NO_VALUE_CELL));
    assert!(editorial.contains("editorial only (no AA mapping)"));

    let not_in_aa = QualityProposal::NotInAa {
        slug: "qwen3-6-35b-a3b",
    };
    let missing = format_row("qwen3.6-35b-a3b", 80, &not_in_aa);
    assert!(missing.contains("not in AA data (slug 'qwen3-6-35b-a3b')"));

    let lacks = format_row("deepseek-v4-flash", 80, &QualityProposal::LacksIndex);
    assert!(lacks.contains("AA row lacks the index"));
}

#[test]
fn constants_match_upstream_endpoints_and_footers() {
    assert_eq!(AA_URL, "https://artificialanalysis.ai/api/v2/data/llms/models");
    assert_eq!(AA_TIMEOUT_SECS, 30);
    assert_eq!(CATALOG_REL_PATH, "hermes_cli/local_runtime/catalog.json");
    let root = std::path::Path::new("/repo");
    let want = std::path::PathBuf::from("/repo/hermes_cli/local_runtime/catalog.json");
    assert_eq!(catalog_path(root), want);
    assert!(REVIEW_FOOTER.contains("tests/hermes_cli/test_local_recommendation.py"));
    assert!(ATTRIBUTION_FOOTER.contains("https://artificialanalysis.ai"));
}
