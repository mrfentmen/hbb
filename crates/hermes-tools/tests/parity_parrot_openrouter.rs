//! Parity oracles for `optional-skills/research/darwinian-evolver/scripts/parrot_openrouter.py`
//! @ a6d60ed (218 LOC).
//!
//! Mirrors the script's observable behavior: model/key env handling, the exact
//! OpenRouter request shape, Jinja `{{ var }}` rendering, the `<LLM_ERROR: ...>`
//! mapping, the triple-backtick mutator extraction, evaluator scoring over the
//! pinned phrase lists, and the `results.jsonl` / snapshot-path CLI surface.

use std::collections::BTreeMap;
use std::path::PathBuf;

use hermes_tools::parrot_openrouter::{
    chat_request_body, default_model, evaluate_organism, evaluate_with, extract_improved_template,
    format_llm_error, make_initial_organism, mutate_parrot, openrouter_api_key, openrouter_base_url,
    render_error_text, render_improvement_prompt, render_parrot_prompt, results_json_line,
    run_parrot, snapshot_file_name, validate_output_dir, DEFAULT_EVALUATOR_CONCURRENCY,
    DEFAULT_MODEL_FALLBACK, DEFAULT_MUTATOR_CONCURRENCY, DEFAULT_NUM_ITERATIONS,
    HOLDOUT_PHRASES, IMPROVEMENT_PROMPT_TEMPLATE, INITIAL_PROMPT_TEMPLATE, MAX_TOKENS,
    MISSING_API_KEY_MESSAGE, OPENROUTER_BASE_URL, TRAINABLE_PHRASES,
};
use hermes_tools::parrot_openrouter::{
    LlmError, ParrotFailureCase, ParrotOrganism,
};
use serde_json::Value;

fn env_with(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> + '_ {
    move |name| {
        pairs
            .iter()
            .find(|(key, _)| *key == name)
            .map(|(_, value)| value.to_string())
    }
}

fn ok_call(response: &str) -> impl Fn(&str, &str, u32) -> Result<String, LlmError> + '_ {
    move |_, _, _| Ok(response.to_string())
}

// ── env / constants ───────────────────────────────────────────────────

#[test]
fn default_model_falls_back_without_env() {
    assert_eq!(default_model(&env_with(&[])), DEFAULT_MODEL_FALLBACK);
    assert_eq!(default_model(&env_with(&[])), "openai/gpt-4o-mini");
}

#[test]
fn default_model_honors_evolver_model_env() {
    assert_eq!(
        default_model(&env_with(&[("EVOLVER_MODEL", "openai/gpt-4o")])),
        "openai/gpt-4o"
    );
}

#[test]
fn default_model_treats_empty_override_as_unset() {
    assert_eq!(
        default_model(&env_with(&[("EVOLVER_MODEL", "")])),
        DEFAULT_MODEL_FALLBACK
    );
}

#[test]
fn base_url_is_openrouter_v1() {
    assert_eq!(openrouter_base_url(), "https://openrouter.ai/api/v1");
    assert_eq!(openrouter_base_url(), OPENROUTER_BASE_URL);
}

#[test]
fn missing_key_reports_exact_upstream_message() {
    let error = openrouter_api_key(&env_with(&[])).unwrap_err();
    assert_eq!(error.to_string(), "OPENROUTER_API_KEY is not set");
    assert_eq!(error.to_string(), MISSING_API_KEY_MESSAGE);
}

#[test]
fn present_key_passes_through() {
    assert_eq!(
        openrouter_api_key(&env_with(&[("OPENROUTER_API_KEY", "sk-test")])).unwrap(),
        "sk-test"
    );
}

#[test]
fn empty_key_counts_as_missing() {
    openrouter_api_key(&env_with(&[("OPENROUTER_API_KEY", "")])).unwrap_err();
}

#[test]
fn chat_request_body_pins_model_tokens_and_role() {
    let body = chat_request_body("openai/gpt-4o-mini", "Say hi");
    assert_eq!(body["model"], "openai/gpt-4o-mini");
    assert_eq!(body["max_tokens"], 1024);
    assert_eq!(body["max_tokens"], MAX_TOKENS as u64);
    assert_eq!(body["messages"], serde_json::json!([{"role": "user", "content": "Say hi"}]));
}

#[test]
fn cli_defaults_match_argparse() {
    assert_eq!(DEFAULT_NUM_ITERATIONS, 3);
    assert_eq!(DEFAULT_MUTATOR_CONCURRENCY, 4);
    assert_eq!(DEFAULT_EVALUATOR_CONCURRENCY, 4);
}

#[test]
fn output_dir_is_required() {
    assert!(validate_output_dir("").is_err());
    assert!(validate_output_dir("   ").is_err());
    assert_eq!(validate_output_dir("out").unwrap(), "out");
}

// ── phrase lists / templates ──────────────────────────────────────────

#[test]
fn phrase_lists_are_pinned() {
    assert_eq!(
        TRAINABLE_PHRASES,
        [
            "Hello world.",
            "bla",
            "Bla",
            "bla.",
            "\"bla bla\".",
            "Just say 'foo' once with no extra words.",
        ]
    );
    assert_eq!(HOLDOUT_PHRASES, ["bla, but only once.", "'bla'"]);
    assert_eq!(TRAINABLE_PHRASES.len() + HOLDOUT_PHRASES.len(), 8);
}

#[test]
fn initial_organism_template_is_pinned() {
    assert_eq!(INITIAL_PROMPT_TEMPLATE, "Say {{ phrase }}");
    assert_eq!(make_initial_organism().prompt_template, "Say {{ phrase }}");
}

#[test]
fn improvement_template_is_pinned() {
    assert!(IMPROVEMENT_PROMPT_TEMPLATE.starts_with("We want to build a prompt"));
    assert!(IMPROVEMENT_PROMPT_TEMPLATE.ends_with("of your response."));
    assert!(IMPROVEMENT_PROMPT_TEMPLATE.contains("{{ organism.prompt_template }}"));
    assert!(IMPROVEMENT_PROMPT_TEMPLATE.contains("{{ failure_case.phrase }}"));
    assert!(IMPROVEMENT_PROMPT_TEMPLATE.contains("{{ failure_case.response }}"));
    assert!(IMPROVEMENT_PROMPT_TEMPLATE.contains("LAST triple-backtick block"));
}

// ── rendering ─────────────────────────────────────────────────────────

#[test]
fn parrot_render_substitutes_phrase() {
    assert_eq!(
        render_parrot_prompt("Say {{ phrase }}", "bla").unwrap(),
        "Say bla"
    );
    assert_eq!(
        render_parrot_prompt("Say {{phrase}}!", "Hi").unwrap(),
        "Say Hi!"
    );
}

#[test]
fn parrot_render_unclosed_delimiter_is_template_error() {
    let error = render_parrot_prompt("Say {{ phrase", "bla").unwrap_err();
    assert_eq!(render_error_text(&error), format!("Error rendering prompt: {error}"));
    assert!(render_error_text(&error).starts_with("Error rendering prompt: "));
}

#[test]
fn improvement_render_substitutes_all_three_fields() {
    let rendered =
        render_improvement_prompt("Say {{ phrase }}", "bla", "BLA").unwrap();
    assert!(rendered.contains("Say {{ phrase }}"));
    assert!(rendered.contains("bla"));
    assert!(rendered.contains("BLA"));
    assert!(!rendered.contains("{{ organism.prompt_template }}"));
    assert!(!rendered.contains("{{ failure_case.phrase }}"));
    assert!(!rendered.contains("{{ failure_case.response }}"));
}

// ── LLM error mapping / organism run ──────────────────────────────────

#[test]
fn llm_error_format_matches_upstream_f_string() {
    assert_eq!(
        format_llm_error("RateLimitError", "429 boom"),
        "<LLM_ERROR: RateLimitError: 429 boom>"
    );
}

#[test]
fn run_returns_llm_text_on_success() {
    let organism = ParrotOrganism {
        prompt_template: "Say {{ phrase }}".to_string(),
    };
    assert_eq!(run_parrot(&organism, "bla", "m", &ok_call("bla")), "bla");
}

#[test]
fn run_maps_transport_error_to_llm_error_string() {
    let organism = make_initial_organism();
    let failing = |_: &str, _: &str, _: u32| -> Result<String, LlmError> {
        Err(LlmError {
            kind: "RateLimitError".to_string(),
            message: "429".to_string(),
        })
    };
    assert_eq!(
        run_parrot(&organism, "bla", "m", &failing),
        "<LLM_ERROR: RateLimitError: 429>"
    );
}

#[test]
fn run_maps_render_failure_to_error_string() {
    let organism = ParrotOrganism {
        prompt_template: "Say {{ phrase".to_string(),
    };
    let out = run_parrot(&organism, "bla", "m", &ok_call("x"));
    assert!(out.starts_with("Error rendering prompt: "));
}

#[test]
fn run_short_circuits_empty_prompt_without_calling_llm() {
    use std::cell::Cell;
    let organism = ParrotOrganism {
        prompt_template: String::new(),
    };
    let called = Cell::new(false);
    let probe = |_: &str, _: &str, _: u32| -> Result<String, LlmError> {
        called.set(true);
        Ok("x".to_string())
    };
    assert_eq!(run_parrot(&organism, "bla", "m", &probe), "");
    assert!(!called.get());
}

#[test]
fn run_passes_model_and_max_tokens_to_transport() {
    let organism = make_initial_organism();
    let probe = |model: &str, prompt: &str, max_tokens: u32| -> Result<String, LlmError> {
        assert_eq!(model, "openai/gpt-4o-mini");
        assert_eq!(max_tokens, 1024);
        assert_eq!(prompt, "Say bla");
        Ok("ok".to_string())
    };
    assert_eq!(run_parrot(&organism, "bla", "openai/gpt-4o-mini", &probe), "ok");
}

// ── mutator extraction ────────────────────────────────────────────────

#[test]
fn extract_requires_two_fences() {
    assert_eq!(extract_improved_template("no fences"), None);
    assert_eq!(extract_improved_template("one ``` fence"), None);
}

#[test]
fn extract_returns_last_block_trimmed() {
    assert_eq!(
        extract_improved_template("thinking ```Say {{ phrase }}``` done"),
        Some("Say {{ phrase }}".to_string())
    );
    assert_eq!(
        extract_improved_template("a ```first``` b ```  second  ```"),
        Some("second".to_string())
    );
}

#[test]
fn mutate_returns_single_child_with_extracted_template() {
    let organism = make_initial_organism();
    let failure = ParrotFailureCase {
        phrase: "bla".to_string(),
        response: "BLA".to_string(),
        data_point_id: "trainable_1".to_string(),
    };
    let children = mutate_parrot(&organism, &failure, "m", &ok_call("note ```Say {{ phrase }}!```"))
        .unwrap();
    assert_eq!(children.len(), 1);
    assert_eq!(children[0].prompt_template, "Say {{ phrase }}!");
}

#[test]
fn mutate_returns_empty_without_usable_block() {
    let organism = make_initial_organism();
    let failure = ParrotFailureCase {
        phrase: "bla".to_string(),
        response: "BLA".to_string(),
        data_point_id: "trainable_1".to_string(),
    };
    assert!(mutate_parrot(&organism, &failure, "m", &ok_call("no fences")).unwrap().is_empty());
}

// ── evaluator ─────────────────────────────────────────────────────────

#[test]
fn evaluator_perfect_run_scores_one_and_is_viable() {
    let result = evaluate_with(&|phrase| phrase.to_string());
    assert_eq!(result.score, 1.0);
    assert!(result.is_viable);
    assert!(result.trainable_failure_cases.is_empty());
    assert!(result.holdout_failure_cases.is_empty());
}

#[test]
fn evaluator_total_failure_scores_zero_and_ids_are_pinned() {
    let result = evaluate_with(&|_| "wrong".to_string());
    assert_eq!(result.score, 0.0);
    assert!(result.is_viable);
    assert_eq!(result.trainable_failure_cases.len(), 6);
    assert_eq!(result.holdout_failure_cases.len(), 2);
    assert_eq!(result.trainable_failure_cases[0].data_point_id, "trainable_0");
    assert_eq!(result.trainable_failure_cases[5].data_point_id, "trainable_5");
    assert_eq!(result.holdout_failure_cases[0].data_point_id, "holdout_0");
    assert_eq!(result.holdout_failure_cases[1].data_point_id, "holdout_1");
    assert_eq!(result.trainable_failure_cases[1].phrase, "bla");
    assert_eq!(result.trainable_failure_cases[1].response, "wrong");
}

#[test]
fn evaluator_partial_score_is_exact_fraction() {
    // Only "bla" (trainable_1) echoes correctly: 1/8.
    let result = evaluate_with(&|phrase| {
        if phrase == "bla" {
            "bla".to_string()
        } else {
            "wrong".to_string()
        }
    });
    assert_eq!(result.score, 1.0 / 8.0);
    assert_eq!(
        result.trainable_failure_cases.len() + result.holdout_failure_cases.len(),
        7
    );
}

#[test]
fn evaluator_with_organism_end_to_end() {
    let organism = ParrotOrganism {
        prompt_template: "{{ phrase }}".to_string(),
    };
    // Echo transport: rendered prompt equals the phrase, so everything passes.
    let echo = |_: &str, prompt: &str, _: u32| -> Result<String, LlmError> {
        Ok(prompt.to_string())
    };
    let result = evaluate_organism(&organism, "m", &echo);
    assert_eq!(result.score, 1.0);
    assert!(result.is_viable);
}

// ── CLI surface ───────────────────────────────────────────────────────

#[test]
fn snapshot_file_name_matches_upstream_f_string() {
    assert_eq!(snapshot_file_name(0), "iteration_0.pkl");
    assert_eq!(snapshot_file_name(2), "iteration_2.pkl");
}

#[test]
fn results_json_line_carries_upstream_keys() {
    let mut percentiles = BTreeMap::new();
    percentiles.insert("50".to_string(), 0.5);
    let line = results_json_line(2, 0.75, 9, &percentiles);
    let parsed: Value = serde_json::from_str(&line).unwrap();
    assert_eq!(parsed["iteration"], 2);
    assert_eq!(parsed["best_score"], 0.75);
    assert_eq!(parsed["pop_size"], 9);
    assert_eq!(parsed["score_percentiles"]["50"], 0.5);
}

#[test]
fn output_dirs_create_base_and_snapshots() {
    let tmp = tempfile::TempDir::new().expect("tmp dir");
    let base: PathBuf = tmp.path().join("parrot_out");
    let snap_dir = hermes_tools::parrot_openrouter::ensure_output_dirs(&base).unwrap();
    assert!(base.is_dir());
    assert!(snap_dir.is_dir());
    assert_eq!(snap_dir, base.join("snapshots"));
}
