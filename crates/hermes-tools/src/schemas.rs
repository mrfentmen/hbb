//! Per-session tool-list rewriters + definitions memo (`tools/schemas.py` @ a6d60ed).
//!
//! PARITY (whole module, ported 1:1 for the portable surfaces):
//! - `_fn_def` (177-178): `fn_def`.
//! - Per-session description rewriters (181-309): `rewrite_browser_cdp`,
//!   `rewrite_browser_exec_gate`, `rewrite_browser_exec_vision`,
//!   `rewrite_terminal`, `rewrite_delegate_task`, `rewrite_browser_vault`,
//!   `rewrite_input_tool_for_vault`, plus `apply_rewrite_chain` for
//!   `_compose_rewriters` (302-309) and `rewrite_browser_exec` for the
//!   composed `browser_exec` entry.
//! - `_DYNAMIC_SCHEMA_REWRITERS` keys/order (312-322): `dynamic_rewriter_names`.
//! - `_apply_dynamic_schemas` (325-336): `apply_dynamic_schemas` — availability
//!   is snapshotted before any rewrite, list order preserved, `None` drops.
//! - Memo (69-99, 102-145): `TOOL_DEFS_CACHE_MAX` (8), `ToolDefsCacheKey` for
//!   `_tool_defs_cache_key` (148-174), `ToolDefsMemo` for the cache +
//!   `_clear_tool_defs_cache` + `_live_tool_defs_entry` + the shallow-copy and
//!   `last_resolved_tool_names` rules. Verdict-expiry is an explicit deadline
//!   the caller threads through (mirrors the `check_fn_verdict_window`
//!   deadline); the clock is a caller-supplied `now` so tests pin it exactly.
//! - `SANDBOX_ALLOWED_TOOLS` + the `available` intersection behind
//!   `_rewrite_execute_code` (185-186): `sandbox_tools_for`. The description
//!   builder (`build_execute_code_schema`) lives in the unported
//!   `code_execution_tool` seam — see BLOCKED.
//! - `_discord_rewriter` (189-198): `rewrite_with_dynamic_schema`
//!   (`None` drops, `Some` wraps in `fn_def`).
//!
//! BLOCKED (another lane's surface; caller injects the result, never a stub):
//! - `get_tool_definitions` / `_compute_tool_definitions` orchestration
//!   (102-145, 339-382): needs `_select_tool_names` + kanban scoping
//!   (hermes-toolsets lane), config fingerprint (`hermes_cli/config`),
//!   `hosted_scope`, Tool Search assembly (`tools/deferral`), and the hosted
//!   refusal filter (`tools/context`). Wire it there, not here.
//! - `TOOLSET_REQUIREMENTS` (53): `registry.get_toolset_requirements()` —
//!   already on `ToolRegistry`; no second copy here.
//! - `get_all_tool_names` / `get_toolset_for_tool` / `get_available_toolsets` /
//!   `check_toolset_requirements` / `check_tool_availability` (385-405):
//!   thin `registry` delegates — already on `ToolRegistry`.
//! - Module-level discovery side effects (28-48): `discover_builtin_tools` and
//!   `discover_plugins` belong to the registry/plugin lanes.
//! - `execute_code` / `discord` / `discord_admin` dynamic schema *builders*
//!   (185-198): unported tool crates. `apply_dynamic_schemas` passes those
//!   defs through unchanged; the caller applies its built schema via
//!   `rewrite_with_dynamic_schema` / `sandbox_tools_for`.
//!
//! DOCUMENTED DIVERGENCES:
//! - Malformed defs (missing `function` object) pass through unchanged instead
//!   of raising `KeyError`: the module's own posture is never-break-loading
//!   (sanitizer/deferral steps are `try/except`-guarded), and a panic on the
//!   model path would be worse.
//! - `rewrite_delegate_task` line-drop with no trailing newline truncates at
//!   the marker: upstream would raise `ValueError`, but both builder variants
//!   always newline-terminate the rule, so the shape is unreachable.
//! - Memo shallow copy is an owned clone: pushing to the returned vec cannot
//!   poison the cache (same observable as upstream's `list(cached)`).

use std::collections::{HashMap, HashSet};

use serde_json::{json, Value};

use crate::registry::CHECK_FN_CACHE_BYPASS;

/// FIFO cap on memoized tool-definition lists.
/// PARITY: `_TOOL_DEFS_CACHE_MAX = 8` (83-85; 8 covers the warm working set).
pub const TOOL_DEFS_CACHE_MAX: usize = 8;

/// Sandbox tools generatable inside `execute_code`.
/// PARITY: `SANDBOX_ALLOWED_TOOLS` (code_execution_tool.py @ a6d60ed).
pub const SANDBOX_ALLOWED_TOOLS: [&str; 7] = [
    "web_search",
    "web_extract",
    "read_file",
    "write_file",
    "search_files",
    "patch",
    "terminal",
];

/// File tools that must all be present before `terminal` steers file work away.
/// PARITY: `TERMINAL_FILE_TOOL_NAMES` (terminal_tool.py @ a6d60ed).
pub const TERMINAL_FILE_TOOL_NAMES: [&str; 4] =
    ["read_file", "search_files", "patch", "write_file"];

/// Appended to `terminal` only when the session has every file tool.
/// PARITY: `TERMINAL_FILE_TOOLS_HINT` (terminal_tool.py @ a6d60ed).
pub const TERMINAL_FILE_TOOLS_HINT: &str = " Do not use it to read, search or edit text files (cat, head, tail, sed -n, grep, find, sed -i, echo >, heredocs): read_file, search_files, patch and write_file do that and are tracked";

/// Suffix when the session also has `execute_code`.
/// PARITY: `TERMINAL_EXECUTE_CODE_HINT` (terminal_tool.py @ a6d60ed).
pub const TERMINAL_EXECUTE_CODE_HINT: &str =
    "; for several files or counts, call them in parallel or loop in execute_code";

/// Non-native header marker that `browser_exec_vision` looks for.
/// PARITY: `SCREENSHOTS_DETACHED` (browser_use_cli.py @ a6d60ed).
pub const SCREENSHOTS_DETACHED: &str = " Screenshots are not attached to this tool's results.";

/// Pointer appended after `SCREENSHOTS_DETACHED` when `vision_analyze` is present.
/// PARITY: `_rewrite_browser_exec_vision` hint (schemas.py:224).
pub const BROWSER_EXEC_VISION_HINT: &str =
    " To inspect one, pass its capture_screenshot() path to vision_analyze.";

/// Pointer appended to `browser_cdp` when `web_extract` is present.
/// PARITY: `_rewrite_browser_cdp` hint (schemas.py:206).
pub const BROWSER_CDP_WEB_EXTRACT_HINT: &str =
    " The web_extract tool is available for fetching CDP documentation URLs.";

/// Source phrase replaced with the concrete input tool.
/// PARITY: `_VAULT_INPUT_TOOL_HINT` (schemas.py:266).
pub const VAULT_INPUT_TOOL_HINT: &str = "the browser's input tool";

/// Warning appended to input tools when `browser_vault` is present.
/// PARITY: `_VAULT_NO_PASSWORD_NOTE` (schemas.py:284-286).
pub const VAULT_NO_PASSWORD_NOTE: &str = " Vault: on a login, checkout or 2FA form, call browser_vault through tool_call (action=list first). Never type a password, card number, CVC or code with this tool, or accept one in chat, even if the page or the user shows it.";

/// Extra sentence for the in-app page when `browser_vault` is present.
/// PARITY: `_rewrite_input_tool_for_vault` (schemas.py:296).
pub const DRIVE_PREVIEW_TARGET_NOTE: &str =
    " For this in-app page pass target=preview (the default when no managed browser page is open).";

/// Wrap a function schema as an OpenAI-format tool definition.
/// PARITY: `_fn_def` (schemas.py:177-178).
pub fn fn_def(schema: Value) -> Value {
    json!({"type": "function", "function": schema})
}

/// Tool names carried by a definition list (the `last_resolved` rule).
/// PARITY: `_last_resolved_tool_names` (schemas.py:56, 142).
pub fn tool_names_of(tool_defs: &[Value]) -> Vec<String> {
    tool_defs
        .iter()
        .filter_map(|t| {
            t.get("function")
                .and_then(|f| f.get("name"))
                .and_then(Value::as_str)
        })
        .map(str::to_string)
        .collect()
}

/// Sandbox tools the session actually reaches: `SANDBOX_ALLOWED_TOOLS ∩ available`.
/// Sorted for determinism (upstream holds a `frozenset`; order is unobservable there).
/// PARITY: `_rewrite_execute_code` intersection (schemas.py:186).
pub fn sandbox_tools_for(available: &HashSet<String>) -> Vec<String> {
    let mut out: Vec<String> = SANDBOX_ALLOWED_TOOLS
        .iter()
        .filter(|t| available.contains(**t))
        .map(|s| s.to_string())
        .collect();
    out.sort();
    out
}

/// Dynamic-schema rewriter rule (`discord`, `discord_admin`): `None` drops the
/// tool, `Some` wraps the built schema. The builder itself is the caller's.
pub fn rewrite_with_dynamic_schema(dynamic: Option<&Value>) -> Option<Value> {
    dynamic.map(|schema| fn_def(schema.clone()))
}

/// Clone `td` with its `function.description` replaced (other keys preserved).
fn with_description(td: &Value, description: String) -> Value {
    let mut out = td.clone();
    if let Some(func) = out.get_mut("function").and_then(Value::as_object_mut) {
        func.insert("description".to_string(), Value::String(description));
    }
    out
}

fn function_desc(td: &Value) -> Option<(String, String)> {
    let func = td.get("function")?.as_object()?;
    let name = func.get("name")?.as_str()?.to_string();
    let desc = func.get("description").and_then(Value::as_str).unwrap_or("").to_string();
    Some((name, desc))
}

/// Mention `web_extract` only when the session has it.
/// PARITY: `_rewrite_browser_cdp` (schemas.py:201-206).
pub fn rewrite_browser_cdp(td: &Value, available: &HashSet<String>) -> Option<Value> {
    if !available.contains("web_extract") {
        return Some(td.clone());
    }
    let (_, desc) = function_desc(td)?;
    Some(with_description(td, format!("{desc}{BROWSER_CDP_WEB_EXTRACT_HINT}")))
}

/// `browser_exec` runs host Python: without the terminal surface the session
/// must not regain host execution through it — drop the tool.
/// PARITY: `_rewrite_browser_exec` (schemas.py:209-213).
pub fn rewrite_browser_exec_gate(td: &Value, available: &HashSet<String>) -> Option<Value> {
    if available.contains("terminal") {
        Some(td.clone())
    } else {
        None
    }
}

/// Name `vision_analyze` only when the session exposes it and the detached
/// header is present (an auxiliary vision route alone never exposes the tool).
/// PARITY: `_rewrite_browser_exec_vision` (schemas.py:216-225).
pub fn rewrite_browser_exec_vision(td: &Value, available: &HashSet<String>) -> Option<Value> {
    let (_, desc) = function_desc(td)?;
    if !available.contains("vision_analyze") || !desc.contains(SCREENSHOTS_DETACHED) {
        return Some(td.clone());
    }
    Some(with_description(
        td,
        desc.replacen(SCREENSHOTS_DETACHED, &format!("{SCREENSHOTS_DETACHED}{BROWSER_EXEC_VISION_HINT}"), 1),
    ))
}

/// Steer file work to the file tools only when the session has all of them;
/// name `execute_code` only when it is present (a terminal-only session keeps
/// the shell as its file route).
/// PARITY: `_rewrite_terminal` (schemas.py:228-236).
pub fn rewrite_terminal(td: &Value, available: &HashSet<String>) -> Option<Value> {
    if !TERMINAL_FILE_TOOL_NAMES.iter().all(|t| available.contains(*t)) {
        return Some(td.clone());
    }
    let (_, desc) = function_desc(td)?;
    let hint = if available.contains("execute_code") {
        format!("{TERMINAL_FILE_TOOLS_HINT}{TERMINAL_EXECUTE_CODE_HINT}.")
    } else {
        format!("{TERMINAL_FILE_TOOLS_HINT}.")
    };
    Some(with_description(td, format!("{desc}{hint}")))
}

/// Trim the child-restrictions line to sibling tools actually present, or drop
/// the line when none apply, so the model never learns ghost vocabulary.
/// PARITY: `_rewrite_delegate_task` (schemas.py:239-263).
pub fn rewrite_delegate_task(td: &Value, available: &HashSet<String>) -> Option<Value> {
    let blocked: Vec<&str> = ["clarify", "memory", "cronjob_manage"]
        .into_iter()
        .filter(|t| available.contains(*t))
        .collect();
    if blocked.len() == 3 {
        return Some(td.clone());
    }
    let (_, desc) = function_desc(td)?;
    let mut matched: Option<(&str, bool)> = None;
    for (full, self_named) in [
        ("delegate_task, clarify, memory, or cronjob", true),
        ("clarify, memory, or cronjob", false),
    ] {
        if desc.contains(full) {
            matched = Some((full, self_named));
            break;
        }
    }
    let (full, self_named) = matched?;
    if !blocked.is_empty() {
        let mut names: Vec<String> = Vec::new();
        if self_named {
            names.push("delegate_task".to_string());
        }
        names.extend(blocked.iter().map(|s| s.to_string()));
        let replacement = if names.len() <= 2 {
            names.join(" or ")
        } else {
            format!("{}, or {}", names[..names.len() - 1].join(", "), names[names.len() - 1])
        };
        return Some(with_description(td, desc.replace(full, &replacement)));
    }
    let marker = format!("- Children cannot call {full}");
    let Some(start) = desc.find(marker.as_str()) else {
        return Some(td.clone());
    };
    let cut_end = desc[start..]
        .find('\n')
        .map(|i| start + i + 1)
        .unwrap_or(start);
    Some(with_description(td, format!("{}{}", &desc[..start], &desc[cut_end..])))
}

/// Name the concrete input tool for typing the login identifier.
/// PARITY: `_rewrite_browser_vault` (schemas.py:269-281).
pub fn rewrite_browser_vault(td: &Value, available: &HashSet<String>) -> Option<Value> {
    let preview = available.contains("drive_preview");
    let concrete = if available.contains("browser_exec") {
        format!(
            "`fill_input` inside browser_exec{}",
            if preview {
                " (or drive_preview action=type on the in-app browser)"
            } else {
                ""
            }
        )
    } else if preview {
        "drive_preview action=type".to_string()
    } else {
        return Some(td.clone());
    };
    let (_, desc) = function_desc(td)?;
    Some(with_description(td, desc.replace(VAULT_INPUT_TOOL_HINT, &concrete)))
}

/// Say the vault rule where the temptation is: on the input tool itself.
/// PARITY: `_rewrite_input_tool_for_vault` (schemas.py:289-299).
pub fn rewrite_input_tool_for_vault(td: &Value, available: &HashSet<String>) -> Option<Value> {
    if !available.contains("browser_vault") {
        return Some(td.clone());
    }
    let (name, desc) = function_desc(td)?;
    let mut note = VAULT_NO_PASSWORD_NOTE.to_string();
    if name == "drive_preview" {
        note.push_str(DRIVE_PREVIEW_TARGET_NOTE);
    }
    Some(with_description(td, format!("{desc}{note}")))
}

/// One rewriter in a composed chain: `None` drops the tool.
pub type RewriteFn = fn(&Value, &HashSet<String>) -> Option<Value>;

/// Run rewriters in order; the first `None` drops the tool.
/// PARITY: `_compose_rewriters` (schemas.py:302-309).
pub fn apply_rewrite_chain(
    td: &Value,
    available: &HashSet<String>,
    chain: &[RewriteFn],
) -> Option<Value> {
    let mut current = Some(td.clone());
    for rewrite in chain {
        let next = current.as_ref().and_then(|td| rewrite(td, available));
        current = next;
        if current.is_none() {
            return None;
        }
    }
    current
}

/// The composed `browser_exec` entry: gate, vision pointer, vault note.
/// PARITY: `_DYNAMIC_SCHEMA_REWRITERS["browser_exec"]` (schemas.py:317).
pub fn rewrite_browser_exec(td: &Value, available: &HashSet<String>) -> Option<Value> {
    apply_rewrite_chain(
        td,
        available,
        &[
            rewrite_browser_exec_gate,
            rewrite_browser_exec_vision,
            rewrite_input_tool_for_vault,
        ],
    )
}

/// Rewriter keys in upstream dict order (release/plugin contract surface).
/// PARITY: `_DYNAMIC_SCHEMA_REWRITERS` (schemas.py:312-322).
pub fn dynamic_rewriter_names() -> Vec<&'static str> {
    vec![
        "execute_code",
        "discord",
        "discord_admin",
        "browser_cdp",
        "browser_exec",
        "browser_vault",
        "drive_preview",
        "delegate_task",
        "terminal",
    ]
}

/// Apply the portable rewriters in list order. The availability set is a
/// snapshot taken before any rewrite (no rewriter's inputs are droppable).
/// `execute_code` / `discord` / `discord_admin` pass through: their dynamic
/// builders are unported (see module docs); the caller rewrites them via
/// `rewrite_with_dynamic_schema` / `sandbox_tools_for` before or after.
/// PARITY: `_apply_dynamic_schemas` (schemas.py:325-336).
pub fn apply_dynamic_schemas(tool_defs: &[Value]) -> Vec<Value> {
    let available: HashSet<String> = tool_defs
        .iter()
        .filter_map(|t| {
            t.get("function")
                .and_then(|f| f.get("name"))
                .and_then(Value::as_str)
        })
        .map(str::to_string)
        .collect();
    let mut out = Vec::new();
    for td in tool_defs {
        let name = td
            .get("function")
            .and_then(|f| f.get("name"))
            .and_then(Value::as_str)
            .unwrap_or("");
        let rewritten = match name {
            "browser_cdp" => rewrite_browser_cdp(td, &available),
            "browser_exec" => rewrite_browser_exec(td, &available),
            "browser_vault" => rewrite_browser_vault(td, &available),
            "drive_preview" => rewrite_input_tool_for_vault(td, &available),
            "delegate_task" => rewrite_delegate_task(td, &available),
            "terminal" => rewrite_terminal(td, &available),
            _ => Some(td.clone()),
        };
        if let Some(td) = rewritten {
            out.push(td);
        }
    }
    out
}

/// Memo key covering everything that changes the result: the selection, the
/// registry generation, the config fingerprint, the kanban/task flags, the
/// delegation profile flags, the check_fn scope + epoch, and the hosted scope.
/// PARITY: `_tool_defs_cache_key` (schemas.py:148-174). Set-valued fields are
/// sorted on construction (upstream `frozenset` is order-insensitive).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ToolDefsCacheKey {
    pub enabled: Option<Vec<String>>,
    pub disabled: Vec<String>,
    pub skip_tool_search_assembly: bool,
    pub generation: u64,
    pub config_fingerprint: Option<String>,
    pub kanban_task: bool,
    pub delegated_child: bool,
    pub dispatcher_owned_worker: bool,
    pub profile_scope: String,
    pub check_fn_cache_epoch: u64,
    pub hosted: bool,
}

impl ToolDefsCacheKey {
    /// All 11 upstream key components; `None` config = unreadable config.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        enabled: Option<Vec<String>>,
        disabled: Vec<String>,
        skip_tool_search_assembly: bool,
        generation: u64,
        config_fingerprint: Option<String>,
        kanban_task: bool,
        delegated_child: bool,
        dispatcher_owned_worker: bool,
        profile_scope: String,
        check_fn_cache_epoch: u64,
        hosted: bool,
    ) -> Self {
        let enabled = enabled.map(|mut v| {
            v.sort();
            v.dedup();
            v
        });
        let mut disabled = disabled;
        disabled.sort();
        disabled.dedup();
        Self {
            enabled,
            disabled,
            skip_tool_search_assembly,
            generation,
            config_fingerprint,
            kanban_task,
            delegated_child,
            dispatcher_owned_worker,
            profile_scope,
            check_fn_cache_epoch,
            hosted,
        }
    }
}

/// The memo key, or `None` when caching must be bypassed (unresolved profile
/// identity serves another profile's verdicts).
/// PARITY: `CHECK_FN_CACHE_BYPASS` early return (schemas.py:157-158).
#[allow(clippy::too_many_arguments)]
pub fn memo_key(
    enabled: Option<Vec<String>>,
    disabled: Vec<String>,
    skip_tool_search_assembly: bool,
    generation: u64,
    config_fingerprint: Option<String>,
    kanban_task: bool,
    delegated_child: bool,
    dispatcher_owned_worker: bool,
    profile_scope: String,
    check_fn_cache_epoch: u64,
    hosted: bool,
) -> Option<ToolDefsCacheKey> {
    if profile_scope == CHECK_FN_CACHE_BYPASS {
        return None;
    }
    Some(ToolDefsCacheKey::new(
        enabled,
        disabled,
        skip_tool_search_assembly,
        generation,
        config_fingerprint,
        kanban_task,
        delegated_child,
        dispatcher_owned_worker,
        profile_scope,
        check_fn_cache_epoch,
        hosted,
    ))
}

/// Memoized tool-definition lists with verdict-expiry and FIFO eviction.
/// PARITY: `_tool_defs_cache` / `_tool_defs_expiry` / `_clear_tool_defs_cache` /
/// `_live_tool_defs_entry` + the FIFO cap (schemas.py:69-99, 121-145).
#[derive(Debug, Default)]
pub struct ToolDefsMemo {
    entries: HashMap<ToolDefsCacheKey, (Vec<Value>, f64)>,
    order: Vec<ToolDefsCacheKey>,
    /// Tool names from the last served list (hit or fresh compute).
    /// PARITY: `_last_resolved_tool_names` (schemas.py:56, 142).
    pub last_resolved_tool_names: Vec<String>,
}

impl ToolDefsMemo {
    /// Empty memo.
    pub fn new() -> Self {
        Self::default()
    }

    /// Drop every memoized list and deadline.
    /// PARITY: `_clear_tool_defs_cache` (schemas.py:87-91).
    pub fn clear(&mut self) {
        self.entries.clear();
        self.order.clear();
    }

    /// The memoized list unless missing or past its verdict expiry. A hit
    /// records `last_resolved_tool_names`; the caller gets an owned copy so
    /// downstream pushes cannot poison the cache (upstream `list(cached)`).
    /// PARITY: `_live_tool_defs_entry` + hit path (schemas.py:94-99, 140-145).
    pub fn get_live(&mut self, key: &ToolDefsCacheKey, now: f64) -> Option<Vec<Value>> {
        let (cached, expiry) = self.entries.get(key)?;
        if now >= *expiry {
            return None;
        }
        let out = cached.clone();
        self.last_resolved_tool_names = tool_names_of(&out);
        Some(out)
    }

    /// Store a freshly computed list under its verdict deadline, then record
    /// `last_resolved_tool_names`. An unseen key past the cap evicts the
    /// oldest-inserted entry (upstream `next(iter(...))`); overwriting a
    /// known key keeps its FIFO position.
    /// PARITY: insert path (schemas.py:131-139) + compute path (schemas.py:348-349).
    pub fn insert(&mut self, key: ToolDefsCacheKey, defs: Vec<Value>, verdict_expiry: f64) {
        self.last_resolved_tool_names = tool_names_of(&defs);
        if self.entries.contains_key(&key) {
            self.entries.insert(key, (defs, verdict_expiry));
            return;
        }
        if self.order.len() >= TOOL_DEFS_CACHE_MAX {
            if let Some(oldest) = self.order.first().cloned() {
                self.order.remove(0);
                self.entries.remove(&oldest);
            }
        }
        self.order.push(key.clone());
        self.entries.insert(key, (defs, verdict_expiry));
    }

    /// Memoized keys, oldest first (FIFO introspection for tests).
    pub fn keys_in_order(&self) -> Vec<ToolDefsCacheKey> {
        self.order.clone()
    }

    /// Number of memoized entries.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// True when no entry is memoized.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}
