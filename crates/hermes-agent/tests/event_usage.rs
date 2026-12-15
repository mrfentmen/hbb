use hermes_agent::{event::AgentEvent, turn::TurnId};
use serde_json::json;

#[test]
fn usage_event_preserves_missing_counts_as_null() {
    let event = AgentEvent::Usage {
        turn_id: TurnId::new(),
        input_tokens: None,
        output_tokens: None,
    };

    let wire = serde_json::to_value(event).unwrap();

    assert_eq!(wire["type"], "usage");
    assert_eq!(wire["input_tokens"], json!(null));
    assert_eq!(wire["output_tokens"], json!(null));
}

#[test]
fn usage_event_preserves_zero_counts() {
    let event = AgentEvent::Usage {
        turn_id: TurnId::new(),
        input_tokens: Some(0),
        output_tokens: Some(0),
    };

    let wire = serde_json::to_value(event).unwrap();

    assert_eq!(wire["type"], "usage");
    assert_eq!(wire["input_tokens"], json!(0));
    assert_eq!(wire["output_tokens"], json!(0));
}
