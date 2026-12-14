//! Rust parity test for `agent/compression_automation.py` @ a6d60ed.
//!
//! Oracle: `tests/agent/prompt_cache_lifecycle/test_review_round_two.py`
//! (`test_the_compaction_hand_off_carries_a_real_miss_to_the_child_session`).
//! The upstream registries and `hermes_cli` migrations are injected as real
//! operations; the assertions are on the child session's state, not on calls
//! to the seams alone.

use hermes_agent::compression_automation::{
    carry_compression_automation, CompressionAutomationTargets,
};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

// TIER: unit — a compaction rotation carries three in-process signals.
// PARITY: agent/compression_automation.py @ a6d60ed
#[test]
fn compaction_hand_off_carries_a_real_miss_to_the_child_session() {
    let calls = RefCell::new(Vec::<&'static str>::new());
    let chains = RefCell::new(HashMap::<String, i64>::new());
    let missed = RefCell::new(HashMap::<String, &'static str>::new());
    let upgraded = RefCell::new(HashSet::<String>::new());

    // Parent has a live bot chain, a keep-alive miss from two real misses,
    // and a 5m -> 1h upgrade. Warming is disabled for the parent session.
    chains.borrow_mut().insert("parent".into(), 2);
    missed.borrow_mut().insert("parent".into(), "route:missed");
    upgraded.borrow_mut().insert("parent".into());

    let carry_chain = |old: &str, new: &str| {
        calls.borrow_mut().push("chain");
        if old.is_empty() || new.is_empty() || old == new {
            return;
        }
        let mut chains = chains.borrow_mut();
        if let Some(state) = chains.remove(old) {
            chains.insert(new.to_string(), state);
        }
    };
    let carry_missed_route = |old: &str, new: &str| {
        calls.borrow_mut().push("missed_route");
        let route = missed.borrow().get(old).copied();
        if let Some(route) = route {
            // Upstream copies the route; it does not remove the parent's.
            missed.borrow_mut().insert(new.to_string(), route);
        }
    };
    let carry_cache_tier = |old: &str, new: &str| {
        calls.borrow_mut().push("tier");
        if upgraded.borrow().contains(old) && !new.is_empty() {
            upgraded.borrow_mut().insert(new.to_string());
        }
    };
    let migrate_goal = |old: &str, new: &str, reason: &str| -> Result<(), String> {
        calls.borrow_mut().push("goal");
        assert_eq!((old, new, reason), ("parent", "child", "compression"));
        Ok(())
    };
    let migrate_heartbeat = |old: &str, new: &str| -> Result<(), String> {
        calls.borrow_mut().push("heartbeat");
        assert_eq!((old, new), ("parent", "child"));
        Ok(())
    };
    let migrate_loop = |old: &str, new: &str, reason: &str| -> Result<(), String> {
        calls.borrow_mut().push("loop");
        assert_eq!((old, new, reason), ("parent", "child", "compression"));
        Ok(())
    };

    let targets = CompressionAutomationTargets {
        carry_chain: &carry_chain,
        carry_missed_route: &carry_missed_route,
        carry_cache_tier: &carry_cache_tier,
        migrate_goal: &migrate_goal,
        migrate_heartbeat: &migrate_heartbeat,
        migrate_loop: &migrate_loop,
    };
    carry_compression_automation("child", "parent", false, &targets);

    assert!(!chains.borrow().contains_key("parent"));
    assert_eq!(chains.borrow().get("child"), Some(&2));
    assert_eq!(missed.borrow().get("child"), Some(&"route:missed"));
    assert_eq!(missed.borrow().get("parent"), Some(&"route:missed"));
    assert!(upgraded.borrow().contains("child"));
    assert_eq!(
        calls.into_inner(),
        vec![
            "chain",
            "missed_route",
            "tier",
            "goal",
            "heartbeat",
            "loop",
        ]
    );
}

// TIER: unit — a runtime session store already moved the sidecars.
// PARITY: agent/compression_automation.py @ a6d60ed (lines 12-15)
#[test]
fn runtime_session_store_skips_sidecar_migrations() {
    let calls = RefCell::new(Vec::<&'static str>::new());

    let carry_chain = |_: &str, _: &str| calls.borrow_mut().push("chain");
    let carry_missed_route = |_: &str, _: &str| calls.borrow_mut().push("missed_route");
    let carry_cache_tier = |_: &str, _: &str| calls.borrow_mut().push("tier");
    let migrate_goal = |_: &str, _: &str, _: &str| -> Result<(), String> {
        calls.borrow_mut().push("goal");
        Ok(())
    };
    let migrate_heartbeat = |_: &str, _: &str| -> Result<(), String> {
        calls.borrow_mut().push("heartbeat");
        Ok(())
    };
    let migrate_loop = |_: &str, _: &str, _: &str| -> Result<(), String> {
        calls.borrow_mut().push("loop");
        Ok(())
    };

    let targets = CompressionAutomationTargets {
        carry_chain: &carry_chain,
        carry_missed_route: &carry_missed_route,
        carry_cache_tier: &carry_cache_tier,
        migrate_goal: &migrate_goal,
        migrate_heartbeat: &migrate_heartbeat,
        migrate_loop: &migrate_loop,
    };
    carry_compression_automation("child", "parent", true, &targets);

    assert_eq!(calls.into_inner(), vec!["chain", "missed_route", "tier"]);
}

// TIER: unit — a failed migration cannot block compression or later sidecars.
// PARITY: agent/compression_automation.py @ a6d60ed (`_swallow` branches)
#[test]
fn sidecar_failures_are_swallowed() {
    let calls = RefCell::new(Vec::<&'static str>::new());

    let carry_chain = |_: &str, _: &str| {};
    let carry_missed_route = |_: &str, _: &str| {};
    let carry_cache_tier = |_: &str, _: &str| {};
    let migrate_goal = |_: &str, _: &str, _: &str| -> Result<(), String> {
        calls.borrow_mut().push("goal");
        Err("goal db busy".to_string())
    };
    let migrate_heartbeat = |_: &str, _: &str| -> Result<(), String> {
        calls.borrow_mut().push("heartbeat");
        Ok(())
    };
    let migrate_loop = |_: &str, _: &str, _: &str| -> Result<(), String> {
        calls.borrow_mut().push("loop");
        Err("loop db busy".to_string())
    };

    let targets = CompressionAutomationTargets {
        carry_chain: &carry_chain,
        carry_missed_route: &carry_missed_route,
        carry_cache_tier: &carry_cache_tier,
        migrate_goal: &migrate_goal,
        migrate_heartbeat: &migrate_heartbeat,
        migrate_loop: &migrate_loop,
    };
    carry_compression_automation("child", "parent", false, &targets);

    assert_eq!(calls.into_inner(), vec!["goal", "heartbeat", "loop"]);
}
