//! Windows site-package `.hpkg` zipimport packing (piloted on `lark_oapi`).
//!
//! PARITY: `scripts/bundles/hpkg_packages.py` @ `a6d60ed` (253 lines).
//!
//! Packs an eligible pure-Python site-packages tree + its baked unchecked-hash
//! bytecode (zipimport's legacy adjacent `<module>.pyc` layout) + its
//! `.dist-info` metadata into a deterministic `ZIP_STORED` `<pkg>.hpkg`
//! archive, loaded via a build-generated relative plain-path
//! `_hermes_hpkg.pth` (processed by `site.addsitedir()` in
//! `launcher_wrapper.py` and `pm/_venv_entry.py`).
//!
//! DIVERGENCES (each at a seam the Python module imports rather than defines):
//! - `pm.filesystem.is_junction` / `long_root` are inlined here as private
//!   helpers (`is_junction`, `long_root`). Non-Windows behavior is identical
//!   (never a junction, identity root); the Windows verbatim-prefix spelling
//!   mirrors `pm/filesystem.py` without a Win32 dependency.
//! - `scripts.bundles.bytecode.verify_hpkg_archive_bytecode` is inlined here
//!   as [`verify_hpkg_archive_bytecode`] (same staged-interpreter audit
//!   script, same JSON contract) pending the `scripts.bundles.bytecode` row.
//!   No behavior is invented: the verdict is always the staged interpreter's.
//! - `tempfile.mkstemp` + `os.replace` become a unique staging file beside
//!   the target + `fs::rename` + best-effort cleanup; `TemporaryDirectory`
//!   becomes a unique staging dir removed after the pack (success or fail).
//! - `subprocess.run(..., timeout=...)` becomes `std::process::Command` with
//!   the same argv plus a polling wait (10 ms) that kills past the same
//!   deadline. stdio matches upstream (`-I`/`-S` flags, `DEVNULL` stdin,
//!   piped capture).

use std::collections::BTreeMap;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Pilot packages packed as `.hpkg` (currently `lark_oapi` only).
pub const HPKG_PILOT_PACKAGES: &[&str] = &["lark_oapi"];
/// Build-generated plain-path `.pth` processed by `site.addsitedir()`.
pub const HPKG_PTH_NAME: &str = "_hermes_hpkg.pth";
/// Deterministic ZIP `date_time` all members carry.
pub const DETERMINISTIC_ZIP_TIME: (u16, u8, u8, u8, u8, u8) = (2026, 1, 1, 0, 0, 0);
/// `PEP 552` unchecked-hash flag a baked `.pyc` must carry.
pub const PEP552_UNCHECKED_HASH_FLAGS: u32 = 1;
/// Chunk size for archive copies (mirrors `shutil.copyfileobj(..., 1 MiB)`).
pub const COPY_CHUNK_BYTES: usize = 1024 * 1024;

/// Staged-interpreter audit from `scripts/bundles/bytecode.py` (`_HPKG_AUDIT`).
/// Judges every `.py` member by its adjacent `.pyc` under the interpreter
/// that will import it: that interpreter's magic number, the unchecked-hash
/// flag, and an unmarshalable code object.
const HPKG_AUDIT: &str = "\
import importlib.util, json, marshal, sys, types, zipfile\n\
checked, missing, unparseable = 0, [], 0\n\
with zipfile.ZipFile(sys.argv[1]) as zf:\n\
    names = set(zf.namelist())\n\
    for info in zf.infolist():\n\
        py = info.filename\n\
        if info.is_dir() or not py.endswith('.py'):\n\
            continue\n\
        if py + 'c' in names:\n\
            raw = zf.read(py + 'c')\n\
            try:\n\
                code = marshal.loads(raw[16:])\n\
            except (EOFError, ValueError, TypeError):\n\
                code = None\n\
            if (raw[:4] == importlib.util.MAGIC_NUMBER and int.from_bytes(raw[4:8], 'little') == 1\n\
                    and isinstance(code, types.CodeType)):\n\
                checked += 1\n\
                continue\n\
        else:\n\
            try:\n\
                compile(zf.read(info), py, 'exec')\n\
            except SyntaxError:\n\
                unparseable += 1\n\
                continue\n\
        missing.append(py)\n\
print(json.dumps([checked, missing, unparseable]))\n";

/// Staged import probe from `hpkg_packages._verify_staged_import`.
const STAGED_IMPORT_PROBE: &str = "\
import importlib.metadata, inspect, site, sys\n\
site_dir, pkg_name, archive_name, dist_name = sys.argv[1:5]\n\
site.addsitedir(site_dir)\n\
mod = __import__(pkg_name)\n\
assert type(mod.__loader__).__name__ == 'zipimporter', f'expected zipimporter, got {mod.__loader__!r}'\n\
assert archive_name in str(getattr(mod, '__file__', '')), f'unexpected __file__: {mod.__file__!r}'\n\
ver = importlib.metadata.version(dist_name)\n\
assert ver, f'empty version for {dist_name}'\n\
inspect.getsource(mod)\n";

/// Pack result: mirrors the `dict` `pack_site_package_hpkg` returns.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackInfo {
    pub package: String,
    pub archive: String,
    pub members: usize,
    pub pyc_checked: usize,
}

/// Failure modes: `Invalid` mirrors upstream `ValueError`, `Failed` mirrors
/// upstream `RuntimeError`; I/O and ZIP errors fail closed like the
/// `os.walk` / `PermissionError` paths.
#[derive(Debug, thiserror::Error)]
pub enum HpkgError {
    #[error("{0}")]
    Invalid(String),
    #[error("{0}")]
    Failed(String),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("zip error: {0}")]
    Zip(#[from] zip::result::ZipError),
}

// `pm.filesystem.is_junction`: keep junctions opaque. Non-Windows never has
// one; a path that cannot be stat'ed is not a junction.
#[cfg(not(windows))]
fn is_junction(_path: &Path) -> bool {
    false
}

#[cfg(windows)]
fn is_junction(path: &Path) -> bool {
    use std::os::windows::fs::FileAttributesExt;
    match fs::symlink_metadata(path) {
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                return false;
            }
            const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
            (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0
        }
        Err(_) => false,
    }
}

// `pm.filesystem.long_root`: verbatim spelling so Windows file calls beneath
// a PM-owned root are not cut at MAX_PATH. Identity off Windows.
#[cfg(not(windows))]
fn long_root(path: &Path) -> PathBuf {
    path.to_path_buf()
}

#[cfg(windows)]
fn long_root(path: &Path) -> PathBuf {
    let text = path.to_string_lossy().replace('/', "\\");
    if text.starts_with("\\\\?\\") {
        return PathBuf::from(text);
    }
    if text.starts_with("\\\\") {
        return PathBuf::from(format!("\\\\?\\UNC\\{}", &text[2..]));
    }
    let absolute = if Path::new(&text).is_absolute() {
        text
    } else {
        std::env::current_dir()
            .map(|cwd| cwd.join(&text).to_string_lossy().replace('/', "\\"))
            .unwrap_or(text)
    };
    PathBuf::from(format!("\\\\?\\{absolute}"))
}

fn is_symlink_or_junction(path: &Path) -> bool {
    fs::symlink_metadata(path)
        .map(|meta| meta.file_type().is_symlink())
        .unwrap_or(false)
        || is_junction(path)
}

fn strip_utf8_bom(bytes: &[u8]) -> &[u8] {
    if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        &bytes[3..]
    } else {
        bytes
    }
}

fn python_list_repr(names: &[String]) -> String {
    let inner: Vec<String> = names.iter().map(|n| format!("'{n}'")).collect();
    format!("[{}]", inner.join(", "))
}

fn to_posix(rel: &Path) -> String {
    rel.to_string_lossy().replace('\\', "/")
}

/// `re.sub(r"[-_.]+", "_", name).lower()`.
pub fn normalize_dist_name(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    let mut last_was_sep = false;
    for ch in name.chars() {
        if ch == '-' || ch == '_' || ch == '.' {
            if !last_was_sep {
                out.push('_');
                last_was_sep = true;
            }
        } else {
            for lower in ch.to_lowercase() {
                out.push(lower);
            }
            last_was_sep = false;
        }
    }
    out
}

/// Locate the sole `.dist-info` directory owning `package_name`.
pub fn find_matching_dist_info(
    site_packages: &Path,
    package_name: &str,
) -> Result<PathBuf, HpkgError> {
    let target = normalize_dist_name(package_name);
    let mut entries: Vec<(String, PathBuf)> = Vec::new();
    let read = fs::read_dir(site_packages)?;
    for entry in read {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let path = entry.path();
        if !path.is_dir() || !name.ends_with(".dist-info") {
            continue;
        }
        let stem = &name[..name.len() - ".dist-info".len()];
        let dist_name = match stem.rfind('-') {
            Some(idx) => &stem[..idx],
            None => stem,
        };
        if normalize_dist_name(dist_name) == target {
            entries.push((name, path));
        }
    }
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    if entries.len() != 1 {
        let names: Vec<String> = entries.iter().map(|(n, _)| n.clone()).collect();
        return Err(HpkgError::Invalid(format!(
            "expected exactly one .dist-info for {package_name}, found {}",
            python_list_repr(&names)
        )));
    }
    let (name, path) = entries.into_iter().next().expect("exactly one");
    let top_level = path.join("top_level.txt");
    if top_level.is_file() {
        let bytes = fs::read(&top_level)?;
        let text = String::from_utf8_lossy(strip_utf8_bom(&bytes)).into_owned();
        let tops: Vec<String> = text
            .splitlines()
            .map(|line| line.trim().to_string())
            .filter(|line| !line.is_empty())
            .collect();
        if !tops.is_empty() && tops != [package_name.to_string()] {
            return Err(HpkgError::Invalid(format!(
                "dist-info {name} owns multiple top-level packages: {}",
                python_list_repr(&tops)
            )));
        }
    }
    Ok(path)
}

/// Find the baked `__pycache__/<stem>.*.pyc` matching `py_file`.
pub fn cached_pyc_for_source(py_file: &Path) -> Result<PathBuf, HpkgError> {
    let parent = py_file.parent().ok_or_else(|| {
        HpkgError::Invalid(format!("missing baked bytecode directory for {}", py_file.display()))
    })?;
    let cache_dir = parent.join("__pycache__");
    if !cache_dir.is_dir() {
        return Err(HpkgError::Invalid(format!(
            "missing baked bytecode directory for {}",
            py_file.display()
        )));
    }
    let stem = py_file
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let prefix = format!("{stem}.");
    let mut candidates: Vec<(String, PathBuf)> = Vec::new();
    for entry in fs::read_dir(&cache_dir)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with(&prefix) && name.ends_with(".pyc") {
            candidates.push((name, entry.path()));
        }
    }
    candidates.sort_by(|a, b| a.0.cmp(&b.0));
    let default_pycs: Vec<(String, PathBuf)> = candidates
        .into_iter()
        .filter(|(name, _)| !name.contains(".opt-"))
        .collect();
    if default_pycs.len() != 1 {
        let names: Vec<String> = default_pycs.iter().map(|(n, _)| n.clone()).collect();
        return Err(HpkgError::Invalid(format!(
            "expected one baked .pyc for {}, found {}",
            py_file.display(),
            python_list_repr(&names)
        )));
    }
    let (_name, pyc) = default_pycs.into_iter().next().expect("exactly one");
    let mut handle = fs::File::open(&pyc)?;
    let mut header = [0u8; 16];
    let mut read = 0usize;
    while read < 16 {
        match handle.read(&mut header[read..])? {
            0 => break,
            n => read += n,
        }
    }
    if read < 16 || u32::from_le_bytes([header[4], header[5], header[6], header[7]]) != PEP552_UNCHECKED_HASH_FLAGS
    {
        return Err(HpkgError::Invalid(format!(
            "baked .pyc is not unchecked-hash for {}: {}",
            py_file.display(),
            pyc.display()
        )));
    }
    Ok(pyc)
}

fn walk_sorted_dir(dir: &Path) -> Result<(Vec<(String, PathBuf)>, Vec<(String, PathBuf)>), HpkgError> {
    let mut dirs: Vec<(String, PathBuf)> = Vec::new();
    let mut files: Vec<(String, PathBuf)> = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let path = entry.path();
        if entry.file_type()?.is_dir() {
            dirs.push((name, path));
        } else {
            files.push((name, path));
        }
    }
    dirs.sort_by(|a, b| a.0.cmp(&b.0));
    files.sort_by(|a, b| a.0.cmp(&b.0));
    Ok((dirs, files))
}

/// Validate pure-Python eligibility and collect `(archive_rel_path, source)` pairs.
pub fn collect_package_members(
    site_packages: &Path,
    pkg_dir: &Path,
    dist_info: &Path,
) -> Result<Vec<(String, PathBuf)>, HpkgError> {
    let pkg_label = pkg_dir
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| pkg_dir.display().to_string());
    let dist_label = dist_info
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| dist_info.display().to_string());
    let mut members: Vec<(String, PathBuf)> = Vec::new();

    // Package tree: `__pycache__` contents never pack (adjacent `.pyc`
    // carry the bytecode instead), but its subdirs are still checked for
    // symlinks/junctions like upstream before their files are skipped.
    let mut stack: Vec<PathBuf> = vec![pkg_dir.to_path_buf()];
    while let Some(current) = stack.pop() {
        let is_cache = current
            .file_name()
            .map(|n| n == "__pycache__")
            .unwrap_or(false);
        let (dirs, files) = walk_sorted_dir(&current)?;
        for (_, candidate) in &dirs {
            if is_symlink_or_junction(candidate) {
                return Err(HpkgError::Invalid(format!(
                    "ineligible symlink/junction inside {pkg_label}: {}",
                    candidate.display()
                )));
            }
        }
        if !is_cache {
            for (_, candidate) in &files {
                if is_symlink_or_junction(candidate) {
                    return Err(HpkgError::Invalid(format!(
                        "ineligible symlink/junction inside {pkg_label}: {}",
                        candidate.display()
                    )));
                }
                let is_py = candidate
                    .extension()
                    .and_then(|ext| ext.to_str())
                    .map(|ext| ext == "py")
                    .unwrap_or(false);
                if !is_py {
                    let rel = candidate
                        .strip_prefix(site_packages)
                        .map(to_posix)
                        .unwrap_or_else(|_| candidate.display().to_string());
                    return Err(HpkgError::Invalid(format!(
                        "ineligible non-Python file inside {pkg_label}: {rel}"
                    )));
                }
                let rel_py = candidate
                    .strip_prefix(site_packages)
                    .map(to_posix)
                    .map_err(|_| {
                        HpkgError::Invalid(format!(
                            "package file outside site-packages: {}",
                            candidate.display()
                        ))
                    })?;
                let pyc_src = cached_pyc_for_source(candidate)?;
                let rel_stem = rel_py.strip_suffix(".py").unwrap_or(&rel_py);
                let rel_pyc = format!("{rel_stem}.pyc");
                members.push((rel_py, candidate.clone()));
                members.push((rel_pyc, pyc_src));
            }
        }
        for (_, dir) in dirs.into_iter().rev() {
            stack.push(dir);
        }
    }

    // Metadata tree: every file ships as-is.
    let mut dist_stack: Vec<PathBuf> = vec![dist_info.to_path_buf()];
    while let Some(current) = dist_stack.pop() {
        let (dirs, files) = walk_sorted_dir(&current)?;
        for (_, candidate) in &dirs {
            if is_symlink_or_junction(candidate) {
                return Err(HpkgError::Invalid(format!(
                    "ineligible symlink/junction inside {dist_label}: {}",
                    candidate.display()
                )));
            }
        }
        for (_, candidate) in &files {
            if is_symlink_or_junction(candidate) {
                return Err(HpkgError::Invalid(format!(
                    "ineligible symlink/junction inside {dist_label}: {}",
                    candidate.display()
                )));
            }
            let rel = candidate
                .strip_prefix(site_packages)
                .map(to_posix)
                .map_err(|_| {
                    HpkgError::Invalid(format!(
                        "metadata file outside site-packages: {}",
                        candidate.display()
                    ))
                })?;
            members.push((rel, candidate.clone()));
        }
        for (_, dir) in dirs.into_iter().rev() {
            dist_stack.push(dir);
        }
    }

    members.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(members)
}

static STAGING_COUNTER: AtomicU64 = AtomicU64::new(0);

fn unique_staging_path(parent: &Path, prefix: &str, suffix: &str) -> PathBuf {
    let n = STAGING_COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let pid = std::process::id();
    parent.join(format!("{prefix}{pid}-{n}-{nanos}{suffix}"))
}

/// Write a deterministic `ZIP_STORED` archive beside the target, then atomically replace it.
pub fn write_deterministic_hpkg(
    archive_path: &Path,
    members: &[(String, PathBuf)],
) -> Result<(), HpkgError> {
    let parent = archive_path
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));
    let staging = unique_staging_path(&parent, ".pkg-", ".hpkg.tmp");
    let result: Result<(), HpkgError> = (|| {
        let file = fs::File::create(&staging)?;
        let mut writer = zip::ZipWriter::new(file);
        let date = zip::DateTime::from_date_and_time(
            DETERMINISTIC_ZIP_TIME.0,
            DETERMINISTIC_ZIP_TIME.1,
            DETERMINISTIC_ZIP_TIME.2,
            DETERMINISTIC_ZIP_TIME.3,
            DETERMINISTIC_ZIP_TIME.4,
            DETERMINISTIC_ZIP_TIME.5,
        )
        .map_err(|e| HpkgError::Failed(format!("invalid deterministic zip time: {e}")))?;
        for (rel, src) in members {
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored)
                .unix_permissions(0o644)
                .last_modified_time(date);
            writer.start_file(rel, options)?;
            let mut handle = fs::File::open(src)?;
            let mut buf = vec![0u8; COPY_CHUNK_BYTES];
            loop {
                let n = handle.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                writer.write_all(&buf[..n])?;
            }
        }
        let file = writer.finish()?;
        drop(file);
        fs::rename(&staging, archive_path)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&staging);
    } else if staging.exists() {
        let _ = fs::remove_file(&staging);
    }
    result
}

/// Append `archive_name` to `_hermes_hpkg.pth` (sorted, de-duplicated).
pub fn update_hpkg_pth(
    site_packages: &Path,
    archive_name: &str,
) -> Result<PathBuf, HpkgError> {
    let pth = site_packages.join(HPKG_PTH_NAME);
    let mut existing: Vec<String> = Vec::new();
    if pth.is_file() {
        let bytes = fs::read(&pth)?;
        let text = String::from_utf8_lossy(strip_utf8_bom(&bytes)).into_owned();
        for line in text.splitlines() {
            let trimmed = line.trim().to_string();
            if !trimmed.is_empty() {
                existing.push(trimmed);
            }
        }
    }
    if !existing.iter().any(|line| line == archive_name) {
        existing.push(archive_name.to_string());
    }
    existing.sort();
    fs::write(&pth, format!("{}\n", existing.join("\n")))?;
    Ok(pth)
}

fn run_captured(
    program: &Path,
    args: &[String],
    timeout: Duration,
) -> Result<(i32, String, String), HpkgError> {
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait()? {
            Some(_) => {
                let output = child.wait_with_output()?;
                let code = output.status.code().unwrap_or(-1);
                return Ok((
                    code,
                    String::from_utf8_lossy(&output.stdout).into_owned(),
                    String::from_utf8_lossy(&output.stderr).into_owned(),
                ));
            }
            None => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(HpkgError::Failed(format!(
                        "command timed out after {}s: {}",
                        timeout.as_secs(),
                        program.display()
                    )));
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    }
}

/// Judge every `.py` member by its adjacent `.pyc` under the staged interpreter.
pub fn verify_hpkg_archive_bytecode(
    archive_path: &Path,
    python: &Path,
) -> Result<(usize, Vec<String>, usize), HpkgError> {
    let (code, stdout, stderr) = run_captured(
        python,
        &[
            "-I".to_string(),
            "-c".to_string(),
            HPKG_AUDIT.to_string(),
            archive_path.to_string_lossy().into_owned(),
        ],
        Duration::from_secs(10 * 60),
    )?;
    if code != 0 {
        return Err(HpkgError::Failed(format!(
            "bytecode audit of {} failed under {}: {stderr}",
            archive_path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| archive_path.display().to_string()),
            python.display()
        )));
    }
    let value: serde_json::Value = serde_json::from_str(&stdout).map_err(|e| {
        HpkgError::Failed(format!(
            "bytecode audit of {} returned invalid JSON: {e}",
            archive_path.display()
        ))
    })?;
    let checked = value
        .get(0)
        .and_then(serde_json::Value::as_u64)
        .unwrap_or(0) as usize;
    let missing: Vec<String> = value
        .get(1)
        .and_then(|v| v.as_array())
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    let unparseable = value
        .get(2)
        .and_then(serde_json::Value::as_u64)
        .unwrap_or(0) as usize;
    Ok((checked, missing, unparseable))
}

/// Verify under the staged interpreter that zipimport, metadata and inspect work.
pub fn verify_staged_import(
    python: &Path,
    site_packages: &Path,
    package_name: &str,
    archive_name: &str,
    dist_name: &str,
) -> Result<(), HpkgError> {
    let (code, stdout, stderr) = run_captured(
        python,
        &[
            "-I".to_string(),
            "-S".to_string(),
            "-c".to_string(),
            STAGED_IMPORT_PROBE.to_string(),
            site_packages.to_string_lossy().into_owned(),
            package_name.to_string(),
            archive_name.to_string(),
            dist_name.to_string(),
        ],
        Duration::from_secs(180),
    )?;
    if code != 0 {
        return Err(HpkgError::Failed(format!(
            "staged .hpkg verification failed for {package_name} ({archive_name}): {stdout}{stderr}"
        )));
    }
    Ok(())
}

/// Recompile validated `.py` sources with a `-s`-stripped build root so
/// `co_filename` is a relative archive path and `.pyc` bytes are identical
/// across runners/paths.
pub fn compile_deterministic_pycs(
    python: &Path,
    py_members: &[(String, PathBuf)],
    work_dir: &Path,
) -> Result<BTreeMap<String, PathBuf>, HpkgError> {
    let stage = work_dir.join("src");
    for (rel_py, src) in py_members {
        let dst = stage.join(rel_py);
        if let Some(parent) = dst.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::copy(src, &dst)?;
    }
    let stage_text = stage.to_string_lossy().into_owned();
    let (code, stdout, stderr) = run_captured(
        python,
        &[
            "-I".to_string(),
            "-m".to_string(),
            "compileall".to_string(),
            "-q".to_string(),
            "-f".to_string(),
            "-b".to_string(),
            "--invalidation-mode".to_string(),
            "unchecked-hash".to_string(),
            "-s".to_string(),
            stage_text.clone(),
            stage_text,
        ],
        Duration::from_secs(10 * 60),
    )?;
    if code != 0 {
        return Err(HpkgError::Failed(format!(
            "deterministic compileall failed: {stdout}{stderr}"
        )));
    }
    let mut compiled: BTreeMap<String, PathBuf> = BTreeMap::new();
    for (rel_py, _) in py_members {
        let rel_stem = rel_py.strip_suffix(".py").unwrap_or(rel_py);
        let rel_pyc = format!("{rel_stem}.pyc");
        let pyc_path = stage.join(&rel_pyc);
        if !pyc_path.is_file() {
            return Err(HpkgError::Invalid(format!(
                "failed to compile deterministic bytecode for {rel_py}"
            )));
        }
        compiled.insert(rel_pyc, pyc_path);
    }
    Ok(compiled)
}

/// Pack one eligible pure-Python package inside `site_packages`.
///
/// Must run AFTER `bake_bytecode()` so every `.py` already has an
/// unchecked-hash `.pyc` from the payload's own staged interpreter. Returns
/// `Ok(None)` when `package_name` is not installed in `site_packages`.
pub fn pack_site_package_hpkg(
    site_packages: &Path,
    package_name: &str,
    python: &Path,
) -> Result<Option<PackInfo>, HpkgError> {
    let site = long_root(site_packages);
    let pkg_dir = site.join(package_name);
    if !pkg_dir.is_dir() {
        return Ok(None);
    }
    let dist_info = find_matching_dist_info(&site, package_name)?;
    let raw_members = collect_package_members(&site, &pkg_dir, &dist_info)?;
    let py_members: Vec<(String, PathBuf)> = raw_members
        .iter()
        .filter(|(rel, _)| rel.ends_with(".py"))
        .cloned()
        .collect();
    let archive_name = format!("{package_name}.hpkg");
    let archive_path = site.join(&archive_name);

    let tmp = unique_staging_path(&site, ".hpkg-pyc-", "");
    fs::create_dir_all(&tmp)?;
    let pack_result: Result<Vec<(String, PathBuf)>, HpkgError> = (|| {
        let compiled = compile_deterministic_pycs(python, &py_members, &tmp)?;
        let members: Vec<(String, PathBuf)> = raw_members
            .iter()
            .map(|(rel, src)| {
                (
                    rel.clone(),
                    compiled.get(rel).cloned().unwrap_or_else(|| src.clone()),
                )
            })
            .collect();
        write_deterministic_hpkg(&archive_path, &members)?;
        Ok(members)
    })();
    let members = match pack_result {
        Ok(members) => members,
        Err(e) => {
            let _ = fs::remove_dir_all(&tmp);
            return Err(e);
        }
    };
    let _ = fs::remove_dir_all(&tmp);

    let (checked, missing, _unparseable) = verify_hpkg_archive_bytecode(&archive_path, python)?;
    if !missing.is_empty() {
        let _ = fs::remove_file(&archive_path);
        let sample = missing.iter().take(5).cloned().collect::<Vec<_>>();
        return Err(HpkgError::Invalid(format!(
            "{archive_name} has uncovered bytecode members: {sample:?}"
        )));
    }

    let dist_dir_name = dist_info
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let dist_stem = dist_dir_name
        .strip_suffix(".dist-info")
        .unwrap_or(&dist_dir_name);
    let dist_name = match dist_stem.rfind('-') {
        Some(idx) => dist_stem[..idx].to_string(),
        None => dist_stem.to_string(),
    };
    update_hpkg_pth(&site, &archive_name)?;
    fs::remove_dir_all(&pkg_dir)?;
    fs::remove_dir_all(&dist_info)?;
    verify_staged_import(python, site_packages, package_name, &archive_name, &dist_name)?;
    Ok(Some(PackInfo {
        package: package_name.to_string(),
        archive: archive_name,
        members: members.len(),
        pyc_checked: checked,
    }))
}

/// Pack the Windows `.hpkg` pilot packages (currently `lark_oapi` only).
pub fn pack_pilot_site_packages(
    site_packages: &Path,
    python: &Path,
) -> Result<Vec<PackInfo>, HpkgError> {
    let mut packed: Vec<PackInfo> = Vec::new();
    for name in HPKG_PILOT_PACKAGES {
        if let Some(info) = pack_site_package_hpkg(site_packages, name, python)? {
            packed.push(info);
        }
    }
    Ok(packed)
}
