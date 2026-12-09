//! Fail a PR whose branch shares no ancestor with `origin/main`.
//!
//! PARITY: scripts/ci/check_common_ancestor.py @ a6d60ed (140 LOC, ported 1:1).
//!
//! The PR head is `$_HERMES_PR_HEAD_SHA` (`github.event.pull_request.head.sha`),
//! never `HEAD`: a pull_request checkout is the synthetic `refs/pull/N/merge`
//! commit, whose first parent is main's tip, so `merge-base origin/main HEAD`
//! always succeeds there. Only when the variable is unset (a local run) is
//! `HEAD` the head; set but empty or unresolvable fails closed.
//!
//! Exit codes: 0 = common ancestor found and no foreign root, 1 = unrelated
//! histories or the PR head could not be resolved.
//!
//! DOCUMENTED DIVERGENCES:
//! - Python's `subprocess.run(..., timeout=120)` raising `TimeoutExpired` maps
//!   to a non-zero git result here (fail-closed); the observable contract is
//!   identical: no merge base / no root list / no head means exit 1.
//! - Python `publish` raises `KeyError` when `GITHUB_OUTPUT`/`RUNNER_TEMP` are
//!   missing; here missing env means that sink is skipped so `run` stays
//!   usable locally. CI sets both, so the published bytes match.
//! - `serde_json` emits UTF-8 where Python `ensure_ascii=True` escapes
//!   non-ASCII; every string this check publishes is ASCII (SHAs, fixed
//!   titles), so the bytes match.

use std::env;
use std::fs;
use std::io::Write as _;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Review-status artifact this check publishes.
pub const ARTIFACT: &str = "history-check";

/// Per-git-call timeout, mirroring upstream `GIT_TIMEOUT = 120`.
pub const GIT_TIMEOUT_SECS: u64 = 120;

/// Number of resolve attempts, mirroring upstream `FETCH_ATTEMPTS = 3`.
pub const FETCH_ATTEMPTS: u32 = 3;

/// Recovery steps printed in the failure body and the `how_to_fix` block.
pub const REBASE_STEPS: &str = "git fetch origin main\ngit checkout -b fix-branch origin/main\n# re-apply your changes (cherry-pick, copy files, etc.)\ngit push -f origin fix-branch";

/// Human explanation printed after `::error::`, built from [`REBASE_STEPS`]
/// exactly like upstream `EXPLANATION`.
pub const EXPLANATION: &str = "Your branch's history is disconnected from main.  Common causes:\n  - the branch was created with 'git checkout --orphan'\n  - '.git/' was re-initialized at some point during the work\n  - the branch was force-pushed from an unrelated repository\n\nMerging an unrelated-history PR grafts a parent-less root commit\ninto main and collapses git blame for every file in that snapshot.\nReference: PR #25045 caused this and re-rooted blame on ~1500\nfiles to a single orphan commit.\n\nTo fix, rebase your changes onto current main:\n  git fetch origin main\n  git checkout -b fix-branch origin/main\n  # re-apply your changes (cherry-pick, copy files, etc.)\n  git push -f origin fix-branch";

const UNRELATED_SOURCE: &str = "unrelated histories";

/// The `how_to_fix` block attached to every failure status.
pub fn how_to_fix_block() -> String {
    format!("Rebase your changes onto current main:\n```\n{REBASE_STEPS}\n```\n")
}

/// Raw requested ref: env unset means `HEAD`; otherwise the trimmed value.
pub fn requested_sha(env_value: Option<&str>) -> String {
    match env_value {
        None => "HEAD".to_string(),
        Some(value) => value.trim().to_string(),
    }
}

/// Empty or option-like (`-...`) requests can never resolve; fail closed.
pub fn is_unresolvable_request(sha: &str) -> bool {
    sha.is_empty() || sha.starts_with('-')
}

/// One `action_required` review-status entry, mirroring
/// `scripts/ci/review_status.py`. `detail=None` omits the key.
pub fn action_required(
    source: &str,
    title: &str,
    summary: &str,
    how_to_fix: &str,
    detail: Option<&str>,
) -> serde_json::Value {
    let mut result = serde_json::Map::new();
    result.insert(
        "kind".to_string(),
        serde_json::Value::String("action_required".to_string()),
    );
    result.insert(
        "title".to_string(),
        serde_json::Value::String(title.to_string()),
    );
    result.insert(
        "summary".to_string(),
        serde_json::Value::String(summary.to_string()),
    );
    if let Some(detail) = detail {
        result.insert(
            "detail".to_string(),
            serde_json::Value::String(detail.to_string()),
        );
    }
    result.insert(
        "how_to_fix".to_string(),
        serde_json::Value::String(how_to_fix.to_string()),
    );
    serde_json::Value::Array(vec![serde_json::Value::Object({
        let mut entry = serde_json::Map::new();
        entry.insert(
            "source".to_string(),
            serde_json::Value::String(source.to_string()),
        );
        entry.insert(
            "results".to_string(),
            serde_json::Value::Array(vec![serde_json::Value::Object(result)]),
        );
        entry
    })])
}

/// The `review_status=<json>` line, compact separators like upstream.
pub fn status_line(status: &serde_json::Value) -> String {
    format!(
        "review_status={}\n",
        serde_json::to_string(status).unwrap_or_else(|_| "[]".to_string())
    )
}

/// Append the status to `$GITHUB_OUTPUT` and write the artifact file under
/// `$RUNNER_TEMP/review-status/<artifact>/review-status.json`.
/// Missing env sinks are skipped (see divergences).
pub fn publish(status: &serde_json::Value, artifact: Option<&str>) -> std::io::Result<()> {
    let line = status_line(status);
    if let Ok(path) = env::var("GITHUB_OUTPUT") {
        if !path.is_empty() {
            let mut file = fs::OpenOptions::new().create(true).append(true).open(path)?;
            file.write_all(line.as_bytes())?;
        }
    }
    if let Some(artifact) = artifact {
        if let Ok(runner) = env::var("RUNNER_TEMP") {
            if !runner.is_empty() {
                let dir = Path::new(&runner).join("review-status").join(artifact);
                fs::create_dir_all(&dir)?;
                fs::write(dir.join("review-status.json"), line.as_bytes())?;
            }
        }
    }
    Ok(())
}

/// Failure payload: title, summary, and detail for `_fail`-equivalent paths.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    pub title: &'static str,
    pub summary: &'static str,
    pub detail: String,
}

impl Failure {
    fn status(&self) -> serde_json::Value {
        action_required(
            UNRELATED_SOURCE,
            self.title,
            self.summary,
            &how_to_fix_block(),
            Some(self.detail.as_str()),
        )
    }
}

/// Pure outcome of the history check, testable without git.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HistoryOutcome {
    /// The head itself could not be resolved.
    HeadUnavailable { requested: String },
    /// A merge-base / root-list / foreign-root failure.
    Failed(Failure),
    /// Common ancestor with no foreign root.
    Ok { base: String },
}

impl HistoryOutcome {
    pub fn exit_code(&self) -> i32 {
        match self {
            HistoryOutcome::Ok { .. } => 0,
            _ => 1,
        }
    }
}

/// Pure decision matching upstream `main`'s branch order.
/// `head` empty means unresolvable; `base` empty means no common ancestor;
/// `roots=None` means the root list failed; non-empty roots are foreign.
pub fn decide(
    head: &str,
    requested_raw: &str,
    base: &str,
    roots: Option<&[String]>,
) -> HistoryOutcome {
    if head.is_empty() {
        return HistoryOutcome::HeadUnavailable {
            requested: requested_raw.to_string(),
        };
    }
    if base.is_empty() {
        return HistoryOutcome::Failed(Failure {
            title: "Unrelated histories",
            summary: "This PR has no common ancestor with main.",
            detail: String::new(),
        });
    }
    match roots {
        None => HistoryOutcome::Failed(Failure {
            title: "Unrelated histories",
            summary: "Could not list the root commits of this PR.",
            detail: String::new(),
        }),
        Some(roots) if !roots.is_empty() => HistoryOutcome::Failed(Failure {
            title: "Unrelated history merged into this PR",
            summary: "This PR brings in a root commit that is not part of main's history.",
            detail: roots.join("\n"),
        }),
        _ => HistoryOutcome::Ok {
            base: base.to_string(),
        },
    }
}

/// Status to publish for an outcome (`[]` on success).
pub fn status_for(outcome: &HistoryOutcome) -> serde_json::Value {
    match outcome {
        HistoryOutcome::Ok { .. } => serde_json::Value::Array(Vec::new()),
        HistoryOutcome::HeadUnavailable { requested } => action_required(
            UNRELATED_SOURCE,
            "PR head unavailable",
            &format!("The history check could not resolve the PR head '{requested}'."),
            "Re-run the job; the check cannot pass without the PR head.",
            Some(""),
        ),
        HistoryOutcome::Failed(failure) => failure.status(),
    }
}

fn run_git_in(dir: &Path, args: &[&str]) -> (i32, String) {
    let mut command = Command::new("git");
    command
        .args(args)
        .current_dir(dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(_) => return (-1, String::new()),
    };
    let deadline = Instant::now() + Duration::from_secs(GIT_TIMEOUT_SECS);
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return (-1, String::new());
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                return (-1, String::new());
            }
        }
    };
    let mut stdout = String::new();
    if let Some(mut out) = child.stdout.take() {
        use std::io::Read as _;
        let _ = out.read_to_string(&mut stdout);
    }
    (status.code().unwrap_or(-1), stdout)
}

/// `git cat-file -e <sha>^{commit}` success in `dir`.
pub fn has_commit_in(dir: &Path, sha: &str) -> bool {
    run_git_in(dir, &["cat-file", "-e", &format!("{sha}^{{commit}}")]).0 == 0
}

/// `git cat-file -e <sha>^{commit}` success in the current directory.
pub fn has_commit(sha: &str) -> bool {
    has_commit_in(Path::new("."), sha)
}

/// The PR head commit, fetching the checkout when it lacks it.
/// `""` when the request is empty/option-like or cannot be resolved.
pub fn pr_head_in(dir: &Path) -> String {
    let sha = requested_sha(env::var("_HERMES_PR_HEAD_SHA").ok().as_deref());
    if is_unresolvable_request(&sha) {
        return String::new();
    }
    for attempt in 0..FETCH_ATTEMPTS {
        if has_commit_in(dir, &sha) {
            break;
        }
        if attempt > 0 {
            std::thread::sleep(Duration::from_secs(2));
        }
        let _ = run_git_in(dir, &["fetch", "--no-tags", "origin", sha.as_str()]);
    }
    let (code, out) = run_git_in(
        dir,
        &[
            "rev-parse",
            "--verify",
            "--quiet",
            &format!("{sha}^{{commit}}"),
        ],
    );
    if code == 0 {
        out.trim().to_string()
    } else {
        String::new()
    }
}

/// The PR head commit in the current directory.
pub fn pr_head() -> String {
    pr_head_in(Path::new("."))
}

/// Merge base of `origin/main` and `head` in `dir`, or `""` when none.
pub fn merge_base_in(dir: &Path, head: &str) -> String {
    let (code, out) = run_git_in(dir, &["merge-base", "origin/main", head]);
    if code == 0 {
        out.trim().to_string()
    } else {
        String::new()
    }
}

/// Merge base of `origin/main` and `head`, or `""` when none.
pub fn merge_base(head: &str) -> String {
    merge_base_in(Path::new("."), head)
}

/// Root commits of `head` missing from `origin/main`'s history;
/// `None` when git cannot list them.
pub fn foreign_roots_in(dir: &Path, head: &str) -> Option<Vec<String>> {
    let (code, out) = run_git_in(dir, &["rev-list", "--max-parents=0", head]);
    if code != 0 {
        return None;
    }
    let mut foreign = Vec::new();
    for root in out.split_whitespace() {
        let (ancestor_code, _) =
            run_git_in(dir, &["merge-base", "--is-ancestor", root, "origin/main"]);
        if ancestor_code != 0 {
            foreign.push(root.to_string());
        }
    }
    Some(foreign)
}

/// Root commits of `head` missing from `origin/main`'s history.
pub fn foreign_roots(head: &str) -> Option<Vec<String>> {
    foreign_roots_in(Path::new("."), head)
}

/// Run the check: resolve the head, require a merge base with `origin/main`,
/// reject foreign roots, publish `history-check`, and print the
/// `::error::`/`::notice::` line. Returns the process exit code.
pub fn run() -> i32 {
    let cwd = Path::new(".");
    let requested_raw = env::var("_HERMES_PR_HEAD_SHA").unwrap_or_else(|_| "HEAD".to_string());
    let head = pr_head_in(cwd);
    if head.is_empty() {
        let outcome = HistoryOutcome::HeadUnavailable {
            requested: requested_raw.clone(),
        };
        let _ = publish(&status_for(&outcome), Some(ARTIFACT));
        println!("::error::Could not resolve the PR head '{requested_raw}'; the history check cannot run.");
        return 1;
    }
    let base = merge_base_in(cwd, &head);
    if base.is_empty() {
        return fail(
            "Unrelated histories",
            "This PR has no common ancestor with main.",
            "",
        );
    }
    match foreign_roots_in(cwd, &head) {
        None => fail(
            "Unrelated histories",
            "Could not list the root commits of this PR.",
            "",
        ),
        Some(roots) if !roots.is_empty() => fail(
            "Unrelated history merged into this PR",
            "This PR brings in a root commit that is not part of main's history.",
            &roots.join("\n"),
        ),
        _ => {
            let _ = publish(&serde_json::Value::Array(Vec::new()), Some(ARTIFACT));
            println!("::notice::Common ancestor with main: {base}");
            0
        }
    }
}

fn fail(title: &'static str, summary: &'static str, detail: &str) -> i32 {
    let failure = Failure {
        title,
        summary,
        detail: detail.to_string(),
    };
    let _ = publish(&failure.status(), Some(ARTIFACT));
    println!();
    println!("::error::{summary}");
    println!();
    println!("{EXPLANATION}");
    1
}
