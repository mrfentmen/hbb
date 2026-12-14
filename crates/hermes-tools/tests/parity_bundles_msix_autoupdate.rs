//! Parity oracles for `scripts/bundles/msix_autoupdate.py` @ `a6d60ed`,
//! mirroring `tests/scripts/test_windows_autoupdate_inspection.py` (strict
//! namespace / ignorable / URI checks, malformed packages failing closed,
//! no-verdict staging) and the VM-proof gate core of
//! `tests/scripts/test_windows_autoupdate_promotion.py`
//! (`test_committed_vm_proofs_registry_entries_open_the_gate_and_it_fails_closed`).
//!
//! Out of scope (owned by the release-artifacts lane, not this module):
//! candidate assembly, downloads-page labels, alias promotion, `r2` cache
//! control and pruning. Those read this module's verdict; they are not
//! re-implemented here.

use std::io::Write;
use std::path::Path;

use hermes_tools::bundles_msix_autoupdate::{
    attested, carries, channel_for_tag, extract_uap13_appinstaller_path, find_opc_zip_member,
    has_verified_windows_autoupdate, is_canary_tag, is_commit_tag, is_sha256,
    load_vm_proofs, makeappx_codecs_only, proof_covers_both_arches, read, receipt_arch_digests,
    record, ARCHES, UAP13_XMLNS, VERDICT_NAME,
};
use serde_json::{json, Value};
use sha2::Digest;

const STABLE_FEED: &str = "https://cdn.example/releases/win32/stable/stable.appinstaller";
const STABLE_BUNDLE: &str =
    "https://cdn.example/releases/tag/rc.1-v1.2.4/HermesBundled-2026.7988.2224.0-win.msixbundle";
const CANARY_FEED: &str = "https://cdn.example/releases/win32/canary/canary.appinstaller";
const CANARY_BUNDLE: &str =
    "https://cdn.example/releases/win32/canary/HermesBundled-26.1130.14.414-win.msixbundle";

#[allow(clippy::too_many_arguments)]
fn build_nested_arch_bundle(
    dest: &Path,
    identity: &str,
    publisher: &str,
    version: &str,
    arch: &str,
    feed_uri: Option<&str>,
    bundle_uri: Option<&str>,
    include_on_launch: bool,
    uap13_prefix: &str,
    uap13_xmlns: &str,
    ignorable_namespaces: Option<&str>,
    inner_manifest_filename: Option<&str>,
    inner_zip_member: Option<&str>,
) {
    let mut inner_buf = std::io::Cursor::new(Vec::new());
    {
        let mut msix = zip::ZipWriter::new(&mut inner_buf);
        let stored = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        let ns_decl = feed_uri
            .map(|_| format!(" xmlns:{uap13_prefix}=\"{uap13_xmlns}\""))
            .unwrap_or_default();
        let ign_attr = ignorable_namespaces
            .map(|names| format!(" IgnorableNamespaces=\"{names}\""))
            .unwrap_or_default();
        let auto_upd = feed_uri
            .map(|_| {
                format!(
                    "\n    <{uap13_prefix}:AutoUpdate>\n      <{uap13_prefix}:AppInstaller File=\"app\\resources\\Update.appinstaller\" />\n    </{uap13_prefix}:AutoUpdate>"
                )
            })
            .unwrap_or_default();
        msix.start_file("AppxManifest.xml", stored).unwrap();
        msix.write_all(
            format!(
                "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<Package xmlns=\"http://schemas.microsoft.com/appx/manifest/foundation/windows10\"{ns_decl}{ign_attr}>\n  <Identity Name=\"{identity}\" Publisher=\"{publisher}\" Version=\"{version}\" ProcessorArchitecture=\"{arch}\" />\n  <Properties><DisplayName>Hermes</DisplayName>{auto_upd}\n  </Properties>\n</Package>\n"
            )
            .as_bytes(),
        )
        .unwrap();
        if let Some(feed) = feed_uri {
            let on_launch = if include_on_launch {
                "<UpdateSettings><OnLaunch HoursBetweenUpdateChecks=\"12\" /></UpdateSettings>"
            } else {
                ""
            };
            let target = bundle_uri.unwrap_or(feed);
            msix.start_file("app/resources/Update.appinstaller", stored)
                .unwrap();
            msix.write_all(
                format!(
                    "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<AppInstaller xmlns=\"http://schemas.microsoft.com/appx/appinstaller/2017/2\" Uri=\"{feed}\" Version=\"{version}\">\n  <MainBundle Name=\"{identity}\" Publisher=\"{publisher}\" Version=\"{version}\" Uri=\"{target}\" />\n  {on_launch}\n</AppInstaller>\n"
                )
                .as_bytes(),
            )
            .unwrap();
        }
        msix.finish().unwrap();
    }
    let manifest_msix = inner_manifest_filename
        .map(str::to_string)
        .unwrap_or_else(|| format!("HermesBundled-win-{arch}.msix"));
    let zip_msix = inner_zip_member.unwrap_or(&manifest_msix);
    let file = std::fs::File::create(dest).unwrap();
    let mut bundle = zip::ZipWriter::new(file);
    let stored = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Stored);
    bundle
        .start_file("AppxMetadata/AppxBundleManifest.xml", stored)
        .unwrap();
    bundle
        .write_all(
            format!(
                "<Bundle><Identity Name=\"{identity}\" Publisher=\"{publisher}\" Version=\"{version}\"/><Packages><Package Type=\"application\" Architecture=\"{arch}\" FileName=\"{manifest_msix}\"/></Packages></Bundle>"
            )
            .as_bytes(),
        )
        .unwrap();
    bundle.start_file(zip_msix, stored).unwrap();
    bundle
        .write_all(inner_buf.into_inner().as_slice())
        .unwrap();
    bundle.finish().unwrap();
}

fn carries_for(bundle: &Path, feed: &str, bundle_uri: &str, identity: &str, version: &str, arch: &str) -> bool {
    carries(
        &read(bundle).unwrap_or(Value::Null),
        feed,
        bundle_uri,
        identity,
        "CN=Test",
        version,
        arch,
    )
}

#[test]
fn valid_stable_bundle_carries_exact_facts() {
    let dir = tempfile::tempdir().unwrap();
    let good = dir.path().join("good.msixbundle");
    build_nested_arch_bundle(
        &good,
        "NousResearch.HermesBundled",
        "CN=Test",
        "2026.7988.2224.0",
        "x64",
        Some(STABLE_FEED),
        Some(STABLE_BUNDLE),
        true,
        "uap13",
        UAP13_XMLNS,
        Some("uap5 uap10 desktop4 desktop6 uap13"),
        None,
        None,
    );
    let facts = read(&good).expect("readable bundle has facts");
    assert_eq!(
        facts,
        json!({
            "identity": {"name": "NousResearch.HermesBundled", "publisher": "CN=Test", "version": "2026.7988.2224.0"},
            "arch": "x64",
            "feed": {
                "uri": STABLE_FEED,
                "version": "2026.7988.2224.0",
                "mainBundle": {"name": "NousResearch.HermesBundled", "publisher": "CN=Test", "version": "2026.7988.2224.0", "uri": STABLE_BUNDLE},
                "onLaunch": true,
            },
        })
    );
    assert!(carries_for(&good, STABLE_FEED, STABLE_BUNDLE, "NousResearch.HermesBundled", "2026.7988.2224.0", "x64"));
}

#[test]
fn alternate_prefix_and_percent_encoded_member_pass() {
    let dir = tempfile::tempdir().unwrap();
    // Alternate XML prefix bound to the exact uap13 namespace, token-listed.
    let alt = dir.path().join("alt.msixbundle");
    build_nested_arch_bundle(
        &alt,
        "NousResearch.HermesBundled",
        "CN=Test",
        "2026.7988.2224.0",
        "x64",
        Some(STABLE_FEED),
        Some(STABLE_BUNDLE),
        true,
        "au13",
        UAP13_XMLNS,
        Some("uap5 au13"),
        None,
        None,
    );
    assert!(carries_for(&alt, STABLE_FEED, STABLE_BUNDLE, "NousResearch.HermesBundled", "2026.7988.2224.0", "x64"));

    // Canary bundle with MakeAppx OPC percent-encoded `+` (`%2B`) member name.
    let canary = dir.path().join("canary.msixbundle");
    build_nested_arch_bundle(
        &canary,
        "NousResearch.HermesBundledCanary",
        "CN=Test",
        "26.1130.14.414",
        "arm64",
        Some(CANARY_FEED),
        Some(CANARY_BUNDLE),
        true,
        "uap13",
        UAP13_XMLNS,
        Some("uap5 uap10 desktop4 desktop6 uap13"),
        Some("HermesBundled-0.23.5+canary.20261130T140414Z-win-arm64.msix"),
        Some("HermesBundled-0.23.5%2Bcanary.20261130T140414Z-win-arm64.msix"),
    );
    assert!(carries_for(
        &canary,
        CANARY_FEED,
        CANARY_BUNDLE,
        "NousResearch.HermesBundledCanary",
        "26.1130.14.414",
        "arm64"
    ));
}

#[test]
fn wrong_namespace_or_ignorable_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let case = |name: &str,
                xmlns: &str,
                ignorable: Option<&str>|
     -> bool {
        let path = dir.path().join(name);
        build_nested_arch_bundle(
            &path,
            "NousResearch.HermesBundled",
            "CN=Test",
            "2026.7988.2224.0",
            "x64",
            Some(STABLE_FEED),
            Some(STABLE_BUNDLE),
            true,
            "uap13",
            xmlns,
            ignorable,
            None,
            None,
        );
        carries_for(&path, STABLE_FEED, STABLE_BUNDLE, "NousResearch.HermesBundled", "2026.7988.2224.0", "x64")
    };
    // Wrong XML namespace on AutoUpdate/AppInstaller.
    assert!(!case(
        "wrong-ns.msixbundle",
        "http://schemas.microsoft.com/appx/manifest/uap/windows10/12",
        Some("uap5 uap10 desktop4 desktop6 uap13"),
    ));
    // IgnorableNamespaces missing the bound prefix.
    assert!(!case(
        "missing-ign.msixbundle",
        UAP13_XMLNS,
        Some("uap5 uap10 desktop4 desktop6"),
    ));
    // Substring-only decoy token is not membership.
    assert!(!case("decoy.msixbundle", UAP13_XMLNS, Some("uap5 uap130"),));
    // No IgnorableNamespaces attribute at all.
    assert!(!case("no-ign.msixbundle", UAP13_XMLNS, None));
}

#[test]
fn wrong_uris_missing_onlaunch_unbound_and_corrupt_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let build = |name: &str,
                 feed: Option<&str>,
                 bundle_uri: Option<&str>,
                 on_launch: bool|
     -> std::path::PathBuf {
        let path = dir.path().join(name);
        build_nested_arch_bundle(
            &path,
            "NousResearch.HermesBundled",
            "CN=Test",
            "2026.7988.2224.0",
            "x64",
            feed,
            bundle_uri,
            on_launch,
            "uap13",
            UAP13_XMLNS,
            Some("uap5 uap10 desktop4 desktop6 uap13"),
            None,
            None,
        );
        dir.path().join(name)
    };
    let good = |bundle: &Path| {
        carries_for(bundle, STABLE_FEED, STABLE_BUNDLE, "NousResearch.HermesBundled", "2026.7988.2224.0", "x64")
    };
    // Wrong MainBundle/@Uri (canary path inside stable).
    let wrong_bundle = build(
        "wrong-bundle.msixbundle",
        Some(STABLE_FEED),
        Some("https://cdn.example/releases/win32/canary/HermesBundled-2026.7988.2224.0-win.msixbundle"),
        true,
    );
    assert!(!good(&wrong_bundle));
    // Cross-channel feed URI.
    let wrong_feed = build("wrong-feed.msixbundle", Some(CANARY_FEED), Some(STABLE_BUNDLE), true);
    assert!(!good(&wrong_feed));
    // Missing OnLaunch.
    let no_onlaunch = build("no-onlaunch.msixbundle", Some(STABLE_FEED), Some(STABLE_BUNDLE), false);
    assert!(!good(&no_onlaunch));
    // Unbound bundle embeds no descriptor.
    let unbound = build("unbound.msixbundle", None, None, true);
    assert!(!good(&unbound));
    // Corrupt bytes read as no facts, not an exception.
    let corrupt = dir.path().join("corrupt.msixbundle");
    std::fs::write(&corrupt, b"not-a-zip").unwrap();
    assert!(!good(&corrupt));
}

fn opc_names(members: &[(&str, &[u8])]) -> Vec<u8> {
    let mut buf = std::io::Cursor::new(Vec::new());
    {
        let mut writer = zip::ZipWriter::new(&mut buf);
        let stored = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        for (name, data) in members {
            writer.start_file(*name, stored).unwrap();
            writer.write_all(data).unwrap();
        }
        writer.finish().unwrap();
    }
    buf.into_inner()
}

/// Patch one 2-byte LE field in both the first local header and the last
/// central-directory entry, mirroring upstream `_set_both_headers`.
fn patch_headers(raw: &mut [u8], local_offset: usize, central_offset: usize, value: u16) {
    let local = raw
        .windows(4)
        .position(|window| window == b"PK\x03\x04")
        .expect("local header");
    raw[local + local_offset..local + local_offset + 2]
        .copy_from_slice(&value.to_le_bytes());
    let central = raw
        .windows(4)
        .rposition(|window| window == b"PK\x01\x02")
        .expect("central header");
    raw[central + central_offset..central + central_offset + 2]
        .copy_from_slice(&value.to_le_bytes());
}

const MANIFEST_ONLY: &[u8] = b"<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<Package xmlns=\"http://schemas.microsoft.com/appx/manifest/foundation/windows10\" xmlns:uap13=\"http://schemas.microsoft.com/appx/manifest/uap/windows10/13\" IgnorableNamespaces=\"uap13\"><Properties><uap13:AutoUpdate><uap13:AppInstaller File=\"Update.appinstaller\"/></uap13:AutoUpdate></Properties></Package>";

fn bundle_with_inner(dest: &Path, inner_bytes: &[u8]) {
    let file = std::fs::File::create(dest).unwrap();
    let mut bundle = zip::ZipWriter::new(file);
    let stored = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Stored);
    bundle
        .start_file("AppxMetadata/AppxBundleManifest.xml", stored)
        .unwrap();
    bundle
        .write_all(
            b"<Bundle><Identity Name=\"N\" Publisher=\"P\" Version=\"1.0.0.0\"/><Packages><Package Type=\"application\" Architecture=\"x64\" FileName=\"a.msix\"/></Packages></Bundle>",
        )
        .unwrap();
    bundle.start_file("a.msix", stored).unwrap();
    bundle.write_all(inner_bytes).unwrap();
    bundle.finish().unwrap();
}

fn carries_n(bundle: &Path) -> bool {
    carries(
        &read(bundle).unwrap_or(Value::Null),
        "f",
        "b",
        "N",
        "P",
        "1.0.0.0",
        "x64",
    )
}

#[test]
fn malformed_nested_package_is_a_false_verdict_not_an_exception() {
    let dir = tempfile::tempdir().unwrap();
    // Unsupported codec in an inner part.
    let mut unsupported = opc_names(&[("AppxManifest.xml", MANIFEST_ONLY)]);
    patch_headers(&mut unsupported, 8, 10, 99);
    // Corrupt deflate stream (valid header, flipped body bytes).
    let deflated = {
        let mut buf = std::io::Cursor::new(Vec::new());
        {
            let mut writer = zip::ZipWriter::new(&mut buf);
            let deflated = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated);
            writer.start_file("AppxManifest.xml", deflated).unwrap();
            writer.write_all(&MANIFEST_ONLY.repeat(50)).unwrap();
            writer.finish().unwrap();
        }
        let mut raw = buf.into_inner();
        let body = 30 + "AppxManifest.xml".len();
        for index in body + 4..body + 40 {
            raw[index] ^= 0xFF;
        }
        raw
    };
    // Unknown XML encoding and malformed XML.
    let unknown_encoding =
        opc_names(&[("AppxManifest.xml", b"<?xml version=\"1.0\" encoding=\"x-nope\"?><Package/>")]);
    let malformed = opc_names(&[("AppxManifest.xml", b"<Package")]);
    // Encrypted member (general-purpose flag bit 0).
    let mut encrypted = opc_names(&[("AppxManifest.xml", MANIFEST_ONLY)]);
    patch_headers(&mut encrypted, 6, 8, 0x1);
    // Manifest with no embedded descriptor member at all.
    let no_descriptor = opc_names(&[("AppxManifest.xml", MANIFEST_ONLY)]);

    for (name, inner) in [
        ("unsupported.msixbundle", unsupported),
        ("corrupt-deflate.msixbundle", deflated),
        ("unknown-encoding.msixbundle", unknown_encoding),
        ("malformed.msixbundle", malformed),
        ("encrypted.msixbundle", encrypted),
        ("no-descriptor.msixbundle", no_descriptor),
    ] {
        let bundle = dir.path().join(name);
        bundle_with_inner(&bundle, &inner);
        assert!(!carries_n(&bundle), "{name} must fail closed");
    }
    // A bundle part in a codec MakeAppx never uses fails at the outer level.
    let outer = dir.path().join("lzma-outer.msixbundle");
    let mut outer_raw = opc_names(&[("AppxMetadata/AppxBundleManifest.xml", b"<Bundle/>")]);
    patch_headers(&mut outer_raw, 8, 10, 14);
    std::fs::write(&outer, &outer_raw).unwrap();
    assert!(!carries_n(&outer));
}

#[test]
fn bundle_job_stages_no_verdict_without_exactly_one_bundle_per_arch() {
    for present in [
        Vec::new(),
        vec!["x64"],
        vec!["x64", "x64-again", "arm64"],
    ] {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("Product-1.2.3-win.msixbundle"), b"universal").unwrap();
        std::fs::write(dir.path().join("Store-Product-1.2.3-win.msixbundle"), b"store").unwrap();
        for name in &present {
            let arch = name.split('-').next().unwrap();
            std::fs::write(dir.path().join(format!("Product-{name}-win-{arch}.msixbundle")), b"bundle")
                .unwrap();
        }
        assert!(record(dir.path()).is_none());
        assert!(!dir.path().join(VERDICT_NAME).exists());
    }
}

#[test]
fn record_writes_digest_bound_verdict_and_attested_judges_it() {
    let dir = tempfile::tempdir().unwrap();
    for arch in ARCHES {
        build_nested_arch_bundle(
            &dir.path().join(format!("HermesBundled-1.2.4-win-{arch}.msixbundle")),
            "NousResearch.HermesBundled",
            "CN=Test",
            "2026.7988.2224.0",
            arch,
            Some(STABLE_FEED),
            Some(STABLE_BUNDLE),
            true,
            "uap13",
            UAP13_XMLNS,
            Some("uap5 uap10 desktop4 desktop6 uap13"),
            None,
            None,
        );
    }
    let verdict = record(dir.path()).expect("per-arch pair records a verdict");
    assert_eq!(verdict.get("schema"), Some(&json!(1)));
    let file = dir.path().join(VERDICT_NAME);
    let parsed: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(parsed, verdict);
    for arch in ARCHES {
        let entry = verdict.get("bundles").unwrap().get(arch).unwrap();
        let bytes = std::fs::read(dir.path().join(format!("HermesBundled-1.2.4-win-{arch}.msixbundle"))).unwrap();
        let mut hasher = sha2::Sha256::new();
        hasher.update(&bytes);
        assert_eq!(
            entry.get("sha256").unwrap(),
            &Value::String(format!("{:x}", hasher.finalize()))
        );
        assert!(attested(
            &verdict,
            arch,
            entry.get("sha256").unwrap().as_str().unwrap(),
            STABLE_FEED,
            STABLE_BUNDLE,
            "NousResearch.HermesBundled",
            "CN=Test",
            "2026.7988.2224.0",
        ));
        // Wrong digest, tampered facts, unknown schema, and wrong arch fail.
        assert!(!attested(&verdict, arch, &"0".repeat(64), STABLE_FEED, STABLE_BUNDLE, "NousResearch.HermesBundled", "CN=Test", "2026.7988.2224.0"));
        assert!(!attested(&verdict, "ia32", entry.get("sha256").unwrap().as_str().unwrap(), STABLE_FEED, STABLE_BUNDLE, "NousResearch.HermesBundled", "CN=Test", "2026.7988.2224.0"));
        let mut tampered = verdict.clone();
        tampered["bundles"][arch]["facts"]["feed"]["uri"] = json!(CANARY_FEED);
        assert!(!attested(&tampered, arch, tampered["bundles"][arch]["sha256"].as_str().unwrap(), STABLE_FEED, STABLE_BUNDLE, "NousResearch.HermesBundled", "CN=Test", "2026.7988.2224.0"));
    }
    let mut reschema = verdict.clone();
    reschema["schema"] = json!(2);
    assert!(!attested(&reschema, "x64", reschema["bundles"]["x64"]["sha256"].as_str().unwrap(), STABLE_FEED, STABLE_BUNDLE, "NousResearch.HermesBundled", "CN=Test", "2026.7988.2224.0"));
    assert!(!attested(&json!({}), "x64", &"0".repeat(64), STABLE_FEED, STABLE_BUNDLE, "N", "P", "1.0"));
}

#[test]
fn load_vm_proofs_fails_closed() {
    let dir = tempfile::tempdir().unwrap();
    let bad = dir.path().join("broken.json");
    std::fs::write(&bad, "{not-json").unwrap();
    assert!(load_vm_proofs(&bad).is_none());
    assert!(load_vm_proofs(&dir.path().join("missing.json")).is_none());
    let array = dir.path().join("array.json");
    std::fs::write(&array, "[1, 2]").unwrap();
    assert!(load_vm_proofs(&array).is_none());
    let good = dir.path().join("proofs.json");
    std::fs::write(&good, "{\"schema\": 1, \"proofs\": []}").unwrap();
    assert_eq!(
        load_vm_proofs(&good),
        Some(json!({"schema": 1, "proofs": []}))
    );
    // UTF-8 BOM (`utf-8-sig`) is accepted.
    let bom = dir.path().join("bom.json");
    std::fs::write(&bom, b"\xef\xbb\xbf{\"schema\": 1, \"proofs\": []}").unwrap();
    assert!(load_vm_proofs(&bom).is_some());
}

fn manifest_for_proof(channel: &str, version: &str, x64: &str, arm64: &str) -> Value {
    let tag = if channel == "stable" {
        "v0.23.5"
    } else {
        "canary.20261201T024413Z-v0.23.5"
    };
    json!({
        "tag": tag,
        "archive": tag,
        "packages": [
            {"platform": "windows", "arch": "x64", "version": version},
            {"platform": "windows", "arch": "arm64", "version": version},
        ],
        "files": [
            {"path": "HermesBundled-0.23.5-win-x64.msixbundle", "sha256": x64},
            {"path": "HermesBundled-0.23.5-win-arm64.msixbundle", "sha256": arm64},
        ],
        "windowsAutoUpdate": {
            "channel": channel,
            "version": version,
            "digests": {"x64": x64, "arm64": arm64},
        },
    })
}

fn proof_registry(channel: &str, version: &str, x64: &str, arm64: &str, verified_on: &[&str]) -> Value {
    json!({
        "schema": 1,
        "proofs": [{
            "channel": channel,
            "version": version,
            "digests": {"x64": x64, "arm64": arm64},
            "verifiedOn": verified_on,
        }],
    })
}

#[test]
fn verified_proof_opens_the_gate_and_it_fails_closed() {
    let x64 = "a".repeat(64);
    let arm64 = "b".repeat(64);
    let manifest = manifest_for_proof("canary", "26.1201.2.4413", &x64, &arm64);
    let proofs = proof_registry(
        "canary",
        "26.1201.2.4413",
        &x64,
        &arm64,
        &["win11-26300-x64", "win11-26300-arm64"],
    );
    assert!(has_verified_windows_autoupdate(&manifest, Some(&proofs)));

    // New digest with no matching VM proof.
    let new_digest = serde_json::json!({
        "tag": manifest["tag"], "archive": manifest["archive"],
        "packages": manifest["packages"],
        "files": [
            {"path": "HermesBundled-0.23.5-win-x64.msixbundle", "sha256": "1".repeat(64)},
            manifest["files"][1].clone(),
        ],
        "windowsAutoUpdate": {
            "channel": "canary", "version": "26.1201.2.4413",
            "digests": {"x64": "1".repeat(64), "arm64": arm64},
        },
    });
    assert!(!has_verified_windows_autoupdate(&new_digest, Some(&proofs)));
    // Same digests claimed for another version.
    assert!(!has_verified_windows_autoupdate(
        &manifest_for_proof("canary", "26.1201.3.0", &x64, &arm64),
        Some(&proofs)
    ));
    // Packages built at another version than the record.
    let mut package_version = manifest.clone();
    package_version["packages"][0]["version"] = json!("26.1201.3.0");
    assert!(!has_verified_windows_autoupdate(&package_version, Some(&proofs)));
    // Record naming another channel than the tag.
    let mut record_channel = manifest.clone();
    record_channel["windowsAutoUpdate"]["channel"] = json!("stable");
    assert!(!has_verified_windows_autoupdate(&record_channel, Some(&proofs)));
    // Registry in another schema.
    assert!(!has_verified_windows_autoupdate(
        &manifest,
        Some(&json!({"schema": 2, "proofs": proofs["proofs"]}))
    ));
    // Forged record claiming the old digest while receipt files carry new bytes.
    let mut mismatched = manifest.clone();
    mismatched["files"][0]["sha256"] = json!("2".repeat(64));
    assert!(!has_verified_windows_autoupdate(&mismatched, Some(&proofs)));
    // Cross-channel reuse: stable tag trying to reuse a canary proof.
    let mut cross_channel = manifest.clone();
    cross_channel["tag"] = json!("v0.23.6");
    cross_channel["windowsAutoUpdate"]["channel"] = json!("stable");
    assert!(!has_verified_windows_autoupdate(&cross_channel, Some(&proofs)));
    // Proof covering only x64.
    let x64_only = proof_registry("canary", "26.1201.2.4413", &x64, &arm64, &["win11-26300-x64"]);
    assert!(!has_verified_windows_autoupdate(&manifest, Some(&x64_only)));
    // Missing registry fails closed, as do commit claims and bad manifests.
    assert!(!has_verified_windows_autoupdate(&manifest, None));
    assert!(!has_verified_windows_autoupdate(&manifest, Some(&Value::Null)));
    let mut commit = manifest.clone();
    commit["tag"] = json!("commit.20261130T120000Z-v1.2.4");
    assert!(!has_verified_windows_autoupdate(&commit, Some(&proofs)));
    assert!(!has_verified_windows_autoupdate(&json!({}), Some(&proofs)));
    assert!(!has_verified_windows_autoupdate(&json!([]), Some(&proofs)));
}

#[test]
fn helpers_match_upstream_predicates() {
    assert!(is_sha256(&json!("a".repeat(64))));
    assert!(!is_sha256(&json!("A".repeat(64))));
    assert!(!is_sha256(&json!("a".repeat(63))));
    assert!(!is_sha256(&json!(64)));
    assert!(!is_sha256(&Value::Null));
    assert!(proof_covers_both_arches(&json!(["win11-26300-x64", "win11-26300-arm64"])));
    assert!(!proof_covers_both_arches(&json!(["win11-26300-x64"])));
    assert!(!proof_covers_both_arches(&json!("win11-26300-x64")));
    assert!(!proof_covers_both_arches(&Value::Null));
    assert!(is_canary_tag("canary.20261201T024413Z-v0.23.5"));
    assert!(!is_canary_tag("v0.23.5"));
    assert!(is_commit_tag("commit.20261130T120000Z-v1.2.4"));
    assert!(!is_commit_tag("v1.2.4"));
    assert_eq!(channel_for_tag("canary.20261201T024413Z-v0.23.5"), Some("canary"));
    assert_eq!(channel_for_tag("v0.23.5"), Some("stable"));
    assert_eq!(channel_for_tag("commit.20261130T120000Z-v1.2.4"), None);

    // OPC resolution: percent-encoding, backslashes, case-insensitivity,
    // and ambiguity (two members decoding to one name) failing closed.
    let names = vec![
        "HermesBundled-0.23.5%2Bcanary-win-arm64.msix".to_string(),
        "other.msix".to_string(),
    ];
    assert_eq!(
        find_opc_zip_member(&names, "HermesBundled-0.23.5+canary-win-arm64.msix"),
        Some("HermesBundled-0.23.5%2Bcanary-win-arm64.msix".to_string())
    );
    assert_eq!(
        find_opc_zip_member(&["a\\b\\C.MSIX".to_string()], "/a/b/c.msix"),
        Some("a\\b\\C.MSIX".to_string())
    );
    assert_eq!(
        find_opc_zip_member(
            &["a+b.msix".to_string(), "a%2Bb.msix".to_string()],
            "a+b.msix"
        ),
        None
    );
    assert_eq!(find_opc_zip_member(&["a.msix".to_string()], "b.msix"), None);

    // Prefix extraction: default namespace never counts; decoy tokens fail.
    let default_ns = br#"<?xml version="1.0"?><Package xmlns="http://schemas.microsoft.com/appx/manifest/uap/windows10/13" IgnorableNamespaces=""><Properties/></Package>"#;
    assert_eq!(extract_uap13_appinstaller_path(default_ns), None);
    let no_file = format!(
        "<?xml version=\"1.0\"?><Package xmlns:uap13=\"{UAP13_XMLNS}\" IgnorableNamespaces=\"uap13\"><Properties><uap13:AutoUpdate><uap13:AppInstaller /></uap13:AutoUpdate></Properties></Package>"
    );
    assert_eq!(extract_uap13_appinstaller_path(no_file.as_bytes()), None);
}

#[test]
fn receipt_digests_require_exactly_one_bundle_per_arch() {
    let x64 = "a".repeat(64);
    let arm64 = "b".repeat(64);
    let manifest = manifest_for_proof("stable", "2026.7988.2224.0", &x64, &arm64);
    let digests = receipt_arch_digests(&manifest).expect("one bundle per arch");
    assert_eq!(digests.get("x64").map(String::as_str), Some(x64.as_str()));
    assert_eq!(digests.get("arm64").map(String::as_str), Some(arm64.as_str()));
    // Store- and HermesLight- bundles never count as receipts.
    let mut store_only = manifest.clone();
    store_only["files"] = json!([
        {"path": "Store-HermesBundled-0.23.5-win-x64.msixbundle", "sha256": x64},
        {"path": "HermesLight-0.23.5-win-arm64.msixbundle", "sha256": arm64},
    ]);
    assert!(receipt_arch_digests(&store_only).is_none());
    // Duplicated arch or missing arch fails.
    let mut duplicated = manifest.clone();
    duplicated["files"].as_array_mut().unwrap().push(json!(
        {"path": "Dupe-0.23.5-win-x64.msixbundle", "sha256": x64}
    ));
    assert!(receipt_arch_digests(&duplicated).is_none());
    assert!(receipt_arch_digests(&json!({})).is_none());
}

#[test]
fn codecs_reject_parts_makeappx_never_emits() {
    let mut stored = opc_names(&[("a.txt", b"data")]);
    let mut outer = zip::ZipArchive::new(std::io::Cursor::new(stored.clone())).unwrap();
    assert!(makeappx_codecs_only(&mut outer));
    patch_headers(&mut stored, 8, 10, 14);
    let mut patched = zip::ZipArchive::new(std::io::Cursor::new(stored)).unwrap();
    assert!(!makeappx_codecs_only(&mut patched));
}
