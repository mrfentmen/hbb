//! `hermes-cron` — 1:1 Rust port of the Hermes cron scheduling core
//! (`cron/jobs.py`), per the frozen contract in
//! `verification/cron-contract.md` (tasks 61–63 core; starts task 76).
//!
//! Scope v1 (pure scheduling math, plus the legacy Bot Chat pending queue):
//! - schedule parse ([`parse::parse_schedule`], contract §61,
//!   `cron/jobs.py:791-864`)
//! - legacy Bot Chat pending queue ([`bot_chat_legacy`],
//!   `cron/bot_chat_legacy.py`)
//! - timezone-aware next-fire ([`next_fire::compute_next_run`], §62,
//!   `cron/jobs.py:1195-1262`)
//! - grace/lateness classification ([`grace`], catch-up.json)
//! - deadline ticker math + cadence ([`ticker`], §63)
//! - published plugin cron calls ([`plugin_api`], `cron/plugin_api.py`)
//! - scrubbed, bounded persisted error text ([`jobs_error_text`],
//!   `cron/jobs_error_text.py`)
//! - room delivery target/error contract ([`scheduler_delivery_room`],
//!   `cron/scheduler_delivery_room.py`; store probes and posting are seams)
//!
//! Not in v1 (later packages, deliberately not invented here): run ledger,
//! overlap/claim policy, retry ladders, scheduler dispatch, CLI. The legacy
//! queue writes its own pending records only.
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
//! - `incidents` persists rows as JSONL under `<home>/cron/` instead of the
//!   `cron_incidents` SQLite table in `cron/executions.db`: `hermes-cron` has
//!   no SQLite dependency and the root `Cargo.lock` is owned by Buffy. Behavior,
//!   row shape, dedup and lifecycle match upstream (see module docs).
//! - error scrubbing uses the crate-local masks in [`jobs_error_text`] until
//!   `Cargo.toml` ownership permits the shared `hermes_logging` redactor.
//! - `SupervisedTickerThread` uses an `Arc<AtomicBool>` stop flag and Rust
//!   threads (not Python daemon threads); process exit terminates them.

pub mod bot_chat_legacy;
pub mod classify_items;
pub mod constants;
pub mod cron_expr;
pub mod delivery_origin;
pub mod error;
pub mod execution_identity;
pub mod extra_fire;
pub mod grace;
pub mod history;
pub mod inbox;
pub mod incidents;
pub mod job_args;
pub mod jobs_error_text;
pub mod jobs_invariants;
pub mod jobs_tristate;
pub mod lifecycle_guard;
pub mod next_fire;
pub mod notepad;
pub mod parse;
pub mod plugin_api;
pub mod prompt_scan;
pub mod quota_hold;
pub mod record;
pub mod schedule;
pub mod scheduler_adoption;
pub mod scheduler_bookkeeping;
pub mod scheduler_delivery_room;
pub mod scheduler_delivery_standalone;
pub mod scheduler_detached_worker;
pub mod scheduler_gateway_gate;
pub mod scheduler_thread;
pub mod scheduler_turn_verdict;
pub mod scheduler_worker_env;
pub mod scheduler_worktree_maintenance;
pub mod skill_blueprints;
pub mod suggestion_catalog;
pub mod suggestions;
pub mod ticker;
pub mod tz;
pub mod worker_bootstrap;

#[cfg(test)]
mod tests;

pub use constants::{is_recurring, is_recurring_schedule, NOT_RUNNABLE_ERROR};
pub use cron_expr::CronExpr;
pub use delivery_origin::{stamp_origin_discriminators, DeliveryOrigin};
pub use error::{CronError, SCHEDULE_USAGE};
pub use extra_fire::{
    held_markers, is_extra, pending_slot, queued, reschedule, restore_target, settle, stamp_claim,
    RESTORE_KEY,
};
pub use grace::{
    catch_up_allowed, classify_dispatch_lateness, compute_grace_seconds, DispatchKind,
    LATE_DISPATCH_TOLERANCE_SECONDS, MAX_GRACE_SECONDS, MIN_GRACE_SECONDS,
};
pub use history::{rotate, MAX_TERMINAL_EXECUTIONS, RUN_OUTPUT_KEEP};
pub use inbox::{
    default_deliver, file_run, in_bot_chat, inbox_target, is_inbox_token, run_session,
    script_job_error, target_for, CronInboxMarker, CronRun, InboxJob, InboxStore, InboxTarget,
    INBOX_DEFAULT_SOURCES, INBOX_MARKER, INBOX_PLATFORM, PREVIEW_CHARS,
};
pub use incidents::{
    classify_failure_type, error_signature, incident_id, normalize_error, Incident, IncidentStore,
    INCIDENT_STATES, MAX_ERROR_CHARS,
};
pub use jobs_error_text::{
    sanitize_persisted_error, sanitize_persisted_error_with, scrub_retained_stamps,
    MAX_PERSISTED_ERROR_CHARS, REDACTION_FAILED_PLACEHOLDER,
};
pub use jobs_invariants::{
    normalize_grace_minutes_value, normalize_timezone_value, script_is_command_line,
    validate_job_mode_invariants, validate_schedule_knobs, NO_AGENT_WITHOUT_SCRIPT_ERROR,
};
pub use jobs_tristate::{normalize_catch_up, normalize_wrap_response};
pub use lifecycle_guard::{
    check_gateway_lifecycle, check_gateway_lifecycle_with_limits,
    contains_gateway_lifecycle_command, contains_gateway_lifecycle_command_or_referenced_script,
    first_gateway_lifecycle_match, lifecycle_scan_root_within_budget,
    lifecycle_scan_root_within_budget_with_limits, scan_gateway_lifecycle,
    scan_gateway_lifecycle_with_limits, GatewayLifecycleBlocked, ScanLimits,
    HOST_INTERPRETER_KILL_REJECTION, MAX_REFERENCED_SCRIPT_BYTES,
};
pub use next_fire::{compute_next_run, schedule_cadence_seconds, ONESHOT_GRACE_SECONDS};
pub use notepad::{
    clear_notepad, delete_note, get_note, list_notes, notepad_file, render_notepad_section,
    set_note, Note, Notepad, MAX_JOB_TOTAL_BYTES, MAX_KEY_CHARS, MAX_VALUE_BYTES,
};
pub use parse::{natural_to_cron, parse_clock, parse_duration, parse_schedule, ClockTime};
pub use record::{JobRecord, Repeat};
pub use schedule::Schedule;
pub use scheduler_adoption::{
    adopt_with_retry, is_contention, raise_if_never_adopted, retry_pause, AdoptionClock,
    SqliteOperationalError, WorkerNeverAdoptedError, HANDOFF_ADOPTION_GRACE_SECONDS,
    MAX_BACKOFF_SECONDS, SQLITE_BUSY, SQLITE_LOCKED,
};
pub use scheduler_bookkeeping::{
    classify_delivery_outcome, end_and_release_cron_session, fail_empty_response,
    finish_completed_run, finish_interrupted_run, BoundedCronSessionDB, DeliveryOutcome,
    EMPTY_RESPONSE_ERROR,
};
pub use scheduler_delivery_standalone::{
    compute_obligation_id, delivery_state, is_reconnect_only, media_scaled_timeout,
    queue_for_live_reconnect, request_never_left, standalone_send, DeliveryLedger, ErrorChain,
    MediaFile, Obligation, QueueOutcome, StandaloneSendOutcome, StandaloneSendResult,
    StandaloneSender, TargetDelivery, NEVER_LEFT_ERRORS, PRE_SEND_LIVE_REJECTIONS,
    RECONNECT_ONLY_ERROR,
};
pub use scheduler_detached_worker::{
    close_late_session_db_result, defer_teardown_to_running_worker,
    reap_terminal_worker_in_background, DoneCallback, DoneFuture, StoreHandle, TeardownContext,
};
pub use scheduler_thread::SupervisedTickerThread;
pub use scheduler_turn_verdict::{
    cron_failure_marker_error, refused_turn_error, CRON_FAILURE_MARKER,
};
pub use scheduler_worker_env::pin_hermes_tree_on_pythonpath;
pub use skill_blueprints::{
    blueprint_spec_for_installed, blueprint_to_job_spec, parse_blueprint,
    register_blueprint_suggestion, BlueprintError, BlueprintSpec,
};
pub use suggestion_catalog::{
    classify_items_script_path, seed_catalog_suggestions, CatalogEntry, JobSpec, SuggestionRequest,
    CATALOG,
};
pub use ticker::{
    advance_tick, fire_claim_is_stale, inactivity_limit, inactivity_timed_out,
    inflight_allowance_seconds, inflight_is_stale, live_owner_stale_after,
    parse_inactivity_timeout, wedged_release_due, CLAIM_TTL_INACTIVITY_HEADROOM,
    FIRE_CLAIM_SKEW_SECONDS, FIRE_CLAIM_TTL_SECONDS, INACTIVITY_TIMEOUT_DEFAULT_SECONDS,
    INFLIGHT_MIN_ALLOWANCE_MINUTES, LIVE_OWNER_STALE_CLAIM_FLOOR_SECONDS,
    SCRIPT_TIMEOUT_DEFAULT_SECONDS, TICKER_INTERVAL_SECONDS,
};
pub use worker_bootstrap::{
    finish_worker_boot, worker_bootstrap, FinishOutcome, WorkerEnv, WORKER_MARKER,
};

/// `_MAX_COUNTED_SLOTS` — cap on counted missed slots (cron/missed_runs.py:22).
/// Pinned here for the fixture contract; the ledger that enforces it is the
/// later missed-run package.
pub const MAX_COUNTED_SLOTS: usize = 1000;
