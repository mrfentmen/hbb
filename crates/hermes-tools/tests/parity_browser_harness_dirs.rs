//! Parity oracles for `tools/browser_harness_dirs.py` @ a6d60ed.
//!
//! Mirrors `tests/tools/test_browser_harness_default_socket.py` (the only
//! upstream test naming this module) plus unit rows for every other public
//! function in the module. Checks deferred to CI — agent execution disabled
//! (RULES §0.1).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use hermes_tools::browser_harness_dirs::{
    _claim_short_dir, _harness_home, claim_private_dir, daemon_env, daemon_identity,
    fits_socket_budget, harness_current_target, harness_pid_file, namespace_harness_dirs,
    private_user_runtime_dir, socket_dir_budget, socket_fit_runtime_dir, socket_safe_tmpdir,
    HARNESS_DIR_KEYS, LINUX_SOCKET_DIR_BUDGET, MACOS_SOCKET_DIR_BUDGET, SOCKET_TMPDIR_MAX_LEN,
};
use sha2::{Digest, Sha256};

static ENV_LOCK: Mutex<()> = Mutex::new(());

fn env(pairs: &[(&str, &str)]) -> HashMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect()
}

fn with_process_var(key: &str, value: Option<&str>, f: impl FnOnce()) {
    let old = std::env::var(key).ok();
    match value {
        Some(v) => std::env::set_var(key, v),
        None => std::env::remove_var(key),
    }
    f();
    match old {
        Some(v) => std::env::set_var(key, v),
        None => std::env::remove_var(key),
    }
}

fn sha12(text: &str) -> String {
    Sha256::digest(text.as_bytes())[..6]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

#[test]
fn dir_keys_and_budgets_match_upstream_derivation() {
    assert_eq!(
        HARNESS_DIR_KEYS,
        [
            "BH_RUNTIME_DIR",
            "BH_RUNTIME_DIR_SHARED",
            "BH_TMP_DIR",
            "BH_TMP_DIR_SHARED"
        ]
    );
    // 103 - len("/bu-.sock") - 64 and 107 - len("/bu-.sock") - 64.
    assert_eq!("/bu-.sock".len(), 9);
    assert_eq!(MACOS_SOCKET_DIR_BUDGET, 103 - 9 - 64);
    assert_eq!(LINUX_SOCKET_DIR_BUDGET, 107 - 9 - 64);
    assert_eq!(MACOS_SOCKET_DIR_BUDGET, 30);
    assert_eq!(LINUX_SOCKET_DIR_BUDGET, 34);
    assert_eq!(SOCKET_TMPDIR_MAX_LEN, 50);
}

#[test]
fn socket_dir_budget_maps_sys_platform() {
    assert_eq!(socket_dir_budget("darwin"), Some(30));
    assert_eq!(socket_dir_budget("linux"), Some(34));
    assert_eq!(socket_dir_budget("linux2"), Some(34));
    assert_eq!(socket_dir_budget("win32"), None);
    assert_eq!(socket_dir_budget("cygwin"), None);
    assert_eq!(socket_dir_budget(""), None);
}

#[test]
fn fits_socket_budget_counts_utf8_bytes() {
    assert!(fits_socket_budget("/tmp/x", None));
    assert!(fits_socket_budget(&"a".repeat(500), None));
    assert!(fits_socket_budget(&"a".repeat(30), Some(30)));
    assert!(!fits_socket_budget(&"a".repeat(31), Some(30)));
    // "é" is two bytes: one char still costs two against the budget.
    assert!(fits_socket_budget("é", Some(2)));
    assert!(!fits_socket_budget("é", Some(1)));
}

#[test]
fn daemon_identity_defaults_and_values() {
    let empty = HashMap::new();
    assert_eq!(
        daemon_identity(&empty),
        (
            String::new(),
            String::new(),
            String::new(),
            String::new(),
            "default".to_string()
        )
    );
    let full = env(&[
        ("BH_RUNTIME_DIR", "/r"),
        ("BH_RUNTIME_DIR_SHARED", "1"),
        ("BH_TMP_DIR", "/t"),
        ("BH_TMP_DIR_SHARED", "1"),
        ("BU_NAME", "worker"),
    ]);
    assert_eq!(
        daemon_identity(&full),
        (
            "/r".to_string(),
            "1".to_string(),
            "/t".to_string(),
            "1".to_string(),
            "worker".to_string()
        )
    );
    // Present-but-empty BU_NAME stays empty (dict.get default only on missing).
    let blank = env(&[("BU_NAME", "")]);
    assert_eq!(daemon_identity(&blank).4, String::new());
}

#[test]
fn daemon_env_repoints_dirs_and_name() {
    let base = env(&[
        ("BH_RUNTIME_DIR", "/old-r"),
        ("BH_TMP_DIR", "/old-t"),
        ("KEEP", "yes"),
    ]);
    let identity = (
        "/new-r".to_string(),
        "1".to_string(),
        String::new(),
        String::new(),
        "other".to_string(),
    );
    let out = daemon_env(&base, &identity);
    assert_eq!(out.get("KEEP").map(String::as_str), Some("yes"));
    assert_eq!(out.get("BH_RUNTIME_DIR").map(String::as_str), Some("/new-r"));
    assert_eq!(
        out.get("BH_RUNTIME_DIR_SHARED").map(String::as_str),
        Some("1")
    );
    // Empty identity dirs do not materialize as empty overrides.
    assert!(!out.contains_key("BH_TMP_DIR"));
    assert!(!out.contains_key("BH_TMP_DIR_SHARED"));
    assert_eq!(out.get("BU_NAME").map(String::as_str), Some("other"));
}

#[test]
fn harness_home_prefers_bh_home_then_xdg_then_home() {
    assert_eq!(
        _harness_home(&env(&[("BH_HOME", "/bh")])),
        "/bh".to_string()
    );
    assert_eq!(
        _harness_home(&env(&[("BROWSER_HARNESS_HOME", "/bhh")])),
        "/bhh".to_string()
    );
    assert_eq!(
        _harness_home(&env(&[("XDG_CONFIG_HOME", "/xdg")])),
        "/xdg/browser-harness".to_string()
    );
    assert_eq!(
        _harness_home(&env(&[("HOME", "/home/alex")])),
        "/home/alex/.config/browser-harness".to_string()
    );
    // Tilde expands (process HOME), never stays literal.
    let expanded = _harness_home(&env(&[("BH_HOME", "~/h")])); 
    assert!(!expanded.starts_with('~'));
    assert!(expanded.ends_with("/h") || expanded.ends_with("\\h"));
}

#[test]
fn harness_pid_file_shared_vs_isolated() {
    // No isolated dir: shared default under <home>/runtime.
    let home = env(&[("HOME", "/home/alex")]);
    assert_eq!(
        harness_pid_file(&home, ".pid"),
        PathBuf::from("/home/alex/.config/browser-harness/runtime/bu-default.pid")
    );
    // Isolated runtime without the shared flag: one `bu.pid` for all names.
    let isolated = env(&[("BH_RUNTIME_DIR", "/r"), ("BU_NAME", "worker")]);
    assert_eq!(
        harness_pid_file(&isolated, ".pid"),
        PathBuf::from("/r/bu.pid")
    );
    // Shared flag keeps `bu-<name>` stems.
    let shared = env(&[
        ("BH_RUNTIME_DIR", "/r"),
        ("BH_RUNTIME_DIR_SHARED", "1"),
        ("BU_NAME", "worker"),
    ]);
    assert_eq!(
        harness_pid_file(&shared, ".pid"),
        PathBuf::from("/r/bu-worker.pid")
    );
    // BH_TMP_DIR alone is the isolated dir.
    let tmp_only = env(&[("BH_TMP_DIR", "/t")]);
    assert_eq!(
        harness_pid_file(&tmp_only, ".sock"),
        PathBuf::from("/t/bu.sock")
    );
    // Suffix names sibling endpoints.
    assert_eq!(
        harness_pid_file(&shared, ".sock"),
        PathBuf::from("/r/bu-worker.sock")
    );
    assert_eq!(
        harness_pid_file(&shared, ".port"),
        PathBuf::from("/r/bu-worker.port")
    );
}

#[test]
fn namespace_harness_dirs_gives_each_profile_own_dirs() {
    let mut work = env(&[("HOME", "/home/u")]);
    namespace_harness_dirs(&mut work, "work");
    let mut personal = env(&[("HOME", "/home/u")]);
    namespace_harness_dirs(&mut personal, "personal");

    for e in [&work, &personal] {
        assert_eq!(e.get("BH_RUNTIME_DIR_SHARED").map(String::as_str), Some("1"));
        assert_eq!(e.get("BH_TMP_DIR_SHARED").map(String::as_str), Some("1"));
    }
    let work_rt = work.get("BH_RUNTIME_DIR").unwrap();
    let personal_rt = personal.get("BH_RUNTIME_DIR").unwrap();
    let work_tmp = work.get("BH_TMP_DIR").unwrap();
    let personal_tmp = personal.get("BH_TMP_DIR").unwrap();
    assert!(!work_rt.is_empty() && !personal_rt.is_empty());
    assert!(!work_tmp.is_empty() && !personal_tmp.is_empty());
    assert_ne!(work_rt, personal_rt);
    assert_ne!(work_tmp, personal_tmp);
    // Leaf is `p-<sha256(tag)[:12]>` under the harness home.
    assert!(work_rt.ends_with(&format!("/p-{}", sha12("work"))));
    assert!(personal_rt.ends_with(&format!("/p-{}", sha12("personal"))));
    assert!(work_tmp.ends_with(&format!("/p-{}", sha12("work"))));
    // Identities and pid files diverge too (#149829: one profile drove the
    // other's daemon before namespacing).
    assert_ne!(daemon_identity(&work), daemon_identity(&personal));
    assert_ne!(
        harness_pid_file(&work, ".pid"),
        harness_pid_file(&personal, ".pid")
    );
}

#[test]
fn socket_fit_runtime_dir_short_path_returns_as_given() {
    assert_eq!(
        socket_fit_runtime_dir("/tmp/a", "/tmp", "tag"),
        "/tmp/a".to_string()
    );
}

#[test]
fn deep_home_gets_a_private_runtime_dir_that_fits() {
    let _guard = ENV_LOCK.lock().unwrap();
    let outer = tempfile::tempdir().unwrap();
    let xdg = outer.path().join("rt-private");
    std::fs::create_dir(&xdg).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&xdg, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    with_process_var("XDG_RUNTIME_DIR", Some(xdg.to_str().unwrap()), || {
        let deep_base = outer
            .path()
            .join("profiles")
            .join("research-assistant-".repeat(3))
            .join("home");
        let base = deep_base.to_string_lossy().into_owned();
        let runtime = format!("{base}/runtime/p-{}", sha12("deep-tag"));
        let fitted = socket_fit_runtime_dir(&runtime, &base, "deep-tag");
        assert_ne!(fitted, runtime);
        // Keeps bu-<name> stems: the claim is the runtime dir itself, shared.
        let mut e = env(&[("BH_RUNTIME_DIR", fitted.as_str())]);
        e.insert("BH_RUNTIME_DIR_SHARED".to_string(), "1".to_string());
        let sock = harness_pid_file(&e, ".sock");
        let stem = sock.file_name().unwrap().to_string_lossy();
        assert!(stem.starts_with("bu-"));
        // Short dir lives under the private XDG root and fits the budget.
        let parent = Path::new(&fitted).parent().unwrap().to_string_lossy().into_owned();
        let canonical = |p: &Path| {
            std::fs::canonicalize(p)
                .unwrap_or_else(|_| p.to_path_buf())
                .to_string_lossy()
                .into_owned()
        };
        assert_eq!(canonical(Path::new(&parent)), canonical(&xdg));
        assert!(fits_socket_budget(&fitted, socket_dir_budget("linux")));
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let st = std::fs::symlink_metadata(&fitted).unwrap();
            assert!(st.is_dir());
            assert_eq!(st.mode() & 0o077, 0);
        }
    });
}

#[cfg(unix)]
#[test]
fn runtime_root_is_the_users_private_xdg_dir_else_none() {
    let _guard = ENV_LOCK.lock().unwrap();
    let outer = tempfile::tempdir().unwrap();
    let private = outer.path().join("rt-private");
    let open = outer.path().join("rt-open");
    let link = outer.path().join("rt-link");
    std::fs::create_dir(&private).unwrap();
    std::fs::create_dir(&open).unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&private, std::fs::Permissions::from_mode(0o700)).unwrap();
    std::fs::set_permissions(&open, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::os::unix::fs::symlink(&private, &link).unwrap();

    let cases: Vec<(String, bool)> = vec![
        (private.to_string_lossy().into_owned(), true),
        (open.to_string_lossy().into_owned(), false),
        (link.to_string_lossy().into_owned(), false),
        ("relative/rt".to_string(), false),
        (
            outer.path().join("missing").to_string_lossy().into_owned(),
            false,
        ),
    ];
    for (raw, expect_some) in cases {
        with_process_var("XDG_RUNTIME_DIR", Some(raw.as_str()), || {
            let got = private_user_runtime_dir();
            assert_eq!(got.is_some(), expect_some, "raw={raw}");
            if expect_some {
                assert_eq!(got.unwrap(), raw);
            }
        });
    }
    // The short dir lands under the private runtime root when one exists.
    with_process_var(
        "XDG_RUNTIME_DIR",
        Some(private.to_str().unwrap()),
        || {
            let short = _claim_short_dir("deep-home\0tag", None).expect("claim under XDG");
            assert_eq!(
                Path::new(&short).parent().unwrap().to_string_lossy(),
                private.to_string_lossy()
            );
            let st = std::fs::symlink_metadata(&short).unwrap();
            use std::os::unix::fs::MetadataExt;
            assert_eq!(st.mode() & 0o777, 0o700);
        },
    );
}

#[cfg(windows)]
#[test]
fn runtime_root_is_none_without_getuid() {
    assert_eq!(private_user_runtime_dir(), None);
}

#[cfg(unix)]
#[test]
fn existing_short_dir_claimed_only_when_private_and_real() {
    let outer = tempfile::tempdir().unwrap();
    let ok = outer.path().join("hbh-ok");
    let loose = outer.path().join("hbh-loose");
    let target = outer.path().join("elsewhere");
    std::fs::create_dir(&ok).unwrap();
    std::fs::create_dir(&loose).unwrap();
    std::fs::create_dir(&target).unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&ok, std::fs::Permissions::from_mode(0o700)).unwrap();
    std::fs::set_permissions(&loose, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::os::unix::fs::symlink(&target, &outer.path().join("hbh-link")).unwrap();

    let fresh = outer.path().join("hbh-new");
    assert!(claim_private_dir(fresh.to_str().unwrap()));
    assert!(claim_private_dir(ok.to_str().unwrap()));
    assert!(!claim_private_dir(loose.to_str().unwrap()));
    assert!(!claim_private_dir(
        outer.path().join("hbh-link").to_str().unwrap()
    ));
}

#[test]
fn socket_safe_tmpdir_is_an_absolute_dir() {
    let root = socket_safe_tmpdir();
    assert!(Path::new(&root).is_absolute(), "{root}");
    assert!(!root.is_empty());
}

#[test]
fn current_target_is_none_without_a_daemon() {
    let dir = tempfile::tempdir().unwrap();
    let e = env(&[
        ("BH_RUNTIME_DIR", dir.path().to_str().unwrap()),
        ("BH_RUNTIME_DIR_SHARED", "1"),
        ("BU_NAME", "missing"),
    ]);
    assert_eq!(
        harness_current_target(&e, Duration::from_millis(200)),
        None
    );
}

#[cfg(unix)]
#[test]
fn current_target_returns_the_live_tab_and_rejects_empty() {
    use std::io::{Read, Write};
    use std::os::unix::net::UnixListener;

    fn drive(reply: &str) -> Option<String> {
        let dir = tempfile::tempdir().unwrap();
        let e = env(&[
            ("BH_RUNTIME_DIR", dir.path().to_str().unwrap()),
            ("BH_RUNTIME_DIR_SHARED", "1"),
            ("BU_NAME", "test"),
        ]);
        let sock = harness_pid_file(&e, ".sock");
        let listener = UnixListener::bind(&sock).unwrap();
        let reply = reply.to_string();
        let handle = std::thread::spawn(move || {
            let (mut conn, _) = listener.accept().unwrap();
            conn.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
            let mut buf = [0u8; 1024];
            let _ = conn.read(&mut buf);
            conn.write_all(reply.as_bytes()).unwrap();
        });
        let got = harness_current_target(&e, Duration::from_secs(2));
        handle.join().unwrap();
        got
    }

    assert_eq!(
        drive("{\"targetId\":\"ABC123\"}\n"),
        Some("ABC123".to_string())
    );
    assert_eq!(drive("{\"targetId\":\"\"}\n"), None);
    assert_eq!(drive("{}\n"), None);
    assert_eq!(drive("not-json\n"), None);
}
