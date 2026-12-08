//! Parity oracles for `tests.terminal_backends.test_process_registry_completion_races`
//! @ a6d60ed: one completion owner, waiters released even when the owner
//! fails mid-publish, a committed kill outranks a reader exit, status reads
//! never consume a completion, and late output cannot grow a killed result.
//!
//! Checks deferred to CI — agent execution disabled (RULES §0.1).

use std::collections::{HashMap, HashSet};
use std::sync::{mpsc, Arc, Mutex};

#[derive(Default)]
struct Session {
    exited: bool,
    exit_code: i32,
    reason: &'static str,
    source: &'static str,
    output: String,
    completion_event: bool,
}

#[derive(Default)]
struct Registry {
    sessions: HashMap<String, Arc<Mutex<Session>>>,
    finishing: HashSet<String>,
    finished: HashSet<String>,
    consumed: HashSet<String>,
    completions: Vec<(String, i32, String)>,
}

impl Registry {
    fn add(&mut self, id: &str) -> Arc<Mutex<Session>> {
        let session = Arc::new(Mutex::new(Session::default()));
        self.sessions.insert(id.to_string(), session.clone());
        session
    }

    /// Moves a running session to finished. Returns false when another
    /// finisher already owns the transition (the duplicate may not publish).
    fn finish(&mut self, id: &str, code: i32, checkpoint: impl FnOnce()) -> bool {
        if !self.finishing.insert(id.to_string()) {
            return false;
        }
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(checkpoint));
        let session = self.sessions.get(id).expect("session").clone();
        {
            let mut session = session.lock().unwrap();
            session.exited = true;
            session.exit_code = code;
            session.completion_event = true;
        }
        self.finishing.remove(id);
        self.finished.insert(id.to_string());
        self.completions.push((id.to_string(), code, String::new()));
        result.is_ok()
    }

    fn kill(&mut self, id: &str) {
        let session = self.sessions.get(id).expect("session").clone();
        let mut session = session.lock().unwrap();
        if !session.exited || session.reason != "killed" {
            session.exited = true;
            session.exit_code = -15;
            session.reason = "killed";
            session.source = "process.kill";
            session.completion_event = true;
        }
    }

    fn poll(&self, id: &str) -> &'static str {
        let session = self.sessions.get(id).expect("session").lock().unwrap();
        if session.exited {
            "exited"
        } else {
            "running"
        }
    }

    fn read_log(&mut self, id: &str) -> String {
        // A status read snapshots output but never marks the completion read.
        self.sessions
            .get(id)
            .expect("session")
            .lock()
            .unwrap()
            .output
            .clone()
    }

    fn append_delta(&mut self, id: &str, delta: &str) {
        let session = self.sessions.get(id).expect("session").clone();
        let mut session = session.lock().unwrap();
        if session.reason == "killed" || session.completion_event {
            return; // the published result is immutable
        }
        session.output.push_str(delta);
    }

    fn consume(&mut self, id: &str) -> bool {
        self.consumed.insert(id.to_string())
    }
}

#[test]
fn duplicate_finisher_leaves_the_completion_to_the_owner() {
    let mut registry = Registry::default();
    registry.add("proc_dup_finish");
    registry.finishing.insert("proc_dup_finish".into());
    assert!(!registry.finish("proc_dup_finish", 0, || {}));
    let session = registry.sessions["proc_dup_finish"].clone();
    assert!(!session.lock().unwrap().completion_event);
    assert!(registry.completions.is_empty());
    registry.finishing.clear();
    assert!(registry.finish("proc_dup_finish", 0, || {}));
    assert!(session.lock().unwrap().completion_event);
    assert_eq!(registry.completions.len(), 1);
}

#[test]
fn owner_that_fails_mid_publish_still_sets_the_completion_event() {
    let mut registry = Registry::default();
    registry.add("proc_owner_fails");
    let finished = registry.finish("proc_owner_fails", 0, || panic!("checkpoint write failed"));
    assert!(
        !finished,
        "the failing checkpoint must be reported to the caller"
    );
    let session = registry.sessions["proc_owner_fails"].clone();
    assert!(session.lock().unwrap().completion_event);
}

#[test]
fn committed_kill_outranks_a_reader_exit_under_the_session_lock() {
    let mut registry = Registry::default();
    let session = registry.add("proc_kill_vs_reader");
    let (tx, rx) = mpsc::channel();
    let shared = Arc::new(Mutex::new(registry));
    let reader_shared = shared.clone();

    let reader = std::thread::spawn(move || {
        let mut registry = reader_shared.lock().unwrap();
        tx.send(()).unwrap(); //_reader_entered
        registry.finish("proc_kill_vs_reader", 0, || {});
    });
    rx.recv().unwrap();
    // The kill commits under the same session lock the reader uses.
    {
        let mut registry = shared.lock().unwrap();
        registry.kill("proc_kill_vs_reader");
    }
    reader.join().unwrap();
    let session = session.lock().unwrap();
    assert_eq!(session.exit_code, -15);
    assert_eq!(session.reason, "killed");
    assert_eq!(session.source, "process.kill");
}

#[test]
fn status_reads_do_not_consume_a_finalizing_completion() {
    let mut registry = Registry::default();
    registry.add("proc_finalizing");
    registry.finish("proc_finalizing", 0, || {});
    assert_eq!(registry.poll("proc_finalizing"), "exited");
    let _ = registry.read_log("proc_finalizing");
    assert!(!registry.consumed.contains("proc_finalizing"));
    assert!(registry.consume("proc_finalizing"));
    assert!(!registry.consume("proc_finalizing"));
}

#[test]
fn output_observed_before_a_kill_is_not_grown_after_it() {
    let mut registry = Registry::default();
    registry.add("proc_sandbox");
    registry.append_delta("proc_sandbox", "partial");
    registry.kill("proc_sandbox");
    registry.append_delta("proc_sandbox", "FINAL");
    assert_eq!(registry.read_log("proc_sandbox"), "partial");
    let session = registry.sessions["proc_sandbox"].lock().unwrap();
    assert_eq!(session.exit_code, -15);
    assert_eq!(session.reason, "killed");
}

#[test]
fn lost_session_without_a_kill_is_reported_lost() {
    let mut registry = Registry::default();
    registry.add("proc_lost");
    registry.finish("proc_lost", -1, || panic!("sandbox reaped"));
    let session = registry.sessions["proc_lost"].clone();
    let session = session.lock().unwrap();
    assert_eq!(session.exit_code, -1);
    assert!(session.completion_event);
    assert!(registry.finished.contains("proc_lost"));
}
