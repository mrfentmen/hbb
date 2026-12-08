//! Win32 launcher mint contract, ported from
//! `scripts/build/mint_launchers.py` @ a6d60ed (111 LOC).
//!
//! Upstream mints one `<name>.exe` per entry with distlib's `ScriptMaker`
//! (top-level `distlib`, else `pip._vendor.distlib`), driven entirely by
//! environment set by `scripts/build/launchers.py::write_launchers`
//! (the Windows arm): `HERMES_MINT_BIN_DIR`, `HERMES_MINT_SPECS`,
//! `HERMES_MINT_WRAPPER`, `HERMES_MINT_PYTHON`. The shebang carries the
//! literal `<launcher_dir>\..\…` prefix, resolved by the launcher stub
//! against its own directory at run time (relocatability).
//!
//! Relationship to sibling rows (do NOT merge):
//! - `scripts/build/launchers.py` (row `build/launchers`, a different row)
//!   is the CALLER: it renders the wrapper, builds this env, and spawns
//!   `mint_launchers.py` with the payload's own store python. This module
//!   owns only the mint side of that env contract.
//! - `scripts/build/termux/launchers` (row 103 `termux/launchers`) is
//!   unrelated (POSIX/Android trampolines, not win32 distlib exes).
//!
//! Oracle: `tests/scripts/test_mint_launchers.py` (Windows-only live
//! tests: exactly one exe per spec, shebang placeholder, relocated run
//! forwards the exit code, non-placeholder shebang rejected).
//!
//! DOCUMENTED DIVERGENCE: distlib PE-stub stamping has no Rust equivalent
//! in this crate. Rust owns the portable contract — env parsing and
//! validation, spec parsing, entry-spec rendering, expected-path
//! computation, wrapper loading (UTF-8 BOM tolerant), and versioned-twin
//! classification/removal. Emitting the `.exe` bytes still runs through
//! the upstream Python mint, invoked by `launchers.py` as before.

use std::collections::HashMap;
use std::fmt;
use std::path::{Path, PathBuf};

/// Env var carrying the absolute output dir (`agent-payload/bin`).
pub const ENV_BIN_DIR: &str = "HERMES_MINT_BIN_DIR";
/// Env var carrying the JSON spec list (`[{name, module, func}]`).
pub const ENV_SPECS: &str = "HERMES_MINT_SPECS";
/// Env var carrying the rendered wrapper path (one file, read per spec).
pub const ENV_WRAPPER: &str = "HERMES_MINT_WRAPPER";
/// Env var carrying the bin-relative store python, backslashes.
pub const ENV_PYTHON: &str = "HERMES_MINT_PYTHON";

/// Required shebang prefix: `<launcher_dir>\..\` (backslashes).
/// The literal survives minting and is resolved by the launcher stub
/// against its own directory at run time.
pub const SHEBANG_PREFIX: &str = "<launcher_dir>\\..\\";

/// One launcher entry; mirrors one `[project.scripts]` row
/// (`{"name": exe stem, "module": dotted module, "func": entry fn}`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MintSpec {
    pub name: String,
    pub module: String,
    pub func: String,
}

/// Parsed mint run: where to write, what to mint, with which shebang,
/// reading the wrapper from disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MintConfig {
    pub bin_dir: PathBuf,
    pub specs: Vec<MintSpec>,
    pub shebang_python: String,
    pub wrapper_path: PathBuf,
}

/// Typed failure for every upstream `SystemExit`/traceback exit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MintLaunchersError {
    /// A required `HERMES_MINT_*` var is absent.
    MissingEnv(&'static str),
    /// `HERMES_MINT_SPECS` is not a JSON list of `{name, module, func}`.
    InvalidSpecs(String),
    /// `HERMES_MINT_BIN_DIR` is not absolute.
    BinDirNotAbsolute(String),
    /// `HERMES_MINT_PYTHON` lacks the `<launcher_dir>\..\` prefix.
    ShebangNotRelocatable(String),
    /// The wrapper file cannot be read or decoded.
    WrapperUnreadable { path: String, reason: String },
    /// distlib's return list lacks the expected plain `<name>.exe`.
    MintDidNotWrite { expected: String, got: Vec<String> },
    /// Filesystem failure (bin-dir creation, twin removal).
    Io(String),
}

impl fmt::Display for MintLaunchersError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingEnv(var) => write!(f, "missing required env var: {var}"),
            Self::InvalidSpecs(reason) => write!(f, "invalid HERMES_MINT_SPECS: {reason}"),
            Self::BinDirNotAbsolute(dir) => {
                write!(f, "HERMES_MINT_BIN_DIR must be absolute, got: {dir}")
            }
            Self::ShebangNotRelocatable(got) => write!(
                f,
                "HERMES_MINT_PYTHON must be <launcher_dir>\\..\\payload-relative (backslashes), got: {got}"
            ),
            Self::WrapperUnreadable { path, reason } => {
                write!(f, "cannot read wrapper {path}: {reason}")
            }
            Self::MintDidNotWrite { expected, got } => {
                write!(f, "distlib did not write {expected}: {got:?}")
            }
            Self::Io(reason) => write!(f, "{reason}"),
        }
    }
}

impl std::error::Error for MintLaunchersError {}

/// Upstream `shebang_python.startswith("<launcher_dir>\\..\\")`.
pub fn is_relocatable_shebang(shebang_python: &str) -> bool {
    shebang_python.starts_with(SHEBANG_PREFIX)
}

/// Upstream `os.path.isabs` gate on the output dir.
pub fn validate_bin_dir(bin_dir: &Path) -> Result<(), MintLaunchersError> {
    if bin_dir.is_absolute() {
        Ok(())
    } else {
        Err(MintLaunchersError::BinDirNotAbsolute(
            bin_dir.display().to_string(),
        ))
    }
}

/// The entry line handed to `maker.make()`: `"name = module:func"`.
/// The wrapper text itself is fully pre-rendered, so the module/func
/// only travel inside this string (upstream `_get_script_text` ignores
/// the parsed entry and returns the wrapper).
pub fn entry_spec_text(spec: &MintSpec) -> String {
    format!("{} = {}:{}", spec.name, spec.module, spec.func)
}

/// Expected payload path: `<bin_dir>/<name>.exe` (exactly one per entry;
/// distlib's python-versioned twin is removed by the caller).
pub fn plain_exe_path(bin_dir: &Path, name: &str) -> PathBuf {
    bin_dir.join(format!("{name}.exe"))
}

/// Parse `HERMES_MINT_SPECS`: a JSON list of `{name, module, func}`
/// string objects. Every field is required and must be non-empty.
pub fn parse_specs(json_str: &str) -> Result<Vec<MintSpec>, MintLaunchersError> {
    let value: serde_json::Value =
        serde_json::from_str(json_str).map_err(|e| MintLaunchersError::InvalidSpecs(e.to_string()))?;
    let list = value
        .as_array()
        .ok_or_else(|| MintLaunchersError::InvalidSpecs("expected a JSON list".to_string()))?;
    let mut specs = Vec::with_capacity(list.len());
    for (i, item) in list.iter().enumerate() {
        let field = |key: &str| {
            item.get(key)
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .ok_or_else(|| {
                    MintLaunchersError::InvalidSpecs(format(
                        "spec index {i} needs non-empty string field {key:?}"
                    ))
                })
        };
        specs.push(MintSpec {
            name: field("name")?,
            module: field("module")?,
            func: field("func")?,
        });
    }
    Ok(specs)
}

/// Upstream opens the wrapper with `encoding="utf-8-sig"`: strip one
/// leading BOM when present, pass everything else through untouched.
pub fn strip_utf8_bom(text: &str) -> &str {
    text.strip_prefix('\u{FEFF}').unwrap_or(text)
}

/// Read the rendered wrapper file, tolerating a BOM the JS renderer
/// might prepend (upstream opens every spec iteration; the bytes are
/// identical, so one read per run is equivalent).
pub fn load_wrapper_text(wrapper_path: &Path) -> Result<String, MintLaunchersError> {
    let bytes = std::fs::read(wrapper_path).map_err(|e| MintLaunchersError::WrapperUnreadable {
        path: wrapper_path.display().to_string(),
        reason: e.to_string(),
    })?;
    let text = String::from_utf8(bytes).map_err(|e| MintLaunchersError::WrapperUnreadable {
        path: wrapper_path.display().to_string(),
        reason: e.to_string(),
    })?;
    Ok(strip_utf8_bom(&text).to_string())
}

/// Parse and validate the four-var env contract into a [`MintConfig`].
/// Mirrors `main()`'s reads and its two `SystemExit` gates.
pub fn config_from_map(env: &HashMap<String, String>) -> Result<MintConfig, MintLaunchersError> {
    let get = |var: &'static str| {
        env.get(var)
            .cloned()
            .ok_or(MintLaunchersError::MissingEnv(var))
    };
    let bin_dir = PathBuf::from(get(ENV_BIN_DIR)?);
    let specs = parse_specs(&get(ENV_SPECS)?)?;
    let wrapper_path = PathBuf::from(get(ENV_WRAPPER)?);
    let shebang_python = get(ENV_PYTHON)?;
    validate_bin_dir(&bin_dir)?;
    if !is_relocatable_shebang(&shebang_python) {
        return Err(MintLaunchersError::ShebangNotRelocatable(shebang_python));
    }
    Ok(MintConfig {
        bin_dir,
        specs,
        shebang_python,
        wrapper_path,
    })
}

/// Read the live process environment (production entry; tests use
/// [`config_from_map`] with an explicit map).
pub fn config_from_env() -> Result<MintConfig, MintLaunchersError> {
    let mut map = HashMap::new();
    for var in [ENV_BIN_DIR, ENV_SPECS, ENV_WRAPPER, ENV_PYTHON] {
        if let Ok(value) = std::env::var(var) {
            map.insert(var.to_string(), value);
        }
    }
    config_from_map(&map)
}

/// Expected plain path per spec, in order (what `main()` returns).
pub fn planned_outputs(config: &MintConfig) -> Vec<PathBuf> {
    config
        .specs
        .iter()
        .map(|spec| plain_exe_path(&config.bin_dir, &spec.name))
        .collect()
}

/// Split distlib's return list into the expected plain exe plus the
/// versioned twins to delete. Upstream compares `os.path.abspath`
/// lexically; both sides here are already absolute (bin_dir is gated
/// absolute and distlib returns paths under it), so plain string
/// equality is the same comparison. Returns the twin paths; errors
/// when the plain exe is absent (upstream `SystemExit`).
pub fn split_plain_and_twins(
    filenames: &[PathBuf],
    plain: &Path,
) -> Result<Vec<PathBuf>, MintLaunchersError> {
    let plain_str = plain.display().to_string();
    if !filenames.iter().any(|f| f == plain) {
        return Err(MintLaunchersError::MintDidNotWrite {
            expected: plain_str,
            got: filenames.iter().map(|f| f.display().to_string()).collect(),
        });
    }
    Ok(filenames.iter().filter(|f| *f != plain).cloned().collect())
}

/// `os.makedirs(bin_dir, exist_ok=True)` before minting.
pub fn ensure_bin_dir(bin_dir: &Path) -> Result<(), MintLaunchersError> {
    std::fs::create_dir_all(bin_dir).map_err(|e| {
        MintLaunchersError::Io(format!("cannot create {}: {e}", bin_dir.display()))
    })
}

/// Delete the versioned twins, keeping exactly one name per entry.
pub fn remove_twins(twins: &[PathBuf]) -> Result<(), MintLaunchersError> {
    for twin in twins {
        std::fs::remove_file(twin).map_err(|e| {
            MintLaunchersError::Io(format!("cannot remove twin {}: {e}", twin.display()))
        })?;
    }
    Ok(())
}

/// Render the stdout `main()` prints: one minted path per line.
pub fn render_mint_summary(minted: &[PathBuf]) -> String {
    minted
        .iter()
        .map(|p| p.display().to_string())
        .collect::<Vec<_>>()
        .join("\n")
}
