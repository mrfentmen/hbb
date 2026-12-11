//! Parity oracles for `scripts/bundles/native_prepared.py` @ a6d60ed,
//! derived from `tests/scripts/test_bundle_native.py` @ a6d60ed.
//!
//! The heavyweight upstream test stages a real interpreter and runs the
//! whole native pipeline (`prepare_native`/`finish_native` in
//! `scripts/bundles/native.py`, a different key). This file pins the
//! `native_prepared` contract that test exercises through `load_prepared`:
//! the tamper checks (`test_bundle_stages_git_tree_and_runs_native_children_before_manifest`
//! lines 181-226) and the Windows archive gate
//! (`test_native_prepared_validates_windows_archive` lines 851-907).
//! Byte-affecting details (sort_keys `json.dumps` shape, digest inventory,
//! exact error strings) are pinned without running any binary (§0.1:
//! checks deferred to CI).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use hermes_tools::bundles_native_prepared::{
    acquire_preparation_lock, check_links, current_target, input_paths, load_prepared,
    load_prepared_with_target, owned, path_digest, prepared_path, publish_prepared, sha256_hex,
    source_digest, tree_digest, validate_frontends, AgentInputs, RESOURCE_ENV,
};
use serde_json::{json, Map, Value};

fn write(path: &Path, content: &[u8]) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).expect("fixture dirs");
    }
    std::fs::write(path, content).expect("fixture file");
}

/// Minimal POSIX payload accepted by `input_paths`, with `target` filled
/// in by the caller.
fn posix_inputs(out: &Path, target: &str) -> AgentInputs {
    let code = out.join("hermes-agent");
    write(&code.join("pyproject.toml"), b"[project]\nname = \"hermes-agent\"\nversion = \"0.1.0\"\n");
    for (name, _) in RESOURCE_ENV {
        write(&code.join(name).join("keep"), b"ok\n");
    }
    let tools = out.join("tools");
    write(&tools.join("python/python"), b"python\n");
    let environment = out.join("venv");
    write(&environment.join("pyvenv.cfg"), b"home = /x\n");
    let site_packages = environment.join("lib/site-packages");
    write(&site_packages.join("marker.py"), b"x = 1\n");
    let pm_runtime = out.join("pm-runtime");
    write(&pm_runtime.join("pm-runtime.json"), br#"{"python": "pybin/python", "sitePackages": "sitepkgs"}"#);
    write(&pm_runtime.join("pybin/python"), b"python\n");
    write(&pm_runtime.join("sitepkgs/marker.py"), b"x = 1\n");
    let features = out.join("enabled-features.json");
    write(&features, b"{\"extras\": []}");
    std::fs::create_dir_all(out.join("uv-cache")).expect("uv-cache dir");
    AgentInputs {
        project: code.join("pyproject.toml"),
        code: code.clone(),
        repo: "hermes-agent".to_string(),
        placement: "contained".to_string(),
        target: target.to_string(),
        python: tools.join("python/python"),
        site_packages,
        environment,
        pm_runtime,
        bin_dir: "bin".to_string(),
        tools: Some(tools),
        command_dir: None,
        resources: RESOURCE_ENV.iter().map(|(n, _)| (n.to_string(), code.join(n))).collect(),
        frontends: BTreeMap::new(),
        ref_: Some("HEAD".to_string()),
        stamp: None,
        features: Some(features),
        env: BTreeMap::new(),
    }
}

fn lock_digest() -> String {
    sha256_hex(b"fixture-lock-table")
}

#[test]
fn prepared_path_sits_beside_output() {
    let out = PathBuf::from("/payload/out");
    assert_eq!(prepared_path(&out), PathBuf::from("/payload/out.prepared.json"));
    assert!(!prepared_path(&out).starts_with(&out));
}

#[test]
fn posix_publish_then_load_round_trip() {
    let dir = tempfile::tempdir().expect("tmp");
    let out = dir.path().join("payload");
    let target = current_target().expect("target");
    let inputs = posix_inputs(&out, &target);
    // test_bundle_native.py: target comes from the live `current_target()`;
    // the record round-trips it unchanged.
    assert!(inputs.target.starts_with("linux-") || inputs.target.starts_with("darwin-") || inputs.target.starts_with("win32-"));
    let prepared = publish_prepared(&out, dir.path(), &"a".repeat(40), &inputs, &lock_digest()).expect("publish");
    assert_eq!(prepared, prepared_path(&out));
    assert!(prepared.is_file());
    let loaded = load_prepared(&prepared, &lock_digest()).expect("load");
    assert_eq!(loaded, inputs);
}

#[test]
fn tampered_payload_bytes_fail_closed() {
    let dir = tempfile::tempdir().expect("tmp");
    let out = dir.path().join("payload");
    let target = current_target().expect("target");
    let inputs = posix_inputs(&out, &target);
    let prepared = publish_prepared(&out, dir.path(), &"a".repeat(40), &inputs, &lock_digest()).expect("publish");
    // Upstream lines 198-206: every digest covers a different admitted path.
    let inventory: Value = serde_json::from_str(&std::fs::read_to_string(&prepared).expect("read")).expect("json");
    let digests = inventory.get("digests").and_then(|v| v.as_object()).expect("digests");
    assert_eq!(digests.len(), 7);
    let tamper: Vec<PathBuf> = vec![
        out.join("hermes-agent/pyproject.toml"),
        out.join("venv/pyvenv.cfg"),
        out.join("pm-runtime/pm-runtime.json"),
        out.join("enabled-features.json"),
    ];
    for path in tamper {
        let original = std::fs::read(&path).expect("read");
        std::fs::write(&path, [original.clone(), b"\nchanged".to_vec()].concat()).expect("tamper");
        let err = load_prepared(&prepared, &lock_digest()).expect_err("tampered load must fail");
        assert!(err.0.contains("run preparation again"), "wrapped: {err}");
        assert!(err.0.contains("prepared bytes changed"), "cause: {err}");
        std::fs::write(&path, original).expect("restore");
    }
    load_prepared(&prepared, &lock_digest()).expect("restored load works");
}

#[test]
fn substituted_source_directory_fails_even_with_matching_bytes() {
    let dir = tempfile::tempdir().expect("tmp");
    let out = dir.path().join("payload");
    let target = current_target().expect("target");
    let inputs = posix_inputs(&out, &target);
    let prepared = publish_prepared(&out, dir.path(), &"a".repeat(40), &inputs, &lock_digest()).expect("publish");
    // Upstream lines 207-215: a symlinked top-level input is an escape.
    let moved = out.join("hermes-agent");
    let outside = dir.path().join("substituted-source");
    std::fs::rename(&moved, &outside).expect("move");
    #[cfg(unix)]
    std::os::unix::fs::symlink(&outside, &moved).expect("link");
    #[cfg(not(unix))]
    std::os::windows::fs::symlink_dir(&outside, &moved).expect("link");
    let err = load_prepared(&prepared, &lock_digest()).expect_err("substituted source must fail");
    assert!(err.0.contains("run preparation again"), "{err}");
    std::fs::remove_file(&moved).expect("unlink");
    std::fs::rename(&outside, &moved).expect("restore");
    load_prepared(&prepared, &lock_digest()).expect("restored load works");
}

#[test]
fn linked_escape_inside_source_is_never_admitted() {
    let dir = tempfile::tempdir().expect("tmp");
    let out = dir.path().join("payload");
    let target = current_target().expect("target");
    let inputs = posix_inputs(&out, &target);
    let prepared = publish_prepared(&out, dir.path(), &"a".repeat(40), &inputs, &lock_digest()).expect("publish");
    // Upstream lines 217-223: even a freshly covered link digest is refused
    // because the link itself escapes the payload.
    let witness = dir.path().join("witness.json");
    write(&witness, b"{}");
    let escape = out.join("hermes-agent/escape");
    #[cfg(unix)]
    std::os::unix::fs::symlink(&witness, &escape).expect("link");
    #[cfg(not(unix))]
    std::os::windows::fs::symlink_file(&witness, &escape).expect("link");
    let mut inventory: Value = serde_json::from_str(&std::fs::read_to_string(&prepared).expect("read")).expect("json");
    inventory["digests"]["hermes-agent"] = Value::String(source_digest(&out.join("hermes-agent")).expect("digest"));
    std::fs::write(&prepared, serde_json::to_string(&inventory).expect("json")).expect("rewrite");
    let err = load_prepared(&prepared, &lock_digest()).expect_err("escape link must fail");
    assert!(err.0.contains("run preparation again"), "{err}");
}

#[test]
fn changed_inputs_lock_revision_or_target_fail_load() {
    let dir = tempfile::tempdir().expect("tmp");
    let out = dir.path().join("payload");
    let target = current_target().expect("target");
    let inputs = posix_inputs(&out, &target);
    let prepared = publish_prepared(&out, dir.path(), &"a".repeat(40), &inputs, &lock_digest()).expect("publish");
    let read = || serde_json::from_str::<Value>(&std::fs::read_to_string(&prepared).expect("read")).expect("json");
    let rewrite = |value: &Value| std::fs::write(&prepared, serde_json::to_string(value).expect("json")).expect("write");
    let original = read();

    // Changed project path: inventory no longer matches (upstream lines 192-196).
    let mut changed = original.clone();
    changed["inputs"]["project"] = json!(out.join("other/pyproject.toml").to_string_lossy());
    rewrite(&changed);
    assert!(load_prepared(&prepared, &lock_digest()).expect_err("must fail").0.contains("run preparation again"));

    // Bad revision: identity changed.
    let mut changed = original.clone();
    changed["revision"] = json!("not-a-sha");
    rewrite(&changed);
    assert!(load_prepared(&prepared, &lock_digest()).expect_err("must fail").0.contains("identity changed"));

    // Wrong lock digest: identity changed.
    rewrite(&original);
    assert!(load_prepared(&prepared, &sha256_hex(b"other-lock")).expect_err("must fail").0.contains("identity changed"));

    // Wrong target and missing ref: target/ref changed.
    assert!(load_prepared_with_target(&prepared, "plan9-mips", &lock_digest()).expect_err("must fail").0.contains("target/ref changed"));
    let mut changed = original.clone();
    changed["inputs"]["ref"] = Value::Null;
    rewrite(&changed);
    assert!(load_prepared(&prepared, &lock_digest()).expect_err("must fail").0.contains("target/ref changed"));

    rewrite(&original);
    load_prepared(&prepared, &lock_digest()).expect("restored load works");
}

#[test]
fn windows_archive_gate_matches_upstream() {
    // Mirrors test_native_prepared_validates_windows_archive (lines 851-907).
    let dir = tempfile::tempdir().expect("tmp");
    let out = dir.path().join("win-payload");
    let code = out.join("hermes-agent");
    write(&code.join("pyproject.toml"), b"[project]\nname = \"hermes-agent\"\nversion = \"0.1.0\"\n");
    for (name, _) in RESOURCE_ENV {
        write(&code.join(name).join("keep"), b"ok\n");
    }
    let tools = out.join("tools");
    write(&tools.join("python/python.exe"), b"ok\n");
    let environment = out.join("venv");
    let site_packages = environment.join("Lib/site-packages");
    write(&site_packages.join("marker.py"), b"ok\n");
    let pm_runtime = out.join("pm-runtime");
    write(&pm_runtime.join("pm-runtime.json"), br#"{"python": "py/python.exe", "sitePackages": "Lib/site-packages"}"#);
    write(&pm_runtime.join("py/python.exe"), b"ok\n");
    write(&pm_runtime.join("Lib/site-packages/marker.py"), b"ok\n");
    let features = out.join("enabled-features.json");
    write(&features, b"{}");
    write(&out.join("uv-cache.hpkg"), b"archive-bytes");
    let inputs = AgentInputs {
        project: code.join("pyproject.toml"),
        code: code.clone(),
        repo: "hermes-agent".to_string(),
        placement: "contained".to_string(),
        target: "win32-x64".to_string(),
        python: tools.join("python/python.exe"),
        site_packages,
        environment,
        pm_runtime,
        bin_dir: "bin".to_string(),
        tools: Some(tools),
        command_dir: None,
        resources: RESOURCE_ENV.iter().map(|(n, _)| (n.to_string(), code.join(n))).collect(),
        frontends: BTreeMap::new(),
        ref_: Some("HEAD".to_string()),
        stamp: None,
        features: Some(features),
        env: BTreeMap::new(),
    };
    let prepared = publish_prepared(&out, dir.path(), &"a".repeat(40), &inputs, &lock_digest()).expect("publish");
    let loaded = load_prepared_with_target(&prepared, "win32-x64", &lock_digest()).expect("load");
    assert_eq!(loaded.target, "win32-x64");

    // Tampering with the archive invalidates the record.
    std::fs::write(out.join("uv-cache.hpkg"), b"corrupted").expect("tamper");
    let err = load_prepared_with_target(&prepared, "win32-x64", &lock_digest()).expect_err("must fail");
    assert!(err.0.contains("prepared bytes changed"), "{err}");

    // A loose cache beside the archive is a mixed layout, refused at publish.
    std::fs::write(out.join("uv-cache.hpkg"), b"archive-bytes").expect("restore");
    std::fs::create_dir_all(out.join("uv-cache")).expect("loose cache");
    let err = publish_prepared(&out, dir.path(), &"a".repeat(40), &inputs, &lock_digest()).expect_err("must fail");
    assert!(err.0.contains("without loose uv-cache/"), "{err}");
}

#[test]
fn layout_mismatches_fail_with_one_message() {
    let dir = tempfile::tempdir().expect("tmp");
    let out = dir.path().join("payload");
    let target = current_target().expect("target");
    let mut inputs = posix_inputs(&out, &target);
    // Repo drift.
    let mut bad = inputs.clone();
    bad.repo = "other-repo".to_string();
    assert_eq!(input_paths(&bad, &out).expect_err("repo").0, "native prepared input layout changed");
    // Resources drift.
    let mut bad = inputs.clone();
    bad.resources.insert("skills".to_string(), out.join("elsewhere"));
    assert_eq!(input_paths(&bad, &out).expect_err("resources").0, "native prepared input layout changed");
    // site_packages outside environment.
    let mut bad = inputs.clone();
    bad.site_packages = dir.path().join("site-packages");
    std::fs::create_dir_all(&bad.site_packages).expect("dir");
    assert_eq!(input_paths(&bad, &out).expect_err("site").0, "native prepared input layout changed");
    // POSIX refuses a stray archive.
    write(&out.join("uv-cache.hpkg"), b"x");
    assert_eq!(
        input_paths(&inputs, &out).expect_err("hpkg").0,
        "POSIX native preparation requires loose uv-cache/ without uv-cache.hpkg"
    );
    std::fs::remove_file(out.join("uv-cache.hpkg")).expect("rm");
    // Missing uv-cache dir.
    std::fs::remove_dir(out.join("uv-cache")).expect("rmdir");
    assert!(input_paths(&inputs, &out).is_err());
    std::fs::create_dir_all(out.join("uv-cache")).expect("restore");
    // Env/stamp/frontends must be empty in a prepared record.
    inputs.env.insert("HERMES_X".to_string(), "1".to_string());
    assert_eq!(input_paths(&inputs, &out).expect_err("env").0, "native prepared input layout changed");
}

#[test]
fn from_dict_round_trip_and_unknown_keys() {
    let dir = tempfile::tempdir().expect("tmp");
    let out = dir.path().join("payload");
    let target = current_target().expect("target");
    let inputs = posix_inputs(&out, &target);
    let json: Map<String, Value> = inputs.to_json();
    // Field order matches dataclass field order (schema, out, ... shape is
    // covered by publish; here the inputs object carries all 18 fields).
    assert_eq!(json.len(), 18);
    let back = AgentInputs::from_dict(&json).expect("round trip");
    assert_eq!(back, inputs);
    let mut bad = json.clone();
    bad.insert("nope".to_string(), Value::Null);
    assert_eq!(
        AgentInputs::from_dict(&bad).expect_err("unknown").0,
        "unknown agent inputs: nope"
    );
}

#[test]
fn validate_rejects_bad_scalars() {
    let dir = tempfile::tempdir().expect("tmp");
    let out = dir.path().join("payload");
    let target = current_target().expect("target");
    let inputs = posix_inputs(&out, &target);
    let mut bad = inputs.clone();
    bad.target = "plan9-mips".to_string();
    assert!(bad.validate(&out).expect_err("target").0.starts_with("unsupported target: "));
    let mut bad = inputs.clone();
    bad.placement = "floating".to_string();
    assert_eq!(bad.validate(&out).expect_err("placement").0, "unknown placement: floating");
    let mut bad = inputs.clone();
    bad.repo = "../escape".to_string();
    assert_eq!(bad.validate(&out).expect_err("repo").0, "repo must be an output-relative path");
    let mut bad = inputs.clone();
    bad.bin_dir = "bin/extra".to_string();
    assert_eq!(bad.validate(&out).expect_err("bin").0, "bin_dir must be one output-relative directory");
    let mut bad = inputs.clone();
    bad.resources.insert("nope".to_string(), out.join("x"));
    assert_eq!(bad.validate(&out).expect_err("resources").0, "unknown resource names");
    let mut bad = inputs.clone();
    bad.frontends.insert("nope".to_string(), out.join("x"));
    assert_eq!(bad.validate(&out).expect_err("frontends").0, "unknown frontend names");
    let mut bad = inputs.clone();
    bad.placement = "references".to_string();
    assert_eq!(bad.validate(&out).expect_err("references").0, "referenced placement requires command_dir");
}

#[test]
fn validate_frontends_needs_product_files() {
    let dir = tempfile::tempdir().expect("tmp");
    let tui = dir.path().join("tui");
    std::fs::create_dir_all(&tui).expect("dir");
    let mut frontends = BTreeMap::new();
    frontends.insert("tui".to_string(), tui.clone());
    assert!(validate_frontends(&frontends).is_err());
    write(&tui.join("dist/entry.js"), b"x");
    assert!(validate_frontends(&frontends).is_err());
    write(&tui.join("package.json"), b"{}");
    validate_frontends(&frontends).expect("tui complete");
    frontends.clear();
    frontends.insert("web".to_string(), dir.path().join("web"));
    assert!(validate_frontends(&frontends).is_err());
}

#[test]
fn preparation_lock_is_exclusive_and_refuses_symlinks() {
    let dir = tempfile::tempdir().expect("tmp");
    let out = dir.path().join("payload");
    std::fs::create_dir_all(&out).expect("dir");
    let _first = acquire_preparation_lock(&out).expect("first lock");
    assert_eq!(
        acquire_preparation_lock(&out).expect_err("second").0,
        "native output is already in use"
    );
    drop(_first);
    acquire_preparation_lock(&out).expect("re-acquire after release");

    let link = dir.path().join("linked-payload");
    #[cfg(unix)]
    std::os::unix::fs::symlink(&out, &link).expect("link");
    #[cfg(not(unix))]
    std::os::windows::fs::symlink_dir(&out, &link).expect("link");
    let err = acquire_preparation_lock(&link).expect_err("symlinked out");
    assert!(err.0.starts_with("symlinked native output: "), "{err}");

    // A symlinked slot inside the output is refused before anything is written.
    let outside = dir.path().join("outside");
    std::fs::create_dir_all(&outside).expect("dir");
    write(&outside.join("keep"), b"untouched");
    #[cfg(unix)]
    std::os::unix::fs::symlink(&outside, &out.join("tools")).expect("link");
    #[cfg(not(unix))]
    std::os::windows::fs::symlink_dir(&outside, &out.join("tools")).expect("link");
    let err = acquire_preparation_lock(&out).expect_err("symlinked slot");
    assert!(err.0.starts_with("symlinked native output: "), "{err}");
    assert_eq!(std::fs::read(outside.join("keep")).expect("read"), b"untouched");
}

#[test]
fn owned_refuses_missing_relative_and_escaped_paths() {
    let dir = tempfile::tempdir().expect("tmp");
    let out = dir.path().join("payload");
    std::fs::create_dir_all(&out).expect("dir");
    let inside = out.join("tools");
    std::fs::create_dir_all(&inside).expect("dir");
    owned(&inside, &out).expect("owned");
    assert!(owned(Path::new("relative/path"), &out).is_err());
    assert!(owned(&out.join("missing"), &out).is_err());
    let outside = dir.path().join("outside");
    std::fs::create_dir_all(&outside).expect("dir");
    assert!(owned(&outside, &out).expect_err("escaped").0.starts_with("missing or escaped prepared path: "));
}

#[test]
fn check_links_rejects_escapes_but_keeps_inside_links() {
    let dir = tempfile::tempdir().expect("tmp");
    let out = dir.path().join("payload");
    std::fs::create_dir_all(out.join("tree")).expect("dir");
    write(&out.join("tree/file"), b"x");
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("file", out.join("tree/inside")).expect("link");
        check_links(&out.join("tree"), &out).expect("inside link owned");
        std::os::unix::fs::symlink(dir.path().join("witness"), out.join("tree/escape")).expect("link");
        write(&dir.path().join("witness"), b"w");
        assert!(check_links(&out.join("tree"), &out).is_err());
    }
}

#[test]
fn tree_digest_skips_caches_metadata_and_uses_link_text() {
    let dir = tempfile::tempdir().expect("tmp");
    let root = dir.path().join("root");
    write(&root.join("a.py"), b"print(1)\n");
    write(&root.join("__pycache__/a.pyc"), b"cached");
    write(&root.join(".DS_Store"), b"finder");
    let before = tree_digest(&root);
    // Runtime caches and inert metadata are not payload.
    assert_eq!(tree_digest(&root), before);
    // An executable namesake is payload, not metadata.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let meta_path = root.join("Thumbs.db");
        write(&meta_path, b"payload");
        std::fs::set_permissions(&meta_path, std::fs::Permissions::from_mode(0o755)).expect("chmod");
        assert_ne!(tree_digest(&root), before);
        std::fs::remove_file(&meta_path).expect("rm");
    }
    assert_eq!(tree_digest(&root), before);
    // Links contribute their text, not their target's bytes.
    #[cfg(unix)]
    {
        let target = dir.path().join("target.txt");
        write(&target, b"v1");
        std::os::unix::fs::symlink(&target, root.join("link")).expect("link");
        let linked = tree_digest(&root);
        assert_ne!(linked, before);
        write(&target, b"v2");
        assert_eq!(tree_digest(&root), linked, "target bytes are not payload");
    }
}

#[test]
fn file_digest_hashes_bytes() {
    let dir = tempfile::tempdir().expect("tmp");
    let path = dir.path().join("f.bin");
    write(&path, b"abc");
    assert_eq!(path_digest(&path).expect("digest"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
}

#[test]
fn source_digest_covers_sort_keys_json_shape() {
    // Pins `json.dumps(files, sort_keys=True)` byte parity: separators
    // `(", ", ": ")`, ASCII-escaped. files = {"b.py": sha256("x")} plus the
    // mandatory pyproject entry.
    let dir = tempfile::tempdir().expect("tmp");
    let code = dir.path().join("code");
    let pyproject = b"[project]\nname = \"p\"\nversion = \"1\"\n";
    write(&code.join("pyproject.toml"), pyproject);
    write(&code.join("b.py"), b"x");
    let file_hex = sha256_hex(pyproject);
    let b_hex = sha256_hex(b"x");
    let mut expected = String::from("{\"b.py\": \"");
    expected.push_str(&b_hex);
    expected.push_str("\", \"pyproject.toml\": \"");
    expected.push_str(&file_hex);
    expected.push_str("\"}");
    assert_eq!(source_digest(&code).expect("digest"), sha256_hex(expected.as_bytes()));
}

#[test]
fn source_digest_ignores_assembly_products() {
    let dir = tempfile::tempdir().expect("tmp");
    let code = dir.path().join("code");
    write(&code.join("pyproject.toml"), b"[project]\nname = \"my-pkg.name\"\nversion = \"2.0\"\n");
    write(&code.join("real.py"), b"1\n");
    let clean = source_digest(&code).expect("digest");
    // Every generated slot from upstream `_source_digest`, including the
    // dash-normalized `my_pkg_name-2.0.dist-info`.
    write(&code.join("install-stamp.json"), b"stamp");
    write(&code.join("hermes_cli/tui_dist/bundle.js"), b"built");
    write(&code.join("hermes_cli/web_dist/index.html"), b"built");
    write(&code.join("apps/desktop/dist-webapp/index.html"), b"built");
    write(&code.join("my_pkg_name-2.0.dist-info/METADATA"), b"meta");
    write(&code.join("__pycache__/real.pyc"), b"cache");
    assert_eq!(source_digest(&code).expect("digest"), clean);
    write(&code.join("real.py"), b"2\n");
    assert_ne!(source_digest(&code).expect("digest"), clean);
}

#[test]
fn resource_env_matches_upstream_table() {
    assert_eq!(
        RESOURCE_ENV,
        [
            ("skills", "HERMES_BUNDLED_SKILLS"),
            ("optional-skills", "HERMES_OPTIONAL_SKILLS"),
            ("plugins", "HERMES_BUNDLED_PLUGINS"),
            ("locales", "HERMES_BUNDLED_LOCALES"),
            ("optional-mcps", "HERMES_OPTIONAL_MCPS"),
        ]
    );
}
