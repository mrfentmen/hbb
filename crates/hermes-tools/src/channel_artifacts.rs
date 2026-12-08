//! One native manifest/feed writer for admitted previews and protected releases,
//! ported from `scripts/bundles/channel_artifacts.py` @ `a6d60ed`.
//!
//! Upstream `assemble` binds receipt-bound native metadata (per-arch electron
//! feed legs, Windows bundle manifests, on-disk packages or their receipts) to
//! a channel manifest plus the two neutral stable feeds (`darwin/stable-mac.yml`
//! and `win32/stable.appinstaller`). The small validators it borrows from
//! `hermes_cli/release_channels.py` (`build_prefix`, `canonical_json`,
//! `validate_manifest` and the `*_key`/`require_*` matchers), the bundle
//! selectors from `scripts/bundles/release_artifacts.py` (`single`,
//! `select_windows_bundles`, `validate_windows_*_bundle`, `write_appinstaller`),
//! `MANIFEST_TARGETS` from `scripts/releases/desktop_targets.py`, and
//! `is_canary_tag` from `hermes_cli/update_channel.py` are re-implemented here
//! so this module has no cross-crate seam.
//!
//! DOCUMENTED DIVERGENCES (same names as in module docs):
//! - Python raises three unrelated error kinds (`ChannelError`, the
//!   `release_artifacts` `ValueError`s, and `KeyError`/`OSError` for missing
//!   inputs). Rust folds every failure into the single `ChannelError` below,
//!   keeping the upstream message wherever upstream defines one. Missing-field
//!   `KeyError`s and missing-file `OSError`s become fail-closed `ChannelError`s.
//! - `validate_request` is scoped to what this module emits and cross-checks
//!   (schema, build ID, channel, repository, identity shape, archive
//!   authority). Sequence/version coupling, `bundleEnv`, commit fields, and
//!   the release-tag policy branches stay owned by the future
//!   `hermes_cli.release_channels` port and are not duplicated here.
//! - `single` operates on names/URLs, so its "found" list renders the selected
//!   keys; upstream renders the whole items. It still errors unless exactly one
//!   matches.
//! - The per-arch macOS feed leg (`<arch>-*-mac.yml`) is read with a minimal
//!   line parser for `url`/`sha512`/`size` triples (`Cargo.toml` is frozen, so
//!   no YAML crate is added); full YAML feeds stay out of scope.
//! - `write_appinstaller` emits the same elements, attributes, and namespace as
//!   `xml.etree`, but the declaration and empty elements use double quotes.
//!   Compare parsed XML, not bytes.
//! - `canonical_json` escapes non-ASCII as `\uXXXX` (upstream
//!   `ensure_ascii=True`); `serde_json` alone would pass UTF-8 through.

use std::collections::{BTreeMap, HashSet};
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use base64::Engine as _;
use regex::Regex;
use serde_json::Value;

/// `ChannelError(ValueError)`: invalid, unavailable, or untrusted channel
/// metadata (never a fallback). Also carries every `release_artifacts`
/// `ValueError` and missing-input failure with the upstream message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChannelError {
    message: String,
}

impl ChannelError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }

    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for ChannelError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ChannelError {}

/// `desktop_targets.MANIFEST_TARGETS`: every native target a release builds.
/// Manifest rows name the platform `macos`/`windows`.
pub const MANIFEST_TARGETS: [(&str, &str); 3] =
    [("macos", "arm64"), ("windows", "arm64"), ("windows", "x64")];

const MAX_SEQUENCE: u64 = 4_294_967_295;
const MAX_SAFE_INTEGER: u64 = 9_007_199_254_740_991;

fn re(pattern: &str) -> Regex {
    Regex::new(pattern).expect("channel_artifacts regex")
}

/// `release_channels._RESERVED`: bare host-reserved file stems.
fn is_reserved(name: &str) -> bool {
    match name {
        "con" | "prn" | "aux" | "nul" => true,
        _ => {
            let stem = name.as_bytes();
            stem.len() == 4
                && (name.starts_with("com") || name.starts_with("lpt"))
                && matches!(stem[3], b'1'..=b'9')
        }
    }
}

fn build_id_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| re(r"\A[0-9a-f]{32}\z"))
}

fn channel_name_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| re(r"\A[a-z0-9]+(?:-[a-z0-9]+)*\z"))
}

fn repository_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| re(r"\A[A-Za-z0-9][A-Za-z0-9_-]*/[A-Za-z0-9][A-Za-z0-9_.-]*\z"))
}

fn sha256_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| re(r"\A[0-9a-f]{64}\z"))
}

fn artifact_key_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| re(r"\A[A-Za-z0-9_./+-]+\z"))
}

fn token_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| re(r"\A[0-9a-f]{16}\z"))
}

fn display_name_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| re(r"\A[A-Za-z0-9][A-Za-z0-9 ._-]{0,79}\z"))
}

fn pascal_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| re(r"\A[A-Za-z][A-Za-z0-9]{0,63}\z"))
}

fn app_id_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| re(r"\A[a-z][a-z0-9.-]{2,127}\z"))
}

fn msix_id_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| re(r"\A[A-Za-z][A-Za-z0-9.-]{2,49}\z"))
}

fn cli_name_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| re(r"\A[a-z][a-z0-9-]{0,63}\z"))
}

fn executable_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| re(r"\A[A-Za-z][A-Za-z0-9 ._-]{0,79}\z"))
}

fn team_id_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| re(r"\A[A-Z0-9]{10}\z"))
}

fn canary_tag_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        re(r"\Acanary\.20\d{6}T\d{6}Z-v(?:0|[1-9]\d{0,2})\.(?:0|[1-9]\d*)\.(?:0|[1-9]\d*)\z")
    })
}

/// `release_channels.validate_name`: channel names are data, never invented.
pub fn validate_name(value: &Value) -> Result<String, ChannelError> {
    let name = value.as_str().ok_or_else(|| ChannelError::new("Invalid channel name"))?;
    if name.len() > 32 || is_reserved(name) || !channel_name_re().is_match(name) {
        return Err(ChannelError::new("Invalid channel name"));
    }
    Ok(name.to_string())
}

/// `release_channels.validate_repository`.
pub fn validate_repository(value: &Value) -> Result<String, ChannelError> {
    let repo = value.as_str().ok_or_else(|| ChannelError::new("Invalid repository"))?;
    if !repository_re().is_match(repo) {
        return Err(ChannelError::new("Invalid repository"));
    }
    Ok(repo.to_string())
}

/// `release_channels.require_sha256`.
pub fn require_sha256(value: &Value) -> Result<String, ChannelError> {
    let digest = value.as_str().ok_or_else(|| ChannelError::new("Invalid SHA256"))?;
    if !sha256_re().is_match(digest) {
        return Err(ChannelError::new("Invalid SHA256"));
    }
    Ok(digest.to_string())
}

/// `release_channels.build_prefix`: the admitted build namespace.
pub fn build_prefix(build_id: &str) -> Result<String, ChannelError> {
    if !build_id_re().is_match(build_id) {
        return Err(ChannelError::new("Invalid build ID"));
    }
    Ok(format!("releases/channel-builds/{build_id}/"))
}

/// `release_channels.artifact_key`.
pub fn artifact_key(value: &Value) -> Result<String, ChannelError> {
    let invalid = || ChannelError::new("Invalid artifact key");
    let key = value.as_str().ok_or_else(invalid)?;
    if !artifact_key_re().is_match(key) || !key.starts_with("releases/") {
        return Err(invalid());
    }
    for segment in key.split('/') {
        if segment.is_empty() || segment == "." || segment == ".." || segment.ends_with('.') {
            return Err(invalid());
        }
        let stem = segment.split('.').next().unwrap_or("");
        if is_reserved(&stem.to_lowercase()) {
            return Err(invalid());
        }
    }
    Ok(key.to_string())
}

/// `release_channels.public_base`: the archive authority a feed may point at.
pub fn public_base(value: &str) -> Result<String, ChannelError> {
    let invalid = || ChannelError::new("Invalid channel archive authority");
    if value.chars().any(|c| (c as u32) <= 32) {
        return Err(invalid());
    }
    if value.contains('%') || value.contains('\\') || value.contains(';') {
        return Err(invalid());
    }
    let (scheme, rest) = value.split_once("://").ok_or_else(invalid)?;
    let (authority, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, ""),
    };
    if authority.contains('@') || path.contains('?') || path.contains('#') {
        return Err(invalid());
    }
    let host = if let Some(stripped) = authority.strip_prefix('[') {
        stripped.split(']').next().ok_or_else(invalid)?
    } else {
        authority.split(':').next().unwrap_or("")
    };
    if host.is_empty() {
        return Err(invalid());
    }
    let http_local = scheme == "http" && matches!(host, "127.0.0.1" | "localhost" | "::1");
    if scheme != "https" && !http_local {
        return Err(invalid());
    }
    if path.split('/').any(|part| part == "." || part == "..") {
        return Err(invalid());
    }
    Ok(value.trim_end_matches('/').to_string())
}

/// `release_channels.validate_identity`.
pub fn validate_identity(value: &Value) -> Result<(), ChannelError> {
    let obj = value.as_object().ok_or_else(|| ChannelError::new("Invalid channel identity"))?;
    let field = |name: &str| obj.get(name).and_then(Value::as_str).unwrap_or("");
    if !token_re().is_match(field("token")) {
        return Err(ChannelError::new("Invalid identity token"));
    }
    if !display_name_re().is_match(field("displayName")) {
        return Err(ChannelError::new("Invalid identity display name"));
    }
    for name in ["appNamePascal", "artifactNamePascal"] {
        if !pascal_re().is_match(field(name)) {
            return Err(ChannelError::new(format!("Invalid {name}")));
        }
    }
    if !app_id_re().is_match(field("appId")) {
        return Err(ChannelError::new("Invalid app ID"));
    }
    if !msix_id_re().is_match(field("msixAppIdWithOrg")) {
        return Err(ChannelError::new("Invalid MSIX identity"));
    }
    if !cli_name_re().is_match(field("cliName")) {
        return Err(ChannelError::new("Invalid CLI name"));
    }
    if !executable_re().is_match(field("windowsExecutableName")) {
        return Err(ChannelError::new("Invalid Windows executable"));
    }
    Ok(())
}

/// `release_channels.canonical_json`: sorted keys, compact separators,
/// ASCII-escaped, trailing newline.
pub fn canonical_json(value: &Value) -> Vec<u8> {
    let mut out = String::new();
    write_canonical(&mut out, value);
    out.push('\n');
    out.into_bytes()
}

fn write_canonical(out: &mut String, value: &Value) {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(true) => out.push_str("true"),
        Value::Bool(false) => out.push_str("false"),
        Value::Number(n) => out.push_str(&n.to_string()),
        Value::String(s) => append_json_string(out, s),
        Value::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_canonical(out, item);
            }
            out.push(']');
        }
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            out.push('{');
            for (i, key) in keys.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                append_json_string(out, key);
                out.push(':');
                write_canonical(out, &map[*key]);
            }
            out.push('}');
        }
    }
}

fn append_json_string(out: &mut String, s: &str) {
    let encoded = match serde_json::to_string(s) {
        Ok(encoded) => encoded,
        Err(_) => return,
    };
    for c in encoded.chars() {
        if c.is_ascii() {
            out.push(c);
        } else if (c as u32) <= 0xffff {
            out.push_str(&format!("\\u{:04x}", c as u32));
        } else {
            let v = (c as u32) - 0x10000;
            let high = 0xd800 + (v >> 10);
            let low = 0xdc00 + (v & 0x3ff);
            out.push_str(&format!("\\u{high:04x}\\u{low:04x}"));
        }
    }
}

/// `update_channel.is_canary_tag`: the canonical `canary.<stamp>-vX.Y.Z` shape.
pub fn is_canary_tag(tag: &Value) -> bool {
    match tag.as_str() {
        Some(raw) => canary_tag_re().is_match(raw.trim()),
        None => false,
    }
}

fn python_str_list(items: &[String]) -> String {
    let mut out = String::from("[");
    for (i, item) in items.iter().enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        out.push('\'');
        out.push_str(&item.replace('\\', "\\\\").replace('\'', "\\'"));
        out.push('\'');
    }
    out.push(']');
    out
}

/// `release_artifacts.single`: exactly one match or a typed error.
pub fn single(items: Vec<String>) -> Result<String, ChannelError> {
    if items.len() != 1 {
        let found = python_str_list(&items);
        return Err(ChannelError::new(format!("Expected exactly one artifact, found {found}")));
    }
    let mut items = items;
    Ok(items.remove(0))
}

/// `release_artifacts.select_windows_bundles`: the universal out-of-store
/// `.msixbundle` plus any per-arch pair. `Store-` bundles are skipped.
pub fn select_windows_bundles<'a>(
    names: impl IntoIterator<Item = &'a str>,
) -> Result<(String, BTreeMap<String, String>), ChannelError> {
    let mut universal: Vec<String> = Vec::new();
    let mut x64: Vec<String> = Vec::new();
    let mut arm64: Vec<String> = Vec::new();
    for name in names {
        if !name.ends_with(".msixbundle") || name.starts_with("Store-") {
            continue;
        }
        if name.ends_with("-win.msixbundle") {
            universal.push(name.to_string());
        } else if name.ends_with("-win-x64.msixbundle") {
            x64.push(name.to_string());
        } else if name.ends_with("-win-arm64.msixbundle") {
            arm64.push(name.to_string());
        } else {
            let message = format!("Unrecognized Windows bundle filename: {name}");
            return Err(ChannelError::new(message));
        }
    }
    if universal.len() != 1 {
        let found = python_str_list(&universal);
        let message = format!("Expected one universal bundle, found {found}");
        return Err(ChannelError::new(message));
    }
    if x64.is_empty() && arm64.is_empty() {
        let mut universal = universal;
        return Ok((universal.remove(0), BTreeMap::new()));
    }
    if x64.len() != 1 || arm64.len() != 1 {
        let rendered = format!(
            "{{'x64': {}, 'arm64': {}}}",
            python_str_list(&x64),
            python_str_list(&arm64)
        );
        let mut message =
            String::from("Incomplete per-arch Windows bundles (expected both x64 and arm64): ");
        message.push_str(&rendered);
        return Err(ChannelError::new(message));
    }
    let mut per_arch = BTreeMap::new();
    per_arch.insert("x64".to_string(), x64.remove(0));
    per_arch.insert("arm64".to_string(), arm64.remove(0));
    Ok((universal.remove(0), per_arch))
}

struct BundleFacts {
    name: Option<String>,
    publisher: Option<String>,
    version: Option<String>,
    archs: Vec<String>,
}

fn read_bundle_facts(bundle: &Path) -> Result<BundleFacts, ChannelError> {
    let failure = |detail: &str| ChannelError::new(format!("Invalid Windows bundle: {detail}"));
    let bytes = std::fs::read(bundle).map_err(|e| failure(&e.to_string()))?;
    let text = String::from_utf8(bytes).map_err(|e| failure(&e.to_string()))?;
    let doc = roxmltree::Document::parse(&text).map_err(|e| failure(&e.to_string()))?;
    let attr = |element: &str, name: &str| {
        doc.descendants()
            .find(|n| n.is_element() && n.tag_name().name() == element)
            .and_then(|n| n.attribute(name))
            .map(str::to_string)
    };
    let mut archs = Vec::new();
    for packages in doc
        .descendants()
        .filter(|n| n.is_element() && n.tag_name().name() == "Packages")
    {
        let apps = packages
            .children()
            .filter(|n| n.is_element() && n.tag_name().name() == "Package");
        for package in apps {
            if package.attribute("Type") == Some("application") {
                let arch = package.attribute("Architecture").unwrap_or("").to_string();
                archs.push(arch);
            }
        }
    }
    archs.sort();
    Ok(BundleFacts {
        name: attr("Identity", "Name"),
        publisher: attr("Identity", "Publisher"),
        version: attr("Identity", "Version"),
        archs,
    })
}

/// `release_artifacts.validate_windows_bundle`: the universal bundle matches
/// both Windows package rows and covers both architectures.
pub fn validate_windows_bundle(bundle: &Path, windows: &[Value]) -> Result<(), ChannelError> {
    let mut archs: Vec<&str> = windows
        .iter()
        .filter_map(|row| row.get("arch")?.as_str())
        .collect();
    archs.sort();
    if archs != ["arm64", "x64"] {
        return Err(ChannelError::new("Windows metadata must include both architectures"));
    }
    for field in ["identity", "publisher", "version", "applicationId"] {
        let first = windows[0].get(field).and_then(Value::as_str).unwrap_or("");
        let second = windows[1].get(field).and_then(Value::as_str).unwrap_or("");
        if first.is_empty() || first != second {
            let message = format!("Windows packages disagree on {field}");
            return Err(ChannelError::new(message));
        }
    }
    let facts = read_bundle_facts(bundle)?;
    let row = &windows[0];
    if facts.name.as_deref() != row.get("identity").and_then(Value::as_str)
        || facts.publisher.as_deref() != row.get("publisher").and_then(Value::as_str)
        || facts.version.as_deref() != row.get("version").and_then(Value::as_str)
    {
        return Err(ChannelError::new("Universal bundle identity does not match its packages"));
    }
    if facts.archs != [String::from("arm64"), String::from("x64")] {
        return Err(ChannelError::new("Universal bundle must cover both architectures"));
    }
    Ok(())
}

/// `release_artifacts.validate_windows_arch_bundle`: a per-arch bundle matches
/// its package row and carries only that architecture.
pub fn validate_windows_arch_bundle(bundle: &Path, row: &Value) -> Result<(), ChannelError> {
    let facts = read_bundle_facts(bundle)?;
    if facts.name.as_deref() != row.get("identity").and_then(Value::as_str)
        || facts.publisher.as_deref() != row.get("publisher").and_then(Value::as_str)
        || facts.version.as_deref() != row.get("version").and_then(Value::as_str)
    {
        return Err(ChannelError::new("Per-arch bundle identity does not match its package"));
    }
    let want = row.get("arch").and_then(Value::as_str).unwrap_or("");
    if facts.archs != [want.to_string()] {
        let found = python_str_list(&facts.archs);
        let message =
            format!("Per-arch bundle architecture mismatch: expected [{want}], found {found}");
        return Err(ChannelError::new(message));
    }
    Ok(())
}

fn escape_attr(value: &str) -> String {
    value.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// `release_artifacts.write_appinstaller`: serialize verified package facts.
/// Callers own channel/acceptance policy.
pub fn write_appinstaller(
    out: &Path,
    identity: &str,
    publisher: &str,
    version: &str,
    self_uri: &str,
    artifact_uri: &str,
    update_policy: &str,
) -> Result<(), ChannelError> {
    if identity.is_empty()
        || publisher.is_empty()
        || version.is_empty()
        || self_uri.is_empty()
        || artifact_uri.is_empty()
    {
        return Err(ChannelError::new(
            "Explicit identity, publisher, version, self URI and artifact URI are required",
        ));
    }
    if update_policy != "automatic" && update_policy != "pinned" {
        return Err(ChannelError::new("Unknown App Installer update policy"));
    }
    const NS: &str = "http://schemas.microsoft.com/appx/appinstaller/2017/2";
    let mut xml = String::from("<?xml version=\"1.0\" encoding=\"utf-8\"?>");
    xml.push_str("<AppInstaller xmlns=\"");
    xml.push_str(NS);
    xml.push_str("\" Uri=\"");
    xml.push_str(&escape_attr(self_uri));
    xml.push_str("\" Version=\"");
    xml.push_str(&escape_attr(version));
    xml.push_str("\"><MainBundle Name=\"");
    xml.push_str(&escape_attr(identity));
    xml.push_str("\" Publisher=\"");
    xml.push_str(&escape_attr(publisher));
    xml.push_str("\" Version=\"");
    xml.push_str(&escape_attr(version));
    xml.push_str("\" Uri=\"");
    xml.push_str(&escape_attr(artifact_uri));
    xml.push_str("\" />");
    if update_policy == "automatic" {
        xml.push_str("<UpdateSettings>");
        xml.push_str("<OnLaunch HoursBetweenUpdateChecks=\"12\" />");
        xml.push_str("</UpdateSettings>");
    }
    xml.push_str("</AppInstaller>");
    if let Some(parent) = out.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| ChannelError::new(format!("Cannot write App Installer: {e}")))?;
    }
    std::fs::write(out, xml.as_bytes())
        .map_err(|e| ChannelError::new(format!("Cannot write App Installer: {e}")))?;
    Ok(())
}

fn integer(value: &Value, label: &str, minimum: u64, maximum: u64) -> Result<u64, ChannelError> {
    let n = match value {
        Value::Number(n) if !n.is_f64() => {
            n.as_u64().or_else(|| n.as_i64().and_then(|i| u64::try_from(i).ok()))
        }
        _ => None,
    };
    match n {
        Some(v) if v >= minimum && v <= maximum => Ok(v),
        _ => Err(ChannelError::new(format!("Invalid {label}"))),
    }
}

fn json_int(value: &Value) -> Option<i128> {
    match value {
        Value::Number(n) => n
            .as_i64()
            .map(|v| v as i128)
            .or_else(|| n.as_u64().map(|v| v as i128)),
        _ => None,
    }
}

fn validate_request_shape(
    request: &Value,
    repository: Option<&str>,
    base_url: &str,
) -> Result<(), ChannelError> {
    let obj = request.as_object().ok_or_else(|| ChannelError::new("Unsupported channel schema"))?;
    if !matches!(
        obj.get("schema"),
        Some(Value::Number(n)) if n.as_i64() == Some(1) || n.as_u64() == Some(1)
    ) {
        return Err(ChannelError::new("Unsupported channel schema"));
    }
    let build_id = obj
        .get("buildId")
        .and_then(Value::as_str)
        .ok_or_else(|| ChannelError::new("Invalid build ID"))?;
    build_prefix(build_id)?;
    let channel = obj.get("channel").ok_or_else(|| ChannelError::new("Invalid channel name"))?;
    validate_name(channel)?;
    let actual_repo = obj
        .get("repository")
        .ok_or_else(|| ChannelError::new("Invalid repository"))?;
    let actual_repo = validate_repository(actual_repo)?;
    if let Some(expected) = repository {
        if actual_repo.to_lowercase() != expected.to_lowercase() {
            return Err(ChannelError::new("Channel repository authority mismatch"));
        }
    }
    let identity = obj
        .get("identity")
        .ok_or_else(|| ChannelError::new("Invalid channel identity"))?;
    validate_identity(identity)?;
    let base = obj
        .get("publicBase")
        .and_then(Value::as_str)
        .ok_or_else(|| ChannelError::new("Invalid request archive authority"))?;
    if public_base(base)? != base {
        return Err(ChannelError::new("Invalid request archive authority"));
    }
    if public_base(base_url)? != base {
        return Err(ChannelError::new("Request archive authority mismatch"));
    }
    Ok(())
}

/// `release_channels.validate_manifest`, scoped to the manifest/record shapes
/// this module emits: schema and receiver-protocol checks, request/record
/// cross-checks, and the full per-package loop. See module docs for the
/// request-shape seam.
pub fn validate_manifest(
    manifest: &Value,
    record: &Value,
    base_url: &str,
) -> Result<(), ChannelError> {
    let obj = manifest.as_object().ok_or_else(|| ChannelError::new("Unsupported channel schema"))?;
    if !matches!(
        obj.get("schema"),
        Some(Value::Number(n)) if n.as_i64() == Some(1) || n.as_u64() == Some(1)
    ) {
        return Err(ChannelError::new("Unsupported channel schema"));
    }
    if let Some(proto) = obj.get("receiverProtocol") {
        integer(proto, "receiver protocol", 1, MAX_SAFE_INTEGER)?;
    }
    let request = obj
        .get("request")
        .and_then(Value::as_object)
        .ok_or_else(|| ChannelError::new("Unsupported channel schema"))?;
    let record_obj = record
        .as_object()
        .ok_or_else(|| ChannelError::new("Invalid channel record"))?;
    let record_repo = record_obj.get("repository").and_then(Value::as_str);
    validate_request_shape(&Value::Object(request.clone()), record_repo, base_url)?;
    let req_identity = request
        .get("identity")
        .ok_or_else(|| ChannelError::new("Manifest channel identity mismatch"))?;
    if Some(req_identity) != record_obj.get("identity") {
        return Err(ChannelError::new("Manifest channel identity mismatch"));
    }
    if request.get("channel").and_then(Value::as_str)
        != record_obj.get("name").and_then(Value::as_str)
    {
        return Err(ChannelError::new("Manifest channel mismatch"));
    }
    if let Some(head) = record_obj.get("head") {
        if !head.is_null() {
            let head_obj = head
                .as_object()
                .ok_or_else(|| ChannelError::new("Invalid channel head"))?;
            let head_build = head_obj
                .get("buildId")
                .and_then(Value::as_str)
                .ok_or_else(|| ChannelError::new("Invalid build ID"))?;
            let head_prefix = build_prefix(head_build)?;
            let sequence = head_obj.get("sequence").unwrap_or(&Value::Null);
            integer(sequence, "head sequence", 1, MAX_SEQUENCE)?;
            let manifest_key = format!("{head_prefix}build.json");
            if head_obj.get("manifestKey").and_then(Value::as_str)
                != Some(manifest_key.as_str())
            {
                return Err(ChannelError::new("Invalid channel manifest key"));
            }
            require_sha256(head_obj.get("sha256").unwrap_or(&Value::Null))?;
            for field in ["buildId", "sequence"] {
                if request.get(field) != head_obj.get(field) {
                    return Err(ChannelError::new("Manifest does not match channel head"));
                }
            }
        }
    }
    let packages = obj
        .get("packages")
        .and_then(Value::as_array)
        .ok_or_else(|| ChannelError::new("Build manifest has no packages"))?;
    if packages.is_empty() {
        return Err(ChannelError::new("Build manifest has no packages"));
    }
    let build_id = request
        .get("buildId")
        .and_then(Value::as_str)
        .ok_or_else(|| ChannelError::new("Invalid build ID"))?;
    let mut prefixes = vec![build_prefix(build_id)?];
    let policy = record_obj.get("policy").and_then(Value::as_str).unwrap_or("");
    if policy == "stable-release" || policy == "canary-release" {
        let tagged = request
            .get("archiveRef")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty());
        let archive = tagged.or_else(|| request.get("releaseTag").and_then(Value::as_str));
        prefixes.push(format!("releases/tag/{}/", archive.unwrap_or("")));
    }
    let req_identity_obj = request.get("identity").and_then(Value::as_object);
    let mut seen: HashSet<(&str, &str)> = HashSet::new();
    for package in packages {
        let pkg = package
            .as_object()
            .ok_or_else(|| ChannelError::new("Invalid native package"))?;
        let platform = pkg.get("platform").and_then(Value::as_str).unwrap_or("");
        let arch = pkg.get("arch").and_then(Value::as_str).unwrap_or("");
        let variant = pkg.get("variant").and_then(Value::as_str).unwrap_or("");
        if !matches!(platform, "darwin" | "win32")
            || !matches!(arch, "arm64" | "x64")
            || variant != "bundled"
        {
            return Err(ChannelError::new("Unsupported channel package target"));
        }
        if !seen.insert((platform, arch)) {
            return Err(ChannelError::new("Duplicate package target"));
        }
        let artifact = pkg
            .get("artifact")
            .and_then(Value::as_object)
            .ok_or_else(|| ChannelError::new("Invalid package artifact"))?;
        let key = artifact_key(artifact.get("key").unwrap_or(&Value::Null))?;
        if !prefixes.iter().any(|p| key.starts_with(p)) {
            return Err(ChannelError::new("Artifact outside admitted build namespace"));
        }
        require_sha256(artifact.get("sha256").unwrap_or(&Value::Null))?;
        let size = artifact.get("size").unwrap_or(&Value::Null);
        integer(size, "artifact size", 1, MAX_SAFE_INTEGER)?;
        let (identity_field, version_field, signing_field) = if platform == "darwin" {
            ("appId", "version", "teamId")
        } else {
            ("msixAppIdWithOrg", "windowsVersion", "publisher")
        };
        let want_identity = req_identity_obj
            .and_then(|id| id.get(identity_field))
            .and_then(Value::as_str);
        let want_version = request.get(version_field).and_then(Value::as_str);
        if pkg.get("identity").and_then(Value::as_str) != want_identity
            || pkg.get("version").and_then(Value::as_str) != want_version
        {
            return Err(ChannelError::new("Native package identity or version mismatch"));
        }
        let signing = pkg.get(signing_field).and_then(Value::as_str).unwrap_or("");
        if signing.is_empty() || signing.chars().any(|c| (c as u32) < 32) {
            return Err(ChannelError::new("Missing native signing identity"));
        }
        if platform == "darwin" && !team_id_re().is_match(signing) {
            return Err(ChannelError::new("Invalid Apple team ID"));
        }
        let feed = pkg
            .get("feed")
            .and_then(Value::as_object)
            .ok_or_else(|| {
                ChannelError::new("Channel native metadata requires a neutral stable feed")
            })?;
        if feed.get("channel").and_then(Value::as_str) != Some("stable") {
            return Err(ChannelError::new(
                "Channel native metadata requires a neutral stable feed",
            ));
        }
        let feed_key = artifact_key(feed.get("key").unwrap_or(&Value::Null))?;
        if !prefixes.iter().any(|p| feed_key.starts_with(p)) {
            return Err(ChannelError::new("Native metadata outside admitted build namespace"));
        }
    }
    Ok(())
}

fn flush_leg(
    current: &mut Option<(String, Option<String>, Option<i128>)>,
    entries: &mut Vec<(String, String, Option<i128>)>,
) {
    if let Some((url, sha, size)) = current.take() {
        entries.push((url, sha.unwrap_or_default(), size));
    }
}

fn parse_feed_leg(text: &str) -> Vec<(String, String, Option<i128>)> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut entries = Vec::new();
    let mut current: Option<(String, Option<String>, Option<i128>)> = None;
    let mut in_files = false;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let indent = line.len() - line.trim_start().len();
        if indent == 0 && trimmed.ends_with(':') {
            flush_leg(&mut current, &mut entries);
            in_files = trimmed == "files:";
            continue;
        }
        if !in_files {
            continue;
        }
        let item = trimmed.strip_prefix('-').unwrap_or(trimmed).trim_start();
        if let Some(rest) = item.strip_prefix("url:") {
            flush_leg(&mut current, &mut entries);
            let name = rest.trim().trim_matches(|c| c == '"' || c == '\'').to_string();
            current = Some((name, None, None));
        } else if let Some(entry) = current.as_mut() {
            if let Some(rest) = trimmed.strip_prefix("sha512:") {
                let digest = rest.trim().trim_matches(|c| c == '"' || c == '\'').to_string();
                entry.1 = Some(digest);
            } else if let Some(rest) = trimmed.strip_prefix("size:") {
                entry.2 = rest.trim().parse::<i128>().ok();
            }
        }
    }
    flush_leg(&mut current, &mut entries);
    entries
}

/// Receipt-bound per-arch digests from the `<arch>-*-mac.yml` electron feed
/// leg (`_leg_sha512`). Only used when `local_bytes` is false.
fn leg_sha512(
    root: &Path,
    files: &serde_json::Map<String, Value>,
    arch: &str,
) -> Result<BTreeMap<String, String>, ChannelError> {
    let legs: Vec<String> = files
        .keys()
        .filter(|name| name.starts_with(&format!("{arch}-")) && name.ends_with("-mac.yml"))
        .cloned()
        .collect();
    let leg = single(legs)?;
    if !root.join(&leg).is_file() {
        let message = format!("Missing receipt-bound macOS feed leg: {leg}");
        return Err(ChannelError::new(message));
    }
    let text = std::fs::read_to_string(root.join(&leg)).map_err(|_| {
        let message = format!("Missing receipt-bound macOS feed leg: {leg}");
        ChannelError::new(message)
    })?;
    let mut digests = BTreeMap::new();
    for (url, sha512, size) in parse_feed_leg(&text) {
        let receipt_size = files.get(&url).and_then(|r| r.get("size")).and_then(json_int);
        if !files.contains_key(&url) || receipt_size != size {
            let message = format!("macOS feed leg disagrees with its receipts: {url}");
            return Err(ChannelError::new(message));
        }
        digests.insert(url, sha512);
    }
    Ok(digests)
}

/// Every native target is required (`desktop_targets.MANIFEST_TARGETS`).
///
/// `local_bytes=False` trusts the receipts instead of downloaded packages:
/// every artifact is bound by its receipt sha256 (and was validated when the
/// candidate was accepted), the macOS sha512s come from the receipt-bound
/// per-arch feed legs, and no multi-GB package needs to be on disk.
///
/// Returns the manifest and the `[feed, descriptor]` paths it wrote.
pub fn assemble(
    request: &Value,
    native: &Value,
    root: &Path,
    artifact_prefix: &str,
    local_bytes: bool,
) -> Result<(Value, Vec<PathBuf>), ChannelError> {
    let native_obj = native
        .as_object()
        .ok_or_else(|| ChannelError::new("Invalid native metadata"))?;
    let files = native_obj
        .get("files")
        .and_then(Value::as_object)
        .ok_or_else(|| ChannelError::new("Invalid native metadata"))?;
    let rows = native_obj
        .get("packages")
        .and_then(Value::as_array)
        .ok_or_else(|| ChannelError::new("Invalid native metadata"))?;
    let mut targets: Vec<(&str, &str)> = rows
        .iter()
        .map(|row| {
            (
                row.get("platform").and_then(Value::as_str).unwrap_or(""),
                row.get("arch").and_then(Value::as_str).unwrap_or(""),
            )
        })
        .collect();
    targets.sort();
    let mut want = MANIFEST_TARGETS.to_vec();
    want.sort();
    if targets != want {
        return Err(ChannelError::new(
            "Native metadata must cover macOS arm64 and both Windows architectures",
        ));
    }
    let req = request
        .as_object()
        .ok_or_else(|| ChannelError::new("Invalid channel request"))?;
    let build_id = req
        .get("buildId")
        .and_then(Value::as_str)
        .ok_or_else(|| ChannelError::new("Invalid build ID"))?;
    let prefix = build_prefix(build_id)?;
    let base = req
        .get("publicBase")
        .and_then(Value::as_str)
        .ok_or_else(|| ChannelError::new("Invalid request archive authority"))?;
    let windows: Vec<Value> = rows
        .iter()
        .filter(|row| row.get("platform").and_then(Value::as_str) == Some("windows"))
        .cloned()
        .collect();
    let first_windows = windows
        .first()
        .ok_or_else(|| ChannelError::new("Windows application identity mismatch"))?;
    let app_pascal = req
        .get("identity")
        .and_then(|id| id.get("appNamePascal"))
        .and_then(Value::as_str)
        .unwrap_or("");
    if app_pascal.is_empty()
        || first_windows.get("applicationId").and_then(Value::as_str) != Some(app_pascal)
    {
        return Err(ChannelError::new("Windows application identity mismatch"));
    }
    let file_names: Vec<&str> = files.keys().map(String::as_str).collect();
    let (bundle_name, per_arch) = select_windows_bundles(file_names)?;
    if local_bytes {
        validate_windows_bundle(&root.join(&bundle_name), &windows)?;
        for row in &windows {
            let arch = row.get("arch").and_then(Value::as_str).unwrap_or("");
            if let Some(name) = per_arch.get(arch) {
                validate_windows_arch_bundle(&root.join(name), row)?;
            }
        }
    }
    let mut packages = Vec::new();
    let mut mac_files = Vec::new();
    for row in rows {
        let mac = row.get("platform").and_then(Value::as_str) == Some("macos");
        let filename = if mac {
            row.get("filename")
                .and_then(Value::as_str)
                .ok_or_else(|| ChannelError::new("Missing receipt-bound native artifact"))?
                .to_string()
        } else {
            bundle_name.clone()
        };
        let receipt = files
            .get(&filename)
            .ok_or_else(|| ChannelError::new("Missing receipt-bound native artifact"))?;
        if local_bytes && !root.join(&filename).is_file() {
            return Err(ChannelError::new("Missing receipt-bound native artifact"));
        }
        let signing_field = if mac { "teamId" } else { "publisher" };
        let mut artifact = serde_json::Map::new();
        let artifact_key_value = format!("{artifact_prefix}{filename}");
        artifact.insert("key".to_string(), Value::String(artifact_key_value));
        artifact.insert(
            "sha256".to_string(),
            receipt.get("sha256").cloned().unwrap_or(Value::Null),
        );
        artifact.insert("size".to_string(), receipt.get("size").cloned().unwrap_or(Value::Null));
        let feed_key = if mac {
            format!("{prefix}darwin/stable-mac.yml")
        } else {
            format!("{prefix}win32/stable.appinstaller")
        };
        let mut package = serde_json::Map::new();
        let model_platform = if mac { "darwin" } else { "win32" };
        package.insert("platform".to_string(), Value::String(model_platform.to_string()));
        package.insert("arch".to_string(), row.get("arch").cloned().unwrap_or(Value::Null));
        package.insert("variant".to_string(), Value::String("bundled".to_string()));
        package.insert("identity".to_string(), row.get("identity").cloned().unwrap_or(Value::Null));
        package.insert("version".to_string(), row.get("version").cloned().unwrap_or(Value::Null));
        let signing = row.get(signing_field).cloned().unwrap_or(Value::Null);
        package.insert(signing_field.to_string(), signing);
        package.insert("artifact".to_string(), Value::Object(artifact));
        let mut feed = serde_json::Map::new();
        feed.insert("key".to_string(), Value::String(feed_key));
        feed.insert("channel".to_string(), Value::String("stable".to_string()));
        package.insert("feed".to_string(), Value::Object(feed));
        packages.push(Value::Object(package));
        if mac {
            let arch = row.get("arch").and_then(Value::as_str).unwrap_or("");
            let leg_digests = if local_bytes {
                None
            } else {
                Some(leg_sha512(root, files, arch)?)
            };
            let stem = filename.strip_suffix(".zip").unwrap_or(&filename);
            for name in [filename.clone(), format!("{stem}.dmg")] {
                let blockmap = format!("{name}.blockmap");
                for item in [&name, &blockmap] {
                    let bound = files.contains_key(item);
                    let present = !local_bytes || root.join(item).is_file();
                    if !bound || !present {
                        return Err(ChannelError::new(
                            "Missing receipt-bound macOS package or blockmap",
                        ));
                    }
                }
                let digest = match &leg_digests {
                    Some(digests) => digests.get(&name).cloned().ok_or_else(|| {
                        let message = format!("macOS feed leg has no sha512 for {name}");
                        ChannelError::new(message)
                    })?,
                    None => {
                        let bytes = std::fs::read(root.join(&name)).map_err(|_| {
                            ChannelError::new("Missing receipt-bound macOS package or blockmap")
                        })?;
                        use sha2::Digest;
                        let mut hasher = sha2::Sha512::new();
                        hasher.update(&bytes);
                        base64::engine::general_purpose::STANDARD.encode(hasher.finalize())
                    }
                };
                let size = files
                    .get(&name)
                    .and_then(|r| r.get("size"))
                    .cloned()
                    .unwrap_or(Value::Null);
                mac_files.push(serde_json::json!({
                    "url": format!("{base}/{artifact_prefix}{name}"),
                    "sha512": digest,
                    "size": size,
                }));
            }
        }
    }
    let mut manifest_map = serde_json::Map::new();
    manifest_map.insert("schema".to_string(), Value::from(1));
    manifest_map.insert("request".to_string(), request.clone());
    manifest_map.insert("packages".to_string(), Value::Array(packages));
    let all_pinned = rows.iter().all(|row| {
        matches!(
            row.get("receiverProtocol"),
            Some(Value::Number(n)) if n.as_i64() == Some(1) || n.as_u64() == Some(1)
        )
    });
    if all_pinned {
        manifest_map.insert("receiverProtocol".to_string(), Value::from(1));
    }
    let manifest = Value::Object(manifest_map);
    let tag = req.get("releaseTag").and_then(Value::as_str).unwrap_or("");
    let policy = if tag.is_empty() {
        "preview"
    } else if is_canary_tag(&Value::String(tag.to_string())) {
        "canary-release"
    } else {
        "stable-release"
    };
    let mut record_map = serde_json::Map::new();
    record_map.insert("name".to_string(), req.get("channel").cloned().unwrap_or(Value::Null));
    record_map.insert(
        "repository".to_string(),
        req.get("repository").cloned().unwrap_or(Value::Null),
    );
    record_map.insert("identity".to_string(), req.get("identity").cloned().unwrap_or(Value::Null));
    record_map.insert("policy".to_string(), Value::String(policy.to_string()));
    record_map.insert("head".to_string(), Value::Null);
    let record = Value::Object(record_map);
    validate_manifest(&manifest, &record, base)?;
    let descriptor = root.join("win32").join("stable.appinstaller");
    let win_identity = first_windows.get("identity").and_then(Value::as_str).unwrap_or("");
    let win_publisher = first_windows.get("publisher").and_then(Value::as_str).unwrap_or("");
    let win_version = first_windows.get("version").and_then(Value::as_str).unwrap_or("");
    let self_uri = format!("{base}/{prefix}win32/stable.appinstaller");
    let artifact_uri = format!("{base}/{artifact_prefix}{bundle_name}");
    write_appinstaller(
        &descriptor,
        win_identity,
        win_publisher,
        win_version,
        &self_uri,
        &artifact_uri,
        "pinned",
    )?;
    let feed_path = root.join("darwin").join("stable-mac.yml");
    if let Some(parent) = feed_path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| ChannelError::new(format!("Cannot write macOS feed: {e}")))?;
    }
    let arm64_urls: Vec<String> = mac_files
        .iter()
        .filter_map(|entry| {
            let url = entry.get("url")?.as_str()?;
            url.ends_with("-arm64.zip").then(|| url.to_string())
        })
        .collect();
    let first_url = single(arm64_urls)?;
    let first = mac_files
        .iter()
        .find(|entry| entry.get("url").and_then(Value::as_str) == Some(first_url.as_str()))
        .ok_or_else(|| {
            let message = format!("macOS feed has no entry for {first_url}");
            ChannelError::new(message)
        })?;
    let first_path = first.get("url").cloned().unwrap_or(Value::Null);
    let first_sha512 = first.get("sha512").cloned().unwrap_or(Value::Null);
    let feed_value = serde_json::json!({
        "version": req.get("version").cloned().unwrap_or(Value::Null),
        "files": mac_files,
        "path": first_path,
        "sha512": first_sha512,
    });
    std::fs::write(&feed_path, canonical_json(&feed_value))
        .map_err(|e| ChannelError::new(format!("Cannot write macOS feed: {e}")))?;
    Ok((manifest, vec![feed_path, descriptor]))
}
