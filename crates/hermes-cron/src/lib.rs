//! `hermes-cron` — 1:1 Rust port of the Hermes cron scheduling core
//! (`cron/jobs.py`), per the frozen contract in
//! `verification/cron-contract.md` (tasks 61–63 core; starts task 76).
//!
//! Scope v1 (pure scheduling math plus store-health probes — no threads,
//! no process spawning, no dispatch):
//! - schedule parse ([`parse::parse_schedule`], contract §61,
//!   `cron/jobs.py:791-864`)
//! - timezone-aware next-fire ([`next_fire::compute_next_run`], §62,
//!   `cron/jobs.py:1195-1262`)
//! - grace/lateness classification ([`grace`], catch-up.json)
//! - deadline ticker math + cadence ([`ticker`], §63)
//! - unwritable-store degraded state and probes ([`store_health`])
//!
//! Not in v1 (later packages, deliberately not invented here): run ledger,
//! overlap/claim policy, retry ladders, dispatch, CLI, the job store's save path.
//!
//! Divergences (documented per RULES §2):
//! - cron matching implements the standard 5-field subset (plus croniter's
//!   6-field seconds-first extension) with `* , - /` and named
//!   months/weekdays. croniter extras (`@macros`, `L`, `W`, `#`) are
//!   rejected at parse with the usage error.
//! - `parse_schedule` takes an injected `now` and configured zone (upstream
//!   reads `datetime.now(UTC)` and the server-local zone). With no zone
//!   configured, naive ISO stamps are made aware in UTC (upstream: server
//!   local).
//! - zero/negative interval durations are rejected at parse (upstream does
//!   not check; a zero interval can never fire).

pub mod cron_expr;
pub mod delivery_origin;
pub mod error;
pub mod grace;
pub mod history;
pub mod jobs_tristate;
pub mod next_fire;
pub mod parse;
pub mod record;
pub mod schedule;
pub mod store_health;
pub mod ticker;
pub mod tz;

#[cfg(test)]
mod tests;

pub use cron_expr::CronExpr;
pub use delivery_origin::{stamp_origin_discriminators, DeliveryOrigin};
pub use error::{CronError, SCHEDULE_USAGE};
pub use grace::{
    catch_up_allowed, classify_dispatch_lateness, compute_grace_seconds, DispatchKind,
    LATE_DISPATCH_TOLERANCE_SECONDS, MAX_GRACE_SECONDS, MIN_GRACE_SECONDS,
};
pub use history::{rotate, MAX_TERMINAL_EXECUTIONS, RUN_OUTPUT_KEEP};
pub use jobs_tristate::{normalize_catch_up, normalize_wrap_response};
pub use next_fire::{compute_next_run, schedule_cadence_seconds, ONESHOT_GRACE_SECONDS};
pub use parse::{natural_to_cron, parse_clock, parse_duration, parse_schedule, ClockTime};
pub use record::{JobRecord, Repeat};
pub use schedule::Schedule;
pub use store_health::{
    degraded_record, degraded_records, describe_error, dispatch_blocked, dispatch_blocked_at,
    end_recovery_window, errno_name, fix_hint, forget_stores, free_bytes, home_store_key, is_root,
    is_unwritable_errno, note_unwritable, note_unwritable_at, note_writable, note_writable_at,
    outage_covers, probe_report, probe_store, recheck_idle, recheck_idle_at, run_keys,
    set_transition_listener, store_key, Listener, NoticeFields, ReportFields, RunKey,
    StoreDegraded, StoreWriteError, FIX_HINT, LOW_FREE_BYTES, PROBE_INTERVAL_SECONDS,
    UNWRITABLE_ERRNOS,
};
pub use ticker::{
    advance_tick, fire_claim_is_stale, inactivity_limit, inactivity_timed_out,
    inflight_allowance_seconds, inflight_is_stale, live_owner_stale_after,
    parse_inactivity_timeout, wedged_release_due, CLAIM_TTL_INACTIVITY_HEADROOM,
    FIRE_CLAIM_SKEW_SECONDS, FIRE_CLAIM_TTL_SECONDS, INACTIVITY_TIMEOUT_DEFAULT_SECONDS,
    INFLIGHT_MIN_ALLOWANCE_MINUTES, LIVE_OWNER_STALE_CLAIM_FLOOR_SECONDS,
    SCRIPT_TIMEOUT_DEFAULT_SECONDS, TICKER_INTERVAL_SECONDS,
};

/// `_MAX_COUNTED_SLOTS` — cap on counted missed slots (cron/missed_runs.py:22).
/// Pinned here for the fixture contract; the ledger that enforces it is the
/// later missed-run package.
pub const MAX_COUNTED_SLOTS: usize = 1000;
