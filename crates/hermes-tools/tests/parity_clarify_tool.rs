//! Parity oracles for `tools/clarify_tool.py` @ a6d60ed, mirroring
//! upstream `tests/tools/test_clarify_tool.py` (basics, choices, callback,
//! schema, multi-select, labels, registry pass-through, batch validation,
//! batch dispatch). The platform callback is injected directly (Rust has no
//! monkeypatching); registry tests use the thread-local slot.

use std::sync::{Arc, Mutex};

use serde_json::{json, Value};

use hermes_tools::clarify_tool::{
    check_clarify_requirements, clarify_tool, mark_recommended, normalize_questions,
    register_clarify_tool, strip_recommended, ClarifyToolCallback, NormalizedQuestion,
    CLARIFY_TOOL_SCHEMA, MAX_CHOICES, MAX_QUESTIONS,
};
use hermes_tools::registry::registry;

fn cb_with(
    f: impl Fn(Vec<NormalizedQuestion>) -> Value + Send + Sync + 'static,
) -> ClarifyToolCallback {
    Arc::new(f)
}

fn ask(callback: ClarifyToolCallback, questions: Value) -> Value {
    serde_json::from_str(&clarify_tool(&questions, Some(callback))).unwrap()
}

fn simple_cb(answer: &str) -> ClarifyToolCallback {
    let answer = answer.to_string();
    cb_with(move |_| json!({"answers": {"q0": answer}, "outcome": "submitted"}))
}

// ── basics ───────────────────────────────────────────────────────────────

#[test]
fn simple_question_with_callback() {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let seen_cb = Arc::clone(&seen);
    let callback = cb_with(move |questions| {
        seen_cb.lock().unwrap().push(questions[0].question.clone());
        assert!(questions[0].choices.is_none());
        json!({"answers": {"q0": "blue"}, "outcome": "submitted"})
    });
    let result = ask(callback, json!([{"question": "What color?"}]));
    let response = &result["responses"][0];
    assert_eq!(response["question"], "What color?");
    assert!(response["choices_offered"].is_null());
    assert_eq!(response["status"], "answered");
    assert_eq!(response["user_response"], "blue");
    assert_eq!(result["outcome"], "submitted");
    assert_eq!(seen.lock().unwrap()[0], "What color?");
}

#[test]
fn no_callback_returns_error() {
    let result: Value =
        serde_json::from_str(&clarify_tool(&json!([{"question": "What do you want?"}]), None))
            .unwrap();
    assert!(result.get("error").is_some());
    assert!(result.get("responses").is_none());
}

// ── choices validation ───────────────────────────────────────────────────

#[test]
fn choices_trimmed_to_max() {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let seen_cb = Arc::clone(&seen);
    let callback = cb_with(move |questions| {
        *seen_cb.lock().unwrap() = questions[0].choices.clone().unwrap_or_default();
        json!({"answers": {"q0": "picked"}, "outcome": "submitted"})
    });
    ask(
        callback,
        json!([{"question": "Pick one",
                "choices": ["a", "b", "c", "d", "e", "f", "g"]}]),
    );
    assert_eq!(seen.lock().unwrap().len(), MAX_CHOICES);
}

// ── callback handling ────────────────────────────────────────────────────

#[test]
fn callback_exception_returns_error() {
    let callback: ClarifyToolCallback = Arc::new(|_| panic!("User cancelled"));
    let result: Value =
        serde_json::from_str(&clarify_tool(&json!([{"question": "Question?"}]), Some(callback)))
            .unwrap();
    assert!(result.get("error").is_some());
    assert!(result["error"].as_str().unwrap().contains("User cancelled"));
}

#[test]
fn user_response_stripped() {
    let result = ask(simple_cb("  response with spaces  \n"), json!([{"question": "Q?"}]));
    assert_eq!(result["responses"][0]["user_response"], "response with spaces");
}

// ── schema ───────────────────────────────────────────────────────────────

#[test]
fn schema_questions_param_is_required_and_capped() {
    let params = &CLARIFY_TOOL_SCHEMA["parameters"];
    assert_eq!(params["required"], json!(["questions"]));
    assert_eq!(
        params["properties"]["questions"]["maxItems"],
        json!(MAX_QUESTIONS)
    );
}

// ── multi-select ─────────────────────────────────────────────────────────

#[test]
fn multi_select_true_returns_list() {
    let callback = cb_with(|_| {
        json!({"answers": {"q0": ["red", "blue"]}, "outcome": "submitted"})
    });
    let result = ask(
        callback,
        json!([{"question": "Which colors?",
                "choices": ["red", "blue", "green"],
                "multi_select": true}]),
    );
    let response = &result["responses"][0];
    assert_eq!(response["user_response"], json!(["red", "blue"]));
    assert!(response["user_response"].is_array());
}

#[test]
fn multi_select_single_choice_still_list() {
    let callback = cb_with(|_| json!({"answers": {"q0": "[\"red\"]"}, "outcome": "submitted"}));
    let result = ask(
        callback,
        json!([{"question": "Which color?",
                "choices": ["red", "blue"],
                "multi_select": true}]),
    );
    let response = &result["responses"][0];
    assert_eq!(response["user_response"], json!(["red"]));
    assert!(response["user_response"].is_array());
}

// ── recommended label ────────────────────────────────────────────────────

#[test]
fn first_choice_is_labelled() {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let seen_cb = Arc::clone(&seen);
    let callback = cb_with(move |questions| {
        *seen_cb.lock().unwrap() = questions[0].choices.clone().unwrap_or_default();
        let picked = seen_cb.lock().unwrap()[1].clone();
        json!({"answers": {"q0": picked}, "outcome": "submitted"})
    });
    ask(
        callback,
        json!([{"question": "Pick", "choices": ["Rebase", "Merge"]}]),
    );
    assert_eq!(
        *seen.lock().unwrap(),
        vec!["Rebase (Recommended)".to_string(), "Merge".to_string()]
    );
}

#[test]
fn answer_strips_the_label() {
    let callback = cb_with(|questions| {
        let picked = questions[0].choices.clone().unwrap()[0].clone();
        json!({"answers": {"q0": picked}, "outcome": "submitted"})
    });
    let result = ask(
        callback,
        json!([{"question": "Pick", "choices": ["Rebase", "Merge"]}]),
    );
    let response = &result["responses"][0];
    assert_eq!(response["user_response"], "Rebase");
    assert_eq!(response["choices_offered"], json!(["Rebase", "Merge"]));
}

#[test]
fn multi_select_answers_strip_the_label() {
    let callback = cb_with(|questions| {
        let picked = questions[0].choices.clone().unwrap()[..2].to_vec();
        json!({"answers": {"q0": picked}, "outcome": "submitted"})
    });
    let result = ask(
        callback,
        json!([{"question": "Pick some",
                "choices": ["Rebase", "Merge", "Squash"],
                "multi_select": true}]),
    );
    assert_eq!(
        result["responses"][0]["user_response"],
        json!(["Rebase", "Merge"])
    );
}

#[test]
fn single_choice_is_not_labelled() {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let seen_cb = Arc::clone(&seen);
    let callback = cb_with(move |questions| {
        *seen_cb.lock().unwrap() = questions[0].choices.clone().unwrap_or_default();
        let picked = seen_cb.lock().unwrap()[0].clone();
        json!({"answers": {"q0": picked}, "outcome": "submitted"})
    });
    ask(callback, json!([{"question": "Confirm", "choices": ["Ship it"]}]));
    assert_eq!(*seen.lock().unwrap(), vec!["Ship it".to_string()]);
}

#[test]
fn label_is_not_doubled() {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let seen_cb = Arc::clone(&seen);
    let callback = cb_with(move |questions| {
        *seen_cb.lock().unwrap() = questions[0].choices.clone().unwrap_or_default();
        let picked = seen_cb.lock().unwrap()[0].clone();
        json!({"answers": {"q0": picked}, "outcome": "submitted"})
    });
    ask(
        callback,
        json!([{"question": "Pick", "choices": ["Rebase (recommended)", "Merge"]}]),
    );
    assert_eq!(
        *seen.lock().unwrap(),
        vec!["Rebase (recommended)".to_string(), "Merge".to_string()]
    );
}

#[test]
fn open_ended_unaffected() {
    let callback = cb_with(|questions| {
        assert!(questions[0].choices.is_none());
        json!({"answers": {"q0": "whatever"}, "outcome": "submitted"})
    });
    let result = ask(callback, json!([{"question": "Thoughts?"}]));
    let response = &result["responses"][0];
    assert!(response["choices_offered"].is_null());
    assert_eq!(response["user_response"], "whatever");
}

// ── registry pass-through ────────────────────────────────────────────────

#[test]
fn handler_passes_multi_select() {
    register_clarify_tool();
    let entry = registry().get_entry("clarify").unwrap();
    assert_eq!(entry.toolset, "clarify");
    let seen = Arc::new(Mutex::new(false));
    let seen_cb = Arc::clone(&seen);
    hermes_tools::clarify_tool::set_clarify_tool_callback(cb_with(move |questions| {
        *seen_cb.lock().unwrap() = questions[0].multi_select;
        json!({"answers": {"q0": ["a", "b"]}, "outcome": "submitted"})
    }));
    let out = entry.call(
        json!({"questions": [{"question": "Pick",
                              "choices": ["a", "b"],
                              "multi_select": true}]}),
        None,
        None,
    );
    hermes_tools::clarify_tool::clear_clarify_tool_callback();
    let text = match out {
        hermes_tools::registry::ToolResult::Text(t) => t,
        other => panic!("unexpected result: {other:?}"),
    };
    let result: Value = serde_json::from_str(&text).unwrap();
    assert!(*seen.lock().unwrap());
    assert_eq!(result["responses"][0]["user_response"], json!(["a", "b"]));
}

#[test]
fn handler_default_single_select() {
    register_clarify_tool();
    let entry = registry().get_entry("clarify").unwrap();
    let seen = Arc::new(Mutex::new(true));
    let seen_cb = Arc::clone(&seen);
    hermes_tools::clarify_tool::set_clarify_tool_callback(cb_with(move |questions| {
        *seen_cb.lock().unwrap() = questions[0].multi_select;
        json!({"answers": {"q0": "a"}, "outcome": "submitted"})
    }));
    let out = entry.call(
        json!({"questions": [{"question": "Pick", "choices": ["a", "b"]}]}),
        None,
        None,
    );
    hermes_tools::clarify_tool::clear_clarify_tool_callback();
    let text = match out {
        hermes_tools::registry::ToolResult::Text(t) => t,
        other => panic!("unexpected result: {other:?}"),
    };
    let result: Value = serde_json::from_str(&text).unwrap();
    assert!(!*seen.lock().unwrap());
    assert_eq!(result["responses"][0]["user_response"], "a");
}

// ── batch validation ─────────────────────────────────────────────────────

#[test]
fn batch_rejects_more_than_five() {
    let questions: Vec<Value> = (0..6).map(|i| json!({"question": format!("Q{i}?")})).collect();
    let result: Value =
        serde_json::from_str(&clarify_tool(&Value::Array(questions), Some(simple_cb("x"))))
            .unwrap();
    assert!(result.get("error").is_some());
}

#[test]
fn batch_rejects_blank_question_text() {
    let result = ask(
        simple_cb("x"),
        json!([{"question": "Real?"}, {"question": "   "}]),
    );
    assert!(result.get("error").is_some());
}

#[test]
fn all_blank_choices_are_an_error_not_open_ended() {
    let asked = Arc::new(Mutex::new(0));
    let asked_cb = Arc::clone(&asked);
    let callback = cb_with(move |_| {
        *asked_cb.lock().unwrap() += 1;
        json!({"answers": {}, "outcome": "submitted"})
    });
    let result: Value = serde_json::from_str(&clarify_tool(
        &json!([{"question": "Pick one?", "choices": ["", "   "]}]),
        Some(callback),
    ))
    .unwrap();
    assert!(result.get("error").is_some());
    assert!(result["error"].as_str().unwrap().contains("blank"));
    assert_eq!(*asked.lock().unwrap(), 0);
}

#[test]
fn empty_choices_list_stays_open_ended() {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let seen_cb = Arc::clone(&seen);
    let callback = cb_with(move |questions| {
        seen_cb.lock().unwrap().push(questions[0].choices_offered.clone());
        json!({"answers": {"q0": "free text"}, "outcome": "submitted"})
    });
    ask(callback, json!([{"question": "Anything?", "choices": []}]));
    assert!(seen.lock().unwrap()[0].is_none());
}

#[test]
fn over_limit_choice_is_rejected_at_the_source() {
    use hermes_tools::clarify_tool::MAX_CHOICE_CHARS;
    let long_choice = "x".repeat(MAX_CHOICE_CHARS + 1);
    let result = ask(
        simple_cb("x"),
        json!([{"question": "Pick?", "choices": ["short", long_choice]}]),
    );
    assert!(result.get("error").is_some());
    assert!(result["error"]
        .as_str()
        .unwrap()
        .contains(&MAX_CHOICE_CHARS.to_string()));
}

#[test]
fn long_multi_line_choice_within_limit_is_kept() {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let seen_cb = Arc::clone(&seen);
    let choice = format!("Option A\n{}", "detail ".repeat(60));
    let expected = choice.trim().to_string();
    let callback = cb_with(move |questions| {
        seen_cb
            .lock()
            .unwrap()
            .push(questions[0].choices_offered.clone().unwrap_or_default());
        json!({"answers": {"q0": "Option A"}, "outcome": "submitted"})
    });
    ask(callback, json!([{"question": "Pick?", "choices": [choice, "B"]}]));
    assert_eq!(seen.lock().unwrap()[0][0], expected);
}

#[test]
fn batch_rejects_non_list() {
    let result: Value =
        serde_json::from_str(&clarify_tool(&json!({"question": "Q?"}), Some(simple_cb("x"))))
            .unwrap();
    assert!(result.get("error").is_some());
}

#[test]
fn batch_choices_capped_and_labelled_per_question() {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let seen_cb = Arc::clone(&seen);
    let callback = cb_with(move |questions| {
        *seen_cb.lock().unwrap() = questions;
        json!({"answers": {"q0": "a", "q1": "Loose layout"}, "outcome": "submitted"})
    });
    ask(
        callback,
        json!([
            {"question": "Pick letter", "choices": ["a", "b", "c", "d", "e", "f"]},
            {"question": "Pick layout", "choices": ["Loose layout", "Tight"]},
        ]),
    );
    let questions = seen.lock().unwrap().clone();
    assert_eq!(questions[0].choices.unwrap().len(), MAX_CHOICES);
    assert_eq!(
        questions[0].choices_offered.unwrap(),
        vec!["a".to_string(), "b".to_string(), "c".to_string(), "d".to_string()]
    );
    // First choice carries the recommendation label.
    let q0 = &questions[0];
    assert_eq!(q0.choices.as_ref().unwrap()[0], "a (Recommended)");
    assert_eq!(
        questions[1].choices.unwrap(),
        vec!["Loose layout (Recommended)".to_string(), "Tight".to_string()]
    );
}

#[test]
fn batch_internal_ids_are_stable() {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let seen_cb = Arc::clone(&seen);
    let callback = cb_with(move |questions| {
        *seen_cb.lock().unwrap() = questions;
        json!({"answers": {"q0": "A", "q1": "B"}, "outcome": "submitted"})
    });
    ask(
        callback,
        json!([{"question": "Which approach?"}, {"question": "Timeline?"}]),
    );
    let questions = seen.lock().unwrap().clone();
    assert_eq!(questions[0].qid, "q0");
    assert_eq!(questions[1].qid, "q1");
}

#[test]
fn batch_multi_select_needs_choices() {
    let seen = Arc::new(Mutex::new(false));
    let seen_cb = Arc::clone(&seen);
    let callback = cb_with(move |questions| {
        *seen_cb.lock().unwrap() = questions[0].multi_select;
        json!({"answers": {"q0": "free text"}, "outcome": "submitted"})
    });
    ask(callback, json!([{"question": "Thoughts?", "multi_select": true}]));
    assert!(!*seen.lock().unwrap());
}

// ── batch dispatch ───────────────────────────────────────────────────────

#[test]
fn batch_callback_receives_list_once() {
    let calls = Arc::new(Mutex::new(0));
    let calls_cb = Arc::clone(&calls);
    let callback = cb_with(move |questions| {
        *calls_cb.lock().unwrap() += 1;
        assert_eq!(questions.len(), 2);
        json!({"answers": {"q0": "x", "q1": "y"}, "outcome": "submitted"})
    });
    let result = ask(
        callback,
        json!([{"question": "One?"}, {"question": "Two?"}]),
    );
    assert_eq!(*calls.lock().unwrap(), 1);
    assert_eq!(
        result["responses"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["user_response"].as_str().unwrap().to_string())
            .collect::<Vec<_>>(),
        vec!["x".to_string(), "y".to_string()]
    );
}

#[test]
fn batch_multi_select_answer_parsed_to_list() {
    let callback = cb_with(|_| {
        json!({"answers": {"q0": "[\"red\", \"blue\"]"}, "outcome": "submitted"})
    });
    let result = ask(
        callback,
        json!([{"question": "Colors?",
                "choices": ["red", "blue", "green"],
                "multi_select": true}]),
    );
    assert_eq!(
        result["responses"][0]["user_response"],
        json!(["red", "blue"])
    );
}

#[test]
fn batch_timed_out_keeps_partials() {
    let callback = cb_with(|_| {
        json!({"answers": {"q0": "kept"}, "outcome": "timed_out", "notice": "no reply"})
    });
    let result = ask(callback, json!([{"question": "One?"}, {"question": "Two?"}]));
    assert_eq!(result["outcome"], "timed_out");
    assert_eq!(result["notice"], "no reply");
    assert_eq!(result["responses"][0]["status"], "answered");
    assert_eq!(result["responses"][0]["user_response"], "kept");
    assert_eq!(result["responses"][1]["status"], "unanswered");
    assert!(result["responses"][1]["user_response"].is_null());
}

#[test]
fn batch_skipped_is_not_unanswered() {
    let callback = cb_with(|_| json!({"answers": {"q0": null}, "outcome": "submitted"}));
    let result = ask(callback, json!([{"question": "One?"}, {"question": "Two?"}]));
    let statuses: Vec<String> = result["responses"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["status"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(statuses, vec!["skipped".to_string(), "unanswered".to_string()]);
    assert_eq!(result["outcome"], "submitted");
    assert!(result.get("notice").is_none());
}

// ── registry batch pass-through ──────────────────────────────────────────

#[test]
fn handler_passes_questions() {
    register_clarify_tool();
    let entry = registry().get_entry("clarify").unwrap();
    let seen = Arc::new(Mutex::new(String::new()));
    let seen_cb = Arc::clone(&seen);
    hermes_tools::clarify_tool::set_clarify_tool_callback(cb_with(move |questions| {
        *seen_cb.lock().unwrap() = questions[0].question.clone();
        json!({"answers": {"q0": "yes"}, "outcome": "submitted"})
    }));
    let out = entry.call(json!({"questions": [{"question": "Go?"}]}), None, None);
    hermes_tools::clarify_tool::clear_clarify_tool_callback();
    let text = match out {
        hermes_tools::registry::ToolResult::Text(t) => t,
        other => panic!("unexpected result: {other:?}"),
    };
    let result: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(*seen.lock().unwrap(), "Go?");
    assert_eq!(result["responses"][0]["user_response"], "yes");
}

// ── unit checks for helpers ──────────────────────────────────────────────

#[test]
fn requirements_always_available() {
    assert!(check_clarify_requirements());
}

#[test]
fn normalize_rejects_non_object_entries() {
    let err = normalize_questions(&json!([42])).unwrap_err();
    assert!(err.contains("must be an object"));
}

#[test]
fn strip_and_mark_helpers_match_upstream() {
    assert_eq!(strip_recommended("Rebase (Recommended)"), "Rebase");
    assert_eq!(strip_recommended("Rebase (recommended)"), "Rebase");
    assert_eq!(
        mark_recommended(&["a".to_string(), "b".to_string()]),
        vec!["a (Recommended)".to_string(), "b".to_string()]
    );
    assert_eq!(
        mark_recommended(&["only".to_string()]),
        vec!["only".to_string()]
    );
}
