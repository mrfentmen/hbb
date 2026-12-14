//! Parity oracles for `scripts/bundles/desktop_toolchain.py` @ `a6d60ed`.
//!
//! Upstream: `tests/scripts/test_desktop_toolchain.py` (376 LOC). Every
//! behavior this module owns is pinned below: environment isolation without
//! caller/process mutation, the job-local Rust sdist root, the isolated
//! child preparation round-trip, PM native pins with a separate cache, and
//! the native cache identity (compiler/SDK/OpenSSL tracking, relocation
//! portability, MAX_PATH room, and toolchain stability without VsDevCmd).
//!
//! Not ported: `test_packaging_preserves_keychain_home...` targets
//! `scripts/bundles/desktop_inputs.packaging_environment`, which belongs to
//! the desktop_inputs lane (only its `bootstrap_environment` setup is ours,
//! already pinned here); `test_bootstrap_real_pm...` needs a live PM
//! checkout as its oracle; the `platform.platform()` stdlib-cache warm-up
//! lines have no equivalent (this crate holds no global platform cache).
//!
//! No executable check is run by the agent: `cargo test` is deferred to CI.

use hermes_tools::bundles_desktop_toolchain::{
    MsvcIdentity, NativeHost, ProbeOutput, ToolchainPm, bootstrap_environment,
    msvc_identity, native_cache_path, prepare_tools, run_preparation_with_env,
};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

fn process_env_map() -> HashMap<String, String> {
    std::env::vars().collect()
}

fn path_string(path: &Path) -> String {
    path.as_os_str().to_string_lossy().into_owned()
}

/// Fake [`NativeHost`]: fixed target/host/libc plus a scripted probe and an
/// MSVC mode (fixed identity, or the real lookup over the scripted probe).
struct FakeHost {
    target: String,
    host: String,
    libc: (String, String),
    msvc: MsvcMode,
    probe: Box<dyn Fn(&[String], &HashMap<String, String>) -> Option<ProbeOutput>>,
}

enum MsvcMode {
    Fixed(Option<MsvcIdentity>),
    Real,
}

impl NativeHost for FakeHost {
    fn target(&self) -> String {
        self.target.clone()
    }

    fn host_platform(&self) -> String {
        self.host.clone()
    }

    fn libc_ver(&self) -> (String, String) {
        self.libc.clone()
    }

    fn probe(
        &self,
        command: &[String],
        env: &HashMap<String, String>,
    ) -> Option<ProbeOutput> {
        (self.probe)(command, env)
    }

    fn msvc_identity(&self, env: &HashMap<String, String>) -> Option<MsvcIdentity> {
        match &self.msvc {
            MsvcMode::Fixed(identity) => identity.clone(),
            MsvcMode::Real => msvc_identity(env, &|command| self.probe(command, env)),
        }
    }
}

fn linux_host(
    probe: impl Fn(&[String], &HashMap<String, String>) -> Option<ProbeOutput> + 'static,
) -> FakeHost {
    FakeHost {
        target: "linux-x64".to_string(),
        host: "Linux test 1.0 x86_64".to_string(),
        libc: ("glibc".to_string(), "2.35".to_string()),
        msvc: MsvcMode::Fixed(None),
        probe: Box::new(probe),
    }
}

#[test]
fn bootstrap_environment_isolates_owned_paths_without_mutating_caller() {
    let dir = tempfile::tempdir().expect("tempdir");
    let source = dir.path().join("source");
    let work = dir.path().join("work");
    let cache = dir.path().join("cache");
    let live = dir.path().join("live-user");
    let live_joined = |name: &str| path_string(&live.join(name));
    let mut inherited = HashMap::new();
    inherited.insert("HOME".to_string(), path_string(&live));
    inherited.insert("USERPROFILE".to_string(), path_string(&live));
    inherited.insert("LOCALAPPDATA".to_string(), live_joined("AppData/Local"));
    inherited.insert("APPDATA".to_string(), live_joined("AppData/Roaming"));
    inherited.insert("HERMES_HOME".to_string(), live_joined("profile"));
    inherited.insert("HERMES_RUNTIME_DIR".to_string(), live_joined("tools"));
    inherited.insert("HERMES_INSTALL_ROOT".to_string(), live_joined("installed"));
    inherited.insert("HERMES_PAYLOAD_ROOT".to_string(), live_joined("payload"));
    inherited.insert("HERMES_PAYLOAD_TAG".to_string(), "v1.2.3".to_string());
    inherited.insert("HERMES_BUILD_COMMIT".to_string(), "a".repeat(40));
    inherited.insert("HERMES_SITE".to_string(), live_joined("site"));
    inherited.insert("HERMES_PYTHON_SRC_ROOT".to_string(), live_joined("repo"));
    inherited.insert("HERMES_PYTHON".to_string(), live_joined("python"));
    inherited.insert("HERMES_NODE".to_string(), live_joined("node"));
    inherited.insert("HERMES_PROFILE".to_string(), "live".to_string());
    inherited.insert("HERMES_REAL_HOME".to_string(), path_string(&live));
    inherited.insert("HERMES_BUNDLED_SKILLS".to_string(), live_joined("skills"));
    inherited.insert("HERMES_OPTIONAL_MCPS".to_string(), live_joined("mcps"));
    inherited.insert("VIRTUAL_ENV".to_string(), live_joined("venv"));
    inherited.insert("PYTHONHOME".to_string(), live_joined("python-home"));
    inherited.insert("PYTHONPATH".to_string(), live_joined("site"));
    inherited.insert("UV_CACHE_DIR".to_string(), live_joined("uv-cache"));
    inherited.insert("npm_config_cache".to_string(), live_joined("npm-cache"));
    inherited.insert(
        "pnpm_config_store_dir".to_string(),
        live_joined("pnpm-store"),
    );
    inherited.insert(
        "PNPM_CONFIG_STATE_DIR".to_string(),
        live_joined("pnpm-state"),
    );
    inherited.insert("npm_execpath".to_string(), live_joined("foreign-npm.js"));
    inherited.insert(
        "NPM_CONFIG_USERCONFIG".to_string(),
        live_joined("credentials.npmrc"),
    );
    inherited.insert("CARGO_HOME".to_string(), live_joined("custom-cargo"));
    inherited.insert("RUSTUP_HOME".to_string(), live_joined("custom-rustup"));
    inherited.insert(
        "PATH".to_string(),
        std::env::var("PATH").unwrap_or_default(),
    );
    inherited.insert("SIGNING_TOKEN".to_string(), "inherited-not-serialized".to_string());
    let before = inherited.clone();
    let process_before = process_env_map();
    let environment = bootstrap_environment(&source, &work, &cache, &inherited);
    assert_eq!(inherited, before);
    assert_eq!(process_env_map(), process_before);
    assert_eq!(environment["CARGO_HOME"], inherited["CARGO_HOME"]);
    assert_eq!(environment["RUSTUP_HOME"], inherited["RUSTUP_HOME"]);
    for key in [
        "HOME",
        "USERPROFILE",
        "LOCALAPPDATA",
        "APPDATA",
        "HERMES_HOME",
        "XDG_CONFIG_HOME",
        "XDG_CACHE_HOME",
    ] {
        assert!(
            Path::new(&environment[key]).starts_with(&work),
            "{key} escapes work"
        );
    }
    assert_eq!(
        Path::new(&environment["HERMES_RUNTIME_DIR"]),
        cache.join("tools")
    );
    assert_eq!(
        Path::new(&environment["UV_CACHE_DIR"]),
        cache.join("python/runtime")
    );
    assert_eq!(
        Path::new(&environment["pnpm_config_store_dir"]),
        cache.join("pnpm/store")
    );
    assert!(!environment.contains_key("PNPM_CONFIG_STATE_DIR"));
    assert!(!environment.contains_key("npm_config_cache"));
    assert!(!environment.contains_key("npm_execpath"));
    assert!(!environment.contains_key("NPM_CONFIG_USERCONFIG"));
    assert!(!environment.contains_key("npm_config_globalconfig"));
    assert_eq!(
        environment["npm_config_userconfig"],
        if cfg!(windows) { "nul" } else { "/dev/null" }
    );
    assert_eq!(
        environment["HERMES_PYTHON_SRC_ROOT"],
        path_string(&source)
    );
    for key in [
        "HERMES_INSTALL_ROOT",
        "HERMES_PAYLOAD_ROOT",
        "HERMES_PAYLOAD_TAG",
        "HERMES_BUILD_COMMIT",
        "HERMES_SITE",
        "HERMES_PROFILE",
        "HERMES_REAL_HOME",
        "HERMES_PYTHON",
        "HERMES_NODE",
        "HERMES_BUNDLED_SKILLS",
        "HERMES_OPTIONAL_MCPS",
        "VIRTUAL_ENV",
        "PYTHONHOME",
        "PYTHONPATH",
    ] {
        assert!(!environment.contains_key(key), "{key} leaked");
    }
    assert_eq!(environment["SIGNING_TOKEN"], inherited["SIGNING_TOKEN"]);
    assert_eq!(environment["PATH"], inherited["PATH"]);
    assert!(!work.exists(), "forming the child environment is pure");

    let mut live_home = HashMap::new();
    live_home.insert("HOME".to_string(), path_string(&live));
    live_home.insert("USERPROFILE".to_string(), path_string(&live));
    let defaults = bootstrap_environment(&source, &work, &cache, &live_home);
    assert_eq!(defaults["CARGO_HOME"], path_string(&live.join(".cargo")));
    assert_eq!(defaults["RUSTUP_HOME"], path_string(&live.join(".rustup")));

    let mut mixed = HashMap::new();
    mixed.insert("Home".to_string(), path_string(&live));
    mixed.insert("UserProfile".to_string(), path_string(&live));
    mixed.insert("LocalAppData".to_string(), "live-local".to_string());
    mixed.insert("Hermes_Home".to_string(), "live-profile".to_string());
    mixed.insert("Hermes_Runtime_Dir".to_string(), "live-store".to_string());
    mixed.insert("Cargo_Home".to_string(), "custom-cargo".to_string());
    mixed.insert("Rustup_Home".to_string(), "custom-rustup".to_string());
    mixed.insert("NPM_CONFIG_CACHE".to_string(), "live-npm".to_string());
    mixed.insert(
        "Path".to_string(),
        std::env::var("PATH").unwrap_or_default(),
    );
    mixed.insert(
        "PNPM_CONFIG_STORE_DIR".to_string(),
        "live-pnpm-store".to_string(),
    );
    let mixed = bootstrap_environment(&source, &work, &cache, &mixed);
    assert_eq!(mixed["CARGO_HOME"], "custom-cargo");
    assert_eq!(mixed["RUSTUP_HOME"], "custom-rustup");
    assert_eq!(
        mixed.keys().filter(|k| k.to_uppercase() == "HOME").count(),
        1
    );
    assert_eq!(
        mixed
            .keys()
            .filter(|k| k.to_uppercase() == "HERMES_RUNTIME_DIR")
            .count(),
        1
    );
    assert_eq!(
        mixed
            .keys()
            .filter(|k| k.to_uppercase() == "PNPM_CONFIG_STORE_DIR")
            .collect::<Vec<_>>(),
        ["pnpm_config_store_dir"]
    );
}

#[test]
fn rust_sdists_build_outside_the_nested_uv_cache() {
    // Windows link.exe has no long-path support: target/ inside uv's sdist
    // entry under the cache exceeded MAX_PATH (LNK1104) when obstore compiled.
    let dir = tempfile::tempdir().expect("tempdir");
    let source = dir.path().join("source");
    let work = dir.path().join("work");
    let cache = dir.path().join("cache");
    let mut env = HashMap::new();
    env.insert(
        "CARGO_TARGET_DIR".to_string(),
        path_string(&cache.join("python/runtime/x")),
    );
    let env = bootstrap_environment(&source, &work, &cache, &env);
    let target = PathBuf::from(&env["CARGO_TARGET_DIR"]);
    assert_eq!(target.parent().expect("parent"), work);
    assert!(
        !target.starts_with(&cache),
        "sdist builds must not nest under the cache"
    );
}

#[cfg(windows)]
#[test]
fn windows_uv_cache_is_a_short_junction_into_the_transported_cache() {
    // uv nests sdist builds ~200 characters below its root; under the deep
    // transported cache, setuptools/maturin link outputs passed MAX_PATH
    // (LNK1104) on win32-x64/arm64.
    use hermes_tools::bundles_desktop_toolchain::short_alias;

    let dir = tempfile::tempdir().expect("tempdir");
    let first = dir.path().join("desktop-inputs/python/runtime/a");
    let second = dir.path().join("desktop-inputs/python/runtime/b");
    std::fs::create_dir_all(&first).expect("first");
    std::fs::write(first.join("wheel"), "kept").expect("wheel");
    let link = dir.path().join("work").join("uv");
    std::fs::create_dir_all(link.parent().expect("parent")).expect("parent");
    assert_eq!(short_alias(&first, &link).expect("alias"), link);
    std::fs::write(link.join("built"), "cached").expect("built");
    assert_eq!(
        std::fs::read_to_string(first.join("built")).expect("read"),
        "cached"
    );
    // Re-preparing re-points the alias; cached bytes stay put.
    short_alias(&second, &link).expect("re-alias");
    assert_eq!(
        link.canonicalize().expect("canonical"),
        second.canonicalize().expect("canonical second")
    );
    assert_eq!(
        std::fs::read_to_string(first.join("wheel")).expect("kept"),
        "kept"
    );
}

fn find_python() -> PathBuf {
    let path = std::env::var("PATH").unwrap_or_default();
    let delim = if cfg!(windows) { ';' } else { ':' };
    for dir in path.split(delim) {
        for name in ["python3", "python"] {
            let candidate = Path::new(dir).join(if cfg!(windows) {
                format!("{name}.exe")
            } else {
                name.to_string()
            });
            if candidate.is_file() {
                return candidate;
            }
        }
    }
    panic!("python3/python not on PATH; required for isolated-child parity test");
}

const FAKE_RUNTIME_PY: &str = "import os, sys\nfrom pathlib import Path\nassert Path(os.environ['HOME']).name == 'home'\nassert 'HERMES_INSTALL_ROOT' not in os.environ\nassert sys.flags.isolated and sys.flags.no_site\ndef runtime_command(script, args, *, cache):\n    assert cache == Path(os.environ['UV_CACHE_DIR'])\n    return [sys.executable, '-I', '-B', str(script), *args]\n";

const FAKE_WORKER_PY: &str = "import json, os, sys\nfrom pathlib import Path\nassert sys.argv[1] == '--request' and sys.argv[3:] == ['--worker']\nimport ssl\nassert ssl.SSLContext.__module__.startswith('truststore')\nrequest = json.loads(Path(sys.argv[2]).read_text())\nassert os.environ['HERMES_RUNTIME_DIR'] == request['tools']\nPath(request['receipt']).write_text(str(Path.cwd()))\nsys.exit(request['exit_code'])\n";

/// Upstream `test_run_preparation_bootstraps_before_worker_in_isolated_child`,
/// exit codes 0 and 7: a bootstrap double runs in a REAL child whose imports
/// are already isolated instead of redirected in the parent process.
#[test]
fn run_preparation_bootstraps_before_worker_in_isolated_child() {
    for exit_code in [0, 7] {
        let dir = tempfile::tempdir().expect("tempdir");
        // Spaces prove argv survives intact through the launcher.
        let source = dir.path().join("source space");
        let work = dir.path().join("work");
        let cache = dir.path().join("cache");
        std::fs::create_dir_all(source.join("pm")).expect("pm dir");
        std::fs::write(source.join("pm/__init__.py"), "").expect("pm init");
        std::fs::write(source.join("pm/runtime.py"), FAKE_RUNTIME_PY).expect("runtime");
        let worker_dir = source.join("scripts/bundles");
        std::fs::create_dir_all(&worker_dir).expect("worker dir");
        std::fs::write(worker_dir.join("desktop_prepare.py"), FAKE_WORKER_PY)
            .expect("worker");
        let request_file = dir.path().join("request space.json");
        let receipt = dir.path().join("worker-ran");
        std::fs::write(
            &request_file,
            serde_json::json!({
                "receipt": path_string(&receipt),
                "tools": path_string(&cache.join("tools")),
                "exit_code": exit_code,
            })
            .to_string(),
        )
        .expect("request");
        let mut env = process_env_map();
        env.insert(
            "HERMES_INSTALL_ROOT".to_string(),
            path_string(&dir.path().join("live-install")),
        );
        let process_before = process_env_map();
        let code = run_preparation_with_env(
            &find_python(),
            &source,
            &work,
            &cache,
            &request_file,
            None,
            &env,
        )
        .expect("run_preparation");
        assert_eq!(code, exit_code);
        assert_eq!(process_env_map(), process_before);
        let mut raw = std::fs::read(&receipt).expect("receipt");
        if raw.starts_with(b"\xEF\xBB\xBF") {
            raw.drain(..3);
        }
        assert_eq!(
            String::from_utf8(raw).expect("receipt utf-8"),
            path_string(&source)
        );
    }
}

struct FakePm {
    target: String,
    store: PathBuf,
    binaries: HashMap<String, PathBuf>,
    acquired: Vec<String>,
    native_calls: Vec<(PathBuf, PathBuf, HashMap<String, String>)>,
    native_result: HashMap<String, String>,
    cache_partition: PathBuf,
}

impl ToolchainPm for FakePm {
    fn store_root(&self) -> PathBuf {
        self.store.clone()
    }

    fn current_target(&self) -> String {
        self.target.clone()
    }

    fn ensure(&mut self, name: &str, explicit: bool) {
        assert!(explicit, "pm.ensure must be explicit");
        self.acquired.push(name.to_string());
    }

    fn installed_binary(&self, name: &str) -> Option<PathBuf> {
        self.binaries.get(name).cloned()
    }

    fn env_for(
        &self,
        names: &[&str],
        base_env: &HashMap<String, String>,
    ) -> HashMap<String, String> {
        assert_eq!(names, ["python", "pnpm"]);
        let mut env = base_env.clone();
        env.insert("PATH".to_string(), "pm-tools".to_string());
        env
    }

    fn prepare_windows_environment(
        &mut self,
        source: &Path,
        state: &Path,
        env: &HashMap<String, String>,
    ) -> HashMap<String, String> {
        self.native_calls
            .push((source.to_path_buf(), state.to_path_buf(), env.clone()));
        self.native_result.clone()
    }

    fn native_cache_path(&self, _cache: &Path, _env: &HashMap<String, String>) -> PathBuf {
        self.cache_partition.clone()
    }
}

fn prepare_fake_pm(dir: &Path, target: &str) -> (FakePm, HashMap<String, String>) {
    let work = dir.join("work");
    let cache = dir.join("cache");
    let source = dir.join("source");
    let mut binaries = HashMap::new();
    for name in ["python", "node"] {
        let binary = cache.join("tools").join(name).join("bin").join(name);
        std::fs::create_dir_all(binary.parent().expect("bin dir")).expect("bin dir");
        std::fs::write(&binary, "").expect("binary");
        binaries.insert(name.to_string(), binary);
    }
    let env = bootstrap_environment(&source, &work, &cache, &process_env_map());
    let partition = cache.join("python/runtime/native-identity");
    let mut native_result = env.clone();
    native_result.insert(
        "OPENSSL_DIR".to_string(),
        path_string(&cache.join("native/openssl")),
    );
    let pm = FakePm {
        target: target.to_string(),
        store: cache.join("tools"),
        binaries,
        acquired: Vec::new(),
        native_calls: Vec::new(),
        native_result,
        cache_partition: partition,
    };
    (pm, env)
}

#[test]
fn prepare_tools_uses_pm_native_pins_and_separate_cache() {
    let dir = tempfile::tempdir().expect("tempdir");
    let work = dir.path().join("work");
    let cache = dir.path().join("cache");
    let source = dir.path().join("source");
    let (mut pm, env) = prepare_fake_pm(dir.path(), "linux-x64");
    let env_before = env.clone();
    let prepared = prepare_tools(&mut pm, &source, &work, &cache, &env).expect("prepare");
    assert_eq!(pm.acquired, vec!["uv".to_string(), "pnpm".to_string()]);
    assert_eq!(prepared.python, pm.binaries["python"]);
    assert_eq!(prepared.node, pm.binaries["node"]);
    assert_eq!(
        prepared.env["HERMES_PYTHON"],
        path_string(&pm.binaries["python"])
    );
    assert_eq!(prepared.env["HERMES_NODE"], path_string(&pm.binaries["node"]));
    assert_eq!(prepared.env["PATH"], "pm-tools");
    let uv_cache = PathBuf::from(&prepared.env["UV_CACHE_DIR"]);
    assert_eq!(uv_cache, cache.join("python/runtime/native-identity"));
    #[cfg(windows)]
    assert_eq!(uv_cache, work.join("uv"), "builds run under the short junction");
    assert_eq!(env, env_before, "prepare must not mutate its input");
    assert!(pm.native_calls.is_empty());

    // win32-arm64 routes through the Windows prerequisite environment.
    let (mut pm, env) = prepare_fake_pm(dir.path(), "win32-arm64");
    let prepared = prepare_tools(&mut pm, &source, &work, &cache, &env).expect("arm64");
    assert_eq!(pm.native_calls.len(), 1);
    assert!(
        pm.native_calls[0].1.starts_with(cache.join("native")),
        "provider state stays under the transported cache"
    );
    assert_eq!(
        prepared.env["OPENSSL_DIR"],
        path_string(&cache.join("native/openssl"))
    );

    // darwin names the absent build-host tools without clobbering explicit ones.
    let (mut pm, env) = prepare_fake_pm(dir.path(), "darwin-arm64");
    let prepared = prepare_tools(&mut pm, &source, &work, &cache, &env).expect("darwin");
    assert_eq!(prepared.env["AR"], "/usr/bin/ar");
    assert_eq!(prepared.env["CC"], "clang");
    let mut with_cc = env.clone();
    with_cc.insert("CC".to_string(), "custom-cc".to_string());
    let (mut pm2, _) = prepare_fake_pm(dir.path(), "darwin-arm64");
    let prepared =
        prepare_tools(&mut pm2, &source, &work, &cache, &with_cc).expect("custom cc");
    assert_eq!(prepared.env["CC"], "custom-cc");
}

#[test]
fn prepare_tools_rejects_an_unisolated_store() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (mut pm, env) = prepare_fake_pm(dir.path(), "linux-x64");
    pm.store = dir.path().join("elsewhere");
    let error = prepare_tools(
        &mut pm,
        &dir.path().join("source"),
        &dir.path().join("work"),
        &dir.path().join("cache"),
        &env,
    )
    .expect_err("unisolated store must fail");
    assert_eq!(
        error.to_string(),
        "desktop tools require the isolated preparation worker"
    );
}

#[test]
fn prepare_tools_rejects_a_missing_native_binary() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (mut pm, env) = prepare_fake_pm(dir.path(), "linux-x64");
    std::fs::remove_file(&pm.binaries["node"]).expect("remove node");
    let error = prepare_tools(
        &mut pm,
        &dir.path().join("source"),
        &dir.path().join("work"),
        &dir.path().join("cache"),
        &env,
    )
    .expect_err("missing binary must fail");
    assert_eq!(
        error.to_string(),
        "PM did not prepare a native node executable"
    );
}

fn copy_tree(source: &Path, dest: &Path) {
    for entry in walk_files(source) {
        let relative = entry.strip_prefix(source).expect("prefix");
        let target = dest.join(relative);
        std::fs::create_dir_all(target.parent().expect("parent")).expect("parent");
        std::fs::copy(&entry, &target).expect("copy");
    }
}

fn walk_files(root: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let mut dirs = vec![root.to_path_buf()];
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(&dir).expect("read_dir") {
            let entry = entry.expect("entry");
            let file_type = entry.file_type().expect("type");
            if file_type.is_dir() && !file_type.is_symlink() {
                dirs.push(entry.path());
            } else {
                files.push(entry.path());
            }
        }
    }
    files.sort();
    files
}

#[test]
fn native_cache_identity_tracks_compilers_sdk_and_openssl() {
    let dir = tempfile::tempdir().expect("tempdir");
    let openssl = dir.path().join("openssl");
    std::fs::create_dir_all(openssl.join("include/openssl")).expect("include");
    std::fs::write(openssl.join("include/openssl/opensslv.h"), b"version one")
        .expect("header");
    std::fs::create_dir_all(openssl.join("lib")).expect("lib");
    let library = openssl.join("lib/libcrypto.lib");
    std::fs::write(&library, b"first build").expect("lib");
    std::fs::write(openssl.join("lib/libssl.lib"), b"ssl build").expect("ssl");
    let mut env = HashMap::new();
    env.insert(
        "PATH".to_string(),
        std::env::var("PATH").unwrap_or_default(),
    );
    env.insert("OPENSSL_DIR".to_string(), path_string(&openssl));
    env.insert("WindowsSDKVersion".to_string(), "10.0.1".to_string());
    env.insert("VCToolsVersion".to_string(), "14.1".to_string());
    // The probes must observe exactly the env under test, as upstream asserts
    // `kwargs["env"] == env` on every call.
    let shared: std::sync::Arc<Mutex<HashMap<String, String>>> =
        std::sync::Arc::new(Mutex::new(env.clone()));
    let echoed = std::sync::Arc::clone(&shared);
    let version = std::sync::Arc::new(Mutex::new("compiler one".to_string()));
    let echoed_version = std::sync::Arc::clone(&version);
    let host = linux_host(move |command, got| {
        assert_eq!(got, &echoed.lock().expect("env"));
        let _ = command;
        Some(ProbeOutput {
            code: 0,
            stdout: echoed_version.lock().expect("version").clone(),
            stderr: String::new(),
        })
    });
    let cache = dir.path().join("cache");
    let sync_env = |env: &HashMap<String, String>| {
        *shared.lock().expect("env") = env.clone();
    };
    sync_env(&env);
    let first = native_cache_path(&cache, &env, &host).expect("first");
    assert!(first.starts_with(cache.join("python/runtime")));
    assert_eq!(native_cache_path(&cache, &env, &host).expect("stable"), first);
    // Build-owned locations move across runners; the partition is portable.
    let moved_cache = dir.path().join("relocated-cache");
    let moved_openssl = moved_cache.join("native/openssl");
    copy_tree(&openssl, &cache.join("native/openssl"));
    copy_tree(&openssl, &moved_openssl);
    env.insert(
        "OPENSSL_DIR".to_string(),
        path_string(&cache.join("native/openssl")),
    );
    sync_env(&env);
    let portable = native_cache_path(&cache, &env, &host).expect("portable");
    env.insert("OPENSSL_DIR".to_string(), path_string(&moved_openssl));
    sync_env(&env);
    assert_eq!(
        native_cache_path(&moved_cache, &env, &host)
            .expect("relocated")
            .file_name(),
        portable.file_name()
    );
    env.insert("OPENSSL_DIR".to_string(), path_string(&openssl));
    sync_env(&env);
    *version.lock().expect("version") = "compiler two".to_string();
    let second = native_cache_path(&cache, &env, &host).expect("compiler change");
    assert_ne!(second, first);
    std::fs::write(&library, b"changed build").expect("changed lib");
    let third = native_cache_path(&cache, &env, &host).expect("openssl change");
    assert_ne!(third, second);
    env.insert("WindowsSDKVersion".to_string(), "10.0.2".to_string());
    sync_env(&env);
    assert_ne!(
        native_cache_path(&cache, &env, &host).expect("sdk change"),
        third
    );
    let failing = linux_host(|_, _| None);
    assert_ne!(
        native_cache_path(&cache, &env, &failing).expect("fresh one"),
        native_cache_path(&cache, &env, &failing).expect("fresh two"),
        "unobservable inputs must not share a partition"
    );
}

#[test]
fn native_cache_leaves_room_for_sdist_compiler_outputs() {
    // Replay the Windows CI layout as path data, without faking the host OS:
    // uv builds in its cached sdist and /Fo is relative to that directory.
    for complete in [false, true] {
        let dir = tempfile::tempdir().expect("tempdir");
        let cache = dir.path().join("cache");
        let openssl = cache.join("native/openssl");
        for name in ["include/openssl/opensslv.h", "lib/libcrypto.lib"] {
            let path = openssl.join(name);
            std::fs::create_dir_all(path.parent().expect("parent")).expect("parent");
            std::fs::write(&path, b"native input").expect("input");
        }
        let host = linux_host(move |_, _| {
            if complete {
                Some(ProbeOutput {
                    code: 0,
                    stdout: "compiler identity".to_string(),
                    stderr: String::new(),
                })
            } else {
                None
            }
        });
        let mut env = HashMap::new();
        env.insert("WindowsSDKVersion".to_string(), "10.0.1".to_string());
        env.insert("VCToolsVersion".to_string(), "14.1".to_string());
        env.insert("OPENSSL_DIR".to_string(), path_string(&openssl));
        let selected = native_cache_path(&cache, &env, &host).expect("partition");
        assert!(selected.starts_with(cache.join("python/runtime")));
        let relative: Vec<String> = selected
            .strip_prefix(&cache)
            .expect("prefix")
            .components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect();
        let runner_cache = "D:/a/hermes-agent/hermes-agent/.cache/desktop-inputs";
        let sdist = ["sdists-v9", "pypi", "pilk", "0.2.4", "5b4cbVXt0GPuGQrp", "src"];
        for architecture in ["win-amd64", "win-arm64"] {
            let mut parts = vec![runner_cache.to_string()];
            parts.extend(relative.iter().cloned());
            parts.extend(sdist.iter().map(|s| s.to_string()));
            parts.push(format!("build/temp.{architecture}-cpython-314"));
            parts.push("Release".to_string());
            parts.push("src".to_string());
            parts.push("SKP_SILK_SRC".to_string());
            parts.push("SKP_Silk_NLSF_VQ_rate_distortion_FIX.obj".to_string());
            let rendered = parts.join("\\");
            assert!(rendered.len() < 260, "{rendered}");
        }
    }
}

#[test]
fn native_cache_is_stable_without_a_developer_environment() {
    // win32-x64 never runs VsDevCmd, so VCToolsVersion is unset there. Its
    // built wheels must still land in one partition per toolchain, not a fresh
    // one per run. The resolver finds vswhere in the installer directory.
    let dir = tempfile::tempdir().expect("tempdir");
    let install = dir.path().join("vs");
    let version_file = install.join("VC/Auxiliary/Build/Microsoft.VCToolsVersion.default.txt");
    std::fs::create_dir_all(version_file.parent().expect("parent")).expect("parent");
    std::fs::write(&version_file, "\u{FEFF}14.44.35207\n").expect("version");
    let installer = dir
        .path()
        .join("Program Files (x86)")
        .join("Microsoft Visual Studio/Installer");
    std::fs::create_dir_all(&installer).expect("installer");
    std::fs::write(installer.join("vswhere.exe"), b"").expect("vswhere");
    let vswhere = serde_json::json!([{
        "installationPath": path_string(&install),
        "installationVersion": "17.14.1",
    }])
    .to_string();
    let openssl = dir.path().join("openssl");
    for name in ["include/openssl/opensslv.h", "lib/libcrypto.lib"] {
        let path = openssl.join(name);
        std::fs::create_dir_all(path.parent().expect("parent")).expect("parent");
        std::fs::write(&path, name.as_bytes()).expect("input");
    }
    let mut env = HashMap::new();
    env.insert("PATH".to_string(), String::new());
    env.insert(
        "ProgramFiles(x86)".to_string(),
        path_string(&dir.path().join("Program Files (x86)")),
    );
    env.insert("OPENSSL_DIR".to_string(), path_string(&openssl));
    let vswhere_path = path_string(&installer.join("vswhere.exe"));
    let host = FakeHost {
        target: "win32-x64".to_string(),
        host: "Windows test x86_64".to_string(),
        libc: (String::new(), String::new()),
        msvc: MsvcMode::Real,
        probe: Box::new(move |command, _| {
            let stdout = if command.first().map(String::as_str) == Some(vswhere_path.as_str()) {
                vswhere.clone()
            } else {
                "rustc 1.98.0".to_string()
            };
            Some(ProbeOutput {
                code: 0,
                stdout,
                stderr: String::new(),
            })
        }),
    };
    let cache = dir.path().join("cache");
    let first = native_cache_path(&cache, &env, &host).expect("first");
    assert_eq!(native_cache_path(&cache, &env, &host).expect("stable"), first);
    std::fs::write(&version_file, "14.45.0\n").expect("bump tools");
    assert_ne!(
        native_cache_path(&cache, &env, &host).expect("tools change"),
        first
    );
}
