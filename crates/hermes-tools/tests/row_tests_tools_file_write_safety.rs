//! Parity oracles for inventory key `tests.tools.test_file_write_safety`.
//!
//! Upstream: .upstream-pin/a6d60ed/tests/tools/test_file_write_safety.py —
//! `test_system_path_still_blocked`, `test_normal_file_not_blocked`, the
//! approval-gated `~/.ssh/config` arm, NT-namespace rejection, and safe-root
//! gating. The config.yaml hard-block lives in a different upstream layer and
//! is deliberately not a write denial in this port (#45947); it is not
//! asserted here.

use hermes_tools::file_safety::{
    classify_write_denial, get_write_denied_error, is_nt_namespace_path,
    is_write_approval_required, is_write_denied,
};

#[test]
fn system_and_credential_paths_are_hard_denied() {
    // Upstream: test_system_path_still_blocked.
    for path in ["/etc/passwd", "/etc/sudoers", "/etc/shadow"] {
        assert_eq!(classify_write_denial(path), Some("credential"), "{path}");
        assert!(is_write_denied(path));
        let error = get_write_denied_error(path, "write").expect("denial message");
        assert!(
            error.contains("protected system/credential file"),
            "{error}"
        );
    }
}

#[test]
fn ssh_config_is_approval_gated_not_hard_denied() {
    // Upstream: approval-gate arm of the write-safety suite.
    let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".to_string());
    let config = format!("{home}/.ssh/config");
    assert_eq!(classify_write_denial(&config), None);
    assert!(is_write_approval_required(&config));
    let key = format!("{home}/.ssh/id_rsa");
    assert_eq!(classify_write_denial(&key), Some("credential"));
    assert!(!is_write_approval_required(&key));
}

#[test]
fn ordinary_paths_are_writable() {
    // Upstream: test_normal_file_not_blocked.
    for path in [
        "/tmp/scratch/notes.txt",
        "/tmp/project/auth.json",
        "/tmp/project/vault/vault.key",
    ] {
        assert_eq!(classify_write_denial(path), None, "{path}");
        assert!(!is_write_denied(path));
    }
}

#[test]
fn nt_namespace_paths_are_rejected_before_resolution() {
    for path in [
        "\\??\\UNC\\attacker.example\\share\\x",
        "\\\\.\\PhysicalDrive0",
        "/??/UNC/attacker.example/share/x",
    ] {
        assert!(is_nt_namespace_path(path), "{path}");
        assert_eq!(classify_write_denial(path), Some("nt_namespace"));
        let error = get_write_denied_error(path, "write").expect("denial message");
        assert!(
            error.contains("Windows NT/device namespace prefix"),
            "{error}"
        );
    }
}
