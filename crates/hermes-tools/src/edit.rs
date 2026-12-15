//! Exact-match file edit: one replacement, fail-closed on ambiguity.
//!
//! `replace` re-reads the file inside the call, so the match count always
//! reflects current disk content. Callers that read the file first can pass
//! `expected` (the bytes they based the edit on); a mismatch returns
//! [`EditError::Conflict`] instead of editing a changed file.
//!
//! ## Edit invariants
//!
//! - `old` must occur exactly once. Zero occurrences give [`EditError::Missing`];
//!   more than one give [`EditError::Ambiguous`] with the count. The file
//!   is untouched in both cases.
//! - An empty `old` is rejected; `old == new` is a no-op success that leaves
//!   the file untouched (checked after match counting, so missing or
//!   ambiguous matches still error).
//! - Bytes are preserved except for the one replaced span: no trailing
//!   newline is added or removed, and the file mode is preserved by the
//!   atomic write underneath.
//! - Concurrent writers are detected with `expected`, not prevented: the
//!   last writer wins only when it edits current content.
//!
//! ## Limits
//!
//! One call replaces one span: no ranges, no regex, no multi-file edits.
//! Overlapping changes compose as sequential calls, each re-reading the
//! file; a call whose basis went stale fails with [`EditError::Conflict`]
//! (or [`EditError::Missing`] when the old text is gone) instead of
//! merging. There is no dry-run flag: the only side-effect-free calls
//! are the ones that fail closed or match `old == new` exactly.

use std::fmt;
use std::path::Path;

use crate::guard::{display_path, ApprovalMeta, GuardError, Risk, Sandbox};

/// Outcome of one edit.
#[derive(Debug)]
pub struct EditStats {
    /// Canonical path edited.
    pub path: PathBuf,
    /// 1 when bytes changed, 0 when `old == new` (no-op, disk untouched).
    pub replacements: u32,
}

use std::path::PathBuf;

/// Typed edit failures.
#[derive(Debug)]
pub enum EditError {
    /// Path failed sandbox resolution.
    Guard(GuardError),
    /// File does not exist.
    NotFound(PathBuf),
    /// Path is a directory.
    IsDirectory(PathBuf),
    /// Binary content is never edited.
    Binary(PathBuf),
    /// `old` is empty.
    EmptyPattern,
    /// `old` does not occur.
    Missing,
    /// `old` occurs more than once; the count is reported, nothing changed.
    Ambiguous { count: usize },
    /// `expected` does not match current disk content.
    Conflict,
    /// Underlying write failure.
    Write(crate::write::WriteError),
    /// Underlying I/O failure (kind only).
    Io(String),
}

impl fmt::Display for EditError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            EditError::Guard(e) => write!(f, "edit: denied: {e}"),
            EditError::NotFound(p) => write!(f, "edit: not found: {}", display_path(p)),
            EditError::IsDirectory(p) => write!(f, "edit: is a directory: {}", display_path(p)),
            EditError::Binary(p) => write!(f, "edit: binary refused: {}", display_path(p)),
            EditError::EmptyPattern => write!(f, "edit: empty match string"),
            EditError::Missing => write!(f, "edit: match not found"),
            EditError::Ambiguous { count } => {
                write!(f, "edit: match is ambiguous ({count} occurrences)")
            }
            EditError::Conflict => write!(f, "edit: file changed since read"),
            EditError::Write(e) => write!(f, "edit: {e}"),
            EditError::Io(e) => write!(f, "edit: i/o failed: {e}"),
        }
    }
}

impl std::error::Error for EditError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            EditError::Guard(e) => Some(e),
            EditError::Write(e) => Some(e),
            _ => None,
        }
    }
}

/// Approval metadata: path summary, Write risk, deny default.
pub fn approval(path: &Path) -> ApprovalMeta {
    ApprovalMeta {
        summary: format!("edit {}", path.display()),
        risk: Risk::Write,
    }
}

/// Exact-match file edits bound to a sandbox.
/// Implements [`crate::registry::ToolHandler`].
pub struct EditTool {
    /// Sandbox every path resolves against.
    pub sandbox: Sandbox,
}

impl EditTool {
    /// JSON schema for the `edit` tool arguments.
    pub fn arg_schema() -> serde_json::Value {
        serde_json::json!({
            "type": "object",
            "required": ["path", "old", "new"],
            "properties": {
                "path": {"type": "string"},
                "old": {"type": "string"},
                "new": {"type": "string"}
            }
        })
    }
}

impl crate::registry::ToolHandler for EditTool {
    fn call(
        &self,
        args: serde_json::Value,
        _task_id: Option<&str>,
        _user_task: Option<&str>,
    ) -> crate::registry::ToolResult {
        let path = match crate::guard::arg_str(&args, "path") {
            Ok(p) => PathBuf::from(p),
            Err(e) => return crate::registry::ToolResult::Text(format!("error: {e}")),
        };
        let old = match crate::guard::arg_str(&args, "old") {
            Ok(s) => s,
            Err(e) => return crate::registry::ToolResult::Text(format!("error: {e}")),
        };
        let new = match crate::guard::arg_str(&args, "new") {
            Ok(s) => s,
            Err(e) => return crate::registry::ToolResult::Text(format!("error: {e}")),
        };
        match replace(&self.sandbox, &path, &old, &new, None) {
            Ok(s) => crate::registry::ToolResult::Text(format!(
                "edited {} ({} replacement)",
                s.path.display(),
                s.replacements
            )),
            Err(e) => crate::registry::ToolResult::Text(format!("error: {e}")),
        }
    }
}

/// Read `path` through the sandbox for an edit-like operation.
///
/// Resolves, rejects directories, re-checks after resolve, and refuses
/// binary content — the same front half [`replace`] and
/// [`count_matches`] share. Returns the canonical path and the text.
fn load_text(sandbox: &Sandbox, path: &Path) -> Result<(PathBuf, String), EditError> {
    let resolved = sandbox.resolve(path).map_err(EditError::Guard)?;
    let meta = std::fs::metadata(&resolved).map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            EditError::NotFound(resolved.clone())
        } else {
            EditError::Io(format!("{:?}", e.kind()))
        }
    })?;
    if meta.is_dir() {
        return Err(EditError::IsDirectory(resolved));
    }
    sandbox.recheck(&resolved).map_err(EditError::Guard)?;
    let bytes = std::fs::read(&resolved).map_err(|e| EditError::Io(format!("{:?}", e.kind())))?;
    if bytes.contains(&0) || std::str::from_utf8(&bytes).is_err() {
        return Err(EditError::Binary(resolved));
    }
    let current = String::from_utf8(bytes).expect("checked valid UTF-8 above");
    Ok((resolved, current))
}

/// Count occurrences of `old` in `path` without changing anything.
///
/// Task 484's dry run: same guards and binary checks as [`replace`], but
/// any count — zero, one, or many — is data, not an error.
pub fn count_matches(sandbox: &Sandbox, path: &Path, old: &str) -> Result<usize, EditError> {
    if old.is_empty() {
        return Err(EditError::EmptyPattern);
    }
    let (_, current) = load_text(sandbox, path)?;
    Ok(current.matches(old).count())
}

/// Replace the single occurrence of `old` with `new` in `path`.
///
/// When `expected` is `Some`, disk content must equal it or [`EditError::Conflict`]
/// is returned before any match counting.
pub fn replace(
    sandbox: &Sandbox,
    path: &Path,
    old: &str,
    new: &str,
    expected: Option<&[u8]>,
) -> Result<EditStats, EditError> {
    if old.is_empty() {
        return Err(EditError::EmptyPattern);
    }
    let (resolved, current) = load_text(sandbox, path)?;
    if let Some(want) = expected {
        if current.as_bytes() != want {
            return Err(EditError::Conflict);
        }
    }
    let count = current.matches(old).count();
    if count == 0 {
        return Err(EditError::Missing);
    }
    if count > 1 {
        return Err(EditError::Ambiguous { count });
    }
    if old == new {
        // No-op: the single occurrence already holds the wanted bytes.
        return Ok(EditStats {
            path: resolved,
            replacements: 0,
        });
    }
    let updated = current.replacen(old, new, 1);
    crate::write::write(sandbox, &resolved, updated.as_bytes()).map_err(EditError::Write)?;
    Ok(EditStats {
        path: resolved,
        replacements: 1,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    static SEQ: AtomicU64 = AtomicU64::new(0);

    fn sandbox() -> (PathBuf, Sandbox) {
        let dir = std::env::temp_dir().join(format!(
            "hermes-edit-test-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::SeqCst)
        ));
        fs::create_dir_all(&dir).expect("tempdir");
        let sb = Sandbox::new(&dir).expect("sandbox");
        (dir, sb)
    }

    #[test]
    fn whole_file_replace() {
        // Task 482: old spanning the entire content replaces it all.
        let (dir, sb) = sandbox();
        fs::write(dir.join("e.txt"), b"one\ntwo\n").unwrap();
        let stats = replace(&sb, Path::new("e.txt"), "one\ntwo\n", "solo", None).unwrap();
        assert_eq!(stats.replacements, 1);
        assert_eq!(fs::read(dir.join("e.txt")).unwrap(), b"solo");
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn regex_special_chars_are_literal() {
        // Task 483: matching is substring search, never a regex dialect.
        let (dir, sb) = sandbox();
        fs::write(dir.join("e.txt"), b"call (a+b).* now").unwrap();
        // Metacharacters have no special meaning: "(a+b).*" matches only
        // those exact seven characters, nowhere else.
        assert!(matches!(
            replace(&sb, Path::new("e.txt"), "(a+bb).*", "X", None),
            Err(EditError::Missing)
        ));
        // The exact literal text replaces exactly once.
        let stats = replace(&sb, Path::new("e.txt"), "(a+b).*", "X", None).unwrap();
        assert_eq!(stats.replacements, 1);
        assert_eq!(fs::read(dir.join("e.txt")).unwrap(), b"call X now");
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn dry_run_counts_without_changing() {
        // Task 484: zero, one, and many are all data, and the file is
        // never touched.
        let (dir, sb) = sandbox();
        fs::write(dir.join("e.txt"), b"a a a").unwrap();
        assert_eq!(count_matches(&sb, Path::new("e.txt"), "a").unwrap(), 3);
        assert_eq!(count_matches(&sb, Path::new("e.txt"), "zzz").unwrap(), 0);
        assert_eq!(fs::read(dir.join("e.txt")).unwrap(), b"a a a");
        assert!(matches!(
            count_matches(&sb, Path::new("e.txt"), ""),
            Err(EditError::EmptyPattern)
        ));
        assert!(matches!(
            count_matches(&sb, Path::new("ghost.txt"), "a"),
            Err(EditError::NotFound(_))
        ));
        assert!(matches!(
            count_matches(&sb, Path::new("/etc/hosts"), "a"),
            Err(EditError::Guard(_))
        ));
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn single_replace() {
        let (dir, sb) = sandbox();
        fs::write(dir.join("e.txt"), b"alpha beta gamma").unwrap();
        let stats = replace(&sb, Path::new("e.txt"), "beta", "BETA", None).unwrap();
        assert_eq!(stats.replacements, 1);
        assert_eq!(fs::read(dir.join("e.txt")).unwrap(), b"alpha BETA gamma");
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn missing_match_errors() {
        let (dir, sb) = sandbox();
        fs::write(dir.join("e.txt"), b"alpha").unwrap();
        assert!(matches!(
            replace(&sb, Path::new("e.txt"), "zzz", "Z", None),
            Err(EditError::Missing)
        ));
        // File untouched.
        assert_eq!(fs::read(dir.join("e.txt")).unwrap(), b"alpha");
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn ambiguous_match_errors_without_change() {
        let (dir, sb) = sandbox();
        fs::write(dir.join("e.txt"), b"a a a").unwrap();
        match replace(&sb, Path::new("e.txt"), "a", "b", None) {
            Err(EditError::Ambiguous { count }) => assert_eq!(count, 3),
            other => panic!("want Ambiguous, got {other:?}"),
        }
        assert_eq!(fs::read(dir.join("e.txt")).unwrap(), b"a a a");
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn empty_pattern_rejected() {
        let (dir, sb) = sandbox();
        fs::write(dir.join("e.txt"), b"alpha").unwrap();
        assert!(matches!(
            replace(&sb, Path::new("e.txt"), "", "b", None),
            Err(EditError::EmptyPattern)
        ));
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn conflict_on_changed_content() {
        let (dir, sb) = sandbox();
        fs::write(dir.join("e.txt"), b"v1").unwrap();
        let stale = b"v0".to_vec();
        assert!(matches!(
            replace(&sb, Path::new("e.txt"), "v1", "v2", Some(&stale)),
            Err(EditError::Conflict)
        ));
        assert_eq!(fs::read(dir.join("e.txt")).unwrap(), b"v1");
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn expected_matching_bytes_edit() {
        let (dir, sb) = sandbox();
        fs::write(dir.join("e.txt"), b"v1").unwrap();
        let current = b"v1".to_vec();
        replace(&sb, Path::new("e.txt"), "v1", "v2", Some(&current)).unwrap();
        assert_eq!(fs::read(dir.join("e.txt")).unwrap(), b"v2");
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn binary_refused() {
        let (dir, sb) = sandbox();
        fs::write(dir.join("b.bin"), [0u8, 1, 2]).unwrap();
        assert!(matches!(
            replace(&sb, Path::new("b.bin"), "x", "y", None),
            Err(EditError::Binary(_))
        ));
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn outside_sandbox_denied() {
        let (dir, sb) = sandbox();
        assert!(matches!(
            replace(&sb, Path::new("/etc/hosts"), "a", "b", None),
            Err(EditError::Guard(_))
        ));
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn missing_trailing_newline_preserved() {
        let (dir, sb) = sandbox();
        fs::write(dir.join("e.txt"), b"x\ny").unwrap();
        replace(&sb, Path::new("e.txt"), "y", "z", None).unwrap();
        // No newline is added or removed by the edit.
        assert_eq!(fs::read(dir.join("e.txt")).unwrap(), b"x\nz");
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn symlink_swap_between_resolve_and_write_fails() {
        let (dir, sb) = sandbox();
        fs::write(dir.join("inside.txt"), b"v1").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(dir.join("inside.txt"), dir.join("link.txt")).unwrap();
        #[cfg(unix)]
        {
            // Resolve while the link points inside.
            let resolved = sb.resolve(&PathBuf::from("link.txt")).expect("resolve");
            // Swap the link to the outside world.
            std::fs::remove_file(dir.join("link.txt")).unwrap();
            std::os::unix::fs::symlink("/etc/hosts", dir.join("link.txt")).unwrap();
            // The old resolution still names the inside file, but any fresh
            // resolve through the swapped link is denied.
            assert!(sb.recheck(&resolved).is_ok());
            assert!(matches!(
                sb.resolve(&PathBuf::from("link.txt")),
                Err(GuardError::Escape(_)) | Err(GuardError::SymlinkEscape { .. })
            ));
            assert!(matches!(
                replace(&sb, Path::new("link.txt"), "x", "y", None),
                Err(EditError::Guard(_))
            ));
        }
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn hardlink_edit_denied() {
        let (dir, sb) = sandbox();
        fs::write(dir.join("orig.txt"), b"v1").unwrap();
        #[cfg(unix)]
        std::fs::hard_link(dir.join("orig.txt"), dir.join("alias.txt")).unwrap();
        // Editing through either name would change shared bytes.
        #[cfg(unix)]
        assert!(matches!(
            replace(&sb, Path::new("orig.txt"), "v1", "v2", None),
            Err(EditError::Guard(crate::guard::GuardError::Hardlink(_)))
        ));
        #[cfg(unix)]
        assert_eq!(fs::read(dir.join("orig.txt")).unwrap(), b"v1");
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn identical_old_new_is_noop() {
        // Task 273: an edit that changes nothing succeeds without touching disk.
        let (dir, sb) = sandbox();
        fs::write(dir.join("e.txt"), b"alpha").unwrap();
        let before = fs::metadata(dir.join("e.txt")).unwrap();
        let stats = replace(&sb, Path::new("e.txt"), "alpha", "alpha", None).unwrap();
        assert_eq!(stats.replacements, 0);
        assert_eq!(fs::read(dir.join("e.txt")).unwrap(), b"alpha");
        // No rewrite: length and mtime are unchanged.
        let after = fs::metadata(dir.join("e.txt")).unwrap();
        assert_eq!(after.len(), before.len());
        assert_eq!(after.modified().unwrap(), before.modified().unwrap());
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn noop_still_rejects_missing_and_ambiguous() {
        // Match counting runs before the no-op short-circuit (fail closed).
        let (dir, sb) = sandbox();
        fs::write(dir.join("e.txt"), b"a a").unwrap();
        assert!(matches!(
            replace(&sb, Path::new("e.txt"), "zzz", "zzz", None),
            Err(EditError::Missing)
        ));
        assert!(matches!(
            replace(&sb, Path::new("e.txt"), "a", "a", None),
            Err(EditError::Ambiguous { count: 2 })
        ));
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn line_ending_only_edit() {
        // Task 274: an edit touching only line endings works byte-exactly.
        let (dir, sb) = sandbox();
        fs::write(dir.join("e.txt"), b"one\ntwo\n").unwrap();
        let stats = replace(&sb, Path::new("e.txt"), "one\ntwo", "one\r\ntwo", None).unwrap();
        assert_eq!(stats.replacements, 1);
        assert_eq!(fs::read(dir.join("e.txt")).unwrap(), b"one\r\ntwo\n");
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn invalid_utf8_without_nul_refused() {
        // Task 275: non-UTF-8 bytes are refused even with no NUL byte.
        let (dir, sb) = sandbox();
        fs::write(dir.join("e.txt"), [0x66u8, 0xff, 0x66]).unwrap();
        assert!(matches!(
            replace(&sb, Path::new("e.txt"), "f", "g", None),
            Err(EditError::Binary(_))
        ));
        assert_eq!(fs::read(dir.join("e.txt")).unwrap(), [0x66, 0xff, 0x66]);
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn stale_expected_conflicts_after_external_edit() {
        // Tasks 271/272: a second edit based on a stale read (overlapping the
        // first edit's span) gets Conflict, not a silent overwrite.
        let (dir, sb) = sandbox();
        fs::write(dir.join("e.txt"), b"v1 content").unwrap();
        let stale = fs::read(dir.join("e.txt")).unwrap();
        replace(&sb, Path::new("e.txt"), "v1", "v2", Some(&stale)).unwrap();
        assert!(matches!(
            replace(&sb, Path::new("e.txt"), "v1 content", "v3", Some(&stale)),
            Err(EditError::Conflict)
        ));
        assert_eq!(fs::read(dir.join("e.txt")).unwrap(), b"v2 content");
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn error_table() {
        // Task 276: every failure class, one row each.
        let (dir, sb) = sandbox();
        fs::write(dir.join("ok.txt"), b"alpha").unwrap();
        fs::write(dir.join("amb.txt"), b"x x").unwrap();
        fs::write(dir.join("bin.dat"), [0u8, 1]).unwrap();
        fs::create_dir_all(dir.join("sub")).unwrap();
        let stale = b"other".to_vec();
        type Row<'a> = (
            &'a str,
            &'a str,
            &'a str,
            &'a str,
            Option<&'a [u8]>,
            &'a str,
        );
        let cases: Vec<Row> = vec![
            ("missing old", "ok.txt", "zzz", "Z", None, "Missing"),
            ("ambiguous old", "amb.txt", "x", "y", None, "Ambiguous"),
            ("empty old", "ok.txt", "", "y", None, "EmptyPattern"),
            (
                "stale expected",
                "ok.txt",
                "alpha",
                "beta",
                Some(&stale),
                "Conflict",
            ),
            ("binary", "bin.dat", "x", "y", None, "Binary"),
            ("not found", "ghost.txt", "x", "y", None, "NotFound"),
            ("directory", "sub", "x", "y", None, "IsDirectory"),
            ("escape", "../../etc/hosts", "x", "y", None, "Guard"),
        ];
        for (label, path, old, new, expected, want) in cases {
            let got = match replace(&sb, Path::new(path), old, new, expected) {
                Err(EditError::Missing) => "Missing",
                Err(EditError::Ambiguous { .. }) => "Ambiguous",
                Err(EditError::EmptyPattern) => "EmptyPattern",
                Err(EditError::Conflict) => "Conflict",
                Err(EditError::Binary(_)) => "Binary",
                Err(EditError::NotFound(_)) => "NotFound",
                Err(EditError::IsDirectory(_)) => "IsDirectory",
                Err(EditError::Guard(_)) => "Guard",
                other => panic!("{label}: unexpected outcome {other:?}"),
            };
            assert_eq!(got, want, "row {label}");
        }
        fs::remove_dir_all(&dir).ok();
    }
}
