//! Hot-serve of the multiplexed served-profile set — whole-module port of
//! `gateway/run_profile_reconcile.py` @ a6d60ed (843 LOC).
//!
//! Upstream reconciles three boot snapshots while the gateway runs: the
//! secondary adapter set, the `served_profiles` record in `gateway_state.json`,
//! and the cron ticker's profile list. Routes, prefixes, handoff watchers and
//! shared ingress already read the live set, so growing/shrinking that record
//! plus rebuilding changed profiles' adapters is enough to serve a profile
//! created after boot. The same watcher tick re-registers shell hooks whose
//! consent changed; hooks never rebuild adapters.
//!
//! LAYERING NOTE: upstream is async and reaches into a live `GatewayRunner`
//! (loop, control socket, session stores, platform adapters). This crate does
//! not own those layers. The decisions and state transitions are real here;
//! every process/lifecycle effect goes through [`ProfileOps`], and the caller
//! supplies the real runner operations. Signatures use the ported
//! `hermes_utils::files::file_cache_version`, so a same-size rewrite with a
//! pinned mtime is still detected. No async runtime dependency is added.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use hermes_utils::files::{file_cache_version, FileVersion};

/// PARITY: `_PROFILE_RESCAN_INTERVAL_SECS`.
pub const PROFILE_RESCAN_INTERVAL_SECS: f64 = 30.0;
/// PARITY: `_OWN_GATEWAY_PROBE_TIMEOUT_SECS`. The caller bounds the probe and
/// passes the outcome through [`OwnGatewayProbe::TimedOut`].
pub const OWN_GATEWAY_PROBE_TIMEOUT_SECS: f64 = 5.0;
/// PARITY: `_PROFILE_SIGNATURE_FILES` (`config.yaml` comes from the config backend).
pub const PROFILE_SIGNATURE_FILES: &[&str] = &[".env"];
/// PARITY: `agent.shell_hooks.ALLOWLIST_FILENAME`.
pub const HOOK_ALLOWLIST_FILENAME: &str = "shell-hooks-allowlist.json";
/// PARITY: `gateway_multiplex_mode.SINGLE_PROFILE_REASON`.
pub const SINGLE_PROFILE_REASON: &str = "only one profile exists (nothing to multiplex)";
/// PARITY: `gateway_multiplex_mode.AUTO_MIGRATION_OPTED_OUT_REASON`.
pub const AUTO_MIGRATION_OPTED_OUT_REASON: &str = "gateway.auto_multiplex_migration is false, so this gateway serves only its own profile; run `hermes gateway migrate --multiplex` to serve every profile";

/// PARITY: `profiles_to_serve()` options used by the reconcile paths.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ProfileSelect {
    pub parked: bool,
    pub run_elsewhere: bool,
}

/// PARITY: the `name -> Path` maps kept in `_served_profile_homes` and
/// `config._runtime_profile_homes`. BTreeMap gives upstream's sorted names.
pub type ProfileHomes = BTreeMap<String, PathBuf>;
/// PARITY: a `(platform, credential/listener)` resource claim.
pub type ClaimKey = (String, String);
/// PARITY: the `claimed` map: resource -> owning profile.
pub type ClaimMap = BTreeMap<ClaimKey, String>;
/// PARITY: the `profile -> {platform -> claims}` shape read off live adapters.
pub type AdapterClaims = BTreeMap<String, BTreeMap<String, Vec<ClaimKey>>>;

/// One element of `profile_serve_signature`: the config backend's version tuple
/// or a `file_cache_version` signature. `Missing` is upstream's `None`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SignaturePart {
    ConfigVersion(Vec<String>),
    File(FileVersion),
    Missing,
}

/// PARITY: `profile_serve_signature` — config layer first, then each signature file.
pub type ProfileSignature = Vec<SignaturePart>;

/// PARITY: `ConfigBackendUnavailable`/`supports_file_tooling` / `config_version_or_none`.
/// The caller owns the real config backend; returning `None` is upstream's
/// "no version", not a fallback to the local file.
pub trait ConfigSignatureSource {
    fn supports_file_tooling(&self) -> bool;
    fn config_version(&self, config_path: &Path) -> Option<Vec<String>>;
}

/// PARITY: the bounded `live_gateway_pid_for_home` probe. `TimedOut` means
/// "unprovable": skip the profile for this cycle without recording a verdict.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OwnGatewayProbe {
    Absent,
    Pid(u32),
    TimedOut,
}

/// PARITY: the three exits from `_start_one_profile_adapters`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AdapterStartError {
    /// `MultiplexConfigError`: acknowledged, withdraw and park.
    Config(String),
    /// `PlatformConfigUnreadable`: signature stays unacknowledged.
    Unreadable(String),
    /// Transient: signature stays unacknowledged, retried next cycle.
    Failed(String),
}

/// PARITY: `watcher_plan` — what one safety-net tick does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WatcherAction {
    SyncHooks,
    ReconcilePrimaryPlatforms,
    ReconcileProfiles,
}

/// PARITY: `_added_profile_blocker` + `recorded_standalone_reason` + the
/// preflight awaits of `_multiplex_for_added_profile`. The caller reads these
/// from disk/config; nothing here caches a verdict across ticks.
#[derive(Debug, Clone, Default)]
pub struct ActivationContext {
    pub multiplex_on: bool,
    pub running: bool,
    pub draining: bool,
    pub recorded_standalone_reason: Option<String>,
    pub launch_home: PathBuf,
    pub default_root: PathBuf,
    pub installed_profile_count: usize,
    pub blocker: Option<String>,
    pub shutdown_after_preflight: bool,
}

/// PARITY: `_multiplex_for_added_profile` branches.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ActivationPlan {
    AlreadyOn,
    NotArmed,
    Blocked { reason: String, publish: bool },
    Activate,
}

/// Platform status entries relevant to `_drop_stale_platform_verdicts`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PlatformVerdicts {
    pub name: String,
    pub live: BTreeSet<String>,
    pub failed: BTreeSet<String>,
}

/// Reconcile bookkeeping owned by this module (upstream's mixin instance attrs).
#[derive(Debug, Default)]
pub struct ReconcileState {
    pub served_profile_homes: Option<ProfileHomes>,
    pub served_profile_signatures: BTreeMap<String, ProfileSignature>,
    pub own_gateway_warned: BTreeSet<String>,
    pub probe_timeout_warned: BTreeSet<String>,
    pub hook_consent_signatures: BTreeMap<PathBuf, ProfileSignature>,
    pub single_profile_blocker_logged: Option<String>,
}

/// PARITY: the dict returned by `reconcile_served_profiles`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReconcileResult {
    pub added: Vec<String>,
    pub removed: Vec<String>,
    pub rescanned: Vec<String>,
    pub parked: Vec<String>,
    pub reason: String,
    pub unreadable: BTreeMap<String, String>,
    pub served_profiles: Vec<String>,
    pub multiplex: Option<bool>,
    pub pending: Option<bool>,
}

impl ReconcileResult {
    pub fn new(reason: &str) -> Self {
        Self {
            reason: reason.to_owned(),
            ..Self::default()
        }
    }
}

/// Owned arguments of one `_apply_profile_diff` call (keeps the seam small).
#[derive(Debug, Clone, Default)]
pub struct ApplyInput {
    pub current: ProfileHomes,
    pub added: Vec<String>,
    pub removed: Vec<String>,
    pub changed: Vec<String>,
    pub live: ProfileHomes,
    pub reason: String,
    pub result: ReconcileResult,
}

/// PARITY: `(result, {profile: platform receipt})`.
#[derive(Debug, Clone)]
pub struct ApplyOutcome {
    pub result: ReconcileResult,
    pub receipts: Vec<String>,
}

/// Errors from the serve/unserve control verbs (upstream `{"error": ...}`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VerbError {
    NotReady,
    NonLaunchNameRequired,
    Unknown(String),
    NotServed(String),
    Parked(String),
    AlreadyServed(String),
    RemovedDuringStartup(String),
}

impl VerbError {
    /// PARITY: the exact upstream error strings.
    pub fn message(&self) -> String {
        match self {
            Self::NotReady => "host multiplexer is not ready".to_owned(),
            Self::NonLaunchNameRequired => "a non-launch profile name is required".to_owned(),
            Self::Unknown(name) => format!("unknown profile '{name}'"),
            Self::NotServed(name) => format!("profile '{name}' is not served"),
            Self::Parked(name) => format!("profile '{name}' is parked (gateway.parked)"),
            Self::AlreadyServed(name) => format!("profile '{name}' is already served"),
            Self::RemovedDuringStartup(name) => {
                format!("profile '{name}' was removed or parked during startup")
            }
        }
    }
}

/// PARITY: `_identity_verb_error` — the store's class name is kept in the answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IdentityError {
    Collision(String),
    Store { class: String, message: String },
}

impl IdentityError {
    pub fn answer(&self) -> String {
        match self {
            Self::Collision(message) => format!("ValueError: {message}"),
            Self::Store { class, message } => format!("{class}: {message}"),
        }
    }
}

/// PARITY: `_identity_verb_error(exc)`.
pub fn identity_verb_error(error: &IdentityError) -> String {
    error.answer()
}

/// PARITY: the serve/unserve verb handler's `follow` bookkeeping.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FollowPlan {
    Start,
    Follow,
    Error(String),
}

/// PARITY: `stat_signature`.
pub fn stat_signature(path: &Path) -> Option<FileVersion> {
    file_cache_version(path, true).ok()
}

/// PARITY: `profile_serve_signature`.
pub fn profile_serve_signature(
    source: &impl ConfigSignatureSource,
    home: &Path,
) -> ProfileSignature {
    let config = home.join("config.yaml");
    let config_part = if source.supports_file_tooling() {
        stat_signature(&config)
            .map(SignaturePart::File)
            .unwrap_or(SignaturePart::Missing)
    } else {
        source
            .config_version(&config)
            .map(SignaturePart::ConfigVersion)
            .unwrap_or(SignaturePart::Missing)
    };
    let mut signature = vec![config_part];
    for name in PROFILE_SIGNATURE_FILES {
        signature.push(
            stat_signature(&home.join(name))
                .map(SignaturePart::File)
                .unwrap_or(SignaturePart::Missing),
        );
    }
    signature
}

/// PARITY: `record_served_profiles_off_loop`'s worker half: only missing
/// signatures are hashed, so `_note_served_profiles` reads no file afterwards.
pub fn prepare_served_signatures(
    homes: &ProfileHomes,
    existing: &BTreeMap<String, ProfileSignature>,
    source: &impl ConfigSignatureSource,
) -> BTreeMap<String, ProfileSignature> {
    let mut signatures = existing.clone();
    for (name, home) in homes {
        if signatures.get(name).is_none_or(ProfileSignature::is_empty) {
            signatures.insert(name.clone(), profile_serve_signature(source, home));
        }
    }
    signatures
}

/// PARITY: `_note_served_profiles` after the off-loop signature refill.
pub fn note_served_profiles(
    state: &mut ReconcileState,
    homes: &ProfileHomes,
    signatures: BTreeMap<String, ProfileSignature>,
) {
    state.served_profile_homes = Some(homes.clone());
    state.served_profile_signatures = signatures;
}

/// PARITY: `served_profile_names` — active first, other names sorted, nothing
/// served when the record is an empty-but-present dict is upstream's `[]`
/// branch only when the active name is absent from a non-empty dict.
pub fn served_profile_names(homes: Option<&ProfileHomes>, active: &str) -> Vec<String> {
    let Some(homes) = homes else {
        // `self._served_profile_homes or {}` — an unrecorded set still names the active profile.
        return vec![active.to_owned()];
    };
    let mut names = Vec::new();
    if homes.is_empty() || homes.contains_key(active) {
        names.push(active.to_owned());
    }
    names.extend(homes.keys().filter(|name| *name != active).cloned());
    names
}

/// PARITY: `_live_resource_claims` — primary claims plus every connected
/// secondary's credential/listener, so a hot-added profile reusing a token is
/// parked instead of starting a second poller.
pub fn live_resource_claims(primary: ClaimMap, adapter_claims: &AdapterClaims) -> ClaimMap {
    let mut claimed = primary;
    for (profile, platforms) in adapter_claims {
        for claims in platforms.values() {
            for claim in claims {
                claimed.insert(claim.clone(), profile.clone());
            }
        }
    }
    claimed
}

/// PARITY: `_drop_stale_platform_verdicts` keeps only `<name>:<platform>`
/// entries for platforms with a live or queued adapter.
pub fn stale_platform_keeps(verdicts: &PlatformVerdicts) -> BTreeSet<String> {
    verdicts
        .live
        .iter()
        .chain(verdicts.failed.iter())
        .map(|platform| format!("{}:{}", verdicts.name, platform))
        .collect()
}

/// PARITY: the `_unserved_secondary_platforms` entries a rescan must drop for
/// this profile, leaving every other profile's notes alone.
pub fn retained_platform_notes(
    notes: &BTreeSet<(String, String)>,
    name: &str,
) -> BTreeSet<(String, String)> {
    notes
        .iter()
        .filter(|(profile, _)| profile != name)
        .cloned()
        .collect()
}

/// PARITY: `watcher_plan` for one `_profile_reconcile_watcher` tick.
pub fn watcher_plan(multiplex_on: bool, added_profile_ready: bool) -> Vec<WatcherAction> {
    let mut plan = vec![
        WatcherAction::SyncHooks,
        WatcherAction::ReconcilePrimaryPlatforms,
    ];
    if multiplex_on || added_profile_ready {
        plan.push(WatcherAction::ReconcileProfiles);
    }
    plan
}

/// PARITY: `_multiplex_for_added_profile` decision tree, including the
/// re-check after the preflight awaits (no activation once shutdown began).
pub fn plan_activation(context: &ActivationContext) -> ActivationPlan {
    if context.multiplex_on {
        return ActivationPlan::AlreadyOn;
    }
    if !context.running
        || context.draining
        || !matches!(
            context.recorded_standalone_reason.as_deref(),
            Some(SINGLE_PROFILE_REASON) | Some(AUTO_MIGRATION_OPTED_OUT_REASON)
        )
        || context.launch_home != context.default_root
        || context.installed_profile_count < 2
    {
        return ActivationPlan::NotArmed;
    }
    if let Some(reason) = &context.blocker {
        return ActivationPlan::Blocked {
            reason: reason.clone(),
            publish: reason == AUTO_MIGRATION_OPTED_OUT_REASON,
        };
    }
    if context.shutdown_after_preflight {
        return ActivationPlan::NotArmed;
    }
    ActivationPlan::Activate
}

/// PARITY: `_mcp_config_reconciler` prime: startup discovery owns the first tick.
pub fn mcp_reconcile_due(primed: &mut BTreeSet<String>, label: &str) -> bool {
    !primed.insert(label.to_owned())
}

/// PARITY: `for_each_served_profile` — once unscoped for a standalone gateway,
/// once per served profile with a caller-bound scope under multiplexing. One
/// home's failure never abandons the others.
pub fn for_each_served_profile<F>(
    multiplex: bool,
    launch_home: &Path,
    profile_homes: &ProfileHomes,
    mut body: F,
) where
    F: FnMut(&str, &Path) -> Result<(), String>,
{
    if !multiplex {
        let _ = body("default", launch_home);
        return;
    }
    for (name, home) in profile_homes {
        if let Err(error) = body(name, home) {
            log::debug!("Housekeeping for profile {name} skipped: {error}");
        }
    }
}

/// PARITY: `serve_profile_verb` / `unserve_profile_verb` plan steps that do
/// not need the runner: readiness, name, installed set and parked verdict.
pub fn plan_unserve(
    name: Option<&str>,
    active: &str,
    homes: Option<&ProfileHomes>,
    multiplex_on: bool,
    running: bool,
) -> Result<ProfileHomes, VerbError> {
    if !multiplex_on || !running || homes.is_none() {
        return Err(VerbError::NotReady);
    }
    let name = name
        .filter(|name| !name.is_empty() && *name != active)
        .ok_or(VerbError::NonLaunchNameRequired)?;
    let mut homes = homes.expect("checked above").clone();
    if homes.remove(name).is_none() {
        return Err(VerbError::NotServed(name.to_owned()));
    }
    Ok(homes)
}

/// PARITY: the serve half's validation; the caller then runs the apply and
/// checks [`VerbError::RemovedDuringStartup`] against its result.
pub fn plan_serve(
    name: Option<&str>,
    active: &str,
    homes: &ProfileHomes,
    installed: &ProfileHomes,
    parked: bool,
    multiplex_on: bool,
    running: bool,
) -> Result<ProfileHomes, VerbError> {
    if !multiplex_on || !running {
        return Err(VerbError::NotReady);
    }
    let name = name
        .filter(|name| !name.is_empty() && *name != active)
        .ok_or(VerbError::NonLaunchNameRequired)?;
    let home = installed
        .get(name)
        .ok_or_else(|| VerbError::Unknown(name.to_owned()))?;
    if name != "default" && parked {
        return Err(VerbError::Parked(name.to_owned()));
    }
    if homes.contains_key(name) {
        return Err(VerbError::AlreadyServed(name.to_owned()));
    }
    let mut homes = homes.clone();
    homes.insert(name.to_owned(), home.clone());
    Ok(homes)
}

/// PARITY: the handler's `follow` field: one answer is kept per name until the
/// client has read it, and a missing in-flight operation is an error.
pub fn plan_follow(
    name: Option<&str>,
    follow: bool,
    in_flight: &BTreeSet<String>,
    serve: bool,
) -> FollowPlan {
    let key = name.unwrap_or("").to_owned();
    if follow {
        if in_flight.contains(&key) {
            FollowPlan::Follow
        } else {
            let verb = if serve { "serve" } else { "unserve" };
            FollowPlan::Error(format!("no {verb} of '{key}' is in flight"))
        }
    } else {
        FollowPlan::Start
    }
}

/// PARITY: `old/new required and must differ` validation of
/// `migrate-profile-identity`.
pub fn validate_identity_change(
    old: Option<&str>,
    new: Option<&str>,
) -> Result<(String, String), String> {
    let old = old.unwrap_or("").trim();
    let new = new.unwrap_or("").trim();
    if old.is_empty() || new.is_empty() || old == new {
        return Err("old/new required and must differ".to_owned());
    }
    Ok((old.to_owned(), new.to_owned()))
}

/// PARITY: `purge-profile-identity` name validation.
pub fn validate_purge_name(name: Option<&str>) -> Result<String, String> {
    let name = name.unwrap_or("").trim();
    if name.is_empty() {
        return Err("name required".to_owned());
    }
    Ok(name.to_owned())
}

/// All runner effects the reconcile needs. Implementations belong to the
/// gateway runner layer and must do the real work; no default (mock) bodies.
pub trait ProfileOps {
    fn multiplex_on(&self) -> bool;
    fn running(&self) -> bool;
    fn draining(&self) -> bool;
    fn primary_profile_name(&self) -> String;
    fn profiles_to_serve(&self, options: ProfileSelect) -> ProfileHomes;
    fn live_gateway_pid(&self, home: &Path) -> OwnGatewayProbe;
    fn parked_profiles(&self) -> BTreeMap<String, String>;
    fn park_profile(&self, name: &str, reason: &str);
    fn unpark_profile(&self, name: &str);
    fn reserve_profile_home(&self, name: &str, home: &Path) -> Result<(), String>;
    fn has_session_authority(&self, home: &Path) -> bool;
    fn serve_profile_runtime(&self, name: &str, home: &Path) -> Result<(), String>;
    fn release_profile_home(&self, home: &Path);
    fn unserve_profile(&self, name: &str, home: &Path) -> bool;
    fn start_adapters(
        &self,
        name: &str,
        home: &Path,
        claimed: &ClaimMap,
    ) -> Result<usize, AdapterStartError>;
    fn primary_claims(&self, active: &str) -> ClaimMap;
    fn adapter_claims(&self) -> AdapterClaims;
    fn unreadable_signatures(&self) -> BTreeMap<String, ProfileSignature>;
    fn note_unreadable(&self, name: &str, signature: &ProfileSignature, error: &str);
    fn clear_unreadable(&self, name: &str);
    fn clear_profile_config(&self, name: &str);
    fn platform_verdicts(&self, name: &str) -> PlatformVerdicts;
    fn unserved_platform_notes(&self) -> BTreeSet<(String, String)>;
    fn drop_stale_platform_verdicts(
        &self,
        name: &str,
        keep: &BTreeSet<String>,
        notes: &BTreeSet<(String, String)>,
    );
    fn record_served_profiles(&self, active: &str, homes: &ProfileHomes);
    fn recover_served_native_rows(&self);
    fn after_profiles_added(&self, added: &[(String, PathBuf)]);
    fn open_receipts(&self, names: &[String]) -> Vec<String>;
    fn close_receipts(
        &self,
        before: &[String],
        unreadable: &BTreeMap<String, String>,
    ) -> Vec<String>;
    fn activation_context(&self) -> ActivationContext;
    fn apply_activation(&self, launch_home: &Path, signature: &ProfileSignature);
    fn publish_standalone_decision(&self, reason: &str);
    fn log_activation_blocker(&self, reason: &str, publish: bool);
}

/// PARITY: `profile_serve_signature`'s sibling in `_resync_changed_hook_consent`:
/// the allowlist plus `config.yaml` are stat-only (no digest) signatures.
pub trait HookSync {
    fn sync_from_config(&self, home: &Path, multiplex: bool) -> Result<(), String>;
}

/// PARITY: `_resync_changed_hook_consent`. A failed sync is left unrecorded so
/// the next tick retries it; a config recovery re-runs it with no allowlist edit.
pub fn resync_changed_hook_consent(
    homes: impl IntoIterator<Item = PathBuf>,
    seen: &BTreeMap<PathBuf, ProfileSignature>,
    multiplex: bool,
    sync: &impl HookSync,
) -> BTreeMap<PathBuf, ProfileSignature> {
    let mut current = BTreeMap::new();
    for home in homes {
        let home = std::fs::canonicalize(&home).unwrap_or(home);
        let signature: ProfileSignature = [HOOK_ALLOWLIST_FILENAME, "config.yaml"]
            .iter()
            .map(|name| {
                stat_signature(&home.join(name))
                    .map(SignaturePart::File)
                    .unwrap_or(SignaturePart::Missing)
            })
            .collect();
        if seen.get(&home) == Some(&signature) {
            current.insert(home, signature);
            continue;
        }
        if let Err(error) = sync.sync_from_config(&home, multiplex) {
            log::warn!(
                "shell-hook re-sync failed for {}; retrying next cycle: {error}",
                home.display()
            );
            continue;
        }
        current.insert(home, signature);
    }
    current
}

/// PARITY: `_multiplex_for_added_profile`. The lock/awaits belong to the
/// caller; this applies the decision, including the single logged blocker and
/// the recorded activation signature, before the ordinary reconcile serves
/// the new profile.
pub fn multiplex_for_added_profile(
    ops: &impl ProfileOps,
    source: &impl ConfigSignatureSource,
    state: &mut ReconcileState,
) -> bool {
    let context = ops.activation_context();
    match plan_activation(&context) {
        ActivationPlan::AlreadyOn => true,
        ActivationPlan::NotArmed => false,
        ActivationPlan::Blocked { reason, publish } => {
            if state.single_profile_blocker_logged.as_deref() != Some(reason.as_str()) {
                ops.log_activation_blocker(&reason, publish);
                state.single_profile_blocker_logged = Some(reason.clone());
            }
            if publish {
                ops.publish_standalone_decision(&reason);
            }
            false
        }
        ActivationPlan::Activate => {
            let signature = profile_serve_signature(source, &context.launch_home);
            // Shutdown may have begun while the preflight signature was hashed.
            if !ops.running() || ops.draining() {
                return false;
            }
            ops.apply_activation(&context.launch_home, &signature);
            let mut signatures = state.served_profile_signatures.clone();
            signatures.insert("default".to_owned(), signature);
            let mut homes = ProfileHomes::new();
            homes.insert("default".to_owned(), context.launch_home);
            note_served_profiles(state, &homes, signatures);
            ops.record_served_profiles("default", &homes);
            true
        }
    }
}

/// PARITY: the probe half of `reconcile_served_profiles`. A timed-out or
/// run-elsewhere candidate is skipped for this cycle; `listed` (captured
/// before this filter) keeps a parked verdict from being silently cleared.
pub fn filter_probe_candidates(
    live: &mut ProfileHomes,
    known: &ProfileHomes,
    active: &str,
    ops: &impl ProfileOps,
    warned: &BTreeSet<String>,
    timeout_warned: &BTreeSet<String>,
) -> (BTreeSet<String>, BTreeSet<String>) {
    let mut blocked = BTreeSet::new();
    let mut timed_out = BTreeSet::new();
    let candidates: Vec<String> = live
        .keys()
        .filter(|name| *name != active && !known.contains_key(*name))
        .cloned()
        .collect();
    for name in candidates {
        let Some(home) = live.get(&name).cloned() else {
            continue;
        };
        match ops.live_gateway_pid(&home) {
            OwnGatewayProbe::TimedOut => {
                timed_out.insert(name.clone());
                if timeout_warned.contains(&name) {
                    log::debug!(
                        "[MULTIPLEX] Own-gateway probe for profile '{name}' timed out; not serving it this cycle"
                    );
                } else {
                    log::warn!(
                        "[MULTIPLEX] Own-gateway probe for profile '{name}' timed out; not serving it this cycle"
                    );
                }
                live.remove(&name);
            }
            OwnGatewayProbe::Pid(_) => {
                blocked.insert(name.clone());
                if !warned.contains(&name) {
                    log::warn!(
                        "[MULTIPLEX] Profile '{name}' still runs its own gateway; stop it before the host can serve this profile"
                    );
                }
                live.remove(&name);
            }
            OwnGatewayProbe::Absent => {}
        }
    }
    (blocked, timed_out)
}

/// PARITY: `_serve_profile_runtime` — reserve, then build the session
/// authority; a failed serve that still owns the home keeps ownership.
pub fn serve_profile_runtime(ops: &impl ProfileOps, name: &str, home: &Path) -> Result<(), String> {
    if let Err(error) = ops.reserve_profile_home(name, home) {
        log::error!("[MULTIPLEX] Profile '{name}' not served: {error}");
        return Err(format!("home owned by another gateway: {error}"));
    }
    if !ops.has_session_authority(home) {
        return Ok(());
    }
    if let Err(error) = ops.serve_profile_runtime(name, home) {
        if ops.has_session_authority(home) {
            log::error!(
                "[MULTIPLEX] Profile '{name}' not served ({error}); a turn outlived its Stop, ownership retained"
            );
            return Err(format!(
                "stopping after a failed serve; ownership retained: {error}"
            ));
        }
        log::error!(
            "[MULTIPLEX] Profile '{name}' not served: its session store is unusable ({:?}): {error}",
            home.display()
        );
        ops.release_profile_home(home);
        return Err(format!("session store unusable: {error}"));
    }
    Ok(())
}

/// PARITY: `reconcile_served_profiles` diff selection, after the probe and
/// parked-filter steps. `changed` compares the live signature against both
/// the acknowledged and the unreadable signature.
pub fn collect_live_signatures(
    live: &ProfileHomes,
    names: &[String],
    source: &impl ConfigSignatureSource,
) -> BTreeMap<String, ProfileSignature> {
    let mut signatures = BTreeMap::new();
    for name in names {
        if let Some(home) = live.get(name) {
            signatures.insert(name.clone(), profile_serve_signature(source, home));
        }
    }
    signatures
}

/// PARITY: the candidate selection in `reconcile_served_profiles`, including
/// "a probe skip is not a deletion" (`listed` is captured before the probe)
/// and "the watcher never re-parks the same profile every cycle".
pub fn plan_profile_changes(
    live: &ProfileHomes,
    known: &ProfileHomes,
    active: &str,
    reason: &str,
    state: &ReconcileState,
    unreadable: &BTreeMap<String, ProfileSignature>,
    parked: &BTreeSet<String>,
    live_signatures: &BTreeMap<String, ProfileSignature>,
) -> (Vec<String>, Vec<String>, Vec<String>, ProfileHomes) {
    let retry_parked = reason == "control-socket";
    let mut added = Vec::new();
    for name in live.keys() {
        if name.as_str() == active || known.contains_key(name) {
            continue;
        }
        if retry_parked || !parked.contains(name) {
            added.push(name.clone());
        }
    }
    let mut removed = Vec::new();
    for name in known.keys() {
        if name.as_str() != active && !live.contains_key(name) {
            removed.push(name.clone());
        }
    }
    let mut changed = Vec::new();
    for (name, signature) in live_signatures {
        if name.as_str() == active || !known.contains_key(name) || added.contains(name) {
            continue;
        }
        if Some(signature) != state.served_profile_signatures.get(name)
            && Some(signature) != unreadable.get(name)
        {
            changed.push(name.clone());
        }
    }
    let mut current = ProfileHomes::new();
    for (name, home) in live {
        if name.as_str() == active || known.contains_key(name) {
            current.insert(name.clone(), home.clone());
        }
    }
    (added, removed, changed, current)
}

/// PARITY: `reconcile_served_profiles` — diff `profiles/` against the served
/// set under one lock (caller-owned). Returns the upstream result dict shape.
pub fn reconcile_served_profiles(
    ops: &impl ProfileOps,
    source: &impl ConfigSignatureSource,
    state: &mut ReconcileState,
    reason: &str,
) -> ReconcileResult {
    let active = ops.primary_profile_name();
    let mut result = ReconcileResult::new(reason);
    if !ops.multiplex_on() && !multiplex_for_added_profile(ops, source, state) {
        result.multiplex = Some(false);
        result.served_profiles = served_profile_names(state.served_profile_homes.as_ref(), &active);
        return result;
    }
    if !ops.running() || state.served_profile_homes.is_none() {
        result.pending = Some(true);
        result.served_profiles = served_profile_names(state.served_profile_homes.as_ref(), &active);
        return result;
    }
    let mut live = ops.profiles_to_serve(ProfileSelect::default());
    let listed: BTreeSet<String> = live.keys().cloned().collect();
    let known = state.served_profile_homes.clone().unwrap_or_default();
    let (blocked, timed_out) = filter_probe_candidates(
        &mut live,
        &known,
        &active,
        ops,
        &state.own_gateway_warned,
        &state.probe_timeout_warned,
    );
    state.own_gateway_warned = blocked;
    state.probe_timeout_warned = timed_out;
    for name in ops.parked_profiles().keys() {
        if !listed.contains(name) {
            ops.unpark_profile(name);
        }
    }
    let parked: BTreeSet<String> = ops.parked_profiles().keys().cloned().collect();
    let candidates: Vec<String> = live
        .keys()
        .filter(|name| name.as_str() != active && known.contains_key(*name))
        .cloned()
        .collect();
    let (added, removed, changed, current) = plan_profile_changes(
        &live,
        &known,
        &active,
        reason,
        state,
        &ops.unreadable_signatures(),
        &parked,
        &collect_live_signatures(&live, &candidates, source),
    );
    apply_profile_diff(
        ops,
        source,
        state,
        ApplyInput {
            current,
            added,
            removed,
            changed,
            live,
            reason: reason.to_owned(),
            result,
        },
    )
    .result
}

/// PARITY: `_apply_profile_diff` — the one apply every named-profile path goes
/// through. New profiles get a reservation first; removed ones are torn down;
/// changed ones re-scan after stale verdicts are dropped.
pub fn apply_profile_diff(
    ops: &impl ProfileOps,
    source: &impl ConfigSignatureSource,
    state: &mut ReconcileState,
    mut input: ApplyInput,
) -> ApplyOutcome {
    let active = ops.primary_profile_name();
    if input.added.is_empty() && input.removed.is_empty() && input.changed.is_empty() {
        input.result.served_profiles =
            served_profile_names(state.served_profile_homes.as_ref(), &active);
        return ApplyOutcome {
            result: input.result,
            receipts: Vec::new(),
        };
    }
    let before = ops.open_receipts(&[input.added.clone(), input.changed.clone()].concat());
    let known = state.served_profile_homes.clone().unwrap_or_default();
    let mut signatures = state.served_profile_signatures.clone();
    for name in &input.removed {
        if let Some(home) = known.get(name) {
            ops.unserve_profile(name, home);
        }
        input.result.removed.push(name.clone());
    }
    let mut transient_failed = BTreeSet::new();
    let mut config_parked = BTreeSet::new();
    for name in input.added.clone() {
        let Some(home) = input.live.get(&name).cloned() else {
            continue;
        };
        if let Err(reason) = serve_profile_runtime(ops, &name, &home) {
            input.added.retain(|item| item != &name);
            ops.park_profile(&name, &reason);
            input.result.parked.push(name.clone());
            continue;
        }
        ops.unpark_profile(&name);
        input.current.insert(name, home);
    }
    let claimed = live_resource_claims(ops.primary_claims(&active), &ops.adapter_claims());
    for name in [input.added.clone(), input.changed.clone()].concat() {
        let Some(home) = input.current.get(&name).cloned() else {
            continue;
        };
        // Only acknowledge the configuration observed before connecting: a
        // setup save during the handshake needs another scan.
        let scan_signature = profile_serve_signature(source, &home);
        if input.changed.contains(&name) {
            let keep = stale_platform_keeps(&ops.platform_verdicts(&name));
            let notes = retained_platform_notes(&ops.unserved_platform_notes(), &name);
            ops.drop_stale_platform_verdicts(&name, &keep, &notes);
        }
        let connected = match ops.start_adapters(&name, &home, &claimed) {
            Ok(count) => count,
            Err(AdapterStartError::Config(error)) => {
                log::error!("[MULTIPLEX] Profile '{name}' not served: {error}");
                input.current.remove(&name);
                ops.unserve_profile(&name, &home);
                ops.park_profile(&name, &error);
                input.result.parked.push(name.clone());
                config_parked.insert(name.clone());
                continue;
            }
            Err(AdapterStartError::Unreadable(error)) => {
                ops.note_unreadable(&name, &scan_signature, &error);
                input.result.unreadable.insert(name.clone(), error);
                continue;
            }
            Err(AdapterStartError::Failed(error)) => {
                log::error!("[MULTIPLEX] Failed to start adapters for profile '{name}': {error}");
                transient_failed.insert(name.clone());
                0
            }
        };
        signatures.insert(name.clone(), scan_signature);
        ops.clear_unreadable(&name);
        if input.added.contains(&name) {
            log::info!(
                "[MULTIPLEX] Now serving profile '{name}' ({connected} adapter(s) connected; {})",
                input.result.reason
            );
            input.result.added.push(name);
        } else {
            log::info!(
                "[MULTIPLEX] Re-scanned profile '{name}' after config/.env change ({connected} adapter(s) connected)"
            );
            input.result.rescanned.push(name);
        }
    }
    input.added.retain(|name| !config_parked.contains(name));
    // A profile deleted while an adapter was connecting must not be recorded
    // back into the served set (its rmtree may already have run).
    let live_now = ops.profiles_to_serve(ProfileSelect::default());
    let deleted_during_connect: Vec<String> = input
        .current
        .keys()
        .filter(|name| name.as_str() != active && !live_now.contains_key(*name))
        .cloned()
        .collect();
    for name in deleted_during_connect {
        if let Some(home) = input.current.remove(&name) {
            ops.unserve_profile(&name, &home);
            input.result.removed.push(name.clone());
            input.added.retain(|item| item != &name);
        }
    }
    state.served_profile_homes = Some(input.current.clone());
    state.served_profile_signatures =
        prepare_served_signatures(&input.current, &signatures, source);
    // A transient failure's refill would look like an acknowledged connect;
    // drop it so the next reconcile retries instead.
    for name in &transient_failed {
        state.served_profile_signatures.remove(name);
        ops.clear_profile_config(name);
    }
    ops.record_served_profiles(&active, &input.current);
    let receipts = ops.close_receipts(&before, &input.result.unreadable);
    if !input.added.is_empty() {
        ops.recover_served_native_rows();
        let added_homes: Vec<(String, PathBuf)> = input
            .added
            .iter()
            .filter_map(|name| {
                input
                    .current
                    .get(name)
                    .map(|home| (name.clone(), home.clone()))
            })
            .collect();
        ops.after_profiles_added(&added_homes);
    }
    input.result.served_profiles =
        served_profile_names(state.served_profile_homes.as_ref(), &active);
    ApplyOutcome {
        result: input.result,
        receipts,
    }
}
