//! Parity oracles for `scripts/ci/archive_inputs.py` @ a6d60ed (210 LOC).
//!
//! Upstream tests live in `tests/scripts/test_archive_inputs.py` (293 LOC).
//! The toolchain-seed and installer cases target `scripts.ci.setup_toolchain`
//! and `pm.install`, which belong to other lanes, so they are not repeated
//! here; every contract this module owns is pinned below: name/URL/kind
//! validation, historical fallback, lock/table selection, digest grouping,
//! fetch-then-verify-then-replace, concurrent staging, failure preservation,
//! and the single-stream read-back.
//!
//! Evidence tier: unit. Command: `cargo test -p hermes-tools --test
//! parity_archive_inputs` (deferred — agent execution disabled).

use hermes_tools::archive_inputs::{
    Archive, ArchiveError, InputKind, InputPin, R2Store, UpstreamFetch, ALL_TARGETS,
    KEY_PREFIX, SCHEMA, TERMUX_TARGET, archive_filename_for_url, download_path,
    encode_key_path, fetch_entry_name, fetch_pin_with, format_stage_line, group_pins,
    historical_url, object_key, pin_from_row, pinned_inputs, rfc3986_encode, stage_inputs,
};
use sha2::{Digest, Sha256};
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Barrier, Mutex};

fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    let digest = hasher.finalize();
    let mut out = String::with_capacity(64);
    for byte in digest {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

fn write_json(path: &Path, value: &serde_json::Value) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).expect("mkdir");
    }
    std::fs::write(
        path,
        serde_json::to_string(value).expect("json"),
    )
    .expect("write");
}

fn write_pins(repo: &Path, packages: serde_json::Value, libs: serde_json::Value) {
    write_json(
        &repo.join("pm").join("lock.json"),
        &serde_json::json!({"schema": 1, "packages": packages}),
    );
    write_json(&repo.join("pm").join("termux_runtime_libs.json"), &libs);
}

fn tool_row(url: &str, body: &[u8]) -> serde_json::Value {
    serde_json::json!({"url": url, "sha256": sha256_hex(body)})
}

// ---------------------------------------------------------------------------
// Constants and pure helpers
// ---------------------------------------------------------------------------

#[test]
fn constants_match_upstream() {
    assert_eq!(TERMUX_TARGET, "linux-arm64-bionic");
    assert_eq!(SCHEMA, 1);
    assert_eq!(KEY_PREFIX, "upstream/sha256/");
    assert_eq!(
        ALL_TARGETS,
        [
            "win32-x64",
            "win32-arm64",
            "linux-x64",
            "linux-arm64",
            "linux-x64-musl",
            "linux-arm64-musl",
            "linux-arm64-bionic",
            "darwin-x64",
            "darwin-arm64",
        ]
    );
}

#[test]
fn object_key_accepts_only_lowercase_sha256() {
    let digest = "a".repeat(64);
    assert_eq!(
        object_key(&digest).expect("key"),
        format!("{KEY_PREFIX}{digest}")
    );
    for bad in ["", "A".repeat(64).as_str(), "g".repeat(64).as_str()] {
        assert!(
            matches!(object_key(bad), Err(ArchiveError::Invalid(_))),
            "sha: {bad:?}"
        );
    }
    assert_eq!(
        object_key("abc").unwrap_err(),
        ArchiveError::Invalid("A pinned input requires a full lowercase SHA256".to_string())
    );
}

#[test]
fn rfc3986_and_key_path_match_upstream_vectors() {
    assert_eq!(rfc3986_encode("abc-_.~"), "abc-_.~");
    assert_eq!(rfc3986_encode("a b"), "a%20b");
    assert_eq!(rfc3986_encode("a/b"), "a%2Fb");
    assert_eq!(encode_key_path("upstream/sha256/abc"), "upstream/sha256/abc");
    assert_eq!(encode_key_path("a b/c"), "a%20b/c");
}

#[test]
fn historical_url_rewrites_only_termux_pool_paths() {
    let good = historical_url(
        "https://packages.termux.dev/apt/termux-main/pool/main/liba/python/python_1_aarch64.deb",
    )
    .expect("rewrite");
    assert_eq!(
        good,
        "https://archive.org/download/termux_pkgs_archive_liba/python/python_1_aarch64.deb"
    );
    assert_eq!(historical_url("https://example.com/x.deb"), None);
    assert_eq!(historical_url("http://packages.termux.dev/apt/termux-main/pool/main/a/b/c"), None);
    assert_eq!(
        historical_url("https://packages.termux.dev/apt/termux-main/pool/main/a/b"),
        None
    );
    assert_eq!(
        historical_url("https://packages.termux.dev/apt/termux-main/pool/main/a/b/c/d"),
        None
    );
    assert_eq!(
        historical_url("https://packages.termux.dev/apt/termux-main/pool/main/a/../c"),
        None
    );
    assert_eq!(
        historical_url("https://packages.termux.dev/apt/termux-main/pool/main//b/c"),
        None
    );
}

#[test]
fn input_pin_validation_mirrors_post_init() {
    let digest = sha256_hex(b"x");
    let url = "https://upstream.test/x.zip";
    assert!(InputPin::new("a", url, &digest, "tool").is_ok());
    assert!(InputPin::new("a0+_.@-b", url, &digest, "library").is_ok());
    assert_eq!(
        InputPin::new("", url, &digest, "tool").unwrap_err(),
        ArchiveError::Invalid("Invalid input name: ''".to_string())
    );
    assert_eq!(
        InputPin::new("bad name", url, &digest, "tool").unwrap_err(),
        ArchiveError::Invalid("Invalid input name: 'bad name'".to_string())
    );
    assert_eq!(
        InputPin::new("a", "http://example.com/x", &digest, "tool").unwrap_err(),
        ArchiveError::Invalid("a: pinned input needs an HTTPS URL".to_string())
    );
    assert!(InputPin::new("a", "http://127.0.0.1/x", &digest, "tool").is_ok());
    assert!(InputPin::new("a", "http://localhost/x", &digest, "tool").is_ok());
    assert_eq!(
        InputPin::new("a", "https://user@example.com/x", &digest, "tool").unwrap_err(),
        ArchiveError::Invalid("a: pinned input needs an HTTPS URL".to_string())
    );
    assert_eq!(
        InputPin::new("a", url, &digest, "mirror").unwrap_err(),
        ArchiveError::Invalid("Invalid input kind: mirror".to_string())
    );
    assert_eq!(
        InputPin::new("a", url, "xyz", "tool").unwrap_err(),
        ArchiveError::Invalid(
            "A pinned input requires a full lowercase SHA256".to_string()
        )
    );
    assert!(InputKind::parse("library").is_ok());
    assert!(InputKind::parse("license").is_ok());
    assert!(InputKind::parse("tool").is_ok());
    assert_eq!(InputKind::Tool.as_str(), "tool");
}

#[test]
fn pin_from_row_rejects_shapes_before_validating_contents() {
    let digest = sha256_hex(b"x");
    let good = serde_json::json!({"url": "https://upstream.test/x.zip", "sha256": digest});
    assert_eq!(
        pin_from_row("n@t", &good, InputKind::Tool)
            .expect("pin")
            .kind,
        InputKind::Tool
    );
    for bad in [
        serde_json::json!({}),
        serde_json::json!({"url": "https://u/x.zip"}),
        serde_json::json!({"url": 1, "sha256": digest}),
        serde_json::json!([1, 2]),
    ] {
        let error = if bad.get("sha256").and_then(|value| value.as_str()).is_none()
            && bad.get("url").and_then(|value| value.as_str()).is_some()
        {
            ArchiveError::Invalid(
                "A pinned input requires a full lowercase SHA256".to_string(),
            )
        } else {
            ArchiveError::Invalid("n: invalid pinned input row".to_string())
        };
        assert_eq!(pin_from_row("n", &bad, InputKind::Tool).unwrap_err(), error);
    }
}

#[test]
fn download_path_filename_and_entry_names_match_upstream() {
    let payload = Path::new("/tmp/payload");
    assert_eq!(
        download_path(payload, "lib"),
        PathBuf::from("/tmp/payload/.work/runtime-libs/dl/lib.deb")
    );
    assert_eq!(
        archive_filename_for_url("https://upstream.test/a/tool.zip").expect("name"),
        "tool.zip"
    );
    for bad in [
        "https://upstream.test/a/",
        "https://upstream.test/a/.",
        "https://upstream.test/a/..",
        "https://upstream.test/a/bad\\name",
    ] {
        assert_eq!(
            archive_filename_for_url(bad).unwrap_err(),
            ArchiveError::Invalid(format!("Invalid archive filename: {bad}"))
        );
    }
    let digest = "b".repeat(64);
    assert_eq!(
        fetch_entry_name(&digest).expect("entry"),
        format!("fetch-{digest}")
    );
    assert!(matches!(
        fetch_entry_name("xyz"),
        Err(ArchiveError::Invalid(_))
    ));
}

#[test]
fn grouping_preserves_first_seen_digest_order() {
    let digest_a = sha256_hex(b"a");
    let digest_b = sha256_hex(b"b");
    let pins = vec![
        InputPin::new("one", "https://upstream.test/1.zip", &digest_a, "tool").expect("pin"),
        InputPin::new("two", "https://upstream.test/2.zip", &digest_b, "library")
            .expect("pin"),
        InputPin::new("one-alias", "https://upstream.test/3.zip", &digest_a, "library")
            .expect("pin"),
    ];
    let groups = group_pins(&pins);
    assert_eq!(groups.len(), 2);
    let keys: Vec<&str> = groups.keys().map(String::as_str).collect();
    assert_eq!(keys, vec![digest_a.as_str(), digest_b.as_str()]);
    assert_eq!(groups[&digest_a].len(), 2);
    assert_eq!(
        format_stage_line("one", "upstream", &digest_a),
        format!("  one: upstream -> {KEY_PREFIX}{digest_a}")
    );
}

// ---------------------------------------------------------------------------
// Lock/table selection (upstream test_target_selection_*)
// ---------------------------------------------------------------------------

#[test]
fn target_selection_preserves_multi_archive_and_any_fallback() {
    let tmp = tempfile::tempdir().expect("tmp");
    let repo = tmp.path();
    let row = |name: &str| {
        serde_json::json!({
            "url": format!("https://upstream.test/{name}.zip"),
            "sha256": sha256_hex(name.as_bytes()),
        })
    };
    let packages = serde_json::json!({
        "engine": {"version": "1", "artifacts": {
            "win32-x64": [row("engine"), row("cudart")],
            "linux-x64": row("linux"),
        }},
        "portable": {"version": "1", "artifacts": {"any": row("portable")}},
        "container": {"version": "1", "artifacts": {"linux-arm64-bionic": {
            "url": format!("docker://termux/termux-docker@sha256:{}", "a".repeat(64)),
        }}},
    });
    let lib = row("lib");
    write_pins(
        repo,
        packages,
        serde_json::json!({"libs": {"lib": lib.clone()}, "licenses": row("license")}),
    );
    let win: BTreeSet<String> = pinned_inputs(repo, Some("win32-x64"), None)
        .expect("win")
        .into_iter()
        .map(|pin| pin.sha256)
        .collect();
    assert_eq!(
        win,
        ["engine", "cudart", "portable"]
            .iter()
            .map(|name| sha256_hex(name.as_bytes()))
            .collect::<BTreeSet<_>>()
    );
    let bionic: BTreeSet<String> = pinned_inputs(repo, Some("linux-arm64-bionic"), None)
        .expect("bionic")
        .into_iter()
        .map(|pin| pin.sha256)
        .collect();
    assert_eq!(
        bionic,
        ["portable", "lib", "license"]
            .iter()
            .map(|name| sha256_hex(name.as_bytes()))
            .collect::<BTreeSet<_>>()
    );
    let all: BTreeSet<String> = pinned_inputs(repo, None, None)
        .expect("all")
        .into_iter()
        .map(|pin| pin.sha256)
        .collect();
    assert_eq!(
        all,
        ["engine", "cudart", "portable", "linux", "lib", "license"]
            .iter()
            .map(|name| sha256_hex(name.as_bytes()))
            .collect::<BTreeSet<_>>()
    );
    assert!(pinned_inputs(repo, Some("nope-target"), None).is_err());
    let mut subset = BTreeSet::new();
    subset.insert("portable".to_string());
    let only = pinned_inputs(repo, None, Some(&subset)).expect("subset");
    assert_eq!(only.len(), 1);
    assert_eq!(only[0].name, "portable@any");
}

#[test]
fn invalid_pins_fail_without_rewriting_authority() {
    let tmp = tempfile::tempdir().expect("tmp");
    let repo = tmp.path();
    for bad in [
        serde_json::json!({}),
        serde_json::json!({"url": "https://u/file.zip"}),
        serde_json::json!({"url": "http://u/file.zip", "sha256": "a".repeat(64)}),
        serde_json::json!({"url": "https://u/file.zip", "sha256": " A ".to_string()}),
    ] {
        write_pins(
            repo,
            serde_json::json!({"bad": {"version": "1", "artifacts": {"any": bad}}}),
            serde_json::json!({"libs": {}}),
        );
        let lock_path = repo.join("pm").join("lock.json");
        let before = std::fs::read(&lock_path).expect("read");
        assert!(pinned_inputs(repo, None, None).is_err());
        assert_eq!(std::fs::read(&lock_path).expect("read"), before);
    }
}

// ---------------------------------------------------------------------------
// Fakes (test doubles stay in tests/, never in production)
// ---------------------------------------------------------------------------

struct FakeR2 {
    store: Mutex<HashMap<String, Vec<u8>>>,
    puts: Mutex<Vec<String>>,
    gets: Mutex<Vec<String>>,
    heads: Mutex<Vec<String>>,
    deny_head: Mutex<Option<u16>>,
    head_barrier: Mutex<Option<Arc<Barrier>>>,
    corrupt_after_put: Mutex<HashMap<String, Vec<u8>>>,
}

impl FakeR2 {
    fn seeded(pairs: Vec<(String, Vec<u8>)>) -> Self {
        Self {
            store: Mutex::new(pairs.into_iter().collect()),
            puts: Mutex::new(Vec::new()),
            gets: Mutex::new(Vec::new()),
            heads: Mutex::new(Vec::new()),
            deny_head: Mutex::new(None),
            head_barrier: Mutex::new(None),
            corrupt_after_put: Mutex::new(HashMap::new()),
        }
    }
}

impl R2Store for FakeR2 {
    fn head_size(&self, key: &str) -> Result<Option<u64>, ArchiveError> {
        self.heads.lock().expect("lock").push(key.to_string());
        if let Some(barrier) = self.head_barrier.lock().expect("lock").clone() {
            barrier.wait();
        }
        if let Some(status) = *self.deny_head.lock().expect("lock") {
            return Err(ArchiveError::Transport(
                status,
                format!("R2 HEAD {key} -> {status}"),
            ));
        }
        Ok(self
            .store
            .lock()
            .expect("lock")
            .get(key)
            .map(|bytes| bytes.len() as u64))
    }

    fn put_if_absent(&self, key: &str, file: &Path) -> Result<(), ArchiveError> {
        self.puts.lock().expect("lock").push(key.to_string());
        let bytes = std::fs::read(file).expect("read local");
        let mut store = self.store.lock().expect("lock");
        store.entry(key.to_string()).or_insert(bytes);
        if let Some(corrupt) = self.corrupt_after_put.lock().expect("lock").get(key) {
            store.insert(key.to_string(), corrupt.clone());
        }
        Ok(())
    }

    fn download_verified(
        &self,
        key: &str,
        dest: &Path,
        expected_size: u64,
        expected_sha256: &str,
    ) -> Result<(), ArchiveError> {
        self.gets.lock().expect("lock").push(key.to_string());
        let bytes = self
            .store
            .lock()
            .expect("lock")
            .get(key)
            .cloned()
            .ok_or_else(|| ArchiveError::Transport(404, format!("R2 GET {key} -> 404")))?;
        if bytes.len() as u64 != expected_size || sha256_hex(&bytes) != expected_sha256 {
            return Err(ArchiveError::Hash(format!("checksum mismatch: {key}")));
        }
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent).expect("mkdir");
        }
        std::fs::write(dest, &bytes).expect("write");
        Ok(())
    }
}

struct FakeUpstream {
    files: Mutex<HashMap<String, Vec<u8>>>,
}

impl FakeUpstream {
    fn seeded(pairs: Vec<(String, Vec<u8>)>) -> Self {
        Self {
            files: Mutex::new(pairs.into_iter().collect()),
        }
    }
}

impl UpstreamFetch for FakeUpstream {
    fn fetch(&self, url: &str, dest: &Path, expected_sha256: &str) -> Result<(), ArchiveError> {
        let bytes = self
            .files
            .lock()
            .expect("lock")
            .get(url)
            .cloned()
            .ok_or_else(|| {
                ArchiveError::Transport(404, format!("GET {url} -> 404"))
            })?;
        if sha256_hex(&bytes) != expected_sha256 {
            return Err(ArchiveError::Hash(format!("checksum mismatch: {url}")));
        }
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent).expect("mkdir");
        }
        std::fs::write(dest, &bytes).expect("write");
        Ok(())
    }
}

fn test_archive() -> Archive {
    Archive::new("https://r2.test", "bucket")
}

fn tool_pin(name: &str, url: &str, body: &[u8]) -> InputPin {
    InputPin::new(name, url, &sha256_hex(body), "tool").expect("pin")
}

// ---------------------------------------------------------------------------
// Fetch: miss, hit, corruption, racing, history
// ---------------------------------------------------------------------------

#[test]
fn miss_then_hit_use_the_same_archived_bytes() {
    let tmp = tempfile::tempdir().expect("tmp");
    let body = b"pinned library".to_vec();
    let url = "https://upstream.test/lib.deb";
    let digest = sha256_hex(&body);
    let pin = tool_pin("lib", url, &body);
    let r2 = FakeR2::seeded(Vec::new());
    let upstream = FakeUpstream::seeded(vec![(url.to_string(), body.clone())]);
    let archive = test_archive();
    let first = tmp.path().join("first.bin");
    assert_eq!(
        hermes_tools::archive_inputs::fetch_pin(&archive, &r2, &upstream, &pin, &first)
            .expect("fetch"),
        "upstream"
    );
    assert_eq!(std::fs::read(&first).expect("read"), body);
    assert_eq!(r2.puts.lock().expect("lock").len(), 1);
    let second = tmp.path().join("second.bin");
    assert_eq!(
        hermes_tools::archive_inputs::fetch_pin(&archive, &r2, &upstream, &pin, &second)
            .expect("fetch"),
        "R2"
    );
    assert_eq!(std::fs::read(&second).expect("read"), body);
}

#[test]
fn corrupt_or_denied_archive_never_publishes_a_destination() {
    let body = b"pinned library".to_vec();
    let digest = sha256_hex(&body);
    let key = object_key(&digest).expect("key");
    let url = "https://upstream.test/lib.deb";
    let pin = tool_pin("lib", url, &body);
    let archive = test_archive();
    // upstream-hash: the origin serves corrupt bytes.
    {
        let tmp = tempfile::tempdir().expect("tmp");
        let r2 = FakeR2::seeded(Vec::new());
        let upstream = FakeUpstream::seeded(vec![(url.to_string(), b"corrupt".to_vec())]);
        let dest = tmp.path().join("out.bin");
        std::fs::write(&dest, b"old").expect("write");
        assert!(matches!(
            hermes_tools::archive_inputs::fetch_pin(&archive, &r2, &upstream, &pin, &dest),
            Err(ArchiveError::Hash(_))
        ));
        assert_eq!(std::fs::read(&dest).expect("read"), b"old".to_vec());
        assert!(r2.puts.lock().expect("lock").is_empty());
    }
    // r2-hash: the archive holds corrupt bytes.
    {
        let tmp = tempfile::tempdir().expect("tmp");
        let r2 = FakeR2::seeded(vec![(key.clone(), b"corrupt".to_vec())]);
        let upstream = FakeUpstream::seeded(vec![(url.to_string(), body.clone())]);
        let dest = tmp.path().join("out.bin");
        std::fs::write(&dest, b"old").expect("write");
        assert!(matches!(
            hermes_tools::archive_inputs::fetch_pin(&archive, &r2, &upstream, &pin, &dest),
            Err(ArchiveError::Hash(_))
        ));
        assert_eq!(std::fs::read(&dest).expect("read"), b"old".to_vec());
        assert!(r2.puts.lock().expect("lock").is_empty());
    }
    // r2-permission: HEAD is denied.
    {
        let tmp = tempfile::tempdir().expect("tmp");
        let r2 = FakeR2::seeded(Vec::new());
        *r2.deny_head.lock().expect("lock") = Some(403);
        let upstream = FakeUpstream::seeded(vec![(url.to_string(), body.clone())]);
        let dest = tmp.path().join("out.bin");
        std::fs::write(&dest, b"old").expect("write");
        assert!(matches!(
            hermes_tools::archive_inputs::fetch_pin(&archive, &r2, &upstream, &pin, &dest),
            Err(ArchiveError::Transport(403, _))
        ));
        assert_eq!(std::fs::read(&dest).expect("read"), b"old".to_vec());
        assert!(r2.puts.lock().expect("lock").is_empty());
    }
    // readback: the stored bytes change between PUT and GET.
    {
        let tmp = tempfile::tempdir().expect("tmp");
        let r2 = FakeR2::seeded(Vec::new());
        r2.corrupt_after_put
            .lock()
            .expect("lock")
            .insert(key.clone(), vec![120; body.len()]);
        let upstream = FakeUpstream::seeded(vec![(url.to_string(), body.clone())]);
        let dest = tmp.path().join("out.bin");
        std::fs::write(&dest, b"old").expect("write");
        assert!(matches!(
            hermes_tools::archive_inputs::fetch_pin(&archive, &r2, &upstream, &pin, &dest),
            Err(ArchiveError::Hash(_))
        ));
        assert_eq!(std::fs::read(&dest).expect("read"), b"old".to_vec());
        assert_eq!(r2.puts.lock().expect("lock").len(), 1);
    }
}

#[test]
fn racing_misses_verify_the_immutable_winner() {
    use std::thread::scope;
    let tmp = tempfile::tempdir().expect("tmp");
    let body = b"pinned library".to_vec();
    let url = "https://upstream.test/lib.deb";
    let pin = tool_pin("lib", url, &body);
    let r2 = FakeR2::seeded(Vec::new());
    *r2.head_barrier.lock().expect("lock") = Some(Arc::new(Barrier::new(2)));
    let upstream = FakeUpstream::seeded(vec![(url.to_string(), body.clone())]);
    let archive = test_archive();
    let first = tmp.path().join("race-0");
    let second = tmp.path().join("race-1");
    let (left, right) = scope(|s| {
        let left = s.spawn(|| {
            hermes_tools::archive_inputs::fetch_pin(&archive, &r2, &upstream, &pin, &first)
        });
        let right = s.spawn(|| {
            hermes_tools::archive_inputs::fetch_pin(&archive, &r2, &upstream, &pin, &second)
        });
        (
            left.join().expect("fetch"),
            right.join().expect("fetch"),
        )
    });
    assert_eq!(left, "upstream");
    assert_eq!(right, "upstream");
    assert_eq!(std::fs::read(&first).expect("read"), body);
    assert_eq!(std::fs::read(&second).expect("read"), body);
}

#[test]
fn historical_recovery_keeps_the_original_digest() {
    let tmp = tempfile::tempdir().expect("tmp");
    let body = b"pinned library".to_vec();
    let pin = tool_pin("lib", "https://upstream.test/gone.deb", &body);
    let r2 = FakeR2::seeded(Vec::new());
    let upstream =
        FakeUpstream::seeded(vec![("https://upstream.test/lib.deb".to_string(), body.clone())]);
    let archive = test_archive();
    let dest = tmp.path().join("recovered");
    let origin = fetch_pin_with(
        &archive,
        &r2,
        &upstream,
        &pin,
        &dest,
        |_| Some("https://upstream.test/lib.deb".to_string()),
    )
    .expect("fetch");
    assert_eq!(origin, "historical archive");
    assert_eq!(std::fs::read(&dest).expect("read"), body);
}

// ---------------------------------------------------------------------------
// Staging: groups, seeding, failure preservation, single stream
// ---------------------------------------------------------------------------

#[test]
fn all_digests_start_together_and_seed_every_reference() {
    let tmp = tempfile::tempdir().expect("tmp");
    let archive = test_archive();
    let r2 = FakeR2::seeded(Vec::new());
    *r2.head_barrier.lock().expect("lock") = Some(Arc::new(Barrier::new(9)));
    let mut files = Vec::new();
    let mut pins = Vec::new();
    for index in 0..9 {
        let name = format!("input-{index}");
        let body = format!("distinct pinned bytes {index}").into_bytes();
        let url = format!("https://upstream.test/{name}.deb");
        files.push((url.clone(), body.clone()));
        let digest = sha256_hex(&body);
        pins.push(InputPin::new(&name, &url, &digest, "tool").expect("pin"));
        pins.push(InputPin::new(&name, &url, &digest, "library").expect("pin"));
        pins.push(
            InputPin::new(&format!("{name}-alias"), &url, &digest, "library").expect("pin"),
        );
    }
    let upstream = FakeUpstream::seeded(files.clone());
    let store = tmp.path().join("tools");
    let payload = tmp.path().join("payload");
    let count = stage_inputs(
        &pins,
        &archive,
        &r2,
        &upstream,
        Some(&store),
        Some(&payload),
    )
    .expect("stage");
    assert_eq!(count, 9);
    assert_eq!(r2.puts.lock().expect("lock").len(), 9);
    for (url, body) in &files {
        let digest = sha256_hex(body);
        let key = object_key(&digest).expect("key");
        assert_eq!(
            r2.store.lock().expect("lock").get(&key).expect("stored"),
            body
        );
        let name = url.rsplit('/').next().expect("name").replace(".deb", "");
        let entry_file = store.join(format!("fetch-{digest}")).join(format!("{name}.deb"));
        assert_eq!(std::fs::read(&entry_file).expect("read"), *body);
        assert_eq!(
            std::fs::read(download_path(&payload, &name)).expect("read"),
            *body
        );
        assert_eq!(
            std::fs::read(download_path(&payload, &format!("{name}-alias"))).expect("read"),
            *body
        );
    }
}

#[test]
fn parallel_readback_failure_preserves_destination() {
    let tmp = tempfile::tempdir().expect("tmp");
    let archive = test_archive();
    let good_body = b"good".to_vec();
    let good_digest = sha256_hex(&good_body);
    let good_key = object_key(&good_digest).expect("key");
    let bad_body = b"bad".to_vec();
    let bad_digest = sha256_hex(&bad_body);
    let bad_key = object_key(&bad_digest).expect("key");
    let r2 = FakeR2::seeded(vec![
        (good_key, good_body.clone()),
        (bad_key, b"xxx".to_vec()),
    ]);
    *r2.head_barrier.lock().expect("lock") = Some(Arc::new(Barrier::new(2)));
    let upstream = FakeUpstream::seeded(Vec::new());
    let good_pin = tool_pin("good", "https://upstream.test/good.deb", &good_body);
    let bad_pin = tool_pin("bad", "https://upstream.test/bad.deb", &bad_body);
    // Payload preseds a destination the failing digest must not clobber.
    let payload = tmp.path().join("payload");
    let preserved = download_path(&payload, "bad");
    std::fs::create_dir_all(preserved.parent().expect("parent")).expect("mkdir");
    std::fs::write(&preserved, b"existing destination").expect("write");
    let store = tmp.path().join("tools");
    let error = stage_inputs(
        &[good_pin, bad_pin],
        &archive,
        &r2,
        &upstream,
        Some(&store),
        Some(&payload),
    )
    .expect_err("must fail");
    assert!(matches!(error, ArchiveError::Hash(_)));
    assert!(format!("{error}").contains("checksum mismatch"));
    assert_eq!(
        std::fs::read(&preserved).expect("read"),
        b"existing destination"
    );
    assert!(!store.join(format!("fetch-{bad_digest}")).exists());
    assert_eq!(
        std::fs::read(download_path(&payload, "good")).expect("read"),
        good_body
    );
}

#[test]
fn archive_fetch_stays_single_stream_for_large_inputs() {
    let tmp = tempfile::tempdir().expect("tmp");
    let body = vec![7u8; 3 * 1024 + 55];
    let digest = sha256_hex(&body);
    let key = object_key(&digest).expect("key");
    let r2 = FakeR2::seeded(vec![(key, body.clone())]);
    let upstream = FakeUpstream::seeded(Vec::new());
    let pin = tool_pin("large-tool", "https://upstream.test/large.bin", &body);
    let dest = tmp.path().join("large.bin");
    let origin =
        hermes_tools::archive_inputs::fetch_pin(&test_archive(), &r2, &upstream, &pin, &dest)
            .expect("fetch");
    assert_eq!(origin, "R2");
    assert_eq!(std::fs::read(&dest).expect("read"), body);
    assert_eq!(r2.gets.lock().expect("lock").len(), 1);
}

#[test]
fn stage_empty_group_list_returns_zero() {
    let archive = test_archive();
    let r2 = FakeR2::seeded(Vec::new());
    let upstream = FakeUpstream::seeded(Vec::new());
    assert_eq!(
        stage_inputs(&[], &archive, &r2, &upstream, None, None).expect("empty"),
        0
    );
}

#[test]
fn committed_selection_matches_every_http_pin() {
    let tmp = tempfile::tempdir().expect("tmp");
    let repo = tmp.path();
    let row = |name: &str| tool_row(&format!("https://upstream.test/{name}.zip"), name.as_bytes());
    write_pins(
        repo,
        serde_json::json!({
            "pkg": {"version": "1", "artifacts": {"any": row("pkg")}},
        }),
        serde_json::json!({"libs": {"lib": row("lib")}, "licenses": row("license")}),
    );
    let expected: BTreeSet<String> = ["pkg", "lib", "license"]
        .iter()
        .map(|name| sha256_hex(name.as_bytes()))
        .collect();
    let found: BTreeSet<String> = pinned_inputs(repo, None, None)
        .expect("pins")
        .into_iter()
        .map(|pin| pin.sha256)
        .collect();
    assert_eq!(found, expected);
}
