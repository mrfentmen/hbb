//! The `inbox` delivery target: a finished cron run's own session filed into
//! its profile's Inbox.
//!
//! PARITY: `cron/inbox.py` @ a6d60ed. Upstream tests:
//! `tests/cron/test_cron_inbox_delivery.py`.
//!
//! The run session the scheduler already created for this fire IS the inbox
//! item: nothing is copied. Filing stamps one marker on that row's
//! `model_config` and marks it unread through the same watermark every session
//! uses, so read state is backend-side and shared by every client. Default
//! delivery to the Inbox applies only to agent jobs whose creating turn came
//! from a Desktop/Web surface that is not the canonical Bot Chat.
//!
//! Divergences (RULES §2):
//! - Python's persistence and session-policy globals are seams here. The
//!   caller supplies an [`InboxStore`], the creating source, and the Bot Chat
//!   check; this crate owns the filing decision and marker shape, not the DB.
//! - `delivered_at` is injected instead of reading `time.time()`, so filed
//!   markers are reproducible.
//! - No file or DB I/O happens here. The store implementation performs the
//!   writes the upstream persistence layer performs.

use serde::Serialize;

/// The delivery target platform (`INBOX_PLATFORM`).
pub const INBOX_PLATFORM: &str = "inbox";
/// `model_config` key whose presence makes a run row an inbox item.
pub const INBOX_MARKER: &str = "cron_inbox";
/// Maximum characters of the final response kept in the marker.
pub const PREVIEW_CHARS: usize = 280;
/// Creating surfaces whose non-Bot-Chat jobs default to the Inbox.
pub const INBOX_DEFAULT_SOURCES: [&str; 1] = ["gui"];

const SCRIPT_JOB_ERROR: &str = concat!(
    "deliver 'inbox' needs an agent run: a no_agent (script-only) job writes no run session ",
    "for the Inbox to file, so every fire would fail delivery. Use 'local', 'origin' or a ",
    "platform target instead."
);
const NO_SESSION_ERROR: &str = "inbox: this run has no session to file";
const CRON_RUN_LOOKBACK: usize = 20;

/// The Inbox target, matching upstream's `{"platform", "chat_id", "thread_id"}`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InboxTarget {
    pub platform: String,
    pub chat_id: String,
    pub thread_id: Option<String>,
}

/// The job fields the filing decision reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InboxJob<'a> {
    pub id: &'a str,
    pub name: Option<&'a str>,
    pub execution_id: Option<&'a str>,
}

/// One cron job run, as listed by the session store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CronRun {
    pub job_id: String,
    pub cron_execution_id: String,
    pub session_id: String,
}

/// The marker stamped on the filed session's `model_config`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CronInboxMarker {
    pub job_id: String,
    pub job_name: String,
    pub delivered_at: f64,
    pub preview: String,
}

/// Session-store operations the Inbox contract needs. Implemented by the
/// persistence owner; no implementation is selected by this crate.
pub trait InboxStore {
    /// Upstream `list_cron_job_runs(job_id, SessionWindow(limit))`.
    fn list_cron_job_runs(&self, job_id: &str, limit: usize) -> Vec<CronRun>;
    /// Session ids in the creating session's lineage (may be empty).
    fn lineage_ids(&self, session_id: &str) -> Vec<String>;
    /// `Err` means the title is unreadable; the Bot Chat check fails closed.
    fn session_title(&self, session_id: &str) -> Result<Option<String>, String>;
    /// Stamp `cron_inbox` at the conversation's live tip. Returns that tip id.
    fn patch_model_config_at_tip(&self, session_id: &str, marker: &CronInboxMarker) -> String;
    /// Set the unread watermark on the filed row.
    fn set_read(&self, session_id: &str, read: bool);
}

/// `is_inbox_token`: trimmed, case-insensitive match on the platform name.
pub fn is_inbox_token(part: &str) -> bool {
    part.trim().to_lowercase() == INBOX_PLATFORM
}

/// `script_job_error`: refuse `inbox` on a script-only job, else `None`.
pub fn script_job_error(no_agent: bool, delivers: &[Option<&str>]) -> Option<String> {
    if no_agent
        && delivers
            .iter()
            .flatten()
            .any(|deliver| deliver.split(',').any(is_inbox_token))
    {
        return Some(SCRIPT_JOB_ERROR.to_owned());
    }
    None
}

/// `inbox_target`: an empty chat id and no thread make this a target, not a
/// chat address.
pub fn inbox_target() -> InboxTarget {
    InboxTarget {
        platform: INBOX_PLATFORM.to_owned(),
        chat_id: String::new(),
        thread_id: None,
    }
}

/// `_run_session`: this fire's run is the one whose cron execution id matches.
pub fn run_session(store: &dyn InboxStore, job: &InboxJob<'_>) -> Option<String> {
    let execution_id = job.execution_id.filter(|id| !id.is_empty())?;
    store
        .list_cron_job_runs(job.id, CRON_RUN_LOOKBACK)
        .into_iter()
        .find(|run| run.cron_execution_id == execution_id)
        .map(|run| run.session_id)
}

/// `target_for`: the Inbox, or the creating chat when a refused fire has no
/// run session to file. A job not firing resolves to the Inbox.
pub fn target_for(
    store: &dyn InboxStore,
    job: &InboxJob<'_>,
    creating_chat: impl FnOnce() -> Option<InboxTarget>,
) -> Option<InboxTarget> {
    if job.execution_id.is_none_or(|id| id.is_empty()) || run_session(store, job).is_some() {
        return Some(inbox_target());
    }
    log::info!(
        "Job '{}': no run session to file into the Inbox; delivering to its creating chat",
        job.id
    );
    creating_chat()
}

/// `default_deliver`: `inbox` for an omitted/`origin` deliver created from a
/// Desktop/Web surface that is not the canonical Bot Chat; else `deliver`.
/// `in_bot_chat` is `None` when the title check was unreadable, which keeps
/// the job's own target.
pub fn default_deliver(
    deliver: Option<&str>,
    source: Option<&str>,
    in_bot_chat: Option<bool>,
) -> Option<String> {
    if deliver.is_some_and(|value| !matches!(value, "" | "origin")) {
        return deliver.map(str::to_owned);
    }
    if !source.is_some_and(|value| INBOX_DEFAULT_SOURCES.contains(&value))
        || in_bot_chat.unwrap_or(true)
    {
        return deliver.map(str::to_owned);
    }
    Some(INBOX_PLATFORM.to_owned())
}

/// `_in_bot_chat`: whether the creating session or its lineage root is titled
/// `Bot Chat`. `None` reports an unreadable title so the caller fails closed.
pub fn in_bot_chat(
    store: &dyn InboxStore,
    session_id: Option<&str>,
    bot_chat_title: &str,
) -> Option<bool> {
    let Some(session_id) = session_id.filter(|id| !id.is_empty()) else {
        return Some(false);
    };
    let mut ids = vec![session_id.to_owned()];
    ids.extend(store.lineage_ids(session_id));
    for id in ids {
        match store.session_title(&id) {
            Ok(title) if title.as_deref() == Some(bot_chat_title) => return Some(true),
            Ok(_) => {}
            Err(_) => {
                log::warn!("inbox default: Bot Chat check failed for {session_id}; keeping target");
                return None;
            }
        }
    }
    Some(false)
}

/// `file_run`: file this fire's session into the Inbox. `None` once filed,
/// otherwise the delivery error. The preview collapses whitespace and is
/// bounded to [`PREVIEW_CHARS`].
pub fn file_run(
    store: &dyn InboxStore,
    job: &InboxJob<'_>,
    content: &str,
    now_secs: f64,
) -> Option<String> {
    let Some(session_id) = run_session(store, job) else {
        return Some(NO_SESSION_ERROR.to_owned());
    };
    let preview: String = content.split_whitespace().collect::<Vec<_>>().join(" ");
    let preview: String = preview.chars().take(PREVIEW_CHARS).collect();
    let marker = CronInboxMarker {
        job_id: job.id.to_owned(),
        job_name: job
            .name
            .filter(|name| !name.is_empty())
            .unwrap_or(job.id)
            .to_owned(),
        delivered_at: now_secs,
        preview,
    };
    let tip = store.patch_model_config_at_tip(&session_id, &marker);
    store.set_read(&tip, false);
    None
}
