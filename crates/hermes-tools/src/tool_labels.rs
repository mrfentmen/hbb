//! Friendly human-phrased labels for tool calls.
//!
//! PARITY: tools/tool_labels.py @ a6d60ed (163 LOC, ported 1:1).
//!
//! Pure label construction for model tool calls: connector tools
//! (`connectors__<app>__<tool>`), MCP tools (`mcp__<server>__<tool>`),
//! local tools, and the `tool_call` / `tool_search` / `tool_describe`
//! bridge envelopes. No I/O, no config reads.
//!
//! PORT SEAMS (documented divergences):
//! - `agent.display.get_tool_verb` / `build_tool_preview` live in the
//!   unported agent surface. Upstream catches every exception and falls
//!   back to `""` / `None`. Here they are thread-local provider hooks
//!   (`set_tool_verb_provider`, `set_preview_provider`) defaulting to
//!   `None`; when unset the fallback matches upstream's except-branch.
//! - `_registry_emoji` calls `tools.registry.registry.get_emoji`. Here it
//!   reads the global [`crate::registry::registry`]; the registry cannot
//!   raise, so the upstream `except -> DEFAULT_TOOL_EMOJI` branch is
//!   structurally unreachable (empty lookup still falls back to default,
//!   exactly like `or DEFAULT_TOOL_EMOJI`).

use std::cell::RefCell;
use std::sync::Arc;

use serde_json::{Map, Value};

/// Emoji for connector tool labels.
///
/// PARITY: `CONNECTOR_EMOJI`.
pub const CONNECTOR_EMOJI: &str = "🔗";
/// Emoji for MCP tool labels.
///
/// PARITY: `MCP_EMOJI`.
pub const MCP_EMOJI: &str = "🔌";
/// Emoji for `tool_search` bridge labels.
///
/// PARITY: `SEARCH_EMOJI`.
pub const SEARCH_EMOJI: &str = "🔎";
/// Emoji for `tool_describe` bridge labels.
///
/// PARITY: `DESCRIBE_EMOJI`.
pub const DESCRIBE_EMOJI: &str = "📖";
/// Fallback emoji for local tools and unnamed calls.
///
/// PARITY: `DEFAULT_TOOL_EMOJI`.
pub const DEFAULT_TOOL_EMOJI: &str = "⚡";

/// Prefix for model-facing connector tool names.
///
/// PARITY: `tools.connectors.gateway.names.CONNECTOR_NAME_PREFIX`.
pub const CONNECTOR_NAME_PREFIX: &str = "connectors__";
/// Prefix for model-facing MCP tool names.
///
/// PARITY: `tools.mcp.schema.MCP_TOOL_NAME_PREFIX`.
pub const MCP_TOOL_NAME_PREFIX: &str = "mcp__";

/// Bridge tool names handled as envelopes rather than direct calls.
///
/// PARITY: `BRIDGE_TOOL_NAMES`.
pub const BRIDGE_TOOL_NAMES: [&str; 3] = ["tool_call", "tool_search", "tool_describe"];

/// Friendly display label for one tool call.
///
/// PARITY: `ToolLabel` dataclass (frozen).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolLabel {
    /// `"tool"`, `"connector"`, or `"mcp"`.
    pub kind: String,
    /// Display app: verb, known title, or title-cased slug.
    pub app: String,
    /// Lowercased action phrase (may be empty).
    pub action: String,
    /// Emoji for the label row.
    pub emoji: String,
    /// Original tool name ("" for unnamed calls).
    pub name: String,
    /// Short argument preview ("" when none).
    pub preview: String,
}

impl ToolLabel {
    /// `"app · action"` when action is non-empty, else `app`.
    ///
    /// PARITY: `ToolLabel.text`.
    pub fn text(&self) -> String {
        if self.action.is_empty() {
            self.app.clone()
        } else {
            format!("{} · {}", self.app, self.action)
        }
    }

    /// Display payload dict.
    ///
    /// PARITY: `ToolLabel.as_payload`.
    pub fn as_payload(&self) -> Value {
        let mut map = Map::new();
        map.insert("kind".to_string(), Value::String(self.kind.clone()));
        map.insert("app".to_string(), Value::String(self.app.clone()));
        map.insert("action".to_string(), Value::String(self.action.clone()));
        map.insert("emoji".to_string(), Value::String(self.emoji.clone()));
        map.insert("text".to_string(), Value::String(self.text()));
        map.insert("name".to_string(), Value::String(self.name.clone()));
        map.insert("preview".to_string(), Value::String(self.preview.clone()));
        Value::Object(map)
    }
}

fn known_app_title(lower: &str) -> Option<&'static str> {
    match lower {
        "discord" => Some("Discord"),
        "figma" => Some("Figma"),
        "github" => Some("GitHub"),
        "gmail" => Some("Gmail"),
        "googlecalendar" => Some("Google Calendar"),
        "googledocs" => Some("Google Docs"),
        "googledrive" => Some("Google Drive"),
        "jira" => Some("Jira"),
        "linear" => Some("Linear"),
        "notion" => Some("Notion"),
        "outlook" => Some("Outlook"),
        "slack" => Some("Slack"),
        "stripe_mcp" => Some("Stripe"),
        "todoist" => Some("Todoist"),
        _ => None,
    }
}

/// Title-case a connector/server slug.
///
/// Known slugs use the curated table (case-insensitive); otherwise each
/// `-`/`_`/` ` separated word keeps its tail and uppercases its head,
/// exactly like upstream. Empty input stays empty.
///
/// PARITY: `app_title`.
pub fn app_title(slug: &str) -> String {
    let key = slug.trim();
    if let Some(known) = known_app_title(&key.to_lowercase()) {
        return known.to_string();
    }
    let spaced = key.replace('-', " ").replace('_', " ");
    let words: Vec<String> = spaced
        .split_whitespace()
        .map(|word| {
            let mut chars = word.chars();
            match chars.next() {
                None => String::new(),
                Some(first) => {
                    first.to_uppercase().collect::<String>() + chars.as_str()
                }
            }
        })
        .filter(|w| !w.is_empty())
        .collect();
    if words.is_empty() {
        key.to_string()
    } else {
        words.join(" ")
    }
}

/// Lowercased action phrase with the redundant vendor prefix stripped.
///
/// PARITY: `_action_phrase`.
fn action_phrase(tool: &str, app_slug: &str) -> String {
    let mut text = tool.trim();
    if !app_slug.is_empty() {
        let prefix = format!("{}_", app_slug.replace('-', "_").to_uppercase());
        if text.to_uppercase().starts_with(&prefix) && text.len() >= prefix.len() {
            // Prefix is ASCII by construction; the match guarantees the
            // stripped head is ASCII too, so byte slicing is safe.
            text = &text[prefix.len()..];
        }
    }
    text.replace('-', " ")
        .replace('_', " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

type VerbProvider = Arc<dyn Fn(&str) -> Option<String> + Send + Sync>;
type PreviewProvider = Arc<dyn Fn(&str, &Value) -> Option<String> + Send + Sync>;

thread_local! {
    static VERB_PROVIDER: RefCell<Option<VerbProvider>> = const { RefCell::new(None) };
    static PREVIEW_PROVIDER: RefCell<Option<PreviewProvider>> = const { RefCell::new(None) };
}

/// Install the `agent.display.get_tool_verb` seam for this thread.
pub fn set_tool_verb_provider<F>(provider: F)
where
    F: Fn(&str) -> Option<String> + Send + Sync + 'static,
{
    VERB_PROVIDER.with(|slot| *slot.borrow_mut() = Some(Arc::new(provider)));
}

/// Clear the verb seam (back to upstream's except-branch fallback).
pub fn clear_tool_verb_provider() {
    VERB_PROVIDER.with(|slot| *slot.borrow_mut() = None);
}

/// Install the `agent.display.build_tool_preview` seam for this thread.
pub fn set_preview_provider<F>(provider: F)
where
    F: Fn(&str, &Value) -> Option<String> + Send + Sync + 'static,
{
    PREVIEW_PROVIDER.with(|slot| *slot.borrow_mut() = Some(Arc::new(provider)));
}

/// Clear the preview seam.
pub fn clear_preview_provider() {
    PREVIEW_PROVIDER.with(|slot| *slot.borrow_mut() = None);
}

fn get_tool_verb(name: &str) -> Option<String> {
    VERB_PROVIDER.with(|slot| slot.borrow().as_ref().and_then(|p| p(name)))
}

fn build_tool_preview(name: &str, arguments: &Value) -> Option<String> {
    PREVIEW_PROVIDER.with(|slot| slot.borrow().as_ref().and_then(|p| p(name, arguments)))
}

/// Registry emoji with upstream's `or DEFAULT_TOOL_EMOJI` fallback.
///
/// PARITY: `_registry_emoji`.
fn registry_emoji(name: &str) -> String {
    let emoji = crate::registry::registry().get_emoji(name, "");
    if emoji.is_empty() {
        DEFAULT_TOOL_EMOJI.to_string()
    } else {
        emoji
    }
}

/// Preview of a tool call's primary argument, or "".
///
/// Non-object or empty-object arguments yield "" without calling the
/// display seam, exactly like upstream's `isinstance(dict)` guard.
///
/// PARITY: `_arg_preview`.
fn arg_preview(name: &str, arguments: Option<&Value>) -> String {
    match arguments {
        Some(Value::Object(map)) if !map.is_empty() => {
            let args = Value::Object(map.clone());
            build_tool_preview(name, &args).unwrap_or_default()
        }
        _ => String::new(),
    }
}

/// Local-tool label via the verb seam, falling back to the title-cased name.
///
/// PARITY: `_local_tool_label`.
fn local_tool_label(name: &str, arguments: Option<&Value>) -> ToolLabel {
    let verb = get_tool_verb(name).unwrap_or_default();
    ToolLabel {
        kind: "tool".to_string(),
        app: if verb.is_empty() {
            app_title(name)
        } else {
            verb
        },
        action: String::new(),
        emoji: registry_emoji(name),
        name: name.to_string(),
        preview: arg_preview(name, arguments),
    }
}

/// Label for an entry with no usable name.
///
/// PARITY: `_unnamed_label`.
fn unnamed_label(arguments: Option<&Value>) -> ToolLabel {
    ToolLabel {
        kind: "tool".to_string(),
        app: "Unnamed call".to_string(),
        action: String::new(),
        emoji: DEFAULT_TOOL_EMOJI.to_string(),
        name: String::new(),
        preview: arg_preview("", arguments),
    }
}

struct ConnectorName {
    connector: String,
    tool: String,
}

/// Bounded `split("__", 2)` parse; malformed names are rejected.
///
/// PARITY: `tools.connectors.gateway.names.parse_connector_name`.
fn parse_connector_name(name: &str) -> Option<ConnectorName> {
    let mut parts = name.splitn(3, "__");
    let prefix = parts.next()?;
    let connector = parts.next()?;
    let tool = parts.next()?;
    if parts.next().is_some() {
        return None;
    }
    if prefix != "connectors" || connector.is_empty() || tool.is_empty() {
        return None;
    }
    Some(ConnectorName {
        connector: connector.to_string(),
        tool: tool.to_string(),
    })
}

/// Friendly label for one tool name, or `None` for blank names.
///
/// Connector and MCP names map to their kinds; everything else maps to a
/// local-tool label. Mirrors upstream exactly, including the alias suffix
/// and the MCP-without-tool fallthrough to local.
///
/// PARITY: `label_for_tool_name`.
pub fn label_for_tool_name(name: &str, arguments: Option<&Value>) -> Option<ToolLabel> {
    if name.trim().is_empty() {
        return None;
    }
    if let Some(connector) = parse_connector_name(name) {
        let mut action = action_phrase(&connector.tool, &connector.connector);
        if let Some(Value::Object(map)) = arguments {
            if let Some(Value::String(alias)) = map.get("connector_alias") {
                let alias = alias.trim();
                if !alias.is_empty() {
                    action = format!("{action} ({alias})");
                }
            }
        }
        return Some(ToolLabel {
            kind: "connector".to_string(),
            app: app_title(&connector.connector),
            action,
            emoji: CONNECTOR_EMOJI.to_string(),
            name: name.to_string(),
            preview: arg_preview(name, arguments),
        });
    }
    if let Some(rest) = name.strip_prefix(MCP_TOOL_NAME_PREFIX) {
        if let Some((server, tool)) = rest.split_once("__") {
            if !tool.is_empty() {
                return Some(ToolLabel {
                    kind: "mcp".to_string(),
                    app: app_title(server),
                    action: action_phrase(tool, ""),
                    emoji: MCP_EMOJI.to_string(),
                    name: name.to_string(),
                    preview: arg_preview(name, arguments),
                });
            }
        }
    }
    Some(local_tool_label(name, arguments))
}

/// Python `str(q or "")` for a query item: falsy values become "".
///
/// PARITY: the `str(q or "")` generator inside `_bridge_labels`.
fn query_text(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::Bool(b) => {
            if *b {
                "True".to_string()
            } else {
                String::new()
            }
        }
        Value::Number(n) => {
            if n.as_f64() == Some(0.0) {
                String::new()
            } else {
                n.to_string()
            }
        }
        Value::String(s) => {
            if s.is_empty() {
                String::new()
            } else {
                s.clone()
            }
        }
        Value::Array(items) => {
            if items.is_empty() {
                String::new()
            } else {
                serde_json::to_string(value).unwrap_or_default()
            }
        }
        Value::Object(map) => {
            if map.is_empty() {
                String::new()
            } else {
                serde_json::to_string(value).unwrap_or_default()
            }
        }
    }
}

/// First non-blank query string, or "".
///
/// A bare string counts as the single query; a list scans for the first
/// non-blank item; anything else yields "".
///
/// PARITY: the `queries` branch of `_bridge_labels`.
fn first_query(queries: Option<&Value>) -> String {
    match queries {
        Some(Value::String(s)) => {
            if s.trim().is_empty() {
                String::new()
            } else {
                s.clone()
            }
        }
        Some(Value::Array(items)) => items
            .iter()
            .map(query_text)
            .find(|s| !s.trim().is_empty())
            .unwrap_or_default(),
        _ => String::new(),
    }
}

/// Bridge-envelope labels for `tool_search` / `tool_describe`.
///
/// PARITY: `_bridge_labels`.
fn bridge_labels(function_name: &str, args: &Map<String, Value>) -> Vec<ToolLabel> {
    if function_name == "tool_search" {
        return vec![ToolLabel {
            kind: "tool".to_string(),
            app: "Searching tools".to_string(),
            action: first_query(args.get("queries")),
            emoji: SEARCH_EMOJI.to_string(),
            name: function_name.to_string(),
            preview: String::new(),
        }];
    }
    let count = match args.get("names") {
        Some(Value::String(_)) => 1,
        Some(Value::Array(items)) => items.len(),
        _ => 0,
    };
    let action = if count == 1 {
        "1 tool".to_string()
    } else {
        format!("{count} tools")
    };
    vec![ToolLabel {
        kind: "tool".to_string(),
        app: "Reading tool details".to_string(),
        action,
        emoji: DESCRIBE_EMOJI.to_string(),
        name: function_name.to_string(),
        preview: String::new(),
    }]
}

/// Friendly labels for one model function call.
///
/// Non-dict `function_args` counts as `{}`. `tool_search` and
/// `tool_describe` map to bridge labels; other non-`tool_call` names map
/// to a single non-local label (local-tool labels are filtered out);
/// `tool_call` fans out over `calls` (or the single args dict) with
/// unnamed entries for missing names.
///
/// PARITY: `labels_for_call`.
pub fn labels_for_call(function_name: &str, function_args: Option<&Value>) -> Vec<ToolLabel> {
    let empty = Map::new();
    let args = match function_args {
        Some(Value::Object(map)) => map,
        _ => &empty,
    };
    if function_name == "tool_search" || function_name == "tool_describe" {
        return bridge_labels(function_name, args);
    }
    if function_name != "tool_call" {
        return match label_for_tool_name(function_name, Some(&Value::Object(args.clone()))) {
            Some(label) if label.kind != "tool" => vec![label],
            _ => Vec::new(),
        };
    }
    let entries: Vec<Value> = match args.get("calls") {
        Some(Value::Array(items)) => items.clone(),
        _ => vec![Value::Object(args.clone())],
    };
    let empty_entry = Map::new();
    entries
        .iter()
        .map(|entry| {
            let entry_map = match entry {
                Value::Object(map) => map,
                _ => &empty_entry,
            };
            let arguments = entry_map.get("arguments");
            match entry_map.get("name") {
                Some(Value::String(name)) => match label_for_tool_name(name, arguments) {
                    Some(label) => label,
                    None => unnamed_label(arguments),
                },
                _ => unnamed_label(arguments),
            }
        })
        .collect()
}
