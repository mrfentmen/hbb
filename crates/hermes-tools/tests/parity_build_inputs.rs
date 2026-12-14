//! Parity oracles for `scripts/build/inputs.py` @ a6d60ed.
//!
//! Upstream oracles: `tests/scripts/test_agent_build.py` (`dependency_site`
//! cases, the `inputs_fixture` contained layout), `tests/scripts/
//! test_bundle_payload.py` (`project_entries`), and `tests/scripts/
//! test_bundle_native.py` (`AgentInputs` prepared-payload validation,
//! including the win32 contained case).

use std::collections::BTreeMap;
use std::path::PathBuf;

use hermes_tools::build_inputs::{
    dependency_site, project_entries, resource_env_var, validate_frontends, AgentInputs,
    BuildInputsError, RESOURCE_ENV,
};
use serde_json::json;

fn fixture() -> (tempfile::TempDir, AgentInputs) {
    let tmp = tempfile::tempdir().unwrap();
    let out = tmp.path().join("out");
    let src = out.join("src");
    std::fs::create_dir_all(&src).unwrap();
    let project = src.join("pyproject.toml");
    std::fs::write(&project, "[project]\nname = \"x\"\nversion = \"1\"\n").unwrap();
    let python = out.join("tools/python/bin/python3");
    std::fs::create_dir_all(python.parent().unwrap()).unwrap();
    std::fs::write(&python, "x").unwrap();
    let site = out.join("venv/lib/python3.14/site-packages");
    std::fs::create_dir_all(&site).unwrap();
    let pm = out.join("pm-runtime");
    std::fs::create_dir_all(pm.join("lib/site-packages")).unwrap();
    std::fs::write(
        pm.join("pm-runtime.json"),
        r#"{"python": "../tools/python/bin/python3", "sitePackages": "lib/site-packages"}"#,
    )
    .unwrap();
    let skills = out.join("skills");
    std::fs::create_dir_all(&skills).unwrap();
    let tui = out.join("tui");
    std::fs::create_dir_all(tui.join("dist")).unwrap();
    std::fs::write(tui.join("dist/entry.js"), "built").unwrap();
    std::fs::write(tui.join("package.json"), "{}").unwrap();
    let web = out.join("web");
    std::fs::create_dir_all(&web).unwrap();
    std::fs::write(web.join("index.html"), "built").unwrap();
    let inputs = AgentInputs {
        project,
        code: src,
        repo: "app".to_string(),
        placement: "contained".to_string(),
        target: "linux-x64".to_string(),
        python,
        site_packages: site,
        environment: out.join("venv"),
        pm_runtime: pm,
        bin_dir: "bin".to_string(),
        tools: Some(out.join("tools")),
        command_dir: None,
        resources: BTreeMap::from([("skills".to_string(), skills)]),
        frontends: BTreeMap::from([
            ("tui".to_string(), tui),
            ("web".to_string(), web),
        ]),
        r#ref: Some("fixture-revision".to_string()),
        stamp: None,
        features: None,
        env: BTreeMap::new(),
    };
    (tmp, inputs)
}

fn out_of(inputs: &AgentInputs) -> PathBuf {
    inputs.environment.parent().unwrap().to_path_buf()
}

#[test]
fn resource_env_table_matches_upstream() {
    assert_eq!(
        RESOURCE_ENV,
        [
            ("skills", "HERMES_BUNDLED_SKILLS"),
            ("optional-skills", "HERMES_OPTIONAL_SKILLS"),
            ("plugins", "HERMES_BUNDLED_PLUGINS"),
            ("locales", "HERMES_BUNDLED_LOCALES"),
            ("optional-mcps", "HERMES_OPTIONAL_MCPS"),
        ]
    );
    assert_eq!(resource_env_var("skills"), Some("HERMES_BUNDLED_SKILLS"));
    assert_eq!(resource_env_var("nope"), None);
}

#[test]
fn dependency_site_posix_strips_vendor_suffix() {
    // test_agent_build.py:394.
    let root = PathBuf::from("/tmp/payload");
    assert_eq!(
        dependency_site(&root, "3.99.1+vendor", "linux-x64"),
        root.join("lib/python3.99/site-packages")
    );
}

#[test]
fn dependency_site_win32_uses_lib_dir() {
    // test_agent_build.py:395.
    let root = PathBuf::from("/tmp/payload");
    assert_eq!(
        dependency_site(&root, "3.99.1", "win32-arm64"),
        root.join("Lib/site-packages")
    );
}

#[test]
fn project_entries_reads_section_table() {
    let tmp = tempfile::tempdir().unwrap();
    let project = tmp.path().join("pyproject.toml");
    std::fs::write(
        &project,
        "[project]\nname = \"assembly-fixture\"\nversion = \"1.2.3\"\n\
         [project.scripts]\nprobe = \"entry:main\"\n",
    )
    .unwrap();
    assert_eq!(
        project_entries(&project).unwrap(),
        BTreeMap::from([("probe".to_string(), "entry:main".to_string())])
    );
}

#[test]
fn project_entries_reads_inline_table() {
    let tmp = tempfile::tempdir().unwrap();
    let project = tmp.path().join("pyproject.toml");
    std::fs::write(
        &project,
        "[project]\nname = \"x\"\nscripts = {probe = \"entry:main\", other = \"pkg.mod:func\"}\n",
    )
    .unwrap();
    assert_eq!(
        project_entries(&project).unwrap(),
        BTreeMap::from([
            ("other".to_string(), "pkg.mod:func".to_string()),
            ("probe".to_string(), "entry:main".to_string()),
        ])
    );
}

#[test]
fn project_entries_rejects_bad_name() {
    let tmp = tempfile::tempdir().unwrap();
    let project = tmp.path().join("pyproject.toml");
    std::fs::write(
        &project,
        "[project.scripts]\n\"bad name\" = \"entry:main\"\n",
    )
    .unwrap();
    let err = project_entries(&project).unwrap_err();
    assert!(matches!(err, BuildInputsError::InvalidCommandName(_)));
    assert_eq!(err.to_string(), "invalid command name: bad name");
}

#[test]
fn project_entries_rejects_bad_entry() {
    let tmp = tempfile::tempdir().unwrap();
    let project = tmp.path().join("pyproject.toml");
    std::fs::write(&project, "[project.scripts]\nprobe = \"no-colon\"\n").unwrap();
    let err = project_entries(&project).unwrap_err();
    assert!(matches!(err, BuildInputsError::InvalidScriptEntry(_)));
    assert_eq!(err.to_string(), "invalid script entry: no-colon");
}

#[test]
fn project_entries_rejects_missing_table() {
    let tmp = tempfile::tempdir().unwrap();
    let project = tmp.path().join("pyproject.toml");
    std::fs::write(&project, "[project]\nname = \"x\"\n").unwrap();
    let err = project_entries(&project).unwrap_err();
    assert!(matches!(err, BuildInputsError::MissingScripts(_)));
}

#[test]
fn from_dict_rejects_unknown_fields_sorted() {
    let (_tmp, inputs) = fixture();
    let path = |path: &std::path::Path| path.to_string_lossy().into_owned();
    let mut data = json!({
        "project": path(&inputs.project),
        "code": path(&inputs.code),
        "repo": "app",
        "placement": "contained",
        "target": "linux-x64",
        "python": path(&inputs.python),
        "site_packages": path(&inputs.site_packages),
        "environment": path(&inputs.environment),
        "pm_runtime": path(&inputs.pm_runtime),
    });
    let map = data.as_object_mut().unwrap();
    map.insert("zeta".to_string(), json!(1));
    map.insert("alpha".to_string(), json!(1));
    let err = AgentInputs::from_dict(&data).unwrap_err();
    assert_eq!(err.to_string(), "unknown agent inputs: alpha, zeta");
}

#[test]
fn from_dict_applies_defaults() {
    let (_tmp, inputs) = fixture();
    let path = |path: &std::path::Path| path.to_string_lossy().into_owned();
    let data = json!({
        "project": path(&inputs.project),
        "code": path(&inputs.code),
        "repo": "app",
        "placement": "fixed",
        "target": "darwin-arm64",
        "python": path(&inputs.python),
        "site_packages": path(&inputs.site_packages),
        "environment": path(&inputs.environment),
        "pm_runtime": path(&inputs.pm_runtime),
    });
    let parsed = AgentInputs::from_dict(&data).unwrap();
    assert_eq!(parsed.bin_dir, "bin");
    assert!(parsed.resources.is_empty());
    assert!(parsed.frontends.is_empty());
    assert!(parsed.env.is_empty());
    assert_eq!(parsed.tools, None);
    assert_eq!(parsed.r#ref, None);
}

#[test]
fn validate_accepts_contained_fixture() {
    let (_tmp, inputs) = fixture();
    inputs.validate(&out_of(&inputs)).unwrap();
}

#[test]
fn validate_accepts_every_supported_target() {
    let (_tmp, inputs) = fixture();
    let out = out_of(&inputs);
    for target in [
        "linux-x64",
        "linux-arm64",
        "darwin-x64",
        "darwin-arm64",
        "linux-x64-musl",
        "linux-arm64-musl",
        "linux-arm64-bionic",
    ] {
        let mut candidate = inputs.clone();
        candidate.target = target.to_string();
        candidate.validate(&out).unwrap_or_else(|err| {
            panic!("target {target} should validate: {err}");
        });
    }
    let mut bad = inputs.clone();
    bad.target = "win64".to_string();
    let err = bad.validate(&out).unwrap_err();
    assert_eq!(err.to_string(), "unsupported target: win64");
}

#[test]
fn validate_rejects_unknown_placement() {
    let (_tmp, mut inputs) = fixture();
    inputs.placement = "floating".to_string();
    let err = inputs.validate(&out_of(&inputs)).unwrap_err();
    assert_eq!(err.to_string(), "unknown placement: floating");
}

#[test]
fn validate_rejects_absolute_and_escaping_repo() {
    let (_tmp, inputs) = fixture();
    let out = out_of(&inputs);
    for repo in ["/app", "a/../b", "../app"] {
        let mut candidate = inputs.clone();
        candidate.repo = repo.to_string();
        let err = candidate.validate(&out).unwrap_err();
        assert_eq!(err.to_string(), "repo must be an output-relative path");
    }
}

#[test]
fn validate_rejects_bad_bin_dir() {
    let (_tmp, mut inputs) = fixture();
    inputs.bin_dir = "bin/extra".to_string();
    let err = inputs.validate(&out_of(&inputs)).unwrap_err();
    assert_eq!(
        err.to_string(),
        "bin_dir must be one output-relative directory"
    );
}

#[test]
fn validate_rejects_unknown_resource_and_frontend() {
    let (_tmp, inputs) = fixture();
    let out = out_of(&inputs);
    let mut bad = inputs.clone();
    bad.resources
        .insert("nope".to_string(), bad.code.clone());
    assert_eq!(
        bad.validate(&out).unwrap_err().to_string(),
        "unknown resource names"
    );
    let mut bad = inputs.clone();
    bad.frontends
        .insert("tv".to_string(), bad.code.clone());
    assert_eq!(
        bad.validate(&out).unwrap_err().to_string(),
        "unknown frontend names"
    );
}

#[test]
fn validate_rejects_relative_and_missing_paths() {
    let (_tmp, inputs) = fixture();
    let out = out_of(&inputs);
    let mut relative = inputs.clone();
    relative.python = PathBuf::from("tools/python/bin/python3");
    let err = relative.validate(&out).unwrap_err();
    assert!(err.to_string().starts_with("input path must be absolute: "));
    let mut missing = inputs.clone();
    missing.python = out.join("tools/python3-missing");
    let err = missing.validate(&out).unwrap_err();
    assert!(err.to_string().starts_with("required agent input missing: "));
}

#[test]
fn validate_rejects_wrong_file_and_dir_kinds() {
    let (_tmp, inputs) = fixture();
    let out = out_of(&inputs);
    let mut project_is_dir = inputs.clone();
    project_is_dir.project = inputs.code.clone();
    assert!(project_is_dir
        .validate(&out)
        .unwrap_err()
        .to_string()
        .starts_with("expected a file: "));
    let mut code_is_file = inputs.clone();
    code_is_file.code = inputs.project.clone();
    assert!(code_is_file
        .validate(&out)
        .unwrap_err()
        .to_string()
        .starts_with("expected a directory: "));
}

#[test]
fn validate_rejects_incomplete_pm_runtime() {
    let (_tmp, inputs) = fixture();
    std::fs::write(
        inputs.pm_runtime.join("pm-runtime.json"),
        r#"{"python": "../tools/python/bin/python3", "sitePackages": "lib/missing"}"#,
    )
    .unwrap();
    let err = inputs.validate(&out_of(&inputs)).unwrap_err();
    assert_eq!(err.to_string(), "prepared PM runtime is incomplete");
}

#[test]
fn validate_checks_stamp_pm_runtime_reference() {
    let (_tmp, mut inputs) = fixture();
    let out = out_of(&inputs);
    let stamp = out.join("install-stamp.json");
    std::fs::write(
        &stamp,
        format!(
            r#"{{"distribution": "nix", "pmRuntime": "{}"}}"#,
            inputs.pm_runtime.to_string_lossy()
        ),
    )
    .unwrap();
    inputs.stamp = Some(stamp.clone());
    inputs.validate(&out).unwrap();
    std::fs::write(
        &stamp,
        r#"{"distribution": "nix", "pmRuntime": "/elsewhere/pm-runtime"}"#,
    )
    .unwrap();
    let err = inputs.validate(&out).unwrap_err();
    assert_eq!(
        err.to_string(),
        "install stamp must reference the supplied independent PM runtime"
    );
}

#[test]
fn validate_rejects_contained_input_outside_output() {
    let (_tmp, mut inputs) = fixture();
    let out = out_of(&inputs);
    let external = out.parent().unwrap().join("external-tools");
    std::fs::create_dir_all(&external).unwrap();
    inputs.tools = Some(external);
    let err = inputs.validate(&out).unwrap_err();
    assert!(err
        .to_string()
        .starts_with("contained input must be prepared inside output: "));
}

#[test]
fn validate_rejects_references_without_command_dir() {
    let (_tmp, mut inputs) = fixture();
    inputs.placement = "references".to_string();
    let err = inputs.validate(&out_of(&inputs)).unwrap_err();
    assert_eq!(
        err.to_string(),
        "referenced placement requires command_dir"
    );
}

#[test]
fn validate_frontends_requires_built_files() {
    let tmp = tempfile::tempdir().unwrap();
    let tui = tmp.path().join("tui");
    std::fs::create_dir_all(&tui).unwrap();
    let err = validate_frontends(&BTreeMap::from([("tui".to_string(), tui.clone())]))
        .unwrap_err();
    assert!(err.to_string().ends_with("dist/entry.js"));
    let web = tmp.path().join("web");
    std::fs::create_dir_all(&web).unwrap();
    let err = validate_frontends(&BTreeMap::from([("web".to_string(), web.clone())]))
        .unwrap_err();
    assert!(err.to_string().ends_with("index.html"));
}
