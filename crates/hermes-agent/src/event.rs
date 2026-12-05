//! Stable event contract and non-blocking event channel for agent turns.

use crate::turn::TurnId;
use hermes_logging::{redact_for_egress, REDACTION_UNAVAILABLE};
use serde::Serialize;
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

/// JSON tool arguments safe to expose in event payloads and debug output.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(transparent)]
pub struct RedactedArguments(Box<Value>);

impl RedactedArguments {
    /// Redact secret values before constructing the event payload.
    pub fn new(arguments: &Value) -> Self {
        let Ok(serialized) = serde_json::to_string(arguments) else {
            return Self(Box::new(Value::String(REDACTION_UNAVAILABLE.into())));
        };
        let redacted = redact_for_egress(&serialized);
        Self(Box::new(serde_json::from_str(&redacted).unwrap_or_else(
            |_| Value::String(REDACTION_UNAVAILABLE.into()),
        )))
    }
}

/// Events emitted while an agent turn runs.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "type")]
pub enum AgentEvent {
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
    #[serde(rename = "tool.call")]
    ToolCall {
        turn_id: TurnId,
        call_id: String,
        name: String,
        /// Arguments after secret redaction.
        arguments: RedactedArguments,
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
    #[serde(rename = "usage")]
    Usage {
        turn_id: TurnId,
        input_tokens: Option<u32>,
        output_tokens: Option<u32>,
    },
    #[serde(rename = "status")]
    Status { turn_id: TurnId, message: String },
    #[serde(rename = "error")]
    Error { turn_id: TurnId, message: String },
}

impl AgentEvent {
    /// Turn that owns this event.
    pub fn turn_id(&self) -> &TurnId {
        match self {
            Self::MessageStart { turn_id }
            | Self::MessageDelta { turn_id, .. }
            | Self::MessageComplete { turn_id, .. }
            | Self::ReasoningDelta { turn_id, .. }
            | Self::ToolStart { turn_id, .. }
            | Self::ToolCall { turn_id, .. }
            | Self::ToolComplete { turn_id, .. }
            | Self::ToolError { turn_id, .. }
            | Self::Usage { turn_id, .. }
            | Self::Status { turn_id, .. }
            | Self::Error { turn_id, .. } => turn_id,
        }
    }

    /// Stable protocol name for this event.
    pub fn event_type(&self) -> &'static str {
        match self {
            Self::MessageStart { .. } => "message.start",
            Self::MessageDelta { .. } => "message.delta",
            Self::MessageComplete { .. } => "message.complete",
            Self::ReasoningDelta { .. } => "reasoning.delta",
            Self::ToolStart { .. } => "tool.start",
            Self::ToolCall { .. } => "tool.call",
            Self::ToolComplete { .. } => "tool.complete",
            Self::ToolError { .. } => "tool.error",
            Self::Usage { .. } => "usage",
            Self::Status { .. } => "status",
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
    sequences: Arc<Mutex<HashMap<TurnId, u64>>>,
}

impl AgentEventSender {
    /// Attach stable event metadata and enqueue without waiting for a consumer.
    pub fn send(&self, event: AgentEvent) -> Result<(), SendError<AgentEvent>> {
        let mut sequences = self
            .sequences
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let sequence = sequences.entry(event.turn_id().clone()).or_default();
        *sequence = sequence.checked_add(1).expect("event sequence exhausted");
        let envelope = EventEnvelope {
            event_id: EventId::new(),
            sequence: *sequence,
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
                AgentEvent::ToolCall {
                    turn_id: turn_id.clone(),
                    call_id: "c".into(),
                    name: "tool".into(),
                    arguments: RedactedArguments::new(
                        &serde_json::json!({"api_key": "test-secret-value", "query": "safe"}),
                    ),
                },
                "tool.call",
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
                AgentEvent::Usage {
                    turn_id: turn_id.clone(),
                    input_tokens: Some(1),
                    output_tokens: Some(2),
                },
                "usage",
            ),
            (
                AgentEvent::Status {
                    turn_id: turn_id.clone(),
                    message: "running".into(),
                },
                "status",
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
    fn tool_call_arguments_are_redacted_before_they_reach_the_event_channel() {
        let (sender, receiver) = event_channel();
        let turn_id = TurnId::new();
        sender
            .send(AgentEvent::ToolCall {
                turn_id,
                call_id: "call-1".into(),
                name: "search".into(),
                arguments: RedactedArguments::new(
                    &serde_json::json!({"api_key": "test-secret-value", "query": "safe"}),
                ),
            })
            .unwrap();

        let envelope = receiver.recv().unwrap();
        let wire = serde_json::to_value(&envelope).unwrap();
        let serialized = serde_json::to_string(&envelope).unwrap();
        let debug = format!("{envelope:?}");
        assert_eq!(wire["type"], "tool.call");
        assert_eq!(wire["call_id"], "call-1");
        assert_eq!(wire["name"], "search");
        assert_eq!(wire["arguments"]["query"], "safe");
        assert_ne!(wire["arguments"]["api_key"], "test-secret-value");
        assert!(!serialized.contains("test-secret-value"));
        assert!(!debug.contains("test-secret-value"));
    }
}
