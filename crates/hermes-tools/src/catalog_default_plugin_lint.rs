//! Catalog CI lint for `default: true` plugins that would trigger a PM venv rebuild.
//!
//! PARITY: `scripts/ci/catalog_default_plugin_lint.py` @ `a6d60ed` (whole module, 199 lines).
//!
//! Platform sampling and actionable CI guidance live here in the CI layer while all
//! workspace-membership rules stay in the assessment helpers below (mirroring
//! `pm.plugin_declarations.assess_workspace_membership`).
//!
//! DOCUMENTED DIVERGENCES (seams until their home crates land):
//! - `pm.paths.install_root` / `pm.lock.Lockfile`: the install-root lockfile fallback is a
//!   current-dir ancestor probe for `pm/lock.json`; pass `project_root` explicitly in CI.
//! - `pm.environments.payload_venv` sealed-payload intersection is not implemented; the
//!   source-checkout `uv.lock` closure is used directly (the CI lint path).
//! - TOML parsing is a std-only subset parser (quoted strings, `[section]` headers,
//!   `key = [...]` lists, `{...}` inline tables) sufficient for `pyproject.toml` and
//!   `uv.lock` `[[package]]` blocks. Malformed inputs surface as `Err` (mirroring Python
//!   `ValueError`); unreadable `[tool.uv.sources]` degrades to `None` (fail-closed).
//! - `plugin.yaml` manifest parsing covers `python_runtime`, `pip_dependencies`, and
//!   `python_dependencies`; `plugin.json` covers the same keys as JSON. Full
//!   `hermes_cli.agent_plugins` portable-manifest semantics stay with that crate.
//! - PEP 508 marker evaluation implements `and`/`or`/`not`, parentheses, and
//!   `==`/`!=`/`>=`/`<=`/`>`/`<`/`in`/`not in` with version-aware ordering for
//!   version-like operands. Unparseable markers and unknown names are `Err`;
//!   callers apply upstream's fail-closed / fail-open policy per call site.
//! - PEP 440 ordering implements epoch, numeric release (trailing zeros ignored),
//!   and `dev` < `a`/`alpha` < `b`/`beta` < `c`/`rc`/`pre`/`preview` < final <
//!   `post`/`rev`/`r`; local (`+...`) segments are ignored for ordering.
//!   `===` is exact string equality; `== x.*` / `!= x.*` are prefix matches;
//!   `~=` is the compatible-release operator.
//! - No in-memory lock-closure cache (upstream caches 32 entries); each call
//!   re-reads `uv.lock` (same observable result, no shared mutable state).

use std::collections::{HashMap, HashSet};
use std::cmp::Ordering;
use std::path::{Path, PathBuf};

/// Guidance emitted when a `default: true` plugin would trigger a venv rebuild.
///
/// PARITY: `_DEFAULT_REBUILD_GUIDANCE` verbatim.
pub const DEFAULT_REBUILD_GUIDANCE: &str = "default: true plugins install automatically on first launch and updates; triggering a venv rebuild forces `uv lock`/`uv sync` and a ~1 GB `uv-cache` seed copy on Windows (minutes on first launch). How to avoid triggering a rebuild: (1) drop `[build-system]` / `tool.uv.package = true` if the plugin does not need wheel installation; (2) use dependencies already shipped in Hermes core (e.g. `httpx`, `PyJWT[crypto]`, `cryptography`, `fastapi`, `pydantic`) instead of introducing new third-party packages; or (3) if the dependency is genuinely required for a default plugin, add it to Hermes core's `pyproject.toml` first.";

/// Result of checking whether a `default: true` plugin would trigger a PM venv rebuild.
///
/// PARITY: `DefaultPluginRebuildCheck` (frozen dataclass).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DefaultPluginRebuildCheck {
    pub triggers_rebuild: bool,
    pub reason: String,
    pub unsatisfied_requirements: Vec<String>,
    pub pyproject_installs: bool,
    pub guidance: String,
}

#[derive(Debug, Clone)]
struct PythonDeclaration {
    pyproject: Option<PathBuf>,
    requirements: Vec<String>,
    manifest_python_runtime: Option<String>,
    requires_python: Option<String>,
    pyproject_installs: bool,
}

impl PythonDeclaration {
    fn external(&self) -> bool {
        self.manifest_python_runtime
            .as_deref()
            .unwrap_or("")
            .trim()
            .eq_ignore_ascii_case("external")
    }

    fn applicable_install_requirements(&self) -> Result<Vec<String>, String> {
        let mut out = Vec::new();
        for spec in &self.requirements {
            let req = parse_requirement(spec)?;
            if req.url.is_some() {
                continue;
            }
            if normalize_name(&req.name) == "hermes-agent" {
                continue;
            }
            out.push(spec.clone());
        }
        Ok(out)
    }

    fn installs_packages(&self) -> Result<bool, String> {
        if self.external() {
            return Ok(false);
        }
        Ok(!self.applicable_install_requirements()?.is_empty() || self.pyproject_installs)
    }
}

#[derive(Debug, Clone)]
struct WorkspaceMembershipAssessment {
    needs_member: bool,
    reasons: Vec<String>,
    unsatisfied_requirements: Vec<String>,
    pyproject_installs: bool,
}

#[derive(Debug, Clone)]
struct Requirement {
    name: String,
    extras: Vec<String>,
    specifier: String,
    marker: Option<String>,
    url: Option<String>,
}

// ── names ──────────────────────────────────────────────────────────────────

/// PARITY: `packaging.utils.canonicalize_name` / `_normalize_extra`
/// (`re.sub(r"[-_.]+", "-", name).lower()`).
fn normalize_name(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    let mut dash = false;
    for ch in name.chars() {
        if ch == '-' || ch == '_' || ch == '.' {
            if !dash {
                out.push('-');
                dash = true;
            }
        } else {
            out.push(ch.to_ascii_lowercase());
            dash = false;
        }
    }
    out
}

fn strip_bom(text: &str) -> &str {
    text.strip_prefix('\u{FEFF}').unwrap_or(text)
}

// ── pinned python ──────────────────────────────────────────────────────────

fn read_lock_python_version(lock_path: &Path) -> Option<(String, String)> {
    let text = std::fs::read_to_string(lock_path).ok()?;
    let text = strip_bom(&text);
    let value: serde_json::Value = serde_json::from_str(text).ok()?;
    if !value.is_object() {
        return None;
    }
    let raw = value
        .get("packages")?
        .get("python")?
        .get("version")?
        .as_str()?;
    if raw.trim().is_empty() {
        return None;
    }
    let full = raw.split('+').next().unwrap_or("").trim().to_string();
    if full.is_empty() {
        return None;
    }
    let parts: Vec<&str> = full.split('.').collect();
    if parts.len() < 2 || !parts[0].chars().all(|c| c.is_ascii_digit()) || !parts[1].chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    Some((full.clone(), format!("{}.{}", parts[0], parts[1])))
}

fn ancestor_lockfiles(start: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut dir: Option<PathBuf> = if start.is_file() {
        start.parent().map(|p| p.to_path_buf())
    } else {
        Some(start.to_path_buf())
    };
    for _ in 0..8 {
        let Some(d) = dir else { break };
        out.push(d.join("pm").join("lock.json"));
        dir = d.parent().map(|p| p.to_path_buf());
    }
    out
}

/// PARITY: `_pinned_python_version` — `(python_full_version, python_version)` from
/// `pm/lock.json`, defaulting to `3.14.0`/`3.14`.
pub fn pinned_python_version(project_root: Option<&Path>) -> (String, String) {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(root) = project_root {
        candidates.push(root.join("pm").join("lock.json"));
    }
    if let Ok(cwd) = std::env::current_dir() {
        for p in ancestor_lockfiles(&cwd) {
            if !candidates.contains(&p) {
                candidates.push(p);
            }
        }
    }
    for lock_path in candidates {
        if let Some(v) = read_lock_python_version(&lock_path) {
            return v;
        }
    }
    ("3.14.0".to_string(), "3.14".to_string())
}

/// Representative desktop target envs using Hermes's pinned Python version.
///
/// PARITY: `_default_plugin_check_targets`. Returns `(platform, label, env)` triples.
pub fn default_plugin_check_targets(
    project_root: Option<&Path>,
) -> Vec<(String, String, HashMap<String, String>)> {
    let (full_ver, minor_ver) = pinned_python_version(project_root);
    let mut linux = HashMap::new();
    linux.insert("implementation_name".to_string(), "cpython".to_string());
    linux.insert("implementation_version".to_string(), full_ver.clone());
    linux.insert("os_name".to_string(), "posix".to_string());
    linux.insert("platform_machine".to_string(), "x86_64".to_string());
    linux.insert(
        "platform_python_implementation".to_string(),
        "CPython".to_string(),
    );
    linux.insert("platform_release".to_string(), "6.8.0".to_string());
    linux.insert("platform_system".to_string(), "Linux".to_string());
    linux.insert("platform_version".to_string(), String::new());
    linux.insert("python_full_version".to_string(), full_ver.clone());
    linux.insert("python_version".to_string(), minor_ver.clone());
    linux.insert("sys_platform".to_string(), "linux".to_string());

    let mut macos = HashMap::new();
    macos.insert("implementation_name".to_string(), "cpython".to_string());
    macos.insert("implementation_version".to_string(), full_ver.clone());
    macos.insert("os_name".to_string(), "posix".to_string());
    macos.insert("platform_machine".to_string(), "arm64".to_string());
    macos.insert(
        "platform_python_implementation".to_string(),
        "CPython".to_string(),
    );
    macos.insert("platform_release".to_string(), "24.0.0".to_string());
    macos.insert("platform_system".to_string(), "Darwin".to_string());
    macos.insert("platform_version".to_string(), String::new());
    macos.insert("python_full_version".to_string(), full_ver.clone());
    macos.insert("python_version".to_string(), minor_ver.clone());
    macos.insert("sys_platform".to_string(), "darwin".to_string());

    let mut windows = HashMap::new();
    windows.insert("implementation_name".to_string(), "cpython".to_string());
    windows.insert("implementation_version".to_string(), full_ver.clone());
    windows.insert("os_name".to_string(), "nt".to_string());
    windows.insert("platform_machine".to_string(), "AMD64".to_string());
    windows.insert(
        "platform_python_implementation".to_string(),
        "CPython".to_string(),
    );
    windows.insert("platform_release".to_string(), "11".to_string());
    windows.insert("platform_system".to_string(), "Windows".to_string());
    windows.insert("platform_version".to_string(), "10.0.26100".to_string());
    windows.insert("python_full_version".to_string(), full_ver.clone());
    windows.insert("python_version".to_string(), minor_ver.clone());
    windows.insert("sys_platform".to_string(), "win32".to_string());

    vec![
        ("linux".to_string(), "linux-x64".to_string(), linux),
        ("macos".to_string(), "darwin-arm64".to_string(), macos),
        ("windows".to_string(), "win32-x64".to_string(), windows),
    ]
}

fn default_environment() -> HashMap<String, String> {
    let (full_ver, minor_ver) = pinned_python_version(None);
    let os = std::env::consts::OS;
    let arch = std::env::consts::ARCH;
    let (sys_platform, os_name, platform_system, platform_machine) = match os {
        "windows" => (
            "win32",
            "nt",
            "Windows",
            match arch {
                "x86_64" => "AMD64",
                "aarch64" => "ARM64",
                _ => arch,
            },
        ),
        "macos" => ("darwin", "posix", "Darwin", arch),
        _ => ("linux", "posix", "Linux", arch),
    };
    let mut env = HashMap::new();
    env.insert("implementation_name".to_string(), "cpython".to_string());
    env.insert("implementation_version".to_string(), full_ver.clone());
    env.insert("os_name".to_string(), os_name.to_string());
    env.insert("platform_machine".to_string(), platform_machine.to_string());
    env.insert(
        "platform_python_implementation".to_string(),
        "CPython".to_string(),
    );
    env.insert("platform_release".to_string(), String::new());
    env.insert("platform_system".to_string(), platform_system.to_string());
    env.insert("platform_version".to_string(), String::new());
    env.insert("python_full_version".to_string(), full_ver);
    env.insert("python_version".to_string(), minor_ver);
    env.insert("sys_platform".to_string(), sys_platform.to_string());
    env
}

// ── requirement parsing ────────────────────────────────────────────────────

fn parse_extras_list(inner: &str) -> Vec<String> {
    inner
        .split(',')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

fn parse_requirement(spec: &str) -> Result<Requirement, String> {
    let spec = spec.trim();
    if spec.is_empty() {
        return Err("empty requirement".to_string());
    }
    let (req_part, marker) = match spec.find(';') {
        Some(idx) => {
            let (l, r) = spec.split_at(idx);
            let m = r[1..].trim();
            (l.trim(), if m.is_empty() { None } else { Some(m.to_string()) })
        }
        None => (spec, None),
    };
    if req_part.is_empty() {
        return Err(format!("invalid requirement {spec:?}: missing name"));
    }
    if let Some(at) = req_part.find('@') {
        let (left, right) = req_part.split_at(at);
        let url = right[1..].trim();
        if url.is_empty() {
            return Err(format!("invalid requirement {spec:?}: empty URL"));
        }
        let left = left.trim();
        let (name, extras) = parse_name_extras(left)?;
        return Ok(Requirement {
            name,
            extras,
            specifier: String::new(),
            marker,
            url: Some(url.to_string()),
        });
    }
    let (name, extras, specifier) = parse_name_specifier(req_part)?;
    Ok(Requirement {
        name,
        extras,
        specifier,
        marker,
        url: None,
    })
}

fn parse_name_extras(left: &str) -> Result<(String, Vec<String>), String> {
    let left = left.trim();
    if left.is_empty() {
        return Err("missing package name".to_string());
    }
    match left.find('[') {
        Some(idx) => {
            let name = left[..idx].trim().to_string();
            if name.is_empty() || !valid_name(&name) {
                return Err(format!("invalid package name {name:?}"));
            }
            let rest = &left[idx..];
            let end = rest.find(']').ok_or_else(|| "unterminated extras".to_string())?;
            let extras = parse_extras_list(&rest[1..end]);
            let tail = rest[end + 1..].trim();
            if !tail.is_empty() {
                return Err(format!("unexpected trailing {tail:?} in direct URL requirement"));
            }
            Ok((name, extras))
        }
        None => {
            if !valid_name(left) {
                return Err(format!("invalid package name {left:?}"));
            }
            Ok((left.to_string(), Vec::new()))
        }
    }
}

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.chars().all(|c| {
            c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.'
        })
}

fn parse_name_specifier(req_part: &str) -> Result<(String, Vec<String>, String), String> {
    let s = req_part.trim();
    let mut name_end = s.len();
    for (i, ch) in s.char_indices() {
        if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' || ch == '.' {
            continue;
        }
        name_end = i;
        break;
    }
    if name_end == 0 {
        return Err(format!("invalid requirement {s:?}: missing name"));
    }
    let name = s[..name_end].to_string();
    if !valid_name(&name) {
        return Err(format!("invalid package name {name:?}"));
    }
    let mut rest = s[name_end..].trim();
    let mut extras = Vec::new();
    if rest.starts_with('[') {
        let end = rest.find(']').ok_or_else(|| format!("unterminated extras in {s:?}"))?;
        extras = parse_extras_list(&rest[1..end]);
        rest = rest[end + 1..].trim();
    }
    Ok((name, extras, rest.to_string()))
}

// ── versions ───────────────────────────────────────────────────────────────

fn split_epoch(version: &str) -> (u64, &str) {
    match version.find('!') {
        Some(idx) => {
            let epoch = version[..idx].parse::<u64>().unwrap_or(0);
            (epoch, &version[idx + 1..])
        }
        None => (0, version),
    }
}

fn suffix_rank(suffix: &str) -> (i32, u64) {
    let s = suffix.to_ascii_lowercase();
    let s = s.strip_prefix(|c| c == '.' || c == '-' || c == '_').unwrap_or(&s);
    let (word, num) = split_leading_alpha(s);
    let n = leading_number(num);
    if word.is_empty() {
        return (0, 0);
    }
    if word == "dev" {
        return (-5, n);
    }
    if word == "a" || word == "alpha" {
        return (-4, n);
    }
    if word == "b" || word == "beta" {
        return (-3, n);
    }
    if word == "c" || word == "rc" || word == "pre" || word == "preview" {
        return (-2, n);
    }
    if word == "post" || word == "rev" || word == "r" {
        return (1, n);
    }
    (0, 0)
}

fn split_leading_alpha(s: &str) -> (&str, &str) {
    let mut idx = 0;
    for (i, ch) in s.char_indices() {
        if ch.is_ascii_alphabetic() {
            idx = i + ch.len_utf8();
        } else {
            break;
        }
    }
    s.split_at(idx)
}

fn leading_number(s: &str) -> u64 {
    let s = s.strip_prefix(|c| c == '.' || c == '-' || c == '_').unwrap_or(s);
    let mut num = String::new();
    for ch in s.chars() {
        if ch.is_ascii_digit() {
            num.push(ch);
        } else {
            break;
        }
    }
    num.parse::<u64>().unwrap_or(0)
}

fn parse_release_part(part: &str) -> Option<(u64, i32, u64)> {
    if part.is_empty() {
        return None;
    }
    let mut num = String::new();
    for ch in part.chars() {
        if ch.is_ascii_digit() {
            num.push(ch);
        } else {
            break;
        }
    }
    if num.is_empty() {
        return None;
    }
    let n: u64 = num.parse().ok()?;
    let suffix = &part[num.len()..];
    let (rank, sn) = suffix_rank(suffix);
    Some((n, rank, sn))
}

fn version_key(version: &str) -> Option<(u64, Vec<(u64, i32, u64)>)> {
    let v = version.trim();
    if v.is_empty() {
        return None;
    }
    let no_local = v.split('+').next().unwrap_or("");
    let (epoch, public) = split_epoch(no_local);
    if public.is_empty() {
        return None;
    }
    let mut release = Vec::new();
    for part in public.split('.') {
        match parse_release_part(part) {
            Some(p) => release.push(p),
            None => return None,
        }
    }
    if release.is_empty() {
        return None;
    }
    Some((epoch, release))
}

fn compare_versions(a: &str, b: &str) -> Option<Ordering> {
    let (ea, mut ra) = version_key(a)?;
    let (eb, mut rb) = version_key(b)?;
    match ea.cmp(&eb) {
        Ordering::Equal => {}
        o => return Some(o),
    }
    let len = ra.len().max(rb.len());
    ra.resize(len, (0, 0, 0));
    rb.resize(len, (0, 0, 0));
    Some(ra.cmp(&rb))
}

fn looks_like_version(s: &str) -> bool {
    version_key(s).is_some()
}

fn compare_marker_values(left: &str, right: &str) -> Ordering {
    if looks_like_version(left) && looks_like_version(right) {
        if let Some(o) = compare_versions(left, right) {
            return o;
        }
    }
    left.cmp(right)
}

fn specifier_satisfied(specifier: &str, version: &str) -> Result<bool, String> {
    let specifier = specifier.trim();
    if specifier.is_empty() {
        return Ok(true);
    }
    for clause in specifier.split(',') {
        let clause = clause.trim();
        if clause.is_empty() {
            continue;
        }
        if !clause_satisfied(clause, version)? {
            return Ok(false);
        }
    }
    Ok(true)
}

fn clause_satisfied(clause: &str, version: &str) -> Result<bool, String> {
    for op in ["===", "==", "!=", "~=", ">=", "<=", ">", "<"] {
        if let Some(rest) = clause.strip_prefix(op) {
            let want = rest.trim().trim_matches(|c| c == '\'' || c == '"').trim();
            if want.is_empty() {
                return Err(format!("invalid specifier clause {clause:?}"));
            }
            return Ok(match op {
                "===" => version == want,
                "==" => {
                    if let Some(prefix) = want.strip_suffix(".*") {
                        version_prefix_match(version, prefix)
                    } else {
                        matches_version_eq(version, want)?
                    }
                }
                "!=" => {
                    if let Some(prefix) = want.strip_suffix(".*") {
                        !version_prefix_match(version, prefix)
                    } else {
                        !matches_version_eq(version, want)?
                    }
                }
                ">=" => compare_versions(version, want)
                    .ok_or_else(|| format!("invalid version in {clause:?}"))?
                    != Ordering::Less,
                "<=" => compare_versions(version, want)
                    .ok_or_else(|| format!("invalid version in {clause:?}"))?
                    != Ordering::Greater,
                ">" => compare_versions(version, want)
                    .ok_or_else(|| format!("invalid version in {clause:?}"))?
                    == Ordering::Greater,
                "<" => compare_versions(version, want)
                    .ok_or_else(|| format!("invalid version in {clause:?}"))?
                    == Ordering::Less,
                "~=" => compatible_release(version, want)?,
                _ => return Err(format!("invalid operator in {clause:?}")),
            });
        }
    }
    Err(format!("invalid specifier clause {clause:?}"))
}

fn matches_version_eq(version: &str, want: &str) -> Result<bool, String> {
    match compare_versions(version, want) {
        Some(Ordering::Equal) => Ok(true),
        Some(_) => Ok(false),
        None => Err(format!("invalid version in == {want:?}")),
    }
}

fn version_prefix_match(version: &str, prefix: &str) -> bool {
    let prefix = prefix.trim_end_matches('.');
    if prefix.is_empty() {
        return true;
    }
    let v_parts: Vec<&str> = version.split('.').collect();
    let p_parts: Vec<&str> = prefix.split('.').collect();
    if v_parts.len() < p_parts.len() {
        return false;
    }
    for (v, p) in v_parts.iter().zip(p_parts.iter()) {
        let v_num = v.split(|c: char| !c.is_ascii_digit()).next().unwrap_or("");
        if v_num != *p && *v != *p {
            // Numeric-prefix comparison with trailing-zero tolerance.
            if v_num.parse::<u64>().ok() != p.parse::<u64>().ok() {
                return false;
            }
        }
    }
    true
}

fn compatible_release(version: &str, want: &str) -> Result<bool, String> {
    let want = want.trim();
    if want.is_empty() || want.ends_with(".*") {
        return Err(format!("invalid ~= specifier {want:?}"));
    }
    if compare_versions(version, want)
        .ok_or_else(|| format!("invalid version in ~= {want:?}"))?
        == Ordering::Less
    {
        return Ok(false);
    }
    let parts: Vec<&str> = want.split('.').collect();
    if parts.len() < 2 {
        return Err(format!("invalid ~= specifier {want:?}: need at least two segments"));
    }
    let prefix = parts[..parts.len() - 1].join(".");
    Ok(version_prefix_match(version, &prefix))
}

fn validate_specifier(specifier: &str) -> Result<(), String> {
    // Dry-run against a dummy version to catch malformed clauses; `Ok(false)` for
    // well-formed but non-matching clauses is fine — only `Err` means malformed.
    specifier_satisfied(specifier, "0").map(|_| ())
}

// ── markers ────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq)]
enum Token {
    LParen,
    RParen,
    And,
    Or,
    Not,
    In,
    Op(String),
    Ident(String),
    Str(String),
}

fn tokenize_marker(text: &str) -> Result<Vec<Token>, String> {
    let mut tokens = Vec::new();
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        if c == '(' {
            tokens.push(Token::LParen);
            i += 1;
            continue;
        }
        if c == ')' {
            tokens.push(Token::RParen);
            i += 1;
            continue;
        }
        if c == '\'' || c == '"' {
            let quote = c;
            i += 1;
            let mut lit = String::new();
            let mut closed = false;
            while i < chars.len() {
                if chars[i] == quote {
                    closed = true;
                    i += 1;
                    break;
                }
                lit.push(chars[i]);
                i += 1;
            }
            if !closed {
                return Err(format!("unterminated string in marker {text:?}"));
            }
            tokens.push(Token::Str(lit));
            continue;
        }
        if c == '=' || c == '!' || c == '>' || c == '<' {
            if i + 1 < chars.len() && chars[i + 1] == '=' {
                tokens.push(Token::Op(format!("{c}=")));
                i += 2;
                continue;
            }
            if (c == '>' || c == '<') && !(i + 1 < chars.len() && chars[i + 1] == '=') {
                tokens.push(Token::Op(c.to_string()));
                i += 1;
                continue;
            }
            return Err(format!("invalid operator near {c:?} in marker {text:?}"));
        }
        if c.is_ascii_alphanumeric() || c == '_' || c == '.' || c == '-' {
            let mut word = String::new();
            while i < chars.len()
                && (chars[i].is_ascii_alphanumeric()
                    || chars[i] == '_'
                    || chars[i] == '.'
                    || chars[i] == '-')
            {
                word.push(chars[i]);
                i += 1;
            }
            match word.as_str() {
                "and" => tokens.push(Token::And),
                "or" => tokens.push(Token::Or),
                "not" => tokens.push(Token::Not),
                "in" => tokens.push(Token::In),
                _ => tokens.push(Token::Ident(word)),
            }
            continue;
        }
        return Err(format!("invalid character {c:?} in marker {text:?}"));
    }
    Ok(tokens)
}

struct MarkerParser {
    tokens: Vec<Token>,
    pos: usize,
}

impl MarkerParser {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.pos)
    }

    fn next(&mut self) -> Option<Token> {
        let t = self.tokens.get(self.pos).cloned();
        if t.is_some() {
            self.pos += 1;
        }
        t
    }

    fn parse_or(&mut self, env: &HashMap<String, String>) -> Result<bool, String> {
        let mut acc = self.parse_and(env)?;
        while matches!(self.peek(), Some(Token::Or)) {
            self.next();
            let rhs = self.parse_and(env)?;
            acc = acc || rhs;
        }
        Ok(acc)
    }

    fn parse_and(&mut self, env: &HashMap<String, String>) -> Result<bool, String> {
        let mut acc = self.parse_not(env)?;
        while matches!(self.peek(), Some(Token::And)) {
            self.next();
            let rhs = self.parse_not(env)?;
            acc = acc && rhs;
        }
        Ok(acc)
    }

    fn parse_not(&mut self, env: &HashMap<String, String>) -> Result<bool, String> {
        if matches!(self.peek(), Some(Token::Not)) {
            self.next();
            // `not in` without a left operand is invalid here; `not` binds to the next `not` expr.
            return Ok(!self.parse_not(env)?);
        }
        self.parse_atom(env)
    }

    fn parse_atom(&mut self, env: &HashMap<String, String>) -> Result<bool, String> {
        if matches!(self.peek(), Some(Token::LParen)) {
            self.next();
            let v = self.parse_or(env)?;
            match self.next() {
                Some(Token::RParen) => return Ok(v),
                _ => return Err("unbalanced parentheses in marker".to_string()),
            }
        }
        self.parse_comparison(env)
    }

    fn operand(&mut self, env: &HashMap<String, String>) -> Result<String, String> {
        match self.next() {
            Some(Token::Str(s)) => Ok(s),
            Some(Token::Ident(name)) => env
                .get(&name)
                .cloned()
                .ok_or_else(|| format!("unknown marker variable {name:?}")),
            other => Err(format!("expected operand, found {other:?}")),
        }
    }

    fn parse_comparison(&mut self, env: &HashMap<String, String>) -> Result<bool, String> {
        let left = self.operand(env)?;
        match self.next() {
            Some(Token::Op(op)) => {
                let right = self.operand(env)?;
                eval_comparison(&left, &op, &right)
            }
            Some(Token::In) => {
                let right = self.operand(env)?;
                Ok(right.contains(&left))
            }
            Some(Token::Not) => match self.next() {
                Some(Token::In) => {
                    let right = self.operand(env)?;
                    Ok(!right.contains(&left))
                }
                other => Err(format!("expected `in` after `not`, found {other:?}")),
            },
            other => Err(format!("expected comparison operator, found {other:?}")),
        }
    }
}

fn eval_comparison(left: &str, op: &str, right: &str) -> Result<bool, String> {
    match op {
        "==" => Ok(compare_marker_values(left, right) == Ordering::Equal),
        "!=" => Ok(compare_marker_values(left, right) != Ordering::Equal),
        ">=" => Ok(compare_marker_values(left, right) != Ordering::Less),
        "<=" => Ok(compare_marker_values(left, right) != Ordering::Greater),
        ">" => Ok(compare_marker_values(left, right) == Ordering::Greater),
        "<" => Ok(compare_marker_values(left, right) == Ordering::Less),
        _ => Err(format!("unsupported marker operator {op:?}")),
    }
}

fn eval_marker(marker: &str, env: &HashMap<String, String>) -> Result<bool, String> {
    let tokens = tokenize_marker(marker)?;
    if tokens.is_empty() {
        return Err("empty marker".to_string());
    }
    let mut parser = MarkerParser { tokens, pos: 0 };
    let value = parser.parse_or(env)?;
    if parser.pos != parser.tokens.len() {
        return Err("trailing tokens in marker".to_string());
    }
    Ok(value)
}

fn eval_marker_bool(marker: &str, env: &HashMap<String, String>) -> bool {
    eval_marker(marker, env).unwrap_or(false)
}

// ── subset TOML parsing ────────────────────────────────────────────────────

fn is_section_header(line: &str) -> bool {
    let t = line.trim();
    t.starts_with('[') && t.ends_with(']') && !t.starts_with("[[")
}

fn section_name(line: &str) -> Option<String> {
    let t = line.trim();
    if is_section_header(t) {
        Some(t[1..t.len() - 1].trim().to_string())
    } else {
        None
    }
}

fn find_section<'a>(text: &'a str, section: &str) -> Option<&'a str> {
    let mut start: Option<usize> = None;
    let mut end = text.len();
    let mut offset = 0;
    for line in text.split_inclusive('\n') {
        if let Some(name) = section_name(line) {
            if start.is_some() {
                end = offset;
                break;
            }
            if name == section {
                start = Some(offset + line.len());
            }
        }
        offset += line.len();
    }
    start.map(|s| &text[s..end])
}

fn has_section(text: &str, section: &str) -> bool {
    text.lines().any(|l| section_name(l).as_deref() == Some(section))
}

fn find_key_line_start(section_text: &str, key: &str) -> Option<usize> {
    let mut offset = 0;
    for line in section_text.split_inclusive('\n') {
        let t = line.trim();
        if !t.is_empty() && !t.starts_with('#') && !t.starts_with('[') {
            if let Some(eq) = t.find('=') {
                if t[..eq].trim() == key {
                    return Some(offset);
                }
            }
        }
        offset += line.len();
    }
    None
}

fn extract_bracketed_list(section_text: &str, key: &str) -> Result<Option<Vec<String>>, String> {
    let Some(key_off) = find_key_line_start(section_text, key) else {
        return Ok(None);
    };
    let rest = &section_text[key_off..];
    let eq = rest.find('=').ok_or_else(|| format!("malformed {key:?} assignment"))?;
    let after = &rest[eq + 1..];
    let open = after.find('[').ok_or_else(|| format!("malformed {key:?}: expected list"))?;
    let mut depth = 0;
    let mut in_str: Option<char> = None;
    let mut end: Option<usize> = None;
    for (i, ch) in after.char_indices() {
        if i < open {
            continue;
        }
        if let Some(q) = in_str {
            if ch == q {
                in_str = None;
            }
            continue;
        }
        if ch == '"' || ch == '\'' {
            in_str = Some(ch);
        } else if ch == '[' {
            depth += 1;
        } else if ch == ']' {
            depth -= 1;
            if depth == 0 {
                end = Some(i);
                break;
            }
        }
    }
    let Some(end) = end else {
        return Err(format!("malformed {key:?}: unbalanced list"));
    };
    let inner = &after[open + 1..end];
    Ok(Some(extract_quoted_strings(inner)))
}

fn extract_quoted_strings(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '"' || c == '\'' {
            i += 1;
            let mut s = String::new();
            while i < chars.len() && chars[i] != c {
                if c == '"' && chars[i] == '\\' && i + 1 < chars.len() {
                    i += 1;
                    s.push(chars[i]);
                    i += 1;
                    continue;
                }
                s.push(chars[i]);
                i += 1;
            }
            if i < chars.len() {
                i += 1;
            }
            out.push(s);
        } else {
            i += 1;
        }
    }
    out
}

fn extract_string_value(section_text: &str, key: &str) -> Result<Option<String>, String> {
    let Some(key_off) = find_key_line_start(section_text, key) else {
        return Ok(None);
    };
    let rest = &section_text[key_off..];
    let eq = rest.find('=').ok_or_else(|| format!("malformed {key:?} assignment"))?;
    let after = rest[eq + 1..].trim_start();
    if after.starts_with('"') || after.starts_with('\'') {
        let q = after.chars().next().unwrap();
        let mut s = String::new();
        let mut closed = false;
        let mut chars = after[1..].chars();
        while let Some(ch) = chars.next() {
            if ch == '\\' && q == '"' {
                if let Some(n) = chars.next() {
                    s.push(n);
                    continue;
                }
                break;
            }
            if ch == q {
                closed = true;
                break;
            }
            s.push(ch);
        }
        if !closed {
            return Err(format!("malformed {key:?}: unterminated string"));
        }
        return Ok(Some(s));
    }
    // Bare values (booleans, numbers): read to end of line / comment.
    let line_end = after.find('\n').unwrap_or(after.len());
    let mut val = after[..line_end].trim();
    if let Some(hash) = val.find('#') {
        val = val[..hash].trim();
    }
    if val.is_empty() {
        return Err(format!("malformed {key:?}: empty value"));
    }
    Ok(Some(val.to_string()))
}

fn extract_inline_tables(list_text: &str) -> Vec<String> {
    let mut tables = Vec::new();
    let chars: Vec<char> = list_text.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] != '{' {
            i += 1;
            continue;
        }
        let mut depth = 0;
        let mut in_str: Option<char> = None;
        let start = i;
        let mut end: Option<usize> = None;
        while i < chars.len() {
            let ch = chars[i];
            if let Some(q) = in_str {
                if ch == q {
                    in_str = None;
                }
                i += 1;
                continue;
            }
            if ch == '"' || ch == '\'' {
                in_str = Some(ch);
            } else if ch == '{' {
                depth += 1;
            } else if ch == '}' {
                depth -= 1;
                if depth == 0 {
                    end = Some(i);
                    i += 1;
                    break;
                }
            }
            i += 1;
        }
        if let Some(end) = end {
            let table: String = chars[start..=end].iter().collect();
            tables.push(table);
        } else {
            break;
        }
    }
    tables
}

fn inline_table_string(table: &str, key: &str) -> Option<String> {
    // Finds `key = "..."` / `'...'` inside an inline table (first match).
    let mut search = table;
    loop {
        let pos = search.find(key)?;
        let before = &search[..pos];
        // Require a table/whitespace/comma/brace boundary before the key.
        if let Some(last) = before.chars().rev().find(|c| !c.is_whitespace()) {
            if last != '{' && last != ',' {
                search = &search[pos + key.len()..];
                continue;
            }
        }
        let after = search[pos + key.len()..].trim_start();
        if !after.starts_with('=') {
            search = &search[pos + key.len()..];
            continue;
        }
        let val = after[1..].trim_start();
        if val.starts_with('"') || val.starts_with('\'') {
            let q = val.chars().next().unwrap();
            let mut s = String::new();
            let mut closed = false;
            let mut chars = val[1..].chars();
            while let Some(ch) = chars.next() {
                if ch == q {
                    closed = true;
                    break;
                }
                s.push(ch);
            }
            if closed {
                return Some(s);
            }
            return None;
        }
        // Bare value: read to comma / brace.
        let mut val_end = val.len();
        for (i, ch) in val.char_indices() {
            if ch == ',' || ch == '}' {
                val_end = i;
                break;
            }
        }
        return Some(val[..val_end].trim().to_string());
    }
}

fn inline_table_string_list(table: &str, key: &str) -> Vec<String> {
    let mut search = table;
    loop {
        let Some(pos) = search.find(key) else {
            return Vec::new();
        };
        let before = &search[..pos];
        if let Some(last) = before.chars().rev().find(|c| !c.is_whitespace()) {
            if last != '{' && last != ',' {
                search = &search[pos + key.len()..];
                continue;
            }
        }
        let after = search[pos + key.len()..].trim_start();
        if !after.starts_with('=') {
            search = &search[pos + key.len()..];
            continue;
        }
        let after_eq = after[1..].trim_start();
        if !after_eq.starts_with('[') {
            return Vec::new();
        }
        let mut depth = 0;
        let mut in_str: Option<char> = None;
        let mut end: Option<usize> = None;
        for (i, ch) in after_eq.char_indices() {
            if let Some(q) = in_str {
                if ch == q {
                    in_str = None;
                }
                continue;
            }
            if ch == '"' || ch == '\'' {
                in_str = Some(ch);
            } else if ch == '[' {
                depth += 1;
            } else if ch == ']' {
                depth -= 1;
                if depth == 0 {
                    end = Some(i);
                    break;
                }
            }
        }
        let Some(end) = end else {
            return Vec::new();
        };
        return extract_quoted_strings(&after_eq[1..end]);
    }
}

fn inline_table_raw_value(table: &str, key: &str) -> Option<String> {
    let mut search = table;
    loop {
        let pos = search.find(key)?;
        let before = &search[..pos];
        if let Some(last) = before.chars().rev().find(|c| !c.is_whitespace()) {
            if last != '{' && last != ',' {
                search = &search[pos + key.len()..];
                continue;
            }
        }
        let after = search[pos + key.len()..].trim_start();
        if !after.starts_with('=') {
            search = &search[pos + key.len()..];
            continue;
        }
        let mut val = after[1..].trim_start();
        if val.starts_with('{') {
            let mut depth = 0;
            let mut in_str: Option<char> = None;
            let mut end: Option<usize> = None;
            for (i, ch) in val.char_indices() {
                if let Some(q) = in_str {
                    if ch == q {
                        in_str = None;
                    }
                    continue;
                }
                if ch == '"' || ch == '\'' {
                    in_str = Some(ch);
                } else if ch == '{' {
                    depth += 1;
                } else if ch == '}' {
                    depth -= 1;
                    if depth == 0 {
                        end = Some(i);
                        break;
                    }
                }
            }
            let end = end?;
            val = &val[..=end];
            return Some(val.to_string());
        }
        let mut val_end = val.len();
        for (i, ch) in val.char_indices() {
            if ch == ',' || ch == '}' {
                val_end = i;
                break;
            }
        }
        return Some(val[..val_end].trim().to_string());
    }
}

// ── pyproject ──────────────────────────────────────────────────────────────

#[derive(Debug, Clone)]
struct PyprojectDoc {
    project_name: Option<String>,
    dependencies: Vec<String>,
    has_project_table: bool,
    requires_python: Option<String>,
    optional_dependencies: HashMap<String, Vec<String>>,
    has_build_system: bool,
    uv_package: bool,
    uv_dev_dependencies: bool,
    uv_sources_malformed: bool,
    uv_sources: HashSet<String>,
    groups_nonempty: bool,
}

fn parse_pyproject(text: &str) -> Result<PyprojectDoc, String> {
    let text = strip_bom(text);
    let project = find_section(text, "project");
    let has_project_table = project.is_some();
    let project_text = project.unwrap_or("");
    let project_name = match extract_string_value(project_text, "name")? {
        Some(n) => Some(n),
        None => None,
    };
    let dependencies = match extract_bracketed_list(project_text, "dependencies")? {
        Some(list) => list,
        None => Vec::new(),
    };
    // Validate list items are strings: the extractor only yields quoted strings, but a
    // non-string item (e.g. a number) would silently vanish; detect via bracket scan.
    if let Some(key_off) = find_key_line_start(project_text, "dependencies") {
        let rest = &project_text[key_off..];
        let eq = rest.find('=').unwrap();
        let after = &rest[eq + 1..];
        if let Some(open) = after.find('[') {
            let inner_end = find_matching_bracket(after, open).ok_or_else(|| "malformed project.dependencies".to_string())?;
            let inner = &after[open + 1..inner_end];
            if !inner.trim().is_empty() && extract_quoted_strings(inner).is_empty() && !inner.trim().starts_with('#') {
                // Non-empty list with no quoted strings: could be malformed OR all comments.
                let no_comments: String = inner
                    .lines()
                    .map(|l| match l.find('#') {
                        Some(i) => &l[..i],
                        None => l,
                    })
                    .collect::<Vec<_>>()
                    .join(" ");
                if !no_comments.trim().is_empty() && !no_comments.contains('"') && !no_comments.contains('\'') {
                    return Err("invalid project.dependencies".to_string());
                }
            }
        }
    }
    let requires_python = extract_string_value(project_text, "requires-python")?;
    if let Some(ref rp) = requires_python {
        if rp.trim().is_empty() {
            return Err("invalid project.requires-python".to_string());
        }
    }
    let mut optional_dependencies: HashMap<String, Vec<String>> = HashMap::new();
    if let Some(opt_text) = find_section(text, "project.optional-dependencies") {
        // Robust pass: re-extract every `key = [...]` (handles multi-line lists).
        let mut pos = 0;
        let bytes = opt_text.as_bytes();
        while pos < bytes.len() {
            let remaining = &opt_text[pos..];
            let line_end = remaining.find('\n').map(|i| pos + i).unwrap_or(opt_text.len());
            let line = opt_text[pos..line_end].trim();
            pos = line_end + 1;
            if line.is_empty() || line.starts_with('#') || line.starts_with('[') {
                continue;
            }
            let Some(eq) = line.find('=') else { continue };
            let key = line[..eq].trim().trim_matches(|c| c == '"' || c == '\'');
            if key.is_empty() {
                continue;
            }
            let mut buf = line[eq + 1..].to_string();
            let mut depth = buf.matches('[').count() as i32 - buf.matches(']').count() as i32;
            while depth > 0 && pos < opt_text.len() {
                let nl_end = opt_text[pos..].find('\n').map(|i| pos + i).unwrap_or(opt_text.len());
                buf.push('\n');
                buf.push_str(&opt_text[pos..nl_end]);
                depth = buf.matches('[').count() as i32 - buf.matches(']').count() as i32;
                pos = nl_end + 1;
            }
            if !buf.contains('[') {
                continue;
            }
            let open = buf.find('[').unwrap();
            let Some(close) = find_matching_bracket(&buf, open) else {
                return Err("malformed optional-dependencies".to_string());
            };
            optional_dependencies.insert(normalize_name(key), extract_quoted_strings(&buf[open + 1..close]));
        }
    }
    let has_build_system = has_section(text, "build-system");
    let uv_text = find_section(text, "tool.uv").unwrap_or("");
    let uv_package = match extract_string_value(uv_text, "package")? {
        Some(v) => v.trim().eq_ignore_ascii_case("true"),
        None => false,
    };
    let uv_dev_dependencies = uv_text.lines().any(|l| {
        let t = l.trim();
        if t.starts_with('#') {
            return false;
        }
        if let Some(eq) = t.find('=') {
            if t[..eq].trim() == "dev-dependencies" {
                let v = t[eq + 1..].trim();
                return !(v.is_empty() || v == "[]" || v == "{}" || v.eq_ignore_ascii_case("false"));
            }
        }
        false
    });
    let (uv_sources_malformed, uv_sources) = if let Some(src_text) = find_section(text, "tool.uv.sources") {
        let mut set = HashSet::new();
        for line in src_text.lines() {
            let t = line.trim();
            if t.is_empty() || t.starts_with('#') || t.starts_with('[') {
                continue;
            }
            if let Some(eq) = t.find('=') {
                let key = t[..eq].trim().trim_matches(|c| c == '"' || c == '\'');
                if !key.is_empty() {
                    set.insert(normalize_name(key));
                }
            }
        }
        (false, set)
    } else {
        (false, HashSet::new())
    };
    // Detect explicit-but-empty vs missing via section presence (both map to empty set).
    let groups_nonempty = if let Some(gtext) = find_section(text, "dependency-groups") {
        let mut nonempty = false;
        let mut pos = 0;
        while pos < gtext.len() {
            let remaining = &gtext[pos..];
            let line_end = remaining.find('\n').map(|i| pos + i).unwrap_or(gtext.len());
            let line = gtext[pos..line_end].trim().to_string();
            pos = line_end + 1;
            if line.is_empty() || line.starts_with('#') || line.starts_with('[') {
                continue;
            }
            if let Some(eq) = line.find('=') {
                let mut buf = line[eq + 1..].to_string();
                let mut depth = buf.matches('[').count() as i32 - buf.matches(']').count() as i32
                    + buf.matches('{').count() as i32
                    - buf.matches('}').count() as i32;
                while depth > 0 && pos < gtext.len() {
                    let nl_end = gtext[pos..].find('\n').map(|i| pos + i).unwrap_or(gtext.len());
                    buf.push('\n');
                    buf.push_str(&gtext[pos..nl_end]);
                    depth = buf.matches('[').count() as i32 - buf.matches(']').count() as i32
                        + buf.matches('{').count() as i32
                        - buf.matches('}').count() as i32;
                    pos = nl_end + 1;
                }
                let b = buf.trim();
                if !b.is_empty() && b != "[]" && b != "{}" {
                    nonempty = true;
                    break;
                }
            }
        }
        nonempty
    } else {
        false
    };
    Ok(PyprojectDoc {
        project_name,
        dependencies,
        has_project_table,
        requires_python,
        optional_dependencies,
        has_build_system,
        uv_package,
        uv_dev_dependencies,
        uv_sources_malformed,
        uv_sources,
        groups_nonempty,
    })
}

fn find_matching_bracket(text: &str, open: usize) -> Option<usize> {
    let chars: Vec<char> = text.chars().collect();
    let char_to_byte: Vec<usize> = text.char_indices().map(|(b, _)| b).collect();
    let mut open_idx: Option<usize> = None;
    for (ci, _) in chars.iter().enumerate() {
        if char_to_byte[ci] == open {
            open_idx = Some(ci);
            break;
        }
    }
    let open_idx = open_idx?;
    let opener = chars[open_idx];
    let closer = match opener {
        '[' => ']',
        '{' => '}',
        '(' => ')',
        _ => return None,
    };
    let mut depth = 0;
    let mut in_str: Option<char> = None;
    for (ci, ch) in chars.iter().enumerate() {
        if ci < open_idx {
            continue;
        }
        if let Some(q) = in_str {
            if *ch == q {
                in_str = None;
            }
            continue;
        }
        if *ch == '"' || *ch == '\'' {
            in_str = Some(*ch);
        } else if *ch == opener {
            depth += 1;
        } else if *ch == closer {
            depth -= 1;
            if depth == 0 {
                return Some(char_to_byte[ci]);
            }
        }
    }
    None
}

// ── manifests ──────────────────────────────────────────────────────────────

fn yaml_string_value(text: &str, key: &str) -> Option<String> {
    for line in text.lines() {
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') {
            continue;
        }
        // Top-level `key: value` only (indented lines belong to nested blocks).
        if line.starts_with(' ') || line.starts_with('\t') {
            continue;
        }
        if let Some(colon) = t.find(':') {
            if t[..colon].trim() == key {
                let mut v = t[colon + 1..].trim().to_string();
                // Strip trailing comments (naive: ` #`), then surrounding quotes.
                if let Some(hash) = v.find(" #") {
                    v = v[..hash].trim().to_string();
                }
                v = v.trim_matches(|c| c == '"' || c == '\'').to_string();
                return Some(v);
            }
        }
    }
    None
}

fn yaml_string_list(text: &str, key: &str) -> Result<Option<Vec<String>>, String> {
    // Inline `key: ["a", "b"]` or `key: []`.
    for line in text.lines() {
        if line.starts_with(' ') || line.starts_with('\t') {
            continue;
        }
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') {
            continue;
        }
        if let Some(colon) = t.find(':') {
            if t[..colon].trim() == key {
                let v = t[colon + 1..].trim();
                if v.starts_with('[') {
                    let open = v.find('[').unwrap();
                    let Some(close) = find_matching_bracket(v, open) else {
                        return Err(format!("invalid {key}"));
                    };
                    return Ok(Some(extract_quoted_strings(&v[open + 1..close])));
                }
                if v.is_empty() || v.starts_with('#') {
                    // Block list on following indented `- ...` lines.
                    let mut items = Vec::new();
                    let mut in_block = false;
                    for l2 in text.lines().skip_while(|l| *l != line).skip(1) {
                        if l2.starts_with(' ') || l2.starts_with('\t') {
                            let tt = l2.trim();
                            if tt.starts_with("- ") || tt == "-" {
                                in_block = true;
                                let item = tt[1..].trim().trim_matches(|c| c == '"' || c == '\'').to_string();
                                // Nested maps under a list item are out of scope; take scalars.
                                if !item.is_empty() {
                                    // Reject non-string items (numbers/bools are still strings here;
                                    // upstream requires strings — a mapping item contains ':').
                                    items.push(item);
                                }
                                continue;
                            }
                            if tt.is_empty() || tt.starts_with('#') {
                                continue;
                            }
                            break;
                        }
                        break;
                    }
                    let _ = in_block;
                    return Ok(Some(items));
                }
                return Err(format!("invalid {key}"));
            }
        }
    }
    Ok(None)
}

fn native_manifest_file(plugin_dir: &Path) -> Option<PathBuf> {
    for name in ["plugin.yaml", "plugin.yml"] {
        let p = plugin_dir.join(name);
        match std::fs::metadata(&p) {
            Ok(m) if m.is_file() => return Some(p),
            Ok(_) => continue,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(_) => continue,
        }
    }
    None
}

fn read_python_declaration(plugin_dir: &Path) -> Result<PythonDeclaration, String> {
    let native = native_manifest_file(plugin_dir);
    let mut manifest_runtime: Option<String> = None;
    let mut manifest_specs: Vec<String> = Vec::new();
    if let Some(ref path) = native {
        let text = std::fs::read_to_string(path)
            .map_err(|e| format!("Could not read plugin manifest {}: {e}", path.display()))?;
        let text = strip_bom(&text).to_string();
        if !text.trim().is_empty() && !text.contains(':') {
            return Err(format!("Plugin manifest must be a mapping: {}", path.display()));
        }
        manifest_runtime = yaml_string_value(&text, "python_runtime");
        for key in ["pip_dependencies", "python_dependencies"] {
            match yaml_string_list(&text, key)? {
                Some(list) => manifest_specs.extend(list),
                None => {}
            }
        }
    } else {
        let portable = plugin_dir.join("plugin.json");
        if std::fs::metadata(&portable).is_ok() {
            let text = std::fs::read_to_string(&portable)
                .map_err(|e| format!("Could not read plugin manifest {}: {e}", portable.display()))?;
            let value: serde_json::Value = serde_json::from_str(strip_bom(&text))
                .map_err(|e| format!("Could not read plugin manifest {}: {e}", portable.display()))?;
            let obj = value
                .as_object()
                .ok_or_else(|| format!("Plugin manifest must be a mapping: {}", portable.display()))?;
            if let Some(rt) = obj.get("python_runtime").and_then(|v| v.as_str()) {
                manifest_runtime = Some(rt.to_string());
            }
            for key in ["pip_dependencies", "python_dependencies"] {
                if let Some(arr) = obj.get(key) {
                    if arr.is_null() {
                        continue;
                    }
                    let list = arr.as_array().ok_or_else(|| format!("invalid {key}: {}", portable.display()))?;
                    for item in list {
                        let s = item.as_str().ok_or_else(|| format!("invalid {key}: {}", portable.display()))?;
                        manifest_specs.push(s.to_string());
                    }
                }
            }
        }
    }

    let project = plugin_dir.join("pyproject.toml");
    let text = match std::fs::read_to_string(&project) {
        Ok(t) => Some(strip_bom(&t).to_string()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(format!("Could not read {}: {e}", project.display())),
    };
    if let Some(ref text) = text {
        if !text.contains("GENERATED by pm") {
            let doc = parse_pyproject(text).map_err(|e| format!("{e}: {}", project.display()))?;
            if doc.has_project_table {
                for spec in &doc.dependencies {
                    let _ = parse_requirement(spec).map_err(|e| format!("invalid project.dependencies: {e}: {}", project.display()))?;
                    validate_specifier(
                        &parse_requirement(spec)
                            .map(|r| r.specifier)
                            .unwrap_or_default(),
                    )
                    .map_err(|e| format!("invalid project.dependencies: {e}: {}", project.display()))?;
                }
                if let Some(ref rp) = doc.requires_python {
                    if rp.trim().is_empty() {
                        return Err(format!("invalid project.requires-python: {}", project.display()));
                    }
                }
                let installs = doc.has_build_system
                    || doc.uv_package
                    || doc.optional_dependencies.values().any(|v| !v.is_empty())
                    || doc.groups_nonempty
                    || doc.uv_dev_dependencies;
                // Validate optional-dependency specs eagerly (mirrors `__post_init__`).
                for spec in doc.optional_dependencies.values().flatten() {
                    let _ = parse_requirement(spec).map_err(|e| format!("invalid project.dependencies: {e}: {}", project.display()))?;
                }
                return Ok(PythonDeclaration {
                    pyproject: Some(project),
                    requirements: doc.dependencies,
                    manifest_python_runtime: manifest_runtime,
                    requires_python: doc.requires_python,
                    pyproject_installs: installs,
                });
            }
        }
    }
    // Legacy manifest path (no `[project]` table).
    let mut seen = HashSet::new();
    let mut specs = Vec::new();
    for s in manifest_specs {
        if seen.insert(s.clone()) {
            // Validate eagerly like `__post_init__`.
            let _ = parse_requirement(&s).map_err(|e| {
                format!(
                    "invalid manifest dependencies: {e}: {}",
                    native.as_ref().map(|p| p.display().to_string()).unwrap_or_default()
                )
            })?;
            specs.push(s);
        }
    }
    Ok(PythonDeclaration {
        pyproject: if text.is_some() { Some(project) } else { None },
        requirements: specs,
        manifest_python_runtime: manifest_runtime,
        requires_python: None,
        pyproject_installs: false,
    })
}

// ── uv.lock closure ────────────────────────────────────────────────────────

#[derive(Debug, Clone)]
struct UvEdge {
    name: String,
    version: Option<String>,
    marker: Option<String>,
    extra: Vec<String>,
    source: Option<String>,
}

#[derive(Debug, Clone)]
struct UvPackage {
    name: String,
    version: Option<String>,
    is_root: bool,
    source: Option<String>,
    resolution_markers: Vec<String>,
    dependencies: Vec<UvEdge>,
    optional_dependencies: HashMap<String, Vec<UvEdge>>,
}

#[derive(Debug, Clone)]
struct CoreBaseClosure {
    versions: HashMap<String, HashSet<String>>,
    extras: HashSet<(String, String)>,
    extra_targets: HashMap<(String, String), HashSet<String>>,
}

fn parse_uv_edge(table: &str) -> Option<UvEdge> {
    let name = inline_table_string(table, "name")?;
    if name.trim().is_empty() {
        return None;
    }
    let version = inline_table_string(table, "version");
    let marker = inline_table_string(table, "marker");
    let extra = inline_table_string_list(table, "extra");
    let source = inline_table_raw_value(table, "source");
    Some(UvEdge {
        name,
        version,
        marker,
        extra,
        source,
    })
}

fn parse_uv_lock(text: &str) -> Result<(Vec<String>, Vec<UvPackage>), String> {
    let text = strip_bom(text);
    let first_pkg = text.find("[[package]]");
    let top = match first_pkg {
        Some(idx) => &text[..idx],
        None => text,
    };
    let mut supported_markers = Vec::new();
    if let Some(sec_start) = top.find("supported-markers") {
        let rest = &top[sec_start..];
        if let Some(eq) = rest.find('=') {
            let after = &rest[eq + 1..];
            if let Some(open) = after.find('[') {
                let Some(close) = find_matching_bracket(after, open) else {
                    return Err("malformed supported-markers".to_string());
                };
                supported_markers = extract_quoted_strings(&after[open + 1..close]);
            }
        }
    }
    let mut packages = Vec::new();
    let blocks: Vec<&str> = match first_pkg {
        Some(idx) => text[idx..].split("[[package]]").skip(1).collect(),
        None => Vec::new(),
    };
    for block in blocks {
        // Split off `[package.*]` subsections; the head holds name/version/source/markers/deps.
        let head_end = block.find("[package.").unwrap_or(block.len());
        let head = &block[..head_end];
        let name = match inline_head_string(head, "name") {
            Some(n) => n,
            None => continue,
        };
        let version = inline_head_string(head, "version");
        let source = inline_head_source(head);
        let is_root = matches!(source.as_deref(), Some(s) if {
            let n = normalize_source(s);
            n.contains("editable") || n.contains("virtual") || n.contains("directory")
        });
        let resolution_markers = extract_head_list(head, "resolution-markers");
        let dependencies = extract_head_edges(head, "dependencies");
        let mut optional_dependencies: HashMap<String, Vec<UvEdge>> = HashMap::new();
        if let Some(opt_pos) = block.find("[package.optional-dependencies]") {
            let opt_text = &block[opt_pos..];
            // Cut at the next `[package....]` subsection that is not optional-dependencies.
            let mut opt_end = opt_text.len();
            for m in opt_text.match_indices("[package.") {
                if m.0 != 0 {
                    // Ensure this is a new subsection header line.
                    opt_end = m.0;
                    break;
                }
            }
            let opt_text = &opt_text[..opt_end];
            let mut pos = 0;
            while pos < opt_text.len() {
                let remaining = &opt_text[pos..];
                let line_end = remaining.find('\n').map(|i| pos + i).unwrap_or(opt_text.len());
                let line = opt_text[pos..line_end].trim().to_string();
                pos = line_end + 1;
                if line.is_empty() || line.starts_with('#') || line.starts_with('[') {
                    continue;
                }
                let Some(eq) = line.find('=') else { continue };
                let key = line[..eq].trim().trim_matches(|c| c == '"' || c == '\'').to_string();
                if key.is_empty() {
                    continue;
                }
                let mut buf = line[eq + 1..].to_string();
                let mut depth = buf.matches('[').count() as i32 - buf.matches(']').count() as i32;
                while depth > 0 && pos < opt_text.len() {
                    let nl_end = opt_text[pos..].find('\n').map(|i| pos + i).unwrap_or(opt_text.len());
                    buf.push('\n');
                    buf.push_str(&opt_text[pos..nl_end]);
                    depth = buf.matches('[').count() as i32 - buf.matches(']').count() as i32;
                    pos = nl_end + 1;
                }
                let Some(open) = buf.find('[') else { continue };
                let Some(close) = find_matching_bracket(&buf, open) else {
                    return Err("malformed optional-dependencies".to_string());
                };
                let inner = &buf[open + 1..close];
                let edges: Vec<UvEdge> = extract_inline_tables(inner).into_iter().filter_map(|t| parse_uv_edge(&t)).collect();
                optional_dependencies.insert(normalize_name(&key), edges);
            }
        }
        packages.push(UvPackage {
            name,
            version,
            is_root,
            source,
            resolution_markers,
            dependencies,
            optional_dependencies,
        });
    }
    Ok((supported_markers, packages))
}

fn inline_head_string(head: &str, key: &str) -> Option<String> {
    for line in head.lines() {
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') || t.starts_with('[') {
            continue;
        }
        if let Some(eq) = t.find('=') {
            if t[..eq].trim() == key {
                let v = t[eq + 1..].trim();
                if v.starts_with('"') || v.starts_with('\'') {
                    let q = v.chars().next().unwrap();
                    let mut s = String::new();
                    let mut closed = false;
                    for ch in v[1..].chars() {
                        if ch == q {
                            closed = true;
                            break;
                        }
                        s.push(ch);
                    }
                    if closed {
                        return Some(s);
                    }
                    return None;
                }
            }
        }
    }
    None
}

fn extract_head_list(head: &str, key: &str) -> Vec<String> {
    for line in head.lines() {
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') {
            continue;
        }
        if let Some(eq) = t.find('=') {
            if t[..eq].trim() == key {
                let mut buf = t[eq + 1..].to_string();
                // Multi-line lists: keep consuming lines until brackets balance.
                if buf.contains('[') {
                    let mut depth = buf.matches('[').count() as i32 - buf.matches(']').count() as i32;
                    // Collect following lines from head (best-effort single pass).
                    if depth > 0 {
                        let lines: Vec<&str> = head.lines().collect();
                        let mut idx = lines.iter().position(|l| l.trim() == t).unwrap_or(0) + 1;
                        while depth > 0 && idx < lines.len() {
                            buf.push('\n');
                            buf.push_str(lines[idx]);
                            depth = buf.matches('[').count() as i32 - buf.matches(']').count() as i32;
                            idx += 1;
                        }
                    }
                    if let Some(open) = buf.find('[') {
                        if let Some(close) = find_matching_bracket(&buf, open) {
                            return extract_quoted_strings(&buf[open + 1..close]);
                        }
                    }
                }
                return Vec::new();
            }
        }
    }
    Vec::new()
}

fn inline_head_source(head: &str) -> Option<String> {
    for line in head.lines() {
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') || t.starts_with('[') {
            continue;
        }
        if let Some(eq) = t.find('=') {
            if t[..eq].trim() == "source" {
                let mut v = t[eq + 1..].trim();
                if let Some(hash) = v.find('#') {
                    v = v[..hash].trim();
                }
                if !v.is_empty() {
                    return Some(normalize_source(v));
                }
            }
        }
    }
    None
}

fn extract_head_edges(head: &str, key: &str) -> Vec<UvEdge> {
    // Locate `key = [` in head (dependencies are top-level, before subsections).
    let mut key_line_idx: Option<usize> = None;
    let lines: Vec<&str> = head.lines().collect();
    for (i, line) in lines.iter().enumerate() {
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') {
            continue;
        }
        if let Some(eq) = t.find('=') {
            if t[..eq].trim() == key {
                key_line_idx = Some(i);
                break;
            }
        }
    }
    let Some(idx) = key_line_idx else {
        return Vec::new();
    };
    let mut buf = lines[idx].to_string();
    // Find `=` then `[`.
    let eq = buf.find('=').unwrap();
    if !buf[eq + 1..].contains('[') {
        return Vec::new();
    }
    let mut depth = buf.matches('[').count() as i32 - buf.matches(']').count() as i32;
    let mut j = idx + 1;
    while depth > 0 && j < lines.len() {
        buf.push('\n');
        buf.push_str(lines[j]);
        depth = buf.matches('[').count() as i32 - buf.matches(']').count() as i32;
        j += 1;
    }
    let after_eq = &buf[buf.find('=').unwrap() + 1..];
    let Some(open) = after_eq.find('[') else {
        return Vec::new();
    };
    let Some(close) = find_matching_bracket(after_eq, open) else {
        return Vec::new();
    };
    let inner = &after_eq[open + 1..close];
    extract_inline_tables(inner)
        .into_iter()
        .filter_map(|t| parse_uv_edge(&t))
        .collect()
}

fn is_generation_workspace(path: &Path) -> bool {
    if path.file_name().map(|n| n == "workspace").unwrap_or(false) {
        if let Some(parent) = path.parent() {
            if let Some(grand) = parent.parent() {
                if grand.file_name().map(|n| n == "environments").unwrap_or(false) {
                    return true;
                }
            }
        }
    }
    false
}

fn canonical_core_root(project_root: Option<&Path>) -> Option<PathBuf> {
    let base: PathBuf = match project_root {
        Some(p) => p.to_path_buf(),
        None => std::env::current_dir().ok()?,
    };
    let resolved = std::fs::canonicalize(&base).unwrap_or(base);
    if !is_generation_workspace(&resolved) {
        return Some(resolved);
    }
    // Generation workspace: recover the recorded core owner.
    let state = resolved.parent()?.parent()?.parent()?.to_path_buf();
    let recorded = std::fs::read_to_string(state.join("inputs").join(".project-root")).ok()?;
    let owner = PathBuf::from(recorded.trim());
    let owner_resolved = std::fs::canonicalize(&owner).unwrap_or(owner);
    if is_generation_workspace(&owner_resolved) {
        return None;
    }
    if !owner_resolved.join("uv.lock").is_file() {
        // Fall back to the install probe when the recorded owner is unusable.
        if project_root.is_some() {
            if let Ok(cwd) = std::env::current_dir() {
                let probe = std::fs::canonicalize(&cwd).unwrap_or(cwd);
                if !is_generation_workspace(&probe) && probe.join("uv.lock").is_file() {
                    return Some(probe);
                }
            }
        }
        return None;
    }
    Some(owner_resolved)
}

fn select_lock_root(packages: &[UvPackage], project_root: &Path) -> Option<usize> {
    let mut roots: Vec<usize> = packages
        .iter()
        .enumerate()
        .filter(|(_, p)| p.is_root)
        .map(|(i, _)| i)
        .collect();
    if roots.len() > 1 {
        if let Ok(text) = std::fs::read_to_string(project_root.join("pyproject.toml")) {
            if let Ok(doc) = parse_pyproject(strip_bom(&text)) {
                if let Some(name) = doc.project_name {
                    let want = normalize_name(&name);
                    roots.retain(|i| normalize_name(&packages[*i].name) == want);
                }
            }
        }
    }
    if roots.len() == 1 {
        Some(roots[0])
    } else {
        None
    }
}

fn index_lock_packages(
    packages: &[UvPackage],
    env: &HashMap<String, String>,
) -> HashMap<String, Vec<usize>> {
    let mut by_name: HashMap<String, Vec<usize>> = HashMap::new();
    for (i, pkg) in packages.iter().enumerate() {
        if pkg.name.trim().is_empty() {
            continue;
        }
        if !pkg.resolution_markers.is_empty()
            && !pkg
                .resolution_markers
                .iter()
                .any(|m| eval_marker_bool(m, env))
        {
            continue;
        }
        by_name.entry(normalize_name(&pkg.name)).or_default().push(i);
    }
    by_name
}

fn match_lock_edge(
    edge: &UvEdge,
    by_name: &HashMap<String, Vec<usize>>,
    packages: &[UvPackage],
    env: &HashMap<String, String>,
) -> (Vec<usize>, Vec<String>) {
    if let Some(ref marker) = edge.marker {
        if !eval_marker_bool(marker, env) {
            return (Vec::new(), Vec::new());
        }
    }
    let canon = normalize_name(&edge.name);
    let mut matched = Vec::new();
    if let Some(candidates) = by_name.get(&canon) {
        for idx in candidates {
            let pkg = &packages[*idx];
            if let Some(ref want_ver) = edge.version {
                if pkg.version.as_deref() != Some(want_ver.as_str()) {
                    continue;
                }
            }
            if let Some(ref want_src) = edge.source {
                match pkg.source.as_deref() {
                    Some(have) if normalize_source(have) == normalize_source(want_src) => {}
                    _ => continue,
                }
            }
            matched.push(*idx);
        }
    }
    let extras = edge.extra.iter().map(|e| normalize_name(e)).collect();
    (matched, extras)
}

// Source text is not retained per package (only the root flag); re-derive a
// comparable token from the parsed edge when present. Real `uv.lock` registry
// sources compare by table equality; without retaining full tables, an edge
// Sources compare by whitespace-normalized table equality (mirrors upstream's
// dict equality for the common `{ registry = ... }` / `{ editable = ... }` shapes).
fn normalize_source(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn read_core_base_closure(
    project_root: Option<&Path>,
    target_env: Option<&HashMap<String, String>>,
    root_extras: &[String],
) -> Option<CoreBaseClosure> {
    let root = canonical_core_root(project_root)?;
    let lock_path = root.join("uv.lock");
    let meta = std::fs::metadata(&lock_path).ok()?;
    if !meta.is_file() {
        return None;
    }
    let env = match target_env {
        Some(e) => e.clone(),
        None => default_environment(),
    };
    let text = std::fs::read_to_string(&lock_path).ok()?;
    parse_core_base_closure(&text, &root, &env, root_extras)
}

fn parse_core_base_closure(
    text: &str,
    project_root: &Path,
    env: &HashMap<String, String>,
    root_extras: &[String],
) -> Option<CoreBaseClosure> {
    let (supported, packages) = parse_uv_lock(text).ok()?;
    if !supported.is_empty() && !supported.iter().any(|m| eval_marker_bool(m, env)) {
        return None;
    }
    let root_idx = select_lock_root(&packages, project_root)?;
    let by_name = index_lock_packages(&packages, env);
    let mut versions: HashMap<String, HashSet<String>> = HashMap::new();
    let mut extras: HashSet<(String, String)> = HashSet::new();
    let mut extra_targets: HashMap<(String, String), HashSet<String>> = HashMap::new();
    let mut visited_nodes: HashSet<usize> = HashSet::new();
    let mut visited_extras: HashSet<(usize, String)> = HashSet::new();
    let mut queue: Vec<(usize, Vec<String>)> = Vec::new();
    for edge in &packages[root_idx].dependencies {
        let (matched, req_extras) = match_lock_edge(edge, &by_name, &packages, env);
        for node in matched {
            queue.push((node, req_extras.clone()));
        }
    }
    if !root_extras.is_empty() {
        queue.push((
            root_idx,
            root_extras.iter().map(|e| normalize_name(e)).collect(),
        ));
    }
    while let Some((node, req_extras)) = queue.pop() {
        let pkg = &packages[node];
        let canon = normalize_name(&pkg.name);
        if let Some(ref ver) = pkg.version {
            if version_key(ver).is_some() {
                versions.entry(canon.clone()).or_default().insert(ver.clone());
            }
        }
        if !visited_nodes.contains(&node) {
            visited_nodes.insert(node);
            for edge in &pkg.dependencies {
                let (matched, next_extras) = match_lock_edge(edge, &by_name, &packages, env);
                for m in matched {
                    queue.push((m, next_extras.clone()));
                }
            }
        }
        if !pkg.optional_dependencies.is_empty() {
            let mut opt_map: HashMap<String, &Vec<UvEdge>> = HashMap::new();
            for (k, v) in &pkg.optional_dependencies {
                opt_map.insert(normalize_name(k), v);
            }
            for extra in req_extras {
                extras.insert((canon.clone(), extra.clone()));
                if !visited_extras.contains(&(node, extra.clone())) {
                    visited_extras.insert((node, extra.clone()));
                    if let Some(edges) = opt_map.get(&extra) {
                        let targets = extra_targets
                            .entry((canon.clone(), extra.clone()))
                            .or_default();
                        for edge in edges.iter() {
                            let (matched, next_extras) =
                                match_lock_edge(edge, &by_name, &packages, env);
                            for m in matched {
                                targets.insert(normalize_name(&packages[m].name));
                                queue.push((m, next_extras.clone()));
                            }
                        }
                    }
                }
            }
        } else {
            for extra in req_extras {
                extras.insert((canon.clone(), extra.clone()));
            }
        }
    }
    Some(CoreBaseClosure {
        versions: versions
            .into_iter()
            .map(|(k, v)| (k, v.into_iter().collect()))
            .collect(),
        extras,
        extra_targets: extra_targets
            .into_iter()
            .map(|(k, v)| (k, v.into_iter().collect()))
            .collect(),
    })
}

fn read_site_packages_distributions(site_dir: &Path) -> Option<HashMap<String, HashSet<String>>> {
    let rd = std::fs::read_dir(site_dir).ok()?;
    if !site_dir.is_dir() {
        return None;
    }
    let mut found: HashMap<String, HashSet<String>> = HashMap::new();
    for entry in rd.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.ends_with(".dist-info") {
            continue;
        }
        let meta = entry.path().join("METADATA");
        let text = match std::fs::read_to_string(&meta) {
            Ok(t) => t,
            Err(_) => continue,
        };
        let mut dist_name: Option<String> = None;
        let mut dist_version: Option<String> = None;
        for line in text.lines() {
            if line.starts_with("Name:") && dist_name.is_none() {
                dist_name = Some(line["Name:".len()..].trim().to_string());
            } else if line.starts_with("Version:") && dist_version.is_none() {
                dist_version = Some(line["Version:".len()..].trim().to_string());
            }
            if dist_name.is_some() && dist_version.is_some() {
                break;
            }
            if line.is_empty() {
                break;
            }
        }
        let (Some(n), Some(v)) = (dist_name, dist_version) else {
            continue;
        };
        if n.trim().is_empty() || v.trim().is_empty() || version_key(&v).is_none() {
            continue;
        }
        found
            .entry(normalize_name(&n))
            .or_default()
            .insert(v);
    }
    Some(found)
}

fn intersect_closure_with_site(
    lock_closure: &CoreBaseClosure,
    site_dists: &HashMap<String, HashSet<String>>,
) -> CoreBaseClosure {
    let mut versions: HashMap<String, HashSet<String>> = HashMap::new();
    for (name, lock_vers) in &lock_closure.versions {
        if let Some(site_vers) = site_dists.get(name) {
            let mut matched = HashSet::new();
            for lv in lock_vers {
                for sv in site_vers {
                    if compare_versions(lv, sv) == Some(Ordering::Equal) {
                        matched.insert(lv.clone());
                        break;
                    }
                }
            }
            if !matched.is_empty() {
                versions.insert(name.clone(), matched);
            }
        }
    }
    let extras = lock_closure
        .extras
        .iter()
        .filter(|(name, extra)| {
            versions.contains_key(name)
                && lock_closure
                    .extra_targets
                    .get(&(name.clone(), extra.clone()))
                    .map(|deps| deps.iter().all(|d| versions.contains_key(d)))
                    .unwrap_or(true)
        })
        .cloned()
        .collect();
    CoreBaseClosure {
        versions,
        extras,
        extra_targets: lock_closure.extra_targets.clone(),
    }
}

fn resolve_base_closure(
    project_root: Option<&Path>,
    base_site_packages: Option<&Path>,
    target_env: &HashMap<String, String>,
) -> Option<CoreBaseClosure> {
    if let Some(site) = base_site_packages {
        let site_dists = read_site_packages_distributions(site)?;
        if let Some(root) = project_root {
            let lock_closure = read_core_base_closure(Some(root), Some(target_env), &[])?;
            return Some(intersect_closure_with_site(&lock_closure, &site_dists));
        }
        return Some(CoreBaseClosure {
            versions: site_dists,
            extras: HashSet::new(),
            extra_targets: HashMap::new(),
        });
    }
    let root = canonical_core_root(project_root)?;
    read_core_base_closure(Some(root.as_path()), Some(target_env), &[])
}

fn pyproject_uv_sources(pyproject: Option<&Path>) -> Option<HashSet<String>> {
    let Some(path) = pyproject else {
        return Some(HashSet::new());
    };
    let text = std::fs::read_to_string(path).ok()?;
    let text = strip_bom(&text);
    let doc = parse_pyproject(text).ok()?;
    if doc.uv_sources_malformed {
        return None;
    }
    Some(doc.uv_sources)
}

fn core_declared_extras(project_root: Option<&Path>) -> Option<HashSet<String>> {
    let root = canonical_core_root(project_root)?;
    let text = std::fs::read_to_string(root.join("pyproject.toml")).ok()?;
    let doc = parse_pyproject(strip_bom(&text)).ok()?;
    Some(
        doc.optional_dependencies
            .keys()
            .map(|k| normalize_name(k))
            .collect(),
    )
}

fn self_references(specs: &[String], own: &str) -> Vec<Requirement> {
    let mut out = Vec::new();
    for spec in specs {
        if let Ok(req) = parse_requirement(spec) {
            if normalize_name(&req.name) == own {
                out.push(req);
            }
        }
    }
    out
}

fn reference_active(
    req: &Requirement,
    contexts: &[String],
    target: Option<&HashMap<String, String>>,
) -> bool {
    let Some(marker) = req.marker.as_deref() else {
        return true;
    };
    let Some(target) = target else {
        return true;
    };
    for extra in contexts {
        let mut env = target.clone();
        env.insert("extra".to_string(), extra.clone());
        match eval_marker(marker, &env) {
            Ok(v) => {
                if v {
                    return true;
                }
            }
            Err(_) => return true,
        }
    }
    false
}

fn selected_member_extras(
    doc: &PyprojectDoc,
    core_extras: &HashSet<String>,
    target: Option<&HashMap<String, String>>,
) -> (HashSet<String>, HashSet<String>) {
    let own = doc
        .project_name
        .as_deref()
        .map(normalize_name)
        .unwrap_or_default();
    let mut declared: HashMap<String, Vec<String>> = HashMap::new();
    for (k, v) in &doc.optional_dependencies {
        declared.insert(normalize_name(k), v.clone());
    }
    let mut selected: HashSet<String> = declared
        .keys()
        .filter(|k| core_extras.contains(*k))
        .cloned()
        .collect();
    let mut references: HashMap<String, Vec<Requirement>> = HashMap::new();
    references.insert(String::new(), self_references(&doc.dependencies, &own));
    loop {
        let keys: Vec<String> = selected.iter().cloned().collect();
        for key in &keys {
            if !references.contains_key(key) {
                let specs = declared.get(key).cloned().unwrap_or_default();
                references.insert(key.clone(), self_references(&specs, &own));
            }
        }
        let mut contexts = vec![String::new()];
        let mut ordered: Vec<String> = selected.iter().cloned().collect();
        ordered.sort();
        contexts.extend(ordered);
        let mut reached: HashSet<String> = HashSet::new();
        for reqs in references.values() {
            for req in reqs {
                if reference_active(req, &contexts, target) {
                    for e in &req.extras {
                        let n = normalize_name(e);
                        if declared.contains_key(&n) {
                            reached.insert(n);
                        }
                    }
                }
            }
        }
        // PARITY: `if reached <= selected: break`.
        if reached.is_subset(&selected) {
            break;
        }
        selected.extend(reached);
    }
    let mut named: HashSet<String> = HashSet::new();
    for reqs in references.values() {
        for req in reqs {
            for e in &req.extras {
                let n = normalize_name(e);
                if declared.contains_key(&n) && !selected.contains(&n) {
                    named.insert(n);
                }
            }
        }
    }
    (selected, named)
}

fn optional_dependencies_install(
    doc: &PyprojectDoc,
    project_root: Option<&Path>,
    target_env: Option<&HashMap<String, String>>,
) -> bool {
    if !doc.optional_dependencies.values().any(|v| !v.is_empty()) {
        return false;
    }
    let core_extras = match core_declared_extras(project_root) {
        Some(s) => s,
        None => return true,
    };
    let root = match canonical_core_root(project_root) {
        Some(r) => r,
        None => return true,
    };
    let env_owned;
    let env_ref = match target_env {
        Some(e) => e,
        None => {
            env_owned = default_environment();
            &env_owned
        }
    };
    let (selected, _named) = selected_member_extras(doc, &core_extras, Some(env_ref));
    let has_uv_sources = doc.uv_sources_malformed || !doc.uv_sources.is_empty();
    let _ = pyproject_path;
    for (key, specs) in &doc.optional_dependencies {
        if !selected.contains(key) || specs.is_empty() {
            continue;
        }
        if !core_extras.contains(key) {
            return true;
        }
        let closure = read_core_base_closure(Some(root.as_path()), Some(env_ref), std::slice::from_ref(key));
        let mut env_extra = env_ref.clone();
        env_extra.insert("extra".to_string(), key.clone());
        if !unsatisfied_specs(
            specs,
            closure.as_ref(),
            has_uv_sources,
            &env_extra,
            true,
            true,
        )
        .is_empty()
        {
            return true;
        }
    }
    false
}

fn pyproject_install_triggers(
    pyproject: Option<&Path>,
    project_root: Option<&Path>,
    target_env: Option<&HashMap<String, String>>,
    filter_extras: bool,
) -> Vec<String> {
    let Some(path) = pyproject else {
        return Vec::new();
    };
    let text = match std::fs::read_to_string(path) {
        Ok(t) => strip_bom(&t).to_string(),
        Err(_) => return vec!["pyproject.toml".to_string()],
    };
    let doc = match parse_pyproject(&text) {
        Ok(d) => d,
        Err(_) => return vec!["pyproject.toml".to_string()],
    };
    let mut triggers = Vec::new();
    if doc.has_build_system {
        triggers.push("[build-system]".to_string());
    }
    if doc.uv_package {
        triggers.push("tool.uv.package = true".to_string());
    }
    if doc.optional_dependencies.values().any(|v| !v.is_empty()) {
        let install = if filter_extras {
            optional_dependencies_install(&doc, project_root, target_env)
        } else {
            true
        };
        if install {
            triggers.push("[project.optional-dependencies]".to_string());
        }
    }
    if doc.groups_nonempty {
        triggers.push("[dependency-groups]".to_string());
    }
    if doc.uv_dev_dependencies {
        triggers.push("tool.uv.dev-dependencies".to_string());
    }
    triggers
}

fn unsatisfied_specs(
    raw_specs: &[String],
    closure: Option<&CoreBaseClosure>,
    has_uv_sources: bool,
    env: &HashMap<String, String>,
    allow_marker_skip: bool,
    include_core_extras: bool,
) -> Vec<String> {
    let mut out = Vec::new();
    for spec in raw_specs {
        let req = match parse_requirement(spec) {
            Ok(r) => r,
            Err(_) => {
                out.push(spec.clone());
                continue;
            }
        };
        if let Some(ref marker) = req.marker {
            if allow_marker_skip {
                match eval_marker(marker, env) {
                    Ok(false) => continue,
                    Ok(true) => {}
                    Err(_) => {
                        out.push(spec.clone());
                        continue;
                    }
                }
            }
        }
        if req.url.is_some() {
            out.push(spec.clone());
            continue;
        }
        let name = normalize_name(&req.name);
        if name == "hermes-agent" {
            if include_core_extras && !req.extras.is_empty() {
                out.push(spec.clone());
            }
            continue;
        }
        if closure.is_none() || has_uv_sources {
            out.push(spec.clone());
            continue;
        }
        let closure = closure.as_ref().unwrap();
        let Some(installed) = closure.versions.get(&name) else {
            out.push(spec.clone());
            continue;
        };
        let mut ok = true;
        for ver in installed {
            match specifier_satisfied(&req.specifier, ver) {
                Ok(true) => {}
                _ => {
                    ok = false;
                    break;
                }
            }
        }
        if !ok {
            out.push(spec.clone());
            continue;
        }
        if !req.extras.is_empty() {
            let want: HashSet<String> = req.extras.iter().map(|e| normalize_name(e)).collect();
            if !want.iter().all(|e| closure.extras.contains(&(name.clone(), e.clone()))) {
                out.push(spec.clone());
                continue;
            }
        }
    }
    out
}

fn unsatisfied_requirements(
    declaration: &PythonDeclaration,
    project_root: Option<&Path>,
    base_site_packages: Option<&Path>,
    target_env: &HashMap<String, String>,
) -> Vec<String> {
    if declaration.external() {
        return Vec::new();
    }
    if declaration.requirements.is_empty() {
        return Vec::new();
    }
    let closure = resolve_base_closure(project_root, base_site_packages, target_env);
    let uv_sources = pyproject_uv_sources(declaration.pyproject.as_deref());
    let has_uv_sources = match uv_sources {
        None => true,
        Some(s) => !s.is_empty(),
    };
    unsatisfied_specs(
        &declaration.requirements,
        closure.as_ref(),
        has_uv_sources,
        target_env,
        true,
        false,
    )
}

fn check_requires_python(
    declaration: &PythonDeclaration,
    env: &HashMap<String, String>,
) -> Option<String> {
    let installs = declaration.installs_packages().unwrap_or(true);
    let Some(ref req_python) = declaration.requires_python else {
        return None;
    };
    if !installs {
        return None;
    }
    let py_version = env
        .get("python_full_version")
        .or_else(|| env.get("python_version"))
        .cloned();
    let Some(py_version) = py_version else {
        return Some(format!(
            "cannot verify requires-python {req_python:?} without a target Python version"
        ));
    };
    match specifier_satisfied(req_python, &py_version) {
        Ok(true) => None,
        Ok(false) => Some(format!(
            "requires-python {req_python:?} excludes Python {py_version}"
        )),
        Err(_) => Some(format!("invalid requires-python {req_python:?}")),
    }
}

fn assess_workspace_membership(
    declaration: &PythonDeclaration,
    project_root: Option<&Path>,
    base_site_packages: Option<&Path>,
    target_env: &HashMap<String, String>,
) -> WorkspaceMembershipAssessment {
    let installs = declaration.installs_packages().unwrap_or(true);
    if declaration.external() || (!installs && declaration.requirements.is_empty()) {
        return WorkspaceMembershipAssessment {
            needs_member: false,
            reasons: Vec::new(),
            unsatisfied_requirements: Vec::new(),
            pyproject_installs: false,
        };
    }
    let mut reasons: Vec<String> = Vec::new();
    let mut pyproject_installs = declaration.pyproject_installs;
    if pyproject_installs {
        // PARITY: filtered triggers first; only inert extras leave the flag set with
        // no triggers, while an unreadable pyproject surfaces `("pyproject.toml",)`.
        let triggers = pyproject_install_triggers(
            declaration.pyproject.as_deref(),
            project_root,
            Some(target_env),
            true,
        );
        if triggers.is_empty()
            && pyproject_install_triggers(
                declaration.pyproject.as_deref(),
                project_root,
                Some(target_env),
                false,
            )
            .is_empty()
        {
            // Only inert extras set the flag: that pyproject installs nothing through PM.
            pyproject_installs = false;
        } else if triggers.is_empty() {
            pyproject_installs = false;
        } else {
            pyproject_installs = true;
            reasons.push(format!(
                "pyproject.toml triggers package installation ({})",
                triggers.join(", ")
            ));
        }
    }
    match pyproject_uv_sources(declaration.pyproject.as_deref()) {
        None => reasons.push("pyproject.toml [tool.uv.sources] is unreadable or malformed".to_string()),
        Some(s) if !s.is_empty() => {
            reasons.push("pyproject.toml declares [tool.uv.sources] overrides".to_string())
        }
        _ => {}
    }
    if let Some(e) = check_requires_python(declaration, target_env) {
        reasons.push(e);
    }
    let unsatisfied =
        unsatisfied_requirements(declaration, project_root, base_site_packages, target_env);
    if !unsatisfied.is_empty() {
        reasons.push(format!(
            "unsatisfied Python requirement(s) not in Hermes core base environment: {}",
            unsatisfied.join(", ")
        ));
    }
    let needs_member = !reasons.is_empty();
    WorkspaceMembershipAssessment {
        needs_member,
        reasons,
        unsatisfied_requirements: unsatisfied,
        pyproject_installs,
    }
}

/// Check whether `plugin_dir` would trigger a PM venv rebuild as a `default: true` plugin.
///
/// PARITY: `check_default_plugin_venv_rebuild`. Delegates every membership rule to the
/// workspace-membership assessment. When `target_env` and `base_site_packages` are both
/// `None`, checks Linux, macOS, and Windows (filtered by `platforms` if provided) so
/// platform-specific rebuild triggers are caught in single-OS CI.
///
/// Python `ValueError`s (unreadable manifests, invalid TOML/requirements) surface as `Err`.
pub fn check_default_plugin_venv_rebuild(
    plugin_dir: &Path,
    project_root: Option<&Path>,
    base_site_packages: Option<&Path>,
    target_env: Option<&HashMap<String, String>>,
    platforms: Option<&[String]>,
) -> Result<DefaultPluginRebuildCheck, String> {
    let declaration = read_python_declaration(plugin_dir)?;
    let installs = declaration.installs_packages().map_err(|e| e.to_string())?;
    if declaration.external() || (!installs && declaration.requirements.is_empty()) {
        return Ok(DefaultPluginRebuildCheck {
            triggers_rebuild: false,
            reason: String::new(),
            unsatisfied_requirements: Vec::new(),
            pyproject_installs: false,
            guidance: String::new(),
        });
    }
    let targets: Vec<(String, HashMap<String, String>)> =
        if target_env.is_some() || base_site_packages.is_some() {
            let env = match target_env {
                Some(e) => e.clone(),
                None => default_environment(),
            };
            vec![("host".to_string(), env)]
        } else {
            let check_targets = default_plugin_check_targets(project_root);
            let allowed: Option<HashSet<String>> = match platforms {
                Some(list) if !list.is_empty() => Some(list.iter().cloned().collect()),
                _ => None,
            };
            let mut targets = Vec::new();
            for (plat, label, env) in &check_targets {
                if allowed.as_ref().map(|a| a.contains(plat)).unwrap_or(true) {
                    targets.push((label.clone(), env.clone()));
                }
            }
            if targets.is_empty() {
                for (_, label, env) in &check_targets {
                    targets.push((label.clone(), env.clone()));
                }
            }
            targets
        };
    let mut unsat_ordered: Vec<String> = Vec::new();
    let mut unsat_seen: HashSet<String> = HashSet::new();
    let mut other_reasons: Vec<String> = Vec::new();
    let mut any_needs = false;
    let mut pyproject_installs = false;
    for (_label, env) in &targets {
        let assessment =
            assess_workspace_membership(&declaration, project_root, base_site_packages, env);
        if !assessment.needs_member {
            continue;
        }
        any_needs = true;
        pyproject_installs = pyproject_installs || assessment.pyproject_installs;
        for spec in &assessment.unsatisfied_requirements {
            if unsat_seen.insert(spec.clone()) {
                unsat_ordered.push(spec.clone());
            }
        }
        for reason in &assessment.reasons {
            if !reason.starts_with("unsatisfied Python requirement(s)") && !other_reasons.contains(reason) {
                other_reasons.push(reason.clone());
            }
        }
    }
    if !any_needs {
        return Ok(DefaultPluginRebuildCheck {
            triggers_rebuild: false,
            reason: String::new(),
            unsatisfied_requirements: Vec::new(),
            pyproject_installs: false,
            guidance: String::new(),
        });
    }
    let mut reasons = other_reasons;
    if !unsat_ordered.is_empty() {
        reasons.push(format!(
            "unsatisfied Python requirement(s) not in Hermes core base environment: {}",
            unsat_ordered.join(", ")
        ));
    }
    let reason = if reasons.is_empty() {
        "triggers PM workspace membership".to_string()
    } else {
        reasons.join("; ")
    };
    Ok(DefaultPluginRebuildCheck {
        triggers_rebuild: true,
        reason,
        unsatisfied_requirements: unsat_ordered,
        pyproject_installs,
        guidance: DEFAULT_REBUILD_GUIDANCE.to_string(),
    })
}
