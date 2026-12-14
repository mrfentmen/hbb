//! Parity oracles for `scripts/build/icon_environment.py` @ a6d60ed.
//!
//! Upstream oracles: `tests/scripts/test_icon_flavors.py:34-41` (calls
//! `prepare_icon_environment(ROOT, root / "runtime", root / "cache")` with
//! a `"source with spaces"` tree and uses the returned interpreter) and
//! `tests/scripts/test_desktop_bundle_frontends.py:84` plus
//! `tests/scripts/test_agent_build.py:410` (both stub
//! `prepare_icon_environment`). The `pm.build_environment` contract is
//! `pm/client.py:399-417` (defaults) and `pm/operations.py:29-75` (fresh
//! destination, frozen lock required). `pm` has no Rust counterpart in this
//! lane, so the delegation is a typed request plus an executor seam; test
//! doubles live in this file only. Evidence tier: unit.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use hermes_tools::scripts_build_icon_environment::{
    icon_build_request, prepare_icon_environment, resolve_icon_paths, BuildEnvironmentExecutor,
    BuildEnvironmentRequest, IconEnvironmentError,
};

struct RecordingExecutor {
    requests: Mutex<Vec<BuildEnvironmentRequest>>,
    result: Result<PathBuf, IconEnvironmentError>,
}

impl RecordingExecutor {
    fn succeeding(executable: PathBuf) -> Self {
        Self {
            requests: Mutex::new(Vec::new()),
            result: Ok(executable),
        }
    }

    fn requests(&self) -> MutexGuard<'_, Vec<BuildEnvironmentRequest>> {
        self.requests.lock().expect("executor lock")
    }
}

impl BuildEnvironmentExecutor for RecordingExecutor {
    fn build_environment(
        &self,
        request: &BuildEnvironmentRequest,
    ) -> Result<PathBuf, IconEnvironmentError> {
        self.requests
            .lock()
            .expect("executor lock")
            .push(request.clone());
        self.result.clone()
    }
}

#[test]
fn request_pins_icon_environment_flags_and_pm_defaults() {
    // icon_environment.py:21-24 pins no_install_project + explicit; every
    // other field is the pm/client.py:399-417 default.
    let dir = tempfile::tempdir().expect("tempdir");
    let paths = resolve_icon_paths(
        &dir.path().join("source"),
        &dir.path().join("out"),
        Some(dir.path().join("cache").as_path()),
    )
    .expect("resolve");
    let request = icon_build_request(&paths);
    assert_eq!(request.source, paths.source);
    assert_eq!(request.out, paths.out);
    assert_eq!(request.cache, paths.cache);
    assert!(request.python.is_none());
    assert!(request.env.is_none());
    assert!(request.extras.is_empty());
    assert!(request.groups.is_empty());
    assert!(!request.all_extras);
    assert!(request.no_install_project);
    assert!(request.frozen);
    assert!(!request.sealed);
    assert!(!request.offline);
    assert!(request.explicit);
    assert_eq!(request.timeout_secs, 1800);
}

#[test]
fn prepare_resolves_paths_and_returns_executor_interpreter() {
    // test_icon_flavors.py:34-41: prepare(ROOT, runtime, cache) returns the
    // interpreter the icon build then runs with.
    let dir = tempfile::tempdir().expect("tempdir");
    let source = dir.path().join("source with spaces");
    let out = dir.path().join("runtime");
    let cache = dir.path().join("cache");
    let interpreter = out.join("bin").join("python");
    let executor = RecordingExecutor::succeeding(interpreter.clone());

    let got = prepare_icon_environment(&executor, &source, &out, Some(&cache)).expect("prepare");
    assert_eq!(got, interpreter);

    let requests = executor.requests();
    assert_eq!(requests.len(), 1);
    assert!(requests[0].source.is_absolute());
    assert!(requests[0].out.is_absolute());
    // `out` must resolve even though it does not exist yet (operations.py:
    // fresh destination, never overwrite) — and resolving creates nothing.
    assert!(!out.exists());
    assert_eq!(requests[0].cache.as_deref(), Some(cache.as_path()));
    assert!(requests[0].no_install_project);
    assert!(requests[0].explicit);
}

#[test]
fn cache_none_stays_none_and_relative_inputs_anchor_at_cwd() {
    let cwd = std::env::current_dir().expect("cwd");
    let leaf = format!("hermes-icon-env-{}", std::process::id());
    let paths =
        resolve_icon_paths(Path::new(&leaf), Path::new("out"), None).expect("resolve");
    assert!(paths.cache.is_none());
    assert_eq!(paths.source, cwd.join(&leaf));
    assert_eq!(paths.out, cwd.join("out"));
}

#[test]
fn dotdot_segments_normalize_lexically() {
    let dir = tempfile::tempdir().expect("tempdir");
    let nested = dir.path().join("a").join("b");
    let paths =
        resolve_icon_paths(&nested, &nested.join("..").join("out"), None).expect("resolve");
    assert_eq!(paths.out, dir.path().join("a").join("out"));
}

#[test]
fn executor_failure_propagates_verbatim() {
    let dir = tempfile::tempdir().expect("tempdir");
    let executor = RecordingExecutor {
        requests: Mutex::new(Vec::new()),
        result: Err(IconEnvironmentError::BuildFailed(
            "environment destination already exists: /out".to_string(),
        )),
    };
    let err = prepare_icon_environment(
        &executor,
        &dir.path().join("source"),
        &dir.path().join("out"),
        None,
    )
    .expect_err("build failure must propagate");
    assert_eq!(
        err,
        IconEnvironmentError::BuildFailed(
            "environment destination already exists: /out".to_string()
        )
    );
    assert_eq!(err.to_string(), "environment destination already exists: /out");
}
