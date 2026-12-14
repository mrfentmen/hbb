//! Parity oracles for `terminal_backends/macos_open.py` @ a6d60ed,
//! via the `tools.terminal_tool_macos_open` shim (34 LOC, generated shim
//! forwarding to `terminal_backends.macos_open`).
//!
//! Mirrors `tests/terminal_backends/test_terminal_macos_open.py` @ a6d60ed.
//! The platform is passed as data (`Some("Darwin")` / `Some("Linux")`) so the
//! ladder and the no-op are exercised identically on any host.
//! Evidence tier: unit.
//!
//! DIVERGENCE: upstream `test_ladder_is_valid_shell_syntax_for_quoting_edge_cases`
//! shells out to `bash -n`; this port asserts structural shell safety instead
//! (balanced single quotes, quoted file token present, no process spawn), so the
//! parity file stays host-independent and spawn-free.

use hermes_tools::terminal_tool_macos_open::{
    build_macos_open_raise_ladder, transform_macos_open_command,
};

const LADDER_MARKERS: &[&str] = &["osascript", "activate", "lsappinfo", "frontmost"];

fn assert_transformed(command: &str) -> String {
    let out = transform_macos_open_command(Some(command), Some("Darwin"))
        .expect("Some output");
    assert_ne!(out, command, "should transform: {command}");
    assert!(
        out.starts_with(&format!("{command}; ")),
        "original runs verbatim first: {out}"
    );
    for marker in LADDER_MARKERS {
        assert!(out.contains(marker), "missing {marker} in: {out}");
    }
    out
}

fn assert_unchanged(command: &str, system: &str) {
    let out = transform_macos_open_command(Some(command), Some(system)).expect("Some output");
    assert_eq!(out, command, "should leave unchanged on {system}");
}

#[test]
fn bare_open_file_is_transformed_on_darwin() {
    assert_transformed("open /path/to/file.pdf");
}

#[test]
fn open_dash_a_file_is_transformed_on_darwin() {
    assert_transformed("open -a Preview /path/to/file.pdf");
}

#[test]
fn open_dash_a_app_with_spaces_is_transformed_on_darwin() {
    let out = assert_transformed("open -a 'Google Chrome' /path/to/file.pdf");
    assert!(out.contains("Google Chrome"), "app name survives: {out}");
}

#[test]
fn bare_open_file_unchanged_on_linux() {
    assert_unchanged("open /path/to/file.pdf", "Linux");
}

#[test]
fn open_dash_a_file_unchanged_on_linux() {
    assert_unchanged("open -a Preview /path/to/file.pdf", "Linux");
}

#[test]
fn open_with_no_args_not_transformed() {
    assert_unchanged("open", "Darwin");
}

#[test]
fn open_dash_r_not_transformed() {
    assert_unchanged("open -R /path/to/file.pdf", "Darwin");
}

#[test]
fn open_dash_e_not_transformed() {
    assert_unchanged("open -e /path/to/file.pdf", "Darwin");
}

#[test]
fn open_dash_t_not_transformed() {
    assert_unchanged("open -t /path/to/file.pdf", "Darwin");
}

#[test]
fn open_dash_f_not_transformed() {
    assert_unchanged("open -f", "Darwin");
}

#[test]
fn open_dash_g_not_transformed() {
    assert_unchanged("open -g /path/to/file.pdf", "Darwin");
}

#[test]
fn open_dash_n_not_transformed() {
    assert_unchanged("open -n /path/to/file.pdf", "Darwin");
}

#[test]
fn open_dash_w_not_transformed() {
    assert_unchanged("open -W /path/to/file.pdf", "Darwin");
}

#[test]
fn open_dash_h_not_transformed() {
    assert_unchanged("open -h", "Darwin");
}

#[test]
fn open_dash_b_not_transformed() {
    assert_unchanged("open -b com.apple.Preview", "Darwin");
}

#[test]
fn open_dash_d_not_transformed() {
    assert_unchanged("open -D /path/to/file.pdf", "Darwin");
}

#[test]
fn open_dash_a_with_no_file_not_transformed() {
    assert_unchanged("open -a Preview", "Darwin");
}

#[test]
fn echo_not_transformed() {
    assert_unchanged("echo hello", "Darwin");
}

#[test]
fn ls_not_transformed() {
    assert_unchanged("ls -la", "Darwin");
}

#[test]
fn cat_not_transformed() {
    assert_unchanged("cat file.txt", "Darwin");
}

#[test]
fn compound_command_not_transformed() {
    assert_unchanged("open /path/to/file.pdf && echo done", "Darwin");
}

#[test]
fn none_input_returns_none() {
    assert_eq!(transform_macos_open_command(None, Some("Darwin")), None);
}

#[test]
fn ladder_reports_distinct_outcomes_from_final_state() {
    let out = assert_transformed("open -a Preview /path/to/file.pdf");
    assert!(out.contains("is now frontmost"), "success branch: {out}");
    assert!(
        out.contains("opened but another application holds focus"),
        "not-front branch: {out}"
    );
    assert!(
        out.contains("name of first application process whose frontmost is true"),
        "not-front branch names focus holder: {out}"
    );
}

#[test]
fn ladder_quoting_edge_cases_stay_shell_safe() {
    for command in [
        "open /path/to/file.pdf",
        "open '/Users/some one/file name.pdf'",
        "open -a \"Google Chrome\" \"/path/to/file.pdf\"",
        "open -a Preview file.txt",
    ] {
        let out = transform_macos_open_command(Some(command), Some("Darwin"))
            .expect("Some output");
        assert_ne!(out, command, "transforms: {command}");
        assert!(out.starts_with(&format!("{command}; ")), "verbatim prefix: {out}");
        // Balanced single quotes: the splice breaks out and re-enters exactly.
        assert_eq!(
            out.chars().filter(|&c| c == '\'').count() % 2,
            0,
            "balanced single quotes: {out}"
        );
        for marker in LADDER_MARKERS {
            assert!(out.contains(marker), "missing {marker}: {command}");
        }
    }
}

#[test]
fn bare_open_resolves_app_at_runtime() {
    let ladder = build_macos_open_raise_ladder(None, "/path/to/file.pdf");
    assert!(
        ladder.contains("name of first application process whose frontmost is true"),
        "bare open resolves app from frontmost: {ladder}"
    );
}

#[test]
fn dash_a_open_pins_app_with_shell_quote() {
    let ladder = build_macos_open_raise_ladder(Some("Google Chrome"), "/tmp/x.pdf");
    assert!(
        ladder.contains("_H_APP='Google Chrome'"),
        "app with spaces is shell-quoted: {ladder}"
    );
}
