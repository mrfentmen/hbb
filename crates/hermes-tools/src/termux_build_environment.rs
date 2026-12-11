//! Staged bionic environment assembly, ported from
//! `scripts/termux/build_environment.py` @ a6d60ed (79 LOC).
//!
//! Chosen name: `termux_build_environment`, not `build_environment`. The bare
//! leaf would collide with every other `scripts/build/*` and `pm/*` port; the
//! prefix keeps the Termux packaging family apart (same reason `termux_build`
//! is prefixed).
//!
//! Upstream wires staged bionic inputs to PM without exposing the installer
//! executable: link `python`/`uv` from a source tree into `<root>/tools`,
//! record them for `linux-arm64-bionic`, build the application venv inside a
//! staged manager runtime, then seal the runtime so its build-time executable
//! links are gone. Three phases: `prepare-tools`, `assemble`, `application`.
//!
//! DOCUMENTED DIVERGENCES:
//! - No argparse here; CLI wiring belongs to the packaging caller. Each
//!   `parser.error` branch is a typed `BuildEnvironmentArgError` (CLI exit
//!   code 2 upstream).
//! - The `pm.*` (`lockfile_path`, `build_requirements_environment`,
//!   `stage_manager_runtime`) and `scripts.bundles.payload` (`record_tools`,
//!   `seal_pm_runtime`) calls are caller-owned seams: this module plans the
//!   exact paths, argv, tool records, and requirement lines those calls take,
//!   and owns only the real filesystem steps (store dir, symlinks) plus a
//!   thin checked runner for the staged-manager child. It never shells out
//!   to `hermes` and never reads a Python cache.
//! - Paths are used as given (no `Path.resolve()` canonicalization); the
//!   caller owns absolutization. The link-skip check compares the entry path
//!   against the source file path directly, mirroring upstream's
//!   `absolute()` comparison on already-absolute inputs.
//! - Requirement text splitting covers `\n` and `\r\n` only, not Python's
//!   full universal-newline set; Termux requirement files use `\n`.

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Tool names linked from the source tree into `<root>/tools`.
pub const TOOL_NAMES: [&str; 2] = ["python", "uv"];

/// Target triple recorded for both tools, mirroring the `record_tools` call.
pub const TARGET_TRIPLE: &str = "linux-arm64-bionic";

/// Env var `main()` points at `<root>/tools` before dispatching.
pub const RUNTIME_DIR_ENV: &str = "HERMES_RUNTIME_DIR";

/// The three `phase` choices from upstream `argparse`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    PrepareTools,
    Assemble,
    Application,
}

impl Phase {
    /// CLI spelling, identical to the upstream `choices` entry.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::PrepareTools => "prepare-tools",
            Self::Assemble => "assemble",
            Self::Application => "application",
        }
    }
}

impl fmt::Display for Phase {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Parse a `phase` positional, mirroring the upstream `choices` gate.
pub fn parse_phase(value: &str) -> Option<Phase> {
    match value {
        "prepare-tools" => Some(Phase::PrepareTools),
        "assemble" => Some(Phase::Assemble),
        "application" => Some(Phase::Application),
        _ => None,
    }
}

/// `<root>/tools`: the store `prepare_tools` creates and `HERMES_RUNTIME_DIR`
/// points at.
pub fn tools_dir(root: &Path) -> PathBuf {
    root.join("tools")
}

/// `<root>/venv`: the `out` passed to `build_requirements_environment`.
pub fn venv_dir(root: &Path) -> PathBuf {
    root.join("venv")
}

/// `<root>/wheelhouse`: shared by the application and manager-stage calls.
pub fn wheelhouse_dir(root: &Path) -> PathBuf {
    root.join("wheelhouse")
}

/// `<root>/app/uv.lock`: the `lock` passed to `build_requirements_environment`.
pub fn app_lock_path(root: &Path) -> PathBuf {
    root.join("app").join("uv.lock")
}

/// `<root>/pm-runtime`: the staged manager `destination`.
pub fn pm_runtime_dir(root: &Path) -> PathBuf {
    root.join("pm-runtime")
}

/// `<root>/app/pm`: the staged manager `project`.
pub fn manager_project_dir(root: &Path) -> PathBuf {
    root.join("app").join("pm")
}

/// `(HERMES_RUNTIME_DIR, <root>/tools)`, mirroring the `os.environ` write in
/// `main()` before dispatch.
pub fn runtime_env_pair(root: &Path) -> (String, String) {
    (
        RUNTIME_DIR_ENV.to_string(),
        tools_dir(root).to_string_lossy().into_owned(),
    )
}

/// One planned tool link: `<root>/tools/<name>` pointing at
/// `<source>/<name>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolLink {
    pub entry: PathBuf,
    pub target: PathBuf,
}

/// Plan both links without touching the filesystem. A link whose entry path
/// already equals its source file path is skipped, mirroring upstream's
/// `entry.absolute() != (source / name).absolute()` guard.
pub fn plan_tool_links(source: &Path, root: &Path) -> Vec<ToolLink> {
    let store = tools_dir(root);
    TOOL_NAMES
        .iter()
        .map(|name| ToolLink {
            entry: store.join(name),
            target: source.join(name),
        })
        .filter(|link| link.entry != link.target)
        .collect()
}

/// Tool records handed to `record_tools`: each name maps to itself.
pub fn tool_records() -> [(String, String); 2] {
    TOOL_NAMES.map(|name| (name.to_string(), name.to_string()))
}

/// Create `<root>/tools` and link each planned entry at its source file.
/// Existing entries are left alone only when they resolve to the same file;
/// anything else propagates the `io::Error` (upstream raises the same way).
pub fn prepare_tool_links(source: &Path, root: &Path) -> io::Result<Vec<PathBuf>> {
    let store = tools_dir(root);
    std::fs::create_dir_all(&store)?;
    let mut linked = Vec::with_capacity(TOOL_NAMES.len());
    for link in plan_tool_links(source, root) {
        create_tool_symlink(&link.entry, &link.target)?;
        linked.push(link.entry);
    }
    Ok(linked)
}

#[cfg(unix)]
fn create_tool_symlink(entry: &Path, target: &Path) -> io::Result<()> {
    std::os::unix::fs::symlink(target, entry)
}

#[cfg(windows)]
fn create_tool_symlink(entry: &Path, target: &Path) -> io::Result<()> {
    std::os::windows::fs::symlink_dir(target, entry)
}

/// Split requirement file text into lines, stripping one leading UTF-8 BOM
/// first (mirrors `read_text(encoding="utf-8-sig").splitlines()`).
pub fn parse_requirements_text(text: &str) -> Vec<String> {
    text.strip_prefix('\u{FEFF}')
        .unwrap_or(text)
        .lines()
        .map(str::to_string)
        .collect()
}

/// Read a requirements file and split it, mirroring the `application()` read.
pub fn read_requirements_file(path: &Path) -> io::Result<Vec<String>> {
    let text = std::fs::read_to_string(path)?;
    Ok(parse_requirements_text(&text))
}

/// Planned `build_requirements_environment` call: requirement lines plus the
/// exact kwargs upstream passes (`offline`, `sealed`, `explicit` all true).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApplicationPlan {
    pub requirements: Vec<String>,
    pub out: PathBuf,
    pub wheelhouse: PathBuf,
    pub lock: PathBuf,
    pub offline: bool,
    pub sealed: bool,
    pub explicit: bool,
}

/// Build the application plan for `root` from already-read requirement lines.
pub fn application_plan(root: &Path, requirements: Vec<String>) -> ApplicationPlan {
    ApplicationPlan {
        requirements,
        out: venv_dir(root),
        wheelhouse: wheelhouse_dir(root),
        lock: app_lock_path(root),
        offline: true,
        sealed: true,
        explicit: true,
    }
}

/// Planned `stage_manager_runtime` call: destination, project, wheelhouse,
/// always offline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StagePlan {
    pub destination: PathBuf,
    pub project: PathBuf,
    pub wheelhouse: PathBuf,
    pub offline: bool,
}

/// Build the manager-stage plan for `root`.
pub fn stage_plan(root: &Path) -> StagePlan {
    StagePlan {
        destination: pm_runtime_dir(root),
        project: manager_project_dir(root),
        wheelhouse: wheelhouse_dir(root),
        offline: true,
    }
}

/// The exact child argv `assemble()` runs with `check=True`: the staged
/// manager re-invokes this script's `application` phase. `script` is the
/// `Path(__file__)` of the upstream module (the caller passes its own
/// installed script path).
pub fn application_argv(
    manager: &Path,
    script: &Path,
    root: &Path,
    requirements: &Path,
    python: &Path,
) -> Vec<String> {
    vec![
        manager.to_string_lossy().into_owned(),
        "-I".to_string(),
        "-B".to_string(),
        script.to_string_lossy().into_owned(),
        "application".to_string(),
        "--root".to_string(),
        root.to_string_lossy().into_owned(),
        "--requirements".to_string(),
        requirements.to_string_lossy().into_owned(),
        "--python".to_string(),
        python.to_string_lossy().into_owned(),
    ]
}

/// Validated dispatch input, mirroring `main()` after argparse.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Operation {
    PrepareTools { source_tools: PathBuf },
    Assemble { requirements: PathBuf, python: PathBuf },
    Application { requirements: PathBuf, python: PathBuf },
}

/// Typed mirror of each upstream `parser.error` branch (CLI exit 2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BuildEnvironmentArgError {
    /// `prepare-tools` without `--source-tools`.
    MissingSourceTools,
    /// `assemble`/`application` without `--requirements` and `--python`.
    MissingRequirementsOrPython,
    /// `phase` outside the three choices.
    UnknownPhase(String),
}

impl fmt::Display for BuildEnvironmentArgError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingSourceTools => f.write_str("prepare-tools requires --source-tools"),
            Self::MissingRequirementsOrPython => {
                f.write_str("environment assembly requires --requirements and --python")
            }
            Self::UnknownPhase(phase) => write!(f, "unknown phase {phase:?}"),
        }
    }
}

impl std::error::Error for BuildEnvironmentArgError {}

/// Dispatch exactly like `main()`: `prepare-tools` needs `--source-tools`;
/// the other phases need `--requirements` and `--python`.
pub fn resolve_operation(
    phase: Phase,
    source_tools: Option<PathBuf>,
    requirements: Option<PathBuf>,
    python: Option<PathBuf>,
) -> Result<Operation, BuildEnvironmentArgError> {
    match phase {
        Phase::PrepareTools => match source_tools {
            Some(source) => Ok(Operation::PrepareTools {
                source_tools: source,
            }),
            None => Err(BuildEnvironmentArgError::MissingSourceTools),
        },
        Phase::Assemble | Phase::Application => match (requirements, python) {
            (Some(requirements), Some(python)) => {
                if phase == Phase::Assemble {
                    Ok(Operation::Assemble {
                        requirements,
                        python,
                    })
                } else {
                    Ok(Operation::Application {
                        requirements,
                        python,
                    })
                }
            }
            _ => Err(BuildEnvironmentArgError::MissingRequirementsOrPython),
        },
    }
}

/// Failure of the staged-manager child: its exit code, or a spawn failure
/// message already prefixed like the `termux_build` runner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunError {
    Exit(i32),
    Spawn(String),
}

impl fmt::Display for RunError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Exit(code) => write!(f, "termux build-environment step failed with exit {code}"),
            Self::Spawn(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for RunError {}

/// Run one argv vector with `check=True` semantics. An empty argv is a spawn
/// error, never executed.
pub fn run_argv(argv: &[String]) -> Result<(), RunError> {
    let (program, args) = match argv.split_first() {
        Some((first, rest)) => (first, rest),
        None => {
            return Err(RunError::Spawn(
                "termux build-environment: empty command".to_string(),
            ));
        }
    };
    let status = Command::new(program)
        .args(args)
        .status()
        .map_err(|exc| RunError::Spawn(format!("termux build-environment: {exc}")))?;
    if status.success() {
        Ok(())
    } else {
        Err(RunError::Exit(status.code().unwrap_or(1)))
    }
}
