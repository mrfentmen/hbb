//! How a gateway turn's reply reaches the editor: messageId grouping,
//! exactly-once final text, tool and permission bubbles closed as the
//! in-process agent closed them.
//!
//! PARITY: `acp_adapter/gateway_reply.py` @ a6d60ed (whole module).
//! Upstream this is a mixin over `GatewayACPAgent` state (`_conn`,
//! `_streamed`, `_segments`, `_tool_args`, `_message_ids`, `_cut`) with
//! async `session_update` sends. Here the same state is one struct whose
//! methods return the `SessionUpdate`s to send (empty when upstream
//! would have had no connection); the `acp_adapter.tools` builders
//! (`build_tool_start` / `build_tool_complete` / `build_tool_abandoned`,
//! the plan builder) enter as the injected [`ToolUpdates`] / plan seam,
//! since the tools module is a separate row.

use std::collections::{HashMap, HashSet};

use serde_json::{json, Value};

use crate::types::{
    ContentBlock, KnownSessionUpdateTag, KnownToolCallStatus, PermissionOption,
    PermissionOutcome, RequestPermissionResult, SessionUpdate, SessionUpdateTag,
    TextBlockTag, ToolCallStatus, UpdateContent,
};

/// PARITY: `INTERRUPT_WAITING_FOR_MODEL_PREFIX`
/// (`agent/conversation_loop.py:224`).
pub const INTERRUPT_WAITING_FOR_MODEL_PREFIX: &str =
    "Operation interrupted: waiting for model response (";

/// PARITY: `RESUMED` (`hermes_cli/gateway_replay_gap.py:11`).
pub const RESUMED: &str = "[output resumed]";

/// What is owed of `final` after `shown` of its segment was painted.
///
/// PARITY: `owed_reply` (`hermes_cli/gateway_replay_gap.py:28-35`),
/// ignoring the owner's leading `"\n\n"` and trailing whitespace; a
/// non-prefix degrades to a resume marker and the whole final text.
pub fn owed_reply(shown: &str, final_text: &str) -> String {
    let head = shown.strip_prefix("\n\n").unwrap_or(shown);
    for prefix in [head, head.trim_end()] {
        if let Some(rest) = final_text.strip_prefix(prefix) {
            return rest.to_string();
        }
    }
    format!("\n{RESUMED}\n{final_text}")
}

/// A `message.complete` / terminal-receipt payload, as far as the reply
/// projection reads it. `text: None` is a present-and-null text (or an
/// absent one) — both read as `""` upstream.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ReplyPayload {
    pub text: Option<String>,
    pub outcome: Option<String>,
    pub response_reused: bool,
    /// Presence only (`payload.get("receipt")`), as upstream reads it.
    pub receipt: Option<Value>,
}

impl ReplyPayload {
    /// PARITY: `_text` — `text` if a string, else `""`.
    pub fn text(&self) -> &str {
        self.text.as_deref().unwrap_or("")
    }
}

/// Tool-bubble builders (`acp_adapter.tools`), injected.
pub trait ToolUpdates {
    fn start(&self, call_id: &str, tool_name: &str, args: &Value) -> SessionUpdate;
    fn complete(
        &self,
        call_id: &str,
        tool_name: &str,
        result: Option<&str>,
        args: &Value,
        is_error: bool,
    ) -> SessionUpdate;
    fn abandoned(&self, call_id: &str, tool_name: &str) -> SessionUpdate;
}

/// Per-session assistant message ids.
///
/// PARITY: `AssistantMessageIdAllocator` (`acp_adapter/events.py:185`):
/// one active id per session, `close()` ends it so the next chunk opens
/// a new bubble. Id generation is injected (upstream: `uuid4`).
#[derive(Debug, Clone, Default)]
pub struct MessageIds {
    active: Option<String>,
    last: Option<String>,
}

impl MessageIds {
    /// The active id, allocating a fresh one when none is open.
    pub fn current(&mut self, id_gen: &mut dyn FnMut() -> String) -> String {
        if self.active.is_none() {
            let id = id_gen();
            self.active = Some(id.clone());
            self.last = Some(id);
        }
        self.active.clone().expect("just allocated")
    }

    /// The most recently allocated id, open or closed.
    pub fn last(&self) -> Option<&str> {
        self.last.as_deref()
    }

    /// End the active message; the next chunk starts a new id.
    pub fn close(&mut self) {
        self.active = None;
    }
}

/// `GatewayReplyMixin` state and projection, minus the connection.
#[derive(Debug, Clone, Default)]
pub struct GatewayReply {
    streamed: HashMap<String, String>,
    segments: HashMap<String, Vec<String>>,
    cut: HashMap<String, String>,
    /// `(sid, call_id) -> (tool_name, args, aid)`
    tool_args: HashMap<(String, String), (String, Value, String)>,
    message_ids: HashMap<String, MessageIds>,
}

impl GatewayReply {
    /// Feed live streamed text for one admission (upstream `_streamed`).
    pub fn stream(&mut self, aid: &str, text: impl Into<String>) {
        self.streamed.insert(aid.to_string(), text.into());
    }

    /// Record where a replay gap stopped this admission's live text
    /// (upstream `_cut`; an empty string is a present cut).
    pub fn set_cut(&mut self, aid: &str, shown: impl Into<String>) {
        self.cut.insert(aid.to_string(), shown.into());
    }

    /// Move the admission's streamed text into its shown segments when it
    /// has visible content.
    ///
    /// PARITY: `_close_segment`.
    pub fn close_segment(&mut self, aid: &str) {
        let streamed = self.streamed.remove(aid).unwrap_or_default();
        if !streamed.trim().is_empty() {
            self.segments.entry(aid.to_string()).or_default().push(streamed);
        }
    }

    /// An assistant (or thought) chunk carrying the session's current
    /// `messageId`.
    ///
    /// PARITY: `_chunk`.
    pub fn chunk(
        &mut self,
        sid: &str,
        text: &str,
        thought: bool,
        id_gen: &mut dyn FnMut() -> String,
    ) -> SessionUpdate {
        let message_id = self
            .message_ids
            .entry(sid.to_string())
            .or_default()
            .current(id_gen);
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
        update.extra.insert("messageId".into(), json!(message_id));
        update
    }

    /// End the session's active message id, if any.
    ///
    /// PARITY: `_end_message`.
    pub fn end_message(&mut self, sid: &str) {
        if let Some(ids) = self.message_ids.get_mut(sid) {
            ids.close();
        }
    }

    /// The last allocated message id for a session (`None` if never chunked).
    pub fn last_message_id(&self, sid: &str) -> Option<&str> {
        self.message_ids.get(sid).and_then(|ids| ids.last())
    }

    /// `tool.start` / `tool.complete` projection.
    ///
    /// PARITY: `_project_tool`. In-process turns publish `tool_name`;
    /// managed workers publish `name`; both absent falls back to `"tool"`.
    /// A start closes the current segment and message first, so the text
    /// after the tool opens a new bubble.
    pub fn project_tool(
        &mut self,
        kind: &str,
        sid: &str,
        tool_call_id: &str,
        aid: &str,
        tool_name: Option<&str>,
        args: Option<&Value>,
        result: Option<&Value>,
        is_error: bool,
        tools: &dyn ToolUpdates,
    ) -> SessionUpdate {
        let tool_name = tool_name
            .filter(|name| !name.is_empty())
            .unwrap_or("tool")
            .to_string();
        let key = (sid.to_string(), tool_call_id.to_string());
        if kind == "tool.start" {
            self.close_segment(aid);
            self.end_message(sid);
            let args = args.cloned().unwrap_or_else(|| json!({}));
            self.tool_args
                .insert(key, (tool_name.clone(), args.clone(), aid.to_string()));
            return tools.start(tool_call_id, &tool_name, &args);
        }
        let (name, args, _) = self
            .tool_args
            .remove(&key)
            .unwrap_or_else(|| (tool_name, json!({}), aid.to_string()));
        tools.complete(
            tool_call_id,
            &name,
            result.and_then(Value::as_str),
            &args,
            is_error,
        )
    }

    /// Close every call this admission started and never completed as
    /// `failed` (it produced no result).
    ///
    /// PARITY: `_flush_open_tools`.
    pub fn flush_open_tools(&mut self, sid: &str, aid: &str, tools: &dyn ToolUpdates) -> Vec<SessionUpdate> {
        let keys: Vec<(String, String)> = self
            .tool_args
            .iter()
            .filter(|((key_sid, _), held)| key_sid == sid && held.2 == aid)
            .map(|(key, _)| key.clone())
            .collect();
        keys.into_iter()
            .map(|key| {
                let (name, _, _) = self.tool_args.remove(&key).expect("collected above");
                tools.abandoned(&key.1, &name)
            })
            .collect()
    }

    /// Show the settled reply's unseen remainder, end its message, fail
    /// any tool call it left open.
    ///
    /// PARITY: `_finish_reply`.
    pub fn finish_reply(
        &mut self,
        sid: &str,
        aid: &str,
        payload: &ReplyPayload,
        tools: &dyn ToolUpdates,
        id_gen: &mut dyn FnMut() -> String,
    ) -> Vec<SessionUpdate> {
        let mut updates = Vec::new();
        let remainder = self.final_remainder(aid, payload);
        if !remainder.is_empty() {
            updates.push(self.chunk(sid, &remainder, false, id_gen));
        }
        self.end_message(sid);
        updates.extend(self.flush_open_tools(sid, aid, tools));
        updates
    }

    /// Turn events outside the reply text.
    ///
    /// PARITY: `_project_side_update`: `reasoning.delta` becomes thought
    /// chunks (never entering the reply's segments, so the final
    /// remainder is unchanged); `todo.updated` becomes the plan update
    /// through the injected builder when `todos` is a list.
    pub fn project_side_update(
        &mut self,
        kind: &str,
        sid: &str,
        text: Option<&str>,
        todos: Option<&Value>,
        plan: Option<&dyn Fn(&[Value]) -> Option<SessionUpdate>>,
        id_gen: &mut dyn FnMut() -> String,
    ) -> Option<SessionUpdate> {
        if kind == "reasoning.delta" {
            let text = text.unwrap_or("");
            if text.is_empty() {
                return None;
            }
            return Some(self.chunk(sid, text, true, id_gen));
        }
        let todos = todos.and_then(Value::as_array)?;
        plan.and_then(|build| build(todos))
    }

    /// The part of the settled reply the editor has not been shown yet
    /// (exactly-once text). Consumes the admission's streamed text,
    /// shown segments, and cut.
    ///
    /// PARITY: `_final_remainder`, branch for branch.
    pub fn final_remainder(&mut self, aid: &str, payload: &ReplyPayload) -> String {
        let text = payload.text().to_string();
        let streamed = self.streamed.remove(aid).unwrap_or_default();
        let shown = self.segments.remove(aid).unwrap_or_default();
        let cut = self.cut.remove(aid);
        // Local interrupt status is metadata; ACP carries it in stop_reason.
        if text.is_empty()
            || (payload.outcome.as_deref() == Some("cancelled")
                && text.starts_with(INTERRUPT_WAITING_FOR_MODEL_PREFIX))
        {
            return String::new();
        }
        let segments: HashSet<&str> = shown.iter().map(|s| s.trim()).collect();
        let already_shown = if cut.is_some() || payload.receipt.is_some() {
            segments.contains(text.trim()) || streamed.trim() == text.trim()
        } else {
            !streamed.is_empty() || !shown.is_empty()
        };
        if payload.response_reused && already_shown {
            // The owner names the final as a reply already painted (never
            // inferred from text); after a replay gap or from a receipt,
            // only when this editor showed all of it.
            return String::new();
        }
        if let Some(cut) = cut {
            // A replay gap stopped its live text: the rest once, or marked in full.
            if cut.is_empty() && segments.contains(text.trim()) {
                return String::new();
            }
            return owed_reply(&cut, &text);
        }
        if let Some(remainder) = text.strip_prefix(&streamed) {
            // An unstreamed final the owner already published as an interim segment.
            if streamed.is_empty() && segments.contains(text.trim()) {
                return String::new();
            }
            return remainder.to_string();
        }
        if text.trim() == streamed.trim() {
            return String::new();
        }
        format!("\n\n{text}")
    }
}

/// Terminal status for a permission card's tool bubble once answered:
/// `completed` for an allow, `failed` for a reject or a dismissal.
///
/// PARITY: `_close_card`'s outcome mapping (the send itself is the
/// caller's; upstream swallows its failure so the answer still delivers).
pub fn close_card_status(
    response: &RequestPermissionResult,
    options: &[PermissionOption],
) -> KnownToolCallStatus {
    let outcome: &PermissionOutcome = &response.outcome;
    let allowed = outcome.outcome == crate::types::PermissionOutcomeKind::Selected
        && options.iter().any(|option| {
            Some(&option.option_id) == outcome.option_id.as_ref()
                && matches!(
                    option.kind,
                    crate::types::PermissionOptionKind::AllowOnce
                        | crate::types::PermissionOptionKind::AllowAlways
                )
        });
    if allowed {
        KnownToolCallStatus::Completed
    } else {
        KnownToolCallStatus::Failed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{
        Extra, PermissionOptionKind, PermissionOutcomeKind,
    };

    struct RecordingTools {
        calls: Vec<String>,
    }

    impl RecordingTools {
        fn new() -> Self {
            Self { calls: Vec::new() }
        }
        fn update(&self, call_id: &str, status: KnownToolCallStatus) -> SessionUpdate {
            SessionUpdate {
                tool_call_id: Some(call_id.to_string()),
                status: Some(ToolCallStatus::Known(status)),
                ..Default::default()
            }
        }
    }

    impl ToolUpdates for RecordingTools {
        fn start(&self, call_id: &str, tool_name: &str, _args: &Value) -> SessionUpdate {
            SessionUpdate {
                tool_call_id: Some(call_id.to_string()),
                title: Some(tool_name.to_string()),
                ..Default::default()
            }
        }
        fn complete(
            &self,
            call_id: &str,
            tool_name: &str,
            result: Option<&str>,
            _args: &Value,
            is_error: bool,
        ) -> SessionUpdate {
            SessionUpdate {
                tool_call_id: Some(call_id.to_string()),
                title: Some(tool_name.to_string()),
                status: Some(ToolCallStatus::Known(if is_error {
                    KnownToolCallStatus::Failed
                } else {
                    KnownToolCallStatus::Completed
                })),
                extra: Extra::from([("result".into(), json!(result))]),
                ..Default::default()
            }
        }
        fn abandoned(&self, call_id: &str, tool_name: &str) -> SessionUpdate {
            SessionUpdate {
                tool_call_id: Some(call_id.to_string()),
                title: Some(tool_name.to_string()),
                status: Some(ToolCallStatus::Known(KnownToolCallStatus::Failed)),
                ..Default::default()
            }
        }
    }

    fn ids() -> impl FnMut() -> String {
        let mut n = 0;
        move || {
            n += 1;
            format!("id-{n}")
        }
    }

    fn payload(text: &str) -> ReplyPayload {
        ReplyPayload {
            text: Some(text.into()),
            ..Default::default()
        }
    }

    #[test]
    fn chunk_groups_by_message_id_until_closed() {
        let mut reply = GatewayReply::default();
        let mut gen = ids();
        let a = reply.chunk("s1", "he", false, &mut gen);
        let b = reply.chunk("s1", "llo", false, &mut gen);
        assert_eq!(a.extra["messageId"], json!("id-1"));
        assert_eq!(b.extra["messageId"], json!("id-1"));
        reply.end_message("s1");
        let c = reply.chunk("s1", "next", false, &mut gen);
        assert_eq!(c.extra["messageId"], json!("id-2"));
        assert_eq!(reply.last_message_id("s1"), Some("id-2"));
    }

    #[test]
    fn null_and_empty_text_owe_nothing() {
        let mut reply = GatewayReply::default();
        reply.stream("a1", "hi");
        assert_eq!(reply.final_remainder("a1", &ReplyPayload::default()), "");
        reply.stream("a1", "hi");
        assert_eq!(reply.final_remainder("a1", &payload("")), "");
    }

    #[test]
    fn cancelled_interrupt_status_is_metadata_not_text() {
        let mut reply = GatewayReply::default();
        let p = ReplyPayload {
            text: Some(format!("{INTERRUPT_WAITING_FOR_MODEL_PREFIX}3s)")),
            outcome: Some("cancelled".into()),
            ..Default::default()
        };
        assert_eq!(reply.final_remainder("a1", &p), "");
    }

    #[test]
    fn unstreamed_prefix_remainder_shows_once() {
        let mut reply = GatewayReply::default();
        reply.stream("a1", "hel");
        assert_eq!(reply.final_remainder("a1", &payload("hello")), "lo");
    }

    #[test]
    fn fully_streamed_final_shows_nothing() {
        let mut reply = GatewayReply::default();
        reply.stream("a1", "hello");
        assert_eq!(reply.final_remainder("a1", &payload("hello")), "");
    }

    #[test]
    fn divergent_final_is_shown_as_new_paragraph() {
        let mut reply = GatewayReply::default();
        reply.stream("a1", "words the editor saw");
        assert_eq!(
            reply.final_remainder("a1", &payload("different settled words")),
            "\n\ndifferent settled words"
        );
    }

    #[test]
    fn interim_segment_already_showing_final_suppresses_remainder() {
        let mut reply = GatewayReply::default();
        reply.stream("a1", "the whole final");
        reply.close_segment("a1");
        assert_eq!(reply.final_remainder("a1", &payload("the whole final")), "");
    }

    #[test]
    fn reused_final_suppressed_when_editor_showed_it() {
        let mut reply = GatewayReply::default();
        reply.stream("a1", "hello");
        let p = ReplyPayload {
            response_reused: true,
            receipt: Some(json!({"status": "terminal"})),
            ..payload("hello")
        };
        assert_eq!(reply.final_remainder("a1", &p), "");
    }

    #[test]
    fn reused_final_shown_when_editor_saw_only_part_and_no_receipt() {
        // Without a cut/receipt, streamed-or-shown truthiness suppresses
        // upstream; with a receipt the exact-match test applies instead.
        let mut reply = GatewayReply::default();
        reply.stream("a1", "hel");
        let p = ReplyPayload {
            response_reused: true,
            receipt: Some(json!({"status": "terminal"})),
            ..payload("hello")
        };
        assert_eq!(reply.final_remainder("a1", &p), "lo");
    }

    #[test]
    fn cut_owes_exact_prefix_remainder() {
        let mut reply = GatewayReply::default();
        reply.set_cut("a1", "hel");
        assert_eq!(reply.final_remainder("a1", &payload("hello world")), "lo world");
    }

    #[test]
    fn cut_owes_marker_and_whole_when_not_a_prefix() {
        let mut reply = GatewayReply::default();
        reply.set_cut("a1", "something else");
        assert_eq!(
            reply.final_remainder("a1", &payload("hello")),
            "\n[output resumed]\nhello"
        );
    }

    #[test]
    fn empty_cut_with_shown_segment_owes_nothing() {
        let mut reply = GatewayReply::default();
        reply.stream("a1", "hello");
        reply.close_segment("a1");
        reply.set_cut("a1", "");
        assert_eq!(reply.final_remainder("a1", &payload("hello")), "");
    }

    #[test]
    fn tool_start_closes_segment_and_message_and_remembers_args() {
        let mut reply = GatewayReply::default();
        let tools = RecordingTools::new();
        let mut gen = ids();
        reply.stream("a1", "before tool");
        let _ = reply.chunk("s1", "before tool", false, &mut gen);
        let start = reply.project_tool(
            "tool.start",
            "s1",
            "c1",
            "a1",
            Some("bash"),
            Some(&json!({"command": "ls"})),
            None,
            false,
            &tools,
        );
        assert_eq!(start.title.as_deref(), Some("bash"));
        // Segment closed: the final remainder measures only text streamed
        // after the tool, and the message id rolls over.
        let after = reply.chunk("s1", "after", false, &mut gen);
        assert_eq!(after.extra["messageId"], json!("id-2"));
    }

    #[test]
    fn tool_complete_uses_started_identity_and_executor_verdict() {
        let mut reply = GatewayReply::default();
        let tools = RecordingTools::new();
        let _ = reply.project_tool(
            "tool.start",
            "s1",
            "c1",
            "a1",
            Some("bash"),
            Some(&json!({"command": "ls"})),
            None,
            false,
            &tools,
        );
        // Managed-worker `name` must not override the started identity.
        let done = reply.project_tool(
            "tool.complete",
            "s1",
            "c1",
            "a1",
            Some("renamed"),
            None,
            Some(&json!("looks fine")),
            true,
            &tools,
        );
        assert_eq!(done.title.as_deref(), Some("bash"));
        assert_eq!(
            done.status,
            Some(ToolCallStatus::Known(KnownToolCallStatus::Failed))
        );
        assert_eq!(done.extra["result"], json!("looks fine"));
    }

    #[test]
    fn finish_reply_flushes_open_tools_as_failed() {
        let mut reply = GatewayReply::default();
        let tools = RecordingTools::new();
        let mut gen = ids();
        let _ = reply.project_tool(
            "tool.start",
            "s1",
            "c1",
            "a1",
            Some("bash"),
            None,
            None,
            false,
            &tools,
        );
        let updates = reply.finish_reply("s1", "a1", &payload("done"), &tools, &mut gen);
        assert_eq!(updates.len(), 2);
        assert!(matches!(
            updates[0].content,
            Some(UpdateContent::Block(ContentBlock::Text { .. }))
        ));
        assert_eq!(updates[1].tool_call_id.as_deref(), Some("c1"));
        assert_eq!(
            updates[1].status,
            Some(ToolCallStatus::Known(KnownToolCallStatus::Failed))
        );
        // Flushed once: a second finish has nothing left open.
        let again = reply.finish_reply("s1", "a1", &payload("done"), &tools, &mut gen);
        assert!(again.iter().all(|u| u.tool_call_id.is_none()));
    }

    #[test]
    fn reasoning_delta_is_thought_and_never_enters_segments() {
        let mut reply = GatewayReply::default();
        let mut gen = ids();
        let update = reply
            .project_side_update("reasoning.delta", "s1", Some("thinking"), None, None, &mut gen)
            .unwrap();
        assert_eq!(
            update.tag,
            SessionUpdateTag::Known(KnownSessionUpdateTag::AgentThoughtChunk)
        );
        assert!(reply
            .project_side_update("reasoning.delta", "s1", Some(""), None, None, &mut gen)
            .is_none());
        reply.stream("a1", "ans");
        assert_eq!(reply.final_remainder("a1", &payload("answer")), "wer");
    }

    #[test]
    fn todo_update_routes_through_plan_builder_only_for_lists() {
        let mut reply = GatewayReply::default();
        let mut gen = ids();
        let plan = |todos: &[Value]| {
            Some(SessionUpdate {
                tag: SessionUpdateTag::Known(KnownSessionUpdateTag::Plan),
                extra: Extra::from([("count".into(), json!(todos.len()))]),
                ..Default::default()
            })
        };
        let update = reply
            .project_side_update(
                "todo.updated",
                "s1",
                None,
                Some(&json!([{"content": "x"}])),
                Some(&plan),
                &mut gen,
            )
            .unwrap();
        assert_eq!(update.extra["count"], json!(1));
        assert!(reply
            .project_side_update("todo.updated", "s1", None, Some(&json!({"x": 1})), Some(&plan), &mut gen)
            .is_none());
    }

    fn option(id: &str, kind: PermissionOptionKind) -> PermissionOption {
        PermissionOption {
            option_id: id.into(),
            kind,
            name: None,
            extra: Extra::default(),
        }
    }

    fn result(kind: PermissionOutcomeKind, option_id: Option<&str>) -> RequestPermissionResult {
        RequestPermissionResult {
            outcome: PermissionOutcome {
                outcome: kind,
                option_id: option_id.map(str::to_string),
                kind: None,
                extra: Extra::default(),
            },
            extra: Extra::default(),
        }
    }

    #[test]
    fn permission_card_closes_completed_only_for_selected_allow() {
        let options = vec![
            option("allow-1", PermissionOptionKind::AllowOnce),
            option("deny-1", PermissionOptionKind::RejectOnce),
        ];
        assert_eq!(
            close_card_status(
                &result(PermissionOutcomeKind::Selected, Some("allow-1")),
                &options
            ),
            KnownToolCallStatus::Completed
        );
        assert_eq!(
            close_card_status(
                &result(PermissionOutcomeKind::Selected, Some("deny-1")),
                &options
            ),
            KnownToolCallStatus::Failed
        );
        assert_eq!(
            close_card_status(
                &result(PermissionOutcomeKind::Cancelled, Some("allow-1")),
                &options
            ),
            KnownToolCallStatus::Failed
        );
        assert_eq!(
            close_card_status(&result(PermissionOutcomeKind::Selected, None), &options),
            KnownToolCallStatus::Failed
        );
    }
}
