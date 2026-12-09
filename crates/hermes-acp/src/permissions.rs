//! ACP permission bridging for Hermes dangerous-command approvals: the
//! option list, the pending tool-call card, and the outcome mapping.
//!
//! PARITY: `acp_adapter/permissions.py` @ a6d60ed — the pure builders and
//! `_map_outcome_to_hermes` (lines 12-75). The reply *decision* itself
//! (fail-closed `decide`, terminal update) already lives in
//! `server::permission`; this module is everything upstream builds
//! before the client answers, plus `resolve_permission_timeout`'s
//! fallback shape. The async scheduling (`await_permission`) stays with
//! the server's transport seam.

use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::json;

use crate::types::{
    ContentBlock, KnownSessionUpdateTag, KnownToolCallStatus, PermissionOption,
    PermissionOptionKind, PermissionOutcome, SessionUpdate, SessionUpdateTag, TextBlockTag,
    ToolCallStatus, UpdateContent,
};

/// ACP permission option id -> Hermes approval result.
///
/// PARITY: `_OPTION_ID_TO_HERMES` — ids are stable across the
/// `allow_permanent=True`/`False` paths even though the option list
/// differs.
pub fn option_id_to_hermes(option_id: &str) -> Option<&'static str> {
    match option_id {
        "allow_once" => Some("once"),
        "allow_session" => Some("session"),
        "allow_always" => Some("always"),
        "deny" | "deny_always" => Some("deny"),
        _ => None,
    }
}

static PERMISSION_REQUEST_IDS: AtomicU64 = AtomicU64::new(1);

/// Next `perm-check-N` id (upstream: `itertools.count(1)`).
pub fn next_permission_request_id() -> u64 {
    PERMISSION_REQUEST_IDS.fetch_add(1, Ordering::Relaxed)
}

fn option(id: &str, kind: PermissionOptionKind, name: &str) -> PermissionOption {
    PermissionOption {
        option_id: id.to_string(),
        kind,
        name: Some(name.to_string()),
        extra: Default::default(),
    }
}

/// ACP options matching Hermes approval semantics.
///
/// PARITY: `_build_permission_options`. A gate that re-asks every time
/// (`allow_session=False`, e.g. protected agent-instruction writes)
/// collapses to the same two options as a Smart DENY override —
/// offering a scope Hermes discards would re-prompt every write.
/// ACP has no session-scoped kind: `allow_session` rides `allow_always`
/// kind with Hermes semantics in the id. `deny_always` is offered only
/// when the installed SDK accepts the `reject_always` kind (upstream
/// probes it); here the kind is always accepted when not once-only.
pub fn build_permission_options(
    allow_permanent: bool,
    allow_session: bool,
    smart_denied: bool,
) -> Vec<PermissionOption> {
    let once_only = smart_denied || !allow_session;
    let mut options = vec![option("allow_once", PermissionOptionKind::AllowOnce, "Allow once")];
    if !once_only {
        options.push(option(
            "allow_session",
            PermissionOptionKind::AllowAlways,
            "Allow for session",
        ));
        if allow_permanent {
            options.push(option(
                "allow_always",
                PermissionOptionKind::AllowAlways,
                "Allow always",
            ));
        }
    }
    options.push(option("deny", PermissionOptionKind::RejectOnce, "Deny"));
    if !once_only {
        options.push(option(
            "deny_always",
            PermissionOptionKind::RejectAlways,
            "Deny always",
        ));
    }
    options
}

/// The `ToolCallUpdate` (not `ToolCallStart`) payload attached to a
/// permission request; unique `perm-check-N` ids keep concurrent
/// requests apart.
///
/// PARITY: `_build_permission_tool_call`.
pub fn build_permission_tool_call(command: &str, description: &str) -> SessionUpdate {
    let content_text = if description.is_empty() {
        format!("$ {command}")
    } else {
        format!("{description}\n$ {command}")
    };
    SessionUpdate {
        tag: SessionUpdateTag::Known(KnownSessionUpdateTag::ToolCallUpdate),
        tool_call_id: Some(format!("perm-check-{}", next_permission_request_id())),
        title: Some(if description.is_empty() {
            command.to_string()
        } else {
            format!("{description}: {command}")
        }),
        kind: Some(crate::types::ToolKind::Known(crate::types::KnownToolKind::Execute)),
        status: Some(ToolCallStatus::Known(KnownToolCallStatus::Pending)),
        content: Some(UpdateContent::Block(ContentBlock::Text {
            block_type: TextBlockTag::Text,
            text: content_text,
        })),
        raw_input: Some(json!({"command": command, "description": description})),
        ..Default::default()
    }
}

/// Map an ACP permission outcome into Hermes approval strings.
///
/// PARITY: `_map_outcome_to_hermes` — a non-`AllowedOutcome` (here: no
/// outcome at all) denies; an option id outside the offered set denies;
/// a known id maps through [`option_id_to_hermes`], unknown ids deny.
pub fn map_outcome_to_hermes(
    outcome: Option<&PermissionOutcome>,
    allowed_option_ids: &[String],
) -> &'static str {
    let Some(outcome) = outcome else {
        return "deny";
    };
    let Some(option_id) = outcome.option_id.as_deref() else {
        return "deny";
    };
    if !allowed_option_ids.iter().any(|id| id == option_id) {
        return "deny";
    }
    option_id_to_hermes(option_id).unwrap_or("deny")
}

/// `None` -> the caller's configured approvals timeout (same knob as
/// CLI/gateway prompts, default 300 s); a given timeout passes through.
///
/// PARITY: `resolve_permission_timeout` — the knob read itself
/// (`approval.context._get_approval_timeout`) is injected.
pub fn resolve_permission_timeout(timeout: Option<f64>, configured: &dyn Fn() -> f64) -> f64 {
    timeout.unwrap_or_else(configured)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{Extra, PermissionOutcomeKind};

    fn ids(options: &[PermissionOption]) -> Vec<String> {
        options.iter().map(|o| o.option_id.clone()).collect()
    }

    #[test]
    fn full_option_list_matches_upstream_order_and_kinds() {
        let options = build_permission_options(true, true, false);
        assert_eq!(
            ids(&options),
            ["allow_once", "allow_session", "allow_always", "deny", "deny_always"]
        );
        assert_eq!(options[1].kind, PermissionOptionKind::AllowAlways);
        assert_eq!(options[1].name.as_deref(), Some("Allow for session"));
        assert_eq!(options[2].name.as_deref(), Some("Allow always"));
        assert_eq!(options[3].kind, PermissionOptionKind::RejectOnce);
        assert_eq!(options[4].kind, PermissionOptionKind::RejectAlways);
    }

    #[test]
    fn no_permanent_and_once_only_collapse_as_upstream() {
        assert_eq!(
            ids(&build_permission_options(false, true, false)),
            ["allow_once", "allow_session", "deny", "deny_always"]
        );
        assert_eq!(
            ids(&build_permission_options(true, false, false)),
            ["allow_once", "deny"]
        );
        assert_eq!(
            ids(&build_permission_options(true, true, true)),
            ["allow_once", "deny"]
        );
    }

    #[test]
    fn tool_call_card_text_and_unique_ids() {
        let a = build_permission_tool_call("rm -rf /tmp/x", "dangerous");
        let b = build_permission_tool_call("ls", "");
        assert!(a.tool_call_id.as_deref().unwrap().starts_with("perm-check-"));
        assert_ne!(a.tool_call_id, b.tool_call_id);
        assert_eq!(a.title.as_deref(), Some("dangerous: rm -rf /tmp/x"));
        assert_eq!(
            a.content,
            Some(UpdateContent::Block(ContentBlock::Text {
                block_type: TextBlockTag::Text,
                text: "dangerous\n$ rm -rf /tmp/x".into(),
            }))
        );
        assert_eq!(a.raw_input, Some(json!({"command": "rm -rf /tmp/x", "description": "dangerous"})));
        assert_eq!(b.title.as_deref(), Some("ls"));
        assert_eq!(b.status, Some(ToolCallStatus::Known(KnownToolCallStatus::Pending)));
    }

    fn outcome(option_id: Option<&str>) -> PermissionOutcome {
        PermissionOutcome {
            outcome: PermissionOutcomeKind::Selected,
            option_id: option_id.map(str::to_string),
            kind: None,
            extra: Extra::default(),
        }
    }

    #[test]
    fn outcome_mapping_is_fail_closed() {
        let allowed: Vec<String> = ids(&build_permission_options(true, true, false));
        assert_eq!(map_outcome_to_hermes(None, &allowed), "deny");
        assert_eq!(map_outcome_to_hermes(Some(&outcome(None)), &allowed), "deny");
        assert_eq!(
            map_outcome_to_hermes(Some(&outcome(Some("allow_session"))), &allowed),
            "session"
        );
        assert_eq!(
            map_outcome_to_hermes(Some(&outcome(Some("deny_always"))), &allowed),
            "deny"
        );
        // Not offered in this request -> deny even though the id is known.
        let once_only: Vec<String> = ids(&build_permission_options(true, true, true));
        assert_eq!(
            map_outcome_to_hermes(Some(&outcome(Some("allow_always"))), &once_only),
            "deny"
        );
        assert_eq!(option_id_to_hermes("bogus"), None);
    }

    #[test]
    fn timeout_passthrough_and_fallback() {
        assert_eq!(resolve_permission_timeout(Some(60.0), &|| 300.0), 60.0);
        assert_eq!(resolve_permission_timeout(None, &|| 300.0), 300.0);
    }
}
