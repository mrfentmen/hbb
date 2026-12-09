//! Behavior parity for `plugins/platforms/slack/adapter_vault_code.py` @ `a6d60ed`.
//!
//! Upstream vectors: `tests/gateway/test_slack_vault_code_modal.py` — the card is posted once,
//! only the turn's author can open the modal or submit into it, a late/expired card enters
//! nothing, and the submitted code never appears in a message, a log frame or the card state.
//! Block Kit sending, acks and timers are the host adapter's seams; every decision and payload
//! shape is asserted here. Executable checks deferred to CI (RULES §0.1).

use hermes_platforms::platforms::slack::adapter_vault_code::{
    author_matches, extract_code, extract_token, keep_log_record, mrkdwn_escape, new_card,
    open_decision, prompt_blocks, prompt_card_text, record_sent_prompt, retire_notice,
    submit_outcome, Interaction, ModalTexts, OpenDecision, PromptReceipt, SubmitOutcome,
    VaultCodeRequests, BLOCK_ID, INPUT_ACTION, KEY_ENDED, KEY_NOT_AUTHOR, KEY_SUBMITTED,
    MODAL_TITLE_LIMIT, OPEN_ACTION, REQUESTS_MAX, VIEW_CALLBACK,
};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

const CHAT: &str = "C1";
const AUTHOR: &str = "U_AUTHOR";
const OTHER: &str = "U_OTHER";
const TEAM: &str = "T1";
const SITE: &str = "vault-site";
const CODE: &str = "954145";
const TOKEN: &str = "opaque-token";

fn texts() -> ModalTexts<'static> {
    ModalTexts {
        title: "Enter code",
        submit: "Submit code",
        label: "Code for vault-site",
    }
}

fn registry() -> VaultCodeRequests {
    let mut cards = VaultCodeRequests::default();
    let card = new_card(
        Arc::new(|_| true),
        AUTHOR,
        Some(TEAM),
        SITE,
        "card text".to_string(),
        10.0,
        30.0,
    );
    let receipt = PromptReceipt {
        success: true,
        message_id: Some("111.222"),
        channel: Some(CHAT),
        chat_id: CHAT,
    };
    assert!(record_sent_prompt(&mut cards, TOKEN, card, &receipt));
    cards
}

fn click<'a>(user_id: &'a str, token: &'a str) -> Interaction<'a> {
    Interaction {
        team_id: TEAM,
        token,
        channel_id: CHAT,
        user_id,
        trigger_id: "trig-1",
        now: 11.0,
    }
}

fn submission(user_id: &str, code: &str) -> Value {
    json!({
        "team": {"id": TEAM},
        "user": {"id": user_id},
        "view": {
            "private_metadata": TOKEN,
            "state": {"values": {
                BLOCK_ID: {INPUT_ACTION: {"value": code}}
            }},
        },
    })
}

#[test]
fn mrkdwn_escape_orders_ampersand_before_angle_brackets() {
    assert_eq!(mrkdwn_escape("a & b <c>"), "a &amp; b &lt;c&gt;");
    assert_eq!(mrkdwn_escape("&amp;"), "&amp;amp;");
}

#[test]
fn sdk_log_filter_drops_only_frames_carrying_the_submit_callback() {
    assert!(!keep_log_record(
        &json!({"id": VIEW_CALLBACK, "value": CODE}).to_string()
    ));
    assert!(keep_log_record(&json!({"type": "hello"}).to_string()));
}

#[test]
fn card_text_caps_the_hint_and_the_whole_block() {
    let hint = "x".repeat(500);
    let text = prompt_card_text("Title", "body", &hint);
    let prefix = "*Title*\nbody\n";
    assert!(text.starts_with(prefix));
    assert_eq!(text.chars().count(), 3000);
    assert_eq!(text.matches('x').count(), 3000 - prefix.chars().count());
    assert!(text.ends_with("x".repeat(300).as_str()));
}

#[test]
fn the_button_carries_an_opaque_token_and_no_code() {
    let blocks = prompt_blocks("card text", "Open the vault code modal", TOKEN);
    assert_eq!(blocks[0]["type"], json!("section"));
    assert_eq!(blocks[0]["text"]["text"], json!("card text"));
    let button = &blocks[1]["elements"][0];
    assert_eq!(button["type"], json!("button"));
    assert_eq!(button["style"], json!("primary"));
    assert_eq!(button["action_id"], json!(OPEN_ACTION));
    assert_eq!(button["value"], json!(TOKEN));
    assert_eq!(button["text"]["text"], json!("Open the vault code modal"));
    assert!(!button.to_string().contains(CODE));
}

#[test]
fn a_delivered_card_is_indexed_with_the_channel_from_the_receipt() {
    let cards = registry();
    let card = cards.live(TOKEN, 11.0).expect("indexed on delivery");
    assert_eq!(card.channel_id, CHAT);
    assert_eq!(card.message_ts, "111.222");
    assert!(format!("{card:?}").contains(CHAT));
    assert!(!format!("{card:?}").contains(CODE));
}

#[test]
fn a_failed_or_unacknowledged_send_indexes_no_card() {
    let mut cards = VaultCodeRequests::default();
    let make_card = || {
        new_card(
            Arc::new(|_| true),
            AUTHOR,
            Some(TEAM),
            SITE,
            "card text".to_string(),
            10.0,
            30.0,
        )
    };
    let failed = PromptReceipt {
        success: false,
        message_id: Some("111.222"),
        channel: Some(CHAT),
        chat_id: CHAT,
    };
    let unacknowledged = PromptReceipt {
        success: true,
        message_id: None,
        channel: Some(CHAT),
        chat_id: CHAT,
    };
    assert!(!record_sent_prompt(&mut cards, TOKEN, make_card(), &failed));
    assert!(!record_sent_prompt(
        &mut cards,
        TOKEN,
        make_card(),
        &unacknowledged
    ));
    assert!(cards.is_empty());
    assert!(cards.live(TOKEN, 11.0).is_none());
}

#[test]
fn only_the_author_opens_the_modal_and_others_get_a_private_notice() {
    let cards = registry();
    let decision = open_decision(&cards, click(AUTHOR, TOKEN), texts());
    let OpenDecision::Modal { view, trigger_id } = decision else {
        panic!("the author must get the modal");
    };
    assert_eq!(trigger_id, "trig-1");
    assert_eq!(view["type"], json!("modal"));
    assert_eq!(view["callback_id"], json!(VIEW_CALLBACK));
    assert_eq!(view["private_metadata"], json!(TOKEN));
    assert_eq!(view["title"]["text"], json!("Enter code"));
    assert_eq!(view["submit"]["text"], json!("Submit code"));
    assert!(view["title"]["text"].as_str().unwrap().chars().count() <= MODAL_TITLE_LIMIT);
    assert_eq!(view["blocks"][0]["block_id"], json!(BLOCK_ID));
    assert_eq!(
        view["blocks"][0]["element"]["action_id"],
        json!(INPUT_ACTION)
    );
    assert_eq!(view["blocks"][0]["element"]["max_length"], json!(32));
    assert!(!view.to_string().contains(CODE));

    let OpenDecision::Ephemeral(key) = open_decision(&cards, click(OTHER, TOKEN), texts()) else {
        panic!("another member must not open the modal");
    };
    assert_eq!(key, KEY_NOT_AUTHOR);
    assert!(matches!(
        open_decision(&cards, None, texts()),
        OpenDecision::Drop
    ));
}

#[test]
fn an_expired_card_cannot_be_opened_or_submitted() {
    let cards = registry();
    let expired = Interaction {
        team_id: TEAM,
        token: TOKEN,
        channel_id: CHAT,
        user_id: AUTHOR,
        trigger_id: "trig-1",
        now: 40.0,
    };
    assert!(matches!(
        open_decision(&cards, Some(expired), texts()),
        OpenDecision::Ephemeral(KEY_ENDED)
    ));
    assert!(matches!(
        submit_outcome(&cards, TOKEN, AUTHOR, TEAM, CODE, 40.0),
        SubmitOutcome::Rejected(KEY_ENDED)
    ));
}

#[test]
fn a_forged_submit_from_another_member_never_reaches_the_waiting_turn() {
    let calls = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&calls);
    let mut cards = VaultCodeRequests::default();
    let card = new_card(
        Arc::new(move |_| {
            counter.fetch_add(1, Ordering::SeqCst);
            true
        }),
        AUTHOR,
        Some(TEAM),
        SITE,
        "card text".to_string(),
        10.0,
        30.0,
    );
    let receipt = PromptReceipt {
        success: true,
        message_id: Some("111.222"),
        channel: None,
        chat_id: CHAT,
    };
    assert!(record_sent_prompt(&mut cards, TOKEN, card, &receipt));

    let body = submission(OTHER, CODE);
    let token = extract_token(&body["view"]);
    assert_eq!(token, TOKEN);
    assert!(matches!(
        submit_outcome(
            &cards,
            &token,
            OTHER,
            TEAM,
            &extract_code(&body["view"]),
            11.0
        ),
        SubmitOutcome::Rejected(KEY_NOT_AUTHOR)
    ));
    assert_eq!(calls.load(Ordering::SeqCst), 0);
}

#[test]
fn a_trimmed_code_reaches_the_turn_once_and_bad_values_are_refused() {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let recorded = Arc::clone(&seen);
    let mut cards = VaultCodeRequests::default();
    let card = new_card(
        Arc::new(move |code: &str| {
            recorded.lock().unwrap().push(code.to_string());
            true
        }),
        AUTHOR,
        Some(""),
        SITE,
        "card text".to_string(),
        10.0,
        30.0,
    );
    let receipt = PromptReceipt {
        success: true,
        message_id: Some("111.222"),
        channel: None,
        chat_id: CHAT,
    };
    assert!(record_sent_prompt(&mut cards, TOKEN, card, &receipt));

    let body = submission(AUTHOR, &format!("  {CODE}  "));
    assert_eq!(extract_code(&body["view"]), CODE);
    assert!(matches!(
        submit_outcome(
            &cards,
            TOKEN,
            AUTHOR,
            TEAM,
            &extract_code(&body["view"]),
            11.0
        ),
        SubmitOutcome::Accepted
    ));
    assert_eq!(*seen.lock().unwrap(), vec![CODE.to_string()]);
    assert!(matches!(
        submit_outcome(&cards, TOKEN, AUTHOR, TEAM, "   ", 11.0),
        SubmitOutcome::Refused
    ));
    assert_eq!(retire_notice(false), KEY_SUBMITTED);
    assert_eq!(retire_notice(true), KEY_ENDED);
    assert_eq!(seen.lock().unwrap().len(), 1);
}

#[test]
fn the_store_trims_oldest_requests_and_team_matching_is_optional() {
    let mut cards = VaultCodeRequests::default();
    for index in 0..=REQUESTS_MAX {
        let token = format!("token-{index}");
        let card = new_card(
            Arc::new(|_| true),
            AUTHOR,
            Some(TEAM),
            SITE,
            "card text".to_string(),
            10.0,
            30.0,
        );
        cards.insert(token, card);
    }
    cards.trim(REQUESTS_MAX);
    assert_eq!(cards.len(), REQUESTS_MAX);
    assert!(cards.live("token-0", 11.0).is_none());
    assert!(cards.live(&format!("token-{REQUESTS_MAX}"), 11.0).is_some());

    let card = cards
        .live(&format!("token-{REQUESTS_MAX}"), 11.0)
        .expect("newest card survives");
    assert!(author_matches(card, AUTHOR, TEAM));
    assert!(author_matches(card, AUTHOR, "")); // a caller without a team still matches
    assert!(!author_matches(card, OTHER, TEAM));
}

// Host-owned timers are verified through the store API, not by sleeping in tests.
