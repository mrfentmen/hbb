// Parity tests for `browser/lightpanda.py` @ a6d60ed.
//
// Oracles: `tests/browser/test_browser_lightpanda_serve.py` (launcher,
// binary lookup, argv, stop, reaper, process identity) and
// `tests/browser/test_browser_lightpanda.py` (engine gating). The session
// layer itself is unported, so session-creation cases are represented here
// as the gate inputs `browser_exec` reads.

use hermes_constants::set_hermes_home_override;
use hermes_tools::browser_lightpanda::{
    binary_supports_http_cache, browser_env, build_serve_argv, cdp_ready,
    clear_probe_cache_for_test, clear_servers_for_test, early_exit_error_with_code,
    find_lightpanda_binary_with, help_output_supports_http_cache, home_candidates_at,
    http_cache_dir_at, is_lightpanda_process, is_lightpanda_process_parts,
    lightpanda_engine_status, lightpanda_install_hint, merge_sane_path, missing_binary_error,
    pick_free_loopback_port, pid_exists, read_log_tail, ready_timeout_error,
    reap_orphaned_at, state_dir_at, using_lightpanda_engine, windows_unsupported_error,
    write_record_at, EngineGate, LightpandaServer, ReapProbes,
    LIGHTPANDA_INSTALL_URL, POLL_INTERVAL_S, READY_TIMEOUT_S, SANE_PATH_DIRS,
    STDERR_TAIL_LIMIT,
};
use std::io::Write;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::time::Duration;

fn exe(path: &Path, body: &str) -> PathBuf {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).expect("mkdir");
    }
    std::fs::write(path, body).expect("write exe");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = std::fs::metadata(path).expect("meta").permissions();
        perms.set_mode(0o755);
        std::fs::set_permissions(path, perms).expect("chmod");
    }
    path.to_path_buf()
}

fn sh_exe(path: &Path) -> PathBuf {
    exe(path, "#!/bin/sh\nexit 0\n")
}

#[test]
fn constants_match_upstream() {
    assert_eq!(
        LIGHTPANDA_INSTALL_URL,
        "https://lightpanda.io/docs/run-locally/installation/one-liner"
    );
    assert!(lightpanda_install_hint().contains(LIGHTPANDA_INSTALL_URL));
    assert!(lightpanda_install_hint().contains("`lightpanda` is on PATH"));
    assert_eq!(READY_TIMEOUT_S, 10.0);
    assert_eq!(POLL_INTERVAL_S, 0.1);
    assert_eq!(STDERR_TAIL_LIMIT, 2000);
    assert_eq!(HTTP_CACHE_FLAG, "--http-cache-dir");
    assert_eq!(
        SANE_PATH_DIRS,
        &[
            "/opt/homebrew/bin",
            "/opt/homebrew/sbin",
            "/usr/local/sbin",
            "/usr/local/bin",
            "/usr/sbin",
            "/usr/bin",
            "/sbin",
            "/bin",
        ]
    );
}

// Oracle: TestFindBinary (prefers PATH, falls back, none when absent).
#[test]
fn find_prefers_path_over_home_candidates() {
    let dir = tempfile::tempdir().expect("tmp");
    let bin_dir = dir.path().join("bin");
    let exe_path = sh_exe(&bin_dir.join("lightpanda"));
    let home_exe = sh_exe(&dir.path().join("home").join(".lightpanda").join("lightpanda"));
    let found = find_lightpanda_binary_with(
        &bin_dir.to_string_lossy(),
        &[home_exe],
        false,
    );
    assert_eq!(found, Some(exe_path.to_string_lossy().into_owned()));
}

#[test]
fn find_falls_back_to_home_candidates() {
    let dir = tempfile::tempdir().expect("tmp");
    let empty = dir.path().join("empty");
    std::fs::create_dir_all(&empty).expect("mkdir");
    let home_exe = sh_exe(&dir.path().join(".lightpanda").join("lightpanda"));
    let found =
        find_lightpanda_binary_with(&empty.to_string_lossy(), &[home_exe.clone()], false);
    assert_eq!(found, Some(home_exe.to_string_lossy().into_owned()));
}

#[test]
fn find_none_when_absent() {
    let dir = tempfile::tempdir().expect("tmp");
    let empty = dir.path().join("empty");
    std::fs::create_dir_all(&empty).expect("mkdir");
    assert_eq!(
        find_lightpanda_binary_with(&empty.to_string_lossy(), &[], false),
        None
    );
    assert_eq!(
        find_lightpanda_binary_with(&empty.to_string_lossy(), &[], true),
        None
    );
}

#[test]
fn find_skips_non_executable_candidates() {
    let dir = tempfile::tempdir().expect("tmp");
    let empty = dir.path().join("empty");
    std::fs::create_dir_all(&empty).expect("mkdir");
    let plain = dir.path().join("lightpanda");
    std::fs::write(&plain, "not executable").expect("write");
    assert_eq!(
        find_lightpanda_binary_with(&empty.to_string_lossy(), &[plain], false),
        None
    );
}

#[test]
fn merge_sane_path_keeps_order_and_appends_missing_system_dirs() {
    let merged = merge_sane_path("a:b");
    let parts: Vec<&str> = merged.split(':').collect();
    assert!(parts.starts_with(&["a", "b"]));
    // No duplicates and only real directories appended.
    let mut seen = std::collections::HashSet::new();
    for part in &parts {
        assert!(seen.insert(*part), "duplicate {part}");
    }
    for dir in SANE_PATH_DIRS {
        if Path::new(dir).is_dir() {
            assert!(parts.contains(dir), "missing {dir}");
        }
    }
    assert_eq!(merge_sane_path(""), merge_sane_path(""));
}

#[test]
fn home_candidates_order_matches_upstream() {
    let out = home_candidates_at(Path::new("/home/u"), Path::new("/hermes"));
    assert_eq!(
        out,
        vec![
            PathBuf::from("/home/u/.lightpanda/lightpanda"),
            PathBuf::from("/home/u/.local/bin/lightpanda"),
            PathBuf::from("/hermes/bin/lightpanda"),
        ]
    );
}

// Oracle: test_spawns_serve_on_loopback_without_timeout_flag.
#[test]
fn serve_argv_pins_exact_flag_order() {
    let cache = Path::new("/tmp/state/http-cache");
    let argv = build_serve_argv("/opt/lightpanda", 43111, Some(cache), false);
    assert_eq!(
        argv,
        vec![
            "/opt/lightpanda",
            "serve",
            "--host",
            "127.0.0.1",
            "--port",
            "43111",
            "--http-cache-dir",
            "/tmp/state/http-cache",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect::<Vec<_>>()
    );
}

#[test]
fn serve_argv_without_cache_flag_on_old_binary() {
    let argv = build_serve_argv("/opt/lightpanda", 43111, None, false);
    assert!(!argv.contains(&"--http-cache-dir".to_string()));
    assert_eq!(argv.last().map(String::as_str), Some("43111"));
}

#[test]
fn serve_argv_block_private_networks_is_last() {
    let argv = build_serve_argv("/opt/lightpanda", 43111, Some(Path::new("/c")), true);
    assert_eq!(argv.last().map(String::as_str), Some("--block-private-networks"));
}

// Oracle: test_http_cache_dir_is_shared_across_sessions.
#[test]
fn http_cache_dir_is_shared_and_never_holds_records() {
    let dir = tempfile::tempdir().expect("tmp");
    let state = dir.path().join("state");
    let first = http_cache_dir_at(&state);
    let second = http_cache_dir_at(&state);
    assert_eq!(first, second);
    assert!(first.is_dir());
    assert!(first.join("x.json").parent().is_some());
    assert_eq!(
        std::fs::read_dir(&first)
            .expect("read")
            .filter_map(|e| e.ok())
            .filter(|e| e.path().extension().and_then(|x| x.to_str()) == Some("json"))
            .count(),
        0
    );
}

// Oracle: test_http_cache_probe_caches_and_detects_flag.
#[test]
fn help_probe_detects_flag_and_caches_per_binary() {
    clear_probe_cache_for_test();
    let dir = tempfile::tempdir().expect("tmp");
    let new_exe = exe(
        &dir.path().join("new-lightpanda"),
        "#!/bin/sh\necho '--http-cache-dir <PATH>'\n",
    );
    let old_exe = exe(
        &dir.path().join("old-lightpanda"),
        "#!/bin/sh\necho 'no such flag'\n",
    );
    assert!(binary_supports_http_cache(&new_exe.to_string_lossy()));
    assert!(binary_supports_http_cache(&new_exe.to_string_lossy()));
    assert!(!binary_supports_http_cache(&old_exe.to_string_lossy()));
    assert!(help_output_supports_http_cache("--http-cache-dir <PATH>"));
    assert!(!help_output_supports_http_cache("no such flag"));
    assert!(!help_output_supports_http_cache(""));
    clear_probe_cache_for_test();
}

#[test]
fn pick_free_loopback_port_returns_bindable_port() {
    let port = pick_free_loopback_port().expect("port");
    assert_ne!(port, 0);
    let listener = TcpListener::bind(("127.0.0.1", port));
    assert!(listener.is_ok(), "picked port should rebind, got {listener:?}");
}

// Oracle: missing-binary + Windows branches of launch.
#[test]
fn launch_errors_name_engine_and_install_url() {
    let missing = missing_binary_error();
    assert!(missing.contains("browser.engine is 'lightpanda'"));
    assert!(missing.contains("no lightpanda binary was found"));
    assert!(missing.contains(LIGHTPANDA_INSTALL_URL));
    let windows = windows_unsupported_error();
    assert!(windows.contains("no Windows build"));
    assert!(windows.contains("browser.engine"));
}

#[test]
fn early_exit_and_timeout_messages_match_upstream_shape() {
    let url = "http://127.0.0.1:43111";
    let with_tail = early_exit_error_with_code(url, "unknown argument --bogus", Some(1));
    assert!(with_tail.contains("exited with code 1"));
    assert!(with_tail.contains(&format!("{url}/json/version")));
    assert!(with_tail.contains("unknown argument --bogus"));
    let bare = early_exit_error_with_code(url, "", Some(1));
    assert!(bare.contains("exited with code 1"));
    assert!(!bare.ends_with(": "));
    let timeout = ready_timeout_error(url, "boom");
    assert!(timeout.contains("did not expose"));
    assert!(timeout.contains(&format!("{url}/json/version")));
    assert!(timeout.contains("within 10s"));
    assert!(timeout.contains("(last stderr line: boom)"));
    let timeout_bare = ready_timeout_error(url, "");
    assert!(!timeout_bare.contains("last stderr"));
}

// Oracle: _read_log_tail.
#[test]
fn read_log_tail_returns_last_non_empty_line() {
    let dir = tempfile::tempdir().expect("tmp");
    let log = dir.path().join("s.log");
    std::fs::write(&log, b"info: starting\nFATAL app : unknown argument --bogus\n\n").expect("w");
    assert_eq!(
        read_log_tail(&log),
        "FATAL app : unknown argument --bogus"
    );
    assert_eq!(read_log_tail(&dir.path().join("missing.log")), "");
    std::fs::write(&log, b"   \n").expect("w");
    assert_eq!(read_log_tail(&log), "");
}

#[test]
fn read_log_tail_honors_byte_limit() {
    let dir = tempfile::tempdir().expect("tmp");
    let log = dir.path().join("s.log");
    let mut data = vec![b'x'; STDERR_TAIL_LIMIT + 100];
    data.extend_from_slice(b"\nTAIL\n");
    std::fs::write(&log, data).expect("w");
    assert_eq!(read_log_tail(&log), "TAIL");
}

// Oracle: _cdp_ready via is_browser_debug_ready rule.
#[test]
fn cdp_ready_matches_version_or_json_2xx() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().expect("port").port();
    std::thread::spawn(move || {
        for stream in listener.incoming().take(4) {
            if let Ok(mut stream) = stream {
                let mut buf = [0u8; 1024];
                use std::io::Read;
                let _ = stream.read(&mut buf);
                let request = String::from_utf8_lossy(&buf);
                let path = if request.contains("/json/version") {
                    "/json/version"
                } else {
                    "/json"
                };
                let _ = stream.write_all(
                    format!("HTTP/1.0 200 OK\r\nContent-Length: 2\r\n\r\n{path}").as_bytes(),
                );
            }
        }
    });
    let url = format!("http://127.0.0.1:{port}");
    assert!(cdp_ready(&url, Duration::from_secs(2)));
    assert!(!cdp_ready("http://127.0.0.1:1", Duration::from_millis(200)));
    assert!(!cdp_ready("not a url:::", Duration::from_millis(100)));
}

// Oracle: _write_record + stop_dead_server_just_drops_record.
#[test]
fn write_record_is_atomic_json_and_stop_drops_dead_record() {
    let dir = tempfile::tempdir().expect("tmp");
    let _guard = set_hermes_home_override(Some(dir.path().to_string_lossy().as_ref()));
    clear_servers_for_test();
    let state = state_dir_at(dir.path());
    let server = LightpandaServer {
        session_name: "lp_test".to_string(),
        port: 43111,
        pid: 2_000_000_007,
        log_path: dir.path().join("lp_test.log"),
        start_time: Some(111),
    };
    assert!(!pid_exists(server.pid));
    assert!(!server.is_alive());
    let path = write_record_at(&state, &server).expect("write");
    let value: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).expect("read")).expect("json");
    assert_eq!(value.get("pid").and_then(|v| v.as_u64()), Some(server.pid as u64));
    assert_eq!(value.get("port").and_then(|v| v.as_u64()), Some(43111));
    assert_eq!(
        value.get("owner_pid").and_then(|v| v.as_u64()),
        Some(std::process::id() as u64)
    );
    assert_eq!(value.get("start_time").and_then(|v| v.as_u64()), Some(111));

    // Dead server: the kill seam must not fire, the record just drops.
    let state_for_kill = state.clone();
    hermes_tools::browser_lightpanda::stop_server_with(
        &server,
        &|_, _| panic!("tree-kill must not run for a dead pid"),
        &state_for_kill,
    );
    assert!(!path.exists());
    clear_servers_for_test();
}

#[test]
fn stop_live_sleep_process_kills_and_removes_record() {
    let dir = tempfile::tempdir().expect("tmp");
    let mut child = std::process::Command::new("sleep")
        .arg("30")
        .spawn()
        .expect("spawn sleep");
    let pid = child.id();
    // Hand ownership to the OS-level kill path; prevent a zombie via detach.
    std::mem::forget(child);
    assert!(pid_exists(pid));
    let state = dir.path().join("state");
    std::fs::create_dir_all(&state).expect("mkdir");
    let server = LightpandaServer {
        session_name: "lp_live".to_string(),
        port: 43111,
        pid,
        log_path: dir.path().join("lp_live.log"),
        start_time: None,
    };
    write_record_at(&state, &server).expect("write");
    let mut killed = Vec::new();
    hermes_tools::browser_lightpanda::stop_server_with(
        &server,
        &|got_pid, got_start| {
            killed.push((got_pid, got_start));
            hermes_tools::browser_lightpanda::tree_kill(got_pid, got_start);
        },
        &state,
    );
    assert_eq!(killed.len(), 1);
    assert_eq!(killed[0].0, pid);
    assert!(!state.join("lp_live.json").exists());
    assert!(!pid_exists(pid));
}

// Oracle: TestStop (unknown session noop, stop_all).
#[test]
fn stop_unknown_session_is_noop_and_stop_all_clears() {
    let dir = tempfile::tempdir().expect("tmp");
    let _guard = set_hermes_home_override(Some(dir.path().to_string_lossy().as_ref()));
    clear_servers_for_test();
    hermes_tools::browser_lightpanda::stop_lightpanda("lp_nope");
    hermes_tools::browser_lightpanda::stop_all_lightpanda();
    clear_servers_for_test();
}

// Oracle: TestReapOrphans — explicit probes, no global mocking.
fn record(state: &Path, name: &str, pid: u32, owner: u32, port: u16, start: Option<u64>) {
    std::fs::create_dir_all(state).expect("mkdir");
    let mut value = serde_json::json!({
        "pid": pid,
        "port": port,
        "owner_pid": owner,
        "started_at": 0,
    });
    if let Some(start) = start {
        value["start_time"] = start.into();
    }
    std::fs::write(
        state.join(format!("{name}.json")),
        serde_json::to_string(&value).expect("json"),
    )
    .expect("write");
}

#[test]
fn reaper_skips_live_other_owner() {
    let dir = tempfile::tempdir().expect("tmp");
    let state = dir.path().join("s");
    record(&state, "lp_x", 999, 12345, 43111, Some(111));
    let killed = std::sync::Mutex::new(Vec::new());
    let probes = ReapProbes {
        own_pid: std::process::id(),
        is_tracked: &|_: &str| false,
        pid_exists: &|pid| pid == 12345,
        is_lightpanda: &|_, _, _| true,
        kill: &|pid, start| {
            killed.lock().expect("lock").push((pid, start));
        },
    };
    assert_eq!(reap_orphaned_at(&state, &probes), 0);
    assert!(state.join("lp_x.json").exists());
    assert!(killed.lock().expect("lock").is_empty());
}

#[test]
fn reaper_skips_own_tracked_session() {
    let dir = tempfile::tempdir().expect("tmp");
    let state = dir.path().join("s");
    let own = std::process::id();
    record(&state, "lp_x", 999, own, 43111, Some(111));
    let killed = std::sync::Mutex::new(Vec::new());
    let probes = ReapProbes {
        own_pid: own,
        is_tracked: &|name| name == "lp_x",
        pid_exists: &|_| false,
        is_lightpanda: &|_, _, _| true,
        kill: &|pid, start| {
            killed.lock().expect("lock").push((pid, start));
        },
    };
    assert_eq!(reap_orphaned_at(&state, &probes), 0);
    assert!(state.join("lp_x.json").exists());
}

#[test]
fn reaper_kills_dead_owner_verified_process() {
    let dir = tempfile::tempdir().expect("tmp");
    let state = dir.path().join("s");
    record(&state, "lp_x", 999, 12345, 43111, Some(111));
    let killed = std::sync::Mutex::new(Vec::new());
    let probes = ReapProbes {
        own_pid: std::process::id(),
        is_tracked: &|_: &str| false,
        pid_exists: &|_| false,
        is_lightpanda: &|pid, _, _| pid == 999,
        kill: &|pid, start| {
            killed.lock().expect("lock").push((pid, start));
        },
    };
    assert_eq!(reap_orphaned_at(&state, &probes), 1);
    assert!(!state.join("lp_x.json").exists());
    assert_eq!(*killed.lock().expect("lock"), vec![(999, Some(111))]);
}

#[test]
fn reaper_reaps_own_untracked_session() {
    let dir = tempfile::tempdir().expect("tmp");
    let state = dir.path().join("s");
    let own = std::process::id();
    record(&state, "lp_x", 999, own, 43111, Some(111));
    let killed = std::sync::Mutex::new(Vec::new());
    let probes = ReapProbes {
        own_pid: own,
        is_tracked: &|_: &str| false,
        pid_exists: &|_| false,
        is_lightpanda: &|_, _, _| true,
        kill: &|pid, start| {
            killed.lock().expect("lock").push((pid, start));
        },
    };
    assert_eq!(reap_orphaned_at(&state, &probes), 1);
    assert!(!state.join("lp_x.json").exists());
}

#[test]
fn reaper_never_signals_unverified_pid() {
    let dir = tempfile::tempdir().expect("tmp");
    let state = dir.path().join("s");
    record(&state, "lp_x", 999, 12345, 43111, Some(111));
    let killed = std::sync::Mutex::new(Vec::new());
    let probes = ReapProbes {
        own_pid: std::process::id(),
        is_tracked: &|_: &str| false,
        pid_exists: &|_| false,
        is_lightpanda: &|_, _, _| false,
        kill: &|pid, start| {
            killed.lock().expect("lock").push((pid, start));
        },
    };
    assert_eq!(reap_orphaned_at(&state, &probes), 0);
    assert!(!state.join("lp_x.json").exists());
    assert!(killed.lock().expect("lock").is_empty());
}

#[test]
fn reaper_removes_corrupt_and_non_dict_records() {
    let dir = tempfile::tempdir().expect("tmp");
    let state = dir.path().join("s");
    std::fs::create_dir_all(&state).expect("mkdir");
    std::fs::write(state.join("bad.json"), "{not json").expect("w");
    std::fs::write(state.join("broken.json"), "\"not a record\"").expect("w");
    std::fs::write(
        state.join("dead.json"),
        serde_json::json!({"owner_pid": 2u32.pow(22) + 7}).to_string(),
    )
    .expect("w");
    let killed = std::sync::Mutex::new(Vec::new());
    let probes = ReapProbes {
        own_pid: std::process::id(),
        is_tracked: &|_: &str| false,
        pid_exists: &|pid| pid == 1,
        is_lightpanda: &|_, _, _| false,
        kill: &|pid, start| {
            killed.lock().expect("lock").push((pid, start));
        },
    };
    // `dead.json` has no pid: swept without a kill; the other two are corrupt.
    assert_eq!(reap_orphaned_at(&state, &probes), 0);
    assert!(!state.join("bad.json").exists());
    assert!(!state.join("broken.json").exists());
    assert!(!state.join("dead.json").exists());
}

// Oracle: TestProcessIdentity.
#[test]
fn process_identity_matches_name_port_and_start() {
    let cmd = ["lightpanda", "serve", "--port", "43111"]
        .iter()
        .map(|s| s.to_string())
        .collect::<Vec<_>>();
    assert!(is_lightpanda_process_parts("lightpanda", &cmd, 43111, Some(111), Some(111)));
    assert!(!is_lightpanda_process_parts("lightpanda", &cmd, 43111, Some(111), Some(222)));
    assert!(is_lightpanda_process_parts("lightpanda", &cmd, 43111, None, Some(222)));
    let other_port = ["lightpanda", "serve", "--port", "1"]
        .iter()
        .map(|s| s.to_string())
        .collect::<Vec<_>>();
    assert!(!is_lightpanda_process_parts("lightpanda", &other_port, 43111, None, None));
    let chrome = ["chrome", "--remote-debugging-port=43111"]
        .iter()
        .map(|s| s.to_string())
        .collect::<Vec<_>>();
    assert!(!is_lightpanda_process_parts("chrome", &chrome, 43111, None, None));
    assert!(!is_lightpanda_process_parts("CHROME", &chrome, 43111, None, None));
    assert!(!is_lightpanda_process(2_000_000_007, 43111, None));
}

// Oracle: TestLightpandaEngineStatus + get_browser_engine.
fn gate(
    engine_is_lightpanda: bool,
    cdp_override: &str,
    use_real_profile: bool,
    cloud_provider: Option<&str>,
    legacy: bool,
) -> EngineGate {
    EngineGate {
        engine_is_lightpanda,
        cdp_override: cdp_override.to_string(),
        use_real_profile,
        cloud_provider: cloud_provider.map(str::to_string),
        legacy_browser_use_cloud: legacy,
    }
}

#[test]
fn engine_gate_matches_upstream_precedence() {
    assert!(using_lightpanda_engine("lightpanda"));
    assert!(!using_lightpanda_engine("chrome"));
    let (used, reason) = lightpanda_engine_status(&gate(true, "", false, None, false));
    assert!(used);
    assert!(reason.contains("lightpanda serve"));

    let (used, reason) = lightpanda_engine_status(&gate(false, "", false, None, false));
    assert!(!used && reason.is_empty());

    let (used, reason) = lightpanda_engine_status(&gate(true, "ws://x", false, None, false));
    assert!(!used && reason.contains("CDP override"));

    let (used, reason) =
        lightpanda_engine_status(&gate(true, "", false, Some("Browserbase"), false));
    assert!(!used && reason.contains("Browserbase"));

    let (used, reason) = lightpanda_engine_status(&gate(true, "", false, None, true));
    assert!(!used && reason.contains("Browser Use cloud"));

    let (used, reason) = lightpanda_engine_status(&gate(true, "", true, None, false));
    assert!(!used && reason.contains("use_real_profile"));

    // Real profile wins over the cloud provider.
    let (used, reason) =
        lightpanda_engine_status(&gate(true, "", true, Some("Browserbase"), false));
    assert!(!used && reason.contains("use_real_profile"));
}

#[test]
fn browser_env_keeps_process_env_and_loopback_no_proxy() {
    let env = browser_env();
    assert!(!env.is_empty());
    for key in ["NO_PROXY", "no_proxy"] {
        let value = env.get(key).cloned().unwrap_or_default();
        assert!(value.contains("127.0.0.1"));
        assert!(value.contains("localhost"));
    }
}
