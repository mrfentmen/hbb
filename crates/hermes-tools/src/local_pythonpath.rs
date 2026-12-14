//! Hermes-owned PYTHONPATH stripping for child processes.
//!
//! PARITY: `terminal_backends.local_pythonpath` @ a6d60ed (162 lines).
//!
//! Launchers prepend the repo root and the Hermes venv's site-packages so a
//! backend can `import tools`. Leaked into a child Python of a DIFFERENT
//! version those entries load the backend's C extensions and crash. Only
//! entries proven Hermes-owned by *path provenance* are removed — never by a
//! cross-version heuristic, and never a descendant of an owned directory.
//!
//! DIVERGENCE: CPython runtime facts (`site.getsitepackages()`, `sys.prefix`,
//! `sys.version_info`) and PM's install-state selection have no Rust process
//! equivalent. The caller supplies them as `HermesState` / `RuntimeProvenance`
//! data read from real install state; with no provenance this module strips
//! nothing (fail-closed), rather than guessing ownership from path shape.
//! The path comparison, alias recovery, runtime-venv validation, entry
//! filtering and marker removal are the upstream behavior.

use std::collections::HashMap;
use std::ffi::OsStr;
use std::fs;
use std::path::{Component, Path, PathBuf};

/// Venv marker vars owned by the Hermes runtime, removed after PYTHONPATH
/// filtering. PARITY: `local_env_policy._ACTIVE_VENV_MARKER_VARS`.
pub const ACTIVE_VENV_MARKER_VARS: [&str; 3] = ["VIRTUAL_ENV", "CONDA_PREFIX", "PYTHONHOME"];

/// Caches and interpreter facts owned by `terminal_backends.local` upstream.
/// `site_packages` is `None` until the first lookup, exactly like the lazy
/// upstream module global.
#[derive(Debug, Default)]
pub struct HermesState {
    /// Exact repo-root spellings emitted by Hermes launchers.
    pub repo_root_aliases: Vec<PathBuf>,
    /// Whether the running interpreter is itself a venv.
    pub in_venv: bool,
    /// `site.getsitepackages()` as captured by the launcher.
    pub interpreter_site_packages: Vec<PathBuf>,
    /// `sys.prefix`, used only when `in_venv` and no site list was captured.
    pub python_prefix: Option<PathBuf>,
    /// `sys.version_info[:2]`, used only by the prefix fallback.
    pub python_version: Option<(u32, u32)>,
    /// Lazy cache of the interpreter-owned site-packages.
    pub site_packages: Option<Vec<PathBuf>>,
}

/// Real PM facts the caller reads from install state. A missing `None` means
/// that producer does not exist — never "unknown but trusted".
#[derive(Debug, Default)]
pub struct RuntimeProvenance {
    /// PM's committed `facts.json` path.
    pub runtime_facts_path: PathBuf,
    /// `selected_venv(project_root)`, valid when `facts.json` is present.
    pub selected_venv: Option<PathBuf>,
    /// `payload_venv(project_root)`; `None` on error or no payload.
    pub payload_venv: Option<PathBuf>,
    /// Caller's Python version when a venv does not declare one.
    pub python_version: Option<(u32, u32)>,
}

fn path_sep() -> char {
    if cfg!(windows) {
        ';'
    } else {
        ':'
    }
}

/// Compare path spellings with host filesystem case semantics: lowercased
/// components on Windows, exact on POSIX; `.` and duplicate separators
/// collapse, `..` is kept. PARITY: `_same_path`.
pub fn same_path(left: &Path, right: &Path) -> bool {
    normalized_parts(left) == normalized_parts(right)
}

fn normalized_parts(path: &Path) -> Vec<String> {
    path.components()
        .filter_map(|component| match component {
            Component::CurDir => None,
            other => {
                let part = other.as_os_str().to_string_lossy();
                Some(if cfg!(windows) {
                    part.to_lowercase()
                } else {
                    part.into_owned()
                })
            }
        })
        .collect()
}

/// Lexical `.` / `..` / separator cleanup for paths that do not exist.
fn lexical_normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if out.file_name().is_some() {
                    out.pop();
                } else if !out.has_root() {
                    out.push("..");
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// `Path.resolve()` with a non-strict fallback for missing descendants.
fn resolve_path(path: &Path) -> PathBuf {
    if let Ok(canonical) = fs::canonicalize(path) {
        return canonical;
    }
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .unwrap_or_default()
            .join(path)
    };
    let mut base = absolute.as_path();
    let mut suffix: Vec<&OsStr> = Vec::new();
    while !base.exists() {
        match (base.file_name(), base.parent()) {
            (Some(name), Some(parent)) => {
                suffix.push(name);
                base = parent;
            }
            _ => break,
        }
    }
    let mut resolved = fs::canonicalize(base).unwrap_or_else(|_| lexical_normalize(base));
    for part in suffix.iter().rev() {
        resolved.push(part);
    }
    lexical_normalize(&resolved)
}

/// `commonpath([home, root]) == home` on normcased components.
fn is_prefix(home: &Path, root: &Path) -> bool {
    let home_parts = normalized_parts(home);
    let root_parts = normalized_parts(root);
    root_parts.len() >= home_parts.len() && root_parts[..home_parts.len()] == home_parts[..]
}

/// Exact repo-root spellings emitted by launchers. Mirrors
/// `gateway_windows._preserve_hermes_home_path`: a physical path under the
/// resolved HERMES_HOME maps back to the configured spelling; a repo-level
/// junction is accepted only when a strict resolve proves exact identity.
/// A profile home (`<root>/profiles/<name>`) also contributes its grandparent.
pub fn build_hermes_repo_root_aliases(
    resolved_root: &Path,
    lexical_root: &Path,
    configured_home: &Path,
) -> Vec<PathBuf> {
    let mut candidates = vec![resolved_root.to_path_buf(), lexical_root.to_path_buf()];
    let mut homes = vec![configured_home.to_path_buf()];
    if configured_home.parent().and_then(Path::file_name) == Some(OsStr::new("profiles")) {
        if let Some(root) = configured_home.parent().and_then(Path::parent) {
            homes.push(root.to_path_buf());
        }
    }

    for home in &homes {
        let resolved_home = resolve_path(home);
        if is_prefix(&resolved_home, resolved_root) {
            if let Ok(relative) = resolved_root.strip_prefix(&resolved_home) {
                candidates.push(home.join(relative));
            }
        }
    }

    if let Some(repo_name) = resolved_root.file_name() {
        for home in &homes {
            let repo_candidate = home.join(repo_name);
            if let (Ok(candidate), Ok(root)) = (
                fs::canonicalize(&repo_candidate),
                fs::canonicalize(resolved_root),
            ) {
                if candidate == root {
                    candidates.push(repo_candidate);
                }
            }
        }
    }

    let mut aliases: Vec<PathBuf> = Vec::new();
    for candidate in candidates {
        if !aliases.iter().any(|existing| same_path(existing, &candidate)) {
            aliases.push(candidate);
        }
    }
    aliases
}

fn parse_major_minor(value: &str) -> Option<(u32, u32)> {
    let (major, rest) = value.split_once('.')?;
    let (minor, _) = rest.split_once('.').unwrap_or((rest, ""));
    Some((major.trim().parse().ok()?, minor.trim().parse().ok()?))
}

/// The venv's own Python version: `pyvenv.cfg` first, then `<venv>/lib/python3*`.
fn venv_python_version(venv: &Path, fallback: Option<(u32, u32)>) -> Option<(u32, u32)> {
    if let Ok(text) = fs::read_to_string(venv.join("pyvenv.cfg")) {
        for line in text.lines() {
            if let Some((key, value)) = line.split_once('=') {
                let key = key.trim().trim_start_matches('\u{feff}');
                if key == "version" || key == "version_info" {
                    if let Some(version) = parse_major_minor(value) {
                        return Some(version);
                    }
                }
            }
        }
    }
    if let Ok(entries) = fs::read_dir(venv.join("lib")) {
        let mut names: Vec<String> = entries
            .filter_map(Result::ok)
            .filter_map(|entry| entry.file_name().into_string().ok())
            .filter(|name| name.starts_with("python3"))
            .collect();
        names.sort();
        for name in names {
            if let Some(version) = parse_major_minor(name.trim_start_matches("python")) {
                return Some(version);
            }
        }
    }
    fallback
}

/// `pm.environments.site_packages`: Windows uses `Lib`; POSIX dates the tree
/// from the venv's own interpreter, not the caller's.
fn site_packages_for_venv(venv: &Path, provenance: &RuntimeProvenance) -> Option<PathBuf> {
    if cfg!(windows) {
        return Some(venv.join("Lib").join("site-packages"));
    }
    venv_python_version(venv, provenance.python_version)
        .map(|(major, minor)| venv.join(format!("lib/python{major}.{minor}/site-packages")))
}

/// Producer-owned runtime venv, or `None`. `VIRTUAL_ENV` alone is never
/// provenance: require a committed generation, a real sealed payload venv,
/// or the legacy `<repo>/venv` layout with a real `pyvenv.cfg`.
/// PARITY: `_validated_runtime_venv`.
pub fn validated_runtime_venv(
    env: &HashMap<String, String>,
    provenance: &RuntimeProvenance,
    aliases: &[PathBuf],
) -> Option<PathBuf> {
    if provenance.runtime_facts_path.is_file() {
        return provenance.selected_venv.clone();
    }
    if let Some(shipped) = &provenance.payload_venv {
        if shipped.join("pyvenv.cfg").is_file() {
            return Some(shipped.clone());
        }
    }
    let raw = env.get("VIRTUAL_ENV")?;
    if raw.is_empty() {
        return None;
    }
    let candidate = PathBuf::from(raw);
    if !aliases
        .iter()
        .any(|root| same_path(&candidate, &root.join("venv")))
    {
        return None;
    }
    if candidate.join("pyvenv.cfg").is_file() {
        Some(candidate)
    } else {
        None
    }
}

/// Exact site-packages dirs owned by the Hermes runtime, cached like the
/// upstream module global. PARITY: `_get_hermes_site_packages`.
pub fn get_hermes_site_packages(
    env: &HashMap<String, String>,
    state: &mut HermesState,
    provenance: &RuntimeProvenance,
) -> Vec<PathBuf> {
    if state.site_packages.is_none() {
        let mut result: Vec<PathBuf> = Vec::new();
        if state.in_venv {
            result.extend(state.interpreter_site_packages.iter().cloned());
            if result.is_empty() {
                if let Some(prefix) = &state.python_prefix {
                    if cfg!(windows) {
                        result.push(prefix.join("Lib").join("site-packages"));
                    } else if let Some((major, minor)) = state.python_version {
                        result.push(
                            prefix
                                .join("lib")
                                .join(format!("python{major}.{minor}"))
                                .join("site-packages"),
                        );
                    }
                }
            }
        }
        state.site_packages = Some(result);
    }
    let mut result = state.site_packages.clone().unwrap_or_default();
    if let Some(venv) = validated_runtime_venv(env, provenance, &state.repo_root_aliases) {
        if let Some(runtime_site_packages) = site_packages_for_venv(&venv, provenance) {
            if !result
                .iter()
                .any(|existing| same_path(existing, &runtime_site_packages))
            {
                result.push(runtime_site_packages);
            }
        }
    }
    result
}

/// Remove Hermes-owned PYTHONPATH entries, returning the exact entries
/// removed for logging. PARITY: `_strip_hermes_owned_pythonpath`.
///
/// Everything else — user libs, Nix plugin paths, a `pythonX.Y/site-packages`
/// entry for a DIFFERENT child version — survives byte-for-byte. Empty
/// components (cwd) survive; ownership is exact provenance, never a prefix
/// test on the string.
pub fn strip_hermes_owned_pythonpath(
    env: &mut HashMap<String, String>,
    state: &mut HermesState,
    provenance: &RuntimeProvenance,
) -> Vec<String> {
    let Some(pp) = env.get("PYTHONPATH").cloned() else {
        return Vec::new();
    };
    if pp.is_empty() {
        return Vec::new();
    }
    let mut owned_paths = get_hermes_site_packages(env, state, provenance);
    owned_paths.extend(state.repo_root_aliases.iter().cloned());
    let entries: Vec<&str> = pp.split(path_sep()).collect();
    let stripped: Vec<String> = entries
        .iter()
        .filter(|entry| {
            !entry.is_empty()
                && owned_paths
                    .iter()
                    .any(|owned| same_path(Path::new(entry), owned))
        })
        .map(|entry| (*entry).to_string())
        .collect();
    if stripped.is_empty() {
        return stripped;
    }
    let kept: Vec<&str> = entries
        .iter()
        .copied()
        .filter(|entry| !stripped.iter().any(|owned| owned == entry))
        .collect();
    if !kept.is_empty() {
        env.insert("PYTHONPATH".to_string(), kept.join(&path_sep().to_string()));
    } else {
        env.remove("PYTHONPATH");
    }
    log::debug!("Stripped Hermes-owned entries from PYTHONPATH: {stripped:?}");
    stripped
}

/// Strip owned PYTHONPATH entries first, then runtime marker vars. Order is
/// load-bearing: the Windows base-interpreter launch needs `VIRTUAL_ENV` to
/// prove ownership before it is removed.
/// PARITY: `_strip_hermes_owned_pythonpath_and_runtime_markers`.
pub fn strip_hermes_owned_pythonpath_and_runtime_markers(
    env: &mut HashMap<String, String>,
    state: &mut HermesState,
    provenance: &RuntimeProvenance,
) -> Vec<String> {
    let stripped = strip_hermes_owned_pythonpath(env, state, provenance);
    for marker in ACTIVE_VENV_MARKER_VARS {
        env.remove(marker);
    }
    stripped
}
