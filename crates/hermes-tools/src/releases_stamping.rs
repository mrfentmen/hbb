//! Release stamping for external package builders, ported from
//! `scripts/releases/stamping.py` @ a6d60ed (87 LOC).
//!
//! Python and npm package versions are inert source placeholders. Runtime
//! identity comes from `install-stamp.json`; this adapter exists only for
//! builders that require a native version in their own project metadata.
//!
//! `stamp` rewrites the three external builder inputs under `tree`:
//! `nix/hermes-agent.nix`, `apps/bootstrap-installer/src-tauri/tauri.conf.json`,
//! and `apps/bootstrap-installer/src-tauri/Cargo.toml`. Every other file the
//! upstream fixture tree contains (`hermes_cli/__init__.py`, `pyproject.toml`,
//! `uv.lock`, desktop `package.json`, `pnpm-lock.yaml`, installer
//! `package.json`/`Cargo.lock`) is left byte-identical.
//!
//! DOCUMENTED DIVERGENCES:
//! - `tomllib` is not vendored (no new dependency): the Cargo package version
//!   is read by scanning the `[package]` table for its `version = "..."` line
//!   instead of a full TOML parse. Quoted-string escapes inside that one value
//!   are not interpreted; upstream manifests use plain versions.
//! - Regexes run through the `regex` crate with `(?m)` for `re.MULTILINE`.
//!   Replacement strings are spliced literally, so `$` in `version` is never
//!   treated as a group reference (upstream versions never contain `$`).

use std::fs;
use std::path::{Path, PathBuf};

use regex::Regex;

/// Relative path of the nix builder input under `tree`.
pub const NIX_PACKAGE_REL: &str = "nix/hermes-agent.nix";
/// Relative path of the Tauri config under `tree`.
pub const TAURI_CONFIG_REL: &str = "apps/bootstrap-installer/src-tauri/tauri.conf.json";
/// Relative path of the installer Cargo manifest under `tree`.
pub const CARGO_MANIFEST_REL: &str = "apps/bootstrap-installer/src-tauri/Cargo.toml";

/// `nix/hermes-agent.nix` under `tree`.
pub fn nix_package_path(tree: &Path) -> PathBuf {
    tree.join(NIX_PACKAGE_REL)
}

/// `apps/bootstrap-installer/src-tauri` under `tree`.
pub fn installer_dir(tree: &Path) -> PathBuf {
    tree.join("apps/bootstrap-installer/src-tauri")
}

/// `tauri.conf.json` under `tree`.
pub fn tauri_config_path(tree: &Path) -> PathBuf {
    tree.join(TAURI_CONFIG_REL)
}

/// Installer `Cargo.toml` under `tree`.
pub fn cargo_manifest_path(tree: &Path) -> PathBuf {
    tree.join(CARGO_MANIFEST_REL)
}

/// Failures from stamping or bootstrap validation.
#[derive(Debug, thiserror::Error)]
pub enum StampError {
    /// Filesystem failure reading or writing a builder input.
    #[error("stamping I/O for {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    /// A builder input is not valid UTF-8 (upstream `utf-8-sig` decode error).
    #[error("stamping input {path} is not valid UTF-8")]
    InvalidUtf8 { path: PathBuf },
    /// `tauri.conf.json` does not parse as JSON.
    #[error("tauri config {path} is not valid JSON: {source}")]
    InvalidJson {
        path: PathBuf,
        #[source]
        source: serde_json::Error,
    },
    /// Installer inputs disagree with the stamped version.
    #[error("{message}")]
    BootstrapMismatch {
        message: String,
        expected: String,
        tauri: Option<String>,
        cargo: Option<String>,
    },
}

impl StampError {
    /// The `expected` version when this is a bootstrap mismatch.
    pub fn expected(&self) -> Option<&str> {
        match self {
            Self::BootstrapMismatch { expected, .. } => Some(expected),
            _ => None,
        }
    }
}

fn read_existing(path: &Path) -> Result<Option<Vec<u8>>, StampError> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(source) => Err(StampError::Io {
            path: path.to_path_buf(),
            source,
        }),
    }
}

fn decode_normalized(path: &Path, raw: &[u8]) -> Result<(String, &'static str), StampError> {
    let newline = if raw.windows(2).any(|w| w == b"\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let bytes = raw.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(raw);
    let text = std::str::from_utf8(bytes).map_err(|_| StampError::InvalidUtf8 {
        path: path.to_path_buf(),
    })?;
    Ok((text.replace("\r\n", "\n"), newline))
}

fn encode_normalized(text: &str, newline: &str) -> Vec<u8> {
    if newline == "\r\n" {
        text.replace('\n', "\r\n").into_bytes()
    } else {
        text.as_bytes().to_vec()
    }
}

/// Rewrite the first regex match in `path`, preserving the file's newline
/// style and dropping any UTF-8 BOM (upstream `utf-8-sig` round-trip writes
/// plain UTF-8). Returns `true` when the file exists (upstream `_rewrite`
/// reports `True` for every existing file, even when the pattern matches
/// nothing, and always rewrites the bytes).
fn rewrite_first_with(
    path: &Path,
    re: &Regex,
    mut replacement: impl FnMut(&regex::Captures<'_>) -> String,
) -> Result<bool, StampError> {
    let Some(raw) = read_existing(path)? else {
        return Ok(false);
    };
    let (normalized, newline) = decode_normalized(path, &raw)?;
    let updated = re.replacen(&normalized, 1, replacement).into_owned();
    let out = encode_normalized(&updated, newline);
    fs::write(path, out).map_err(|source| StampError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    Ok(true)
}

fn rewrite_first(path: &Path, re: &Regex, replacement: &str) -> Result<bool, StampError> {
    rewrite_first_with(path, re, |_| replacement.to_string())
}

/// Pure-text form of the nix rewrite: first
/// `  version ? "...",` line becomes `  version ? "<version>",`.
pub fn stamp_nix_text(text: &str, version: &str) -> String {
    let re = Regex::new("(?m)^  version \\? \"[^\"]+\",").expect("nix pattern compiles");
    re.replacen(text, 1, |_: &regex::Captures<'_>| {
        format!("  version ? \"{version}\",")
    })
    .into_owned()
}

/// Pure-text form of the Tauri rewrite: first `"version": "..."` value
/// becomes `"version": "<version>"`, keeping the key prefix verbatim.
pub fn stamp_tauri_text(text: &str, version: &str) -> String {
    let re = Regex::new("(\"version\"\\s*:\\s*)\"[^\"]+\"").expect("tauri pattern compiles");
    re.replacen(text, 1, |caps: &regex::Captures<'_>| {
        format!("{}\"{version}\"", &caps[1])
    })
    .into_owned()
}

/// Pure-text form of the installer Cargo rewrite: first
/// `version = "..."` line becomes `version = "<version>"`.
pub fn stamp_cargo_text(text: &str, version: &str) -> String {
    let re = Regex::new("(?m)^version\\s*=\\s*\"[^\"]+\"").expect("cargo pattern compiles");
    re.replacen(text, 1, |_: &regex::Captures<'_>| {
        format!("version = \"{version}\"")
    })
    .into_owned()
}

/// Extract the top-level `"version"` string from Tauri config text.
pub fn tauri_version_of(text: &str) -> Option<String> {
    let value: serde_json::Value = serde_json::from_str(text).ok()?;
    value.get("version")?.as_str().map(str::to_string)
}

/// Extract the `[package] version` string from Cargo manifest text by
/// scanning the `[package]` table. See module docs for the divergence.
pub fn cargo_package_version_of(text: &str) -> Option<String> {
    let normalized = text.replace("\r\n", "\n");
    let mut in_package = false;
    for line in normalized.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            in_package = trimmed == "[package]";
            continue;
        }
        if !in_package {
            continue;
        }
        let Some(stripped) = trimmed.strip_prefix("version") else {
            continue;
        };
        let stripped = stripped.trim_start();
        let Some(rest) = stripped.strip_prefix('=') else {
            continue;
        };
        let rest = rest.trim_start();
        if !rest.starts_with('"') {
            return None;
        }
        let end = rest[1..].find('"')?;
        return Some(rest[1..1 + end].to_string());
    }
    None
}

fn read_text_normalized(path: &Path) -> Result<String, StampError> {
    let raw = fs::read(path).map_err(|source| StampError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    let bytes = raw.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&raw);
    let text = std::str::from_utf8(bytes).map_err(|_| StampError::InvalidUtf8 {
        path: path.to_path_buf(),
    })?;
    Ok(text.replace("\r\n", "\n"))
}

/// Rewrite external builder version inputs under `tree`, returning the paths
/// that existed (and were therefore rewritten). Mirrors upstream `stamp`.
pub fn stamp(tree: &Path, version: &str) -> Result<Vec<PathBuf>, StampError> {
    let mut written = Vec::new();

    let nix = nix_package_path(tree);
    let nix_re = Regex::new("(?m)^  version \\? \"[^\"]+\",").expect("nix pattern compiles");
    let nix_replacement = format!("  version ? \"{version}\",");
    if rewrite_first(&nix, &nix_re, nix_replacement.as_str())? {
        written.push(nix);
    }

    let tauri = tauri_config_path(tree);
    let tauri_re =
        Regex::new("(\"version\"\\s*:\\s*)\"[^\"]+\"").expect("tauri pattern compiles");
    if rewrite_first_with(&tauri, &tauri_re, |caps: &regex::Captures<'_>| {
        format!("{}\"{version}\"", &caps[1])
    })? {
        written.push(tauri);
    }

    let cargo = cargo_manifest_path(tree);
    let cargo_re =
        Regex::new("(?m)^version\\s*=\\s*\"[^\"]+\"").expect("cargo pattern compiles");
    let cargo_replacement = format!("version = \"{version}\"");
    if rewrite_first(&cargo, &cargo_re, cargo_replacement.as_str())? {
        written.push(cargo);
    }

    if installer_dir(tree).is_dir() {
        validate_bootstrap_version(tree, version)?;
    }
    Ok(written)
}

/// Check that the installer inputs agree with `version`. Mirrors upstream
/// `validate_bootstrap_version`, including the `ValueError` message shape.
pub fn validate_bootstrap_version(tree: &Path, version: &str) -> Result<(), StampError> {
    let tauri_path = tauri_config_path(tree);
    let cargo_path = cargo_manifest_path(tree);

    let tauri_raw = fs::read(&tauri_path).map_err(|source| StampError::Io {
        path: tauri_path.clone(),
        source,
    })?;
    let tauri_bytes = tauri_raw
        .strip_prefix(&[0xEF, 0xBB, 0xBF])
        .unwrap_or(&tauri_raw);
    let tauri_text =
        std::str::from_utf8(tauri_bytes).map_err(|_| StampError::InvalidUtf8 {
            path: tauri_path.clone(),
        })?;
    let tauri_value: serde_json::Value =
        serde_json::from_str(tauri_text).map_err(|source| StampError::InvalidJson {
            path: tauri_path.clone(),
            source,
        })?;
    let tauri = tauri_value
        .get("version")
        .and_then(|v| v.as_str())
        .map(str::to_string);

    let cargo_text = read_text_normalized(&cargo_path)?;
    let cargo = cargo_package_version_of(&cargo_text);

    let mut mismatches: Vec<(&str, Option<String>)> = Vec::new();
    if tauri.as_deref() != Some(version) {
        mismatches.push(("Tauri config", tauri.clone()));
    }
    if cargo.as_deref() != Some(version) {
        mismatches.push(("Cargo package", cargo.clone()));
    }
    if mismatches.is_empty() {
        return Ok(());
    }
    let rendered: Vec<String> = mismatches
        .iter()
        .map(|(name, value)| match value {
            Some(v) => format!("'{name}': '{v}'"),
            None => format!("'{name}': None"),
        })
        .collect();
    Err(StampError::BootstrapMismatch {
        message: format!(
            "Bootstrap installer version differs from {version}: {{{}}}",
            rendered.join(", ")
        ),
        expected: version.to_string(),
        tauri,
        cargo,
    })
}
