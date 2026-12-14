//! `delegate_task` model-tool surface (schema, descriptions, dispatch shaping).
//!
//! PARITY: `tools/delegate_task_tool.py` @ a6d60ed (whole module).
//!
//! What is ported 1:1 (observable behavior):
//! - `check_delegate_requirements` (always available, no external requirements).
//! - Static `DELEGATE_TASK_SCHEMA` shape (name, placeholder description,
//!   `tasks` / `action` / `subagent_id` / `message` parameters).
//! - Top-level description builder (orchestration vs restricted variants,
//!   independent vs joined delivery).
//! - Dynamic schema overrides (per-`get_definitions()` rewrite of the
//!   description and `tasks.maxItems`, independent-completions group
//!   handling, backend extra-parameter merge).
//! - `oneshot_delegate_function` (joined variant for one-shot / inline
//!   sessions: live-control params and `group` dropped, delivery paragraph
//!   swapped).
//! - `session_joins_delegation` / `adopt_session_delegation_mode` (inline
//!   vs background decision derived from the session's tools pin).
//! - `_model_background_value` (top-level delegations run detached unless
//!   the caller is an orchestrator subagent) and
//!   `_strip_model_hidden_task_fields` (trusted-config-only task fields).
//! - `compat_args` (kept single-task top-level shape) and `TOOLSET` /
//!   `EMOJI` registration metadata.
//!
//! DOCUMENTED DIVERGENCES (same names as in the module docs):
//! - Config reads are caller-supplied: upstream calls
//!   `agent.subagents.config._get_max_spawn_depth`,
//!   `._get_orchestrator_enabled`, `._get_max_concurrent_children`,
//!   `._get_independent_completions`, and `delegate_tool_config._load_config`
//!   (plus `agent.subagents.routes.schema_extension`) inside the builders.
//!   Here [`DelegationConfig`] carries those four values and
//!   [`build_dynamic_schema_overrides`] takes the backend `extra_params` /
//!   `addendum` explicitly, so this crate never imports the agent loop or
//!   config crates. The string assembly is byte-identical given the same
//!   inputs.
//! - No registry registration and no dispatch: the spawn backend
//!   (`agent.subagents.spawn.delegate_task`) lives outside this crate, and
//!   per O2 tasks 74-75/135/195 delegation stays schema-only until the loop
//!   is real. [`delegate_task_schema`] exists purely as data;
//!   [`execute_delegate_task`] always returns
//!   [`DelegateError::Unavailable`] (typed failure, never a fake success),
//!   mirroring `crate::browser::Browser::execute`.
//! - `registry.compat_args` does not exist in this crate's registry, so
//!   [`COMPAT_ARGS`] is preserved as data for the future dispatch wiring.

use once_cell::sync::Lazy;
use serde_json::{json, Map, Value};

/// Tool name as the model sees it.
pub const TOOL_NAME: &str = "delegate_task";
/// Registry toolset for the delegation surface.
pub const TOOLSET: &str = "delegation";
/// Emoji used at upstream registration.
pub const EMOJI: &str = "🔀";
/// Per-task image ceiling (upstream imports `_MAX_TASK_IMAGES` from
/// `tools/delegate_tool_tasks.py`; value pinned here so the schema stays
/// exact without a cross-module dependency).
pub const MAX_TASK_IMAGES: u64 = 8;
/// Single-task top-level shape kept for old transcripts (upstream
/// `compat_args`). Unadvertised; do not re-add to the schema.
pub const COMPAT_ARGS: &[&str] = &[
    "goal",
    "context",
    "images",
    "max_iterations",
    "output_schema",
    "role",
];
/// Live-control parameters (upstream `_LIVE_CONTROL_PARAMS`).
pub const LIVE_CONTROL_PARAMS: &[&str] = &["action", "subagent_id", "message"];
/// Trusted-config-only task fields stripped from model-supplied tasks
/// (upstream `_MODEL_HIDDEN_TASK_FIELDS`).
pub const MODEL_HIDDEN_TASK_FIELDS: &[&str] = &["acp_command", "acp_args"];

/// Delegation limits read from config upstream; caller-supplied here (see
/// module docs). `max_spawn_depth` + `orchestrator_enabled` derive the
/// orchestration sentence; `max_concurrent_children` sizes `tasks.maxItems`;
/// `independent_completions` toggles the `group` field and delivery text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DelegationConfig {
    pub max_concurrent_children: u64,
    pub max_spawn_depth: u64,
    pub orchestrator_enabled: bool,
    pub independent_completions: bool,
}

/// Delegation failures. The only producible variant today is
/// [`Self::Unavailable`] (no subagent loop exists in this crate).
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum DelegateError {
    /// No spawn backend exists; carries the reason, never a fake summary.
    #[error("delegate_task unavailable: {0}")]
    Unavailable(String),
}

/// Attempt a delegation. Always [`DelegateError::Unavailable`]; `_args` is
/// accepted only so the future call shape is visible.
pub fn execute_delegate_task(_args: &Value) -> Result<Value, DelegateError> {
    Err(DelegateError::Unavailable(
        "no subagent loop exists in this crate; refusing to fake one".to_string(),
    ))
}

/// Delegation has no external requirements — always available.
pub fn check_delegate_requirements() -> bool {
    true
}

/// Independent-completions delivery suffix (upstream `_DELIVERY_INDEPENDENT`).
pub const DELIVERY_INDEPENDENT: &str = ", one message per `group`. Choose at dispatch: if you will respond only once ALL tasks are done, give every task the same `group`; give a task its own `group` only when you will act on its result the moment it lands, because each separate result re-enters alone and costs a turn";
/// Joined delivery suffix (upstream `_DELIVERY_JOINED`).
pub const DELIVERY_JOINED: &str = " (one message per call)";

fn description_delivery() -> String {
    "Sessions without a later-result consumer (including one-shot CLI and cron) join parallel children and return results in this tool call. Otherwise runs in the background: dispatch returns live transcript paths and results re-enter as a new message when subagents finish{delivery}. Background results are delivered only BETWEEN your turns: finish whatever does not depend on them, then give a one-line status and END YOUR TURN. Never wait or poll on transcripts, artifact files, or CI for a child.\n\n".to_string()
}

/// Joined delivery paragraph for one-shot / inline-gateway sessions
/// (upstream `_ONESHOT_DESCRIPTION_DELIVERY`).
pub const ONESHOT_DESCRIPTION_DELIVERY: &str =
    "Parallel children are joined and their results return in this tool call.\n\n";

fn description_head() -> String {
    "Spawn isolated subagents. Each gets its own conversation, terminal session, and toolset, and only its final summary returns to you.\n\n".to_string()
        + &description_delivery()
        + "USE FOR: reasoning-heavy subtasks, work that would flood your context, or independent parallel workstreams.\nDO NOT USE FOR (use these instead):\n- Mechanical multi-step work with no reasoning needed -> execute_code\n- A single tool call -> call the tool directly\n- Tasks needing user interaction -> subagents cannot ask questions\n- Durable work that must survive this session -> cronjob or terminal(background=True, notify=True, persist_on_release=True); /stop, /new, or process exit halts running subagents (whole tree); each returns an 'interrupted' completion with partial output.\n\nRULES:\n- Children know nothing of this conversation: pass everything needed via 'context', including any required output language, tone, or style (e.g. \"respond in Chinese\").\n- Child summaries are SELF-REPORTS, not verified facts: a child claiming \"uploaded successfully\" or \"file written\" may be wrong. For external side effects (uploads, remote writes, publishing), require a verifiable handle (URL, ID, absolute path) and verify it yourself before telling the user the operation succeeded.\n- Children cannot close tracked work: a child asked to close it returns findings instead; the parent applies the transition.\n"
}

/// Shared tail (upstream `_DESCRIPTION_TAIL`).
pub const DESCRIPTION_TAIL: &str = "- Children inherit the parent model unless pinned via delegation.provider / delegation.model in config.yaml.";

/// Build the model-facing description (upstream
/// `_build_top_level_description`): only guidance stated nowhere else in the
/// schema. `orchestration_available` mirrors
/// `_get_max_spawn_depth() >= 2 && _get_orchestrator_enabled()` (upstream
/// `except Exception` degrades to `false`; callers pass `false` then).
pub fn build_top_level_description(config: &DelegationConfig) -> String {
    let delivery = if config.independent_completions {
        DELIVERY_INDEPENDENT
    } else {
        DELIVERY_JOINED
    };
    let head = description_head().replace("{delivery}", delivery);
    let restrictions = if config.max_spawn_depth >= 2 && config.orchestrator_enabled {
        format!(
            "- Children cannot call clarify, memory, or cronjob.\n- Children can themselves delegate while depth remains (max_spawn_depth={}); the runtime derives this from depth automatically.\n",
            config.max_spawn_depth
        )
    } else {
        "- Children cannot call delegate_task, clarify, memory, or cronjob.\n".to_string()
    };
    head + &restrictions + DESCRIPTION_TAIL
}

fn task_item_properties() -> Map<String, Value> {
    let mut map = Map::new();
    map.insert(
        "goal".to_string(),
        json!({
            "type": "string",
            "description": "What this subagent should accomplish. Be specific and self-contained.",
        }),
    );
    map.insert(
        "context".to_string(),
        json!({
            "type": "string",
            "description": "Background THIS child needs: file paths, error messages, constraints. Each child sees only its own context — repeat shared background in every task that needs it.",
        }),
    );
    map.insert(
        "output_schema".to_string(),
        json!({
            "type": "object",
            "description": "JSON Schema this child's final answer must validate against (told to the child up front; parent validates with one bounded correction retry; result gains schema_valid, plus schema_errors on failure — the child's raw text is still returned as summary, never discarded). Keep it forgiving — require only fields you will read.",
        }),
    );
    map.insert(
        "images".to_string(),
        json!({
            "type": "array",
            "description": "Images this child must SEE: local file paths or http(s) URLs — e.g. a screenshot the user sent, a design mock, a chart. Vision-capable children receive the pixels on their first turn; non-vision children get path hints for vision_analyze. Text files do NOT belong here — put paths in 'context' instead.",
            "items": {"type": "string"},
            "maxItems": MAX_TASK_IMAGES,
        }),
    );
    map.insert(
        "group".to_string(),
        json!({
            "type": "string",
            "description": "Result-delivery bucket. Tasks sharing a group return together in ONE message once all of them finish; a task with its own group returns alone when it finishes. Does not order execution; if B needs A's output, dispatch B after A returns.",
        }),
    );
    map
}

/// Static schema (upstream `DELEGATE_TASK_SCHEMA`). The description is a
/// placeholder: the live text is built per `get_definitions()` call by
/// [`build_dynamic_schema_overrides`].
pub static DELEGATE_TASK_SCHEMA: Lazy<Value> = Lazy::new(|| {
    json!({
        "name": TOOL_NAME,
        "description": "Spawn one or more subagents in isolated contexts. Description is rebuilt at every get_definitions() call to reflect the user's current delegation limits.",
        "parameters": {
            "type": "object",
            "properties": {
                "tasks": {
                    "type": "array",
                    "minItems": 1,
                    "items": {
                        "type": "object",
                        "properties": task_item_properties(),
                        "required": ["goal"],
                    },
                    "description": "One entry per subagent; several run in parallel. The user sets the entry limit with delegation.max_concurrent_children. Required when spawning.",
                },
                "action": {
                    "type": "string",
                    "description": "Live control of running children: 'list' = ids/goals/status/transcripts; 'steer' = queue course-correction text into one child without stopping it; 'stop' = end one child early (partial result still returns); 'continue' = give a FINISHED child a follow-up: it resumes its own conversation and returns like a spawn. Control actions return immediately; tasks are ignored unless spawning.",
                    "enum": ["spawn", "list", "steer", "stop", "continue"],
                    "default": "spawn",
                },
                "subagent_id": {
                    "type": "string",
                    "description": "Required for action='steer'/'stop'/'continue' (ids from the spawn response or action='list').",
                },
                "message": {
                    "type": "string",
                    "description": "Required for action='steer': the course correction, delivered to the child as a user message after its current tool calls. Be directive and specific. For 'continue': the child's next instruction.",
                },
            },
            "required": [],
        },
    })
});

/// Clone the static schema.
pub fn delegate_task_schema() -> Value {
    DELEGATE_TASK_SCHEMA.clone()
}

/// Per-call schema overrides (upstream `_build_dynamic_schema_overrides`):
/// every `get_definitions()` pass rewrites the description to the user's
/// actual limits. `extra_task_properties` / `addendum` are the active
/// delegation provider's per-task parameters and guidance (none for the
/// built-in default). Never mutates the static schema.
pub fn build_dynamic_schema_overrides(
    config: &DelegationConfig,
    extra_task_properties: Option<&Value>,
    addendum: &str,
) -> Value {
    let mut params = DELEGATE_TASK_SCHEMA["parameters"].clone();
    let empty_props = json!({});
    let base_props = params
        .get("properties")
        .and_then(Value::as_object)
        .unwrap_or(empty_props.as_object().expect("empty object"));
    let mut props = base_props.clone();
    let mut tasks = props
        .get("tasks")
        .cloned()
        .unwrap_or(json!({"type": "array"}));
    if let Some(obj) = tasks.as_object_mut() {
        obj.insert(
            "maxItems".to_string(),
            Value::from(config.max_concurrent_children),
        );
        let mut items = obj
            .get("items")
            .cloned()
            .unwrap_or(json!({"type": "object"}));
        if let Some(items_obj) = items.as_object_mut() {
            if config.independent_completions {
                items_obj.insert(
                    "required".to_string(),
                    json!(["goal", "group"]),
                );
            } else {
                let item_props = items_obj
                    .get("properties")
                    .and_then(Value::as_object)
                    .cloned()
                    .unwrap_or_default();
                let mut filtered = Map::new();
                for (k, v) in item_props {
                    if k != "group" {
                        filtered.insert(k, v);
                    }
                }
                items_obj.insert("properties".to_string(), Value::Object(filtered));
            }
            if let Some(extra) = extra_task_properties {
                if let Some(extra_obj) = extra.as_object() {
                    if !extra_obj.is_empty() {
                        let mut merged = items_obj
                            .get("properties")
                            .and_then(Value::as_object)
                            .cloned()
                            .unwrap_or_default();
                        for (k, v) in extra_obj {
                            merged.insert(k.clone(), v.clone());
                        }
                        items_obj.insert("properties".to_string(), Value::Object(merged));
                    }
                }
            }
        }
        obj.insert("items".to_string(), items);
    }
    props.insert("tasks".to_string(), tasks);
    params
        .as_object_mut()
        .expect("parameters object")
        .insert("properties".to_string(), Value::Object(props));
    let mut description = build_top_level_description(config);
    if !addendum.is_empty() {
        description.push('\n');
        description.push_str(addendum);
    }
    json!({"description": description, "parameters": params})
}

/// Joined-variant definition for a one-shot or inline-gateway session
/// (upstream `oneshot_delegate_function`): children join inside the call, so
/// live control and `group` never apply and the background-delivery paragraph
/// never appears. The handler still accepts those arguments.
pub fn oneshot_delegate_function(function: &Value) -> Value {
    let mut out = function.clone();
    if let Some(desc) = out.get("description").and_then(Value::as_str) {
        let mut replaced = desc.to_string();
        for delivery in [DELIVERY_INDEPENDENT, DELIVERY_JOINED] {
            let from = description_delivery().replace("{delivery}", delivery);
            replaced = replaced.replace(&from, ONESHOT_DESCRIPTION_DELIVERY);
        }
        if let Some(obj) = out.as_object_mut() {
            obj.insert("description".to_string(), Value::from(replaced));
        }
    }
    let Some(params) = out.get("parameters").cloned() else {
        return out;
    };
    let Some(props) = params.get("properties").and_then(Value::as_object) else {
        return out;
    };
    let mut kept = Map::new();
    for (k, v) in props {
        if !LIVE_CONTROL_PARAMS.contains(&k.as_str()) {
            kept.insert(k.clone(), v.clone());
        }
    }
    if let Some(tasks) = kept.get("tasks").cloned() {
        if let Some(tasks_obj) = tasks.as_object() {
            let mut tasks = tasks_obj.clone();
            if let Some(items) = tasks.get("items").cloned() {
                if let Some(items_obj) = items.as_object() {
                    let mut items = items_obj.clone();
                    if let Some(item_props) = items.get("properties").and_then(Value::as_object) {
                        let mut filtered = Map::new();
                        for (k, v) in item_props {
                            if k != "group" {
                                filtered.insert(k.clone(), v.clone());
                            }
                        }
                        items.insert("properties".to_string(), Value::Object(filtered));
                    }
                    if let Some(required) = items.get("required").and_then(Value::as_array) {
                        let kept_req: Vec<Value> = required
                            .iter()
                            .filter(|v| v.as_str() != Some("group"))
                            .cloned()
                            .collect();
                        items.insert("required".to_string(), Value::Array(kept_req));
                    }
                    tasks.insert("items".to_string(), Value::Object(items));
                }
            }
            kept.insert("tasks".to_string(), Value::Object(tasks));
        }
    }
    if let Some(obj) = out.as_object_mut() {
        let mut params_obj = params.as_object().cloned().unwrap_or_default();
        params_obj.insert("properties".to_string(), Value::Object(kept));
        obj.insert("parameters".to_string(), Value::Object(params_obj));
    }
    out
}

/// Whether `tools` pins the joined variant (upstream
/// `session_joins_delegation`). Dispatch follows the schema bytes the
/// session carries: a config change can never leave the model reading
/// background delivery while children join, or the reverse. One-shot
/// sessions keep their own fallback and report `false` here.
pub fn session_joins_delegation(tools: &[Value], is_oneshot_session: bool) -> bool {
    if is_oneshot_session {
        return false;
    }
    tools.iter().any(|tool| {
        let function = tool.get("function");
        match function {
            Some(f) => {
                f.get("name").and_then(Value::as_str) == Some(TOOL_NAME)
                    && f.get("description")
                        .and_then(Value::as_str)
                        .is_some_and(|d| d.contains(ONESHOT_DESCRIPTION_DELIVERY))
            }
            None => false,
        }
    })
}

/// Re-freeze the inline decision from the session's tools pin (upstream
/// `adopt_session_delegation_mode`). Returns the value the agent should
/// store as `agent._delegation_inline`; `false` when the session carries no
/// `delegate_task` definition.
pub fn adopt_session_delegation_mode(tools: &[Value], is_oneshot_session: bool) -> Option<bool> {
    let carries = tools.iter().any(|tool| {
        tool.get("function")
            .and_then(|f| f.get("name"))
            .and_then(Value::as_str)
            == Some(TOOL_NAME)
    });
    if carries {
        Some(session_joins_delegation(tools, is_oneshot_session))
    } else {
        None
    }
}

/// Background flag for the model-facing dispatch path (upstream
/// `_model_background_value`). Top-level delegations always run detached —
/// for single tasks and fan-out batches alike — except under an orchestrator
/// subagent (`delegate_depth > 0`), which needs its workers' results within
/// its own turn. `None` (no parent / unknown depth) dispatches detached.
pub fn model_background_value(delegate_depth: Option<u64>) -> bool {
    !matches!(delegate_depth, Some(depth) if depth > 0)
}

/// Drop trusted-config-only task fields from model-supplied tasks (upstream
/// `_strip_model_hidden_task_fields`). Returns the same value back when
/// nothing changes shape.
pub fn strip_model_hidden_task_fields(tasks: Value) -> Value {
    let Some(items) = tasks.as_array() else {
        return tasks;
    };
    if !items.iter().any(|t| {
        t.as_object().is_some_and(|map| {
            MODEL_HIDDEN_TASK_FIELDS
                .iter()
                .any(|k| map.contains_key(*k))
        })
    }) {
        return tasks;
    }
    Value::Array(
        items
            .iter()
            .map(|t| {
                if let Some(map) = t.as_object() {
                    let mut kept = Map::new();
                    for (k, v) in map {
                        if !MODEL_HIDDEN_TASK_FIELDS.contains(&k.as_str()) {
                            kept.insert(k.clone(), v.clone());
                        }
                    }
                    Value::Object(kept)
                } else {
                    t.clone()
                }
            })
            .collect(),
    )
}
