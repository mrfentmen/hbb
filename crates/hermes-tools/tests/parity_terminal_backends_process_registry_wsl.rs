//! Parity tests for `terminal_backends/process_registry_wsl.py` @ a6d60ed.
//!
//! Oracle: no dedicated upstream test file; cases are derived from the module
//! body (34 lines) and its use site in `terminal_backends/process_registry.py`
//! (`wsl_chain=_is_wsl_launcher_command(command)`). Each test names the
//! upstream behavior it pins: launcher-name match, basename reduction,
//! case-insensitivity, both token candidates, and blank rejection.

use hermes_tools::process_registry_wsl::is_wsl_launcher_command;

/// Bare launcher names route through WSL.
#[test]
fn bare_launcher_names_detected() {
    assert!(is_wsl_launcher_command("wsl -d Ubuntu echo hi"));
    assert!(is_wsl_launcher_command("wsl.exe -d Ubuntu echo hi"));
}

/// Matching is case-insensitive on the reduced basename.
#[test]
fn launcher_match_is_case_insensitive() {
    assert!(is_wsl_launcher_command("WSL -d Ubuntu echo hi"));
    assert!(is_wsl_launcher_command("Wsl.EXE --list --running"));
}

/// Windows and POSIX paths reduce to their basename before matching.
#[test]
fn launcher_paths_reduce_to_basename() {
    assert!(is_wsl_launcher_command(
        r"C:\Windows\System32\wsl.exe -d Ubuntu echo hi"
    ));
    assert!(is_wsl_launcher_command("/usr/bin/wsl -e ps"));
}

/// Quoted first tokens match via the POSIX-shell candidate.
#[test]
fn quoted_launcher_first_token_detected() {
    assert!(is_wsl_launcher_command("\"wsl\" -e ps"));
    assert!(is_wsl_launcher_command("'wsl.exe' --list --running"));
}

/// An unterminated quote kills the POSIX candidate, but the naive token
/// `"wsl` still strips to `wsl` and matches (upstream `ValueError` arm).
#[test]
fn unterminated_quote_still_matches_via_naive_token() {
    assert!(is_wsl_launcher_command("\"wsl -e ps"));
}

/// Blank input is rejected without tokenizing.
#[test]
fn blank_input_rejected() {
    assert!(!is_wsl_launcher_command(""));
    assert!(!is_wsl_launcher_command("   "));
    assert!(!is_wsl_launcher_command("\t\n "));
}

/// Near-miss names and non-first-position mentions are not launchers.
#[test]
fn lookalikes_and_non_first_tokens_rejected() {
    assert!(!is_wsl_launcher_command("wsl2 -d Ubuntu echo hi"));
    assert!(!is_wsl_launcher_command("mywsl echo hi"));
    assert!(!is_wsl_launcher_command("wsl.exe.bak echo hi"));
    assert!(!is_wsl_launcher_command("powershell -c wsl -e ps"));
    assert!(!is_wsl_launcher_command("echo wsl"));
    assert!(!is_wsl_launcher_command("  eco wsl  "));
}

/// Leading whitespace does not hide a launcher first token.
#[test]
fn leading_whitespace_tolerated() {
    assert!(is_wsl_launcher_command("   wsl -e ps"));
}
