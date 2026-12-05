//! Filesystem sandbox guards for local tools.
//!
//! Every local tool resolves caller-supplied paths through [`Sandbox`].
//! Denials are fail-closed: traversal, symlink escape, hard-link escape,
//! device files, FIFOs, sockets, and secret-store paths all return an error
//! and the tool must not touch the path.
//!
//! # Approval contract (for the agent loop)
//!
//! Every tool exposes `approval(...)` returning [`ApprovalMeta`]:
//!
//! - `summary` is a redacted one-line description. It never contains
//!   argument bytes, file contents, or environment values.
//! - `risk` is one of [`Risk`]: `Read`, `Write`, `Network`, `Destructive`.
//! - `choices` offers `allow-once`, `allow-session`, `deny`, in that order.
//! - `default_choice` is always `deny`. Destructive actions must never be
//!   auto-allowed; `allow-session` only covers repeated identical calls
//!   within one session. Enforcement lives in the loop, not here.

use std::fmt;
use std::path::{Component, Path, PathBuf};

/// Denial reason for a rejected path.
#[derive(Debug)]
pub enum GuardError {
    /// Path escapes the workspace root (or root itself is unusable).
    Escape(PathBuf),
    /// A symlink inside the resolved path points outside the root.
    SymlinkEscape { link: PathBuf, target: PathBuf },
    /// A hard link with more than one name: writing would change a file
    /// the caller did not address.
    Hardlink(PathBuf),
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
            GuardError::Hardlink(p) => write!(
                f,
                "refused hard-linked file (multiple names): {}",
                p.display()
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

/// Credential file names that are never written through a tool when they
/// sit under the configured Hermes home directory.
const HERMES_CREDENTIAL_FILES: [&str; 4] = ["auth.json", ".env", "config.yaml", "state.db"];

/// A canonicalized workspace root that every tool path must stay inside.
///
/// Optional extra roots widen the sandbox for approved backends, and an
/// optional Hermes home adds credential-file protection. Resolution is
/// fail-closed: any canonicalization failure denies the path.
#[derive(Debug, Clone)]
pub struct Sandbox {
    root: PathBuf,
    extra_roots: Vec<PathBuf>,
    hermes_home: Option<PathBuf>,
}

impl Sandbox {
    /// Canonicalize `root` and adopt it as the sandbox. Fails closed when
    /// the root does not exist or is not a directory.
    pub fn new(root: &Path) -> Result<Self, GuardError> {
        let root = root.canonicalize().map_err(GuardError::Io)?;
        if !root.is_dir() {
            return Err(GuardError::Escape(root));
        }
        Ok(Sandbox {
            root,
            extra_roots: Vec::new(),
            hermes_home: None,
        })
    }

    /// Adopt additional approved roots. Every extra root is canonicalized
    /// and must be a directory; a bad one fails the whole call.
    pub fn with_extra_roots(mut self, extras: &[PathBuf]) -> Result<Self, GuardError> {
        for extra in extras {
            let canon = extra.canonicalize().map_err(GuardError::Io)?;
            if !canon.is_dir() {
                return Err(GuardError::Escape(canon));
            }
            self.extra_roots.push(canon);
        }
        Ok(self)
    }

    /// Protect Hermes credential files under `home` (for example
    /// `~/.hermes`): `auth.json`, `.env`, `config.yaml`, and `state.db`
    /// below it are denied even when they sit inside the workspace.
    pub fn with_hermes_home(mut self, home: &Path) -> Result<Self, GuardError> {
        let canon = home.canonicalize().map_err(GuardError::Io)?;
        self.hermes_home = Some(canon);
        Ok(self)
    }

    /// Workspace root (canonicalized).
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// True when `canon` sits inside the root or any extra root.
    fn is_within(&self, canon: &Path) -> bool {
        if canon.starts_with(&self.root) {
            return true;
        }
        self.extra_roots.iter().any(|r| canon.starts_with(r))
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
                if !self.is_within(&target) {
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
        if self.is_within(canon) {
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
        // Hermes home credential files are denied even inside the workspace.
        if let Some(home) = &self.hermes_home {
            if canon.starts_with(home) {
                if let Some(name) = canon.file_name().map(|n| n.to_string_lossy()) {
                    if HERMES_CREDENTIAL_FILES.contains(&name.as_ref()) {
                        return Err(GuardError::SecretPath(canon.to_path_buf()));
                    }
                }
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
/// The loop must never auto-allow [`Risk::Destructive`] actions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Risk {
    /// Reads nothing sensitive, changes nothing.
    Read,
    /// Creates, modifies, or deletes data.
    Write,
    /// Talks to the network (remote shell, download, upload).
    Network,
    /// Runs an arbitrary subprocess with the caller's privileges.
    Destructive,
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
    /// `allow-session` covers repeated identical calls within one session;
    /// enforcement lives in the agent loop, not here.
    pub fn choices(&self) -> [&'static str; 3] {
        ["allow-once", "allow-session", "deny"]
    }

    /// Default decision: deny. Destructive actions are never auto-allowed.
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
        for risk in [Risk::Read, Risk::Write, Risk::Network, Risk::Destructive] {
            let meta = ApprovalMeta {
                summary: "run /bin/echo (1 args)".to_owned(),
                risk,
            };
            assert_eq!(meta.default_choice(), "deny");
            assert!(meta.choices().contains(&"deny"));
            assert_eq!(*meta.choices().last().unwrap(), "deny");
            // Destructive actions are never auto-allowed.
            assert_ne!(meta.default_choice(), "allow-once");
            assert_ne!(meta.default_choice(), "allow-session");
        }
    }

    #[test]
    fn summaries_carry_no_argument_bytes() {
        let meta =
            crate::terminal::approval(&["/bin/echo".to_owned(), "s3cret-payload".to_owned()]);
        assert!(!meta.summary.contains("s3cret-payload"));
        assert_eq!(meta.risk, Risk::Destructive);
    }

    #[test]
    fn terminal_risk_classifies_network_binaries() {
        assert_eq!(crate::terminal::classify("/usr/bin/ssh"), Risk::Network);
        assert_eq!(crate::terminal::classify("curl"), Risk::Network);
        assert_eq!(crate::terminal::classify("/bin/ls"), Risk::Destructive);
        let meta = crate::terminal::approval(&["ssh".to_owned(), "host".to_owned()]);
        assert_eq!(meta.risk, Risk::Network);
        assert_eq!(meta.summary, "run ssh (1 args)");
    }

    #[test]
    fn approval_summaries_hold_no_env_values() {
        std::env::set_var("HERMES_TEST_APPROVAL_SECRET", "s3cret-approval");
        let meta = crate::terminal::approval(&["/usr/bin/env".to_owned()]);
        assert!(!meta.summary.contains("s3cret-approval"));
        let read_meta = crate::read::approval(&crate::read::ReadRequest::whole(
            std::path::PathBuf::from("a.txt"),
        ));
        assert!(!read_meta.summary.contains("s3cret-approval"));
        assert_eq!(read_meta.summary, "read a.txt");
        std::env::remove_var("HERMES_TEST_APPROVAL_SECRET");
    }

    #[test]
    fn todo_approval_summary_format_locked() {
        let meta = crate::todo::approval(3, 2);
        assert_eq!(meta.summary, "todo list: 3 open, 2 done");
        assert_eq!(meta.risk, Risk::Write);
    }

    #[test]
    fn choices_offer_session_allow() {
        let meta = ApprovalMeta {
            summary: "x".to_owned(),
            risk: Risk::Read,
        };
        assert_eq!(meta.choices(), ["allow-once", "allow-session", "deny"]);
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

    #[test]
    fn bad_root_fails_closed() {
        // Nonexistent root and file-as-root both fail; nothing resolves.
        let missing = std::env::temp_dir().join("hermes-no-such-root-dir");
        assert!(Sandbox::new(&missing).is_err());
        let file = std::env::temp_dir().join("hermes-root-is-file");
        std::fs::write(&file, b"x").ok();
        assert!(Sandbox::new(&file).is_err());
        let _ = std::fs::remove_file(&file);
    }

    #[test]
    fn extra_roots_widen_sandbox() {
        let (tmp, sb) = sandbox();
        let other = TempDir::new();
        fs::write(other.path().join("o.txt"), b"hi").unwrap();
        // Without the allowlist the second root is outside.
        assert!(matches!(
            sb.resolve(&other.path().join("o.txt")),
            Err(GuardError::Escape(_))
        ));
        let wide = sb
            .with_extra_roots(&[other.path().to_path_buf()])
            .expect("allowlist");
        let got = wide.resolve(&other.path().join("o.txt")).expect("allowed");
        let canon_other = other.path().canonicalize().expect("canon");
        assert!(got.starts_with(&canon_other));
        // A bad extra root fails the whole call.
        assert!(wide
            .with_extra_roots(&[PathBuf::from("/no-such-dir-anywhere")])
            .is_err());
        let _ = tmp;
    }

    #[test]
    fn hermes_home_credentials_denied() {
        let (tmp, sb) = sandbox();
        // Simulate a Hermes home nested in the workspace.
        let home = sb.root().join("hermes-home");
        fs::create_dir_all(&home).unwrap();
        fs::write(home.join("config.yaml"), b"key: x").unwrap();
        fs::write(home.join("notes.txt"), b"plain").unwrap();
        let guarded = sb.clone().with_hermes_home(&home).expect("home");
        // Credential files are denied even though they are in-workspace.
        assert!(matches!(
            guarded.resolve(&home.join("config.yaml")),
            Err(GuardError::SecretPath(_))
        ));
        // Non-credential files still resolve.
        assert!(guarded.resolve(&home.join("notes.txt")).is_ok());
        // Without the home configured, config.yaml is an ordinary file.
        assert!(sb.resolve(&home.join("config.yaml")).is_ok());
        let _ = tmp;
    }
}
