//! Behavior parity for `plugins/platforms/telegram/telegram_overflow_edit.py` @ `a6d60ed`.
//!
//! Upstream vectors: `tests/gateway/test_telegram_overflow_partial.py`,
//! `tests/gateway/test_telegram_split_entities.py` and the flood/partial contract in
//! `tests/gateway/test_telegram_split_send_flood.py`. The splitter, text helpers and Bot API
//! calls are scripted through the module's adapter seam; assertions are on the returned
//! `SendResult` shape and the recorded call order. Executable checks deferred to CI (RULES §0.1).

use hermes_platforms::platforms::telegram::telegram_overflow_edit::{
    edit_overflow_split, ContinuationOutcome, ContinuationRequest, OverflowAdapter,
    OverflowRequest, OverflowResult, EDIT_FALLBACK_WARNING,
};
use serde_json::{json, Map, Value};
use std::collections::VecDeque;

const CHAT: &str = "4242";
const FIRST_ID: &str = "99";

#[derive(Debug, Clone, PartialEq)]
struct ContinuationCall {
    chunk: String,
    reply_to: Option<i64>,
    thread_id: Option<String>,
    finalize: bool,
}

#[derive(Default)]
struct Calls {
    formatted_edits: Vec<(String, String, String, String)>,
    plain_edits: Vec<(String, String, String)>,
    recorded: Vec<(String, String, String)>,
    continuations: Vec<ContinuationCall>,
}

struct ScriptedAdapter {
    first_edit: Result<(), String>,
    outcomes: VecDeque<ContinuationOutcome>,
    calls: Calls,
}

impl ScriptedAdapter {
    fn new(outcomes: Vec<ContinuationOutcome>) -> Self {
        Self {
            first_edit: Ok(()),
            outcomes: outcomes.into(),
            calls: Calls::default(),
        }
    }

    fn with_first_edit(mut self, outcome: Result<(), String>) -> Self {
        self.first_edit = outcome;
        self
    }
}

impl OverflowAdapter for ScriptedAdapter {
    fn format_message(&self, text: &str) -> String {
        format!("F({text})")
    }

    fn separate_chunk_indicator(&self, text: &str) -> String {
        text.to_string()
    }

    fn quotable_text(&self, text: &str) -> String {
        format!("Q({text})")
    }

    fn strip_mdv2(&self, text: &str) -> String {
        format!("P({text})")
    }

    fn redact_error(&self, error: &str) -> String {
        format!("redacted:{error}")
    }

    fn edit_markdown_or_plain(
        &mut self,
        chat_id: &str,
        message_id: &str,
        formatted: &str,
        plain: &str,
        warning: &str,
    ) -> Result<(), String> {
        self.calls.formatted_edits.push((
            chat_id.to_string(),
            message_id.to_string(),
            formatted.to_string(),
            plain.to_string(),
        ));
        assert_eq!(warning, EDIT_FALLBACK_WARNING);
        self.first_edit.clone()
    }

    fn edit_text(&mut self, chat_id: &str, message_id: &str, text: &str) -> Result<(), String> {
        self.calls.plain_edits.push((
            chat_id.to_string(),
            message_id.to_string(),
            text.to_string(),
        ));
        self.first_edit.clone()
    }

    fn record_sent_text(&mut self, chat_id: &str, message_id: &str, content: &str) {
        self.calls.recorded.push((
            chat_id.to_string(),
            message_id.to_string(),
            content.to_string(),
        ));
    }

    fn metadata_thread_id(&self, metadata: &Map<String, Value>) -> Option<String> {
        metadata
            .get("thread_id")
            .and_then(Value::as_str)
            .map(str::to_string)
    }

    fn thread_kwargs_for_send(
        &self,
        _chat_id: &str,
        thread_id: Option<&str>,
        _metadata: &Map<String, Value>,
        reply_to_message_id: Option<i64>,
    ) -> Map<String, Value> {
        let mut kwargs = Map::new();
        if let Some(id) = reply_to_message_id {
            kwargs.insert("reply_to_message_id".to_string(), json!(id));
        }
        if let Some(id) = thread_id {
            kwargs.insert("message_thread_id".to_string(), json!(id));
        }
        kwargs
    }

    fn send_continuation(&mut self, request: &ContinuationRequest<'_>) -> ContinuationOutcome {
        self.calls.continuations.push(ContinuationCall {
            chunk: request.chunk.to_string(),
            reply_to: request.reply_to_id,
            thread_id: request.thread_id.map(str::to_string),
            finalize: request.finalize,
        });
        self.outcomes
            .pop_front()
            .unwrap_or(ContinuationOutcome::Failed)
    }
}

fn run(
    adapter: &mut ScriptedAdapter,
    content: &str,
    chunks: Vec<String>,
    raw_chunks: Vec<String>,
    finalize: bool,
) -> OverflowResult {
    let metadata = Map::new();
    let request = OverflowRequest {
        chat_id: CHAT,
        message_id: FIRST_ID,
        content,
        chunks: &chunks,
        raw_chunks: &raw_chunks,
        finalize,
        metadata: &metadata,
    };
    edit_overflow_split(adapter, &request)
}

#[test]
fn a_single_chunk_edits_the_existing_message_and_indexes_it() {
    let mut adapter = ScriptedAdapter::new(vec![]);
    let result = run(
        &mut adapter,
        "short answer",
        vec!["short answer".into()],
        vec![],
        true,
    );

    assert!(result.success);
    assert_eq!(result.message_id.as_deref(), Some(FIRST_ID));
    assert!(result.continuation_message_ids.is_empty());
    assert_eq!(adapter.calls.formatted_edits.len(), 1);
    assert_eq!(adapter.calls.formatted_edits[0].2, "F(short answer)");
    assert_eq!(adapter.calls.formatted_edits[0].3, "P(short answer)");
    assert_eq!(
        adapter.calls.recorded,
        vec![(
            CHAT.to_string(),
            FIRST_ID.to_string(),
            "Q(short answer)".to_string()
        )]
    );
}

#[test]
fn a_preview_edit_uses_raw_text_and_does_not_index_chunks() {
    let mut adapter = ScriptedAdapter::new(vec![ContinuationOutcome::Sent("202".into())]);
    let result = run(
        &mut adapter,
        "whole",
        vec!["one".into(), "two".into()],
        vec![],
        false,
    );

    assert!(result.success);
    assert_eq!(result.message_id.as_deref(), Some("202"));
    assert!(adapter.calls.formatted_edits.is_empty());
    assert_eq!(adapter.calls.plain_edits.len(), 1);
    assert_eq!(adapter.calls.plain_edits[0].2, "one");
    assert!(adapter.calls.recorded.is_empty());
    assert_eq!(adapter.calls.continuations[0].chunk, "two");
    assert!(!adapter.calls.continuations[0].finalize);
}

#[test]
fn an_identical_first_chunk_still_sends_continuations() {
    let mut adapter = ScriptedAdapter::new(vec![ContinuationOutcome::Sent("202".into())])
        .with_first_edit(Err("message not modified".to_string()));
    let result = run(
        &mut adapter,
        "whole",
        vec!["one".into(), "two".into()],
        vec![],
        true,
    );

    assert!(result.success);
    assert_eq!(result.message_id.as_deref(), Some("202"));
    assert_eq!(adapter.calls.continuations.len(), 1);
    assert_eq!(adapter.calls.recorded.len(), 2);
}

#[test]
fn a_first_chunk_failure_stops_before_any_continuation() {
    let mut adapter = ScriptedAdapter::new(vec![ContinuationOutcome::Sent("202".into())])
        .with_first_edit(Err("edit refused".to_string()));
    let result = run(
        &mut adapter,
        "whole",
        vec!["one".into(), "two".into()],
        vec![],
        true,
    );

    assert!(!result.success);
    assert_eq!(result.message_id, None);
    assert_eq!(result.error.as_deref(), Some("redacted:edit refused"));
    assert!(!result.retryable);
    assert!(adapter.calls.continuations.is_empty());
    assert!(adapter.calls.recorded.is_empty());
}

#[test]
fn continuations_reply_to_the_previous_chunk_and_index_every_final_piece() {
    let mut adapter = ScriptedAdapter::new(vec![
        ContinuationOutcome::Sent("202".into()),
        ContinuationOutcome::Sent("303".into()),
    ]);
    let result = run(
        &mut adapter,
        "whole",
        vec!["one".into(), "two".into(), "three".into()],
        vec![],
        true,
    );

    assert!(result.success);
    assert_eq!(result.message_id.as_deref(), Some("303"));
    assert_eq!(result.continuation_message_ids, vec!["202", "303"]);
    assert_eq!(
        adapter
            .calls
            .continuations
            .iter()
            .map(|call| call.reply_to)
            .collect::<Vec<_>>(),
        vec![Some(99), Some(202)]
    );
    assert_eq!(
        adapter.calls.recorded,
        vec![
            (CHAT.to_string(), FIRST_ID.to_string(), "Q(one)".to_string()),
            (CHAT.to_string(), "202".to_string(), "Q(two)".to_string()),
            (CHAT.to_string(), "303".to_string(), "Q(three)".to_string()),
        ]
    );
}

#[test]
fn an_empty_sent_id_keeps_the_previous_editable_bubble() {
    let mut adapter = ScriptedAdapter::new(vec![
        ContinuationOutcome::Sent(String::new()),
        ContinuationOutcome::Sent("404".into()),
    ]);
    let result = run(
        &mut adapter,
        "whole",
        vec!["one".into(), "two".into(), "three".into()],
        vec![],
        true,
    );

    assert!(result.success);
    assert_eq!(result.message_id.as_deref(), Some("404"));
    assert_eq!(result.continuation_message_ids, vec![FIRST_ID, "404"]);
    assert_eq!(
        adapter
            .calls
            .continuations
            .iter()
            .map(|call| call.reply_to)
            .collect::<Vec<_>>(),
        vec![Some(99), Some(99)]
    );
    assert_eq!(adapter.calls.recorded.len(), 2); // no duplicate index for the same id
}

#[test]
fn a_later_stop_is_a_retryable_partial_delivery_with_the_visible_prefix() {
    let mut adapter = ScriptedAdapter::new(vec![
        ContinuationOutcome::Sent("202".into()),
        ContinuationOutcome::Failed,
    ]);
    let result = run(
        &mut adapter,
        "whole",
        vec![
            "one (1/4)".into(),
            "two (2/4)".into(),
            "three (3/4)".into(),
            "four (4/4)".into(),
        ],
        vec![
            "one (1/4)".into(),
            "two (2/4)".into(),
            "three (3/4)".into(),
            "four (4/4)".into(),
        ],
        true,
    );

    assert!(!result.success);
    assert_eq!(result.message_id.as_deref(), Some("202"));
    assert!(result.retryable);
    assert_eq!(result.retry_after, None);
    assert_eq!(
        result.error.as_deref(),
        Some("overflow_continuation_failed")
    );
    assert_eq!(result.continuation_message_ids, vec!["202"]);
    assert_eq!(result.raw_response["partial_overflow"], json!(true));
    assert_eq!(result.raw_response["delivered_chunks"], json!(2));
    assert_eq!(result.raw_response["total_chunks"], json!(4));
    assert_eq!(result.raw_response["last_message_id"], json!("202"));
    assert_eq!(result.raw_response["delivered_prefix"], json!("onetwo"));
    assert_eq!(
        result.raw_response["continuation_message_ids"],
        json!(["202"])
    );
    assert!(result.raw_response.get("undelivered_chunks").is_none());
}

#[test]
fn a_flood_refusal_on_finalize_hands_over_the_undelivered_tail() {
    let mut adapter = ScriptedAdapter::new(vec![ContinuationOutcome::Flooded {
        error: Some("flood_control:120.0".to_string()),
        retry_after: Some(120.0),
    }]);
    let result = run(
        &mut adapter,
        "whole",
        vec!["one".into(), "two".into(), "three".into()],
        vec!["one".into(), "two".into(), "three".into()],
        true,
    );

    assert!(!result.success);
    assert_eq!(result.message_id.as_deref(), Some(FIRST_ID));
    assert!(result.retryable);
    assert_eq!(result.retry_after, Some(120.0));
    assert_eq!(result.error.as_deref(), Some("flood_control:120.0"));
    assert_eq!(result.raw_response["delivered_chunks"], json!(1));
    assert_eq!(result.raw_response["last_message_id"], json!(FIRST_ID));
    assert_eq!(
        result.raw_response["undelivered_chunks"],
        json!(["F(two)", "F(three)"])
    );
    assert_eq!(
        result.raw_response["delivered_message_ids"],
        json!([FIRST_ID])
    );
    assert_eq!(result.raw_response["delivered_prefix"], json!("one"));
}

#[test]
fn a_flood_refusal_on_a_preview_keeps_the_tail_private_to_the_caller() {
    let mut adapter = ScriptedAdapter::new(vec![ContinuationOutcome::Flooded {
        error: None,
        retry_after: Some(7.0),
    }]);
    let result = run(
        &mut adapter,
        "whole",
        vec!["one".into(), "two".into(), "three".into()],
        vec!["one".into(), "two".into(), "three".into()],
        false,
    );

    assert!(!result.success);
    assert_eq!(result.error, None);
    assert_eq!(result.retry_after, Some(7.0));
    assert_eq!(result.raw_response["partial_overflow"], json!(true));
    assert!(result.raw_response.get("undelivered_chunks").is_none());
    assert!(result.raw_response.get("delivered_message_ids").is_none());
}
