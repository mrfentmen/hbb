//! Rust parity for `cron/delivery_queue.py` @ a6d60ed.
//!
//! Mirrors `tests/cron/test_delivery_queue.py` and
//! `tests/cron/test_delivery_queue_retention_race.py`: at-most-once claims,
//! instant ordering across DST, bounded retention with durable tombstones,
//! the failure lane, legacy schema migration, wait-timeout fencing, dead-owner
//! fencing, error redaction, deferral of never-attempted sends, and terminal
//! persistence when retention races a repeated enqueue.
//!
//! Executable check deferred to CI (agent execution disabled, RULES §0.1).

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use hermes_cron::delivery_queue::DeliveryQueue;
use rusqlite::Connection;
use serde_json::{json, Value};
use tempfile::TempDir;

fn queue(dir: &TempDir) -> DeliveryQueue {
    DeliveryQueue::new(dir.path().join("deliveries.db"))
}

fn no_send() -> impl Fn(&Value, &str, bool) -> Result<(), String> {
    |_job: &Value, _content: &str, _failure: bool| -> Result<(), String> {
        panic!("no send expected")
    }
}

#[test]
fn pending_delivery_is_claimed_and_sent_once() {
    let dir = tempfile::tempdir().unwrap();
    let queue = queue(&dir);
    queue
        .enqueue("exec-1", &json!({"id": "job-1"}), "brief", false)
        .unwrap();

    let calls = Arc::new(std::sync::Mutex::new(Vec::new()));
    let sink = calls.clone();
    let send = move |job: &Value, content: &str, failure: bool| -> Result<(), String> {
        sink.lock()
            .unwrap()
            .push((job.clone(), content.to_owned(), failure));
        Ok(())
    };

    assert_eq!(queue.drain(&send, 20).unwrap(), 1);
    assert_eq!(queue.drain(&send, 20).unwrap(), 0);
    let calls = calls.lock().unwrap();
    assert_eq!(calls.len(), 1);
    assert_eq!(
        calls[0],
        (json!({"id": "job-1"}), "brief".to_owned(), false)
    );
    drop(calls);

    let status = queue.get_status("exec-1").unwrap().unwrap();
    assert_eq!(status.status, "delivered");
    assert_eq!(status.job_json, "{}");
    assert_eq!(status.content, "");
}

#[test]
fn pending_deliveries_are_claimed_in_instant_order_across_dst_fall_back() {
    // 01:10-05:00 is 20 minutes after 01:50-04:00 but sorts first as text.
    let dir = tempfile::tempdir().unwrap();
    let tick = Arc::new(AtomicUsize::new(0));
    let clock = tick.clone();
    let queue = queue(&dir).with_clock(Arc::new(move || {
        if clock.fetch_add(1, Ordering::SeqCst) == 0 {
            "2026-11-01T01:50:00-04:00".to_owned()
        } else {
            "2026-11-01T01:10:00-05:00".to_owned()
        }
    }));

    queue
        .enqueue("exec-z-earlier", &json!({"id": "job-1"}), "first", false)
        .unwrap();
    queue
        .enqueue("exec-a-later", &json!({"id": "job-2"}), "second", false)
        .unwrap();

    assert_eq!(
        queue.claim_next().unwrap().unwrap().execution_id,
        "exec-z-earlier"
    );
    assert_eq!(
        queue.claim_next().unwrap().unwrap().execution_id,
        "exec-a-later"
    );
}

#[test]
fn terminal_delivery_retention_is_bounded() {
    let dir = tempfile::tempdir().unwrap();
    let queue = queue(&dir).with_max_terminal_deliveries(2);
    for index in 0..4 {
        let execution_id = format!("exec-{index}");
        queue
            .enqueue(
                &execution_id,
                &json!({"id": format!("job-{index}")}),
                &format!("brief-{index}"),
                false,
            )
            .unwrap();
        assert_eq!(
            queue.claim_next().unwrap().unwrap().execution_id,
            execution_id
        );
        assert!(queue.finish(&execution_id, None, false).unwrap());
    }

    for index in 0..4 {
        let status = queue.get_status(&format!("exec-{index}")).unwrap().unwrap();
        assert_eq!(status.status, "delivered");
    }

    // Retention may discard verbose rows, never the idempotency tombstone.
    let sends = Arc::new(AtomicUsize::new(0));
    let sink = sends.clone();
    let send = move |_job: &Value, _content: &str, _failure: bool| -> Result<(), String> {
        sink.fetch_add(1, Ordering::SeqCst);
        Ok(())
    };
    queue
        .enqueue(
            "exec-0",
            &json!({"id": "job-replayed"}),
            "duplicate brief",
            false,
        )
        .unwrap();
    assert_eq!(queue.drain(&send, 20).unwrap(), 0);
    assert_eq!(sends.load(Ordering::SeqCst), 0);
}

#[test]
fn failure_delivery_lane_survives_durable_handoff() {
    let dir = tempfile::tempdir().unwrap();
    let queue = queue(&dir);
    queue
        .enqueue(
            "exec-failure",
            &json!({"id": "job-failure", "failure_deliver": "local"}),
            "failed",
            true,
        )
        .unwrap();

    let calls = Arc::new(std::sync::Mutex::new(Vec::new()));
    let sink = calls.clone();
    let send = move |job: &Value, content: &str, failure: bool| -> Result<(), String> {
        sink.lock()
            .unwrap()
            .push((job.clone(), content.to_owned(), failure));
        Ok(())
    };
    assert_eq!(queue.drain(&send, 20).unwrap(), 1);
    let calls = calls.lock().unwrap();
    assert_eq!(calls.len(), 1);
    assert_eq!(
        calls[0],
        (
            json!({"id": "job-failure", "failure_deliver": "local"}),
            "failed".to_owned(),
            true
        )
    );
}

#[test]
fn legacy_queue_schema_adds_failure_lane_before_enqueue() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("deliveries.db");
    {
        let conn = Connection::open(&db).unwrap();
        conn.execute(
            "CREATE TABLE deliveries (
                 execution_id TEXT PRIMARY KEY,
                 job_json TEXT NOT NULL,
                 content TEXT NOT NULL,
                 status TEXT NOT NULL,
                 owner_process_id TEXT,
                 owner_pid INTEGER,
                 owner_started_at INTEGER,
                 created_at TEXT NOT NULL,
                 finished_at TEXT,
                 error TEXT
               )",
            [],
        )
        .unwrap();
    }
    let queue = DeliveryQueue::new(db);
    queue
        .enqueue(
            "exec-migrated",
            &json!({"id": "job-migrated"}),
            "failed",
            true,
        )
        .unwrap();
    assert!(
        queue
            .get_status("exec-migrated")
            .unwrap()
            .unwrap()
            .for_failure
    );
}

#[test]
fn wait_timeout_marks_inflight_delivery_unknown_without_retry() {
    let dir = tempfile::tempdir().unwrap();
    let queue = queue(&dir);
    let job = json!({"id": "job-inflight"});
    queue
        .enqueue("exec-inflight", &job, "result", false)
        .unwrap();
    assert!(queue.claim_next().unwrap().is_some());

    let error = queue
        .enqueue_and_wait("exec-inflight", &job, "result", false, Some(0.0))
        .unwrap()
        .expect("in-flight delivery must be fenced");
    assert!(error.contains("outcome is unknown"), "{error}");
    let status = queue.get_status("exec-inflight").unwrap().unwrap();
    assert_eq!(status.status, "unknown");
    assert_eq!(queue.drain(&no_send(), 20).unwrap(), 0);
}

#[test]
fn dead_delivery_owner_becomes_unknown_and_is_not_retried() {
    let dir = tempfile::tempdir().unwrap();
    let owner = queue(&dir).with_process_id("gateway-1");
    owner
        .enqueue("exec-1", &json!({"id": "job-1"}), "brief", false)
        .unwrap();
    assert!(owner.claim_next().unwrap().is_some());

    let replacement = queue(&dir)
        .with_process_id("replacement-gateway")
        .with_liveness(Arc::new(|_pid, _started| false));
    assert_eq!(replacement.recover_abandoned().unwrap(), 1);
    assert_eq!(replacement.drain(&no_send(), 20).unwrap(), 0);
    assert_eq!(
        replacement.get_status("exec-1").unwrap().unwrap().status,
        "unknown"
    );
}

#[test]
fn delivery_failure_is_terminal_not_retried_and_redacted() {
    let dir = tempfile::tempdir().unwrap();
    let queue = queue(&dir);
    queue
        .enqueue("exec-1", &json!({"id": "job-1"}), "brief", false)
        .unwrap();
    let send = |_job: &Value, _content: &str, _failure: bool| -> Result<(), String> {
        Err("request failed: https://example.test/?token=TOKEN123".to_owned())
    };

    assert_eq!(queue.drain(&send, 20).unwrap(), 1);
    assert_eq!(queue.drain(&send, 20).unwrap(), 0);
    let status = queue.get_status("exec-1").unwrap().unwrap();
    assert_eq!(status.status, "failed");
    let error = status.error.unwrap();
    assert!(!error.contains("TOKEN123"), "{error}");
    assert!(error.contains("token=***"), "{error}");
}

#[test]
fn wait_timeout_leaves_unclaimed_delivery_queued_for_next_gateway() {
    // A row nobody claimed was never attempted: not uncertain, so it is deferred.
    let dir = tempfile::tempdir().unwrap();
    let queue = queue(&dir);
    let job = json!({"id": "job-3", "deliver": "origin"});
    assert!(queue
        .enqueue_and_wait("exec-3", &job, "result", false, Some(0.0))
        .unwrap()
        .is_none());
    let status = queue.get_status("exec-3").unwrap().unwrap();
    assert_eq!(status.status, "pending");

    let calls = Arc::new(std::sync::Mutex::new(Vec::new()));
    let sink = calls.clone();
    let send = move |job: &Value, content: &str, failure: bool| -> Result<(), String> {
        sink.lock()
            .unwrap()
            .push((job.clone(), content.to_owned(), failure));
        Ok(())
    };
    assert_eq!(queue.drain(&send, 20).unwrap(), 1);
    let calls = calls.lock().unwrap();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0], (job, "result".to_owned(), false));
    drop(calls);
    assert_eq!(
        queue.get_status("exec-3").unwrap().unwrap().status,
        "delivered"
    );
}

#[test]
fn same_gateway_recovers_terminalization_failure_without_resending() {
    let dir = tempfile::tempdir().unwrap();
    let queue = queue(&dir).with_busy_timeout_ms(50);
    queue
        .enqueue("exec-4", &json!({"id": "job-4"}), "result", false)
        .unwrap();

    // Hold SQLite's writer lock inside `send` so the write-back in `finish`
    // fails, as an unavailable database does upstream. The lock is released
    // after drain returns, before the next drain fences the row.
    let db = queue.path().to_path_buf();
    let held: Arc<std::sync::Mutex<Option<Connection>>> = Arc::new(std::sync::Mutex::new(None));
    let slot = held.clone();
    let send = move |_job: &Value, _content: &str, _failure: bool| -> Result<(), String> {
        let conn = Connection::open(&db).unwrap();
        conn.busy_timeout(Duration::from_millis(50)).unwrap();
        conn.execute_batch("BEGIN IMMEDIATE").unwrap();
        *slot.lock().unwrap() = Some(conn);
        Ok(())
    };

    assert!(queue.drain(&send, 20).is_err());
    held.lock().unwrap().take();

    let sends = Arc::new(AtomicUsize::new(0));
    let sink = sends.clone();
    let send = move |_job: &Value, _content: &str, _failure: bool| -> Result<(), String> {
        sink.fetch_add(1, Ordering::SeqCst);
        Ok(())
    };
    assert_eq!(queue.drain(&send, 20).unwrap(), 0);
    assert_eq!(sends.load(Ordering::SeqCst), 0);
    let status = queue.get_status("exec-4").unwrap().unwrap();
    assert_eq!(status.status, "unknown");
    assert!(status.error.unwrap().contains("not retried"));
}

#[test]
fn enqueue_during_retention_never_recreates_delivered_request() {
    let dir = tempfile::tempdir().unwrap();
    let pruner = queue(&dir)
        .with_max_terminal_deliveries(0)
        .with_busy_timeout_ms(10);
    let queue = queue(&dir);
    queue
        .enqueue("execution", &json!({"id": "job"}), "original", false)
        .unwrap();
    let sends = Arc::new(AtomicUsize::new(0));
    let sink = sends.clone();
    let send = move |_job: &Value, _content: &str, _failure: bool| -> Result<(), String> {
        sink.fetch_add(1, Ordering::SeqCst);
        Ok(())
    };
    assert_eq!(queue.drain(&send, 20).unwrap(), 1);

    let pruned = Arc::new(AtomicUsize::new(0));
    let counted = pruned.clone();
    let worker = thread::spawn(move || {
        for _ in 0..50 {
            if pruner.prune_terminal().is_ok() {
                counted.fetch_add(1, Ordering::SeqCst);
            }
        }
    });

    let replay = queue
        .enqueue("execution", &json!({"id": "job"}), "duplicate", false)
        .unwrap();
    worker.join().unwrap();
    assert!(pruned.load(Ordering::SeqCst) > 0);
    queue.prune_terminal().unwrap();

    assert_eq!(replay.status, "delivered");
    assert_eq!(
        queue.get_status("execution").unwrap().unwrap().status,
        "delivered"
    );
    assert_eq!(queue.drain(&send, 20).unwrap(), 0);
    assert_eq!(sends.load(Ordering::SeqCst), 1);
}
