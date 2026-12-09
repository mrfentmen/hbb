//! Port of `plugins/platforms/discord/adapter_command_sync.py` (pinned `a6d60ed`, 172 LOC).
//!
//! Discord's global command registry is synced by *diff*, never wholesale: an upsert at the
//! 100-command cap fails with 30032 and breaks every slash command, so obsolete commands are
//! deleted first. A command whose only change is in `name`/`description`/`options` is patched in
//! place; any other managed field needs a full upsert, which overwrites the same-name command
//! without ever deleting it (a mid-sync 429 then leaves the old command available).
//!
//! Divergences: the upstream `async` client calls become the synchronous [`CommandHttp`] seam and
//! the inter-mutation await becomes [`SyncClient::sleep_between_mutations`]. Payloads are
//! `serde_json::Value` maps, with Python `None` represented by `Value::Null`; the decisions,
//! canonical keys, call order, and summary counts are the ported behavior.

use serde_json::{json, Value};
use std::collections::BTreeMap;

/// Installation settings read off Discord's `ApplicationInfo`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AppInfo {
    pub guild_integration_config: bool,
    pub user_integration_config: bool,
}

/// Tree-wide install types and contexts, in the shape upstream derives from [`AppInfo`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AppCommandScopes {
    pub guild_install: bool,
    pub user_install: bool,
    pub guild_context: bool,
    pub dm_context: bool,
    pub private_channel_context: bool,
}

/// `app_command_scopes`: `None` keeps the tree's current scopes when settings are unavailable.
pub fn app_command_scopes(app_info: &AppInfo) -> Option<AppCommandScopes> {
    let guild = app_info.guild_integration_config;
    let user = app_info.user_integration_config;
    if !(guild || user) {
        return None;
    }
    Some(AppCommandScopes {
        guild_install: guild,
        user_install: user,
        guild_context: true,
        dm_context: true,
        private_channel_context: user,
    })
}

fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(flag) => *flag,
        Value::Number(number) => number.as_f64().is_none_or(|n| n != 0.0),
        Value::String(text) => !text.is_empty(),
        Value::Array(items) => !items.is_empty(),
        Value::Object(items) => !items.is_empty(),
    }
}

fn py_int(value: &Value, default: i64) -> i64 {
    match value {
        Value::Number(number) => number
            .as_i64()
            .or_else(|| number.as_u64().and_then(|n| i64::try_from(n).ok()))
            .unwrap_or_else(|| number.as_f64().map(|n| n as i64).unwrap_or(default)),
        Value::String(text) => text.parse().unwrap_or(default),
        Value::Bool(flag) => i64::from(*flag),
        _ => default,
    }
}

fn py_int_or(value: Option<&Value>, default: i64) -> i64 {
    match value {
        Some(found) if truthy(found) => py_int(found, default),
        _ => default,
    }
}

fn py_str_or(value: Option<&Value>) -> String {
    match value {
        Some(found) if truthy(found) => match found {
            Value::String(text) => text.clone(),
            Value::Bool(flag) => {
                if *flag {
                    "True".to_string()
                } else {
                    "False".to_string()
                }
            }
            other => other.to_string(),
        },
        _ => String::new(),
    }
}

fn py_bool(value: Option<&Value>, default: bool) -> bool {
    match value {
        Some(found) if truthy(found) => true,
        Some(Value::Null) | None => default,
        _ => false,
    }
}

fn normalize_permissions(value: Option<&Value>) -> Value {
    match value {
        None | Some(Value::Null) => Value::Null,
        Some(Value::String(text)) => Value::String(text.clone()),
        Some(other) => Value::String(match other {
            Value::Bool(flag) => {
                if *flag {
                    "True".to_string()
                } else {
                    "False".to_string()
                }
            }
            text => text.to_string(),
        }),
    }
}

fn sorted_ints(value: Option<&Value>) -> Value {
    match value {
        Some(found) if truthy(found) => {
            let mut values: Vec<i64> = found
                .as_array()
                .map(|items| items.iter().map(|item| py_int(item, 0)).collect())
                .unwrap_or_default();
            values.sort_unstable();
            Value::Array(values.into_iter().map(Value::from).collect())
        }
        _ => Value::Null,
    }
}

/// Reduce a command payload to the semantic fields Hermes manages.
pub fn canonicalize_app_command_payload(payload: &Value) -> Value {
    let Some(map) = payload.as_object() else {
        return Value::Null;
    };
    let options: Vec<Value> = map
        .get("options")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter(|item| item.is_object())
                .map(canonicalize_app_command_option)
                .collect()
        })
        .unwrap_or_default();
    json!({
        "type": py_int_or(map.get("type"), 1),
        "name": py_str_or(map.get("name")),
        "description": py_str_or(map.get("description")),
        "default_member_permissions": normalize_permissions(map.get("default_member_permissions")),
        "dm_permission": py_bool(map.get("dm_permission"), true),
        "nsfw": py_bool(map.get("nsfw"), false),
        "contexts": sorted_ints(map.get("contexts")),
        "integration_types": sorted_ints(map.get("integration_types")),
        "options": options,
    })
}

/// Reduce a nested option payload, including choices and sub-options.
pub fn canonicalize_app_command_option(payload: &Value) -> Value {
    let Some(map) = payload.as_object() else {
        return Value::Null;
    };
    let choices: Vec<Value> = map
        .get("choices")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter(|item| item.is_object())
                .map(|choice| {
                    json!({
                        "name": py_str_or(choice.get("name")),
                        "value": choice.get("value").cloned().unwrap_or(Value::Null),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    let channel_types = match map.get("channel_types") {
        Some(found) if truthy(found) => found.clone(),
        _ => Value::Array(Vec::new()),
    };
    let options: Vec<Value> = map
        .get("options")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter(|item| item.is_object())
                .map(canonicalize_app_command_option)
                .collect()
        })
        .unwrap_or_default();
    json!({
        "type": py_int_or(map.get("type"), 0),
        "name": py_str_or(map.get("name")),
        "description": py_str_or(map.get("description")),
        "required": py_bool(map.get("required"), false),
        "autocomplete": py_bool(map.get("autocomplete"), false),
        "choices": choices,
        "channel_types": channel_types,
        "min_value": map.get("min_value").cloned().unwrap_or(Value::Null),
        "max_value": map.get("max_value").cloned().unwrap_or(Value::Null),
        "min_length": map.get("min_length").cloned().unwrap_or(Value::Null),
        "max_length": map.get("max_length").cloned().unwrap_or(Value::Null),
        "options": options,
    })
}

/// Ignore install fields Discord fills in when the desired command leaves them unset.
pub fn without_unmanaged_install_fields(current: &Value, desired: &Value) -> Value {
    let mut out = current.as_object().cloned().unwrap_or_default();
    let desired_map = desired.as_object();
    for field in ["contexts", "integration_types"] {
        if desired_map
            .and_then(|map| map.get(field))
            .is_none_or(Value::is_null)
        {
            out.insert(field.to_string(), Value::Null);
        }
    }
    Value::Object(out)
}

/// Fields supported by discord.py's `edit_global_command` route.
pub fn patchable_app_command_payload(payload: &Value) -> Value {
    let canonical = canonicalize_app_command_payload(payload);
    let map = canonical
        .as_object()
        .expect("canonical payload is an object");
    json!({
        "name": map.get("name").cloned().unwrap_or(Value::Null),
        "description": map.get("description").cloned().unwrap_or(Value::Null),
        "options": map.get("options").cloned().unwrap_or(Value::Null),
    })
}

/// Observable Discord HTTP calls the sync mutates through.
pub trait CommandHttp {
    fn get_global_commands(&self, app_id: &str) -> Result<Vec<Value>, String>;
    fn upsert_global_command(&self, app_id: &str, payload: &Value) -> Result<(), String>;
    fn edit_global_command(
        &self,
        app_id: &str,
        command_id: &Value,
        payload: &Value,
    ) -> Result<(), String>;
    fn delete_global_command(&self, app_id: &str, command_id: &Value) -> Result<(), String>;
}

/// The adapter state the sync reads: tree commands' `to_dict` payloads, app id, and HTTP seam.
pub struct SyncClient {
    pub tree_commands: Vec<Value>,
    pub application_id: Option<String>,
    pub http: Option<Box<dyn CommandHttp>>,
    /// Upstream `await _sleep_between_command_sync_mutations()` before every mutation after the first.
    pub sleep_between_mutations: Option<Box<dyn FnMut()>>,
}

impl Default for SyncClient {
    fn default() -> Self {
        Self {
            tree_commands: Vec::new(),
            application_id: None,
            http: None,
            sleep_between_mutations: None,
        }
    }
}

/// Per-command mutation counts from one sync run.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SyncSummary {
    pub total: usize,
    pub unchanged: usize,
    pub updated: usize,
    pub recreated: usize,
    pub created: usize,
    pub deleted: usize,
}

fn command_key(payload: &Value) -> (i64, String) {
    (
        py_int_or(payload.get("type"), 1),
        py_str_or(payload.get("name")).to_lowercase(),
    )
}

/// Diff the live registry and mutate only the commands that changed.
pub fn safe_sync_slash_commands(client: &mut SyncClient) -> Result<SyncSummary, String> {
    let mut summary = SyncSummary::default();
    let SyncClient {
        tree_commands,
        application_id,
        http,
        sleep_between_mutations,
    } = client;
    let Some(http) = http.as_ref() else {
        return Ok(summary);
    };
    let Some(app_id) = application_id.clone() else {
        return Err("Discord application ID is unavailable for slash command sync".to_string());
    };

    let desired_payloads = tree_commands.clone();
    let mut desired_by_key: BTreeMap<(i64, String), Value> = BTreeMap::new();
    for payload in &desired_payloads {
        desired_by_key.insert(command_key(payload), payload.clone());
    }
    let mut existing_by_key: BTreeMap<(i64, String), Value> = BTreeMap::new();
    for command in http.get_global_commands(&app_id)? {
        existing_by_key.insert(command_key(&command), command);
    }

    let mut mutation_count = 0usize;
    let mut sleep = |count: &mut usize| {
        if *count > 0 {
            if let Some(wait) = sleep_between_mutations.as_mut() {
                wait();
            }
        }
        *count += 1;
    };

    // Delete obsolete commands FIRST: an upsert pushing the live total over 100 fails with 30032.
    let obsolete: Vec<(i64, String)> = existing_by_key
        .keys()
        .filter(|key| !desired_by_key.contains_key(*key))
        .cloned()
        .collect();
    for key in obsolete {
        let current = existing_by_key
            .remove(&key)
            .expect("obsolete key was present");
        let id = current.get("id").cloned().unwrap_or(Value::Null);
        sleep(&mut mutation_count);
        http.delete_global_command(&app_id, &id)?;
        summary.deleted += 1;
    }

    for (key, desired) in desired_by_key {
        let Some(current) = existing_by_key.remove(&key) else {
            sleep(&mut mutation_count);
            http.upsert_global_command(&app_id, &desired)?;
            summary.created += 1;
            continue;
        };
        let desired_payload = canonicalize_app_command_payload(&desired);
        let current_payload = without_unmanaged_install_fields(
            &canonicalize_app_command_payload(&current),
            &desired_payload,
        );
        if current_payload == desired_payload {
            summary.unchanged += 1;
            continue;
        }
        let mut patched = current_payload.as_object().cloned().unwrap_or_default();
        if let Some(fields) = patchable_app_command_payload(&desired).as_object() {
            patched.extend(fields.clone());
        }
        if Value::Object(patched) != desired_payload {
            // A PATCH carries only name/description/options. Upsert instead of delete-first:
            // Discord overwrites the same-name command, so a mid-sync 429 cannot delete it.
            sleep(&mut mutation_count);
            http.upsert_global_command(&app_id, &desired)?;
            summary.recreated += 1;
            continue;
        }
        let id = current.get("id").cloned().unwrap_or(Value::Null);
        sleep(&mut mutation_count);
        http.edit_global_command(&app_id, &id, &desired)?;
        summary.updated += 1;
    }
    summary.total = desired_payloads.len();
    Ok(summary)
}
