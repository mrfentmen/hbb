//! Parity tests for `cron/job_args.py` @ a6d60ed.
//!
//! Upstream: `tests/cron/test_job_args.py` (script-path validation),
//! `tests/cron/test_cron_origin_synthetic_thread.py` (thread horizon),
//! `tests/cron/test_cron_non_push_origin.py` (origin/no-delivery notices),
//! plus the pure argument-shaping helpers the cronjob tool imports.
//! Executable check deferred to CI (RULES §0.1).

use std::path::Path;

use chrono::{DateTime, Utc};
use hermes_cron::job_args::{
    apply_continuity, canonical_skills, clean_str_list, first_fire_within_thread_horizon,
    format_job, gateway_liveness_notice, local_delivery_notice, mode_guidance_notes,
    normalize_deliver_param, normalize_optional_job_value, origin_from_env, repeat_display,
    resolve_cron_context_deliver, split_monitor_arg, validate_context_from_refs,
    validate_cron_script_path, DeliveryTarget, DeliveryTargets, SessionEnv,
};
use serde_json::{json, Map, Value};

fn fixed_now() -> DateTime<Utc> {
    DateTime::parse_from_rfc3339("2026-06-01T12:00:00Z")
        .unwrap()
        .with_timezone(&Utc)
}

fn job(fields: Value) -> Map<String, Value> {
    fields.as_object().unwrap().clone()
}

#[test]
fn missing_script_file_is_rejected_at_creation_time() {
    let home = tempfile::tempdir().unwrap();
    let dir = home.path().join("scripts");
    let error = validate_cron_script_path(Some("does_not_exist.sh"), &dir).unwrap_err();
    assert!(error.to_lowercase().contains("not found"), "{error}");
}

#[test]
fn existing_script_file_passes() {
    let home = tempfile::tempdir().unwrap();
    let dir = home.path().join("scripts");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("real.sh"), "#!/bin/sh\necho hi\n").unwrap();
    assert!(validate_cron_script_path(Some("real.sh"), &dir).is_ok());
    assert!(validate_cron_script_path(None, &dir).is_ok());
    assert!(validate_cron_script_path(Some("  "), &dir).is_ok());
}

#[test]
fn missing_file_error_names_the_resolved_scripts_dir() {
    let home = tempfile::tempdir().unwrap();
    let dir = home.path().join("scripts");
    let error = validate_cron_script_path(Some("missing.py"), &dir).unwrap_err();
    assert!(error.contains(&dir.display().to_string()), "{error}");
}

#[test]
fn absolute_path_error_names_resolved_dir_not_global_literal() {
    let home = tempfile::tempdir().unwrap();
    let dir = home.path().join("scripts");
    let error = validate_cron_script_path(Some("/etc/passwd"), &dir).unwrap_err();
    assert!(error.contains(&dir.display().to_string()), "{error}");
    assert!(!error.contains("~/.hermes"), "{error}");
    let home_relative = validate_cron_script_path(Some("~/scripts/x.sh"), &dir).unwrap_err();
    assert!(home_relative.contains(&dir.display().to_string()));
}

#[test]
fn traversal_out_of_the_scripts_dir_is_refused() {
    let home = tempfile::tempdir().unwrap();
    let dir = home.path().join("scripts");
    std::fs::write(home.path().join("outside.sh"), "x").unwrap();
    let error = validate_cron_script_path(Some("../outside.sh"), &dir).unwrap_err();
    assert!(error.contains("escapes"), "{error}");
}

#[test]
fn monitor_source_argument_is_exclusive() {
    assert_eq!(
        split_monitor_arg(None, Some("old.sh"), Some("https://old")),
        (Some("old.sh".to_owned()), Some("https://old".to_owned()))
    );
    assert_eq!(
        split_monitor_arg(Some("  "), Some("old.sh"), Some("https://old")),
        (Some(String::new()), Some(String::new()))
    );
    assert_eq!(
        split_monitor_arg(Some(" http://localhost/x "), Some("old.sh"), None),
        (Some(String::new()), Some("http://localhost/x".to_owned()))
    );
    assert_eq!(
        split_monitor_arg(Some("check.py"), None, Some("https://old")),
        (Some("check.py".to_owned()), Some(String::new()))
    );
}

#[test]
fn skill_and_deliver_values_are_canonicalized() {
    let skills = json!([" alpha ", null, "beta", "alpha", " "]);
    assert_eq!(
        canonical_skills(Some("legacy"), Some(&skills)),
        vec!["alpha".to_owned(), "beta".to_owned()]
    );
    assert_eq!(
        canonical_skills(Some("legacy"), None),
        vec!["legacy".to_owned()]
    );
    assert_eq!(clean_str_list(Some(&json!(" a "))), vec!["a".to_owned()]);
    assert_eq!(
        normalize_deliver_param(Some(&json!(["telegram", " ", "slack"]))),
        Some("telegram,slack".to_owned())
    );
    assert_eq!(normalize_deliver_param(Some(&json!("  "))), None);
    assert_eq!(
        normalize_optional_job_value(Some(&json!(" https://x/// ")), true),
        Some("https://x".to_owned())
    );
}

#[test]
fn repeat_and_continuity_display_match_upstream() {
    let forever = job(json!({}));
    assert_eq!(repeat_display(&forever), "forever");
    let once = job(json!({"repeat": {"times": 1, "completed": 0}}));
    assert_eq!(repeat_display(&once), "once");
    let done = job(json!({"repeat": {"times": 1, "completed": 1}}));
    assert_eq!(repeat_display(&done), "1/1");
    let limited = job(json!({"repeat": {"times": 3, "completed": 2}}));
    assert_eq!(repeat_display(&limited), "2/3");
    let fresh = job(json!({"repeat": {"times": 3, "completed": 0}}));
    assert_eq!(repeat_display(&fresh), "3 times");

    assert_eq!(
        apply_continuity(Some(&json!(["job-a", "SELF"])), true),
        Some(vec!["job-a".to_owned(), "SELF".to_owned()])
    );
    assert_eq!(
        apply_continuity(Some(&json!(["SELF", "job-a"])), false),
        Some(vec!["job-a".to_owned()])
    );
    assert_eq!(
        apply_continuity(Some(&json!(["job-a"])), true),
        Some(vec!["job-a".to_owned(), "self".to_owned()])
    );
    assert_eq!(apply_continuity(None, false), None);
}

#[test]
fn context_reference_check_skips_self_only() {
    let refs = vec![" self ".to_owned(), "job-a".to_owned()];
    let error = validate_context_from_refs(&refs, &|id| id == "job-a");
    assert_eq!(error, None);
    let missing = validate_context_from_refs(&["gone".to_owned()], &|_| false);
    assert!(missing
        .unwrap()
        .contains("context_from job 'gone' not found"));
}

#[test]
fn mode_guidance_notes_fire_for_all_bot_chat_and_missing_thread() {
    let empty = job(json!({}));
    let notes = mode_guidance_notes(&empty, Some("all,bot-chat:other,telegram:123"));
    assert_eq!(notes.len(), 3);
    assert!(notes[0].contains("deliver='all'"));
    assert!(notes[1].contains("Bot Chat costs that bot an agent turn"));
    assert!(notes[2].contains("deliver target 'telegram:123'"));

    let threaded = mode_guidance_notes(&empty, Some("telegram:123:topic,telegram:#main"));
    assert!(threaded.is_empty());

    let monitor = job(json!({"monitor_url": "https://x", "no_agent": true}));
    let notes = mode_guidance_notes(&monitor, None);
    assert_eq!(notes.len(), 2);
    assert!(notes[0].starts_with("Monitor mode:"));
    assert!(notes[1].starts_with("no_agent mode:"));
}

#[test]
fn only_near_one_shots_keep_the_synthetic_slack_thread() {
    let near = json!({"kind": "once", "run_at": "2026-06-01T12:30:00Z"});
    let expired = json!({"kind": "once", "run_at": "2026-06-01T11:59:00Z"});
    let far = json!({"kind": "once", "run_at": "2026-06-01T18:00:00Z"});
    let recurring = json!({"kind": "interval", "minutes": 30});
    assert!(first_fire_within_thread_horizon(Some(&near), fixed_now()));
    assert!(!first_fire_within_thread_horizon(
        Some(&expired),
        fixed_now()
    ));
    assert!(!first_fire_within_thread_horizon(Some(&far), fixed_now()));
    assert!(!first_fire_within_thread_horizon(
        Some(&recurring),
        fixed_now()
    ));
    assert!(first_fire_within_thread_horizon(
        Some(&json!("2026-06-01T12:30:00Z")),
        fixed_now()
    ));
}

#[test]
fn origin_needs_a_push_capable_session_and_drops_synthetic_threads() {
    let mut session = SessionEnv {
        platform: Some("slack".to_owned()),
        chat_id: Some("C1".to_owned()),
        thread_id: Some("M1".to_owned()),
        message_id: Some("M1".to_owned()),
        scope_id: Some("T1".to_owned()),
        async_delivery_supported: true,
        ..SessionEnv::default()
    };
    let far = json!({"kind": "once", "run_at": "2026-06-02T12:00:00Z"});
    let origin = origin_from_env(&session, Some(&far), fixed_now()).unwrap();
    assert_eq!(origin["platform"], json!("slack"));
    assert_eq!(origin["chat_id"], json!("C1"));
    assert_eq!(origin["thread_id"], Value::Null);
    assert_eq!(origin["scope_id"], json!("T1"));

    let near = json!({"kind": "once", "run_at": "2026-06-01T12:30:00Z"});
    let origin = origin_from_env(&session, Some(&near), fixed_now()).unwrap();
    assert_eq!(origin["thread_id"], json!("M1"));

    session.async_delivery_supported = false;
    assert_eq!(origin_from_env(&session, Some(&near), fixed_now()), None);
    session.async_delivery_supported = true;
    session.chat_id = None;
    assert_eq!(origin_from_env(&session, Some(&near), fixed_now()), None);
}

#[test]
fn local_only_notice_explains_missing_delivery_channel() {
    let empty = job(json!({}));
    let session = SessionEnv {
        platform: Some("api_server".to_owned()),
        async_delivery_supported: false,
        ..SessionEnv::default()
    };
    let fallback = DeliveryTargets::Resolved(vec![DeliveryTarget {
        platform: "telegram".to_owned(),
        chat_id: "123".to_owned(),
        resolved_from_origin_fallback: true,
    }]);
    let notice = local_delivery_notice(&empty, None, fallback, &session).unwrap();
    assert!(notice.contains("telegram:123"), "{notice}");

    let real = DeliveryTargets::Resolved(vec![DeliveryTarget {
        platform: "slack".to_owned(),
        chat_id: "C1".to_owned(),
        resolved_from_origin_fallback: false,
    }]);
    assert_eq!(local_delivery_notice(&empty, None, real, &session), None);
    assert_eq!(
        local_delivery_notice(
            &empty,
            Some("local"),
            DeliveryTargets::Unavailable,
            &session
        ),
        None
    );
    let notice = local_delivery_notice(
        &empty,
        None,
        DeliveryTargets::Unavailable,
        &SessionEnv::default(),
    )
    .unwrap();
    assert!(notice.contains("local-only cron job"), "{notice}");
    let with_origin = job(json!({"origin": {"platform": "telegram"}}));
    assert_eq!(
        local_delivery_notice(
            &with_origin,
            None,
            DeliveryTargets::Unavailable,
            &SessionEnv::default()
        ),
        None
    );
}

#[test]
fn cron_created_jobs_resolve_origin_to_the_creating_run() {
    let session = SessionEnv {
        cron_session: true,
        cron_auto_platform: Some("telegram".to_owned()),
        cron_auto_chat_id: Some("42".to_owned()),
        cron_auto_thread_id: Some("topic".to_owned()),
        ..SessionEnv::default()
    };
    assert_eq!(
        resolve_cron_context_deliver(None, &session).as_deref(),
        Some("telegram:42:topic")
    );
    assert_eq!(
        resolve_cron_context_deliver(Some("origin,slack,origin"), &session).as_deref(),
        Some("telegram:42:topic,slack")
    );
    let no_target = SessionEnv {
        cron_session: true,
        ..SessionEnv::default()
    };
    assert_eq!(
        resolve_cron_context_deliver(Some("origin"), &no_target).as_deref(),
        Some("local")
    );
    assert_eq!(
        resolve_cron_context_deliver(Some("slack"), &no_target).as_deref(),
        Some("slack")
    );
}

#[test]
fn format_job_shapes_and_redacts_the_record() {
    let prompt = "x".repeat(120);
    let record = job(json!({
        "id": "abc123",
        "name": "nightly",
        "prompt": prompt,
        "skill": "old",
        "skills": ["new", "new"],
        "model": "gpt-x",
        "repeat": {"times": 3, "completed": 1},
        "deliver": "telegram",
        "last_error": "key=token-secret",
        "no_agent": true,
        "context_from": ["abc123", "other"],
        "attach_to_session": true
    }));
    let formatted = format_job(&record, "scheduled", &|text| {
        if text.contains("token") {
            "[redacted]".to_owned()
        } else {
            text.to_owned()
        }
    });
    assert_eq!(formatted["job_id"], json!("abc123"));
    assert_eq!(formatted["name"], json!("nightly"));
    assert_eq!(formatted["skills"], json!(["new"]));
    assert_eq!(formatted["skill"], json!("new"));
    assert_eq!(formatted["prompt_preview"].as_str().unwrap().len(), 103);
    assert_eq!(formatted["repeat"], json!("1/3"));
    assert_eq!(formatted["pinned"], json!(true));
    assert_eq!(formatted["state"], json!("scheduled"));
    assert_eq!(formatted["last_error"], json!("[redacted]"));
    assert_eq!(formatted["no_agent"], json!(true));
    assert_eq!(formatted["continuity"], json!(true));
    assert_eq!(formatted["context_from"], json!(["other"]));
    assert_eq!(formatted["attach_to_session"], json!(true));
    assert_eq!(formatted["schedule"], json!("?"));
    assert_eq!(formatted["deliver"], json!("telegram"));
}

#[test]
fn gateway_liveness_notice_is_tri_state() {
    let unknown = gateway_liveness_notice(false, None);
    assert_eq!(unknown["gateway_running"], Value::Null);
    assert!(!unknown.contains_key("warning"));
    let running = gateway_liveness_notice(false, Some(true));
    assert_eq!(running["gateway_running"], json!(true));
    let stopped = gateway_liveness_notice(true, Some(false));
    assert_eq!(stopped["gateway_running"], json!(false));
    assert!(stopped["warning"]
        .as_str()
        .unwrap()
        .contains("these jobs are saved"));
}

#[test]
fn script_validator_accepts_a_directory_root_that_is_a_path_ref() {
    let home = tempfile::tempdir().unwrap();
    let dir: &Path = home.path();
    assert!(validate_cron_script_path(Some("missing.py"), &dir).is_err());
}
