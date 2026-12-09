//! Upstream-derived parity tests for `plugins/platforms/discord/adapter_command_sync.py`
//! (pinned `a6d60ed`). Cases mirror `tests/gateway/test_discord_connect.py`
//! (`test_safe_sync_slash_commands_only_mutates_diffs`, the recreated/patched/install-flag rows)
//! and `tests/gateway/test_discord_sync_limit.py` (`test_safe_sync_deletes_before_creating`).
//! The HTTP seam is a recording test double; the diff decisions are the real port.

use hermes_platforms::discord_command_sync::{
    app_command_scopes, canonicalize_app_command_option, canonicalize_app_command_payload,
    patchable_app_command_payload, safe_sync_slash_commands, without_unmanaged_install_fields,
    AppInfo, CommandHttp, SyncClient, SyncSummary,
};
use serde_json::{json, Value};
use std::cell::RefCell;
use std::rc::Rc;

#[derive(Default)]
struct Recorder {
    existing: Vec<Value>,
    log: Rc<RefCell<Vec<String>>>,
}

fn name_of(payload: &Value) -> String {
    payload
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

fn id_text(value: &Value) -> String {
    value
        .as_str()
        .map(str::to_owned)
        .unwrap_or_else(|| value.to_string())
}

impl CommandHttp for Recorder {
    fn get_global_commands(&self, _app_id: &str) -> Result<Vec<Value>, String> {
        Ok(self.existing.clone())
    }

    fn upsert_global_command(&self, _app_id: &str, payload: &Value) -> Result<(), String> {
        self.log
            .borrow_mut()
            .push(format!("upsert:{}", name_of(payload)));
        Ok(())
    }

    fn edit_global_command(
        &self,
        _app_id: &str,
        command_id: &Value,
        payload: &Value,
    ) -> Result<(), String> {
        self.log
            .borrow_mut()
            .push(format!("edit:{}:{}", id_text(command_id), name_of(payload)));
        Ok(())
    }

    fn delete_global_command(&self, _app_id: &str, command_id: &Value) -> Result<(), String> {
        self.log
            .borrow_mut()
            .push(format!("delete:{}", id_text(command_id)));
        Ok(())
    }
}

fn client(desired: Vec<Value>, existing: Vec<Value>) -> (SyncClient, Rc<RefCell<Vec<String>>>) {
    let log = Rc::new(RefCell::new(Vec::new()));
    let mut client = SyncClient {
        tree_commands: desired,
        application_id: Some("999".to_string()),
        http: Some(Box::new(Recorder {
            existing,
            log: log.clone(),
        })),
        sleep_between_mutations: None,
    };
    let sleeper = log.clone();
    client.sleep_between_mutations =
        Some(Box::new(move || sleeper.borrow_mut().push("sleep".into())));
    (client, log)
}

fn registry_entry(id: &str, payload: Value) -> Value {
    let mut entry = json!({
        "id": id,
        "application_id": 999,
        "version": "1",
        "name_localizations": null,
        "description_localizations": null,
    });
    let map = entry.as_object_mut().unwrap();
    if let Some(fields) = payload.as_object() {
        map.extend(fields.clone());
    }
    entry
}

fn admin() -> Value {
    json!({
        "name": "admin",
        "description": "Admin-only command",
        "type": 1,
        "options": [],
        "nsfw": true,
        "dm_permission": false,
        "default_member_permissions": "8",
    })
}

#[test]
fn app_scopes_follow_the_installation_settings() {
    assert_eq!(app_command_scopes(&AppInfo::default()), None);
    assert_eq!(
        app_command_scopes(&AppInfo {
            guild_integration_config: true,
            user_integration_config: false,
        }),
        Some(hermes_platforms::discord_command_sync::AppCommandScopes {
            guild_install: true,
            user_install: false,
            guild_context: true,
            dm_context: true,
            private_channel_context: false,
        })
    );
    assert!(
        app_command_scopes(&AppInfo {
            guild_integration_config: true,
            user_integration_config: true,
        })
        .unwrap()
        .private_channel_context
    );
}

#[test]
fn canonical_payload_keeps_only_managed_fields() {
    let payload = json!({
        "type": 0,
        "name": "status",
        "description": "Show status",
        "default_member_permissions": 8,
        "dm_permission": 0,
        "nsfw": "yes",
        "contexts": [2, 0, 1],
        "integration_types": [],
        "options": [{"name": "arg"}, "not-a-dict"],
        "version": "ignored",
    });
    assert_eq!(
        canonicalize_app_command_payload(&payload),
        json!({
            "type": 1,
            "name": "status",
            "description": "Show status",
            "default_member_permissions": "8",
            "dm_permission": false,
            "nsfw": true,
            "contexts": [0, 1, 2],
            "integration_types": null,
            "options": [canonicalize_app_command_option(&json!({"name": "arg"}))],
        })
    );
    assert_eq!(
        patchable_app_command_payload(&payload)["options"],
        canonicalize_app_command_payload(&payload)["options"]
    );
}

#[test]
fn options_canonicalize_choices_and_nested_options() {
    let option = json!({
        "type": 3,
        "name": "target",
        "description": "Who",
        "required": 1,
        "autocomplete": 0,
        "choices": [{"name": "a", "value": 7, "extra": 1}, "skip"],
        "channel_types": [0, 2],
        "min_length": 1,
        "options": [{"name": "inner"}],
    });
    assert_eq!(
        canonicalize_app_command_option(&option),
        json!({
            "type": 3,
            "name": "target",
            "description": "Who",
            "required": true,
            "autocomplete": false,
            "choices": [{"name": "a", "value": 7}],
            "channel_types": [0, 2],
            "min_value": null,
            "max_value": null,
            "min_length": 1,
            "max_length": null,
            "options": [canonicalize_app_command_option(&json!({"name": "inner"}))],
        })
    );
}

#[test]
fn unmanaged_install_defaults_do_not_mutate_the_command() {
    let desired = admin();
    let mut current = admin();
    current["contexts"] = json!([0, 1, 2]);
    current["integration_types"] = json!([0, 1]);
    let (mut client, log) = client(vec![desired], vec![registry_entry("42", current)]);
    assert_eq!(
        safe_sync_slash_commands(&mut client).unwrap(),
        SyncSummary {
            total: 1,
            unchanged: 1,
            ..SyncSummary::default()
        }
    );
    assert!(log.borrow().is_empty());
}

#[test]
fn only_changed_commands_are_mutated() {
    let status = json!({
        "name": "status", "description": "Show Hermes session status", "type": 1,
        "options": [], "nsfw": false, "dm_permission": true,
        "default_member_permissions": null,
    });
    let help = json!({
        "name": "help", "description": "Show available commands", "type": 1,
        "options": [], "nsfw": false, "dm_permission": true,
        "default_member_permissions": null,
    });
    let metrics = json!({
        "name": "metricas", "description": "Show Colmeio metrics dashboard", "type": 1,
        "options": [], "nsfw": false, "dm_permission": true,
        "default_member_permissions": null,
    });
    let mut old_help = help.clone();
    old_help["description"] = json!("Old help text");
    let obsolete = json!({
        "name": "old-command", "description": "To be deleted", "type": 1,
        "options": [], "nsfw": false, "dm_permission": true,
        "default_member_permissions": null,
    });
    let (mut client, log) = client(
        vec![status.clone(), help.clone(), metrics.clone()],
        vec![
            registry_entry("11", status),
            registry_entry("12", old_help),
            registry_entry("13", obsolete),
        ],
    );
    assert_eq!(
        safe_sync_slash_commands(&mut client).unwrap(),
        SyncSummary {
            total: 3,
            unchanged: 1,
            updated: 1,
            created: 1,
            deleted: 1,
            ..SyncSummary::default()
        }
    );
    assert_eq!(
        *log.borrow(),
        vec![
            "delete:13",
            "sleep",
            "edit:12:help",
            "sleep",
            "upsert:metricas"
        ]
    );
}

#[test]
fn non_patchable_differences_upsert_without_deleting() {
    let mut desired = admin();
    desired["dm_permission"] = json!(true);
    let mut current = admin();
    current["dm_permission"] = json!(false);
    let (mut client, log) = client(vec![desired.clone()], vec![registry_entry("42", current)]);
    assert_eq!(
        safe_sync_slash_commands(&mut client).unwrap(),
        SyncSummary {
            total: 1,
            recreated: 1,
            ..SyncSummary::default()
        }
    );
    assert_eq!(*log.borrow(), vec!["upsert:admin"]);
}

#[test]
fn description_only_change_is_patched() {
    let mut desired = admin();
    desired["integration_types"] = json!([0]);
    desired["contexts"] = json!([0, 1]);
    desired["description"] = json!("New text");
    let mut current = desired.clone();
    current["description"] = json!("Old text");
    let (mut client, log) = client(vec![desired], vec![registry_entry("42", current)]);
    assert_eq!(
        safe_sync_slash_commands(&mut client).unwrap(),
        SyncSummary {
            total: 1,
            updated: 1,
            ..SyncSummary::default()
        }
    );
    assert_eq!(*log.borrow(), vec!["edit:42:admin"]);
}

#[test]
fn managed_install_flag_change_recreates() {
    let mut desired = admin();
    desired["integration_types"] = json!([0, 1]);
    let mut current = admin();
    current["integration_types"] = json!([0]);
    let (mut client, log) = client(vec![desired.clone()], vec![registry_entry("42", current)]);
    assert_eq!(
        safe_sync_slash_commands(&mut client).unwrap(),
        SyncSummary {
            total: 1,
            recreated: 1,
            ..SyncSummary::default()
        }
    );
    assert_eq!(*log.borrow(), vec!["upsert:admin"]);
}

#[test]
fn obsolete_commands_are_deleted_before_the_cap_is_filled_again() {
    let existing: Vec<Value> = (0..100)
        .map(|i| {
            registry_entry(
                &format!("id_{i}"),
                json!({"name": format!("cmd_{i}"), "type": 1}),
            )
        })
        .collect();
    let desired: Vec<Value> = (1..100)
        .chain(std::iter::once(100))
        .map(|i| {
            let name = if i == 100 {
                "cmd_new".to_string()
            } else {
                format!("cmd_{i}")
            };
            json!({"name": name, "type": 1})
        })
        .collect();
    let (mut client, log) = client(desired, existing);
    assert_eq!(
        safe_sync_slash_commands(&mut client).unwrap(),
        SyncSummary {
            total: 100,
            unchanged: 99,
            created: 1,
            deleted: 1,
            ..SyncSummary::default()
        }
    );
    let calls = log.borrow();
    assert_eq!(calls.first().unwrap(), "delete:id_0");
    let last_delete = calls
        .iter()
        .rposition(|call| call.starts_with("delete:"))
        .unwrap();
    let first_create = calls
        .iter()
        .position(|call| call.starts_with("upsert:"))
        .unwrap();
    assert!(last_delete < first_create);
}

#[test]
fn no_client_is_a_no_op_and_no_app_id_is_an_error() {
    let mut empty = SyncClient::default();
    assert_eq!(
        safe_sync_slash_commands(&mut empty).unwrap(),
        SyncSummary::default()
    );
    let mut no_id = SyncClient {
        http: Some(Box::new(Recorder::default())),
        ..SyncClient::default()
    };
    assert_eq!(
        safe_sync_slash_commands(&mut no_id).unwrap_err(),
        "Discord application ID is unavailable for slash command sync"
    );
}

#[test]
fn unmanaged_fields_are_nulled_only_when_desired_omits_them() {
    let desired = json!({"contexts": null, "integration_types": [0]});
    let current = json!({
        "contexts": [0, 1, 2],
        "integration_types": [1],
        "name": "admin",
    });
    assert_eq!(
        without_unmanaged_install_fields(&current, &desired),
        json!({
            "contexts": null,
            "integration_types": [1],
            "name": "admin",
        })
    );
}
