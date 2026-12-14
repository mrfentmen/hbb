//! Pure partitioning, result splicing, and rendering for mixed tool-call batches.
//!
//! PARITY: `tools/connectors/gateway/merge.py` @ a6d60ed (whole module, 223 LOC).
//!
//! Correlate all remote results by original call position, never wire `index`.
//!
//! TRANSLATION NOTES (inlined deps, same observable behavior):
//! - `names.parse_connector_name` is inlined as a bounded `splitn(3, "__")`
//!   check: exactly `connectors`, a non-empty connector, and a non-empty tool.
//!   Case is preserved; tool slugs keep internal underscores.
//! - `errors.render_connection_required` is inlined with its exact hint table
//!   (`SIDE_AGENT_HINT`, `CARD_HINT`, expired side/card/link hints) and the
//!   default-message wording. The link default hint applies only when a
//!   `connect_url` is present, exactly like upstream.
//! - `turn.connection_surface` is a thread-local slot defaulting to `"link"`
//!   (the crate convention for `ContextVar`); [`scoped_connection_surface`]
//!   binds it and restores the prior value on drop.
//! - Python mappings are `serde_json::Value` objects. Non-object calls become
//!   empty objects in `local`; non-array inputs are empty sequences (the
//!   upstream `_as_sequence` reject-strings rule). `data_use` copies through
//!   only as a non-empty array; exotic truthy shapes have no gateway use.
//! - Error `code`/`message` follow Python `or` truthiness before stringifying,
//!   with `True`/`False` spellings. Total coercion mirrors `int(total)` with
//!   a `0` fallback; `True`/`False` indices read as `1`/`0` like upstream.

use std::cell::RefCell;

use serde_json::{json, Map, Value};

/// Model-facing surface for connection links (`tools/connectors/turn.py`).
pub const CARD: &str = "card";
/// Model-facing surface for connection links (`tools/connectors/turn.py`).
pub const LINK: &str = "link";
/// Model-facing surface for connection links (`tools/connectors/turn.py`).
pub const SIDE: &str = "side";

thread_local! {
    static SURFACE: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// Active connection surface; defaults to `"link"`.
pub fn connection_surface() -> String {
    SURFACE.with(|slot| slot.borrow().clone()).unwrap_or_else(|| LINK.to_string())
}

/// Restores the prior surface on drop (the `finally: reset(token)` arm).
pub struct ConnectionSurfaceGuard {
    previous: Option<String>,
}

impl Drop for ConnectionSurfaceGuard {
    fn drop(&mut self) {
        SURFACE.with(|slot| *slot.borrow_mut() = self.previous.take());
    }
}

/// Bind `surface` for this thread; restores the prior value on drop.
pub fn scoped_connection_surface(surface: &str) -> ConnectionSurfaceGuard {
    SURFACE.with(|slot| {
        let previous = slot.borrow_mut().replace(surface.to_string());
        ConnectionSurfaceGuard { previous }
    })
}

/// One remote-bound call, in gateway request/response order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlannedCall {
    pub position: usize,
    pub name: String,
    pub connector: String,
    pub tool: String,
    pub arguments: Map<String, Value>,
}

/// Split batch: local calls, remote plans, and per-entry errors.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Partition {
    pub local: Vec<(usize, Value)>,
    /// Gateway request and response slots preserve this order.
    pub remote: Vec<PlannedCall>,
    pub errors: Vec<Value>,
}

const CONNECTION_REQUIRED: &str = "CONNECTION_REQUIRED";
const CONNECTION_EXPIRED: &str = "CONNECTION_EXPIRED";

const SIDE_AGENT_HINT: &str =
    "This app is not connected. Only the main agent can connect it, so report that back instead of trying to connect it here.";
const CARD_HINT: &str =
    "This app is not connected. Call manage_connections to open a connection card for it; there is no link to show the user.";
const EXPIRED_SIDE_AGENT_HINT: &str =
    "This app's connection expired. Only the main agent can reconnect it, so report that back instead of trying to reconnect it here.";
const EXPIRED_CARD_HINT: &str =
    "This app's connection expired. Call manage_connections with action 'reconnect' to open a connection card for it; there is no link to show the user.";
const EXPIRED_LINK_HINT: &str =
    "The connection expired. Show the user the connect_url to reconnect, then retry the call.";

const MALFORMED_NAME_MESSAGE: &str =
    "Malformed connector tool name; expected connectors__<connector>__{tool}.";
const NO_RESULT_MESSAGE: &str = "The gateway returned no result for this call.";
const UNCLAIMED_MESSAGE: &str = "No result was produced for this call.";
const GATEWAY_ERROR_MESSAGE: &str = "The gateway reported an error.";

/// Bounded `connectors__<connector>__<tool>` parse; tool keeps underscores.
fn parse_connector_name_value(name: &Value) -> Option<(String, String, String)> {
    let raw = name.as_str()?;
    let mut parts = raw.splitn(3, "__");
    let prefix = parts.next()?;
    let connector = parts.next()?;
    let tool = parts.next()?;
    if prefix != "connectors" || connector.is_empty() || tool.is_empty() {
        return None;
    }
    Some((raw.to_string(), connector.to_string(), tool.to_string()))
}

fn opt_str_value(value: &Value) -> Option<String> {
    match value {
        Value::String(s) if !s.is_empty() => Some(s.clone()),
        _ => None,
    }
}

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

/// Python `str(value)` for truthy error fields; `True`/`False` spellings kept.
fn error_string(value: Option<&Value>, fallback: &str) -> String {
    match value {
        Some(v) if is_truthy(v) => match v {
            Value::String(s) => s.clone(),
            Value::Bool(true) => "True".to_string(),
            Value::Bool(false) => "False".to_string(),
            Value::Number(n) => n.to_string(),
            _ => serde_json::to_string(v).unwrap_or_else(|_| fallback.to_string()),
        },
        _ => fallback.to_string(),
    }
}

fn error_entry(position: usize, name: &str, code: &str, message: &str) -> Value {
    json!({
        "index": position,
        "name": name,
        "error": {"code": code, "message": message},
    })
}

fn default_message(code: &str, connector: Option<&str>) -> String {
    let app = match connector {
        Some(c) if !c.is_empty() => format!("The {c} connector"),
        _ => "This connector".to_string(),
    };
    if code == CONNECTION_EXPIRED {
        format!("{app} connection for this account has expired and must be reconnected.")
    } else {
        format!("{app} is not connected for this account.")
    }
}

fn side_hint(code: &str) -> &'static str {
    if code == CONNECTION_EXPIRED {
        EXPIRED_SIDE_AGENT_HINT
    } else {
        SIDE_AGENT_HINT
    }
}

fn card_hint(code: &str) -> &'static str {
    if code == CONNECTION_EXPIRED {
        EXPIRED_CARD_HINT
    } else {
        CARD_HINT
    }
}

fn render_connection_required(
    connector: Option<&str>,
    message: &str,
    connect_url: Option<&str>,
    hint: Option<&str>,
    surface: &str,
    code: &str,
) -> Map<String, Value> {
    let mut payload = Map::new();
    payload.insert("code".to_string(), json!(code));
    let text = if message.is_empty() {
        default_message(code, connector)
    } else {
        message.to_string()
    };
    payload.insert("message".to_string(), json!(text));
    if let Some(c) = connector {
        if !c.is_empty() {
            payload.insert("connector".to_string(), json!(c));
        }
    }
    if surface == SIDE {
        payload.insert("hint".to_string(), json!(side_hint(code)));
        return payload;
    }
    if surface == CARD {
        payload.insert("connect_card_available".to_string(), json!(true));
        payload.insert("hint".to_string(), json!(card_hint(code)));
        return payload;
    }
    let mut hint = hint.filter(|h| !h.is_empty()).map(str::to_string);
    if let Some(url) = connect_url {
        if !url.is_empty() {
            payload.insert("connect_url".to_string(), json!(url));
            if hint.is_none() && code == CONNECTION_EXPIRED {
                hint = Some(EXPIRED_LINK_HINT.to_string());
            }
        }
    }
    if let Some(h) = hint {
        payload.insert("hint".to_string(), json!(h));
    }
    payload
}

/// Treat malformed input as per-entry errors so sibling calls still run.
pub fn partition_calls(calls: &Value) -> Partition {
    let seq: &[Value] = match calls {
        Value::Array(items) => items,
        _ => &[],
    };
    let mut local: Vec<(usize, Value)> = Vec::new();
    let mut remote: Vec<PlannedCall> = Vec::new();
    let mut errors: Vec<Value> = Vec::new();
    for (position, call) in seq.iter().enumerate() {
        let obj = call.as_object();
        let name = obj.and_then(|o| o.get("name"));
        if let Some(parsed) = name.and_then(parse_connector_name_value) {
            let arguments = obj
                .and_then(|o| o.get("arguments"))
                .and_then(|v| v.as_object())
                .cloned()
                .unwrap_or_default();
            remote.push(PlannedCall {
                position,
                name: parsed.0,
                connector: parsed.1,
                tool: parsed.2,
                arguments,
            });
            continue;
        }
        let claims_prefix = matches!(
            name.and_then(|n| n.as_str()),
            Some(s) if s.starts_with("connectors__")
        );
        if claims_prefix {
            let raw = name.and_then(|n| n.as_str()).unwrap_or("");
            errors.push(error_entry(position, raw, "TOOL_NOT_FOUND", MALFORMED_NAME_MESSAGE));
            continue;
        }
        let kept = if obj.is_some() {
            call.clone()
        } else {
            json!({})
        };
        local.push((position, kept));
    }
    Partition {
        local,
        remote,
        errors,
    }
}

/// Shared connection shape so links render consistently for the model.
///
/// Transport details (`status`, `request_id`) stay in the logs.
pub fn render_remote_entry(planned: &PlannedCall, remote: &Value) -> Value {
    let obj = remote.as_object();
    let error = obj.and_then(|o| o.get("error")).filter(|v| v.is_object());
    let account = obj.and_then(|o| o.get("account")).and_then(opt_str_value);
    if error.is_none() {
        let data = obj.and_then(|o| o.get("data")).cloned().unwrap_or(Value::Null);
        let mut entry = Map::new();
        entry.insert("index".to_string(), json!(planned.position));
        entry.insert("name".to_string(), json!(planned.name.clone()));
        entry.insert("response".to_string(), data);
        let data_use = obj
            .and_then(|o| o.get("data_use"))
            .and_then(|v| v.as_array())
            .filter(|items| !items.is_empty());
        if let Some(items) = data_use {
            entry.insert("data_use".to_string(), Value::Array(items.clone()));
        }
        if let Some(a) = account {
            entry.insert("account".to_string(), json!(a));
        }
        return Value::Object(entry);
    }
    let err = error.and_then(|v| v.as_object()).cloned().unwrap_or_default();
    let code = error_string(err.get("code"), "PROVIDER_ERROR");
    let message = error_string(err.get("message"), GATEWAY_ERROR_MESSAGE);
    let connector = err.get("connector").and_then(opt_str_value);
    let hint = err.get("hint").and_then(opt_str_value);
    let family = err.get("family").and_then(opt_str_value);
    let payload = if code == CONNECTION_REQUIRED || code == CONNECTION_EXPIRED {
        let fallback = connector.clone().unwrap_or_else(|| planned.connector.clone());
        let connect_url = err.get("connect_url").and_then(opt_str_value);
        let mut payload = render_connection_required(
            if fallback.is_empty() { None } else { Some(fallback.as_str()) },
            message.as_str(),
            connect_url.as_deref(),
            hint.as_deref(),
            connection_surface().as_str(),
            code.as_str(),
        );
        if let Some(id) = err.get("connection_id").and_then(opt_str_value) {
            payload.insert("connection_id".to_string(), json!(id));
        }
        if let Some(f) = &family {
            payload.insert("family".to_string(), json!(f));
        }
        payload
    } else {
        let mut payload = Map::new();
        payload.insert("code".to_string(), json!(code));
        payload.insert("message".to_string(), json!(message));
        if let Some(c) = connector {
            payload.insert("connector".to_string(), json!(c));
        }
        if let Some(h) = hint {
            payload.insert("hint".to_string(), json!(h));
        }
        if let Some(f) = family {
            payload.insert("family".to_string(), json!(f));
        }
        payload
    };
    let mut entry = Map::new();
    entry.insert("index".to_string(), json!(planned.position));
    entry.insert("name".to_string(), json!(planned.name.clone()));
    entry.insert("error".to_string(), Value::Object(payload));
    if let Some(a) = account {
        entry.insert("account".to_string(), json!(a));
    }
    Value::Object(entry)
}

/// Correlate results by request slot; missing slots become per-entry errors.
pub fn splice_remote_results(planned: &[PlannedCall], remote_results: &Value) -> Vec<Value> {
    let results: &[Value] = match remote_results {
        Value::Array(items) => items,
        _ => &[],
    };
    planned
        .iter()
        .enumerate()
        .map(|(slot, plan)| {
            if slot < results.len() && results[slot].is_object() {
                render_remote_entry(plan, &results[slot])
            } else {
                error_entry(plan.position, plan.name.as_str(), "PROVIDER_ERROR", NO_RESULT_MESSAGE)
            }
        })
        .collect()
}

/// Mark every planned slot with the same gateway failure.
///
/// Upstream's keyword-only default `code="PROVIDER_ERROR"` is passed
/// explicitly by callers.
pub fn fill_remote_failure(planned: &[PlannedCall], message: &str, code: &str) -> Vec<Value> {
    planned
        .iter()
        .map(|plan| error_entry(plan.position, plan.name.as_str(), code, message))
        .collect()
}

fn unclaimed_entry(position: usize) -> Value {
    error_entry(position, "", "PROVIDER_ERROR", UNCLAIMED_MESSAGE)
}

fn coerce_total(total: &Value) -> usize {
    let count: i64 = match total {
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                i
            } else if let Some(u) = n.as_u64() {
                i64::try_from(u).unwrap_or(0)
            } else {
                n.as_f64().map_or(0, |f| f.trunc() as i64)
            }
        }
        Value::String(s) => s.trim().parse::<i64>().unwrap_or(0),
        Value::Bool(b) => i64::from(*b),
        _ => 0,
    };
    count.max(0) as usize
}

/// Preserve call order and fill unclaimed slots with per-entry errors.
pub fn assemble_results(total: &Value, entry_groups: &[Value]) -> Value {
    let slot_count = coerce_total(total);
    let mut slots: Vec<Option<Value>> = vec![None; slot_count];
    for group in entry_groups {
        let entries: &[Value] = match group {
            Value::Array(items) => items,
            _ => continue,
        };
        for entry in entries {
            let Some(obj) = entry.as_object() else {
                continue;
            };
            let index: Option<usize> = match obj.get("index") {
                Some(Value::Number(n)) => n.as_i64().and_then(|i| usize::try_from(i).ok()),
                Some(Value::Bool(b)) => Some(usize::from(*b)),
                _ => None,
            };
            if let Some(i) = index {
                if i < slots.len() && slots[i].is_none() {
                    slots[i] = Some(entry.clone());
                }
            }
        }
    }
    let mut merged: Vec<Value> = Vec::with_capacity(slots.len());
    for (position, slot) in slots.into_iter().enumerate() {
        merged.push(slot.unwrap_or_else(|| unclaimed_entry(position)));
    }
    let error_count = merged
        .iter()
        .filter(|e| e.as_object().is_some_and(|o| o.contains_key("error")))
        .count();
    json!({
        "results": merged,
        "success_count": merged.len().saturating_sub(error_count),
        "error_count": error_count,
        "total_count": merged.len(),
    })
}
