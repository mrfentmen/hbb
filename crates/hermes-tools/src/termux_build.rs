//! Termux `.deb` build driver, ported from `scripts/termux/build.py` @ a6d60ed
//! (73 LOC).
//!
//! Chosen name: `termux_build`, not `build`. The bare leaf `build` would
//! collide with every other `scripts/build/*` and `scripts/releases/*`
//! port; the prefix keeps the Termux packaging family apart (same reason
//! `termux_launchers` is prefixed).
//!
//! Upstream owns only the shared frontend build and the native `.deb`
//! handoff: validate identity (`--tag` xor `--commit`, optional
//! `--release-commit`), require existing `--repo`/`--payload` directories,
//! then run exactly three children with `cwd=repo`: `node node-deps.mjs`,
//! `node tui.mjs`, `bash build_deb.sh` (with the TUI product passed to the
//! last step). Tool staging and wheelhouse preparation are separate
//! prerequisites and stay out of this module.
//!
//! DOCUMENTED DIVERGENCES:
//! - No argparse here; CLI wiring belongs to the packaging caller. The
//!   validation below mirrors each `parser.error` branch as a typed
//!   `BuildArgError` (CLI exit code 2 upstream).
//! - Tag shape is validated with the same `_TAG_RE` as
//!   `scripts/termux/deb_version.py`; the Debian version string itself is
//!   owned by that row, so this module only checks validity.
//! - Paths are used as given (no `Path.resolve()` canonicalization); the
//!   caller owns absolutization. `--out` needs no existence check upstream
//!   (the deb step creates it) and needs none here.

use std::fmt;
use std::path::{Path, PathBuf};
use std::process::Command;

use once_cell::sync::Lazy;
use regex::Regex;

static TAG_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"^(?:(canary|commit)\.(20\d{6}T\d{6}Z)-)?v(0|[1-9]\d{0,2})\.(0|[1-9]\d*)\.(0|[1-9]\d*)$")
        .expect("termux tag re")
});

/// `scripts/releases/commit_build.py::require_commit`: exact 40-char
/// lowercase hex SHA.
pub fn is_valid_commit(value: &str) -> bool {
    value.len() == 40
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Same `_TAG_RE` as `scripts/termux/deb_version.py::_match_tag`.
pub fn is_valid_tag(tag: &str) -> bool {
    TAG_RE.is_match(tag)
}

/// Exactly one of `--tag` / `--commit`, mirroring the mutually exclusive
/// required group.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Identity {
    Tag(String),
    Commit(String),
}

/// Typed mirror of each upstream `parser.error` branch (CLI exit 2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BuildArgError {
    /// Identity group: both/neither set, malformed tag or commit, or a bad
    /// `--release-commit` combination.
    Identity(String),
    /// `--repo` / `--payload` is not an existing directory.
    Dir(String),
}

impl fmt::Display for BuildArgError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Identity(message) | Self::Dir(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for BuildArgError {}

/// Validate the identity group. Returns the identity plus the optional
/// release commit, mirroring upstream order: tag/commit shape first, then
/// the `--release-commit requires --tag` gate.
pub fn validate_identity(
    tag: Option<&str>,
    commit: Option<&str>,
    release_commit: Option<&str>,
) -> Result<(Identity, Option<String>), BuildArgError> {
    let identity = match (tag, commit) {
        (Some(_), Some(_)) => {
            return Err(BuildArgError::Identity(
                "--tag and --commit are mutually exclusive".to_string(),
            ));
        }
        (None, None) => {
            return Err(BuildArgError::Identity(
                "one of --tag or --commit is required".to_string(),
            ));
        }
        (Some(t), None) => {
            if !is_valid_tag(t) {
                return Err(BuildArgError::Identity(format!(
                    "malformed release tag {t:?}: expected v<MAJOR>.<MINOR>.<PATCH> \
                     or canary|commit.<UTC timestamp>-v<MAJOR>.<MINOR>.<PATCH>"
                )));
            }
            Identity::Tag(t.to_string())
        }
        (None, Some(c)) => {
            if !is_valid_commit(c) {
                return Err(BuildArgError::Identity(
                    "Commit builds require an exact full 40-character SHA".to_string(),
                ));
            }
            Identity::Commit(c.to_string())
        }
    };
    if let Some(rc) = release_commit {
        if tag.is_none() {
            return Err(BuildArgError::Identity(
                "--release-commit requires --tag".to_string(),
            ));
        }
        if !is_valid_commit(rc) {
            return Err(BuildArgError::Identity(
                "Commit builds require an exact full 40-character SHA".to_string(),
            ));
        }
        return Ok((identity, Some(rc.to_string())));
    }
    Ok((identity, None))
}

/// Upstream `for option, path in (("--repo", repo), ("--payload", payload))`
/// directory gate. `--out` is intentionally unchecked: the deb step creates it.
pub fn validate_dirs(repo: &Path, payload: &Path) -> Result<(), BuildArgError> {
    if !repo.is_dir() {
        return Err(BuildArgError::Dir(format!(
            "--repo must name an existing directory: {}",
            repo.display()
        )));
    }
    if !payload.is_dir() {
        return Err(BuildArgError::Dir(format!(
            "--payload must name an existing directory: {}",
            payload.display()
        )));
    }
    Ok(())
}

/// Validated driver input: existing repo/payload dirs, free-form out dir,
//! identity, optional release commit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidatedBuild {
    pub repo: PathBuf,
    pub payload: PathBuf,
    pub out: PathBuf,
    pub identity: Identity,
    pub release_commit: Option<String>,
}

/// Both gates together, in upstream order: identity shape first, then the
/// directory checks (so invalid flags never start frontend work).
pub fn validate_build(
    repo: &Path,
    payload: &Path,
    out: &Path,
    tag: Option<&str>,
    commit: Option<&str>,
    release_commit: Option<&str>,
) -> Result<ValidatedBuild, BuildArgError> {
    let (identity, release_commit) = validate_identity(tag, commit, release_commit)?;
    validate_dirs(repo, payload)?;
    Ok(ValidatedBuild {
        repo: repo.to_path_buf(),
        payload: payload.to_path_buf(),
        out: out.to_path_buf(),
        identity,
        release_commit,
    })
}

/// Upstream `product = repo / ".build/termux/tui"`.
pub fn tui_product_dir(repo: &Path) -> PathBuf {
    repo.join(".build/termux/tui")
}

/// Upstream `revision = ["--tag", tag] | ["--commit", commit]`, extended
/// with `--release-commit` when present.
pub fn revision_args(identity: &Identity, release_commit: Option<&str>) -> Vec<String> {
    let mut revision = match identity {
        Identity::Tag(tag) => vec!["--tag".to_string(), tag.clone()],
        Identity::Commit(commit) => vec!["--commit".to_string(), commit.clone()],
    };
    if let Some(rc) = release_commit {
        revision.push("--release-commit".to_string());
        revision.push(rc.to_string());
    }
    revision
}

/// The exact three child argv vectors, in upstream order, with `cwd=repo`.
pub fn build_commands(build: &ValidatedBuild) -> Vec<Vec<String>> {
    let product = tui_product_dir(&build.repo);
    let repo = build.repo.to_string_lossy().into_owned();
    let payload = build.payload.to_string_lossy().into_owned();
    let out = build.out.to_string_lossy().into_owned();
    let revision = revision_args(&build.identity, build.release_commit.as_deref());
    let mut commands = vec![
        vec![
            "node".to_string(),
            format!("{repo}/scripts/build/node-deps.mjs"),
            "--source".to_string(),
            repo.clone(),
            "--workspace".to_string(),
            "ui-tui".to_string(),
        ],
        vec![
            "node".to_string(),
            format!("{repo}/scripts/build/tui.mjs"),
            "--source".to_string(),
            repo.clone(),
            "--out".to_string(),
            product.to_string_lossy().into_owned(),
        ],
    ];
    let mut deb = vec![
        "bash".to_string(),
        format!("{repo}/scripts/termux/build_deb.sh"),
        "--repo".to_string(),
        repo,
        "--payload".to_string(),
        payload,
        "--out".to_string(),
        out,
        "--tui-product".to_string(),
        product.to_string_lossy().into_owned(),
    ];
    deb.extend(revision);
    commands.push(deb);
    commands
}

/// Failure of one child step: its exit code, or a spawn failure message
/// already prefixed like upstream (`termux build: {exc}`, exit 1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunError {
    Exit(i32),
    Spawn(String),
}

impl fmt::Display for RunError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Exit(code) => write!(f, "termux build step failed with exit {code}"),
            Self::Spawn(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for RunError {}

/// Run each argv vector in order with `cwd`, stopping at the first failure
/// (upstream `check=True` loop). Empty argv is a spawn error, never executed.
pub fn run_sequence(commands: &[Vec<String>], cwd: &Path) -> Result<(), RunError> {
    for command in commands {
        let (program, args) = match command.split_first() {
            Some((first, rest)) => (first, rest),
            None => {
                return Err(RunError::Spawn("termux build: empty command".to_string()));
            }
        };
        let status = Command::new(program)
            .args(args)
            .current_dir(cwd)
            .status()
            .map_err(|exc| RunError::Spawn(format!("termux build: {exc}")))?;
        if !status.success() {
            return Err(RunError::Exit(status.code().unwrap_or(1)));
        }
    }
    Ok(())
}
