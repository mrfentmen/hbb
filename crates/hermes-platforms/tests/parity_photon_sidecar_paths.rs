//! Parity for `plugins/platforms/photon/sidecar_paths.py` @ `a6d60ed`.
//!
//! Mirrors `tests/plugins/platforms/photon/test_sidecar_paths.py`: env override wins, writable
//! trees run in place, baked current deps run in place, read-only trees mirror the source files
//! while preserving installed deps, and sealed desktop bundles are never probed or written to.
//! Test doubles only replace the writability probe; all file I/O is real.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use hermes_platforms::photon_sidecar_paths::{
    dir_writable, is_in_sealed_bundle, lock_newer_than_install, resolve_sidecar_dir,
    sealed_bundle_deps_missing, ResolveOptions, SidecarResolver, MIRROR_FILES,
};

static COUNTER: AtomicU64 = AtomicU64::new(0);

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "hbb-photon-sidecar-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("temp root");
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

fn seed_source(source: &Path, with_node_modules: bool) {
    fs::create_dir_all(source).unwrap();
    for name in MIRROR_FILES {
        fs::write(source.join(name), format!("// {name}\n")).unwrap();
    }
    if with_node_modules {
        fs::create_dir_all(source.join("node_modules")).unwrap();
        fs::write(
            source.join("node_modules").join(".package-lock.json"),
            "{}",
        )
        .unwrap();
    }
}

fn readonly_options<'a>(home: &'a Path) -> ResolveOptions<'a> {
    ResolveOptions {
        override_dir: None,
        hermes_home: home,
        writable: Some(|_| false),
    }
}

#[test]
fn override_wins_over_every_other_signal() {
    let tmp = TempDir::new();
    let source = tmp.path().join("src");
    seed_source(&source, true);
    let override_dir = tmp.path().join("custom");
    let options = ResolveOptions {
        override_dir: Some(&override_dir),
        hermes_home: tmp.path(),
        writable: Some(|_| true),
    };
    assert_eq!(resolve_sidecar_dir(&source, &options), override_dir);
}

#[test]
fn writable_source_runs_in_place_without_a_mirror() {
    let tmp = TempDir::new();
    let source = tmp.path().join("src");
    seed_source(&source, false);
    let options = ResolveOptions {
        override_dir: None,
        hermes_home: tmp.path(),
        writable: Some(|_| true),
    };
    assert_eq!(resolve_sidecar_dir(&source, &options), source);
    assert!(!tmp.path().join("photon").exists());
}

#[test]
fn read_only_source_with_fresh_baked_deps_runs_in_place() {
    let tmp = TempDir::new();
    let source = tmp.path().join("src");
    seed_source(&source, true);
    // Marker newer than lockfile means the baked install is current.
    std::thread::sleep(std::time::Duration::from_millis(50));
    fs::write(
        source.join("node_modules").join(".package-lock.json"),
        "{}",
    )
    .unwrap();
    assert!(!lock_newer_than_install(&source));
    assert_eq!(
        resolve_sidecar_dir(&source, &readonly_options(tmp.path())),
        source
    );
    assert!(!tmp.path().join("photon").exists());
}

#[test]
fn stale_baked_deps_force_a_mirror() {
    let tmp = TempDir::new();
    let source = tmp.path().join("src");
    seed_source(&source, true);
    std::thread::sleep(std::time::Duration::from_millis(50));
    fs::write(source.join("package-lock.json"), "// lock v2\n").unwrap();
    assert!(lock_newer_than_install(&source));
    let mirror = resolve_sidecar_dir(&source, &readonly_options(tmp.path()));
    assert_eq!(mirror, tmp.path().join("photon").join("sidecar"));
    assert_eq!(
        fs::read_to_string(mirror.join("index.mjs")).unwrap(),
        "// index.mjs\n"
    );
}

#[test]
fn mirror_refresh_updates_changed_files_and_keeps_node_modules() {
    let tmp = TempDir::new();
    let source = tmp.path().join("src");
    seed_source(&source, false);
    let mirror = resolve_sidecar_dir(&source, &readonly_options(tmp.path()));

    fs::create_dir_all(mirror.join("node_modules")).unwrap();
    fs::write(mirror.join("node_modules").join("installed.txt"), "x").unwrap();
    fs::write(source.join("index.mjs"), "// index.mjs v2\n").unwrap();

    assert_eq!(
        resolve_sidecar_dir(&source, &readonly_options(tmp.path())),
        mirror
    );
    assert_eq!(
        fs::read_to_string(mirror.join("index.mjs")).unwrap(),
        "// index.mjs v2\n"
    );
    assert!(mirror.join("node_modules").join("installed.txt").exists());
}

#[test]
fn mirror_carries_npmrc_and_skips_files_not_shipped_in_the_source() {
    let tmp = TempDir::new();
    let source = tmp.path().join("src");
    seed_source(&source, false);
    fs::write(source.join(".npmrc"), "min-release-age=14\n").unwrap();
    let mirror = resolve_sidecar_dir(&source, &readonly_options(tmp.path()));
    assert_eq!(
        fs::read_to_string(mirror.join(".npmrc")).unwrap(),
        "min-release-age=14\n"
    );

    let partial = TempDir::new();
    let partial_source = partial.path().join("src");
    fs::create_dir_all(&partial_source).unwrap();
    fs::write(partial_source.join("index.mjs"), "// only file\n").unwrap();
    let partial_mirror = resolve_sidecar_dir(&partial_source, &readonly_options(partial.path()));
    assert!(partial_mirror.join("index.mjs").exists());
    assert!(!partial_mirror.join("package.json").exists());
}

#[test]
fn a_failed_mirror_falls_back_to_the_read_only_source() {
    let tmp = TempDir::new();
    let source = tmp.path().join("src");
    seed_source(&source, false);
    let blocked_home = tmp.path().join("not-a-dir");
    fs::write(&blocked_home, "occupied").unwrap();
    assert_eq!(
        resolve_sidecar_dir(&source, &readonly_options(&blocked_home)),
        source
    );
}

#[test]
fn sealed_bundle_is_never_probed_and_mirrors_instead() {
    let tmp = TempDir::new();
    let bundle = tmp.path().join("Hermes.app").join("Contents").join("agent-payload");
    let source = bundle.join("plugins").join("platforms").join("photon").join("sidecar");
    seed_source(&source, false);
    fs::write(
        bundle.join("install-stamp.json"),
        r#"{"payload":"bundled","distribution":"desktop-app"}"#,
    )
    .unwrap();

    assert!(is_in_sealed_bundle(&source));
    assert!(!dir_writable(&source));
    let home = tmp.path().join("home");
    let mirror = resolve_sidecar_dir(&source, &readonly_options(&home));
    assert_eq!(mirror, home.join("photon").join("sidecar"));
    assert!(mirror.join("index.mjs").exists());
    assert!(!source.join(".hermes-write-probe").exists());
}

#[test]
fn sealed_bundle_with_fresh_baked_deps_runs_in_place() {
    let tmp = TempDir::new();
    let bundle = tmp.path().join("Hermes.app").join("Contents");
    let source = bundle.join("sidecar");
    seed_source(&source, true);
    fs::write(
        bundle.join("install-stamp.json"),
        r#"{"payload":"bundled"}"#,
    )
    .unwrap();
    let lock = source.join("package-lock.json");
    let marker = source.join("node_modules").join(".package-lock.json");
    std::thread::sleep(std::time::Duration::from_millis(50));
    fs::write(&marker, "{}").unwrap();
    assert!(fs::metadata(&lock).is_ok() && fs::metadata(&marker).is_ok());

    assert_eq!(
        resolve_sidecar_dir(&source, &readonly_options(tmp.path())),
        source
    );
    assert!(!source.join(".hermes-write-probe").exists());
}

#[test]
fn a_source_checkout_is_not_a_sealed_bundle_even_with_a_stamp() {
    let tmp = TempDir::new();
    let source = tmp.path().join("src");
    seed_source(&source, false);
    fs::create_dir_all(tmp.path().join(".git")).unwrap();
    fs::write(
        tmp.path().join("install-stamp.json"),
        r#"{"payload":"bundled"}"#,
    )
    .unwrap();
    assert!(!is_in_sealed_bundle(&source));
}

#[test]
fn refused_bundle_deps_message_names_home_not_npm() {
    let message = sealed_bundle_deps_missing(Path::new("/opt/app/sidecar"));
    assert!(message.contains("/opt/app/sidecar is inside the desktop app"));
    assert!(message.contains("HERMES_HOME/photon/sidecar failed"));
    assert!(message.contains("make HERMES_HOME writable and retry"));
}

#[test]
fn resolver_caches_first_answer_and_derives_the_npm_error_log() {
    let tmp = TempDir::new();
    let source = tmp.path().join("src");
    seed_source(&source, false);
    let other = tmp.path().join("other");
    let resolver = SidecarResolver::new();
    assert_eq!(resolver.sidecar_dir(|| source.clone()), source);
    assert_eq!(
        resolver.sidecar_dir(|| other.clone()),
        source,
        "resolution happens once, on first use"
    );
    assert_eq!(
        resolver.npm_error_log(None),
        source.join(".photon-npm-error.log")
    );

    let overridden = SidecarResolver::new();
    let log = tmp.path().join("custom-error.log");
    overridden.sidecar_dir(|| source.clone());
    assert_eq!(overridden.npm_error_log(Some(log.clone())), log);
}

