//! Parity tests for `browser/session_sandbox.py` @ a6d60ed, derived from
//! `tests/browser/test_browser_cleanup.py` (`TestSandboxSharedBrowser`,
//! `TestSandboxBrowserOwnership`, `TestSandboxBrowserPerContainer`) and
//! `tests/browser/test_browser_sandbox_stop_identity.py`.
//!
//! The sandbox side (exec, forwards, clock) is injected as a fake backend,
//! mirroring the upstream `_FakeSandbox`/`_FakeContainers` doubles; every
//! assertion pins an upstream behavior, not source shape. Registry keys mix
//! a per-test env id and browser id, so parallel tests never share state.

use std::collections::HashSet;
use std::sync::{
    Arc, Barrier, Mutex,
    atomic::{AtomicU64, Ordering},
};

use hermes_tools::browser_session_sandbox::{
    Liveness, SandboxBackend, SandboxError, SandboxSession, StopOutcome, START_TIME_OF_P,
    build_launch_script, build_liveness_script, build_stop_argv, cdp_url_for, classify_probe,
    confirmation_fresh, create_sandbox_session, dedupe_argv, launched_snapshot,
    parse_devtools_text, parse_launch_output, sandbox_browser_alive, shared_key, shell_join,
    shell_quote, stop_sandbox_browser, stop_script, CONFIRMED_TTL_S, GONE, GONE_RC,
    LAUNCH_TIMEOUT_S, NOT_OURS_RC,
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum ProbeFailure {
    Exit255,
    Timeout,
}

struct FakeInner {
    udd: String,
    running: Option<i64>,
    running_start: Option<String>,
    killed: Vec<i64>,
    probes: usize,
    probe_failure: Option<ProbeFailure>,
    forward_failures: u64,
    browser_id: String,
    launches: usize,
    port_published: bool,
    timeouts: HashSet<String>,
    fail_forward: Option<String>,
    no_start_time: bool,
    now: f64,
    local_port: i64,
    probe_barrier: Option<Arc<Barrier>>,
}

struct FakeBackend {
    inner: Mutex<FakeInner>,
}

impl FakeBackend {
    fn new(udd: &str, browser_id: &str) -> Self {
        Self {
            inner: Mutex::new(FakeInner {
                udd: udd.to_string(),
                running: None,
                running_start: None,
                killed: Vec::new(),
                probes: 0,
                probe_failure: None,
                forward_failures: 0,
                browser_id: browser_id.to_string(),
                launches: 0,
                port_published: true,
                timeouts: HashSet::new(),
                fail_forward: None,
                no_start_time: false,
                now: 1000.0,
                local_port: 59222,
                probe_barrier: None,
            }),
        }
    }

    fn lock_inner(&self) -> std::sync::MutexGuard<'_, FakeInner> {
        self.inner.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn set_probe_failure(&self, failure: Option<ProbeFailure>) {
        self.lock_inner().probe_failure = failure;
    }

    fn add_forward_failure(&self) {
        self.lock_inner().forward_failures += 1;
    }

    fn set_browser_id(&self, browser_id: &str) {
        self.lock_inner().browser_id = browser_id.to_string();
    }

    fn set_port_published(&self, published: bool) {
        self.lock_inner().port_published = published;
    }

    fn add_timeout(&self, op: &str) {
        self.lock_inner().timeouts.insert(op.to_string());
    }

    fn set_fail_forward(&self, err: Option<&str>) {
        self.lock_inner().fail_forward = err.map(str::to_string);
    }

    fn set_no_start_time(&self) {
        self.lock_inner().no_start_time = true;
    }

    fn set_now(&self, now: f64) {
        self.lock_inner().now = now;
    }

    fn reset_probes(&self) {
        self.lock_inner().probes = 0;
    }

    fn set_barrier(&self, barrier: Arc<Barrier>) {
        self.lock_inner().probe_barrier = Some(barrier);
    }

    fn crash(&self) {
        let mut inner = self.lock_inner();
        inner.running = None;
        inner.running_start = None;
    }

    fn replace_running(&self, pid: i64, start: &str) {
        let mut inner = self.lock_inner();
        inner.running = Some(pid);
        inner.running_start = Some(start.to_string());
    }

    fn probes(&self) -> usize {
        self.lock_inner().probes
    }

    fn launches(&self) -> usize {
        self.lock_inner().launches
    }

    fn killed(&self) -> Vec<i64> {
        self.lock_inner().killed.clone()
    }

    fn running(&self) -> Option<i64> {
        self.lock_inner().running
    }
}

impl SandboxBackend for FakeBackend {
    fn now_secs(&self) -> f64 {
        self.lock_inner().now
    }

    fn sleep_secs(&self, secs: f64) {
        self.lock_inner().now += secs;
    }

    fn live_devtools(&self, _udd: &str) -> Liveness {
        let (answer, barrier) = {
            let mut inner = self.lock_inner();
            inner.probes += 1;
            let answer = match inner.probe_failure {
                Some(ProbeFailure::Exit255) => classify_probe(255, ""),
                Some(ProbeFailure::Timeout) => Liveness::Unknown,
                None => match inner.running {
                    None => Liveness::Gone,
                    Some(_) => Liveness::Found {
                        port: 9222,
                        path: format!("/devtools/browser/{}", inner.browser_id),
                    },
                },
            };
            (answer, inner.probe_barrier.clone())
        };
        if let Some(barrier) = barrier {
            // Answered, then held until a rival probes (upstream
            // `_FakeSandbox.probe_barrier`).
            let _ = barrier.wait_timeout(std::time::Duration::from_secs(1));
        }
        answer
    }

    fn read_devtools(&self, _udd: &str) -> Option<(i64, String)> {
        let inner = self.lock_inner();
        if inner.timeouts.contains("cat") {
            return None;
        }
        if !inner.port_published {
            return None;
        }
        inner
            .running
            .map(|_| (9222, format!("/devtools/browser/{}", inner.browser_id)))
    }

    fn launch_chromium(&self, udd: &str, _argv: &[String]) -> Result<(i64, Option<String>), String> {
        let mut inner = self.lock_inner();
        inner.launches += 1;
        inner.running = Some(4242);
        inner.running_start = if inner.no_start_time {
            None
        } else {
            Some("777".to_string())
        };
        inner.udd = udd.to_string();
        Ok((4242, inner.running_start.clone()))
    }

    fn forward_port(&self, _sandbox_port: i64) -> Result<i64, String> {
        let inner = self.lock_inner();
        if let Some(err) = &inner.fail_forward {
            return Err(err.clone());
        }
        Ok(inner.local_port)
    }

    fn forward_failures(&self, _sandbox_port: i64) -> u64 {
        self.lock_inner().forward_failures
    }

    fn stop_pid(&self, pid: i64, start: &str, udd: &str) -> Result<StopOutcome, String> {
        let mut inner = self.lock_inner();
        if inner.timeouts.contains("kill") {
            return Err("exec timeout".to_string());
        }
        let ours = inner.running == Some(pid)
            && inner.running_start.as_deref() == Some(start)
            && inner.udd == udd;
        if ours {
            inner.killed.push(pid);
            inner.running = None;
            inner.running_start = None;
            Ok(StopOutcome::Stopped)
        } else {
            Ok(StopOutcome::NotOurs)
        }
    }
}

static NEXT_ENV: AtomicU64 = AtomicU64::new(0x1000);

fn fresh() -> (FakeBackend, u64, String) {
    let env_id = NEXT_ENV.fetch_add(1, Ordering::SeqCst);
    let udd = format!("/tmp/sandbox-profile-{env_id:x}");
    let backend = FakeBackend::new(&udd, &format!("case-{env_id:x}"));
    (backend, env_id, udd)
}

fn argv() -> Vec<String> {
    vec![
        "/usr/bin/chromium".to_string(),
        "--remote-debugging-port=0".to_string(),
        "about:blank".to_string(),
    ]
}

fn create(backend: &FakeBackend, env_id: u64, udd: &str) -> SandboxSession {
    create_sandbox_session(backend, env_id, udd, &argv()).expect("create must succeed")
}

// Oracle: module constants (`_LAUNCH_TIMEOUT_S`, `_CONFIRMED_TTL_S`,
// `_GONE_RC`, `_NOT_OURS_RC`, `GONE`).
#[test]
fn constants_match_upstream() {
    assert_eq!(LAUNCH_TIMEOUT_S, 60.0);
    assert_eq!(CONFIRMED_TTL_S, 30.0);
    assert_eq!(GONE_RC, 3);
    assert_eq!(NOT_OURS_RC, 4);
    assert_eq!(GONE, "gone");
    assert!(START_TIME_OF_P.contains("/proc/"));
    assert!(START_TIME_OF_P.contains("printf"));
}

// Oracle: `_read_devtools` / `_live_devtools` line check.
#[test]
fn devtools_text_parses_port_and_path() {
    assert_eq!(
        parse_devtools_text("9222\n/devtools/browser/abc\n"),
        Some((9222, "/devtools/browser/abc".to_string()))
    );
}

#[test]
fn devtools_text_rejects_non_digit_ports_and_paths() {
    assert_eq!(parse_devtools_text("abc\n/devtools/browser/abc\n"), None);
    assert_eq!(parse_devtools_text("9222\n/devtools/page/1\n"), None);
    assert_eq!(parse_devtools_text("9222\n"), None);
    assert_eq!(parse_devtools_text(""), None);
}

// Oracle: `_live_devtools` tail (GONE on rc 3, inconclusive otherwise).
#[test]
fn probe_classification_matches_upstream() {
    assert_eq!(classify_probe(3, ""), Liveness::Gone);
    assert_eq!(
        classify_probe(0, "9222\n/devtools/browser/abc\n"),
        Liveness::Found {
            port: 9222,
            path: "/devtools/browser/abc".to_string()
        }
    );
    assert_eq!(classify_probe(0, "garbage\n"), Liveness::Unknown);
    assert_eq!(classify_probe(255, ""), Liveness::Unknown);
}

// Oracle: `_shared_key` / session URL shape.
#[test]
fn shared_key_and_cdp_url_shapes() {
    assert_eq!(shared_key(0x1a2b, "/udd"), "sandbox:1a2b:/udd");
    assert_eq!(
        cdp_url_for(59222, "/devtools/browser/abc"),
        "ws://127.0.0.1:59222/devtools/browser/abc"
    );
}

// Oracle: `shlex.quote` / `shlex.join` behavior used by the scripts.
#[test]
fn shell_quoting_matches_shlex() {
    assert_eq!(shell_quote("/home/hermes/.bot-browser"), "/home/hermes/.bot-browser");
    assert_eq!(shell_quote(""), "''");
    assert_eq!(shell_quote("a b"), "'a b'");
    assert_eq!(shell_quote("it's"), "'it'\"'\"'s'");
    assert_eq!(
        shell_join(&["setsid".to_string(), "a b".to_string()]),
        "setsid 'a b'"
    );
    assert_eq!(
        dedupe_argv(vec!["a".to_string(), "b".to_string(), "a".to_string()]),
        vec!["a".to_string(), "b".to_string()]
    );
}

// Oracle: `_live_devtools` / `_start_chromium` / `_STOP_SCRIPT` scripts.
#[test]
fn scripts_carry_the_upstream_gates() {
    let live = build_liveness_script("/udd");
    assert!(live.contains("[ -s /udd/DevToolsActivePort ] || exit 3"));
    assert!(live.contains("/dev/tcp/127.0.0.1/$p"));
    assert!(live.contains("cat /udd/DevToolsActivePort"));

    let launch = build_launch_script("/udd", &argv());
    assert!(launch.contains("mkdir -p /udd && rm -f /udd/DevToolsActivePort"));
    assert!(launch.contains("setsid"));
    assert!(launch.contains(START_TIME_OF_P));

    let script = stop_script();
    assert!(script.contains("kill -TERM \"$p\""));
    assert!(script.contains("exit 4"));
    assert!(script.contains("[ \"$a\" = \"$3\" ]"));

    let stop_argv = build_stop_argv(4242, "777", "/udd");
    assert_eq!(stop_argv.len(), 7);
    assert_eq!(stop_argv[0], "bash");
    assert_eq!(stop_argv[1], "-c");
    assert_eq!(stop_argv[3], "hermes-sandbox-browser-stop");
    assert_eq!(stop_argv[4], "4242");
    assert_eq!(stop_argv[5], "777");
    assert_eq!(stop_argv[6], "--user-data-dir=/udd");
}

// Oracle: `_start_chromium` output tail.
#[test]
fn launch_output_parses_pid_and_start() {
    assert_eq!(
        parse_launch_output("4242 777\n", 0, ""),
        Ok((4242, Some("777".to_string())))
    );
    assert_eq!(parse_launch_output("4242\n", 0, ""), Ok((4242, None)));
    assert_eq!(
        parse_launch_output("4242 abc\n", 0, ""),
        Ok((4242, None))
    );
    let err = parse_launch_output("nope\n", 0, "boom").expect_err("garbage must fail");
    assert_eq!(
        err,
        SandboxError::Launch("Chromium could not be started in the sandbox: boom".to_string())
    );
    assert!(matches!(
        parse_launch_output("", 1, "x"),
        Err(SandboxError::Launch(_))
    ));
}

// Oracle: `TestSandboxSharedBrowser` — one container's sessions share one
// launch; the second attaches.
#[test]
fn second_session_attaches_to_the_running_browser() {
    let (backend, env_id, udd) = fresh();
    let first = create(&backend, env_id, &udd);
    let second = create(&backend, env_id, &udd);
    assert_eq!(backend.launches(), 1);
    assert_eq!(first.cdp_url, second.cdp_url);
    assert_eq!(first.cdp_url, cdp_url_for(59222, &format!("/devtools/browser/case-{env_id:x}")));
    assert_eq!(first.launcher_key, second.launcher_key);
    assert!(first.shared_profile);
    assert!(launched_snapshot().contains_key(&first.launcher_key));
}

// Oracle: `create_sandbox_session` blind-launch guard — an inconclusive
// probe refuses instead of wiping a live browser's port file.
#[test]
fn inconclusive_probe_refuses_to_launch_blind() {
    for failure in [ProbeFailure::Exit255, ProbeFailure::Timeout] {
        let (backend, env_id, udd) = fresh();
        backend.set_probe_failure(Some(failure));
        assert_eq!(
            create_sandbox_session(&backend, env_id, &udd, &argv()),
            Err(SandboxError::NoAnswer)
        );
        assert_eq!(backend.launches(), 0);
    }
}

// Oracle: `TestSandboxBrowserOwnership` — a failed start stops the spawned
// Chromium and leaves no launch record.
#[test]
fn never_ready_port_stops_the_spawned_browser() {
    let (backend, env_id, udd) = fresh();
    backend.set_port_published(false);
    assert_eq!(
        create_sandbox_session(&backend, env_id, &udd, &argv()),
        Err(SandboxError::NotReady)
    );
    assert_eq!(backend.killed(), vec![4242]);
    assert!(!launched_snapshot().contains_key(&shared_key(env_id, &udd)));
}

// Oracle: a timed-out port wait is a readiness failure, not a hang.
#[test]
fn timed_out_port_wait_is_a_readiness_failure() {
    let (backend, env_id, udd) = fresh();
    backend.add_timeout("cat");
    assert_eq!(
        create_sandbox_session(&backend, env_id, &udd, &argv()),
        Err(SandboxError::NotReady)
    );
    assert_eq!(backend.killed(), vec![4242]);
}

// Oracle: an interrupted forward stops the spawned Chromium.
#[test]
fn interrupted_forward_stops_the_spawned_browser() {
    let (backend, env_id, udd) = fresh();
    backend.set_fail_forward(Some("interrupted"));
    assert!(matches!(
        create_sandbox_session(&backend, env_id, &udd, &argv()),
        Err(SandboxError::Forward(_))
    ));
    assert_eq!(backend.killed(), vec![4242]);
    assert!(!launched_snapshot().contains_key(&shared_key(env_id, &udd)));
}

// Oracle: `test_stop_signals_the_chromium_it_launched`.
#[test]
fn stop_signals_the_chromium_it_launched() {
    let (backend, env_id, udd) = fresh();
    let info = create(&backend, env_id, &udd);
    stop_sandbox_browser(&backend, &info.cdp_url, &info.launcher_key);
    assert_eq!(backend.killed(), vec![4242]);
    // A second teardown for the same key is a no-op.
    stop_sandbox_browser(&backend, &info.cdp_url, &info.launcher_key);
    assert_eq!(backend.killed(), vec![4242]);
}

// Oracle: `test_stop_leaves_alone_a_pid_that_now_names_another_process` —
// the pid was reused, so its start time and profile no longer match.
#[test]
fn stop_leaves_alone_a_pid_that_now_names_another_process() {
    let (backend, env_id, udd) = fresh();
    let info = create(&backend, env_id, &udd);
    backend.crash();
    backend.replace_running(99999, "111");
    stop_sandbox_browser(&backend, &info.cdp_url, &info.launcher_key);
    assert_eq!(backend.killed(), Vec::<i64>::new());
    assert_eq!(backend.running(), Some(99999));
}

// Oracle: the stop seam signals only the proven browser.
#[test]
fn stop_pid_checks_identity_before_signalling() {
    let (backend, env_id, udd) = fresh();
    create(&backend, env_id, &udd);
    assert_eq!(
        backend.stop_pid(4242, "777", &udd),
        Ok(StopOutcome::Stopped)
    );
}

// Oracle: `_stop_launched` without a start time leaves the pid running.
#[test]
fn missing_start_time_leaves_the_pid_running() {
    let (backend, env_id, udd) = fresh();
    backend.set_no_start_time();
    let info = create(&backend, env_id, &udd);
    stop_sandbox_browser(&backend, &info.cdp_url, &info.launcher_key);
    assert_eq!(backend.killed(), Vec::<i64>::new());
    assert_eq!(backend.running(), Some(4242));
}

// Oracle: a timed-out stop does not crash the teardown.
#[test]
fn timed_out_stop_does_not_crash_the_teardown() {
    let (backend, env_id, udd) = fresh();
    let info = create(&backend, env_id, &udd);
    backend.add_timeout("kill");
    stop_sandbox_browser(&backend, &info.cdp_url, &info.launcher_key);
    assert!(!launched_snapshot().contains_key(&info.launcher_key));
}

// Oracle: `TestSandboxSharedBrowser` — a session is dead once its Chromium
// is gone (after a failed connection through the forward).
#[test]
fn session_is_dead_once_its_chromium_is_gone() {
    let (backend, env_id, udd) = fresh();
    let info = create(&backend, env_id, &udd);
    assert!(sandbox_browser_alive(&backend, Some(env_id), &udd, &info.cdp_url));
    backend.crash();
    backend.add_forward_failure();
    assert!(!sandbox_browser_alive(&backend, Some(env_id), &udd, &info.cdp_url));
}

// Oracle: a failed or timed-out liveness exec keeps the live browser —
// only a definitive sandbox answer means it is gone.
#[test]
fn failed_or_timed_out_probe_keeps_the_live_browser() {
    for failure in [ProbeFailure::Exit255, ProbeFailure::Timeout] {
        let (backend, env_id, udd) = fresh();
        let info = create(&backend, env_id, &udd);
        backend.add_forward_failure();
        backend.set_probe_failure(Some(failure));
        assert!(sandbox_browser_alive(&backend, Some(env_id), &udd, &info.cdp_url));
        assert_eq!(backend.killed(), Vec::<i64>::new());
        assert_eq!(backend.running(), Some(4242));
    }
}

// Oracle: a healthy session spends no exec per browser call.
#[test]
fn healthy_session_spends_no_exec_per_call() {
    let (backend, env_id, udd) = fresh();
    let info = create(&backend, env_id, &udd);
    backend.reset_probes();
    for _ in 0..5 {
        assert!(sandbox_browser_alive(&backend, Some(env_id), &udd, &info.cdp_url));
    }
    assert_eq!(backend.probes(), 0);
}

// Oracle: a browser relaunched on the same port is rechecked once the
// confirmation expires; inside the TTL no exec happens.
#[test]
fn relaunch_on_the_same_port_is_rechecked_after_confirmation_expires() {
    let (backend, env_id, udd) = fresh();
    let info = create(&backend, env_id, &udd);
    backend.set_browser_id("relaunched");
    backend.reset_probes();
    backend.set_now(1005.0);
    assert!(sandbox_browser_alive(&backend, Some(env_id), &udd, &info.cdp_url));
    assert_eq!(backend.probes(), 0);
    backend.set_now(1070.0);
    assert!(!sandbox_browser_alive(&backend, Some(env_id), &udd, &info.cdp_url));
    assert_eq!(backend.probes(), 1);
}

// Oracle: no sandbox means no session.
#[test]
fn missing_sandbox_means_dead() {
    let (backend, env_id, udd) = fresh();
    let info = create(&backend, env_id, &udd);
    assert!(!sandbox_browser_alive(&backend, None, &udd, &info.cdp_url));
}

// Oracle: the confirmed answer is trusted only inside its TTL.
#[test]
fn confirmation_trust_window_is_exact() {
    assert!(confirmation_fresh(1000.0, 1000.0 + CONFIRMED_TTL_S - 0.1));
    assert!(!confirmation_fresh(1000.0, 1000.0 + CONFIRMED_TTL_S));
}

// Oracle: `TestSandboxBrowserPerContainer` — each container's browser stops
// with its own session; `test_sessions_racing_onto_one_container_launch_one_browser`.
#[test]
fn sessions_racing_onto_one_container_launch_one_browser() {
    let (backend, env_id, udd) = fresh();
    backend.set_barrier(Arc::new(Barrier::new(2)));
    std::thread::scope(|scope| {
        let first = scope.spawn(|| create_sandbox_session(&backend, env_id, &udd, &argv()));
        let second = scope.spawn(|| create_sandbox_session(&backend, env_id, &udd, &argv()));
        let first = first.join().expect("first thread").expect("first create");
        let second = second.join().expect("second thread").expect("second create");
        assert_eq!(first.cdp_url, second.cdp_url);
    });
    assert_eq!(backend.launches(), 1);
}

// Oracle: `TestSandboxBrowserPerContainer` — two containers own two
// browsers, each stopping with its own session.
#[test]
fn per_container_browsers_stop_with_their_own_session() {
    let (first_backend, first_env, first_udd) = fresh();
    let (second_backend, second_env, second_udd) = fresh();
    let first = create(&first_backend, first_env, &first_udd);
    let second = create(&second_backend, second_env, &second_udd);
    assert_ne!(first.launcher_key, second.launcher_key);
    assert_ne!(first.cdp_url, second.cdp_url);

    stop_sandbox_browser(&first_backend, &first.cdp_url, &first.launcher_key);
    assert_eq!(first_backend.killed(), vec![4242]);
    assert_eq!(second_backend.killed(), Vec::<i64>::new());

    stop_sandbox_browser(&second_backend, &second.cdp_url, &second.launcher_key);
    assert_eq!(second_backend.killed(), vec![4242]);
}
