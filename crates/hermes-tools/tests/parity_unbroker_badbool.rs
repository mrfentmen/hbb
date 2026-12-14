//! Parity oracles for `optional-skills/security/unbroker/scripts/badbool.py` @ `a6d60ed`.
//!
//! Mirrors upstream `tests/skills/test_unbroker_skill.py` BADBOOL section:
//! the `BADBOOL_FIXTURE` markdown plus
//! `test_badbool_parses_people_search_section_only`. The curated-merge half of
//! `test_badbool_merge_keeps_curated_and_adds_new` lives in the brokers DB
//! (curated records win); this module pins the half it owns — `refresh`
//! writes the auto-record snapshot the merge reads.

use hermes_tools::unbroker_badbool::{
    heading_flags, parse, priority, refresh, slug, BrokerFlags, DEFAULT_URL, MIN_EXPECTED,
    USER_AGENT,
};

const BADBOOL_FIXTURE: &str = r#"
## Search Engines
### Google
This is not a broker; ignore it.

## People Search Sites

### 💐 BeenVerified
Find your information and opt out of [people search](https://www.beenverified.com/app/optout/search).

### 💐 📞 MyLife
[Find your information](https://www.mylife.com), and then [opt out](https://www.mylife.com/privacyrequest).

### 🎫 PimEyes
To opt out, [upload an ID](https://pimeyes.com/en/opt-out-request-form).

## Special Circumstances
### Not A Broker
Ignore this section entirely.
"#;

#[test]
fn parses_people_search_section_only() {
    let recs = parse(BADBOOL_FIXTURE);
    let mut ids: Vec<&str> = recs.iter().map(|r| r.id.as_str()).collect();
    ids.sort_unstable();
    assert_eq!(ids, vec!["beenverified", "mylife", "pimeyes"]);
    let bv = recs.iter().find(|r| r.id == "beenverified").unwrap();
    assert_eq!(bv.priority, "crucial");
    assert!(bv
        .optout
        .url
        .as_deref()
        .unwrap_or_default()
        .contains("beenverified.com/app/optout"));
    assert_eq!(bv.source, "BADBOOL-auto");
    assert_eq!(bv.confidence, "auto");
}

#[test]
fn refresh_writes_snapshot_cache() {
    let tmp = tempfile::TempDir::new().expect("tmp dir");
    let cache = tmp.path().join("brokers_cache.json");
    let out = refresh(&cache, "https://example.invalid/badbool", Some(BADBOOL_FIXTURE))
        .expect("refresh");
    assert_eq!(out.parsed, 3);
    assert_eq!(out.cache_path, cache.to_string_lossy());
    assert_eq!(out.source_url, "https://example.invalid/badbool");
    assert!(out.warning.is_some(), "3 < MIN_EXPECTED must warn");
    let text = std::fs::read_to_string(&cache).expect("cache written");
    assert!(text.ends_with('\n'));
    let value: serde_json::Value = serde_json::from_str(&text).expect("valid json");
    let ids: Vec<&str> = value
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["id"].as_str().unwrap())
        .collect();
    assert!(ids.contains(&"beenverified"));
    assert!(ids.contains(&"mylife"));
    assert!(ids.contains(&"pimeyes"));
    // Auto-record contract the curated merge relies on.
    for r in value.as_array().unwrap() {
        assert_eq!(r["source"], "BADBOOL-auto");
        assert_eq!(r["confidence"], "auto");
        assert_eq!(r["category"], "people_search");
        assert!(r["last_verified"].is_null());
        assert_eq!(r["optout"]["est_processing_days"], 14);
    }
}

#[test]
fn refresh_no_warning_at_expected_volume() {
    let mut md = String::from("## People Search Sites\n");
    for i in 0..MIN_EXPECTED {
        md.push_str(&format!(
            "### Broker{i}\n[site](https://broker{i}.example/optout) and [find](https://broker{i}.example/search).\n"
        ));
    }
    let tmp = tempfile::TempDir::new().expect("tmp dir");
    let cache = tmp.path().join("cache.json");
    let out = refresh(&cache, "https://example.invalid/u", Some(&md)).expect("refresh");
    assert_eq!(out.parsed, MIN_EXPECTED);
    assert!(out.warning.is_none());
}

#[test]
fn mylife_phone_and_pimeyes_gov_id() {
    let recs = parse(BADBOOL_FIXTURE);
    let mylife = recs.iter().find(|r| r.id == "mylife").unwrap();
    assert_eq!(mylife.optout.method, "phone");
    assert!(mylife.optout.url.as_deref().unwrap().contains("privacyrequest"));
    assert!(mylife.search.url.as_deref().unwrap().contains("mylife.com"));
    assert!(mylife.optout.requires.phone_voice);
    let pimeyes = recs.iter().find(|r| r.id == "pimeyes").unwrap();
    assert!(pimeyes.optout.requires.gov_id);
    assert_eq!(pimeyes.optout.method, "web_form");
}

#[test]
fn slug_strips_display_suffixes() {
    assert_eq!(slug("FastPeopleSearch.com"), "fastpeoplesearch");
    assert_eq!(slug("Example.ORG"), "example");
    assert_eq!(slug("Site.info "), "site");
    assert_eq!(slug("Keep.net"), "keepnet");
    assert_eq!(slug("BeenVerified"), "beenverified");
}

#[test]
fn heading_flags_decode_and_clean() {
    let (name, flags) = heading_flags("💐 📞 MyLife️");
    assert_eq!(name, "MyLife");
    assert!(flags.crucial && flags.phone);
    assert!(!flags.high && !flags.gov_id && !flags.payment);
    let (plain, none) = heading_flags("Plain Broker");
    assert_eq!(plain, "Plain Broker");
    assert_eq!(
        none,
        BrokerFlags {
            crucial: false,
            high: false,
            gov_id: false,
            phone: false,
            payment: false,
        }
    );
}

#[test]
fn priority_buckets() {
    let crucial = BrokerFlags {
        crucial: true,
        high: true,
        gov_id: false,
        phone: false,
        payment: false,
    };
    assert_eq!(priority(&crucial), "crucial");
    let high = BrokerFlags {
        crucial: false,
        high: true,
        gov_id: false,
        phone: false,
        payment: false,
    };
    assert_eq!(priority(&high), "high");
    let standard = BrokerFlags {
        crucial: false,
        high: false,
        gov_id: false,
        phone: false,
        payment: false,
    };
    assert_eq!(priority(&standard), "standard");
}

#[test]
fn method_selection_email_and_manual() {
    let flags = BrokerFlags {
        crucial: false,
        high: false,
        gov_id: false,
        phone: false,
        payment: false,
    };
    let email_only = parse("## People Search Sites\n### MailOnly\nWrite to [us](mailto:privacy@example.com).\n");
    assert_eq!(email_only[0].optout.method, "email");
    assert_eq!(
        email_only[0].optout.email.as_deref(),
        Some("privacy@example.com")
    );
    let _ = flags;
    let manual = parse("## People Search Sites\n### ManualOnly\nNo links here.\n");
    assert_eq!(manual[0].optout.method, "manual");
    assert!(manual[0].optout.url.is_none());
    assert!(manual[0].search.url.is_none());
}

#[test]
fn ignores_sections_outside_people_search() {
    assert!(parse("## Search Engines\n### Google\n[opt out](https://x.example/optout).\n").is_empty());
    assert!(parse("").is_empty());
    // Symbol-only heading yields no name and is skipped.
    assert!(parse("## People Search Sites\n### 💐\nBody.\n").is_empty());
}

#[test]
fn constants_match_upstream() {
    assert_eq!(
        DEFAULT_URL,
        "https://raw.githubusercontent.com/yaelwrites/Big-Ass-Data-Broker-Opt-Out-List/master/README.md"
    );
    assert_eq!(USER_AGENT, "Mozilla/5.0 (compatible; unbroker/1.0; data opt-out)");
    assert_eq!(MIN_EXPECTED, 20);
}

#[test]
fn notes_are_collapsed_and_capped() {
    let body = format!("line1\n  line2\tline3{}", "x".repeat(700));
    let md = format!("## People Search Sites\n### Capped\n{body}\n");
    let recs = parse(&md);
    assert!(recs[0].optout.notes.len() <= 600);
    assert!(!recs[0].optout.notes.contains('\n'));
    assert!(!recs[0].id.is_empty());
}
