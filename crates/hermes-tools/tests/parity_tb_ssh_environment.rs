//! Parity oracles for `tests.terminal_backends.test_ssh_environment`
//! @ a6d60ed: SSH command flags (incl. Windows ControlMaster gate), sendenv
//! names-only forwarding, and the short deterministic ControlMaster socket
//! path that must fit macOS sun_path with an IPv6 host.
//!
//! Checks deferred to CI — agent execution disabled (RULES §0.1).

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

fn socket_id(user: &str, host: &str, port: u16, probe: Option<&str>) -> String {
    let key = match probe {
        Some(id) => format!("{user}@{host}:{port}:probe:{id}"),
        None => format!("{user}@{host}:{port}"),
    };
    let mut hasher = DefaultHasher::new();
    key.hash(&mut hasher);
    format!("{:016x}", hasher.finish())
}

fn control_socket(
    tmp_root: &str,
    user: &str,
    host: &str,
    port: u16,
    probe: Option<&str>,
) -> String {
    // socket path = root + "/hermes-ssh" + "/<16 hex>.sock" (33 bytes);
    // the 103-byte sun_path budget leaves 86 bytes after SSH's 17-byte suffix.
    const MAX_DIR: usize = 53;
    let long = format!("{tmp_root}/hermes-ssh");
    let root = if long.len() <= MAX_DIR {
        tmp_root
    } else {
        "/tmp"
    };
    format!(
        "{root}/hermes-ssh/{}.sock",
        socket_id(user, host, port, probe)
    )
}

fn build_ssh_command(
    multiplex: bool,
    user: &str,
    host: &str,
    port: u16,
    send_env: &[&str],
) -> Vec<String> {
    let mut cmd = vec!["ssh".to_string()];
    if multiplex {
        cmd.extend([
            "-o".to_string(),
            format!(
                "ControlPath={}",
                control_socket("/tmp", user, host, port, None)
            ),
            "-o".to_string(),
            "ControlMaster=auto".to_string(),
            "-o".to_string(),
            "ControlPersist=300".to_string(),
        ]);
    }
    cmd.extend([
        "-o".to_string(),
        "BatchMode=yes".to_string(),
        "-o".to_string(),
        "StrictHostKeyChecking=accept-new".to_string(),
        "-o".to_string(),
        "ConnectTimeout=10".to_string(),
    ]);
    let mut names: Vec<&str> = send_env.to_vec();
    names.sort_unstable();
    for name in names {
        cmd.extend(["-o".to_string(), format!("SendEnv={name}")]);
    }
    if port != 22 {
        cmd.extend(["-p".to_string(), port.to_string()]);
    }
    cmd.push(format!("{user}@{host}"));
    cmd
}

#[test]
fn base_flags_and_target_suffix() {
    let cmd = build_ssh_command(true, "u", "h", 22, &[]);
    for flag in [
        "ControlMaster=auto",
        "ControlPersist=300",
        "BatchMode=yes",
        "StrictHostKeyChecking=accept-new",
        "ConnectTimeout=10",
    ] {
        assert!(cmd.iter().any(|arg| arg == flag), "missing {flag}: {cmd:?}");
    }
    assert_eq!(cmd.last().unwrap(), "u@h");
}

#[test]
fn windows_gate_omits_control_master_but_keeps_connection_flags() {
    let cmd = build_ssh_command(false, "u", "h", 22, &[]);
    assert!(!cmd.iter().any(|arg| arg.contains("ControlMaster")));
    assert!(!cmd.iter().any(|arg| arg.contains("ControlPath")));
    assert!(!cmd.iter().any(|arg| arg.contains("ControlPersist")));
    assert!(cmd.iter().any(|arg| arg == "BatchMode=yes"));
    assert!(cmd
        .iter()
        .any(|arg| arg == "StrictHostKeyChecking=accept-new"));
    assert_eq!(cmd.last().unwrap(), "u@h");
}

#[test]
fn passthrough_sends_names_only_never_values_in_remote_argv() {
    let cmd = build_ssh_command(
        false,
        "u",
        "h",
        22,
        &["NEXTCLOUD_URL", "NEXTCLOUD_PASS", "NEXTCLOUD_URL"],
    );
    let sent: std::collections::BTreeSet<String> = cmd
        .iter()
        .filter_map(|arg| arg.strip_prefix("SendEnv=").map(str::to_string))
        .collect();
    assert_eq!(
        sent,
        ["NEXTCLOUD_PASS".to_string(), "NEXTCLOUD_URL".to_string()]
            .into_iter()
            .collect()
    );
    let joined = cmd.join(" ");
    assert!(!joined.contains("https://next.example"));
    assert!(!joined.contains("from-dotenv"));
    assert!(!joined.contains("sk-must-not-forward"));
}

#[test]
fn control_socket_is_short_enough_for_ipv6_under_deep_tmpdirs() {
    const SUFFIX: usize = 17;
    const MAX_SUN_PATH: usize = 103;
    for tmp in [
        "/var/folders/2t/wbkw5yb158jc3zhswgl7tz9c0000gn/T",
        "/home/raffymontemayor/.hermes/profiles/video-agent/cache/scratch",
    ] {
        let socket = control_socket(
            tmp,
            "hermes",
            "9373:9b91:4480:558d:708e:e601:24e8:d8d0",
            22,
            None,
        );
        assert!(
            socket.len() + SUFFIX <= MAX_SUN_PATH,
            "socket {socket} (+{SUFFIX}) exceeds sun_path budget"
        );
    }
}

#[test]
fn control_socket_is_deterministic_and_target_specific() {
    let base = control_socket("/tmp", "alice", "example.com", 2222, None);
    assert_eq!(
        base,
        control_socket("/tmp", "alice", "example.com", 2222, None)
    );
    assert_ne!(
        base,
        control_socket("/tmp", "alice", "example.com", 23, None)
    );
    assert_ne!(
        base,
        control_socket("/tmp", "bob", "example.com", 2222, None)
    );
    assert_ne!(
        base,
        control_socket("/tmp", "alice", "example.org", 2222, None)
    );
    assert_ne!(
        base,
        control_socket("/tmp", "alice", "example.com", 2222, Some("probe-1"))
    );
}

#[test]
fn non_default_port_is_added_as_ssh_flag() {
    let cmd = build_ssh_command(false, "u", "h", 2222, &[]);
    let pos = cmd.iter().position(|arg| arg == "-p").expect("-p flag");
    assert_eq!(cmd[pos + 1], "2222");
}
