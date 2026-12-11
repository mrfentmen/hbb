//! Argument-name checks for the tools Hermes ships.
//!
//! PARITY: `tools/arg_validation.py` @ a6d60ed (whole module, 153 lines).
//!
//! A call that omits a required argument is refused before the handler runs,
//! naming the field; a call that carries a name the schema does not declare
//! still reaches the handler untouched, and its result says which names were
//! not parameters. Third-party schemas (MCP servers, plugins) and open or
//! union-shaped schemas are not judged here: their `properties` list is not
//! a promise about what the handler accepts. The exception is a third-party
//! schema that closes the object itself (`additionalProperties: false`): that
//! IS the promise, so an undeclared name there is refused before the call.
//!
//! SEAMS (same names as upstream; remove as the registry catches up):
//! - `compat_args` / `self_checked_args` live on this module's
//!   [`ArgValidationEntry`] view, not yet on `registry::ToolEntry`
//!   (upstream `tools/registry.py:172-175`). The view mirrors those field
//!   names 1:1; `From<&ToolEntry>` leaves both sets empty and dispatch
//!   fills them once the registry lands the fields.
//! - `is_builtin` mirrors upstream (`tools/registry.py:702-707`): a
//!   non-`mcp-` toolset whose owner module roots at `tools`. Registration
//!   sites in this tree still pass `owner_module: None`, so `None` on a
//!   non-`mcp-` toolset counts as built-in until owners are threaded
//!   through (MCP registrations already pass an owner, so they stay
//!   third-party either way).
//! - The `_served_parameters` "dynamic schema unavailable" arm (upstream
//!   `arg_validation.py:43-45`, log-and-skip) is kept for shape but is
//!   unreachable: a Rust override closure cannot throw. It stays so a
//!   future fallible seam lands without reshaping callers.
//! - `tool_error` is the crate's `registry::tool_error` (same `{"error"}`
//!   shape); the upstream `_bound_error_text` cap is that helper's job.
//! - Enum `str()` rendering in `_with_choices` mirrors Python for scalars
//!   (`True`/`False`/`None`/numbers/strings); compound choices fall back
//!   to compact JSON (upstream would use Python `repr`; enum choices in
//!   registered schemas are scalars).

use std::collections::HashSet;
use std::sync::Arc;

use serde_json::{Map, Value};

use crate::registry::{tool_error, DynamicOverrides, ToolEntry};

/// Root keywords under which `properties`/`required` no longer enumerate
/// the argument set (upstream `_OPEN_ROOT_KEYWORDS`, arg_validation.py:23).
const OPEN_ROOT_KEYWORDS: [&str; 5] = ["anyOf", "oneOf", "allOf", "$ref", "patternProperties"];

/// The entry fields argument validation reads: the registry entry plus the
/// two name sets upstream carries on `ToolEntry` itself
/// (`tools/registry.py:172-175`; see module seams).
pub struct ArgValidationEntry<'a> {
    /// Registry entry: name, toolset, owner module, schema, overrides.
    pub entry: &'a ToolEntry,
    /// Argument names the handler accepts that the schema does not
    /// advertise. A call carrying one is left for the handler to judge
    /// instead of the required-argument check (upstream `compat_args`).
    pub compat_args: HashSet<String>,
    /// Required arguments whose absence the handler answers with its own
    /// guidance; the generic refusal leaves those to it (upstream
    /// `self_checked_args`).
    pub self_checked_args: HashSet<String>,
}

impl<'a> ArgValidationEntry<'a> {
    /// View with empty `compat_args` / `self_checked_args`.
    pub fn new(entry: &'a ToolEntry) -> Self {
        Self {
            entry,
            compat_args: HashSet::new(),
            self_checked_args: HashSet::new(),
        }
    }

    /// View with explicit name sets (mirrors a fully-populated upstream
    /// `ToolEntry` until the registry lands the fields).
    pub fn with_sets(
        entry: &'a ToolEntry,
        compat_args: &[&str],
        self_checked_args: &[&str],
    ) -> Self {
        Self {
            entry,
            compat_args: compat_args.iter().map(|s| s.to_string()).collect(),
            self_checked_args: self_checked_args.iter().map(|s| s.to_string()).collect(),
        }
    }

    /// Dynamic override closure, if the entry carries one.
    fn overrides(&self) -> Option<&Arc<DynamicOverrides>> {
        self.entry.dynamic_schema_overrides.as_ref()
    }
}

impl<'a> From<&'a ToolEntry> for ArgValidationEntry<'a> {
    fn from(entry: &'a ToolEntry) -> Self {
        Self::new(entry)
    }
}

/// True for a tool Hermes ships: handler owned by the `tools` package and
/// not an MCP server's tool (upstream `ToolRegistry.is_builtin`,
/// `tools/registry.py:702-707`). See module seams for the `None`-owner
/// fallback.
pub fn is_builtin(entry: &ToolEntry) -> bool {
    if entry.toolset.starts_with("mcp-") {
        return false;
    }
    match entry.owner_module.as_deref() {
        Some(module) => module.split('.').next().unwrap_or("") == "tools",
        None => true,
    }
}

/// Python truthiness for JSON values (upstream `params.get(...)` /
/// `previous` truthiness tests).
fn is_truthy(value: &Value) -> bool {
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
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

/// The registered parameters when they enumerate a built-in tool's
/// arguments, else `None` (upstream `_closed_parameters`,
/// arg_validation.py:26-35).
fn closed_parameters<'a>(view: &'a ArgValidationEntry) -> Option<&'a Value> {
    if !is_builtin(view.entry) {
        return None;
    }
    let params = view.entry.schema.get("parameters")?;
    let obj = params.as_object()?;
    let properties = obj.get("properties")?.as_object()?;
    if properties.is_empty() {
        return None;
    }
    if obj
        .get("additionalProperties")
        .map(is_truthy)
        .unwrap_or(false)
    {
        return None;
    }
    if OPEN_ROOT_KEYWORDS
        .iter()
        .any(|key| obj.contains_key(*key))
    {
        return None;
    }
    Some(params)
}

/// `params` as the model was served them: the dynamic override decides
/// `required`, and a name declared by either side counts as a parameter.
/// `None` when the override is unavailable (upstream `_served_parameters`,
/// arg_validation.py:38-48).
fn served_parameters(view: &ArgValidationEntry, params: &Value) -> Option<Value> {
    let live = view.overrides()?();
    let live_params = match live.get("parameters") {
        Some(Value::Object(map)) => map.clone(),
        _ => return Some(params.clone()),
    };
    let mut properties = params
        .get("properties")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    if let Some(Value::Object(live_props)) = live_params.get("properties").cloned() {
        properties.extend(live_props);
    }
    let mut merged = live_params;
    merged.insert("properties".to_string(), Value::Object(properties));
    Some(Value::Object(merged))
}

/// `(missing, unknown)` for one call against `params` (upstream
/// `_missing_and_unknown`, arg_validation.py:51-57). `unknown` preserves
/// argument order; `missing` preserves `required` order. A call carrying a
/// compat name is the handler's to judge: missing is skipped but unknown
/// still reported.
fn missing_and_unknown(
    view: &ArgValidationEntry,
    params: &Value,
    args: &Map<String, Value>,
) -> (Vec<String>, Vec<String>) {
    let empty = Map::new();
    let properties = params
        .get("properties")
        .and_then(Value::as_object)
        .unwrap_or(&empty);
    let unknown: Vec<String> = args
        .keys()
        .filter(|key| !properties.contains_key(*key) && !view.compat_args.contains(*key))
        .cloned()
        .collect();
    if args.keys().any(|key| view.compat_args.contains(key)) {
        return (Vec::new(), unknown);
    }
    let required: Vec<&str> = params
        .get("required")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let missing: Vec<String> = required
        .into_iter()
        .filter(|key| !args.contains_key(*key) && !view.self_checked_args.contains(*key))
        .map(str::to_string)
        .collect();
    (missing, unknown)
}

/// Python `str()` for scalar JSON values (upstream `_with_choices`
/// `', '.join(map(str, choices))`, arg_validation.py:60-64).
fn python_str(value: &Value) -> String {
    match value {
        Value::Null => "None".to_string(),
        Value::Bool(true) => "True".to_string(),
        Value::Bool(false) => "False".to_string(),
        Value::String(s) => s.clone(),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                i.to_string()
            } else if let Some(u) = n.as_u64() {
                u.to_string()
            } else if let Some(f) = n.as_f64() {
                format!("{f:?}")
            } else {
                n.to_string()
            }
        }
        other => serde_json::to_string(other).unwrap_or_else(|_| "null".to_string()),
    }
}

/// `key`, followed by its allowed values when the schema enumerates them
/// (upstream `_with_choices`, arg_validation.py:60-64).
fn with_choices(key: &str, properties: &Map<String, Value>) -> String {
    let choices = properties
        .get(key)
        .and_then(Value::as_object)
        .and_then(|spec| spec.get("enum"))
        .and_then(Value::as_array);
    match choices {
        Some(list) if !list.is_empty() => {
            let joined = list.iter().map(python_str).collect::<Vec<_>>().join(", ");
            format!("{key} (one of: {joined})")
        }
        _ => key.to_string(),
    }
}

/// Refusal for names a third-party schema that closes the object itself
/// (`additionalProperties: false`) does not declare (upstream
/// `_closed_schema_refusal`, arg_validation.py:67-97).
fn closed_schema_refusal(view: Option<&ArgValidationEntry>, args: &Value) -> Option<String> {
    let view = view?;
    let entry = view.entry;
    let args_obj = args.as_object()?;
    if is_builtin(entry) {
        return None;
    }
    let params = entry.schema.get("parameters")?;
    let params_obj = params.as_object()?;
    // An omitted `properties` declares no arguments; a non-dict one is
    // malformed and left alone.
    let empty = Map::new();
    let properties: &Map<String, Value> = match params_obj.get("properties") {
        None => &empty,
        Some(Value::Object(map)) => map,
        Some(_) => return None,
    };
    if params_obj.get("additionalProperties") != Some(&Value::Bool(false)) {
        return None;
    }
    if OPEN_ROOT_KEYWORDS
        .iter()
        .any(|key| params_obj.contains_key(*key))
    {
        return None;
    }
    let mut unknown: Vec<String> = args_obj
        .keys()
        .filter(|key| !properties.contains_key(*key))
        .cloned()
        .collect();
    if !unknown.is_empty() && view.overrides().is_some() {
        // A name the served (dynamic) schema adds was offered to the
        // model: never refuse it.
        let mut base = params_obj.clone();
        base.insert(
            "properties".to_string(),
            Value::Object(properties.clone()),
        );
        let served = served_parameters(view, &Value::Object(base))?;
        let served_props = served
            .get("properties")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        unknown.retain(|key| !served_props.contains_key(key));
    }
    if unknown.is_empty() {
        return None;
    }
    let valid = if properties.is_empty() {
        "none".to_string()
    } else {
        properties.keys().cloned().collect::<Vec<_>>().join(", ")
    };
    let unwrap = if unknown.iter().any(|key| key == "arguments") {
        " Do not wrap the arguments in an \"arguments\" field (that shape is only for tool_call); \
         pass each one at the top level."
    } else {
        ""
    };
    Some(tool_error(
        format!(
            "{}: not a parameter of {}. The tool was NOT invoked. Valid parameters: {valid}.{unwrap}",
            unknown.join(", "),
            entry.name,
        ),
        &[],
    ))
}

/// `(refusal, unknown, valid)` for one call: `refusal` is the error result
/// to return instead of running the handler, `unknown` the argument names
/// the schema does not declare, `valid` the declared ones (upstream
/// `check_tool_args`, arg_validation.py:100-122).
pub fn check_tool_args(
    view: Option<&ArgValidationEntry>,
    args: &Value,
) -> (Option<String>, Vec<String>, String) {
    if let Some(refusal) = closed_schema_refusal(view, args) {
        return (Some(refusal), Vec::new(), String::new());
    }
    let Some(entry) = view else {
        return (None, Vec::new(), String::new());
    };
    let Some(params) = closed_parameters(entry) else {
        return (None, Vec::new(), String::new());
    };
    let Some(args_obj) = args.as_object() else {
        return (None, Vec::new(), String::new());
    };
    let mut params_owned = params.clone();
    let (mut missing, mut unknown) = missing_and_unknown(entry, &params_owned, args_obj);
    // The registered schema settles the common case; only a finding pays
    // for the dynamic one.
    if (!missing.is_empty() || !unknown.is_empty()) && entry.overrides().is_some() {
        let Some(served) = served_parameters(entry, &params_owned) else {
            return (None, Vec::new(), String::new());
        };
        params_owned = served;
        (missing, unknown) = missing_and_unknown(entry, &params_owned, args_obj);
    }
    let empty = Map::new();
    let properties = params_owned
        .get("properties")
        .and_then(Value::as_object)
        .unwrap_or(&empty);
    let valid = properties
        .keys()
        .cloned()
        .collect::<Vec<_>>()
        .join(", ");
    if !missing.is_empty() {
        let details = missing
            .iter()
            .map(|key| with_choices(key, properties))
            .collect::<Vec<_>>()
            .join(", ");
        let refusal = tool_error(
            format!(
                "{} is missing required argument(s): {details}. \
                 The tool was NOT invoked. Valid parameters: {valid}.",
                entry.entry.name,
            ),
            &[],
        );
        return (Some(refusal), Vec::new(), String::new());
    }
    (None, unknown, valid)
}

/// Name `unknown` in the `_warning` of a JSON-object result; any other
/// result is returned unchanged (upstream `flag_unknown_args`,
/// arg_validation.py:125-144).
pub fn flag_unknown_args(
    result: &str,
    name: &str,
    unknown: &[String],
    valid: &str,
) -> String {
    if unknown.is_empty() {
        return result.to_string();
    }
    let parsed: Value = match serde_json::from_str(result) {
        Ok(value) => value,
        Err(_) => return result.to_string(),
    };
    let Value::Object(mut payload) = parsed else {
        return result.to_string();
    };
    let warning = format!(
        "{}: not a parameter of {name} and was probably ignored. Valid parameters: {valid}.",
        unknown.join(", "),
    );
    if let Some(previous) = payload.get("_warning") {
        if is_truthy(previous) {
            let Some(text) = previous.as_str() else {
                // A structured warning is the tool's own; return untouched.
                return result.to_string();
            };
            if text.contains(&warning) {
                // A repeat is an inline executor that dispatches through
                // the registry and is checked twice.
                return result.to_string();
            }
        }
    }
    let merged = match payload.get("_warning") {
        Some(Value::String(previous)) if !previous.is_empty() => {
            format!("{previous}\n{warning}")
        }
        _ => warning,
    };
    payload.insert("_warning".to_string(), Value::String(merged));
    serde_json::to_string(&Value::Object(payload)).expect("json")
}

/// Run `call(args)` unless argument validation refuses the call; `args`
/// is passed as received (upstream `call_with_arg_checks`,
/// arg_validation.py:147-153).
pub fn call_with_arg_checks(
    view: Option<&ArgValidationEntry>,
    args: &Value,
    call: impl FnOnce(&Value) -> String,
) -> String {
    let (refusal, unknown, valid) = check_tool_args(view, args);
    if let Some(refusal) = refusal {
        return refusal;
    }
    let result = call(args);
    if unknown.is_empty() {
        return result;
    }
    let name = view.map(|entry| entry.entry.name.as_str()).unwrap_or("");
    flag_unknown_args(&result, name, &unknown, &valid)
}
