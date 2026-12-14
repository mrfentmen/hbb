//! delegate_task input validation: tasks=[...] / legacy goal normalisation, per-task output schemas and images.
//!
//! PARITY: tools/delegate_tool_tasks.py @ a6d60ed (162 LOC, ported 1:1
//! except where noted).
//!
//! Batch-only quality gate: placeholder goals (`TODO`, `task N`), unexpanded
//! template markers (`<feature_name>`, `{file path}`), and too-short goals in
//! multi-task fan-outs are rejected with actionable errors. The single-goal
//! form is exempt. Duplicate goals are deliberately accepted (best-of-N /
//! ensemble sampling). A JSON-string `tasks` is recovered, `tasks=[]` means
//! "no batch", per-task `output_schema` / `images` fall back to the top-level
//! value for single-task calls only.
//!
//! DOCUMENTED DIVERGENCES:
//! - Python type names in errors (`dict`, `list`, `str`, `int`, `float`,
//!   `bool`, `NoneType`) are mapped from `serde_json::Value` kinds; JSON
//!   numbers that are integral report `int`, non-integral report `float`.
//! - JSON parse failures report the `serde_json` error text where upstream
//!   interpolates `JSONDecodeError.msg`; the prefix up to the parenthesised
//!   detail is byte-identical.
//! - Python `{value!r}` renders with single quotes; this port wraps the value
//!   in single quotes (`'{v}'`) without Python's quote-switching for values
//!   that themselves contain quotes (no upstream test pins that edge).
//! - A non-string `goal` (e.g. a JSON number) has no `.strip()` in Python and
//!   would raise `AttributeError`; this port treats it as a missing goal
//!   (fail-closed) instead of crashing.
//! - `_coerce_task_schemas` delegates to
//!   [`crate::delegation_output_schema::coerce_output_schema`], so it inherits
//!   that module's documented `jsonschema` degradation seam (meta/instance
//!   validation is a no-op until `jsonschema = "0.33"` is wired).

use regex::Regex;
use serde_json::Value;
use std::sync::LazyLock;

/// Per-task image ceiling: enough for screenshots/mocks while keeping the child's first request small.
pub const MAX_TASK_IMAGES: usize = 8;

/// Batch goals shorter than this (multi-task fan-outs only) are rejected as unexpanded templates.
pub const MIN_BATCH_GOAL_LEN: usize = 10;

static TEMPLATE_MARKER_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"<[A-Za-z][A-Za-z0-9]*(?:[ _-][A-Za-z0-9]+)+>|\{[A-Za-z][A-Za-z0-9]*(?:[ _-][A-Za-z0-9]+)+\}",
    )
    .expect("delegate_tool_tasks template marker regex")
});

/// Python `type(v).__name__` for the JSON value kinds this module reports.
fn python_type_name(v: &Value) -> &'static str {
    match v {
        Value::Array(_) => "list",
        Value::Object(_) => "dict",
        Value::String(_) => "str",
        Value::Bool(_) => "bool",
        Value::Null => "NoneType",
        Value::Number(n) => {
            if n.is_f64() {
                "float"
            } else {
                "int"
            }
        }
    }
}

/// Single-quote wrap mirroring Python `{v!r}` for the simple (quote-free) cases the errors carry.
fn py_repr(s: &str) -> String {
    format!("'{s}'")
}

/// Upstream `" ".join(goal.lower().split())`: lowercase, collapse all whitespace runs to one space.
fn normalized_goal(goal: &str) -> String {
    goal.to_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// `True` for bare `TODO` / `task N` labels (case-insensitive, whitespace-collapsed).
fn is_placeholder_goal(goal: &str) -> bool {
    let norm = normalized_goal(goal);
    if norm == "todo" {
        return true;
    }
    if let Some(rest) = norm.strip_prefix("task") {
        let rest = rest.trim_start();
        return !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit());
    }
    false
}

/// First unexpanded template marker in `goal`, if any.
fn find_template_marker(goal: &str) -> Option<String> {
    TEMPLATE_MARKER_RE
        .find(goal)
        .map(|m| m.as_str().to_string())
}

/// `(parsed_list, None)` for a JSON-array string, `(None, error)` for a bad string, `(None, None)` otherwise.
pub fn recover_tasks_from_json_string(tasks: &Value) -> (Option<Vec<Value>>, Option<String>) {
    let s = match tasks {
        Value::String(s) => s,
        _ => return (None, None),
    };
    let raw = s.trim();
    if raw.is_empty() {
        return (
            None,
            Some("Provide either 'goal' (single task) or 'tasks' (batch).".to_string()),
        );
    }
    let parsed: Value = match serde_json::from_str(raw) {
        Ok(v) => v,
        Err(exc) => {
            return (
                None,
                Some(format!(
                    "tasks must be a JSON array of task objects; received a string that could not be parsed as JSON ({exc})."
                )),
            );
        }
    };
    match parsed {
        Value::Array(items) => (Some(items), None),
        other => (
            None,
            Some(format!(
                "tasks must be a JSON array of task objects; parsed {} instead.",
                python_type_name(&other)
            )),
        ),
    }
}

/// Batch-only quality gate beyond per-task goal presence; actionable error or None.
pub fn validate_batch_tasks(task_list: &[Value]) -> Option<String> {
    for (i, task) in task_list.iter().enumerate() {
        let goal = task
            .get("goal")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        if is_placeholder_goal(&goal) {
            return Some(format!(
                "Task {i} has a placeholder goal ({}). Replace it with a specific, self-contained description of what the subagent should accomplish.",
                py_repr(&goal)
            ));
        }
        if let Some(marker) = find_template_marker(&goal) {
            return Some(format!(
                "Task {i} goal contains an unexpanded template marker ({}). Substitute the real value before calling delegate_task — subagents cannot resolve placeholders.",
                py_repr(&marker)
            ));
        }
        if goal.len() < MIN_BATCH_GOAL_LEN && task_list.len() >= 2 {
            return Some(format!(
                "Task {i} goal is too short ({}). Write a specific, self-contained goal of at least {MIN_BATCH_GOAL_LEN} characters so the subagent knows exactly what to do.",
                py_repr(&goal)
            ));
        }
    }
    None
}

/// `(task_list, None)` from `tasks=[...]` or the legacy single `goal`, else `(None, error)`.
pub fn normalize_task_list(
    goal: &Value,
    context: &Value,
    tasks: &Value,
    output_schema: &Value,
    top_role: &str,
    max_children: usize,
) -> (Option<Vec<Value>>, Option<String>) {
    let (recovered_tasks, tasks_error) = recover_tasks_from_json_string(tasks);
    if let Some(err) = tasks_error {
        return (None, Some(err));
    }
    let mut tasks_value: Value = match recovered_tasks {
        Some(items) => Value::Array(items),
        None => tasks.clone(),
    };
    // Small models emit tasks=[] alongside a single goal: treat as "no batch".
    if matches!(tasks_value, Value::Array(ref a) if a.is_empty()) {
        tasks_value = Value::Null;
    }

    let mut is_batch = false;
    let task_list: Vec<Value> = if let Value::Array(items) = tasks_value.clone() {
        if items.len() > max_children {
            return (
                None,
                Some(format!(
                    "Too many tasks: {} provided, but max_concurrent_children is {max_children}. Either reduce the task count, split into multiple delegate_task calls, or increase delegation.max_concurrent_children in config.yaml.",
                    items.len()
                )),
            );
        }
        is_batch = true;
        items
    } else if matches!(goal, Value::String(s) if !s.trim().is_empty()) {
        let goal_s = goal.as_str().unwrap_or("").to_string();
        let mut entry = serde_json::Map::new();
        entry.insert("goal".to_string(), Value::String(goal_s));
        entry.insert("context".to_string(), context.clone());
        entry.insert("role".to_string(), Value::String(top_role.to_string()));
        if !output_schema.is_null() {
            entry.insert("output_schema".to_string(), output_schema.clone());
        }
        vec![Value::Object(entry)]
    } else {
        return (
            None,
            Some(
                "No tasks provided. Pass tasks=[{goal: '...', context: '...'}, ...] — one entry per subagent (a single task is a one-entry array)."
                    .to_string(),
            ),
        );
    };

    for (i, task) in task_list.iter().enumerate() {
        if !task.is_object() {
            return (
                None,
                Some(format!(
                    "Task {i} must be an object, got {}.",
                    python_type_name(task)
                )),
            );
        }
        let has_goal = task
            .get("goal")
            .and_then(Value::as_str)
            .map(|g| !g.trim().is_empty())
            .unwrap_or(false);
        if !has_goal {
            return (None, Some(format!("Task {i} is missing a 'goal'.")));
        }
    }
    // The single-goal form is exempt from the batch gate (short goals are valid there).
    let batch_error = if is_batch {
        validate_batch_tasks(&task_list)
    } else {
        None
    };
    if let Some(err) = batch_error {
        return (None, Some(err));
    }
    (Some(task_list), None)
}

/// Per-task coerced output schemas. A malformed output_schema fails the whole call before any child spawns.
pub fn coerce_task_schemas(
    task_list: &[Value],
    output_schema: &Value,
) -> (Vec<Option<Value>>, Option<String>) {
    let mut task_schemas: Vec<Option<Value>> = Vec::with_capacity(task_list.len());
    for (i, task) in task_list.iter().enumerate() {
        let mut raw_schema = task.get("output_schema").cloned().unwrap_or(Value::Null);
        if raw_schema.is_null() && task_list.len() == 1 && !output_schema.is_null() {
            raw_schema = output_schema.clone();
        }
        let (coerced, err) =
            crate::delegation_output_schema::coerce_output_schema(raw_schema);
        if let Some(e) = err {
            return (Vec::new(), Some(format!("Task {i} output_schema invalid: {e}")));
        }
        task_schemas.push(coerced);
    }
    (task_schemas, None)
}

/// `(cleaned_list_or_None, None)` for a task's optional `images`, else `(None, error)`.
pub fn normalize_task_images(task: &Value, i: usize) -> (Option<Vec<String>>, Option<String>) {
    let raw = match task.get("images") {
        None => return (None, None),
        Some(v) if v.is_null() => return (None, None),
        Some(v) => v,
    };
    if let Value::String(s) = raw {
        // A bare string is wrapped into a one-entry list (small models emit scalars for arrays).
        if s.trim().is_empty() {
            return (
                None,
                Some(format!(
                    "Task {i} 'images' entries must be non-empty strings (local file paths or http(s) URLs)."
                )),
            );
        }
        return (Some(vec![s.trim().to_string()]), None);
    }
    let list: &Vec<Value> = match raw {
        Value::Array(items) => items,
        _ => {
            return (
                None,
                Some(format!(
                    "Task {i} 'images' must be an array of local file paths or http(s) URLs."
                )),
            );
        }
    };
    let mut cleaned: Vec<String> = Vec::with_capacity(list.len());
    for item in list {
        match item {
            Value::String(s) if !s.trim().is_empty() => cleaned.push(s.trim().to_string()),
            _ => {
                return (
                    None,
                    Some(format!(
                        "Task {i} 'images' entries must be non-empty strings (local file paths or http(s) URLs)."
                    )),
                );
            }
        }
    }
    if cleaned.len() > MAX_TASK_IMAGES {
        return (
            None,
            Some(format!(
                "Task {i} has {} images; the per-task limit is {MAX_TASK_IMAGES}. Trim to the images the child actually needs to see.",
                cleaned.len()
            )),
        );
    }
    if cleaned.is_empty() {
        (None, None)
    } else {
        (Some(cleaned), None)
    }
}

/// Per-task validated image lists; the top-level `images` applies to a single task only.
pub fn coerce_task_images(
    task_list: &[Value],
    images: &Value,
) -> (Vec<Option<Vec<String>>>, Option<String>) {
    let mut task_images: Vec<Option<Vec<String>>> = Vec::with_capacity(task_list.len());
    for (i, task) in task_list.iter().enumerate() {
        let has_own = task.get("images").is_some_and(|v| !v.is_null());
        let effective: Value = if !has_own && task_list.len() == 1 && !images.is_null() {
            let mut merged = task.clone();
            if let Value::Object(ref mut map) = merged {
                map.insert("images".to_string(), images.clone());
            }
            merged
        } else {
            task.clone()
        };
        let (cleaned, err) = normalize_task_images(&effective, i);
        if let Some(e) = err {
            return (Vec::new(), Some(e));
        }
        task_images.push(cleaned);
    }
    (task_images, None)
}
