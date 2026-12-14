//! Termux wheelhouse cache manifest, ported from
//! `scripts/termux/wheelhouse_cache.py` @ a6d60ed (105 LOC).
//!
//! The manifest is the proof used to admit restored build output: `write_manifest`
//! records the input identity plus every `*.whl` hash under
//! `<payload>/wheelhouse`, and `is_usable` re-verifies each field before the
//! cached payload is trusted.
//!
//! DIVERGENCES:
//! - No CLI `main`; argument parsing lives in the Python script. This module
//!   exposes [`build_identity`], [`write_manifest`], [`is_usable`], and
//!   [`is_valid_commit`] (the `--commit` full-SHA gate) only.
//! - `index.json` is written with `serde_json::to_string_pretty` (2-space
//!   indent) plus a trailing newline, matching `json.dumps(indent=2) + "\n"`.
//!   Top-level `metadata` keys are emitted in sorted order; upstream preserves
//!   call order, but `is_usable` compares by value so ordering is unobserved.
//! - `is_usable` strips one leading UTF-8 BOM before parsing, matching the
//!   upstream `utf-8-sig` read.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{self, Read};
use std::path::Path;

use sha2::{Digest, Sha256};

/// Manifest schema version upstream writes and accepts.
pub const SCHEMA_VERSION: u64 = 2;

/// Repo-relative files hashed into the build identity, in upstream order.
pub const IDENTITY_FILES: [&str; 17] = [
    "uv.lock",
    "pyproject.toml",
    "pm/lock.json",
    "pm/termux_runtime_libs.json",
    "scripts/termux/build_config.sh",
    "scripts/termux/termux_build.sh",
    "scripts/termux/build_wheels.py",
    "scripts/termux/retag_wheel.py",
    "scripts/termux/python_linkage.py",
    "scripts/termux/wheelhouse_cache.py",
    "scripts/termux/build_environment.py",
    "pm/environment.py",
    "pm/build_operations.py",
    "pm/operations.py",
    "pm/pyproject.toml",
    "pm/uv.lock",
    "scripts/termux/termux-builder.Dockerfile",
];

/// Errors from [`build_identity`] I/O and [`write_manifest`].
#[derive(Debug, thiserror::Error)]
pub enum WheelhouseError {
    /// Upstream `ValueError("cannot cache an empty wheelhouse")`.
    #[error("cannot cache an empty wheelhouse")]
    EmptyWheelhouse,
    /// Filesystem failure reading inputs or writing the manifest.
    #[error("io: {0}")]
    Io(#[from] io::Error),
    /// `index.json` serialization failure.
    #[error("json: {0}")]
    Json(#[from] serde_json::Error),
}

/// SHA-256 hex of a file, matching `hashlib.file_digest(sha256).hexdigest()`.
pub fn sha256_file(path: &Path) -> io::Result<String> {
    let mut stream = fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 8192];
    loop {
        let n = stream.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let digest = hasher.finalize();
    let mut out = String::with_capacity(64);
    for byte in digest {
        out.push_str(&format!("{byte:02x}"));
    }
    Ok(out)
}

/// Identity map: `builder`, `platformTag`, `pythonAbi`, plus one SHA-256 entry
/// per [`IDENTITY_FILES`] path relative to `repo`.
pub fn build_identity(
    repo: &Path,
    builder: &str,
    platform_tag: &str,
    python_abi: &str,
) -> io::Result<BTreeMap<String, String>> {
    let mut identity = BTreeMap::new();
    identity.insert("builder".to_string(), builder.to_string());
    identity.insert("platformTag".to_string(), platform_tag.to_string());
    identity.insert("pythonAbi".to_string(), python_abi.to_string());
    for name in IDENTITY_FILES {
        identity.insert(name.to_string(), sha256_file(&repo.join(name))?);
    }
    Ok(identity)
}

/// `--commit` gate: exactly 40 lowercase hex chars (`[a-f0-9]{40}`).
pub fn is_valid_commit(commit: &str) -> bool {
    commit.len() == 40
        && commit
            .bytes()
            .all(|b| b.is_ascii_digit() || ('a'..=b'f').contains(&b))
}

/// Sorted `*.whl` file names directly under `<payload>/wheelhouse`.
fn wheel_names(payload: &Path) -> io::Result<Vec<String>> {
    let mut names = Vec::new();
    for entry in fs::read_dir(payload.join("wheelhouse"))? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.ends_with(".whl") {
            names.push(name);
        }
    }
    names.sort();
    Ok(names)
}

/// Write `<payload>/index.json` and `<payload>/SHA256SUMS`.
///
/// `metadata` carries the provenance extras upstream passes as `**metadata`
/// (e.g. `tag` or `commit`, plus `platformTag`/`pythonAbi`).
pub fn write_manifest(
    payload: &Path,
    identity: &BTreeMap<String, String>,
    metadata: &BTreeMap<String, String>,
) -> Result<(), WheelhouseError> {
    let wheels = wheel_names(payload)?;
    if wheels.is_empty() {
        return Err(WheelhouseError::EmptyWheelhouse);
    }
    let resolved = sha256_file(&payload.join(".work/resolved.txt"))?;
    let build_set = sha256_file(&payload.join(".work/build_set.txt"))?;
    let mut entries = Vec::with_capacity(wheels.len());
    for name in &wheels {
        entries.push((name.clone(), sha256_file(&payload.join("wheelhouse").join(name))?));
    }
    let mut index = serde_json::Map::new();
    for (key, value) in metadata {
        index.insert(
            key.clone(),
            serde_json::Value::String(value.clone()),
        );
    }
    index.insert(
        "schemaVersion".to_string(),
        serde_json::Value::from(SCHEMA_VERSION),
    );
    let inputs: serde_json::Map<String, serde_json::Value> = identity
        .iter()
        .map(|(k, v)| (k.clone(), serde_json::Value::String(v.clone())))
        .collect();
    index.insert("inputs".to_string(), serde_json::Value::Object(inputs));
    index.insert(
        "resolvedSha256".to_string(),
        serde_json::Value::String(resolved),
    );
    index.insert(
        "buildSetSha256".to_string(),
        serde_json::Value::String(build_set),
    );
    let wheels_json: Vec<serde_json::Value> = entries
        .iter()
        .map(|(name, sha)| {
            serde_json::json!({"name": name, "sha256": sha})
        })
        .collect();
    index.insert("wheels".to_string(), serde_json::Value::Array(wheels_json));
    let text = serde_json::to_string_pretty(&serde_json::Value::Object(index))? + "\n";
    fs::write(payload.join("index.json"), text)?;
    let mut sums = String::new();
    for (name, sha) in &entries {
        sums.push_str(&format!("{sha}  {name}\n"));
    }
    fs::write(payload.join("SHA256SUMS"), sums)?;
    Ok(())
}

/// Whether the cached payload at `payload` matches `identity`.
///
/// Mirrors upstream exactly: schema version, input identity, both `.work`
/// hashes, wheel-name set equality (non-empty, no duplicates), traversal
/// rejection, symlink rejection, and per-wheel hash equality. Any I/O, JSON,
/// or shape failure returns `false`.
pub fn is_usable(payload: &Path, identity: &BTreeMap<String, String>) -> bool {
    check_usable(payload, identity).unwrap_or(false)
}

fn check_usable(
    payload: &Path,
    identity: &BTreeMap<String, String>,
) -> Result<bool, ()> {
    let raw = fs::read_to_string(payload.join("index.json")).map_err(|_| ())?;
    let text = raw.strip_prefix('\u{FEFF}').unwrap_or(&raw);
    let index: serde_json::Value = serde_json::from_str(text).map_err(|_| ())?;
    let obj = index.as_object().ok_or(())?;
    if obj.get("schemaVersion").and_then(|v| v.as_u64()) != Some(SCHEMA_VERSION) {
        return Ok(false);
    }
    let inputs = obj.get("inputs").and_then(|v| v.as_object()).ok_or(())?;
    if inputs.len() != identity.len() {
        return Ok(false);
    }
    for (key, want) in identity {
        match inputs.get(key).and_then(|v| v.as_str()) {
            Some(got) if got == want => {}
            _ => return Ok(false),
        }
    }
    let resolved = sha256_file(&payload.join(".work/resolved.txt")).map_err(|_| ())?;
    if obj.get("resolvedSha256").and_then(|v| v.as_str()) != Some(resolved.as_str()) {
        return Ok(false);
    }
    let build_set = sha256_file(&payload.join(".work/build_set.txt")).map_err(|_| ())?;
    if obj.get("buildSetSha256").and_then(|v| v.as_str()) != Some(build_set.as_str()) {
        return Ok(false);
    }
    let wheels = obj.get("wheels").and_then(|v| v.as_array()).ok_or(())?;
    let mut names = Vec::with_capacity(wheels.len());
    for wheel in wheels {
        let entry = wheel.as_object().ok_or(())?;
        let name = entry
            .get("name")
            .and_then(|v| v.as_str())
            .ok_or(())?;
        entry.get("sha256").and_then(|v| v.as_str()).ok_or(())?;
        names.push(name.to_string());
    }
    if names.is_empty() {
        return Ok(false);
    }
    let unique: BTreeSet<&str> = names.iter().map(|s| s.as_str()).collect();
    if unique.len() != names.len() {
        return Ok(false);
    }
    let actual = wheel_names(payload).map_err(|_| ())?;
    let actual_set: BTreeSet<&str> = actual.iter().map(|s| s.as_str()).collect();
    if unique != actual_set {
        return Ok(false);
    }
    for wheel in wheels {
        let entry = wheel.as_object().ok_or(())?;
        let name = entry.get("name").and_then(|v| v.as_str()).ok_or(())?;
        let want = entry
            .get("sha256")
            .and_then(|v| v.as_str())
            .ok_or(())?;
        if name.contains('/') || name.contains('\\') || name == "." || name == ".." {
            return Ok(false);
        }
        let path = payload.join("wheelhouse").join(name);
        let meta = fs::symlink_metadata(&path).map_err(|_| ())?;
        if meta.file_type().is_symlink() {
            return Ok(false);
        }
        let got = sha256_file(&path).map_err(|_| ())?;
        if got != want {
            return Ok(false);
        }
    }
    Ok(true)
}
