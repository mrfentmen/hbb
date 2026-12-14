//! Parity oracles for
//! `optional-skills/research/darwinian-evolver/templates/custom_problem_template.py`
//! @ a6d60ed (upstream has no dedicated test; every expectation below is
//! derived from the template source).

use hermes_tools::darwinian_custom_template::{
    self, CustomOrganism, DEFAULT_EVALUATOR_CONCURRENCY, DEFAULT_MAX_TOKENS,
    DEFAULT_MODEL_FALLBACK, DEFAULT_MUTATOR_CONCURRENCY, DEFAULT_NUM_ITERATIONS,
    INITIAL_ARTIFACT_PLACEHOLDER, MISSING_OPENROUTER_KEY_MESSAGE, MODEL_ENV_VAR,
    MUTATOR_PROMPT_TEMPLATE, OPENROUTER_BASE_URL, OPENROUTER_KEY_ENV_VAR, SNAPSHOTS_DIR_NAME,
};

fn pair(input: &str, expected: &str) -> (String, String) {
    (input.to_string(), expected.to_string())
}

#[test]
fn model_and_driver_constants_match_template() {
    assert_eq!(
        darwinian_custom_template::default_model(None),
        DEFAULT_MODEL_FALLBACK
    );
    assert_eq!(
        darwinian_custom_template::default_model(Some("")),
        DEFAULT_MODEL_FALLBACK
    );
    assert_eq!(
        darwinian_custom_template::default_model(Some("openai/gpt-4o")),
        "openai/gpt-4o"
    );
    assert_eq!(DEFAULT_MODEL_FALLBACK, "openai/gpt-4o-mini");
    assert_eq!(MODEL_ENV_VAR, "EVOLVER_MODEL");
    assert_eq!(OPENROUTER_KEY_ENV_VAR, "OPENROUTER_API_KEY");
    assert_eq!(
        MISSING_OPENROUTER_KEY_MESSAGE,
        "OPENROUTER_API_KEY is not set"
    );
    assert_eq!(OPENROUTER_BASE_URL, "https://openrouter.ai/api/v1");
    assert_eq!(DEFAULT_MAX_TOKENS, 1024);
    assert_eq!(DEFAULT_NUM_ITERATIONS, 3);
    assert_eq!(DEFAULT_MUTATOR_CONCURRENCY, 2);
    assert_eq!(DEFAULT_EVALUATOR_CONCURRENCY, 2);
    assert_eq!(SNAPSHOTS_DIR_NAME, "snapshots");
    assert_eq!(INITIAL_ARTIFACT_PLACEHOLDER, "TODO: starting artifact here");
    assert_eq!(
        CustomOrganism::new(INITIAL_ARTIFACT_PLACEHOLDER).artifact,
        "TODO: starting artifact here"
    );
}

#[test]
fn llm_error_marker_never_kills_run() {
    assert_eq!(
        darwinian_custom_template::llm_error_marker("Timeout", "timed out"),
        "<LLM_ERROR: Timeout: timed out>"
    );
}

#[test]
fn evaluate_all_passing_scores_one_and_stays_viable() {
    let trainable = vec![pair("a", "A"), pair("b", "B")];
    let holdout = vec![pair("c", "C")];
    let eval = darwinian_custom_template::evaluate_organism(
        |input| input.to_uppercase(),
        &trainable,
        &holdout,
    );
    assert_eq!(eval.score, 1.0);
    assert!(eval.is_viable);
    assert!(eval.trainable_failures.is_empty());
    assert!(eval.holdout_failures.is_empty());
}

#[test]
fn evaluate_records_ids_and_partial_score() {
    let trainable = vec![pair("in1", "want1"), pair("in2", "want2")];
    let holdout = vec![pair("h1", "want-h1")];
    let eval =
        darwinian_custom_template::evaluate_organism(|_| "wrong".to_string(), &trainable, &holdout);
    assert_eq!(eval.score, 0.0);
    assert!(eval.is_viable);
    assert_eq!(eval.trainable_failures.len(), 2);
    assert_eq!(eval.holdout_failures.len(), 1);
    assert_eq!(eval.trainable_failures[0].data_point_id, "trainable_0");
    assert_eq!(eval.trainable_failures[1].data_point_id, "trainable_1");
    assert_eq!(eval.holdout_failures[0].data_point_id, "holdout_0");
    assert_eq!(eval.trainable_failures[0].input, "in1");
    assert_eq!(eval.trainable_failures[0].expected, "want1");
    assert_eq!(eval.trainable_failures[0].actual, "wrong");

    // Two of three pass: score is 2/3, holdout failure keeps its id.
    let trainable = vec![pair("in1", "want1"), pair("in2", "bad")];
    let holdout = vec![pair("h1", "want-h1")];
    let eval = darwinian_custom_template::evaluate_organism(
        |input| {
            if input == "in2" {
                "other".to_string()
            } else if input == "h1" {
                "want-h1".to_string()
            } else {
                "want1".to_string()
            }
        },
        &trainable,
        &holdout,
    );
    assert!((eval.score - 2.0 / 3.0).abs() < f64::EPSILON);
    assert_eq!(eval.trainable_failures.len(), 1);
    assert!(eval.holdout_failures.is_empty());
    assert!(eval.is_viable);
}

#[test]
fn evaluate_empty_dataset_scores_zero_but_viable() {
    let eval = darwinian_custom_template::evaluate_organism(|_| String::new(), &[], &[]);
    assert_eq!(eval.score, 0.0);
    assert!(eval.is_viable);
}

#[test]
fn mutator_prompt_renders_all_four_slots() {
    let prompt = darwinian_custom_template::render_mutator_prompt("ART", "IN", "GOT", "WANT");
    assert!(prompt.contains("ART"));
    assert!(prompt.contains("IN"));
    assert!(prompt.contains("GOT"));
    assert!(prompt.contains("WANT"));
    assert!(!prompt.contains("{artifact}"));
    assert!(!prompt.contains("{input}"));
    assert!(!prompt.contains("{actual}"));
    assert!(!prompt.contains("{expected}"));
    // Template shape: artifact block, input block, produced block, wanted block.
    assert_eq!(prompt.matches("```").count(), 8);
    assert!(MUTATOR_PROMPT_TEMPLATE.contains("LAST triple-backtick block"));
}

#[test]
fn extract_uses_last_fence_block_and_strips_language_tag() {
    assert_eq!(
        darwinian_custom_template::extract_new_artifact("no fences"),
        None
    );
    assert_eq!(
        darwinian_custom_template::extract_new_artifact("only ``` one"),
        None
    );
    assert_eq!(
        darwinian_custom_template::extract_new_artifact("before ```python\nNEW\n``` after"),
        Some("NEW".to_string())
    );
    assert_eq!(
        darwinian_custom_template::extract_new_artifact("before ```sql\nSELECT 1\n``` after"),
        Some("SELECT 1".to_string())
    );
    // Last block wins.
    assert_eq!(
        darwinian_custom_template::extract_new_artifact("```old``` middle ```NEW```"),
        Some("NEW".to_string())
    );
    // First line with a leading space is content, not a tag.
    assert_eq!(
        darwinian_custom_template::strip_leading_language_tag("  indented\nbody"),
        "  indented\nbody"
    );
    // Long first line is content, not a tag.
    assert_eq!(
        darwinian_custom_template::strip_leading_language_tag(
            "this is a very long first line indeed\nbody"
        ),
        "this is a very long first line indeed\nbody"
    );
    assert_eq!(
        darwinian_custom_template::strip_leading_language_tag("plain"),
        "plain"
    );
}

#[test]
fn snapshot_path_and_progress_line_match_driver() {
    let path = darwinian_custom_template::snapshot_path("/tmp/out", 2);
    assert_eq!(path.to_string_lossy(), "/tmp/out/snapshots/iteration_2.pkl");
    assert_eq!(
        darwinian_custom_template::format_progress_line(1, 4, 0.666666),
        "iter=1 pop=4 best_score=0.667"
    );
    assert_eq!(
        darwinian_custom_template::format_progress_line(0, 1, 1.0),
        "iter=0 pop=1 best_score=1.000"
    );
}
