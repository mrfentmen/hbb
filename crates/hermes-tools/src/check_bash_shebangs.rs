//! Require PATH-resolved Bash in scripts, ported from
//! `scripts/check_bash_shebangs.py` @ a6d60ed (51 LOC).
//!
//! Nix and other non-FHS environments need not provide Bash at a fixed bin
//! path. The scan covers tracked text, including extensionless scripts and
//! embedded shell payloads: any line containing `#!/bin/bash` or
//! `#!/usr/bin/bash` (with spaces or tabs allowed after `#!`) is a
//! violation. `#!/usr/bin/env bash` is the portable replacement.
//!
//! DOCUMENTED DIVERGENCES:
//! - Upstream `check` raises when git fails; here git failure surfaces as
//!   an `io::Error` so callers map it instead of catching an exception.
//! - Tracked names are decoded with lossy UTF-8; upstream uses
//!   `surrogateescape`. Non-UTF-8 names still resolve to the same file on
//!   disk for ASCII prefixes and never panic here.
//! - Lines split on `\n` with a trailing `\r` stripped; upstream
//!   `bytes.splitlines` also splits on vertical tab, form feed, and other
//!   Unicode boundaries, which do not occur in tracked shell text.
//! - Unreadable files are skipped; upstream `read_bytes` would raise.

use std::fs;
use std::io;
use std::path::Path;
use std::process::Command;

/// The portable replacement every finding points at.
pub const REPLACEMENT: &str = "#!/usr/bin/env bash";

/// Format one finding: `{relative}:{lineno}: use #!/usr/bin/env bash`.
pub fn finding(relative: &str, lineno: usize) -> String {
    format!("{relative}:{lineno}: use {REPLACEMENT}")
}

/// Summary line printed after the findings.
pub fn summary(violations: usize) -> String {
    format!("Bash shebang check: {violations} violation(s)")
}

fn is_word_byte(b: u8) -> bool {
    matches!(b, b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'_')
}

/// Mirror of `FIXED_BASH = rb"#![ \t]*/(?:usr/)?bin/bash\b"`: true when
/// any `#!` in the line is followed by optional spaces/tabs, `/`, an
/// optional `usr/` prefix, and `bin/bash` ended by a non-word byte.
pub fn line_has_fixed_bash(line: &[u8]) -> bool {
    let mut i = 0;
    while i + 2 <= line.len() {
        if line[i] == b'#' && line[i + 1] == b'!' {
            let mut j = i + 2;
            while j < line.len() && (line[j] == b' ' || line[j] == b'\t') {
                j += 1;
            }
            if j < line.len() && line[j] == b'/' {
                j += 1;
                if line[j..].starts_with(b"usr/") {
                    j += 4;
                }
                if line[j..].starts_with(b"bin/bash") {
                    let end = j + 8;
                    if end == line.len() || !is_word_byte(line[end]) {
                        return true;
                    }
                }
            }
        }
        i += 1;
    }
    false
}

/// Scan one file's bytes, returning its findings. Binary files (any NUL
/// byte) yield no findings, mirroring the upstream skip.
pub fn scan_bytes(relative: &str, data: &[u8]) -> Vec<String> {
    if data.contains(&0) {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut lineno = 0;
    for chunk in data.split(|b| *b == b'\n') {
        lineno += 1;
        let line = match chunk.last() {
            Some(b'\r') => &chunk[..chunk.len() - 1],
            _ => chunk,
        };
        if line_has_fixed_bash(line) {
            out.push(finding(relative, lineno));
        }
    }
    out
}

/// Scan every git-tracked file under `root`, mirroring upstream `check`.
/// Symlinks, non-files (missing, directories), and binary files are
/// skipped; untracked files are never listed by `git ls-files`.
pub fn check(root: &Path) -> io::Result<Vec<String>> {
    let output = Command::new("git")
        .arg("ls-files")
        .arg("-z")
        .current_dir(root)
        .output()?;
    if !output.status.success() {
        return Err(io::Error::other("git ls-files failed"));
    }
    let mut findings = Vec::new();
    for name in output.stdout.split(|b| *b == 0) {
        if name.is_empty() {
            continue;
        }
        let relative = String::from_utf8_lossy(name).into_owned();
        let path = root.join(&relative);
        let meta = match fs::symlink_metadata(&path) {
            Ok(meta) => meta,
            Err(_) => continue,
        };
        if meta.file_type().is_symlink() || !meta.is_file() {
            continue;
        }
        let data = match fs::read(&path) {
            Ok(data) => data,
            Err(_) => continue,
        };
        findings.extend(scan_bytes(&relative, &data));
    }
    Ok(findings)
}
