//! Parity oracles for the desktop dependency snapshot descriptor.
//!
//! Mirrors upstream tests/scripts/test_desktop_build_cache.py @ a6d60ed:
//! the transport describes candidates without bootstrapping their owners,
//! keys follow dependency inputs (not checkout identity), new modules in a
//! preparation package miss the input cache, and private state can never be
//! selected as a reusable cache root.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use hermes_tools::desktop_build_cache::{
    cache_path, current_target, describe_cache, format_file_commands, input_files, section_keys,
    CACHE_DOMAINS,
};

static ENV_LOCK: Mutex<()> = Mutex::new(());

struct EnvGuard {
    key: &'static str,
    old: Option<String>,
}

impl EnvGuard {
    fn set(key: &'static str, value: impl AsRef<std::ffi::OsStr>) -> Self {
        let old = std::env::var(key).ok();
        unsafe {
            std::env::set_var(key, value);
        }
        Self { key, old }
    }

    fn remove(key: &'static str) -> Self {
        let old = std::env::var(key).ok();
        unsafe {
            std::env::remove_var(key);
        }
        Self { key, old }
    }
}

impl Drop for EnvGuard {
    fn drop(&mut self) {
        match &self.old {
            Some(v) => unsafe {
                std::env::set_var(self.key, v);
            },
            None => unsafe {
                std::env::remove_var(self.key);
            },
        }
    }
}

const LOCK: &str = "lockfileVersion: '9.0'\n\nsettings:\n  autoInstallPeers: true\n  excludeLinksFromLockfile: false\n\nimporters:\n\n  .: {}\n\n  apps/editor:\n    dependencies:\n      helper:\n        specifier: workspace:*\n        version: link:../../ui/packages/helper\n\n  ui/packages/helper: {}\n";

fn write_file(path: &Path, contents: &str) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(path, contents).unwrap();
}

fn source_tree(root: &Path) -> PathBuf {
    std::fs::create_dir_all(root).unwrap();
    for package in ["", "apps/editor", "ui/packages/helper"] {
        let dir = root.join(package);
        std::fs::create_dir_all(&dir).unwrap();
        let name = if package.is_empty() { "root" } else { package };
        write_file(
            &dir.join("package.json"),
            &format!(r#"{{"name":{name:?}}}"#),
        );
    }
    write_file(
        &root.join("pnpm-workspace.yaml"),
        "packages:\n  - apps/*\n  - ui/packages/*\n",
    );
    write_file(&root.join("pnpm-lock.yaml"), LOCK);
    for name in [
        "pyproject.toml",
        "uv.lock",
        "pm/lock.json",
        "pm/pyproject.toml",
        "pm/uv.lock",
    ] {
        write_file(&root.join(name), "fixture");
    }
    root.to_path_buf()
}

fn unique_base(tag: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    std::env::temp_dir().join(format!("dbc_{tag}_{}_{}", std::process::id(), nanos))
}

#[test]
fn stdlib_description_has_stable_allowlisted_paths() {
    let _lock = ENV_LOCK.lock().unwrap();
    let base = unique_base("stable");
    let source = base.join("source with spaces");
    let cache = base.join("reusable inputs");
    let home = base.join("private-home");
    source_tree(&source);
    let _hermes = EnvGuard::set("HERMES_HOME", &home);
    let _run = EnvGuard::set("GITHUB_RUN_ID", "123");
    let _attempt = EnvGuard::set("GITHUB_RUN_ATTEMPT", "2");
    let _job = EnvGuard::set("GITHUB_JOB", "desktop");
    let _img_os = EnvGuard::remove("ImageOS");
    let _img_ver = EnvGuard::remove("ImageVersion");

    let first = describe_cache(&source, &cache, "desktop-production", None).unwrap();
    let expected: BTreeSet<String> = CACHE_DOMAINS
        .iter()
        .map(|d| cache.join(d).to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        first.paths.iter().cloned().collect::<BTreeSet<_>>(),
        expected
    );
    assert_eq!(first.target, current_target().unwrap());
    assert!(!cache.exists());
    assert!(!home.exists());

    let rendered = format_file_commands(&[
        ("cache-key", &first.key),
        ("cache-paths", &serde_json::to_string(&first.paths).unwrap()),
        ("input-prefix", &first.restore_keys[0]),
        ("restore-prefix", &first.restore_keys[1]),
    ])
    .unwrap();
    let mut values = std::collections::HashMap::new();
    for line in rendered.lines() {
        let (k, v) = line.split_once('=').unwrap();
        values.insert(k, v);
    }
    assert_eq!(values["cache-key"], first.key);
    assert_eq!(
        serde_json::from_str::<Vec<String>>(values["cache-paths"]).unwrap(),
        first.paths
    );
    assert_eq!(values["restore-prefix"], first.restore_keys[1]);
    assert_eq!(values["input-prefix"], first.restore_keys[0]);

    for path in &expected {
        std::fs::create_dir_all(path).unwrap();
    }
    let warm = describe_cache(&source, &cache, "desktop-production", None).unwrap();
    assert_eq!(warm, first, "paths cannot depend on cache existence");

    drop(_hermes);
    drop(_run);
    drop(_attempt);
    drop(_job);
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn keys_follow_dependency_inputs_not_checkout_or_release_identity() {
    let _lock = ENV_LOCK.lock().unwrap();
    let base = unique_base("inputs");
    let source = base.join("source");
    let cache = base.join("cache");
    source_tree(&source);
    let _hermes = EnvGuard::remove("HERMES_HOME");
    let _run = EnvGuard::set("GITHUB_RUN_ID", "123");
    let _attempt = EnvGuard::set("GITHUB_RUN_ATTEMPT", "2");
    let _job = EnvGuard::set("GITHUB_JOB", "desktop");
    let _img_os = EnvGuard::remove("ImageOS");
    let _img_ver = EnvGuard::remove("ImageVersion");

    let first = describe_cache(&source, &cache, "desktop-production", None).unwrap();
    write_file(&source.join("frontend.ts"), "new UI");
    let _sha = EnvGuard::set("GITHUB_SHA", "new-commit");
    let _tag = EnvGuard::set("GITHUB_REF", "refs/tags/v9.0.0");
    assert_eq!(
        describe_cache(&source, &cache, "desktop-production", None).unwrap(),
        first
    );
    drop(_sha);
    drop(_tag);

    for relative in [
        "apps/editor/package.json",
        "ui/packages/helper/package.json",
        "pnpm-lock.yaml",
        "pnpm-workspace.yaml",
        "pm/lock.json",
        "uv.lock",
        "scripts/build/node-deps.mjs",
        "apps/desktop/scripts/stage-native-deps.mjs",
        "scripts/bundles/desktop_prepare.py",
        "scripts/bundles/native_prepared.py",
        "apps/desktop/scripts/prepared-native-deps.mjs",
        "pm/build_operations.py",
    ] {
        let path = source.join(relative);
        let old = std::fs::read(&path).ok();
        let mut next = old.clone().unwrap_or_default();
        next.extend_from_slice(b"\n");
        write_file(&path, &String::from_utf8_lossy(&next));
        let changed = describe_cache(&source, &cache, "desktop-production", None).unwrap();
        assert_ne!(
            changed.restore_keys[0], first.restore_keys[0],
            "{relative} must miss the input cache"
        );
        assert_eq!(
            changed.restore_keys[1], first.restore_keys[1],
            "unaffected domains remain restorable"
        );
        match old {
            Some(bytes) => std::fs::write(&path, bytes).unwrap(),
            None => std::fs::remove_file(&path).unwrap(),
        }
    }

    let _other_run = EnvGuard::set("GITHUB_RUN_ID", "other-run");
    let rerun = describe_cache(&source, &cache, "desktop-production", None).unwrap();
    assert_ne!(rerun.key, first.key);
    assert_eq!(rerun.restore_keys, first.restore_keys);

    let _image = EnvGuard::set("ImageVersion", "different-image");
    assert_ne!(
        describe_cache(&source, &cache, "desktop-production", None)
            .unwrap()
            .restore_keys[1],
        first.restore_keys[1]
    );
    assert_ne!(
        describe_cache(&source, &cache, "payload-only", None)
            .unwrap()
            .restore_keys[1],
        rerun.restore_keys[1]
    );

    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn new_module_in_preparation_package_misses_input_cache() {
    let _lock = ENV_LOCK.lock().unwrap();
    let _hermes = EnvGuard::remove("HERMES_HOME");
    let _img_os = EnvGuard::remove("ImageOS");
    let _img_ver = EnvGuard::remove("ImageVersion");
    for package in [
        "scripts/bundles",
        "scripts/build",
        "pm",
        "apps/desktop/scripts",
    ] {
        let base = unique_base(&format!("glob-{}", package.replace('/', "-")));
        let source = base.join("source");
        source_tree(&source);
        std::fs::create_dir_all(source.join(package)).unwrap();
        let cache = base.join("cache");
        let first = describe_cache(&source, &cache, "desktop-production", None).unwrap();
        write_file(&source.join(package).join("new_helper.py"), "VALUE = 1\n");
        let added = describe_cache(&source, &cache, "desktop-production", None).unwrap();
        assert_ne!(added.restore_keys[0], first.restore_keys[0], "{package}");
        write_file(&source.join(package).join("new_helper.py"), "VALUE = 2\n");
        assert_ne!(
            describe_cache(&source, &cache, "desktop-production", None)
                .unwrap()
                .restore_keys[0],
            added.restore_keys[0]
        );
        let _ = std::fs::remove_dir_all(&base);
    }
}

#[test]
fn cache_roots_cannot_select_private_state_or_unsafe_paths() {
    let _lock = ENV_LOCK.lock().unwrap();
    let base = unique_base("roots");
    let source = base.join("source");
    source_tree(&source);
    let home = base.join("home");
    let _hermes = EnvGuard::set("HERMES_HOME", &home);

    let err = describe_cache(&source, &home, "test", None).unwrap_err();
    assert!(err.to_string().contains("HERMES_HOME"), "{err}");

    let err = describe_cache(&source, &base.join("*"), "test", None).unwrap_err();
    assert!(err.to_string().contains("path"), "{err}");

    let err = describe_cache(&source, &base.join("cache"), "test\nOTHER=value", None)
        .unwrap_err();
    assert!(err.to_string().contains("producer"), "{err}");

    assert!(cache_path(Path::new("relative/cache")).is_err());
    assert!(format_file_commands(&[("k", "a\nb")]).is_err());

    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn job_state_cannot_be_nested_in_transport_domain() {
    let _lock = ENV_LOCK.lock().unwrap();
    let base = unique_base("work");
    let source = base.join("source");
    let cache = base.join("cache");
    source_tree(&source);
    let _hermes = EnvGuard::remove("HERMES_HOME");
    let err = describe_cache(&source, &cache, "test", Some(&cache.join("native/job")))
        .unwrap_err();
    assert!(err.to_string().contains("work"), "{err}");
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn private_home_and_source_cannot_be_children_of_cached_roots() {
    let _lock = ENV_LOCK.lock().unwrap();
    let base = unique_base("private");
    let source = base.join("source");
    let cache = base.join("cache");
    source_tree(&source);
    let nested_home = cache.join("native/private");
    let _hermes = EnvGuard::set("HERMES_HOME", &nested_home);
    let err = describe_cache(&source, &cache, "test", None).unwrap_err();
    assert!(err.to_string().contains("HERMES_HOME"), "{err}");
    drop(_hermes);

    let home = base.join("home");
    let _hermes = EnvGuard::set("HERMES_HOME", &home);
    std::fs::create_dir_all(cache.join("tools")).unwrap();
    let nested = cache.join("tools/source");
    source_tree(&nested);
    let err = describe_cache(&nested, &cache, "test", None).unwrap_err();
    assert!(err.to_string().contains("source"), "{err}");
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn section_keys_reads_importer_names() {
    let keys = section_keys(LOCK, "importers").unwrap();
    assert_eq!(keys, vec![".", "apps/editor", "ui/packages/helper"]);
    assert!(section_keys(LOCK, "missing").unwrap().is_empty());
    assert!(section_keys("lockfileVersion: '8.0'\n", "importers").is_err());
}

#[test]
fn input_files_cover_importers_and_preparation_globs() {
    let _lock = ENV_LOCK.lock().unwrap();
    let base = unique_base("files");
    let source = base.join("source");
    source_tree(&source);
    write_file(&source.join("pm/extra.py"), "x = 1\n");
    let files = input_files(&source, &[".".to_owned(), "apps/editor".to_owned()]);
    assert!(files.contains(&"package.json".to_owned()));
    assert!(files.contains(&"apps/editor/package.json".to_owned()));
    assert!(files.contains(&"pm/extra.py".to_owned()));
    assert!(files.contains(&"pnpm-lock.yaml".to_owned()));
    let mut sorted = files.clone();
    sorted.sort();
    assert_eq!(files, sorted);
    let _ = std::fs::remove_dir_all(&base);
}
