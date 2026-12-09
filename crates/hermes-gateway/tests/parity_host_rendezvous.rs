//! Parity tests for `gateway/host_rendezvous.py` @ a6d60ed and upstream
//! `tests/gateway/test_host_rendezvous{, _windows}.py`.
//!
//! Upstream's `monkeypatch` of the process/boot probes is represented by a
//! `ProcessProbe` test double; every filesystem, flock and HTTP path runs the
//! real code. Windows DACL assertions are not portable and are not repeated.

use std::env;
use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::Duration;

use hermes_gateway::host_rendezvous as hr;
use serde_json::json;

static ENV_LOCK: Mutex<()> = Mutex::new(());

fn env_lock() -> MutexGuard<'static, ()> {
    ENV_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Serialize env mutation, point the lock root at a temp dir, and restore it.
fn with_dir<F: FnOnce(&Path, &Path)>(f: F) {
    let _guard = env_lock();
    let root = tempfile::TempDir::new().unwrap();
    let dir = root.path().join("locks");
    let previous = env::var_os("HERMES_GATEWAY_LOCK_DIR");
    // SAFETY: ENV_LOCK is held for every env mutation in this binary.
    unsafe { env::set_var("HERMES_GATEWAY_LOCK_DIR", &dir) };
    f(root.path(), &dir);
    for role in [hr::ROLE_GATEWAY, hr::ROLE_SERVE, hr::ROLE_DESKTOP_SERVE] {
        let _ = hr::release_host_lock(role);
    }
    match previous {
        Some(value) => unsafe { env::set_var("HERMES_GATEWAY_LOCK_DIR", value) },
        None => unsafe { env::remove_var("HERMES_GATEWAY_LOCK_DIR") },
    }
}

#[derive(Clone)]
struct FakeProbe {
    create: Option<f64>,
    alive: Option<bool>,
    start: Option<i64>,
    boot: Option<f64>,
    epoch: String,
}

impl FakeProbe {
    fn live() -> Self {
        Self {
            create: Some(1000.0),
            alive: Some(true),
            start: Some(5000),
            boot: Some(1000.0),
            epoch: "boot-a:1".to_owned(),
        }
    }
}

impl hr::ProcessProbe for FakeProbe {
    fn create_time(&self, _pid: Option<u32>) -> Option<f64> {
        self.create
    }

    fn alive_matches(&self, _pid: u32, _create_time: Option<f64>) -> Option<bool> {
        self.alive
    }

    fn start_time(&self, _pid: u32) -> Option<i64> {
        self.start
    }

    fn boot_time(&self) -> Option<f64> {
        self.boot
    }

    fn boot_epoch(&self) -> String {
        self.epoch.clone()
    }
}

fn gateway_record() -> hr::HostRecord {
    hr::HostRecord {
        role: hr::ROLE_GATEWAY.to_owned(),
        pid: 4242,
        create_time: Some(1000.0),
        host: String::new(),
        port: None,
        protocol_version: hr::HOST_PROTOCOL_VERSION,
        token_fingerprint: String::new(),
        profiles: vec!["default".to_owned()],
        updated_at: "2026-01-01T00:00:00+00:00".to_owned(),
        home: "/homes/default".to_owned(),
        start_time: Some(5000),
        boot_epoch: "boot-a:1".to_owned(),
    }
}

fn write_record(dir: &Path, record: &hr::HostRecord) {
    fs::write(
        dir.join(format!("host-{}.json", record.role)),
        serde_json::to_string(&record.to_json()).unwrap(),
    )
    .unwrap();
}

#[cfg(unix)]
fn mode(path: &Path) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    fs::metadata(path).unwrap().permissions().mode() & 0o777
}

#[test]
fn record_json_round_trip_and_field_coercion() {
    let record = gateway_record();
    let wire = record.to_json();
    for key in [
        "role",
        "home",
        "pid",
        "createTime",
        "startTime",
        "bootEpoch",
        "host",
        "port",
        "protocolVersion",
        "tokenFingerprint",
        "profiles",
        "updatedAt",
    ] {
        assert!(wire.get(key).is_some(), "missing wire field {key}");
    }
    assert_eq!(hr::HostRecord::from_json(&wire), Some(record));

    assert!(hr::HostRecord::from_json(&json!([])).is_none());
    assert!(hr::HostRecord::from_json(&json!({"role": "serve", "pid": 0})).is_none());
    assert!(hr::HostRecord::from_json(&json!({"role": "bogus", "pid": 1})).is_none());
    assert!(hr::HostRecord::from_json(&json!({"role": "serve", "pid": -1})).is_none());

    let coerced = hr::HostRecord::from_json(&json!({
        "role": "serve",
        "pid": 9,
        "port": 70000,
        "startTime": true,
        "profiles": ["default", 7, null],
        "protocolVersion": "1",
        "home": null,
    }))
    .unwrap();
    assert_eq!(coerced.port, None);
    assert_eq!(coerced.start_time, None);
    assert_eq!(coerced.profiles, ["default"]);
    assert_eq!(coerced.protocol_version, 0);
    assert_eq!(coerced.home, "");
    assert_eq!(coerced.create_time, None);
}

#[test]
fn token_fingerprint_is_a_short_one_way_handle() {
    assert_eq!(hr::token_fingerprint(""), "");
    let fingerprint = hr::token_fingerprint("live-session-token");
    assert_eq!(fingerprint.len(), 16);
    assert!(fingerprint.chars().all(|c| c.is_ascii_hexdigit()));
    assert_ne!(fingerprint, hr::token_fingerprint("other-token"));
}

#[test]
fn unknown_role_is_refused_everywhere() {
    assert!(hr::record_path("bogus").is_err());
    assert!(hr::lock_path("bogus").is_err());
    assert!(hr::token_path("bogus").is_err());
    assert!(hr::claim_host_lock("bogus").is_err());
    assert!(hr::read_record("bogus", false).is_err());
}

#[test]
fn stale_record_is_never_attachable_but_is_kept_for_cleanups() {
    with_dir(|root, dir| {
        let mut record = gateway_record();
        record.pid = u32::MAX - 1;
        record.create_time = Some(1.0);
        write_record(dir, &record);

        assert!(hr::record_is_stale(Some(&record)));
        assert_eq!(hr::read_record(hr::ROLE_GATEWAY, false).unwrap(), None);
        assert_eq!(hr::read_record(hr::ROLE_GATEWAY, true).unwrap(), Some(record));

        let mut wrong_version = gateway_record();
        wrong_version.protocol_version += 1;
        assert!(hr::record_is_stale(Some(&wrong_version)));
        assert!(hr::record_is_stale(None));

        // BOM-prefixed JSON is accepted, like `read_text(encoding="utf-8-sig")`.
        let path = root.join("locks/host-gateway.json");
        let raw = fs::read(&path).unwrap();
        let mut with_bom = vec![0xef, 0xbb, 0xbf];
        with_bom.extend(raw);
        fs::write(&path, with_bom).unwrap();
        assert!(hr::read_record(hr::ROLE_GATEWAY, true).unwrap().is_some());
    });
}

#[test]
fn create_time_drift_keeps_a_live_owner_but_start_drift_rejects_reuse() {
    let probe = FakeProbe::live();
    let mut drifted = gateway_record();
    drifted.create_time = Some(995.0);
    assert!(!hr::record_is_stale_with(Some(&drifted), &probe, Some(false)));
    assert!(hr::liveness_is_proven_with(&drifted, &probe, Some(false)));

    let mut reused = gateway_record();
    reused.start_time = Some(5000 + hr::START_TIME_DRIFT_TOLERANCE + 1);
    assert!(hr::record_is_stale_with(Some(&reused), &probe, Some(false)));
    assert!(!hr::liveness_is_proven_with(&reused, &probe, Some(false)));

    // A start fingerprint inside the 200-tick tolerance still proves the PID.
    reused.start_time = Some(5200);
    assert!(hr::liveness_is_proven_with(&reused, &probe, Some(false)));

    // A dead or absent incarnation never vouches for the PID.
    let dead = FakeProbe {
        alive: Some(false),
        ..FakeProbe::live()
    };
    assert!(hr::record_is_stale_with(Some(&gateway_record()), &dead, Some(false)));
    let unprovable = FakeProbe {
        alive: None,
        ..FakeProbe::live()
    };
    assert!(!hr::liveness_is_proven_with(&gateway_record(), &unprovable, Some(false)));
    assert!(!hr::record_is_stale_with(Some(&gateway_record()), &unprovable, Some(false)));
}

#[test]
fn missing_incarnation_fields_never_prove_a_pid() {
    let probe = FakeProbe {
        alive: Some(true),
        ..FakeProbe::live()
    };
    let mut record = gateway_record();
    record.create_time = None;
    record.start_time = None;
    assert!(!hr::liveness_is_proven_with(&record, &probe, Some(false)));
    assert!(hr::record_is_stale_with(Some(&record), &probe, Some(false)));
}

#[test]
fn boot_epoch_is_exact_and_unreadable_current_epoch_is_unprovable() {
    let probe = FakeProbe::live();
    let mut foreign = gateway_record();
    foreign.boot_epoch.push("-other-boot");
    assert!(!hr::liveness_is_proven_with(&foreign, &probe, Some(false)));
    assert!(hr::record_is_stale_with(Some(&foreign), &probe, Some(false)));

    let unreadable = FakeProbe {
        epoch: String::new(),
        ..FakeProbe::live()
    };
    assert!(!hr::liveness_is_proven_with(&gateway_record(), &unreadable, Some(false)));
    assert!(!hr::record_is_stale_with(Some(&gateway_record()), &unreadable, Some(false)));

    // An empty recorded epoch is a legacy record, not a stale one.
    let mut legacy = gateway_record();
    legacy.boot_epoch.clear();
    assert!(hr::liveness_is_proven_with(&legacy, &probe, Some(false)));
}

#[test]
fn legacy_boot_race_needs_a_held_host_lock() {
    let probe = FakeProbe {
        epoch: String::new(),
        ..FakeProbe::live()
    };
    let mut old = gateway_record();
    old.boot_epoch.clear();
    old.create_time = Some(640.0); // boot 1000 - 120 slack - 240
    assert!(hr::liveness_is_proven_with(&old, &probe, Some(false)));
    assert!(hr::record_is_stale_with(Some(&old), &probe, Some(true)));
    assert!(!hr::liveness_is_proven_with(&old, &probe, Some(true)));
    assert!(!hr::record_is_stale_with(Some(&old), &probe, None));

    // A record dated inside this boot survives however far createTime drifted.
    old.create_time = Some(1001.0);
    assert!(!hr::record_is_stale_with(Some(&old), &probe, Some(true)));
}

#[test]
fn wildcard_binds_dial_over_loopback() {
    for host in ["", "0.0.0.0", "::", "*"] {
        let mut record = gateway_record();
        record.host = host.to_owned();
        assert_eq!(hr::dial_host(&record), "127.0.0.1");
    }
    let mut record = gateway_record();
    record.host = "127.0.0.2".to_owned();
    assert_eq!(hr::dial_host(&record), "127.0.0.2");
}

#[test]
fn probe_owner_refuses_a_closed_port_and_a_foreign_listener() {
    let closed = TcpListener::bind("127.0.0.1:0").unwrap();
    let dead_port = closed.local_addr().unwrap().port();
    drop(closed);
    let mut record = gateway_record();
    record.role = hr::ROLE_SERVE.to_owned();
    record.port = Some(dead_port);
    assert!(hr::probe_owner(&record, Duration::from_millis(300)).is_none());

    let foreign = TcpListener::bind("127.0.0.1:0").unwrap();
    record.port = Some(foreign.local_addr().unwrap().port());
    assert!(hr::probe_owner(&record, Duration::from_millis(300)).is_none());
}

#[test]
fn probe_owner_accepts_only_the_recorded_owner() {
    with_dir(|_root, _dir| {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let token = "live-session-token";
        let published = hr::publish_record(
            hr::ROLE_SERVE,
            "127.0.0.1",
            Some(port),
            &["default".to_owned()],
            Some(token),
            "/homes/default",
        )
        .unwrap()
        .unwrap();
        let mut record = published.clone();
        record.port = Some(port);

        let seen = Arc::new(Mutex::new(Vec::<String>::new()));
        let seen_by_server = Arc::clone(&seen);
        let server = thread::spawn(move || {
            for pid in [std::process::id(), std::process::id() + 1] {
                let (mut stream, _) = listener.accept().unwrap();
                stream.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
                let mut request = [0u8; 4096];
                let length = stream.read(&mut request).unwrap();
                seen_by_server
                    .lock()
                    .unwrap()
                    .push(String::from_utf8_lossy(&request[..length]).into_owned());
                let body = format!("{{\"pid\":{pid},\"role\":\"serve\",\"servesSpa\":false}}");
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                stream.write_all(response.as_bytes()).unwrap();
            }
        });

        let identity = hr::probe_owner(&record, Duration::from_secs(2)).unwrap();
        assert_eq!(identity["pid"], std::process::id());
        assert_eq!(identity["role"], hr::ROLE_SERVE);

        let mut foreign = record.clone();
        foreign.pid += 1;
        assert!(hr::probe_owner(&foreign, Duration::from_secs(2)).is_none());
        server.join().unwrap();

        let requests = seen.lock().unwrap();
        assert_eq!(requests.len(), 2);
        assert!(requests[0].starts_with("GET /api/host/identity HTTP/1.1"));
        assert!(requests[0].contains(format!("X-Hermes-Token: {token}").as_str()));
        assert!(requests[0].contains(format!("Authorization: Bearer {token}").as_str()));
    });
}

#[test]
fn publication_writes_private_record_and_token() {
    with_dir(|root, dir| {
        assert_eq!(
            hr::claim_host_lock(hr::ROLE_SERVE).unwrap().0,
            hr::HostLockOutcome::Acquired
        );
        let profiles = vec!["default".to_owned(), "ops".to_owned()];
        let token = "live-session-token";
        let record = hr::publish_record(
            hr::ROLE_SERVE,
            "127.0.0.1",
            Some(9119),
            &profiles,
            Some(token),
            "/homes/default",
        )
        .unwrap()
        .unwrap();
        assert_eq!(record.pid, std::process::id());
        assert_eq!(record.port, Some(9119));
        assert_eq!(record.profiles, profiles);
        assert_eq!(record.token_fingerprint, hr::token_fingerprint(token));
        assert_eq!(hr::read_token(hr::ROLE_SERVE).unwrap(), token);
        assert!(hr::record_token_is_consistent(&record).unwrap());
        assert_eq!(
            hr::describe(&record),
            format!(
                "PID {} (127.0.0.1:9119; profiles: default, ops)",
                std::process::id()
            )
        );

        let record_file = dir.join("host-serve.json");
        let token_file = dir.join("host-serve.token");
        assert!(record_file.exists() && token_file.exists());
        #[cfg(unix)]
        {
            assert_eq!(mode(dir), 0o700);
            assert_eq!(mode(&record_file), 0o600);
            assert_eq!(mode(&token_file), 0o600);
        }

        // A torn restart (record and token from different incarnations) cannot
        // authenticate an attach with the token now on disk.
        fs::write(&token_file, "tampered").unwrap();
        assert!(!hr::record_token_is_consistent(&record).unwrap());
        let bytes = fs::read(&token_file).unwrap();
        let mut bom = vec![0xef, 0xbb, 0xbf];
        bom.extend(b"  spaced-token  \n");
        fs::write(&token_file, bom).unwrap();
        assert_eq!(hr::read_token(hr::ROLE_SERVE).unwrap(), "spaced-token");
        assert!(hr::read_record(hr::ROLE_SERVE, false).unwrap().is_some());

        let cleanup = hr::cleanup_on_exit(hr::ROLE_SERVE).unwrap();
        drop(cleanup);
        assert!(!record_file.exists());
        assert!(!token_file.exists());
        assert!(!hr::owns_host_lock(hr::ROLE_SERVE).unwrap());
        assert!(root.join("locks").exists());
    });
}

#[test]
fn host_lock_is_idempotent_contended_and_keyed_by_path() {
    with_dir(|root, dir| {
        assert_eq!(
            hr::claim_host_lock(hr::ROLE_SERVE).unwrap().0,
            hr::HostLockOutcome::Acquired
        );
        assert!(hr::owns_host_lock(hr::ROLE_SERVE).unwrap());
        assert_eq!(hr::host_lock_is_held(hr::ROLE_SERVE).unwrap(), Some(true));
        assert_eq!(
            hr::claim_host_lock(hr::ROLE_SERVE).unwrap().0,
            hr::HostLockOutcome::Acquired
        );

        // A fresh open file description in this same process contends on flock.
        let contender = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(dir.join("host-serve.lock"))
            .unwrap();
        assert!(matches!(
            contender.try_lock(),
            Err(std::fs::TryLockError::WouldBlock)
        ));

        hr::release_host_lock(hr::ROLE_SERVE).unwrap();
        assert!(!hr::owns_host_lock(hr::ROLE_SERVE).unwrap());
        assert_eq!(hr::host_lock_is_held(hr::ROLE_SERVE).unwrap(), Some(false));
        assert_eq!(
            hr::claim_host_lock(hr::ROLE_SERVE).unwrap().0,
            hr::HostLockOutcome::Acquired
        );

        let moved = root.join("other-locks");
        // SAFETY: ENV_LOCK is held.
        unsafe { env::set_var("HERMES_GATEWAY_LOCK_DIR", &moved) };
        assert!(!hr::owns_host_lock(hr::ROLE_SERVE).unwrap());
        assert_eq!(
            hr::claim_host_lock(hr::ROLE_SERVE).unwrap().0,
            hr::HostLockOutcome::Acquired
        );
        assert!(moved.join("host-serve.lock").exists());
        hr::release_host_lock(hr::ROLE_SERVE).unwrap();
    });
}

#[test]
fn unopenable_lock_dir_is_not_reported_as_another_owner() {
    with_dir(|root, _dir| {
        let blocked = root.join("blocked");
        fs::write(&blocked, "not a directory").unwrap();
        // SAFETY: ENV_LOCK is held.
        unsafe { env::set_var("HERMES_GATEWAY_LOCK_DIR", blocked.join("locks")) };
        let (outcome, error) = hr::claim_host_lock(hr::ROLE_SERVE).unwrap();
        assert_eq!(outcome, hr::HostLockOutcome::CouldNotOpen);
        assert!(error.is_some());
    });
}

#[test]
fn discard_dead_record_retracts_only_once_the_lock_is_free() {
    with_dir(|root, dir| {
        let mut record = gateway_record();
        record.pid = 9_999_999;
        write_record(dir, &record);
        fs::write(dir.join("host-gateway.token"), "old-token").unwrap();
        // Probe says the recorded PID still looks alive (a recycled PID).
        let probe = FakeProbe::live();

        assert_eq!(
            hr::claim_host_lock(hr::ROLE_GATEWAY).unwrap().0,
            hr::HostLockOutcome::Acquired
        );
        assert!(!hr::discard_dead_record_with(hr::ROLE_GATEWAY, &probe).unwrap());
        assert!(dir.join("host-gateway.json").exists());

        hr::release_host_lock(hr::ROLE_GATEWAY).unwrap();
        assert!(hr::discard_dead_record_with(hr::ROLE_GATEWAY, &probe).unwrap());
        assert!(!dir.join("host-gateway.json").exists());
        assert!(!dir.join("host-gateway.token").exists());
        assert!(!hr::discard_dead_record(hr::ROLE_GATEWAY).unwrap());

        // Our own corpse is retracted even while we hold the lock.
        let mut own = gateway_record();
        own.pid = std::process::id();
        write_record(dir, &own);
        assert!(hr::discard_dead_record(hr::ROLE_GATEWAY).unwrap());
        assert!(!dir.join("host-gateway.json").exists());
        assert!(root.join("locks").exists());
    });
}

#[test]
fn clear_record_never_retracts_another_owner() {
    with_dir(|_root, dir| {
        let mut foreign = gateway_record();
        foreign.pid = std::process::id() + 1000;
        write_record(dir, &foreign);
        hr::clear_record(hr::ROLE_GATEWAY).unwrap();
        assert!(dir.join("host-gateway.json").exists());

        let mut own = gateway_record();
        own.pid = std::process::id();
        write_record(dir, &own);
        hr::clear_record(hr::ROLE_GATEWAY).unwrap();
        assert!(!dir.join("host-gateway.json").exists());
    });
}

#[test]
fn live_owner_needs_both_incarnation_and_host_lock() {
    let probe = FakeProbe::live();
    let record = gateway_record();
    assert!(hr::record_names_live_owner_with(
        &record,
        &probe,
        Some(false),
        Some(true)
    ));
    // An unobservable lock is treated as held; only a free lock falsifies it.
    assert!(hr::record_names_live_owner_with(&record, &probe, Some(false), None));
    assert!(!hr::record_names_live_owner_with(&record, &probe, Some(false), Some(false)));
    assert!(!hr::record_names_live_owner_with(
        &record,
        &FakeProbe {
            alive: None,
            ..FakeProbe::live()
        },
        Some(false),
        Some(true)
    ));
}

#[test]
fn served_profiles_reads_only_live_named_profiles() {
    let _guard = env_lock();
    let root = tempfile::TempDir::new().unwrap();
    let old_home = env::var_os("HOME");
    let old_hermes = env::var_os("HERMES_HOME");
    let old_profile = env::var_os("HERMES_PROFILE");
    // SAFETY: ENV_LOCK is held.
    unsafe {
        env::set_var("HOME", root.path());
        env::set_var("HERMES_HOME", root.path().join("hermes"));
        env::remove_var("HERMES_PROFILE");
    }

    let profiles = root.path().join("profiles");
    for name in ["alice", "dave", "ghost"] {
        fs::create_dir_all(profiles.join(name)).unwrap();
    }
    fs::write(profiles.join("alice/config.yaml"), "gateway: {}\n").unwrap();
    fs::write(profiles.join("dave/config.yaml"), "gateway:\n  standalone: true\n").unwrap();
    fs::create_dir_all(profiles.join("bob")).unwrap();
    fs::write(profiles.join("bob/SOUL.md"), "tombstoned").unwrap();
    fs::create_dir_all(root.path().join(".deleted")).unwrap();
    fs::write(root.path().join(".deleted/bob"), "deleted\n").unwrap();
    fs::create_dir_all(profiles.join("carol")).unwrap();
    fs::write(profiles.join("carol/.env"), "SECRET=x\n").unwrap();
    fs::write(profiles.join("carol/gateway.parked"), "").unwrap();

    assert_eq!(
        hr::served_profiles(None),
        ["default".to_owned(), "alice".to_owned()]
    );
    assert_eq!(hr::served_profiles(Some(true)).len(), 2);
    // SAFETY: ENV_LOCK is held.
    unsafe { env::set_var("HERMES_PROFILE", "alice") };
    assert_eq!(hr::served_profiles(Some(false)), ["alice".to_owned()]);

    match old_home {
        Some(value) => unsafe { env::set_var("HOME", value) },
        None => unsafe { env::remove_var("HOME") },
    }
    match old_hermes {
        Some(value) => unsafe { env::set_var("HERMES_HOME", value) },
        None => unsafe { env::remove_var("HERMES_HOME") },
    }
    match old_profile {
        Some(value) => unsafe { env::set_var("HERMES_PROFILE", value) },
        None => unsafe { env::remove_var("HERMES_PROFILE") },
    }
}

#[test]
fn describe_handles_missing_port_and_unknown_profiles() {
    let record = hr::HostRecord::from_json(&json!({
        "role": "serve",
        "pid": 77,
        "host": "127.0.0.1",
        "port": null,
        "protocolVersion": 1,
        "profiles": [],
    }))
    .unwrap();
    assert_eq!(hr::describe(&record), "PID 77 (no bound port; profiles: unknown)");
    assert_eq!(
        hr::describe(&gateway_record()),
        "PID 4242 (127.0.0.1; profiles: default)"
    );
}

#[test]
fn relative_xdg_state_home_is_ignored() {
    let _guard = env_lock();
    let root = tempfile::TempDir::new().unwrap();
    let old_override = env::var_os("HERMES_GATEWAY_LOCK_DIR");
    let old_xdg = env::var_os("XDG_STATE_HOME");
    let old_home = env::var_os("HOME");
    // SAFETY: ENV_LOCK is held.
    unsafe {
        env::remove_var("HERMES_GATEWAY_LOCK_DIR");
        env::set_var("XDG_STATE_HOME", "relative/state");
        env::set_var("HOME", root.path());
    }
    let dir = hr::host_state_dir();
    assert!(dir.is_absolute());
    assert_eq!(dir, PathBuf::from(root.path()).join(".local/state/hermes/gateway-locks"));

    match old_override {
        Some(value) => unsafe { env::set_var("HERMES_GATEWAY_LOCK_DIR", value) },
        None => unsafe { env::remove_var("HERMES_GATEWAY_LOCK_DIR") },
    }
    match old_xdg {
        Some(value) => unsafe { env::set_var("XDG_STATE_HOME", value) },
        None => unsafe { env::remove_var("XDG_STATE_HOME") },
    }
    match old_home {
        Some(value) => unsafe { env::set_var("HOME", value) },
        None => unsafe { env::remove_var("HOME") },
    }
}
