//! Parity tests for `optional-skills/creative/comfyui/scripts/run_batch.py`
//! @ a6d60ed (whole module, 243 lines).
//!
//! Oracle: the upstream script body. Network (`ComfyRunner`), workflow
//! injection, schema extraction, and downloads stay with the caller; these
//! tests pin the pure planning, validation, mapping, and aggregation steps.

use hermes_tools::comfyui_run_batch::{
    MISSING_RUNS_ERROR, SWEEP_OBJECT_ERROR, expand_count, expand_runs, expand_sweep_product,
    missing_prompt_id, missing_runs, parse_base_args, parse_sweep, python_str_list_repr,
    resolve_timeout, run_dir_name, run_failed, run_success, should_stop_after,
    sort_results_by_index, submission_http_error, summarize, sweep_empty_keys,
    sweep_overrides_count, validate_sweep, validation_failed,
};
use serde_json::{Map, Value, json};

fn obj(pairs: &[(&str, Value)]) -> Map<String, Value> {
    let mut map = Map::new();
    for (k, v) in pairs {
        map.insert((*k).to_string(), v.clone());
    }
    map
}

/// Count mode without `--randomize-seed` clones the base args untouched.
#[test]
fn count_mode_clones_base_without_seed() {
    let base = obj(&[("prompt", json!("a cat"))]);
    let mut calls = 0;
    let runs = expand_count(&base, 2, false, &mut || {
        calls += 1;
        7
    });
    assert_eq!(runs.len(), 2);
    assert_eq!(runs[0], base);
    assert_eq!(runs[1], base);
    assert_eq!(calls, 0);
}

/// Count mode with `--randomize-seed` sets one fresh seed per run.
#[test]
fn count_mode_randomize_sets_per_run_seed() {
    let base = obj(&[("prompt", json!("a cat"))]);
    let mut seeds = vec![11, 22].into_iter();
    let runs = expand_count(&base, 2, true, &mut || seeds.next().unwrap());
    assert_eq!(runs[0].get("seed"), Some(&json!(11)));
    assert_eq!(runs[1].get("seed"), Some(&json!(22)));
    assert_eq!(runs[0].get("prompt"), Some(&json!("a cat")));
}

/// Sweep mode takes the Cartesian product; scalar values act as one choice.
#[test]
fn sweep_mode_is_cartesian_product() {
    let base = obj(&[("prompt", json!("x"))]);
    let sweep = obj(&[("seed", json!([1, 2])), ("steps", json!(20))]);
    let runs = expand_sweep_product(&sweep, &base);
    assert_eq!(runs.len(), 2);
    assert_eq!(runs[0].get("seed"), Some(&json!(1)));
    assert_eq!(runs[1].get("seed"), Some(&json!(2)));
    assert_eq!(runs[0].get("steps"), Some(&json!(20)));
    assert_eq!(runs[0].get("prompt"), Some(&json!("x")));
}

/// A non-empty sweep wins over `--count` (upstream ignores count then).
#[test]
fn nonempty_sweep_ignores_count() {
    let base = Map::new();
    let sweep = obj(&[("seed", json!([1, 2, 3]))]);
    let mut calls = 0;
    let runs = expand_runs(&sweep, &base, 99, true, &mut || {
        calls += 1;
        1
    });
    assert_eq!(runs.len(), 3);
    assert_eq!(calls, 0);
}

/// Missing-runs guard mirrors `if args.count <= 0 and not args.sweep`.
#[test]
fn missing_runs_guard_matches_upstream() {
    assert!(missing_runs(0, true));
    assert!(missing_runs(-3, true));
    assert!(!missing_runs(2, true));
    assert!(!missing_runs(0, false));
    assert_eq!(MISSING_RUNS_ERROR, "Specify --count N or --sweep '{...}'");
}

/// Non-object sweep is rejected with the exact upstream text.
#[test]
fn non_object_sweep_rejected() {
    assert_eq!(
        validate_sweep(&json!([1, 2])).unwrap_err(),
        SWEEP_OBJECT_ERROR
    );
    assert_eq!(
        parse_sweep("[1,2]").unwrap_err(),
        SWEEP_OBJECT_ERROR
    );
}

/// Empty value lists name every offending key in Python-repr form.
#[test]
fn empty_sweep_lists_name_keys() {
    let sweep = obj(&[("seed", json!([])), ("steps", json!([20]))]);
    assert_eq!(sweep_empty_keys(&sweep), vec!["seed".to_string()]);
    let err = validate_sweep(&Value::Object(sweep)).unwrap_err();
    assert_eq!(
        err,
        "--sweep parameters have empty value lists: ['seed']"
    );
    assert_eq!(
        python_str_list_repr(&["a".to_string(), "b".to_string()]),
        "['a', 'b']"
    );
}

/// `--sweep` present with `--count`/`--randomize-seed` means sweep wins.
#[test]
fn sweep_overrides_count_flag() {
    assert!(sweep_overrides_count(false, 4, false));
    assert!(sweep_overrides_count(false, 0, true));
    assert!(!sweep_overrides_count(false, 0, false));
    assert!(!sweep_overrides_count(true, 4, true));
}

/// `--args` blank means `{}`; objects pass through; scalars rejected.
#[test]
fn base_args_parsing_matches_upstream() {
    assert!(parse_base_args("").unwrap().is_empty());
    assert!(parse_base_args("   ").unwrap().is_empty());
    let parsed = parse_base_args(r#"{"prompt": "hi"}"#).unwrap();
    assert_eq!(parsed.get("prompt"), Some(&json!("hi")));
    assert!(parse_base_args("[1]").is_err());
}

/// Run directories are zero-padded to four digits.
#[test]
fn run_dirs_are_zero_padded() {
    assert_eq!(run_dir_name(0), "run_0000");
    assert_eq!(run_dir_name(7), "run_0007");
    assert_eq!(run_dir_name(123), "run_0123");
}

/// Timeout falls back to 300s, or 900s for video workflows.
#[test]
fn timeout_defaults_match_upstream() {
    assert_eq!(resolve_timeout(0, false), 300);
    assert_eq!(resolve_timeout(-5, false), 300);
    assert_eq!(resolve_timeout(0, true), 900);
    assert_eq!(resolve_timeout(60, true), 60);
}

/// Submission HTTP errors keep the body under `details` with the args.
#[test]
fn submission_error_shape() {
    let args = obj(&[("seed", json!(1))]);
    let out = submission_http_error(&args, &json!({"code": 500}));
    assert_eq!(out.get("status"), Some(&json!("error")));
    assert_eq!(out.get("error"), Some(&json!("submission HTTP error")));
    assert_eq!(out.get("details"), Some(&json!({"code": 500})));
    assert_eq!(out.get("args"), Some(&Value::Object(args)));
}

/// Missing prompt id and validation failure keep their upstream keys.
#[test]
fn submit_outcome_shapes() {
    let args = Map::new();
    let missing = missing_prompt_id(&args, &json!({"ok": true}));
    assert_eq!(missing.get("error"), Some(&json!("no prompt_id")));
    assert_eq!(missing.get("response"), Some(&json!({"ok": true})));

    let failed = validation_failed(&args, &json!({"1": {"e": 1}}));
    assert_eq!(failed.get("error"), Some(&json!("validation failed")));
    assert_eq!(failed.get("node_errors"), Some(&json!({"1": {"e": 1}})));
}

/// Non-success monitor results pass status/details through with prompt id.
#[test]
fn failed_run_passthrough() {
    let args = Map::new();
    let out = run_failed("pid-1", "timeout", &json!([1]), &args);
    assert_eq!(out.get("status"), Some(&json!("timeout")));
    assert_eq!(out.get("prompt_id"), Some(&json!("pid-1")));
    assert_eq!(out.get("details"), Some(&json!([1])));
}

/// Success results carry prompt id, args, outputs, and warnings.
#[test]
fn success_run_shape() {
    let args = obj(&[("seed", json!(3))]);
    let out = run_success("pid-9", &args, &json!(["a.png"]), &json!(["w"]));
    assert_eq!(out.get("status"), Some(&json!("success")));
    assert_eq!(out.get("prompt_id"), Some(&json!("pid-9")));
    assert_eq!(out.get("outputs"), Some(&json!(["a.png"])));
    assert_eq!(out.get("warnings"), Some(&json!(["w"])));
}

/// The loop stops on failure unless `--continue-on-error` is set.
#[test]
fn abort_logic_matches_upstream() {
    let ok = json!({"status": "success"});
    let bad = json!({"status": "error"});
    assert!(!should_stop_after(&ok, false));
    assert!(should_stop_after(&bad, false));
    assert!(!should_stop_after(&bad, true));
}

/// Summary counts successes, sorts by index in the caller, and flips status.
#[test]
fn summary_status_and_counts() {
    let mut results = vec![
        json!({"status": "error", "index": 1}),
        json!({"status": "success", "index": 0}),
    ];
    sort_results_by_index(&mut results);
    assert_eq!(results[0].get("index"), Some(&json!(0)));

    let full = summarize(2, &results, "./outputs/batch");
    assert_eq!(full.get("status"), Some(&json!("partial")));
    assert_eq!(full.get("total"), Some(&json!(2)));
    assert_eq!(full.get("completed"), Some(&json!(1)));
    assert_eq!(full.get("failed"), Some(&json!(1)));
    assert_eq!(full.get("output_dir"), Some(&json!("./outputs/batch")));

    let clean = summarize(1, &[json!({"status": "success", "index": 0})], "o");
    assert_eq!(clean.get("status"), Some(&json!("success")));
}
