//! Linux glibc floor audit for packaged desktop apps.
//!
//! PARITY: `scripts/bundles/glibc_floor.py` @ a6d60ed (188 LOC). Every ELF
//! file under an unpacked Linux app (Electron, its libraries, the agent
//! payload) declares the `GLIBC_*`/`GLIBCXX_*` symbol versions it needs in
//! its `.gnu.version_r` section. The loader refuses a binary whose host
//! lacks one of them, so a single newer requirement drops a whole
//! distribution.
//!
//! Floors: x64 runs on Ubuntu 22.04 and Debian 12 (GLIBC 2.35), arm64 on
//! Ubuntu 24.04 and Debian 13 (GLIBC 2.39). `EXCEPTIONS` lets the upstream
//! x64 CUDA and ROCm llama.cpp engines require up to GLIBC 2.38 /
//! GLIBCXX 3.4.32.
//!
//! DIVERGENCES:
//! - `run` returns `(exit_code, stdout, stderr)` instead of printing and
//!   calling `parser.error` (which exits the process); a future binary
//!   prints the two strings. Exit codes and message text match upstream.
//! - Files that fail with an OS error (open/read failure, a TOCTOU race
//!   after the directory walk) are reported as violations (fail-closed)
//!   rather than propagating; upstream only converts parse errors and
//!   would crash on an I/O error here.
//! - `test_glibc_floor_exceptions_match_package_minimum_glibc`
//!   (upstream `tests/scripts/test_bundle_glibc_floor.py`) is not ported:
//!   it imports `pm.install`/`pm.registry`, owned by another lane. The
//!   exception table it cross-checks is fully covered here by
//!   `x64_gpu_engines_have_their_own_ceiling_and_nothing_else_does`.

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::fmt;
use std::fs;
use std::io::Read;
use std::io::Seek;
use std::io::SeekFrom;
use std::path::Path;
use std::path::PathBuf;

/// A dotted minimum library version, e.g. GLIBC `2.35`, GLIBCXX `3.4.30`.
pub type Version = Vec<u32>;

/// Architectures with a defined floor (`--arch` choices, sorted).
pub const SUPPORTED_ARCHES: [&str; 2] = ["arm64", "x64"];

const SHT_GNU_VERNEED: u32 = 0x6FFF_FFFE;

fn floor_versions(arch: &str) -> Option<BTreeMap<String, Version>> {
    match arch {
        "x64" => Some(BTreeMap::from([
            ("GLIBC".to_string(), vec![2, 35]),
            ("GLIBCXX".to_string(), vec![3, 4, 30]),
        ])),
        "arm64" => Some(BTreeMap::from([
            ("GLIBC".to_string(), vec![2, 39]),
            ("GLIBCXX".to_string(), vec![3, 4, 33]),
        ])),
        _ => None,
    }
}

/// The `EXCEPTIONS` ceiling: upstream x64 CUDA/ROCm llama.cpp engines.
fn exception_versions() -> BTreeMap<String, Version> {
    BTreeMap::from([
        ("GLIBC".to_string(), vec![2, 38]),
        ("GLIBCXX".to_string(), vec![3, 4, 32]),
    ])
}

/// Whether `arch` has a defined floor.
pub fn is_supported_arch(arch: &str) -> bool {
    SUPPORTED_ARCHES.contains(&arch)
}

/// `GLIBC_2.35, GLIBCXX_3.4.30`-style floor line for `arch`, if supported.
pub fn floor_text(arch: &str) -> Option<String> {
    floor_versions(arch).map(|floors| {
        floors
            .iter()
            .map(|(family, version)| format!("{family}_{}", text(version)))
            .collect::<Vec<_>>()
            .join(", ")
    })
}

/// Match for `EXCEPTIONS`: `(^|/)agent-payload/tools/llamacpp-(cuda|hip)-[^/]+-linux-x64/`.
fn is_gpu_engine_path(relative_posix: &str) -> bool {
    for engine in ["cuda", "hip"] {
        let needle = format!("agent-payload/tools/llamacpp-{engine}-");
        for (pos, _) in relative_posix.match_indices(needle.as_str()) {
            if pos > 0 && relative_posix.as_bytes()[pos - 1] != b'/' {
                continue;
            }
            let after = &relative_posix[pos + needle.len()..];
            if let Some(end) = after.find("-linux-x64/") {
                if end > 0 && !after[..end].contains('/') {
                    return true;
                }
            }
        }
    }
    false
}

/// The ceiling versions applying to `relative_posix` under `arch`.
fn ceilings_for(relative_posix: &str, arch: &str) -> BTreeMap<String, Version> {
    if arch == "x64" && is_gpu_engine_path(relative_posix) {
        return exception_versions();
    }
    floor_versions(arch).expect("unknown arch")
}

fn text(version: &[u32]) -> String {
    version
        .iter()
        .map(u32::to_string)
        .collect::<Vec<_>>()
        .join(".")
}

/// A need above its ceiling, or (`ceiling` None) a file whose needs can't be
/// read, with `need` saying why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Violation {
    pub path: String,
    pub need: String,
    pub ceiling: Option<String>,
}

impl fmt::Display for Violation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.ceiling {
            None => write!(
                f,
                "{}: can't read its version needs ({})",
                self.path, self.need
            ),
            Some(ceiling) => {
                write!(f, "{} needs {} (above {})", self.path, self.need, ceiling)
            }
        }
    }
}

/// The minimum library version implied by a numeric need or known ABI
/// marker (`GLIBC_ABI_DT_RELR` packs relative relocations, needing
/// GLIBC 2.36).
pub fn parse_need(name: &str) -> Option<(String, Version)> {
    if name == "GLIBC_ABI_DT_RELR" {
        return Some(("GLIBC".to_string(), vec![2, 36]));
    }
    let (family, rest) = name.split_once('_')?;
    if family != "GLIBC" && family != "GLIBCXX" {
        return None;
    }
    if rest.is_empty() {
        return None;
    }
    let mut parts = Vec::new();
    for part in rest.split('.') {
        if part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        parts.push(part.parse::<u32>().ok()?);
    }
    Some((family.to_string(), parts))
}

fn u16_at(bytes: &[u8], offset: usize, big: bool) -> Result<u16, String> {
    let window: [u8; 2] = bytes
        .get(offset..offset + 2)
        .and_then(|w| w.try_into().ok())
        .ok_or_else(|| "truncated ELF file".to_string())?;
    Ok(if big {
        u16::from_be_bytes(window)
    } else {
        u16::from_le_bytes(window)
    })
}

fn u32_at(bytes: &[u8], offset: usize, big: bool) -> Result<u32, String> {
    let window: [u8; 4] = bytes
        .get(offset..offset + 4)
        .and_then(|w| w.try_into().ok())
        .ok_or_else(|| "truncated ELF file".to_string())?;
    Ok(if big {
        u32::from_be_bytes(window)
    } else {
        u32::from_le_bytes(window)
    })
}

fn u64_at(bytes: &[u8], offset: usize, big: bool) -> Result<u64, String> {
    let window: [u8; 8] = bytes
        .get(offset..offset + 8)
        .and_then(|w| w.try_into().ok())
        .ok_or_else(|| "truncated ELF file".to_string())?;
    Ok(if big {
        u64::from_be_bytes(window)
    } else {
        u64::from_le_bytes(window)
    })
}

fn read_at(file: &mut fs::File, offset: u64, size: usize) -> Result<Vec<u8>, String> {
    file.seek(SeekFrom::Start(offset))
        .map_err(|e| e.to_string())?;
    let mut buf = vec![0u8; size];
    let mut filled = 0;
    while filled < size {
        match file.read(&mut buf[filled..]) {
            Ok(0) => return Err("truncated ELF file".to_string()),
            Ok(n) => filled += n,
            Err(e) => return Err(e.to_string()),
        }
    }
    Ok(buf)
}

/// The byte order and every section header as
/// `[name, type, flags, addr, offset, size, link, info, align, entsize]`.
fn sections(file: &mut fs::File, ident: &[u8; 16]) -> Result<(bool, Vec<[u64; 10]>), String> {
    let wide = match ident[4] {
        1 => false,
        2 => true,
        _ => return Err("unknown ELF class or byte order".to_string()),
    };
    let big = match ident[5] {
        1 => false,
        2 => true,
        _ => return Err("unknown ELF class or byte order".to_string()),
    };
    let header = read_at(file, 0, if wide { 64 } else { 52 })?;
    let (shoff, shentsize, shnum) = if wide {
        (
            u64_at(&header, 0x28, big)?,
            u64::from(u16_at(&header, 0x3A, big)?),
            u64::from(u16_at(&header, 0x3C, big)?),
        )
    } else {
        (
            u64::from(u32_at(&header, 0x20, big)?),
            u64::from(u16_at(&header, 0x2E, big)?),
            u64::from(u16_at(&header, 0x30, big)?),
        )
    };
    // The loader finds needs through the dynamic segment, so "no section
    // table" is not "no needs".
    if shoff == 0 {
        return Err("no ELF section headers".to_string());
    }
    let entry_size: u64 = if wide { 64 } else { 40 };
    if shentsize != entry_size {
        return Err("unexpected ELF section header size".to_string());
    }
    let mut count = shnum;
    if count == 0 {
        let first = read_at(file, shoff, entry_size as usize)?;
        count = if wide {
            u64_at(&first, 32, big)?
        } else {
            u64::from(u32_at(&first, 20, big)?)
        };
    }
    let mut out = Vec::new();
    for i in 0..count {
        let raw = read_at(file, shoff + i * entry_size, entry_size as usize)?;
        if wide {
            out.push([
                u64::from(u32_at(&raw, 0, big)?),
                u64::from(u32_at(&raw, 4, big)?),
                u64_at(&raw, 8, big)?,
                u64_at(&raw, 16, big)?,
                u64_at(&raw, 24, big)?,
                u64_at(&raw, 32, big)?,
                u64::from(u32_at(&raw, 40, big)?),
                u64::from(u32_at(&raw, 44, big)?),
                u64_at(&raw, 48, big)?,
                u64_at(&raw, 56, big)?,
            ]);
        } else {
            let mut entry = [0u64; 10];
            for (slot, value) in entry.iter_mut().enumerate() {
                *value = u64::from(u32_at(&raw, slot * 4, big)?);
            }
            out.push(entry);
        }
    }
    Ok((big, out))
}

fn needed_names(
    file: &mut fs::File,
    big: bool,
    section: &[u64; 10],
    strings: &[u64; 10],
) -> Result<BTreeSet<String>, String> {
    let table = read_at(file, strings[4], strings[5] as usize)?;
    let body = read_at(file, section[4], section[5] as usize)?;
    let mut names = BTreeSet::new();
    let mut cursor: usize = 0;
    for _ in 0..section[7] {
        let end = cursor
            .checked_add(16)
            .ok_or_else(|| "truncated ELF file".to_string())?;
        if end > body.len() {
            return Err("truncated ELF file".to_string());
        }
        let aux_count = u64::from(u16_at(&body, cursor + 2, big)?);
        let aux = u64::from(u32_at(&body, cursor + 8, big)?);
        let following = u64::from(u32_at(&body, cursor + 12, big)?);
        let mut item = (cursor as u64)
            .checked_add(aux)
            .ok_or_else(|| "truncated ELF file".to_string())? as usize;
        for _ in 0..aux_count {
            let item_end = item
                .checked_add(16)
                .ok_or_else(|| "truncated ELF file".to_string())?;
            if item_end > body.len() {
                return Err("truncated ELF file".to_string());
            }
            let name_off = u32_at(&body, item + 8, big)? as usize;
            let step = u32_at(&body, item + 12, big)? as usize;
            let rest = table
                .get(name_off..)
                .ok_or_else(|| "subsection not found".to_string())?;
            let nul = rest
                .iter()
                .position(|&b| b == 0)
                .ok_or_else(|| "subsection not found".to_string())?;
            let bytes = &rest[..nul];
            if bytes.iter().any(|&b| !b.is_ascii()) {
                return Err("non-ascii version name".to_string());
            }
            names.insert(bytes.iter().map(|&b| b as char).collect::<String>());
            item = item
                .checked_add(step)
                .ok_or_else(|| "truncated ELF file".to_string())?;
        }
        if following == 0 {
            break;
        }
        cursor = cursor
            .checked_add(following as usize)
            .ok_or_else(|| "truncated ELF file".to_string())?;
    }
    Ok(names)
}

/// Every version name the file needs from its libraries, or `None` for a
/// non-ELF file. `Err` means the needs can't be read (truncated or
/// malformed); callers fail the audit rather than passing the file.
pub fn version_needs(path: &Path) -> Result<Option<BTreeSet<String>>, String> {
    let mut file = fs::File::open(path).map_err(|e| e.to_string())?;
    let mut ident = [0u8; 16];
    let mut read = 0;
    while read < 16 {
        match file.read(&mut ident[read..]) {
            Ok(0) => break,
            Ok(n) => read += n,
            Err(e) => return Err(e.to_string()),
        }
    }
    if read < 4 || &ident[..4] != b"\x7fELF" {
        return Ok(None);
    }
    if read < 16 {
        return Err("truncated ELF file".to_string());
    }
    let (big, sections) = sections(&mut file, &ident)?;
    let mut names = BTreeSet::new();
    for section in &sections {
        if section[1] == u64::from(SHT_GNU_VERNEED) {
            let link = section[6] as usize;
            let strings = sections
                .get(link)
                .ok_or_else(|| "section index out of range".to_string())?;
            names.extend(needed_names(&mut file, big, section, strings)?);
        }
    }
    Ok(Some(names))
}

fn relative_posix(app: &Path, path: &Path) -> String {
    match path.strip_prefix(app) {
        Ok(rel) => rel
            .components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join("/"),
        Err(_) => path.to_string_lossy().replace('\\', "/"),
    }
}

/// `(ELF files scanned, needs above the ceiling applying to each file)`.
/// Symlinks are never followed. `arch` must be supported (validated by
/// [`run`]).
pub fn scan(app: &Path, arch: &str) -> (usize, Vec<Violation>) {
    let mut scanned = 0usize;
    let mut violations = Vec::new();
    let mut stack = vec![app.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let mut names: Vec<PathBuf> = Vec::new();
        if let Ok(entries) = fs::read_dir(&dir) {
            for entry in entries.flatten() {
                names.push(entry.path());
            }
        }
        names.sort();
        for path in names {
            if fs::symlink_metadata(&path)
                .map(|m| m.file_type().is_symlink())
                .unwrap_or(false)
            {
                continue;
            }
            if path.is_dir() {
                stack.push(path);
                continue;
            }
            if !path.is_file() {
                continue;
            }
            let relative = relative_posix(app, &path);
            match version_needs(&path) {
                Ok(None) => {}
                Ok(Some(needs)) => {
                    scanned += 1;
                    let ceilings = ceilings_for(&relative, arch);
                    for need in &needs {
                        if let Some((family, version)) = parse_need(need) {
                            if let Some(ceiling) = ceilings.get(&family) {
                                if version > *ceiling {
                                    violations.push(Violation {
                                        path: relative.clone(),
                                        need: need.clone(),
                                        ceiling: Some(format!(
                                            "{family}_{}",
                                            text(ceiling)
                                        )),
                                    });
                                }
                            }
                        }
                    }
                }
                Err(error) => {
                    scanned += 1;
                    violations.push(Violation {
                        path: relative,
                        need: error,
                        ceiling: None,
                    });
                }
            }
        }
    }
    (scanned, violations)
}

fn help_text() -> String {
    format!(
        "Fail a packaged Linux desktop app that needs a newer glibc than its arch's floor.\n\
         \n\
         usage: glibc_floor --arch {{{}}} APP\n\
         \n\
         APP is electron-builder's unpacked Linux app directory.",
        SUPPORTED_ARCHES.join(",")
    )
}

fn usage_error(message: &str) -> (i32, String, String) {
    (2, String::new(), format!("error: {message}\n"))
}

/// CLI parity entry for upstream `main`: parses `argv` (without the program
/// name) and returns `(exit_code, stdout, stderr)`.
pub fn run(argv: &[String]) -> (i32, String, String) {
    let mut arch: Option<String> = None;
    let mut app: Option<String> = None;
    let mut iter = argv.iter();
    while let Some(arg) = iter.next() {
        if arg == "--arch" {
            match iter.next() {
                Some(value) => arch = Some(value.clone()),
                None => return usage_error("argument --arch: expected one argument"),
            }
        } else if let Some(value) = arg.strip_prefix("--arch=") {
            arch = Some(value.to_string());
        } else if arg == "-h" || arg == "--help" {
            return (0, format!("{}\n", help_text()), String::new());
        } else if arg.starts_with("--") {
            return usage_error(&format!("unrecognized arguments: {arg}"));
        } else if app.is_none() {
            app = Some(arg.clone());
        } else {
            return usage_error(&format!("unrecognized arguments: {arg}"));
        }
    }
    let Some(arch) = arch else {
        return usage_error("the following arguments are required: --arch");
    };
    if !is_supported_arch(&arch) {
        return usage_error(&format!(
            "argument --arch: invalid choice: '{arch}' (choose from 'arm64', 'x64')"
        ));
    }
    let Some(app) = app else {
        return usage_error("the following arguments are required: app");
    };
    let app_path = PathBuf::from(&app);
    if !app_path.is_dir() {
        return usage_error(&format!("{app} is not a directory"));
    }
    let (scanned, violations) = scan(&app_path, &arch);
    let floor = floor_text(&arch).unwrap_or_default();
    let mut stdout = format!("{scanned} ELF files under {app}; linux-{arch} floor {floor}\n");
    for violation in &violations {
        stdout.push_str(&format!("::error::{violation}\n"));
    }
    if violations.is_empty() {
        (0, stdout, String::new())
    } else {
        (
            1,
            stdout,
            format!(
                "{} problem(s) against the linux-{arch} glibc floor\n",
                violations.len()
            ),
        )
    }
}
