//! Parity oracles for `terminal_backends/process_registry_ownership.py` @
//! a6d60ed. Oracles:
//! - `tests/tools/test_terminal_owned_jobs.py` — owned/unowned jobs, yielded
//!   foreground handoff, failed handoff, persisted/recovering/worker jobs.
//! - `tests/terminal_backends/test_local_setsid_descendant_sweep.py` —
//!   `_reap_untracked` must pass the recorded start time and never use a
//!   group signal on a recycled pgid.
//! - `tests/tools/test_process_registry.py` — scope teardown on a failed
//!   post-spawn setup, with no `killpg`.
//!
//! `src/lib.rs` is owned by OpenCode-2 (module declarations route through that
//! lane), so this test includes the source directly instead of editing it.

use std::cell::RefCell;
use std::io;
use std::time::Duration;

#[path = "../src/process_registry_ownership.rs"]
mod ownership;

use ownership::{
    owns_job, own_pty_job, reap_untracked, release_job_group, return_handoff_group, spawn_job,
    take_handoff_group, JobOwnership, OwnershipHost, SpawnedProcess, REAP_WAIT_TIMEOUT,
};

#[derive(Debug, Clone, PartialEq, Eq)]
enum Call {
    Own(Vec<u32>),
    Release(Vec<u32>),
    StopUnit(String),
    Terminate { pid: u32, start_time: u64 },
    Wait { pid: u32, millis: u64 },
}

/// Records the supervisor/scopes calls a real registry host would make.
#[derive(Debug)]
struct RecordingHost {
    windows: bool,
    worker: bool,
    supervised_gateway: bool,
    owned_pid: u32,
    detached_pid: u32,
    fail_teardown: bool,
    calls: RefCell<Vec<Call>>,
}

impl RecordingHost {
    fn new() -> Self {
        Self {
            windows: false,
            worker: false,
            supervised_gateway: false,
            owned_pid: 4242,
            detached_pid: 5252,
            fail_teardown: false,
            calls: RefCell::new(Vec::new()),
        }
    }

    fn calls(&self) -> Vec<Call> {
        self.calls.borrow().clone()
    }
}

impl OwnershipHost for RecordingHost {
    fn is_windows(&self) -> bool {
        self.windows
    }

    fn is_worker_process(&self) -> bool {
        self.worker
    }

    fn is_supervised_gateway_process(&self) -> bool {
        self.supervised_gateway
    }

    fn spawn_owned(&self, _argv: &[String]) -> io::Result<SpawnedProcess> {
        // Upstream `spawn_owned` registers the group with the supervisor.
        self.calls.borrow_mut().push(Call::Own(vec![self.owned_pid]));
        Ok(SpawnedProcess {
            pid: self.owned_pid,
            scope_unit: String::new(),
            owned_pgid: None,
        })
    }

    fn spawn_detached(&self, _argv: &[String]) -> io::Result<SpawnedProcess> {
        // Raw `Popen(start_new_session=True)`: no supervisor call.
        Ok(SpawnedProcess {
            pid: self.detached_pid,
            scope_unit: String::new(),
            owned_pgid: None,
        })
    }

    fn own_process_groups(&self, pgids: &[u32]) {
        self.calls.borrow_mut().push(Call::Own(pgids.to_vec()));
    }

    fn release_process_groups(&self, pgids: &[u32]) {
        self.calls.borrow_mut().push(Call::Release(pgids.to_vec()));
    }

    fn stop_systemd_unit(&self, unit: &str) -> io::Result<()> {
        self.calls
            .borrow_mut()
            .push(Call::StopUnit(unit.to_string()));
        if self.fail_teardown {
            return Err(io::Error::other("scope teardown failed"));
        }
        Ok(())
    }

    fn terminate_host_pid(&self, pid: u32, host_start_time: u64) -> io::Result<()> {
        self.calls.borrow_mut().push(Call::Terminate {
            pid,
            start_time: host_start_time,
        });
        Ok(())
    }

    fn wait_process(&self, pid: u32, timeout: Duration) -> io::Result<()> {
        self.calls.borrow_mut().push(Call::Wait {
            pid,
            millis: timeout.as_millis() as u64,
        });
        Ok(())
    }
}

fn proc(pid: u32, scope_unit: &str, owned_pgid: Option<u32>) -> SpawnedProcess {
    SpawnedProcess {
        pid,
        scope_unit: scope_unit.to_string(),
        owned_pgid,
    }
}

#[test]
fn owns_job_decision_table() {
    let host = RecordingHost::new();
    assert!(owns_job(&host, false, false), "classic foreground owner");
    assert!(!owns_job(&host, true, false), "persist_on_release");
    assert!(!owns_job(&host, false, true), "checkpoint-recovering host");

    let host = RecordingHost {
        worker: true,
        ..RecordingHost::new()
    };
    assert!(!owns_job(&host, false, false), "managed worker");

    let host = RecordingHost {
        supervised_gateway: true,
        ..RecordingHost::new()
    };
    assert!(!owns_job(&host, false, false), "supervised gateway");

    let host = RecordingHost {
        windows: true,
        ..RecordingHost::new()
    };
    assert!(!owns_job(&host, false, false), "Windows: layer-3 job object");
}

#[test]
fn an_owned_job_hands_its_group_to_the_supervisor_and_releases_it_on_exit() {
    let host = RecordingHost::new();
    let mut session = JobOwnership::default();
    let argv = ["sleep".to_string(), "120".to_string()];

    let job = spawn_job(&host, &mut session, &argv, false, false).unwrap();
    assert_eq!(job.pid, 4242);
    assert_eq!(session.owned_pgid, Some(4242));
    assert_eq!(host.calls(), vec![Call::Own(vec![4242])]);

    release_job_group(&host, &mut session);
    assert_eq!(session.owned_pgid, None);
    assert_eq!(
        host.calls(),
        vec![Call::Own(vec![4242]), Call::Release(vec![4242])]
    );
    release_job_group(&host, &mut session);
    assert_eq!(host.calls().len(), 2, "release is idempotent");
}

#[test]
fn unowned_jobs_are_never_handed_to_the_supervisor() {
    for (persist, recovering, worker, gateway) in [
        (true, false, false, false),
        (false, true, false, false),
        (false, false, true, false),
        (false, false, false, true),
    ] {
        let host = RecordingHost {
            worker,
            supervised_gateway: gateway,
            ..RecordingHost::new()
        };
        let mut session = JobOwnership::default();
        let argv = ["exit".to_string()];
        let job = spawn_job(&host, &mut session, &argv, persist, recovering).unwrap();
        assert_eq!(job.pid, host.detached_pid);
        assert_eq!(session.owned_pgid, None);
        assert!(host.calls().is_empty(), "{host:?} handed its job over");
    }
}

#[test]
fn a_pty_job_is_owned_unless_it_must_outlive_the_host() {
    let host = RecordingHost::new();
    let mut session = JobOwnership::default();
    own_pty_job(&host, &mut session, 777, false, false);
    assert_eq!(session.owned_pgid, Some(777));
    assert_eq!(host.calls(), vec![Call::Own(vec![777])]);

    let host = RecordingHost {
        supervised_gateway: true,
        ..RecordingHost::new()
    };
    let mut session = JobOwnership::default();
    own_pty_job(&host, &mut session, 777, false, false);
    assert_eq!(session.owned_pgid, None);
    assert!(host.calls().is_empty());
}

#[test]
fn a_yielded_command_keeps_its_group_until_the_job_ends() {
    let host = RecordingHost::new();
    let mut session = JobOwnership::default();
    let mut job = proc(900, "hermes-worker-proc_1.scope", Some(900));

    take_handoff_group(&host, &mut session, &mut job, false);
    assert_eq!(session.owned_pgid, Some(900), "the job kept the group");
    assert_eq!(session.systemd_unit, "hermes-worker-proc_1.scope");
    assert_eq!(job.owned_pgid, None, "the foreground owner gave it up");
    assert!(host.calls().is_empty(), "the yield released the group");

    release_job_group(&host, &mut session);
    assert_eq!(host.calls(), vec![Call::Release(vec![900])]);
}

#[test]
fn a_gateway_handoff_releases_the_group_it_cannot_supervise() {
    let host = RecordingHost::new();
    let mut session = JobOwnership::default();
    let mut job = proc(900, "", Some(900));

    take_handoff_group(&host, &mut session, &mut job, true);
    assert_eq!(session.owned_pgid, None);
    assert_eq!(job.owned_pgid, None);
    assert_eq!(host.calls(), vec![Call::Release(vec![900])]);
}

#[test]
fn a_failed_handoff_returns_the_group_to_the_foreground_owner() {
    let host = RecordingHost::new();
    let mut session = JobOwnership::default();
    let mut job = proc(4242, "", None);

    return_handoff_group(&host, &mut session, &mut job, Some(4242));
    assert_eq!(session.owned_pgid, None, "the failed handoff holds no job");
    assert_eq!(
        job.owned_pgid,
        Some(4242),
        "the foreground wait owns it again"
    );
    assert_eq!(host.calls(), vec![Call::Own(vec![4242])]);
}

#[test]
fn reap_untracked_uses_recorded_identity_not_a_group_signal() {
    let host = RecordingHost::new();
    let mut session = JobOwnership::default();
    let job = proc(999, "", None);

    reap_untracked(&host, &mut session, &job, 4242);

    assert_eq!(
        host.calls(),
        vec![
            Call::Terminate {
                pid: 999,
                start_time: 4242,
            },
            Call::Wait {
                pid: 999,
                millis: REAP_WAIT_TIMEOUT.as_millis() as u64,
            },
        ]
    );
}

#[test]
fn reap_untracked_tears_down_the_scope_then_releases_the_group() {
    let host = RecordingHost::new();
    let mut session = JobOwnership {
        owned_pgid: Some(123),
        systemd_unit: "hermes-worker-proc_9.scope".to_string(),
    };
    let job = proc(321, "", None);

    reap_untracked(&host, &mut session, &job, 77);

    assert_eq!(
        host.calls(),
        vec![
            Call::StopUnit("hermes-worker-proc_9.scope".to_string()),
            Call::Terminate {
                pid: 321,
                start_time: 77,
            },
            Call::Wait {
                pid: 321,
                millis: 5000,
            },
            Call::Release(vec![123]),
        ]
    );
    assert_eq!(session.owned_pgid, None);
}

#[test]
fn a_failed_scope_teardown_skips_termination_but_still_releases() {
    let host = RecordingHost {
        fail_teardown: true,
        ..RecordingHost::new()
    };
    let mut session = JobOwnership {
        owned_pgid: Some(123),
        systemd_unit: "hermes-worker-proc_9.scope".to_string(),
    };
    let job = proc(321, "", None);

    reap_untracked(&host, &mut session, &job, 77);

    assert_eq!(
        host.calls(),
        vec![
            Call::StopUnit("hermes-worker-proc_9.scope".to_string()),
            Call::Wait {
                pid: 321,
                millis: 5000,
            },
            Call::Release(vec![123]),
        ],
        "no raw group kill on a recycled pgid"
    );
}
