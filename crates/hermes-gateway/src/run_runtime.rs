//! Session-runtime lifecycle of the ordinary gateway bootstrap.
//!
//! PARITY: `gateway/run_runtime.py` @ a6d60ed (834 LOC). The module owns the
//! per-profile reservation set, the runtime descriptor, parked profiles,
//! serving tickets, the Stop/retire order and the bound native-recovery scan.
//!
//! Upstream is async and bound to a live `GatewayRunner`, `SessionAuthorities`,
//! `process_ownership`, adapters and storage handles. Those objects belong to
//! layers this crate does not own, so this module ports the *decisions*: which
//! homes are reserved, how the descriptor changes at each lifecycle edge,
//! which workers/turns a Stop signals, what recovery is eligible, and the text
//! of every refusal. Callers keep the locks, threads, HTTP API and writes;
//! nothing here pretends they happened.
//!
//! Divergences (RULES §2), all local to this module:
//! - `Path.resolve()` is mirrored as lexical normalization. Symlink resolution
//!   is the caller's trust boundary; these values are reserved homes already
//!   owned by this process.
//! - The descriptor's `instance_id` is supplied by the caller (upstream uses
//!   `uuid4().hex`); no new dependency is added for one identifier.
//! - Async joins/timeouts, file locks and adapter calls stay with the owning
//!   runner; only their ordering, counts and bounds are computed here.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Component, Path, PathBuf};

/// PARITY: `TURN_SETTLE_SECONDS` (line 320).
pub const TURN_SETTLE_SECONDS: f64 = 45.0;
/// PARITY: `STOP_TAIL_RESERVE_SECONDS` (line 323).
pub const STOP_TAIL_RESERVE_SECONDS: f64 = 10.0;
/// PARITY: `INBOUND_STOP_SECONDS` (line 736).
pub const INBOUND_STOP_SECONDS: f64 = 10.0;
/// PARITY: `gateway.drain_control.RESTART_WAIT_REASON`.
pub const RESTART_WAIT_REASON: &str = "restart_wait";
/// PARITY: `park_profile` truncates a reason to 500 characters (line 143).
pub const PARK_REASON_MAX_CHARS: usize = 500;
/// PARITY: `initialize_gateway_runtime` sets `runtime_protocol: 1` (line 197).
pub const RUNTIME_PROTOCOL: u8 = 1;
/// PARITY: `publish_gateway_runtime_ready` capabilities (lines 712-713).
pub const READY_CAPABILITIES: &[&str] = &[
    "session-authority-v1",
    "durable-admission-v1",
    "event-replay-v1",
];
/// PARITY: `release_profile_home` (line 295).
pub const AUTHORITY_RETAINED: &str = "Profile authority must retire before ownership is released";

/// PARITY: `reserved_profile_homes` (lines 25-36): launch first, then every
/// distinct reserved secondary, in the order the boot set recorded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileHome {
    pub name: String,
    pub home: PathBuf,
}

/// PARITY: the runner config fields this module reads.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RuntimeConfig {
    pub multiplex_profiles: bool,
    pub primary_profile_name: Option<String>,
    /// `None` is upstream's `_runtime_profile_homes` attribute being absent:
    /// the boot set is frozen and cannot be grown or shrunk by hot-serve.
    pub reserved_homes: Option<Vec<ProfileHome>>,
}

/// Lexical `Path.resolve()` on an already canonical, process-owned home.
fn canonical(home: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in home.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    if out.as_os_str().is_empty() {
        PathBuf::from(".")
    } else {
        out
    }
}

/// PARITY: `reserved_profile_homes` (lines 25-36).
pub fn reserved_profile_homes(launch: &Path, config: &RuntimeConfig) -> Vec<ProfileHome> {
    let launch = canonical(launch);
    let mut homes = vec![ProfileHome {
        name: config
            .primary_profile_name
            .clone()
            .unwrap_or_else(|| "default".to_owned()),
        home: launch.clone(),
    }];
    if !config.multiplex_profiles {
        return homes;
    }
    let reserved = config.reserved_homes.clone().unwrap_or_default();
    for entry in reserved {
        let home = canonical(&entry.home);
        if home == launch || homes.iter().any(|known| known.home == home) {
            continue;
        }
        homes.push(ProfileHome {
            name: entry.name,
            home,
        });
    }
    homes
}

/// PARITY: `initialize_gateway_runtime`'s descriptor (lines 196-218).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuntimeDescriptor {
    pub instance_id: String,
    pub runtime_protocol: u8,
    pub state: String,
    pub capabilities: Vec<String>,
    pub served_profiles: Vec<ServedProfile>,
    pub parked_profiles: BTreeMap<String, String>,
    pub authority_epoch: Option<u64>,
    pub drain_reason: Option<String>,
}

/// PARITY: one row of `registry.served_profiles()`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServedProfile {
    pub profile_id: String,
    pub home: String,
}

/// PARITY: `TicketStore(instance_id, registry.profile_ids())` (line 217).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TicketStore {
    pub instance_id: String,
    pub profile_ids: BTreeSet<String>,
    pub revoked: bool,
}

impl TicketStore {
    pub fn new(instance_id: &str) -> Self {
        Self {
            instance_id: instance_id.to_owned(),
            profile_ids: BTreeSet::new(),
            revoked: false,
        }
    }

    /// PARITY: `store.revoke()` in `settle_gateway_runtime` (line 831).
    pub fn revoke(&mut self) {
        self.revoked = true;
    }
}

pub fn new_descriptor(instance_id: &str) -> RuntimeDescriptor {
    RuntimeDescriptor {
        instance_id: instance_id.to_owned(),
        runtime_protocol: RUNTIME_PROTOCOL,
        state: "starting".to_owned(),
        capabilities: Vec::new(),
        served_profiles: Vec::new(),
        parked_profiles: BTreeMap::new(),
        authority_epoch: None,
        drain_reason: None,
    }
}

/// PARITY: `park_profile` (lines 138-145): a park reason is bounded so a
/// client never receives an arbitrary-length store error as a status value.
pub fn park_profile(descriptor: &mut RuntimeDescriptor, name: &str, reason: &str) {
    let reason: String = reason.chars().take(PARK_REASON_MAX_CHARS).collect();
    descriptor.parked_profiles.insert(name.to_owned(), reason);
}

/// PARITY: `unpark_profile` (lines 147-150). Returns whether a row was removed.
pub fn unpark_profile(descriptor: &mut RuntimeDescriptor, name: &str) -> bool {
    descriptor.parked_profiles.remove(name).is_some()
}

/// PARITY: `profile_parked` (lines 153-157).
pub fn profile_parked(descriptor: &RuntimeDescriptor, name: &str) -> bool {
    !name.is_empty() && descriptor.parked_profiles.contains_key(name)
}

/// PARITY: `_publish_served_set` (lines 244-247).
pub fn publish_served_set(
    descriptor: &mut RuntimeDescriptor,
    tickets: &mut TicketStore,
    served: Vec<ServedProfile>,
) {
    tickets.profile_ids = served
        .iter()
        .map(|entry| entry.profile_id.clone())
        .collect();
    descriptor.served_profiles = served;
}

/// PARITY: `_store_open_failure` (lines 113-125). The cache's recorded error
/// is the real cause; reopening here could migrate a store the cache backed off.
pub fn store_open_failure(home: &Path, last_errors: &[String]) -> String {
    let path = home.join("state.db");
    match last_errors.iter().find(|error| !error.is_empty()) {
        Some(error) => format!("{} did not open: {}", path.display(), error),
        None => format!(
            "{} is unavailable (its last open failed; retry pending)",
            path.display()
        ),
    }
}

/// PARITY: `publish_gateway_runtime_ready` (lines 708-715). The caller still
/// starts ready hosted services once the verdict is accepted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadinessRefusal {
    ApiTaskDone,
    NotRunning,
    Draining,
}

pub fn mark_ready(
    descriptor: &mut RuntimeDescriptor,
    api_task_done: bool,
    running: bool,
    draining: bool,
) -> Result<(), ReadinessRefusal> {
    if api_task_done {
        return Err(ReadinessRefusal::ApiTaskDone);
    }
    if !running {
        return Err(ReadinessRefusal::NotRunning);
    }
    if draining {
        return Err(ReadinessRefusal::Draining);
    }
    descriptor.state = "ready".to_owned();
    descriptor.capabilities = READY_CAPABILITIES
        .iter()
        .map(|item| (*item).to_owned())
        .collect();
    Ok(())
}

/// PARITY: `drain_gateway_runtime` descriptor edits (lines 758-765).
pub fn mark_draining(descriptor: &mut RuntimeDescriptor) {
    descriptor.state = "draining".to_owned();
    descriptor.capabilities.clear();
    if descriptor.drain_reason.as_deref() == Some(RESTART_WAIT_REASON) {
        descriptor.drain_reason = None;
    }
}

/// PARITY: `settle_gateway_runtime` wait (lines 798-799). The settle never
/// spends `STOP_TAIL_RESERVE_SECONDS` of the stop's leash.
pub fn settle_wait_seconds(budget: Option<f64>) -> f64 {
    match budget {
        None => TURN_SETTLE_SECONDS,
        Some(budget) => TURN_SETTLE_SECONDS.min((budget - STOP_TAIL_RESERVE_SECONDS).max(0.0)),
    }
}

/// PARITY: `reserve_profile_home` (lines 250-264). `None` means there is no
/// mutable reservation set to grow (upstream: `_runtime_profile_homes is None`).
pub fn reserve_profile_home(
    reserved: Option<&[ProfileHome]>,
    name: &str,
    home: &Path,
) -> Option<Vec<ProfileHome>> {
    let current = reserved?;
    let home = canonical(home);
    if current.iter().any(|entry| canonical(&entry.home) == home) {
        return Some(current.to_vec());
    }
    let mut next = current.to_vec();
    next.push(ProfileHome {
        name: name.to_owned(),
        home,
    });
    Some(next)
}

/// PARITY: `_withdraw_profile_home` (lines 300-306).
pub fn withdraw_profile_home(
    reserved: Option<&[ProfileHome]>,
    home: &Path,
) -> Option<Vec<ProfileHome>> {
    let current = reserved?;
    let home = canonical(home);
    Some(
        current
            .iter()
            .filter(|entry| canonical(&entry.home) != home)
            .cloned()
            .collect(),
    )
}

/// PARITY: `release_profile_home`'s guard (lines 289-297).
pub fn release_profile_home(authority_present: bool) -> Result<(), &'static str> {
    if authority_present {
        Err(AUTHORITY_RETAINED)
    } else {
        Ok(())
    }
}

/// PARITY: `_authority_tasks` (lines 309-315): `dict.fromkeys` order.
pub fn authority_tasks(tasks: Vec<String>) -> Vec<String> {
    let mut seen = HashSet::new();
    tasks
        .into_iter()
        .filter(|task| seen.insert(task.clone()))
        .collect()
}

/// PARITY: one entry of `authority._managed_workers`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManagedWorker {
    pub closed: bool,
    pub stop_signalled: bool,
    pub stop_cause: Option<String>,
}

/// PARITY: `_stop_managed_worker` (lines 371-385): 0 when closed or already
/// stopped, otherwise latch the cause and signal once.
pub fn stop_managed_worker(worker: &mut ManagedWorker, reason: Option<&str>) -> usize {
    if worker.closed || worker.stop_signalled {
        return 0;
    }
    worker.stop_signalled = true;
    if let Some(reason) = reason {
        worker.stop_cause = Some(reason.to_owned());
    }
    1
}

/// PARITY: the in-process agent an executing turn has adopted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AgentState {
    Pending,
    Managed(ManagedWorker),
    InProcess,
}

/// PARITY: the per-authority Stop state `_stop_spawning_managed` and
/// `stop_authority_turns` mutate.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AuthorityState {
    pub managed_workers: HashMap<String, ManagedWorker>,
    pub managed_spawning: HashMap<String, u64>,
    pub pending_stops: HashMap<String, u64>,
    pub pending_stop_causes: HashMap<String, (u64, String)>,
    pub adopted: HashMap<String, (u64, AgentState)>,
}

/// PARITY: one executing turn (`authority.sessions` value) seen by Stop.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveSession {
    pub session_id: String,
    pub route: String,
    pub generation: Option<u64>,
}

/// PARITY: `_stop_spawning_managed` (lines 388-405). A user's earlier Stop
/// keeps its latch; a restart/shutdown records its cause for the pre-bootstrap
/// result.
pub fn stop_spawning_managed(authority: &mut AuthorityState, reason: Option<&str>) -> usize {
    let spawning: Vec<(String, u64)> = authority
        .managed_spawning
        .iter()
        .map(|(sid, generation)| (sid.clone(), *generation))
        .collect();
    let mut stopped = 0;
    for (sid, generation) in spawning {
        if authority.managed_workers.contains_key(&sid) {
            continue;
        }
        let new_reason =
            reason.filter(|_| authority.pending_stops.get(&sid).copied() != Some(generation));
        if let Some(reason) = new_reason {
            authority
                .pending_stop_causes
                .insert(sid.clone(), (generation, reason.to_owned()));
        }
        authority.pending_stops.insert(sid, generation);
        stopped += 1;
    }
    stopped
}

/// PARITY: the managed-worker half of `stop_authority_turns` (lines 341-345).
fn stop_out_of_process(authority: &mut AuthorityState, reason: Option<&str>) -> usize {
    let mut signalled = 0;
    let workers: Vec<String> = authority.managed_workers.keys().cloned().collect();
    for sid in workers {
        if let Some(mut worker) = authority.managed_workers.remove(&sid) {
            signalled += stop_managed_worker(&mut worker, reason);
            authority.managed_workers.insert(sid, worker);
        }
    }
    signalled + stop_spawning_managed(authority, reason)
}

/// PARITY: `stop_authority_turns` (lines 332-368). Returns the number of turns
/// signalled (managed workers, spawning latches and in-process turns).
pub fn stop_authority_turns(
    authority: &mut AuthorityState,
    sessions: &[LiveSession],
    running_agents: &HashMap<String, AgentState>,
    in_process: bool,
    reason: Option<&str>,
) -> usize {
    let mut signalled = stop_out_of_process(authority, reason);
    if !in_process {
        return signalled;
    }
    for live in sessions {
        let Some(generation) = live.generation else {
            continue;
        };
        if authority.managed_workers.contains_key(&live.session_id)
            || authority.managed_spawning.contains_key(&live.session_id)
        {
            continue;
        }
        let adopted = authority.adopted.get(&live.session_id).cloned();
        let agent = match adopted {
            Some((adopted_generation, agent)) if adopted_generation == generation => Some(agent),
            _ => running_agents.get(&live.route).cloned(),
        };
        match agent {
            None | Some(AgentState::Pending) => {
                authority
                    .pending_stops
                    .insert(live.session_id.clone(), generation);
            }
            Some(AgentState::Managed(mut worker)) => {
                // Upstream signals the still-adopted worker here but counts the
                // turn once, at the end of the loop.
                stop_managed_worker(&mut worker, reason);
                authority.adopted.insert(
                    live.session_id.clone(),
                    (generation, AgentState::Managed(worker)),
                );
            }
            Some(AgentState::InProcess) => {
                // The caller interrupts the live agent; upstream latches no Stop here.
            }
        }
        signalled += 1;
    }
    signalled
}

/// PARITY: `stop_managed_turns` (lines 408-410) — the sum over authorities.
pub fn stop_managed_turns(authorities: &mut [AuthorityState], reason: Option<&str>) -> usize {
    authorities
        .iter_mut()
        .map(|authority| stop_out_of_process(authority, reason))
        .sum()
}

/// PARITY: a source restored for native recovery.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecoveryOrigin {
    pub session_id: String,
    pub platform: String,
    pub chat_id: String,
    pub user_id: String,
}

/// PARITY: the adapter a recovered source would use now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Adapter {
    pub name: String,
    pub has_stop_inbound: bool,
    pub prime_routing_cache: bool,
}

/// PARITY: one row `_native_recovery_bindings` can bind.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecoverySession {
    pub session_id: String,
    pub owner: String,
    pub origin: Option<RecoveryOrigin>,
    pub adapter: Option<Adapter>,
}

/// PARITY: `(owner, origin, adapter)` of a native binding (line 672).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeBinding {
    pub owner: String,
    pub origin: RecoveryOrigin,
    pub adapter: Option<Adapter>,
}

/// PARITY: `_native_recovery_bindings` (lines 668-676). The pending set is the
/// authoritative admission scan; a session with no restored origin cannot be
/// bound, and a row whose owner is not queued is left alone.
pub fn native_recovery_bindings(
    sessions: &[RecoverySession],
    pending: &BTreeSet<String>,
) -> Vec<NativeBinding> {
    sessions
        .iter()
        .filter(|session| pending.contains(&session.owner))
        .filter_map(|session| {
            session.origin.as_ref().map(|origin| NativeBinding {
                owner: session.owner.clone(),
                origin: origin.clone(),
                adapter: session.adapter.clone(),
            })
        })
        .collect()
}

/// PARITY: `_prime_recovered_egress` (lines 679-689): only an adapter with the
/// `prime_routing_cache` seam is asked, and only on the owner loop.
pub fn egress_prime_targets(bindings: &[NativeBinding]) -> Vec<String> {
    bindings
        .iter()
        .filter(|binding| {
            binding
                .adapter
                .as_ref()
                .is_some_and(|adapter| adapter.prime_routing_cache)
        })
        .map(|binding| binding.origin.session_id.clone())
        .collect()
}

/// PARITY: the drain's `stop_inbound` fan-out (lines 739-743): primary group
/// first, then every profile group in registration order, filtered to adapters
/// that implement the seam. All stops share one `INBOUND_STOP_SECONDS` bound.
pub fn inbound_stop_targets(primary: &[Adapter], profile_groups: &[Vec<Adapter>]) -> Vec<String> {
    primary
        .iter()
        .chain(profile_groups.iter().flat_map(|group| group.iter()))
        .filter(|adapter| adapter.has_stop_inbound)
        .map(|adapter| adapter.name.clone())
        .collect()
}

/// PARITY: one `store.list_sessions()` row read by `release_unknown_turn_markers`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionMarker {
    pub session_id: String,
    pub session_key: String,
    pub active_turn_token: Option<String>,
    pub admission_owner: String,
}

/// PARITY: `release_unknown_turn_markers` (lines 232-241): only a crash-left
/// `unknown` owner loses its marker; a terminal admission keeps its ledger.
pub fn clearable_turn_markers(
    sessions: &[SessionMarker],
    unknown: &BTreeSet<String>,
) -> Vec<(String, String)> {
    sessions
        .iter()
        .filter(|session| {
            session.active_turn_token.is_some() && unknown.contains(&session.admission_owner)
        })
        .filter_map(|session| {
            session
                .active_turn_token
                .clone()
                .map(|token| (session.session_key.clone(), token))
        })
        .collect()
}
