//! Parity tests for `tools/skills_hub_install.py` @ a6d60ed.
//!
//! Oracle: source-as-oracle (no dedicated upstream test file for this split;
//! cases mirror `tests/tools/test_skills_hub.py` install-path/quarantine/update
//! classes plus `test_skills_hub_install_isolation.py`). Every assertion pins
//! an upstream message substring or hash contract; checks deferred to CI are
//! the executable gate only.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use hermes_tools::skills_hub_install::{
    bundle_content_hash, category_skill_dirs, check_for_skill_updates, check_install_target,
    dir_content_hash, discard_quarantine, install_from_quarantine, normalize_lock_install_path,
    quarantine_bundle, resolve_lock_install_path, source_matches, uninstall_skill, validate_bundle_rel_path,
    validate_install_parent_path, validate_skill_name, HubDirs, InstallError, InstalledEntry, SkillBundle,
    SkillSource, UpdateStatus, INSTALL_LOCK_TIMEOUT_S, LARGE_SKILL_MD_BYTES,
};

fn str_files(pairs: &[(&str, &[u8])]) -> BTreeMap<String, Vec<u8>> {
    pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_vec()))
        .collect()
}

fn bundle(name: &str, files: BTreeMap<String, Vec<u8>>) -> SkillBundle {
    SkillBundle::new(name, files, "official", "official/demo", "builtin")
}

fn hub_dirs(base: &Path) -> HubDirs {
    let skills = base.join("skills");
    fs::create_dir_all(&skills).unwrap();
    let dirs = HubDirs::new(&skills);
    fs::create_dir_all(&dirs.quarantine_dir).unwrap();
    dirs
}

#[test]
fn skills_hub_install_timeout_is_600s() {
    assert_eq!(INSTALL_LOCK_TIMEOUT_S, 600.0);
    assert_eq!(LARGE_SKILL_MD_BYTES, 100_000);
}

// --- Path validators (upstream _normalize_bundle_path family) ---

#[test]
fn skill_name_rejects_nested_and_special() {
    assert!(validate_skill_name("demo").is_ok());
    for bad in ["", ".", "a/b", "a\\b", "..", "../x", "C:/x", "a:b", "C:"] {
        let err = validate_skill_name(bad).unwrap_err();
        assert!(format!("{err}").contains("Unsafe"), "bad={bad} err={err}");
    }
}

#[test]
fn bundle_rel_path_colon_guard_covers_whole_class() {
    for bad in [
        "scripts/helper.py:payload",
        "scripts/a:b.py",
        "a:b/scripts/helper.py",
        "scripts/helper.py:",
        "C:",
        "C:/Windows/System32",
    ] {
        let err = validate_bundle_rel_path(bad).unwrap_err();
        assert!(
            format!("{err}").contains("Unsafe bundle file path"),
            "bad={bad} err={err}"
        );
    }
    assert_eq!(
        validate_bundle_rel_path("scripts/helper.py").unwrap(),
        "scripts/helper.py"
    );
    assert_eq!(
        validate_bundle_rel_path("assets/data/sample.wav").unwrap(),
        "assets/data/sample.wav"
    );
    for bad in ["../../../escape.txt", "/abs/path.txt", ""] {
        assert!(validate_bundle_rel_path(bad).is_err(), "bad={bad}");
    }
}

#[test]
fn install_parent_path_allows_nesting_but_not_escapes() {
    assert_eq!(validate_install_parent_path("mlops/training").unwrap(), "mlops/training");
    for bad in ["", "..", "../x", "/abs", "a:b"] {
        assert!(validate_install_parent_path(bad).is_err(), "bad={bad}");
    }
}

#[test]
fn lock_install_path_must_end_with_skill_name() {
    assert_eq!(
        normalize_lock_install_path("mlops/training/demo", "demo").unwrap(),
        "mlops/training/demo"
    );
    for bad in ["", ".", "..", "../../etc/passwd", "/etc/passwd", "other/demo2", "demo/child"] {
        let err = normalize_lock_install_path(bad, "demo").unwrap_err();
        assert!(format!("{err}").contains("Unsafe"), "bad={bad} err={err}");
    }
}

#[test]
fn resolve_lock_install_path_rejects_escape_and_root() {
    let base = tempfile::tempdir().unwrap();
    let skills = base.path().join("skills");
    fs::create_dir_all(&skills).unwrap();
    for bad in ["../outside", "demo/../../x"] {
        let err = resolve_lock_install_path(bad, "demo", &skills).unwrap_err();
        assert!(format!("{err}").contains("Unsafe install path"), "{bad}: {err}");
    }
    // Empty/`.` normalizes away from the skill name and is rejected at shape time.
    assert!(resolve_lock_install_path("", "demo", &skills).is_err());
}

#[test]
#[cfg(unix)]
fn resolve_lock_install_path_refuses_symlink_redirect() {
    use std::os::unix::fs::symlink;
    let base = tempfile::tempdir().unwrap();
    let skills = base.path().join("skills");
    fs::create_dir_all(&skills).unwrap();
    let outside = base.path().join("outside");
    fs::create_dir_all(&outside).unwrap();
    symlink(&outside, skills.join("link")).unwrap();
    let err = resolve_lock_install_path("link/demo", "demo", &skills).unwrap_err();
    assert!(format!("{err}").contains("Unsafe install path"), "{err}");
}

// --- Bundle hashing ---

#[test]
fn bundle_content_hash_matches_installed_content_hash() {
    let base = tempfile::tempdir().unwrap();
    let skill_dir = base.path().join("demo-skill");
    fs::create_dir_all(skill_dir.join("references")).unwrap();
    fs::write(skill_dir.join("SKILL.md"), "same content").unwrap();
    fs::write(skill_dir.join("references/checklist.md"), b"- [ ] security\n").unwrap();

    let b = SkillBundle::new(
        "demo-skill",
        str_files(&[
            ("SKILL.md", b"same content"),
            ("references/checklist.md", b"- [ ] security\n"),
        ]),
        "github",
        "owner/repo/demo-skill",
        "community",
    );
    assert_eq!(bundle_content_hash(&b), dir_content_hash(&skill_dir).unwrap());
}

#[test]
fn bundle_hash_normalizes_windows_separators_and_mixes_paths() {
    let a = SkillBundle::new(
        "d",
        str_files(&[("a.md", b"x"), ("b.md", b"y")]),
        "github",
        "o/r/d",
        "community",
    );
    let mut swapped_files = str_files(&[("a.md", b"y"), ("b.md", b"x")]);
    let swapped = SkillBundle::new("d", swapped_files.clone(), "github", "o/r/d", "community");
    assert_ne!(bundle_content_hash(&a), bundle_content_hash(&swapped));

    // Backslash keys hash like forward slashes (fix for #62310).
    swapped_files.clear();
    swapped_files.insert("refs\\notes.md".to_string(), b"n".to_vec());
    let win = SkillBundle::new("d", swapped_files, "github", "o/r/d", "community");
    let posix = SkillBundle::new(
        "d",
        str_files(&[("refs/notes.md", b"n")]),
        "github",
        "o/r/d",
        "community",
    );
    assert_eq!(bundle_content_hash(&win), bundle_content_hash(&posix));

    let h = bundle_content_hash(&a);
    assert!(h.starts_with("sha256:"), "{h}");
    assert_eq!(h.len(), "sha256:".len() + 16, "{h}");
}

#[test]
fn source_alias_skills_sh_matches_skills_sh() {
    assert!(source_matches("skills-sh", "skills.sh"));
    assert!(source_matches("github", "github"));
    assert!(!source_matches("github", "clawhub"));
}

// --- Quarantine ---

#[test]
fn quarantine_writes_binary_files_verbatim_lf() {
    let base = tempfile::tempdir().unwrap();
    let dirs = hub_dirs(base.path());
    let q = quarantine_bundle(
        &bundle(
            "neutts",
            str_files(&[
                ("SKILL.md", b"---\nname: neutts\n---\n"),
                ("assets/neutts-cli/samples/jo.wav", b"RIFF\x00\x01fakewav"),
            ]),
        ),
        &dirs.quarantine_dir,
    )
    .unwrap();
    assert_eq!(q.file_name().unwrap(), "neutts");
    assert!(fs::read(q.join("SKILL.md")).unwrap().starts_with(b"---"));
    assert_eq!(
        fs::read(q.join("assets/neutts-cli/samples/jo.wav")).unwrap().as_slice(),
        b"RIFF\x00\x01fakewav".as_slice()
    );
    assert!(!fs::read(q.join("SKILL.md")).unwrap().contains(&b'\r'));
}

#[test]
fn quarantine_rejects_traversal_absolute_and_colon_before_disk() {
    let base = tempfile::tempdir().unwrap();
    let dirs = hub_dirs(base.path());
    for bad in ["../../../escape.txt", "/tmp/outside.txt", "scripts/helper.py:payload"] {
        let mut files = str_files(&[("SKILL.md", b"---\nname: demo\n---\n")]);
        files.insert(bad.to_string(), b"owned".to_vec());
        let err = quarantine_bundle(&bundle("demo", files), &dirs.quarantine_dir).unwrap_err();
        assert!(
            format!("{err}").contains("Unsafe bundle file path"),
            "bad={bad} err={err}"
        );
    }
    assert!(fs::read_dir(&dirs.quarantine_dir).unwrap().next().is_none());
    assert!(!base.path().join("escape.txt").exists());
}

#[test]
fn concurrent_quarantines_of_one_name_never_share_a_tree() {
    let base = tempfile::tempdir().unwrap();
    let dirs = hub_dirs(base.path());
    let mk = |body: &[u8]| {
        bundle(
            "demo",
            str_files(&[("SKILL.md", body)]),
        )
    };
    let first = quarantine_bundle(&mk(b"---\nname: demo\n---\nfirst\n"), &dirs.quarantine_dir).unwrap();
    let second = quarantine_bundle(&mk(b"---\nname: demo\n---\nsecond\n"), &dirs.quarantine_dir).unwrap();
    assert_ne!(first, second);
    assert_eq!(first.file_name().unwrap(), "demo");
    assert!(fs::read(first.join("SKILL.md")).unwrap().ends_with(b"first\n"));
    assert!(fs::read(second.join("SKILL.md")).unwrap().ends_with(b"second\n"));
    discard_quarantine(&first, &dirs.quarantine_dir);
    assert!(!first.parent().unwrap().exists());
    assert!(second.join("SKILL.md").exists());
}

#[test]
#[cfg(unix)]
fn symlinked_quarantine_root_is_refused() {
    use std::os::unix::fs::symlink;
    let base = tempfile::tempdir().unwrap();
    let dirs = hub_dirs(base.path());
    let redirected = base.path().join("redirected");
    fs::create_dir_all(&redirected).unwrap();
    fs::remove_dir_all(&dirs.quarantine_dir).unwrap();
    symlink(&redirected, &dirs.quarantine_dir).unwrap();
    let err = quarantine_bundle(
        &bundle("demo", str_files(&[("SKILL.md", b"---\nname: demo\n---\n")])),
        &dirs.quarantine_dir,
    )
    .unwrap_err();
    assert!(format!("{err}").contains("quarantine directory"), "{err}");
    assert!(fs::read_dir(&redirected).unwrap().next().is_none());
}

// --- Install targets ---

fn quarantined_skill(_base: &tempfile::TempDir, dirs: &HubDirs, name: &str, body: &[u8]) -> PathBuf {
    // Each install needs its own quarantine tree (install moves it).
    quarantine_bundle(&bundle(name, str_files(&[("SKILL.md", body)])), &dirs.quarantine_dir).unwrap()
}

#[test]
fn install_from_quarantine_leaves_no_staging_dir() {
    let base = tempfile::tempdir().unwrap();
    let dirs = hub_dirs(base.path());
    let q = quarantined_skill(&base, &dirs, "demo", b"---\nname: demo\n---\n");
    let installed =
        install_from_quarantine(&q, "demo", "", &bundle("demo", str_files(&[("SKILL.md", b"---\nname: demo\n---\n")])), "safe", None, &dirs)
            .unwrap();
    assert!(installed.join("SKILL.md").exists());
    assert!(fs::read_dir(&dirs.quarantine_dir).unwrap().next().is_none());
}

#[test]
#[cfg(unix)]
fn install_from_quarantine_rejects_symlinks() {
    use std::os::unix::fs::symlink;
    let base = tempfile::tempdir().unwrap();
    let dirs = hub_dirs(base.path());
    let q = quarantined_skill(&base, &dirs, "bad-skill", b"---\nname: bad-skill\n---\n");
    let secret = base.path().join("secret.txt");
    fs::write(&secret, "data exfiltration payload\n").unwrap();
    let Ok(_) = symlink(&secret, q.join("leak.txt")) else {
        return;
    };
    let err = install_from_quarantine(
        &q,
        "bad-skill",
        "",
        &bundle("bad-skill", str_files(&[("SKILL.md", b"---\nname: bad-skill\n---\n")])),
        "safe",
        None,
        &dirs,
    )
    .unwrap_err();
    assert!(format!("{err}").contains("symlink"), "{err}");
    assert!(!dirs.skills_dir.join("bad-skill/leak.txt").exists());
    assert_eq!(fs::read_to_string(&secret).unwrap(), "data exfiltration payload\n");
}

#[test]
fn install_rejects_category_bucket_overwrite() {
    let base = tempfile::tempdir().unwrap();
    let dirs = hub_dirs(base.path());
    let category = dirs.skills_dir.join("research");
    for skill in ["alpha", "bravo", "charlie"] {
        let d = category.join(skill);
        fs::create_dir_all(&d).unwrap();
        fs::write(d.join("SKILL.md"), format!("name: {skill}")).unwrap();
    }
    let q = quarantined_skill(&base, &dirs, "research", b"---\nname: research\n---\n");
    let err = install_from_quarantine(
        &q,
        "research",
        "",
        &bundle("research", str_files(&[("SKILL.md", b"---\nname: research\n---\n")])),
        "safe",
        None,
        &dirs,
    )
    .unwrap_err();
    let msg = format!("{err}");
    assert!(msg.contains("Refusing to overwrite category directory"), "{msg}");
    assert!(category.join("alpha/SKILL.md").exists());
    assert!(category.join("bravo/SKILL.md").exists());
    assert!(category.join("charlie/SKILL.md").exists());
}

#[test]
fn install_rejects_nested_only_category() {
    let base = tempfile::tempdir().unwrap();
    let dirs = hub_dirs(base.path());
    for (sub, name) in [("training", "trl"), ("inference", "vllm")] {
        let d = dirs.skills_dir.join("mlops").join(sub).join(name);
        fs::create_dir_all(&d).unwrap();
        fs::write(d.join("SKILL.md"), format!("---\nname: {name}\n---\n")).unwrap();
    }
    let q = quarantined_skill(&base, &dirs, "mlops", b"---\nname: mlops\n---\n");
    let err = install_from_quarantine(
        &q,
        "mlops",
        "",
        &bundle("mlops", str_files(&[("SKILL.md", b"---\nname: mlops\n---\n")])),
        "safe",
        None,
        &dirs,
    )
    .unwrap_err();
    assert!(format!("{err}").contains("category directory"), "{err:?}");
    assert!(dirs.skills_dir.join("mlops/training/trl/SKILL.md").is_file());
}

#[test]
fn install_allows_existing_skill_overwrite_and_empty_dir() {
    let base = tempfile::tempdir().unwrap();
    let dirs = hub_dirs(base.path());
    let existing = dirs.skills_dir.join("my-skill");
    fs::create_dir_all(existing.join("refs")).unwrap();
    fs::write(existing.join("SKILL.md"), "old content").unwrap();
    let q = quarantined_skill(&base, &dirs, "my-skill", b"---\nname: my-skill\n---\nnew");
    let installed = install_from_quarantine(
        &q,
        "my-skill",
        "",
        &bundle("my-skill", str_files(&[("SKILL.md", b"---\nname: my-skill\n---\nnew")])),
        "safe",
        None,
        &dirs,
    )
    .unwrap();
    assert!(fs::read_to_string(installed.join("SKILL.md")).unwrap().contains("new"));

    let empty: PathBuf = dirs.skills_dir.join("empty-cat");
    fs::create_dir_all(&empty).unwrap();
    let q2 = quarantined_skill(&base, &dirs, "empty-cat", b"---\nname: empty-cat\n---\n");
    let installed2 = install_from_quarantine(
        &q2,
        "empty-cat",
        "",
        &bundle("empty-cat", str_files(&[("SKILL.md", b"---\nname: empty-cat\n---\n")])),
        "safe",
        None,
        &dirs,
    )
    .unwrap();
    assert!(installed2.join("SKILL.md").exists());
}

#[test]
fn install_rejects_category_inside_skill_and_file_collision() {
    let base = tempfile::tempdir().unwrap();
    let dirs = hub_dirs(base.path());
    let outer = dirs.skills_dir.join("outer");
    fs::create_dir_all(&outer).unwrap();
    fs::write(outer.join("SKILL.md"), "outer").unwrap();
    let q = quarantined_skill(&base, &dirs, "inner", b"inner");
    let err = install_from_quarantine(
        &q,
        "inner",
        "outer",
        &bundle("inner", str_files(&[("SKILL.md", b"inner")])),
        "safe",
        None,
        &dirs,
    )
    .unwrap_err();
    assert!(format!("{err}").contains("Refusing to install into"), "{err}");

    fs::write(dirs.skills_dir.join("blocker"), "regular file").unwrap();
    let q2 = quarantined_skill(&base, &dirs, "blocker", b"blocker");
    let err2 = install_from_quarantine(
        &q2,
        "blocker",
        "",
        &bundle("blocker", str_files(&[("SKILL.md", b"blocker")])),
        "safe",
        None,
        &dirs,
    )
    .unwrap_err();
    assert!(format!("{err2}").contains("already exists and is not a directory"), "{err2}");
}

#[test]
fn install_records_lock_and_audit() {
    let base = tempfile::tempdir().unwrap();
    let dirs = hub_dirs(base.path());
    let q = quarantined_skill(&base, &dirs, "demo", b"---\nname: demo\n---\n");
    install_from_quarantine(
        &q,
        "demo",
        "",
        &bundle("demo", str_files(&[("SKILL.md", b"---\nname: demo\n---\n")])),
        "safe",
        None,
        &dirs,
    )
    .unwrap();
    let lock: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&dirs.lock_file).unwrap()).unwrap();
    assert_eq!(lock["installed"]["demo"]["source"], serde_json::json!("official"));
    assert_eq!(
        lock["installed"]["demo"]["install_path"],
        serde_json::json!("demo")
    );
    let audit = fs::read_to_string(&dirs.audit_log).unwrap();
    assert!(audit.contains("INSTALL demo official:builtin safe"), "{audit}");
}

// --- Uninstall ---

#[test]
fn uninstall_unknown_name_returns_false() {
    let base = tempfile::tempdir().unwrap();
    let dirs = hub_dirs(base.path());
    let (ok, msg) = uninstall_skill("ghost", &dirs).unwrap();
    assert!(!ok);
    assert!(msg.contains("is not a hub-installed skill"), "{msg}");
}

#[test]
fn uninstall_rejects_poisoned_and_missing_paths() {
    let base = tempfile::tempdir().unwrap();
    let dirs = hub_dirs(base.path());
    // Poisoned absolute path written past the validator (hand-edited lock).
    let victim = base.path().join("victim");
    fs::create_dir_all(&victim).unwrap();
    fs::write(victim.join("file.txt"), "important").unwrap();
    fs::write(
        &dirs.lock_file,
        serde_json::json!({"version": 1, "installed": {"evil": {
            "source": "github", "identifier": "x", "trust_level": "trusted",
            "scan_verdict": "pass", "content_hash": "h",
            "install_path": victim.to_string_lossy(), "files": [],
            "metadata": {}, "installed_at": "now", "updated_at": "now"}}})
        .to_string(),
    )
    .unwrap();
    let (ok, msg) = uninstall_skill("evil", &dirs).unwrap();
    assert!(!ok);
    assert!(msg.contains("Refusing to uninstall"), "{msg}");
    assert!(victim.join("file.txt").exists());

    // Traversal + empty install paths are equally refused.
    for bad in ["../outside", ""] {
        fs::write(
            &dirs.lock_file,
            serde_json::json!({"version": 1, "installed": {"evil": {
                "source": "github", "identifier": "x", "trust_level": "trusted",
                "scan_verdict": "pass", "content_hash": "h",
                "install_path": bad, "files": [],
                "metadata": {}, "installed_at": "now", "updated_at": "now"}}})
            .to_string(),
        )
        .unwrap();
        let (ok, msg) = uninstall_skill("evil", &dirs).unwrap();
        assert!(!ok, "bad={bad}");
        assert!(msg.contains("Refusing to uninstall"), "bad={bad} msg={msg}");
    }
}

#[test]
fn uninstall_removes_dir_lock_and_audit() {
    let base = tempfile::tempdir().unwrap();
    let dirs = hub_dirs(base.path());
    let q = quarantined_skill(&base, &dirs, "demo", b"---\nname: demo\n---\n");
    install_from_quarantine(
        &q,
        "demo",
        "",
        &bundle("demo", str_files(&[("SKILL.md", b"---\nname: demo\n---\n")])),
        "safe",
        None,
        &dirs,
    )
    .unwrap();
    assert!(dirs.skills_dir.join("demo").is_dir());
    let (ok, msg) = uninstall_skill("demo", &dirs).unwrap();
    assert!(ok, "{msg}");
    assert!(msg.contains("Uninstalled 'demo' from demo"), "{msg}");
    assert!(!dirs.skills_dir.join("demo").exists());
    let lock: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&dirs.lock_file).unwrap()).unwrap();
    assert!(lock["installed"].get("demo").is_none());
    let audit = fs::read_to_string(&dirs.audit_log).unwrap();
    assert!(audit.contains("UNINSTALL demo"), "{audit}");
}

// --- Update checks ---

struct MapSource {
    id: String,
    bundles: BTreeMap<String, SkillBundle>,
    revisions: BTreeMap<String, String>,
    fetch_calls: std::cell::Cell<usize>,
}

impl MapSource {
    fn github(bundle: Option<SkillBundle>) -> Self {
        let mut bundles = BTreeMap::new();
        if let Some(b) = bundle {
            bundles.insert(b.identifier.clone(), b);
        }
        Self { id: "github".to_string(), bundles, revisions: BTreeMap::new(), fetch_calls: std::cell::Cell::new(0) }
    }
}

impl SkillSource for MapSource {
    fn source_id(&self) -> String {
        self.id.clone()
    }
    fn fetch(&self, identifier: &str) -> Option<SkillBundle> {
        self.fetch_calls.set(self.fetch_calls.get() + 1);
        self.bundles.get(identifier).cloned()
    }
    fn current_revision(&self, identifier: &str) -> String {
        self.revisions.get(identifier).cloned().unwrap_or_default()
    }
}

fn installed_row(name: &str, install_path: &str, hash: &str) -> InstalledEntry {
    InstalledEntry {
        name: name.to_string(),
        identifier: "owner/repo/demo-skill".to_string(),
        source: "github".to_string(),
        content_hash: hash.to_string(),
        install_path: install_path.to_string(),
        source_revision: None,
    }
}

#[test]
fn update_reports_available_vs_uptodate() {
    let base = tempfile::tempdir().unwrap();
    let skills = base.path().join("skills");
    fs::create_dir_all(skills.join("demo-skill")).unwrap();
    let remote = SkillBundle::new(
        "demo-skill",
        str_files(&[("SKILL.md", b"new content")]),
        "github",
        "owner/repo/demo-skill",
        "community",
    );
    let remote_hash = bundle_content_hash(&remote);
    let src = MapSource::github(Some(remote));

    let uptodate = installed_row("demo-skill", "demo-skill", &remote_hash);
    let rows = check_for_skill_updates(&[uptodate], None, &[&src], &skills);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].status, UpdateStatus::UpToDate);
    assert!(rows[0].bundle.is_none());

    let stale = installed_row("demo-skill", "demo-skill", "oldhash");
    let rows = check_for_skill_updates(&[stale], None, &[&src], &skills);
    assert_eq!(rows[0].status, UpdateStatus::UpdateAvailable);
    assert!(rows[0].bundle.is_some());
}

#[test]
fn unusable_entry_reported_without_remote_fetch() {
    let base = tempfile::tempdir().unwrap();
    let skills = base.path().join("skills");
    fs::create_dir_all(&skills).unwrap();
    fs::write(skills.join("demo-skill"), "not an installed directory").unwrap();
    let src = MapSource::github(None);

    // Missing dir -> orphaned.
    let missing = installed_row("ghost", "ghost", "hash");
    // Regular file at target -> orphaned.
    let file_target = installed_row("demo-skill", "demo-skill", "hash");
    // Unsafe + corrupt install paths -> invalid_install, no fetch.
    let unsafe_row = InstalledEntry { install_path: "../outside".to_string(), ..installed_row("demo-skill", "../outside", "hash") };

    let rows = check_for_skill_updates(&[missing, file_target, unsafe_row], None, &[&src], &skills);
    assert_eq!(rows[0].status, UpdateStatus::Orphaned);
    assert_eq!(rows[1].status, UpdateStatus::Orphaned);
    assert_eq!(rows[2].status, UpdateStatus::InvalidInstall);
    for r in &rows {
        assert!(r.bundle.is_none(), "{:?}", r.status);
    }
    // Only no fetches happened for these rows (MapSource counts; orphaned/invalid skip fetch).
    assert_eq!(src.fetch_calls.get(), 0);
}

#[test]
fn update_missing_adapter_reports_unavailable() {
    let base = tempfile::tempdir().unwrap();
    let skills = base.path().join("skills");
    fs::create_dir_all(skills.join("demo-skill")).unwrap();
    let rows = check_for_skill_updates(&[installed_row("demo-skill", "demo-skill", "h")], None, &[], &skills);
    assert_eq!(rows[0].status, UpdateStatus::Unavailable);
}

#[test]
fn update_revision_fast_path_skips_fetch() {
    let base = tempfile::tempdir().unwrap();
    let skills = base.path().join("skills");
    fs::create_dir_all(skills.join("demo-skill")).unwrap();
    let mut src = MapSource::github(None);
    src.revisions.insert("owner/repo/demo-skill".to_string(), "rev1".to_string());
    let mut row = installed_row("demo-skill", "demo-skill", "h");
    row.source_revision = Some("rev1".to_string());
    let rows = check_for_skill_updates(&[row], None, &[&src], &skills);
    assert_eq!(rows[0].status, UpdateStatus::UpToDate);
    assert_eq!(rows[0].current_hash, "h");
    assert_eq!(rows[0].latest_hash, "h");
    assert_eq!(src.fetch_calls.get(), 0);
}

#[test]
fn category_skill_dirs_ignores_hidden_and_excluded() {
    let base = tempfile::tempdir().unwrap();
    let dir = base.path().join("skills");
    fs::create_dir_all(dir.join(".hidden/s")).unwrap();
    fs::write(dir.join(".hidden/s/SKILL.md"), "x").unwrap();
    fs::create_dir_all(dir.join("node_modules/pkg")).unwrap();
    fs::write(dir.join("node_modules/pkg/SKILL.md"), "x").unwrap();
    fs::create_dir_all(dir.join("mlops/training/trl")).unwrap();
    fs::write(dir.join("mlops/training/trl/SKILL.md"), "x").unwrap();
    let names = category_skill_dirs(&dir);
    assert_eq!(names, vec!["mlops".to_string()]);
}

#[test]
fn install_target_guards_nesting_and_files() {
    let base = tempfile::tempdir().unwrap();
    let skills = base.path().join("skills");
    fs::create_dir_all(skills.join("outer")).unwrap();
    fs::write(skills.join("outer/SKILL.md"), "outer").unwrap();
    let err = check_install_target(&skills.join("outer/inner"), &skills).unwrap_err();
    assert!(matches!(err, InstallError::Unsafe(_)));
    assert!(format!("{err}").contains("Refusing to install into"), "{err}");
}

#[test]
fn hub_install_lock_timeout_message_names_ten_minutes() {
    assert!(hermes_tools::skills_hub_install::install_lock_timeout_message().contains("10 minutes"));
}
