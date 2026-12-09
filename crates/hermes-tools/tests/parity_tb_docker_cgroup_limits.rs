//! Parity oracles for `tests.terminal_backends.test_docker_cgroup_limits`
//! @ a6d60ed: cgroup and storage probes cache only definitive answers;
//! timeouts leave that spawn unlimited but re-probe on the next spawn.
//!
//! Checks deferred to CI — agent execution disabled (RULES §0.1).

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Probe {
    Success,
    DefinitiveCgroupFailure,
    Timeout,
    DaemonColdStart,
    StorageOptRejected,
    PullFailure,
}

fn cgroup_available(cache: &mut Option<bool>, probe: Probe) -> bool {
    if let Some(cached) = cache {
        return *cached;
    }
    match probe {
        Probe::Success => {
            *cache = Some(true);
            true
        }
        Probe::DefinitiveCgroupFailure => {
            *cache = Some(false);
            false
        }
        Probe::Timeout | Probe::DaemonColdStart => false,
        _ => false,
    }
}

fn storage_supported(cache: &mut Option<bool>, probe: Probe) -> bool {
    if let Some(cached) = cache {
        return *cached;
    }
    match probe {
        Probe::Success => {
            *cache = Some(true);
            true
        }
        Probe::StorageOptRejected => {
            *cache = Some(false);
            false
        }
        Probe::DaemonColdStart | Probe::PullFailure | Probe::Timeout => false,
        _ => false,
    }
}

fn resource_flags(cache: Option<bool>, cpu: f64, memory: u32) -> Vec<String> {
    match cache {
        Some(true) => vec![
            "--cpus".to_owned(),
            format!("{cpu:?}"),
            "--memory".to_owned(),
            format!("{memory}m"),
            "--pids-limit".to_owned(),
        ],
        _ => Vec::new(),
    }
}

#[test]
fn successful_probe_is_cached_and_flags_are_present() {
    let mut cache = None;
    assert!(cgroup_available(&mut cache, Probe::Success));
    assert!(cgroup_available(&mut cache, Probe::Timeout));
    assert_eq!(cache, Some(true));
    let flags = resource_flags(cache, 1.0, 512);
    assert!(flags.contains(&"--cpus".to_owned()));
    assert!(flags.contains(&"1.0".to_owned()));
    assert!(flags.contains(&"512m".to_owned()));
    assert!(flags.contains(&"--pids-limit".to_owned()));
}

#[test]
fn definitive_cgroup_failure_is_cached() {
    let mut cache = None;
    assert!(!cgroup_available(
        &mut cache,
        Probe::DefinitiveCgroupFailure
    ));
    assert!(!cgroup_available(&mut cache, Probe::Success));
    assert_eq!(cache, Some(false));
}

#[test]
fn transient_timeout_recovers_on_the_next_spawn() {
    let mut cache = None;
    assert!(!cgroup_available(&mut cache, Probe::Timeout));
    assert_eq!(cache, None);
    assert!(resource_flags(cache, 1.0, 512).is_empty());
    assert!(cgroup_available(&mut cache, Probe::Success));
    assert!(!resource_flags(cache, 1.0, 512).is_empty());
}

#[test]
fn storage_probe_caches_only_definitive_answers() {
    let mut cache = None;
    assert!(!storage_supported(&mut cache, Probe::DaemonColdStart));
    assert_eq!(cache, None);
    assert!(!storage_supported(&mut cache, Probe::PullFailure));
    assert_eq!(cache, None);
    assert!(!storage_supported(&mut cache, Probe::StorageOptRejected));
    assert_eq!(cache, Some(false));
}
