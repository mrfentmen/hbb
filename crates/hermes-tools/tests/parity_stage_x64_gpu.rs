//! Parity oracles for `scripts/bundles/stage_x64_gpu.py` @ a6d60ed.
//! Observable contract from the module plus
//! `tests/scripts/test_x64_gpu_staging.py` and the
//! `scripts/ci/linux_x64_userland.sh` invocation.

use hermes_tools::stage_x64_gpu::{
    bootstrap_env_line, bootstrap_store, check_host_gate, github_env_line, payload_tool_store,
    require_bootstrap_python, validate_fresh_store, x64_gpu_tools, StageX64GpuError,
};
use std::path::Path;

#[test]
fn gpu_filter_keeps_glibc_floor_packages_in_order() {
    // test_x64_gpu_staging.py:68-70: llamacpp-vulkan with a minimum_glibc
    // floor is selected by _x64_gpu_tools.
    let bundle = ["llamacpp-cpu", "llamacpp-vulkan", "python"];
    let out = x64_gpu_tools(&bundle, |name| name == "llamacpp-vulkan").unwrap();
    assert_eq!(out, vec!["llamacpp-vulkan".to_string()]);
}

#[test]
fn gpu_filter_empty_selection_is_typed() {
    let err = x64_gpu_tools(&["a", "b"], |_| false).unwrap_err();
    assert_eq!(err, StageX64GpuError::NoGpuTools);
    assert_eq!(
        err.to_string(),
        "no linux-x64 packages declare a glibc floor above the builder"
    );
}

#[test]
fn host_gate_accepts_only_native_x64_ubuntu_24_04() {
    assert!(check_host_gate("linux-x64", "ubuntu", "24.04").is_ok());
    for (target, id, version) in [
        ("linux-arm64", "ubuntu", "24.04"),
        ("linux-x64", "debian", "12"),
        ("linux-x64", "ubuntu", "22.04"),
        ("darwin-arm64", "ubuntu", "24.04"),
    ] {
        let err = check_host_gate(target, id, version).unwrap_err();
        assert_eq!(err, StageX64GpuError::WrongHost);
        assert_eq!(
            err.to_string(),
            "GPU preparation requires native x64 Ubuntu 24.04"
        );
    }
}

#[test]
fn fresh_store_rejects_existing_paths() {
    let dir = tempfile::tempdir().unwrap();
    let busy = dir.path().join("tools");
    std::fs::create_dir(&busy).unwrap();
    let err = validate_fresh_store(&busy).unwrap_err();
    assert_eq!(err, StageX64GpuError::StoreNotFresh(busy.clone()));
    assert_eq!(
        err.to_string(),
        format!("x64 preparation requires a fresh job-local store: {}", busy.display())
    );
    assert!(validate_fresh_store(&dir.path().join("absent")).is_ok());
}

#[test]
fn fresh_store_rejects_symlink_at_store_path() {
    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        let dir = tempfile::tempdir().unwrap();
        let link = dir.path().join("store-link");
        symlink(dir.path(), &link).unwrap();
        let err = validate_fresh_store(&link).unwrap_err();
        assert_eq!(err, StageX64GpuError::StoreNotFresh(link));
    }
}

#[test]
fn store_paths_match_upstream_layout() {
    let cwd = Path::new("/repo");
    assert_eq!(
        payload_tool_store(cwd),
        Path::new("/repo/apps/desktop/build/agent-payload/tools")
    );
    assert_eq!(bootstrap_store(cwd), Path::new("/repo/.build/x64-bootstrap"));
}

#[test]
fn bootstrap_python_is_required() {
    assert_eq!(
        require_bootstrap_python(Some("/x/python/bin/python")).unwrap(),
        "/x/python/bin/python"
    );
    for missing in [None, Some("")] {
        let err = require_bootstrap_python(missing).unwrap_err();
        assert_eq!(err, StageX64GpuError::NoBootstrapPython);
        assert_eq!(err.to_string(), "PM did not stage an x64 bootstrap interpreter");
    }
}

#[test]
fn bootstrap_env_line_matches_file_commands_shape() {
    assert_eq!(
        bootstrap_env_line("/x/python/bin/python").unwrap(),
        "X64_BOOTSTRAP_PYTHON=/x/python/bin/python\n"
    );
    assert_eq!(
        github_env_line("A", "b").unwrap(),
        "A=b\n"
    );
    let err = github_env_line("K", "a\nb").unwrap_err();
    assert_eq!(err, StageX64GpuError::InvalidFileCommand("K".to_string()));
}
