//! Parity oracles for `tools/setup_beat_tool.py` @ a6d60ed, mirroring
//! `tests/tools/test_setup_beat_tool.py` (card round-trips through the
//! inline executor with a real session store and a fake card answer) and the
//! skill-naming half of `tests/tools/test_setup_beat_plugin_skills.py`.
//!
//! The flow, record store, text, connectors, plugins, and skills modules are
//! separate ledger rows, so they arrive here as scripted doubles behind the
//! driver's explicit inputs. Every assertion targets the tool layer's own
//! observable behavior: beat validation, the exact error strings it owns,
//! the payload it shows the desktop, and how it maps replies to events.

use std::sync::{Arc, Mutex};

use serde_json::{json, Value};

use hermes_tools::registry::registry;
use hermes_tools::setup_beat_tool::{
    beat_card, direct_event, register_setup_beat, render_result, reply_event, setup_beat,
    suggest_from, unlisted_suggestions, BeatEvent, BeatStore, BeatUi, Step, BEATS,
};

fn parse(raw: &str) -> Value {
    serde_json::from_str(raw).unwrap()
}

fn record(active: bool) -> Value {
    json!({
        "phase": if active { "onboarding" } else { "complete" },
        "beats": {"name": "pending", "theme": "pending"},
        "waiting": null,
        "picks": {},
        "facts": {"locale": "en"},
    })
}

fn step(result: Value, reminder_key: &str) -> Step {
    Step {
        record: record(true),
        result,
        reminder_key: reminder_key.to_string(),
    }
}

struct FakeStore {
    record: Option<Value>,
    active: bool,
    next: Option<String>,
    advance_fn: Box<dyn Fn(&BeatEvent) -> Step + Send + Sync>,
    seen: Mutex<Vec<BeatEvent>>,
}

impl FakeStore {
    fn with_record(
        record: Option<Value>,
        active: bool,
        next: Option<String>,
        advance_fn: impl Fn(&BeatEvent) -> Step + Send + Sync + 'static,
    ) -> Self {
        Self {
            record,
            active,
            next,
            advance_fn: Box::new(advance_fn),
            seen: Mutex::new(Vec::new()),
        }
    }
}

impl BeatStore for FakeStore {
    fn load(&self, _session_id: &str) -> Option<Value> {
        self.record.clone()
    }

    fn advance(&self, _session_id: &str, event: &BeatEvent) -> Step {
        self.seen.lock().unwrap().push(event.clone());
        (self.advance_fn)(event)
    }

    fn is_active(&self, _record: &Value) -> bool {
        self.active
    }

    fn next_beat(&self, _record: &Value) -> Option<String> {
        self.next.clone()
    }
}

fn test_ui() -> BeatUi {
    BeatUi {
        present: Box::new(|_| None),
        connector_slugs: Box::new(|| None),
        suggested_name: Box::new(|| None),
        base_card: Box::new(|_, _, _| json!({})),
        question: Box::new(|beat, _| format!("default {beat}?")),
        reminder: Box::new(|key, _, _, _, _| format!("rem:{key}")),
        finish_reminder: Box::new(|_| "finish-reminder".to_string()),
        resolve_skill: Box::new(|name| Some(name.to_string())),
    }
}

// ── beat validation and the run gate ─────────────────────────────────────

#[test]
fn unknown_beat_lists_every_beat() {
    let store = FakeStore::with_record(None, false, None, |_| step(json!({}), ""));
    let result = parse(&setup_beat(
        &json!({"beat": "nap"}),
        "sid",
        "call_1",
        &store,
        &test_ui(),
        None,
        None,
    ));
    assert_eq!(
        result["error"],
        "beat must be one of: next, name, theme, layout, connectors, plugins, tour, build, done."
    );
    assert_eq!(BEATS.len(), 9);
    assert_eq!(
        BEATS[1..8].to_vec(),
        vec!["name", "theme", "layout", "connectors", "plugins", "tour", "build"]
    );
}

#[test]
fn outside_an_onboarding_chat_the_tool_refuses() {
    let store = FakeStore::with_record(None, false, None, |_| step(json!({}), ""));
    let result = parse(&setup_beat(
        &json!({"beat": "next"}),
        "sid",
        "call_1",
        &store,
        &test_ui(),
        None,
        None,
    ));
    assert_eq!(result["error"], "Onboarding is not running in this chat.");
}

#[test]
fn bare_registry_dispatch_has_neither_store_nor_callback() {
    register_setup_beat();
    let entry = registry().get_entry("setup_beat").unwrap();
    assert_eq!(entry.toolset, "onboarding");
    assert_eq!(entry.emoji, "🎛");

    let out = registry().dispatch("setup_beat", json!({"beat": "next"}), None, None);
    let parsed = parse(out.as_str().unwrap());
    assert_eq!(parsed["error"], "Onboarding is not running in this chat.");

    let out = registry().dispatch("setup_beat", json!({"beat": "nap"}), None, None);
    let parsed = parse(out.as_str().unwrap());
    assert!(parsed["error"].as_str().unwrap().contains("beat must be one of"));
}

#[test]
fn next_after_the_run_is_over_is_a_normal_chat() {
    let store = FakeStore::with_record(Some(record(false)), false, None, |_| step(json!({}), ""));
    let result = parse(&setup_beat(
        &json!({"beat": "next"}),
        "sid",
        "call_1",
        &store,
        &test_ui(),
        None,
        None,
    ));
    assert_eq!(
        result["error"],
        "Onboarding is over in this chat; it is a normal chat now."
    );
}

#[test]
fn next_with_nothing_left_names_done_and_the_finish_line() {
    let store = FakeStore::with_record(Some(record(true)), true, None, |_| step(json!({}), ""));
    let result = parse(&setup_beat(
        &json!({"beat": "next"}),
        "sid",
        "call_1",
        &store,
        &test_ui(),
        None,
        None,
    ));
    assert_eq!(result["next"], "done");
    assert_eq!(result["reminder"], "finish-reminder");
}

#[test]
fn cards_need_the_desktop_app() {
    let store = FakeStore::with_record(Some(record(true)), true, Some("theme".to_string()), |event| {
        step(json!({"echo": format!("{event:?}")}), "")
    });
    let result = parse(&setup_beat(
        &json!({"beat": "theme"}),
        "sid",
        "call_1",
        &store,
        &test_ui(),
        None,
        None,
    ));
    assert_eq!(
        result["error"],
        "setup_beat cards show only in the Hermes desktop app."
    );
}

// ── direct events: done, value, skip (no card) ───────────────────────────

#[test]
fn done_value_and_skip_settle_without_a_card() {
    let store = FakeStore::with_record(Some(record(true)), true, None, |event| match event {
        BeatEvent::Done => step(json!({"completed": true}), "complete"),
        BeatEvent::Recorded { beat, value, .. } => {
            step(json!({"recorded": beat, "next": "theme"}), &format!("after_{beat}:{value}"))
        }
        BeatEvent::Skipped { beat, .. } => step(json!({"recorded": beat, "skipped": true}), "moved_on"),
        other => panic!("no card for direct events, saw {other:?}"),
    });
    let ui = test_ui();
    let no_card: Option<&dyn Fn(Value) -> Option<Value>> = Some(&|_| panic!("direct event shows no card"));

    let done = parse(&setup_beat(&json!({"beat": "done"}), "sid", "c1", &store, &ui, no_card, None));
    assert_eq!(done["completed"], true);

    let recorded = parse(&setup_beat(
        &json!({"beat": "tour", "value": "skip"}),
        "sid",
        "c1",
        &store,
        &ui,
        no_card,
        None,
    ));
    assert_eq!(recorded["recorded"], "tour");

    let skipped = parse(&setup_beat(
        &json!({"beat": "plugins", "skip": true}),
        "sid",
        "c1",
        &store,
        &ui,
        no_card,
        None,
    ));
    assert_eq!(skipped["skipped"], true);

    assert!(matches!(store.seen.lock().unwrap()[..], [BeatEvent::Done, BeatEvent::Recorded { .. }, BeatEvent::Skipped { .. }]));
}

#[test]
fn blank_values_and_missing_flags_are_not_direct_events() {
    assert!(direct_event("tour", &json!({"value": "   "}), None).is_none());
    assert!(direct_event("tour", &json!({}), None).is_none());
    assert!(matches!(
        direct_event("tour", &json!({"value": " quick "}), None),
        Some(BeatEvent::Recorded { value, .. }) if value == "quick"
    ));
    assert!(matches!(
        direct_event("tour", &json!({"skip": true}), None),
        Some(BeatEvent::Skipped { .. })
    ));
}

// ── card round-trips ─────────────────────────────────────────────────────

#[test]
fn a_card_answer_settles_the_beat_and_names_the_next() {
    let store = FakeStore::with_record(Some(record(true)), true, None, |event| match event {
        BeatEvent::Shown { beat, tool_call_id, .. } => {
            assert_eq!(beat, "theme");
            assert_eq!(tool_call_id, "call_1");
            step(json!({}), "")
        }
        BeatEvent::Answered { beat, answer, .. } => {
            assert_eq!(beat, "theme");
            step(
                json!({"beat": "theme", "answer": answer, "next": "name"}),
                "after_theme",
            )
        }
        other => panic!("unexpected {other:?}"),
    });
    let shown = Arc::new(Mutex::new(Vec::new()));
    let shown_cb = Arc::clone(&shown);
    let callback = move |payload: Value| {
        shown_cb.lock().unwrap().push(payload);
        Some(json!({"answer": {"accent": "Ultraviolet"}}))
    };
    let result = parse(&setup_beat(
        &json!({"beat": "theme", "question": "Pick one."}),
        "sid",
        "call_1",
        &store,
        &test_ui(),
        Some(&callback),
        None,
    ));
    let payloads = shown.lock().unwrap();
    assert_eq!(payloads.len(), 1);
    assert_eq!(payloads[0]["beat"], "theme");
    assert_eq!(payloads[0]["question"], "Pick one.");
    assert_eq!(payloads[0]["tool_call_id"], "call_1");
    assert_eq!(result["answer"], json!({"accent": "Ultraviolet"}));
    assert_eq!(result["next"], "name");
    assert_eq!(result["reminder"], "rem:after_theme");
}

#[test]
fn words_typed_while_the_name_card_waits_are_the_name() {
    let store = FakeStore::with_record(Some(record(true)), true, Some("name".to_string()), |event| match event {
        BeatEvent::Shown { .. } => step(json!({}), ""),
        BeatEvent::Answered { answer, .. } => {
            step(json!({"beat": "name", "answer": answer, "said": "Ada", "next": "theme"}), "after_name")
        }
        other => panic!("unexpected {other:?}"),
    });
    let ui = BeatUi {
        suggested_name: Box::new(|| Some("Ada Lovelace".to_string())),
        ..test_ui()
    };
    let shown = Arc::new(Mutex::new(Vec::new()));
    let shown_cb = Arc::clone(&shown);
    let callback = move |payload: Value| {
        shown_cb.lock().unwrap().push(payload);
        Some(json!({"said": "Ada"}))
    };
    let result = parse(&setup_beat(&json!({"beat": "next"}), "sid", "c1", &store, &ui, Some(&callback), None));
    let payloads = shown.lock().unwrap();
    assert_eq!(payloads[0]["beat"], "name");
    assert_eq!(payloads[0]["card"], json!({"suggested": "Ada Lovelace"}));
    assert_eq!(result["answer"], json!({"name": "Ada"}));
    // The account name reaches the model only if the user picks it.
    assert!(!serde_json::to_string(&result).unwrap().contains("Lovelace"));
}

#[test]
fn a_message_sent_while_a_card_waits_ends_the_turn() {
    let store = FakeStore::with_record(Some(record(true)), true, None, |event| match event {
        BeatEvent::Shown { .. } => step(json!({}), ""),
        BeatEvent::Wrote { beat, .. } => step(json!({"beat": beat, "wrote_instead": true}), "wrote"),
        BeatEvent::TimedOut { beat, .. } => step(json!({"beat": beat, "timed_out": true}), "timed_out"),
        other => panic!("unexpected {other:?}"),
    });
    let ended = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let ended_cb = Arc::clone(&ended);
    let end_turn = move || {
        ended_cb.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    };

    let timed_out = parse(&setup_beat(
        &json!({"beat": "layout"}),
        "sid",
        "c1",
        &store,
        &test_ui(),
        Some(&|_| None),
        Some(&end_turn),
    ));
    assert_eq!(timed_out["timed_out"], true);

    let wrote = parse(&setup_beat(
        &json!({"beat": "layout"}),
        "sid",
        "c2",
        &store,
        &test_ui(),
        Some(&|_| Some(json!({"wrote_instead": true}))),
        Some(&end_turn),
    ));
    assert_eq!(wrote["wrote_instead"], true);
    assert!(wrote.get("said").is_none());
    assert_eq!(ended.load(std::sync::atomic::Ordering::SeqCst), 1);
}

#[test]
fn a_closed_card_still_reports_what_the_machine_has() {
    let store = FakeStore::with_record(Some(record(true)), true, None, |event| match event {
        BeatEvent::Shown { .. } => step(json!({}), ""),
        BeatEvent::TimedOut { present, .. } => {
            step(json!({"beat": "plugins", "timed_out": true, "installed": present}), "timed_out")
        }
        other => panic!("unexpected {other:?}"),
    });
    let ui = BeatUi {
        present: Box::new(|beat| {
            (beat == "plugins").then(|| json!({"installed": ["blender"]}))
        }),
        ..test_ui()
    };
    let result = parse(&setup_beat(&json!({"beat": "plugins"}), "sid", "c1", &store, &ui, Some(&|_| None), None));
    assert_eq!(result["timed_out"], true);
    assert_eq!(result["installed"], json!(["blender"]));
    assert!(matches!(
        &store.seen.lock().unwrap()[..],
        [BeatEvent::Shown { .. }, BeatEvent::TimedOut { .. }]
    ));
}

#[test]
fn skip_setup_during_a_card_returns_skipped_all() {
    let skipped = {
        let mut skipped = record(true);
        skipped["phase"] = json!("skipped");
        skipped
    };
    struct SkippedAfterCard;
    impl BeatStore for SkippedAfterCard {
        fn load(&self, _: &str) -> Option<Value> {
            use std::sync::atomic::{AtomicUsize, Ordering};
            static CALLS: AtomicUsize = AtomicUsize::new(0);
            let call = CALLS.fetch_add(1, Ordering::SeqCst);
            Some(if call == 0 { record(true) } else { skipped.clone() })
        }
        fn advance(&self, _: &str, _: &BeatEvent) -> Step {
            step(json!({}), "")
        }
        fn is_active(&self, record: &Value) -> bool {
            record["phase"] == "onboarding"
        }
        fn next_beat(&self, _: &Value) -> Option<String> {
            Some("theme".to_string())
        }
    }
    let ended = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let ended_cb = Arc::clone(&ended);
    let result = parse(&setup_beat(
        &json!({"beat": "theme"}),
        "sid",
        "c1",
        &SkippedAfterCard,
        &test_ui(),
        Some(&|_| Some(json!({"answer": {"accent": "x"}}))),
        Some(&move || {
            ended_cb.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }),
    ));
    assert_eq!(result["skipped_all"], true);
    assert_eq!(result["reminder"], "rem:skip_all");
    assert_eq!(ended.load(std::sync::atomic::Ordering::SeqCst), 0);
}

// ── connectors: suggestions and refusals ─────────────────────────────────

#[test]
fn suggest_pins_connectors_and_unlisted_slugs_show_no_card() {
    let store = FakeStore::with_record(Some(record(true)), true, None, |event| match event {
        BeatEvent::Shown { .. } => step(json!({}), ""),
        BeatEvent::Answered { answer, .. } => step(json!({"answer": answer, "next": "plugins"}), "after_connectors"),
        other => panic!("unexpected {other:?}"),
    });
    let ui = BeatUi {
        connector_slugs: Box::new(|| Some(vec!["slack".to_string(), "linear".to_string()])),
        ..test_ui()
    };
    let shown = Arc::new(Mutex::new(Vec::new()));
    let shown_cb = Arc::clone(&shown);
    let calls = Arc::new(Mutex::new(0usize));
    let calls_cb = Arc::clone(&calls);
    let callback = move |payload: Value| {
        *calls_cb.lock().unwrap() += 1;
        shown_cb.lock().unwrap().push(payload);
        Some(json!({"answer": {"connected": ["slack"]}}))
    };
    let pinned = parse(&setup_beat(
        &json!({"beat": "connectors", "suggest": ["slack", "linear"]}),
        "sid",
        "c1",
        &store,
        &ui,
        Some(&callback),
        None,
    ));
    assert!(pinned["answer"].is_object());
    assert_eq!(*calls.lock().unwrap(), 1);

    let refused = parse(&setup_beat(
        &json!({"beat": "connectors", "suggest": ["github", "slack"]}),
        "sid",
        "c2",
        &store,
        &ui,
        Some(&callback),
        None,
    ));
    assert_eq!(refused["error"], "not connectors here");
    assert!(refused["reminder"].as_str().unwrap().contains("No card shown: github cannot"));
    assert!(refused["reminder"].as_str().unwrap().contains("by these slugs: linear, slack."));
    assert_eq!(*calls.lock().unwrap(), 1);
    let payloads = shown.lock().unwrap();
    assert_eq!(payloads[0]["card"], json!({"suggested": ["slack", "linear"]}));
}

#[test]
fn suggestion_matching_ignores_case_but_the_card_keeps_it() {
    let slugs = vec!["slack".to_string()];
    assert!(unlisted_suggestions(&json!({"suggest": ["Slack"]}), Some(slugs.as_slice())).is_none());
    assert!(unlisted_suggestions(&json!({}), Some(slugs.as_slice())).is_none());
    assert!(unlisted_suggestions(&json!({"suggest": ["x"]}), None).is_none());
    assert_eq!(suggest_from(None), "");
    assert_eq!(
        suggest_from(Some(["b".to_string(), "a".to_string()].as_slice())),
        " Suggest only connectors from this list, by these slugs: a, b."
    );
}

// ── reply mapping units ──────────────────────────────────────────────────

#[test]
fn reply_mapping_names_writes_answers_and_timeouts() {
    assert!(matches!(
        reply_event("name", Some(&json!({"said": "  Ada  "})), None),
        BeatEvent::Answered { said, .. } if said == "Ada"
    ));
    assert!(matches!(
        reply_event("theme", Some(&json!({"wrote_instead": true})), None),
        BeatEvent::Wrote { .. }
    ));
    assert!(matches!(
        reply_event("theme", None, None),
        BeatEvent::TimedOut { .. }
    ));
    assert!(matches!(
        reply_event("theme", Some(&json!({"answer": {}})), None),
        BeatEvent::TimedOut { .. }
    ));
    assert!(matches!(
        reply_event("theme", Some(&json!({"answer": {"accent": "x"}})), None),
        BeatEvent::Answered { .. }
    ));
}

// ── cards and results ────────────────────────────────────────────────────

#[test]
fn name_card_carries_only_the_suggested_account_name() {
    let shown = step(json!({}), "");
    let card = beat_card(
        "name",
        &shown,
        &json!({}),
        &BeatUi {
            suggested_name: Box::new(|| Some("Ada Lovelace".to_string())),
            ..test_ui()
        },
    );
    assert_eq!(card, json!({"suggested": "Ada Lovelace"}));
    let card = beat_card("name", &shown, &json!({}), &test_ui());
    assert_eq!(card, json!({}));
}

#[test]
fn only_a_first_task_reminder_resolves_skills() {
    let calls = Arc::new(Mutex::new(Vec::new()));
    let calls_cb = Arc::clone(&calls);
    let ui = BeatUi {
        resolve_skill: Box::new(move |name| {
            calls_cb.lock().unwrap().push(name.to_string());
            Some(format!("resolved:{name}"))
        }),
        reminder: Box::new(|key, _, _, _, resolve| {
            if key.starts_with("build_") {
                resolve("blender:blender").unwrap_or_default()
            } else {
                "plain".to_string()
            }
        }),
        ..test_ui()
    };
    let build = parse(&render_result(&step(json!({}), "build_blender"), None, "", &ui));
    assert_eq!(build["reminder"], "resolved:blender:blender");
    let plain = parse(&render_result(&step(json!({}), "after_theme"), None, "", &ui));
    assert_eq!(plain["reminder"], "plain");
    assert_eq!(*calls.lock().unwrap(), vec!["blender:blender".to_string()]);
    // An empty reminder stays out of the result.
    let silent = parse(&render_result(
        &Step {
            record: record(true),
            result: json!({"beat": "theme"}),
            reminder_key: String::new(),
        },
        None,
        "",
        &BeatUi {
            reminder: Box::new(|_, _, _, _, _| String::new()),
            ..test_ui()
        },
    ));
    assert!(silent.get("reminder").is_none());
}

// ── schema ───────────────────────────────────────────────────────────────

#[test]
fn schema_advertises_the_onboarding_contract() {
    let schema = hermes_tools::setup_beat_tool::SETUP_BEAT_SCHEMA.clone();
    assert_eq!(schema["name"], "setup_beat");
    assert_eq!(schema["parameters"]["required"], json!(["beat"]));
    assert_eq!(
        schema["parameters"]["properties"]["beat"]["enum"],
        json!(["next", "name", "theme", "layout", "connectors", "plugins", "tour", "build", "done"])
    );
    assert_eq!(
        schema["parameters"]["properties"]["options"]["maxItems"],
        json!(4)
    );
    assert_eq!(
        schema["parameters"]["properties"]["options"]["items"]["properties"]["label"]["maxLength"],
        json!(32)
    );
    assert!(schema["description"].as_str().unwrap().contains("Skip setup"));
}
