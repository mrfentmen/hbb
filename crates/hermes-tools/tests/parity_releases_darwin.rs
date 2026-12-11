//! Parity oracles for `scripts/releases/darwin.py` @ a6d60ed.
//!
//! Upstream has no dedicated `tests/test_darwin.py`; oracles below are
//! derived from the module source: feed validation, tag-namespace merging,
//! and conditional publication (downgrade rejection, same-content no-op,
//! readback check). `finalize` is covered through `collect_mac_legs` plus
//! a tempdir publish round-trip.
//!
//! No executable check is run by the agent: `cargo test` is deferred to CI.

#[path = "../src/releases_darwin.rs"]
mod releases_darwin;

use releases_darwin::{
    collect_mac_legs, darwin_feed, finalize, mac_feed_references, merge_mac_feeds,
    parse_mac_feed, publish_mac_feed, LiveFeed, MacTransport, MergePlan,
};
use std::cell::RefCell;
use std::collections::BTreeMap;

fn hash_of(byte: u8) -> String {
    let c = byte as char;
    format!("{}{}", c.to_string().repeat(86), "==")
}

fn leg_text(version: &str, flavor: &str, hash_zip: &str, hash_dmg: &str) -> String {
    format!(
        "version: {version}\nfiles:\n  - url: {flavor}-{version}-mac-arm64.zip\n    sha512: {hash_zip}\n    size: 12345\n  - url: {flavor}-{version}-mac-arm64.dmg\n    sha512: {hash_dmg}\n    size: 67890\n"
    )
}

fn stable_legs(tag_version: &str) -> (String, BTreeMap<String, String>) {
    let version = tag_version.to_string();
    let text = leg_text(&version, "HermesBundled", &hash_of(b'A'), &hash_of(b'B'));
    let mut legs = BTreeMap::new();
    legs.insert("arm64-stable-mac.yml".to_string(), text);
    (version, legs)
}

struct FakeTransport {
    live: RefCell<Option<LiveFeed>>,
    verifies: RefCell<Vec<String>>,
    writes: RefCell<Vec<(String, String, Option<String>)>>,
    fail_verify: RefCell<bool>,
    corrupt_readback: RefCell<bool>,
}

impl FakeTransport {
    fn with_live(live: Option<LiveFeed>) -> Self {
        Self {
            live: RefCell::new(live),
            verifies: RefCell::new(Vec::new()),
            writes: RefCell::new(Vec::new()),
            fail_verify: RefCell::new(false),
            corrupt_readback: RefCell::new(false),
        }
    }
}

impl MacTransport for FakeTransport {
    fn read(&self, _key: &str) -> Option<LiveFeed> {
        self.live.borrow().clone()
    }

    fn verify(&self, key: &str, _entry: &serde_json::Value) -> Result<(), String> {
        if *self.fail_verify.borrow() {
            return Err("Artifact checksum mismatch: test".to_string());
        }
        self.verifies.borrow_mut().push(key.to_string());
        Ok(())
    }

    fn write(&self, key: &str, text: &str, etag: Option<&str>) -> Result<(), String> {
        self.writes.borrow_mut().push((
            key.to_string(),
            text.to_string(),
            etag.map(str::to_string),
        ));
        if *self.corrupt_readback.borrow() {
            self.live.borrow_mut().replace(LiveFeed {
                text: "version: 9.9.9\nfiles:\n".to_string(),
                etag: "corrupt".to_string(),
            });
        } else {
            self.live.borrow_mut().replace(LiveFeed {
                text: text.to_string(),
                etag: "etag-next".to_string(),
            });
        }
        Ok(())
    }
}

fn merge_stable_plan() -> MergePlan {
    let (_version, legs) = stable_legs("1.2.3");
    merge_mac_feeds(&legs, "v1.2.3", false, None).expect("stable merge")
}

// --- darwin_feed ------------------------------------------------------------

#[test]
fn feed_shape_stable() {
    let feed = darwin_feed("stable", false).expect("stable feed");
    assert_eq!(feed.directory, "releases/darwin/stable");
    assert_eq!(feed.channel, "stable");
    assert_eq!(feed.file_name, "stable-mac.yml");
}

#[test]
fn feed_shape_light() {
    let feed = darwin_feed("stable", true).expect("light feed");
    assert_eq!(feed.directory, "releases/darwin/light/stable");
    assert_eq!(feed.file_name, "stable-mac.yml");
}

#[test]
fn feed_shape_canary_channel() {
    let feed = darwin_feed("canary", false).expect("canary feed");
    assert_eq!(feed.directory, "releases/darwin/canary");
    assert_eq!(feed.file_name, "canary-mac.yml");
}

#[test]
fn feed_rejects_bad_channel() {
    for bad in ["", "Stable", "stable_channel", "stable-", "-stable", "a--b", "a b"] {
        assert!(
            darwin_feed(bad, false).is_err(),
            "channel {bad:?} must be rejected"
        );
    }
    assert_eq!(
        darwin_feed("Bad", false).unwrap_err(),
        "Invalid legacy feed path component"
    );
}

// --- parse_mac_feed ----------------------------------------------------------

#[test]
fn parse_accepts_minimal_valid_feed() {
    let text = leg_text("1.2.3", "HermesBundled", &hash_of(b'A'), &hash_of(b'B'));
    let feed = parse_mac_feed(&text).expect("valid feed");
    assert_eq!(
        feed.get("version").and_then(|v| v.as_str()),
        Some("1.2.3")
    );
    assert_eq!(
        feed
            .get("files")
            .and_then(|v| v.as_array())
            .map(|a| a.len()),
        Some(2)
    );
}

#[test]
fn parse_rejects_bad_version() {
    let text = leg_text("not-a-version", "HermesBundled", &hash_of(b'A'), &hash_of(b'B'));
    assert_eq!(
        parse_mac_feed(&text).unwrap_err(),
        "Invalid macOS update feed"
    );
}

#[test]
fn parse_rejects_missing_files() {
    let err = parse_mac_feed("version: 1.2.3\n").unwrap_err();
    assert_eq!(err, "Invalid macOS update feed");
}

#[test]
fn parse_rejects_empty_files() {
    let err = parse_mac_feed("version: 1.2.3\nfiles:\n").unwrap_err();
    assert_eq!(err, "Invalid macOS update feed");
}

#[test]
fn parse_rejects_bad_hash() {
    let text = leg_text("1.2.3", "HermesBundled", "short", &hash_of(b'B'));
    assert_eq!(
        parse_mac_feed(&text).unwrap_err(),
        "Invalid macOS artifact metadata"
    );
}

#[test]
fn parse_rejects_zero_size() {
    let text = format!(
        "version: 1.2.3\nfiles:\n  - url: HermesBundled-1.2.3-mac-arm64.zip\n    sha512: {}\n    size: 0\n",
        hash_of(b'A')
    );
    assert_eq!(
        parse_mac_feed(&text).unwrap_err(),
        "Invalid macOS artifact metadata"
    );
}

#[test]
fn parse_rejects_bool_size() {
    let text = format!(
        "version: 1.2.3\nfiles:\n  - url: HermesBundled-1.2.3-mac-arm64.zip\n    sha512: {}\n    size: true\n",
        hash_of(b'A')
    );
    assert_eq!(
        parse_mac_feed(&text).unwrap_err(),
        "Invalid macOS artifact metadata"
    );
}

#[test]
fn parse_rejects_path_mismatch() {
    let text = format!(
        "version: 1.2.3\nfiles:\n  - url: HermesBundled-1.2.3-mac-arm64.zip\n    sha512: {}\n    size: 10\npath: other.zip\nsha512: {}\n",
        hash_of(b'A'),
        hash_of(b'A')
    );
    assert_eq!(
        parse_mac_feed(&text).unwrap_err(),
        "Legacy feed path/hash disagrees with files"
    );
}

#[test]
fn parse_accepts_matching_path() {
    let hash = hash_of(b'A');
    let text = format!(
        "version: 1.2.3\nfiles:\n  - url: HermesBundled-1.2.3-mac-arm64.zip\n    sha512: {hash}\n    size: 10\npath: HermesBundled-1.2.3-mac-arm64.zip\nsha512: {hash}\n"
    );
    let feed = parse_mac_feed(&text).expect("matching path");
    assert_eq!(
        feed.get("path").and_then(|v| v.as_str()),
        Some("HermesBundled-1.2.3-mac-arm64.zip")
    );
}

// --- mac_feed_references ------------------------------------------------------

#[test]
fn references_lists_artifact_and_blockmap() {
    let plan = merge_stable_plan();
    let refs = mac_feed_references(&plan.text).expect("references");
    assert_eq!(refs.len(), 4);
    assert_eq!(
        refs[0],
        "releases/tag/v1.2.3/HermesBundled-1.2.3-mac-arm64.zip"
    );
    assert_eq!(
        refs[1],
        "releases/tag/v1.2.3/HermesBundled-1.2.3-mac-arm64.zip.blockmap"
    );
    assert_eq!(
        refs[2],
        "releases/tag/v1.2.3/HermesBundled-1.2.3-mac-arm64.dmg"
    );
    assert_eq!(
        refs[3],
        "releases/tag/v1.2.3/HermesBundled-1.2.3-mac-arm64.dmg.blockmap"
    );
}

#[test]
fn references_rejects_plain_url() {
    let text = leg_text("1.2.3", "HermesBundled", &hash_of(b'A'), &hash_of(b'B'));
    let err = mac_feed_references(&text).unwrap_err();
    assert!(
        err.starts_with("Invalid macOS artifact path: "),
        "unexpected: {err:?}"
    );
}

// --- merge_mac_feeds -----------------------------------------------------------

#[test]
fn merge_stable_rewrites_to_tag_namespace() {
    let plan = merge_stable_plan();
    assert_eq!(plan.key, "releases/darwin/stable/stable-mac.yml");
    assert_eq!(plan.tag, "v1.2.3");
    assert_eq!(plan.version, "1.2.3");
    assert_eq!(plan.files.len(), 2);
    let urls: Vec<&str> = plan.files.iter().filter_map(|f| f.get("url").and_then(|u| u.as_str())).collect();
    assert_eq!(
        urls,
        [
            "/releases/tag/v1.2.3/HermesBundled-1.2.3-mac-arm64.zip",
            "/releases/tag/v1.2.3/HermesBundled-1.2.3-mac-arm64.dmg",
        ]
    );
    // Round-trips through the reference check.
    mac_feed_references(&plan.text).expect("merged text must parse");
}

#[test]
fn merge_canary_selects_canary_feed() {
    let version = "1.2.3+canary.20260101T000000Z";
    let text = leg_text(version, "HermesBundled", &hash_of(b'C'), &hash_of(b'D'));
    let mut legs = BTreeMap::new();
    legs.insert("arm64-canary-mac.yml".to_string(), text);
    let plan =
        merge_mac_feeds(&legs, "canary.20260101T000000Z-v1.2.3", false, None).expect("canary");
    assert_eq!(plan.key, "releases/darwin/canary/canary-mac.yml");
    assert_eq!(plan.version, version);
}

#[test]
fn merge_light_uses_light_flavor() {
    let (_version, mut legs) = stable_legs("1.2.3");
    let light_text = leg_text("1.2.3", "HermesLight", &hash_of(b'A'), &hash_of(b'B'));
    legs.insert("arm64-stable-mac.yml".to_string(), light_text);
    let plan = merge_mac_feeds(&legs, "v1.2.3", true, None).expect("light");
    assert_eq!(plan.key, "releases/darwin/light/stable/stable-mac.yml");
    assert!(plan.text.contains("HermesLight-1.2.3-mac-arm64.zip"));
}

#[test]
fn merge_archive_keys_namespace() {
    let (_version, legs) = stable_legs("1.2.3");
    let plan = merge_mac_feeds(&legs, "v1.2.3", false, Some("rc.1-v1.2.3")).expect("archive");
    assert!(plan.text.contains("/releases/tag/rc.1-v1.2.3/HermesBundled-1.2.3-mac-arm64.zip"));
    assert_eq!(plan.tag, "v1.2.3");
}

#[test]
fn merge_rejects_wrong_leg_set() {
    let legs = BTreeMap::new();
    assert_eq!(
        merge_mac_feeds(&legs, "v1.2.3", false, None).unwrap_err(),
        "Expected exactly one ARM64 macOS feed"
    );
}

#[test]
fn merge_rejects_version_mismatch() {
    let (_version, legs) = stable_legs("1.2.4");
    assert_eq!(
        merge_mac_feeds(&legs, "v1.2.3", false, None).unwrap_err(),
        "Feed version does not match v1.2.3"
    );
}

#[test]
fn merge_rejects_missing_zip() {
    let text = format!(
        "version: 1.2.3\nfiles:\n  - url: HermesBundled-1.2.3-mac-arm64.dmg\n    sha512: {}\n    size: 5\n",
        hash_of(b'B')
    );
    let mut legs = BTreeMap::new();
    legs.insert("arm64-stable-mac.yml".to_string(), text);
    assert_eq!(
        merge_mac_feeds(&legs, "v1.2.3", false, None).unwrap_err(),
        "Missing native ZIP for arm64"
    );
}

#[test]
fn merge_rejects_wrong_variant() {
    let text = format!(
        "version: 1.2.3\nfiles:\n  - url: HermesBundled-1.2.3-mac-arm64.zip\n    sha512: {}\n    size: 5\n  - url: HermesBundled-1.2.3-mac-x86_64.dmg\n    sha512: {}\n    size: 5\n",
        hash_of(b'A'),
        hash_of(b'B')
    );
    let mut legs = BTreeMap::new();
    legs.insert("arm64-stable-mac.yml".to_string(), text);
    let err = merge_mac_feeds(&legs, "v1.2.3", false, None).unwrap_err();
    assert!(
        err.starts_with("Wrong variant or architecture: "),
        "unexpected: {err:?}"
    );
}

#[test]
fn merge_rejects_invalid_tag() {
    let (_version, legs) = stable_legs("1.2.3");
    assert_eq!(
        merge_mac_feeds(&legs, "not-a-tag", false, None).unwrap_err(),
        "Invalid macOS release tag"
    );
}

#[test]
fn merge_rejects_commit_tag() {
    let version = "1.2.3+commit.20260101T000000Z";
    let text = leg_text(version, "HermesBundled", &hash_of(b'A'), &hash_of(b'B'));
    let mut legs = BTreeMap::new();
    legs.insert("arm64-stable-mac.yml".to_string(), text);
    assert_eq!(
        merge_mac_feeds(&legs, "commit.20260101T000000Z-v1.2.3", false, None).unwrap_err(),
        "Commit builds have no macOS feed"
    );
}

// --- publish_mac_feed ------------------------------------------------------------

#[test]
fn publish_first_write_then_readback() {
    let plan = merge_stable_plan();
    let transport = FakeTransport::with_live(None);
    publish_mac_feed(&plan, &transport).expect("first publish");
    assert_eq!(transport.verifies.borrow().len(), 2);
    assert_eq!(transport.writes.borrow().len(), 1);
    assert_eq!(transport.writes.borrow()[0].2, None);
}

#[test]
fn publish_same_content_is_noop() {
    let plan = merge_stable_plan();
    let transport = FakeTransport::with_live(Some(LiveFeed {
        text: plan.text.clone(),
        etag: "etag-live".to_string(),
    }));
    publish_mac_feed(&plan, &transport).expect("noop");
    assert!(transport.verifies.borrow().is_empty(), "no verify on noop");
    assert!(transport.writes.borrow().is_empty(), "no write on noop");
}

#[test]
fn publish_rejects_downgrade() {
    let plan = merge_stable_plan();
    // Live feed is newer (1.2.4) than the plan (1.2.3).
    let (_v, new_legs) = stable_legs("1.2.4");
    let new_plan = merge_mac_feeds(&new_legs, "v1.2.4", false, None).expect("newer");
    let transport = FakeTransport::with_live(Some(LiveFeed {
        text: new_plan.text.clone(),
        etag: "etag-live".to_string(),
    }));
    assert_eq!(
        publish_mac_feed(&plan, &transport).unwrap_err(),
        "Refusing to move the macOS feed backward"
    );
}

#[test]
fn publish_rejects_same_version_different_artifacts() {
    let plan = merge_stable_plan();
    let mut other_text = plan.text.clone();
    other_text = other_text.replace("size: 12345", "size: 12346");
    // The tampered text still parses (size stays a positive int) but the
    // artifact set differs, so the conditional replace must refuse.
    let transport = FakeTransport::with_live(Some(LiveFeed {
        text: other_text,
        etag: "etag-live".to_string(),
    }));
    // Sanity: tampered live feed parses with the same version.
    let live_version = parse_mac_feed(
        &transport.live.borrow().as_ref().expect("live").text,
    )
    .expect("live parses")
    .get("version")
    .and_then(|v| v.as_str())
    .expect("version")
    .to_string();
    assert_eq!(live_version, plan.version);
    assert_eq!(
        publish_mac_feed(&plan, &transport).unwrap_err(),
        "Refusing to replace published version with different artifacts"
    );
}

#[test]
fn publish_rejects_readback_mismatch() {
    let plan = merge_stable_plan();
    let transport = FakeTransport::with_live(None);
    *transport.corrupt_readback.borrow_mut() = true;
    assert_eq!(
        publish_mac_feed(&plan, &transport).unwrap_err(),
        "macOS feed readback differs from publication"
    );
}

// --- collect + finalize ------------------------------------------------------------

#[test]
fn collect_ignores_non_mac_files() {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(dir.path().join("arm64-stable-mac.yml"), "version: 1.2.3\n").expect("write");
    std::fs::write(dir.path().join("notes.txt"), "hi").expect("write");
    let legs = collect_mac_legs(dir.path()).expect("collect");
    assert_eq!(legs.len(), 1);
    assert!(legs.contains_key("arm64-stable-mac.yml"));
}

#[test]
fn finalize_end_to_end_through_fake_transport() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (_version, legs) = stable_legs("1.2.3");
    for (name, text) in &legs {
        std::fs::write(dir.path().join(name), text).expect("write leg");
    }
    let transport = FakeTransport::with_live(None);
    let key = finalize("v1.2.3", dir.path(), None, None, &transport).expect("finalize");
    assert_eq!(key, "releases/darwin/stable/stable-mac.yml");
    assert_eq!(transport.writes.borrow().len(), 1);
    let live = transport.live.borrow().as_ref().expect("live").text.clone();
    mac_feed_references(&live).expect("published feed parses");
}

#[test]
fn finalize_rejects_unknown_variant() {
    let dir = tempfile::tempdir().expect("tempdir");
    let transport = FakeTransport::with_live(None);
    assert_eq!(
        finalize("v1.2.3", dir.path(), Some("heavy"), None, &transport).unwrap_err(),
        "Unknown macOS variant"
    );
}
