//! Parity oracles for `terminal_backends/macos_open.py` @ a6d60ed.
//!
//! Upstream: `tests/terminal_backends/test_terminal_macos_open.py` (25 tests).
//! The platform rides as data (`system = "Darwin"` / `"Linux"`) so the ladder
//! and the no-op exercise identically on any host. Regression proof mirrors
//! upstream: reverting the Darwin transform fails
//! `bare_open_file_is_transformed_on_darwin` and
//! `open_dash_a_file_is_transformed_on_darwin`.
//!
//! The upstream `bash -n` syntax case becomes structural assertions here
//! (balanced quoting, command prefix, ladder markers); shell execution is out
//! of scope for the port.
//!
//! No executable check is run by the agent: `cargo test` is deferred to CI.

#[path = "../src/macos_open.rs"]
mod macos_open;

use macos_open::{build_macos_open_raise_ladder, transform_macos_open_command};

const LADDER_MARKERS: [&str; 4] = ["osascript", "activate", "lsappinfo", "frontmost"];

fn transformed(command: &str, system: &str) -> String {
    let out = transform_macos_open_command(Some(command), Some(system))
        .unwrap_or_else(|| panic!("expected transform of {command:?}"));
    assert_ne!(out, command, "expected {command:?} to be transformed");
    assert!(
        out.starts_with(&format!("{command}; ")),
        "ladder must be appended after the original command: {out:?}"
    );
    for marker in LADDER_MARKERS {
        assert!(out.contains(marker), "missing {marker:?} in {out:?}");
    }
    out
}

fn unchanged(command: &str, system: &str) {
    assert_eq!(
        transform_macos_open_command(Some(command), Some(system)),
        Some(command.to_string()),
        "expected {command:?} to pass through unchanged"
    );
}

// --- Darwin: file-opening `open` invocations ARE transformed ---------------

#[test]
fn bare_open_file_is_transformed_on_darwin() {
    transformed("open /path/to/file.pdf", "Darwin");
}

#[test]
fn open_dash_a_file_is_transformed_on_darwin() {
    transformed("open -a Preview /path/to/file.pdf", "Darwin");
}

#[test]
fn open_dash_a_app_with_spaces_is_transformed_on_darwin() {
    let out = transformed("open -a 'Google Chrome' /path/to/file.pdf", "Darwin");
    assert!(
        out.contains("Google Chrome"),
        "app name must survive: {out:?}"
    );
}

// --- Non-Darwin: pure no-op --------------------------------------------------------

#[test]
fn bare_open_file_unchanged_on_linux() {
    unchanged("open /path/to/file.pdf", "Linux");
}

#[test]
fn open_dash_a_file_unchanged_on_linux() {
    unchanged("open -a Preview /path/to/file.pdf", "Linux");
}

// --- Darwin: non-file-opening `open` invocations are NOT transformed -------

#[test]
fn open_with_no_args_not_transformed() {
    unchanged("open", "Darwin");
}

#[test]
fn open_dash_r_not_transformed() {
    unchanged("open -R /path/to/file.pdf", "Darwin");
}

#[test]
fn open_dash_e_not_transformed() {
    unchanged("open -e /path/to/file.pdf", "Darwin");
}

#[test]
fn open_dash_t_not_transformed() {
    unchanged("open -t /path/to/file.pdf", "Darwin");
}

#[test]
fn open_dash_f_not_transformed() {
    unchanged("open -f", "Darwin");
}

#[test]
fn open_dash_g_not_transformed() {
    unchanged("open -g /path/to/file.pdf", "Darwin");
}

#[test]
fn open_dash_n_not_transformed() {
    unchanged("open -n /path/to/file.pdf", "Darwin");
}

#[test]
fn open_dash_w_not_transformed() {
    unchanged("open -W /path/to/file.pdf", "Darwin");
}

#[test]
fn open_dash_h_not_transformed() {
    unchanged("open -h", "Darwin");
}

#[test]
fn open_dash_b_not_transformed() {
    unchanged("open -b com.apple.Preview", "Darwin");
}

#[test]
fn open_dash_d_not_transformed() {
    unchanged("open -D /path/to/file.pdf", "Darwin");
}

#[test]
fn open_dash_a_with_no_file_not_transformed() {
    unchanged("open -a Preview", "Darwin");
}

// --- Darwin: non-`open` commands are NOT transformed ------------------------

#[test]
fn echo_not_transformed() {
    unchanged("echo hello", "Darwin");
}

#[test]
fn ls_not_transformed() {
    unchanged("ls -la", "Darwin");
}

#[test]
fn cat_not_transformed() {
    unchanged("cat file.txt", "Darwin");
}

#[test]
fn compound_command_not_transformed() {
    unchanged("open /path/to/file.pdf && echo done", "Darwin");
}

#[test]
fn none_input_returns_none() {
    assert_eq!(transform_macos_open_command(None, Some("Darwin")), None);
}

// --- Outcome reporting: distinct open-but-not-front outcome ----------------

#[test]
fn ladder_reports_distinct_outcomes_from_final_state() {
    let out = transformed("open -a Preview /path/to/file.pdf", "Darwin");
    assert!(out.contains("is now frontmost"), "{out:?}");
    assert!(
        out.contains("opened but another application holds focus"),
        "{out:?}"
    );
    assert!(
        out.contains("name of first application process whose frontmost is true"),
        "{out:?}"
    );
}

// --- Quoting edge cases: structural shell-syntax parity --------------------

/// Upstream runs `bash -n` over the rewritten command. Shell execution is
/// out of scope here; instead pin the quoting structure the syntax depends
/// on: the original command is a verbatim prefix, quotes balance, and the
/// app assignment carries the name through.
#[test]
fn ladder_keeps_valid_shell_structure_for_quoting_edge_cases() {
    for command in [
        "open /path/to/file.pdf",
        "open '/Users/some one/file name.pdf'",
        "open -a \"Google Chrome\" \"/path/to/file.pdf\"",
        "open -a Preview file.txt",
    ] {
        let out = transformed(command, "Darwin");
        assert!(
            out.starts_with(&format!("{command}; ")),
            "original command must run exactly as written: {out:?}"
        );
        let singles = out.bytes().filter(|&b| b == b'\'').count();
        assert_eq!(singles % 2, 0, "unbalanced single quotes: {out:?}");
        assert!(out.contains("_H_APP="), "app binding missing: {out:?}");
    }
}

#[test]
fn app_with_spaces_is_shell_quoted_in_assignment() {
    let out = build_macos_open_raise_ladder(Some("Google Chrome"), "/path/to/file.pdf");
    assert!(
        out.contains("_H_APP='Google Chrome'"),
        "app assignment must quote spaces: {out:?}"
    );
}

#[test]
fn bare_open_resolves_app_at_runtime() {
    let out = build_macos_open_raise_ladder(None, "/path/to/file.pdf");
    assert!(
        out.contains("whose frontmost is true"),
        "bare open must resolve the app at runtime: {out:?}"
    );
    assert!(
        out.contains("'/path/to/file.pdf'") || out.contains("/path/to/file.pdf"),
        "file must appear in report branch: {out:?}"
    );
}

#[test]
fn unterminated_quote_passes_through_unchanged() {
    unchanged("open \"unterminated/file.pdf", "Darwin");
}
