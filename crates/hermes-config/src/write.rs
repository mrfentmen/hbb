//! Config writes: timestamped backup, atomic replace, confirmation.
//!
//! SPEC §8.3 and tasks 13–16: a write backs the old file up first,
//! replaces it atomically (temp file in the same directory, fsync,
//! rename, fsync the directory), preserves the old file's mode, and
//! refuses a destructive change unless the caller confirms it. A
//! failed write leaves the original file intact: the rename is the
//! single commit point, and nothing before it touches the target.
//!
//! No cargo/rustc in this VM; `cargo fmt`, `cargo clippy`, and
//! `cargo test` have **not** been run here (see ledger).

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use anyhow::{Context, Result};

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Backup path for a config file: `<file>.bak-<unix-seconds>`, with a
/// `-<n>` suffix when that name already exists.
pub fn backup_path(path: &Path) -> PathBuf {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let base = format!(
        "{}.bak-{secs}",
        path.file_name().unwrap_or_default().to_string_lossy()
    );
    let mut candidate = path.with_file_name(base);
    let mut n = 1;
    while candidate.exists() {
        let name = format!(
            "{}.bak-{secs}-{n}",
            path.file_name().unwrap_or_default().to_string_lossy()
        );
        candidate = path.with_file_name(name);
        n += 1;
    }
    candidate
}

/// Copy `path` to a timestamped backup next to it. A missing file has
/// nothing to back up: `Ok(None)`, not an error.
pub fn backup_file(path: &Path) -> Result<Option<PathBuf>> {
    if !path.is_file() {
        return Ok(None);
    }
    let backup = backup_path(path);
    fs::copy(path, &backup)
        .with_context(|| format!("backing up {} to {}", path.display(), backup.display()))?;
    Ok(Some(backup))
}

/// Restore a backup over `path` atomically. The backup file is kept,
/// so a restore can be retried.
pub fn restore_backup(path: &Path, backup: &Path) -> Result<()> {
    let text = fs::read_to_string(backup)
        .with_context(|| format!("reading backup {}", backup.display()))?;
    atomic_write(path, &text)
}

/// Write `contents` to `path` atomically: temp file in the same
/// directory, write, fsync, rename over the target, fsync the
/// directory (unix). The old mode is preserved when the target
/// exists; a new file gets `0o600` (unix) because configs may hold
/// secrets. No temp file is left behind on success or on failure
/// before the rename.
pub fn atomic_write(path: &Path, contents: &str) -> Result<()> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let file_name = path.file_name().unwrap_or_default().to_string_lossy();
    let n = TEMP_COUNTER.fetch_add(1, Ordering::SeqCst);
    let temp = parent.join(format!(".{file_name}.tmp-{}-{n}", std::process::id()));

    let result = (|| -> Result<()> {
        fs::write(&temp, contents)
            .with_context(|| format!("writing temp file {}", temp.display()))?;
        let file = fs::File::open(&temp)
            .with_context(|| format!("reopening temp file {}", temp.display()))?;
        file.sync_all()
            .with_context(|| format!("fsync {}", temp.display()))?;
        drop(file);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = match fs::metadata(path) {
                Ok(meta) => meta.permissions().mode() & 0o777,
                Err(_) => 0o600,
            };
            fs::set_permissions(&temp, fs::Permissions::from_mode(mode))
                .with_context(|| format!("setting mode on {}", temp.display()))?;
        }
        fs::rename(&temp, path)
            .with_context(|| format!("replacing {} with {}", path.display(), temp.display()))?;
        #[cfg(unix)]
        {
            // Fsync the directory so the rename itself is durable.
            if let Ok(dir) = fs::File::open(parent) {
                let _ = dir.sync_all();
            }
        }
        Ok(())
    })();

    // A failed write must not leave a temp file behind; the target is
    // untouched until the rename, so the original stays intact.
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

/// Validate `text` as YAML, refuse an unconfirmed destructive change,
/// back up, then write atomically.
///
/// - Malformed YAML is an error; the original file is untouched and no
///   backup is created.
/// - Overwriting an existing file whose content differs needs
///   `confirmed == true`; otherwise the error names the refusal, never
///   the values involved. A missing file or identical content needs no
///   confirmation.
/// - On write failure the original is intact by construction (see
///   [`atomic_write`]); callers that already hold a backup can restore
///   it with [`restore_backup`].
pub fn save_text(path: &Path, text: &str, confirmed: bool) -> Result<()> {
    crate::yaml::parse_document(text)
        .with_context(|| format!("refusing to write malformed YAML to {}", path.display()))?;
    // Atomic replace renames over the target, which bypasses the
    // target's own read-only mode; refuse explicitly instead, so a
    // read-only config is never silently overwritten.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(meta) = fs::metadata(path) {
            if meta.permissions().mode() & 0o222 == 0 {
                anyhow::bail!("refusing to write read-only file {}", path.display());
            }
        }
    }
    if let Ok(existing) = fs::read_to_string(path) {
        if existing != text && !confirmed {
            anyhow::bail!(
                "refusing destructive config change to {} without confirmation",
                path.display()
            );
        }
    }
    let _backup = backup_file(path)?;
    atomic_write(path, text)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt;

    fn tmp_dir(tag: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("hermes-config-write-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn temp_files(dir: &Path) -> Vec<PathBuf> {
        fs::read_dir(dir)
            .unwrap()
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| {
                p.file_name()
                    .map(|n| n.to_string_lossy().contains(".tmp-"))
                    .unwrap_or(false)
            })
            .collect()
    }

    #[test]
    fn backup_and_rollback_restore_the_original() {
        let dir = tmp_dir("rollback");
        let path = dir.join("config.yaml");
        fs::write(&path, "agent:\n  max_turns: 150\n").unwrap();
        let backup = backup_file(&path)
            .unwrap()
            .expect("backup for existing file");
        assert!(backup.exists());
        atomic_write(&path, "agent:\n  max_turns: 7\n").unwrap();
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "agent:\n  max_turns: 7\n"
        );
        restore_backup(&path, &backup).unwrap();
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "agent:\n  max_turns: 150\n"
        );
        assert!(backup.exists(), "restore keeps the backup");
        assert!(temp_files(&dir).is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn malformed_yaml_leaves_the_original_intact() {
        let dir = tmp_dir("malformed");
        let path = dir.join("config.yaml");
        fs::write(&path, "agent:\n  max_turns: 150\n").unwrap();
        let err = save_text(&path, "model: [unclosed\n", true).unwrap_err();
        assert!(err.to_string().contains("malformed YAML"));
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "agent:\n  max_turns: 150\n"
        );
        assert!(temp_files(&dir).is_empty());
        // No backup was created for a write that never started.
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn unconfirmed_destructive_change_is_refused() {
        let dir = tmp_dir("confirm");
        let path = dir.join("config.yaml");
        fs::write(&path, "agent:\n  max_turns: 150\n").unwrap();
        let err = save_text(&path, "agent:\n  max_turns: 7\n", false).unwrap_err();
        assert!(err.to_string().contains("without confirmation"));
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "agent:\n  max_turns: 150\n"
        );
        // Identical content needs no confirmation; a missing file neither.
        save_text(&path, "agent:\n  max_turns: 150\n", false).unwrap();
        save_text(&dir.join("new.yaml"), "agent:\n  max_turns: 7\n", false).unwrap();
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    #[cfg(unix)]
    fn atomic_write_preserves_mode_and_leaves_no_temp() {
        let dir = tmp_dir("mode");
        let path = dir.join("config.yaml");
        fs::write(&path, "agent:\n  max_turns: 150\n").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).unwrap();
        atomic_write(&path, "agent:\n  max_turns: 7\n").unwrap();
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o640
        );
        assert!(temp_files(&dir).is_empty());
        // A new file gets 0o600: configs may hold secrets.
        let fresh = dir.join("fresh.yaml");
        atomic_write(&fresh, "agent:\n  max_turns: 7\n").unwrap();
        assert_eq!(
            fs::metadata(&fresh).unwrap().permissions().mode() & 0o777,
            0o600
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    #[cfg(unix)]
    fn read_only_file_refuses_the_write() {
        // The guard is a mode check in save_text, not OS enforcement:
        // atomic rename would otherwise bypass a read-only mode, and
        // it holds even for a root test runner.
        let dir = tmp_dir("readonly");
        let path = dir.join("config.yaml");
        fs::write(&path, "agent:\n  max_turns: 150\n").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o444)).unwrap();
        let err = save_text(&path, "agent:\n  max_turns: 7\n", true).unwrap_err();
        assert!(
            err.to_string().contains("read-only"),
            "unexpected error: {err}"
        );
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "agent:\n  max_turns: 150\n"
        );
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn interrupted_write_leaves_the_original_intact() {
        // A stale temp file from a crashed write must not break the
        // next write, and the original is only replaced by a rename.
        let dir = tmp_dir("interrupted");
        let path = dir.join("config.yaml");
        fs::write(&path, "agent:\n  max_turns: 150\n").unwrap();
        fs::write(dir.join(".config.yaml.tmp-999-0"), "half-written").unwrap();
        atomic_write(&path, "agent:\n  max_turns: 7\n").unwrap();
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "agent:\n  max_turns: 7\n"
        );
        // Only the stale temp file remains; this write left none.
        let temps = temp_files(&dir);
        assert_eq!(temps.len(), 1);
        assert!(temps[0].to_string_lossy().contains("999-0"));
        let _ = fs::remove_dir_all(&dir);
    }
}
