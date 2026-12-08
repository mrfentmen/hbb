//! Standalone PM payload preparation roots, ported from
//! `scripts/bundles/native_build.py` @ a6d60ed (114 LOC).
//!
//! Upstream prepares or consumes the standalone PM payload without desktop
//! products: `prepare` validates the source/work/cache/out roots, resolves the
//! ref through git, claims the work directory, writes `request.json`, and
//! delegates to the toolchain worker; `prepare_in_worker` re-validates and
//! maps the request onto `prepare_native` kwargs; `main` parses the CLI and
//! prefixes every failure with `native build: `.
//!
//! This module owns the pure, filesystem-real parts: root validation
//! (symlink, containment, disjointness), work-directory ownership, the
//! worker-request JSON shape, the CLI decision table, the git revision probe,
//! and the failure-line format. Process orchestration (file lock,
//! `run_preparation`, `prepare_tools`, `prepare_native`, `finish_native`)
//! stays with the caller: those need the PM toolchain and a live checkout.
//!
//! DOCUMENTED DIVERGENCES:
//! - Python `Path.absolute() != Path.resolve()` is a symlink probe over every
//!   existing ancestor; `has_symlink_component` walks the same ancestors with
//!   `symlink_metadata`, so a symlinked parent (including macOS `/tmp`) is
//!   rejected the same way.
//! - Python `Path.resolve()` is lexical for missing paths; `lexical_absolute`
//!   mirrors that (absolute + `.`/`..` cleanup, no existence requirement).
//! - Upstream reads text with `utf-8-sig`; `read_owner` strips one leading
//!   BOM for the same reason. Writes stay plain UTF-8, as upstream.
//! - Upstream `parser.error` exits with code 2; `decide_cli` returns the same
//!   message as `NativeBuildError::Cli` and lets the caller pick the exit
//!   code (`main` uses 2 for usage errors, 1 for build failures).

use std::fmt;
use std::path::{Component, Path, PathBuf};

/// Marker file inside the work directory recording the owning checkout.
pub const OWNER_FILENAME: &str = ".native-preparation";
/// Worker handoff file written into the work directory.
pub const REQUEST_FILENAME: &str = "request.json";

/// Errors from `scripts/bundles/native_build.py`. Display strings are the
/// exact upstream messages (before the `native build: ` CLI prefix).
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum NativeBuildError {
    #[error("native build roots must not be symlinked")]
    SymlinkedRoots,
    #[error("native build output must not contain the source checkout")]
    SourceInsideOutput,
    #[error("native work, cache and output must be separate directories")]
    OverlappingDirs,
    #[error("native work directory is not owned by this checkout")]
    WorkOwnedByOther,
    #[error("native preparation work directory is already in use")]
    WorkInUse,
    #[error("native preparation failed (exit {0})")]
    PreparationFailed(i32),
    #[error("native preparation did not publish its result")]
    NoResult,
    #[error("{0}")]
    Cli(String),
    #[error("invalid worker request: {0}")]
    InvalidRequest(String),
    #[error("git rev-parse failed for {0:?}: {1}")]
    GitFailed(String, String),
    #[error("filesystem error: {0}")]
    Io(String),
}

impl From<std::io::Error> for NativeBuildError {
    fn from(err: std::io::Error) -> Self {
        Self::Io(err.to_string())
    }
}

/// The `native build: ...` stderr line `main` prints before exiting 1.
/// Upstream: `parser.exit(1, f"native build: {exc}\n")`.
pub fn failure_line(err: &dyn fmt::Display) -> String {
    format!("native build: {err}\n")
}

/// Lexically absolute path: prepend the current directory when relative,
/// then clean `.`/`..` without touching the filesystem. Mirrors
/// `Path.absolute()` plus non-strict `Path.resolve()` for missing paths.
pub fn lexical_absolute(path: &Path) -> PathBuf {
    let base = if path.is_absolute() {
        PathBuf::new()
    } else {
        std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
    };
    let mut out = if path.is_absolute() {
        PathBuf::new()
    } else {
        base
    };
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    if out.as_os_str().is_empty() {
        PathBuf::from("/")
    } else {
        out
    }
}

/// True when the path itself or any existing ancestor is a symlink.
/// Mirrors the upstream `path.absolute() != path.resolve()` probe.
pub fn has_symlink_component(path: &Path) -> bool {
    let absolute = lexical_absolute(path);
    let mut prefix = PathBuf::new();
    for component in absolute.components() {
        prefix.push(component.as_os_str());
        if let Ok(meta) = std::fs::symlink_metadata(&prefix) {
            if meta.file_type().is_symlink() {
                return true;
            }
        }
    }
    false
}

/// Validated, absolutized roots in source/work/cache/out order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidatedRoots {
    pub source: PathBuf,
    pub work: PathBuf,
    pub cache: PathBuf,
    pub out: PathBuf,
}

/// Validate the four roots exactly as `prepare` does before touching git:
/// no symlinked work/cache/out roots, resolved source inside no output, and
/// pairwise-disjoint work/cache/out (equality counts as overlap, as
/// upstream's `is_relative_to` does).
pub fn validate_roots(
    source: &Path,
    work: &Path,
    cache: &Path,
    out: &Path,
) -> Result<ValidatedRoots, NativeBuildError> {
    for root in [work, cache, out] {
        if has_symlink_component(root) {
            return Err(NativeBuildError::SymlinkedRoots);
        }
    }
    let resolved = |path: &Path| -> PathBuf {
        if let Ok(canonical) = std::fs::canonicalize(path) {
            canonical
        } else {
            lexical_absolute(path)
        }
    };
    let roots = ValidatedRoots {
        source: resolved(source),
        work: resolved(work),
        cache: resolved(cache),
        out: resolved(out),
    };
    for destination in [&roots.work, &roots.cache, &roots.out] {
        if roots.source.starts_with(destination) {
            return Err(NativeBuildError::SourceInsideOutput);
        }
    }
    for (left, right) in [
        (&roots.work, &roots.cache),
        (&roots.out, &roots.cache),
        (&roots.work, &roots.out),
    ] {
        if left.starts_with(right) || right.starts_with(left) {
            return Err(NativeBuildError::OverlappingDirs);
        }
    }
    Ok(roots)
}

fn read_owner(owner: &Path) -> Option<String> {
    std::fs::read_to_string(owner)
        .ok()
        .map(|text| text.strip_prefix('\u{FEFF}').unwrap_or(&text).to_string())
}

/// Claim the work directory for this checkout. Creates it (plus the owner
/// marker) when missing; otherwise the marker must already name `source`.
/// Mirrors the `owner` / `.native-preparation` block in `prepare`.
pub fn claim_work_dir(work: &Path, source: &Path) -> Result<(), NativeBuildError> {
    let owner = work.join(OWNER_FILENAME);
    if work.exists() {
        if read_owner(&owner) != Some(source.to_string_lossy().into_owned()) {
            return Err(NativeBuildError::WorkOwnedByOther);
        }
        Ok(())
    } else {
        std::fs::create_dir_all(work)?;
        std::fs::write(&owner, source.to_string_lossy().as_bytes())?;
        Ok(())
    }
}

/// Resolve `ref_` to a full commit through git, as `prepare` does with
/// `git(source, "rev-parse", "--verify", f"{ref}^{{commit}}")`.
pub fn resolve_revision(source: &Path, ref_: &str) -> Result<String, NativeBuildError> {
    let anchor = format!("{ref_}^{{commit}}");
    let output = std::process::Command::new("git")
        .arg("-C")
        .arg(source)
        .arg("rev-parse")
        .arg("--verify")
        .arg(&anchor)
        .output()
        .map_err(|err| NativeBuildError::GitFailed(ref_.to_string(), err.to_string()))?;
    if !output.status.success() {
        let detail = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(NativeBuildError::GitFailed(ref_.to_string(), detail));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

/// The `request.json` handoff `prepare` writes for the worker. Key names
/// match upstream's `_write` keys exactly.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkerRequest {
    pub source: PathBuf,
    pub work: PathBuf,
    pub cache: PathBuf,
    pub out: PathBuf,
    pub revision: String,
}

impl WorkerRequest {
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "source": self.source.to_string_lossy(),
            "work": self.work.to_string_lossy(),
            "cache": self.cache.to_string_lossy(),
            "out": self.out.to_string_lossy(),
            "ref": self.revision,
        })
    }

    /// Parse back a worker request (`prepare_in_worker` reads the same keys
    /// with `Path(request[name])` / `request["ref"]`).
    pub fn from_json(value: &serde_json::Value) -> Result<Self, NativeBuildError> {
        let path = |name: &str| -> Result<PathBuf, NativeBuildError> {
            value
                .get(name)
                .and_then(|v| v.as_str())
                .map(PathBuf::from)
                .ok_or_else(|| NativeBuildError::InvalidRequest(format!("missing {name:?}")))
        };
        let revision = value
            .get("ref")
            .and_then(|v| v.as_str())
            .ok_or_else(|| NativeBuildError::InvalidRequest("missing \"ref\"".to_string()))?;
        Ok(Self {
            source: path("source")?,
            work: path("work")?,
            cache: path("cache")?,
            out: path("out")?,
            revision: revision.to_string(),
        })
    }
}

/// Keyword mapping `prepare_in_worker` applies before calling
/// `prepare_native`: the toolchain cache becomes `UV_CACHE_DIR`, tools land
/// in `cache/tools`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrepareNativeArgs {
    pub source: PathBuf,
    pub out: PathBuf,
    pub revision: String,
    pub uv_cache_dir: PathBuf,
    pub tools: PathBuf,
}

impl WorkerRequest {
    pub fn prepare_native_args(&self, uv_cache_dir: &Path) -> PrepareNativeArgs {
        PrepareNativeArgs {
            source: self.source.clone(),
            out: self.out.clone(),
            revision: self.revision.clone(),
            uv_cache_dir: uv_cache_dir.to_path_buf(),
            tools: self.cache.join("tools"),
        }
    }
}

/// Parsed CLI surface of `main`. `--ref`/`--commit` are mutually exclusive
/// (argparse) and `--request`/`--worker` are worker-only.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CliOpts {
    pub source: Option<PathBuf>,
    pub work: Option<PathBuf>,
    pub cache: Option<PathBuf>,
    pub out: Option<PathBuf>,
    pub commit: Option<String>,
    pub ref_: Option<String>,
    pub prepare_only: bool,
    pub prepared: Option<PathBuf>,
    pub request: Option<String>,
    pub worker: bool,
}

/// What `main` should do after CLI validation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CliDecision {
    /// `--worker --request <json>`: parse the request in-process.
    Worker,
    /// `--prepared <file>`: skip preparation, finish that record.
    FinishPrepared(PathBuf),
    /// Run preparation, then finish. Holds the resolved ref.
    PrepareAndFinish {
        source: PathBuf,
        work: PathBuf,
        cache: PathBuf,
        out: PathBuf,
        revision_ref: String,
        prepare_only: bool,
    },
}

/// Validate CLI options with the exact upstream `parser.error` messages.
pub fn decide_cli(opts: &CliOpts) -> Result<CliDecision, NativeBuildError> {
    let cli = NativeBuildError::Cli;
    if opts.worker {
        if opts.request.is_none() {
            return Err(cli("worker requires --request".to_string()));
        }
        return Ok(CliDecision::Worker);
    }
    if opts.request.is_some() {
        return Err(cli("--request is worker-only".to_string()));
    }
    if let Some(prepared) = &opts.prepared {
        if opts.source.is_some()
            || opts.work.is_some()
            || opts.cache.is_some()
            || opts.out.is_some()
            || opts.ref_.is_some()
            || opts.commit.is_some()
            || opts.prepare_only
        {
            return Err(cli(
                "--prepared supplies the complete native build request".to_string(),
            ));
        }
        return Ok(CliDecision::FinishPrepared(prepared.clone()));
    }
    match (&opts.source, &opts.work, &opts.cache, &opts.out) {
        (Some(source), Some(work), Some(cache), Some(out)) => {
            Ok(CliDecision::PrepareAndFinish {
                source: source.clone(),
                work: work.clone(),
                cache: cache.clone(),
                out: out.clone(),
                revision_ref: opts
                    .commit
                    .clone()
                    .or_else(|| opts.ref_.clone())
                    .unwrap_or_else(|| "HEAD".to_string()),
                prepare_only: opts.prepare_only,
            })
        }
        _ => Err(cli(
            "preparation requires --source, --work, --cache and --out".to_string(),
        )),
    }
}
