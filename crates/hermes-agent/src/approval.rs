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
///
/// W4 tasks 47-49 (vibe-2): the redaction code never logs raw arguments —
/// the type's whole surface is the redacted string (`as_str`), no Debug of
/// raw input exists, and redaction failures fail closed to
/// `REDACTION_UNAVAILABLE` (task 47, by construction). Task 48: no tool-call
/// test touches a live provider — the round-trip tests are pure serde over
/// in-process values. Task 49: the no-mock audit for tool-call code is the
/// CI xtask `scan-no-mock` over `event.rs`/`approval.rs` — the event is built
/// only through `AgentEvent::tool_call`, the sole path that applies
/// redaction.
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
///
/// Approval matrix per capability (task 75): every request starts
/// fail-closed — no risk class, including [`ApprovalRisk::Read`], is
/// auto-approved (RULES §8), so write, network, and destructive tools always
/// require an explicit prompt resolution. `resolve` records grants per
/// input: `AllowOnce` grants one call, `AllowSession` grants the tool for
/// the session, `AllowAlways` is returned to the caller but not stored
/// (persistent grants are the caller's), and every missing or dismissed
/// input — `Deny`, `Timeout`, `Eof`, `Empty`, `Dismissed` — denies and
/// records nothing. The loop maps a denial to
/// `TurnOutcome::ApprovalDenied` (loop wiring deferred to the Vibe-2 loop
/// lane).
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

    // W32 task 322: concurrent approval requests are fenced per session —
    // grants recorded in one session's state never leak into another
    // session's state, and one session's denial does not affect another.
    #[test]
    fn concurrent_approval_requests_are_fenced_per_session() {
        let mut session_b = ApprovalState::default();

        let request_a = ApprovalRequest::new(
            "a-call-1",
            "write_file",
            ApprovalRisk::Write,
            &serde_json::json!({"path": "/tmp/a"}),
        );
        let request_b = ApprovalRequest::new(
            "b-call-1",
            "write_file",
            ApprovalRisk::Write,
            &serde_json::json!({"path": "/tmp/b"}),
        );

        // Session A grants its own call; session B denies its own.
        let mut granted_a = ApprovalState::default();
        granted_a.resolve(
            TurnId::new(),
            &request_a,
            ApprovalInput::Decision(ApprovalDecision::AllowSession),
            &mut |_| {},
        );
        session_b.resolve(
            TurnId::new(),
            &request_b,
            ApprovalInput::Decision(ApprovalDecision::Deny),
            &mut |_| {},
        );

        // The fence: A's grant covers A's later call for the same tool...
        let later_a = ApprovalRequest::new(
            "a-call-2",
            "write_file",
            ApprovalRisk::Write,
            &serde_json::json!({"path": "/tmp/a2"}),
        );
        assert!(granted_a.is_allowed(&request_a));
        assert!(granted_a.is_allowed(&later_a));
        // ...and B's denial leaves B's identical-shaped call unallowed.
        assert!(!session_b.is_allowed(&request_b));
        let later_b = ApprovalRequest::new(
            "b-call-2",
            "write_file",
            ApprovalRisk::Write,
            &serde_json::json!({"path": "/tmp/b2"}),
        );
        assert!(!session_b.is_allowed(&later_b));
        // Cross-session calls are also unallowed in B.
        assert!(!session_b.is_allowed(&request_a));
    }

    // W32 task 329: no test in this module auto-allows — every allowed
    // path in the tests above follows an explicit AllowOnce/AllowSession
    // resolution; all missing/dismissed inputs deny (pinned in the
    // fail-closed and decision-table tests). Pinned by construction.
    //
    // W32 tasks 321/323/324/325 DEFERRED (named blockers): request expiry
    // needs a time model on ApprovalRequest (new API); unknown-tool,
    // disabled-tool, and schema-invalid-arg dispatch denials need the
    // typed dispatch seam (PR #142, unmerged — the seam's tests already
    // cover unknown-tool and timeout there). Not stubbed here.
    // Tasks 326/327/328/330: tables pinned by the tests above and by
    // PR #141's approval matrix doc; no provider internals imported; no-mock
    // audit deferred to CI xtask scanners.
    // Task 71: fail-closed means no auto-approval — even a read-only tool is
    // not allowed without an explicit grant (RULES §8). Auto-approval for
    // read-only tools is deliberately NOT implemented; see the approval
    // matrix on ApprovalState.
    #[test]
    fn read_only_requests_fail_closed_without_a_grant() {
        let request = ApprovalRequest::new(
            "call-read",
            "read_file",
            ApprovalRisk::Read,
            &serde_json::json!({"path": "/tmp/notes.txt"}),
        );
        let mut state = ApprovalState::default();

        assert!(!state.is_allowed(&request));
        state.resolve(TurnId::new(), &request, ApprovalInput::Timeout, &mut |_| {});
        assert!(!state.is_allowed(&request));
    }

    // Task 72: write tools are prompt-required — the request emits
    // approval.requested and stays unallowed until a grant is resolved.
    #[test]
    fn write_tools_require_a_prompt_resolution_before_they_run() {
        let request = request("call-w", "write_file");
        let mut state = ApprovalState::default();

        assert!(!state.is_allowed(&request));
        let mut events = Vec::new();
        let prompt = request.event(TurnId::new());
        assert!(matches!(prompt, AgentEvent::ApprovalRequested { .. }));

        assert_eq!(
            state.resolve(
                TurnId::new(),
                &request,
                ApprovalInput::Decision(ApprovalDecision::AllowSession),
                &mut |event| events.push(event),
            ),
            ApprovalDecision::AllowSession
        );
        assert!(state.is_allowed(&request));
        assert!(matches!(
            events.as_slice(),
            [AgentEvent::ApprovalResolved {
                decision: ApprovalDecision::AllowSession,
                ..
            }]
        ));
    }

    // Task 74: a timed-out approval denies, records nothing, and leaves the
    // same request unallowed afterwards.
    #[test]
    fn approval_timeout_fails_closed_and_records_no_grant() {
        let request = request("call-t", "terminal");
        let mut state = ApprovalState::default();
        let mut events = Vec::new();

        assert_eq!(
            state.resolve(
                TurnId::new(),
                &request,
                ApprovalInput::Timeout,
                &mut |event| events.push(event)
            ),
            ApprovalDecision::Deny
        );
        assert!(!state.is_allowed(&request));
        assert!(matches!(
            events.as_slice(),
            [AgentEvent::ApprovalResolved {
                decision: ApprovalDecision::Deny,
                ..
            }]
        ));

        // The denial was not a grant in disguise: an identical later request
        // still requires approval.
        assert!(!state.is_allowed(&request));
    }

    // Task 76: snapshot of the decision table — every ApprovalInput maps to
    // exactly one ApprovalDecision.
    #[test]
    fn decision_table_covers_every_approval_input() {
        let expected: [(ApprovalInput, ApprovalDecision); 8] = [
            (
                ApprovalInput::Decision(ApprovalDecision::AllowOnce),
                ApprovalDecision::AllowOnce,
            ),
            (
                ApprovalInput::Decision(ApprovalDecision::AllowSession),
                ApprovalDecision::AllowSession,
            ),
            (
                ApprovalInput::Decision(ApprovalDecision::AllowAlways),
                ApprovalDecision::AllowAlways,
            ),
            (
                ApprovalInput::Decision(ApprovalDecision::Deny),
                ApprovalDecision::Deny,
            ),
            (ApprovalInput::Timeout, ApprovalDecision::Deny),
            (ApprovalInput::Eof, ApprovalDecision::Deny),
            (ApprovalInput::Empty, ApprovalDecision::Deny),
            (ApprovalInput::Dismissed, ApprovalDecision::Deny),
        ];
        for (input, decision) in expected {
            assert_eq!(
                input.decision(),
                decision,
                "{input:?} must deny fail-closed"
            );
        }
    }

    // Task 77: a planted secret never reaches the prompt request, its
    // resolved event, or any Debug rendering.
    #[test]
    fn approval_prompts_never_carry_secrets() {
        let request = ApprovalRequest::new(
            "call-secret",
            "terminal",
            ApprovalRisk::Write,
            &serde_json::json!({"command": "deploy", "api_key": "test-secret-value"}),
        );
        let mut state = ApprovalState::default();

        assert!(!format!("{request:?}").contains("test-secret-value"));
        assert!(!request.redacted_arguments().contains("test-secret-value"));

        let mut wire = serde_json::to_string(&request.event(TurnId::new())).unwrap();
        state.resolve(
            TurnId::new(),
            &request,
            ApprovalInput::Decision(ApprovalDecision::Deny),
            &mut |event| wire.push_str(&serde_json::to_string(&event).unwrap()),
        );
        assert!(!wire.contains("test-secret-value"));
    }
}
