//! Behavior contract for `plugins/platforms/telegram/telegram_vault_code.py` @ a6d60ed.
//!
//! Upstream scenarios come from `tests/gateway/test_telegram_vault_code_reply.py`: the author's
//! code reply is deleted and submitted (never a turn); another member's group message is ignored;
//! a late reply to an ended card is still swallowed; each card keeps its own timer; and in private
//! chat the author's reply answers their newest live card whatever it points at.
//! Transport and scheduling are test doubles behind [`VaultCodeIo`]; no network or project code.
//! Executable checks are deferred to CI (agent execution disabled per RULES §0.1).

use hermes_platforms::telegram_vault_code::{
    build_prompt_text, consume_vault_code_reply, keep_code_update_log, match_vault_code_card,
    retire_vault_code_reply, send_vault_code_prompt, CardKey, InboundMessage, Outcome,
    PromptRequest, PromptSend, SendResult, SubmitFn, Texts, VaultCodeIo, VaultCodeState,
    HINT_LIMIT, PLACEHOLDER_LIMIT, RETIRED_MAX,
};
use std::cell::RefCell;
use std::rc::Rc;

const AUTHOR: &str = "111";
const OTHER: &str = "222";
const CHAT: &str = "111";
const CODE: &str = "954145";

#[derive(Default)]
struct RecordingIo {
    prompts: Vec<PromptRequest>,
    accepted: usize,
    deletes: Vec<(String, String)>,
    edits: Vec<(i64, i64, String)>,
    notices: Vec<(i64, String, i64)>,
    delete_ok: bool,
    edit_ok: bool,
    notice_ok: bool,
    next_message_id: u64,
    sent_chat: Option<String>,
    prompt_ok: bool,
}

impl VaultCodeIo for RecordingIo {
    fn send_prompt(&mut self, request: &PromptRequest) -> PromptSend {
        self.prompts.push(request.clone());
        let message_id = self.next_message_id.to_string();
        self.next_message_id += 1;
        PromptSend {
            success: self.prompt_ok,
            message_id: self.prompt_ok.then_some(message_id),
            chat_id: self.sent_chat.clone(),
            error: None,
        }
    }

    fn accept_update(&mut self) {
        self.accepted += 1;
    }

    fn delete_message_confirmed(&mut self, chat_id: &str, message_id: &str) -> bool {
        self.deletes
            .push((chat_id.to_string(), message_id.to_string()));
        self.delete_ok
    }

    fn edit_card(&mut self, chat_id: i64, message_id: i64, text: &str) -> Result<(), String> {
        self.edits.push((chat_id, message_id, text.to_string()));
        if self.edit_ok {
            Ok(())
        } else {
            Err("card edit refused".into())
        }
    }

    fn send_notice(
        &mut self,
        chat_id: i64,
        text: &str,
        reply_to_message_id: i64,
    ) -> Result<(), String> {
        self.notices
            .push((chat_id, text.to_string(), reply_to_message_id));
        if self.notice_ok {
            Ok(())
        } else {
            Err("notice refused".into())
        }
    }
}

fn io() -> RecordingIo {
    RecordingIo {
        delete_ok: true,
        edit_ok: true,
        notice_ok: true,
        next_message_id: 700,
        prompt_ok: true,
        ..RecordingIo::default()
    }
}

fn codes() -> (Rc<RefCell<Vec<String>>>, SubmitFn) {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let shared = Rc::clone(&seen);
    (
        seen,
        Box::new(move |code: String| {
            shared.borrow_mut().push(code);
            true
        }),
    )
}

fn send_card(
    state: &mut VaultCodeState,
    texts: &Texts,
    io: &mut RecordingIo,
    site: &str,
    timeout_s: f64,
    now: f64,
    user: &str,
    submit: SubmitFn,
) -> SendResult {
    send_vault_code_prompt(
        state, texts, CHAT, site, "", user, submit, timeout_s, now, None, io,
    )
}

fn message(text: &str, user: &str, chat_type: &str, reply_to: Option<&str>, id: &str) -> InboundMessage {
    InboundMessage {
        message_id: id.into(),
        chat_id: CHAT.into(),
        chat_type: chat_type.into(),
        user_id: user.into(),
        text: text.into(),
        reply_to_message_id: reply_to.map(str::to_string),
    }
}

#[test]
fn author_reply_is_deleted_submitted_and_never_a_turn() {
    let texts = Texts::english();
    let (seen, submit) = codes();
    let mut state = VaultCodeState::default();
    let mut transport = io();

    let sent = send_card(
        &mut state,
        &texts,
        &mut transport,
        "login.example.com",
        30.0,
        0.0,
        AUTHOR,
        submit,
    );
    assert_eq!(
        sent.card,
        Some(CardKey {
            chat_id: CHAT.into(),
            message_id: "700".into()
        })
    );
    assert_eq!(transport.prompts[0].text.matches("login.example.com").count(), 1);
    assert!(!transport.prompts[0].text.contains(CODE));
    assert!(!keep_code_update_log(
        state.pending_log,
        "getUpdates returned the code"
    ));
    assert!(!keep_code_update_log(
        state.pending_log,
        "Webhook received data with the code"
    ));

    let msg = message(CODE, AUTHOR, "private", Some("700"), "900");
    let reply_text = format!(" {CODE} ");
    let msg = InboundMessage {
        text: reply_text,
        ..msg
    };
    assert!(consume_vault_code_reply(
        &mut state,
        &texts,
        &msg,
        1.0,
        &mut transport
    ));

    assert_eq!(*seen.borrow(), vec![CODE.to_string()]);
    assert_eq!(transport.deletes, vec![(CHAT.into(), "900".into())]);
    assert_eq!(transport.accepted, 1);
    assert_eq!(transport.edits.len(), 1);
    assert_eq!(transport.edits[0].0, 111);
    assert_eq!(transport.edits[0].1, 700);
    assert!(transport.edits[0]
        .2
        .contains(texts.submitted_footer.as_str()));
    assert!(transport.notices.is_empty());
    assert!(state.replies.is_empty());
    assert_eq!(state.retired.len(), 1);
    assert!(keep_code_update_log(state.pending_log, "getUpdates finished"));
    for (_, _, text) in &transport.edits {
        assert!(!text.contains(CODE), "the code must not enter the card text");
    }
}

#[test]
fn another_member_or_an_unrelated_group_message_is_not_the_code() {
    let texts = Texts::english();
    let (seen, submit) = codes();
    let mut state = VaultCodeState::default();
    let mut transport = io();
    send_card(
        &mut state,
        &texts,
        &mut transport,
        "a.example",
        30.0,
        0.0,
        AUTHOR,
        submit,
    );

    let other = message("000000", OTHER, "group", Some("700"), "901");
    assert!(!consume_vault_code_reply(
        &mut state,
        &texts,
        &other,
        1.0,
        &mut transport
    ));
    let unrelated = message("hello", AUTHOR, "group", None, "902");
    assert!(!consume_vault_code_reply(
        &mut state,
        &texts,
        &unrelated,
        1.0,
        &mut transport
    ));

    assert!(seen.borrow().is_empty());
    assert!(transport.deletes.is_empty());
    assert_eq!(transport.accepted, 0);
    assert_eq!(state.replies.len(), 1);
    assert!(state.retired.is_empty());
}

#[test]
fn a_late_reply_to_an_ended_card_is_still_deleted_and_never_a_turn() {
    let texts = Texts::english();
    let (seen, submit) = codes();
    let mut state = VaultCodeState::default();
    let mut transport = io();
    let sent = send_card(
        &mut state,
        &texts,
        &mut transport,
        "a.example",
        1.0,
        0.0,
        AUTHOR,
        submit,
    );

    retire_vault_code_reply(
        &mut state,
        &texts,
        &sent.card.unwrap(),
        Outcome::Ended,
        &mut transport,
    );
    assert!(state.replies.is_empty());

    let late = message(CODE, AUTHOR, "group", Some("700"), "900");
    assert!(consume_vault_code_reply(
        &mut state,
        &texts,
        &late,
        5.0,
        &mut transport
    ));

    assert!(seen.borrow().is_empty());
    assert_eq!(transport.deletes, vec![(CHAT.into(), "900".into())]);
    assert_eq!(transport.accepted, 1);
    assert_eq!(
        transport.notices,
        vec![(111, texts.ended.clone(), 700)],
        "an ended-card reply warns the author but submits nothing"
    );
}

#[test]
fn each_card_has_its_own_timer_and_an_old_timer_never_ends_a_newer_card() {
    let texts = Texts::english();
    let (first_seen, first) = codes();
    let (second_seen, second) = codes();
    let mut state = VaultCodeState::default();
    let mut transport = io();

    let first_card = send_card(
        &mut state,
        &texts,
        &mut transport,
        "a.example",
        0.2,
        0.0,
        AUTHOR,
        first,
    );
    let second_card = send_card(
        &mut state,
        &texts,
        &mut transport,
        "b.example",
        30.0,
        0.0,
        AUTHOR,
        second,
    );
    assert!(transport.prompts[1].text.contains("b.example"));

    retire_vault_code_reply(
        &mut state,
        &texts,
        &first_card.card.unwrap(),
        Outcome::Ended,
        &mut transport,
    );
    assert_eq!(state.replies.len(), 1);
    assert_eq!(state.replies[0].key, second_card.card.unwrap());

    let reply = message(CODE, AUTHOR, "private", Some("701"), "900");
    assert!(consume_vault_code_reply(
        &mut state,
        &texts,
        &reply,
        0.3,
        &mut transport
    ));
    assert!(first_seen.borrow().is_empty());
    assert_eq!(*second_seen.borrow(), vec![CODE.to_string()]);
}

#[test]
fn only_the_card_author_is_captured_whatever_their_reply_points_at() {
    let texts = Texts::english();
    let (seen, submit) = codes();
    let mut state = VaultCodeState::default();
    let mut transport = io();
    send_card(
        &mut state,
        &texts,
        &mut transport,
        "a.example",
        30.0,
        0.0,
        AUTHOR,
        submit,
    );

    // Private chat: the author's code answering an unrelated message still hits the live card.
    let own = message(CODE, AUTHOR, "private", Some("555"), "900");
    assert!(consume_vault_code_reply(
        &mut state,
        &texts,
        &own,
        1.0,
        &mut transport
    ));
    assert_eq!(*seen.borrow(), vec![CODE.to_string()]);

    // The card ended now; another member's reply to it is ordinary chat, never deleted.
    let other = message("what is this?", OTHER, "group", Some("700"), "902");
    assert!(!consume_vault_code_reply(
        &mut state,
        &texts,
        &other,
        1.0,
        &mut transport
    ));
    assert_eq!(transport.deletes.len(), 1);
}

#[test]
fn prompt_escapes_html_and_honours_hint_placeholder_and_group_mention_caps() {
    let texts = Texts {
        input_label: "x".repeat(PLACEHOLDER_LIMIT + 10),
        ..Texts::english()
    };
    let hint = "h".repeat(HINT_LIMIT + 100);
    let text = build_prompt_text(&texts, "-100123", "a&<b>\"'", &hint, "111").unwrap();

    assert!(text.starts_with("<a href=\"tg://user?id=111\">\u{2063}</a><b>"));
    assert!(text.contains("🔐 Verification code for a&amp;&lt;b&gt;&quot;&#x27;"));
    assert!(text.contains("Reply to this message with the code."));
    let shown_hint = "h".repeat(HINT_LIMIT);
    assert_eq!(text.lines().last(), Some(shown_hint.as_str()));
    assert!(
        !build_prompt_text(&texts, CHAT, "a.example", "hint", "111")
            .unwrap()
            .contains("tg://user"),
        "a private chat has no author mention"
    );
    assert!(build_prompt_text(&texts, "-100123", "a.example", "", "not-a-number").is_err());

    let mut state = VaultCodeState::default();
    let mut transport = io();
    let (_, submit) = codes();
    send_card(
        &mut state,
        &texts,
        &mut transport,
        "a.example",
        30.0,
        0.0,
        AUTHOR,
        submit,
    );
    assert_eq!(
        transport.prompts[0]
            .input_field_placeholder
            .chars()
            .count(),
        PLACEHOLDER_LIMIT
    );
}

#[test]
fn log_filter_is_only_armed_while_a_card_is_pending() {
    let texts = Texts::english();
    let mut state = VaultCodeState::default();
    let mut transport = io();
    let (_, submit) = codes();

    assert!(keep_code_update_log(state.pending_log, "getUpdates"));
    let sent = send_card(
        &mut state,
        &texts,
        &mut transport,
        "a.example",
        30.0,
        0.0,
        AUTHOR,
        submit,
    );
    assert!(!keep_code_update_log(state.pending_log, "getUpdates"));
    retire_vault_code_reply(
        &mut state,
        &texts,
        &sent.card.unwrap(),
        Outcome::Ended,
        &mut transport,
    );
    assert_eq!(state.pending_log, 0);
    assert!(keep_code_update_log(state.pending_log, "getUpdates"));
}

#[test]
fn an_expired_card_reply_is_swallowed_and_a_failed_delete_warns_the_author() {
    let texts = Texts::english();
    let (seen, submit) = codes();
    let mut state = VaultCodeState::default();
    let mut transport = io();
    transport.delete_ok = false;
    transport.edit_ok = false;
    transport.notice_ok = false;
    let sent = send_card(
        &mut state,
        &texts,
        &mut transport,
        "a.example",
        1.0,
        0.0,
        AUTHOR,
        submit,
    );

    let (key, to_ended) = match_vault_code_card(
        &state,
        &message(CODE, AUTHOR, "private", Some("700"), "900"),
        2.0,
    );
    assert_eq!(key, None);
    assert!(to_ended);

    assert!(consume_vault_code_reply(
        &mut state,
        &texts,
        &message(CODE, AUTHOR, "private", Some("700"), "900"),
        2.0,
        &mut transport
    ));
    assert!(seen.borrow().is_empty());
    assert_eq!(sent.card.unwrap().message_id, "700");
    assert_eq!(
        transport.notices,
        vec![
            (111, texts.delete_failed.clone(), 700),
            (111, texts.ended.clone(), 700),
        ],
        "notice failures do not fail the interception"
    );
}

#[test]
fn retired_cards_are_bounded_to_the_oldest_dropped_first() {
    let texts = Texts::english();
    let mut state = VaultCodeState::default();
    let mut transport = io();
    let mut keys = Vec::new();

    for _ in 0..RETIRED_MAX + 1 {
        let (_, submit) = codes();
        let sent = send_vault_code_prompt(
            &mut state,
            &texts,
            CHAT,
            "a.example",
            "",
            AUTHOR,
            submit,
            30.0,
            0.0,
            None,
            &mut transport,
        );
        keys.push(sent.card.unwrap());
    }
    assert_eq!(state.replies.len(), RETIRED_MAX + 1);
    for key in &keys {
        retire_vault_code_reply(&mut state, &texts, key, Outcome::Ended, &mut transport);
    }

    assert_eq!(state.retired.len(), RETIRED_MAX);
    assert_eq!(state.pending_log, 0);
    assert!(!state.retired.iter().any(|(key, _)| key == &keys[0]));
    assert!(state.retired.iter().any(|(key, _)| key == keys.last().unwrap()));

    let dropped = message(CODE, AUTHOR, "group", Some(keys[0].message_id.as_str()), "999");
    assert!(!consume_vault_code_reply(
        &mut state,
        &texts,
        &dropped,
        1.0,
        &mut transport
    ));
}
