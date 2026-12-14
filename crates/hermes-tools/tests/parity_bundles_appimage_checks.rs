//! Parity oracles for `scripts/bundles/appimage_checks.py` @ a6d60ed.
//!
//! Upstream: `tests/scripts/test_linux_appimage_acceptance.py` (11 tests).
//! The strace/network/namespace lanes ride as data: `floor` and proc-net
//! fixtures exercise the same branches without requiring root, GPUs, or a
//! real AppImage. Live `strace`, `unshare`, and desktop launches are out of
//! scope for the port.
//!
//! No executable check is run by the agent: `cargo test` is deferred to CI.

use hermes_tools::bundles_appimage_checks::{
    check_execs, check_image, classify_non_loopback, contained, cpu_completion, ifreq,
    proc_net_ifaces, shipped_binary, trace_command, wait_window, AppImageError, PackageFact,
    CPU_SMOKE_MODEL_SHA256, ENGINE_CHECK,
};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

fn write_header(path: &Path) {
    let mut header = vec![0u8; 64];
    header[0..6].copy_from_slice(b"\x7fELF\x02\x01");
    header[8..11].copy_from_slice(b"AI\x02");
    header[18..20].copy_from_slice(b"\x3e\x00");
    std::fs::write(path, &header).unwrap();
}

fn sha_of(path: &Path) -> String {
    use sha2::{Digest, Sha256};
    let bytes = std::fs::read(path).unwrap();
    let mut hasher = Sha256::new();
    hasher.update(&bytes);
    hasher.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

#[test]
fn digest_and_format_bind_both_lanes_to_packaged_x64() {
    let dir = tempfile::tempdir().unwrap();
    let image = dir.path().join("Hermes.AppImage");
    write_header(&image);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = std::fs::metadata(&image).unwrap().permissions();
        perms.set_mode(0o700);
        std::fs::set_permissions(&image, perms).unwrap();
    }
    let digest = sha_of(&image);
    check_image(&image, &digest).unwrap();
    let err = check_image(&image, &"a".repeat(64)).unwrap_err();
    assert!(err.to_string().contains("SHA-256"), "{err:?}");
    let mut bad = std::fs::read(&image).unwrap();
    bad[8..11].copy_from_slice(&[0, 0, 0]);
    std::fs::write(&image, &bad).unwrap();
    let err = check_image(&image, &sha_of(&image)).unwrap_err();
    assert!(err.to_string().contains("AppImage"), "{err:?}");
}

#[test]
fn trace_command_shape_matches_strace_prefix() {
    let dir = tempfile::tempdir().unwrap();
    let cmd = trace_command(dir.path(), "engines");
    assert_eq!(cmd[0], "/usr/bin/strace");
    assert!(cmd.contains(&"-ff".to_owned()), "{cmd:?}");
    assert!(cmd.contains(&"-yy".to_owned()), "{cmd:?}");
    assert!(cmd.iter().any(|a| a.ends_with("engines")), "{cmd:?}");
    let joined = cmd.join(" ");
    assert!(joined.contains("trace=execve,execveat"), "{joined:?}");
}

fn engine(backend: &str) -> PathBuf {
    PathBuf::from(format!("/work/payload/tools/llamacpp-{backend}-123-linux-x64/llama-server"))
}

fn exec_line(binary: &Path, rc: i32) -> String {
    format!("execve(\"{}\", [\"{}\", \"--version\"], 0x10 /* 2 vars */) = {rc}\n",
        binary.display(), binary.display())
}

#[test]
fn both_distinct_native_execs_are_required() {
    let dir = tempfile::tempdir().unwrap();
    let trace = dir.path().join("probe.41");
    let required: BTreeSet<PathBuf> = BTreeSet::from([engine("cuda"), engine("hip")]);
    std::fs::write(&trace, exec_line(&engine("cuda"), 0) + &exec_line(&engine("hip"), -1)).unwrap();
    let err = check_execs(dir.path(), "probe", &required, false).unwrap_err();
    assert!(err.to_string().contains("hip"), "{err:?}");
    std::fs::write(&trace, exec_line(&engine("cuda"), 0) + &exec_line(&engine("hip"), 0)).unwrap();
    check_execs(dir.path(), "probe", &required, false).unwrap();
    let bad = exec_line(&engine("cuda"), 0)
        + &exec_line(&engine("hip"), 0).replace("--version", "--help");
    std::fs::write(&trace, bad).unwrap();
    let err = check_execs(dir.path(), "probe", &required, false).unwrap_err();
    assert!(err.to_string().contains("hip"), "{err:?}");
}

#[test]
fn floor_refuses_attempt_even_if_app_swallows_error() {
    let dir = tempfile::tempdir().unwrap();
    let cpu = engine("cpu");
    let required: BTreeSet<PathBuf> = BTreeSet::from([cpu.clone()]);
    let trace = dir.path().join("probe.77");
    std::fs::write(
        &trace,
        exec_line(&cpu, 0) + "execve(\"/bin/echo\", [\"echo\", \"llamacpp-hip-123-linux-x64\"], 0x0) = 0\n",
    )
    .unwrap();
    check_execs(dir.path(), "probe", &required, true).unwrap();
    for attempt in [
        exec_line(&engine("cuda"), -1),
        exec_line(&PathBuf::from("./llama-server"), -1),
        "execveat(3</work/payload/tools/llamacpp-hip-123-linux-x64/llama-server>, \"\", [\"server\"], 0x0, AT_EMPTY_PATH) = -1 EACCES\n".to_owned(),
    ] {
        std::fs::write(dir.path().join("probe.78"), &attempt).unwrap();
        let err = check_execs(dir.path(), "probe", &required, true).unwrap_err();
        assert!(err.to_string().contains("execution"), "{err:?} for {attempt:?}");
    }
}

#[test]
fn desktop_that_dropped_the_chromium_sandbox_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let app = "/tmp/appimage_extracted_1/Hermes Agent";
    std::fs::write(
        dir.path().join("desktop.9"),
        format!(
            "execve(\"{app}\", [\"{app}\", \"--disable-setuid-sandbox\"], 0x10 /* 2 vars */) = 0\n\
             execve(\"{app}\", [\"{app}\", \"--no-sandbox\"], 0x10 /* 2 vars */) = -1 ENOENT (No such file or directory)\n"
        ),
    )
    .unwrap();
    check_execs(dir.path(), "desktop", &BTreeSet::new(), true).unwrap();
    std::fs::write(
        dir.path().join("desktop.10"),
        format!("execve(\"{app}\", [\"{app}\", \"--type=zygote\", \"--no-sandbox\"], 0x10 /* 2 vars */) = 0\n"),
    )
    .unwrap();
    let err = check_execs(dir.path(), "desktop", &BTreeSet::new(), true).unwrap_err();
    assert!(err.to_string().contains("without its sandbox"), "{err:?}");
}

#[test]
fn no_trace_is_not_proof_no_engine_ran() {
    let dir = tempfile::tempdir().unwrap();
    let err = check_execs(dir.path(), "desktop", &BTreeSet::new(), true).unwrap_err();
    assert!(err.to_string().contains("trace"), "{err:?}");
}

#[test]
fn unreadable_trace_and_unresolved_execveat_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("probe.1"), "execve(\"x\", broken\n").unwrap();
    let err = check_execs(dir.path(), "probe", &BTreeSet::new(), false).unwrap_err();
    assert!(err.to_string().contains("unreadable"), "{err:?}");
    std::fs::write(
        dir.path().join("probe.2"),
        "execveat(3<no-bracket, \"rel\", [\"a\"], 0x0) = 0\n",
    )
    .unwrap();
    // The second trace file decides: unreadable beats unresolved only when
    // the first file is removed.
    std::fs::remove_file(dir.path().join("probe.1")).unwrap();
    let err = check_execs(dir.path(), "probe", &BTreeSet::new(), false).unwrap_err();
    assert!(
        err.to_string().contains("unreadable") || err.to_string().contains("unresolved"),
        "{err:?}"
    );
}

fn facts_for(name: &str, entry: &str) -> BTreeMap<String, PackageFact> {
    BTreeMap::from([(
        name.to_owned(),
        PackageFact {
            target: "linux-x64".to_owned(),
            entry: entry.to_owned(),
            version: "123".to_owned(),
        },
    )])
}

#[test]
fn shipped_engine_cannot_be_missing_or_link_to_another_engine() {
    let dir = tempfile::tempdir().unwrap();
    let name = "llamacpp-cuda";
    let entry = format!("{name}-123-linux-x64");
    let facts = facts_for(name, &entry);
    let missing = shipped_binary(dir.path(), &facts, name, "llama-server");
    assert!(missing.is_err(), "missing entry must fail");
    match missing.unwrap_err() {
        AppImageError::Io(_) => {}
        e => panic!("expected Io for missing entry, got {e:?}"),
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        // Symlinked file escapes the payload.
        std::fs::create_dir(dir.path().join(&entry)).unwrap();
        symlink("/bin/true", dir.path().join(&entry).join("llama-server")).unwrap();
        // /bin/true may not exist on all hosts; fall back to current exe.
        if !Path::new("/bin/true").exists() {
            std::fs::remove_file(dir.path().join(&entry).join("llama-server")).unwrap();
            symlink(
                std::env::current_exe().unwrap(),
                dir.path().join(&entry).join("llama-server"),
            )
            .unwrap();
        }
        let err = shipped_binary(dir.path(), &facts, name, "llama-server").unwrap_err();
        assert!(err.to_string().contains("escapes"), "{err:?}");
        std::fs::remove_file(dir.path().join(&entry).join("llama-server")).unwrap();
        std::fs::remove_dir(dir.path().join(&entry)).unwrap();
        // Symlinked entry directory redirects to another engine.
        let other = dir.path().join("llamacpp-cpu-123-linux-x64");
        std::fs::create_dir(&other).unwrap();
        std::fs::write(other.join("llama-server"), b"fake").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mut perms = std::fs::metadata(other.join("llama-server")).unwrap().permissions();
            perms.set_mode(0o755);
            std::fs::set_permissions(other.join("llama-server"), perms).unwrap();
        }
        symlink(&other, dir.path().join(&entry)).unwrap();
        let err = shipped_binary(dir.path(), &facts, name, "llama-server").unwrap_err();
        assert!(err.to_string().contains("redirected"), "{err:?}");
    }
}

#[test]
fn shipped_binary_rejects_invalid_fact_and_missing_executable() {
    let dir = tempfile::tempdir().unwrap();
    let mut facts = facts_for("llamacpp-cpu", "llamacpp-cpu-123-linux-x64");
    facts.get_mut("llamacpp-cpu").unwrap().target = "linux-arm64".to_owned();
    let err = shipped_binary(dir.path(), &facts, "llamacpp-cpu", "llama-server").unwrap_err();
    assert!(err.to_string().contains("invalid packaged"), "{err:?}");
    let mut facts = facts_for("llamacpp-cpu", "wrong-entry");
    let err = shipped_binary(dir.path(), &facts, "llamacpp-cpu", "llama-server").unwrap_err();
    assert!(err.to_string().contains("invalid packaged"), "{err:?}");
    // Valid fact but no executable on disk.
    let entry = "llamacpp-cpu-123-linux-x64";
    std::fs::create_dir(dir.path().join(entry)).unwrap();
    let facts = facts_for("llamacpp-cpu", entry);
    let err = shipped_binary(dir.path(), &facts, "llamacpp-cpu", "llama-server").unwrap_err();
    assert!(err.to_string().contains("missing executable"), "{err:?}");
}

#[test]
fn shipped_binary_accepts_pinned_executable() {
    let dir = tempfile::tempdir().unwrap();
    let entry = "llamacpp-cpu-123-linux-x64";
    std::fs::create_dir(dir.path().join(entry)).unwrap();
    let binary = dir.path().join(entry).join("llama-server");
    std::fs::write(&binary, b"fake-server").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = std::fs::metadata(&binary).unwrap().permissions();
        perms.set_mode(0o755);
        std::fs::set_permissions(&binary, perms).unwrap();
    }
    let facts = facts_for("llamacpp-cpu", entry);
    let out = shipped_binary(dir.path(), &facts, "llamacpp-cpu", "llama-server").unwrap();
    assert_eq!(out, binary);
}

#[test]
fn contained_refuses_absolute_escape_and_root() {
    let dir = tempfile::tempdir().unwrap();
    let err = contained(dir.path(), "/etc/passwd").unwrap_err();
    assert!(err.to_string().contains("escapes"), "{err:?}");
    std::fs::create_dir(dir.path().join("sub")).unwrap();
    std::fs::write(dir.path().join("sub").join("file"), b"x").unwrap();
    let ok = contained(dir.path(), "sub/file").unwrap();
    assert_eq!(ok, dir.path().join("sub/file"));
    let err = contained(dir.path(), "sub/../sub/../..").unwrap_err();
    assert!(err.to_string().contains("escapes"), "{err:?}");
}

#[test]
fn proc_net_parsing_matches_upstream_columns() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("route"),
        "Iface\tDestination\tGateway\tFlags\tRefCnt\tUse\tMetric\tMask\tMTU\tWindow\tIRTT\neth0\t00000000\t0100000A\t0003\t0\t0\t0\t00000000\t0\t0\t0\n",
    )
    .unwrap();
    let routes = proc_net_ifaces(&dir.path().join("route"), 0, true).unwrap();
    assert!(routes.contains("eth0"), "{routes:?}");
    assert!(!routes.contains("Iface"), "{routes:?}");
    std::fs::write(
        dir.path().join("if_inet6"),
        "00000000000000000000000000000001 01 80 10 80       lo\nfd000000000000000000000000000001 02 40 00 c0 eth0\n",
    )
    .unwrap();
    let v6 = proc_net_ifaces(&dir.path().join("if_inet6"), 5, false).unwrap();
    assert!(v6.contains("lo"), "{v6:?}");
    assert!(v6.contains("eth0"), "{v6:?}");
}

#[test]
fn ifreq_validates_names_and_packs_40_bytes() {
    let packed = ifreq("lo").unwrap();
    assert_eq!(packed.len(), 40);
    assert_eq!(&packed[..2], b"lo");
    assert!(packed[2..].iter().all(|&b| b == 0));
    for bad in ["", "1234567890123456", "eth\xff0"] {
        let err = ifreq(bad).unwrap_err();
        assert!(err.to_string().contains("invalid interface name"), "{err:?}");
    }
}

#[test]
fn sandbox_branches_match_upstream_order() {
    // Active beats everything.
    let problem = classify_non_loopback(&["eth0".to_owned()], &[], &[], true, &[], &[]);
    assert!(problem.unwrap().contains("are up"), "active");
    // Addressed IPv4 beats routes.
    let problem = classify_non_loopback(
        &[],
        &["eth0".to_owned()],
        &["eth0".to_owned()],
        true,
        &[],
        &[],
    );
    assert!(problem.unwrap().contains("IPv4 addresses"), "v4 addr");
    // Routed IPv4 beats IPv6.
    let problem = classify_non_loopback(
        &[],
        &[],
        &["eth0".to_owned()],
        true,
        &["eth0".to_owned()],
        &["eth0".to_owned()],
    );
    assert!(problem.unwrap().contains("IPv4 routes"), "v4 routes");
    // IPv6 addressed beats IPv6 routed.
    let problem = classify_non_loopback(
        &[],
        &[],
        &[],
        true,
        &["eth0".to_owned()],
        &["eth0".to_owned()],
    );
    assert!(problem.unwrap().contains("IPv6 addresses"), "v6 addr");
    let problem = classify_non_loopback(&[], &[], &[], true, &[], &["eth0".to_owned()]);
    assert!(problem.unwrap().contains("IPv6 routes"), "v6 routes");
    // Down, unaddressed tunnels are allowed.
    assert_eq!(classify_non_loopback(&[], &[], &[], true, &[], &[]), None);
    // IPv6 disabled ignores v6 rows.
    assert_eq!(
        classify_non_loopback(&[], &[], &[], false, &["eth0".to_owned()], &["eth0".to_owned()]),
        None
    );
}

#[test]
fn proc_net_missing_file_is_io_for_sandbox_wrapper() {
    let dir = tempfile::tempdir().unwrap();
    let err = proc_net_ifaces(&dir.path().join("route"), 0, true).unwrap_err();
    match err {
        AppImageError::Io(_) => {}
        e => panic!("expected Io, got {e:?}"),
    }
}

#[test]
fn cpu_completion_rejects_wrong_smoke_digest() {
    let dir = tempfile::tempdir().unwrap();
    let model = dir.path().join("model.gguf");
    std::fs::write(&model, b"not the smoke model").unwrap();
    let server = dir.path().join("llama-server");
    std::fs::write(&server, b"fake").unwrap();
    let err = cpu_completion(&server, &model).unwrap_err();
    assert!(err.to_string().contains("wrong CPU smoke model digest"), "{err:?}");
}

#[test]
fn engine_check_script_pins_linux_x64_runtime() {
    assert!(ENGINE_CHECK.contains("linux-x64"), "{ENGINE_CHECK:?}");
    assert!(ENGINE_CHECK.contains("installed_engine"), "{ENGINE_CHECK:?}");
    assert!(ENGINE_CHECK.contains("PM did not resolve"), "{ENGINE_CHECK:?}");
    assert!(!CPU_SMOKE_MODEL_SHA256.is_empty());
}

#[cfg(unix)]
#[test]
fn main_window_receipt_is_required() {
    use std::os::fd::FromRawFd;
    for (byte, ok) in [("r", true), ("x", false), ("", false)] {
        let mut fds = [0 as libc::c_int; 2];
        assert_eq!(unsafe { libc::pipe(fds.as_mut_ptr()) }, 0);
        unsafe {
            libc::fcntl(fds[0], libc::F_SETFD, 0);
            libc::fcntl(fds[1], libc::F_SETFD, 0);
        }
        if !byte.is_empty() {
            let n = unsafe { libc::write(fds[1], byte.as_ptr() as *const libc::c_void, 1) };
            assert_eq!(n, 1);
        }
        unsafe {
            libc::close(fds[1]);
        }
        let mut ready: std::fs::File = unsafe { FromRawFd::from_raw_fd(fds[0]) };
        let result = wait_window(&mut ready, 2.0);
        if ok {
            result.unwrap();
        } else {
            let err = result.unwrap_err();
            assert!(err.to_string().contains("window"), "{err:?}");
        }
    }
}
