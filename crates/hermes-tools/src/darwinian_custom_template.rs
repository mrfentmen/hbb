//! Custom darwinian-evolver problem template, ported from
//! `optional-skills/research/darwinian-evolver/templates/custom_problem_template.py`
//! @ a6d60ed (240 LOC).
//!
//! Upstream is a copy-paste driver skeleton: an artifact organism, an
//! exact-match evaluator with trainable/holdout splits, an LLM mutator that
//! reads the last triple-backtick block, and an `EvolveProblemLoop` driver.
//! The LLM call (`_prompt_llm` via OpenRouter), the `Problem`/`EvolveProblemLoop`
//! wiring, and the hyperparameter CLI live in the skill-side Python driver;
//! this module ports every pure, offline-testable behavior so Rust drivers
//! render byte-identical prompts, score identically, and extract artifacts
//! identically.
//!
//! DOCUMENTED DIVERGENCES:
//! - Python `MyOrganism.run` raises `NotImplementedError` until the user fills
//!   the template; here `run` is an explicit `Fn(&str) -> String` parameter on
//!   [`evaluate_organism`], so there is no abstract method to stub.
//! - Python `MyEvaluator.TRAINABLE`/`HOLDOUT` are class attributes; here they
//!   are `&[(input, expected)]` slices passed to [`evaluate_organism`].
//! - Network (`OpenAI` client, `_prompt_llm` request) and the evolve loop
//!   (`EvolveProblemLoop.run`, pickle snapshots) are driver seams, not ported;
//!   the prompt text, error marker, snapshot file name, and progress line are.

use std::path::PathBuf;

/// Fallback when `EVOLVER_MODEL` is unset. Mirrors
/// `DEFAULT_MODEL = os.environ.get("EVOLVER_MODEL", "openai/gpt-4o-mini")`.
pub const DEFAULT_MODEL_FALLBACK: &str = "openai/gpt-4o-mini";

/// Name of the model override environment variable.
pub const MODEL_ENV_VAR: &str = "EVOLVER_MODEL";

/// Name of the required API key variable for the skill-side driver.
pub const OPENROUTER_KEY_ENV_VAR: &str = "OPENROUTER_API_KEY";

/// Message printed when the key is missing. Mirrors
/// `sys.exit("OPENROUTER_API_KEY is not set")`.
pub const MISSING_OPENROUTER_KEY_MESSAGE: &str = "OPENROUTER_API_KEY is not set";

/// Base URL the template driver points the OpenAI client at.
pub const OPENROUTER_BASE_URL: &str = "https://openrouter.ai/api/v1";

/// Default `max_tokens` for `_prompt_llm`.
pub const DEFAULT_MAX_TOKENS: u32 = 1024;

/// Driver defaults mirroring the `argparse` layer:
/// `--num_iterations` (3), `--mutator_concurrency` (2),
/// `--evaluator_concurrency` (2).
pub const DEFAULT_NUM_ITERATIONS: u32 = 3;
/// Default mutator concurrency from the template driver.
pub const DEFAULT_MUTATOR_CONCURRENCY: u32 = 2;
/// Default evaluator concurrency from the template driver.
pub const DEFAULT_EVALUATOR_CONCURRENCY: u32 = 2;

/// Placeholder the template ships as the starting artifact. Mirrors
/// `MyOrganism(artifact="TODO: starting artifact here")`.
pub const INITIAL_ARTIFACT_PLACEHOLDER: &str = "TODO: starting artifact here";

/// Subdirectory (under `--output_dir`) holding per-iteration snapshots.
pub const SNAPSHOTS_DIR_NAME: &str = "snapshots";

/// Mutator instruction. Byte-identical to upstream `MyMutator.PROMPT`
/// (after `.strip()`); `{artifact}`, `{input}`, `{actual}`, `{expected}`
/// are the four format slots.
pub const MUTATOR_PROMPT_TEMPLATE: &str = "The current artifact is:\n```\n{artifact}\n```\n\nOn this input:\n```\n{input}\n```\nit produced:\n```\n{actual}\n```\nbut we wanted:\n```\n{expected}\n```\n\nDiagnose what went wrong, then propose an improved version of the artifact.\nPut the new version in the LAST triple-backtick block of your response.";

/// What you are evolving. Mirrors `MyOrganism(artifact: str)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CustomOrganism {
    /// The artifact under evolution (prompt, regex, SQL, code block, ...).
    pub artifact: String,
}

impl CustomOrganism {
    /// Build an organism holding the given artifact.
    pub fn new(artifact: impl Into<String>) -> Self {
        Self {
            artifact: artifact.into(),
        }
    }
}

/// One scored mismatch. Mirrors `MyFailureCase(input, expected, actual)`
/// plus the `data_point_id` the evaluator assigns (`trainable_{i}` /
/// `holdout_{i}`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CustomFailureCase {
    /// Test input that failed.
    pub input: String,
    /// Wanted output.
    pub expected: String,
    /// What `run` returned.
    pub actual: String,
    /// `trainable_{i}` or `holdout_{i}`.
    pub data_point_id: String,
}

impl CustomFailureCase {
    /// Build a failure case with an explicit id.
    pub fn new(
        input: impl Into<String>,
        expected: impl Into<String>,
        actual: impl Into<String>,
        data_point_id: impl Into<String>,
    ) -> Self {
        Self {
            input: input.into(),
            expected: expected.into(),
            actual: actual.into(),
            data_point_id: data_point_id.into(),
        }
    }
}

/// Score for one organism. Mirrors `EvaluationResult(score,
/// trainable_failure_cases, holdout_failure_cases, is_viable=True)`.
#[derive(Debug, Clone, PartialEq)]
pub struct CustomEvaluation {
    /// Fraction of passing points, `0.0` when there are no points.
    pub score: f64,
    /// Failures on the set the mutator may see.
    pub trainable_failures: Vec<CustomFailureCase>,
    /// Failures on the held-out set the mutator never sees.
    pub holdout_failures: Vec<CustomFailureCase>,
    /// Always `true` upstream: a 0-score organism is sampled less often,
    /// never blocked.
    pub is_viable: bool,
}

/// Resolve the model name. `None` (env unset) yields the fallback.
pub fn default_model(env_value: Option<&str>) -> String {
    match env_value {
        Some(value) if !value.is_empty() => value.to_string(),
        _ => DEFAULT_MODEL_FALLBACK.to_string(),
    }
}

/// Marker `_prompt_llm` returns when one LLM call fails, so a bad response
/// never kills the run. Mirrors
/// `f"<LLM_ERROR: {type(e).__name__}: {e}>"`.
pub fn llm_error_marker(error_name: &str, detail: &str) -> String {
    format!("<LLM_ERROR: {error_name}: {detail}>")
}

/// Score an organism with exact-match (`actual != expected`) semantics.
/// `run` is the template's `MyOrganism.run` slot; `trainable`/`holdout` are
/// the `MyEvaluator.TRAINABLE`/`HOLDOUT` slots.
pub fn evaluate_organism(
    run: impl Fn(&str) -> String,
    trainable: &[(String, String)],
    holdout: &[(String, String)],
) -> CustomEvaluation {
    let mut trainable_failures = Vec::new();
    let mut holdout_failures = Vec::new();
    for (i, (input, expected)) in trainable.iter().enumerate() {
        let actual = run(input);
        if actual != *expected {
            trainable_failures.push(CustomFailureCase::new(
                input.clone(),
                expected.clone(),
                actual,
                format!("trainable_{i}"),
            ));
        }
    }
    for (i, (input, expected)) in holdout.iter().enumerate() {
        let actual = run(input);
        if actual != *expected {
            holdout_failures.push(CustomFailureCase::new(
                input.clone(),
                expected.clone(),
                actual,
                format!("holdout_{i}"),
            ));
        }
    }
    let total = trainable.len() + holdout.len();
    let failed = trainable_failures.len() + holdout_failures.len();
    let score = if total == 0 {
        0.0
    } else {
        (total - failed) as f64 / total as f64
    };
    CustomEvaluation {
        score,
        trainable_failures,
        holdout_failures,
        is_viable: true,
    }
}

/// Render `MyMutator.PROMPT` for one failure case.
pub fn render_mutator_prompt(artifact: &str, input: &str, actual: &str, expected: &str) -> String {
    MUTATOR_PROMPT_TEMPLATE
        .replace("{artifact}", artifact)
        .replace("{input}", input)
        .replace("{actual}", actual)
        .replace("{expected}", expected)
}

/// Strip one leading fence-info tag (`python`, `sql`, ...) exactly like the
/// template: only when the first line is non-empty, does not start with a
/// space, and is shorter than 20 characters.
pub fn strip_leading_language_tag(block: &str) -> &str {
    match block.find('\n') {
        None => block,
        Some(index) => {
            let (first_line, rest) = block.split_at(index);
            let rest = &rest[1..];
            if !first_line.is_empty()
                && !first_line.starts_with(' ')
                && first_line.chars().count() < 20
            {
                rest
            } else {
                block
            }
        }
    }
}

/// Extract the proposed artifact from an LLM reply: the last triple-backtick
/// block, stripped, minus an opening language tag. `None` when the reply
/// holds fewer than two fences (`len(parts) < 3`), mirroring `return []`.
pub fn extract_new_artifact(response: &str) -> Option<String> {
    let parts: Vec<&str> = response.split("```").collect();
    if parts.len() < 3 {
        return None;
    }
    let block = parts[parts.len() - 2].trim();
    Some(strip_leading_language_tag(block).to_string())
}

/// Snapshot file for one loop iteration. Mirrors
/// `out / "snapshots" / f"iteration_{snap.iteration}.pkl"`.
pub fn snapshot_path(output_dir: &str, iteration: u64) -> PathBuf {
    PathBuf::from(output_dir)
        .join(SNAPSHOTS_DIR_NAME)
        .join(format!("iteration_{iteration}.pkl"))
}

/// Progress line printed per snapshot. Mirrors
/// `f"iter={...} pop={...} best_score={best.score:.3f}"`.
pub fn format_progress_line(iteration: u64, population_size: usize, best_score: f64) -> String {
    format!("iter={iteration} pop={population_size} best_score={best_score:.3}")
}
