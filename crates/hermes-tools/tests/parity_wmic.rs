//! Parity oracles for `approval/detection/wmic.py` @ a6d60ed.
//!
//! Mirrors the wmic rows of
//! `tests/approval/test_approval_windows.py::TestPowerShellPositionalScriptAndAbbreviatedSwitches`
//! (dangerous) and its read-only/lookalike list plus the linear-time probes
//! (safe). Upstream has no dedicated wmic test file; the gate verdict is the
//! oracle: every dangerous form below gates, every safe form stays quiet.

use hermes_tools::wmic::{WmicShadowDeleteMatcher, CARRIERS, MAX_DEPTH};
use std::time::Instant;

fn matcher() -> WmicShadowDeleteMatcher {
    WmicShadowDeleteMatcher
}

fn is_dangerous(cmd: &str) -> bool {
    matcher().search(cmd)
}

// ── Dangerous: direct, path, wrapper, carriers ────────────────────────────

#[test]
fn bare_wmic_shadowcopy_delete_gates() {
    assert!(is_dangerous("wmic shadowcopy delete"));
}

#[test]
fn full_path_and_exe_suffix_gate() {
    assert!(is_dangerous(
        r"C:\Windows\System32\wbem\WMIC.exe shadowcopy delete"
    ));
}

#[test]
fn sudo_wrapper_gates() {
    assert!(is_dangerous("sudo wmic shadowcopy delete"));
}

#[test]
fn cmd_carrier_with_switches_gates() {
    assert!(is_dangerous(r#"cmd /s /c "wmic shadowcopy delete""#));
}

#[test]
fn wmic_after_separator_inside_carrier_gates() {
    assert!(is_dangerous(r#"cmd /c "echo hi & wmic shadowcopy delete""#));
}

#[test]
fn start_carrier_gates() {
    assert!(is_dangerous("start /b wmic shadowcopy delete"));
}

#[test]
fn powershell_carrier_with_valued_option_gates() {
    assert!(is_dangerous(
        "powershell.exe -ExecutionPolicy Bypass wmic shadowcopy delete"
    ));
}

#[test]
fn ssh_carrier_skips_options_and_host() {
    assert!(is_dangerous("ssh -i k host wmic shadowcopy delete"));
}

#[test]
fn escaped_quotes_inside_carrier_script_gate() {
    assert!(is_dangerous(
        r#"cmd /c "wmic shadowcopy where \"ID=1\" delete""#
    ));
}

#[test]
fn quoted_program_word_gates() {
    assert!(is_dangerous(r#"cmd /c "wmic" shadowcopy delete"#));
}

// ── Safe: no delete, other segment, prose ────────────────────────────────

#[test]
fn shadowcopy_list_without_delete_stays_quiet() {
    assert!(!is_dangerous("wmic shadowcopy list brief"));
}

#[test]
fn delete_in_later_segment_stays_quiet() {
    assert!(!is_dangerous("wmic shadowcopy list && rm x -- delete"));
}

#[test]
fn wmic_as_echo_argument_stays_quiet() {
    assert!(!is_dangerous("cmd /c echo wmic shadowcopy delete"));
}

#[test]
fn quoted_prose_is_not_code() {
    assert!(!is_dangerous(r#"echo "wmic shadowcopy delete""#));
}

#[test]
fn unrelated_pipeline_stays_quiet() {
    assert!(!is_dangerous("cat access.log | grep -i remove-item"));
}

// ── Carrier contract ─────────────────────────────────────────────────────

#[test]
fn carrier_set_matches_upstream() {
    assert_eq!(
        CARRIERS,
        [
            "cmd",
            "pwsh",
            "powershell",
            "start",
            "call",
            "doas",
            "wsl",
            "xargs",
            "ssh"
        ]
    );
    assert_eq!(MAX_DEPTH, 3);
}

#[test]
fn nesting_past_depth_cap_stays_quiet() {
    // Depth 0..2 recurse; the fourth carrier never runs its script.
    assert!(is_dangerous(
        "cmd /c cmd /c cmd /c wmic shadowcopy delete"
    ));
    assert!(!is_dangerous(
        "cmd /c cmd /c cmd /c cmd /c wmic shadowcopy delete"
    ));
}

// ── Linear time (upstream 2 s bound) ─────────────────────────────────────

#[test]
fn repeated_launcher_words_scan_in_linear_time() {
    let big = format!("echo \"{}list\"; echo ok", "wmic shadowcopy ".repeat(2000));
    let start = Instant::now();
    assert!(!is_dangerous(&big));
    assert!(start.elapsed().as_secs_f64() < 2.0);

    let seps = "; ssh -x".repeat(3000);
    let start = Instant::now();
    assert!(!is_dangerous(&seps));
    assert!(start.elapsed().as_secs_f64() < 2.0);
}
