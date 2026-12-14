//! Parity oracles for `terminal_backends/environment_processes.py` @ a6d60ed.
//!
//! Upstream contracts exercised by
//! `tests/terminal_backends/test_long_lived_processes.py` and
//! `tests/terminal_backends/test_long_lived_remote_stop.py`: the table and its
//! lock are one owned state, a reused name reaps the old record's children and
//! pipes, a failed respawn keeps that record, two names never mix streams, and
//! an exec-prefix backend records/stops the service inside the sandbox.
//!
//! Executable checks are deferred to CI (agent execution disabled, RULES §0.1).

use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use hermes_tools::environment_processes::{
    remote_spawn_argv, remote_stop_command, shell_quote, LongLivedProcessConfig,
    LongLivedProcessError, LongLivedProcesses,
};

fn words(items: &[&str]) -> Vec<String> {
    items.iter().map(|item| (*item).to_string()).collect()
}

fn pairs(items: &[(&str, &str)]) -> Vec<(String, String)> {
    items
        .iter()
        .map(|(key, value)| ((*key).to_string(), (*value).to_string()))
        .collect()
}

fn manager() -> LongLivedProcesses {
    LongLivedProcesses::new(LongLivedProcessConfig {
        env: pairs(&[("PATH", "/usr/bin:/bin")]),
        ..LongLivedProcessConfig::default()
    })
}

fn wait_until(mut check: impl FnMut() -> bool, limit: Duration) -> bool {
    let deadline = Instant::now() + limit;
    loop {
        if check() {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[cfg(unix)]
fn alive(pid: i32) -> bool {
    // SAFETY: signal 0 only probes existence; it does not signal the process.
    unsafe { libc::kill(pid, 0) == 0 }
}

#[test]
fn duplicate_running_name_is_refused_and_attach_shares_the_stream() {
    let env = manager();
    let first = env
        .start_process(
            "svc",
            &words(&["/bin/sh", "-c", "read line; echo one:$line"]),
            None,
        )
        .expect("start service");

    let err = env
        .start_process(
            "svc",
            &words(&["/bin/sh", "-c", "read line; echo two:$line"]),
            None,
        )
        .expect_err("a running name must be refused");
    assert!(matches!(err, LongLivedProcessError::AlreadyRunning(_)));

    let mut attached = env.attach_process("svc").expect("attach running name");
    assert_eq!(attached.process_ref.name, "svc");
    assert!(attached.process_ref.sandbox.is_empty());
    writeln!(attached.stdin, "hello").expect("write through attached pipe");

    let mut line = String::new();
    BufReader::new(first.stdout.clone())
        .read_line(&mut line)
        .expect("read through original pipe");
    assert_eq!(line, "one:hello\n");

    assert!(env.stop_process("svc"));
    assert!(env.attach_process("svc").is_none());
    assert!(!env.stop_process("svc"));
}

#[cfg(unix)]
#[test]
fn reused_name_reaps_the_old_records_children_and_pipes() {
    let dir = tempfile::tempdir().expect("temp dir");
    let pidfile = dir.path().join("child.pid");
    let script = format!(
        "sleep 60 & echo $! > {}; exit 0",
        shell_quote(&pidfile.to_string_lossy())
    );
    let env = manager();
    let old = env
        .start_process("svc", &words(&["/bin/sh", "-c", &script]), None)
        .expect("start leader");
    assert!(
        wait_until(
            || std::fs::read_to_string(&pidfile)
                .map(|text| !text.trim().is_empty())
                .unwrap_or(false),
            Duration::from_secs(10)
        ),
        "the leader never recorded its child"
    );
    let child: i32 = std::fs::read_to_string(&pidfile)
        .expect("read pidfile")
        .trim()
        .parse()
        .expect("decimal child pid");
    assert!(
        wait_until(|| old.poll().is_some(), Duration::from_secs(10)),
        "the leader never exited"
    );
    assert!(alive(child), "the child should still own the old group");

    let new = env
        .start_process("svc", &words(&["/bin/sleep", "5"]), None)
        .expect("reuse the exited name");
    assert!(
        wait_until(|| !alive(child), Duration::from_secs(10)),
        "reusing a name left the old record's child running"
    );

    env.stop_all_processes();
    assert!(new.poll().is_some());
    if alive(child) {
        // SAFETY: this is the pid this test started, checked above.
        unsafe {
            libc::kill(child, libc::SIGKILL);
        }
    }
}

#[cfg(unix)]
#[test]
fn a_failed_respawn_keeps_the_stale_record() {
    let env = manager();
    let old = env
        .start_process("svc", &words(&["/bin/true"]), None)
        .expect("start short-lived leader");
    assert!(
        wait_until(|| old.poll().is_some(), Duration::from_secs(10)),
        "the leader never exited"
    );
    assert!(env.tracked_names().iter().any(|name| name == "svc"));

    let err = env
        .start_process(
            "svc",
            &words(&["/nonexistent-hermes-review-executable"]),
            None,
        )
        .expect_err("a nonexistent executable must fail to spawn");
    assert!(matches!(err, LongLivedProcessError::Spawn { .. }));
    assert!(
        env.tracked_names().iter().any(|name| name == "svc"),
        "a failed spawn lost the stale record without reaping it"
    );

    env.stop_all_processes();
    assert!(env.tracked_names().is_empty());
}

#[test]
fn streams_of_two_names_never_mix() {
    let env = manager();
    let one = env
        .start_process(
            "one",
            &words(&["/bin/sh", "-c", "read line; echo one:$line"]),
            None,
        )
        .expect("start one");
    let two = env
        .start_process(
            "two",
            &words(&["/bin/sh", "-c", "read line; echo two:$line"]),
            None,
        )
        .expect("start two");

    let mut one_in = one.stdin.clone();
    let mut two_in = two.stdin.clone();
    writeln!(one_in, "x").expect("write one");
    writeln!(two_in, "y").expect("write two");

    let mut one_line = String::new();
    let mut two_line = String::new();
    BufReader::new(one.stdout.clone())
        .read_line(&mut one_line)
        .expect("read one");
    BufReader::new(two.stdout.clone())
        .read_line(&mut two_line)
        .expect("read two");
    assert_eq!(one_line, "one:x\n");
    assert_eq!(two_line, "two:y\n");

    env.stop_all_processes();
}

#[test]
fn child_env_is_applied_and_unlisted_host_env_is_not_inherited() {
    // Unique name: tests run in parallel and the local backend clears its env.
    std::env::set_var("HBB_LLP_UNLISTED_PROBE", "leaked");
    let env = manager();
    let stream = env
        .start_process(
            "svc",
            &words(&[
                "/bin/sh",
                "-c",
                "printf '%s:%s' \"$HERMES_LLP_PROBE\" \"$HBB_LLP_UNLISTED_PROBE\"",
            ]),
            Some(&pairs(&[("HERMES_LLP_PROBE", "a b'c")])),
        )
        .expect("start service with child env");

    let mut output = String::new();
    stream
        .stdout
        .clone()
        .read_to_string(&mut output)
        .expect("read service output");
    assert_eq!(output, "a b'c:");

    env.stop_all_processes();
    std::env::remove_var("HBB_LLP_UNLISTED_PROBE");
}

#[test]
fn stop_all_reaps_every_process_and_closes_its_pipes() {
    let env = manager();
    let one = env
        .start_process("one", &words(&["/bin/sleep", "30"]), None)
        .expect("start one");
    let two = env
        .start_process("two", &words(&["/bin/sleep", "30"]), None)
        .expect("start two");

    env.stop_all_processes();
    assert!(env.tracked_names().is_empty());
    assert!(env.attach_process("one").is_none());
    assert!(env.attach_process("two").is_none());
    assert!(one.stdin.clone().write_all(b"x").is_err());
    assert!(two.stdin.clone().write_all(b"x").is_err());
}

#[test]
fn exec_prefix_wrapper_records_pid_and_preserves_argv_words() {
    let prefix = words(&["/usr/bin/env"]);
    let pidfile = Path::new("/sandbox dir/hermes_llp_0123456789abcdef.pid");
    let argv = words(&["/bin/echo", "two words", "it's"]);
    let remote = remote_spawn_argv(
        &prefix,
        pidfile,
        &argv,
        &pairs(&[("HERMES_LLP_PROBE", "a b'c")]),
    );

    assert_eq!(remote[0], "/usr/bin/env");
    assert_eq!(remote[1], "bash");
    assert_eq!(remote[2], "-c");
    let script = &remote[3];
    assert!(script.contains("/proc/$$/stat"), "{script}");
    assert!(script.contains("exec \"$@\""), "{script}");
    assert!(script.contains("exec /bin/sh -c"), "{script}");
    assert!(script.contains(" sh /bin/echo "), "{script}");
    assert!(script.contains("'two words'"), "{script}");
    assert!(script.contains("'it'\\''s'"), "{script}");
    assert!(script.contains("export HERMES_LLP_PROBE='a b'\\''c';"), "{script}");
    assert!(
        script.contains("/sandbox dir/hermes_llp_0123456789abcdef.pid"),
        "{script}"
    );
}

#[test]
fn remote_stop_command_validates_pid_and_removes_pidfile() {
    let pidfile = Path::new("/sandbox dir/hermes_llp_0123456789abcdef.pid");
    let stop = remote_stop_command(pidfile);
    assert!(stop.starts_with("(set +e;"), "{stop}");
    assert!(stop.contains("case \"$p\" in \"\"|*[!0-9]*) p=;; esac;"), "{stop}");
    assert!(stop.contains("[ \"$p\" -gt 1 ]"), "{stop}");
    assert!(stop.contains("[ \"${20:-}\" = \"$t\" ]"), "{stop}");
    assert!(stop.contains("pkill -TERM -P $p"), "{stop}");
    assert!(stop.contains("kill -TERM $p"), "{stop}");
    assert!(stop.contains("rm -f \"$f\""), "{stop}");
    assert!(stop.contains("'/sandbox dir/hermes_llp_0123456789abcdef.pid'"), "{stop}");
}

#[cfg(unix)]
#[test]
fn a_prefixed_process_sends_the_stop_command_into_the_sandbox() {
    let executed = Arc::new(Mutex::new(Vec::<String>::new()));
    let recorded = Arc::clone(&executed);
    let env = LongLivedProcesses::new(LongLivedProcessConfig {
        env: pairs(&[("PATH", "/usr/bin:/bin")]),
        exec_prefix: Some(words(&["/usr/bin/env"])),
        remote_execute: Some(Arc::new(move |command| {
            recorded.lock().expect("record command").push(command.to_string());
            // A real sandbox-side channel: run the generated shell command on
            // this host and let it kill the service it recorded.
            let output = Command::new("/bin/sh")
                .arg("-c")
                .arg(command)
                .output()
                .map_err(|err| err.to_string())?;
            Ok(String::from_utf8_lossy(&output.stdout).into_owned())
        })),
        ..LongLivedProcessConfig::default()
    });

    let stream = env
        .start_process(
            "svc",
            &words(&["/bin/sh", "-c", "read line; echo prefixed:$line"]),
            None,
        )
        .expect("start service behind exec prefix");
    let mut service_in = stream.stdin.clone();
    writeln!(service_in, "ping").expect("write service stdin");
    let mut line = String::new();
    BufReader::new(stream.stdout.clone())
        .read_line(&mut line)
        .expect("read service stdout");
    assert_eq!(line, "prefixed:ping\n");

    assert!(env.stop_process("svc"));
    let commands = executed.lock().expect("read commands").clone();
    assert!(
        commands
            .iter()
            .any(|command| command.contains("hermes_llp_") && command.contains("kill -TERM")),
        "{commands:?}"
    );
}
