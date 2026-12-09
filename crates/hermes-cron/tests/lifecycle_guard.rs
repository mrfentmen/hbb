//! Rust parity coverage for the pinned `cron/lifecycle_guard` module.
//!
//! The cases are transcribed from `tests/cron/test_lifecycle_guard_*.py`,
//! `tests/hermes_cli/test_gateway_restart_loop.py` and
//! `tests/tools/test_gateway_self_pid_kill_guard.py` at upstream `a6d60ed`.
//! Executable verification is deferred to CI (RULES §0.1).

use std::cell::RefCell;
use std::fs;
use std::path::Path;
use std::rc::Rc;

use hermes_cron::lifecycle_guard::{
    check_gateway_lifecycle, contains_gateway_lifecycle_command,
    contains_gateway_lifecycle_command_or_referenced_script, lifecycle_scan_root_within_budget,
    lifecycle_scan_root_within_budget_with_limits, scan_gateway_lifecycle_with_limits, ScanLimits,
};
use tempfile::TempDir;

fn scan(command: &str, cwd: &Path) -> bool {
    contains_gateway_lifecycle_command_or_referenced_script(command, Some(cwd), None, None)
}

fn write(path: &Path, body: &str) {
    fs::write(path, body).expect("write fixture");
}

#[test]
fn direct_command_shapes_block_and_prose_passes() {
    let blocked = [
        "hermes gateway restart",
        "hermes gateway restart; echo done",
        "true;hermes gateway restart",
        "echo $(hermes gateway restart)",
        "echo `hermes gateway restart`",
        "hermes.exe gateway restart",
        "hermes.cmd gateway stop",
        r#""C:\Program Files\hermes.exe" gateway restart"#,
        "launchctl kickstart -k gui/501/ai.hermes.gateway",
        "launchctl unload ~/Library/LaunchAgents/ai.hermes.gateway.plist",
        "launchctl submit -l ai.hermes.gateway -- /bin/sh restart.sh",
        "launchctl bootstrap gui/501 ~/Library/LaunchAgents/ai.hermes.gateway.plist",
        "launchctl bootout gui/501/ai.hermes.gateway",
        "systemctl --user restart hermes-gateway",
        "systemctl stop hermes-gateway.service",
        "taskkill /F /IM hermes-gateway.exe",
        "Stop-Process -Name hermes-gateway -Force",
        "launchctl kick\"start\" -k gui/501/ai.hermes.gateway",
        "launchctl boot\"out\" gui/501/ai.hermes.gateway",
        "systemctl re\"start\" hermes-gateway",
        "hermes gateway re\"start\"",
        "subprocess.run([\"launchctl\", \"bootout\", \"gui/501/ai.hermes.gateway\"])",
        "subprocess.run([\"hermes\", \"gateway\", \"restart\"])",
        "os.system(\"launchctl kickstart -k gui/501/ai.hermes.gateway\")",
        "bash <<EOF\nhermes gateway restart\nEOF",
        "cat > /tmp/x <<EOF\nhermes gateway restart\nEOF",
    ];
    for command in blocked {
        assert!(
            contains_gateway_lifecycle_command(command, None),
            "should block: {command}"
        );
    }

    let allowed = [
        "restart the server application",
        "hermes cron list",
        "hermes gateway start",
        "hermes gateway start --all",
        "launchctl unload ai.hermes.update-checker.plist",
        "launchctl restart ai.hermes.daemon",
        "launchctl submit -l com.example.backup -- /bin/sh backup.sh",
        "systemctl restart hermes-meta.service",
        "Summarize the API gateway logs and report any restart events from last night",
        "echo after the hermes gateway restarted cleanly",
        "the hermes gateway stopped responding, please investigate",
        "hermes skill view gateway-notes && echo hermes gateway docs",
        "cat '/docs/hermes gateway restart-notes.md'",
        "less /home/user/notes/hermes gateway restart runbook.txt",
        "echo \"restart the payment gateway\"",
        "launchctl kick\"start\" -k gui/501/ai.hermes.update-checker",
        "systemctl re\"start\" hermes-meta.service",
        "Summarize how the API gateway handles a restart after rate limiting",
        "print(\"checking gateway restart docs\")",
        "data = [\"hermes\", \"notes\"]  # unrelated list",
        "cat > /tmp/runbook.md <<'EOF'\nIf the box is wedged, run: hermes gateway restart\nEOF",
    ];
    for command in allowed {
        assert!(
            !contains_gateway_lifecycle_command(command, None),
            "should allow: {command}"
        );
    }
}

#[test]
fn continuation_and_split_label_shapes_are_covered() {
    let continued = "launchctl submit \\\n  -l ai.hermes.gateway -- /bin/sh restart.sh";
    assert!(contains_gateway_lifecycle_command(continued, None));

    let split = "uid=$(id -u); for item in 'ai.hermes.gateway:/a.plist'; do \
                 label=${item%%:*}; launchctl bootout \"gui/$uid/$label\"; done";
    assert!(contains_gateway_lifecycle_command(split, None));

    let unrelated = "this restarts the payment gateway\nunrelated hermes note on the next line";
    assert!(!contains_gateway_lifecycle_command(unrelated, None));

    let unbalanced = "echo \"unbalanced\nhermes gateway restart";
    assert!(contains_gateway_lifecycle_command(unbalanced, None));
}

#[test]
fn profile_flag_targets_only_the_running_profile() {
    for command in [
        "hermes -p zeus gateway stop",
        "hermes -p zeus gateway restart",
        "hermes --profile zeus gateway restart",
        "hermes --profile=zeus gateway stop",
        "hermes -v -p zeus gateway restart",
        "hermes -p zeus -v gateway restart",
        "hermes -p 'zeus' gateway restart",
        "hermes --profile \"zeus\" gateway stop",
    ] {
        assert!(
            contains_gateway_lifecycle_command(command, Some("zeus")),
            "should block self-target: {command}"
        );
        assert!(!contains_gateway_lifecycle_command(command, Some("venus")));
    }
    for command in [
        "hermes -p zeus gateway start",
        "hermes -p venus gateway restart",
        "hermes -p zeus gateway status",
    ] {
        assert!(!contains_gateway_lifecycle_command(command, Some("zeus")));
    }
    assert!(!contains_gateway_lifecycle_command(
        "hermes -p zeus gateway restart",
        None
    ));
    assert!(contains_gateway_lifecycle_command(
        "hermes gateway restart",
        None
    ));
}

#[test]
fn interpreter_image_killers_are_blocked_but_other_targets_are_not() {
    let blocked = [
        "taskkill /F /IM python.exe",
        "taskkill.exe /T /IM pythonw.exe",
        "taskkill /F /FI \"IMAGENAME eq python.exe\"",
        "task\"kill\" /I\"M\" \"python.exe\" /F",
        "subprocess.run([\"taskkill\", \"/IM\", \"python.exe\", \"/F\"])",
        "Stop-Process -Name python -Force",
        "Stop-Process -ProcessName python3.12",
        "Get-Process python | Stop-Process -Force",
        "pkill python",
        "pkill -9 python3",
        "pkill -f python",
        "pkill -f \"python -m hermes_cli.main\"",
        "pkill -f hermes_cli",
        "killall -9 python3.12",
        "sudo pkill -9 python3",
        "pgrep python | xargs kill -9",
        "kill $(pidof python3)",
    ];
    for command in blocked {
        assert!(
            contains_gateway_lifecycle_command(command, None),
            "should block: {command}"
        );
    }

    let allowed = [
        "taskkill /F /IM agent-browser.exe /T",
        "taskkill /F /IM notepad.exe",
        "Stop-Process -Name chrome",
        "killall node",
        "taskkill /F /PID 46544",
        "kill -9 46544",
        "Stop-Process -Id 46544",
        "pkill -u alice chrome",
        "pkill -t pts/1 vim",
        "pkill -f 'python mt_add_paused.py --go'",
        "pkill -f 'hermes-polis/run.sh'",
        "pkill -f my_hermes_bot.py",
        "pgrep python",
        "hermes.exe gateway start",
        "python -m pytest tests/ -k kill",
        "skill python",
    ];
    for command in allowed {
        assert!(
            !contains_gateway_lifecycle_command(command, None),
            "should allow: {command}"
        );
    }
}

#[test]
fn data_sink_arguments_are_exempt_but_execution_is_not() {
    let dir = TempDir::new().expect("temp dir");
    let allowed = [
        "grep -r 'systemctl restart hermes-gateway' .",
        "grep -rn 'hermes gateway restart' ./logs",
        "rg 'hermes gateway restart' ../archive",
        "sqlite3 ./stats.db \"SELECT restart_reason FROM hermes_gateway_restarts\"",
        "psql -c \"SELECT * FROM events WHERE cmd = 'systemctl stop hermes-gateway'\"",
        "journalctl -u hermes-gateway --grep 'systemctl restart hermes-gateway'",
    ];
    for command in allowed {
        assert!(!scan(command, dir.path()), "should allow: {command}");
    }
    let blocked = [
        "sqlite3 db \".shell hermes gateway restart\"",
        "psql -c \"\\! systemctl restart hermes-gateway\"",
        "grep -r 'hermes gateway restart' . | sh",
        "grep -r 'x' . ; hermes gateway restart",
        "rg 'x' ./logs | xargs systemctl restart hermes-gateway",
        "grep -r \"$(hermes gateway restart)\" .",
    ];
    for command in blocked {
        assert!(scan(command, dir.path()), "should block: {command}");
    }
}

#[test]
fn referenced_shell_scripts_and_wrappers_are_scanned() {
    let dir = TempDir::new().expect("temp dir");
    let helper = dir.path().join("helper.sh");
    write(&helper, "#!/bin/sh\nhermes gateway restart\n");
    let path = helper.to_string_lossy();

    for command in [
        format!("bash {path}"),
        format!("sudo bash {path}"),
        format!("env FOO=bar bash {path}"),
        format!("timeout 60 bash {path}"),
        format!("sudo -- bash {path}"),
        format!(". {path}"),
        format!("source {path}"),
        format!("FOO=1 . {path}"),
        format!("sh -c 'bash {path}'"),
        format!("sudo sh -c 'bash {path}'"),
        format!("su -c 'bash {path}'"),
        format!("env -S 'bash {path}'"),
    ] {
        assert!(scan(&command, dir.path()), "should block: {command}");
    }

    let clean = dir.path().join("ok.sh");
    write(&clean, "#!/bin/sh\necho hi\n");
    let clean = clean.to_string_lossy();
    assert!(!scan(&format!("bash {clean}"), dir.path()));
    assert!(!scan(&format!("sudo bash {clean}"), dir.path()));

    for command in ["find . -name '*.py'", "git add .", "cd . && make"] {
        assert!(
            !scan(command, dir.path()),
            "dot argument must stay data: {command}"
        );
    }
}

#[test]
fn relative_script_reference_resolves_against_script_directory() {
    let dir = TempDir::new().expect("temp dir");
    write(&dir.path().join("wrapper.sh"), "./deploy.sh\n");
    write(&dir.path().join("deploy.sh"), "hermes gateway stop\n");
    let wrapper = dir.path().join("wrapper.sh");
    assert!(scan(&format!("bash {}", wrapper.display()), dir.path()));
}

#[test]
fn heredoc_written_then_executed_script_is_scanned() {
    let dir = TempDir::new().expect("temp dir");
    let script = dir.path().join("gw.sh");
    let body = "#!/bin/sh\nsleep 300\nsystemctl --user restart hermes-gateway.service\n";
    let command = format!(
        "cat > {} <<'EOF'\n{}EOF\nchmod +x {}\nbash {}\n",
        script.display(),
        body,
        script.display(),
        script.display()
    );
    assert!(scan(&command, dir.path()));
    assert!(!script.exists());

    let runbook = dir.path().join("runbook.md");
    let command = format!(
        "cat > {} <<'EOF'\na human can run: hermes gateway restart\nEOF\ncat {}\n",
        runbook.display(),
        runbook.display()
    );
    assert!(!scan(&command, dir.path()));
}

#[test]
fn inert_heredoc_body_is_masked_without_hiding_code_consumers() {
    let dir = TempDir::new().expect("temp dir");
    let big = dir.path().join("big_blob.bin");
    fs::write(&big, vec![0u8; 2 * 1024 * 1024]).expect("write blob");
    let command = format!(
        "python3 - <<'PY'\nfrom pathlib import Path\nprint(Path('{}').stat().st_size)\nPY",
        big.display()
    );
    assert!(!scan(&command, dir.path()));

    let python_body = "python3 - <<'PY'\nimport os\nos.system(\"launchctl bootout gui/501/ai.hermes.gateway\")\nPY";
    assert!(scan(python_body, dir.path()));

    let script = dir.path().join("restart.sh");
    write(&script, "#!/bin/sh\nhermes gateway restart\n");
    let command = format!(
        "python3 - <<'PY'\nimport os\nos.system('{}')\nPY",
        script.display()
    );
    assert!(scan(&command, dir.path()));
}

#[test]
fn cron_script_entry_point_reads_scripts_and_python_sources() {
    let dir = TempDir::new().expect("temp dir");
    let home = dir.path().join(".hermes");
    let scripts = home.join("scripts");
    fs::create_dir_all(&scripts).expect("create scripts dir");

    let restart = scripts.join("restart.sh");
    write(&restart, "#!/usr/bin/env bash\nhermes gateway restart\n");
    assert!(
        check_gateway_lifecycle(Some("clean prompt"), Some("restart.sh"), Some(&home), None)
            .is_err()
    );

    let digest = scripts.join("digest.py");
    write(
        &digest,
        "from pathlib import Path\nENV = Path.home() / '.hermes' / '.env'\nprint('ok')\n",
    );
    assert!(
        check_gateway_lifecycle(Some("clean prompt"), Some("digest.py"), Some(&home), None).is_ok()
    );

    let evil = scripts.join("evil.py");
    write(&evil, "import os\nos.system(\"hermes gateway restart\")\n");
    assert!(
        check_gateway_lifecycle(Some("clean prompt"), Some("evil.py"), Some(&home), None).is_err()
    );

    let prompt =
        "sqlite3 db \"SELECT msg FROM log WHERE msg LIKE '%systemctl restart hermes-gateway%'\"";
    assert!(check_gateway_lifecycle(Some(prompt), Some("digest.py"), Some(&home), None).is_ok());
}

#[test]
fn binary_nul_and_sqlite_files_follow_the_read_contract() {
    let dir = TempDir::new().expect("temp dir");
    let home = dir.path().join(".hermes");
    let scripts = home.join("scripts");
    fs::create_dir_all(&scripts).expect("create scripts dir");

    let padded = scripts.join("padded.sh");
    fs::write(&padded, b"#!/bin/sh\n# pad\x00\nhermes gateway restart\n").expect("write padded");
    assert!(check_gateway_lifecycle(Some(""), Some("padded.sh"), Some(&home), None).is_err());

    let binary = scripts.join("prog");
    fs::write(&binary, b"\x7fELF\x02\x01\x01\0\0\0\0").expect("write binary");
    assert!(check_gateway_lifecycle(Some("clean prompt"), Some("prog"), Some(&home), None).is_ok());

    let db = scripts.join("state.db");
    fs::write(&db, b"SQLite format 3\x00gateway notes").expect("write sqlite header");
    let error = check_gateway_lifecycle(Some("run it"), Some("state.db"), Some(&home), None)
        .expect_err("live database must fail closed");
    assert!(error.0.contains("could not scan"));
    assert!(!error.0.contains("contains a gateway lifecycle command"));
}

#[test]
fn budget_limits_bound_the_whole_walk() {
    let limits = ScanLimits {
        max_bytes: 8,
        max_line_bytes: 8,
        ..ScanLimits::default()
    };
    assert!(
        !scan_gateway_lifecycle_with_limits("x".repeat(8).as_str(), None, None, None, None, limits)
            .0
    );
    assert!(
        scan_gateway_lifecycle_with_limits("x".repeat(9).as_str(), None, None, None, None, limits)
            .0
    );
    assert!(lifecycle_scan_root_within_budget_with_limits(
        &"x".repeat(8),
        limits
    ));
    assert!(!lifecycle_scan_root_within_budget_with_limits(
        &"x".repeat(9),
        limits
    ));
    assert!(lifecycle_scan_root_within_budget(&"x".repeat(9)));

    let line_limits = ScanLimits {
        max_lines: 2,
        ..ScanLimits::default()
    };
    assert!(!scan_gateway_lifecycle_with_limits("one\ntwo", None, None, None, None, line_limits).0);
    assert!(
        scan_gateway_lifecycle_with_limits("one\ntwo\nthree", None, None, None, None, line_limits)
            .0
    );
}

#[test]
fn path_budget_and_remote_read_budget_fail_closed() {
    let dir = TempDir::new().expect("temp dir");
    for index in 0..3 {
        write(&dir.path().join(format!("s{index}.sh")), "echo ok\n");
    }
    let paths = (0..3)
        .map(|index| format!("bash {}", dir.path().join(format!("s{index}.sh")).display()))
        .collect::<Vec<_>>();
    let limits = ScanLimits {
        max_paths: 2,
        ..ScanLimits::default()
    };
    assert!(
        !scan_gateway_lifecycle_with_limits(
            &paths[..2].join(" && "),
            None,
            None,
            None,
            None,
            limits
        )
        .0
    );
    assert!(
        scan_gateway_lifecycle_with_limits(&paths.join(" && "), None, None, None, None, limits).0
    );

    let reads = Rc::new(RefCell::new(Vec::<String>::new()));
    let reader = {
        let reads = Rc::clone(&reads);
        move |path: &str| -> Option<String> {
            reads.borrow_mut().push(path.to_owned());
            Some("echo ok\n".to_owned())
        }
    };
    let remote_limits = ScanLimits {
        max_remote_reads: 1,
        ..ScanLimits::default()
    };
    assert!(
        scan_gateway_lifecycle_with_limits(
            "bash /remote/a.sh && bash /remote/b.sh",
            None,
            Some(&reader),
            None,
            None,
            remote_limits
        )
        .0
    );
    assert_eq!(reads.borrow().len(), 1);
}

#[test]
fn gateway_pid_kills_are_refused_only_when_a_pid_is_supplied() {
    let pid = std::process::id();
    let other = pid.saturating_add(100_000);
    for command in [
        format!("kill {pid}"),
        format!("kill -9 {pid}"),
        format!("sudo kill -9 {pid}"),
        format!("taskkill /F /PID {pid}"),
        format!("Stop-Process -Id {pid} -Force"),
        format!("bash -c 'kill -9 {pid}'"),
        format!("if true; then kill {pid}; fi"),
        format!("kill -- -{pid}"),
        format!("eval 'kill -9 {pid}'"),
        format!("powershell -c 'Stop-Process -Id {pid}'"),
        format!("kill 00{pid}"),
        format!("kill {other} -{pid}"),
    ] {
        let cwd = TempDir::new().expect("temp dir");
        assert!(
            scan_gateway_lifecycle_with_limits(
                &command,
                Some(cwd.path()),
                None,
                Some(pid),
                None,
                ScanLimits::default(),
            )
            .0,
            "should block: {command}"
        );
    }
    for command in [
        format!("kill {other}"),
        format!("echo kill {pid}"),
        format!("kill -0 {pid}"),
        format!("kill -l {pid}"),
        format!("taskkill /S remotehost /PID {pid}"),
        format!("Stop-Process -Id {pid} -WhatIf"),
    ] {
        assert!(
            !scan_gateway_lifecycle_with_limits(
                &command,
                None,
                None,
                Some(pid),
                None,
                ScanLimits::default(),
            )
            .0,
            "should allow: {command}"
        );
    }
    assert!(
        !scan_gateway_lifecycle_with_limits(
            &format!("kill {pid}"),
            None,
            None,
            None,
            None,
            ScanLimits::default(),
        )
        .0
    );
}
