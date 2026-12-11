//! Filesystem paths for the unbroker skill, ported from
//! `optional-skills/security/unbroker/scripts/paths.py` @ a6d60ed (79 LOC).
//!
//! Chosen Rust module name: `unbroker_paths` (leaf `paths` is too generic
//! for `crates/hermes-tools`; it would read as the crate's general path
//! module next to `path_security`/`path_utils`).
//!
//! Upstream contract (stdlib only):
//! - All per-subject data lives under `PDD_DATA_DIR`, defaulting to
//!   `$HERMES_HOME/unbroker`.
//! - `HERMES_HOME` itself defaults to `~/.hermes`.
//! - Empty-string env values count as unset (Python `or` semantics); only
//!   a missing or empty value falls back. Whitespace is kept verbatim.
//! - `skill_root()` is the skill directory (parent of `scripts/`); the
//!   broker DB and templates hang under it, while the live broker caches
//!   and the age identity hang under the data dir.
//!
//! DOCUMENTED DIVERGENCES:
//! - `skill_root()`: upstream resolves `Path(__file__).parent.parent` at
//!   runtime (with symlink resolution). Rust has no runtime source file,
//!   so this port anchors the default at compile time via
//!   `CARGO_MANIFEST_DIR` (`crates/hermes-tools` -> repo root ->
//!   `optional-skills/security/unbroker`) and honors an explicit
//!   `UNBROKER_SKILL_ROOT` env override (empty counts as unset). No I/O
//!   is performed and no existence is implied; `brokers_dir()` and
//!   `templates_dir()` are pure joins under whatever `skill_root()`
//!   returns.
//! - Home lookup reads `HOME` (POSIX) then `USERPROFILE` (Windows), then
//!   falls back to a relative `.hermes`. Upstream `Path.home()` raises
//!   when unresolvable instead of falling back.
//! - `subject_dir` and friends join `subject_id` verbatim with no
//!   traversal check, exactly like upstream `subjects_dir() / subject_id`.

use std::env;
use std::path::{Path, PathBuf};

/// Env var selecting the Hermes home (`hermes_home`).
pub const HERMES_HOME_ENV: &str = "HERMES_HOME";
/// Env var overriding the whole unbroker data dir (`data_dir`).
pub const PDD_DATA_DIR_ENV: &str = "PDD_DATA_DIR";
/// Env var overriding the age identity path (`age_identity_path`).
pub const PDD_AGE_IDENTITY_ENV: &str = "PDD_AGE_IDENTITY";
/// Explicit skill-root override (Rust-side seam; see module docs).
pub const UNBROKER_SKILL_ROOT_ENV: &str = "UNBROKER_SKILL_ROOT";

/// Env value, with empty counting as unset (Python `or` semantics).
fn env_path(key: &str) -> Option<PathBuf> {
    match env::var(key) {
        Ok(s) if !s.is_empty() => Some(PathBuf::from(s)),
        _ => None,
    }
}

/// OS home: `HOME`, else `USERPROFILE` (Windows), else none.
fn home_dir() -> Option<PathBuf> {
    if let Ok(s) = env::var("HOME") {
        if !s.is_empty() {
            return Some(PathBuf::from(s));
        }
    }
    if let Ok(s) = env::var("USERPROFILE") {
        if !s.is_empty() {
            return Some(PathBuf::from(s));
        }
    }
    None
}

fn default_hermes_home() -> PathBuf {
    match home_dir() {
        Some(h) => h.join(".hermes"),
        None => PathBuf::from(".hermes"),
    }
}

/// `$HERMES_HOME`, else `~/.hermes`.
pub fn hermes_home() -> PathBuf {
    env_path(HERMES_HOME_ENV).unwrap_or_else(default_hermes_home)
}

/// `$PDD_DATA_DIR`, else `hermes_home()/unbroker`.
pub fn data_dir() -> PathBuf {
    env_path(PDD_DATA_DIR_ENV).unwrap_or_else(|| hermes_home().join("unbroker"))
}

/// `data_dir()/config.json`.
pub fn config_path() -> PathBuf {
    data_dir().join("config.json")
}

/// `data_dir()/subjects`.
pub fn subjects_dir() -> PathBuf {
    data_dir().join("subjects")
}

/// `subjects_dir()/subject_id` (joined verbatim, like upstream).
pub fn subject_dir(subject_id: &str) -> PathBuf {
    subjects_dir().join(subject_id)
}

/// `subject_dir()/dossier.json`.
pub fn dossier_path(subject_id: &str) -> PathBuf {
    subject_dir(subject_id).join("dossier.json")
}

/// `subject_dir()/ledger.json`.
pub fn ledger_path(subject_id: &str) -> PathBuf {
    subject_dir(subject_id).join("ledger.json")
}

/// `subject_dir()/audit.jsonl`.
pub fn audit_path(subject_id: &str) -> PathBuf {
    subject_dir(subject_id).join("audit.jsonl")
}

/// `subject_dir()/evidence`.
pub fn evidence_dir(subject_id: &str) -> PathBuf {
    subject_dir(subject_id).join("evidence")
}

/// The skill directory (parent of `scripts/`).
///
/// Default is the compile-time repo checkout layout; set
/// `UNBROKER_SKILL_ROOT` to point at an installed copy.
pub fn skill_root() -> PathBuf {
    if let Some(p) = env_path(UNBROKER_SKILL_ROOT_ENV) {
        return p;
    }
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let repo = manifest
        .parent()
        .and_then(|p| p.parent())
        .unwrap_or(manifest);
    repo.join("optional-skills/security/unbroker")
}

/// `skill_root()/references/brokers`.
pub fn brokers_dir() -> PathBuf {
    skill_root().join("references").join("brokers")
}

/// Live broker snapshot pulled from BADBOOL (merged under the curated DB).
pub fn brokers_cache_path() -> PathBuf {
    data_dir().join("brokers-cache").join("badbool.json")
}

/// CA Data Broker Registry snapshot (separate coverage lane).
pub fn registry_cache_path() -> PathBuf {
    data_dir().join("brokers-cache").join("ca-registry.json")
}

/// `$PDD_AGE_IDENTITY`, else `data_dir()/age-identity.txt`.
pub fn age_identity_path() -> PathBuf {
    env_path(PDD_AGE_IDENTITY_ENV).unwrap_or_else(|| data_dir().join("age-identity.txt"))
}

/// `skill_root()/templates`.
pub fn templates_dir() -> PathBuf {
    skill_root().join("templates")
}
