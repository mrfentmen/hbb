//! Parity oracles for `scripts/ci/review_status.py` @ a6d60ed (137 LOC).
//! Upstream behavior is pinned by
//! `tests/ci/test_repo_guard_checks.py:283-299` (emit publishes the report
//! only when the flag is `true`; merge concatenates env-held lists and skips
//! malformed ones). These tests mirror that contract branch by branch:
//! finding table values, `emit` gating, `merge` skipping, `status_line`
//! spacing/escaping, artifact/output file writes, BOM-tolerant reads, and
//! the `emit|merge` argument surface.
//!
//! Evidence tier: unit. Command: cargo test -p hermes-tools --test parity_scripts_ci_review_status

use hermes_tools::scripts_ci_review_status::{
    action_required, append_to_github_output, emit_status, finding, finding_names,
    merge_statuses, parse_args, read_report_text, should_emit, status_line, write_review_artifact,
    DEPENDENCY_BOUNDS, LOCKFILE_DIFF, PROMPT_SURFACE, ReviewStatusCommand, SUPPLY_CHAIN_SCAN,
};
use serde_json::{json, Value};
use std::path::Path;

#[test]
fn finding_table_matches_upstream_values() {
    assert_eq!(PROMPT_SURFACE.flag_env, "CHANGED");
    assert_eq!(PROMPT_SURFACE.report, "prompt-surface.md");
    assert_eq!(PROMPT_SURFACE.artifact, Some("prompt-surface"));
    assert_eq!(PROMPT_SURFACE.source, "prompt-surface");
    assert_eq!(PROMPT_SURFACE.title, "Prompt surface changed");
    assert_eq!(
        PROMPT_SURFACE.summary,
        "This PR changes the system prompt or tool schemas every session sends."
    );
    assert_eq!(
        PROMPT_SURFACE.how_to_fix,
        "Read the rendered change below (full text under tests/fixtures/prompt_surface/ in the Files tab). Merging needs a hermes-agent-core approval."
    );
    assert!(!PROMPT_SURFACE.compact);

    assert_eq!(LOCKFILE_DIFF.flag_env, "CHANGED");
    assert_eq!(LOCKFILE_DIFF.report, "lockfile-diff.md");
    assert_eq!(LOCKFILE_DIFF.artifact, Some("lockfile-diff"));
    assert_eq!(LOCKFILE_DIFF.title, "JS lockfiles");
    assert!(LOCKFILE_DIFF.compact);

    assert_eq!(SUPPLY_CHAIN_SCAN.flag_env, "FOUND");
    assert_eq!(SUPPLY_CHAIN_SCAN.report, "supply-chain-findings.md");
    assert_eq!(SUPPLY_CHAIN_SCAN.artifact, None);
    assert_eq!(SUPPLY_CHAIN_SCAN.source, "supply chain");
    assert_eq!(SUPPLY_CHAIN_SCAN.title, "Critical supply chain risk");
    assert_eq!(
        SUPPLY_CHAIN_SCAN.summary,
        "Critical supply chain risk patterns detected in this PR."
    );
    assert_eq!(
        SUPPLY_CHAIN_SCAN.how_to_fix,
        "Review the flagged code carefully. If it is a false positive, narrow the pattern in scripts/ci/scan_supply_chain.py."
    );

    assert_eq!(DEPENDENCY_BOUNDS.flag_env, "FOUND");
    assert_eq!(DEPENDENCY_BOUNDS.report, "supply-chain-unbounded.txt");
    assert_eq!(DEPENDENCY_BOUNDS.artifact, None);
    assert_eq!(DEPENDENCY_BOUNDS.title, "Unbounded PyPI dependencies");
    assert_eq!(
        DEPENDENCY_BOUNDS.how_to_fix,
        "Add a `<next_major` upper bound, e.g. `\"package>=1.2.0,<2\"`. See CONTRIBUTING.md dependency pinning policy."
    );
    assert!(!DEPENDENCY_BOUNDS.compact);
}

#[test]
fn finding_lookup_and_sorted_names() {
    assert_eq!(
        finding_names(),
        vec!["dependency-bounds", "lockfile-diff", "prompt-surface", "supply-chain-scan"]
    );
    for name in finding_names() {
        assert!(finding(name).is_some(), "missing {name}");
    }
    assert!(finding("nope").is_none());
    assert!(finding("PROMPT-SURFACE").is_none());
}

#[test]
fn action_required_shape_orders_keys_and_omits_missing_detail() {
    let with = action_required("supply chain", "T", "S", "F", Some("D"));
    let obj = with[0]["results"][0].as_object().expect("object");
    let keys: Vec<&str> = obj.keys().map(String::as_str).collect();
    assert_eq!(keys, vec!["kind", "title", "summary", "detail", "how_to_fix"]);
    assert_eq!(with[0]["results"][0]["kind"], json!("action_required"));
    assert_eq!(with[0]["results"][0]["detail"], json!("D"));
    assert_eq!(with[0]["source"], json!("supply chain"));

    let without = action_required("s", "T", "S", "F", None);
    let bare = without[0]["results"][0].as_object().expect("object");
    let bare_keys: Vec<&str> = bare.keys().map(String::as_str).collect();
    assert_eq!(bare_keys, vec!["kind", "title", "summary", "how_to_fix"]);
}

#[test]
fn emit_gates_on_exact_true_and_carries_report_as_detail() {
    // test_repo_guard_checks.py:283-291: FOUND=false -> [], FOUND=true -> detail.
    assert!(!should_emit(""));
    assert!(!should_emit("True"));
    assert!(!should_emit("1"));
    assert!(should_emit("true"));

    assert_eq!(emit_status(&DEPENDENCY_BOUNDS, None), Value::Array(vec![]));
    let status = emit_status(&DEPENDENCY_BOUNDS, Some("\"loose>=2.1\"\n"));
    assert_eq!(status[0]["results"][0]["detail"], json!("\"loose>=2.1\"\n"));
    assert_eq!(status[0]["source"], json!("supply chain"));
}

#[test]
fn merge_concatenates_lists_and_skips_malformed() {
    // test_repo_guard_checks.py:294-299.
    let one = json!([{"source": "supply chain", "results": []}]).to_string();
    let merged = merge_statuses(&[one.as_str(), one.as_str(), "{not json"]);
    assert_eq!(
        merged,
        json!([
            {"source": "supply chain", "results": []},
            {"source": "supply chain", "results": []},
        ])
    );
    assert_eq!(merge_statuses(&["", "  ", "{\"a\":1}", "[1,2"]), json!([1, 2]));
    assert_eq!(merge_statuses(&[]), Value::Array(vec![]));
}

#[test]
fn status_line_compact_spacing_and_ascii() {
    let status = json!([{"source": "s", "results": []}]);
    assert_eq!(
        status_line(&status, true, true),
        "review_status=[{\"source\":\"s\",\"results\":[]}]\n"
    );
    assert_eq!(
        status_line(&status, false, true),
        "review_status=[{\"source\": \"s\", \"results\": []}]\n"
    );
    // Spacing must not split inside strings.
    let tricky = json!([{"source": "a:b,c"}]);
    assert_eq!(
        status_line(&tricky, false, true),
        "review_status=[{\"source\": \"a:b,c\"}]\n"
    );
    // ensure_ascii escapes non-ASCII; ascii_only=false leaves it raw.
    let uni = json!([{"source": "Zoë 😀"}]);
    let escaped = status_line(&uni, true, true);
    assert!(escaped.contains("\\u00eb"), "missing ë escape: {escaped}");
    assert!(escaped.contains("\\ud83d\\ude00"), "missing surrogate pair: {escaped}");
    assert!(!escaped.contains('ë') && !escaped.contains('😀'));
    let raw = status_line(&uni, true, false);
    assert!(raw.contains('ë') && raw.contains('😀'));
}

#[test]
fn artifact_and_output_files_carry_the_line() {
    let dir = tempfile::tempdir().expect("tempdir");
    let status = json!([{"source": "supply chain", "results": []}]);
    let line = status_line(&status, false, true);

    let path = write_review_artifact(dir.path(), "supply-chain", &line).expect("write");
    assert_eq!(
        path,
        dir.path().join("review-status").join("supply-chain").join("review-status.json")
    );
    let text = std::fs::read_to_string(&path).expect("read");
    assert_eq!(text, line);
    assert!(text.starts_with("review_status="));
    let body = text.strip_prefix("review_status=").expect("prefix");
    let parsed: Value = serde_json::from_str(body).expect("json");
    assert_eq!(parsed, status);

    let out = dir.path().join("github-output");
    append_to_github_output(&out, &line).expect("append");
    append_to_github_output(&out, &line).expect("append");
    let out_text = std::fs::read_to_string(&out).expect("read");
    assert_eq!(out_text, format!("{line}{line}"));
}

#[test]
fn report_read_strips_one_bom_and_rejects_invalid_utf8() {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(dir.path().join("plain.md"), "\"loose>=2.1\"\n").expect("write");
    assert_eq!(
        read_report_text(dir.path(), "plain.md").expect("read"),
        "\"loose>=2.1\"\n"
    );
    let mut bom = vec![0xEF, 0xBB, 0xBF];
    bom.extend_from_slice(b"bom-body");
    std::fs::write(dir.path().join("bom.md"), &bom).expect("write");
    assert_eq!(read_report_text(dir.path(), "bom.md").expect("read"), "bom-body");
    std::fs::write(dir.path().join("bad.md"), [0xFF, 0xFE]).expect("write");
    assert!(read_report_text(dir.path(), "bad.md").is_err());
    assert!(read_report_text(Path::new("/nonexistent-dir-xyz"), "x.md").is_err());
}

#[test]
fn parse_args_mirrors_emit_merge_surface() {
    let args = ["emit".to_string(), "dependency-bounds".to_string()];
    assert_eq!(
        parse_args(&args).expect("emit"),
        ReviewStatusCommand::Emit { check: "dependency-bounds".to_string() }
    );
    let args = [
        "merge".to_string(),
        "supply-chain".to_string(),
        "SCAN".to_string(),
        "DEPS".to_string(),
    ];
    assert_eq!(
        parse_args(&args).expect("merge"),
        ReviewStatusCommand::Merge {
            artifact: "supply-chain".to_string(),
            env_names: vec!["SCAN".to_string(), "DEPS".to_string()],
        }
    );
    assert!(parse_args(&[]).is_err());
    assert!(parse_args(&["emit".to_string()]).is_err());
    assert!(parse_args(&["emit".to_string(), "nope".to_string()]).is_err());
    assert!(parse_args(&["merge".to_string(), "only-artifact".to_string()]).is_err());
    assert!(parse_args(&["bogus".to_string()]).is_err());
}
