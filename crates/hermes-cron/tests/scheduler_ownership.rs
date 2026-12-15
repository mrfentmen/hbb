//! Ownership parity for the cron ticker and the run ledger
//! (`cron/scheduler_ownership.py` and
//! `tests/hermes_cli/test_cron_run_scheduler_ownership.py` at a6d60ed).
//! Checks deferred to CI: agent sessions do not run project code.

use std::path::PathBuf;

use chrono::{DateTime, Utc};
use hermes_cron::scheduler_ownership::{
    claim_owner_is_dead, cron_run_scheduler_owned, hermes_home_key, legacy_cron_run_job,
    live_inflight_execution, profile_label_for_home, record_serves_profile, run_is_active,
    runtime_status_is_stale, store_key, CronRunSession, Execution, GatewaySnapshot, OwnershipState,
    ProfileContext,
};
use serde_json::json;
use tempfile::tempdir;

fn epoch(stamp: &str) -> f64 {
    let parsed: DateTime<Utc> = stamp.parse().unwrap();
    parsed.timestamp() as f64
}

fn test_scope(active: PathBuf, process: PathBuf, host: &str) -> ProfileContext {
    ProfileContext {
        active_home: active,
        process_home: process,
        host: host.to_owned(),
        ..Default::default()
    }
}

fn claim(job: &str, id: &str, claimed_at: &str, pid: i64) -> Execution {
    Execution {
        id: id.to_owned(),
        job_id: job.to_owned(),
        status: "running".to_owned(),
        claimed_at: claimed_at.to_owned(),
        pid,
    }
}

fn run(id: &str, job: &str, started_at: f64) -> CronRunSession {
    CronRunSession {
        id: id.to_owned(),
        source: Some("cron".to_owned()),
        cron_job_id: Some(job.to_owned()),
        started_at: Some(started_at),
        last_active: Some(started_at),
        ..Default::default()
    }
}

#[test]
fn ticked_homes_are_republished_and_departed_stores_reported() {
    let dir = tempdir().unwrap();
    let home_a = dir.path().join("home_a");
    let home_b = dir.path().join("home_b");
    let state = OwnershipState::new();

    let first = state.register_ticked_homes(&[home_a.clone(), home_b.clone()]);
    assert!(first.home_keys.is_empty());
    assert!(first.store_keys.is_empty());
    let snapshot = state.ticked_homes();
    assert_eq!(snapshot.get(&hermes_home_key(&home_a)), Some(&home_a));
    assert_eq!(snapshot.get(&hermes_home_key(&home_b)), Some(&home_b));

    let departed = state.register_ticked_homes(std::slice::from_ref(&home_a));
    assert_eq!(departed.home_keys, vec![hermes_home_key(&home_b)]);
    assert_eq!(departed.store_keys, vec![store_key(&home_b)]);
    assert!(!state.ticked_homes().contains_key(&hermes_home_key(&home_b)));

    let empty = state.register_ticked_homes(&[]);
    assert_eq!(empty.home_keys, vec![hermes_home_key(&home_a)]);
    assert_eq!(empty.store_keys, vec![store_key(&home_a)]);
    assert!(state.ticked_homes().is_empty());
}

#[cfg(unix)]
#[test]
fn a_store_reached_by_a_remaining_home_is_not_reaped() {
    use std::os::unix::fs::symlink;

    let dir = tempdir().unwrap();
    let shared = dir.path().join("shared_cron");
    let home_a = dir.path().join("a");
    let home_b = dir.path().join("b");
    for path in [&shared, &home_a, &home_b] {
        std::fs::create_dir_all(path).unwrap();
    }
    symlink(&shared, home_a.join("cron")).unwrap();
    symlink(&shared, home_b.join("cron")).unwrap();

    let state = OwnershipState::new();
    state.register_ticked_homes(&[home_a.clone(), home_b.clone()]);
    assert_eq!(store_key(&home_a), store_key(&home_b));

    let departed = state.register_ticked_homes(&[home_a]);
    assert_eq!(departed.home_keys, vec![hermes_home_key(&home_b)]);
    assert!(
        departed.store_keys.is_empty(),
        "another ticked home still reaches the store"
    );
}

#[test]
fn tick_ownership_needs_both_the_runtime_lock_and_the_ticked_home() {
    let dir = tempdir().unwrap();
    let home = dir.path().join("default");
    let other = dir.path().join("worker");
    let state = OwnershipState::new();
    state.register_ticked_homes(std::slice::from_ref(&home));
    let active = test_scope(home.clone(), home.clone(), "testhost");
    let routed = test_scope(other.clone(), home, "testhost");

    assert!(state.serves_profile(None, &active));
    assert!(!state.serves_profile(Some(&other), &active));
    assert!(!state.serves_profile(None, &routed));
    assert!(!state.owns_cron_tick_for(None, &active, None));
    assert!(!state.owns_cron_tick_for(None, &active, Some(false)));
    assert!(!state.owns_cron_tick_for(Some(&other), &active, Some(true)));
    assert!(!state.owns_cron_tick_for(None, &routed, Some(true)));
    assert!(state.owns_cron_tick_for(None, &active, Some(true)));
}

#[test]
fn a_status_record_proves_its_own_home_or_a_published_profile_label() {
    let dir = tempdir().unwrap();
    let default = dir.path().join("homes");
    let named = default.join("profiles").join("worker_alpha");
    let outsider = default.join("profiles").join("other");
    let scope = ProfileContext {
        active_home: named.clone(),
        process_home: default.clone(),
        default_homes: vec![default.clone()],
        host: "testhost".to_owned(),
    };

    assert_eq!(
        profile_label_for_home(&named, &scope.default_homes),
        Some("worker_alpha".to_owned())
    );
    assert_eq!(
        profile_label_for_home(&default, &scope.default_homes),
        Some("default".to_owned())
    );
    assert_eq!(
        profile_label_for_home(&default.join("Bad"), &scope.default_homes),
        None
    );

    let own = json!({"hermes_home": named.to_string_lossy(), "served_profiles": []});
    assert!(record_serves_profile(&own, None, &scope));

    // A single-profile gateway publishes an empty served set; the record's own
    // home still proves the holder's profile.
    let launch = json!({});
    let launch_scope = test_scope(default.clone(), default.clone(), "testhost");
    assert!(record_serves_profile(&launch, None, &launch_scope));

    let published = json!({"hermes_home": outsider.to_string_lossy(),
                           "served_profiles": ["worker_alpha"]});
    assert!(record_serves_profile(&published, None, &scope));
    let not_published = json!({"hermes_home": outsider.to_string_lossy(),
                               "served_profiles": ["other"]});
    assert!(!record_serves_profile(&not_published, None, &scope));
    assert!(!record_serves_profile(
        &json!({"hermes_home": "   "}),
        None,
        &scope
    ));
    assert!(!record_serves_profile(
        &json!({"served_profiles": "worker_alpha"}),
        None,
        &scope
    ));
    assert!(!record_serves_profile(&json!([]), None, &scope));
}

#[test]
fn another_gateway_must_be_live_and_cover_the_home() {
    let dir = tempdir().unwrap();
    let home = dir
        .path()
        .join("homes")
        .join("profiles")
        .join("worker_alpha");
    let scope = test_scope(home, dir.path().join("homes"), "testhost");
    let state = OwnershipState::new();
    let now: DateTime<Utc> = "2026-09-29T12:30:00Z".parse().unwrap();
    let record = json!({
        "pid": 4242,
        "hermes_home": scope.process_home.to_string_lossy(),
        "served_profiles": ["worker_alpha"],
        "updated_at": "2026-09-29T12:29:30Z",
    });
    let snapshot = GatewaySnapshot {
        owns_runtime_lock: Some(false),
        lock_active: Some(true),
        holder_pid: Some(4242),
        record: Some(record.clone()),
        now,
    };

    assert_eq!(
        state.live_gateway_ticking(None, &scope, &snapshot),
        Some(record.clone())
    );

    let mut changed = snapshot.clone();
    changed.owns_runtime_lock = Some(true);
    assert_eq!(state.live_gateway_ticking(None, &scope, &changed), None);
    let mut changed = snapshot.clone();
    changed.owns_runtime_lock = None;
    assert_eq!(state.live_gateway_ticking(None, &scope, &changed), None);
    let mut changed = snapshot.clone();
    changed.lock_active = Some(false);
    assert_eq!(state.live_gateway_ticking(None, &scope, &changed), None);
    let mut changed = snapshot.clone();
    changed.holder_pid = None;
    assert_eq!(state.live_gateway_ticking(None, &scope, &changed), None);
    let mut changed = snapshot.clone();
    changed.holder_pid = Some(9999);
    assert_eq!(state.live_gateway_ticking(None, &scope, &changed), None);

    let mut stale = record.clone();
    stale["updated_at"] = json!("2026-09-29T12:00:00Z");
    let mut changed = snapshot.clone();
    changed.record = Some(stale);
    assert_eq!(state.live_gateway_ticking(None, &scope, &changed), None);

    let mut unserved = record.clone();
    unserved["served_profiles"] = json!(["other"]);
    let mut changed = snapshot;
    changed.record = Some(unserved);
    assert_eq!(state.live_gateway_ticking(None, &scope, &changed), None);

    assert!(runtime_status_is_stale(&json!({}), now));
    assert!(!runtime_status_is_stale(
        &json!({"updated_at": "2026-09-29T12:29:30Z"}),
        now
    ));
}

#[test]
fn a_claim_dies_only_when_a_local_owner_pid_is_proven_dead() {
    let host = test_scope(
        PathBuf::from("/tmp/active"),
        PathBuf::from("/tmp/active"),
        "testhost",
    );
    let dead = |_pid: i64| Some(false);
    let alive = |_pid: i64| Some(true);
    let unknown = |_pid: i64| None;

    assert!(claim_owner_is_dead(
        &json!({"by": "testhost:4242"}),
        &host,
        dead
    ));
    assert!(!claim_owner_is_dead(
        &json!({"by": "testhost:4242"}),
        &host,
        alive
    ));
    assert!(!claim_owner_is_dead(
        &json!({"by": "testhost:4242"}),
        &host,
        unknown
    ));
    assert!(!claim_owner_is_dead(
        &json!({"by": "otherhost:4242"}),
        &host,
        dead
    ));
    assert!(!claim_owner_is_dead(
        &json!({"by": "testhost:abc"}),
        &host,
        dead
    ));
    assert!(!claim_owner_is_dead(&json!({}), &host, dead));
    let adopted = json!({"by": "testhost:1", "adopted_by": "testhost:4242:token"});
    assert!(claim_owner_is_dead(&adopted, &host, |pid| Some(
        pid != 4242
    )));
    let empty_adopted = json!({"by": "testhost:4242", "adopted_by": ""});
    assert!(claim_owner_is_dead(&empty_adopted, &host, dead));
}

#[test]
fn a_live_run_past_the_activity_window_is_still_owned() {
    let claimed = "2026-09-29T12:00:00Z";
    let inflight = claim("longtool", "exec-1", claimed, 4242);
    let live = run(
        "cron_longtool_20260929_120000",
        "longtool",
        epoch(claimed) + 1.0,
    );
    let zombie = run(
        "cron_longtool_20260929_110000",
        "longtool",
        epoch(claimed) - 3600.0,
    );
    let now = epoch(claimed) + 1800.0;

    assert!(!run_is_active(&live, now));
    assert_eq!(cron_run_scheduler_owned(&live, Some(&inflight)), Some(true));
    assert_eq!(
        cron_run_scheduler_owned(&zombie, Some(&inflight)),
        Some(false)
    );
}

#[test]
fn a_dead_owner_or_a_closed_attempt_is_not_owned() {
    let claimed = "2026-09-29T12:00:00Z";
    let started = epoch(claimed) + 1.0;
    let row = run("cron_crashed_20260929_120000", "crashed", started);
    let ledger = [claim("crashed", "exec-2", claimed, 9999)];
    let dead_owner = live_inflight_execution(&ledger, "crashed", |pid| Some(pid != 9999));
    assert!(dead_owner.is_none());
    assert_eq!(cron_run_scheduler_owned(&row, dead_owner), Some(false));

    let live = live_inflight_execution(&ledger, "crashed", |_pid| Some(true));
    assert!(live.is_some());
    let mut closed = row;
    closed.ended_at = Some(started + 60.0);
    assert_eq!(cron_run_scheduler_owned(&closed, live), Some(false));

    let no_attempt = live_inflight_execution(&ledger, "crashed", |_pid| Some(false));
    assert_eq!(cron_run_scheduler_owned(&closed, no_attempt), Some(false));
}

#[test]
fn ownership_reads_the_owner_profiles_ledger_and_only_cron_rows() {
    let claimed = "2026-09-29T12:00:00Z";
    let row = run(
        "cron_shared-name_20260929_120000",
        "shared-name",
        epoch(claimed) + 1.0,
    );
    let worker_claim = claim("shared-name", "exec-3", claimed, 4242);
    let worker_read = Some(&worker_claim);
    let default_read: Option<&Execution> = None;

    assert_eq!(cron_run_scheduler_owned(&row, worker_read), Some(true));
    assert_eq!(cron_run_scheduler_owned(&row, default_read), Some(false));
    assert_eq!(cron_run_scheduler_owned(&row, worker_read), Some(true));

    let mut desktop = row.clone();
    desktop.source = Some("desktop".to_owned());
    assert_eq!(cron_run_scheduler_owned(&desktop, worker_read), None);

    let mut finished = row.clone();
    finished.ended_at = Some(epoch(claimed) + 61.0);
    assert_eq!(
        cron_run_scheduler_owned(&finished, worker_read),
        Some(false)
    );

    let mut exact = row.clone();
    exact.cron_execution_id = Some("other-execution".to_owned());
    assert_eq!(cron_run_scheduler_owned(&exact, worker_read), Some(false));
    exact.cron_execution_id = Some(worker_claim.id.clone());
    assert_eq!(cron_run_scheduler_owned(&exact, worker_read), Some(true));

    let mut early = row.clone();
    early.started_at = Some(epoch(claimed) - 5.0);
    assert_eq!(cron_run_scheduler_owned(&early, worker_read), Some(true));
    early.started_at = Some(epoch(claimed) - 5.5);
    assert_eq!(cron_run_scheduler_owned(&early, worker_read), Some(false));
    assert_eq!(legacy_cron_run_job(&row.id), Some("shared-name".to_owned()));
}
