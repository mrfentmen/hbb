//! Parity tests for `gateway/run_restored_delivery.py` @ a6d60ed.
//!
//! Upstream has no dedicated test module; these cases follow the observable
//! contract of `resume_pending_candidates` and its callers in `run_startup.py`
//! and `tests/gateway/test_restart_resume_pending.py`.

use std::cell::Cell;

use hermes_gateway::run_restored_delivery::{
    resume_pending_candidates, RestartLoopGuardConfig, ResumeEntry, SessionOrigin, RELAY,
};

fn entry(
    session_key: &str,
    resume_pending: bool,
    suspended: bool,
    platform: Option<&str>,
    reason: Option<&str>,
) -> ResumeEntry {
    ResumeEntry {
        session_key: session_key.to_string(),
        resume_pending,
        suspended,
        origin: platform.map(|platform| SessionOrigin {
            platform: platform.to_string(),
        }),
        resume_reason: reason.map(ToString::to_string),
    }
}

fn config() -> RestartLoopGuardConfig {
    RestartLoopGuardConfig {
        max_restarts: 3,
        window_seconds: 60,
        max_gap_seconds: 300,
    }
}

fn keys(entries: Option<Vec<ResumeEntry>>) -> Vec<String> {
    entries
        .unwrap()
        .into_iter()
        .map(|entry| entry.session_key)
        .collect()
}

#[test]
fn selects_only_pending_auto_resume_entries_with_origin() {
    let snapshot = || {
        Ok::<_, &'static str>(vec![
            entry("pending", true, false, Some("telegram"), Some("restart_interrupted")),
            entry("not-pending", false, false, Some("telegram"), Some("restart_interrupted")),
            entry("suspended", true, true, Some("telegram"), Some("restart_interrupted")),
            entry("no-origin", true, false, None, Some("shutdown_timeout")),
            entry("other-reason", true, false, Some("telegram"), Some("manual")),
            entry("no-reason", true, false, Some("telegram"), None),
            entry("timeout", true, false, Some("discord"), Some("restart_timeout")),
        ])
    };
    let guard_calls = Cell::new(0);
    let seen_config = Cell::new(None);

    let candidates = resume_pending_candidates(
        snapshot,
        None,
        None,
        || {
            guard_calls.set(guard_calls.get() + 1);
            Ok::<_, &'static str>(config())
        },
        |cfg| {
            seen_config.set(Some(cfg));
            Ok::<_, &'static str>(false)
        },
    );

    assert_eq!(keys(candidates), ["pending", "timeout"]);
    assert_eq!(guard_calls.get(), 1);
    assert_eq!(seen_config.get(), Some(config()));
}

#[test]
fn platform_filter_selects_matching_origin_only() {
    let snapshot = || {
        Ok::<_, &'static str>(vec![
            entry("tg", true, false, Some("telegram"), Some("restart_interrupted")),
            entry("dc", true, false, Some("discord"), Some("restart_interrupted")),
        ])
    };

    let candidates = resume_pending_candidates(
        snapshot,
        Some("telegram"),
        None,
        || Ok::<_, &'static str>(config()),
        |_| Ok::<_, &'static str>(false),
    );
    assert_eq!(keys(candidates), ["tg"]);
}

#[test]
fn relay_filter_accepts_fronted_platforms() {
    let snapshot = || {
        Ok::<_, &'static str>(vec![
            entry("relay", true, false, Some(RELAY), Some("restart_interrupted")),
            entry("fronted", true, false, Some("telegram"), Some("restart_interrupted")),
            entry("other", true, false, Some("discord"), Some("restart_interrupted")),
        ])
    };
    let fronts = |platform: &str| Ok::<_, &'static str>(platform == "telegram");

    let candidates = resume_pending_candidates(
        snapshot,
        Some(RELAY),
        Some(&fronts),
        || Ok::<_, &'static str>(config()),
        |_| Ok::<_, &'static str>(false),
    );
    assert_eq!(keys(candidates), ["relay", "fronted"]);
}

#[test]
fn relay_filter_without_relay_adapter_keeps_only_relay_entries() {
    let snapshot = || {
        Ok::<_, &'static str>(vec![
            entry("relay", true, false, Some(RELAY), Some("restart_interrupted")),
            entry("telegram", true, false, Some("telegram"), Some("restart_interrupted")),
        ])
    };

    let candidates = resume_pending_candidates(
        snapshot,
        Some(RELAY),
        None,
        || Ok::<_, &'static str>(config()),
        |_| Ok::<_, &'static str>(false),
    );
    assert_eq!(keys(candidates), ["relay"]);
}

#[test]
fn fronts_is_not_consulted_for_other_platforms() {
    let calls = Cell::new(0);
    let fronts = |platform: &str| {
        calls.set(calls.get() + 1);
        Ok::<_, &'static str>(platform == "telegram")
    };
    let snapshot = || {
        Ok::<_, &'static str>(vec![entry(
            "tg",
            true,
            false,
            Some("telegram"),
            Some("restart_interrupted"),
        )])
    };

    let candidates = resume_pending_candidates(
        snapshot,
        Some("telegram"),
        Some(&fronts),
        || Ok::<_, &'static str>(config()),
        |_| Ok::<_, &'static str>(false),
    );
    assert_eq!(keys(candidates), ["tg"]);
    assert_eq!(calls.get(), 0);
}

#[test]
fn enumeration_failure_returns_none_without_consulting_guard() {
    let guard_calls = Cell::new(0);
    let candidates = resume_pending_candidates(
        || Err::<Vec<ResumeEntry>, &'static str>("store read failed"),
        None,
        None,
        || {
            guard_calls.set(guard_calls.get() + 1);
            Ok::<_, &'static str>(config())
        },
        |_| {
            guard_calls.set(guard_calls.get() + 1);
            Ok::<_, &'static str>(false)
        },
    );

    assert!(candidates.is_none());
    assert_eq!(guard_calls.get(), 0);
}

#[test]
fn fronts_failure_returns_none_like_enumeration_failure() {
    let guard_calls = Cell::new(0);
    let fronts = |_platform: &str| Err::<bool, &'static str>("fronts failed");
    let snapshot = || {
        Ok::<_, &'static str>(vec![entry(
            "tg",
            true,
            false,
            Some("telegram"),
            Some("restart_interrupted"),
        )])
    };

    let candidates = resume_pending_candidates(
        snapshot,
        Some(RELAY),
        Some(&fronts),
        || {
            guard_calls.set(guard_calls.get() + 1);
            Ok::<_, &'static str>(config())
        },
        |_| Ok::<_, &'static str>(false),
    );

    assert!(candidates.is_none());
    assert_eq!(guard_calls.get(), 0);
}

#[test]
fn tripped_guard_suppresses_candidates() {
    let seen_config = Cell::new(None);
    let snapshot = || {
        Ok::<_, &'static str>(vec![entry(
            "tg",
            true,
            false,
            Some("telegram"),
            Some("restart_interrupted"),
        )])
    };

    let candidates = resume_pending_candidates(
        snapshot,
        None,
        None,
        || Ok::<_, &'static str>(config()),
        |cfg| {
            seen_config.set(Some(cfg));
            Ok::<_, &'static str>(true)
        },
    );

    assert!(candidates.is_none());
    assert_eq!(seen_config.get(), Some(config()));
}

#[test]
fn guard_failures_fail_open() {
    let snapshot = || {
        Ok::<_, &'static str>(vec![entry(
            "tg",
            true,
            false,
            Some("telegram"),
            Some("restart_interrupted"),
        )])
    };
    let check_calls = Cell::new(0);

    let config_failed = resume_pending_candidates(
        snapshot,
        None,
        None,
        || Err::<RestartLoopGuardConfig, &'static str>("config failed"),
        |_| {
            check_calls.set(check_calls.get() + 1);
            Ok::<_, &'static str>(false)
        },
    );
    assert_eq!(keys(config_failed), ["tg"]);
    assert_eq!(check_calls.get(), 0);

    let check_failed = resume_pending_candidates(
        snapshot,
        None,
        None,
        || Ok::<_, &'static str>(config()),
        |_| Err::<bool, &'static str>("guard failed"),
    );
    assert_eq!(keys(check_failed), ["tg"]);
}

#[test]
fn empty_candidates_never_consult_guard() {
    let guard_calls = Cell::new(0);
    let candidates = resume_pending_candidates(
        || Ok::<_, &'static str>(Vec::new()),
        None,
        None,
        || {
            guard_calls.set(guard_calls.get() + 1);
            Ok::<_, &'static str>(config())
        },
        |_| {
            guard_calls.set(guard_calls.get() + 1);
            Ok::<_, &'static str>(false)
        },
    );

    assert!(candidates.unwrap().is_empty());
    assert_eq!(guard_calls.get(), 0);
}
