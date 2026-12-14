//! Build-time input paths and validation, ported from
//! `scripts/build/inputs.py` @ a6d60ed (122 LOC).
//!
//! Upstream's module docstring is the contract: "Build-time paths, not a
//! second runtime configuration or dependency resolver."
//!
//! DOCUMENTED DIVERGENCES:
//! - Upstream parses `pyproject.toml` with `tomllib`; this crate has no TOML
//!   dependency (and `Cargo.toml` is frozen), so `project_entries` uses a
//!   narrow parser that reads exactly the shape the builder accepts: a
//!   `[project.scripts]` section, or an inline `scripts = {...}` table under
//!   `[project]`. Full TOML (multiline strings, dotted keys, other tables)
//!   is rejected with a typed error instead of parsed.
//! - Upstream raises `ValueError`/`FileNotFoundError`; here every failure is
//!   a typed `BuildInputsError` whose message keeps the upstream text so
//!   oracle message matches still read the same.
//! - Upstream checks `path.resolve().is_relative_to(out)` with `out`
//!   unresolved; here `out` is canonicalized first so a symlinked temp dir
//!   (macOS `/var` -> `/private/var`) does not falsely reject contained
//!   inputs prepared inside it.

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

use once_cell::sync::Lazy;
use regex::Regex;
use serde_json::Value;

static COMMAND_NAME_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^[A-Za-z0-9][A-Za-z0-9_.-]*$").expect("command name regex"));
static SCRIPT_ENTRY_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"^[A-Za-z_][A-Za-z0-9_]*(?:\.[A-Za-z_][A-Za-z0-9_]*)*:[A-Za-z_][A-Za-z0-9_]*$")
        .expect("script entry regex")
});
static BIN_DIR_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^[A-Za-z0-9_-]+$").expect("bin dir regex"));

/// Upstream `RESOURCE_ENV`: resource name -> env var the assembly exposes.
pub const RESOURCE_ENV: [(&str, &str); 5] = [
    ("skills", "HERMES_BUNDLED_SKILLS"),
    ("optional-skills", "HERMES_OPTIONAL_SKILLS"),
    ("plugins", "HERMES_BUNDLED_PLUGINS"),
    ("locales", "HERMES_BUNDLED_LOCALES"),
    ("optional-mcps", "HERMES_OPTIONAL_MCPS"),
];

/// Env var exposed for a resource name, or `None` for unknown names.
pub fn resource_env_var(name: &str) -> Option<&'static str> {
    RESOURCE_ENV
        .iter()
        .find(|(key, _)| *key == name)
        .map(|(_, env)| *env)
}

/// Upstream `dependency_site`: the target pin picks the layout, never the
/// builder's own interpreter. `python_version` may carry a `+vendor` suffix.
pub fn dependency_site(environment: &Path, python_version: &str, target: &str) -> PathBuf {
    let base = python_version.split('+').next().unwrap_or(python_version);
    let minor = match base.rsplit_once('.') {
        Some((head, _)) => head,
        None => base,
    };
    if target.starts_with("win32") {
        environment.join("Lib/site-packages")
    } else {
        environment.join(format!("lib/python{minor}/site-packages"))
    }
}

/// Typed build-input failures. Messages keep the upstream error text.
#[derive(Debug, thiserror::Error)]
pub enum BuildInputsError {
    /// `from_dict` saw fields the dataclass does not declare.
    #[error("unknown agent inputs: {0}")]
    UnknownFields(String),
    /// A required `from_dict` field is absent.
    #[error("missing agent input: {0}")]
    MissingField(String),
    /// A `from_dict` field has the wrong JSON shape.
    #[error("invalid agent input: {0}")]
    InvalidType(String),
    /// A `[project.scripts]` name fails the upstream name regex.
    #[error("invalid command name: {0}")]
    InvalidCommandName(String),
    /// A `[project.scripts]` entry fails the upstream `module:func` regex.
    #[error("invalid script entry: {0}")]
    InvalidScriptEntry(String),
    /// `pyproject.toml` has no usable `[project.scripts]` table.
    #[error("project has no [project.scripts] table: {0}")]
    MissingScripts(String),
    /// Target outside the upstream target regex.
    #[error("unsupported target: {0}")]
    UnsupportedTarget(String),
    /// Placement outside `contained | fixed | references`.
    #[error("unknown placement: {0}")]
    UnknownPlacement(String),
    /// `repo` is absolute or escapes via `..`.
    #[error("repo must be an output-relative path")]
    InvalidRepo,
    /// `bin_dir` is not one plain directory name.
    #[error("bin_dir must be one output-relative directory")]
    InvalidBinDir,
    /// `resources` names outside `RESOURCE_ENV`.
    #[error("unknown resource names")]
    UnknownResources,
    /// `frontends` names outside `tui | web | webapp`.
    #[error("unknown frontend names")]
    UnknownFrontends,
    /// A validated path is not absolute.
    #[error("input path must be absolute: {0}")]
    NotAbsolute(String),
    /// A validated path does not exist.
    #[error("required agent input missing: {0}")]
    MissingInput(String),
    /// `project`/`python` is not a file.
    #[error("expected a file: {0}")]
    NotAFile(String),
    /// `code`/`site_packages`/`environment`/`pm_runtime` is not a directory.
    #[error("expected a directory: {0}")]
    NotADir(String),
    /// The `pm-runtime.json` marker does not resolve to a file + dir pair.
    #[error("prepared PM runtime is incomplete")]
    IncompletePmRuntime,
    /// A nix/docker stamp points at a different PM runtime.
    #[error("install stamp must reference the supplied independent PM runtime")]
    StampMismatch,
    /// A `contained` input lives outside the output directory.
    #[error("contained input must be prepared inside output: {0}")]
    OutsideOutput(String),
    /// `references` placement without `command_dir`.
    #[error("referenced placement requires command_dir")]
    MissingCommandDir,
    /// A required built frontend file is absent; carries the full path the
    /// upstream `FileNotFoundError` names.
    #[error("required frontend file missing: {0}")]
    FrontendMissing(String),
    /// The `pm-runtime.json` marker lacks the two path keys.
    #[error("pm-runtime marker must define python and sitePackages paths")]
    InvalidMarker,
    /// Filesystem failure that is not a missing input.
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    /// A marker or stamp file is not valid JSON.
    #[error("invalid json: {0}")]
    Json(#[from] serde_json::Error),
}

/// Upstream `AgentInputs`: explicit prepared paths plus a placement mode.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentInputs {
    pub project: PathBuf,
    pub code: PathBuf,
    pub repo: String,
    pub placement: String,
    pub target: String,
    pub python: PathBuf,
    pub site_packages: PathBuf,
    pub environment: PathBuf,
    pub pm_runtime: PathBuf,
    pub bin_dir: String,
    pub tools: Option<PathBuf>,
    pub command_dir: Option<PathBuf>,
    pub resources: BTreeMap<String, PathBuf>,
    pub frontends: BTreeMap<String, PathBuf>,
    pub r#ref: Option<String>,
    pub stamp: Option<PathBuf>,
    pub features: Option<PathBuf>,
    pub env: BTreeMap<String, String>,
}

/// Field names the upstream dataclass declares; anything else is rejected.
const KNOWN_FIELDS: [&str; 18] = [
    "project",
    "code",
    "repo",
    "placement",
    "target",
    "python",
    "site_packages",
    "environment",
    "pm_runtime",
    "bin_dir",
    "tools",
    "command_dir",
    "resources",
    "frontends",
    "ref",
    "stamp",
    "features",
    "env",
];

/// Path fields converted with `Path(value)` in upstream `from_dict`.
const PATH_FIELDS: [&str; 10] = [
    "project",
    "code",
    "python",
    "site_packages",
    "environment",
    "tools",
    "pm_runtime",
    "command_dir",
    "stamp",
    "features",
];

fn required_str(
    data: &serde_json::Map<String, Value>,
    key: &str,
) -> Result<String, BuildInputsError> {
    match data.get(key) {
        Some(Value::String(value)) => Ok(value.clone()),
        Some(_) => Err(BuildInputsError::InvalidType(format!(
            "{key} must be a string"
        ))),
        None => Err(BuildInputsError::MissingField(key.to_string())),
    }
}

fn required_path(
    data: &serde_json::Map<String, Value>,
    key: &str,
) -> Result<PathBuf, BuildInputsError> {
    match data.get(key) {
        Some(Value::String(value)) => Ok(PathBuf::from(value)),
        Some(_) => Err(BuildInputsError::InvalidType(format!(
            "{key} must be a path string"
        ))),
        None => Err(BuildInputsError::MissingField(key.to_string())),
    }
}

fn optional_path(
    data: &serde_json::Map<String, Value>,
    key: &str,
) -> Result<Option<PathBuf>, BuildInputsError> {
    match data.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(value)) => Ok(Some(PathBuf::from(value))),
        Some(_) => Err(BuildInputsError::InvalidType(format!(
            "{key} must be a path string"
        ))),
    }
}

fn path_map(
    data: &serde_json::Map<String, Value>,
    key: &str,
) -> Result<BTreeMap<String, PathBuf>, BuildInputsError> {
    match data.get(key) {
        None | Some(Value::Null) => Ok(BTreeMap::new()),
        Some(Value::Object(map)) => map
            .iter()
            .map(|(name, value)| match value {
                Value::String(path) => Ok((name.clone(), PathBuf::from(path))),
                _ => Err(BuildInputsError::InvalidType(format!(
                    "{key}.{name} must be a path string"
                ))),
            })
            .collect(),
        Some(_) => Err(BuildInputsError::InvalidType(format!(
            "{key} must be an object"
        ))),
    }
}

impl AgentInputs {
    /// Upstream `AgentInputs.from_dict`: rejects unknown fields, applies the
    /// dataclass defaults (`bin_dir="bin"`, empty maps, `None` optionals).
    pub fn from_dict(data: &Value) -> Result<Self, BuildInputsError> {
        let data = match data {
            Value::Object(map) => map,
            _ => {
                return Err(BuildInputsError::InvalidType(
                    "inputs must be an object".to_string(),
                ));
            }
        };
        let mut unknown: Vec<&String> = data
            .keys()
            .filter(|key| !KNOWN_FIELDS.contains(&key.as_str()))
            .collect();
        unknown.sort();
        if !unknown.is_empty() {
            let list: Vec<&str> = unknown.iter().map(|key| key.as_str()).collect();
            return Err(BuildInputsError::UnknownFields(list.join(", ")));
        }
        for key in PATH_FIELDS {
            if let Some(value) = data.get(key) {
                if !value.is_null() && !value.is_string() {
                    return Err(BuildInputsError::InvalidType(format!(
                        "{key} must be a path string"
                    )));
                }
            }
        }
        Ok(Self {
            project: required_path(data, "project")?,
            code: required_path(data, "code")?,
            repo: required_str(data, "repo")?,
            placement: required_str(data, "placement")?,
            target: required_str(data, "target")?,
            python: required_path(data, "python")?,
            site_packages: required_path(data, "site_packages")?,
            environment: required_path(data, "environment")?,
            pm_runtime: required_path(data, "pm_runtime")?,
            bin_dir: match data.get("bin_dir") {
                None | Some(Value::Null) => "bin".to_string(),
                Some(Value::String(value)) => value.clone(),
                Some(_) => {
                    return Err(BuildInputsError::InvalidType(
                        "bin_dir must be a string".to_string(),
                    ));
                }
            },
            tools: optional_path(data, "tools")?,
            command_dir: optional_path(data, "command_dir")?,
            resources: path_map(data, "resources")?,
            frontends: path_map(data, "frontends")?,
            r#ref: match data.get("ref") {
                None | Some(Value::Null) => None,
                Some(Value::String(value)) => Some(value.clone()),
                Some(_) => {
                    return Err(BuildInputsError::InvalidType(
                        "ref must be a string".to_string(),
                    ));
                }
            },
            stamp: optional_path(data, "stamp")?,
            features: optional_path(data, "features")?,
            env: match data.get("env") {
                None | Some(Value::Null) => BTreeMap::new(),
                Some(Value::Object(map)) => {
                    let mut env = BTreeMap::new();
                    for (key, value) in map {
                        match value {
                            Value::String(text) => {
                                env.insert(key.clone(), text.clone());
                            }
                            _ => {
                                return Err(BuildInputsError::InvalidType(format!(
                                    "env.{key} must be a string"
                                )));
                            }
                        }
                    }
                    env
                }
                Some(_) => {
                    return Err(BuildInputsError::InvalidType(
                        "env must be an object".to_string(),
                    ));
                }
            },
        })
    }

    /// Upstream `AgentInputs.validate`: absolute paths, existence, file/dir
    /// kinds, the PM-runtime marker, the install stamp, placement rules, then
    /// the built frontend files.
    pub fn validate(&self, out: &Path) -> Result<(), BuildInputsError> {
        if !is_supported_target(&self.target) {
            return Err(BuildInputsError::UnsupportedTarget(self.target.clone()));
        }
        if self.placement != "contained"
            && self.placement != "fixed"
            && self.placement != "references"
        {
            return Err(BuildInputsError::UnknownPlacement(self.placement.clone()));
        }
        let repo = Path::new(&self.repo);
        let escapes = repo
            .components()
            .any(|part| part == Component::ParentDir);
        if repo.is_absolute() || escapes {
            return Err(BuildInputsError::InvalidRepo);
        }
        if !BIN_DIR_RE.is_match(&self.bin_dir) {
            return Err(BuildInputsError::InvalidBinDir);
        }
        if self.resources.keys().any(|name| resource_env_var(name).is_none()) {
            return Err(BuildInputsError::UnknownResources);
        }
        if self.frontends.keys().any(|name| name != "tui" && name != "web" && name != "webapp") {
            return Err(BuildInputsError::UnknownFrontends);
        }
        let mut paths: Vec<&PathBuf> = vec![
            &self.project,
            &self.code,
            &self.python,
            &self.site_packages,
            &self.environment,
            &self.pm_runtime,
        ];
        paths.extend(self.resources.values());
        paths.extend(self.frontends.values());
        for extra in [
            self.tools.as_ref(),
            self.command_dir.as_ref(),
            self.stamp.as_ref(),
            self.features.as_ref(),
        ] {
            if let Some(path) = extra {
                paths.push(path);
            }
        }
        for path in &paths {
            if !path.is_absolute() {
                return Err(BuildInputsError::NotAbsolute(
                    path.to_string_lossy().into_owned(),
                ));
            }
        }
        for path in &paths {
            if !path.exists() {
                return Err(BuildInputsError::MissingInput(
                    path.to_string_lossy().into_owned(),
                ));
            }
        }
        for path in [&self.project, &self.python] {
            if !path.is_file() {
                return Err(BuildInputsError::NotAFile(
                    path.to_string_lossy().into_owned(),
                ));
            }
        }
        for path in [&self.code, &self.site_packages, &self.environment, &self.pm_runtime] {
            if !path.is_dir() {
                return Err(BuildInputsError::NotADir(
                    path.to_string_lossy().into_owned(),
                ));
            }
        }
        let marker: Value = serde_json::from_str(&strip_bom(
            &std::fs::read_to_string(self.pm_runtime.join("pm-runtime.json"))?,
        ))?;
        let (pm_python, pm_site) = match &marker {
            Value::Object(map) => match (map.get("python"), map.get("sitePackages")) {
                (Some(Value::String(python)), Some(Value::String(site))) => {
                    (python.clone(), site.clone())
                }
                _ => return Err(BuildInputsError::InvalidMarker),
            },
            _ => return Err(BuildInputsError::InvalidMarker),
        };
        if !self.pm_runtime.join(&pm_python).is_file()
            || !self.pm_runtime.join(&pm_site).is_dir()
        {
            return Err(BuildInputsError::IncompletePmRuntime);
        }
        if let Some(stamp) = &self.stamp {
            let stamp_value: Value =
                serde_json::from_str(&strip_bom(&std::fs::read_to_string(stamp)?))?;
            let distribution = stamp_value.get("distribution").and_then(Value::as_str);
            let pm_runtime = stamp_value.get("pmRuntime").and_then(Value::as_str);
            let expected = self.pm_runtime.to_string_lossy().into_owned();
            if matches!(distribution, Some("nix") | Some("docker"))
                && pm_runtime != Some(expected.as_str())
            {
                return Err(BuildInputsError::StampMismatch);
            }
        }
        if self.placement == "contained" {
            let anchor = std::fs::canonicalize(out).unwrap_or_else(|_| out.to_path_buf());
            let mut contained: Vec<&PathBuf> =
                vec![&self.python, &self.site_packages, &self.environment, &self.pm_runtime];
            if let Some(tools) = &self.tools {
                contained.push(tools);
            }
            for path in contained {
                let resolved = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
                if resolved != anchor && !resolved.starts_with(&anchor) {
                    return Err(BuildInputsError::OutsideOutput(
                        path.to_string_lossy().into_owned(),
                    ));
                }
            }
        }
        if self.placement == "references" && self.command_dir.is_none() {
            return Err(BuildInputsError::MissingCommandDir);
        }
        validate_frontends(&self.frontends)
    }
}

/// Targets the upstream target regex accepts.
fn is_supported_target(target: &str) -> bool {
    matches!(
        target,
        "linux-x64"
            | "linux-arm64"
            | "darwin-x64"
            | "darwin-arm64"
            | "linux-x64-musl"
            | "linux-arm64-musl"
            | "linux-arm64-bionic"
    )
}

/// Upstream `validate_frontends`: only explicit built products are accepted.
pub fn validate_frontends(
    frontends: &BTreeMap<String, PathBuf>,
) -> Result<(), BuildInputsError> {
    for (name, path) in frontends {
        let required: &[&str] = if name == "tui" {
            &["dist/entry.js", "package.json"]
        } else {
            &["index.html"]
        };
        for entry in required {
            let file = path.join(entry);
            if !file.is_file() {
                return Err(BuildInputsError::FrontendMissing(
                    file.to_string_lossy().into_owned(),
                ));
            }
        }
    }
    Ok(())
}

fn strip_bom(text: &str) -> String {
    text.strip_prefix('\u{FEFF}').unwrap_or(text).to_string()
}

/// Cut a `#` comment that starts outside any string.
fn split_comment(line: &str) -> &str {
    let mut in_single = false;
    let mut in_double = false;
    let mut escaped = false;
    for (index, ch) in line.char_indices() {
        if in_double {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_double = false;
            }
        } else if in_single {
            if ch == '\'' {
                in_single = false;
            }
        } else if ch == '"' {
            in_double = true;
        } else if ch == '\'' {
            in_single = true;
        } else if ch == '#' {
            return line[..index].trim_end();
        }
    }
    line
}

/// Strip one matching quote pair. Anything else is outside the narrow parser.
fn strip_quotes(text: &str, quote: char) -> Option<&str> {
    text.strip_prefix(quote)?.strip_suffix(quote)
}

/// Unquote a TOML basic (`"..."` with `\"`/`\\`/`\n`/`\t`) or literal
/// (`'...'`) string. Anything else is outside the narrow parser.
fn unquote(value: &str) -> Option<String> {
    let text = value.trim();
    if let Some(inner) = strip_quotes(text, '"') {
        let mut out = String::new();
        let mut chars = inner.chars();
        while let Some(ch) = chars.next() {
            if ch == '\\' {
                match chars.next()? {
                    'n' => out.push('\n'),
                    't' => out.push('\t'),
                    '"' => out.push('"'),
                    '\\' => out.push('\\'),
                    _ => return None,
                }
            } else if ch == '"' {
                return None;
            } else {
                out.push(ch);
            }
        }
        Some(out)
    } else if let Some(inner) = strip_quotes(text, '\'') {
        if inner.contains('\'') {
            return None;
        }
        Some(inner.to_string())
    } else {
        None
    }
}

fn unquote_key(key: &str) -> Option<String> {
    let text = key.trim();
    if text.starts_with('"') || text.starts_with('\'') {
        unquote(text)
    } else {
        Some(text.to_string())
    }
}

/// Split an inline `{a = "b", ...}` body on commas outside strings.
fn split_inline(body: &str) -> Option<Vec<String>> {
    let mut parts = Vec::new();
    let mut depth = 0usize;
    let mut start = 0usize;
    let mut in_single = false;
    let mut in_double = false;
    let mut escaped = false;
    for (index, ch) in body.char_indices() {
        if in_double {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_double = false;
            }
        } else if in_single {
            if ch == '\'' {
                in_single = false;
            }
        } else {
            match ch {
                '"' => in_double = true,
                '\'' => in_single = true,
                '{' => depth += 1,
                '}' => depth = depth.checked_sub(1)?,
                ',' if depth == 0 => {
                    parts.push(body[start..index].to_string());
                    start = index + ch.len_utf8();
                }
                _ => {}
            }
        }
    }
    parts.push(body[start..].to_string());
    Some(parts)
}

fn insert_entry(
    entries: &mut BTreeMap<String, String>,
    name: &str,
    value: &str,
) -> Result<(), BuildInputsError> {
    let name = unquote_key(name)
        .ok_or_else(|| BuildInputsError::InvalidCommandName(name.trim().to_string()))?;
    if !COMMAND_NAME_RE.is_match(&name) {
        return Err(BuildInputsError::InvalidCommandName(name));
    }
    let entry = unquote(value)
        .ok_or_else(|| BuildInputsError::InvalidScriptEntry(value.trim().to_string()))?;
    if !SCRIPT_ENTRY_RE.is_match(&entry) {
        return Err(BuildInputsError::InvalidScriptEntry(entry));
    }
    entries.insert(name, entry);
    Ok(())
}

/// Upstream `project_entries`: the `[project.scripts]` console-script map.
/// Reads the narrow shapes the builder accepts (section or inline table).
pub fn project_entries(project: &Path) -> Result<BTreeMap<String, String>, BuildInputsError> {
    let text = strip_bom(&std::fs::read_to_string(project)?);
    let mut entries = BTreeMap::new();
    let mut section = String::new();
    let mut saw_scripts = false;
    for raw in text.lines() {
        let line = split_comment(raw).trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            section = line[1..line.len() - 1].trim().to_string();
            continue;
        }
        if section == "project.scripts" {
            saw_scripts = true;
            let (name, value) = line.split_once('=').ok_or_else(|| {
                BuildInputsError::InvalidScriptEntry(raw.trim().to_string())
            })?;
            insert_entry(&mut entries, name, value)?;
        } else if section == "project" {
            let Some((name, value)) = line.split_once('=') else {
                continue;
            };
            if name.trim() != "scripts" {
                continue;
            }
            let table = value.trim();
            let body = table
                .strip_prefix('{')
                .and_then(|rest| rest.strip_suffix('}'))
                .ok_or_else(|| {
                    BuildInputsError::InvalidScriptEntry(value.trim().to_string())
                })?;
            let parts = split_inline(body).ok_or_else(|| {
                BuildInputsError::InvalidScriptEntry(value.trim().to_string())
            })?;
            saw_scripts = true;
            for part in parts {
                if part.trim().is_empty() {
                    continue;
                }
                let (name, value) = part.split_once('=').ok_or_else(|| {
                    BuildInputsError::InvalidScriptEntry(part.trim().to_string())
                })?;
                insert_entry(&mut entries, name, value)?;
            }
        }
    }
    if !saw_scripts {
        return Err(BuildInputsError::MissingScripts(
            project.to_string_lossy().into_owned(),
        ));
    }
    Ok(entries)
}
