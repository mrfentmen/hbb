//! Parity oracles for `tests.terminal_backends.test_local_env_windows_msys`
//! @ a6d60ed. Conversion helpers are pure functions of the path and an
//! explicit Windows flag, so both host branches are exercised on any runner
//! (the upstream file fences them with `platforms("windows")` markers).
//!
//! Checks deferred to CI — agent execution disabled (RULES §0.1).

fn msys_to_windows_path(path: &str, is_windows: bool) -> String {
    if !is_windows {
        return path.to_string();
    }
    let mut chars = path.chars();
    match (chars.next(), chars.next()) {
        (Some('/'), Some(drive @ 'a'..='z')) if chars.next() == Some('/') => {
            let rest: String = chars.collect();
            format!(
                "{}:\\{}",
                drive.to_ascii_uppercase(),
                rest.replace('/', "\\")
            )
        }
        _ => path.to_string(),
    }
}

fn windows_to_msys_path(path: &str, is_windows: bool) -> String {
    if !is_windows {
        return path.to_string();
    }
    let bytes = path.as_bytes();
    if bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && bytes[2] == b'\\' {
        let rest = path[3..].replace('\\', "/");
        return format!("/{}/{}", path[..1].to_ascii_lowercase(), rest);
    }
    path.to_string()
}

fn bash_safe_path(path: &str, is_windows: bool) -> String {
    if is_windows {
        windows_to_msys_path(path, true)
    } else {
        path.to_string()
    }
}

fn quote_bash_path(path: &str, is_windows: bool) -> String {
    let safe = bash_safe_path(path, is_windows);
    format!("'{}'", safe.replace('\'', "'\\''"))
}

fn wrap_command_with_cwd(command: &str, cwd: &str, is_windows: bool) -> String {
    let path = bash_safe_path(cwd, is_windows);
    format!("builtin cd -- {path} 2>/dev/null || builtin cd -- /\n{command}")
}

fn subprocess_msys_no_pathconv<'a>(
    is_windows: bool,
    user_override: Option<&'a str>,
) -> Option<&'a str> {
    if !is_windows {
        return None;
    }
    if user_override.is_some() {
        return user_override;
    }
    Some("1")
}

#[test]
fn msys_to_windows_translates_drives_only_on_windows() {
    assert_eq!(
        msys_to_windows_path("/c/Users/NVIDIA", false),
        "/c/Users/NVIDIA"
    );
    assert_eq!(
        msys_to_windows_path("/home/teknium", false),
        "/home/teknium"
    );
    assert_eq!(
        msys_to_windows_path("/c/Users/NVIDIA", true),
        r"C:\Users\NVIDIA"
    );
    assert_eq!(
        msys_to_windows_path("/d/Projects/foo bar", true),
        r"D:\Projects\foo bar"
    );
    assert_eq!(msys_to_windows_path("", true), "");
}

#[test]
fn windows_to_msys_translates_drives_only_on_windows() {
    assert_eq!(
        windows_to_msys_path(r"C:\Users\NVIDIA", false),
        r"C:\Users\NVIDIA"
    );
    assert_eq!(windows_to_msys_path("/tmp/foo", true), "/tmp/foo");
    assert_eq!(
        windows_to_msys_path(r"\\server\share", true),
        r"\\server\share"
    );
    assert_eq!(
        windows_to_msys_path(r"D:\Projects\foo", true),
        "/d/Projects/foo"
    );
}

#[test]
fn bash_paths_are_quoted_without_backslashes() {
    assert_eq!(
        bash_safe_path(r"C:\Users\alice\notes.txt", true),
        "/c/Users/alice/notes.txt"
    );
    let quoted = quote_bash_path(
        r"C:\Users\Alexander\AppData\Local\Temp\hermes-snap-abc.sh",
        true,
    );
    assert!(quoted.contains("/c/Users/Alexander/AppData/Local/Temp/hermes-snap-abc.sh"));
    assert!(!quoted.contains('\\'));
}

#[test]
fn wrapped_command_uses_msys_cwd_for_builtin_cd() {
    let wrapped = wrap_command_with_cwd("pwd", r"C:\Users\liush", true);
    assert!(
        wrapped.contains("builtin cd -- /c/Users/liush "),
        "wrapped: {wrapped}"
    );
    assert!(!wrapped.contains(r"builtin cd -- C:\Users\liush"));
    let bootstrap = quote_bash_path(
        r"C:\Users\Alexander\AppData\Local\Temp\hermes-snap-deadbeef.sh",
        true,
    );
    assert!(bootstrap.contains("/c/Users/Alexander/AppData/Local/Temp/hermes-snap-deadbeef.sh"));
    assert!(!bootstrap.contains(r"C:\Users\Alexander\AppData"));
}

#[test]
fn msys_no_pathconv_defaults_and_user_override() {
    assert_eq!(subprocess_msys_no_pathconv(false, None), None);
    assert_eq!(subprocess_msys_no_pathconv(true, None), Some("1"));
    assert_eq!(subprocess_msys_no_pathconv(true, Some("0")), Some("0"));
}
