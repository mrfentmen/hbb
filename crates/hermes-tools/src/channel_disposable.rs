//! Privileged disposable channel allocation policy.
//!
//! PARITY: `scripts/releases/channel_disposable.py` @ `a6d60ed` (whole module).
//!
//! The workflow's allocation step runs here for BOTH the disposable test path
//! (`disposable_channel`, scoped to a `ci-disposable/` namespace) and the
//! production preview path (`channel`, unscoped). The local `release.py`
//! `--channel` only dispatches; this privileged step creates the channel and
//! mints the immutable build request the build legs consume via job outputs.
//!
//! What is ported here (pure policy, no network):
//! - channel/release naming and key rules (`validate_name`, `channel_key`,
//!   `build_prefix`, `package_versions`, `canonical_json`);
//! - run-lease and repository checks (`require_run`, `require_commit_build_sha`);
//! - job-group selection (`parse_jobs`, `selects_all`);
//! - bundle-env decoding (`decode_bundle_env`);
//! - disposable R2 scope prefix and public-base selection
//!   (`disposable_scope_prefix`, `validate_scope_prefix`,
//!   `validate_public_base`, `channel_public_base_for_env`);
//! - allocation env gating (`resolve_allocation`): exclusive inputs, branding,
//!   protected names, build-request reuse refusal, partial job-group refusal;
//! - receiver reservation construction (`build_receiver_bundle`): the
//!   official-identity test packages `S`/`T`, never accepted/published
//!   releases, with `nextSequence == 3` and `head == None`;
//! - probe invariants (`check_probe_scope`, `check_probe_read`,
//!   `check_stale_write_accepted`, `check_probe_allocation`,
//!   `check_probe_readback`) and receiver-scope gating
//!   (`require_receiver_scope`);
//! - job-output and summary rendering (`output_entries`,
//!   `format_github_output`, `build_summary`).
//!
//! DOCUMENTED SEAMS (not stubs): R2, `ChannelPublisher`/`R2ChannelStore`,
//! `commit_build.admit`, `product_identity` (node), and the CDN reader live
//! in unported crates. Callers supply storage snapshots (prefixes, existence
//! flags, sequences, readback values); this module decides and renders
//! exactly as upstream does, with identical error text. No fake success is
//! returned: every fallible decision is a `Result`.

use std::collections::BTreeMap;

use serde_json::Value;
use sha2::{Digest, Sha256};

/// Validation/allocation failure. Upstream raises `ValueError`/`ChannelError`;
/// the message text is preserved verbatim.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ChannelDisposableError {
    /// Upstream `ValueError`/`ChannelError` message, byte-identical.
    #[error("{0}")]
    Invalid(String),
}

impl ChannelDisposableError {
    fn msg(s: impl Into<String>) -> Self {
        Self::Invalid(s.into())
    }
}

/// Production fallback origin, exactly as `scripts/releases/r2.py`.
pub const DEFAULT_PUBLIC_URL: &str = "https://hermes-assets.nousresearch.com";

/// Names the disposable allocator refuses even inside a disposable namespace.
pub const PROTECTED_DISPOSABLE_NAMES: &[&str] = &["ci-cas-probe", "stable", "canary", "main"];

/// Workflow job groups, exactly as `scripts/releases/job_groups.py`.
pub const JOB_GROUPS: &[&str] = &[
    "darwin-arm64",
    "win32-arm64",
    "win32-x64",
    "win32-bundle",
    "linux-x64",
    "linux-arm64",
    "termux",
];

/// Comma-joined job groups for the `jobs must name at least one group` error.
pub const ALL_JOBS: &str = "darwin-arm64,win32-arm64,win32-x64,win32-bundle,linux-x64,linux-arm64,termux";

/// Bundle-env names permitted by `scripts/releases/bundle_env.py`.
pub const ALLOWED_BUNDLE_ENV: &[&str] = &[
    "HERMES_HOME",
    "HERMES_DATA_DIR_SUFFIX",
    "HERMES_DESKTOP_USER_DATA_DIR",
    "HERMES_SHARED_AUTH_DIR",
    "HERMES_PREVIEW_FULL_CONNECTORS",
];

/// Windows-reserved channel names rejected by `release_channels.validate_name`.
fn is_reserved_channel_name(name: &str) -> bool {
    matches!(
        name,
        "con" | "prn" | "aux" | "nul"
            | "com1" | "com2" | "com3" | "com4" | "com5" | "com6" | "com7" | "com8" | "com9"
            | "lpt1" | "lpt2" | "lpt3" | "lpt4" | "lpt5" | "lpt6" | "lpt7" | "lpt8" | "lpt9"
    )
}

/// `release_channels.validate_name`: `[a-z0-9]+(-[a-z0-9]+)*`, max 32, not reserved.
pub fn validate_name(value: &str) -> Result<String, ChannelDisposableError> {
    if value.is_empty() || value.len() > 32 {
        return Err(ChannelDisposableError::msg("Invalid channel name"));
    }
    for part in value.split('-') {
        if part.is_empty()
            || !part.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        {
            return Err(ChannelDisposableError::msg("Invalid channel name"));
        }
    }
    if is_reserved_channel_name(value) {
        return Err(ChannelDisposableError::msg("Invalid channel name"));
    }
    Ok(value.to_string())
}

/// `r2_scope.require_run`: `<run-id>` is `[1-9][0-9]{0,19}`.
pub fn require_run(value: &str) -> Result<String, ChannelDisposableError> {
    let bytes = value.as_bytes();
    if bytes.is_empty()
        || bytes.len() > 20
        || bytes[0] < b'1'
        || bytes[0] > b'9'
        || !bytes.iter().all(|b| b.is_ascii_digit())
    {
        return Err(ChannelDisposableError::msg(
            "Disposable R2 run must be <run-id>",
        ));
    }
    Ok(value.to_string())
}

/// `commit_build.require_commit`: exact full 40-char lowercase hex SHA.
pub fn require_commit_build_sha(value: &str) -> Result<String, ChannelDisposableError> {
    if value.len() != 40 || !value.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    {
        // `is_ascii_hexdigit` accepts A-F; upstream `[a-f0-9]` rejects uppercase.
        return Err(ChannelDisposableError::msg(
            "Commit builds require an exact full 40-character SHA",
        ));
    }
    Ok(value.to_string())
}

/// `release_channels` request-level commit check: `[a-f0-9]{40}`.
fn check_request_commit(value: &str) -> Result<(), ChannelDisposableError> {
    if value.len() != 40 || !value.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
        return Err(ChannelDisposableError::msg("Invalid commit"));
    }
    Ok(())
}

fn check_sha256(value: &str) -> Result<(), ChannelDisposableError> {
    if value.len() != 64 || !value.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
        return Err(ChannelDisposableError::msg("Invalid SHA256"));
    }
    Ok(())
}

fn check_build_id(value: &str) -> Result<(), ChannelDisposableError> {
    if value.len() != 32 || !value.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
        return Err(ChannelDisposableError::msg("Invalid build ID"));
    }
    Ok(())
}

/// `release_channels.channel_key`.
pub fn channel_key(name: &str) -> Result<String, ChannelDisposableError> {
    Ok(format!("releases/channels/{}.json", validate_name(name)?))
}

/// `release_channels.build_prefix`.
pub fn build_prefix(build_id: &str) -> Result<String, ChannelDisposableError> {
    check_build_id(build_id)?;
    Ok(format!("releases/channel-builds/{build_id}/"))
}

/// `release_channels.package_versions`: `0.0.S` and `0.S/65536.S%65536.0`.
pub fn package_versions(sequence: u64) -> Result<(String, String), ChannelDisposableError> {
    if sequence < 1 || sequence > 4_294_967_295 {
        return Err(ChannelDisposableError::msg("Invalid sequence"));
    }
    Ok((
        format!("0.0.{sequence}"),
        format!("0.{}.{}.0", sequence / 65536, sequence % 65536),
    ))
}

fn is_valid_repository(value: &str) -> bool {
    let Some((owner, name)) = value.split_once('/') else {
        return false;
    };
    if owner.is_empty() || name.is_empty() || value.matches('/').count() != 1 {
        return false;
    }
    let mut oc = owner.bytes();
    match oc.next() {
        Some(b) if b.is_ascii_alphanumeric() => {}
        _ => return false,
    }
    if !oc.all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-') {
        return false;
    }
    let mut nc = name.bytes();
    match nc.next() {
        Some(b) if b.is_ascii_alphanumeric() => {}
        _ => return false,
    }
    if !nc.all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-' || b == b'.') {
        return false;
    }
    true
}

fn is_valid_source_version(value: &str) -> bool {
    fn part(p: &str) -> bool {
        if p.is_empty() {
            return false;
        }
        if p == "0" {
            return true;
        }
        let b = p.as_bytes();
        b[0] >= b'1' && b[0] <= b'9' && b.iter().all(|c| c.is_ascii_digit())
    }
    let parts: Vec<&str> = value.split('.').collect();
    parts.len() == 3 && parts.iter().all(|p| part(p))
}

/// `release_channels.public_base`: archive authority validation, `rstrip("/")`.
pub fn validate_public_base(value: &str) -> Result<String, ChannelDisposableError> {
    fn invalid() -> ChannelDisposableError {
        ChannelDisposableError::msg("Invalid channel archive authority")
    }
    if value.is_empty()
        || value.contains('%')
        || value.contains('\\')
        || value.contains(';')
        || value.chars().any(|c| (c as u32) <= 32)
    {
        return Err(invalid());
    }
    let (scheme, rest) = value.split_once("://").ok_or_else(invalid)?;
    let (host, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, ""),
    };
    if host.is_empty() || host.contains('@') {
        return Err(invalid());
    }
    // Hostname without port (bracketed IPv6 included) for the http-localhost gate.
    let hostname = if let Some(bracketed) = host.strip_prefix('[') {
        bracketed.split(']').next().unwrap_or("")
    } else {
        host.split(':').next().unwrap_or("")
    };
    if hostname.is_empty() {
        return Err(invalid());
    }
    let http_local =
        scheme == "http" && matches!(hostname, "127.0.0.1" | "localhost" | "::1");
    if !(scheme == "https" || http_local) {
        return Err(invalid());
    }
    // Upstream also rejects query/fragment; a literal `?`/`#` never survives
    // a valid authority+path split, so check the raw value too.
    if value.contains('?') || value.contains('#') {
        return Err(invalid());
    }
    for segment in path.split('/') {
        if segment == "." || segment == ".." {
            return Err(invalid());
        }
    }
    Ok(value.trim_end_matches('/').to_string())
}

/// Python `ensure_ascii=True` escaping: control escapes literally,
/// non-ASCII as `\uXXXX` (surrogate pairs above U+FFFF).
fn py_escape_into(s: &str, out: &mut String) {
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c if (c as u32) < 0x80 => out.push(c),
            c if (c as u32) < 0x10000 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => {
                let v = c as u32 - 0x10000;
                let hi = 0xD800 + (v >> 10);
                let lo = 0xDC00 + (v & 0x3FF);
                out.push_str(&format!("\\u{hi:04x}\\u{lo:04x}"));
            }
        }
    }
}

fn compact_json(value: &Value) -> String {
    match value {
        Value::Null => "null".to_string(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => n.to_string(),
        Value::String(s) => {
            let mut out = String::with_capacity(s.len() + 2);
            out.push('"');
            py_escape_into(s, &mut out);
            out.push('"');
            out
        }
        Value::Array(items) => {
            let mut out = String::from("[");
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(&compact_json(item));
            }
            out.push(']');
            out
        }
        Value::Object(map) => {
            let mut entries: Vec<(&String, &Value)> = map.iter().collect();
            entries.sort_by(|a, b| a.0.cmp(b.0));
            let mut out = String::from("{");
            for (i, (k, v)) in entries.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push('"');
                py_escape_into(k, &mut out);
                out.push('"');
                out.push(':');
                out.push_str(&compact_json(v));
            }
            out.push('}');
            out
        }
    }
}

/// `release_channels.canonical_json`: sorted keys, `(",", ":")` separators,
/// `ensure_ascii`, trailing newline, UTF-8 bytes.
pub fn canonical_json(value: &Value) -> Vec<u8> {
    let mut s = compact_json(value);
    s.push('\n');
    s.into_bytes()
}

/// `hashlib.sha256(...).hexdigest()`.
pub fn sha256_hex(data: &[u8]) -> String {
    let digest = Sha256::digest(data);
    let mut out = String::with_capacity(64);
    for b in digest {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

/// Digest upstream stores as `requestSha256`.
pub fn request_sha256(request: &Value) -> String {
    sha256_hex(&canonical_json(request))
}

/// `bundle_env.decode`: `{}` for empty, else validated JSON object.
pub fn decode_bundle_env(raw: &str) -> Result<BTreeMap<String, Option<String>>, ChannelDisposableError> {
    let text = raw.trim();
    let text = if text.is_empty() { "{}" } else { text };
    let value: Value =
        serde_json::from_str(text).map_err(|_| ChannelDisposableError::msg("Bundle environment must be a JSON object"))?;
    let Value::Object(map) = value else {
        return Err(ChannelDisposableError::msg("Bundle environment must be a JSON object"));
    };
    let mut out = BTreeMap::new();
    for (k, v) in map {
        if !ALLOWED_BUNDLE_ENV.contains(&k.as_str()) {
            return Err(ChannelDisposableError::msg(format!(
                "Bundle environment name is not permitted: {k}"
            )));
        }
        match v {
            Value::Null => {
                out.insert(k, None);
            }
            Value::String(s) => {
                if s.contains('\0') {
                    return Err(ChannelDisposableError::msg(format!(
                        "Bundle environment value for {k} must be a string without NUL or null"
                    )));
                }
                out.insert(k, Some(s));
            }
            _ => {
                return Err(ChannelDisposableError::msg(format!(
                    "Bundle environment value for {k} must be a string without NUL or null"
                )));
            }
        }
    }
    Ok(out)
}

/// `job_groups.parse_jobs`: `None` selects every group.
pub fn parse_jobs(raw: Option<&str>) -> Result<BTreeMap<String, bool>, ChannelDisposableError> {
    let Some(raw) = raw else {
        return Ok(JOB_GROUPS.iter().map(|g| (g.to_string(), true)).collect());
    };
    let names: Vec<String> = raw.split(',').map(|s| s.trim().to_string()).collect();
    if !names.iter().any(|n| !n.is_empty()) {
        return Err(ChannelDisposableError::msg(format!(
            "jobs must name at least one group: {ALL_JOBS}"
        )));
    }
    let mut selected: BTreeMap<String, bool> =
        JOB_GROUPS.iter().map(|g| (g.to_string(), false)).collect();
    for name in names {
        if name.is_empty() {
            return Err(ChannelDisposableError::msg("jobs contains an empty group name"));
        }
        let Some(entry) = selected.get_mut(&name) else {
            return Err(ChannelDisposableError::msg(format!("unknown job group: {name}")));
        };
        if *entry {
            return Err(ChannelDisposableError::msg(format!("duplicate job group: {name}")));
        }
        *entry = true;
    }
    Ok(selected)
}

/// `job_groups.selects_all`: true only when every group is selected.
pub fn selects_all(raw: Option<&str>) -> Result<bool, ChannelDisposableError> {
    Ok(parse_jobs(raw)?.values().all(|v| *v))
}

/// Validated allocation inputs: everything `allocate()` decides before R2.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AllocationPlan {
    /// Validated channel name (disposable or production).
    pub name: String,
    /// True when `DISPOSABLE_CHANNEL` was used.
    pub disposable: bool,
    /// Run lease; empty for the production path.
    pub run: String,
    /// `BRANDING` (`preview` default).
    pub branding: String,
}

/// Pure env gating of `allocate()`: exclusive inputs, branding, protected
/// names, build-request reuse refusal, partial job-group refusal, run lease.
///
/// `commit_build.admit`, `R2Scope.configured`, `ChannelPublisher` create /
/// allocate, and the probe are caller seams (unported `channels`/`r2`
/// crates); their error text for the checks owned here is preserved exactly.
pub fn resolve_allocation(
    env: &BTreeMap<String, String>,
) -> Result<AllocationPlan, ChannelDisposableError> {
    let disposable_name = env.get("DISPOSABLE_CHANNEL").map(String::as_str).unwrap_or("");
    let channel_name = env.get("CHANNEL").map(String::as_str).unwrap_or("");
    if !disposable_name.is_empty() && !channel_name.is_empty() {
        return Err(ChannelDisposableError::msg(
            "Choose disposable_channel or channel, not both",
        ));
    }
    let disposable = !disposable_name.is_empty();
    let branding = env.get("BRANDING").map(String::as_str).unwrap_or("").to_string();
    let branding = if branding.is_empty() { "preview".to_string() } else { branding };
    if disposable && branding != "preview" {
        return Err(ChannelDisposableError::msg(
            "Disposable namespaces have no published stable identity to copy",
        ));
    }
    let name = validate_name(if disposable { disposable_name } else { channel_name })?;
    let mut run = String::new();
    if disposable {
        if PROTECTED_DISPOSABLE_NAMES.contains(&name.as_str()) {
            return Err(ChannelDisposableError::msg(
                "Use a non-protected disposable preview name",
            ));
        }
        if env.get("CHANNEL_BUILD").map(|v| !v.is_empty()).unwrap_or(false)
            || env.get("CHANNEL_REQUEST_SHA256").map(|v| !v.is_empty()).unwrap_or(false)
        {
            return Err(ChannelDisposableError::msg(
                "Allocation cannot reuse a build request or select a storage scope",
            ));
        }
        if !selects_all(env.get("JOBS").map(String::as_str))? {
            return Err(ChannelDisposableError::msg(
                "Disposable allocation cannot select partial job groups",
            ));
        }
        run = require_run(env.get("GITHUB_RUN_ID").map(String::as_str).unwrap_or(""))?;
    }
    Ok(AllocationPlan { name, disposable, run, branding })
}

/// `R2Scope.configured` prefix computation (pure inputs, no process env).
/// Empty `disposable_run` selects production keys (`""`).
pub fn disposable_scope_prefix(
    disposable_run: &str,
    repository_id: &str,
) -> Result<String, ChannelDisposableError> {
    if disposable_run.is_empty() {
        return Ok(String::new());
    }
    require_run(disposable_run)?;
    let id = repository_id.as_bytes();
    if id.is_empty()
        || id.len() > 20
        || id[0] < b'1'
        || id[0] > b'9'
        || !id.iter().all(|b| b.is_ascii_digit())
    {
        return Err(ChannelDisposableError::msg(
            "Disposable R2 requires the GitHub repository ID",
        ));
    }
    Ok(format!("ci-disposable/{repository_id}/{disposable_run}/"))
}

/// `R2Scope` prefix shape check: `""` or `ci-disposable/<id>/<run>/`.
pub fn validate_scope_prefix(prefix: &str) -> Result<(), ChannelDisposableError> {
    if prefix.is_empty() {
        return Ok(());
    }
    let rest = prefix.strip_prefix("ci-disposable/").ok_or_else(|| {
        ChannelDisposableError::msg("Invalid disposable R2 namespace")
    })?;
    let trimmed = rest.strip_suffix('/').ok_or_else(|| {
        ChannelDisposableError::msg("Invalid disposable R2 namespace")
    })?;
    let mut parts = trimmed.split('/');
    let (Some(repo), Some(run), None) = (parts.next(), parts.next(), parts.next()) else {
        return Err(ChannelDisposableError::msg("Invalid disposable R2 namespace"));
    };
    require_run(run).map_err(|_| ChannelDisposableError::msg("Invalid disposable R2 namespace"))?;
    let id = repo.as_bytes();
    if id.is_empty() || id.len() > 20 || id[0] < b'1' || id[0] > b'9' || !id.iter().all(|b| b.is_ascii_digit()) {
        return Err(ChannelDisposableError::msg("Invalid disposable R2 namespace"));
    }
    Ok(())
}

/// `r2_scope.channel_public_base` selection over explicit inputs.
pub fn channel_public_base_for_env(
    configured_url: Option<&str>,
    disposable_prefix: &str,
    explicit: Option<&str>,
) -> Result<String, ChannelDisposableError> {
    validate_scope_prefix(disposable_prefix)?;
    if !disposable_prefix.is_empty() {
        let configured = configured_url.unwrap_or("");
        if configured.is_empty() {
            return Err(ChannelDisposableError::msg(
                "Disposable channels require the configured R2 public root",
            ));
        }
        if (configured.trim_end_matches('/').to_string() + "/").contains("/ci-disposable/") {
            return Err(ChannelDisposableError::msg(
                "Configured R2 public root must not contain a disposable namespace",
            ));
        }
        let expected =
            format!("{}/{}", configured.trim_end_matches('/'), disposable_prefix.trim_end_matches('/'));
        validate_public_base(&expected)?;
        if let Some(want) = explicit {
            if want.trim_end_matches('/') != expected {
                return Err(ChannelDisposableError::msg(
                    "Disposable channel archive authority mismatch",
                ));
            }
        }
        return Ok(expected);
    }
    if let Some(want) = explicit {
        return validate_public_base(want);
    }
    match configured_url {
        Some(url) if !url.is_empty() => validate_public_base(url),
        _ => validate_public_base(DEFAULT_PUBLIC_URL),
    }
}

/// `require_receiver_scope`: receivers need physically disposable storage.
pub fn require_receiver_scope(prefix: &str, public_base: &str) -> Result<(), ChannelDisposableError> {
    validate_scope_prefix(prefix)?;
    if prefix.is_empty() {
        return Err(ChannelDisposableError::msg(
            "Receiver candidates require physically disposable storage",
        ));
    }
    let suffix = format!("/{}", prefix.trim_end_matches('/'));
    if !public_base.ends_with(&suffix) {
        return Err(ChannelDisposableError::msg(
            "Receiver candidates require physically disposable storage",
        ));
    }
    Ok(())
}

/// One receiver reservation (`S` or `T`): stable-release-shaped request whose
/// `buildId` is `sha256(canonical_json(facts))[:32]`.
#[allow(clippy::too_many_arguments)]
pub fn build_receiver_request(
    sequence: u64,
    commit: &str,
    source_version: &str,
    controller: &str,
    repository: &str,
    public_base: &str,
    identity: &Value,
) -> Result<Value, ChannelDisposableError> {
    if sequence < 1 || sequence > 4_294_967_295 {
        return Err(ChannelDisposableError::msg("Invalid sequence"));
    }
    check_request_commit(commit)?;
    check_request_commit(controller)?;
    if !is_valid_source_version(source_version) {
        return Err(ChannelDisposableError::msg("Invalid source version"));
    }
    if !is_valid_repository(repository) {
        return Err(ChannelDisposableError::msg("Invalid repository"));
    }
    let base = validate_public_base(public_base)
        .map_err(|_| ChannelDisposableError::msg("Invalid request archive authority"))?;
    let Value::Object(_) = identity else {
        return Err(ChannelDisposableError::msg("Invalid channel identity"));
    };
    let version = format!("0.0.{sequence}");
    let windows_version = format!("0.0.{sequence}.0");
    let release_tag = format!("v0.0.{sequence}");
    let bundle_env = serde_json::Map::new();
    let mut facts = serde_json::Map::new();
    facts.insert("schema".to_string(), Value::from(1));
    facts.insert("channel".to_string(), Value::from("stable"));
    facts.insert("repository".to_string(), Value::from(repository));
    facts.insert("sequence".to_string(), Value::from(sequence));
    facts.insert("commit".to_string(), Value::from(commit));
    facts.insert("sourceVersion".to_string(), Value::from(source_version));
    facts.insert("controllerCommit".to_string(), Value::from(controller));
    facts.insert("version".to_string(), Value::from(version));
    facts.insert("windowsVersion".to_string(), Value::from(windows_version));
    facts.insert("releaseTag".to_string(), Value::from(release_tag));
    facts.insert("receiverCandidate".to_string(), Value::from(true));
    facts.insert("identity".to_string(), identity.clone());
    facts.insert("bundleEnv".to_string(), Value::Object(bundle_env));
    facts.insert("publicBase".to_string(), Value::from(base));
    let build_id = sha256_hex(&canonical_json(&Value::Object(facts.clone())))[..32].to_string();
    check_build_id(&build_id)?;
    facts.insert("buildId".to_string(), Value::from(build_id));
    Ok(Value::Object(facts))
}

/// Fresh disposable `stable` record reserved before the receiver requests.
pub fn receiver_stable_record(
    repository: &str,
    identity: &Value,
) -> Result<Value, ChannelDisposableError> {
    if !is_valid_repository(repository) {
        return Err(ChannelDisposableError::msg("Invalid repository"));
    }
    let Value::Object(_) = identity else {
        return Err(ChannelDisposableError::msg("Invalid channel identity"));
    };
    let mut record = serde_json::Map::new();
    record.insert("schema".to_string(), Value::from(1));
    record.insert("name".to_string(), Value::from("stable"));
    record.insert("repository".to_string(), Value::from(repository));
    record.insert("policy".to_string(), Value::from("stable-release"));
    record.insert("testOnly".to_string(), Value::from(true));
    record.insert("state".to_string(), Value::from("active"));
    record.insert("revision".to_string(), Value::from(1));
    record.insert("nextSequence".to_string(), Value::from(3));
    record.insert("head".to_string(), Value::Null);
    record.insert("identity".to_string(), identity.clone());
    Ok(Value::Object(record))
}

/// `allocate_receivers` without storage: `stable_exists` mirrors
/// `publisher._read("stable") is not None`; writes are the caller's seam.
#[allow(clippy::too_many_arguments)]
pub fn build_receiver_bundle(
    stable_exists: bool,
    commit: &str,
    source_version: &str,
    controller: &str,
    repository: &str,
    public_base: &str,
    identity: &Value,
) -> Result<(BTreeMap<String, Value>, Value), ChannelDisposableError> {
    if stable_exists {
        return Err(ChannelDisposableError::msg(
            "Receiver allocation requires a fresh disposable stable record",
        ));
    }
    let mut requests = BTreeMap::new();
    for (slot, sequence) in [("S", 1), ("T", 2)] {
        requests.insert(
            slot.to_string(),
            build_receiver_request(
                sequence,
                commit,
                source_version,
                controller,
                repository,
                public_base,
                identity,
            )?,
        );
    }
    let record = receiver_stable_record(repository, identity)?;
    Ok((requests, record))
}

/// `probe` scope gate: real CAS/CDN probes need the disposable namespace.
pub fn check_probe_scope(
    prefix: &str,
    publisher_base_matches_configured: bool,
) -> Result<(), ChannelDisposableError> {
    if prefix.is_empty() || !publisher_base_matches_configured {
        return Err(ChannelDisposableError::msg(
            "CAS/CDN probes require the configured disposable namespace",
        ));
    }
    Ok(())
}

/// `probe` read gate: the `ci-cas-probe` channel must exist.
pub fn check_probe_read(exists: bool) -> Result<(), ChannelDisposableError> {
    if !exists {
        return Err(ChannelDisposableError::msg("Probe channel disappeared"));
    }
    Ok(())
}

/// `probe` stale-writer gate: `true` means R2 wrongly accepted the stale write.
pub fn check_stale_write_accepted(accepted: bool) -> Result<(), ChannelDisposableError> {
    if accepted {
        return Err(ChannelDisposableError::msg(
            "R2 accepted a stale conditional channel write",
        ));
    }
    Ok(())
}

/// `probe` CAS/list gate: monotonic sequences, round-tripped request, listed.
pub fn check_probe_allocation(
    first_sequence: u64,
    second_sequence: u64,
    request_roundtrips: bool,
    listed_contains_name: bool,
) -> Result<(), ChannelDisposableError> {
    if second_sequence <= first_sequence || !request_roundtrips || !listed_contains_name {
        return Err(ChannelDisposableError::msg(
            "Disposable channel CAS/list probe failed",
        ));
    }
    Ok(())
}

/// `probe` public-readback gate: `nextSequence == second + 1`, `head` is none.
pub fn check_probe_readback(
    visible_next_sequence: u64,
    second_sequence: u64,
    head_is_none: bool,
) -> Result<(), ChannelDisposableError> {
    if visible_next_sequence != second_sequence + 1 || !head_is_none {
        return Err(ChannelDisposableError::msg(
            "Disposable channel public readback differs from allocation",
        ));
    }
    Ok(())
}

/// `main()` job outputs in upstream insertion order.
pub fn output_entries(
    request_build_id: &str,
    request_sha256: &str,
    public_base: &str,
    disposable_run: &str,
    storage_prefix: &str,
) -> Result<Vec<(String, String)>, ChannelDisposableError> {
    check_build_id(request_build_id)?;
    check_sha256(request_sha256)?;
    let base = validate_public_base(public_base)?;
    let mut out = vec![
        ("channel_build".to_string(), request_build_id.to_string()),
        ("channel_request_sha256".to_string(), request_sha256.to_string()),
        ("public_base".to_string(), base),
    ];
    if !disposable_run.is_empty() {
        require_run(disposable_run)?;
        validate_scope_prefix(storage_prefix)?;
        out.push(("disposable_run".to_string(), disposable_run.to_string()));
        out.push(("storage_prefix".to_string(), storage_prefix.to_string()));
    }
    Ok(out)
}

/// `GITHUB_OUTPUT` rendering: one `key=value` line per output, in order.
pub fn format_github_output(entries: &[(String, String)]) -> String {
    let mut s = String::new();
    for (k, v) in entries {
        s.push_str(k);
        s.push('=');
        s.push_str(v);
        s.push('\n');
    }
    s
}

/// `main()` step summary, byte-identical to upstream markdown.
pub fn build_summary(
    disposable_run: &str,
    storage_prefix: &str,
    request_channel: &str,
    request_build_id: &str,
) -> String {
    if !disposable_run.is_empty() {
        format!(
            "## Disposable channel allocation\n\nCAS, stale-writer rejection, listing and public readback passed. No native build or production record was published.\n\nStorage prefix: `{storage_prefix}`\n"
        )
    } else {
        format!(
            "## Channel allocation\n\nCreated the channel and allocated this build's immutable request in the production namespace.\n\nChannel: `{request_channel}` · build `{request_build_id}`\n"
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_json_sorts_keys_and_appends_newline() {
        let v: Value = serde_json::from_str(r#"{"b":1,"a":[2,1]}"#).unwrap();
        let bytes = canonical_json(&v);
        assert_eq!(bytes, b"{\"a\":[2,1],\"b\":1}\n".to_vec());
    }
}
