//! Parity oracles for `tools/mcp/elicitation_form.py` @ a6d60ed, mirroring
//! `tests/tools/mcp/test_mcp_elicitation_form.py` (form answers, dismissals,
//! headless-style skips, exact-value and invalid-answer cases, the deadline
//! rule, and the enum-ambiguity rule). The handler-level suites
//! (`test_mcp_elicitation.py`, `test_mcp_elicitation_callbacks.py`) belong to
//! the sampling bridge (another lane) and are not repeated here.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use serde_json::{json, Value};

use hermes_tools::mcp_elicitation_form::{
    ask_consent, ask_form, bound_form_asker, clear_form_asker, coerce_answer, current_form_asker,
    human_input_request, parse_form, set_form_asker, AskedQuestion, FieldKind, FormAsker,
    MAX_REASKS,
};

fn form_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "project_name": {"type": "string", "title": "Project name", "minLength": 2},
            "language": {"type": "string", "enum": ["python", "rust", "go"]},
            "private": {"type": "boolean"},
            "seats": {"type": "integer", "minimum": 1},
        },
        "required": ["project_name", "language"],
    })
}

fn scripted(replies: Vec<Value>) -> (FormAsker, Arc<Mutex<Vec<Vec<AskedQuestion>>>>) {
    let asked = Arc::new(Mutex::new(Vec::new()));
    let queue = Arc::new(Mutex::new(replies));
    let asked_cb = Arc::clone(&asked);
    let queue_cb = Arc::clone(&queue);
    let asker: FormAsker = Arc::new(move |questions: Vec<AskedQuestion>| {
        asked_cb.lock().unwrap().push(questions);
        queue_cb.lock().unwrap().remove(0)
    });
    (asker, asked)
}

fn fixed(reply: Value) -> FormAsker {
    Arc::new(move |_| reply.clone())
}

fn field_of(schema: &Value) -> hermes_tools::mcp_elicitation_form::FormField {
    parse_form(schema).into_iter().next().unwrap()
}

fn prop(spec: Value) -> Value {
    json!({"properties": {"x": spec}})
}

// ── schema parsing ─────────────────────────────────────────────────────────

#[test]
fn parse_keeps_declaration_order_kinds_labels_required() {
    let fields = parse_form(&form_schema());
    let names: Vec<&str> = fields.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(names, ["project_name", "language", "private", "seats"]);
    assert_eq!(fields[0].kind, FieldKind::String);
    assert_eq!(fields[1].kind, FieldKind::Enum);
    assert_eq!(fields[2].kind, FieldKind::Boolean);
    assert_eq!(fields[3].kind, FieldKind::Integer);
    assert_eq!(fields[0].label, "Project name");
    assert_eq!(fields[1].label, "language");
    assert_eq!(fields[0].required, true);
    assert_eq!(fields[1].required, true);
    assert_eq!(fields[2].required, false);
    assert_eq!(fields[3].default, None);
    let labels: Vec<&str> = fields[1].options.iter().map(|(_, l)| l.as_str()).collect();
    assert_eq!(labels, ["python", "rust", "go"]);
}

#[test]
fn parse_tolerates_non_object_shapes() {
    assert!(parse_form(&json!(null)).is_empty());
    assert!(parse_form(&json!({})).is_empty());
    assert!(parse_form(&json!({"properties": [1, 2]})).is_empty());
    // `required` must be a list to count.
    let fields = parse_form(&json!({"properties": {"a": {"type": "string"}}, "required": "a"}));
    assert_eq!(fields.len(), 1);
    assert!(!fields[0].required);
    // Non-dict property specs become open-ended string fields.
    let fields = parse_form(&json!({"properties": {"a": 7}}));
    assert_eq!(fields[0].kind, FieldKind::String);
    assert_eq!(fields[0].label, "a");
    // Empty titles fall back to the property name.
    let fields = parse_form(&json!({"properties": {"a": {"title": ""}}}));
    assert_eq!(fields[0].label, "a");
}

#[test]
fn parse_array_items_become_multi_and_titled_consts_become_enum() {
    let fields = parse_form(&json!({"properties": {
        "tags": {"type": "array", "items": {"enum": ["a", "b"]}},
        "decision": {"type": "string", "oneOf": [
            {"const": "allow_once", "title": "Allow once"},
            {"const": "deny"},
        ]},
        "named": {"type": "string", "enum": ["x", "y"], "enumNames": ["Ex", "Why"]},
    }}));
    assert_eq!(fields[0].kind, FieldKind::Multi);
    assert_eq!(fields[1].kind, FieldKind::Enum);
    assert_eq!(fields[1].options[0], (json!("allow_once"), "Allow once".to_string()));
    assert_eq!(fields[1].options[1], (json!("deny"), "deny".to_string()));
    let labels: Vec<&str> = fields[2].options.iter().map(|(_, l)| l.as_str()).collect();
    assert_eq!(labels, ["Ex", "Why"]);
}

// ── full form flow ─────────────────────────────────────────────────────────

#[test]
fn form_answers_reach_the_server_typed_and_validated() {
    let (asker, asked) = scripted(vec![
        json!({"outcome": "submitted",
            "answers": {"q0": "A", "q1": "rust", "q2": "Yes", "q3": "many"}}),
        json!({"outcome": "submitted", "answers": {"q0": "hermes-demo", "q1": "3"}}),
    ]);
    let outcome = ask_form(&asker, "formprobe", "Set up the new project", &form_schema(), &|| false);
    assert_eq!(outcome.action, "accept");
    let content = outcome.content.unwrap();
    assert_eq!(content["project_name"], json!("hermes-demo"));
    assert_eq!(content["language"], json!("rust"));
    assert_eq!(content["private"], json!(true));
    assert_eq!(content["seats"], json!(3));
    let asked = asked.lock().unwrap();
    assert_eq!(asked[0][0].choices, None);
    assert_eq!(
        asked[0][1].choices,
        Some(vec!["python".to_string(), "rust".to_string(), "go".to_string()])
    );
    assert_eq!(asked[0][2].choices, Some(vec!["Yes".to_string(), "No".to_string()]));
    assert_eq!(asked[0][3].choices, None);
    assert!(asked[0][0].question.contains("Set up the new project"));
    assert!(asked[0][0].question.starts_with("formprobe asks: Set up the new project"));
    assert_eq!(asked[1].len(), 2);
    assert!(asked[1][0].question.contains("at least 2 characters"));
}

#[test]
fn dismissed_or_skipped_form_never_accepts() {
    let outcome = ask_form(
        &fixed(json!({"outcome": "cancelled"})),
        "formprobe",
        "Set up the new project",
        &form_schema(),
        &|| false,
    );
    assert_eq!(outcome.action, "cancel");
    assert!(outcome.content.is_none());

    let outcome = ask_form(
        &fixed(json!({"outcome": "submitted", "answers": {}})),
        "formprobe",
        "Set up the new project",
        &form_schema(),
        &|| false,
    );
    assert_eq!(outcome.action, "decline");
    assert!(outcome.content.is_none());
}

#[test]
fn skipping_every_optional_field_declines() {
    let schema =
        json!({"type": "object", "properties": {"note": {"type": "string"}, "rating": {"type": "integer"}}});
    let outcome = ask_form(
        &fixed(json!({"outcome": "submitted", "answers": {}})),
        "formprobe",
        "A message",
        &schema,
        &|| false,
    );
    assert_eq!(outcome.action, "decline");
}

#[test]
fn persistent_wrong_answers_decline_after_reasks() {
    let calls = Arc::new(Mutex::new(0usize));
    let calls_cb = Arc::clone(&calls);
    let asker: FormAsker = Arc::new(move |_| {
        *calls_cb.lock().unwrap() += 1;
        json!({"outcome": "submitted", "answers": {"q0": "many"}})
    });
    let schema = json!({"properties": {"seats": {"type": "integer"}}});
    let outcome = ask_form(&asker, "srv", "msg", &schema, &|| false);
    assert_eq!(outcome.action, "decline");
    assert_eq!(*calls.lock().unwrap(), MAX_REASKS + 1);
    assert_eq!(MAX_REASKS, 2);
}

#[test]
fn no_question_opens_after_the_elicitation_deadline() {
    // Six fields need two batches (5 + 1); the deadline fires during the
    // first batch, so the second batch must never open.
    let mut props = serde_json::Map::new();
    for i in 0..6 {
        props.insert(format!("f{i}"), json!({"type": "string"}));
    }
    let schema = Value::Object({
        let mut map = serde_json::Map::new();
        map.insert("type".to_string(), json!("object"));
        map.insert("properties".to_string(), Value::Object(props));
        map
    });
    let asked = Arc::new(Mutex::new(Vec::new()));
    let fired = Arc::new(AtomicBool::new(false));
    let asked_cb = Arc::clone(&asked);
    let fired_cb = Arc::clone(&fired);
    let asker: FormAsker = Arc::new(move |questions: Vec<AskedQuestion>| {
        asked_cb.lock().unwrap().push(questions.clone());
        fired_cb.store(true, Ordering::SeqCst);
        let answers: serde_json::Map<String, Value> = questions
            .iter()
            .map(|q| (q.qid.clone(), json!("x")))
            .collect();
        json!({"outcome": "submitted", "answers": Value::Object(answers)})
    });
    let outcome = ask_form(&asker, "srv", "msg", &schema, &|| fired.load(Ordering::SeqCst));
    assert_eq!(outcome.action, "cancel");
    assert_eq!(asked.lock().unwrap().len(), 1);
}

// ── consent ────────────────────────────────────────────────────────────────

#[test]
fn consent_yes_means_accept_anything_else_declines() {
    for answer in ["Yes", "yes", " y ", "TRUE", "1", "on"] {
        let outcome =
            ask_consent(&fixed(json!({"outcome": "submitted", "answers": {"q0": answer}})), "Go?");
        assert_eq!(outcome.action, "accept", "answer={answer}");
        assert_eq!(outcome.content.unwrap().len(), 0);
    }
    for answer in ["No", "no", "maybe", "", "2"] {
        let outcome =
            ask_consent(&fixed(json!({"outcome": "submitted", "answers": {"q0": answer}})), "Go?");
        assert_eq!(outcome.action, "decline", "answer={answer}");
    }
    assert_eq!(ask_consent(&fixed(json!({"outcome": "cancelled"})), "Go?").action, "cancel");
    assert_eq!(ask_consent(&fixed(json!({"outcome": "timed_out"})), "Go?").action, "cancel");
    assert_eq!(ask_consent(&fixed(json!({"outcome": "undelivered"})), "Go?").action, "decline");
    assert_eq!(ask_consent(&fixed(json!({"outcome": "bogus"})), "Go?").action, "cancel");
}

// ── coercion: exact values ──────────────────────────────────────────────────

#[test]
fn valid_answers_keep_their_exact_value() {
    let cases: Vec<(Value, &str, Value)> = vec![
        (json!({"type": "integer"}), "9007199254740993", json!(9007199254740993i64)),
        (json!({"type": "integer"}), "1e3", json!(1000)),
        (json!({"type": "number"}), "2.5", json!(2.5)),
        (
            json!({"type": "string", "format": "uri"}),
            "mailto:user@example.com",
            json!("mailto:user@example.com"),
        ),
        (
            json!({"type": "string", "format": "uri"}),
            "https://example.com/x",
            json!("https://example.com/x"),
        ),
        (
            json!({"type": "string", "format": "date-time"}),
            "2026-10-25T09:30:00Z",
            json!("2026-10-25T09:30:00Z"),
        ),
        (
            json!({"type": "string", "format": "date-time"}),
            "2026-10-25T09:30:00.5-07:00",
            json!("2026-10-25T09:30:00.5-07:00"),
        ),
        (
            json!({"type": "string", "format": "date"}),
            "2026-10-25",
            json!("2026-10-25"),
        ),
    ];
    for (spec, answer, want) in cases {
        let field = field_of(&json!({"properties": {"x": spec}}));
        let (present, value, error) =
            coerce_answer(&field, Some(&Value::String(answer.to_string())));
        assert!(present && error.is_empty(), "answer={answer} error={error}");
        assert_eq!(value.unwrap(), want, "answer={answer}");
    }
}

#[test]
fn invalid_answers_are_reasked() {
    let cases: Vec<(Value, &str)> = vec![
        (json!({"type": "number"}), "inf"),
        (json!({"type": "number"}), "NaN"),
        (json!({"type": "number"}), "1e999"),
        (json!({"type": "integer"}), "2.5"),
        (json!({"type": "integer"}), "abc"),
        (json!({"type": "string", "format": "uri"}), "not a uri"),
        (json!({"type": "string", "format": "date-time"}), "2026-10-25T09:30:00"),
        (json!({"type": "string", "format": "date-time"}), "2026-10-25"),
        (json!({"type": "string", "format": "date-time"}), "2026-10-25T24:00:00Z"),
        (json!({"type": "string", "format": "date"}), "20261025"),
        (json!({"type": "string", "format": "date"}), "2023-02-29"),
        (json!({"type": "string", "format": "date"}), "0000-01-01"),
        (json!({"type": "string", "format": "email"}), "not-an-email"),
    ];
    for (spec, answer) in cases {
        let field = field_of(&json!({"properties": {"x": spec}}));
        let (present, _value, error) =
            coerce_answer(&field, Some(&Value::String(answer.to_string())));
        assert!(!present && !error.is_empty(), "answer={answer}");
    }
}

#[test]
fn rfc3339_edges_match_the_oracle() {
    let field = field_of(&json!({"properties": {"x": {"type": "string", "format": "date-time"}}}));
    for ok in [
        "2026-10-25t09:30:00z",
        "2026-10-25 09:30:00+00:00",
        "2024-02-29T00:00:00Z",
        "2026-10-25T09:30:00.123456789Z",
    ] {
        let (present, _, error) = coerce_answer(&field, Some(&json!(ok)));
        assert!(present && error.is_empty(), "ok={ok}");
    }
    let date = field_of(&json!({"properties": {"x": {"type": "string", "format": "date"}}}));
    let (present, _, _) = coerce_answer(&date, Some(&json!("2024-02-29")));
    assert!(present);
    let email = field_of(&json!({"properties": {"x": {"type": "string", "format": "email"}}}));
    let (present, _, _) = coerce_answer(&email, Some(&json!("a@b.co")));
    assert!(present);
}

#[test]
fn enum_pick_is_never_swapped_for_another_option() {
    let field = field_of(&prop(json!({"type": "string", "enum": ["US", "us"]})));
    let (present, value, error) = coerce_answer(&field, Some(&json!("us")));
    assert_eq!((present, value, error), (true, Some(json!("us")), String::new()));
    let (present, value, error) = coerce_answer(&field, Some(&json!("US")));
    assert_eq!((present, value, error), (true, Some(json!("US")), String::new()));
    let (present, value, error) = coerce_answer(&field, Some(&json!("Us")));
    assert!(!present && value.is_none());
    assert_eq!(error, "'Us' is not one of: US, us");
    // A unique case-insensitive hit still resolves.
    let field = field_of(&json!({"properties": {"x": {"type": "string", "enum": ["Rust", "Go"]}}}));
    let (present, value, error) = coerce_answer(&field, Some(&json!("rust")));
    assert_eq!((present, value, error), (true, Some(json!("Rust")), String::new()));
}

#[test]
fn boolean_accepts_yes_no_variants() {
    let field = field_of(&json!({"properties": {"x": {"type": "boolean"}}}));
    for yes in ["yes", "Y", "true", "T", "1", "on", " Yes "] {
        let (present, value, error) = coerce_answer(&field, Some(&json!(yes)));
        assert_eq!((present, value, error), (true, Some(json!(true)), String::new()));
    }
    for no in ["no", "N", "false", "F", "0", "off"] {
        let (present, value, error) = coerce_answer(&field, Some(&json!(no)));
        assert_eq!((present, value, error), (true, Some(json!(false)), String::new()));
    }
    let (present, _, error) = coerce_answer(&field, Some(&json!("maybe")));
    assert!(!present);
    assert_eq!(error, "'maybe' is not yes or no");
}

#[test]
fn blank_takes_default_or_reports_required() {
    let field = field_of(&json!({"properties": {"x": {"type": "string", "default": "hi"}}}));
    assert_eq!(coerce_answer(&field, None), (true, Some(json!("hi")), String::new()));
    let (present, value, error) = coerce_answer(&field, Some(&json!("  ")));
    assert_eq!((present, value, error), (true, Some(json!("hi")), String::new()));
    let required = field_of(&json!({"properties": {"x": {"type": "string"}}, "required": ["x"]}));
    let (present, value, error) = coerce_answer(&required, None);
    assert!(!present && value.is_none());
    assert_eq!(error, "this field is required");
    let optional = field_of(&json!({"properties": {"x": {"type": "string"}}}));
    let (present, value, error) = coerce_answer(&optional, None);
    assert!(!present && value.is_none() && error.is_empty());
}

#[test]
fn numeric_bounds_and_string_lengths_pin_messages() {
    let field = field_of(&prop(json!({"type": "integer", "minimum": 1, "maximum": 5})));
    let (_, _, error) = coerce_answer(&field, Some(&json!("0")));
    assert_eq!(error, "must be at least 1");
    let (_, _, error) = coerce_answer(&field, Some(&json!("6")));
    assert_eq!(error, "must be at most 5");
    let field = field_of(&prop(json!({"type": "string", "minLength": 2, "maxLength": 3})));
    let (_, _, error) = coerce_answer(&field, Some(&json!("a")));
    assert_eq!(error, "must be at least 2 characters");
    let (_, _, error) = coerce_answer(&field, Some(&json!("abcd")));
    assert_eq!(error, "must be at most 3 characters");
}

// ── multi-select ───────────────────────────────────────────────────────────

#[test]
fn multi_accepts_comma_and_json_lists_and_enforces_bounds() {
    let spec = json!({"type": "array", "items": {"enum": ["a", "b", "c"]}});
    let field = field_of(&prop(spec));
    let (present, value, error) = coerce_answer(&field, Some(&json!("a, b")));
    assert_eq!((present, value, error), (true, Some(json!(["a", "b"])), String::new()));
    let (present, value, error) = coerce_answer(&field, Some(&json!("[\"a\", \"c\"]")));
    assert_eq!((present, value, error), (true, Some(json!(["a", "c"])), String::new()));
    let (present, _, error) = coerce_answer(&field, Some(&json!("a, z")));
    assert!(!present);
    assert_eq!(error, "'z' is not one of: a, b, c");
    let spec = json!({"type": "array", "items": {"enum": ["a", "b"]}, "maxItems": 1});
    let wide = field_of(&prop(spec));
    let (_, _, error) = coerce_answer(&wide, Some(&json!("a, b")));
    assert_eq!(error, "pick at most 1");
    let spec = json!({"type": "array", "items": {"enum": ["a", "b"]}, "minItems": 2});
    let narrow = field_of(&prop(spec));
    let (_, _, error) = coerce_answer(&narrow, Some(&json!("a")));
    assert_eq!(error, "pick at least 2");
}

// ── presentation: choices and hints ────────────────────────────────────────

#[test]
fn too_many_options_hide_rows_and_list_labels_in_the_hint() {
    let (asker, asked) = scripted(vec![json!({"outcome": "submitted", "answers": {"q0": "a"}})]);
    let schema = json!({"properties": {"x": {"type": "string", "enum": ["a", "b", "c", "d", "e"]}}});
    let _ = ask_form(&asker, "srv", "msg", &schema, &|| false);
    let first = &asked.lock().unwrap()[0][0];
    assert!(first.choices.is_none());
    assert!(first.question.contains("one of: a, b, c, d, e"));
}

#[test]
fn header_and_required_hint_render_in_the_first_question() {
    let (asker, asked) = scripted(vec![json!({"outcome": "submitted", "answers": {"q0": "v"}})]);
    let schema = json!({"properties": {"a": {"type": "string", "minLength": 1}}, "required": ["a"]});
    let outcome = ask_form(&asker, "srv", "msg", &schema, &|| false);
    assert_eq!(outcome.action, "accept");
    let question = asked.lock().unwrap()[0][0].question.clone();
    assert!(question.starts_with("srv asks: msg\n\n"));
    assert!(question.contains("required"));
}

// ── thread-local binding and observer guard ────────────────────────────────

#[test]
fn bound_form_asker_restores_the_previous_value() {
    clear_form_asker();
    assert!(current_form_asker().is_none());
    set_form_asker(fixed(json!({})));
    assert!(current_form_asker().is_some());
    {
        let _outer = bound_form_asker(None);
        assert!(current_form_asker().is_none());
        let _inner = bound_form_asker(Some(fixed(json!({}))));
        assert!(current_form_asker().is_some());
    }
    assert!(current_form_asker().is_some());
    clear_form_asker();
    assert!(current_form_asker().is_none());
}

#[test]
fn human_input_request_records_kind_prompt_and_outcome() {
    let mut guard = human_input_request("elicitation", "srv asks: msg");
    assert_eq!(guard.kind, "elicitation");
    assert_eq!(guard.prompt, "srv asks: msg");
    assert!(!guard.request_id.is_empty());
    guard.outcome = "accept".to_string();
    assert_eq!(guard.outcome, "accept");
}
