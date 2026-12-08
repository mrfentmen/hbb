//! Port of `plugins/platforms/telegram/telegram_held_inbound.py` (pinned `a6d60ed`).
//!
//! PTB has already acked an inbound update when delivery is fenced, so dropping it is silent loss.
//! This module holds such events, dedupes by identity, keeps arrival order across batches that were
//! buffered at different times, caps the queue by evicting the oldest, hands it to a replacement
//! adapter, and drains it after reconnect.
//!
//! Divergences: upstream is an async mixin over a live adapter. Here the queue is a cheap
//! `Rc<RefCell<..>>` handle, a scheduled redispatch is a pending flag, and the caller drives a drain
//! with [`TelegramHeldInbound::drain_with`], returning each dispatch outcome instead of awaiting
//! `handle_message`. The arrival sequence and event identity are process-wide counters, matching
//! upstream's module-level `itertools.count()`; no logger, loop, socket, or network state is read.

use std::cell::RefCell;
use std::rc::{Rc, Weak};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_ARRIVAL: AtomicU64 = AtomicU64::new(0);
static NEXT_EVENT_ID: AtomicU64 = AtomicU64::new(1);

/// Upstream `HELD_INBOUND_MAX` default. `0` is treated as unset, as upstream's `or 64` does.
pub const HELD_INBOUND_MAX: usize = 64;

/// The observable subset of upstream `MessageEvent` this queue mutates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeldEvent {
    pub text: String,
    /// Upstream `_telegram_arrival_seq`; unstamped events keep append order.
    pub arrival: Option<u64>,
    /// Upstream `source._transport_adapter_ref`, moved on adoption.
    pub transport_adapter: Option<String>,
    id: u64,
}

impl HeldEvent {
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            arrival: None,
            transport_adapter: None,
            id: NEXT_EVENT_ID.fetch_add(1, Ordering::Relaxed),
        }
    }
}

/// Result of one held-event dispatch during a drain.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DispatchOutcome {
    /// `handle_message` returned: the event is consumed.
    Delivered,
    /// `handle_message` raised a retryable error: re-hold current and remainder, no follow-up.
    RetryableFailure,
    /// The redispatch was cancelled: re-hold current and remainder, keep follow-up eligibility.
    Cancelled,
}

/// What a drain did, in observable terms.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct DrainSummary {
    pub delivered: Vec<String>,
    pub reheld: Vec<String>,
    pub discarded: usize,
    pub cancelled: bool,
    pub followup_scheduled: bool,
}

/// Adapter state the hold queue reads and mutates. Public as the host seam for the delivery fence,
/// fatal state, buffered batches, and polling teardown flags.
#[derive(Debug)]
pub struct HeldInboundState {
    pub held: Vec<HeldEvent>,
    pub pending_text_batches: Vec<(String, HeldEvent)>,
    pub pending_photo_batches: Vec<(String, HeldEvent)>,
    pub media_group_events: Vec<(String, HeldEvent)>,
    pub successor: Option<Weak<RefCell<HeldInboundState>>>,
    pub permanent_fatal: bool,
    pub drop_delayed: bool,
    pub teardown_started: bool,
    pub webhook_mode: bool,
    pub polling_teardown_started: bool,
    pub polling_progress_accepting: bool,
    pub polling_generation: u64,
    pub updater_running: bool,
    pub updater_stopped: bool,
    pub redispatch_pending: bool,
    pub update_accepted: bool,
    pub max_held: usize,
    pub transport_id: Option<String>,
    pub last_hold_where: String,
}

impl Default for HeldInboundState {
    fn default() -> Self {
        Self {
            held: Vec::new(),
            pending_text_batches: Vec::new(),
            pending_photo_batches: Vec::new(),
            media_group_events: Vec::new(),
            successor: None,
            permanent_fatal: false,
            drop_delayed: false,
            teardown_started: false,
            webhook_mode: false,
            polling_teardown_started: false,
            polling_progress_accepting: true,
            polling_generation: 0,
            updater_running: false,
            updater_stopped: false,
            redispatch_pending: false,
            update_accepted: false,
            max_held: HELD_INBOUND_MAX,
            transport_id: None,
            last_hold_where: String::new(),
        }
    }
}

/// Cheap cloneable handle to one adapter's hold queue.
#[derive(Debug, Clone)]
pub struct TelegramHeldInbound {
    pub state: Rc<RefCell<HeldInboundState>>,
}

impl TelegramHeldInbound {
    pub fn new(transport_id: impl Into<String>) -> Self {
        let state = HeldInboundState {
            transport_id: Some(transport_id.into()),
            ..HeldInboundState::default()
        };
        Self {
            state: Rc::new(RefCell::new(state)),
        }
    }

    /// Upstream `_note_arrival`: stamp the first arrival of an event. A batch keeps its first
    /// update's stamp because a stamped event is never restamped.
    pub fn note_arrival(&self, event: &mut HeldEvent) {
        if event.arrival.is_none() {
            event.arrival = Some(NEXT_ARRIVAL.fetch_add(1, Ordering::Relaxed));
        }
    }

    pub fn set_max_held(&self, max: usize) {
        self.state.borrow_mut().max_held = if max == 0 { HELD_INBOUND_MAX } else { max };
    }

    pub fn mark_disconnected(&self) {
        self.state.borrow_mut().drop_delayed = true;
    }

    pub fn mark_connected(&self) {
        let mut state = self.state.borrow_mut();
        state.drop_delayed = false;
        drop(state);
        self.schedule_redispatch();
    }

    /// Upstream `_set_fatal_error`: any fatal fences delivery; a non-retryable one also discards
    /// the queue and refuses later holds, since no reconnect can drain it.
    pub fn mark_fatal(&self, retryable: bool) {
        let mut state = self.state.borrow_mut();
        state.drop_delayed = true;
        state.permanent_fatal = !retryable;
        if !retryable {
            state.held.clear();
        }
    }

    /// Gateway drain: fence getUpdates without withdrawing the message handler. The fence and
    /// generation advance even when no updater is running, so a recovery sleep cannot restart
    /// polling after the handler is gone.
    pub fn stop_inbound(&self) {
        let mut state = self.state.borrow_mut();
        if state.teardown_started || state.webhook_mode {
            return;
        }
        state.polling_teardown_started = true;
        state.polling_progress_accepting = false;
        state.polling_generation += 1;
        if state.updater_running {
            state.updater_stopped = true;
        }
    }

    pub fn buffer_text(&self, key: impl Into<String>, event: HeldEvent) {
        self.state
            .borrow_mut()
            .pending_text_batches
            .push((key.into(), event));
    }

    pub fn buffer_photo(&self, key: impl Into<String>, event: HeldEvent) {
        self.state
            .borrow_mut()
            .pending_photo_batches
            .push((key.into(), event));
    }

    pub fn buffer_album(&self, key: impl Into<String>, event: HeldEvent) {
        self.state
            .borrow_mut()
            .media_group_events
            .push((key.into(), event));
    }

    /// Upstream `_salvage_buffered_inbound`: pop every buffered batch at teardown, before the maps
    /// are cleared, so a batch handed over early is never salvaged twice.
    pub fn salvage_buffered_inbound(&self) {
        let mut state = self.state.borrow_mut();
        for (buffer, label) in [
            (
                std::mem::take(&mut state.pending_text_batches),
                "text-batch-teardown",
            ),
            (
                std::mem::take(&mut state.pending_photo_batches),
                "photo-batch-teardown",
            ),
            (
                std::mem::take(&mut state.media_group_events),
                "media-group-teardown",
            ),
        ] {
            for (_, event) in buffer {
                hold_in_state(&mut state, event, label, true);
            }
        }
    }

    /// Upstream `_hold_inbound_event`. `schedule=false` inside a drain avoids a poison-event loop.
    pub fn hold(&self, event: HeldEvent, where_: &str, schedule: bool) {
        hold_in_state(&mut self.state.borrow_mut(), event, where_, schedule);
    }

    /// Upstream `adopt_held_inbound`: take the queue of the adapter just replaced, then become the
    /// forward target for its later holds. A reverse link is never installed, so no cycle exists.
    pub fn adopt_held_inbound(&self, predecessor: &Self) {
        if Rc::ptr_eq(&self.state, &predecessor.state) {
            return;
        }
        let events = {
            let mut previous = predecessor.state.borrow_mut();
            previous.successor = None;
            if previous.drop_delayed {
                // Its teardown salvage may still be awaiting network cleanup; take the buffered
                // batches now or our replay can overtake them.
                for (buffer, label) in [
                    (
                        std::mem::take(&mut previous.pending_text_batches),
                        "text-batch-teardown",
                    ),
                    (
                        std::mem::take(&mut previous.pending_photo_batches),
                        "photo-batch-teardown",
                    ),
                    (
                        std::mem::take(&mut previous.media_group_events),
                        "media-group-teardown",
                    ),
                ] {
                    for (_, event) in buffer {
                        hold_in_state(&mut previous, event, label, true);
                    }
                }
            }
            previous.successor = Some(Rc::downgrade(&self.state));
            std::mem::take(&mut previous.held)
        };
        for event in events {
            adopt_held_event_in_state(&mut self.state.borrow_mut(), event, "adopted", false);
        }
        self.schedule_redispatch();
    }

    pub fn held_texts(&self) -> Vec<String> {
        self.state
            .borrow()
            .held
            .iter()
            .map(|event| event.text.clone())
            .collect()
    }

    pub fn has_pending_drain(&self) -> bool {
        self.state.borrow().redispatch_pending
    }

    pub fn update_accepted(&self) -> bool {
        self.state.borrow().update_accepted
    }

    /// Upstream `_redispatch_held_inbound`: take the queue atomically and dispatch in arrival order.
    /// A disconnect mid-drain re-holds the remainder; a dispatch failure re-holds it without
    /// rescheduling, so a poison event cannot tight-loop. The caller supplies each outcome.
    pub fn drain_with<F>(&self, mut handle: F) -> DrainSummary
    where
        F: FnMut(&HeldEvent) -> DispatchOutcome,
    {
        let mut summary = DrainSummary::default();
        let events = {
            let mut state = self.state.borrow_mut();
            state.redispatch_pending = false;
            if state.permanent_fatal {
                summary.discarded = state.held.len();
                state.held.clear();
                return summary;
            }
            if state.held.is_empty() {
                return summary;
            }
            std::mem::take(&mut state.held)
        };

        let mut idx = 0;
        let mut allow_followup = true;
        let mut rehold_where = "redispatch-interrupted";
        while idx < events.len() {
            let interrupted = {
                let state = self.state.borrow();
                state.permanent_fatal || state.drop_delayed
            };
            if interrupted {
                break;
            }
            match handle(&events[idx]) {
                DispatchOutcome::Delivered => {
                    summary.delivered.push(events[idx].text.clone());
                    idx += 1;
                }
                DispatchOutcome::RetryableFailure => {
                    rehold_where = "redispatch-failed";
                    allow_followup = false;
                    break;
                }
                DispatchOutcome::Cancelled => {
                    rehold_where = "redispatch-cancelled";
                    summary.cancelled = true;
                    break;
                }
            }
        }
        if idx < events.len() {
            summary.reheld = rehold_from(&self.state, &events[idx..], rehold_where);
        }
        if allow_followup {
            self.schedule_redispatch();
            summary.followup_scheduled = self.has_pending_drain();
        }
        summary
    }

    fn schedule_redispatch(&self) {
        let mut state = self.state.borrow_mut();
        if state.permanent_fatal
            || state.drop_delayed
            || state.held.is_empty()
            || state.redispatch_pending
        {
            return;
        }
        state.redispatch_pending = true;
    }
}

/// Upstream `_insert_by_arrival`: queue behind every held event that arrived earlier; unstamped
/// events keep append order.
fn insert_by_arrival(held: &mut Vec<HeldEvent>, event: HeldEvent) {
    if let Some(seq) = event.arrival {
        if let Some(pos) = held
            .iter()
            .position(|other| other.arrival.is_some_and(|other_seq| other_seq > seq))
        {
            held.insert(pos, event);
            return;
        }
    }
    held.push(event);
}

fn adopt_held_event_in_state(
    state: &mut HeldInboundState,
    mut event: HeldEvent,
    where_: &str,
    schedule: bool,
) {
    // Only the transport reference moves; profile and authorization stay as resolved upstream.
    event.transport_adapter = state.transport_id.clone();
    hold_in_state(state, event, where_, schedule);
}

fn hold_in_state(state: &mut HeldInboundState, event: HeldEvent, where_: &str, schedule: bool) {
    state.last_hold_where = where_.to_string();
    if state.permanent_fatal {
        return;
    }
    if let Some(target) = state.successor.clone().and_then(|weak| weak.upgrade()) {
        // The claim being dispatched is ours, not the successor's: record the receipt here.
        state.update_accepted = true;
        let forwarded = format!("{where_}-forwarded");
        adopt_held_event_in_state(&mut target.borrow_mut(), event, &forwarded, schedule);
        return;
    }
    if state.held.iter().any(|held| held.id == event.id) {
        return;
    }
    let max = if state.max_held == 0 {
        HELD_INBOUND_MAX
    } else {
        state.max_held
    };
    while state.held.len() >= max {
        state.held.remove(0);
    }
    insert_by_arrival(&mut state.held, event);
    state.update_accepted = true;
    if schedule && !state.drop_delayed {
        schedule_in_state(state);
    }
}

fn schedule_in_state(state: &mut HeldInboundState) {
    if state.permanent_fatal
        || state.drop_delayed
        || state.held.is_empty()
        || state.redispatch_pending
    {
        return;
    }
    state.redispatch_pending = true;
}

fn rehold_from(
    state: &Rc<RefCell<HeldInboundState>>,
    events: &[HeldEvent],
    where_: &str,
) -> Vec<String> {
    let mut reheld = Vec::new();
    for event in events {
        let id = event.id;
        let text = event.text.clone();
        let mut current = state.borrow_mut();
        hold_in_state(&mut current, event.clone(), where_, false);
        if current.held.iter().any(|held| held.id == id) {
            reheld.push(text);
        }
    }
    reheld
}
