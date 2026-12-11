//! Parity oracles for `tools/mcp/elicitation_form.py` @ a6d60ed,
//! reached through the `tools/mcp_elicitation_form.py` shim.
//! Upstream tests: `tests/tools/mcp/test_mcp_elicitation_form.py`
//! (form flow, coercion, deadline, enum ambiguity).

use std::cell::RefCell;
use std::collections::HashMap;

use hermes_tools::mcp_elicitation_form::{
    ask_consent, ask_form, bound_form_asker, coerce_answer, collect_form, current_form_asker,
    field_choices, field_hint, is_rfc3339_date_time, match_option, parse_form, unsubmitted_action,
    AskReply, FieldKind,
};
use serde_json::{json, Value};

fn val(v: &str) -> Value {
    Value::String(v.to_string())
}

fn reply(pairs: &[(&str, &str)]) -> AskReply {
    AskReply::submitted(
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), val(v)))
            .collect(),
    )
}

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

#[test]
fn form_answers_reach_the_server_typed_and_validated() {
    let asked: RefCell<Vec<Vec<hermes_tools::mcp_elicitation_form::AskQuestion>>> =
        RefCell::new(Vec::new());
    let fields = parse_form(&form_schema());
    let header = "test asks: Set up the new project";
    let outcome = collect_form(
        &|questions| {
            let n = asked.borrow().len();
            asked.borrow_mut().push(questions.to_vec());
            if n == 0 {
                // name too short, seats not a number: both re-asked, rest kept.
                return reply(&[("q0", "A"), ("q1", "rust"), ("q2", "Yes"), ("q3", "many")]);
            }
            reply(&[("q0", "hermes-demo"), ("q1", "3")])
        },
        &fields,
        header,
        &|| false,
    );
    assert_eq!(outcome.action, "accept");
    let content = outcome.content.expect("accept carries content");
    assert_eq!(content["project_name"], json!("hermes-demo"));
    assert_eq!(content["language"], json!("rust"));
    assert_eq!(content["private"], json!(true));
    assert_eq!(content["seats"], json!(3));
    let asked = asked.borrow();
    let first_choices: Vec<Option<Vec<String>>> =
        asked[0].iter().map(|q| q.choices.clone()).collect();
    assert_eq!(
        first_choices,
        vec![
            None,
            Some(vec![
                "python".to_string(),
                "rust".to_string(),
                "go".to_string()
            ]),
            Some(vec!["Yes".to_string(), "No".to_string()]),
            None,
        ]
    );
    assert!(asked[0][0].question.contains("Set up the new project"));
    assert_eq!(asked[1].len(), 2);
    assert!(asked[1][0].question.contains("at least 2 characters"));
}

#[test]
fn dismissed_or_skipped_form_never_accepts() {
    let fields = parse_form(&form_schema());
    for (outcome, action) in [("cancelled", "cancel"), ("submitted-empty", "decline")] {
        let result = if outcome == "submitted-empty" {
            collect_form(
                &|_| AskReply::submitted(HashMap::new()),
                &fields,
                "h",
                &|| false,
            )
        } else {
            collect_form(
                &|_| AskReply {
                    outcome: "cancelled".to_string(),
                    answers: HashMap::new(),
                },
                &fields,
                "h",
                &|| false,
            )
        };
        assert_eq!(result.action, action);
        assert!(result.content.is_none());
    }
    assert_eq!(unsubmitted_action("cancelled"), "cancel");
    assert_eq!(unsubmitted_action("timed_out"), "cancel");
    assert_eq!(unsubmitted_action("undelivered"), "decline");
    assert_eq!(unsubmitted_action("bogus"), "cancel");
}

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
    for (spec, answer, value) in cases {
        let field = &parse_form(&json!({"properties": {"x": spec}}))[0];
        assert_eq!(coerce_answer(field, Some(&val(answer))), (true, Some(value), String::new()), "{spec:?} {answer}");
    }
}

#[test]
fn invalid_answers_are_reasked() {
    let cases: Vec<(Value, &str)> = vec![
        (json!({"type": "number"}), "inf"),
        (json!({"type": "number"}), "NaN"),
        (json!({"type": "number"}), "1e999"),
        (json!({"type": "integer"}), "2.5"),
        (json!({"type": "string", "format": "uri"}), "not a uri"),
        (json!({"type": "string", "format": "date-time"}), "2026-10-25T09:30:00"),
        (json!({"type": "string", "format": "date-time"}), "2026-10-25"),
        (json!({"type": "string", "format": "date"}), "20261025"),
        (json!({"type": "boolean"}), "maybe"),
        (json!({"type": "string", "minLength": 3}), "ab"),
    ];
    for (spec, answer) in cases {
        let field = &parse_form(&json!({"properties": {"x": spec}}))[0];
        let (present, _value, error) = coerce_answer(field, Some(&val(answer)));
        assert!(!present && !error.is_empty(), "{spec:?} {answer}");
    }
}

#[test]
fn no_question_opens_after_the_deadline() {
    use hermes_tools::clarify::MAX_QUESTIONS;
    let mut props = serde_json::Map::new();
    for i in 0..MAX_QUESTIONS + 1 {
        props.insert(format!("f{i}"), json!({"type": "string"}));
    }
    let schema = Value::Object({
        let mut m = serde_json::Map::new();
        m.insert("type".to_string(), json!("object"));
        m.insert("properties".to_string(), Value::Object(props));
        m
    });
    let fields = parse_form(&schema);
    let asked = RefCell::new(0);
    let ended = RefCell::new(false);
    // The user answers the first batch only after the server got its cancel:
    // the flag flips during batch one, so batch two must never open.
    let outcome = collect_form(
        &|questions| {
            *asked.borrow_mut() += 1;
            assert_eq!(*asked.borrow(), 1);
            ended.replace(true);
            AskReply::submitted(
                questions
                    .iter()
                    .map(|q| (q.qid.clone(), val("x")))
                    .collect(),
            )
        },
        &fields,
        "h",
        &|| *ended.borrow(),
    );
    assert_eq!(outcome.action, "cancel");
    assert_eq!(*asked.borrow(), 1);
}

#[test]
fn enum_pick_is_never_swapped_for_another_option() {
    let field = &parse_form(&json!({"properties": {"region": {"type": "string", "enum": ["US", "us"]}}}))[0];
    assert_eq!(
        coerce_answer(field, Some(&val("us"))),
        (true, Some(json!("us")), String::new())
    );
    assert_eq!(
        coerce_answer(field, Some(&val("US"))),
        (true, Some(json!("US")), String::new())
    );
    let (present, value, error) = coerce_answer(field, Some(&val("Us")));
    assert!(!present && value.is_none());
    assert_eq!(error, "'Us' is not one of: US, us");
    assert!(match_option(field, "us").is_some());
    assert!(match_option(field, "Us").is_none());
}

#[test]
fn skipping_every_optional_field_declines() {
    let schema = json!({"type": "object", "properties": {"note": {"type": "string"}, "rating": {"type": "integer"}}});
    let outcome = ask_form(
        &|_| AskReply::submitted(HashMap::new()),
        "srv",
        "msg",
        &schema,
        &|| false,
    );
    assert_eq!(outcome.action, "decline");
    assert!(outcome.content.is_none());
}

#[test]
fn persistent_bad_answers_decline_after_reasks() {
    let schema = json!({"type": "object", "properties": {"n": {"type": "integer"}}, "required": ["n"]});
    let calls = RefCell::new(0);
    let outcome = ask_form(
        &|questions| {
            *calls.borrow_mut() += 1;
            AskReply::submitted(
                questions.iter().map(|q| (q.qid.clone(), val("nope"))).collect(),
            )
        },
        "srv",
        "msg",
        &schema,
        &|| false,
    );
    assert_eq!(outcome.action, "decline");
    // Initial ask plus MAX_REASKS retries.
    assert_eq!(*calls.borrow(), 3);
}

#[test]
fn options_cover_enum_names_and_oneof_const() {
    let with_names = &parse_form(&json!({"properties": {"c": {"type": "string", "enum": ["a", "b"], "enumNames": ["Alpha"]}}}))[0];
    assert_eq!(with_names.kind, FieldKind::Enum);
    assert_eq!(
        with_names.options,
        vec![(json!("a"), "Alpha".to_string()), (json!("b"), "b".to_string())]
    );
    let oneof = &parse_form(&json!({"properties": {"d": {"oneOf": [{"const": "allow_once", "title": "Allow once"}, {"const": "deny"}]}}}))[0];
    assert_eq!(
        oneof.options,
        vec![
            (json!("allow_once"), "Allow once".to_string()),
            (json!("deny"), "deny".to_string())
        ]
    );
    assert_eq!(
        coerce_answer(oneof, Some(&val("Allow once"))),
        (true, Some(json!("allow_once")), String::new())
    );
    let multi = &parse_form(&json!({"properties": {"m": {"type": "array", "items": {"enum": ["x", "y"]}, "minItems": 1, "maxItems": 2}}}))[0];
    assert_eq!(multi.kind, FieldKind::Multi);
    assert_eq!(
        coerce_answer(multi, Some(&val("x, y"))),
        (true, Some(json!(["x", "y"])), String::new())
    );
    assert_eq!(
        coerce_answer(multi, Some(&json!(["x", "zzz"]))).2,
        "'zzz' is not one of: x, y"
    );
    let (present, _, error) = coerce_answer(multi, Some(&val("")));
    assert!(!present && error.is_empty());
}

#[test]
fn hints_choices_and_questions_match_upstream_shapes() {
    let req = &parse_form(&json!({"properties": {"s": {"type": "string", "minLength": 2}}, "required": ["s"]}}))[0];
    assert!(field_hint(req).contains("required"));
    assert!(field_choices(req).is_none());
    let boolean = &parse_form(&json!({"properties": {"b": {"type": "boolean"}}}))[0];
    assert_eq!(field_choices(boolean), Some(vec!["Yes".to_string(), "No".to_string()]));
    assert_eq!(
        coerce_answer(boolean, Some(&val("off"))),
        (true, Some(json!(false)), String::new())
    );
    let big: Vec<Value> = (0..6).map(|i| json!(format!("o{i}"))).collect();
    let many = &parse_form(&json!({"properties": {"e": {"type": "string", "enum": big}}}))[0];
    assert!(field_choices(many).is_none());
    assert!(field_hint(many).contains("one of: "));
    let q = hermes_tools::mcp_elicitation_form::build_question(req, "H", "bad");
    assert!(q.question.starts_with("H\n\n"));
    assert!(q.question.contains("⚠ bad"));
}

#[test]
fn consent_accepts_only_yes() {
    let yes = ask_consent(&|_| reply(&[("q0", "Yes")]), "srv asks: go?");
    assert_eq!(yes.action, "accept");
    assert_eq!(yes.content, Some(HashMap::new()));
    let no = ask_consent(&|_| reply(&[("q0", "No")]), "srv asks: go?");
    assert_eq!(no.action, "decline");
    let cancelled = ask_consent(
        &|_| AskReply { outcome: "timed_out".to_string(), answers: HashMap::new() },
        "srv asks: go?",
    );
    assert_eq!(cancelled.action, "cancel");
}

#[test]
fn rfc3339_gate_rejects_missing_offset_and_bad_dates() {
    assert!(is_rfc3339_date_time("2026-10-25T09:30:00Z"));
    assert!(!is_rfc3339_date_time("2026-10-25T09:30:00"));
    assert!(!is_rfc3339_date_time("2026-13-25T09:30:00Z"));
    let fmt = hermes_tools::mcp_elicitation_form::format_error("date", "2026-02-30");
    assert_eq!(fmt, "'2026-02-30' is not a valid date");
    assert!(hermes_tools::mcp_elicitation_form::format_error("bogus-fmt", "x").is_empty());
}

#[test]
fn blank_takes_default_and_required_is_named() {
    let with_default = &parse_form(
        &json!({"properties": {"s": {"type": "string", "default": "hi"}}, "required": ["s"]}),
    )[0];
    assert_eq!(
        coerce_answer(with_default, None),
        (true, Some(json!("hi")), String::new())
    );
    let required = &parse_form(&json!({"properties": {"s": {"type": "string"}}, "required": ["s"]}))[0];
    assert_eq!(
        coerce_answer(required, Some(&val("  "))),
        (false, None, "this field is required".to_string())
    );
    assert!(parse_form(&json!({"nope": 1})).is_empty());
}

#[test]
fn asker_binding_is_thread_local_and_restores() {
    assert!(current_form_asker().is_none());
    let asker: hermes_tools::mcp_elicitation_form::FormAsker =
        std::sync::Arc::new(|_| AskReply::submitted(HashMap::new()));
    {
        let _guard = bound_form_asker(Some(asker));
        assert!(current_form_asker().is_some());
    }
    assert!(current_form_asker().is_none());
}
