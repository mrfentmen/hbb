//! Parity for Windows site-package `.hpkg` zipimport packing (lark_oapi pilot).
//!
//! // PARITY: scripts/bundles/hpkg_packages.py @ a6d60ed
//! // PARITY: tests/scripts/test_hpkg_packages.py @ a6d60ed
//! Tier: `unit` for pure/filesystem contracts, `integration` (staged
//! `python3`) for the deterministic pack + zipimport + audit contract.
//! Checks deferred to CI: agent execution disabled (§0.1).

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use hermes_tools::bundles_hpkg_packages::{
    cached_pyc_for_source, collect_package_members, compile_deterministic_pycs,
    find_matching_dist_info, normalize_dist_name, pack_site_package_hpkg,
    update_hpkg_pth, verify_hpkg_archive_bytecode, verify_staged_import,
    write_deterministic_hpkg, DETERMINISTIC_ZIP_TIME, HPKG_PILOT_PACKAGES, HPKG_PTH_NAME,
    PEP552_UNCHECKED_HASH_FLAGS,
};

fn site_layout(base: &Path) -> (PathBuf, PathBuf, PathBuf) {
    let site = base.join("site-packages");
    let pkg = site.join("lark_oapi");
    let dist = site.join("lark_oapi-1.7.5.dist-info");
    (site, pkg, dist)
}

fn write_text(path: &Path, text: &str) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, text).unwrap();
}

/// 16-byte unchecked-hash header (`MAGIC(4) + flag(4 LE=1) + zero(8)`) + body.
fn write_unchecked_pyc(path: &Path, body: &[u8]) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    let mut bytes = vec![0u8; 4];
    bytes.extend_from_slice(&PEP552_UNCHECKED_HASH_FLAGS.to_le_bytes());
    bytes.extend_from_slice(&[0u8; 8]);
    bytes.extend_from_slice(body);
    fs::write(path, bytes).unwrap();
}

fn write_baked_pyc_for(py_file: &Path) {
    let stem = py_file
        .file_stem()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    // Tag must look like CPython's `__pycache__/<stem>.cpython-XY.pyc` without `.opt-`.
    let tag = format!("{stem}.cpython-312.pyc");
    let pyc = py_file
        .parent()
        .unwrap()
        .join("__pycache__")
        .join(tag);
    write_unchecked_pyc(&pyc, b"dummy-code");
}

/// Minimal baked site with hand-made unchecked-hash pycs (no interpreter needed).
fn make_manual_baked_site(base: &Path) -> PathBuf {
    let (site, pkg, dist) = site_layout(base);
    write_text(
        &pkg.join("__init__.py"),
        "\"\"\"Synthetic lark_oapi root.\"\"\"\nVERSION = \"1.7.5\"\n",
    );
    write_text(&pkg.join("api/__init__.py"), "");
    write_text(&pkg.join("api/im/__init__.py"), "");
    write_text(
        &pkg.join("api/im/client.py"),
        "def ping() -> str:\n    return \"pong from lark_oapi hpkg\"\n",
    );
    write_text(
        &dist.join("METADATA"),
        "Metadata-Version: 2.1\nName: lark-oapi\nVersion: 1.7.5\n",
    );
    write_text(&dist.join("WHEEL"), "Wheel-Version: 1.0\n");
    write_text(&dist.join("top_level.txt"), "lark_oapi\n");
    for py in [
        pkg.join("__init__.py"),
        pkg.join("api/__init__.py"),
        pkg.join("api/im/__init__.py"),
        pkg.join("api/im/client.py"),
    ] {
        write_baked_pyc_for(&py);
    }
    site
}

fn find_python3() -> PathBuf {
    for dir in std::env::var_os("PATH")
        .map(|paths| std::env::split_paths(&paths).collect::<Vec<_>>())
        .unwrap_or_default()
    {
        let cand = dir.join("python3");
        if cand.is_file() {
            return cand;
        }
    }
    PathBuf::from("python3")
}

fn python3_available() -> bool {
    Command::new(find_python3())
        .arg("--version")
        .output()
        .map(|out| out.status.success())
        .unwrap_or(false)
}

/// Upstream `_make_baked_lark_site`: real `compileall --invalidation-mode unchecked-hash`.
fn make_real_baked_site(base: &Path, python: &Path) -> PathBuf {
    let (site, pkg, dist) = site_layout(base);
    write_text(
        &pkg.join("__init__.py"),
        "\"\"\"Synthetic lark_oapi root.\"\"\"\nVERSION = \"1.7.5\"\n",
    );
    write_text(&pkg.join("api/__init__.py"), "");
    write_text(&pkg.join("api/im/__init__.py"), "");
    write_text(
        &pkg.join("api/im/client.py"),
        "def ping() -> str:\n    return \"pong from lark_oapi hpkg\"\n",
    );
    fs::create_dir_all(&dist).unwrap();
    write_text(
        &dist.join("METADATA"),
        "Metadata-Version: 2.1\nName: lark-oapi\nVersion: 1.7.5\n",
    );
    write_text(&dist.join("WHEEL"), "Wheel-Version: 1.0\n");
    write_text(&dist.join("top_level.txt"), "lark_oapi\n");
    let status = Command::new(python)
        .args([
            "-I",
            "-m",
            "compileall",
            "-q",
            "-f",
            "--invalidation-mode",
            "unchecked-hash",
        ])
        .arg(pkg.to_string_lossy().into_owned())
        .status()
        .expect("spawn compileall");
    assert!(status.success(), "compileall failed: {status:?}");
    site
}

// ── Constants ──────────────────────────────────────────────────────────────

// TIER: unit — pilot set, pth name, deterministic stamp and hash flag.
// PARITY: hpkg_packages.py module constants @ a6d60ed
#[test]
fn unit_pilot_constants_match_upstream() {
    assert_eq!(HPKG_PILOT_PACKAGES, &["lark_oapi"]);
    assert_eq!(HPKG_PTH_NAME, "_hermes_hpkg.pth");
    assert_eq!(DETERMINISTIC_ZIP_TIME, (2026, 1, 1, 0, 0, 0));
    assert_eq!(PEP552_UNCHECKED_HASH_FLAGS, 1);
}

// ── normalize ──────────────────────────────────────────────────────────────

// TIER: unit — `re.sub(r"[-_.]+", "_", name).lower()`.
// PARITY: hpkg_packages._normalize_dist_name @ a6d60ed
#[test]
fn unit_normalize_dist_name_collapses_separators_and_lowers() {
    assert_eq!(normalize_dist_name("lark-oapi"), "lark_oapi");
    assert_eq!(normalize_dist_name("Lark.Oapi"), "lark_oapi");
    assert_eq!(normalize_dist_name("foo--bar__baz..qux"), "foo_bar_baz_qux");
    assert_eq!(normalize_dist_name("lark_oapi"), "lark_oapi");
    assert_eq!(normalize_dist_name("A-.-B"), "a_b");
}

// ── dist-info ──────────────────────────────────────────────────────────────

// TIER: unit — sole `.dist-info` + `top_level.txt` gate.
// PARITY: hpkg_packages._find_matching_dist_info @ a6d60ed
#[test]
fn unit_find_matching_dist_info_exact_and_normalized() {
    let dir = tempfile::tempdir().unwrap();
    let site = make_manual_baked_site(dir.path());
    let found = find_matching_dist_info(&site, "lark_oapi").unwrap();
    assert_eq!(found.file_name().unwrap(), "lark_oapi-1.7.5.dist-info");
    // Dash/underscore/case variants resolve to the same directory.
    let found2 = find_matching_dist_info(&site, "lark-oapi").unwrap();
    assert_eq!(found, found2);
}

// TIER: unit — missing and ambiguous metadata fail closed.
// PARITY: hpkg_packages._find_matching_dist_info (ValueError arms) @ a6d60ed
#[test]
fn unit_find_matching_dist_info_missing_and_multiple_fail() {
    let dir = tempfile::tempdir().unwrap();
    let site = dir.path().join("empty-site");
    fs::create_dir_all(&site).unwrap();
    let err = find_matching_dist_info(&site, "lark_oapi").unwrap_err();
    assert!(err.to_string().contains("expected exactly one .dist-info"));

    let dir2 = tempfile::tempdir().unwrap();
    let site2 = make_manual_baked_site(dir2.path());
    fs::create_dir_all(site2.join("lark_oapi-1.7.6.dist-info")).unwrap();
    let err2 = find_matching_dist_info(&site2, "lark_oapi").unwrap_err();
    assert!(err2.to_string().contains("expected exactly one .dist-info"));
}

// TIER: unit — multi-owner `top_level.txt` is rejected; a matching singleton passes.
// PARITY: hpkg_packages._find_matching_dist_info (top_level gate) @ a6d60ed
#[test]
fn unit_find_matching_dist_info_top_level_gate() {
    let dir = tempfile::tempdir().unwrap();
    let site = make_manual_baked_site(dir.path());
    // Matching singleton already covered; now break it with two owners.
    fs::write(
        site.join("lark_oapi-1.7.5.dist-info/top_level.txt"),
        "lark_oapi\nother_pkg\n",
    )
    .unwrap();
    let err = find_matching_dist_info(&site, "lark_oapi").unwrap_err();
    assert!(err.to_string().contains("owns multiple top-level packages"));
}

// ── baked pyc ──────────────────────────────────────────────────────────────

// TIER: unit — baked `__pycache__` lookup + unchecked-hash header gate.
// PARITY: hpkg_packages._cached_pyc_for_source @ a6d60ed
#[test]
fn unit_cached_pyc_for_source_ok_and_default_filter() {
    let dir = tempfile::tempdir().unwrap();
    let site = make_manual_baked_site(dir.path());
    let py = site.join("lark_oapi/api/im/client.py");
    let pyc = cached_pyc_for_source(&py).unwrap();
    assert!(pyc.is_file());
    assert!(pyc.to_string_lossy().contains("__pycache__"));
    assert!(!pyc.to_string_lossy().contains(".opt-"));

    // Optimized variants never satisfy the lookup on their own.
    let dir2 = tempfile::tempdir().unwrap();
    let py2 = dir2.path().join("mod.py");
    write_text(&py2, "X = 1\n");
    let cache = dir2.path().join("__pycache__");
    fs::create_dir_all(&cache).unwrap();
    fs::write(cache.join("mod.cpython-312.opt-1.pyc"), vec![0u8; 32]).unwrap();
    let err = cached_pyc_for_source(&py2).unwrap_err();
    assert!(err.to_string().contains("expected one baked .pyc"));
}

// TIER: unit — missing cache, ambiguous default pycs, and wrong flag fail.
// PARITY: hpkg_packages._cached_pyc_for_source (ValueError arms) @ a6d60ed
#[test]
fn unit_cached_pyc_for_source_missing_and_bad_flag_fail() {
    let dir = tempfile::tempdir().unwrap();
    let py = dir.path().join("lonely.py");
    write_text(&py, "X = 1\n");
    let err = cached_pyc_for_source(&py).unwrap_err();
    assert!(err.to_string().contains("missing baked bytecode directory"));

    let dir2 = tempfile::tempdir().unwrap();
    let py2 = dir2.path().join("dup.py");
    write_text(&py2, "X = 1\n");
    let cache = dir2.path().join("__pycache__");
    fs::create_dir_all(&cache).unwrap();
    write_unchecked_pyc(&cache.join("dup.cpython-311.pyc"), b"a");
    write_unchecked_pyc(&cache.join("dup.cpython-312.pyc"), b"b");
    let err2 = cached_pyc_for_source(&py2).unwrap_err();
    assert!(err2.to_string().contains("expected one baked .pyc"));

    let dir3 = tempfile::tempdir().unwrap();
    let py3 = dir3.path().join("stale.py");
    write_text(&py3, "X = 1\n");
    let cache3 = dir3.path().join("__pycache__");
    fs::create_dir_all(&cache3).unwrap();
    // Timestamp-based header: flag field is zero, not unchecked-hash (1).
    let mut bad = vec![0u8; 4];
    bad.extend_from_slice(&0u32.to_le_bytes());
    bad.extend_from_slice(&[0u8; 8]);
    bad.extend_from_slice(b"body");
    fs::write(cache3.join("stale.cpython-312.pyc"), bad).unwrap();
    let err3 = cached_pyc_for_source(&py3).unwrap_err();
    assert!(err3.to_string().contains("not unchecked-hash"));
}

// ── collect ────────────────────────────────────────────────────────────────

// TIER: unit — eligibility + sorted `(rel, src)` pairs, `__pycache__` excluded.
// PARITY: hpkg_packages._collect_package_members @ a6d60ed
#[test]
fn unit_collect_package_members_sorted_and_complete() {
    let dir = tempfile::tempdir().unwrap();
    let site = make_manual_baked_site(dir.path());
    let pkg = site.join("lark_oapi");
    let dist = site.join("lark_oapi-1.7.5.dist-info");
    let members = collect_package_members(&site, &pkg, &dist).unwrap();
    let names: Vec<&str> = members.iter().map(|(rel, _)| rel.as_str()).collect();
    // Sorted by archive path.
    let mut sorted = names.clone();
    sorted.sort();
    assert_eq!(names, sorted);
    for expected in [
        "lark_oapi/__init__.py",
        "lark_oapi/__init__.pyc",
        "lark_oapi/api/__init__.py",
        "lark_oapi/api/__init__.pyc",
        "lark_oapi/api/im/__init__.py",
        "lark_oapi/api/im/__init__.pyc",
        "lark_oapi/api/im/client.py",
        "lark_oapi/api/im/client.pyc",
        "lark_oapi-1.7.5.dist-info/METADATA",
        "lark_oapi-1.7.5.dist-info/WHEEL",
        "lark_oapi-1.7.5.dist-info/top_level.txt",
    ] {
        assert!(names.contains(&expected), "missing {expected}: {names:?}");
    }
    assert!(!names.iter().any(|n| n.contains("__pycache__")));
}

// TIER: unit — non-Python payloads and symlinks are ineligible.
// PARITY: test_pack_site_package_hpkg_fails_closed_on_native_or_data_files_or_missing_pyc @ a6d60ed
#[test]
fn unit_collect_rejects_data_files_and_symlinks() {
    let dir = tempfile::tempdir().unwrap();
    let site = make_manual_baked_site(dir.path());
    write_text(&site.join("lark_oapi/data.json"), "{}");
    let err = collect_package_members(
        &site,
        &site.join("lark_oapi"),
        &site.join("lark_oapi-1.7.5.dist-info"),
    )
    .unwrap_err();
    assert!(
        err.to_string().contains("ineligible") || err.to_string().contains("non-Python"),
        "unexpected: {err}"
    );

    let dir2 = tempfile::tempdir().unwrap();
    let site2 = make_manual_baked_site(dir2.path());
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(
            site2.join("lark_oapi/api/im/client.py"),
            site2.join("lark_oapi/link.py"),
        )
        .unwrap();
        let err2 = collect_package_members(
            &site2,
            &site2.join("lark_oapi"),
            &site2.join("lark_oapi-1.7.5.dist-info"),
        )
        .unwrap_err();
        assert!(err2.to_string().contains("symlink/junction"));
    }
}

// ── deterministic zip ──────────────────────────────────────────────────────

// TIER: unit — `ZIP_STORED`, deterministic stamp, `0o644`, byte-identical reruns.
// PARITY: hpkg_packages._write_deterministic_hpkg @ a6d60ed
#[test]
fn unit_write_deterministic_hpkg_is_stored_and_repeatable() {
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("a.py");
    let b = dir.path().join("sub/b.py");
    write_text(&a, "X = 1\n");
    write_text(&b, "Y = 2\n");
    let members = vec![
        ("pkg/a.py".to_string(), a.clone()),
        ("pkg/sub/b.py".to_string(), b.clone()),
    ];
    let first = dir.path().join("first.hpkg");
    let second = dir.path().join("second.hpkg");
    write_deterministic_hpkg(&first, &members).unwrap();
    write_deterministic_hpkg(&second, &members).unwrap();
    assert_eq!(fs::read(&first).unwrap(), fs::read(&second).unwrap());

    let file = fs::File::open(&first).unwrap();
    let mut archive = zip::ZipArchive::new(file).unwrap();
    assert_eq!(archive.len(), 2);
    let mut seen = HashSet::new();
    for i in 0..archive.len() {
        let entry = archive.by_index(i).unwrap();
        assert_eq!(
            entry.compression(),
            zip::CompressionMethod::Stored,
            "must be ZIP_STORED"
        );
        let dt = entry.last_modified().expect("zip datetime");
        assert_eq!((dt.year(), dt.month(), dt.day(), dt.hour(), dt.minute(), dt.second()), (2026, 1, 1, 0, 0, 0));
        assert_eq!(entry.unix_mode().unwrap_or(0) & 0o777, 0o644);
        seen.insert(entry.name().to_string());
    }
    assert!(seen.contains("pkg/a.py") && seen.contains("pkg/sub/b.py"));
}

// ── pth ────────────────────────────────────────────────────────────────────

// TIER: unit — sorted, de-duplicated `_hermes_hpkg.pth`.
// PARITY: hpkg_packages._update_hpkg_pth @ a6d60ed
#[test]
fn unit_update_hpkg_pth_sorts_and_dedups() {
    let dir = tempfile::tempdir().unwrap();
    let site = dir.path().join("site");
    fs::create_dir_all(&site).unwrap();
    let pth = update_hpkg_pth(&site, "lark_oapi.hpkg").unwrap();
    assert_eq!(pth.file_name().unwrap(), HPKG_PTH_NAME);
    assert_eq!(fs::read_to_string(&pth).unwrap(), "lark_oapi.hpkg\n");
    // Idempotent and sorted with a second archive.
    update_hpkg_pth(&site, "aaa.hpkg").unwrap();
    update_hpkg_pth(&site, "lark_oapi.hpkg").unwrap();
    assert_eq!(
        fs::read_to_string(&pth).unwrap(),
        "aaa.hpkg\nlark_oapi.hpkg\n"
    );
}

// ── pack gates (no interpreter) ────────────────────────────────────────────

// TIER: unit — missing package returns `None` without side effects.
// PARITY: hpkg_packages.pack_site_package_hpkg (`not installed -> None`) @ a6d60ed
#[test]
fn unit_pack_returns_none_when_package_missing() {
    let dir = tempfile::tempdir().unwrap();
    let site = dir.path().join("site");
    fs::create_dir_all(&site).unwrap();
    let python = dir.path().join("no-python");
    let result = pack_site_package_hpkg(&site, "lark_oapi", &python).unwrap();
    assert!(result.is_none());
    assert!(!site.join("lark_oapi.hpkg").exists());
}

// TIER: unit — data files fail the pack with the loose tree untouched.
// PARITY: test_pack_site_package_hpkg_fails_closed_on_native_or_data_files_or_missing_pyc @ a6d60ed
#[test]
fn unit_pack_fails_closed_on_data_file() {
    let dir = tempfile::tempdir().unwrap();
    let site = make_manual_baked_site(dir.path());
    write_text(&site.join("lark_oapi/data.json"), "{}");
    let err = pack_site_package_hpkg(&site, "lark_oapi", &PathBuf::from("python3"))
        .unwrap_err();
    assert!(
        err.to_string().contains("ineligible") || err.to_string().contains("non-Python"),
        "unexpected: {err}"
    );
    assert!(site.join("lark_oapi/__init__.py").is_file());
    assert!(!site.join("lark_oapi.hpkg").exists());
}

// TIER: unit — a `.py` without baked bytecode fails before any archive exists.
// PARITY: test_pack_site_package_hpkg_fails_closed_on_native_or_data_files_or_missing_pyc @ a6d60ed
#[test]
fn unit_pack_fails_on_missing_baked_pyc() {
    let dir = tempfile::tempdir().unwrap();
    let site = make_manual_baked_site(dir.path());
    let stray = site.join("lark_oapi/api/im/__pycache__");
    for entry in fs::read_dir(&stray).unwrap() {
        let entry = entry.unwrap();
        if entry.file_name().to_string_lossy().starts_with("client.") {
            fs::remove_file(entry.path()).unwrap();
        }
    }
    let err = pack_site_package_hpkg(&site, "lark_oapi", &PathBuf::from("python3"))
        .unwrap_err();
    assert!(
        err.to_string().to_lowercase().contains("bytecode")
            || err.to_string().to_lowercase().contains("pyc"),
        "unexpected: {err}"
    );
    assert!(!site.join("lark_oapi.hpkg").exists());
}

// TIER: unit — subprocess seams fail closed without a staged interpreter.
// PARITY: hpkg_packages._verify_staged_import / bytecode audit error arms @ a6d60ed
#[test]
fn unit_subprocess_seams_fail_closed_on_missing_interpreter() {
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("no-such-python");
    assert!(verify_staged_import(&missing, dir.path(), "pkg", "pkg.hpkg", "pkg").is_err());
    assert!(verify_hpkg_archive_bytecode(&dir.path().join("no.hpkg"), &missing).is_err());
    assert!(
        compile_deterministic_pycs(&missing, &[], dir.path())
            .is_err()
    );
}

// ── full pack (staged python3) ─────────────────────────────────────────────

// TIER: integration — deterministic `ZIP_STORED` `.hpkg` + zipimport + audit.
// PARITY: test_pack_lark_oapi_hpkg_is_deterministic_importable_and_audited_by_bytecode @ a6d60ed
#[test]
fn integration_pack_lark_oapi_is_deterministic_importable_and_audited() {
    if !python3_available() {
        eprintln!("SKIP: python3 not on PATH; CI provides it");
        return;
    }
    let python = find_python3();
    let dir = tempfile::tempdir().unwrap();

    let site = make_real_baked_site(&dir.path().join("run1"), &python);
    let info = pack_site_package_hpkg(&site, "lark_oapi", &python)
        .unwrap()
        .expect("lark_oapi must pack");
    assert_eq!(info.package, "lark_oapi");
    assert_eq!(info.archive, "lark_oapi.hpkg");
    assert!(info.members >= 11, "members: {}", info.members);
    assert!(info.pyc_checked >= 4, "checked: {}", info.pyc_checked);

    let archive = site.join("lark_oapi.hpkg");
    let pth = site.join(HPKG_PTH_NAME);
    assert!(archive.is_file());
    assert_eq!(fs::read_to_string(&pth).unwrap(), "lark_oapi.hpkg\n");
    assert!(!site.join("lark_oapi").exists());
    assert!(!site.join("lark_oapi-1.7.5.dist-info").exists());

    let file = fs::File::open(&archive).unwrap();
    let mut zf = zip::ZipArchive::new(file).unwrap();
    let mut names = Vec::new();
    for i in 0..zf.len() {
        let entry = zf.by_index(i).unwrap();
        assert_eq!(entry.compression(), zip::CompressionMethod::Stored);
        names.push(entry.name().to_string());
    }
    for expected in [
        "lark_oapi/__init__.py",
        "lark_oapi/__init__.pyc",
        "lark_oapi/api/im/client.py",
        "lark_oapi/api/im/client.pyc",
        "lark_oapi-1.7.5.dist-info/METADATA",
    ] {
        assert!(names.contains(&expected.to_string()), "missing {expected}: {names:?}");
    }
    assert!(!names.iter().any(|n| n.contains("__pycache__")));

    // Byte-for-byte deterministic across runs.
    let site2 = make_real_baked_site(&dir.path().join("run2"), &python);
    pack_site_package_hpkg(&site2, "lark_oapi", &python)
        .unwrap()
        .expect("second pack must succeed");
    assert_eq!(
        fs::read(&archive).unwrap(),
        fs::read(site2.join("lark_oapi.hpkg")).unwrap()
    );

    // Real runtime import via `site.addsitedir` (launcher path).
    let probe = concat!(
        "import importlib.metadata, inspect, site, sys\n",
        "site.addsitedir(sys.argv[1])\n",
        "import lark_oapi\n",
        "from lark_oapi.api.im.client import ping\n",
        "assert type(lark_oapi.__loader__).__name__ == 'zipimporter', lark_oapi.__loader__\n",
        "assert ping() == 'pong from lark_oapi hpkg'\n",
        "assert importlib.metadata.version('lark-oapi') == '1.7.5'\n",
        "assert 'Synthetic lark_oapi root' in inspect.getsource(lark_oapi)\n",
    );
    let out = Command::new(&python)
        .args(["-S", "-c", probe])
        .arg(site.to_string_lossy().into_owned())
        .output()
        .expect("spawn staged import probe");
    assert!(
        out.status.success(),
        "probe failed: {} {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );

    // Coverage gate judges the archive the way zipimport will.
    let (checked, missing, unparseable) =
        verify_hpkg_archive_bytecode(&archive, &python).unwrap();
    assert!(checked >= 4 && missing.is_empty() && unparseable == 0);
}

// TIER: integration — the staged probe judges the staged site alone.
// PARITY: test_pack_probe_ignores_the_builders_pythonpath @ a6d60ed
#[test]
fn integration_pack_probe_ignores_builder_pythonpath() {
    if !python3_available() {
        eprintln!("SKIP: python3 not on PATH; CI provides it");
        return;
    }
    let python = find_python3();
    let dir = tempfile::tempdir().unwrap();
    let shadow = dir.path().join("builder-path/lark_oapi");
    fs::create_dir_all(&shadow).unwrap();
    write_text(&shadow.join("__init__.py"), "");
    let old = std::env::var_os("PYTHONPATH");
    std::env::set_var("PYTHONPATH", shadow.parent().unwrap());
    let site = make_real_baked_site(&dir.path().join("staged"), &python);
    let result = pack_site_package_hpkg(&site, "lark_oapi", &python).unwrap();
    match old {
        Some(value) => std::env::set_var("PYTHONPATH", value),
        None => std::env::remove_var("PYTHONPATH"),
    }
    assert!(result.is_some());
}
