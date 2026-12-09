//! Port of `plugins/platforms/telegram/telegram_send_path_recovery.py` (pinned `a6d60ed`).
//!
//! A final refused with `send_path_degraded` stays `failed` in the delivery
//! ledger until a runtime sweep claims it. The runner sweeps when it replaces
//! an adapter, but Telegram's polling ladder usually heals the same adapter in
//! place. The first proof `getUpdates` is flowing flips the published degraded
//! state back to connected, replays restart notices, and schedules one coalesced
//! sweep of this adapter's own platform/profile identity. A refusal whose
//! `failed` row lands after that sweep re-arms it.
//!
//! Divergence: upstream schedules an async task and sleeps before the sweep.
//! Here the caller drives each pass with [`Recovery::sweep_pass`] and supplies
//! the settle delay, status writer, notice replay and ledger redelivery seams;
//! the coalescing and gating state is the same.

/// The status write an in-place recovery edge publishes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuntimeStatus {
    pub status: String,
    pub platform_state: String,
    pub error_code: Option<String>,
    pub error_message: Option<String>,
}

/// The observable half of a refused send that can re-arm the sweep.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeliveryResult {
    pub success: bool,
    pub error: Option<String>,
}

/// Outcome of one sweep pass after its settle delay.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SweepPass {
    /// No sweep task is pending.
    NoTask,
    /// The adapter went degraded or stopped before the sweep ran.
    Skipped,
    /// One redelivery ran and the task is finished.
    Done,
    /// One redelivery ran and a later edge already queued another pass.
    Rerun,
}

/// One adapter's degraded -> healthy recovery edge and its coalesced sweep.
#[derive(Debug, Clone)]
pub struct Recovery {
    pub degraded: bool,
    pub running: bool,
    pub fatal: bool,
    pub platform: String,
    pub profile: Option<String>,
    /// The runner seam exists: without it no sweep can be scheduled.
    pub has_runner: bool,
    task_active: bool,
    rerun: bool,
    sweeps: usize,
    last_delivered: usize,
}

impl Default for Recovery {
    fn default() -> Self {
        Self {
            degraded: false,
            running: true,
            fatal: false,
            platform: "telegram".to_string(),
            profile: None,
            has_runner: true,
            task_active: false,
            rerun: false,
            sweeps: 0,
            last_delivered: 0,
        }
    }
}

impl Recovery {
    /// Adapter identity as the ledger sweep sees it.
    pub fn new(platform: impl Into<String>, profile: Option<String>) -> Self {
        Self {
            platform: platform.into(),
            profile,
            ..Self::default()
        }
    }

    /// A polling generation that starts with a degraded send path.
    pub fn begin_degraded_generation(&mut self) {
        self.degraded = true;
    }

    /// How many ledger sweeps actually ran, and what the last one delivered.
    pub fn sweeps(&self) -> usize {
        self.sweeps
    }

    pub fn last_delivered(&self) -> usize {
        self.last_delivered
    }

    pub fn task_active(&self) -> bool {
        self.task_active
    }

    pub fn rerun(&self) -> bool {
        self.rerun
    }

    /// First proof polling is flowing: flip the published state, publish
    /// connected, schedule the sweep and replay owed restart notices.
    pub fn mark_send_path_recovered<W, R>(&mut self, write_status: W, replay_notices: R) -> bool
    where
        W: FnOnce(RuntimeStatus),
        R: FnOnce(),
    {
        if !self.degraded {
            return false;
        }
        self.degraded = false;
        if !self.running || self.fatal {
            return true;
        }
        write_status(RuntimeStatus {
            status: "connected".to_string(),
            platform_state: "connected".to_string(),
            error_code: None,
            error_message: None,
        });
        self.schedule_sweep();
        replay_notices();
        true
    }

    /// One coalesced sweep per adapter; an edge during a running sweep only
    /// marks it to run once more. Returns true when a new task was started.
    pub fn schedule_sweep(&mut self) -> bool {
        if !self.has_runner {
            return false;
        }
        if self.task_active {
            self.rerun = true;
            return false;
        }
        self.rerun = false;
        self.task_active = true;
        true
    }

    /// One pass of the sweep task after its settle delay. The redelivery seam
    /// receives this adapter's platform and owner profile and returns how many
    /// final obligations it delivered.
    pub fn sweep_pass<F>(&mut self, redeliver: F) -> SweepPass
    where
        F: FnOnce(&str, Option<&str>) -> usize,
    {
        if !self.task_active {
            return SweepPass::NoTask;
        }
        self.rerun = false;
        if self.degraded || !self.running {
            self.task_active = false;
            return SweepPass::Skipped;
        }
        let delivered = redeliver(&self.platform, self.profile.as_deref());
        self.sweeps += 1;
        self.last_delivered = delivered;
        if self.rerun {
            SweepPass::Rerun
        } else {
            self.task_active = false;
            SweepPass::Done
        }
    }

    /// The delivery-finalization edge: a `send_path_degraded` refusal on an
    /// already-healthy, running adapter re-arms the sweep so a `failed` row
    /// committed after the edge's sweep is still claimed.
    pub fn schedule_if_refused(&mut self, result: &DeliveryResult) -> bool {
        if !result.success
            && result.error.as_deref() == Some("send_path_degraded")
            && !self.degraded
            && self.running
        {
            return self.schedule_sweep();
        }
        false
    }
}
