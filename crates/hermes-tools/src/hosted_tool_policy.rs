//! Hosted-scope policy: allowlist of tools plus host-feature switch.
//!
//! PARITY: `tools/hosted_tool_policy.py` @ a6d60ed is a shim forwarding to
//! `tools/context.py`; this ports the hosted-scope section of
//! `tools/context.py` (allowlist, feature sets, refusal messages) 1:1.
//!
//! A local install (no scope) is untouched: both decisions answer "allowed"
//! without consulting the sets. Each decision is deny-by-default, so a new
//! tool or feature stays off in a hosted scope until allowlisted here with
//! a reason upstream.
//!
//! SEAMS (documented): upstream reads `terminal_backends.hosted_scope`
//! and `hermes_cli.profiles_run_elsewhere` plus `get_hermes_home()` at call
//! time. Those lanes are not ported yet, so the scope inputs are explicit
//! parameters here: `hosted` (a hosted scope is bound) and
//! `home_runs_elsewhere` (a plugin runs this profile elsewhere), with
//! `run_elsewhere_message` carrying `run_elsewhere_for_home(...).message()`.
//! Callers (`calls.rs` `Hooks::hosted_refusal`) inject them; no behavior
//! changes, only the lookup moves to the caller.

use std::error::Error;
use std::fmt;

/// Tools whose every effect goes through the agent's sandbox.
/// Upstream literal order kept; sorted form is [`HOSTED_TOOLS_SUMMARY`].
pub const HOSTED_TOOL_ALLOWLIST: [&str; 7] = [
    "terminal",
    "process_manage",
    "execute_code",
    "read_file",
    "write_file",
    "patch",
    "search_files",
];

/// Sorted `", ".join(sorted(HOSTED_TOOL_ALLOWLIST))` used by every refusal.
pub const HOSTED_TOOLS_SUMMARY: &str =
    "execute_code, patch, process_manage, read_file, search_files, terminal, write_file";

/// Agent features outside tool dispatch that read or write this host's
/// profile state, or run here. Upstream order kept.
pub const HOST_FEATURES: [&str; 21] = [
    "context_files",
    "subdirectory_hints",
    "context_references",
    "workspace_snapshot",
    "backend_probe",
    "builtin_memory",
    "session_recall",
    "background_review",
    "trajectory_export",
    "file_mutation_bookkeeping",
    "checkpoints",
    "media_processing",
    "skills",
    "skill_inline_shell",
    "cron_scripts",
    "shell_hooks",
    "tool_host_artifacts",
    "mcp_stdio",
    "media_delivery",
    "transcription",
    "delegation",
];

/// Host features that start a process from the profile's own files.
pub const RUNS_PROFILE_COMMANDS: [&str; 4] = [
    "skill_inline_shell",
    "cron_scripts",
    "shell_hooks",
    "mcp_stdio",
];

/// A hosted scope asked for something that would run or read on this host,
/// or a profile a plugin runs elsewhere asked to start one of its own
/// commands here. Mirrors `tools/context.py::HostedToolRefused`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostedToolRefused(pub String);

impl fmt::Display for HostedToolRefused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl Error for HostedToolRefused {}

/// Unknown host feature name. Mirrors `KeyError("unknown host feature ...")`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnknownHostFeature(pub String);

impl fmt::Display for UnknownHostFeature {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl Error for UnknownHostFeature {}

/// Both failure modes of [`require_host_feature`]: unknown feature name
/// (upstream `KeyError`) or a live refusal (upstream `HostedToolRefused`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostPolicyError {
    Unknown(UnknownHostFeature),
    Refused(HostedToolRefused),
}

impl fmt::Display for HostPolicyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            HostPolicyError::Unknown(e) => e.fmt(f),
            HostPolicyError::Refused(e) => e.fmt(f),
        }
    }
}

impl Error for HostPolicyError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            HostPolicyError::Unknown(e) => Some(e),
            HostPolicyError::Refused(e) => Some(e),
        }
    }
}

impl From<UnknownHostFeature> for HostPolicyError {
    fn from(e: UnknownHostFeature) -> Self {
        HostPolicyError::Unknown(e)
    }
}

impl From<HostedToolRefused> for HostPolicyError {
    fn from(e: HostedToolRefused) -> Self {
        HostPolicyError::Refused(e)
    }
}

/// Refusal text for `what` blocked because `why`.
pub fn hosted_message(what: &str, why: &str) -> String {
    format!(
        "{what} is not available to a hosted agent: {why}. A hosted agent's tools are \
         {HOSTED_TOOLS_SUMMARY}, all run in its own sandbox."
    )
}

/// Why a hosted scope may not run `tool_name`, or `None`.
/// Always `None` when `hosted` is false, where the allowlist is not consulted.
pub fn hosted_tool_refusal(tool_name: &str, hosted: bool) -> Option<String> {
    if !hosted || HOSTED_TOOL_ALLOWLIST.contains(&tool_name) {
        return None;
    }
    Some(hosted_message(
        tool_name,
        "only tools that act solely through the agent's sandbox are enabled",
    ))
}

fn unknown_feature(feature: &str) -> UnknownHostFeature {
    UnknownHostFeature(format!("unknown host feature '{feature}'"))
}

/// Whether `feature` (one of [`HOST_FEATURES`]) may use this host's state
/// now: never inside a hosted scope; outside one always, except a feature in
/// [`RUNS_PROFILE_COMMANDS`] is off while `home_runs_elsewhere` holds.
/// Unknown names are `Err`, mirroring upstream `KeyError`.
pub fn host_feature_enabled(
    feature: &str,
    hosted: bool,
    home_runs_elsewhere: bool,
) -> Result<bool, UnknownHostFeature> {
    if !HOST_FEATURES.contains(&feature) {
        return Err(unknown_feature(feature));
    }
    Ok(!hosted && !(RUNS_PROFILE_COMMANDS.contains(&feature) && home_runs_elsewhere))
}

/// [`host_feature_enabled`] as a message for `what`: the refusal in a hosted
/// scope, the run-elsewhere message for a profile a plugin runs elsewhere,
/// else `None`. Unknown features are `Err`, mirroring upstream `KeyError`.
pub fn host_feature_refusal(
    feature: &str,
    what: &str,
    hosted: bool,
    home_runs_elsewhere: bool,
    run_elsewhere_message: Option<&str>,
) -> Result<Option<String>, UnknownHostFeature> {
    if host_feature_enabled(feature, hosted, home_runs_elsewhere)? {
        return Ok(None);
    }
    if !hosted {
        if let Some(message) = run_elsewhere_message {
            return Ok(Some(message.to_string()));
        }
    }
    Ok(Some(hosted_message(
        what,
        &format!("it uses this host's {}", feature.replace('_', " ")),
    )))
}

/// Raise [`HostedToolRefused`] when `feature` is off; no-op otherwise.
/// Unknown features are `Err(Unknown)`, mirroring upstream `KeyError`.
pub fn require_host_feature(
    feature: &str,
    what: &str,
    hosted: bool,
    home_runs_elsewhere: bool,
    run_elsewhere_message: Option<&str>,
) -> Result<(), HostPolicyError> {
    if let Some(refusal) = host_feature_refusal(
        feature,
        what,
        hosted,
        home_runs_elsewhere,
        run_elsewhere_message,
    )? {
        return Err(HostPolicyError::Refused(HostedToolRefused(refusal)));
    }
    Ok(())
}
