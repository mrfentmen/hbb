//! Parity oracles for `optional-skills/security/unbroker/scripts/dossier.py` @ a6d60ed.
//!
//! Mirrors the upstream module's observable behavior: opaque ids, consent
//! gate, name/address/location vectors, contact selection, least-disclosure.
//! Checks deferred to CI — agent execution disabled (RULES §0.1).

use hermes_tools::unbroker_dossier;
use serde_json::{json, Value};
use std::path::Path;

fn dossier(identity: Value, consent: Value, prefs: Option<Value>) -> Value {
    // Value-only helper: the backing tempdir is dropped on return; callers
    // that reload from disk use an explicit dir instead.
    let dir = tempfile::tempdir().unwrap();
    unbroker_dossier::create_at(dir.path(), identity, consent, "US", prefs).unwrap()
}

fn sample_identity() -> Value {
    json!({
        "full_name": "Jane Marie Doe",
        "also_known_as": ["Jane Doe", "JANE MARIE DOE", "Janey"],
        "current_address": {"line1": "1 Main St", "city": "Springfield", "state": "IL", "postal": "62701"},
        "prior_addresses": [
            {"line1": "2 Oak Ave", "city": "Springfield", "state": "IL", "postal": "62702"},
            {"line1": "3 Pine Rd", "city": "Chicago", "state": "IL", "postal": "60601", "kind": "prior"},
            {"line1": "9 Elm St", "city": "Springfield", "state": "IL", "postal": "62703"},
        ],
        "emails": ["jane@example.com", "jane2@example.com"],
        "phones": ["+13175550100", "+13175550101"],
        "date_of_birth": "1980-05-01",
    })
}

fn authorized_consent() -> Value {
    json!({"authorized": true, "method": "self"})
}

#[test]
fn now_is_utc_zulu() {
    let n = unbroker_dossier::now();
    assert!(n.ends_with('Z'), "{n}");
    assert_eq!(n.len(), 20, "{n}");
}

#[test]
fn new_subject_id_is_opaque_and_unique() {
    let a = unbroker_dossier::new_subject_id("Jane Doe");
    let b = unbroker_dossier::new_subject_id("Jane Doe");
    assert!(a.starts_with("sub_"));
    assert_eq!(a.len(), 14);
    assert!(a["sub_".len()..].chars().all(|c| c.is_ascii_hexdigit()));
    assert_ne!(a, b);
    // Derives nothing from the name: different names can collide in shape only.
    let c = unbroker_dossier::new_subject_id("someone else entirely");
    assert!(c.starts_with("sub_"));
}

#[test]
fn create_defaults_and_roundtrip() {
    let dir = tempfile::tempdir().unwrap();
    let d = unbroker_dossier::create_at(
        dir.path(),
        sample_identity(),
        authorized_consent(),
        "US",
        None,
    )
    .unwrap();
    assert!(d["subject_id"].as_str().unwrap().starts_with("sub_"));
    assert_eq!(d["residency_jurisdiction"], json!("US"));
    assert_eq!(
        d["preferences"],
        json!({"email_mode": "draft_only", "rescan_interval_days": 120})
    );
    assert!(d["created_at"].as_str().unwrap().ends_with('Z'));
    let id = d["subject_id"].as_str().unwrap().to_string();
    let loaded = unbroker_dossier::load_at(dir.path(), &id).unwrap();
    assert_eq!(loaded, d);
    assert!(unbroker_dossier::load_at(dir.path(), "sub_deadbeef00").is_none());
}

#[test]
fn save_returns_dossier_path() {
    let dir = tempfile::tempdir().unwrap();
    let d = unbroker_dossier::create_at(
        dir.path(),
        sample_identity(),
        authorized_consent(),
        "US",
        None,
    )
    .unwrap();
    let id = d["subject_id"].as_str().unwrap();
    let p = unbroker_dossier::save_at(dir.path(), &d).unwrap();
    assert_eq!(
        p,
        dir.path().join("subjects").join(id).join("dossier.json")
    );
    assert!(p.is_file());
}

#[test]
fn consent_gate_accepts_only_valid_methods() {
    let base = sample_identity();
    for method in ["self", "written_authorization", "poa"] {
        let d = dossier(base.clone(), json!({"authorized": true, "method": method}), None);
        assert!(unbroker_dossier::is_authorized(&d), "{method}");
        assert!(unbroker_dossier::require_authorized(&d).is_ok());
    }
    for consent in [
        json!({"authorized": false, "method": "self"}),
        json!({"authorized": true, "method": "verbal"}),
        json!({"authorized": true}),
        json!({}),
    ] {
        let d = dossier(base.clone(), consent, None);
        assert!(!unbroker_dossier::is_authorized(&d));
        let err = unbroker_dossier::require_authorized(&d).unwrap_err();
        assert!(err.to_string().contains("no recorded authorization"));
        assert!(err
            .to_string()
            .contains(d["subject_id"].as_str().unwrap()));
    }
}

#[test]
fn all_names_dedupes_case_insensitively_in_order() {
    let d = dossier(sample_identity(), authorized_consent(), None);
    assert_eq!(
        unbroker_dossier::all_names(&d),
        vec!["Jane Marie Doe", "Jane Doe", "Janey"]
    );
}

#[test]
fn all_addresses_tags_kind() {
    let d = dossier(sample_identity(), authorized_consent(), None);
    let addrs = unbroker_dossier::all_addresses(&d);
    assert_eq!(addrs.len(), 4);
    assert_eq!(addrs[0]["kind"], json!("current"));
    assert_eq!(addrs[1]["kind"], json!("prior"));
    assert_eq!(addrs[0]["city"], json!("Springfield"));
}

#[test]
fn all_locations_distinct_city_state() {
    let d = dossier(sample_identity(), authorized_consent(), None);
    // Springfield/IL once despite 3 addresses; Chicago/IL once.
    assert_eq!(
        unbroker_dossier::all_locations(&d),
        vec![
            json!({"city": "Springfield", "state": "IL"}),
            json!({"city": "Chicago", "state": "IL"}),
        ]
    );
}

#[test]
fn contact_email_designated_else_first() {
    let mut ident = sample_identity();
    let d = dossier(ident.clone(), authorized_consent(), None);
    assert_eq!(
        unbroker_dossier::contact_email(&d).as_deref(),
        Some("jane@example.com")
    );
    let prefs = json!({"contact_email_for_optouts": "designated@example.com"});
    let d2 = dossier(ident.clone(), authorized_consent(), Some(prefs));
    assert_eq!(
        unbroker_dossier::contact_email(&d2).as_deref(),
        Some("designated@example.com")
    );
    ident.as_object_mut().unwrap().remove("emails");
    let d3 = dossier(ident, authorized_consent(), None);
    assert_eq!(unbroker_dossier::contact_email(&d3), None);
}

#[test]
fn focus_phone_only_when_designated() {
    let d = dossier(sample_identity(), authorized_consent(), None);
    assert_eq!(unbroker_dossier::focus_phone(&d), None);
    let d2 = dossier(
        sample_identity(),
        authorized_consent(),
        Some(json!({"focus_phone": "+13175559999"})),
    );
    assert_eq!(
        unbroker_dossier::focus_phone(&d2).as_deref(),
        Some("+13175559999")
    );
}

#[test]
fn select_disclosure_least_disclosure() {
    let d = dossier(sample_identity(), authorized_consent(), None);
    let out = unbroker_dossier::select_disclosure(
        &d,
        &[
            "full_name",
            "first_name",
            "contact_email",
            "street",
            "city",
            "state",
            "postal",
            "date_of_birth",
            "phone",
            "current_address",
            "ssn",
            "social_security_number",
            "passport",
            "drivers_license",
            "profile_url",
            "missing_key",
        ],
        None,
    );
    assert_eq!(out["full_name"], json!("Jane Marie Doe"));
    assert_eq!(out["first_name"], json!("Jane"));
    assert_eq!(out["contact_email"], json!("jane@example.com"));
    assert_eq!(out["street"], json!("1 Main St"));
    assert_eq!(out["phone"], json!("+13175550100"));
    assert_eq!(out["current_address"]["city"], json!("Springfield"));
    for k in [
        "ssn",
        "social_security_number",
        "passport",
        "drivers_license",
        "profile_url",
        "missing_key",
    ] {
        assert!(!out.contains_key(k), "{k}");
    }
}

#[test]
fn select_disclosure_override_email_and_focus_phone() {
    let d2 = dossier(
        sample_identity(),
        authorized_consent(),
        Some(json!({"focus_phone": "+13175559999"})),
    );
    let out = unbroker_dossier::select_disclosure(
        &d2,
        &["contact_email", "phone"],
        Some("override@example.com"),
    );
    assert_eq!(out["contact_email"], json!("override@example.com"));
    // Focus phone beats phones[0].
    assert_eq!(out["phone"], json!("+13175559999"));
}

#[test]
fn select_disclosure_skips_absent_values() {
    let mut ident = sample_identity();
    ident.as_object_mut().unwrap().remove("date_of_birth");
    ident.as_object_mut().unwrap().remove("phones");
    ident
        .as_object_mut()
        .unwrap()
        .insert("current_address".to_string(), json!({}));
    let d = dossier(ident, authorized_consent(), None);
    let out = unbroker_dossier::select_disclosure(
        &d,
        &["date_of_birth", "phone", "current_address", "street"],
        None,
    );
    assert!(!out.contains_key("date_of_birth"));
    assert!(!out.contains_key("phone"));
    assert!(!out.contains_key("current_address"));
    assert!(!out.contains_key("street"));
}

#[test]
fn dossier_path_nests_under_subjects() {
    let p = unbroker_dossier::dossier_path_at(Path::new("/data"), "sub_abc123def4");
    assert_eq!(
        p,
        Path::new("/data/subjects/sub_abc123def4/dossier.json")
    );
}
