//! Planned-restart marker: the CLI stamps it so the next boot says the gateway is back online.
//!
//! PARITY: `gateway/restart_notice.py` @ a6d60ed (whole module, 53 LOC).
//!
//! A CLI `stop` + `start` — always on Windows, which has no SIGUSR1 — is
//! otherwise indistinguishable from a plain stop, and the boot pass skips the
//! "Gateway online" home-channel notice. The writer is best-effort: an
//! unwritable home costs the notice, not the restart.
//!
//! TRANSLATION NOTE: upstream resolves the home via
//! `hermes_constants.get_process_hermes_home()` and writes compact JSON via
//! `utils.atomic_json_write(indent=None)`. This crate does not depend on
//! `hermes-utils`, so the sibling temp file + rename write lives here; the
//! process-home resolver is shared with upstream through `hermes-constants`.

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use hermes_constants::get_process_hermes_home;

/// PARITY: `PLANNED_RESTART_MARKER_FILENAME` (upstream line 23).
pub const PLANNED_RESTART_MARKER_FILENAME: &str = ".restart_pending.json";

static TEMP_SEQUENCE: AtomicU64 = AtomicU64::new(0);

/// PARITY: `planned_restart_marker_path` (upstream lines 26-28).
pub fn planned_restart_marker_path() -> PathBuf {
    planned_restart_marker_path_at(&get_process_hermes_home())
}

/// Explicit-home form used by callers that own a profile home, and by tests
/// that mirror upstream's `HERMES_HOME` patch without mutating process env.
pub fn planned_restart_marker_path_at(home: &Path) -> PathBuf {
    home.join(PLANNED_RESTART_MARKER_FILENAME)
}

/// PARITY: `write_planned_restart_marker` (upstream lines 30-53).
///
/// One writer for both restart kinds: the gateway's own in-band shutdown
/// (`via_service` / `detached`) and the CLI, which has no in-band path.
/// Returns `()` like upstream: every write failure is swallowed.
pub fn write_planned_restart_marker(via_service: bool, detached: bool) {
    write_planned_restart_marker_at(&get_process_hermes_home(), via_service, detached);
}

/// Explicit-home form of [`write_planned_restart_marker`].
pub fn write_planned_restart_marker_at(home: &Path, via_service: bool, detached: bool) {
    if write_marker(&planned_restart_marker_path_at(home), via_service, detached).is_err() {
        // Upstream logs `exc_info=True`; the error may carry a home path, so
        // keep the fixed message and drop the diagnostic detail.
        log::debug!("Could not record the planned restart; home channels get no online notice");
    }
}

fn write_marker(path: &Path, via_service: bool, detached: bool) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let requested_at = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs_f64();
    let payload = serde_json::json!({
        "requested_at": requested_at,
        "via_service": via_service,
        "detached": detached,
    });
    let bytes = serde_json::to_vec(&payload).map_err(io::Error::other)?;

    // Same-directory temp file keeps the rename atomic; the counter avoids
    // collisions between concurrent writers in this process.
    let sequence = TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let tmp = path.with_extension(format!("{}-{sequence}.tmp", std::process::id()));
    let mut file = File::options().write(true).create_new(true).open(&tmp)?;
    let result = (|| {
        file.write_all(&bytes)?;
        file.sync_all()
    })();
    drop(file);
    if let Err(error) = result {
        let _ = fs::remove_file(&tmp);
        return Err(error);
    }
    if let Err(error) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(error);
    }
    Ok(())
}
