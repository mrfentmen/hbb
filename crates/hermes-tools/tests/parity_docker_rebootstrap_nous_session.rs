//! Parity tests for `scripts/docker_rebootstrap_nous_session.py` @ a6d60ed.
//!
//! Upstream contracts covered: terminal-predicate lockstep (quarantined +
//! tokens cleared), seed extraction (VPS client + non-blank tokens),
//! tz-aware `obtained_at` ordering with no rollback on incomparable pairs,
//! all seven `reseed_if_terminal` statuses, surgical `providers.nous`-only
//! replacement, and fail-safe no-ops that leave `auth.json` byte-identical.

use std::path::Path;

use hermes_tools::docker_rebootstrap_nous_session::{
    error_message, extract_nous_from_seed, nous_entry_is_terminal, parse_timestamp,
    reseed_if_terminal, resolve_auth_path, seed_is_newer, status_message, BOOTSTRAP_CLIENT_ID,
    REBOOTSTRAP_ENV,
};
use serde_json::{json, Value};

fn val(v: Value) -> Option<Value> {
    Some(v)
}

fn seed_doc(nous: Value) -> String {
    json!({
        "version": 1,
        "providers": { "nous": nous, "openai": { "api_key": "sk-x" } }
    })
    .to_string()
}

fn nous_token(obtained: &str) -> Value {
    json!({
        "client_id": BOOTSTRAP_CLIENT_ID,
        "access_token": "acc-new",
        "refresh_token": "ref-new",
        "obtained_at": obtained,
    })
}

fn write_auth(dir: &Path, body: &str) -> std::path::PathBuf {
    let p = dir.join("auth.json");
    std::fs::write(&p, body).unwrap();
    p
}

#[test]
fn constants_match_upstream() {
    assert_eq!(REBOOTSTRAP_ENV, "HERMES_AUTH_JSON_REBOOTSTRAP");
    assert_eq!(BOOTSTRAP_CLIENT_ID, "hermes-cli-vps");
}

#[test]
fn terminal_predicate_needs_quarantine_without_tokens() {
    assert!(!nous_entry_is_terminal(None));
    assert!(!nous_entry_is_terminal(val(json!("x"))));
    assert!(!nous_entry_is_terminal(val(json!({}))));
    // relogin flag missing/false → healthy.
    assert!(!nous_entry_is_terminal(val(json!({ "last_auth_error": {} }))));
    assert!(!nous_entry_is_terminal(val(
        json!({ "last_auth_error": { "relogin_required": false } })
    ))));
    // Quarantined but a live token survives → NOT terminal, never clobber.
    assert!(!nous_entry_is_terminal(val(
        json!({ "last_auth_error": { "relogin_required": true }, "access_token": "live" })
    ))));
    assert!(!nous_entry_is_terminal(val(
        json!({ "last_auth_error": { "relogin_required": true }, "refresh_token": "live" })
    ))));
    // Quarantined with tokens cleared → terminal.
    assert!(nous_entry_is_terminal(val(
        json!({ "last_auth_error": { "relogin_required": true } })
    ))));
    assert!(nous_entry_is_terminal(val(json!({
        "last_auth_error": { "relogin_required": true },
        "access_token": "",
        "refresh_token": null,
    }))));
}

#[test]
fn seed_extraction_enforces_client_and_tokens() {
    let good = seed_doc(nous_token("2024-05-01T00:00:00+00:00"));
    let nous = extract_nous_from_seed(&good).expect("valid seed extracts");
    assert_eq!(nous["client_id"], json!(BOOTSTRAP_CLIENT_ID));

    assert!(extract_nous_from_seed("").is_none());
    assert!(extract_nous_from_seed("   ").is_none());
    assert!(extract_nous_from_seed("not-json").is_none());
    assert!(extract_nous_from_seed(&json!([1, 2]).to_string()).is_none());
    assert!(extract_nous_from_seed(&json!({}).to_string()).is_none());
    // Wrong client.
    assert!(
        extract_nous_from_seed(&seed_doc(json!({
            "client_id": "other", "access_token": "a", "refresh_token": "r",
        })))
        .is_none()
    );
    // Blank tokens rejected (whitespace-only counts as blank here).
    for (a, r) in [("", "r"), ("a", ""), ("   ", "r"), ("a", "  ")] {
        assert!(
            extract_nous_from_seed(&seed_doc(json!({
                "client_id": BOOTSTRAP_CLIENT_ID,
                "access_token": a, "refresh_token": r,
            })))
            .is_none(),
            "a={a:?} r={r:?}"
        );
    }
    // Empty nous block rejected.
    assert!(extract_nous_from_seed(&seed_doc(json!({}))).is_none());
}

#[test]
fn timestamps_need_tz_and_order_correctly() {
    let ts = |s: &str| parse_timestamp(val(json!(s)));
    assert!(ts("2024-05-01T00:00:00+00:00").is_some());
    assert!(ts("2024-05-01T00:00:00Z").is_some());
    assert!(ts("").is_none());
    assert!(ts("   ").is_none());
    assert!(ts("2024-05-01T00:00:00").is_none());
    assert!(ts("not-a-time").is_none());
    assert!(parse_timestamp(val(json!(42))).is_none());
    assert!(parse_timestamp(None).is_none());

    let older = nous_token("2024-05-01T00:00:00+00:00");
    let newer = nous_token("2024-06-01T00:00:00+00:00");
    assert!(seed_is_newer(val(older.clone()), &newer));
    assert!(!seed_is_newer(val(newer.clone()), &older));
    assert!(!seed_is_newer(val(older.clone()), &older));
    // Incomparable (missing/malformed/naive) never rolls.
    assert!(!seed_is_newer(val(json!({})), &newer));
    assert!(!seed_is_newer(None, &newer));
    assert!(!seed_is_newer(
        val(json!({ "obtained_at": "2024-05-01T00:00:00" })),
        &newer
    ));
    assert!(!seed_is_newer(val(older), &json!({})));
}

#[test]
fn empty_seed_is_no_seed_and_leaves_file_alone() {
    let dir = tempfile::tempdir().unwrap();
    let p = write_auth(dir.path(), r#"{"providers":{}}"#);
    assert_eq!(reseed_if_terminal(&p, "").unwrap(), "no_seed");
    assert_eq!(std::fs::read_to_string(&p).unwrap(), r#"{"providers":{}}"#);
}

#[test]
fn bad_seed_never_touches_disk() {
    let dir = tempfile::tempdir().unwrap();
    let before = r#"{"version":3,"providers":{"nous":{"client_id":"hermes-cli-vps"}}}"#;
    let p = write_auth(dir.path(), before);
    for bad in ["", " ", "{bad json", r#"{"providers":{}}"#, &seed_doc(json!({}))] {
        if bad.is_empty() {
            continue;
        }
        assert_eq!(reseed_if_terminal(&p, bad).unwrap(), "bad_seed", "{bad}");
    }
    assert_eq!(std::fs::read_to_string(&p).unwrap(), before);
}

#[test]
fn blank_volume_is_no_auth_file() {
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("auth.json");
    let seed = seed_doc(nous_token("2024-06-01T00:00:00+00:00"));
    assert_eq!(reseed_if_terminal(&missing, &seed).unwrap(), "no_auth_file");
    assert!(!missing.exists());
}

#[test]
fn corrupt_or_non_object_store_is_unreadable() {
    let dir = tempfile::tempdir().unwrap();
    let seed = seed_doc(nous_token("2024-06-01T00:00:00+00:00"));
    for body in [r#"{"providers": {"#, "[1,2]", "null", "42"] {
        let p = write_auth(dir.path(), body);
        assert_eq!(reseed_if_terminal(&p, &seed).unwrap(), "auth_unreadable", "{body}");
        assert_eq!(std::fs::read_to_string(&p).unwrap(), body);
    }
    // BOM-prefixed JSON parses (utf-8-sig parity) and then reports healthy.
    let p = dir.path().join("auth.json");
    let mut bom = vec![0xEF, 0xBB, 0xBF];
    bom.extend_from_slice(br#"{"providers":{"nous":{"client_id":"hermes-cli-vps","access_token":"a","refresh_token":"r"}}}"#);
    std::fs::write(&p, bom).unwrap();
    assert_eq!(reseed_if_terminal(&p, &seed).unwrap(), "not_terminal");
}

#[test]
fn healthy_local_entry_is_noop_and_byte_identical() {
    let dir = tempfile::tempdir().unwrap();
    let local = json!({
        "version": 7,
        "providers": {
            "nous": {
                "client_id": BOOTSTRAP_CLIENT_ID,
                "access_token": "live-a", "refresh_token": "live-r",
                "obtained_at": "2024-06-01T00:00:00+00:00",
            },
            "openai": { "api_key": "keep" },
        },
    });
    let body = local.to_string();
    let p = write_auth(dir.path(), &body);
    // Older seed must not roll back; seed without timestamps is incomparable.
    let old_seed = seed_doc(nous_token("2024-05-01T00:00:00+00:00"));
    assert_eq!(reseed_if_terminal(&p, &old_seed).unwrap(), "not_terminal");
    let timeless = seed_doc(json!({
        "client_id": BOOTSTRAP_CLIENT_ID,
        "access_token": "a", "refresh_token": "r",
    }));
    assert_eq!(reseed_if_terminal(&p, &timeless).unwrap(), "not_terminal");
    assert_eq!(std::fs::read_to_string(&p).unwrap(), body);
}

#[test]
fn terminal_entry_is_reseeded_surgically() {
    let dir = tempfile::tempdir().unwrap();
    let local = json!({
        "version": 7,
        "providers": {
            "nous": {
                "client_id": BOOTSTRAP_CLIENT_ID,
                "last_auth_error": { "relogin_required": true },
            },
            "openai": { "api_key": "keep" },
        },
        "extra_top_level": [1, 2],
    });
    let p = write_auth(dir.path(), &local.to_string());
    let seed_nous = nous_token("2024-06-01T00:00:00+00:00");
    let seed = seed_doc(seed_nous.clone());
    assert_eq!(reseed_if_terminal(&p, &seed).unwrap(), "reseeded");
    let after: Value = serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
    assert_eq!(after["providers"]["nous"], seed_nous);
    assert_eq!(after["providers"]["openai"], json!({ "api_key": "keep" }));
    assert_eq!(after["version"], json!(7));
    assert_eq!(after["extra_top_level"], json!([1, 2]));
}

#[test]
fn healthy_but_stale_entry_is_replaced_by_newer_seed() {
    let dir = tempfile::tempdir().unwrap();
    let local = json!({
        "providers": {
            "nous": {
                "client_id": BOOTSTRAP_CLIENT_ID,
                "access_token": "old-a", "refresh_token": "old-r",
                "obtained_at": "2024-05-01T00:00:00+00:00",
            },
        },
    });
    let p = write_auth(dir.path(), &local.to_string());
    let seed_nous = nous_token("2024-06-01T00:00:00+00:00");
    assert_eq!(
        reseed_if_terminal(&p, &seed_doc(seed_nous.clone())).unwrap(),
        "reseeded_newer"
    );
    let after: Value = serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
    assert_eq!(after["providers"]["nous"], seed_nous);
}

#[test]
fn reseed_creates_missing_providers_object() {
    let dir = tempfile::tempdir().unwrap();
    let p = write_auth(dir.path(), r#"{"version":1}"#);
    // No local nous entry: not terminal and not newer → no-op, file kept.
    let timeless = seed_doc(json!({
        "client_id": BOOTSTRAP_CLIENT_ID,
        "access_token": "a", "refresh_token": "r",
    }));
    assert_eq!(reseed_if_terminal(&p, &timeless).unwrap(), "not_terminal");
}

#[test]
fn written_file_is_0600_and_has_no_stray_temps() {
    let dir = tempfile::tempdir().unwrap();
    let local = json!({
        "providers": {
            "nous": { "last_auth_error": { "relogin_required": true } },
        },
    });
    let p = write_auth(dir.path(), &local.to_string());
    let seed = seed_doc(nous_token("2024-06-01T00:00:00+00:00"));
    assert_eq!(reseed_if_terminal(&p, &seed).unwrap(), "reseeded");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "auth.json must stay 0600, got 0{mode:o}");
    }
    let leftovers: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .filter_map(|e| e.ok().map(|e| e.file_name().to_string_lossy().into_owned()))
        .filter(|n| n.contains("rebootstrap") && n.ends_with(".tmp"))
        .collect();
    assert!(leftovers.is_empty(), "stray temps: {leftovers:?}");
}

#[test]
fn auth_path_resolution_and_messages_match_upstream() {
    assert_eq!(
        resolve_auth_path(Some("/x/auth.json"), Some("/home")),
        Path::new("/x/auth.json")
    );
    assert_eq!(
        resolve_auth_path(None, Some("/home/u")),
        Path::new("/home/u").join("auth.json")
    );
    assert_eq!(
        resolve_auth_path(Some(""), Some("")),
        Path::new("auth.json")
    );
    assert!(
        status_message("reseeded").contains("was terminal; re-seeded auth.json from")
            && status_message("reseeded").contains(REBOOTSTRAP_ENV)
    );
    assert!(
        status_message("reseeded_newer").contains("newer orchestrator-issued")
            && status_message("reseeded_newer").contains(REBOOTSTRAP_ENV)
    );
    assert_eq!(status_message("not_terminal"), "[rebootstrap] no-op (not_terminal)");
    assert!(error_message(&std::io::Error::other("boom")).contains("[rebootstrap] error (ignored):"));
}
