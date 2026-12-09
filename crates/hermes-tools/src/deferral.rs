//! Progressive tool disclosure: the tool_search / tool_describe / tool_call bridge.
//!
//! PARITY: tools/deferral.py @ a6d60ed (1019 LOC, ported 1:1 for observable
//! behavior; same module docstring contract: core tools in
//! `_HERMES_CORE_TOOLS` and session-gated GUI toolsets never defer unless
//! named in `defer`; ANY deferrable tool activates the bridge; the catalog is
//! rebuilt from live tool-defs per assembly; bridge calls route through the
//! registry dispatch).
//!
//! SCOPE OF THIS PORT (no new dependencies):
//! - Config parsing, classification, token math, bridge schemas, batch-entry
//!   normalization, scope errors, and underlying-call resolution are real.
//! - `validate_deferred_call_args` performs the required-field probe against
//!   the served/registered schema and fails open otherwise. The full
//!   jsonschema pass (coercion via `tools.arg_coercion`, `jsonschema`
//!   `best_match`) has no Rust validator dependency here; when everything
//!   present passes the required probe the call dispatches, matching the
//!   fail-open contract.
//! - `assemble_tool_defs` emits the bare bridge (tier 2, no embedded
//!   listing). The budgeted per-tool listing (`build_catalog_listing_with_form`)
//!   lives in the `tool_search_catalog` lane, not yet ported; callers that
//!   hold a listing embed it via [`bridge_tool_schemas`].
//! - `dispatch_tool_search` / `dispatch_tool_describe` (BM25 retrieval,
//!   connector remotes, metrics) live in the catalog/connectors lanes.
//!   [`string_list_arg`] ports their shared argument gate byte-for-byte.
//! - `load_config` / `scoped_deferrable_names` read `hermes_cli.config` (not
//!   ported); [`default_defer_tools`] carries the curated set from
//!   `DEFAULT_CONFIG["tools"]["tool_search"]["defer"]` so behavior matches
//!   the default session.
//!
//! DOCUMENTED DIVERGENCES:
//! - JSON error text for malformed `calls`/`arguments` envelopes keeps the
//!   upstream shape; the parser detail comes from serde_json, not CPython's
//!   `json.JSONDecodeError`.
//! - `resolve_underlying_call` returns [`UnderlyingCall`] instead of a
//!   `(name, args, error)` tuple; the three outcomes (single tool,
//!   connector batch sentinel, error string) are unchanged.

use std::collections::HashSet;

use serde_json::{json, Value};

/// Model-visible bridge tool names.
pub const TOOL_SEARCH_NAME: &str = "tool_search";
/// Model-visible bridge tool name.
pub const TOOL_DESCRIBE_NAME: &str = "tool_describe";
/// Model-visible bridge tool name.
pub const TOOL_CALL_NAME: &str = "tool_call";
/// Every bridge tool name; bridge tools never defer and cannot be `tool_call` targets.
pub const BRIDGE_TOOL_NAMES: [&str; 3] = [TOOL_SEARCH_NAME, TOOL_DESCRIBE_NAME, TOOL_CALL_NAME];
/// Planner sentinel for a connector-only batch (not a callable tool).
pub const CONNECTOR_BATCH_SENTINEL: &str = "connectors__execute";
/// Prefix marking hosted connector tool names.
pub const CONNECTOR_NAME_PREFIX: &str = "connectors__";
/// Token estimate rule: chars / 4 (order-of-magnitude precision suffices).
pub const CHARS_PER_TOKEN: f64 = 4.0;
/// One bridge call fans out to at most 7 gateway searches (HTTP 502 past that).
pub const MAX_QUERIES_PER_CALL: usize = 7;
/// At most 10 schemas per `tool_describe` call.
pub const MAX_DESCRIBE_NAMES_PER_CALL: usize = 10;
/// Echo cap for the first entry restated in [`local_batch_error`].
pub const ECHO_ARGS_MAX_CHARS: usize = 1500;

/// Curated default defer set (`DEFAULT_CONFIG["tools"]["tool_search"]["defer"]`).
/// An explicit `defer` list replaces this wholesale; `[]` keeps everything eager.
pub const DEFAULT_DEFERRED_TOOLS: &[&str] = &[
    "computer_use",
    "session_search",
    "image_generate",
    "todo_list",
    "process_manage",
    "cronjob_manage",
    "browser_vault",
    "text_to_speech",
    "manage_connections",
    "drive_preview",
    "gui_tour",
    "desktop_preview",
    "annotate_preview",
    "manage_catalog",
    "show_tip",
    "desktop_project",
    "close_terminal",
    "set_theme",
    "read_terminal",
    "read_window_below",
    "focus_pane",
];

/// Static core list (`tools/toolsets.py::_HERMES_CORE_TOOLS`): never defers.
pub const HERMES_CORE_TOOLS: &[&str] = &[
    "web_search",
    "web_extract",
    "terminal",
    "process_manage",
    "read_file",
    "write_file",
    "patch",
    "search_files",
    "vision_analyze",
    "image_generate",
    "skills_list",
    "skill_view",
    "skill_manage",
    "browser_exec",
    "browser_cdp",
    "browser_dialog",
    "browser_vault",
    "text_to_speech",
    "todo_list",
    "memory",
    "session_search",
    "clarify",
    "execute_code",
    "delegate_task",
    "cronjob_manage",
    "kanban_show",
    "kanban_list",
    "kanban_complete",
    "kanban_block",
    "kanban_request_review",
    "kanban_request_changes",
    "kanban_heartbeat",
    "kanban_comment",
    "kanban_create",
    "kanban_link",
    "kanban_unblock",
    "kanban_attach",
    "kanban_attach_url",
    "kanban_attachments",
    "computer_use",
    "manage_connections",
];

/// Toolsets resolved per session surface, never by process env
/// (`CLIENT_SURFACE_TOOLSETS | TOOLSET_SESSION_PLATFORMS.keys()` =
/// `project, desktop_ui, catalog, onboarding`).
pub const DIRECT_SURFACE_TOOLSETS: &[&str] = &["project", "desktop_ui", "catalog", "onboarding"];

/// The curated default defer set as owned strings.
pub fn default_defer_tools() -> HashSet<String> {
    DEFAULT_DEFERRED_TOOLS.iter().map(|s| s.to_string()).collect()
}

/// Prefix match only; malformed names are rejected by the name parser.
pub fn is_connector_name(name: &str) -> bool {
    name.starts_with(CONNECTOR_NAME_PREFIX)
}

/// True for any of the three bridge tool names.
pub fn is_bridge_tool(name: &str) -> bool {
    BRIDGE_TOOL_NAMES.contains(&name)
}

fn is_core_tool(name: &str) -> bool {
    HERMES_CORE_TOOLS.contains(&name)
}

/// Resolved, validated tool-search config for a single assembly.
#[derive(Debug, Clone)]
pub struct ToolSearchConfig {
    /// "auto" | "on" | "off" — "auto" is an alias of "on" today.
    pub enabled: String,
    /// Listing budget as % of context; gates listing size, never activation.
    pub threshold_pct: f64,
    pub search_default_limit: i64,
    pub max_search_limit: i64,
    /// "auto" | "on" = embed the manifest when it fits; "off" = bare bridge.
    pub listing: String,
    pub listing_max_tokens: i64,
    /// None = curated default; an explicit list replaces it wholesale.
    pub defer_tools: Option<HashSet<String>>,
}

impl Default for ToolSearchConfig {
    fn default() -> Self {
        Self::from_raw(&Value::Null)
    }
}

impl ToolSearchConfig {
    /// Names deferred under this config (curated default when unset).
    pub fn effective_defer_tools(&self) -> HashSet<String> {
        self.defer_tools.clone().unwrap_or_else(default_defer_tools)
    }

    /// Build from a raw config value: dict, legacy bool, or null. Every
    /// field is clamped and unknown values fall back to safe defaults — a
    /// config typo must not break the agent.
    pub fn from_raw(raw: &Value) -> Self {
        // Legacy bool / None: False pins "off", anything else is "auto".
        if !raw.is_object() {
            let enabled = if raw == &Value::Bool(false) {
                "off".to_string()
            } else {
                "auto".to_string()
            };
            return Self {
                enabled,
                threshold_pct: 5.0,
                search_default_limit: 5,
                max_search_limit: 25,
                listing: "auto".to_string(),
                listing_max_tokens: 4000,
                defer_tools: None,
            };
        }
        let map = raw.as_object().expect("object");
        let get = |key: &str| map.get(key);
        let max_search_limit = clamped_int(get("max_search_limit"), 25, 1, 50);
        let defer_raw = get("defer");
        let defer_tools = match defer_raw {
            None => None,
            Some(Value::Array(items)) => Some(
                items
                    .iter()
                    .filter_map(|v| v.as_str())
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect(),
            ),
            Some(_) => None,
        };
        Self {
            enabled: tri_state(get("enabled").unwrap_or(&Value::String("auto".to_string()))),
            threshold_pct: safe_float(get("threshold_pct"), 5.0).clamp(0.0, 100.0),
            search_default_limit: clamped_int(
                get("search_default_limit"),
                5,
                1,
                max_search_limit,
            ),
            max_search_limit,
            listing: tri_state(get("listing").unwrap_or(&Value::String("auto".to_string()))),
            listing_max_tokens: clamped_int(get("listing_max_tokens"), 4000, 200, 60000),
            defer_tools,
        }
    }
}

/// Normalize an auto/on/off setting (bool-ish aliases accepted).
pub fn tri_state(value: &Value) -> String {
    let text = match value {
        Value::Bool(true) => "true".to_string(),
        Value::Bool(false) => "false".to_string(),
        Value::Number(n) => n.to_string(),
        Value::String(s) => s.clone(),
        _ => String::new(),
    };
    let text = text.trim().to_lowercase();
    match text.as_str() {
        "true" | "1" | "yes" | "on" => "on".to_string(),
        "false" | "0" | "no" | "off" => "off".to_string(),
        "auto" => "auto".to_string(),
        _ => "auto".to_string(),
    }
}

fn value_to_i64(value: &Value) -> Option<i64> {
    match value {
        Value::Number(n) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)),
        Value::String(s) => s.trim().parse::<i64>().ok(),
        Value::Bool(true) => Some(1),
        Value::Bool(false) => Some(0),
        _ => None,
    }
}

/// `int(value)` (or fallback when unparseable) clamped to `[lo, hi]`.
pub fn clamped_int(value: Option<&Value>, fallback: i64, lo: i64, hi: i64) -> i64 {
    value
        .and_then(value_to_i64)
        .unwrap_or(fallback)
        .clamp(lo, hi)
}

/// `float(value)` or fallback.
pub fn safe_float(value: Option<&Value>, fallback: f64) -> f64 {
    match value {
        Some(Value::Number(n)) => n.as_f64().unwrap_or(fallback),
        Some(Value::String(s)) => s.trim().parse::<f64>().unwrap_or(fallback),
        Some(Value::Bool(true)) => 1.0,
        Some(Value::Bool(false)) => 0.0,
        _ => fallback,
    }
}

/// Function name of one tool-def (`""` when nameless).
pub fn fn_name(tool_def: &Value) -> &str {
    tool_def
        .get("function")
        .and_then(|f| f.get("name"))
        .and_then(Value::as_str)
        .unwrap_or("")
}

/// Toolset carrying a registered tool, if any (unregistered never defers).
fn registry_toolset(name: &str) -> Option<String> {
    crate::registry::registry().get_toolset_for_tool(name)
}

/// True when a tool is eligible for deferral: named in `defer_tools`
/// (curated set or user override), OR an MCP tool, OR neither core nor a
/// session-gated GUI surface. Bridge names never defer.
pub fn is_deferrable_tool_name(name: &str, defer_tools: &HashSet<String>) -> bool {
    if is_bridge_tool(name) {
        return false;
    }
    if defer_tools.contains(name) {
        return true;
    }
    if is_core_tool(name) {
        return false;
    }
    match registry_toolset(name) {
        None => false,
        Some(toolset) => {
            toolset.starts_with("mcp-") || !DIRECT_SURFACE_TOOLSETS.contains(&toolset.as_str())
        }
    }
}

/// Every tool name in the session's tool-defs — what the session can reach.
pub fn session_tool_names(tool_defs: &[Value]) -> HashSet<String> {
    tool_defs
        .iter()
        .map(fn_name)
        .filter(|n| !n.is_empty())
        .map(str::to_string)
        .collect()
}

/// Split tool-defs into (visible, deferrable); bridge tools are dropped
/// (re-added after classification).
pub fn classify_tools(
    tool_defs: &[Value],
    defer_tools: &HashSet<String>,
) -> (Vec<Value>, Vec<Value>) {
    let mut visible = Vec::new();
    let mut deferrable = Vec::new();
    for td in tool_defs {
        let name = fn_name(td);
        if is_bridge_tool(name) {
            continue;
        }
        if is_deferrable_tool_name(name, defer_tools) {
            deferrable.push(td.clone());
        } else {
            visible.push(td.clone());
        }
    }
    (visible, deferrable)
}

/// Token cost via the chars/4 rule (order-of-magnitude precision suffices).
pub fn estimate_tokens_from_schemas(tool_defs: &[Value]) -> u64 {
    let chars: usize = tool_defs
        .iter()
        .map(|td| {
            serde_json::to_string(td)
                .map(|s| s.len())
                .unwrap_or_else(|_| td.to_string().len())
        })
        .sum();
    ((chars as f64) / CHARS_PER_TOKEN).ceil() as u64
}

/// `"off"` never activates; `"on"`/`"auto"` activate whenever any deferrable
/// tool exists (`connections_granted` covers the connectors-only session).
pub fn should_activate(
    config: &ToolSearchConfig,
    deferrable_tokens: u64,
    connections_granted: bool,
) -> bool {
    if config.enabled == "off" {
        return false;
    }
    deferrable_tokens > 0 || connections_granted
}

/// `min(listing_max_tokens, threshold_pct% of context)`; unknown context
/// uses a 10K percentage leg (5% of a typical 200K window).
pub fn listing_token_budget(config: &ToolSearchConfig, context_length: Option<u64>) -> u64 {
    let pct_leg = match context_length {
        Some(n) if n > 0 => (n as f64 * (config.threshold_pct / 100.0)) as u64,
        _ => 10_000,
    };
    std::cmp::min(config.listing_max_tokens.max(0) as u64, pct_leg)
}

fn bridge_schema(name: &str, description: String, properties: Value, required: Vec<&str>) -> Value {
    json!({
        "type": "function",
        "function": {
            "name": name,
            "description": description,
            "parameters": {
                "type": "object",
                "properties": properties,
                "required": required,
            }
        }
    })
}

const CONNECTIONS_HINT: &str = " Searches also cover the user's connected app accounts, whose tools are hosted and so never listed here (results named `connectors__<app>__<tool>`); `manage_connections` checks or connects an account and installs MCP servers.";

/// tool_search bridge description with the listing embedded (framing per
/// `listing_form`). `connections_granted` adds the one sentence tying
/// `connectors__` names to `manage_connections`.
pub fn search_description(
    deferred_count: usize,
    listing: Option<&str>,
    listing_form: &str,
    connections_granted: bool,
) -> String {
    let mut desc = if deferred_count > 0 {
        format!("Search {deferred_count} additional tools that are loaded on demand. ")
    } else {
        "Search remote connector tools (email, calendars, issue trackers, and more). "
            .to_string()
    };
    desc.push_str(
        "Send one query per capability you need; returns matching tool names and descriptions. \
         Then `tool_describe` loads schemas and `tool_call` invokes. \
         Tools already in your tool list need no search.",
    );
    if connections_granted {
        desc.push_str(CONNECTIONS_HINT);
    }
    let Some(listing) = listing else {
        return desc;
    };
    if listing_form == "groups" {
        desc.push_str(
            "\n\nThe servers below are connected and their tools ARE available through this bridge. \
             For any request in these domains, search here FIRST — do not claim the capability is \
             unavailable and do not substitute a generic tool (terminal/browser) without \
             searching.\n\n",
        );
        desc.push_str(listing);
        return desc;
    }
    desc.push_str(
        "\n\nEvery tool listed below exists: never call it unavailable, and go straight to \
         `tool_describe` when you see the exact name.",
    );
    if listing_form == "mixed" {
        desc.push_str(
            " For servers marked 'names not listed', the tools exist too — find them with \
             `tool_search` before concluding anything is missing.",
        );
    }
    desc.push_str("\n\n");
    desc.push_str(listing);
    desc
}

/// Bridge tool schemas injected in place of deferred tools; short on purpose —
/// every byte is paid every turn. `listing` embeds into tool_search; per-tool
/// forms say "skip search when you see the exact name", "groups" says search
/// is mandatory.
pub fn bridge_tool_schemas(
    deferred_count: usize,
    listing: Option<&str>,
    listing_form: &str,
    connections_granted: bool,
) -> Vec<Value> {
    vec![
        bridge_schema(
            TOOL_SEARCH_NAME,
            search_description(deferred_count, listing, listing_form, connections_granted),
            json!({
                "queries": {
                    "type": "array",
                    "items": {"type": "string"},
                    "description": "One query per capability: service + action + object keywords (e.g. ['gmail send email', 'github create issue']), never a question; every word must match tool text. Searched in parallel.",
                },
                "limit": {
                    "type": "integer",
                    "description": "Max matches per query (default 5).",
                },
            }),
            vec!["queries"],
        ),
        bridge_schema(
            TOOL_DESCRIBE_NAME,
            format!(
                "Load the full JSON schemas for tools returned by `{TOOL_SEARCH_NAME}`. \
                 Required before `{TOOL_CALL_NAME}` if a tool's parameters are unknown. \
                 Batch every schema you need into one call."
            ),
            json!({
                "names": {
                    "type": "array",
                    "items": {"type": "string"},
                    "description": "Exact tool names (as returned by tool_search). A single string is accepted and treated as one name.",
                },
            }),
            vec!["names"],
        ),
        bridge_schema(
            TOOL_CALL_NAME,
            format!(
                "Invoke deferred tools: `calls` is an array of {{name, arguments}}, one entry per \
                 invocation (batch independent calls; results come back in order). Arguments match \
                 the schema from `{TOOL_DESCRIBE_NAME}`; approvals and hooks apply as usual."
            ),
            json!({
                "calls": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "properties": {
                            "name": {"type": "string", "description": "Exact tool name to invoke."},
                            "arguments": {"type": "object", "description": "Arguments matching the tool schema."},
                        },
                        "required": ["name", "arguments"],
                    },
                    "description": "One or more independent deferred tool invocations.",
                },
            }),
            vec!["calls"],
        ),
    ]
}

/// Outcome of one assembly (tests and observability).
#[derive(Debug, Clone)]
pub struct AssemblyResult {
    pub tool_defs: Vec<Value>,
    pub activated: bool,
    pub deferred_count: usize,
    pub deferred_tokens: u64,
    pub threshold_tokens: u64,
    /// 0 = passthrough; 1 = bridge + per-tool listing; 2 = bare bridge.
    /// This port emits 0 or 2: the tier-1 listing builder lives in the
    /// `tool_search_catalog` lane (see module docs).
    pub tier: u32,
    /// "none" until the catalog lane supplies a listing.
    pub listing_form: String,
}

/// Tool-defs the model should see: passthrough when inactive, else deferrable
/// tools replaced by the three bridge tools. Idempotent — existing bridge
/// tools are stripped first. `connections_granted` marks a session whose
/// tool-defs carry hosted connector scope.
pub fn assemble_tool_defs(
    tool_defs: &[Value],
    context_length: Option<u64>,
    config: &ToolSearchConfig,
    connections_granted: bool,
) -> AssemblyResult {
    let incoming: Vec<Value> = tool_defs
        .iter()
        .filter(|td| !is_bridge_tool(fn_name(td)))
        .cloned()
        .collect();
    let defer_tools = config.effective_defer_tools();
    let (visible, deferrable) = classify_tools(&incoming, &defer_tools);
    if deferrable.is_empty() {
        if should_activate(config, 0, connections_granted) {
            return AssemblyResult {
                tool_defs: [incoming, bridge_tool_schemas(0, None, "", connections_granted)]
                    .concat(),
                activated: true,
                deferred_count: 0,
                deferred_tokens: 0,
                threshold_tokens: 0,
                tier: 2,
                listing_form: "none".to_string(),
            };
        }
        return AssemblyResult {
            tool_defs: incoming,
            activated: false,
            deferred_count: 0,
            deferred_tokens: 0,
            threshold_tokens: 0,
            tier: 0,
            listing_form: "none".to_string(),
        };
    }
    let deferrable_tokens = estimate_tokens_from_schemas(&deferrable);
    if !should_activate(config, deferrable_tokens, false) {
        return AssemblyResult {
            tool_defs: incoming,
            activated: false,
            deferred_count: deferrable.len(),
            deferred_tokens: deferrable_tokens,
            threshold_tokens: context_length
                .map(|n| (n as f64 * (config.threshold_pct / 100.0)) as u64)
                .unwrap_or(0),
            tier: 0,
            listing_form: "none".to_string(),
        };
    }
    let listing_budget = listing_token_budget(config, context_length);
    let bridge = bridge_tool_schemas(deferrable.len(), None, "none", connections_granted);
    AssemblyResult {
        tool_defs: [visible, bridge].concat(),
        activated: true,
        deferred_count: deferrable.len(),
        deferred_tokens: deferrable_tokens,
        threshold_tokens: listing_budget,
        tier: 2,
        listing_form: "none".to_string(),
    }
}

/// Cap a record description, marking the cut so it reads as deliberate.
pub fn clip_description(text: &str, cap: usize) -> String {
    if text.chars().count() <= cap {
        return text.to_string();
    }
    let cut: String = text.chars().take(cap).collect();
    format!("{cut}…")
}

/// Read a list-of-strings bridge argument -> `(items, error_json)`. A bare
/// string (a common model slip) is a one-item list; rejects non-lists,
/// all-blank lists, and more than `max_items`.
pub fn string_list_arg(
    args: &Value,
    key: &str,
    dedupe: bool,
    max_items: usize,
    retry_hint: &str,
) -> (Option<Vec<String>>, Option<String>) {
    let raw = args.get(key);
    let raw_list: Vec<Value> = match raw {
        Some(Value::String(s)) => vec![Value::String(s.clone())],
        Some(Value::Array(items)) => items.clone(),
        _ => {
            return (
                None,
                Some(crate::registry::tool_error(
                    format!("{key} is required and must be an array of strings"),
                    &[],
                )),
            );
        }
    };
    let mut out = Vec::new();
    for item in &raw_list {
        let text = match item {
            Value::String(s) => s.trim().to_string(),
            Value::Number(_) | Value::Bool(_) => {
                item.to_string().trim_matches('"').trim().to_string()
            }
            _ => String::new(),
        };
        if text.is_empty() {
            continue;
        }
        if !dedupe || !out.contains(&text) {
            out.push(text);
        }
    }
    if out.is_empty() {
        return (
            None,
            Some(crate::registry::tool_error(
                format!("{key} is required and must contain at least one non-empty string"),
                &[],
            )),
        );
    }
    if out.len() > max_items {
        return (
            None,
            Some(crate::registry::tool_error(
                format!("too many {key}: {} > max {max_items}. {retry_hint}", out.len()),
                &[],
            )),
        );
    }
    (Some(out), None)
}

/// One normalized `tool_call` entry.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolCallEntry {
    pub name: String,
    pub arguments: Value,
}

fn parse_args_object(raw_args: &Value) -> Result<Value, String> {
    match raw_args {
        Value::Null => Ok(json!({})),
        Value::String(s) if s.trim().is_empty() => Ok(json!({})),
        Value::String(s) => serde_json::from_str(s).map_err(|e| e.to_string()),
        Value::Object(_) => Ok(raw_args.clone()),
        _ => Err("must be an object".to_string()),
    }
}

/// Normalize `tool_call` arguments into a `calls[]` list of entries.
///
/// Accepts the advertised batch shape `{"calls": [...]}` and, tolerantly,
/// the legacy single shape `{"name": ..., "arguments": ...}` (one call is a
/// batch of one). Each entry's `arguments` is coerced to a dict (JSON strings
/// parsed, `None` -> `{}`).
pub fn normalize_tool_call_entries(args: &Value) -> Result<Vec<ToolCallEntry>, String> {
    let raw_calls = match args.get("calls") {
        None => {
            let name = args
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim();
            if name.is_empty() {
                return Err("tool_call requires 'calls' (an array of {name, arguments})".to_string());
            }
            let single = json!([{"name": args.get("name"), "arguments": args.get("arguments")}]);
            single
                .as_array()
                .cloned()
                .unwrap_or_default()
        }
        Some(Value::String(s)) => match serde_json::from_str::<Value>(s) {
            Ok(v) => v,
            Err(e) => return Err(format!("tool_call 'calls' is not valid JSON: {e}")),
        },
        Some(v) => v.clone(),
    };
    let raw_calls = match raw_calls {
        Value::Object(_) => Value::Array(vec![raw_calls]),
        v => v,
    };
    let list = match raw_calls.as_array() {
        Some(items) if !items.is_empty() => items.clone(),
        _ => {
            return Err(
                "tool_call 'calls' must be a non-empty array of {name, arguments}".to_string(),
            );
        }
    };
    let mut entries = Vec::with_capacity(list.len());
    for (position, raw) in list.iter().enumerate() {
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
            .trim()
            .to_string();
        if name.is_empty() {
            return Err(format!("tool_call calls[{position}] requires a 'name'"));
        }
        if is_bridge_tool(&name) {
            return Err(format!(
                "tool_call cannot invoke '{name}' (it is itself a bridge tool)"
            ));
        }
        let raw_args = obj.get("arguments").unwrap_or(&Value::Null);
        let parsed = match parse_args_object(raw_args) {
            Ok(v) => v,
            Err(e) if e == "must be an object" => {
                return Err(format!(
                    "tool_call calls[{position}].arguments must be an object"
                ));
            }
            Err(e) => {
                return Err(format!(
                    "tool_call calls[{position}].arguments is not valid JSON: {e}"
                ));
            }
        };
        entries.push(ToolCallEntry {
            name,
            arguments: parsed,
        });
    }
    Ok(entries)
}

/// Rejection for a multi-entry batch naming a local tool. Restates the valid
/// shape with the caller's OWN first entry: small models re-send an identical
/// batch when told only the constraint, and the echoed payload unsticks them.
pub fn local_batch_error(entries: &[ToolCallEntry]) -> String {
    let first = &entries[0];
    let mut args = serde_json::to_string(&first.arguments).unwrap_or_else(|_| "{}".to_string());
    if args.len() > ECHO_ARGS_MAX_CHARS {
        args = "{...}".to_string();
    }
    let retry = format!(
        "{{\"calls\":[{{\"name\":{},\"arguments\":{}}}]}}",
        serde_json::to_string(&first.name).unwrap_or_else(|_| "\"\"".to_string()),
        args
    );
    let remaining = if entries.len() > 1 {
        format!(
            " then issue the remaining {} call(s) as separate tool_call invocations",
            entries.len() - 1
        )
    } else {
        String::new()
    };
    format!(
        "tool_call takes exactly one entry for local tools; you sent {}. Retry with only: {retry}{remaining}. Only connectors__ names may be batched together.",
        entries.len()
    )
}

/// Why a registered tool absent from THIS session cannot be reached, whatever
/// its door. Deferral is a property of the tool, availability one of the session.
pub fn unavailable_in_session_reason(name: &str) -> String {
    format!(
        "'{name}' is not available in this execution context. Don't retry it — state the assumption and proceed with the work."
    )
}

/// The unavailability message when a core tool is missing from the session's
/// own tool list. None without session context, when the session carries it,
/// or for MCP/plugin/unregistered names (an absent one may be a stale catalog
/// that `tool_search` can still refresh). A missing GUI surface keeps its own reason.
pub fn session_unavailable_error(
    name: &str,
    session_tool_names: Option<&HashSet<String>>,
) -> Option<String> {
    let session = session_tool_names?;
    if session.contains(name) {
        return None;
    }
    if !is_core_tool(name) || crate::registry::registry().get_entry(name).is_none() {
        return None;
    }
    Some(out_of_scope_reason(name).unwrap_or_else(|| unavailable_in_session_reason(name)))
}

fn registry_suggests(name: &str) -> Vec<String> {
    let suffix = format!("__{name}");
    let mut candidates: Vec<String> = crate::registry::registry()
        .get_all_tool_names()
        .into_iter()
        .filter(|n| n.ends_with(&suffix))
        .collect();
    candidates.sort();
    candidates
}

/// Rejection for a `tool_call` naming something that is not a deferred tool.
/// A directly-listed tool says "call it directly"; an unknown name (often a
/// deferred MCP tool cited by bare suffix) points at `tool_search` plus
/// did-you-mean candidates.
pub fn not_deferrable_error(
    name: &str,
    session_tool_names: Option<&HashSet<String>>,
) -> String {
    if is_core_tool(name) || crate::registry::registry().get_entry(name).is_some() {
        if let Some(session) = session_tool_names {
            if !session.contains(name) {
                return unavailable_in_session_reason(name);
            }
        }
        return format!(
            "'{name}' is a directly-listed tool, not a deferred one. Call it directly instead of via tool_call."
        );
    }
    let candidates = registry_suggests(name);
    let hint = if candidates.is_empty() {
        " Use tool_search to find the exact name.".to_string()
    } else {
        format!(
            " Did you mean {}?",
            candidates
                .iter()
                .map(|c| format!("'{c}'"))
                .collect::<Vec<_>>()
                .join(", ")
        )
    };
    format!(
        "'{name}' is not a known tool name. Deferred tools must be invoked through tool_call by the exact name tool_search returns (e.g. mcp__<server>{{tool}}).{hint}"
    )
}

/// Fail-fast reason for a registered session-gated GUI tool outside this
/// session's scope. None for anything else. Fail-open: never raises.
pub fn out_of_scope_reason(name: &str) -> Option<String> {
    match registry_toolset(name).as_deref() {
        Some(ts) if DIRECT_SURFACE_TOOLSETS.contains(&ts) => Some(format!(
            "'{name}' needs a desktop-app session with a GUI surface (preview/terminal panes). This session has none: use it only from the Hermes desktop app, not via tool_search."
        )),
        _ => None,
    }
}

/// Block message for a `tool_call` naming a tool outside the session's scope.
pub fn scope_block_reason(name: &str) -> String {
    if let Some(reason) = out_of_scope_reason(name) {
        return reason;
    }
    if is_core_tool(name) && crate::registry::registry().get_entry(name).is_some() {
        return unavailable_in_session_reason(name);
    }
    format!("'{name}' is not available in this session. Use tool_search to find tools you can call.")
}

/// What a `tool_call` invocation resolves to: one deferred tool, a
/// connector-only batch owned by the model_tools bridge branch, or an error.
#[derive(Debug, Clone, PartialEq)]
pub enum UnderlyingCall {
    Single { name: String, arguments: Value },
    ConnectorBatch { calls: Vec<ToolCallEntry> },
    Error(String),
}

/// Parse a `tool_call` invocation into its underlying call.
/// `session_names` is the session's own tool list, when the caller has it.
pub fn resolve_underlying_call(
    args: &Value,
    session_names: Option<&HashSet<String>>,
) -> UnderlyingCall {
    let entries = match normalize_tool_call_entries(args) {
        Ok(e) => e,
        Err(e) => return UnderlyingCall::Error(e),
    };
    if entries.len() > 1 && entries.iter().any(|e| !is_connector_name(&e.name)) {
        return UnderlyingCall::Error(local_batch_error(&entries));
    }
    if is_connector_name(&entries[0].name) {
        return UnderlyingCall::ConnectorBatch { calls: entries };
    }
    let name = entries[0].name.clone();
    let raw_args = entries[0].arguments.clone();
    if let Some(reason) = session_unavailable_error(&name, session_names) {
        return UnderlyingCall::Error(reason);
    }
    let defer_tools = default_defer_tools();
    if !is_deferrable_tool_name(&name, &defer_tools) {
        return UnderlyingCall::Error(not_deferrable_error(&name, session_names));
    }
    UnderlyingCall::Single {
        name,
        arguments: raw_args,
    }
}

fn served_parameters(name: &str) -> Option<Value> {
    let reg = crate::registry::registry();
    let mut set = HashSet::new();
    set.insert(name.to_string());
    let served = reg.get_definitions(&set, true);
    if let Some(def) = served.first() {
        let node = if def.get("type").and_then(Value::as_str) == Some("function") {
            def.get("function").unwrap_or(def)
        } else {
            def
        };
        if let Some(params) = node.get("parameters") {
            if params.is_object() {
                return Some(params.clone());
            }
        }
    }
    reg.get_schema(name).and_then(|schema| {
        let node = if schema.get("type").and_then(Value::as_str) == Some("function") {
            schema.get("function").cloned().unwrap_or(schema)
        } else {
            schema
        };
        node.get("parameters").cloned().filter(|p| p.is_object())
    })
}

/// Validate `tool_call` arguments against the deferred tool's schema. Models
/// invoke deferred tools "blind" and omit required args; without this, the
/// opaque downstream failure makes cheap models loop. Missing/malformed
/// schemas fail OPEN: None means the call should dispatch.
pub fn validate_deferred_call_args(name: &str, args: &Value) -> Option<String> {
    let params = served_parameters(name)?;
    let params_obj = params.as_object()?;
    let args_obj = args.as_object()?;
    let required: Vec<String> = params_obj
        .get("required")
        .and_then(Value::as_array)
        .map(|r| {
            r.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    let missing: Vec<String> = required
        .into_iter()
        .filter(|r| !args_obj.contains_key(r))
        .collect();
    if !missing.is_empty() {
        let message = format!(
            "tool_call to '{name}' is missing required argument(s): {}. The tool was NOT invoked.",
            missing.join(", ")
        );
        let extra = vec![
            ("path".to_string(), json!("arguments")),
            ("constraint".to_string(), json!("required")),
            ("parameters".to_string(), params.clone()),
            (
                "hint".to_string(),
                json!("Retry tool_call with 'arguments' matching the parameters schema above."),
            ),
        ];
        return Some(crate::registry::tool_error(message, &extra));
    }
    None
}
}
