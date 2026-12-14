//! Parity tests for `plugins/platforms/telegram/telegram_replacement.py` @
//! a6d60ed. A turn on a retired adapter must not borrow the primary profile's
//! bot; it waits for or delegates to the live replacement in its own profile.
//! The wait's clock is injected so no test sleeps in real time.

use hermes_platforms::telegram::telegram_replacement::{
    edit_via_replacement, replacement, wait_for_reconnection, AdapterState, LiveAdapter, SendResult,
    NOT_CONNECTED,
};
use serde_json::{json, Value};
use std::cell::{Cell, RefCell};
use std::time::Duration;

const OWNER: &str = "yori";

struct Old {
    id: usize,
    platform: &'static str,
    connected: Cell<bool>,
    fatal: Cell<bool>,
    wait: Duration,
    poll: Duration,
}

impl AdapterState for Old {
    fn id(&self) -> usize {
        self.id
    }
    fn platform(&self) -> &str {
        self.platform
    }
    fn owner_profile(&self) -> Option<&str> {
        Some(OWNER)
    }
    fn bot_connected(&self) -> bool {
        self.connected.get()
    }
    fn permanent_fatal(&self) -> bool {
        self.fatal.get()
    }
    fn wait(&self) -> Duration {
        self.wait
    }
    fn poll(&self) -> Duration {
        self.poll
    }
}

fn retired(id: usize) -> Old {
    Old {
        id,
        platform: "telegram",
        connected: Cell::new(false),
        fatal: Cell::new(false),
        wait: Duration::from_millis(200),
        poll: Duration::from_millis(50),
    }
}

fn view(adapter: &Old) -> LiveAdapter<'static> {
    LiveAdapter {
        id: adapter.id,
        platform: adapter.platform,
        bot_connected: adapter.connected.get(),
    }
}

fn no_lookup<'a>(_profile: Option<&str>) -> Option<LiveAdapter<'a>> {
    None
}

#[test]
fn replacement_fails_closed_without_a_live_other_adapter() {
    let old = retired(1);
    assert!(replacement(&old, no_lookup).is_none());
    // The retired adapter itself is never its own replacement.
    assert!(replacement(&old, |_p| Some(view(&old))).is_none());

    let disconnected = retired(2);
    assert!(replacement(&old, |_p| Some(view(&disconnected))).is_none());

    let wrong_platform = LiveAdapter {
        id: 3,
        platform: "discord",
        bot_connected: true,
    };
    assert!(replacement(&old, |_p| Some(wrong_platform)).is_none());
}

#[test]
fn replacement_uses_the_owners_profile_map_not_the_primary() {
    let old = retired(1);
    let primary = retired(2);
    primary.connected.set(true);
    let secondary = retired(3);
    secondary.connected.set(true);
    let seen = RefCell::new(Vec::new());

    let primary_only = |profile| {
        seen.borrow_mut().push(profile.map(str::to_string));
        if profile.is_none() {
            Some(view(&primary))
        } else {
            None
        }
    };
    assert!(replacement(&old, &primary_only).is_none());
    {
        let seen = seen.borrow();
        assert_eq!(seen.len(), 1);
        assert_eq!(seen[0].as_deref(), Some(OWNER));
    }

    seen.borrow_mut().clear();
    let both = |profile| {
        seen.borrow_mut().push(profile.map(str::to_string));
        match profile {
            Some(OWNER) => Some(view(&secondary)),
            _ => Some(view(&primary)),
        }
    };
    let live = replacement(&old, both).expect("same-profile live adapter");
    assert_eq!(live.id, secondary.id);
    let seen = seen.borrow();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].as_deref(), Some(OWNER));
}

#[test]
fn edit_delegates_to_live_replacement_and_fails_closed() {
    let old = retired(1);
    let live = retired(2);
    live.connected.set(true);
    let kwargs = vec![
        ("finalize".to_string(), json!(true)),
        ("metadata".to_string(), Value::Null),
    ];
    let calls = Cell::new(0);

    let result = edit_via_replacement(
        &old,
        |_p| Some(view(&live)),
        "123",
        "7",
        "progress",
        &kwargs,
        |got, chat, message_id, content, got_kwargs| {
            calls.set(calls.get() + 1);
            assert_eq!(got.id, live.id);
            assert_eq!((chat, message_id, content), ("123", "7", "progress"));
            assert_eq!(got_kwargs, kwargs.as_slice());
            SendResult {
                success: true,
                message_id: Some("7".to_string()),
                error: None,
                retryable: false,
            }
        },
    );
    assert!(result.success);
    assert_eq!(result.message_id.as_deref(), Some("7"));
    assert_eq!(calls.get(), 1);

    let failed = edit_via_replacement(
        &old,
        no_lookup,
        "123",
        "7",
        "progress",
        &kwargs,
        |_live, _chat, _message_id, _content, _kwargs| -> SendResult {
            panic!("edit must not reach a live adapter")
        },
    );
    assert_eq!(failed, SendResult::not_connected());
    assert_eq!(failed.error.as_deref(), Some(NOT_CONNECTED));
    assert!(!failed.retryable);
}

#[test]
fn wait_returns_immediately_when_connected_fatal_or_replaced() {
    let connected = retired(1);
    connected.connected.set(true);
    let sleeps = Cell::new(0);
    assert!(wait_for_reconnection(&connected, no_lookup, |_d| {
        sleeps.set(sleeps.get() + 1)
    }));
    assert_eq!(sleeps.get(), 0);

    let fatal = retired(2);
    fatal.fatal.set(true);
    assert!(!wait_for_reconnection(&fatal, no_lookup, |_d| {
        panic!("permanent fatal must not wait")
    }));

    let live = retired(3);
    live.connected.set(true);
    let stalled = retired(4);
    assert!(wait_for_reconnection(&stalled, |_p| Some(view(&live)), |_d| {
        panic!("live replacement must not wait")
    }));
}

#[test]
fn wait_sees_a_replacement_installed_mid_wait() {
    let old = retired(1);
    let live = retired(2);
    live.connected.set(true);
    let installed: Cell<Option<&Old>> = Cell::new(None);
    let ticks = Cell::new(0);

    let lookup = |profile| {
        assert_eq!(profile, Some(OWNER));
        installed.get().map(view)
    };
    let sleeper = |interval| {
        assert_eq!(interval, Duration::from_millis(50));
        ticks.set(ticks.get() + 1);
        if ticks.get() == 3 {
            installed.set(Some(&live));
        }
    };
    let ok = wait_for_reconnection(&old, lookup, sleeper);
    assert!(ok);
    assert_eq!(ticks.get(), 3);
}

#[test]
fn wait_sees_the_bot_restored_mid_wait() {
    let old = retired(1);
    let ticks = Cell::new(0);
    let sleeper = |_interval| {
        ticks.set(ticks.get() + 1);
        if ticks.get() == 2 {
            old.connected.set(true);
        }
    };
    let ok = wait_for_reconnection(&old, no_lookup, sleeper);
    assert!(ok);
    assert_eq!(ticks.get(), 2);
}

#[test]
fn wait_stops_on_fatal_and_expires_without_a_replacement() {
    let fatal_mid_wait = retired(1);
    let ticks = Cell::new(0);
    let sleeper = |_interval| {
        ticks.set(ticks.get() + 1);
        if ticks.get() == 2 {
            fatal_mid_wait.fatal.set(true);
        }
    };
    let ok = wait_for_reconnection(&fatal_mid_wait, no_lookup, sleeper);
    assert!(!ok);
    assert_eq!(ticks.get(), 2);

    let expires = retired(2);
    let ticks = Cell::new(0);
    let ok = wait_for_reconnection(&expires, no_lookup, |_interval| {
        ticks.set(ticks.get() + 1)
    });
    assert!(!ok);
    assert_eq!(ticks.get(), 4);
}

#[test]
fn wait_polls_one_full_interval_when_it_exceeds_the_remaining_wait() {
    let mut old = retired(1);
    old.wait = Duration::from_millis(75);
    let ticks = Cell::new(0);
    let ok = wait_for_reconnection(&old, no_lookup, |_interval| {
        ticks.set(ticks.get() + 1)
    });
    assert!(!ok);
    assert_eq!(ticks.get(), 2);
}
