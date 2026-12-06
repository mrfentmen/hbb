use hermes_agent::{event::AgentEvent, turn::TurnId};
use serde_json::json;

#[test]
fn every_event_variant_round_trips_through_serde() {
    let turn_id = TurnId::new();
    let events = [
        AgentEvent::TurnStart {
            turn_id: turn_id.clone(),
        },
        AgentEvent::TurnEnd {
            turn_id: turn_id.clone(),
        },
        AgentEvent::MessageStart {
            turn_id: turn_id.clone(),
        },
        AgentEvent::MessageDelta {
            turn_id: turn_id.clone(),
            text: "delta".into(),
        },
        AgentEvent::MessageComplete {
            turn_id: turn_id.clone(),
            text: "complete".into(),
        },
        AgentEvent::ReasoningDelta {
            turn_id: turn_id.clone(),
            text: "reasoning".into(),
        },
        AgentEvent::ToolStart {
            turn_id: turn_id.clone(),
            call_id: "call".into(),
            name: "tool".into(),
        },
        AgentEvent::ToolComplete {
            turn_id: turn_id.clone(),
            call_id: "call".into(),
            result: json!({"ok": true}),
        },
        AgentEvent::ToolError {
            turn_id: turn_id.clone(),
            call_id: "call".into(),
            message: "failed".into(),
        },
        AgentEvent::Usage {
            turn_id: turn_id.clone(),
            input_tokens: None,
            output_tokens: Some(0),
        },
        AgentEvent::Budget {
            turn_id: turn_id.clone(),
            used: 80,
            cap: 100,
        },
        AgentEvent::Status {
            turn_id: turn_id.clone(),
            message: "running".into(),
        },
        AgentEvent::Error {
            turn_id,
            message: "failed".into(),
        },
    ];

    for event in events {
        let wire = serde_json::to_value(&event).unwrap();
        let decoded: AgentEvent = serde_json::from_value(wire).unwrap();
        assert_eq!(decoded, event, "{} event", event.event_type());
    }
}
