//! Desktop dependency snapshot descriptor for CI transport.
//!
//! PARITY: scripts/ci/desktop_build_cache.py @ a6d60ed (141 LOC, ported 1:1).
//!
//! Actions transports provider directories directly, including pnpm's
//! content-addressed store. Restored bytes are candidates: preparation must
//! still admit them. This module never provisions tools or certifies a cache
//! hit as prepared.
//!
//! DIVERGENCES (same names as upstream):
//! - `current_path` is the identity: `MOVES` at this pin touches none of the
//!   keyed inputs (`scripts/ci`, `pm`, `scripts/build`, `scripts/bundles`,
//!   `apps/desktop/scripts`, `hermes_agent/compat`), so keying by the listed
//!   name and reading where the file lives now is the same operation.
//! - `current_target` uses `std::env::consts::{OS, ARCH}` plus the same
//!   musl/bionic probes upstream runs (ELF `PT_INTERP` of `/bin/sh` and
//!   `/bin/ls`, `cfg!(target_env = "musl")` for the Python-build tie-break,
//!   `/lib/ld-musl-*.so.1`, `ANDROID_API_LEVEL`/`android` for bionic,
//!   Rosetta/`IsWow64Process2` translation checks are not repeated: the Rust
//!   host arch is already the translated view the toolchain executes under).
//! - Host fragment hashes `[os-arch, ImageOS, ImageVersion]` with Python
//!   `json.dumps` separators (`", "`) and `ensure_ascii` string escaping,
//!   not CPython `platform.platform()` text. The contract holds: stable on
//!   one image, misses when the image changes.
//! - CLI arg parsing (`describe --source --cache --work --producer`) lives in
//!   the scripts layer; this crate exposes [`describe_cache`] plus
//!   [`format_file_commands`] (the `GITHUB_OUTPUT` writer) so the transport
//!   keeps one implementation.

use std::collections::BTreeSet;
use std::path::{Component, Path, PathBuf};

use once_cell::sync::Lazy;
use regex::Regex;
use sha2::{Digest, Sha256};

/// Reusable cache domains, in upstream order.
pub const CACHE_DOMAINS: &[&str] = &[
    "tools",
    "python/runtime",
    "python/build",
    "pnpm/store",
    "native",
    "packager",
];

/// Domains used for the `payload-test` producer (no pnpm/build/packager).
pub const PAYLOAD_DOMAINS: &[&str] = &["tools", "python/runtime", "native"];

/// Repo-relative files the exact-input restore key hashes.
pub const INPUT_FILES: &[&str] = &[
    "pnpm-lock.yaml",
    "pnpm-workspace.yaml",
    "pyproject.toml",
    "uv.lock",
    "pm/lock.json",
    "pm/pyproject.toml",
    "pm/uv.lock",
    "scripts/ci/desktop_build_cache.py",
    "scripts/ci/setup_toolchain.py",
    "scripts/ci/pnpm_lock.py",
    "scripts/build/node-deps.mjs",
    "scripts/build/electron-runtime.mjs",
    "scripts/build/pnpm-lock.mjs",
    "scripts/build/node-deps-lock.mjs",
    "scripts/build/node-deps-heartbeat.mjs",
    "scripts/build/node-deps-watcher.mjs",
    "scripts/build/node-deps-relay.mjs",
    "scripts/build/frontend-common.mjs",
    "scripts/build/python.mjs",
    "scripts/build/windows-deps.ps1",
    "scripts/windows-build-deps.ps1",
    "apps/desktop/scripts/stage-native-deps.mjs",
    "apps/desktop/scripts/prepare-packaging-tools.mjs",
    "apps/desktop/scripts/utils.mjs",
    "apps/desktop/scripts/macos-sysroot.mjs",
    "apps/desktop/scripts/build-command-screenshot-monitor.mjs",
    "apps/desktop/scripts/build-hud-modifier-monitor.mjs",
    "apps/desktop/electron/native/command-screenshot-monitor.m",
    "apps/desktop/electron/native/hud-modifier-gesture.h",
    "apps/desktop/electron/native/hud-modifier-gesture.cs",
    "apps/desktop/electron/native/hud-modifier-monitor.m",
    "apps/desktop/electron/native/hud-modifier-monitor-win.cs",
    "apps/desktop/electron/native/hud-modifier-monitor-x11.c",
    "apps/desktop/scripts/windows-bundle-tools.mjs",
    "apps/desktop/scripts/prepared-native-deps.mjs",
    "apps/desktop/scripts/prepared-packaging.mjs",
    "apps/desktop/scripts/prepare-dmgbuild.mjs",
    "apps/desktop/scripts/probe-prepared-native.mjs",
    "scripts/releases/versioning.py",
    "scripts/releases/semver.py",
    "scripts/releases/bundle_env.py",
    "scripts/releases/commit_build.py",
    "scripts/termux/deb_version.py",
    "hermes_cli/__init__.py",
    "hermes_cli/release_channels.py",
    "hermes_cli/update_channel.py",
    "hermes_cli/runtime_state.py",
    "hermes_constants.py",
    "hermes_platform/__init__.py",
    "hermes_platform/resolver/__init__.py",
    "hermes_platform/resolver/base.py",
    "hermes_platform/resolver/core.py",
    "hermes_platform/resolver/known_dirs.py",
    "hermes_agent/__init__.py",
];

/// Python packages preparation owns keyed whole: a new module inside one of
/// these needs no list edit.
pub const INPUT_GLOBS: &[&str] = &[
    "pm/*.py",
    "scripts/bundles/*.py",
    "scripts/build/*.py",
    "apps/desktop/scripts/*.py",
    "hermes_agent/compat/*.py",
];

/// Fail-closed descriptor error. Text matches upstream `ValueError` bodies.
#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct CacheError(String);

impl CacheError {
    fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

/// Cache transport descriptor returned by [`describe_cache`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CacheDescription {
    pub target: String,
    pub paths: Vec<String>,
    pub restore_keys: Vec<String>,
    pub key: String,
}

static ENTRY_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"^('(?:[^']|'')*'|\"(?:[^\"]|\\.)*\"|[^'\"\s].*?):(?: (.*))?$")
        .expect("ENTRY regex")
});
static TOP_LEVEL_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"^(?:\w.*?|'(?:[^']|'')*'|\"(?:[^\"]|\\.)*\"):(?: .*)?$")
        .expect("TOP_LEVEL regex")
});
static DOC_SEP_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?m)^---\r?\n").expect("document separator regex"));

fn unquote_key(key: &str) -> Result<String, CacheError> {
    if key.len() >= 2 && key.starts_with('\'') && key.ends_with('\'') {
        Ok(key[1..key.len() - 1].replace("''", "'"))
    } else if key.len() >= 2 && key.starts_with('"') && key.ends_with('"') {
        serde_json::from_str::<String>(key)
            .map_err(|e| CacheError::new(format!("pnpm-lock.yaml: bad key {key:?}: {e}")))
    } else {
        Ok(key.to_owned())
    }
}

fn document_lines(text: &str) -> Result<Vec<String>, CacheError> {
    let docs: Vec<&str> = DOC_SEP_RE
        .split(text)
        .filter(|part| !part.trim().is_empty())
        .collect();
    if docs.len() != 1 {
        return Err(CacheError::new(format!(
            "pnpm-lock.yaml: expected one YAML document, found {}",
            docs.len()
        )));
    }
    let lines: Vec<String> = docs[0].lines().map(str::to_owned).collect();
    let version = lines
        .iter()
        .find(|line| line.starts_with("lockfileVersion:"));
    if version.map(String::as_str) != Some("lockfileVersion: '9.0'") {
        let got = version.cloned().unwrap_or_else(|| "lockfileVersion <missing>".to_owned());
        return Err(CacheError::new(format!(
            "pnpm-lock.yaml: unsupported {got}"
        )));
    }
    Ok(lines)
}

fn section_body_lines(text: &str, name: &str) -> Result<Vec<String>, CacheError> {
    let lines = document_lines(text)?;
    let header = format!("{name}:");
    let Some(start) = lines.iter().position(|line| *line == header) else {
        return Ok(Vec::new());
    };
    let mut body = Vec::new();
    for line in lines.iter().skip(start + 1) {
        if !body.is_empty()
            && body
                .last()
                .is_some_and(|last: &String| last.starts_with("  ? "))
            && line.starts_with("  : ")
        {
            let key = body.pop().expect("nonempty")[4..].to_owned();
            let value = line[4..].to_owned();
            if value == "{}" {
                body.push(format!("  {key}: {{}}"));
            } else {
                body.push(format!("  {key}:"));
                body.push(format!("    {value}"));
            }
            continue;
        }
        if line.starts_with(' ') || line.trim().is_empty() {
            body.push(line.clone());
        } else if TOP_LEVEL_RE.is_match(line) {
            break;
        } else {
            return Err(CacheError::new(format!(
                "pnpm-lock.yaml: unreadable {name} line: {line}"
            )));
        }
    }
    Ok(body)
}

/// Keys of a top-level lock map (`importers`, `packages`).
pub fn section_keys(text: &str, name: &str) -> Result<Vec<String>, CacheError> {
    let mut keys = Vec::new();
    for line in section_body_lines(text, name)? {
        if line.trim().is_empty() || line.starts_with("   ") {
            continue;
        }
        let inner = if line.starts_with("  ") && line.len() >= 2 {
            &line[2..]
        } else {
            return Err(CacheError::new(format!(
                "pnpm-lock.yaml: unreadable {name} line: {line}"
            )));
        };
        let caps = ENTRY_RE.captures(inner).ok_or_else(|| {
            CacheError::new(format!("pnpm-lock.yaml: unreadable {name} line: {line}"))
        })?;
        keys.push(unquote_key(&caps[1])?);
    }
    Ok(keys)
}

fn lexically_normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// `Path.resolve(strict=False)`: absolute, `.`/`..` normalized, symlinks of
/// the existing prefix resolved.
fn resolve_path(path: &Path) -> PathBuf {
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("/"))
            .join(path)
    };
    if let Ok(canonical) = std::fs::canonicalize(&abs) {
        return canonical;
    }
    let mut ancestor = abs.as_path();
    let mut tail: Vec<std::ffi::OsString> = Vec::new();
    while ancestor.parent().is_some() && std::fs::canonicalize(ancestor).is_err() {
        if let Some(name) = ancestor.file_name() {
            tail.push(name.to_os_string());
        }
        if let Some(parent) = ancestor.parent() {
            ancestor = parent;
        } else {
            break;
        }
    }
    match std::fs::canonicalize(ancestor) {
        Ok(root) => {
            let mut out = root;
            for part in tail.iter().rev() {
                out.push(part);
            }
            lexically_normalize(&out)
        }
        Err(_) => lexically_normalize(&abs),
    }
}

fn is_valid_producer(producer: &str) -> bool {
    let bytes = producer.as_bytes();
    if bytes.is_empty() || bytes.len() > 64 {
        return false;
    }
    if !bytes[0].is_ascii_alphanumeric() {
        return false;
    }
    bytes[1..]
        .iter()
        .all(|b| b.is_ascii_alphanumeric() || *b == b'.' || *b == b'_' || *b == b'-')
}

/// The repo-relative files the exact-input restore key hashes.
pub fn input_files(source: &Path, importers: &[String]) -> Vec<String> {
    let mut files = BTreeSet::new();
    for name in INPUT_FILES {
        files.insert((*name).to_owned());
    }
    for pattern in INPUT_GLOBS {
        let Some((dir, suffix)) = pattern.split_once('/') else {
            continue;
        };
        if suffix != "*.py" {
            continue;
        }
        let dir_path = source.join(dir);
        let Ok(entries) = std::fs::read_dir(&dir_path) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            if path.extension().and_then(|e| e.to_str()) != Some("py") {
                continue;
            }
            if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                files.insert(format!("{dir}/{name}"));
            }
        }
    }
    for importer in importers {
        let trimmed = importer.trim_end_matches('/');
        if trimmed.is_empty() || trimmed == "." {
            files.insert("package.json".to_owned());
        } else {
            files.insert(format!("{trimmed}/package.json"));
        }
    }
    files.into_iter().collect()
}

fn read_source_bytes(source: &Path, name: &str) -> Result<Vec<u8>, CacheError> {
    let path = source.join(name);
    if !path.is_file() {
        return Ok(b"<missing>".to_vec());
    }
    std::fs::read(&path).map_err(|e| CacheError::new(format!("cannot read {name}: {e}")))
}

/// Coarse lookup hint over the exact-input files, not a receipt.
pub fn input_digest(source: &Path, importers: &[String]) -> Result<String, CacheError> {
    let mut digest = Sha256::new();
    for name in input_files(source, importers) {
        digest.update(name.as_bytes());
        digest.update(b"\0");
        digest.update(read_source_bytes(source, &name)?);
        digest.update(b"\0");
    }
    Ok(digest
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

/// Reject glob/escape/control bytes and unresolved (symlinked, `.`, `..`,
/// relative) cache paths.
pub fn cache_path(path: &Path) -> Result<String, CacheError> {
    let text = path.to_string_lossy();
    if text
        .chars()
        .any(|c| matches!(c, '*' | '?' | '[' | ']' | '!' | '\r' | '\n' | '\0'))
    {
        return Err(CacheError::new(format!("unsafe cache path: {path:?}")));
    }
    if resolve_path(path) != path {
        return Err(CacheError::new(format!("unsafe cache path: {path:?}")));
    }
    Ok(path.to_string_lossy().into_owned())
}

fn host_fragment() -> String {
    let os_arch = format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH);
    let image_os = std::env::var("ImageOS").unwrap_or_default();
    let image_version = std::env::var("ImageVersion").unwrap_or_default();
    let mut out = String::from("[");
    push_json_string(&mut out, &os_arch);
    out.push_str(", ");
    push_json_string(&mut out, &image_os);
    out.push_str(", ");
    push_json_string(&mut out, &image_version);
    out.push(']');
    let digest = Sha256::digest(out.as_bytes());
    digest
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>()
        .chars()
        .take(16)
        .collect()
}

/// Python-compatible `ensure_ascii` string escaping for the host payload.
fn push_json_string(out: &mut String, value: &str) {
    out.push('"');
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if ('\u{20}'..='\u{7e}').contains(&c) => out.push(c),
            c if (c as u32) <= 0xffff => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c => {
                let offset = c as u32 - 0x10000;
                let high = 0xd800 + (offset >> 10);
                let low = 0xdc00 + (offset & 0x3ff);
                out.push_str(&format!("\\u{high:04x}\\u{low:04x}"));
            }
        }
    }
    out.push('"');
}

fn elf_loader_is_musl(binary: &Path) -> Option<bool> {
    let data = std::fs::read(binary).ok()?;
    if data.len() < 64 || &data[0..4] != b"\x7fELF" {
        return None;
    }
    let little = match data[5] {
        1 => true,
        2 => false,
        _ => return None,
    };
    let is64 = match data[4] {
        1 => false,
        2 => true,
        _ => return None,
    };
    let u16_at = |off: usize| -> Option<u16> {
        let b: [u8; 2] = data.get(off..off + 2)?.try_into().ok()?;
        Some(if little {
            u16::from_le_bytes(b)
        } else {
            u16::from_be_bytes(b)
        })
    };
    let u32_at = |off: usize| -> Option<u32> {
        let b: [u8; 4] = data.get(off..off + 4)?.try_into().ok()?;
        Some(if little {
            u32::from_le_bytes(b)
        } else {
            u32::from_be_bytes(b)
        })
    };
    let u64_at = |off: usize| -> Option<u64> {
        let b: [u8; 8] = data.get(off..off + 8)?.try_into().ok()?;
        Some(if little {
            u64::from_le_bytes(b)
        } else {
            u64::from_be_bytes(b)
        })
    };
    let (table_offset, entry_size, count) = if is64 {
        (u64_at(32)? as usize, u16_at(58)? as usize, u16_at(60)? as usize)
    } else {
        (u32_at(28)? as usize, u16_at(42)? as usize, u16_at(44)? as usize)
    };
    let prog_struct = if is64 { 56 } else { 32 };
    if entry_size < prog_struct {
        return None;
    }
    let file_size = data.len();
    if table_offset.checked_add(entry_size.checked_mul(count)?)? > file_size {
        return None;
    }
    for index in 0..count {
        let base = table_offset + index * entry_size;
        let (kind, offset, size) = if is64 {
            (
                u32_at(base)?,
                u64_at(base + 8)? as usize,
                u64_at(base + 32)? as usize,
            )
        } else {
            (
                u32_at(base)?,
                u32_at(base + 4)? as usize,
                u32_at(base + 16)? as usize,
            )
        };
        if kind != 3 {
            continue;
        }
        if offset.checked_add(size)? > file_size {
            return None;
        }
        let loader = std::str::from_utf8(
            &data[offset..offset + size].split(|b| *b == 0).next().unwrap_or(&[]),
        )
        .ok()?;
        if loader.contains("ld-musl-") {
            return Some(true);
        }
        if loader.contains("ld-linux") {
            return Some(false);
        }
        return None;
    }
    None
}

fn native_linux_uses_musl() -> Option<bool> {
    for candidate in [Path::new("/bin/sh"), Path::new("/bin/ls")] {
        let verdict = elf_loader_is_musl(candidate);
        if verdict.is_some() {
            return verdict;
        }
    }
    None
}

fn is_bionic_libc() -> bool {
    if std::env::consts::OS == "android" {
        return true;
    }
    std::env::var("ANDROID_API_LEVEL")
        .map(|v| !v.trim().is_empty())
        .unwrap_or(false)
}

fn is_musl_libc() -> bool {
    if let Some(native) = native_linux_uses_musl() {
        return native;
    }
    if cfg!(target_env = "musl") {
        return true;
    }
    std::fs::read_dir("/lib").map_or(false, |entries| {
        entries.flatten().any(|entry| {
            entry.file_name().to_string_lossy().starts_with("ld-musl-")
                && entry.file_name().to_string_lossy().ends_with(".so.1")
        })
    })
}

/// Runner target triple (`win32-x64`, `linux-arm64-musl`, ...).
pub fn current_target() -> Result<String, CacheError> {
    let arch = match std::env::consts::ARCH {
        "aarch64" | "arm64" => "arm64",
        "x86_64" | "x64" | "amd64" => "x64",
        other => {
            return Err(CacheError::new(format!(
                "unsupported architecture: {other}"
            )));
        }
    };
    if std::env::consts::OS == "windows" {
        return Ok(format!("win32-{arch}"));
    }
    if std::env::consts::OS == "macos" {
        return Ok(format!("darwin-{arch}"));
    }
    if is_bionic_libc() {
        return Ok(format!("linux-{arch}-bionic"));
    }
    if is_musl_libc() {
        return Ok(format!("linux-{arch}-musl"));
    }
    Ok(format!("linux-{arch}"))
}

fn read_lock_text(source: &Path) -> Result<String, CacheError> {
    let bytes = std::fs::read(source.join("pnpm-lock.yaml"))
        .map_err(|e| CacheError::new(format!("cannot read pnpm-lock.yaml: {e}")))?;
    let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&bytes);
    String::from_utf8(bytes.to_vec())
        .map_err(|e| CacheError::new(format!("pnpm-lock.yaml is not UTF-8: {e}")))
}

/// Describe the desktop dependency snapshot without provisioning anything.
pub fn describe_cache(
    source: &Path,
    cache: &Path,
    producer: &str,
    work: Option<&Path>,
) -> Result<CacheDescription, CacheError> {
    if !is_valid_producer(producer) {
        return Err(CacheError::new(
            "producer must be a nonempty cache namespace",
        ));
    }
    let source = resolve_path(source);
    let cache = resolve_path(cache);
    if let Ok(home) = std::env::var("HERMES_HOME") {
        if !home.is_empty() && cache.starts_with(resolve_path(Path::new(&home))) {
            return Err(CacheError::new("cache must be separate from HERMES_HOME"));
        }
    }
    let payload_only = producer == "payload-test";
    let importers = if payload_only {
        Vec::new()
    } else {
        section_keys(&read_lock_text(&source)?, "importers")?
    };
    let domains: &[&str] = if payload_only {
        PAYLOAD_DOMAINS
    } else {
        CACHE_DOMAINS
    };
    let mut paths = Vec::with_capacity(domains.len());
    for domain in domains {
        paths.push(cache_path(&cache.join(domain))?);
    }
    let check_outside = |name: &str, private: Option<PathBuf>| -> Result<(), CacheError> {
        if let Some(private) = private {
            let resolved = resolve_path(&private);
            if paths.iter().any(|root| resolved.starts_with(Path::new(root))) {
                return Err(CacheError::new(format!(
                    "{name} must be outside every reusable cache path"
                )));
            }
        }
        Ok(())
    };
    check_outside("source", Some(source.clone()))?;
    check_outside("work", work.map(resolve_path))?;
    check_outside(
        "HERMES_HOME",
        std::env::var("HERMES_HOME")
            .ok()
            .filter(|h| !h.is_empty())
            .map(|h| PathBuf::from(h)),
    )?;
    let target = current_target()?;
    let host = host_fragment();
    let prefix = format!("desktop-inputs-v1-{producer}-{target}-{host}-");
    let digest = input_digest(&source, &importers)?;
    let input_prefix = format!("{prefix}{digest}-");
    let run = format!(
        "{}-{}-{}",
        std::env::var("GITHUB_RUN_ID").unwrap_or_else(|_| "local".to_owned()),
        std::env::var("GITHUB_RUN_ATTEMPT").unwrap_or_else(|_| "1".to_owned()),
        std::env::var("GITHUB_JOB").unwrap_or_else(|_| "desktop".to_owned()),
    );
    Ok(CacheDescription {
        target,
        paths,
        restore_keys: vec![input_prefix.clone(), prefix],
        key: format!("{input_prefix}{run}"),
    })
}

/// `setup_toolchain.file_commands`: single-line `key=value` exports.
pub fn format_file_commands(values: &[(&str, &str)]) -> Result<String, CacheError> {
    let mut out = String::new();
    for (key, value) in values {
        if key.chars().any(|c| matches!(c, '\r' | '\n' | '\0'))
            || value.chars().any(|c| matches!(c, '\r' | '\n' | '\0'))
        {
            return Err(CacheError::new(format!(
                "invalid GitHub file command: {key:?}"
            )));
        }
        out.push_str(key);
        out.push('=');
        out.push_str(value);
        out.push('\n');
    }
    Ok(out)
}
