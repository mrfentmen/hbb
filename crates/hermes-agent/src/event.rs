//! Stable event contract and non-blocking event channel for agent turns.

use crate::turn::TurnId;
use serde::Serialize;
use serde_json::Value;
use std::sync::mpsc::{self, Receiver, SendError, Sender};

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
    /// Stable protocol name for this event.
    pub fn event_type(&self) -> &'static str {
        match self {
            Self::MessageStart { .. } => "message.start",
            Self::MessageDelta { .. } => "message.delta",
            Self::MessageComplete { .. } => "message.complete",
            Self::ReasoningDelta { .. } => "reasoning.delta",
            Self::ToolStart { .. } => "tool.start",
            Self::ToolComplete { .. } => "tool.complete",
            Self::ToolError { .. } => "tool.error",
            Self::Usage { .. } => "usage",
            Self::Status { .. } => "status",
            Self::Error { .. } => "error",
        }
    }
}

/// Sender half of an unbounded event channel.
#[derive(Debug, Clone)]
pub struct AgentEventSender(Sender<AgentEvent>);

impl AgentEventSender {
    /// Send an event without waiting for a consumer.
    pub fn send(&self, event: AgentEvent) -> Result<(), SendError<AgentEvent>> {
        self.0.send(event)
    }
}

/// Receiver half of an event channel.
#[derive(Debug)]
pub struct AgentEventReceiver(Receiver<AgentEvent>);

impl AgentEventReceiver {
    /// Wait for the next event.
    pub fn recv(&self) -> Result<AgentEvent, mpsc::RecvError> {
        self.0.recv()
    }

    /// Try to receive an event without waiting.
    pub fn try_recv(&self) -> Result<AgentEvent, mpsc::TryRecvError> {
        self.0.try_recv()
    }
}

/// Create an unbounded channel so a slow frontend cannot backpressure the provider.
///
/// shortcut: the queue can grow if the consumer stalls; add backpressure when the loop defines its drop policy.
pub fn event_channel() -> (AgentEventSender, AgentEventReceiver) {
    let (sender, receiver) = mpsc::channel();
    (AgentEventSender(sender), AgentEventReceiver(receiver))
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

        for (event, expected_type) in events {
            let wire = serde_json::to_value(&event).unwrap();
            assert_eq!(event.event_type(), expected_type);
            assert_eq!(wire["type"], expected_type);
            assert_eq!(wire["turn_id"], id);
        }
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

        assert_eq!(receiver.try_recv().unwrap().event_type(), "status");
    }
}
