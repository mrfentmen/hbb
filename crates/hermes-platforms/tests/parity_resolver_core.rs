//! Parity tests for `hermes_platform/resolver/core.py` @ `a6d60ed`.
//!
//! Oracle: `tests/hermes_platform/test_resolver_core.py`. Each test below
//! mirrors one upstream case against a real temp dir (real files, real `+x`
//! bits, real env reads); the only doubles are the temp root and the
//! caller-side env restore guard, both defined in this file, never in `src/`.
//!
//! Mapping: `ABSENT` -> `LookupPath::Absent`, `None` -> `LookupPath::Ambient`,
//! `""` -> `LookupPath::Explicit("")`; `Resolution.command` tuple ->
//! `command()` (`Some`/`None`); `present` tuple -> `present()` vec.
//!
//! Not ported: `test_known_dir_tables_match_the_host_os` reads the
//! `known_dirs` module (homebrew/user/rust/node/vendored tables), which is a
//! different row from `core.py` and has no `src/` counterpart here.

use hermes_platforms::resolver_core::{
    Candidate, CheckState, Kind, LookupContext, LookupPath, Observation, Resolution,
};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static COUNTER: AtomicU64 = AtomicU64::new(0);

/// Owned temp root, removed on drop so a passing suite leaves no residue.
struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(tag: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "hbb-resolver-core-{}-{}-{tag}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::SeqCst)
        ));
        std::fs::create_dir_all(&path).expect("create temp dir");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

/// Owned file, removed on drop (for the cwd no-search probe).
#[cfg(unix)]
struct RemoveFile(PathBuf);

#[cfg(unix)]
impl Drop for RemoveFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Restores each named env var to its previous value on drop.
#[cfg(unix)]
struct EnvRestore {
    prev: Vec<(String, Option<String>)>,
}

#[cfg(unix)]
impl EnvRestore {
    fn set(key: &str, value: &str, prev: &mut Vec<(String, Option<String>)>) {
        if !prev.iter().any(|(k, _)| k == key) {
            prev.push((key.to_string(), std::env::var(key).ok()));
        }
        // `set_var` is safe here (edition 2021); the lock below keeps
        // concurrent tests in this binary from observing the change.
        std::env::set_var(key, value);
    }
}

#[cfg(unix)]
impl Drop for EnvRestore {
    fn drop(&mut self) {
        for (key, old) in self.prev.drain(..) {
            match old {
                Some(v) => std::env::set_var(&key, v),
                None => std::env::remove_var(&key),
            }
        }
    }
}

#[cfg(unix)]
static ENV_LOCK: std::sync::OnceLock<std::sync::Mutex<()>> = std::sync::OnceLock::new();

#[cfg(unix)]
fn env_lock() -> std::sync::MutexGuard<'static, ()> {
    ENV_LOCK
        .get_or_init(|| std::sync::Mutex::new(()))
        .lock()
        .unwrap()
}

/// Real executable file: `is_file` plus a `+x` bit on Unix.
fn make_exe(path: &Path) -> PathBuf {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).expect("create exe parent");
    }
    std::fs::write(path, "#!/bin/sh\nexit 0\n").expect("write exe");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perm = std::fs::metadata(path).expect("stat exe").permissions();
        perm.set_mode(perm.mode() | 0o111);
        std::fs::set_permissions(path, perm).expect("chmod exe");
    }
    path.to_path_buf()
}

/// `LookupContext(path="")`: search nothing.
fn empty_search() -> LookupContext {
    LookupContext {
        path: LookupPath::Explicit(String::new()),
        pathext: None,
    }
}

/// Oracle: `test_path_hit_comes_first_and_known_dirs_are_still_recorded`.
#[cfg(unix)]
#[test]
fn path_hit_comes_first_and_known_dirs_are_still_recorded() {
    let root = TempDir::new("path-first");
    let on_path = make_exe(&root.path().join("pathbin").join("tool"));
    let in_known = make_exe(&root.path().join("known").join("tool"));
    let on_dir = on_path.parent().unwrap().to_str().unwrap().to_string();
    let known_dir = in_known.parent().unwrap().to_str().unwrap().to_string();
    let ctx = LookupContext {
        path: LookupPath::Explicit(on_dir),
        pathext: None,
    };
    let res = hermes_platforms::resolver_core::locate_command(
        "tool",
        &ctx,
        &[known_dir.as_str()],
    );
    assert_eq!(res.kind, Kind::PathExecutable);
    assert_eq!(res.command(), Some(on_path.to_str().unwrap()));
    assert_eq!(
        res.candidates.iter().map(|c| c.present).collect::<Vec<_>>(),
        vec![true, true]
    );
    assert_eq!(
        res.present()
            .iter()
            .map(|c| c.value.clone())
            .collect::<Vec<_>>(),
        vec![
            on_path.to_str().unwrap().to_string(),
            in_known.to_str().unwrap().to_string()
        ]
    );
}

/// Oracle: `test_known_dir_hit_when_path_misses`.
#[test]
fn known_dir_hit_when_path_misses() {
    let root = TempDir::new("known-hit");
    let in_known = make_exe(&root.path().join("known").join("tool"));
    let known_dir = in_known.parent().unwrap().to_str().unwrap().to_string();
    let res = hermes_platforms::resolver_core::locate_command(
        "tool",
        &empty_search(),
        &[known_dir.as_str()],
    );
    assert_eq!(res.kind, Kind::KnownPath);
    assert_eq!(res.source(), format!("known_dir:{known_dir}"));
    assert!(!res.candidates[0].present);
}

/// Oracle: `test_empty_path_is_a_miss_not_ambient`.
#[test]
fn empty_path_is_a_miss_not_ambient() {
    let res =
        hermes_platforms::resolver_core::locate_command("python3", &empty_search(), &[]);
    assert_eq!(res.kind, Kind::Missing);
    assert_eq!(res.command(), None);
    assert!(res.present().is_empty());
    assert!(!res.found());
}

/// Oracle: `test_absent_and_none_both_mean_ambient`.
#[test]
fn absent_and_none_both_mean_ambient() {
    assert_eq!(LookupContext::default().path, LookupPath::Absent);
    assert_eq!(LookupContext::default().effective_path(), None);
    assert_eq!(
        LookupContext {
            path: LookupPath::Ambient,
            pathext: None
        }
        .effective_path(),
        None
    );
    assert_eq!(
        LookupContext {
            path: LookupPath::Explicit("/x".to_string()),
            pathext: None
        }
        .effective_path(),
        Some("/x")
    );
}

/// Oracle: `test_explicit_path_bypasses_search`.
#[cfg(unix)]
#[test]
fn explicit_path_bypasses_search() {
    let root = TempDir::new("explicit");
    let exe = make_exe(&root.path().join("bin").join("tool"));
    let res = hermes_platforms::resolver_core::locate_command(
        exe.to_str().unwrap(),
        &empty_search(),
        &[],
    );
    assert_eq!(res.kind, Kind::ExplicitPath);
    assert_eq!(res.command(), Some(exe.to_str().unwrap()));
    assert!(res.found());
    let missing_path = root.path().join("nope").join("tool");
    let missing = hermes_platforms::resolver_core::locate_command(
        missing_path.to_str().unwrap(),
        &empty_search(),
        &[],
    );
    assert_eq!(missing.kind, Kind::Missing);
    assert_eq!(missing.candidates[0].source, "explicit");
    assert!(!missing.found());
}

/// Oracle: `test_locate_never_searches_the_working_directory`.
///
/// Upstream `chdir`s into a dir holding `./tool`; here the probe file is
/// created directly in the real cwd (unique name, removed on drop), so no
/// global `chdir` is needed and parallel tests are unaffected.
#[cfg(unix)]
#[test]
fn locate_never_searches_the_working_directory() {
    let name = format!(
        "hbb-resolver-probe-{}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::SeqCst)
    );
    let cwd = std::env::current_dir().expect("current dir");
    let probe = cwd.join(&name);
    make_exe(&probe);
    let _guard = RemoveFile(probe);
    assert_eq!(
        hermes_platforms::resolver_core::locate_command(&name, &empty_search(), &[]).kind,
        Kind::Missing
    );
    let relative = format!("./{name}");
    let res =
        hermes_platforms::resolver_core::locate_command(&relative, &empty_search(), &[]);
    assert_eq!(res.kind, Kind::Missing);
    assert!(!res.candidates[0].present);
}

/// Oracle: `test_known_dir_expands_home_and_env`.
#[cfg(unix)]
#[test]
fn known_dir_expands_home_and_env() {
    let _lock = env_lock();
    let root = TempDir::new("expand");
    let exe = make_exe(&root.path().join("home").join(".local").join("bin").join("tool"));
    let home = root.path().join("home");
    let local = root.path().join("home").join(".local");
    let var = format!("HBB_RESOLVER_TOOLROOT_{}", std::process::id());
    let mut saved: Vec<(String, Option<String>)> = Vec::new();
    EnvRestore::set("HOME", home.to_str().unwrap(), &mut saved);
    EnvRestore::set(&var, local.to_str().unwrap(), &mut saved);
    let _restore = EnvRestore { prev: saved };
    for spec in [
        "~/.local/bin".to_string(),
        format!("${var}/bin"),
    ] {
        let res = hermes_platforms::resolver_core::locate_command(
            "tool",
            &empty_search(),
            &[spec.as_str()],
        );
        assert_eq!(res.command(), Some(exe.to_str().unwrap()), "{spec}");
    }
}

/// Oracle: `test_windows_pathext_is_honored_without_mutating_environ`.
#[cfg(windows)]
#[test]
fn windows_pathext_is_honored_without_mutating_environ() {
    let root = TempDir::new("pathext");
    let exe = root.path().join("bin").join("tool.cmd");
    std::fs::create_dir_all(exe.parent().unwrap()).expect("create bin");
    std::fs::write(&exe, "@echo off\r\n").expect("write cmd");
    let before = std::env::var_os("PATHEXT");
    let ctx = LookupContext {
        path: LookupPath::Explicit(
            exe.parent().unwrap().to_str().unwrap().to_string(),
        ),
        pathext: Some(".CMD".to_string()),
    };
    let res = hermes_platforms::resolver_core::locate_command("tool", &ctx, &[]);
    assert_eq!(res.kind, Kind::PathExecutable);
    assert_eq!(
        res.command().unwrap().to_lowercase(),
        exe.to_str().unwrap().to_lowercase()
    );
    assert_eq!(std::env::var_os("PATHEXT"), before);
}

/// Oracle: `test_one_candidate_per_known_dir_regardless_of_pathext`.
#[test]
fn one_candidate_per_known_dir_regardless_of_pathext() {
    let root = TempDir::new("one-per-dir");
    let a = root.path().join("a");
    let b = root.path().join("b");
    std::fs::create_dir_all(&a).expect("create a");
    std::fs::create_dir_all(&b).expect("create b");
    let a_str = a.to_str().unwrap().to_string();
    let b_str = b.to_str().unwrap().to_string();
    let name = format!(
        "nothing-here-{}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::SeqCst)
    );
    let res = hermes_platforms::resolver_core::locate_command(
        &name,
        &empty_search(),
        &[a_str.as_str(), b_str.as_str()],
    );
    assert_eq!(
        res.candidates
            .iter()
            .map(|c| c.source.clone())
            .collect::<Vec<_>>(),
        vec![
            "PATH".to_string(),
            format!("known_dir:{a_str}"),
            format!("known_dir:{b_str}")
        ]
    );
}

/// Contract for the shared types `core.py` defines but its tests only import:
/// `CheckState` spellings, `Observation::not_checked`, `Kind` spellings, and
/// the `Resolution` accessors on a synthetic resolution.
#[test]
fn shared_result_types_keep_upstream_spellings() {
    assert_eq!(CheckState::NotChecked.as_str(), "not_checked");
    assert_eq!(CheckState::Present.as_str(), "present");
    assert_eq!(CheckState::Absent.as_str(), "absent");
    assert_eq!(CheckState::Unavailable.as_str(), "unavailable");
    assert_eq!(CheckState::Error.as_str(), "error");
    let obs: Observation<String> = Observation::not_checked();
    assert_eq!(obs.state, CheckState::NotChecked);
    assert_eq!(obs.value, None);
    assert_eq!(obs.detail, "");
    assert_eq!(Kind::ExplicitPath.as_str(), "explicit_path");
    assert_eq!(Kind::PathExecutable.as_str(), "path_executable");
    assert_eq!(Kind::KnownPath.as_str(), "known_path");
    assert_eq!(Kind::PackageRunner.as_str(), "package_runner");
    assert_eq!(Kind::Missing.as_str(), "missing");

    let res = Resolution {
        kind: Kind::KnownPath,
        candidates: vec![
            Candidate {
                value: "tool".to_string(),
                source: "PATH".to_string(),
                present: false,
            },
            Candidate {
                value: "/opt/x/tool".to_string(),
                source: "known_dir:/opt/x".to_string(),
                present: true,
            },
        ],
    };
    assert_eq!(res.command(), Some("/opt/x/tool"));
    assert_eq!(res.source(), "known_dir:/opt/x");
    assert_eq!(
        res.present().iter().map(|c| c.value.clone()).collect::<Vec<_>>(),
        vec!["/opt/x/tool".to_string()]
    );
    assert!(res.found());
    let missing = Resolution {
        kind: Kind::Missing,
        candidates: vec![Candidate {
            value: "tool".to_string(),
            source: "PATH".to_string(),
            present: false,
        }],
    };
    assert_eq!(missing.command(), None);
    assert_eq!(missing.source(), "none");
    assert!(missing.present().is_empty());
    assert!(!missing.found());
}
