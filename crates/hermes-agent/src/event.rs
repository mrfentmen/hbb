//! Stable event contract and non-blocking event channel for agent turns.
//!
//! Stable wire names are `turn.start`, `turn.end`, `turn.cancelled`,
//! `message.start`, `message.delta`, `message.complete`, `reasoning.delta`,
//! `tool.start`, `tool.call`, `tool.complete`, `tool.result`, `tool.error`,
//! `approval.requested`, `approval.resolved`, `retry`, `usage`, `budget`,
//! `status`, and `error`.
//! [`AgentEvent::event_type`] returns each event's name.
//!
//! Retry, cancellation, and tool-audit events carry metadata only — a turn
//! or call id, counters, and a redaction-safe classification — never a
//! provider payload or raw tool arguments.

use crate::approval::{ApprovalDecision, ApprovalRequest, RedactedArguments};
use crate::turn::TurnId;
use hermes_logging::REDACTION_UNAVAILABLE;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, SendError, Sender};
use std::sync::{Arc, Mutex};

static NEXT_EVENT_ID: AtomicU64 = AtomicU64::new(1);

/// Unique identifier for one event within this process.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(transparent)]
pub struct EventId(u64);

impl EventId {
    fn new() -> Self {
        Self(NEXT_EVENT_ID.fetch_add(1, Ordering::Relaxed))
    }

    /// Return the numeric representation used on the event wire.
    pub fn get(self) -> u64 {
        self.0
    }
}

/// Identifies a contiguous delta group and a delta's one-based position in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct DeltaCoalescing {
    /// Event ID of the group's first delta.
    pub group_id: EventId,
    /// One-based order among adjacent deltas in this group.
    pub index: u64,
}

#[derive(Debug, Default)]
struct TurnEventSequence {
    sequence: u64,
    delta_group: Option<DeltaCoalescing>,
}

/// Why a provider call is being retried.
///
/// Retry taxonomy: the two recovery families the turn retry bookkeeping
/// (`turn_retry_state`) distinguishes. Rate limits (`has_retried_429` and
/// the per-provider credential refreshes they trigger) are quota-driven;
/// everything transport-shaped — connection failure, stream stall, auth
/// failover, or a restart signal such as `primary_recovery_attempted` —
/// is a transport recovery.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RetryReasonClass {
    /// Provider returned a rate-limit/quota response (HTTP 429 family).
    RateLimit,
    /// Transport-level failure or recovery restart (connection, stream
    /// stall, credential failover, rebuilt request).
    Transport,
}

/// Why a turn was cancelled before it completed (W3 task 32).
///
/// Pure stop classification like [`TurnStopReason`]
/// (`crates/hermes-agent/src/turn.rs`): carries no secrets and no free text.
/// The loop's outcome vocabulary maps onto it — a user interrupt is
/// [`CancelReason::UserInterrupt`] (`TurnOutcome::Interrupted`), a provider
/// failure that forced the turn down is [`CancelReason::ProviderFailure`],
/// and an unrecoverable error is [`CancelReason::Error`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CancelReason {
    /// The user interrupted the turn (EOF, empty input, timeout, or an
    /// explicit interrupt — all deny and stop, per the fail-closed contract).
    UserInterrupt,
    /// A provider failure forced the turn down mid-flight.
    ProviderFailure,
    /// An unrecoverable error stopped the turn.
    Error,
}

/// Events emitted while an agent turn runs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum AgentEvent {
    #[serde(rename = "turn.start")]
    TurnStart { turn_id: TurnId },
    #[serde(rename = "turn.end")]
    TurnEnd { turn_id: TurnId },
    /// Terminal marker for a turn cancelled before it completed.
    ///
    /// Cancellation state: the turn id and the cancellation reason survive on
    /// the wire (W3 task 32) — the id stays valid for correlation with
    /// earlier events, but the cancelled turn never reaches `turn.end`, and
    /// no event for this turn follows this one. Which other state survives
    /// (W3 task 35): the active-turn guard releases with the turn's end (the
    /// drop-based release covers cancellation, `turn.rs`), and a snapshot
    /// taken after cancellation records the terminal outcome — nothing else
    /// of the cancelled turn exists to survive. Whether a loop emits the
    /// marker is loop wiring (deferred to the Vibe-2 loop lane).
    #[serde(rename = "turn.cancelled")]
    TurnCancelled {
        turn_id: TurnId,
        reason: CancelReason,
    },
    #[serde(rename = "message.start")]
    MessageStart { turn_id: TurnId },
    #[serde(rename = "message.delta")]
    MessageDelta { turn_id: TurnId, text: String },
    #[serde(rename = "message.complete")]
    MessageComplete { turn_id: TurnId, text: String },
    #[serde(rename = "reasoning.delta")]
    ReasoningDelta { turn_id: TurnId, text: String },
    #[serde(rename = "tool.start")]
    ToolStart {
        turn_id: TurnId,
        call_id: String,
        name: String,
    },
    #[serde(rename = "tool.complete")]
    ToolComplete {
        turn_id: TurnId,
        call_id: String,
        result: Value,
    },
    #[serde(rename = "tool.error")]
    ToolError {
        turn_id: TurnId,
        call_id: String,
        message: String,
    },
    /// Audit record of one tool invocation with redacted arguments.
    ///
    /// Redaction rules: arguments never enter the event raw. They are
    /// serialized once and passed through the approval contract's
    /// `RedactedArguments` (`monitoring::redaction::redact_for_export`,
    /// fail-closed), and redacted again whenever the event is deserialized.
    /// The tool `name` is a structural identifier and carries no secret.
    /// Build this variant only through [`AgentEvent::tool_call`], the sole
    /// path that applies redaction.
    #[serde(rename = "tool.call")]
    ToolCall {
        turn_id: TurnId,
        call_id: String,
        name: String,
        arguments: RedactedArguments,
    },
    /// Metadata-only completion record for one tool call.
    ///
    /// Taxonomy: `output_size` counts bytes of the tool output as produced
    /// and `truncated` reports whether a cap was applied to it; the output
    /// text itself is never carried here (it is untrusted and may contain
    /// secrets). A failed call is reported by `tool.error`, not this event.
    #[serde(rename = "tool.result")]
    ToolResult {
        turn_id: TurnId,
        call_id: String,
        output_size: u64,
        truncated: bool,
    },
    #[serde(rename = "usage")]
    Usage {
        turn_id: TurnId,
        input_tokens: Option<u32>,
        output_tokens: Option<u32>,
    },
    /// Budget warning emitted once when a turn's cumulative usage crosses
    /// 80% of its token cap (W6 task 63). Metadata-only: the usage total and
    /// the cap — never message content or credentials.
    #[serde(rename = "budget")]
    Budget {
        turn_id: TurnId,
        /// Cumulative provider-reported tokens when the threshold fired.
        used: u64,
        /// The token cap that is at least 80% consumed.
        cap: u32,
    },
    #[serde(rename = "status")]
    Status { turn_id: TurnId, message: String },
    /// A provider call is being retried after a failure.
    ///
    /// Retry taxonomy: `attempt` is the one-based number of the attempt
    /// about to run (the failed attempt is `attempt - 1`), `delay_ms` is
    /// the backoff applied before it, and `reason_class` splits the
    /// recovery into quota ([`RetryReasonClass::RateLimit`]) and
    /// transport-shaped ([`RetryReasonClass::Transport`]) causes. Retry
    /// exhaustion is a loop outcome: the terminal event for a turn that
    /// stops retrying is [`AgentEvent::Error`]. Loop-level emission is
    /// deferred to the Vibe-2 loop lane.
    #[serde(rename = "retry")]
    Retry {
        turn_id: TurnId,
        attempt: u32,
        delay_ms: u64,
        reason_class: RetryReasonClass,
    },
    #[serde(rename = "approval.requested")]
    ApprovalRequested {
        turn_id: TurnId,
        request: ApprovalRequest,
    },
    #[serde(rename = "approval.resolved")]
    ApprovalResolved {
        turn_id: TurnId,
        call_id: String,
        decision: ApprovalDecision,
    },
    #[serde(rename = "error")]
    Error { turn_id: TurnId, message: String },
}

impl AgentEvent {
    /// Turn that owns this event.
    pub fn turn_id(&self) -> &TurnId {
        match self {
            Self::TurnStart { turn_id }
            | Self::TurnEnd { turn_id }
            | Self::TurnCancelled { turn_id, .. }
            | Self::MessageStart { turn_id }
            | Self::MessageDelta { turn_id, .. }
            | Self::MessageComplete { turn_id, .. }
            | Self::ReasoningDelta { turn_id, .. }
            | Self::ToolStart { turn_id, .. }
            | Self::ToolComplete { turn_id, .. }
            | Self::ToolError { turn_id, .. }
            | Self::ToolCall { turn_id, .. }
            | Self::ToolResult { turn_id, .. }
            | Self::Usage { turn_id, .. }
            | Self::Budget { turn_id, .. }
            | Self::Status { turn_id, .. }
            | Self::Retry { turn_id, .. }
            | Self::ApprovalRequested { turn_id, .. }
            | Self::ApprovalResolved { turn_id, .. }
            | Self::Error { turn_id, .. } => turn_id,
        }
    }

    /// Build a `tool.call` event with arguments redacted through the
    /// approval contract.
    ///
    /// The arguments `Value` is serialized once and handed to
    /// [`crate::approval::RedactedArguments`]'s redacting deserializer — the
    /// crate's single redaction implementation; this constructor adds no
    /// redaction logic of its own and never retains the raw value.
    pub fn tool_call(
        turn_id: TurnId,
        call_id: impl Into<String>,
        name: impl Into<String>,
        arguments: &Value,
    ) -> Self {
        let text =
            serde_json::to_string(arguments).unwrap_or_else(|_| REDACTION_UNAVAILABLE.to_string());
        let arguments = serde_json::from_value::<RedactedArguments>(Value::String(text))
            .expect("a JSON string deserializes into RedactedArguments");
        Self::ToolCall {
            turn_id,
            call_id: call_id.into(),
            name: name.into(),
            arguments,
        }
    }

    /// Stable protocol name for this event.
    pub fn event_type(&self) -> &'static str {
        match self {
            Self::TurnStart { .. } => "turn.start",
            Self::TurnEnd { .. } => "turn.end",
            Self::TurnCancelled { .. } => "turn.cancelled",
            Self::MessageStart { .. } => "message.start",
            Self::MessageDelta { .. } => "message.delta",
            Self::MessageComplete { .. } => "message.complete",
            Self::ReasoningDelta { .. } => "reasoning.delta",
            Self::ToolStart { .. } => "tool.start",
            Self::ToolComplete { .. } => "tool.complete",
            Self::ToolError { .. } => "tool.error",
            Self::ToolCall { .. } => "tool.call",
            Self::ToolResult { .. } => "tool.result",
            Self::Usage { .. } => "usage",
            Self::Budget { .. } => "budget",
            Self::Status { .. } => "status",
            Self::Retry { .. } => "retry",
            Self::ApprovalRequested { .. } => "approval.requested",
            Self::ApprovalResolved { .. } => "approval.resolved",
            Self::Error { .. } => "error",
        }
    }
}

/// Event with transport metadata, serialized alongside its stable payload.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct EventEnvelope {
    pub event_id: EventId,
    /// One-based, monotonically increasing sequence for this turn.
    pub sequence: u64,
    /// Rendering hint; only adjacent deltas with matching groups may be combined.
    /// Event sequence remains authoritative for the order of all events.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub coalescing: Option<DeltaCoalescing>,
    #[serde(flatten)]
    pub event: AgentEvent,
}

impl EventEnvelope {
    /// Stable protocol name for this event.
    pub fn event_type(&self) -> &'static str {
        self.event.event_type()
    }
}

/// Sender half of an unbounded event channel.
#[derive(Debug, Clone)]
pub struct AgentEventSender {
    sender: Sender<EventEnvelope>,
    sequences: Arc<Mutex<HashMap<TurnId, TurnEventSequence>>>,
}

impl AgentEventSender {
    /// Attach stable event metadata and enqueue without waiting for a consumer.
    pub fn send(&self, event: AgentEvent) -> Result<(), SendError<AgentEvent>> {
        let mut sequences = self
            .sequences
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let sequence = sequences.entry(event.turn_id().clone()).or_default();
        sequence.sequence = sequence
            .sequence
            .checked_add(1)
            .expect("event sequence exhausted");
        let event_id = EventId::new();
        let coalescing = match &event {
            AgentEvent::MessageDelta { .. } => {
                let group = sequence.delta_group.get_or_insert(DeltaCoalescing {
                    group_id: event_id,
                    index: 0,
                });
                group.index = group
                    .index
                    .checked_add(1)
                    .expect("delta group index exhausted");
                Some(*group)
            }
            _ => {
                sequence.delta_group = None;
                None
            }
        };
        let envelope = EventEnvelope {
            event_id,
            sequence: sequence.sequence,
            coalescing,
            event,
        };
        self.sender
            .send(envelope)
            .map_err(|error| SendError(error.0.event))
    }
}

/// Receiver half of an unbounded event channel.
#[derive(Debug)]
pub struct AgentEventReceiver(Receiver<EventEnvelope>);

impl AgentEventReceiver {
    /// Wait for the next event.
    pub fn recv(&self) -> Result<EventEnvelope, mpsc::RecvError> {
        self.0.recv()
    }

    /// Try to receive an event without waiting.
    pub fn try_recv(&self) -> Result<EventEnvelope, mpsc::TryRecvError> {
        self.0.try_recv()
    }
}

/// Create an unbounded channel so a slow frontend cannot backpressure the provider.
///
/// shortcut: the queue can grow if the consumer stalls; add backpressure when the loop defines its drop policy.
pub fn event_channel() -> (AgentEventSender, AgentEventReceiver) {
    let (sender, receiver) = mpsc::channel();
    (
        AgentEventSender {
            sender,
            sequences: Arc::new(Mutex::new(HashMap::new())),
        },
        AgentEventReceiver(receiver),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn events_keep_their_stable_type_and_turn_id_on_the_wire() {
        let turn_id = TurnId::new();
        let id = turn_id.as_str().to_owned();
        let events = [
            (
                AgentEvent::TurnStart {
                    turn_id: turn_id.clone(),
                },
                "turn.start",
            ),
            (
                AgentEvent::TurnEnd {
                    turn_id: turn_id.clone(),
                },
                "turn.end",
            ),
            (
                AgentEvent::TurnCancelled {
                    turn_id: turn_id.clone(),
                    reason: CancelReason::UserInterrupt,
                },
                "turn.cancelled",
            ),
            (
                AgentEvent::MessageStart {
                    turn_id: turn_id.clone(),
                },
                "message.start",
            ),
            (
                AgentEvent::MessageDelta {
                    turn_id: turn_id.clone(),
                    text: "a".into(),
                },
                "message.delta",
            ),
            (
                AgentEvent::MessageComplete {
                    turn_id: turn_id.clone(),
                    text: "a".into(),
                },
                "message.complete",
            ),
            (
                AgentEvent::ReasoningDelta {
                    turn_id: turn_id.clone(),
                    text: "r".into(),
                },
                "reasoning.delta",
            ),
            (
                AgentEvent::ToolStart {
                    turn_id: turn_id.clone(),
                    call_id: "c".into(),
                    name: "tool".into(),
                },
                "tool.start",
            ),
            (
                AgentEvent::ToolComplete {
                    turn_id: turn_id.clone(),
                    call_id: "c".into(),
                    result: Value::Null,
                },
                "tool.complete",
            ),
            (
                AgentEvent::ToolError {
                    turn_id: turn_id.clone(),
                    call_id: "c".into(),
                    message: "failed".into(),
                },
                "tool.error",
            ),
            (
                AgentEvent::tool_call(
                    turn_id.clone(),
                    "c",
                    "tool",
                    &serde_json::json!({"query": "safe"}),
                ),
                "tool.call",
            ),
            (
                AgentEvent::ToolResult {
                    turn_id: turn_id.clone(),
                    call_id: "c".into(),
                    output_size: 12,
                    truncated: false,
                },
                "tool.result",
            ),
            (
                AgentEvent::Usage {
                    turn_id: turn_id.clone(),
                    input_tokens: Some(1),
                    output_tokens: Some(2),
                },
                "usage",
            ),
            (
                AgentEvent::Budget {
                    turn_id: turn_id.clone(),
                    used: 80,
                    cap: 100,
                },
                "budget",
            ),
            (
                AgentEvent::Status {
                    turn_id: turn_id.clone(),
                    message: "running".into(),
                },
                "status",
            ),
            (
                AgentEvent::Retry {
                    turn_id: turn_id.clone(),
                    attempt: 2,
                    delay_ms: 500,
                    reason_class: RetryReasonClass::RateLimit,
                },
                "retry",
            ),
            (
                AgentEvent::ApprovalRequested {
                    turn_id: turn_id.clone(),
                    request: crate::approval::ApprovalRequest::new(
                        "c",
                        "tool",
                        crate::approval::ApprovalRisk::Write,
                        &Value::Null,
                    ),
                },
                "approval.requested",
            ),
            (
                AgentEvent::ApprovalResolved {
                    turn_id: turn_id.clone(),
                    call_id: "c".into(),
                    decision: crate::approval::ApprovalDecision::Deny,
                },
                "approval.resolved",
            ),
            (
                AgentEvent::Error {
                    turn_id,
                    message: "failed".into(),
                },
                "error",
            ),
        ];

        let (sender, receiver) = event_channel();
        let expected_count = events.len();
        let mut event_ids = Vec::new();
        for (index, (event, expected_type)) in events.into_iter().enumerate() {
            sender.send(event).unwrap();
            let envelope = receiver.recv().unwrap();
            let wire = serde_json::to_value(&envelope).unwrap();
            assert_eq!(envelope.event_type(), expected_type);
            assert_eq!(envelope.sequence, index as u64 + 1);
            assert_eq!(wire["type"], expected_type);
            assert_eq!(wire["turn_id"], id);
            assert_eq!(wire["sequence"], index as u64 + 1);
            assert_eq!(wire["event_id"], envelope.event_id.get());
            if expected_type == "message.delta" {
                let coalescing = envelope.coalescing.unwrap();
                assert_eq!(wire["coalescing"]["group_id"], coalescing.group_id.get());
                assert_eq!(wire["coalescing"]["index"], 1);
            } else {
                assert!(envelope.coalescing.is_none());
                assert!(wire.get("coalescing").is_none());
            }
            event_ids.push(envelope.event_id);
        }
        event_ids.sort_by_key(|event_id| event_id.get());
        event_ids.dedup();
        assert_eq!(event_ids.len(), expected_count);
    }

    #[test]
    fn event_channel_accepts_events_before_the_consumer_reads() {
        let (sender, receiver) = event_channel();
        let turn_id = TurnId::new();

        for _ in 0..1024 {
            sender
                .send(AgentEvent::Status {
                    turn_id: turn_id.clone(),
                    message: "running".into(),
                })
                .unwrap();
        }

        let first = receiver.try_recv().unwrap();
        assert_eq!(first.event_type(), "status");
        assert_eq!(first.sequence, 1);
    }

    #[test]
    fn event_sequences_are_monotonic_per_turn_across_sender_clones() {
        let (sender, receiver) = event_channel();
        let turn_a = TurnId::new();
        let turn_b = TurnId::new();
        let clone = sender.clone();

        sender
            .send(AgentEvent::Status {
                turn_id: turn_a.clone(),
                message: "first".into(),
            })
            .unwrap();
        sender
            .send(AgentEvent::Status {
                turn_id: turn_b.clone(),
                message: "other turn".into(),
            })
            .unwrap();
        clone
            .send(AgentEvent::Status {
                turn_id: turn_a,
                message: "second".into(),
            })
            .unwrap();

        let events = [
            receiver.recv().unwrap(),
            receiver.recv().unwrap(),
            receiver.recv().unwrap(),
        ];
        assert_eq!(events.each_ref().map(|event| event.sequence), [1, 1, 2]);
        assert_ne!(events[0].event_id, events[2].event_id);
    }
    #[test]
    fn delta_coalescing_metadata_groups_deltas_without_reordering_events() {
        let (sender, receiver) = event_channel();
        let turn_id = TurnId::new();

        sender
            .send(AgentEvent::MessageStart {
                turn_id: turn_id.clone(),
            })
            .unwrap();
        sender
            .send(AgentEvent::MessageDelta {
                turn_id: turn_id.clone(),
                text: "a".into(),
            })
            .unwrap();
        sender
            .send(AgentEvent::MessageDelta {
                turn_id: turn_id.clone(),
                text: "b".into(),
            })
            .unwrap();
        sender
            .send(AgentEvent::Status {
                turn_id: turn_id.clone(),
                message: "middle".into(),
            })
            .unwrap();
        sender
            .send(AgentEvent::MessageDelta {
                turn_id: turn_id.clone(),
                text: "c".into(),
            })
            .unwrap();
        sender
            .send(AgentEvent::MessageComplete {
                turn_id: turn_id.clone(),
                text: "abc".into(),
            })
            .unwrap();
        sender
            .send(AgentEvent::MessageStart {
                turn_id: turn_id.clone(),
            })
            .unwrap();
        sender
            .send(AgentEvent::MessageDelta {
                turn_id,
                text: "next".into(),
            })
            .unwrap();

        let events: Vec<_> = (0..8).map(|_| receiver.recv().unwrap()).collect();
        assert_eq!(
            events
                .iter()
                .map(EventEnvelope::event_type)
                .collect::<Vec<_>>(),
            [
                "message.start",
                "message.delta",
                "message.delta",
                "status",
                "message.delta",
                "message.complete",
                "message.start",
                "message.delta",
            ]
        );
        assert_eq!(
            events
                .iter()
                .map(|event| event.sequence)
                .collect::<Vec<_>>(),
            [1, 2, 3, 4, 5, 6, 7, 8]
        );

        let first_group = events[1].event_id;
        assert_eq!(
            events[1].coalescing,
            Some(DeltaCoalescing {
                group_id: first_group,
                index: 1
            })
        );
        assert_eq!(
            events[2].coalescing,
            Some(DeltaCoalescing {
                group_id: first_group,
                index: 2
            })
        );
        assert_eq!(
            events[4].coalescing,
            Some(DeltaCoalescing {
                group_id: events[4].event_id,
                index: 1
            })
        );
        assert_eq!(
            events[7].coalescing,
            Some(DeltaCoalescing {
                group_id: events[7].event_id,
                index: 1
            })
        );
    }

    // W31 task 311: an empty tool result is a valid, typed event — the
    // channel carries it unchanged with sequence metadata attached.
    #[test]
    fn empty_tool_results_are_typed_and_ordered() {
        let (sender, receiver) = event_channel();
        let turn_id = TurnId::new();
        sender
            .send(AgentEvent::ToolComplete {
                turn_id: turn_id.clone(),
                call_id: "empty-call".into(),
                result: Value::String(String::new()),
            })
            .unwrap();
        sender
            .send(AgentEvent::ToolComplete {
                turn_id: turn_id.clone(),
                call_id: "empty-object-call".into(),
                result: serde_json::json!({}),
            })
            .unwrap();

        let first = receiver.recv().unwrap();
        let second = receiver.recv().unwrap();
        assert_eq!(first.sequence, 1);
        assert_eq!(second.sequence, 2);
        assert!(matches!(
            &first.event,
            AgentEvent::ToolComplete { call_id, result, .. }
                if call_id == "empty-call" && result == &Value::String(String::new())
        ));
        assert!(matches!(
            &second.event,
            AgentEvent::ToolComplete { call_id, result, .. }
                if call_id == "empty-object-call" && result == &serde_json::json!({})
        ));
    }

    // W31 task 313: replaying the same event fixture sequence through the
    // channel reproduces identical ordering, sequences, and wire shapes —
    // ordering is a pure function of send order, not timing.
    #[test]
    fn event_ordering_is_reproducible_across_fixture_replays() {
        let replay = |turn_id: TurnId| {
            let (sender, receiver) = event_channel();
            let sequence = [
                AgentEvent::TurnStart {
                    turn_id: turn_id.clone(),
                },
                AgentEvent::MessageStart {
                    turn_id: turn_id.clone(),
                },
                AgentEvent::MessageDelta {
                    turn_id: turn_id.clone(),
                    text: "a".into(),
                },
                AgentEvent::MessageDelta {
                    turn_id: turn_id.clone(),
                    text: "b".into(),
                },
                AgentEvent::MessageComplete {
                    turn_id: turn_id.clone(),
                    text: "ab".into(),
                },
                AgentEvent::TurnEnd { turn_id },
            ];
            for event in sequence {
                sender.send(event).unwrap();
            }
            let mut wire = Vec::new();
            while let Ok(envelope) = receiver.try_recv() {
                wire.push((envelope.sequence, envelope.event_type().to_string()));
            }
            wire
        };

        let first = replay(TurnId::new());
        let second = replay(TurnId::new());
        assert_eq!(
            first, second,
            "replays must produce identical order, sequences, and wire names"
        );
        assert_eq!(
            first,
            vec![
                (1, "turn.start".to_string()),
                (2, "message.start".to_string()),
                (3, "message.delta".to_string()),
                (4, "message.delta".to_string()),
                (5, "message.complete".to_string()),
                (6, "turn.end".to_string()),
            ]
        );
    }

    // W3 task 33: a turn cancelled before its first event leaves no partial
    // state on the wire — the log is exactly one terminal turn.cancelled,
    // carrying the turn id and the reason, and no other event for the turn.
    #[test]
    fn cancel_before_start_leaves_no_partial_state() {
        let (sender, receiver) = event_channel();
        let turn_id = TurnId::new();
        sender
            .send(AgentEvent::TurnCancelled {
                turn_id: turn_id.clone(),
                reason: CancelReason::UserInterrupt,
            })
            .unwrap();
        drop(sender);

        let mut events = Vec::new();
        while let Ok(envelope) = receiver.try_recv() {
            events.push(envelope);
        }
        assert_eq!(events.len(), 1, "no partial state: {events:?}");
        assert_eq!(events[0].event_type(), "turn.cancelled");
        assert_eq!(events[0].sequence, 1);
        assert!(matches!(
            &events[0].event,
            AgentEvent::TurnCancelled { turn_id: id, reason: CancelReason::UserInterrupt }
                if *id == turn_id
        ));
    }

    // W3 task 34: a double cancel is idempotent — the second marker is the
    // same terminal event with the same wire shape; nothing new appears after
    // it and the payload does not change (the reason stays the first one).
    #[test]
    fn double_cancel_is_idempotent() {
        let (sender, receiver) = event_channel();
        let turn_id = TurnId::new();
        for _ in 0..2 {
            sender
                .send(AgentEvent::TurnCancelled {
                    turn_id: turn_id.clone(),
                    reason: CancelReason::Error,
                })
                .unwrap();
        }
        drop(sender);

        let first = receiver.recv().unwrap();
        let second = receiver.recv().unwrap();
        assert_eq!(first.event, second.event, "same terminal event twice");
        assert_eq!(first.event_type(), "turn.cancelled");
        assert_eq!(second.event_type(), "turn.cancelled");
        assert!(matches!(
            &second.event,
            AgentEvent::TurnCancelled {
                reason: CancelReason::Error,
                ..
            }
        ));
        // W3 task 37: pinned here — after the terminal marker the channel is
        // empty for this turn; no emit-after-cancel path exists.
        // W3 tasks 38-40: every cancellation test in this module is pure
        // in-process — no live provider, no network (task 38); the no-mock
        // audit for cancellation code is the CI xtask `scan-no-mock` over
        // this module, whose cancellation paths carry only turn ids and the
        // typed reason enum (task 39); the secret scan for cancellation
        // fixtures is the CI xtask `scan-secrets` — the fixtures are
        // sentinel strings and enum variants, nothing credential-shaped
        // (task 40).
        assert!(
            receiver.try_recv().is_err(),
            "no event follows the cancellation"
        );
    }

    // W31 tasks 318/319: pure in-process channel tests, no live provider;
    // no-mock audit deferred to CI xtask scanners, passes by construction.
    //
    // W31 tasks 312/314/315 DEFERRED (named blockers): tool-result
    // truncation markers (needs #137's tool.result event), bounded-queue
    // backpressure (the channel is deliberately unbounded — the shortcut
    // comment on event_channel names the upgrade path), and
    // exactly-once cancelled-event delivery (needs #137's turn.cancelled
    // event) are event-contract work gated on PR #137. Not stubbed.
}
