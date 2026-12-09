//! Application requirement declarations shared by MCP and skill offer-time gates.
//!
//! PARITY: `hermes_platform/declaration.py` @ `a6d60ed` (whole module).
//! Oracle tests: `tests/hermes_platform/test_declaration.py` @ `a6d60ed`
//! (parser + registry rows; availability/host-I/O rows belong to the
//! resolver/availability lane, not this module).
//!
//! Parse behavior is 1:1 with upstream: the same `where`-labelled
//! [`DeclarationError`] messages, the same rooted/bare-name/plain-path
//! rules, the same `or`-defaulting (`version`/`liveness` blocks,
//! `endpoint_path`, key defaults), and the same thread-safe registry with
//! an `on_change` hook. Inputs are already-decoded mappings as
//! `serde_json::Value` (never YAML text); `None`/`null` means absent.
//!
//! PORT SEAMS (documented, fail-closed):
//! - `_VERSION_RE` (`\d`, Unicode-aware in Python) is ASCII `0-9` only here.
//!   Availability already compares with `[0-9]` (`resolver/availability.py`
//!   `_version_parts`), so a non-ASCII `min_version` could parse yet never
//!   compare; rejecting it at parse time fails closed on the same input.
//! - Explicit JSON `null` for an optional scalar (e.g. `"file": null`)
//!   behaves as absent. Python `str(None)` would store `"None"`; storing
//!   that can only pass validation for nonsense manifests.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, OnceLock};

use serde_json::Value;
use thiserror::Error;

/// Declaration parse/validation failure (upstream `DeclarationError(ValueError)`).
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{0}")]
pub struct DeclarationError(pub String);

fn err(msg: String) -> DeclarationError {
    DeclarationError(msg)
}

/// Python `repr` of a sorted string list: `['a', 'b']`.
fn py_list(items: &[String]) -> String {
    let inner: Vec<String> = items.iter().map(|s| format!("'{s}'")).collect();
    format!("[{}]", inner.join(", "))
}

/// JSON truthiness mirroring Python `or`-defaulting (`None`/`false`/`0`/
/// `""`/`[]`/`{}` fall back to the default).
fn is_falsy(v: &Value) -> bool {
    match v {
        Value::Null => true,
        Value::Bool(b) => !b,
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                i == 0
            } else if let Some(u) = n.as_u64() {
                u == 0
            } else if let Some(f) = n.as_f64() {
                f == 0.0
            } else {
                false
            }
        }
        Value::String(s) => s.is_empty(),
        Value::Array(a) => a.is_empty(),
        Value::Object(m) => m.is_empty(),
    }
}

/// `str(value or default)`: absent/falsy reads as `default`, strings pass
/// through, other truthy scalars stringify.
fn or_str(v: Option<&Value>, default: &str) -> String {
    match v {
        None => default.to_string(),
        Some(x) if is_falsy(x) => default.to_string(),
        Some(Value::String(s)) => s.clone(),
        Some(Value::Bool(b)) => b.to_string(),
        Some(Value::Number(n)) => n.to_string(),
        Some(_) => default.to_string(),
    }
}

/// `str(value or "")` for the install-folder `file` field.
fn any_to_str(v: Option<&Value>) -> String {
    or_str(v, "")
}

/// Where the application lives: `kind` is `path` or a location-kind key,
/// `value` is the path or that kind's value, `file` joins onto an uninstall
/// entry's `InstallLocation`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppLocation {
    pub kind: String,
    pub value: String,
    pub file: String,
}

/// One application on one OS. Paths use `%VAR%` and `~`; expansion happens
/// at lookup (resolver lane, not here).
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

/// Where the application lives, one [`AppDef`] per OS it is detectable on.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AppSpec {
    pub per_os: BTreeMap<String, AppDef>,
}

impl AppSpec {
    pub fn for_os(&self, os_family: &str) -> Option<&AppDef> {
        self.per_os.get(os_family)
    }
}

/// What the server needs before it is offered. Separate from `app` on
/// purpose: one is data, one is policy.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RequiresSpec {
    pub app: bool,
    pub min_version: Option<String>,
    pub gpu: Option<String>,
}

/// A parsed declaration; satisfies the availability `_HasRequirements` slice.
#[derive(Debug, Clone, PartialEq, Eq)]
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
        self.app.as_ref().and_then(|a| a.for_os(os_family))
    }
}

/// How a user-facing sentence names a `requires.gpu` value. Only NVIDIA:
/// `facts.gpu_class()` answers "is an NVIDIA GPU here" exactly.
pub fn gpu_label(gpu: Option<&str>) -> &'static str {
    match gpu.unwrap_or("") {
        "nvidia" => "an NVIDIA GPU",
        _ => "a supported GPU",
    }
}

/// `KEY_NAME_RE.fullmatch`: server-json keys stay identifier-shaped.
pub fn is_key_name(s: &str) -> bool {
    !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.' || c == '-')
}

/// `ENDPOINT_PATH_RE.fullmatch`: a manifest endpoint is concatenated onto a
/// loopback URL, so only a plain path is safe.
pub fn is_endpoint_path(s: &str) -> bool {
    if !s.starts_with('/') {
        return false;
    }
    s[1..]
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '~' | '/' | '-'))
}

/// `_VERSION_RE.fullmatch`: dotted numeric string (ASCII-restricted; see
/// module docs).
pub fn is_dotted_version(s: &str) -> bool {
    !s.is_empty()
        && s.split('.')
            .all(|part| !part.is_empty() && part.chars().all(|c| c.is_ascii_digit()))
}

/// Whether `location` is rooted for `osf`: absolute, or starting with
/// `~` / `%` / `$`, without `..` segments or a URL scheme.
pub fn location_is_rooted(location: &str, osf: &str) -> bool {
    if location.replace('\\', "/").split('/').any(|seg| seg == "..")
        || location.contains("://")
    {
        return false;
    }
    if location.starts_with('~') || location.starts_with('%') || location.starts_with('$') {
        return true;
    }
    if osf == "win32" {
        let b = location.as_bytes();
        return b.len() >= 3
            && b[0].is_ascii_alphabetic()
            && b[1] == b':'
            && (b[2] == b'/' || b[2] == b'\\');
    }
    location.starts_with('/')
}

/// Checks the stripped value, the one later joined: an empty part rejects a
/// leading `/` or `\`, a colon rejects a drive.
fn is_relative_name(value: Option<&Value>, allow_dirs: bool) -> bool {
    let s = match value.and_then(|v| v.as_str()) {
        Some(s) => s,
        None => return false,
    };
    let t = s.trim();
    if t.is_empty() || t.contains("://") {
        return false;
    }
    let parts: Vec<&str> = t.replace('\\', "/").split('/').collect();
    if parts.iter().any(|p| *p == "..") {
        return false;
    }
    if parts.iter().any(|p| p.is_empty()) {
        return false;
    }
    if !allow_dirs && parts.len() != 1 {
        return false;
    }
    !parts[0].contains(':')
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct LocationSpec {
    only_on: Option<&'static str>,
    key: &'static str,
    yields: &'static str,
    needs_file: bool,
}

/// `LOCATION_KINDS` slice needed for validation (locate fns live in the
/// resolver lane).
fn location_spec(kind: &str) -> Option<LocationSpec> {
    match kind {
        "command" => Some(LocationSpec {
            only_on: None,
            key: "name",
            yields: "executable",
            needs_file: false,
        }),
        "uninstall_registry" => Some(LocationSpec {
            only_on: Some("win32"),
            key: "display_name_prefix",
            yields: "executable",
            needs_file: true,
        }),
        "app_bundle" => Some(LocationSpec {
            only_on: Some("darwin"),
            key: "name",
            yields: "bundle",
            needs_file: false,
        }),
        "flatpak" => Some(LocationSpec {
            only_on: Some("linux"),
            key: "app_id",
            yields: "executable",
            needs_file: false,
        }),
        "snap" => Some(LocationSpec {
            only_on: Some("linux"),
            key: "name",
            yields: "executable",
            needs_file: false,
        }),
        _ => None,
    }
}

fn require_mapping<'a>(
    where_: &str,
    key: &str,
    raw: &'a Value,
) -> Result<&'a serde_json::Map<String, Value>, DeclarationError> {
    match raw.as_object() {
        Some(m) => Ok(m),
        None => Err(err(format!("{where_}: '{key}' must be a mapping"))),
    }
}

/// A string is a path, where `*` may stand for a versioned folder; a mapping
/// names a location kind.
fn parse_location(
    where_: &str,
    osf: &str,
    presence: &str,
    label: &str,
    raw: &Value,
) -> Result<AppLocation, DeclarationError> {
    if let Some(s) = raw.as_str() {
        let path = s.trim();
        if path.is_empty() {
            return Err(err(format!("{where_}: {label} is required")));
        }
        if !location_is_rooted(path, osf) || path.contains("**") {
            return Err(err(format!(
                "{where_}: {label} must be absolute or start with ~ / %VAR% / $VAR, without '..', '**' or a URL scheme"
            )));
        }
        return Ok(AppLocation {
            kind: "path".to_string(),
            value: path.to_string(),
            file: String::new(),
        });
    }
    let map = match raw.as_object() {
        Some(m) => m,
        None => {
            return Err(err(format!(
                "{where_}: {label} must be a path or a mapping with kind one of ['app_bundle', 'command', 'flatpak', 'snap', 'uninstall_registry']"
            )))
        }
    };
    let kind = match map.get("kind").and_then(|v| v.as_str()) {
        Some(k) if location_spec(k).is_some() => k.to_string(),
        _ => {
            return Err(err(format!(
                "{where_}: {label} must be a path or a mapping with kind one of ['app_bundle', 'command', 'flatpak', 'snap', 'uninstall_registry']"
            )))
        }
    };
    let spec = location_spec(&kind).expect("location kind checked");
    if let Some(only) = spec.only_on {
        if only != osf {
            return Err(err(format!(
                "{where_}: {label} kind '{kind}' is only valid under app.{only}"
            )));
        }
    }
    if spec.yields != presence {
        return Err(err(format!(
            "{where_}: {label} kind '{kind}' needs app.{osf}.presence {}",
            spec.yields
        )));
    }
    if !is_relative_name(map.get(spec.key), false) {
        return Err(err(format!(
            "{where_}: {label}.{} must be a bare name",
            spec.key
        )));
    }
    let value = map
        .get(spec.key)
        .and_then(|v| v.as_str())
        .expect("bare name checked")
        .trim()
        .to_string();
    if spec.needs_file && !is_relative_name(map.get("file"), true) {
        return Err(err(format!(
            "{where_}: {label}.file must be a relative path inside the install folder"
        )));
    }
    Ok(AppLocation {
        kind,
        value,
        file: any_to_str(map.get("file")).trim().to_string(),
    })
}

fn parse_app_os(
    where_: &str,
    name: &str,
    osf: &str,
    raw: &Value,
) -> Result<AppDef, DeclarationError> {
    let map = require_mapping(where_, &format!("app.{osf}"), raw)?;
    let presence = match map.get("presence").and_then(|v| v.as_str()) {
        Some("executable") => "executable",
        Some("bundle") => "bundle",
        _ => {
            return Err(err(format!(
                "{where_}: app.{osf}.presence must be one of ('executable', 'bundle')"
            )))
        }
    };
    let locations: Vec<AppLocation> = match map.get("location") {
        Some(Value::Array(items)) => {
            if items.is_empty() {
                return Err(err(format!("{where_}: app.{osf}.location is required")));
            }
            items
                .iter()
                .enumerate()
                .map(|(i, item)| {
                    parse_location(
                        where_,
                        osf,
                        presence,
                        &format!("app.{osf}.location[{i}]"),
                        item,
                    )
                })
                .collect::<Result<Vec<_>, _>>()?
        }
        Some(Value::String(_)) => vec![parse_location(
            where_,
            osf,
            presence,
            &format!("app.{osf}.location"),
            map.get("location").expect("location checked"),
        )?],
        _ => return Err(err(format!("{where_}: app.{osf}.location is required"))),
    };

    let version_default = matches!(map.get("version"), None | Some(v) if is_falsy(v));
    let (version_kind, version_arg) = if version_default {
        ("none".to_string(), String::new())
    } else {
        let vm = require_mapping(
            where_,
            &format!("app.{osf}.version"),
            map.get("version").expect("version checked"),
        )?;
        let vkind = match vm.get("kind") {
            None => "none".to_string(),
            Some(Value::String(s)) => s.clone(),
            Some(_) => {
                return Err(err(format!(
                    "{where_}: app.{osf}.version.kind must be one of ['none', 'pe_resource', 'plist', 'uninstall_registry']"
                )))
            }
        };
        if !["pe_resource", "uninstall_registry", "plist", "none"].contains(&vkind.as_str()) {
            return Err(err(format!(
                "{where_}: app.{osf}.version.kind must be one of ['none', 'pe_resource', 'plist', 'uninstall_registry']"
            )));
        }
        let only_on: Option<&str> = match vkind.as_str() {
            "pe_resource" | "uninstall_registry" => Some("win32"),
            "plist" => Some("darwin"),
            _ => None,
        };
        if let Some(only) = only_on {
            if only != osf {
                return Err(err(format!(
                    "{where_}: app.{osf}.version.kind '{vkind}' is only valid under app.{only}"
                )));
            }
        }
        let varg = or_str(vm.get("display_name_prefix"), "");
        if vkind == "uninstall_registry" && varg.is_empty() {
            return Err(err(format!(
                "{where_}: app.{osf}.version.display_name_prefix is required for uninstall_registry"
            )));
        }
        (vkind, varg)
    };

    let liveness_default = matches!(map.get("liveness"), None | Some(v) if is_falsy(v));
    let lm = if liveness_default {
        None
    } else {
        Some(require_mapping(
            where_,
            &format!("app.{osf}.liveness"),
            map.get("liveness").expect("liveness checked"),
        )?)
    };
    let lkind = match lm.and_then(|m| m.get("kind")) {
        None => "none".to_string(),
        Some(Value::String(s)) => s.clone(),
        Some(_) => {
            return Err(err(format!(
                "{where_}: app.{osf}.liveness.kind must be one of ['none', 'server_json']"
            )))
        }
    };
    if lkind != "server_json" && lkind != "none" {
        return Err(err(format!(
            "{where_}: app.{osf}.liveness.kind must be one of ['none', 'server_json']"
        )));
    }
    let lpath = or_str(lm.and_then(|m| m.get("path")), "");
    if lkind == "server_json" {
        if lpath.is_empty() {
            return Err(err(format!(
                "{where_}: app.{osf}.liveness.path is required for server_json"
            )));
        }
        if !location_is_rooted(lpath.trim(), osf) {
            return Err(err(format!(
                "{where_}: app.{osf}.liveness.path must be absolute or start with ~ / %VAR% / $VAR, without '..' or a URL scheme"
            )));
        }
    }
    // The resolver re-checks loopback at dial time too, but a hostile tail
    // rejected here never reaches it.
    let epath = or_str(lm.and_then(|m| m.get("endpoint_path")), "/mcp");
    if !is_endpoint_path(&epath) || epath.split('/').any(|seg| seg == "..") {
        return Err(err(format!(
            "{where_}: app.{osf}.liveness.endpoint_path must be a plain path starting with '/' (no userinfo, query, scheme, or whitespace)"
        )));
    }
    for key_name in ["pid_key", "url_key", "token_key"] {
        let key_val = or_str(lm.and_then(|m| m.get(key_name)), "");
        if !key_val.is_empty() && !is_key_name(&key_val) {
            return Err(err(format!(
                "{where_}: app.{osf}.liveness.{key_name} must be a simple key name"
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
        liveness_kind: lkind,
        liveness_path: lpath.trim().to_string(),
        liveness_pid_key: or_str(lm.and_then(|m| m.get("pid_key")), "pid"),
        liveness_url_key: or_str(lm.and_then(|m| m.get("url_key")), "http"),
        liveness_token_key: or_str(lm.and_then(|m| m.get("token_key")), "token"),
        endpoint_path: epath,
    })
}

/// Parse the `app:` block (already-decoded mapping, never YAML text) into an
/// [`AppSpec`].
pub fn parse_app(
    raw: Option<&Value>,
    name: &str,
    where_: &str,
) -> Result<Option<AppSpec>, DeclarationError> {
    let raw = match raw {
        None => return Ok(None),
        Some(Value::Null) => return Ok(None),
        Some(v) => v,
    };
    let map = require_mapping(where_, "app", raw)?;
    if map.is_empty() {
        return Err(err(format!("{where_}: app needs at least one OS block")));
    }
    let mut unknown: Vec<String> = map
        .keys()
        .filter(|k| *k != "win32" && *k != "darwin" && *k != "linux")
        .cloned()
        .collect();
    unknown.sort();
    if !unknown.is_empty() {
        return Err(err(format!(
            "{where_}: app has unknown OS keys {}; use ('win32', 'darwin', 'linux')",
            py_list(&unknown)
        )));
    }
    let mut per_os = BTreeMap::new();
    for (osf, block) in map.iter() {
        per_os.insert(osf.clone(), parse_app_os(where_, name, osf, block)?);
    }
    Ok(Some(AppSpec { per_os }))
}

/// Parse the `requires:` block; needs the parsed `app` to cross-check
/// version policy.
pub fn parse_requires(
    raw: Option<&Value>,
    app: Option<&AppSpec>,
    where_: &str,
) -> Result<RequiresSpec, DeclarationError> {
    let raw = match raw {
        None => return Ok(RequiresSpec::default()),
        Some(Value::Null) => return Ok(RequiresSpec::default()),
        Some(v) => v,
    };
    let map = require_mapping(where_, "requires", raw)?;
    let mut unknown: Vec<String> = map
        .keys()
        .filter(|k| *k != "app" && *k != "min_version" && *k != "gpu")
        .cloned()
        .collect();
    unknown.sort();
    if !unknown.is_empty() {
        return Err(err(format!(
            "{where_}: requires has unknown keys {}",
            py_list(&unknown)
        )));
    }
    let gpu: Option<String> = match map.get("gpu") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => {
            if s != "nvidia" {
                return Err(err(format!(
                    "{where_}: requires.gpu must be one of ['nvidia']"
                )));
            }
            Some(s.clone())
        }
        Some(_) => {
            return Err(err(format!(
                "{where_}: requires.gpu must be one of ['nvidia']"
            )))
        }
    };
    let needs_app = match map.get("app") {
        None => false,
        Some(Value::Bool(b)) => *b,
        Some(_) => {
            return Err(err(format!("{where_}: requires.app must be a boolean")));
        }
    };
    if needs_app && app.is_none() {
        return Err(err(format!(
            "{where_}: requires.app is true but the declaration has no 'app' block"
        )));
    }
    let min_version: Option<String> = match map.get("min_version") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => Some(s.clone()),
        Some(_) => {
            return Err(err(format!(
                "{where_}: requires.min_version must be a dotted numeric string"
            )))
        }
    };
    if let Some(ref mv) = min_version {
        if !is_dotted_version(mv) {
            return Err(err(format!(
                "{where_}: requires.min_version must be a dotted numeric string"
            )));
        }
        if !needs_app {
            return Err(err(format!(
                "{where_}: requires.min_version needs requires.app: true"
            )));
        }
        let app_spec = app.expect("app checked");
        // Linux has no version source, so a Linux block is gated on presence
        // only; Windows and macOS must read one, and a Linux-only declaration
        // has nothing to compare.
        let mut unversioned: Vec<String> = app_spec
            .per_os
            .iter()
            .filter(|(osf, def)| {
                def.version_kind == "none" && (*osf != "linux" || app_spec.per_os.len() == 1)
            })
            .map(|(osf, _)| osf.clone())
            .collect();
        unversioned.sort();
        if let Some(first) = unversioned.first() {
            return Err(err(format!(
                "{where_}: requires.min_version needs a version source under app.{first} (kind is none)"
            )));
        }
    }
    Ok(RequiresSpec {
        app: needs_app,
        min_version,
        gpu,
    })
}

/// Parse both blocks of one declaration. `where_` is the human label in error
/// messages.
pub fn parse_declaration(
    name: &str,
    raw_app: Option<&Value>,
    raw_requires: Option<&Value>,
    where_: &str,
) -> Result<Declaration, DeclarationError> {
    let app = parse_app(raw_app, name, where_)?;
    let requires = parse_requires(raw_requires, app.as_ref(), where_)?;
    Ok(Declaration {
        name: name.to_string(),
        app,
        requires,
    })
}

fn registry() -> &'static Mutex<HashMap<String, Declaration>> {
    static REGISTRY: OnceLock<Mutex<HashMap<String, Declaration>>> = OnceLock::new();
    REGISTRY.get_or_init(|| Mutex::new(HashMap::new()))
}

static ON_CHANGE: Mutex<Option<Arc<dyn Fn() + Send + Sync>>> = Mutex::new(None);

/// Port of the `declaration.on_change` hook: called once per
/// [`register`]/[`unregister`]/[`clear`].
pub fn set_on_change(hook: Option<Arc<dyn Fn() + Send + Sync>>) {
    *ON_CHANGE.lock().expect("declaration on_change") = hook;
}

fn changed() {
    let hook = ON_CHANGE.lock().expect("declaration on_change").clone();
    if let Some(f) = hook {
        f();
    }
}

/// Record which application declaration gates *server_name*.
pub fn register(server_name: &str, decl: Declaration) {
    registry()
        .lock()
        .expect("declaration registry")
        .insert(server_name.to_string(), decl);
    changed();
}

/// Remove the declaration registered for *server_name*.
pub fn unregister(server_name: &str) {
    registry()
        .lock()
        .expect("declaration registry")
        .remove(server_name);
    changed();
}

/// Return the declaration registered for *server_name*, if any.
pub fn lookup(server_name: &str) -> Option<Declaration> {
    registry()
        .lock()
        .expect("declaration registry")
        .get(server_name)
        .cloned()
}

/// Drop every registration.
pub fn clear() {
    registry().lock().expect("declaration registry").clear();
    changed();
}
