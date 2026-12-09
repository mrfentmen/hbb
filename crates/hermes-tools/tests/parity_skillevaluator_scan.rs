//! Parity oracles for the advisory SkillEvaluator Tier 1 install scan,
//! mirroring upstream `tools/skillevaluator_scan.py` +
//! `tests/tools/test_skillevaluator_scan.py` @ a6d60ed.
//!
//! Tier: `unit`. Upstream monkeypatches `shutil.which` / `subprocess.run` /
//! `hermes_cli.config.load_config`; Rust modules are not monkeypatchable,
//! so the scan scenarios run the REAL code (PATH lookup -> real process
//! spawn -> real JSON parse) against fake `skillevaluator` shell scripts
//! placed on a test-controlled `PATH`, and the config gate runs against the
//! module's documented loader seam (`set_config_loader`). Env-var and PATH
//! mutations are process-global; every test serializes on `TEST_LOCK` and
//! restores `PATH` / loader / payload env var before AND after.
//!
//! SCOPE NOTE: upstream `TestInstallPathHelper` (4 cases) covers
//! `hermes_cli.skills_hub._print_tier1_advisory`, which lives in the
//! hermes-cli crate row — not this module — and is not covered here.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use hermes_tools::skillevaluator_scan::{
    SCAN_TIMEOUT_SECONDS, SCANNER_BIN, TIER1_CHECKS, Tier1Report, _parse_report,
    clear_config_loader, format_tier1_report, run_tier1_scan, set_config_loader,
    tier1_advisory_enabled,
};
use serde_json::{Value, json};

static TEST_LOCK: Mutex<()> = Mutex::new(());

struct PathGuard {
    previous: Option<std::ffi::OsString>,
}

impl PathGuard {
    fn set_to(dir: &Path, keep_old: bool) -> Self {
        let previous = env::var_os("PATH");
        let new_path = match (&previous, keep_old) {
            (Some(old), true) => {
                let mut p = dir.as_os_str().to_owned();
                p.push(":");
                p.push(old);
                p
            }
            _ => dir.as_os_str().to_owned(),
        };
        env::set_var("PATH", &new_path);
        PathGuard { previous }
    }
}

impl Drop for PathGuard {
    fn drop(&mut self) {
        match self.previous.take() {
            Some(p) => env::set_var("PATH", p),
            None => env::remove_var("PATH"),
        }
    }
}

struct EnvGuard {
    key: &'static str,
    previous: Option<std::ffi::OsString>,
}

impl EnvGuard {
    fn set(key: &'static str, value: &str) -> Self {
        let previous = env::var_os(key);
        env::set_var(key, value);
        EnvGuard { key, previous }
    }
}

impl Drop for EnvGuard {
    fn drop(&mut self) {
        match self.previous.take() {
            Some(p) => env::set_var(self.key, p),
            None => env::remove_var(self.key),
        }
    }
}

fn write_executable(dir: &Path, name: &str, body: &str) -> PathBuf {
    let p = dir.join(name);
    fs::write(&p, body).expect("write fake tool");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = fs::metadata(&p).expect("meta").permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&p, perms).expect("chmod fake tool");
    }
    p
}

fn report_json(findings: Vec<Value>) -> Value {
    json!({
        "overall_passed": findings.is_empty(),
        "results": [
            {"validator": "PII Scan", "passed": findings.is_empty(), "findings": findings},
            {"validator": "Unicode Smuggling Detection", "passed": true, "findings": []},
        ],
    })
}

fn finding(check: &str, severity: &str, message: &str, file: &str, line: i64) -> Value {
    json!({
        "check_name": check,
        "severity": severity,
        "message": message,
        "file_path": file,
        "line_number": line,
        "suggestion": "fix it",
    })
}

// ── Upstream TestParseReport ─────────────────────────────────────────────

#[test]
fn clean_report() {
    let report = _parse_report(&report_json(vec![]));
    assert!(report.available);
    assert!(report.passed);
    assert!(report.findings.is_empty());
}

#[test]
fn pii_email_is_advisory_not_secrets() {
    let report = _parse_report(&report_json(vec![finding(
        "emails",
        "high",
        "Non-placeholder email address: git@github.com",
        "SKILL.md",
        3,
    )]));
    assert_eq!(report.findings.len(), 1);
    assert_eq!(report.advisory_findings(), report.findings);
    assert!(report.secrets_findings().is_empty());
}

#[test]
fn database_credentials_is_secrets_class() {
    let report = _parse_report(&report_json(vec![finding(
        "database_credentials",
        "critical",
        "msg",
        "SKILL.md",
        3,
    )]));
    assert_eq!(report.secrets_findings().len(), 1);
    assert!(report.advisory_findings().is_empty());
}

#[test]
fn malformed_findings_skipped() {
    let mut raw = report_json(vec![finding("emails", "high", "msg", "SKILL.md", 3)]);
    raw["results"][0]["findings"]
        .as_array_mut()
        .expect("array")
        .push(Value::String("not-a-dict".to_string()));
    let report = _parse_report(&raw);
    assert_eq!(report.findings.len(), 1);
}

#[test]
fn incomplete_check_excluded_from_verdict() {
    let mut raw = report_json(vec![]);
    raw["results"].as_array_mut().expect("array").push(json!({
        "validator": "Security Scan",
        "passed": false,
        "status": "incomplete",
        "findings": [],
    }));
    let report = _parse_report(&raw);
    assert!(report.passed);
    assert!(report.findings.is_empty());
    assert_eq!(report.incomplete_checks, vec!["Security Scan".to_string()]);
}

#[test]
fn incomplete_check_findings_preserved() {
    let mut raw = report_json(vec![]);
    raw["results"].as_array_mut().expect("array").push(json!({
        "validator": "Security Scan",
        "passed": false,
        "status": "incomplete",
        "findings": [finding("hardcoded_secrets", "critical", "msg", "SKILL.md", 3)],
    }));
    let report = _parse_report(&raw);
    assert_eq!(report.findings.len(), 1);
    assert!(report.findings[0].is_secrets_class());
    assert_eq!(report.incomplete_checks, vec!["Security Scan".to_string()]);
    assert!(!report.passed);
}

// ── Upstream TestRunTier1Scan (real spawn, fake PATH binary) ─────────────

const OUTDIR_WRITER: &str = r#"#!/bin/sh
# Fake skillevaluator: drops $PARITY_PAYLOAD into the -o outdir.
outdir=""
prev=""
for a in "$@"; do
  if [ "$prev" = "-o" ]; then outdir="$a"; fi
  prev="$a"
done
printf '%s' "$PARITY_PAYLOAD" > "$outdir/skillevaluator-output-1.json"
exit 1
"#;

#[test]
fn scanner_missing_degrades() {
    let _lock = TEST_LOCK.lock().unwrap();
    let empty = tempfile::tempdir().expect("tempdir");
    let _path = PathGuard::set_to(empty.path(), false);
    let skill = tempfile::tempdir().expect("tempdir");
    let report = run_tier1_scan(skill.path(), 10);
    assert!(!report.available);
    assert!(report.findings.is_empty());
}

#[test]
fn scanner_timeout_degrades() {
    let _lock = TEST_LOCK.lock().unwrap();
    let bin = tempfile::tempdir().expect("tempdir");
    write_executable(bin.path(), SCANNER_BIN, "#!/bin/sh\nsleep 30\n");
    let _path = PathGuard::set_to(bin.path(), true);
    let skill = tempfile::tempdir().expect("tempdir");
    let report = run_tier1_scan(skill.path(), 1);
    assert!(!report.available);
    assert!(report.error.contains("timed out"), "error: {}", report.error);
}

#[test]
fn scanner_launch_failure_degrades() {
    let _lock = TEST_LOCK.lock().unwrap();
    let bin = tempfile::tempdir().expect("tempdir");
    write_executable(
        bin.path(),
        SCANNER_BIN,
        "#!/nonexistent-parity-interp-xyz\necho hi\n",
    );
    let _path = PathGuard::set_to(bin.path(), true);
    let skill = tempfile::tempdir().expect("tempdir");
    let report = run_tier1_scan(skill.path(), 10);
    assert!(!report.available);
    assert!(
        report.error.contains("failed to launch"),
        "error: {}",
        report.error
    );
}

#[test]
fn no_json_report_degrades() {
    let _lock = TEST_LOCK.lock().unwrap();
    let bin = tempfile::tempdir().expect("tempdir");
    write_executable(bin.path(), SCANNER_BIN, "#!/bin/sh\nexit 1\n");
    let _path = PathGuard::set_to(bin.path(), true);
    let skill = tempfile::tempdir().expect("tempdir");
    let report = run_tier1_scan(skill.path(), 10);
    assert!(!report.available);
}

#[test]
fn real_report_parsed() {
    let _lock = TEST_LOCK.lock().unwrap();
    let bin = tempfile::tempdir().expect("tempdir");
    write_executable(bin.path(), SCANNER_BIN, OUTDIR_WRITER);
    let _path = PathGuard::set_to(bin.path(), true);
    let payload = report_json(vec![finding("emails", "high", "msg", "SKILL.md", 3)]);
    let _env = EnvGuard::set("PARITY_PAYLOAD", &payload.to_string());
    let skill = tempfile::tempdir().expect("tempdir");
    let report = run_tier1_scan(skill.path(), 10);
    assert!(report.available);
    assert!(!report.passed);
    assert_eq!(report.findings.len(), 1);
    assert_eq!(report.findings[0].check, "emails");
}

#[test]
fn unparseable_report_degrades() {
    let _lock = TEST_LOCK.lock().unwrap();
    let bin = tempfile::tempdir().expect("tempdir");
    write_executable(bin.path(), SCANNER_BIN, OUTDIR_WRITER);
    let _path = PathGuard::set_to(bin.path(), true);
    let _env = EnvGuard::set("PARITY_PAYLOAD", "this is not json{{{");
    let skill = tempfile::tempdir().expect("tempdir");
    let report = run_tier1_scan(skill.path(), 10);
    assert!(!report.available);
    assert!(
        report.error.contains("unparseable"),
        "error: {}",
        report.error
    );
}

#[test]
fn unexpected_shape_degrades() {
    let _lock = TEST_LOCK.lock().unwrap();
    let bin = tempfile::tempdir().expect("tempdir");
    write_executable(bin.path(), SCANNER_BIN, OUTDIR_WRITER);
    let _path = PathGuard::set_to(bin.path(), true);
    let _env = EnvGuard::set("PARITY_PAYLOAD", "[1, 2, 3]");
    let skill = tempfile::tempdir().expect("tempdir");
    let report = run_tier1_scan(skill.path(), 10);
    assert!(!report.available);
    assert!(
        report.error.contains("unexpected"),
        "error: {}",
        report.error
    );
}

// ── Upstream TestFormatReport ────────────────────────────────────────────

#[test]
fn unavailable_is_empty() {
    assert_eq!(
        format_tier1_report(
            &Tier1Report {
                available: false,
                passed: true,
                findings: vec![],
                incomplete_checks: vec![],
                error: "x".to_string(),
            },
            10
        ),
        ""
    );
}

#[test]
fn findings_show_location_and_secrets_tag() {
    let report = _parse_report(&report_json(vec![
        finding(
            "database_credentials",
            "critical",
            "Database connection string with credentials",
            "SKILL.md",
            3,
        ),
        finding(
            "emails",
            "high",
            "Non-placeholder email address: a@b.com",
            "SKILL.md",
            8,
        ),
    ]));
    let text = format_tier1_report(&report, 10);
    assert!(text.contains("[SECRETS]"), "text:\n{text}");
    assert!(text.contains("SKILL.md:3"), "text:\n{text}");
    assert!(text.contains("SKILL.md:8"), "text:\n{text}");
}

#[test]
fn incomplete_checks_noted() {
    let mut raw = report_json(vec![]);
    raw["results"].as_array_mut().expect("array").push(json!({
        "validator": "Security Scan",
        "passed": false,
        "status": "incomplete",
        "findings": [],
    }));
    let text = format_tier1_report(&_parse_report(&raw), 10);
    assert!(text.contains("Security Scan"), "text:\n{text}");
}

#[test]
fn limit_truncates() {
    let findings: Vec<Value> = (1..15)
        .map(|i| {
            finding(
                "emails",
                "high",
                &format!("m{i}"),
                "SKILL.md",
                i as i64,
            )
        })
        .collect();
    let report = _parse_report(&report_json(findings));
    let text = format_tier1_report(&report, 5);
    assert!(text.contains("9 more"), "text:\n{text}");
}

// ── Upstream TestConfigGate (loader seam) ────────────────────────────────

static CONFIG_LOCK: Mutex<()> = Mutex::new(());
static SLOT_STR: Mutex<Option<Value>> = Mutex::new(None);
static SLOT_TRUTHY: Mutex<Option<Value>> = Mutex::new(None);

fn thunk_str() -> Option<Value> {
    SLOT_STR.lock().unwrap().clone()
}

fn thunk_truthy() -> Option<Value> {
    SLOT_TRUTHY.lock().unwrap().clone()
}

fn with_loader<F: FnOnce()>(loader: fn() -> Option<Value>, f: F) {
    let _guard = CONFIG_LOCK.lock().unwrap();
    clear_config_loader();
    set_config_loader(loader);
    f();
    clear_config_loader();
}

fn loader_false() -> Option<Value> {
    Some(json!({"skills": {"tier1_advisory": false}}))
}

fn loader_panics() -> Option<Value> {
    panic!("boom");
}

#[test]
fn disabled_via_config() {
    with_loader(loader_false, || {
        assert!(!tier1_advisory_enabled());
    });
}

#[test]
fn string_false_values_disabled() {
    for raw in ["false", "False", " FALSE ", "0", "no", "NO", "off", "Off"] {
        let _guard = CONFIG_LOCK.lock().unwrap();
        clear_config_loader();
        // The production slot is a fn pointer (no captures), so the test
        // value rides a module-level static slot.
        *SLOT_STR.lock().unwrap() =
            Some(json!({"skills": {"tier1_advisory": raw}}));
        set_config_loader(thunk_str);
        assert!(!tier1_advisory_enabled(), "raw: {raw:?}");
        clear_config_loader();
        *SLOT_STR.lock().unwrap() = None;
    }
}

#[test]
fn truthy_values_stay_enabled() {
    for raw in [
        Value::Bool(true),
        json!("true"),
        json!("yes"),
        json!("1"),
        json!(""),
        json!(1),
    ] {
        let _guard = CONFIG_LOCK.lock().unwrap();
        clear_config_loader();
        *SLOT_TRUTHY.lock().unwrap() = Some(json!({"skills": {"tier1_advisory": raw}}));
        set_config_loader(thunk_truthy);
        assert!(tier1_advisory_enabled(), "raw: {raw}");
        clear_config_loader();
        *SLOT_TRUTHY.lock().unwrap() = None;
    }
}

#[test]
fn config_error_defaults_enabled() {
    with_loader(loader_panics, || {
        assert!(tier1_advisory_enabled());
    });
}

#[test]
fn no_loader_defaults_enabled() {
    let _guard = CONFIG_LOCK.lock().unwrap();
    clear_config_loader();
    assert!(tier1_advisory_enabled());
}

// ── Module constants mirror the upstream contract ────────────────────────

#[test]
fn contract_constants() {
    assert_eq!(SCANNER_BIN, "skillevaluator");
    assert_eq!(TIER1_CHECKS, "pii,unicode,lint,license,security");
    assert_eq!(SCAN_TIMEOUT_SECONDS, 120);
}
