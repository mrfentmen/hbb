//! Parity oracles for `terminal_backends.workspace_paths` @ a6d60ed.
//!
//! Mirrors `tests/tools/test_file_tools_cwd_resolution.py`,
//! `tests/tools/test_resolve_path.py`, the path-resolution rows of
//! `tests/tools/test_ssh_remote_cwd.py`, and the tilde rows of
//! `tests/tools/test_file_tools_tilde_profile.py` and
//! `tests/tools/test_hosted_tilde_paths.py`.
//!
//! Context objects carry the values the Python module reads from runtime
//! globals (session cwd store, terminal config, hosted scope, SSH home).
//! Checks deferred to CI — agent execution disabled (RULES §0.1).

use hermes_tools::workspace_paths::{
    normalize_posix, ssh_path_escapes_home, Backend, HostedScope, PathResolutionError,
    ResolvedPath, WorkspaceContext,
};
use std::path::{Path, PathBuf};

fn canonical(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).expect("canonical temp path")
}

fn make_dir(path: &Path) -> PathBuf {
    std::fs::create_dir_all(path).expect("create dir");
    canonical(path)
}

#[test]
fn relative_terminal_cwd_anchors_absolutely_not_to_process_cwd() {
    let dir = tempfile::tempdir().unwrap();
    let decoy = make_dir(&dir.path().join("decoy"));
    let mut context = WorkspaceContext::new(decoy.clone());
    context.terminal_cwd = Some(".".into());

    let resolved = context
        .resolve_path_for_task("target.py", "default")
        .unwrap();

    // '.' is never treated as a live anchor: the process cwd is absolutized.
    assert_eq!(resolved, ResolvedPath::Host(decoy.join("target.py")));
}

#[test]
fn recorded_session_cwd_beats_relative_terminal_cwd() {
    let dir = tempfile::tempdir().unwrap();
    let process_cwd = make_dir(&dir.path().join("main"));
    let workspace = make_dir(&dir.path().join("worktree"));
    let mut context = WorkspaceContext::new(process_cwd);
    context.terminal_cwd = Some(".".into());
    context
        .session_cwds
        .insert("default".into(), workspace.to_string_lossy().into_owned());

    let resolved = context
        .resolve_path_for_task("target.py", "default")
        .unwrap();

    assert_eq!(resolved, ResolvedPath::Host(workspace.join("target.py")));
}

#[test]
fn absolute_terminal_cwd_is_the_base() {
    let dir = tempfile::tempdir().unwrap();
    let process_cwd = make_dir(&dir.path().join("main"));
    let workspace = make_dir(&dir.path().join("workspace"));
    let mut context = WorkspaceContext::new(process_cwd);
    context.terminal_cwd = Some(workspace.to_string_lossy().into_owned());

    let resolved = context
        .resolve_path_for_task("target.py", "default")
        .unwrap();

    assert_eq!(resolved, ResolvedPath::Host(workspace.join("target.py")));
}

#[test]
fn no_terminal_cwd_falls_back_to_absolute_process_cwd() {
    let dir = tempfile::tempdir().unwrap();
    let process_cwd = make_dir(&dir.path().join("decoy"));
    let context = WorkspaceContext::new(process_cwd.clone());

    let resolved = context
        .resolve_path_for_task("target.py", "default")
        .unwrap();

    assert_eq!(resolved, ResolvedPath::Host(process_cwd.join("target.py")));
}

#[test]
fn unregistered_session_does_not_inherit_another_sessions_cwd() {
    let dir = tempfile::tempdir().unwrap();
    let process_cwd = make_dir(dir.path());
    let wt_a = make_dir(&dir.path().join("wt_a"));
    let wt_b = make_dir(&dir.path().join("wt_b"));
    let mut context = WorkspaceContext::new(process_cwd.clone());
    context
        .task_overrides
        .insert("sess-a".into(), wt_a.to_string_lossy().into_owned());
    context
        .task_overrides
        .insert("sess-b".into(), wt_b.to_string_lossy().into_owned());

    let resolved = context
        .resolve_path_for_task("target.py", "sess-c")
        .unwrap();

    assert_eq!(resolved, ResolvedPath::Host(process_cwd.join("target.py")));
    let text = resolved.as_text();
    let a = wt_a.to_string_lossy().into_owned();
    let b = wt_b.to_string_lossy().into_owned();
    assert!(!text.starts_with(a.as_str()));
    assert!(!text.starts_with(b.as_str()));
}

#[test]
fn container_normalization_uses_posix_syntax_without_host_deref() {
    assert_eq!(
        normalize_posix("/workspace/projects/foo/../bar"),
        "/workspace/projects/bar"
    );
    assert_eq!(normalize_posix(""), ".");
    assert_eq!(normalize_posix("a/../../b"), "../b");
}

#[cfg(unix)]
#[test]
fn container_absolute_input_does_not_follow_host_symlink() {
    let dir = tempfile::tempdir().unwrap();
    let process_cwd = make_dir(dir.path());
    let host_project = make_dir(&dir.path().join("host-project"));
    let link = dir.path().join("workspace-projects");
    std::os::unix::fs::symlink(&host_project, &link).unwrap();
    let mut context = WorkspaceContext::new(process_cwd);
    context.backend = Backend::container("docker");
    context.container_default_cwd = Some("/root".into());

    let input = link
        .join("oilsands-sim/README.md")
        .to_string_lossy()
        .into_owned();
    let resolved = context.resolve_path_for_task(&input, "default").unwrap();

    assert_eq!(resolved, ResolvedPath::Remote(normalize_posix(&input)));
    assert_ne!(
        resolved.as_text(),
        host_project
            .join("oilsands-sim/README.md")
            .to_string_lossy()
    );
}

#[cfg(unix)]
#[test]
fn container_relative_path_keeps_recorded_cwd_symlink() {
    let dir = tempfile::tempdir().unwrap();
    let process_cwd = make_dir(dir.path());
    let host_project = make_dir(&dir.path().join("host-project"));
    let link = dir.path().join("workspace-projects");
    std::os::unix::fs::symlink(&host_project, &link).unwrap();
    let mut context = WorkspaceContext::new(process_cwd);
    context.backend = Backend::container("docker");
    context
        .session_cwds
        .insert("default".into(), link.to_string_lossy().into_owned());

    let resolved = context
        .resolve_path_for_task("oilsands-sim/README.md", "default")
        .unwrap();

    let expected = link
        .join("oilsands-sim/README.md")
        .to_string_lossy()
        .into_owned();
    assert_eq!(resolved, ResolvedPath::Remote(normalize_posix(&expected)));
}

#[test]
fn container_relative_path_without_recorded_cwd_uses_backend_cwd() {
    let dir = tempfile::tempdir().unwrap();
    let process_cwd = make_dir(&dir.path().join("decoy"));
    let mut context = WorkspaceContext::new(process_cwd);
    context.backend = Backend::container("modal");
    context.container_default_cwd = Some("/root".into());

    let resolved = context.resolve_path_for_task("notes/todo.md", "b").unwrap();

    assert_eq!(resolved, ResolvedPath::Remote("/root/notes/todo.md".into()));
}

#[test]
fn container_backend_classification_uses_hosted_scope() {
    let context = WorkspaceContext::new(PathBuf::from("/tmp"));
    assert_eq!(context.container_backend_for_task("t"), None);
    let mut context = context;
    context.backend = Backend::container("daytona");
    assert_eq!(context.container_backend_for_task("t"), Some("daytona"));
    context.backend = Backend::local();
    context.hosted = Some(HostedScope::default());
    assert_eq!(context.container_backend_for_task("t"), Some("local"));
}

#[test]
fn warning_fires_when_relative_path_escapes_workspace() {
    let dir = tempfile::tempdir().unwrap();
    let process_cwd = make_dir(dir.path());
    let workspace = make_dir(&dir.path().join("workspace"));
    let decoy = make_dir(&dir.path().join("decoy"));
    let mut context = WorkspaceContext::new(process_cwd);
    context
        .session_cwds
        .insert("default".into(), workspace.to_string_lossy().into_owned());

    let resolved = context
        .resolve_path_for_task("../decoy/target.py", "default")
        .unwrap();
    let warning = context
        .path_resolution_warning("../decoy/target.py", &resolved, "default")
        .unwrap();

    let decoy_text = decoy.to_string_lossy().into_owned();
    let workspace_text = workspace.to_string_lossy().into_owned();
    assert!(warning.contains(decoy_text.as_str()));
    assert!(warning.contains(workspace_text.as_str()));
}

#[test]
fn warning_fires_from_terminal_cwd_when_registry_is_empty() {
    let dir = tempfile::tempdir().unwrap();
    let process_cwd = make_dir(dir.path());
    let workspace = make_dir(&dir.path().join("workspace"));
    make_dir(&dir.path().join("decoy"));
    let mut context = WorkspaceContext::new(process_cwd);
    context.terminal_cwd = Some(workspace.to_string_lossy().into_owned());

    let escaping = "../decoy/target.py";
    let resolved = context.resolve_path_for_task(escaping, "default").unwrap();
    let warning = context
        .path_resolution_warning(escaping, &resolved, "default")
        .unwrap();

    let workspace_text = workspace.to_string_lossy().into_owned();
    assert!(warning.contains(workspace_text.as_str()));
}

#[test]
fn warning_is_none_for_absolute_or_in_workspace_paths() {
    let dir = tempfile::tempdir().unwrap();
    let process_cwd = make_dir(dir.path());
    let workspace = make_dir(&dir.path().join("workspace"));
    let mut context = WorkspaceContext::new(process_cwd);
    context
        .session_cwds
        .insert("default".into(), workspace.to_string_lossy().into_owned());

    let inside = ResolvedPath::Host(workspace.join("target.py"));
    assert!(context
        .path_resolution_warning("target.py", &inside, "default")
        .is_none());

    let absolute = workspace.join("target.py").to_string_lossy().into_owned();
    let absolute_resolved = context.resolve_path_for_task(&absolute, "default").unwrap();
    assert!(context
        .path_resolution_warning(&absolute, &absolute_resolved, "default")
        .is_none());
}

#[test]
fn container_warning_compares_in_sandbox_namespace() {
    let mut context = WorkspaceContext::new(PathBuf::from("/opt/data"));
    context.backend = Backend::container("docker");
    context.terminal_cwd = Some("/workspace".into());
    context.container_default_cwd = Some("/workspace".into());

    let inside = context.resolve_path_for_task("a.txt", "t").unwrap();
    assert!(context
        .path_resolution_warning("a.txt", &inside, "t")
        .is_none());

    let outside = ResolvedPath::Remote("/etc/passwd".into());
    let warning = context
        .path_resolution_warning("a.txt", &outside, "t")
        .unwrap();
    assert!(warning.contains("/workspace"));
    assert!(warning.contains("/etc/passwd"));
}

#[test]
fn ssh_paths_stay_in_the_remote_namespace() {
    let dir = tempfile::tempdir().unwrap();
    let mut context = WorkspaceContext::new(make_dir(dir.path()));
    context.backend = Backend::ssh();
    context.terminal_cwd = Some("~/proj".into());

    assert_eq!(
        context
            .resolve_path_for_task("x.txt", "sess")
            .unwrap()
            .as_text(),
        "~/proj/x.txt"
    );
    assert_eq!(
        context
            .resolve_path_for_task("~/y.txt", "sess")
            .unwrap()
            .as_text(),
        "~/y.txt"
    );
    assert_eq!(
        context
            .resolve_path_for_task("~bob/z.txt", "sess")
            .unwrap()
            .as_text(),
        "~bob/z.txt"
    );

    let resolved = context.resolve_path_for_task("x.txt", "sess").unwrap();
    assert!(context
        .path_resolution_warning("x.txt", &resolved, "sess")
        .is_none());
}

#[test]
fn detected_ssh_home_expands_tilde_and_guards_escape() {
    let dir = tempfile::tempdir().unwrap();
    let mut context = WorkspaceContext::new(make_dir(dir.path()));
    context.backend = Backend::ssh();
    context.terminal_cwd = Some("~/proj".into());
    context.ssh_remote_home = Some("/config".into());

    assert_eq!(
        context
            .resolve_path_for_task("x.txt", "sess")
            .unwrap()
            .as_text(),
        "/config/proj/x.txt"
    );
    assert_eq!(
        context
            .resolve_path_for_task("../../etc/cron.d/evil", "sess")
            .unwrap()
            .as_text(),
        "/etc/cron.d/evil"
    );
    assert!(ssh_path_escapes_home("~/../etc/passwd"));
    assert!(!ssh_path_escapes_home("/etc/passwd"));
}

#[test]
fn tilde_expands_against_profile_home() {
    let dir = tempfile::tempdir().unwrap();
    let home = make_dir(&dir.path().join("profile-home"));
    let mut context = WorkspaceContext::new(make_dir(dir.path()));
    context.profile_home = Some(home.clone());

    assert_eq!(context.expand_tilde("", "t").unwrap(), "");
    assert_eq!(
        context.expand_tilde("~", "t").unwrap(),
        home.to_string_lossy().into_owned()
    );
    assert_eq!(
        context.expand_tilde("~/notes.txt", "t").unwrap(),
        home.join("notes.txt").to_string_lossy().into_owned()
    );
    assert_eq!(
        context.expand_tilde("~bob/notes.txt", "t").unwrap(),
        "~bob/notes.txt"
    );
}

#[test]
fn hosted_tilde_uses_sandbox_home_and_rejects_unknown_user() {
    let dir = tempfile::tempdir().unwrap();
    let mut context = WorkspaceContext::new(make_dir(dir.path()));
    context.hosted = Some(HostedScope {
        sandbox_home: Some("/sandbox/home".into()),
    });

    assert_eq!(
        context.expand_tilde("~/notes.txt", "t").unwrap(),
        "/sandbox/home/notes.txt"
    );
    assert_eq!(context.expand_tilde("~", "t").unwrap(), "/sandbox/home");
    assert!(matches!(
        context.expand_tilde("~bob/x", "t"),
        Err(PathResolutionError::SandboxTildeUser { .. })
    ));

    context.hosted = Some(HostedScope::default());
    assert!(matches!(
        context.expand_tilde("~/x", "t"),
        Err(PathResolutionError::SandboxNoHome { .. })
    ));
}

#[cfg(unix)]
#[test]
fn entry_resolution_keeps_the_final_symlink() {
    let dir = tempfile::tempdir().unwrap();
    let process_cwd = make_dir(dir.path());
    let workspace = make_dir(&dir.path().join("workspace"));
    std::fs::create_dir_all(workspace.join("safe")).unwrap();
    let target = workspace.join("safe/base.yaml");
    std::fs::write(&target, "shared: true\n").unwrap();
    let link = workspace.join("local.yaml");
    std::os::unix::fs::symlink("safe/base.yaml", &link).unwrap();

    let mut context = WorkspaceContext::new(process_cwd);
    context
        .session_cwds
        .insert("default".into(), workspace.to_string_lossy().into_owned());

    assert_eq!(
        context
            .resolve_path_for_task("local.yaml", "default")
            .unwrap(),
        ResolvedPath::Host(target)
    );
    for spelling in ["local.yaml", "local.yaml/", "local.yaml/."] {
        assert_eq!(
            context.resolve_entry_for_task(spelling, "default").unwrap(),
            ResolvedPath::Host(link.clone()),
            "entry spelling {spelling}"
        );
    }
}
