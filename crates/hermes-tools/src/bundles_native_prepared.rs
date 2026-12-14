//! Job-local native preparation admission; never a portable environment cache.
//!
//! PARITY: `scripts/bundles/native_prepared.py` @ a6d60ed (whole module,
//! 156 lines). `AgentInputs`/`RESOURCE_ENV`/`validate_frontends` mirror
//! `scripts/build/inputs.py` @ a6d60ed (only the surface `native_prepared`
//! imports: the dataclass fields, `from_dict`, `validate`; `project_entries`
//! and `dependency_site` belong to the build pipeline, not this key).
//! `current_target` mirrors `pm/store.py` @ a6d60ed; `is_junction` mirrors
//! `pm/filesystem.py` @ a6d60ed; the non-blocking lock mirrors
//! `hermes_cli/runtime_state.py::_lock` (`pm.filesystem.lock_fd`) and the
//! atomic write mirrors `_atomic_bytes` (`pm.filesystem.durable_write_bytes`).
//!
//! DOCUMENTED DIVERGENCES (names match the upstream symbols):
//! - `publish_prepared`/`load_prepared` take `lock_digest` explicitly.
//!   Upstream hashes `pm/paths.lockfile_path()` (`pm/lock.json` beside the
//!   `pm` package); this workspace ships no `pm` tree, so the caller
//!   supplies the lock bytes' digest (`sha256_hex` over the lock table the
//!   preparing process pinned). Strength is unchanged: a mismatched digest
//!   still fails closed with `native preparation identity changed`.
//! - `load_prepared_with_target` is the seam for the monkeypatched
//!   `current_target` in
//!   `tests/scripts/test_bundle_native.py::test_native_prepared_validates_windows_archive`.
//!   `load_prepared` calls the real [`current_target`].
//! - `is_junction` returns false off Windows exactly like upstream
//!   (`os.name != "nt"`). On Windows only symlinks are detected via std;
//!   reparse-tag reads need Win32 calls this crate does not take.
//! - The preparation lock is enforced with `flock(LOCK_EX|LOCK_NB)` on
//!   Unix. Off Unix the symlink/escape checks still run but the lock is
//!   advisory-only (held open, not kernel-enforced).
//! - Progress lines go to stdout via `println!`, matching upstream
//!   `print(..., flush=True)`.
//! - Python `json.dumps(..., sort_keys=True)` byte shape (separators
//!   `(", ", ": ")`, `ensure_ascii`) is replicated in
//!   `sorted_json_object` so [`source_digest`] matches upstream digests.
//! - `tomllib` is stdlib upstream; the minimal `[project]` reader here
//!   parses `name`/`version` string values only, which is all
//!   [`source_digest`] needs. Anything else surfaces as an error, never a
//!   guess.

use std::collections::BTreeMap;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};

use regex::Regex;
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

/// `scripts/build/inputs.py::RESOURCE_ENV` @ a6d60ed, in upstream order.
pub const RESOURCE_ENV: [(&str, &str); 5] = [
    ("skills", "HERMES_BUNDLED_SKILLS"),
    ("optional-skills", "HERMES_OPTIONAL_SKILLS"),
    ("plugins", "HERMES_BUNDLED_PLUGINS"),
    ("locales", "HERMES_BUNDLED_LOCALES"),
    ("optional-mcps", "HERMES_OPTIONAL_MCPS"),
];

/// Frontend names admitted by `validate_frontends`.
pub const FRONTEND_NAMES: [&str; 3] = ["tui", "web", "webapp"];

/// Upstream failure. Messages mirror the upstream `ValueError` text so
/// `load_prepared` can wrap them exactly.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct NativePreparedError(pub String);

impl NativePreparedError {
    fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

fn fail<T>(message: impl Into<String>) -> Result<T, NativePreparedError> {
    Err(NativePreparedError::new(message))
}

/// `scripts/build/inputs.py::AgentInputs` @ a6d60ed.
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
    pub ref_: Option<String>,
    pub stamp: Option<PathBuf>,
    pub features: Option<PathBuf>,
    pub env: BTreeMap<String, String>,
}

fn path_field(data: &Map<String, Value>, key: &str) -> Result<Option<PathBuf>, NativePreparedError> {
    match data.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(PathBuf::from(s))),
        Some(other) => fail(format!("agent input {key} must be a path, got {other}")),
    }
}

fn required_path(data: &Map<String, Value>, key: &str) -> Result<PathBuf, NativePreparedError> {
    match path_field(data, key)? {
        Some(path) => Ok(path),
        None => fail(format!("agent input {key} is required")),
    }
}

/// `scripts/build/inputs.py::AgentInputs` methods @ a6d60ed.
impl AgentInputs {
    /// `AgentInputs.from_dict`; unknown keys fail like upstream.
    pub fn from_dict(data: &Map<String, Value>) -> Result<Self, NativePreparedError> {
        const KNOWN: [&str; 17] = [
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
        let mut unknown: Vec<&String> = data.keys().filter(|k| !KNOWN.contains(&k.as_str())).collect();
        unknown.sort();
        if !unknown.is_empty() {
            let names: Vec<&str> = unknown.iter().map(|s| s.as_str()).collect();
            return fail(format!("unknown agent inputs: {}", names.join(", ")));
        }
        let mut resources = BTreeMap::new();
        if let Some(Value::Object(map)) = data.get("resources") {
            for (name, path) in map {
                match path {
                    Value::String(s) => {
                        resources.insert(name.clone(), PathBuf::from(s));
                    }
                    _ => return fail(format!("agent input resources[{name}] must be a path")),
                }
            }
        }
        let mut frontends = BTreeMap::new();
        if let Some(Value::Object(map)) = data.get("frontends") {
            for (name, path) in map {
                match path {
                    Value::String(s) => {
                        frontends.insert(name.clone(), PathBuf::from(s));
                    }
                    _ => return fail(format!("agent input frontends[{name}] must be a path")),
                }
            }
        }
        let mut env = BTreeMap::new();
        if let Some(Value::Object(map)) = data.get("env") {
            for (name, value) in map {
                match value {
                    Value::String(s) => {
                        env.insert(name.clone(), s.clone());
                    }
                    _ => return fail(format!("agent input env[{name}] must be a string")),
                }
            }
        }
        let ref_ = match data.get("ref") {
            None | Some(Value::Null) => None,
            Some(Value::String(s)) => Some(s.clone()),
            Some(_) => return fail("agent input ref must be a string"),
        };
        Ok(Self {
            project: required_path(data, "project")?,
            code: required_path(data, "code")?,
            repo: data.get("repo").map_or_else(String::new, |v| v.as_str().unwrap_or("").to_string()),
            placement: data
                .get("placement")
                .map_or_else(String::new, |v| v.as_str().unwrap_or("").to_string()),
            target: data.get("target").map_or_else(String::new, |v| v.as_str().unwrap_or("").to_string()),
            python: required_path(data, "python")?,
            site_packages: required_path(data, "site_packages")?,
            environment: required_path(data, "environment")?,
            pm_runtime: required_path(data, "pm_runtime")?,
            bin_dir: data
                .get("bin_dir")
                .and_then(|v| v.as_str())
                .unwrap_or("bin")
                .to_string(),
            tools: path_field(data, "tools")?,
            command_dir: path_field(data, "command_dir")?,
            resources,
            frontends,
            ref_,
            stamp: path_field(data, "stamp")?,
            features: path_field(data, "features")?,
            env,
        })
    }

    /// `dataclasses.asdict`, in field order, with paths as strings.
    pub fn to_json(&self) -> Map<String, Value> {
        let mut out = Map::new();
        let mut path = |key: &str, value: &Path| {
            out.insert(key.to_string(), Value::String(value.to_string_lossy().into_owned()));
        };
        let mut opt_path = |key: &str, value: &Option<PathBuf>, out: &mut Map<String, Value>| {
            out.insert(
                key.to_string(),
                value.as_ref().map_or(Value::Null, |p| {
                    Value::String(p.to_string_lossy().into_owned())
                }),
            );
        };
        path("project", &self.project);
        path("code", &self.code);
        out.insert("repo".to_string(), Value::String(self.repo.clone()));
        out.insert("placement".to_string(), Value::String(self.placement.clone()));
        out.insert("target".to_string(), Value::String(self.target.clone()));
        path("python", &self.python);
        path("site_packages", &self.site_packages);
        path("environment", &self.environment);
        path("pm_runtime", &self.pm_runtime);
        out.insert("bin_dir".to_string(), Value::String(self.bin_dir.clone()));
        opt_path("tools", &self.tools, &mut out);
        opt_path("command_dir", &self.command_dir, &mut out);
        out.insert(
            "resources".to_string(),
            Value::Object(
                self.resources
                    .iter()
                    .map(|(k, v)| (k.clone(), Value::String(v.to_string_lossy().into_owned())))
                    .collect(),
            ),
        );
        out.insert(
            "frontends".to_string(),
            Value::Object(
                self.frontends
                    .iter()
                    .map(|(k, v)| (k.clone(), Value::String(v.to_string_lossy().into_owned())))
                    .collect(),
            ),
        );
        out.insert(
            "ref".to_string(),
            self.ref_.clone().map_or(Value::Null, Value::String),
        );
        opt_path("stamp", &self.stamp, &mut out);
        opt_path("features", &self.features, &mut out);
        out.insert(
            "env".to_string(),
            Value::Object(
                self.env.iter().map(|(k, v)| (k.clone(), Value::String(v.clone()))).collect(),
            ),
        );
        out
    }

    /// `AgentInputs.validate`; `FileNotFoundError` maps to the same error
    /// type with the upstream message.
    pub fn validate(&self, out: &Path) -> Result<(), NativePreparedError> {
        let target_re = Regex::new(
            r"^(?:(?:linux|darwin|win32)-(?:x64|arm64)|linux-(?:x64|arm64)-musl|linux-arm64-bionic)$",
        )
        .expect("target regex");
        if !target_re.is_match(&self.target) {
            return fail(format!("unsupported target: {}", self.target));
        }
        if !["contained", "fixed", "references"].contains(&self.placement.as_str()) {
            return fail(format!("unknown placement: {}", self.placement));
        }
        if Path::new(&self.repo).is_absolute()
            || Path::new(&self.repo).components().any(|c| c.as_os_str() == "..")
        {
            return fail("repo must be an output-relative path");
        }
        let bin_re = Regex::new(r"^[A-Za-z0-9_-]+$").expect("bin_dir regex");
        if !bin_re.is_match(&self.bin_dir) {
            return fail("bin_dir must be one output-relative directory");
        }
        if self.resources.keys().any(|k| !RESOURCE_ENV.iter().any(|(n, _)| n == k)) {
            return fail("unknown resource names");
        }
        if self.frontends.keys().any(|k| !FRONTEND_NAMES.contains(&k.as_str())) {
            return fail("unknown frontend names");
        }
        let mut paths: Vec<&Path> = vec![
            &self.project,
            &self.code,
            &self.python,
            &self.site_packages,
            &self.environment,
            &self.pm_runtime,
        ];
        paths.extend(self.resources.values().map(PathBuf::as_path));
        paths.extend(self.frontends.values().map(PathBuf::as_path));
        for extra in [&self.tools, &self.command_dir, &self.stamp, &self.features] {
            if let Some(path) = extra {
                paths.push(path.as_path());
            }
        }
        for path in &paths {
            if !path.is_absolute() {
                return fail(format!("input path must be absolute: {}", path.display()));
            }
            if !path.exists() {
                return fail(format!("required agent input missing: {}", path.display()));
            }
        }
        for path in [&self.project, &self.python] {
            if !path.is_file() {
                return fail(format!("expected a file: {}", path.display()));
            }
        }
        for path in [&self.code, &self.site_packages, &self.environment, &self.pm_runtime] {
            if !path.is_dir() {
                return fail(format!("expected a directory: {}", path.display()));
            }
        }
        let marker_text = std::fs::read_to_string(self.pm_runtime.join("pm-runtime.json"))
            .map_err(|_| NativePreparedError::new("prepared PM runtime is incomplete"))?;
        let marker_text = marker_text.strip_prefix('\u{feff}').unwrap_or(&marker_text);
        let marker: Value =
            serde_json::from_str(marker_text).map_err(|_| NativePreparedError::new("prepared PM runtime is incomplete"))?;
        let pm_python = marker.get("python").and_then(|v| v.as_str()).unwrap_or("");
        let pm_site = marker.get("sitePackages").and_then(|v| v.as_str()).unwrap_or("");
        if !self.pm_runtime.join(pm_python).is_file() || !self.pm_runtime.join(pm_site).is_dir() {
            return fail("prepared PM runtime is incomplete");
        }
        if let Some(stamp) = &self.stamp {
            let stamp_text =
                std::fs::read_to_string(stamp).map_err(|e| NativePreparedError::new(e.to_string()))?;
            let stamp_text = stamp_text.strip_prefix('\u{feff}').unwrap_or(&stamp_text);
            let stamp_json: Value =
                serde_json::from_str(stamp_text).map_err(|e| NativePreparedError::new(e.to_string()))?;
            let distribution = stamp_json.get("distribution").and_then(|v| v.as_str()).unwrap_or("");
            let expected_runtime = self.pm_runtime.to_string_lossy().into_owned();
            if (distribution == "nix" || distribution == "docker")
                && stamp_json.get("pmRuntime").and_then(|v| v.as_str()) != Some(expected_runtime.as_str())
            {
                return fail("install stamp must reference the supplied independent PM runtime");
            }
        }
        if self.placement == "contained" {
            let mut contained: Vec<&Path> = vec![
                self.python.as_path(),
                self.site_packages.as_path(),
                self.environment.as_path(),
                self.pm_runtime.as_path(),
            ];
            if let Some(tools) = &self.tools {
                contained.push(tools.as_path());
            }
            for path in contained {
                let resolved = std::fs::canonicalize(path)
                    .map_err(|_| NativePreparedError::new(format!("missing or escaped prepared path: {}", path.display())))?;
                let out_resolved = std::fs::canonicalize(out).map_err(|_| {
                    NativePreparedError::new(format!("missing or escaped prepared path: {}", path.display()))
                })?;
                if !resolved.starts_with(&out_resolved) {
                    return fail(format!("contained input must be prepared inside output: {}", path.display()));
                }
            }
        }
        if self.placement == "references" && self.command_dir.is_none() {
            return fail("referenced placement requires command_dir");
        }
        validate_frontends(&self.frontends)
    }
}

/// `scripts/build/inputs.py::validate_frontends` @ a6d60ed.
pub fn validate_frontends(frontends: &BTreeMap<String, PathBuf>) -> Result<(), NativePreparedError> {
    for (name, path) in frontends {
        let required: &[&str] = if name == "tui" {
            &["dist/entry.js", "package.json"]
        } else {
            &["index.html"]
        };
        for entry in required {
            if !path.join(entry).is_file() {
                return fail(format!("required agent input missing: {}", path.join(entry).display()));
            }
        }
    }
    Ok(())
}

/// sha256 hex of bytes.
pub fn sha256_hex(data: &[u8]) -> String {
    let digest = Sha256::digest(data);
    let mut out = String::with_capacity(64);
    for byte in digest {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

/// `pm/filesystem.py::is_junction` @ a6d60ed: false off Windows; a path
/// that cannot be stat'ed is not a junction.
pub fn is_junction(path: &Path) -> bool {
    if cfg!(not(windows)) {
        return false;
    }
    match path.symlink_metadata() {
        Ok(meta) => meta.file_type().is_symlink(),
        Err(_) => false,
    }
}

fn is_link(path: &Path) -> bool {
    if path.symlink_metadata().map(|m| m.file_type().is_symlink()).unwrap_or(false) {
        return true;
    }
    is_junction(path)
}

/// `prepared_path`: `out` with `.prepared.json` suffixed to its file name.
pub fn prepared_path(out: &Path) -> PathBuf {
    let name = out.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    out.with_file_name(format!("{name}.prepared.json"))
}

/// Held preparation lock. Dropping releases the `flock`.
pub struct PreparationGuard {
    _file: std::fs::File,
}

impl Drop for PreparationGuard {
    fn drop(&mut self) {
        #[cfg(unix)]
        {
            use std::os::unix::io::AsRawFd;
            // SAFETY: the file owns a valid descriptor until this guard drops.
            unsafe {
                libc::flock(self._file.as_raw_fd(), libc::LOCK_UN);
            }
        }
    }
}

/// `preparation_lock`: refuse symlinked output, then take the
/// non-blocking lock or fail with `native output is already in use`.
pub fn acquire_preparation_lock(out: &Path) -> Result<PreparationGuard, NativePreparedError> {
    let resolved = std::fs::canonicalize(out).unwrap_or_else(|_| out.to_path_buf());
    let absolute = out.is_absolute() && resolved == out;
    if !absolute {
        return fail(format!("symlinked native output: {}", out.display()));
    }
    for name in [
        "hermes-agent",
        "tools",
        "venv",
        "pm-runtime",
        "uv-cache",
        "uv-cache.hpkg",
        "bin",
        "enabled-features.json",
        "manifest.json",
    ] {
        let path = out.join(name);
        if is_link(&path) || (path.exists() && is_junction(&path)) {
            return fail(format!("symlinked native output: {}", path.display()));
        }
    }
    let lock_path = out.with_file_name(format!(
        "{}.prepare.lock",
        out.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
    ));
    let file = OpenOptions::new().read(true).write(true).create(true).truncate(false).open(&lock_path)
        .map_err(|e| NativePreparedError::new(format!("native output is already in use: {e}")))?;
    #[cfg(unix)]
    {
        use std::os::unix::io::AsRawFd;
        // SAFETY: the file owns a valid descriptor until the guard drops.
        let held = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0;
        if !held {
            return fail("native output is already in use");
        }
    }
    Ok(PreparationGuard { _file: file })
}

/// `_digest`: directory trees hash as trees, everything else as file bytes.
pub fn path_digest(path: &Path) -> Result<String, NativePreparedError> {
    if path.is_dir() {
        Ok(tree_digest(path))
    } else {
        let data =
            std::fs::read(path).map_err(|e| NativePreparedError::new(format!("{}: {e}", path.display())))?;
        Ok(sha256_hex(&data))
    }
}

/// Inert desktop metadata files, never payload (`pm/store.py::JUNK_NAMES`
/// plus `._` companions). Only regular non-executable files qualify: a
/// directory or executable carrying one of these names is payload.
fn is_os_metadata(path: &Path, meta: &std::fs::Metadata) -> bool {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    if name != ".DS_Store" && name != "Thumbs.db" && name != "desktop.ini" && name != ".localized" && !name.starts_with("._") {
        return false;
    }
    if !meta.file_type().is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if meta.permissions().mode() & 0o111 != 0 {
            return false;
        }
    }
    true
}

/// `pm/store.py::tree_digest` @ a6d60ed (`skip_metadata=True`): sha256 over
/// `relpath\0<content>` per entry, sorted by posix relpath. Symlinks and
/// junctions contribute their link text, never target bytes. `__pycache__`
/// directories are runtime state, not package bytes.
pub fn tree_digest(root: &Path) -> String {
    let mut files: Vec<(String, PathBuf)> = Vec::new();
    let mut stack: Vec<PathBuf> = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let entries: Vec<PathBuf> = std::fs::read_dir(&dir).map(|r| r.filter_map(|e| e.ok()).map(|e| e.path()).collect()).unwrap_or_default();
        for path in entries {
            let rel = path.strip_prefix(root).map(|r| r.to_string_lossy().replace('\\', "/")).unwrap_or_default();
            let meta = match path.symlink_metadata() {
                Ok(meta) => meta,
                Err(_) => continue,
            };
            if is_link(&path) {
                files.push((rel, path));
            } else if meta.file_type().is_dir() {
                if path.file_name().map(|n| n == "__pycache__").unwrap_or(false) {
                    continue;
                }
                stack.push(path);
            } else {
                if is_os_metadata(&path, &meta) {
                    continue;
                }
                files.push((rel, path));
            }
        }
    }
    files.sort_by(|a, b| a.0.cmp(&b.0));
    let mut hasher = Sha256::new();
    for (rel, path) in &files {
        hasher.update(rel.as_bytes());
        hasher.update(b"\0");
        if is_link(path) {
            if let Ok(target) = std::fs::read_link(path) {
                hasher.update(target.to_string_lossy().as_bytes());
            }
        } else if let Ok(data) = std::fs::read(path) {
            hasher.update(&data);
        }
    }
    let digest = hasher.finalize();
    let mut out = String::with_capacity(64);
    for byte in digest {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

fn normalize_dist_name(name: &str) -> String {
    let re = Regex::new(r"[-_.]+").expect("dist regex");
    re.replace_all(name, "_").into_owned()
}

/// Read `[project]` `name`/`version` from a `pyproject.toml` (BOM-tolerant).
/// Only string values are read; anything else is an error, never a guess.
fn read_project_name_version(pyproject: &Path) -> Result<(String, String), NativePreparedError> {
    let text = std::fs::read_to_string(pyproject)
        .map_err(|e| NativePreparedError::new(format!("{}: {e}", pyproject.display())))?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    let mut in_project = false;
    let mut name: Option<String> = None;
    let mut version: Option<String> = None;
    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.starts_with('[') {
            in_project = line == "[project]";
            continue;
        }
        if !in_project {
            continue;
        }
        let line = match line.find('#') {
            Some(index) => line[..index].trim(),
            None => line,
        };
        let (key, value) = match line.split_once('=') {
            Some(pair) => (pair.0.trim(), pair.1.trim()),
            None => continue,
        };
        if key != "name" && key != "version" {
            continue;
        }
        let value = value.strip_suffix(',').unwrap_or(value).trim();
        if (value.starts_with('"') && value.ends_with('"') && value.len() >= 2)
            || (value.starts_with('\'') && value.ends_with('\'') && value.len() >= 2)
        {
            let parsed = value[1..value.len() - 1].to_string();
            if key == "name" {
                name = Some(parsed);
            } else {
                version = Some(parsed);
            }
        }
    }
    match (name, version) {
        (Some(name), Some(version)) => Ok((name, version)),
        _ => fail(format!("pyproject has no [project] name/version: {}", pyproject.display())),
    }
}

/// `json.dumps(files, sort_keys=True)`: separators `(", ", ": ")`,
/// `ensure_ascii`. Key order comes from the `BTreeMap` (byte order, which
/// matches code-point order for UTF-8).
fn sorted_json_object(files: &BTreeMap<String, String>) -> String {
    let mut out = String::from("{");
    for (index, (key, value)) in files.iter().enumerate() {
        if index > 0 {
            out.push_str(", ");
        }
        out.push('"');
        out.push_str(&json_escape_ascii(key));
        out.push_str("\": \"");
        out.push_str(&json_escape_ascii(value));
        out.push('"');
    }
    out.push('}');
    out
}

fn json_escape_ascii(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0c}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 || (c as u32) > 0x7e => {
                let value = c as u32;
                if value > 0xffff {
                    let v = value - 0x10000;
                    out.push_str(&format!("\\u{:04x}\\u{:04x}", 0xd800 + (v >> 10), 0xdc00 + (v & 0x3ff)));
                } else {
                    out.push_str(&format!("\\u{value:04x}"));
                }
            }
            c => out.push(c),
        }
    }
    out
}

/// `_source_digest`: the admitted source tree, ignoring only
/// assembly-owned products (`install-stamp.json`, built frontend dists,
/// the versioned `.dist-info`). `__pycache__` is runtime state.
pub fn source_digest(code: &Path) -> Result<String, NativePreparedError> {
    let (name, version) = read_project_name_version(&code.join("pyproject.toml"))?;
    let dist = normalize_dist_name(&name);
    let generated = [
        "install-stamp.json".to_string(),
        "hermes_cli/tui_dist".to_string(),
        "hermes_cli/web_dist".to_string(),
        "apps/desktop/dist-webapp".to_string(),
        format!("{dist}-{version}.dist-info"),
    ];
    let mut files: BTreeMap<String, String> = BTreeMap::new();
    let mut stack: Vec<PathBuf> = vec![code.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let entries: Vec<PathBuf> = std::fs::read_dir(&dir).map(|r| r.filter_map(|e| e.ok()).map(|e| e.path()).collect()).unwrap_or_default();
        for path in entries {
            let rel = path.strip_prefix(code).map(|r| r.to_string_lossy().replace('\\', "/")).unwrap_or_default();
            if is_link(&path) {
                let target = std::fs::read_link(&path)
                    .map_err(|e| NativePreparedError::new(format!("{}: {e}", path.display())))?;
                files.insert(rel, target.to_string_lossy().into_owned());
                continue;
            }
            let meta = match path.symlink_metadata() {
                Ok(meta) => meta,
                Err(_) => continue,
            };
            if meta.file_type().is_dir() {
                if path.file_name().map(|n| n == "__pycache__").unwrap_or(false) {
                    continue;
                }
                if generated.contains(&rel) {
                    continue;
                }
                stack.push(path);
            } else {
                if generated.contains(&rel) {
                    continue;
                }
                let data = std::fs::read(&path)
                    .map_err(|e| NativePreparedError::new(format!("{}: {e}", path.display())))?;
                files.insert(rel, sha256_hex(&data));
            }
        }
    }
    Ok(sha256_hex(sorted_json_object(&files).as_bytes()))
}

/// `_owned`: absolute, existing, and resolving inside `out`.
pub fn owned(path: &Path, out: &Path) -> Result<(), NativePreparedError> {
    if !path.is_absolute() || !path.exists() {
        return fail(format!("missing or escaped prepared path: {}", path.display()));
    }
    let resolved = std::fs::canonicalize(path)
        .map_err(|_| NativePreparedError::new(format!("missing or escaped prepared path: {}", path.display())))?;
    let out_resolved = std::fs::canonicalize(out)
        .map_err(|_| NativePreparedError::new(format!("missing or escaped prepared path: {}", path.display())))?;
    if !resolved.starts_with(&out_resolved) {
        return fail(format!("missing or escaped prepared path: {}", path.display()));
    }
    Ok(())
}

fn walk_entries(path: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack: Vec<PathBuf> = vec![path.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let entries: Vec<PathBuf> = std::fs::read_dir(&dir).map(|r| r.filter_map(|e| e.ok()).map(|e| e.path()).collect()).unwrap_or_default();
        for entry in entries {
            let is_dir = entry.symlink_metadata().map(|m| m.file_type().is_dir() && !m.file_type().is_symlink()).unwrap_or(false);
            out.push(entry.clone());
            if is_dir && !is_junction(&entry) {
                stack.push(entry);
            }
        }
    }
    out
}

/// `_check_links`: every symlink or junction under `path` must itself be
/// owned by `out`, so no admitted entry escapes the payload.
pub fn check_links(path: &Path, out: &Path) -> Result<(), NativePreparedError> {
    for entry in walk_entries(path) {
        if is_link(&entry) || is_junction(&entry) {
            owned(&entry, out)?;
        }
    }
    Ok(())
}

/// `_input_paths`: the exact contained layout preparation admits.
pub fn input_paths(inputs: &AgentInputs, out: &Path) -> Result<Vec<PathBuf>, NativePreparedError> {
    let expected_code = out.join("hermes-agent");
    let expected_project = out.join("hermes-agent/pyproject.toml");
    let expected_tools = out.join("tools");
    let expected_environment = out.join("venv");
    let expected_pm_runtime = out.join("pm-runtime");
    let expected_features = out.join("enabled-features.json");
    let expected_resources: BTreeMap<String, PathBuf> = RESOURCE_ENV
        .iter()
        .map(|(name, _)| (name.to_string(), inputs.code.join(name)))
        .collect();
    let layout_ok = inputs.code == expected_code
        && inputs.project == expected_project
        && inputs.tools.as_ref() == Some(&expected_tools)
        && inputs.environment == expected_environment
        && inputs.pm_runtime == expected_pm_runtime
        && inputs.features.as_ref() == Some(&expected_features)
        && inputs.placement == "contained"
        && inputs.repo == "hermes-agent"
        && inputs.frontends.is_empty()
        && inputs.stamp.is_none()
        && inputs.command_dir.is_none()
        && inputs.env.is_empty()
        && inputs.resources == expected_resources
        && inputs.site_packages.starts_with(&inputs.environment);
    if !layout_ok {
        return fail("native prepared input layout changed");
    }
    let uv_cache: PathBuf;
    if inputs.target.starts_with("win32-") {
        uv_cache = out.join("uv-cache.hpkg");
        if !uv_cache.is_file() || out.join("uv-cache").exists() {
            return fail("Windows native preparation requires uv-cache.hpkg without loose uv-cache/");
        }
    } else {
        uv_cache = out.join("uv-cache");
        if !uv_cache.is_dir() || out.join("uv-cache.hpkg").exists() {
            return fail("POSIX native preparation requires loose uv-cache/ without uv-cache.hpkg");
        }
    }
    let paths = vec![
        inputs.code.clone(),
        inputs.tools.clone().unwrap_or_else(|| expected_tools.clone()),
        inputs.environment.clone(),
        inputs.pm_runtime.clone(),
        inputs.python.clone(),
        inputs.features.clone().unwrap_or_else(|| expected_features.clone()),
        uv_cache,
    ];
    let mut to_own: Vec<PathBuf> = vec![inputs.project.clone(), inputs.site_packages.clone()];
    to_own.extend(inputs.resources.values().cloned());
    to_own.extend(paths.clone());
    for path in &to_own {
        owned(path, out)?;
    }
    Ok(paths)
}

/// `pm/store.py::current_target` @ a6d60ed.
pub fn current_target() -> Result<String, String> {
    let arch = match std::env::consts::ARCH {
        "arm64" | "aarch64" => "arm64",
        "x86_64" | "amd64" | "x64" => "x64",
        other => return Err(format!("unsupported architecture: {other}")),
    };
    let os = std::env::consts::OS;
    if os == "windows" {
        return Ok(format!("win32-{arch}"));
    }
    if os == "macos" {
        return Ok(format!("darwin-{arch}"));
    }
    if cfg!(target_os = "android") {
        return Ok(format!("linux-{arch}-bionic"));
    }
    if is_musl_libc() {
        return Ok(format!("linux-{arch}-musl"));
    }
    Ok(format!("linux-{arch}"))
}

/// `pm/store.py::_native_linux_uses_musl` + `_is_musl_libc`: the native
/// userland's loader decides, not the bootstrap Python; `ld-musl-*` on
/// disk is the last resort.
fn is_musl_libc() -> bool {
    for candidate in [Path::new("/bin/sh"), Path::new("/bin/ls")] {
        match elf_loader_is_musl(candidate) {
            Some(uses_musl) => return uses_musl,
            None => continue,
        }
    }
    std::fs::read_dir("/lib").map(|entries| {
        entries.filter_map(|e| e.ok()).any(|e| {
            e.file_name().to_string_lossy().starts_with("ld-musl-") && e.file_name().to_string_lossy().ends_with(".so.1")
        })
    }).unwrap_or(false)
}

/// `pm/store.py::_elf_loader_is_musl`: read PT_INTERP straight from the
/// ELF program headers. `None` when the file is not an ELF or the loader
/// cannot be told.
fn elf_loader_is_musl(binary: &Path) -> Option<bool> {
    let data = std::fs::read(binary).ok()?;
    if data.len() < 16 || &data[0..4] != b"\x7fELF" {
        return None;
    }
    let class = data[4];
    let little = data[5] == 1;
    if data[5] != 1 && data[5] != 2 {
        return None;
    }
    let u16_at = |off: usize| {
        let b = [data[off], data[off + 1]];
        Some(if little { u16::from_le_bytes(b) } else { u16::from_be_bytes(b) })
    };
    let u32_at = |off: usize| {
        let b = [data[off], data[off + 1], data[off + 2], data[off + 3]];
        Some(if little { u32::from_le_bytes(b) } else { u32::from_be_bytes(b) })
    };
    let u64_at = |off: usize| {
        let mut b = [0u8; 8];
        b.copy_from_slice(data.get(off..off + 8)?);
        Some(if little { u64::from_le_bytes(b) } else { u64::from_be_bytes(b) })
    };
    let (table_offset, entry_size, count, offset_index, size_index): (u64, u64, u64, usize, usize) = if class == 1 {
        if data.len() < 52 { return None; }
        (u32_at(28)? as u64, u16_at(42)? as u64, u16_at(44)? as u64, 1, 4)
    } else if class == 2 {
        if data.len() < 64 { return None; }
        (u64_at(32)?, u16_at(54)? as u64, u16_at(56)? as u64, 2, 5)
    } else {
        return None;
    };
    let entry_bytes = if class == 1 { 32 } else { 56 };
    let file_size = data.len() as u64;
    if entry_size < entry_bytes || table_offset + entry_size * count > file_size {
        return None;
    }
    let word = |base: usize, index: usize| -> Option<u64> {
        if class == 1 { u32_at(base + index * 4).map(|v| v as u64) } else { u64_at(base + index * 8) }
    };
    for index in 0..count {
        let base = (table_offset + index * entry_size) as usize;
        if data.len() < base + entry_bytes as usize {
            return None;
        }
        if word(base, 0)? != 3 {
            continue;
        }
        let offset = word(base, offset_index)? as usize;
        let size = word(base, size_index)? as usize;
        if offset + size > data.len() {
            return None;
        }
        let loader = &data[offset..offset + size];
        let end = loader.iter().position(|&b| b == 0).unwrap_or(loader.len());
        let text = String::from_utf8_lossy(&loader[..end]);
        if text.contains("ld-musl-") {
            return Some(true);
        }
        if text.contains("ld-linux") {
            return Some(false);
        }
        return None;
    }
    None
}

/// `publish_prepared`: digest every admitted input, bind the record to
/// `lock_digest`, and atomically write `<out>.prepared.json`.
/// `lock_digest` is the sha256 of the lock table the preparing process
/// pinned (upstream: `_digest(lockfile_path())`).
pub fn publish_prepared(
    out: &Path,
    source: &Path,
    revision: &str,
    inputs: &AgentInputs,
    lock_digest: &str,
) -> Result<PathBuf, NativePreparedError> {
    inputs.validate(out)?;
    let paths = input_paths(inputs, out)?;
    let mut digests: BTreeMap<String, String> = BTreeMap::new();
    for path in &paths {
        owned(path, out)?;
        check_links(path, out)?;
        let rel = path.strip_prefix(out).map(|r| r.to_string_lossy().replace('\\', "/")).unwrap_or_default();
        let digest = if path == &inputs.code { source_digest(path)? } else { path_digest(path)? };
        digests.insert(rel, digest);
    }
    let mut data = Map::new();
    data.insert("schema".to_string(), Value::from(1));
    data.insert("out".to_string(), Value::String(out.to_string_lossy().into_owned()));
    data.insert("source".to_string(), Value::String(source.to_string_lossy().into_owned()));
    data.insert("revision".to_string(), Value::String(revision.to_string()));
    data.insert("lock".to_string(), Value::String(lock_digest.to_string()));
    data.insert("inputs".to_string(), Value::Object(inputs.to_json()));
    data.insert(
        "digests".to_string(),
        Value::Object(digests.iter().map(|(k, v)| (k.clone(), Value::String(v.clone()))).collect()),
    );
    let prepared = prepared_path(out);
    let mut text = serde_json::to_string_pretty(&Value::Object(data))
        .map_err(|e| NativePreparedError::new(e.to_string()))?;
    text.push('\n');
    atomic_write_bytes(&prepared, text.as_bytes())?;
    Ok(prepared)
}

fn atomic_write_bytes(path: &Path, data: &[u8]) -> Result<(), NativePreparedError> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| NativePreparedError::new(e.to_string()))?;
    }
    hermes_utils::atomic::atomic_write_bytes(path, data, None, true)
        .map_err(|e| NativePreparedError::new(e.to_string()))
}

/// `load_prepared` with the real [`current_target`].
pub fn load_prepared(prepared: &Path, lock_digest: &str) -> Result<AgentInputs, NativePreparedError> {
    let target = current_target().map_err(NativePreparedError::new)?;
    load_prepared_with_target(prepared, &target, lock_digest)
}

/// `load_prepared`: re-admit a prepared payload or fail closed. Every
/// failure surfaces as `invalid native preparation; run preparation
/// again: {cause}`, exactly like upstream.
pub fn load_prepared_with_target(
    prepared: &Path,
    target: &str,
    lock_digest: &str,
) -> Result<AgentInputs, NativePreparedError> {
    inner_load(prepared, target, lock_digest)
        .map_err(|e| NativePreparedError::new(format!("invalid native preparation; run preparation again: {}", e.0)))
}

fn inner_load(prepared: &Path, target: &str, lock_digest: &str) -> Result<AgentInputs, NativePreparedError> {
    if prepared.symlink_metadata().map(|m| m.file_type().is_symlink()).unwrap_or(false) {
        return fail("native preparation identity changed");
    }
    let text = std::fs::read_to_string(prepared)
        .map(|t| t.strip_prefix('\u{feff}').unwrap_or(&t).to_string())
        .map_err(|_| NativePreparedError::new("native preparation identity changed"))?;
    let data: Value = serde_json::from_str(&text).map_err(|_| NativePreparedError::new("native preparation identity changed"))?;
    let out = PathBuf::from(data.get("out").and_then(|v| v.as_str()).ok_or_else(|| NativePreparedError::new("native preparation identity changed"))?);
    let out_resolved = std::fs::canonicalize(&out)
        .map_err(|_| NativePreparedError::new("native preparation identity changed"))?;
    if out != out_resolved {
        return fail("native preparation identity changed");
    }
    if data.get("schema").and_then(|v| v.as_u64()) != Some(1) {
        return fail("native preparation identity changed");
    }
    if prepared != prepared_path(&out) {
        return fail("native preparation identity changed");
    }
    if data.get("lock").and_then(|v| v.as_str()) != Some(lock_digest) {
        return fail("native preparation identity changed");
    }
    let revision = data.get("revision").and_then(|v| v.as_str()).unwrap_or("");
    let revision_re = Regex::new(r"^[a-f0-9]{40}$").expect("revision regex");
    if !revision_re.is_match(revision) {
        return fail("native preparation identity changed");
    }
    let inputs_map = data.get("inputs").and_then(|v| v.as_object()).ok_or_else(|| NativePreparedError::new("native preparation identity changed"))?;
    let inputs = AgentInputs::from_dict(inputs_map)?;
    let has_ref = inputs.ref_.as_ref().map(|r| !r.is_empty()).unwrap_or(false);
    if inputs.target != target || !has_ref {
        return fail("native preparation target/ref changed");
    }
    inputs.validate(&out)?;
    let digests = data.get("digests").and_then(|v| v.as_object()).ok_or_else(|| NativePreparedError::new("native preparation inventory changed"))?;
    let required: Vec<String> = input_paths(&inputs, &out)?
        .iter()
        .map(|p| p.strip_prefix(&out).map(|r| r.to_string_lossy().replace('\\', "/")).unwrap_or_default())
        .collect();
    let mut required_sorted = required.clone();
    required_sorted.sort();
    let mut recorded: Vec<&String> = digests.keys().collect();
    recorded.sort();
    if required_sorted != recorded.iter().map(|s| s.to_string()).collect::<Vec<_>>() {
        return fail("native preparation inventory changed");
    }
    let total = digests.len();
    for (index, (name, expected)) in digests.iter().enumerate() {
        let progress = format!("payload verification [{}/{total}]: {name}", index + 1);
        println!("{progress} — checking paths and links");
        std::io::stdout().flush().ok();
        let path = out.join(name);
        owned(&path, &out)?;
        check_links(&path, &out)?;
        println!("{progress} — hashing files");
        std::io::stdout().flush().ok();
        let actual = if path == inputs.code { source_digest(&path)? } else { path_digest(&path)? };
        if Some(actual.as_str()) != expected.as_str() {
            return fail(format!("prepared bytes changed: {name}"));
        }
    }
    println!("payload verification complete");
    Ok(inputs)
}
