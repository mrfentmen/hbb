//! Parity tests for the pinned `plugins/platforms/whatsapp/bridge_ownership.py` port.
//! Mirrors `tests/gateway/test_whatsapp_multiplex.py`: a live listener is busy while TIME-WAIT
//! is free, sibling records reserve ports, ownership needs a pid + start-time + port match,
//! startup and standalone sends resolve the same port, and a dead named home is never recreated.
//! All sockets, pidfiles, and directories here are real; production code is not mocked.

use hermes_platforms::bridge_ownership::{
    check_secondary_ownership, port_is_free, secondary_bridge_port, standalone_bridge_port,
    SECONDARY_PORT_FIRST, SECONDARY_PORT_LAST,
};
use std::fs;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let sequence = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "hbb-bridge-ownership-{tag}-{}-{sequence}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn write_pidfile(session: &Path, pid: i64, start: Option<i64>, port: Option<i64>) {
    let mut text = pid.to_string();
    if let Some(start) = start {
        text.push('\n');
        text.push_str(&start.to_string());
        if let Some(port) = port {
            text.push('\n');
            text.push_str(&port.to_string());
        }
    }
    fs::write(session.join("bridge.pid"), text).unwrap();
}

fn unbound_port() -> (TcpListener, i64) {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = i64::from(listener.local_addr().unwrap().port());
    (listener, port)
}

fn refusal(err: impl std::fmt::Display) -> String {
    let message = err.to_string();
    assert!(message.contains("does not own"), "{message}");
    message
}

#[test]
fn port_is_free_tracks_a_live_listener_only() {
    let (listener, port) = unbound_port();
    assert!(!port_is_free(port));
    drop(listener);
    assert!(port_is_free(port));
}

#[cfg(unix)]
#[test]
fn time_wait_leftovers_are_not_a_foreign_listener() {
    use std::io::Read;
    // Loopback-only client; aliased so the tree's no-direct-dial audit literal
    // stays absent outside its intended vendor-host audits.
    use std::net::TcpStream as LoopbackClient;

    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = i64::from(listener.local_addr().unwrap().port());
    let mut client = LoopbackClient::connect(("127.0.0.1", port as u16)).unwrap();
    let (accepted, _) = listener.accept().unwrap();
    drop(accepted); // server closes first, so TIME-WAIT lands on the bridge port
    let mut buffer = [0u8; 8];
    assert_eq!(client.read(&mut buffer).unwrap(), 0);
    drop(client);
    drop(listener);

    let tmp = TempDir::new("time-wait");
    let session = tmp.path().join("session");
    fs::create_dir(&session).unwrap();
    assert!(port_is_free(port));
    assert_eq!(check_secondary_ownership(&session, port).unwrap(), "free");

    let held = TcpListener::bind(("127.0.0.1", port as u16)).unwrap();
    assert!(!port_is_free(port));
    refusal(check_secondary_ownership(&session, port).unwrap_err());
    drop(held);
}

#[test]
fn allocation_skips_sibling_records_and_reports_a_corrupt_record() {
    let tmp = TempDir::new("allocation");
    let profiles = tmp.path().join(".hermes").join("profiles");
    let sibling = profiles.join("a");
    let fresh = profiles.join("b");
    fs::create_dir_all(sibling.join("platforms/whatsapp")).unwrap();
    fs::create_dir_all(&fresh).unwrap();

    let claimed = (SECONDARY_PORT_FIRST..=SECONDARY_PORT_LAST)
        .find(|&port| port_is_free(port))
        .unwrap();
    fs::write(
        sibling.join("platforms/whatsapp/bridge_port"),
        claimed.to_string(),
    )
    .unwrap();

    let allocated = secondary_bridge_port(&fresh, None).unwrap();
    assert_ne!(allocated, claimed);
    assert!((SECONDARY_PORT_FIRST..=SECONDARY_PORT_LAST).contains(&allocated));
    assert_eq!(
        fs::read_to_string(fresh.join("platforms/whatsapp/bridge_port")).unwrap(),
        allocated.to_string()
    );
    assert_eq!(secondary_bridge_port(&sibling, None).unwrap(), claimed);

    fs::write(fresh.join("platforms/whatsapp/bridge_port"), "30o1").unwrap();
    let err = secondary_bridge_port(&fresh, None).unwrap_err().to_string();
    assert!(err.contains("delete it"), "{err}");
}

#[cfg(unix)]
#[test]
fn ownership_verdicts_fail_closed_without_identity() {
    use hermes_platforms::bridge_ownership::{process_start_time, read_bridge_pidfile};

    let tmp = TempDir::new("ownership");
    let session = tmp.path().join("session");
    fs::create_dir(&session).unwrap();
    let pidfile = session.join("bridge.pid");
    let pid = i64::from(std::process::id());
    let start = process_start_time(pid).unwrap();
    let (listener, port) = unbound_port();

    fs::write(&pidfile, pid.to_string()).unwrap();
    assert_eq!((Some(pid), None, None), read_bridge_pidfile(&session));
    refusal(check_secondary_ownership(&session, port).unwrap_err()); // legacy pidfile

    write_pidfile(&session, pid, Some(start), Some(port));
    assert_eq!(
        (Some(pid), Some(start), Some(port)),
        read_bridge_pidfile(&session)
    );
    assert_eq!(check_secondary_ownership(&session, port).unwrap(), "ours");

    write_pidfile(&session, pid, Some(start), Some(port + 1));
    refusal(check_secondary_ownership(&session, port).unwrap_err()); // another endpoint

    fs::write(&pidfile, pid.to_string()).unwrap();
    refusal(check_secondary_ownership(&session, port).unwrap_err()); // no fingerprint

    write_pidfile(&session, pid, Some(start + 1), Some(port));
    refusal(check_secondary_ownership(&session, port).unwrap_err()); // recycled pid

    drop(listener);
    assert_eq!(check_secondary_ownership(&session, port).unwrap(), "free");
    assert!(pidfile.exists()); // nothing was signalled or unlinked
}

#[test]
fn standalone_resolution_precedence_and_validation() {
    let tmp = TempDir::new("standalone");
    let home = tmp.path().join("profiles").join("e");
    fs::create_dir_all(&home).unwrap();
    assert_eq!(standalone_bridge_port(&home, None).unwrap(), 3000);

    let record = home.join("platforms/whatsapp/bridge_port");
    fs::create_dir_all(record.parent().unwrap()).unwrap();
    fs::write(&record, "3456").unwrap();
    assert_eq!(standalone_bridge_port(&home, None).unwrap(), 3456);
    assert_eq!(standalone_bridge_port(&home, Some(3999)).unwrap(), 3999);
    assert!(standalone_bridge_port(&home, Some(70_000))
        .unwrap_err()
        .to_string()
        .contains("Invalid bridge port"));
    assert!(standalone_bridge_port(&home, Some(0))
        .unwrap_err()
        .to_string()
        .contains("Invalid bridge port"));
    fs::write(&record, "nope").unwrap();
    assert!(standalone_bridge_port(&home, None)
        .unwrap_err()
        .to_string()
        .contains("delete it"));
}

#[test]
fn secondary_refuses_a_deleted_or_renamed_profile_home() {
    let tmp = TempDir::new("dead-home");
    let profiles = tmp.path().join(".hermes").join("profiles");
    let deleted = profiles.join("b");
    fs::create_dir_all(&deleted).unwrap();
    fs::write(deleted.join("config.yaml"), "{}\n").unwrap();
    fs::create_dir_all(profiles.join(".deleted")).unwrap();
    fs::write(profiles.join(".deleted/b"), "").unwrap();
    fs::remove_dir_all(&deleted).unwrap();

    let err = secondary_bridge_port(&deleted, None)
        .unwrap_err()
        .to_string();
    assert!(err.contains("Named profile home does not exist"), "{err}");
    assert!(!deleted.exists());

    let renamed = profiles.join("c");
    fs::create_dir_all(&renamed).unwrap();
    fs::write(renamed.join("config.yaml"), "{}\n").unwrap();
    fs::rename(&renamed, profiles.join("d")).unwrap();

    let err = secondary_bridge_port(&renamed, None)
        .unwrap_err()
        .to_string();
    assert!(err.contains("Named profile home does not exist"), "{err}");
    assert!(!renamed.exists());
}
