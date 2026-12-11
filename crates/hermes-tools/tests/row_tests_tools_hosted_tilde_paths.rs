//! Row parity for `tests.tools.test_hosted_tilde_paths` @ a6d60ed (304 lines).
//!
//! Upstream cases (via `terminal_backends/conformance` + `workspace_paths`):
//! a hosted `~` names the sandbox backend's declared home, never this
//! host's HOME; with no declared home a `~` path is refused before anything
//! is sent; `~user` is refused without consulting the host passwd database;
//! a recorded `~` session cwd anchors under the declared home (or anchors
//! nothing when the sandbox declared none); a local recorded `~` cwd still
//! expands to the profile home.
//!
//! Seams with no Rust production surface in this crate (not asserted here):
//! the recording-sandbox provider/contract harness (`call_tool` dispatch,
//! `write_file`/`read_file`/`search_files`/`patch` hosted tool bodies),
//! V4A patch-header `~` rewriting (`ShellFileOperations.patch_v4a` — no
//! `file_operations` module exists here), terminal task-override plumbing,
//! and the protected-instruction host-watch (`c._watch_host`).
//! What IS asserted is the real seam every one of those paths funnels
//! through: [`WorkspaceContext`](hermes_tools::workspace_paths::WorkspaceContext)
//! tilde expansion and workspace-root anchoring.

use std::path::PathBuf;

use hermes_tools::workspace_paths::{HostedScope, PathResolutionError, WorkspaceContext};

const SANDBOX_HOME: &str = "/home/tenant-sandbox";
const HOST_HOME: &str = "/home/host-operator";

fn hosted(home: Option<&str>) -> WorkspaceContext {
    let mut ctx = WorkspaceContext::new(PathBuf::from("/tmp/host-cwd"));
    // A hostile profile home: any leak of it into a hosted result fails the test.
    ctx.profile_home = Some(PathBuf::from(HOST_HOME));
    ctx.hosted = Some(HostedScope {
        sandbox_home: home.map(str::to_string),
    });
    ctx
}

fn local() -> WorkspaceContext {
    let mut ctx = WorkspaceContext::new(PathBuf::from("/tmp/host-cwd"));
    ctx.profile_home = Some(PathBuf::from(HOST_HOME));
    ctx
}

#[test]
fn hosted_tilde_names_the_sandbox_home_never_the_host_home() {
    let ctx = hosted(Some(SANDBOX_HOME));
    assert_eq!(
        ctx.expand_tilde("~/notes.txt", "t").unwrap(),
        format!("{SANDBOX_HOME}/notes.txt")
    );
    assert_eq!(ctx.expand_tilde("~", "t").unwrap(), SANDBOX_HOME);
    for expanded in [
        ctx.expand_tilde("~/notes.txt", "t").unwrap(),
        ctx.expand_tilde("~", "t").unwrap(),
    ] {
        assert!(
            !expanded.contains(HOST_HOME),
            "host HOME leaked into hosted expansion: {expanded}"
        );
        assert!(!expanded.contains("~/"));
    }
}

#[test]
fn hosted_non_tilde_paths_pass_through_untouched() {
    let ctx = hosted(Some(SANDBOX_HOME));
    assert_eq!(ctx.expand_tilde("rel/notes.txt", "t").unwrap(), "rel/notes.txt");
    assert_eq!(ctx.expand_tilde("/abs/x.txt", "t").unwrap(), "/abs/x.txt");
    assert_eq!(ctx.expand_tilde("", "t").unwrap(), "");
}

#[test]
fn hosted_tilde_with_no_declared_home_is_refused() {
    let ctx = hosted(None);
    let err = ctx.expand_tilde("~/notes.txt", "t").unwrap_err();
    assert!(
        matches!(err, PathResolutionError::SandboxNoHome { .. }),
        "wrong error: {err}"
    );
    assert!(err.to_string().contains("declared no home"), "{err}");
    assert!(!err.to_string().contains(HOST_HOME), "{err}");
}

#[test]
fn hosted_tilde_user_is_refused_without_a_host_lookup() {
    // The Rust path has no passwd-database call to consult: refusal happens
    // on the path text alone, before any host resolution.
    let ctx = hosted(Some(SANDBOX_HOME));
    for path in ["~root/notes.txt", "~other"] {
        let err = ctx.expand_tilde(path, "t").unwrap_err();
        assert!(
            matches!(err, PathResolutionError::SandboxTildeUser { .. }),
            "{path}: wrong error: {err}"
        );
        assert!(err.to_string().contains("~user"), "{path}: {err}");
    }
}

#[test]
fn hosted_recorded_tilde_cwd_anchors_under_the_declared_home() {
    let mut ctx = hosted(Some(SANDBOX_HOME));
    ctx.session_cwds.insert("t".to_string(), "~".to_string());
    assert_eq!(
        ctx.authoritative_workspace_root("t").as_deref(),
        Some(SANDBOX_HOME)
    );
    let resolved = ctx.resolve_path_for_task("sub/notes.txt", "t").unwrap();
    let text = resolved.as_text().into_owned();
    assert_eq!(text, format!("{SANDBOX_HOME}/sub/notes.txt"));
    assert!(!text.contains(HOST_HOME));
}

#[test]
fn hosted_task_override_tilde_anchors_under_the_declared_home() {
    let mut ctx = hosted(Some(SANDBOX_HOME));
    ctx.task_overrides.insert("t".to_string(), "~".to_string());
    assert_eq!(
        ctx.authoritative_workspace_root("t").as_deref(),
        Some(SANDBOX_HOME)
    );
}

#[test]
fn hosted_tilde_cwd_with_no_declared_home_anchors_nothing() {
    // Upstream: "a `~` working directory the sandbox gives no meaning to
    // anchors nothing" — the lookup fails closed, never onto the host.
    let mut ctx = hosted(None);
    ctx.session_cwds.insert("t".to_string(), "~".to_string());
    assert_eq!(ctx.authoritative_workspace_root("t"), None);
    assert!(matches!(
        ctx.resolve_base_dir("t", None).unwrap_err(),
        PathResolutionError::SandboxNoCwd
    ));
}

#[test]
fn local_tilde_still_expands_to_the_profile_home() {
    let ctx = local();
    assert_eq!(
        ctx.expand_tilde("~/notes.txt", "t").unwrap(),
        format!("{HOST_HOME}/notes.txt")
    );
    assert_eq!(ctx.expand_tilde("~", "t").unwrap(), HOST_HOME);
}
