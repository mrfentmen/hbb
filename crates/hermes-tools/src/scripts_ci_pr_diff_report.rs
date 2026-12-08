//! PR advisory diff report, ported from `scripts/ci/pr_diff_report.py` @ a6d60ed
//! (87 LOC).
//!
//! PARITY: upstream diffs the PR from the merge base with `origin/$BASE_REF`
//! (never the base tip), writes one report per kind under `$RUNNER_TEMP`
//! (`prompt-surface.md`, `lockfile-diff.md`), appends `changed=true|false` to
//! `$GITHUB_OUTPUT`, appends the report under its heading to
//! `$GITHUB_STEP_SUMMARY` when non-empty, and truncates an empty lockfile
//! report to zero bytes. `prompt-surface` diffs the committed
//! `tests/fixtures/prompt_surface` snapshot (extracted from the merge base
//! when the base has one) via `prompt_surface.py diff`; `lockfile` prints the
//! merge base and runs `lockfile_diff.py --base <sha> --head HEAD`.
//! Upstream has no direct unit test; the contract is the module docstring plus
//! `.github/workflows/repo-guards.yml` (prompt-diff/lockfile-diff steps,
//! `CHANGED` consumed by `review_status.py emit`) and the sibling scripts'
//! CLIs (`prompt_surface.py diff <base> <head> --output`, `lockfile_diff.py
//! --base --head --output`).
//!
//! DOCUMENTED DIVERGENCES:
//! - Upstream enforces a 120s `subprocess` timeout per git call and 600s per
//!   report call; here git/python run without an inner timeout (the CI job's
//!   `timeout-minutes` bounds them instead).
//! - Upstream re-execs the sibling scripts with `sys.executable`; here the
//!   `python3` on `PATH` is used (CI runs `python3` either way).
//! - Upstream `argparse` exits 2 on a bad kind and `KeyError`s on missing
//!   env; here [`parse_kind`] returns [`ReportFailure::Usage`] and env is read
//!   through [`load_env_paths`].

use std::fmt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Snapshot path diffed by the `prompt-surface` report, cwd-relative.
pub const PROMPT_SURFACE_SNAPSHOT: &str = "tests/fixtures/prompt_surface";
/// `$RUNNER_TEMP` file for the `prompt-surface` kind.
pub const PROMPT_SURFACE_REPORT: &str = "prompt-surface.md";
/// `$RUNNER_TEMP` file for the `lockfile` kind.
pub const LOCKFILE_REPORT: &str = "lockfile-diff.md";
/// Step-summary heading for the `prompt-surface` kind.
pub const PROMPT_SURFACE_HEADING: &str = "## Prompt surface";
/// Step-summary heading for the `lockfile` kind.
pub const LOCKFILE_HEADING: &str = "## JS lockfile semantic diff";
/// `git merge-base` ref for a PR head.
pub const HEAD_REF: &str = "HEAD";

/// The two report kinds (`REPORTS` keys).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReportKind {
    PromptSurface,
    Lockfile,
}

impl ReportKind {
    /// CLI spelling (`prompt-surface` / `lockfile`).
    pub fn as_str(self) -> &'static str {
        match self {
            Self::PromptSurface => "prompt-surface",
            Self::Lockfile => "lockfile",
        }
    }

    /// `$RUNNER_TEMP` file name (`REPORTS` value).
    pub fn report_filename(self) -> &'static str {
        match self {
            Self::PromptSurface => PROMPT_SURFACE_REPORT,
            Self::Lockfile => LOCKFILE_REPORT,
        }
    }

    /// Step-summary heading (`HEADINGS` value).
    pub fn heading(self) -> &'static str {
        match self {
            Self::PromptSurface => PROMPT_SURFACE_HEADING,
            Self::Lockfile => LOCKFILE_HEADING,
        }
    }
}

/// Failure modes: bad input/env ([`ReportFailure::Usage`]), filesystem
/// trouble ([`ReportFailure::Io`]), a child that would not start
/// ([`ReportFailure::Spawn`]), or a child that exited nonzero, which upstream
/// `main` returns as its exit code ([`ReportFailure::Exit`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReportFailure {
    Usage(String),
    Io(String),
    Spawn(String),
    Exit(i32),
}

impl fmt::Display for ReportFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Usage(message) | Self::Io(message) | Self::Spawn(message) => {
                f.write_str(message)
            }
            Self::Exit(code) => write!(f, "command exited with status {code}"),
        }
    }
}

impl std::error::Error for ReportFailure {}

/// Upstream `choices=sorted(REPORTS)`: `lockfile`, `prompt-surface`.
pub fn all_kinds() -> [&'static str; 2] {
    ["lockfile", "prompt-surface"]
}

/// Upstream `parser.add_argument("kind", choices=sorted(REPORTS))`.
pub fn parse_kind(raw: &str) -> Result<ReportKind, ReportFailure> {
    match raw {
        "prompt-surface" => Ok(ReportKind::PromptSurface),
        "lockfile" => Ok(ReportKind::Lockfile),
        _ => Err(ReportFailure::Usage(format!(
            "invalid choice: '{raw}' (choose from 'lockfile', 'prompt-surface')"
        ))),
    }
}

/// Upstream `report = Path(os.environ["RUNNER_TEMP"], REPORTS[args.kind])`.
pub fn report_path(runner_temp: &Path, kind: ReportKind) -> PathBuf {
    runner_temp.join(kind.report_filename())
}

/// Upstream `merge_base()`: `git merge-base origin/$BASE_REF HEAD`, stripped.
pub fn merge_base_argv(base_ref: &str) -> Vec<String> {
    vec![
        "merge-base".to_string(),
        format!("origin/{base_ref}"),
        HEAD_REF.to_string(),
    ]
}

/// Upstream `os.environ['BASE_REF']`: missing means the run cannot proceed.
pub fn load_base_ref() -> Result<String, ReportFailure> {
    std::env::var("BASE_REF")
        .map_err(|_| ReportFailure::Usage("BASE_REF is not set".to_string()))
}

/// Env paths upstream reads: `$RUNNER_TEMP`, `$GITHUB_OUTPUT`,
/// `$GITHUB_STEP_SUMMARY`.
pub fn load_env_paths() -> Result<(PathBuf, PathBuf, PathBuf), ReportFailure> {
    let get = |name: &str| {
        std::env::var(name)
            .map(PathBuf::from)
            .map_err(|_| ReportFailure::Usage(format!("{name} is not set")))
    };
    Ok((get("RUNNER_TEMP")?, get("GITHUB_OUTPUT")?, get("GITHUB_STEP_SUMMARY")?))
}

fn run_git(args: &[String]) -> Result<Vec<u8>, ReportFailure> {
    let output = Command::new("git")
        .args(args)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| ReportFailure::Spawn(format!("git {args:?}: {e}")))?;
    if !output.status.success() {
        return Err(ReportFailure::Exit(output.status.code().unwrap_or(1)));
    }
    Ok(output.stdout)
}

/// Run `git merge-base` and strip stdout, like upstream `merge_base()`.
pub fn merge_base(base_ref: &str) -> Result<String, ReportFailure> {
    let argv = merge_base_argv(base_ref);
    let stdout = run_git(&argv)?;
    Ok(String::from_utf8_lossy(&stdout).trim().to_string())
}

/// Upstream `git cat-file -e <sha>:tests/fixtures/prompt_surface` probe: a
/// base without the snapshot leaves the destination absent.
pub fn cat_file_probe_argv(base_sha: &str) -> Vec<String> {
    vec![
        "cat-file".to_string(),
        "-e".to_string(),
        format!("{base_sha}:{PROMPT_SURFACE_SNAPSHOT}"),
    ]
}

/// Upstream `git archive <sha> tests/fixtures/prompt_surface`.
pub fn archive_argv(base_sha: &str) -> Vec<String> {
    vec![
        "archive".to_string(),
        base_sha.to_string(),
        PROMPT_SURFACE_SNAPSHOT.to_string(),
    ]
}

/// Upstream `tar -x -C <destination>` reading the archive on stdin.
pub fn tar_extract_argv(destination: &Path) -> Vec<String> {
    vec![
        "-x".to_string(),
        "-C".to_string(),
        destination.to_string_lossy().into_owned(),
    ]
}

/// True when the merge base commits the prompt-surface snapshot.
pub fn snapshot_present(base_sha: &str) -> Result<bool, ReportFailure> {
    let argv = cat_file_probe_argv(base_sha);
    let status = Command::new("git")
        .args(&argv)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::null())
        .status()
        .map_err(|e| ReportFailure::Spawn(format!("git {argv:?}: {e}")))?;
    Ok(status.success())
}

/// Upstream `extract_base_snapshot()`: make the destination, return `false`
/// when the base has no snapshot, else unpack `git archive` via `tar`.
/// Returns true when a snapshot was extracted.
pub fn extract_base_snapshot(base_sha: &str, destination: &Path) -> Result<bool, ReportFailure> {
    use std::io::Write;
    std::fs::create_dir_all(destination)
        .map_err(|e| ReportFailure::Io(format!("create {}: {e}", destination.display())))?;
    if !snapshot_present(base_sha)? {
        return Ok(false);
    }
    let archive = run_git(&archive_argv(base_sha))?;
    let mut tar = Command::new("tar")
        .args(tar_extract_argv(destination))
        .stdin(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| ReportFailure::Spawn(format!("tar -x: {e}")))?;
    tar.stdin
        .take()
        .ok_or_else(|| ReportFailure::Spawn("tar -x: no stdin".to_string()))?
        .write_all(&archive)
        .map_err(|e| ReportFailure::Spawn(format!("tar -x stdin: {e}")))?;
    let status = tar
        .wait()
        .map_err(|e| ReportFailure::Spawn(format!("tar -x wait: {e}")))?;
    if !status.success() {
        return Err(ReportFailure::Exit(status.code().unwrap_or(1)));
    }
    Ok(true)
}

/// Upstream prompt-surface command: `prompt_surface.py diff <base> <head>
/// --output <report>`, run under the sibling-scripts directory.
pub fn prompt_surface_argv(
    scripts_dir: &Path,
    base_snapshot: &Path,
    head_snapshot: &Path,
    output: &Path,
) -> Vec<String> {
    vec![
        "python3".to_string(),
        scripts_dir.join("prompt_surface.py").to_string_lossy().into_owned(),
        "diff".to_string(),
        base_snapshot.to_string_lossy().into_owned(),
        head_snapshot.to_string_lossy().into_owned(),
        "--output".to_string(),
        output.to_string_lossy().into_owned(),
    ]
}

/// Upstream lockfile command: `lockfile_diff.py --base <sha> --head HEAD
/// --output <report>`.
pub fn lockfile_argv(scripts_dir: &Path, base_sha: &str, output: &Path) -> Vec<String> {
    vec![
        "python3".to_string(),
        scripts_dir.join("lockfile_diff.py").to_string_lossy().into_owned(),
        "--base".to_string(),
        base_sha.to_string(),
        "--head".to_string(),
        HEAD_REF.to_string(),
        "--output".to_string(),
        output.to_string_lossy().into_owned(),
    ]
}

fn run_argv(argv: &[String]) -> Result<(), ReportFailure> {
    let (program, args) = argv
        .split_first()
        .ok_or_else(|| ReportFailure::Usage("empty command".to_string()))?;
    let status = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .status()
        .map_err(|e| ReportFailure::Spawn(format!("{program}: {e}")))?;
    if !status.success() {
        return Err(ReportFailure::Exit(status.code().unwrap_or(1)));
    }
    Ok(())
}

/// Base snapshot path: upstream `report.parent / "base" /
/// PROMPT_SURFACE_SNAPSHOT`.
pub fn base_snapshot_path(report_parent: &Path) -> PathBuf {
    report_parent.join("base").join(PROMPT_SURFACE_SNAPSHOT)
}

/// Upstream `write_report()`. `head_snapshot` is the cwd-relative
/// `tests/fixtures/prompt_surface` checkout path.
pub fn write_report(
    kind: ReportKind,
    base_sha: &str,
    report: &Path,
    scripts_dir: &Path,
    head_snapshot: &Path,
) -> Result<(), ReportFailure> {
    match kind {
        ReportKind::PromptSurface => {
            let parent = report.parent().ok_or_else(|| {
                ReportFailure::Usage(format!("report has no parent: {}", report.display()))
            })?;
            let base_dir = parent.join("base");
            extract_base_snapshot(base_sha, &base_dir)?;
            run_argv(&prompt_surface_argv(
                scripts_dir,
                &base_snapshot_path(parent),
                head_snapshot,
                report,
            ))
        }
        ReportKind::Lockfile => {
            // Upstream prints the merge base before the lockfile report run.
            println!("Merge base: {base_sha}");
            run_argv(&lockfile_argv(scripts_dir, base_sha, report))
        }
    }
}

/// Upstream `changed = report.is_file() and report.stat().st_size > 0`.
pub fn is_changed(report: &Path) -> bool {
    std::fs::metadata(report).is_ok_and(|m| m.is_file() && matches!(m.len(), 1..))
}

/// Upstream `$GITHUB_OUTPUT` line: `changed=true|false`.
pub fn changed_line(changed: bool) -> String {
    format!("changed={}\n", if changed { "true" } else { "false" })
}

/// Upstream step-summary prefix: `f"{HEADINGS[args.kind]}\n\n"`.
pub fn summary_prefix(kind: ReportKind) -> String {
    format!("{}\n\n", kind.heading())
}

/// Append the `changed=` line to `$GITHUB_OUTPUT`.
pub fn append_github_output(output: &Path, changed: bool) -> Result<(), ReportFailure> {
    use std::io::Write;
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(output)
        .map_err(|e| ReportFailure::Io(format!("open {}: {e}", output.display())))?
        .write_all(changed_line(changed).as_bytes())
        .map_err(|e| ReportFailure::Io(format!("write {}: {e}", output.display())))
}

/// Upstream summary publish: heading block plus the raw report bytes.
pub fn append_step_summary(
    summary: &Path,
    kind: ReportKind,
    report: &Path,
) -> Result<(), ReportFailure> {
    use std::io::Write;
    let body = std::fs::read(report)
        .map_err(|e| ReportFailure::Io(format!("read {}: {e}", report.display())))?;
    let mut fh = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(summary)
        .map_err(|e| ReportFailure::Io(format!("open {}: {e}", summary.display())))?;
    fh.write_all(summary_prefix(kind).as_bytes())
        .and_then(|()| fh.write_all(&body))
        .map_err(|e| ReportFailure::Io(format!("write {}: {e}", summary.display())))
}

/// Upstream lockfile empty branch: `report.write_bytes(b"")`.
pub fn truncate_report(report: &Path) -> Result<(), ReportFailure> {
    std::fs::write(report, b"")
        .map_err(|e| ReportFailure::Io(format!("write {}: {e}", report.display())))
}

/// Upstream `main()` tail: record `changed`, publish to the summary when
/// non-empty, truncate an empty lockfile report. Returns `changed`.
pub fn publish(
    kind: ReportKind,
    report: &Path,
    github_output: &Path,
    step_summary: &Path,
) -> Result<bool, ReportFailure> {
    let changed = is_changed(report);
    append_github_output(github_output, changed)?;
    if changed {
        append_step_summary(step_summary, kind, report)?;
    } else if kind == ReportKind::Lockfile {
        truncate_report(report)?;
    }
    Ok(changed)
}
