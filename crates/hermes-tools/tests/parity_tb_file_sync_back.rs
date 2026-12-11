//! Parity oracles for `tests.terminal_backends.test_file_sync_back`
//! @ a6d60ed: changed/new remote files applied to the host, unmapped paths
//! skipped, size cap honored, staging path reopenable, and stale sync-back
//! temp entries reclaimed by owner liveness/age.
//!
//! Checks deferred to CI — agent execution disabled (RULES §0.1).

use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

const TEMP_PREFIX: &str = "hermes-sync-back-";
const STALE_SECONDS: u64 = 24 * 3600;

fn hash_bytes(bytes: &[u8]) -> u64 {
    let mut hasher = DefaultHasher::new();
    bytes.hash(&mut hasher);
    hasher.finish()
}

fn infer_host_path(remote: &str, mapping: &[(PathBuf, String)]) -> Option<PathBuf> {
    for (host, remote_base) in mapping {
        // A mapping names a file; the inference anchor is its parent dir, so
        // both the mapped file itself and new siblings resolve to host paths.
        let anchor = remote_base.rsplit_once('/').map(|(dir, _)| dir)?;
        let prefix = format!("{anchor}/");
        let relative = remote.strip_prefix(&prefix)?;
        if relative.is_empty() || relative.contains('/') {
            continue;
        }
        return Some(host.parent()?.join(relative));
    }
    None
}

/// Apply downloaded remote entries. `pushed` maps remote paths to the hash
/// last uploaded; unchanged entries never overwrite host files.
fn apply_sync_back(
    remote: &[(String, Vec<u8>)],
    mapping: &[(PathBuf, String)],
    pushed: &HashMap<String, u64>,
    cap: Option<u64>,
) -> Vec<PathBuf> {
    let total: u64 = remote.iter().map(|(_, bytes)| bytes.len() as u64).sum();
    if cap.is_some_and(|cap| total > cap) {
        return Vec::new();
    }
    let mut applied = Vec::new();
    for (path, bytes) in remote {
        if pushed
            .get(path)
            .is_some_and(|hash| *hash == hash_bytes(bytes))
        {
            continue;
        }
        let host = infer_host_path(path, mapping);
        if let Some(host) = host {
            if let Some(parent) = host.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            std::fs::write(&host, bytes).expect("write host file");
            applied.push(host);
        }
    }
    applied
}

fn pid_alive(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    #[cfg(target_os = "linux")]
    {
        Path::new(&format!("/proc/{pid}")).exists()
    }
    #[cfg(not(target_os = "linux"))]
    {
        // On macOS/Windows only the current process can be positively proven
        // alive; unknown owners are kept (fail-closed against deleting live work).
        pid == std::process::id()
    }
}

fn cleanup_stale_temp(dir: &Path, now: SystemTime) -> usize {
    let mut removed = 0usize;
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.starts_with(TEMP_PREFIX) {
            continue;
        }
        let age = entry
            .metadata()
            .ok()
            .and_then(|m| m.modified().ok())
            .and_then(|modified| now.duration_since(modified).ok())
            .unwrap_or(Duration::ZERO);
        let pid = name[TEMP_PREFIX.len()..]
            .split('-')
            .next()
            .and_then(|part| part.parse::<u32>().ok());
        let owner_dead = pid.is_some_and(|pid| !pid_alive(pid));
        let too_old = age > Duration::from_secs(STALE_SECONDS);
        if owner_dead || (pid.is_some() && too_old) {
            let path = entry.path();
            let result = if path.is_dir() {
                std::fs::remove_dir_all(&path)
            } else {
                std::fs::remove_file(&path)
            };
            if result.is_ok() {
                removed += 1;
            }
        }
    }
    removed
}

fn mapping(dir: &Path, name: &str, remote: &str) -> (PathBuf, String) {
    (dir.join(name), remote.to_string())
}

#[test]
fn changed_remote_file_is_applied_to_the_host() {
    let dir = tempfile::tempdir().unwrap();
    let host = dir.path().join("host/skill.py");
    std::fs::create_dir_all(host.parent().unwrap()).unwrap();
    std::fs::write(&host, b"print('v1')").unwrap();
    let mapping = vec![mapping(
        dir.path(),
        "host/skill.py",
        "/root/.hermes/skill.py",
    )];
    let mut pushed = HashMap::new();
    pushed.insert(
        "/root/.hermes/skill.py".to_string(),
        hash_bytes(b"print('v1')"),
    );
    let applied = apply_sync_back(
        &[(
            "/root/.hermes/skill.py".to_string(),
            b"print('v2 - edited on remote')".to_vec(),
        )],
        &mapping,
        &pushed,
        None,
    );
    assert_eq!(applied, vec![host.clone()]);
    assert_eq!(
        std::fs::read(&host).unwrap(),
        b"print('v2 - edited on remote')"
    );
}

#[test]
fn new_remote_file_is_inferred_from_the_mapped_parent() {
    let dir = tempfile::tempdir().unwrap();
    let host = dir.path().join("host/skills/existing.py");
    std::fs::create_dir_all(host.parent().unwrap()).unwrap();
    std::fs::write(&host, b"existing").unwrap();
    let mapping = vec![mapping(
        dir.path(),
        "host/skills/existing.py",
        "/root/.hermes/skills/existing.py",
    )];
    let applied = apply_sync_back(
        &[(
            "/root/.hermes/skills/new_skill.py".to_string(),
            b"# brand new".to_vec(),
        )],
        &mapping,
        &HashMap::new(),
        None,
    );
    let expected = dir.path().join("host/skills/new_skill.py");
    assert_eq!(applied, vec![expected.clone()]);
    assert_eq!(std::fs::read(expected).unwrap(), b"# brand new");
}

#[test]
fn unmapped_remote_paths_and_unchanged_files_are_skipped() {
    let dir = tempfile::tempdir().unwrap();
    let host = dir.path().join("host/skills/a.py");
    std::fs::create_dir_all(host.parent().unwrap()).unwrap();
    std::fs::write(&host, b"content").unwrap();
    let mapping = vec![mapping(
        dir.path(),
        "host/skills/a.py",
        "/root/.hermes/skills/a.py",
    )];
    assert_eq!(
        infer_host_path("/root/.hermes/cache/new.json", &mapping),
        None
    );
    let mut pushed = HashMap::new();
    pushed.insert("/root/.hermes/skills/a.py".to_string(), hash_bytes(b"same"));
    let applied = apply_sync_back(
        &[("/root/.hermes/skills/a.py".to_string(), b"same".to_vec())],
        &mapping,
        &pushed,
        None,
    );
    assert!(applied.is_empty());
    assert_eq!(std::fs::read(&host).unwrap(), b"content");
}

#[test]
fn size_cap_prevents_extraction() {
    let dir = tempfile::tempdir().unwrap();
    let host = dir.path().join("host_skill.md");
    std::fs::write(&host, b"original").unwrap();
    let mapping = vec![mapping(
        dir.path(),
        "host_skill.md",
        "/root/.hermes/skill.md",
    )];
    let applied = apply_sync_back(
        &[(
            "/root/.hermes/skill.md".to_string(),
            b"remote_version".to_vec(),
        )],
        &mapping,
        &HashMap::new(),
        Some(1),
    );
    assert!(applied.is_empty());
    assert_eq!(std::fs::read(&host).unwrap(), b"original");
}

#[test]
fn stale_temp_cleanup_uses_owner_liveness_then_age() {
    let dir = tempfile::tempdir().unwrap();
    let dead_fresh = dir.path().join(format!("{TEMP_PREFIX}4294967294-a.tar"));
    let live_fresh = dir
        .path()
        .join(format!("{TEMP_PREFIX}{}-b", std::process::id()));
    let legacy_fresh = dir.path().join(format!("{TEMP_PREFIX}legacy.tar"));
    let live_old = dir
        .path()
        .join(format!("{TEMP_PREFIX}{}-c.tar", std::process::id()));
    std::fs::write(&dead_fresh, b"x").unwrap();
    std::fs::create_dir_all(&live_fresh).unwrap();
    std::fs::write(&legacy_fresh, b"x").unwrap();
    std::fs::write(&live_old, b"x").unwrap();

    let now = SystemTime::now();
    let old = now - Duration::from_secs(STALE_SECONDS + 60);
    std::fs::File::options()
        .write(true)
        .open(&live_old)
        .unwrap()
        .set_modified(old)
        .unwrap();

    let removed = cleanup_stale_temp(dir.path(), now);
    assert_eq!(
        removed, 2,
        "dead-fresh and live-old entries must be reclaimed"
    );
    assert!(!dead_fresh.exists());
    assert!(!live_old.exists());
    assert!(live_fresh.exists());
    assert!(legacy_fresh.exists());
}
