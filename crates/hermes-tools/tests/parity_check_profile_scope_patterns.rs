//! Parity oracles for `scripts/check_profile_scope_patterns.py` @ a6d60ed.
//!
//! Mirrors `tests/scripts/test_check_profile_scope_patterns.py`: a child env
//! built from `os.environ` is the shape that leaked the launch profile's
//! secrets into served-profile children (P05/C2); the same spawn through
//! `served_profile_child_env` is the fix and stays silent. The free
//! `build_session_key()` in an adapter bypasses the owner-profile seam (P32/C4)
//! while the seam itself and the exempt owners stay silent. The lint is
//! advisory: findings never fail a change.
//!
//! Tier notes:
//! - The git-diff plumbing (`added_lines_vs_base` over `origin/main`) is not
//!   ported; these tests pin file gating (`lint_path`), text scanning
//!   (`scan_text`, incl. the added-lines filter), and advisory formatting.
//! - The `PathMoves` monkeypatch arm is covered natively: `original_path`
//!   strips the `hermes_agent/` prefix, so a moved adapter still matches P32
//!   and a moved seam still does not.

use std::collections::HashSet;

use hermes_tools::check_profile_scope_patterns::{
    format_advisory, lint_path, original_path, pattern_table, scan_text, ADVISORY_EXIT_CODE,
};

// ── Pattern inventory ────────────────────────────────────────────────

#[test]
fn inventory_matches_the_validated_set() {
    let table = pattern_table();
    assert_eq!(table.len(), 20);
    let ids: Vec<&str> = table.iter().map(|p| p.id).collect();
    assert_eq!(
        ids,
        vec![
            "P05", "P06", "P08", "P10", "P11", "P13", "P17", "P18", "P19", "P21", "P22",
            "P23", "P25", "P27", "P28", "P29", "P30", "P31", "P32", "P33",
        ]
    );
    assert!(table.iter().all(|p| !p.scope_hint.is_empty() && !p.why.is_empty()));
}

// ── Upstream test 1: child env vs scoped builder ────────────────────

const HAZARD: &str = "\nimport os, subprocess\n\ndef delivery_env(author):\n    env = dict(os.environ)\n    env[\"HERMES_TURN_AUTHOR\"] = author\n    return env\n\ndef run(cmd):\n    return subprocess.Popen(cmd, env=os.environ.copy())\n";

const CLEAN: &str = "\nimport subprocess\nfrom terminal_backends.local import served_profile_child_env\n\ndef delivery_env(author, profile_home):\n    env = served_profile_child_env(target_home=profile_home, inherit_credentials=True)\n    env[\"HERMES_TURN_AUTHOR\"] = author\n    return env\n\ndef run(cmd, env):\n    return subprocess.Popen(cmd, env=env)\n";

#[test]
fn child_env_from_environ_is_flagged_and_the_scoped_builder_is_not() {
    let flagged = scan_text("tools/x.py", HAZARD, None);
    let hits: HashSet<(usize, &str)> =
        flagged.iter().map(|f| (f.line, f.pattern_id)).collect();
    assert!(hits.contains(&(5, "P05")));
    assert!(hits.contains(&(10, "P05")));
    for f in flagged.iter().filter(|f| f.pattern_id == "P05") {
        assert_eq!(f.pattern_class, "C2");
        assert!(!f.why.is_empty());
    }
    assert_eq!(scan_text("tools/x.py", CLEAN, None), vec![]);

    // Diff mode only reports lines the change added: the untouched line hides it.
    assert_eq!(scan_text("tools/x.py", HAZARD, Some(&[6])), vec![]);
    let only_five = scan_text("tools/x.py", HAZARD, Some(&[5]));
    assert_eq!(only_five.iter().map(|f| f.line).collect::<Vec<_>>(), vec![5]);
}

// ── Upstream test 2: adapter key vs seam ────────────────────────────

const FREE_KEY: &str = "\nfrom gateway.session import build_session_key\n\ndef _batch_key(self, event):\n    return build_session_key(event.source, profile=event.source.profile)\n";

const SEAM: &str = "\ndef _batch_key(self, event):\n    return self._event_session_key(event)\n";

#[test]
fn adapter_key_outside_the_seam_is_flagged_only_under_platforms() {
    let flagged = scan_text("plugins/platforms/acme/adapter.py", FREE_KEY, None);
    let triples: Vec<(usize, &str, &str)> = flagged
        .iter()
        .map(|f| (f.line, f.pattern_id, f.pattern_class))
        .collect();
    assert_eq!(triples, vec![(5, "P32", "C4")]);

    let ids: Vec<&str> = scan_text("gateway/platforms/acme.py", FREE_KEY, None)
        .iter()
        .map(|f| f.pattern_id)
        .collect();
    assert_eq!(ids, vec!["P32"]);
    assert_eq!(scan_text("plugins/platforms/acme/adapter.py", SEAM, None), vec![]);
    for owner in [
        "gateway/platforms/base.py",
        "gateway/run_startup.py",
        "gateway/session_recovery.py",
    ] {
        assert!(
            !scan_text(owner, FREE_KEY, None).iter().any(|f| f.pattern_id == "P32"),
            "{owner}"
        );
    }

    // A path regex names old paths: a moved adapter still matches, a moved
    // seam still does not.
    let moved_ids: Vec<&str> =
        scan_text("hermes_agent/gateway/platforms/acme.py", FREE_KEY, None)
            .iter()
            .map(|f| f.pattern_id)
            .collect();
    assert_eq!(moved_ids, vec!["P32"]);
    assert!(
        !scan_text("hermes_agent/gateway/platforms/base.py", FREE_KEY, None)
            .iter()
            .any(|f| f.pattern_id == "P32")
    );
}

// ── Upstream test 3: advisory, always exit 0 ────────────────────────

#[test]
fn lint_is_advisory_and_formats_findings() {
    assert_eq!(ADVISORY_EXIT_CODE, 0);
    let findings = scan_text("bad.py", "import os\nenv = os.environ.copy()\n", None);
    assert!(!findings.is_empty());
    let out = format_advisory(&findings);
    assert!(out.contains("P05/C2"));
    assert!(out.contains(":2 "));
    assert!(out.contains("ADVISORY"));
    assert!(format_advisory(&[]).contains("0 findings"));
}

// ── File gating ─────────────────────────────────────────────────────

#[test]
fn lint_path_gates_suffixes_prefixes_and_embedded_tests() {
    assert!(lint_path("tools/x.py"));
    assert!(lint_path("bots/relay.ts"));
    assert!(lint_path("apps/desktop/src/a.tsx"));
    assert!(!lint_path("tests/x.py"));
    assert!(!lint_path("website/a.ts"));
    assert!(!lint_path("skills/a.py"));
    assert!(!lint_path("optional-skills/a.py"));
    assert!(!lint_path("evals/a.py"));
    assert!(!lint_path("scripts/x.py"));
    assert!(!lint_path(".worktrees/a.py"));
    assert!(!lint_path("a/b/tests/c.py"));
    assert!(!lint_path("x.js"));
    assert!(!lint_path("node_modules/a.py"));
    assert!(!original_path("hermes_agent/gateway/platforms/acme.py")
        .starts_with("hermes_agent/"));
    assert_eq!(original_path("gateway/platforms/acme.py"), "gateway/platforms/acme.py");
}
