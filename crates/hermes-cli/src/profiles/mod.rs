//! Profile management for multiple isolated Hermes instances.
//!
//! PARITY: `hermes_cli/profiles.py` (pinned @ a6d60ed). 1:1 observable-behavior
//! port of the module's filesystem- and pure-logic surface: profile-id grammar
//! and validation, profile-dir/active-profile resolution, existence and
//! listing, alias/wrapper scripts, `profile.yaml` metadata, standalone/parked
//! classification, gateway serving enumeration, `.env` backfill, export
//! ignore/credential classification, export path selection, skill counting,
//! and the argv selectors used by the backend scan. The one upstream file is
//! split here like the crate's other large module (`dashboard_auth/`).
//!
//! # Seams (unported upstream modules — re-declared or injected, per RULES §1)
//!
//! Upstream `profiles.py` imports sibling modules that are separate inventory
//! keys and not yet ported. Where the dependency is constants or a small
//! predicate, the minimal data is re-declared here and marked `SEAM`; where
//! the dependency is a live subsystem, the value crosses as an injected
//! input, mirroring how upstream tests monkeypatch it:
//!
//! - `hermes_constants` profile-identity family (`PROFILE_ID_RE`, tombstones,
//!   `LOCAL_RUNTIME_ROOT_DIRS`) — re-declared below. The `hermes-constants`
//!   crate owns home resolution (`get_hermes_home`, `get_default_hermes_root`)
//!   and is the crate-level seam for `HERMES_HOME`/home-dir env access.
//! - `hermes_cli.home_data_layout`, `agent.file_safety`,
//!   `hermes_cli.profiles_export_scrub` — credential/runtime-dir constants
//!   re-declared in [`ignores`].
//! - `hermes_cli.profiles_cache` — `_cached_profile_read` / `json_safe_dumps`
//!   re-declared in [`meta`] (file-signature keyed derived-value cache).
//! - `hermes_cli.profiles_remove.delete_incomplete_message` — re-declared
//!   below (the tombstone predicate lives here as the seam).
//! - `hermes_cli.profiles_run_elsewhere` — the served-list filter crosses as
//!   the injected `runs_elsewhere_filter` of `profiles_to_serve`, and the
//!   denied-profiles-folder fallback is re-declared below
//!   (`own_profile_dir_when_unlistable`, live-only call shape).
//! - `gateway.status` / `hermes_cli.gateway` liveness — injected: callers pass
//!   the gateway-running and multiplexer probes (`profile_info_with`,
//!   `list_profiles_with`); there is no fake default.
//! - `plugins.memory.list_memory_provider_names` — injected as
//!   `check_alias_collision_with`; `check_alias_collision` passes the empty
//!   registry (the Rust port has no memory-provider plugin surface yet).
//! - `hermes_cli.config.read_user_config_raw` — the raw per-file YAML read is
//!   re-declared in [`meta`] over `hermes-utils`' safe loader; `config_exists`
//!   is the file-backend check (`config.yaml` exists) because remote config
//!   backends are not ported.
//! - `gateway.config._bool_token` — re-declared in [`serving`].
//! - `utils.atomic_yaml_write` — `hermes-utils::yaml::atomic_yaml_write`.
//!
//! # Environment inputs
//!
//! Upstream reads `os.environ` at several entry points. Per the repo's
//! injected-input seam convention, the env-value-shaped inputs are function
//! parameters here (`resolve_profile_env`'s `env_home`,
//! `current_profile_name`'s env lookup) and the ambient home/PATH reads go
//! through `hermes-constants` and the crate's existing `HERMES_HOME`/`HOME`
//! convention (see `config_cmd.rs`). Tests inject values exactly like the
//! upstream tests set them.
//!
//! # Blocked surface (not stubbed — named per RULES §9)
//!
//! The following upstream functions are NOT ported because they are thin
//! orchestrators over subsystems that are separate unported inventory keys;
//! faking them would be mock code. They ship with their owning slices:
//!
//! - `create_profile` / `delete_profile` / `rename_profile` (staging/publish
//!   protocol `profiles_initialization`, channel stripping `profile_channels`,
//!   durable identity `profile_identity`, memory-provider notification
//!   `profile_memory_config`, model seeding `profile_model_seed`, OS keychain
//!   vault `agent.vault_store`, single-use-OAuth stripping `hermes_cli.auth`,
//!   service managers s6/systemd/launchd, gateway process control
//!   `gateway.status`, Bot Desktop `bots.desktop`, MCP lifecycle, persistence
//!   assembly).
//! - `export_profile` / `import_profile` (tar.gz via `archive_safe`; the
//!   workspace has no tar/gzip dependency and std has none).
//! - `seed_profile_skills` (shells out to the Python oracle; RULES §1 forbids
//!   production code from shelling out to `hermes`/Python).
//! - `_check_gateway_running`, `_served_by_running_multiplexer`,
//!   `_live_default_multiplexer`, `_profile_bound_backend_pids` (psutil),
//!   `_stop_gateway_process`, `_stop_profile_backends`, `_stop_bot_desktop`,
//!   `_cleanup_gateway_service`, `_maybe_register_gateway_service`,
//!   `_maybe_unregister_gateway_service`, `_wait_then_force_kill`,
//!   `_notify_multiplexer`, `_purge_identity`.
//! - `_resolve_clone_source`, `_clone_file`, `_materialize_symlinked_files`,
//!   `_junction_target`, `_copytree_keep_junctions`, `_bootstrap_profile_dir`,
//!   `_clone_all_into`, `_strip_multiplex_flag`, `_clone_plugins_ignore`,
//!   `_clone_plugins`, `cloned_plugin_names` (clone-path internals of
//!   `create_profile`), `_seed_model_config`, `_migrate_profile_config_*`.
//!   The pure copytree ignore predicates they consume ARE ported and tested
//!   (`ignores::clone_all_copytree_ignore`, `ignores::default_export_ignore`,
//!   `ignores::non_exportable_entries`), and the private constants that only
//!   they consume (`_PROFILE_DIRS`, `_CLONE_CONFIG_FILES`,
//!   `_CLONE_SUBDIR_FILES`, `_CLONE_ALL_STRIP`) ship with the clone slice.
//!
//! Documented divergences beyond the seams: `normalize_profile_name` cannot
//! reject non-string input (Rust takes `&str`; upstream raises `ValueError`
//! for a numeric DB-row id per #88842 — the type system replaces that check),
//! and file signatures use `(mtime_ns, size, inode)` with `inode` fixed at 0
//! on Windows where std does not expose it.

pub mod argv;
pub mod ignores;
pub mod meta;
pub mod serving;
pub mod skills;
pub mod wrappers;

use std::ffi::OsStr;
use std::fs;
use std::io::ErrorKind;
use std::path::{Component, Path, PathBuf};
use std::sync::OnceLock;

use hermes_constants::{
    get_default_hermes_root, get_hermes_home, get_hermes_home_override, resolve_tolerant,
};
use regex::Regex;

pub use meta::{
    format_profile_label, read_profile_meta, set_profile_display_name, write_profile_meta,
    ProfileMeta,
};
pub use serving::{parked_marker_path, profile_is_parked, profile_is_standalone, profiles_to_serve};
pub use wrappers::{
    build_alias_map, check_alias_collision, check_alias_collision_with, create_wrapper_script,
    find_alias_for_profile, remove_wrapper_script,
};

// ── SEAM: hermes_constants profile-identity family (unported key) ──────────

/// SEAM: `hermes_constants.PROFILE_ID_RE` — canonical named-profile id
/// grammar; every profile-directory gate shares this one pattern.
pub(crate) fn profile_id_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^[a-z0-9][a-z0-9_-]{0,63}$").unwrap())
}

/// SEAM: `hermes_constants.LOCAL_RUNTIME_ROOT_DIRS` — Hermes-managed runtime
/// downloads at the root of a home; shared with backup so the lists cannot drift.
pub const LOCAL_RUNTIME_ROOT_DIRS: [&str; 3] = ["models", "runtimes", "node"];

/// SEAM: `hermes_constants._DELETED_PROFILES_DIR` — the tombstone lives beside
/// the profile dir (not inside) so a stale mkdir or rmtree cannot erase it.
const DELETED_PROFILES_DIR: &str = ".deleted";

/// SEAM: `hermes_constants.TOMBSTONE_INCOMPLETE` — a delete still under way
/// (or interrupted).
pub const TOMBSTONE_INCOMPLETE: &[u8] = b"incomplete\n";

/// SEAM: `hermes_constants.TOMBSTONE_DELETED` — a delete whose rmtree finished.
pub const TOMBSTONE_DELETED: &[u8] = b"deleted\n";

/// SEAM: `hermes_constants._PROFILE_IDENTITY_MARKERS` — files marking a real
/// profile; runtime side-effect dirs carry none of these and must never be
/// listed, served, ticked, or seeded.
const PROFILE_IDENTITY_MARKERS: [&str; 6] =
    ["config.yaml", ".env", "SOUL.md", "profile.yaml", "auth.json", "state.db"];

/// SEAM: `hermes_constants.profile_tombstone_path`.
pub fn profile_tombstone_path(profile_home: &Path) -> PathBuf {
    let name = profile_home.file_name().unwrap_or_default();
    profile_home
        .parent()
        .unwrap_or_else(|| Path::new(""))
        .join(DELETED_PROFILES_DIR)
        .join(name)
}

/// SEAM: `hermes_constants.named_profile_is_deleted`.
pub fn named_profile_is_deleted(profile_home: &Path) -> bool {
    profile_tombstone_path(profile_home).exists()
}

/// SEAM: `hermes_constants.named_profile_has_identity` — a dangling symlinked
/// marker (clone/migration leftover) is still an identity claim.
pub fn named_profile_has_identity(profile_home: &Path) -> bool {
    PROFILE_IDENTITY_MARKERS
        .iter()
        .any(|marker| {
            let path = profile_home.join(marker);
            path.is_file() || path.is_symlink()
        })
}

/// SEAM: `hermes_constants.named_profile_is_live` — an existing dir with
/// identity that has not been deleted. `-p`/`--profile` resolution and
/// `profile_exists` share this so a stale ghost shell can never be started.
pub fn named_profile_is_live(profile_home: &Path) -> bool {
    profile_home.is_dir()
        && named_profile_has_identity(profile_home)
        && !named_profile_is_deleted(profile_home)
}

/// SEAM: `hermes_constants.named_profile_delete_incomplete` — a tombstoned
/// home left by a delete, even if rmtree already removed its identity files.
pub fn named_profile_delete_incomplete(profile_home: &Path) -> bool {
    if !profile_home.is_dir() || !named_profile_is_deleted(profile_home) {
        return false;
    }
    if named_profile_has_identity(profile_home) {
        // Legacy tombstones from before delete recorded its state.
        return true;
    }
    // Only a record that reads as a finished delete may be replaced as a shell.
    match fs::read(profile_tombstone_path(profile_home)) {
        Ok(bytes) => bytes.trim_ascii_end() != TOMBSTONE_DELETED.trim_ascii_end(),
        Err(_) => true,
    }
}

/// SEAM: `hermes_constants.mark_named_profile_deleted`.
pub fn mark_named_profile_deleted(profile_home: &Path, incomplete: bool) {
    let marker = profile_tombstone_path(profile_home);
    if let Some(parent) = marker.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let _ = fs::write(&marker, if incomplete { TOMBSTONE_INCOMPLETE } else { TOMBSTONE_DELETED });
}

/// SEAM: `hermes_constants.clear_named_profile_deleted` (`unlink(missing_ok=True)`).
pub fn clear_named_profile_deleted(profile_home: &Path) {
    let _ = fs::remove_file(profile_tombstone_path(profile_home));
}

// ── Errors ──────────────────────────────────────────────────────────────────

/// Error surface of the module, named after the upstream exception kinds.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ProfilesError {
    /// Python `ValueError`.
    #[error("{0}")]
    Value(String),
    /// Python `FileNotFoundError`.
    #[error("{0}")]
    NotFound(String),
    /// Python `FileExistsError`.
    #[error("{0}")]
    Exists(String),
    /// Python `OSError` propagation.
    #[error("{0}")]
    Io(String),
}

pub(crate) fn err_io(err: std::io::Error) -> ProfilesError {
    ProfilesError::Io(err.to_string())
}

// ── Reserved names ──────────────────────────────────────────────────────────

/// Names that cannot be used as profile aliases.
///
/// PARITY: `profiles._RESERVED_NAMES`.
pub(crate) const RESERVED_NAMES: [&str; 6] = ["hermes", "default", "test", "tmp", "root", "sudo"];

/// Hermes subcommands that cannot be used as profile names/aliases. Server
/// subcommands (`dashboard`, `serve`, `webapp`) are deliberately absent: an
/// alias named like one keeps working (`hermes profile create dashboard`).
///
/// PARITY: `profiles._HERMES_SUBCOMMANDS`.
pub(crate) const HERMES_SUBCOMMANDS: [&str; 25] = [
    "chat",
    "model",
    "gateway",
    "setup",
    "whatsapp",
    "login",
    "logout",
    "status",
    "cron",
    "doctor",
    "dump",
    "config",
    "pairing",
    "skills",
    "tools",
    "mcp",
    "connectors",
    "sessions",
    "insights",
    "version",
    "update",
    "uninstall",
    "profile",
    "plugins",
    "acp",
];

// ── Validation ──────────────────────────────────────────────────────────────

const PROFILE_NAME_RULE: &str = "Use lowercase letters, numbers, '-' or '_', \
starting with a letter or number, up to 64 characters";

/// Best-effort valid id derived from `name` (`'My Work'` -> `'my-work'`);
/// `my-work` if nothing usable.
///
/// PARITY: `profiles._suggest_profile_name`.
fn suggest_profile_name(name: &str) -> String {
    // Sub-run collapse: Python's `re.sub(r"[^a-z0-9_-]+", "-", …)` replaces
    // each RUN of foreign characters with a single '-'.
    let mut candidate = String::new();
    let mut last_dash = false;
    for ch in name.trim().to_lowercase().chars() {
        if ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '-' || ch == '_' {
            candidate.push(ch);
            last_dash = false;
        } else if !last_dash {
            candidate.push('-');
            last_dash = true;
        }
    }
    let candidate = candidate.trim_matches(['-', '_']).chars().take(64).collect::<String>();
    if profile_id_re().is_match(&candidate) {
        candidate
    } else {
        "my-work".to_string()
    }
}

fn invalid_profile_name_error(name: &str) -> ProfilesError {
    let suggestion = suggest_profile_name(name);
    ProfilesError::Value(format!(
        "'{name}' is not a valid profile name. {PROFILE_NAME_RULE} (for example: {suggestion}). \
Then run `hermes profile create {suggestion}`."
    ))
}

/// Canonical profile id used on disk and in `-p` argv: lowercase, `default`
/// matched case-insensitively. Dashboards/tools may pass title-cased labels —
/// normalize before validation, assignment, and subprocess spawn (#18498).
///
/// Divergence: upstream raises `ValueError` for non-string input (a numeric
/// profile id silently coerced via `str()` becomes a real on-disk profile
/// directory, #88842); Rust's `&str` parameter makes that coercion
/// unrepresentable, so the check is the type system's.
///
/// PARITY: `profiles.normalize_profile_name`.
pub fn normalize_profile_name(name: &str) -> Result<String, ProfilesError> {
    let stripped = name.trim();
    if stripped.is_empty() {
        return Err(ProfilesError::Value("profile name cannot be empty".to_string()));
    }
    if stripped.to_lowercase() == "default" {
        return Ok("default".to_string());
    }
    Ok(stripped.to_lowercase())
}

/// Error unless `name` is a valid profile id (strict as-given lowercase —
/// normalize mixed-case input first) and not reserved; `default` passes.
///
/// PARITY: `profiles.validate_profile_name`.
pub fn validate_profile_name(name: &str) -> Result<(), ProfilesError> {
    if name == "default" {
        return Ok(()); // special alias for ~/.hermes
    }
    if !profile_id_re().is_match(name) {
        return Err(invalid_profile_name_error(name));
    }
    if RESERVED_NAMES.contains(&name) {
        return Err(ProfilesError::Value(format!(
            "Profile name '{name}' is reserved — it collides with either \
the Hermes installation itself or a common system binary.  Pick a different name."
        )));
    }
    Ok(())
}

/// Error unless `name` is a safe wrapper filename: it is used verbatim under
/// `~/.local/bin`, so `../../.bashrc` must never escape the wrapper dir.
///
/// PARITY: `profiles.validate_alias_name`.
pub fn validate_alias_name(name: &str) -> Result<(), ProfilesError> {
    if !profile_id_re().is_match(name) {
        return Err(ProfilesError::Value(format!(
            "Invalid alias name '{name}'. {PROFILE_NAME_RULE}."
        )));
    }
    Ok(())
}

/// normalize + validate in one step; returns the canonical id.
///
/// PARITY: `profiles._canon_valid`.
pub(crate) fn canon_valid(name: &str) -> Result<String, ProfilesError> {
    let canon = normalize_profile_name(name)?;
    validate_profile_name(&canon)?;
    Ok(canon)
}

// ── Error constructors ──────────────────────────────────────────────────────

/// SEAM: `hermes_cli.profiles_remove.delete_incomplete_message` — the one
/// refusal every surface gives for a profile whose delete did not finish.
fn delete_incomplete_message(canon: &str, profile_dir: Option<&Path>) -> Option<String> {
    let dir = profile_dir?;
    if !named_profile_delete_incomplete(dir) {
        return None;
    }
    Some(format!(
        "Deletion of profile '{canon}' did not finish: {} still holds its files. \
Finish it with `hermes profile delete {canon}`, or keep it with \
`hermes profile rename {canon} <new-name>`.",
        dir.display()
    ))
}

/// PARITY: `profiles._missing_profile_error`.
fn missing_profile_error(canon: &str, profile_dir: Option<&Path>) -> ProfilesError {
    let missing = format!(
        "Profile '{canon}' does not exist. Create it with: hermes profile create {canon}"
    );
    ProfilesError::NotFound(delete_incomplete_message(canon, profile_dir).unwrap_or(missing))
}

/// For delete/rename/export of a name that matches no profile (likely a typo).
///
/// PARITY: `profiles._unknown_profile_error`.
fn unknown_profile_error(canon: &str) -> ProfilesError {
    ProfilesError::NotFound(format!(
        "No profile named '{canon}'. See your profiles with: hermes profile list"
    ))
}

/// Upstream-private (`_profile_exists_error`); published because its
/// consumers (create/import/rename) ship with the blocked CRUD slice.
///
/// PARITY: `profiles._profile_exists_error`.
pub fn profile_exists_error(canon: &str, profile_dir: Option<&Path>) -> ProfilesError {
    ProfilesError::Exists(delete_incomplete_message(canon, profile_dir).unwrap_or_else(|| {
        format!(
            "A profile named '{canon}' already exists. Switch to it with \
`hermes profile use {canon}`, see all profiles with `hermes profile list`, \
or choose a different name."
        )
    }))
}

// ── Path helpers ────────────────────────────────────────────────────────────

/// Named-profiles root, anchored to the Hermes root (NOT the current
/// HERMES_HOME, which may itself be a profile) so `coder profile list` sees
/// all profiles.
///
/// PARITY: `profiles._get_profiles_root`.
pub(crate) fn profiles_root() -> PathBuf {
    get_default_hermes_root().join("profiles")
}

/// Default (pre-profile) HERMES_HOME: `~/.hermes`, or HERMES_HOME itself in
/// Docker/custom deployments (e.g. `/opt/data`). Rides the `hermes-constants`
/// seam for `hermes_constants.get_default_hermes_root`.
///
/// PARITY: `profiles._get_default_hermes_home`.
pub(crate) fn default_hermes_home() -> PathBuf {
    get_default_hermes_root()
}

/// PARITY: `profiles._get_active_profile_path`.
fn active_profile_path() -> PathBuf {
    get_default_hermes_root().join("active_profile")
}

/// Strip a UTF-8 BOM the way Python's `utf-8-sig` codec does.
pub(crate) fn strip_bom(text: &str) -> &str {
    text.strip_prefix('\u{feff}').unwrap_or(text)
}

/// Resolve a profile name to its HERMES_HOME directory.
///
/// The name becomes a path component under `profiles/`; refuse anything that
/// is not a valid profile id so every caller (WS params, `/p/<profile>/`
/// prefixes, tool args) fails closed instead of escaping the root. The regex
/// only, not the reserved list: a pre-reserved-list dir like `profiles/hermes`
/// may still exist and must keep resolving.
///
/// PARITY: `profiles.get_profile_dir`.
pub fn get_profile_dir(name: &str) -> Result<PathBuf, ProfilesError> {
    let canon = normalize_profile_name(name)?;
    if canon == "default" {
        return Ok(get_default_hermes_root());
    }
    if !profile_id_re().is_match(&canon) {
        return Err(invalid_profile_name_error(&canon));
    }
    Ok(profiles_root().join(canon))
}

/// `(canon, profile_dir)` for an existing profile; NotFound otherwise.
///
/// PARITY: `profiles._existing_profile_dir`.
fn existing_profile_dir(name: &str) -> Result<(String, PathBuf), ProfilesError> {
    let canon = canon_valid(name)?;
    let profile_dir = get_profile_dir(&canon)?;
    if !profile_dir.is_dir() {
        return Err(unknown_profile_error(&canon));
    }
    Ok((canon, profile_dir))
}

// ── Existence ───────────────────────────────────────────────────────────────

/// Check whether a live (non-tombstoned) profile directory exists.
///
/// PARITY: `profiles.profile_exists`.
pub fn profile_exists(name: &str) -> bool {
    let canon = match normalize_profile_name(name) {
        Ok(canon) => canon,
        Err(_) => return false,
    };
    let profile_dir = match get_profile_dir(&canon) {
        Ok(dir) => dir,
        Err(_) => return false,
    };
    if canon == "default" {
        return true;
    }
    named_profile_is_live(&profile_dir)
}

/// True when `name` refers to the profile served from `home` (default: the
/// current home). Lets single-profile gateways decide whether a
/// `/p/<profile>/` URL prefix is self-referential (safe on the bare route) or
/// names a different profile, which must fail closed. Invalid names return
/// false.
///
/// PARITY: `profiles.profile_matches_home`.
pub fn profile_matches_home(name: &str, home: Option<&Path>) -> bool {
    let target = match get_profile_dir(name) {
        Ok(target) => target,
        Err(_) => return false,
    };
    let home = match home {
        Some(home) => expanduser(home),
        None => get_hermes_home(),
    };
    resolve_tolerant(&expanduser(&target)) == resolve_tolerant(&home)
}

/// Python `Path.expanduser` for the leading-`~` shapes the port can meet.
fn expanduser(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    if text == "~" {
        return home_dir();
    }
    if let Some(rest) = text.strip_prefix("~/") {
        return home_dir().join(rest);
    }
    path.to_path_buf()
}

pub(crate) fn home_dir() -> PathBuf {
    // Same "." fallback the home-resolution seam uses when no home exists.
    std::env::home_dir().unwrap_or_else(|| PathBuf::from("."))
}

// ── Listing ─────────────────────────────────────────────────────────────────

/// SEAM: `hermes_cli.profiles_run_elsewhere.own_profile_dir_when_unlistable`
/// (its only call site passes `live_only=True`, baked here). A process whose
/// home is a named profile directly under the denied root is a backend a
/// plugin runs elsewhere and sees its own profile; any other process gets the
/// original error re-raised.
fn own_profile_dir_when_unlistable(
    profiles_root: &Path,
    denied: std::io::Error,
) -> Result<Vec<PathBuf>, ProfilesError> {
    let own = get_hermes_home();
    let parent_matches = own.parent().map(|p| same_path(p, profiles_root)).unwrap_or(false);
    let name_matches = own
        .file_name()
        .and_then(OsStr::to_str)
        .map(|n| profile_id_re().is_match(n))
        .unwrap_or(false);
    if !parent_matches || !name_matches {
        return Err(ProfilesError::Io(denied.to_string()));
    }
    if !named_profile_has_identity(&own) {
        return Ok(Vec::new());
    }
    // The tombstone folder can be denied too; a running backend's own profile is live.
    if named_profile_is_deleted(&own) {
        return Ok(Vec::new());
    }
    Ok(vec![own])
}

/// Python `os.path.normcase` + `Path.resolve(strict=False)` equality.
pub(crate) fn same_path(a: &Path, b: &Path) -> bool {
    let a = resolve_tolerant(a).to_string_lossy().into_owned();
    let b = resolve_tolerant(b).to_string_lossy().into_owned();
    if cfg!(windows) {
        a.to_lowercase().replace('/', "\\") == b.to_lowercase().replace('/', "\\")
    } else {
        a == b
    }
}

/// Sorted valid named-profile dirs, either live or left by incomplete deletes.
///
/// A dir is a profile only when it carries an identity marker: cron/logging
/// side-effects and pre-tombstone ghost shells leave marker-less dirs that
/// must not be listed, served, ticked, or `.env`-seeded. Incomplete deletes
/// are shown only in the CLI recovery list, never served. A named profile's
/// process denied the profiles folder (a backend a plugin runs elsewhere) sees
/// only its own, and none in the recovery list; any other process gets the
/// error.
///
/// PARITY: `profiles._iter_named_profile_dirs`.
pub(crate) fn iter_named_profile_dirs(
    incomplete_only: bool,
) -> Result<Vec<PathBuf>, ProfilesError> {
    let root = profiles_root();
    if !root.is_dir() {
        return Ok(Vec::new());
    }
    let read_dir = match fs::read_dir(&root) {
        Ok(read_dir) => read_dir,
        Err(err) if err.kind() == ErrorKind::PermissionDenied => {
            // A denied backend sees the profile it runs; the recovery list of
            // unfinished deletes is the host's, so an incomplete-only listing
            // reports none of them.
            return if incomplete_only {
                Ok(Vec::new())
            } else {
                own_profile_dir_when_unlistable(&root, err)
            };
        }
        Err(err) => return Err(err_io(err)),
    };
    let mut entries: Vec<PathBuf> = Vec::new();
    for entry in read_dir {
        match entry {
            Ok(entry) => entries.push(entry.path()),
            Err(err) if err.kind() == ErrorKind::PermissionDenied => {
                return if incomplete_only {
                    Ok(Vec::new())
                } else {
                    own_profile_dir_when_unlistable(&root, err)
                };
            }
            Err(err) => return Err(err_io(err)),
        }
    }
    entries.sort();
    Ok(entries
        .into_iter()
        .filter(|entry| {
            let eligible = if incomplete_only {
                named_profile_delete_incomplete(entry)
            } else {
                named_profile_is_live(entry)
            };
            match entry.file_name().and_then(OsStr::to_str) {
                Some(name) => name != "default" && profile_id_re().is_match(name) && eligible,
                None => false,
            }
        })
        .collect())
}

/// Cheap name-only listing (`default` + LIVE profile dirs). Unlike the full
/// listing this reads NO per-profile config — safe for hot paths (cron target
/// listings, create validation). Tombstoned shells are skipped like everywhere
/// else: a stale process that re-mkdirs a deleted profile's directory must not
/// resurface it as a cron target.
///
/// PARITY: `profiles.list_profile_names`.
pub fn list_profile_names() -> Vec<String> {
    let mut names = vec!["default".to_string()];
    // OSError suppressed exactly like upstream's contextlib.suppress: an
    // unreadable profiles folder leaves the default alone.
    if let Ok(dirs) = iter_named_profile_dirs(false) {
        names.extend(
            dirs.iter()
                .filter_map(|entry| entry.file_name().and_then(OsStr::to_str).map(str::to_string)),
        );
    }
    names
}

// ── ProfileInfo ─────────────────────────────────────────────────────────────

/// Summary information about a profile.
///
/// PARITY: `profiles.ProfileInfo` (all fields, in upstream order).
#[derive(Debug, Clone, PartialEq)]
pub struct ProfileInfo {
    pub name: String,
    pub path: PathBuf,
    pub is_default: bool,
    pub gateway_running: bool,
    pub model: Option<String>,
    pub provider: Option<String>,
    pub has_env: bool,
    pub skill_count: u64,
    pub alias_path: Option<PathBuf>,
    /// Custom alias (wrapper file name) when it differs from `name`; `name`
    /// when a profile-named wrapper exists; None if no wrapper points here.
    pub alias_name: Option<String>,
    /// Distribution metadata (None if the profile wasn't installed from a
    /// distribution).
    pub distribution_name: Option<String>,
    pub distribution_version: Option<String>,
    pub distribution_source: Option<String>,
    /// 1-2 sentence role description from `profile.yaml`; empty when never
    /// described. Surfaced to the kanban decomposer so it routes work by role.
    pub description: String,
    /// True when `description` was LLM-generated and not yet user-confirmed
    /// (dashboard shows a "review" badge).
    pub description_auto: bool,
    /// Presentation-only display name;
    /// resolution/comparison/spawn always use `name`.
    pub display_name: String,
    /// Bot Mode title (`profile.yaml` `ui_meta['hermes-bots'].title`) — the
    /// name the Bots roster shows. Presentation-only, like `display_name`.
    pub bot_title: String,
    /// Only `{"hermes-bots": {...}}`: other plugins' ui_meta (group-chat logs,
    /// images) stays off rosters.
    pub ui_meta: serde_json::Value,
    /// Canonical ids this profile was previously known by (`hermes profile
    /// rename` appends here). Lets Bot Mode group chats re-link persisted
    /// member descriptors to the renamed live profile (#110200).
    pub previous_names: Vec<String>,
}

/// Build one `ProfileInfo` from a profile directory.
///
/// SEAM: upstream composes `_check_gateway_running(path)` with
/// `_served_by_running_multiplexer(name)` (non-default profiles only) from the
/// unported `gateway.status` / `hermes_cli.gateway` modules; both cross here
/// as injected probes with no fake default.
///
/// PARITY: `profiles._profile_info`.
pub(crate) fn profile_info_with(
    name: &str,
    path: &Path,
    is_default: bool,
    alias_name: Option<&str>,
    lazy_skill_count: bool,
    gateway_running_probe: &dyn Fn(&Path) -> bool,
    served_by_multiplexer_probe: &dyn Fn(&str) -> bool,
) -> ProfileInfo {
    let (model, provider) = meta::read_config_model(path);
    let (distribution_name, distribution_version, distribution_source) =
        meta::read_distribution_meta(path);
    let meta = read_profile_meta(path);
    let alias_path = alias_name.and_then(wrappers::find_our_wrapper);
    let mut gateway_running = gateway_running_probe(path);
    if !is_default && !gateway_running {
        gateway_running = served_by_multiplexer_probe(name);
    }
    let skill_count = if lazy_skill_count {
        skills::cached_skill_count(path)
    } else {
        skills::count_skills(path)
    };
    ProfileInfo {
        name: name.to_string(),
        path: path.to_path_buf(),
        is_default,
        gateway_running,
        model,
        provider,
        has_env: path.join(".env").exists(),
        skill_count,
        alias_path,
        alias_name: alias_name.map(str::to_string),
        distribution_name,
        distribution_version,
        distribution_source,
        description: meta.description,
        description_auto: meta.description_auto,
        display_name: meta.display_name,
        bot_title: meta.bot_title,
        ui_meta: meta.ui_meta,
        previous_names: meta.previous_names,
    }
}

/// Return info for all profiles, including the default.
///
/// `lazy_skill_count=true` is for POLLED callers (`GET /api/profiles`,
/// `profiles.list`): `skill_count` is the last known value, refreshed
/// off-request, so the request never walks a skill tree (#114041). Default
/// false counts synchronously (CLI, detail views).
///
/// SEAM: the two liveness probes cross as injected inputs (see
/// `profile_info_with`); upstream's plain `list_profiles()` is this call with
/// the real gateway probes.
///
/// PARITY: `profiles.list_profiles`.
pub fn list_profiles_with(
    lazy_skill_count: bool,
    gateway_running_probe: &dyn Fn(&Path) -> bool,
    served_by_multiplexer_probe: &dyn Fn(&str) -> bool,
) -> Result<Vec<ProfileInfo>, ProfilesError> {
    let mut profiles: Vec<ProfileInfo> = Vec::new();
    let default_home = get_default_hermes_root();
    if default_home.is_dir() {
        profiles.push(profile_info_with(
            "default",
            &default_home,
            true,
            None,
            lazy_skill_count,
            gateway_running_probe,
            served_by_multiplexer_probe,
        ));
    }
    let named = iter_named_profile_dirs(false)?;
    if !named.is_empty() {
        // ONCE, not per profile (was the dominant cost).
        let alias_map = build_alias_map();
        for entry in &named {
            let name = entry.file_name().and_then(OsStr::to_str).unwrap_or_default().to_string();
            let canon = normalize_profile_name(&name)?;
            let alias_name = alias_map.get(&canon).cloned();
            profiles.push(profile_info_with(
                &name,
                entry,
                false,
                alias_name.as_deref(),
                lazy_skill_count,
                gateway_running_probe,
                served_by_multiplexer_probe,
            ));
        }
    }
    Ok(profiles)
}

// ── Active profile (sticky default) ─────────────────────────────────────────

/// Read the sticky active profile name (of `root`, default: this process's
/// Hermes root).
///
/// PARITY: `profiles.get_active_profile`.
pub fn get_active_profile(root: Option<&Path>) -> String {
    let path = match root {
        Some(root) => root.join("active_profile"),
        None => active_profile_path(),
    };
    match fs::read_to_string(&path) {
        Ok(text) => {
            let name = strip_bom(&text).trim();
            if name.is_empty() {
                "default".to_string()
            } else {
                name.to_string()
            }
        }
        // FileNotFoundError, UnicodeDecodeError, OSError: the default applies.
        Err(_) => "default".to_string(),
    }
}

/// Set the sticky active profile (`default` = remove the file).
///
/// PARITY: `profiles.set_active_profile`.
pub fn set_active_profile(name: &str) -> Result<(), ProfilesError> {
    let canon = canon_valid(name)?;
    if canon != "default" && !profile_exists(&canon) {
        return Err(missing_profile_error(&canon, Some(&get_profile_dir(&canon)?)));
    }
    let path = active_profile_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(err_io)?;
    }
    if canon == "default" {
        // `unlink(missing_ok=True)`: only a missing file is fine to ignore;
        // any other OSError propagates.
        if let Err(err) = fs::remove_file(&path) {
            if err.kind() != ErrorKind::NotFound {
                return Err(err_io(err));
            }
        }
    } else {
        let tmp = path.with_extension("tmp"); // atomic write
        fs::write(&tmp, format!("{canon}\n")).map_err(err_io)?;
        fs::rename(&tmp, &path).map_err(err_io)?;
    }
    Ok(())
}

/// If the sticky active profile is `old`, point it at `new` and print
/// `message`. Never raises. Upstream-private (`_retarget_active_profile`);
/// published because its consumers (delete/rename) ship with the blocked CRUD
/// slice.
///
/// PARITY: `profiles._retarget_active_profile`.
pub fn retarget_active_profile(old: &str, new: &str, message: &str) {
    if get_active_profile(None) == old && set_active_profile(new).is_ok() {
        println!("{message}");
    }
}

/// Profile name inferred from HERMES_HOME: `"default"` when unset or
/// `~/.hermes`, the name under `~/.hermes/profiles/<name>`, `"custom"` for any
/// other path.
///
/// PARITY: `profiles.get_active_profile_name`.
pub fn get_active_profile_name() -> String {
    let resolved = resolve_tolerant(&get_hermes_home());
    if resolved == resolve_tolerant(&get_default_hermes_root()) {
        return "default".to_string();
    }
    let root = resolve_tolerant(&profiles_root());
    if let Ok(rest) = resolved.strip_prefix(&root) {
        let components: Vec<Component<'_>> = rest.components().collect();
        if components.len() == 1 {
            if let Some(name) = components[0].as_os_str().to_str() {
                if profile_id_re().is_match(name) {
                    return name.to_string();
                }
            }
        }
    }
    "custom".to_string()
}

/// Identity of the profile the current task runs FOR: the `HERMES_HOME`
/// override when one is bound (a multiplexed cron tick, a routed gateway
/// turn), else a launcher-pinned `HERMES_PROFILE_NAME`/`HERMES_PROFILE`, else
/// the name derived from the process's `HERMES_HOME`; `default` when nothing
/// names a profile.
///
/// The env pin is read only outside an override: `os.environ` is the LAUNCH
/// profile's, so under an override it would re-label a served profile's board
/// writes with the host's identity.
///
/// SEAM: upstream reads `os.environ` directly; the repo's injected-input seam
/// convention passes the lookup as a parameter.
///
/// PARITY: `profiles.current_profile_name`.
pub fn current_profile_name(
    env: &dyn Fn(&str) -> Option<String>,
    default: Option<&str>,
) -> Option<String> {
    if get_hermes_home_override().is_none() {
        for env_name in ["HERMES_PROFILE_NAME", "HERMES_PROFILE"] {
            let value = env(env_name).unwrap_or_default().trim().to_string();
            if !value.is_empty() {
                return Some(value);
            }
        }
    }
    // Upstream falls back to `get_active_profile_name() or default`; that
    // call never returns empty, so `default` is unreachable — kept for the
    // upstream signature.
    let _ = default;
    Some(get_active_profile_name())
}

// ── Profile env resolution ──────────────────────────────────────────────────

/// Hermes root named by an exported `HERMES_HOME`: the grandparent of a
/// profile-shaped value (`<root>/profiles/<name>`, mirrors
/// `get_default_hermes_root()`), the value itself otherwise, `default_root`
/// when unset. Pure: callers pass any process's env, not only `os.environ`.
///
/// PARITY: `profiles.profile_root_for_env_home`.
pub fn profile_root_for_env_home(env_home: &str, default_root: &Path) -> PathBuf {
    let env_home = env_home.trim();
    if env_home.is_empty() {
        return default_root.to_path_buf();
    }
    let env_path = PathBuf::from(env_home);
    match env_path.parent().and_then(Path::file_name) {
        Some(name) if name == OsStr::new("profiles") => {
            match env_path.parent().and_then(Path::parent) {
                Some(grandparent) => {
                    // Python `Path("profiles/foo").parent.parent` is `Path(".")`,
                    // never the empty path.
                    if grandparent.as_os_str().is_empty() {
                        PathBuf::from(".")
                    } else {
                        grandparent.to_path_buf()
                    }
                }
                None => env_path,
            }
        }
        _ => env_path,
    }
}

/// Resolve a profile name to a HERMES_HOME path string. Called early in the
/// CLI entry point, before hermes modules are imported, to set HERMES_HOME.
///
/// When HERMES_HOME is already set, the configured spelling IS the launch root
/// (it may be a junction/symlink alias of the platform default). Keep that
/// spelling so profile re-home does not destroy the launcher's lexical
/// provenance — the subprocess sanitizer needs it to match Hermes-owned
/// PYTHONPATH entries written in the same spelling (#82581 junction
/// follow-up). Physically the paths are identical (junction-transparent);
/// only the spelling is preserved.
///
/// SEAM: upstream reads `os.environ["HERMES_HOME"]` here; the value crosses as
/// the injected `env_home` parameter (None = unset).
///
/// PARITY: `profiles.resolve_profile_env`.
pub fn resolve_profile_env(
    profile_name: &str,
    env_home: Option<&str>,
) -> Result<String, ProfilesError> {
    let canon = canon_valid(profile_name)?;
    let root = profile_root_for_env_home(env_home.unwrap_or(""), &get_default_hermes_root());
    if canon == "default" {
        return Ok(root.to_string_lossy().into_owned());
    }
    let profile_dir = root.join("profiles").join(&canon);
    if !named_profile_is_live(&profile_dir) {
        return Err(missing_profile_error(&canon, Some(&profile_dir)));
    }
    Ok(profile_dir.to_string_lossy().into_owned())
}

// ── .env backfill ───────────────────────────────────────────────────────────

/// Header seeded into a profile's empty .env so it owns a credentials file
/// from day one.
///
/// PARITY: `profiles._PLACEHOLDER_ENV`.
pub(crate) const PLACEHOLDER_ENV: &str = "# Per-profile secrets for this Hermes profile.\n\
# API keys and tokens set here override the shell environment.\n\
# Behavioral settings belong in config.yaml, not here.\n";

/// Marker written by `hermes profile create --no-skills`. When present at a
/// profile root, seed_profile_skills() callers (fresh-create, `hermes update`
/// all-profile sync, the dashboard) skip bundled-skill seeding. Delete the
/// file to opt back in.
///
/// PARITY: `profiles.NO_BUNDLED_SKILLS_MARKER`.
pub const NO_BUNDLED_SKILLS_MARKER: &str = ".no-bundled-skills";

/// Seed the placeholder `.env` header into every named profile lacking one;
/// never overwrites an existing file. It never copies the default's `.env`:
/// secrets are profile-scoped, and a copied bot token makes two adapters fight
/// over one bot.
///
/// PARITY: `profiles.backfill_profile_envs`.
pub fn backfill_profile_envs(quiet: bool) -> Result<Vec<String>, ProfilesError> {
    let mut backfilled: Vec<String> = Vec::new();
    for entry in iter_named_profile_dirs(false)? {
        let env_path = entry.join(".env");
        if env_path.exists() {
            continue;
        }
        let name = entry.file_name().and_then(OsStr::to_str).unwrap_or_default().to_string();
        let seed = fs::write(&env_path, PLACEHOLDER_ENV).and_then(|()| chmod_owner_only(&env_path));
        match seed {
            Ok(()) => backfilled.push(name),
            Err(err) => {
                if !quiet {
                    println!("⚠ Could not seed .env for profile '{name}': {err}");
                }
            }
        }
    }
    Ok(backfilled)
}

fn chmod_owner_only(path: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        Ok(())
    }
}
