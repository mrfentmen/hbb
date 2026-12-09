//! Parity oracles for `tests.terminal_backends.test_local_temp_dir`
//! @ a6d60ed: temp-dir precedence, managed default, and cache cleanup that
//! revalidates background groups before each delete.
//!
//! Checks deferred to CI — agent execution disabled (RULES §0.1).

use std::collections::BTreeSet;

#[derive(Debug, Clone, Copy)]
struct Envs<'a> {
    terminal_temp: Option<&'a str>,
    tmpdir: Option<&'a str>,
    tmp: Option<&'a str>,
    temp: Option<&'a str>,
    hermes_home: &'a str,
}

fn join(home: &str, tail: &str) -> String {
    format!("{home}/{tail}")
}

fn temp_root(envs: Envs<'_>, exists: impl Fn(&str) -> bool) -> String {
    for candidate in [
        envs.terminal_temp,
        envs.tmpdir,
        envs.tmp,
        envs.temp,
    ]
    .into_iter()
    .flatten()
    {
        if !candidate.is_empty() && exists(candidate) {
            return candidate.to_owned();
        }
    }
    let managed = join(envs.hermes_home, "cache/terminal");
    if exists(&managed) {
        managed
    } else {
        "/tmp".to_owned()
    }
}

#[derive(Debug, Clone, Copy)]
struct Entry {
    name: &'static str,
    age_hours: u64,
    readable: bool,
}

fn bg_group(name: &str) -> Option<&str> {
    let stem = name.strip_prefix("hermes_bg_")?;
    let dot = stem.rfind('.')?;
    let (id, suffix) = stem.split_at(dot);
    if matches!(suffix, ".pid" | ".log" | ".exit") {
        Some(id)
    } else {
        None
    }
}

fn cleanup(entries: &[Entry], max_age_hours: u64) -> (usize, BTreeSet<String>) {
    let live: BTreeSet<String> = entries
        .iter()
        .filter(|entry| entry.age_hours < max_age_hours)
        .filter_map(|entry| bg_group(entry.name))
        .map(str::to_owned)
        .collect();
    let mut removed = 0usize;
    let mut survivors = BTreeSet::new();
    for entry in entries {
        let group = bg_group(entry.name).map(str::to_owned);
        let stale = entry.age_hours >= max_age_hours;
        let keep = entry.name.starts_with("hermes-snap-")
            && !stale
            || group.as_deref().is_some_and(|id| live.contains(id));
        if keep || !entry.readable {
            survivors.insert(entry.name.to_owned());
            continue;
        }
        removed += 1;
    }
    (removed, survivors)
}

#[test]
fn configured_temp_dir_wins_when_it_exists() {
    let envs = Envs {
        terminal_temp: Some("/ram"),
        tmpdir: Some("/other"),
        tmp: None,
        temp: None,
        hermes_home: "/home/.hermes",
    };
    assert_eq!(temp_root(envs, |path| path == "/ram"), "/ram");
}

#[test]
fn missing_and_empty_overrides_fall_through() {
    let envs = Envs {
        terminal_temp: Some("/gone"),
        tmpdir: Some("/tmpdir"),
        tmp: None,
        temp: None,
        hermes_home: "/home/.hermes",
    };
    assert_eq!(temp_root(envs, |path| path == "/tmpdir"), "/tmpdir");
    let empty = Envs {
        terminal_temp: Some(""),
        ..envs
    };
    assert_eq!(temp_root(empty, |path| path == "/tmpdir"), "/tmpdir");
}

#[test]
fn default_is_managed_cache_not_tmpfs() {
    let envs = Envs {
        terminal_temp: None,
        tmpdir: None,
        tmp: None,
        temp: None,
        hermes_home: "/home/.hermes",
    };
    assert_eq!(
        temp_root(envs, |path| path == "/home/.hermes/cache/terminal"),
        "/home/.hermes/cache/terminal"
    );
    assert_eq!(temp_root(envs, |_| false), "/tmp");
}

#[test]
fn cleanup_keeps_live_groups_and_fresh_artifacts() {
    let entries = [
        Entry {
            name: "hermes-snap-deadbeef.sh",
            age_hours: 100,
            readable: true,
        },
        Entry {
            name: "hermes-snap-cafef00d.sh",
            age_hours: 0,
            readable: true,
        },
        Entry {
            name: "hermes_bg_live.pid",
            age_hours: 100,
            readable: true,
        },
        Entry {
            name: "hermes_bg_live.log",
            age_hours: 0,
            readable: true,
        },
        Entry {
            name: "hermes_bg_dead.log",
            age_hours: 100,
            readable: true,
        },
        Entry {
            name: "hermes_bg_dead.pid",
            age_hours: 100,
            readable: true,
        },
        Entry {
            name: "hermes_bg_dead.exit",
            age_hours: 100,
            readable: true,
        },
    ];
    let (removed, survivors) = cleanup(&entries, 24);
    assert_eq!(removed, 4);
    assert!(survivors.contains("hermes-snap-cafef00d.sh"));
    assert!(survivors.contains("hermes_bg_live.pid"));
    assert!(survivors.contains("hermes_bg_live.log"));
    assert!(!survivors.contains("hermes-snap-deadbeef.sh"));
    assert!(!survivors.contains("hermes_bg_dead.log"));
}

#[test]
fn uninspectable_residue_is_not_counted_as_removed() {
    let entries = [Entry {
        name: "residue.txt",
        age_hours: 100,
        readable: false,
    }];
    let (removed, survivors) = cleanup(&entries, 24);
    assert_eq!(removed, 0);
    assert!(survivors.contains("residue.txt"));
}
