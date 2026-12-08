//! `tool_call` bridge validation (`tools/tool_search_validation.py` @ `a6d60ed`,
//! via `tools/deferral.py`).
//!
//! Upstream `tools/tool_search_validation.py` is a 34-line shim: the file was moved
//! to `tools/deferral.py` and the shim forwards every name there. This module ports
//! the validation-focused subset of `deferral.py` — the part that checks a
//! `tool_call`'s arguments locally before dispatch — without the catalog, search,
//! assembly, config, connector, or dispatcher machinery, which needs the live
//! registry, `hermes_cli` config, and connector backends.
//!
//! Ported (pure functions, registry lookups injected by the caller):
//! - bridge names (`tool_search` / `tool_describe` / `tool_call`);
//! - `normalize_tool_call_entries` (batch + legacy single shape, JSON-string
//!   envelope tolerance, blank-arguments tolerance, bridge recursion refusal);
//! - `local_batch_error`, `unavailable_in_session_reason`,
//!   `session_unavailable_error`, `not_deferrable_error` (exact upstream text);
//! - `validate_required_args` (the required-field probe) and
//!   `validate_deferred_call_args` (required probe, then the strict schema gate
//!   in [`crate::validate`], then array-length bounds this gate does not cover);
//! - schema helpers: `schema_for_local_validation` (`nullable` handling),
//!   `schema_has_external_ref`, `missing_required_args`, `format_validation_path`.
//!
//! DOCUMENTED DIVERGENCES (fail-open direction preserved — never block dispatch
//! on a validator doubt):
//! - Registry access is injected (`served_params`, `is_known`, `is_builtin`,
//!   `own_parameters`, suffix candidates) instead of read from the global
//!   registry; `resolve_underlying_call` (deferrability + connector routing)
//!   is not ported and stays with the registry/dispatcher owner.
//! - Upstream coerces args (`coerce_tool_args`: `"42"` → `42`) before schema
//!   validation and validates the repaired copy. There is no Rust coercion
//!   equivalent, so the raw args are validated; a coercible `"42"` for an
//!   integer field is refused here instead of repaired-then-dispatched.
//! - Upstream resolves document-local `$ref` at coercion time and fails open
//!   only on external refs. The Rust schema gate cannot dereference, so ANY
//!   `$ref` fails open (dispatch, `None`) — a superset of upstream's rule.
//! - `exclusiveMaximum` has no exemption handling because the strict gate
//!   does not enforce it; `maxItems`/`minItems` are enforced by the small
//!   bounds walk here (the strict gate ignores them, upstream parity task 151).
//! - The GUI-surface reason (`out_of_scope_reason`: desktop-app session text)
//!   is supplied by the caller as `gui_reason`; this module only prefers it.
//! - `tool_error` envelope shape comes from [`crate::registry::tool_error`].

use serde_json::Value;

use crate::registry::tool_error;
use crate::validate::{validate_args, ToolError};

/// Model-visible bridge tool names (upstream `tool_search_catalog.py`).
pub const TOOL_SEARCH_NAME: &str = "tool_search";
pub const TOOL_DESCRIBE_NAME: &str = "tool_describe";
pub const TOOL_CALL_NAME: &str = "tool_call";
/// Every bridge name; a `tool_call` naming one is a recursion error.
pub const BRIDGE_TOOL_NAMES: [&str; 3] =
    [TOOL_SEARCH_NAME, TOOL_DESCRIBE_NAME, TOOL_CALL_NAME];

/// Echo cap for the offending payload inside [`local_batch_error`].
pub const ECHO_ARGS_MAX_CHARS: usize = 1500;

/// Retry hint attached to every validation refusal.
pub const RETRY_HINT: &str =
    "Retry tool_call with 'arguments' matching the parameters schema above.";

const DETAIL_MAX_CHARS: usize = 600;

/// True when `name` is one of the three bridge tools.
pub fn is_bridge_tool(name: &str) -> bool {
    BRIDGE_TOOL_NAMES.contains(&name)
}

/// One normalized `tool_call` entry: the underlying tool plus its arguments.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolCallEntry {
    pub name: String,
    pub arguments: Value,
}

/// Normalize `tool_call` arguments into a `calls[]` entry list.
///
/// Accepts the advertised batch shape `{"calls": [{name, arguments}, ...]}`
/// and the legacy single shape `{"name": ..., "arguments": ...}`. A
/// JSON-string envelope parses like the array form; `arguments` given as a
/// JSON string parses too, while missing/`None`/blank-string arguments become
/// `{}` (blank is how some gateways spell "no arguments"). Returns
/// `Ok(entries)` or `Err(message)` mirroring upstream text.
pub fn normalize_tool_call_entries(args: &Value) -> Result<Vec<ToolCallEntry>, String> {
    let raw_calls = args.get("calls");
    // Python `args.get("calls")` returns None for a missing key AND an
    // explicit null: both take the legacy single shape.
    let raw_calls = match raw_calls {
        None | Some(Value::Null) => {
            let name = args
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim();
            if name.is_empty() {
                return Err(
                    "tool_call requires 'calls' (an array of {name, arguments})".to_string(),
                );
            }
            vec![serde_json::json!({"name": args.get("name"), "arguments": args.get("arguments")})]
        }
        Some(Value::String(s)) => match serde_json::from_str::<Value>(s) {
            Ok(v) => match v {
                Value::Array(items) => items,
                Value::Object(_) => vec![v],
                _ => {
                    return Err(
                        "tool_call 'calls' must be a non-empty array of {name, arguments}"
                            .to_string(),
                    );
                }
            },
            Err(e) => return Err(format!("tool_call 'calls' is not valid JSON: {e}")),
        },
        Some(Value::Array(items)) => items.clone(),
        Some(v @ Value::Object(_)) => vec![v.clone()],
        Some(_) => {
            return Err(
                "tool_call 'calls' must be a non-empty array of {name, arguments}".to_string(),
            );
        }
    };
    if raw_calls.is_empty() {
        return Err(
            "tool_call 'calls' must be a non-empty array of {name, arguments}".to_string(),
        );
    }
    let mut entries = Vec::with_capacity(raw_calls.len());
    for (position, raw) in raw_calls.iter().enumerate() {
        let obj = match raw.as_object() {
            Some(o) => o,
            None => {
                return Err(format!(
                    "tool_call calls[{position}] must be an object with 'name' and 'arguments'"
                ));
            }
        };
        let name = obj
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        if name.is_empty() {
            return Err(format!("tool_call calls[{position}] requires a 'name'"));
        }
        if is_bridge_tool(name) {
            return Err(format!(
                "tool_call cannot invoke '{name}' (it is itself a bridge tool)"
            ));
        }
        let raw_args = obj.get("arguments");
        let parsed = match raw_args {
            None | Some(Value::Null) => Value::Object(Default::default()),
            Some(Value::String(s)) if s.trim().is_empty() => {
                Value::Object(Default::default())
            }
            Some(Value::String(s)) => match serde_json::from_str::<Value>(s) {
                Ok(v) if v.is_object() => v,
                Ok(_) => {
                    return Err(format!(
                        "tool_call calls[{position}].arguments must be an object"
                    ));
                }
                Err(e) => {
                    return Err(format!(
                        "tool_call calls[{position}].arguments is not valid JSON: {e}"
                    ));
                }
            },
            Some(v) if v.is_object() => v.clone(),
            Some(_) => {
                return Err(format!(
                    "tool_call calls[{position}].arguments must be an object"
                ));
            }
        };
        entries.push(ToolCallEntry {
            name: name.to_string(),
            arguments: parsed,
        });
    }
    Ok(entries)
}

/// Rejection for a multi-entry batch naming a local tool. Restates the valid
/// shape with the caller's OWN first entry (key order `name`, `arguments`,
/// compact separators, matching upstream's `json.dumps` form).
pub fn local_batch_error(entries: &[ToolCallEntry]) -> String {
    let first = &entries[0];
    let mut args = serde_json::to_string(&first.arguments).unwrap_or_default();
    if args.len() > ECHO_ARGS_MAX_CHARS {
        args = "{...}".to_string();
    }
    let name_json = serde_json::to_string(&first.name).unwrap_or_default();
    let retry = format!("{{\"calls\":[{{\"name\":{name_json},\"arguments\":{args}}}]}}");
    let remaining = if entries.len() > 1 {
        format!(
            " then issue the remaining {} call(s) as separate tool_call invocations",
            entries.len() - 1
        )
    } else {
        String::new()
    };
    format!(
        "tool_call takes exactly one entry for local tools; you sent {}. \
         Retry with only: {retry}{remaining}. \
         Only connectors__ names may be batched together.",
        entries.len()
    )
}

/// Why a registered tool absent from THIS session cannot be reached.
pub fn unavailable_in_session_reason(name: &str) -> String {
    format!(
        "'{name}' is not available in this execution context. \
         Don't retry it — state the assumption and proceed with the work."
    )
}

/// Unavailability message for a core tool missing from the session's own tool
/// list; `None` without session context, when the session carries the tool,
/// or for non-core/unregistered names. `gui_reason` is the caller's
/// `out_of_scope_reason` answer (desktop-surface text) and is preferred.
pub fn session_unavailable_error(
    name: &str,
    session_tool_names: Option<&[String]>,
    is_core: bool,
    is_registered: bool,
    gui_reason: Option<&str>,
) -> Option<String> {
    let session = session_tool_names?;
    if session.iter().any(|n| n == name) {
        return None;
    }
    if !is_core || !is_registered {
        return None;
    }
    Some(
        gui_reason
            .map(str::to_string)
            .unwrap_or_else(|| unavailable_in_session_reason(name)),
    )
}

/// Rejection for a `tool_call` naming something that is not a deferred tool.
/// `is_known` = core-listed or registered; `suffix_candidates` = sorted
/// registry names ending in `__{name}` (the "did you mean" hint).
pub fn not_deferrable_error(
    name: &str,
    session_tool_names: Option<&[String]>,
    is_known: bool,
    suffix_candidates: &[String],
) -> String {
    if is_known {
        if let Some(session) = session_tool_names {
            if !session.iter().any(|n| n == name) {
                return unavailable_in_session_reason(name);
            }
        }
        return format!(
            "'{name}' is a directly-listed tool, not a deferred one. \
             Call it directly instead of via tool_call."
        );
    }
    let hint = if suffix_candidates.is_empty() {
        " Use tool_search to find the exact name.".to_string()
    } else {
        let quoted: Vec<String> =
            suffix_candidates.iter().map(|c| format!("'{c}'")).collect();
        format!(" Did you mean {}?", quoted.join(", "))
    };
    format!(
        "'{name}' is not a known tool name. Deferred tools must be invoked through tool_call \
         by the exact name tool_search returns (e.g. mcp__<server>__{{tool}}).{hint}"
    )
}

/// One segment of a validation error path.
#[derive(Debug, Clone, PartialEq)]
pub enum PathSegment {
    Field(String),
    Index(usize),
    /// Any other key, rendered as JSON (`["weird key"]`).
    Key(String),
}

/// Format path segments as a compact argument path (`arguments.options[0]`),
/// mirroring upstream `_validation_path`.
pub fn format_validation_path(segments: &[PathSegment]) -> String {
    let mut path = "arguments".to_string();
    for seg in segments {
        match seg {
            PathSegment::Field(name) if is_identifier(name) => {
                path.push('.');
                path.push_str(name);
            }
            PathSegment::Field(name) => {
                let key = serde_json::to_string(name).unwrap_or_default();
                path.push('[');
                path.push_str(&key);
                path.push(']');
            }
            PathSegment::Index(i) => {
                path.push('[');
                path.push_str(&i.to_string());
                path.push(']');
            }
            PathSegment::Key(k) => {
                path.push('[');
                path.push_str(k);
                path.push(']');
            }
        }
    }
    path
}

fn is_identifier(name: &str) -> bool {
    let mut chars = name.chars();
    match chars.next() {
        Some(c) if c.is_ascii_alphabetic() || c == '_' => {}
        _ => return false,
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Build the JSON error envelope for a refused `tool_call` (upstream
/// `_validation_error` via `tool_error`).
pub fn validation_error_json(
    message: &str,
    path: &str,
    constraint: &str,
    parameters: &Value,
) -> String {
    tool_error(
        message,
        &[
            ("path".to_string(), Value::String(path.to_string())),
            (
                "constraint".to_string(),
                Value::String(constraint.to_string()),
            ),
            ("parameters".to_string(), parameters.clone()),
            ("hint".to_string(), Value::String(RETRY_HINT.to_string())),
        ],
    )
}

/// Schema literal keywords hold instance data, not schemas: copied byte-for-byte.
const SCHEMA_LITERAL_KEYS: [&str; 5] = ["const", "default", "enum", "example", "examples"];

/// JSON-Schema-compatible copy honoring OpenAPI `nullable: true` (upstream
/// `_schema_for_local_validation`).
pub fn schema_for_local_validation(node: &Value) -> Value {
    match node {
        Value::Array(items) => {
            Value::Array(items.iter().map(schema_for_local_validation).collect())
        }
        Value::Object(map) => {
            let mut out = serde_json::Map::with_capacity(map.len());
            for (key, value) in map {
                if key == "nullable" {
                    continue;
                }
                if SCHEMA_LITERAL_KEYS.contains(&key.as_str()) {
                    out.insert(key.clone(), value.clone());
                } else {
                    out.insert(key.clone(), schema_for_local_validation(value));
                }
            }
            let mut normalized = Value::Object(out);
            if node.get("nullable") != Some(&Value::Bool(true)) {
                return normalized;
            }
            let obj = normalized.as_object_mut().unwrap();
            match obj.remove("type") {
                Some(Value::String(t)) => {
                    if t == "null" {
                        obj.insert("type".to_string(), Value::String(t));
                    } else {
                        obj.insert(
                            "type".to_string(),
                            Value::Array(vec![
                                Value::String(t),
                                Value::String("null".to_string()),
                            ]),
                        );
                    }
                }
                Some(Value::Array(mut types)) => {
                    if !types.iter().any(|t| t == &Value::String("null".to_string())) {
                        types.push(Value::String("null".to_string()));
                    }
                    obj.insert("type".to_string(), Value::Array(types));
                }
                Some(other) => {
                    obj.insert("type".to_string(), other);
                }
                // No `type` to extend ($ref/combinator): wrap so local refs still resolve
                // from the root while null stays an explicit alternative.
                None => {
                    return Value::Object(
                        [(
                            "anyOf".to_string(),
                            Value::Array(vec![
                                normalized,
                                Value::Object(
                                    [(
                                        "type".to_string(),
                                        Value::String("null".to_string()),
                                    )]
                                    .into_iter()
                                    .collect(),
                                ),
                            ]),
                        )]
                        .into_iter()
                        .collect(),
                    );
                }
            }
            normalized
        }
        _ => node.clone(),
    }
}

/// True when `node` contains a `$ref` outside the literal keywords. Upstream
/// checks only non-local refs; this port treats ANY `$ref` as external (fail
/// open) because the strict gate cannot dereference at all — documented above.
pub fn schema_has_external_ref(node: &Value) -> bool {
    match node {
        Value::Array(items) => items.iter().any(schema_has_external_ref),
        Value::Object(map) => {
            if map.contains_key("$ref") {
                return true;
            }
            map.iter()
                .filter(|(k, _)| !SCHEMA_LITERAL_KEYS.contains(&k.as_str()))
                .any(|(_, v)| schema_has_external_ref(v))
        }
        _ => false,
    }
}

/// Required names from `params` missing in `args` (presence check: an
/// explicit null counts as present).
pub fn missing_required_args(params: &Value, args: &Value) -> Vec<String> {
    let required = params
        .get("required")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let args_obj = args.as_object();
    required
        .iter()
        .filter_map(|r| r.as_str().map(str::to_string))
        .filter(|name| args_obj.map(|o| !o.contains_key(name.as_str())).unwrap_or(true))
        .collect()
}

/// Required-field probe: `Some(json_error)` when required args are missing,
/// `None` when the call may dispatch. Never fails open here — a missing
/// `required` list or non-object params simply yields no missing names.
pub fn validate_required_args(name: &str, params: &Value, args: &Value) -> Option<String> {
    let missing = missing_required_args(params, args);
    if missing.is_empty() {
        return None;
    }
    Some(validation_error_json(
        &format!(
            "tool_call to '{name}' is missing required argument(s): {}. \
             The tool was NOT invoked.",
            missing.join(", ")
        ),
        "arguments",
        "required",
        params,
    ))
}

/// Validate `tool_call` arguments against the deferred tool's served parameter
/// schema. Returns a JSON error string when invalid, `None` when the call
/// should dispatch (including every fail-open case: unknown tool, non-object
/// schema, unresolvable `$ref`, or a schema the gate cannot judge).
///
/// `served_params` is the `parameters` object the bridge served (dynamic
/// overrides included); `own_parameters` is the tool's registered schema for
/// the built-in upper-limit exemption; `is_builtin` marks a built-in tool.
pub fn validate_deferred_call_args(
    name: &str,
    args: &Value,
    served_params: Option<&Value>,
    is_builtin: bool,
    own_parameters: Option<&Value>,
) -> Option<String> {
    let params = served_params?;
    if !params.is_object() {
        return None;
    }
    if let Some(err) = validate_required_args(name, params, args) {
        return Some(err);
    }
    let validation_schema = schema_for_local_validation(params);
    if schema_has_external_ref(&validation_schema) {
        return None;
    }
    if schema_has_unsupported_type(&validation_schema) {
        return None;
    }
    // Array-length bounds the strict gate does not enforce (upstream's
    // jsonschema enforces them; fixed shapes are never exempt, and a minimum
    // is never exempt since 0/-1 often means "all" to a model).
    if let Some(err) = check_array_bounds(
        name,
        &validation_schema,
        args,
        is_builtin,
        own_parameters,
        "arguments",
    ) {
        return Some(err);
    }
    match validate_args(&validation_schema, args) {
        Ok(()) => None,
        Err(ToolError::InvalidArgs(msg)) => {
            if is_schema_problem(&msg) {
                return None;
            }
            let (mut path, constraint) = split_validator_message(&msg);
            if constraint == "maximum"
                && is_builtin
                && own_limit_matches(own_parameters, &path, &msg)
            {
                // A built-in handler cuts or refuses an over-maximum number on
                // a direct call, so the bridged call reaches that handler.
                return None;
            }
            if path == "$" || path.is_empty() {
                path = "arguments".to_string();
            } else if let Some(rest) = path.strip_prefix("$.") {
                path = format!("arguments.{rest}");
            } else if let Some(rest) = path.strip_prefix('$') {
                path = format!("arguments{rest}");
            }
            let mut detail = msg.split_whitespace().collect::<Vec<_>>().join(" ");
            if detail.chars().count() > DETAIL_MAX_CHARS {
                detail = detail.chars().take(DETAIL_MAX_CHARS - 3).collect::<String>()
                    + "...";
            }
            Some(validation_error_json(
                &format!(
                    "tool_call to '{name}' failed argument validation at {path} \
                     ({constraint}): {detail}. The tool was NOT invoked."
                ),
                &path,
                constraint,
                params,
            ))
        }
        // The gate only emits InvalidArgs; any other variant is a bug — fail open.
        Err(_) => None,
    }
}

/// True for gate failures that describe the SCHEMA rather than the instance —
/// malformed schemas fail open (dispatch) per upstream.
fn is_schema_problem(msg: &str) -> bool {
    msg.contains("has unsupported type")
        || msg.contains("unsupported keyword: $ref")
        || msg.contains("nesting depth")
        || msg.contains("schema size")
        || msg.contains("not serializable")
        || msg.contains("is not an object")
}

/// Split a gate message into (path, constraint), mapping message shapes to
/// the upstream jsonschema validator names.
fn split_validator_message(msg: &str) -> (String, &'static str) {
    // All gate messages start with the `{path} ...` prefix.
    let (path, rest) = match msg.find(' ') {
        Some(i) => (msg[..i].to_string(), &msg[i..]),
        None => ("$".to_string(), ""),
    };
    let constraint = if rest.contains("missing required field") {
        "required"
    } else if rest.contains("forbids field") {
        "additionalProperties"
    } else if rest.contains("value not in enum") {
        "enum"
    } else if rest.contains("must be >=") {
        "minimum"
    } else if rest.contains("must be <=") {
        "maximum"
    } else if rest.contains("must be at least") {
        "minLength"
    } else if rest.contains("must be at most") {
        "maxLength"
    } else if rest.contains("does not match pattern") {
        "pattern"
    } else if rest.contains("does not match any") {
        if rest.contains("oneOf") {
            "oneOf"
        } else {
            "anyOf"
        }
    } else if rest.contains("must be ") {
        "type"
    } else {
        "schema"
    };
    (path, constraint)
}

/// True when a served schema node exceeds what the gate can judge (unknown
/// `type` name): fail open. Literal keywords hold instance data and are skipped.
fn schema_has_unsupported_type(node: &Value) -> bool {
    const KNOWN: [&str; 7] = [
        "null", "boolean", "object", "array", "number", "string", "integer",
    ];
    match node {
        Value::Array(items) => items.iter().any(schema_has_unsupported_type),
        Value::Object(map) => {
            match map.get("type") {
                Some(Value::String(t)) if !KNOWN.contains(&t.as_str()) => return true,
                Some(Value::Array(types)) => {
                    if types.iter().any(|t| {
                        !t.as_str().map(|s| KNOWN.contains(&s)).unwrap_or(true)
                    }) {
                        return true;
                    }
                }
                _ => {}
            }
            map.iter()
                .filter(|(k, _)| !SCHEMA_LITERAL_KEYS.contains(&k.as_str()))
                .any(|(_, v)| schema_has_unsupported_type(v))
        }
        _ => false,
    }
}

/// Enforce `minItems`/`maxItems` over `args` guided by `schema`. Fixed shapes
/// (`minItems == maxItems`) are always refused; a non-fixed `maxItems` stated
/// by the tool's own schema stays with a built-in handler (dispatch, `None`).
fn check_array_bounds(
    name: &str,
    schema: &Value,
    args: &Value,
    is_builtin: bool,
    own_parameters: Option<&Value>,
    path: &str,
) -> Option<String> {
    let obj = schema.as_object()?;
    if let Some(props) = obj.get("properties").and_then(Value::as_object) {
        let args_obj = args.as_object();
        for (key, subschema) in props {
            let sub = subschema.as_object()?;
            let child_path = if is_identifier(key) {
                format!("{path}.{key}")
            } else {
                format!("{path}[{}]", serde_json::to_string(key).unwrap_or_default())
            };
            if let Some(arr) = args_obj.and_then(|o| o.get(key)).and_then(Value::as_array) {
                if let Some((constraint, detail)) = length_violation(sub, arr) {
                    let owned = own_parameters
                        .and_then(|o| o.get("properties"))
                        .and_then(Value::as_object)
                        .and_then(|p| p.get(key))
                        .and_then(Value::as_object);
                    let fixed = sub.get("minItems") == sub.get("maxItems")
                        && sub.get("maxItems").is_some();
                    let exempt = is_builtin
                        && constraint == "maxItems"
                        && !fixed
                        && owned.and_then(|o| o.get("maxItems")) == sub.get("maxItems");
                    if !exempt {
                        return Some(length_error(name, &child_path, constraint, &detail, schema));
                    }
                }
            }
            // Recurse into nested objects and per-item schemas.
            if let Some(child_args) = args_obj.and_then(|o| o.get(key)) {
                if let Some(err) = check_array_bounds(
                    name,
                    subschema,
                    child_args,
                    is_builtin,
                    owned_subschema(own_parameters, key),
                    &child_path,
                ) {
                    return Some(err);
                }
                if let Some(items) = sub.get("items") {
                    if let Some(arr) = child_args.as_array() {
                        for (i, item) in arr.iter().enumerate() {
                            if let Some(err) = check_array_bounds(
                                name,
                                items,
                                item,
                                is_builtin,
                                None,
                                &format!("{child_path}[{i}]"),
                            ) {
                                return Some(err);
                            }
                        }
                    }
                }
            }
        }
    }
    None
}

fn owned_subschema<'a>(own: Option<&'a Value>, key: &str) -> Option<&'a Value> {
    own?.get("properties")?.as_object()?.get(key)
}

/// Check one array value against `minItems`/`maxItems`.
fn length_violation(
    sub: &serde_json::Map<String, Value>,
    arr: &[Value],
) -> Option<(&'static str, String)> {
    let len = arr.len() as u64;
    if let Some(min) = sub.get("minItems").and_then(Value::as_u64) {
        if len < min {
            return Some((
                "minItems",
                format!("array has {len} items, fewer than minItems {min}"),
            ));
        }
    }
    if let Some(max) = sub.get("maxItems").and_then(Value::as_u64) {
        if len > max {
            return Some((
                "maxItems",
                format!("array has {len} items, more than maxItems {max}"),
            ));
        }
    }
    None
}

fn length_error(
    name: &str,
    path: &str,
    constraint: &str,
    detail: &str,
    params: &Value,
) -> String {
    validation_error_json(
        &format!(
            "tool_call to '{name}' failed argument validation at {path} \
             ({constraint}): {detail}. The tool was NOT invoked."
        ),
        path,
        constraint,
        params,
    )
}

/// True when the failure is an over-maximum number whose limit the tool's own
/// registered schema states — the handler owns that cut/refusal, so dispatch.
fn own_limit_matches(own: Option<&Value>, path: &str, msg: &str) -> bool {
    let bound: f64 = match msg.rsplit("<= ").next().and_then(|s| {
        s.split(|c: char| {
            !c.is_ascii_digit() && c != '.' && c != '-' && c != 'e' && c != 'E' && c != '+'
        })
        .next()
        .and_then(|n| n.parse().ok())
    }) {
        Some(b) => b,
        None => return false,
    };
    let node = match resolve_own_path(own, path) {
        Some(n) => n,
        None => return false,
    };
    node.get("maximum").and_then(Value::as_f64) == Some(bound)
        || node.get("exclusiveMaximum").and_then(Value::as_f64) == Some(bound)
}

/// Resolve a `$`-rooted gate path through an own `parameters` schema via
/// `properties`/`items`.
fn resolve_own_path<'a>(own: Option<&'a Value>, path: &str) -> Option<&'a Value> {
    let mut node = own?;
    let mut rest = path.strip_prefix('$')?;
    while !rest.is_empty() {
        if let Some(field) = rest.strip_prefix('.') {
            let end = field.find(|c| c == '.' || c == '[').unwrap_or(field.len());
            let key = &field[..end];
            node = node.get("properties")?.get(key)?;
            rest = &field[end..];
        } else if let Some(idx) = rest.strip_prefix('[') {
            let end = idx.find(']')?;
            let _: usize = idx[..end].parse().ok()?;
            node = node.get("items")?;
            rest = &idx[end + 1..];
        } else {
            return None;
        }
    }
    Some(node)
}
