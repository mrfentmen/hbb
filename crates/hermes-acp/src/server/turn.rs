//! Turn streaming seam (task 74): the server fans out whatever a
//! [`TurnStream`] handler yields as `session/update` notifications, then
//! answers `session/prompt`.
//!
//! Named follow-up seam: binding [`TurnStream`] to hermes-agent's real
//! `AgentEvent` stream (turn text, tool calls, approvals) is the next
//! slice — [`Server::set_turn_handler`](crate::server::Server) is the only
//! point that binding touches; the dispatch state machine and the
//! fan-out loop do not change.
//!
//! Cancellation contract (task 77): the transport owns a
//! [`TurnContext`] per running turn and flips it on `session/cancel`
//! (or EOF/disconnect); the handler polls [`TurnContext::cancelled`]
//! between yields and stops promptly. The server maps a cancelled turn to
//! `stop_reason: "cancelled"`.

use crate::types::{
    ContentBlock, KnownSessionUpdateTag, KnownToolCallStatus, PromptParams, SessionUpdate,
    SessionUpdateTag, TextBlockTag, ToolCallStatus, ToolKind, UpdateContent, Usage,
};
use serde_json::Value;

/// One event a turn handler produces; the server maps each event to one
/// `session/update` notification.
#[derive(Debug)]
pub enum TurnEvent {
    /// Agent message text chunk (`agent_message_chunk`).
    MessageChunk(String),
    /// Agent thinking chunk (`agent_thought_chunk`).
    ThoughtChunk(String),
    /// A tool call opens (task 75); it always starts `pending`.
    ToolCall {
        id: String,
        title: String,
        kind: ToolKind,
    },
    /// A tool-call status transition (`tool_call_update`); terminal
    /// statuses are `completed` / `failed`.
    ToolCallUpdate {
        id: String,
        status: ToolCallStatus,
        /// Extra wire fields merged into the update payload.
        fields: Vec<(String, Value)>,
    },
}

/// Cancel signal for one running turn. The transport owns it, flips it on
/// `session/cancel` / EOF, and passes a shared handle to both the handler
/// and the server. Cloning shares the same flag (`Rc<Cell<bool>>`) so a
/// clone handed to the cancel path flips it for the handler's poll.
#[derive(Default, Clone)]
pub struct TurnContext {
    flag: std::rc::Rc<std::cell::Cell<bool>>,
}

impl TurnContext {
    pub fn new() -> Self {
        Self::default()
    }

    /// True once cancel was signaled for this turn.
    pub fn cancelled(&self) -> bool {
        self.flag.get()
    }

    /// Signal cancel; idempotent.
    pub fn cancel(&self) {
        self.flag.set(true);
    }
}

/// The handler behind one `session/prompt` (task 74). The server fans out
/// every yielded event as a `session/update` notification, in order,
/// before answering the prompt.
///
/// Implementations MUST poll [`TurnContext::cancelled`] between yields
/// and return promptly once it is set — that poll is the whole cancel
/// mechanism (task 77). Turn output other than `session/update`s (usage)
/// is reported through [`TurnStream::usage`].
pub trait TurnStream {
    /// Run one turn for `params`, pushing each event through `yield_event`.
    fn run(
        &mut self,
        ctx: &TurnContext,
        params: &PromptParams,
        yield_event: &mut dyn FnMut(TurnEvent),
    );

    /// Token usage for the last turn, if the handler tracks it.
    fn usage(&self) -> Option<Usage> {
        None
    }
}

/// The std-only default handler: joins the prompt's text blocks into one
/// chunk and yields it. No I/O, no model, no invented output — the server
/// core stays fully testable without a provider. The hermes-agent
/// `AgentEvent` binding replaces it via `set_turn_handler`.
pub struct EchoTurnStream;

impl TurnStream for EchoTurnStream {
    fn run(
        &mut self,
        ctx: &TurnContext,
        params: &PromptParams,
        yield_event: &mut dyn FnMut(TurnEvent),
    ) {
        if ctx.cancelled() {
            return;
        }
        let mut text = String::new();
        for block in &params.prompt {
            if let ContentBlock::Text { text: t, .. } = block {
                text.push_str(t);
            }
        }
        if !text.is_empty() {
            yield_event(TurnEvent::MessageChunk(text));
        }
    }
}

/// `session/update` payload: agent message chunk (fixture shape).
pub fn message_chunk(text: &str) -> SessionUpdate {
    SessionUpdate {
        tag: SessionUpdateTag::Known(KnownSessionUpdateTag::AgentMessageChunk),
        content: Some(UpdateContent::Block(ContentBlock::Text {
            block_type: TextBlockTag::Text,
            text: text.to_string(),
        })),
        ..SessionUpdate::default()
    }
}

/// `session_update: tool_call` (task 75): a tool call opening, status
/// `pending`.
pub fn tool_call(id: &str, title: &str, kind: ToolKind) -> SessionUpdate {
    SessionUpdate {
        tag: SessionUpdateTag::Known(KnownSessionUpdateTag::ToolCall),
        tool_call_id: Some(id.to_string()),
        title: Some(title.to_string()),
        kind: Some(kind),
        status: Some(ToolCallStatus::Known(KnownToolCallStatus::Pending)),
        ..SessionUpdate::default()
    }
}

/// `session_update: tool_call_update` with a status transition
/// (task 75); `fields` merge into the payload as extra wire fields.
pub fn tool_call_update(
    id: &str,
    status: ToolCallStatus,
    fields: Vec<(String, Value)>,
) -> SessionUpdate {
    let mut update = SessionUpdate {
        tag: SessionUpdateTag::Known(KnownSessionUpdateTag::ToolCallUpdate),
        tool_call_id: Some(id.to_string()),
        status: Some(status),
        ..SessionUpdate::default()
    };
    for (key, value) in fields {
        update.extra.insert(key, value);
    }
    update
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn prompt(text: &str) -> PromptParams {
        serde_json::from_value(json!({
            "sessionId": "s1",
            "prompt": [{"type": "text", "text": text}]
        }))
        .unwrap()
    }

    /// Handler that cancels between yields through a cloned flag handle,
    /// proving the poll contract (second chunk must never stream).
    struct CancelBetweenYields {
        flag: TurnContext,
    }

    impl TurnStream for CancelBetweenYields {
        fn run(
            &mut self,
            ctx: &TurnContext,
            _params: &PromptParams,
            yield_event: &mut dyn FnMut(TurnEvent),
        ) {
            yield_event(TurnEvent::MessageChunk("one".into()));
            self.flag.cancel();
            if ctx.cancelled() {
                return;
            }
            yield_event(TurnEvent::MessageChunk("two".into()));
        }
    }

    #[test]
    fn echo_handler_joins_text_blocks_into_one_chunk() {
        let params = prompt("Describe this. ");
        let mut collected = Vec::new();
        EchoTurnStream.run(&TurnContext::new(), &params, &mut |ev| collected.push(ev));
        assert_eq!(collected.len(), 1);
        match &collected[0] {
            TurnEvent::MessageChunk(t) => assert_eq!(t, "Describe this. "),
            other => panic!("unexpected event: {other:?}"),
        }
    }

    #[test]
    fn empty_prompt_yields_no_events_and_still_ends_the_turn() {
        let params =
            serde_json::from_value::<PromptParams>(json!({"sessionId": "s", "prompt": []}))
                .unwrap();
        let mut collected = Vec::new();
        EchoTurnStream.run(&TurnContext::new(), &params, &mut |ev| collected.push(ev));
        assert!(collected.is_empty());
    }

    #[test]
    fn cancelled_context_yields_nothing() {
        let ctx = TurnContext::new();
        ctx.cancel();
        let params = prompt("hello");
        let mut collected = Vec::new();
        EchoTurnStream.run(&ctx, &params, &mut |ev| collected.push(ev));
        assert!(collected.is_empty(), "no events after cancel");
    }

    #[test]
    fn handler_polling_between_yields_sees_the_cancel() {
        let ctx = TurnContext::new();
        let flag = ctx.clone();
        let params = prompt("x");
        let mut collected = Vec::new();
        let mut handler = CancelBetweenYields { flag };
        handler.run(&ctx, &params, &mut |ev| collected.push(ev));
        assert_eq!(collected.len(), 1, "second chunk must not stream");
    }

    #[test]
    fn tool_call_maps_pending_then_terminal_transitions() {
        let open = tool_call(
            "t1",
            "dangerous command: rm -rf /",
            ToolKind::Known(crate::types::KnownToolKind::Execute),
        );
        assert_eq!(
            serde_json::to_value(&open).unwrap(),
            json!({
                "sessionUpdate": "tool_call",
                "toolCallId": "t1",
                "title": "dangerous command: rm -rf /",
                "kind": "execute",
                "status": "pending"
            })
        );
        let in_progress = tool_call_update(
            "t1",
            ToolCallStatus::Known(KnownToolCallStatus::InProgress),
            vec![],
        );
        assert_eq!(
            serde_json::to_value(in_progress).unwrap()["status"],
            json!("in_progress")
        );
        let done = tool_call_update(
            "t1",
            ToolCallStatus::Known(KnownToolCallStatus::Completed),
            vec![("output".to_string(), json!("done"))],
        );
        let done_v = serde_json::to_value(&done).unwrap();
        assert_eq!(done_v["status"], json!("completed"));
        assert_eq!(done_v["output"], json!("done"));
    }

    #[test]
    fn message_chunk_matches_fixture_shape() {
        let update = message_chunk("Local fixture reply.");
        assert_eq!(
            serde_json::to_value(update).unwrap(),
            json!({
                "sessionUpdate": "agent_message_chunk",
                "content": {"type": "text", "text": "Local fixture reply."}
            })
        );
    }

    #[test]
    fn thought_chunk_tag_is_distinct() {
        let mut update = message_chunk("thinking");
        update.tag = SessionUpdateTag::Known(KnownSessionUpdateTag::AgentThoughtChunk);
        assert_eq!(
            serde_json::to_value(update).unwrap()["sessionUpdate"],
            "agent_thought_chunk"
        );
    }
}
