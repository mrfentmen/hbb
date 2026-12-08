//! Docker boot-time config migration orchestration, ported from
//! `scripts/docker_config_migrate.py` @ a6d60ed (117 LOC).
//!
//! The script runs on container boot: skip when
//! `HERMES_SKIP_CONFIG_MIGRATION` is truthy, leave malformed YAML alone with
//! a warning, refuse configs below the auto-migration floor, otherwise back
//! up `config.yaml`/`.env`, run the migration, and roll the backups back
//! when the migration fails or the version does not advance.
//!
//! DOCUMENTED DIVERGENCES:
//! - YAML parsing, version stamping, and the migration steps themselves live
//!   with the config owner (`hermes_cli.config`, `config_version_stamp`,
//!   `config_migrations`); this module takes the already-read stamp/latest
//!   pair, so `_coerce_config_version` is the reader's job. Negative inputs
//!   are clamped to 0 here, and a non-positive latest reads as 1, matching
//!   the reader's `or 1` fallback.
//! - `backup_config`/`list_config_backups` live with the config owner too:
//!   [`backup_plan`] takes them as caller-supplied seams (newest-first order
//!   required, mirroring `list_config_backups`). [`restore_backups`] is real
//!   filesystem I/O in this crate (`std::fs::copy`, which copies content but
//!   not the full `shutil.copy2` metadata).
//! - `support_floor_message` takes the already-rendered home display string;
//!   upstream reads it from `hermes_constants.display_hermes_home()`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Backup reason used for both files, mirroring the script.
pub const BACKUP_REASON: &str = "pre-docker-migrate";

/// Auto-migration support floor, mirroring
/// `hermes_cli.config_migrations.SUPPORT_FLOOR_VERSION`.
pub const SUPPORT_FLOOR_VERSION: i64 = 12;

/// Env var that skips the boot migration entirely.
pub const SKIP_ENV_VAR: &str = "HERMES_SKIP_CONFIG_MIGRATION";

/// Truthy strings, mirroring `utils/env.py::TRUTHY_STRINGS`.
pub const TRUTHY_STRINGS: &[&str] = &["1", "true", "yes", "on"];

/// Mirror of `utils/env.py::env_var_enabled` for a raw env value.
pub fn env_value_enabled(raw: Option<&str>) -> bool {
    match raw {
        None => false,
        Some(value) => TRUTHY_STRINGS.contains(&value.trim().to_lowercase().as_str()),
    }
}

/// Human-facing explanation shown when a config is below the floor.
/// `home_display` is `display_hermes_home()` from the caller.
pub fn support_floor_message(home_display: &str) -> String {
    format!(
        "This config predates version {SUPPORT_FLOOR_VERSION} (~2 years old) \
        and can no longer be auto-migrated. Back up {home_display}/config.yaml \
        and run `hermes setup` to regenerate, or manually set _config_version: \
        {SUPPORT_FLOOR_VERSION} after reviewing the changelog."
    )
}

/// `[config-migrate]` line printed when the skip env var is set (stdout).
pub fn skip_message() -> String {
    format!("[config-migrate] {SKIP_ENV_VAR} is set; skipping config migration")
}

/// `[config-migrate] WARNING:` line for a below-floor config (stderr).
pub fn below_floor_warning(home_display: &str) -> String {
    format!(
        "[config-migrate] WARNING: {}",
        support_floor_message(home_display)
    )
}

/// `[config-migrate] WARNING:` line for an unparseable config (stderr).
pub fn untouched_warning(detail: &str) -> String {
    format!("[config-migrate] WARNING: {detail}; leaving config.yaml untouched")
}

/// `[config-migrate] ... Migrating config schema a -> b; backups: ...` (stdout).
pub fn migrating_message(current: i64, latest: i64, backup_text: &str) -> String {
    format!("[config-migrate] Migrating config schema {current} -> {latest}; backups: {backup_text}")
}

/// Comma-joined backup paths, or `"none"` when empty.
pub fn backup_list_text(backups: &[PathBuf]) -> String {
    if backups.is_empty() {
        return "none".to_string();
    }
    backups
        .iter()
        .map(|path| path.display().to_string())
        .collect::<Vec<_>>()
        .join(", ")
}

/// `[config-migrate] Migration failed; restored ...` (stdout, only when
/// at least one file was restored).
pub fn migration_failed_note(restored: &[PathBuf]) -> Option<String> {
    if restored.is_empty() {
        return None;
    }
    Some(format!(
        "[config-migrate] Migration failed; restored {}",
        backup_list_text(restored)
    ))
}

/// `[config-migrate] WARNING: migration stopped at vN; kept a -> b` (stderr).
pub fn stopped_at_message(failed: i64, current: i64, post: i64) -> String {
    format!("[config-migrate] WARNING: migration stopped at v{failed}; kept {current} -> {post}")
}

/// `migration did not advance config version to ...` error text.
pub fn did_not_advance_message(latest: i64, post: i64, restored_text: &str) -> String {
    format!(
        "migration did not advance config version to {latest} \
        (still {post}); restored: {restored_text}"
    )
}

/// `[config-migrate] ERROR: ...` wrapper from the `__main__` handler (stderr).
pub fn error_line(detail: &str) -> String {
    format!("[config-migrate] ERROR: {detail}")
}

/// Clamp raw stamp/latest inputs the way the readers guarantee them:
/// negative versions read as 0, a non-positive latest reads as 1.
pub fn normalize_versions(stamp: Option<i64>, latest: i64) -> (Option<i64>, i64) {
    let stamp = stamp.map(|version| version.max(0));
    let latest = if latest <= 0 { 1 } else { latest };
    (stamp, latest)
}

/// Pre-migration routing after the version stamp is read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreMigration {
    /// `current_ver >= latest_ver`: nothing to do.
    UpToDate { current: i64, latest: i64 },
    /// Explicit stamp below the floor: warn and leave files untouched.
    /// (An unversioned file — `stamp: None` — never takes this branch.)
    BelowFloor { current: i64, latest: i64 },
    /// Back up and run the migration.
    Migrate { current: i64, latest: i64 },
}

/// Decide the pre-migration branch. Callers must have already returned
/// early on the skip env var and on stamp-read errors.
pub fn classify_pre_migration(stamp: Option<i64>, latest: i64) -> PreMigration {
    let (stamp, latest) = normalize_versions(stamp, latest);
    let current = stamp.unwrap_or(0);
    if current >= latest {
        return PreMigration::UpToDate { current, latest };
    }
    if stamp.is_some() && current < SUPPORT_FLOOR_VERSION {
        return PreMigration::BelowFloor { current, latest };
    }
    PreMigration::Migrate { current, latest }
}

/// Post-migration routing after `migrate_config` returns.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PostMigration {
    /// Version advanced (or a partial stop was reported): done.
    Done { post: i64, latest: i64 },
    /// `results["failed_step"]` set: warn, keep partial progress, exit 0.
    StoppedAtStep { failed: i64, current: i64, post: i64 },
    /// No failure reported but the version did not advance: restore and err.
    NotAdvanced { post: i64, latest: i64 },
}

/// Decide the post-migration branch. `failed_step` is
/// `results.get("failed_step")`; `post` is `check_config_version()[0]`.
pub fn classify_post_migration(
    failed_step: Option<i64>,
    current: i64,
    post: i64,
    latest: i64,
) -> PostMigration {
    if let Some(failed) = failed_step {
        return PostMigration::StoppedAtStep {
            failed,
            current,
            post,
        };
    }
    if post < latest {
        return PostMigration::NotAdvanced { post, latest };
    }
    PostMigration::Done { post, latest }
}

/// Snapshot each file into `backups/config/`; an identical existing snapshot
/// is reused. Mirrors `_backup_existing`: `backup_one` is `backup_config`
/// with [`BACKUP_REASON`], `list_existing` is `list_config_backups` with the
/// same reason in newest-first order.
pub fn backup_plan(
    paths: &[&Path],
    backup_one: &dyn Fn(&Path) -> Option<PathBuf>,
    list_existing: &dyn Fn(&Path) -> Vec<PathBuf>,
) -> BTreeMap<PathBuf, PathBuf> {
    let mut backups = BTreeMap::new();
    for path in paths {
        let dest = backup_one(path).or_else(|| list_existing(path).into_iter().next());
        if let Some(dest) = dest {
            backups.insert((*path).to_path_buf(), dest);
        }
    }
    backups
}

/// Copy every backup over its original, skipping missing backup files.
/// Mirrors `_restore_backups`; stops at the first copy error like the
/// script's unguarded `shutil.copy2` does.
pub fn restore_backups(backups: &BTreeMap<PathBuf, PathBuf>) -> std::io::Result<Vec<PathBuf>> {
    let mut restored = Vec::new();
    for (original, backup) in backups {
        if !backup.is_file() {
            continue;
        }
        std::fs::copy(backup, original)?;
        restored.push(original.clone());
    }
    Ok(restored)
}

/// Error raised when the version did not advance: mirrors the script's
/// `RuntimeError("migration did not advance ...")`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DidNotAdvance {
    pub latest: i64,
    pub post: i64,
    pub restored_text: String,
}

impl DidNotAdvance {
    pub fn new(latest: i64, post: i64, restored: &[PathBuf]) -> Self {
        Self {
            latest,
            post,
            restored_text: backup_list_text(restored),
        }
    }
}

impl std::fmt::Display for DidNotAdvance {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&did_not_advance_message(
            self.latest,
            self.post,
            &self.restored_text,
        ))
    }
}

impl std::error::Error for DidNotAdvance {}
