//! Parity tests for `cron/blueprint_plugins.py` @ a6d60ed.
//!
//! Upstream: `tests/plugins/test_plugin_automation_blueprints.py`. The plugin
//! host and profile manager belong to other lanes, so catalog listing is
//! exercised through the resolver seam. Executable check deferred to CI
//! (RULES §0.1).

use hermes_cron::blueprint_plugins::{
    build_plugin_blueprint, plugin_blueprints, BlueprintInput, SlotInput,
};
use serde_json::{json, Map, Value};

fn input<'a>(schedule: &'a str, prompt: &'a str) -> BlueprintInput<'a> {
    BlueprintInput {
        title: "Team standup digest",
        description: "Weekday summary of what changed in a repo.",
        schedule_template: schedule,
        prompt_template: prompt,
        ..Default::default()
    }
}

fn map(fields: Value) -> Map<String, Value> {
    fields.as_object().unwrap().clone()
}

fn standup() -> BlueprintInput<'static> {
    BlueprintInput {
        slots: vec![
            SlotInput::Map(map(json!({
                "name": "repo", "type": "text", "label": "Which repo?",
                "default": "acme/app"
            }))),
            SlotInput::Map(map(json!({
                "name": "time", "type": "time", "label": "What time?",
                "default": "09:15"
            }))),
            SlotInput::Map(map(json!({
                "name": "deliver", "type": "enum", "label": "Where?",
                "default": "origin", "options": ["origin", "local"], "strict": false
            }))),
        ],
        tags: vec!["work".to_owned()],
        ..input(
            "{minute} {hour} * * 1-5",
            "Summarize yesterday's commits for {repo}.",
        )
    }
}

fn rejects(plugin: &str, key: &str, build: BlueprintInput<'_>, reason: &str) {
    let error = build_plugin_blueprint(plugin, key, build)
        .expect_err("malformed blueprint must be rejected")
        .to_string();
    assert!(error.contains(reason), "expected {reason:?} in {error:?}");
}

#[test]
fn valid_plugin_blueprint_is_namespaced_and_validated() {
    let blueprint = build_plugin_blueprint("teamtools", "standup", standup()).unwrap();
    assert_eq!(blueprint.key, "teamtools:standup");
    assert_eq!(blueprint.plugin, "teamtools");
    assert_eq!(blueprint.title, "Team standup digest");
    assert_eq!(blueprint.category, "general");
    assert_eq!(blueprint.deliver_default, "origin");
    assert_eq!(blueprint.tags, vec!["work".to_owned()]);
    assert_eq!(
        blueprint
            .slots
            .iter()
            .map(|slot| slot.name.as_str())
            .collect::<Vec<_>>(),
        vec!["repo", "time", "deliver"]
    );
    assert_eq!(blueprint.slots[2].options.len(), 2);
    assert!(!blueprint.slots[2].strict);
}

#[test]
fn plugin_cannot_shadow_builtin_and_bad_keys_are_rejected() {
    let blueprint = build_plugin_blueprint("teamtools", "morning-brief", standup()).unwrap();
    assert_eq!(
        blueprint.key, "teamtools:morning-brief",
        "namespace is mandatory"
    );
    assert_ne!(blueprint.key, "morning-brief");

    rejects("teamtools", "other:spoof", standup(), "invalid key");
    rejects("teamtools", "Morning", standup(), "invalid key");
    rejects("bad plugin", "standup", standup(), "cannot namespace");
}

#[test]
fn malformed_blueprints_fail_at_registration() {
    rejects(
        "teamtools",
        "bad",
        input("0 9 * * *", "hello {nobody}"),
        "nobody",
    );
    rejects(
        "teamtools",
        "bad",
        input("0 9 * * *", ""),
        "prompt_template",
    );
    rejects(
        "teamtools",
        "bad",
        input("not a schedule", "hi"),
        "schedule",
    );
    rejects(
        "teamtools",
        "bad",
        input("{minute} {hour} * * *", "hi"),
        "time",
    );

    let mut bad_type = input("0 9 * * *", "hi");
    bad_type.slots.push(SlotInput::Map(map(json!({
        "name": "x", "type": "colour", "label": "X"
    }))));
    rejects("teamtools", "bad", bad_type, "type");

    let mut bad_title = input("0 9 * * *", "hi");
    bad_title.title = "";
    rejects("teamtools", "bad", bad_title, "title");

    let mut unknown_field = input("0 9 * * *", "hi");
    unknown_field.slots.push(SlotInput::Map(map(json!({
        "name": "x", "type": "text", "label": "X", "bogus": 1
    }))));
    rejects("teamtools", "bad", unknown_field, "unknown slot field");

    let mut duplicate = input("0 9 * * *", "hi");
    duplicate.slots.push(SlotInput::Map(map(json!({
        "name": "x", "type": "text", "label": "X", "default": "1"
    }))));
    duplicate.slots.push(SlotInput::Map(map(json!({
        "name": "x", "type": "text", "label": "X", "default": "2"
    }))));
    rejects("teamtools", "bad", duplicate, "unique");

    let mut optional = input("0 9 * * *", "hello {x}");
    optional.slots.push(SlotInput::Map(map(json!({
        "name": "x", "type": "text", "label": "X", "optional": true
    }))));
    rejects("teamtools", "bad", optional, "optional");
}

#[test]
fn fixed_schedules_and_optional_defaults_pass() {
    let fixed = build_plugin_blueprint("teamtools", "fixed", input("0 9 * * *", "hi")).unwrap();
    assert!(fixed.slots.is_empty());

    let mut with_default = input("0 9 * * *", "hello {x}");
    with_default.slots.push(SlotInput::Map(map(json!({
        "name": "x", "type": "text", "label": "X", "default": "world"
    }))));
    assert!(build_plugin_blueprint("teamtools", "ok", with_default).is_ok());
}

#[test]
fn plugin_blueprints_resolve_per_call_and_fail_open() {
    let a = build_plugin_blueprint("teamtools", "standup", standup()).unwrap();
    let b = build_plugin_blueprint("otherteam", "standup", standup()).unwrap();

    let first = plugin_blueprints(|| Some(vec![a.clone()]));
    let other = plugin_blueprints(|| Some(vec![b.clone()]));
    let again = plugin_blueprints(|| Some(vec![a.clone()]));
    assert_eq!(first, vec![a.clone()]);
    assert_eq!(again, vec![a]);
    assert_eq!(other, vec![b]);

    let failed = plugin_blueprints(|| None);
    assert!(failed.is_empty());
}
