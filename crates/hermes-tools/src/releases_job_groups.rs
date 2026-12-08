//! Desktop-bundled-release `jobs` input parser, ported from
//! `scripts/releases/job_groups.py` @ a6d60ed (116 LOC).
//!
//! Chosen Rust module name: `releases_job_groups` (no existing `releases_*`
//! module in `crates/hermes-tools/src/`; mirrors the upstream
//! `scripts.releases.job_groups` dotted path).
//!
//! The workflow admission step parses the raw `jobs` input once and emits one
//! `<group>=true|false` line per group; every job gates on its group output.
//! Channel callers use [`selects_all`] where they refused `TERMUX_ONLY=true`
//! before, and the stable phase result uses [`phase_jobs`] to judge only the
//! selected groups.
//!
//! DOCUMENTED DIVERGENCES:
//! - `dict[str, bool]` becomes [`Selection`] (`BTreeMap<String, bool>`).
//!   A missing key reads as `false` via `get` (mirrors
//!   `selected.get(group)` in upstream `phase_jobs`).
//! - Every upstream `ValueError` becomes a typed [`JobGroupsError`]; the
//!   `Display` text matches the upstream message exactly.
//! - `phase_jobs` keyword arguments become positional `bool` parameters with
//!   the same `false` defaults.
//! - `main()` printing becomes pure [`admission_lines`] plus
//!   [`admission_from_env`]; the library never writes stdout, the caller
//!   prints the lines.
//! - `str.strip()` maps to `str::trim` (both strip Unicode whitespace);
//!   `raw.split(",")` maps to `str::split(',')`.

use std::collections::BTreeMap;
use std::env;

/// Every selectable group, in workflow admission order.
///
/// PARITY: `JOB_GROUPS`.
pub const JOB_GROUPS: [&str; 7] = [
    "darwin-arm64",
    "win32-arm64",
    "win32-x64",
    "win32-bundle",
    "linux-x64",
    "linux-arm64",
    "termux",
];

/// Comma-joined [`JOB_GROUPS`].
///
/// PARITY: `ALL_JOBS`.
pub const ALL_JOBS: &str =
    "darwin-arm64,win32-arm64,win32-x64,win32-bundle,linux-x64,linux-arm64,termux";

/// The workflow jobs each group runs, in the names
/// `desktop-bundled-release.yml` declares.
///
/// PARITY: `GROUP_JOBS`. Linux groups have no entry: their builds stay
/// diagnostic and never gate the phase result.
pub const GROUP_JOBS: [(&str, &[&str]); 5] = [
    ("darwin-arm64", &["build-darwin-arm64"]),
    ("win32-arm64", &["build-win32-arm64"]),
    ("win32-x64", &["build-win32-x64"]),
    ("win32-bundle", &["assemble-win32-bundle"]),
    ("termux", &["termux-deb"]),
];

/// The native smoke each group runs after its build.
///
/// PARITY: `GROUP_SMOKES`. A claim that skipped tests runs none of them.
pub const GROUP_SMOKES: [(&str, &[&str]); 3] = [
    ("darwin-arm64", &["smoke-darwin-arm64"]),
    ("win32-arm64", &["smoke-win32-arm64"]),
    ("win32-x64", &["smoke-win32-x64"]),
];

/// Reported, never gating: the Linux desktop builds and smokes stay
/// diagnostic until proven green.
///
/// PARITY: `DIAGNOSTIC_JOBS`.
pub const DIAGNOSTIC_JOBS: [&str; 4] = [
    "build-linux-x64",
    "build-linux-arm64",
    "smoke-linux-x64",
    "smoke-linux-arm64",
];

/// The per-arch groups whose smoke installs the signed MSIX.
///
/// PARITY: `SIGNED_WINDOWS_GROUPS`.
pub const SIGNED_WINDOWS_GROUPS: [&str; 2] = ["win32-arm64", "win32-x64"];

/// Stable splits the Windows groups across calls. Its bundle call runs both
/// MSIX smokes from the staged handoffs so assembly does not wait for them
/// after each build.
///
/// PARITY: `BUNDLE_WINDOWS_SMOKES`.
pub const BUNDLE_WINDOWS_SMOKES: [&str; 2] = ["smoke-win32-arm64", "smoke-win32-x64"];

/// Upstream `dict[str, bool]`: every group mapped to selected or not.
pub type Selection = BTreeMap<String, bool>;

/// Typed mirror of every `ValueError` in `job_groups.py`.
/// `Display` text matches the upstream message exactly.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum JobGroupsError {
    /// `parse_jobs`: the list names no group at all.
    #[error("jobs must name at least one group: {0}")]
    NoGroups(String),
    /// `parse_jobs`: an entry is empty after trimming.
    #[error("jobs contains an empty group name")]
    EmptyName,
    /// `parse_jobs`: the name is not a known group.
    #[error("unknown job group: {0}")]
    Unknown(String),
    /// `parse_jobs`: the name appears twice.
    #[error("duplicate job group: {0}")]
    Duplicate(String),
    /// `phase_jobs`: the phase is neither `candidate` nor `publish`.
    #[error("Unknown release phase: {0}")]
    UnknownPhase(String),
}

/// The workflow jobs for `group`, or empty when the group runs none
/// (the Linux groups and unknown names).
///
/// PARITY: `GROUP_JOBS` lookup.
pub fn group_jobs(group: &str) -> &'static [&'static str] {
    GROUP_JOBS
        .iter()
        .find(|(name, _)| *name == group)
        .map(|(_, jobs)| *jobs)
        .unwrap_or(&[])
}

/// The native smokes for `group`, or empty when the group runs none.
///
/// PARITY: `GROUP_SMOKES` lookup.
pub fn group_smokes(group: &str) -> &'static [&'static str] {
    GROUP_SMOKES
        .iter()
        .find(|(name, _)| *name == group)
        .map(|(_, smokes)| *smokes)
        .unwrap_or(&[])
}

/// Effective smokes for `phase_jobs`: with `windows_smokes_with_bundle` the
/// MSIX smokes belong to the `win32-bundle` group, not the per-arch groups.
///
/// PARITY: the `smokes` dict rewrite at the top of `phase_jobs`.
pub fn effective_smokes(group: &str, windows_smokes_with_bundle: bool) -> &'static [&'static str] {
    if windows_smokes_with_bundle {
        if group == "win32-bundle" {
            return &BUNDLE_WINDOWS_SMOKES;
        }
        if SIGNED_WINDOWS_GROUPS.contains(&group) {
            return &[];
        }
    }
    group_smokes(group)
}

/// Select job groups from a comma-separated list. `None` is the default.
///
/// PARITY: `parse_jobs`. An unknown name, a duplicate, an empty entry and an
/// explicitly empty list are refused; admission then fails before any build
/// starts.
pub fn parse_jobs(raw: Option<&str>) -> Result<Selection, JobGroupsError> {
    match raw {
        None => {
            let selected: Selection = JOB_GROUPS
                .iter()
                .map(|group| ((*group).to_string(), true))
                .collect();
            Ok(selected)
        }
        Some(text) => {
            let names: Vec<String> =
                text.split(',').map(|name| name.trim().to_string()).collect();
            if names.iter().all(|name| name.is_empty()) {
                return Err(JobGroupsError::NoGroups(ALL_JOBS.to_string()));
            }
            let mut selected: Selection = JOB_GROUPS
                .iter()
                .map(|group| ((*group).to_string(), false))
                .collect();
            for name in &names {
                if name.is_empty() {
                    return Err(JobGroupsError::EmptyName);
                }
                match selected.get_mut(name.as_str()) {
                    None => return Err(JobGroupsError::Unknown(name.clone())),
                    Some(slot) => {
                        if *slot {
                            return Err(JobGroupsError::Duplicate(name.clone()));
                        }
                        *slot = true;
                    }
                }
            }
            Ok(selected)
        }
    }
}

/// True only when the input selects every group.
///
/// PARITY: `selects_all`.
pub fn selects_all(raw: Option<&str>) -> Result<bool, JobGroupsError> {
    Ok(parse_jobs(raw)?.values().all(|selected| *selected))
}

/// Whether `job` is diagnostic (reported, never gating).
///
/// PARITY: `job in DIAGNOSTIC_JOBS`.
pub fn is_diagnostic(job: &str) -> bool {
    DIAGNOSTIC_JOBS.contains(&job)
}

/// The jobs among `names` whose result can block a release.
///
/// PARITY: `gating_jobs`.
pub fn gating_jobs<I, S>(names: I) -> Vec<String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    names
        .into_iter()
        .map(|name| name.as_ref().to_string())
        .filter(|name| !is_diagnostic(name))
        .collect()
}

/// Jobs the stable phase result judges: an unselected group never fails it.
///
/// PARITY: `phase_jobs`. Iterating [`JOB_GROUPS`] order with empty lookups
/// for the Linux groups yields the same list as iterating `GROUP_JOBS`:
/// the Linux entries contribute nothing either way.
pub fn phase_jobs(
    selected: &Selection,
    phase: &str,
    skip_tests: bool,
    skip_signed: bool,
    windows_smokes_with_bundle: bool,
) -> Result<Vec<String>, JobGroupsError> {
    if phase == "publish" {
        // Stable-store is not required: a Store failure never blocks publication.
        return Ok(vec!["validate".to_string(), "stable-publish".to_string()]);
    }
    if phase != "candidate" {
        return Err(JobGroupsError::UnknownPhase(phase.to_string()));
    }
    let mut required = vec!["validate".to_string()];
    for group in JOB_GROUPS {
        if !selected.get(group).copied().unwrap_or(false) {
            continue;
        }
        required.extend(group_jobs(group).iter().map(|job| (*job).to_string()));
        let windows = SIGNED_WINDOWS_GROUPS.contains(&group) || group == "win32-bundle";
        if !skip_tests && !(skip_signed && windows) {
            required.extend(
                effective_smokes(group, windows_smokes_with_bundle)
                    .iter()
                    .map(|smoke| (*smoke).to_string()),
            );
        }
    }
    Ok(required)
}

/// One `<group>=true|false` line per group, plus `all-jobs`, for
/// `$GITHUB_OUTPUT`.
///
/// PARITY: `main()` output lines without the print.
pub fn admission_lines(selected: &Selection) -> Vec<String> {
    let mut lines: Vec<String> = JOB_GROUPS
        .iter()
        .map(|group| {
            let value = if selected.get(*group).copied().unwrap_or(false) {
                "true"
            } else {
                "false"
            };
            format!("{group}={value}")
        })
        .collect();
    let all = JOB_GROUPS
        .iter()
        .all(|group| selected.get(*group).copied().unwrap_or(false));
    lines.push(format!("all-jobs={}", if all { "true" } else { "false" }));
    lines
}

/// Parse the `JOBS` environment variable exactly like `main()` and render
/// the admission lines. Unset means the default (every group).
///
/// PARITY: `parse_jobs(os.environ.get("JOBS"))` plus the `main()` prints.
pub fn admission_from_env() -> Result<Vec<String>, JobGroupsError> {
    let raw = env::var("JOBS").ok();
    Ok(admission_lines(&parse_jobs(raw.as_deref())?))
}
