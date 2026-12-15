//! Upstream-derived parity tests for `cron/inbox.py` @ a6d60ed.
//!
//! Upstream: `tests/cron/test_cron_inbox_delivery.py`. The store in this file
//! is a real in-memory session table, not a production fixture. Executable
//! check deferred to CI (RULES §0.1).

use std::cell::RefCell;
use std::collections::HashMap;

use hermes_cron::inbox::{
    default_deliver, file_run, in_bot_chat, inbox_target, is_inbox_token, run_session,
    script_job_error, target_for, CronInboxMarker, CronRun, InboxJob, InboxStore, InboxTarget,
    INBOX_MARKER, INBOX_PLATFORM, PREVIEW_CHARS,
};
use serde_json::{json, Map, Value};

const BOT_CHAT: &str = "Bot Chat";

#[derive(Clone, Default)]
struct SessionRow {
    config: Map<String, Value>,
    read: bool,
}

#[derive(Default)]
struct TestStore {
    runs: Vec<CronRun>,
    lineage: HashMap<String, Vec<String>>,
    titles: HashMap<String, Result<Option<String>, String>>,
    tips: HashMap<String, String>,
    sessions: RefCell<HashMap<String, SessionRow>>,
}

impl TestStore {
    fn with_run(session_id: &str, execution_id: &str) -> Self {
        Self {
            runs: vec![CronRun {
                job_id: "j1".to_owned(),
                cron_execution_id: execution_id.to_owned(),
                session_id: session_id.to_owned(),
            }],
            ..Self::default()
        }
    }

    fn row(&self, session_id: &str) -> SessionRow {
        self.sessions
            .borrow()
            .get(session_id)
            .cloned()
            .unwrap_or_default()
    }
}

impl InboxStore for TestStore {
    fn list_cron_job_runs(&self, job_id: &str, limit: usize) -> Vec<CronRun> {
        self.runs
            .iter()
            .filter(|run| run.job_id == job_id)
            .take(limit)
            .cloned()
            .collect()
    }

    fn lineage_ids(&self, session_id: &str) -> Vec<String> {
        self.lineage.get(session_id).cloned().unwrap_or_default()
    }

    fn session_title(&self, session_id: &str) -> Result<Option<String>, String> {
        self.titles.get(session_id).cloned().unwrap_or(Ok(None))
    }

    fn patch_model_config_at_tip(&self, session_id: &str, marker: &CronInboxMarker) -> String {
        let tip = self
            .tips
            .get(session_id)
            .map(String::as_str)
            .unwrap_or(session_id)
            .to_owned();
        let value = serde_json::to_value(marker).expect("marker serializes");
        let mut sessions = self.sessions.borrow_mut();
        sessions
            .entry(tip.clone())
            .or_default()
            .config
            .insert(INBOX_MARKER.to_owned(), value);
        tip
    }

    fn set_read(&self, session_id: &str, read: bool) {
        self.sessions
            .borrow_mut()
            .entry(session_id.to_owned())
            .or_default()
            .read = read;
    }
}

#[test]
fn inbox_token_is_trimmed_and_case_insensitive() {
    assert!(is_inbox_token("inbox"));
    assert!(is_inbox_token("  INBOX  "));
    assert!(!is_inbox_token("local"));
    assert!(!is_inbox_token(""));
}

#[test]
fn script_only_jobs_refuse_every_inbox_path() {
    let expected = concat!(
        "deliver 'inbox' needs an agent run: a no_agent (script-only) job writes no run session ",
        "for the Inbox to file, so every fire would fail delivery. Use 'local', 'origin' or a ",
        "platform target instead."
    );
    assert_eq!(
        script_job_error(true, &[Some("inbox")]).as_deref(),
        Some(expected)
    );
    assert_eq!(
        script_job_error(true, &[Some("local,inbox")]).as_deref(),
        Some(expected)
    );
    assert_eq!(
        script_job_error(true, &[None, Some("origin"), Some(" InBox ")]).as_deref(),
        Some(expected)
    );
    assert_eq!(script_job_error(false, &[Some("inbox")]), None);
    assert_eq!(
        script_job_error(true, &[Some("local"), Some("origin")]),
        None
    );
}

#[test]
fn inbox_target_has_empty_chat_and_no_thread() {
    let target = inbox_target();
    assert_eq!(target.platform, INBOX_PLATFORM);
    assert_eq!(target.chat_id, "");
    assert_eq!(target.thread_id, None);
}

#[test]
fn default_deliver_uses_inbox_only_for_desktop_agent_jobs() {
    assert_eq!(
        default_deliver(Some("origin"), Some("gui"), Some(false)).as_deref(),
        Some("inbox")
    );
    assert_eq!(
        default_deliver(None, Some("gui"), Some(false)).as_deref(),
        Some("inbox")
    );
    assert_eq!(
        default_deliver(Some(""), Some("gui"), Some(false)).as_deref(),
        Some("inbox")
    );
    assert_eq!(
        default_deliver(Some("origin"), None, Some(false)).as_deref(),
        Some("origin")
    );
    assert_eq!(
        default_deliver(Some("origin"), Some("cli"), Some(false)).as_deref(),
        Some("origin")
    );
    assert_eq!(
        default_deliver(Some("origin"), Some("gui"), Some(true)).as_deref(),
        Some("origin")
    );
    assert_eq!(
        default_deliver(Some("origin"), Some("gui"), None).as_deref(),
        Some("origin")
    );
    assert_eq!(default_deliver(None, Some("gui"), None), None);
    assert_eq!(
        default_deliver(Some("telegram"), Some("gui"), Some(false)).as_deref(),
        Some("telegram")
    );
}

#[test]
fn run_session_matches_execution_id_inside_the_lookback() {
    let mut store = TestStore::default();
    for n in 0..20 {
        store.runs.push(CronRun {
            job_id: "j1".to_owned(),
            cron_execution_id: format!("other-{n}"),
            session_id: format!("other-{n}"),
        });
    }
    store.runs.push(CronRun {
        job_id: "j1".to_owned(),
        cron_execution_id: "fire-1".to_owned(),
        session_id: "run-1".to_owned(),
    });
    let job = InboxJob {
        id: "j1",
        name: None,
        execution_id: Some("fire-1"),
    };
    assert_eq!(run_session(&store, &job), None);
    store.runs.reverse();
    assert_eq!(run_session(&store, &job).as_deref(), Some("run-1"));

    let no_execution = InboxJob {
        execution_id: Some(""),
        ..job
    };
    assert_eq!(run_session(&store, &no_execution), None);
}

#[test]
fn target_for_uses_creating_chat_only_with_no_run_session() {
    let store = TestStore::with_run("run-1", "fire-1");
    let job = InboxJob {
        id: "j1",
        name: None,
        execution_id: Some("fire-1"),
    };
    assert_eq!(target_for(&store, &job, || None), Some(inbox_target()));

    let creating = || {
        Some(InboxTarget {
            platform: "local".to_owned(),
            chat_id: "local-chat-1".to_owned(),
            thread_id: None,
        })
    };
    let empty_store = TestStore::default();
    assert_eq!(
        target_for(&empty_store, &job, creating).map(|target| (target.platform, target.chat_id)),
        Some(("local".to_owned(), "local-chat-1".to_owned()))
    );

    let not_firing = InboxJob {
        execution_id: None,
        ..job
    };
    assert_eq!(
        target_for(&empty_store, &not_firing, creating),
        Some(inbox_target())
    );
}

#[test]
fn file_run_stamps_marker_at_live_tip_and_marks_it_unread() {
    let mut store = TestStore::with_run("root-1", "fire-1");
    store.tips.insert("root-1".to_owned(), "tip-1".to_owned());
    store.sessions.borrow_mut().insert(
        "tip-1".to_owned(),
        SessionRow {
            read: true,
            ..SessionRow::default()
        },
    );
    let job = InboxJob {
        id: "j1",
        name: Some("Brief"),
        execution_id: Some("fire-1"),
    };

    assert_eq!(
        file_run(
            &store,
            &job,
            "  final   response  preview ",
            1_700_000_000.0
        ),
        None
    );
    let tip = store.row("tip-1");
    assert!(!tip.read);
    let marker = &tip.config[INBOX_MARKER];
    assert_eq!(marker["job_id"], json!("j1"));
    assert_eq!(marker["job_name"], json!("Brief"));
    assert_eq!(marker["delivered_at"], json!(1_700_000_000.0));
    assert_eq!(marker["preview"], json!("final response preview"));
    assert!(store.row("root-1").config.is_empty());
}

#[test]
fn file_run_uses_job_id_and_bounds_the_preview() {
    let store = TestStore::with_run("s1", "fire-1");
    let job = InboxJob {
        id: "j1",
        name: Some(""),
        execution_id: Some("fire-1"),
    };
    let long = format!("first  {}", "word ".repeat(100));
    assert_eq!(file_run(&store, &job, &long, 1.0), None);

    let marker = &store.row("s1").config[INBOX_MARKER];
    assert_eq!(marker["job_name"], json!("j1"));
    let preview = marker["preview"].as_str().expect("preview is a string");
    assert_eq!(preview.chars().count(), PREVIEW_CHARS);
    assert!(preview.starts_with("first word"));
}

#[test]
fn file_run_without_a_run_session_returns_the_error() {
    let store = TestStore::default();
    let job = InboxJob {
        id: "j1",
        name: None,
        execution_id: Some("fire-1"),
    };
    assert_eq!(
        file_run(&store, &job, "x", 0.0).as_deref(),
        Some("inbox: this run has no session to file")
    );
}

#[test]
fn bot_chat_check_uses_lineage_and_fails_closed() {
    let mut store = TestStore::default();
    store
        .titles
        .insert("s1".to_owned(), Ok(Some("Other".to_owned())));
    store
        .titles
        .insert("root".to_owned(), Ok(Some(BOT_CHAT.to_owned())));
    store
        .lineage
        .insert("s1".to_owned(), vec!["root".to_owned()]);
    assert_eq!(in_bot_chat(&store, Some("s1"), BOT_CHAT), Some(true));
    assert_eq!(in_bot_chat(&store, Some("root"), BOT_CHAT), Some(true));
    assert_eq!(in_bot_chat(&store, Some("missing"), BOT_CHAT), Some(false));
    assert_eq!(in_bot_chat(&store, None, BOT_CHAT), Some(false));

    let mut unreadable = TestStore::default();
    unreadable
        .titles
        .insert("s2".to_owned(), Err("state.db locked".to_owned()));
    assert_eq!(in_bot_chat(&unreadable, Some("s2"), BOT_CHAT), None);
    assert_eq!(
        default_deliver(
            Some("origin"),
            Some("gui"),
            in_bot_chat(&unreadable, Some("s2"), BOT_CHAT),
        )
        .as_deref(),
        Some("origin")
    );
}
