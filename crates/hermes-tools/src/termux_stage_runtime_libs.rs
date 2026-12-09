//! Stage the termux runtime libs into `<payload>/runtime-libs/lib/`.
//!
//! PARITY: `scripts/termux/stage_runtime_libs.py` @ `a6d60ed` (232 LOC).
//!
//! Observable behavior: each pinned `.deb` is digest-verified, unpacked, and
//! every `*.so*` under `<prefix>/lib` merges into one flat dir; co-installed
//! packages may share a soname only with identical bytes; `share/doc` and
//! `share/LICENSES` merge alongside; the merged dir is trusted only when
//! `runtime-libs/manifest.json` binds the exact pin table to a nonempty,
//! exact, hash-matching `.so*` set; any other state rebuilds from verified
//! archives and the manifest is written last.
//!
//! DOCUMENTED DIVERGENCES:
//! - Network (`pm.downloader.Download` + `pm.artifact_mirror.pinned_source`)
//!   and `.deb` extraction (`pm.package.DebPackage.unpack`) live behind the
//!   [`Fetcher`] / [`Unpacker`] seams. This module owns the orchestration
//!   (work paths, digest checks, cache validity, merge, collision policy,
//!   manifest); the caller supplies the transport. Tests use local fakes;
//!   production wiring uses the downloader/package port in its own lane.
//! - No CLI `main` here; the caller loads the pin table and calls [`stage`]
//!   with the same `<payload-dir>` contract (exit 2 on missing arg and
//!   exit 1 on `StageError` belong to the thin wrapper).
//! - `libs` iterates in sorted order (`BTreeMap`); upstream uses pin-file
//!   insertion order. The merged set, collision outcome, and manifest are
//!   identical either way (conflicting bytes fail under both orders).
//! - Progress prints (`already staged`, per-package, final) are omitted;
//!   the caller owns the CLI surface (RULES §7).

use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};

/// `$PREFIX` inside every Termux `.deb` (`DebPackage.prefix_rel` @ pin).
pub const PREFIX_REL: &str = "data/data/com.termux/files/usr";
/// Manifest filename inside `runtime-libs/`.
pub const MANIFEST_NAME: &str = "manifest.json";
/// Cross-target staged by the unpacker (`linux-arm64-bionic` @ pin).
pub const STAGE_TARGET: &str = "linux-arm64-bionic";

/// One pinned runtime-lib `.deb` row (`url` + `sha256` + `version`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pin {
    pub url: String,
    pub sha256: String,
    pub version: String,
}

impl Pin {
    pub fn new(url: &str, sha256: &str, version: &str) -> Self {
        Self {
            url: url.to_string(),
            sha256: sha256.to_string(),
            version: version.to_string(),
        }
    }
}

/// All failure modes; messages match the upstream `StageError` texts.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum StageError {
    #[error("{0}")]
    Stage(String),
    #[error("{0}")]
    Io(String),
}

impl From<std::io::Error> for StageError {
    fn from(e: std::io::Error) -> Self {
        StageError::Io(e.to_string())
    }
}

/// Byte transport (`pm.downloader.Download` seam). Must place the digest-
/// verified bytes at `dest` or return the transport text; the caller wraps
/// it with the pin identity (`{name} {version}: download failed ...`).
pub trait Fetcher {
    fn fetch(&self, url: &str, dest: &Path, sha256: &str) -> Result<(), String>;
}

/// `.deb` extraction (`pm.package.DebPackage.unpack` seam). Must stage the
/// package tree under `staged` (traversal/symlink-checked, never executing
/// package content) or return the failure.
pub trait Unpacker {
    fn unpack(&self, archive: &Path, staged: &Path) -> Result<(), StageError>;
}

/// `hashlib.sha256` over a file, streamed in 1 MiB blocks.
pub fn sha256_file(path: &Path) -> Result<String, StageError> {
    use sha2::{Digest, Sha256};
    let mut f = std::fs::File::open(path).map_err(StageError::from)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf).map_err(StageError::from)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    let digest = h.finalize();
    let mut out = String::with_capacity(64);
    for b in digest {
        out.push_str(&format!("{b:02x}"));
    }
    Ok(out)
}

/// The identity the manifest binds: `{"libs": ..., "licenses": ...}` with
/// `licenses` as `null` when absent (matches upstream `None`).
pub fn identity_value(libs: &BTreeMap<String, Pin>, licenses: Option<&Pin>) -> serde_json::Value {
    use serde_json::{Map, Value};
    let mut libmap = Map::new();
    for (name, pin) in libs {
        let mut row = Map::new();
        row.insert("sha256".to_string(), Value::String(pin.sha256.clone()));
        row.insert("url".to_string(), Value::String(pin.url.clone()));
        row.insert("version".to_string(), Value::String(pin.version.clone()));
        libmap.insert(name.clone(), Value::Object(row));
    }
    let licenses = match licenses {
        Some(p) => {
            let mut row = Map::new();
            row.insert("sha256".to_string(), Value::String(p.sha256.clone()));
            row.insert("url".to_string(), Value::String(p.url.clone()));
            row.insert("version".to_string(), Value::String(p.version.clone()));
            Value::Object(row)
        }
        None => Value::Null,
    };
    let mut top = Map::new();
    top.insert("libs".to_string(), Value::Object(libmap));
    top.insert("licenses".to_string(), licenses);
    Value::Object(top)
}

/// `hashlib.sha256(json.dumps(table, sort_keys=True,
/// separators=(",", ":")).encode()).hexdigest()`.
pub fn table_sha256(identity: &serde_json::Value) -> String {
    use sha2::{Digest, Sha256};
    let raw = compact_sorted_json(identity);
    let mut h = Sha256::new();
    h.update(raw.as_bytes());
    let digest = h.finalize();
    let mut out = String::with_capacity(64);
    for b in digest {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

/// Serialize like `json.dumps(v, sort_keys=True, separators=(",", ":")`
/// with `ensure_ascii=True` (non-ASCII as `\uXXXX`).
fn compact_sorted_json(v: &serde_json::Value) -> String {
    match v {
        serde_json::Value::Null => "null".to_string(),
        serde_json::Value::Bool(b) => b.to_string(),
        serde_json::Value::Number(n) => n.to_string(),
        serde_json::Value::String(s) => {
            let mut out = String::with_capacity(s.len() + 2);
            out.push('"');
            py_escape(s, &mut out);
            out.push('"');
            out
        }
        serde_json::Value::Array(items) => {
            let mut out = String::from("[");
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(&compact_sorted_json(item));
            }
            out.push(']');
            out
        }
        serde_json::Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            let mut out = String::from("{");
            for (i, k) in keys.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push('"');
                py_escape(k, &mut out);
                out.push('"');
                out.push(':');
                out.push_str(&compact_sorted_json(&map[*k]));
            }
            out.push('}');
            out
        }
    }
}

fn py_escape(s: &str, out: &mut String) {
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c if (c as u32) < 0x80 => out.push(c),
            c if (c as u32) < 0x10000 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => {
                let cp = c as u32;
                let v = cp - 0x10000;
                let hi = 0xD800 + (v >> 10);
                let lo = 0xDC00 + (v & 0x3FF);
                out.push_str(&format!("\\u{:04x}\\u{:04x}", hi, lo));
            }
        }
    }
}

/// Staged `*.so*` files sorted by name (upstream `sorted(out.glob("*.so*"))`
/// semantics: any file whose name contains `.so`).
pub fn staged_sos(out: &Path) -> Result<Vec<PathBuf>, StageError> {
    let mut sos = Vec::new();
    let entries = match std::fs::read_dir(out) {
        Ok(e) => e,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(StageError::from(e)),
    };
    for entry in entries {
        let entry = entry.map_err(StageError::from)?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.contains(".so") {
            continue;
        }
        let ft = entry.file_type().map_err(StageError::from)?;
        if ft.is_dir() {
            continue;
        }
        sos.push(entry.path());
    }
    sos.sort_by(|a, b| {
        a.file_name()
            .cmp(&b.file_name())
            .then_with(|| a.cmp(b))
    });
    Ok(sos)
}

/// The staged merged dir is usable only when a manifest exists that binds
/// the exact current table to a nonempty, exact set of `.so` files whose
/// bytes all hash to the recorded values.
pub fn cache_valid(
    out: &Path,
    manifest_path: &Path,
    identity: &serde_json::Value,
) -> bool {
    if !out.is_dir() || !manifest_path.is_file() {
        return false;
    }
    let raw = match std::fs::read(manifest_path) {
        Ok(b) => b,
        Err(_) => return false,
    };
    let raw = strip_bom(&raw);
    let manifest: serde_json::Value = match serde_json::from_slice(raw) {
        Ok(v) => v,
        Err(_) => return false,
    };
    let files = match manifest.get("files").and_then(|v| v.as_object()) {
        Some(m) => m,
        None => return false,
    };
    if manifest.get("table_sha256").and_then(|v| v.as_str()) != Some(table_sha256(identity).as_str()) {
        return false;
    }
    if files.is_empty() {
        return false;
    }
    let staged = match staged_sos(out) {
        Ok(s) => s,
        Err(_) => return false,
    };
    if staged.len() != files.len() {
        return false;
    }
    for p in &staged {
        let name = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let want = match files.get(&name).and_then(|v| v.as_str()) {
            Some(w) => w,
            None => return false,
        };
        match sha256_file(p) {
            Ok(got) if got == want => {}
            _ => return false,
        }
    }
    // Exact set match: every staged name was in `files` (lengths equal and
    // every lookup hit), so no extra/missing survivor is trusted.
    true
}

fn strip_bom(bytes: &[u8]) -> &[u8] {
    if bytes.len() >= 3 && bytes[0] == 0xEF && bytes[1] == 0xBB && bytes[2] == 0xBF {
        &bytes[3..]
    } else {
        bytes
    }
}

/// `<payload>/.work/runtime-libs`.
pub fn work_dir(payload: &Path) -> PathBuf {
    payload.join(".work").join("runtime-libs")
}

/// The verified input consumed by this stager (and the CI archive preflight).
pub fn download_path(payload: &Path, name: &str) -> PathBuf {
    work_dir(payload).join("dl").join(format!("{name}.deb"))
}

/// Extract fresh bytes from a digest-verified archive on every cache miss.
pub fn ensure_extracted<F: Fetcher, U: Unpacker>(
    payload: &Path,
    name: &str,
    pin: &Pin,
    fetch: &F,
    unpack: &U,
) -> Result<PathBuf, StageError> {
    let work = work_dir(payload);
    let extract = work.join("extract").join(name);
    let archive = download_path(payload, name);
    if let Some(scratch) = archive.parent() {
        std::fs::create_dir_all(scratch).map_err(StageError::from)?;
    }
    let mut archive_ok = false;
    if archive.exists() {
        if let Ok(got) = sha256_file(&archive) {
            archive_ok = got == pin.sha256;
        }
    }
    if !archive_ok {
        fetch
            .fetch(&pin.url, &archive, &pin.sha256)
            .map_err(|e| {
                StageError::Stage(format!(
                    "{} {}: download failed from {}: {}",
                    name, pin.version, pin.url, e
                ))
            })?;
        // The hardened downloader verifies the digest; a seam that skips
        // verification must still not publish mismatched bytes.
        let got = sha256_file(&archive).map_err(StageError::from)?;
        if got != pin.sha256 {
            return Err(StageError::Stage(format!(
                "{} {}: download failed from {}: checksum mismatch (want {}, got {})",
                name, pin.version, pin.url, pin.sha256, got
            )));
        }
    }
    if extract.exists() {
        std::fs::remove_dir_all(&extract).map_err(StageError::from)?;
    }
    std::fs::create_dir_all(&extract).map_err(StageError::from)?;
    unpack.unpack(&archive, &extract)?;
    Ok(extract)
}

/// Stage every pinned runtime lib into `<payload>/runtime-libs/lib/`.
///
/// Returns the merged output dir. Raises `StageError` on any failure; the
/// manifest is written only after a complete, verified build.
pub fn stage<F: Fetcher, U: Unpacker>(
    payload: &Path,
    libs: &BTreeMap<String, Pin>,
    licenses: Option<&Pin>,
    fetch: &F,
    unpack: &U,
) -> Result<PathBuf, StageError> {
    let payload = absolutize(payload)?;
    std::fs::create_dir_all(&payload).map_err(StageError::from)?;
    let out = payload.join("runtime-libs").join("lib");
    let manifest_path = payload.join("runtime-libs").join(MANIFEST_NAME);

    let identity = identity_value(libs, licenses);
    if cache_valid(&out, &manifest_path, &identity) {
        return Ok(out);
    }

    // A cache miss rebuilds from verified archives, never scratch extracts.
    if out.parent().map(|p| p.exists()).unwrap_or(false) {
        std::fs::remove_dir_all(out.parent().unwrap()).map_err(StageError::from)?;
    }
    std::fs::create_dir_all(&out).map_err(StageError::from)?;

    for (name, pin) in libs {
        let extract = ensure_extracted(&payload, name, pin, fetch, unpack)?;
        let lib_dir = Path::new(&extract).join(PREFIX_REL).join("lib");
        let mut sos = Vec::new();
        let entries =
            std::fs::read_dir(&lib_dir).map_err(|_| {
                StageError::Stage(format!(
                    "{name}: no shared objects in {PREFIX_REL}/lib of the package"
                ))
            })?;
        for entry in entries {
            let entry = entry.map_err(StageError::from)?;
            let fname = entry.file_name().to_string_lossy().into_owned();
            if !fname.contains(".so") {
                continue;
            }
            let ft = entry.file_type().map_err(StageError::from)?;
            if ft.is_dir() {
                continue;
            }
            sos.push(entry.path());
        }
        sos.sort_by(|a, b| {
            a.file_name()
                .cmp(&b.file_name())
                .then_with(|| a.cmp(b))
        });
        if sos.is_empty() {
            return Err(StageError::Stage(format!(
                "{name}: no shared objects in {PREFIX_REL}/lib of the package"
            )));
        }
        let mut n = 0;
        for so in &sos {
            let fname = so.file_name().unwrap_or_default();
            let dest = out.join(fname);
            if dest.exists() || dest.is_symlink() {
                // Co-installed packages share sonames: only identical
                // bytes may collide.
                let a = sha256_file(so).map_err(StageError::from)?;
                let b = sha256_file(&dest).map_err(StageError::from)?;
                if a != b {
                    return Err(StageError::Stage(format!(
                        "soname collision with different bytes: {} from {name} vs already-staged",
                        fname.to_string_lossy()
                    )));
                }
                continue;
            }
            if let Some(parent) = dest.parent() {
                std::fs::create_dir_all(parent).map_err(StageError::from)?;
            }
            std::fs::copy(so, &dest).map_err(StageError::from)?;
            n += 1;
        }
        let notices = Path::new(&extract).join(PREFIX_REL).join("share/doc");
        if notices.is_dir() {
            let target = payload.join("runtime-libs/share/doc");
            copy_tree(&notices, &target)?;
        }
        let _ = n;
    }

    if staged_sos(&out)?.is_empty() {
        return Err(StageError::Stage("no shared objects staged".to_string()));
    }

    if let Some(lp) = licenses {
        let extract = ensure_extracted(&payload, "termux-licenses", lp, fetch, unpack)?;
        copy_tree(
            &Path::new(&extract).join(PREFIX_REL).join("share/LICENSES"),
            &payload.join("runtime-libs/share/LICENSES"),
        )?;
    }
    // Manifest last: its existence is the promise that the build above
    // completed for the exact table.
    let mut files = BTreeMap::new();
    for p in staged_sos(&out)? {
        let name = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
        files.insert(name, sha256_file(&p).map_err(StageError::from)?);
    }
    let mut top = BTreeMap::new();
    top.insert(
        "files".to_string(),
        serde_json::Value::Object(files.into_iter().map(|(k, v)| (k, serde_json::Value::String(v))).collect()),
    );
    top.insert(
        "table_sha256".to_string(),
        serde_json::Value::String(table_sha256(&identity)),
    );
    let text = serde_json::to_string_pretty(&top).map_err(|e| StageError::Stage(e.to_string()))? + "\n";
    std::fs::write(&manifest_path, text.as_bytes()).map_err(StageError::from)?;
    Ok(out)
}

fn absolutize(p: &Path) -> Result<PathBuf, StageError> {
    if p.is_absolute() {
        Ok(p.to_path_buf())
    } else {
        let cwd = std::env::current_dir().map_err(StageError::from)?;
        Ok(cwd.join(p))
    }
}

/// `shutil.copytree(src, dst, dirs_exist_ok=True, symlinks=True)`.
fn copy_tree(src: &Path, dst: &Path) -> Result<(), StageError> {
    let mut stack = vec![(src.to_path_buf(), dst.to_path_buf())];
    while let Some((s, d)) = stack.pop() {
        let meta = std::fs::symlink_metadata(&s).map_err(StageError::from)?;
        if meta.file_type().is_symlink() {
            let target = std::fs::read_link(&s).map_err(StageError::from)?;
            if let Some(parent) = d.parent() {
                std::fs::create_dir_all(parent).map_err(StageError::from)?;
            }
            let _ = std::fs::remove_file(&d);
            #[cfg(unix)]
            std::os::unix::fs::symlink(&target, &d).map_err(StageError::from)?;
            #[cfg(not(unix))]
            std::fs::copy(&s, &d).map_err(StageError::from)?;
            continue;
        }
        if meta.is_dir() {
            std::fs::create_dir_all(&d).map_err(StageError::from)?;
            let entries = std::fs::read_dir(&s).map_err(StageError::from)?;
            for entry in entries {
                let entry = entry.map_err(StageError::from)?;
                stack.push((entry.path(), d.join(entry.file_name())));
            }
            continue;
        }
        if let Some(parent) = d.parent() {
            std::fs::create_dir_all(parent).map_err(StageError::from)?;
        }
        std::fs::copy(&s, &d).map_err(StageError::from)?;
    }
    Ok(())
}
