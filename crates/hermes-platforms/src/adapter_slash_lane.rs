//! Per-session handoff order for Slack slash commands.
//!
//! PARITY: `plugins/platforms/slack/adapter_slash_lane.py` @ a6d60ed (whole module).
//! Callers reserve before any lookup, await the slot ahead, and release after
//! `handle_message` (`plugins/platforms/slack/adapter.py:6230-6251` @ a6d60ed).
//!
//! Divergence: upstream slots are `asyncio.Future`s; here a `Slot` implements
//! `Future` and wakes its waiters on release. The observable contract — arrival
//! order, cancellation gating, and tail cleanup — is unchanged.

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};

type Callback = Box<dyn FnOnce() + Send>;

#[derive(Default)]
struct SlotState {
    done: bool,
    wakers: Vec<Waker>,
    callbacks: Vec<Callback>,
}

/// A reserved handoff slot. Awaiting it waits for the slash ahead to hand over.
#[derive(Clone)]
pub struct Slot {
    inner: Arc<Mutex<SlotState>>,
}

impl Slot {
    fn new() -> Self {
        Self {
            inner: Arc::new(Mutex::new(SlotState::default())),
        }
    }

    fn same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.inner, &other.inner)
    }

    fn is_done(&self) -> bool {
        self.inner.lock().unwrap().done
    }

    /// Mark open and take the wakeups to run afterwards. Upstream removes the
    /// tail before `set_result` schedules done callbacks (`:33-38`); keep that
    /// order so a callback can reserve a fresh tail safely.
    fn take_open(&self) -> Option<(Vec<Waker>, Vec<Callback>)> {
        let mut state = self.inner.lock().unwrap();
        if state.done {
            return None;
        }
        state.done = true;
        Some((
            std::mem::take(&mut state.wakers),
            std::mem::take(&mut state.callbacks),
        ))
    }

    fn when_opened(&self, callback: Callback) {
        let mut state = self.inner.lock().unwrap();
        if state.done {
            drop(state);
            callback();
        } else {
            state.callbacks.push(callback);
        }
    }
}

impl Future for Slot {
    type Output = ();

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        let mut state = self.inner.lock().unwrap();
        if state.done {
            return Poll::Ready(());
        }
        if !state.wakers.iter().any(|w| w.will_wake(cx.waker())) {
            state.wakers.push(cx.waker().clone());
        }
        Poll::Pending
    }
}

#[derive(Default)]
struct Inner {
    tails: Mutex<HashMap<String, Slot>>,
}

impl Inner {
    fn open(&self, key: Option<&str>, handed_off: &Slot) {
        let Some((wakers, callbacks)) = handed_off.take_open() else {
            return;
        };
        if let Some(key) = key {
            let mut tails = self.tails.lock().unwrap();
            if tails.get(key).is_some_and(|tail| tail.same(handed_off)) {
                tails.remove(key);
            }
        }
        for waker in wakers {
            waker.wake();
        }
        for callback in callbacks {
            callback();
        }
    }
}

/// Per-session queue of slash handoffs (`SlashHandoffLanes` upstream).
pub struct SlashHandoffLanes {
    inner: Arc<Inner>,
}

impl Default for SlashHandoffLanes {
    fn default() -> Self {
        Self {
            inner: Arc::new(Inner::default()),
        }
    }
}

impl SlashHandoffLanes {
    pub fn new() -> Self {
        Self::default()
    }

    /// Take the session's next slot; returns `(slot ahead, this slot)`.
    /// Call before any lookup is awaited.
    pub fn reserve(&self, key: &str) -> (Option<Slot>, Slot) {
        let mut tails = self.inner.tails.lock().unwrap();
        let ahead = tails.get(key).cloned();
        let handed_off = Slot::new();
        tails.insert(key.to_owned(), handed_off.clone());
        (ahead, handed_off)
    }

    /// Open the slot once this slash is done. Cancelled while waiting: the
    /// slot stays closed until the one ahead opens, so a later slash cannot
    /// reach the gateway before unfinished earlier work.
    pub fn release(&self, key: Option<&str>, ahead: Option<&Slot>, handed_off: Option<&Slot>) {
        let Some(handed_off) = handed_off else {
            return;
        };
        let handed_off = handed_off.clone();
        let inner = Arc::clone(&self.inner);
        let key = key.map(str::to_owned);
        let open = move || inner.open(key.as_deref(), &handed_off);
        match ahead {
            Some(ahead) if !ahead.is_done() => ahead.when_opened(Box::new(open)),
            _ => open(),
        }
    }

    /// Whether no session has a reserved tail (upstream `not lanes.tails`).
    pub fn is_empty(&self) -> bool {
        self.inner.tails.lock().unwrap().is_empty()
    }
}
