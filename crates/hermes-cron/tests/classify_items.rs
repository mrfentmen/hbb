//! Parity tests for `cron/scripts/classify_items.py` @ a6d60ed.
//!
//! Upstream has no dedicated test module; these cases derive from the script's
//! pure helpers (`_load_items`, `_item_id`, `_build_prompt`, `_parse_scores`,
//! `_render_text`) and its main-flow thresholds/exit codes. Classifier calls
//! are injected only in tests, never in production.
//! Executable check deferred to CI (RULES §0.1).

use std::collections::BTreeMap;

use hermes_cron::classify_items::{
    build_prompt, classify, item_id, load_items, parse_scores, render_text, OutputFormat,
};
use serde_json::{json, Map, Value};

fn map(value: Value) -> Map<String, Value> {
    value.as_object().unwrap().clone()
}

fn one_item(input: &str) -> Vec<Map<String, Value>> {
    load_items(input).unwrap()
}

#[test]
fn load_items_accepts_empty_list_wrapper_and_single_object() {
    assert!(one_item("  \t\n").is_empty());

    let items = one_item(r#"[{"id":1}, 7, {"id":2}]"#);
    assert_eq!(items.len(), 2, "non-dict entries are skipped");
    assert_eq!(items[0]["id"], json!(1));
    assert_eq!(items[1]["id"], json!(2));

    let wrapped = one_item(r#"{"items":[{"id":"x"}]}"#);
    assert_eq!(wrapped.len(), 1);
    assert_eq!(wrapped[0]["id"], json!("x"));

    let single = one_item(r#"{"id":"solo"}"#);
    assert_eq!(single.len(), 1);
    assert_eq!(single[0]["id"], json!("solo"));
}

#[test]
fn invalid_input_reports_upstream_exit_code_two() {
    let broken = load_items("{oops").unwrap_err();
    assert_eq!(broken.exit_code(), 2);
    assert!(broken.to_string().contains("not valid JSON"));

    let shape = load_items("42").unwrap_err();
    assert_eq!(shape.exit_code(), 2);
    assert!(shape.to_string().contains("expected a JSON list"));
}

#[test]
fn item_id_uses_first_truthy_key_then_index() {
    let item = map(json!({"id": "", "guid": "g", "message_id": "m", "url": "u"}));
    assert_eq!(item_id(&item, 3), "g");

    let numeric = map(json!({"id": 42}));
    assert_eq!(item_id(&numeric, 0), "42");

    let fallback = map(json!({"id": 0, "url": "", "link": null}));
    assert_eq!(item_id(&fallback, 4), "item-4");
}

#[test]
fn prompt_shows_salient_fields_in_view_key_order() {
    let items = vec![
        map(json!({"title": "T", "body": "B", "extra": "E"})),
        map(json!({"subject": "S"})),
    ];
    let prompt = build_prompt(&items, "Urgent if X");
    assert!(prompt.starts_with("USER IMPORTANCE CRITERIA:\nUrgent if X\n\nITEMS:"));
    assert!(
        prompt.contains("[0] {\"title\": \"T\", \"body\": \"B\"}"),
        "{prompt}"
    );
    assert!(!prompt.contains("extra"), "{prompt}");
    assert!(prompt.contains("[1] {\"subject\": \"S\"}"), "{prompt}");
    assert!(prompt
        .ends_with("\nReturn the JSON array of scores now (one object per item, same order)."));
}

#[test]
fn prompt_truncates_each_item_view_to_1200_chars() {
    let items = vec![map(json!({"text": "x".repeat(1300)}))];
    let prompt = build_prompt(&items, "criteria");
    let line = prompt
        .lines()
        .find(|line| line.starts_with("[0] "))
        .unwrap();
    let rendered = line.strip_prefix("[0] ").unwrap();
    assert_eq!(rendered.chars().count(), 1200);
}

#[test]
fn scores_tolerate_fences_and_first_bracket_block() {
    let fenced = r#"```json
[{"index":0,"score":9},{"index":1,"score":2},{"index":5,"score":10}]
```"#;
    let scores = parse_scores(fenced, 2);
    assert_eq!(scores.len(), 2);
    assert_eq!(scores.get(&0).unwrap()["score"], json!(9));
    assert_eq!(scores.get(&1).unwrap()["score"], json!(2));

    let fragment = parse_scores("noise [{\"index\":1,\"score\":8}] trailing", 2);
    assert_eq!(fragment.len(), 1);
    assert_eq!(fragment.get(&1).unwrap()["score"], json!(8));
}

#[test]
fn unparseable_scores_are_dropped_not_faked() {
    assert!(parse_scores("not json", 2).is_empty());
    assert!(parse_scores("[1, 2]", 2).is_empty());
    assert!(parse_scores("[{\"index\":1.5,\"score\":9}]", 2).is_empty());
}

#[test]
fn text_output_surfaces_only_scores_at_or_above_threshold() {
    let input = r#"[
        {"id":"a","title":"Alpha","url":"https://a"},
        {"id":"b","subject":"Beta","link":"https://b"},
        {"id":"c","summary":"Gamma"}
    ]"#;
    let scores = json!([
        {"index":0,"score":9,"reason":"because"},
        {"index":1,"score":7},
        {"index":2,"score":6}
    ]);
    let out = classify(input, "urgent", 7, OutputFormat::Text, |_| {
        Ok::<String, String>(scores.to_string())
    })
    .unwrap();
    assert_eq!(
        out,
        "## [9/10] Alpha\nhttps://a\n_because_\n\n## [7/10] Beta\nhttps://b\n"
    );
}

#[test]
fn json_output_keeps_id_score_reason_and_item() {
    let input = r#"[{"id":"a","title":"Alpha"}]"#;
    let out = classify(input, "urgent", 7, OutputFormat::Json, |_| {
        Ok::<String, String>(r#"[{"index":0,"score":10}]"#.to_owned())
    })
    .unwrap();
    assert!(out.starts_with("[\n  {"), "{out}");
    assert!(out.ends_with("}\n]\n"), "{out}");

    let parsed: Value = serde_json::from_str(out.trim()).unwrap();
    assert_eq!(parsed[0]["id"], json!("a"));
    assert_eq!(parsed[0]["score"], json!(10));
    assert_eq!(parsed[0]["reason"], json!(""));
    assert_eq!(parsed[0]["item"]["title"], json!("Alpha"));
}

#[test]
fn quiet_intervals_never_call_the_classifier() {
    let mut called = false;
    let empty = classify("   ", "criteria", 7, OutputFormat::Text, |_| {
        called = true;
        Ok::<String, String>("[]".to_owned())
    })
    .unwrap();
    assert!(empty.is_empty());
    assert!(!called);

    let below = classify(r#"[{"id":1}]"#, "criteria", 7, OutputFormat::Text, |_| {
        called = true;
        Ok::<String, String>(r#"[{"index":0,"score":1}]"#.to_owned())
    })
    .unwrap();
    assert!(below.is_empty());
    assert!(
        called,
        "non-empty input still scores once before staying silent"
    );
}

#[test]
fn classifier_failure_is_exit_code_four() {
    let error = classify(r#"[{"id":1}]"#, "criteria", 7, OutputFormat::Text, |_| {
        Err::<String, String>("model down".to_owned())
    })
    .unwrap_err();
    assert_eq!(error.exit_code(), 4);
    assert!(error.to_string().contains("model down"));
}

#[test]
fn prompt_carries_criteria_and_every_item_index() {
    let input = r#"[{"id":"a"},{"id":"b"}]"#;
    let mut seen = String::new();
    classify(input, "MY-CRITERIA", 7, OutputFormat::Text, |prompt| {
        seen = prompt.to_owned();
        Ok::<String, String>("[]".to_owned())
    })
    .unwrap();
    assert!(seen.contains("MY-CRITERIA"), "{seen}");
    assert!(seen.contains("[0]"), "{seen}");
    assert!(seen.contains("[1]"), "{seen}");
}

#[test]
fn format_choices_match_upstream() {
    assert_eq!(OutputFormat::parse("text"), Some(OutputFormat::Text));
    assert_eq!(OutputFormat::parse("json"), Some(OutputFormat::Json));
    assert_eq!(OutputFormat::parse("xml"), None);
}

#[test]
fn render_text_keeps_upstream_block_shape() {
    let items = one_item(r#"[{"id":"a","summary":"Fallback"}]"#);
    let mut scores = BTreeMap::new();
    scores.insert(
        0usize,
        Value::Object(map(
            json!({"score": 8, "reason": "why", "url": "https://ignored"}),
        )),
    );
    let rows = hermes_cron::classify_items::surfaced(&items, &scores, 7);
    assert_eq!(render_text(&rows), "## [8/10] Fallback\n_why_");
}
