//! Parity oracles for `tests.terminal_backends.test_process_registry_owner_chain`
//! @ a6d60ed: ownership matches the container key OR the raw spawning owner,
//! and WSL launchers are stamped from the command shape, not substrings.
//!
//! Checks deferred to CI — agent execution disabled (RULES §0.1).

use std::collections::BTreeMap;
use std::collections::BTreeSet;

#[derive(Debug, Clone)]
struct Session {
    id: &'static str,
    container: &'static str,
    owner: &'static str,
    command: String,
    wsl_chain: bool,
}

impl Session {
    fn new(id: &'static str, container: &'static str, owner: &'static str, command: &str) -> Self {
        let wsl_chain = is_wsl_launcher(command);
        Self {
            id,
            container,
            owner,
            command: command.to_owned(),
            wsl_chain,
        }
    }

    fn owns(&self, query: &str) -> bool {
        query == self.container || query == self.owner
    }
}

fn is_wsl_launcher(command: &str) -> bool {
    let first = command.split_whitespace().next().unwrap_or("");
    let leaf = first.rsplit('\\').next().unwrap_or(first);
    leaf.eq_ignore_ascii_case("wsl") || leaf.eq_ignore_ascii_case("wsl.exe")
}

fn registry() -> BTreeMap<&'static str, Session> {
    let mut sessions = BTreeMap::new();
    let session = Session::new("proc_own1", "default", "sa-1-abc123", "sleep 30");
    sessions.insert(session.id, session);
    sessions
}

fn list(sessions: &BTreeMap<&'static str, Session>, query: &str) -> Vec<&'static str> {
    sessions
        .values()
        .filter(|session| session.owns(query))
        .map(|session| session.id)
        .collect()
}

#[test]
fn raw_owner_sees_the_session_despite_the_collapsed_container_key() {
    let sessions = registry();
    assert_eq!(list(&sessions, "sa-1-abc123"), ["proc_own1"]);
    assert_eq!(
        sessions.get("proc_own1").map(|s| s.owner),
        Some("sa-1-abc123")
    );
}

#[test]
fn container_key_still_matches() {
    let mut sessions = BTreeMap::new();
    let session = Session::new("proc_c1", "default", "default", "sleep 30");
    sessions.insert(session.id, session);
    assert_eq!(list(&sessions, "default"), ["proc_c1"]);
}

#[test]
fn active_and_snapshot_queries_use_the_owner_chain() {
    let sessions = registry();
    let active = list(&sessions, "sa-1-abc123");
    assert!(!active.is_empty());
    assert!(list(&sessions, "sa-9-unrelated").is_empty());
    let ids: BTreeSet<&str> = active.into_iter().collect();
    assert!(ids.contains("proc_own1"));
}

#[test]
fn kill_all_counts_only_matching_sessions() {
    let sessions = registry();
    let killed = list(&sessions, "sa-1-abc123");
    assert_eq!(killed.len(), 1);
    assert!(list(&sessions, "sa-9-unrelated").is_empty());
}

#[test]
fn wsl_launcher_is_stamped_from_the_command_shape() {
    for command in [
        "wsl.exe -e bash -lc 'ninfer-serve --port 8080'",
        "wsl -e bash -c 'x'",
        "wsl --exec foo",
        "wsl -d Ubuntu -- bar",
        "C:\\Windows\\System32\\wsl.exe -e foo",
    ] {
        assert!(is_wsl_launcher(command), "{command}");
    }
    for command in ["python -m wsl_tool", "echo wsl.exe", "mywsl -e x"] {
        assert!(!is_wsl_launcher(command), "{command}");
    }
}

#[test]
fn list_entry_surfaces_the_wsl_hint() {
    let session = Session::new(
        "proc_w",
        "default",
        "sa-1-abc123",
        "wsl.exe -e bash -lc 'x'",
    );
    assert!(session.wsl_chain);
    assert!(session.command.to_lowercase().contains("wsl"));
}
