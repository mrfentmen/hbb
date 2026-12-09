//! Argument-name checks for the tools Hermes ships.
//!
//! PARITY: tools/arg_validation.py @ a6d60ed (153 LOC, ported 1:1 for the
//! observable surfaces).
//!
//! A call that omits a required argument is refused before the handler runs,
//! naming the field; a call that carries a name the schema does not declare
//! still reaches the handler untouched, and its result names the unknown
//! names in `_warning`. Third-party schemas (MCP servers, plugins) and open
//! or union-shaped schemas are not judged here: their `properties` list is
//! not a promise about what the handler accepts. The exception is a
//! third-party schema that closes the object itself
//! (`additionalProperties: false`): that IS the promise, so an undeclared
//! name there is refused before the call.
//!
//! WIRING SEAM: the Rust `registry::ToolEntry` has not ported
//! `compat_args` / `self_checked_args` (upstream registry.py:172-175 @
//! a6d60ed). The 1:1 behavior lives on [`ArgEntry`], which carries both sets
//! plus the builtin flag and the dynamic-override hook explicitly.
//! [`ArgEntry::from_registry`] derives the builtin flag from the toolset and
//! `owner_module` (`mcp-*` toolsets and `hermes_plugins.*` owners are not
//! builtin) and installs empty compat/self-checked sets, so direct registry
//! use is conservative: it may refuse where upstream would defer to the
//! handler, and may warn where upstream would stay silent. Tools that rely
//! on compat/self-checked shapes must construct [`ArgEntry`] with the real
//! sets instead of going through the shim.

use std::collections::HashSet;
use std::sync::Arc;

use serde_json::{Map, Value};

use crate::registry::{tool_error, DynamicOverrides, ToolEntry};

/// Root keywords under which `properties`/`required` no longer enumerate
/// the argument set (upstream `_OPEN_ROOT_KEYWORDS`).
pub const OPEN_ROOT_KEYWORDS: &[&str] = &["anyOf", "oneOf", "allOf", "$ref", "patternProperties"];

/// The entry view argument checks judge.
///
/// Mirrors the upstream `ToolEntry` fields the checks read: `name`,
/// `toolset` (via [`ArgEntry::is_builtin`]), `schema`, `compat_args`,
/// `self_checked_args`, and `dynamic_schema_overrides`.
#[derive(Debug, Clone)]
pub struct ArgEntry {
    pub name: String,
    pub toolset: String,
    pub schema: Value,
    pub compat_args: HashSet<String>,
    pub self_checked_args: HashSet<String>,
    pub dynamic_schema_overrides: Option<Arc<DynamicOverrides>>,
    pub is_builtin: bool,
}

impl ArgEntry {
    /// Full constructor; `compat_args` / `self_checked_args` are the exact
    /// upstream frozensets for this tool.
    pub fn new(
        name: &str,
        toolset: &str,
        schema: Value,
        compat_args: HashSet<String>,
        self_checked_args: HashSet<String>,
        dynamic_schema_overrides: Option<Arc<DynamicOverrides>>,
        is_builtin: bool,
    ) -> Self {
        Self {
            name: name.to_string(),
            toolset: toolset.to_string(),
            schema,
            compat_args,
            self_checked_args,
            dynamic_schema_overrides,
            is_builtin,
        }
    }

    /// Builtin entry with no compat/self-checked args and no dynamic hook.
    pub fn builtin_simple(name: &str, toolset: &str, schema: Value) -> Self {
        Self::new(
            name,
            toolset,
            schema,
            HashSet::new(),
            HashSet::new(),
            None,
            true,
        )
    }

    /// Third-party entry with no compat/self-checked args and no dynamic hook.
    pub fn third_party_simple(name: &str, toolset: &str, schema: Value) -> Self {
        Self::new(
            name,
            toolset,
            schema,
            HashSet::new(),
            HashSet::new(),
            None,
            false,
        )
    }

    /// Shim from the shared registry entry. The builtin flag follows the
    /// upstream `is_builtin` shape (registry.py:702-706 @ a6d60ed): an
    /// `mcp-*` toolset is never builtin, and a `hermes_plugins.*` owner is
    /// never builtin; anything else is. Compat/self-checked sets are empty
    /// here because the registry has not ported those fields (see module
    /// docs).
    pub fn from_registry(entry: &ToolEntry) -> Self {
        let is_builtin = is_builtin_tool(&entry.toolset, entry.owner_module.as_deref());
        Self::new(
            &entry.name,
            &entry.toolset,
            entry.schema.clone(),
            HashSet::new(),
            HashSet::new(),
            entry.dynamic_schema_overrides.clone(),
            is_builtin,
        )
    }
}

/// Upstream `is_builtin`: Hermes ships the tool (handler in `tools`, not an
/// MCP server tool). The Rust registry tracks ownership as strings, so this
/// is the string form of the same rule.
pub fn is_builtin_tool(toolset: &str, owner_module: Option<&str>) -> bool {
    if toolset.starts_with("mcp-") {
        return false;
    }
    match owner_module {
        None => true,
        Some(m) => !m.starts_with("hermes_plugins."),
    }
}

/// Python truthiness for JSON values (upstream `if params.get(...)`).
fn is_python_truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                i != 0
            } else if let Some(u) = n.as_u64() {
                u != 0
            } else if let Some(f) = n.as_f64() {
                f != 0.0
            } else {
                true
            }
        }
        Value::String(s) => !s.is_empty(),
        Value::Array(items) => !items.is_empty(),
        Value::Object(map) => !map.is_empty(),
    }
}

/// Python `str()` for JSON scalars (enum-choice rendering).
fn python_str(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Bool(true) => "True".to_string(),
        Value::Bool(false) => "False".to_string(),
        Value::Null => "None".to_string(),
        Value::Number(n) => n.to_string(),
        Value::Array(items) => format!("{items:?}"),
        Value::Object(map) => format!("{map:?}"),
    }
}

/// The registered parameters when they enumerate a built-in tool's
/// arguments, else `None` (upstream `_closed_parameters`).
pub fn closed_parameters(entry: Option<&ArgEntry>) -> Option<&Value> {
    let entry = entry?;
    if !entry.is_builtin {
        return None;
    }
    let params = entry.schema.get("parameters")?;
    let params_obj = params.as_object()?;
    let properties = params_obj.get("properties")?.as_object()?;
    if properties.is_empty() {
        return None;
    }
    if let Some(extra) = params_obj.get("additionalProperties") {
        if is_python_truthy(extra) {
            return None;
        }
    }
    if OPEN_ROOT_KEYWORDS
        .iter()
        .any(|k| params_obj.contains_key(*k))
    {
        return None;
    }
    Some(params)
}

/// `params` as the model was served them: the dynamic override decides
/// `required`, and a name declared by either side counts as a parameter.
/// `None` when the override fails (upstream `_served_parameters`).
pub fn served_parameters(entry: &ArgEntry, params: &Value) -> Option<Value> {
    let overrides = entry.dynamic_schema_overrides.clone()?;
    let full = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| overrides()))
        .map_err(|_| {
            log::debug!(
                "Dynamic schema unavailable for {}; skipping argument checks",
                entry.name
            );
        })
        .ok()?;
    let live = match full.get("parameters") {
        Some(v) if v.is_object() => v.as_object().expect("object just checked").clone(),
        _ => return Some(params.clone()),
    };
    let params_props = params
        .get("properties")
        .and_then(|v| v.as_object())
        .cloned()
        .unwrap_or_default();
    let mut merged_props = params_props;
    if let Some(live_props) = live.get("properties").and_then(|v| v.as_object()) {
        for (k, v) in live_props {
            merged_props.insert(k.clone(), v.clone());
        }
    }
    let mut merged = live;
    merged.insert("properties".to_string(), Value::Object(merged_props));
    Some(Value::Object(merged))
}

/// `(missing, unknown)` for one call (upstream `_missing_and_unknown`).
/// `unknown` follows the call's key order; `missing` follows the schema's
/// `required` order.
pub fn missing_and_unknown(
    entry: &ArgEntry,
    params: &Value,
    args: &Map<String, Value>,
) -> (Vec<String>, Vec<String>) {
    let empty = Map::new();
    let properties = params
        .get("properties")
        .and_then(|v| v.as_object())
        .unwrap_or(&empty);
    let unknown: Vec<String> = args
        .keys()
        .filter(|k| !properties.contains_key(*k) && !entry.compat_args.contains(*k))
        .cloned()
        .collect();
    // A compat argument marks a call shape the schema does not describe;
    // the handler owns it.
    if args.keys().any(|k| entry.compat_args.contains(k)) {
        return (Vec::new(), unknown);
    }
    let required: Vec<String> = params
        .get("required")
        .and_then(|v| v.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str().map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default();
    let missing: Vec<String> = required
        .into_iter()
        .filter(|k| !args.contains_key(k) && !entry.self_checked_args.contains(k))
        .collect();
    (missing, unknown)
}

/// `key`, followed by its allowed values when the schema enumerates them
/// (upstream `_with_choices`).
pub fn with_choices(key: &str, properties: &Map<String, Value>) -> String {
    let choices = properties
        .get(key)
        .and_then(|v| v.as_object())
        .and_then(|m| m.get("enum"))
        .and_then(|v| v.as_array());
    match choices {
        Some(list) if !list.is_empty() => {
            let joined = list.iter().map(python_str).collect::<Vec<_>>().join(", ");
            format!("{key} (one of: {joined})")
        }
        _ => key.to_string(),
    }
}

/// Refusal for names a third-party schema that closes the object
/// (`additionalProperties: false`) does not declare (upstream
/// `_closed_schema_refusal`).
pub fn closed_schema_refusal(entry: Option<&ArgEntry>, args: &Value) -> Option<String> {
    let entry = entry?;
    let args_obj = args.as_object()?;
    if entry.is_builtin {
        return None;
    }
    let params = entry.schema.get("parameters")?;
    let params_obj = params.as_object()?;
    // An omitted `properties` declares no arguments; a non-dict one is
    // malformed and left alone.
    let properties_val = params_obj
        .get("properties")
        .cloned()
        .unwrap_or(Value::Object(Map::new()));
    let properties = properties_val.as_object()?;
    if params_obj.get("additionalProperties") != Some(&Value::Bool(false)) {
        return None;
    }
    if OPEN_ROOT_KEYWORDS
        .iter()
        .any(|k| params_obj.contains_key(*k))
    {
        return None;
    }
    let mut unknown: Vec<String> = args_obj
        .keys()
        .filter(|k| !properties.contains_key(*k))
        .cloned()
        .collect();
    if unknown.is_empty() {
        return None;
    }
    let mut effective = properties.clone();
    if entry.dynamic_schema_overrides.is_some() {
        // A name the served (dynamic) schema adds was offered to the
        // model: never refuse it.
        let mut base = params_obj.clone();
        base.insert("properties".to_string(), Value::Object(properties.clone()));
        let served = served_parameters(entry, &Value::Object(base))?;
        let served_props = served.get("properties")?.as_object()?.clone();
        unknown.retain(|k| !served_props.contains_key(k));
        if unknown.is_empty() {
            return None;
        }
        effective = served_props;
    }
    let valid = if effective.is_empty() {
        "none".to_string()
    } else {
        effective.keys().cloned().collect::<Vec<_>>().join(", ")
    };
    let unwrap = if unknown.iter().any(|k| k == "arguments") {
        " Do not wrap the arguments in an \"arguments\" field (that shape is only for tool_call); pass each one at the top level."
    } else {
        ""
    };
    Some(tool_error(
        format!(
            "{}: not a parameter of {}. The tool was NOT invoked. Valid parameters: {valid}.{unwrap}",
            unknown.join(", "),
            entry.name
        ),
        &[],
    ))
}

/// `(refusal, unknown, valid)` for one call (upstream `check_tool_args`).
pub fn check_tool_args(entry: Option<&ArgEntry>, args: &Value) -> (Option<String>, Vec<String>, String) {
    if let Some(refusal) = closed_schema_refusal(entry, args) {
        return (Some(refusal), Vec::new(), String::new());
    }
    let Some(entry_ref) = entry else {
        return (None, Vec::new(), String::new());
    };
    let Some(params) = closed_parameters(Some(entry_ref)) else {
        return (None, Vec::new(), String::new());
    };
    let Some(args_obj) = args.as_object() else {
        return (None, Vec::new(), String::new());
    };
    let (mut missing, mut unknown) = missing_and_unknown(entry_ref, params, args_obj);
    let mut served_owned: Option<Value> = None;
    if (!missing.is_empty() || !unknown.is_empty())
        && entry_ref.dynamic_schema_overrides.is_some()
    {
        match served_parameters(entry_ref, params) {
            None => return (None, Vec::new(), String::new()),
            Some(served) => {
                (missing, unknown) = missing_and_unknown(
                    entry_ref,
                    &served,
                    args_obj,
                );
                served_owned = Some(served);
            }
        }
    }
    let valid_params: &Value = served_owned.as_ref().unwrap_or(params);
    let valid = valid_params
        .get("properties")
        .and_then(|v| v.as_object())
        .map(|m| m.keys().cloned().collect::<Vec<_>>().join(", "))
        .unwrap_or_default();
    if !missing.is_empty() {
        let empty = Map::new();
        let props = valid_params
            .get("properties")
            .and_then(|v| v.as_object())
            .unwrap_or(&empty);
        let listed = missing
            .iter()
            .map(|k| with_choices(k, props))
            .collect::<Vec<_>>()
            .join(", ");
        let name = &entry_ref.name;
        return (
            Some(tool_error(
                format!(
                    "{name} is missing required argument(s): {listed}. The tool was NOT invoked. Valid parameters: {valid}."
                ),
                &[],
            )),
            Vec::new(),
            valid,
        );
    }
    (None, unknown, valid)
}

/// Name `unknown` in the `_warning` of a JSON-object result; any other
/// result is returned unchanged (upstream `flag_unknown_args`).
pub fn flag_unknown_args(result: &str, name: &str, unknown: &[String], valid: &str) -> String {
    if unknown.is_empty() {
        return result.to_string();
    }
    let parsed: Value = match serde_json::from_str(result) {
        Ok(v) => v,
        Err(_) => return result.to_string(),
    };
    let Value::Object(mut payload) = parsed else {
        return result.to_string();
    };
    let warning = format!(
        "{}: not a parameter of {name} and was probably ignored. Valid parameters: {valid}.",
        unknown.join(", ")
    );
    if let Some(previous) = payload.get("_warning") {
        if is_python_truthy(previous) {
            match previous.as_str() {
                None => return result.to_string(),
                Some(s) if s.contains(&warning) => return result.to_string(),
                _ => {}
            }
        }
    }
    let next = match payload.get("_warning") {
        Some(Value::String(s)) if !s.is_empty() => format!("{s}\n{warning}"),
        _ => warning,
    };
    payload.insert("_warning".to_string(), Value::String(next));
    serde_json::to_string(&Value::Object(payload)).unwrap_or_else(|_| result.to_string())
}

/// Run `call(args)` unless argument validation refuses the call; `args` is
/// passed as received (upstream `call_with_arg_checks`).
pub fn call_with_arg_checks(
    entry: Option<&ArgEntry>,
    args: &Value,
    call: impl FnOnce(&Value) -> String,
) -> String {
    let (refusal, unknown, valid) = check_tool_args(entry, args);
    if let Some(refusal) = refusal {
        return refusal;
    }
    let result = call(args);
    if unknown.is_empty() {
        result
    } else {
        let name = entry.map(|e| e.name.as_str()).unwrap_or("");
        flag_unknown_args(&result, name, &unknown, &valid)
    }
}
