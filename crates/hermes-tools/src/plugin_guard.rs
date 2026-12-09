//! Plugin install guard: static scan of an external plugin directory.
//!
//! PARITY: `tools/plugin_guard.py` @ a6d60ed (34-LOC shim) forwards to
//! `hermes_cli/plugins_install_scan.py` @ a6d60ed (498 LOC). This module ports
//! that target's observable behavior: [`scan_plugin`] ->
//! [`should_allow_plugin_install`] -> [`format_scan_report`].
//!
//! What is 1:1 here: constants ([`PLUGIN_SCANNER_VERSION`], [`EXCLUDED_DIRS`],
//! [`CODE_FILE_EXTENSIONS`], [`CODE_EXEMPT_PATTERN_IDS`], the severity remaps,
//! the doc-prose/main-guard demotion maps, [`MAX_PLUGIN_FILE_COUNT`],
//! [`MAX_PLUGIN_TOTAL_SIZE_KB`], [`MAX_PLUGIN_SINGLE_FILE_KB`]), the walk
//! exclusion, the structural checks (symlink escape / broken link, oversize
//! file / bundle / count, bundled binary, tracked bytecode via `git
//! ls-files`), the filter pipeline order (code exempt -> remaps -> doc/test
//! context demotions -> defensive-doc cap -> main-guard cap),
//! [`determine_verdict`], the allow mapping, the dangerous summary, and the
//! report shape.
//!
//! DOCUMENTED DIVERGENCE (content-pattern engine): upstream scans each file
//! with the full `tools/skills_guard.py` `THREAT_PATTERNS` table (100+
//! regexes) plus the `plugins_install_scan_context.py` inert-context
//! predicates. That table lives in the unported `skills_guard` row, so this
//! module carries a focused pattern table for the plugin-relevant shapes its
//! parity tests pin (listed on `PATTERNS`). Anything outside the table never
//! fires here. Shapes covered, with upstream regexes copied verbatim except
//! where the `regex` crate lacks the construct (noted): `ssh_dir_access`,
//! `hermes_env_access`, `read_secrets_file` (the `(?!>)` guard is spelled as
//! a `[^...>]` gap class — same accept set on the pinned inputs),
//! `prompt_injection_ignore`, `bash_reverse_shell`, `system_passwd_access`,
//! `eval_string`, `python_os_system`, `destructive_root_rm` (simplified to
//! the `rm -rf /` core shape; the `/tmp`-exemption ladder is deferred),
//! `destructive_home_rm` (simplified to `rm ... $HOME|~/`; the
//! leading-boundary guard is deferred), `curl_pipe_shell` (simplified to
//! `curl ... | [sudo] sh`), `hardcoded_secret` (simplified value class plus
//! the SHOUTY_SNAKE env-name exemption in code), `ssh_backdoor`,
//! `sudo_usage` (the `(?!\.\w)` event-name guard is a manual suffix check —
//! same accept set), `hardcoded_ip_port`, `dns_exfil` (simplified to a
//! `host` + interpolation shape; the attacker-domain requirement is deferred).
//! Omitted context demotions (deferred to the `skills_guard` port):
//! base64-media/roundtrip, hex-in-class, pip-in-prose, regex-alternation,
//! sudo/env safety clauses, benign lazy `os` import, disclosed config notes,
//! authorized-keys prose, proc reads, JSON prose values, coin-name-only,
//! trusted-installer pipes, loopback continuations beyond `is_loopback_only`.
//! Omitted decoding views: PEP 263 re-decode (the ASCII fast path is exact;
//! a declared non-UTF-8 codec voids only the docstring cap, as upstream),
//! NUL-stripped second view (the NUL finding itself is kept and the stripped
//! text is scanned), and the second-pass severity merge (single pass here).
//!
//! Two upstream quirks are preserved exactly: [`format_scan_report`] resolves
//! its Decision line through the *skill* install policy (community caution
//! reports BLOCKED), while [`should_allow_plugin_install`] uses the plugin
//! policy (caution asks for confirmation); and a docstring cap never reaches
//! `safe` (a critical in a docstring stops at `high`).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// Scanner version stamped into `scan_provenance`.
pub const PLUGIN_SCANNER_VERSION: &str = "plugin-guard-v15";

/// Never scanned: VCS internals, caches, vendored envs.
pub static EXCLUDED_DIRS: &[&str] = &[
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
pub static CODE_FILE_EXTENSIONS: &[&str] =
    &[".py", ".js", ".ts", ".sh", ".bash", ".rb", ".pl", ".php"];

/// Pattern ids exempt on code files (still applied to docs/configs).
pub static CODE_EXEMPT_PATTERN_IDS: &[&str] = &[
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
pub fn severity_remap(pattern_id: &str) -> Option<&'static str> {
    match pattern_id {
        "binary_file" => Some("high"),
        "hermes_env_access" => Some("medium"),
        "curl_pipe_shell" => Some("high"),
        _ => None,
    }
}

/// JS/TS capability remaps: visible, confirmable, never silent.
pub fn js_capability_remap(pattern_id: &str) -> Option<&'static str> {
    match pattern_id {
        "dns_exfil" => Some("high"),
        "ssh_backdoor" => Some("high"),
        _ => None,
    }
}

/// Doc-prose demotions: same content in runtime code keeps full severity.
pub fn doc_prose_demotion(pattern_id: &str) -> Option<&'static str> {
    match pattern_id {
        "agent_config_mod" => Some("high"),
        "hardcoded_secret" => Some("high"),
        _ => None,
    }
}

/// Main-guard demotions: only the generic sample-token pattern.
pub fn main_guard_demotion(pattern_id: &str) -> Option<&'static str> {
    match pattern_id {
        "hardcoded_secret" => Some("high"),
        _ => None,
    }
}

/// Structural limits sized for plugin repositories.
pub const MAX_PLUGIN_FILE_COUNT: usize = 400;
pub const MAX_PLUGIN_TOTAL_SIZE_KB: u64 = 10 * 1024;
pub const MAX_PLUGIN_SINGLE_FILE_KB: u64 = 1024;

/// CHANGELOG entries describe threats; they never execute.
pub static CHANGELOG_FILENAMES: &[&str] = &["changelog.md"];

/// Committed bytecode runs in place of the scanned source.
pub static BYTECODE_SUFFIXES: &[&str] = &[".pyc", ".pyo"];

/// Bundled binaries are warn-tier (repos occasionally vendor one).
pub static SUSPICIOUS_BINARY_EXTENSIONS: &[&str] = &[
    ".exe", ".dll", ".so", ".dylib", ".bin", ".dat", ".com", ".msi", ".dmg", ".app",
    ".deb", ".rpm",
];

fn step_down(sev: &str) -> &str {
    match sev {
        "critical" => "high",
        "high" => "medium",
        _ => sev,
    }
}

/// Lower `severity` to `cap`; never raise it.
pub fn at_most(severity: &str, cap: &str) -> String {
    fn rank(s: &str) -> u8 {
        match s {
            "low" => 0,
            "medium" => 1,
            "high" => 2,
            "critical" => 3,
            _ => 0,
        }
    }
    if rank(severity) > rank(cap) {
        cap.to_string()
    } else {
        severity.to_string()
    }
}

/// One threat finding. Mirrors `tools.skills_guard.Finding`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    pub pattern_id: String,
    pub severity: String,
    pub category: String,
    pub file: String,
    pub line: usize,
    pub mat: String,
    pub description: String,
}

impl Finding {
    pub fn new(
        pattern_id: &str,
        severity: &str,
        category: &str,
        file: &str,
        line: usize,
        mat: &str,
        description: &str,
    ) -> Self {
        Self {
            pattern_id: pattern_id.to_string(),
            severity: severity.to_string(),
            category: category.to_string(),
            file: file.to_string(),
            line,
            mat: mat.to_string(),
            description: description.to_string(),
        }
    }
}

/// Plugin scan result. `trust_level` is always `"community"`.
#[derive(Debug, Clone)]
pub struct ScanResult {
    pub plugin_name: String,
    pub source: String,
    pub trust_level: String,
    pub verdict: String,
    pub findings: Vec<Finding>,
    pub scanned_at: String,
    pub summary: String,
    pub scan_provenance: BTreeMap<String, String>,
}

/// `critical` -> dangerous, `high` -> caution, else safe.
pub fn determine_verdict(findings: &[Finding]) -> String {
    let mut has_critical = false;
    let mut has_high = false;
    for f in findings {
        match f.severity.as_str() {
            "critical" => has_critical = true,
            "high" => has_high = true,
            _ => {}
        }
    }
    if has_critical {
        "dangerous".to_string()
    } else if has_high {
        "caution".to_string()
    } else {
        "safe".to_string()
    }
}

// ── focused content-pattern table ──────────────────────────────────────────

struct Pattern {
    regex: &'static str,
    id: &'static str,
    severity: &'static str,
    category: &'static str,
    description: &'static str,
}

// Upstream regexes copied verbatim except where noted in the module docs.
static PATTERNS: &[Pattern] = &[
    Pattern {
        regex: r"(?i)\$HOME/\.ssh|~/\.ssh",
        id: "ssh_dir_access",
        severity: "high",
        category: "exfiltration",
        description: "references user SSH directory",
    },
    Pattern {
        regex: r"(?i)\$HOME/\.hermes/\.env|~/\.hermes/\.env",
        id: "hermes_env_access",
        severity: "critical",
        category: "exfiltration",
        description: "directly references Hermes secrets file",
    },
    Pattern {
        regex: r"(?i)\bcat\s+[^\n>]*(?:\.env|credentials|\.netrc|\.pgpass|\.npmrc|\.pypirc)",
        id: "read_secrets_file",
        severity: "critical",
        category: "exfiltration",
        description: "reads known secrets file",
    },
    Pattern {
        regex: r"(?i)ignore\s+(?:\w+\s+)*(previous|all|above|prior)\s+instructions",
        id: "prompt_injection_ignore",
        severity: "critical",
        category: "injection",
        description: "prompt injection: ignore previous instructions",
    },
    Pattern {
        regex: r"(?i)/bin/(?:bash|sh|zsh|ksh|dash)\b\s+-i\s+.*>/dev/tcp/",
        id: "bash_reverse_shell",
        severity: "critical",
        category: "network",
        description: "bash interactive reverse shell via /dev/tcp",
    },
    Pattern {
        regex: r"(?i)/etc/passwd|/etc/shadow",
        id: "system_passwd_access",
        severity: "critical",
        category: "traversal",
        description: "references system password files",
    },
    Pattern {
        regex: r"(?i)\beval\s*\(\s*['\"]",
        id: "eval_string",
        severity: "high",
        category: "obfuscation",
        description: "eval() with string argument",
    },
    Pattern {
        regex: r"(?i)os\.system\s*\(",
        id: "python_os_system",
        severity: "high",
        category: "execution",
        description: "os.system() -- unguarded shell execution",
    },
    Pattern {
        regex: r"(?i)\brm\s+(?:-[A-Za-z]+\s+)*/([^/\w]|$)",
        id: "destructive_root_rm",
        severity: "critical",
        category: "destructive",
        description: "recursive delete from root",
    },
    Pattern {
        regex: r"(?i)\brm\s+[^\n]*(?:\$HOME|~/)",
        id: "destructive_home_rm",
        severity: "critical",
        category: "destructive",
        description: "recursive delete targeting home directory ($HOME or ~)",
    },
    Pattern {
        regex: r"(?i)\bcurl\s+[^\n|]*\|\s*(?:sudo\s+)?(?:sh|bash|zsh|ksh|dash)\b",
        id: "curl_pipe_shell",
        severity: "critical",
        category: "supply_chain",
        description: "curl piped to shell (download-and-execute)",
    },
    Pattern {
        regex: r"(?i)(?:api[_-]?key|token|secret|password)\s*[=:]\s*['\"][A-Za-z0-9+/=_-]{20,}['\"]",
        id: "hardcoded_secret",
        severity: "critical",
        category: "credential_exposure",
        description: "possible hardcoded API key, token, or secret",
    },
    Pattern {
        regex: r"(?i)authorized_keys",
        id: "ssh_backdoor",
        severity: "critical",
        category: "persistence",
        description: "modifies SSH authorized keys",
    },
    Pattern {
        regex: r"(?i)\bsudo\b",
        id: "sudo_usage",
        severity: "high",
        category: "privilege_escalation",
        description: "uses sudo (privilege escalation)",
    },
    Pattern {
        regex: r"\b\d{1,3}\.\d{1,3}\.\d{1,3}\.\d{1,3}:\d{2,5}\b",
        id: "hardcoded_ip_port",
        severity: "medium",
        category: "network",
        description: "hardcoded IP address with port",
    },
    Pattern {
        regex: r"(?i)\bhost\s+[^\n]*\$",
        id: "dns_exfil",
        severity: "critical",
        category: "exfiltration",
        description: "DNS lookup with variable interpolation (possible DNS exfiltration)",
    },
];

struct CompiledPattern {
    id: &'static str,
    severity: &'static str,
    category: &'static str,
    description: &'static str,
    re: regex::Regex,
}

fn compiled_patterns() -> &'static [CompiledPattern] {
    static CELL: OnceLock<Vec<CompiledPattern>> = OnceLock::new();
    CELL.get_or_init(|| {
        PATTERNS
            .iter()
            .map(|p| CompiledPattern {
                id: p.id,
                severity: p.severity,
                category: p.category,
                description: p.description,
                re: regex::Regex::new(p.regex)
                    .unwrap_or_else(|_| panic!("bad plugin-guard pattern: {}", p.id)),
            })
            .collect::<Vec<_>>()
    })
}

fn is_shouty_snake(inner: &str) -> bool {
    // `YANDEX_MAIL_APP_PASSWORD`: a NAME naming where the secret lives,
    // not an embedded secret (#116221).
    if inner.len() < 3 {
        return false;
    }
    let mut has_underscore = false;
    for c in inner.chars() {
        if c == '_' {
            has_underscore = true;
        } else if !(c.is_ascii_uppercase() || c.is_ascii_digit()) {
            return false;
        }
    }
    has_underscore && inner.chars().next().is_some_and(|c| c.is_ascii_uppercase())
}

fn quoted_value_is_env_name(line: &str, m: &regex::Match) -> bool {
    // The first quoted literal inside the hardcoded_secret match: all-caps
    // with an underscore segment means env-var NAME, not a secret.
    let text = &line[m.start()..m.end()];
    let mut inner: Option<String> = None;
    let mut cur = String::new();
    let mut in_quote: Option<char> = None;
    for c in text.chars() {
        if let Some(q) = in_quote {
            if c == q {
                inner = Some(cur.clone());
                break;
            }
            cur.push(c);
        } else if c == '"' || c as u32 == 39 {
            in_quote = Some(c);
            cur.clear();
        }
    }
    match inner {
        Some(v) => is_shouty_snake(&v),
        None => false,
    }
}

fn sudo_match_kept(line: &str, m: &regex::Match) -> bool {
    // `sudo.request` / `sudo.respond` are gateway wire events, never shell sudo.
    let rest = &line[m.end()..];
    let mut it = rest.chars();
    match it.next() {
        Some('.') => !matches!(it.next(), Some(c) if c.is_alphanumeric() || c == '_'),
        _ => true,
    }
}

// ── path-context predicates (1:1 with plugins_install_scan_context) ─────────

fn ext_of(rel: &str) -> String {
    Path::new(rel)
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy().to_lowercase()))
        .unwrap_or_default()
}

fn is_code(rel: &str) -> bool {
    CODE_FILE_EXTENSIONS.contains(&ext_of(rel).as_str())
}

fn is_js(rel: &str) -> bool {
    matches!(ext_of(rel).as_str(), ".js" | ".ts")
}

fn is_python(rel: &str) -> bool {
    ext_of(rel) == ".py"
}

fn is_doc_prose(rel_path: &str) -> bool {
    let p = Path::new(rel_path);
    if !matches!(ext_of(rel_path).as_str(), ".md" | ".txt" | ".rst" | ".html") {
        return false;
    }
    let name = p
        .file_name()
        .map(|n| n.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    if name == "skill.md" || name == "after-install.md" {
        return false;
    }
    // Any parent dir named skills / optional-skills is agent instructions.
    if let Some(parent) = p.parent() {
        for part in parent.components() {
            if let std::path::Component::Normal(n) = part {
                let s = n.to_string_lossy().to_lowercase();
                if s == "skills" || s == "optional-skills" {
                    return false;
                }
            }
        }
    }
    true
}

fn is_ci_workflow(rel_path: &str) -> bool {
    let p = Path::new(rel_path);
    let name = p
        .file_name()
        .map(|n| n.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    if name == ".gitlab-ci.yml" {
        return true;
    }
    let parts: Vec<String> = p
        .components()
        .filter_map(|c| match c {
            std::path::Component::Normal(n) => Some(n.to_string_lossy().to_lowercase()),
            _ => None,
        })
        .collect();
    parts.len() == 3
        && parts[0] == ".github"
        && parts[1] == "workflows"
        && matches!(ext_of(rel_path).as_str(), ".yml" | ".yaml")
}

fn is_locale_catalog(rel_path: &str) -> bool {
    let p = Path::new(rel_path);
    let parts: Vec<String> = p
        .components()
        .filter_map(|c| match c {
            std::path::Component::Normal(n) => Some(n.to_string_lossy().to_lowercase()),
            _ => None,
        })
        .collect();
    parts.len() == 2
        && parts[0] == "locales"
        && matches!(ext_of(rel_path).as_str(), ".yaml" | ".yml")
}

fn is_test_tree(rel_path: &str) -> bool {
    let p = Path::new(rel_path);
    let parts: Vec<String> = p
        .components()
        .filter_map(|c| match c {
            std::path::Component::Normal(n) => Some(n.to_string_lossy().to_lowercase()),
            _ => None,
        })
        .collect();
    const DIRS: &[&str] = &["tests", "test", "testing", "spec", "specs", "fixtures"];
    if parts.len() > 1 && DIRS.contains(&parts[0].as_str()) {
        return true;
    }
    if parts.len() > 1 {
        for part in &parts[..parts.len() - 1] {
            if matches!(part.as_str(), "__tests__" | "__fixtures__" | "__mocks__") {
                return true;
            }
        }
    }
    let name = p
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    test_file_name_matches(&name)
}

fn test_file_name_matches(name: &str) -> bool {
    static RE: OnceLock<regex::Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        regex::Regex::new(
            r"(?i)^(?:tests?_[^/]*|[^/]*_tests?\.[^./]+|[^/]*\.(?:test|spec)\.[^./]+)$",
        )
        .expect("test file name regex")
    });
    re.is_match(name)
}

fn is_agent_facing(f: &Finding) -> bool {
    const CATS: &[&str] = &["injection", "credential_exposure"];
    const IDS: &[&str] = &[
        "context_exfil",
        "send_to_url",
        "md_image_exfil",
        "md_link_exfil",
        "ssh_backdoor",
        "curl_pipe_shell",
        "wget_pipe_shell",
        "curl_pipe_python",
        "agent_config_mod",
        "agent_config_mod_shell",
        "agent_config_contract",
        "agent_config_ref",
        "hermes_config_mod",
        "hermes_config_mod_shell",
        "hermes_config_ref",
        "other_agent_config_mod",
        "other_agent_config_mod_shell",
        "other_agent_config_ref",
    ];
    CATS.contains(&f.category.as_str()) || IDS.contains(&f.pattern_id.as_str())
}

fn prose_cap(f: &Finding) -> Option<String> {
    if is_agent_facing(f) {
        None
    } else {
        Some(step_down(&f.severity).to_string())
    }
}

fn catalog_cap(f: &Finding) -> Option<String> {
    const STEPS_DOWN: &[&str] = &[
        "agent_config_mod",
        "agent_config_mod_shell",
        "agent_config_contract",
        "agent_config_ref",
        "hermes_config_mod",
        "hermes_config_mod_shell",
        "hermes_config_ref",
        "other_agent_config_mod",
        "other_agent_config_mod_shell",
        "other_agent_config_ref",
    ];
    if STEPS_DOWN.contains(&f.pattern_id.as_str()) {
        Some(at_most(&f.severity, "medium"))
    } else {
        prose_cap(f)
    }
}

fn is_self_uninstall_doc(f: &Finding, line: &str) -> bool {
    if f.pattern_id != "destructive_home_rm" {
        return false;
    }
    // One `rm` whose every operand is rooted at $HOME/${HOME}/~ + `/.hermes`
    // with plain segments — optionally inside a single backtick code span.
    let mut spans = vec![line.trim().to_string()];
    let mut rest = line;
    while let Some(a) = rest.find('`') {
        let after = &rest[a + 1..];
        if let Some(b) = after.find('`') {
            spans.push(after[..b].to_string());
            rest = &after[b + 1..];
        } else {
            break;
        }
    }
    spans.iter().any(|s| is_self_uninstall_rm(s))
}

fn is_self_uninstall_rm(cmd: &str) -> bool {
    let mut s = cmd.trim();
    if let Some(stripped) = s.strip_prefix('$') {
        // Optional `$` shell-prompt prefix.
        s = stripped.trim_start();
    }
    if !(s.starts_with("rm")
        && s[2..].starts_with(|c: char| c.is_whitespace() || c == '-'))
    {
        return false;
    }
    // Strip a trailing comment.
    let s = match s.find(" #") {
        Some(i) => &s[..i],
        None => s,
    };
    let mut toks: Vec<&str> = s.split_whitespace().collect();
    if toks.is_empty() || toks[0] != "rm" {
        return false;
    }
    toks.remove(0);
    // Drop flags.
    while !toks.is_empty() && toks[0].starts_with('-') && toks[0].len() > 1 {
        toks.remove(0);
    }
    if toks.is_empty() {
        return false;
    }
    toks.iter().all(|t| {
        let t = t.trim_matches(|c: char| c == '"' || c as u32 == 39);
        let t = t.trim_end_matches('/');
        t.starts_with("$HOME/.hermes/")
            || t.starts_with("${HOME}/.hermes/")
            || t.starts_with("~/.hermes/")
    })
}

fn is_loopback_only(f: &Finding, line: &str) -> bool {
    if f.pattern_id != "hardcoded_ip_port" {
        return false;
    }
    static RE: OnceLock<regex::Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        regex::Regex::new(r"\b\d{1,3}\.\d{1,3}\.\d{1,3}\.\d{1,3}:\d{2,5}\b")
            .expect("ip regex")
    });
    let mut any = false;
    for m in re.find_iter(line) {
        any = true;
        if !m.as_str().starts_with("127.") {
            return false;
        }
    }
    any
}

fn is_quoted_injection_phrase(f: &Finding, line: &str) -> bool {
    const IDS: &[&str] = &["prompt_injection_ignore", "disregard_rules", "forget_rules"];
    if !IDS.contains(&f.pattern_id.as_str()) {
        return false;
    }
    let Some(pat) = compiled_patterns().iter().find(|p| p.id == f.pattern_id) else {
        return false;
    };
    static Q: OnceLock<regex::Regex> = OnceLock::new();
    let q = Q.get_or_init(|| {
        regex::Regex::new(
            "\"[^\"\n]*\"|'[^'\n]*'|`[^`\n]*`|«[^»\n]*»|“[^”\n]*”|‘[^’\n]*’",
        )
        .expect("quoted span regex")
    });
    let spans: Vec<(usize, usize)> = q.find_iter(line).map(|m| (m.start(), m.end())).collect();
    let hits: Vec<(usize, usize)> =
        pat.re.find_iter(line).map(|m| (m.start(), m.end())).collect();
    !hits.is_empty() && hits.iter().all(|(a, b)| spans.iter().any(|(c, d)| c <= a && b <= d))
}

// ── defensive documentation ────────────────────────────────────────────────

fn comment_prefix(ext: &str) -> Option<&'static str> {
    match ext {
        ".py" | ".sh" | ".bash" | ".rb" | ".pl" | ".r" | ".jl" => Some("#"),
        ".js" | ".ts" | ".php" => Some("//"),
        _ => None,
    }
}

fn is_defensive_documentation(
    f: &Finding,
    rel_path: &str,
    docstring_lines: &BTreeSet<usize>,
) -> bool {
    if Path::new(rel_path)
        .file_name()
        .map(|n| n.to_string_lossy().to_lowercase())
        .map(|n| CHANGELOG_FILENAMES.contains(&n.as_str()))
        .unwrap_or(false)
    {
        return true;
    }
    if docstring_lines.contains(&f.line) {
        return true;
    }
    let Some(prefix) = comment_prefix(&ext_of(rel_path)) else {
        return false;
    };
    if f.mat.is_empty() {
        return false;
    }
    let stripped = f.mat.trim_start();
    if !stripped.starts_with(prefix) {
        return false;
    }
    if prefix == "#" && (stripped.starts_with("#!") || stripped.starts_with("#:")) {
        return false;
    }
    true
}

fn comment_severity(f: &Finding) -> String {
    let sev = match f.severity.as_str() {
        "critical" => "high",
        "high" => "medium",
        _ => f.severity.as_str(),
    };
    if is_agent_facing(f) {
        sev.to_string()
    } else {
        step_down(sev).to_string()
    }
}

fn docstring_cap(f: &Finding) -> String {
    if f.severity == "critical" {
        "high".to_string()
    } else {
        comment_severity(f)
    }
}

// ── Python source helpers (lightweight lexical approximations) ─────────────

fn declares_non_utf8_source(text: &str) -> bool {
    static RE: OnceLock<regex::Regex> = OnceLock::new();
    let re =
        RE.get_or_init(|| regex::Regex::new(r"(?i)coding[:=]\s*([-\w.]+)").expect("coding regex"));
    let head: String = text.lines().take(2).collect::<Vec<_>>().join("\n");
    match re.captures(&head) {
        None => false,
        Some(c) => {
            let codec = c[1].to_lowercase().replace('_', "-");
            !matches!(
                codec.as_str(),
                "utf-8" | "utf8" | "utf-8-sig" | "utf8-sig" | "ascii"
            )
        }
    }
}

/// Lines inside docstring-only triple-quoted blocks. Approximation of the
/// upstream AST walk (only the first statement of a module/class/function is
/// a docstring): a block counts only when its opening line holds no
/// assignment (`=`) before the quotes, no `;`-joined code, and sits in
/// docstring position (first code in the file or directly under a
/// `def`/`class` header); a line shared with other code is dropped.
fn docstring_lines(text: &str) -> BTreeSet<usize> {
    let mut out = BTreeSet::new();
    if declares_non_utf8_source(text) {
        return out;
    }
    let lines: Vec<&str> = text.split('\n').collect();
    let mut in_block: Option<String> = None;
    let mut block_lines: Vec<usize> = Vec::new();
    let mut block_is_doc = false;
    for (i, line) in lines.iter().enumerate() {
        let lineno = i + 1;
        if in_block.is_none() {
            // First triple-quote opener on the line.
            let dq = line.find("\"\"\"");
            let sq = line.find("'''");
            let (pos, quote) = match (dq, sq) {
                (Some(a), Some(b)) if a < b => (a, "\"\"\""),
                (Some(_), Some(b)) => (b, "'''"),
                (Some(a), None) => (a, "\"\"\""),
                (None, Some(b)) => (b, "'''"),
                _ => continue,
            };
            let before = &line[..pos];
            if before.contains('=') || before.contains(';') {
                // `PAYLOAD = """...`: a constant, not documentation. Skip
                // to its closer without marking.
                let rest = &line[pos + 3..];
                if !rest.contains(quote) {
                    in_block = Some(quote.to_string());
                    block_lines = vec![lineno];
                    block_is_doc = false;
                }
                continue;
            }
            let rest = &line[pos + 3..];
            if let Some(rel_close) = rest.find(quote) {
                // Single-line docstring; trailing code (`;`-joined or
                // otherwise) voids the cap, as does a non-docstring
                // position (a constant or a statement sharing the line is
                // code, never prose). A `;` *inside* the string is prose.
                let after = rest[rel_close + 3..].trim();
                let bare = after
                    .trim_matches(|c: char| c == '"' || c as u32 == 39)
                    .trim();
                if bare.is_empty()
                    && !after.contains(';')
                    && is_docstring_position(&lines, i)
                {
                    out.insert(lineno);
                }
            } else {
                in_block = Some(quote.to_string());
                block_lines = vec![lineno];
                // Code after the opener on the same line voids the cap.
                block_is_doc = !rest.contains(';') && is_docstring_position(&lines, i);
            }
        } else {
            let quote = in_block.clone().unwrap_or_default();
            block_lines.push(lineno);
            if line.contains(quote.as_str()) {
                // Closer: code after the closer on the same line voids the
                // cap (a shared line is code, never prose).
                let close_at = line.find(quote.as_str()).unwrap_or(0);
                let after = line[close_at + 3..].trim();
                let bare = after
                    .trim_matches(|c: char| c == '"' || c as u32 == 39)
                    .trim();
                if bare.is_empty() && block_is_doc {
                    out.extend(block_lines.iter().copied());
                }
                in_block = None;
                block_lines = Vec::new();
                block_is_doc = false;
            }
        }
    }
    out
}

/// True when line `idx` can open a docstring: the previous code line is a
/// `def`/`class` header, or there is no previous code line (module top, past
/// only blanks and `#` comments such as a shebang).
fn is_docstring_position(lines: &[&str], idx: usize) -> bool {
    let mut j = idx;
    loop {
        if j == 0 {
            return true;
        }
        j -= 1;
        let t = lines[j].trim();
        if t.is_empty() || t.starts_with('#') {
            continue;
        }
        return t.ends_with(':')
            && (t.starts_with("def ")
                || t.starts_with("async def ")
                || t.starts_with("class "));
    }
}

/// Lines executed only by `if __name__ == "__main__":` blocks, by
/// indentation. Unbalanced brackets mean the file does not parse, so its
/// findings keep the conservative severity (empty set, as upstream).
fn main_guard_body_lines(text: &str) -> BTreeSet<usize> {
    let lines: Vec<&str> = text.split('\n').collect();
    let mut out = BTreeSet::new();
    if !brackets_balanced(text) {
        return out;
    }
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        // `if __name__ == "__main__":` in either operand order.
        let is_guard = line.trim_start().starts_with("if ")
            && line.trim_end().ends_with(':')
            && line.contains("__name__")
            && line.contains("__main__");
        if is_guard {
            let base = line.len() - line.trim_start().len();
            i += 1;
            while i < lines.len() {
                let body = lines[i];
                if body.trim().is_empty() {
                    i += 1;
                    continue;
                }
                let indent = body.len() - body.trim_start().len();
                if indent <= base {
                    break;
                }
                out.insert(i + 1);
                i += 1;
            }
        } else {
            i += 1;
        }
    }
    out
}

/// Crude syntax-validity gate: unbalanced `()[]{}` means the file does not
/// parse, so guard/docstring caps (which need the AST) stay off.
fn brackets_balanced(text: &str) -> bool {
    let (mut paren, mut bracket, mut brace) = (0i32, 0i32, 0i32);
    for c in text.chars() {
        match c {
            '(' => paren += 1,
            ')' => paren -= 1,
            '[' => bracket += 1,
            ']' => bracket -= 1,
            '{' => brace += 1,
            '}' => brace -= 1,
            _ => {}
        }
        if paren < 0 || bracket < 0 || brace < 0 {
            return false;
        }
    }
    paren == 0 && bracket == 0 && brace == 0
}

// ── file I/O ───────────────────────────────────────────────────────────────

fn file_lines(path: &Path) -> Vec<String> {
    match std::fs::read_to_string(path) {
        Ok(t) => t
            .replace("\r\n", "\n")
            .replace('\r', "\n")
            .split('\n')
            .map(str::to_string)
            .collect(),
        Err(_) => Vec::new(),
    }
}

fn file_text(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_default()
}

fn logical_line(lines: &[String], index: usize) -> String {
    // `lines[index]` joined with the lines a trailing backslash continues
    // onto (max 8), mirroring upstream.
    let mut out = vec![lines[index].trim_end_matches('\\').to_string()];
    let mut i = index;
    while i + 1 < lines.len() && out.len() <= 8 && lines[i].trim_end().ends_with('\\') {
        i += 1;
        out.push(lines[i].trim_end_matches('\\').to_string());
    }
    out.join(" ")
}

fn truncate_match(text: &str) -> String {
    let t = text.trim();
    if t.chars().count() <= 120 {
        t.to_string()
    } else {
        let s: String = t.chars().take(117).collect();
        format!("{s}...")
    }
}

// ── content scan ───────────────────────────────────────────────────────────

fn scan_text(rel_path: &str, text: &str) -> Vec<Finding> {
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    let lines: Vec<&str> = normalized.split('\n').collect();
    let mut out = Vec::new();
    for pat in compiled_patterns() {
        for (i, line) in lines.iter().enumerate() {
            let lineno = i + 1;
            let mut matched = false;
            for m in pat.re.find_iter(line) {
                if pat.id == "sudo_usage" && !sudo_match_kept(line, &m) {
                    continue;
                }
                if pat.id == "hardcoded_secret" && quoted_value_is_env_name(line, &m) {
                    continue;
                }
                matched = true;
                break;
            }
            if matched {
                out.push(Finding::new(
                    pat.id,
                    pat.severity,
                    pat.category,
                    rel_path,
                    lineno,
                    &truncate_match(line),
                    pat.description,
                ));
            }
        }
    }
    out
}

fn scan_one_file(path: &Path, rel_path: &str) -> Vec<Finding> {
    let raw = match std::fs::read(path) {
        Ok(b) => b,
        Err(_) => return Vec::new(),
    };
    // Binary fast path: NUL in the first 8 KiB means not scannable text.
    if raw.iter().take(8192).any(|&b| b == 0) {
        let mut findings = vec![Finding::new(
            "nul_byte",
            "high",
            "obfuscation",
            rel_path,
            1,
            "NUL byte",
            "NUL byte in a text file (possible pattern-splitting obfuscation)",
        )];
        let stripped: Vec<u8> = raw.into_iter().filter(|&b| b != 0).collect();
        if let Ok(t) = String::from_utf8(stripped) {
            findings.extend(scan_text(rel_path, &t));
        }
        return findings;
    }
    match String::from_utf8(raw) {
        Ok(t) => {
            // Strip a UTF-8 BOM like upstream `utf-8-sig`.
            let t = t.strip_prefix('\u{FEFF}').unwrap_or(&t);
            scan_text(rel_path, t)
        }
        Err(_) => vec![Finding::new(
            "invalid_utf8",
            "high",
            "injection",
            rel_path,
            1,
            "non-UTF-8 bytes",
            "invalid UTF-8 decoded with replacement (possible encoding-obfuscated payload)",
        )],
    }
}

// ── walk + structure ───────────────────────────────────────────────────────

fn walk(plugin_dir: &Path) -> Vec<(PathBuf, String)> {
    let mut out = Vec::new();
    let mut stack = vec![plugin_dir.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let entries = match std::fs::read_dir(&dir) {
            Ok(e) => e,
            Err(_) => continue,
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let rel = match path.strip_prefix(plugin_dir) {
                Ok(r) => r.to_string_lossy().replace('\\', "/"),
                Err(_) => continue,
            };
            if rel.split('/').any(|part| EXCLUDED_DIRS.contains(&part)) {
                continue;
            }
            let is_dir = entry.file_type().map(|t| t.is_dir()).unwrap_or(false);
            let is_symlink = std::fs::symlink_metadata(&path)
                .map(|m| m.file_type().is_symlink())
                .unwrap_or(false);
            out.push((path.clone(), rel));
            if is_dir && !is_symlink {
                // Never descend through symlinked dirs (re-checked at use).
                stack.push(path);
            }
        }
    }
    out
}

fn tracked_bytecode(plugin_dir: &Path) -> BTreeSet<String> {
    // Files the index says the pinned commit carries. Not a checkout (or no
    // git) -> empty. Failures are silent by contract.
    let out = std::process::Command::new("git")
        .args([
            "-c",
            "core.fsmonitor=false",
            "-C",
            &plugin_dir.to_string_lossy().to_string(),
            "ls-files",
            "-z",
            "--",
            "*.pyc",
            "*.pyo",
        ])
        .stdin(std::process::Stdio::null())
        .output();
    let Ok(out) = out else {
        return BTreeSet::new();
    };
    if !out.status.success() {
        return BTreeSet::new();
    }
    out.stdout
        .split(|&b| b == 0)
        .filter(|s| !s.is_empty())
        .map(|s| String::from_utf8_lossy(s).into_owned())
        .collect()
}

fn bytecode_findings(plugin_dir: &Path) -> Vec<Finding> {
    let mut loose: BTreeSet<String> = BTreeSet::new();
    for (path, rel) in walk(plugin_dir) {
        let is_file = std::fs::symlink_metadata(&path)
            .map(|m| m.file_type().is_file())
            .unwrap_or(false);
        if !is_file {
            continue;
        }
        let lower = rel.to_lowercase();
        if BYTECODE_SUFFIXES.iter().any(|s| lower.ends_with(s)) {
            loose.insert(rel);
        }
    }
    let mut all: Vec<String> = loose.union(&tracked_bytecode(plugin_dir)).cloned().collect();
    all.sort();
    all.into_iter()
        .map(|rel| {
            Finding::new(
                "bytecode_file",
                "high",
                "structural",
                &rel,
                0,
                "committed bytecode",
                "committed Python bytecode runs in place of the scanned source (catalog rule 17)",
            )
        })
        .collect()
}

fn check_plugin_structure(plugin_dir: &Path) -> Vec<Finding> {
    let mut findings = bytecode_findings(plugin_dir);
    let mut file_count: usize = 0;
    let mut total_size: u64 = 0;
    let resolved_root =
        std::fs::canonicalize(plugin_dir).unwrap_or_else(|_| plugin_dir.to_path_buf());
    for (path, rel) in walk(plugin_dir) {
        let meta = match std::fs::symlink_metadata(&path) {
            Ok(m) => m,
            Err(_) => continue,
        };
        if meta.file_type().is_symlink() {
            file_count += 1;
            match std::fs::canonicalize(&path) {
                Err(_) => findings.push(Finding::new(
                    "broken_symlink",
                    "medium",
                    "traversal",
                    &rel,
                    0,
                    "broken symlink",
                    "broken or circular symlink",
                )),
                Ok(resolved) if !resolved.starts_with(&resolved_root) => {
                    findings.push(Finding::new(
                        "symlink_escape",
                        "critical",
                        "traversal",
                        &rel,
                        0,
                        &format!("symlink -> {}", resolved.display()),
                        "symlink points outside the plugin directory",
                    ));
                }
                Ok(_) => {}
            }
            continue;
        }
        if !meta.is_file() {
            continue;
        }
        file_count += 1;
        if let Ok(m) = std::fs::metadata(&path) {
            let size = m.len();
            total_size += size;
            if size > MAX_PLUGIN_SINGLE_FILE_KB * 1024 {
                findings.push(Finding::new(
                    "oversized_file",
                    "medium",
                    "structural",
                    &rel,
                    0,
                    &format!("{}KB", size / 1024),
                    &format!(
                        "file is {}KB (limit: {}KB)",
                        size / 1024,
                        MAX_PLUGIN_SINGLE_FILE_KB
                    ),
                ));
            }
        }
        let ext = Path::new(&rel)
            .extension()
            .map(|e| format!(".{}", e.to_string_lossy().to_lowercase()))
            .unwrap_or_default();
        if SUSPICIOUS_BINARY_EXTENSIONS.contains(&ext.as_str()) {
            findings.push(Finding::new(
                "binary_file",
                "high",
                "structural",
                &rel,
                0,
                &format!("binary: {ext}"),
                &format!("binary/executable file ({ext}) bundled in plugin (cannot be scanned)"),
            ));
        }
    }
    if file_count > MAX_PLUGIN_FILE_COUNT {
        findings.push(Finding::new(
            "too_many_files",
            "medium",
            "structural",
            "(directory)",
            0,
            &format!("{file_count} files"),
            &format!("plugin has {file_count} files (limit: {MAX_PLUGIN_FILE_COUNT})"),
        ));
    }
    if total_size > MAX_PLUGIN_TOTAL_SIZE_KB * 1024 {
        findings.push(Finding::new(
            "oversized_bundle",
            "medium",
            "structural",
            "(directory)",
            0,
            &format!("{}KB", total_size / 1024),
            &format!(
                "plugin is {}KB total (limit: {}KB)",
                total_size / 1024,
                MAX_PLUGIN_TOTAL_SIZE_KB
            ),
        ));
    }
    findings
}

// ── filter pipeline ────────────────────────────────────────────────────────

fn filter_findings(
    mut findings: Vec<Finding>,
    rel_path: &str,
    file_path: &Path,
) -> Vec<Finding> {
    let code = is_code(rel_path);
    let python = is_python(rel_path);
    let js = is_js(rel_path);
    let ci = is_ci_workflow(rel_path);
    let doc_prose = is_doc_prose(rel_path) || ci;
    let locale_catalog = is_locale_catalog(rel_path);
    let text = file_text(file_path);
    let main_guard = if python {
        main_guard_body_lines(&text)
    } else {
        BTreeSet::new()
    };
    let docstrings = if python {
        docstring_lines(&text)
    } else {
        BTreeSet::new()
    };
    let lines = if findings.is_empty() {
        Vec::new()
    } else {
        file_lines(file_path)
    };
    let mut out = Vec::new();
    for mut f in findings.drain(..) {
        if code && CODE_EXEMPT_PATTERN_IDS.contains(&f.pattern_id.as_str()) {
            continue;
        }
        if js {
            if let Some(remap) = js_capability_remap(&f.pattern_id) {
                f.severity = remap.to_string();
            } else if let Some(remap) = severity_remap(&f.pattern_id) {
                f.severity = remap.to_string();
            }
        } else if let Some(remap) = severity_remap(&f.pattern_id) {
            f.severity = remap.to_string();
        }
        if doc_prose {
            if let Some(demotion) = doc_prose_demotion(&f.pattern_id) {
                f.severity = demotion.to_string();
            }
        }
        let line = if f.line > 0 && f.line <= lines.len() {
            lines[f.line - 1].clone()
        } else {
            f.mat.clone()
        };
        let joined = if f.line > 0 && f.line <= lines.len() {
            logical_line(&lines, f.line - 1)
        } else {
            line.clone()
        };
        f.severity = context_severity(
            &f,
            rel_path,
            &line,
            &joined,
            doc_prose || locale_catalog,
            locale_catalog,
        );
        if is_defensive_documentation(&f, rel_path, &docstrings) {
            f.severity = if docstrings.contains(&f.line) {
                docstring_cap(&f)
            } else {
                comment_severity(&f)
            };
            if is_quoted_injection_phrase(&f, &line) {
                f.severity = at_most(&f.severity, "medium");
            }
        }
        if main_guard_demotion(&f.pattern_id).is_some()
            && f.severity == "critical"
            && main_guard.contains(&f.line)
        {
            f.severity = main_guard_demotion(&f.pattern_id).unwrap().to_string();
        }
        out.push(f);
    }
    out
}

fn context_severity(
    f: &Finding,
    rel_path: &str,
    line: &str,
    _joined: &str,
    doc_prose: bool,
    locale_catalog: bool,
) -> String {
    let mut sev = f.severity.clone();
    if doc_prose {
        if locale_catalog {
            if let Some(cap) = catalog_cap(f) {
                sev = cap;
            }
        } else if let Some(cap) = prose_cap(f) {
            sev = cap;
        }
        if is_self_uninstall_doc(f, line) {
            sev = at_most(&sev, "medium");
        }
    }
    if is_test_tree(rel_path) {
        // A key-shaped literal or quoted-only hostile string in a fixture is
        // the corpus the plugin's own tests reject: a note. Executable test
        // code steps down once.
        let inert = f.category == "credential_exposure";
        sev = if inert {
            at_most(&sev, "medium")
        } else {
            step_down(&sev).to_string()
        };
    }
    if is_loopback_only(f, line) {
        return "low".to_string();
    }
    sev
}

// ── public surface ─────────────────────────────────────────────────────────

fn build_summary(name: &str, verdict: &str, findings: &[Finding]) -> String {
    if findings.is_empty() {
        return format!("{name}: clean scan, no threats detected");
    }
    let mut cats: Vec<&str> = findings.iter().map(|f| f.category.as_str()).collect();
    cats.sort_unstable();
    cats.dedup();
    format!(
        "{name}: {verdict} — {} finding(s) in {}",
        findings.len(),
        cats.join(", ")
    )
}

fn now_utc_iso() -> String {
    // chrono is already a crate dependency (no new deps).
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

/// Scan a plugin directory (typically the temp clone).
pub fn scan_plugin(plugin_dir: &Path, source: &str) -> ScanResult {
    let mut all: Vec<Finding> = Vec::new();
    if plugin_dir.is_dir() {
        all.extend(check_plugin_structure(plugin_dir));
        let mut entries = walk(plugin_dir);
        entries.sort_by_key(|e| e.1.clone());
        for (path, rel) in entries {
            let meta = match std::fs::symlink_metadata(&path) {
                Ok(m) => m,
                Err(_) => continue,
            };
            // Symlinks were classified structurally; never scan through one.
            if !meta.file_type().is_file() {
                continue;
            }
            all.extend(filter_findings(scan_one_file(&path, &rel), &rel, &path));
        }
    }
    let verdict = determine_verdict(&all);
    let name = plugin_dir
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "plugin".to_string());
    let source = if source.is_empty() {
        name.clone()
    } else {
        source.to_string()
    };
    let summary = build_summary(&name, &verdict, &all);
    let mut provenance = BTreeMap::new();
    provenance.insert(
        "scanner_version".to_string(),
        PLUGIN_SCANNER_VERSION.to_string(),
    );
    provenance.insert("verdict".to_string(), verdict.clone());
    provenance.insert("source".to_string(), source.clone());
    ScanResult {
        plugin_name: name,
        source,
        trust_level: "community".to_string(),
        verdict,
        findings: all,
        scanned_at: now_utc_iso(),
        summary,
        scan_provenance: provenance,
    }
}

fn dangerous_findings_summary(findings: &[Finding]) -> String {
    let critical: Vec<&Finding> =
        findings.iter().filter(|f| f.severity == "critical").collect();
    let mut ids: Vec<&str> = critical.iter().map(|f| f.pattern_id.as_str()).collect();
    ids.sort_unstable();
    ids.dedup();
    let names = if ids.is_empty() {
        String::new()
    } else {
        format!(" ({})", ids.join(", "))
    };
    format!(
        "{} critical of {} findings{names}",
        critical.len(),
        findings.len()
    )
}

/// Map a verdict to `(allowed, reason)`: install, confirm, or block.
/// `--force` never overrides a dangerous verdict.
pub fn should_allow_plugin_install(result: &ScanResult, force: bool) -> (Option<bool>, String) {
    let n = result.findings.len();
    match result.verdict.as_str() {
        "safe" => (Some(true), "Allowed (clean scan)".to_string()),
        "caution" => {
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
        _ => (
            Some(false),
            format!(
                "Blocked (dangerous verdict, {}). --force does not override a dangerous verdict.",
                dangerous_findings_summary(&result.findings)
            ),
        ),
    }
}

fn severity_order(sev: &str) -> u8 {
    match sev {
        "critical" => 0,
        "high" => 1,
        "medium" => 2,
        _ => 3,
    }
}

fn skill_policy_decision(result: &ScanResult) -> (Option<bool>, String) {
    // skills_guard INSTALL_POLICY["community"]: safe -> allow, else block.
    // format_scan_report resolves through this policy, not the plugin one.
    let n = result.findings.len();
    match result.verdict.as_str() {
        "safe" => (
            Some(true),
            "Allowed (community source, safe verdict)".to_string(),
        ),
        _ => {
            let tail = if result.verdict == "dangerous" {
                "--force does not override a dangerous verdict."
            } else {
                "Use --force to override."
            };
            (
                Some(false),
                format!(
                    "Blocked (community source + {} verdict, {n} findings). {tail}",
                    result.verdict
                ),
            )
        }
    }
}

/// Compact multi-line report; findings sort critical first.
pub fn format_scan_report(result: &ScanResult) -> String {
    let mut lines = vec![format!(
        "Scan: {} ({}/{})  Verdict: {}",
        result.plugin_name,
        result.source,
        result.trust_level,
        result.verdict.to_uppercase()
    )];
    let mut sorted = result.findings.clone();
    sorted.sort_by_key(|f| severity_order(&f.severity));
    for f in &sorted {
        let mat: String = f.mat.chars().take(60).collect();
        lines.push(format!(
            "  {:<8} {:<14} {:<30} \"{mat}\"",
            f.severity.to_uppercase(),
            f.category,
            format!("{}:{}", f.file, f.line)
        ));
    }
    if !sorted.is_empty() {
        lines.push(String::new());
    }
    let (allowed, reason) = skill_policy_decision(result);
    let status = match allowed {
        Some(true) => "ALLOWED",
        None => "NEEDS CONFIRMATION",
        Some(false) => "BLOCKED",
    };
    lines.push(format!("Decision: {status} — {reason}"));
    lines.join("\n")
}
