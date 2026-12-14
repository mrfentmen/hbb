//! The `uap13:AutoUpdate` facts of single-architecture `.msixbundle` files.
//!
//! PARITY: `scripts/bundles/msix_autoupdate.py` @ `a6d60ed` (whole module).
//!
//! The Windows bundle job records these facts from the signed bundles it just
//! built ([`record`]) and stages them as `windows-autoupdate.json`; candidate
//! assembly judges them ([`attested`]) against the release feed and bundle
//! URLs once their digests match the bundles' receipts, and promotion gates on
//! a reviewed VM proof ([`has_verified_windows_autoupdate`]).
//!
//! DOCUMENTED DIVERGENCES:
//! - `VM_PROOFS_PATH` (a `__file__` sibling in Python) has no meaning in a
//!   compiled crate. [`VM_PROOFS_FILENAME`] names the sibling file and
//!   [`load_vm_proofs`] takes an explicit path; callers pass the registry
//!   they loaded (or `None`, which fails closed, mirroring `proofs=None`).
//!   The `proofs=_UNSET` "load the default file" sentinel has no Rust
//!   equivalent: there is no implicit file read.
//! - `channel_for_tag` raises `ValueError` on commit builds upstream; here it
//!   returns `None` ([`channel_for_tag`]). Every other tag maps exactly as
//!   upstream (canary shape → `"canary"`, anything else → `"stable"`).
//! - Python `str.casefold` in OPC member comparison is `str::to_lowercase`
//!   here; MSIX member names are ASCII, where the two agree.
//! - `main()` (the `record` CLI glue) is not ported: this crate ships a
//!   library, and [`record`] is the entry point the bundle job calls.
//! - `schema == 1` is an integer comparison; the pathological Python
//!   `True == 1` verdict is not honored.

use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};

use once_cell::sync::Lazy;
use regex::Regex;
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

/// Exact XML namespace the `uap13` prefix must be bound to.
pub const UAP13_XMLNS: &str = "http://schemas.microsoft.com/appx/manifest/uap/windows10/13";
/// XML namespace of the embedded AppInstaller descriptor.
pub const APPINSTALLER_XMLNS: &str = "http://schemas.microsoft.com/appx/appinstaller/2017/2";
/// Verdict file [`record`] writes beside the per-arch bundles.
pub const VERDICT_NAME: &str = "windows-autoupdate.json";
/// File name (not path) of the reviewed VM-verification registry.
pub const VM_PROOFS_FILENAME: &str = "windows_vm_proofs.json";
/// Architectures a release directory must hold exactly one bundle each of.
pub const ARCHES: [&str; 2] = ["x64", "arm64"];

const VERSION_CORE: &str = r"(?:0|[1-9]\d{0,2})\.(?:0|[1-9]\d*)\.(?:0|[1-9]\d*)";

static CANARY_TAG_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(&format!(
        r"^canary\.(?P<stamp>20\d{{6}}T\d{{6}}Z)-v(?P<core>{VERSION_CORE})$"
    ))
    .expect("canary tag regex")
});
static COMMIT_TAG_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(&format!(
        r"^commit\.(?P<stamp>20\d{{6}}T\d{{6}}Z)-v(?P<core>{VERSION_CORE})$"
    ))
    .expect("commit tag regex")
});

/// True for a canonical canary claim tag (`canary.<stamp>-vX.Y.Z`).
pub fn is_canary_tag(tag: &str) -> bool {
    CANARY_TAG_RE.is_match(tag.trim())
}

/// True for a canonical commit-build claim tag (`commit.<stamp>-vX.Y.Z`).
pub fn is_commit_tag(tag: &str) -> bool {
    COMMIT_TAG_RE.is_match(tag.trim())
}

/// Release channel encoded by a canonical tag, or `None` for commit builds
/// (upstream raises `ValueError` there; commit builds publish to no channel).
pub fn channel_for_tag(tag: &str) -> Option<&'static str> {
    let tag = tag.trim();
    if COMMIT_TAG_RE.is_match(tag) {
        return None;
    }
    if CANARY_TAG_RE.is_match(tag) {
        Some("canary")
    } else {
        Some("stable")
    }
}

/// Scan the root start tag for `xmlns:<prefix>="<UAP13_XMLNS>"` declarations.
///
/// Mirrors the `iterparse` `start-ns` collection before the root `start`
/// event: only declarations on the root element itself count, and the default
/// namespace (no prefix) never counts.
fn root_uap13_prefixes(xml: &str) -> Vec<String> {
    let bytes = xml.as_bytes();
    let mut i = 0usize;
    let mut tag: Option<&str> = None;
    while i < bytes.len() {
        if bytes[i] != b'<' {
            i += 1;
            continue;
        }
        let rest = &bytes[i..];
        if rest.starts_with(b"<?") {
            match find_bytes(rest, b"?>") {
                Some(end) => {
                    i += end + 2;
                    continue;
                }
                None => break,
            }
        }
        if rest.starts_with(b"<!--") {
            match find_bytes(rest, b"-->") {
                Some(end) => {
                    i += end + 3;
                    continue;
                }
                None => break,
            }
        }
        if rest.starts_with(b"<!") {
            match tag_end_len_bytes(rest) {
                Some(len) => {
                    i += len;
                    continue;
                }
                None => break,
            }
        }
        match tag_end_len_bytes(rest) {
            Some(len) => {
                // `len` ends just past ASCII `>`, so the slice is a `str` boundary.
                tag = Some(&xml[i..i + len]);
                break;
            }
            None => break,
        }
    }
    let tag = match tag {
        Some(tag) => tag,
        None => return Vec::new(),
    };
    // Collect `xmlns:prefix="uri"` pairs outside quoted attribute values.
    let mut prefixes = Vec::new();
    let tag_bytes = tag.as_bytes();
    let mut k = 0usize;
    let mut in_quote: Option<u8> = None;
    while k < tag_bytes.len() {
        let byte = tag_bytes[k];
        if let Some(quote) = in_quote {
            if byte == quote {
                in_quote = None;
            }
            k += 1;
            continue;
        }
        if byte == b'\'' || byte == b'"' {
            in_quote = Some(byte);
            k += 1;
            continue;
        }
        if tag_bytes[k..].starts_with(b"xmlns:") {
            let mut end = k + "xmlns:".len();
            while end < tag_bytes.len() && is_prefix_char(tag_bytes[end]) {
                end += 1;
            }
            let prefix = &tag[k + "xmlns:".len()..end];
            let mut value_start = end;
            while value_start < tag_bytes.len() && tag_bytes[value_start].is_ascii_whitespace() {
                value_start += 1;
            }
            if !prefix.is_empty()
                && value_start < tag_bytes.len()
                && tag_bytes[value_start] == b'='
            {
                value_start += 1;
                while value_start < tag_bytes.len()
                    && tag_bytes[value_start].is_ascii_whitespace()
                {
                    value_start += 1;
                }
                if value_start < tag_bytes.len()
                    && (tag_bytes[value_start] == b'"' || tag_bytes[value_start] == b'\'')
                {
                    let quote = tag_bytes[value_start];
                    let mut value_end = value_start + 1;
                    while value_end < tag_bytes.len() && tag_bytes[value_end] != quote {
                        value_end += 1;
                    }
                    if value_end < tag_bytes.len()
                        && &tag[value_start + 1..value_end] == UAP13_XMLNS
                    {
                        prefixes.push(prefix.to_string());
                    }
                    k = value_end + 1;
                    continue;
                }
            }
            k = end;
            continue;
        }
        k += 1;
    }
    prefixes
}

fn is_prefix_char(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-' || byte == b'.'
}

fn find_bytes(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

/// Length (including the closing `>`) of the tag `s` starts with, respecting
/// quoted attribute values. `s` must start with `<`.
fn tag_end_len_bytes(s: &[u8]) -> Option<usize> {
    let mut in_quote: Option<u8> = None;
    let mut k = 1usize;
    while k < s.len() {
        let byte = s[k];
        if let Some(quote) = in_quote {
            if byte == quote {
                in_quote = None;
            }
        } else if byte == b'\'' || byte == b'"' {
            in_quote = Some(byte);
        } else if byte == b'>' {
            return Some(k + 1);
        }
        k += 1;
    }
    None
}

/// The embedded AppInstaller `File` path from an MSIX `AppxManifest.xml`,
/// only when `uap13` uses the exact Windows 10/13 XML namespace AND its
/// declared XML prefix appears as a whitespace-delimited token in
/// `<Package IgnorableNamespaces=...>`.
pub fn extract_uap13_appinstaller_path(appx_bytes: &[u8]) -> Option<String> {
    let xml = std::str::from_utf8(appx_bytes).ok()?;
    let prefixes = root_uap13_prefixes(xml);
    if prefixes.is_empty() {
        return None;
    }
    let doc = roxmltree::Document::parse(xml).ok()?;
    let root = doc.root_element();
    let ignorable = root.attribute("IgnorableNamespaces").unwrap_or("");
    let tokens: Vec<&str> = ignorable.split_whitespace().collect();
    if !prefixes
        .iter()
        .any(|prefix| tokens.contains(&prefix.as_str()))
    {
        return None;
    }
    let properties = root
        .children()
        .find(|node| node.is_element() && node.tag_name().name() == "Properties")?;
    let auto_update = properties.children().find(|node| {
        node.is_element()
            && node.tag_name().name() == "AutoUpdate"
            && node.tag_name().namespace() == Some(UAP13_XMLNS)
    })?;
    let app_installer = auto_update.children().find(|node| {
        node.is_element()
            && node.tag_name().name() == "AppInstaller"
            && node.tag_name().namespace() == Some(UAP13_XMLNS)
    })?;
    let file = app_installer.attribute("File").unwrap_or("");
    let normalized = file.replace('\\', "/");
    let stripped = normalized.trim_start_matches('/').to_string();
    if stripped.is_empty() {
        return None;
    }
    Some(stripped)
}

/// Percent-decode (`%2B` → `+`, …) like `urllib.parse.unquote`, lossy on
/// invalid UTF-8 exactly as its `errors="replace"` default.
fn percent_decode(name: &str) -> String {
    let bytes = name.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() + 1 {
            let hex = &bytes[i + 1..(i + 3).min(bytes.len())];
            if hex.len() == 2 && hex.iter().all(|byte| byte.is_ascii_hexdigit()) {
                let value = u8::from_str_radix(std::str::from_utf8(hex).unwrap_or(""), 16)
                    .unwrap_or(0);
                out.push(value);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn normalize_opc_name(name: &str) -> String {
    name.replace('\\', "/")
        .trim_start_matches('/')
        .to_string()
}

/// Resolve a manifest-declared OPC part name to the single ZIP member it
/// names. MakeAppx percent-encodes characters such as `+` (`%2B`) in ZIP
/// member names while keeping literals in the bundle manifests.
pub fn find_opc_zip_member(names: &[String], logical_name: &str) -> Option<String> {
    let target = normalize_opc_name(&percent_decode(logical_name)).to_lowercase();
    let mut hits = Vec::new();
    for name in names {
        let candidate = normalize_opc_name(&percent_decode(name)).to_lowercase();
        if candidate == target {
            hits.push(name.clone());
        }
    }
    if hits.len() == 1 {
        Some(hits.remove(0))
    } else {
        None
    }
}

/// MakeAppx stores or deflates every part, so a part in any other codec is
/// malformed, not one to decode.
pub fn makeappx_codecs_only<R: Read + std::io::Seek>(
    archive: &mut zip::ZipArchive<R>,
) -> bool {
    for index in 0..archive.len() {
        let Ok(file) = archive.by_index(index) else {
            return false;
        };
        if file.compression() != zip::CompressionMethod::Stored
            && file.compression() != zip::CompressionMethod::Deflated
        {
            return false;
        }
    }
    true
}

fn zip_member_names<R: Read + std::io::Seek>(archive: &zip::ZipArchive<R>) -> Vec<String> {
    archive.file_names().map(|name| name.to_owned()).collect()
}

fn zip_member_bytes<R: Read + std::io::Seek>(
    archive: &mut zip::ZipArchive<R>,
    name: &str,
) -> Option<Vec<u8>> {
    let mut file = archive.by_name(name).ok()?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).ok()?;
    Some(bytes)
}

fn identity_of(element: roxmltree::Node<'_, '_>) -> Value {
    serde_json::json!({
        "name": element.attribute("Name"),
        "publisher": element.attribute("Publisher"),
        "version": element.attribute("Version"),
    })
}

/// The bundle's identity, the architecture of its one application package and
/// the App Installer descriptor that package embeds; `None` when the bundle
/// is unreadable or embeds no ignorable `uap13:AutoUpdate`.
pub fn read(bundle: &Path) -> Option<Value> {
    let file = std::fs::File::open(bundle).ok()?;
    let mut outer = zip::ZipArchive::new(std::io::BufReader::new(file)).ok()?;
    if !makeappx_codecs_only(&mut outer) {
        return None;
    }
    let manifest_bytes = zip_member_bytes(&mut outer, "AppxMetadata/AppxBundleManifest.xml")?;
    let manifest_text = String::from_utf8(manifest_bytes).ok()?;
    let manifest_doc = roxmltree::Document::parse(&manifest_text).ok()?;
    let manifest_root = manifest_doc.root_element();
    let identity = manifest_root
        .children()
        .find(|node| node.is_element() && node.tag_name().name() == "Identity")?;
    let packages = manifest_root.children().find(|node| {
        node.is_element() && node.tag_name().name() == "Packages"
    })?;
    let application: Vec<roxmltree::Node<'_, '_>> = packages
        .children()
        .filter(|node| {
            node.is_element()
                && node.tag_name().name() == "Package"
                && node.attribute("Type") == Some("application")
        })
        .collect();
    if application.len() != 1 {
        return None;
    }
    let inner_logical = application[0].attribute("FileName")?;
    let outer_names = zip_member_names(&outer);
    let inner_name = find_opc_zip_member(&outer_names, inner_logical)?;
    let inner_bytes = zip_member_bytes(&mut outer, &inner_name)?;
    let mut inner = zip::ZipArchive::new(std::io::Cursor::new(inner_bytes)).ok()?;
    if !makeappx_codecs_only(&mut inner) {
        return None;
    }
    let appx_bytes = zip_member_bytes(&mut inner, "AppxManifest.xml")?;
    let ai_logical = extract_uap13_appinstaller_path(&appx_bytes)?;
    let inner_names = zip_member_names(&inner);
    let ai_member = find_opc_zip_member(&inner_names, &ai_logical)?;
    let descriptor_bytes = zip_member_bytes(&mut inner, &ai_member)?;
    let descriptor_text = String::from_utf8(descriptor_bytes).ok()?;
    let descriptor_doc = roxmltree::Document::parse(&descriptor_text).ok()?;
    let descriptor = descriptor_doc.root_element();
    if descriptor.tag_name().name() != "AppInstaller"
        || descriptor.tag_name().namespace() != Some(APPINSTALLER_XMLNS)
    {
        return None;
    }
    let main_bundle = descriptor.children().find(|node| {
        node.is_element()
            && node.tag_name().name() == "MainBundle"
            && node.tag_name().namespace() == Some(APPINSTALLER_XMLNS)
    });
    let on_launch = descriptor
        .children()
        .find(|node| {
            node.is_element()
                && node.tag_name().name() == "UpdateSettings"
                && node.tag_name().namespace() == Some(APPINSTALLER_XMLNS)
        })
        .and_then(|settings| {
            settings.children().find(|node| {
                node.is_element()
                    && node.tag_name().name() == "OnLaunch"
                    && node.tag_name().namespace() == Some(APPINSTALLER_XMLNS)
            })
        })
        .is_some();
    // Keys in alphabetical order to match `json.dumps(sort_keys=True)`.
    let main_bundle_value = match main_bundle {
        Some(bundle) => {
            let mut map = Map::new();
            map.insert(
                "name".to_string(),
                bundle.attribute("Name").into(),
            );
            map.insert(
                "publisher".to_string(),
                bundle.attribute("Publisher").into(),
            );
            map.insert("uri".to_string(), bundle.attribute("Uri").into());
            map.insert(
                "version".to_string(),
                bundle.attribute("Version").into(),
            );
            Value::Object(map)
        }
        None => Value::Null,
    };
    let mut feed = Map::new();
    feed.insert("mainBundle".to_string(), main_bundle_value);
    feed.insert("onLaunch".to_string(), Value::Bool(on_launch));
    feed.insert("uri".to_string(), descriptor.attribute("Uri").into());
    feed.insert("version".to_string(), descriptor.attribute("Version").into());
    let mut facts = Map::new();
    facts.insert(
        "arch".to_string(),
        application[0].attribute("Architecture").into(),
    );
    facts.insert("feed".to_string(), Value::Object(feed));
    facts.insert("identity".to_string(), identity_of(identity));
    Some(Value::Object(facts))
}

/// True iff *facts* ([`read`]'s answer, possibly after a JSON round trip)
/// describe a bundle of this identity and architecture whose embedded
/// descriptor names exactly *expected_feed_uri* and *expected_bundle_uri* and
/// checks on launch.
#[allow(clippy::too_many_arguments)]
pub fn carries(
    facts: &Value,
    expected_feed_uri: &str,
    expected_bundle_uri: &str,
    expected_identity: &str,
    expected_publisher: &str,
    expected_version: &str,
    expected_arch: &str,
) -> bool {
    let mut identity = Map::new();
    identity.insert("name".to_string(), Value::String(expected_identity.to_string()));
    identity.insert(
        "publisher".to_string(),
        Value::String(expected_publisher.to_string()),
    );
    identity.insert(
        "version".to_string(),
        Value::String(expected_version.to_string()),
    );
    let mut main_bundle = Map::new();
    main_bundle.insert(
        "name".to_string(),
        Value::String(expected_identity.to_string()),
    );
    main_bundle.insert(
        "publisher".to_string(),
        Value::String(expected_publisher.to_string()),
    );
    main_bundle.insert(
        "uri".to_string(),
        Value::String(expected_bundle_uri.to_string()),
    );
    main_bundle.insert(
        "version".to_string(),
        Value::String(expected_version.to_string()),
    );
    let mut feed = Map::new();
    feed.insert("mainBundle".to_string(), Value::Object(main_bundle));
    feed.insert("onLaunch".to_string(), Value::Bool(true));
    feed.insert("uri".to_string(), Value::String(expected_feed_uri.to_string()));
    feed.insert(
        "version".to_string(),
        Value::String(expected_version.to_string()),
    );
    let mut expected = Map::new();
    expected.insert("arch".to_string(), Value::String(expected_arch.to_string()));
    expected.insert("feed".to_string(), Value::Object(feed));
    expected.insert("identity".to_string(), Value::Object(identity));
    *facts == Value::Object(expected)
}

/// True iff *verdict* ([`record`]'s file) holds facts for the *arch* bundle
/// whose digest is *sha256*, the one its receipt binds, and those facts
/// satisfy [`carries`] for the expected values.
#[allow(clippy::too_many_arguments)]
pub fn attested(
    verdict: &Value,
    arch: &str,
    sha256: &str,
    expected_feed_uri: &str,
    expected_bundle_uri: &str,
    expected_identity: &str,
    expected_publisher: &str,
    expected_version: &str,
) -> bool {
    let bundles = match verdict.get("schema").and_then(|value| value.as_i64()) {
        Some(1) => match verdict.get("bundles").and_then(|value| value.as_object()) {
            Some(bundles) => bundles,
            None => return false,
        },
        _ => return false,
    };
    let entry = match bundles.get(arch).and_then(|value| value.as_object()) {
        Some(entry) => entry,
        None => return false,
    };
    if entry.get("sha256").and_then(|value| value.as_str()) != Some(sha256) {
        return false;
    }
    carries(
        entry.get("facts").unwrap_or(&Value::Null),
        expected_feed_uri,
        expected_bundle_uri,
        expected_identity,
        expected_publisher,
        expected_version,
        arch,
    )
}

/// A 64-character lowercase hex digest, mirroring `hashlib.hexdigest()`.
pub fn is_sha256(value: &Value) -> bool {
    match value.as_str() {
        Some(text) => {
            text.len() == 64
                && text
                    .bytes()
                    .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
        }
        None => false,
    }
}

/// At least one reviewed `verifiedOn` label per architecture.
pub fn proof_covers_both_arches(verified_on: &Value) -> bool {
    let items = match verified_on.as_array() {
        Some(items) => items,
        None => return false,
    };
    let labels: Vec<&str> = items
        .iter()
        .filter_map(|item| item.as_str())
        .filter(|label| !label.trim().is_empty())
        .collect();
    labels.iter().any(|label| label.ends_with("-x64"))
        && labels.iter().any(|label| label.ends_with("-arm64"))
}

/// Load the reviewed VM-verification registry; unreadable or invalid JSON
/// fails closed as `None`.
pub fn load_vm_proofs(path: &Path) -> Option<Value> {
    let bytes = std::fs::read(path).ok()?;
    let bytes: &[u8] = match bytes.strip_prefix(&[0xef, 0xbb, 0xbf]) {
        Some(stripped) => stripped,
        None => &bytes,
    };
    let text = std::str::from_utf8(bytes).ok()?;
    let parsed: Value = serde_json::from_str(text).ok()?;
    if parsed.is_object() {
        Some(parsed)
    } else {
        None
    }
}

/// The single receipted `-win-<arch>.msixbundle` digest per architecture, or
/// `None` when the manifest's files do not bind exactly one bundle each.
pub fn receipt_arch_digests(manifest: &Value) -> Option<BTreeMap<String, String>> {
    receipt_digests_from_files(manifest.get("files")?)
}

fn receipt_digests_from_files(files: &Value) -> Option<BTreeMap<String, String>> {
    let files = files.as_array()?;
    let mut found: BTreeMap<String, Vec<String>> = ARCHES
        .iter()
        .map(|arch| (arch.to_string(), Vec::new()))
        .collect();
    for item in files {
        let entry = match item.as_object() {
            Some(entry) => entry,
            None => continue,
        };
        let name = match entry.get("path").and_then(|value| value.as_str()) {
            Some(name) => name,
            None => continue,
        };
        if name.starts_with("Store-") || name.starts_with("HermesLight-") {
            continue;
        }
        let sha = match entry.get("sha256") {
            Some(sha) if is_sha256(sha) => sha.as_str().unwrap_or("").to_string(),
            _ => continue,
        };
        for arch in ARCHES {
            if name.ends_with(&format!("-win-{arch}.msixbundle")) {
                if let Some(digests) = found.get_mut(arch) {
                    digests.push(sha.clone());
                }
            }
        }
    }
    if found.values().any(|digests| digests.len() != 1) {
        return None;
    }
    Some(
        found
            .into_iter()
            .map(|(arch, mut digests)| (arch, digests.remove(0)))
            .collect(),
    )
}

/// True iff *manifest* carries valid `windowsAutoUpdate` metadata whose exact
/// `(channel, version, x64 sha256, arm64 sha256)` matches both its own
/// receipted packages/files AND a reviewed VM proof covering both
/// architectures.
///
/// Any later candidate with valid XML and a new digest that lacks a matching
/// reviewed VM entry returns `False` (fail closed), keeping manual download
/// labels and leaving primary aliases unadvanced.
pub fn has_verified_windows_autoupdate(
    manifest: &Value,
    proofs: Option<&Value>,
) -> bool {
    let manifest = match manifest.as_object() {
        Some(manifest) => manifest,
        None => return false,
    };
    let tag = match manifest.get("tag").and_then(|value| value.as_str()) {
        Some(tag) if !tag.is_empty() => tag,
        _ => return false,
    };
    if is_commit_tag(tag) {
        return false;
    }
    let channel = match channel_for_tag(tag) {
        Some(channel) => channel,
        None => return false,
    };
    if channel != "stable" && channel != "canary" {
        return false;
    }
    let record = match manifest
        .get("windowsAutoUpdate")
        .and_then(|value| value.as_object())
    {
        Some(record) => record,
        None => return false,
    };
    if record.get("channel").and_then(|value| value.as_str()) != Some(channel) {
        return false;
    }
    let version = match record.get("version").and_then(|value| value.as_str()) {
        Some(version) if !version.is_empty() => version,
        _ => return false,
    };
    let digests = match record.get("digests").and_then(|value| value.as_object()) {
        Some(digests) => digests,
        None => return false,
    };
    if digests.len() != ARCHES.len()
        || !ARCHES
            .iter()
            .all(|arch| digests.contains_key(*arch))
    {
        return false;
    }
    if !ARCHES.iter().all(|arch| {
        digests
            .get(*arch)
            .map(is_sha256)
            .unwrap_or(false)
    }) {
        return false;
    }
    let packages = match manifest.get("packages").and_then(|value| value.as_array()) {
        Some(packages) => packages,
        None => return false,
    };
    let mut windows: BTreeMap<&str, &Map<String, Value>> = BTreeMap::new();
    for row in packages {
        let Some(row) = row.as_object() else {
            continue;
        };
        if row.get("platform").and_then(|value| value.as_str()) != Some("windows") {
            continue;
        }
        if let Some(arch) = row.get("arch").and_then(|value| value.as_str()) {
            windows.insert(arch, row);
        }
    }
    if windows.len() != ARCHES.len()
        || !ARCHES.iter().all(|arch| windows.contains_key(*arch))
    {
        return false;
    }
    if windows.values().any(|row| {
        row.get("version").and_then(|value| value.as_str()) != Some(version)
    }) {
        return false;
    }
    let receipt = match manifest
        .get("files")
        .and_then(receipt_digests_from_files)
    {
        Some(receipt) => receipt,
        None => return false,
    };
    for arch in ARCHES {
        let receipted = receipt.get(arch).map(String::as_str);
        let recorded = digests.get(arch).and_then(|value| value.as_str());
        if receipted.is_none() || receipted != recorded {
            return false;
        }
    }
    let proofs = match proofs {
        Some(proofs) => proofs,
        None => return false,
    };
    let registry = match proofs.as_object() {
        Some(registry) => registry,
        None => return false,
    };
    if registry.get("schema").and_then(|value| value.as_i64()) != Some(1) {
        return false;
    }
    let entries = match registry.get("proofs").and_then(|value| value.as_array()) {
        Some(entries) => entries,
        None => return false,
    };
    entries.iter().any(|entry| {
        let Some(entry) = entry.as_object() else {
            return false;
        };
        if entry.get("channel").and_then(|value| value.as_str()) != Some(channel) {
            return false;
        }
        if entry.get("version").and_then(|value| value.as_str()) != Some(version) {
            return false;
        }
        let Some(entry_digests) = entry.get("digests").and_then(|value| value.as_object())
        else {
            return false;
        };
        if entry_digests != digests {
            return false;
        }
        proof_covers_both_arches(entry.get("verifiedOn").unwrap_or(&Value::Null))
    })
}

fn sha256_file_hex(path: &Path) -> Option<String> {
    let mut file = std::fs::File::open(path).ok()?;
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 65536];
    loop {
        let read = file.read(&mut buffer).ok()?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(64);
    for byte in digest {
        hex.push_str(&format!("{byte:02x}"));
    }
    Some(hex)
}

/// Write `windows-autoupdate.json` beside the per-arch bundles: each one's
/// file name, sha256 and facts.
///
/// Nothing is written unless *release_dir* holds exactly one bundle per
/// architecture, so a universal-only or Store-only build stages no verdict.
pub fn record(release_dir: &Path) -> Option<Value> {
    let mut bundles = BTreeMap::new();
    for arch in ARCHES {
        let suffix = format!("-win-{arch}.msixbundle");
        let mut found: Vec<PathBuf> = Vec::new();
        let entries = std::fs::read_dir(release_dir).ok()?;
        for entry in entries {
            let entry = entry.ok()?;
            let matches = entry
                .file_name()
                .to_str()
                .map(|name| name.ends_with(suffix.as_str()))
                .unwrap_or(false);
            if matches {
                found.push(entry.path());
            }
        }
        if found.len() != 1 {
            return None;
        }
        let digest = sha256_file_hex(&found[0])?;
        let facts = read(&found[0]).unwrap_or(Value::Null);
        let name = found[0].file_name()?.to_str()?.to_string();
        // Keys in alphabetical order to match `json.dumps(sort_keys=True)`.
        let mut entry = Map::new();
        entry.insert("facts".to_string(), facts);
        entry.insert("path".to_string(), Value::String(name));
        entry.insert("sha256".to_string(), Value::String(digest));
        bundles.insert(arch.to_string(), Value::Object(entry));
    }
    let mut verdict = Map::new();
    verdict.insert("bundles".to_string(), Value::Object(bundles));
    verdict.insert("schema".to_string(), Value::Number(1.into()));
    let verdict = Value::Object(verdict);
    let text = serde_json::to_string_pretty(&verdict).ok()? + "\n";
    std::fs::write(release_dir.join(VERDICT_NAME), text).ok()?;
    Some(verdict)
}
