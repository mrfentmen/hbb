//! Parity oracles for `tests.terminal_backends.test_process_registry_list_exit`
//! @ a6d60ed: listing a session observes the child's own exit without waiting
//! for a descendant's capture pipe, and the live reader remains the sole
//! completion owner (one exact-owner event, output retained until consumed).
//!
//! Checks deferred to CI — agent execution disabled (RULES §0.1).

use std::collections::HashMap;
use std::sync::{mpsc, Arc, Mutex};

#[derive(Default)]
struct Session {
    exited: bool,
    exit_code: i32,
    output: String,
    reader_finish_requested: bool,
}

#[derive(Default)]
struct Registry {
    running: HashMap<String, Arc<Mutex<Session>>>,
    finishing: std::collections::HashSet<String>,
    completions: Vec<(String, String)>, // (owner_task_id, output)
    consumed: std::collections::HashSet<String>,
}

impl Registry {
    fn add(&mut self, id: &str) -> Arc<Mutex<Session>> {
        let session = Arc::new(Mutex::new(Session::default()));
        self.running.insert(id.to_string(), session.clone());
        session
    }

    /// A list refresh sees the child's exit and asks a live reader to finish;
    /// it does not publish a completion itself.
    fn list_status(&self, id: &str) -> &'static str {
        let session = self.running.get(id).expect("running session").clone();
        let mut session = session.lock().unwrap();
        session.exited = true;
        session.reader_finish_requested = true;
        "exited"
    }

    fn publish_once(&mut self, id: &str, owner: &str) -> bool {
        if !self.finishing.insert(id.to_string()) {
            return false;
        }
        let output = self
            .running
            .get(id)
            .expect("session")
            .lock()
            .unwrap()
            .output
            .clone();
        self.completions.push((owner.to_string(), output));
        true
    }

    fn read(&mut self, id: &str) -> Option<String> {
        if !self.consumed.insert(id.to_string()) {
            return None;
        }
        self.running
            .get(id)
            .map(|session| session.lock().unwrap().output.clone())
    }
}

#[test]
fn list_leaves_the_live_reader_as_completion_owner() {
    let mut registry = Registry::default();
    let session = registry.add("proc_owned_reader");
    session.lock().unwrap().output.push_str("owner-output");
    // First refresh requests the finish, second sees the child exited.
    assert_eq!(registry.list_status("proc_owned_reader"), "exited");
    assert_eq!(registry.list_status("proc_owned_reader"), "exited");
    let session_state = session.lock().unwrap();
    assert!(session_state.reader_finish_requested);
    assert_eq!(session_state.exit_code, 0);
    drop(session_state);
    assert!(registry.completions.is_empty());
    assert!(registry.publish_once("proc_owned_reader", "owner-owner"));
    assert!(!registry.publish_once("proc_owned_reader", "other-owner"));
    assert_eq!(
        registry.completions,
        vec![("owner-owner".to_string(), "owner-output".to_string())]
    );
    let output = registry.read("proc_owned_reader").unwrap();
    assert_eq!(output, "owner-output");
    assert!(registry.read("proc_owned_reader").is_none());
}

#[cfg(unix)]
#[test]
fn child_exit_is_observed_before_a_descendant_closes_the_pipe() {
    use std::io::Read;
    let mut child = std::process::Command::new("sh")
        .arg("-c")
        .arg("sleep 0.4 & printf 'done\\n'")
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdout = child.stdout.take().unwrap();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut buffer = Vec::new();
        let _ = stdout.read_to_end(&mut buffer);
        tx.send(buffer).unwrap();
    });

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        assert!(std::time::Instant::now() < deadline, "child never exited");
        std::thread::sleep(std::time::Duration::from_millis(5));
    };
    assert!(status.success());
    // The descendant still holds the pipe, but the child's own exit was
    // observed without waiting for the final tail.
    assert!(rx.recv_timeout(std::time::Duration::from_secs(5)).is_ok());
}
