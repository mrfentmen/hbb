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
//!
//! # Guard decision matrix
//!
//! Every path resolves through [`Sandbox::resolve`] and is re-checked with
//! [`Sandbox::recheck`] just before use. The first matching denial wins:
//!
//! | Input | Decision |
//! |---|----|
//! | Leading `..` | Deny without touching the filesystem. |
//! | Escapes the root (after canonicalization) | `Escape` |
//! | Symlink whose target leaves the root | `SymlinkEscape` |
//! | Hard link with more than one name | `Hardlink` |
//! | Device, FIFO, or socket | `SpecialFile` |
//! | Secret-store name (`.env`, `.env.*`, `auth.json`, `secrets*`, `.ssh`,
//! | `id_rsa`, `id_ed25519`, `*.pem`, …; case-insensitive) | `SecretPath` |
//! | Hermes credential file under the configured home | `SecretPath` |
//! | Windows drive-letter or UNC prefix | `Escape` |
//! | NUL or control character in the path | `Escape` |
//! | Canonicalization fails for any other reason | `Io` (fail closed) |
//!
//! Symlinks are never followed during directory walks and are re-checked at
//! use time, so a link swapped after resolve cannot redirect a write.
//!
//! # Residual risks
//!
//! - TOCTOU between check and use is narrowed, not eliminated: `recheck`
//!   re-canonicalizes just before use, and writes re-verify the parent
//!   directory (including its device and inode) immediately before creating
//!   the temp file and again before rename. An attacker racing those two
//!   syscalls with a cross-device move could still win; the window is two
//!   syscalls wide and leaves no partial file behind.
//! - Case-insensitive filesystems are handled by comparing names exactly;
//!   a filesystem that folds case in ways beyond ASCII (e.g. Unicode
//!   folding) is not covered — ASCII secret names are, which is all the
//!   deny list contains.
//! - Percent-encoded sequences are rejected as text, never decoded, so a
//!   decoder elsewhere in the pipeline could still interpret them. Pass
//!   only already-decoded paths to these tools.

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
            GuardError::Escape(p) => write!(f, "path escapes workspace: {}", display_path(p)),
            GuardError::SymlinkEscape { link, target } => write!(
                f,
                "symlink escapes workspace: {} -> {}",
                display_path(link),
                display_path(target)
            ),
            GuardError::Hardlink(p) => write!(
                f,
                "refused hard-linked file (multiple names): {}",
                display_path(p)
            ),
            GuardError::SpecialFile(p) => {
                write!(f, "refused special file: {}", display_path(p))
            }
            GuardError::SecretPath(p) => {
                write!(f, "refused secret-store path: {}", display_path(p))
            }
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
    pub(crate) fn is_within(&self, canon: &Path) -> bool {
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
        reject_reserved_syntax(path)?;
        let trailing_slash = Self::has_trailing_slash(path);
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
                // A trailing slash addresses a directory; a file there is rejected.
                if trailing_slash && !canon.is_dir() {
                    return Err(GuardError::Escape(joined));
                }
                self.check_within(&canon)?;
                self.check_secret(&canon)?;
                self.check_special(&canon)?;
                self.check_hardlink(&canon)?;
                Ok(canon)
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                if trailing_slash {
                    // A trailing slash declares directory intent; this
                    // resolver never creates directories for the caller.
                    return Err(GuardError::Escape(joined));
                }
                self.resolve_new(&joined)
            }
            Err(e) => Err(GuardError::Io(e)),
        }
    }

    /// True when the input text ends in `/`. A trailing slash addresses a
    /// directory; anything else through it is rejected.
    fn has_trailing_slash(path: &Path) -> bool {
        path.as_os_str().to_string_lossy().ends_with('/')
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
    ///
    /// Re-canonicalizes the path first: a parent directory swapped for a
    /// symlink after `resolve` would otherwise pass the lexical
    /// `starts_with` check while the real path sits outside the sandbox.
    pub fn recheck(&self, resolved: &Path) -> Result<(), GuardError> {
        resolved.symlink_metadata().map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                GuardError::Escape(resolved.to_path_buf())
            } else {
                GuardError::Io(e)
            }
        })?;
        // The canonical path reflects every symlink swap since resolve,
        // including in parent directories the leaf-level metadata cannot see.
        let canon = resolved.canonicalize().map_err(GuardError::Io)?;
        self.check_within(&canon)?;
        self.check_secret(&canon)?;
        self.check_special(&canon)?;
        self.check_hardlink(&canon)?;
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
                Component::Normal(n) => n.to_string_lossy().to_ascii_lowercase(),
                _ => continue,
            };
            if name == ".env"
                || name.starts_with(".env.")
                || name == "auth.json"
                || name == "secrets"
                || name.starts_with("secrets.")
                || name == ".ssh"
                || name == "id_rsa"
                || name == "id_ed25519"
                || name.ends_with(".pem")
                || name.ends_with(".key")
                || name.ends_with(".p12")
                || name.ends_with(".pfx")
            {
                return Err(GuardError::SecretPath(canon.to_path_buf()));
            }
        }
        // Hermes home credential files are denied even inside the workspace.
        // Comparison is case-insensitive: filesystems that fold case must
        // not bypass the list via `CONFIG.YAML` or `Auth.JSON`.
        if let Some(home) = &self.hermes_home {
            if canon.starts_with(home) {
                if let Some(name) = canon
                    .file_name()
                    .map(|n| n.to_string_lossy().to_ascii_lowercase())
                {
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
            // Fail closed: an unreadable file (e.g. permission-denied stat)
            // must not be treated as an ordinary file.
            Err(e) => return Err(GuardError::Io(e)),
            Ok(m) => m,
        };
        if is_special(&meta.file_type()) {
            return Err(GuardError::SpecialFile(canon.to_path_buf()));
        }
        Ok(())
    }

    /// Deny files with more than one hard link. A second name for the same
    /// inode can smuggle a secret past the name-based checks (read) or
    /// change a file the caller did not address (write), so every access
    /// through the sandbox refuses them. Symlinks are skipped here; their
    /// targets are checked on their own.
    fn check_hardlink(&self, canon: &Path) -> Result<(), GuardError> {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            if let Ok(meta) = std::fs::symlink_metadata(canon) {
                // Directories always carry extra links (. and child entries),
                // and symlinks are checked via their targets instead.
                if !meta.file_type().is_symlink() && !meta.file_type().is_dir() && meta.nlink() > 1
                {
                    return Err(GuardError::Hardlink(canon.to_path_buf()));
                }
            }
        }
        #[cfg(not(unix))]
        let _ = canon;
        Ok(())
    }
}

/// Render a path for user-facing messages with `$HOME` collapsed to `~`.
/// Keeps error text free of usernames embedded in home directories.
pub fn display_path(path: &Path) -> String {
    let text = path.to_string_lossy();
    if let Ok(home) = std::env::var("HOME") {
        if !home.is_empty() && (text == home.as_str() || text.starts_with(&format!("{home}/"))) {
            return format!("~{}", &text[home.len()..]);
        }
    }
    text.into_owned()
}

/// Reject Windows drive-letter prefixes (`C:`), UNC prefixes (`\\`),
/// percent-encoded traversal (`%2e`, `%2f`, `%25` in any case), and NUL or
/// control characters before any filesystem access. Encoded forms are
/// rejected rather than decoded: the resolver never interprets them, so
/// blocking the spellings closes the bypass without a decoder.
fn reject_reserved_syntax(path: &Path) -> Result<(), GuardError> {
    // Lossy text is enough here: ASCII markers survive, and anything that
    // is not valid UTF-8 fails closed later at canonicalization.
    let text = path.as_os_str().to_string_lossy();
    let raw = text.as_bytes();
    if raw.len() >= 2 && raw[0].is_ascii_alphabetic() && raw[1] == b':' {
        return Err(GuardError::Escape(path.to_path_buf()));
    }
    if raw.starts_with(b"\\\\") {
        return Err(GuardError::Escape(path.to_path_buf()));
    }
    if raw.iter().any(|b| *b < 0x20 || *b == 0x7f) {
        return Err(GuardError::Escape(path.to_path_buf()));
    }
    // Case-insensitive scan for encoded dots, slashes, and the escape
    // character itself (`%25` would decode to `%`, re-arming the others).
    let lower: Vec<u8> = raw.iter().map(|b| b.to_ascii_lowercase()).collect();
    for window in lower.windows(3) {
        if window == b"%2e" || window == b"%2f" || window == b"%25" {
            return Err(GuardError::Escape(path.to_path_buf()));
        }
    }
    Ok(())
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

/// Read a required string field from tool arguments.
pub fn arg_str(args: &serde_json::Value, key: &str) -> Result<String, String> {
    args.get(key)
        .and_then(|v| v.as_str())
        .map(str::to_owned)
        .ok_or_else(|| format!("missing string argument: {key}"))
}

/// Read an optional string field from tool arguments.
pub fn arg_opt_str(args: &serde_json::Value, key: &str) -> Result<Option<String>, String> {
    match args.get(key) {
        None | Some(serde_json::Value::Null) => Ok(None),
        Some(v) => v
            .as_str()
            .map(str::to_owned)
            .map(Some)
            .ok_or_else(|| format!("argument {key} must be a string")),
    }
}

/// Read an optional non-negative integer field from tool arguments.
pub fn arg_opt_u64(args: &serde_json::Value, key: &str) -> Result<Option<u64>, String> {
    match args.get(key) {
        None | Some(serde_json::Value::Null) => Ok(None),
        Some(v) => v
            .as_u64()
            .map(Some)
            .ok_or_else(|| format!("argument {key} must be a non-negative integer")),
    }
}

/// Read a required string array field from tool arguments.
pub fn arg_str_list(args: &serde_json::Value, key: &str) -> Result<Vec<String>, String> {
    let list = args
        .get(key)
        .and_then(|v| v.as_array())
        .ok_or_else(|| format!("missing string array argument: {key}"))?;
    list.iter()
        .map(|v| {
            v.as_str()
                .map(str::to_owned)
                .ok_or_else(|| format!("argument {key} must hold strings only"))
        })
        .collect()
}

/// Shared temp-directory sandbox for unit tests. Prefer this over
/// per-module helpers; the older copies remain until their modules adopt it.
#[cfg(test)]
pub mod fixtures {
    use super::*;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    static SEQ: AtomicU64 = AtomicU64::new(0);

    /// Unique temp dir, removed on drop.
    pub struct TempDir {
        path: PathBuf,
    }

    impl TempDir {
        /// Create a uniquely named temp dir tagged for debugging.
        pub fn new(tag: &str) -> Self {
            let id = SEQ.fetch_add(1, Ordering::SeqCst);
            let path = std::env::temp_dir()
                .join(format!("hermes-tools-{tag}-{}-{id}", std::process::id()));
            std::fs::create_dir_all(&path).expect("tempdir");
            TempDir { path }
        }

        /// Temp dir path.
        pub fn path(&self) -> &Path {
            &self.path
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }

    /// A sandbox rooted in a fresh temp dir.
    pub fn sandbox(tag: &str) -> (TempDir, Sandbox) {
        let tmp = TempDir::new(tag);
        let sb = Sandbox::new(tmp.path()).expect("sandbox");
        (tmp, sb)
    }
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
        for name in [
            "auth.json",
            ".env",
            "id_rsa.pem",
            "tls.key",
            ".env.local",
            ".env.production",
            "secrets.json",
            "secrets.yaml",
            "id_rsa",
            "id_ed25519",
        ] {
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
    fn every_owned_tool_denies_by_default() {
        use std::path::PathBuf;
        let metas = [
            crate::terminal::approval(&["/bin/echo".to_owned()]),
            crate::read::approval(&crate::read::ReadRequest::whole(PathBuf::from("a.txt"))),
            crate::write::approval(Path::new("w.txt"), 1),
            crate::edit::approval(Path::new("e.txt")),
            crate::search::approval(Path::new("."), "q"),
            crate::todo::approval(1, 0),
        ];
        assert_eq!(metas.len(), 6);
        for meta in &metas {
            assert_eq!(meta.default_choice(), "deny", "{}", meta.summary);
            assert_eq!(*meta.choices().last().unwrap(), "deny");
        }
    }

    #[test]
    fn registry_dispatches_every_owned_tool() {
        use std::sync::Arc;
        let (_tmp, sb) = fixtures::sandbox("dispatch");
        let root = sb.root().to_path_buf();
        std::fs::write(root.join("note.txt"), b"hello dispatch\n").unwrap();
        let registry = crate::registry::ToolRegistry::new();
        let reg = |name: &str,
                   schema: serde_json::Value,
                   handler: Arc<dyn crate::registry::ToolHandler>| {
            registry
                .register(
                    name,
                    "local",
                    schema,
                    handler,
                    None,
                    None,
                    vec![],
                    Some(name.to_owned()),
                    None,
                    None,
                    None,
                    None,
                    false,
                )
                .expect("register");
        };
        reg(
            "terminal",
            crate::terminal::TerminalTool::arg_schema(),
            Arc::new(crate::terminal::TerminalTool {
                sandbox: sb.clone(),
                cwd: root.clone(),
                timeout: std::time::Duration::from_secs(10),
            }),
        );
        reg(
            "read",
            crate::read::ReadTool::arg_schema(),
            Arc::new(crate::read::ReadTool {
                sandbox: sb.clone(),
            }),
        );
        reg(
            "write",
            crate::write::WriteTool::arg_schema(),
            Arc::new(crate::write::WriteTool {
                sandbox: sb.clone(),
            }),
        );
        reg(
            "edit",
            crate::edit::EditTool::arg_schema(),
            Arc::new(crate::edit::EditTool {
                sandbox: sb.clone(),
            }),
        );
        reg(
            "search",
            crate::search::SearchTool::arg_schema(),
            Arc::new(crate::search::SearchTool {
                sandbox: sb.clone(),
            }),
        );
        reg(
            "todo",
            crate::todo::TodoTool::arg_schema(),
            Arc::new(crate::todo::TodoTool {
                sandbox: sb.clone(),
                path: std::path::PathBuf::from("todos.json"),
            }),
        );
        let out = registry.dispatch(
            "terminal",
            serde_json::json!({"argv": ["/bin/echo", "hi"]}),
            None,
            None,
        );
        assert_eq!(out, serde_json::json!("hi\n"));
        let out = registry.dispatch("read", serde_json::json!({"path": "note.txt"}), None, None);
        assert!(out.as_str().unwrap_or("").contains("hello dispatch"));
        let out = registry.dispatch(
            "write",
            serde_json::json!({"path": "w.txt", "text": "x"}),
            None,
            None,
        );
        assert!(out.as_str().unwrap_or("").contains("wrote 1 bytes"));
        let out = registry.dispatch(
            "edit",
            serde_json::json!({"path": "note.txt", "old": "hello", "new": "bye"}),
            None,
            None,
        );
        assert!(out.as_str().unwrap_or("").contains("edited"));
        let out = registry.dispatch(
            "search",
            serde_json::json!({"query": "bye", "mode": "literal"}),
            None,
            None,
        );
        assert!(out.as_str().unwrap_or("").contains("note.txt"));
        let out = registry.dispatch(
            "todo",
            serde_json::json!({"op": "create", "text": "task one"}),
            None,
            None,
        );
        assert!(out.as_str().unwrap_or("").contains("created todo 1"));
        let out = registry.dispatch("todo", serde_json::json!({"op": "list"}), None, None);
        assert!(out.as_str().unwrap_or("").contains("task one"));
        // Unknown names fail closed through the registry, not a panic.
        let out = registry.dispatch("nope", serde_json::json!({}), None, None);
        assert!(out.to_string().contains("Unknown tool"));
        // Bad args are typed text, not a panic.
        let out = registry.dispatch("terminal", serde_json::json!({"argv": []}), None, None);
        assert!(out.as_str().unwrap_or("").contains("error"));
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
    fn path_fuzz_never_panics() {
        // Deterministic LCG over hostile path pieces. Every resolve must
        // end in Ok or a typed GuardError; a panic fails the run.
        let (_tmp, sb) = sandbox();
        let mut state: u64 = 0x0bad_f00d_dead_beef;
        let mut next = || {
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (state >> 33) as usize
        };
        let pieces = [
            "a",
            "..",
            ".",
            "",
            "/",
            "x",
            ".env",
            "auth.json",
            ".ssh",
            "é",
            "a/b",
            "../..",
            "~",
            "sub",
            ".hidden",
            "a..b",
        ];
        for _ in 0..200 {
            let mut rel = std::path::PathBuf::new();
            for _ in 0..1 + next() % 3 {
                rel.push(pieces[next() % pieces.len()]);
            }
            let _ = sb.resolve(&rel);
        }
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

    #[test]
    fn drive_letter_paths_rejected() {
        let (_tmp, sb) = sandbox();
        for p in ["C:/Windows/x", "c:relative", "D:\\data", "Z:"] {
            assert!(
                matches!(sb.resolve(Path::new(p)), Err(GuardError::Escape(_))),
                "{p} must be denied"
            );
        }
    }

    #[test]
    fn unc_paths_rejected() {
        let (_tmp, sb) = sandbox();
        for p in ["\\\\server\\share", "\\\\?\\C:\\x"] {
            assert!(
                matches!(sb.resolve(Path::new(p)), Err(GuardError::Escape(_))),
                "{p} must be denied"
            );
        }
    }

    #[test]
    fn nul_and_control_paths_rejected() {
        let (_tmp, sb) = sandbox();
        assert!(matches!(
            sb.resolve(&PathBuf::from("a\0b")),
            Err(GuardError::Escape(_)) | Err(GuardError::Io(_))
        ));
        assert!(matches!(
            sb.resolve(&PathBuf::from("a\x07b")),
            Err(GuardError::Escape(_)) | Err(GuardError::Io(_))
        ));
    }

    #[test]
    fn hardlink_to_secret_denied() {
        let (_tmp, sb) = sandbox();
        let dir = _tmp.path();
        fs::write(dir.join("auth.json"), b"secret").unwrap();
        #[cfg(unix)]
        std::fs::hard_link(dir.join("auth.json"), dir.join("plain.txt")).unwrap();
        // Any multi-link file is denied at resolve, whatever its name is,
        // so a link can never smuggle a secret past the name checks.
        #[cfg(unix)]
        assert!(matches!(
            sb.resolve(&PathBuf::from("plain.txt")),
            Err(GuardError::Hardlink(_))
        ));
    }

    #[test]
    fn symlink_loop_fails_closed() {
        let (tmp, sb) = sandbox();
        #[cfg(unix)]
        std::os::unix::fs::symlink(tmp.path().join("b"), tmp.path().join("a")).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(tmp.path().join("a"), tmp.path().join("b")).unwrap();
        #[cfg(unix)]
        {
            // Returns an error promptly; never hangs, never Ok.
            let r = sb.resolve(&PathBuf::from("a/x.txt"));
            assert!(r.is_err(), "loop must not resolve");
            let r = sb.resolve(&PathBuf::from("a"));
            assert!(r.is_err(), "loop itself must not resolve");
        }
        let _ = tmp;
    }

    #[test]
    fn root_itself_is_valid() {
        let (_tmp, sb) = sandbox();
        assert_eq!(sb.resolve(Path::new(".")).unwrap(), sb.root().to_path_buf());
        assert_eq!(sb.resolve(sb.root()).unwrap(), sb.root().to_path_buf());
    }

    #[test]
    fn allowlist_prefix_confusion_denied() {
        let (tmp, sb) = sandbox();
        let wide = sb
            .with_extra_roots(&[tmp.path().to_path_buf()])
            .expect("allowlist");
        // A sibling whose name merely starts with the root name is outside.
        let evil = tmp.path().parent().unwrap().join(format!(
            "{}-evil",
            tmp.path().file_name().unwrap().to_string_lossy()
        ));
        assert!(
            matches!(wide.resolve(&evil), Err(GuardError::Escape(_))),
            "prefix confusion must fail closed"
        );
    }

    #[test]
    fn case_variant_secret_names_denied() {
        let (tmp, sb) = sandbox();
        for name in ["AUTH.JSON", "Auth.Json", ".ENV", ".Ssh", "id_RSA.PEM"] {
            fs::write(tmp.path().join(name), b"x").unwrap();
            assert!(
                matches!(
                    sb.resolve(&PathBuf::from(name)),
                    Err(GuardError::SecretPath(_))
                ),
                "{name} must be denied despite case"
            );
        }
        // Hermes-home list is case-insensitive too.
        let home = sb.root().join("hermes-home");
        fs::create_dir_all(&home).unwrap();
        fs::write(home.join("CONFIG.YAML"), b"k: v").unwrap();
        let guarded = sb.with_hermes_home(&home).expect("home");
        assert!(matches!(
            guarded.resolve(&home.join("CONFIG.YAML")),
            Err(GuardError::SecretPath(_))
        ));
        let _ = tmp;
    }

    #[test]
    fn url_encoded_traversal_denied() {
        let (_tmp, sb) = sandbox();
        for hostile in [
            "sub%2e%2e/secret",
            "sub%2F..%2Fsecret",
            "..%252fsecret",
            "a%25b",
            "%2E%2E/x",
        ] {
            assert!(
                matches!(
                    sb.resolve(&PathBuf::from(hostile)),
                    Err(GuardError::Escape(_))
                ),
                "{hostile} must be denied"
            );
        }
        // A bare percent sign with no encoded sequence is an ordinary name.
        assert!(sb.resolve(&PathBuf::from("100%done.txt")).is_ok());
    }

    #[test]
    fn recheck_after_target_swap_fails_closed() {
        let (tmp, sb) = sandbox();
        let dir = tmp.path();
        fs::write(dir.join("victim.txt"), b"v1").unwrap();
        let resolved = sb.resolve(&PathBuf::from("victim.txt")).expect("resolve");
        #[cfg(unix)]
        {
            // Swap the file for a symlink to the outside world after resolve.
            fs::remove_file(dir.join("victim.txt")).unwrap();
            std::os::unix::fs::symlink("/etc/hosts", dir.join("victim.txt")).unwrap();
            // recheck follows the link and denies; it never trusts the stale path.
            assert!(matches!(
                sb.recheck(&resolved),
                Err(GuardError::Escape(_)) | Err(GuardError::SymlinkEscape { .. })
            ));
        }
        let _ = tmp;
    }

    #[test]
    fn decision_table() {
        // Every denial class, one row each: (input, expected variant).
        let (tmp, sb) = sandbox();
        let dir = tmp.path();
        fs::create_dir_all(dir.join("sub")).unwrap();
        fs::write(dir.join("sub/ok.txt"), b"hi").unwrap();
        // Fixtures for the non-name-based denials.
        std::os::unix::fs::symlink("/etc/passwd", dir.join("link-out")).unwrap();
        fs::write(dir.join("plain.txt"), b"x").unwrap();
        fs::hard_link(dir.join("plain.txt"), dir.join("plain-alias.txt")).unwrap();
        let fifo = dir.join("p.fifo");
        let c = std::ffi::CString::new(fifo.to_str().unwrap()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o600) }, 0);
        // Composed-denial fixtures: traversal shaped like a secret name
        // (first deny wins) and a two-hop link chain to the outside.
        std::os::unix::fs::symlink("/etc/passwd", dir.join("chain1")).unwrap();
        std::os::unix::fs::symlink(dir.join("chain1"), dir.join("chain2")).unwrap();
        let cases: Vec<(PathBuf, &str)> = vec![
            (PathBuf::from("../../etc/passwd"), "Escape"),
            (PathBuf::from("/etc/passwd"), "Escape"),
            (PathBuf::from("C:/x"), "Escape"),
            (PathBuf::from("\\\\srv\\x"), "Escape"),
            (PathBuf::from("a\0b"), "Escape"),
            (PathBuf::from("sub/%2e%2e/x"), "Escape"),
            (PathBuf::from(".env"), "SecretPath"),
            (PathBuf::from("AUTH.JSON"), "SecretPath"),
            (PathBuf::from(".env.local"), "SecretPath"),
            (PathBuf::from("secrets.json"), "SecretPath"),
            (PathBuf::from("id_rsa"), "SecretPath"),
            (PathBuf::from("link-out"), "SymlinkEscape"),
            (PathBuf::from("chain2"), "SymlinkEscape"),
            (PathBuf::from("../.env"), "Escape"),
            (PathBuf::from("plain-alias.txt"), "Hardlink"),
            (PathBuf::from("p.fifo"), "SpecialFile"),
            (PathBuf::from("sub"), "OkDir"),
            (PathBuf::from("sub/ok.txt"), "OkFile"),
        ];
        for (input, want) in cases {
            let got = match sb.resolve(&input) {
                Ok(_) => "OkFile",
                Err(GuardError::Escape(_)) => "Escape",
                Err(GuardError::SecretPath(_)) => "SecretPath",
                Err(GuardError::SymlinkEscape { .. }) => "SymlinkEscape",
                Err(GuardError::Hardlink(_)) => "Hardlink",
                Err(GuardError::SpecialFile(_)) => "SpecialFile",
                Err(GuardError::Io(_)) => "Io",
            };
            // Directories resolve fine; everything else must match the table.
            if input.to_string_lossy() == "sub" {
                assert_eq!(got, "OkFile", "input {input:?}");
                continue;
            }
            assert_eq!(got, want, "input {input:?}");
        }
        let _ = dir;
    }

    #[test]
    fn symlink_to_fifo_denied_as_special() {
        let (tmp, sb) = sandbox();
        let fifo = tmp.path().join("p.fifo");
        let c = std::ffi::CString::new(fifo.to_str().unwrap()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o600) }, 0);
        std::os::unix::fs::symlink(&fifo, tmp.path().join("link-fifo")).unwrap();
        // Canon resolves through the link; the target is a FIFO inside the root.
        assert!(matches!(
            sb.resolve(&PathBuf::from("link-fifo")),
            Err(GuardError::SpecialFile(_))
        ));
    }

    #[test]
    fn symlink_to_socket_denied_as_special() {
        let (tmp, sb) = sandbox();
        let sock = tmp.path().join("p.sock");
        let _listener = std::os::unix::net::UnixListener::bind(&sock).unwrap();
        std::os::unix::fs::symlink(&sock, tmp.path().join("link-sock")).unwrap();
        assert!(matches!(
            sb.resolve(&PathBuf::from("link-sock")),
            Err(GuardError::SpecialFile(_))
        ));
    }

    #[test]
    fn symlink_to_outside_device_denied() {
        let (tmp, sb) = sandbox();
        std::os::unix::fs::symlink("/dev/null", tmp.path().join("link-null")).unwrap();
        // Outside the root, so denied as escape even though it is a device.
        assert!(matches!(
            sb.resolve(&PathBuf::from("link-null")),
            Err(GuardError::Escape(_)) | Err(GuardError::SymlinkEscape { .. })
        ));
        let _ = tmp;
    }

    #[test]
    fn traversal_deny_wins_over_secret_names() {
        // Task 311: stacked guards are ordered — a traversal that also
        // looks like a secret name is denied as an escape, never probed
        // as a secret path.
        let (tmp, sb) = sandbox();
        fs::write(tmp.path().join(".env"), b"x").unwrap();
        assert!(matches!(
            sb.resolve(&PathBuf::from(".env")),
            Err(GuardError::SecretPath(_))
        ));
        assert!(matches!(
            sb.resolve(&PathBuf::from("../.env")),
            Err(GuardError::Escape(_))
        ));
        assert!(matches!(
            sb.resolve(&PathBuf::from("/definitely-outside-x/.env")),
            Err(GuardError::Escape(_)) | Err(GuardError::Io(_))
        ));
        let _ = tmp;
    }

    #[test]
    fn overlapping_extra_root_resolves() {
        // Task 523: an extra root nested inside (or equal to) the workspace
        // root merges instead of conflicting; files under it resolve.
        let (tmp, sb) = sandbox();
        let sub = tmp.path().join("sub");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::write(sub.join("f.txt"), b"x").unwrap();
        let sb = sb
            .with_extra_roots(std::slice::from_ref(&sub))
            .expect("nested extra root");
        assert!(sb.resolve(&PathBuf::from("sub/f.txt")).is_ok());
        let sb2 = Sandbox::new(tmp.path()).expect("sandbox");
        let sb2 = sb2
            .with_extra_roots(&[tmp.path().to_path_buf()])
            .expect("root-equal extra root");
        assert!(sb2.resolve(&PathBuf::from("sub/f.txt")).is_ok());
        let _ = tmp;
    }

    #[test]
    fn secret_name_wins_over_device() {
        // Task 524: precedence is escape > secret > device. A FIFO wearing
        // a secret name is denied as SecretPath, never probed as special.
        let (tmp, sb) = sandbox();
        let fifo = tmp.path().join(".env");
        let c = std::ffi::CString::new(fifo.to_str().unwrap()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o600) }, 0);
        assert!(matches!(
            sb.resolve(&PathBuf::from(".env")),
            Err(GuardError::SecretPath(_))
        ));
        let _ = tmp;
    }

    #[test]
    fn nested_symlink_chain_denied() {
        // Task 312: link -> link -> outside is denied; canonicalization
        // follows the whole chain, so depth does not smuggle a target in.
        let (tmp, sb) = sandbox();
        std::os::unix::fs::symlink("/etc/passwd", tmp.path().join("link1")).unwrap();
        std::os::unix::fs::symlink(tmp.path().join("link1"), tmp.path().join("link2")).unwrap();
        assert!(matches!(
            sb.resolve(&PathBuf::from("link2")),
            Err(GuardError::Escape(_)) | Err(GuardError::SymlinkEscape { .. })
        ));
        let _ = tmp;
    }

    #[test]
    fn denial_text_carries_no_secret_content() {
        // Task 313: denials name the path but never echo file contents.
        // The guard never opens the file, so secret bytes cannot leak
        // through Display, and this pins that property.
        let (tmp, sb) = sandbox();
        fs::write(tmp.path().join(".env"), b"sk-live-SECRETVALUE-12345").unwrap();
        let err = sb
            .resolve(&PathBuf::from(".env"))
            .expect_err("secret path must be denied");
        let text = format!("{err}");
        assert!(!text.contains("sk-live"), "denial leaked content: {text}");
        assert!(text.contains(".env"), "denial must still name the path");
        let _ = tmp;
    }

    #[test]
    fn permission_denied_stat_fails_closed() {
        let (tmp, sb) = sandbox();
        // Root bypasses permission checks, which would make this vacuous.
        if unsafe { libc::geteuid() } == 0 {
            return;
        }
        // stat() needs no permission bits on the file itself, so the
        // denial is arranged one level up: without search permission on
        // the parent, canonicalization must fail closed, never resolve.
        let dir = tmp.path().join("locked-dir");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("f.txt"), b"x").unwrap();
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o000)).unwrap();
            let denied = sb.resolve(&PathBuf::from("locked-dir/f.txt")).is_err();
            std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
            assert!(denied, "unreadable path must fail closed");
        }
    }

    #[test]
    fn composition_table() {
        // Task 725: every owned tool denies the same way alone as composed —
        // one row per tool, each failure typed by its own module.
        let (tmp, sb) = sandbox();
        fs::write(tmp.path().join("doc.txt"), b"alpha\n").unwrap();
        fs::create_dir_all(tmp.path().join("sub")).unwrap();
        let root = sb.root().to_path_buf();
        let tcfg = crate::terminal::TerminalConfig::new(sb.clone(), root);
        let rows: Vec<(&str, &str)> = vec![
            ("terminal empty argv", "EmptyArgv"),
            ("terminal bad cwd", "Cwd"),
            ("read missing", "NotFound"),
            ("write is-dir", "IsDirectory"),
            ("edit missing", "Missing"),
            ("search bad regex", "BadRegex"),
            ("todo unknown", "UnknownId"),
            ("guard escape", "Escape"),
        ];
        for (label, want) in rows {
            let got = match label {
                "terminal empty argv" => match crate::terminal::run(&[], &tcfg) {
                    Err(crate::terminal::TerminalError::EmptyArgv) => "EmptyArgv",
                    _ => "OTHER",
                },
                "terminal bad cwd" => {
                    let mut bad =
                        crate::terminal::TerminalConfig::new(sb.clone(), PathBuf::from("/etc"));
                    bad.timeout = std::time::Duration::from_secs(5);
                    match crate::terminal::run(&["/bin/echo".to_owned()], &bad) {
                        Err(crate::terminal::TerminalError::Cwd(_)) => "Cwd",
                        _ => "OTHER",
                    }
                }
                "read missing" => match crate::read::read(
                    &sb,
                    &crate::read::ReadRequest::whole(PathBuf::from("ghost.txt")),
                ) {
                    Err(crate::read::ReadError::NotFound(_)) => "NotFound",
                    _ => "OTHER",
                },
                "write is-dir" => match crate::write::write(&sb, Path::new("sub"), b"x") {
                    Err(crate::write::WriteError::IsDirectory(_)) => "IsDirectory",
                    _ => "OTHER",
                },
                "edit missing" => {
                    match crate::edit::replace(&sb, Path::new("doc.txt"), "zzz", "Z", None) {
                        Err(crate::edit::EditError::Missing) => "Missing",
                        _ => "OTHER",
                    }
                }
                "search bad regex" => match crate::search::grep(
                    &sb,
                    Path::new("."),
                    "(",
                    crate::search::Mode::Regex,
                    10,
                    crate::search::DEFAULT_MAX_PER_FILE,
                    crate::search::DEFAULT_MAX_PER_DIR,
                ) {
                    Err(crate::search::SearchError::BadRegex(_)) => "BadRegex",
                    _ => "OTHER",
                },
                "todo unknown" => {
                    let mut st = crate::todo::Store::open(&sb, Path::new("t.json")).unwrap();
                    match st.complete(999) {
                        Err(crate::todo::TodoError::UnknownId(_)) => "UnknownId",
                        _ => "OTHER",
                    }
                }
                _ => match sb.resolve(&PathBuf::from("../../x")) {
                    Err(GuardError::Escape(_)) => "Escape",
                    _ => "OTHER",
                },
            };
            assert_eq!(got, want, "row {label}");
        }
        let _ = tmp;
    }
}
