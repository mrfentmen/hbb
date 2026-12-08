//! Port of `plugins/platforms/telegram/telegram_vault_code.py` (pinned `a6d60ed`).
//!
//! Telegram has no private form for a browser-vault one-time code, so the gateway posts a
//! ForceReply card and the author's next text in that chat is taken off the inbound path: the
//! bot deletes it, hands the code to `submit`, and never turns it into a message event. In a group
//! only the card's author may answer; an ended card's late reply is still swallowed.
//!
//! The host owns transport and scheduling. [`VaultCodeIo`] is the telegram Bot seam (send a card,
//! confirm a delete, edit a card, post a notice). Upstream schedules one timer per card with
//! `call_later`; here [`send_vault_code_prompt`] returns the card key so the host schedules
//! [`retire_vault_code_reply`] with that key after `timeout_s`. Upstream's logging filter is the
//! pure [`keep_code_update_log`] predicate the host installs on its Telegram DEBUG loggers.
//! Time is supplied as `now` (upstream `time.monotonic()`) by the caller; no clock is read here.

pub const HINT_LIMIT: usize = 300;
pub const PLACEHOLDER_LIMIT: usize = 64;
pub const RETIRED_MAX: usize = 512;

/// Upstream `(chat_id, card message_id)` key. Its chat is the one the sent message reports, not
/// necessarily the chat the prompt was requested for.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CardKey {
    pub chat_id: String,
    pub message_id: String,
}

pub type SubmitFn = Box<dyn FnMut(String) -> bool>;

/// Upstream `_CodeReply`. `submit` is taken once when the reply is consumed; `None` is the
/// synthetic ended-card reply, whose upstream submit always returned False.
pub struct CodeReply {
    pub user_id: String,
    pub chat_id: String,
    pub prompt_message_id: String,
    pub prompt_text: String,
    pub expires_at: f64,
    submit: Option<SubmitFn>,
}

pub struct LiveCard {
    pub key: CardKey,
    pub reply: CodeReply,
}

/// Upstream `_vault_code_reply_state` plus `_DropPendingCodeUpdates.pending`. `replies` keeps
/// insertion order so the newest matching card wins; `retired` keeps retirement order.
#[derive(Default)]
pub struct VaultCodeState {
    pub replies: Vec<LiveCard>,
    pub retired: Vec<(CardKey, String)>,
    pub pending_log: usize,
}

/// Locale strings the host resolves through `t()`. Defaults are upstream `locales/en.yaml`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Texts {
    /// `platform.shared.vault_code.title`
    pub title: String,
    /// `platform.telegram.vault_code.body`
    pub body: String,
    /// `platform.shared.vault_code.input_label`
    pub input_label: String,
    /// `platform.shared.vault_code.submitted_footer`
    pub submitted_footer: String,
    /// `platform.shared.vault_code.ended`
    pub ended: String,
    /// `platform.telegram.vault_code.delete_failed`
    pub delete_failed: String,
}

impl Default for Texts {
    fn default() -> Self {
        Self::english()
    }
}

impl Texts {
    pub fn english() -> Self {
        Self {
            title: "🔐 Verification code for {site}".into(),
            body: "Reply to this message with the code. Hermes deletes your reply right away \
                   and enters the code into the page; the model never sees it."
                .into(),
            input_label: "One-time code".into(),
            submitted_footer: "✓ Code submitted".into(),
            ended: "This code request has ended; nothing was entered.".into(),
            delete_failed: "Couldn't delete your reply here. Please delete it yourself.".into(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PromptError {
    /// Upstream `int(user_id)` raises for a group mention with a non-numeric id.
    InvalidUserId,
}

/// Upstream `ForceReply(selective=True, input_field_placeholder=…)` plus HTML text. Parse mode is
/// always HTML; the reply field is always selective.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PromptRequest {
    pub chat_id: String,
    pub thread_id: Option<String>,
    pub text: String,
    pub input_field_placeholder: String,
}

/// Upstream `SendResult` fields this card path reads: success and the sent message ids. A missing
/// message id means upstream's `remember` never ran, so no card is registered.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PromptSend {
    pub success: bool,
    pub message_id: Option<String>,
    pub chat_id: Option<String>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SendResult {
    pub success: bool,
    pub message_id: Option<String>,
    pub error: Option<String>,
    /// Registered card; the host schedules its `timeout_s` timer with this key.
    pub card: Option<CardKey>,
}

/// Observable subset of an inbound Telegram text message.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct InboundMessage {
    pub message_id: String,
    pub chat_id: String,
    pub chat_type: String,
    pub user_id: String,
    pub text: String,
    pub reply_to_message_id: Option<String>,
}

/// Upstream transport calls. Edit/notice errors are cosmetic and are swallowed by this module,
/// matching the two `except Exception` branches upstream; the host may log them at debug level.
pub trait VaultCodeIo {
    fn send_prompt(&mut self, request: &PromptRequest) -> PromptSend;
    fn accept_update(&mut self);
    fn delete_message_confirmed(&mut self, chat_id: &str, message_id: &str) -> bool;
    fn edit_card(&mut self, chat_id: i64, message_id: i64, text: &str) -> Result<(), String>;
    fn send_notice(
        &mut self,
        chat_id: i64,
        text: &str,
        reply_to_message_id: i64,
    ) -> Result<(), String>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Submitted,
    Ended,
}

enum Notice {
    DeleteFailed,
    Ended,
}

/// Upstream `html.escape` with `quote=True`.
fn html_escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#x27;")
}

fn truncate_chars(text: &str, limit: usize) -> String {
    text.chars().take(limit).collect()
}

fn format_site(template: &str, site: &str) -> String {
    template.replace("{site}", site)
}

/// Upstream prompt text: escaped title/body/hint, with a silent author mention in groups.
pub fn build_prompt_text(
    texts: &Texts,
    chat_id: &str,
    site: &str,
    hint: &str,
    user_id: &str,
) -> Result<String, PromptError> {
    let title = format_site(&texts.title, site);
    let body = format_site(&texts.body, site);
    let mut text = format!("<b>{}</b>\n{}", html_escape(&title), html_escape(&body));
    if !hint.is_empty() {
        text.push('\n');
        text.push_str(&html_escape(&truncate_chars(hint, HINT_LIMIT)));
    }
    if chat_id.starts_with('-') {
        let id = user_id
            .parse::<i64>()
            .map_err(|_| PromptError::InvalidUserId)?;
        text = format!("<a href=\"tg://user?id={id}\">\u{2063}</a>{text}");
    }
    Ok(text)
}

/// Upstream `send_vault_code_prompt`: post the card and, on confirmed success with a message id,
/// register a live card whose deadline is `now + timeout_s`.
#[allow(clippy::too_many_arguments)]
pub fn send_vault_code_prompt(
    state: &mut VaultCodeState,
    texts: &Texts,
    chat_id: &str,
    site: &str,
    hint: &str,
    user_id: &str,
    submit: SubmitFn,
    timeout_s: f64,
    now: f64,
    thread_id: Option<String>,
    io: &mut impl VaultCodeIo,
) -> SendResult {
    let text = match build_prompt_text(texts, chat_id, site, hint, user_id) {
        Ok(text) => text,
        Err(error) => {
            return SendResult {
                success: false,
                message_id: None,
                error: Some(format!("{error:?}")),
                card: None,
            }
        }
    };
    let request = PromptRequest {
        chat_id: chat_id.to_string(),
        thread_id,
        text: text.clone(),
        input_field_placeholder: truncate_chars(&texts.input_label, PLACEHOLDER_LIMIT),
    };
    let sent = io.send_prompt(&request);
    let mut result = SendResult {
        success: sent.success,
        message_id: sent.message_id.clone(),
        error: sent.error,
        card: None,
    };
    if !result.success {
        return result;
    }
    let Some(message_id) = sent.message_id else {
        return result;
    };
    let card_chat = sent.chat_id.unwrap_or_else(|| chat_id.to_string());
    let key = CardKey {
        chat_id: card_chat.clone(),
        message_id: message_id.clone(),
    };
    state.replies.push(LiveCard {
        key: key.clone(),
        reply: CodeReply {
            user_id: user_id.to_string(),
            chat_id: card_chat,
            prompt_message_id: message_id,
            prompt_text: text,
            expires_at: now + timeout_s,
            submit: Some(submit),
        },
    });
    state.pending_log += 1;
    result.card = Some(key);
    result
}

/// Upstream `_pop_vault_code_reply`: end the live card, move it to the bounded retired set (a
/// late reply must still be swallowed), and drop the pending DEBUG-log guard for that card.
fn pop_reply(state: &mut VaultCodeState, key: &CardKey) -> Option<CodeReply> {
    let index = state.replies.iter().position(|card| &card.key == key)?;
    let card = state.replies.remove(index);
    state.pending_log = state.pending_log.saturating_sub(1);
    if let Some(existing) = state.retired.iter_mut().find(|(k, _)| k == key) {
        existing.1 = card.reply.user_id.clone();
    } else {
        state.retired.push((key.clone(), card.reply.user_id.clone()));
        while state.retired.len() > RETIRED_MAX {
            state.retired.remove(0);
        }
    }
    Some(card.reply)
}

/// Upstream `time.monotonic()` timer callback: retire only this card, whatever newer cards exist.
pub fn retire_vault_code_reply(
    state: &mut VaultCodeState,
    texts: &Texts,
    key: &CardKey,
    outcome: Outcome,
    io: &mut impl VaultCodeIo,
) {
    if let Some(reply) = pop_reply(state, key) {
        mark_vault_code_card(&reply, texts, outcome, io);
    }
}

fn mark_vault_code_card(
    reply: &CodeReply,
    texts: &Texts,
    outcome: Outcome,
    io: &mut impl VaultCodeIo,
) {
    let notice = match outcome {
        Outcome::Submitted => &texts.submitted_footer,
        Outcome::Ended => &texts.ended,
    };
    let text = format!("{}\n\n{}", reply.prompt_text, notice);
    let (Ok(chat_id), Ok(message_id)) = (
        reply.chat_id.parse::<i64>(),
        reply.prompt_message_id.parse::<i64>(),
    ) else {
        return;
    };
    let _ = io.edit_card(chat_id, message_id, &text);
}

fn vault_code_notice(
    texts: &Texts,
    chat_id: &str,
    prompt_message_id: &str,
    notice: Notice,
    io: &mut impl VaultCodeIo,
) {
    let text = match notice {
        Notice::DeleteFailed => &texts.delete_failed,
        Notice::Ended => &texts.ended,
    };
    let (Ok(chat), Ok(reply_to)) = (
        chat_id.parse::<i64>(),
        prompt_message_id.parse::<i64>(),
    ) else {
        return;
    };
    let _ = io.send_notice(chat, text, reply_to);
}

/// Upstream `_match_vault_code_card`: `(live card key, is an author's reply to an ended card)`.
/// Only the card's author can answer it. In private chat their text answers their newest live
/// card even when it replies to some other message; in a group it must reply to their card.
pub fn match_vault_code_card(
    state: &VaultCodeState,
    msg: &InboundMessage,
    now: f64,
) -> (Option<CardKey>, bool) {
    if let Some(replied_to) = msg.reply_to_message_id.as_deref() {
        let key = CardKey {
            chat_id: msg.chat_id.clone(),
            message_id: replied_to.to_string(),
        };
        if let Some(card) = state
            .replies
            .iter()
            .find(|card| card.key == key && card.reply.user_id == msg.user_id)
        {
            let expired = now >= card.reply.expires_at;
            return ((!expired).then_some(key), expired);
        }
        if state
            .retired
            .iter()
            .any(|(k, user)| k == &key && user == &msg.user_id)
        {
            return (None, true);
        }
    }
    if msg.chat_type != "private" {
        return (None, false);
    }
    let newest = state
        .replies
        .iter()
        .rev()
        .find(|card| {
            card.key.chat_id == msg.chat_id
                && card.reply.user_id == msg.user_id
                && now < card.reply.expires_at
        })
        .map(|card| card.key.clone());
    (newest, false)
}

/// Upstream `consume_vault_code_reply`: true when `msg` answered a card (live or ended), so the
/// caller keeps it off the inbound path. Delete is confirmed first: a queued flood-wait delete
/// must not read as done, or the author never gets the "delete it yourself" warning.
pub fn consume_vault_code_reply(
    state: &mut VaultCodeState,
    texts: &Texts,
    msg: &InboundMessage,
    now: f64,
    io: &mut impl VaultCodeIo,
) -> bool {
    let (key, to_ended_card) = match_vault_code_card(state, msg, now);
    let mut reply = key.as_ref().and_then(|key| pop_reply(state, key));
    if reply.is_none() && !to_ended_card {
        return false;
    }
    io.accept_update();
    let code = msg.text.trim();
    let deleted = io.delete_message_confirmed(&msg.chat_id, &msg.message_id);
    let submit = reply.as_mut().and_then(|card| card.submit.take());
    let accepted = submit.is_some_and(|mut submit| !code.is_empty() && submit(code.to_string()));
    if let Some(card) = reply.as_ref() {
        let outcome = if accepted {
            Outcome::Submitted
        } else {
            Outcome::Ended
        };
        mark_vault_code_card(card, texts, outcome, io);
    }
    let notice_chat = reply
        .as_ref()
        .map(|card| card.chat_id.as_str())
        .unwrap_or(msg.chat_id.as_str());
    let notice_message_id = reply
        .as_ref()
        .map(|card| card.prompt_message_id.as_str())
        .or(msg.reply_to_message_id.as_deref())
        .unwrap_or("");
    if !deleted {
        vault_code_notice(
            texts,
            notice_chat,
            notice_message_id,
            Notice::DeleteFailed,
            io,
        );
    }
    if !accepted {
        vault_code_notice(texts, notice_chat, notice_message_id, Notice::Ended, io);
    }
    true
}

/// Upstream `_DropPendingCodeUpdates.filter`: false drops a DEBUG record from `telegram.Bot`,
/// `telegram.ext.ExtBot` or `telegram.ext.Updater` while a card is pending, so the code in a
/// polled `getUpdates` result or webhook body never reaches agent.log.
pub fn keep_code_update_log(pending: usize, text: &str) -> bool {
    if pending == 0 {
        return true;
    }
    !text.contains("getUpdates") && !text.contains("Webhook received data")
}
