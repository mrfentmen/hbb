//! Parity tests for `browser/launcher_holders.py` @ a6d60ed.
//!
//! Upstream oracles: `tests/browser/test_browser_launcher_holders_lock.py`
//! (Windows contention mapping + bounded lock), plus the holder rules from
//! `tests/browser/test_browser_launcher_identity.py` and
//! `tests/browser/test_browser_launcher_pidns.py` (namespace isolation, lease
//! filtering, handover). The live-browser legs (fake Chromium, subprocess
//! attachers, cross-namespace processes) need a running launcher and are not
//! reproduced; the holder decisions they pin are covered here against temp
//! dirs with a scripted PidProbe.

use hermes_tools::browser_launcher_holders::{
    HolderScope, LeaseBrowser, NT_LOCK_TIMEOUT_S, NtLockDecision, PidProbe, RealPidProbe,
    drop_dead_leases, drop_lease_as, hand_over, held_here_with, holder_gone_with,
    is_nt_lock_contended, lease_path_for, load_json_dict, ns_tag_for, nt_lock_failure,
    other_live_holders, process_alive, records_lock, same_namespace_with, successor_with,
    write_lease_as,
};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;

const NS_HERE: &str = "100:boot-here";
const NS_FOREIGN: &str = "999:boot-there";

// Oracle: test_browser_launcher_holders_lock contention mapping.
#[test]
fn contention_is_retried_until_the_deadline_then_fails_naming_the_dir() {
    let dir = tempfile::tempdir().unwrap();
    let mut codes = vec![libc::EACCES as i32, libc::EDEADLK as i32];
    codes.sort_unstable();
    codes.dedup();
    assert!(!codes.is_empty());
    for code in codes {
        assert!(is_nt_lock_contended(code), "code {code} must count as contention");
        assert_eq!(
            nt_lock_failure(code, dir.path(), false),
            NtLockDecision::Retry
        );
        match nt_lock_failure(code, dir.path(), true) {
            NtLockDecision::Timeout(msg) => {
                assert!(msg.contains(&dir.path().display().to_string()), "{msg}");
                assert!(msg.contains(&format!("{NT_LOCK_TIMEOUT_S:.0}")), "{msg}");
            }
            other => panic!("expected Timeout, got {other:?}"),
        }
    }
}

// Oracle: test_any_other_lock_error_is_raised_at_once.
#[test]
fn any_other_lock_error_is_raised_at_once() {
    let dir = tempfile::tempdir().unwrap();
    for code in [libc::EBADF as i32, libc::EINVAL as i32, libc::EIO as i32] {
        assert!(!is_nt_lock_contended(code), "code {code} must not count as contention");
        assert_eq!(
            nt_lock_failure(code, dir.path(), false),
            NtLockDecision::Raise(code)
        );
        assert_eq!(
            nt_lock_failure(code, dir.path(), true),
            NtLockDecision::Raise(code)
        );
    }
}

// The records lock is exclusive across opens: a non-blocking attempt while
// the blocking guard is held finds it held (upstream: never nest two locks;
// the second would wait forever).
#[test]
fn records_lock_is_exclusive_and_creates_the_lock_file() {
    let dir = tempfile::tempdir().unwrap();
    let records = dir.path().join("records");
    let guard = records_lock(&records, true).unwrap().expect("blocking lock held");
    assert!(records.join(".holders.lock").exists());
    assert!(
        records_lock(&records, false).unwrap().is_none(),
        "second lock while held must report not-held"
    );
    drop(guard);
    assert!(
        records_lock(&records, false).unwrap().is_some(),
        "lock released on guard drop"
    );
    #[cfg(unix)]
    {
        let mode = std::fs::metadata(records.join(".holders.lock"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600);
    }
}

// Oracle: ns_tag shape (pidns tests use `-n<12 hex>` suffixes).
#[test]
fn ns_tag_shape() {
    assert_eq!(ns_tag_for(None), "");
    let tag = ns_tag_for(Some(NS_HERE));
    assert!(tag.starts_with("-n"), "{tag}");
    assert_eq!(tag.len(), "-n".len() + 12, "{tag}");
    assert!(tag[2..].chars().all(|c| c.is_ascii_hexdigit()), "{tag}");
    // Stable per identity, distinct per namespace.
    assert_eq!(tag, ns_tag_for(Some(NS_HERE)));
    assert_ne!(tag, ns_tag_for(Some(NS_FOREIGN)));
    assert_ne!(ns_tag_for(Some(NS_FOREIGN)), "");
}

// Oracle: same-namespace rule (records from another namespace or boot, or
// lacking identity, are never judged dead from here).
#[test]
fn same_namespace_matches_only_the_same_boot() {
    let here = json!({"ns": NS_HERE});
    let foreign = json!({"ns": NS_FOREIGN});
    let missing = json!({"pid": 1});
    assert!(same_namespace_with(&here, Some(NS_HERE)));
    assert!(!same_namespace_with(&foreign, Some(NS_HERE)));
    assert!(!same_namespace_with(&missing, Some(NS_HERE)));
    assert!(!same_namespace_with(&here, None));
    assert!(same_namespace_with(&missing, None));
}

// Oracle: held_here needs both pid and namespace.
#[test]
fn held_here_needs_pid_and_namespace() {
    let me = std::process::id() as i64;
    let mine = json!({"holder_pid": me, "ns": NS_HERE});
    assert!(held_here_with(&mine, "holder_pid", me, Some(NS_HERE)));
    assert!(!held_here_with(&mine, "holder_pid", me + 1, Some(NS_HERE)));
    assert!(!held_here_with(&mine, "holder_pid", me, Some(NS_FOREIGN)));
    assert!(!held_here_with(&json!({"holder_pid": me}), "holder_pid", me, Some(NS_HERE)));
}

#[derive(Default)]
struct ScriptedProbe {
    alive: RefCell<HashMap<i64, bool>>,
    starts: RefCell<HashMap<i64, i64>>,
}

impl ScriptedProbe {
    fn with_process(self, pid: i64, start: i64) -> Self {
        self.alive.borrow_mut().insert(pid, true);
        self.starts.borrow_mut().insert(pid, start);
        self
    }

    fn with_dead(self, pid: i64) -> Self {
        self.alive.borrow_mut().insert(pid, false);
        self
    }
}

impl PidProbe for ScriptedProbe {
    fn pid_alive(&self, pid: i64) -> bool {
        self.alive.borrow().get(&pid).copied().unwrap_or(false)
    }

    fn start_time(&self, pid: i64) -> Option<i64> {
        self.starts.borrow().get(&pid).copied()
    }
}

fn scope<'a>(probe: &'a dyn PidProbe, pid: i64, ns: &str) -> HolderScope<'a> {
    HolderScope {
        probe,
        current_pid: pid,
        ns: Some(ns.to_string()),
    }
}

// Oracle: process_alive (recycled pid has another start time).
#[test]
fn process_alive_needs_liveness_and_start_time() {
    let probe = ScriptedProbe::default().with_process(100, 7).with_dead(200);
    assert!(!process_alive(&json!(1.5), &json!(None), &probe));
    assert!(!process_alive(&json!("100"), &json!(None), &probe));
    assert!(!process_alive(&json!(200), &json!(None), &probe));
    assert!(!process_alive(&json!(999), &json!(None), &probe));
    // A None start time needs liveness only.
    assert!(process_alive(&json!(100), &json!(None), &probe));
    // A recorded start time must match the live one.
    assert!(process_alive(&json!(100), &json!(7), &probe));
    assert!(!process_alive(&json!(100), &json!(8), &probe));
}

// Oracle: _load keeps dicts, deletes anything else.
#[test]
fn load_keeps_dicts_and_deletes_the_rest() {
    let dir = tempfile::tempdir().unwrap();
    let good = dir.path().join("a.json");
    std::fs::write(&good, "{\"holder_pid\": 1}").unwrap();
    assert_eq!(load_json_dict(&good), Some(json!({"holder_pid": 1})));

    let list = dir.path().join("b.json");
    std::fs::write(&list, "[1, 2]").unwrap();
    assert_eq!(load_json_dict(&list), None);
    assert!(!list.exists(), "non-dict payload removed");

    let corrupt = dir.path().join("c.json");
    std::fs::write(&corrupt, "{nope").unwrap();
    assert_eq!(load_json_dict(&corrupt), None);
    assert!(!corrupt.exists(), "corrupt payload removed");

    assert_eq!(load_json_dict(&dir.path().join("missing.json")), None);
}

// Oracle: BOM-prefixed records still parse (upstream reads utf-8-sig).
#[test]
fn load_accepts_a_bom_prefix() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("bom.json");
    let mut raw = vec![0xEF, 0xBB, 0xBF];
    raw.extend_from_slice(br#"{"ns": "x"}"#);
    std::fs::write(&path, raw).unwrap();
    assert_eq!(load_json_dict(&path), Some(json!({"ns": "x"})));
}

fn lease_browser(pid: i64, start: Option<i64>) -> LeaseBrowser {
    LeaseBrowser {
        pid,
        start_time: start,
        user_data_dir: "/profile".to_string(),
    }
}

fn write_lease_file(
    record: &Path,
    holder: i64,
    holder_start: Option<i64>,
    data: &Value,
    ns: &str,
) {
    let tag = ns_tag_for(Some(ns));
    let path = lease_path_for(record, holder, &tag);
    let mut merged = data.as_object().cloned().unwrap_or_default();
    merged.insert("holder_pid".to_string(), json!(holder));
    merged.insert(
        "holder_start_time".to_string(),
        holder_start.map(json::from).unwrap_or(Value::Null),
    );
    merged.insert("ns".to_string(), json!(ns));
    std::fs::write(&path, serde_json::to_string(&Value::Object(merged)).unwrap()).unwrap();
}

// Oracle: write_lease names the lease `<stem>@<pid><tag>.lease` with the
// holder identity; drop_lease removes exactly it.
#[test]
fn write_and_drop_lease_roundtrip() {
    let dir = tempfile::tempdir().unwrap();
    let record = dir.path().join("abcdef-100.json");
    std::fs::write(&record, "{}").unwrap();
    write_lease_as(&record, &lease_browser(100, Some(7)), 4242, Some(11), Some(NS_HERE)).unwrap();
    let expected = lease_path_for(&record, 4242, &ns_tag_for(Some(NS_HERE)));
    assert!(expected.exists(), "lease at {expected:?}");
    let lease = load_json_dict(&expected).unwrap();
    assert_eq!(lease["holder_pid"], json!(4242));
    assert_eq!(lease["holder_start_time"], json!(11));
    assert_eq!(lease["pid"], json!(100));
    assert_eq!(lease["start_time"], json!(7));
    assert_eq!(lease["user_data_dir"], json!("/profile"));
    assert_eq!(lease["ns"], json!(NS_HERE));
    drop_lease_as(&record, 4242, Some(NS_HERE));
    assert!(!expected.exists());
}

// Oracle: other_live_holders skips self, drops dead and earlier-launch
// leases, keeps live and foreign ones (identity tests).
#[test]
fn other_live_holders_filters_and_reaps() {
    let dir = tempfile::tempdir().unwrap();
    let record = dir.path().join("abcdef-100.json");
    std::fs::write(&record, "{}").unwrap();
    let me = 4242;
    // Live self lease: skipped, kept on disk.
    write_lease_file(&record, me, Some(11), &json!({"pid": 100, "start_time": 7}), NS_HERE);
    // Live other holder, same launch: kept.
    write_lease_file(&record, 5000, Some(12), &json!({"pid": 100, "start_time": 7}), NS_HERE);
    // Dead holder, same launch: removed.
    write_lease_file(&record, 6000, Some(13), &json!({"pid": 100, "start_time": 7}), NS_HERE);
    // Live pid, earlier launch on the same pid number: removed.
    write_lease_file(&record, 7000, Some(14), &json!({"pid": 100, "start_time": 6}), NS_HERE);
    // Foreign namespace, same launch: kept (its holder cannot be checked here).
    write_lease_file(&record, 8000, None, &json!({"pid": 100, "start_time": 7}), NS_FOREIGN);

    let probe = ScriptedProbe::default()
        .with_process(me, 11)
        .with_process(5000, 12)
        .with_dead(6000)
        .with_process(7000, 14)
        .with_dead(8000);
    let holders = other_live_holders(&record, &json!(7), &scope(&probe, me, NS_HERE));
    let pids: Vec<i64> = holders
        .iter()
        .map(|h| h["holder_pid"].as_i64().unwrap())
        .collect();
    assert_eq!(pids, vec![5000, 8000], "live other + foreign only, sorted");

    let remaining: Vec<String> = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| n.ends_with(".lease"))
        .collect();
    assert_eq!(remaining.len(), 3, "self + live + foreign left: {remaining:?}");
}

// Oracle: a foreign lease on an earlier launch still pins nothing when the
// browser start differs and the lease knows its own start (pidns: a lease on
// an earlier launch does not keep the current browser up).
#[test]
fn foreign_earlier_launch_lease_is_reaped() {
    let dir = tempfile::tempdir().unwrap();
    let record = dir.path().join("abcdef-100.json");
    std::fs::write(&record, "{}").unwrap();
    write_lease_file(&record, 8000, None, &json!({"pid": 100, "start_time": 6}), NS_FOREIGN);
    let probe = ScriptedProbe::default().with_dead(8000);
    let holders = other_live_holders(&record, &json!(7), &scope(&probe, 4242, NS_HERE));
    assert!(holders.is_empty());
    assert!(
        std::fs::read_dir(dir.path())
            .unwrap()
            .all(|e| !e.unwrap().file_name().to_string_lossy().ends_with(".lease")),
        "stale foreign earlier-launch lease removed"
    );
}

// Oracle: drop_dead_leases removes only proven-gone holders.
#[test]
fn drop_dead_leases_keeps_live_and_foreign() {
    let dir = tempfile::tempdir().unwrap();
    let probe = ScriptedProbe::default()
        .with_process(5000, 12)
        .with_dead(6000)
        .with_dead(8000);
    let live = dir.path().join("a-1@n111111111111.lease");
    let dead = dir.path().join("a-1@n222222222222.lease");
    let foreign = dir.path().join("a-1@n333333333333.lease");
    std::fs::write(
        &live,
        json!({"holder_pid": 5000, "holder_start_time": 12, "ns": NS_HERE}).to_string(),
    )
    .unwrap();
    std::fs::write(
        &dead,
        json!({"holder_pid": 6000, "holder_start_time": 13, "ns": NS_HERE}).to_string(),
    )
    .unwrap();
    std::fs::write(
        &foreign,
        json!({"holder_pid": 8000, "holder_start_time": null, "ns": NS_FOREIGN}).to_string(),
    )
    .unwrap();
    drop_dead_leases(dir.path(), &scope(&probe, 4242, NS_HERE));
    assert!(live.exists());
    assert!(!dead.exists());
    assert!(foreign.exists(), "foreign leases are never judged dead");
}

// Oracle: successor hands to a holder in this namespace only.
#[test]
fn successor_prefers_this_namespace() {
    let foreign = json!({"holder_pid": 1, "ns": NS_FOREIGN});
    let here = json!({"holder_pid": 2, "ns": NS_HERE});
    assert_eq!(successor_with(&[foreign.clone(), here.clone()], Some(NS_HERE)), Some(here));
    assert_eq!(successor_with(&[foreign.clone()], Some(NS_HERE)), None);
    assert_eq!(successor_with(&[], Some(NS_HERE)), None);
}

// Oracle: hand_over stamps owner_pid/owner_start_time and keeps the record.
#[test]
fn hand_over_reassigns_the_owner() {
    let dir = tempfile::tempdir().unwrap();
    let record = dir.path().join("abcdef-100.json");
    std::fs::write(&record, json!({"pid": 100, "user_data_dir": "/profile"}).to_string()).unwrap();
    hand_over(
        &record,
        &load_json_dict(&record).unwrap(),
        &json!({"holder_pid": 5000, "holder_start_time": 12}),
    )
    .unwrap();
    let data = load_json_dict(&record).unwrap();
    assert_eq!(data["owner_pid"], json!(5000));
    assert_eq!(data["owner_start_time"], json!(12));
    assert_eq!(data["pid"], json!(100));
    assert_eq!(data["user_data_dir"], json!("/profile"));
}

// holder_gone: foreign or missing-ns leases are never proven gone; a live
// same-namespace holder is not gone.
#[test]
fn holder_gone_only_for_proven_same_namespace_dead() {
    let probe = ScriptedProbe::default().with_process(5000, 12).with_dead(6000);
    assert!(!holder_gone_with(
        &json!({"holder_pid": 6000, "holder_start_time": 13, "ns": NS_FOREIGN}),
        Some(NS_HERE),
        &probe
    ));
    assert!(!holder_gone_with(
        &json!({"holder_pid": 6000, "holder_start_time": 13}),
        Some(NS_HERE),
        &probe
    ));
    assert!(!holder_gone_with(
        &json!({"holder_pid": 5000, "holder_start_time": 12, "ns": NS_HERE}),
        Some(NS_HERE),
        &probe
    ));
    assert!(holder_gone_with(
        &json!({"holder_pid": 6000, "holder_start_time": 13, "ns": NS_HERE}),
        Some(NS_HERE),
        &probe
    ));
}

// The real probe answers for the current process without crashing.
#[test]
fn real_probe_sees_this_process_alive() {
    let probe = RealPidProbe;
    let me = std::process::id() as i64;
    assert!(probe.pid_alive(me));
    assert!(!probe.pid_alive(-3));
    let _ = probe.start_time(me);
}

// lease_path shape: `<stem>@<pid><tag>.lease` next to the record.
#[test]
fn lease_path_shape() {
    let record = PathBuf::from("/state/abcdef1234567890-100.json");
    let path = lease_path_for(&record, 4242, "-n0123456789ab");
    assert_eq!(path, PathBuf::from("/state/abcdef1234567890-100@4242-n0123456789ab.lease"));
}
