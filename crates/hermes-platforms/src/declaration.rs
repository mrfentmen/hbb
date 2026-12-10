//! Declaration parser: the `app:` / `requires:` blocks of a server declaration.
//!
//! PARITY SCOPE: `hermes_platform/declaration.py` @ `a6d60ed` (parse, registry, labels).
//! Raw manifests arrive as already-decoded `serde_json::Value` (upstream: already-decoded
//! YAML → Python objects); `Value::Null` plays the role of Python `None`.
//!
//! ## Intentional divergences
//!
//! - **Carried resolver types.** Upstream imports `AppDef`, `AppLocation` and
//!   `LOCATION_KINDS` from `hermes_platform.resolver.app` (separate inventory row,
//!   `port_status: missing` at the time of writing). This module carries those *data*
//!   structures 1:1 (`AppLocation`, `AppDef`, `LocationSpec`, [`location_kinds`],
//!   [`LOCATION_KIND_KEYS`]) so the declaration surface is complete. The resolver
//!   machinery around them (`locate`/`inspect`/`probe`, glob, winreg, plist, http) is
//!   **not** ported here; when the resolver row lands, these types should move there.
//! - **Regex-free validators.** No regex dependency: `KEY_NAME_RE` (exported upstream)
//!   is [`key_name_re_fullmatch`], `ENDPOINT_PATH_RE` and `_VERSION_RE` are
//!   `endpoint_path_re_fullmatch` / `version_re_fullmatch` (private). `_VERSION_RE`'s
//!   `\d` matches Unicode decimal digits in Python; here only ASCII digits, which
//!   upstream manifests never exceed.
//! - **Non-string scalars in string fields.** Python coerces via `str(...)`
//!   (`str(5)` → `"5"`, `str(None)` → `"None"`); here a non-string scalar in
//!   `display_name_prefix`, `path`, `endpoint_path` or a `*_key` is treated as absent.
//!   JSON/YAML manifests carry these fields as strings only.
//! - **Registry value semantics.** `lookup` returns a cloned `Declaration` (upstream
//!   returns the registered object). The module-level `on_change` attribute becomes
//!   [`set_on_change`]; notify still fires after the registry lock is released, once
//!   per successful mutation (`register`, `unregister`, `clear`), even when the entry
//!   was absent.
//! - **Multi-OS error order.** `per_os` is a `BTreeMap`; when several OS blocks are
//!   each invalid, the error names the alphabetically first one (upstream: insertion
//!   order). Single-invalid-block behavior is identical.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, RwLock};

use serde_json::Value;
use thiserror::Error;

/// Declaration parse/validation failure. Upstream: `DeclarationError(ValueError)`; the
/// message text is the observable surface and is replicated verbatim (including Python
/// tuple/list reprs inside it).
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{message}")]
pub struct DeclarationError {
    pub message: String,
}

impl DeclarationError {
    fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

/// One place to look. Upstream: `hermes_platform.resolver.app.AppLocation` (carried
/// here; see the module divergences). `kind` is `"path"` or a [`location_kinds`] key;
/// `file` is joined onto an uninstall entry's `InstallLocation`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppLocation {
    pub kind: String,
    pub value: String,
    pub file: String,
}

/// One application on one OS. Upstream: `hermes_platform.resolver.app.AppDef`; paths use
/// `%VAR%` and `~`, expansion happens at lookup (resolver row, not here).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppDef {
    pub app_id: String,
    pub os_family: String,
    pub presence: String,
    pub locations: Vec<AppLocation>,
    pub version_kind: String,
    pub version_arg: String,
    pub liveness_kind: String,
    pub liveness_path: String,
    pub liveness_pid_key: String,
    pub liveness_url_key: String,
    pub liveness_token_key: String,
    pub endpoint_path: String,
}

/// A location kind a declaration names in a mapping. Upstream:
/// `hermes_platform.resolver.app.LocationSpec` minus the `locate` machinery this row
/// does not use. `only_on` is the one OS family it is valid under (`None`: any), `key`
/// names the mapping field holding what to find, `yields` is the presence it finds, and
/// `needs_file` says the mapping also carries a relative `file`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocationSpec {
    pub only_on: Option<&'static str>,
    pub key: &'static str,
    pub yields: &'static str,
    pub needs_file: bool,
}

/// Sorted keys of upstream `LOCATION_KINDS` (order used in the "must be a path or a
/// mapping with kind one of …" error).
pub const LOCATION_KIND_KEYS: [&str; 5] = [
    "app_bundle",
    "command",
    "flatpak",
    "snap",
    "uninstall_registry",
];

/// Upstream `LOCATION_KINDS[kind]` metadata lookup.
pub fn location_kinds(kind: &str) -> Option<&'static LocationSpec> {
    const COMMAND: LocationSpec = LocationSpec {
        only_on: None,
        key: "name",
        yields: "executable",
        needs_file: false,
    };
    const UNINSTALL_REGISTRY: LocationSpec = LocationSpec {
        only_on: Some("win32"),
        key: "display_name_prefix",
        yields: "executable",
        needs_file: true,
    };
    const APP_BUNDLE: LocationSpec = LocationSpec {
        only_on: Some("darwin"),
        key: "name",
        yields: "bundle",
        needs_file: false,
    };
    const FLATPAK: LocationSpec = LocationSpec {
        only_on: Some("linux"),
        key: "app_id",
        yields: "executable",
        needs_file: false,
    };
    const SNAP: LocationSpec = LocationSpec {
        only_on: Some("linux"),
        key: "name",
        yields: "executable",
        needs_file: false,
    };
    match kind {
        "command" => Some(&COMMAND),
        "uninstall_registry" => Some(&UNINSTALL_REGISTRY),
        "app_bundle" => Some(&APP_BUNDLE),
        "flatpak" => Some(&FLATPAK),
        "snap" => Some(&SNAP),
        _ => None,
    }
}

/// `requires.gpu` values and how a sentence names them. Only NVIDIA: `facts.gpu_class()`
/// reports the highest-priority vendor present, which answers "is an NVIDIA GPU here"
/// exactly and would not answer it for AMD or Intel on a machine that also has an
/// NVIDIA GPU.
pub const GPU_LABELS: &[(&str, &str)] = &[("nvidia", "an NVIDIA GPU")];

/// How a user-facing sentence names a `requires.gpu` value.
pub fn gpu_label(gpu: Option<&str>) -> &'static str {
    match gpu {
        Some("nvidia") => "an NVIDIA GPU",
        _ => "a supported GPU",
    }
}

const APP_OS_FAMILIES: [&str; 3] = ["win32", "darwin", "linux"];
const APP_PRESENCE: [&str; 2] = ["executable", "bundle"];
const APP_LIVENESS_KINDS: [&str; 2] = ["server_json", "none"];

/// `_APP_VERSION_KINDS`: version kind → the one OS family it is valid under (`None`:
/// any).
fn app_version_kind_only_on(kind: &str) -> Option<Option<&'static str>> {
    match kind {
        "pe_resource" => Some(Some("win32")),
        "uninstall_registry" => Some(Some("win32")),
        "plist" => Some(Some("darwin")),
        "none" => Some(None),
        _ => None,
    }
}

/// Hand-rolled `re.compile(r"^\d+(\.\d+)*$").fullmatch` (ASCII digits; see the module
/// divergences).
fn version_re_fullmatch(s: &str) -> bool {
    !s.is_empty()
        && s.split('.')
            .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
}

/// Hand-rolled `re.compile(r"/[A-Za-z0-9._~/-]*").fullmatch`.
fn endpoint_path_re_fullmatch(s: &str) -> bool {
    let mut chars = s.chars();
    if chars.next() != Some('/') {
        return false;
    }
    chars.all(|c| matches!(c, 'A'..='Z' | 'a'..='z' | '0'..='9' | '.' | '_' | '~' | '/' | '-'))
}

/// Hand-rolled `KEY_NAME_RE.fullmatch` (upstream exports the compiled regex
/// `KEY_NAME_RE = re.compile(r"[A-Za-z0-9_.-]+")`).
pub fn key_name_re_fullmatch(s: &str) -> bool {
    !s.is_empty()
        && s.chars()
            .all(|c| matches!(c, 'A'..='Z' | 'a'..='z' | '0'..='9' | '_' | '.' | '-'))
}

/// `..` segments and URL schemes uproot a location.
pub fn location_is_rooted(location: &str, osf: &str) -> bool {
    if location
        .replace('\\', "/")
        .split('/')
        .any(|part| part == "..")
        || location.contains("://")
    {
        return false;
    }
    if location.starts_with(['~', '%', '$']) {
        return true;
    }
    if osf == "win32" {
        // `re.match(r"^[A-Za-z]:[\\/]", location)`
        let b = location.as_bytes();
        return b.len() >= 3
            && b[0].is_ascii_alphabetic()
            && b[1] == b':'
            && (b[2] == b'\\' || b[2] == b'/');
    }
    location.starts_with('/')
}

/// `_is_relative_name`: checks the stripped value, the one later joined; an empty part
/// rejects a leading `/` or `\`, a colon rejects a drive.
fn relative_name(value: Option<&Value>, allow_dirs: bool) -> Option<&str> {
    let Value::String(s) = value? else {
        return None;
    };
    let stripped = s.trim();
    if stripped.is_empty() || s.contains("://") {
        return None;
    }
    let normalized = stripped.replace('\\', "/");
    let parts: Vec<&str> = normalized.split('/').collect();
    if parts.iter().any(|&p| p == ".." || p.is_empty()) || parts[0].contains(':') {
        return None;
    }
    if !allow_dirs && parts.len() != 1 {
        return None;
    }
    Some(stripped)
}

/// Python truthiness for the `x or {"kind": "none"}` defaulting of `version` /
/// `liveness` mappings.
fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => !matches!(n.as_f64(), Some(0.0)),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

/// `str(raw.get(key) or default)`: missing/null/empty (and, per the module
/// divergences, any non-string scalar) falls back to `default`.
fn or_str(value: Option<&Value>, default: &str) -> String {
    match value {
        Some(Value::String(s)) if !s.is_empty() => s.clone(),
        _ => default.to_string(),
    }
}

fn require_mapping<'a>(
    r#where: &str,
    key: &str,
    raw: &'a Value,
) -> Result<&'a serde_json::Map<String, Value>, DeclarationError> {
    match raw {
        Value::Object(map) => Ok(map),
        _ => Err(DeclarationError::new(format!(
            "{}: '{key}' must be a mapping",
            r#where
        ))),
    }
}

fn py_tuple(items: &[&str]) -> String {
    format!(
        "({})",
        items
            .iter()
            .map(|i| format!("'{i}'"))
            .collect::<Vec<_>>()
            .join(", ")
    )
}

fn py_list(items: &[&str]) -> String {
    format!(
        "[{}]",
        items
            .iter()
            .map(|i| format!("'{i}'"))
            .collect::<Vec<_>>()
            .join(", ")
    )
}

/// `AppSpec::for_os` mirrors upstream `AppSpec.for_os`.
#[derive(Debug, Clone, PartialEq)]
pub struct AppSpec {
    /// Where the application lives, one `AppDef` per OS it is detectable on.
    pub per_os: BTreeMap<String, AppDef>,
}

impl AppSpec {
    pub fn for_os(&self, os_family: &str) -> Option<&AppDef> {
        self.per_os.get(os_family)
    }
}

/// What the server needs before it is offered. Separate from `app` on purpose: one is
/// data, one is policy.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RequiresSpec {
    pub app: bool,
    pub min_version: Option<String>,
    pub gpu: Option<String>,
}

/// A parsed declaration; satisfies
/// `hermes_platform.resolver.availability._HasRequirements`.
#[derive(Debug, Clone, PartialEq)]
pub struct Declaration {
    pub name: String,
    pub app: Option<AppSpec>,
    pub requires: RequiresSpec,
}

impl Declaration {
    pub fn requires_app(&self) -> bool {
        self.requires.app
    }

    pub fn min_version(&self) -> Option<&str> {
        self.requires.min_version.as_deref()
    }

    pub fn required_gpu(&self) -> Option<&str> {
        self.requires.gpu.as_deref()
    }

    pub fn app_for(&self, os_family: &str) -> Option<&AppDef> {
        self.app.as_ref().and_then(|app| app.for_os(os_family))
    }
}

fn version_kind_err(r#where: &str, osf: &str) -> DeclarationError {
    DeclarationError::new(format!(
        "{}: app.{osf}.version.kind must be one of ['none', 'pe_resource', 'uninstall_registry', 'plist']",
        r#where
    ))
}

/// A string is a path, where `*` may stand for a versioned folder; a mapping names a
/// location kind.
fn parse_location(
    r#where: &str,
    osf: &str,
    presence: &str,
    label: &str,
    raw: &Value,
) -> Result<AppLocation, DeclarationError> {
    if let Value::String(s) = raw {
        let path = s.trim();
        if path.is_empty() {
            return Err(DeclarationError::new(format!(
                "{}: {label} is required",
                r#where
            )));
        }
        if !location_is_rooted(path, osf) || path.contains("**") {
            return Err(DeclarationError::new(format!(
                "{}: {label} must be absolute or start with ~ / %VAR% / $VAR, without '..', '**' or a URL scheme",
                r#where
            )));
        }
        return Ok(AppLocation {
            kind: "path".to_string(),
            value: path.to_string(),
            file: String::new(),
        });
    }
    let bad_kind = || {
        DeclarationError::new(format!(
            "{}: {label} must be a path or a mapping with kind one of {}",
            r#where,
            py_list(&LOCATION_KIND_KEYS)
        ))
    };
    let obj = match raw {
        Value::Object(obj) => obj,
        _ => return Err(bad_kind()),
    };
    let kind = match obj.get("kind") {
        Some(Value::String(kind)) => kind.as_str(),
        _ => return Err(bad_kind()),
    };
    let Some(spec) = location_kinds(kind) else {
        return Err(bad_kind());
    };
    if let Some(only_on) = spec.only_on {
        if only_on != osf {
            return Err(DeclarationError::new(format!(
                "{}: {label} kind '{kind}' is only valid under app.{only_on}",
                r#where
            )));
        }
    }
    if spec.yields != presence {
        return Err(DeclarationError::new(format!(
            "{}: {label} kind '{kind}' needs app.{osf}.presence {}",
            r#where, spec.yields
        )));
    }
    let value = relative_name(obj.get(spec.key), false).ok_or_else(|| {
        DeclarationError::new(format!(
            "{}: {label}.{} must be a bare name",
            r#where, spec.key
        ))
    })?;
    let file = obj.get("file");
    if spec.needs_file && relative_name(file, true).is_none() {
        return Err(DeclarationError::new(format!(
            "{}: {label}.file must be a relative path inside the install folder",
            r#where
        )));
    }
    Ok(AppLocation {
        kind: kind.to_string(),
        value: value.to_string(),
        file: match file {
            Some(Value::String(f)) => f.trim().to_string(),
            _ => String::new(),
        },
    })
}

fn parse_app_os(
    r#where: &str,
    name: &str,
    osf: &str,
    raw: &Value,
) -> Result<AppDef, DeclarationError> {
    let obj = require_mapping(r#where, &format!("app.{osf}"), raw)?;
    let presence = match obj.get("presence") {
        Some(Value::String(p)) if APP_PRESENCE.contains(&p.as_str()) => p.as_str(),
        _ => {
            return Err(DeclarationError::new(format!(
                "{}: app.{osf}.presence must be one of {}",
                r#where,
                py_tuple(&APP_PRESENCE)
            )))
        }
    };
    let locations: Vec<AppLocation> = match obj.get("location") {
        Some(Value::Array(items)) => {
            if items.is_empty() {
                return Err(DeclarationError::new(format!(
                    "{}: app.{osf}.location is required",
                    r#where
                )));
            }
            items
                .iter()
                .enumerate()
                .map(|(i, item)| {
                    parse_location(
                        r#where,
                        osf,
                        presence,
                        &format!("app.{osf}.location[{i}]"),
                        item,
                    )
                })
                .collect::<Result<Vec<_>, DeclarationError>>()?
        }
        Some(loc @ Value::String(_)) => vec![parse_location(
            r#where,
            osf,
            presence,
            &format!("app.{osf}.location"),
            loc,
        )?],
        _ => {
            return Err(DeclarationError::new(format!(
                "{}: app.{osf}.location is required",
                r#where
            )))
        }
    };

    let version_none = serde_json::json!({ "kind": "none" });
    let version = match obj.get("version") {
        Some(v) if truthy(v) => v,
        _ => &version_none,
    };
    let version = require_mapping(r#where, &format!("app.{osf}.version"), version)?;
    let version_kind = match version.get("kind") {
        None => "none".to_string(),
        Some(Value::String(kind)) => kind.clone(),
        Some(_) => return Err(version_kind_err(r#where, osf)),
    };
    let Some(only_on) = app_version_kind_only_on(&version_kind) else {
        return Err(version_kind_err(r#where, osf));
    };
    if let Some(only) = only_on {
        if only != osf {
            return Err(DeclarationError::new(format!(
                "{}: app.{osf}.version.kind '{version_kind}' is only valid under app.{only}",
                r#where
            )));
        }
    }
    let version_arg = or_str(version.get("display_name_prefix"), "");
    if version_kind == "uninstall_registry" && version_arg.is_empty() {
        return Err(DeclarationError::new(format!(
            "{}: app.{osf}.version.display_name_prefix is required for uninstall_registry",
            r#where
        )));
    }

    let liveness_none = serde_json::json!({ "kind": "none" });
    let liveness = match obj.get("liveness") {
        Some(v) if truthy(v) => v,
        _ => &liveness_none,
    };
    let liveness = require_mapping(r#where, &format!("app.{osf}.liveness"), liveness)?;
    let liveness_kind = match liveness.get("kind") {
        None => "none".to_string(),
        Some(Value::String(kind)) if APP_LIVENESS_KINDS.contains(&kind.as_str()) => kind.clone(),
        _ => {
            return Err(DeclarationError::new(format!(
                "{}: app.{osf}.liveness.kind must be one of {}",
                r#where,
                py_tuple(&APP_LIVENESS_KINDS)
            )))
        }
    };
    let liveness_path = or_str(liveness.get("path"), "");
    if liveness_kind == "server_json" {
        if liveness_path.is_empty() {
            return Err(DeclarationError::new(format!(
                "{}: app.{osf}.liveness.path is required for server_json",
                r#where
            )));
        }
        if !location_is_rooted(liveness_path.trim(), osf) {
            return Err(DeclarationError::new(format!(
                "{}: app.{osf}.liveness.path must be absolute or start with ~ / %VAR% / $VAR, without '..' or a URL scheme",
                r#where
            )));
        }
    }
    // The resolver re-checks loopback at dial time too, but a hostile tail rejected here
    // never reaches it. '..' segments cannot move the URL authority but are rejected for
    // consistency with location_is_rooted.
    let endpoint_path = or_str(liveness.get("endpoint_path"), "/mcp");
    if !endpoint_path_re_fullmatch(&endpoint_path)
        || endpoint_path.split('/').any(|seg| seg == "..")
    {
        return Err(DeclarationError::new(format!(
            "{}: app.{osf}.liveness.endpoint_path must be a plain path starting with '/' (no userinfo, query, scheme, or whitespace)",
            r#where
        )));
    }
    for key_name in ["pid_key", "url_key", "token_key"] {
        let key_val = or_str(liveness.get(key_name), "");
        if !key_val.is_empty() && !key_name_re_fullmatch(&key_val) {
            return Err(DeclarationError::new(format!(
                "{}: app.{osf}.liveness.{key_name} must be a simple key name",
                r#where
            )));
        }
    }
    Ok(AppDef {
        app_id: name.to_string(),
        os_family: osf.to_string(),
        presence: presence.to_string(),
        locations,
        version_kind,
        version_arg,
        liveness_kind,
        liveness_path: liveness_path.trim().to_string(),
        liveness_pid_key: or_str(liveness.get("pid_key"), "pid"),
        liveness_url_key: or_str(liveness.get("url_key"), "http"),
        liveness_token_key: or_str(liveness.get("token_key"), "token"),
        endpoint_path,
    })
}

/// Parse the `app:` block (already-decoded mapping, not YAML text) into an `AppSpec`.
pub fn parse_app(
    raw: Option<&Value>,
    name: &str,
    r#where: &str,
) -> Result<Option<AppSpec>, DeclarationError> {
    let Some(raw) = raw else {
        return Ok(None);
    };
    if raw.is_null() {
        return Ok(None);
    }
    let obj = require_mapping(r#where, "app", raw)?;
    let mut unknown: Vec<&str> = obj
        .keys()
        .filter(|k| !APP_OS_FAMILIES.contains(&k.as_str()))
        .map(String::as_str)
        .collect();
    unknown.sort_unstable();
    if !unknown.is_empty() {
        return Err(DeclarationError::new(format!(
            "{}: app has unknown OS keys {}; use {}",
            r#where,
            py_list(&unknown),
            py_tuple(&APP_OS_FAMILIES)
        )));
    }
    if obj.is_empty() {
        return Err(DeclarationError::new(format!(
            "{}: app needs at least one OS block",
            r#where
        )));
    }
    let mut per_os = BTreeMap::new();
    for (osf, block) in obj {
        per_os.insert(osf.clone(), parse_app_os(r#where, name, osf, block)?);
    }
    Ok(Some(AppSpec { per_os }))
}

/// Parse the `requires:` block; needs the parsed `app` to cross-check version policy.
pub fn parse_requires(
    raw: Option<&Value>,
    app: Option<&AppSpec>,
    r#where: &str,
) -> Result<RequiresSpec, DeclarationError> {
    let Some(raw) = raw else {
        return Ok(RequiresSpec::default());
    };
    if raw.is_null() {
        return Ok(RequiresSpec::default());
    }
    let obj = require_mapping(r#where, "requires", raw)?;
    let mut unknown: Vec<&str> = obj
        .keys()
        .filter(|k| !["app", "min_version", "gpu"].contains(&k.as_str()))
        .map(String::as_str)
        .collect();
    unknown.sort_unstable();
    if !unknown.is_empty() {
        return Err(DeclarationError::new(format!(
            "{}: requires has unknown keys {}",
            r#where,
            py_list(&unknown)
        )));
    }
    let gpu = match obj.get("gpu") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) if GPU_LABELS.iter().any(|(k, _)| *k == s.as_str()) => {
            Some(s.clone())
        }
        _ => {
            let labels: Vec<&str> = GPU_LABELS.iter().map(|(k, _)| *k).collect();
            return Err(DeclarationError::new(format!(
                "{}: requires.gpu must be one of {}",
                r#where,
                py_list(&labels)
            )));
        }
    };
    let needs_app = match obj.get("app") {
        None => false,
        Some(Value::Bool(b)) => *b,
        _ => {
            return Err(DeclarationError::new(format!(
                "{}: requires.app must be a boolean",
                r#where
            )))
        }
    };
    if needs_app && app.is_none() {
        return Err(DeclarationError::new(format!(
            "{}: requires.app is true but the declaration has no 'app' block",
            r#where
        )));
    }
    let min_version = match obj.get("min_version") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => Some(s.clone()),
        _ => {
            return Err(DeclarationError::new(format!(
                "{}: requires.min_version must be a dotted numeric string",
                r#where
            )))
        }
    };
    if let Some(min_version) = &min_version {
        if !version_re_fullmatch(min_version) {
            return Err(DeclarationError::new(format!(
                "{}: requires.min_version must be a dotted numeric string",
                r#where
            )));
        }
        if !needs_app {
            return Err(DeclarationError::new(format!(
                "{}: requires.min_version needs requires.app: true",
                r#where
            )));
        }
        let Some(app) = app else {
            return Err(DeclarationError::new(format!(
                "{}: requires.app is true but the declaration has no 'app' block",
                r#where
            )));
        };
        // Linux has no version source, so a Linux block is gated on presence only;
        // Windows and macOS must read one, and a Linux-only declaration has nothing to
        // compare.
        let unversioned: Vec<&String> = app
            .per_os
            .iter()
            .filter(|(osf, def)| {
                def.version_kind == "none" && (osf.as_str() != "linux" || app.per_os.len() == 1)
            })
            .map(|(osf, _)| osf)
            .collect();
        if let Some(first) = unversioned.first() {
            return Err(DeclarationError::new(format!(
                "{}: requires.min_version needs a version source under app.{first} (kind is none)",
                r#where
            )));
        }
    }
    Ok(RequiresSpec {
        app: needs_app,
        min_version,
        gpu,
    })
}

/// Parse both blocks of one declaration. `r#where` is the human label in error messages.
pub fn parse_declaration(
    name: &str,
    raw_app: Option<&Value>,
    raw_requires: Option<&Value>,
    r#where: &str,
) -> Result<Declaration, DeclarationError> {
    let app = parse_app(raw_app, name, r#where)?;
    let requires = parse_requires(raw_requires, app.as_ref(), r#where)?;
    Ok(Declaration {
        name: name.to_string(),
        app,
        requires,
    })
}

static REGISTRY: Mutex<BTreeMap<String, Declaration>> = Mutex::new(BTreeMap::new());
static ON_CHANGE: RwLock<Option<Arc<dyn Fn() + Send + Sync>>> = RwLock::new(None);

fn changed() {
    if let Some(on_change) = ON_CHANGE.read().expect("on_change lock poisoned").as_ref() {
        on_change();
    }
}

/// Install (or drop, with `None`) the notification fired after each successful registry
/// mutation. Upstream: the module-level `on_change` attribute.
pub fn set_on_change(on_change: Option<Arc<dyn Fn() + Send + Sync>>) {
    *ON_CHANGE.write().expect("on_change lock poisoned") = on_change;
}

/// Record which application declaration gates `server_name`.
pub fn register(server_name: &str, decl: Declaration) {
    REGISTRY
        .lock()
        .expect("declaration registry poisoned")
        .insert(server_name.to_string(), decl);
    changed();
}

/// Remove the declaration registered for `server_name`.
pub fn unregister(server_name: &str) {
    REGISTRY
        .lock()
        .expect("declaration registry poisoned")
        .remove(server_name);
    changed();
}

/// Return the declaration registered for `server_name`, if any.
pub fn lookup(server_name: &str) -> Option<Declaration> {
    REGISTRY
        .lock()
        .expect("declaration registry poisoned")
        .get(server_name)
        .cloned()
}

/// Drop every registration.
pub fn clear() {
    REGISTRY
        .lock()
        .expect("declaration registry poisoned")
        .clear();
    changed();
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::atomic::{AtomicUsize, Ordering};

    const WHERE: &str = "test-plugin/plugin.yaml";

    #[test]
    fn app_block_parses_into_one_appdef_per_os() {
        let decl = parse_declaration(
            "thing-mcp",
            Some(&json!({
                "darwin": {"presence": "bundle", "location": "/Applications/Thing.app", "version": {"kind": "plist"}},
                "win32": {
                    "presence": "executable",
                    "location": "%ProgramFiles%/Thing/thing.exe",
                    "version": {"kind": "uninstall_registry", "display_name_prefix": "Thing"},
                    "liveness": {"kind": "server_json", "path": "%LOCALAPPDATA%/Thing/server.json", "endpoint_path": "/rpc"},
                },
            })),
            Some(&json!({"app": true, "min_version": "2.3.0"})),
            WHERE,
        )
        .unwrap();
        let app = decl.app.as_ref().expect("app block present");
        assert_eq!(
            app.per_os.keys().map(String::as_str).collect::<Vec<_>>(),
            ["darwin", "win32"]
        );
        let mac = decl.app_for("darwin").expect("darwin block");
        let win = decl.app_for("win32").expect("win32 block");
        assert_eq!(mac.presence, "bundle");
        assert_eq!(mac.version_kind, "plist");
        assert_eq!(mac.liveness_kind, "none");
        assert_eq!(win.version_arg, "Thing");
        assert_eq!(win.endpoint_path, "/rpc");
        assert_eq!(win.liveness_pid_key, "pid");
        assert!(decl.requires_app());
        assert_eq!(decl.min_version(), Some("2.3.0"));
        assert_eq!(decl.required_gpu(), None);
    }

    /// Upstream `test_invalid_blocks_name_the_rule`: every case pins the rule named in
    /// the error message.
    #[test]
    fn invalid_blocks_name_the_rule() {
        let cases: Vec<(Option<Value>, Option<Value>, &str)> = vec![
            (None, Some(json!({"app": true})), "no 'app' block"),
            (
                None,
                Some(json!({"min_version": "1.0\n"})),
                "dotted numeric",
            ),
            (
                Some(
                    json!({"linux": {"presence": "executable", "location": "/x/y", "version": {"kind": "plist"}}}),
                ),
                None,
                "only valid under app.darwin",
            ),
            (
                Some(
                    json!({"win32": {"presence": "executable", "location": "C:/x/y.exe", "version": {"kind": "uninstall_registry"}}}),
                ),
                None,
                "display_name_prefix",
            ),
            (
                Some(json!({"freebsd": {"presence": "executable", "location": "/x"}})),
                None,
                "unknown OS keys",
            ),
            (
                Some(json!({"win32": {"presence": "executable", "location": "C:/x/y.exe"}})),
                Some(json!({"min_version": "1.0"})),
                "needs requires.app",
            ),
            (
                Some(json!({"win32": {"presence": "executable", "location": "C:/x/y.exe"}})),
                Some(json!({"app": true, "min_version": "latest"})),
                "dotted numeric",
            ),
            (
                Some(json!({"win32": {"presence": "executable", "location": "C:/x/y.exe"}})),
                Some(json!({"app": true, "min_version": "1.0"})),
                "needs a version source",
            ),
            (
                Some(json!({"darwin": {"presence": "bundle", "location": "../Up/Thing.app"}})),
                None,
                "must be absolute",
            ),
            (
                Some(json!({"darwin": {"presence": "bundle", "location": "Relative/Thing.app"}})),
                None,
                "must be absolute",
            ),
            (
                Some(
                    json!({"darwin": {"presence": "bundle", "location": "https://example.test/Thing.app"}}),
                ),
                None,
                "must be absolute",
            ),
            (
                Some(json!({"win32": {"presence": "executable", "location": "Thing/thing.exe"}})),
                None,
                "must be absolute",
            ),
            (
                None,
                Some(json!({"gpu": "amd"})),
                "requires.gpu must be one of",
            ),
            (
                Some(
                    json!({"darwin": {"presence": "bundle", "location": "/Applications/Thing */**/Thing.app"}}),
                ),
                None,
                "must be absolute",
            ),
            (
                Some(json!({"linux": {"presence": "executable", "location": []}})),
                None,
                "location is required",
            ),
            (
                Some(
                    json!({"linux": {"presence": "executable", "location": [{"kind": "registry", "name": "thing"}]}}),
                ),
                None,
                "must be a path or a mapping with kind one of",
            ),
            (
                Some(
                    json!({"linux": {"presence": "executable", "location": [{"kind": "app_bundle", "name": "Thing.app"}]}}),
                ),
                None,
                "only valid under app.darwin",
            ),
            (
                Some(
                    json!({"darwin": {"presence": "bundle", "location": [{"kind": "command", "name": "thing"}]}}),
                ),
                None,
                "needs app.darwin.presence executable",
            ),
            (
                Some(
                    json!({"linux": {"presence": "executable", "location": [{"kind": "snap", "name": "../thing"}]}}),
                ),
                None,
                "location[0].name must be a bare name",
            ),
            (
                Some(
                    json!({"win32": {"presence": "executable", "location": [{"kind": "uninstall_registry", "display_name_prefix": "Thing"}]}}),
                ),
                None,
                "location[0].file must be a relative path",
            ),
            (
                Some(json!({"linux": {"presence": "executable", "location": "/usr/bin/thing"}})),
                Some(json!({"app": true, "min_version": "1.0"})),
                "needs a version source under app.linux",
            ),
        ];
        for (raw_app, raw_requires, message) in cases {
            let err =
                parse_declaration("thing-mcp", raw_app.as_ref(), raw_requires.as_ref(), WHERE)
                    .expect_err("declaration must be rejected");
            let msg = err.message;
            assert!(msg.contains(message), "expected {message:?} in {msg:?}");
        }
    }

    fn win_liveness(liveness: Value) -> Value {
        json!({"win32": {
            "presence": "executable", "location": "C:/x/y.exe",
            "version": {"kind": "uninstall_registry", "display_name_prefix": "Thing"},
            "liveness": liveness,
        }})
    }

    #[test]
    fn endpoint_path_must_be_a_plain_path() {
        let hostile = [
            "@attacker.example/", // userinfo hijack: the re-parsed hostname is the attacker's
            "mcp",                // missing leading slash
            "http://evil.test/x", // absolute URI
            "/mcp?token=1",       // query smuggling
            "/mcp#frag",
            "/mcp x",
            "/mcp\tx",
            " /mcp",
            "/a/../../b", // '..' segments: cannot move authority but rejected like liveness.path
            "/..",
        ];
        for epath in hostile {
            let err = parse_declaration(
                "thing-mcp",
                Some(&win_liveness(json!(
                    {"kind": "server_json", "path": "%LOCALAPPDATA%/Thing/server.json", "endpoint_path": epath}
                ))),
                None,
                WHERE,
            )
            .expect_err("hostile endpoint_path must be rejected");
            let msg = err.message;
            assert!(
                msg.contains("endpoint_path"),
                "expected endpoint_path in {msg:?}"
            );
        }
    }

    #[test]
    fn endpoint_path_empty_falls_back_to_default() {
        let decl = parse_declaration(
            "thing-mcp",
            Some(&win_liveness(json!(
                {"kind": "server_json", "path": "%LOCALAPPDATA%/Thing/server.json", "endpoint_path": ""}
            ))),
            None,
            WHERE,
        )
        .unwrap();
        assert_eq!(decl.app_for("win32").expect("win32").endpoint_path, "/mcp");
    }

    #[test]
    fn endpoint_path_plain_paths_accepted() {
        for epath in ["/mcp", "/rpc/v1", "/a/b-c_d.e~f"] {
            let decl = parse_declaration(
                "thing-mcp",
                Some(&win_liveness(json!(
                    {"kind": "server_json", "path": "%LOCALAPPDATA%/Thing/server.json", "endpoint_path": epath}
                ))),
                None,
                WHERE,
            )
            .unwrap();
            assert_eq!(decl.app_for("win32").expect("win32").endpoint_path, epath);
        }
    }

    #[test]
    fn liveness_path_is_rooted_like_location() {
        for path in [
            "../secrets/server.json",
            "relative/server.json",
            "http://evil.test/server.json",
        ] {
            let err = parse_declaration(
                "thing-mcp",
                Some(&win_liveness(json!({"kind": "server_json", "path": path}))),
                None,
                WHERE,
            )
            .expect_err("unrooted liveness path must be rejected");
            let msg = err.message;
            assert!(
                msg.contains("liveness.path"),
                "expected liveness.path in {msg:?}"
            );
        }
    }

    #[test]
    fn liveness_key_names_must_be_identifiers() {
        for key_field in ["pid_key", "url_key", "token_key"] {
            let mut live =
                json!({"kind": "server_json", "path": "%LOCALAPPDATA%/Thing/server.json"});
            live[key_field] = json!("a b\"c");
            let err = parse_declaration("thing-mcp", Some(&win_liveness(live)), None, WHERE)
                .expect_err("non-identifier key name must be rejected");
            let msg = err.message;
            assert!(msg.contains(key_field), "expected {key_field} in {msg:?}");
        }
    }

    #[test]
    fn location_list_parses_each_kind_in_order() {
        let decl = parse_declaration(
            "thing-mcp",
            Some(&json!({
                "win32": {"presence": "executable", "location": [
                    {"kind": "uninstall_registry", "display_name_prefix": "Thing", "file": "bin/thing.exe"},
                    "%ProgramFiles%/Thing */thing.exe",
                ]},
                "linux": {"presence": "executable", "location": [
                    {"kind": "command", "name": "thing"}, {"kind": "flatpak", "app_id": "org.thing.Thing"},
                ]},
            })),
            None,
            WHERE,
        )
        .unwrap();
        let win = decl.app_for("win32").expect("win32");
        let linux = decl.app_for("linux").expect("linux");
        assert_eq!(
            win.locations,
            vec![
                AppLocation {
                    kind: "uninstall_registry".into(),
                    value: "Thing".into(),
                    file: "bin/thing.exe".into(),
                },
                AppLocation {
                    kind: "path".into(),
                    value: "%ProgramFiles%/Thing */thing.exe".into(),
                    file: String::new(),
                },
            ]
        );
        assert_eq!(
            linux.locations,
            vec![
                AppLocation {
                    kind: "command".into(),
                    value: "thing".into(),
                    file: String::new(),
                },
                AppLocation {
                    kind: "flatpak".into(),
                    value: "org.thing.Thing".into(),
                    file: String::new(),
                },
            ]
        );
    }

    #[test]
    fn min_version_lets_a_linux_block_go_without_a_version_source() {
        let decl = parse_declaration(
            "thing-mcp",
            Some(&json!({
                "darwin": {"presence": "bundle", "location": "/Applications/Thing.app", "version": {"kind": "plist"}},
                "linux": {"presence": "executable", "location": [{"kind": "command", "name": "thing"}]},
            })),
            Some(&json!({"app": true, "min_version": "2.0"})),
            WHERE,
        )
        .unwrap();
        let linux = decl.app_for("linux").expect("linux");
        assert_eq!(decl.min_version(), Some("2.0"));
        assert_eq!(linux.version_kind, "none");
    }

    /// No upstream unit test covers `gpu_label` directly (it feeds the availability
    /// messages); derived from the module's observable table.
    #[test]
    fn gpu_label_names_nvidia_and_defaults() {
        assert_eq!(gpu_label(Some("nvidia")), "an NVIDIA GPU");
        assert_eq!(gpu_label(None), "a supported GPU");
        assert_eq!(gpu_label(Some("")), "a supported GPU");
        assert_eq!(gpu_label(Some("amd")), "a supported GPU");
    }

    /// No upstream unit test covers `location_is_rooted` directly (the location and
    /// liveness-path tests exercise it); derived from the module's observable rules.
    #[test]
    fn location_is_rooted_rules() {
        assert!(location_is_rooted("~/.local/Thing", "linux"));
        assert!(location_is_rooted("%ProgramFiles%/Thing", "win32"));
        assert!(location_is_rooted(
            "$THINGROOT/old/Applications/Thing.app",
            "darwin"
        ));
        assert!(location_is_rooted("C:/x/y.exe", "win32"));
        assert!(location_is_rooted("C:\\x\\y.exe", "win32"));
        assert!(location_is_rooted("/Applications/Thing.app", "darwin"));
        assert!(!location_is_rooted("C:x/y.exe", "win32"));
        assert!(!location_is_rooted("relative/x", "linux"));
        assert!(!location_is_rooted("../Up/Thing.app", "darwin"));
        assert!(!location_is_rooted("a\\..\\b", "win32"));
        assert!(!location_is_rooted("C:/../x", "win32"));
        assert!(!location_is_rooted("https://example.test/x", "linux"));
        assert!(!location_is_rooted("", "linux"));
    }

    /// Upstream `test_registry_mutations_are_visible_and_notify_once`.
    #[test]
    fn registry_mutations_are_visible_and_notify_once() {
        let decl = parse_declaration("thing-mcp", None, None, WHERE).unwrap();
        let changes = Arc::new(AtomicUsize::new(0));
        let seen = changes.clone();
        set_on_change(Some(Arc::new(move || {
            seen.fetch_add(1, Ordering::SeqCst);
        })));
        register("thing-mcp", decl.clone());
        assert_eq!(lookup("thing-mcp"), Some(decl.clone()));
        unregister("thing-mcp");
        assert_eq!(lookup("thing-mcp"), None);
        register("other", decl.clone());
        clear();
        assert_eq!(lookup("other"), None);
        assert_eq!(changes.load(Ordering::SeqCst), 4);
        set_on_change(None);
    }

    /// The registry starts and ends clean (upstream tests `clear()` in fixtures).
    #[test]
    fn lookup_absent_name_is_none() {
        assert_eq!(lookup("no-such-server"), None);
    }
}
