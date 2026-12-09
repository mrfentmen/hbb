//! Behavior contract for `plugins/platforms/discord/adapter_command_sync.py` @ `a6d60ed`.
//!
//! Mirrors `tests/gateway/test_discord_connect.py` and `test_discord_slash_commands.py`: canonical
//! payloads, unmanaged install defaults, the diff verdicts, delete-obsolete-first, and the
//! upsert-only recreate path that keeps a command available if a later mutation fails.

use std::cell::RefCell;
use std::rc::Rc;

use hermes_platforms::discord_command_sync::{
    app_command_scopes, canonicalize_app_command_payload, normalize_permissions,
    patchable_app_command_payload, safe_sync_slash_commands, without_unmanaged_install_fields,
    AppInfo, SyncCalls, SyncSummary,
};
use serde_json::{json, Value};

fn command(name: &str, description: &str) -> Value {
    json!({
        "name": name,
        "description": description,
        "type": 1,
        "options": [],
        "nsfw": false,
        "dm_permission": true,
        "default_member_permissions": null,
    })
}

fn registry(id: u64, payload: Value) -> Value {
    let mut out = payload;
    let fields = out.as_object_mut().expect("payload is an object");
    fields.insert("id".into(), json!(id));
    fields.insert("application_id".into(), json!(999));
    fields.insert("version".into(), json!("1"));
    fields.insert("name_localizations".into(), Value::Null);
    fields.insert("description_localizations".into(), Value::Null);
    out
}

#[test]
fn canonical_payload_keeps_only_the_managed_fields() {
    let payload = json!({
        "type": 1,
        "name": "admin",
        "description": "Admin only",
        "options": [{
            "type": 3,
            "name": "mode",
            "description": "Mode",
            "required": true,
            "choices": [{"name": "low", "value": 1}, {"name": "broken"}],
            "channel_types": [2, 0],
        }],
        "contexts": [2, 0, 1],
        "integration_types": [1, 0],
        "default_member_permissions": 8,
        "nsfw": true,
        "dm_permission": false,
        "unknown": "ignored",
    });
    let canonical = canonicalize_app_command_payload(&payload);
    assert_eq!(canonical["type"], json!(1));
    assert_eq!(canonical["name"], json!("admin"));
    assert_eq!(canonical["default_member_permissions"], json!("8"));
    assert_eq!(canonical["dm_permission"], json!(false));
    assert_eq!(canonical["nsfw"], json!(true));
    assert_eq!(canonical["contexts"], json!([0, 1, 2]));
    assert_eq!(canonical["integration_types"], json!([0, 1]));
    assert_eq!(canonical["options"][0]["choices"][0]["value"], json!(1));
    assert_eq!(canonical["options"][0]["channel_types"], json!([2, 0]));
    assert!(!canonical.as_object().unwrap().contains_key("unknown"));
}

#[test]
fn patchable_payload_excludes_install_and_context_metadata() {
    let payload = json!({
        "type": 1,
        "name": "status",
        "description": "Show status",
        "options": [],
        "contexts": [2, 0, 1],
        "integration_types": [1, 0],
    });
    assert_eq!(
        patchable_app_command_payload(&payload),
        json!({
            "name": "status",
            "description": "Show status",
            "options": [],
        })
    );
}

#[test]
fn permissions_normalize_to_string_or_none() {
    assert_eq!(normalize_permissions(None), None);
    assert_eq!(
        normalize_permissions(Some(&Value::Null)),
        Some("None".into())
    );
    assert_eq!(normalize_permissions(Some(&json!("8"))), Some("8".into()));
    assert_eq!(normalize_permissions(Some(&json!(8))), Some("8".into()));
    assert_eq!(
        normalize_permissions(Some(&json!(true))),
        Some("True".into())
    );
}

#[test]
fn unmanaged_install_fields_are_cleared_only_when_not_desired() {
    let current = json!({"contexts": [0, 1, 2], "integration_types": [0]});
    let unmanaged = canonicalize_app_command_payload(&command("status", "Show status"));
    let cleared = without_unmanaged_install_fields(&current, &unmanaged);
    assert_eq!(cleared["contexts"], Value::Null);
    assert_eq!(cleared["integration_types"], Value::Null);

    let mut managed = command("status", "Show status");
    let fields = managed.as_object_mut().unwrap();
    fields.insert("integration_types".into(), json!([0, 1]));
    let desired = canonicalize_app_command_payload(&managed);
    let kept = without_unmanaged_install_fields(&current, &desired);
    assert_eq!(kept["contexts"], Value::Null);
    assert_eq!(kept["integration_types"], json!([0]));
}

#[test]
fn app_scopes_follow_the_installation_settings() {
    assert_eq!(app_command_scopes(&AppInfo::default()), None);
    let only_guild = AppInfo {
        guild_integration_config: Some(json!({})),
        ..AppInfo::default()
    };
    assert_eq!(
        app_command_scopes(&only_guild),
        Some(hermes_platforms::discord_command_sync::CommandScopes {
            guild: true,
            user: false,
            private_channel: false,
        })
    );
    let both = AppInfo {
        guild_integration_config: Some(json!({})),
        user_integration_config: Some(json!({})),
    };
    let scopes = app_command_scopes(&both).unwrap();
    assert!(scopes.guild && scopes.user && scopes.private_channel);
}

#[test]
fn only_differing_commands_are_mutated() {
    let same = command("status", "Show status");
    let updated = command("help", "Show available commands");
    let created = command("metricas", "Show metrics");
    let mut stale = updated.clone();
    stale
        .as_object_mut()
        .unwrap()
        .insert("description".into(), json!("Old help text"));
    let existing = vec![
        registry(11, same.clone()),
        registry(12, stale),
        registry(13, command("old-command", "To be deleted")),
    ];

    let deleted = Rc::new(RefCell::new(Vec::new()));
    let upserted = Rc::new(RefCell::new(Vec::new()));
    let edited = Rc::new(RefCell::new(Vec::new()));
    let sleeps = Rc::new(RefCell::new(0));
    let d = Rc::clone(&deleted);
    let u = Rc::clone(&upserted);
    let e = Rc::clone(&edited);
    let s = Rc::clone(&sleeps);
    let mut calls = SyncCalls {
        sleep: move || *s.borrow_mut() += 1,
        delete: move |app: u64, id: u64| {
            assert_eq!(app, 999);
            d.borrow_mut().push(id);
            Ok(())
        },
        upsert: move |app: u64, payload: &Value| {
            assert_eq!(app, 999);
            u.borrow_mut().push(payload.clone());
            Ok(())
        },
        edit: move |app: u64, id: u64, payload: &Value| {
            assert_eq!(app, 999);
            e.borrow_mut().push((id, payload.clone()));
            Ok(())
        },
    };
    let summary = safe_sync_slash_commands(
        999,
        vec![same, updated.clone(), created.clone()],
        existing,
        &mut calls,
    )
    .unwrap();

    assert_eq!(
        summary,
        SyncSummary {
            total: 3,
            unchanged: 1,
            updated: 1,
            recreated: 0,
            created: 1,
            deleted: 1,
        }
    );
    assert_eq!(*deleted.borrow(), vec![13]);
    assert_eq!(*upserted.borrow(), vec![created]);
    assert_eq!(*edited.borrow(), vec![(12, updated)]);
    assert_eq!(*sleeps.borrow(), 2);
}

#[test]
fn a_recreated_command_is_upserted_without_a_delete() {
    let desired = command("model", "Switch the model");
    let mut stale = desired.clone();
    stale
        .as_object_mut()
        .unwrap()
        .insert("dm_permission".into(), json!(false));
    let deleted = Rc::new(RefCell::new(Vec::new()));
    let upserted = Rc::new(RefCell::new(Vec::new()));
    let edited = Rc::new(RefCell::new(Vec::new()));
    let d = Rc::clone(&deleted);
    let u = Rc::clone(&upserted);
    let e = Rc::clone(&edited);
    let mut calls = SyncCalls {
        sleep: || {},
        delete: move |_: u64, id: u64| {
            d.borrow_mut().push(id);
            Ok(())
        },
        upsert: move |_: u64, payload: &Value| {
            u.borrow_mut().push(payload.clone());
            Ok(())
        },
        edit: move |_: u64, id: u64, _payload: &Value| {
            e.borrow_mut().push(id);
            Ok(())
        },
    };
    let summary = safe_sync_slash_commands(
        999,
        vec![desired.clone()],
        vec![registry(21, stale)],
        &mut calls,
    )
    .unwrap();

    assert_eq!(summary.recreated, 1);
    assert_eq!(summary.total, 1);
    assert!(deleted.borrow().is_empty());
    assert!(edited.borrow().is_empty());
    assert_eq!(*upserted.borrow(), vec![desired]);
}

#[test]
fn unmanaged_install_defaults_do_not_count_as_diffs() {
    let desired = command("admin", "Admin only");
    let mut desired_fields = desired.clone();
    let fields = desired_fields.as_object_mut().unwrap();
    fields.insert("nsfw".into(), json!(true));
    fields.insert("dm_permission".into(), json!(false));
    fields.insert("default_member_permissions".into(), json!("8"));

    let mut partial = desired_fields.clone();
    let partial_fields = partial.as_object_mut().unwrap();
    partial_fields.insert("contexts".into(), json!(null));
    partial_fields.insert("integration_types".into(), json!([0]));

    let mut filled = desired_fields.clone();
    let filled_fields = filled.as_object_mut().unwrap();
    filled_fields.insert("contexts".into(), json!([0, 1, 2]));
    filled_fields.insert("integration_types".into(), json!([0, 1]));

    for live in [partial, filled] {
        let mut calls = no_calls();
        let summary = safe_sync_slash_commands(
            999,
            vec![desired_fields.clone()],
            vec![registry(42, live)],
            &mut calls,
        )
        .unwrap();
        assert_eq!(summary, unchanged_summary(1));
    }
}

#[test]
fn managed_install_flags_from_the_registry_are_kept() {
    let mut desired = command("admin", "Admin only");
    let fields = desired.as_object_mut().unwrap();
    fields.insert("contexts".into(), json!([0, 1, 2]));
    fields.insert("integration_types".into(), json!([0, 1]));
    let mut calls = no_calls();
    let summary = safe_sync_slash_commands(
        999,
        vec![desired.clone()],
        vec![registry(42, desired)],
        &mut calls,
    )
    .unwrap();
    assert_eq!(summary, unchanged_summary(1));
}

#[test]
fn differing_managed_install_flags_recreate_the_command() {
    let mut desired = command("admin", "Admin only");
    desired
        .as_object_mut()
        .unwrap()
        .insert("integration_types".into(), json!([0, 1]));
    let mut live = desired.clone();
    live.as_object_mut()
        .unwrap()
        .insert("integration_types".into(), json!([0]));
    let deleted = Rc::new(RefCell::new(Vec::new()));
    let upserted = Rc::new(RefCell::new(Vec::new()));
    let d = Rc::clone(&deleted);
    let u = Rc::clone(&upserted);
    let mut calls = SyncCalls {
        sleep: || {},
        delete: move |_: u64, id: u64| {
            d.borrow_mut().push(id);
            Ok(())
        },
        upsert: move |_: u64, payload: &Value| {
            u.borrow_mut().push(payload.clone());
            Ok(())
        },
        edit: |_: u64, _: u64, _: &Value| Ok(()),
    };
    let summary = safe_sync_slash_commands(
        999,
        vec![desired.clone()],
        vec![registry(42, live)],
        &mut calls,
    )
    .unwrap();
    assert_eq!(summary.recreated, 1);
    assert!(deleted.borrow().is_empty());
    assert_eq!(*upserted.borrow(), vec![desired]);
}

#[test]
fn a_missing_application_id_fails_before_any_diff() {
    let mut calls = no_calls();
    let error =
        safe_sync_slash_commands(0, vec![command("a", "A")], vec![], &mut calls).unwrap_err();
    assert_eq!(
        error,
        "Discord application ID is unavailable for slash command sync"
    );
}

type TestCalls = SyncCalls<
    fn(),
    Box<dyn FnMut(u64, u64) -> Result<(), String>>,
    Box<dyn FnMut(u64, &Value) -> Result<(), String>>,
    Box<dyn FnMut(u64, u64, &Value) -> Result<(), String>>,
>;

fn no_calls() -> TestCalls {
    SyncCalls {
        sleep: || {},
        delete: Box::new(|_: u64, _: u64| Ok(())),
        upsert: Box::new(|_: u64, _: &Value| Ok(())),
        edit: Box::new(|_: u64, _: u64, _: &Value| Ok(())),
    }
}

fn unchanged_summary(total: usize) -> SyncSummary {
    SyncSummary {
        total,
        unchanged: 1,
        ..SyncSummary::default()
    }
}
