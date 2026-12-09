//! Discord exec-approval card view (`plugins/platforms/discord/adapter_exec_approval_view.py`
//! @ `a6d60ed`).
//!
//! The four buttons (Allow Once / Allow Session / Always Allow / Deny) resolve through the gateway
//! approval queue; a request that settled elsewhere retires the card with the footer that says why,
//! and a late click never resolves a different pending request.
//!
//! Divergences: upstream builds a discord.py `View` subclass with async handlers and reads i18n,
//! the adapter's prompt timeout, the base view's `_gate`/`_check_auth`, and the gateway's approval
//! functions at call time. This crate has none of those: the caller supplies the timeout,
//! localized strings, gate verdict, auth verdict and backend answers through the seams below, and
//! the helpers return the action the host must perform. Retirement is a synchronous state
//! transition — it needs no lock here because all mutations happen through `&mut self`.

use serde_json::Value;
use std::collections::HashSet;

/// The four buttons upstream declares with `@discord.ui.button`, after `__init__` removes the
/// disabled ones.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ButtonLayout {
    pub allow_once: bool,
    pub allow_session: bool,
    pub allow_always: bool,
    pub deny: bool,
}

/// Upstream `__init__`: `smart_denied` or a missing session drops Session and Always; a missing
/// permanent option drops Always; a command that could not be shown in full drops Once.
pub fn button_layout(
    allow_permanent: bool,
    allow_session: bool,
    smart_denied: bool,
    allow_once: bool,
) -> ButtonLayout {
    let mut layout = ButtonLayout {
        allow_once: true,
        allow_session: true,
        allow_always: true,
        deny: true,
    };
    if smart_denied || !allow_session {
        layout.allow_session = false;
        layout.allow_always = false;
    } else if !allow_permanent {
        layout.allow_always = false;
    }
    if !allow_once {
        layout.allow_once = false;
    }
    layout
}

/// The choice each button sends to the gateway approval queue.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApprovalChoice {
    Once,
    Session,
    Always,
    Deny,
}

impl ApprovalChoice {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Once => "once",
            Self::Session => "session",
            Self::Always => "always",
            Self::Deny => "deny",
        }
    }

    /// The `label_key` each upstream button handler passes to `_resolve`.
    pub fn label_key(self) -> &'static str {
        match self {
            Self::Once => "gateway.exec_approval.action_once",
            Self::Session => "gateway.exec_approval.action_session",
            Self::Always => "gateway.exec_approval.action_always",
            Self::Deny => "gateway.exec_approval.action_deny",
        }
    }
}

/// Upstream `admin_user_ids = {str(a).strip() for a in (admin_user_ids or set()) if str(a).strip()}`.
pub fn normalized_admin_ids(admin_user_ids: &[String]) -> HashSet<String> {
    admin_user_ids
        .iter()
        .map(|id| id.trim())
        .filter(|id| !id.is_empty())
        .map(str::to_string)
        .collect()
}

/// The clicker, as far as this view needs to see it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Interaction {
    /// Upstream `getattr(interaction.user, "id", "")`.
    pub user_id: Option<String>,
    /// Upstream `interaction.user.display_name`, used in the resolved-card label.
    pub display_name: String,
}

/// Outcome of the shared view gate upstream (`_gate`), supplied by the caller because the base
/// `discord.py` view belongs to another module.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GateOutcome {
    Proceed,
    AlreadyResolved,
    Unauthorized,
}

/// Why a card stops accepting clicks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RetireReason {
    Resolved,
    Timeout,
    Gone,
    Cancel,
}

impl RetireReason {
    fn footer_key(self) -> &'static str {
        match self {
            Self::Resolved => "platform.discord.approval.already_resolved",
            Self::Timeout => "platform.discord.prompt.expired_footer",
            Self::Gone => "platform.discord.approval.no_longer_pending",
            Self::Cancel => "platform.discord.slash_confirm.resolved_cancel",
        }
    }
}

/// Localized strings the view needs; the host resolves them with its own i18n.
pub trait Translator {
    fn t(&self, key: &str) -> String;
    /// `t("platform.discord.approval.by_user", label=label, user=user)`.
    fn by_user(&self, label: &str, user: &str) -> String;
    /// `refusal_text(requester)` from the gateway approval actor.
    fn refusal_text(&self, requester: &str) -> String;
}

/// Gateway approval functions the click uses, kept as a seam because that crate is owned
/// elsewhere. `refusal` returns the requester's name when someone else owns the prompt.
pub trait ApprovalBackend {
    fn refusal(
        &self,
        session_key: &str,
        actor_id: &str,
        extra: &Value,
        request_id: Option<&str>,
        choice: &str,
    ) -> Option<String>;

    fn resolve_card(
        &self,
        session_key: &str,
        choice: &str,
        request_id: Option<&str>,
        actor_id: &str,
        extra: &Value,
    ) -> Result<i64, String>;
}

/// What the host must do after a click. Upstream performs these side effects inline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResolveAction {
    /// The shared gate refused the click; upstream `_gate` already sent its notice.
    GateRefused(GateOutcome),
    /// Tell only the clicker, ephemerally.
    Ephemeral(String),
    /// Stamp the card; `expired` selects the grey colour and the expired label.
    Finalize { label: String, expired: bool },
}

/// Constructor inputs mirroring upstream `ExecApprovalView.__init__`.
#[derive(Debug, Clone, PartialEq)]
pub struct ViewConfig {
    pub session_key: String,
    pub request_id: Option<String>,
    /// Upstream `_read_discord_prompt_timeout()`, resolved by the host.
    pub timeout_secs: u64,
    pub allow_once: bool,
    pub allow_session: bool,
    pub allow_permanent: bool,
    pub smart_denied: bool,
    pub require_admin: bool,
    pub admin_user_ids: Vec<String>,
    pub approval_extra: Value,
}

impl Default for ViewConfig {
    fn default() -> Self {
        Self {
            session_key: String::new(),
            request_id: None,
            timeout_secs: 0,
            allow_once: true,
            allow_session: true,
            allow_permanent: true,
            smart_denied: false,
            require_admin: false,
            admin_user_ids: Vec::new(),
            approval_extra: Value::Null,
        }
    }
}

/// Observable state of one exec-approval card.
#[derive(Debug, Clone, PartialEq)]
pub struct ExecApprovalView {
    pub session_key: String,
    pub request_id: Option<String>,
    pub timeout_secs: u64,
    pub buttons: ButtonLayout,
    pub require_admin: bool,
    pub admin_user_ids: HashSet<String>,
    pub approval_extra: Value,
    /// A settle reason that arrived before the card was sent.
    pub pending_retire: Option<String>,
    pub resolved: bool,
    pub backend_settled: bool,
    pub disabled: bool,
}

/// Upstream `build_exec_approval_view(...)` returns the class; here it returns the one card state
/// that class would hold after `__init__`.
pub fn build_exec_approval_view(config: ViewConfig) -> ExecApprovalView {
    ExecApprovalView {
        session_key: config.session_key,
        request_id: config.request_id,
        timeout_secs: config.timeout_secs,
        buttons: button_layout(
            config.allow_permanent,
            config.allow_session,
            config.smart_denied,
            config.allow_once,
        ),
        require_admin: config.require_admin,
        admin_user_ids: normalized_admin_ids(&config.admin_user_ids),
        approval_extra: config.approval_extra,
        pending_retire: None,
        resolved: false,
        backend_settled: false,
        disabled: false,
    }
}

/// Upstream `_check_auth` after the base check: `require_admin` adds a click gate against this
/// card's own admin ids (never the approval-scope admins in `approval_extra`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AdminCheck {
    pub allowed: bool,
    /// `require_admin` was on with no admins configured — upstream logs a warning and denies all.
    pub misconfigured: bool,
}

pub fn check_admin(
    base_allowed: bool,
    require_admin: bool,
    admin_user_ids: &HashSet<String>,
    interaction: &Interaction,
) -> AdminCheck {
    if !base_allowed {
        return AdminCheck {
            allowed: false,
            misconfigured: false,
        };
    }
    if !require_admin {
        return AdminCheck {
            allowed: true,
            misconfigured: false,
        };
    }
    let uid = interaction.user_id.as_deref().unwrap_or("");
    if !uid.is_empty() && admin_user_ids.contains(uid) {
        return AdminCheck {
            allowed: true,
            misconfigured: false,
        };
    }
    AdminCheck {
        allowed: false,
        misconfigured: admin_user_ids.is_empty(),
    }
}

impl ExecApprovalView {
    /// Upstream `retire(reason, backend_settled=…)`: stop the view, then ignore every later edit
    /// once this request has been settled through its own click.
    pub fn retire(
        &mut self,
        reason: RetireReason,
        backend_settled: bool,
        tr: &dyn Translator,
    ) -> Option<String> {
        self.disabled = true;
        if self.backend_settled {
            return None;
        }
        self.backend_settled = backend_settled;
        self.resolved = true;
        Some(tr.t(reason.footer_key()))
    }

    /// Upstream `on_timeout`: a UI timeout can precede a text answer and must not claim the
    /// backend settled.
    pub fn on_timeout(&mut self, tr: &dyn Translator) -> Option<String> {
        self.retire(RetireReason::Timeout, false, tr)
    }

    /// Upstream `_resolve`: gate, refusal, resolve the request, then stamp or tell the clicker.
    pub fn resolve(
        &mut self,
        interaction: &Interaction,
        choice: ApprovalChoice,
        gate: GateOutcome,
        backend: &dyn ApprovalBackend,
        tr: &dyn Translator,
    ) -> ResolveAction {
        if gate != GateOutcome::Proceed {
            return ResolveAction::GateRefused(gate);
        }
        let actor_id = interaction.user_id.as_deref().unwrap_or("");
        if let Some(requester) = backend.refusal(
            &self.session_key,
            actor_id,
            &self.approval_extra,
            self.request_id.as_deref(),
            choice.as_str(),
        ) {
            return ResolveAction::Ephemeral(tr.refusal_text(&requester));
        }
        self.resolved = true;
        self.backend_settled = true;
        match backend.resolve_card(
            &self.session_key,
            choice.as_str(),
            self.request_id.as_deref(),
            actor_id,
            &self.approval_extra,
        ) {
            Ok(count) if count > 0 => {
                let label = tr.t(choice.label_key());
                ResolveAction::Finalize {
                    label: tr.by_user(&label, &interaction.display_name),
                    expired: false,
                }
            }
            Ok(_) => {
                self.backend_settled = false;
                if self.request_id.is_some() {
                    // Another path owns this request's card; editing here could land last.
                    ResolveAction::Ephemeral(tr.t("platform.discord.approval.no_longer_pending"))
                } else {
                    ResolveAction::Finalize {
                        label: tr.t("platform.discord.approval.expired"),
                        expired: true,
                    }
                }
            }
            Err(_) => {
                // Nothing was recorded; keep the card live for a retry.
                self.resolved = false;
                self.backend_settled = false;
                ResolveAction::Ephemeral(tr.t("platform.discord.approval.click_failed"))
            }
        }
    }

    /// Upstream's `except` around `_finalize_embed` when a click had already resolved the request:
    /// stamp through the card's message instead and let the caller report the edit failure.
    pub fn handle_finalize_failure(&mut self, tr: &dyn Translator) -> Option<String> {
        self.backend_settled = false;
        self.retire(RetireReason::Resolved, true, tr)
    }
}
