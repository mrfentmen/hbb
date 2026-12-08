//! Filesystem helpers shared across Hermes CLI subsystems.
//!
//! PARITY: `hermes_cli/fs_utils.py` @ a6d60ed (whole module). The read-only
//! retry is implemented once in `hermes_utils::files::rmtree_readonly`; this
//! is the CLI-facing name and behavior upstream exposes.

use std::path::Path;

/// `shutil.rmtree` that clears read-only bits before deleting.
pub fn rmtree_force(path: &Path) -> std::io::Result<()> {
    hermes_utils::files::rmtree_readonly(path, false)
}
