//! Upstream oracles for the hosted-scope policy.
//!
//! Mirrors `tools/context.py` @ a6d60ed (via the
//! `tools/hosted_tool_policy.py` shim) plus its covering tests
//! `tests/tools/test_hosted_deny_by_default.py` (allowlist exactness,
//! deny-by-default, local scope untouched, every host feature off hosted /
//! on locally) and `tests/tools/test_hosted_tool_refusals.py` (refusal
//! before any host effect). No weakened assertions: exact sets, exact
//! refusal text, `KeyError` parity for unknown features.

use hermes_tools::hosted_tool_policy::{
    host_feature_enabled, host_feature_refusal, hosted_message, hosted_tool_refusal,
    require_host_feature, HostPolicyError, HOSTED_TOOL_ALLOWLIST, HOSTED_TOOLS_SUMMARY,
    HOST_FEATURES, RUNS_PROFILE_COMMANDS,
};

// Oracle: test_the_allowlist_is_exactly_the_sandbox_only_tools.
#[test]
fn allowlist_is_exactly_the_sandbox_only_tools() {
    assert_eq!(
        HOSTED_TOOL_ALLOWLIST,
        [
            "terminal",
            "process_manage",
            "execute_code",
            "read_file",
            "write_file",
            "patch",
            "search_files",
        ]
    );
    // Sorted join used by every refusal message.
    let mut sorted = HOSTED_TOOL_ALLOWLIST.to_vec();
    sorted.sort_unstable();
    assert_eq!(sorted.join(", "), HOSTED_TOOLS_SUMMARY);
    assert_eq!(
        HOSTED_TOOLS_SUMMARY,
        "execute_code, patch, process_manage, read_file, search_files, terminal, write_file"
    );
}

// Oracle: test_in_a_local_scope_the_allowlist_is_never_consulted —
// unscoped/local answers "allowed" without consulting the set.
#[test]
fn local_scope_never_refuses_and_never_consults_allowlist() {
    for tool in HOSTED_TOOL_ALLOWLIST
        .iter()
        .copied()
        .chain(["browser_exec", "memory", "brand_new_probe_tool", ""])
    {
        assert_eq!(hosted_tool_refusal(tool, false), None, "tool {tool:?}");
    }
    for feature in HOST_FEATURES {
        assert_eq!(
            host_feature_enabled(feature, false, false),
            Ok(true),
            "feature {feature:?}"
        );
        assert_eq!(
            host_feature_refusal(feature, "probe", false, false, None),
            Ok(None),
            "feature {feature:?}"
        );
    }
}

// Oracle: test_a_newly_registered_tool_is_refused_until_allowlisted.
#[test]
fn newly_registered_tool_refused_until_allowlisted() {
    let refusal = hosted_tool_refusal("brand_new_probe_tool", true).expect("refused");
    assert!(
        refusal.contains("not available to a hosted agent"),
        "{refusal}"
    );
    // A tool that joins only by editing the set: allowlisted tools run.
    for tool in HOSTED_TOOL_ALLOWLIST {
        assert_eq!(hosted_tool_refusal(tool, true), None, "tool {tool:?}");
    }
}

// Oracle: registry refusal text pins the why plus the sorted tool list.
#[test]
fn hosted_refusal_message_is_exact() {
    assert_eq!(
        hosted_tool_refusal("browser_exec", true).expect("refused"),
        "browser_exec is not available to a hosted agent: only tools that act \
         solely through the agent's sandbox are enabled. A hosted agent's tools are \
         execute_code, patch, process_manage, read_file, search_files, terminal, \
         write_file, all run in its own sandbox."
    );
    assert_eq!(
        hosted_message("memory", "only tools that act solely through the agent's sandbox are enabled"),
        hosted_tool_refusal("memory", true).expect("refused")
    );
}

// Oracle: test_every_host_feature_is_off_in_a_hosted_scope_and_on_locally.
#[test]
fn every_host_feature_off_hosted_and_on_locally() {
    for feature in HOST_FEATURES {
        assert_eq!(
            host_feature_enabled(feature, true, false),
            Ok(false),
            "feature {feature:?}"
        );
        assert_eq!(
            host_feature_enabled(feature, true, true),
            Ok(false),
            "feature {feature:?}"
        );
        assert_eq!(
            host_feature_enabled(feature, false, false),
            Ok(true),
            "feature {feature:?}"
        );
    }
    // Unknown names raise (KeyError parity): exact message, both entry points.
    assert_eq!(
        host_feature_enabled("not_a_feature", false, false)
            .expect_err("unknown must err")
            .to_string(),
        "unknown host feature 'not_a_feature'"
    );
    assert!(
        host_feature_refusal("not_a_feature", "probe", false, false, None).is_err(),
        "refusal propagates the unknown-feature error"
    );
    assert!(require_host_feature("not_a_feature", "probe", false, false, None).is_err());
}

// Oracle: host_feature_enabled run-elsewhere arm — only RUNS_PROFILE_COMMANDS
// go off while a plugin runs this profile elsewhere.
#[test]
fn run_elsewhere_disables_only_profile_command_features() {
    for feature in HOST_FEATURES {
        let enabled = host_feature_enabled(feature, false, true).expect("known");
        assert_eq!(
            enabled,
            !RUNS_PROFILE_COMMANDS.contains(&feature),
            "feature {feature:?}"
        );
    }
    assert_eq!(
        RUNS_PROFILE_COMMANDS,
        ["skill_inline_shell", "cron_scripts", "shell_hooks", "mcp_stdio"]
    );
}

// Oracle: host_feature_refusal — hosted scope gets the host-state message,
// run-elsewhere gets the elsewhere message, enabled gets None.
#[test]
fn host_feature_refusal_routes_hosted_then_elsewhere_then_allowed() {
    // Hosted: refusal names the humanized feature, ignores elsewhere text.
    assert_eq!(
        host_feature_refusal("context_files", "startup context", true, false, None)
            .expect("known"),
        Some(
            "startup context is not available to a hosted agent: it uses this host's \
             context files. A hosted agent's tools are execute_code, patch, process_manage, \
             read_file, search_files, terminal, write_file, all run in its own sandbox."
                .to_string()
        )
    );
    assert_eq!(
        host_feature_refusal(
            "mcp_stdio",
            "user server",
            true,
            true,
            Some("runs elsewhere")
        )
        .expect("known"),
        host_feature_refusal("mcp_stdio", "user server", true, false, None).expect("known"),
        "hosted wins over run-elsewhere"
    );
    // Run-elsewhere: the elsewhere message passes through verbatim.
    assert_eq!(
        host_feature_refusal(
            "mcp_stdio",
            "user server",
            false,
            true,
            Some("profile runs on host B")
        )
        .expect("known"),
        Some("profile runs on host B".to_string())
    );
    // Run-elsewhere with no message recorded falls back to the host message.
    assert_eq!(
        host_feature_refusal("shell_hooks", "hook event", false, true, None).expect("known"),
        Some(
            "hook event is not available to a hosted agent: it uses this host's \
             shell hooks. A hosted agent's tools are execute_code, patch, process_manage, \
             read_file, search_files, terminal, write_file, all run in its own sandbox."
                .to_string()
        )
    );
    // Enabled: no refusal.
    assert_eq!(
        host_feature_refusal("skills", "skill index", false, false, None).expect("known"),
        None
    );
    assert_eq!(
        host_feature_refusal("skills", "skill index", false, true, Some("elsewhere"))
            .expect("known"),
        None,
        "non-command features stay on elsewhere"
    );
}

// Oracle: require_host_feature — no-op when on, HostedToolRefused when off.
#[test]
fn require_host_feature_noop_or_refused() {
    require_host_feature("skills", "skill index", false, false, None).expect("allowed");
    let err = require_host_feature("skills", "skill index", true, false, None)
        .expect_err("hosted must refuse");
    match err {
        HostPolicyError::Refused(refused) => assert!(
            refused
                .to_string()
                .contains("not available to a hosted agent"),
            "{refused}"
        ),
        other => panic!("expected Refused, got {other:?}"),
    }
    // Unknown feature is the KeyError arm, not a refusal.
    match require_host_feature("not_a_feature", "probe", true, false, None)
        .expect_err("unknown must err")
    {
        HostPolicyError::Unknown(unknown) => assert_eq!(
            unknown.to_string(),
            "unknown host feature 'not_a_feature'"
        ),
        other => panic!("expected Unknown, got {other:?}"),
    }
}

// Oracle: deny-by-default — every non-allowlisted tool refused hosted;
// the allowlist is consulted for exactly the hosted case.
#[test]
fn deny_by_default_every_unknown_tool_refused_hosted() {
    for tool in [
        "memory",
        "session_search",
        "todo",
        "browser_exec",
        "web_extract",
        "delegate_task",
        "connectors__linear__list_issues",
        "mcp_probe_server_echo",
    ] {
        let refusal = hosted_tool_refusal(tool, true).expect("refused");
        assert!(refusal.starts_with(&format!("{tool} is not available")), "{refusal}");
        assert!(refusal.contains(HOSTED_TOOLS_SUMMARY), "{refusal}");
    }
}
