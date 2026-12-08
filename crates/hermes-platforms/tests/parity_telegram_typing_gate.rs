//! PARITY tests for `plugins/platforms/telegram/telegram_typing_gate.py`
//! @ a6d60ed. Only the adapter-side conditions are local test doubles; the
//! gate, its clock handling and its reserved state are the production module.

use std::cell::Cell;

use hermes_platforms::telegram_typing_gate::{
    TelegramTypingGate, TypingGateContext, TYPING_CHAT_MIN_INTERVAL_SECS,
};

#[derive(Default)]
struct Adapter {
    flood_remaining: Cell<Option<f64>>,
    outbound_slot: Cell<f64>,
    claim_delay: Cell<f64>,
    claims: Cell<u32>,
}

impl TypingGateContext for Adapter {
    fn send_flood_cooldown_remaining(&self, _chat_id: &str) -> Option<f64> {
        self.flood_remaining.get()
    }

    fn chat_outbound_slot_remaining(&self, _chat_id: &str) -> f64 {
        self.outbound_slot.get()
    }

    fn claim_ai_action(&self, _chat_id: &str) -> f64 {
        self.claims.set(self.claims.get() + 1);
        self.claim_delay.get()
    }
}

#[test]
fn one_typing_call_per_chat_per_interval_across_topics() {
    let adapter = Adapter::default();
    let mut gate = TelegramTypingGate::default();

    assert_eq!(TYPING_CHAT_MIN_INTERVAL_SECS, 2.0);
    assert!(gate.typing_may_fire(&adapter, "4242", 10.0));
    assert!(!gate.typing_may_fire(&adapter, "4242", 10.5));
    assert!(!gate.typing_may_fire(&adapter, "4242", 11.9));
    assert!(gate.typing_may_fire(&adapter, "777", 10.0));
    assert!(gate.typing_may_fire(&adapter, "4242", 12.0));

    assert_eq!(adapter.claims.get(), 3);
    assert_eq!(adapter.outbound_slot.get(), 0.0); // typing never takes the send/edit slot
}

#[test]
fn numeric_and_username_chat_ids_share_the_normalized_key() {
    let adapter = Adapter::default();
    let mut gate = TelegramTypingGate::default();

    assert!(gate.typing_may_fire(&adapter, " 00123 ", 0.0));
    assert!(!gate.typing_may_fire(&adapter, "123", 1.0));
    assert!(gate.typing_may_fire(&adapter, "@channel", 1.0));
    assert!(!gate.typing_may_fire(&adapter, "@channel", 1.5));

    assert_eq!(adapter.claims.get(), 2);
}

#[test]
fn flood_window_and_held_outbound_slot_suppress_typing() {
    let adapter = Adapter::default();
    let mut gate = TelegramTypingGate::default();

    adapter.flood_remaining.set(Some(120.0));
    assert!(!gate.typing_may_fire(&adapter, "4242", 0.0));
    adapter.flood_remaining.set(Some(0.0)); // upstream checks `is not None`
    assert!(!gate.typing_may_fire(&adapter, "4242", 0.0));
    adapter.flood_remaining.set(None);

    adapter.outbound_slot.set(0.5);
    assert!(!gate.typing_may_fire(&adapter, "4242", 0.0));
    adapter.outbound_slot.set(0.0);
    assert!(gate.typing_may_fire(&adapter, "4242", 0.0));

    assert_eq!(adapter.claims.get(), 1);
}

#[test]
fn transient_typing_cooldown_blocks_until_expiry() {
    let adapter = Adapter::default();
    let mut gate = TelegramTypingGate::default();

    gate.record_typing_cooldown_until("123", 30.0);
    assert!(!gate.typing_may_fire(&adapter, "123", 10.0));
    assert!(gate.typing_in_cooldown("123", 29.0));
    assert!(gate.typing_may_fire(&adapter, "123", 31.0)); // expires and is dropped
    assert!(!gate.typing_in_cooldown("123", 40.0));

    // The cooldown map is keyed by the raw chat id, not the normalized one.
    gate.record_typing_cooldown_until("00123", 100.0);
    assert!(gate.typing_may_fire(&adapter, "123", 40.0));

    assert_eq!(adapter.claims.get(), 2);
}

#[test]
fn full_draft_budget_blocks_without_reserving_the_typing_tick() {
    let adapter = Adapter::default();
    let mut gate = TelegramTypingGate::default();

    adapter.claim_delay.set(1.25);
    assert!(!gate.typing_may_fire(&adapter, "123", 10.0));
    assert_eq!(adapter.claims.get(), 1);

    adapter.claim_delay.set(0.0);
    assert!(gate.typing_may_fire(&adapter, "123", 10.0));
    assert_eq!(adapter.claims.get(), 2);
}

#[test]
fn a_flood_blocked_tick_does_not_consume_the_interval_slot() {
    let adapter = Adapter::default();
    let mut gate = TelegramTypingGate::default();

    assert!(gate.typing_may_fire(&adapter, "4242", 0.0));
    adapter.flood_remaining.set(Some(120.0));
    assert!(!gate.typing_may_fire(&adapter, "4242", 2.1));
    adapter.flood_remaining.set(None);
    assert!(gate.typing_may_fire(&adapter, "4242", 2.2));

    assert_eq!(adapter.claims.get(), 2);
}
