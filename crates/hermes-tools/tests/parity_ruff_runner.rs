//! Parity oracles for `scripts/code_health/ruff_runner.py` @ a6d60ed.
//!
//! Upstream coverage is `tests/scripts/test_ruff_runner_cli.py` (module runs
//! the pinned ruff, forwards its exit status) plus the CLI/CodeHealth suites
//! that drive `resolve_ruff`/`run_ruff` on real repos. Subprocesses never run
//! here: the executor seam (`RuffExecutor`) is faked in this file, and the
//! pure arg/parse/record helpers are asserted directly.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use hermes_tools::ruff_runner::{
    build_check_argv, chunk_paths, default_select, parse_cc_complexity, parse_diagnostics,
    parse_version_output, passthrough_argv, pinned_version, pinned_version_from_text, record,
    relative_key, resolve_error_message, resolve_ruff, ruff_exe_candidates, ruff_failure_message,
    run_ruff, select_for, CheckOutput, RuffDiagnostic, RuffExecutor, RuffFile, RuffRunnerError,
    CHUNK_SIZE, RUFF_CODES,
};

struct Fake {
    which_ruff: Option<String>,
    which_uvx: Option<String>,
    exists: Vec<String>,
    versions: Vec<(Vec<String>, String)>,
    checks: Mutex<Vec<CheckOutput>>,
    seen: Mutex<Vec<Vec<String>>>,
}

impl Fake {
    fn new() -> Self {
        Self {
            which_ruff: None,
            which_uvx: None,
            exists: Vec::new(),
            versions: Vec::new(),
            checks: Mutex::new(Vec::new()),
            seen: Mutex::new(Vec::new()),
        }
    }
}

impl RuffExecutor for Fake {
    fn which(&self, name: &str) -> Option<String> {
        match name {
            "ruff" => self.which_ruff.clone(),
            "uvx" => self.which_uvx.clone(),
            _ => None,
        }
    }

    fn path_exists(&self, path: &str) -> bool {
        self.exists.iter().any(|p| p == path)
    }

    fn version_of(&self, cmd: &[String]) -> Option<String> {
        self.versions
            .iter()
            .find(|(c, _)| c == cmd)
            .map(|(_, v)| v.clone())
    }

    fn run_check(&self, argv: &[String], _cwd: &Path) -> Result<CheckOutput, RuffRunnerError> {
        self.seen.lock().unwrap().push(argv.to_vec());
        self.checks
            .lock()
            .unwrap()
            .pop()
            .ok_or_else(|| RuffRunnerError::BadDiagnostic("no canned check output".to_string()))
    }
}

fn repo_with_pyproject(pin_line: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("tempdir");
    let body = format!("[dependency-groups]\ndev = [\n  {pin_line}\n]\n");
    std::fs::write(dir.path().join("pyproject.toml"), body).expect("write pyproject");
    dir
}

// ── pin parsing ─────────────────────────────────────────────────────────

#[test]
fn pin_from_text_extracts_dev_pin() {
    let text = "[dependency-groups]\ndev = [\n  \"debugpy==1.8.22\",\n  \"ruff==0.15.22\",\n]\n";
    assert_eq!(pinned_version_from_text(text).unwrap(), "0.15.22");
}

#[test]
fn pin_from_text_prefers_dev_group_and_strips_bom() {
    let text = "\u{FEFF}[dependency-groups]\ndev = [\n  \"ruff==0.15.22\",\n]\ntest = [\n  \"ruff==9.9.9\",\n]\n";
    assert_eq!(pinned_version_from_text(text).unwrap(), "0.15.22");
}

#[test]
fn pin_from_text_missing_errors_exact_message() {
    let text = "[dependency-groups]\ndev = [\n  \"pytest==9.1.1\",\n]\n";
    let err = pinned_version_from_text(text).unwrap_err();
    assert_eq!(
        err.to_string(),
        "pyproject.toml [dependency-groups].dev has no ruff==<version> pin"
    );
}

#[test]
fn pinned_version_reads_pyproject_file() {
    let dir = repo_with_pyproject("\"ruff==0.15.22\",");
    assert_eq!(
        pinned_version(dir.path()).unwrap(),
        "0.15.22"
    );
}

// ── version / cc parsing ────────────────────────────────────────────────

#[test]
fn parse_version_output_cases() {
    assert_eq!(
        parse_version_output("ruff 0.15.22\n").as_deref(),
        Some("0.15.22")
    );
    assert_eq!(parse_version_output("ruff"), None);
    assert_eq!(parse_version_output(""), None);
    assert_eq!(parse_version_output("other 1.0"), None);
    assert_eq!(parse_version_output("ruff  0.15.22  extra"), Some("0.15.22".to_string()));
}

#[test]
fn parse_cc_complexity_cases() {
    assert_eq!(
        parse_cc_complexity("`f` is too complex (25 > 10)"),
        Some(25)
    );
    assert_eq!(parse_cc_complexity("nope"), None);
    assert_eq!(parse_cc_complexity("is too complex (abc > 10)"), None);
}

// ── select / argv / chunking ────────────────────────────────────────────

#[test]
fn default_select_exact_order() {
    assert_eq!(
        RUFF_CODES,
        &[
            "S110", "BLE001", "E722", "F821", "F823", "F811", "F841", "RUF006", "ASYNC230",
            "ASYNC240", "S113", "PLC0415"
        ]
    );
    assert_eq!(
        default_select(),
        "C901,S110,BLE001,E722,F821,F823,F811,F841,RUF006,ASYNC230,ASYNC240,S113,PLC0415"
    );
    assert_eq!(select_for(&[]), "C901");
}

#[test]
fn build_check_argv_exact() {
    let ruff = vec!["/bin/ruff".to_string()];
    let chunk = vec!["a.py".to_string(), "b.py".to_string()];
    assert_eq!(
        build_check_argv(&ruff, "C901,S110", &chunk),
        vec![
            "/bin/ruff",
            "check",
            "--isolated",
            "--ignore-noqa",
            "--no-cache",
            "--preview",
            "--target-version",
            "py311",
            "--select",
            "C901,S110",
            "--config",
            "lint.mccabe.max-complexity=0",
            "--output-format",
            "json",
            "--exit-zero",
            "a.py",
            "b.py",
        ]
        .into_iter()
        .map(String::from)
        .collect::<Vec<_>>()
    );
}

#[test]
fn chunk_paths_boundaries() {
    assert_eq!(CHUNK_SIZE, 400);
    assert!(chunk_paths(&[], 400).is_empty());
    let one: Vec<String> = (0..400).map(|i| format!("f{i}.py")).collect();
    assert_eq!(chunk_paths(&one, 400).len(), 1);
    let over: Vec<String> = (0..401).map(|i| format!("f{i}.py")).collect();
    let chunks = chunk_paths(&over, 400);
    assert_eq!(chunks.len(), 2);
    assert_eq!(chunks[0].len(), 400);
    assert_eq!(chunks[1].len(), 1);
    let many: Vec<String> = (0..801).map(|i| format!("f{i}.py")).collect();
    let chunks = chunk_paths(&many, 400);
    assert_eq!(chunks.iter().map(|c| c.len()).collect::<Vec<_>>(), vec![400, 400, 1]);
}

// ── keys and record ─────────────────────────────────────────────────────

#[test]
fn relative_key_cases() {
    assert_eq!(relative_key("/repo/pkg/a.py", "/repo"), "pkg/a.py");
    assert_eq!(relative_key("pkg/a.py", "/repo"), "pkg/a.py");
    assert_eq!(relative_key("/repo", "/repo"), ".");
    assert_eq!(relative_key("C:\\repo\\pkg\\a.py", "C:\\repo"), "pkg/a.py");
}

#[test]
fn record_c901_hit_error_and_empty_code() {
    let mut results: BTreeMap<String, RuffFile> = BTreeMap::new();
    record(
        &mut results,
        "/repo",
        &RuffDiagnostic {
            filename: "/repo/pkg/a.py".to_string(),
            row: 10,
            code: Some("C901".to_string()),
            message: Some("`f` is too complex (25 > 10)".to_string()),
        },
    );
    record(
        &mut results,
        "/repo",
        &RuffDiagnostic {
            filename: "/repo/pkg/a.py".to_string(),
            row: 12,
            code: Some("C901".to_string()),
            message: Some("no number here".to_string()),
        },
    );
    record(
        &mut results,
        "/repo",
        &RuffDiagnostic {
            filename: "/repo/pkg/a.py".to_string(),
            row: 3,
            code: Some("F401".to_string()),
            message: Some("unused".to_string()),
        },
    );
    record(
        &mut results,
        "/repo",
        &RuffDiagnostic {
            filename: "/repo/pkg/b.py".to_string(),
            row: 7,
            code: None,
            message: None,
        },
    );
    record(
        &mut results,
        "/repo",
        &RuffDiagnostic {
            filename: "/repo/pkg/b.py".to_string(),
            row: 8,
            code: Some(String::new()),
            message: Some("x".to_string()),
        },
    );
    let a = results.get("pkg/a.py").unwrap();
    assert_eq!(a.cc_by_line.get(&10), Some(&25));
    assert!(!a.cc_by_line.contains_key(&12));
    assert_eq!(a.hits, vec![("F401".to_string(), 3)]);
    let b = results.get("pkg/b.py").unwrap();
    assert_eq!(b.errors, vec!["line 7: syntax error", "line 8: x"]);
}

// ── diagnostics json ────────────────────────────────────────────────────

#[test]
fn parse_diagnostics_empty_and_invalid() {
    assert!(parse_diagnostics("").unwrap().is_empty());
    assert!(parse_diagnostics("   \n ").unwrap().is_empty());
    assert!(parse_diagnostics("{not json").is_err());
    assert!(parse_diagnostics("{\"a\":1}").is_err());
    assert!(parse_diagnostics("[{\"filename\":\"a.py\"}]").is_err());
}

#[test]
fn parse_diagnostics_roundtrip_and_record() {
    let stdout = r#"[
      {"filename": "/repo/a.py", "location": {"row": 10}, "code": "C901", "message": "`f` is too complex (25 > 10)"},
      {"filename": "/repo/a.py", "location": {"row": 3}, "code": "F401", "message": "x"},
      {"filename": "/repo/a.py", "location": {"row": 7}, "message": "boom"}
    ]"#;
    let diags = parse_diagnostics(stdout).unwrap();
    assert_eq!(diags.len(), 3);
    assert_eq!(diags[2].code, None);
    let mut results: BTreeMap<String, RuffFile> = BTreeMap::new();
    for d in &diags {
        record(&mut results, "/repo", d);
    }
    let entry = results.get("a.py").unwrap();
    assert_eq!(entry.cc_by_line.get(&10), Some(&25));
    assert_eq!(entry.hits, vec![("F401".to_string(), 3)]);
    assert_eq!(entry.errors, vec!["line 7: boom"]);
}

// ── messages / candidates ───────────────────────────────────────────────

#[test]
fn ruff_failure_message_trims_and_caps_2000() {
    assert_eq!(ruff_failure_message("  boom\n"), "ruff failed: boom");
    let long = "x".repeat(2500);
    let msg = ruff_failure_message(&long);
    assert_eq!(msg.len(), "ruff failed: ".len() + 2000);
}

#[test]
fn resolve_error_message_exact() {
    assert_eq!(
        resolve_error_message("0.15.22", Some("0.14.0")),
        "code health needs ruff 0.15.22 (pyproject dev group); found 0.14.0. Install it (`uv tool install ruff==0.15.22`) or put uv on PATH so `uvx ruff@0.15.22` works."
    );
    assert!(resolve_error_message("0.15.22", None).contains("found none"));
}

#[test]
fn ruff_exe_candidates_order() {
    let prefix = PathBuf::from("/env");
    let got = ruff_exe_candidates(&prefix, Some("/usr/bin/ruff"));
    assert_eq!(got[0], "/usr/bin/ruff");
    assert!(got[1].ends_with("bin/ruff") || got[1].ends_with("bin\\ruff"));
    assert!(got[2].ends_with("ruff.exe"));
}

// ── resolve / run via fake ──────────────────────────────────────────────

#[test]
fn resolve_ruff_prefers_path_match() {
    let dir = repo_with_pyproject("\"ruff==0.15.22\",");
    let prefix = dir.path().join("venv");
    let on = "/usr/bin/ruff".to_string();
    let mut fake = Fake::new();
    fake.which_ruff = Some(on.clone());
    fake.exists = vec![
        on.clone(),
        prefix.join("bin").join("ruff").to_string_lossy().into_owned(),
    ];
    fake.versions = vec![(vec![on.clone()], "0.15.22".to_string())];
    let got = resolve_ruff(dir.path(), &prefix, &fake).unwrap();
    assert_eq!(got, vec![on]);
}

#[test]
fn resolve_ruff_falls_back_to_uvx() {
    let dir = repo_with_pyproject("\"ruff==0.15.22\",");
    let prefix = dir.path().join("venv");
    let mut fake = Fake::new();
    fake.which_ruff = Some("/usr/bin/ruff".to_string());
    fake.which_uvx = Some("/usr/bin/uvx".to_string());
    fake.exists = vec![prefix.join("bin").join("ruff").to_string_lossy().into_owned()];
    fake.versions = vec![(
        vec!["/usr/bin/uvx".to_string(), "ruff@0.15.22".to_string()],
        "0.15.22".to_string(),
    )];
    let got = resolve_ruff(dir.path(), &prefix, &fake).unwrap();
    assert_eq!(got, vec!["/usr/bin/uvx".to_string(), "ruff@0.15.22".to_string()]);
}

#[test]
fn resolve_ruff_errors_with_found_version() {
    let dir = repo_with_pyproject("\"ruff==0.15.22\",");
    let prefix = dir.path().join("venv");
    let mut fake = Fake::new();
    fake.which_ruff = Some("/usr/bin/ruff".to_string());
    fake.exists = vec!["/usr/bin/ruff".to_string()];
    fake.versions = vec![
        (vec!["/usr/bin/ruff".to_string()], "0.14.0".to_string()),
        (vec!["ruff".to_string()], "0.14.0".to_string()),
    ];
    let err = resolve_ruff(dir.path(), &prefix, &fake).unwrap_err();
    assert_eq!(
        err.to_string(),
        "code health needs ruff 0.15.22 (pyproject dev group); found 0.14.0. Install it (`uv tool install ruff==0.15.22`) or put uv on PATH so `uvx ruff@0.15.22` works."
    );
}

#[test]
fn run_ruff_prefills_chunks_and_records() {
    let root = PathBuf::from("/repo");
    let paths: Vec<String> = (0..401).map(|i| format!("f{i}.py")).collect();
    let stdout = r#"[{"filename": "/repo/f0.py", "location": {"row": 10}, "code": "C901", "message": "`f` is too complex (25 > 10)"}]"#;
    let mut fake = Fake::new();
    // run_ruff pops per chunk; push in reverse so chunk 0 pops last.
    *fake.checks.lock().unwrap() = vec![
        CheckOutput {
            returncode: 0,
            stdout: "[]".to_string(),
            stderr: String::new(),
        },
        CheckOutput {
            returncode: 0,
            stdout: stdout.to_string(),
            stderr: String::new(),
        },
    ];
    let ruff = vec!["ruff".to_string()];
    let out = run_ruff(&ruff, &root, &paths, &fake).unwrap();
    assert_eq!(out.len(), 401);
    assert_eq!(out.get("f400.py").unwrap(), &RuffFile::default());
    assert_eq!(out.get("f0.py").unwrap().cc_by_line.get(&10), Some(&25));
    assert_eq!(fake.seen.lock().unwrap().len(), 2);
}

#[test]
fn run_ruff_fails_on_nonzero_exit() {
    let mut fake = Fake::new();
    *fake.checks.lock().unwrap() = vec![CheckOutput {
        returncode: 2,
        stdout: "[]".to_string(),
        stderr: "  kaboom\n".to_string(),
    }];
    let err = run_ruff(&["ruff".to_string()], Path::new("/repo"), &["a.py".to_string()], &fake)
        .unwrap_err();
    assert_eq!(err.to_string(), "ruff failed: kaboom");
}

#[test]
fn passthrough_argv_concatenates() {
    assert_eq!(
        passthrough_argv(
            &["ruff".to_string()],
            &["--version".to_string()]
        ),
        vec!["ruff".to_string(), "--version".to_string()]
    );
}
