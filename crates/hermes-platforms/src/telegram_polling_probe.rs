//! Pending-update heartbeat probe for Telegram polling adapters (@ `a6d60ed`).
//!
//! PARITY: `plugins/platforms/telegram/telegram_polling_probe.py`. A `getUpdates` consumer can be
//! wedged while `get_me()` stays healthy: Telegram queues updates, but nobody fetches them. Two
//! consecutive probes with a non-draining queue — or with an updater that stopped entirely — feed
//! the network-error recovery ladder. One observation asks the heartbeat loop for a short confirm
//! interval instead of a full heartbeat. The 409 conflict quiet window banks healthy polling time
//! across polling generations; only a 409 empties the bank.
//!
//! Divergence: upstream awaits `bot.get_webhook_info()` under `asyncio.wait_for` and schedules the
//! escalation on the running loop. Here the caller supplies the observed result as a
//! [`PollingSnapshot`] and carries [`StuckConsumer`] into its own network-error ladder. The
//! counters and quiet-window state machine are the upstream ones.

/// Upstream `_POLLING_CONFLICT_QUIET_PERIOD`: progress seconds that end a 409 episode.
pub const POLLING_CONFLICT_QUIET_PERIOD: f64 = 120.0;

/// Upstream `TimeoutError` / `OSError` from the `get_webhook_info()` probe. Other exceptions
/// propagate upstream; callers must not map them into these variants.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WebhookError {
    Timeout,
    Io,
}

/// What the probe sees at one heartbeat. Values are read off the adapter and bot by the caller,
/// so this module performs no I/O and keeps no references to them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PollingSnapshot {
    pub teardown_started: bool,
    pub webhook_mode: bool,
    pub recovery_in_flight: bool,
    /// Upstream `getattr(app, "updater", None).running`; `None` means no updater object.
    pub updater_running: Option<bool>,
    /// Upstream `get_webhook_info()` result; `None` means the attribute is absent or not callable.
    /// A missing `pending_update_count` is supplied as `Ok(0)`, as upstream's `or 0` does.
    pub webhook_info: Option<Result<i64, WebhookError>>,
}

/// Upstream `_escalate_stuck_consumer(log_message, reason)` after `%s` substitution. `reason`
/// becomes the `RuntimeError` handed to `_handle_polling_network_error` by the caller.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StuckConsumer {
    pub log_message: String,
    pub reason: String,
}

/// Upstream `_probe_pending_updates` return plus its escalation side effect.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProbeOutcome {
    /// No stuck signal; use the normal heartbeat interval.
    Idle,
    /// First stuck observation; re-probe after the short confirm interval.
    Recheck,
    /// Second consecutive observation; run the polling recovery ladder.
    Escalate(StuckConsumer),
}

/// Upstream mixin's polling counters and conflict quiet-window state.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PollingProbe {
    pub pending_stuck_count: u32,
    pub not_running_count: u32,
    pub conflict_count: u32,
    pub conflict_quiet_since: Option<f64>,
    pub conflict_quiet_banked: f64,
}

impl PollingProbe {
    /// One `_probe_pending_updates` pass. `name` is the adapter name used in warning text.
    pub fn probe(&mut self, snapshot: PollingSnapshot, name: &str) -> ProbeOutcome {
        // Webhook mode holds no server-side queue; teardown owns the adapter now.
        if snapshot.teardown_started || snapshot.webhook_mode {
            return ProbeOutcome::Idle;
        }
        // An in-flight reconnect owns recovery; its transient stop() window is not a dead updater.
        if snapshot.recovery_in_flight {
            self.not_running_count = 0;
            return ProbeOutcome::Idle;
        }
        let Some(running) = snapshot.updater_running else {
            self.pending_stuck_count = 0;
            return ProbeOutcome::Idle;
        };
        if !running {
            self.pending_stuck_count = 0;
            self.not_running_count += 1;
            let count = self.not_running_count;
            eprintln!(
                "[{name}] Telegram polling heartbeat: updater stopped while in polling mode \
                 (stuck probe {count}/2)"
            );
            if count >= 2 {
                self.not_running_count = 0;
                return ProbeOutcome::Escalate(StuckConsumer {
                    log_message: format!(
                        "[{name}] Telegram updater is not running (long-poll task gone); \
                         triggering polling restart"
                    ),
                    reason: "Telegram updater stopped while in polling mode".to_string(),
                });
            }
            return ProbeOutcome::Recheck;
        }
        self.not_running_count = 0;
        let Some(info) = snapshot.webhook_info else {
            return ProbeOutcome::Idle;
        };
        let pending = match info {
            Ok(pending) => pending,
            // A transport symptom belongs to the get_me() path, not the stuck-queue ladder.
            Err(WebhookError::Timeout | WebhookError::Io) => return ProbeOutcome::Idle,
        };
        if pending <= 0 {
            self.pending_stuck_count = 0;
            return ProbeOutcome::Idle;
        }
        self.pending_stuck_count += 1;
        let count = self.pending_stuck_count;
        eprintln!(
            "[{name}] Telegram polling heartbeat: {pending} update(s) queued but not consumed \
             (stuck probe {count}/2)"
        );
        if count >= 2 {
            self.pending_stuck_count = 0;
            return ProbeOutcome::Escalate(StuckConsumer {
                log_message: format!(
                    "[{name}] getUpdates consumer appears wedged (queue not draining); \
                     triggering polling restart"
                ),
                reason: "getUpdates consumer wedged: pending updates not draining".to_string(),
            });
        }
        ProbeOutcome::Recheck
    }

    /// Upstream `_bank_conflict_quiet_window`: a new polling generation pauses the window.
    /// Healthy time already proven stays banked; the recovery downtime before the next progress
    /// is not counted. Only a 409 empties the bank.
    pub fn bank_conflict_quiet_window(&mut self, last_progress_monotonic: Option<f64>) {
        if let (Some(since), Some(last)) = (self.conflict_quiet_since, last_progress_monotonic) {
            self.conflict_quiet_banked += last - since;
        }
        self.conflict_quiet_since = None;
    }

    /// Upstream `_note_conflict_quiet_progress`: progress inside a conflict episode never resets
    /// the ladder by itself; a sustained quiet period since the window opened does.
    pub fn note_conflict_quiet_progress(&mut self, now: f64) {
        if self.conflict_count == 0 {
            return;
        }
        match self.conflict_quiet_since {
            None => self.conflict_quiet_since = Some(now),
            Some(since)
                if self.conflict_quiet_banked + now - since >= POLLING_CONFLICT_QUIET_PERIOD =>
            {
                self.conflict_count = 0;
                self.conflict_quiet_since = None;
                self.conflict_quiet_banked = 0.0;
            }
            Some(_) => {}
        }
    }
}
