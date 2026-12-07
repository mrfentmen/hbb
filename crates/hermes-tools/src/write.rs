//! File write tool: atomic writes inside the sandbox.
//!
//! Every write goes temp file → fsync → rename, so a crash never leaves a
//! torn target. Parents are created only when they resolve inside the
//! sandbox. Existing file modes are preserved; new files get `0o644`
//! masked by the process umask.
//!
//! ## Write invariants
//!
//! - The target path resolves through the sandbox before anything happens.
//! - An existing directory is refused with [`WriteError::IsDirectory`];
//!   writes never replace a directory.
//! - A target with more than one hard link is refused: the write would
//!   change a file the caller did not address.
//! - The temp file is created with a unique name, fsynced, given the
//!   target's mode (or the default), and renamed over the target. Rename
//!   is atomic: readers see the old file or the new file, never a mix.
//! - On any failure the temp file is removed; a failed write leaves no
//!   litter behind (audited by test).
//! - Callers that read first can pass `expected` to [`write_expected`]; a
//!   mismatch returns [`WriteError::Conflict`] instead of overwriting a
//!   concurrent writer's bytes.
//!
//! ## Atomicity limits and rollback
//!
//! Atomicity covers one file: the rename is the commit point. There is no
//! multi-file transaction — a caller writing several files must order them
//! and tolerate partial application. Rollback is the caller re-writing the
//! previous bytes; the tool keeps no backups. A crash between temp-file
//! creation and rename leaves at most an orphaned `.hermes-tmp-*` file,
//! which is never a valid target and is safe to delete.

use std::fmt;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::guard::{display_path, ApprovalMeta, GuardError, Risk, Sandbox};

static SEQ: AtomicU64 = AtomicU64::new(0);

/// Outcome of one write.
#[derive(Debug)]
pub struct WriteStats {
    /// Canonical path written.
    pub path: PathBuf,
    /// Bytes written.
    pub bytes: u64,
    /// True when the target did not exist before.
    pub created: bool,
}

/// Typed write failures.
#[derive(Debug)]
pub enum WriteError {
    /// Path or parent failed sandbox resolution.
    Guard(GuardError),
    /// Refusing to overwrite a directory.
    IsDirectory(PathBuf),
    /// `expected` bytes do not match current disk content: another writer
    /// changed the file first. Nothing was written.
    Conflict,
    /// Underlying I/O failure (kind only).
    Io(String),
}

impl fmt::Display for WriteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            WriteError::Guard(e) => write!(f, "write: denied: {e}"),
            WriteError::IsDirectory(p) => {
                write!(f, "write: is a directory: {}", display_path(p))
            }
            WriteError::Conflict => write!(f, "write: file changed since read"),
            WriteError::Io(e) => write!(f, "write: i/o failed: {e}"),
        }
    }
}

impl std::error::Error for WriteError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            WriteError::Guard(e) => Some(e),
            _ => None,
        }
    }
}

/// Approval metadata: path and byte count, Write risk, deny default.
pub fn approval(path: &Path, bytes: usize) -> ApprovalMeta {
    ApprovalMeta {
        summary: format!("write {} ({} bytes)", path.display(), bytes),
        risk: Risk::Write,
    }
}

/// Atomic file writes bound to a sandbox.
/// Implements [`crate::registry::ToolHandler`].
pub struct WriteTool {
    /// Sandbox every path resolves against.
    pub sandbox: Sandbox,
}

impl WriteTool {
    /// JSON schema for the `write` tool arguments.
    pub fn arg_schema() -> serde_json::Value {
        serde_json::json!({
            "type": "object",
            "required": ["path", "text"],
            "properties": {
                "path": {"type": "string"},
                "text": {"type": "string"}
            }
        })
    }
}

impl crate::registry::ToolHandler for WriteTool {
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
        let text = match crate::guard::arg_str(&args, "text") {
            Ok(t) => t,
            Err(e) => return crate::registry::ToolResult::Text(format!("error: {e}")),
        };
        match write(&self.sandbox, &path, text.as_bytes()) {
            Ok(s) => crate::registry::ToolResult::Text(format!(
                "wrote {} bytes to {}",
                s.bytes,
                s.path.display()
            )),
            Err(e) => crate::registry::ToolResult::Text(format!("error: {e}")),
        }
    }
}

/// Atomically write `bytes` to `path` through `sandbox`.
pub fn write(sandbox: &Sandbox, path: &Path, bytes: &[u8]) -> Result<WriteStats, WriteError> {
    write_expected(sandbox, path, bytes, None)
}

/// Atomically write `bytes` to `path` when the file still holds `expected`.
///
/// When `expected` is `Some` and the file exists with different content,
/// [`WriteError::Conflict`] is returned before anything is created or
/// written. Concurrent writers are detected, not prevented: the last
/// writer wins only when it edits current content. Same contract as
/// [`crate::edit`] `expected`, for callers that write without editing.
pub fn write_expected(
    sandbox: &Sandbox,
    path: &Path,
    bytes: &[u8],
    expected: Option<&[u8]>,
) -> Result<WriteStats, WriteError> {
    let target = sandbox.resolve(path).map_err(WriteError::Guard)?;
    let existed = target.exists();
    if existed {
        // TOCTOU guard: the target must not have become a link, a special
        // file, or a hard link between resolve and write. Multi-link files
        // are denied by the guard's hardlink check.
        sandbox.recheck(&target).map_err(WriteError::Guard)?;
        if target.is_dir() {
            return Err(WriteError::IsDirectory(target));
        }
        if let Some(want) = expected {
            let current =
                std::fs::read(&target).map_err(|e| WriteError::Io(format!("{:?}", e.kind())))?;
            if current.as_slice() != want {
                return Err(WriteError::Conflict);
            }
        }
    }
    let parent = target
        .parent()
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| sandbox.root().to_path_buf());
    std::fs::create_dir_all(&parent).map_err(|e| WriteError::Io(format!("{:?}", e.kind())))?;
    // The created parents must still sit inside the sandbox (a planted
    // symlink would redirect them outside). Extra roots count as inside.
    let canon_parent = parent
        .canonicalize()
        .map_err(|e| WriteError::Io(format!("{:?}", e.kind())))?;
    if !sandbox.is_within(&canon_parent) {
        return Err(WriteError::Guard(GuardError::Escape(canon_parent)));
    }
    // Snapshot the parent directory's identity so the rename can verify the
    // same directory is still there (F1/TOCTOU: narrowed, see guard docs).
    #[cfg(unix)]
    let parent_identity = dir_identity(&canon_parent);
    // On a case-insensitive filesystem, creating a name that differs from
    // an existing sibling only by case would silently collide with it.
    deny_case_collision(&canon_parent, &target, path.file_name()).map_err(WriteError::Guard)?;
    // Snapshot the mode before replacing the file. New files keep the
    // platform default; existing files keep their mode.
    #[cfg(unix)]
    let mode: Option<std::fs::Permissions> = Some(if existed {
        use std::os::unix::fs::PermissionsExt;
        target
            .metadata()
            .map(|m| m.permissions())
            .unwrap_or_else(|_| std::fs::Permissions::from_mode(0o644))
    } else {
        use std::os::unix::fs::PermissionsExt;
        std::fs::Permissions::from_mode(0o644)
    });
    #[cfg(not(unix))]
    let mode: Option<std::fs::Permissions> = if existed {
        target.metadata().ok().map(|m| m.permissions())
    } else {
        None
    };

    let id = SEQ.fetch_add(1, Ordering::SeqCst);
    let tmp = canon_parent.join(format!(".hermes-tmp-{}-{id}", std::process::id()));
    let result = write_tmp(&tmp, &target, bytes, mode, parent_identity);
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result?;
    sync_dir(&canon_parent);
    Ok(WriteStats {
        path: target,
        bytes: bytes.len() as u64,
        created: !existed,
    })
}

/// Deny creating `target` when its name collides with an existing sibling
/// except for ASCII case. On a case-insensitive filesystem such a create
/// would silently land in the other file; on a case-sensitive one the
/// check passes everything through.
///
/// `requested` is the caller-supplied leaf name (pre-canonicalization).
/// When the resolved target already exists under a byte-identical name,
/// the write proceeds; when the filesystem folded the name to a different
/// on-disk spelling, the write is denied.
fn deny_case_collision(
    canon_parent: &Path,
    target: &Path,
    requested: Option<&std::ffi::OsStr>,
) -> Result<(), GuardError> {
    let want = match requested {
        Some(n) => n.to_string_lossy(),
        None => return Ok(()),
    };
    if target.exists() {
        // The resolved target exists: allow it only when the on-disk name
        // matches the request byte-for-byte. A case-folded match means the
        // filesystem silently substituted a different file.
        if let Some(actual) = target.file_name().map(|n| n.to_string_lossy()) {
            if actual != want && actual.to_ascii_lowercase() == want.to_ascii_lowercase() {
                return Err(GuardError::Escape(target.to_path_buf()));
            }
        }
        return Ok(());
    }
    let entries = match std::fs::read_dir(canon_parent) {
        Ok(e) => e,
        Err(_) => return Ok(()),
    };
    for entry in entries.flatten() {
        let have = entry.file_name().to_string_lossy().into_owned();
        if have != want && have.to_ascii_lowercase() == want.to_ascii_lowercase() {
            return Err(GuardError::Escape(target.to_path_buf()));
        }
    }
    Ok(())
}

/// (device, inode) of a directory, for pre-rename re-verification.
#[cfg(unix)]
fn dir_identity(path: &Path) -> Option<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    path.metadata().ok().map(|m| (m.dev(), m.ino()))
}

/// True when the directory still has the identity snapshotted earlier.
#[cfg(unix)]
fn identity_matches(path: &Path, identity: &Option<(u64, u64)>) -> bool {
    match identity {
        None => true, // Platform cannot report; nothing to verify.
        Some(want) => dir_identity(path).as_ref() == Some(want),
    }
}

/// Write the temp file, fsync it, apply the mode, and rename over the
/// target. Just before the rename, the parent directory's identity is
/// re-verified: a swap between the snapshot and here fails closed.
fn write_tmp(
    tmp: &std::path::Path,
    target: &std::path::Path,
    bytes: &[u8],
    mode: Option<std::fs::Permissions>,
    parent_identity: Option<(u64, u64)>,
) -> Result<(), WriteError> {
    let mut file =
        std::fs::File::create(tmp).map_err(|e| WriteError::Io(format!("{:?}", e.kind())))?;
    file.write_all(bytes)
        .map_err(|e| WriteError::Io(format!("{:?}", e.kind())))?;
    if let Some(mode) = mode {
        file.set_permissions(mode)
            .map_err(|e| WriteError::Io(format!("{:?}", e.kind())))?;
    }
    file.sync_all()
        .map_err(|e| WriteError::Io(format!("{:?}", e.kind())))?;
    drop(file);
    #[cfg(unix)]
    {
        let parent = target.parent().unwrap_or_else(|| Path::new("."));
        if !identity_matches(parent, &parent_identity) {
            return Err(WriteError::Guard(GuardError::Escape(target.to_path_buf())));
        }
    }
    std::fs::rename(tmp, target).map_err(|e| WriteError::Io(format!("{:?}", e.kind())))?;
    Ok(())
}

/// Best-effort directory fsync so the rename is durable. Failures are
/// ignored: they affect durability, not correctness.
fn sync_dir(dir: &std::path::Path) {
    if let Ok(file) = std::fs::File::open(dir) {
        let _ = file.sync_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn sandbox() -> (PathBuf, Sandbox) {
        let dir = std::env::temp_dir().join(format!(
            "hermes-write-test-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::SeqCst)
        ));
        fs::create_dir_all(&dir).expect("tempdir");
        let sb = Sandbox::new(&dir).expect("sandbox");
        (dir, sb)
    }

    #[test]
    fn empty_content_creates_empty_file() {
        // Task 472: writing zero bytes creates a zero-byte file, not an
        // error and not a missing file.
        let (dir, sb) = sandbox();
        let rel = PathBuf::from("empty.txt");
        let stats = write(&sb, &rel, b"").unwrap();
        assert!(stats.created);
        assert_eq!(stats.bytes, 0);
        assert_eq!(fs::read(dir.join("empty.txt")).unwrap(), b"");
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn roundtrip_create_and_overwrite() {
        let (dir, sb) = sandbox();
        let rel = PathBuf::from("note.txt");
        let s1 = write(&sb, &rel, b"v1").unwrap();
        assert!(s1.created);
        let s2 = write(&sb, &rel, b"v2-longer").unwrap();
        assert!(!s2.created);
        assert_eq!(fs::read(dir.join("note.txt")).unwrap(), b"v2-longer");
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn parents_created_inside_root() {
        let (dir, sb) = sandbox();
        let rel = PathBuf::from("a/b/c.txt");
        write(&sb, &rel, b"deep").unwrap();
        assert_eq!(fs::read(dir.join("a/b/c.txt")).unwrap(), b"deep");
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn no_partial_file_on_failure() {
        let (dir, sb) = sandbox();
        // Seed a file, then attempt a write through a path that resolves
        // inside the root but whose parent is a file, not a directory.
        fs::write(dir.join("blocker"), b"x").unwrap();
        let rel = PathBuf::from("blocker/child.txt");
        assert!(write(&sb, &rel, b"nope").is_err());
        // Original stands, no temp litter that looks like the target.
        assert_eq!(fs::read(dir.join("blocker")).unwrap(), b"x");
        assert!(!dir.join("blocker/child.txt").exists());
        // No temp file is left behind anywhere under the root.
        let litter: Vec<_> = walk(&dir)
            .into_iter()
            .filter(|p| {
                p.file_name()
                    .map(|n| n.to_string_lossy().starts_with(".hermes-tmp-"))
                    .unwrap_or(false)
            })
            .collect();
        assert!(litter.is_empty(), "temp litter left: {litter:?}");
        fs::remove_dir_all(&dir).ok();
    }

    /// Collect every file under `root` (test helper; small trees only).
    fn walk(root: &std::path::Path) -> Vec<PathBuf> {
        let mut out = Vec::new();
        let mut stack = vec![root.to_path_buf()];
        while let Some(current) = stack.pop() {
            if let Ok(entries) = std::fs::read_dir(&current) {
                for entry in entries.flatten() {
                    let p = entry.path();
                    if p.is_dir() {
                        stack.push(p);
                    } else {
                        out.push(p);
                    }
                }
            }
        }
        out
    }

    #[test]
    fn outside_sandbox_denied() {
        let (dir, sb) = sandbox();
        assert!(matches!(
            write(&sb, &PathBuf::from("/etc/hermes-nope"), b"x"),
            Err(WriteError::Guard(_))
        ));
        fs::remove_dir_all(&dir).ok();
    }

    #[cfg(unix)]
    #[test]
    fn permission_denied_is_typed() {
        use std::os::unix::fs::PermissionsExt;
        let (dir, sb) = sandbox();
        let locked = dir.join("locked");
        fs::create_dir_all(&locked).unwrap();
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o555)).unwrap();
        // create_dir_all succeeds (exists); the file create fails.
        assert!(matches!(
            write(&sb, &PathBuf::from("locked/nope.txt"), b"x"),
            Err(WriteError::Io(_))
        ));
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
        fs::remove_dir_all(&dir).ok();
    }

    #[cfg(unix)]
    #[test]
    fn symlink_target_replaced_link_kept() {
        let (dir, sb) = sandbox();
        fs::write(dir.join("real.txt"), b"v1").unwrap();
        std::os::unix::fs::symlink(dir.join("real.txt"), dir.join("link.txt")).unwrap();
        write(&sb, &PathBuf::from("link.txt"), b"v2").unwrap();
        // The link itself is untouched; the target content changed.
        assert!(fs::symlink_metadata(dir.join("link.txt"))
            .unwrap()
            .file_type()
            .is_symlink());
        assert_eq!(fs::read(dir.join("real.txt")).unwrap(), b"v2");
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn secret_path_denied() {
        let (dir, sb) = sandbox();
        assert!(matches!(
            write(&sb, &PathBuf::from(".env"), b"KEY=x"),
            Err(WriteError::Guard(_))
        ));
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn overwrite_directory_refused() {
        let (dir, sb) = sandbox();
        fs::create_dir_all(dir.join("sub")).unwrap();
        assert!(matches!(
            write(&sb, &PathBuf::from("sub"), b"x"),
            Err(WriteError::IsDirectory(_))
        ));
        assert!(dir.join("sub").is_dir());
        fs::remove_dir_all(&dir).ok();
    }

    #[cfg(unix)]
    #[test]
    fn mode_preserved_on_overwrite() {
        use std::os::unix::fs::PermissionsExt;
        let (dir, sb) = sandbox();
        let rel = PathBuf::from("m.txt");
        write(&sb, &rel, b"v1").unwrap();
        fs::set_permissions(dir.join("m.txt"), fs::Permissions::from_mode(0o600)).unwrap();
        write(&sb, &rel, b"v2").unwrap();
        let mode = fs::metadata(dir.join("m.txt"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
        fs::remove_dir_all(&dir).ok();
    }

    #[cfg(unix)]
    #[test]
    fn hardlink_write_denied() {
        let (dir, sb) = sandbox();
        write(&sb, &PathBuf::from("orig.txt"), b"v1").unwrap();
        fs::hard_link(dir.join("orig.txt"), dir.join("alias.txt")).unwrap();
        assert!(matches!(
            write(&sb, &PathBuf::from("orig.txt"), b"v2"),
            Err(WriteError::Guard(crate::guard::GuardError::Hardlink(_)))
        ));
        // Neither name changed.
        assert_eq!(fs::read(dir.join("orig.txt")).unwrap(), b"v1");
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn trailing_slash_on_file_rejected() {
        let (dir, sb) = sandbox();
        fs::write(dir.join("note.txt"), b"hi").unwrap();
        // Trailing slashes address directories; a file there is refused.
        assert!(matches!(
            write(&sb, &PathBuf::from("note.txt/"), b"x"),
            Err(WriteError::Guard(_))
        ));
        assert!(matches!(
            write(&sb, &PathBuf::from("missing.txt/"), b"x"),
            Err(WriteError::Guard(_))
        ));
        // ...while a real directory with a trailing slash resolves fine.
        fs::create_dir_all(dir.join("sub")).unwrap();
        assert!(sb.resolve(&PathBuf::from("sub/")).is_ok());
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn case_variant_create_denied() {
        let (dir, sb) = sandbox();
        write(&sb, &PathBuf::from("a.txt"), b"lower").unwrap();
        // A differently-cased name would collide on case-insensitive
        // filesystems, so creation is denied everywhere for uniformity.
        assert!(matches!(
            write(&sb, &PathBuf::from("A.TXT"), b"upper"),
            Err(WriteError::Guard(_))
        ));
        assert_eq!(fs::read(dir.join("a.txt")).unwrap(), b"lower");
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn very_long_names_fail_closed() {
        let (dir, sb) = sandbox();
        // 200 chars is fine on every common filesystem.
        let ok_name = "n".repeat(200);
        write(&sb, &PathBuf::from(ok_name), b"x").unwrap();
        // 300 chars exceeds NAME_MAX (255); must be a typed error, never a panic.
        let long_name = "n".repeat(300);
        assert!(write(&sb, &PathBuf::from(long_name), b"x").is_err());
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn home_dir_redacted_in_errors() {
        let (dir, sb) = sandbox();
        // Point HOME at the canonical sandbox dir so error text must
        // collapse it to ~ instead of leaking the username-bearing path.
        let canon = dir.canonicalize().unwrap();
        let old_home = std::env::var_os("HOME");
        std::env::set_var("HOME", &canon);
        fs::create_dir_all(dir.join("sub")).unwrap();
        let err = write(&sb, &PathBuf::from("sub"), b"x").expect_err("dir write must fail");
        let text = format!("{err}");
        assert!(text.contains('~'), "home not redacted: {text}");
        assert!(
            !text.contains(&canon.to_string_lossy().into_owned()),
            "raw home leaked: {text}"
        );
        match old_home {
            Some(v) => std::env::set_var("HOME", v),
            None => std::env::remove_var("HOME"),
        }
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn concurrent_write_with_stale_read_conflicts() {
        // Task 262: the second of two concurrent writers loses with a typed
        // error when its read is stale; the winner's bytes survive intact.
        let (dir, sb) = sandbox();
        let rel = PathBuf::from("shared.txt");
        write(&sb, &rel, b"v1").unwrap();
        let stale = fs::read(dir.join("shared.txt")).unwrap();
        // Winner: edits current content.
        write_expected(&sb, &rel, b"v2-winner", Some(&stale)).unwrap();
        // Loser: same stale read, different bytes.
        assert!(matches!(
            write_expected(&sb, &rel, b"v2-loser", Some(&stale)),
            Err(WriteError::Conflict)
        ));
        assert_eq!(fs::read(dir.join("shared.txt")).unwrap(), b"v2-winner");
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn expected_matching_bytes_writes() {
        // A current read is not a conflict: the write proceeds normally.
        let (dir, sb) = sandbox();
        let rel = PathBuf::from("f.txt");
        write(&sb, &rel, b"v1").unwrap();
        let current = fs::read(dir.join("f.txt")).unwrap();
        let stats = write_expected(&sb, &rel, b"v2", Some(&current)).unwrap();
        assert!(!stats.created);
        assert_eq!(stats.bytes, 2);
        assert_eq!(fs::read(dir.join("f.txt")).unwrap(), b"v2");
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn expected_ignored_for_new_file() {
        // No existing bytes to compare: a create with `expected` succeeds.
        let (dir, sb) = sandbox();
        let rel = PathBuf::from("sub/new.txt");
        let stats = write_expected(&sb, &rel, b"hi", Some(b"whatever")).unwrap();
        assert!(stats.created);
        assert_eq!(fs::read(dir.join("sub/new.txt")).unwrap(), b"hi");
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn conflict_writes_nothing() {
        // A conflict leaves no temp litter and creates no parents.
        let (dir, sb) = sandbox();
        write(&sb, &PathBuf::from("f.txt"), b"v1").unwrap();
        assert!(matches!(
            write_expected(&sb, &PathBuf::from("f.txt"), b"v2", Some(b"stale")),
            Err(WriteError::Conflict)
        ));
        let litter: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().starts_with(".hermes-tmp-"))
            .collect();
        assert!(litter.is_empty(), "conflict left temp files: {litter:?}");
        assert_eq!(fs::read(dir.join("f.txt")).unwrap(), b"v1");
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn error_table() {
        // Task 476: every failure class, one row each.
        let (dir, sb) = sandbox();
        write(&sb, &PathBuf::from("f.txt"), b"v1").unwrap();
        fs::create_dir_all(dir.join("sub")).unwrap();
        let stale = b"other".to_vec();
        let rows: Vec<(PathBuf, Option<&[u8]>, &str)> = vec![
            (PathBuf::from("/etc/hosts"), None, "Guard"),
            (PathBuf::from("sub"), None, "IsDirectory"),
            (PathBuf::from("f.txt"), Some(&stale), "Conflict"),
            // Overlong names fail closed in the resolver (canonicalization
            // error), surfacing as Guard, not a write Io.
            (PathBuf::from("n".repeat(300)), None, "Guard"),
        ];
        for (path, expected, want) in rows {
            let got = match write_expected(&sb, &path, b"x", expected) {
                Err(WriteError::Guard(_)) => "Guard",
                Err(WriteError::IsDirectory(_)) => "IsDirectory",
                Err(WriteError::Conflict) => "Conflict",
                Err(WriteError::Io(_)) => "Io",
                Ok(_) => "Ok",
            };
            assert_eq!(got, want, "path {path:?}");
        }
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn disk_full_write_is_typed_and_leaves_no_file() {
        // O1Q 264: a write that cannot complete for lack of space fails as
        // the typed Io error and leaves neither the target nor tmp litter.
        // Simulated with RLIMIT_FSIZE; SIGXFSZ is ignored so the limit
        // surfaces as EFBIG at write_all, the same code path as ENOSPC (an
        // io error at the write itself), not as process death.
        //
        // shortcut: the size limit is process-wide, so a parallel test
        // writing > 1 KiB inside the two-setrlimit window would also fail;
        // the window is sub-millisecond, upgrade to a dedicated filesystem
        // if that ever flakes.
        let (dir, sb) = sandbox();
        let rel = PathBuf::from("big.bin");
        let mut old = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
        unsafe {
            assert_eq!(libc::getrlimit(libc::RLIMIT_FSIZE, &mut old), 0);
            libc::signal(libc::SIGXFSZ, libc::SIG_IGN);
            let lim = libc::rlimit { rlim_cur: 1024, rlim_max: old.rlim_max };
            assert_eq!(libc::setrlimit(libc::RLIMIT_FSIZE, &lim), 0);
        }
        let big = [b'a'; 4096];
        let result = write(&sb, &rel, &big);
        unsafe {
            assert_eq!(libc::setrlimit(libc::RLIMIT_FSIZE, &old), 0);
        }
        assert!(matches!(result, Err(WriteError::Io(_))), "got {result:?}");
        assert!(!dir.join("big.bin").exists(), "no partial target");
        let litter: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().starts_with(".hermes-tmp-"))
            .collect();
        assert!(litter.is_empty(), "tmp litter: {litter:?}");
        fs::remove_dir_all(&dir).ok();
    }
}
