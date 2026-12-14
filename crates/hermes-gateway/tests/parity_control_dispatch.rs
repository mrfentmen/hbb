//! Parity tests for `gateway/control_dispatch.py` @ a6d60ed, mirroring
//! `tests/gateway/test_control_socket_executor_lifetime.py`.
//!
//! Checks deferred to CI (RULES §0.1: agent execution disabled).

use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use hermes_gateway::control_dispatch::{ControlRequestDispatcher, DispatchError};

fn handled_on(raw: &[u8], peer: Option<&str>) -> String {
    let dispatcher = ControlRequestDispatcher::new();
    let name = dispatcher
        .dispatch(
            |_raw, _peer| std::thread::current().name().unwrap_or("").as_bytes().to_vec(),
            raw,
            peer,
        )
        .expect("reply");
    String::from_utf8(name).expect("thread name is utf-8")
}

fn echo(raw: &[u8], peer: Option<&str>) -> (Vec<u8>, Option<String>) {
    let dispatcher = ControlRequestDispatcher::new();
    let seen: Arc<Mutex<Option<(Vec<u8>, Option<String>)>>> = Arc::new(Mutex::new(None));
    let sink = Arc::clone(&seen);
    let out = dispatcher
        .dispatch(
            move |raw, peer| {
                *sink.lock().unwrap() = Some((raw, peer));
                b"ok".to_vec()
            },
            raw,
            peer,
        )
        .expect("reply");
    assert_eq!(out, b"ok".to_vec());
    seen.lock().unwrap().take().expect("handler saw the request")
}

#[test]
fn verb_selects_dedicated_pool_default_handles_the_rest() {
    let hosted = handled_on(&br#"{"protocol":1,"verb":"hosted-producer"}"#[..], None);
    assert!(hosted.starts_with("gateway-hosted-producer_"), "{hosted}");
    let cron = handled_on(&br#"{"verb":"cron-fire"}"#[..], None);
    assert!(cron.starts_with("gateway-cron-fire_"), "{cron}");
    for raw in [
        &br#"{"verb":"identify"}"#[..],
        &br#"{"verb":7}"#[..],
        &br#"[]"#[..],
        &b"\xff"[..],
    ] {
        let name = handled_on(raw, None);
        assert!(name.starts_with("gateway-control_"), "{name} for {raw:?}");
    }
}

#[test]
fn malformed_or_nonstring_verb_still_passes_original_bytes_and_peer() {
    let invalid_utf8 = vec![0xff];
    assert_eq!(echo(&invalid_utf8, None), (invalid_utf8, None));

    let mut deep = vec![b'['; 2000];
    deep.extend(vec![b']'; 2000]);
    assert_eq!(
        echo(&deep, Some("peer-7")),
        (deep, Some("peer-7".to_string()))
    );

    // Scheduling is not authorization: the dispatcher never parses params.
    let nonstring = br#"{"verb":7,"params":{"secret":"do-not-parse"}}"#;
    let (got, who) = echo(&nonstring[..], Some("p"));
    assert_eq!(got, nonstring.to_vec());
    assert_eq!(who.as_deref(), Some("p"));
}

#[test]
fn busy_producer_pool_does_not_block_a_control_reply() {
    let dispatcher = Arc::new(ControlRequestDispatcher::with_max_workers(1));
    let (entered_tx, entered_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel::<()>();
    let producer_dispatcher = Arc::clone(&dispatcher);
    let producer = std::thread::spawn(move || {
        producer_dispatcher.dispatch(
            move |_raw, _peer| {
                let _ = entered_tx.send(());
                let _ = release_rx.recv_timeout(Duration::from_secs(10));
                b"producer done".to_vec()
            },
            br#"{"verb":"hosted-producer"}"#,
            None,
        )
    });
    entered_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("producer handler entered");

    let (reply_tx, reply_rx) = mpsc::channel();
    let control_dispatcher = Arc::clone(&dispatcher);
    std::thread::spawn(move || {
        let _ = reply_tx.send(control_dispatcher.dispatch(
            |_raw, _peer| b"alive".to_vec(),
            br#"{"verb":"identify"}"#,
            None,
        ));
    });
    let reply = reply_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("control reply must not wait on the producer pool");
    assert_eq!(reply.unwrap(), b"alive".to_vec());

    let _ = release_tx.send(());
    assert_eq!(
        producer.join().expect("producer thread").unwrap(),
        b"producer done".to_vec()
    );
}

#[test]
fn close_cancels_queued_jobs_but_completes_the_running_handler() {
    let dispatcher = ControlRequestDispatcher::with_max_workers(1);
    let (entered_tx, entered_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel::<()>();
    let calls = Arc::new(Mutex::new(Vec::new()));

    let first_calls = Arc::clone(&calls);
    let running = dispatcher
        .submit(
            move |raw, _peer| {
                first_calls.lock().unwrap().push(raw);
                let _ = entered_tx.send(());
                let _ = release_rx.recv_timeout(Duration::from_secs(10));
                b"done".to_vec()
            },
            b"first",
            None,
        )
        .expect("submit running job");
    entered_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("first handler running");

    let second_calls = Arc::clone(&calls);
    let queued = dispatcher
        .submit(
            move |raw, _peer| {
                second_calls.lock().unwrap().push(raw);
                b"must never run".to_vec()
            },
            b"second",
            None,
        )
        .expect("submit queued job");

    dispatcher.close();
    assert_eq!(queued.join(), Err(DispatchError::Closed));
    let _ = release_tx.send(());
    assert_eq!(running.join().unwrap(), b"done".to_vec());
    assert_eq!(*calls.lock().unwrap(), vec![b"first".to_vec()]);
}

#[test]
fn closed_dispatcher_needs_a_fresh_instance_like_a_restarted_listener() {
    let first = ControlRequestDispatcher::new();
    assert_eq!(
        first
            .dispatch(|_, _| b"ok".to_vec(), br#"{"verb":"identify"}"#, None)
            .unwrap(),
        b"ok".to_vec()
    );
    first.close();
    assert_eq!(
        first.dispatch(|raw, _peer| raw, b"identify", None),
        Err(DispatchError::Closed)
    );
    let restarted = ControlRequestDispatcher::new();
    assert_eq!(
        restarted
            .dispatch(|_, _| b"ok".to_vec(), br#"{"verb":"identify"}"#, None)
            .unwrap(),
        b"ok".to_vec()
    );
}

#[test]
fn handler_panic_reaches_caller_without_killing_the_pool() {
    let dispatcher = ControlRequestDispatcher::with_max_workers(1);
    assert_eq!(
        dispatcher.dispatch(
            |_raw: Vec<u8>, _peer: Option<String>| -> Vec<u8> { panic!("handler failure") },
            b"{}",
            None,
        ),
        Err(DispatchError::HandlerPanic),
    );
    assert_eq!(
        dispatcher.dispatch(|_, _| b"alive".to_vec(), b"{}", None).unwrap(),
        b"alive".to_vec()
    );
}
