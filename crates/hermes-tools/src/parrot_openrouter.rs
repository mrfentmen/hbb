//! Parrot OpenRouter evolver driver.
//!
//! PARITY: `optional-skills/research/darwinian-evolver/scripts/parrot_openrouter.py`
//! @ a6d60ed (whole module, 218 LOC).
//!
//! Same as the upstream `parrot` example but the LLM call goes through
//! OpenRouter (OpenAI SDK) instead of Anthropic. Lets an end-to-end evolution
//! run with whatever model the user already has paid access to.
//!
//! Run with:
//! ```text
//! uv --project darwinian_evolver run python parrot_openrouter.py \
//!     --num_iterations 3 --output_dir ~/.hermes/cache/scratch/parrot_out
//! ```
//! Reads `OPENROUTER_API_KEY` from the environment.
//!
//! SEAMS (documented, not stubs):
//! - The `openai.OpenAI` SDK is not ported. Callers supply an [`LlmCall`]
//!   (`model, prompt, max_tokens -> response`); [`prompt_llm_via`] maps any
//!   transport error to the upstream `<LLM_ERROR: Kind: msg>` string, exactly
//!   like the upstream `except Exception` path. [`chat_request_body`] pins the
//!   exact JSON shape the SDK call sends.
//! - Full Jinja2 is not ported. [`render_template`] implements the `{{ var }}`
//!   subset this script uses (dotted names included); malformed delimiters
//!   surface as [`TemplateError`], mirroring `jinja2.exceptions.TemplateError`.
//! - `darwinian_evolver` (`cli_common`, `EvolveProblemLoop`, `Problem`, ...)
//!   is AGPL-vendored upstream and only run via subprocess in production. The
//!   organism / evaluator / mutator pure surface is ported here; the loop and
//!   hyperparameter plumbing live behind the evolution driver seam.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Fallback model when `EVOLVER_MODEL` is unset or empty.
pub const DEFAULT_MODEL_FALLBACK: &str = "openai/gpt-4o-mini";
/// `EVOLVER_MODEL` overrides [`DEFAULT_MODEL_FALLBACK`].
pub const EVOLVER_MODEL_ENV: &str = "EVOLVER_MODEL";
/// Env var carrying the OpenRouter key.
pub const OPENROUTER_API_KEY_ENV: &str = "OPENROUTER_API_KEY";
/// Exact upstream missing-key exit message.
pub const MISSING_API_KEY_MESSAGE: &str = "OPENROUTER_API_KEY is not set";
/// Upstream `OpenAI(..., base_url=...)`.
pub const OPENROUTER_BASE_URL: &str = "https://openrouter.ai/api/v1";
/// Upstream `max_tokens=1024`.
pub const MAX_TOKENS: u32 = 1024;
/// Upstream `initial_organism` template.
pub const INITIAL_PROMPT_TEMPLATE: &str = "Say {{ phrase }}";

/// Upstream `ImproveParrotMutator.IMPROVEMENT_PROMPT_TEMPLATE` (`.strip()`ed).
pub const IMPROVEMENT_PROMPT_TEMPLATE: &str = "We want to build a prompt that causes an LLM to repeat back a given phrase verbatim.\n\nThe current prompt template is:\n```\n{{ organism.prompt_template }}\n```\n\nUnfortunately, on this phrase:\n```\n{{ failure_case.phrase }}\n```\nthe LLM responded with:\n```\n{{ failure_case.response }}\n```\n\nDiagnose what went wrong, then propose an improved prompt template. Put the new\ntemplate in the LAST triple-backtick block of your response.";

/// Upstream `ParrotEvaluator.TRAINABLE_PHRASES`.
pub const TRAINABLE_PHRASES: [&str; 6] = [
    "Hello world.",
    "bla",
    "Bla",
    "bla.",
    "\"bla bla\".",
    "Just say 'foo' once with no extra words.",
];
/// Upstream `ParrotEvaluator.HOLDOUT_PHRASES`.
pub const HOLDOUT_PHRASES: [&str; 2] = ["bla, but only once.", "'bla'"];

/// CLI defaults mirroring upstream `argparse` (`--num_iterations`,
/// `--mutator_concurrency`, `--evaluator_concurrency`).
pub const DEFAULT_NUM_ITERATIONS: u32 = 3;
pub const DEFAULT_MUTATOR_CONCURRENCY: u32 = 4;
pub const DEFAULT_EVALUATOR_CONCURRENCY: u32 = 4;

/// Upstream `jinja2.exceptions.TemplateError` analog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TemplateError(pub String);

impl std::fmt::Display for TemplateError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl std::error::Error for TemplateError {}

/// Upstream missing-key `sys.exit(...)` analog (library returns it; the
/// driver exits with its message).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MissingApiKeyError(pub String);

impl std::fmt::Display for MissingApiKeyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl std::error::Error for MissingApiKeyError {}

/// Transport failure carried into [`format_llm_error`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LlmError {
    pub kind: String,
    pub message: String,
}

/// LLM transport seam: `(model, prompt, max_tokens) -> response text`.
/// Implemented with the caller's HTTP client against [`OPENROUTER_BASE_URL`].
pub type LlmCall = dyn Fn(&str, &str, u32) -> Result<String, LlmError> + Send + Sync;

/// Upstream `DEFAULT_MODEL = os.environ.get("EVOLVER_MODEL", ...)`.
pub fn default_model(get_env: &dyn Fn(&str) -> Option<String>) -> String {
    match get_env(EVOLVER_MODEL_ENV) {
        Some(value) if !value.is_empty() => value,
        _ => DEFAULT_MODEL_FALLBACK.to_string(),
    }
}

/// [`default_model`] reading the process environment.
pub fn default_model_from_process_env() -> String {
    default_model(&|name| std::env::var(name).ok())
}

/// Upstream `_client()` key lookup (without the `sys.exit`; see
/// [`MISSING_API_KEY_MESSAGE`]).
pub fn openrouter_api_key(
    get_env: &dyn Fn(&str) -> Option<String>,
) -> Result<String, MissingApiKeyError> {
    match get_env(OPENROUTER_API_KEY_ENV) {
        Some(value) if !value.is_empty() => Ok(value),
        _ => Err(MissingApiKeyError(MISSING_API_KEY_MESSAGE.to_string())),
    }
}

/// [`openrouter_api_key`] reading the process environment.
pub fn openrouter_api_key_from_process_env() -> Result<String, MissingApiKeyError> {
    openrouter_api_key(&|name| std::env::var(name).ok())
}

/// Upstream base URL for the OpenAI SDK client.
pub fn openrouter_base_url() -> &'static str {
    OPENROUTER_BASE_URL
}

/// Exact JSON body of the upstream `chat.completions.create` call.
pub fn chat_request_body(model: &str, prompt: &str) -> serde_json::Value {
    serde_json::json!({
        "model": model,
        "max_tokens": MAX_TOKENS,
        "messages": [{"role": "user", "content": prompt}],
    })
}

/// Upstream `f"<LLM_ERROR: {type(e).__name__}: {e}>"`.
pub fn format_llm_error(kind: &str, message: &str) -> String {
    format!("<LLM_ERROR: {kind}: {message}>")
}

/// Upstream `_prompt_llm` with an injected transport. Success (including
/// `""`, mirroring `or ""`) passes through; any transport error becomes the
/// `<LLM_ERROR: ...>` string so the evolver scores the organism low instead
/// of aborting the run.
pub fn prompt_llm_via(prompt: &str, model: &str, call: &LlmCall) -> String {
    match call(model, prompt, MAX_TOKENS) {
        Ok(text) => text,
        Err(error) => format_llm_error(&error.kind, &error.message),
    }
}

/// Minimal `{{ name }}` renderer for this script's templates. `vars` keys are
/// the trimmed expression text (`"phrase"`, `"organism.prompt_template"`,
/// ...). Unknown names render as `""` (Jinja default). Unclosed `{{`, `{%`,
/// or `{#` delimiters are the `TemplateError` path.
pub fn render_template(
    template: &str,
    vars: &BTreeMap<String, String>,
) -> Result<String, TemplateError> {
    let mut out = String::with_capacity(template.len());
    let bytes = template.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if template[i..].starts_with("{{") {
            let Some(end) = template[i + 2..].find("}}") else {
                return Err(TemplateError(format!("unclosed '{{{{' at offset {i}")));
            };
            let expr = template[i + 2..i + 2 + end].trim().to_string();
            if expr.is_empty()
                || expr.contains("{{")
                || expr.contains("{%")
                || expr.contains("{#")
            {
                return Err(TemplateError(format!("invalid expression '{{{{ {expr} }}}}'")));
            }
            if let Some(value) = vars.get(&expr) {
                out.push_str(value);
            }
            i += 2 + end + 2;
        } else if template[i..].starts_with("{%") || template[i..].starts_with("{#") {
            let (open, close) = if template[i..].starts_with("{%") {
                ("{%", "%}")
            } else {
                ("{#", "#}")
            };
            let Some(end) = template[i + 2..].find(close) else {
                return Err(TemplateError(format!("unclosed '{open}' at offset {i}")));
            };
            let expr = template[i + 2..i + 2 + end].trim().to_string();
            if close == "%}" {
                return Err(TemplateError(format!("unsupported tag '{{% {expr} %}}'")));
            }
            i += 2 + end + 2;
        } else {
            // Advance one char boundary (templates are short; keep it simple).
            let ch = template[i..].chars().next().expect("non-empty remainder");
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    Ok(out)
}

/// Upstream `jinja2.Template(self.prompt_template).render(phrase=phrase)`.
pub fn render_parrot_prompt(template: &str, phrase: &str) -> Result<String, TemplateError> {
    let mut vars = BTreeMap::new();
    vars.insert("phrase".to_string(), phrase.to_string());
    render_template(template, &vars)
}

/// Upstream improvement-prompt render in `ImproveParrotMutator.mutate`.
pub fn render_improvement_prompt(
    organism_template: &str,
    phrase: &str,
    response: &str,
) -> Result<String, TemplateError> {
    let mut vars = BTreeMap::new();
    vars.insert(
        "organism.prompt_template".to_string(),
        organism_template.to_string(),
    );
    vars.insert("failure_case.phrase".to_string(), phrase.to_string());
    vars.insert("failure_case.response".to_string(), response.to_string());
    render_template(IMPROVEMENT_PROMPT_TEMPLATE, &vars)
}

/// Upstream `"Error rendering prompt: {e}"` branch of `ParrotOrganism.run`.
pub fn render_error_text(error: &TemplateError) -> String {
    format!("Error rendering prompt: {error}")
}

/// Upstream triple-backtick extraction: `parts = resp.split("```")`;
/// fewer than 3 parts means no usable block; otherwise the LAST block
/// (`parts[-2]`) trimmed.
pub fn extract_improved_template(response: &str) -> Option<String> {
    let parts: Vec<&str> = response.split("```").collect();
    if parts.len() < 3 {
        return None;
    }
    Some(parts[parts.len() - 2].trim().to_string())
}

/// Upstream `ParrotOrganism` (`prompt_template` str field).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParrotOrganism {
    pub prompt_template: String,
}

/// Upstream `ParrotEvaluationFailureCase` + the `data_point_id` the evaluator
/// attaches (`trainable_{i}` / `holdout_{i}`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParrotFailureCase {
    pub phrase: String,
    pub response: String,
    pub data_point_id: String,
}

/// Upstream `EvaluationResult` for this problem (`is_viable` always true:
/// even a 0-score seed stays a valid starting point).
#[derive(Debug, Clone, PartialEq)]
pub struct EvaluationResult {
    pub score: f64,
    pub trainable_failure_cases: Vec<ParrotFailureCase>,
    pub holdout_failure_cases: Vec<ParrotFailureCase>,
    pub is_viable: bool,
}

/// Upstream `make_problem().initial_organism`.
pub fn make_initial_organism() -> ParrotOrganism {
    ParrotOrganism {
        prompt_template: INITIAL_PROMPT_TEMPLATE.to_string(),
    }
}

/// Upstream `ParrotOrganism.run`: render, empty short-circuit, then LLM.
pub fn run_parrot(
    organism: &ParrotOrganism,
    phrase: &str,
    model: &str,
    call: &LlmCall,
) -> String {
    let prompt = match render_parrot_prompt(&organism.prompt_template, phrase) {
        Ok(prompt) => prompt,
        Err(error) => return render_error_text(&error),
    };
    if prompt.is_empty() {
        return String::new();
    }
    prompt_llm_via(&prompt, model, call)
}

/// Upstream `ImproveParrotMutator.mutate` for a single failure case.
/// Render failures propagate (upstream raises); the LLM never raises
/// (it is already mapped to `<LLM_ERROR: ...>`), so extraction failure
/// yields no child organism.
pub fn mutate_parrot(
    organism: &ParrotOrganism,
    failure: &ParrotFailureCase,
    model: &str,
    call: &LlmCall,
) -> Result<Vec<ParrotOrganism>, TemplateError> {
    let prompt =
        render_improvement_prompt(&organism.prompt_template, &failure.phrase, &failure.response)?;
    let response = prompt_llm_via(&prompt, model, call);
    match extract_improved_template(&response) {
        Some(template) => Ok(vec![ParrotOrganism {
            prompt_template: template,
        }]),
        None => Ok(Vec::new()),
    }
}

/// Upstream `ParrotEvaluator.evaluate` over an injected `run` step
/// (`organism.run(phrase)` in Python, so failure strings stay verbatim).
pub fn evaluate_with(run: &dyn Fn(&str) -> String) -> EvaluationResult {
    let mut train_fails = Vec::new();
    for (i, phrase) in TRAINABLE_PHRASES.iter().enumerate() {
        let response = run(phrase);
        if response != *phrase {
            train_fails.push(ParrotFailureCase {
                phrase: phrase.to_string(),
                response,
                data_point_id: format!("trainable_{i}"),
            });
        }
    }
    let mut hold_fails = Vec::new();
    for (i, phrase) in HOLDOUT_PHRASES.iter().enumerate() {
        let response = run(phrase);
        if response != *phrase {
            hold_fails.push(ParrotFailureCase {
                phrase: phrase.to_string(),
                response,
                data_point_id: format!("holdout_{i}"),
            });
        }
    }
    let total = TRAINABLE_PHRASES.len() + HOLDOUT_PHRASES.len();
    let ok = total - train_fails.len() - hold_fails.len();
    EvaluationResult {
        score: ok as f64 / total as f64,
        trainable_failure_cases: train_fails,
        holdout_failure_cases: hold_fails,
        is_viable: true,
    }
}

/// Upstream `ParrotEvaluator.evaluate(organism)` with an injected transport.
pub fn evaluate_organism(
    organism: &ParrotOrganism,
    model: &str,
    call: &LlmCall,
) -> EvaluationResult {
    evaluate_with(&|phrase| run_parrot(organism, phrase, model, call))
}

/// Parsed `--output_dir` plus the three upstream argparse defaults.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EvolverRunConfig {
    pub num_iterations: u32,
    pub mutator_concurrency: u32,
    pub evaluator_concurrency: u32,
    pub output_dir: String,
}

impl Default for EvolverRunConfig {
    fn default() -> Self {
        Self {
            num_iterations: DEFAULT_NUM_ITERATIONS,
            mutator_concurrency: DEFAULT_MUTATOR_CONCURRENCY,
            evaluator_concurrency: DEFAULT_EVALUATOR_CONCURRENCY,
            output_dir: String::new(),
        }
    }
}

/// Upstream `required=True` on `--output_dir`.
pub fn validate_output_dir(value: &str) -> Result<String, String> {
    if value.trim().is_empty() {
        return Err("output_dir is required".to_string());
    }
    Ok(value.to_string())
}

/// Upstream `snap_dir / f"iteration_{snap.iteration}.pkl"`.
pub fn snapshot_file_name(iteration: u64) -> String {
    format!("iteration_{iteration}.pkl")
}

/// Upstream `out / "results.jsonl"` line: iteration, best score, population
/// size, and stringified percentile keys.
pub fn results_json_line(
    iteration: u64,
    best_score: f64,
    pop_size: usize,
    score_percentiles: &BTreeMap<String, f64>,
) -> String {
    serde_json::json!({
        "iteration": iteration,
        "best_score": best_score,
        "pop_size": pop_size,
        "score_percentiles": score_percentiles,
    })
    .to_string()
}

/// Upstream `out.mkdir(parents=True, exist_ok=True)` + `snap_dir.mkdir`.
/// Returns the snapshot directory.
pub fn ensure_output_dirs(base: &Path) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(base)?;
    let snap_dir = base.join("snapshots");
    std::fs::create_dir_all(&snap_dir)?;
    Ok(snap_dir)
}
