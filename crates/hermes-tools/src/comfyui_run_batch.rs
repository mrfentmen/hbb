//! Batch workflow runs with per-run parameter variation.
//!
//! PARITY: `optional-skills/creative/comfyui/scripts/run_batch.py` @ a6d60ed
//! (whole module, 243 lines).
//!
//! Two modes: `--count N` with `--randomize-seed`, or `--sweep '{...}'` as a
//! Cartesian product over parameter value lists. Each run writes into
//! `output-dir/run_NNNN/`.
//!
//! DOCUMENTED DIVERGENCES:
//! - Transport is the caller's job. `ComfyRunner` submit/monitor polling,
//!   `inject_params`, `extract_schema`, `download_outputs`, API-key
//!   resolution, workflow file IO, `ThreadPoolExecutor` parallelism, and the
//!   `log`/`emit_json` side effects are not reimplemented here. This module
//!   ports the pure planning, validation, mapping, and aggregation steps the
//!   tests can pin without network or filesystem access.
//! - Randomness is injected. Upstream `expand_sweep` calls
//!   `coerce_seed(None)` (uniform in `[SEED_MIN, SEED_MAX]`) per count-mode
//!   run when `--randomize-seed` is set. Here the caller supplies seeds via
//!   `next_seed`; tests pass a deterministic sequence.
//! - `sweep` values that are not lists wrap to a single choice, mirroring
//!   upstream `[sweep[k]] if not isinstance list`.

use serde_json::{Map, Value};

/// Default `--output-dir` when the flag is absent.
pub const DEFAULT_OUTPUT_DIR: &str = "./outputs/batch";

/// Default per-run timeout for standard workflows (seconds).
pub const DEFAULT_TIMEOUT_S: u64 = 300;

/// Default per-run timeout for video workflows (seconds).
pub const VIDEO_TIMEOUT_S: u64 = 900;

/// Upstream `_common.SEED_MIN`.
pub const SEED_MIN: i64 = 0;

/// Upstream `_common.SEED_MAX` (`2**63 - 1`).
pub const SEED_MAX: i64 = i64::MAX;

/// Upstream error when neither `--count` nor `--sweep` selects runs.
pub const MISSING_RUNS_ERROR: &str = "Specify --count N or --sweep '{...}'";

/// Upstream error when `--sweep` parses to a non-object.
pub const SWEEP_OBJECT_ERROR: &str = "--sweep must be a JSON object {param: [values]}";

/// Parse `--args` text. Blank/whitespace means `{}`; otherwise must be a JSON
/// object. Mirrors `json.loads(args.args) if args.args.strip() else {}`.
pub fn parse_base_args(text: &str) -> Result<Map<String, Value>, String> {
    if text.trim().is_empty() {
        return Ok(Map::new());
    }
    match serde_json::from_str::<Value>(text) {
        Ok(Value::Object(map)) => Ok(map),
        Ok(_) => Err("base args must be a JSON object".to_string()),
        Err(e) => Err(e.to_string()),
    }
}

/// Parse `--sweep` text. Blank/whitespace means `{}` (no sweep).
pub fn parse_sweep(text: &str) -> Result<Map<String, Value>, String> {
    if text.trim().is_empty() {
        return Ok(Map::new());
    }
    match serde_json::from_str::<Value>(text) {
        Ok(Value::Object(map)) => Ok(map),
        Ok(_) => Err(SWEEP_OBJECT_ERROR.to_string()),
        Err(e) => Err(e.to_string()),
    }
}

/// Keys of `sweep` whose value is an empty list. Upstream rejects these with
/// `--sweep parameters have empty value lists: [...]`.
pub fn sweep_empty_keys(sweep: &Map<String, Value>) -> Vec<String> {
    sweep
        .iter()
        .filter_map(|(k, v)| match v {
            Value::Array(items) if items.is_empty() => Some(k.clone()),
            _ => None,
        })
        .collect()
}

/// Python `repr` of a list of strings: `['a', 'b']` with single quotes.
/// Used only for the empty-sweep-value error so the message reads exactly
/// like upstream's `f"...{empty}"`.
pub fn python_str_list_repr(keys: &[String]) -> String {
    let mut out = String::from("[");
    for (i, key) in keys.iter().enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        out.push('\'');
        for ch in key.chars() {
            match ch {
                '\\' => out.push_str("\\\\"),
                '\'' => out.push_str("\\'"),
                _ => out.push(ch),
            }
        }
        out.push('\'');
    }
    out.push(']');
    out
}

/// Validate a parsed `--sweep` object. Returns the exact upstream error text
/// on failure. Mirrors the `emit_json({"error": ...}); return 1` arms.
pub fn validate_sweep(sweep: &Value) -> Result<(), String> {
    let map = match sweep {
        Value::Object(map) => map,
        _ => return Err(SWEEP_OBJECT_ERROR.to_string()),
    };
    let empty = sweep_empty_keys(map);
    if empty.is_empty() {
        return Ok(());
    }
    Err(format!(
        "--sweep parameters have empty value lists: {}",
        python_str_list_repr(&empty)
    ))
}

/// True when neither `--count` nor `--sweep` selects runs. Mirrors
/// `if args.count <= 0 and not args.sweep`.
pub fn missing_runs(count: i64, sweep_empty: bool) -> bool {
    count <= 0 && sweep_empty
}

/// True when a non-empty sweep overrides `--count`/`--randomize-seed`.
/// Upstream logs `--sweep set; ignoring --count / --randomize-seed ...`.
pub fn sweep_overrides_count(sweep_empty: bool, count: i64, randomize_seed: bool) -> bool {
    !sweep_empty && (count != 0 || randomize_seed)
}

/// Cartesian product of `sweep` over `base`. Non-list values act as a single
/// choice. Key order follows `sweep` iteration order.
pub fn expand_sweep_product(
    sweep: &Map<String, Value>,
    base: &Map<String, Value>,
) -> Vec<Map<String, Value>> {
    let keys: Vec<&String> = sweep.keys().collect();
    let choices: Vec<Vec<Value>> = keys
        .iter()
        .map(|k| match &sweep[*k] {
            Value::Array(items) => items.clone(),
            single => vec![single.clone()],
        })
        .collect();
    let mut runs = vec![base.clone()];
    for (key, values) in keys.iter().zip(choices.iter()) {
        let mut next = Vec::with_capacity(runs.len() * values.len());
        for prefix in &runs {
            for value in values {
                let mut merged = prefix.clone();
                merged.insert((*key).clone(), value.clone());
                next.push(merged);
            }
        }
        runs = next;
    }
    runs
}

/// Count-mode runs: `count` clones of `base`, each with a fresh seed when
/// `randomize_seed` is set. Seeds come from `next_seed`.
pub fn expand_count(
    base: &Map<String, Value>,
    count: usize,
    randomize_seed: bool,
    next_seed: &mut dyn FnMut() -> i64,
) -> Vec<Map<String, Value>> {
    let mut runs = Vec::with_capacity(count);
    for _ in 0..count {
        let mut args = base.clone();
        if randomize_seed {
            args.insert("seed".to_string(), Value::from(next_seed()));
        }
        runs.push(args);
    }
    runs
}

/// Mirror upstream `expand_sweep`: a non-empty sweep wins (Cartesian
/// product); otherwise count mode.
pub fn expand_runs(
    sweep: &Map<String, Value>,
    base: &Map<String, Value>,
    count: usize,
    randomize_seed: bool,
    next_seed: &mut dyn FnMut() -> i64,
) -> Vec<Map<String, Value>> {
    if sweep.is_empty() {
        expand_count(base, count, randomize_seed, next_seed)
    } else {
        expand_sweep_product(sweep, base)
    }
}

/// Per-run output directory leaf: `run_0007`. Mirrors `base_dir / f"run_{i:04d}"`.
pub fn run_dir_name(index: usize) -> String {
    format!("run_{index:04d}")
}

/// Resolve the effective per-run timeout. Non-positive requests fall back to
/// 900s for video workflows, 300s otherwise.
pub fn resolve_timeout(requested: i64, is_video_workflow: bool) -> u64 {
    if requested > 0 {
        return requested as u64;
    }
    if is_video_workflow {
        VIDEO_TIMEOUT_S
    } else {
        DEFAULT_TIMEOUT_S
    }
}

/// Upstream `{"status": "error", "error": "submission HTTP error", ...}` arm.
pub fn submission_http_error(args: &Map<String, Value>, body: &Value) -> Value {
    let mut out = Map::new();
    out.insert("status".to_string(), Value::from("error"));
    out.insert("error".to_string(), Value::from("submission HTTP error"));
    out.insert("details".to_string(), body.clone());
    out.insert("args".to_string(), Value::Object(args.clone()));
    Value::Object(out)
}

/// Upstream `{"status": "error", "error": "no prompt_id", ...}` arm.
pub fn missing_prompt_id(args: &Map<String, Value>, response: &Value) -> Value {
    let mut out = Map::new();
    out.insert("status".to_string(), Value::from("error"));
    out.insert("error".to_string(), Value::from("no prompt_id"));
    out.insert("response".to_string(), response.clone());
    out.insert("args".to_string(), Value::Object(args.clone()));
    Value::Object(out)
}

/// Upstream `{"status": "error", "error": "validation failed", ...}` arm.
pub fn validation_failed(args: &Map<String, Value>, node_errors: &Value) -> Value {
    let mut out = Map::new();
    out.insert("status".to_string(), Value::from("error"));
    out.insert("error".to_string(), Value::from("validation failed"));
    out.insert("node_errors".to_string(), node_errors.clone());
    out.insert("args".to_string(), Value::Object(args.clone()));
    Value::Object(out)
}

/// Upstream non-success passthrough: status, prompt id, details, args.
pub fn run_failed(prompt_id: &str, status: &str, data: &Value, args: &Map<String, Value>) -> Value {
    let mut out = Map::new();
    out.insert("status".to_string(), Value::from(status));
    out.insert("prompt_id".to_string(), Value::from(prompt_id));
    out.insert("details".to_string(), data.clone());
    out.insert("args".to_string(), Value::Object(args.clone()));
    Value::Object(out)
}

/// Upstream success shape: status, prompt id, args, outputs, warnings.
pub fn run_success(
    prompt_id: &str,
    args: &Map<String, Value>,
    outputs: &Value,
    warnings: &Value,
) -> Value {
    let mut out = Map::new();
    out.insert("status".to_string(), Value::from("success"));
    out.insert("prompt_id".to_string(), Value::from(prompt_id));
    out.insert("args".to_string(), Value::Object(args.clone()));
    out.insert("outputs".to_string(), outputs.clone());
    out.insert("warnings".to_string(), warnings.clone());
    Value::Object(out)
}

/// Status string of one result object (`"success"` or an error status).
pub fn result_status(result: &Value) -> &str {
    result
        .get("status")
        .and_then(Value::as_str)
        .unwrap_or("error")
}

/// True when the batch loop stops after this result: a failure without
/// `--continue-on-error`. Mirrors the `break` after the abort log line.
pub fn should_stop_after(result: &Value, continue_on_error: bool) -> bool {
    result_status(result) != "success" && !continue_on_error
}

/// Sort batch results by their `index` field, mirroring
/// `results.sort(key=lambda x: x.get("index", 0))`.
pub fn sort_results_by_index(results: &mut [Value]) {
    results.sort_by_key(|r| r.get("index").and_then(Value::as_u64).unwrap_or(0));
}

/// Final summary object. `failures` counts non-success results;
/// `completed` counts successes. Status is `success` only when zero failed.
pub fn summarize(total: usize, results: &[Value], output_dir: &str) -> Value {
    let completed = results
        .iter()
        .filter(|r| result_status(r) == "success")
        .count();
    let failed = results.len() - completed;
    let mut out = Map::new();
    out.insert(
        "status".to_string(),
        Value::from(if failed == 0 { "success" } else { "partial" }),
    );
    out.insert(
        "total".to_string(),
        Value::from(serde_json::Number::from(total as u64)),
    );
    out.insert(
        "completed".to_string(),
        Value::from(serde_json::Number::from(completed as u64)),
    );
    out.insert(
        "failed".to_string(),
        Value::from(serde_json::Number::from(failed as u64)),
    );
    out.insert(
        "output_dir".to_string(),
        Value::from(output_dir),
    );
    out.insert(
        "results".to_string(),
        Value::Array(results.to_vec()),
    );
    Value::Object(out)
}
