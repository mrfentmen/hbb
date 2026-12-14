//! Parity oracles for `scripts/bundles/bytecode.py` @ `a6d60ed`.
//!
//! Mirrors `tests/scripts/test_baked_bytecode.py` (staging contract rows).
//! The launcher marker-redirect rows (`test_launcher_*`) belong to
//! `scripts/build/launchers` and are not ported here.
//!
//! Checks deferred to CI — agent execution disabled (RULES §0.1).

use hermes_tools::bundles_bytecode::{bake_bytecode, MARKER};
use std::path::PathBuf;
#[cfg(unix)]
use hermes_tools::bundles_bytecode::uncovered;
#[cfg(unix)]
use std::path::Path;
#[cfg(unix)]
use std::process::Command;

/// Absolute `python3` from PATH (bake needs a real file, not a bare name).
fn host_python3() -> PathBuf {
    let path = std::env::var_os("PATH").unwrap_or_default();
    for dir in std::env::split_paths(&path) {
        let cand = dir.join("python3");
        if !cand.is_file() {
            continue;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let exec = std::fs::metadata(&cand)
                .map(|m| m.permissions().mode() & 0o111 != 0)
                .unwrap_or(false);
            if exec {
                return cand;
            }
        }
        #[cfg(not(unix))]
        {
            return cand;
        }
    }
    panic!("python3 not on PATH (needed by bytecode parity tests)");
}

/// `lib/pythonX.Y` tag of the baking interpreter (payload layout mirrors it).
#[cfg(unix)]
fn py_lib(python: &Path) -> String {
    let out = Command::new(python)
        .args([
            "-c",
            "import sys; print(f'lib/python{sys.version_info[0]}.{sys.version_info[1]}')",
        ])
        .output()
        .expect("query python version");
    assert!(out.status.success(), "python version query failed");
    String::from_utf8(out.stdout)
        .expect("utf8 version")
        .trim()
        .to_string()
}

#[cfg(unix)]
fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
    std::fs::write(path, text).expect("write");
}

/// Minimal payload: agent tree, one venv site, one PM site, staged stdlib.
#[cfg(unix)]
fn make_payload(root: &Path, lib: &str) {
    write(&root.join("hermes-agent/pkg/__init__.py"), "");
    write(&root.join("hermes-agent/pkg/mod.py"), "X = 1\n");
    write(&root.join(format!("venv/{lib}/site-packages/dep.py")), "Y = 2\n");
    write(
        &root.join(format!("pm-runtime/{lib}/site-packages/pmdep.py")),
        "Z = 3\n",
    );
    let stdlib = root.join(format!("tools/python-staged/{lib}"));
    write(
        &stdlib.join("os.py"),
        "# the landmark CPython finds its standard library by\n",
    );
    write(&stdlib.join("stdmod.py"), "W = 4\n");
}

/// The payload's interpreter where PM stages it (a shim execing host python3).
#[cfg(unix)]
fn staged_python(root: &Path) -> PathBuf {
    let python = root.join("tools/python-staged/bin/python3");
    std::fs::create_dir_all(python.parent().expect("parent")).expect("mkdir");
    std::fs::write(&python, "#!/bin/sh\nexec python3 \"$@\"\n").expect("write shim");
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&python, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    python
}

/// PEP 552 flags (bytes 4..8, little-endian) of a source's baked pyc.
#[cfg(unix)]
fn pyc_flags(source: &Path) -> Option<u32> {
    let stem = source.file_stem()?.to_string_lossy().into_owned();
    let cache = source.parent()?.join("__pycache__");
    let entry = std::fs::read_dir(&cache).ok()?.flatten().find(|e| {
        let n = e.file_name().to_string_lossy().into_owned();
        n.starts_with(&format!("{stem}.")) && n.ends_with(".pyc")
    })?;
    let bytes = std::fs::read(entry.path()).ok()?;
    if bytes.len() < 8 {
        return None;
    }
    Some(u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]))
}

#[test]
fn marker_constant_matches_upstream() {
    assert_eq!(MARKER, ".hermes-baked-pycache");
}

#[test]
fn bake_rejects_missing_import_root() {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::create_dir_all(dir.path().join("venv")).expect("venv");
    let err = bake_bytecode(dir.path(), &host_python3()).expect_err("must fail");
    assert!(
        format!("{err}").contains("missing import root"),
        "unexpected: {err}"
    );
}

#[cfg(unix)]
#[test]
fn bake_produces_marker_and_unchecked_hash_pycs() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    let python3 = host_python3();
    let lib = py_lib(&python3);
    make_payload(root, &lib);
    let result = bake_bytecode(root, &staged_python(root)).expect("bake");
    assert_eq!(
        std::fs::read_to_string(root.join(MARKER))
            .expect("marker")
            .trim(),
        "unchecked-hash"
    );
    let pyc = std::fs::read_dir(root.join("hermes-agent/pkg/__pycache__"))
        .expect("cache")
        .flatten()
        .map(|e| e.path())
        .find(|p| {
            p.file_name()
                .map(|n| n.to_string_lossy().starts_with("mod."))
                .unwrap_or(false)
        })
        .expect("mod pyc");
    // PEP 552 header, little-endian flags at bytes 4..8: value 1 =
    // hash-based (bit0) and unchecked (bit1 clear). Timestamp pycs would
    // be 0; checked-hash would be 3.
    let raw = std::fs::read(&pyc).expect("pyc");
    assert_eq!(&raw[4..8], &[0x01, 0x00, 0x00, 0x00][..]);
    // Owner write before packaging: Squirrel.Mac's ShipIt clears the
    // quarantine attribute of every bundled file and aborts the whole
    // macOS update with EACCES on any read-only one (#138659).
    use std::os::unix::fs::PermissionsExt;
    assert_ne!(
        std::fs::metadata(&pyc).expect("meta").permissions().mode() & 0o200,
        0,
        "pyc must be owner-writable"
    );
    assert!(result.modules >= 3, "modules: {}", result.modules);
    assert_eq!(result.marker, root.join(MARKER));
}

#[cfg(unix)]
#[test]
fn bake_turns_every_existing_timestamp_pyc_into_unchecked_hash() {
    // Timestamp pycs already in the tree when the bake runs (uv's
    // --compile-bytecode in both site-packages, the build's own stdlib
    // imports) ship unchecked-hash too, and the staged interpreter's
    // standard library is baked like the agent tree.
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    let python3 = host_python3();
    let lib = py_lib(&python3);
    make_payload(root, &lib);
    let venv_dep = root.join(format!("venv/{lib}/site-packages/dep.py"));
    let stdlib = root.join(format!("tools/python-staged/{lib}"));
    for source in [&venv_dep, &stdlib.join("stdmod.py")] {
        let st = Command::new(&python3)
            .args([
                "-I",
                "-m",
                "compileall",
                "-q",
                "--invalidation-mode",
                "timestamp",
            ])
            .arg(source)
            .status()
            .expect("timestamp compileall");
        assert!(st.success());
    }
    bake_bytecode(root, &staged_python(root)).expect("bake");
    let mut flags = std::collections::BTreeMap::new();
    for (name, source) in [
        ("venv dep.py", venv_dep.clone()),
        ("stdlib os.py", stdlib.join("os.py")),
        ("stdlib stdmod.py", stdlib.join("stdmod.py")),
    ] {
        flags.insert(name, pyc_flags(&source));
    }
    assert_eq!(
        flags,
        [
            ("stdlib os.py", Some(1)),
            ("stdlib stdmod.py", Some(1)),
            ("venv dep.py", Some(1)),
        ]
        .into_iter()
        .collect::<std::collections::BTreeMap<_, _>>()
    );
}

#[cfg(unix)]
#[test]
fn bare_payload_python_writes_nothing_after_packaging_moves_mtimes() {
    // Sealed-payload contract: a payload Python run without a cache prefix
    // imports from every root after packaging rewrote the sources' mtimes,
    // and the payload stays as built. A macOS app that rewrites its own
    // pycs fails its code signature, and Gatekeeper holds the next update.
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    let python3 = host_python3();
    let lib = py_lib(&python3);
    make_payload(root, &lib);
    let python = staged_python(root);
    for site in [
        root.join(format!("venv/{lib}/site-packages")),
        root.join(format!("pm-runtime/{lib}/site-packages")),
    ] {
        let st = Command::new(&python3)
            .args([
                "-I",
                "-m",
                "compileall",
                "-q",
                "--invalidation-mode",
                "timestamp",
            ])
            .arg(&site)
            .status()
            .expect("timestamp compileall");
        assert!(st.success());
    }
    bake_bytecode(root, &python).expect("bake");
    let later = std::time::SystemTime::now() + std::time::Duration::from_secs(86_400);
    let mut py_files: Vec<PathBuf> = Vec::new();
    collect_py(root, &mut py_files);
    for f in &py_files {
        let fh = std::fs::OpenOptions::new().write(true).open(f).expect("open");
        fh.set_modified(later).expect("utime");
    }
    let before = snapshot(root);
    let roots = [
        root.join("hermes-agent"),
        root.join(format!("venv/{lib}/site-packages")),
        root.join(format!("pm-runtime/{lib}/site-packages")),
        root.join(format!("tools/python-staged/{lib}")),
    ];
    let path_list = roots
        .iter()
        .map(|r| format!("'{}'", r.to_string_lossy()))
        .collect::<Vec<_>>()
        .join(", ");
    let code = format!("import sys; sys.path.extend([{path_list}]); import pkg.mod, dep, pmdep, stdmod");
    let mut cmd = Command::new(&python);
    cmd.args(["-P", "-c", code.as_str()]).current_dir(dir.path());
    for (k, _) in std::env::vars() {
        if k.starts_with("PYTHON") {
            cmd.env_remove(k);
        }
    }
    assert!(cmd.status().expect("payload import").success());
    assert_eq!(snapshot(root), before, "payload must stay as built");
}

#[cfg(unix)]
fn collect_py(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).expect("read").flatten() {
        let p = e.path();
        if p.is_dir() {
            collect_py(&p, out);
        } else if p.extension().map(|x| x == "py").unwrap_or(false) {
            out.push(p);
        }
    }
}

#[cfg(unix)]
fn snapshot(root: &Path) -> std::collections::BTreeMap<String, (u64, u64)> {
    let mut map = std::collections::BTreeMap::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).expect("read").flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if p.is_file() {
                let m = std::fs::metadata(&p).expect("meta");
                let mtime = m
                    .modified()
                    .expect("mtime")
                    .duration_since(std::time::UNIX_EPOCH)
                    .expect("epoch")
                    .as_nanos() as u64;
                map.insert(
                    p.strip_prefix(root)
                        .expect("rel")
                        .to_string_lossy()
                        .into_owned(),
                    (mtime, m.len()),
                );
            }
        }
    }
    map
}

#[cfg(unix)]
#[test]
fn bake_refuses_an_interpreter_library_outside_the_payload() {
    // The bake never writes into an interpreter the payload does not ship.
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path().join("payload");
    let python3 = host_python3();
    let lib = py_lib(&python3);
    make_payload(&root, &lib);
    let outside = dir.path().join("host-python-lib");
    std::fs::create_dir_all(&outside).expect("outside");
    std::fs::write(outside.join("os.py"), "").expect("os");
    let staged = root.join(format!("tools/python-staged/{lib}"));
    for e in std::fs::read_dir(&staged).expect("read").flatten() {
        std::fs::remove_file(e.path()).expect("unlink");
    }
    std::fs::remove_dir(&staged).expect("rmdir");
    std::os::unix::fs::symlink(&outside, &staged).expect("symlink");
    let err = bake_bytecode(&root, &staged_python(&root)).expect_err("must refuse");
    assert!(
        format!("{err}").contains("outside the payload"),
        "unexpected: {err}"
    );
    assert!(!outside.join("__pycache__").exists());
}

#[cfg(unix)]
#[test]
fn bake_fails_closed_on_uncompilable_module() {
    // Strict bake: an unparseable module fails the whole bake instead of
    // silently shipping cold-compile-every-launch bytecode.
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    let python3 = host_python3();
    let lib = py_lib(&python3);
    make_payload(root, &lib);
    std::fs::write(
        root.join("hermes-agent/pkg/broken.py"),
        "this is (( not python\n",
    )
    .expect("broken");
    let err = bake_bytecode(root, &staged_python(root)).expect_err("must fail");
    assert!(
        format!("{err}").contains("compileall"),
        "unexpected: {err}"
    );
}

#[cfg(unix)]
#[test]
fn uncovered_reports_parseable_module_without_pyc() {
    // Coverage gate: a parseable module lacking bytecode is reported before
    // it can ship as a cold-compile stall.
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    let python3 = host_python3();
    let lib = py_lib(&python3);
    make_payload(root, &lib);
    let python = staged_python(root);
    bake_bytecode(root, &python).expect("bake");
    let (missing, unparseable) = uncovered(&root.join("hermes-agent"), &python).expect("scan");
    assert!(missing.is_empty(), "missing: {missing:?}");
    assert_eq!(unparseable, 0);
    let pyc = std::fs::read_dir(root.join("hermes-agent/pkg/__pycache__"))
        .expect("cache")
        .flatten()
        .map(|e| e.path())
        .find(|p| {
            p.file_name()
                .map(|n| n.to_string_lossy().starts_with("mod."))
                .unwrap_or(false)
        })
        .expect("mod pyc");
    std::fs::remove_file(&pyc).expect("unlink pyc");
    let (missing, _) = uncovered(&root.join("hermes-agent"), &python).expect("rescan");
    assert_eq!(
        missing
            .iter()
            .map(|m| m.file_name().expect("name").to_string_lossy().into_owned())
            .collect::<Vec<_>>(),
        vec!["mod.py".to_string()]
    );
}
