//! Parity tests for tools/approval_context.py @ a6d60ed.
//!
//! Oracle: the generated forwarding shim, whose contract is fixed by
//! scripts/move/generate_shims.py and tests/scripts/test_generate_shims.py.

use hermes_tools::approval_context as shim;

/// The old name reaches only its moved module; the generated header names both.
#[test]
fn forwards_only_the_owned_old_path() {
    assert_eq!(shim::OLD_MODULE, "tools.approval_context");
    assert_eq!(shim::NEW_MODULE, "approval.context");
    assert_eq!(shim::MOVE_DOCSTRING, "``tools.approval_context`` moved to ``approval.context``.");
    assert_eq!(shim::forward_target(shim::OLD_MODULE), Some("approval.context"));
    assert_eq!(shim::forward_target(shim::NEW_MODULE), None);
    assert_eq!(shim::forward_target("tools.approval"), None);
    assert_eq!(shim::COMPAT_PACKAGE, "hermes_agent");
    assert_eq!(shim::BOOTSTRAP_MODULE, "hermes_bootstrap");
    assert_eq!(shim::ROOT_PARENT_DEPTH, 1);
}

/// A plain import on a healthy tree stays light: no path or bootstrap work.
#[test]
fn plain_import_forwards_without_bootstrap() {
    assert_eq!(
        shim::forward_plan(false, false, true, true),
        shim::ForwardPlan {
            insert_repo_root: false,
            drop_shim_dir_from_sys_path: false,
            retry_after_bootstrap: false,
            run_target_as_main: false,
            bind_old_module_name: true,
            copy_target_names: true,
        }
    );
}

/// Missing hermes_agent (old virtualenv) puts the checkout root first.
#[test]
fn missing_compat_package_inserts_repo_root() {
    let plan = shim::forward_plan(false, false, false, true);
    assert!(plan.insert_repo_root);
    assert!(!plan.retry_after_bootstrap);
    assert!(plan.copy_target_names);
}

/// An entry launch repairs a torn update once, then forwards again.
#[test]
fn dash_m_launcher_retries_without_running_main() {
    let plan = shim::forward_plan(false, true, true, false);
    assert!(plan.insert_repo_root);
    assert!(plan.retry_after_bootstrap);
    assert!(!plan.run_target_as_main);
    assert!(plan.bind_old_module_name);
    assert!(plan.copy_target_names);
}

/// Running the shim as a script runs the moved module main block.
#[test]
fn script_launch_runs_moved_main() {
    let plan = shim::forward_plan(true, false, true, true);
    assert!(plan.insert_repo_root);
    assert!(plan.run_target_as_main);
    assert!(plan.drop_shim_dir_from_sys_path);
    assert!(!plan.bind_old_module_name);
    assert!(!plan.copy_target_names);
}

/// The shim folder is dropped only when it is actually sys.path[0].
#[test]
fn script_launch_keeps_unrelated_sys_path_zero() {
    let plan = shim::forward_plan(true, true, true, false);
    assert!(plan.insert_repo_root);
    assert!(plan.retry_after_bootstrap);
    assert!(!plan.drop_shim_dir_from_sys_path);
    assert!(plan.run_target_as_main);
}

/// A by-path load carries the moved names except the eight identity keys.
#[test]
fn identity_keys_are_not_copied_from_the_target() {
    for key in shim::IDENTITY_KEYS {
        assert!(shim::is_identity_key(key), "{key}");
    }
    assert_eq!(shim::IDENTITY_KEYS.len(), 8);
    assert!(!shim::is_identity_key("__doc__"));
    assert!(!shim::is_identity_key("get_current_session_key"));
    assert!(!shim::is_identity_key("format_approval_window"));
}

/// A failed plain import propagates; an entry launch is the only retry path.
#[test]
fn only_entry_launches_retry_after_forward_failure() {
    assert!(!shim::forward_plan(false, false, true, false).retry_after_bootstrap);
    assert!(!shim::forward_plan(false, false, false, false).retry_after_bootstrap);
    assert!(shim::forward_plan(false, true, true, false).retry_after_bootstrap);
    assert!(shim::forward_plan(true, false, true, false).retry_after_bootstrap);
    assert!(shim::forward_plan(true, true, true, false).retry_after_bootstrap);
}
