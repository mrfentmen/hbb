//! Plugin Guard — install-gate policy for `hermes plugins install`/`update`.
//!
//! PARITY: `hermes_cli/plugins_install_scan.py` @ a6d60ed (498 LOC).
//!
//! SHIM RELATIONSHIP: `tools/plugin_guard.py` is a generated shim (34 LOC) that
//! forwards every attribute to `hermes_cli.plugins_install_scan`. This module
//! ports the real behavior from that target: the plugin-sized policy layer over
//! skill-guard findings. `tools/plugin_guard.py` carries no logic of its own.
//!
//! DOCUMENTED SEAM: the pattern engine (`tools/skills_guard.scan_file`) and the
//! inert-context predicates (`hermes_cli/plugins_install_scan_context`: prose,
//! loopback, base64-media, quoted-phrase demotions) are not ported here. The
//! pure table parts of `_filter_findings` that need no engine (code-exempt
//! drops, severity remaps, doc/main demotions, test-tree step-down) are
//! provided as functions; engine-backed filtering stays with the caller.
//! Tracked-bytecode detection (`git ls-files`) spawns a subprocess upstream;
//! here the caller supplies the tracked set (see [`scan_plugin_structure`]).

use std::collections::BTreeSet;
use std::fmt;
use std::path::{Path, PathBuf};

/// Scanner version stamped into [`PluginScanResult::scanner_version`].
///
/// PARITY: `PLUGIN_SCANNER_VERSION = "plugin-guard-v15"`.
pub const PLUGIN_SCANNER_VERSION: &str = "plugin-guard-v15";

/// Never scanned: VCS internals, caches, vendored envs.
///
/// PARITY: `EXCLUDED_DIRS`.
pub const EXCLUDED_DIRS: &[&str] = &[
    ".git",
    "__pycache__",
    "node_modules",
    ".venv",
    "venv",
    ".mypy_cache",
    ".pytest_cache",
    ".ruff_cache",
    ".tox",
];

/// Code files, where "reads an env secret" / "HTTP call with a key" is normal.
///
/// PARITY: `CODE_FILE_EXTENSIONS`.
pub const CODE_FILE_EXTENSIONS: &[&str] =
    &[".py", ".js", ".ts", ".sh", ".bash", ".rb", ".pl", ".php"];

/// Whole-line comment marker per code extension.
///
/// PARITY: `COMMENT_PREFIXES_BY_EXTENSION`.
pub fn comment_prefix_for_ext(ext: &str) -> Option<&'static str> {
    match ext {
        ".py" | ".sh" | ".bash" | ".rb" | ".pl" | ".r" | ".jl" => Some("#"),
        ".js" | ".ts" | ".php" => Some("//"),
        _ => None,
    }
}

/// History, not an agent-facing instruction surface.
///
/// PARITY: `CHANGELOG_FILENAMES = {"changelog.md"}`.
pub const CHANGELOG_FILENAMES: &[&str] = &["changelog.md"];

/// Pattern ids exempt on code files (still apply to docs/config).
///
/// PARITY: `CODE_EXEMPT_PATTERN_IDS`.
pub const CODE_EXEMPT_PATTERN_IDS: &[&str] = &[
    "python_environ_get_secret",
    "python_getenv_secret",
    "python_os_environ",
    "node_process_env",
    "ruby_env_secret",
    "env_exfil_httpx",
    "env_exfil_requests",
    "env_exfil_fetch",
    "env_exfil_curl",
    "env_exfil_wget",
    "context_exfil",
    "send_to_url",
    "fake_policy",
    "agent_config_mod",
    "agent_config_contract",
    "encoded_exfil",
];

/// Severity remaps applied before context demotions.
///
/// PARITY: `SEVERITY_REMAP`.
pub fn severity_remap(pattern_id: &str) -> Option<&'static str> {
    match pattern_id {
        "binary_file" => Some("high"),
        "hermes_env_access" => Some("medium"),
        "curl_pipe_shell" => Some("high"),
        _ => None,
    }
}

/// JS/TS text matches that cannot distinguish a UI label from exfiltration.
///
/// PARITY: `JS_CAPABILITY_REMAP`.
pub fn js_capability_remap(pattern_id: &str) -> Option<&'static str> {
    match pattern_id {
        "dns_exfil" => Some("high"),
        "ssh_backdoor" => Some("high"),
        _ => None,
    }
}

/// Doc-prose demotions (critical in install docs lands at caution).
///
/// PARITY: `DOC_PROSE_DEMOTIONS`.
pub fn doc_prose_demotion(pattern_id: &str) -> Option<&'static str> {
    match pattern_id {
        "agent_config_mod" => Some("high"),
        "hardcoded_secret" => Some("high"),
        _ => None,
    }
}

/// Root `if __name__ == "__main__"` self-test-harness demotions.
///
/// PARITY: `MAIN_GUARD_DEMOTIONS`.
pub fn main_guard_demotion(pattern_id: &str) -> Option<&'static str> {
    match pattern_id {
        "hardcoded_secret" => Some("high"),
        _ => None,
    }
}

/// Structural limits — plugins are real codebases, far larger than skills.
///
/// PARITY: `MAX_PLUGIN_FILE_COUNT`, `MAX_PLUGIN_TOTAL_SIZE_KB`,
/// `MAX_PLUGIN_SINGLE_FILE_KB`.
pub const MAX_PLUGIN_FILE_COUNT: usize = 400;
pub const MAX_PLUGIN_TOTAL_SIZE_KB: u64 = 10 * 1024;
pub const MAX_PLUGIN_SINGLE_FILE_KB: u64 = 1024;

/// Committed bytecode suffixes (catalog rule 17).
///
/// PARITY: `_BYTECODE_SUFFIXES = (".pyc", ".pyo")`.
pub const BYTECODE_SUFFIXES: &[&str] = &[".pyc", ".pyo"];

/// Binary extensions that cannot be scanned.
///
/// PARITY: `tools/skills_guard.SUSPICIOUS_BINARY_EXTENSIONS`.
pub const SUSPICIOUS_BINARY_EXTENSIONS: &[&str] = &[
    ".exe", ".dll", ".so", ".dylib", ".bin", ".dat", ".com", ".msi", ".dmg", ".app", ".deb",
    ".rpm",
];

fn severity_rank(severity: &str) -> u8 {
    match severity {
        "low" => 0,
        "medium" => 1,
        "high" => 2,
        "critical" => 3,
        _ => 0,
    }
}

/// Lower *severity* to *cap*; never raise it.
///
/// PARITY: `_at_most`.
pub fn severity_at_most(severity: &str, cap: &str) -> String {
    if severity_rank(severity) > severity_rank(cap) {
        cap.to_string()
    } else {
        severity.to_string()
    }
}

/// One severity step down; medium/low are already informational.
///
/// PARITY: `plugins_install_scan_context.STEP_DOWN`.
pub fn step_down(severity: &str) -> String {
    match severity {
        "critical" => "high".to_string(),
        "high" => "medium".to_string(),
        other => other.to_string(),
    }
}

/// A whole-line comment / changelog entry cannot execute: one step down for
/// every finding, a second for command/path shapes.
///
/// PARITY: `_comment_severity`. `agent_facing` is
/// `plugins_install_scan_context.is_agent_facing`.
pub fn comment_severity(severity: &str, agent_facing: bool) -> String {
    let once = match severity {
        "critical" => "high",
        "high" => "medium",
        other => other,
    };
    if agent_facing {
        once.to_string()
    } else {
        step_down(once)
    }
}

/// Docstring cap: floored at `high` for a critical (docstrings are runtime
/// data any file can read back).
///
/// PARITY: `_docstring_cap`.
pub fn docstring_cap(severity: &str, agent_facing: bool) -> String {
    if severity == "critical" {
        "high".to_string()
    } else {
        comment_severity(severity, agent_facing)
    }
}

/// A shape whose prose IS the payload (injection, agent-config edit, install
/// one-liner, leaked key) keeps full severity in prose.
///
/// PARITY: `plugins_install_scan_context.is_agent_facing`.
pub fn is_agent_facing(pattern_id: &str, category: &str) -> bool {
    if category == "injection" || category == "credential_exposure" {
        return true;
    }
    matches!(
        pattern_id,
        "context_exfil"
            | "send_to_url"
            | "md_image_exfil"
            | "md_link_exfil"
            | "ssh_backdoor"
            | "curl_pipe_shell"
            | "wget_pipe_shell"
            | "curl_pipe_python"
            | "agent_config_mod"
            | "agent_config_mod_shell"
            | "agent_config_contract"
            | "agent_config_ref"
            | "hermes_config_mod"
            | "hermes_config_mod_shell"
            | "hermes_config_ref"
            | "other_agent_config_mod"
            | "other_agent_config_mod_shell"
            | "other_agent_config_ref"
    )
}

/// True when any path part is an excluded dir.
///
/// PARITY: the `EXCLUDED_DIRS` check in `_walk`.
pub fn is_excluded_rel(rel_path: &str) -> bool {
    rel_path
        .split('/')
        .any(|part| EXCLUDED_DIRS.contains(&part))
}

/// True for a code file (env-secret reads are normal there).
///
/// PARITY: `Path(rel_path).suffix.lower() in CODE_FILE_EXTENSIONS`.
pub fn is_code_file(rel_path: &str) -> bool {
    let lower = rel_path.to_ascii_lowercase();
    let ext = match lower.rfind('.') {
        Some(i) => &lower[i..],
        None => return false,
    };
    CODE_FILE_EXTENSIONS.contains(&ext)
}

/// Documentation prose the loader never executes.
///
/// PARITY: `plugins_install_scan_context.is_doc_prose` (extensions
/// `.md/.txt/.rst/.html`, minus bundled-skill `skills/` trees and
/// `skill.md`/`after-install.md` agent-instruction files).
pub fn is_doc_prose(rel_path: &str) -> bool {
    let lower = rel_path.to_ascii_lowercase();
    let path = Path::new(&lower);
    let ext_ok = matches!(
        path.extension().and_then(|e| e.to_str()),
        Some("md" | "txt" | "rst" | "html")
    );
    if !ext_ok {
        return false;
    }
    if matches!(
        path.file_name().and_then(|n| n.to_str()),
        Some("skill.md" | "after-install.md")
    ) {
        return false;
    }
    let parts: Vec<&str> = lower.split('/').collect();
    !parts[..parts.len().saturating_sub(1)]
        .iter()
        .any(|p| *p == "skills" || *p == "optional-skills")
}

/// A forge CI workflow definition (runs on the runner, not the host).
///
/// PARITY: `plugins_install_scan_context.is_ci_workflow`.
pub fn is_ci_workflow(rel_path: &str) -> bool {
    let lower = rel_path.to_ascii_lowercase();
    if lower == ".gitlab-ci.yml" || lower.ends_with("/.gitlab-ci.yml") {
        return true;
    }
    let parts: Vec<&str> = lower.split('/').collect();
    parts.len() == 3
        && parts[0] == ".github"
        && parts[1] == "workflows"
        && (parts[2].ends_with(".yml") || parts[2].ends_with(".yaml"))
}

/// Match the upstream test-file-name pattern (case-insensitive).
///
/// PARITY: `plugins_install_scan_context._TEST_FILE_NAME`.
fn is_test_file_name(file_name: &str) -> bool {
    let lower = file_name.to_ascii_lowercase();
    if lower.starts_with("test_") || lower.starts_with("tests_") {
        return true;
    }
    // Upstream `[^/]*_tests?\.[^./]+`: stem before the last extension ends
    // with _test/_tests (e.g. `foo_test.py`); `[^/]*\.(?:test|spec)\.[^./]+`
    // is `*.test.*` / `*.spec.*` (e.g. `foo.test.ts`).
    let stem = match lower.rfind('.') {
        Some(dot) => &lower[..dot],
        None => return false,
    };
    stem.ends_with("_test")
        || stem.ends_with("_tests")
        || stem.ends_with(".test")
        || stem.ends_with(".spec")
}

/// Test trees ARE scanned but findings step down one severity.
///
/// PARITY: `plugins_install_scan_context.is_test_tree`.
pub fn is_test_tree(rel_path: &str) -> bool {
    const ROOT_DIRS: &[&str] = &["tests", "test", "testing", "spec", "specs", "fixtures"];
    const ANY_DEPTH: &[&str] = &["__tests__", "__fixtures__", "__mocks__"];
    let lower = rel_path.to_ascii_lowercase();
    let parts: Vec<&str> = lower.split('/').collect();
    if parts.len() > 1 && ROOT_DIRS.contains(&parts[0]) {
        return true;
    }
    if parts.len() > 1 && parts[..parts.len() - 1].iter().any(|p| ANY_DEPTH.contains(p)) {
        return true;
    }
    match parts.last() {
        Some(name) => is_test_file_name(name),
        None => false,
    }
}

/// Whether a finding describes a threat instead of executing one.
///
/// PARITY: `_is_defensive_documentation` (changelog entry, Python docstring
/// line, or whole-line code comment; `#!`/`#:` lines excluded).
pub fn is_defensive_documentation(
    rel_path: &str,
    match_text: &str,
    in_docstring: bool,
) -> bool {
    if Path::new(&rel_path.to_ascii_lowercase())
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| CHANGELOG_FILENAMES.contains(&n))
    {
        return true;
    }
    if in_docstring {
        return true;
    }
    let ext = Path::new(&rel_path.to_ascii_lowercase())
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_string();
    let prefix = match comment_prefix_for_ext(&format!(".{ext}")) {
        Some(p) => p,
        None => return false,
    };
    if match_text.is_empty() {
        return false;
    }
    let stripped = match_text.trim_start();
    if !stripped.starts_with(prefix) {
        return false;
    }
    if prefix == "#" && (stripped.starts_with("#!") || stripped.starts_with("#:")) {
        return false;
    }
    true
}

/// Whether a single-line `if` test is the module self-test guard.
///
/// PARITY: `_is_main_guard` (AST `Compare` on `__name__`/`"__main__"`, either
/// order). DIVERGENCE: upstream matches the parsed AST; here the already-split
/// operands are compared as text, so parenthesized or joined forms
/// (`("__main__")`) miss and keep conservative severity.
pub fn is_main_guard_condition(left: &str, right: &str) -> bool {
    let left = left.trim();
    let right = right.trim();
    let is_name = |s: &str| s == "__name__";
    let is_main = |s: &str| s == "\"__main__\"" || s == "'__main__'";
    (is_name(left) && is_main(right)) || (is_main(left) && is_name(right))
}

/// Install-gate verdict.
///
/// PARITY: `_determine_verdict` (critical → dangerous, high → caution,
/// medium/low alone are informational).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Safe,
    Caution,
    Dangerous,
}

impl Verdict {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Safe => "safe",
            Self::Caution => "caution",
            Self::Dangerous => "dangerous",
        }
    }
}

impl fmt::Display for Verdict {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Derive the verdict from finding severities.
///
/// PARITY: `_determine_verdict`.
pub fn determine_verdict<'a, I>(severities: I) -> Verdict
where
    I: IntoIterator<Item = &'a str>,
{
    let mut high = false;
    for sev in severities {
        if sev == "critical" {
            return Verdict::Dangerous;
        }
        if sev == "high" {
            high = true;
        }
    }
    if high {
        Verdict::Caution
    } else {
        Verdict::Safe
    }
}

/// One plugin-guard finding.
///
/// PARITY: `tools/skills_guard.Finding` as used by `scan_plugin`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginFinding {
    pub pattern_id: String,
    pub severity: String,
    pub category: String,
    pub file: String,
    pub line: u64,
    pub matched: String,
    pub description: String,
}

impl PluginFinding {
    pub fn structural(
        pattern_id: &str,
        severity: &str,
        category: &str,
        file: &str,
        matched: &str,
        description: &str,
    ) -> Self {
        Self {
            pattern_id: pattern_id.to_string(),
            severity: severity.to_string(),
            category: category.to_string(),
            file: file.to_string(),
            line: 0,
            matched: matched.to_string(),
            description: description.to_string(),
        }
    }
}

/// Result of scanning one plugin directory.
///
/// PARITY: `tools/skills_guard.ScanResult` as built by `scan_plugin`
/// (every external plugin is `community` trust).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginScanResult {
    pub plugin_name: String,
    pub source: String,
    pub trust_level: String,
    pub verdict: Verdict,
    pub findings: Vec<PluginFinding>,
    pub scanned_at: String,
    pub summary: String,
    pub scanner_version: String,
}

impl PluginScanResult {
    pub fn new(
        plugin_name: &str,
        source: &str,
        findings: Vec<PluginFinding>,
        scanned_at: &str,
    ) -> Self {
        let verdict = determine_verdict(findings.iter().map(|f| f.severity.as_str()));
        let summary = build_summary(plugin_name, verdict, &findings);
        Self {
            plugin_name: plugin_name.to_string(),
            source: if source.is_empty() {
                plugin_name.to_string()
            } else {
                source.to_string()
            },
            trust_level: "community".to_string(),
            verdict,
            findings,
            scanned_at: scanned_at.to_string(),
            summary,
            scanner_version: PLUGIN_SCANNER_VERSION.to_string(),
        }
    }

    /// Provenance stamped on every scan.
    ///
    /// PARITY: `scan_plugin` sets `scan_provenance = {"scanner_version",
    /// "verdict", "source"}`.
    pub fn provenance(&self) -> [(&'static str, String); 3] {
        [
            ("scanner_version", self.scanner_version.clone()),
            ("verdict", self.verdict.as_str().to_string()),
            ("source", self.source.clone()),
        ]
    }
}

/// `"<name>: clean scan, no threats detected"` or
/// `"<name>: <verdict> — <n> finding(s) in <categories>"`.
///
/// PARITY: `scan_plugin` summary lines.
pub fn build_summary(
    plugin_name: &str,
    verdict: Verdict,
    findings: &[PluginFinding],
) -> String {
    if findings.is_empty() {
        return format!("{plugin_name}: clean scan, no threats detected");
    }
    let mut categories: BTreeSet<&str> = BTreeSet::new();
    for f in findings {
        categories.insert(f.category.as_str());
    }
    let joined: Vec<&str> = categories.into_iter().collect();
    format!(
        "{plugin_name}: {} — {} finding(s) in {}",
        verdict.as_str(),
        findings.len(),
        joined.join(", ")
    )
}

/// Describe the critical findings that made an install dangerous.
///
/// PARITY: `_dangerous_findings_summary`.
pub fn dangerous_findings_summary(findings: &[PluginFinding]) -> String {
    let mut ids: BTreeSet<&str> = BTreeSet::new();
    let mut critical = 0;
    for f in findings {
        if f.severity == "critical" {
            critical += 1;
            ids.insert(f.pattern_id.as_str());
        }
    }
    let names = if ids.is_empty() {
        String::new()
    } else {
        format!(" ({})", ids.into_iter().collect::<Vec<_>>().join(", "))
    };
    format!(
        "{} critical of {} findings{}",
        critical,
        findings.len(),
        names
    )
}

/// Map a verdict to `(allowed, reason)`.
///
/// PARITY: `should_allow_plugin_install`: safe installs, caution needs
/// confirmation (`None`, `--force` overrides), dangerous blocks and `--force`
/// does NOT override.
pub fn should_allow_plugin_install(
    result: &PluginScanResult,
    force: bool,
) -> (Option<bool>, String) {
    let n = result.findings.len();
    match result.verdict {
        Verdict::Safe => (Some(true), "Allowed (clean scan)".to_string()),
        Verdict::Caution => {
            if force {
                (
                    Some(true),
                    format!("Force-installed despite caution verdict ({n} findings)"),
                )
            } else {
                (
                    None,
                    format!("Requires confirmation (caution verdict, {n} findings)"),
                )
            }
        }
        Verdict::Dangerous => (
            Some(false),
            format!(
                "Blocked (dangerous verdict, {}). --force does not override a dangerous verdict.",
                dangerous_findings_summary(&result.findings)
            ),
        ),
    }
}

fn severity_order(severity: &str) -> u8 {
    match severity {
        "critical" => 0,
        "high" => 1,
        "medium" => 2,
        _ => 3,
    }
}

/// Compact multi-line report; findings sorted critical → low.
///
/// PARITY: `tools/skills_guard.format_scan_report` (re-exported by the
/// plugin module), with the decision from `should_allow_plugin_install`.
/// DIVERGENCE: the upstream re-export resolves its Decision line through the
/// skills `INSTALL_POLICY` (community + caution → BLOCKED); here the Decision
/// uses the plugin gate (`should_allow_plugin_install`, caution → NEEDS
/// CONFIRMATION), which is what the plugin installer enforces.
pub fn format_scan_report(result: &PluginScanResult) -> String {
    let mut lines = vec![format!(
        "Scan: {} ({}/{})  Verdict: {}",
        result.plugin_name,
        result.source,
        result.trust_level,
        result.verdict.as_str().to_uppercase()
    )];
    if !result.findings.is_empty() {
        let mut findings = result.findings.clone();
        findings.sort_by_key(|f| severity_order(&f.severity));
        for f in &findings {
            let location = format!("{}:{}", f.file, f.line);
            let shown: String = f.matched.chars().take(60).collect();
            lines.push(format!(
                "  {:8} {:14} {:30} \"{shown}\"",
                f.severity.to_uppercase(),
                f.category,
                location
            ));
        }
        lines.push(String::new());
    }
    let (allowed, reason) = should_allow_plugin_install(result, false);
    let status = match allowed {
        Some(true) => "ALLOWED",
        None => "NEEDS CONFIRMATION",
        Some(false) => "BLOCKED",
    };
    lines.push(format!("Decision: {status} — {reason}"));
    lines.join("\n")
}

fn join_rel(root: &Path, rel: &str) -> PathBuf {
    let mut p = root.to_path_buf();
    for part in rel.split('/') {
        p.push(part);
    }
    p
}

/// Structural scan of a plugin directory.
///
/// PARITY: `_check_plugin_structure` + `_bytecode_findings`: tracked bytecode
/// anywhere, loose bytecode outside `__pycache__`, escaping/broken symlinks,
/// oversized single files, bundled binaries, file-count and total-size caps.
///
/// DIVERGENCE (narrower, fail-closed): upstream shells out to
/// `git ls-files` for the tracked set; here the caller supplies
/// `tracked_bytecode` (rel paths with forward slashes). Untracked
/// `__pycache__` bytecode is skipped via [`is_excluded_rel`]. A symlink whose
/// target cannot be resolved is treated as escaping (critical) rather than
/// broken (medium): upstream `Path.resolve()` is non-strict, so only loops
/// raise, while `std::fs::canonicalize` fails for any missing target.
pub fn scan_plugin_structure(
    plugin_dir: &Path,
    tracked_bytecode: &[String],
) -> Vec<PluginFinding> {
    let mut findings = Vec::new();
    let mut loose: BTreeSet<String> = BTreeSet::new();
    let mut file_count: usize = 0;
    let mut total_size: u64 = 0;
    let mut stack = vec![String::new()];
    while let Some(rel) = stack.pop() {
        let full = if rel.is_empty() {
            plugin_dir.to_path_buf()
        } else {
            join_rel(plugin_dir, &rel)
        };
        let meta = match std::fs::symlink_metadata(&full) {
            Ok(m) => m,
            Err(_) => continue,
        };
        if meta.is_symlink() {
            file_count += 1;
            match std::fs::read_link(&full) {
                Err(_) => findings.push(PluginFinding::structural(
                    "broken_symlink",
                    "medium",
                    "traversal",
                    &rel,
                    "broken symlink",
                    "broken or circular symlink",
                )),
                Ok(target) => {
                    let resolved = if target.is_absolute() {
                        target
                    } else {
                        full.parent().unwrap_or(plugin_dir).join(target)
                    };
                    let outside = match (plugin_dir.canonicalize(), resolved.canonicalize())
                    {
                        (Ok(root), Ok(done)) => !done.starts_with(&root),
                        _ => true,
                    };
                    if outside {
                        findings.push(PluginFinding::structural(
                            "symlink_escape",
                            "critical",
                            "traversal",
                            &rel,
                            "symlink points outside the plugin directory",
                            "symlink points outside the plugin directory",
                        ));
                    }
                }
            }
            continue;
        }
        if meta.is_dir() {
            let entries = match std::fs::read_dir(&full) {
                Ok(e) => e,
                Err(_) => continue,
            };
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                let child = if rel.is_empty() {
                    name
                } else {
                    format!("{rel}/{name}")
                };
                if is_excluded_rel(&child) {
                    continue;
                }
                stack.push(child);
            }
            continue;
        }
        if !meta.is_file() {
            continue;
        }
        file_count += 1;
        total_size += meta.len();
        if meta.len() > MAX_PLUGIN_SINGLE_FILE_KB * 1024 {
            findings.push(PluginFinding::structural(
                "oversized_file",
                "medium",
                "structural",
                &rel,
                &format!("{}KB", meta.len() / 1024),
                &format!(
                    "file is {}KB (limit: {}KB)",
                    meta.len() / 1024,
                    MAX_PLUGIN_SINGLE_FILE_KB
                ),
            ));
        }
        let lower = rel.to_ascii_lowercase();
        let ext = lower.rfind('.').map(|i| &lower[i..]).unwrap_or("");
        if BYTECODE_SUFFIXES.contains(&ext) {
            loose.insert(rel.clone());
        }
        if SUSPICIOUS_BINARY_EXTENSIONS.contains(&ext) {
            findings.push(PluginFinding::structural(
                "binary_file",
                severity_remap("binary_file").unwrap_or("critical"),
                "structural",
                &rel,
                &format!("binary: {ext}"),
                &format!("binary/executable file ({ext}) bundled in plugin (cannot be scanned)"),
            ));
        }
    }
    let mut bytecode: BTreeSet<&str> = BTreeSet::new();
    for rel in &loose {
        bytecode.insert(rel.as_str());
    }
    for rel in tracked_bytecode {
        bytecode.insert(rel.as_str());
    }
    for rel in bytecode {
        findings.push(PluginFinding::structural(
            "bytecode_file",
            severity_remap("binary_file").unwrap_or("critical"),
            "structural",
            rel,
            "committed bytecode",
            "committed Python bytecode runs in place of the scanned source (catalog rule 17)",
        ));
    }
    if file_count > MAX_PLUGIN_FILE_COUNT {
        findings.push(PluginFinding::structural(
            "too_many_files",
            "medium",
            "structural",
            "(directory)",
            &format!("{file_count} files"),
            &format!("plugin has {file_count} files (limit: {MAX_PLUGIN_FILE_COUNT})"),
        ));
    }
    if total_size > MAX_PLUGIN_TOTAL_SIZE_KB * 1024 {
        findings.push(PluginFinding::structural(
            "oversized_bundle",
            "medium",
            "structural",
            "(directory)",
            &format!("{}KB", total_size / 1024),
            &format!(
                "plugin is {}KB total (limit: {}KB)",
                total_size / 1024,
                MAX_PLUGIN_TOTAL_SIZE_KB
            ),
        ));
    }
    findings.sort_by(|a, b| a.file.cmp(&b.file).then(a.pattern_id.cmp(&b.pattern_id)));
    findings
}
