//! Parity tests for `show_snapshot` (darwinian-evolver snapshot dump).
//! Upstream: `optional-skills/research/darwinian-evolver/scripts/show_snapshot.py`
//! @ a6d60ed, plus `tests/skills/test_optional_skill_scripts.py`
//! `test_snapshot_requires_trust_before_unpickling`.

use hermes_tools::show_snapshot::{
    apply_top_len, check_population_key, default_field, format_field_body, format_no_string_field,
    format_org_field_names, format_rank_header, format_score, rank_key, rank_order, refusal_message,
    render_organism, render_snapshot, resolve_field, snapshot_warning,
    validate_snapshot_preconditions, OrgField, Organism, RankedOrganism, SnapshotError,
    MAX_PREVIEW_LINES,
};

fn org(fields: Vec<OrgField>) -> Organism {
    Organism::new(fields)
}

fn entry(fields: Vec<OrgField>, score: Option<f64>) -> RankedOrganism {
    RankedOrganism::new(org(fields), score)
}

#[test]
fn missing_file_reports_path() {
    let err = validate_snapshot_preconditions(false, true, "iter_3.pkl").unwrap_err();
    assert_eq!(err, SnapshotError::NotFound("iter_3.pkl".to_string()));
    assert_eq!(err.message(), "snapshot not found: iter_3.pkl");
    assert_eq!(err.to_string(), "snapshot not found: iter_3.pkl");
}

#[test]
fn untrusted_snapshot_refuses_with_upstream_text() {
    let err = validate_snapshot_preconditions(true, false, "snap.pkl").unwrap_err();
    assert_eq!(err, SnapshotError::Untrusted("snap.pkl".to_string()));
    let msg = err.to_string();
    assert!(msg.contains("refusing to unpickle"), "{msg}");
    assert!(msg.contains("--i-trust-this-file"), "{msg}");
    assert!(msg.contains("file: snap.pkl"), "{msg}");
    assert_eq!(err.message(), refusal_message("snap.pkl"));
    validate_snapshot_preconditions(true, true, "snap.pkl").expect("trusted passes");
}

#[test]
fn population_key_gate_matches_upstream_exit() {
    assert!(check_population_key(true).is_ok());
    let err = check_population_key(false).unwrap_err();
    assert_eq!(err, SnapshotError::NotASnapshot);
    assert_eq!(
        err.to_string(),
        "not a darwinian-evolver snapshot (no population_snapshot key)"
    );
}

#[test]
fn warning_text_names_file_and_own_provenance() {
    let warning = snapshot_warning("iter_3.pkl");
    assert!(warning.starts_with("WARNING: unpickling iter_3.pkl"), "{warning}");
    assert!(warning.contains("Only safe for snapshots you produced yourself."), "{warning}");
}

#[test]
fn default_field_skips_private_id_and_non_strings() {
    let o = org(vec![
        OrgField::non_str("score_blob"),
        OrgField::str_field("id", "org-1"),
        OrgField::str_field("_prompt", "hidden"),
        OrgField::non_str("vec"),
        OrgField::str_field("prompt_template", "hello"),
    ]);
    assert_eq!(default_field(&o).as_deref(), Some("prompt_template"));
    assert_eq!(resolve_field(&o, None).as_deref(), Some("prompt_template"));
    assert_eq!(resolve_field(&o, Some("code_block")).as_deref(), Some("code_block"));
    // Empty --field is falsy upstream and falls back to the default.
    assert_eq!(resolve_field(&o, Some("")).as_deref(), Some("prompt_template"));
}

#[test]
fn default_field_none_when_no_displayable_string() {
    let o = org(vec![
        OrgField::str_field("id", "org-1"),
        OrgField::str_field("_x", "hidden"),
        OrgField::non_str("embedding"),
    ]);
    assert_eq!(default_field(&o), None);
    assert_eq!(resolve_field(&o, None), None);
}

#[test]
fn rank_key_missing_or_zero_scores_zero() {
    assert_eq!(rank_key(None), 0.0);
    assert_eq!(rank_key(Some(0.0)), 0.0);
    assert_eq!(rank_key(Some(2.5)), 2.5);
}

#[test]
fn ranking_is_descending_and_stable_top_zero_means_all() {
    let rows = vec![
        entry(vec![OrgField::str_field("prompt_template", "b")], Some(1.0)),
        entry(vec![OrgField::str_field("prompt_template", "a")], Some(3.0)),
        entry(vec![OrgField::str_field("prompt_template", "c")], None),
        entry(vec![OrgField::str_field("prompt_template", "d")], Some(3.0)),
    ];
    // Stable: the two 3.0 rows keep input order.
    assert_eq!(rank_order(&rows), vec![1, 3, 0, 2]);
    assert_eq!(apply_top_len(4, None), 4);
    assert_eq!(apply_top_len(4, Some(0)), 4);
    assert_eq!(apply_top_len(4, Some(2)), 2);
    assert_eq!(apply_top_len(4, Some(99)), 4);
}

#[test]
fn score_display_matches_python_format() {
    assert_eq!(format_score(Some(2.0)), "2.000");
    assert_eq!(format_score(Some(1.23456)), "1.235");
    assert_eq!(format_score(None), "nan");
    assert_eq!(format_score(Some(f64::NAN)), "nan");
    assert_eq!(format_rank_header(0, Some(2.0)), "=== rank 0 score=2.000 ===");
    assert_eq!(format_rank_header(1, None), "=== rank 1 score=nan ===");
}

#[test]
fn field_body_counts_chars_and_caps_thirty_lines() {
    let value = (0..40).map(|i| format!("line {i}")).collect::<Vec<_>>().join("\n");
    let body = format_field_body("prompt_template", &value);
    let lines: Vec<&str> = body.lines().collect();
    assert_eq!(lines[0], format!("  prompt_template ({} chars):", value.chars().count()));
    assert_eq!(lines.len(), 1 + MAX_PREVIEW_LINES);
    assert_eq!(lines[1], "    line 0");
    assert_eq!(lines[MAX_PREVIEW_LINES], "    line 29");
}

#[test]
fn no_string_field_line_uses_python_list_repr() {
    assert_eq!(format_org_field_names(&[]), "[]");
    assert_eq!(
        format_org_field_names(&["a".to_string(), "b".to_string()]),
        "['a', 'b']"
    );
    let line = format_no_string_field(&["id".to_string(), "vec".to_string()]);
    assert_eq!(line, "  (no string field; org fields: ['id', 'vec'])");
}

#[test]
fn missing_explicit_field_renders_no_string_field_line() {
    let e = entry(vec![OrgField::str_field("prompt_template", "hi")], Some(1.0));
    let out = render_organism(0, &e, Some("code_block"));
    assert!(out.contains("=== rank 0 score=1.000 ==="), "{out}");
    assert!(out.contains("  (no string field; org fields: ['prompt_template'])"), "{out}");
}

#[test]
fn empty_snapshot_renders_upstream_header() {
    // Mirrors upstream `test_snapshot_requires_trust_before_unpickling`:
    // trusted run over zero organisms prints `# organisms: 0`.
    assert_eq!(render_snapshot(&[], None, None), "# organisms: 0\n\n");
}

#[test]
fn full_render_orders_ranks_and_separates_with_blank_lines() {
    let rows = vec![
        entry(vec![OrgField::str_field("prompt_template", "low")], Some(1.0)),
        entry(
            vec![OrgField::str_field("prompt_template", "high\nsecond")],
            Some(9.5),
        ),
    ];
    let out = render_snapshot(&rows, None, None);
    assert!(out.starts_with("# organisms: 2\n\n"), "{out}");
    let high = out.find("=== rank 0 score=9.500 ===").expect("rank 0");
    let low = out.find("=== rank 1 score=1.000 ===").expect("rank 1");
    assert!(high < low, "{out}");
    assert!(out.contains("  prompt_template (11 chars):\n    high\n    second\n"), "{out}");
    assert!(out.ends_with("    low\n"), "{out}");
}

#[test]
fn render_top_truncates_after_ranking() {
    let rows = vec![
        entry(vec![OrgField::str_field("prompt_template", "low")], Some(1.0)),
        entry(vec![OrgField::str_field("prompt_template", "high")], Some(9.0)),
    ];
    let out = render_snapshot(&rows, None, Some(1));
    assert!(out.contains("=== rank 0 score=9.000 ==="), "{out}");
    assert!(!out.contains("rank 1"), "{out}");
}
