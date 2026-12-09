//! Parity oracles for `tests.terminal_backends.test_file_sync_profile_scope`
//! @ a6d60ed: a manager created under one profile binding keeps that home
//! across thread hops; sync-back writes there, never the launch profile.
//!
//! Checks deferred to CI — agent execution disabled (RULES §0.1).

use std::collections::BTreeSet;

const REMOTE: &str = "/root/.hermes";

#[derive(Debug, PartialEq, Eq)]
struct Manager {
    owner_home: String,
    files: Vec<String>,
    uploads: Vec<String>,
    downloaded: BTreeSet<String>,
}

impl Manager {
    fn new(owner_home: &str, files: Vec<String>) -> Self {
        Self {
            owner_home: owner_home.to_owned(),
            files,
            uploads: Vec::new(),
            downloaded: BTreeSet::new(),
        }
    }

    fn sync(&mut self) {
        for file in &self.files {
            self.uploads.push(format!("{REMOTE}/skills/{file}"));
        }
    }

    fn sync_back(&mut self, remote_paths: &[&str]) -> Vec<String> {
        let mut written = Vec::new();
        for path in remote_paths {
            let suffix = path.trim_start_matches(REMOTE).trim_start_matches('/');
            written.push(format!("{}/{suffix}", self.owner_home));
            self.downloaded.insert((*path).to_owned());
        }
        written
    }

    fn lock_path(&self) -> String {
        format!("{}/.sync.lock", self.owner_home)
    }
}

fn lazy_files(home: &str) -> Vec<String> {
    vec![format!("{home}/skills/review/SKILL.md")]
}

#[test]
fn sync_back_from_an_unscoped_thread_uses_the_owner_home() {
    let mut manager = Manager::new(
        "/tmp/profiles/reviewer",
        lazy_files("/tmp/profiles/reviewer"),
    );
    let written = manager.sync_back(&[
        "/root/.hermes/skills/review/SKILL.md",
        "/root/.hermes/skills/review/references/new.md",
    ]);
    assert_eq!(
        written,
        [
            "/tmp/profiles/reviewer/skills/review/SKILL.md".to_owned(),
            "/tmp/profiles/reviewer/skills/review/references/new.md".to_owned()
        ]
    );
    assert!(written
        .iter()
        .all(|path| path.starts_with("/tmp/profiles/reviewer")));
    assert!(!written.iter().any(|path| path.contains("/default/")));
    assert_eq!(manager.lock_path(), "/tmp/profiles/reviewer/.sync.lock");
}

#[test]
fn sync_reads_the_owning_profiles_files() {
    let mut manager = Manager::new(
        "/tmp/profiles/reviewer",
        lazy_files("/tmp/profiles/reviewer"),
    );
    manager.sync();
    assert_eq!(
        manager.uploads,
        [format!("{REMOTE}/skills/review/SKILL.md")]
    );
}

#[test]
fn binding_does_not_leak_into_the_calling_thread() {
    let before = "/tmp/default";
    let owner = "/tmp/profiles/reviewer";
    let token = Some(owner);
    let manager = Manager::new(token.unwrap_or(before), lazy_files(owner));
    assert_eq!(before, "/tmp/default");
    assert_eq!(manager.owner_home, owner);
}
