//! Gateway-owned live sessions and their authority decisions
//! (`gateway/session_authority.py` @ a6d60ed).
//!
//! Upstream behavior tests: `tests/gateway/test_session_authority*.py`.
//! One authority owns a profile's sessions; every handler authorizes before it
//! touches a live entry, and a Stop may only reach the exact generation it was
//! accepted for. A turn's agent is adopted under the same fence, so a Stop
//! latched before adoption reaches the agent that actually runs the claim,
//! while a Stop for a returned turn never reaches the next one on a cached
//! agent.
//!
//! Divergences (RULES §2): the async pump, SQLite persistence and actual agent
//! objects belong to the gateway runtime. This crate owns the authority state
//! and returns decisions for the caller to apply to real agents; persistence
//! facts (session existence, lineage, admission rows) are injected as data.

use std::collections::{BTreeMap, BTreeSet};

/// Refusal reasons from `persistence/core/errors.AuthorityRefusal`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthorityRefusal {
    ProfileMismatch,
    PermissionDenied,
    NotFound,
    StaleGeneration,
    RuntimeDraining,
    RuntimeRetired,
    InvalidParams,
}

impl AuthorityRefusal {
    pub fn reason(self) -> &'static str {
        match self {
            Self::ProfileMismatch => "profile_mismatch",
            Self::PermissionDenied => "permission_denied",
            Self::NotFound => "not_found",
            Self::StaleGeneration => "stale_generation",
            Self::RuntimeDraining => "runtime_draining",
            Self::RuntimeRetired => "runtime_retired",
            Self::InvalidParams => "invalid_params",
        }
    }
}

/// The admission gate's refusal (`persistence/authority/admissions.GateRefusal`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GateRefusal(pub AuthorityRefusal);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionRef {
    pub profile_id: String,
    pub session_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionActor {
    pub profile_id: String,
    pub subject: String,
    pub capabilities: BTreeSet<String>,
}

/// A session's launch source: a local chat has a single owner; a messaging
/// route names the conversation currently holding the chat.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionSource {
    Local { user_id: String },
    Messaging { route: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveSession {
    pub source: SessionSource,
    pub route: String,
    /// A view moved off a chat by `name_lane` (`gateway/session_detached.py`).
    pub detached: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdmissionStatus {
    Queued,
    Started,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Admission {
    pub admission_id: String,
    pub seq: u64,
    pub status: AdmissionStatus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExecutionState {
    Idle,
    Running,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionHandle {
    pub session_id: String,
    pub instance_id: String,
    pub epoch: u64,
    pub execution_generation: i64,
    pub execution_state: ExecutionState,
}

/// The route's running slot: the claim's pending sentinel is not an agent the
/// turn adopted, so a Stop must latch for the agent it will adopt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunningSlot {
    Pending,
    Agent(String),
}

/// What `interrupt` decided; the caller performs the actual agent interrupt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InterruptDecision {
    pub interrupt_agent: Option<String>,
    pub latch_pending_stop: bool,
    pub delivered_stop: bool,
}

/// What `adopt_agent` decided at the generation fence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdoptDecision {
    pub clear_interrupt: bool,
    pub interrupt: bool,
    pub steers: Vec<String>,
}

/// In-memory authority state. All maps are keyed by session id except `running`
/// and `cached_agents`, which are keyed by route.
#[derive(Debug, Default)]
pub struct SessionAuthority {
    pub profile_id: String,
    pub instance_id: String,
    pub epoch: u64,
    pub retiring: bool,
    pub retired: bool,
    pub draining: bool,
    pub sessions: BTreeMap<String, LiveSession>,
    pub admissions: BTreeMap<String, Vec<Admission>>,
    /// The current turn generation of each session.
    pub generations: BTreeMap<String, i64>,
    /// The generation whose execution has returned but whose row is settling.
    pub execution_generation: BTreeMap<String, i64>,
    /// The generation currently executing (cleared before settlement).
    pub executing: BTreeMap<String, i64>,
    pub adopted: BTreeMap<String, (i64, String)>,
    pub delivered_stops: BTreeMap<String, i64>,
    pub pending_stops: BTreeMap<String, i64>,
    pub pending_steers: BTreeMap<String, (i64, Vec<String>)>,
    pub running: BTreeMap<String, RunningSlot>,
    pub cached_agents: BTreeMap<String, String>,
    pub lineage: BTreeMap<String, String>,
}

impl SessionAuthority {
    /// `authorize`: every handler calls this before touching a live session.
    pub fn authorize(
        &self,
        actor: &SessionActor,
        ref_: &SessionRef,
        capability: &str,
    ) -> Result<(), AuthorityRefusal> {
        if self.retired {
            return Err(AuthorityRefusal::RuntimeRetired);
        }
        if self.retiring {
            return Err(AuthorityRefusal::RuntimeDraining);
        }
        if actor.profile_id != self.profile_id || ref_.profile_id != self.profile_id {
            return Err(AuthorityRefusal::ProfileMismatch);
        }
        if !actor.capabilities.contains(capability) {
            return Err(AuthorityRefusal::PermissionDenied);
        }
        let live = self
            .sessions
            .get(&ref_.session_id)
            .ok_or(AuthorityRefusal::NotFound)?;
        if let SessionSource::Local { user_id } = &live.source {
            if user_id != &actor.subject && !actor.capabilities.contains("session:operator") {
                return Err(AuthorityRefusal::PermissionDenied);
            }
        }
        Ok(())
    }

    /// `gate_refusal`: the admission gate decided at call time. A drain that
    /// begins after this returns never refuses the write.
    pub fn gate_refusal(&self) -> Option<GateRefusal> {
        if self.retiring || self.draining {
            Some(GateRefusal(AuthorityRefusal::RuntimeDraining))
        } else {
            None
        }
    }

    /// `logical_owner`: the compression root, never the physical transcript.
    pub fn logical_owner(&self, session_id: &str) -> String {
        let mut current = session_id.to_owned();
        for _ in 0..self.lineage.len() {
            match self.lineage.get(&current) {
                Some(root) if root != &current => current = root.clone(),
                _ => break,
            }
        }
        current
    }

    /// `physical_target`: the tip of the compression lineage.
    pub fn physical_target(&self, session_id: &str) -> String {
        let mut current = session_id.to_owned();
        for _ in 0..self.lineage.len() {
            match self.lineage.iter().find(|(_, tip)| **tip == current) {
                Some((root, _)) => current = root.clone(),
                None => break,
            }
        }
        current
    }

    /// `name_lane`: the chat on `route` now names `sid`. Other live sessions
    /// on that route detach; the named one follows the route if it moved.
    pub fn name_lane(&mut self, route: &str, sid: &str, source: SessionSource) {
        let displaced: Vec<String> = self
            .sessions
            .iter()
            .filter(|(id, live)| *id != sid && live.route == route)
            .map(|(id, _)| id.clone())
            .collect();
        for id in displaced {
            if let Some(live) = self.sessions.get_mut(&id) {
                live.detached = true;
            }
        }
        if let Some(live) = self.sessions.get_mut(sid) {
            live.route = route.to_owned();
            live.source = source;
            live.detached = false;
        }
    }

    /// `_handle`: pending rows decide the execution state; a settled row whose
    /// terminal write is still in flight reads as its started claim.
    pub fn handle(&self, ref_: &SessionRef) -> Result<SessionHandle, AuthorityRefusal> {
        if !self.sessions.contains_key(&ref_.session_id) {
            return Err(AuthorityRefusal::NotFound);
        }
        let rows = self
            .admissions
            .get(&ref_.session_id)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        let state = if rows
            .iter()
            .any(|row| row.status == AdmissionStatus::Unknown)
        {
            ExecutionState::Unknown
        } else if rows
            .iter()
            .any(|row| row.status == AdmissionStatus::Started)
        {
            ExecutionState::Running
        } else {
            ExecutionState::Idle
        };
        Ok(SessionHandle {
            session_id: ref_.session_id.clone(),
            instance_id: self.instance_id.clone(),
            epoch: self.epoch,
            execution_generation: self.generations.get(&ref_.session_id).copied().unwrap_or(0),
            execution_state: state,
        })
    }

    fn runs_own_agent(&self, route: &str) -> bool {
        matches!(self.running.get(route), Some(RunningSlot::Agent(_)))
    }

    fn agent_for(&self, session_id: &str, route: &str) -> Option<String> {
        match self.running.get(route) {
            Some(RunningSlot::Agent(agent)) => Some(agent.clone()),
            _ => self.cached_agents.get(route).cloned(),
        }
        .filter(|_| self.sessions.contains_key(session_id))
    }

    /// `interrupt`: Stop for an exact running generation. A returned turn has
    /// nothing to stop; otherwise the adopted agent wins, then the running
    /// slot, then the cached agent. With no real running agent the Stop is
    /// latched for the agent this generation adopts.
    pub fn interrupt(
        &mut self,
        ref_: &SessionRef,
        generation: i64,
    ) -> Result<InterruptDecision, AuthorityRefusal> {
        let handle = self.handle(ref_)?;
        if handle.execution_generation != generation {
            return Err(AuthorityRefusal::StaleGeneration);
        }
        let sid = &ref_.session_id;
        let mut decision = InterruptDecision {
            interrupt_agent: None,
            latch_pending_stop: false,
            delivered_stop: false,
        };
        if handle.execution_state != ExecutionState::Running {
            return Ok(decision);
        }
        let route = self.sessions[sid].route.clone();
        let returned = self.execution_generation.get(sid) == Some(&generation)
            && self.executing.get(sid) != Some(&generation);
        let adopted = self
            .adopted
            .get(sid)
            .map(|(gen, agent)| (*gen, agent.clone()));
        let agent = if let Some((adopted_gen, adopted_agent)) = adopted {
            if adopted_gen == generation {
                Some(adopted_agent)
            } else {
                None
            }
        } else if returned {
            None
        } else {
            let found = self.agent_for(sid, &route);
            if !found.is_some() || !self.runs_own_agent(&route) {
                decision.latch_pending_stop = true;
                self.pending_stops.insert(sid.clone(), generation);
            }
            found
        };
        if agent.is_some() {
            decision.delivered_stop = true;
            self.delivered_stops.insert(sid.clone(), generation);
        }
        decision.interrupt_agent = agent;
        Ok(decision)
    }

    /// `adopt_agent`: a latched Stop for this exact generation interrupts the
    /// agent being adopted; a Stop delivered to an earlier generation's agent
    /// is cleared instead, and steers for another generation are dropped.
    pub fn adopt_agent(
        &mut self,
        session_id: &str,
        generation: i64,
        agent: String,
    ) -> AdoptDecision {
        self.adopted
            .insert(session_id.to_owned(), (generation, agent));
        let delivered = self
            .delivered_stops
            .remove(session_id)
            .unwrap_or(generation)
            != generation;
        let latch = self.pending_stops.get(session_id) == Some(&generation);
        if latch {
            self.pending_stops.remove(session_id);
        }
        let (latched_gen, steers) = self.pending_steers.remove(session_id).unwrap_or_default();
        let steers = if latched_gen == generation {
            steers
        } else {
            Vec::new()
        };
        AdoptDecision {
            clear_interrupt: delivered,
            interrupt: latch,
            steers,
        }
    }

    /// Clear the adoption and execution references when a generation settles.
    pub fn settle_generation(&mut self, session_id: &str, generation: i64) {
        if self.adopted.get(session_id).map(|(gen, _)| *gen) == Some(generation) {
            self.adopted.remove(session_id);
        }
        if self.executing.get(session_id) == Some(&generation) {
            self.executing.remove(session_id);
        }
        self.admissions
            .entry(session_id.to_owned())
            .or_default()
            .retain(|row| {
                row.status == AdmissionStatus::Queued || row.status == AdmissionStatus::Started
            });
    }

    /// `check_approval_generation`: approvals and clarifies never outlive a claim.
    pub fn check_approval_generation(
        &self,
        ref_: &SessionRef,
        generation: i64,
    ) -> Result<(), AuthorityRefusal> {
        let handle = self.handle(ref_)?;
        if handle.execution_generation != generation
            || handle.execution_state != ExecutionState::Running
        {
            return Err(AuthorityRefusal::StaleGeneration);
        }
        Ok(())
    }

    /// `publish_execution`: worker callbacks never outlive their claim.
    pub fn publish_execution(&self, session_id: &str, generation: i64) -> bool {
        self.sessions.contains_key(session_id)
            && self.executing.get(session_id) == Some(&generation)
    }
}
