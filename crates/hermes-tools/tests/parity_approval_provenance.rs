//! Parity oracles for `approval/provenance.py` @ a6d60ed.
//!
//! Upstream behavior is pinned by
//! `tests/tools/test_approval_provenance.py`: each covered finding
//! reports the decision that covers it, the allowlist names its entry,
//! an unflagged command stays bare, and the label is the grant the
//! check accepted. The unit-level contract (dict shapes, scope phrases,
//! note sentences) lives in `approval/provenance.py` itself.

use hermes_tools::approval_provenance::{
    allowlisted_result, preapproval_note, preapproved_result, scope_phrase, PreApprovedEntry,
    ProvenanceError, SCOPE_ALLOWLIST, SCOPE_PERMANENT, SCOPE_SESSION,
};

fn entry(description: &str, scope: &str, rule: Option<&str>) -> PreApprovedEntry {
    PreApprovedEntry {
        description: description.to_string(),
        scope: scope.to_string(),
        rule: rule.map(str::to_string),
    }
}

#[test]
fn each_finding_reports_the_decision_that_covers_it() {
    // test_approval_provenance.py:40-50: PIPE covered by session, UPLOAD by permanent.
    let result = preapproved_result(
        &[("pipe-key", "pipe through shell"), ("upload-key", "env exfil upload")],
        |key| {
            if key == "pipe-key" {
                SCOPE_SESSION.to_string()
            } else {
                SCOPE_PERMANENT.to_string()
            }
        },
    );
    assert!(result.approved);
    assert_eq!(result.message, None);
    assert_eq!(
        result.pre_approved,
        vec![
            entry("pipe through shell", SCOPE_SESSION, None),
            entry("env exfil upload", SCOPE_PERMANENT, None),
        ]
    );
}

#[test]
fn revoked_grant_label_is_the_grant_the_check_accepted() {
    // test_approval_provenance.py:99-111: label comes from the scopes the
    // check accepted, even if revoked right after.
    let result = preapproved_result(&[("w", "world/other-writable permissions")], |_| {
        SCOPE_PERMANENT.to_string()
    });
    assert_eq!(
        result.pre_approved,
        vec![entry(
            "world/other-writable permissions",
            SCOPE_PERMANENT,
            None
        )]
    );
}

#[test]
fn allowlist_result_names_the_entry() {
    // test_approval_provenance.py:53-61: waved through by the allowlist entry.
    let result = allowlisted_result("chmod 777 build*", "world/other-writable permissions");
    assert!(result.approved);
    assert_eq!(result.message, None);
    assert_eq!(
        result.pre_approved,
        vec![entry(
            "world/other-writable permissions",
            SCOPE_ALLOWLIST,
            Some("chmod 777 build*")
        )]
    );
}

#[test]
fn allowlist_note_names_the_config_entry() {
    // test_approval_provenance.py:59-61 exact sentence.
    let result = allowlisted_result("chmod 777 build*", "world/other-writable permissions");
    assert_eq!(
        preapproval_note(&result.pre_approved).expect("note"),
        "Command was flagged (world/other-writable permissions) and auto-approved by \
         the command_allowlist entry `chmod 777 build*` in config.yaml."
    );
}

#[test]
fn session_note_for_withdrawn_always_grant() {
    // test_approval_provenance.py:80-95: an 'always' answer whose
    // allowlist entry the operator removed reads as a session approval.
    let entries = vec![entry(
        "world/other-writable permissions",
        SCOPE_SESSION,
        None,
    )];
    assert_eq!(
        preapproval_note(&entries).expect("note"),
        "Command was flagged (world/other-writable permissions) and auto-approved by \
         an approval the user gave earlier in this session."
    );
}

#[test]
fn permanent_note_names_the_always_approval() {
    let entries = vec![entry(
        "world/other-writable permissions",
        SCOPE_PERMANENT,
        None,
    )];
    assert_eq!(
        preapproval_note(&entries).expect("note"),
        "Command was flagged (world/other-writable permissions) and auto-approved by \
         an 'always' approval the user saved earlier."
    );
}

#[test]
fn multi_entry_note_prefixes_each_reason_with_its_finding() {
    let entries = vec![
        entry("pipe through shell", SCOPE_SESSION, None),
        entry("env exfil upload", SCOPE_PERMANENT, None),
    ];
    assert_eq!(
        preapproval_note(&entries).expect("note"),
        "Command was flagged (pipe through shell; env exfil upload) and auto-approved by \
         pipe through shell: an approval the user gave earlier in this session; \
         env exfil upload: an 'always' approval the user saved earlier."
    );
}

#[test]
fn duplicate_reasons_collapse_keeping_first_seen_order() {
    let entries = vec![
        entry("same finding", SCOPE_SESSION, None),
        entry("same finding", SCOPE_SESSION, None),
    ];
    assert_eq!(
        preapproval_note(&entries).expect("note"),
        "Command was flagged (same finding; same finding) and auto-approved by \
         same finding: an approval the user gave earlier in this session."
    );
}

#[test]
fn scope_phrases_match_upstream_table() {
    assert_eq!(
        scope_phrase(SCOPE_ALLOWLIST, "chmod 777 build*").expect("phrase"),
        "the command_allowlist entry `chmod 777 build*` in config.yaml"
    );
    assert_eq!(
        scope_phrase(SCOPE_PERMANENT, "").expect("phrase"),
        "an 'always' approval the user saved earlier"
    );
    assert_eq!(
        scope_phrase(SCOPE_SESSION, "").expect("phrase"),
        "an approval the user gave earlier in this session"
    );
}

#[test]
fn unknown_scope_is_a_typed_error() {
    let entries = vec![entry("world/other-writable permissions", "bogus", None)];
    assert_eq!(
        preapproval_note(&entries).unwrap_err(),
        ProvenanceError::UnknownScope("bogus".to_string())
    );
    assert_eq!(
        scope_phrase("bogus", "").unwrap_err(),
        ProvenanceError::UnknownScope("bogus".to_string())
    );
    assert!(format!("{}", ProvenanceError::UnknownScope("bogus".to_string()))
        .contains("bogus"));
}

#[test]
fn provenance_error_is_a_std_error() {
    fn assert_std_error<E: std::error::Error>(_: &E) {}
    assert_std_error(&ProvenanceError::UnknownScope("bogus".to_string()));
}
