//! Shell-path patterns for the Hermes home and its protected stores.
//!
//! PARITY: `approval/detection/hermes_store.py` @ a6d60ed (33 LOC).
//!
//! The terminal approval gate (`approval.detection.patterns`) prompts before
//! destructive verbs reach these targets; the store list is
//! `HERMES_PROTECTED_SUBPATHS`, shared with `agent.file_safety`'s write deny.
//!
//! This module ports only the four regex fragments. The match tables that
//! consume them (`patterns.py` `DANGEROUS_PATTERNS`) belong to the approval
//! gate crate, not here.
//!
//! `HERMES_PROTECTED_SUBPATHS` is inlined from
//! `hermes_cli/home_data_layout.py` @ a6d60ed:
//! `("state.db", "sessions", "browser-profile", "webapp",
//! *CREDENTIAL_STORE_DIRS)` where `CREDENTIAL_STORE_DIRS` is
//! `("mcp-tokens", "vault", "pairing", "platforms/pairing",
//! "whatsapp/session", "platforms/whatsapp/session", "matrix/store",
//! "platforms/matrix/store", "backend_migration")`.
//!
//! Lookahead (`(?=...)`) needs `fancy-regex`; the std `regex` crate rejects it.

use fancy_regex::Regex;
use once_cell::sync::Lazy;

/// Home subpaths the shell gate treats as protected stores.
///
/// PARITY: `HERMES_PROTECTED_SUBPATHS` import in `hermes_store.py`.
pub const HERMES_PROTECTED_SUBPATHS: &[&str] = &[
    "state.db",
    "sessions",
    "browser-profile",
    "webapp",
    "mcp-tokens",
    "vault",
    "pairing",
    "platforms/pairing",
    "whatsapp/session",
    "platforms/whatsapp/session",
    "matrix/store",
    "platforms/matrix/store",
    "backend_migration",
];

/// The Hermes home itself in its shell spellings.
///
/// PARITY: `_HERMES_HOME_ROOT`.
pub const HERMES_HOME_ROOT: &str =
    r"(?:~/\.hermes|(?:\$home|\$\{home\})/\.hermes|(?:\$hermes_home|\$\{hermes_home\}))";

/// Shell word end after a store path.
///
/// PARITY: `_PATH_WORD_END`.
pub const PATH_WORD_END: &str = r#"["']?(?=[\s"'`;|&<>()]|$)"#;

/// Escape a protected subpath the way upstream `re.escape(sub)` does.
///
/// The pinned subpaths only contain `[a-z_./-]`; the sole regex metachar is
/// `.`. Anything outside `[A-Za-z0-9_/]` is escaped so a future subpath with
/// regex syntax cannot break the alternation.
fn escape_subpath(sub: &str) -> String {
    let mut out = String::with_capacity(sub.len() + 2);
    for c in sub.chars() {
        if c.is_ascii_alphanumeric() || c == '_' || c == '/' {
            out.push(c);
        } else {
            out.push('\\');
            out.push(c);
        }
    }
    out
}

fn file_suffix(sub: &str) -> &'static str {
    if sub.ends_with(".db") {
        r"(?:-wal|-shm|-journal)?"
    } else {
        r#"(?:/[^\s"'`;|&<>()]*)?"#
    }
}

fn root_suffix(sub: &str) -> &'static str {
    if sub.ends_with(".db") {
        r"(?:-wal|-shm|-journal)?"
    } else if sub == "sessions" {
        r"/?"
    } else {
        r#"(?:/[^\s"'`;|&<>()]*)?"#
    }
}

/// A store, its SQLite sidecars (`state.db-wal`) or a path inside a directory
/// store (`sessions/x.jsonl`). Neighbours such as `state.db.bak` or
/// `sessions-old.tar` are not stores.
///
/// PARITY: `_HERMES_STORE_FILE`.
pub fn hermes_store_file_pattern() -> String {
    let alts: Vec<String> = HERMES_PROTECTED_SUBPATHS
        .iter()
        .map(|sub| format!("{}{}", escape_subpath(sub), file_suffix(sub)))
        .collect();
    format!("{}/(?:{}){}", HERMES_HOME_ROOT, alts.join("|"), PATH_WORD_END)
}

/// Overwrite target: same as the file pattern, except the `sessions`
/// directory itself is the root (new transcript files stay clean).
///
/// PARITY: `_HERMES_STORE_ROOT`.
pub fn hermes_store_root_pattern() -> String {
    let alts: Vec<String> = HERMES_PROTECTED_SUBPATHS
        .iter()
        .map(|sub| format!("{}{}", escape_subpath(sub), root_suffix(sub)))
        .collect();
    format!("{}/(?:{}){}", HERMES_HOME_ROOT, alts.join("|"), PATH_WORD_END)
}

/// The bare Hermes home itself (`~/.hermes`, optionally with `/*`).
///
/// PARITY: `_HERMES_HOME_BARE`.
pub fn hermes_home_bare_pattern() -> String {
    format!(r"{}/?\*?{}", HERMES_HOME_ROOT, PATH_WORD_END)
}

/// Either a store file or the bare home.
///
/// PARITY: `_HERMES_STORE_PATH`.
pub fn hermes_store_path_pattern() -> String {
    // Upstream wraps the two finished fragments: both already carry the
    // trailing word-end.
    format!(
        r"(?:{}|{})",
        hermes_store_file_pattern(),
        hermes_home_bare_pattern()
    )
}

static STORE_FILE_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(&hermes_store_file_pattern()).expect("hermes store file re"));
static STORE_ROOT_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(&hermes_store_root_pattern()).expect("hermes store root re"));
static HOME_BARE_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(&hermes_home_bare_pattern()).expect("hermes home bare re"));
static STORE_PATH_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(&hermes_store_path_pattern()).expect("hermes store path re"));

fn is_match(re: &Regex, text: &str) -> bool {
    re.is_match(text).unwrap_or(false)
}

/// True when `text` contains a store-file spelling (destructive-verb side).
pub fn is_store_file(text: &str) -> bool {
    is_match(&STORE_FILE_RE, text)
}

/// True when `text` contains an overwrite-target spelling.
pub fn is_store_root(text: &str) -> bool {
    is_match(&STORE_ROOT_RE, text)
}

/// True when `text` contains the bare home spelling.
pub fn is_home_bare(text: &str) -> bool {
    is_match(&HOME_BARE_RE, text)
}

/// True when `text` contains a store file or the bare home.
pub fn is_store_path(text: &str) -> bool {
    is_match(&STORE_PATH_RE, text)
}
