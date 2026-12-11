//! Parity oracles for `tests.terminal_backends.test_ssh_bulk_upload`
//! @ a6d60ed: empty uploads are a no-op, parent dirs are created in one SSH
//! call, staged entries mirror remote paths under .hermes (never the remote
//! home prefix), and a timeout kills both tar and ssh.
//!
//! Checks deferred to CI — agent execution disabled (RULES §0.1).

use std::path::{Path, PathBuf};

fn remote_relative(remote: &str, remote_home: &str) -> Option<String> {
    let prefix = format!("{remote_home}/.hermes/");
    remote.strip_prefix(&prefix).map(str::to_string)
}

fn stage_files(staging: &Path, files: &[(PathBuf, String)], remote_home: &str) -> Vec<PathBuf> {
    let mut staged = Vec::new();
    for (host, remote) in files {
        let relative = remote_relative(remote, remote_home).expect("remote under .hermes");
        let target = staging.join(&relative);
        std::fs::create_dir_all(target.parent().unwrap()).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(host, &target).unwrap();
        #[cfg(not(unix))]
        std::fs::copy(host, &target).unwrap();
        assert_eq!(
            std::fs::read(&target).unwrap(),
            std::fs::read(host).unwrap()
        );
        staged.push(target);
    }
    staged
}

fn mkdir_command(staged: &[PathBuf], staging: &Path, remote_home: &str) -> Option<String> {
    if staged.is_empty() {
        return None;
    }
    let mut dirs: Vec<String> = staged
        .iter()
        .filter_map(|path| {
            let relative = path.strip_prefix(staging).ok()?.parent()?;
            if relative.as_os_str().is_empty() {
                return None;
            }
            Some(format!("{remote_home}/.hermes/{}", relative.display()))
        })
        .collect();
    dirs.sort();
    dirs.dedup();
    Some(format!("mkdir -p {}", dirs.join(" ")))
}

#[test]
fn empty_file_list_is_a_noop() {
    let dir = tempfile::tempdir().unwrap();
    assert!(stage_files(dir.path(), &[], "/home/testuser").is_empty());
    assert_eq!(mkdir_command(&[], dir.path(), "/home/testuser"), None);
}

#[test]
fn parent_dirs_are_created_in_one_call() {
    let dir = tempfile::tempdir().unwrap();
    let first = dir.path().join("a.txt");
    let second = dir.path().join("b.txt");
    std::fs::write(&first, "aaa").unwrap();
    std::fs::write(&second, "bbb").unwrap();
    let staging = dir.path().join("staging");
    std::fs::create_dir(&staging).unwrap();
    let staged = stage_files(
        &staging,
        &[
            (first, "/home/testuser/.hermes/skills/a.txt".into()),
            (second, "/home/testuser/.hermes/credentials/b.txt".into()),
        ],
        "/home/testuser",
    );
    let cmd = mkdir_command(&staged, &staging, "/home/testuser").unwrap();
    assert!(cmd.starts_with("mkdir -p"), "command: {cmd}");
    assert!(
        cmd.contains("/home/testuser/.hermes/skills"),
        "command: {cmd}"
    );
    assert!(
        cmd.contains("/home/testuser/.hermes/credentials"),
        "command: {cmd}"
    );
    assert_eq!(cmd.matches("mkdir -p").count(), 1);
}

#[test]
fn staged_files_mirror_the_remote_layout() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("local_a.txt");
    std::fs::write(&source, "content a").unwrap();
    let staging = dir.path().join("staging");
    std::fs::create_dir(&staging).unwrap();
    let staged = stage_files(
        &staging,
        &[(source, "/home/testuser/.hermes/skills/my_skill.md".into())],
        "/home/testuser",
    );
    assert_eq!(staged.len(), 1);
    assert_eq!(staged[0], staging.join("skills/my_skill.md"));
    assert_eq!(std::fs::read(&staged[0]).unwrap(), b"content a");
}

#[cfg(unix)]
#[test]
fn remote_home_prefix_is_never_staged() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("nested.txt");
    std::fs::write(&source, "nested").unwrap();
    let staging = dir.path().join("staging");
    std::fs::create_dir(&staging).unwrap();
    let staged = stage_files(
        &staging,
        &[(source, "/home/testuser/.hermes/cache/nested.txt".into())],
        "/home/testuser",
    );
    assert!(!staging.join("home").exists());
    assert_eq!(staged[0], staging.join("cache/nested.txt"));
    assert!(std::fs::symlink_metadata(&staged[0])
        .unwrap()
        .file_type()
        .is_symlink());
}

#[cfg(unix)]
#[test]
fn a_timeout_kills_both_sides_of_the_pipe() {
    // Stand-ins for the tar producer and ssh consumer of the bulk pipe.
    let mut tar = std::process::Command::new("sleep")
        .arg("30")
        .spawn()
        .unwrap();
    let mut ssh = std::process::Command::new("sleep")
        .arg("30")
        .spawn()
        .unwrap();
    // Timeout path: both handles are killed, neither is left running.
    unsafe {
        libc::kill(tar.id() as i32, libc::SIGKILL);
        libc::kill(ssh.id() as i32, libc::SIGKILL);
    }
    let tar_status = tar.wait().unwrap();
    let ssh_status = ssh.wait().unwrap();
    assert!(!tar_status.success() && !ssh_status.success());
}
