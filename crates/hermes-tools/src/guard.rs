//! Filesystem sandbox guards for local tools.
//!
//! Every local tool resolves caller-supplied paths through [`Sandbox`].
//! Denials are fail-closed: traversal, symlink escape, device files,
//! FIFOs, sockets, and secret-store paths all return an error and the
//! tool must not touch the path.

use std::fmt;
use std::path::{Component, Path, PathBuf};

/// Denial reason for a rejected path.
#[derive(Debug)]
pub enum GuardError {
    /// Path escapes the workspace root (or root itself is unusable).
    Escape(PathBuf),
    /// A symlink inside the resolved path points outside the root.
    SymlinkEscape { link: PathBuf, target: PathBuf },
    /// Device file, FIFO, or socket.
    SpecialFile(PathBuf),
    /// Secret-store path (credentials, keys, auth state).
    SecretPath(PathBuf),
    /// Underlying I/O failure while resolving.
    Io(std::io::Error),
}

impl fmt::Display for GuardError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            GuardError::Escape(p) => write!(f, "path escapes workspace: {}", p.display()),
            GuardError::SymlinkEscape { link, target } => write!(
                f,
                "symlink escapes workspace: {} -> {}",
                link.display(),
                target.display()
            ),
            GuardError::SpecialFile(p) => write!(f, "refused special file: {}", p.display()),
            GuardError::SecretPath(p) => write!(f, "refused secret-store path: {}", p.display()),
            GuardError::Io(e) => write!(f, "path resolution failed: {e}"),
        }
    }
}

impl std::error::Error for GuardError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            GuardError::Io(e) => Some(e),
            _ => None,
        }
    }
}

/// A canonicalized workspace root that every tool path must stay inside.
#[derive(Debug, Clone)]
pub struct Sandbox {
    root: PathBuf,
}

impl Sandbox {
    /// Canonicalize `root` and adopt it as the sandbox. Fails closed when
    /// the root does not exist or is not a directory.
    pub fn new(root: &Path) -> Result<Self, GuardError> {
        let root = root.canonicalize().map_err(GuardError::Io)?;
        if !root.is_dir() {
            return Err(GuardError::Escape(root));
        }
        Ok(Sandbox { root })
    }

    /// Workspace root (canonicalized).
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Resolve a caller-supplied path against the root.
    ///
    /// Handles absolute and relative input, missing leaf components (for
    /// file creation), intermediate symlinks, and secret/special files.
    /// The returned path is canonical for existing files; for new files it
    /// is the normalized join under the root with every existing ancestor
    /// verified.
    pub fn resolve(&self, path: &Path) -> Result<PathBuf, GuardError> {
        reject_bare_dotdot(path)?;
        let joined = if path.is_absolute() {
            path.to_path_buf()
        } else {
            self.root.join(path)
        };
        // A symlink that points outside the root gets its own denial.
        if std::fs::symlink_metadata(&joined)
            .map(|m| m.file_type().is_symlink())
            .unwrap_or(false)
        {
            if let Ok(target) = joined.canonicalize() {
                if !target.starts_with(&self.root) {
                    return Err(GuardError::SymlinkEscape {
                        link: joined,
                        target,
                    });
                }
            }
        }
        // Existing path (file, dir, or symlink itself): canonicalize and check.
        match joined.canonicalize() {
            Ok(canon) => {
                self.check_within(&canon)?;
                self.check_secret(&canon)?;
                self.check_special(&canon)?;
                Ok(canon)
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => self.resolve_new(&joined),
            Err(e) => Err(GuardError::Io(e)),
        }
    }

    /// Resolve a path whose leaf (or more) does not exist yet.
    fn resolve_new(&self, joined: &Path) -> Result<PathBuf, GuardError> {
        // Find nearest existing ancestor and canonicalize it.
        let mut existing = joined;
        let mut missing: Vec<&std::ffi::OsStr> = Vec::new();
        loop {
            if existing.symlink_metadata().is_ok() {
                break;
            }
            match existing.parent() {
                Some(parent) if parent != existing => {
                    if let Some(name) = existing.file_name() {
                        missing.push(name);
                    }
                    existing = parent;
                }
                _ => return Err(GuardError::Escape(joined.to_path_buf())),
            }
            if missing.len() > 512 {
                return Err(GuardError::Escape(joined.to_path_buf()));
            }
        }
        let canon_base = existing.canonicalize().map_err(GuardError::Io)?;
        self.check_within(&canon_base)?;
        // Missing components are plain names; no symlink can hide in a
        // nonexistent component, but only Normal parts are accepted.
        let mut out = canon_base;
        for name in missing.iter().rev() {
            out.push(name);
        }
        self.check_within(&out)?;
        self.check_secret(&out)?;
        // A nonexistent leaf cannot be a device yet; creation guards re-check.
        Ok(out)
    }

    /// Re-check an existing resolved path just before use (TOCTOU guard).
    /// Callers creating files must call this after `resolve` and before write.
    pub fn recheck(&self, resolved: &Path) -> Result<(), GuardError> {
        let meta = resolved.symlink_metadata().map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                GuardError::Escape(resolved.to_path_buf())
            } else {
                GuardError::Io(e)
            }
        })?;
        if meta.file_type().is_symlink() {
            let target = resolved.canonicalize().map_err(GuardError::Io)?;
            self.check_within(&target)?;
            self.check_secret(&target)?;
            self.check_special(&target)?;
            return Ok(());
        }
        self.check_within(resolved)?;
        self.check_secret(resolved)?;
        self.check_special(resolved)?;
        Ok(())
    }
    fn check_within(&self, canon: &Path) -> Result<(), GuardError> {
        if canon.starts_with(&self.root) {
            Ok(())
        } else {
            Err(GuardError::Escape(canon.to_path_buf()))
        }
    }

    fn check_secret(&self, canon: &Path) -> Result<(), GuardError> {
        for comp in canon.components() {
            let name = match comp {
                Component::Normal(n) => n.to_string_lossy(),
                _ => continue,
            };
            if name == ".env"
                || name == "auth.json"
                || name == "secrets"
                || name == ".ssh"
                || name.ends_with(".pem")
                || name.ends_with(".key")
                || name.ends_with(".p12")
                || name.ends_with(".pfx")
            {
                return Err(GuardError::SecretPath(canon.to_path_buf()));
            }
        }
        Ok(())
    }

    fn check_special(&self, canon: &Path) -> Result<(), GuardError> {
        let meta = match std::fs::symlink_metadata(canon) {
            Ok(m) => m,
            Err(_) => return Ok(()), // vanished; resolve/recheck owns the error
        };
        if is_special(&meta.file_type()) {
            return Err(GuardError::SpecialFile(canon.to_path_buf()));
        }
        Ok(())
    }
}

/// Reject paths that start with `..` before joining. Absolute escapes are
/// caught by canonical comparison; this is the cheap early denial.
fn reject_bare_dotdot(path: &Path) -> Result<(), GuardError> {
    if matches!(path.components().next(), Some(Component::ParentDir)) {
        return Err(GuardError::Escape(path.to_path_buf()));
    }
    Ok(())
}

#[cfg(unix)]
fn is_special(ft: &std::fs::FileType) -> bool {
    use std::os::unix::fs::FileTypeExt;
    ft.is_block_device() || ft.is_char_device() || ft.is_fifo() || ft.is_socket()
}

#[cfg(not(unix))]
fn is_special(ft: &std::fs::FileType) -> bool {
    // Fail closed where the platform cannot report special files: only
    // regular files and directories pass.
    !(ft.is_file() || ft.is_dir() || ft.is_symlink())
}

/// Risk class for approval prompts. Deny is the default decision.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Risk {
    /// Reads nothing sensitive, changes nothing.
    Read,
    /// Creates, modifies, or deletes data.
    Write,
    /// Runs a subprocess.
    Execute,
}

/// Approval metadata attached to a tool call: a redacted one-line summary
/// (never argument bytes or file content), the risk class, and the choices
/// offered to the approver. Deny is always present and always default.
#[derive(Debug, Clone)]
pub struct ApprovalMeta {
    /// Redacted one-line summary.
    pub summary: String,
    /// Risk class.
    pub risk: Risk,
}

impl ApprovalMeta {
    /// Choices offered, in order. The last one is the default.
    pub fn choices(&self) -> [&'static str; 2] {
        ["allow-once", "deny"]
    }

    /// Default decision: deny.
    pub fn default_choice(&self) -> &'static str {
        "deny"
    }
}

/// Redact secret-looking values in model-facing text.
///
/// Covers `key = value` credentials, bearer tokens, and well-known token
/// formats (AWS keys, GitHub tokens, Slack tokens, `sk-` secrets).
/// Plain words like "secret" alone are left intact; only shaped values
/// are replaced, with `[REDACTED]`.
pub fn redact_secrets(text: &str) -> String {
    use std::sync::OnceLock;
    struct Rules {
        kv: regex::Regex,
        bearer: regex::Regex,
        token: regex::Regex,
    }
    static RULES: OnceLock<Rules> = OnceLock::new();
    let rules = RULES.get_or_init(|| Rules {
        kv: regex::Regex::new(
            r#"(?i)\b(api[_-]?key|secret|token|passwd|password|auth[_-]?token|access[_-]?key)\s*([:=])\s*("[^"]*"|'[^']*'|\S+)"#,
        )
        .expect("key=value redaction"),
        bearer: regex::Regex::new(r#"(?i)\bBearer\s+[A-Za-z0-9\-._~+/=]+"#)
            .expect("bearer redaction"),
        token: regex::Regex::new(
            r#"\b(AKIA[0-9A-Z]{16}|gh[po]_[A-Za-z0-9]{36}|xox[baprs]-[A-Za-z0-9-]{10,}|sk-[A-Za-z0-9]{20,})\b"#,
        )
        .expect("token redaction"),
    });
    let text = rules.kv.replace_all(text, "$1$2[REDACTED]");
    let text = rules.bearer.replace_all(&text, "Bearer [REDACTED]");
    rules.token.replace_all(&text, "[REDACTED]").into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    static SEQ: AtomicU64 = AtomicU64::new(0);

    struct TempDir {
        path: PathBuf,
    }

    impl TempDir {
        fn new() -> Self {
            let id = SEQ.fetch_add(1, Ordering::SeqCst);
            let path =
                std::env::temp_dir().join(format!("hermes-guard-test-{}-{id}", std::process::id()));
            fs::create_dir_all(&path).expect("tempdir");
            TempDir { path }
        }

        fn path(&self) -> &Path {
            &self.path
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    fn sandbox() -> (TempDir, Sandbox) {
        let tmp = TempDir::new();
        let sb = Sandbox::new(tmp.path()).expect("sandbox");
        (tmp, sb)
    }

    #[test]
    fn inside_relative_resolves() {
        let (tmp, sb) = sandbox();
        fs::write(tmp.path().join("a.txt"), "hi").unwrap();
        let got = sb.resolve(Path::new("a.txt")).unwrap();
        assert!(got.starts_with(sb.root()));
    }

    #[test]
    fn bare_dotdot_denied() {
        let (_tmp, sb) = sandbox();
        assert!(matches!(
            sb.resolve(Path::new("../../etc/passwd")),
            Err(GuardError::Escape(_))
        ));
    }

    #[test]
    fn absolute_escape_denied() {
        let (_tmp, sb) = sandbox();
        assert!(matches!(
            sb.resolve(Path::new("/etc/passwd")),
            Err(GuardError::Escape(_)) | Err(GuardError::SecretPath(_))
        ));
    }

    #[test]
    fn symlink_escape_denied() {
        let (tmp, sb) = sandbox();
        #[cfg(unix)]
        std::os::unix::fs::symlink("/etc", tmp.path().join("evil")).unwrap();
        #[cfg(unix)]
        assert!(matches!(
            sb.resolve(Path::new("evil/passwd")),
            Err(GuardError::Escape(_))
        ));
        #[cfg(unix)]
        assert!(matches!(
            sb.resolve(Path::new("evil")),
            Err(GuardError::SymlinkEscape { .. })
        ));
    }

    #[test]
    fn secret_paths_denied() {
        let (_tmp, sb) = sandbox();
        for name in ["auth.json", ".env", "id_rsa.pem", "tls.key"] {
            assert!(
                matches!(
                    sb.resolve(Path::new(name)),
                    Err(GuardError::SecretPath(_)) | Err(GuardError::Escape(_))
                ),
                "{name} must be denied"
            );
        }
    }

    #[test]
    fn new_file_inside_allowed() {
        let (_tmp, sb) = sandbox();
        let got = sb.resolve(Path::new("sub/dir/new.txt")).unwrap();
        assert!(got.starts_with(sb.root()));
    }

    #[test]
    fn new_file_escape_denied() {
        let (_tmp, sb) = sandbox();
        assert!(matches!(
            sb.resolve(Path::new("../outside.txt")),
            Err(GuardError::Escape(_))
        ));
    }

    #[test]
    fn recheck_missing_fails_closed() {
        let (_tmp, sb) = sandbox();
        let missing = sb.root().join("gone.txt");
        assert!(matches!(
            sb.recheck(&missing),
            Err(GuardError::Escape(_)) | Err(GuardError::Io(_))
        ));
    }

    #[cfg(unix)]
    #[test]
    fn fifo_denied() {
        use std::ffi::CString;
        let (tmp, sb) = sandbox();
        let fifo = tmp.path().join("p.fifo");
        let c = CString::new(fifo.to_str().unwrap()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o600) }, 0);
        assert!(matches!(sb.resolve(&fifo), Err(GuardError::SpecialFile(_))));
    }

    #[test]
    fn deny_is_default_and_offered() {
        let meta = ApprovalMeta {
            summary: "run /bin/echo (1 args)".to_owned(),
            risk: Risk::Execute,
        };
        assert_eq!(meta.default_choice(), "deny");
        assert!(meta.choices().contains(&"deny"));
        assert_eq!(*meta.choices().last().unwrap(), meta.default_choice());
    }

    #[test]
    fn summaries_carry_no_argument_bytes() {
        let meta =
            crate::terminal::approval(&["/bin/echo".to_owned(), "s3cret-payload".to_owned()]);
        assert!(!meta.summary.contains("s3cret-payload"));
        assert_eq!(meta.risk, Risk::Execute);
    }

    #[test]
    fn secrets_redacted_key_values_and_tokens() {
        // secret-scan: allow — fake credential fixtures below.
        let out = redact_secrets("api_key=AKIAIOSFODNN7EXAMPLE then Bearer abc123 ok"); // secret-scan: allow
        assert!(!out.contains("AKIAIOSFODNN7EXAMPLE")); // secret-scan: allow
        assert!(!out.contains("abc123"));
        assert!(out.contains("[REDACTED]"));
        // Plain words are untouched.
        assert_eq!(redact_secrets("no secret here"), "no secret here");
    }
}
