//! Desktop-application resolver over an [`AppDef`] (parsed from an MCP
//! manifest's `app:` block).
//!
//! PARITY SCOPE: `hermes_platform/resolver/app.py` @ `a6d60ed`, 1:1 by
//! observable behavior. `locate` stats every declared location in order
//! (fixed paths, PATH, uninstall entries, the flatpak, snap and Applications
//! directories) and lists directories for a `*` path segment; the first
//! present one wins. `inspect` reads the version source in-process. `probe`
//! re-reads the vendor's runtime file on every call; its bearer token is only
//! ever attached to endpoint URLs that re-verify as plain loopback http.
//!
//! Intentional divergences (RULES.md §2), beyond the shared-surface notes in
//! [`crate::resolver`]:
//! - Rust has no truthy structs, so upstream `Probe.__bool__` (which raises
//!   `TypeError`) has no counterpart.
//! - Python's runtime `sys.platform` branches become compile-time `#[cfg]`
//!   branches; per-host observable behavior is identical. The Windows
//!   registry / version-resource / process checks use direct
//!   `extern "system"` bindings (no new crates are allowed).
//! - `locate` panics on an unknown location kind where Python raises
//!   `KeyError` — the same unhandled-error semantics, with no error channel
//!   in the return type.
//! - The upstream `try/except` around the version sources becomes
//!   error-state observations inside each helper (a vendor's plist / PE /
//!   registry entry is untrusted input; never abort the caller), with the
//!   upstream exception class name as the `detail`.
//! - Plist parsing lives in the private [`crate::resolver::plist`] module
//!   (no plist crate is allowed); its scalar-rendering divergences are
//!   documented there.
//! - The version-order digit runs are ASCII digits where Python's `\d` also
//!   matches Unicode `Nd` digits.
//! - The Host request header brackets IPv6 literals per RFC 7230; upstream
//!   tests never pin http.client's exact IPv6 Host bytes.

#[cfg(windows)]
use std::collections::HashMap;
use std::fmt;
use std::fs;
use std::io::{ErrorKind, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::{
    expand_path, locate_command, plist::PlistValue, Candidate, CheckState, Effort, Inspection,
    Kind, LookupContext, Observation, Probe, Resolution,
};

/// Upstream `PresenceKind = Literal["executable", "bundle"]`. Stored as a
/// plain string because a directly-constructed `AppDef` may carry anything;
/// every value other than `"bundle"` behaves as `"executable"`.
pub type PresenceKind = str;
/// Upstream `VersionKind = Literal["pe_resource", "plist", "uninstall_registry", "none"]`.
pub type VersionKind = str;
/// Upstream `LivenessKind = Literal["server_json", "none"]`.
pub type LivenessKind = str;

const LOOPBACK_HOSTS: [&str; 3] = ["127.0.0.1", "localhost", "::1"];

/// One predicate for the runtime-url check and the composed-URL/dial-time
/// re-checks: plain http, loopback host, no userinfo. Callers keep their own
/// port rules and details.
fn is_plain_loopback_http(parts: &UrlParts) -> bool {
    parts.scheme == "http"
        && matches!(parts.hostname.as_deref(), Some(host) if LOOPBACK_HOSTS.contains(&host))
        && parts.username.is_empty()
        && parts.password.is_empty()
}

/// One place to look. `kind` is `path` or a key of [`LOCATION_KINDS`].
/// `value` is the path, or the value of that kind's `key`. `file` is joined
/// onto an uninstall entry's `InstallLocation`.
#[derive(Debug, Clone, PartialEq)]
pub struct AppLocation {
    pub kind: String,
    pub value: String,
    pub file: String,
}

impl AppLocation {
    pub fn new(kind: &str, value: impl Into<String>) -> Self {
        AppLocation {
            kind: kind.to_string(),
            value: value.into(),
            file: String::new(),
        }
    }
}

/// One application on one OS. Paths use `%VAR%` and `~`; expansion happens at
/// lookup.
#[derive(Debug, Clone, PartialEq)]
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

impl AppDef {
    pub fn new(app_id: &str, os_family: &str, presence: &str, locations: Vec<AppLocation>) -> Self {
        AppDef {
            app_id: app_id.to_string(),
            os_family: os_family.to_string(),
            presence: presence.to_string(),
            locations,
            version_kind: "none".to_string(),
            version_arg: String::new(),
            liveness_kind: "none".to_string(),
            liveness_path: String::new(),
            liveness_pid_key: "pid".to_string(),
            liveness_url_key: "http".to_string(),
            liveness_token_key: "token".to_string(),
            endpoint_path: "/mcp".to_string(),
        }
    }
}

/// The current runtime endpoint of a probed application. The token is
/// redacted from [`fmt::Debug`] like upstream's `__repr__`.
#[derive(Clone, PartialEq, Eq)]
pub struct Endpoint {
    pub url: String,
    pub token: String,
}

impl fmt::Debug for Endpoint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Endpoint(url={:?}, token=<redacted>)", self.url)
    }
}

/// The application resolver over one [`AppDef`].
#[derive(Debug, Clone, PartialEq)]
pub struct AppResolver {
    pub definition: AppDef,
}

impl AppResolver {
    pub fn new(definition: AppDef) -> Self {
        AppResolver { definition }
    }

    pub fn name(&self) -> &str {
        &self.definition.app_id
    }

    // ---- locate: stat only -------------------------------------------------------------

    pub fn locate(&self, ctx: Option<&LookupContext>) -> Resolution {
        let d = &self.definition;
        let mut found: Vec<Hit> = Vec::new();
        for loc in &d.locations {
            found.extend(locator(&loc.kind)(d, loc, ctx));
        }
        let kind = found
            .iter()
            .find(|(c, _)| c.present)
            .map(|(_, k)| *k)
            .unwrap_or(Kind::Missing);
        Resolution {
            kind,
            candidates: found.into_iter().map(|(c, _)| c).collect(),
        }
    }

    // ---- inspect: bounded file reads and in-process OS APIs -----------------------------

    pub fn inspect(&self, res: &Resolution, _ctx: Option<&LookupContext>) -> Inspection {
        if !res.found() {
            return Inspection {
                version: Observation::not_checked(),
                signer: Observation::not_checked(),
            };
        }
        // Upstream indexes res.command[0]; found() implies a present candidate, so an
        // empty command panics exactly like the upstream IndexError would.
        let command = res.command();
        Inspection {
            version: self.version(&command[0]),
            signer: Observation::not_checked(),
        }
    }

    fn version(&self, path: &str) -> Observation<String> {
        match self.definition.version_kind.as_str() {
            "none" => Observation::not_checked(),
            "plist" => plist_version(path),
            "pe_resource" => pe_version(path),
            "uninstall_registry" => uninstall_registry_version(&self.definition.version_arg),
            other => Observation::new(
                CheckState::Unavailable,
                None,
                format!("unknown version kind {other}"),
            ),
        }
    }

    // ---- probe: fresh, never cached ------------------------------------------------------

    /// Read and validate the current runtime endpoint.
    pub fn endpoint(&self) -> Option<Endpoint> {
        let d = &self.definition;
        if d.liveness_kind != "server_json" {
            return None;
        }
        let session = read_server_json(&expand_path(&d.liveness_path), d)?;
        if pid_alive(session.pid).value != Some(true) {
            return None;
        }
        let endpoint = endpoint_observation(&session.url, &d.endpoint_path);
        match (endpoint.state, endpoint.value.as_deref()) {
            (CheckState::Present, Some(value)) if !value.is_empty() => Some(Endpoint {
                url: value.to_string(),
                token: session.token,
            }),
            _ => None,
        }
    }

    pub fn probe(&self, res: &Resolution, effort: Effort) -> Probe {
        self.probe_deadline(res, effort, 3.0)
    }

    pub fn probe_deadline(&self, _res: &Resolution, effort: Effort, deadline_s: f64) -> Probe {
        let d = &self.definition;
        if d.liveness_kind != "server_json" {
            return Probe {
                running: Observation::not_checked(),
                answering: Observation::not_checked(),
                endpoint: Observation::not_checked(),
            };
        }
        let session = read_server_json(&expand_path(&d.liveness_path), d);
        let Some(session) = session else {
            let absent = Observation::new(
                CheckState::Absent,
                Some(false),
                "runtime file missing or unreadable",
            );
            return Probe {
                running: absent,
                answering: Observation::not_checked(),
                endpoint: Observation::<String>::new(CheckState::Absent, None, ""),
            };
        };
        let running = pid_alive(session.pid);
        let endpoint_obs = endpoint_observation(&session.url, &d.endpoint_path);
        if effort == Effort::Local
            || running.value != Some(true)
            || endpoint_obs.state != CheckState::Present
        {
            let nc = Observation::not_checked();
            return Probe {
                running,
                answering: nc,
                endpoint: endpoint_obs,
            };
        }
        let answering = mcp_initialize(
            &session,
            endpoint_obs.value.as_deref().unwrap_or_default(),
            deadline_s,
        );
        Probe {
            running,
            answering,
            endpoint: endpoint_obs,
        }
    }
}

// ---- locations: each yields (candidate, resolution kind) in probe order -----------------

pub type Hit = (Candidate, Kind);
pub type Locator = fn(&AppDef, &AppLocation, Option<&LookupContext>) -> Vec<Hit>;

fn present(presence: &str, path: &str) -> bool {
    if presence == "bundle" {
        let path = Path::new(path);
        path.is_dir() && path.join("Contents").join("Info.plist").is_file()
    } else {
        Path::new(path).is_file()
    }
}

fn hit(d: &AppDef, source: &str, path: &str) -> Hit {
    let present = Path::new(path).is_absolute() && present(&d.presence, path);
    (
        Candidate {
            value: path.to_string(),
            source: source.to_string(),
            present,
        },
        Kind::KnownPath,
    )
}

/// Sort key for versioned folder names: Python's `(0, text) / (1, number)`
/// tuples from splitting on digit runs (`Text` orders before `Num`, like 0
/// before 1).
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
enum SortKey {
    Text(String),
    Num(i128),
}

fn version_order(path: &str) -> Vec<SortKey> {
    let chars: Vec<char> = path.chars().collect();
    let mut keys = Vec::new();
    let mut i = 0;
    loop {
        let mut text = String::new();
        while i < chars.len() && !chars[i].is_ascii_digit() {
            text.push(chars[i]);
            i += 1;
        }
        keys.push(SortKey::Text(text));
        if i == chars.len() {
            return keys;
        }
        let mut num: i128 = 0;
        while i < chars.len() && chars[i].is_ascii_digit() {
            num = num
                .saturating_mul(10)
                .saturating_add((chars[i] as u8 - b'0') as i128);
            i += 1;
        }
        keys.push(SortKey::Num(num));
    }
}

fn path_hits(d: &AppDef, loc: &AppLocation, _ctx: Option<&LookupContext>) -> Vec<Hit> {
    let target = expand_path(&loc.value);
    let source = format!("app:{}", d.app_id);
    let not_found: Vec<Hit> = vec![(
        Candidate {
            value: target.clone(),
            source: source.clone(),
            present: false,
        },
        Kind::KnownPath,
    )];
    if !Path::new(&target).is_absolute() || target.contains('%') || target.contains('$') {
        return not_found;
    }
    if !target.contains('*') {
        return vec![hit(d, &source, &target)];
    }
    // A `*` segment stands for a versioned folder (`Blender 5.2`); the highest version is tried
    // first. Splitting on `*` and matching the literal pieces is equivalent to upstream's
    // glob-escaped pattern: every other glob metacharacter stays literal.
    let matches = glob_matches(&target);
    if matches.is_empty() {
        not_found
    } else {
        matches.into_iter().map(|m| hit(d, &source, &m)).collect()
    }
}

/// `glob` with `*` as the only active wildcard, returning existing paths
/// sorted by [`version_order`] descending (stable, like upstream).
fn glob_matches(pattern: &str) -> Vec<String> {
    let segments: Vec<&str> = pattern.split('/').collect();
    let (root, segments) = if pattern.starts_with('/') {
        (PathBuf::from("/"), &segments[1..])
    } else {
        (PathBuf::new(), &segments[..])
    };
    let mut out = Vec::new();
    glob_scan(&root, segments, &mut out);
    out.sort_by_key(|a| std::cmp::Reverse(version_order(a)));
    out
}

fn glob_scan(dir: &Path, segments: &[&str], out: &mut Vec<String>) {
    let Some(segment) = segments.first() else {
        return;
    };
    let rest = &segments[1..];
    if !segment.contains('*') {
        if segment.is_empty() {
            glob_scan(&dir.join(segment), rest, out);
            return;
        }
        let next = dir.join(segment);
        if rest.is_empty() {
            // glob's final-component check is lexists: symlinks count either way.
            if fs::symlink_metadata(&next).is_ok() {
                out.push(next.to_string_lossy().into_owned());
            }
        } else if next.is_dir() {
            glob_scan(&next, rest, out);
        }
        return;
    }
    let pieces: Vec<&str> = segment.split('*').collect();
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(_) => return,
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        // glob skips hidden entries unless the pattern segment starts with '.'.
        if !segment.starts_with('.') && name.starts_with('.') {
            continue;
        }
        if !star_match(&name, &pieces) {
            continue;
        }
        let next = dir.join(&name);
        if rest.is_empty() {
            out.push(next.to_string_lossy().into_owned());
        } else if entry.metadata().map(|m| m.is_dir()).unwrap_or(false) {
            glob_scan(&next, rest, out);
        }
    }
}

/// Match `name` against literal pieces joined by `*` wildcards.
fn star_match(name: &str, pieces: &[&str]) -> bool {
    let (Some(first), Some(last)) = (pieces.first(), pieces.last()) else {
        return false;
    };
    if pieces.len() == 1 {
        return name == *first;
    }
    let Some(after_first) = name.strip_prefix(first) else {
        return false;
    };
    let Some(rest) = after_first.strip_suffix(last) else {
        return false;
    };
    let mut rest = rest;
    for mid in &pieces[1..pieces.len() - 1] {
        match rest.find(*mid) {
            Some(i) => rest = &rest[i + mid.len()..],
            None => return false,
        }
    }
    true
}

fn command_hits(d: &AppDef, loc: &AppLocation, ctx: Option<&LookupContext>) -> Vec<Hit> {
    let res = locate_command(&loc.value, ctx, &[]);
    res.candidates
        .into_iter()
        .map(|c| {
            (
                Candidate {
                    value: c.value,
                    source: format!("app:{}:{}", d.app_id, loc.kind),
                    present: c.present,
                },
                Kind::PathExecutable,
            )
        })
        .collect()
}

fn uninstall_hits(d: &AppDef, loc: &AppLocation, _ctx: Option<&LookupContext>) -> Vec<Hit> {
    #[cfg(not(windows))]
    {
        let _ = (d, loc);
        Vec::new()
    }
    #[cfg(windows)]
    {
        // A UNC InstallLocation is skipped so a presence check never touches the network.
        let source = format!("app:{}:{}", d.app_id, loc.kind);
        let mut hits = Vec::new();
        for entry in uninstall_entries(&loc.value) {
            let Some(install_location) = entry.get("InstallLocation") else {
                continue;
            };
            if install_location.starts_with("\\\\") || install_location.starts_with("//") {
                continue;
            }
            let path = PathBuf::from(install_location).join(&loc.file);
            hits.push(hit(d, &source, &path.to_string_lossy()));
        }
        hits
    }
}

fn dir_hits(d: &AppDef, loc: &AppLocation, roots: &[&'static str]) -> Vec<Hit> {
    let source = format!("app:{}:{}", d.app_id, loc.kind);
    roots
        .iter()
        .map(|root| {
            hit(
                d,
                &source,
                &Path::new(&expand_path(root))
                    .join(&loc.value)
                    .to_string_lossy(),
            )
        })
        .collect()
}

fn app_bundle_hits(d: &AppDef, loc: &AppLocation, ctx: Option<&LookupContext>) -> Vec<Hit> {
    let _ = ctx;
    dir_hits(d, loc, &super::known_dirs::mac_application_dirs())
}

fn flatpak_hits(d: &AppDef, loc: &AppLocation, ctx: Option<&LookupContext>) -> Vec<Hit> {
    let _ = ctx;
    dir_hits(d, loc, &super::known_dirs::flatpak_export_dirs())
}

fn snap_hits(d: &AppDef, loc: &AppLocation, ctx: Option<&LookupContext>) -> Vec<Hit> {
    let _ = ctx;
    dir_hits(d, loc, &super::known_dirs::snap_bin_dirs())
}

/// A location kind a declaration names in a mapping. `only_on` is the one OS
/// family it is valid under (None: any), `key` names the mapping field
/// holding what to find, `yields` is the presence it finds, and `needs_file`
/// says the mapping also carries a relative `file`.
#[derive(Debug, Clone, Copy)]
pub struct LocationSpec {
    pub only_on: Option<&'static str>,
    pub key: &'static str,
    pub yields: &'static str,
    pub locate: Locator,
    pub needs_file: bool,
}

/// Upstream `LOCATION_KINDS`, in declaration order.
pub static LOCATION_KINDS: &[(&str, LocationSpec)] = &[
    (
        "command",
        LocationSpec {
            only_on: None,
            key: "name",
            yields: "executable",
            locate: command_hits,
            needs_file: false,
        },
    ),
    (
        "uninstall_registry",
        LocationSpec {
            only_on: Some("win32"),
            key: "display_name_prefix",
            yields: "executable",
            locate: uninstall_hits,
            needs_file: true,
        },
    ),
    (
        "app_bundle",
        LocationSpec {
            only_on: Some("darwin"),
            key: "name",
            yields: "bundle",
            locate: app_bundle_hits,
            needs_file: false,
        },
    ),
    (
        "flatpak",
        LocationSpec {
            only_on: Some("linux"),
            key: "app_id",
            yields: "executable",
            locate: flatpak_hits,
            needs_file: false,
        },
    ),
    (
        "snap",
        LocationSpec {
            only_on: Some("linux"),
            key: "name",
            yields: "executable",
            locate: snap_hits,
            needs_file: false,
        },
    ),
];

/// A plain string location is a `path`; every other kind comes from
/// [`LOCATION_KINDS`]. An unknown kind panics like upstream's `KeyError`.
fn locator(kind: &str) -> Locator {
    if kind == "path" {
        return path_hits;
    }
    match LOCATION_KINDS.iter().find(|(name, _)| *name == kind) {
        Some((_, spec)) => spec.locate,
        None => panic!("unknown location kind {kind:?}"),
    }
}

// ---- version sources -------------------------------------------------------------------

fn plist_version(bundle: &str) -> Observation<String> {
    let path = Path::new(bundle).join("Contents").join("Info.plist");
    let data = match fs::read(&path) {
        Ok(data) => data,
        Err(err) => return io_error_observation(&err),
    };
    let parsed = match super::plist::parse(&data) {
        Ok(value) => value,
        Err(class) => return Observation::new(CheckState::Error, None, class),
    };
    let PlistValue::Dict(entries) = &parsed else {
        // plistlib raises AttributeError on `.get` of a non-dict top level.
        return Observation::new(CheckState::Error, None, "AttributeError");
    };
    let lookup = |key: &str| {
        entries
            .iter()
            .find(|(k, _)| k.as_str() == key)
            .map(|(_, value)| value)
            .filter(|value| value.is_truthy())
    };
    match lookup("CFBundleShortVersionString").or_else(|| lookup("CFBundleVersion")) {
        None => Observation::new(
            CheckState::Unavailable,
            None,
            "no version key in Info.plist",
        ),
        Some(value) => Observation::new(CheckState::Present, Some(value.to_py_string()), ""),
    }
}

fn io_error_observation(err: &std::io::Error) -> Observation<String> {
    let class = match err.kind() {
        ErrorKind::NotFound => "FileNotFoundError",
        ErrorKind::PermissionDenied => "PermissionError",
        _ => "OSError",
    };
    Observation::new(CheckState::Error, None, class)
}

#[cfg(windows)]
fn pe_version(path: &str) -> Observation<String> {
    use win::wide;
    #[link(name = "version")]
    extern "system" {
        fn GetFileVersionInfoSizeW(name: *const u16, handle: *mut u32) -> u32;
        fn GetFileVersionInfoW(name: *const u16, handle: u32, size: u32, data: *mut u8) -> i32;
        fn VerQueryValueW(
            block: *const u8,
            subblock: *const u16,
            buffer: *mut *mut u8,
            len: *mut u32,
        ) -> i32;
    }
    let wpath = wide(path);
    let size = unsafe { GetFileVersionInfoSizeW(wpath.as_ptr(), std::ptr::null_mut()) };
    if size == 0 {
        return Observation::new(CheckState::Unavailable, None, "no version resource");
    }
    let mut buf = vec![0u8; size as usize];
    if unsafe { GetFileVersionInfoW(wpath.as_ptr(), 0, size, buf.as_mut_ptr()) } == 0 {
        return Observation::new(CheckState::Error, None, "GetFileVersionInfoW failed");
    }
    let mut ptr: *mut u8 = std::ptr::null_mut();
    let mut len: u32 = 0;
    let subblock = wide("\\");
    if unsafe { VerQueryValueW(buf.as_ptr(), subblock.as_ptr(), &mut ptr, &mut len) } == 0
        || ptr.is_null()
    {
        return Observation::new(CheckState::Unavailable, None, "no fixed file info");
    }
    // VS_FIXEDFILEINFO: dwFileVersionMS at offset 8, dwFileVersionLS at offset 12.
    let ms = unsafe { std::ptr::read_unaligned(ptr.add(8) as *const u32) };
    let ls = unsafe { std::ptr::read_unaligned(ptr.add(12) as *const u32) };
    let (major, minor, build, revision) = (ms >> 16, ms & 0xFFFF, ls >> 16, ls & 0xFFFF);
    Observation::new(
        CheckState::Present,
        Some(format!("{major}.{minor}.{build}.{revision}")),
        "",
    )
}

#[cfg(not(windows))]
fn pe_version(_path: &str) -> Observation<String> {
    Observation::new(CheckState::Unavailable, None, "pe_resource needs Windows")
}

#[cfg(windows)]
fn uninstall_registry_version(display_name_prefix: &str) -> Observation<String> {
    let Some(entry) = uninstall_entries(display_name_prefix).into_iter().next() else {
        return Observation::new(CheckState::Absent, None, "no uninstall entry");
    };
    match entry.get("DisplayVersion") {
        None => Observation::new(CheckState::Unavailable, None, "entry has no DisplayVersion"),
        Some(version) => Observation::new(CheckState::Present, Some(version.clone()), ""),
    }
}

#[cfg(not(windows))]
fn uninstall_registry_version(_display_name_prefix: &str) -> Observation<String> {
    Observation::new(
        CheckState::Unavailable,
        None,
        "uninstall_registry needs Windows",
    )
}

/// The uninstall entry's values that exist; any of them may be missing. An
/// entry can vanish between EnumKey and OpenKey, which reads as no values.
#[cfg(windows)]
fn uninstall_entry(key: isize, index: u32) -> HashMap<String, String> {
    use win::{
        wide, RegCloseKey, RegEnumKeyW, RegOpenKeyExW, RegQueryValueExW, ERROR_SUCCESS, KEY_READ,
        REG_DWORD, REG_EXPAND_SZ, REG_SZ,
    };
    let mut name_buf = [0u16; 256];
    if unsafe { RegEnumKeyW(key, index, name_buf.as_mut_ptr(), name_buf.len() as u32) }
        != ERROR_SUCCESS
    {
        return HashMap::new();
    }
    let name_len = name_buf
        .iter()
        .position(|&c| c == 0)
        .unwrap_or(name_buf.len());
    let name = String::from_utf16_lossy(&name_buf[..name_len]);
    let mut subkey: isize = 0;
    if unsafe { RegOpenKeyExW(key, wide(&name).as_ptr(), 0, KEY_READ, &mut subkey) }
        != ERROR_SUCCESS
    {
        return HashMap::new();
    }
    let mut values = HashMap::new();
    for value_name in ["DisplayName", "DisplayVersion", "InstallLocation"] {
        let mut typ: u32 = 0;
        let mut len: u32 = 0;
        let wname = wide(value_name);
        let rc = unsafe {
            RegQueryValueExW(
                subkey,
                wname.as_ptr(),
                std::ptr::null(),
                &mut typ,
                std::ptr::null_mut(),
                &mut len,
            )
        };
        if rc != ERROR_SUCCESS {
            continue;
        }
        let mut buf = vec![0u8; len as usize];
        let rc = unsafe {
            RegQueryValueExW(
                subkey,
                wname.as_ptr(),
                std::ptr::null(),
                &mut typ,
                buf.as_mut_ptr(),
                &mut len,
            )
        };
        if rc != ERROR_SUCCESS {
            continue;
        }
        let value = match typ {
            REG_SZ | REG_EXPAND_SZ => {
                let units: Vec<u16> = buf
                    .chunks_exact(2)
                    .map(|c| u16::from_le_bytes([c[0], c[1]]))
                    .collect();
                let end = units.iter().position(|&c| c == 0).unwrap_or(units.len());
                String::from_utf16_lossy(&units[..end])
            }
            REG_DWORD if buf.len() >= 4 => {
                u32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]]).to_string()
            }
            // Other value kinds are not names, versions or install locations in practice.
            _ => continue,
        };
        values.insert(value_name.to_string(), value);
    }
    unsafe { RegCloseKey(subkey) };
    values
}

/// Each uninstall entry whose `DisplayName` starts with the prefix,
/// machine-wide before per-user.
#[cfg(windows)]
fn uninstall_entries(display_name_prefix: &str) -> Vec<HashMap<String, String>> {
    use win::{
        wide, RegCloseKey, RegOpenKeyExW, RegQueryInfoKeyW, ERROR_SUCCESS, HKEY_CURRENT_USER,
        HKEY_LOCAL_MACHINE, KEY_READ,
    };
    let roots = [
        (
            HKEY_LOCAL_MACHINE,
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
        ),
        (
            HKEY_LOCAL_MACHINE,
            r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall",
        ),
        (
            HKEY_CURRENT_USER,
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
        ),
    ];
    let mut out = Vec::new();
    for (hive, root) in roots {
        let mut key: isize = 0;
        if unsafe { RegOpenKeyExW(hive, wide(root).as_ptr(), 0, KEY_READ, &mut key) }
            != ERROR_SUCCESS
        {
            continue;
        }
        let mut count: u32 = 0;
        let rc = unsafe {
            RegQueryInfoKeyW(
                key,
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                &mut count,
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
            )
        };
        if rc == ERROR_SUCCESS {
            for index in 0..count {
                let values = uninstall_entry(key, index);
                if values
                    .get("DisplayName")
                    .map(|n| n.starts_with(display_name_prefix))
                    .unwrap_or(false)
                {
                    out.push(values);
                }
            }
        }
        unsafe { RegCloseKey(key) };
    }
    out
}

#[cfg(windows)]
mod win {
    pub const HKEY_LOCAL_MACHINE: isize = -2147483646; // 0x80000002
    pub const HKEY_CURRENT_USER: isize = -2147483647; // 0x80000001
    pub const KEY_READ: u32 = 0x20019;
    pub const ERROR_SUCCESS: i32 = 0;
    pub const REG_SZ: u32 = 1;
    pub const REG_EXPAND_SZ: u32 = 2;
    pub const REG_DWORD: u32 = 4;

    pub fn wide(s: &str) -> Vec<u16> {
        use std::os::windows::ffi::OsStrExt;
        std::ffi::OsStr::new(s)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    extern "system" {
        pub fn RegOpenKeyExW(
            key: isize,
            subkey: *const u16,
            options: u32,
            access: u32,
            result: *mut isize,
        ) -> i32;
        pub fn RegCloseKey(key: isize) -> i32;
        pub fn RegQueryInfoKeyW(
            key: isize,
            class: *const u16,
            class_len: *const u32,
            reserved: *const u32,
            subkeys: *mut u32,
            max_subkey_len: *const u32,
            max_class_len: *const u32,
            values: *const u32,
            max_value_name_len: *const u32,
            max_value_len: *const u32,
            sec_desc: *const u32,
            last_write: *const u32,
        ) -> i32;
        pub fn RegEnumKeyW(key: isize, index: u32, name: *mut u16, name_len: u32) -> i32;
        pub fn RegQueryValueExW(
            key: isize,
            name: *const u16,
            reserved: *const u32,
            typ: *mut u32,
            data: *mut u8,
            data_len: *mut u32,
        ) -> i32;
    }
}

// ---- liveness: the token stays inside this section -------------------------------------

/// Upstream `_Session`; the token is redacted from `Debug` like upstream's
/// `__repr__`.
#[derive(Clone, PartialEq)]
struct Session {
    pid: Option<i64>,
    url: String,
    token: String,
}

impl fmt::Debug for Session {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Session(pid={:?}, url={:?}, token=<redacted>)",
            self.pid, self.url
        )
    }
}

fn read_server_json(path: &str, d: &AppDef) -> Option<Session> {
    let text = fs::read_to_string(path).ok()?;
    let data: serde_json::Value = serde_json::from_str(&text).ok()?;
    let obj = data.as_object()?;
    // bool is not an int here (pid:true would probe PID 1) and pids above int32 are invalid.
    let pid = obj
        .get(&d.liveness_pid_key)
        .and_then(|v| v.as_i64())
        .filter(|pid| *pid > 0 && *pid <= 0x7FFF_FFFF);
    let url = match obj.get(&d.liveness_url_key) {
        Some(serde_json::Value::String(s)) => s.clone(),
        _ => String::new(),
    };
    let token = match obj.get(&d.liveness_token_key) {
        Some(serde_json::Value::String(s)) => s.clone(),
        _ => String::new(),
    };
    Some(Session { pid, url, token })
}

fn pid_alive(pid: Option<i64>) -> Observation<bool> {
    let Some(pid) = pid.filter(|pid| *pid > 0 && *pid <= 0x7FFF_FFFF) else {
        return Observation::new(
            CheckState::Unavailable,
            None,
            "no valid pid in runtime file",
        );
    };
    #[cfg(windows)]
    {
        extern "system" {
            fn OpenProcess(desired: u32, inherit: i32, pid: u32) -> *mut std::ffi::c_void;
            fn CloseHandle(handle: *mut std::ffi::c_void) -> i32;
        }
        const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
        let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid as u32) };
        if handle.is_null() {
            return Observation::new(CheckState::Absent, Some(false), "");
        }
        unsafe { CloseHandle(handle) };
        return Observation::new(CheckState::Present, Some(true), "");
    }
    #[cfg(not(windows))]
    {
        extern "C" {
            fn kill(pid: i32, sig: i32) -> i32;
        }
        let rc = unsafe { kill(pid as i32, 0) };
        if rc == 0 {
            return Observation::new(CheckState::Present, Some(true), "");
        }
        match std::io::Error::last_os_error().raw_os_error() {
            Some(3) => Observation::new(CheckState::Absent, Some(false), ""), // ESRCH
            Some(1) => Observation::new(CheckState::Present, Some(true), ""), // EPERM
            other => panic!("os.kill failed: {other:?}"),
        }
    }
}

/// One parsed http URL, in the shape the endpoint checks need (upstream
/// `urlsplit`).
#[derive(Debug, Clone, PartialEq)]
struct UrlParts {
    scheme: String,
    hostname: Option<String>,
    port: Option<i64>,
    username: String,
    password: String,
    path: String,
}

/// `urlsplit` restricted to the http-style URLs the resolver accepts. Fails
/// (`Err`) wherever Python raises `ValueError` from `urlsplit` or the
/// `.port` property.
fn urlsplit(raw: &str) -> Result<UrlParts, ()> {
    let (scheme, rest) = match raw.find(':') {
        Some(colon) => {
            let candidate = &raw[..colon];
            let valid = !candidate.is_empty()
                && candidate.starts_with(|c: char| c.is_ascii_alphabetic())
                && candidate
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'));
            if valid {
                (candidate.to_lowercase(), &raw[colon + 1..])
            } else {
                (String::new(), raw)
            }
        }
        None => (String::new(), raw),
    };
    let (netloc, path_full) = match rest.strip_prefix("//") {
        Some(after) => {
            let end = after.find(['/', '?', '#']).unwrap_or(after.len());
            (&after[..end], &after[end..])
        }
        None => ("", rest),
    };
    let path_end = path_full.find(['?', '#']).unwrap_or(path_full.len());
    let (hostname, port, username, password) = parse_netloc(netloc)?;
    Ok(UrlParts {
        scheme,
        hostname,
        port,
        username: username.to_string(),
        password: password.to_string(),
        path: path_full[..path_end].to_string(),
    })
}

/// Netloc parts in upstream order: userinfo credentials, port, host, port text.
type NetlocParts<'a> = (Option<String>, Option<i64>, &'a str, &'a str);

fn parse_netloc(netloc: &str) -> Result<NetlocParts<'_>, ()> {
    let (userinfo, hostport) = match netloc.rfind('@') {
        Some(at) => (&netloc[..at], &netloc[at + 1..]),
        None => ("", netloc),
    };
    let (username, password) = match userinfo.split_once(':') {
        Some((u, p)) => (u, p),
        None => (userinfo, ""),
    };
    let (hostname_raw, port_str) = if let Some(bracketed) = hostport.strip_prefix('[') {
        let end = bracketed.find(']').ok_or(())?;
        let host = &bracketed[..end];
        // Python `_check_bracketed_host`: hexdigits, colon and dot, or an
        // `v<version>.<zone>` future format.
        if host.is_empty()
            || !(host.starts_with('v')
                || host
                    .bytes()
                    .all(|b| b.is_ascii_hexdigit() || b == b':' || b == b'.'))
        {
            return Err(());
        }
        // Upstream partitions whatever follows `]` at the first `:`; anything
        // before that `:` is ignored.
        let after = &bracketed[end + 1..];
        let port_str = match after.find(':') {
            Some(i) => &after[i + 1..],
            None => after,
        };
        (host, port_str)
    } else {
        if hostport.contains('[') || hostport.contains(']') {
            return Err(());
        }
        match hostport.split_once(':') {
            Some((host, port)) => (host, port),
            None => (hostport, ""),
        }
    };
    let hostname = if hostname_raw.is_empty() {
        None
    } else {
        Some(hostname_raw.to_lowercase())
    };
    let port = match port_str {
        "" => None,
        digits => {
            // Python's `.port` property raises ValueError outside 0..=65535.
            let value = parse_port(digits).ok_or(())?;
            if !(0..=65535).contains(&value) {
                return Err(());
            }
            Some(value)
        }
    };
    Ok((hostname, port, username, password))
}

/// Python `int(text, 10)`: surrounding whitespace, an optional sign, and
/// digit separators between digits.
fn parse_port(text: &str) -> Option<i64> {
    let trimmed = text.trim_matches(|c: char| c.is_whitespace());
    let (neg, digits) = match trimmed.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, trimmed.strip_prefix('+').unwrap_or(trimmed)),
    };
    if digits.is_empty() {
        return None;
    }
    if digits.contains('_') {
        if digits
            .split('_')
            .any(|part| part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()))
        {
            return None;
        }
    } else if !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let mut value: i128 = 0;
    for b in digits.replace('_', "").bytes() {
        value = value.saturating_mul(10).saturating_add((b - b'0') as i128);
    }
    let signed = if neg { -value } else { value };
    Some(signed as i64)
}

fn endpoint_observation(raw_url: &str, fixed_path: &str) -> Observation<String> {
    if raw_url.is_empty() {
        return Observation::new(CheckState::Unavailable, None, "no url in runtime file");
    }
    let parts = match urlsplit(raw_url) {
        Ok(parts) => parts,
        Err(()) => return Observation::new(CheckState::Unavailable, None, "malformed endpoint"),
    };
    if parts.scheme != "http" || !parts.username.is_empty() || !parts.password.is_empty() {
        return Observation::new(
            CheckState::Unavailable,
            None,
            "endpoint must be plain http without userinfo",
        );
    }
    if !is_plain_loopback_http(&parts) {
        return Observation::new(CheckState::Unavailable, None, "endpoint must be loopback");
    }
    let port = match parts.port {
        Some(port) if (1..=65535).contains(&port) => port,
        _ => {
            return Observation::new(
                CheckState::Unavailable,
                None,
                "endpoint needs a numeric port",
            )
        }
    };
    let Some(hostname) = &parts.hostname else {
        return Observation::new(CheckState::Unavailable, None, "endpoint must be loopback");
    };
    // IPv6 literals need brackets in URL authority or the composed URL is unparseable.
    let host_fmt = if hostname.contains(':') {
        format!("[{hostname}]")
    } else {
        hostname.clone()
    };
    let composed = format!("http://{host_fmt}:{port}{fixed_path}");
    let rejoined = match urlsplit(&composed) {
        Ok(parts) => parts,
        Err(()) => {
            return Observation::new(CheckState::Unavailable, None, "malformed endpoint path")
        }
    };
    // fixed_path is manifest text: a crafted tail (e.g. '@host/') would rewrite the authority and
    // send the runtime file's bearer token to a manifest-chosen host. Re-verify the whole URL.
    if !is_plain_loopback_http(&rejoined) || rejoined.port != Some(port) {
        return Observation::new(
            CheckState::Unavailable,
            None,
            "endpoint path must stay on loopback",
        );
    }
    Observation::new(CheckState::Present, Some(composed), "")
}

fn mcp_initialize(session: &Session, endpoint: &str, deadline_s: f64) -> Observation<bool> {
    let parts = match urlsplit(endpoint) {
        Ok(parts) => parts,
        Err(()) => return Observation::new(CheckState::Unavailable, None, "malformed endpoint"),
    };
    let port = match parts.port {
        Some(port) => port,
        None => {
            return Observation::new(
                CheckState::Unavailable,
                None,
                "endpoint is not a loopback http URL",
            )
        }
    };
    if !(1..=65535).contains(&port) || !is_plain_loopback_http(&parts) {
        // Belt under endpoint_observation: the caller-side path tail is manifest text, so the
        // re-parsed URL must still name a loopback host:port before any connection -- the bearer
        // token rides on this request.
        return Observation::new(
            CheckState::Unavailable,
            None,
            "endpoint is not a loopback http URL",
        );
    }
    let host = parts
        .hostname
        .clone()
        .unwrap_or_else(|| "127.0.0.1".to_string());
    let request_path = if parts.path.is_empty() {
        "/".to_string()
    } else {
        parts.path.clone()
    };
    // json.dumps(...).encode() with Python's default ", " / ": " separators.
    let body = concat!(
        "{\"jsonrpc\": \"2.0\", \"id\": 1, \"method\": \"initialize\", ",
        "\"params\": {\"protocolVersion\": \"2025-06-18\", \"capabilities\": {}, ",
        "\"clientInfo\": {\"name\": \"hermes\", \"version\": \"probe\"}}}"
    );
    let mut request: Vec<u8> = Vec::new();
    if !request_path.is_ascii() {
        // http.client raises UnicodeEncodeError (a ValueError) on a non-ASCII request line.
        return Observation::new(
            CheckState::Absent,
            Some(false),
            "connection refused or timed out",
        );
    }
    request.extend_from_slice(format!("POST {request_path} HTTP/1.1\r\n").as_bytes());
    // http.client omits a default port (80) from the Host header.
    let host_header = if port == 80 {
        host.clone()
    } else {
        format!("{host}:{port}")
    };
    request.extend_from_slice(format!("Host: {host_header}\r\n").as_bytes());
    request.extend_from_slice(b"Accept-Encoding: identity\r\n");
    request.extend_from_slice(b"Content-Type: application/json\r\n");
    request.extend_from_slice(b"Accept: application/json, text/event-stream\r\n");
    if !session.token.is_empty() {
        // putheader encodes header values latin-1 and rejects CR/LF; either failure is a
        // ValueError upstream.
        if session.token.contains(['\r', '\n']) || session.token.chars().any(|c| c as u32 > 0xFF) {
            return Observation::new(
                CheckState::Absent,
                Some(false),
                "connection refused or timed out",
            );
        }
        request.extend_from_slice(b"Authorization: Bearer ");
        request.extend(session.token.chars().map(|c| c as u8));
        request.extend_from_slice(b"\r\n");
    }
    request.extend_from_slice(format!("Content-Length: {}\r\n\r\n", body.len()).as_bytes());
    request.extend_from_slice(body.as_bytes());

    let deadline = Instant::now() + Duration::from_secs_f64(0.1_f64.max(deadline_s));
    let timed_out = Observation::new(
        CheckState::Absent,
        Some(false),
        format!("no answer within {}", fmt_g(deadline_s)),
    );
    let refused = Observation::new(
        CheckState::Absent,
        Some(false),
        "connection refused or timed out",
    );
    let remaining = || {
        let left = deadline.duration_since(Instant::now());
        if left.is_zero() {
            None
        } else {
            Some(left)
        }
    };

    // socket.create_connection tries every resolved address; the last error decides the branch.
    let addrs: Vec<_> = match (host.as_str(), port as u16).to_socket_addrs() {
        Ok(addrs) => addrs.collect(),
        Err(_) => Vec::new(),
    };
    let connect_timeout = remaining().unwrap_or(Duration::ZERO);
    let mut stream: Option<TcpStream> = None;
    let mut last_was_timeout = false;
    for addr in addrs {
        match TcpStream::connect_timeout(&addr, connect_timeout) {
            Ok(sock) => {
                stream = Some(sock);
                break;
            }
            Err(err) => {
                last_was_timeout = matches!(err.kind(), ErrorKind::TimedOut | ErrorKind::WouldBlock)
            }
        }
    }
    let Some(mut stream) = stream else {
        return if last_was_timeout { timed_out } else { refused };
    };
    match remaining() {
        Some(left) => {
            let _ = stream.set_write_timeout(Some(left));
        }
        None => return timed_out,
    }
    if let Err(err) = stream.write_all(&request) {
        return if matches!(err.kind(), ErrorKind::TimedOut | ErrorKind::WouldBlock) {
            timed_out
        } else {
            refused
        };
    }
    match remaining() {
        Some(left) => {
            let _ = stream.set_read_timeout(Some(left));
        }
        None => return timed_out,
    }
    let mut head: Vec<u8> = Vec::new();
    let mut byte = [0u8; 1];
    loop {
        match stream.read(&mut byte) {
            Ok(0) => return refused, // premature EOF: http.client's BadStatusLine
            Ok(_) => {
                head.push(byte[0]);
                if head.ends_with(b"\r\n\r\n") {
                    break;
                }
            }
            Err(err) => {
                return if matches!(err.kind(), ErrorKind::TimedOut | ErrorKind::WouldBlock) {
                    timed_out
                } else {
                    refused
                }
            }
        }
    }
    let status_line = head.split(|&b| b == b'\n').next().unwrap_or(&[]);
    let status_line = std::str::from_utf8(status_line).unwrap_or("");
    let status = match status_line
        .trim_end_matches('\r')
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse::<u16>().ok())
    {
        Some(status) => status,
        None => return refused, // BadStatusLine / ValueError from int(status)
    };
    if matches!(status, 200 | 401 | 403) {
        Observation::new(CheckState::Present, Some(true), format!("http {status}"))
    } else {
        Observation::new(CheckState::Absent, Some(false), format!("http {status}"))
    }
}

/// Python's `%g` for the deadline detail string (6 significant digits,
/// trailing zeros stripped).
fn fmt_g(value: f64) -> String {
    if value.is_nan() {
        return "nan".to_string();
    }
    if value.is_infinite() {
        return if value < 0.0 {
            "-inf".to_string()
        } else {
            "inf".to_string()
        };
    }
    if value == 0.0 {
        return "0".to_string();
    }
    let exponent = value.abs().log10().floor() as i32;
    if !(-4..6).contains(&exponent) {
        let text = format!("{value:.5e}");
        let (mantissa, exponent_text) = text.split_once('e').unwrap_or((text.as_str(), "0"));
        let mantissa = mantissa.trim_end_matches('0').trim_end_matches('.');
        let exponent: i32 = exponent_text.parse().unwrap_or(0);
        return format!(
            "{mantissa}e{}{:02}",
            if exponent < 0 { "-" } else { "+" },
            exponent.abs()
        );
    }
    let precision = (5 - exponent).max(0) as usize;
    let text = format!("{value:.precision$}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text.is_empty() {
        "0".to_string()
    } else {
        text.to_string()
    }
}

#[cfg(test)]
mod tests {
    use std::env;
    use std::net::TcpListener;
    use std::sync::mpsc;
    use std::thread;

    use super::*;

    const TOKEN: &str = "tok-3e1f9c-unique-fixture-value";

    fn unique_tmp(name: &str) -> PathBuf {
        let dir_name = format!("hermes-resolver-app-{name}-{}", std::process::id());
        let path = env::temp_dir().join(dir_name);
        fs::create_dir_all(&path).unwrap();
        path
    }

    fn platform() -> &'static str {
        env::consts::OS
    }

    fn make_bundle(dir: &Path, version: &str) -> PathBuf {
        let app = dir.join("Applications").join("Thing.app");
        fs::create_dir_all(app.join("Contents")).unwrap();
        let plist = format!(
            concat!(
                "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n",
                "<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" ",
                "\"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n",
                "<plist version=\"1.0\">\n<dict>\n  <key>CFBundleShortVersionString</key>\n",
                "  <string>{}</string>\n</dict>\n</plist>\n"
            ),
            version
        );
        fs::write(app.join("Contents").join("Info.plist"), plist).unwrap();
        app
    }

    fn write_server_json(path: &Path, pid: serde_json::Value, url: &str, token: &str) {
        fs::write(
            path,
            format!("{{\"pid\": {pid}, \"http\": \"{url}\", \"token\": \"{token}\"}}"),
        )
        .unwrap();
    }

    fn resolver_with(exe: &Path, server_json: Option<&Path>) -> AppResolver {
        AppResolver::new(AppDef {
            liveness_kind: if server_json.is_some() {
                "server_json".to_string()
            } else {
                "none".to_string()
            },
            liveness_path: server_json
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default(),
            ..AppDef::new(
                "thing",
                platform(),
                "executable",
                vec![AppLocation::new("path", exe.to_string_lossy().into_owned())],
            )
        })
    }

    #[test]
    fn test_locate_reports_expanded_path_when_missing() {
        let tmp = unique_tmp("expanded-missing");
        fs::create_dir_all(&tmp).unwrap();
        env::set_var("THINGROOT", &tmp);
        let r = AppResolver::new(AppDef::new(
            "thing",
            platform(),
            "executable",
            vec![AppLocation::new("path", "$THINGROOT/bin/thing")],
        ));
        let res = r.locate(None);
        assert_eq!(res.kind, Kind::Missing);
        assert_eq!(
            res.candidates[0].value,
            format!("{}/bin/thing", tmp.display())
        );
        env::remove_var("THINGROOT");
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn test_bundle_presence_and_plist_version() {
        let tmp = unique_tmp("bundle-plist");
        let app = make_bundle(&tmp, "9.8.7");
        let r = AppResolver::new(AppDef {
            version_kind: "plist".to_string(),
            ..AppDef::new(
                "thing",
                "darwin",
                "bundle",
                vec![AppLocation::new("path", app.to_string_lossy())],
            )
        });
        let res = r.locate(None);
        assert_eq!(res.kind, Kind::KnownPath);
        assert_eq!(res.command(), vec![app.to_string_lossy().into_owned()]);
        let insp = r.inspect(&res, None);
        assert_eq!(insp.version.state, CheckState::Present);
        assert_eq!(insp.version.value.as_deref(), Some("9.8.7"));
        assert_eq!(insp.signer.state, CheckState::NotChecked);
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn binary_plist_version_is_read() {
        let tmp = unique_tmp("binary-plist");
        let app = tmp.join("Applications").join("Bin.app");
        fs::create_dir_all(app.join("Contents")).unwrap();
        let key = b"CFBundleShortVersionString";
        let value = b"1.2.3";
        let mut data: Vec<u8> = b"bplist00".to_vec();
        data.push(0xD1); // dict, 1 entry
        data.push(0x01); // key ref
        data.push(0x02); // value ref
        let key_offset = data.len() as u8;
        data.push(0x5F); // ASCII string, length follows as an int object
        data.push(0x10); // int, 1 byte
        data.push(key.len() as u8);
        data.extend_from_slice(key);
        let value_offset = data.len() as u8;
        data.push(0x50 | value.len() as u8); // ASCII string, short length inline
        data.extend_from_slice(value);
        let table_offset = data.len() as u64; // the offset table sits right before the trailer
        data.push(8); // dict at offset 8
        data.push(key_offset);
        data.push(value_offset);
        let mut trailer = vec![0u8; 6];
        trailer.push(1); // offset size
        trailer.push(1); // ref size
        trailer.extend_from_slice(&3u64.to_be_bytes()); // num objects
        trailer.extend_from_slice(&0u64.to_be_bytes()); // top object
        trailer.extend_from_slice(&table_offset.to_be_bytes()); // offset table offset
        data.extend_from_slice(&trailer);
        fs::write(app.join("Contents").join("Info.plist"), data).unwrap();
        let r = AppResolver::new(AppDef {
            version_kind: "plist".to_string(),
            ..AppDef::new(
                "thing",
                "darwin",
                "bundle",
                vec![AppLocation::new("path", app.to_string_lossy())],
            )
        });
        let insp = r.inspect(&r.locate(None), None);
        assert_eq!(insp.version.state, CheckState::Present);
        assert_eq!(insp.version.value.as_deref(), Some("1.2.3"));
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn test_star_segment_tries_the_highest_version_first() {
        let tmp = unique_tmp("star-segment");
        for version in ["2.9", "2.10", "10.0b"] {
            let folder = tmp.join(format!("Thing {version}"));
            fs::create_dir_all(&folder).unwrap();
            fs::write(folder.join("thing"), "").unwrap();
        }
        let location = AppLocation::new("path", format!("{}/Thing */thing", tmp.display()));
        let res = AppResolver::new(AppDef::new(
            "thing",
            platform(),
            "executable",
            vec![location],
        ))
        .locate(None);
        assert_eq!(res.kind, Kind::KnownPath);
        let folders: Vec<String> = res
            .candidates
            .iter()
            .map(|c| {
                Path::new(&c.value)
                    .parent()
                    .unwrap()
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        assert_eq!(folders, vec!["Thing 10.0b", "Thing 2.10", "Thing 2.9"]);
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn test_first_present_location_sets_the_resolution() {
        let tmp = unique_tmp("first-present");
        let exe = tmp.join("later").join("thing");
        fs::create_dir_all(exe.parent().unwrap()).unwrap();
        fs::write(&exe, "").unwrap();
        let locations = vec![
            AppLocation::new("path", format!("{}/absent/thing", tmp.display())),
            AppLocation::new("path", exe.to_string_lossy().into_owned()),
        ];
        let res = AppResolver::new(AppDef::new("thing", platform(), "executable", locations))
            .locate(None);
        assert_eq!(res.kind, Kind::KnownPath);
        assert_eq!(res.command(), vec![exe.to_string_lossy().into_owned()]);
        assert_eq!(
            res.candidates.iter().map(|c| c.present).collect::<Vec<_>>(),
            vec![false, true]
        );
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn test_inspect_on_missing_is_not_checked() {
        let tmp = unique_tmp("inspect-missing");
        let r = AppResolver::new(AppDef {
            version_kind: "plist".to_string(),
            ..AppDef::new(
                "thing",
                platform(),
                "executable",
                vec![AppLocation::new("path", tmp.join("none").to_string_lossy())],
            )
        });
        let insp = r.inspect(&r.locate(None), None);
        assert_eq!(insp.version.state, CheckState::NotChecked);
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn test_probe_without_liveness_source_is_all_not_checked() {
        let tmp = unique_tmp("probe-no-liveness");
        let exe = tmp.join("thing");
        fs::write(&exe, "").unwrap();
        let r = resolver_with(&exe, None);
        let pr = r.probe(&r.locate(None), Effort::Network);
        assert_eq!(pr.running.state, CheckState::NotChecked);
        assert_eq!(pr.answering.state, CheckState::NotChecked);
        assert_eq!(pr.endpoint.state, CheckState::NotChecked);
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn test_probe_local_reads_pid_and_endpoint_but_never_connects() {
        let tmp = unique_tmp("probe-local");
        let exe = tmp.join("thing");
        fs::write(&exe, "").unwrap();
        let sj = tmp.join("server.json");
        write_server_json(
            &sj,
            serde_json::json!(std::process::id() as i64),
            "http://127.0.0.1:1/mcp",
            TOKEN,
        );
        let r = resolver_with(&exe, Some(&sj));
        let pr = r.probe(&r.locate(None), Effort::Local);
        assert_eq!(pr.running.state, CheckState::Present);
        assert_eq!(pr.running.value, Some(true));
        assert_eq!(pr.endpoint.value.as_deref(), Some("http://127.0.0.1:1/mcp"));
        assert_eq!(pr.answering.state, CheckState::NotChecked);
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn test_token_never_appears_in_any_public_result() {
        let tmp = unique_tmp("token-secrecy");
        let exe = tmp.join("thing");
        fs::write(&exe, "").unwrap();
        let sj = tmp.join("server.json");
        write_server_json(
            &sj,
            serde_json::json!(std::process::id() as i64),
            "http://127.0.0.1:1/mcp",
            TOKEN,
        );
        let r = resolver_with(&exe, Some(&sj));
        let res = r.locate(None);
        let pr = r.probe(&res, Effort::Local);
        let insp = r.inspect(&res, None);
        for repr in [format!("{res:?}"), format!("{insp:?}"), format!("{pr:?}")] {
            assert!(!repr.contains(TOKEN), "token leaked: {repr}");
        }
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn test_non_loopback_or_malformed_endpoint_is_unavailable_and_never_contacted() {
        let tmp = unique_tmp("non-loopback");
        let exe = tmp.join("thing");
        fs::write(&exe, "").unwrap();
        // No socket can be patched in Rust; these URLs are refused inside
        // endpoint_observation before any dial, so the UNAVAILABLE state is
        // itself the proof of "never contacted".
        for url in [
            "http://[::1",
            "https://127.0.0.1:1234/mcp",
            "http://user:pw@127.0.0.1:1234/mcp",
            "http://example.com:1234/mcp",
            "http://127.0.0.1/mcp",
            "http://127.0.0.1:99999/mcp",
        ] {
            let sj = tmp.join("server.json");
            write_server_json(
                &sj,
                serde_json::json!(std::process::id() as i64),
                url,
                TOKEN,
            );
            let r = resolver_with(&exe, Some(&sj));
            let pr = r.probe(&r.locate(None), Effort::Network);
            assert_eq!(pr.endpoint.state, CheckState::Unavailable, "url: {url}");
            assert_eq!(pr.answering.state, CheckState::NotChecked, "url: {url}");
        }
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn test_manifest_endpoint_path_cannot_hijack_the_dialed_host() {
        let tmp = unique_tmp("hijack");
        let exe = tmp.join("thing");
        fs::write(&exe, "").unwrap();
        let sj = tmp.join("server.json");
        write_server_json(
            &sj,
            serde_json::json!(std::process::id() as i64),
            "http://127.0.0.1:9/mcp",
            TOKEN,
        );
        // A manifest-authored endpoint_path must never turn the probe into a token sender: the
        // composed URL is re-parsed and must stay on the loopback host:port before any connect.
        for epath in [
            "@attacker.example/", // userinfo rewrite: the bearer token would go to attacker.example
            "@169.254.169.254/x", // metadata-endpoint variant of the same
            "@127.0.0.1:9/",      // same host:port, userinfo smuggled into netloc
            "mcp",                // no leading slash: corrupts the authority, port parse fails
        ] {
            let r = AppResolver::new(AppDef {
                liveness_kind: "server_json".to_string(),
                liveness_path: sj.to_string_lossy().into_owned(),
                endpoint_path: epath.to_string(),
                ..AppDef::new(
                    "thing",
                    platform(),
                    "executable",
                    vec![AppLocation::new("path", exe.to_string_lossy())],
                )
            });
            let pr = r.probe(&r.locate(None), Effort::Network);
            assert_eq!(pr.endpoint.state, CheckState::Unavailable, "epath: {epath}");
            assert_eq!(pr.answering.state, CheckState::NotChecked, "epath: {epath}");
            // endpoint() exposes the same composed URL to the transport layer: it must refuse too.
            assert!(r.endpoint().is_none(), "epath: {epath}");
        }
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn test_regex_admitted_endpoint_paths_stay_on_loopback() {
        let tmp = unique_tmp("admitted-paths");
        let exe = tmp.join("thing");
        fs::write(&exe, "").unwrap();
        let sj = tmp.join("server.json");
        write_server_json(
            &sj,
            serde_json::json!(std::process::id() as i64),
            "http://127.0.0.1:9/mcp",
            TOKEN,
        );
        // Paths the declaration charset admits (or a direct AppDef smuggles past it) may be odd
        // but the composed URL's authority is machine-built: pin that it stays the loopback host.
        for epath in [
            "//evil.example/x", // network-path-reference form: allowed by the charset
            "/a/../../b",       // '..' segments: authority can never move
            "/mcp?x=1", // query tail: rejected at declaration parse, but a direct AppDef may carry it
        ] {
            let r = AppResolver::new(AppDef {
                liveness_kind: "server_json".to_string(),
                liveness_path: sj.to_string_lossy().into_owned(),
                endpoint_path: epath.to_string(),
                ..AppDef::new(
                    "thing",
                    platform(),
                    "executable",
                    vec![AppLocation::new("path", exe.to_string_lossy())],
                )
            });
            if let Some(ep) = r.endpoint() {
                let parts = urlsplit(&ep.url).unwrap();
                assert_eq!(
                    parts.hostname.as_deref(),
                    Some("127.0.0.1"),
                    "epath: {epath}"
                );
                assert_eq!(parts.port, Some(9), "epath: {epath}");
                assert!(parts.username.is_empty(), "epath: {epath}");
            }
        }
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn test_mcp_initialize_belt_refuses_non_loopback_url_directly() {
        // The dial-site re-check is a second layer under endpoint_observation: probe() can never
        // reach it with a bad URL, so call it directly or the belt could silently rot.
        let session = Session {
            pid: Some(std::process::id() as i64),
            url: String::new(),
            token: TOKEN.to_string(),
        };
        for endpoint in [
            "http://169.254.169.254/latest",  // non-loopback host
            "http://user:pw@127.0.0.1:9/mcp", // loopback host but userinfo present
            "https://127.0.0.1:9/mcp",        // wrong scheme
            "http://127.0.0.1:0/mcp",         // port 0 is out of range; must not fall back to 80
        ] {
            let obs = mcp_initialize(&session, endpoint, 1.0);
            assert_eq!(obs.state, CheckState::Unavailable, "endpoint: {endpoint}");
            // policy refusal
        }
    }

    #[test]
    fn test_ipv6_loopback_url_composes_with_brackets() {
        let tmp = unique_tmp("ipv6");
        let exe = tmp.join("thing");
        fs::write(&exe, "").unwrap();
        let sj = tmp.join("server.json");
        write_server_json(
            &sj,
            serde_json::json!(std::process::id() as i64),
            "http://[::1]:8080/ignored",
            TOKEN,
        );
        let r = resolver_with(&exe, Some(&sj));
        assert_eq!(
            r.endpoint(),
            Some(Endpoint {
                url: "http://[::1]:8080/mcp".to_string(),
                token: TOKEN.to_string()
            })
        );
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn test_pathological_pid_never_raises_and_is_not_alive() {
        let tmp = unique_tmp("pathological-pid");
        let exe = tmp.join("thing");
        fs::write(&exe, "").unwrap();
        // os.kill overflows above int32 and bool is an int subclass (True probes PID 1); a
        // malformed pid in the runtime file must degrade the probe, not crash it.
        for pid in [
            serde_json::json!(2_147_483_648i64),
            serde_json::json!(true),
            serde_json::json!("1234"),
        ] {
            let sj = tmp.join("server.json");
            write_server_json(&sj, pid, "http://127.0.0.1:9/mcp", TOKEN);
            let r = resolver_with(&exe, Some(&sj));
            let pr = r.probe(&r.locate(None), Effort::Network);
            assert_eq!(pr.running.state, CheckState::Unavailable);
            assert_eq!(pr.answering.state, CheckState::NotChecked);
            assert!(r.endpoint().is_none());
        }
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn test_dead_pid_is_absent_and_skips_network() {
        let tmp = unique_tmp("dead-pid");
        let exe = tmp.join("thing");
        fs::write(&exe, "").unwrap();
        let sj = tmp.join("server.json");
        write_server_json(
            &sj,
            serde_json::json!(4_194_433i64),
            "http://127.0.0.1:1/mcp",
            TOKEN,
        );
        let r = resolver_with(&exe, Some(&sj));
        let pr = r.probe(&r.locate(None), Effort::Network);
        assert_eq!(pr.running.state, CheckState::Absent);
        assert_eq!(pr.answering.state, CheckState::NotChecked);
        let _ = fs::remove_dir_all(&tmp);
    }

    /// One `initialize`-aware HTTP double on a random loopback port; the
    /// observed (path, Authorization) pair is sent back over the channel.
    fn spawn_mcp_server() -> (u16, mpsc::Receiver<(String, String)>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            let Ok((mut stream, _)) = listener.accept() else {
                return;
            };
            let mut buf: Vec<u8> = Vec::new();
            let mut byte = [0u8; 1];
            loop {
                match stream.read(&mut byte) {
                    Ok(0) | Err(_) => return,
                    Ok(_) => {
                        buf.push(byte[0]);
                        if buf.ends_with(b"\r\n\r\n") {
                            break;
                        }
                    }
                }
            }
            let text = String::from_utf8_lossy(&buf);
            let request_line = text.lines().next().unwrap_or("");
            let path = request_line
                .split_whitespace()
                .nth(1)
                .unwrap_or("")
                .to_string();
            let auth = text
                .lines()
                .find_map(|l| {
                    let (k, v) = l.split_once(':')?;
                    k.eq_ignore_ascii_case("authorization")
                        .then(|| v.trim().to_string())
                })
                .unwrap_or_default();
            let mut content_length = 0usize;
            for line in text.lines().skip(1) {
                if let Some((k, v)) = line.split_once(':') {
                    if k.eq_ignore_ascii_case("content-length") {
                        content_length = v.trim().parse().unwrap_or(0);
                    }
                }
            }
            let mut body = vec![0u8; content_length];
            if content_length > 0 && stream.read_exact(&mut body).is_err() {
                return;
            }
            let method = serde_json::from_slice::<serde_json::Value>(&body)
                .ok()
                .and_then(|v| v.get("method").and_then(|m| m.as_str()).map(str::to_string))
                .unwrap_or_default();
            let status = if method == "initialize" { 200 } else { 400 };
            let response_body = "{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":{}}";
            let response = format!(
                "HTTP/1.1 {status} OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
                response_body.len(),
                response_body
            );
            let _ = stream.write_all(response.as_bytes());
            let _ = stream.flush();
            let _ = tx.send((path, auth));
        });
        (port, rx)
    }

    #[test]
    fn test_endpoint_reads_server_json_every_call() {
        let tmp = unique_tmp("endpoint-fresh");
        let exe = tmp.join("thing");
        fs::write(&exe, "").unwrap();
        let sj = tmp.join("server.json");
        write_server_json(
            &sj,
            serde_json::json!(std::process::id() as i64),
            "http://127.0.0.1:1111/ignored",
            TOKEN,
        );
        let r = resolver_with(&exe, Some(&sj));
        assert_eq!(
            r.endpoint(),
            Some(Endpoint {
                url: "http://127.0.0.1:1111/mcp".to_string(),
                token: TOKEN.to_string()
            })
        );
        fs::write(
            &sj,
            format!(
                "{{\"pid\": {}, \"http\": \"http://127.0.0.1:2222/ignored\", \"token\": \"next\"}}",
                std::process::id()
            ),
        )
        .unwrap();
        assert_eq!(
            r.endpoint(),
            Some(Endpoint {
                url: "http://127.0.0.1:2222/mcp".to_string(),
                token: "next".to_string()
            })
        );
        assert!(!format!("{:?}", r.endpoint()).contains(TOKEN));
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn test_network_probe_reads_server_json_every_call_and_answers() {
        let tmp = unique_tmp("network-probe");
        let (port, rx) = spawn_mcp_server();
        let exe = tmp.join("thing");
        fs::write(&exe, "").unwrap();
        let sj = tmp.join("server.json");
        write_server_json(
            &sj,
            serde_json::json!(std::process::id() as i64),
            &format!("http://127.0.0.1:{port}/ignored"),
            TOKEN,
        );
        let r = resolver_with(&exe, Some(&sj));
        let res = r.locate(None);
        let first = r.probe(&res, Effort::Network);
        assert_eq!(first.answering.state, CheckState::Present);
        assert_eq!(first.answering.value, Some(true));
        let (path, auth) = rx.recv().unwrap();
        assert_eq!(path, "/mcp");
        assert_eq!(auth, format!("Bearer {TOKEN}"));
        // the vendor moves the port: the next probe must follow without any caller action
        fs::write(
            &sj,
            format!(
                "{{\"pid\": {}, \"http\": \"http://127.0.0.1:1/x\", \"token\": \"{TOKEN}\"}}",
                std::process::id()
            ),
        )
        .unwrap();
        let second = r.probe(&res, Effort::Network);
        assert_eq!(
            second.endpoint.value.as_deref(),
            Some("http://127.0.0.1:1/mcp")
        );
        assert_eq!(second.answering.state, CheckState::Absent);
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn test_network_probe_honors_one_absolute_deadline() {
        // Fast 200 and headers, then one body byte every 0.3 s: each receive is under any
        // per-socket timeout, so only an absolute deadline bounds the total probe.
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        thread::spawn(move || {
            let Ok((mut stream, _)) = listener.accept() else {
                return;
            };
            if stream
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 64\r\n\r\n")
                .is_err()
            {
                return;
            }
            for _ in 0..64 {
                if stream.write_all(b"x").is_err() {
                    return;
                }
                thread::sleep(Duration::from_millis(300));
            }
        });
        let tmp = unique_tmp("deadline");
        let exe = tmp.join("thing");
        fs::write(&exe, "").unwrap();
        let sj = tmp.join("server.json");
        write_server_json(
            &sj,
            serde_json::json!(std::process::id() as i64),
            &format!("http://127.0.0.1:{port}/x"),
            TOKEN,
        );
        let r = resolver_with(&exe, Some(&sj));
        let start = Instant::now();
        let pr = r.probe_deadline(&r.locate(None), Effort::Network, 0.5);
        let elapsed = start.elapsed();
        assert!(elapsed < Duration::from_secs(2), "elapsed {elapsed:?}");
        assert_eq!(pr.answering.state, CheckState::Present);
        let _ = fs::remove_dir_all(&tmp);
    }
}
