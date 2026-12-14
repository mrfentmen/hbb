//! Parity oracles for `approval/detection/windows_hardline.py` @ a6d60ed.
//!
//! Upstream has no file dedicated to this module; its observable contract is
//! the `-WhatIf` preview gate plus the six pattern rules exercised through
//! `detect_hardline_command` in
//! `tests/approval/test_approval_windows_hardline_scripts.py`. These tests pin
//! the module-level behavior directly: `whatif_preview_is_real`, the two
//! builders, and matching with a simple command-position anchor.
//!
//! A simple `(?:^|\n)\s*` anchor stands in for the gate's `_CMDPOS` here; the
//! full gate (wrappers, normalization, quote-masking) is out of scope.

use fancy_regex::Regex;
use hermes_tools::windows_hardline::{
    whatif_preview_is_real, win_cmdpos, windows_hardline_patterns,
    windows_whatif_strict_patterns,
};

const CMDPOS: &str = r"(?:^|\n)\s*";

fn any_rule_matches(patterns: &[(String, String)], command: &str) -> Option<String> {
    for (pattern, description) in patterns {
        let re = Regex::new(&format!("(?i){pattern}")).expect("test pattern compiles");
        if re.is_match(command).expect("test match evaluates") {
            return Some(description.clone());
        }
    }
    None
}

// ── whatif_preview_is_real ────────────────────────────────────────────

#[test]
fn bare_whatif_previews_are_real() {
    assert!(whatif_preview_is_real("Restart-Computer -WhatIf"));
    assert!(whatif_preview_is_real("stop-computer -whatif"));
    assert!(whatif_preview_is_real(
        "Restart-Computer -ComputerName srv1 -WhatIf -Force"
    ));
    assert!(whatif_preview_is_real("Clear-Disk -Number 0 -WhatIf"));
    assert!(whatif_preview_is_real(
        "Clear-Disk -Number 0 -RemoveData -WhatIf"
    ));
}

#[test]
fn later_statement_without_whatif_is_not_a_preview() {
    assert!(!whatif_preview_is_real(
        "Restart-Computer -WhatIf; Restart-Computer"
    ));
    assert!(!whatif_preview_is_real(
        "Restart-Computer -WhatIf\nStop-Computer"
    ));
    assert!(!whatif_preview_is_real("Clear-Disk -Number 0"));
}

#[test]
fn whatif_value_or_quoted_whatif_voids_the_preview() {
    assert!(!whatif_preview_is_real("Restart-Computer -WhatIf:$false"));
    assert!(!whatif_preview_is_real(
        "Restart-Computer -ComputerName \" -WhatIf\""
    ));
    assert!(!whatif_preview_is_real("Restart-Computer # -WhatIf"));
    assert!(!whatif_preview_is_real("Restart-Computer localhost, -WhatIf"));
}

#[test]
fn bare_cr_splits_statements() {
    assert!(!whatif_preview_is_real(
        "Clear-Disk -Number 0 -WhatIf\rClear-Disk -Number 1 -RemoveData -Confirm:$false"
    ));
    assert!(whatif_preview_is_real(
        "Get-Date; Stop-Computer -WhatIf"
    ));
}

#[test]
fn nel_and_separators_split_statements() {
    // PowerShell also breaks at NEL, U+2028, U+2029.
    assert!(!whatif_preview_is_real(
        "Clear-Disk,D:\\x\u{2028}Get-Date -WhatIf"
    ));
    assert!(!whatif_preview_is_real(
        "Clear-Disk -Number 0\u{85}Get-Date -WhatIf"
    ));
    assert!(!whatif_preview_is_real(
        "Clear-Disk -Number 0\u{2029}Get-Date -WhatIf"
    ));
}

#[test]
fn other_destructive_verb_voids_the_preview() {
    // Format-Volume's -WhatIf switch is ineffective; any other hardline verb
    // anywhere voids the exemption.
    assert!(!whatif_preview_is_real(
        "Clear-Disk -Number 0 -WhatIf; Format-Volume -DriveLetter D"
    ));
    assert!(!whatif_preview_is_real(
        "pwsh -c \"Clear-Disk -Number 0\rRemove-Item -Recurse -Force C:\\ -WhatIf\""
    ));
    assert!(!whatif_preview_is_real(
        "Format-Volume -DriveLetter D -WhatIf"
    ));
}

// ── builders ──────────────────────────────────────────────────────────

#[test]
fn strict_patterns_cover_both_guarded_cmdlets() {
    let strict = windows_whatif_strict_patterns(CMDPOS);
    assert_eq!(strict.len(), 2);
    assert_eq!(strict[0].0, "system shutdown/reboot (PowerShell)");
    assert_eq!(strict[1].0, "wipe disk (Clear-Disk)");
    assert!(strict[0].1.contains("(?:restart|stop)-computer"));
    assert!(strict[1].1.contains("clear-disk"));
    for (_, pattern) in &strict {
        Regex::new(&format!("(?i){pattern}")).expect("strict pattern compiles");
    }
}

#[test]
fn hardline_patterns_have_six_rules_in_upstream_order() {
    let rules = windows_hardline_patterns(CMDPOS);
    assert_eq!(rules.len(), 6);
    let descriptions: Vec<&str> = rules.iter().map(|(_, d)| d.as_str()).collect();
    assert_eq!(
        descriptions,
        [
            "system shutdown/reboot (PowerShell)",
            "format filesystem (Format-Volume)",
            "format drive (format.com)",
            "wipe disk (Clear-Disk)",
            "recursive delete of drive root",
            "recursive delete of drive root",
        ]
    );
    for (pattern, _) in &rules {
        Regex::new(&format!("(?i){pattern}")).expect("hardline pattern compiles");
    }
}

#[test]
fn win_cmdpos_wraps_cmdpos_with_launcher() {
    let win = win_cmdpos(CMDPOS);
    assert!(win.contains(CMDPOS));
    assert!(win.contains("(?:powershell|pwsh|cmd)"));
    // -File runs a script path, never inline code: no -File skip in the body.
    assert!(!win.contains("-File"));
}

// ── rule matching with the simple anchor ──────────────────────────────

#[test]
fn power_off_and_wipe_match_but_longer_names_do_not() {
    let rules = windows_hardline_patterns(CMDPOS);
    assert!(any_rule_matches(&rules, "Stop-Computer").is_some());
    assert!(any_rule_matches(&rules, "pwsh -c \"Get-Date; Stop-Computer\"").is_some());
    assert!(any_rule_matches(&rules, "Clear-Disk -Number 0 -RemoveData").is_some());
    assert!(any_rule_matches(&rules, "Format-Volume -DriveLetter D").is_some());
    // A cmdlet-looking prefix of a longer name is another command.
    assert!(any_rule_matches(&rules, "Clear-Disk-Report -Path out.txt").is_none());
    assert!(any_rule_matches(&rules, "Stop-Computer.ps1").is_none());
}

#[test]
fn drive_root_deletes_match_but_subdirectories_do_not() {
    let rules = windows_hardline_patterns(CMDPOS);
    assert!(any_rule_matches(&rules, "rm -rf C:/").is_some());
    assert!(any_rule_matches(&rules, "Remove-Item -Recurse C:\\").is_some());
    assert!(any_rule_matches(&rules, "rd /s /q C:\\").is_some());
    assert!(any_rule_matches(&rules, "rm -rf C:/build").is_none());
    assert!(any_rule_matches(&rules, "rm -rf C:/Users").is_none());
}

#[test]
fn narrowing_include_vetoes_the_drive_root_rule() {
    let rules = windows_hardline_patterns(CMDPOS);
    assert!(
        any_rule_matches(&rules, "Remove-Item -Recurse C:\\ -Include *.tmp").is_none()
    );
    // `*` matches everything, so the veto does not apply.
    assert!(
        any_rule_matches(&rules, "Remove-Item C:\\* -Recurse -Include *").is_some()
    );
}
