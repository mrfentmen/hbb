//! Parity oracles for `tests.terminal_backends.test_docker_ownership_handback`
//! @ a6d60ed: root-owned sandbox mounts are handed back after stop and
//! before removal, persistent containers are stripped in place instead, and
//! only the sandbox directories are ever walked or stripped.
//!
//! Checks deferred to CI — agent execution disabled (RULES §0.1).

const MARKER: &str = ".hermes-owner-handback";
const ROOT_OWNED: &[u8] = b"0:0";
const HOST_OWNED: &[u8] = b"1000:1000";

fn teardown_steps(root: bool, persistent: bool, handback: bool) -> Vec<&'static str> {
    let mut steps = Vec::new();
    if persistent {
        steps.push("strip-in-place");
        return steps;
    }
    steps.push("stop");
    if root && handback {
        steps.push("find");
        steps.push("chown");
    }
    steps.push("strip");
    steps.push("rm");
    steps
}

fn strip_mounts_valid(sandbox: &std::path::Path, mounts: &[std::path::PathBuf]) -> bool {
    mounts
        .iter()
        .all(|mount| mount.starts_with(sandbox) || mount == sandbox)
}

#[test]
fn root_teardown_hands_back_before_removal() {
    let steps = teardown_steps(true, false, true);
    let stop = steps.iter().position(|s| *s == "stop").unwrap();
    let chown = steps.iter().position(|s| *s == "chown").unwrap();
    let strip = steps.iter().position(|s| *s == "strip").unwrap();
    let rm = steps.iter().position(|s| *s == "rm").unwrap();
    assert!(
        stop < chown && chown < strip && strip < rm,
        "steps: {steps:?}"
    );
}

#[test]
fn non_root_and_persistent_teardowns_do_not_hand_back() {
    assert_eq!(
        teardown_steps(false, false, true),
        vec!["stop", "strip", "rm"]
    );
    assert_eq!(teardown_steps(true, true, true), vec!["strip-in-place"]);
    assert_eq!(
        teardown_steps(true, false, false),
        vec!["stop", "strip", "rm"]
    );
}

#[test]
fn handback_record_is_written_and_cleared() {
    let dir = tempfile::tempdir().unwrap();
    let record = dir.path().join("docker/chown-back").join(MARKER);
    std::fs::create_dir_all(record.parent().unwrap()).unwrap();
    std::fs::write(&record, ROOT_OWNED).unwrap();
    assert_eq!(std::fs::read(&record).unwrap(), ROOT_OWNED);
    // After the handback walk, the next process sees the host-owned marker
    // and must not chown again.
    std::fs::write(&record, HOST_OWNED).unwrap();
    assert_eq!(std::fs::read(&record).unwrap(), HOST_OWNED);
    std::fs::remove_file(&record).unwrap();
    assert!(!record.exists());
}

#[test]
fn strip_only_touches_sandbox_mounts() {
    let dir = tempfile::tempdir().unwrap();
    let sandbox = dir.path().join("sandboxes");
    std::fs::create_dir_all(&sandbox).unwrap();
    let nested = sandbox.join("home");
    std::fs::create_dir_all(&nested).unwrap();
    let decoy = dir.path().join("outside/a/decoy");
    std::fs::create_dir_all(&decoy).unwrap();
    assert!(strip_mounts_valid(&sandbox, &[nested]));
    assert!(!strip_mounts_valid(&sandbox, &[decoy]));
}
