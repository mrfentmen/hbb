//! Parity tests for `scripts/gen-bootstrap-pins.py` @ a6d60ed.
//! Upstream coverage: the generator itself (no committed oracle test dives
//! into fragment bytes; `tests/scripts/test_bootstrap_pins_fragment.py`
//! only runs `--check`). These tests pin the fragment bytes, the
//! validation errors, and the splice semantics the drift gate depends on.

use std::path::PathBuf;

use hermes_tools::gen_bootstrap_pins::{
    BEGIN_MARK, END_MARK, POSIX_TARGETS, WINDOWS_TARGETS, git_pin, mirror_url, object_key,
    parse_lock, ps1_fragment, sh_fragment, splice_file, splice_text, uv_pin, validate_artifact,
};
use serde_json::{Value, json};

fn artifact(url: &str, sha: &str) -> Value {
    json!({"url": url, "sha256": sha})
}

fn uv_entry_posix() -> Value {
    json!({
        "version": "0.13.5",
        "artifacts": {
            "linux-x64": artifact(
                "https://github.com/astral-sh/uv/releases/download/0.13.5/uv-x86_64-unknown-linux-gnu.tar.gz",
                "f68d291c75783122dad58ab77def0e13f3233f358731db5d6d7e8715603b928f",
            ),
            "linux-arm64": artifact(
                "https://github.com/astral-sh/uv/releases/download/0.13.5/uv-aarch64-unknown-linux-gnu.tar.gz",
                "4bb69cf95ed13f23713bb7bc09f241896ea0c75b7c557e615a20604b82f9c403",
            ),
            "linux-x64-musl": artifact(
                "https://github.com/astral-sh/uv/releases/download/0.13.5/uv-x86_64-unknown-linux-musl.tar.gz",
                "57ef9d9ccb01fb1bd998df995b0dd221b52f7d7841fbea93f2d4463bf61fb7a9",
            ),
            "linux-arm64-musl": artifact(
                "https://github.com/astral-sh/uv/releases/download/0.13.5/uv-aarch64-unknown-linux-musl.tar.gz",
                "7906c79adb21c81abd559841ba76bb1d9af9d791acac7a041b2972e03ae16538",
            ),
            "darwin-x64": artifact(
                "https://github.com/astral-sh/uv/releases/download/0.13.5/uv-x86_64-apple-darwin.tar.gz",
                "b0f52b0e3945b4107d89024ea38e625683011fbfc05a0d98f9fa2d6dcee28c66",
            ),
            "darwin-arm64": artifact(
                "https://github.com/astral-sh/uv/releases/download/0.13.5/uv-aarch64-apple-darwin.tar.gz",
                "743f85035a1996ecb350659e01cd9faea9709829be09b1b4b03c73eaf3c9cd73",
            ),
            "win32-x64": artifact(
                "https://github.com/astral-sh/uv/releases/download/0.13.5/uv-x86_64-pc-windows-msvc.zip",
                "a38b8d1902b7cfbc76b423ba1bb456f623f42064cdc72628b6075b89afd1019a",
            ),
            "win32-arm64": artifact(
                "https://github.com/astral-sh/uv/releases/download/0.13.5/uv-aarch64-pc-windows-msvc.zip",
                "09f47edf90726084a70f9426f6e3ca4f46e9bf7cbf23b1716ec64d60b055fae3",
            ),
        },
    })
}

fn git_entry() -> Value {
    json!({
        "version": "2.56.1+1",
        "artifacts": {
            "win32-x64": artifact(
                "https://github.com/git-for-windows/git/releases/download/v2.56.1.windows.1/PortableGit-2.56.1-64-bit.7z.exe",
                "9dd04a608ceb5f6ab32a73709e0ecb159d211da71b697c45ff81f6dd0c6b49c7",
            ),
            "win32-arm64": artifact(
                "https://github.com/git-for-windows/git/releases/download/v2.56.1.windows.1/PortableGit-2.56.1-arm64.7z.exe",
                "0dca0d9f760924a7e6752235d7dd6eb1a9b508ee714b6ed15d89252e5a58c5c9",
            ),
        },
    })
}

fn lock_with(uv: Value, git: Value) -> Value {
    json!({"packages": {"uv": uv, "git": git}})
}

#[test]
fn markers_and_target_lists_match_upstream() {
    assert_eq!(
        BEGIN_MARK,
        "# --- BEGIN GENERATED: bootstrap pins (scripts/gen-bootstrap-pins.py) ---"
    );
    assert_eq!(END_MARK, "# --- END GENERATED: bootstrap pins ---");
    assert_eq!(
        POSIX_TARGETS,
        [
            "linux-x64",
            "linux-arm64",
            "linux-x64-musl",
            "linux-arm64-musl",
            "darwin-x64",
            "darwin-arm64",
        ]
    );
    assert_eq!(WINDOWS_TARGETS, ["win32-x64", "win32-arm64"]);
}

#[test]
fn mirror_url_derives_public_copy_from_sha() {
    assert_eq!(
        mirror_url("f68d291c75783122dad58ab77def0e13f3233f358731db5d6d7e8715603b928f")
            .unwrap(),
        "https://hermes-assets.nousresearch.com/upstream/sha256/f68d291c75783122dad58ab77def0e13f3233f358731db5d6d7e8715603b928f"
    );
    assert_eq!(
        object_key("09f47edf90726084a70f9426f6e3ca4f46e9bf7cbf23b1716ec64d60b055fae3")
            .unwrap(),
        "upstream/sha256/09f47edf90726084a70f9426f6e3ca4f46e9bf7cbf23b1716ec64d60b055fae3"
    );
}

#[test]
fn mirror_url_rejects_anything_but_full_lowercase_sha256() {
    for bad in [
        "",
        "f68d291c75783122dad58ab77def0e13f3233f358731db5d6d7e8715603b928",
        "F68D291C75783122DAD58AB77DEF0E13F3233F358731DB5D6D7E8715603B928F",
        "zzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz",
        "f68d291c75783122dad58ab77def0e13f3233f358731db5d6d7e8715603b928f0",
    ] {
        assert_eq!(
            mirror_url(bad),
            Err("A pinned input requires a full lowercase SHA256".to_string()),
            "sha {bad:?} must be rejected"
        );
    }
}

#[test]
fn validate_artifact_accepts_https_pin_with_full_sha() {
    let spec = artifact(
        "https://github.com/astral-sh/uv/releases/download/0.13.5/uv-x86_64-unknown-linux-gnu.tar.gz",
        "f68d291c75783122dad58ab77def0e13f3233f358731db5d6d7e8715603b928f",
    );
    assert_eq!(validate_artifact("uv", "linux-x64", &spec), Ok(()));
}

#[test]
fn validate_artifact_reports_declared_gap_with_reason() {
    let spec = json!({"missing": "no upstream build", "url": "https://example.com/x", "sha256": "a".repeat(64)});
    assert_eq!(
        validate_artifact("uv", "linux-x64", &spec),
        Err(
            "uv pin for linux-x64: the table declares a gap (no upstream build), so there is nothing to generate"
                .to_string()
        )
    );
}

#[test]
fn validate_artifact_requires_https_and_64_hex_sha() {
    let http = artifact(
        "http://example.com/uv.tar.gz",
        "f68d291c75783122dad58ab77def0e13f3233f358731db5d6d7e8715603b928f",
    );
    assert_eq!(
        validate_artifact("uv", "linux-x64", &http),
        Err("uv pin for linux-x64: url must be https".to_string())
    );
    let short = artifact("https://example.com/uv.tar.gz", "abc");
    assert_eq!(
        validate_artifact("uv", "linux-x64", &short),
        Err("uv pin for linux-x64: sha256 must be 64 hex chars".to_string())
    );
    let upper = artifact("https://example.com/uv.tar.gz", &"F".repeat(64));
    assert_eq!(
        validate_artifact("uv", "linux-x64", &upper),
        Err("uv pin for linux-x64: sha256 must be 64 hex chars".to_string())
    );
}

#[test]
fn uv_pin_validates_all_eight_targets() {
    let lock = lock_with(uv_entry_posix(), git_entry());
    assert_eq!(uv_pin(&lock), Ok(uv_entry_posix()));

    let mut missing = uv_entry_posix();
    assert!(
        missing
            .get_mut("artifacts")
            .unwrap()
            .as_object_mut()
            .unwrap()
            .remove("darwin-x64")
            .is_some()
    );
    assert_eq!(
        uv_pin(&lock_with(missing, git_entry())),
        Err("uv pin for darwin-x64: missing artifact".to_string())
    );
}

#[test]
fn git_pin_validates_windows_targets_only() {
    let lock = lock_with(uv_entry_posix(), git_entry());
    assert_eq!(git_pin(&lock), Ok(git_entry()));

    let mut missing = git_entry();
    assert!(
        missing
            .get_mut("artifacts")
            .unwrap()
            .as_object_mut()
            .unwrap()
            .remove("win32-arm64")
            .is_some()
    );
    assert_eq!(
        git_pin(&lock_with(uv_entry_posix(), missing)),
        Err("git pin for win32-arm64: missing artifact".to_string())
    );
}

#[test]
fn parse_lock_strips_bom_like_utf8_sig() {
    let lock = lock_with(uv_entry_posix(), git_entry());
    let text = serde_json::to_string(&lock).unwrap();
    assert_eq!(parse_lock(&text), Ok(lock.clone()));
    assert_eq!(parse_lock(&format!("\u{FEFF}{text}")), Ok(lock));
    assert!(parse_lock("{not json").is_err());
}

#[test]
fn sh_fragment_matches_upstream_bytes_for_uv_0_13_5() {
    let expected = r#"# --- BEGIN GENERATED: bootstrap pins (scripts/gen-bootstrap-pins.py) ---
# Derived from pm/lock.json. DO NOT EDIT BY HAND:
# run scripts/gen-bootstrap-pins.py after a pin bump.
UV_PIN_VERSION="0.13.5"

# Sets UV_PIN_URL + UV_PIN_SHA256 for a <os>-<arch> target key.
uv_bootstrap_pin() {
    case "$1" in
        linux-x64)
            UV_PIN_URL="https://github.com/astral-sh/uv/releases/download/0.13.5/uv-x86_64-unknown-linux-gnu.tar.gz"
            UV_PIN_MIRROR="https://hermes-assets.nousresearch.com/upstream/sha256/f68d291c75783122dad58ab77def0e13f3233f358731db5d6d7e8715603b928f"
            UV_PIN_SHA256="f68d291c75783122dad58ab77def0e13f3233f358731db5d6d7e8715603b928f"
            ;;
        linux-arm64)
            UV_PIN_URL="https://github.com/astral-sh/uv/releases/download/0.13.5/uv-aarch64-unknown-linux-gnu.tar.gz"
            UV_PIN_MIRROR="https://hermes-assets.nousresearch.com/upstream/sha256/4bb69cf95ed13f23713bb7bc09f241896ea0c75b7c557e615a20604b82f9c403"
            UV_PIN_SHA256="4bb69cf95ed13f23713bb7bc09f241896ea0c75b7c557e615a20604b82f9c403"
            ;;
        linux-x64-musl)
            UV_PIN_URL="https://github.com/astral-sh/uv/releases/download/0.13.5/uv-x86_64-unknown-linux-musl.tar.gz"
            UV_PIN_MIRROR="https://hermes-assets.nousresearch.com/upstream/sha256/57ef9d9ccb01fb1bd998df995b0dd221b52f7d7841fbea93f2d4463bf61fb7a9"
            UV_PIN_SHA256="57ef9d9ccb01fb1bd998df995b0dd221b52f7d7841fbea93f2d4463bf61fb7a9"
            ;;
        linux-arm64-musl)
            UV_PIN_URL="https://github.com/astral-sh/uv/releases/download/0.13.5/uv-aarch64-unknown-linux-musl.tar.gz"
            UV_PIN_MIRROR="https://hermes-assets.nousresearch.com/upstream/sha256/7906c79adb21c81abd559841ba76bb1d9af9d791acac7a041b2972e03ae16538"
            UV_PIN_SHA256="7906c79adb21c81abd559841ba76bb1d9af9d791acac7a041b2972e03ae16538"
            ;;
        darwin-x64)
            UV_PIN_URL="https://github.com/astral-sh/uv/releases/download/0.13.5/uv-x86_64-apple-darwin.tar.gz"
            UV_PIN_MIRROR="https://hermes-assets.nousresearch.com/upstream/sha256/b0f52b0e3945b4107d89024ea38e625683011fbfc05a0d98f9fa2d6dcee28c66"
            UV_PIN_SHA256="b0f52b0e3945b4107d89024ea38e625683011fbfc05a0d98f9fa2d6dcee28c66"
            ;;
        darwin-arm64)
            UV_PIN_URL="https://github.com/astral-sh/uv/releases/download/0.13.5/uv-aarch64-apple-darwin.tar.gz"
            UV_PIN_MIRROR="https://hermes-assets.nousresearch.com/upstream/sha256/743f85035a1996ecb350659e01cd9faea9709829be09b1b4b03c73eaf3c9cd73"
            UV_PIN_SHA256="743f85035a1996ecb350659e01cd9faea9709829be09b1b4b03c73eaf3c9cd73"
            ;;
        *)
            UV_PIN_URL=""
            UV_PIN_SHA256=""
            return 1
            ;;
    esac
}
# --- END GENERATED: bootstrap pins ---"#;
    assert_eq!(sh_fragment(&uv_entry_posix()).unwrap(), expected);
}

#[test]
fn ps1_fragment_matches_upstream_bytes_for_uv_and_git() {
    let expected = r#"# --- BEGIN GENERATED: bootstrap pins (scripts/gen-bootstrap-pins.py) ---
# Derived from pm/lock.json. DO NOT EDIT BY HAND:
# run scripts/gen-bootstrap-pins.py after a pin bump.
$script:UvPinVersion = "0.13.5"
$script:UvPinFiles = @{
    "win32-x64" = @{
        Url    = "https://github.com/astral-sh/uv/releases/download/0.13.5/uv-x86_64-pc-windows-msvc.zip"
        MirrorUrl = "https://hermes-assets.nousresearch.com/upstream/sha256/a38b8d1902b7cfbc76b423ba1bb456f623f42064cdc72628b6075b89afd1019a"
        Sha256 = "a38b8d1902b7cfbc76b423ba1bb456f623f42064cdc72628b6075b89afd1019a"
    }
    "win32-arm64" = @{
        Url    = "https://github.com/astral-sh/uv/releases/download/0.13.5/uv-aarch64-pc-windows-msvc.zip"
        MirrorUrl = "https://hermes-assets.nousresearch.com/upstream/sha256/09f47edf90726084a70f9426f6e3ca4f46e9bf7cbf23b1716ec64d60b055fae3"
        Sha256 = "09f47edf90726084a70f9426f6e3ca4f46e9bf7cbf23b1716ec64d60b055fae3"
    }
}

$script:GitPinVersion = "2.56.1+1"
$script:GitPinFiles = @{
    "win32-x64" = @{
        Url    = "https://github.com/git-for-windows/git/releases/download/v2.56.1.windows.1/PortableGit-2.56.1-64-bit.7z.exe"
        MirrorUrl = "https://hermes-assets.nousresearch.com/upstream/sha256/9dd04a608ceb5f6ab32a73709e0ecb159d211da71b697c45ff81f6dd0c6b49c7"
        Sha256 = "9dd04a608ceb5f6ab32a73709e0ecb159d211da71b697c45ff81f6dd0c6b49c7"
    }
    "win32-arm64" = @{
        Url    = "https://github.com/git-for-windows/git/releases/download/v2.56.1.windows.1/PortableGit-2.56.1-arm64.7z.exe"
        MirrorUrl = "https://hermes-assets.nousresearch.com/upstream/sha256/0dca0d9f760924a7e6752235d7dd6eb1a9b508ee714b6ed15d89252e5a58c5c9"
        Sha256 = "0dca0d9f760924a7e6752235d7dd6eb1a9b508ee714b6ed15d89252e5a58c5c9"
    }
}
# --- END GENERATED: bootstrap pins ---"#;
    assert_eq!(
        ps1_fragment(&uv_entry_posix(), &git_entry()).unwrap(),
        expected
    );
}

#[test]
fn splice_text_swaps_marked_block_and_reports_freshness() {
    let stale = format!("head\n{BEGIN_MARK}old\n{END_MARK}\ntail\n");
    let fragment = format!("{BEGIN_MARK}\nnew\n{END_MARK}");
    let (updated, fresh) = splice_text(&stale, &fragment).unwrap();
    assert!(!fresh);
    assert_eq!(updated, "head\n".to_string() + &fragment + "\ntail\n");

    let (again, fresh) = splice_text(&updated, &fragment).unwrap();
    assert!(fresh);
    assert_eq!(again, updated);
}

#[test]
fn splice_text_fails_without_markers() {
    assert!(splice_text("no markers here", "fragment").is_err());
    assert!(splice_text(&format!("{BEGIN_MARK} only"), "fragment").is_err());
}

#[test]
fn splice_text_adopts_crlf_from_host_file() {
    let stale = format!("head\r\n{BEGIN_MARK}old\r\n{END_MARK}\r\ntail\r\n");
    let fragment = format!("{BEGIN_MARK}\nline1\nline2\n{END_MARK}");
    let (updated, fresh) = splice_text(&stale, &fragment).unwrap();
    assert!(!fresh);
    assert!(updated.contains("line1\r\nline2"));
    assert!(!updated.contains("line1\nline2"));
}

#[test]
fn splice_file_reports_drift_without_writing_in_check_mode() {
    let dir = tempfile::tempdir().unwrap();
    let path: PathBuf = dir.path().join("install.sh");
    let stale = format!("#!/usr/bin/env bash\n{BEGIN_MARK}old\n{END_MARK}\n");
    std::fs::write(&path, &stale).unwrap();
    let fragment = format!("{BEGIN_MARK}\nnew\n{END_MARK}");

    assert_eq!(splice_file(&path, &fragment, true), Ok(false));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), stale);

    assert_eq!(splice_file(&path, &fragment, false), Ok(false));
    let written = std::fs::read_to_string(&path).unwrap();
    assert!(written.contains("\nnew\n"));
    assert_eq!(splice_file(&path, &fragment, false), Ok(true));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), written);
}

#[test]
fn splice_file_preserves_bom() {
    let dir = tempfile::tempdir().unwrap();
    let path: PathBuf = dir.path().join("install.ps1");
    let fragment = format!("{BEGIN_MARK}\nnew\n{END_MARK}");
    let mut raw = b"\xef\xbb\xbf".to_vec();
    raw.extend_from_slice(format!("{BEGIN_MARK}old\n{END_MARK}\n").as_bytes());
    std::fs::write(&path, &raw).unwrap();

    assert_eq!(splice_file(&path, &fragment, false), Ok(false));
    let written = std::fs::read(&path).unwrap();
    assert!(written.starts_with(b"\xef\xbb\xbf"));
    assert!(
        String::from_utf8_lossy(&written).contains(&format!("{BEGIN_MARK}\nnew\n{END_MARK}"))
    );
    assert_eq!(splice_file(&path, &fragment, false), Ok(true));
}
