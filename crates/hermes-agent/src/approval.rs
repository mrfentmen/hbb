//! Fail-closed approval request and per-turn grants.

use crate::event::AgentEvent;
use crate::monitoring::redaction::redact_for_export;
use crate::turn::TurnId;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;
use std::collections::HashSet;

const REDACTION_UNAVAILABLE: &str = "[redaction-unavailable]";

/// Risk attached to a tool approval request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalRisk {
    Read,
    Write,
    Network,
    Destructive,
}

/// Arguments safe to serialize in an approval prompt or event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub struct RedactedArguments(String);

impl RedactedArguments {
    fn from_value(value: &Value) -> Self {
        match serde_json::to_string(value) {
            Ok(raw) => Self(redact_text(&raw)),
            Err(_) => Self(REDACTION_UNAVAILABLE.to_string()),
        }
    }

    /// Redacted JSON text.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl<'de> Deserialize<'de> for RedactedArguments {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        String::deserialize(deserializer).map(|raw| Self(redact_text(&raw)))
    }
}

fn redact_text(raw: &str) -> String {
    redact_for_export(Some(raw)).unwrap_or_else(|| REDACTION_UNAVAILABLE.to_string())
}

/// Tool action awaiting user approval. Arguments are redacted at construction
/// and again when deserialized from an event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApprovalRequest {
    call_id: String,
    tool: String,
    risk: ApprovalRisk,
    redacted_arguments: RedactedArguments,
}

impl ApprovalRequest {
    /// Create a request without retaining raw arguments.
    pub fn new(
        call_id: impl Into<String>,
        tool: impl Into<String>,
        risk: ApprovalRisk,
        arguments: &Value,
    ) -> Self {
        Self {
            call_id: call_id.into(),
            tool: tool.into(),
            risk,
            redacted_arguments: RedactedArguments::from_value(arguments),
        }
    }

    pub fn call_id(&self) -> &str {
        &self.call_id
    }

    pub fn tool(&self) -> &str {
        &self.tool
    }

    pub fn risk(&self) -> ApprovalRisk {
        self.risk
    }

    pub fn redacted_arguments(&self) -> &str {
        self.redacted_arguments.as_str()
    }

    /// Event-safe request payload.
    pub fn event(&self, turn_id: TurnId) -> AgentEvent {
        AgentEvent::ApprovalRequested {
            turn_id,
            request: self.clone(),
        }
    }
}

/// User choice for one approval request.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalDecision {
    AllowOnce,
    AllowSession,
    AllowAlways,
    #[default]
    Deny,
}

/// Approval result or a fail-closed input path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApprovalInput {
    Decision(ApprovalDecision),
    Timeout,
    Eof,
    Empty,
    Dismissed,
}

impl ApprovalInput {
    /// Convert every missing or dismissed response into denial.
    pub fn decision(self) -> ApprovalDecision {
        match self {
            Self::Decision(decision) => decision,
            Self::Timeout | Self::Eof | Self::Empty | Self::Dismissed => ApprovalDecision::Deny,
        }
    }
}

/// One session's one-time and session-scoped approvals.
#[derive(Debug, Default)]
pub struct ApprovalState {
    once: HashSet<String>,
    session: HashSet<String>,
}

impl ApprovalState {
    /// Resolve a request, record scoped grants, and emit the chosen decision.
    ///
    /// Persistent `AllowAlways` is returned to the caller but not stored here.
    pub fn resolve(
        &mut self,
        turn_id: TurnId,
        request: &ApprovalRequest,
        input: ApprovalInput,
        emit: &mut dyn FnMut(AgentEvent),
    ) -> ApprovalDecision {
        let decision = input.decision();
        match decision {
            ApprovalDecision::AllowOnce => {
                self.once.insert(request.call_id.clone());
            }
            ApprovalDecision::AllowSession => {
                self.session.insert(request.tool.clone());
            }
            ApprovalDecision::AllowAlways | ApprovalDecision::Deny => {}
        }
        emit(AgentEvent::ApprovalResolved {
            turn_id,
            call_id: request.call_id.clone(),
            decision,
        });
        decision
    }

    /// Check a session grant or consume a one-time call grant.
    pub fn is_allowed(&mut self, request: &ApprovalRequest) -> bool {
        self.session.contains(&request.tool) || self.once.remove(&request.call_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(call_id: &str, tool: &str) -> ApprovalRequest {
        ApprovalRequest::new(
            call_id,
            tool,
            ApprovalRisk::Write,
            &serde_json::json!({"path": "/tmp/file", "api_key": "secret-value"}),
        )
    }

    #[test]
    fn denial_paths_fail_closed_and_emit_the_decision() {
        for input in [
            ApprovalInput::Decision(ApprovalDecision::Deny),
            ApprovalInput::Timeout,
            ApprovalInput::Eof,
            ApprovalInput::Empty,
            ApprovalInput::Dismissed,
        ] {
            let request = request("call-1", "write");
            let mut state = ApprovalState::default();
            let mut events = Vec::new();

            assert_eq!(
                state.resolve(TurnId::new(), &request, input, &mut |event| events
                    .push(event)),
                ApprovalDecision::Deny
            );
            assert!(!state.is_allowed(&request));
            assert!(matches!(
                events.as_slice(),
                [AgentEvent::ApprovalResolved {
                    call_id,
                    decision: ApprovalDecision::Deny,
                    ..
                }] if call_id == "call-1"
            ));
        }
    }

    #[test]
    fn allow_once_is_consumed_by_one_matching_call() {
        let request = request("call-1", "write");
        let mut state = ApprovalState::default();

        assert_eq!(
            state.resolve(
                TurnId::new(),
                &request,
                ApprovalInput::Decision(ApprovalDecision::AllowOnce),
                &mut |_| {},
            ),
            ApprovalDecision::AllowOnce
        );
        assert!(state.is_allowed(&request));
        assert!(!state.is_allowed(&request));
    }

    #[test]
    fn allow_session_covers_later_calls_for_the_same_tool() {
        let first = request("call-1", "write");
        let later = request("call-2", "write");
        let other = request("call-3", "terminal");
        let mut state = ApprovalState::default();

        state.resolve(
            TurnId::new(),
            &first,
            ApprovalInput::Decision(ApprovalDecision::AllowSession),
            &mut |_| {},
        );

        assert!(state.is_allowed(&first));
        assert!(state.is_allowed(&later));
        assert!(!state.is_allowed(&other));
    }

    #[test]
    fn request_redacts_arguments_in_debug_and_wire_events() {
        let request = request("call-1", "write");
        assert!(!format!("{request:?}").contains("secret-value"));
        assert!(!request.redacted_arguments().contains("secret-value"));

        let event = request.event(TurnId::new());
        let wire = serde_json::to_string(&event).unwrap();
        assert!(wire.contains("approval.requested"));
        assert!(!wire.contains("secret-value"));
        assert!(matches!(event, AgentEvent::ApprovalRequested { .. }));
    }

    #[test]
    fn deserialized_request_redacts_arguments_again() {
        let event: AgentEvent = serde_json::from_value(serde_json::json!({
            "type": "approval.requested",
            "turn_id": TurnId::new(),
            "request": {
                "call_id": "call-1",
                "tool": "write",
                "risk": "write",
                "redacted_arguments": r#"{"api_key":"secret-value"}"#
            }
        }))
        .unwrap();

        let wire = serde_json::to_string(&event).unwrap();
        assert!(!wire.contains("secret-value"));
    }
}
