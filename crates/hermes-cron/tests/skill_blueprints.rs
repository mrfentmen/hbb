//! Parity tests for `cron/skill_blueprints.py` @ a6d60ed.
//!
//! Upstream: `tests/cron/test_skill_blueprints.py`, `tests/cron/test_suggestions.py`
//! (`TestBlueprintBridge`), `tests/skills/test_live_dashboard_skill.py`,
//! `tests/agent/test_skill_utils.py::test_blueprints_split_frontmatter_bom`.
//! Executable check deferred to CI (RULES §0.1).

use std::cell::RefCell;

use hermes_cron::skill_blueprints::{
    blueprint_spec_for_installed, blueprint_to_job_spec, parse_blueprint,
    register_blueprint_suggestion, split_frontmatter, BlueprintError, BlueprintSpec,
    SuggestionDraft,
};
use serde_json::{json, Map, Value};

const BLUEPRINT_SKILL: &str = r#"---
name: morning-brief
description: Summarize unread email and calendar every morning.
version: 1.0.0
metadata:
  hermes:
    tags: [blueprint, email]
    blueprint:
      schedule: "0 8 * * *"
      deliver: telegram
      prompt: "Summarize my unread email and today's calendar."
---

# Morning Brief

Every morning, gather unread email and the day's calendar and send a digest.
"#;

const PLAIN_SKILL: &str = r#"---
name: not-a-blueprint
description: Just a regular skill.
metadata:
  hermes:
    tags: [misc]
---

# Not a blueprint
"#;

const MALFORMED_BLUEPRINT: &str = r#"---
name: broken
description: Blueprint with no schedule.
metadata:
  hermes:
    blueprint:
      deliver: origin
---

# Broken
"#;

const NO_NAME_BLUEPRINT: &str = r#"---
description: no frontmatter name
metadata:
  hermes:
    blueprint:
      schedule: "0 6 * * *"
---

body
"#;

fn full_spec() -> BlueprintSpec {
    parse_blueprint(BLUEPRINT_SKILL).unwrap().unwrap()
}

#[test]
fn parses_full_blueprint_and_keeps_raw_block() {
    let spec = full_spec();
    assert_eq!(spec.skill_name, "morning-brief");
    assert_eq!(spec.schedule, "0 8 * * *");
    assert_eq!(spec.deliver, "telegram");
    assert!(spec
        .prompt
        .as_deref()
        .unwrap_or("")
        .starts_with("Summarize"));
    assert_eq!(spec.raw.get("schedule"), Some(&json!("0 8 * * *")));
    assert!(!spec.no_agent);
}

#[test]
fn deliver_defaults_to_origin_when_missing_or_blank() {
    let skill = "---\nname: r\ndescription: d\nmetadata:\n  hermes:\n    blueprint:\n      schedule: \"every 1h\"\n---\n\nbody";
    assert_eq!(parse_blueprint(skill).unwrap().unwrap().deliver, "origin");

    let blank = "---\nname: r\nmetadata:\n  hermes:\n    blueprint:\n      schedule: \"every 1h\"\n      deliver: \"  \"\n---\nbody";
    assert_eq!(parse_blueprint(blank).unwrap().unwrap().deliver, "origin");
}

#[test]
fn non_blueprint_skill_and_missing_frontmatter_return_none() {
    assert!(parse_blueprint(PLAIN_SKILL).unwrap().is_none());
    assert!(parse_blueprint("# just markdown\n").unwrap().is_none());
    assert!(parse_blueprint("").unwrap().is_none());
}

#[test]
fn blueprint_block_without_schedule_is_a_blueprint_error() {
    let err = parse_blueprint(MALFORMED_BLUEPRINT).unwrap_err();
    assert_eq!(
        err,
        BlueprintError("blueprint.schedule is required and must be non-empty".to_owned())
    );
}

#[test]
fn non_mapping_blueprint_is_a_blueprint_error() {
    let skill = "---\nname: x\nmetadata:\n  hermes:\n    blueprint: \"oops\"\n---\nbody";
    let err = parse_blueprint(skill).unwrap_err();
    assert_eq!(
        err,
        BlueprintError("metadata.hermes.blueprint must be a mapping".to_owned())
    );
}

#[test]
fn enabled_toolsets_must_be_a_list_when_present() {
    let skill = "---\nname: x\nmetadata:\n  hermes:\n    blueprint:\n      schedule: \"0 9 * * *\"\n      enabled_toolsets: web\n---\nbody";
    let err = parse_blueprint(skill).unwrap_err();
    assert_eq!(
        err,
        BlueprintError("blueprint.enabled_toolsets must be a list when present".to_owned())
    );

    let list = "---\nname: x\nmetadata:\n  hermes:\n    blueprint:\n      schedule: \"0 9 * * *\"\n      enabled_toolsets: [web, files]\n---\nbody";
    assert_eq!(
        parse_blueprint(list).unwrap().unwrap().enabled_toolsets,
        Some(vec!["web".to_owned(), "files".to_owned()])
    );

    let empty = "---\nname: x\nmetadata:\n  hermes:\n    blueprint:\n      schedule: \"0 9 * * *\"\n      enabled_toolsets: []\n---\nbody";
    assert_eq!(
        parse_blueprint(empty).unwrap().unwrap().enabled_toolsets,
        None
    );
}

#[test]
fn scalar_coercion_matches_python_str_and_truthiness() {
    let skill = "---\nname: num\nmetadata:\n  hermes:\n    blueprint:\n      schedule: 30\n      no_agent: true\n      prompt: 0\n      model: \"  gpt-4o  \"\n      provider: openai\n      deliver: \" slack \"\n---\nbody";
    let spec = parse_blueprint(skill).unwrap().unwrap();
    assert_eq!(spec.schedule, "30");
    assert_eq!(spec.prompt.as_deref(), Some("0"));
    assert_eq!(spec.model.as_deref(), Some("gpt-4o"));
    assert_eq!(spec.provider.as_deref(), Some("openai"));
    assert_eq!(spec.deliver, "slack");
    assert!(spec.no_agent);
}

#[test]
fn bom_and_leading_whitespace_are_stripped_before_frontmatter() {
    let fm = split_frontmatter("\u{feff}---\nname: bp\n---\nbody").unwrap();
    assert_eq!(fm.get("name"), Some(&json!("bp")));

    const SKILL: &str = "\u{feff}\n---\nname: bp\nmetadata:\n  hermes:\n    blueprint:\n      schedule: \"0 9 * * *\"\n---\nbody";
    let spec = parse_blueprint(SKILL).unwrap().unwrap();
    assert_eq!(spec.skill_name, "bp");
}

#[test]
fn finds_and_parses_installed_blueprint() {
    let home = tempfile::tempdir().unwrap();
    let dir = home
        .path()
        .join("skills")
        .join("productivity")
        .join("morning-brief");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("SKILL.md"), BLUEPRINT_SKILL).unwrap();

    let spec = blueprint_spec_for_installed("morning-brief", &home.path().join("skills"))
        .unwrap()
        .unwrap();
    assert_eq!(spec.schedule, "0 8 * * *");
    assert_eq!(spec.skill_name, "morning-brief");
}

#[test]
fn installed_lookup_falls_back_to_directory_name_and_skips_plain_skills() {
    let home = tempfile::tempdir().unwrap();
    let skills = home.path().join("skills");

    let named = skills.join("weekly");
    std::fs::create_dir_all(&named).unwrap();
    std::fs::write(named.join("SKILL.md"), NO_NAME_BLUEPRINT).unwrap();
    let spec = blueprint_spec_for_installed("weekly", &skills)
        .unwrap()
        .unwrap();
    assert_eq!(spec.skill_name, "weekly");
    assert_eq!(spec.schedule, "0 6 * * *");

    let plain = skills.join("misc").join("not-a-blueprint");
    std::fs::create_dir_all(&plain).unwrap();
    std::fs::write(plain.join("SKILL.md"), PLAIN_SKILL).unwrap();
    assert!(blueprint_spec_for_installed("not-a-blueprint", &skills)
        .unwrap()
        .is_none());
    assert!(blueprint_spec_for_installed("missing", &skills)
        .unwrap()
        .is_none());
}

#[test]
fn installed_lookup_propagates_malformed_blueprint() {
    let home = tempfile::tempdir().unwrap();
    let dir = home.path().join("skills").join("broken");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("SKILL.md"), MALFORMED_BLUEPRINT).unwrap();
    let err = blueprint_spec_for_installed("broken", &home.path().join("skills")).unwrap_err();
    assert_eq!(
        err,
        BlueprintError("blueprint.schedule is required and must be non-empty".to_owned())
    );
}

#[test]
fn job_spec_shape_matches_create_job_kwargs() {
    let spec = full_spec();
    assert_eq!(
        Value::Object(blueprint_to_job_spec(&spec, None)),
        json!({
            "prompt": "Summarize my unread email and today's calendar.",
            "schedule": "0 8 * * *",
            "name": "blueprint:morning-brief",
            "deliver": "telegram",
            "skills": ["morning-brief"],
            "model": null,
            "provider": null,
            "enabled_toolsets": null,
            "no_agent": false,
        })
    );
    assert_eq!(
        blueprint_to_job_spec(&spec, Some("custom")).get("name"),
        Some(&json!("custom"))
    );
    assert_eq!(
        blueprint_to_job_spec(&spec, Some("")).get("name"),
        Some(&json!("blueprint:morning-brief"))
    );

    let unnamed = BlueprintSpec {
        schedule: "0 8 * * *".to_owned(),
        ..Default::default()
    };
    let job = blueprint_to_job_spec(&unnamed, None);
    assert_eq!(job.get("skills"), Some(&Value::Null));
    assert_eq!(job.get("name"), Some(&json!("blueprint:")));
}

#[test]
fn installed_blueprint_job_spec_is_directly_usable() {
    let spec = parse_blueprint(
        "---\nname: live-dashboard\nmetadata:\n  hermes:\n    blueprint:\n      schedule: \"0 9 * * 1\"\n      prompt: \"Refresh the [SILENT] dashboard without absolute install paths.\"\n---\nbody",
    )
    .unwrap()
    .unwrap();
    let job = blueprint_to_job_spec(&spec, None);
    assert_eq!(job.get("skills"), Some(&json!(["live-dashboard"])));
    assert_eq!(
        job["schedule"].as_str().unwrap().split_whitespace().count(),
        5
    );
    let prompt = job["prompt"].as_str().unwrap();
    assert!(prompt.contains("[SILENT]"));
    assert!(!prompt.contains("~/.hermes"));
}

#[test]
fn register_blueprint_suggestion_builds_the_exact_draft() {
    let spec = full_spec();
    let captured: RefCell<Option<SuggestionDraft>> = RefCell::new(None);
    let record = register_blueprint_suggestion(&spec, &|draft| {
        *captured.borrow_mut() = Some(draft.clone());
        let mut rec = Map::new();
        rec.insert("source".to_owned(), json!(draft.source));
        Some(rec)
    });

    let draft = captured.borrow().as_ref().unwrap().clone();
    assert_eq!(draft.title, "Schedule 'morning-brief'");
    assert_eq!(
        draft.description,
        "The 'morning-brief' blueprint runs on schedule 0 8 * * *, delivering to telegram."
    );
    assert_eq!(draft.source, "blueprint");
    assert_eq!(draft.job_spec, blueprint_to_job_spec(&spec, None));
    assert_eq!(draft.dedup_key, "blueprint:morning-brief:0 8 * * *");
    assert_eq!(record.unwrap().get("source"), Some(&json!("blueprint")));
}

#[test]
fn register_blueprint_suggestion_omits_origin_suffix_and_skips_unnamed() {
    let mut spec = full_spec();
    spec.deliver = "origin".to_owned();
    let captured: RefCell<Option<SuggestionDraft>> = RefCell::new(None);
    register_blueprint_suggestion(&spec, &|draft| {
        *captured.borrow_mut() = Some(draft);
        None
    });
    assert_eq!(
        captured.borrow().as_ref().unwrap().description,
        "The 'morning-brief' blueprint runs on schedule 0 8 * * *."
    );

    let unnamed = BlueprintSpec {
        schedule: "0 8 * * *".to_owned(),
        ..Default::default()
    };
    let called = RefCell::new(false);
    assert!(register_blueprint_suggestion(&unnamed, &|_draft| {
        *called.borrow_mut() = true;
        None
    })
    .is_none());
    assert!(!*called.borrow());
}
