//! OS-marked test lister, ported from
//! `scripts/ci/list_os_marked_tests.py` @ a6d60ed (135 LOC).
//!
//! Chosen module name: `list_os_marked_tests` (leaf name of the upstream
//! script, no collision in `crates/hermes-tools/src/`).
//!
//! Upstream decides which `test_*.py` files the marked-OS CI lane imports:
//! a file matches when a quoted spec inside a `mark.platforms(...)` call
//! covers the lane platform the way the conftest gate resolves it
//! (`"posix"` covers linux+macos, `"any"` covers all lanes, `"not X"`
//! lists on every lane). `-m platforms` plus the conftest skips remain the
//! authoritative selector; this module only decides import scope.
//! Over-selecting is harmless; under-selecting drops coverage, so empty
//! selection is an error.
//!
//! Divergences: none. Directory walk uses `std::fs::read_dir`
//! recursion (`os.walk` skip-on-vanish semantics); file text decodes as
//! UTF-8 lossy with a stripped BOM (`utf-8-sig`, `errors="replace"`);
//! output paths keep the root's relativity with POSIX separators.

use std::collections::HashSet;
use std::fmt;
use std::path::{Path, PathBuf};

/// Lane names accepted on the command line, in upstream order.
pub const VALID_PLATFORMS: [&str; 3] = ["linux", "macos", "windows"];

/// Hosts a bare (non-negated) spec leaf admits, keyed like upstream
/// `_SPEC_HOSTS` (lane name, not `sys.platform` value).
fn leaf_hosts(leaf: &str) -> &'static [&'static str] {
    match leaf {
        "linux" => &["linux"],
        "macos" => &["macos"],
        "windows" => &["windows"],
        "posix" => &["linux", "macos"],
        "any" => &["linux", "macos", "windows"],
        _ => &[],
    }
}

/// True for the three lane names.
pub fn is_valid_platform(platform: &str) -> bool {
    VALID_PLATFORMS.contains(&platform)
}

/// Lane names a spec admits; `not X` admits every lane but X's
/// (unknown leaf admits none, so `not <unknown>` admits all).
/// Mirrors upstream `spec_hosts`.
pub fn spec_hosts(spec: &str) -> HashSet<&'static str> {
    let negated = spec.startswith("not ");
    let leaf = if negated {
        spec["not ".len()..].trim()
    } else {
        spec
    };
    let hosts = leaf_hosts(leaf);
    if negated {
        VALID_PLATFORMS
            .iter()
            .filter(|p| !hosts.contains(**p))
            .copied()
            .collect()
    } else {
        hosts.iter().copied().collect()
    }
}

/// Extract the quoted-string content of one `mark.platforms(...)` argument
/// span (up to the first `)`, mirroring `[^)]*`), both quote kinds.
fn quoted_in_span(span: &str, out: &mut HashSet<String>) {
    let bytes = span.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i];
        if c == b'"' || c == b'\'' {
            let quote = c;
            let mut j = i + 1;
            while j < bytes.len() && bytes[j] != quote {
                j += 1;
            }
            if j < bytes.len() {
                let raw = &span[i + 1..j];
                let spec = raw.trim().to_lowercase();
                out.insert(spec);
                i = j + 1;
                continue;
            }
            break;
        }
        i += 1;
    }
}

/// Every quoted spec inside the `mark.platforms(...)` calls of a file.
/// Keyword values (`arch="arm64"`) come along; they resolve to no host.
pub fn gated_specs(text: &str) -> HashSet<String> {
    let mut out = HashSet::new();
    let needle = "mark.platforms(";
    let mut start = 0;
    while let Some(pos) = text[start..].find(needle) {
        let span_start = start + pos + needle.len();
        let rest = &text[span_start..];
        let end = rest.find(')').unwrap_or(rest.len());
        quoted_in_span(&rest[..end], &mut out);
        start = span_start + end + 1;
        if start >= text.len() {
            break;
        }
    }
    out
}

/// True when some spec covers `platform` — or is negated (a negated spec
/// lists on every lane since it admits all the others while the named lane
/// harmlessly keeps its import). Mirrors upstream `file_gates_on`.
pub fn file_gates_on(text: &str, platform: &str) -> bool {
    gated_specs(text).iter().any(|spec| {
        spec_hosts(spec).contains(platform) || spec.starts_with("not ")
    })
}

/// Decode like `read_text(encoding="utf-8-sig", errors="replace")`.
fn decode_sig_lossy(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    text.strip_prefix('\u{FEFF}').unwrap_or(&text).to_string()
}

/// Return every `test_*.py` under `root` gating on `platform`, sorted.
/// Unreadable files are skipped; vanishing directories are skipped, not
/// failed (upstream `os.walk` semantics, not `Path.rglob`).
pub fn find_marked_files(platform: &str, root: &Path) -> Vec<PathBuf> {
    let mut hits = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let entries = match std::fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(_) => continue,
        };
        for entry in entries {
            let entry = match entry {
                Ok(entry) => entry,
                Err(_) => continue,
            };
            let path = entry.path();
            let file_type = match entry.file_type() {
                Ok(ft) => ft,
                Err(_) => continue,
            };
            if file_type.is_dir() {
                stack.push(path);
                continue;
            }
            if !file_type.is_file() && !file_type.is_symlink() {
                continue;
            }
            let fname = match path.file_name().and_then(|n| n.to_str()) {
                Some(n) => n,
                None => continue,
            };
            if !(fname.starts_with("test_") && fname.ends_with(".py")) {
                continue;
            }
            let bytes = match std::fs::read(&path) {
                Ok(b) => b,
                Err(_) => continue,
            };
            if file_gates_on(&decode_sig_lossy(&bytes), platform) {
                hits.push(path);
            }
        }
    }
    hits.sort();
    hits
}

/// Render a hit with POSIX separators, keeping the root's relativity
/// (relative root yields repo-relative lines; absolute root yields
/// absolute lines), mirroring upstream `path.as_posix()`.
pub fn posix_path(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

/// Selection failures with the upstream stderr texts and exit codes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ListError {
    /// Unknown lane name (exit 2).
    UnknownPlatform(String),
    /// Tests root is not a directory (exit 2).
    NoSuchDirectory(PathBuf),
    /// Zero files gated on the platform (exit 1).
    NoMatches { platform: String, root: PathBuf },
}

impl ListError {
    /// Upstream process exit code.
    pub fn exit_code(&self) -> i32 {
        match self {
            Self::UnknownPlatform(_) | Self::NoSuchDirectory(_) => 2,
            Self::NoMatches { .. } => 1,
        }
    }
}

impl fmt::Display for ListError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownPlatform(platform) => write!(
                f,
                "unknown platform '{}'; valid: {}",
                platform,
                VALID_PLATFORMS.join(", ")
            ),
            Self::NoSuchDirectory(root) => {
                write!(f, "no such directory: {}", root.display())
            }
            Self::NoMatches { platform, root } => write!(
                f,
                "no test files gate on '{}' under {} \u{2014} \
                 either the spec vocabulary changed or selection is broken",
                platform,
                root.display()
            ),
        }
    }
}

impl std::error::Error for ListError {}

/// Select and render hits: the `main()` success path without I/O on
/// stdout/stderr. Errors carry the upstream message and exit code.
pub fn list_marked_tests(platform: &str, root: &Path) -> Result<Vec<String>, ListError> {
    if !is_valid_platform(platform) {
        return Err(ListError::UnknownPlatform(platform.to_string()));
    }
    if !root.is_dir() {
        return Err(ListError::NoSuchDirectory(root.to_path_buf()));
    }
    let hits = find_marked_files(platform, root);
    if hits.is_empty() {
        return Err(ListError::NoMatches {
            platform: platform.to_string(),
            root: root.to_path_buf(),
        });
    }
    Ok(hits.iter().map(|p| posix_path(p)).collect())
}
