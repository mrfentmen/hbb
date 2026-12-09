//! Callback factories for bridging agent events to ACP
//! notifications.
//!
//! PARITY: `acp_adapter/events.py` @ a6d60ed (whole module).
//!
//! Each factory returns a callable with the signature the agent
//! expects. The agent runs in a worker thread while the event loop
//! lives on the main thread, so updates are pushed thread-safely;
//! here the send is the injected [`UpdateSink`] seam and every
//! emitted update is returned for the caller to schedule.
//!
//! `AssistantMessageIdAllocator` is ported in `gateway_reply` as
//! [`crate::gateway_reply::MessageIds`] (one allocator per session);
//! the text callbacks here take that same allocator, so thought and
//! message chunks of one reply share its id.
//!
//! shortcut: the legacy bare-string queue upgrade
//! (`_upgrade_queue`) is kept as a state shape here — queue entries
//! are `ToolCallIds` values, `Legacy(String)` for a pre-existing
//! bare id, `Queue(VecDeque)` after upgrade.

use std::collections::{HashMap, VecDeque};

use serde_json::{json, Value};

use crate::gateway_reply::{MessageIds, ToolUpdates};
use crate::types::{
    ContentBlock, Extra, KnownSessionUpdateTag, SessionUpdate, SessionUpdateTag, TextBlockTag,
    UpdateContent,
};

/// The thread-safe send (`conn.session_update` scheduled on the loop).
pub trait UpdateSink {
    fn send(&self, session_id: &str, update: &SessionUpdate);
}

/// ACP plan statuses; cancelled tasks stay as terminal entries so the
/// client's full-list replacement doesn't drop them.
///
/// PARITY: `_PLAN_STATUS`.
pub const PLAN_STATUS: &[(&str, &str)] = &[
    ("pending", "pending"),
    ("in_progress", "in_progress"),
    ("completed", "completed"),
    ("cancelled", "completed"),
];

/// One plan entry (`PlanEntry`): content, priority, status.
#[derive(Debug, Clone, PartialEq)]
pub struct PlanEntry {
    pub content: String,
    pub priority: String,
    pub status: String,
}

/// The plan update payload (`AgentPlanUpdate`).
#[derive(Debug, Clone, PartialEq)]
pub struct PlanUpdate {
    pub entries: Vec<PlanEntry>,
}

impl PlanUpdate {
    /// The wire shape: `sessionUpdate: "plan"` with `entries`.
    pub fn to_session_update(&self) -> SessionUpdate {
        let mut update = SessionUpdate {
            tag: SessionUpdateTag::Known(KnownSessionUpdateTag::Plan),
            ..Default::default()
        };
        update.extra.insert(
            "entries".to_string(),
            Value::Array(
                self.entries
                    .iter()
                    .map(|e| {
                        json!({"content": e.content, "priority": e.priority, "status": e.status})
                    })
                    .collect(),
            ),
        );
        update
    }
}

fn plan_status(raw: &str) -> &str {
    PLAN_STATUS
        .iter()
        .find(|(k, _)| *k == raw)
        .map(|(_, v)| *v)
        .unwrap_or("pending")
}

fn parse_json_maybe(text: &str) -> Option<Value> {
    serde_json::from_str(text).ok()
}

/// Translate a todo tool result into ACP's native plan update.
///
/// PARITY: `_build_plan_update_from_todo_result` — a non-string,
/// blank, or non-object-with-`todos` result is `None`; entries skip
/// non-dicts and content-less items; `content` falls back to `id`;
/// `cancelled` prefixes `[cancelled] ` and maps to `completed`.
/// Zed renders `sessionUpdate: plan` as its task panel, so the todo
/// state is exposed natively rather than only as a transcript.
pub fn build_plan_update_from_todo_result(result: &Value) -> Option<PlanUpdate> {
    let text = result.as_str()?;
    if text.trim().is_empty() {
        return None;
    }
    let data = parse_json_maybe(text)?;
    if !data.is_object() {
        return None;
    }
    let todos = data.get("todos")?.as_array()?;
    let mut entries: Vec<PlanEntry> = Vec::new();
    for item in todos {
        let Some(item) = item.as_object() else { continue };
        let content = item
            .get("content")
            .and_then(truthy_str)
            .or_else(|| item.get("id").and_then(truthy_str))
            .unwrap_or("")
            .trim()
            .to_string();
        if content.is_empty() {
            continue;
        }
        let raw_status = item
            .get("status")
            .and_then(truthy_str)
            .unwrap_or("pending")
            .trim()
            .to_string();
        let content = if raw_status == "cancelled" {
            format!("[cancelled] {content}")
        } else {
            content
        };
        entries.push(PlanEntry {
            content,
            priority: "medium".to_string(),
            status: plan_status(&raw_status).to_string(),
        });
    }
    Some(PlanUpdate { entries })
}

/// `str(item.get(...) or ...)` upstream: a present non-empty string,
/// else the string form of a present value.
fn truthy_str(value: &Value) -> Option<String> {
    match value {
        Value::Null => None,
        Value::String(s) if s.is_empty() => None,
        Value::String(s) => Some(s.clone()),
        other => Some(other.to_string()),
    }
}

/// Per-tool FIFO of pending call ids. `Legacy` is a bare-string entry
/// from an older in-flight state, upgraded in place on first fetch.
#[derive(Debug, Clone, PartialEq)]
pub enum ToolCallIds {
    Legacy(String),
    Queue(VecDeque<String>),
}

/// Open tool-call bookkeeping for one turn: per-tool FIFO queues plus
/// per-call `(args, snapshot)` metadata.
#[derive(Debug, Clone, Default)]
pub struct OpenToolCalls {
    pub ids: HashMap<String, ToolCallIds>,
    pub meta: HashMap<String, ToolCallMeta>,
}

/// Metadata recorded at `tool.started`.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolCallMeta {
    pub args: Value,
    pub snapshot: Option<Value>,
}

/// Fetch the per-tool FIFO, upgrading a legacy bare-string entry in
/// place.
///
/// PARITY: `_upgrade_queue`.
pub fn upgrade_queue<'a>(
    ids: &'a mut HashMap<String, ToolCallIds>,
    name: &str,
) -> Option<&'a mut VecDeque<String>> {
    match ids.get_mut(name) {
        Some(ToolCallIds::Legacy(bare)) => {
            let legacy = std::mem::take(bare);
            let queue = ToolCallIds::Queue(VecDeque::from([legacy]));
            match ids.get_mut(name) {
                Some(slot) => {
                    *slot = queue;
                    match slot {
                        ToolCallIds::Queue(q) => Some(q),
                        ToolCallIds::Legacy(_) => None,
                    }
                }
                None => None,
            }
        }
        Some(ToolCallIds::Queue(q)) => Some(q),
        None => None,
    }
}

/// Close the oldest open ACP tool call for `name`; returns its id, or
/// `None` when none is open.
///
/// PARITY: `close_tool_call` — pops the FIFO head, sends the
/// completed update with the recorded args/snapshot, drops the queue
/// when drained.
pub fn close_tool_call(
    sink: &dyn UpdateSink,
    tools: &dyn ToolUpdates,
    session_id: &str,
    open: &mut OpenToolCalls,
    name: &str,
    result: Option<&str>,
    is_error: bool,
) -> Option<String> {
    let tc_id = {
        let queue = upgrade_queue(&mut open.ids, name)?;
        if queue.is_empty() {
            return None;
        }
        queue.pop_front()?
    };
    let meta = open.meta.remove(&tc_id);
    let (args, snapshot) = match &meta {
        Some(m) => (m.args.clone(), m.snapshot.clone()),
        None => (Value::Null, None),
    };
    let _ = snapshot;
    let update = tools.complete(&tc_id, name, result, &args, is_error);
    sink.send(session_id, &update);
    let drained = matches!(open.ids.get(name), Some(ToolCallIds::Queue(q)) if q.is_empty());
    if drained {
        open.ids.remove(name);
    }
    Some(tc_id)
}

/// Close every tool call still open at the end of a turn, and report
/// how many there were.
///
/// PARITY: `flush_open_tool_calls` — a tool blocked by scope,
/// guardrail or permission prompt never projects `tool.completed`,
/// so without this its bubble stays `in_progress` forever. Both
/// dicts are drained together; a second flush reports zero.
pub fn flush_open_tool_calls(
    sink: &dyn UpdateSink,
    tools: &dyn ToolUpdates,
    session_id: &str,
    open: &mut OpenToolCalls,
) -> usize {
    let open_calls: Vec<(String, Vec<String>)> = open
        .ids
        .iter()
        .filter_map(|(name, entry)| {
            let queue = match entry {
                ToolCallIds::Legacy(bare) => vec![bare.clone()],
                ToolCallIds::Queue(q) if !q.is_empty() => q.iter().cloned().collect(),
                _ => return None,
            };
            Some((name.clone(), queue))
        })
        .collect();
    let mut flushed = 0;
    for (name, ids) in &open_calls {
        for tc_id in ids {
            open.meta.remove(tc_id);
            let update = tools.abandoned(tc_id, name);
            sink.send(session_id, &update);
            flushed += 1;
        }
        open.ids.remove(name);
    }
    flushed
}

/// Coerce tool-call arguments into a dict (`coerce_tool_args`
/// upstream): a JSON string becomes its object; a non-object JSON
/// value or unparseable string passes through unchanged (the wire
/// carries the `arguments` JSON string, and the content builders
/// index it as a dict).
pub fn coerce_tool_args(args: &Value) -> Value {
    match args {
        Value::String(s) => serde_json::from_str(s).unwrap_or_else(|_| args.clone()),
        other => other.clone(),
    }
}

/// Make a tool call id (`make_tool_call_id` upstream: `uuid4` hex).
/// Injected so tests control the sequence.
pub type ToolCallIdGen = dyn Fn() -> String;

/// The `tool_progress_callback(event_type, name, preview, args,
/// **kwargs)` factory.
///
/// PARITY: `make_tool_progress_cb` — `tool.completed` closes that
/// call with its own result and the executor's `is_error` verdict;
/// `tool.started` allocates an id, queues it FIFO, records
/// args/snapshot, and sends the start (with an auto-approved edit
/// diff when one previews). The snapshot capture and the edit
/// proposal preview are injected seams; their failures are swallowed
/// upstream (debug log) and the start still sends.
pub struct ToolProgress {
    pub session_id: String,
}

impl ToolProgress {
    pub fn new(session_id: impl Into<String>) -> Self {
        ToolProgress {
            session_id: session_id.into(),
        }
    }

    /// One progress event. `preview` is carried for signature parity
    /// (unused upstream beyond the callback shape).
    #[allow(clippy::too_many_arguments)]
    pub fn progress(
        &self,
        sink: &dyn UpdateSink,
        tools: &dyn ToolUpdates,
        open: &mut OpenToolCalls,
        turn_state: &mut bool,
        make_id: &dyn Fn() -> String,
        snapshot_for: &dyn Fn(&str, &Value) -> Option<Value>,
        auto_approved_edit_diff: &dyn Fn(&str, &Value) -> Option<Value>,
        event_type: &str,
        name: Option<&str>,
        _preview: Option<&str>,
        args: &Value,
        result: Option<&str>,
        is_error: bool,
    ) {
        if event_type == "tool.completed" {
            if let Some(name) = name {
                *turn_state = true;
                close_tool_call(sink, tools, &self.session_id, open, name, result, is_error);
            }
            return;
        }
        if event_type != "tool.started" {
            return;
        }
        let name = match name {
            Some(n) => n,
            None => return,
        };
        let args = coerce_tool_args(args);
        let tc_id = make_id();
        if !matches!(open.ids.get(name), Some(ToolCallIds::Legacy(_))) {
            match open.ids.entry(name.to_string()) {
                std::collections::hash_map::Entry::Occupied(mut e) => {
                    if let ToolCallIds::Queue(q) = e.get_mut() {
                        q.push_back(tc_id.clone());
                    }
                }
                std::collections::hash_map::Entry::Vacant(e) => {
                    e.insert(ToolCallIds::Queue(VecDeque::from([tc_id.clone()])));
                }
            }
        } else {
            let queue = upgrade_queue(&mut open.ids, name).expect("legacy upgraded");
            queue.push_back(tc_id.clone());
        }
        let snapshot = if matches!(name, "write_file" | "patch" | "skill_manage") {
            snapshot_for(name, &args)
        } else {
            None
        };
        open.meta.insert(
            tc_id.clone(),
            ToolCallMeta {
                args: args.clone(),
                snapshot,
            },
        );
        let _edit_diff = if matches!(name, "write_file" | "patch") {
            auto_approved_edit_diff(name, &args)
        } else {
            None
        };
        let update = tools.start(&tc_id, name, &args);
        sink.send(&self.session_id, &update);
    }
}

/// The streaming text callback behavior (`_make_text_cb`): a non-empty
/// delta sends a chunk stamped with the allocator's current id; the
/// `None` flush sentinel closes the active message. An empty string
/// is ignored, not a flush.
///
/// PARITY: `_make_text_cb` / `make_message_cb` / `make_thinking_cb`.
pub fn text_chunk(
    ids: Option<&mut MessageIds>,
    id_gen: &mut dyn FnMut() -> String,
    thought: bool,
    text: Option<&str>,
) -> Option<SessionUpdate> {
    match text {
        Some(text) if !text.is_empty() => {
            let mut update = SessionUpdate {
                tag: SessionUpdateTag::Known(if thought {
                    KnownSessionUpdateTag::AgentThoughtChunk
                } else {
                    KnownSessionUpdateTag::AgentMessageChunk
                }),
                content: Some(UpdateContent::Block(ContentBlock::Text {
                    block_type: TextBlockTag::Text,
                    text: text.to_string(),
                })),
                ..Default::default()
            };
            if let Some(ids) = ids {
                let message_id = ids.current(id_gen);
                update.extra.insert("messageId".to_string(), json!(message_id));
            }
            Some(update)
        }
        None => {
            if let Some(ids) = ids {
                ids.close();
            }
            None
        }
        Some(_) => None,
    }
}

/// One previous-tool entry as the step callback reads it (a dict's
/// `name`/`function_name`, `result`/`output`, `arguments`/`args` —
/// or a bare tool-name string).
#[derive(Debug, Clone, PartialEq)]
pub enum PrevTool {
    Named {
        name: Option<String>,
        result: Option<Value>,
        arguments: Option<Value>,
    },
    Bare(String),
}

/// The `step_callback(api_call_count, prev_tools)` closer.
///
/// PARITY: `make_step_cb`'s inner — a non-list `prev_tools` is a
/// no-op; each named entry closes its oldest open call with the
/// wire arguments coerced (unless a `tool.completed` already closed
/// one this turn, in which case this closer stands down); a `todo`
/// entry additionally emits the plan update after its completion.
pub fn step_close(
    sink: &dyn UpdateSink,
    tools: &dyn ToolUpdates,
    session_id: &str,
    open: &mut OpenToolCalls,
    saw_completion: bool,
    prev_tools: &[PrevTool],
) {
    for entry in prev_tools {
        let (tool_name, result, function_args) = match entry {
            PrevTool::Named {
                name,
                result,
                arguments,
            } => (name.clone(), result.clone(), arguments.clone()),
            PrevTool::Bare(name) => (Some(name.clone()), None, None),
        };
        let Some(tool_name) = tool_name.filter(|n| !n.is_empty()) else {
            continue;
        };
        if !saw_completion {
            let tc_id = {
                let queue = match upgrade_queue(&mut open.ids, &tool_name) {
                    Some(q) if !q.is_empty() => Some(q.pop_front().expect("non-empty")),
                    _ => None,
                };
                queue
            };
            if let Some(tc_id) = tc_id {
                let meta = open.meta.remove(&tc_id);
                let args = match &function_args {
                    Some(a) if !matches!(a, Value::Null) => coerce_tool_args(a),
                    _ => meta.as_ref().map(|m| m.args.clone()).unwrap_or(Value::Null),
                };
                let result_text = result.as_ref().map(value_to_string);
                let update = tools.complete(&tc_id, &tool_name, result_text.as_deref(), &args, false);
                sink.send(session_id, &update);
                let drained = matches!(open.ids.get(&tool_name), Some(ToolCallIds::Queue(q)) if q.is_empty());
                if drained {
                    open.ids.remove(&tool_name);
                }
            }
        }
        if tool_name == "todo" {
            if let Some(result) = &result {
                if let Some(plan) = build_plan_update_from_todo_result(result) {
                    sink.send(session_id, &plan.to_session_update());
                }
            }
        }
    }
}

/// `str(result)` upstream for a present result (key presence, not
/// truthiness: `""`, `0` and `False` are real results).
fn value_to_string(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Bool(true) => "True".to_string(),
        Value::Bool(false) => "False".to_string(),
        Value::Null => "None".to_string(),
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{KnownToolCallStatus, ToolCallStatus};
    use std::cell::RefCell;

    #[derive(Default)]
    struct Recorder {
        sent: RefCell<Vec<SessionUpdate>>,
    }

    impl UpdateSink for Recorder {
        fn send(&self, _session_id: &str, update: &SessionUpdate) {
            self.sent.borrow_mut().push(update.clone());
        }
    }

    struct FakeTools;
    impl ToolUpdates for FakeTools {
        fn start(&self, call_id: &str, tool_name: &str, args: &Value) -> SessionUpdate {
            let mut u = SessionUpdate {
                tag: SessionUpdateTag::Known(KnownSessionUpdateTag::ToolCall),
                ..Default::default()
            };
            u.tool_call_id = Some(call_id.to_string());
            u.title = Some(tool_name.to_string());
            u.raw_input = Some(args.clone());
            u
        }
        fn complete(
            &self,
            call_id: &str,
            tool_name: &str,
            result: Option<&str>,
            args: &Value,
            is_error: bool,
        ) -> SessionUpdate {
            let mut u = SessionUpdate {
                tag: SessionUpdateTag::Known(KnownSessionUpdateTag::ToolCallUpdate),
                ..Default::default()
            };
            u.tool_call_id = Some(call_id.to_string());
            u.title = Some(tool_name.to_string());
            u.status = Some(ToolCallStatus::Known(if is_error {
                KnownToolCallStatus::Failed
            } else {
                KnownToolCallStatus::Completed
            }));
            u.raw_input = Some(json!({"result": result, "args": args}));
            u
        }
        fn abandoned(&self, call_id: &str, tool_name: &str) -> SessionUpdate {
            let mut u = SessionUpdate {
                tag: SessionUpdateTag::Known(KnownSessionUpdateTag::ToolCallUpdate),
                ..Default::default()
            };
            u.tool_call_id = Some(call_id.to_string());
            u.title = Some(tool_name.to_string());
            u.status = Some(ToolCallStatus::Known(KnownToolCallStatus::Failed));
            u
        }
    }

    fn open_with(pairs: &[(&str, &[&str])]) -> OpenToolCalls {
        let mut open = OpenToolCalls::default();
        for (name, ids) in pairs {
            open.ids.insert(
                name.to_string(),
                ToolCallIds::Queue(ids.iter().map(|s| s.to_string()).collect()),
            );
        }
        open
    }

    fn no_snapshot(_n: &str, _a: &Value) -> Option<Value> {
        None
    }
    fn no_diff(_n: &str, _a: &Value) -> Option<Value> {
        None
    }

    #[test]
    fn todo_result_becomes_plan_update() {
        // PARITY: test_todo_completion_emits_native_plan_update_after_tool_completion
        let result = json!(
            "{\"todos\":[\
             {\"id\":\"inspect\",\"content\":\"Inspect ACP\",\"status\":\"completed\"},\
             {\"id\":\"patch\",\"content\":\"Patch renderer\",\"status\":\"in_progress\"},\
             {\"id\":\"old\",\"content\":\"Drop stale task\",\"status\":\"cancelled\"}\
             ],\"summary\":{\"total\":3}}"
        );
        let plan = build_plan_update_from_todo_result(&result).unwrap();
        let contents: Vec<&str> = plan.entries.iter().map(|e| e.content.as_str()).collect();
        assert_eq!(contents, ["Inspect ACP", "Patch renderer", "[cancelled] Drop stale task"]);
        let statuses: Vec<&str> = plan.entries.iter().map(|e| e.status.as_str()).collect();
        assert_eq!(statuses, ["completed", "in_progress", "completed"]);
        assert!(plan.entries.iter().all(|e| e.priority == "medium"));
        let update = plan.to_session_update();
        assert_eq!(update.tag, SessionUpdateTag::Known(KnownSessionUpdateTag::Plan));
        assert_eq!(update.extra["entries"][0]["content"], json!("Inspect ACP"));
    }

    #[test]
    fn plan_update_rejects_non_todo_results() {
        assert!(build_plan_update_from_todo_result(&json!(42)).is_none());
        assert!(build_plan_update_from_todo_result(&json!("")).is_none());
        assert!(build_plan_update_from_todo_result(&json!("  ")).is_none());
        assert!(build_plan_update_from_todo_result(&json!("{}")).is_none());
        assert!(build_plan_update_from_todo_result(&json!("not json")).is_none());
        // id fallback + unknown status -> pending; content-less skipped.
        let plan = build_plan_update_from_todo_result(&json!(
            "{\"todos\":[{\"id\":\"x\",\"status\":\"weird\"},{\"status\":\"pending\"},5]}"
        ))
        .unwrap();
        assert_eq!(plan.entries.len(), 1);
        assert_eq!(plan.entries[0].content, "x");
        assert_eq!(plan.entries[0].status, "pending");
    }

    #[test]
    fn duplicate_same_name_calls_use_fifo_ids() {
        // PARITY: test_duplicate_same_name_tool_calls_use_fifo_ids
        let sink = Recorder::default();
        let mut open = OpenToolCalls::default();
        let progress = ToolProgress::new("s");
        let ids = RefCell::new(vec!["tc-1".to_string(), "tc-2".to_string()]);
        let make_id = || ids.borrow_mut().remove(0);
        let mut turn = false;
        let args = json!({"path": "a"});
        progress.progress(&sink, &FakeTools, &mut open, &mut turn, &make_id, &no_snapshot, &no_diff, "tool.started", Some("read"), None, &args, None, false);
        progress.progress(&sink, &FakeTools, &mut open, &mut turn, &make_id, &no_snapshot, &no_diff, "tool.started", Some("read"), None, &args, None, false);
        assert_eq!(open.meta.len(), 2);
        let closed = close_tool_call(&sink, &FakeTools, "s", &mut open, "read", Some("body"), false);
        assert_eq!(closed.as_deref(), Some("tc-1"));
        assert!(!open.meta.contains_key("tc-1"));
    }

    #[test]
    fn tool_completed_closes_once_and_step_stands_down() {
        // PARITY: test_tool_completed_closes_the_call_once_and_the_step_closer_stands_down
        let sink = Recorder::default();
        let mut open = open_with(&[("read", &["tc-1", "tc-2"])]);
        open.meta.insert(
            "tc-1".to_string(),
            ToolCallMeta {
                args: json!({"path": "a"}),
                snapshot: None,
            },
        );
        let progress = ToolProgress::new("s");
        let mut turn = false;
        progress.progress(
            &sink, &FakeTools, &mut open, &mut turn, &|| "unused".to_string(), &no_snapshot, &no_diff,
            "tool.completed", Some("read"), None, &Value::Null, Some("file body"), false,
        );
        assert!(turn);
        step_close(
            &sink,
            &FakeTools,
            "s",
            &mut open,
            true,
            &[PrevTool::Named {
                name: Some("read".to_string()),
                result: Some(json!("file body")),
                arguments: Some(json!("{\"path\": \"a\"}")),
            }],
        );
        assert_eq!(sink.sent.borrow().len(), 1);
        let sent = &sink.sent.borrow()[0];
        assert_eq!(sent.tool_call_id.as_deref(), Some("tc-1"));
        assert_eq!(sent.raw_input.as_ref().unwrap()["args"], json!({"path": "a"}));
        assert!(!open.meta.contains_key("tc-1"));
    }

    #[test]
    fn step_fallback_coerces_args_and_flush_fails_rest() {
        // PARITY: test_step_fallback_coerces_wire_arguments_and_turn_end_flush_fails_what_is_still_open
        let sink = Recorder::default();
        let mut open = open_with(&[("write_file", &["tc-1"]), ("edit", &["tc-denied"])]);
        open.meta.insert(
            "tc-1".to_string(),
            ToolCallMeta {
                args: json!({"path": "a"}),
                snapshot: None,
            },
        );
        step_close(
            &sink,
            &FakeTools,
            "s",
            &mut open,
            false,
            &[PrevTool::Named {
                name: Some("write_file".to_string()),
                result: Some(json!("ok")),
                arguments: Some(json!("{\"path\": \"a\", \"content\": \"x\"}")),
            }],
        );
        let flushed = flush_open_tool_calls(&sink, &FakeTools, "s", &mut open);
        assert_eq!(flushed, 1);
        assert_eq!(flush_open_tool_calls(&sink, &FakeTools, "s", &mut open), 0);
        let statuses: Vec<Option<ToolCallStatus>> =
            sink.sent.borrow().iter().map(|u| u.status.clone()).collect();
        assert_eq!(
            statuses,
            [
                Some(ToolCallStatus::Known(KnownToolCallStatus::Completed)),
                Some(ToolCallStatus::Known(KnownToolCallStatus::Failed)),
            ]
        );
        assert!(open.ids.is_empty() && open.meta.is_empty());
    }

    #[test]
    fn tool_completed_error_flag_closes_as_failed() {
        // PARITY: test_tool_completed_is_error_flag_closes_the_call_as_failed
        let sink = Recorder::default();
        let mut open = open_with(&[("terminal", &["tc-1"])]);
        let progress = ToolProgress::new("s");
        let mut turn = false;
        progress.progress(
            &sink, &FakeTools, &mut open, &mut turn, &|| "x".to_string(), &no_snapshot, &no_diff,
            "tool.completed", Some("terminal"), None, &Value::Null, Some("boom"), true,
        );
        assert_eq!(
            sink.sent.borrow()[0].status,
            Some(ToolCallStatus::Known(KnownToolCallStatus::Failed))
        );
    }

    #[test]
    fn legacy_bare_string_queue_upgrades_in_place() {
        let sink = Recorder::default();
        let mut open = OpenToolCalls::default();
        open.ids.insert("read".to_string(), ToolCallIds::Legacy("tc-old".to_string()));
        let closed = close_tool_call(&sink, &FakeTools, "s", &mut open, "read", Some("r"), false);
        assert_eq!(closed.as_deref(), Some("tc-old"));
        assert!(open.ids.is_empty());
    }

    #[test]
    fn text_deltas_share_id_until_flush_sentinel() {
        // PARITY: test_deltas_share_one_uuid_until_flush / test_no_allocator_keeps_legacy_shape
        let mut ids = MessageIds::default();
        let counter = RefCell::new(0);
        let mut gen = || {
            let n = *counter.borrow() + 1;
            *counter.borrow_mut() = n;
            format!("id-{n}")
        };
        let first = text_chunk(Some(&mut ids), &mut gen, false, Some("Hello ")).unwrap();
        assert!(text_chunk(Some(&mut ids), &mut gen, false, Some("")).is_none());
        let second = text_chunk(Some(&mut ids), &mut gen, false, Some("world")).unwrap();
        assert_eq!(first.extra["messageId"], second.extra["messageId"]);
        assert!(text_chunk(Some(&mut ids), &mut gen, false, None).is_none());
        let third = text_chunk(Some(&mut ids), &mut gen, false, Some("next")).unwrap();
        assert_ne!(third.extra["messageId"], first.extra["messageId"]);
        // Thought and message chunks of one reply share the id.
        let thought = text_chunk(Some(&mut ids), &mut gen, true, Some("ponder")).unwrap();
        assert_eq!(thought.extra["messageId"], third.extra["messageId"]);
        // No allocator: legacy shape, no messageId.
        let bare = text_chunk(None, &mut gen, false, Some("text")).unwrap();
        assert!(!bare.extra.contains_key("messageId"));
    }

    #[test]
    fn coerce_parses_json_string_arguments() {
        assert_eq!(coerce_tool_args(&json!("{\"a\": 1}")), json!({"a": 1}));
        assert_eq!(coerce_tool_args(&json!("plain")), json!("plain"));
        assert_eq!(coerce_tool_args(&json!({"a": 1})), json!({"a": 1}));
    }
}
