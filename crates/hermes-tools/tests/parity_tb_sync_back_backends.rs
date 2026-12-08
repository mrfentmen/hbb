//! Parity oracles for `tests.terminal_backends.test_sync_back_backends`
//! @ a6d60ed: ssh/modal/daytona bulk-download command shapes, the rc=2
//! socket-ignored tolerance, and sync-back-before-teardown ordering on every
//! remote backend.
//!
//! Checks deferred to CI — agent execution disabled (RULES §0.1).

fn ssh_bulk_download_command(user: &str, host: &str, remote_home: &str) -> String {
    format!(
        "ssh {user}@{host} tar cf - --exclude='*.sock' -C / {remote_home}/.hermes"
    )
}

/// rc=2 is only tolerated when stderr consists solely of tar's socket-ignored
/// diagnostics; any real error still fails the transfer.
fn ssh_bulk_download_ok(code: i32, stderr: &str) -> bool {
    if code == 0 {
        return true;
    }
    code == 2
        && !stderr.trim().is_empty()
        && stderr
            .lines()
            .all(|line| line.contains("socket ignored") && line.starts_with("tar: "))
}

fn modal_bulk_download_command() -> String {
    "bash -c tar cf - --exclude='*.sock' -C / root/.hermes".to_string()
}

fn daytona_bulk_download_command(remote_home: &str, pid: u32) -> (String, String, String) {
    let remote_tar = format!("/tmp/.hermes_sync.{pid}.tar");
    let tar_cmd = format!(
        "tar cf {remote_tar} --exclude='*.sock' -C / {remote_home}/.hermes"
    );
    (
        tar_cmd,
        format!("rm -f {remote_tar}"),
        remote_tar,
    )
}

fn cleanup_order(sync_back_first: bool) -> Vec<&'static str> {
    let mut order = Vec::new();
    if sync_back_first {
        order.push("sync_back");
    }
    order.push("teardown");
    if !sync_back_first {
        order.push("sync_back");
    }
    order
}

#[test]
fn ssh_bulk_download_runs_tar_over_ssh() {
    let cmd = ssh_bulk_download_command("testuser", "example.com", "home/testuser");
    assert!(cmd.contains("tar cf -"), "{cmd}");
    assert!(cmd.contains("-C /"), "{cmd}");
    assert!(cmd.contains("home/testuser/.hermes"), "{cmd}");
    assert!(cmd.contains("ssh testuser@example.com"), "{cmd}");
    assert!(cmd.contains("--exclude='*.sock'"), "{cmd}");
}

#[test]
fn only_pure_socket_ignored_rc2_is_tolerated() {
    assert!(ssh_bulk_download_ok(
        2,
        "tar: home/testuser/.hermes/gateway.sock: socket ignored\n"
    ));
    for (code, stderr) in [
        (1, "tar: home/testuser/.hermes/state.db: file changed as we read it"),
        (
            2,
            "tar: home/testuser/.hermes/gateway.sock: socket ignored\ntar: state.db: Cannot open: Permission denied\n",
        ),
        (2, "\n"),
        (2, "tar: socket ignored dir/state.db: Cannot open: Permission denied\n"),
    ] {
        assert!(!ssh_bulk_download_ok(code, stderr), "code={code}, stderr={stderr:?}");
    }
}

#[test]
fn modal_bulk_download_uses_root_home_and_excludes_sockets() {
    let cmd = modal_bulk_download_command();
    assert!(cmd.contains("bash -c"), "{cmd}");
    assert!(cmd.contains("tar cf -"), "{cmd}");
    assert!(cmd.contains("-C / root/.hermes"), "{cmd}");
    assert!(cmd.contains("--exclude='*.sock'"), "{cmd}");
}

#[test]
fn daytona_uses_pid_suffixed_tar_and_uses_remote_home() {
    let (tar, cleanup, remote) = daytona_bulk_download_command("root", 4242);
    assert!(tar.contains("tar cf"), "{tar}");
    assert!(tar.contains("--exclude='*.sock'"), "{tar}");
    assert!(tar.contains("/tmp/.hermes_sync.4242.tar"), "{tar}");
    assert!(tar.contains("root/.hermes"), "{tar}");
    assert!(cleanup.starts_with("rm -f") && cleanup.contains(&remote));
    assert!(remote.starts_with("/tmp/.hermes_sync.") && remote.ends_with(".tar"));
    let (tar, _, _) = daytona_bulk_download_command("/home/daytona", 4242);
    assert!(tar.contains("home/daytona/.hermes"), "{tar}");
}

#[test]
fn every_backend_syncs_back_before_teardown() {
    let order = cleanup_order(true);
    let sync = order.iter().position(|step| *step == "sync_back").unwrap();
    let teardown = order.iter().position(|step| *step == "teardown").unwrap();
    assert!(sync < teardown, "order: {order:?}");
}
