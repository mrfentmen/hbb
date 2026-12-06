//! Task 76: `session/request_permission` round trip and the fail-closed
//! denial defaults. Mapping is 1:1 with the upstream adapter
//! (`verification/acp-contract.md` "Detail": `allow_once|allow_session|
//! allow_always -> once|session|always`, `deny|deny_always -> deny`;
//! unknown option id / cancelled / no reply -> deny; timeout is its own
//! still-closed verdict). RULES §7/§8: approval is fail-closed — EOF,
//! timeout, error, and dismissal all deny; allow requires an explicit
//! offered allow option echoed back by the client.

use crate::types::{
    KnownToolCallStatus, PermissionOption, PermissionOutcome, PermissionOutcomeKind,
    RequestPermissionResult, SessionUpdate, ToolCallStatus,
};

/// Verdict for one permission request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    /// Allowed for one turn, the rest of the session, or persistently —
    /// only ever from an explicit client echo of a offered allow option.
    Allow(Grant),
    /// Fail-closed deny.
    Deny,
    /// Client did not answer in time. Distinct from deny (upstream reports
    /// "timed out without user response") but still closed: not an allow.
    Timeout,
}

impl Decision {
    /// Fail-closed check: only an explicit allow is an allow.
    pub fn is_allow(&self) -> bool {
        matches!(self, Decision::Allow(_))
    }
}

/// Scope of an allow decision (upstream Hermes approval kinds).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Grant {
    Once,
    Session,
    Always,
}

/// What the client (or the transport) produced for a permission request.
#[derive(Debug, Clone, PartialEq)]
pub enum PermissionReply {
    /// A parsed `session/request_permission` response from the client.
    Responded(RequestPermissionResult),
    /// No response: EOF, disconnect, transport error, or a JSON-RPC error
    /// response. Fail-closed deny.
    NoReply,
    /// The request deadline expired before any reply.
    Timeout,
}

impl PermissionReply {
    /// Convenience constructor from an optional reply (a JSON-RPC error
    /// response or dropped connection surfaces as `None`).
    pub fn from_option(reply: Option<RequestPermissionResult>) -> Self {
        match reply {
            Some(r) => PermissionReply::Responded(r),
            None => PermissionReply::NoReply,
        }
    }
}

/// Map a reply to a decision against the offered options.
///
/// The option id echoed by the client must be one of the ids offered with
/// this request AND a canonical allow/deny id; anything else denies.
pub fn decide(reply: &PermissionReply, options: &[PermissionOption]) -> Decision {
    match reply {
        PermissionReply::NoReply => Decision::Deny,
        PermissionReply::Timeout => Decision::Timeout,
        PermissionReply::Responded(result) => {
            let outcome: &PermissionOutcome = &result.outcome;
            if outcome.outcome != PermissionOutcomeKind::Selected {
                // Dismissal / cancellation of the prompt: deny.
                return Decision::Deny;
            }
            let Some(option_id) = outcome.option_id.as_deref() else {
                return Decision::Deny;
            };
            // The echoed id must be one actually offered.
            if !options.iter().any(|o| o.option_id == option_id) {
                return Decision::Deny;
            }
            match option_id {
                "allow_once" => Decision::Allow(Grant::Once),
                "allow_session" => Decision::Allow(Grant::Session),
                "allow_always" => Decision::Allow(Grant::Always),
                "deny" | "deny_always" => Decision::Deny,
                _ => Decision::Deny,
            }
        }
    }
}

/// Terminal update for the permission tool-call bubble: allowed ->
/// `completed`, otherwise `failed` (fixture `permission_bubble_terminal_status`).
pub fn terminal_tool_update(tool_call: &SessionUpdate, decision: &Decision) -> SessionUpdate {
    let status = if decision.is_allow() {
        ToolCallStatus::Known(KnownToolCallStatus::Completed)
    } else {
        ToolCallStatus::Known(KnownToolCallStatus::Failed)
    };
    SessionUpdate {
        tag: crate::types::SessionUpdateTag::Known(
            crate::types::KnownSessionUpdateTag::ToolCallUpdate,
        ),
        tool_call_id: tool_call.tool_call_id.clone(),
        status: Some(status),
        ..SessionUpdate::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{Extra, PermissionOptionKind};
    use serde_json::json;

    fn options() -> Vec<PermissionOption> {
        // Verbatim option list from permission-denied.json.
        [
            ("allow_once", PermissionOptionKind::AllowOnce, "Allow once"),
            (
                "allow_session",
                PermissionOptionKind::AllowAlways,
                "Allow for session",
            ),
            (
                "allow_always",
                PermissionOptionKind::AllowAlways,
                "Allow always",
            ),
            ("deny", PermissionOptionKind::RejectOnce, "Deny"),
            (
                "deny_always",
                PermissionOptionKind::RejectAlways,
                "Deny always",
            ),
        ]
        .into_iter()
        .map(|(id, kind, name)| PermissionOption {
            option_id: id.into(),
            kind,
            name: Some(name.into()),
            extra: Extra::default(),
        })
        .collect()
    }

    fn reply_outcome(v: serde_json::Value) -> PermissionReply {
        PermissionReply::Responded(serde_json::from_value(json!({ "outcome": v })).unwrap())
    }

    #[test]
    fn deny_option_maps_to_deny() {
        // permission-denied.json step 1: client selects "deny".
        let d = decide(
            &reply_outcome(
                json!({"outcome": "selected", "optionId": "deny", "kind": "reject_once"}),
            ),
            &options(),
        );
        assert_eq!(d, Decision::Deny);
        assert!(!d.is_allow());
    }

    #[test]
    fn allow_options_map_to_once_session_always() {
        for (id, want) in [
            ("allow_once", Grant::Once),
            ("allow_session", Grant::Session),
            ("allow_always", Grant::Always),
        ] {
            let d = decide(
                &reply_outcome(json!({"outcome": "selected", "optionId": id})),
                &options(),
            );
            assert_eq!(d, Decision::Allow(want), "option {id}");
        }
    }

    #[test]
    fn cancelled_dismissal_denies() {
        let d = decide(&reply_outcome(json!({"outcome": "cancelled"})), &options());
        assert_eq!(d, Decision::Deny);
    }

    #[test]
    fn unknown_option_id_denies() {
        let d = decide(
            &reply_outcome(
                json!({"outcome": "selected", "optionId": "allow_nope", "kind": "allow_once"}),
            ),
            &options(),
        );
        assert_eq!(d, Decision::Deny);
    }

    #[test]
    fn no_reply_and_error_denies() {
        assert_eq!(
            decide(&PermissionReply::NoReply, &options()),
            Decision::Deny
        );
    }

    #[test]
    fn timeout_is_distinct_but_closed() {
        let d = decide(&PermissionReply::Timeout, &options());
        assert_eq!(d, Decision::Timeout);
        assert!(!d.is_allow(), "timeout must not be an allow");
    }

    #[test]
    fn terminal_status_completed_on_allow_failed_on_deny() {
        let tool_call = serde_json::from_value::<SessionUpdate>(json!({
            "sessionUpdate": "tool_call_update",
            "toolCallId": "perm-check-7",
            "title": "dangerous command: rm -rf /",
            "kind": "execute",
            "status": "pending"
        }))
        .unwrap();
        let denied = terminal_tool_update(&tool_call, &Decision::Deny);
        assert_eq!(denied.tool_call_id.as_deref(), Some("perm-check-7"));
        assert_eq!(
            serde_json::to_value(&denied).unwrap()["status"],
            json!("failed")
        );
        let allowed = terminal_tool_update(&tool_call, &Decision::Allow(Grant::Once));
        assert_eq!(
            serde_json::to_value(&allowed).unwrap()["status"],
            json!("completed")
        );
    }
}
