//! Parity oracles for `scripts/releases/draft_warning.py` @ a6d60ed.
//! Mirrors `tests/scripts/test_release_entrypoint.py::test_draft_body_is_fenced_at_top_and_bottom`
//! and `tests/scripts/test_stable_release.py` strip cases (incl. the
//! `_fenced_body` helper shape: warning block, notes, warning block).

use hermes_tools::releases_draft_warning::{
    draft_body, strip_draft_warning, WARNING_CLOSE, WARNING_OPEN,
};

fn assert_std_error<E: std::error::Error>(_: &E) {}

#[test]
fn draft_body_is_fenced_at_top_and_bottom() {
    let body = draft_body(
        "0.21.5",
        "rc.2-v0.21.5",
        "## What's changed\n- x",
    );
    assert!(body.starts_with(WARNING_OPEN));
    assert!(body.trim_end().ends_with(WARNING_CLOSE));
    assert_eq!(body.matches(WARNING_OPEN).count(), 2);
    assert_eq!(body.matches(WARNING_CLOSE).count(), 2);
    assert!(body.contains("python scripts/release.py publish --version 0.21.5"));
    assert!(body.contains("python scripts/release.py abandon --version 0.21.5"));
    assert!(body.contains("## What's changed\n- x"));
    assert!(body.contains("rc.2-v0.21.5"));
}

#[test]
fn strip_removes_both_blocks_and_keeps_the_notes() {
    let block = format!("{WARNING_OPEN}\nDO NOT PUBLISH THIS BY HAND\n{WARNING_CLOSE}");
    let notes = "## What's changed\n- x";
    let body = format!("{block}\n{notes}\n{block}");
    assert_eq!(strip_draft_warning(&body).expect("balanced").trim(), notes);
    assert_eq!(strip_draft_warning("just notes").expect("plain"), "just notes");
}

#[test]
fn strip_roundtrips_draft_body_to_notes() {
    let notes = "## What's changed\n- x";
    let body = draft_body("1.2.3", "rc.2-v1.2.3", notes);
    assert_eq!(strip_draft_warning(&body).expect("balanced").trim(), notes);
}

#[test]
fn strip_refuses_unbalanced_fences() {
    let cases = [
        format!("{WARNING_OPEN}\nunbalanced"),
        format!("text\n{WARNING_CLOSE}"),
        format!("{WARNING_OPEN}\n{WARNING_OPEN}\n{WARNING_CLOSE}"),
        format!("{WARNING_OPEN}text"),
    ];
    for body in &cases {
        let err = strip_draft_warning(body).expect_err("must refuse unbalanced fence");
        assert_eq!(err.message(), "draft warning fences are unbalanced");
        assert_eq!(err.to_string(), "draft warning fences are unbalanced");
        assert_std_error(&err);
    }
}

#[test]
fn strip_keeps_versioned_commands_and_names_attempt() {
    let body = draft_body("0.21.5", "rc.2-v0.21.5", "notes");
    assert!(body.contains("rc.2-v0.21.5"));
    assert!(body.contains("v0.21.5"));
    let stripped = strip_draft_warning(&body).expect("balanced");
    assert!(!stripped.contains(WARNING_OPEN));
    assert!(!stripped.contains(WARNING_CLOSE));
    assert_eq!(stripped.trim(), "notes");
}
