//! Verify the version stamp a bootstrap installer ships, ported from
//! `scripts/verify-bootstrap-version-stamp.py` @ a6d60ed.
//!
//! The bootstrap installers finish with a `complete` stage that writes
//! `.hermes-bootstrap-complete` into the install dir: `{"schemaVersion": 1,
//! "pinnedCommit": <40-hex sha>, "pinnedBranch": <name>, "completedAt":
//! <UTC ISO-8601>}`. This module reads a stamp back and cross-checks it
//! against the installed checkout it describes: `schemaVersion` is 1,
//! `pinnedCommit` is a full lowercase hex sha equal to `git rev-parse HEAD`
//! (or `--expect-commit`), `pinnedBranch` equals the checked-out branch (or
//! `--expect-branch`), `completedAt` parses as an ISO-8601 UTC timestamp,
//! and `install-stamp.json` names the same HEAD commit.
//!
//! DOCUMENTED DIVERGENCES:
//! - Python resolves the git executable once at import (`_GIT`); here it is
//!   cached in a `OnceLock` behind [`git_exe`], same rule.
//! - `subprocess.run(..., timeout=15)` becomes a polling wait that kills the
//!   child on deadline, same 15 s bound.
//! - `datetime.fromisoformat` becomes `chrono` RFC 3339 parsing (trailing
//!   `Z` normalized, `+HHMM`/`+HH` offsets colon-normalized, offset seconds
//!   truncated) with a naive-datetime fallback; anything naive or
//!   non-zero-offset is "not UTC", anything unparseable is "does not parse
//!   as ISO-8601", exactly the upstream branch structure.
//! - Python `repr`/`type.__name__` spellings in error text (`'x'`, `None`,
//!   `True`, `list`, `NoneType`, ...) are reproduced so the FAIL lines read
//!   the same.

use std::env;
use std::fs;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use serde_json::Value;

const GIT_TIMEOUT: Duration = Duration::from_secs(15);

static GIT_EXE: OnceLock<String> = OnceLock::new();

/// `shutil.which`-equivalent: first executable named `binary` on `PATH`.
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
            #[cfg(windows)]
            {
                let _ = &cand;
                return Some(cand);
            }
        }
        #[cfg(windows)]
        {
            let exe = dir.join(format!("{binary}.exe"));
            if exe.is_file() {
                return Some(exe);
            }
        }
    }
    None
}

/// Resolve git to an executable `CreateProcess` can start.
///
/// On sandboxed hosts `PATH` can resolve `git` to a store-app payload copy
/// (e.g. under `C:\Program Files\WindowsApps\...`) that fails to exec
/// outside its package context; prefer a conventional install there.
pub fn git_exe() -> String {
    GIT_EXE
        .get_or_init(|| {
            let mut candidates: Vec<String> = Vec::new();
            if let Some(hit) = which("git") {
                candidates.push(hit.to_string_lossy().into_owned());
            }
            #[cfg(windows)]
            {
                let base = PathBuf::from(
                    env::var("ProgramFiles").unwrap_or_else(|_| r"C:\Program Files".to_string()),
                )
                .join("Git");
                for rel in [Path::new("cmd").join("git.exe"), Path::new("bin").join("git.exe")] {
                    let p = base.join(rel);
                    if p.exists() {
                        candidates.push(p.to_string_lossy().into_owned());
                    }
                }
            }
            for cand in &candidates {
                if !cand.to_lowercase().contains("windowsapps") {
                    return cand.clone();
                }
            }
            candidates.into_iter().next().unwrap_or_else(|| "git".to_string())
        })
        .clone()
}

/// Full lowercase hex sha, exactly 40 chars (`SHA_RE` upstream).
pub fn is_valid_sha(s: &str) -> bool {
    s.len() == 40
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Run git, returning trimmed stdout when the exit status is 0 and the
/// output is non-empty, else `None`. Mirrors upstream `_git`.
fn run_git(repo: &Path, args: &[&str]) -> Option<String> {
    let mut command = Command::new(git_exe());
    command
        .args(args)
        .current_dir(repo)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000); // CREATE_NO_WINDOW
    }
    let mut child = command.spawn().ok()?;
    let deadline = Instant::now() + GIT_TIMEOUT;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return None;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    };
    let mut stdout = String::new();
    if let Some(mut out) = child.stdout.take() {
        let _ = out.read_to_string(&mut stdout);
    }
    if let Some(mut err) = child.stderr.take() {
        let mut sink = String::new();
        let _ = err.read_to_string(&mut sink);
    }
    let value = stdout.trim().to_string();
    if status.success() && !value.is_empty() {
        Some(value)
    } else {
        None
    }
}

/// Python `type(value).__name__` for JSON-decoded stamp values.
fn python_type_name(value: &Value) -> &'static str {
    match value {
        Value::Null => "NoneType",
        Value::Bool(_) => "bool",
        Value::Number(n) => {
            if n.is_i64() || n.is_u64() {
                "int"
            } else {
                "float"
            }
        }
        Value::String(_) => "str",
        Value::Array(_) => "list",
        Value::Object(_) => "dict",
    }
}

/// Python `repr` of a string: single quotes, backslash and quote escapes.
fn py_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('\'');
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '\'' => out.push_str("\\'"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            _ => out.push(ch),
        }
    }
    out.push('\'');
    out
}

/// Python `repr` of a JSON-decoded stamp value.
fn py_repr(value: &Value) -> String {
    match value {
        Value::Null => "None".to_string(),
        Value::Bool(true) => "True".to_string(),
        Value::Bool(false) => "False".to_string(),
        Value::Number(n) => n.to_string(),
        Value::String(s) => py_str(s),
        Value::Array(items) => {
            let inner: Vec<String> = items.iter().map(py_repr).collect();
            format!("[{}]", inner.join(", "))
        }
        Value::Object(map) => {
            let inner: Vec<String> = map.iter().map(|(k, v)| format!("{}: {}", py_str(k), py_repr(v))).collect();
            format!("{{{}}}", inner.join(", "))
        }
    }
}

/// Python `repr` of an optional stamp field (`stamp.get` yields `None`).
fn py_repr_opt(value: Option<&Value>) -> String {
    match value {
        Some(v) => py_repr(v),
        None => "None".to_string(),
    }
}

/// First 12 chars, mirroring upstream `sha[:12]` truncation in messages.
fn short12(s: &str) -> &str {
    s.get(..12).unwrap_or(s)
}

/// Normalize a trailing numeric UTC offset into RFC 3339 shape so `chrono`
/// accepts the `fromisoformat` spellings (`Z`, `+HHMM`, `+HH`, offset
/// seconds). Returns the string to attempt RFC 3339 parsing on.
fn normalize_offset(s: &str) -> String {
    if s.ends_with('Z') || s.ends_with('z') {
        let mut out = s[..s.len() - 1].to_string();
        out.push_str("+00:00");
        return out;
    }
    let sep = s.find('T').or_else(|| s.find(' '));
    let search_from = sep.map(|i| i + 1).unwrap_or(0);
    let tail = &s[search_from..];
    let rel = tail.rfind(|c| c == '+' || c == '-');
    let Some(rel) = rel else {
        return s.to_string();
    };
    let idx = search_from + rel;
    // Skip a date-only `-` (the `YYYY-MM-DD` dashes sit before index 10).
    if idx < 10 {
        return s.to_string();
    }
    let off = &s[idx..];
    if off.len() == 3 && off[1..].bytes().all(|b| b.is_ascii_digit()) {
        // `+HH` -> `+HH:00`.
        return format!("{s}:00");
    }
    if off.len() == 5 && off[1..].bytes().all(|b| b.is_ascii_digit()) {
        // `+HHMM` -> `+HH:MM`.
        return format!("{}:{}", &s[..idx + 3], &s[idx + 3..]);
    }
    if off.len() > 6 && off.as_bytes()[3] == b':' {
        // `+HH:MM:SS[.f]` -> `+HH:MM` (offset seconds are valid upstream).
        return s[..idx + 6].to_string();
    }
    s.to_string()
}

/// Naive `fromisoformat` shapes (no offset): date only or date plus time
/// with a `T`/space separator.
fn parses_naive(s: &str) -> bool {
    const DATETIME_FMTS: [&str; 4] = [
        "%Y-%m-%dT%H:%M:%S%.f",
        "%Y-%m-%d %H:%M:%S%.f",
        "%Y-%m-%dT%H:%M",
        "%Y-%m-%d %H:%M",
    ];
    if DATETIME_FMTS
        .iter()
        .any(|f| chrono::NaiveDateTime::parse_from_str(s, f).is_ok())
    {
        return true;
    }
    chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d").is_ok()
}

/// The `completedAt` failure message, or `None` when the stamp time is an
/// ISO-8601 timestamp at exactly UTC.
fn completed_at_error(completed: &str) -> Option<String> {
    let norm = normalize_offset(completed);
    let mut rfc_candidates = vec![norm.clone()];
    if norm.contains(' ') {
        rfc_candidates.push(norm.replacen(' ', "T", 1));
    }
    for cand in &rfc_candidates {
        if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(cand) {
            if dt.offset().local_minus_utc() != 0 {
                return Some(format!("completedAt {} is not UTC", py_str(completed)));
            }
            return None;
        }
    }
    if parses_naive(&norm) || rfc_candidates[1..].iter().any(|c| parses_naive(c)) {
        return Some(format!("completedAt {} is not UTC", py_str(completed)));
    }
    Some(format!(
        "completedAt {} does not parse as ISO-8601",
        py_str(completed)
    ))
}

/// Read whether the install repo's `install-stamp.json` exists, and its
/// commit. Mirrors upstream `_read_install_stamp`.
pub fn read_install_stamp(repo: &Path) -> (bool, Option<String>) {
    let bytes = match fs::read(repo.join("install-stamp.json")) {
        Err(_) => return (false, None),
        Ok(b) => b,
    };
    let text = match String::from_utf8(bytes) {
        Err(_) => return (false, None),
        Ok(t) => t,
    };
    let text = text.strip_prefix('\u{FEFF}').unwrap_or(&text);
    let stamp: Value = match serde_json::from_str(text) {
        Err(_) => return (false, None),
        Ok(v) => v,
    };
    let map = match stamp.as_object() {
        None => return (false, None),
        Some(m) => m,
    };
    match map.get("commit") {
        Some(Value::String(s)) if !s.is_empty() => (true, Some(s.clone())),
        _ => (true, None),
    }
}

/// Cross-check a bootstrap stamp against the checkout it describes.
///
/// Returns one `FAIL:`-style message per failed check, in upstream order;
/// empty means the stamp tells the truth.
pub fn verify_stamp(
    stamp_path: &Path,
    repo: &Path,
    expect_commit: Option<&str>,
    expect_branch: Option<&str>,
    source_stamp: bool,
) -> Vec<String> {
    let mut errors: Vec<String> = Vec::new();

    let raw = match fs::read(stamp_path) {
        Err(e) => {
            errors.push(format!("cannot read stamp {}: {e}", stamp_path.display()));
            return errors;
        }
        Ok(b) => b,
    };
    let text = match String::from_utf8(raw) {
        Err(e) => {
            errors.push(format!("stamp is not valid JSON: {e}"));
            return errors;
        }
        Ok(t) => t.strip_prefix('\u{FEFF}').map(str::to_string).unwrap_or(t),
    };
    let stamp: Value = match serde_json::from_str(&text) {
        Err(e) => {
            errors.push(format!("stamp is not valid JSON: {e}"));
            return errors;
        }
        Ok(v) => v,
    };
    let map = match stamp.as_object() {
        None => {
            errors.push(format!(
                "stamp top level is {}, expected object",
                python_type_name(&stamp)
            ));
            return errors;
        }
        Some(m) => m,
    };

    if !matches!(map.get("schemaVersion"), Some(v) if v.as_f64() == Some(1.0)) {
        errors.push(format!(
            "schemaVersion {}, expected 1",
            py_repr_opt(map.get("schemaVersion"))
        ));
    }

    let commit: Option<String> = match map.get("pinnedCommit") {
        Some(Value::String(s)) if is_valid_sha(s) => Some(s.clone()),
        other => {
            errors.push(format!(
                "pinnedCommit {} is not a full 40-char lowercase hex sha",
                py_repr_opt(other)
            ));
            None
        }
    };

    let branch: Option<String> = match map.get("pinnedBranch") {
        Some(Value::String(s)) if !s.is_empty() => Some(s.clone()),
        other => {
            errors.push(format!("pinnedBranch {} is empty", py_repr_opt(other)));
            None
        }
    };

    match map.get("completedAt") {
        Some(Value::String(s)) => {
            if let Some(message) = completed_at_error(s) {
                errors.push(message);
            }
        }
        other => {
            errors.push(format!("completedAt {} is missing", py_repr_opt(other)));
        }
    }

    // Cross-check the stamp against the checkout it claims to describe.
    let head = run_git(repo, &["rev-parse", "HEAD"]);
    if let Some(ref pinned) = commit {
        match &head {
            None => errors.push(format!(
                "could not read HEAD of {} to compare with pinnedCommit",
                repo.display()
            )),
            Some(h) if h != pinned => errors.push(format!(
                "pinnedCommit {} != installed HEAD {}",
                short12(pinned),
                short12(h)
            )),
            _ => {}
        }
        if let Some(expected) = expect_commit {
            if pinned != expected {
                errors.push(format!(
                    "pinnedCommit {} != expected {}",
                    short12(pinned),
                    short12(expected)
                ));
            }
        }
    }

    if let Some(ref pinned) = branch {
        if let Some(expected) = expect_branch {
            if pinned != expected {
                errors.push(format!(
                    "pinnedBranch {} != expected {}",
                    py_str(pinned),
                    py_str(expected)
                ));
            }
        } else if let Some(actual) = run_git(repo, &["rev-parse", "--abbrev-ref", "HEAD"]) {
            if actual != "HEAD" && &actual != pinned {
                errors.push(format!(
                    "pinnedBranch {} != checked-out branch {}",
                    py_str(pinned),
                    py_str(&actual)
                ));
            }
        }
    }

    // A working install carries its source identity stamp, and it must tell
    // the truth about the checkout: commit == HEAD. baseVersion is null when
    // no release tag is reachable, exactly as the runtime reports it.
    if source_stamp {
        let (present, canonical_commit) = read_install_stamp(repo);
        if !present {
            errors.push(format!(
                "no {}/install-stamp.json — the install carries no source identity stamp",
                repo.display()
            ));
        } else if canonical_commit.as_deref().unwrap_or("").is_empty() {
            errors.push(format!(
                "{}/install-stamp.json names no commit",
                repo.display()
            ));
        } else if let (Some(h), Some(canonical)) = (head.as_deref(), canonical_commit.as_deref())
        {
            if canonical != h {
                errors.push(format!(
                    "canonical stamp commit {} != installed HEAD {}",
                    short12(canonical),
                    short12(h)
                ));
            }
        }
    }

    errors
}
