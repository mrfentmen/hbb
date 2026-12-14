//! Parity oracles for `terminal_backends/docker_ownership.py` @ a6d60ed, mirroring the
//! scenarios of `tests/terminal_backends/test_docker_ownership_handback.py` (233 LOC).
//!
//! Evidence tier: unit. A fake `docker` executable on a test-controlled path records the real
//! argv/stdin the port sends and returns upstream-shaped `info` / `inspect` / `find` answers.
//! Production code is the real module; the fake docker CLI lives only in this test binary.
//!
//! End-to-end scenarios are Linux-only, matching upstream `@pytest.mark.platforms("linux")`.
//! `src/lib.rs` is owned by OpenCode-2, so the module is included by path, as in
//! `parity_path_utils.rs`.

use std::env;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde_json::{json, Value};
use tempfile::TempDir;

// lib.rs is OpenCode-2's file; include the port directly instead of editing it.
#[path = "../src/docker_ownership.rs"]
mod docker_ownership;

use docker_ownership::{
    clear_chown_timeout_for_tests, clear_host_ids_for_tests, clear_remapping_cache_for_tests,
    hand_back_media_file, hand_back_sandbox_files, may_set_file_caps, record_path,
    reclaim_sandbox_files, runs_as_root, set_chown_timeout_for_tests, set_host_ids_for_tests,
    strip_sandbox_privileges, walk_argv, Bind, HANDBACK_RECORD,
};

const ROOT_OWNED: &[u8] = b"/root/.cache/x\0/workspace/out.txt\0";
const HOST_OWNED: &[u8] = b"/workspace/repo/HEAD\0";
const PLAIN: &str = "[name=apparmor name=seccomp,profile=builtin name=cgroupns]";

static ENV_LOCK: Mutex<()> = Mutex::new(());

// ── Platform-independent contracts ───────────────────────────────────────────

#[test]
fn walks_never_follow_symlinks_and_prune_nested_mounts() {
    let mounts = [
        Bind {
            source: PathBuf::from("/sandboxes/docker/task/home"),
            destination: "/root".into(),
        },
        Bind {
            source: PathBuf::from("/sandboxes/docker/task/workspace"),
            destination: "/workspace".into(),
        },
    ];
    let points = vec![
        "/root".into(),
        "/workspace".into(),
        "/workspace/shared".into(),
        "/root/.hermes/skills".into(),
    ];
    let argv = walk_argv(&mounts, &points, &["-print0".into()]);
    assert_eq!(
        &argv[..5],
        &[
            "/usr/bin/find".to_string(),
            "-P".into(),
            "/root".into(),
            "/workspace".into(),
            "-xdev".into(),
        ]
    );
    assert!(argv.iter().any(|a| a == "-prune"));
    let pruned: Vec<&str> = argv
        .windows(2)
        .filter(|w| w[0] == "-path")
        .map(|w| w[1].as_str())
        .collect();
    assert_eq!(
        pruned,
        vec!["/root/.hermes/skills", "/workspace/shared"],
        "sorted, deduplicated nested mounts"
    );
    assert_eq!(argv.last().unwrap(), "-print0");
}

#[test]
fn glob_characters_in_nested_mount_paths_are_escaped() {
    let mounts = [Bind {
        source: PathBuf::from("/sandboxes/docker/task/home"),
        destination: "/root".into(),
    }];
    let argv = walk_argv(&mounts, &["/root".into(), "/root/skills[1]?*\\x".into()], &[]);
    assert!(argv.iter().any(|a| a == "/root/skills\\[1\\]\\?\\*\\\\x"));
}

#[test]
fn container_user_gates_root_paths() {
    for user in [None, Some(""), Some("root"), Some("0"), Some("0:1000")] {
        let mut info = json!({});
        if let Some(user) = user {
            info["Config"] = json!({ "User": user });
        }
        assert!(runs_as_root(&info), "user {user:?} is root");
    }
    for user in ["1000", "1000:1000", "docker"] {
        let info = json!({ "Config": { "User": user } });
        assert!(!runs_as_root(&info), "user {user} is not root");
    }
}

#[test]
fn only_setfcap_or_privileged_containers_can_write_file_caps() {
    for info in [
        json!({ "HostConfig": { "Privileged": true } }),
        json!({ "HostConfig": { "CapAdd": ["SETFCAP"] } }),
        json!({ "HostConfig": { "CapAdd": ["cap_setfcap"] } }),
        json!({ "HostConfig": { "CapAdd": ["ALL"] } }),
    ] {
        assert!(may_set_file_caps(&info), "{info}");
    }
    for info in [
        json!({}),
        json!({ "HostConfig": { "CapAdd": ["CHOWN", "DAC_OVERRIDE"] } }),
        json!({ "HostConfig": { "Privileged": false } }),
    ] {
        assert!(!may_set_file_caps(&info), "{info}");
    }
}

#[test]
fn record_lives_next_to_the_sandbox_dirs() {
    assert_eq!(record_path(&[]), None);
    let mounts = [Bind {
        source: PathBuf::from("/sandboxes/docker/task/home"),
        destination: "/root".into(),
    }];
    assert_eq!(
        record_path(&mounts),
        Some(PathBuf::from("/sandboxes/docker/task").join(HANDBACK_RECORD))
    );
}

// ── Fake docker CLI (test double) ────────────────────────────────────────────

#[cfg(target_os = "linux")]
const FAKE_DOCKER: &str = r#"#!/bin/sh
log="$PARITY_DOCKER_LOG"
if [ -n "$log" ]; then
  for a in "$@"; do printf '%s\t' "$a" >> "$log"; done
  printf '\n' >> "$log"
fi
if [ -n "$PARITY_DOCKER_STDIN_LOG" ]; then cat >> "$PARITY_DOCKER_STDIN_LOG"; fi
sub="$1"
case "$sub" in
  info) printf '%s' "$PARITY_DOCKER_SECURITY"; exit 0 ;;
  inspect) printf '%s' "$PARITY_DOCKER_INSPECT"; exit 0 ;;
  ps) printf '%s\n' "$PARITY_DOCKER_CID"; exit 0 ;;
  rm) exit 0 ;;
esac
joined="$*"
case "$joined" in
  *"/usr/bin/xargs"*)
    if [ "$PARITY_DOCKER_FAIL" = "chown-timeout" ]; then exec sleep 3; fi
    if [ "$PARITY_DOCKER_FAIL" = "chown" ]; then exit 1; fi
    exit 0 ;;
  *"/usr/bin/find"*)
    if [ "$PARITY_DOCKER_FAIL" = "find" ]; then exit 1; fi
    if [ "$PARITY_DOCKER_FAIL" = "chown-timeout" ] && [ "$sub" = "run" ]; then sleep 3; fi
    user=""
    prev=""
    for a in "$@"; do
      if [ "$prev" = "-user" ]; then user="$a"; fi
      prev="$a"
    done
    case "$joined" in
      *"-maxdepth 0"*) printf '%s\0' "$PARITY_MEDIA_INNER" ;;
      *)
        if [ "$user" = "0" ]; then
          printf '/root/.cache/x\0/workspace/out.txt\0'
        else
          printf '/workspace/repo/HEAD\0'
        fi ;;
    esac
    exit 0 ;;
esac
if [ "$PARITY_DOCKER_FAIL" = "strip" ]; then
  case "$joined" in *--mount*) exit 1 ;; esac
fi
case "$joined" in *chmod*ug-s*) exit 0 ;; esac
exit 0
"#;

#[cfg(target_os = "linux")]
struct FakeDocker {
    _dir: TempDir,
    exe: PathBuf,
    log: PathBuf,
    stdin_log: PathBuf,
}

#[cfg(target_os = "linux")]
impl FakeDocker {
    fn new() -> Self {
        let dir = TempDir::new().expect("tempdir");
        let exe = dir.path().join("docker");
        fs::write(&exe, FAKE_DOCKER).expect("write fake docker");
        let mut perms = fs::metadata(&exe).expect("meta").permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&exe, perms).expect("chmod fake docker");
        FakeDocker {
            _dir: dir,
            exe,
            log: dir.path().join("calls.log"),
            stdin_log: dir.path().join("stdin.log"),
        }
    }

    fn exe(&self) -> String {
        self.exe.to_string_lossy().into_owned()
    }

    fn calls(&self) -> Vec<Vec<String>> {
        fs::read_to_string(&self.log)
            .unwrap_or_default()
            .lines()
            .map(|line| {
                line.split('\t')
                    .filter(|arg| !arg.is_empty())
                    .map(str::to_string)
                    .collect()
            })
            .collect()
    }

    fn stdin(&self) -> Vec<u8> {
        fs::read(&self.stdin_log).unwrap_or_default()
    }
}

#[cfg(target_os = "linux")]
struct EnvGuard(Vec<(&'static str, Option<OsString>)>);

#[cfg(target_os = "linux")]
impl EnvGuard {
    fn apply(items: Vec<(&'static str, Option<OsString>)>) -> Self {
        let mut saved = Vec::with_capacity(items.len());
        for (key, value) in items {
            saved.push((key, env::var_os(key)));
            match value {
                Some(value) => unsafe { env::set_var(key, value) },
                None => unsafe { env::remove_var(key) },
            }
        }
        EnvGuard(saved)
    }
}

#[cfg(target_os = "linux")]
impl Drop for EnvGuard {
    fn drop(&mut self) {
        for (key, value) in &self.0 {
            match value {
                Some(value) => unsafe { env::set_var(key, value) },
                None => unsafe { env::remove_var(key) },
            }
        }
    }
}

#[cfg(target_os = "linux")]
fn os(path: &Path) -> OsString {
    path.as_os_str().to_os_string()
}

#[cfg(target_os = "linux")]
#[allow(clippy::too_many_arguments)]
fn configure(
    fake: &FakeDocker,
    hermes_home: &Path,
    sandbox_dir: Option<&Path>,
    security: &str,
    inspect: &Value,
    fail: &str,
    media_inner: &str,
) -> EnvGuard {
    EnvGuard::apply(vec![
        ("HERMES_HOME", Some(os(hermes_home))),
        ("TERMINAL_SANDBOX_DIR", sandbox_dir.map(os)),
        ("PARITY_DOCKER_LOG", Some(os(&fake.log))),
        ("PARITY_DOCKER_STDIN_LOG", Some(os(&fake.stdin_log))),
        ("PARITY_DOCKER_SECURITY", Some(OsString::from(security))),
        ("PARITY_DOCKER_INSPECT", Some(OsString::from(inspect.to_string()))),
        ("PARITY_DOCKER_CID", Some(OsString::from("fake-cid"))),
        ("PARITY_DOCKER_FAIL", Some(OsString::from(fail))),
        ("PARITY_MEDIA_INNER", Some(OsString::from(media_inner))),
    ])
}

#[cfg(target_os = "linux")]
struct TestSeams;

#[cfg(target_os = "linux")]
impl TestSeams {
    fn new(uid: u32, gid: u32, timeout_ms: u64) -> Self {
        clear_remapping_cache_for_tests();
        set_host_ids_for_tests(uid, gid);
        set_chown_timeout_for_tests(timeout_ms);
        TestSeams
    }
}

#[cfg(target_os = "linux")]
impl Drop for TestSeams {
    fn drop(&mut self) {
        clear_host_ids_for_tests();
        clear_chown_timeout_for_tests();
        clear_remapping_cache_for_tests();
    }
}

#[cfg(target_os = "linux")]
struct Sandbox {
    _dir: TempDir,
    root: PathBuf,
    task: PathBuf,
    home: PathBuf,
    workspace: PathBuf,
    skills: PathBuf,
    shared: PathBuf,
    decoy: PathBuf,
}

#[cfg(target_os = "linux")]
impl Sandbox {
    fn new() -> Self {
        let dir = TempDir::new().expect("tempdir");
        let task = dir.path().join("sandboxes/docker/task");
        let home = task.join("home");
        let workspace = task.join("workspace");
        let skills = dir.path().join("skills/hermes");
        let shared = dir.path().join("shared");
        let decoy = dir.path().join("outside/a/decoy");
        for path in [&home, &workspace, &skills, &shared, &decoy] {
            fs::create_dir_all(path).expect("sandbox dir");
        }
        let real = |p: &Path| fs::canonicalize(p).expect("realpath");
        Sandbox {
            _dir: dir,
            root: real(&dir.path().join("sandboxes")),
            task: real(&task),
            home: real(&home),
            workspace: real(&workspace),
            skills: real(&skills),
            shared: real(&shared),
            decoy: real(&decoy),
        }
    }

    fn binds(&self) -> Vec<Bind> {
        vec![
            Bind {
                source: self.home.clone(),
                destination: "/root".into(),
            },
            Bind {
                source: self.workspace.clone(),
                destination: "/workspace".into(),
            },
        ]
    }

    fn inspect(&self, user: &str, caps: &[&str], privileged: bool, label_widening: bool) -> Value {
        let mut mounts = json!([
            { "Type": "bind", "Source": self.home, "Destination": "/root" },
            { "Type": "bind", "Source": self.workspace, "Destination": "/workspace" },
            { "Type": "bind", "Source": self.skills, "Destination": "/root/.hermes/skills" },
            { "Type": "bind", "Source": self.shared, "Destination": "/workspace/shared" }
        ]);
        if label_widening {
            mounts.as_array_mut().unwrap().push(json!({
                "Type": "bind", "Source": self.decoy, "Destination": "/workspace"
            }));
        }
        json!([{
            "Config": { "User": user, "Labels": { "hermes-sandbox": self.decoy } },
            "HostConfig": { "CapAdd": caps, "Privileged": privileged },
            "Image": "sha256:img",
            "Mounts": mounts
        }])
    }
}

#[cfg(target_os = "linux")]
fn position(calls: &[Vec<String>], needle: &str) -> Option<usize> {
    calls.iter().position(|call| call.iter().any(|arg| arg == needle))
}

#[cfg(target_os = "linux")]
fn assert_strip(call: &[String], sandbox: &Path, caps: bool) {
    let mounts: Vec<&str> = call
        .iter()
        .enumerate()
        .filter_map(|(i, arg)| {
            if arg == "--mount" {
                call.get(i + 1).map(String::as_str)
            } else {
                None
            }
        })
        .collect();
    let expected = vec![
        format!("type=bind,src={}/home,dst=/root", sandbox.display()),
        format!("type=bind,src={}/workspace,dst=/workspace", sandbox.display()),
    ];
    assert_eq!(
        mounts,
        expected.iter().map(String::as_str).collect::<Vec<_>>(),
        "only the creator's existing sandbox dirs are mounted"
    );
    assert!(!call.iter().any(|a| a == "--volumes-from" || a == "-v"));
    assert!(call.windows(2).any(|w| w[0] == "--cap-drop" && w[1] == "ALL"));
    assert!(call.iter().any(|a| a == "no-new-privileges"));
    assert!(call.windows(2).any(|w| w[0] == "--pids-limit" && w[1] == "64"));
    let image = call.iter().position(|a| a == "sha256:img").unwrap();
    let tail = &call[image + 1..];
    if caps {
        assert_eq!(tail[0], "/bin/sh");
        assert_eq!(tail[1], "-c");
        assert!(tail[2].contains("chown -h \"$u\""));
        assert!(!tail.iter().any(|a| a == "-perm"));
    } else {
        assert_eq!(tail.first().map(String::as_str), Some("find"));
        assert_eq!(
            &tail[tail.len() - 9..],
            &[
                "-type".to_string(),
                "f".into(),
                "-perm".into(),
                "/6000".into(),
                "-exec".into(),
                "chmod".into(),
                "ug-s".into(),
                "{}".into(),
                "+".into(),
            ]
        );
    }
}

// ── End-to-end scenarios ─────────────────────────────────────────────────────

#[cfg(target_os = "linux")]
#[test]
fn root_teardown_records_then_chowns_then_strips_before_removal() {
    let _lock = ENV_LOCK.lock().unwrap();
    let sandbox = Sandbox::new();
    let fake = FakeDocker::new();
    let info = sandbox.inspect("", &[], false, false);
    let _env = configure(
        &fake,
        &sandbox.task.parent().unwrap().parent().unwrap().join("root-home"),
        Some(&sandbox.root),
        PLAIN,
        &info,
        "",
        "",
    );
    let _seams = TestSeams::new(1000, 1000, 10_000);

    hand_back_sandbox_files(&fake.exe(), "fake-cid", &sandbox.binds());

    let record = fs::read(sandbox.task.join(HANDBACK_RECORD)).expect("handback record");
    assert_eq!(record, ROOT_OWNED);
    let calls = fake.calls();
    let walk = position(&calls, "/usr/bin/find").expect("root walk");
    let chown = position(&calls, "/usr/bin/xargs").expect("chown");
    let strip = position(&calls, "--mount").expect("strip");
    assert!(walk < chown && chown < strip, "order: {calls:?}");

    let walk_call = &calls[walk];
    let xdev = position(walk_call, "-xdev").unwrap();
    assert_eq!(
        &walk_call[position(walk_call, "/usr/bin/find").unwrap() + 1..xdev],
        &["-P".to_string(), "/root".into(), "/workspace".into()]
    );
    assert!(!walk_call.iter().any(|a| a == "-L"));
    assert!(walk_call.join(" ").ends_with("( -type f -o -type d -o -type l ) -user 0 -print0"));
    let pruned: Vec<&str> = walk_call
        .windows(2)
        .filter(|w| w[0] == "-path")
        .map(|w| w[1].as_str())
        .collect();
    assert!(
        pruned.contains(&"/root/.hermes/skills") && pruned.contains(&"/workspace/shared"),
        "docker_volumes and extra-args binds are pruned: {pruned:?}"
    );
    let image = position(walk_call, "sha256:img").unwrap();
    let prefix = walk_call[..image].join(" ");
    assert!(prefix.contains("--cap-drop ALL") && prefix.contains("no-new-privileges"));
    assert!(prefix.contains("-e PATH=/usr/sbin:/usr/bin:/sbin:/bin -e LD_PRELOAD="));
    assert!(!walk_call.iter().any(|a| a == "MKNOD"));

    let chown_call = &calls[chown];
    assert_eq!(
        chown_call[position(chown_call, "--volumes-from").unwrap() + 1],
        "fake-cid"
    );
    assert!(chown_call.windows(2).any(|w| w[0] == "-h" && w[1] == "1000:1000"));
    assert_eq!(
        &chown_call[position(chown_call, "sha256:img").unwrap() + 1..],
        &["/usr/bin/xargs".to_string()]
    );
    assert_eq!(fake.stdin(), ROOT_OWNED.to_vec(), "paths recorded before chown");

    assert_strip(&calls[strip], &sandbox.task, false);
}

#[cfg(target_os = "linux")]
#[test]
fn setfcap_and_privileged_containers_rechown_each_file_to_its_own_uid() {
    let _lock = ENV_LOCK.lock().unwrap();
    for (caps, privileged) in [
        (vec!["SETFCAP"], false),
        (vec!["cap_setfcap"], false),
        (vec!["ALL"], false),
        (vec![], true),
    ] {
        let sandbox = Sandbox::new();
        let fake = FakeDocker::new();
        let info = sandbox.inspect("", &caps, privileged, false);
        let _env = configure(&fake, &sandbox.root, Some(&sandbox.root), PLAIN, &info, "", "");
        let _seams = TestSeams::new(1000, 1000, 10_000);
        strip_sandbox_privileges(&fake.exe(), "fake-cid", Some(&info));
        let calls = fake.calls();
        let strip = position(&calls, "--mount").expect("strip");
        assert!(!calls.iter().any(|c| c.iter().any(|a| a == "/usr/bin/xargs")));
        assert_strip(&calls[strip], &sandbox.task, true);
    }
}

#[cfg(target_os = "linux")]
#[test]
fn host_user_extra_user_and_remapped_daemons_skip_handback() {
    let _lock = ENV_LOCK.lock().unwrap();
    for (user, security) in [
        ("1000:1000", PLAIN),
        ("", "[name=seccomp,profile=builtin name=rootless name=cgroupns]"),
        ("", "[name=apparmor name=userns]"),
        ("", ""),
    ] {
        let sandbox = Sandbox::new();
        let fake = FakeDocker::new();
        let info = sandbox.inspect(user, &[], false, false);
        let _env = configure(
            &fake,
            &sandbox.root,
            Some(&sandbox.root),
            security,
            &info,
            "",
            "",
        );
        let _seams = TestSeams::new(1000, 1000, 10_000);
        hand_back_sandbox_files(&fake.exe(), "fake-cid", &sandbox.binds());
        let calls = fake.calls();
        assert!(
            !calls.iter().any(|c| c.iter().any(|a| a == "/usr/bin/xargs")),
            "no handback chown: {calls:?}"
        );
        assert!(!calls.iter().any(|c| c.iter().any(|a| a == "--mount")));
        assert!(!sandbox.task.join(HANDBACK_RECORD).exists());
    }
}

#[cfg(target_os = "linux")]
#[test]
fn reclaim_returns_only_recorded_paths_still_found_to_root() {
    let _lock = ENV_LOCK.lock().unwrap();
    let sandbox = Sandbox::new();
    let record = sandbox.task.join(HANDBACK_RECORD);
    fs::write(&record, [HOST_OWNED, b"/workspace/link/escaped\0"].concat()).unwrap();
    let fake = FakeDocker::new();
    let info = sandbox.inspect("", &[], false, false);
    let _env = configure(&fake, &sandbox.root, Some(&sandbox.root), PLAIN, &info, "", "");
    let _seams = TestSeams::new(1000, 1000, 10_000);

    reclaim_sandbox_files(&fake.exe(), "fake-cid", &sandbox.binds());

    assert!(!record.exists(), "record dropped after successful reclaim");
    let calls = fake.calls();
    let chown = position(&calls, "/usr/bin/xargs").expect("reclaim chown");
    assert!(calls[chown].windows(2).any(|w| w[0] == "-h" && w[1] == "0:0"));
    assert_eq!(
        fake.stdin(),
        HOST_OWNED.to_vec(),
        "symlink-escaped path never chowned"
    );
    let walk = &calls[position(&calls, "/usr/bin/find").unwrap()];
    assert!(walk.windows(2).any(|w| w[0] == "-user" && w[1] == "1000"));
    let image = position(walk, "sha256:img").unwrap();
    assert!(walk[..image].join(" ").contains("PATH=/usr/sbin:/usr/bin:/sbin:/bin"));
}

#[cfg(target_os = "linux")]
#[test]
fn non_root_container_reclaim_keeps_handed_back_owner() {
    let _lock = ENV_LOCK.lock().unwrap();
    let sandbox = Sandbox::new();
    let record = sandbox.task.join(HANDBACK_RECORD);
    fs::write(&record, HOST_OWNED).unwrap();
    let fake = FakeDocker::new();
    let info = sandbox.inspect("1000:1000", &[], false, false);
    let _env = configure(&fake, &sandbox.root, Some(&sandbox.root), PLAIN, &info, "", "");
    let _seams = TestSeams::new(1000, 1000, 10_000);

    reclaim_sandbox_files(&fake.exe(), "fake-cid", &sandbox.binds());

    assert!(!record.exists());
    assert!(!fake.calls().iter().any(|c| c.iter().any(|a| a == "/usr/bin/xargs")));
}

#[cfg(target_os = "linux")]
#[test]
fn failed_reclaim_keeps_record_until_a_retry_succeeds() {
    let _lock = ENV_LOCK.lock().unwrap();
    for fail in ["find", "chown"] {
        let sandbox = Sandbox::new();
        let record = sandbox.task.join(HANDBACK_RECORD);
        fs::write(&record, HOST_OWNED).unwrap();
        let info = sandbox.inspect("", &[], false, false);
        {
            let fake = FakeDocker::new();
            let _env = configure(
                &fake,
                &sandbox.root,
                Some(&sandbox.root),
                PLAIN,
                &info,
                fail,
                "",
            );
            let _seams = TestSeams::new(1000, 1000, 10_000);
            reclaim_sandbox_files(&fake.exe(), "fake-cid", &sandbox.binds());
            assert!(record.exists(), "failed {fail} keeps the record");
        }
        let retry = FakeDocker::new();
        let _env = configure(
            &retry,
            &sandbox.root,
            Some(&sandbox.root),
            PLAIN,
            &info,
            "",
            "",
        );
        let _seams = TestSeams::new(1000, 1000, 10_000);
        reclaim_sandbox_files(&retry.exe(), "fake-cid", &sandbox.binds());
        assert!(!record.exists(), "retry after {fail} succeeds");
        assert!(retry.calls().iter().any(|c| c.iter().any(|a| a == "/usr/bin/xargs")));
    }
}

#[cfg(target_os = "linux")]
#[test]
fn media_handback_records_one_inner_file_and_refuses_nested_mounts() {
    let _lock = ENV_LOCK.lock().unwrap();
    let sandbox = Sandbox::new();
    let fake = FakeDocker::new();
    let info = sandbox.inspect("", &[], false, false);
    let _env = configure(
        &fake,
        &sandbox.root,
        Some(&sandbox.root),
        PLAIN,
        &info,
        "",
        "/workspace/out.txt",
    );
    let _seams = TestSeams::new(1000, 1000, 10_000);

    assert!(hand_back_media_file(&fake.exe(), &sandbox.workspace.join("out.txt")));
    assert_eq!(
        fs::read(sandbox.task.join(HANDBACK_RECORD)).unwrap(),
        b"/workspace/out.txt\0".to_vec()
    );
    let calls = fake.calls();
    let chown = &calls[position(&calls, "/usr/bin/find").expect("media find")];
    assert!(chown.windows(2).any(|w| w[0] == "-maxdepth" && w[1] == "0"));
    assert!(chown.windows(2).any(|w| w[0] == "-h" && w[1] == "1000:1000"));
    assert_eq!(calls[0][0], "ps");

    let nested = FakeDocker::new();
    let _nested_env = configure(&nested, &sandbox.root, Some(&sandbox.root), PLAIN, &info, "", "");
    let _nested_seams = TestSeams::new(1000, 1000, 10_000);
    assert!(!hand_back_media_file(&nested.exe(), &sandbox.shared.join("secret")));
    assert!(!sandbox.root.join(HANDBACK_RECORD).exists());
}

#[cfg(target_os = "linux")]
#[test]
fn timeout_removes_named_throwaway_but_still_records_and_strips() {
    let _lock = ENV_LOCK.lock().unwrap();
    let sandbox = Sandbox::new();
    let fake = FakeDocker::new();
    let info = sandbox.inspect("", &[], false, false);
    let _env = configure(
        &fake,
        &sandbox.root,
        Some(&sandbox.root),
        PLAIN,
        &info,
        "chown-timeout",
        "",
    );
    let _seams = TestSeams::new(1000, 1000, 250);

    hand_back_sandbox_files(&fake.exe(), "fake-cid", &sandbox.binds());

    assert_eq!(
        fs::read(sandbox.task.join(HANDBACK_RECORD)).unwrap(),
        ROOT_OWNED
    );
    let calls = fake.calls();
    let chown = &calls[position(&calls, "/usr/bin/xargs").expect("chown")];
    let name = &chown[position(chown, "--name").unwrap() + 1];
    assert!(name.starts_with("hermes-handback-fake-cid-"));
    assert!(calls.iter().any(|c| c.len() == 3 && c[0] == "rm" && c[1] == "-f" && c[2] == *name));
    assert!(position(&calls, "--mount").is_some(), "strip is never skipped");
}
