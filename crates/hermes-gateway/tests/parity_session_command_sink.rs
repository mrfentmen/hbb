//! Parity tests for `gateway/session_command_sink.py` @ a6d60ed.
//!
//! Upstream has no direct unit test for this module; these cases pin the three
//! behaviours its callers rely on: no sink off-command, ack/turn capture while
//! a command runs, and restoration of the previous sink (including on panic).

use std::rc::Rc;

use hermes_gateway::session_command_sink::{active_sink, capture, CommandSink};

#[test]
fn no_active_sink_outside_a_capture() {
    assert!(active_sink().is_none());
}

#[test]
fn capture_records_acks_and_next_turn() {
    let guard = capture();
    let sink = active_sink().expect("capture installs a sink");
    let same = guard.sink();
    assert!(Rc::ptr_eq(&sink, same), "active_sink and capture share one sink");

    // `_send_command_ack` appends to notices; `_enqueue_goal_turn` sets the
    // prompt, and only a resume sets display.
    sink.borrow_mut()
        .notices
        .push("Planning: add a cache".to_owned());
    sink.borrow_mut().notices.push(String::new());
    sink.borrow_mut().prompt = Some("PLAN PROMPT BODY".to_owned());

    assert_eq!(
        *sink.borrow(),
        CommandSink {
            notices: vec!["Planning: add a cache".to_owned(), String::new()],
            prompt: Some("PLAN PROMPT BODY".to_owned()),
            display: None,
        }
    );
    drop(guard);
    assert!(active_sink().is_none());
}

#[test]
fn nested_capture_restores_the_outer_sink() {
    let outer = capture();
    active_sink()
        .unwrap()
        .borrow_mut()
        .notices
        .push("outer ack".to_owned());

    {
        let inner = capture();
        let inner_sink = active_sink().unwrap();
        inner_sink.borrow_mut().prompt = Some("inner turn".to_owned());
        inner_sink.borrow_mut().display = Some("/goal resume".to_owned());
        assert_eq!(inner_sink.borrow().prompt.as_deref(), Some("inner turn"));
        assert!(!Rc::ptr_eq(&inner_sink, outer.sink()));
    }

    let restored = active_sink().unwrap();
    let restored = restored.borrow();
    assert_eq!(restored.notices, ["outer ack"]);
    assert_eq!(restored.prompt, None);
    assert_eq!(restored.display, None);
    drop(restored);
    drop(outer);
    assert!(active_sink().is_none());
}

#[test]
fn capture_restores_previous_sink_on_panic() {
    let outer = capture();
    let result = std::panic::catch_unwind(|| {
        let inner = capture();
        active_sink().unwrap().borrow_mut().prompt = Some("lost".to_owned());
        panic!("handler failed");
    });
    assert!(result.is_err());

    let restored = active_sink().unwrap();
    assert!(restored.borrow().prompt.is_none());
    assert!(Rc::ptr_eq(&restored, outer.sink()));
    drop(restored);
    drop(outer);
    assert!(active_sink().is_none());
}

#[test]
fn spawned_thread_starts_without_a_sink() {
    let main = capture();
    std::thread::scope(|scope| {
        scope.spawn(|| {
            assert!(active_sink().is_none());
            let local = capture();
            active_sink()
                .unwrap()
                .borrow_mut()
                .notices
                .push("local ack".to_owned());
            assert_eq!(local.sink().borrow().notices, ["local ack"]);
        });
    });
    assert!(active_sink().unwrap().borrow().notices.is_empty());
    drop(main);
    assert!(active_sink().is_none());
}
