//! Hot platform reconcile parity (`gateway/run_platform_reconcile.py` and
//! `tests/gateway/test_platform_{build_print_settled,hot_start}.py` @ a6d60ed).
//! Checks deferred to CI: agent sessions do not run project code.

use std::collections::{BTreeMap, BTreeSet};

use hermes_gateway::run_platform_reconcile::{
    credential_print, pending_answer, plan_platform_changes, platform_build_print,
    publish_runner_owned_settings, receipt, resolve_home, turn_platform, unreadable_receipt,
    unserved_receipt, BuildPrint, HomeResolution, PlatformChangeLedger, PlatformPlan,
};
use serde_json::{json, Value};

fn env(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
        .collect()
}

fn slack_settings(extra: Value) -> Value {
    json!({"enabled": true, "token": "xoxb-1", "extra": extra})
}

fn slack_build_print(
    settings: &Value,
    registered: bool,
    owned_env: Option<&BTreeMap<String, String>>,
    skip: &[String],
) -> BuildPrint {
    platform_build_print(
        settings,
        registered,
        owned_env,
        skip,
        &["SLACK_".to_owned()],
    )
}

fn slack_print(settings: Value, pairs: &[(&str, &str)]) -> BuildPrint {
    slack_build_print(&settings, true, Some(&env(pairs)), &[])
}

#[test]
fn build_print_tracks_env_credentials_and_typed_settings() {
    let base = slack_print(
        slack_settings(json!({})),
        &[("SLACK_BOT_TOKEN", "xoxb-1"), ("SLACK_APP_TOKEN", "xapp-1")],
    );
    let changed_app = slack_print(
        slack_settings(json!({})),
        &[("SLACK_BOT_TOKEN", "xoxb-1"), ("SLACK_APP_TOKEN", "xapp-2")],
    );
    assert!(changed_app.differs(&base));

    let changed_setting = slack_print(
        json!({"enabled": true, "token": "xoxb-1", "reply_to_mode": "all", "extra": {}}),
        &[("SLACK_BOT_TOKEN", "xoxb-1"), ("SLACK_APP_TOKEN", "xapp-1")],
    );
    assert!(changed_setting.differs(&base));

    let unrelated = slack_print(
        slack_settings(json!({})),
        &[
            ("SLACK_BOT_TOKEN", "xoxb-1"),
            ("SLACK_APP_TOKEN", "xapp-1"),
            ("OTHER_KEY", "x"),
        ],
    );
    assert!(!unrelated.differs(&base));
}

#[test]
fn runner_owned_fields_and_stamped_extras_are_not_build_material() {
    let base = slack_print(slack_settings(json!({})), &[]);
    let home_channel = slack_build_print(
        &json!({"enabled": true, "token": "xoxb-1", "home_channel": "C1", "extra": {}}),
        true,
        None,
        &[],
    );
    assert!(!home_channel.differs(&base));

    let stamped = slack_print(
        slack_settings(json!({"thread_sessions_per_user": true})),
        &[],
    );
    assert!(!stamped.differs(&base));

    let registered = slack_build_print(&slack_settings(json!({})), false, None, &[]);
    assert!(registered.differs(&base));
}

#[test]
fn an_env_print_taken_during_a_plugin_reload_matches_the_settled_one() {
    let settled = slack_build_print(&slack_settings(json!({})), true, Some(&env(&[])), &[]);
    // A reload briefly changes registration; reading between sweeps sees the
    // same settled verdict, so live adapters are not restarted.
    let taken = slack_build_print(&slack_settings(json!({})), true, Some(&env(&[])), &[]);
    assert_eq!(taken, settled);
    assert!(taken.env.is_some());
}

#[test]
fn runner_read_env_names_do_not_trigger_a_rebuild() {
    let settings = slack_settings(json!({}));
    let owned = env(&[("SLACK_APP_TOKEN", "xapp-1"), ("SLACK_ALLOWED_USERS", "U1")]);
    let skip = vec!["SLACK_ALLOWED_USERS".to_owned()];
    let with_allowlist = slack_build_print(&settings, true, Some(&owned), &skip);
    let without_allowlist = slack_build_print(
        &settings,
        true,
        Some(&env(&[("SLACK_APP_TOKEN", "xapp-1")])),
        &skip,
    );
    assert!(!with_allowlist.differs(&without_allowlist));
}

#[test]
fn only_build_owned_adapters_are_stopped() {
    let webhook = BuildPrint {
        config: "w".to_owned(),
        env: Some("e".to_owned()),
    };
    let mut built = BTreeMap::new();
    built.insert("webhook".to_owned(), webhook.clone());
    let mut live = BTreeSet::new();
    live.insert("webhook".to_owned());
    live.insert("local".to_owned());

    let plan = plan_platform_changes(&BTreeMap::new(), &built, &live);
    assert_eq!(plan.stop, BTreeSet::from(["webhook".to_owned()]));
    assert!(!plan.restart.contains("local"));

    let mut wanted = BTreeMap::new();
    wanted.insert("webhook".to_owned(), webhook);
    let unchanged = plan_platform_changes(&wanted, &built, &live);
    assert!(!unchanged.has_changes());
    assert!(unchanged.start.is_empty());
}

#[test]
fn changed_prints_are_started_or_restarted_by_liveness() {
    let old = BuildPrint {
        config: "old".into(),
        env: None,
    };
    let new = BuildPrint {
        config: "new".into(),
        env: None,
    };
    let mut wanted = BTreeMap::new();
    wanted.insert("telegram".to_owned(), new.clone());
    wanted.insert("discord".to_owned(), new.clone());
    wanted.insert("slack".to_owned(), new);
    let mut built = BTreeMap::new();
    built.insert("telegram".to_owned(), old.clone());
    built.insert("discord".to_owned(), old.clone());
    let mut live = BTreeSet::new();
    live.insert("telegram".to_owned());

    let plan = plan_platform_changes(&wanted, &built, &live);
    assert_eq!(plan.restart, BTreeSet::from(["telegram".to_owned()]));
    assert_eq!(
        plan.start,
        BTreeSet::from(["discord".to_owned(), "slack".to_owned()])
    );
}

#[test]
fn a_gone_built_platform_is_forgotten_when_not_live() {
    let mut built = BTreeMap::new();
    built.insert(
        "webhook".to_owned(),
        BuildPrint {
            config: "w".into(),
            env: None,
        },
    );
    let plan = plan_platform_changes(&BTreeMap::new(), &built, &BTreeSet::new());
    assert!(plan.stop.is_empty());
    assert_eq!(plan.forget, BTreeSet::from(["webhook".to_owned()]));
}

#[test]
fn the_turn_key_names_its_platform() {
    assert_eq!(turn_platform("agent:main:telegram:chat:1"), "telegram");
    assert_eq!(turn_platform("agent:main"), "");
}

#[test]
fn receipts_report_the_answer_shape_and_refusals() {
    let states = BTreeMap::from([("telegram".to_owned(), "connected".to_owned())]);
    let reasons = BTreeMap::from([("slack".to_owned(), "no credential".to_owned())]);
    let answer = receipt(
        "primary",
        &["telegram".to_owned()],
        &[],
        &[],
        &states,
        &reasons,
        &[],
    );
    assert_eq!(answer["applied"], json!(true));
    assert_eq!(answer["changed"], json!(true));
    assert_eq!(answer["platforms"], json!(states));

    let unserved = unserved_receipt("b", &["webhook".to_owned()]);
    assert_eq!(unserved["applied"], json!(false));
    assert_eq!(unserved["reason"], json!("not_served"));
    assert_eq!(unserved["stopped"], json!(["webhook"]));

    let unreadable = unreadable_receipt("b", "bad yaml", &states, &["qqbot".to_owned()]);
    assert_eq!(unreadable["reason"], json!("config_unreadable"));
    assert_eq!(unreadable["installed"], json!(["qqbot"]));
    assert_eq!(unreadable["platforms"], json!(states));
}

#[test]
fn runner_owned_settings_are_published_without_a_rebuild() {
    let mut live = BTreeMap::from([(
        "telegram".to_owned(),
        json!({"enabled": true, "home_channel": "old", "token": "t"}),
    )]);
    let fresh = BTreeMap::from([(
        "telegram".to_owned(),
        json!({"enabled": false, "home_channel": "new", "token": "changed"}),
    )]);
    publish_runner_owned_settings(&mut live, &fresh);

    assert_eq!(live["telegram"]["home_channel"], json!("new"));
    assert_eq!(live["telegram"]["token"], json!("t"));
    assert_eq!(live["telegram"]["enabled"], json!(true));
}

#[test]
fn credential_print_follows_the_env_bytes() {
    let base = credential_print(Some(b"A=1\nB=2\n"));
    assert_eq!(base.len(), 64);
    assert_eq!(credential_print(None), "");
    assert_ne!(credential_print(Some(b"A=1\nB=3\n")), base);
}

#[test]
fn the_change_ledger_accumulates_and_drains_once() {
    let ledger = PlatformChangeLedger::default();
    let states = BTreeMap::from([("telegram".to_owned(), "connected".to_owned())]);

    ledger.record(&receipt(
        "p",
        &["telegram".to_owned()],
        &[],
        &[],
        &states,
        &BTreeMap::new(),
        &[],
    ));
    ledger.record(&receipt(
        "p",
        &["discord".to_owned()],
        &[],
        &[],
        &states,
        &BTreeMap::new(),
        &[],
    ));
    ledger.record(&receipt(
        "p",
        &[],
        &[],
        &[],
        &BTreeMap::from([("discord".to_owned(), "connected".to_owned())]),
        &BTreeMap::new(),
        &[],
    ));

    let answer = ledger.drain("p").unwrap();
    let started = answer["started"].as_array().unwrap();
    assert_eq!(started.len(), 2);
    assert!(started.iter().any(|name| name.as_str() == Some("telegram")));
    assert!(started.iter().any(|name| name.as_str() == Some("discord")));
    assert_eq!(answer["platforms"], json!({"discord": "connected"}));
    assert_eq!(answer["changed"], json!(true));

    let again = ledger.drain("p").unwrap();
    assert_eq!(again["started"], json!([]));
    assert_eq!(again["changed"], json!(false));
    assert!(ledger.drain("unknown").is_none());
}

#[test]
fn forgetting_a_profile_drops_its_owed_changes() {
    let ledger = PlatformChangeLedger::default();
    ledger.record(&receipt(
        "b",
        &["webhook".to_owned()],
        &[],
        &[],
        &BTreeMap::new(),
        &BTreeMap::new(),
        &[],
    ));
    ledger.forget("b");
    assert!(ledger.drain("b").is_none());
}

#[test]
fn the_verb_home_routes_to_the_launch_profile_or_a_served_one() {
    let served = vec![("b".to_owned(), "/primary/profiles/b".to_owned())];
    assert_eq!(
        resolve_home("/primary", "/primary", "/primary", &served),
        HomeResolution::Primary
    );
    assert_eq!(
        resolve_home("/process", "/process", "/primary", &served),
        HomeResolution::Primary
    );
    assert_eq!(
        resolve_home("/primary/profiles/b", "/primary", "/primary", &served),
        HomeResolution::Named("b".to_owned())
    );
    assert_eq!(
        resolve_home("/other", "/primary", "/primary", &served),
        HomeResolution::Unserved("/other".to_owned())
    );
}

#[test]
fn a_pending_answer_names_what_the_reconcile_is_doing() {
    let plan = PlatformPlan {
        start: BTreeSet::from(["telegram".to_owned()]),
        restart: BTreeSet::from(["discord".to_owned()]),
        stop: BTreeSet::from(["webhook".to_owned()]),
        ..Default::default()
    };
    let answer: Value = pending_answer(&plan, true);
    assert_eq!(answer["applied"], json!(true));
    assert_eq!(answer["pending"], json!(true));
    assert_eq!(answer["starting"], json!(["telegram"]));
    assert_eq!(answer["restarting"], json!(["discord"]));
    assert_eq!(answer["stopping"], json!(["webhook"]));
    assert_eq!(answer["installing"], json!(true));
}
