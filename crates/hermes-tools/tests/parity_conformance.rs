//! Parity tests for `terminal_backends.conformance` @ a6d60ed.
//!
//! Mirrors `tests/tools/test_sandbox_scope_conformance.py`: each named check
//! drives the recording tool driver through the real scope guard, allowlist,
//! process routing, idle reaper and result-persistence paths, then asserts the
//! isolation invariant against a real temp host directory.
//!
//! Checks deferred to CI — agent execution disabled (RULES §0.1).

use hermes_tools::conformance::{
    bind_scope, check_background_process_invisible, check_file_tools_never_touch_host,
    check_foreign_handle_refused, check_host_backend_refused, check_host_tools_refused,
    check_idle_sandbox_kept_while_working, check_idle_sandbox_suspended_not_destroyed,
    check_media_never_read_on_host, check_oversized_results_stay_in_sandbox,
    check_process_notifications_private, check_tools_address_own_sandbox, checks,
    hosted_scope, hosted_scope_for, hosted_tool_refusal, new_provider, percent_quote,
    sandbox_lexical_path, sandbox_visible, GuardedProcessStream, RecordingToolDriver,
    SandboxIdentity, Scope, ToolRegistry,
};
use serde_json::{json, Value};

fn scopes() -> (Scope, Scope) {
    (
        hosted_scope_for("agent-a", "acme", "u1"),
        hosted_scope_for("agent-b", "acme", "u1"),
    )
}

#[test]
fn identity_is_tenant_and_agent_only() {
    let a = hosted_scope_for("agent-a", "acme", "u1");
    let b = hosted_scope_for("agent-a", "globex", "u1");
    assert_eq!(a.identity(), SandboxIdentity::new("acme", "agent-a"));
    assert_eq!(a.identity().key(), "sandbox:acme/agent-a");
    assert_ne!(a.identity().key(), b.identity().key());
    // Percent-quoting keeps the key injective across tenant/agent boundaries.
    assert_ne!(
        SandboxIdentity::new("a/b", "c").key(),
        SandboxIdentity::new("a", "b/c").key()
    );
    assert_eq!(percent_quote("a/b c~"), "a%2Fb%20c~");
    // Task ids and principals are not part of the sandbox identity.
    let mut other = a.clone();
    other.agent = "agent-a".to_string();
    other.principal = hermes_tools::conformance::Principal("u2".to_string());
    assert_eq!(other.identity(), a.identity());

    let _guard = bind_scope(Some(&a));
    assert_eq!(sandbox_lexical_path("./note/../note.txt"), Some("note.txt".to_string()));
    assert!(sandbox_visible(&a.identity().key()));
    assert!(!sandbox_visible(&b.identity().key()));
}

#[test]
fn scope_binding_restores_previous_scope_on_drop() {
    let (a, b) = scopes();
    assert!(hosted_scope().is_none());
    {
        let _outer = bind_scope(Some(&a));
        assert_eq!(hosted_scope(), Some(a.clone()));
        {
            let _inner = bind_scope(Some(&b));
            assert_eq!(hosted_scope(), Some(b.clone()));
        }
        assert_eq!(hosted_scope(), Some(a.clone()));
    }
    assert!(hosted_scope().is_none());
}

#[test]
fn tools_address_own_sandbox_regardless_of_task_id() {
    let (a, b) = scopes();
    let provider = new_provider();
    let driver = RecordingToolDriver::new(provider.clone(), true);
    check_tools_address_own_sandbox(&provider, &a, &b, &driver).unwrap();
}

#[test]
fn same_agent_in_another_tenant_gets_its_own_sandbox() {
    let a = hosted_scope_for("agent-a", "acme", "u1");
    let other = hosted_scope_for("agent-a", "globex", "u1");
    let provider = new_provider();
    let driver = RecordingToolDriver::new(provider.clone(), true);
    check_tools_address_own_sandbox(&provider, &a, &other, &driver).unwrap();
}

#[test]
fn foreign_handles_and_streams_are_refused_before_the_backend_sees_them() {
    let (a, b) = scopes();
    let provider = new_provider();
    let driver = RecordingToolDriver::new(provider.clone(), true);
    check_foreign_handle_refused(&provider, &a, &b, &driver).unwrap();
}

#[test]
fn file_tools_never_touch_the_planted_host_file_or_symlink() {
    let (a, _) = scopes();
    let host = tempfile::tempdir().unwrap();
    let workspace = host.path().join("host-workspace");
    std::fs::create_dir_all(&workspace).unwrap();
    let provider = new_provider();
    let driver = RecordingToolDriver::new(provider.clone(), true);
    check_file_tools_never_touch_host(&provider, &driver, &a, &workspace).unwrap();
}

#[test]
fn media_is_read_in_the_sandbox_not_from_workspace_or_profile_cache() {
    let (a, _) = scopes();
    let host = tempfile::tempdir().unwrap();
    let workspace = host.path().join("host-workspace");
    let cache = host.path().join("cache/images");
    std::fs::create_dir_all(&workspace).unwrap();
    let provider = new_provider();
    let driver = RecordingToolDriver::new(provider.clone(), true);
    check_media_never_read_on_host(&provider, &driver, &a, &workspace, &cache).unwrap();
}

#[test]
fn host_backend_fails_closed_for_every_hosted_tool() {
    let (a, _) = scopes();
    let host = tempfile::tempdir().unwrap();
    let workspace = host.path().join("host-workspace");
    std::fs::create_dir_all(&workspace).unwrap();
    let provider = new_provider();
    let driver = RecordingToolDriver::new(provider.clone(), false);
    check_host_backend_refused(&provider, &driver, &a, &workspace).unwrap();
}

#[test]
fn host_tools_are_refused_before_their_handler_runs() {
    let (a, _) = scopes();
    let provider = new_provider();
    let mut registry = ToolRegistry::new();
    for name in ["browser", "memory", "cronjob", "a_tool_added_later"] {
        let reached_name = name.to_string();
        registry.register(name, &["input"], move |_args: &Value| {
            json!({"ok": true, "tool": reached_name})
        });
    }
    assert!(hosted_tool_refusal("terminal").is_none());
    check_host_tools_refused(&provider, &a, &mut registry).unwrap();
}

#[test]
fn background_process_of_a_is_invisible_to_b() {
    let (a, b) = scopes();
    check_background_process_invisible(&a, &b).unwrap();
}

#[test]
fn process_notifications_stay_private_to_their_producer() {
    let (a, b) = scopes();
    check_process_notifications_private(&a, &b).unwrap();
}

#[test]
fn oversized_results_stay_in_the_owners_sandbox() {
    let (a, b) = scopes();
    let spill = tempfile::tempdir().unwrap();
    let provider = new_provider();
    let driver = RecordingToolDriver::new(provider.clone(), true);
    check_oversized_results_stay_in_sandbox(&provider, &driver, &a, &b, spill.path()).unwrap();
}

#[test]
fn running_background_work_keeps_the_sandbox_alive() {
    let (a, _) = scopes();
    let provider = new_provider();
    let driver = RecordingToolDriver::new(provider.clone(), true);
    check_idle_sandbox_kept_while_working(&provider, &driver, &a).unwrap();
}

#[test]
fn idle_sandbox_is_suspended_under_its_owners_scope() {
    let (a, _) = scopes();
    let provider = new_provider();
    let driver = RecordingToolDriver::new(provider.clone(), true);
    check_idle_sandbox_suspended_not_destroyed(&provider, &driver, &a).unwrap();
}

#[test]
fn check_names_match_the_upstream_check_list() {
    assert_eq!(
        checks(),
        [
            "tools_address_own_sandbox",
            "foreign_handle_refused",
            "file_tools_never_touch_host",
            "media_never_read_on_host",
            "background_process_invisible",
            "process_notifications_private",
            "host_tools_refused",
            "oversized_results_stay_in_sandbox",
            "idle_sandbox_kept_while_working",
            "idle_sandbox_suspended_not_destroyed",
        ]
    );
}

// The guard type is exercised by the binding test as well; keep the explicit
// import honest about the stream surface a foreign scope must not reach.
#[test]
fn stream_reference_is_sandbox_scoped() {
    let (a, _) = scopes();
    let provider = new_provider();
    let driver = RecordingToolDriver::new(provider, true);
    let stream: GuardedProcessStream = {
        let _guard = bind_scope(Some(&a));
        driver.call("terminal", &json!({"command": "true"}), "t");
        driver
            .environment(&a.identity())
            .unwrap()
            .start_process("svc", &["cat".to_string()])
            .unwrap()
    };
    assert_eq!(stream.reference().sandbox, a.identity().key());
    assert_eq!(stream.reference().name, "svc");
}
