//! Job record fields relevant to scheduling (contract §61,
//! `cron/job_definition.py:14-18` `JOB_DEFINITION_FIELDS`; the persisted
//! shape in `website/docs/developer-guide/cron-internals.md:61-87`,
//! machine-readable: `verification/fixtures/cron/run-history.json`).
//!
//! Only the fields the scheduler core consumes are typed here; unknown keys
//! survive a serde round-trip via `#[serde(flatten)]`. Optional authored
//! keys are stored only when set (`cron/jobs.py:1901-1911`), hence Option.

use chrono::Utc;
use serde::{Deserialize, Serialize};

use crate::error::CronError;
use crate::schedule::Schedule;

/// `{times, completed}`; `times: null` = forever (`cron/jobs.py:649-675`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Repeat {
    /// Total run budget; None = forever.
    #[serde(default)]
    pub times: Option<i64>,
    /// Runs completed so far.
    #[serde(default)]
    pub completed: i64,
}

/// Lifecycle state (`website/docs/developer-guide/cron-internals.md:133-141`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JobState {
    Scheduled,
    Paused,
    Completed,
    Running,
}

/// The persisted job record, scheduling slice.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JobRecord {
    /// 12 hex chars (`cron/jobs.py:1833`).
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub prompt: String,
    /// Parsed schedule dict; a legacy string form is accepted on load.
    pub schedule: ScheduleField,
    /// `repeat` normalized at load: `'forever'/'once'/numeric` strings
    /// coerce, `<= 0` → None (`cron/jobs.py:649-675`).
    #[serde(default)]
    pub repeat: Option<Repeat>,
    #[serde(default = "default_state")]
    pub state: JobState,
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// Job-pinned IANA zone (optional; absent → profile zone).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timezone: Option<String>,
    /// Whole minutes 0–1440, cron-kind only (`cron/jobs_time.py:78-116`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grace_minutes: Option<i64>,
    /// Catch-up policy; absent falls back to global config, never null.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub catch_up: Option<bool>,
    /// Scheduler-owned next fire instant (ISO).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_run_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_run_at: Option<String>,
    /// Legacy single `skill` promoted to `skills: [skill]` at load
    /// (`website/docs/developer-guide/cron-internals.md:142-144`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skill: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skills: Option<Vec<String>>,
    /// Unknown persisted keys survive a round-trip.
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

fn default_state() -> JobState {
    JobState::Scheduled
}

fn default_true() -> bool {
    true
}

/// `schedule` accepts either the parsed dict or a legacy raw string.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ScheduleField {
    Parsed(Schedule),
    Raw(String),
}

impl ScheduleField {
    /// The parsed schedule, coercing a legacy string via `parse_schedule`.
    pub fn parsed(&self) -> Result<Schedule, CronError> {
        match self {
            ScheduleField::Parsed(s) => Ok(s.clone()),
            ScheduleField::Raw(text) => {
                let ctx = crate::parse::ParseContext::default();
                crate::parse::parse_schedule(text, Utc::now(), &ctx)
            }
        }
    }
}

impl JobRecord {
    /// `skills` after the legacy `skill` promotion.
    pub fn skills(&self) -> Vec<String> {
        let mut v = self.skills.clone().unwrap_or_default();
        if let Some(skill) = &self.skill {
            if !v.contains(skill) {
                v.push(skill.clone());
            }
        }
        v
    }
}
