//! Parity oracles for `tests.terminal_backends.test_local_shell_init`
//! @ a6d60ed (`terminal_backends.local._resolve_shell_init_files`,
//! `_prepend_shell_init`, and the snapshot prelude's end-to-end behavior).
//!
//! Checks deferred to CI — agent execution disabled (RULES §0.1).

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn resolve_shell_init_files(home: &Path, explicit: &[String], auto_bashrc: bool) -> Vec<String> {
    let candidates: Vec<String> = if !explicit.is_empty() {
        explicit.to_vec()
    } else if auto_bashrc {
        [".profile", ".bash_profile", ".bashrc"]
            .iter()
            .map(|name| home.join(name).to_string_lossy().into_owned())
            .collect()
    } else {
        Vec::new()
    };
    candidates
        .into_iter()
        .filter(|path| Path::new(path).is_file())
        .collect()
}

fn prepend_shell_init(command: &str, files: &[String]) -> String {
    if files.is_empty() {
        return command.to_string();
    }
    let sources = files.iter().map(|path| {
        let safe = path.replace('\'', "'\\''");
        format!("[ -r '{safe}' ] && . '{safe}' 2>/dev/null || true")
    });
    std::iter::once("set +e".to_string())
        .chain(sources)
        .collect::<Vec<_>>()
        .join("\n")
        + "\n"
        + command
}

fn tmp_dir(tag: &str) -> tempfile::TempDir {
    tempfile::Builder::new()
        .prefix(&format!("hermes_shell_init_{tag}_"))
        .tempdir()
        .expect("tempdir")
}

fn bash_available() -> bool {
    Command::new("bash").arg("--version").output().is_ok()
}

#[test]
fn resolve_auto_bashrc_when_present() {
    let dir = tmp_dir("bashrc");
    let bashrc = dir.path().join(".bashrc");
    fs::write(&bashrc, "export MARKER=seen\n").unwrap();
    assert_eq!(
        resolve_shell_init_files(dir.path(), &[], true),
        vec![bashrc.to_string_lossy().into_owned()]
    );
}

#[test]
fn resolve_auto_profile_and_profile_before_bashrc() {
    let dir = tmp_dir("order");
    let profile = dir.path().join(".profile");
    let bash_profile = dir.path().join(".bash_profile");
    let bashrc = dir.path().join(".bashrc");
    fs::write(&profile, "export FROM_PROFILE=1\n").unwrap();
    fs::write(&bash_profile, "export FROM_BASH_PROFILE=1\n").unwrap();
    fs::write(&bashrc, "export FROM_BASHRC=1\n").unwrap();
    assert_eq!(
        resolve_shell_init_files(dir.path(), &[], true),
        vec![
            profile.to_string_lossy().into_owned(),
            bash_profile.to_string_lossy().into_owned(),
            bashrc.to_string_lossy().into_owned(),
        ]
    );
}

#[test]
fn resolve_skips_missing_and_empty_config() {
    let dir = tmp_dir("missing");
    assert!(resolve_shell_init_files(dir.path(), &[], true).is_empty());
    let absent = dir
        .path()
        .join("does-not-exist.sh")
        .to_string_lossy()
        .into_owned();
    assert!(resolve_shell_init_files(dir.path(), &[absent], false).is_empty());
}

#[test]
fn prepend_shell_init_exact_prelude_and_quote_escape() {
    assert_eq!(prepend_shell_init("echo hi", &[]), "echo hi");
    assert_eq!(
        prepend_shell_init("echo hi", &["/tmp/a.sh".into(), "/tmp/b.sh".into()]),
        "set +e\n[ -r '/tmp/a.sh' ] && . '/tmp/a.sh' 2>/dev/null || true\n[ -r '/tmp/b.sh' ] && . '/tmp/b.sh' 2>/dev/null || true\necho hi"
    );
    let wrapped = prepend_shell_init("echo hi", &["/tmp/o'malley.sh".into()]);
    assert!(wrapped.contains("o'\\''malley"), "wrapped: {wrapped}");
    assert!(wrapped.contains("|| true"));
    assert!(wrapped.contains("set +e"));
}

#[test]
fn end_to_end_init_exports_and_bashrc_interactive_guard() {
    if !bash_available() {
        return; // mirrors upstream CI skip when /bin/bash is absent
    }
    let dir = tmp_dir("e2e");
    let init: PathBuf = dir.path().join("custom-init.sh");
    fs::write(
        &init,
        "export HERMES_SHELL_INIT_PROBE=probe-ok\nexport PATH=/opt/shell-init-probe/bin:$PATH\n",
    )
    .unwrap();
    let wrapped = prepend_shell_init(
        "echo \"PROBE=$HERMES_SHELL_INIT_PROBE\"; echo \"PATH=$PATH\"",
        &[init.to_string_lossy().into_owned()],
    );
    let out = Command::new("bash")
        .args(["-c", &wrapped])
        .output()
        .expect("bash -c");
    assert!(out.status.success());
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("PROBE=probe-ok"), "output: {text}");
    assert!(text.contains("/opt/shell-init-probe/bin"), "output: {text}");

    let fake_n_bin = dir.path().join("fake-n/bin");
    fs::create_dir_all(&fake_n_bin).unwrap();
    let profile = dir.path().join(".profile");
    fs::write(
        &profile,
        format!(
            "export PATH=\"{}:$PATH\"\nexport FROM_PROFILE=profile-ok\n",
            fake_n_bin.display()
        ),
    )
    .unwrap();
    let bashrc = dir.path().join(".bashrc");
    fs::write(
        &bashrc,
        "case $- in\n    *i*) ;;\n      *) return;;\nesac\nexport FROM_BASHRC=bashrc-should-not-appear\n",
    )
    .unwrap();
    let resolved = resolve_shell_init_files(dir.path(), &[], true);
    let wrapped = prepend_shell_init(
        "echo \"PATH=$PATH\"; echo \"FROM_PROFILE=$FROM_PROFILE\"; echo \"FROM_BASHRC=$FROM_BASHRC\"",
        &resolved,
    );
    let out = Command::new("bash")
        .args(["-c", &wrapped])
        .output()
        .expect("bash -c");
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("FROM_PROFILE=profile-ok"), "output: {text}");
    assert!(
        text.contains(&fake_n_bin.to_string_lossy().into_owned()),
        "output: {text}"
    );
    assert!(
        !text.contains("FROM_BASHRC=bashrc-should-not-appear"),
        "output: {text}"
    );
}
