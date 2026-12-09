//! Advisory NVIDIA SkillEvaluator Tier 1 scan for skill installs.
//!
//! PARITY: `tools/skillevaluator_scan.py` @ a6d60ed (141 LOC, whole module).
//!
//! Contract: warn, don't block (the upstream PII scanner false-positives on
//! `git@github.com` / `op://`); prompt only for secrets-class criticals
//! (`--force` / non-interactive proceed with a loud warning — that prompt
//! lives in the install path, not here); a missing/crashing/timed-out/
//! unparseable scanner is a no-op. Toggle `skills.tier1_advisory` (default
//! on). Binary: `uv tool install --python 3.13
//! "skillevaluator @ git+https://github.com/NVIDIA/SkillEvaluator.git@v0.1.0"`.
//!
//! CONFIG SEAM (deferred): upstream reads `from hermes_cli.config import
//! load_config` inside `tier1_advisory_enabled`. The hermes-cli config crate
//! is not ported yet, so this module exposes an injectable loader hook
//! (`set_config_loader`) that the config crate wires when it lands; until
//! then the default (enabled) is returned. The loader's observable contract
//! matches the slice of `load_config()` upstream consumes here: an optional
//! full-config mapping whose `skills` section is read if it is an object,
//! ignored otherwise.
//!
//! DIVERGENCE (documented, invisible to upstream tests): upstream builds the
//! temp output dir outside its try/except, so a `TemporaryDirectory` failure
//! would raise out of `run_tier1_scan` despite the "never raises" contract.
//! The Rust port returns `available == false` instead (strictly safer; no
//! caller relies on the raise).

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant};

use serde_json::Value;

/// Scanner binary name (resolved via `PATH`, like `shutil.which`).
///
/// PARITY: `SCANNER_BIN`.
pub const SCANNER_BIN: &str = "skillevaluator";
/// Keyless, deterministic checks (schema/quality are index-pipeline hygiene,
/// not install-time signal). `security` invokes NVIDIA SkillSpector (static
/// rules, no LLM); when absent it reports `status="incomplete"`.
///
/// PARITY: `TIER1_CHECKS`.
pub const TIER1_CHECKS: &str = "pii,unicode,lint,license,security";
/// Default scan timeout, in seconds.
///
/// PARITY: `SCAN_TIMEOUT_SECONDS`.
pub const SCAN_TIMEOUT_SECONDS: u64 = 120;

/// `pii_patterns.yaml` categories indicating a possible REAL credential (not
/// PII hygiene) — the prompt-worthy ones.
///
/// PARITY: `SECRETS_CLASS_CHECKS`.
pub const SECRETS_CLASS_CHECKS: &[&str] = &[
    "database_credentials",
    "hardcoded_secrets",
    "jwt_tokens",
    "webhook_urls",
    "aws_identifiers",
    "github_tokens",
    "private_keys",
];

/// One install-relevant validator finding.
///
/// PARITY: `Tier1Finding` dataclass (upstream lines 32-44).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tier1Finding {
    /// e.g. `"emails"`, `"database_credentials"`.
    pub check: String,
    /// e.g. `"PII Scan"`.
    pub validator: String,
    /// `"critical"` | `"high"` | `"medium"` | `"low"` | `"info"` (lowercased).
    pub severity: String,
    /// Truncated to 200 chars (Python `[:200]`).
    pub message: String,
    /// Source file, may be empty.
    pub file: String,
    /// 1-based line number, 0 when unknown.
    pub line: i64,
    /// Truncated to 200 chars (Python `[:200]`).
    pub suggestion: String,
}

impl Tier1Finding {
    /// True for secrets-class checks (the prompt-worthy ones).
    ///
    /// PARITY: `Tier1Finding.is_secrets_class`.
    pub fn is_secrets_class(&self) -> bool {
        SECRETS_CLASS_CHECKS.contains(&self.check.as_str())
    }

    /// `"file:line"`, bare `file`, or `"?"` when both are missing.
    ///
    /// PARITY: `Tier1Finding.location`.
    pub fn location(&self) -> String {
        if !self.file.is_empty() && self.line != 0 {
            format!("{}:{}", self.file, self.line)
        } else if !self.file.is_empty() {
            self.file.clone()
        } else {
            "?".to_string()
        }
    }
}

/// Reduced scan result for one skill dir.
///
/// PARITY: `Tier1Report` dataclass (upstream lines 47-60).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tier1Report {
    /// False when the scanner is missing/crashing/timed-out/unparseable.
    pub available: bool,
    /// False when any completed validator failed or any finding exists.
    pub passed: bool,
    /// All findings, including ones from `incomplete` validators.
    pub findings: Vec<Tier1Finding>,
    /// Validators that reported `status == "incomplete"`.
    pub incomplete_checks: Vec<String>,
    /// Why the scan is unavailable (debug only).
    pub error: String,
}

impl Tier1Report {
    /// Findings that are NOT secrets-class (informational hygiene).
    ///
    /// PARITY: `Tier1Report.advisory_findings`.
    pub fn advisory_findings(&self) -> Vec<Tier1Finding> {
        self.findings
            .iter()
            .filter(|f| !f.is_secrets_class())
            .cloned()
            .collect()
    }

    /// Secrets-class findings (the prompt-worthy ones).
    ///
    /// PARITY: `Tier1Report.secrets_findings`.
    pub fn secrets_findings(&self) -> Vec<Tier1Finding> {
        self.findings
            .iter()
            .filter(|f| f.is_secrets_class())
            .cloned()
            .collect()
    }
}

/// Config reader hook, wired by the hermes-config crate when it lands.
///
/// Mirrors the upstream `from hermes_cli.config import load_config` call
/// site: returns an optional full-config mapping. `None` represents "no
/// config available" (missing file, parse error, reader raising — all
/// upstream paths that land on enabled).
pub type ConfigLoader = fn() -> Option<Value>;

static CONFIG_LOADER: Mutex<Option<ConfigLoader>> = Mutex::new(None);

/// Wire the config reader (owned by hermes-config when that crate lands).
pub fn set_config_loader(loader: ConfigLoader) {
    *CONFIG_LOADER.lock().unwrap_or_else(|e| e.into_inner()) = Some(loader);
}

/// Clear the injected config reader (restores built-in default: enabled).
pub fn clear_config_loader() {
    *CONFIG_LOADER.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

fn load_full_config() -> Option<Value> {
    let loader = CONFIG_LOADER.lock().unwrap_or_else(|e| e.into_inner());
    let loader = (*loader)?;
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(loader)).ok()?
}

/// `skills.tier1_advisory` (default `True`; safe because the scan is a no-op
/// without the binary).
///
/// PARITY: `tier1_advisory_enabled`. String values compare case-insensitively
/// after trimming against `("false", "0", "no", "off")`; every other shape
/// follows Python truthiness (`None` → false, numbers → nonzero, empty
/// containers → false). Any config error → enabled.
pub fn tier1_advisory_enabled() -> bool {
    let Some(cfg) = load_full_config() else {
        return true;
    };
    let Value::Object(map) = &cfg else {
        return true;
    };
    // Upstream `load_config().get("skills") or {}`: any falsy section lands
    // on `{}` (default enabled); only a truthy dict is actually read.
    let skills = match map.get("skills") {
        Some(Value::Object(skills)) if !skills.is_empty() => skills,
        _ => return true,
    };
    let value = match skills.get("tier1_advisory") {
        None => return true,
        Some(v) => v,
    };
    match value {
        Value::String(s) => {
            !matches!(
                s.trim().to_lowercase().as_str(),
                "false" | "0" | "no" | "off"
            )
        }
        Value::Bool(b) => *b,
        Value::Null => false,
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                i != 0
            } else if let Some(u) = n.as_u64() {
                u != 0
            } else if let Some(f) = n.as_f64() {
                f != 0.0
            } else {
                false
            }
        }
        Value::Array(a) => !a.is_empty(),
        Value::Object(m) => !m.is_empty(),
    }
}

/// Take the first 200 characters (Python `[:200]` slices code points).
fn truncate_200(s: &str) -> String {
    s.chars().take(200).collect()
}

fn str_field(finding_obj: &serde_json::Map<String, Value>, key: &str) -> String {
    finding_obj
        .get(key)
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string()
}

/// `int(f.get("line_number") or 0)`: falsy inputs land on 0; numeric
/// strings parse; floats truncate toward zero.
fn coerce_line(v: Option<&Value>) -> i64 {
    match v {
        None | Some(Value::Null) | Some(Value::Bool(false)) => 0,
        Some(Value::Bool(true)) => 1,
        Some(Value::Number(n)) => {
            if let Some(i) = n.as_i64() {
                i
            } else if let Some(u) = n.as_u64() {
                i64::try_from(u).unwrap_or(i64::MAX)
            } else if let Some(f) = n.as_f64() {
                if !f.is_finite() {
                    0
                } else {
                    f.trunc() as i64
                }
            } else {
                0
            }
        }
        Some(Value::String(s)) if s.trim().is_empty() => 0,
        Some(Value::String(s)) => s.trim().parse::<i64>().unwrap_or(0),
        Some(Value::Array(_)) | Some(Value::Object(_)) => 0,
    }
}

/// Reduce a SkillEvaluator JSON report to install-relevant findings.
/// Findings from `status == "incomplete"` validators are kept (partial
/// evidence is evidence) but excluded from the pass/fail signal.
///
/// PARITY: `_parse_report`.
pub fn _parse_report(report: &Value) -> Tier1Report {
    let mut findings: Vec<Tier1Finding> = Vec::new();
    let mut incomplete: Vec<String> = Vec::new();
    let mut failed = false;
    let results = report
        .get("results")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    for res in &results {
        let validator = res
            .get("validator")
            .and_then(|v| v.as_str())
            .unwrap_or("unknown")
            .to_string();
        let status = res
            .get("status")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_lowercase();
        if status == "incomplete" {
            incomplete.push(validator.clone());
        } else {
            // PARITY: `not res.get("passed", True)` — Python truthiness.
            let passed = match res.get("passed") {
                None => true,
                Some(Value::Bool(b)) => *b,
                Some(Value::Null) => false,
                Some(Value::Number(n)) => {
                    if let Some(i) = n.as_i64() {
                        i != 0
                    } else if let Some(u) = n.as_u64() {
                        u != 0
                    } else if let Some(f) = n.as_f64() {
                        f != 0.0
                    } else {
                        false
                    }
                }
                Some(Value::String(s)) => !s.is_empty(),
                Some(Value::Array(a)) => !a.is_empty(),
                Some(Value::Object(m)) => !m.is_empty(),
            };
            failed = failed || !passed;
        }
        let raw_findings = res
            .get("findings")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        for f in &raw_findings {
            let Some(obj) = f.as_object() else {
                continue;
            };
            findings.push(Tier1Finding {
                check: obj
                    .get("check_name")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string(),
                validator: validator.clone(),
                severity: obj
                    .get("severity")
                    .and_then(|v| v.as_str())
                    .unwrap_or("info")
                    .to_lowercase(),
                message: truncate_200(
                    obj.get("message").and_then(|v| v.as_str()).unwrap_or(""),
                ),
                file: str_field(obj, "file_path"),
                line: coerce_line(obj.get("line_number")),
                suggestion: truncate_200(
                    obj.get("suggestion")
                        .and_then(|v| v.as_str())
                        .unwrap_or(""),
                ),
            });
        }
    }
    let passed = !failed && findings.is_empty();
    Tier1Report {
        available: true,
        passed,
        findings,
        incomplete_checks: incomplete,
        error: String::new(),
    }
}

/// `shutil.which`-equivalent: first executable `binary` on `PATH`, or None.
fn which_binary(binary: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        let cand = dir.join(binary);
        if !cand.is_file() {
            continue;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let exec = fs::metadata(&cand)
                .map(|m| m.permissions().mode() & 0o111 != 0)
                .unwrap_or(false);
            if exec {
                return Some(cand);
            }
        }
        #[cfg(windows)]
        {
            return Some(cand);
        }
    }
    None
}

/// Run SkillEvaluator Tier 1 over one skill dir; any failure returns
/// `available == false`, never raises.
///
/// PARITY: `run_tier1_scan`.
pub fn run_tier1_scan(skill_dir: &Path, timeout_secs: u64) -> Tier1Report {
    let unavailable = |why: String| Tier1Report {
        available: false,
        passed: true,
        findings: Vec::new(),
        incomplete_checks: Vec::new(),
        error: why,
    };
    if which_binary(SCANNER_BIN).is_none() {
        return unavailable("scanner not on PATH".to_string());
    }
    let outdir = match tempfile::tempdir() {
        Ok(d) => d,
        Err(e) => return unavailable(format!("scanner failed to launch: {e}")),
    };
    let mut child = match Command::new(SCANNER_BIN)
        .arg("validate")
        .arg(skill_dir)
        .arg("--checks")
        .arg(TIER1_CHECKS)
        .arg("--no-dedup")
        .arg("-r")
        .arg("json")
        .arg("-o")
        .arg(outdir.path())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    {
        Ok(child) => child,
        Err(e) => return unavailable(format!("scanner failed to launch: {e}")),
    };
    let deadline = Instant::now() + Duration::from_secs(timeout_secs);
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return unavailable(format!(
                        "scan timed out after {timeout_secs}s"
                    ));
                }
                thread::sleep(Duration::from_millis(10));
            }
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return unavailable(format!("scanner failed to launch: {e}"));
            }
        }
    }
    let mut reports: Vec<PathBuf> = fs::read_dir(outdir.path())
        .map(|entries| {
            entries
                .filter_map(|e| e.ok().map(|e| e.path()))
                .filter(|p| {
                    p.file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| {
                            n.starts_with("skillevaluator-output-") && n.ends_with(".json")
                        })
                })
                .collect()
        })
        .unwrap_or_default();
    if reports.is_empty() {
        return unavailable("scanner produced no JSON report".to_string());
    }
    reports.sort();
    let raw = match fs::read(reports.last().expect("non-empty")) {
        Ok(bytes) => bytes,
        Err(e) => return unavailable(format!("unparseable report: {e}")),
    };
    let text = String::from_utf8_lossy(&raw);
    let text = text.strip_prefix('\u{FEFF}').unwrap_or(&text);
    let parsed: Value = match serde_json::from_str(text) {
        Ok(v) => v,
        Err(e) => return unavailable(format!("unparseable report: {e}")),
    };
    if parsed.is_object() {
        _parse_report(&parsed)
    } else {
        unavailable("unexpected report shape".to_string())
    }
}

/// Plain-text advisory summary for console display (`""` when unavailable).
///
/// PARITY: `format_tier1_report` (`limit` defaults to 10 upstream).
pub fn format_tier1_report(report: &Tier1Report, limit: usize) -> String {
    if !report.available {
        return String::new();
    }
    let mut lines: Vec<String> = Vec::new();
    if report.findings.is_empty() {
        if report.incomplete_checks.is_empty() {
            lines.push("SkillEvaluator Tier 1: no findings.".to_string());
        } else {
            lines.push(
                "SkillEvaluator Tier 1: no findings from completed checks.".to_string(),
            );
        }
    } else {
        lines.push(format!(
            "SkillEvaluator Tier 1 (advisory): {} finding(s) — informational, verify before relying on this skill.",
            report.findings.len()
        ));
        let secrets = report.secrets_findings();
        let advisory = report.advisory_findings();
        let shown: Vec<Tier1Finding> = secrets
            .into_iter()
            .chain(advisory)
            .take(limit)
            .collect();
        for f in &shown {
            let tag = if f.is_secrets_class() {
                "SECRETS".to_string()
            } else {
                f.severity.to_uppercase()
            };
            lines.push(format!("  [{}] {} — {}", tag, f.location(), f.message));
        }
        let total = report.findings.len();
        if total > limit {
            lines.push(format!("  … and {} more", total - limit));
        }
    }
    if !report.incomplete_checks.is_empty() {
        lines.push(format!(
            "  (not run: {} — no opinion from these checks)",
            report.incomplete_checks.join(", ")
        ));
    }
    lines.join("\n")
}
