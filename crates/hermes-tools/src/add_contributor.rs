//! Contributor email → GitHub login mapping writer.
//!
//! PARITY: `scripts/add_contributor.py` @ a6d60ed (138 LOC). New mappings live
//! as one file per email under `contributors/emails/` (filename = email,
//! content = login); the legacy `AUTHOR_MAP` dict in
//! `scripts/releases/authors_legacy.py` is frozen and never appended to.
//! Chosen Rust leaf name: `add_contributor` (no collision: no existing
//! `crates/hermes-tools/src/add_contributor.rs`).
//!
//! Behavior: idempotent add — an existing mapping with the same login reports
//! `Present`; an email already mapped to a different login (here or in the
//! legacy map) is refused so a typo cannot silently reassign someone's
//! commits. Emails colliding only in case are refused: on case-insensitive
//! filesystems (Windows, default macOS) they are the same file.
//!
//! Seams and divergences:
//! - The legacy lookup is a caller-provided closure (`legacy_login`); upstream
//!   imports `LEGACY_AUTHOR_MAP` from `scripts/releases/authors_legacy.py`.
//!   Production wires the same frozen map; tests inject fixtures. No Python
//!   import in Rust.
//! - Case folding is lowercase plus `ß` → `ss`, not full Unicode casefold; it
//!   covers the upstream `ß`/`SS` test. Other casefold-only pairs may differ.
//! - This library returns outcomes/errors; the caller prints. `Display` texts
//!   match the upstream stdout/stderr wording (single-quoted names; upstream
//!   `repr` would re-quote only names containing quotes, which validation
//!   rejects or tests avoid).
//! - `read_mapping_file` is fail-soft (`None` on any read failure) for
//!   directory loading; the add path still aborts on an existing-but-
//!   undecodable file instead of overwriting it, matching upstream (whose
//!   `UnicodeDecodeError` propagates past the `OSError` catch).
//! - The collision scan is name-sorted (deterministic); upstream `iterdir`
//!   order is filesystem-dependent. Single-collision outcomes are identical.

use std::fmt;
use std::path::Path;

/// CLI usage line from the upstream docstring.
pub const USAGE: &str = "Usage: add_contributor <email> <github-login> [comment...]";
/// Stdout text for the idempotent already-mapped path.
pub const PRESENT_MESSAGE: &str = "present";

/// Successful outcome of [`add_contributor`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AddOutcome {
    /// A new mapping file was written.
    Added,
    /// The email already maps to the same login; nothing changed.
    Present,
}

/// Failure of [`add_contributor`]. `exit_code` mirrors the upstream process
/// exit status: `2` for validation/usage, `1` for conflicts and I/O.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AddError {
    /// The email fails `_EMAIL_RE` (`^[^/\\\s]+@[^/\\\s]+$`).
    InvalidEmail(String),
    /// The login fails `_LOGIN_RE` (1–39 chars, alnum ends, alnum/hyphen inside).
    InvalidLogin(String),
    /// The email collides with an existing filename differing only in case.
    CaseCollision { email: String, existing: String },
    /// The email already maps to another login (mapping file or legacy map).
    AlreadyMapped {
        email: String,
        existing: String,
        asked: String,
    },
    /// The mapping directory or file could not be created/written.
    Io(String),
}

impl AddError {
    /// Upstream process exit status for this failure.
    pub fn exit_code(&self) -> i32 {
        match self {
            Self::InvalidEmail(_) | Self::InvalidLogin(_) => 2,
            Self::CaseCollision { .. } | Self::AlreadyMapped { .. } | Self::Io(_) => 1,
        }
    }
}

impl fmt::Display for AddError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidEmail(email) => {
                write!(f, "error: '{email}' does not look like a commit-author email")
            }
            Self::InvalidLogin(login) => {
                write!(f, "error: '{login}' is not a valid GitHub login")
            }
            Self::CaseCollision { email, existing } => write!(
                f,
                "error: {email} collides with existing mapping {existing} on \
                 case-insensitive filesystems (Windows/macOS) — the two are the same \
                 file there. Reuse that mapping, or resolve manually."
            ),
            Self::AlreadyMapped {
                email,
                existing,
                asked,
            } => write!(
                f,
                "error: {email} already maps to '{existing}' (asked for '{asked}') — \
                 resolve manually"
            ),
            Self::Io(detail) => write!(f, "error: cannot write contributor mapping: {detail}"),
        }
    }
}

impl std::error::Error for AddError {}

/// Stdout text for a fresh add: `added: contributors/emails/{email} -> {login}`.
pub fn added_message(email: &str, login: &str) -> String {
    format!("added: contributors/emails/{email} -> {login}")
}

/// Join trailing CLI words into the `# comment` line, as upstream
/// `" ".join(sys.argv[3:])` does.
pub fn join_comment(parts: &[&str]) -> String {
    parts.join(" ")
}

/// True when `email` matches upstream `_EMAIL_RE` (`^[^/\\\s]+@[^/\\\s]+$`):
/// no `/`, `\`, or whitespace, with an `@` that has content on both sides
/// (the character classes admit further `@` signs, so `a@b@c` is valid).
pub fn is_valid_email(email: &str) -> bool {
    if email.is_empty() {
        return false;
    }
    if email.bytes().any(|b| b == b'/' || b == b'\\') {
        return false;
    }
    if email.chars().any(char::is_whitespace) {
        return false;
    }
    match email.find('@') {
        None => false,
        Some(0) => false,
        Some(i) => i + 1 < email.len(),
    }
}

fn is_alnum_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric()
}

/// True when `login` matches upstream `_LOGIN_RE`
/// (`^[A-Za-z0-9](?:[A-Za-z0-9-]{0,37}[A-Za-z0-9])?$`): 1–39 chars, alnum at
/// both ends, alnum/hyphen inside. Consecutive hyphens are valid (legacy
/// accounts such as `Roger--Han` predate the current signup rules).
pub fn is_valid_login(login: &str) -> bool {
    let len = login.chars().count();
    if len == 0 || len > 39 {
        return false;
    }
    let bytes = login.as_bytes();
    if bytes.len() != len {
        return false;
    }
    if !is_alnum_byte(bytes[0]) || !is_alnum_byte(bytes[len - 1]) {
        return false;
    }
    bytes
        .iter()
        .all(|&b| is_alnum_byte(b) || b == b'-')
}

/// Strip surrounding whitespace and leading `@` signs, as upstream
/// `login.strip().lstrip("@")` does.
pub fn normalize_login(login: &str) -> &str {
    login.trim().trim_start_matches('@')
}

/// Case-fold for the collision scan: lowercase plus `ß` → `ss` (lowercase maps
/// `ẞ` to `ß` first). Covers the upstream `ß`/`SS` test; not full casefold.
fn case_fold(s: &str) -> String {
    s.to_lowercase().replace('ß', "ss")
}

/// An existing mapping whose filename differs from `email` only in case.
/// Exact matches are not collisions — that is the ordinary idempotent path.
/// `None` when the directory is missing or holds no such variant.
pub fn case_collision(emails_dir: &Path, email: &str) -> Option<String> {
    let entries = std::fs::read_dir(emails_dir).ok()?;
    let folded = case_fold(email);
    let mut names: Vec<String> = entries
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
        .into_iter()
        .find(|name| name != email && case_fold(name) == folded)
}

/// First non-empty, non-`#` line of `text`, with a UTF-8 BOM stripped
/// (upstream reads `utf-8-sig`).
fn first_data_line(text: &str) -> Option<String> {
    let text = text.strip_prefix('\u{FEFF}').unwrap_or(text);
    for line in text.lines() {
        let line = line.trim();
        if !line.is_empty() && !line.starts_with('#') {
            return Some(line.to_string());
        }
    }
    None
}

/// The login from a mapping file (first non-comment line). `None` when the
/// file is missing, unreadable, undecodable, or holds no data line.
pub fn read_mapping_file(path: &Path) -> Option<String> {
    let bytes = std::fs::read(path).ok()?;
    let text = std::str::from_utf8(&bytes).ok()?;
    first_data_line(text)
}

/// Add the `email` → `login` mapping under `emails_dir`, mirroring upstream
/// `add_contributor`: validate, refuse case collisions, honor the existing
/// mapping file and the frozen legacy map, otherwise write `login\n` plus an
/// optional `# comment\n` line. Pure filesystem work; the caller prints
/// [`added_message`]/[`PRESENT_MESSAGE`] on success and the [`AddError`]
/// display text on failure.
pub fn add_contributor(
    emails_dir: &Path,
    email: &str,
    login: &str,
    comment: &str,
    legacy_login: &dyn Fn(&str) -> Option<String>,
) -> Result<AddOutcome, AddError> {
    let email = email.trim();
    let login = normalize_login(login);

    if !is_valid_email(email) {
        return Err(AddError::InvalidEmail(email.to_string()));
    }
    if !is_valid_login(login) {
        return Err(AddError::InvalidLogin(login.to_string()));
    }

    if let Some(existing) = case_collision(emails_dir, email) {
        return Err(AddError::CaseCollision {
            email: email.to_string(),
            existing,
        });
    }

    let path = emails_dir.join(email);
    let existing = if path.is_file() {
        match std::fs::read(&path) {
            Err(_) => None,
            Ok(bytes) => match std::str::from_utf8(&bytes) {
                Err(_) => {
                    return Err(AddError::Io(format!(
                        "cannot decode existing mapping for '{email}'"
                    )));
                }
                Ok(text) => first_data_line(text),
            },
        }
    } else {
        None
    };
    let existing = match existing {
        Some(login) => Some(login),
        None => legacy_login(email),
    };
    if let Some(known) = existing {
        if known == login {
            return Ok(AddOutcome::Present);
        }
        return Err(AddError::AlreadyMapped {
            email: email.to_string(),
            existing: known,
            asked: login.to_string(),
        });
    }

    std::fs::create_dir_all(emails_dir)
        .map_err(|err| AddError::Io(format!("cannot create mapping directory: {err}")))?;
    let mut body = format!("{login}\n");
    if !comment.is_empty() {
        body.push_str(&format!("# {comment}\n"));
    }
    std::fs::write(&path, body)
        .map_err(|err| AddError::Io(format!("cannot write mapping for '{email}': {err}")))?;
    Ok(AddOutcome::Added)
}
