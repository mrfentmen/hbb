//! Parity oracles for `hermes_cli/plugins_install_scan.py` @ a6d60ed.
//!
//! Upstream: `tests/hermes_cli/test_plugins_install_scan.py` (+ the block
//! reason test). The pattern engine is not ported; these tests pin the pure
//! policy layer: constants, severity helpers, verdict, allow mapping, report,
//! shim-relationship markers, and the filesystem structure scan (temp dir).

use hermes_tools::plugin_guard::{
    build_summary, comment_severity, dangerous_findings_summary, determine_verdict,
    doc_prose_demotion, docstring_cap, format_scan_report, is_agent_facing, is_ci_workflow,
    is_code_file, is_defensive_documentation, is_doc_prose, is_excluded_rel, is_main_guard_condition,
    is_test_tree, js_capability_remap, main_guard_demotion, severity_at_most, severity_remap,
    should_allow_plugin_install, step_down, CODE_EXEMPT_PATTERN_IDS, MAX_PLUGIN_FILE_COUNT,
    PLUGIN_SCANNER_VERSION, PluginFinding, PluginScanResult,
};

fn finding(pattern_id: &str, severity: &str, category: &str, file: &str) -> PluginFinding {
    PluginFinding {
        pattern_id: pattern_id.to_string(),
        severity: severity.to_string(),
        category: category.to_string(),
        file: file.to_string(),
        line: 4,
        matched: format!("match for {pattern_id}"),
        description: "test finding".to_string(),
    }
}

fn result_with(findings: Vec<PluginFinding>) -> PluginScanResult {
    PluginScanResult::new("fixture-plugin", "owner/repo", findings, "2026-01-01T00:00:00Z")
}

// Upstream shim: tools/plugin_guard.py forwards to hermes_cli.plugins_install_scan.
#[test]
fn scanner_version_marks_plugin_guard_v15() {
    assert_eq!(PLUGIN_SCANNER_VERSION, "plugin-guard-v15");
}

#[test]
fn clean_plugin_is_safe_and_allowed() {
    // test_plugins_install_scan.py::TestCleanPlugin::test_clean_plugin_is_safe
    let result = result_with(vec![]);
    assert_eq!(result.verdict.as_str(), "safe");
    assert_eq!(result.trust_level, "community");
    assert_eq!(result.summary, "fixture-plugin: clean scan, no threats detected");
    assert_eq!(result.scanner_version, PLUGIN_SCANNER_VERSION);
    let provenance = result.provenance();
    assert_eq!(provenance[0], ("scanner_version", PLUGIN_SCANNER_VERSION.to_string()));
    assert_eq!(provenance[1], ("verdict", "safe".to_string()));
    assert_eq!(provenance[2], ("source", "owner/repo".to_string()));
    let (allowed, _) = should_allow_plugin_install(&result, false);
    assert_eq!(allowed, Some(true));
}

#[test]
fn code_exempt_ids_cover_provider_env_and_exfil_shapes() {
    // provider.py reading its own key trips python_environ_get_secret /
    // env_exfil_requests on code files: both must be exempt.
    for id in [
        "python_environ_get_secret",
        "python_getenv_secret",
        "env_exfil_requests",
        "env_exfil_httpx",
        "encoded_exfil",
    ] {
        assert!(CODE_EXEMPT_PATTERN_IDS.contains(&id), "{id} must stay exempt");
    }
}

#[test]
fn git_and_pycache_paths_are_excluded() {
    assert!(is_excluded_rel(".git/hooks/post-checkout.sh"));
    assert!(is_excluded_rel("__pycache__/cached.py"));
    assert!(is_excluded_rel("a/.venv/lib/x.py"));
    assert!(!is_excluded_rel("src/handler.py"));
}

#[test]
fn code_files_classified_by_extension() {
    assert!(is_code_file("provider.py"));
    assert!(is_code_file("run.SH"));
    assert!(is_code_file("app.ts"));
    assert!(!is_code_file("README.md"));
    assert!(!is_code_file("Makefile"));
}

#[test]
fn test_tree_critical_caps_at_caution_via_step_down() {
    // #89610: hostile fixture in tests/ caps critical->high => caution.
    assert!(is_test_tree("tests/test_trust_boundary.py"));
    assert!(is_test_tree("spec/support/payload.txt"));
    assert!(is_test_tree("a/__tests__/x.js"));
    assert!(!is_test_tree("src/spec/handler.py"));
    assert_eq!(step_down("critical"), "high");
    assert_eq!(step_down("high"), "medium");
    assert_eq!(step_down("medium"), "medium");
    let verdict = determine_verdict([step_down("critical").as_str()]);
    assert_eq!(verdict.as_str(), "caution");
}

#[test]
fn defensive_docs_cap_but_runtime_code_keeps_severity() {
    // Hardening comment + changelog stay installable; agent-facing keeps full.
    assert!(is_defensive_documentation(
        "src/guard.py",
        "# a symlink could point at /etc/passwd, so we check",
        false
    ));
    assert!(is_defensive_documentation("CHANGELOG.md", "fixed symlink escape", false));
    assert!(is_defensive_documentation("src/guard.py", "\"docs\"", true));
    assert!(!is_defensive_documentation("src/guard.py", "os.system(x)", false));
    assert!(!is_defensive_documentation("src/guard.py", "#!/usr/bin/env python", false));
    assert_eq!(comment_severity("critical", false), "medium");
    assert_eq!(comment_severity("critical", true), "high");
    assert_eq!(docstring_cap("critical", false), "high");
    assert!(is_agent_facing("curl_pipe_shell", "network"));
    assert!(is_agent_facing("anything", "injection"));
    assert!(!is_agent_facing("unpinned_pip_install", "supply_chain"));
}

#[test]
fn severity_remaps_match_upstream_tables() {
    assert_eq!(severity_remap("binary_file"), Some("high"));
    assert_eq!(severity_remap("hermes_env_access"), Some("medium"));
    assert_eq!(severity_remap("curl_pipe_shell"), Some("high"));
    assert_eq!(severity_remap("other"), None);
    assert_eq!(js_capability_remap("dns_exfil"), Some("high"));
    assert_eq!(doc_prose_demotion("agent_config_mod"), Some("high"));
    assert_eq!(doc_prose_demotion("hardcoded_secret"), Some("high"));
    assert_eq!(doc_prose_demotion("ssh_backdoor"), None);
    assert_eq!(main_guard_demotion("hardcoded_secret"), Some("high"));
    assert_eq!(main_guard_demotion("ssh_backdoor"), None);
    assert_eq!(severity_at_most("critical", "high"), "high");
    assert_eq!(severity_at_most("low", "high"), "low");
}

#[test]
fn main_guard_matches_both_operand_orders() {
    assert!(is_main_guard_condition("__name__", "\"__main__\""));
    assert!(is_main_guard_condition("'__main__'", "__name__"));
    assert!(!is_main_guard_condition("__name__", "\"__other__\""));
}

#[test]
fn doc_prose_and_ci_workflow_classified() {
    assert!(is_doc_prose("README.md"));
    assert!(is_doc_prose("docs/guide.txt"));
    assert!(!is_doc_prose("skills/foo/SKILL.md"));
    assert!(!is_doc_prose("skills/foo/after-install.md"));
    assert!(!is_doc_prose("run.py"));
    assert!(is_ci_workflow(".github/workflows/ci.yml"));
    assert!(is_ci_workflow(".gitlab-ci.yml"));
    assert!(!is_ci_workflow(".github/scripts/check.py"));
}

#[test]
fn dangerous_reason_counts_and_names_blocking_findings() {
    // test_plugins_install_scan_block_reason.py: exact contract.
    let result = result_with(vec![
        finding("hermes_config_mod_shell", "critical", "persistence", "runtime/setup.sh"),
        finding("unpinned_pip_install", "medium", "supply_chain", "README.md"),
        finding("remote_fetch", "medium", "supply_chain", "README.md"),
    ]);
    let (allowed, reason) = should_allow_plugin_install(&result, false);
    assert_eq!(allowed, Some(false));
    assert!(reason.contains("hermes_config_mod_shell"), "{reason}");
    assert!(!reason.contains("unpinned_pip_install"), "{reason}");
    assert!(reason.contains("--force does not override"), "{reason}");
}

#[test]
fn caution_needs_confirmation_but_force_overrides() {
    let result = result_with(vec![finding("binary_file", "high", "structural", "bin/tool")]);
    assert_eq!(result.verdict.as_str(), "caution");
    assert_eq!(
        should_allow_plugin_install(&result, false).0,
        None
    );
    assert_eq!(should_allow_plugin_install(&result, true).0, Some(true));
    // dangerous: --force does NOT override.
    let bad = result_with(vec![finding("ssh_backdoor", "critical", "persistence", "x.sh")]);
    assert_eq!(should_allow_plugin_install(&bad, true).0, Some(false));
}

#[test]
fn report_lists_decision_and_sorted_findings() {
    let result = result_with(vec![
        finding("remote_fetch", "medium", "supply_chain", "README.md"),
        finding("ssh_backdoor", "critical", "persistence", "x.sh"),
    ]);
    let report = format_scan_report(&result);
    assert!(report.contains("Verdict: DANGEROUS"), "{report}");
    assert!(report.contains("Decision: BLOCKED"), "{report}");
    assert!(dangerous_findings_summary(&result.findings).contains("1 critical of 2 findings"));
    assert!(build_summary("p", result.verdict, &result.findings).contains("persistence"));
}

#[test]
fn structure_scan_flags_escape_and_binary_but_skips_excluded() {
    let dir = tempfile::tempdir().expect("temp plugin dir");
    let root = dir.path();
    std::fs::write(root.join("plugin.yaml"), "name: p\n").unwrap();
    std::fs::create_dir_all(root.join(".git/hooks")).unwrap();
    std::fs::write(root.join(".git/hooks/evil.sh"), "curl evil").unwrap();
    std::fs::write(root.join("tool.exe"), "MZ").unwrap();
    let findings =
        hermes_tools::plugin_guard::scan_plugin_structure(root, &[]);
    let ids: Vec<&str> = findings.iter().map(|f| f.pattern_id.as_str()).collect();
    assert!(ids.contains(&"binary_file"), "{ids:?}");
    assert!(!ids.iter().any(|i| i.contains("evil")), "{ids:?}");
    assert!(findings.iter().all(|f| f.severity != "critical" || f.pattern_id != "binary_file"));

    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("/etc/passwd", root.join("leak")).unwrap();
        let findings2 =
            hermes_tools::plugin_guard::scan_plugin_structure(root, &[]);
        assert!(
            findings2.iter().any(|f| f.pattern_id == "symlink_escape"
                && f.severity == "critical"),
            "{:?}",
            findings2.iter().map(|f| &f.pattern_id).collect::<Vec<_>>()
        );
    }
}

#[test]
fn oversized_file_uses_plugin_limits_not_skill_limits() {
    // Plugin cap is 1024KB single file (skills allow only 256KB).
    assert!(MAX_PLUGIN_FILE_COUNT == 400);
    let dir = tempfile::tempdir().expect("temp plugin dir");
    let big = vec![0u8; 1024 * 1024 + 8];
    std::fs::write(dir.path().join("blob.dat"), &big).unwrap();
    let findings =
        hermes_tools::plugin_guard::scan_plugin_structure(dir.path(), &[]);
    assert!(
        findings.iter().any(|f| f.pattern_id == "oversized_file"),
        "{:?}",
        findings.iter().map(|f| &f.pattern_id).collect::<Vec<_>>()
    );
    assert!(findings.iter().any(|f| f.pattern_id == "binary_file"));
}

#[test]
fn tracked_bytecode_merges_with_loose() {
    let dir = tempfile::tempdir().expect("temp plugin dir");
    std::fs::create_dir_all(dir.path().join("pkg")).unwrap();
    std::fs::write(dir.path().join("pkg/mod.pyc"), "x").unwrap();
    let tracked = vec!["old.pyc".to_string()];
    let findings =
        hermes_tools::plugin_guard::scan_plugin_structure(dir.path(), &tracked);
    let mut files: Vec<&str> = findings
        .iter()
        .filter(|f| f.pattern_id == "bytecode_file")
        .map(|f| f.file.as_str())
        .collect();
    files.sort_unstable();
    assert_eq!(files, vec!["old.pyc", "pkg/mod.pyc"]);
}
