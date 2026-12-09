//! Secondary-profile adapter recovery — port of `gateway/run_adapters_recovery.py`
//! (pinned upstream `a6d60ed`, 758 LOC) plus the two predicates it inlines from
//! `gateway/restart.py` (`is_global_startup_conflict`, `is_foreign_startup_conflict`).
//!
//! Upstream is a `GatewayRunner` mixin: its methods build adapters, sleep on asyncio, publish
//! runtime status and mutate runner-owned maps. Those seams do not exist in this crate yet, so
//! this module owns the **decisions and state transitions**: paused waves, claim ownership,
//! token-contention strike budgets, suspend-aware backoff and the holiday/queued-slot rules.
//! The owning runner performs I/O and status publication from the returned outcomes.
//!
//! Divergences (RULES §2), all local to this module:
//! - Claims are opaque Python tuples; here a claim is an owned string the caller fingerprints.
//! - Task/Future identity is an explicit `u64` owner id; the caller releases holds when a task ends.
//! - `time.monotonic()` and `time.time()` are passed in so the suspend/backoff math is testable
//!   without patching a module global.
//! - Logger calls belong to the runner; this module returns the status writes it would log.

use std::collections::{HashMap, HashSet};

use serde_json::{Map, Number, Value};

/// `_ONE_PER_WAVE_PLATFORMS`: one WhatsApp adapter per connect wave, in profile order. A secondary
/// WhatsApp allocates its bridge port by probing bound ports; a sibling's unbound configured port
/// would otherwise read as free and be recorded for this profile too.
pub const ONE_PER_WAVE_PLATFORMS: &[&str] = &["whatsapp"];
/// `_MAX_PLUGIN_LOAD_REARMS`: a permanently broken plugin stops being re-imported after three.
pub const MAX_PLUGIN_LOAD_REARMS: usize = 3;
/// `_TOKEN_CONTENTION_RECONNECT_DELAYS` (seconds).
pub const TOKEN_CONTENTION_RECONNECT_DELAYS: [f64; 3] = [120.0, 300.0, 600.0];
/// `_TOKEN_CONTENTION_EPISODE_SECS`: a fatal this long after the previous one starts a new episode.
pub const TOKEN_CONTENTION_EPISODE_SECS: f64 = 1800.0;
/// `_RECONNECT_SUSPEND_GAP_SECS`: an idle wait overrun above this is a suspended host.
pub const RECONNECT_SUSPEND_GAP_SECS: f64 = 60.0;

/// PARITY: `_adapter_unavailable_message` (upstream lines 37-43).
pub fn adapter_unavailable_message(platform: &str, retrying: bool) -> String {
    let message = format!(
        "No adapter available for enabled {platform}; check the plugin, dependencies, and credentials."
    );
    if retrying {
        format!("{message} Retrying in the background.")
    } else {
        message
    }
}

/// PARITY: `discount_suspended_wait` (upstream lines 60-77). Only entries queued before the planned
/// wait elapsed are shifted; a platform that failed after wake keeps its own clock.
pub fn discount_suspended_wait(
    entries: &mut [Map<String, Value>],
    waited_from: f64,
    planned: f64,
    now: f64,
) {
    let overrun = now - waited_from - planned;
    if overrun <= RECONNECT_SUSPEND_GAP_SECS {
        return;
    }
    let boundary = waited_from + planned;
    for info in entries.iter_mut() {
        if let Some(queued_at) = info.get("queued_at").and_then(Value::as_f64) {
            if queued_at <= boundary {
                if let Some(shifted) = Number::from_f64(queued_at + overrun) {
                    info.insert("queued_at".into(), Value::Number(shifted));
                }
            }
        }
    }
}

/// PARITY: `is_token_contention` (upstream lines 79-82): matched by code, never by message text.
pub fn is_token_contention(error_code: Option<&str>) -> bool {
    error_code
        .unwrap_or("")
        .trim()
        .to_lowercase()
        .ends_with("_polling_conflict")
}

/// PARITY: `gateway/restart.py::is_global_startup_conflict`.
pub fn is_global_startup_conflict(error_code: Option<&str>) -> bool {
    let code = error_code.unwrap_or("").trim().to_lowercase();
    !code.is_empty() && (code == "lock_conflict" || code.ends_with("_lock"))
}

/// PARITY: `gateway/restart.py::is_foreign_startup_conflict`: a lock held on this home is exempt.
pub fn is_foreign_startup_conflict(error_code: Option<&str>, own_home_code: Option<&str>) -> bool {
    is_global_startup_conflict(error_code) && error_code != own_home_code
}

/// One prepared secondary-profile adapter awaiting a concurrent connect wave.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StagedAdapter {
    pub profile_name: String,
    pub platform: String,
    pub adapter_id: u64,
    pub claims: (Option<String>, Option<String>),
}

impl StagedAdapter {
    /// PARITY: `_StagedProfileAdapter.non_none_claims`.
    pub fn non_none_claims(&self) -> Vec<&str> {
        [self.claims.0.as_deref(), self.claims.1.as_deref()]
            .into_iter()
            .flatten()
            .collect()
    }

    /// PARITY: `_StagedProfileAdapter.wave_keys`: a wave-only key defers a sibling to a later wave
    /// instead of refusing it.
    pub fn wave_keys(&self) -> Vec<String> {
        let mut keys: Vec<String> = self
            .non_none_claims()
            .into_iter()
            .map(str::to_owned)
            .collect();
        if ONE_PER_WAVE_PLATFORMS.contains(&self.platform.as_str()) {
            keys.push(format!("wave:{}", self.platform));
        }
        keys
    }
}

/// Mutable staging, deferral, claim tracking and rollback for one secondary connect sweep.
#[derive(Debug, Clone, Default)]
pub struct SecondaryConnectBatch {
    pub staged: Vec<StagedAdapter>,
    pub deferred: Vec<StagedAdapter>,
    pub staged_owners: HashSet<u64>,
    pub pending_claims: HashSet<String>,
}

impl SecondaryConnectBatch {
    pub fn checkpoint(&self) -> (usize, usize) {
        (self.staged.len(), self.deferred.len())
    }

    pub fn has_work(&self) -> bool {
        !self.staged.is_empty() || !self.deferred.is_empty()
    }

    /// PARITY: `has_pending_conflict`.
    pub fn has_pending_conflict(&self, claims: &[String]) -> bool {
        claims.iter().any(|c| self.pending_claims.contains(c))
    }

    /// PARITY: `stage`: claims stay pending until their wave is taken, so a sibling sees them.
    pub fn stage(&mut self, item: StagedAdapter) {
        self.staged_owners.insert(item.adapter_id);
        self.pending_claims.extend(item.wave_keys());
        self.staged.push(item);
    }

    /// PARITY: `defer`: a provisional conflict keeps the claims reserved for the next wave.
    pub fn defer(&mut self, item: StagedAdapter) {
        self.pending_claims.extend(item.wave_keys());
        self.deferred.push(item);
    }

    pub fn staged_platforms(&self) -> Vec<String> {
        self.staged.iter().map(|i| i.platform.clone()).collect()
    }

    /// PARITY: `take_wave` / `take_deferred`.
    pub fn take_wave(&mut self) -> Vec<StagedAdapter> {
        self.staged_owners.clear();
        std::mem::take(&mut self.staged)
    }

    pub fn take_deferred(&mut self) -> Vec<StagedAdapter> {
        self.staged_owners.clear();
        self.pending_claims.clear();
        std::mem::take(&mut self.deferred)
    }

    /// PARITY: `rollback`: release only the items staged past the checkpoint and rebuild the claim
    /// set from what remains, so a cancelled sweep cannot leak a provisional hold.
    pub fn rollback<F: FnMut(&StagedAdapter)>(
        &mut self,
        mut release_claim: F,
        checkpoint: (usize, usize),
    ) {
        let (staged_start, deferred_start) = checkpoint;
        for item in self.staged[staged_start..].iter().cloned() {
            release_claim(&item);
            self.staged_owners.remove(&item.adapter_id);
        }
        self.staged.truncate(staged_start);
        self.deferred.truncate(deferred_start);
        self.pending_claims.clear();
        for item in self.staged.iter().chain(self.deferred.iter()) {
            self.pending_claims.extend(item.wave_keys());
        }
    }
}

/// The runtime status write a recovery decision publishes. `needs_attention: None` leaves the
/// current flag alone, matching upstream's omitted keyword.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusWrite {
    pub platform_state: &'static str,
    pub error_code: Option<String>,
    pub error_message: String,
    pub needs_attention: Option<bool>,
}

/// PARITY: `_mark_adapter_unavailable` (upstream lines 201-209).
pub fn mark_adapter_unavailable(
    platform: &str,
    retrying: bool,
    needs_attention: Option<bool>,
) -> StatusWrite {
    StatusWrite {
        platform_state: if retrying { "retrying" } else { "fatal" },
        error_code: Some("adapter_unavailable".into()),
        error_message: adapter_unavailable_message(platform, retrying),
        needs_attention,
    }
}

/// PARITY: `_stand_down_unbuilt_secondary` (upstream lines 211-217).
pub fn stand_down_unbuilt_secondary(reason: &str) -> StatusWrite {
    StatusWrite {
        platform_state: "disabled",
        error_code: None,
        error_message: reason.to_owned(),
        needs_attention: Some(false),
    }
}

/// The result of one `_token_contention_reconnect_delay` check.
#[derive(Debug, Clone, PartialEq)]
pub struct TokenContentionDecision {
    pub delay: f64,
    pub retrying: bool,
    pub park: bool,
    pub park_message: String,
}

impl Default for TokenContentionDecision {
    fn default() -> Self {
        Self {
            delay: 0.0,
            retrying: false,
            park: false,
            park_message: String::new(),
        }
    }
}

/// PARITY: `_token_contention_strikes` episode tracking (upstream lines 170-199). `now` stands in
/// for `time.monotonic()`; counter state is owned here so it can be reviewed without a runner.
#[derive(Debug, Clone, Default)]
pub struct TokenContentionState {
    strikes: HashMap<String, (usize, f64)>,
}

impl TokenContentionState {
    pub fn reconnect_delay(
        &mut self,
        status_key: &str,
        platform: &str,
        retryable: bool,
        error_code: Option<&str>,
        _error_message: Option<&str>,
        now: f64,
    ) -> TokenContentionDecision {
        if !retryable || !is_token_contention(error_code) {
            return TokenContentionDecision::default();
        }
        let (count, last) = self.strikes.get(status_key).copied().unwrap_or((0, now));
        let count = if now - last > TOKEN_CONTENTION_EPISODE_SECS {
            1
        } else {
            count + 1
        };
        self.strikes.insert(status_key.to_owned(), (count, now));
        if count <= TOKEN_CONTENTION_RECONNECT_DELAYS.len() {
            return TokenContentionDecision {
                delay: TOKEN_CONTENTION_RECONNECT_DELAYS[count - 1],
                retrying: true,
                ..Default::default()
            };
        }
        self.strikes.remove(status_key);
        let park_message = format!(
            "{platform} bot token is in use elsewhere: another process (another machine or a leftover gateway) \
             kept polling it through {} reconnects. Stop that poller, then run 'hermes gateway restart'.",
            TOKEN_CONTENTION_RECONNECT_DELAYS.len()
        );
        TokenContentionDecision {
            park: true,
            park_message,
            ..Default::default()
        }
    }
}

/// PARITY: `_rearm_failed_plugin_load` cap (upstream lines 219-227): increment only on a successful
/// re-arm, and never past the cap.
pub fn plugin_load_rearm_allowed(load_rearms: usize) -> bool {
    load_rearms < MAX_PLUGIN_LOAD_REARMS
}

pub fn next_load_rearms(load_rearms: usize, rearm_succeeded: bool) -> usize {
    if rearm_succeeded && plugin_load_rearm_allowed(load_rearms) {
        load_rearms + 1
    } else {
        load_rearms
    }
}

/// A held claim: the profile/platform key is the hold, the owner id decides who may release it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClaimHold {
    pub owner_id: u64,
    pub claims: Vec<String>,
}

/// A teardown hold that outlived the profile's unserve.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TeardownHold {
    pub owner_id: u64,
    pub profile_name: String,
    pub platform: String,
    pub claims: Vec<String>,
}

/// PARITY: the runner's `_secondary_held_claims` / `_teardown_held_claims` maps and their readers
/// (upstream lines 266-323).
#[derive(Debug, Clone, Default)]
pub struct ClaimLedger {
    pub holds: HashMap<(String, String), ClaimHold>,
    pub teardown_holds: HashMap<u64, TeardownHold>,
}

impl ClaimLedger {
    pub fn hold(&mut self, profile_name: &str, platform: &str, owner_id: u64, claims: Vec<String>) {
        self.holds.insert(
            (profile_name.to_owned(), platform.to_owned()),
            ClaimHold { owner_id, claims },
        );
    }

    /// PARITY: `_release_secondary_claims`: only the owner may drop a hold; a newer owner keeps it.
    pub fn release(&mut self, profile_name: &str, platform: &str, owner_id: u64) {
        let key = (profile_name.to_owned(), platform.to_owned());
        if self.holds.get(&key).is_some_and(|h| h.owner_id == owner_id) {
            self.holds.remove(&key);
        }
        if self
            .teardown_holds
            .get(&owner_id)
            .is_some_and(|h| h.owner_id == owner_id)
        {
            self.teardown_holds.remove(&owner_id);
        }
    }

    pub fn hold_teardown(
        &mut self,
        owner_id: u64,
        profile_name: &str,
        platform: &str,
        claims: Vec<String>,
    ) {
        self.teardown_holds.insert(
            owner_id,
            TeardownHold {
                owner_id,
                profile_name: profile_name.to_owned(),
                platform: platform.to_owned(),
                claims,
            },
        );
    }

    /// PARITY: `_held_claim_owners(exclude)` (upstream lines 295-302).
    pub fn held_claim_owners(&self, exclude: Option<(&str, &str)>) -> HashMap<String, String> {
        let mut owners = HashMap::new();
        for ((profile, platform), hold) in &self.holds {
            if exclude == Some((profile.as_str(), platform.as_str())) {
                continue;
            }
            for claim in &hold.claims {
                owners.insert(claim.clone(), profile.clone());
            }
        }
        for hold in self.teardown_holds.values() {
            if exclude == Some((hold.profile_name.as_str(), hold.platform.as_str())) {
                continue;
            }
            for claim in &hold.claims {
                owners.insert(claim.clone(), hold.profile_name.clone());
            }
        }
        owners
    }

    /// PARITY: `_current_claim_owners(exclude)` (upstream lines 304-309): held claims first, live
    /// adapter claims win on collision.
    pub fn current_claim_owners(
        &self,
        exclude: Option<(&str, &str)>,
        live: &HashMap<String, String>,
    ) -> HashMap<String, String> {
        let mut owners = self.held_claim_owners(exclude);
        for (claim, profile) in live {
            owners.insert(claim.clone(), profile.clone());
        }
        owners
    }

    /// PARITY: `_external_claim_owners` (upstream lines 311-323): owns claim filtering for a staged
    /// candidate, ignoring its own teardown hold and provisional holds of the current wave.
    pub fn external_claim_owners(
        &self,
        profile_name: &str,
        platform: &str,
        staged_owners: &HashSet<u64>,
        running: bool,
        live: &HashMap<String, String>,
    ) -> HashMap<String, String> {
        let mine = self
            .teardown_holds
            .values()
            .any(|h| h.profile_name == profile_name && h.platform == platform);
        let exclude = mine.then_some((profile_name, platform));
        let mut owners = if running {
            self.current_claim_owners(exclude, live)
        } else {
            self.held_claim_owners(exclude)
        };
        if staged_owners.is_empty() {
            return owners;
        }
        let provisional: HashSet<&str> = self
            .holds
            .iter()
            .filter(|((profile, key_platform), hold)| {
                staged_owners.contains(&hold.owner_id)
                    && !(mine && profile == profile_name && key_platform == platform)
            })
            .flat_map(|(_, hold)| hold.claims.iter().map(String::as_str))
            .collect();
        if !provisional.is_empty() {
            owners.retain(|claim, _| !provisional.contains(claim.as_str()));
        }
        owners
    }
}

/// PARITY: `_stage_or_defer_adapter` outcome (upstream lines 325-353).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StageDecision {
    /// A live or held owner already owns the bot: parked fatal.
    Refused,
    /// A provisional wave conflict: retry on a later wave, never refuse.
    Deferred,
    Staged,
}

/// PARITY: `_stage_or_defer_adapter` (upstream lines 325-353). Returns the decision; the caller
/// publishes `duplicate_credential` status for `Refused` and configures the adapter for `Staged`.
pub fn stage_or_defer_adapter(
    candidate: &StagedAdapter,
    claimed: &HashMap<String, String>,
    ledger: &mut ClaimLedger,
    batch: &mut SecondaryConnectBatch,
    running: bool,
    live: &HashMap<String, String>,
) -> StageDecision {
    let non_none = candidate.non_none_claims();
    let mut external = ledger.external_claim_owners(
        &candidate.profile_name,
        &candidate.platform,
        &batch.staged_owners,
        running,
        live,
    );
    for (claim, owner) in claimed {
        external
            .entry(claim.clone())
            .or_insert_with(|| owner.clone());
    }
    if non_none.iter().any(|c| external.contains_key(*c)) {
        return StageDecision::Refused;
    }
    if batch.has_pending_conflict(&candidate.wave_keys()) {
        batch.defer(candidate.clone());
        return StageDecision::Deferred;
    }
    let claims: Vec<String> = candidate
        .non_none_claims()
        .into_iter()
        .map(str::to_owned)
        .collect();
    ledger.hold(
        &candidate.profile_name,
        &candidate.platform,
        candidate.adapter_id,
        claims,
    );
    batch.stage(candidate.clone());
    StageDecision::Staged
}

/// PARITY: `_secondary_reconnect_attempt` triage (upstream lines 487-553).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttemptOutcome {
    /// `(None, None)`: a config change is needed; give up for good.
    GiveUp,
    /// `(None, False)`: no adapter yet, but a later plugin import may heal it.
    Healable,
    /// An adapter was built; the caller connects it and reports success.
    Ready,
}

impl AttemptOutcome {
    pub fn as_tuple(self, connect_success: Option<bool>) -> (bool, Option<bool>) {
        match self {
            Self::GiveUp => (false, None),
            Self::Healable => (false, Some(false)),
            Self::Ready => (true, connect_success),
        }
    }
}

/// PARITY: the config/credential/heal/ownership gates of `_secondary_reconnect_attempt`.
pub fn secondary_attempt_outcome(
    enabled: bool,
    has_credential: bool,
    adapter_created: bool,
    may_heal: bool,
    claims_refused: bool,
) -> AttemptOutcome {
    if !enabled || !has_credential || claims_refused || (!adapter_created && !may_heal) {
        AttemptOutcome::GiveUp
    } else if !adapter_created {
        AttemptOutcome::Healable
    } else {
        AttemptOutcome::Ready
    }
}

/// PARITY: `_end_secondary_reconnect` (upstream lines 555-569).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EndDecision {
    pub final_stop: bool,
    pub disown: bool,
}

pub fn end_secondary_reconnect(
    adapter_present: bool,
    success: Option<bool>,
    has_fatal: bool,
    fatal_retryable: bool,
    predecessor_is_none: bool,
) -> EndDecision {
    let final_stop = if !adapter_present {
        success.is_none()
    } else if success == Some(true) {
        true
    } else {
        has_fatal && !fatal_retryable
    };
    EndDecision {
        final_stop,
        disown: final_stop && predecessor_is_none,
    }
}

/// PARITY: the reconnect slot release in `_run_secondary_profile_reconnect::finally` (lines 657-666):
/// a newer task's slot is never popped by the task it superseded.
pub fn should_release_slot(slot_owner: Option<u64>, current_task: u64) -> bool {
    slot_owner.is_none_or(|owner| owner == current_task)
}

/// PARITY: `_schedule_secondary_profile_startup_reconnect` gates (upstream lines 668-687).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartupReconnect {
    Skip,
    ParkFatal,
    Bridge,
}

pub fn startup_reconnect_gate(retryable: bool, foreign_conflict: bool) -> StartupReconnect {
    if !retryable {
        StartupReconnect::Skip
    } else if foreign_conflict {
        StartupReconnect::ParkFatal
    } else {
        StartupReconnect::Bridge
    }
}

/// PARITY: `_schedule_secondary_profile_reconnect` early return (upstream lines 732-743).
pub fn schedule_reconnect_allowed(
    running: bool,
    retryable: bool,
    retiring: bool,
    already_queued: bool,
) -> bool {
    running && retryable && !retiring && !already_queued
}

/// PARITY: the installed-slot guard in `_run_secondary_profile_reconnect` (lines 592-599): a
/// cancelled or superseded task must never publish its adapter into the profile's map.
pub fn may_install_adapter(
    running: bool,
    platform_already_installed: bool,
    task_cancelling: bool,
    slot_owner: Option<u64>,
    current_task: u64,
) -> bool {
    running
        && !platform_already_installed
        && !task_cancelling
        && slot_owner.is_none_or(|owner| owner == current_task)
}
