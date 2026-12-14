//! Parity oracles for tools.mcp.costs, mirroring upstream
//! tests/tools/mcp/test_mcp_tool_costs.py @ a6d60ed.
//!
//! Upstream handler/gateway/cron cases need unported lanes (handlers,
//! approval, gateway session vars, cron scheduler, plugin loader) and are
//! pinned here at the costs-module seam instead: the same sentences, tallies,
//! rotations, run isolation, rekeys, and prompt-slot serialization the
//! handlers consume. Error assertions keep the upstream `match` substrings
//! verbatim.
//!
//! Evidence tier: unit. Command: cargo test -p hermes-tools --test parity_mcp_costs
//! (deferred — agent execution disabled).

use std::sync::Mutex;

use hermes_tools::mcp_costs::{
    bind_run, config_cost_policy, parse_cost_policy, pending_charge, rekey_unscoped,
    reset_for_tests, set_server_cost_policy, transfer_session, unbind_run, unknown_cost_keys,
    Charge, CostPolicy, PolicyKey, ToolCost,
};
use serde_json::json;

// Spend tallies, prompt slots, policies, the multiplexing move, and the run
// key are process-global; serialize the tests that touch them.
static TEST_LOCK: Mutex<()> = Mutex::new(());

fn costed_policy() -> CostPolicy {
    let costs = json!({
        "paid_render": 40,
        "batch": {"credits": [5, 20], "note": "per item"}
    });
    let spend = json!(100);
    parse_cost_policy(
        Some(&costs),
        Some(&spend),
        None,
        "MCP server 'srv'",
    )
    .expect("valid policy")
    .expect("policy is some")
}

fn chat_charge(policy: &CostPolicy, tool: &str, chat: &str) -> Charge {
    let cost = policy.costs.get(tool).unwrap().clone();
    Charge {
        key: (
            PolicyKey::Bare("srv".to_string()),
            chat.to_string(),
        ),
        server: "srv".to_string(),
        tool: tool.to_string(),
        cost,
        policy: policy.clone(),
    }
}

#[test]
fn parses_valid_policy_and_none_without_positive_cost() {
    let _guard = TEST_LOCK.lock().unwrap();
    reset_for_tests();

    let policy = costed_policy();
    assert_eq!(policy.limit, 100.0);
    assert_eq!(policy.unit, "credits");
    assert_eq!(policy.costs.len(), 2);
    let paid = &policy.costs["paid_render"];
    assert_eq!(paid.low, 40.0);
    assert_eq!(paid.high, 40.0);
    assert_eq!(paid.note, "");
    let batch = &policy.costs["batch"];
    assert_eq!(batch.low, 5.0);
    assert_eq!(batch.high, 20.0);
    assert_eq!(batch.note, "per item");

    // All-zero table and empty table declare no cost: None (a limit alone
    // has nothing to count).
    let zero = json!({"free": 0});
    let limit = json!(100);
    assert!(parse_cost_policy(Some(&zero), Some(&limit), None, "MCP server 'srv'")
        .unwrap()
        .is_none());
    let empty = json!({});
    assert!(parse_cost_policy(Some(&empty), Some(&limit), None, "MCP server 'srv'")
        .unwrap()
        .is_none());
    assert!(parse_cost_policy(None, Some(&limit), None, "MCP server 'srv'")
        .unwrap()
        .is_none());
    assert!(parse_cost_policy(None, None, None, "MCP server 'srv'")
        .unwrap()
        .is_none());
}

#[test]
fn rejects_malformed_declarations_with_named_errors() {
    let _guard = TEST_LOCK.lock().unwrap();
    reset_for_tests();
    let where_ = "MCP server 'srv'";

    // Costs must be an object.
    let not_object = json!([]);
    let err = parse_cost_policy(Some(&not_object), None, None, where_).unwrap_err();
    assert!(err.contains("costs must be an object mapping MCP tool names to costs"), "{err}");
    assert!(err.contains(where_), "{err}");

    // Keys must be non-empty tool names.
    let empty_key = json!({"": 1});
    let err = parse_cost_policy(Some(&empty_key), None, None, where_).unwrap_err();
    assert!(err.contains("costs keys must be non-empty MCP tool names"), "{err}");

    // Negative and boolean costs are not numbers.
    let negative = json!({"paid_render": -1});
    let err = parse_cost_policy(Some(&negative), None, None, where_).unwrap_err();
    assert!(err.contains("cost of 'paid_render' must be a non-negative number"), "{err}");
    let boolean = json!({"x": true});
    let err = parse_cost_policy(Some(&boolean), None, None, where_).unwrap_err();
    assert!(err.contains("must be a non-negative number"), "{err}");

    // Dict form requires exactly {credits, note}.
    let missing_credits = json!({"x": {"note": "hi"}});
    let err = parse_cost_policy(Some(&missing_credits), None, None, where_).unwrap_err();
    assert!(err.contains("must be a number, [min, max]"), "{err}");
    let extra_key = json!({"x": {"credits": 1, "future": 1}});
    let err = parse_cost_policy(Some(&extra_key), None, None, where_).unwrap_err();
    assert!(err.contains("must be a number, [min, max]"), "{err}");

    // Note must be a string.
    let bad_note = json!({"x": {"credits": 1, "note": 1}});
    let err = parse_cost_policy(Some(&bad_note), None, None, where_).unwrap_err();
    assert!(err.contains("note must be a string"), "{err}");

    // Ranges need exactly [min, max] with min <= max.
    let bad_len = json!({"x": [1, 2, 3]});
    let err = parse_cost_policy(Some(&bad_len), None, None, where_).unwrap_err();
    assert!(err.contains("range must be [min, max]"), "{err}");
    let inverted = json!({"x": [20, 5]});
    let err = parse_cost_policy(Some(&inverted), None, None, where_).unwrap_err();
    assert!(err.contains("min <= max"), "{err}");

    // spend_limit must be a non-negative number.
    let costs = json!({"x": 1});
    let bad_limit = json!("lots");
    let err =
        parse_cost_policy(Some(&costs), Some(&bad_limit), None, where_).unwrap_err();
    assert!(err.contains("spend_limit must be a non-negative number"), "{err}");
    let neg_limit = json!(-5);
    let err = parse_cost_policy(Some(&costs), Some(&neg_limit), None, where_).unwrap_err();
    assert!(err.contains("spend_limit must be a non-negative number"), "{err}");

    // cost_unit must be a short non-empty label.
    let empty_unit = json!("");
    let err = parse_cost_policy(Some(&costs), None, Some(&empty_unit), where_).unwrap_err();
    assert!(err.contains("cost_unit must be a short non-empty label"), "{err}");
    let long_unit = json!("x".repeat(33));
    let err = parse_cost_policy(Some(&costs), None, Some(&long_unit), where_).unwrap_err();
    assert!(err.contains("cost_unit must be a short non-empty label"), "{err}");
    let num_unit = json!(1);
    let err = parse_cost_policy(Some(&costs), None, Some(&num_unit), where_).unwrap_err();
    assert!(err.contains("cost_unit must be a short non-empty label"), "{err}");

    // A custom unit sticks (and strips).
    let unit = json!(" token ");
    let policy = parse_cost_policy(Some(&costs), None, Some(&unit), where_)
        .unwrap()
        .unwrap();
    assert_eq!(policy.unit, "token");
}

#[test]
fn config_cost_policy_reads_native_keys() {
    let _guard = TEST_LOCK.lock().unwrap();
    reset_for_tests();

    let config = json!({"tool_costs": {"paid_render": 40}, "spend_limit": 100});
    let policy = config_cost_policy("srv", Some(&config))
        .unwrap()
        .expect("policy");
    assert_eq!(policy.limit, 100.0);
    assert_eq!(policy.unit, "credits");
    assert_eq!(policy.costs["paid_render"].high, 40.0);

    assert!(config_cost_policy("srv", None).unwrap().is_none());
    assert!(config_cost_policy("srv", Some(&json!({}))).unwrap().is_none());

    let bad = json!({"command": "x", "spend_limit": "lots"});
    let err = config_cost_policy("srv", Some(&bad)).unwrap_err();
    assert!(err.contains("MCP server 'srv'"), "{err}");
    assert!(err.contains("spend_limit must be a non-negative number"), "{err}");
}

#[test]
fn sentences_match_upstream_wording() {
    let _guard = TEST_LOCK.lock().unwrap();
    reset_for_tests();
    let policy = costed_policy();

    let paid = chat_charge(&policy, "paid_render", "chat-a");
    assert_eq!(paid.cost_sentence(), "Costs about 40 credits.");
    let batch = chat_charge(&policy, "batch", "chat-a");
    assert_eq!(batch.cost_sentence(), "Costs 5-20 credits (per item).");

    assert_eq!(
        paid.spend_sentence(0.0),
        "Spend limit for this chat on 'srv': 100 credits."
    );
    assert_eq!(
        paid.spend_sentence(40.0),
        "This chat has used about 40 credits on 'srv' (limit 100)."
    );
    assert_eq!(
        paid.lines(40.0),
        vec![
            "Costs about 40 credits.".to_string(),
            "This chat has used about 40 credits on 'srv' (limit 100).".to_string(),
        ]
    );
    assert_eq!(
        paid.refusal(80.0),
        "MCP tool 'paid_render' on server 'srv' was NOT run: this chat has used about 80 credits on 'srv' and its spend limit is 100 credits. This call (about 40 credits) needed an explicit approval and did not get one. Do not retry; tell the user the spend limit was reached."
    );

    // Singular, separators, and decimals pin `_fmt`/`_qty` exactly.
    let one = Charge {
        key: (PolicyKey::Bare("srv".to_string()), "c".to_string()),
        server: "srv".to_string(),
        tool: "t".to_string(),
        cost: ToolCost {
            low: 1.0,
            high: 1.0,
            note: String::new(),
        },
        policy: policy.clone(),
    };
    assert_eq!(one.cost_sentence(), "Costs about 1 credit.");
    let thousand = Charge {
        cost: ToolCost {
            low: 1000.0,
            high: 1000.0,
            note: String::new(),
        },
        ..one.clone()
    };
    assert_eq!(thousand.cost_sentence(), "Costs about 1,000 credits.");
    let decimal = Charge {
        cost: ToolCost {
            low: 5.5,
            high: 5.5,
            note: String::new(),
        },
        ..one.clone()
    };
    assert_eq!(decimal.cost_sentence(), "Costs about 5.5 credits.");

    // No limit: nothing spent renders nothing; spend renders without a cap.
    let free_policy = CostPolicy {
        costs: policy.costs.clone(),
        limit: 0.0,
        unit: policy.unit.clone(),
    };
    let free_charge = Charge {
        policy: free_policy,
        ..paid.clone()
    };
    assert_eq!(free_charge.spend_sentence(0.0), "");
    assert_eq!(
        free_charge.spend_sentence(40.0),
        "This chat has used about 40 credits on 'srv'."
    );
    assert_eq!(free_charge.lines(0.0), vec!["Costs about 40 credits.".to_string()]);
}

#[test]
fn tally_books_only_dispatched_costs() {
    let _guard = TEST_LOCK.lock().unwrap();
    reset_for_tests();
    let mut costs = costed_policy().costs;
    costs.insert(
        "free_status".to_string(),
        ToolCost {
            low: 0.0,
            high: 0.0,
            note: String::new(),
        },
    );
    let policy = CostPolicy {
        costs,
        limit: 100.0,
        unit: "credits".to_string(),
    };
    set_server_cost_policy(PolicyKey::Bare("srv".to_string()), policy);

    // Undeclared and zero-cost tools never reach a tally.
    assert!(pending_charge(PolicyKey::Bare("srv".to_string()), "srv", "missing", "chat-a").is_none());
    assert!(pending_charge(PolicyKey::Bare("srv".to_string()), "srv", "free_status", "chat-a").is_none());

    // Unknown server has no policy.
    assert!(pending_charge(PolicyKey::Bare("nope".to_string()), "nope", "paid_render", "chat-a").is_none());

    let paid = pending_charge(PolicyKey::Bare("srv".to_string()), "srv", "paid_render", "chat-b")
        .expect("charge");
    assert_eq!(paid.spent(), 0.0);
    assert!(!paid.over_limit(60.0));
    assert!(paid.over_limit(80.0));

    // Reserve books within the limit and refuses past it without booking.
    assert_eq!(paid.reserve_within_limit(), (true, 0.0));
    assert_eq!(paid.spent(), 40.0);
    assert_eq!(paid.reserve_within_limit(), (true, 40.0));
    assert_eq!(paid.spent(), 80.0);
    assert_eq!(paid.reserve_within_limit(), (false, 80.0));
    assert_eq!(paid.spent(), 80.0);

    // A declined call adds nothing: refund walks back one booking at a time.
    paid.refund();
    assert_eq!(paid.spent(), 40.0);
    paid.refund();
    assert_eq!(paid.spent(), 0.0);
    paid.refund();
    assert_eq!(paid.spent(), 0.0);

    // No limit never blocks.
    let unlimited = Charge {
        policy: CostPolicy {
            costs: Default::default(),
            limit: 0.0,
            unit: "credits".to_string(),
        },
        ..paid.clone()
    };
    assert!(!unlimited.over_limit(10_000.0));
    assert_eq!(unlimited.reserve_within_limit(), (true, 0.0));
}

#[test]
fn chats_and_profiles_never_share_a_tally() {
    let _guard = TEST_LOCK.lock().unwrap();
    reset_for_tests();
    let policy = costed_policy();
    set_server_cost_policy(PolicyKey::Bare("srv".to_string()), policy.clone());

    for _ in 0..2 {
        pending_charge(PolicyKey::Bare("srv".to_string()), "srv", "paid_render", "chat-a")
            .unwrap()
            .book();
    }
    let at_limit = pending_charge(PolicyKey::Bare("srv".to_string()), "srv", "paid_render", "chat-a").unwrap();
    assert_eq!(at_limit.spent(), 80.0);
    assert!(at_limit.over_limit(at_limit.spent()));
    let other_chat = pending_charge(PolicyKey::Bare("srv".to_string()), "srv", "paid_render", "chat-b").unwrap();
    assert_eq!(other_chat.spent(), 0.0);
    assert!(!other_chat.over_limit(other_chat.spent()));

    // Two profiles in one multiplexed process carry separate tallies.
    set_server_cost_policy(
        PolicyKey::Scoped("profile-a".to_string(), "srv".to_string()),
        policy.clone(),
    );
    set_server_cost_policy(
        PolicyKey::Scoped("profile-b".to_string(), "srv".to_string()),
        policy.clone(),
    );
    let a = pending_charge(
        PolicyKey::Scoped("profile-a".to_string(), "srv".to_string()),
        "srv",
        "paid_render",
        "chat-a",
    )
    .unwrap();
    let b = pending_charge(
        PolicyKey::Scoped("profile-b".to_string(), "srv".to_string()),
        "srv",
        "paid_render",
        "chat-a",
    )
    .unwrap();
    a.book();
    assert_eq!(a.spent(), 40.0);
    assert_eq!(b.spent(), 0.0);
}

#[test]
fn in_flight_charge_follows_rekey_to_scoped_key() {
    let _guard = TEST_LOCK.lock().unwrap();
    reset_for_tests();
    let policy = costed_policy();
    set_server_cost_policy(PolicyKey::Bare("srv".to_string()), policy);

    for _ in 0..2 {
        pending_charge(PolicyKey::Bare("srv".to_string()), "srv", "paid_render", "chat-a")
            .unwrap()
            .book();
    }
    let in_flight =
        pending_charge(PolicyKey::Bare("srv".to_string()), "srv", "paid_render", "chat-a").unwrap();
    assert_eq!(in_flight.spent(), 80.0);
    rekey_unscoped("launch");
    in_flight.book();
    // The charge built before the move resolves to the moved key too.
    assert_eq!(in_flight.spent(), 120.0);
}

#[test]
fn transfer_session_moves_totals() {
    let _guard = TEST_LOCK.lock().unwrap();
    reset_for_tests();
    let policy = costed_policy();
    set_server_cost_policy(PolicyKey::Bare("srv".to_string()), policy);

    for _ in 0..2 {
        pending_charge(PolicyKey::Bare("srv".to_string()), "srv", "paid_render", "parent")
            .unwrap()
            .book();
    }
    // No-ops never touch the tally.
    transfer_session("", "child");
    transfer_session("parent", "parent");
    transfer_session("parent", "");
    assert_eq!(
        pending_charge(PolicyKey::Bare("srv".to_string()), "srv", "paid_render", "parent")
            .unwrap()
            .spent(),
        80.0
    );

    transfer_session("parent", "child");
    assert_eq!(
        pending_charge(PolicyKey::Bare("srv".to_string()), "srv", "paid_render", "child")
            .unwrap()
            .spent(),
        80.0
    );
    assert_eq!(
        pending_charge(PolicyKey::Bare("srv".to_string()), "srv", "paid_render", "parent")
            .unwrap()
            .spent(),
        0.0
    );

    // An existing child total sums with the moved one.
    pending_charge(PolicyKey::Bare("srv".to_string()), "srv", "paid_render", "parent")
        .unwrap()
        .book();
    transfer_session("parent", "child");
    assert_eq!(
        pending_charge(PolicyKey::Bare("srv".to_string()), "srv", "paid_render", "child")
            .unwrap()
            .spent(),
        120.0
    );
}

#[test]
fn run_key_isolates_cron_runs() {
    let _guard = TEST_LOCK.lock().unwrap();
    reset_for_tests();
    let policy = costed_policy();
    set_server_cost_policy(PolicyKey::Bare("srv".to_string()), policy);

    // A cron run has no chat (`""`); each bound run gets its own tally.
    let token = bind_run("run-1");
    let first =
        pending_charge(PolicyKey::Bare("srv".to_string()), "srv", "paid_render", "").unwrap();
    assert_eq!(first.key.1, "run-1");
    // While bound, the run key wins over any chat session.
    let shadowed =
        pending_charge(PolicyKey::Bare("srv".to_string()), "srv", "paid_render", "chat-a").unwrap();
    assert_eq!(shadowed.key.1, "run-1");
    for _ in 0..2 {
        pending_charge(PolicyKey::Bare("srv".to_string()), "srv", "paid_render", "").unwrap().book();
    }
    assert_eq!(first.spent(), 80.0);
    unbind_run(token);

    let token = bind_run("run-2");
    let second =
        pending_charge(PolicyKey::Bare("srv".to_string()), "srv", "paid_render", "").unwrap();
    assert_eq!(second.key.1, "run-2");
    assert_eq!(second.spent(), 0.0);
    unbind_run(token);

    // Unbound again, the chat session applies.
    let chat =
        pending_charge(PolicyKey::Bare("srv".to_string()), "srv", "paid_render", "chat-a").unwrap();
    assert_eq!(chat.key.1, "chat-a");
    assert_eq!(chat.spent(), 0.0);
}

#[test]
fn unknown_cost_keys_names_typos_sorted() {
    let _guard = TEST_LOCK.lock().unwrap();
    reset_for_tests();

    assert!(unknown_cost_keys(None, &["a".to_string()]).is_empty());
    let policy = costed_policy();
    assert!(unknown_cost_keys(Some(&policy), &[]).is_empty());
    assert_eq!(
        unknown_cost_keys(
            Some(&policy),
            &[
                "paid_render".to_string(),
                "batch".to_string(),
                "free_status".to_string()
            ]
        ),
        Vec::<String>::new()
    );

    let typo = json!({"paid_render": 1, "mcp_srv_typo": 3});
    let policy = parse_cost_policy(Some(&typo), None, None, "MCP server 'srv'")
        .unwrap()
        .unwrap();
    assert_eq!(
        unknown_cost_keys(
            Some(&policy),
            &[
                "paid_render".to_string(),
                "batch".to_string(),
                "free_status".to_string()
            ]
        ),
        vec!["mcp_srv_typo".to_string()]
    );

    let two = json!({"z": 1, "a": 1});
    let policy = parse_cost_policy(Some(&two), None, None, "MCP server 'srv'")
        .unwrap()
        .unwrap();
    assert_eq!(
        unknown_cost_keys(Some(&policy), &["other".to_string()]),
        vec!["a".to_string(), "z".to_string()]
    );
}

#[test]
fn asking_serializes_parallel_charges() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    let _guard = TEST_LOCK.lock().unwrap();
    reset_for_tests();
    let policy = costed_policy();
    set_server_cost_policy(PolicyKey::Bare("srv".to_string()), policy);
    // Two parallel over-limit calls book 80 of 100 first, so both contend
    // for the same budget-prompt slot.
    for _ in 0..2 {
        pending_charge(PolicyKey::Bare("srv".to_string()), "srv", "paid_render", "chat-a")
            .unwrap()
            .book();
    }
    let charge =
        pending_charge(PolicyKey::Bare("srv".to_string()), "srv", "paid_render", "chat-a").unwrap();
    assert!(charge.over_limit(charge.spent()));
    let charge = Arc::new(charge);
    let open = Arc::new(AtomicUsize::new(0));
    let peak = Arc::new(AtomicUsize::new(0));
    let done = Arc::new(AtomicUsize::new(0));

    let threads: Vec<_> = (0..2)
        .map(|_| {
            let charge = Arc::clone(&charge);
            let open = Arc::clone(&open);
            let peak = Arc::clone(&peak);
            let done = Arc::clone(&done);
            std::thread::spawn(move || {
                let _slot = charge.asking();
                let now = open.fetch_add(1, Ordering::SeqCst) + 1;
                peak.fetch_max(now, Ordering::SeqCst);
                std::thread::sleep(std::time::Duration::from_millis(50));
                open.fetch_sub(1, Ordering::SeqCst);
                done.fetch_add(1, Ordering::SeqCst);
            })
        })
        .collect();
    for thread in threads {
        thread.join().expect("worker");
    }
    assert_eq!(done.load(Ordering::SeqCst), 2);
    assert_eq!(peak.load(Ordering::SeqCst), 1, "prompts must serialize");
    // Neither worker booked: the slot only serializes asking.
    assert_eq!(charge.spent(), 80.0);
}
