//! Read-only share gate for the account tool store.
//!
//! PARITY: `scripts/tool_store_pins.py` @ a6d60ed (63 lines). The script
//! exits 0 only when a tool store already holds this checkout's pins, so
//! `run_tests.sh` may share the account store under a faked HOME. Every
//! tool `pm install` would provision here (cmd_install roots, developer
//! tools, defaults, the venv) must pass PM's own installed-at-the-pin
//! lookup with no exec-bit heal, and the recorded env must equal what this
//! checkout's package code records. A stale env makes `pm install`
//! re-record shared facts.json; a missing or non-executable binary (the
//! setup-hermes.sh uv copy included) sends setup into a re-stage whose
//! unlocked remove + publish races other runs. Read-only: no lock, no
//! install, no bytecode; any unreadable record means "do not share".
//!
//! Chosen name: `tool_store_pins` mirrors the upstream leaf
//! `scripts/tool_store_pins.py`; no file of that name exists under
//! `crates/hermes-tools/src/`, so no collision.
//!
//! Divergences (all at seams the script imports, never defines):
//! - PM package classes (`pm.registry.walk`, `package.binary`, and
//!   `package.env`) are caller-supplied data here ([`ToolPinCheck`]): the
//!   decision procedure, path/env/file checks, and strict-read rule are
//!   ported; the package catalogue itself lives in its own ledger row.
//! - `current_target()` comes from `pm.store`; the caller passes `target`
//!   and `current_target` so cross-target rows stay inert exactly as
//!   upstream (exec-bit applies only when they match).
//! - Executability uses mode bits on unix (`os.access(X_OK)` also weighs
//!   ACLs); on Windows any existing file counts, matching `os.name == "nt"`
//!   in `_heal_exec_bit`.
//! - Strict facts parsing never writes a `.corrupt` sidecar; it returns
//!   [`ShareCheckError::Unreadable`] and the caller treats it as
//!   "do not share".

use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};

/// Template token facts.json env values carry for the store root.
pub const STORE_TOKEN: &str = "{{store}}";

/// Read-only share-gate failure: any variant means "do not share".
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShareCheckError {
    /// facts.json cannot be read or parsed (strict mode).
    Unreadable(String),
}

impl fmt::Display for ShareCheckError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unreadable(path) => write!(f, "cannot read recorded package state: {path}"),
        }
    }
}

impl std::error::Error for ShareCheckError {}

/// One facts.json tool row (selected or history).
#[derive(Debug, Clone, PartialEq)]
pub struct FactRow {
    pub entry: String,
    pub version: String,
    pub env: serde_json::Value,
    pub target: Option<String>,
    pub artifacts: Option<Vec<String>>,
}

/// Upstream `_setup_uv`: `$store/uv-$version-$os-$arch/uv[.exe]`, where
/// `os-arch` is the first two `-`-separated components of the target.
pub fn setup_uv_path(store: &Path, target: &str, uv_version: &str) -> PathBuf {
    let mut parts = target.split('-');
    let os = parts.next().unwrap_or("");
    let arch = parts.next().unwrap_or("");
    let dir = format!("uv-{uv_version}-{os}-{arch}");
    let file = if os == "win32" { "uv.exe" } else { "uv" };
    store.join(dir).join(file)
}

/// Upstream success print: major.minor of the pinned python version, with
/// any `+build` suffix stripped. `None` when the pin is missing or empty.
pub fn pinned_python_minor(python_version: Option<&str>) -> Option<String> {
    let version = python_version?;
    let base = version.split('+').next()?;
    let mut parts = base.split('.');
    let major = parts.next()?;
    let minor = parts.next()?;
    if major.is_empty() || minor.is_empty() {
        return None;
    }
    Some(format!("{major}.{minor}"))
}

/// Upstream `Store.entry` / `Facts.refresh_digests` single-component rule:
/// a store entry name that is removed or published must be exactly one
/// path component.
pub fn is_valid_entry_name(name: &str) -> bool {
    if name.is_empty() || name == "." || name == ".." {
        return false;
    }
    if name.contains('/') || name.contains('\\') || name.contains(':') {
        return false;
    }
    Path::new(name).file_name().is_some_and(|f| f == name)
}

/// Upstream `pm.lock._resolve`: substitute the store root for
/// `{{store}}` in a recorded env mapping (string values and string lists).
pub fn resolve_env(env: &serde_json::Value, store_root: &str) -> serde_json::Value {
    match env {
        serde_json::Value::Object(map) => {
            let mut out = serde_json::Map::new();
            for (k, v) in map {
                let resolved = match v {
                    serde_json::Value::Array(items) => serde_json::Value::Array(
                        items
                            .iter()
                            .map(|item| match item {
                                serde_json::Value::String(s) => serde_json::Value::String(
                                    s.replace(STORE_TOKEN, store_root),
                                ),
                                other => other.clone(),
                            })
                            .collect(),
                    ),
                    serde_json::Value::String(s) => {
                        serde_json::Value::String(s.replace(STORE_TOKEN, store_root))
                    }
                    other => other.clone(),
                };
                out.insert(k.clone(), resolved);
            }
            serde_json::Value::Object(out)
        }
        other => other.clone(),
    }
}

/// Strict facts.json parse. Missing file reads as empty (upstream `_read`
/// returns empty on `FileNotFoundError` even in strict mode); any other
/// I/O error, invalid JSON, or schema/`packages` mismatch errors.
pub fn load_facts_strict(path: &Path) -> Result<BTreeMap<String, FactRow>, ShareCheckError> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(BTreeMap::new()),
        Err(_) => return Err(ShareCheckError::Unreadable(path.display().to_string())),
    };
    // Strip a UTF-8 BOM the same way `encoding="utf-8-sig"` does.
    let text = text.strip_prefix('\u{feff}').unwrap_or(text.as_str());
    let data: serde_json::Value =
        serde_json::from_str(text).map_err(|_| ShareCheckError::Unreadable(path.display().to_string()))?;
    let obj = data.as_object().ok_or_else(|| ShareCheckError::Unreadable(path.display().to_string()))?;
    if obj.get("schema").and_then(serde_json::Value::as_u64) != Some(1) {
        return Err(ShareCheckError::Unreadable(path.display().to_string()));
    }
    let packages = obj
        .get("packages")
        .and_then(serde_json::Value::as_object)
        .ok_or_else(|| ShareCheckError::Unreadable(path.display().to_string()))?;
    let mut out = BTreeMap::new();
    for (name, fact) in packages {
        let Some(fact) = fact.as_object() else { continue };
        let (Some(entry), Some(version)) = (
            fact.get("entry").and_then(serde_json::Value::as_str),
            fact.get("version").and_then(serde_json::Value::as_str),
        ) else {
            // State facts (`record_state`: venv stamp + extras) share this
            // file but own no store entry; they never satisfy a tool pin.
            continue;
        };
        if !is_valid_entry_name(entry) || version.is_empty() {
            return Err(ShareCheckError::Unreadable(path.display().to_string()));
        }
        out.insert(
            name.clone(),
            FactRow {
                entry: entry.to_string(),
                version: version.to_string(),
                env: fact.get("env").cloned().unwrap_or(serde_json::Value::Null),
                target: fact.get("target").and_then(serde_json::Value::as_str).map(str::to_string),
                artifacts: fact.get("artifacts").and_then(|v| {
                    v.as_array().map(|items| {
                        items.iter().filter_map(serde_json::Value::as_str).map(str::to_string).collect()
                    })
                }),
            },
        );
    }
    Ok(out)
}

/// All rows that may satisfy a pin: the selected row first. History rows
/// (`previous`) are out of scope for this gate — upstream shares only when
/// the selected row is at the pin — so only the top-level row is returned
/// when present.
pub fn selected_row<'a>(facts: &'a BTreeMap<String, FactRow>, name: &str) -> Option<&'a FactRow> {
    facts.get(name)
}

/// Upstream `Facts.installed`: the fact names an entry that exists, records
/// the expected version, and — when the lock pins artifacts — the exact
/// `(target, artifact shas)` identity. Legacy facts without
/// target/artifacts never satisfy an identity check.
pub fn installed_at_pin(
    row: &FactRow,
    store_root: &Path,
    expected_version: &str,
    expected_identity: Option<(&str, &[String])>,
) -> bool {
    if row.version != expected_version {
        return false;
    }
    if let Some((target, shas)) = expected_identity {
        let (Some(fact_target), Some(fact_shas)) = (row.target.as_deref(), row.artifacts.as_deref()) else {
            return false;
        };
        if fact_target != target || fact_shas != shas {
            return false;
        }
    }
    store_root.join(&row.entry).exists()
}

/// Read-only executability (`_heal_exec_bit` with `heal=False`): on Windows
/// any file counts; elsewhere the file must carry an exec bit. Never
/// chmods.
pub fn is_executable(path: &Path) -> bool {
    if !path.is_file() {
        return false;
    }
    #[cfg(windows)]
    {
        true
    }
    #[cfg(not(windows))]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(path).is_ok_and(|m| m.permissions().mode() & 0o111 != 0)
    }
}

/// A binary is usable read-only when it exists and — on the native target —
/// is executable. `None` (chromium-style discovered binary) needs no check.
pub fn binary_usable(binary: Option<&Path>, target: &str, current_target: &str) -> bool {
    match binary {
        None => true,
        Some(path) => {
            if !path.is_file() {
                return false;
            }
            if target == current_target && !is_executable(path) {
                return false;
            }
            true
        }
    }
}

/// Caller-supplied view of one tool pin: the lock's expectation plus the
/// facts row and filesystem observations the read-only gate may use. The
/// package catalogue (`binary`, `env`) is injected rather than imported.
pub struct ToolPinCheck<'a> {
    pub name: &'a str,
    pub lock_version: &'a str,
    /// `None` when the lock pins no artifacts for this target (nothing
    /// digest-bound to compare); otherwise the exact `(target, shas)`.
    pub lock_identity: Option<(&'a str, &'a [String])>,
    pub fact: Option<&'a FactRow>,
    /// `package.env(entry, target)`: what this checkout's code records.
    pub expected_env: serde_json::Value,
    /// `package.binary(entry, target)`: resolved binary, if the package has one.
    pub binary: Option<PathBuf>,
}

/// One tool's share verdict: `true` keeps checking, `false` refuses to share.
pub fn tool_pin_shareable(store_root: &Path, target: &str, current_target: &str, check: &ToolPinCheck<'_>) -> bool {
    let Some(row) = check.fact else { return false };
    if !installed_at_pin(row, store_root, check.lock_version, check.lock_identity) {
        return false;
    }
    if !binary_usable(check.binary.as_deref(), target, current_target) {
        return false;
    }
    resolve_env(&row.env, &store_root.to_string_lossy()) == check.expected_env
}

/// The setup-hermes.sh uv copy must exist and be executable (posix).
pub fn setup_uv_usable(path: &Path) -> bool {
    path.is_file() && is_executable(path)
}
