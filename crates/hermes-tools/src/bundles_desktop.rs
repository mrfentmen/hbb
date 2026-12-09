//! Build a complete desktop bundle with the shared payload tools.
//!
//! PARITY: `scripts/bundles/desktop.py` @ `a6d60ed` (197 LOC).
//!
//! Upstream orchestrates the desktop bundle: it resolves the `pnpm` identity,
//! validates the release tag, guards channel targets, selects electron-builder
//! targets per `sys.platform`, assembles `--prepared` package args, renders
//! icons and frontends with `node`, stamps the build, swaps flavored artwork
//! into the workspace for packaging only, and hands the admitted checkout
//! back. Subprocess execution (`run`, `capture`), the preparation record
//! (`desktop_prepare.BuildRequest`/`PreparedDesktop`/`prepare`/
//! `require_source`), the input environment (`desktop_inputs` builders and
//! locks), and native assembly (`native.finish_native`) belong to their
//! lanes; this module owns the argument surface, the pure command builders,
//! the target/variant guards, and the flavored-asset filesystem swap so the
//! behavior stays byte-identical without shelling out.
//!
//! Upstream oracles: `tests/scripts/test_bundle_pnpm.py` (pnpm identity),
//! `tests/scripts/test_desktop_preparation.py::test_flavored_icon_staging_hands_the_admitted_checkout_back`
//! (asset swap + restore on failure), `tests/scripts/test_desktop_bundle_frontends.py`
//! (payload bundles plant tui/web/webapp), and
//! `tests/scripts/test_commit_bundle_entrypoints.py` (commit/tag composition).
//!
//! DOCUMENTED DIVERGENCES:
//! - `ROOT` (`Path(__file__).parents[2]`) is caller-supplied `repo`; pure
//!   builders take it explicitly instead of reading their own location.
//! - `sys.platform` is passed as data (`"win32"`/`"darwin"`/`"linux"`) so
//!   tests stay host-independent; [`host_electron_targets`] maps the Rust
//!   host to the same table. Only the three upstream keys exist.
//! - `argparse` exit-2 paths are typed [`DesktopBuildError`]s; unknown
//!   `--flag`s are builder passthrough to electron-builder (upstream
//!   `REMAINDER`), not parse errors.
//! - `run`/`capture` execution stays with the caller; [`format_bundle_command`]
//!   reproduces the `"bundle: "` display line and [`trim_capture_output`]
//!   reproduces the `.strip()` on captured output.
//! - `release_version` delegates to `hermes_cli.update_channel` outside this
//!   lane; only the `ValueError("Not a release tag: ...")` mapping is owned
//!   here as [`not_release_tag_message`]/[`DesktopBuildError::NotReleaseTag`].
//! - The asset swap restores even when packaging fails (upstream `finally`);
//!   visit order and listing-error tolerance match `shutil.copytree` with
//!   `dirs_exist_ok=True` on a quiet tree.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Upstream `__doc__` (`argparse` description).
pub const DESCRIPTION: &str = "Build a complete desktop bundle with the shared Python payload tools.";

/// Upstream `node-deps` wrapper resolved through the same `node` binary.
pub const NODE_DEPS_SCRIPT: &str = "scripts/build/node-deps.mjs";

/// Upstream `--pnpm` selector appended to the `node-deps` invocation.
pub const PNPM_FLAG: &str = "--pnpm";

/// Default `--variant` when the CLI flag is absent (upstream `or "bundled"`).
pub const DEFAULT_VARIANT: &str = "bundled";

/// Upstream `--variant` choices.
pub const VARIANTS: &[&str] = &["bundled", "store", "light"];

/// Channel builds need a native macOS or Windows target.
pub const CHANNEL_TARGET_ERROR: &str =
    "channel builds require a supported native macOS or Windows target";

/// Non-light variants carry an agent payload.
pub const PAYLOAD_MISSING_ERROR: &str = "payload dependencies were not prepared";

/// `--prepared` supplies the whole request; no other build flag may appear.
pub const PREPARED_EXCLUSIVE_ERROR: &str = "--prepared supplies the complete build request";

/// Builder args belong to the build phase, not `--prepare-only`.
pub const PREPARE_ONLY_BUILDER_ARGS_ERROR: &str = "builder arguments belong to the build phase";

/// Typed form of the upstream `ValueError`/`parser.error` exits owned here.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DesktopBuildError {
    /// Tag is not a release tag (`Not a release tag: {tag!r}`).
    #[error("{0}")]
    NotReleaseTag(String),
    /// Channel build with a non-macOS/Windows target.
    #[error("{CHANNEL_TARGET_ERROR}")]
    ChannelTarget,
    /// Non-light variant without prepared payload deps.
    #[error("{PAYLOAD_MISSING_ERROR}")]
    PayloadMissing,
    /// `--prepared` combined with another build flag.
    #[error("{PREPARED_EXCLUSIVE_ERROR}")]
    PreparedExclusive,
    /// `--prepare-only` combined with builder args.
    #[error("{PREPARE_ONLY_BUILDER_ARGS_ERROR}")]
    PrepareOnlyWithBuilderArgs,
    /// `--variant` outside `bundled`/`store`/`light`.
    #[error("invalid variant: {0}")]
    InvalidVariant(String),
    /// `--flag` without its value.
    #[error("missing value for {0}")]
    MissingValue(String),
}

impl DesktopBuildError {
    /// Build the `Not a release tag` failure with Python `repr` quoting.
    pub fn not_release_tag(tag: &str) -> Self {
        Self::NotReleaseTag(not_release_tag_message(tag))
    }
}

/// Upstream `release_version` failure text (`ValueError(f"Not a release tag: {tag!r}")`).
pub fn not_release_tag_message(tag: &str) -> String {
    format!("Not a release tag: '{tag}'")
}

/// Upstream `pnpm_command`: the same `node` runs `node-deps` with `--pnpm`.
pub fn pnpm_command(node: &Path, repo: &Path) -> Vec<String> {
    vec![
        node.to_string_lossy().into_owned(),
        repo.join(NODE_DEPS_SCRIPT).to_string_lossy().into_owned(),
        PNPM_FLAG.to_string(),
    ]
}

/// Upstream `run` display line (`"bundle: " + list2cmdline(argv)`).
pub fn format_bundle_command(argv: &[String]) -> String {
    format!("bundle: {}", join_argv(argv))
}

/// Minimal `list2cmdline` display join: bare words pass through, words with
/// whitespace or quotes are double-quoted with inner quotes escaped.
fn join_argv(argv: &[String]) -> String {
    argv
        .iter()
        .map(|arg| {
            if arg.is_empty() || arg.contains([' ', '\t', '"']) {
                format!("\"{}\"", arg.replace('"', "\\\""))
            } else {
                arg.clone()
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Upstream `capture` post-processing (`.strip()`).
pub fn trim_capture_output(output: &str) -> &str {
    output.trim()
}

/// Upstream `builder_args` cleanup: drop bare `--` separators.
pub fn clean_builder_args(args: &[String]) -> Vec<String> {
    args.iter()
        .filter(|arg| arg.as_str() != "--")
        .cloned()
        .collect()
}

/// Electron-builder targets keyed by upstream `sys.platform` value.
pub fn electron_targets(platform: &str) -> Option<&'static [&'static str]> {
    match platform {
        "win32" => Some(&["--win", "msix"]),
        "darwin" => Some(&["--mac", "dmg", "zip"]),
        "linux" => Some(&["--linux", "AppImage"]),
        _ => None,
    }
}

/// Same table for the current Rust host.
pub fn host_electron_targets() -> &'static [&'static str] {
    if cfg!(target_os = "windows") {
        electron_targets("win32").expect("win32 targets")
    } else if cfg!(target_os = "macos") {
        electron_targets("darwin").expect("darwin targets")
    } else {
        electron_targets("linux").expect("linux targets")
    }
}

/// Upstream `package_args`: prepared packager, native deps, targets, version.
pub fn package_args(
    packager: &Path,
    native_deps: &Path,
    version: &str,
    targets: &[&str],
) -> Vec<String> {
    let mut args = vec![
        "--prepared".to_string(),
        packager.to_string_lossy().into_owned(),
        "--native-deps".to_string(),
        native_deps.to_string_lossy().into_owned(),
    ];
    args.extend(targets.iter().map(|target| target.to_string()));
    args.push(format!("-c.extraMetadata.version={version}"));
    args
}

/// Upstream channel guard: channel builds need a `darwin-*`/`win32-*` target.
pub fn validate_channel_target(
    has_channel_request: bool,
    target: &str,
) -> Result<(), DesktopBuildError> {
    if has_channel_request && !(target.starts_with("darwin-") || target.starts_with("win32-")) {
        return Err(DesktopBuildError::ChannelTarget);
    }
    Ok(())
}

/// Upstream payload guard: non-light variants need prepared payload deps.
pub fn require_payload(variant: &str, has_payload: bool) -> Result<(), DesktopBuildError> {
    if variant != "light" && !has_payload {
        return Err(DesktopBuildError::PayloadMissing);
    }
    Ok(())
}

/// Upstream Store-quad condition: Windows, tag build, no channel request.
pub fn should_stamp_store_version(
    platform: &str,
    has_channel_request: bool,
    tag: Option<&str>,
) -> bool {
    platform == "win32" && !has_channel_request && tag.is_some()
}

/// Upstream Store version overrides for a canary/stable tag on Windows.
pub fn store_version_args(quad: &str) -> Vec<String> {
    vec![
        format!("-c.extraMetadata.shortVersion={quad}"),
        format!("-c.extraMetadata.shortVersionWindows={quad}"),
    ]
}

/// Upstream `args.variant or "bundled"` default.
pub fn resolve_variant(variant: Option<&str>) -> &str {
    variant.unwrap_or(DEFAULT_VARIANT)
}

/// Validate an explicit `--variant` value.
pub fn validate_variant(variant: &str) -> Result<&str, DesktopBuildError> {
    if VARIANTS.contains(&variant) {
        Ok(variant)
    } else {
        Err(DesktopBuildError::InvalidVariant(variant.to_string()))
    }
}

/// Snapshot of the admitted workspace artwork (`relative -> bytes`).
pub type AdmittedAssets = BTreeMap<PathBuf, Vec<u8>>;

/// Collect every admitted file under `assets`, keyed by relative path.
pub fn snapshot_assets(assets: &Path) -> std::io::Result<AdmittedAssets> {
    let mut admitted = AdmittedAssets::new();
    let mut stack = vec![assets.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let entries = match std::fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => continue,
            Err(err) => return Err(err),
        };
        for entry in entries {
            let entry = entry?;
            let path = entry.path();
            let file_type = entry.file_type()?;
            if file_type.is_dir() && !file_type.is_symlink() {
                stack.push(path);
            } else if file_type.is_file() || file_type.is_symlink() {
                let relative = path
                    .strip_prefix(assets)
                    .unwrap_or_else(|_| Path::new(""))
                    .to_path_buf();
                admitted.insert(relative, std::fs::read(&path)?);
            }
        }
    }
    Ok(admitted)
}

/// Copy the rendered `icons` tree over workspace `assets` (`dirs_exist_ok`).
pub fn install_flavored_assets(icons: &Path, assets: &Path) -> std::io::Result<()> {
    let mut stack = vec![icons.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let entries = match std::fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => continue,
            Err(err) => return Err(err),
        };
        for entry in entries {
            let entry = entry?;
            let source = entry.path();
            let relative = source
                .strip_prefix(icons)
                .unwrap_or_else(|_| Path::new(""))
                .to_path_buf();
            let dest = assets.join(&relative);
            let file_type = entry.file_type()?;
            if file_type.is_dir() && !file_type.is_symlink() {
                std::fs::create_dir_all(&dest)?;
                stack.push(source);
            } else if file_type.is_file() || file_type.is_symlink() {
                if let Some(parent) = dest.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                std::fs::copy(&source, &dest)?;
            }
        }
    }
    Ok(())
}

/// Hand the admitted checkout back: remove render-only files, restore bytes.
pub fn restore_flavored_assets(
    assets: &Path,
    admitted: &AdmittedAssets,
) -> std::io::Result<()> {
    let mut stack = vec![assets.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let entries = match std::fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => continue,
            Err(err) => return Err(err),
        };
        for entry in entries {
            let entry = entry?;
            let path = entry.path();
            let file_type = entry.file_type()?;
            if file_type.is_dir() && !file_type.is_symlink() {
                stack.push(path);
            } else if file_type.is_file() || file_type.is_symlink() {
                let relative = path
                    .strip_prefix(assets)
                    .unwrap_or_else(|_| Path::new(""))
                    .to_path_buf();
                if !admitted.contains_key(&relative) {
                    std::fs::remove_file(&path)?;
                }
            }
        }
    }
    for (relative, bytes) in admitted {
        let path = assets.join(relative);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&path, bytes)?;
    }
    Ok(())
}

/// Run `packaging` with the flavored render live, always handing the admitted
/// files back (upstream `flavored_assets` `try/finally`, including the
/// packaging-failed path the preparation test pins).
pub fn with_flavored_assets<F, T>(
    icons: &Path,
    assets: &Path,
    packaging: F,
) -> std::io::Result<T>
where
    F: FnOnce() -> T,
{
    let admitted = snapshot_assets(assets)?;
    install_flavored_assets(icons, assets)?;
    let result = packaging();
    restore_flavored_assets(assets, &admitted)?;
    Ok(result)
}

/// Parsed form of upstream `main()` argv (program name excluded).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesktopArgs {
    /// `--tag` release selector (exclusive with `--commit` upstream).
    pub tag: Option<String>,
    /// `--commit` commit-only build (upstream `dest="commit_build"`).
    pub commit_build: Option<String>,
    /// `--release-commit` admitted commit for a pending stable tag.
    pub release_commit: Option<String>,
    /// `--channel-request` admitted channel JSON.
    pub channel_request: Option<PathBuf>,
    /// `--variant` (`bundled`/`store`/`light`).
    pub variant: Option<String>,
    /// `--repo` checkout (defaults to `ROOT` upstream).
    pub repo: Option<PathBuf>,
    /// `--work` job directory.
    pub work: Option<PathBuf>,
    /// `--cache` inputs cache.
    pub cache: Option<PathBuf>,
    /// `--prepare-only` stops after preparation.
    pub prepare_only: bool,
    /// `--clean` removes previous outputs under the checkout lock.
    pub clean: bool,
    /// `--prepared` finished preparation record.
    pub prepared: Option<PathBuf>,
    /// Electron-builder passthrough (`--` separators already dropped).
    pub builder_args: Vec<String>,
}

fn take_value(
    flag: &str,
    rest: &mut std::slice::Iter<'_, String>,
) -> Result<String, DesktopBuildError> {
    rest.next()
        .cloned()
        .ok_or_else(|| DesktopBuildError::MissingValue(flag.to_string()))
}

/// Parse upstream `main()` argv. `argv` excludes the program name; both
/// `--flag value` and `--flag=value` are accepted. Unknown `--flag`s are
/// electron-builder passthrough (upstream `REMAINDER`), not errors.
pub fn parse_args(argv: &[String]) -> Result<DesktopArgs, DesktopBuildError> {
    let mut tag: Option<String> = None;
    let mut commit_build: Option<String> = None;
    let mut release_commit: Option<String> = None;
    let mut channel_request: Option<PathBuf> = None;
    let mut variant: Option<String> = None;
    let mut repo: Option<PathBuf> = None;
    let mut work: Option<PathBuf> = None;
    let mut cache: Option<PathBuf> = None;
    let mut prepare_only = false;
    let mut clean = false;
    let mut prepared: Option<PathBuf> = None;
    let mut builder_args: Vec<String> = Vec::new();

    let mut iter = argv.iter();
    while let Some(arg) = iter.next() {
        let (flag, inline) = match arg.split_once('=') {
            Some((flag, value)) => (flag, Some(value)),
            None => (arg.as_str(), None),
        };
        match flag {
            "--tag" => {
                let value = inline
                    .map(str::to_string)
                    .map_or_else(|| take_value(flag, &mut iter), Ok)?;
                tag = Some(value);
            }
            "--commit" => {
                let value = inline
                    .map(str::to_string)
                    .map_or_else(|| take_value(flag, &mut iter), Ok)?;
                commit_build = Some(value);
            }
            "--release-commit" => {
                let value = inline
                    .map(str::to_string)
                    .map_or_else(|| take_value(flag, &mut iter), Ok)?;
                release_commit = Some(value);
            }
            "--channel-request" => {
                let value = inline
                    .map(str::to_string)
                    .map_or_else(|| take_value(flag, &mut iter), Ok)?;
                channel_request = Some(PathBuf::from(value));
            }
            "--variant" => {
                let value = inline
                    .map(str::to_string)
                    .map_or_else(|| take_value(flag, &mut iter), Ok)?;
                validate_variant(&value)?;
                variant = Some(value);
            }
            "--repo" => {
                let value = inline
                    .map(str::to_string)
                    .map_or_else(|| take_value(flag, &mut iter), Ok)?;
                repo = Some(PathBuf::from(value));
            }
            "--work" => {
                let value = inline
                    .map(str::to_string)
                    .map_or_else(|| take_value(flag, &mut iter), Ok)?;
                work = Some(PathBuf::from(value));
            }
            "--cache" => {
                let value = inline
                    .map(str::to_string)
                    .map_or_else(|| take_value(flag, &mut iter), Ok)?;
                cache = Some(PathBuf::from(value));
            }
            "--prepared" => {
                let value = inline
                    .map(str::to_string)
                    .map_or_else(|| take_value(flag, &mut iter), Ok)?;
                prepared = Some(PathBuf::from(value));
            }
            "--prepare-only" => {
                if inline.is_some() {
                    builder_args.push(arg.clone());
                } else {
                    prepare_only = true;
                }
            }
            "--clean" => {
                if inline.is_some() {
                    builder_args.push(arg.clone());
                } else {
                    clean = true;
                }
            }
            "--" => {}
            _ if flag.starts_with('-') => builder_args.push(arg.clone()),
            _ => builder_args.push(arg.clone()),
        }
    }

    if let Some(prepared_path) = prepared.as_ref() {
        let _ = prepared_path;
        if tag.is_some()
            || commit_build.is_some()
            || release_commit.is_some()
            || channel_request.is_some()
            || prepare_only
            || work.is_some()
            || cache.is_some()
            || clean
        {
            return Err(DesktopBuildError::PreparedExclusive);
        }
    }
    let builder_args = clean_builder_args(&builder_args);
    if prepared.is_none() && prepare_only && !builder_args.is_empty() {
        return Err(DesktopBuildError::PrepareOnlyWithBuilderArgs);
    }

    Ok(DesktopArgs {
        tag,
        commit_build,
        release_commit,
        channel_request,
        variant,
        repo,
        work,
        cache,
        prepare_only,
        clean,
        prepared,
        builder_args,
    })
}
