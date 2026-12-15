//! Per-profile derived reads: the profiles-cache seam, raw YAML/config reads,
//! and the `profile.yaml` metadata read/write surface.
//!
//! PARITY: the back half of `hermes_cli/profiles.py` (cached reads, config
//! model, distribution meta, profile meta) plus its `profiles_cache` and
//! `hermes_cli.config` seams.

use std::collections::HashMap;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use serde_yaml::Value;

use super::err_io;
use super::{existing_profile_dir, strip_bom, ProfilesError};

// ── SEAM: hermes_cli.profiles_cache (unported key) ──────────────────────────

/// `(mtime_ns, size, inode)`, or None when the file is absent. The atomic
/// writers rename a temp file into place, so a rewrite always lands a new
/// inode even within one mtime tick. `inode` is fixed at 0 on Windows where
/// std does not expose it (documented divergence).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FileSig {
    mtime_ns: i64,
    size: u64,
    ino: u64,
}

pub(crate) fn file_signature(path: &Path) -> Option<FileSig> {
    let md = fs::metadata(path).ok()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        Some(FileSig { mtime_ns: md.mtime_ns(), size: md.len(), ino: md.ino() })
    }
    #[cfg(not(unix))]
    {
        let mtime_ns = md
            .modified()
            .ok()?
            .duration_since(std::time::UNIX_EPOCH)
            .ok()?
            .as_nanos() as i64;
        Some(FileSig { mtime_ns, size: md.len(), ino: 0 })
    }
}

/// One derived value per (path, kind); cached while the file signature holds.
#[derive(Debug, Clone, PartialEq)]
enum CachedValue {
    Distribution((Option<String>, Option<String>, Option<String>)),
    ConfigModel((Option<String>, Option<String>)),
    ProfileMeta(ProfileMeta),
}

/// SEAM: `hermes_cli.profiles_cache._PROFILE_FILE_CACHE` (max 512, cleared
/// wholesale on overflow). Only DERIVED values are cached, never a document a
/// caller could write back: the raw readers (`read_user_config_raw`,
/// `load_yaml_dict`) keep their uncached contract.
static PROFILE_FILE_CACHE: Mutex<Option<HashMap<(String, String), (FileSig, CachedValue)>>> =
    Mutex::new(None);
const PROFILE_FILE_CACHE_MAX: usize = 512;

fn with_profile_file_cache<T>(
    f: impl FnOnce(&mut HashMap<(String, String), (FileSig, CachedValue)>) -> T,
) -> T {
    let mut guard = PROFILE_FILE_CACHE.lock().unwrap();
    f(guard.get_or_insert_with(HashMap::new))
}

/// `compute()`'s value, reused while `path`'s signature is unchanged. A
/// missing file is never cached: reading it costs nothing, and one created
/// later must be picked up.
///
/// SEAM: `hermes_cli.profiles_cache._cached_profile_read` (its
/// `config_cache_version_or_none` variants collapse onto the same file
/// signature here; remote config backends are not ported).
fn cached_profile_read(
    path: &Path,
    kind: &str,
    compute: impl FnOnce() -> CachedValue,
) -> CachedValue {
    let Some(signature) = file_signature(path) else {
        return compute();
    };
    let key = (path.to_string_lossy().into_owned(), kind.to_string());
    with_profile_file_cache(|cache| {
        if let Some((cached_sig, value)) = cache.get(&key) {
            if *cached_sig == signature {
                return value.clone();
            }
        }
        let value = compute();
        if cache.len() >= PROFILE_FILE_CACHE_MAX {
            cache.clear();
        }
        cache.insert(key, (signature, value.clone()));
        value
    })
}

/// `value` as strict JSON, or `{}` when it cannot be one (unhashable YAML
/// keys): one hand-edited profile.yaml must not fail a list.
///
/// SEAM: `hermes_cli.profiles_cache.json_safe_dumps`.
pub(crate) fn json_safe_dumps(value: &serde_yaml::Value) -> String {
    serde_json::to_string(value).unwrap_or_else(|_| "{}".to_string())
}

// ── YAML reads ──────────────────────────────────────────────────────────────

/// Return the mapping in a YAML file, or None when missing/unreadable/not a
/// mapping.
///
/// SEAM: rides `hermes-utils::yaml::fast_safe_load` for `hermes_yaml.safe_load`.
pub(crate) fn load_yaml_dict(path: &Path) -> Option<Value> {
    if !path.is_file() {
        return None;
    }
    let text = fs::read_to_string(path).ok()?;
    match hermes_utils::yaml::fast_safe_load(strip_bom(&text)) {
        Ok(value @ Value::Mapping(_)) => Some(value),
        _ => None,
    }
}

/// Look up `key` in a mapping-shaped YAML `Value`.
pub(crate) fn map_get<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    value.as_mapping().and_then(|m| m.get(&Value::String(key.to_string())))
}

/// Python `str()` rendering of a YAML scalar (`True`, not `true`).
pub(crate) fn py_str(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Bool(true) => "True".to_string(),
        Value::Bool(false) => "False".to_string(),
        Value::Number(n) => n.to_string(),
        other => serde_yaml::to_string(other).unwrap_or_default().trim_end().to_string(),
    }
}

/// `str(value or "")` — Python falsiness falls back to the empty string.
pub(crate) fn py_str_or_empty(value: Option<&Value>) -> String {
    match value {
        Some(v) if python_bool(v) => py_str(v),
        _ => String::new(),
    }
}

/// Python `bool()` truthiness over a YAML value.
pub(crate) fn python_bool(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().map(|f| f != 0.0).unwrap_or(true),
        Value::String(s) => !s.is_empty(),
        Value::Sequence(s) => !s.is_empty(),
        Value::Mapping(m) => !m.is_empty(),
        Value::Tagged(_) => true,
    }
}

/// `x or y` over optional YAML values (Python falsiness, not Rust truthiness).
pub(crate) fn py_or<'a>(a: Option<&'a Value>, b: Option<&'a Value>) -> Option<&'a Value> {
    match a {
        Some(v) if python_bool(v) => Some(v),
        _ => b,
    }
}

// ── hermes_cli.config / config_backend seams ────────────────────────────────

/// SEAM: `hermes_cli.config.read_user_config_raw` — read a user `config.yaml`
/// EXACTLY as written (no defaults/overlay/expansion): the raw mapping
/// document, `Null` (the `{}` analog) when missing or not a mapping.
pub(crate) fn read_user_config_raw(config_path: &Path) -> Value {
    read_user_config_raw_result(config_path).unwrap_or(Value::Null)
}

/// `read_user_config_raw` with the upstream error split preserved
/// (`FileNotFoundError` -> empty document; OSError/UnicodeError vs YAMLError
/// are distinguished by the standalone memo in [`super::serving`]).
pub(crate) fn read_user_config_raw_result(config_path: &Path) -> Result<Value, ReadRawError> {
    let text = match fs::read_to_string(config_path) {
        Ok(text) => strip_bom(&text).to_string(),
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(Value::Null),
        Err(err) => return Err(ReadRawError::Io(err)),
    };
    match hermes_utils::yaml::fast_safe_load(&text) {
        Ok(value @ Value::Mapping(_)) => Ok(value),
        Ok(_) => Ok(Value::Null),
        Err(err) => Err(ReadRawError::Yaml(err)),
    }
}

pub(crate) enum ReadRawError {
    Io(std::io::Error),
    Yaml(serde_yaml::Error),
}

/// SEAM: `hermes_cli.config_backend.config_exists` — the file backend's check
/// (remote config backends are not ported).
pub(crate) fn config_exists(config_path: &Path) -> bool {
    config_path.exists()
}

// ── Per-profile reads ───────────────────────────────────────────────────────

/// `(name, version, source)` from `distribution.yaml`; `(None, None, None)` if
/// absent.
///
/// PARITY: `profiles._read_distribution_meta`.
pub(crate) fn read_distribution_meta(
    profile_dir: &Path,
) -> (Option<String>, Option<String>, Option<String>) {
    let path = profile_dir.join("distribution.yaml");
    let scalar = |v: Option<&Value>| match v {
        Some(Value::Null) | None => None,
        Some(v) => Some(py_str(v)),
    };
    match cached_profile_read(&path, "distribution", || {
        CachedValue::Distribution(match load_yaml_dict(&path) {
            Some(data) => {
                (
                    scalar(map_get(&data, "name")),
                    scalar(map_get(&data, "version")),
                    scalar(map_get(&data, "source")),
                )
            }
            None => (None, None, None),
        })
    }) {
        CachedValue::Distribution(result) => result,
        _ => (None, None, None),
    }
}

/// Read model/provider from a profile's config.yaml. Returns `(model, provider)`.
///
/// The user layer changes through the config backend, not necessarily on local
/// disk; the derived pair is cache-keyed by file signature (see the profiles
/// cache seam).
///
/// PARITY: `profiles._read_config_model`.
pub(crate) fn read_config_model(profile_dir: &Path) -> (Option<String>, Option<String>) {
    let config_path = profile_dir.join("config.yaml");
    if !config_exists(&config_path) {
        return (None, None);
    }
    match cached_profile_read(&config_path, "config-model", || {
        // load_config() targets the ACTIVE profile's home; read THIS profile's file raw.
        let cfg = read_user_config_raw(&config_path);
        let result = match map_get(&cfg, "model") {
            Some(Value::String(s)) => (Some(s.clone()), None),
            Some(model_cfg) if model_cfg.is_mapping() => {
                let model = py_or(map_get(model_cfg, "default"), map_get(model_cfg, "model"));
                (
                    model.map(py_str),
                    // `provider: null` reads as Python's None, not the string "None".
                    map_get(model_cfg, "provider").filter(|v| !v.is_null()).map(py_str),
                )
            }
            _ => (None, None),
        };
        CachedValue::ConfigModel(result)
    }) {
        CachedValue::ConfigModel(result) => result,
        _ => (None, None),
    }
}

// ── profile.yaml — per-profile metadata ─────────────────────────────────────

/// Per-profile metadata read from `profile.yaml`. Missing file -> empty
/// defaults, never an error; the kanban decomposer falls back to the profile
/// name.
///
/// PARITY: `profiles.read_profile_meta` (returns a struct instead of a dict).
#[derive(Debug, Clone, PartialEq)]
pub struct ProfileMeta {
    pub description: String,
    pub description_auto: bool,
    pub display_name: String,
    pub bot_title: String,
    /// Only `{"hermes-bots": {...}}`: other plugins' ui_meta stays off rosters.
    pub ui_meta: serde_json::Value,
    pub previous_names: Vec<String>,
}

/// Normalize the `previous_names` list from `profile.yaml`: strings only,
/// stripped, de-duplicated preserving order. Never raises.
///
/// PARITY: `profiles._clean_previous_names`.
pub(crate) fn clean_previous_names(raw: Option<&Value>) -> Vec<String> {
    let empty = Value::Null;
    let Value::Sequence(items) = raw.unwrap_or(&empty) else {
        return Vec::new();
    };
    let mut cleaned: Vec<String> = Vec::new();
    for item in items {
        let name = py_str_or_empty(Some(item)).trim().to_string();
        if !name.is_empty() && !cleaned.contains(&name) {
            cleaned.push(name);
        }
    }
    cleaned
}

/// Read `profile.yaml` -> `{description, description_auto, display_name,
/// bot_title, ui_meta, previous_names}` (empty defaults when
/// missing/unreadable). Never raises — a corrupt file on one profile must not
/// break `hermes profile list`.
///
/// PARITY: `profiles.read_profile_meta`.
pub fn read_profile_meta(profile_dir: &Path) -> ProfileMeta {
    let path = profile_dir.join("profile.yaml");
    match cached_profile_read(&path, "profile-meta", || {
        let data = load_yaml_dict(&path).unwrap_or(Value::Null);
        let ui_meta = map_get(&data, "ui_meta")
            .filter(|v| v.is_mapping())
            .cloned()
            .unwrap_or_else(|| Value::Mapping(serde_yaml::Mapping::new()));
        let bots = map_get(&ui_meta, "hermes-bots")
            .filter(|v| v.is_mapping())
            .cloned()
            .unwrap_or_else(|| Value::Mapping(serde_yaml::Mapping::new()));
        // The cached value carries ui_meta as a JSON string
        // (json_safe_dumps), then each caller parses its own copy.
        let mut bots_wrapper = serde_yaml::Mapping::new();
        if python_bool(&bots) {
            bots_wrapper.insert(Value::from("hermes-bots"), bots.clone());
        }
        let ui_meta_json = json_safe_dumps(&Value::Mapping(bots_wrapper));
        let bot_title = map_get(&bots, "title");
        CachedValue::ProfileMeta(ProfileMeta {
            description: py_str_or_empty(map_get(&data, "description")).trim().to_string(),
            description_auto: map_get(&data, "description_auto").map(python_bool).unwrap_or(false),
            display_name: py_str_or_empty(map_get(&data, "display_name")).trim().to_string(),
            bot_title: py_str_or_empty(bot_title).trim().to_string(),
            ui_meta: serde_json::from_str(&ui_meta_json).unwrap_or(serde_json::Value::Null),
            previous_names: clean_previous_names(map_get(&data, "previous_names")),
        })
    }) {
        CachedValue::ProfileMeta(meta) => meta,
        _ => unreachable!("cache kind mismatch"),
    }
}

/// Remove `key` from a mapping, preserving the order of the rest (Python
/// `dict.pop`; serde_yaml's own removal methods re-order).
fn mapping_remove(map: &mut serde_yaml::Mapping, key: &str) {
    let target = Value::String(key.to_string());
    *map = map.iter().filter(|(k, _)| *k != &target).map(|(k, v)| (k.clone(), v.clone())).collect();
}

/// Update `profile.yaml` in place: only passed fields are overwritten; the
/// file is created if missing. The profile directory itself must exist.
///
/// Atomic write: bare open("w") truncates before the dump, and the read path
/// swallows parse errors as `{}`, so a crashed write would silently drop
/// unspecified fields. See #51356.
///
/// PARITY: `profiles.write_profile_meta`.
pub fn write_profile_meta(
    profile_dir: &Path,
    description: Option<&str>,
    description_auto: Option<bool>,
    display_name: Option<&str>,
    previous_names: Option<&[String]>,
) -> Result<(), ProfilesError> {
    if !profile_dir.is_dir() {
        return Err(ProfilesError::NotFound(format!(
            "profile directory does not exist: {}",
            profile_dir.display()
        )));
    }
    let path = profile_dir.join("profile.yaml");
    let mut existing = match load_yaml_dict(&path) {
        Some(Value::Mapping(mapping)) => mapping,
        _ => serde_yaml::Mapping::new(),
    };
    if let Some(description) = description {
        existing.insert(Value::from("description"), Value::from(description.trim()));
    }
    if let Some(description_auto) = description_auto {
        existing.insert(Value::from("description_auto"), Value::from(description_auto));
    }
    if let Some(display_name) = display_name {
        // Empty string clears the key (falls back to the canonical id).
        if !display_name.trim().is_empty() {
            existing.insert(Value::from("display_name"), Value::from(display_name.trim()));
        } else {
            mapping_remove(&mut existing, "display_name");
        }
    }
    if let Some(previous_names) = previous_names {
        // Rename history for group-chat member sync (#110200): consumers match
        // stale persisted handles against the live roster via these names.
        let cleaned = clean_previous_names(Some(&Value::Sequence(
            previous_names.iter().map(Value::from).collect(),
        )));
        if !cleaned.is_empty() {
            existing.insert(
                Value::from("previous_names"),
                Value::Sequence(cleaned.into_iter().map(Value::from).collect()),
            );
        } else {
            mapping_remove(&mut existing, "previous_names");
        }
    }
    // Atomic write (see doc comment).
    hermes_utils::yaml::atomic_yaml_write(&path, &Value::Mapping(existing), false, None, None)
        .map_err(err_io)
}

/// `display_name (canonical_id)`, or the bare id when no display name is set
/// (or it equals the id) — byte-for-byte the pre-feature rendering.
///
/// PARITY: `profiles.format_profile_label`.
pub fn format_profile_label(name: &str, display_name: Option<&str>) -> String {
    let dn = display_name.unwrap_or("").trim();
    if !dn.is_empty() && dn != name {
        format!("{dn} ({name})")
    } else {
        name.to_string()
    }
}

/// Set (or clear, with `""`) a presentation-only display name. Returns the
/// stored value; errors over 64 chars.
///
/// PARITY: `profiles.set_profile_display_name`.
pub fn set_profile_display_name(
    profile_name: &str,
    display_name: &str,
) -> Result<String, ProfilesError> {
    let (_canon, profile_dir) = existing_profile_dir(profile_name)?;
    let cleaned = display_name.trim();
    if cleaned.chars().count() > 64 {
        return Err(ProfilesError::Value(format!(
            "Display name too long ({} chars, max 64).",
            cleaned.chars().count()
        )));
    }
    write_profile_meta(&profile_dir, None, None, Some(cleaned), None)?;
    Ok(cleaned.to_string())
}
