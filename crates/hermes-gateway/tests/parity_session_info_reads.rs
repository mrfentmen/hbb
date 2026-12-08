//! Parity tests for `gateway/session_info_reads.py` @ a6d60ed.
//!
//! Upstream evidence: `tests/gateway/test_session_read_commands.py` asserts a
//! local `slash.exec` `/toolsets` marks this session's toolsets and `/platforms`
//! prints the platform configuration. The owner's handler is not ported yet,
//! so these tests drive the shared report contract directly: `READS` keys,
//! the `None` policy arm, the executor hop, and the `exec` reply's join/trim.

use std::sync::{Arc, Mutex};

use hermes_gateway::session_info_reads::{exec_reply, owner_lines, run_info_read, InfoRead};

#[test]
fn reads_keys_are_exactly_toolsets_and_platforms() {
    assert_eq!(InfoRead::from_name("toolsets"), Some(InfoRead::Toolsets));
    assert_eq!(InfoRead::from_name("platforms"), Some(InfoRead::Platforms));
    assert_eq!(InfoRead::from_name("Toolsets"), None);
    assert_eq!(InfoRead::from_name("cron"), None);
}

#[test]
fn exec_reply_joins_and_strips_only_outer_newlines() {
    let reply = exec_reply(&[
        String::new(),
        "  alpha".to_string(),
        String::new(),
        "  beta  ".to_string(),
        String::new(),
    ]);
    assert_eq!(reply["type"].as_str(), Some("exec"));
    assert_eq!(reply["output"].as_str(), Some("  alpha\n\n  beta  "));
}

#[test]
fn toolsets_read_passes_the_policy_toolsets_or_an_empty_list() {
    let seen = Arc::new(Mutex::new(Vec::<String>::new()));
    let seen2 = Arc::clone(&seen);
    let reply = run_info_read(
        "toolsets",
        Some(vec!["todo".to_string()]),
        move |enabled: &[String]| {
            *seen2.lock().unwrap() = enabled.to_vec();
            vec![
                String::new(),
                "  (*) todo".to_string(),
                String::new(),
            ]
        },
        || vec!["platforms renderer must not run".to_string()],
        false,
    )
    .expect("toolsets is a READS key");
    assert_eq!(*seen.lock().unwrap(), vec!["todo".to_string()]);
    assert_eq!(reply["output"].as_str(), Some("  (*) todo"));

    let seen_none = Arc::new(Mutex::new(vec!["unset".to_string()]));
    let seen_none2 = Arc::clone(&seen_none);
    let reply = run_info_read(
        "toolsets",
        None,
        move |enabled: &[String]| {
            *seen_none2.lock().unwrap() = enabled.to_vec();
            vec!["  web".to_string()]
        },
        || vec![],
        false,
    )
    .expect("toolsets with no policy still renders");
    assert!(seen_none.lock().unwrap().is_empty());
    assert_eq!(reply["output"].as_str(), Some("  web"));
}

#[test]
fn platforms_read_ignores_policy_and_returns_an_exec_reply() {
    let calls = Arc::new(Mutex::new(Vec::<&'static str>::new()));
    let toolsets_calls = Arc::clone(&calls);
    let platforms_calls = Arc::clone(&calls);
    let reply = run_info_read(
        "platforms",
        Some(vec!["todo".to_string()]),
        move |_| {
            toolsets_calls.lock().unwrap().push("toolsets");
            vec![]
        },
        move || {
            platforms_calls.lock().unwrap().push("platforms");
            vec![String::new(), "  Telegram".to_string(), String::new()]
        },
        false,
    )
    .expect("platforms is a READS key");
    assert_eq!(*calls.lock().unwrap(), vec!["platforms"]);
    assert_eq!(reply["type"].as_str(), Some("exec"));
    assert_eq!(reply["output"].as_str(), Some("  Telegram"));
}

#[test]
fn unknown_read_is_not_dispatched() {
    let called = Arc::new(Mutex::new(false));
    let called2 = Arc::clone(&called);
    assert!(run_info_read(
        "cron",
        None,
        move |_| {
            *called2.lock().unwrap() = true;
            vec![]
        },
        || vec![],
        false,
    )
    .is_none());
    assert!(!*called.lock().unwrap());
}

#[test]
fn offload_runs_the_builder_off_the_calling_thread() {
    let worker_id = Arc::new(Mutex::new(None));
    let worker_id2 = Arc::clone(&worker_id);
    let reply = owner_lines(
        Box::new(move || {
            *worker_id2.lock().unwrap() = Some(std::thread::current().id());
            vec!["  from worker".to_string()]
        }),
        true,
    );
    assert_ne!(*worker_id.lock().unwrap(), Some(std::thread::current().id()));
    assert_eq!(reply["output"].as_str(), Some("  from worker"));

    let direct = owner_lines(Box::new(|| vec!["  inline".to_string()]), false);
    assert_eq!(direct["output"].as_str(), Some("  inline"));
}
