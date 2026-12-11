//! Parity oracles for `optional-skills/security/unbroker/scripts/vectors.py`
//! @ a6d60ed (53 LOC).
//! Upstream hermetic oracle: `.upstream-pin/a6d60ed/tests/skills/`
//! `test_unbroker_skill.py` (`test_all_names_and_locations_dedupe`,
//! `test_focus_phone_drives_disclosure_and_vectors`, `test_unsearchable_group`
//! `_and_fanout_skip_for_nameless_subject`). No live network; all fixtures
//! are inline JSON.

use hermes_tools::unbroker_vectors::{
    all_addresses, all_locations, all_names, search_vectors, supported_by, DEFAULT_SEARCH_BY,
};
use serde_json::{json, Value};

fn consenting() -> Value {
    json!({
        "subject_id": "sub_test01",
        "consent": {"authorized": true, "method": "self"},
        "identity": {
            "full_name": "Jane Q. Public",
            "emails": ["jane@example.com"],
            "phones": ["+1-415-555-0137"],
            "date_of_birth": "1987-04-12",
            "current_address": {"city": "Oakland", "state": "CA", "postal": "94601"}
        },
        "preferences": {"email_mode": "draft_only"}
    })
}

#[test]
fn supported_by_defaults_to_name() {
    assert_eq!(DEFAULT_SEARCH_BY, "name");
    assert_eq!(supported_by(&json!({})), vec!["name".to_string()]);
    assert_eq!(supported_by(&json!({"search": {}})), vec!["name".to_string()]);
    assert_eq!(
        supported_by(&json!({"search": {"by": []}})),
        vec!["name".to_string()]
    );
    assert_eq!(
        supported_by(&json!({"search": {"by": ["phone"]}})),
        vec!["phone".to_string()]
    );
}

#[test]
fn all_names_dedupe_case_insensitively_in_priority_order() {
    // test_unbroker_skill.py::test_all_names_and_locations_dedupe
    let mut d = consenting();
    d["identity"]["also_known_as"] = json!(["Jane Public", "Jane Q. Public"]);
    assert_eq!(all_names(&d), vec!["Jane Q. Public", "Jane Public"]);
}

#[test]
fn all_locations_current_first_deduped() {
    // test_unbroker_skill.py::test_all_names_and_locations_dedupe
    let mut d = consenting();
    d["identity"]["prior_addresses"] =
        json!([{"city": "Berkeley", "state": "CA"}, {"city": "Oakland", "state": "CA"}]);
    let cities: Vec<&str> = all_locations(&d)
        .iter()
        .map(|loc| loc.city.as_str())
        .collect();
    assert_eq!(cities, vec!["Oakland", "Berkeley"]);
}

#[test]
fn name_vectors_cross_every_name_with_every_location() {
    let mut d = consenting();
    d["identity"]["also_known_as"] = json!(["Jane Public"]);
    d["identity"]["prior_addresses"] = json!([{"city": "Berkeley", "state": "CA"}]);
    let broker = json!({"search": {"by": ["name"]}});
    let vectors = search_vectors(&d, &broker);
    // 2 names x 2 locations, current (Oakland) first.
    assert_eq!(vectors.len(), 4);
    assert!(vectors.iter().all(|v| v.by == "name"));
    let first = &vectors[0].query;
    assert_eq!(first["full_name"], json!("Jane Q. Public"));
    assert_eq!(first["city"], json!("Oakland"));
    assert_eq!(first["state"], json!("CA"));
    let pairs: Vec<(String, String)> = vectors
        .iter()
        .map(|v| {
            (
                v.query["full_name"].as_str().unwrap().to_string(),
                v.query["city"].as_str().unwrap().to_string(),
            )
        })
        .collect();
    assert!(pairs.contains(&("Jane Q. Public".to_string(), "Oakland".to_string())));
    assert!(pairs.contains(&("Jane Q. Public".to_string(), "Berkeley".to_string())));
    assert!(pairs.contains(&("Jane Public".to_string(), "Oakland".to_string())));
    assert!(pairs.contains(&("Jane Public".to_string(), "Berkeley".to_string())));
}

#[test]
fn name_vectors_without_locations_emit_name_only_queries() {
    let d = json!({"identity": {"full_name": "Jane Q. Public"}});
    let broker = json!({});
    let vectors = search_vectors(&d, &broker);
    assert_eq!(vectors.len(), 1);
    assert_eq!(vectors[0].by, "name");
    assert_eq!(vectors[0].query, json!({"full_name": "Jane Q. Public"}));
}

#[test]
fn phone_vectors_cover_every_number() {
    // test_unbroker_skill.py::test_focus_phone_drives_disclosure_and_vectors
    let mut d = consenting();
    d["identity"]["phones"] = json!(["+1-415-555-0137", "+1-510-555-0199"]);
    let vectors = search_vectors(&d, &json!({"search": {"by": ["phone"]}}));
    let phones: Vec<&str> = vectors
        .iter()
        .map(|v| v.query["phone"].as_str().unwrap())
        .collect();
    assert_eq!(phones, vec!["+1-415-555-0137", "+1-510-555-0199"]);
    assert!(vectors.iter().all(|v| v.by == "phone"));
}

#[test]
fn email_vectors_cover_every_address() {
    let mut d = consenting();
    d["identity"]["emails"] = json!(["jane@example.com", "jane.q@example.org"]);
    let vectors = search_vectors(&d, &json!({"search": {"by": ["email"]}}));
    assert_eq!(vectors.len(), 2);
    assert!(vectors.iter().all(|v| v.by == "email"));
    assert_eq!(vectors[0].query, json!({"email": "jane@example.com"}));
}

#[test]
fn address_vectors_require_line1() {
    let d = json!({"identity": {
        "current_address": {"city": "Oakland", "state": "CA"},
        "prior_addresses": [
            {"line1": "1 Main St", "city": "Berkeley", "state": "CA", "postal": "94701"}
        ]
    }});
    let vectors = search_vectors(&d, &json!({"search": {"by": ["address"]}}));
    // The lineless current address is skipped; only the prior emits.
    assert_eq!(vectors.len(), 1);
    assert_eq!(vectors[0].by, "address");
    assert_eq!(vectors[0].query["line1"], json!("1 Main St"));
    assert_eq!(vectors[0].query["city"], json!("Berkeley"));
    assert_eq!(vectors[0].query["state"], json!("CA"));
    assert_eq!(vectors[0].query["postal"], json!("94701"));
    // all_addresses still tags kinds for both entries.
    let kinds: Vec<&str> = all_addresses(&d).iter().map(|a| a.kind.as_str()).collect();
    assert_eq!(kinds, vec!["current", "prior"]);
}

#[test]
fn nameless_subject_yields_no_name_broker_vectors() {
    // test_unbroker_skill.py::test_unsearchable_group_and_fanout_skip_for_nameless_subject:
    // a name-only broker is unsearchable for a phone-led (nameless) subject.
    let d = json!({"identity": {"phones": ["+1-415-555-0137"]}});
    assert!(all_names(&d).is_empty());
    let namesite = search_vectors(&d, &json!({"search": {"by": ["name"]}}));
    assert!(namesite.is_empty());
    let phonesite = search_vectors(&d, &json!({"search": {"by": ["phone"]}}));
    assert_eq!(phonesite.len(), 1);
}

#[test]
fn full_channel_broker_lists_name_phone_email_address_vectors() {
    let mut d = consenting();
    d["identity"]["current_address"]["line1"] = json!("500 12th St");
    let broker = json!({"search": {"by": ["name", "phone", "email", "address"]}});
    let vectors = search_vectors(&d, &broker);
    // 1 name x 1 location + 1 phone + 1 email + 1 address.
    assert_eq!(vectors.len(), 4);
    let by: Vec<&str> = vectors.iter().map(|v| v.by.as_str()).collect();
    assert_eq!(by, vec!["name", "phone", "email", "address"]);
}
