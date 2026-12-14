//! Parity oracles for
//! `optional-skills/mcp/fastmcp/scripts/scaffold_fastmcp.py` @ a6d60ed
//! (56 LOC; upstream has no dedicated test file — the script body is the
//! oracle).
//!
//! Evidence tier: unit. Command (deferred — agent execution disabled):
//! `cargo test -p hermes-tools --test parity_scaffold_fastmcp`

use std::fs;
use std::path::Path;

use hermes_tools::scaffold_fastmcp::{
    list_templates, render_template, require_scaffold_args, scaffold_template, ScaffoldError,
    PLACEHOLDER,
};

fn write_template(dir: &Path, name: &str, body: &str) {
    fs::write(dir.join(format!("{name}.py")), body).expect("write template");
}

fn template_dir_with(names: &[&str]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("tempdir");
    for name in names {
        write_template(
            dir.path(),
            name,
            &format!("from fastmcp import FastMCP\n\nmcp = FastMCP(\"{PLACEHOLDER}\")\n"),
        );
    }
    dir
}

#[test]
fn lists_templates_sorted_and_skips_non_python() {
    let dir = template_dir_with(&["database_server", "api_wrapper", "file_processor"]);
    fs::write(dir.path().join("notes.md"), "# not a template\n").expect("write md");
    fs::create_dir_all(dir.path().join("subdir.py")).expect("bare dir");
    assert_eq!(
        list_templates(dir.path()).expect("list"),
        vec!["api_wrapper", "database_server", "file_processor"]
    );
}

#[test]
fn missing_template_dir_lists_empty_like_glob() {
    let dir = tempfile::tempdir().expect("tempdir");
    let missing = dir.path().join("gone");
    assert!(list_templates(&missing).expect("list").is_empty());
}

#[test]
fn render_replaces_every_placeholder() {
    let dir = template_dir_with(&[]);
    write_template(
        dir.path(),
        "api_wrapper",
        "mcp = FastMCP(\"__SERVER_NAME__\")\n# __SERVER_NAME__ docs\n",
    );
    let out = render_template(dir.path(), "api_wrapper", "Demo Server").expect("render");
    assert!(out.contains("FastMCP(\"Demo Server\")"));
    assert!(out.contains("# Demo Server docs"));
    assert!(!out.contains(PLACEHOLDER));
}

#[test]
fn render_leaves_template_without_placeholder_unchanged() {
    let dir = template_dir_with(&[]);
    write_template(dir.path(), "plain", "x = 1\n");
    assert_eq!(render_template(dir.path(), "plain", "Any").expect("render"), "x = 1\n");
}

#[test]
fn unknown_template_error_names_request_and_available() {
    let dir = template_dir_with(&["api_wrapper"]);
    let err = render_template(dir.path(), "nope", "S").unwrap_err();
    match &err {
        ScaffoldError::UnknownTemplate { requested, available } => {
            assert_eq!(requested, "nope");
            assert!(available.contains("api_wrapper"));
        }
        other => panic!("expected UnknownTemplate, got {other}"),
    }
    assert_eq!(
        err.to_string(),
        "Unknown template 'nope'. Available: api_wrapper"
    );
}

#[test]
fn traversal_names_are_unknown_not_joined() {
    let dir = template_dir_with(&["api_wrapper"]);
    for bad in ["", ".", "..", "../evil", "a/b", "a\\b"] {
        let err = render_template(dir.path(), bad, "S").unwrap_err();
        assert!(
            matches!(err, ScaffoldError::UnknownTemplate { .. }),
            "name {bad:?}"
        );
    }
}

#[test]
fn missing_args_gate_mirrors_parser_error() {
    assert!(require_scaffold_args(Some("t"), Some("n"), Some("o")).is_ok());
    for (template, name, output) in [
        (None, Some("n"), Some("o")),
        (Some("t"), None, Some("o")),
        (Some("t"), Some("n"), None),
        (Some(""), Some("n"), Some("o")),
    ] {
        let err = require_scaffold_args(template, name, output).unwrap_err();
        assert!(matches!(err, ScaffoldError::MissingArgs));
        assert_eq!(
            err.to_string(),
            "--template, --name, and --output are required unless --list is used"
        );
    }
}

#[test]
fn scaffold_writes_file_and_creates_parents() {
    let templates = template_dir_with(&["file_processor"]);
    let out_root = tempfile::tempdir().expect("tempdir");
    let output = out_root.path().join("nested").join("server.py");
    let written = scaffold_template(templates.path(), "file_processor", "Files", &output, false)
        .expect("scaffold");
    assert_eq!(written, output);
    let body = fs::read_to_string(&output).expect("read output");
    assert!(body.contains("FastMCP(\"Files\")"));
    assert!(!body.contains(PLACEHOLDER));
}

#[test]
fn scaffold_refuses_overwrite_without_force() {
    let templates = template_dir_with(&["api_wrapper"]);
    let out_root = tempfile::tempdir().expect("tempdir");
    let output = out_root.path().join("server.py");
    fs::write(&output, "existing\n").expect("seed output");
    let err = scaffold_template(templates.path(), "api_wrapper", "S", &output, false).unwrap_err();
    assert!(matches!(err, ScaffoldError::RefusingOverwrite(_)));
    assert_eq!(
        err.to_string(),
        format!("Refusing to overwrite existing file: {}", output.display())
    );
    assert_eq!(fs::read_to_string(&output).expect("untouched"), "existing\n");
    scaffold_template(templates.path(), "api_wrapper", "S", &output, true).expect("force");
    assert!(fs::read_to_string(&output).expect("read").contains("FastMCP(\"S\")"));
}

#[test]
fn scaffold_unknown_template_writes_nothing() {
    let templates = template_dir_with(&["api_wrapper"]);
    let out_root = tempfile::tempdir().expect("tempdir");
    let output = out_root.path().join("server.py");
    let err = scaffold_template(templates.path(), "nope", "S", &output, false).unwrap_err();
    assert!(matches!(err, ScaffoldError::UnknownTemplate { .. }));
    assert!(!output.exists());
}
