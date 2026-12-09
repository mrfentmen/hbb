//! Slack platform package entry (P4).
//!
//! PARITY: `plugins/platforms/slack/__init__.py` @ 5d59366 (whole module):
//! `from .adapter import register` + `__all__ = ["register"]`. Values below
//! are independent literals from `plugins/platforms/slack/adapter.py`
//! `register()` (lines 6632+): name, label, required env, install hint.
//! The adapter body (`SlackAdapter`, check/setup/standalone fns) is a
//! separate missing row; `register` here records the entry contract only.

use crate::{PlatformRegistration, PluginCtx};

/// Upstream `register_platform(name="slack", …)`.
pub const PLATFORM_NAME: &str = "slack";

// PARITY: `register(ctx)` entry point (upstream `adapter.py:6632`).
/// Package entry point — registers Slack with the plugin system.
pub fn register(ctx: &dyn PluginCtx) {
    ctx.register_platform(PlatformRegistration {
        name: PLATFORM_NAME.to_string(),
        label: "Slack".to_string(),
        required_env: vec!["SLACK_BOT_TOKEN".to_string(), "SLACK_APP_TOKEN".to_string()],
        install_hint: "Run `hermes setup` to install Slack support.".to_string(),
    });
}

// PARITY: `plugins/platforms/slack/adapter_vault_code.py` @ a6d60ed (179 LOC).
// The one-time-code card carries an opaque token, never the code or the session key. Only the
// turn's author, in the workspace the card was posted to, may open the modal, and the submitted
// code goes straight to the caller's `submit` callback — never to a posted message or a log.
// Divergences: i18n, Block Kit sending, interaction acks and timers belong to the host adapter;
// this module ports the card state, the exact block/view shapes, and every authorization and
// expiry decision as typed data. There is no logging here; `keep_log_record` is the SDK log
// filter's decision, so the host can apply it without this module ever seeing a code.
pub mod adapter_vault_code {
    use serde_json::{json, Value};
    use std::collections::HashMap;
    use std::fmt;
    use std::sync::Arc;

    pub const OPEN_ACTION: &str = "hermes_vault_code_open";
    pub const VIEW_CALLBACK: &str = "hermes_vault_code_submit";
    pub const BLOCK_ID: &str = "hermes_vault_code_block";
    pub const INPUT_ACTION: &str = "hermes_vault_code_value";
    pub const HINT_LIMIT: usize = 300;
    pub const MODAL_TITLE_LIMIT: usize = 24;
    pub const REQUESTS_MAX: usize = 200;
    pub const KEY_ENDED: &str = "platform.shared.vault_code.ended";
    pub const KEY_NOT_AUTHOR: &str = "platform.shared.vault_code.not_author";
    pub const KEY_SUBMITTED: &str = "platform.shared.vault_code.submitted_footer";

    const CARD_TEXT_LIMIT: usize = 3000;
    const BUTTON_LABEL_LIMIT: usize = 75;
    const MODAL_LABEL_LIMIT: usize = 2000;
    const INPUT_MAX_LENGTH: usize = 32;

    /// Slack Socket Mode logs every raw frame at DEBUG. A submit frame would put the code in
    /// agent.log, so the filter keeps every record that does not carry the submit callback id.
    pub fn keep_log_record(message: &str) -> bool {
        !message.contains(VIEW_CALLBACK)
    }

    pub fn mrkdwn_escape(text: &str) -> String {
        text.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
    }

    fn truncate(text: &str, limit: usize) -> String {
        text.chars().take(limit).collect()
    }

    /// `*escaped title*\nbody`, with a 300-character hint and a 3000-character cap. The caller
    /// translates and escapes the title and body; the hint is escaped here exactly once.
    pub fn prompt_card_text(title: &str, body: &str, hint: &str) -> String {
        let mut combined = body.to_string();
        if !hint.is_empty() {
            combined.push('\n');
            combined.push_str(&mrkdwn_escape(&truncate(hint, HINT_LIMIT)));
        }
        truncate(&format!("*{title}*\n{combined}"), CARD_TEXT_LIMIT)
    }

    fn button(label: &str, action_id: &str, value: &str, style: &str) -> Value {
        let mut button = json!({
            "type": "button",
            "text": {"type": "plain_text", "text": label},
        });
        if !style.is_empty() {
            button["style"] = json!(style);
        }
        button["action_id"] = json!(action_id);
        button["value"] = json!(value);
        button
    }

    /// The posted card: a section with the formatted text and one primary button whose value is
    /// the opaque token, not the code or the session key.
    pub fn prompt_blocks(text: &str, button_label: &str, token: &str) -> Vec<Value> {
        vec![
            json!({"type": "section", "text": {"type": "mrkdwn", "text": text}}),
            json!({
                "type": "actions",
                "elements": [button(
                    &truncate(button_label, BUTTON_LABEL_LIMIT),
                    OPEN_ACTION,
                    token,
                    "primary",
                )],
            }),
        ]
    }

    pub type SubmitFn = Arc<dyn Fn(&str) -> bool + Send + Sync>;

    /// Card state. `submit` is the waiting turn's callback; no code is ever stored in the card.
    pub struct VaultCodeCard {
        pub submit: SubmitFn,
        pub user_id: String,
        pub team_id: String,
        pub site: String,
        pub channel_id: String,
        pub message_ts: String,
        pub text: String,
        pub expires_at: f64,
    }

    impl fmt::Debug for VaultCodeCard {
        fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
            formatter
                .debug_struct("VaultCodeCard")
                .field("user_id", &self.user_id)
                .field("team_id", &self.team_id)
                .field("site", &self.site)
                .field("channel_id", &self.channel_id)
                .field("message_ts", &self.message_ts)
                .field("expires_at", &self.expires_at)
                .finish_non_exhaustive()
        }
    }

    /// `_CodeCard` construction: monotonic expiry, no channel or message id until the send lands.
    pub fn new_card(
        submit: SubmitFn,
        user_id: &str,
        team_id: Option<&str>,
        site: &str,
        text: String,
        now: f64,
        timeout_s: f64,
    ) -> VaultCodeCard {
        VaultCodeCard {
            submit,
            user_id: user_id.to_string(),
            team_id: team_id.unwrap_or("").to_string(),
            site: site.to_string(),
            channel_id: String::new(),
            message_ts: String::new(),
            text,
            expires_at: now + timeout_s,
        }
    }

    /// The bounded token-to-card store, keyed in insertion order for oldest-first trimming.
    #[derive(Default)]
    pub struct VaultCodeRequests {
        cards: HashMap<String, VaultCodeCard>,
        order: Vec<String>,
    }

    impl VaultCodeRequests {
        pub fn insert(&mut self, token: String, card: VaultCodeCard) {
            if !self.cards.contains_key(&token) {
                self.order.push(token.clone());
            }
            self.cards.insert(token, card);
        }

        pub fn trim(&mut self, max: usize) {
            while self.order.len() > max {
                let oldest = self.order.remove(0);
                self.cards.remove(&oldest);
            }
        }

        pub fn live(&self, token: &str, now: f64) -> Option<&VaultCodeCard> {
            self.cards
                .get(token)
                .filter(|card| now < card.expires_at)
        }

        pub fn remove(&mut self, token: &str) -> Option<VaultCodeCard> {
            let card = self.cards.remove(token);
            if card.is_some() {
                self.order.retain(|key| key != token);
            }
            card
        }

        pub fn len(&self) -> usize {
            self.cards.len()
        }

        pub fn is_empty(&self) -> bool {
            self.cards.is_empty()
        }
    }

    /// What the interactive send returned. The card is indexed only when a message id exists.
    pub struct PromptReceipt<'a> {
        pub success: bool,
        pub message_id: Option<&'a str>,
        pub channel: Option<&'a str>,
        pub chat_id: &'a str,
    }

    /// Index a delivered card under its token, then bound the store. Returns false when nothing
    /// was posted — the caller must not hand the token to anyone.
    pub fn record_sent_prompt(
        cards: &mut VaultCodeRequests,
        token: &str,
        mut card: VaultCodeCard,
        receipt: &PromptReceipt<'_>,
    ) -> bool {
        if !receipt.success {
            return false;
        }
        let Some(message_id) = receipt.message_id else {
            return false;
        };
        card.channel_id = receipt.channel.unwrap_or(receipt.chat_id).to_string();
        card.message_ts = message_id.to_string();
        cards.insert(token.to_string(), card);
        cards.trim(REQUESTS_MAX);
        true
    }

    pub fn author_matches(card: &VaultCodeCard, user_id: &str, team_id: &str) -> bool {
        user_id == card.user_id
            && (card.team_id.is_empty() || team_id.is_empty() || team_id == card.team_id)
    }

    fn modal_view(
        token: &str,
        title: &str,
        submit: &str,
        label: &str,
    ) -> Value {
        json!({
            "type": "modal",
            "callback_id": VIEW_CALLBACK,
            "private_metadata": token,
            "title": {"type": "plain_text", "text": truncate(title, MODAL_TITLE_LIMIT)},
            "submit": {"type": "plain_text", "text": truncate(submit, MODAL_TITLE_LIMIT)},
            "blocks": [{
                "type": "input",
                "block_id": BLOCK_ID,
                "label": {"type": "plain_text", "text": truncate(label, MODAL_LABEL_LIMIT)},
                "element": {
                    "type": "plain_text_input",
                    "action_id": INPUT_ACTION,
                    "max_length": INPUT_MAX_LENGTH,
                },
            }],
        })
    }

    /// The button click's observable fields, from `_begin_interaction`'s tuple.
    pub struct Interaction<'a> {
        pub team_id: &'a str,
        pub token: &'a str,
        pub channel_id: &'a str,
        pub user_id: &'a str,
        pub trigger_id: &'a str,
        pub now: f64,
    }

    pub struct ModalTexts<'a> {
        pub title: &'a str,
        pub submit: &'a str,
        pub label: &'a str,
    }

    pub enum OpenDecision {
        Drop,
        Ephemeral(&'static str),
        Modal { view: Value, trigger_id: String },
    }

    /// A private modal for the card's author; anyone else gets a private refusal, and a card
    /// that ended gets the ended notice. A failure to open is left to the host to retry.
    pub fn open_decision(
        cards: &VaultCodeRequests,
        started: Option<Interaction<'_>>,
        texts: ModalTexts<'_>,
    ) -> OpenDecision {
        let Some(started) = started else {
            return OpenDecision::Drop;
        };
        let Some(card) = cards.live(started.token, started.now) else {
            return OpenDecision::Ephemeral(KEY_ENDED);
        };
        if !author_matches(card, started.user_id, started.team_id) {
            return OpenDecision::Ephemeral(KEY_NOT_AUTHOR);
        }
        OpenDecision::Modal {
            view: modal_view(
                started.token,
                texts.title,
                texts.submit,
                texts.label,
            ),
            trigger_id: started.trigger_id.to_string(),
        }
    }

    pub fn extract_token(view: &Value) -> String {
        view.get("private_metadata")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string()
    }

    pub fn extract_code(view: &Value) -> String {
        view.get("state")
            .and_then(|state| state.get("values"))
            .and_then(|values| values.get(BLOCK_ID))
            .and_then(|block| block.get(INPUT_ACTION))
            .and_then(|input| input.get("value"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string()
    }

    pub enum SubmitOutcome {
        Rejected(&'static str),
        Refused,
        Accepted,
    }

    /// Hand a submitted value to the waiting turn. An expired card or a different author is
    /// rejected; an empty value or a false callback is refused and retires the card.
    pub fn submit_outcome(
        cards: &VaultCodeRequests,
        token: &str,
        user_id: &str,
        team_id: &str,
        code: &str,
        now: f64,
    ) -> SubmitOutcome {
        let Some(card) = cards.live(token, now) else {
            return SubmitOutcome::Rejected(KEY_ENDED);
        };
        if !author_matches(card, user_id, team_id) {
            return SubmitOutcome::Rejected(KEY_NOT_AUTHOR);
        }
        let code = code.trim();
        if code.is_empty() || !(card.submit)(code) {
            return SubmitOutcome::Refused;
        }
        SubmitOutcome::Accepted
    }

    /// Footer the host puts on the finalized card once the request has ended or been answered.
    pub fn retire_notice(ended: bool) -> &'static str {
        if ended {
            KEY_ENDED
        } else {
            KEY_SUBMITTED
        }
    }
}
