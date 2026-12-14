//! Parity tests for `plugins/platforms/discord/ffmpeg_utils.py` @ a6d60ed.
//!
//! Upstream oracle: `tests/gateway/test_voice_command.py`,
//! `test_ffmpeg_resolver_finds_winget_install_when_not_on_path` — a winget
//! install outside PATH must still resolve when the shared lookup finds
//! nothing. Extra cases pin the override priority and PATH discovery.

use std::env;
use std::fs;
use std::path::PathBuf;
use std::process;
use std::sync::atomic::{AtomicUsize, Ordering};

use hermes_platforms::ffmpeg_utils::{find_in_path, resolve_ffmpeg_executable_with};

static NEXT_TEMP: AtomicUsize = AtomicUsize::new(0);

fn temp_root() -> PathBuf {
    let n = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
    let root = env::temp_dir().join(format!("hbb-ffmpeg-test-{}-{n}", process::id()));
    fs::create_dir_all(&root).expect("temp root");
    root
}

#[test]
fn explicit_override_wins_and_expands_variables() {
    env::set_var("HBB_TEST_FFMPEG_DIR", "/opt/custom");
    let override_path = |value: &str| {
        resolve_ffmpeg_executable_with(
            Some(value),
            Some("/usr/bin/ffmpeg"),
            Some("/not-a-real-winget-root"),
        )
    };
    assert_eq!(override_path("  $HBB_TEST_FFMPEG_DIR/ffmpeg  "), "/opt/custom/ffmpeg");
    assert_eq!(override_path("${HBB_TEST_FFMPEG_DIR}/ffmpeg"), "/opt/custom/ffmpeg");
    env::remove_var("HBB_TEST_FFMPEG_DIR");
}

#[test]
fn blank_override_falls_through_to_shared_discovery() {
    let got = resolve_ffmpeg_executable_with(
        Some("   "),
        Some("/opt/homebrew/bin/ffmpeg"),
        Some("/not-a-real-winget-root"),
    );
    assert_eq!(got, "/opt/homebrew/bin/ffmpeg");
}

#[test]
fn winget_fallback_uses_sorted_last_candidate() {
    let root = temp_root();
    let make_exe = |package: &str, version: &str| -> PathBuf {
        let exe = root
            .join("Microsoft")
            .join("WinGet")
            .join("Packages")
            .join(package)
            .join(version)
            .join("bin")
            .join("ffmpeg.exe");
        fs::create_dir_all(exe.parent().expect("exe parent")).expect("winget dirs");
        fs::write(&exe, b"").expect("winget exe");
        exe
    };
    let first = make_exe("Gyan.FFmpeg_1", "ffmpeg-7.0-full_build");
    let last = make_exe("Gyan.FFmpeg_2", "ffmpeg-7.1-full_build");
    let unrelated = make_exe("Other.FFmpeg_9", "ffmpeg-9.0");
    let root_text = root.to_string_lossy();

    let got = resolve_ffmpeg_executable_with(None, None, Some(root_text.as_ref()));
    assert_eq!(got, last.to_string_lossy().into_owned());
    assert_ne!(got, first.to_string_lossy().into_owned());
    assert_ne!(got, unrelated.to_string_lossy().into_owned());

    fs::remove_dir_all(&root).expect("cleanup winget root");
}

#[test]
fn no_candidate_falls_back_to_bare_command() {
    let root = temp_root();
    let root_text = root.to_string_lossy();
    assert_eq!(
        resolve_ffmpeg_executable_with(None, None, Some(root_text.as_ref())),
        "ffmpeg"
    );
    assert_eq!(resolve_ffmpeg_executable_with(None, None, None), "ffmpeg");
    fs::remove_dir_all(&root).expect("cleanup empty root");
}

#[test]
fn path_lookup_requires_an_executable_file() {
    let root = temp_root();
    let bin = root.join("bin");
    fs::create_dir_all(&bin).expect("bin dir");
    let exe = bin.join("ffmpeg");
    fs::write(&exe, b"").expect("ffmpeg file");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&exe, fs::Permissions::from_mode(0o755)).expect("executable bit");
    }
    let search_path = env::join_paths([bin.as_path()]).expect("search path");
    assert_eq!(
        find_in_path(search_path.to_str(), "ffmpeg").as_deref(),
        exe.to_str()
    );

    let empty = root.join("empty");
    fs::create_dir_all(&empty).expect("empty dir");
    let empty_path = env::join_paths([empty.as_path()]).expect("empty search path");
    assert_eq!(find_in_path(empty_path.to_str(), "ffmpeg"), None);
    assert_eq!(find_in_path(None, "ffmpeg"), None);

    fs::remove_dir_all(&root).expect("cleanup path root");
}

#[test]
fn explicit_override_expands_home() {
    let home = env::var("HOME").or_else(|_| env::var("USERPROFILE")).expect("home env");
    let got = resolve_ffmpeg_executable_with(Some("~/bin/ffmpeg"), None, None);
    let expected = if cfg!(windows) {
        format!("{home}\\bin\\ffmpeg")
    } else {
        format!("{home}/bin/ffmpeg")
    };
    assert_eq!(got, expected);
}
