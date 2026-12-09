//! Curated catalog of starter cron-job suggestions.
//!
//! PARITY: `cron/suggestion_catalog.py` @ a6d60ed and
//! `tests/cron/test_suggestions.py::TestCatalog`.
//!
//! These are ready-to-run `create_job` specs offered as suggestions; nothing
//! here schedules a job. Acceptance and dedup live in the suggestion store the
//! caller injects through [`seed_catalog_suggestions`]. Re-seeding is safe:
//! the store latches each `dedup_key` (pending, accepted, or dismissed) and
//! caps the pending list, so a refused record is simply absent from the result.
//!
//! Divergence: upstream derives the classifier script path from its own
//! `__file__`; a Rust crate has no module file at runtime, so
//! [`classify_items_script_path`] takes the installed cron module directory.
//! The catalog prompts deliberately name the module (`python3 -m
//! cron.scripts.classify_items`), never an absolute install path.

use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use serde_json::{json, Map, Value};

/// `job_spec` passed to `create_job` on acceptance.
pub type JobSpec = Map<String, Value>;

/// A curated starter automation (`CatalogEntry`).
#[derive(Debug, Clone, PartialEq)]
pub struct CatalogEntry {
    /// Stable dedup key; never re-offered once decided on.
    pub key: String,
    pub title: String,
    pub description: String,
    pub job_spec: JobSpec,
}

/// The four built-in suggestions, in offer order (`CATALOG`).
pub static CATALOG: LazyLock<Vec<CatalogEntry>> = LazyLock::new(|| {
    vec![
        CatalogEntry {
            key: "catalog:daily-briefing".to_owned(),
            title: "Daily briefing".to_owned(),
            description: concat!(
                "Every morning at 8am, a short briefing: today's calendar, ",
                "weather, and anything urgent waiting on you.",
            )
            .to_owned(),
            job_spec: json!({
                "prompt": concat!(
                    "Produce a concise morning briefing for the user: today's ",
                    "calendar events, the local weather, and any urgent items ",
                    "(unread important email, due tasks). Keep it short and ",
                    "scannable. If you have no connected data sources, give a brief ",
                    "general good-morning with the date and offer to connect ",
                    "calendar/email.",
                ),
                "schedule": "0 8 * * *",
                "name": "Daily briefing",
                "deliver": "origin",
            })
            .as_object()
            .unwrap()
            .clone(),
        },
        CatalogEntry {
            key: "catalog:important-mail-monitor".to_owned(),
            title: "Important-mail monitor".to_owned(),
            description: concat!(
                "Check your inbox periodically and ping you ONLY about mail ",
                "that actually needs attention — never the newsletters.",
            )
            .to_owned(),
            job_spec: json!({
                "prompt": concat!(
                    "Check the user's inbox for new messages since the last run. ",
                    "For each candidate, judge urgency against this rule: surface ",
                    "only mail that needs a reply today, is from a manager/family ",
                    "member, or mentions a deadline. Pipe candidates through the ",
                    "urgency classifier (run `python3 -m cron.scripts.classify_items ",
                    "--threshold 7 --criteria ...` from the hermes-agent install — ",
                    "resolve the script path at run time, do not assume a fixed ",
                    "location) and deliver ONLY what it returns. If nothing ",
                    "clears the bar, respond with [SILENT] so the user is not ",
                    "pinged. Requires a connected mail source; if none is ",
                    "configured, explain how to connect one and then stop.",
                ),
                "schedule": "every 30m",
                "name": "Important-mail monitor",
                "deliver": "origin",
            })
            .as_object()
            .unwrap()
            .clone(),
        },
        CatalogEntry {
            key: "catalog:weekly-review".to_owned(),
            title: "Weekly review".to_owned(),
            description: concat!(
                "Every Sunday evening, a recap of the week: what got done, ",
                "what's still open, and what's coming up next week.",
            )
            .to_owned(),
            job_spec: json!({
                "prompt": concat!(
                    "Produce a weekly review for the user: summarize what was ",
                    "accomplished this week, list still-open items, and preview ",
                    "next week's calendar. Pull from whatever sources are connected ",
                    "(calendar, task tools, recent conversations). Keep it tight.",
                ),
                "schedule": "0 18 * * 0",
                "name": "Weekly review",
                "deliver": "origin",
            })
            .as_object()
            .unwrap()
            .clone(),
        },
        CatalogEntry {
            key: "catalog:standup-reminder".to_owned(),
            title: "Workday start reminder".to_owned(),
            description: concat!(
                "A weekday nudge at 9am with your day's agenda and top ",
                "priorities, so you start focused.",
            )
            .to_owned(),
            job_spec: json!({
                "prompt": concat!(
                    "Give the user a brief weekday start-of-day nudge: their ",
                    "calendar for today and the 1-3 highest-priority things to ",
                    "focus on, inferred from recent context and any task tools. ",
                    "Encouraging, short, one message.",
                ),
                "schedule": "0 9 * * 1-5",
                "name": "Workday start reminder",
                "deliver": "origin",
            })
            .as_object()
            .unwrap()
            .clone(),
        },
    ]
});

/// One call to the injected suggestion-store seam (`add_suggestion`).
#[derive(Debug, Clone, PartialEq)]
pub struct SuggestionRequest {
    pub title: String,
    pub description: String,
    pub source: String,
    pub job_spec: JobSpec,
    pub dedup_key: String,
}

/// Absolute path to the urgency classifier script shipped with cron.
pub fn classify_items_script_path(module_dir: &Path) -> PathBuf {
    let resolved = module_dir
        .canonicalize()
        .unwrap_or_else(|_| module_dir.to_path_buf());
    resolved.join("scripts").join("classify_items.py")
}

/// Register catalog entries as pending suggestions. `keys` restricts to the
/// named dedup keys; omit it to seed all. A store that returns `None` (already
/// latched or pending backlog full) is skipped and seeding continues.
pub fn seed_catalog_suggestions<F>(add_fn: F, keys: Option<&[&str]>) -> Vec<Value>
where
    F: Fn(&SuggestionRequest) -> Option<Value>,
{
    let mut created = Vec::new();
    for entry in CATALOG.iter() {
        if keys.is_some_and(|wanted| !wanted.contains(&entry.key.as_str())) {
            continue;
        }
        let request = SuggestionRequest {
            title: entry.title.clone(),
            description: entry.description.clone(),
            source: "catalog".to_owned(),
            job_spec: entry.job_spec.clone(),
            dedup_key: entry.key.clone(),
        };
        if let Some(record) = add_fn(&request) {
            created.push(record);
        }
    }
    created
}
