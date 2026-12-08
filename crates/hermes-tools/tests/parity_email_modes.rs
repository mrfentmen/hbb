//! Parity oracles for `optional-skills/security/unbroker/scripts/email_modes.py`
//! @ a6d60ed (76 LOC).
//!
//! Upstream ships no direct unit test for this module; the observable
//! contract lives in the module itself plus its callers
//! (`emailer.link_from_messages`, `pdd.cmd_render_email` / `cmd_verify_link` /
//! `cmd_poll_verification`). Every assertion below mirrors a line in
//! `email_modes.py`. Template rendering (`legal.*`) and the default
//! `paths.data_dir()` are caller-supplied seams (see module docs); tests pin
//! the filename, write, and link-scoring behavior owned here.

use std::path::Path;

use hermes_tools::email_modes::{
    broker_domain, draft_filename, drafts_subdir, extract_verification_link, write_draft,
    BrokerUrls, VERIFY_HINTS,
};

fn broker(optout: Option<&str>, search: Option<&str>) -> BrokerUrls {
    BrokerUrls::new(optout, search)
}

// ── link extraction ─────────────────────────────────────────────────────

#[test]
fn empty_body_returns_none() {
    assert_eq!(extract_verification_link("", None), None);
    assert_eq!(extract_verification_link("", Some(&broker(None, None)))), None);
}

#[test]
fn body_without_links_returns_none() {
    assert_eq!(
        extract_verification_link("click here to opt out, no url", None),
        None
    );
}

#[test]
fn arbitrary_link_scores_zero_and_is_ignored() {
    // Anti-phishing: score 0 links are never returned.
    let body = "see https://example.com/news/today for details";
    assert_eq!(extract_verification_link(body, None), None);
    assert_eq!(
        extract_verification_link(
            body,
            Some(&broker(Some("https://other.example/optout"), None))
        ),
        None
    );
}

#[test]
fn hint_link_returned_without_broker() {
    let body = "unsubscribe here: https://example.com/unsubscribe?id=1";
    assert_eq!(
        extract_verification_link(body, None).as_deref(),
        Some("https://example.com/unsubscribe?id=1")
    );
}

#[test]
fn all_verify_hints_score() {
    // Every entry in _VERIFY_HINTS must trigger a return.
    for hint in VERIFY_HINTS {
        let body = format!("go https://example.com/{hint}/x now");
        assert!(
            extract_verification_link(&body, None).is_some(),
            "hint {hint} should score"
        );
    }
}

#[test]
fn domain_only_link_returned_via_boost() {
    // +3 domain boost alone clears the >0 bar even with no hint.
    let b = broker(Some("https://brokerexample.com/optout"), None);
    let body = "visit https://brokerexample.com/account/abc for info";
    assert_eq!(
        extract_verification_link(body, Some(&b)).as_deref(),
        Some("https://brokerexample.com/account/abc")
    );
}

#[test]
fn domain_plus_hint_beats_hint_only() {
    let b = broker(Some("https://brokerexample.com/optout"), None);
    let body = "a https://other.example/unsubscribe/x \
                b https://brokerexample.com/unsubscribe/y";
    assert_eq!(
        extract_verification_link(body, Some(&b)).as_deref(),
        Some("https://brokerexample.com/unsubscribe/y")
    );
}

#[test]
fn first_link_wins_ties() {
    // Strict `>` keeps the first max on equal scores.
    let body = "a https://a.example/unsubscribe/1 b https://b.example/unsubscribe/2";
    assert_eq!(
        extract_verification_link(body, None).as_deref(),
        Some("https://a.example/unsubscribe/1")
    );
}

#[test]
fn search_url_used_when_optout_missing() {
    let b = broker(None, Some("https://searchexample.com/listing/9"));
    assert_eq!(broker_domain(Some(&b)), "searchexample.com");
    let body = "see https://searchexample.com/profile/9 ok";
    assert_eq!(
        extract_verification_link(body, Some(&b)).as_deref(),
        Some("https://searchexample.com/profile/9")
    );
}

#[test]
fn optout_preferred_over_search() {
    let b = broker(
        Some("https://opt.example/start"),
        Some("https://search.example/start"),
    );
    assert_eq!(broker_domain(Some(&b)), "opt.example");
}

#[test]
fn www_prefix_stripped_from_domain() {
    let b = broker(Some("https://www.brokerexample.com/optout"), None);
    assert_eq!(broker_domain(Some(&b)), "brokerexample.com");
    let body = "confirm https://brokerexample.com/verify/x";
    assert_eq!(
        extract_verification_link(body, Some(&b)).as_deref(),
        Some("https://brokerexample.com/verify/x")
    );
}

#[test]
fn non_url_broker_gives_no_domain() {
    let b = broker(Some("not a url"), None);
    assert_eq!(broker_domain(Some(&b)), "");
    assert_eq!(broker_domain(None), "");
}

#[test]
fn regex_stops_before_close_paren_and_quote() {
    // Mirrors `[^\s"'<>)\]]+`: `)` and `"` terminate the match.
    let body = r#"click ("https://a.example/unsubscribe/x") now"#;
    assert_eq!(
        extract_verification_link(body, None).as_deref(),
        Some("https://a.example/unsubscribe/x")
    );
}

#[test]
fn case_insensitive_scheme_matches() {
    let body = "go HTTPS://a.example/UNSUBSCRIBE/x now";
    assert!(extract_verification_link(body, None).is_some());
}

// ── filenames ───────────────────────────────────────────────────────────

#[test]
fn generic_filename_has_no_suffix() {
    assert_eq!(draft_filename(Some("spokeo"), "generic"), "spokeo.txt");
}

#[test]
fn kind_suffix_does_not_overwrite_generic() {
    assert_eq!(
        draft_filename(Some("spokeo"), "ccpa"),
        "spokeo-ccpa.txt"
    );
    assert_eq!(
        draft_filename(Some("spokeo"), "ccpa_indirect"),
        "spokeo-ccpa_indirect.txt"
    );
    assert_eq!(draft_filename(Some("spokeo"), "gdpr"), "spokeo-gdpr.txt");
}

#[test]
fn missing_id_defaults_to_broker() {
    assert_eq!(draft_filename(None, "generic"), "broker.txt");
    assert_eq!(draft_filename(None, "gdpr"), "broker-gdpr.txt");
}

// ── file writing ────────────────────────────────────────────────────────

#[test]
fn write_draft_creates_dirs_and_roundtrips() {
    let dir = tempfile::tempdir().expect("tempdir");
    let nested = dir.path().join("sub").join("drafts");
    let fp = write_draft(&nested, "spokeo.txt", "hello broker").expect("write");
    assert_eq!(fp, nested.join("spokeo.txt"));
    assert_eq!(std::fs::read_to_string(&fp).expect("read"), "hello broker");
}

#[test]
fn drafts_subdir_appends_drafts() {
    assert_eq!(
        drafts_subdir(Path::new("/data/unbroker")),
        Path::new("/data/unbroker/drafts")
    );
}
