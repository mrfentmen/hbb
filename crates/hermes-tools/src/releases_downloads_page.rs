//! Shared pure rendering and ordering helpers for R2 release download pages.
//!
//! PARITY: `scripts/releases/downloads_page.py` @ a6d60ed (340 LOC, ported 1:1).
//!
//! Pure helpers only: asset parsing, table ordering, smoke rendering, page
//! rendering, build recording and supersede ordering. Network, bucket and
//! channel-reader seams live outside this module.
//!
//! DOCUMENTED DIVERGENCES:
//! - Upstream takes untyped dicts (`assets_by_app`, `results`, `bundle_env`,
//!   `manifest`); here they are `BTreeMap`/typed structs with the same
//!   shapes and ordering. `BTreeMap` iteration is sorted where upstream
//!   sorts explicitly (`commit_claim_rows`, bundle env) or iterates the
//!   fixed `_ROW_ORDER`/app order.
//! - Upstream `render_channel_page_from_manifest` reads
//!   `manifest["files"][*]["path"]` and resolves Windows autoupdate via
//!   `scripts.bundles.msix_autoupdate`; here the caller passes file paths
//!   in `ChannelManifest` plus the already-resolved
//!   `windows_autoupdate_verified` flag (fail-closed by the caller).
//! - Tag/semver/channel helpers (`is_commit_tag`, `release_version`,
//!   `channel_for_tag`, `public_url_for`, `staging_key_for`,
//!   `parse_attempt_ref`, `semver_compare`) are inlined from
//!   `hermes_cli.update_channel`, `scripts.releases.r2/semver/versioning`
//!   at the same pin so this crate stays dependency-free beyond `regex`.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use regex::Regex;

/// Default `repo` used for GitHub tag/commit links.
pub const DEFAULT_REPO: &str = "NousResearch/hermes-agent";
/// Label used for verified Windows bundles (automatic updates).
pub const VERIFIED_MSIXBUNDLE_LABEL: &str = "MSIXBUNDLE (automatic updates)";

const SMOKE_SCOPE: &str = "Download availability is independent of smoke status. Each result covers all native legs in that format group. Diagnostic Linux AppImage install/chat smokes run independently of the required table below; unsigned Store envelopes are not install-smoked. No-upload dry tags have no download handoff and are not smoke-qualified.";

const PAGE_STYLE: &str = "body{font:15px/1.5 system-ui,-apple-system,'Segoe UI',sans-serif;margin:2rem auto;max-width:54rem;padding:0 1rem;color:#1a1a1a;background:#fff}h1{font-size:1.4rem}h2{font-size:1.05rem;margin-top:1.75rem}p{color:#444}table{border-collapse:collapse;width:100%}th,td{text-align:left;padding:.45rem .6rem;border-bottom:1px solid #dcdcdc}th{font-weight:600}a{color:#0a58ca}code{font-size:.95em;white-space:pre-wrap;overflow-wrap:anywhere}";

const BUILD_META_PREFIX: &str = "<meta name=\"hermes-build\" content=\"";

/// `{app: {(os, arch): (full_key, ext)}}` for table-shaped assets only.
pub type AssetsByApp = BTreeMap<String, BTreeMap<(String, String), (String, String)>>;
/// `{job: result}` where `None` means the job entry or its result is missing.
pub type SmokeResults = BTreeMap<String, Option<String>>;
/// `{name: value}` where `None` means Unset (removes the variable).
pub type BundleEnv = BTreeMap<String, Option<String>>;

/// Receipt-backed candidate manifest files needed for a channel page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChannelManifest {
    pub tag: String,
    pub archive: String,
    pub file_paths: Vec<String>,
    pub smoke_results: Option<SmokeResults>,
}

static ASSET_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?P<app>HermesBundled|HermesLight)-(?P<version>[^-]+)-(?P<os>mac|win|linux)-(?P<arch>x86_64|x64|arm64)\.(?P<ext>dmg|msixbundle|msix|AppImage)$")
        .expect("asset re")
});
static STABLE_TAG_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^v(?:0|[1-9][0-9]{0,2})\.(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)$")
        .expect("stable tag re")
});
static VERSION_CORE: &str = r"(?:0|[1-9][0-9]{0,2})\.(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)";
static CANARY_TAG_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(&format!(
        r"^canary\.(?P<stamp>20[0-9]{{6}}T[0-9]{{6}}Z)-v(?P<core>{})$",
        VERSION_CORE
    ))
    .expect("canary tag re")
});
static COMMIT_TAG_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(&format!(
        r"^commit\.(?P<stamp>20[0-9]{{6}}T[0-9]{{6}}Z)-v(?P<core>{})$",
        VERSION_CORE
    ))
    .expect("commit tag re")
});
static KIND_TAG_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(&format!(
        r"^(?P<kind>canary|commit)\.(?P<stamp>20[0-9]{{6}}T[0-9]{{6}}Z)-v(?P<core>{})$",
        VERSION_CORE
    ))
    .expect("kind tag re")
});
static LEGACY_CANARY_TAG_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(&format!(
        r"^v(?P<core>{})\+canary\.(?P<stamp>20[0-9]{{6}}T[0-9]{{6}}Z)$",
        VERSION_CORE
    ))
    .expect("legacy canary re")
});
static ATTEMPT_REF_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^rc\.(?P<attempt>[1-9][0-9]*)-(?P<tag>v[^/]+)$").expect("attempt re")
});
static CANARY_VERSION_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^[0-9.]+\+canary\.20[0-9]{6}T[0-9]{6}Z$").expect("canary version re")
});

fn os_label(os: &str) -> Option<&'static str> {
    match os {
        "mac" => Some("macOS"),
        "win" => Some("Windows"),
        "linux" => Some("Linux (AppImage)"),
        _ => None,
    }
}

fn arch_label(os: &str, arch: &str) -> Option<&'static str> {
    match (os, arch) {
        ("mac", "arm64") => Some("Apple Silicon (M-series)"),
        ("win", "x64") => Some("x86 (64-bit)"),
        ("win", "arm64") => Some("ARM (arm64 / aarch64)"),
        ("linux", "x64") => Some("x86 (64-bit)"),
        ("linux", "arm64") => Some("ARM (arm64 / aarch64)"),
        _ => None,
    }
}

fn kind_label(ext: &str) -> Option<&'static str> {
    match ext {
        "dmg" => Some("DMG"),
        "msixbundle" => Some("MSIXBUNDLE (manual install and updates)"),
        "msix" => Some("MSIX"),
        "AppImage" => Some("AppImage"),
        _ => None,
    }
}

fn ext_priority(ext: &str) -> u8 {
    match ext {
        "msixbundle" => 2,
        "msix" => 1,
        _ => 0,
    }
}

fn row_order() -> Vec<(String, String)> {
    vec![
        ("mac".to_string(), "arm64".to_string()),
        ("win".to_string(), "x64".to_string()),
        ("win".to_string(), "arm64".to_string()),
        ("linux".to_string(), "x64".to_string()),
        ("linux".to_string(), "arm64".to_string()),
    ]
}

fn valid_asset(os: &str, arch: &str, ext: &str) -> bool {
    matches!(
        (os, arch, ext),
        ("mac", "arm64", "dmg")
            | ("win", "x64", "msixbundle")
            | ("win", "arm64", "msixbundle")
            | ("win", "x64", "msix")
            | ("win", "arm64", "msix")
            | ("linux", "x86_64", "AppImage")
            | ("linux", "arm64", "AppImage")
    )
}

fn smoke_jobs() -> Vec<(&'static str, &'static str)> {
    vec![
        ("smoke-darwin-arm64", "macOS DMG + ZIP (arm64)"),
        ("smoke-win32-arm64", "Windows MSIX (arm64)"),
        ("smoke-win32-x64", "Windows MSIX (x64)"),
    ]
}

fn commit_claim_defs() -> Vec<(&'static str, &'static str, &'static str, &'static str)> {
    vec![
        (
            "Windows",
            "Universal (x64 + arm64)",
            "MSIXBUNDLE",
            r"^HermesBundled-[^-]+-win\.msixbundle$",
        ),
        (
            "Windows",
            "x86 (64-bit)",
            "MSIXBUNDLE",
            r"^HermesBundled-[^-]+-win-x64\.msixbundle$",
        ),
        (
            "Windows",
            "ARM (arm64 / aarch64)",
            "MSIXBUNDLE",
            r"^HermesBundled-[^-]+-win-arm64\.msixbundle$",
        ),
        (
            "Windows",
            "x86 (64-bit)",
            "MSIX",
            r"^HermesBundled-[^-]+-win-x64\.msix$",
        ),
        (
            "Windows",
            "ARM (arm64 / aarch64)",
            "MSIX",
            r"^HermesBundled-[^-]+-win-arm64\.msix$",
        ),
        (
            "macOS",
            "Apple Silicon (M-series)",
            "DMG",
            r"^HermesBundled-[^-]+-mac-arm64\.dmg$",
        ),
        (
            "macOS",
            "Apple Silicon (M-series)",
            "ZIP",
            r"^HermesBundled-[^-]+-mac-arm64\.zip$",
        ),
        (
            "Termux (Android)",
            "ARM64 (aarch64)",
            ".deb",
            r"^.*\.deb$",
        ),
    ]
}

fn allowed_bundle_env(name: &str) -> bool {
    matches!(
        name,
        "HERMES_HOME"
            | "HERMES_DATA_DIR_SUFFIX"
            | "HERMES_DESKTOP_USER_DATA_DIR"
            | "HERMES_SHARED_AUTH_DIR"
            | "HERMES_PREVIEW_FULL_CONNECTORS"
    )
}

/// `html.escape(s, quote=True)`: `&`, `<`, `>`, `"`, `'` only.
fn html_escape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#x27;"),
            _ => out.push(ch),
        }
    }
    out
}

/// `urllib.parse.quote(s, safe=...)`: keep unreserved plus `safe`, `%XX` rest.
fn percent_encode(value: &str, keep_slash: bool) -> String {
    let mut out = String::new();
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char)
            }
            b'/' if keep_slash => out.push('/'),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

/// `json.dumps(s, ensure_ascii=False)` for one string value.
fn json_encode_string(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0C}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn basename_of(key: &str) -> &str {
    key.rsplit('/').next().unwrap_or(key)
}

fn is_full_sha(value: &str) -> bool {
    value.len() == 40 && value.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn stripped_v(value: &str) -> &str {
    value.trim_start_matches('v')
}

// --- update_channel mirrors -------------------------------------------------

fn is_commit_tag(tag: &str) -> bool {
    COMMIT_TAG_RE.is_match(tag.trim())
}

fn is_canary_tag(tag: &str) -> bool {
    CANARY_TAG_RE.is_match(tag.trim())
}

fn canary_timestamp(tag: &str) -> Option<String> {
    CANARY_TAG_RE
        .captures(tag.trim())
        .and_then(|c| c.name("stamp"))
        .map(|m| m.as_str().to_string())
}

fn published_canary_timestamp(tag: &str) -> Option<String> {
    let t = tag.trim();
    CANARY_TAG_RE
        .captures(t)
        .or_else(|| LEGACY_CANARY_TAG_RE.captures(t))
        .and_then(|c| c.name("stamp"))
        .map(|m| m.as_str().to_string())
}

fn release_version(tag: &str) -> Option<String> {
    let value = tag.trim();
    if STABLE_TAG_RE.is_match(value) {
        return Some(value[1..].to_string());
    }
    KIND_TAG_RE.captures(value).map(|c| {
        format!(
            "{}+{}.{}",
            &c["core"],
            &c["kind"],
            &c["stamp"]
        )
    })
}

fn channel_for_tag(tag: &str) -> Result<&'static str, String> {
    if is_commit_tag(tag) {
        return Err(format!(
            "Commit builds publish to no release channel: '{tag}'"
        ));
    }
    Ok(if is_canary_tag(tag) {
        "canary"
    } else {
        "stable"
    })
}

// --- r2 mirrors ---------------------------------------------------------------

fn staging_key_for(tag: &str, filename: &str) -> String {
    format!("releases/tag/{tag}/{filename}")
}

fn public_url_for(base_url: &str, key: &str) -> String {
    format!(
        "{}/{}",
        base_url.trim_end_matches('/'),
        percent_encode(key, true)
    )
}

// --- semver/versioning mirrors -------------------------------------------------

fn is_stable_version(version: &str) -> bool {
    STABLE_TAG_RE.is_match(&format!("v{version}"))
}

fn is_canary_version(version: &str) -> bool {
    if !CANARY_VERSION_RE.is_match(version) {
        return false;
    }
    match version.split_once('+') {
        Some((core, _)) => STABLE_TAG_RE.is_match(&format!("v{core}")),
        None => false,
    }
}

fn is_release_version(version: &str) -> bool {
    is_stable_version(version) || is_canary_version(version)
}

fn version_core(version: &str) -> Vec<u64> {
    version
        .split('+')
        .next()
        .unwrap_or("")
        .split('.')
        .filter_map(|p| p.parse::<u64>().ok())
        .collect()
}

fn semver_compare(a: &str, b: &str) -> Result<i32, String> {
    if !is_release_version(a) || !is_release_version(b) {
        return Err(format!("invalid release version(s): '{a}', '{b}'"));
    }
    let ka = version_core(a);
    let kb = version_core(b);
    for (x, y) in ka.iter().zip(kb.iter()) {
        if x != y {
            return Ok(if x > y { 1 } else { -1 });
        }
    }
    if ka.len() == kb.len() {
        Ok(0)
    } else {
        Ok(if ka.len() > kb.len() { 1 } else { -1 })
    }
}

fn version_from_tag(tag: &str) -> Option<String> {
    if STABLE_TAG_RE.is_match(tag) {
        Some(tag[1..].to_string())
    } else {
        None
    }
}

fn parse_attempt_ref(tag: &str) -> Option<(String, u64)> {
    let caps = ATTEMPT_REF_RE.captures(tag)?;
    let attempt: u64 = caps.name("attempt")?.as_str().parse().ok()?;
    let version = version_from_tag(caps.name("tag")?.as_str())?;
    Some((version, attempt))
}

// --- public API -----------------------------------------------------------------

/// `{app: {(os, arch): (full_key, ext)}}` for table-shaped assets only.
pub fn parse_assets(names: &[String]) -> AssetsByApp {
    let mut out: AssetsByApp = BTreeMap::new();
    out.insert("HermesBundled".to_string(), BTreeMap::new());
    out.insert("HermesLight".to_string(), BTreeMap::new());
    for name in names {
        let base = basename_of(name);
        let caps = match ASSET_RE.captures(base) {
            Some(c) => c,
            None => continue,
        };
        let app = &caps["app"];
        let os = &caps["os"];
        let arch = &caps["arch"];
        let ext = &caps["ext"];
        if !valid_asset(os, arch, ext) {
            continue;
        }
        let norm_arch = if arch == "x86_64" { "x64" } else { arch };
        let slot = out.entry(app.to_string()).or_default();
        let key = (os.to_string(), norm_arch.to_string());
        if let Some(existing) = slot.get(&key) {
            if ext_priority(&existing.1) > ext_priority(ext) {
                continue;
            }
        }
        slot.insert(key, (name.clone(), ext.to_string()));
    }
    out
}

/// `[(section title, [(os label, arch label, kind label, object key), ...]), ...]`.
pub fn table_rows(
    assets_by_app: &AssetsByApp,
    windows_autoupdate_verified: bool,
) -> Vec<(String, Vec<(String, String, String, String)>)> {
    let mut sections = Vec::new();
    for (app, title) in [
        ("HermesBundled", "Hermes Desktop"),
        ("HermesLight", "Hermes Light (remote-only client)"),
    ] {
        let mut rows = Vec::new();
        for (os, arch) in row_order() {
            let entry = assets_by_app
                .get(app)
                .and_then(|m| m.get(&(os.clone(), arch.clone())));
            let (name, ext) = match entry {
                Some(e) => e,
                None => continue,
            };
            let kind = if windows_autoupdate_verified && app == "HermesBundled" && ext.as_str() == "msixbundle" {
                VERIFIED_MSIXBUNDLE_LABEL.to_string()
            } else {
                kind_label(ext.as_str()).map(|s| s.to_string()).unwrap_or_else(|| ext.clone())
            };
            rows.push((
                os_label(os.as_str()).map(|s| s.to_string()).unwrap_or_else(|| os.clone()),
                arch_label(os.as_str(), arch.as_str()).map(|s| s.to_string()).unwrap_or_else(|| arch.clone()),
                kind,
                name.clone(),
            ));
        }
        if !rows.is_empty() {
            sections.push((title.to_string(), rows));
        }
    }
    sections
}

/// Table-shaped names whose embedded version equals `version` (exact, not prefix).
pub fn filter_names_for_version(names: &[String], version: &str) -> Vec<String> {
    let mut out = Vec::new();
    for name in names {
        let base = basename_of(name);
        if let Some(caps) = ASSET_RE.captures(base) {
            if &caps["version"] == version && valid_asset(&caps["os"], &caps["arch"], &caps["ext"]) {
                out.push(name.clone());
            }
        }
    }
    out
}

/// `[(label, status)]` in `SMOKE_JOBS` order.
pub fn smoke_rows(results: Option<&SmokeResults>) -> Vec<(String, String)> {
    smoke_jobs()
        .into_iter()
        .map(|(job, label)| {
            let result = results
                .and_then(|m| m.get(job))
                .and_then(|v| v.clone());
            let status = match result.as_deref() {
                Some("success") => "Passed",
                Some("failure") => "Failed",
                Some("cancelled") => "Cancelled",
                Some("skipped") => "Not run",
                _ => "Not run (no result)",
            };
            (label.to_string(), status.to_string())
        })
        .collect()
}

/// `### Native install/chat smoke` markdown section.
pub fn smoke_markdown(results: Option<&SmokeResults>) -> String {
    let rows: Vec<String> = smoke_rows(results)
        .into_iter()
        .map(|(label, status)| format!("| {label} | {status} |"))
        .collect();
    format!(
        "### Native install/chat smoke\n\n{SMOKE_SCOPE}\n\n| Packages | Smoke status |\n|---|---|\n{}",
        rows.join("\n")
    )
}

fn html_table(headers: &[&str], rows: &[Vec<String>]) -> Vec<String> {
    let head: String = headers
        .iter()
        .map(|h| format!("<th>{}</th>", html_escape(h)))
        .collect();
    let mut out = vec![format!("<table>\n<thead><tr>{head}</tr></thead>\n<tbody>")];
    for row in rows {
        out.push(format!(
            "<tr>{}</tr>",
            row.iter().map(|c| format!("<td>{c}</td>")).collect::<String>()
        ));
    }
    out.push("</tbody>\n</table>".to_string());
    out
}

fn html_link(url: &str) -> String {
    format!("<a href=\"{}\">", html_escape(url))
}

fn html_page(title: &str, build: &str, body: &[String]) -> String {
    format!(
        "<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n<meta name=\"hermes-build\" content=\"{}\">\n<title>{}</title>\n<style>{}</style>\n</head>\n<body>\n{}\n</body>\n</html>\n",
        html_escape(build),
        html_escape(title),
        PAGE_STYLE,
        body.join("\n")
    )
}

/// Native smoke section as HTML rows.
pub fn smoke_html(results: Option<&SmokeResults>) -> Vec<String> {
    let mut out = vec![
        "<h2>Native install/chat smoke</h2>".to_string(),
        format!("<p>{}</p>", html_escape(SMOKE_SCOPE)),
    ];
    let rows: Vec<Vec<String>> = smoke_rows(results)
        .into_iter()
        .map(|(label, status)| vec![html_escape(&label), html_escape(&status)])
        .collect();
    out.extend(html_table(&["Packages", "Smoke status"], &rows));
    out
}

fn validate_bundle_env(env: &BundleEnv) -> Result<(), String> {
    for (key, value) in env {
        if !allowed_bundle_env(key) {
            return Err(format!("Bundle environment name is not permitted: {key}"));
        }
        if let Some(v) = value {
            if v.contains('\0') {
                return Err(format!(
                    "Bundle environment value for {key} must be a string without NUL or null"
                ));
            }
        }
    }
    Ok(())
}

fn bundle_env_html(env: Option<&BundleEnv>) -> Result<Vec<String>, String> {
    let env = match env {
        Some(e) if !e.is_empty() => e,
        _ => return Ok(Vec::new()),
    };
    validate_bundle_env(env)?;
    let mut out = vec![
        "<h2>Bundle environment</h2>".to_string(),
        "<p>Explicit non-secret desktop bundle overrides only. Runtime values override defaults; Unset always removes the variable. String values use JSON notation.</p>".to_string(),
    ];
    let rows: Vec<Vec<String>> = env
        .iter()
        .map(|(key, value)| {
            vec![
                format!("<code>{}</code>", html_escape(key)),
                match value {
                    None => "Unset".to_string(),
                    Some(v) => format!("<code>{}</code>", html_escape(&json_encode_string(v))),
                },
            ]
        })
        .collect();
    out.extend(html_table(&["Variable", "Value / action"], &rows));
    Ok(out)
}

/// `[(platform label, arch label, kind label, full object key)]` for staged commit-claim files.
pub fn commit_claim_rows(names: &[String]) -> Vec<(String, String, String, String)> {
    let defs = commit_claim_defs();
    let compiled: Vec<(String, String, String, Regex)> = defs
        .into_iter()
        .map(|(p, a, k, pat)| {
            (
                p.to_string(),
                a.to_string(),
                k.to_string(),
                Regex::new(pat).expect("commit claim re"),
            )
        })
        .collect();
    let mut rows = Vec::new();
    for (platform, arch, kind, re) in &compiled {
        let mut matched: Vec<&String> = names
            .iter()
            .filter(|k| re.is_match(basename_of(k)))
            .collect();
        matched.sort();
        for key in matched {
            rows.push((
                platform.clone(),
                arch.clone(),
                kind.clone(),
                key.clone(),
            ));
        }
    }
    rows
}

/// The tag/channel page: the release-body download table as HTML.
#[allow(clippy::too_many_arguments)]
pub fn render_page(
    tag: &str,
    assets_by_app: &AssetsByApp,
    base_url: &str,
    incomplete_jobs: &[String],
    run_url: Option<&str>,
    repo: &str,
    smoke_results: Option<&SmokeResults>,
    commit: Option<&str>,
    bundle_env: Option<&BundleEnv>,
    commit_files: Option<&[String]>,
    windows_autoupdate_verified: bool,
) -> Result<String, String> {
    let commit_page = is_commit_tag(tag);
    let mut body: Vec<String> = Vec::new();
    if commit_page {
        let commit = match commit {
            Some(c) if is_full_sha(c) => c,
            _ => {
                return Err("A commit build page needs its exact source commit".to_string());
            }
        };
        let commit_url = format!(
            "https://github.com/{}/commit/{commit}",
            percent_encode(repo, true)
        );
        body.push("<h1>Hermes Desktop commit build</h1>".to_string());
        body.push(format!(
            "<p>Commit build <code>{}</code> of {}<code>{}</code></a>. It updates nothing: no release, channel, feed or Store listing. Only objects this build actually staged in the bucket are listed.</p>",
            html_escape(tag),
            html_link(&commit_url),
            commit
        ));
    } else {
        if bundle_env.is_some_and(|e| !e.is_empty()) {
            return Err("Only a commit build page lists bundle defaults".to_string());
        }
        let channel = channel_for_tag(tag)?;
        let tag_url = format!(
            "https://github.com/{}/releases/tag/{}",
            percent_encode(repo, true),
            percent_encode(tag, false)
        );
        body.push(format!("<h1>Hermes Desktop {channel} builds</h1>"));
        body.push(format!(
            "<p>Release {}<code>{}</code></a>. Only objects this release actually staged in the bucket are listed.</p>",
            html_link(&tag_url),
            html_escape(tag)
        ));
    }
    if let Some((version, _)) = parse_attempt_ref(tag) {
        body.push(format!(
            "<p><strong>{}</strong></p>",
            html_escape(&format!(
                "Attempt builds are not upgrade-safe: every attempt of {version} has the same package version, so an installed attempt is not replaced by the published {version}."
            ))
        ));
    }
    if !incomplete_jobs.is_empty() {
        body.push(format!(
            "<p><strong>Build incomplete.</strong> Jobs not successful: {}. The channel page was not advanced.</p>",
            html_escape(&incomplete_jobs.join(", "))
        ));
    }
    if commit_page && commit_files.is_some() {
        let files = commit_files.unwrap_or(&[]);
        let rows = commit_claim_rows(files);
        if rows.is_empty() {
            body.push("<p>No downloadable artifacts were staged for this build.</p>".to_string());
        } else {
            body.push("<h2>Downloads</h2>".to_string());
            let table_rows: Vec<Vec<String>> = rows
                .into_iter()
                .map(|(platform, arch, kind, key)| {
                    vec![
                        html_escape(&platform),
                        html_escape(&arch),
                        format!(
                            "{}{} <code>{}</code></a>",
                            html_link(&public_url_for(base_url, &key)),
                            html_escape(&kind),
                            html_escape(basename_of(&key))
                        ),
                    ]
                })
                .collect();
            body.extend(html_table(
                &["Platform", "Architecture", "Download"],
                &table_rows,
            ));
        }
    } else {
        let sections = table_rows(assets_by_app, windows_autoupdate_verified);
        if sections.is_empty() {
            body.push("<p>No downloadable artifacts were staged for this build.</p>".to_string());
        }
        for (title, rows) in sections {
            body.push(format!("<h2>{}</h2>", html_escape(&title)));
            let table_rows: Vec<Vec<String>> = rows
                .into_iter()
                .map(|(os_name, arch, kind, name)| {
                    vec![
                        html_escape(&os_name),
                        html_escape(&arch),
                        format!(
                            "{}{}</a>",
                            html_link(&public_url_for(base_url, &name)),
                            html_escape(&kind)
                        ),
                    ]
                })
                .collect();
            body.extend(html_table(&["OS", "Architecture", "Download"], &table_rows));
        }
    }
    if !incomplete_jobs.is_empty() {
        if let Some(run) = run_url {
            body.push("<h2>Build diagnostics</h2>".to_string());
            let rows: Vec<Vec<String>> = incomplete_jobs
                .iter()
                .map(|job| {
                    vec![
                        html_escape(job),
                        format!("{}View build run</a>", html_link(run)),
                    ]
                })
                .collect();
            body.extend(html_table(&["Job", "Diagnostics"], &rows));
        }
    }
    body.extend(smoke_html(smoke_results));
    body.extend(bundle_env_html(bundle_env)?);
    let title = if commit_page {
        "Hermes Desktop commit build".to_string()
    } else {
        format!("Hermes Desktop {} builds", channel_for_tag(tag)?)
    };
    Ok(html_page(&title, tag, &body))
}

/// Render a channel downloads page purely from receipt-backed candidate manifest files.
pub fn render_channel_page_from_manifest(
    manifest: &ChannelManifest,
    base_url: &str,
    repo: &str,
    windows_autoupdate_verified: bool,
) -> Result<String, String> {
    let version = release_version(&manifest.tag)
        .ok_or_else(|| format!("Not a release tag: '{}'", manifest.tag))?;
    let names: Vec<String> = manifest
        .file_paths
        .iter()
        .map(|p| staging_key_for(&manifest.archive, p))
        .collect();
    let filtered = filter_names_for_version(&names, &version);
    let assets = parse_assets(&filtered);
    if table_rows(&assets, false).is_empty() {
        return Err(format!(
            "No downloadable desktop artifacts in candidate manifest for {}",
            manifest.tag
        ));
    }
    render_page(
        &manifest.tag,
        &assets,
        base_url,
        &[],
        None,
        repo,
        manifest.smoke_results.as_ref(),
        None,
        None,
        None,
        windows_autoupdate_verified,
    )
}

/// The release tag or commit a page in the bucket describes.
pub fn recorded_build(page: Option<&str>) -> Option<String> {
    let text = page?;
    let start = text.find(BUILD_META_PREFIX)?;
    let rest = &text[start + BUILD_META_PREFIX.len()..];
    let end = rest.find('"')?;
    let value = &rest[..end];
    if value.is_empty() {
        None
    } else {
        Some(value.to_string())
    }
}

/// Whether `tag` may replace the channel page without regressing a newer release.
pub fn supersedes(existing_page: Option<&str>, tag: &str) -> bool {
    let recorded = match recorded_build(existing_page) {
        Some(r) => r,
        None => return true,
    };
    let recorded_stamp = published_canary_timestamp(&recorded);
    let tag_stamp = canary_timestamp(tag);
    if recorded_stamp.is_some() != tag_stamp.is_some() {
        return false;
    }
    if let Some(stamp) = tag_stamp {
        let recorded_stamp = recorded_stamp.unwrap_or_default();
        return recorded_stamp <= stamp;
    }
    match semver_compare(stripped_v(&recorded), stripped_v(tag)) {
        Ok(ord) => ord <= 0,
        Err(_) => true,
    }
}
