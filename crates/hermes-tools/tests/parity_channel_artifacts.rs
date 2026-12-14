//! Parity tests for `scripts/bundles/channel_artifacts.py` @ `a6d60ed`.
//!
//! Upstream has no direct test for this module; its observable contract is the
//! `assemble` flow: every native target required, Windows identity match,
//! receipt-bound artifact selection, macOS feed-leg digests versus on-disk
//! sha512s, policy derivation, `validate_manifest` acceptance, and the two
//! neutral stable feeds written to disk. Real temp dirs, real zip bundles, and
//! real sha512 digests are used; nothing is mocked.

use std::io::Write;
use std::path::Path;

use hermes_tools::channel_artifacts::{
    artifact_key, assemble, build_prefix, canonical_json, is_canary_tag, public_base,
    require_sha256, select_windows_bundles, single, validate_identity, validate_manifest,
    validate_name, validate_repository, validate_windows_arch_bundle, validate_windows_bundle,
    write_appinstaller, ChannelError, MANIFEST_TARGETS,
};
use serde_json::{json, Value};

const BUILD_ID: &str = "0123456789abcdef0123456789abcdef";
const SHA256_EMPTY: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
const BUNDLE: &str = "Example-1.2.3-win.msixbundle";
const MAC_ZIP: &str = "Example-1.2.3-macos-arm64.zip";
const MAC_DMG: &str = "Example-1.2.3-macos-arm64.dmg";

fn prefix() -> String {
    format!("releases/channel-builds/{BUILD_ID}/")
}

fn test_request() -> Value {
    json!({
        "schema": 1,
        "buildId": BUILD_ID,
        "channel": "preview-test",
        "repository": "ExampleOrg/example-repo",
        "version": "1.2.3",
        "windowsVersion": "1.2.3.0",
        "publicBase": "https://example.com",
        "identity": {
            "token": "0123456789abcdef",
            "displayName": "Hermes",
            "appNamePascal": "Hermes",
            "artifactNamePascal": "Hermes",
            "appId": "com.example.hermes",
            "msixAppIdWithOrg": "Example.Hermes",
            "cliName": "hermes",
            "windowsExecutableName": "Hermes"
        }
    })
}

fn receipt(size: u64) -> Value {
    json!({"sha256": SHA256_EMPTY, "size": size})
}

fn test_native() -> Value {
    let mut files = serde_json::Map::new();
    files.insert(BUNDLE.to_string(), receipt(100));
    files.insert(MAC_ZIP.to_string(), receipt(10));
    files.insert(format!("{MAC_ZIP}.blockmap"), receipt(3));
    files.insert(MAC_DMG.to_string(), receipt(20));
    files.insert(format!("{MAC_DMG}.blockmap"), receipt(4));
    files.insert("arm64-1.2.3-mac.yml".to_string(), receipt(9));
    let mut native = serde_json::Map::new();
    native.insert("files".to_string(), Value::Object(files));
    native.insert(
        "packages".to_string(),
        json!([
            {
                "platform": "macos",
                "arch": "arm64",
                "filename": MAC_ZIP,
                "identity": "com.example.hermes",
                "version": "1.2.3",
                "teamId": "ABCDEF1234",
            },
            {
                "platform": "windows",
                "arch": "arm64",
                "identity": "Example.Hermes",
                "publisher": "CN=Example",
                "version": "1.2.3.0",
                "applicationId": "Hermes",
            },
            {
                "platform": "windows",
                "arch": "x64",
                "identity": "Example.Hermes",
                "publisher": "CN=Example",
                "version": "1.2.3.0",
                "applicationId": "Hermes",
            },
        ]),
    );
    Value::Object(native)
}

fn windows_rows(native: &Value) -> Vec<Value> {
    native["packages"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| r["platform"] == "windows")
        .cloned()
        .collect()
}

fn leg_yml() -> String {
    let mut out = String::from("version: 1.2.3\nfiles:\n");
    out.push_str(&format!("  - url: {MAC_ZIP}\n    sha512: legzipdigest\n    size: 10\n"));
    out.push_str(&format!("  - url: {MAC_DMG}\n    sha512: legdmgdigest\n    size: 20\n"));
    out
}

fn write_bundle(path: &Path, name: &str, publisher: &str, version: &str, archs: &[&str]) {
    let file = std::fs::File::create(path).unwrap();
    let mut zip = zip::ZipWriter::new(file);
    let options: zip::write::SimpleFileOptions = Default::default();
    zip.start_file("AppxMetadata/AppxBundleManifest.xml", options).unwrap();
    let mut packages = String::new();
    for arch in archs {
        packages.push_str(&format!("<Package Type=\"application\" Architecture=\"{arch}\" />"));
    }
    let xml = format!(
        "<Bundle><Identity Name=\"{name}\" Publisher=\"{publisher}\" Version=\"{version}\" />"
    );
    let xml = format!("{xml}<Packages>{packages}</Packages></Bundle>");
    zip.write_all(xml.as_bytes()).unwrap();
    zip.finish().unwrap();
}

fn err_message<T>(result: Result<T, ChannelError>) -> String {
    result.expect_err("expected ChannelError").message().to_string()
}

// Manifest targets cover macOS arm64 and both Windows architectures.
#[test]
fn manifest_targets_cover_all_native_legs() {
    assert_eq!(MANIFEST_TARGETS, [("macos", "arm64"), ("windows", "arm64"), ("windows", "x64")]);
}

// build_prefix admits the 32-hex build namespace and rejects anything else.
#[test]
fn build_prefix_accepts_32_hex_and_rejects_short() {
    let expect = format!("releases/channel-builds/{BUILD_ID}/");
    assert_eq!(build_prefix(BUILD_ID).unwrap(), expect);
    assert_eq!(err_message(build_prefix("xyz")), "Invalid build ID");
}

// canonical_json sorts keys, compacts, and ends with a newline.
#[test]
fn canonical_json_sorts_keys_with_trailing_newline() {
    let bytes = canonical_json(&json!({"b": 1, "a": [1, 2]}));
    assert_eq!(bytes, b"{\"a\":[1,2],\"b\":1}\n".to_vec());
}

// is_canary_tag only matches the canonical canary shape.
#[test]
fn is_canary_tag_matches_only_canonical_shape() {
    assert!(is_canary_tag(&json!("canary.20260101T000000Z-v1.2.3")));
    assert!(!is_canary_tag(&json!("v1.2.3")));
    assert!(!is_canary_tag(&json!("v1.2.3+canary.20260101T000000Z")));
    assert!(!is_canary_tag(&json!(42)));
}

// single requires exactly one match and renders the found keys.
#[test]
fn single_requires_exactly_one() {
    assert_eq!(single(vec!["a".to_string()]).unwrap(), "a");
    assert_eq!(err_message(single(vec![])), "Expected exactly one artifact, found []");
    assert_eq!(
        err_message(single(vec!["a".to_string(), "b".to_string()])),
        "Expected exactly one artifact, found ['a', 'b']"
    );
}

// Universal-only sets pass through; complete per-arch sets map by arch.
#[test]
fn select_windows_bundles_universal_only_and_per_arch() {
    let (universal, per_arch) = select_windows_bundles([BUNDLE, "other.txt"]).unwrap();
    assert_eq!(universal, BUNDLE);
    assert!(per_arch.is_empty());
    let (universal, per_arch) = select_windows_bundles([
        "Example-1.2.3-win.msixbundle",
        "Example-1.2.3-win-x64.msixbundle",
        "Example-1.2.3-win-arm64.msixbundle",
        "Store-Example.msixbundle",
    ])
    .unwrap();
    assert_eq!(universal, "Example-1.2.3-win.msixbundle");
    assert_eq!(per_arch.get("x64").unwrap(), "Example-1.2.3-win-x64.msixbundle");
    assert_eq!(per_arch.get("arm64").unwrap(), "Example-1.2.3-win-arm64.msixbundle");
}

// Incomplete, unrecognized, and missing universal sets are loud errors.
#[test]
fn select_windows_bundles_rejects_bad_sets() {
    assert_eq!(
        err_message(select_windows_bundles(["a-win.msixbundle", "a-win-x64.msixbundle"])),
        "Incomplete per-arch Windows bundles (expected both x64 and arm64): {'x64': ['a-win-x64.msixbundle'], 'arm64': []}"
    );
    assert_eq!(
        err_message(select_windows_bundles(["a-win.msixbundle"])),
        "Expected one universal bundle, found []"
    );
    assert_eq!(
        err_message(select_windows_bundles(["a-win-Store.msixbundle"])),
        "Unrecognized Windows bundle filename: a-win-Store.msixbundle"
    );
}

// Small matcher spot checks mirror release_channels messages.
#[test]
fn matchers_reject_bad_values() {
    assert_eq!(validate_name(&json!("stable")).unwrap(), "stable");
    assert!(validate_name(&json!("Stable")).is_err());
    assert_eq!(validate_repository(&json!("o/r")).unwrap(), "o/r");
    assert!(validate_repository(&json!("o")).is_err());
    assert!(require_sha256(&json!(SHA256_EMPTY)).is_ok());
    assert!(require_sha256(&json!("xyz")).is_err());
    assert!(artifact_key(&json!("releases/a.json")).is_ok());
    assert!(artifact_key(&json!("other/a.json")).is_err());
    assert_eq!(public_base("https://example.com/").unwrap(), "https://example.com");
    assert!(public_base("https://example.com/a/../b").is_err());
    assert!(validate_identity(&test_request()["identity"]).is_ok());
}

// The universal bundle must match both Windows rows and cover both archs.
#[test]
fn validate_windows_bundle_accepts_matching_universal() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(BUNDLE);
    write_bundle(&path, "Example.Hermes", "CN=Example", "1.2.3.0", &["arm64", "x64"]);
    let windows = windows_rows(&test_native());
    validate_windows_bundle(&path, &windows).unwrap();
    let err = err_message(validate_windows_bundle(&path, &windows[..1]));
    assert_eq!(err, "Windows metadata must include both architectures");
}

// A wrong identity or a single-arch bundle fails loudly.
#[test]
fn validate_windows_bundle_rejects_mismatch() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(BUNDLE);
    write_bundle(&path, "Other.Id", "CN=Example", "1.2.3.0", &["arm64", "x64"]);
    let windows = windows_rows(&test_native());
    let err = err_message(validate_windows_bundle(&path, &windows));
    assert_eq!(err, "Universal bundle identity does not match its packages");
}

// A per-arch bundle must match its row and carry only that architecture.
#[test]
fn validate_windows_arch_bundle_checks_row_and_arch() {
    let dir = tempfile::tempdir().unwrap();
    let windows = windows_rows(&test_native());
    let single = dir.path().join("single.msixbundle");
    write_bundle(&single, "Other.Id", "CN=Example", "1.2.3.0", &["arm64"]);
    let err = err_message(validate_windows_arch_bundle(&single, &windows[0]));
    assert_eq!(err, "Per-arch bundle identity does not match its package");
    write_bundle(&single, "Example.Hermes", "CN=Example", "1.2.3.0", &["arm64"]);
    validate_windows_arch_bundle(&single, &windows[0]).unwrap();
    let err = err_message(validate_windows_arch_bundle(&single, &windows[1]));
    assert_eq!(err, "Per-arch bundle architecture mismatch: expected [x64], found ['arm64']");
}

// write_appinstaller serializes verified facts; pinned feeds carry no settings.
#[test]
fn write_appinstaller_emits_pinned_descriptor() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("win32").join("stable.appinstaller");
    write_appinstaller(
        &out,
        "Example.Hermes",
        "CN=Example",
        "1.2.3.0",
        "https://example.com/self",
        "https://example.com/artifact",
        "pinned",
    )
    .unwrap();
    let text = std::fs::read_to_string(&out).unwrap();
    let doc = roxmltree::Document::parse(&text).unwrap();
    let root = doc.root_element();
    assert_eq!(root.tag_name().name(), "AppInstaller");
    assert_eq!(root.attribute("Uri"), Some("https://example.com/self"));
    assert_eq!(root.attribute("Version"), Some("1.2.3.0"));
    let has_settings = doc
        .descendants()
        .any(|n| n.is_element() && n.tag_name().name() == "UpdateSettings");
    assert!(!has_settings);
    let err = err_message(write_appinstaller(&out, "", "p", "v", "s", "a", "pinned"));
    assert_eq!(
        err,
        "Explicit identity, publisher, version, self URI and artifact URI are required"
    );
    let err = err_message(write_appinstaller(&out, "i", "p", "v", "s", "a", "weekly"));
    assert_eq!(err, "Unknown App Installer update policy");
}

// Receipt-trusted assemble binds legs, validates the manifest, writes feeds.
#[test]
fn assemble_receipt_trusted_writes_neutral_feeds() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(root.join("arm64-1.2.3-mac.yml"), leg_yml()).unwrap();
    let request = test_request();
    let native = test_native();
    let (manifest, paths) = assemble(&request, &native, root, &prefix(), false).unwrap();
    assert_eq!(manifest["schema"], json!(1));
    assert_eq!(manifest["packages"].as_array().unwrap().len(), 3);
    assert!(manifest.get("receiverProtocol").is_none());
    assert_eq!(manifest["packages"][0]["platform"], json!("darwin"));
    assert_eq!(paths.len(), 2);
    assert_eq!(paths[0], root.join("darwin").join("stable-mac.yml"));
    assert_eq!(paths[1], root.join("win32").join("stable.appinstaller"));
    let feed: Value = serde_json::from_slice(&std::fs::read(&paths[0]).unwrap()).unwrap();
    assert_eq!(feed["version"], json!("1.2.3"));
    assert_eq!(feed["files"].as_array().unwrap().len(), 2);
    assert!(feed["path"].as_str().unwrap().ends_with("-arm64.zip"));
    assert_eq!(feed["sha512"], json!("legzipdigest"));
    let expect_key = format!("{p}{MAC_ZIP}", p = prefix());
    assert_eq!(manifest["packages"][0]["artifact"]["key"], json!(expect_key));
    let descriptor = std::fs::read_to_string(&paths[1]).unwrap();
    let doc = roxmltree::Document::parse(&descriptor).unwrap();
    let main = doc
        .descendants()
        .find(|n| n.is_element() && n.tag_name().name() == "MainBundle")
        .unwrap();
    assert_eq!(main.attribute("Name"), Some("Example.Hermes"));
    let expect_uri = format!("https://example.com/{p}{BUNDLE}", p = prefix());
    assert_eq!(main.attribute("Uri"), Some(expect_uri.as_str()));
}

// On-disk assemble hashes the real packages and enforces receipts.
#[test]
fn assemble_local_bytes_hashes_packages() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write_bundle(
        &root.join(BUNDLE),
        "Example.Hermes",
        "CN=Example",
        "1.2.3.0",
        &["arm64", "x64"],
    );
    std::fs::write(root.join(MAC_ZIP), b"zip-bytes").unwrap();
    std::fs::write(root.join(format!("{MAC_ZIP}.blockmap")), b"zip-map").unwrap();
    std::fs::write(root.join(MAC_DMG), b"dmg-bytes").unwrap();
    std::fs::write(root.join(format!("{MAC_DMG}.blockmap")), b"dmg-map").unwrap();
    let request = test_request();
    let native = test_native();
    let (manifest, paths) = assemble(&request, &native, root, &prefix(), true).unwrap();
    assert_eq!(manifest["packages"].as_array().unwrap().len(), 3);
    let feed: Value = serde_json::from_slice(&std::fs::read(&paths[0]).unwrap()).unwrap();
    use base64::Engine as _;
    use sha2::Digest;
    let mut hasher = sha2::Sha512::new();
    hasher.update(b"zip-bytes");
    let expect = base64::engine::general_purpose::STANDARD.encode(hasher.finalize());
    assert_eq!(feed["files"][0]["sha512"], json!(expect));
    assert!(paths[1].is_file());
}

// Missing coverage, identity drift, and lost receipts fail before any write.
#[test]
fn assemble_rejects_bad_metadata_before_writing() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut native = test_native();
    native["packages"].as_array_mut().unwrap().pop();
    let err = assemble(&test_request(), &native, root, &prefix(), false).expect_err("coverage");
    assert_eq!(
        err.message(),
        "Native metadata must cover macOS arm64 and both Windows architectures"
    );
    let mut request = test_request();
    request["identity"]["appNamePascal"] = json!("Other");
    let err = assemble(&request, &test_native(), root, &prefix(), false).expect_err("identity");
    assert_eq!(err.message(), "Windows application identity mismatch");
    let mut native = test_native();
    native["files"].as_object_mut().unwrap().remove(BUNDLE);
    let err = assemble(&test_request(), &native, root, &prefix(), false).expect_err("receipt");
    assert_eq!(err.message(), "Missing receipt-bound native artifact");
    assert!(std::fs::read_dir(root).unwrap().next().is_none());
}

// Feed-leg drift (sizes, missing digests, missing legs) fails closed.
#[test]
fn assemble_rejects_feed_leg_drift() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let drifted = leg_yml().replace("size: 10", "size: 999");
    std::fs::write(root.join("arm64-1.2.3-mac.yml"), drifted).unwrap();
    let native = test_native();
    let err = assemble(&test_request(), &native, root, &prefix(), false).expect_err("size");
    assert_eq!(err.message(), format!("macOS feed leg disagrees with its receipts: {MAC_ZIP}"));
    let only_zip = format!(
        "version: 1.2.3\nfiles:\n  - url: {MAC_ZIP}\n    sha512: x\n    size: 10\n"
    );
    std::fs::write(root.join("arm64-1.2.3-mac.yml"), only_zip).unwrap();
    let native = test_native();
    let err = assemble(&test_request(), &native, root, &prefix(), false).expect_err("digest");
    assert_eq!(err.message(), format!("macOS feed leg has no sha512 for {MAC_DMG}"));
    std::fs::remove_file(root.join("arm64-1.2.3-mac.yml")).unwrap();
    let err = assemble(&test_request(), &test_native(), root, &prefix(), false).expect_err("leg");
    assert_eq!(err.message(), "Missing receipt-bound macOS feed leg: arm64-1.2.3-mac.yml");
}

// A stable tag derives stable-release and keeps tag-namespaced keys valid;
// canary tags ride the canary namespace the same way.
#[test]
fn assemble_stable_and_canary_tags_use_tag_namespace() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(root.join("arm64-1.2.3-mac.yml"), leg_yml()).unwrap();
    let mut request = test_request();
    request["releaseTag"] = json!("v1.2.3");
    let tag_prefix = "releases/tag/v1.2.3/".to_string();
    let (manifest, _) = assemble(&request, &test_native(), root, &tag_prefix, false).unwrap();
    let key = manifest["packages"][0]["artifact"]["key"].as_str().unwrap();
    assert!(key.starts_with("releases/tag/v1.2.3/"));
    let mut canary = test_request();
    canary["releaseTag"] = json!("canary.20260101T000000Z-v1.2.3");
    let canary_prefix = "releases/tag/canary.20260101T000000Z-v1.2.3/".to_string();
    assemble(&canary, &test_native(), root, &canary_prefix, false).unwrap();
    let mut rows = test_native();
    for row in rows["packages"].as_array_mut().unwrap() {
        row["receiverProtocol"] = json!(1);
    }
    let (manifest, _) = assemble(&request, &rows, root, &tag_prefix, false).unwrap();
    assert_eq!(manifest["receiverProtocol"], json!(1));
}

// validate_manifest enforces the per-package loop with upstream messages.
#[test]
fn validate_manifest_rejects_package_faults() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(root.join("arm64-1.2.3-mac.yml"), leg_yml()).unwrap();
    let request = test_request();
    let native = test_native();
    let (manifest, _) = assemble(&request, &native, root, &prefix(), false).unwrap();
    let record = json!({
        "name": "preview-test",
        "repository": "ExampleOrg/example-repo",
        "identity": request["identity"],
        "policy": "preview",
        "head": null,
    });
    validate_manifest(&manifest, &record, "https://example.com").unwrap();
    let mut dup = manifest.clone();
    let second = dup["packages"][0].clone();
    dup["packages"].as_array_mut().unwrap().push(second);
    let err = err_message(validate_manifest(&dup, &record, "https://example.com"));
    assert_eq!(err, "Duplicate package target");
    let mut bad = manifest.clone();
    bad["packages"][0]["artifact"]["sha256"] = json!("xyz");
    let err = err_message(validate_manifest(&bad, &record, "https://example.com"));
    assert_eq!(err, "Invalid SHA256");
    let mut outside = manifest.clone();
    outside["packages"][0]["artifact"]["key"] = json!("releases/other/a.zip");
    let err = err_message(validate_manifest(&outside, &record, "https://example.com"));
    assert_eq!(err, "Artifact outside admitted build namespace");
}
