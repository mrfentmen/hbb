//! `manage_catalog`: desktop chat catalog search and install-through-the-card.
//!
//! PARITY: `tools/connectors/catalog_tool.py` @ a6d60ed (185 LOC, whole module).
//!
//! `search` reads the plugin catalog resolver plus the skills hub and reports
//! what is already installed in this chat's profile. `install` opens the same
//! connection operation `manage_connections` opens, with rows of kind
//! `plugin` / `skill`; the host installs each approved row
//! (`tools/connectors/catalog.py`). The model sends catalog ids and an
//! action, nothing else: pin, scan, target profile and activation are host-side.
//!
//! PORT SEAMS (unported modules stay out of this crate):
//! - `CatalogData` abstracts the plugin-catalog + skills-hub reads
//!   (`hermes_cli.plugin_catalog`, `hermes_cli.plugins_cmd`,
//!   `tools.skills_hub*`, `hermes_constants.get_hermes_home` /
//!   `profile_name_for_home`). `search` keeps the gating, the `SEARCH_LIMIT`
//!   truncation, and the row shapes.
//! - `InstallBackend` abstracts `open_runner` + `run_operation` +
//!   `operation_session_key` (`tools.connectors.{catalog,gateway.config,
//!   operation,run}`). `install` keeps the dedupe, the `NOTE`, the
//!   `session_key` / `tool_call_id` / `connection_callback` plumbing, and the
//!   `with_urls_in_result=False` contract (fixed in the unported runner), plus
//!   the `try/finally` close via a drop guard.
//! - The registry handler mirrors the upstream lambda that passes only
//!   `session_id` (no `connection_callback`, no `card_surface`), so registry
//!   dispatch answers validation errors or `NOT_HERE` and never touches I/O.

use std::collections::HashSet;
use std::sync::Arc;

use once_cell::sync::Lazy;
use serde_json::{json, Value};

use crate::registry::{registry, tool_error, ToolHandler, ToolResult};

/// Valid `action` values, in upstream order.
pub const ACTIONS: [&str; 2] = ["search", "install"];
/// Valid item `kind` values, in upstream order.
pub const ITEM_KINDS: [&str; 2] = ["plugin", "skill"];
/// Per-side result cap (`filter_entries(...)[:10]`, `unified_search(..., limit=10)`).
pub const SEARCH_LIMIT: usize = 10;
/// Toolset the upstream registry entry uses.
pub const CATALOG_TOOLSET: &str = "catalog";

/// Desktop-only gate (upstream `NOT_HERE`).
pub const NOT_HERE: &str = "manage_catalog is available only in the Hermes desktop app, where the approval card can be drawn. Tell the user to install from a terminal instead: `hermes plugins install <id>` for a plugin, `hermes skills install <id>` for a skill.";
/// Install-operation note (`Kind(..., note=NOTE)`).
pub const NOTE: &str = "Settled once; do not re-offer a row the user skipped. Each installed row names target_profile: its tools and skills are live now in that profile's open chats and in every new chat of it; they are callable in this chat only when this chat runs in that profile. A failed row carries the reason in detail.";

const TOP_KEYS: [&str; 5] = ["action", "kind", "query", "items", "reason"];
const ITEM_KEYS: [&str; 2] = ["kind", "id"];

/// PARITY: `MANAGE_CATALOG_SCHEMA` (upstream schema dict).
pub static MANAGE_CATALOG_SCHEMA: Lazy<Value> = Lazy::new(|| {
    json!({
        "name": "manage_catalog",
        "description": "Find and install Hermes catalog plugins and hub skills for the user. 'search' lists matches (id, kind, display, tier, platforms, installed) and changes nothing. 'install' shows the user one approval card with a row per item and blocks until every row is installed, skipped or failed, or the card is closed; the host installs each approved row into this chat's profile at the catalog's reviewed version, and turns on a catalog plugin that is installed but not enabled. Pass only catalog ids exactly as 'search' returns them; the host decides the source, version, profile and settings, and the user can change them on the card. Offer an install only for something the user asked for or agreed to.",
        "parameters": {
            "type": "object",
            "properties": {
                "action": {"type": "string", "enum": ["search", "install"]},
                "kind": {"type": "string", "enum": ["plugin", "skill"],
                         "description": "search only: limit results to plugins or skills."},
                "query": {"type": "string", "description": "search only: words to match; empty lists plugins."},
                "items": {
                    "type": "array",
                    "description": "install only: the catalog items to offer, one card row each.",
                    "items": {
                        "type": "object",
                        "properties": {
                            "kind": {"type": "string", "enum": ["plugin", "skill"]},
                            "id": {"type": "string", "description": "Catalog id as 'search' returns it."},
                        },
                        "required": ["kind", "id"],
                        "additionalProperties": false,
                    },
                },
                "reason": {"type": "string", "description": "install only: one line on why these are offered."},
            },
            "required": ["action"],
            "additionalProperties": false,
        },
    })
});

fn capitalize_part(part: &str) -> String {
    let mut chars = part.chars();
    let Some(first) = chars.next() else {
        return String::new();
    };
    let mut out = String::new();
    for c in first.to_uppercase() {
        out.push(c);
    }
    for c in chars {
        for l in c.to_lowercase() {
            out.push(l);
        }
    }
    out
}

/// PARITY: `_display` in `tools/connectors/catalog.py` (used by `_plugin_rows`).
pub fn display_name(identifier: &str) -> String {
    let leaf = identifier
        .trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or(identifier);
    let parts: Vec<String> = leaf
        .split(|c| c == '-' || c == '_')
        .filter(|p| !p.is_empty())
        .map(capitalize_part)
        .collect();
    if parts.is_empty() {
        identifier.to_string()
    } else {
        parts.join(" ")
    }
}

/// Python `str(item.get("id") or "").strip()` emptiness check as `Some(trimmed)`.
fn catalog_id_text(id: Option<&Value>) -> Option<String> {
    let raw = match id {
        None | Some(Value::Null) => return None,
        Some(Value::String(s)) => {
            if s.is_empty() {
                return None;
            }
            s.clone()
        }
        Some(Value::Bool(false)) => return None,
        Some(Value::Bool(true)) => "True".to_string(),
        Some(Value::Number(n)) => {
            if n.as_i64() == Some(0) || n.as_u64() == Some(0) || n.as_f64() == Some(0.0) {
                return None;
            }
            n.to_string()
        }
        Some(Value::Array(a)) => {
            if a.is_empty() {
                return None;
            }
            Value::Array(a.clone()).to_string()
        }
        Some(Value::Object(m)) => {
            if m.is_empty() {
                return None;
            }
            Value::Object(m.clone()).to_string()
        }
    };
    let trimmed = raw.trim().to_string();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed)
    }
}

/// Upstream `str(args.get("query") or "")`: missing / null / falsy scalar is `""`.
fn query_text(args: &Value) -> String {
    match args.get("query") {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(s)) => s.clone(),
        Some(Value::Bool(true)) => "True".to_string(),
        Some(Value::Bool(false)) => String::new(),
        Some(Value::Number(n)) => {
            if n.as_i64() == Some(0) || n.as_u64() == Some(0) || n.as_f64() == Some(0.0) {
                String::new()
            } else {
                n.to_string()
            }
        }
        Some(_) => String::new(),
    }
}

/// PARITY: `_check_args` (upstream lines). `None` means valid.
pub fn check_args(args: &Value) -> Option<String> {
    let obj = match args.as_object() {
        Some(m) => m,
        None => return Some("action must be one of search, install.".to_string()),
    };
    let mut unknown: Vec<&String> = obj
        .keys()
        .filter(|k| !TOP_KEYS.contains(&k.as_str()))
        .collect();
    unknown.sort();
    if !unknown.is_empty() {
        let list = unknown
            .iter()
            .map(|s| s.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        return Some(format!(
            "unknown parameter(s) {list}: manage_catalog takes action, kind, query, items and reason. The host decides source, version, profile and settings."
        ));
    }
    let action = obj.get("action").and_then(Value::as_str);
    if action != Some("search") && action != Some("install") {
        return Some("action must be one of search, install.".to_string());
    }
    let kind_ok = match obj.get("kind") {
        None | Some(Value::Null) => true,
        Some(Value::String(s)) => ITEM_KINDS.contains(&s.as_str()),
        _ => false,
    };
    if !kind_ok {
        return Some("kind must be one of plugin, skill.".to_string());
    }
    if action == Some("search") {
        return None;
    }
    let items = match obj.get("items") {
        Some(Value::Array(a)) if !a.is_empty() => a,
        _ => {
            return Some(
                "install needs 'items': [{\"kind\": \"plugin\", \"id\": \"<catalog id>\"}, ...]."
                    .to_string(),
            );
        }
    };
    for item in items {
        let map = match item.as_object() {
            Some(m) => m,
            None => return Some("every item is an object {kind, id}.".to_string()),
        };
        let mut extra: Vec<&String> = map
            .keys()
            .filter(|k| !ITEM_KEYS.contains(&k.as_str()))
            .collect();
        extra.sort();
        if !extra.is_empty() {
            let list = extra
                .iter()
                .map(|s| s.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            return Some(format!(
                "unknown item field(s) {list}: an item is {{kind, id}}. The host decides source, version, profile and settings."
            ));
        }
        let kind = map.get("kind").and_then(Value::as_str);
        if kind != Some("plugin") && kind != Some("skill") {
            return Some(
                "every item needs kind (plugin or skill) and a non-empty id.".to_string(),
            );
        }
        if catalog_id_text(map.get("id")).is_none() {
            return Some(
                "every item needs kind (plugin or skill) and a non-empty id.".to_string(),
            );
        }
    }
    None
}

/// Validated install row (`{kind, id}` with the id stripped).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CatalogItem {
    pub kind: String,
    pub id: String,
}

/// Deduplicated install target (`Target(name, kind, action="install")`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogTarget {
    pub name: String,
    pub kind: String,
    pub action: String,
}

/// Parse `items` after `check_args` passes. Malformed rows are skipped.
pub fn parse_install_items(args: &Value) -> Vec<CatalogItem> {
    let mut out = Vec::new();
    let Some(items) = args.get("items").and_then(|v| v.as_array()) else {
        return out;
    };
    for item in items {
        let kind = item
            .get("kind")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let Some(id) = catalog_id_text(item.get("id")) else {
            continue;
        };
        if (kind == "plugin" || kind == "skill") && !id.is_empty() {
            out.push(CatalogItem { kind, id });
        }
    }
    out
}

/// PARITY: the `seen` dedupe in `install` (first occurrence wins, id stripped).
pub fn dedupe_targets(items: &[CatalogItem]) -> Vec<CatalogTarget> {
    let mut seen: HashSet<(String, String)> = HashSet::new();
    let mut out = Vec::new();
    for item in items {
        let id = item.id.trim().to_string();
        if id.is_empty() {
            continue;
        }
        let key = (item.kind.clone(), id.clone());
        if seen.insert(key) {
            out.push(CatalogTarget {
                name: id,
                kind: item.kind.clone(),
                action: "install".to_string(),
            });
        }
    }
    out
}

/// Minimal `PluginCatalogEntry` fields read by `_plugin_rows`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginEntry {
    pub name: String,
    pub tier: String,
    pub platforms: Vec<String>,
}

/// Minimal `unified_search` hit fields read by `_skill_rows`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillHit {
    pub identifier: String,
    pub name: String,
    pub source: String,
}

/// Search row (`{id, kind, display, tier, platforms, installed}`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogRow {
    pub id: String,
    pub kind: String,
    pub display: String,
    pub tier: String,
    pub platforms: Vec<String>,
    pub installed: bool,
}

impl CatalogRow {
    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "kind": self.kind,
            "display": self.display,
            "tier": self.tier,
            "platforms": self.platforms,
            "installed": self.installed,
        })
    }
}

/// PARITY: one `_plugin_rows` entry (`tier` verbatim, `platforms` listed).
pub fn plugin_row(entry: &PluginEntry, installed: bool) -> CatalogRow {
    CatalogRow {
        id: entry.name.clone(),
        kind: "plugin".to_string(),
        display: display_name(&entry.name),
        tier: entry.tier.clone(),
        platforms: entry.platforms.clone(),
        installed,
    }
}

/// PARITY: one `_skill_rows` entry (`official` else `community`, no platforms).
pub fn skill_row(hit: &SkillHit, installed: bool) -> CatalogRow {
    CatalogRow {
        id: hit.identifier.clone(),
        kind: "skill".to_string(),
        display: hit.name.clone(),
        tier: if hit.source == "official" {
            "official".to_string()
        } else {
            "community".to_string()
        },
        platforms: Vec::new(),
        installed,
    }
}

/// Unported catalog/hub reads behind `search`.
pub trait CatalogData {
    fn plugin_entries(&self, query: &str) -> Vec<PluginEntry>;
    fn skill_hits(&self, query: &str) -> Vec<SkillHit>;
    fn is_plugin_installed(&self, name: &str) -> bool;
    fn is_skill_installed(&self, hit: &SkillHit) -> bool;
    fn installed_in(&self) -> String;
}

/// PARITY: `search` (plugin rows for `None`/`plugin`; skill rows only when
/// `kind` allows and `query.strip()` is non-empty; each side capped).
pub fn search(data: &dyn CatalogData, query: &str, kind: Option<&str>) -> Value {
    let mut results = Vec::new();
    if kind.is_none() || kind == Some("plugin") {
        for entry in data.plugin_entries(query).into_iter().take(SEARCH_LIMIT) {
            let installed = data.is_plugin_installed(&entry.name);
            results.push(plugin_row(&entry, installed).to_json());
        }
    }
    if (kind.is_none() || kind == Some("skill")) && !query.trim().is_empty() {
        for hit in data.skill_hits(query).into_iter().take(SEARCH_LIMIT) {
            let installed = data.is_skill_installed(&hit);
            results.push(skill_row(&hit, installed).to_json());
        }
    }
    json!({"results": results, "installed_in": data.installed_in()})
}

/// Card callback (`Callable[[dict], Optional[str]]`).
pub type ConnectionCallback = dyn Fn(Value) -> Option<String> + Send + Sync;

/// Unported `open_runner` + `run_operation` side of `install`.
pub trait InstallBackend {
    /// `run_operation(targets, Kind(prepare, observe, note=NOTE),
    /// session_key, tool_call_id, connection_callback,
    /// with_urls_in_result=False)`.
    fn run(
        &self,
        targets: Vec<CatalogTarget>,
        note: &str,
        session_key: Option<String>,
        tool_call_id: Option<String>,
        callback: &Arc<ConnectionCallback>,
    ) -> String;
    /// `runner.close()` from the `finally` arm.
    fn close(&self);
}

/// Install inputs that only exist on the card path.
pub struct InstallCtx<'a> {
    pub backend: &'a dyn InstallBackend,
    /// `operation_session_key(session_id)` from the unported gateway config.
    pub session_key: Option<String>,
    pub tool_call_id: Option<String>,
    pub callback: Arc<ConnectionCallback>,
}

/// PARITY: `install` (dedupe already done by the caller; close is a drop
/// guard so it runs like the `finally` arm even when `run` panics).
pub fn install(targets: Vec<CatalogTarget>, ctx: InstallCtx<'_>) -> String {
    struct Closer<'a>(&'a dyn InstallBackend);
    impl Drop for Closer<'_> {
        fn drop(&mut self) {
            self.0.close();
        }
    }
    let _closer = Closer(ctx.backend);
    ctx.backend.run(
        targets,
        NOTE,
        ctx.session_key,
        ctx.tool_call_id,
        &ctx.callback,
    )
}

/// PARITY: `manage_catalog` (validation first, then the desktop-card gate,
/// then the `search` / `install` dispatch).
pub fn manage_catalog(
    args: &Value,
    card_surface: bool,
    has_connection_callback: bool,
    data: &dyn CatalogData,
    install_ctx: Option<InstallCtx<'_>>,
) -> String {
    if let Some(err) = check_args(args) {
        return tool_error(err, &[]);
    }
    if !card_surface || !has_connection_callback {
        return tool_error(NOT_HERE, &[]);
    }
    let action = args.get("action").and_then(Value::as_str).unwrap_or("");
    if action == "search" {
        let query = query_text(args);
        let kind = args.get("kind").and_then(Value::as_str);
        return serde_json::to_string(&search(data, &query, kind)).unwrap_or_default();
    }
    let targets = dedupe_targets(&parse_install_items(args));
    match install_ctx {
        Some(ctx) => install(targets, ctx),
        None => tool_error(NOT_HERE, &[]),
    }
}

struct ManageCatalogHandler;

impl ToolHandler for ManageCatalogHandler {
    fn call(&self, args: Value, _: Option<&str>, _: Option<&str>) -> ToolResult {
        // Upstream registry lambda passes only `session_id`: no callback and
        // no card surface, so registry dispatch is validation-or-`NOT_HERE`.
        if let Some(err) = check_args(&args) {
            return ToolResult::Text(tool_error(err, &[]));
        }
        ToolResult::Text(tool_error(NOT_HERE, &[]))
    }
}

/// Register `manage_catalog` (`catalog` toolset, no `check_fn`).
///
/// PARITY: `registry.register(name="manage_catalog", toolset="catalog", ...)`
/// in `tools/connectors/tool.py`.
pub fn register_manage_catalog() {
    registry()
        .register(
            "manage_catalog",
            CATALOG_TOOLSET,
            MANAGE_CATALOG_SCHEMA.clone(),
            Arc::new(ManageCatalogHandler),
            None,
            None,
            vec![],
            None,
            Some("🧩".to_string()),
            None,
            None,
            None,
            false,
        )
        .expect("register manage_catalog");
}
