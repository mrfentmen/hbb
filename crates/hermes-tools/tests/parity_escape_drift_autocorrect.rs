//! Parity tests for `escape_drift_autocorrect`
//! (`tools/escape_drift_autocorrect.py` @ a6d60ed).
//!
//! Upstream oracle: `tests/tools/test_escape_drift_autocorrect.py` @ a6d60ed.
//! Contract: a verified doubled anchor is corrected only for a backslash-free
//! replacement; replacement backslashes require a clean resend and leave the
//! file unchanged. Quote correction retains its separate consistency checks,
//! and `note` reports when a correction fired.
//!
//! The upstream file also drives the correction through `patch_tool`,
//! `skill_manage`, and the ACP approval preview. Those entry points live in
//! other crates and are not re-tested here; every assertion below pins the
//! correction function itself (`maybe_correct_escape_drift`), which is what
//! those integration tests observe via success / error / file bytes / note.

use hermes_tools::escape_drift_autocorrect::{
    maybe_correct_backslash_doubling, maybe_correct_escape_drift,
    maybe_correct_quote_escaping, AmbiguousEscapeDriftError,
};

fn is_ambiguous(err: &AmbiguousEscapeDriftError) -> bool {
    err.0.contains("intended escaping")
}

// ── Mixed quote escaping: real escape beside drift is not corrected ─────────
// Upstream: `_MIXED_CALLS["quote_new_line_really_escaped"]`.

const MIXED_CONTENT: &str = "x = 'it'\n";
const MIXED_OLD: &str = r#"x = \'it\'"#;

fn mixed_new() -> String {
    format!("{}\n{}", MIXED_OLD, r#"y = "say \"hi\"""#)
}

#[test]
fn mixed_quote_escaping_is_not_corrected() {
    let new = mixed_new();
    let (old_out, new_out, note) =
        maybe_correct_escape_drift(MIXED_OLD, &new, MIXED_CONTENT).unwrap();
    assert_eq!(old_out, MIXED_OLD);
    assert_eq!(new_out, new);
    assert_eq!(note, None);
}

// ── Replacement escapes a quote kind the anchor never proves ────────────────
// Upstream: `_UNPROVEN_QUOTE_KIND`.

const UNPROVEN_CONTENT: &str = "message = \"it's fine\"\n";
const UNPROVEN_OLD: &str = r#"it\'s fine"#;
const UNPROVEN_NEW: &str = r#"it\'s \"great\""#;

#[test]
fn quote_kind_escaped_only_in_replacement_is_rejected() {
    let err = maybe_correct_escape_drift(UNPROVEN_OLD, UNPROVEN_NEW, UNPROVEN_CONTENT)
        .expect_err("must reject unproven quote kind");
    assert!(is_ambiguous(&err), "{err}");
}

// ── Shared correction policy ────────────────────────────────────────────────
// Upstream: `_SHARED_CASES` (backslash_free / quote / ambiguous). The engine
// fan-out (replace / v4a / skill) and the approval-preview agreement live in
// other crates; here each row pins the shared correction outcome directly.

#[test]
fn shared_backslash_free_anchor_halves_with_note() {
    let content = "pat = r\"\\d+\"\n";
    let old = r#"pat = r"\\d+""#;
    let (old_out, new_out, note) =
        maybe_correct_escape_drift(old, "pat = None", content).unwrap();
    assert_eq!(old_out, "pat = r\"\\d+\"");
    assert_eq!(new_out, "pat = None");
    let note = note.expect("correction must report a note");
    assert!(
        note.contains("escape-drift auto-corrected"),
        "{note}"
    );
    assert!(note.contains("halved doubled"), "{note}");
}

#[test]
fn shared_quote_anchor_strips_with_note() {
    let (old_out, new_out, note) =
        maybe_correct_escape_drift(r#"x = \'it\'"#, r#"x = \'its\'"#, "x = 'it'\n")
            .unwrap();
    assert_eq!(old_out, "x = 'its'");
    assert_eq!(new_out, "x = 'its'");
    let note = note.expect("correction must report a note");
    assert!(
        note.contains("escape-drift auto-corrected"),
        "{note}"
    );
    assert!(note.contains("spurious backslash"), "{note}");
}

#[test]
fn shared_ambiguous_replacement_backslashes_rejected() {
    let content = "pat = r\"\\d+\"\n";
    let old = r#"pat = r"\\d+""#;
    let new = r#"pat = r"\\w+""#;
    let err = maybe_correct_escape_drift(old, new, content)
        .expect_err("replacement backslashes must be rejected");
    assert!(
        err.0.contains("intentional backslashes"),
        "{err}"
    );
    assert!(is_ambiguous(&err));
}

// ── Doubled anchor with replacement backslashes is rejected, never mangled ──
// Upstream: `TestPatchEndToEnd::test_doubled_anchor_with_replacement_backslashes_is_rejected`.

const ANCHOR_CONTENT: &str = "sep = r\"a\\b\"\n";
const ANCHOR_OLD: &str = r#"sep = r"a\\b""#;

#[test]
fn doubled_anchor_rejects_clean_replacement_with_backslash() {
    let err = maybe_correct_escape_drift(ANCHOR_OLD, r#"sep = r"a\c""#, ANCHOR_CONTENT)
        .expect_err("must reject");
    assert!(err.0.contains("intentional backslashes"), "{err}");
}

#[test]
fn doubled_anchor_rejects_windows_path_replacement() {
    let new = "sep = r\"a\\\\c\"\nother = \"C:\\\\backup\"";
    let err = maybe_correct_escape_drift(ANCHOR_OLD, new, ANCHOR_CONTENT)
        .expect_err("must reject");
    assert!(err.0.contains("intentional backslashes"), "{err}");
}

#[test]
fn doubled_anchor_rejects_odd_escape_replacement() {
    let new = "sep = r\"a\\\\c\"\nprint(\"done\\n\")";
    let err = maybe_correct_escape_drift(ANCHOR_OLD, new, ANCHOR_CONTENT)
        .expect_err("must reject");
    assert!(err.0.contains("intentional backslashes"), "{err}");
}

#[test]
fn doubled_anchor_rejects_all_runs_even_replacement() {
    let err = maybe_correct_escape_drift(ANCHOR_OLD, r#"sep = r"a\\c""#, ANCHOR_CONTENT)
        .expect_err("must reject");
    assert!(err.0.contains("intentional backslashes"), "{err}");
}

#[test]
fn backslash_mixed_call_rejected_not_mangled() {
    let content = "pat = re.compile(r\"\\d+\")\nsep = r\"a\\b\"\n";
    let old = "pat = re.compile(r\"\\\\d+\")\nsep = r\"a\\\\b\"";
    let new = "pat = re.compile(r\"\\\\w+\")\nsep = r\"a\\\\b\"\nprint(\"done\\n\")";
    let err = maybe_correct_escape_drift(old, new, content).expect_err("must reject");
    assert!(err.0.contains("intentional backslashes"), "{err}");
}

#[test]
fn quote_mixed_call_rejected_not_mangled_at_function_level() {
    // At the patch_tool level this call fails without touching the file;
    // at this function's level the outcome is "no correction", which is what
    // makes the downstream match fail instead of applying mangled text.
    let new = mixed_new();
    let (old_out, new_out, note) =
        maybe_correct_escape_drift(MIXED_OLD, &new, MIXED_CONTENT).unwrap();
    assert_eq!((old_out.as_str(), new_out.as_str()), (MIXED_OLD, new.as_str()));
    assert_eq!(note, None);
}

#[test]
fn quote_kind_only_in_replacement_rejected_at_function_level() {
    let err = maybe_correct_escape_drift(UNPROVEN_OLD, UNPROVEN_NEW, UNPROVEN_CONTENT)
        .expect_err("must reject");
    assert!(err.0.contains("intended escaping"), "{err}");
}

// ── Verified corrections carry the note ─────────────────────────────────────
// Upstream: `test_verified_correction_with_note`.

#[test]
fn verified_backslash_free_replacement_corrects_with_note() {
    let content = "pat = re.compile(r\"\\d+\")\n";
    let old = "pat = re.compile(r\"\\\\d+\")";
    let (old_out, new_out, note) =
        maybe_correct_escape_drift(old, "pat = None", content).unwrap();
    assert_eq!(old_out, "pat = re.compile(r\"\\d+\")");
    assert_eq!(new_out, "pat = None");
    assert!(
        note.expect("note required").contains("escape-drift auto-corrected")
    );
}

#[test]
fn verified_quote_escaped_replacement_corrects_with_note() {
    let (old_out, new_out, note) = maybe_correct_escape_drift(
        r#"x = \'it\'"#,
        "x = \\'its\\'\ny = \\'ok\\'",
        "x = 'it'\n",
    )
    .unwrap();
    assert_eq!(old_out, "x = 'its'");
    assert_eq!(new_out, "x = 'its'\ny = 'ok'");
    assert!(
        note.expect("note required").contains("escape-drift auto-corrected")
    );
}

// ── A file that really contains the escapes is left alone ───────────────────
// Upstream: `test_file_really_containing_escapes_is_left_alone`. The end state
// is a plain replace of old with new and no note.

#[test]
fn real_double_backslash_in_file_left_alone() {
    let content = "s = \"a\\\\b\"\n";
    let old = "s = \"a\\\\b\"";
    let new = "s = \"a\\\\c\"";
    let (old_out, new_out, note) = maybe_correct_escape_drift(old, new, content).unwrap();
    assert_eq!((old_out.as_str(), new_out.as_str()), (old, new));
    assert_eq!(note, None);
    assert_eq!(content.replace(old, new), "s = \"a\\\\c\"\n");
}

#[test]
fn real_escaped_quote_in_file_left_alone() {
    let content = "s = 'it\\'s'\n";
    let old = "s = 'it\\'s'";
    let new = "s = 'it\\'s ok'";
    let (old_out, new_out, note) = maybe_correct_escape_drift(old, new, content).unwrap();
    assert_eq!((old_out.as_str(), new_out.as_str()), (old, new));
    assert_eq!(note, None);
    assert_eq!(content.replace(old, new), "s = 'it\\'s ok'\n");
}

#[test]
fn clean_resend_matching_file_left_alone() {
    let content = "sep = r\"a\\b\"\n";
    let old = "sep = r\"a\\b\"";
    let new = "sep = r\"a\\c\"\nother = \"C:\\\\backup\"";
    let (old_out, new_out, note) = maybe_correct_escape_drift(old, new, content).unwrap();
    assert_eq!((old_out.as_str(), new_out.as_str()), (old, new));
    assert_eq!(note, None);
    assert_eq!(
        content.replace(old, new),
        "sep = r\"a\\c\"\nother = \"C:\\\\backup\"\n"
    );
}

// ── Unit pins for the two correction stages ──────────────────────────────────

#[test]
fn exact_anchor_never_corrects() {
    let content = "plain\n";
    let (o, n) = maybe_correct_backslash_doubling("plain", "changed", content).unwrap();
    assert_eq!((o.as_str(), n.as_str()), ("plain", "changed"));
    let (o, n) = maybe_correct_quote_escaping("plain", "changed", content).unwrap();
    assert_eq!((o.as_str(), n.as_str()), ("plain", "changed"));
}

#[test]
fn odd_backslash_run_never_corrects() {
    // Three backslashes: not all runs even, and the halved form is not verified.
    let content = "a\\b\n";
    let old = "a\\\\\\b";
    let (o, n, note) = maybe_correct_escape_drift(old, "clean", content).unwrap();
    assert_eq!((o.as_str(), n.as_str()), (old, "clean"));
    assert_eq!(note, None);
}

#[test]
fn bare_quote_beside_escaped_quote_refuses() {
    // A bare `'` beside `\'` in the same call: the kind was not drifted, so
    // the `\'` is real and no correction applies — even though the stripped
    // form is present in the file.
    let content = "it's 'x'\n";
    let old = "it's \\'x\\'";
    let (o, n, note) = maybe_correct_escape_drift(old, old, content).unwrap();
    assert_eq!((o.as_str(), n.as_str()), (old, old));
    assert_eq!(note, None);
}
