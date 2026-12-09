//! Parity oracles for `scripts/ci/verify_uv_lock.py` @ `a6d60ed`.
//!
//! Upstream: `tests/ci/test_repo_guard_checks.py`
//! (`test_uv_lock_verdict_and_review_status`,
//! `test_uv_lock_retries_only_registry_failures`).
//!
//! The fake check mirrors upstream's `FAKE_CHECK` shell stub: it reads a plan
//! file (`o`/`s`/`n`/`h` per attempt), consumes the first character, and
//! behaves like the real `--check-lock` for that outcome. Shell/subprocess
//! cases are POSIX-only, matching upstream's
//! `@pytest.mark.platforms("posix")`.
//!
//! No executable check is run by the agent: `cargo test` is deferred to CI.

#[path = "../src/verify_uv_lock.rs"]
mod verify_uv_lock;

use std::time::Duration;
use verify_uv_lock::{
    action_required, default_check_command, is_registry_unreachable, publish, stale_status,
    stale_summary, status_line, timeout_status, unreachable_status, Verdict, ARTIFACT, ATTEMPTS,
    CHECK_COMMAND, CHECK_TEXT, CHECK_TIMEOUT, RETRY_DELAYS_SECS,
};

#[cfg(unix)]
use std::path::{Path, PathBuf};
#[cfg(unix)]
use verify_uv_lock::{run_check_with, run_guard, verify_with};

// --- Constants mirror the upstream module -----------------------------------

#[test]
fn constants_match_upstream() {
    assert_eq!(
        CHECK_COMMAND,
        ["python", "-m", "pm.build_env", "--source", ".", "--check-lock"]
    );
    assert_eq!(CHECK_TEXT, "python -m pm.build_env --source . --check-lock");
    assert_eq!(default_check_command(), CHECK_TEXT.split(' ').map(str::to_string).collect::<Vec<_>>());
    assert_eq!(RETRY_DELAYS_SECS, [5, 15, 45]);
    assert_eq!(ATTEMPTS, 3);
    assert_eq!(CHECK_TIMEOUT, Duration::from_secs(600));
    assert_eq!(ARTIFACT, "uv-lockfile");
    assert_eq!(Verdict::InSync.as_str(), "in-sync");
    assert_eq!(Verdict::Stale.as_str(), "stale");
    assert_eq!(Verdict::Unreachable.as_str(), "unreachable");
    assert_eq!(Verdict::TimedOut.as_str(), "timed-out");
}

// --- Registry-unreachable pattern --------------------------------------------

#[test]
fn registry_pattern_matches_each_upstream_alternative() {
    for text in [
        "error: Request failed after 3 retries",
        "Failed to fetch https://pypi.org/simple/",
        "error sending request for url",
        "connection reset by peer",
        "connection closed before message completed",
        "timed out while resolving dependencies",
        "REQUEST FAILED AFTER 3 RETRIES",
    ] {
        assert!(
            is_registry_unreachable(text),
            "expected registry failure: {text:?}"
        );
    }
}

#[test]
fn registry_pattern_rejects_deterministic_and_success_output() {
    for text in [
        "error: The lockfile at uv.lock needs to be updated",
        "Resolved 300 packages",
        "",
    ] {
        assert!(
            !is_registry_unreachable(text),
            "expected deterministic output: {text:?}"
        );
    }
}

// --- Stale summary and review statuses -----------------------------------------

#[test]
fn stale_summary_carries_the_upstream_fix() {
    let summary = stale_summary();
    assert!(summary.starts_with("## ❌ uv.lock is out of sync"), "{summary:?}");
    assert!(summary.contains(CHECK_TEXT), "{summary:?}");
    assert!(summary.contains("hermes pm lock"), "{summary:?}");
    assert!(summary.contains("uv sync --frozen --extra all"), "{summary:?}");
    assert!(summary.ends_with('\n'), "{summary:?}");
}

#[test]
fn review_statuses_match_upstream_titles_and_source() {
    let unreachable = unreachable_status();
    assert_eq!(unreachable.len(), 1);
    assert_eq!(unreachable[0].source, "uv.lock check");
    assert_eq!(unreachable[0].results.len(), 1);
    assert_eq!(unreachable[0].results[0].kind, "action_required");
    assert_eq!(
        unreachable[0].results[0].title,
        "uv.lock check could not reach PyPI"
    );
    assert!(
        unreachable[0].results[0].summary.contains("after 3 attempts"),
        "{:?}",
        unreachable[0].results[0].summary
    );

    let timeout = timeout_status();
    assert_eq!(timeout[0].results[0].title, "uv.lock check timed out");
    assert!(
        timeout[0].results[0].summary.contains("600s"),
        "{:?}",
        timeout[0].results[0].summary
    );

    let stale = stale_status();
    assert_eq!(stale[0].results[0].title, "uv.lock out of sync");
    assert_eq!(
        stale[0].results[0].summary,
        "uv.lock is out of sync with pyproject.toml."
    );
    assert!(
        stale[0].results[0].how_to_fix.contains("hermes pm lock"),
        "{:?}",
        stale[0].results[0].how_to_fix
    );
}

#[test]
fn status_line_is_a_review_status_line_with_compact_json() {
    let line = status_line(&stale_status());
    assert!(line.starts_with("review_status="), "{line:?}");
    assert!(line.ends_with('\n'), "{line:?}");
    let body = line
        .strip_prefix("review_status=")
        .expect("prefix")
        .trim_end();
    let parsed: serde_json::Value = serde_json::from_str(body).expect("parse status");
    assert_eq!(parsed[0]["source"], "uv.lock check");
    assert_eq!(parsed[0]["results"][0]["title"], "uv.lock out of sync");
    assert!(!body.contains(": "), "expected compact separators: {body:?}");
}

#[test]
fn action_required_keeps_detail_when_present() {
    let status = action_required("src", "title", "summary", "fix", Some("detail"));
    let line = status_line(&status);
    let body = line.strip_prefix("review_status=").expect("prefix").trim_end();
    let parsed: serde_json::Value = serde_json::from_str(body).expect("parse status");
    assert_eq!(parsed[0]["results"][0]["detail"], "detail");
}

#[test]
fn publish_writes_github_output_and_artifact() {
    let dir = tempfile::tempdir().expect("tempdir");
    let github_output = dir.path().join("github-output");
    let runner_temp = dir.path().join("runner-temp");
    publish(&stale_status(), ARTIFACT, &github_output, &runner_temp).expect("publish");
    let output = std::fs::read_to_string(&github_output).expect("read output");
    assert!(output.starts_with("review_status="), "{output:?}");
    let artifact = runner_temp
        .join("review-status")
        .join(ARTIFACT)
        .join("review-status.json");
    let stored = std::fs::read_to_string(&artifact).expect("read artifact");
    assert_eq!(stored, output);

    publish(&[], ARTIFACT, &github_output, &runner_temp).expect("publish empty");
    let output = std::fs::read_to_string(&github_output).expect("read output");
    assert!(output.ends_with("review_status=[]\n"), "{output:?}");
}

// --- POSIX subprocess behavior --------------------------------------------------

#[cfg(unix)]
const FAKE_CHECK: &str = "#!/bin/sh\nplan=$(cat \"$1\"); printf %s \"${plan#?}\" > \"$1\"\ncase \"$plan\" in\n  o*) echo \"Resolved 300 packages\"; exit 0;;\n  s*) echo \"error: The lockfile at uv.lock needs to be updated\"; exit 1;;\n  n*) echo \"error: Request failed after 3 retries\"; exit 2;;\n  h*) echo \"Resolving dependencies\"; exec sleep 30;;\nesac\n";

#[cfg(unix)]
fn write_executable(path: &Path, contents: &str) {
    std::fs::write(path, contents).expect("write fake check");
    use std::os::unix::fs::PermissionsExt;
    let mut perms = std::fs::metadata(path).expect("metadata").permissions();
    perms.set_mode(0o755);
    std::fs::set_permissions(path, perms).expect("chmod");
}

#[cfg(unix)]
fn fake_command(dir: &Path, plan: &str) -> (Vec<String>, PathBuf) {
    let script = dir.join("fake-check");
    write_executable(&script, FAKE_CHECK);
    let plan_file = dir.join("plan");
    std::fs::write(&plan_file, plan).expect("write plan");
    (
        vec![
            script.to_string_lossy().into_owned(),
            plan_file.to_string_lossy().into_owned(),
        ],
        plan_file,
    )
}

#[cfg(unix)]
fn read_artifact_titles(runner_temp: &Path) -> Vec<String> {
    let path = runner_temp
        .join("review-status")
        .join(ARTIFACT)
        .join("review-status.json");
    let text = std::fs::read_to_string(&path).expect("read artifact");
    let body = text.strip_prefix("review_status=").expect("prefix").trim_end();
    let parsed: serde_json::Value = serde_json::from_str(body).expect("parse artifact");
    parsed
        .as_array()
        .expect("artifact is a list")
        .iter()
        .flat_map(|group| {
            group["results"]
                .as_array()
                .expect("results is a list")
                .iter()
                .map(|result| {
                    result["title"].as_str().expect("title is a string").to_string()
                })
        })
        .collect()
}

#[cfg(unix)]
#[test]
fn run_check_reports_exit_code_and_prints_the_log() {
    let dir = tempfile::tempdir().expect("tempdir");
    let log = dir.path().join("log");

    let mut out = Vec::new();
    let code = run_check_with(
        &log,
        Duration::from_secs(30),
        &["sh".to_string(), "-c".to_string(), "echo Resolved 300 packages; exit 0".to_string()],
        &mut out,
    );
    assert_eq!(code, Some(0));
    assert!(String::from_utf8_lossy(&out).contains("Resolved 300 packages"), "{out:?}");

    let mut out = Vec::new();
    let code = run_check_with(
        &log,
        Duration::from_secs(30),
        &[
            "sh".to_string(),
            "-c".to_string(),
            "echo 'error: The lockfile at uv.lock needs to be updated'; exit 1".to_string(),
        ],
        &mut out,
    );
    assert_eq!(code, Some(1));
    assert!(String::from_utf8_lossy(&out).contains("needs to be updated"), "{out:?}");
}

#[cfg(unix)]
#[test]
fn run_check_timeout_reports_none_and_keeps_the_partial_log() {
    let dir = tempfile::tempdir().expect("tempdir");
    let log = dir.path().join("log");
    let mut out = Vec::new();
    let code = run_check_with(
        &log,
        Duration::from_secs(1),
        &[
            "sh".to_string(),
            "-c".to_string(),
            "echo Resolving dependencies; exec sleep 30".to_string(),
        ],
        &mut out,
    );
    assert_eq!(code, None);
    assert!(
        String::from_utf8_lossy(&out).contains("Resolving dependencies"),
        "{out:?}"
    );
}

// Upstream `test_uv_lock_verdict_and_review_status`: plan -> (exit code, title).
#[cfg(unix)]
#[test]
fn guard_verdict_and_review_status_match_upstream() {
    for (plan, code, title) in [("o", 0, None), ("s", 1, Some("uv.lock out of sync"))] {
        let dir = tempfile::tempdir().expect("tempdir");
        let runner_temp = dir.path().join("runner-temp");
        std::fs::create_dir_all(&runner_temp).expect("runner temp");
        let step_summary = dir.path().join("step-summary");
        let github_output = dir.path().join("github-output");
        let (command, _plan) = fake_command(dir.path(), plan);
        let mut out = Vec::new();
        let mut sleep = |_: Duration| panic!("no retry expected for plan {plan:?}");
        let got = run_guard(
            &runner_temp,
            &step_summary,
            &github_output,
            &mut out,
            &mut sleep,
            Duration::from_secs(30),
            &command,
        );
        assert_eq!(got, code, "plan {plan:?} output: {out:?}");
        assert_eq!(
            read_artifact_titles(&runner_temp),
            title.into_iter().map(str::to_string).collect::<Vec<_>>()
        );
        let summary = std::fs::read_to_string(&step_summary).unwrap_or_default();
        assert_eq!(summary.contains("out of sync"), plan == "s", "plan {plan:?}");
    }
}

// Upstream `test_uv_lock_retries_only_registry_failures`: plan -> (verdict, sleeps).
#[cfg(unix)]
#[test]
fn verify_retries_only_registry_failures() {
    for (plan, verdict, sleeps) in [
        ("no", Verdict::InSync, vec![5u64]),
        ("ns", Verdict::Stale, vec![5u64]),
        ("nnn", Verdict::Unreachable, vec![5u64, 15u64]),
        ("nh", Verdict::TimedOut, vec![5u64]),
    ] {
        let dir = tempfile::tempdir().expect("tempdir");
        let (command, _plan) = fake_command(dir.path(), plan);
        let log = dir.path().join("log");
        let mut out = Vec::new();
        let mut slept: Vec<u64> = Vec::new();
        let mut sleep = |delay: Duration| slept.push(delay.as_secs());
        let got = verify_with(&log, &command, &mut out, &mut sleep, Duration::from_secs(2));
        assert_eq!(got, verdict, "plan {plan:?}");
        assert_eq!(slept, sleeps, "plan {plan:?}");
        let stdout = String::from_utf8_lossy(&out).into_owned();
        assert_eq!(stdout.matches("::warning::").count(), sleeps.len(), "plan {plan:?}");
        if verdict == Verdict::TimedOut {
            assert!(stdout.contains("Resolving dependencies"), "plan {plan:?}: {stdout:?}");
        }
    }
}
