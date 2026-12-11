//! Parity oracles for `scripts/releases/handoff.py` @ `a6d60ed`.
//!
//! Upstream coverage: `tests/scripts/test_release_handoff.py` — stage/fetch
//! bind tag, commit and files without feed writes; failed stages never
//! publish a receipt; shared receipt files download once and conflicts leave
//! targets intact; commit identity and simultaneous namespaces; public
//! downloads without credentials; unsafe origins/paths/redirects refused; the
//! commit-claim dispatch stages under its claim tag. The `r2_server` HTTP
//! double is replaced by [`FakeTransport`], an in-memory [`HandoffTransport`]
//! with the same contract (immutable puts, identical-retry reuse,
//! verify-before-write downloads). Extra tests below pin the CLI refusal
//! table, the channel-request validators, the canonical receipt JSON bytes,
//! the identity matrix, and the glob/fnmatch selection rules — same upstream
//! behavior, no new assertions beyond what the module promises.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use hermes_tools::releases_handoff as m;
use serde_json::{json, Map, Value};

/// In-memory `r2_server`: immutable store, ordered puts, call journal.
#[derive(Debug, Default)]
struct FakeTransport {
    store: BTreeMap<String, Vec<u8>>,
    puts: Vec<String>,
    gets: Vec<String>,
    public_gets: Vec<(String, String)>,
    downloads: Vec<(Option<String>, String)>,
    fail_put: Option<String>,
    public_status: Option<u16>,
}

impl FakeTransport {
    fn receipt(&self, key: &str) -> Map<String, Value> {
        match serde_json::from_slice(&self.store[key]) {
            Ok(Value::Object(receipt)) => receipt,
            other => panic!("receipt at {key} is not a JSON object: {other:?}"),
        }
    }

    fn verify_then_write(
        &mut self,
        base: Option<&str>,
        key: &str,
        dest: &Path,
        expected_size: u64,
        expected_sha256: &str,
    ) -> Result<(), m::HandoffError> {
        self.downloads.push((base.map(str::to_string), key.to_string()));
        let bytes = self.store.get(key).cloned().ok_or_else(|| {
            m::HandoffError::Transport(m::TransportFailure::new("GET", key, 404, ""))
        })?;
        if bytes.len() as u64 != expected_size || sha_hex(&bytes) != expected_sha256 {
            return Err(m::HandoffError::ChecksumMismatch(key.to_string()));
        }
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent).expect("fake download parent");
        }
        std::fs::write(dest, bytes).expect("fake download write");
        Ok(())
    }
}

fn sha_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    format!("{:x}", Sha256::digest(bytes))
}

impl m::HandoffTransport for FakeTransport {
    fn put_immutable_file(&mut self, key: &str, file: &Path) -> Result<(), m::HandoffError> {
        if self.fail_put.as_deref() == Some(key) {
            return Err(m::HandoffError::Transport(m::TransportFailure::new(
                "PUT", key, 500, "boom",
            )));
        }
        let bytes = std::fs::read(file).expect("fake put reads staged file");
        match self.store.get(key) {
            // PARITY: `put_object` 412 reuse — identical retries pass.
            Some(existing) if *existing == bytes => Ok(()),
            // PARITY: `verify_remote_artifact` — different bytes fail.
            Some(_) => Err(m::HandoffError::ChecksumMismatch(key.to_string())),
            None => {
                self.store.insert(key.to_string(), bytes);
                self.puts.push(key.to_string());
                Ok(())
            }
        }
    }

    fn get(&mut self, key: &str) -> Result<Option<Vec<u8>>, m::HandoffError> {
        self.gets.push(key.to_string());
        Ok(self.store.get(key).cloned())
    }

    fn get_public(&mut self, base: &str, key: &str) -> Result<Vec<u8>, m::HandoffError> {
        self.public_gets.push((base.to_string(), key.to_string()));
        if let Some(status) = self.public_status {
            return Err(m::HandoffError::Transport(m::TransportFailure::new(
                "GET", key, status, "",
            )));
        }
        self.store.get(key).cloned().ok_or_else(|| {
            m::HandoffError::Transport(m::TransportFailure::new("GET", key, 404, ""))
        })
    }

    fn download(
        &mut self,
        key: &str,
        dest: &Path,
        expected_size: u64,
        expected_sha256: &str,
    ) -> Result<(), m::HandoffError> {
        self.verify_then_write(None, key, dest, expected_size, expected_sha256)
    }

    fn download_public(
        &mut self,
        base: &str,
        key: &str,
        dest: &Path,
        expected_size: u64,
        expected_sha256: &str,
    ) -> Result<(), m::HandoffError> {
        self.verify_then_write(Some(base), key, dest, expected_size, expected_sha256)
    }
}

fn commit() -> String {
    "a".repeat(40)
}

fn build_root(dir: &Path) -> PathBuf {
    let root = dir.join("built");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("app.msix"), vec![b'x'; 9000]).unwrap();
    std::fs::write(root.join("Store-app.msix"), b"store transport fixture").unwrap();
    std::fs::write(root.join("metadata-windows-x64.json"), "{}").unwrap();
    let nested = root.join("apt").join("pool build").join("InRelease");
    std::fs::create_dir_all(nested.parent().unwrap()).unwrap();
    std::fs::write(&nested, b"APT index transport fixture").unwrap();
    root
}

fn built_files(root: &Path) -> Vec<String> {
    let mut files = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                stack.push(path);
            } else {
                files.push(
                    path.strip_prefix(root)
                        .unwrap()
                        .to_string_lossy()
                        .replace('\\', "/"),
                );
            }
        }
    }
    files.sort();
    files
}

fn not_missing_receipt(err: &m::HandoffError) -> bool {
    !matches!(err, m::HandoffError::MissingReceipt(_))
}

// ---------------------------------------------------------------------------
// Identity matrix
// ---------------------------------------------------------------------------

#[test]
fn identity_accepts_stable_canary_attempt_and_commit_tags() {
    for tag in [
        "v1.2.3",
        "canary.20260908T232538Z-v1.2.3",
        "rc.1-v1.2.3",
        "commit.20260908T232538Z-v1.2.3",
    ] {
        m::validate_identity(tag, &commit(), "win32-x64").unwrap();
    }
}

#[test]
fn identity_refuses_bad_tags_commits_and_names() {
    for tag in [
        "1.2.3",
        "v1.2",
        "v1.2.3.4",
        "v2026.9.24",
        "rc.0-v1.2.3",
        "rc.01-v1.2.3",
        "rc.x-v1.2.3",
        "canary.20260908T232538Z-v1.2",
        "../v1.2.3",
        "",
    ] {
        assert!(
            m::validate_identity(tag, &commit(), "win32-x64").is_err(),
            "tag accepted: {tag}"
        );
    }
    assert!(m::validate_identity("v1.2.3", &"b".repeat(39), "win32-x64").is_err());
    assert!(m::validate_identity("v1.2.3", &"g".repeat(40), "win32-x64").is_err());
    assert!(m::validate_identity("v1.2.3", &commit(), "Bad Name").is_err());
    assert!(m::validate_identity("v1.2.3", &commit(), "").is_err());
}

#[test]
fn release_version_shapes_match_update_channel() {
    assert_eq!(m::release_version("v1.2.3").as_deref(), Some("1.2.3"));
    assert_eq!(
        m::release_version("canary.20260908T232538Z-v1.2.3").as_deref(),
        Some("1.2.3+canary.20260908T232538Z")
    );
    assert_eq!(
        m::release_version("commit.20260908T232538Z-v1.2.3").as_deref(),
        Some("1.2.3+commit.20260908T232538Z")
    );
    assert_eq!(m::release_version("rc.1-v1.2.3"), None);
    assert!(m::is_commit_tag("commit.20260908T232538Z-v1.2.3"));
    assert!(!m::is_commit_tag("v1.2.3"));
    assert_eq!(
        m::parse_attempt_ref("rc.1-v1.2.3"),
        Some(("1.2.3".to_string(), 1))
    );
    assert_eq!(m::parse_attempt_ref("rc.0-v1.2.3"), None);
    assert!(m::is_release_version("1.2.3"));
    assert!(m::is_release_version("1.2.3+canary.20260908T232538Z"));
    assert!(!m::is_release_version("1.2.3+commit.20260908T232538Z"));
    assert_eq!(m::receipt_name("win32-x64"), "handoff-win32-x64.json");
}

#[test]
fn commit_identity_matrix() {
    for bad in ["abc".to_string(), "a".repeat(39), "g".repeat(40), String::new()] {
        assert!(
            m::validate_commit_identity(&bad, "win32-x64").is_err(),
            "commit accepted: {bad}"
        );
    }
    assert!(m::validate_commit_identity(&commit(), "Bad Name").is_err());
    assert!(m::validate_commit_identity(&commit(), "win32-x64").is_ok());
    assert_eq!(
        m::commit_prefix_for(&commit()).unwrap(),
        format!("releases/commit/{}/", commit())
    );
}

// ---------------------------------------------------------------------------
// Stage + fetch bind tag, commit and files
// ---------------------------------------------------------------------------

#[test]
fn stage_and_fetch_bind_tag_commit_and_files() {
    for tag in [Some("v1.2.3".to_string()), None] {
        let dir = tempfile::tempdir().unwrap();
        let root = build_root(dir.path());
        let mut transport = FakeTransport::default();
        let name = "win32-x64".to_string();
        let includes = vec![
            "*.msix".to_string(),
            "metadata-*.json".to_string(),
            "apt/**/*".to_string(),
        ];
        let receipt = match &tag {
            Some(tag) => m::stage(tag, &commit(), &name, &root, &includes, &mut transport).unwrap(),
            None => m::stage_commit_build(&commit(), &name, &root, &includes, &mut transport).unwrap(),
        };
        let prefix = match &tag {
            Some(tag) => format!("releases/tag/{tag}/"),
            None => format!("releases/commit/{}/", commit()),
        };
        let receipt_key = prefix.clone() + "handoff-win32-x64.json";
        assert_eq!(
            receipt.get("schema").and_then(Value::as_u64),
            Some(if tag.is_some() { 1 } else { 2 })
        );
        assert_eq!(receipt.get("commit").and_then(Value::as_str), Some(commit()).as_deref());
        if let Some(tag) = &tag {
            assert_eq!(receipt.get("tag").and_then(Value::as_str), Some(tag.as_str()));
        } else {
            assert!(!receipt.contains_key("tag"));
        }
        let stored = transport.receipt(&receipt_key);
        assert_eq!(stored, receipt);
        let mut expected = built_files(&root);
        expected.sort();
        let mut actual: Vec<String> = receipt["files"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| row["path"].as_str().unwrap().to_string())
            .collect();
        actual.sort();
        assert_eq!(actual, expected);
        assert!(transport.store.keys().all(|key| key.starts_with(&prefix)));
        assert_eq!(transport.puts.last().unwrap(), &receipt_key);

        // Re-staging identical bytes passes (immutable reuse).
        let again = match &tag {
            Some(tag) => m::stage(tag, &commit(), &name, &root, &includes, &mut transport).unwrap(),
            None => m::stage_commit_build(&commit(), &name, &root, &includes, &mut transport).unwrap(),
        };
        assert_eq!(again, receipt);

        // Fetch with an include filter downloads only the subset, then the
        // rest, and writes local receipt copies.
        let downloaded = dir.path().join("downloaded");
        let mut fetch = |target: &Path, includes: Option<&[String]>| match &tag {
            Some(tag) => {
                m::fetch(tag, &commit(), &[name.clone()], target, includes, None, true, &mut transport)
            }
            None => m::fetch_commit_build(&commit(), &[name.clone()], target, includes, None, &mut transport),
        };
        fetch(
            &downloaded,
            Some(&["*.msix".to_string()]),
        )
        .unwrap();
        assert_eq!(
            std::fs::read(downloaded.join("app.msix")).unwrap(),
            vec![b'x'; 9000]
        );
        assert!(!downloaded.join("metadata-windows-x64.json").exists());
        fetch(&downloaded, Some(&["apt/*".to_string()])).unwrap();
        assert_eq!(
            std::fs::read(downloaded.join("apt").join("pool build").join("InRelease")).unwrap(),
            b"APT index transport fixture"
        );

        // Tampered receipts fail identity, never as MissingReceipt.
        for (field, value) in [
            ("schema", if tag.is_some() { json!(2) } else { json!(1) }),
            ("commit", json!("b".repeat(40))),
            ("tag", json!("v9.9.9")),
            ("name", json!("wrong")),
        ] {
            let mut bad = receipt.clone();
            bad.insert(field.to_string(), value);
            transport.store.insert(receipt_key.clone(), m::canonical_receipt_json(&bad).into_bytes());
            let err = fetch(&dir.path().join("wrong"), None).unwrap_err();
            assert!(err.to_string().contains("identity"), "field {field}: {err}");
            assert!(not_missing_receipt(&err), "field {field}: {err}");
        }
        // Bad receipt paths fail with "path"; only the receipt GET happened.
        for bad_path in [
            "../outside",
            "C:/outside",
            "dir\\outside",
            "a//b",
            "./a",
            "a%2fb",
            "a:b",
            "a?b",
            "a#b",
            "",
            "/abs.msix",
            "NUL",
        ] {
            let mut bad = receipt.clone();
            bad["files"].as_array_mut().unwrap()[0]["path"] = json!(bad_path);
            transport.store.insert(receipt_key.clone(), m::canonical_receipt_json(&bad).into_bytes());
            let downloads = transport.downloads.len();
            let err = fetch(&dir.path().join("unsafe"), None).unwrap_err();
            assert!(err.to_string().contains("path"), "path {bad_path}: {err}");
            assert_eq!(transport.downloads.len(), downloads, "path {bad_path}");
        }
        // A case-insensitive duplicate path fails.
        let mut bad = receipt.clone();
        let first = bad["files"].as_array().unwrap()[0].clone();
        let mut upper = first.clone();
        upper["path"] = json!(first["path"].as_str().unwrap().to_uppercase());
        bad["files"].as_array_mut().unwrap().push(upper);
        transport.store.insert(receipt_key.clone(), m::canonical_receipt_json(&bad).into_bytes());
        let err = fetch(&dir.path().join("duplicate"), None).unwrap_err();
        assert!(err.to_string().contains("Duplicate"), "{err}");

        // Corrupt stored bytes fail the checksum; prior bytes survive.
        transport.store.insert(receipt_key.clone(), m::canonical_receipt_json(&receipt).into_bytes());
        transport.store.insert(prefix.clone() + "app.msix", b"different bytes".to_vec());
        let err = fetch(&downloaded, None).unwrap_err();
        assert!(err.to_string().contains("checksum mismatch"), "{err}");
        assert_eq!(
            std::fs::read(downloaded.join("app.msix")).unwrap(),
            vec![b'x'; 9000]
        );
    }
}

#[test]
fn failed_stage_never_publishes_a_receipt() {
    for commit_only in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("one.msix"), b"first").unwrap();
        std::fs::write(dir.path().join("two.msix"), b"second").unwrap();
        let prefix = if commit_only {
            format!("releases/commit/{}/", commit())
        } else {
            "releases/tag/v1.2.3/".to_string()
        };
        let mut transport = FakeTransport::default();
        transport.fail_put = Some(prefix.clone() + "two.msix");
        let name = "win32-x64".to_string();
        let stage = |transport: &mut FakeTransport| {
            if commit_only {
                m::stage_commit_build(&commit(), &name, dir.path(), &["*.msix".to_string()], transport)
            } else {
                m::stage("v1.2.3", &commit(), &name, dir.path(), &["*.msix".to_string()], transport)
            }
        };
        let err = stage(&mut transport).unwrap_err();
        assert!(matches!(err, m::HandoffError::Transport(_)), "{err}");
        assert_eq!(
            transport.store.keys().collect::<Vec<_>>(),
            vec![&(prefix.clone() + "one.msix")]
        );
        transport.fail_put = None;
        let puts_before = transport.puts.len();
        let store_before = transport.store.len();
        let err = if commit_only {
            m::stage_commit_build(&commit(), &name, dir.path(), &["*.zip".to_string()], &mut transport).unwrap_err()
        } else {
            m::stage("v1.2.3", &commit(), &name, dir.path(), &["*.zip".to_string()], &mut transport).unwrap_err()
        };
        assert!(err.to_string().contains("No files match"), "{err}");
        // Selection fails before any upload: the journal does not move.
        assert_eq!(transport.puts.len(), puts_before);
        assert_eq!(transport.store.len(), store_before);
        let err = m::stage("../bad", &commit(), &name, dir.path(), &["*.msix".to_string()], &mut transport).unwrap_err();
        assert!(err.to_string().contains("identity"), "{err}");
    }
}

#[test]
fn shared_receipt_files_download_once_and_conflicts_leave_targets_intact() {
    for commit_only in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let artifact = dir.path().join("shared.bin");
        std::fs::write(&artifact, b"same shared bytes").unwrap();
        let mut transport = FakeTransport::default();
        let prefix = if commit_only {
            m::stage_commit_build(&commit(), "one", dir.path(), &["*.bin".to_string()], &mut transport).unwrap();
            m::stage_commit_build(&commit(), "two", dir.path(), &["*.bin".to_string()], &mut transport).unwrap();
            format!("releases/commit/{}/", commit())
        } else {
            m::stage("v1.2.3", &commit(), "one", dir.path(), &["*.bin".to_string()], &mut transport).unwrap();
            m::stage("v1.2.3", &commit(), "two", dir.path(), &["*.bin".to_string()], &mut transport).unwrap();
            "releases/tag/v1.2.3/".to_string()
        };
        transport.downloads.clear();
        let target = dir.path().join("download");
        let names = vec!["one".to_string(), "two".to_string()];
        if commit_only {
            m::fetch_commit_build(&commit(), &names, &target, None, None, &mut transport).unwrap();
        } else {
            m::fetch("v1.2.3", &commit(), &names, &target, None, None, true, &mut transport).unwrap();
        }
        assert_eq!(std::fs::read(target.join("shared.bin")).unwrap(), b"same shared bytes");
        assert_eq!(
            transport
                .downloads
                .iter()
                .filter(|(_, key)| key == &(prefix.clone() + "shared.bin"))
                .count(),
            1
        );

        let receipt_key = prefix + "handoff-two.json";
        let mut receipt = transport.receipt(&receipt_key);
        receipt["files"].as_array_mut().unwrap()[0]["sha256"] = json!("0".repeat(64));
        transport.store.insert(receipt_key, m::canonical_receipt_json(&receipt).into_bytes());
        let before: BTreeMap<String, Vec<u8>> = std::fs::read_dir(&target)
            .unwrap()
            .map(|entry| {
                let path = entry.unwrap().path();
                (path.file_name().unwrap().to_string_lossy().to_string(), std::fs::read(&path).unwrap())
            })
            .collect();
        let err = if commit_only {
            m::fetch_commit_build(&commit(), &names, &target, None, None, &mut transport).unwrap_err()
        } else {
            m::fetch("v1.2.3", &commit(), &names, &target, None, None, true, &mut transport).unwrap_err()
        };
        assert!(err.to_string().contains("Conflicting"), "{err}");
        let after: BTreeMap<String, Vec<u8>> = std::fs::read_dir(&target)
            .unwrap()
            .map(|entry| {
                let path = entry.unwrap().path();
                (path.file_name().unwrap().to_string_lossy().to_string(), std::fs::read(&path).unwrap())
            })
            .collect();
        assert_eq!(before, after);
    }
}

#[test]
fn commit_namespaces_do_not_overlap() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("app.msix"), b"commit bytes").unwrap();
    let mut transport = FakeTransport::default();
    m::stage_commit_build(&commit(), "win32-x64", dir.path(), &["*.msix".to_string()], &mut transport).unwrap();
    std::fs::write(dir.path().join("app.msix"), b"tag bytes").unwrap();
    m::stage("v1.2.3", &commit(), "win32-x64", dir.path(), &["*.msix".to_string()], &mut transport).unwrap();
    for (identity, expected) in [
        (None, b"commit bytes".as_slice()),
        (Some("v1.2.3"), b"tag bytes".as_slice()),
    ] {
        let out = dir.path().join("out");
        match identity {
            None => m::fetch_commit_build(&commit(), &["win32-x64".to_string()], &out, None, None, &mut transport).unwrap(),
            Some(tag) => m::fetch(tag, &commit(), &["win32-x64".to_string()], &out, None, None, true, &mut transport).unwrap(),
        };
        assert_eq!(std::fs::read(out.join("app.msix")).unwrap(), expected);
    }
    let err = m::read_commit_receipt(&"b".repeat(40), "win32-x64", None, &mut transport).unwrap_err();
    assert!(matches!(err, m::HandoffError::MissingReceipt(_)), "{err}");
    assert!(err.to_string().contains("Missing commit handoff: "), "{err}");
    transport.store.insert(
        format!("releases/commit/{}/handoff-win32-x64.json", commit()),
        b"not-json".to_vec(),
    );
    assert!(matches!(
        m::read_commit_receipt(&commit(), "win32-x64", None, &mut transport).unwrap_err(),
        m::HandoffError::InvalidJson(_)
    ));
    // A missing tag receipt is a plain value error, never MissingReceipt.
    let err = m::read_receipt("v9.9.9", &commit(), "win32-x64", None, &mut transport).unwrap_err();
    assert!(matches!(err, m::HandoffError::MissingReleaseHandoff(_)), "{err}");
    assert!(not_missing_receipt(&err));
}

// ---------------------------------------------------------------------------
// Public archive
// ---------------------------------------------------------------------------

#[test]
fn public_fetch_downloads_exact_bytes_without_credentials() {
    for tag in [Some("v1.2.3"), None] {
        let dir = tempfile::tempdir().unwrap();
        let built = dir.path().join("built");
        std::fs::create_dir_all(&built).unwrap();
        let payload = vec![b'p'; 9000];
        std::fs::write(built.join("app x64.msix"), &payload).unwrap();
        let mut transport = FakeTransport::default();
        match &tag {
            Some(tag) => m::stage(tag, &commit(), "win32-x64", &built, &["*.msix".to_string()], &mut transport).unwrap(),
            None => m::stage_commit_build(&commit(), "win32-x64", &built, &["*.msix".to_string()], &mut transport).unwrap(),
        };
        transport.gets.clear();
        transport.downloads.clear();
        let download = dir.path().join("downloaded");
        let base = "http://127.0.0.1:9/hermes-releases";
        let mut fetch = |transport: &mut FakeTransport| match &tag {
            Some(tag) => m::fetch(tag, &commit(), &["win32-x64".to_string()], &download, Some(&["*.msix".to_string()]), Some(base), true, transport),
            None => m::fetch_commit_build(&commit(), &["win32-x64".to_string()], &download, Some(&["*.msix".to_string()]), Some(base), transport),
        };
        fetch(&mut transport).unwrap();
        assert_eq!(std::fs::read(download.join("app x64.msix")).unwrap(), payload);
        let receipt_file = download.join("handoff-win32-x64.json");
        let original_receipt = std::fs::read(&receipt_file).unwrap();
        assert_eq!(
            serde_json::from_slice::<Value>(&original_receipt).unwrap()["commit"],
            json!(commit())
        );
        // Public reads never touch the credentialed calls.
        assert!(transport.gets.is_empty());
        assert!(transport.downloads.iter().all(|(base, _)| base.is_some()));
        assert!(transport.public_gets.iter().any(|(_, key)| key.ends_with("app x64.msix")));

        // A corrupt object cannot replace a verified local download.
        let prefix = match &tag {
            Some(tag) => format!("releases/tag/{tag}/"),
            None => format!("releases/commit/{}/", commit()),
        };
        transport.store.insert(prefix.clone() + "app x64.msix", b"corrupt".to_vec());
        let err = fetch(&mut transport).unwrap_err();
        assert!(err.to_string().contains("checksum mismatch"), "{err}");
        assert_eq!(std::fs::read(download.join("app x64.msix")).unwrap(), payload);
        assert_eq!(std::fs::read(&receipt_file).unwrap(), original_receipt);
        let mut names: Vec<String> = std::fs::read_dir(&download)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().to_string())
            .collect();
        names.sort();
        assert_eq!(names, vec!["app x64.msix".to_string(), "handoff-win32-x64.json".to_string()]);

        // A tampered commit fails identity after exactly one receipt read.
        let mut bad: Map<String, Value> = serde_json::from_slice(&original_receipt).unwrap();
        bad.insert("commit".to_string(), json!("b".repeat(40)));
        transport.store.insert(prefix.clone() + receipt_file.file_name().unwrap().to_string_lossy().to_string(), m::canonical_receipt_json(&bad).into_bytes());
        transport.public_gets.clear();
        let err = fetch(&mut transport).unwrap_err();
        assert!(err.to_string().contains("identity"), "{err}");
        assert_eq!(transport.public_gets.len(), 1);

        // An escaping path fails before any download.
        let mut bad: Map<String, Value> = serde_json::from_slice(&original_receipt).unwrap();
        bad["files"].as_array_mut().unwrap()[0]["path"] = json!("../outside.msix");
        transport.store.insert(prefix + receipt_file.file_name().unwrap().to_string_lossy().to_string(), m::canonical_receipt_json(&bad).into_bytes());
        transport.downloads.clear();
        let err = fetch(&mut transport).unwrap_err();
        assert!(err.to_string().contains("path"), "{err}");
        assert!(transport.downloads.is_empty());
        assert!(!dir.path().join("outside.msix").exists());
    }
}

#[test]
fn public_base_refuses_unsafe_origins() {
    let mut transport = FakeTransport::default();
    for base in [
        "http://cdn.example",
        "https://user:password@cdn.example",
        "file:///tmp",
        "https://cdn.example/?token=private",
        "https://cdn.example/#fragment",
        "https://cdn.example/../escape",
        "https://cdn.example/%2e%2e/escape",
    ] {
        let err = m::fetch_commit_build(
            &commit(),
            &["win32-x64".to_string()],
            Path::new("/tmp/handoff-out"),
            None,
            Some(base),
            &mut transport,
        )
        .unwrap_err();
        assert!(err.to_string().contains("public"), "base {base}: {err}");
    }
    assert!(transport.public_gets.is_empty());
    assert!(transport.downloads.is_empty());
}

#[test]
fn public_redirect_fails_before_creating_targets() {
    let dir = tempfile::tempdir().unwrap();
    let mut transport = FakeTransport::default();
    transport.public_status = Some(302);
    let out = dir.path().join("out");
    let err = m::fetch_commit_build(
        &commit(),
        &["win32-x64".to_string()],
        &out,
        None,
        Some("http://127.0.0.1:9"),
        &mut transport,
    )
    .unwrap_err();
    match err {
        m::HandoffError::Transport(failure) => assert_eq!(failure.status, 302),
        err => panic!("wrong error: {err}"),
    }
    assert!(!out.exists());
}

// ---------------------------------------------------------------------------
// CLI table
// ---------------------------------------------------------------------------

fn cli_args(command: m::HandoffCommand) -> m::HandoffCliArgs {
    m::HandoffCliArgs {
        command,
        tag: None,
        commit_build: None,
        channel_request: None,
        commit: None,
        names: Vec::new(),
        root: PathBuf::from("/tmp/handoff-root"),
        includes: Vec::new(),
        public_base: None,
    }
}

#[test]
fn cli_refuses_public_base_for_stage() {
    let mut args = cli_args(m::HandoffCommand::Stage);
    args.public_base = Some("http://127.0.0.1:9".to_string());
    args.tag = Some("v1.2.3".to_string());
    let err = m::decide_cli(&args).unwrap_err();
    assert_eq!(err.to_string(), "--public-base is only supported for fetch");
}

#[test]
fn cli_refuses_channel_request_with_tag_or_other_commit() {
    let request = valid_channel_request();
    for (tag, commit_build, commit) in [
        (Some("v1.2.3".to_string()), None, None),
        (None, Some("b".repeat(40)), None),
        (None, None, Some("b".repeat(40))),
    ] {
        let mut args = cli_args(m::HandoffCommand::Fetch);
        args.channel_request = Some(request.clone());
        args.tag = tag;
        args.commit_build = commit_build;
        args.commit = commit;
        args.names = vec!["one".to_string()];
        let err = m::decide_cli(&args).unwrap_err();
        assert_eq!(err.to_string(), "Channel requests cannot select a tag or another commit");
    }
    // The request's own commit is provenance, not selection.
    let mut args = cli_args(m::HandoffCommand::Fetch);
    args.channel_request = Some(request);
    args.commit = Some(commit());
    args.commit_build = Some(commit());
    args.names = vec!["one".to_string()];
    assert!(matches!(m::decide_cli(&args).unwrap(), m::HandoffPlan::FetchChannel { .. }));
}

#[test]
fn cli_refuses_commit_build_conflicts() {
    let mut args = cli_args(m::HandoffCommand::Stage);
    args.commit_build = Some(commit());
    args.tag = Some("v1.2.3".to_string());
    args.names = vec!["one".to_string()];
    args.includes = vec!["*.msix".to_string()];
    assert_eq!(
        m::decide_cli(&args).unwrap_err().to_string(),
        "--commit-build and --tag are mutually exclusive"
    );
    let mut args = cli_args(m::HandoffCommand::Stage);
    args.commit_build = Some(commit());
    args.commit = Some("b".repeat(40));
    args.names = vec!["one".to_string()];
    args.includes = vec!["*.msix".to_string()];
    assert_eq!(
        m::decide_cli(&args).unwrap_err().to_string(),
        "--commit must equal --commit-build (they name the same commit)"
    );
}

#[test]
fn cli_stage_needs_one_name_and_one_include() {
    // Plain tag path.
    let mut args = cli_args(m::HandoffCommand::Stage);
    args.tag = Some("v1.2.3".to_string());
    args.commit = Some(commit());
    assert_eq!(
        m::decide_cli(&args).unwrap_err().to_string(),
        "stage needs one name and at least one include pattern"
    );
    // A missing tag falls through to the identity validator.
    let mut args = cli_args(m::HandoffCommand::Stage);
    args.commit = Some(commit());
    args.names = vec!["one".to_string()];
    args.includes = vec!["*.msix".to_string()];
    assert!(m::decide_cli(&args).unwrap_err().to_string().contains("identity"));
    // Happy paths.
    let mut args = cli_args(m::HandoffCommand::Stage);
    args.tag = Some("v1.2.3".to_string());
    args.commit = Some(commit());
    args.names = vec!["one".to_string()];
    args.includes = vec!["*.msix".to_string()];
    assert!(matches!(m::decide_cli(&args).unwrap(), m::HandoffPlan::StageTag { .. }));
    let mut args = cli_args(m::HandoffCommand::Stage);
    args.commit_build = Some(commit());
    args.names = vec!["one".to_string()];
    args.includes = vec!["*.msix".to_string()];
    assert!(matches!(m::decide_cli(&args).unwrap(), m::HandoffPlan::StageCommit { .. }));
    let mut args = cli_args(m::HandoffCommand::Stage);
    args.channel_request = Some(valid_channel_request());
    args.names = vec!["one".to_string()];
    args.includes = vec!["*.msix".to_string()];
    assert!(matches!(m::decide_cli(&args).unwrap(), m::HandoffPlan::StageChannel { .. }));
}

#[test]
fn commit_claim_stages_under_its_claim_tag() {
    // The commit claim's legs export the claim tag beside HERMES_BUILD_COMMIT;
    // the handoff stages under the claim archive, never tagless commit mode.
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("app.msix"), b"claim bytes").unwrap();
    let tag = "commit.20261026T180000Z-v1.2.3";
    let mut transport = FakeTransport::default();
    m::stage(tag, &commit(), "win32-x64", dir.path(), &["*.msix".to_string()], &mut transport).unwrap();
    assert!(transport.store.keys().all(|key| key.starts_with(&format!("releases/tag/{tag}/"))));
}

// ---------------------------------------------------------------------------
// Channel requests
// ---------------------------------------------------------------------------

fn valid_channel_request() -> Map<String, Value> {
    let sequence = 70_000u64;
    let mut identity = Map::new();
    identity.insert("token".to_string(), json!("a".repeat(16)));
    identity.insert("displayName".to_string(), json!("Example"));
    identity.insert("appNamePascal".to_string(), json!("ExampleApp"));
    identity.insert("artifactNamePascal".to_string(), json!("ExampleArtifact"));
    identity.insert("appId".to_string(), json!("example.app"));
    identity.insert("msixAppIdWithOrg".to_string(), json!("ExampleOrg.ExampleApp"));
    identity.insert("cliName".to_string(), json!("example"));
    identity.insert("windowsExecutableName".to_string(), json!("Example App"));
    let mut request = Map::new();
    request.insert("schema".to_string(), json!(1));
    request.insert("buildId".to_string(), json!("b".repeat(32)));
    request.insert("channel".to_string(), json!("custom-branch"));
    request.insert("repository".to_string(), json!("example/hermes-agent"));
    request.insert("commit".to_string(), json!(commit()));
    request.insert("sourceVersion".to_string(), json!("1.2.3"));
    request.insert("sequence".to_string(), json!(sequence));
    request.insert("version".to_string(), json!("0.0.70000"));
    request.insert("windowsVersion".to_string(), json!("0.1.4464.0"));
    request.insert("identity".to_string(), Value::Object(identity));
    request.insert("bundleEnv".to_string(), json!({}));
    request.insert("publicBase".to_string(), json!("https://cdn.example/releases"));
    request
}

#[test]
fn channel_prefix_names_the_allocation() {
    let request = valid_channel_request();
    assert_eq!(
        m::channel_prefix(&request).unwrap(),
        format!("releases/channel-builds/{}/", "b".repeat(32))
    );
    assert_eq!(
        m::validate_channel_request(&Value::Object(request)).unwrap()["buildId"],
        json!("b".repeat(32))
    );
}

#[test]
fn channel_request_refusals_match_release_channels() {
    let cases: Vec<(&str, Box<dyn Fn(&mut Map<String, Value>)>, &str)> = vec![
        ("schema", Box::new(|request| { request.insert("schema".to_string(), json!(2)); }), "Unsupported channel schema"),
        ("build ID", Box::new(|request| { request.insert("buildId".to_string(), json!("xyz")); }), "Invalid build ID"),
        ("channel", Box::new(|request| { request.insert("channel".to_string(), json!("Bad Name")); }), "Invalid channel name"),
        ("repository", Box::new(|request| { request.insert("repository".to_string(), json!("not a repo!")); }), "Invalid repository"),
        ("commit", Box::new(|request| { request.insert("commit".to_string(), json!("short")); }), "Invalid commit"),
        ("source version", Box::new(|request| { request.insert("sourceVersion".to_string(), json!("v1")); }), "Invalid source version"),
        ("sequence", Box::new(|request| { request.insert("sequence".to_string(), json!(0)); }), "Invalid sequence"),
        ("version", Box::new(|request| { request.insert("version".to_string(), json!("9.9.9")); }), "Channel package version does not match sequence"),
        ("identity", Box::new(|request| { request.remove("identity"); }), "Invalid channel identity"),
        ("bundleEnv", Box::new(|request| { request.insert("bundleEnv".to_string(), json!([])); }), "Invalid bundle environment"),
        ("bundleEnv name", Box::new(|request| { request.insert("bundleEnv".to_string(), json!({"bad-name": "x"})); }), "Invalid bundle environment name"),
        ("bundleEnv value", Box::new(|request| { request.insert("bundleEnv".to_string(), json!({"GOOD": 5})); }), "Invalid bundle environment value"),
        ("publicBase", Box::new(|request| { request.insert("publicBase".to_string(), json!("https://cdn.example/../escape")); }), "Invalid request archive authority"),
    ];
    for (label, mutate, message) in cases {
        let mut request = valid_channel_request();
        mutate(&mut request);
        let err = m::validate_channel_request(&Value::Object(request)).unwrap_err();
        assert_eq!(err.to_string(), message, "case {label}");
    }
}

#[test]
fn stage_and_fetch_channel_build_round_trip() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("app.msix"), b"channel bytes").unwrap();
    let request = valid_channel_request();
    let prefix = format!("releases/channel-builds/{}/", "b".repeat(32));
    let mut transport = FakeTransport::default();
    let receipt = m::stage_channel_build(&request, "win32-x64", dir.path(), &["*.msix".to_string()], &mut transport).unwrap();
    assert_eq!(receipt.get("schema").and_then(Value::as_u64), Some(3));
    assert!(!receipt.contains_key("tag"));
    assert_eq!(receipt.get("request"), Some(&Value::Object(request.clone())));
    let out = dir.path().join("out");
    let receipts = m::fetch_channel_build(&request, &["win32-x64".to_string()], &out, None, None, &mut transport).unwrap();
    assert_eq!(receipts.len(), 1);
    assert_eq!(std::fs::read(out.join("app.msix")).unwrap(), b"channel bytes");
    assert!(transport.store.keys().all(|key| key.starts_with(&prefix)));

    // A receipt bound to another request fails the request identity.
    let mut other = request.clone();
    other.insert("channel".to_string(), json!("other-branch"));
    let mut bad = transport.receipt(&(prefix.clone() + "handoff-win32-x64.json"));
    bad.insert("request".to_string(), Value::Object(other));
    transport.store.insert(prefix + "handoff-win32-x64.json", m::canonical_receipt_json(&bad).into_bytes());
    let err = m::read_channel_receipt(&request, "win32-x64", None, &mut transport).unwrap_err();
    assert!(err.to_string().contains("Channel handoff request identity mismatch"), "{err}");
    assert!(not_missing_receipt(&err));

    // A missing channel handoff is a MissingReceipt.
    let err = m::read_channel_receipt(&request, "absent", None, &mut transport).unwrap_err();
    assert!(matches!(err, m::HandoffError::MissingReceipt(_)), "{err}");
    assert!(err.to_string().contains("Missing channel handoff: absent"), "{err}");
}

// ---------------------------------------------------------------------------
// Receipt bodies and canonical JSON
// ---------------------------------------------------------------------------

#[test]
fn receipt_files_reject_empty_duplicate_and_bad_rows() {
    let rows = |paths: &[&str]| {
        let mut receipt = Map::new();
        receipt.insert(
            "files".to_string(),
            Value::Array(
                paths
                    .iter()
                    .map(|path| {
                        json!({"path": path, "size": 5, "sha256": "0".repeat(64)})
                    })
                    .collect(),
            ),
        );
        receipt
    };
    assert!(m::validate_receipt_files(&Map::new()).unwrap_err().to_string().contains("No files"));
    assert!(m::validate_receipt_files(&rows(&[])).unwrap_err().to_string().contains("No files"));
    assert!(m::validate_receipt_files(&rows(&["a.msix", "A.MSIX"])).unwrap_err().to_string().contains("Duplicate"));
    for (label, mut receipt) in [
        ("non-dict", {
            let mut receipt = Map::new();
            receipt.insert("files".to_string(), json!([5]));
            receipt
        }),
        ("bad size", {
            let mut receipt = rows(&["a.msix"]);
            receipt["files"].as_array_mut().unwrap()[0]["size"] = json!(true);
            receipt
        }),
        ("bad digest", {
            let mut receipt = rows(&["a.msix"]);
            receipt["files"].as_array_mut().unwrap()[0]["sha256"] = json!("xyz");
            receipt
        }),
        ("bad path", {
            let mut receipt = rows(&["../x"]);
            receipt
        }),
    ] {
        let err = m::validate_receipt_files(&receipt).unwrap_err();
        assert!(!err.to_string().contains("No files"), "case {label}: {err}");
    }
    assert_eq!(m::validate_receipt_files(&rows(&["a.msix"])).unwrap().len(), 1);
}

#[test]
fn canonical_receipt_json_matches_python_separators() {
    let mut receipt = Map::new();
    receipt.insert("schema".to_string(), json!(1));
    receipt.insert("tag".to_string(), json!("v1.2.3"));
    receipt.insert("commit".to_string(), json!("a".repeat(40)));
    receipt.insert("name".to_string(), json!("w"));
    receipt.insert(
        "files".to_string(),
        json!([{"path": "app.msix", "size": 5, "sha256": "0".repeat(64)}]),
    );
    let expected = format!(
        "{{\n  \"commit\": \"{commit}\",\n  \"files\": [\n    {{\n      \"path\": \"app.msix\",\n      \"sha256\": \"{digest}\",\n      \"size\": 5\n    }}\n  ],\n  \"name\": \"w\",\n  \"schema\": 1,\n  \"tag\": \"v1.2.3\"\n}}\n",
        commit = "a".repeat(40),
        digest = "0".repeat(64),
    );
    assert_eq!(m::canonical_receipt_json(&receipt), expected);
}

#[test]
fn canonical_json_escapes_like_ensure_ascii() {
    let mut receipt = Map::new();
    receipt.insert("k".to_string(), json!("é�\u{7f}\n"));
    let text = m::canonical_receipt_json(&receipt);
    assert!(text.contains("\\u00e9"), "{text}");
    assert!(text.contains("\\u007f"), "{text}");
    assert!(text.contains("\\n"), "{text}");
    assert!(!text.contains('é'), "{text}");
}

#[test]
fn parse_channel_request_text_strips_one_bom() {
    let request = valid_channel_request();
    let text = m::canonical_receipt_json(&request);
    assert_eq!(m::parse_channel_request_text(&text).unwrap(), request);
    assert_eq!(m::parse_channel_request_text(&format!("\u{FEFF}{text}")).unwrap(), request);
    assert!(matches!(
        m::parse_channel_request_text("[1]").unwrap_err(),
        m::HandoffError::InvalidChannelRequest(_)
    ));
}

// ---------------------------------------------------------------------------
// Selection rules
// ---------------------------------------------------------------------------

#[test]
fn glob_matches_pathlib_segments_and_fnmatch_crosses_separators() {
    assert!(m::glob_match("*.msix", "app.msix"));
    assert!(!m::glob_match("*.msix", "apt/app.msix"));
    assert!(m::glob_match("apt/**/*", "apt/InRelease"));
    assert!(m::glob_match("apt/**/*", "apt/pool build/InRelease"));
    assert!(!m::glob_match("apt/**/*", "other/InRelease"));
    assert!(m::fnmatch_case("*.msix", "apt/pool/app.msix"));
    assert!(m::fnmatch_case("apt/*", "apt/pool build/InRelease"));
    assert!(!m::fnmatch_case("*.zip", "app.msix"));
}

#[test]
fn select_files_rejects_symlinks_and_escapes() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("real.msix"), b"bytes").unwrap();
    let selected = m::select_files(dir.path(), &["*.msix".to_string()]).unwrap();
    assert_eq!(selected.keys().collect::<Vec<_>>(), vec!["real.msix"]);
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(dir.path().join("real.msix"), dir.path().join("link.msix")).unwrap();
        let err = m::select_files(dir.path(), &["*.msix".to_string()]).unwrap_err();
        assert!(err.to_string().contains("escapes its build root"), "{err}");
    }
}

#[test]
fn transport_failure_formats_like_r2() {
    let failure = m::TransportFailure::new("GET", "/key", 302, "");
    assert_eq!(failure.to_string(), "R2 GET /key -> 302");
    let failure = m::TransportFailure::new("PUT", "/key", 500, "boom");
    assert_eq!(failure.to_string(), "R2 PUT /key -> 500: boom");
}
