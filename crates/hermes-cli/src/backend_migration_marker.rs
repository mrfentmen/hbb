//! The marker a backend migration leaves in the home, read by `hermes update`.
//!
//! PARITY: hermes_cli/backend_migration_marker.py @ a6d60ed
//! (`backend_retired_by_migration`).
//! PORT SEAM: the home is passed as `&Path` instead of resolved through the
//! frozen `hermes-constants` lane.

use std::fs;
use std::path::Path;

pub const MANIFEST_NAME: &str = "backend_migration.json";

/// Whether this home's migration manifest says the old backend must stay down.
///
/// Never raises: no manifest is `false`; a manifest that exists but cannot be
/// read, is corrupt, or is incomplete is `true` (a half-finished migration).
pub fn backend_retired_by_migration(home: &Path) -> bool {
    let path = home.join(MANIFEST_NAME);
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return false,
        Err(_) => return path.exists(),
    };
    let manifest =
        match serde_json::from_str::<serde_json::Value>(text.trim_start_matches('\u{feff}')) {
            Ok(value) => value,
            Err(_) => return path.exists(),
        };
    let Some(state) = manifest.as_object().and_then(|map| map.get("state")) else {
        return true;
    };
    let Some(state) = state.as_str() else {
        return true;
    };
    !matches!(state, "restored" | "rolled_back")
}
