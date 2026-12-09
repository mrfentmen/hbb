//! Port of `plugins/platforms/discord/adapter_command_sync.py` (pinned `a6d60ed`).
//!
//! Discord slash-command registry diff: canonicalize payloads to the fields Hermes manages, ignore
//! install defaults Discord fills in, and mutate only the global commands that actually differ.
//! Obsolete commands are deleted first so an app at the 100-command cap can shrink before an upsert;
//! a recreated command is upserted WITHOUT a delete, because the overwrite keeps it available if a
//! later mutation 429s.
//!
//! Divergences: upstream is an async mixin over `discord.py` objects and an optional `discord`
//! import. Here the host supplies the application id, the four HTTP calls, and the inter-mutation
//! sleep through [`SyncCalls`]; `app_command_scopes` returns plain flags the host maps to its own
//! install-type/context types. Command-key iteration is sorted rather than Python set order.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

/// Tree-wide install settings read from the app's `guild_integration_config` and
/// `user_integration_config` presence.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AppInfo {
    pub guild_integration_config: Option<Value>,
    pub user_integration_config: Option<Value>,
}

/// The install types and contexts a tree may use. `private_channel` needs user install.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CommandScopes {
    pub guild: bool,
    pub user: bool,
    pub private_channel: bool,
}

/// `None` when the settings are unavailable: the tree keeps its current scopes.
pub fn app_command_scopes(app_info: &AppInfo) -> Option<CommandScopes> {
    let guild = app_info.guild_integration_config.is_some();
    let user = app_info.user_integration_config.is_some();
    if !guild && !user {
        return None;
    }
    Some(CommandScopes {
        guild,
        user,
        private_channel: user,
    })
}

fn falsy(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::Bool(flag) => !flag,
        Value::Number(number) => number.as_f64() == Some(0.0),
        Value::String(text) => text.is_empty(),
        Value::Array(items) => items.is_empty(),
        Value::Object(fields) => fields.is_empty(),
    }
}

fn py_int(value: Option<&Value>, default: i64) -> i64 {
    match value {
        None => default,
        Some(found) if falsy(found) => default,
        Some(Value::Number(number)) => number
            .as_i64()
            .unwrap_or_else(|| number.as_f64().unwrap_or(default as f64) as i64),
        Some(Value::String(text)) => text.parse().unwrap_or(default),
        Some(Value::Bool(true)) => 1,
        Some(_) => default,
    }
}

fn py_bool(value: Option<&Value>, default: bool) -> bool {
    value.map_or(default, |found| !falsy(found))
}

fn py_string(value: Option<&Value>) -> String {
    match value {
        None => String::new(),
        Some(found) if falsy(found) => String::new(),
        Some(Value::String(text)) => text.clone(),
        Some(Value::Number(number)) => number.to_string(),
        Some(Value::Bool(flag)) => String::from(if *flag { "True" } else { "False" }),
        Some(other) => other.to_string(),
    }
}

/// Discord returns a string, discord.py sets an int; both become str-or-`None`.
pub fn normalize_permissions(value: Option<&Value>) -> Option<String> {
    match value {
        None => None,
        Some(Value::Null) => Some("None".into()),
        Some(Value::String(text)) => Some(text.clone()),
        Some(Value::Number(number)) => Some(number.to_string()),
        Some(Value::Bool(flag)) => Some(String::from(if *flag { "True" } else { "False" })),
        Some(other) => Some(other.to_string()),
    }
}

fn sorted_ints(value: Option<&Value>) -> Option<Value> {
    let Some(Value::Array(items)) = value else {
        return None;
    };
    if items.is_empty() {
        return None;
    }
    let mut out: Vec<i64> = items.iter().map(|item| py_int(Some(item), 0)).collect();
    out.sort_unstable();
    Some(Value::Array(out.into_iter().map(Value::from).collect()))
}

fn array_or_empty(value: Option<&Value>) -> Value {
    match value {
        Some(Value::Array(items)) => Value::Array(items.clone()),
        _ => Value::Array(Vec::new()),
    }
}

fn raw_or_null(value: Option<&Value>) -> Value {
    value.cloned().unwrap_or(Value::Null)
}

/// Reduce a command option to the semantic fields Hermes manages, recursively.
pub fn canonicalize_app_command_option(payload: &Value) -> Value {
    let choices: Vec<Value> = array_or_empty(payload.get("choices"))
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter(|item| item.is_object())
                .map(|choice| {
                    serde_json::json!({
                        "name": py_string(choice.get("name")),
                        "value": raw_or_null(choice.get("value")),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    let options: Vec<Value> = array_or_empty(payload.get("options"))
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter(|item| item.is_object())
                .map(canonicalize_app_command_option)
                .collect()
        })
        .unwrap_or_default();
    serde_json::json!({
        "type": py_int(payload.get("type"), 0),
        "name": py_string(payload.get("name")),
        "description": py_string(payload.get("description")),
        "required": py_bool(payload.get("required"), false),
        "autocomplete": py_bool(payload.get("autocomplete"), false),
        "choices": choices,
        "channel_types": array_or_empty(payload.get("channel_types")),
        "min_value": raw_or_null(payload.get("min_value")),
        "max_value": raw_or_null(payload.get("max_value")),
        "min_length": raw_or_null(payload.get("min_length")),
        "max_length": raw_or_null(payload.get("max_length")),
        "options": options,
    })
}

/// Reduce a command payload to the semantic fields Hermes manages.
pub fn canonicalize_app_command_payload(payload: &Value) -> Value {
    let options: Vec<Value> = array_or_empty(payload.get("options"))
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter(|item| item.is_object())
                .map(canonicalize_app_command_option)
                .collect()
        })
        .unwrap_or_default();
    serde_json::json!({
        "type": py_int(payload.get("type"), 1),
        "name": py_string(payload.get("name")),
        "description": py_string(payload.get("description")),
        "default_member_permissions": normalize_permissions(payload.get("default_member_permissions")),
        "dm_permission": py_bool(payload.get("dm_permission"), true),
        "nsfw": py_bool(payload.get("nsfw"), false),
        "contexts": sorted_ints(payload.get("contexts")),
        "integration_types": sorted_ints(payload.get("integration_types")),
        "options": options,
    })
}

/// Discord fills in install defaults; when Hermes does not manage a field, ignore the live value.
pub fn without_unmanaged_install_fields(current: &Value, desired: &Value) -> Value {
    let mut out = current.clone();
    let Some(fields) = out.as_object_mut() else {
        return out;
    };
    for field in ["contexts", "integration_types"] {
        if matches!(desired.get(field), None | Some(Value::Null)) {
            fields.insert(field.into(), Value::Null);
        }
    }
    out
}

/// Fields supported by discord.py's `edit_global_command` route.
pub fn patchable_app_command_payload(payload: &Value) -> Value {
    let canonical = canonicalize_app_command_payload(payload);
    serde_json::json!({
        "name": raw_or_null(canonical.get("name")),
        "description": raw_or_null(canonical.get("description")),
        "options": raw_or_null(canonical.get("options")),
    })
}

/// The per-sync counts, keyed exactly as upstream's summary dict.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SyncSummary {
    pub total: usize,
    pub unchanged: usize,
    pub updated: usize,
    pub recreated: usize,
    pub created: usize,
    pub deleted: usize,
}

/// Host-supplied Discord calls. `sleep` runs before every mutation after the first.
pub struct SyncCalls<S, D, U, C> {
    pub sleep: S,
    pub delete: D,
    pub upsert: U,
    pub edit: C,
}

fn command_key(payload: &Value) -> (i64, String) {
    (
        py_int(payload.get("type"), 1),
        py_string(payload.get("name")).to_lowercase(),
    )
}

fn command_id(payload: &Value) -> u64 {
    py_int(payload.get("id"), 0).max(0) as u64
}

fn mutate<S, D, U, C, T, F>(
    calls: &mut SyncCalls<S, D, U, C>,
    count: &mut usize,
    operation: F,
) -> Result<T, String>
where
    S: FnMut(),
    D: FnMut(u64, u64) -> Result<(), String>,
    U: FnMut(u64, &Value) -> Result<(), String>,
    C: FnMut(u64, u64, &Value) -> Result<(), String>,
    F: FnOnce(&mut SyncCalls<S, D, U, C>) -> Result<T, String>,
{
    if *count > 0 {
        std::ops::FnMut::call_mut(&mut calls.sleep, ());
    }
    let result = operation(calls);
    *count += 1;
    result
}

/// Diff existing global commands against `desired_payloads` and mutate only what changed.
pub fn safe_sync_slash_commands<S, D, U, C>(
    application_id: u64,
    desired_payloads: Vec<Value>,
    existing_payloads: Vec<Value>,
    calls: &mut SyncCalls<S, D, U, C>,
) -> Result<SyncSummary, String>
where
    S: FnMut(),
    D: FnMut(u64, u64) -> Result<(), String>,
    U: FnMut(u64, &Value) -> Result<(), String>,
    C: FnMut(u64, u64, &Value) -> Result<(), String>,
{
    let mut summary = SyncSummary {
        total: desired_payloads.len(),
        ..SyncSummary::default()
    };
    if application_id == 0 {
        return Err("Discord application ID is unavailable for slash command sync".into());
    }

    let mut desired_by_key = BTreeMap::new();
    for payload in &desired_payloads {
        desired_by_key.insert(command_key(payload), payload.clone());
    }
    let mut existing_by_key = BTreeMap::new();
    for payload in &existing_payloads {
        existing_by_key.insert(command_key(payload), payload.clone());
    }

    let obsolete: BTreeSet<_> = existing_by_key
        .keys()
        .filter(|key| !desired_by_key.contains_key(*key))
        .cloned()
        .collect();
    let mut mutation_count = 0;
    for key in obsolete {
        let Some(current) = existing_by_key.remove(&key) else {
            continue;
        };
        mutate(calls, &mut mutation_count, |host| {
            std::ops::FnMut::call_mut(&mut host.delete, (application_id, command_id(&current)))
        })?;
        summary.deleted += 1;
    }

    for (key, desired) in desired_by_key {
        let Some(current) = existing_by_key.remove(&key) else {
            mutate(calls, &mut mutation_count, |host| {
                std::ops::FnMut::call_mut(&mut host.upsert, (application_id, &desired))
            })?;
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
        let patched = patchable_app_command_payload(&desired);
        let mut merged = current_payload.clone();
        if let (Some(fields), Some(patch)) = (merged.as_object_mut(), patched.as_object()) {
            for (field, value) in patch {
                fields.insert(field.clone(), value.clone());
            }
        }
        if merged != desired_payload {
            mutate(calls, &mut mutation_count, |host| {
                std::ops::FnMut::call_mut(&mut host.upsert, (application_id, &desired))
            })?;
            summary.recreated += 1;
            continue;
        }
        mutate(calls, &mut mutation_count, |host| {
            std::ops::FnMut::call_mut(
                &mut host.edit,
                (application_id, command_id(&current), &desired),
            )
        })?;
        summary.updated += 1;
    }
    Ok(summary)
}
