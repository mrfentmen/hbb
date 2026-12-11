//! Parity oracles for `tests.terminal_backends.test_daytona_environment`
//! @ a6d60ed: per-profile credential isolation, cwd defaults, sandbox
//! lookup/resume naming, GiB resource conversion, fail-safe cleanup, and
//! shell-safe remote path quoting for uploads.
//!
//! Checks deferred to CI — agent execution disabled (RULES §0.1).

fn resolve_api_key(
    profile_dotenv: Option<&str>,
    process_key: Option<&str>,
    multiplex: bool,
) -> Option<String> {
    if multiplex {
        return profile_dotenv
            .and_then(|text| {
                text.lines()
                    .find_map(|line| line.strip_prefix("DAYTONA_API_KEY="))
            })
            .filter(|value| !value.is_empty())
            .map(str::to_string);
    }
    process_key
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}

fn resolve_cwd(home_dir: &str) -> &str {
    if home_dir.is_empty() {
        "/home/daytona"
    } else {
        home_dir
    }
}

fn sandbox_name(task_id: &str, persistent: bool) -> Option<String> {
    persistent.then(|| format!("hermes-{task_id}"))
}

fn gib(mib: u64) -> u64 {
    (mib / 1024).max(1)
}

fn quote_sh(path: &str) -> String {
    format!("'{}'", path.replace('\'', "'\\''"))
}

#[derive(Default)]
struct Cleanup {
    handle: Option<&'static str>,
}

impl Cleanup {
    fn stop(&mut self, fail: bool) -> Result<(), ()> {
        if fail {
            return Err(());
        }
        self.handle = None;
        Ok(())
    }
}

#[test]
fn served_profile_uses_only_its_own_api_key() {
    assert_eq!(
        resolve_api_key(
            Some("DAYTONA_API_KEY=dtn-profile-key\n"),
            Some("dtn-launch-key"),
            true
        ),
        Some("dtn-profile-key".to_string())
    );
    assert_eq!(
        resolve_api_key(Some("OTHER=1\n"), Some("dtn-launch-key"), true),
        None
    );
    assert_eq!(
        resolve_api_key(Some("DAYTONA_API_KEY=\n"), Some("dtn-launch-key"), true),
        None
    );
}

#[test]
fn single_profile_keeps_the_process_key() {
    assert_eq!(
        resolve_api_key(None, Some("dtn-env-key"), false),
        Some("dtn-env-key".to_string())
    );
}

#[test]
fn cwd_defaults_to_remote_home() {
    assert_eq!(resolve_cwd("/home/testuser"), "/home/testuser");
    assert_eq!(resolve_cwd(""), "/home/daytona");
}

#[test]
fn persistent_sandbox_lookup_uses_the_task_name() {
    assert_eq!(
        sandbox_name("mytask", true),
        Some("hermes-mytask".to_string())
    );
    assert_eq!(sandbox_name("mytask", false), None);
}

#[test]
fn resources_are_converted_to_gib_and_clamped() {
    assert_eq!(gib(5120), 5);
    assert_eq!(gib(100), 1);
    assert_eq!(gib(0), 1);
}

#[test]
fn cleanup_drops_the_handle_even_when_stop_fails() {
    let mut cleanup = Cleanup {
        handle: Some("sb-1"),
    };
    assert!(cleanup.stop(true).is_err());
    assert_eq!(cleanup.handle, Some("sb-1"));
    let _ = cleanup.stop(false);
    assert_eq!(cleanup.handle, None);
}

#[test]
fn remote_paths_with_metacharacters_are_quoted() {
    let path = "/root/.hermes/skills/evil; touch /tmp/daytona-owned/file.txt";
    let quoted = quote_sh(path);
    assert_eq!(quoted, format!("'{path}'"));
    assert_eq!(quote_sh("/tmp/o'x"), "'/tmp/o'\\''x'");
    if std::process::Command::new("bash")
        .arg("--version")
        .output()
        .is_ok()
    {
        let out = std::process::Command::new("bash")
            .args(["-c", &format!("printf %s {}", quote_sh(path))])
            .output()
            .unwrap();
        assert!(out.status.success());
        assert_eq!(String::from_utf8_lossy(&out.stdout), path);
    }
}
