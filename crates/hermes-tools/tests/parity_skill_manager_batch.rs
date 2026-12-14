//! Parity tests for `tools/skill_manager_batch.py` @ a6d60ed.
//!
//! Mirrors `tests/tools/test_skill_manage_batch.py`: per-op shape errors with
//! the misplaced-text hint, envelope limits, the sole-`delete` rule,
//! create-ordering, the intra-batch clobber guard, snapshot/rollback
//! filesystem behavior, and the JSON envelopes.
//!
//! The dispatch, write gate, and mutation locks stay with the
//! `skill_manage` owner, so these tests drive [`validate_batch`],
//! [`snapshot_skills`], [`restore_snapshot`], and [`rollback`] directly.
//! Checks deferred to CI — agent execution disabled (RULES §0.1).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use hermes_tools::skill_manager_batch::{
    batch_failure, batch_failure_with_extra, batch_success, batch_target, misplaced_text_hint,
    normalize_posix, op_shape_error, rollback, snapshot_skills, validate_batch, validate_category,
    AppliedOp, BatchOp, BatchResultRow, BatchValidation, BATCH_MAX_OPS,
};
use serde_json::{json, Map, Value};

fn op(action: &str, name: &str) -> BatchOp {
    BatchOp {
        action: action.to_string(),
        name: Some(name.to_string()),
        ..BatchOp::default()
    }
}

fn no_preflight() -> impl Fn(&str, &str) -> Option<Value> {
    |_, _| None
}

fn write_file(path: &Path, rel: &str, content: &str) {
    let target = path.join(rel);
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent).expect("create parent");
    }
    std::fs::write(&target, content).expect("write file");
}

fn find_in(root: &Path) -> impl Fn(&str) -> Option<PathBuf> + '_ {
    // Mirrors `_find_skill`: a skill resolves only when its `SKILL.md` exists.
    // An empty pre-existing dir (adopted create target) resolves to `None`.
    move |name: &str| {
        let dir = root.join(name);
        if dir.join("SKILL.md").is_file() {
            Some(dir)
        } else {
            None
        }
    }
}

#[test]
fn shape_errors_carry_misplaced_text_hint() {
    let missing = op("create", "probe");
    let err = op_shape_error(&missing).expect("create needs content");
    assert!(err.contains("content is required for 'create'"), "{err}");

    let mut stray = op("create", "probe");
    stray.file_content = Some("body".to_string());
    let err = op_shape_error(&stray).expect("shape error");
    assert!(err.contains("content is required for 'create'"), "{err}");
    assert!(
        err.contains("Note: this op carries 'file_content' (that key is for write_file)"),
        "{err}"
    );
    assert!(err.contains("move that text to 'content'"), "{err}");

    let mut write_op = op("write_file", "probe");
    write_op.file_path = Some("references/a.md".to_string());
    let err = op_shape_error(&write_op).expect("file_content required");
    assert!(err.contains("file_content is required"), "{err}");

    let mut path_op = op("write_file", "probe");
    path_op.file_content = Some("a".to_string());
    let err = op_shape_error(&path_op).expect("file_path required");
    assert!(err.contains("file_path is required"), "{err}");

    let remove_op = op("remove_file", "probe");
    let err = op_shape_error(&remove_op).expect("remove needs path");
    assert!(err.contains("file_path is required for 'remove_file'"), "{err}");

    // Empty file_content counts as present (is-None check, not falsy).
    let mut empty_content = op("write_file", "probe");
    empty_content.file_path = Some("references/a.md".to_string());
    empty_content.file_content = Some(String::new());
    assert!(op_shape_error(&empty_content).is_none());
}

#[test]
fn patch_shape_misses_are_decided_before_any_effect() {
    let mut both = op("patch", "probe");
    both.content = Some("full".to_string());
    both.old_string = Some("old".to_string());
    assert_eq!(
        op_shape_error(&both).as_deref(),
        Some("Pass EITHER content (full SKILL.md rewrite) OR old_string/new_string (targeted replacement), not both.")
    );

    let bare = op("patch", "probe");
    let err = op_shape_error(&bare).expect("needs old_string");
    assert!(err.contains("old_string is required for 'patch'"), "{err}");
    assert!(err.contains("Do NOT fall back"), "{err}");

    let mut no_new = op("patch", "probe");
    no_new.old_string = Some("old".to_string());
    assert_eq!(
        op_shape_error(&no_new).as_deref(),
        Some("new_string is required for 'patch'. Use an empty string to delete matched text.")
    );

    // Empty new_string deletes: present, so no shape error.
    let mut delete_text = op("patch", "probe");
    delete_text.old_string = Some("old".to_string());
    delete_text.new_string = Some(String::new());
    assert!(op_shape_error(&delete_text).is_none());
}

#[test]
fn misplaced_hint_points_at_where_the_text_landed() {
    let mut write_op = op("write_file", "probe");
    write_op.file_path = Some("references/a.md".to_string());
    write_op.content = Some("body".to_string());
    let hint = misplaced_text_hint(&write_op);
    assert!(hint.contains("'content' (that key is for create"), "{hint}");
    assert!(hint.contains("move that text to 'file_content'"), "{hint}");

    let mut patch_op = op("patch", "probe");
    patch_op.old_string = Some("old".to_string());
    patch_op.new_string = Some("new".to_string());
    patch_op.file_content = Some("stray".to_string());
    let hint = misplaced_text_hint(&patch_op);
    assert!(hint.contains("'file_content'"), "{hint}");

    let mut clean = op("patch", "probe");
    clean.old_string = Some("old".to_string());
    clean.new_string = Some("new".to_string());
    assert_eq!(misplaced_text_hint(&clean), "");
    assert_eq!(misplaced_text_hint(&op("delete", "probe")), "");
}

#[test]
fn category_validation_never_raises_a_type_error() {
    assert_eq!(validate_category(None), None);
    assert_eq!(
        validate_category(Some(&Value::String("   ".to_string()))),
        None
    );
    assert_eq!(validate_category(Some(&Value::Null)), None);
    assert_eq!(
        validate_category(Some(&json!(5))),
        Some("Category must be a string.".to_string())
    );
    assert!(
        validate_category(Some(&json!("a/b")))
            .expect("slash rejected")
            .contains("Invalid category")
    );
    assert!(
        validate_category(Some(&json!("Bad Name!")))
            .expect("name rule")
            .contains("Invalid category")
    );
    assert_eq!(validate_category(Some(&json!("fleet"))), None);
}

#[test]
fn envelope_limits_and_sole_delete_rule() {
    let err = validate_batch(&[], Some("probe"), &no_preflight()).expect_err("empty rejected");
    let parsed: Value = serde_json::from_str(&err).expect("json");
    assert_eq!(parsed["success"], json!(false));
    assert!(parsed["error"].as_str().unwrap().contains("non-empty"), "{parsed}");

    let ops: Vec<BatchOp> = (0..BATCH_MAX_OPS + 1)
        .map(|_| {
            let mut patch = op("patch", "probe");
            patch.old_string = Some("a".to_string());
            patch.new_string = Some("b".to_string());
            patch
        })
        .collect();
    let err = validate_batch(&ops, Some("x"), &no_preflight()).expect_err("capped");
    assert!(err.contains("capped"), "{err}");

    // Sole delete validates to a routed plan.
    let delete = op("delete", "probe");
    assert_eq!(
        validate_batch(std::slice::from_ref(&delete), None, &no_preflight()),
        Ok(BatchValidation::DeleteSole {
            name: "probe".to_string()
        })
    );
    // Mixed delete is rejected.
    let mut patch = op("patch", "probe");
    patch.old_string = Some("a".to_string());
    patch.new_string = Some("b".to_string());
    let err = validate_batch(&[patch, delete], None, &no_preflight()).expect_err("mixed delete");
    assert!(err.contains("SOLE"), "{err}");
}

#[test]
fn unknown_action_missing_name_and_create_ordering() {
    let bad = op("explode", "probe");
    let err = validate_batch(std::slice::from_ref(&bad), None, &no_preflight())
        .expect_err("unknown");
    assert!(err.contains("unknown action 'explode'"), "{err}");
    assert!(err.contains("delete must be sole"), "{err}");

    let mut nameless = op("patch", "");
    nameless.name = None;
    nameless.old_string = Some("a".to_string());
    nameless.new_string = Some("b".to_string());
    let err = validate_batch(std::slice::from_ref(&nameless), None, &no_preflight())
        .expect_err("name");
    assert!(err.contains("needs a 'name'"), "{err}");

    // Default name fills a missing per-op name.
    let err_op = nameless.clone();
    assert!(validate_batch(std::slice::from_ref(&err_op), Some("fallback"), &no_preflight()).is_ok());

    // Create must precede its skill's other ops.
    let mut create = op("create", "x");
    create.content = Some("body".to_string());
    let mut write_op = op("write_file", "x");
    write_op.file_path = Some("references/a.md".to_string());
    write_op.file_content = Some("a".to_string());
    let err = validate_batch(&[write_op, create], None, &no_preflight()).expect_err("ordering");
    assert!(err.contains("must precede"), "{err}");
}

#[test]
fn preflight_refusal_is_returned_verbatim() {
    let mut create = op("create", "probe");
    create.content = Some("body".to_string());
    let refusal = json!({"success": false, "error": "locked", "_locked": true});
    let preflight = |_: &str, _: &str| Some(refusal.clone());
    let err = validate_batch(std::slice::from_ref(&create), None, &preflight).expect_err("locked");
    let parsed: Value = serde_json::from_str(&err).expect("json");
    assert_eq!(parsed, refusal);
}

#[test]
fn intra_batch_conflict_guard_rejects_silent_discards() {
    let mk_write = |path: &str| {
        let mut write_op = op("write_file", "probe");
        write_op.file_path = Some(path.to_string());
        write_op.file_content = Some("x".to_string());
        write_op
    };
    let mk_patch = |path: Option<&str>, old: &str, new: &str| {
        let mut patch = op("patch", "probe");
        if let Some(path) = path {
            patch.file_path = Some(path.to_string());
        }
        patch.old_string = Some(old.to_string());
        patch.new_string = Some(new.to_string());
        patch
    };
    // Double write, write+remove, patch-then-write, patch-then-remove, and a
    // path-spelling variant of the same file.
    let cases: Vec<Vec<BatchOp>> = vec![
        vec![mk_write("references/a.md"), mk_write("references/a.md")],
        vec![
            mk_write("references/b.md"),
            {
                let mut remove = op("remove_file", "probe");
                remove.file_path = Some("references/b.md".to_string());
                remove
            },
        ],
        vec![
            mk_patch(Some("references/c.md"), "seed", "edited"),
            mk_write("references/c.md"),
        ],
        vec![
            mk_patch(Some("references/c.md"), "seed", "edited"),
            {
                let mut remove = op("remove_file", "probe");
                remove.file_path = Some("references/c.md".to_string());
                remove
            },
        ],
        vec![mk_write("references/d.md"), mk_write("./references//d.md")],
        vec![
            mk_patch(None, "Step 1.", "P."),
            {
                let mut full = op("patch", "probe");
                full.content = Some("full".to_string());
                full
            },
        ],
    ];
    for ops in cases {
        let err = validate_batch(&ops, None, &no_preflight()).expect_err("conflict");
        assert!(err.contains("discard") || err.contains("rewrite"), "{err}");
    }

    // Write-then-patch on one file stays legal (additive).
    let write_then_patch = vec![
        mk_write("references/e.md"),
        mk_patch(Some("references/e.md"), "base", "base+"),
    ];
    assert!(validate_batch(&write_then_patch, None, &no_preflight()).is_ok());

    // Rewrite-first then patch stays legal; patch chains stay legal.
    let mut rewrite_first = op("patch", "probe");
    rewrite_first.content = Some("full F.".to_string());
    let rewrite_then_patch = vec![rewrite_first, mk_patch(None, "F.", "G.")];
    assert!(validate_batch(&rewrite_then_patch, None, &no_preflight()).is_ok());
    let chains = vec![mk_patch(None, "G.", "H."), mk_patch(None, "H.", "I.")];
    assert!(validate_batch(&chains, None, &no_preflight()).is_ok());
}

#[test]
fn batch_target_normalizes_spelling_variants() {
    assert_eq!(normalize_posix("references//d.md"), "references/d.md");
    assert_eq!(normalize_posix("./references//d.md"), "references/d.md");
    assert_eq!(batch_target("create", Some("references/a.md"), false), "SKILL.md");
    assert_eq!(batch_target("patch", None, true), "SKILL.md");
    assert_eq!(
        batch_target("patch", Some("references/c.md"), false),
        "references/c.md"
    );
    assert_eq!(
        batch_target("write_file", Some("./references//d.md"), false),
        "references/d.md"
    );
}

#[test]
fn snapshot_and_rollback_restore_the_skill() {
    let home = tempfile::tempdir().expect("tempdir");
    let skills = home.path().join("skills");
    write_file(&skills.join("probe"), "SKILL.md", "Step 1.\n");
    let snap_root = home.path().join("snaps");
    std::fs::create_dir_all(&snap_root).expect("snap root");

    let names = vec!["probe".to_string()];
    let snapshots = snapshot_skills(&names, &snap_root, &find_in(&skills), &BTreeMap::new())
        .expect("snapshot");
    write_file(&skills.join("probe"), "SKILL.md", "Step ONE.\n");
    let (note, failed) = rollback(&snapshots, &find_in(&skills), &[]);
    assert!(!failed, "{note}");
    assert_eq!(note, "all touched skills rolled back");
    let content = std::fs::read_to_string(skills.join("probe").join("SKILL.md")).expect("read");
    assert!(content.contains("Step 1."));
    assert!(!content.contains("Step ONE."));
}

#[test]
fn failed_create_batch_removes_the_partial_skill() {
    let home = tempfile::tempdir().expect("tempdir");
    let skills = home.path().join("skills");
    std::fs::create_dir_all(&skills).expect("skills");
    let snap_root = home.path().join("snaps");
    std::fs::create_dir_all(&snap_root).expect("snap root");

    // No pre-existing skill: snapshot is None, create target is fresh.
    let names = vec!["fresh".to_string()];
    let fresh_target = skills.join("fresh");
    let mut targets = BTreeMap::new();
    targets.insert("fresh".to_string(), fresh_target.clone());
    let snapshots = snapshot_skills(&names, &snap_root, &find_in(&skills), &targets)
        .expect("snapshot");
    std::fs::create_dir_all(&fresh_target).expect("partial create");
    write_file(&fresh_target, "SKILL.md", "partial\n");
    let applied = vec![AppliedOp {
        name: "fresh".to_string(),
        action: "create".to_string(),
        file_path: None,
    }];
    let (note, failed) = rollback(&snapshots, &find_in(&skills), &applied);
    assert!(!failed, "{note}");
    assert!(!fresh_target.exists());
}

#[test]
fn adopted_empty_dir_keeps_foreign_files() {
    let home = tempfile::tempdir().expect("tempdir");
    let skills = home.path().join("skills");
    let gamma = skills.join("gamma");
    std::fs::create_dir_all(&gamma).expect("adopted dir");
    // Foreign file lands mid-batch, outside the batch's writes.
    write_file(&gamma, "dropped.txt", "keep me");
    let snap_root = home.path().join("snaps");
    std::fs::create_dir_all(&snap_root).expect("snap root");

    let names = vec!["gamma".to_string()];
    let mut targets = BTreeMap::new();
    targets.insert("gamma".to_string(), gamma.clone());
    let snapshots = snapshot_skills(&names, &snap_root, &find_in(&skills), &targets)
        .expect("snapshot");
    write_file(&gamma, "SKILL.md", "batch\n");
    write_file(&gamma, "references/a.md", "a");
    let applied = vec![AppliedOp {
        name: "gamma".to_string(),
        action: "write_file".to_string(),
        file_path: Some("references/a.md".to_string()),
    }];
    let (note, failed) = rollback(&snapshots, &find_in(&skills), &applied);
    assert!(!failed, "{note}");
    assert!(gamma.is_dir());
    assert_eq!(
        std::fs::read_to_string(gamma.join("dropped.txt")).expect("foreign"),
        "keep me"
    );
    assert!(!gamma.join("SKILL.md").exists());
    assert!(!gamma.join("references").exists());
}

#[test]
fn failed_restore_never_destroys_the_skill() {
    let home = tempfile::tempdir().expect("tempdir");
    let skills = home.path().join("skills");
    write_file(&skills.join("probe"), "SKILL.md", "Step ONE.\n");
    // A snapshot path that cannot be read back (a file, not a dir) makes the
    // restore copy fail; the half-applied state must survive.
    let bogus_snap = home.path().join("bogus-snap");
    std::fs::write(&bogus_snap, "not a dir").expect("bogus");
    let result = hermes_tools::skill_manager_batch::restore_snapshot(
        Some(&skills.join("probe")),
        Some(&bogus_snap),
        Some(&skills.join("probe")),
        false,
        &[],
    );
    assert!(result.is_err());
    let content = std::fs::read_to_string(skills.join("probe").join("SKILL.md")).expect("read");
    assert!(content.contains("Step ONE."));
}

#[test]
fn json_envelopes_match_the_wire_shape() {
    let mut row = BatchResultRow::new("probe", "patch", None);
    row.insert_advisory("lint_warnings", json!([{"rule": "oversized-body"}]));
    row.insert_advisory("other", json!(1));
    let ok = batch_success(std::slice::from_ref(&row));
    let parsed: Value = serde_json::from_str(&ok).expect("json");
    assert_eq!(parsed["success"], json!(true));
    assert_eq!(parsed["operations_applied"], json!(1));
    assert_eq!(parsed["results"][0]["name"], json!("probe"));
    assert_eq!(parsed["results"][0]["success"], json!(true));
    assert_eq!(
        parsed["results"][0]["lint_warnings"],
        json!([{"rule": "oversized-body"}])
    );
    assert!(parsed["results"][0].get("other").is_none());

    let mut extra = Map::new();
    extra.insert("file_preview".to_string(), json!("preview"));
    extra.insert("success".to_string(), json!(true));
    let fail = batch_failure_with_extra(1, "write_file", "probe", "bad path", "all touched skills rolled back", &extra);
    let parsed: Value = serde_json::from_str(&fail).expect("json");
    assert_eq!(parsed["success"], json!(false));
    assert_eq!(parsed["failed_index"], json!(1));
    assert_eq!(parsed["completed_before_failure"], json!(1));
    assert!(parsed["error"].as_str().unwrap().contains("operations[1]"));
    assert_eq!(parsed["file_preview"], json!("preview"));

    let plain = batch_failure(4, "write_file", "beta", "unknown error", "all touched skills rolled back");
    let parsed: Value = serde_json::from_str(&plain).expect("json");
    assert!(parsed["error"].as_str().unwrap().contains("batch aborted"));
}

#[test]
fn rollback_reports_failures_without_losing_the_note() {
    let snapshots = BTreeMap::new();
    let (note, failed) = rollback(&snapshots, &|_: &str| -> Option<PathBuf> { None }, &[]);
    assert!(!failed);
    assert_eq!(note, "all touched skills rolled back");
}
