//! Rust parity for `cron/store_health.py` and its upstream tests
//! (`tests/cron/test_due_scan_save_failure.py`,
//! `tests/monitoring/test_cron_health_export.py`, `tests/hermes_cli/test_doctor.py`).
//! Executable checks deferred to CI (agent execution disabled per RULES §0.1).

use std::cell::Cell;
use std::fs;
use std::sync::{Arc, Mutex};

use chrono::{Local, SecondsFormat, TimeZone};
use hermes_cron::store_health::{
    degraded_record, degraded_records, describe_error, dispatch_blocked_at, end_recovery_window,
    errno_name, forget_stores, free_bytes, home_store_key, is_root, is_unwritable_errno,
    note_unwritable_at, note_writable_at, outage_covers, probe_report, probe_store,
    recheck_idle_at, set_transition_listener, store_key, Listener, StoreDegraded, StoreWriteError,
    LOW_FREE_BYTES, PROBE_INTERVAL_SECONDS, UNWRITABLE_ERRNOS,
};
use serde_json::json;
use tempfile::tempdir;

struct ListenerGuard;

impl Drop for ListenerGuard {
    fn drop(&mut self) {
        set_transition_listener(None);
    }
}

#[test]
fn error_and_notice_fields_match_upstream_strings() {
    assert_eq!(
        describe_error(Some(28), "No space left on device"),
        "ENOSPC: No space left on device"
    );
    assert_eq!(describe_error(Some(0), "odd"), "odd");
    assert_eq!(describe_error(None, "boom"), "boom");

    let record = StoreDegraded {
        store: "/home/p/cron".into(),
        since: 1_700_000_000.0,
        error: "ENOSPC: No space left on device".into(),
        recovered_at: None,
        sites: Default::default(),
        skipped: Default::default(),
        last_probe: None,
    };
    let fields = record.notice_fields();
    let expected_since = Local
        .timestamp_opt(1_700_000_000, 0)
        .single()
        .unwrap()
        .to_rfc3339_opts(SecondsFormat::Secs, false);
    assert_eq!(fields.since, expected_since);
    assert_eq!(fields.store, "/home/p/cron");
    assert_eq!(fields.error, "ENOSPC: No space left on device");
    assert_eq!(
        fields.fix,
        "free disk space, remount it read-write, or fix permissions on /home/p/cron"
    );
    assert_eq!(fields.skipped, 0);
}

#[test]
fn one_record_per_store_counts_distinct_skipped_runs_and_sites() {
    let dir = tempdir().unwrap();
    let cron = dir.path().join("cron");
    fs::create_dir_all(&cron).unwrap();
    let jobs = [
        json!({"id": "a", "next_run_at": "t1"}),
        json!({"id": "a", "next_run_at": "t1"}),
        json!({"id": "b", "next_run_at": "t2"}),
    ];
    let enospc = StoreWriteError::new(28, "No space left on device");

    note_unwritable_at(&enospc, "x", "scan", &jobs, &cron, 100.0, 0.0);
    let record = degraded_record(&cron).unwrap();
    assert_eq!(record.store, store_key(&cron));
    assert_eq!(record.since, 100.0);
    assert_eq!(record.error, "ENOSPC: No space left on device");
    assert_eq!(record.skipped_runs(), 2);
    assert!(record.sites.contains("scan"));
    assert_eq!(record.last_probe, None);

    let erofs = StoreWriteError::new(30, "Read-only file system");
    note_unwritable_at(&erofs, "x", "advance", &jobs, &cron, 200.0, 5.0);
    let record = degraded_record(&cron).unwrap();
    assert_eq!(record.since, 100.0, "later writes must not restart the outage");
    assert_eq!(record.error, "EROFS: Read-only file system");
    assert_eq!(record.sites.len(), 2);
    assert_eq!(record.last_probe, Some(5.0), "dispatch writes throttle probes");
    assert_eq!(record.skipped_runs(), 2);
}

#[test]
fn transitions_recover_and_carry_the_outage_start() {
    let dir = tempdir().unwrap();
    let cron = dir.path().join("cron");
    fs::create_dir_all(&cron).unwrap();
    let key = store_key(&cron);
    let events = Arc::new(Mutex::new(Vec::<(String, f64, usize)>::new()));
    let sink = Arc::clone(&events);
    let listener: Listener = Arc::new(move |event: &str, record: &StoreDegraded| {
        if record.store == key {
            sink.lock()
                .unwrap()
                .push((event.to_owned(), record.since, record.skipped_runs()));
        }
    });
    set_transition_listener(Some(listener));
    let _guard = ListenerGuard;

    let enospc = StoreWriteError::new(28, "No space left on device");
    note_unwritable_at(
        &enospc,
        "x",
        "scan",
        &[json!({"id": "once", "next_run_at": "t"})],
        &cron,
        100.0,
        0.0,
    );
    note_writable_at(&cron, 200.0);
    assert!(degraded_record(&cron).is_none());
    assert!(outage_covers(&cron, 95.0, 5.0), "grace reaches into the outage");
    assert!(!outage_covers(&cron, 250.0, 0.0), "later runs are not covered");

    note_unwritable_at(&enospc, "x", "scan", &[], &cron, 300.0, 100.0);
    let record = degraded_record(&cron).unwrap();
    assert_eq!(record.since, 100.0, "an ended outage carries its start");
    assert_eq!(record.skipped_runs(), 0);

    let seen = events.lock().unwrap().clone();
    assert_eq!(seen.len(), 3);
    assert_eq!((seen[0].0.as_str(), seen[0].1, seen[0].2), ("unwritable", 100.0, 1));
    assert_eq!((seen[1].0.as_str(), seen[1].1), ("recovered", 100.0));
    assert_eq!((seen[2].0.as_str(), seen[2].1, seen[2].2), ("unwritable", 300.0, 0));
}

#[test]
fn end_recovery_window_restores_normal_grace() {
    let dir = tempdir().unwrap();
    let cron = dir.path().join("cron");
    fs::create_dir_all(&cron).unwrap();
    let enospc = StoreWriteError::new(28, "No space left on device");
    note_unwritable_at(&enospc, "x", "scan", &[], &cron, 100.0, 0.0);
    note_writable_at(&cron, 200.0);
    assert!(outage_covers(&cron, 150.0, 0.0));
    end_recovery_window(&cron);
    assert!(!outage_covers(&cron, 150.0, 0.0));
}

#[test]
fn dispatch_blocked_throttles_the_probe_and_records_skipped_runs() {
    let dir = tempdir().unwrap();
    let cron = dir.path().join("cron");
    fs::create_dir_all(&cron).unwrap();
    fs::write(cron.join("jobs.json"), b"{}").unwrap();
    let due = [json!({"id": "j", "next_run_at": "t"})];
    let enospc = StoreWriteError::new(28, "No space left on device");

    // Entered in load/scan: dispatch gets its first attempt even though degraded.
    note_unwritable_at(&enospc, "x", "scan", &[], &cron, 0.0, 0.0);
    assert!(!dispatch_blocked_at(&due, &cron, 0.0));
    note_unwritable_at(&enospc, "x", "advance", &[], &cron, 0.0, 0.0);

    assert!(dispatch_blocked_at(&due, &cron, PROBE_INTERVAL_SECONDS / 2.0));
    let record = degraded_record(&cron).unwrap();
    assert_eq!(record.last_probe, Some(0.0), "throttled calls do not re-probe");
    assert_eq!(record.skipped_runs(), 1);
    assert_eq!(record.error, "ENOSPC: No space left on device");

    assert!(!dispatch_blocked_at(&due, &cron, PROBE_INTERVAL_SECONDS));
    let record = degraded_record(&cron).unwrap();
    assert_eq!(record.last_probe, Some(PROBE_INTERVAL_SECONDS));
    assert_eq!(record.skipped_runs(), 1, "a passing probe unblocks dispatch");
}

#[test]
fn idle_recheck_probes_then_needs_a_real_save_to_recover() {
    let dir = tempdir().unwrap();
    let cron = dir.path().join("cron");
    fs::create_dir_all(&cron).unwrap();
    fs::write(cron.join("jobs.json"), b"{}").unwrap();
    let enospc = StoreWriteError::new(28, "No space left on device");
    note_unwritable_at(&enospc, "x", "advance", &[], &cron, 0.0, 0.0);

    let calls = Cell::new(0);
    let save = || {
        let count = calls.get() + 1;
        calls.set(count);
        if count == 1 {
            Err(StoreWriteError::new(122, "Disk quota exceeded"))
        } else {
            note_writable_at(&cron, 120.0);
            Ok(())
        }
    };
    recheck_idle_at(&cron, 30.0, &save);
    assert_eq!(calls.get(), 0, "idle probes are throttled to once a minute");
    recheck_idle_at(&cron, 60.0, &save);
    assert_eq!(calls.get(), 1);
    let record = degraded_record(&cron).unwrap();
    assert_eq!(record.error, "EDQUOT: Disk quota exceeded");
    assert_eq!(record.last_probe, Some(60.0));

    recheck_idle_at(&cron, 90.0, &save);
    assert_eq!(calls.get(), 1);
    recheck_idle_at(&cron, 120.0, &save);
    assert_eq!(calls.get(), 2);
    assert!(degraded_record(&cron).is_none());
}

#[test]
fn probe_stages_a_real_payload_and_leaves_no_temp_file() {
    let dir = tempdir().unwrap();
    let cron = dir.path().join("cron");
    assert!(probe_store(&cron).is_none(), "missing store is writable");
    fs::create_dir_all(&cron).unwrap();
    fs::write(cron.join("jobs.json"), b"{\"jobs\":[]}").unwrap();

    assert!(probe_store(&cron).is_none());
    assert!(probe_report(&cron).is_none());
    let leftovers: Vec<_> = fs::read_dir(&cron)
        .unwrap()
        .filter_map(|entry| entry.ok())
        .filter(|entry| entry.file_name().to_string_lossy().starts_with(".probe_"))
        .collect();
    assert!(leftovers.is_empty(), "the probe must clean up its temp file");
}

#[cfg(unix)]
#[test]
fn probe_detects_unwritable_symlink_targets_and_tick_locks() {
    use std::os::unix::fs::{symlink, PermissionsExt};

    let dir = tempdir().unwrap();
    let cron = dir.path().join("cron");
    let other = dir.path().join("other");
    fs::create_dir_all(&cron).unwrap();
    fs::create_dir_all(&other).unwrap();
    let target = other.join("jobs.json");
    fs::write(&target, b"{}").unwrap();
    symlink(&target, cron.join("jobs.json")).unwrap();

    fs::set_permissions(&target, fs::Permissions::from_mode(0o400)).unwrap();
    if is_root() {
        assert!(probe_store(&cron).is_none(), "root bypasses mode bits");
    } else {
        let err = probe_store(&cron).expect("read-only save target");
        assert_eq!(err.describe(), "EACCES: Permission denied");
        let expected_target = fs::canonicalize(&target).unwrap();
        assert_eq!(err.path.as_deref(), Some(expected_target.as_path()));
        let report = probe_report(&cron).expect("cross-process report");
        assert_eq!(report.store, cron.to_string_lossy());
        assert_eq!(report.error, "EACCES: Permission denied");
        assert_ne!(report.since, "unknown");
    }
    fs::set_permissions(&target, fs::Permissions::from_mode(0o600)).unwrap();

    fs::remove_file(cron.join("jobs.json")).unwrap();
    fs::write(cron.join("jobs.json"), b"{}").unwrap();
    let lock = cron.join(".tick.lock");
    fs::write(&lock, b"").unwrap();
    fs::set_permissions(&lock, fs::Permissions::from_mode(0o400)).unwrap();
    if !is_root() {
        let err = probe_store(&cron).expect("read-only tick lock");
        assert_eq!(err.path.as_deref(), Some(lock.as_path()));
    }
}

#[cfg(unix)]
#[test]
fn symlinked_cron_shares_one_record_and_forget_drops_it() {
    use std::os::unix::fs::symlink;

    let dir = tempdir().unwrap();
    let home = dir.path().join("home");
    let real = dir.path().join("real-cron");
    fs::create_dir_all(&home).unwrap();
    fs::create_dir_all(&real).unwrap();
    symlink(&real, home.join("cron")).unwrap();

    let key = home_store_key(&home);
    assert_eq!(key, fs::canonicalize(&real).unwrap().to_string_lossy());
    let enospc = StoreWriteError::new(28, "No space left on device");
    note_unwritable_at(&enospc, "x", "scan", &[], &home.join("cron"), 0.0, 0.0);
    assert!(degraded_record(&real).is_some(), "a resolved path sees the same outage");
    assert!(degraded_records().iter().any(|record| record.store == key));

    forget_stores(vec![key]);
    assert!(degraded_record(&real).is_none());
}

#[test]
fn constants_and_real_free_bytes() {
    assert_eq!(LOW_FREE_BYTES, 100 << 20);
    assert_eq!(PROBE_INTERVAL_SECONDS, 60.0);
    assert_eq!(errno_name(28), Some("ENOSPC"));
    assert_eq!(errno_name(9999), None);
    for errno in [1, 13, 28, 30] {
        assert!(is_unwritable_errno(errno));
        assert!(UNWRITABLE_ERRNOS.contains(&errno));
    }
    assert!(!is_unwritable_errno(2));
    #[cfg(unix)]
    {
        let dir = tempdir().unwrap();
        assert!(free_bytes(dir.path()).unwrap_or(0) > 0);
    }
}
