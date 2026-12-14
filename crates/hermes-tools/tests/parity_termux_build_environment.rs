//! Parity oracles for `scripts/termux/build_environment.py` @ a6d60ed.
//!
//! Upstream has no direct unit test for this module; its observable contract
//! is the phase dispatch (`prepare-tools` / `assemble` / `application`), the
//! `<root>/tools` links plus `linux-arm64-bionic` tool records, the
//! `utf-8-sig` requirements read feeding `build_requirements_environment`
//! with `offline/sealed/explicit`, and the staged-manager child argv. The
//! assembled-payload invariants live in
//! `tests/scripts/test_termux_agent_assembly.py` (fixed `linux-arm64-bionic`
//! target, `HERMES_RUNTIME_DIR` pointing at the tools store). Child-process
//! runs are deferred to CI (agent execution disabled): the runner is pinned
//! here by its empty-argv and failure-prefix behavior only.

use std::path::{Path, PathBuf};

use hermes_tools::termux_build_environment::{
    app_lock_path, application_argv, application_plan, manager_project_dir, parse_phase,
    plan_tool_links, pm_runtime_dir, prepare_tool_links, read_requirements_file,
    parse_requirements_text, resolve_operation, runtime_env_pair, stage_plan, tools_dir,
    tool_records, venv_dir, wheelhouse_dir, BuildEnvironmentArgError, Operation, Phase,
    RunError, TARGET_TRIPLE, TOOL_NAMES,
};

#[test]
fn phases_parse_and_render_with_upstream_spellings() {
    assert_eq!(parse_phase("prepare-tools"), Some(Phase::PrepareTools));
    assert_eq!(parse_phase("assemble"), Some(Phase::Assemble));
    assert_eq!(parse_phase("application"), Some(Phase::Application));
    assert_eq!(parse_phase("build"), None);
    assert_eq!(Phase::PrepareTools.as_str(), "prepare-tools");
    assert_eq!(Phase::Assemble.to_string(), "assemble");
    assert_eq!(Phase::Application.to_string(), "application");
}

#[test]
fn layout_paths_match_upstream_roots() {
    let root = Path::new("/tmp/be-root");
    assert_eq!(tools_dir(root), Path::new("/tmp/be-root/tools"));
    assert_eq!(venv_dir(root), Path::new("/tmp/be-root/venv"));
    assert_eq!(wheelhouse_dir(root), Path::new("/tmp/be-root/wheelhouse"));
    assert_eq!(app_lock_path(root), Path::new("/tmp/be-root/app/uv.lock"));
    assert_eq!(pm_runtime_dir(root), Path::new("/tmp/be-root/pm-runtime"));
    assert_eq!(
        manager_project_dir(root),
        Path::new("/tmp/be-root/app/pm")
    );
}

#[test]
fn runtime_env_points_at_tools_store() {
    let root = Path::new("/tmp/be-root");
    assert_eq!(
        runtime_env_pair(root),
        (
            "HERMES_RUNTIME_DIR".to_string(),
            "/tmp/be-root/tools".to_string()
        )
    );
}

#[test]
fn tool_names_and_target_match_record_tools_call() {
    // build_environment.py:24: record_tools(..., "linux-arm64-bionic",
    // {python, uv}); test_termux_agent_assembly.py:9 pins the same target.
    assert_eq!(TOOL_NAMES, ["python", "uv"]);
    assert_eq!(TARGET_TRIPLE, "linux-arm64-bionic");
    assert_eq!(
        tool_records(),
        [
            ("python".to_string(), "python".to_string()),
            ("uv".to_string(), "uv".to_string()),
        ]
    );
}

#[test]
fn identical_entry_and_source_skips_the_link() {
    // prepare_tools skips when entry.absolute() == (source/name).absolute().
    let store = PathBuf::from("/tmp/be-same/tools");
    let same = plan_tool_links(&store, Path::new("/tmp/be-same"));
    assert!(same.is_empty());
}

#[test]
fn distinct_source_plans_both_links() {
    let links = plan_tool_links(Path::new("/src/tools"), Path::new("/root"));
    assert_eq!(links.len(), 2);
    assert_eq!(links[0].entry, Path::new("/root/tools/python"));
    assert_eq!(links[0].target, Path::new("/src/tools/python"));
    assert_eq!(links[1].entry, Path::new("/root/tools/uv"));
    assert_eq!(links[1].target, Path::new("/src/tools/uv"));
}

#[test]
fn prepare_tool_links_creates_store_and_symlinks() {
    let dir = tempfile::tempdir().expect("tempdir");
    let source = dir.path().join("source");
    let root = dir.path().join("root");
    for name in ["python", "uv"] {
        let stalk = source.join(name).join("bin");
        std::fs::create_dir_all(&stalk).expect("source tool dir");
    }
    let linked = prepare_tool_links(&source, &root).expect("prepare");
    assert_eq!(linked.len(), 2);
    assert!(tools_dir(&root).is_dir());
    for name in ["python", "uv"] {
        let entry = tools_dir(&root).join(name);
        let target = std::fs::read_link(&entry).expect("symlink");
        assert_eq!(target, source.join(name));
    }
}

#[test]
fn requirements_text_strips_bom_and_splits_lines() {
    // application(): requirements.read_text(encoding="utf-8-sig").splitlines().
    assert_eq!(
        parse_requirements_text("\u{FEFF}alpha\nbeta\r\n\ngamma\n"),
        vec![
            "alpha".to_string(),
            "beta".to_string(),
            "".to_string(),
            "gamma".to_string(),
        ]
    );
    assert_eq!(
        parse_requirements_text("plain\nlines\n"),
        vec!["plain".to_string(), "lines".to_string()]
    );
}

#[test]
fn requirements_file_read_matches_application_read() {
    let dir = tempfile::tempdir().expect("tempdir");
    let file = dir.path().join("requirements.txt");
    std::fs::write(&file, "\u{FEFF}requests==2.31\nuv==0.4\n").expect("write");
    assert_eq!(
        read_requirements_file(&file).expect("read"),
        vec!["requests==2.31".to_string(), "uv==0.4".to_string()]
    );
}

#[test]
fn application_plan_carries_exact_upstream_kwargs() {
    let root = Path::new("/tmp/be-root");
    let plan = application_plan(root, vec!["a==1".to_string()]);
    assert_eq!(plan.requirements, vec!["a==1".to_string()]);
    assert_eq!(plan.out, Path::new("/tmp/be-root/venv"));
    assert_eq!(plan.wheelhouse, Path::new("/tmp/be-root/wheelhouse"));
    assert_eq!(plan.lock, Path::new("/tmp/be-root/app/uv.lock"));
    assert!(plan.offline && plan.sealed && plan.explicit);
}

#[test]
fn stage_plan_carries_exact_upstream_kwargs() {
    let root = Path::new("/tmp/be-root");
    let plan = stage_plan(root);
    assert_eq!(plan.destination, Path::new("/tmp/be-root/pm-runtime"));
    assert_eq!(plan.project, Path::new("/tmp/be-root/app/pm"));
    assert_eq!(plan.wheelhouse, Path::new("/tmp/be-root/wheelhouse"));
    assert!(plan.offline);
}

#[test]
fn assemble_child_argv_matches_subprocess_run_vector() {
    // assemble(): [manager, -I, -B, __file__, application, --root,
    // --requirements, --python] with check=True.
    let argv = application_argv(
        Path::new("/r/pm-runtime/bin/pm"),
        Path::new("/repo/scripts/termux/build_environment.py"),
        Path::new("/r"),
        Path::new("/r/requirements.txt"),
        Path::new("/r/tools/python"),
    );
    let expected: Vec<String> = [
        "/r/pm-runtime/bin/pm",
        "-I",
        "-B",
        "/repo/scripts/termux/build_environment.py",
        "application",
        "--root",
        "/r",
        "--requirements",
        "/r/requirements.txt",
        "--python",
        "/r/tools/python",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    assert_eq!(argv, expected);
}

#[test]
fn dispatch_mirrors_main_parser_errors() {
    // prepare-tools without --source-tools.
    assert_eq!(
        resolve_operation(Phase::PrepareTools, None, None, None),
        Err(BuildEnvironmentArgError::MissingSourceTools)
    );
    assert_eq!(
        resolve_operation(
            Phase::PrepareTools,
            Some(PathBuf::from("/s")),
            None,
            None
        ),
        Ok(Operation::PrepareTools {
            source_tools: PathBuf::from("/s"),
        })
    );
    // assemble/application without --requirements and --python.
    assert_eq!(
        resolve_operation(Phase::Assemble, None, None, None),
        Err(BuildEnvironmentArgError::MissingRequirementsOrPython)
    );
    assert_eq!(
        resolve_operation(
            Phase::Assemble,
            None,
            Some(PathBuf::from("/r/req.txt")),
            None
        ),
        Err(BuildEnvironmentArgError::MissingRequirementsOrPython)
    );
    assert_eq!(
        resolve_operation(
            Phase::Assemble,
            None,
            Some(PathBuf::from("/r/req.txt")),
            Some(PathBuf::from("/r/tools/python"))
        ),
        Ok(Operation::Assemble {
            requirements: PathBuf::from("/r/req.txt"),
            python: PathBuf::from("/r/tools/python"),
        })
    );
    assert_eq!(
        resolve_operation(
            Phase::Application,
            None,
            Some(PathBuf::from("/r/req.txt")),
            Some(PathBuf::from("/r/tools/python"))
        ),
        Ok(Operation::Application {
            requirements: PathBuf::from("/r/req.txt"),
            python: PathBuf::from("/r/tools/python"),
        })
    );
    // Error text matches the parser.error strings.
    assert_eq!(
        BuildEnvironmentArgError::MissingSourceTools.to_string(),
        "prepare-tools requires --source-tools"
    );
    assert_eq!(
        BuildEnvironmentArgError::MissingRequirementsOrPython.to_string(),
        "environment assembly requires --requirements and --python"
    );
    assert!(
        BuildEnvironmentArgError::UnknownPhase("x".to_string())
            .to_string()
            .contains('x')
    );
    fn assert_std_error<E: std::error::Error>(_: &E) {}
    assert_std_error(&BuildEnvironmentArgError::MissingSourceTools);
}

#[test]
fn runner_rejects_empty_argv_without_spawning() {
    let err = hermes_tools::termux_build_environment::run_argv(&[])
        .expect_err("empty argv fails");
    assert_eq!(
        err,
        RunError::Spawn("termux build-environment: empty command".to_string())
    );
    assert!(err.to_string().contains("termux build-environment"));
    fn assert_std_error<E: std::error::Error>(_: &E) {}
    assert_std_error(&err);
}
