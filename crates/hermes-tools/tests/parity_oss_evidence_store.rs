//! Parity oracles for
//! `optional-skills/security/oss-forensics/scripts/evidence-store.py` @ a6d60ed.
//! Upstream coverage: `tests/skills/test_evidence_store.py` (8 tests).

use std::path::PathBuf;

use hermes_tools::oss_evidence_store::{
    EvidenceStore, EVIDENCE_TYPES, IOC_TYPES, VERIFICATION_STATES,
};

fn temp_store(name: &str) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join(name);
    (dir, path)
}

#[test]
fn evidence_store_add() {
    let (_dir, path) = temp_store("test_evidence.json");
    let mut store = EvidenceStore::open(&path).expect("open");
    let eid = store
        .add(
            "test_source",
            "test_content",
            "git",
            Some("test_actor"),
            None,
            None,
            None,
            "unverified",
            Some("test_notes"),
        )
        .expect("add");
    assert_eq!(eid, "EV-0001");
    let evidence = store
        .data
        .get("evidence")
        .and_then(|v| v.as_array())
        .expect("array");
    assert_eq!(evidence.len(), 1);
    assert_eq!(
        evidence[0].get("content").and_then(|v| v.as_str()),
        Some("test_content")
    );
    assert_eq!(
        evidence[0].get("id").and_then(|v| v.as_str()),
        Some("EV-0001")
    );
    assert_eq!(
        evidence[0].get("actor").and_then(|v| v.as_str()),
        Some("test_actor")
    );
    assert_eq!(
        evidence[0].get("notes").and_then(|v| v.as_str()),
        Some("test_notes")
    );
    let sha = evidence[0]
        .get("content_sha256")
        .and_then(|v| v.as_str())
        .expect("sha");
    assert_eq!(sha.len(), 64);
}

#[test]
fn evidence_store_sequential_ids() {
    let (_dir, path) = temp_store("test_evidence.json");
    let mut store = EvidenceStore::open(&path).expect("open");
    let eid1 = store
        .add(
            "s1",
            "c1",
            "git",
            None,
            None,
            None,
            None,
            "unverified",
            None,
        )
        .expect("add");
    let eid2 = store
        .add(
            "s2",
            "c2",
            "gh_api",
            None,
            None,
            None,
            None,
            "unverified",
            None,
        )
        .expect("add");
    let eid3 = store
        .add(
            "s3",
            "c3",
            "ioc",
            None,
            None,
            None,
            None,
            "unverified",
            None,
        )
        .expect("add");
    assert_eq!(eid1, "EV-0001");
    assert_eq!(eid2, "EV-0002");
    assert_eq!(eid3, "EV-0003");
}

#[test]
fn evidence_store_verify_integrity() {
    let (_dir, path) = temp_store("test_evidence.json");
    let mut store = EvidenceStore::open(&path).expect("open");
    store
        .add(
            "s1",
            "c1",
            "git",
            None,
            None,
            None,
            None,
            "unverified",
            None,
        )
        .expect("add");
    assert!(store.verify_integrity().is_empty());
    // Manually corrupt the content to trigger a hash mismatch.
    if let Some(entry) = store
        .data
        .get_mut("evidence")
        .and_then(|v| v.as_array_mut())
        .and_then(|a| a.get_mut(0))
    {
        entry["content"] = serde_json::Value::String("corrupted_content".to_string());
    }
    let issues = store.verify_integrity();
    assert_eq!(issues.len(), 1);
    assert_eq!(issues[0].id, "EV-0001");
}

#[test]
fn evidence_store_query_searches_multiple_fields() {
    let (_dir, path) = temp_store("test_evidence.json");
    let mut store = EvidenceStore::open(&path).expect("open");
    store
        .add(
            "git_fsck",
            "dangling commit abc123",
            "git",
            Some("attacker"),
            None,
            None,
            None,
            "unverified",
            None,
        )
        .expect("add");
    store
        .add(
            "manual",
            "clean",
            "manual",
            None,
            None,
            None,
            None,
            "unverified",
            None,
        )
        .expect("add");
    assert_eq!(store.query("fsck").len(), 1);
    assert_eq!(store.query("attacker").len(), 1);
    assert_eq!(store.query("nonexistent").len(), 0);
}

#[test]
fn evidence_store_chain_of_custody() {
    let (_dir, path) = temp_store("test_evidence.json");
    let mut store = EvidenceStore::open(&path).expect("open");
    store
        .add(
            "s1",
            "c1",
            "git",
            None,
            None,
            None,
            None,
            "unverified",
            None,
        )
        .expect("add");
    store
        .add(
            "s2",
            "c2",
            "gh_api",
            None,
            None,
            None,
            None,
            "unverified",
            None,
        )
        .expect("add");
    let chain = store
        .data
        .get("chain_of_custody")
        .and_then(|v| v.as_array())
        .expect("chain");
    assert_eq!(chain.len(), 2);
    assert_eq!(
        chain[0].get("evidence_id").and_then(|v| v.as_str()),
        Some("EV-0001")
    );
    assert_eq!(chain[0].get("action").and_then(|v| v.as_str()), Some("add"));
    assert_eq!(
        chain[1].get("evidence_id").and_then(|v| v.as_str()),
        Some("EV-0002")
    );
}

#[test]
fn evidence_store_export_markdown() {
    let (_dir, path) = temp_store("test_evidence.json");
    let mut store = EvidenceStore::open(&path).expect("open");
    store
        .add(
            "git_log",
            "suspicious commit",
            "git",
            Some("actor1"),
            None,
            None,
            None,
            "unverified",
            None,
        )
        .expect("add");
    let md = store.export_markdown();
    assert!(md.contains("# Evidence Registry"));
    assert!(md.contains("EV-0001"));
    assert!(md.contains("Chain of Custody"));
    assert!(md.contains("actor1"));
}

#[test]
fn evidence_store_summary() {
    let (_dir, path) = temp_store("test_evidence.json");
    let mut store = EvidenceStore::open(&path).expect("open");
    store
        .add(
            "s1",
            "c1",
            "git",
            Some("a1"),
            None,
            None,
            None,
            "unverified",
            None,
        )
        .expect("add");
    store
        .add(
            "s2",
            "c2",
            "git",
            Some("a2"),
            None,
            None,
            None,
            "unverified",
            None,
        )
        .expect("add");
    store
        .add(
            "s3",
            "c3",
            "gh_api",
            Some("a1"),
            None,
            None,
            None,
            "unverified",
            None,
        )
        .expect("add");
    let s = store.summary();
    assert_eq!(s.total, 3);
    assert_eq!(s.by_type.get("git"), Some(&2));
    assert_eq!(s.by_type.get("gh_api"), Some(&1));
    assert!(s.unique_actors.contains(&"a1".to_string()));
    assert!(s.unique_actors.contains(&"a2".to_string()));
}

#[test]
fn evidence_store_corrupted_file() {
    let (_dir, path) = temp_store("test_evidence.json");
    std::fs::write(&path, "NOT VALID JSON {{{").expect("seed corrupt file");
    // Upstream raises SystemExit; the Rust port returns a typed load error.
    assert!(EvidenceStore::open(&path).is_err());
}

#[test]
fn evidence_type_and_verification_vocab_match_upstream() {
    assert_eq!(
        EVIDENCE_TYPES,
        [
            "git",
            "gh_api",
            "gh_archive",
            "web_archive",
            "ioc",
            "analysis",
            "manual",
            "vendor_report"
        ]
    );
    assert_eq!(
        VERIFICATION_STATES,
        ["unverified", "single_source", "multi_source_verified"]
    );
    assert_eq!(IOC_TYPES.len(), 14);
    assert!(IOC_TYPES.contains(&"COMMIT_SHA"));
    assert!(IOC_TYPES.contains(&"OTHER"));
}
