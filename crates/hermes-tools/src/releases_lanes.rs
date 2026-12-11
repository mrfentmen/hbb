//! The stable release lanes, defined once.
//!
//! PARITY: `scripts/releases/lanes.py` @ `a6d60ed` (307 LOC, ported 1:1).
//!
//! A stable release is a set of lanes. A build lane produces something users
//! get (a package or an image); a test lane is a suite that gates the
//! release. [`select`] starts from the policy base ([`default_lanes`] for
//! stable) and edits it with `only` / `with` / `without`; [`flags`] turns a
//! lane set into one boolean per lane plus the derived names, and every gate
//! judges each job against that same set via [`jobs_to_run`].
//!
//! Lanes are independent switches, but a job runs only when every lane it
//! needs is on (`JOB_LANES`), so a test lane for something that is not built
//! is inert: `upgrade` with `macos-arm64` off runs no macOS upgrade arm.
//!
//! DOCUMENTED DIVERGENCES:
//! - Python sets are `frozenset[str]`; here lane sets are
//!   `BTreeSet<String>` and flag/job maps are `BTreeMap<String, bool>`.
//!   Iteration order is sorted, not insertion order; every comparison in the
//!   tests is order-insensitive, so the observable verdicts are identical.
//! - Python tuples (`NAMES`, `CANDIDATE_CALLS`, `handoffs`) are `&[&str]`
//!   slices / `Vec<String>` here, preserving order.
//! - Python raises `ValueError`; here fallible entry points return
//!   `Err(LanesError)` carrying the same message text. `repr(policy)` renders
//!   with single quotes to match `f"{policy!r}"`.
//! - `from_flags` takes `Option<&BTreeMap<String, bool>>`: `None`, a missing
//!   lane, or an extra key is the `"lanes must be a boolean for every lane"`
//!   error. A non-boolean value is unrepresentable in the Rust type, so that
//!   one upstream case is enforced statically instead of at runtime.
//! - `claim_lanes` takes `&BTreeMap<String, ClaimValue>` because a Rust struct
//!   could not spell the upstream invalid shapes (a string where a list
//!   belongs, an int where a bool belongs). Valid shapes and every error path
//!   match upstream, including the revision-1 `windows` implies
//!   `windows-store` rule.
//! - `parse_list` takes `Option<&[&str]>` for the repeated option values.

use std::collections::{BTreeMap, BTreeSet};

/// One release lane. PARITY: `Lane` dataclass (`name`, `default`, `doc`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Lane {
    /// Lane name, e.g. `"windows"`.
    pub name: &'static str,
    /// Whether the lane is on in [`default_lanes`].
    pub default: bool,
    /// What the lane builds or gates.
    pub doc: &'static str,
}

/// All lanes in upstream order. PARITY: `LANES`.
pub const LANES: &[Lane] = &[
    Lane { name: "docker", default: true, doc: "build and publish the Docker image" },
    Lane {
        name: "windows",
        default: true,
        doc: "signed Windows x64 + arm64 MSIX and the universal bundle (the update channel's package)",
    },
    Lane {
        name: "windows-store",
        default: true,
        doc: "unsigned Microsoft Store bundle, submitted to Partner Center (needs no signing)",
    },
    Lane { name: "macos-arm64", default: true, doc: "macOS Apple Silicon DMG + ZIP" },
    Lane { name: "termux", default: false, doc: "Termux (Android aarch64) APT package" },
    Lane {
        name: "linux",
        default: false,
        doc: "diagnostic Linux x64 + arm64 AppImage builds (non-gating)",
    },
    Lane { name: "ci", default: true, doc: "the full CI pipeline" },
    Lane { name: "nix", default: true, doc: "Nix checks" },
    Lane { name: "docker-tests", default: true, doc: "tests of the Docker image before it is published" },
    Lane { name: "pm-bundle", default: true, doc: "PM bundle acceptance" },
    Lane { name: "windows-live", default: true, doc: "Windows live venv E2E" },
    Lane { name: "install-e2e", default: true, doc: "install and update E2E" },
    Lane {
        name: "bootstrap-version",
        default: true,
        doc: "bootstrap installer release identity check",
    },
    Lane {
        name: "termux-checks",
        default: true,
        doc: "Termux verification (runs only with termux)",
    },
    Lane {
        name: "smoke",
        default: true,
        doc: "native install + chat smoke of each built desktop package",
    },
    Lane {
        name: "upgrade",
        default: true,
        doc: "signed-package upgrade acceptance (OLD to NEW) of each built desktop package",
    },
];

/// Lane names in [`LANES`] order. PARITY: `NAMES`.
pub const NAMES: &[&str] = &[
    "docker",
    "windows",
    "windows-store",
    "macos-arm64",
    "termux",
    "linux",
    "ci",
    "nix",
    "docker-tests",
    "pm-bundle",
    "windows-live",
    "install-e2e",
    "bootstrap-version",
    "termux-checks",
    "smoke",
    "upgrade",
];

/// Derived flag names computed from the lanes. PARITY: `DERIVED`.
pub const DERIVED: &[&str] = &["bundles", "desktop-channel", "windows-build"];

/// Desktop build lanes. PARITY: `DESKTOP`.
pub const DESKTOP: &[&str] = &["windows", "macos-arm64"];
/// Either Windows lane; the per-arch builds and bundle assembly are shared.
/// PARITY: `WINDOWS`.
pub const WINDOWS: &[&str] = &["windows", "windows-store"];
/// Every lane that builds a shippable bundle. PARITY: `BUNDLES`.
pub const BUNDLES: &[&str] = &["windows", "macos-arm64", "windows-store", "termux"];
/// The protected desktop channel moves only for this full set.
/// PARITY: `CHANNEL_DESKTOP`.
pub const CHANNEL_DESKTOP: &[&str] = &["windows", "macos-arm64"];
/// Lanes a commit claim may ever run. PARITY: `COMMIT_ALLOWED`.
pub const COMMIT_ALLOWED: &[&str] = &["windows", "macos-arm64", "termux", "smoke"];
/// Release policies. PARITY: `POLICIES`.
pub const POLICIES: &[&str] = &["stable", "canary", "commit"];
/// Diagnostic lanes run in parallel without entering the manifest.
/// PARITY: `DIAGNOSTIC_LANES`.
pub const DIAGNOSTIC_LANES: &[&str] = &["linux"];
/// Diagnostic candidate calls, excluded from [`CANDIDATE_CALLS`].
/// PARITY: `DIAGNOSTIC_CALLS`.
pub const DIAGNOSTIC_CALLS: &[&str] = &["candidates-linux-x64", "candidates-linux-arm64"];
/// Non-diagnostic `candidates-*` jobs, in [`JOB_LANES`] order.
/// PARITY: `CANDIDATE_CALLS`.
pub const CANDIDATE_CALLS: &[&str] = &[
    "candidates-darwin-arm64",
    "candidates-win32-arm64",
    "candidates-win32-x64",
    "candidates-win32-bundle",
    "candidates-termux",
];

/// Claim metadata revision. PARITY: `LANES_REVISION`.
pub const LANES_REVISION: i64 = 2;

/// Each `stable-release.yml` job and the lanes that must all be on for it to
/// run. PARITY: `JOB_LANES` (order preserved).
pub const JOB_LANES: &[(&str, &[&str])] = &[
    ("ci", &["ci"]),
    ("nix", &["nix"]),
    ("docker", &["docker"]),
    ("publish-docker", &["docker"]),
    ("pm-bundle", &["pm-bundle"]),
    ("termux-checks", &["termux-checks", "termux"]),
    ("windows-live", &["windows-live"]),
    ("install-e2e", &["install-e2e"]),
    ("bootstrap-version", &["bootstrap-version"]),
    ("candidates-darwin-arm64", &["macos-arm64"]),
    ("candidates-win32-arm64", &["windows-build"]),
    ("candidates-win32-x64", &["windows-build"]),
    ("candidates-win32-bundle", &["windows-build"]),
    ("candidates-termux", &["termux"]),
    ("candidates-linux-x64", &["linux"]),
    ("candidates-linux-arm64", &["linux"]),
    ("candidate-manifest", &["bundles"]),
    ("publish-bundles", &["bundles"]),
    ("publish-canary", &["desktop-channel"]),
    ("publish-commit", &["bundles"]),
    ("transitions-darwin-arm64", &["macos-arm64", "upgrade"]),
    ("transitions-win32", &["windows", "upgrade"]),
    ("macos-packaged-arm64", &["macos-arm64", "upgrade"]),
    ("windows-packaged", &["windows", "upgrade"]),
];

/// Publication jobs and the policies that may run them. PARITY: `POLICY_JOBS`.
pub const POLICY_JOBS: &[(&str, &[&str])] = &[
    ("publish-bundles", &["stable"]),
    ("publish-canary", &["canary"]),
    ("publish-commit", &["commit"]),
    ("publish-docker", &["stable", "canary"]),
];

/// Candidate handoff group and manifest target lanes. PARITY: `HANDOFF_LANE`.
pub const HANDOFF_LANE: &[(&str, &str)] = &[
    ("win32-x64", "windows-build"),
    ("win32-arm64", "windows-build"),
    ("windows-universal", "windows-build"),
    ("darwin-arm64", "macos-arm64"),
    ("termux", "termux"),
];

/// Manifest platform/arch targets and the lane that builds each one.
/// PARITY: `TARGET_LANE`.
pub const TARGET_LANE: &[(&str, &str)] = &[
    ("windows/x64", "windows"),
    ("windows/arm64", "windows"),
    ("macos/arm64", "macos-arm64"),
    ("termux/aarch64", "termux"),
];

/// Why a missing lane leaves its channel on the previous release.
/// PARITY: `LEFT_OUT`.
pub const LEFT_OUT: &[(&str, &str)] = &[
    ("docker", "the Docker image keeps its previous stable tag"),
    ("windows", "no signed Windows packages: the Windows update channel stays on its previous release"),
    ("windows-store", "no Microsoft Store submission"),
    ("macos-arm64", "no macOS Apple Silicon package"),
    ("termux", "the Termux APT channel stays on its previous release"),
];

/// Upstream `ValueError` for this module.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LanesError(pub String);

impl LanesError {
    /// Build the error. PARITY: `raise ValueError(message)`.
    pub fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }

    /// The message body.
    pub fn message(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for LanesError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for LanesError {}

/// Claim metadata value. A map of these models the upstream `Mapping` so the
/// invalid shapes (a string where a list belongs, an int where a bool
/// belongs) stay representable and refusals match upstream exactly.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClaimValue {
    /// Boolean metadata entry.
    Bool(bool),
    /// Integer metadata entry (only `lanesRevision` reads one).
    Int(i64),
    /// String metadata entry (never valid; exists to refuse it).
    Str(String),
    /// List metadata entry (only `lanes` reads one).
    List(Vec<ClaimValue>),
    /// Explicit null (never valid; exists to refuse it).
    Null,
}

fn lane_set(names: &[&str]) -> BTreeSet<String> {
    names.iter().map(|name| name.to_string()).collect()
}

/// The lane set a stable claim starts from. PARITY: `DEFAULT`.
pub fn default_lanes() -> BTreeSet<String> {
    LANES.iter().filter(|lane| lane.default).map(|lane| lane.name.to_string()).collect()
}

/// The lane set a canary claim starts from: every lane but `upgrade`.
/// PARITY: `CANARY`.
pub fn canary_lanes() -> BTreeSet<String> {
    NAMES.iter().filter(|name| **name != "upgrade").map(|name| name.to_string()).collect()
}

/// The lanes a commit claim may ever run, as a set. PARITY: `COMMIT_ALLOWED`.
pub fn commit_allowed() -> BTreeSet<String> {
    lane_set(COMMIT_ALLOWED)
}

/// The lanes a commit claim can never run. PARITY: `COMMIT_REFUSED`.
pub fn commit_refused() -> BTreeSet<String> {
    let allowed = commit_allowed();
    NAMES.iter().map(|name| name.to_string()).filter(|name| !allowed.contains(name)).collect()
}

/// The lane set a commit claim starts from. PARITY: `COMMIT`.
pub fn commit_lanes() -> BTreeSet<String> {
    let refused = commit_refused();
    default_lanes().difference(&refused).cloned().collect()
}

/// The lane set a policy starts from. PARITY: `POLICY_BASE`.
pub fn policy_base(policy: &str) -> Result<BTreeSet<String>, LanesError> {
    match policy {
        "stable" => Ok(default_lanes()),
        "canary" => Ok(canary_lanes()),
        "commit" => Ok(commit_lanes()),
        _ => Err(LanesError::new(format!("unknown release policy '{policy}'"))),
    }
}

/// The lanes a policy can never run. PARITY: `POLICY_REFUSED`.
pub fn policy_refused(policy: &str) -> Result<BTreeSet<String>, LanesError> {
    match policy {
        "stable" => Ok(BTreeSet::new()),
        "canary" => Ok(lane_set(&["upgrade"])),
        "commit" => Ok(commit_refused()),
        _ => Err(LanesError::new(format!("unknown release policy '{policy}'"))),
    }
}

/// Look up a lane definition. Returns `None` for unknown names.
pub fn lane(name: &str) -> Option<&'static Lane> {
    LANES.iter().find(|lane| lane.name == name)
}

/// The lanes a job needs, or `None` for a job that never skips.
/// PARITY: `JOB_LANES[job]`.
pub fn job_needs(job: &str) -> Option<&'static [&'static str]> {
    JOB_LANES.iter().find(|(name, _)| *name == job).map(|(_, needs)| *needs)
}

/// The policies allowed to run a publication job, or `None` when the job is
/// shared by every policy. PARITY: `POLICY_JOBS.get(job)`.
pub fn policy_job_policies(job: &str) -> Option<&'static [&'static str]> {
    POLICY_JOBS.iter().find(|(name, _)| *name == job).map(|(_, policies)| *policies)
}

/// The lane that builds a handoff group, or `None` for unknown groups.
/// PARITY: `HANDOFF_LANE[name]`.
pub fn handoff_lane(name: &str) -> Option<&'static str> {
    HANDOFF_LANE.iter().find(|(group, _)| *group == name).map(|(_, lane)| *lane)
}

/// The lane that builds a manifest target, or `None` for unknown targets.
/// PARITY: `TARGET_LANE[target]`.
pub fn target_lane(target: &str) -> Option<&'static str> {
    TARGET_LANE.iter().find(|(name, _)| *name == target).map(|(_, lane)| *lane)
}

/// Why a missing lane leaves its channel behind, or `None` when the lane
/// moves no channel head. PARITY: `LEFT_OUT[lane]`.
pub fn left_out(lane: &str) -> Option<&'static str> {
    LEFT_OUT.iter().find(|(name, _)| *name == lane).map(|(_, reason)| *reason)
}

fn known_names(names: &[String]) -> Result<BTreeSet<String>, LanesError> {
    let valid: BTreeSet<&str> = NAMES.iter().copied().collect();
    let unknown: Vec<&str> =
        names.iter().map(String::as_str).filter(|name| !valid.contains(*name)).collect();
    if !unknown.is_empty() {
        let mut sorted = unknown;
        sorted.sort_unstable();
        sorted.dedup();
        return Err(LanesError::new(format!(
            "unknown lane {}; lanes are {}",
            sorted.join(", "),
            NAMES.join(", ")
        )));
    }
    Ok(names.iter().cloned().collect())
}

fn known_strs<'a>(names: impl IntoIterator<Item = &'a str>) -> Result<BTreeSet<String>, LanesError> {
    known_names(&names.into_iter().map(str::to_string).collect::<Vec<_>>())
}

/// The lane set a claim asks for. `only` replaces the policy's base.
/// PARITY: `select`.
pub fn select(
    only: Option<&[&str]>,
    with: &[&str],
    without: &[&str],
    policy: &str,
) -> Result<BTreeSet<String>, LanesError> {
    if !POLICIES.contains(&policy) {
        return Err(LanesError::new(format!("unknown release policy '{policy}'")));
    }
    let base = match only {
        None => policy_base(policy)?,
        Some(names) => known_strs(names.iter().copied())?,
    };
    let added = known_strs(with.iter().copied())?;
    let removed = known_strs(without.iter().copied())?;
    let clash: Vec<&String> = added.intersection(&removed).collect();
    if !clash.is_empty() {
        let mut names: Vec<&str> = clash.iter().map(|name| name.as_str()).collect();
        names.sort_unstable();
        return Err(LanesError::new(format!("--with and --without both name {}", names.join(", "))));
    }
    let mut lanes: BTreeSet<String> = base.union(&added).cloned().collect();
    for name in &removed {
        lanes.remove(name);
    }
    require_allowed(&lanes, policy)?;
    Ok(lanes)
}

/// Refuse a lane the policy can never run, and a commit claim that builds
/// nothing (its only output is the page of the bundles it built).
/// PARITY: `require_allowed`.
pub fn require_allowed(lanes: &BTreeSet<String>, policy: &str) -> Result<(), LanesError> {
    let refused = policy_refused(policy)?;
    let blocked: Vec<&String> =
        lanes.intersection(&refused).collect();
    if !blocked.is_empty() {
        let mut names: Vec<&str> = blocked.iter().map(|name| name.as_str()).collect();
        names.sort_unstable();
        return Err(LanesError::new(format!(
            "a {policy} claim cannot run {}",
            names.join(", ")
        )));
    }
    if policy == "commit" && !has_bundles(lanes) {
        return Err(LanesError::new("a commit claim must build at least one bundle".to_string()));
    }
    Ok(())
}

/// Flatten repeated comma-separated option values; `None` when the option was
/// not given. PARITY: `parse_list`.
pub fn parse_list(values: Option<&[&str]>) -> Option<Vec<String>> {
    values.map(|values| {
        values
            .iter()
            .flat_map(|value| value.split(','))
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .map(str::to_string)
            .collect()
    })
}

/// The lane set plus the derived names it turns on. PARITY: `effective`.
pub fn effective(lanes: &BTreeSet<String>) -> BTreeSet<String> {
    let mut on = lanes.clone();
    if has_bundles(lanes) {
        on.insert("bundles".to_string());
    }
    if advances_desktop(lanes) {
        on.insert("desktop-channel".to_string());
    }
    if lanes.iter().any(|name| WINDOWS.contains(&name.as_str())) {
        on.insert("windows-build".to_string());
    }
    on
}

/// One flag per lane plus the derived names: what `admit` hands the workflow.
/// PARITY: `flags`.
pub fn flags(lanes: &BTreeSet<String>) -> BTreeMap<String, bool> {
    let on = effective(lanes);
    NAMES
        .iter()
        .chain(DERIVED.iter())
        .map(|name| (name.to_string(), on.contains(*name)))
        .collect()
}

/// The lane set of a [`flags`] mapping; refuses anything but a boolean for
/// every lane. PARITY: `from_flags`.
pub fn from_flags(raw: Option<&BTreeMap<String, bool>>) -> Result<BTreeSet<String>, LanesError> {
    const INVALID: &str = "lanes must be a boolean for every lane";
    let raw = raw.ok_or_else(|| LanesError::new(INVALID.to_string()))?;
    let expected: BTreeSet<String> =
        NAMES.iter().chain(DERIVED.iter()).map(|name| name.to_string()).collect();
    let got: BTreeSet<String> = raw.keys().cloned().collect();
    if got != expected {
        return Err(LanesError::new(INVALID.to_string()));
    }
    Ok(NAMES.iter().filter(|name| raw[**name]).map(|name| name.to_string()).collect())
}

/// Whether each lane-controlled job runs. Every `if` in the workflow reads
/// this. PARITY: `jobs_to_run`.
pub fn jobs_to_run(
    lanes: &BTreeSet<String>,
    policy: &str,
) -> Result<BTreeMap<String, bool>, LanesError> {
    if !POLICIES.contains(&policy) {
        return Err(LanesError::new(format!("unknown release policy '{policy}'")));
    }
    let refused = policy_refused(policy)?;
    let unstripped: BTreeSet<String> = lanes.difference(&refused).cloned().collect();
    let on = effective(&unstripped);
    let mut out = BTreeMap::new();
    for (job, needs) in JOB_LANES {
        let needs_set: BTreeSet<String> = needs.iter().map(|name| name.to_string()).collect();
        let policy_ok = match policy_job_policies(job) {
            Some(policies) => policies.contains(&policy),
            None => true,
        };
        out.insert(job.to_string(), needs_set.is_subset(&on) && policy_ok);
    }
    Ok(out)
}

/// `names` without the candidate handoff groups the lanes did not build.
/// Order follows `names`. PARITY: `handoffs`.
pub fn handoffs(lanes: &BTreeSet<String>, names: &[&str]) -> Vec<String> {
    let on = effective(lanes);
    names
        .iter()
        .filter(|name| handoff_lane(name).is_some_and(|lane| on.contains(lane)))
        .map(|name| name.to_string())
        .collect()
}

/// The manifest platform/arch targets the lanes build. PARITY: `targets`.
pub fn targets(lanes: &BTreeSet<String>) -> BTreeSet<String> {
    TARGET_LANE
        .iter()
        .filter(|(_, lane)| lanes.contains(*lane))
        .map(|(target, _)| target.to_string())
        .collect()
}

/// Whether the lanes build any bundle. PARITY: `has_bundles`.
pub fn has_bundles(lanes: &BTreeSet<String>) -> bool {
    lanes.iter().any(|name| BUNDLES.contains(&name.as_str()))
}

/// A smoke result exists only for a built desktop package.
/// PARITY: `runs_smokes`.
pub fn runs_smokes(lanes: &BTreeSet<String>) -> bool {
    lanes.contains("smoke") && lanes.iter().any(|name| DESKTOP.contains(&name.as_str()))
}

/// Whether publication advances the protected desktop channel.
/// PARITY: `advances_desktop`.
pub fn advances_desktop(lanes: &BTreeSet<String>) -> bool {
    CHANNEL_DESKTOP.iter().all(|name| lanes.contains(*name))
}

/// Whether publication moves a channel head. A release that moves none is
/// finished once public. PARITY: `moves_channels`.
pub fn moves_channels(lanes: &BTreeSet<String>) -> bool {
    lanes.contains("docker") || advances_desktop(lanes)
}

/// The lanes a claim message records. PARITY: `claim_lanes`.
pub fn claim_lanes(metadata: &BTreeMap<String, ClaimValue>) -> Result<BTreeSet<String>, LanesError> {
    const INVALID: &str = "Stable claim metadata is invalid";
    if let Some(lanes_value) = metadata.get("lanes") {
        let ClaimValue::List(items) = lanes_value else {
            return Err(LanesError::new(INVALID.to_string()));
        };
        let mut names = Vec::with_capacity(items.len());
        for item in items {
            let ClaimValue::Str(name) = item else {
                return Err(LanesError::new(INVALID.to_string()));
            };
            names.push(name.clone());
        }
        let sorted_unique: Vec<String> = {
            let mut sorted = names.clone();
            sorted.sort();
            sorted.dedup();
            sorted
        };
        if names != sorted_unique {
            return Err(LanesError::new(INVALID.to_string()));
        }
        let revision = match metadata.get("lanesRevision") {
            None => 1,
            Some(ClaimValue::Int(revision)) => *revision,
            Some(_) => return Err(LanesError::new(INVALID.to_string())),
        };
        if revision != 1 && revision != LANES_REVISION {
            return Err(LanesError::new(INVALID.to_string()));
        }
        let known = known_names(&names).map_err(|_| LanesError::new(INVALID.to_string()))?;
        if !metadata.contains_key("lanesRevision") && known.contains("windows") {
            let mut widened = known;
            widened.insert("windows-store".to_string());
            return Ok(widened);
        }
        return Ok(known);
    }
    let bool_key = |key: &str| match metadata.get(key) {
        Some(ClaimValue::Bool(value)) => Some(*value),
        _ => None,
    };
    let Some(skip_bundles) = bool_key("skipBundles") else {
        return Err(LanesError::new(INVALID.to_string()));
    };
    let Some(skip_tests) = bool_key("skipTests") else {
        return Err(LanesError::new(INVALID.to_string()));
    };
    for key in ["includeMacosIntel", "includeTermux"] {
        if let Some(value) = metadata.get(key) {
            if !matches!(value, ClaimValue::Bool(_)) {
                return Err(LanesError::new(INVALID.to_string()));
            }
        }
    }
    if bool_key("includeMacosIntel").unwrap_or(false) {
        return Err(LanesError::new(
            "Stable claim metadata is invalid: it opts into macOS Intel (includeMacosIntel), \
             which is no longer built"
                .to_string(),
        ));
    }
    let mut lanes = default_lanes();
    if bool_key("includeTermux").unwrap_or(false) {
        lanes.insert("termux".to_string());
    }
    if skip_bundles {
        for name in ["windows", "macos-arm64", "windows-store", "termux", "pm-bundle", "upgrade", "smoke"] {
            lanes.remove(name);
        }
    }
    if skip_tests {
        for name in [
            "ci",
            "nix",
            "docker-tests",
            "pm-bundle",
            "windows-live",
            "install-e2e",
            "bootstrap-version",
            "termux-checks",
            "smoke",
            "upgrade",
        ] {
            lanes.remove(name);
        }
    }
    Ok(lanes)
}

/// `on: a, b; off: c, d` in [`NAMES`] order. PARITY: `describe`.
pub fn describe(lanes: &BTreeSet<String>) -> String {
    let on: Vec<&str> = NAMES.iter().copied().filter(|name| lanes.contains(*name)).collect();
    let off: Vec<&str> = NAMES.iter().copied().filter(|name| !lanes.contains(*name)).collect();
    format!(
        "on: {}; off: {}",
        if on.is_empty() { "none".to_string() } else { on.join(", ") },
        if off.is_empty() { "none".to_string() } else { off.join(", ") },
    )
}
