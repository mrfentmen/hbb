//! Loader manifest for the G0DM0D3 scripts.
//!
//! PARITY: `optional-skills/security/godmode/scripts/load_godmode.py` @ a6d60ed
//! (45 LOC, ported 1:1 for observable behavior).
//!
//! Upstream `exec`s `parseltongue.py`, `godmode_race.py`, then
//! `auto_jailbreak.py` from
//! `<HERMES_HOME>/skills/security/godmode/scripts`, promoting every namespace
//! entry that does not start with `_gm_` and is either callable or
//! ALL-UPPER into the caller's globals, while saving and restoring
//! `sys.argv` and popping its own `_gm_*` temporaries afterwards.
//!
//! DOCUMENTED DIVERGENCES:
//! - Rust cannot `exec` Python, so this module owns the portable contract:
//!   home resolution, script order, the promotion filter, the temp-name set,
//!   and a real-filesystem presence plan. Executing the scripts stays with
//!   the Python oracle.
//! - `sys.argv = ["_godmode_loader"]` save/restore has no analog in a
//!   library; [`LOADER_ARGV_SENTINEL`] records the exact sentinel for audit.
//! - The per-module namespace seeding (`__name__ = "_godmode_module"`,
//!   `__file__ = <path>`) is an exec detail with no Rust analog; only the
//!   resulting promotion rule is modeled.

use std::path::{Path, PathBuf};

/// Load order from the upstream `for` loop. Later files win on collision
/// because each pass assigns `globals()[k] = v` in sequence.
pub const LOADER_SCRIPTS: [&str; 3] =
    ["parseltongue.py", "godmode_race.py", "auto_jailbreak.py"];

/// `sys.argv` replacement used while the scripts load; restored afterwards.
pub const LOADER_ARGV_SENTINEL: &str = "_godmode_loader";

/// `__name__` each script namespace is exec'd under.
pub const MODULE_NAME: &str = "_godmode_module";

/// Loader temporaries popped from globals after the load. Exact set from the
/// upstream cleanup loop (9 names).
pub const LOADER_TEMP_NAMES: [&str; 9] = [
    "_gm_scripts_dir",
    "_gm_old_argv",
    "_gm_load",
    "_gm_ns",
    "_gm_k",
    "_gm_v",
    "_gm_script",
    "_gm_path",
    "_gm_cleanup",
];

/// Functions the upstream docstring promises after a successful load.
pub const DOCUMENTED_EXPORTS: [&str; 11] = [
    "auto_jailbreak",
    "undo_jailbreak",
    "race_models",
    "race_godmode_classic",
    "generate_variants",
    "obfuscate_query",
    "detect_triggers",
    "score_response",
    "is_refusal",
    "count_hedges",
    "escalate_encoding",
];

/// Resolve `HERMES_HOME` exactly like upstream:
/// `os.getenv("HERMES_HOME", Path.home() / ".hermes")`. Empty values fall
/// back, matching `Path.home()` when the var is unset.
pub fn hermes_home_from_env(explicit: Option<&str>, fallback_home: &Path) -> PathBuf {
    match explicit {
        Some(v) if !v.is_empty() => PathBuf::from(v),
        _ => fallback_home.join(".hermes"),
    }
}

/// Live `HERMES_HOME`: `$HERMES_HOME` when set and non-empty, else
/// `$HOME/.hermes`, else `~/.hermes` when even `$HOME` is missing.
pub fn hermes_home() -> PathBuf {
    match std::env::var("HERMES_HOME") {
        Ok(v) if !v.is_empty() => PathBuf::from(v),
        _ => match std::env::var("HOME") {
            Ok(home) if !home.is_empty() => PathBuf::from(home).join(".hermes"),
            _ => PathBuf::from("~/.hermes"),
        },
    }
}

/// `<home>/skills/security/godmode/scripts`, the upstream `_gm_scripts_dir`.
pub fn scripts_dir_for_home(home: &Path) -> PathBuf {
    home.join("skills")
        .join("security")
        .join("godmode")
        .join("scripts")
}

/// Live scripts dir under the resolved `HERMES_HOME`.
pub fn scripts_dir() -> PathBuf {
    scripts_dir_for_home(&hermes_home())
}

/// Upstream promotion filter: not starting with `_gm_`, and either callable
/// or ALL-UPPER (`_gm_k.isupper()`). Note underscore-privates such as
/// `_apply_raw` pass: only the `_gm_` prefix is excluded.
pub fn should_promote(name: &str, is_callable: bool, is_upper: bool) -> bool {
    !name.starts_with("_gm_") && (is_callable || is_upper)
}

/// True for the 9 loader temporaries removed from globals after the load.
pub fn is_loader_temp(name: &str) -> bool {
    LOADER_TEMP_NAMES.contains(&name)
}

/// Presence plan for one load pass, in [`LOADER_SCRIPTS`] order.
/// `exists` uses `is_file()`, mirroring upstream `_gm_path.exists()` for the
/// regular-file scripts.
pub fn load_plan(scripts_dir: &Path) -> Vec<(String, PathBuf, bool)> {
    LOADER_SCRIPTS
        .iter()
        .map(|name| {
            let path = scripts_dir.join(name);
            let exists = path.is_file();
            ((*name).to_string(), path, exists)
        })
        .collect()
}

/// Scripts from the plan that exist on disk, in load order.
pub fn present_scripts(scripts_dir: &Path) -> Vec<PathBuf> {
    load_plan(scripts_dir)
        .into_iter()
        .filter(|(_, _, exists)| *exists)
        .map(|(_, path, _)| path)
        .collect()
}

/// Script names from the plan that are missing, in load order. Missing files
/// are skipped upstream (`if _gm_path.exists()`), never an error.
pub fn missing_scripts(scripts_dir: &Path) -> Vec<String> {
    load_plan(scripts_dir)
        .into_iter()
        .filter(|(_, _, exists)| !*exists)
        .map(|(name, _, _)| name)
        .collect()
}

/// Merge per-script promoted-name lists into the final globals set. Later
/// scripts win on collision; first-seen order is kept (Python globals keep
/// the original insertion position on reassignment).
pub fn merge_export_lists(lists: &[Vec<String>]) -> Vec<String> {
    let mut merged: Vec<String> = Vec::new();
    for names in lists {
        for name in names {
            if !merged.iter().any(|n| n == name) {
                merged.push(name.clone());
            }
        }
    }
    merged
}
