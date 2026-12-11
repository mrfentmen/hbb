//! Parity oracles for `scripts/bundles/stage.py` @ a6d60ed.
//!
//! Mirrors `tests/scripts/test_agent_build.py`
//! (`test_stage_passes_explicit_products_to_the_single_assembler`,
//! `test_automatic_frontends_use_requested_snapshot_not_current_checkout`)
//! and `tests/scripts/test_desktop_bundle_frontends.py`
//! (`test_source_bundle_staging_plants_the_prebuilt_webapp`).

use std::collections::BTreeMap;
use std::path::PathBuf;

use hermes_tools::bundles_stage::{
    automatic_build_commands, automatic_frontends, explicit_frontends, is_explicit, manifest_path,
    parse_args, prepare_out_dir, require_node, DEFAULT_REF, DESCRIPTION, FRONTEND_MISMATCH_ERROR,
    HERMES_PYTHON_ENV, MANIFEST_FILENAME, NODE_MISSING_ERROR, StageError,
};

#[test]
fn explicit_products_pass_through_unmodified() {
    let args = parse_args(&[
        "--out", "/tmp/out", "--ref", "fixture", "--tui", "/pre/tui", "--web", "/pre/web",
    ])
    .expect("explicit args parse");
    assert!(is_explicit(&args));
    assert_eq!(args.git_ref, "fixture");
    let frontends =
        explicit_frontends(args.tui.as_ref().unwrap(), args.web.as_ref().unwrap());
    assert_eq!(
        frontends,
        BTreeMap::from([
            ("tui".to_string(), PathBuf::from("/pre/tui")),
            ("web".to_string(), PathBuf::from("/pre/web")),
        ])
    );
}

#[test]
fn mismatched_frontends_are_rejected() {
    let tui_only = parse_args(&["--out", "/tmp/out", "--tui", "/pre/tui"]);
    assert_eq!(tui_only, Err(StageError::FrontendMismatch));
    let web_only = parse_args(&["--out", "/tmp/out", "--web", "/pre/web"]);
    assert_eq!(web_only, Err(StageError::FrontendMismatch));
    assert_eq!(
        StageError::FrontendMismatch.to_string(),
        FRONTEND_MISMATCH_ERROR
    );
}

#[test]
fn out_is_required_and_ref_defaults_to_head() {
    assert_eq!(parse_args(&[]), Err(StageError::MissingOut));
    let args = parse_args(&["--out", "/tmp/out"]).expect("minimal args parse");
    assert_eq!(args.git_ref, DEFAULT_REF);
    assert_eq!(args.git_ref, "HEAD");
    assert!(!is_explicit(&args));
    assert_eq!(args.cache, None);
}

#[test]
fn automatic_frontends_carry_all_three_products() {
    let products = PathBuf::from("/tmp/products");
    assert_eq!(
        automatic_frontends(&products),
        BTreeMap::from([
            ("tui".to_string(), products.join("tui")),
            ("web".to_string(), products.join("web")),
            ("webapp".to_string(), products.join("webapp")),
        ])
    );
}

#[test]
fn automatic_build_commands_match_upstream_order_and_flags() {
    let source = PathBuf::from("/repo");
    let products = PathBuf::from("/tmp/products");
    let commands = automatic_build_commands(&source, &products);
    assert_eq!(commands.len(), 5);
    let scripts: Vec<&str> = commands
        .iter()
        .map(|c| c[0].as_str())
        .collect();
    assert_eq!(
        scripts,
        [
            "scripts/build/node-deps.mjs",
            "scripts/generate-icons.mjs",
            "scripts/build/tui.mjs",
            "scripts/build/web.mjs",
            "scripts/build/webapp.mjs",
        ]
    );
    assert!(commands[0]
        .windows(2)
        .any(|w| w == ["--workspace", "ui-tui"]));
    assert!(commands[0]
        .windows(2)
        .any(|w| w == ["--workspace", "apps/desktop"]));
    let web = &commands[3];
    let icons_pos = web.iter().position(|a| a == "--icons").expect("--icons");
    assert_eq!(web[icons_pos + 1], "/tmp/products/icons");
    assert_eq!(web.last().unwrap(), "/tmp/products/web");
    assert_eq!(commands[4].last().unwrap(), "/tmp/products/webapp");
    for command in &commands {
        assert!(command.iter().any(|a| a == "/repo"));
    }
}

#[test]
fn prepare_out_dir_creates_and_clears_stale_manifest() {
    let tmp = tempfile::TempDir::new().expect("tmp dir");
    let out = tmp.path().join("nested/out");
    prepare_out_dir(&out).expect("create out dir");
    assert!(out.is_dir());
    let manifest = manifest_path(&out);
    assert_eq!(
        manifest.file_name().unwrap().to_str().unwrap(),
        MANIFEST_FILENAME
    );
    std::fs::write(&manifest, b"{}").expect("seed manifest");
    let sentinel = out.join("keep.txt");
    std::fs::write(&sentinel, b"keep").expect("seed sentinel");
    prepare_out_dir(&out).expect("re-prepare clears manifest");
    assert!(!manifest.exists());
    assert!(sentinel.is_file());
}

#[test]
fn node_guard_and_constants_match_upstream() {
    assert_eq!(require_node(None), Err(StageError::NodeMissing));
    assert_eq!(require_node(Some("/bin/node")), Ok("/bin/node"));
    assert_eq!(
        StageError::NodeMissing.to_string(),
        NODE_MISSING_ERROR
    );
    assert_eq!(HERMES_PYTHON_ENV, "HERMES_PYTHON");
    assert!(DESCRIPTION.contains("stage the runnable native agent"));
}
