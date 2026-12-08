//! Rust parity tests for `plugins.platforms.telegram.telegram_draft_budget` @ a6d60ed.
//!
//! // PARITY: tests/gateway/test_telegram_native_draft_budget.py @ a6d60ed
//! // PARITY: plugins/platforms/telegram/telegram_draft_budget.py @ a6d60ed
//!
//! Tests supply monotonic seconds where upstream reads the event-loop clock;
//! no sleeping and no transport double is needed.

use hermes_platforms::telegram_draft_budget::TelegramDraftBudget;

fn assert_delay(actual: f64, expected: f64) {
    assert!(
        (actual - expected).abs() < 1e-9,
        "expected {expected}s, got {actual}s"
    );
}

// TIER: unit — 20 draft/typing calls share one per-chat budget; the 21st is skipped and another chat is unaffected.
// PARITY: test_drafts_and_typing_share_one_per_chat_budget @ a6d60ed
#[test]
fn unit_drafts_and_typing_share_one_per_chat_budget() {
    let mut budget = TelegramDraftBudget::default();
    for _ in 0..20 {
        assert_eq!(budget.claim_ai_action("123", 0.0), 0.0);
    }

    let delay = budget.claim_ai_action("00123", 0.0);
    assert!(delay > 0.0);
    assert_delay(delay, 5.0);
    assert_eq!(budget.claim_ai_action("456", 0.0), 0.0);
}

// TIER: unit — a skipped frame reserves nothing, so the next frame can claim once the 5 s window frees.
// PARITY: telegram_draft_budget.py::claim_ai_action @ a6d60ed
#[test]
fn unit_skipped_frame_does_not_reserve_a_slot() {
    let mut budget = TelegramDraftBudget::default();
    for _ in 0..20 {
        assert_eq!(budget.claim_ai_action("123", 0.0), 0.0);
    }
    assert!(budget.claim_ai_action("123", 0.0) > 0.0);
    assert_eq!(budget.claim_ai_action("123", 5.0), 0.0);
}

// TIER: unit — a topic-less typing retry is a second request and spends its own slot.
// PARITY: test_dm_topic_typing_retry_spends_its_own_budget_slot @ a6d60ed
#[test]
fn unit_typing_retry_spends_its_own_slot() {
    let mut with_slot = TelegramDraftBudget::default();
    for _ in 0..18 {
        assert_eq!(with_slot.claim_ai_action("123", 0.0), 0.0);
    }
    assert_eq!(with_slot.claim_ai_action("123", 0.0), 0.0); // typing
    assert_eq!(with_slot.claim_ai_action("123", 0.0), 0.0); // retry
    assert!(with_slot.claim_ai_action("123", 0.0) > 0.0);

    let mut without_slot = TelegramDraftBudget::default();
    for _ in 0..19 {
        assert_eq!(without_slot.claim_ai_action("123", 0.0), 0.0);
    }
    assert_eq!(without_slot.claim_ai_action("123", 0.0), 0.0); // typing, no slot for a retry
    assert!(without_slot.claim_ai_action("123", 0.0) > 0.0);
}

// TIER: unit — the 40/30 window blocks even when the 20/5 window has room, then expires at 30 s.
// PARITY: telegram_draft_budget.py::_WINDOWS @ a6d60ed
#[test]
fn unit_long_window_blocks_after_forty_calls_and_expires() {
    let mut budget = TelegramDraftBudget::default();
    for _ in 0..20 {
        assert_eq!(budget.claim_ai_action("123", 0.0), 0.0);
    }
    for _ in 0..20 {
        assert_eq!(budget.claim_ai_action("123", 5.0), 0.0);
    }

    let delay = budget.claim_ai_action("123", 5.0);
    assert!(delay > 0.0);
    assert_delay(delay, 25.0);
    assert!(budget.claim_ai_action("123", 10.0) > 0.0);
    assert_eq!(budget.claim_ai_action("123", 30.0), 0.0);
}

// TIER: unit — ids are normalized before keying: padded/signed numbers collapse, usernames stay text.
// PARITY: telegram_ids.py::normalize_telegram_chat_id @ a6d60ed
#[test]
fn unit_chat_ids_are_normalized_before_keying() {
    let mut budget = TelegramDraftBudget::default();
    for i in 0..20 {
        let id = ["123", " 00123 ", "+123"][i % 3];
        assert_eq!(budget.claim_ai_action(id, 0.0), 0.0);
    }
    assert_eq!(budget.claim_ai_action("@channel", 0.0), 0.0);
    assert!(budget.claim_ai_action("123", 0.0) > 0.0);
    assert_eq!(budget.claim_ai_action("@channel", 0.0), 0.0);
}
