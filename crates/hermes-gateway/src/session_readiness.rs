//! Profile-bound setup probes: `gateway/session_readiness.py` @ a6d60ed.
//!
//! PARITY: `readiness` (upstream lines 11-44). The authority gate, the
//! parameter allowlist, the profile-scope check and the failure shape live
//! here. `setup_status` passes `runtime = false`; `setup_runtime_check`
//! passes `runtime = true` (gateway/session_controls.py:520-526).
//!
//! Upstream imports two collaborators inside the probe thread:
//! `hermes_cli.runtime_readiness.check_runtime_readiness` and
//! `hermes_cli.main._has_any_provider_configured`. Both are separate ledger
//! rows and are not ported yet, so the Rust port takes the probe as a required
//! callback: the caller binds the real provider stack when those rows land.
//! No probe result is invented here. `readiness_failure`'s optional
//! `error_code` belongs to that provider module, not to this function.

use std::collections::HashSet;
use std::fmt;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use hermes_constants::get_default_hermes_root;

/// Bounded wire codes, matching `AuthorityRefusal.reason`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    PermissionDenied,
    InvalidParams,
    ProfileMismatch,
}

impl Refusal {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::PermissionDenied => "permission_denied",
            Self::InvalidParams => "invalid_params",
            Self::ProfileMismatch => "profile_mismatch",
        }
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl std::error::Error for Refusal {}

/// PARITY: the `authority` argument's `profile_id` field.
#[derive(Debug, Clone)]
pub struct Authority {
    pub profile_id: String,
}

/// PARITY: the `actor` argument's `capabilities` and `profile_id` fields.
#[derive(Debug, Clone)]
pub struct Actor {
    pub capabilities: HashSet<String>,
    pub profile_id: String,
}

const SESSION_CREATE: &str = "session:create";
const IDENTITY_MARKERS: [&str; 6] = [
    "config.yaml",
    ".env",
    "SOUL.md",
    "profile.yaml",
    "auth.json",
    "state.db",
];
const RESERVED_NAMES: [&str; 5] = ["hermes", "test", "tmp", "root", "sudo"];
const DELETED_DIR: &str = ".deleted";

/// PARITY: `hermes_cli.profiles.validate_profile_name` + `PROFILE_ID_RE`
/// (`^[a-z0-9][a-z0-9_-]{0,63}$`). `default` is the root alias.
pub fn valid_profile_name(name: &str) -> bool {
    if name == "default" {
        return true;
    }
    let bytes = name.as_bytes();
    if bytes.is_empty() || bytes.len() > 64 {
        return false;
    }
    let first_ok = bytes[0].is_ascii_lowercase() || bytes[0].is_ascii_digit();
    if !first_ok {
        return false;
    }
    let rest_ok = bytes
        .iter()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'_' || *b == b'-');
    rest_ok && !RESERVED_NAMES.contains(&name)
}

fn resolve_tolerant(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

/// PARITY: `hermes_cli.web_server_profiles._resolve_profile_dir`, including
/// `validate_profile_name`, `profile_exists`, `get_profile_dir` and the
/// trailing `.resolve()`. `None` is the upstream `HTTPException` that the
/// caller turns into `profile_mismatch`. `default` needs no on-disk check.
pub fn resolve_profile_dir_from(default_home: &Path, name: &str) -> Option<PathBuf> {
    if name == "default" {
        return Some(resolve_tolerant(default_home));
    }
    if !valid_profile_name(name) {
        return None;
    }
    let dir = default_home.join("profiles").join(name);
    if !dir.is_dir() {
        return None;
    }
    let has_identity = IDENTITY_MARKERS.iter().any(|marker| {
        let marker = dir.join(marker);
        marker.is_file()
            || marker
                .symlink_metadata()
                .is_ok_and(|meta| meta.file_type().is_symlink())
    });
    if !has_identity {
        return None;
    }
    let tombstone = dir
        .parent()
        .unwrap_or(default_home)
        .join(DELETED_DIR)
        .join(name);
    if tombstone.exists() {
        return None;
    }
    Some(resolve_tolerant(&dir))
}

/// Production resolver: named profiles live under the default Hermes root,
/// never under the launch profile's own `HERMES_HOME`.
pub fn resolve_profile_dir(name: &str) -> Option<PathBuf> {
    resolve_profile_dir_from(&get_default_hermes_root(), name)
}

/// PARITY: `readiness` (upstream lines 11-44). `probe` receives
/// `(runtime, provider)` and returns the successful payload; an `Err` is the
/// caught `Exception` that upstream reports as `{'ok': false, 'error': ...}`
/// rather than raising.
pub fn readiness<F>(
    authority: &Authority,
    actor: &Actor,
    params: &Value,
    runtime: bool,
    probe: F,
) -> Result<Value, Refusal>
where
    F: FnOnce(bool, Option<&str>) -> Result<Value, String>,
{
    if !actor.capabilities.contains(SESSION_CREATE) || actor.profile_id != authority.profile_id {
        return Err(Refusal::PermissionDenied);
    }
    let Some(params) = params.as_object() else {
        return Err(Refusal::InvalidParams);
    };
    if params
        .keys()
        .any(|key| key != "profile" && !(runtime && key == "provider"))
        || params.values().any(|value| !value.is_string())
    {
        return Err(Refusal::InvalidParams);
    }

    if let Some(profile) = params
        .get("profile")
        .and_then(Value::as_str)
        .filter(|profile| !profile.is_empty())
    {
        let home = resolve_profile_dir(profile).ok_or(Refusal::ProfileMismatch)?;
        if home != Path::new(&authority.profile_id) {
            return Err(Refusal::ProfileMismatch);
        }
    }

    let provider = params
        .get("provider")
        .and_then(Value::as_str)
        .filter(|provider| !provider.is_empty());
    match probe(runtime, provider) {
        Ok(value) => Ok(value),
        Err(error) => Ok(json!({"ok": false, "error": error})),
    }
}
