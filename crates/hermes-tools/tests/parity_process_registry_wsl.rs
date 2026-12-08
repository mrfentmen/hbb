//! Parity tests for `terminal_backends/process_registry_wsl.py` @ a6d60ed.
//!
//! Mirrors `test_wsl_launcher_command_stamped_at_spawn`,
//! `test_wsl_launcher_forms_detected`, and the launcher edge cases from
//! `tests/terminal_backends/test_process_registry_owner_chain.py`.

// `src/lib.rs` is owned by OpenCode-2 (module declarations route through that
// lane), so this test includes the source directly instead of editing it.
#[path = "../src/process_registry_wsl.rs"]
mod process_registry_wsl;

use process_registry_wsl::is_wsl_launcher_command;

#[test]
fn wsl_launcher_command_stamped_at_spawn() {
    assert!(is_wsl_launcher_command(r"wsl.exe -e bash -lc 'ninfer-serve --port 8080'"));
    assert!(!is_wsl_launcher_command("python -m pytest -x"));
}

#[test]
fn wsl_launcher_forms_detected() {
    for cmd in [
        r"wsl -e bash -c 'x'",
        "wsl --exec foo",
        "wsl -d Ubuntu -- bar",
        r"C:\Windows\System32\wsl.exe -e foo",
    ] {
        assert!(is_wsl_launcher_command(cmd), "{cmd}");
    }
    for cmd in ["python -m wsl_tool", "echo wsl.exe", "mywsl -e x"] {
        assert!(!is_wsl_launcher_command(cmd), "{cmd}");
    }
}

#[test]
fn empty_and_whitespace_commands_are_not_launchers() {
    for cmd in ["", " ", "\t\r\n", "   echo wsl.exe"] {
        assert!(!is_wsl_launcher_command(cmd), "{cmd:?}");
    }
}

#[test]
fn quoted_paths_and_unterminated_quotes_are_detected() {
    for cmd in [
        r"'/usr/bin/wsl' -e foo",
        r#""WSL.EXE" --exec foo"#,
        "./wsl -e foo",
        "wsl.exe -e 'unterminated",
        "'wsl.exe -e",
    ] {
        assert!(is_wsl_launcher_command(cmd), "{cmd}");
    }
    for cmd in [
        r#""echo" wsl.exe"#,
        r"  wsl\tfoo",
        // Bad shlex tail: the naive first token is not a launcher either.
        r#""wsl".exe 'unterminated"#,
    ] {
        assert!(!is_wsl_launcher_command(cmd), "{cmd}");
    }
}
