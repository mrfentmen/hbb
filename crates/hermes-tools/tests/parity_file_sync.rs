//! Parity oracles for `terminal_backends.file_sync` @ a6d60ed.
//!
//! Mirrors the behavior contracts in `test_file_sync.py`,
//! `test_file_sync_back.py`, `test_file_sync_upload_snapshot.py` and
//! `test_file_sync_profile_scope.py`. Transport callbacks and tar bytes are
//! local test doubles only; production uses backend callbacks and real files.
//!
//! Checks deferred to CI — agent execution disabled (RULES §0.1).

use std::fs::{self, File, FileTimes};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use hermes_constants::home::{
    get_hermes_home, reset_hermes_home_override, set_hermes_home_override,
};
use hermes_tools::terminal::file_sync::{
    cleanup_stale_sync_back_temp, quoted_mkdir_command, quoted_rm_command, unique_parent_dirs,
    BulkDownloadFn, BulkUploadFn, ClockFn, DeleteFn, FileSyncManager, GetFilesFn, UploadFn,
    SYNC_BACK_TEMP_PREFIX,
};

const REMOTE: &str = "/root/.hermes";

type Calls = Arc<Mutex<Vec<String>>>;

fn temp_dir() -> tempfile::TempDir {
    tempfile::tempdir().expect("temp dir")
}

fn path_string(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn test_manager(
    home: &Path,
    get_files: GetFilesFn,
    upload: UploadFn,
    delete: DeleteFn,
) -> FileSyncManager {
    let token = set_hermes_home_override(Some(home));
    let manager = FileSyncManager::new(get_files, upload, delete);
    reset_hermes_home_override(token);
    manager
}

fn recording_upload() -> (Calls, UploadFn) {
    let calls: Calls = Arc::new(Mutex::new(Vec::new()));
    let log = calls.clone();
    let upload: UploadFn = Box::new(move |_host, remote| {
        log.lock().unwrap().push(remote.to_string());
        Ok(())
    });
    (calls, upload)
}

fn recording_delete() -> (Calls, DeleteFn) {
    let calls: Calls = Arc::new(Mutex::new(Vec::new()));
    let log = calls.clone();
    let delete: DeleteFn = Box::new(move |paths| {
        log.lock().unwrap().extend(paths.iter().cloned());
        Ok(())
    });
    (calls, delete)
}

fn noop_delete() -> DeleteFn {
    Box::new(|_| Ok(()))
}

fn fixed_files(files: Vec<(String, String)>) -> GetFilesFn {
    Box::new(move || files.clone())
}

fn make_tar(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut archive = Vec::new();
    for (name, data) in entries {
        assert!(name.len() < 100, "test tar names must fit the USTAR header");
        let mut header = [0u8; 512];
        header[..name.len()].copy_from_slice(name.as_bytes());
        write_octal(&mut header[100..108], 0o644);
        write_octal(&mut header[108..116], 0);
        write_octal(&mut header[116..124], 0);
        write_octal(&mut header[124..136], data.len() as u64);
        write_octal(&mut header[136..148], 0);
        header[148..156].fill(b' ');
        header[156] = b'0';
        header[257..263].copy_from_slice(b"ustar\0");
        header[263..265].copy_from_slice(b"00");
        let checksum: u64 = header.iter().map(|byte| *byte as u64).sum();
        write_octal(&mut header[148..156], checksum);
        archive.extend_from_slice(&header);
        archive.extend_from_slice(data);
        let padding = (512 - data.len() % 512) % 512;
        archive.resize(archive.len() + padding, 0);
    }
    archive.resize(archive.len() + 1024, 0);
    archive
}

fn write_octal(field: &mut [u8], value: u64) {
    let text = format!("{value:0width$o}", width = field.len() - 1);
    field[..text.len()].copy_from_slice(text.as_bytes());
    field[text.len()] = 0;
}

fn download_of(entries: Vec<(String, Vec<u8>)>) -> BulkDownloadFn {
    Box::new(move |destination| {
        let refs: Vec<(&str, &[u8])> = entries
            .iter()
            .map(|(name, data)| (name.as_str(), data.as_slice()))
            .collect();
        fs::write(destination, make_tar(&refs))?;
        Ok(())
    })
}

fn sha256_hex(data: &[u8]) -> String {
    use sha2::{Digest, Sha256};

    let mut digest = Sha256::new();
    digest.update(data);
    digest
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

#[test]
fn unchanged_files_are_not_reuploaded_and_new_files_are_picked_up() {
    let tmp = temp_dir();
    let home = tmp.path().join("home");
    let first = tmp.path().join("cred_a.json");
    let second = tmp.path().join("skill_main.py");
    fs::write(&first, "content a").unwrap();
    fs::write(&second, "content b").unwrap();

    let pairs: Arc<Mutex<Vec<(String, String)>>> = Arc::new(Mutex::new(vec![
        (path_string(&first), format!("{REMOTE}/cred_a.json")),
        (path_string(&second), format!("{REMOTE}/skill_main.py")),
    ]));
    let files = pairs.clone();
    let get_files: GetFilesFn = Box::new(move || files.lock().unwrap().clone());
    let (uploads, upload) = recording_upload();
    let manager = test_manager(&home, get_files, upload, noop_delete());

    manager.sync(true);
    assert_eq!(uploads.lock().unwrap().len(), 2);
    manager.sync(true);
    assert_eq!(uploads.lock().unwrap().len(), 2, "unchanged files skipped");

    let third = tmp.path().join("new_skill.py");
    fs::write(&third, "new content").unwrap();
    pairs.lock().unwrap().push((
        path_string(&third),
        format!("{REMOTE}/new_skill.py"),
    ));
    manager.sync(true);
    assert_eq!(uploads.lock().unwrap().last().unwrap(), &format!("{REMOTE}/new_skill.py"));
}

#[test]
fn removed_file_triggers_delete() {
    let tmp = temp_dir();
    let host = tmp.path().join("cred_b.json");
    fs::write(&host, "body").unwrap();
    let pairs: Arc<Mutex<Vec<(String, String)>>> = Arc::new(Mutex::new(vec![(
        path_string(&host),
        format!("{REMOTE}/cred_b.json"),
    )]));
    let files = pairs.clone();
    let (deletes, delete) = recording_delete();
    let manager = test_manager(
        &tmp.path().join("home"),
        Box::new(move || files.lock().unwrap().clone()),
        recording_upload().1,
        delete,
    );

    manager.sync(true);
    assert!(deletes.lock().unwrap().is_empty());
    pairs.lock().unwrap().clear();
    manager.sync(true);
    assert_eq!(deletes.lock().unwrap().len(), 1);
    assert_eq!(deletes.lock().unwrap()[0], format!("{REMOTE}/cred_b.json"));
}

#[test]
fn failed_upload_rolls_back_all_state_for_retry() {
    let tmp = temp_dir();
    let home = tmp.path().join("home");
    let files: Vec<(String, String)> = ["a.json", "b.json", "c.json"]
        .iter()
        .map(|name| {
            let path = tmp.path().join(name);
            fs::write(&path, name).unwrap();
            (path_string(&path), format!("{REMOTE}/{name}"))
        })
        .collect();
    let attempts = Arc::new(Mutex::new(0));
    let failing = Arc::new(Mutex::new(true));
    let counter = attempts.clone();
    let should_fail = failing.clone();
    let upload: UploadFn = Box::new(move |_host, _remote| {
        let mut count = counter.lock().unwrap();
        *count += 1;
        if *should_fail.lock().unwrap() && *count % 3 == 2 {
            Err("upload failed".into())
        } else {
            Ok(())
        }
    });
    let manager = test_manager(&home, fixed_files(files), upload, noop_delete());
    manager.sync(true);
    assert_eq!(*attempts.lock().unwrap(), 3, "cycle stops at the failing upload");
    assert!(manager.synced_files().is_empty());
    assert!(manager.pushed_hashes().is_empty());

    // Transport recovers: the same manager retries all three files.
    *failing.lock().unwrap() = false;
    manager.sync(true);
    assert_eq!(*attempts.lock().unwrap(), 6);
    assert_eq!(manager.pushed_hashes().len(), 3);
}

#[test]
fn delete_failure_is_retried_on_the_next_cycle() {
    let tmp = temp_dir();
    let host = tmp.path().join("skill_main.py");
    fs::write(&host, "body").unwrap();
    let pairs: Arc<Mutex<Vec<(String, String)>>> = Arc::new(Mutex::new(vec![(
        path_string(&host),
        format!("{REMOTE}/skill_main.py"),
    )]));
    let files = pairs.clone();
    let attempt = Arc::new(Mutex::new(0));
    let counter = attempt.clone();
    let delete: DeleteFn = Box::new(move |_paths| {
        let mut count = counter.lock().unwrap();
        *count += 1;
        if *count == 1 {
            Err("delete failed".into())
        } else {
            Ok(())
        }
    });
    let manager = test_manager(
        &tmp.path().join("home"),
        Box::new(move || files.lock().unwrap().clone()),
        recording_upload().1,
        delete,
    );
    manager.sync(true);
    pairs.lock().unwrap().clear();
    manager.sync(true); // failed delete, state rolled back
    manager.sync(true); // retry
    assert_eq!(*attempt.lock().unwrap(), 2);
}

#[test]
fn bulk_upload_failure_rolls_back_and_retries_the_whole_batch() {
    let tmp = temp_dir();
    let home = tmp.path().join("home");
    let files: Vec<(String, String)> = ["a", "b", "c"]
        .iter()
        .map(|name| {
            let path = tmp.path().join(name);
            fs::write(&path, name).unwrap();
            (path_string(&path), format!("{REMOTE}/{name}"))
        })
        .collect();
    let calls = Arc::new(Mutex::new(0));
    let counter = calls.clone();
    let bulk: BulkUploadFn = Box::new(move |batch| {
        *counter.lock().unwrap() += 1;
        assert_eq!(batch.len(), 3);
        if *counter.lock().unwrap() == 1 {
            Err("bulk failed".into())
        } else {
            Ok(())
        }
    });
    let manager = test_manager(
        &home,
        fixed_files(files),
        recording_upload().1,
        noop_delete(),
    )
    .with_bulk(Some(bulk), None);
    manager.sync(true);
    assert!(manager.pushed_hashes().is_empty());
    manager.sync(true);
    assert_eq!(*calls.lock().unwrap(), 2);
    assert_eq!(manager.pushed_hashes().len(), 3);
}

#[test]
fn rate_limit_skips_within_interval_and_env_var_forces_sync() {
    let tmp = temp_dir();
    let host = tmp.path().join("token.json");
    fs::write(&host, "v1").unwrap();
    let (uploads, upload) = recording_upload();
    let clock_value = Arc::new(Mutex::new(1000.0_f64));
    let clock: ClockFn = {
        let value = clock_value.clone();
        Arc::new(move || *value.lock().unwrap())
    };
    let manager = test_manager(
        &tmp.path().join("home"),
        fixed_files(vec![(path_string(&host), format!("{REMOTE}/token.json"))]),
        upload,
        noop_delete(),
    )
    .with_sync_interval(10.0)
    .with_clock(clock);

    manager.sync(true);
    assert_eq!(uploads.lock().unwrap().len(), 1);
    manager.sync(false);
    assert_eq!(uploads.lock().unwrap().len(), 1, "inside interval");
    *clock_value.lock().unwrap() = 1012.0;
    manager.sync(false);
    assert_eq!(uploads.lock().unwrap().len(), 1, "past interval, no change");

    fs::write(&host, "v2-longer").unwrap();
    // Safe in edition 2021; each integration test is its own process.
    std::env::set_var("HERMES_FORCE_FILE_SYNC", "1");
    let forced = std::env::var("HERMES_FORCE_FILE_SYNC").unwrap();
    assert_eq!(forced, "1");
    manager.sync(false);
    std::env::remove_var("HERMES_FORCE_FILE_SYNC");
    assert_eq!(uploads.lock().unwrap().len(), 2, "env var forced a sync");
}

#[test]
fn failed_sync_does_not_rate_limit_the_next_retry() {
    let tmp = temp_dir();
    let host = tmp.path().join("token.json");
    fs::write(&host, "body").unwrap();
    let clock_value = Arc::new(Mutex::new(1000.0_f64));
    let clock: ClockFn = {
        let value = clock_value.clone();
        Arc::new(move || *value.lock().unwrap())
    };
    let attempts = Arc::new(Mutex::new(0));
    let counter = attempts.clone();
    let upload: UploadFn = Box::new(move |_host, _remote| {
        *counter.lock().unwrap() += 1;
        Err("transport down".into())
    });
    let manager = test_manager(
        &tmp.path().join("home"),
        fixed_files(vec![(path_string(&host), format!("{REMOTE}/token.json"))]),
        upload,
        noop_delete(),
    )
    .with_sync_interval(10.0)
    .with_clock(clock);
    manager.sync(true);
    *clock_value.lock().unwrap() = 1002.0;
    manager.sync(false);
    assert_eq!(*attempts.lock().unwrap(), 2, "failure did not consume the window");
}

#[test]
fn unreadable_file_during_plan_fails_quietly_and_retries() {
    let tmp = temp_dir();
    let dir = tmp.path().join("rotating-credential");
    fs::create_dir(&dir).unwrap();
    let host = tmp.path().join("credential.json");
    fs::write(&host, "body").unwrap();
    let remote = format!("{REMOTE}/credential.json");
    let pairs: Arc<Mutex<Vec<(String, String)>>> = Arc::new(Mutex::new(vec![(
        path_string(&dir),
        remote.clone(),
    )]));
    let files = pairs.clone();
    let (uploads, upload) = recording_upload();
    let manager = test_manager(
        &tmp.path().join("home"),
        Box::new(move || files.lock().unwrap().clone()),
        upload,
        noop_delete(),
    );
    // Seed a pushed hash: the planner now opens the file to confirm its bytes.
    manager.set_pushed_hashes([(remote.clone(), sha256_hex(b"body"))].into_iter().collect());

    manager.sync(true); // directory read fails; must not panic or commit
    assert!(uploads.lock().unwrap().is_empty());
    assert!(manager.synced_files().get(&remote).is_none());

    *pairs.lock().unwrap() = vec![(path_string(&host), remote.clone())];
    manager.sync(true);
    assert!(uploads.lock().unwrap().is_empty(), "retry confirms pushed bytes");
}

#[test]
fn sync_back_applies_changed_file_and_skips_unchanged_bytes() {
    let tmp = temp_dir();
    let host = tmp.path().join("host/skill.py");
    fs::create_dir_all(host.parent().unwrap()).unwrap();
    fs::write(&host, b"print('v1')").unwrap();
    let remote = format!("{REMOTE}/skill.py");
    let mapping = vec![(path_string(&host), remote.clone())];
    let manager = test_manager(
        &tmp.path().join("home"),
        fixed_files(mapping),
        recording_upload().1,
        noop_delete(),
    )
    .with_bulk(
        None,
        Some(download_of(vec![(
            "root/.hermes/skill.py".to_string(),
            b"print('v2')".to_vec(),
        )])),
    );
    manager.set_pushed_hashes(
        [(remote.clone(), sha256_hex(b"print('v1')"))]
            .into_iter()
            .collect(),
    );

    manager.sync_back(None);
    assert_eq!(fs::read(&host).unwrap(), b"print('v2')".to_vec());
    manager.sync_back(None);
    assert_eq!(fs::read(&host).unwrap(), b"print('v2')".to_vec());
    assert_eq!(manager.pushed_hashes()[&remote], sha256_hex(b"print('v1')"));
}

#[test]
fn sync_back_infers_new_remote_file_in_mapped_directory() {
    let tmp = temp_dir();
    let existing = tmp.path().join("host/skills/existing.py");
    fs::create_dir_all(existing.parent().unwrap()).unwrap();
    fs::write(&existing, b"existing").unwrap();
    let manager = test_manager(
        &tmp.path().join("home"),
        fixed_files(vec![(
            path_string(&existing),
            format!("{REMOTE}/skills/existing.py"),
        )]),
        recording_upload().1,
        noop_delete(),
    )
    .with_bulk(
        None,
        Some(download_of(vec![(
            "root/.hermes/skills/new_skill.py".to_string(),
            b"# new".to_vec(),
        )])),
    );
    manager.set_pushed_hashes([("_sentinel".to_string(), "0".repeat(64))].into_iter().collect());

    manager.sync_back(None);
    assert_eq!(
        fs::read(tmp.path().join("host/skills/new_skill.py")).unwrap(),
        b"# new".to_vec()
    );
}

#[test]
fn sync_back_conflict_applies_remote_version() {
    let tmp = temp_dir();
    let host = tmp.path().join("host/config.json");
    fs::create_dir_all(host.parent().unwrap()).unwrap();
    fs::write(&host, b"{\"v\":1}").unwrap();
    fs::write(&host, b"{\"v\":2}").unwrap();
    let remote = format!("{REMOTE}/config.json");
    let manager = test_manager(
        &tmp.path().join("home"),
        fixed_files(vec![(path_string(&host), remote.clone())]),
        recording_upload().1,
        noop_delete(),
    )
    .with_bulk(
        None,
        Some(download_of(vec![(
            "root/.hermes/config.json".to_string(),
            b"{\"v\":3}".to_vec(),
        )])),
    );
    manager.set_pushed_hashes(
        [(remote, sha256_hex(b"{\"v\":1}"))]
            .into_iter()
            .collect(),
    );
    manager.sync_back(None);
    assert_eq!(fs::read(&host).unwrap(), b"{\"v\":3}".to_vec());
}

#[test]
fn sync_back_retries_then_gives_up_without_raising() {
    let tmp = temp_dir();
    let attempts = Arc::new(Mutex::new(0));
    let counter = attempts.clone();
    let flaky: BulkDownloadFn = Box::new(move |destination| {
        *counter.lock().unwrap() += 1;
        if *counter.lock().unwrap() < 3 {
            return Err("network error".into());
        }
        fs::write(destination, make_tar(&[]))?;
        Ok(())
    });
    let manager = test_manager(
        &tmp.path().join("home"),
        fixed_files(vec![]),
        recording_upload().1,
        noop_delete(),
    )
    .with_bulk(None, Some(flaky))
    .with_sleep(Arc::new(|_| {}));
    manager.set_pushed_hashes([("_sentinel".to_string(), "0".repeat(64))].into_iter().collect());
    manager.sync_back(None);
    assert_eq!(*counter.lock().unwrap(), 3);

    let always: BulkDownloadFn = Box::new(|_| Err("persistent failure".into()));
    let manager = test_manager(
        &tmp.path().join("home"),
        fixed_files(vec![]),
        recording_upload().1,
        noop_delete(),
    )
    .with_bulk(None, Some(always))
    .with_sleep(Arc::new(|_| {}));
    manager.set_pushed_hashes([("_sentinel".to_string(), "0".repeat(64))].into_iter().collect());
    manager.sync_back(None); // no panic, no propagated error
}

#[test]
fn sync_back_size_cap_override_uses_config_yaml() {
    let tmp = temp_dir();
    let home = tmp.path().join("home");
    fs::create_dir_all(&home).unwrap();
    let host = tmp.path().join("skill.md");
    fs::write(&host, b"original").unwrap();
    let remote = format!("{REMOTE}/skill.md");
    let manager = test_manager(
        &home,
        fixed_files(vec![(path_string(&host), remote)]),
        recording_upload().1,
        noop_delete(),
    )
    .with_bulk(
        None,
        Some(download_of(vec![(
            "root/.hermes/skill.md".to_string(),
            b"remote_version".to_vec(),
        )])),
    );
    manager.set_pushed_hashes([("x".to_string(), "0".repeat(64))].into_iter().collect());

    fs::write(home.join("config.yaml"), "terminal:\n  sync_back_max_bytes: 1\n").unwrap();
    manager.sync_back(None);
    assert_eq!(fs::read(&host).unwrap(), b"original".to_vec(), "cap skips extraction");

    fs::write(home.join("config.yaml"), "terminal:\n  sync_back_max_bytes: lots\n").unwrap();
    manager.sync_back(None);
    assert_eq!(fs::read(&host).unwrap(), b"remote_version".to_vec(), "bad cap falls back");
}

#[test]
fn upload_hashes_staged_bytes_and_sync_back_keeps_the_saved_local_copy() {
    for use_bulk in [false, true] {
        let tmp = temp_dir();
        let home = tmp.path().join("home");
        let host = home.join("skills/example/SKILL.md");
        fs::create_dir_all(host.parent().unwrap()).unwrap();
        fs::write(&host, b"original skill").unwrap();
        let remote = format!("{REMOTE}/skills/example/SKILL.md");
        let remote_host = tmp.path().join("remote.md");

        let upload_host = host.clone();
        let upload_remote = remote_host.clone();
        let expected_remote = remote.clone();
        let upload: UploadFn = Box::new(move |source, destination| {
            assert_eq!(destination, expected_remote.as_str());
            let staged = fs::read(source).unwrap();
            fs::write(&upload_host, b"saved while upload is starting").unwrap();
            fs::write(&upload_remote, &staged).unwrap();
            fs::write(&upload_host, b"new local version saved before acknowledgement").unwrap();
            Ok(())
        });
        let bulk_host = host.clone();
        let bulk_remote = remote_host.clone();
        let bulk: Option<BulkUploadFn> = if use_bulk {
            Some(Box::new(move |batch| {
                for (source, _destination) in batch {
                    let staged = fs::read(source).unwrap();
                    fs::write(&bulk_remote, &staged).unwrap();
                    fs::write(
                        &bulk_host,
                        b"new local version saved before acknowledgement",
                    )
                    .unwrap();
                }
                Ok(())
            }))
        } else {
            None
        };
        let download_host = remote_host.clone();
        let download: BulkDownloadFn = Box::new(move |destination| {
            fs::write(
                destination,
                make_tar(&[(
                    "root/.hermes/skills/example/SKILL.md",
                    &fs::read(&download_host).unwrap(),
                )]),
            )?;
            Ok(())
        });
        let manager = test_manager(
            &home,
            fixed_files(vec![(path_string(&host), remote.clone())]),
            upload,
            noop_delete(),
        )
        .with_bulk(bulk, Some(download));

        manager.sync(true);
        let saved = fs::read(&host).unwrap();
        assert_eq!(manager.pushed_hashes()[&remote], sha256_hex(&fs::read(&remote_host).unwrap()));
        manager.sync_back(None);
        assert_eq!(fs::read(&host).unwrap(), saved, "remote echo does not clobber host");
    }
}

#[test]
fn unscoped_thread_sync_binds_the_owning_profile_home() {
    let tmp = temp_dir();
    let owner = tmp.path().join("profiles/reviewer");
    let skill = owner.join("skills/review/SKILL.md");
    fs::create_dir_all(skill.parent().unwrap()).unwrap();
    fs::write(&skill, b"pushed").unwrap();

    let lazy_files: GetFilesFn = Box::new(|| {
        let skills = get_hermes_home().join("skills");
        let mut files = Vec::new();
        if let Ok(entries) = fs::read_dir(&skills) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().is_some_and(|ext| ext == "md") {
                    files.push((
                        path_string(&path),
                        format!("{REMOTE}/skills/{}", path.file_name().unwrap().to_string_lossy()),
                    ));
                }
            }
        }
        files.sort();
        files
    });
    let (uploads, upload) = recording_upload();
    let manager = test_manager(&owner, lazy_files, upload, noop_delete());
    let before = get_hermes_home();

    let worker = std::thread::spawn(move || manager.sync(true));
    worker.join().unwrap();

    assert_eq!(uploads.lock().unwrap().len(), 1);
    assert_eq!(
        uploads.lock().unwrap()[0],
        format!("{REMOTE}/skills/SKILL.md")
    );
    assert_eq!(get_hermes_home(), before, "caller thread not rebound");
    assert_eq!(fs::read(&skill).unwrap(), b"pushed".to_vec());
}

#[test]
fn stale_temp_sweep_removes_only_dead_or_old_entries() {
    let tmp = temp_dir();
    let dead = tmp.path().join(format!("{SYNC_BACK_TEMP_PREFIX}99999998-a.tar"));
    let legacy_fresh = tmp.path().join(format!("{SYNC_BACK_TEMP_PREFIX}legacy.tar"));
    let live_fresh = tmp.path().join(format!("{SYNC_BACK_TEMP_PREFIX}{}-b", std::process::id()));
    let live_old = tmp.path().join(format!("{SYNC_BACK_TEMP_PREFIX}{}-c.tar", std::process::id()));
    let unrelated = tmp.path().join("other-process.tar");
    for path in [&dead, &legacy_fresh, &live_old, &unrelated] {
        fs::write(path, b"x").unwrap();
    }
    fs::create_dir(&live_fresh).unwrap();
    let old = SystemTime::now() - Duration::from_secs(31 * 60);
    File::options()
        .write(true)
        .open(&live_old)
        .unwrap()
        .set_times(FileTimes::new().set_modified(old))
        .unwrap();

    assert_eq!(cleanup_stale_sync_back_temp(Some(tmp.path())), 2);
    assert!(!dead.exists() && !live_old.exists());
    assert!(live_fresh.exists() && legacy_fresh.exists() && unrelated.exists());
}

#[test]
fn remote_shell_helpers_match_upstream_quoting() {
    let paths: Vec<String> = vec![
        "/root/.hermes/a file.json".to_string(),
        "/root/.hermes/it's.txt".to_string(),
    ];
    assert_eq!(
        quoted_rm_command(&paths),
        "rm -f '/root/.hermes/a file.json' '/root/.hermes/it'\"'\"'s.txt'"
    );
    assert_eq!(
        quoted_mkdir_command(&["/root/.hermes/skills".to_string()]),
        "mkdir -p /root/.hermes/skills"
    );
    assert_eq!(
        unique_parent_dirs(&[
            ("h1".to_string(), format!("{REMOTE}/skills/a.md")),
            ("h2".to_string(), format!("{REMOTE}/skills/b.md")),
        ]),
        vec![format!("{REMOTE}/skills")]
    );
}
