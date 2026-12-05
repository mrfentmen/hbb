//! File write tool: atomic writes inside the sandbox.
//!
//! Every write goes temp file → fsync → rename, so a crash never leaves a
//! torn target. Parents are created only when they resolve inside the
//! sandbox. Existing file modes are preserved; new files get `0o644`
//! masked by the process umask.

use std::fmt;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::guard::{ApprovalMeta, GuardError, Risk, Sandbox};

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
    /// Underlying I/O failure (kind only).
    Io(String),
}

impl fmt::Display for WriteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            WriteError::Guard(e) => write!(f, "write: denied: {e}"),
            WriteError::IsDirectory(p) => {
                write!(f, "write: is a directory: {}", p.display())
            }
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
    let target = sandbox.resolve(path).map_err(WriteError::Guard)?;
    let existed = target.exists();
    if existed {
        // TOCTOU guard: the target must not have become a link or special
        // file between resolve and write.
        sandbox.recheck(&target).map_err(WriteError::Guard)?;
        if target.is_dir() {
            return Err(WriteError::IsDirectory(target));
        }
        deny_hardlink(&target)?;
    }
    let parent = target
        .parent()
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| sandbox.root().to_path_buf());
    std::fs::create_dir_all(&parent).map_err(|e| WriteError::Io(format!("{:?}", e.kind())))?;
    // The created parents must still sit inside the root (a planted symlink
    // would redirect them outside).
    let canon_parent = parent
        .canonicalize()
        .map_err(|e| WriteError::Io(format!("{:?}", e.kind())))?;
    if !canon_parent.starts_with(sandbox.root()) {
        return Err(WriteError::Guard(GuardError::Escape(canon_parent)));
    }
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
    let result = write_tmp(&tmp, &target, bytes, mode);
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

/// Refuse to write a file with more than one hard link: the write would
/// change a file the caller did not address. Where the platform cannot
/// report link counts, the check passes.
fn deny_hardlink(target: &std::path::Path) -> Result<(), WriteError> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if let Ok(meta) = std::fs::symlink_metadata(target) {
            if meta.nlink() > 1 {
                return Err(WriteError::Guard(crate::guard::GuardError::Hardlink(
                    target.to_path_buf(),
                )));
            }
        }
    }
    #[cfg(not(unix))]
    let _ = target;
    Ok(())
}

/// Write the temp file, fsync it, apply the mode, and rename over the target.
fn write_tmp(
    tmp: &std::path::Path,
    target: &std::path::Path,
    bytes: &[u8],
    mode: Option<std::fs::Permissions>,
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
        fs::remove_dir_all(&dir).ok();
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
}
