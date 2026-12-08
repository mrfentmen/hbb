//! Install identity for gateway monitoring.
//!
//! PARITY: `agent/monitoring/policy.py` @ a6d60ed (whole module, lines 1-43).
//!
//! A stable, resettable pseudonymous id attached to exported health signals so
//! an operator can tell instances apart. Carries no account identity; rotate
//! by clearing `monitoring.install_id` in config.
//!
//! Seam: upstream re-loads config.yaml and persists inside this function
//! (`hermes_cli.config.load_config`/`save_config`); the file I/O belongs to
//! the config layer here, so persistence arrives as a closure that must
//! load-fresh, set `monitoring.install_id` when empty, and save. Fail-open:
//! a failed persist still returns the minted id (upstream logs "install_id
//! persist failed; using ephemeral id" at debug). The in-memory config
//! consistency step (upstream lines 40-43) is the caller's — it owns its
//! config value.

/// Return the stable install id, minting and persisting one when empty.
///
/// PARITY: `ensure_install_id` (upstream lines 20-43). `existing` is the
/// loaded `monitoring.install_id`; a non-blank one returns as-is and never
/// touches the persist closure. `mint` supplies the fresh UUID (uuid4).
/// `persist` receives the minted id and persists it; `Err` fails open.
pub fn ensure_install_id(
    existing: Option<&str>,
    persist: impl FnOnce(&str) -> Result<(), String>,
    mint: impl FnOnce() -> String,
) -> String {
    if let Some(existing) = existing.filter(|id| !id.trim().is_empty()) {
        return existing.to_owned();
    }
    let minted = mint();
    match persist(&minted) {
        Ok(()) => {}
        Err(_) => {
            log::debug!("install_id persist failed; using ephemeral id");
        }
    }
    minted
}
