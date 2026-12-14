//! Parity oracles for `tools/skill_manager_guards.py` @ a6d60ed.
//!
//! Mirrors upstream `tests/tools/test_skill_manager_tool.py` @ a6d60ed:
//! the pinned guard, the rmtree defense (`_validate_delete_target`), the
//! autonomous-delete ownership policy (#134289, #67140), the read-before-write
//! gate, the consolidation fail-closed guard (#29912), and the content lock
//! (#25083, #140332). `skill_manage`/`skill_view` wiring lives in the
//! unported `skill_manager_tool`; here each guard is exercised through the
//! same decision table with injected lookups (the `set_config_loader`-style
//! seam documented in the module).

use std::collections::HashMap;
use std::path::PathBuf;

use hermes_tools::skill_manager_guards::{
    background_review_delete_guard, background_review_has_read,
    background_review_preflight, background_review_read_before_write_guard,
    containing_skills_root, curator_consolidation_delete_guard, is_curator_managed_record,
    is_essential, is_path_redirect, locked_guard, mark_background_review_skill_read,
    pinned_guard, refusal, reset_background_review_read_marks, resolved_roots, resolved_str,
    skill_refusal, validate_delete_target, DeleteGuardInputs, UsageRecord, ESSENTIAL_SKILLS,
};
use hermes_tools::skill_provenance::{
    reset_current_write_origin, set_current_write_origin, BACKGROUND_REVIEW,
};

fn allow_all_delete_inputs() -> DeleteGuardInputs {
    DeleteGuardInputs {
        pinned: Some(false),
        is_external: Some(false),
        protected_builtin: false,
        hub_installed: false,
        bundled: false,
        usage: Ok(Some(UsageRecord {
            created_by: Some("agent".to_string()),
            agent_created: false,
        })),
    }
}

fn unlocked(_: &str) -> Result<bool, ()> {
    Ok(false)
}

// ── refusal shape ─────────────────────────────────────────────────────────

#[test]
fn refusal_is_success_false_with_error() {
    let r = refusal("nope");
    let v = r.to_json();
    assert_eq!(v["success"], serde_json::json!(false));
    assert_eq!(v["error"], serde_json::json!("nope"));
    assert!(v.get("_read_before_write_required").is_none());
    assert!(v.get("_locked").is_none());
    assert!(v.get("_fail_closed").is_none());
}

#[test]
fn skill_refusal_names_unlock_command() {
    let text = skill_refusal("locked-skill");
    assert!(text.contains("Skill 'locked-skill' is locked by the user"));
    assert!(text.contains("hermes curator unlock locked-skill"));
}

#[test]
fn essential_skills_pins_hermes_agent() {
    assert_eq!(ESSENTIAL_SKILLS, &["hermes-agent"]);
    assert!(is_essential("hermes-agent"));
    assert!(!is_essential("other"));
}

// ── resolved_str / roots ──────────────────────────────────────────────────

#[test]
fn resolved_str_falls_back_without_canonical_path() {
    let missing = PathBuf::from("/definitely/missing/hbb-guard-probe-xyz/SKILL.md");
    assert_eq!(resolved_str(&missing), missing.to_string_lossy());
}

#[test]
fn resolved_roots_skips_unresolvable_roots() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let skill = tmp.path().join("s");
    std::fs::create_dir_all(&skill).expect("mkdir");
    let missing_root = tmp.path().join("no-such-root");
    let (resolved, roots) = resolved_roots(&skill, &[missing_root]);
    assert!(resolved.to_string_lossy().contains('s'));
    assert!(roots.is_empty());
}

#[test]
fn containing_skills_root_prefers_match_else_local() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let local = tmp.path().join("local");
    let external = tmp.path().join("vault");
    std::fs::create_dir_all(&local).expect("mkdir local");
    std::fs::create_dir_all(&external).expect("mkdir external");
    let skill_file = local.join("my-skill").join("SKILL.md");
    std::fs::create_dir_all(skill_file.parent().unwrap()).expect("mkdir skill");
    std::fs::write(&skill_file, "# x\n").expect("write");
    let roots = vec![local.clone(), external.clone()];
    assert_eq!(
        containing_skills_root(&skill_file, &roots, &local),
        local
    );
    let outside = tmp.path().join("elsewhere.md");
    std::fs::write(&outside, "x").expect("write outside");
    assert_eq!(
        containing_skills_root(&outside, &roots, &local),
        local
    );
}

// ── validate_delete_target (Kilo #11227 defense) ─────────────────────────

#[test]
fn normal_delete_target_inside_root_passes() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let skills = tmp.path().join("skills");
    let skill_dir = skills.join("good-skill");
    std::fs::create_dir_all(&skill_dir).expect("mkdir");
    std::fs::write(skill_dir.join("SKILL.md"), "# x\n").expect("write");
    assert_eq!(validate_delete_target(&skill_dir, &[skills]), None);
}

#[test]
fn skills_root_itself_is_refused() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let skills = tmp.path().join("skills");
    std::fs::create_dir_all(&skills).expect("mkdir");
    let err = validate_delete_target(&skills, &[skills]).expect("refuse root");
    assert!(err.contains("skills root"));
    assert!(skills.exists());
}

#[test]
fn out_of_tree_path_is_refused() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let skills = tmp.path().join("skills");
    let outside = tmp.path().join("outside_skill");
    std::fs::create_dir_all(&skills).expect("mkdir skills");
    std::fs::create_dir_all(&outside).expect("mkdir outside");
    let err = validate_delete_target(&outside, &[skills]).expect("refuse outside");
    assert!(err.contains("skills root"));
    assert!(outside.exists());
}

#[cfg(unix)]
#[test]
fn symlinked_skill_dir_is_refused_and_victim_survives() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let victim = tmp.path().join("precious_victim");
    std::fs::create_dir_all(&victim).expect("mkdir victim");
    std::fs::write(victim.join("important.txt"), "DO NOT DELETE").expect("write");
    let skills = tmp.path().join("skills");
    std::fs::create_dir_all(&skills).expect("mkdir skills");
    let evil = skills.join("evil-skill");
    std::os::unix::fs::symlink(&victim, &evil).expect("symlink");
    assert!(is_path_redirect(&evil));
    let err = validate_delete_target(&evil, &[skills]).expect("refuse symlink");
    assert!(err.to_lowercase().contains("symlink"));
    assert_eq!(
        std::fs::read_to_string(victim.join("important.txt")).expect("read"),
        "DO NOT DELETE"
    );
}

#[test]
fn regular_dir_is_not_a_redirect() {
    let tmp = tempfile::tempdir().expect("tempdir");
    assert!(!is_path_redirect(tmp.path()));
}

// ── pinned guard ──────────────────────────────────────────────────────────

#[test]
fn pinned_guard_essential_refuses_delete() {
    let err = pinned_guard("hermes-agent", true, Some(false)).expect("essential");
    assert!(err.contains("essential"));
}

#[test]
fn pinned_guard_pinned_refuses_delete() {
    let err = pinned_guard("my-skill", false, Some(true)).expect("pinned");
    assert!(err.to_lowercase().contains("pinned"));
    assert!(err.contains("hermes curator unpin my-skill"));
}

#[test]
fn pinned_guard_unpinned_or_unreadable_allows() {
    assert_eq!(pinned_guard("my-skill", false, Some(false)), None);
    // Corrupt sidecar fails open for the pin gate.
    assert_eq!(pinned_guard("my-skill", false, None), None);
}

// ── background delete ownership (#134289, #67140) ─────────────────────────

#[test]
fn foreground_delete_guard_never_refuses() {
    let inputs = DeleteGuardInputs {
        pinned: Some(true),
        is_external: Some(true),
        protected_builtin: true,
        hub_installed: true,
        bundled: true,
        usage: Err(()),
    };
    assert_eq!(background_review_delete_guard("my-skill", &inputs), None);
}

#[test]
fn background_delete_refuses_pinned_external_and_tiers() {
    let token = set_current_write_origin(BACKGROUND_REVIEW);
    reset_background_review_read_marks();
    let base = allow_all_delete_inputs();
    let pinned = DeleteGuardInputs {
        pinned: Some(true),
        ..base.clone()
    };
    let err = background_review_delete_guard("my-skill", &pinned)
        .expect("pinned")
        .error;
    assert!(err.contains("pinned skill"));
    let external = DeleteGuardInputs {
        is_external: Some(true),
        ..base.clone()
    };
    let err = background_review_delete_guard("my-skill", &external)
        .expect("external")
        .error;
    assert!(err.contains("external_dirs"));
    for (label, inputs) in [
        (
            "protected built-in",
            DeleteGuardInputs {
                protected_builtin: true,
                ..base.clone()
            },
        ),
        (
            "hub-installed",
            DeleteGuardInputs {
                hub_installed: true,
                ..base.clone()
            },
        ),
        (
            "bundled",
            DeleteGuardInputs {
                bundled: true,
                ..base.clone()
            },
        ),
    ] {
        let err = background_review_delete_guard("bundled", &inputs)
            .expect("tier")
            .error;
        assert!(err.to_lowercase().contains(&label[..7]), "{label}: {err}");
    }
    reset_current_write_origin(token);
}

#[test]
fn background_delete_allows_only_curator_managed() {
    let token = set_current_write_origin(BACKGROUND_REVIEW);
    // Missing record and created_by null resolve identically: refused.
    for (detail, usage) in [
        ("no usage record", Ok(None)),
        (
            "created_by=None",
            Ok(Some(UsageRecord {
                created_by: None,
                agent_created: false,
            })),
        ),
        (
            "created_by='user'",
            Ok(Some(UsageRecord {
                created_by: Some("user".to_string()),
                agent_created: false,
            })),
        ),
    ] {
        let inputs = DeleteGuardInputs {
            usage,
            ..allow_all_delete_inputs()
        };
        let err = background_review_delete_guard("flip-skill", &inputs)
            .expect("refuse unmanaged")
            .error;
        assert!(err.contains("not curator-managed"), "{err}");
        assert!(err.contains(detail), "{err}");
        // Both attempts agree (no flip after bookkeeping writes).
        let again = background_review_delete_guard("flip-skill", &inputs)
            .expect("stable")
            .error;
        assert!(again.contains("not curator-managed"));
    }
    // Adoption lifts the refusal via either opt-in field.
    for usage in [
        Ok(Some(UsageRecord {
            created_by: Some("agent".to_string()),
            agent_created: false,
        })),
        Ok(Some(UsageRecord {
            created_by: None,
            agent_created: true,
        })),
    ] {
        let inputs = DeleteGuardInputs {
            usage,
            ..allow_all_delete_inputs()
        };
        assert_eq!(
            background_review_delete_guard("adopt-me", &inputs),
            None
        );
    }
    assert!(is_curator_managed_record(Some(&UsageRecord {
        created_by: Some("agent".to_string()),
        agent_created: false,
    })));
    assert!(!is_curator_managed_record(None));
    reset_current_write_origin(token);
}

#[test]
fn background_delete_fails_closed_on_unreadable_provenance() {
    let token = set_current_write_origin(BACKGROUND_REVIEW);
    let inputs = DeleteGuardInputs {
        usage: Err(()),
        ..allow_all_delete_inputs()
    };
    let err = background_review_delete_guard("manual-skill", &inputs)
        .expect("ownership")
        .error;
    assert!(err.to_lowercase().contains("ownership"));
    reset_current_write_origin(token);
}

// ── read-before-write ─────────────────────────────────────────────────────

#[test]
fn foreground_write_needs_no_read_mark() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let target = tmp.path().join("SKILL.md");
    std::fs::write(&target, "# x\n").expect("write");
    assert_eq!(
        background_review_read_before_write_guard("my-skill", &target, "patch", "SKILL.md"),
        None
    );
}

#[test]
fn background_write_requires_exact_target_read() {
    let token = set_current_write_origin(BACKGROUND_REVIEW);
    reset_background_review_read_marks();
    let tmp = tempfile::tempdir().expect("tempdir");
    let skill_md = tmp.path().join("SKILL.md");
    let support = tmp.path().join("references").join("workflow.md");
    std::fs::create_dir_all(support.parent().unwrap()).expect("mkdir");
    std::fs::write(&skill_md, "# x\n").expect("write skill");
    std::fs::write(&support, "old workflow\n").expect("write support");
    // Nothing read yet: blocked with the flag.
    let blocked =
        background_review_read_before_write_guard("reviewed", &skill_md, "patch", "SKILL.md")
            .expect("blocked");
    assert!(blocked.read_before_write_required);
    assert!(blocked.to_json()["_read_before_write_required"] == serde_json::json!(true));
    // Reading SKILL.md does not authorize a supporting file.
    mark_background_review_skill_read(&skill_md);
    assert!(background_review_has_read(&skill_md));
    let blocked_support = background_review_read_before_write_guard(
        "reviewed",
        &support,
        "write_file",
        "supporting file",
    )
    .expect("support blocked");
    assert!(blocked_support.read_before_write_required);
    // Reading that file authorizes it.
    mark_background_review_skill_read(&support);
    assert_eq!(
        background_review_read_before_write_guard(
            "reviewed",
            &support,
            "write_file",
            "supporting file"
        ),
        None
    );
    reset_current_write_origin(token);
    reset_background_review_read_marks();
}

#[test]
fn read_marks_are_noop_in_foreground_and_isolated_by_reset() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let target = tmp.path().join("SKILL.md");
    std::fs::write(&target, "# x\n").expect("write");
    // Foreground mark is a no-op.
    mark_background_review_skill_read(&target);
    assert!(!background_review_has_read(&target));
    let token = set_current_write_origin(BACKGROUND_REVIEW);
    reset_background_review_read_marks();
    mark_background_review_skill_read(&target);
    assert!(background_review_has_read(&target));
    // A fresh review starts isolated.
    reset_background_review_read_marks();
    assert!(!background_review_has_read(&target));
    reset_current_write_origin(token);
}

// ── consolidation fail-closed (#29912) ────────────────────────────────────

#[test]
fn consolidation_allows_verified_absorbed_delete_only_in_background() {
    // Foreground never gated.
    assert_eq!(
        curator_consolidation_delete_guard("active-skill", None),
        None
    );
    let token = set_current_write_origin(BACKGROUND_REVIEW);
    assert_eq!(
        curator_consolidation_delete_guard("active-skill", Some("umbrella")),
        None
    );
    assert_eq!(
        curator_consolidation_delete_guard("active-skill", Some("  umbrella  ")),
        None
    );
    for absorbed in [None, Some(""), Some("   ")] {
        let refused = curator_consolidation_delete_guard("active-skill", absorbed)
            .expect("bare prune refused");
        assert!(refused.fail_closed);
        assert!(refused.to_json()["_fail_closed"] == serde_json::json!(true));
        assert!(refused.error.contains("Keeping 'active-skill' active"));
    }
    reset_current_write_origin(token);
}

// ── content lock (#25083) ─────────────────────────────────────────────────

#[test]
fn lock_exempts_create_and_empty_names() {
    let is_locked = |_: &str| -> Result<bool, ()> { Ok(true) };
    assert_eq!(
        locked_guard("locked-skill", "create", Ok(None), &is_locked),
        None
    );
    assert_eq!(locked_guard("", "patch", Ok(None), &is_locked), None);
}

#[test]
fn locked_skill_refuses_mutations_foreground_and_background() {
    let mut locked = HashMap::new();
    locked.insert("locked-skill".to_string(), true);
    let is_locked = |name: &str| -> Result<bool, ()> { Ok(locked.contains_key(name)) };
    for action in ["patch", "edit", "write_file", "remove_file", "delete"] {
        let refused = locked_guard("locked-skill", action, Ok(None), &is_locked)
            .expect("locked");
        assert!(refused.locked);
        assert!(refused.error.to_lowercase().contains("locked"));
        assert!(refused
            .error
            .contains("hermes curator unlock locked-skill"));
    }
    // Unlocked sibling keeps learning.
    assert_eq!(
        locked_guard("sibling-skill", "patch", Ok(None), &is_locked),
        None
    );
    // Background sees the same refusal.
    let token = set_current_write_origin(BACKGROUND_REVIEW);
    let refused =
        locked_guard("locked-skill", "patch", Ok(None), &is_locked).expect("bg locked");
    assert!(refused.error.contains("hermes curator unlock locked-skill"));
    reset_current_write_origin(token);
}

#[test]
fn lock_resolves_categorized_frontmatter_and_dir_names() {
    let is_locked = |name: &str| -> Result<bool, ()> { Ok(name == "locked-cat") };
    // Bare/cat-name form resolves via basename.
    assert!(locked_guard("ops/locked-cat", "patch", Ok(None), &is_locked)
        .expect("path")
        .error
        .to_lowercase()
        .contains("locked"));
    // Frontmatter/display name resolves via the _find_skill directory name.
    assert!(locked_guard(
        "test-skill",
        "patch",
        Ok(Some("locked-cat".to_string())),
        &is_locked
    )
    .expect("frontmatter")
    .error
    .to_lowercase()
    .contains("locked"));
}

#[test]
fn corrupt_sidecar_fails_closed_only_for_autonomous_writes() {
    let failing = |_: &str| -> Result<bool, ()> { Err(()) };
    // Foreground stays open so one corrupt file never freezes every edit.
    assert_eq!(
        locked_guard("any-skill", "patch", Err(()), &failing),
        None
    );
    let token = set_current_write_origin(BACKGROUND_REVIEW);
    let refused = locked_guard("any-skill", "patch", Err(()), &failing)
        .expect("bg fail-closed");
    assert!(refused.locked);
    assert!(refused.error.contains("could not be verified"));
    reset_current_write_origin(token);
}

// ── preflight (single-op and batch chokepoint) ────────────────────────────

#[test]
fn preflight_prefers_lock_then_delete_ownership() {
    let locked_refusal = refusal("locked");
    let tmp = tempfile::tempdir().expect("tempdir");
    let existing = tmp.path().join("skill");
    std::fs::create_dir_all(&existing).expect("mkdir");
    // Lock wins over everything, even non-delete actions.
    let out = background_review_preflight(
        "patch",
        "locked-skill",
        Some(locked_refusal.clone()),
        Some(&existing),
        &allow_all_delete_inputs(),
    );
    assert_eq!(out, Some(locked_refusal));
    // Non-delete without a lock proceeds.
    assert_eq!(
        background_review_preflight("patch", "s", None, Some(&existing), &allow_all_delete_inputs()),
        None
    );
    // Delete without an existing skill proceeds (nothing to guard).
    assert_eq!(
        background_review_preflight("delete", "missing", None, None, &allow_all_delete_inputs()),
        None
    );
    // Delete with an unmanaged existing skill is refused.
    let token = set_current_write_origin(BACKGROUND_REVIEW);
    let unmanaged = DeleteGuardInputs {
        usage: Ok(None),
        ..allow_all_delete_inputs()
    };
    let out = background_review_preflight(
        "delete",
        "flip-skill",
        None,
        Some(&existing),
        &unmanaged,
    )
    .expect("ownership");
    assert!(out.error.contains("not curator-managed"));
    // Managed existing skill passes preflight.
    assert_eq!(
        background_review_preflight(
            "delete",
            "adopt-me",
            None,
            Some(&existing),
            &allow_all_delete_inputs()
        ),
        None
    );
    reset_current_write_origin(token);
}
