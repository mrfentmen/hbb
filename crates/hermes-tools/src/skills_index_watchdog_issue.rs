//! Watchdog issue reporter, ported from
//! `scripts/ci/skills_index_watchdog_issue.py` @ a6d60ed.
//!
//! The freshness workflow probes the skills index and the plugin-catalog CORS
//! header each tick. Each watchdog owns a title prefix; when an open issue
//! already carries that prefix the reporter comments on it instead of opening
//! a new issue, so a stuck probe does not spam the tracker. The prefixes
//! differ so a catalog CORS report never lands on a skills-index issue.
//!
//! DOCUMENTED DIVERGENCES:
//! - Process execution stays with the caller: `argparse`, env reads
//!   (`GITHUB_REPOSITORY`, `STATUS`, `DETAIL`, `GH_TOKEN`), and the `gh`
//!   spawns are not ported. This module returns the exact argv
//!   ([`list_open_issues_argv`], [`action_argv`]) so tests assert the
//!   contract without spawning. The token never appears in argv upstream;
//!   the argv builders take no token, so that holds by construction.
//! - A failed `gh issue list` is a typed [`IssueListError`]; the caller maps
//!   it to "no open issue" to keep upstream's fail-open filing behavior
//!   (`list_open_issues` returns `[]` on nonzero exit).
//! - Title/body rendering is a single pass over the template: a `STATUS` or
//!   `DETAIL` value containing braces stays literal, matching Python
//!   `str.format` (which never rescans substituted values).

use chrono::{DateTime, Utc};
use std::fmt;

/// `gh` network timeout, seconds. Upstream `GH_TIMEOUT_SECONDS`.
pub const GH_TIMEOUT_SECONDS: u64 = 120;

/// One watchdog entry. Upstream `Watchdog` dataclass; `{repository}`,
/// `{status}`, and `{detail}` in the templates are probe fields.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Watchdog {
    pub title_prefix: &'static str,
    pub title_template: &'static str,
    pub body_template: &'static str,
}

/// `skills-index` watchdog: `/docs/api/skills-index.json` stale or degraded.
pub const SKILLS_INDEX: Watchdog = Watchdog {
    title_prefix: "[skills-index-watchdog]",
    title_template: "Skills index is stale or degraded ({status})",
    body_template: "Automated freshness probe failed.\n\n**Status:** `{status}`\n**Detail:** {detail}\n\nThe Hermes Marketplace and the CLI depend on `/docs/api/skills-index.json`.\nThe unified index is rebuilt by `.github/workflows/skills-index.yml` (cron 6/18 UTC)\nand `.github/workflows/deploy-site.yml` (on every push affecting website/skills).\nIf this issue keeps reopening, check the latest runs:\n\n- https://github.com/{repository}/actions/workflows/skills-index.yml\n- https://github.com/{repository}/actions/workflows/deploy-site.yml\n\nThis issue was opened by `.github/workflows/skills-index-freshness.yml`. Close it once the underlying problem is fixed; the next probe will reopen if it's still broken.",
};

/// `plugin-catalog-cors` watchdog: Desktop cannot fetch the plugin catalog.
pub const PLUGIN_CATALOG_CORS: Watchdog = Watchdog {
    title_prefix: "[plugin-catalog-cors-watchdog]",
    title_template: "Desktop cannot read the plugin catalog ({status})",
    body_template: "Hermes Desktop cannot read the plugin catalog.\n\n**Status:** `{status}`\n**Detail:** {detail}\n\nDesktop's `hermes://plugin/install?catalog=` links fetch `/docs/api/plugins.json` cross-origin.\nA browser rejects that fetch when any response in the redirect chain, including the docs host's\nredirect to GitHub Pages, lacks `Access-Control-Allow-Origin`. Every catalog install link then\nshows \"Could not load the Hermes plugin catalog\". Background: #136483.\n\nThis issue was opened by `.github/workflows/skills-index-freshness.yml` (job `check-catalog-cors`). Close it once the header is back; the next probe will reopen it if it's still broken.",
};

/// Watchdog names in upstream `argparse` choice order (`sorted(WATCHDOGS)`).
pub const WATCHDOG_NAMES: [&str; 2] = ["plugin-catalog-cors", "skills-index"];

/// Look up a watchdog by CLI name. Upstream `WATCHDOGS[args.watchdog]`.
pub fn watchdog(name: &str) -> Option<&'static Watchdog> {
    match name {
        "skills-index" => Some(&SKILLS_INDEX),
        "plugin-catalog-cors" => Some(&PLUGIN_CATALOG_CORS),
        _ => None,
    }
}

/// One row of `gh issue list --json number,title`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenIssue {
    pub number: u64,
    pub title: String,
}

/// Typed failure to decode `gh issue list` output.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IssueListError {
    /// Stdout is not JSON.
    InvalidJson(String),
    /// Decoded JSON is not a list.
    NotAList,
    /// Entry `index` lacks a numeric `number` or string `title`.
    BadEntry(usize),
}

impl fmt::Display for IssueListError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidJson(e) => write!(f, "watchdog issue list is not valid JSON: {e}"),
            Self::NotAList => write!(f, "watchdog issue list is not a JSON array"),
            Self::BadEntry(i) => write!(f, "watchdog issue list entry {i} has no number/title"),
        }
    }
}

impl std::error::Error for IssueListError {}

/// Decode `gh issue list --json number,title` stdout.
pub fn parse_issue_list(json: &str) -> Result<Vec<OpenIssue>, IssueListError> {
    let value: serde_json::Value =
        serde_json::from_str(json).map_err(|e| IssueListError::InvalidJson(e.to_string()))?;
    let items = value.as_array().ok_or(IssueListError::NotAList)?;
    items
        .iter()
        .enumerate()
        .map(|(index, item)| {
            let number = item.get("number").and_then(|n| n.as_u64()).ok_or(IssueListError::BadEntry(index))?;
            let title = item
                .get("title")
                .and_then(|t| t.as_str())
                .ok_or(IssueListError::BadEntry(index))?;
            Ok(OpenIssue { number, title: title.to_string() })
        })
        .collect()
}

/// First listed issue whose title starts with the prefix (`gh --search`
/// also matches mid-title, so the prefix check runs client-side).
/// Upstream `find_open_issue`.
pub fn find_open_issue(issues: &[OpenIssue], title_prefix: &str) -> Option<u64> {
    issues.iter().find(|issue| issue.title.starts_with(title_prefix)).map(|issue| issue.number)
}

/// Substitute `{repository}`/`{status}`/`{detail}` in one pass over the
/// template; unknown `{braces}` pass through untouched.
fn render_template(template: &str, repository: &str, status: &str, detail: &str) -> String {
    let mut out = String::with_capacity(template.len() + repository.len() + status.len() + detail.len());
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        let after = &rest[open + 1..];
        let replacement = match after.find('}') {
            Some(close) => match &after[..close] {
                "repository" => Some(repository),
                "status" => Some(status),
                "detail" => Some(detail),
                _ => None,
            }
            .map(|value| (close, value)),
            None => None,
        };
        match replacement {
            Some((close, value)) => {
                out.push_str(&rest[..open]);
                out.push_str(value);
                rest = &after[close + 1..];
            }
            None => {
                out.push_str(&rest[..=open]);
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// Render the `gh issue create --title` value.
pub fn render_title(watchdog: &Watchdog, status: &str) -> String {
    render_template(watchdog.title_template, "", status, "")
}

/// Render the `gh issue create --body` value.
pub fn render_body(watchdog: &Watchdog, repository: &str, status: &str, detail: &str) -> String {
    render_template(watchdog.body_template, repository, status, detail)
}

/// The `gh` invocation reporting this failure. Upstream `plan_commands`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WatchdogAction {
    /// Comment on the existing prefixed issue.
    Comment {
        issue_number: u64,
        repository: String,
        body: String,
    },
    /// Open a new prefixed issue.
    Create {
        repository: String,
        title: String,
        body: String,
    },
}

/// Log line plus action. Upstream `plan_commands` return.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlannedReport {
    pub message: String,
    pub action: WatchdogAction,
}

/// Choose between commenting and creating. Upstream `plan_commands`.
pub fn plan_commands(
    watchdog: &Watchdog,
    existing: Option<u64>,
    repository: &str,
    status: &str,
    detail: &str,
    now: DateTime<Utc>,
) -> PlannedReport {
    match existing {
        Some(number) => {
            let stamp = now.format("%Y-%m-%dT%H:%M:%SZ").to_string();
            PlannedReport {
                message: format!("Appending to existing issue #{number}"),
                action: WatchdogAction::Comment {
                    issue_number: number,
                    repository: repository.to_string(),
                    body: format!("Probe still failing at {stamp}: `{status}` — {detail}"),
                },
            }
        }
        None => PlannedReport {
            message: "Opening new watchdog issue".to_string(),
            action: WatchdogAction::Create {
                repository: repository.to_string(),
                title: format!("{} {}", watchdog.title_prefix, render_title(watchdog, status)),
                body: render_body(watchdog, repository, status, detail),
            },
        },
    }
}

/// Exact `gh issue list` argv probing for an open prefixed issue.
/// Upstream `list_open_issues`.
pub fn list_open_issues_argv(repository: &str, title_prefix: &str) -> Vec<String> {
    vec![
        "gh".to_string(),
        "issue".to_string(),
        "list".to_string(),
        "--repo".to_string(),
        repository.to_string(),
        "--state".to_string(),
        "open".to_string(),
        "--search".to_string(),
        format!("in:title \"{title_prefix}\""),
        "--json".to_string(),
        "number,title".to_string(),
    ]
}

/// Exact `gh` argv for a planned report. Upstream `plan_commands` argv.
pub fn action_argv(action: &WatchdogAction) -> Vec<String> {
    match action {
        WatchdogAction::Comment { issue_number, repository, body } => vec![
            "gh".to_string(),
            "issue".to_string(),
            "comment".to_string(),
            issue_number.to_string(),
            "--repo".to_string(),
            repository.clone(),
            "--body".to_string(),
            body.clone(),
        ],
        WatchdogAction::Create { repository, title, body } => vec![
            "gh".to_string(),
            "issue".to_string(),
            "create".to_string(),
            "--repo".to_string(),
            repository.clone(),
            "--title".to_string(),
            title.clone(),
            "--body".to_string(),
            body.clone(),
        ],
    }
}
