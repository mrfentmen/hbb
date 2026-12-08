//! Frontend product selection for the runnable native agent.
//!
//! PARITY: `scripts/bundles/stage.py` @ a6d60ed (61 LOC).
//!
//! Upstream `main()` either forwards explicit `--tui`/`--web` products to
//! `stage_native`, or builds `tui`/`web`/`webapp` from a `HEAD` snapshot with
//! five `node` invocations and then calls `stage_native`. The subprocess
//! execution, `snapshot`, and icon-environment setup belong to the caller;
//! this module owns argument validation, frontend selection, the exact
//! five-command build plan, and out-dir/manifest paths.
//!
//! Module name: leaf `stage` is too generic (release/stage vocabulary, plus a
//! `stage_x64_gpu` sibling), so the file is `bundles_stage`, mirroring
//! `scripts/bundles/stage.py`.
//!
//! Upstream oracles: `tests/scripts/test_agent_build.py`
//! (`test_stage_passes_explicit_products_to_the_single_assembler`,
//! `test_automatic_frontends_use_requested_snapshot_not_current_checkout`)
//! and `tests/scripts/test_desktop_bundle_frontends.py`
//! (`test_source_bundle_staging_plants_the_prebuilt_webapp`).
//!
//! Intentional divergences: `argparse` exit-2 paths are typed `StageError`s;
//! running `node`/snapshot/`stage_native` is left to the caller so this
//! crate stays side-effect free except for `prepare_out_dir`.

use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};

/// Upstream `argparse` description (`__doc__` of `scripts/bundles/stage.py`).
pub const DESCRIPTION: &str =
    "Select complete frontend products and stage the runnable native agent.";

/// Default value of `--ref` upstream.
pub const DEFAULT_REF: &str = "HEAD";

/// Upstream `parser.error` text when exactly one of `--tui`/`--web` is given.
pub const FRONTEND_MISMATCH_ERROR: &str =
    "supply both --tui and --web products, or neither to build them";

/// Upstream `FileNotFoundError` text when `node` is absent.
pub const NODE_MISSING_ERROR: &str = "Node is required to build frontend products";

/// Env key carrying the staging interpreter for icon rendering.
pub const HERMES_PYTHON_ENV: &str = "HERMES_PYTHON";

/// Staging manifest cleared before every run (`missing_ok` upstream).
pub const MANIFEST_FILENAME: &str = "manifest.json";

/// Parsed form of upstream `main()` argv (program name excluded).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StageArgs {
    /// `--out` (required): staging output directory.
    pub out: PathBuf,
    /// `--ref` (default `HEAD`): snapshot ref for automatic frontends.
    pub git_ref: String,
    /// `--cache`: persistent uv build cache.
    pub cache: Option<PathBuf>,
    /// `--tui`: explicit prebuilt TUI product (requires `--web`).
    pub tui: Option<PathBuf>,
    /// `--web`: explicit prebuilt web product (requires `--tui`).
    pub web: Option<PathBuf>,
}

/// Typed form of upstream `parser.error` / `FileNotFoundError` exits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StageError {
    /// `--out` absent.
    MissingOut,
    /// Exactly one of `--tui`/`--web` was supplied.
    FrontendMismatch,
    /// `shutil.which("node")` found nothing.
    NodeMissing,
    /// Unknown `--flag`.
    UnknownArgument(String),
    /// `--flag` without a value.
    MissingValue(String),
}

impl fmt::Display for StageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingOut => write!(f, "missing required --out"),
            Self::FrontendMismatch => write!(f, "{FRONTEND_MISMATCH_ERROR}"),
            Self::NodeMissing => write!(f, "{NODE_MISSING_ERROR}"),
            Self::UnknownArgument(arg) => write!(f, "unknown argument: {arg}"),
            Self::MissingValue(arg) => write!(f, "missing value for {arg}"),
        }
    }
}

impl std::error::Error for StageError {}

fn take_value(flag: &str, rest: &mut std::slice::Iter<'_, &str>) -> Result<String, StageError> {
    rest.next()
        .map(|s| (*s).to_string())
        .ok_or_else(|| StageError::MissingValue(flag.to_string()))
}

/// Parse upstream `main(argv)` flags. `argv` excludes the program name, as in
/// the upstream tests (`stage.main(["--out", ...])`). Both `--flag value`
/// and `--flag=value` forms are accepted.
pub fn parse_args(argv: &[&str]) -> Result<StageArgs, StageError> {
    let mut out: Option<PathBuf> = None;
    let mut git_ref = DEFAULT_REF.to_string();
    let mut cache: Option<PathBuf> = None;
    let mut tui: Option<PathBuf> = None;
    let mut web: Option<PathBuf> = None;

    let mut it = argv.iter();
    while let Some(arg) = it.next() {
        let (flag, inline) = match arg.split_once('=') {
            Some((flag, value)) => (flag, Some(value)),
            None => (*arg, None),
        };
        // `--flag value` and `--flag=value` both accepted, as with argparse.
        let value = match inline {
            Some(v) => v.to_string(),
            None => take_value(flag, &mut it)?,
        };
        match flag {
            "--out" => out = Some(PathBuf::from(value)),
            "--ref" => git_ref = value,
            "--cache" => cache = Some(PathBuf::from(value)),
            "--tui" => tui = Some(PathBuf::from(value)),
            "--web" => web = Some(PathBuf::from(value)),
            _ => return Err(StageError::UnknownArgument((*arg).to_string())),
        }
    }

    let Some(out) = out else {
        return Err(StageError::MissingOut);
    };
    if tui.is_some() != web.is_some() {
        return Err(StageError::FrontendMismatch);
    }
    Ok(StageArgs {
        out,
        git_ref,
        cache,
        tui,
        web,
    })
}

/// True when explicit `--tui`/`--web` products were supplied.
pub fn is_explicit(args: &StageArgs) -> bool {
    args.tui.is_some()
}

/// Upstream explicit path: `args.frontends = {"tui": ..., "web": ...}`.
pub fn explicit_frontends(tui: &Path, web: &Path) -> BTreeMap<String, PathBuf> {
    BTreeMap::from([
        ("tui".to_string(), tui.to_path_buf()),
        ("web".to_string(), web.to_path_buf()),
    ])
}

/// Upstream automatic path: `{tui, web, webapp}` under the products temp dir.
pub fn automatic_frontends(products: &Path) -> BTreeMap<String, PathBuf> {
    BTreeMap::from([
        ("tui".to_string(), products.join("tui")),
        ("web".to_string(), products.join("web")),
        ("webapp".to_string(), products.join("webapp")),
    ])
}

/// The exact five `node` invocations upstream runs for automatic frontends,
/// in order. `source` is the snapshot dir; `products` is the temp products
/// dir (`products / "icons"` feeds the web build).
pub fn automatic_build_commands(source: &Path, products: &Path) -> Vec<Vec<String>> {
    let s = |p: &Path| p.to_string_lossy().into_owned();
    let source = s(source);
    let icons = s(&products.join("icons"));
    let tui = s(&products.join("tui"));
    let web = s(&products.join("web"));
    let webapp = s(&products.join("webapp"));
    vec![
        vec![
            "scripts/build/node-deps.mjs".to_string(),
            "--source".to_string(),
            source.clone(),
            "--workspace".to_string(),
            "ui-tui".to_string(),
            "--workspace".to_string(),
            "web".to_string(),
            "--workspace".to_string(),
            "apps/desktop".to_string(),
        ],
        vec![
            "scripts/generate-icons.mjs".to_string(),
            "--source".to_string(),
            source.clone(),
            "--out".to_string(),
            icons.clone(),
        ],
        vec![
            "scripts/build/tui.mjs".to_string(),
            "--source".to_string(),
            source.clone(),
            "--out".to_string(),
            tui,
        ],
        vec![
            "scripts/build/web.mjs".to_string(),
            "--source".to_string(),
            source.clone(),
            "--icons".to_string(),
            icons,
            "--out".to_string(),
            web,
        ],
        vec![
            "scripts/build/webapp.mjs".to_string(),
            "--source".to_string(),
            source,
            "--out".to_string(),
            webapp,
        ],
    ]
}

/// `out / "manifest.json"`, unlinked (`missing_ok`) before every run.
pub fn manifest_path(out: &Path) -> PathBuf {
    out.join(MANIFEST_FILENAME)
}

/// Mirror upstream out-dir prep: `mkdir -p out`, unlink a stale manifest.
pub fn prepare_out_dir(out: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(out)?;
    let manifest = manifest_path(out);
    if manifest.exists() {
        std::fs::remove_file(manifest)?;
    }
    Ok(())
}

/// Mirror `node = shutil.which("node")` guard: `None` means error.
pub fn require_node(node: Option<&str>) -> Result<&str, StageError> {
    node.ok_or(StageError::NodeMissing)
}
