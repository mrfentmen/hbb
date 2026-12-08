//! Link Python extensions explicitly for bionic's local symbol lookup.
//!
//! PARITY: `scripts/termux/python_linkage.py` @ `a6d60ed` (87 LOC).
//! [`link_extension`] names the shared `libpython` SONAME as an explicit
//! `NEEDED` entry on extensions that reference `Py`/`_Py` undefined symbols;
//! [`repair_wheel`] applies that repair to every `.so` member of a wheel and
//! regenerates its `RECORD`. Pure helpers ([`has_python_symbols`],
//! [`foreign_libpython`], [`record_hash`]) carry the observable text rules so
//! tests pin them without executing `readelf`/`patchelf`.
//!
//! DOCUMENTED DIVERGENCES:
//! - Python formats the foreign-interpreter list with `repr` (single quotes);
//!   [`PythonList`] renders the same `['a', 'b']` shape instead of Rust Debug.
//! - Python preserves each member's `ZipInfo` metadata on rewrite; this port
//!   rewrites entries deflated in the original order and drops directory
//!   entries, then atomically replaces the wheel and restores the low 9 mode
//!   bits. The file set and `RECORD` hashes match; per-entry metadata
//!   (mtime, extra fields) is normalized.
//! - Subprocess failures surface as [`LinkageError::Command`] carrying the
//!   argv and the stderr/status line instead of `CalledProcessError`.

use std::env;
use std::fmt;
use std::fs;
use std::io::{BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

/// A `libpython` name list rendered like Python `repr`: `['a', 'b']`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PythonList(pub Vec<String>);

impl fmt::Display for PythonList {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[")?;
        for (i, item) in self.0.iter().enumerate() {
            if i > 0 {
                f.write_str(", ")?;
            }
            f.write_str("'")?;
            for c in item.chars() {
                if c == '\'' || c == '\\' {
                    f.write_str("\\")?;
                }
                let mut buf = [0u8; 4];
                f.write_str(c.encode_utf8(&mut buf))?;
            }
            f.write_str("'")?;
        }
        f.write_str("]")
    }
}

/// Typed failures for [`link_extension`] and [`repair_wheel`].
#[derive(Debug, thiserror::Error)]
pub enum LinkageError {
    /// No `llvm-readelf` or `readelf` on `PATH`.
    #[error("a native ELF reader is required for Python linkage verification")]
    MissingReader,
    /// `patchelf --print-soname` returned empty output.
    #[error("libpython has no SONAME: {library}")]
    NoSoname { library: String },
    /// The extension needs a `libpython` other than `library`.
    #[error("{extension} links a different interpreter: {foreign}")]
    ForeignInterpreter {
        extension: String,
        foreign: PythonList,
    },
    /// The wheel does not contain exactly one `*.dist-info/RECORD`.
    #[error("expected one wheel RECORD: {wheel}")]
    UnexpectedRecord { wheel: String, count: usize },
    /// An external tool (`readelf`/`patchelf`) failed.
    #[error("{command} failed: {message}")]
    Command { command: String, message: String },
    /// Filesystem failure.
    #[error(transparent)]
    Io(#[from] std::io::Error),
    /// Wheel ZIP failure.
    #[error(transparent)]
    Zip(#[from] zip::result::ZipError),
}

/// Upstream `link_extension` symbol gate: any ` UND ` dynamic symbol whose
/// name starts with `Py` or `_Py`.
pub fn has_python_symbols(dynsym_text: &str) -> bool {
    dynsym_text.lines().any(|line| {
        if !line.contains(" UND ") {
            return false;
        }
        line.split_whitespace()
            .next_back()
            .is_some_and(|sym| sym.starts_with("Py") || sym.starts_with("_Py"))
    })
}

/// First executable `llvm-readelf`, else `readelf`, on `PATH`.
pub fn find_elf_reader() -> Option<PathBuf> {
    which("llvm-readelf").or_else(|| which("readelf"))
}

fn which(binary: &str) -> Option<PathBuf> {
    let path = env::var_os("PATH")?;
    for dir in env::split_paths(&path) {
        let cand = dir.join(binary);
        if cand.is_file() {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let exec = fs::metadata(&cand)
                    .map(|m| m.permissions().mode() & 0o111 != 0)
                    .unwrap_or(false);
                if exec {
                    return Some(cand);
                }
            }
            #[cfg(not(unix))]
            {
                return Some(cand);
            }
        }
    }
    None
}

/// Split `patchelf --print-needed` output into entries, one per line.
pub fn needed_entries(text: &str) -> Vec<String> {
    text.lines().map(str::to_string).collect()
}

/// Strip `patchelf --print-soname` output.
pub fn soname_from_output(text: &str) -> String {
    text.trim().to_string()
}

/// `needed` entries that name a different `libpython` than `soname`.
pub fn foreign_libpython(needed: &[String], soname: &str) -> Vec<String> {
    needed
        .iter()
        .filter(|name| name.starts_with("libpython") && name.as_str() != soname)
        .cloned()
        .collect()
}

/// Upstream `link_extension`: add the shared `libpython` SONAME as an
/// explicit `NEEDED` entry when the extension references `Py`/`_Py`
/// undefined symbols. Returns `false` when no edit was needed.
pub fn link_extension(extension: &Path, library: &Path) -> Result<bool, LinkageError> {
    let reader = find_elf_reader().ok_or(LinkageError::MissingReader)?;
    let symbols = run_capture(&reader, &["--dyn-syms", "--wide", &extension.to_string_lossy()])?;
    if !has_python_symbols(&symbols) {
        return false;
    }
    let needed = run_capture(
        Path::new("patchelf"),
        &["--print-needed", &extension.to_string_lossy()],
    )?;
    let needed = needed_entries(&needed);
    let soname = run_capture(
        Path::new("patchelf"),
        &["--print-soname", &library.to_string_lossy()],
    )?;
    let soname = soname_from_output(&soname);
    if soname.is_empty() {
        return Err(LinkageError::NoSoname {
            library: library.display().to_string(),
        });
    }
    let foreign = foreign_libpython(&needed, &soname);
    if !foreign.is_empty() {
        return Err(LinkageError::ForeignInterpreter {
            extension: extension
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| extension.display().to_string()),
            foreign: PythonList(foreign),
        });
    }
    if needed.iter().any(|name| name == &soname) {
        return false;
    }
    run_check(
        Path::new("patchelf"),
        &["--add-needed", &soname, &extension.to_string_lossy()],
    )?;
    Ok(true)
}

fn run_capture(program: &Path, args: &[&str]) -> Result<String, LinkageError> {
    let command = format!("{} {}", program.display(), args.join(" "));
    let output = Command::new(program).args(args).output().map_err(|e| {
        LinkageError::Command {
            command: command.clone(),
            message: e.to_string(),
        }
    })?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        let message = if stderr.is_empty() {
            format!("exit {}", output.status);
        } else {
            stderr
        };
        return Err(LinkageError::Command { command, message });
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

fn run_check(program: &Path, args: &[&str]) -> Result<(), LinkageError> {
    let command = format!("{} {}", program.display(), args.join(" "));
    let status = Command::new(program).args(args).status().map_err(|e| {
        LinkageError::Command {
            command: command.clone(),
            message: e.to_string(),
        }
    })?;
    if !status.success() {
        return Err(LinkageError::Command {
            command,
            message: format!("exit {status}"),
        });
    }
    Ok(())
}

/// `record_hash` from `scripts/termux/retag_wheel.py`: `sha256=` plus the
/// URL-safe unpadded base64 digest. Implemented without a base64 dependency.
pub fn record_hash(data: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(data);
    format!("sha256={}", base64_url_nopad(&digest))
}

fn base64_url_nopad(input: &[u8]) -> String {
    const ALPHABET: &[u8; 64] =
        b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::with_capacity((input.len() + 2) / 3 * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(ALPHABET[((triple >> 18) & 63) as usize] as char);
        out.push(ALPHABET[((triple >> 12) & 63) as usize] as char);
        if chunk.len() > 1 {
            out.push(ALPHABET[((triple >> 6) & 63) as usize] as char);
        }
        if chunk.len() > 2 {
            out.push(ALPHABET[(triple & 63) as usize] as char);
        }
    }
    out
}

/// A member counts as native when its archive name ends with `.so`,
/// exactly like upstream's `filename.endswith(".so")`.
pub fn is_shared_object(name: &str) -> bool {
    name.ends_with(".so")
}

/// Render wheel `RECORD` rows with `\n` terminators, quoting only when a
/// field needs it (mirrors `csv.writer` minimal quoting for our inputs).
pub fn record_text(rows: &[(String, String, String)]) -> String {
    let mut out = String::new();
    for (name, hash, size) in rows {
        csv_field(&mut out, name);
        out.push(',');
        csv_field(&mut out, hash);
        out.push(',');
        csv_field(&mut out, size);
        out.push('\n');
    }
    out
}

fn csv_field(out: &mut String, field: &str) {
    if field.contains([',', '"', '\n', '\r']) {
        out.push('"');
        for c in field.chars() {
            if c == '"' {
                out.push('"');
            }
            out.push(c);
        }
        out.push('"');
    } else {
        out.push_str(field);
    }
}

/// Repair every native member of `wheel` against `library` with the real
/// [`link_extension`]. Returns the number of changed members.
pub fn repair_wheel(wheel: &Path, library: &Path) -> Result<usize, LinkageError> {
    repair_wheel_with(wheel, library, link_extension)
}

/// Repair every native member with an injectable `repair` step (upstream's
/// `repair=` parameter). Test doubles live in `tests/`; production passes
/// [`link_extension`].
pub fn repair_wheel_with<F>(wheel: &Path, library: &Path, repair: F) -> Result<usize, LinkageError>
where
    F: Fn(&Path, &Path) -> Result<bool, LinkageError>,
{
    let entries = read_wheel_members(wheel)?;
    if !entries.iter().any(|(name, _)| is_shared_object(name)) {
        return Ok(0);
    }
    let records: Vec<&String> = entries
        .iter()
        .map(|(name, _)| name)
        .filter(|name| name.ends_with(".dist-info/RECORD"))
        .collect();
    if records.len() != 1 {
        return Err(LinkageError::UnexpectedRecord {
            wheel: wheel
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| wheel.display().to_string()),
            count: records.len(),
        });
    }
    let record_name = records[0].clone();

    let scratch = tempfile::Builder::new()
        .prefix("hermes-wheel-link-")
        .tempdir()?;
    let native = scratch.path().join("extension.so");
    let mut updated: Vec<(String, Vec<u8>)> = Vec::with_capacity(entries.len());
    let mut changed = 0usize;
    for (name, data) in entries {
        let mut data = data;
        if is_shared_object(&name) {
            fs::write(&native, &data)?;
            if repair(&native, library)? {
                data = fs::read(&native)?;
                changed += 1;
            }
        }
        updated.push((name, data));
    }
    if changed == 0 {
        return Ok(0);
    }

    let mut rows: Vec<(String, String, String)> = Vec::with_capacity(updated.len());
    for (name, data) in &updated {
        if *name == record_name {
            continue;
        }
        rows.push((name.clone(), record_hash(data), data.len().to_string()));
    }
    rows.push((record_name.clone(), String::new(), String::new()));
    let record_body = record_text(&rows);

    let parent = wheel.parent().unwrap_or_else(|| Path::new("."));
    let wheel_mode = wheel_mode_bits(wheel);
    let mut staged = tempfile::Builder::new()
        .prefix(".linked-")
        .suffix(".whl")
        .tempfile_in(parent)?;
    {
        let mut writer = zip::ZipWriter::new(&mut staged);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        for (name, data) in &updated {
            writer.start_file(name, options)?;
            let body = if *name == record_name {
                record_body.as_bytes()
            } else {
                data
            };
            writer.write_all(body)?;
        }
        writer.finish()?;
    }
    if let Some(mode) = wheel_mode {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(staged.path(), fs::Permissions::from_mode(mode))?;
        }
        #[cfg(not(unix))]
        {
            let _ = mode;
        }
    }
    staged.persist(wheel).map_err(|e| {
        LinkageError::Command {
            command: "persist staged wheel".to_string(),
            message: e.to_string(),
        }
    })?;
    Ok(changed)
}

fn read_wheel_members(wheel: &Path) -> Result<Vec<(String, Vec<u8>)>, LinkageError> {
    let file = fs::File::open(wheel)?;
    let mut archive = zip::ZipArchive::new(BufReader::new(file))?;
    let mut entries = Vec::with_capacity(archive.len());
    for index in 0..archive.len() {
        let mut member = archive.by_index(index)?;
        if member.is_dir() {
            continue;
        }
        let name = member.name().to_string();
        let mut data = Vec::with_capacity(member.size() as usize);
        member.read_to_end(&mut data)?;
        entries.push((name, data));
    }
    Ok(entries)
}

#[cfg(unix)]
fn wheel_mode_bits(wheel: &Path) -> Option<u32> {
    use std::os::unix::fs::PermissionsExt;
    fs::metadata(wheel).ok().map(|m| m.permissions().mode() & 0o777)
}

#[cfg(not(unix))]
fn wheel_mode_bits(_wheel: &Path) -> Option<u32> {
    None
}
