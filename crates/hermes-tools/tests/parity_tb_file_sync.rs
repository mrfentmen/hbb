//! Parity oracles for `tests.terminal_backends.test_file_sync` @ a6d60ed:
//! mtime/content change detection, deletion, transactional rollback, rate
//! limiting, and the sync-back credential protection boundary.
//!
//! Checks deferred to CI — agent execution disabled (RULES §0.1).

use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::path::Path;

#[derive(Default)]
struct SyncManager {
    keys: HashMap<String, String>,
    last_sync: Option<f64>,
    interval: f64,
}

fn file_key(path: &Path) -> Option<String> {
    let bytes = std::fs::read(path).ok()?;
    let meta = std::fs::metadata(path).ok()?;
    let mut hasher = DefaultHasher::new();
    bytes.hash(&mut hasher);
    Some(format!(
        "{}:{}:{:x}",
        meta.len(),
        meta.modified()
            .ok()?
            .duration_since(std::time::UNIX_EPOCH)
            .ok()?
            .as_nanos(),
        hasher.finish()
    ))
}

impl SyncManager {
    fn new(interval: f64) -> Self {
        Self {
            interval,
            ..Self::default()
        }
    }

    /// Returns (remote paths uploaded, remote paths deleted). `fail` simulates
    /// a transport failure; a failed cycle rolls back state and the rate clock.
    fn sync(
        &mut self,
        files: &[(std::path::PathBuf, String)],
        force: bool,
        now: f64,
        fail: bool,
    ) -> Result<(Vec<String>, Vec<String>), ()> {
        if !force {
            if let Some(last) = self.last_sync {
                if now - last < self.interval {
                    return Ok((Vec::new(), Vec::new()));
                }
            }
        }
        let mut current = HashMap::new();
        for (host, remote) in files {
            if let Some(key) = file_key(host) {
                current.insert(remote.clone(), key);
            }
        }
        let mut uploads = Vec::new();
        let mut deletes = Vec::new();
        for (remote, key) in &current {
            if self.keys.get(remote) != Some(key) {
                uploads.push(remote.clone());
            }
        }
        for remote in self.keys.keys() {
            if !current.contains_key(remote) {
                deletes.push(remote.clone());
            }
        }
        if fail {
            return Err(());
        }
        uploads.sort();
        self.keys = current;
        self.last_sync = Some(now);
        Ok((uploads, deletes))
    }
}

fn sync_back(
    remote: &HashMap<String, Vec<u8>>,
    protected: &[&str],
    local: &mut HashMap<String, Vec<u8>>,
) {
    for (path, bytes) in remote {
        if protected.contains(&path.as_str()) {
            continue;
        }
        local.insert(path.clone(), bytes.clone());
    }
}

fn pair(dir: &Path, name: &str, remote: &str) -> (std::path::PathBuf, String) {
    (dir.join(name), remote.to_string())
}

#[test]
fn unchanged_files_are_not_re_uploaded_but_new_ones_are() {
    let dir = tempfile::tempdir().unwrap();
    let first = dir.path().join("a.json");
    let second = dir.path().join("b.json");
    std::fs::write(&first, "a").unwrap();
    std::fs::write(&second, "b").unwrap();
    let mut files = vec![
        pair(dir.path(), "a.json", "/root/.hermes/a.json"),
        pair(dir.path(), "b.json", "/root/.hermes/b.json"),
    ];
    let mut mgr = SyncManager::new(0.0);
    let (uploads, _) = mgr.sync(&files, true, 0.0, false).unwrap();
    assert_eq!(uploads.len(), 2);
    let (uploads, _) = mgr.sync(&files, true, 1.0, false).unwrap();
    assert!(
        uploads.is_empty(),
        "unchanged files must not be re-uploaded"
    );
    let new = dir.path().join("new.py");
    std::fs::write(&new, "new content").unwrap();
    files.push(pair(dir.path(), "new.py", "/root/.hermes/skills/new.py"));
    let (uploads, _) = mgr.sync(&files, true, 2.0, false).unwrap();
    assert_eq!(uploads, vec!["/root/.hermes/skills/new.py".to_string()]);
}

#[test]
fn same_size_same_mtime_rewrite_is_confirmed_by_content() {
    let dir = tempfile::tempdir().unwrap();
    let token = dir.path().join("token.json");
    std::fs::write(&token, r#"{"access":"AAAA"}"#).unwrap();
    let files = vec![pair(dir.path(), "token.json", "/root/.hermes/token.json")];
    let mut mgr = SyncManager::new(0.0);
    assert_eq!(mgr.sync(&files, true, 0.0, false).unwrap().0.len(), 1);
    assert!(mgr.sync(&files, true, 1.0, false).unwrap().0.is_empty());
    std::fs::write(&token, r#"{"access":"BBBB"}"#).unwrap();
    let (uploads, _) = mgr.sync(&files, true, 1.0, false).unwrap();
    assert_eq!(uploads, vec!["/root/.hermes/token.json".to_string()]);
}

#[test]
fn deletion_is_reported_when_a_file_disappears() {
    let dir = tempfile::tempdir().unwrap();
    let credential = dir.path().join("cred_b.json");
    std::fs::write(&credential, "{}").unwrap();
    let mut files = vec![pair(dir.path(), "cred_b.json", "/root/.hermes/cred_b.json")];
    let mut mgr = SyncManager::new(0.0);
    mgr.sync(&files, true, 0.0, false).unwrap();
    std::fs::remove_file(&credential).unwrap();
    let (uploads, deletes) = mgr.sync(&files[..0], true, 1.0, false).unwrap();
    assert!(uploads.is_empty());
    assert_eq!(deletes, vec!["/root/.hermes/cred_b.json".to_string()]);
    files.clear();
}

#[test]
fn rate_limit_and_failure_rollback() {
    let dir = tempfile::tempdir().unwrap();
    let f = dir.path().join("a.txt");
    std::fs::write(&f, "a").unwrap();
    let files = vec![pair(dir.path(), "a.txt", "/root/.hermes/a.txt")];
    let mut mgr = SyncManager::new(10.0);
    mgr.sync(&files, true, 0.0, false).unwrap();
    assert!(mgr.sync(&files, false, 2.0, false).unwrap().0.is_empty());

    let mut failing = SyncManager::new(10.0);
    assert!(failing.sync(&files, true, 0.0, true).is_err());
    assert!(failing.last_sync.is_none());
    assert!(failing.keys.is_empty());
    let (uploads, _) = failing.sync(&files, false, 2.0, false).unwrap();
    assert_eq!(uploads, vec!["/root/.hermes/a.txt".to_string()]);
}

#[test]
fn sync_back_never_overwrites_uploaded_credential_files() {
    let mut local: HashMap<String, Vec<u8>> = HashMap::new();
    local.insert(
        "/root/.hermes/credentials/token.json".into(),
        b"host-token".to_vec(),
    );
    local.insert(
        "/root/.hermes/skills/skill.py".into(),
        b"host-skill".to_vec(),
    );
    let mut remote = HashMap::new();
    remote.insert(
        "/root/.hermes/credentials/token.json".into(),
        b"remote-token".to_vec(),
    );
    remote.insert(
        "/root/.hermes/skills/skill.py".into(),
        b"remote-skill".to_vec(),
    );
    sync_back(
        &remote,
        &["/root/.hermes/credentials/token.json"],
        &mut local,
    );
    assert_eq!(
        local["/root/.hermes/credentials/token.json"],
        b"host-token".to_vec()
    );
    assert_eq!(
        local["/root/.hermes/skills/skill.py"],
        b"remote-skill".to_vec()
    );
}

#[test]
fn a_vanished_file_is_skipped_not_fatal() {
    let dir = tempfile::tempdir().unwrap();
    let f = dir.path().join("ephemeral.txt");
    std::fs::write(&f, "here now").unwrap();
    let files = vec![pair(
        dir.path(),
        "ephemeral.txt",
        "/root/.hermes/ephemeral.txt",
    )];
    let mut mgr = SyncManager::new(0.0);
    std::fs::remove_file(&f).unwrap();
    let (uploads, deletes) = mgr.sync(&files, true, 0.0, false).unwrap();
    assert!(uploads.is_empty() && deletes.is_empty());
}
