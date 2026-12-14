//! Parity oracles for
//! `optional-skills/security/unbroker/scripts/legal.py` @ a6d60ed.
//! Upstream coverage is
//! `tests/skills/test_unbroker_skill.py::test_render_optout_email_includes_listing_and_name`
//! plus the template files under `templates/emails/`; every assertion here
//! traces to that file or to those templates.

use std::collections::BTreeMap;

use hermes_tools::legal::{
    join_identifiers, join_listings, render_file, render_optout_email, render_request,
    render_template, render_text, template_text, RequestFields, RequestKind,
    CCPA_AGENT_TEMPLATE, CCPA_DELETION_TEMPLATE, CCPA_INDIRECT_TEMPLATE, GDPR_ERASURE_TEMPLATE,
    GENERIC_OPTOUT_TEMPLATE,
};

fn fields() -> RequestFields {
    RequestFields {
        full_name: Some("Jane Q. Public".to_string()),
        contact_email: Some("jane@example.com".to_string()),
        listing_urls: vec!["https://www.spokeo.com/jane".to_string()],
        my_identifiers: Vec::new(),
        extra: BTreeMap::new(),
    }
}

fn map(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs.iter().map(|(k, v)| ((*k).to_string(), (*v).to_string())).collect()
}

#[test]
fn missing_fields_stay_literal() {
    // `_SafeDict.__missing__`: unknown placeholders are left untouched.
    let out = render_text("hello {name}, see {missing}", &map(&[("name", "Jane")]));
    assert_eq!(out, "hello Jane, see {missing}");
}

#[test]
fn brace_escapes_collapse() {
    assert_eq!(render_text("{{x}}", &BTreeMap::new()), "{x}");
    assert_eq!(
        render_text("{{name}} is {name}", &map(&[("name", "Jane")])),
        "{name} is Jane"
    );
}

#[test]
fn unterminated_placeholder_stays_literal() {
    assert_eq!(render_text("hi {name", &map(&[("name", "Jane")])), "hi {name");
}

#[test]
fn join_listings_one_per_line() {
    assert_eq!(join_listings(&["a".to_string(), "b".to_string()]), "a\nb");
    assert_eq!(join_listings(&[]), "");
    assert_eq!(join_listings(&["only".to_string()]), "only");
}

#[test]
fn join_identifiers_bullets_and_drops_empties() {
    // `_join_identifiers` filters falsy values.
    assert_eq!(
        join_identifiers(&["jane@example.com".to_string(), String::new()]),
        "  - jane@example.com"
    );
    assert_eq!(join_identifiers(&[]), "");
}

#[test]
fn optout_email_includes_listing_and_name() {
    // Mirrors upstream
    // test_render_optout_email_includes_listing_and_name.
    let out = render_optout_email(Some("Spokeo"), &fields());
    assert!(out.contains("Jane Q. Public"));
    assert!(out.contains("https://www.spokeo.com/jane"));
    assert!(out.contains("Spokeo"));
    assert!(out.contains("Opt-out and data removal request"));
}

#[test]
fn optout_defaults_match_upstream_placeholders() {
    // `broker.get("name", "the data broker")`, `"[your name]"`,
    // `"[your email]"` setdefaults.
    let out = render_optout_email(None, &RequestFields::default());
    assert!(out.contains("the data broker"));
    assert!(out.contains("[your name]"));
    assert!(out.contains("[your email]"));
    assert!(!out.contains("{broker_name}"));
    assert!(!out.contains("{full_name}"));
}

#[test]
fn each_kind_selects_its_template() {
    let f = fields();
    let generic = render_request("generic", Some("Spokeo"), &f);
    assert!(generic.contains("Opt-out and data removal request"));
    let ccpa = render_request("ccpa", Some("Spokeo"), &f);
    assert!(ccpa.contains("CCPA/CPRA request to delete and opt out"));
    assert!(ccpa.contains("1798.105"));
    let agent = render_request("ccpa_agent", Some("Spokeo"), &f);
    assert!(agent.contains("authorized agent"));
    assert!(agent.contains("Authorized agent for Jane Q. Public"));
    let indirect = render_request("ccpa_indirect", Some("Spokeo"), &f);
    assert!(indirect.contains("third-party listings"));
    let gdpr = render_request("gdpr", Some("Spokeo"), &f);
    assert!(gdpr.contains("GDPR Article 17"));
    assert!(gdpr.contains("Article 12(3)"));
}

#[test]
fn unknown_kind_falls_back_to_generic() {
    // Upstream `.get(kind, "emails/generic-optout.txt")`.
    let f = fields();
    assert_eq!(
        render_request("bogus", Some("Spokeo"), &f),
        render_request("generic", Some("Spokeo"), &f)
    );
    assert_eq!(RequestKind::parse("bogus"), RequestKind::Generic);
}

#[test]
fn indirect_request_lists_own_identifiers_as_bullets() {
    let mut f = fields();
    f.my_identifiers = vec![
        "jane@example.com".to_string(),
        String::new(),
        "Jane Q. Public".to_string(),
    ];
    let out = render_request("ccpa_indirect", Some("Spokeo"), &f);
    assert!(out.contains("  - jane@example.com\n  - Jane Q. Public"));
    assert!(!out.contains("{my_identifiers}"));
}

#[test]
fn template_lookup_rejects_unknown_names() {
    assert!(template_text(GENERIC_OPTOUT_TEMPLATE).is_some());
    assert!(template_text(CCPA_DELETION_TEMPLATE).is_some());
    assert!(template_text(CCPA_AGENT_TEMPLATE).is_some());
    assert!(template_text(CCPA_INDIRECT_TEMPLATE).is_some());
    assert!(template_text(GDPR_ERASURE_TEMPLATE).is_some());
    assert!(template_text("emails/nope.txt").is_none());
    assert!(render_template("emails/nope.txt", &BTreeMap::new()).is_none());
}

#[test]
fn render_file_reads_and_substitutes() {
    // Upstream `render`: read the file, then safe-substitute.
    let dir = std::env::temp_dir().join("hermes-legal-parity");
    std::fs::create_dir_all(&dir).expect("temp dir");
    std::fs::write(dir.join("note.txt"), "hi {name} {missing}").expect("fixture");
    let out = render_file(&dir, "note.txt", &map(&[("name", "Jane")])).expect("render");
    assert_eq!(out, "hi Jane {missing}");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn render_file_rejects_traversal_and_absolute_paths() {
    let out = render_file(std::path::Path::new("/tmp"), "../secret.txt", &BTreeMap::new());
    assert!(out.is_err());
    let out = render_file(std::path::Path::new("/tmp"), "/etc/hostname", &BTreeMap::new());
    assert!(out.is_err());
}
