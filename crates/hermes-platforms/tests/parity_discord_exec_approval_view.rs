//! Parity for `plugins/platforms/discord/adapter_exec_approval_view.py` @ `a6d60ed`.
//!
//! Mirrors `tests/gateway/test_discord_component_auth.py` and
//! `tests/gateway/test_discord_exec_approval_content.py`: the card's button set, admin click gate,
//! and the resolve/retire state machine. Test doubles stand in for i18n, the base view gate and the
//! gateway approval queue; production code contains no fake path.

use std::cell::RefCell;
use std::collections::HashSet;

use hermes_platforms::discord_exec_approval_view::{
    build_exec_approval_view, button_layout, check_admin, normalized_admin_ids, AdminCheck,
    ApprovalBackend, ApprovalChoice, ExecApprovalView, GateOutcome, Interaction, ResolveAction,
    RetireReason, Translator, ViewConfig,
};
use serde_json::{json, Value};

struct Tr;

impl Translator for Tr {
    fn t(&self, key: &str) -> String {
        format!("[{key}]")
    }

    fn by_user(&self, label: &str, user: &str) -> String {
        format!("{label} by {user}")
    }

    fn refusal_text(&self, requester: &str) -> String {
        format!("only {requester} can answer")
    }
}

type ResolveCall = (String, String, Option<String>, String);

struct Backend {
    refusal: Option<String>,
    result: Result<i64, String>,
    calls: RefCell<Vec<ResolveCall>>,
    refusals: RefCell<usize>,
}

impl Backend {
    fn new(result: Result<i64, String>) -> Self {
        Self {
            refusal: None,
            result,
            calls: RefCell::new(Vec::new()),
            refusals: RefCell::new(0),
        }
    }

    fn refusing(requester: &str) -> Self {
        Self {
            refusal: Some(requester.to_string()),
            result: Ok(1),
            calls: RefCell::new(Vec::new()),
            refusals: RefCell::new(0),
        }
    }
}

impl ApprovalBackend for Backend {
    fn refusal(
        &self,
        _session_key: &str,
        _actor_id: &str,
        _extra: &Value,
        _request_id: Option<&str>,
        _choice: &str,
    ) -> Option<String> {
        *self.refusals.borrow_mut() += 1;
        self.refusal.clone()
    }

    fn resolve_card(
        &self,
        session_key: &str,
        choice: &str,
        request_id: Option<&str>,
        actor_id: &str,
        _extra: &Value,
    ) -> Result<i64, String> {
        self.calls.borrow_mut().push((
            session_key.to_string(),
            choice.to_string(),
            request_id.map(str::to_string),
            actor_id.to_string(),
        ));
        self.result.clone()
    }
}

fn interaction() -> Interaction {
    Interaction {
        user_id: Some("99999".into()),
        display_name: "tester".into(),
    }
}

fn view(request_id: Option<&str>) -> ExecApprovalView {
    build_exec_approval_view(ViewConfig {
        session_key: "agent:other:discord:555".into(),
        request_id: request_id.map(str::to_string),
        ..ViewConfig::default()
    })
}

#[test]
fn button_removals_follow_upstream_init_order() {
    assert_eq!(
        button_layout(true, true, false, true),
        hermes_platforms::discord_exec_approval_view::ButtonLayout {
            allow_once: true,
            allow_session: true,
            allow_always: true,
            deny: true,
        }
    );
    assert_eq!(
        button_layout(true, true, true, true),
        hermes_platforms::discord_exec_approval_view::ButtonLayout {
            allow_once: true,
            allow_session: false,
            allow_always: false,
            deny: true,
        }
    );
    assert_eq!(
        button_layout(true, false, false, true),
        hermes_platforms::discord_exec_approval_view::ButtonLayout {
            allow_once: true,
            allow_session: false,
            allow_always: false,
            deny: true,
        }
    );
    assert_eq!(
        button_layout(false, true, false, true),
        hermes_platforms::discord_exec_approval_view::ButtonLayout {
            allow_once: true,
            allow_session: true,
            allow_always: false,
            deny: true,
        }
    );
    assert_eq!(
        button_layout(true, true, false, false),
        hermes_platforms::discord_exec_approval_view::ButtonLayout {
            allow_once: false,
            allow_session: true,
            allow_always: true,
            deny: true,
        }
    );
}

#[test]
fn admin_ids_are_stringified_trimmed_and_empty_dropped() {
    let ids = normalized_admin_ids(&[
        " 11111 ".to_string(),
        "".to_string(),
        "   ".to_string(),
        "42".to_string(),
    ]);
    assert_eq!(ids, HashSet::from(["11111".to_string(), "42".to_string()]));
}

#[test]
fn require_admin_gate_fails_closed_without_configured_admins() {
    let clicker = interaction();
    assert_eq!(
        check_admin(false, true, &HashSet::from(["99999".into()]), &clicker),
        AdminCheck {
            allowed: false,
            misconfigured: false
        }
    );
    assert_eq!(
        check_admin(true, false, &HashSet::new(), &clicker),
        AdminCheck {
            allowed: true,
            misconfigured: false
        }
    );
    assert_eq!(
        check_admin(true, true, &HashSet::from(["99999".into()]), &clicker),
        AdminCheck {
            allowed: true,
            misconfigured: false
        }
    );
    assert_eq!(
        check_admin(true, true, &HashSet::new(), &clicker),
        AdminCheck {
            allowed: false,
            misconfigured: true
        }
    );
    assert_eq!(
        check_admin(true, true, &HashSet::from(["11111".into()]), &clicker),
        AdminCheck {
            allowed: false,
            misconfigured: false
        }
    );
}

#[test]
fn view_keeps_discord_prompt_timeout_and_request_id() {
    let view = build_exec_approval_view(ViewConfig {
        session_key: "agent:other:discord:555".into(),
        request_id: Some("request-1".into()),
        timeout_secs: 3600,
        admin_user_ids: vec![" 11111 ".into()],
        approval_extra: json!({"scope": "chat"}),
        ..ViewConfig::default()
    });
    assert_eq!(view.timeout_secs, 3600);
    assert_eq!(view.request_id.as_deref(), Some("request-1"));
    assert!(view.admin_user_ids.contains("11111"));
    assert_eq!(view.approval_extra, json!({"scope": "chat"}));
}

#[test]
fn gate_refusal_does_not_touch_the_approval_queue() {
    for verdict in [GateOutcome::AlreadyResolved, GateOutcome::Unauthorized] {
        let mut view = view(None);
        let backend = Backend::new(Ok(1));
        assert_eq!(
            view.resolve(&interaction(), ApprovalChoice::Once, verdict, &backend, &Tr),
            ResolveAction::GateRefused(verdict)
        );
        assert!(backend.calls.borrow().is_empty());
        assert!(!view.resolved);
        assert!(!view.backend_settled);
    }
}

#[test]
fn refusal_leaves_the_card_live_and_only_tells_the_clicker() {
    let mut view = view(None);
    let backend = Backend::refusing("Ada");
    assert_eq!(
        view.resolve(
            &interaction(),
            ApprovalChoice::Once,
            GateOutcome::Proceed,
            &backend,
            &Tr
        ),
        ResolveAction::Ephemeral("only Ada can answer".into())
    );
    assert!(backend.calls.borrow().is_empty());
    assert_eq!(*backend.refusals.borrow(), 1);
    assert!(!view.resolved);
    assert!(!view.backend_settled);
}

#[test]
fn successful_click_finalizes_with_the_user_attribution() {
    let mut view = view(Some("request-1"));
    let backend = Backend::new(Ok(2));
    assert_eq!(
        view.resolve(
            &interaction(),
            ApprovalChoice::Once,
            GateOutcome::Proceed,
            &backend,
            &Tr
        ),
        ResolveAction::Finalize {
            label: "[gateway.exec_approval.action_once] by tester".into(),
            expired: false,
        }
    );
    assert_eq!(
        *backend.calls.borrow(),
        vec![(
            "agent:other:discord:555".to_string(),
            "once".to_string(),
            Some("request-1".to_string()),
            "99999".to_string()
        )]
    );
    assert!(view.resolved);
    assert!(view.backend_settled);
}

#[test]
fn a_request_settled_elsewhere_is_not_resolved_by_a_late_click() {
    let mut view = view(Some("expired"));
    let backend = Backend::new(Ok(0));
    assert_eq!(
        view.resolve(
            &interaction(),
            ApprovalChoice::Once,
            GateOutcome::Proceed,
            &backend,
            &Tr
        ),
        ResolveAction::Ephemeral("[platform.discord.approval.no_longer_pending]".into())
    );
    // Upstream leaves `resolved` set before the resolve call; the card is left alone but will
    // answer later clicks with the already-resolved notice. Only the settle flag is rolled back.
    assert!(view.resolved);
    assert!(!view.backend_settled);
}

#[test]
fn a_no_op_click_without_a_request_id_marks_the_card_expired() {
    let mut view = view(None);
    let backend = Backend::new(Ok(0));
    assert_eq!(
        view.resolve(
            &interaction(),
            ApprovalChoice::Once,
            GateOutcome::Proceed,
            &backend,
            &Tr
        ),
        ResolveAction::Finalize {
            label: "[platform.discord.approval.expired]".into(),
            expired: true,
        }
    );
    assert!(view.resolved);
    assert!(!view.backend_settled);
}

#[test]
fn a_failed_resolution_keeps_the_card_live_for_a_retry() {
    let mut view = view(Some("request-1"));
    let backend = Backend::new(Err("queue unavailable".into()));
    assert_eq!(
        view.resolve(
            &interaction(),
            ApprovalChoice::Deny,
            GateOutcome::Proceed,
            &backend,
            &Tr
        ),
        ResolveAction::Ephemeral("[platform.discord.approval.click_failed]".into())
    );
    assert!(!view.resolved);
    assert!(!view.backend_settled);
}

#[test]
fn timeout_and_settlement_serialize_retirement() {
    let mut card = view(Some("request-1"));
    assert_eq!(
        card.on_timeout(&Tr),
        Some("[platform.discord.prompt.expired_footer]".into())
    );
    assert!(card.resolved);
    assert!(!card.backend_settled);
    assert!(card.disabled);
    // A text answer arriving after the timeout owns the final footer.
    assert_eq!(
        card.retire(RetireReason::Resolved, true, &Tr),
        Some("[platform.discord.approval.already_resolved]".into())
    );
    assert_eq!(
        card.on_timeout(&Tr),
        None,
        "a queued timeout cannot overwrite the settlement"
    );

    for (reason, footer) in [
        (
            RetireReason::Resolved,
            "[platform.discord.approval.already_resolved]",
        ),
        (
            RetireReason::Timeout,
            "[platform.discord.prompt.expired_footer]",
        ),
        (
            RetireReason::Gone,
            "[platform.discord.approval.no_longer_pending]",
        ),
        (
            RetireReason::Cancel,
            "[platform.discord.slash_confirm.resolved_cancel]",
        ),
    ] {
        let mut card = view(None);
        assert_eq!(card.retire(reason, true, &Tr), Some(footer.to_string()));
        assert!(card.backend_settled);
    }
}

#[test]
fn a_failed_embed_edit_stamps_the_card_through_its_message() {
    let mut view = view(None);
    view.backend_settled = true; // the click already recorded the approval
    assert_eq!(
        view.handle_finalize_failure(&Tr),
        Some("[platform.discord.approval.already_resolved]".into())
    );
    assert!(view.backend_settled);
    assert!(view.resolved);
    assert!(view.disabled);
}
