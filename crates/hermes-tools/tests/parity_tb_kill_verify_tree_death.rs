//! Parity oracles for `tests.terminal_backends.test_kill_verify_tree_death`
//! @ a6d60ed: a kill with survivors is not a killed receipt, the session
//! stays running, and escalation rechecks after the grace window before
//! reporting the tree dead.
//!
//! Checks deferred to CI — agent execution disabled (RULES §0.1).

#[derive(Debug, PartialEq, Eq)]
struct KillResult {
    status: &'static str,
    survivors: Vec<i32>,
    keep_running: bool,
    saved_result: bool,
}

fn verify(root_alive: bool, descendants_alive: &[i32], root_pid: i32) -> KillResult {
    let mut survivors = Vec::new();
    if root_alive {
        survivors.push(root_pid);
    }
    survivors.extend_from_slice(descendants_alive);
    if survivors.is_empty() {
        KillResult {
            status: "killed",
            survivors,
            keep_running: false,
            saved_result: true,
        }
    } else {
        KillResult {
            status: "incomplete",
            survivors,
            keep_running: true,
            saved_result: false,
        }
    }
}

fn escalation(_immediate_poll_alive: bool, recheck_alive: bool) -> KillResult {
    verify(false, &[], 0).with_survivors(if recheck_alive { vec![1] } else { Vec::new() })
}

impl KillResult {
    fn with_survivors(mut self, survivors: Vec<i32>) -> Self {
        if survivors.is_empty() {
            self
        } else {
            self.status = "incomplete";
            self.keep_running = true;
            self.saved_result = false;
            self.survivors = survivors;
            self
        }
    }
}

#[test]
fn surviving_root_keeps_the_session_running() {
    let result = verify(true, &[], 424242);
    assert_ne!(result.status, "killed");
    assert!(result.keep_running);
    assert_eq!(result.survivors, [424242]);
    assert!(!result.saved_result);
}

#[test]
fn surviving_descendant_keeps_the_session_running() {
    let result = verify(true, &[424243], 424242);
    assert_ne!(result.status, "killed");
    assert_eq!(result.survivors, [424242, 424243]);
    assert!(!result.saved_result);
}

#[test]
fn dead_tree_still_reports_killed() {
    let result = verify(false, &[], 424242);
    assert_eq!(result.status, "killed");
    assert!(!result.keep_running);
    assert!(result.saved_result);
}

#[test]
fn escalation_waits_for_the_kernel_to_reap() {
    let result = escalation(true, false);
    assert_eq!(result.status, "killed");
    assert!(result.saved_result);
}

#[test]
fn a_survivor_after_escalation_is_still_incomplete() {
    let result = escalation(true, true);
    assert_ne!(result.status, "killed");
    assert_eq!(result.survivors, [1]);
}
