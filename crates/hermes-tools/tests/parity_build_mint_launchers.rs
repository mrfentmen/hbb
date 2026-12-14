//! Parity oracles for `scripts/build/mint_launchers.py` @ a6d60ed.
//!
//! Upstream oracle: `tests/scripts/test_mint_launchers.py` (Windows-only
//! live mint: exactly one exe per spec, placeholder shebang, relocated
//! run forwards the exit code, non-placeholder shebang rejected). The
//! live PE mint and process execution cannot run on this host, so these
//! tests pin the portable contract instead: env validation messages,
//! spec parsing, entry rendering, BOM-tolerant wrapper load, and
//! plain-vs-twin classification. Relationship: caller side
//! (`scripts/build/launchers.py::write_launchers`, row `build/launchers`)
//! is a different row and is not exercised here.

use std::collections::HashMap;
use std::path::PathBuf;

use hermes_tools::build_mint_launchers::{
    config_from_map, entry_spec_text, ensure_bin_dir, is_relocatable_shebang, load_wrapper_text,
    parse_specs, plain_exe_path, planned_outputs, remove_twins, render_mint_summary,
    split_plain_and_twins, validate_bin_dir, MintLaunchersError, MintSpec, ENV_BIN_DIR, ENV_PYTHON,
    ENV_SPECS, ENV_WRAPPER,
};

fn spec(name: &str) -> MintSpec {
    MintSpec {
        name: name.to_string(),
        module: "hermes_cli.main".to_string(),
        func: "main".to_string(),
    }
}

fn env_map(bin: &str, specs_json: &str, wrapper: &str, python: &str) -> HashMap<String, String> {
    HashMap::from([
        (ENV_BIN_DIR.to_string(), bin.to_string()),
        (ENV_SPECS.to_string(), specs_json.to_string()),
        (ENV_WRAPPER.to_string(), wrapper.to_string()),
        (ENV_PYTHON.to_string(), python.to_string()),
    ])
}

const SPECS_JSON: &str =
    r#"[{"name": "hermes", "module": "hermes_cli.main", "func": "main"}]"#;
const SHEBANG: &str = r"<launcher_dir>\..\tools\py-1\python.exe";

#[test]
fn placeholder_shebang_accepted_absolute_shebang_rejected() {
    assert!(is_relocatable_shebang(SHEBANG));
    assert!(!is_relocatable_shebang(r"C:\abs\python.exe"));
    // test_mint_rejects_a_non_launcher_dir_shebang: stderr names launcher_dir.
    let err = config_from_map(&env_map("/tmp/bin", SPECS_JSON, "/tmp/w.py", r"C:\abs\python.exe"))
        .expect_err("absolute shebang must fail");
    assert!(matches!(
        err,
        MintLaunchersError::ShebangNotRelocatable(_)
    ));
    assert!(err.to_string().contains("launcher_dir"));
}

#[test]
fn relative_bin_dir_rejected_with_absolute_message() {
    let err = config_from_map(&env_map("rel/bin", SPECS_JSON, "/tmp/w.py", SHEBANG))
        .expect_err("relative bin dir must fail");
    assert!(matches!(
        err,
        MintLaunchersError::BinDirNotAbsolute(_)
    ));
    assert!(err.to_string().contains("must be absolute"));
    assert!(validate_bin_dir(&PathBuf::from("/abs/bin")).is_ok());
}

#[test]
fn missing_env_var_is_typed() {
    let mut map = env_map("/tmp/bin", SPECS_JSON, "/tmp/w.py", SHEBANG);
    map.remove(ENV_SPECS);
    assert_eq!(
        config_from_map(&map),
        Err(MintLaunchersError::MissingEnv(ENV_SPECS))
    );
}

#[test]
fn entry_spec_text_mirrors_maker_make_argument() {
    // mint_one calls maker.make("name = module:func").
    assert_eq!(
        entry_spec_text(&spec("hermes")),
        "hermes = hermes_cli.main:main"
    );
}

#[test]
fn specs_parse_and_reject_bad_shapes() {
    let specs = parse_specs(SPECS_JSON).expect("valid specs");
    assert_eq!(specs, vec![spec("hermes")]);
    assert!(parse_specs("{}").is_err());
    assert!(parse_specs(r#"[{"name": "x", "module": "m"}]"#).is_err());
    assert!(parse_specs(r#"[{"name": "", "module": "m", "func": "f"}]"#).is_err());
}

#[test]
fn planned_outputs_are_one_plain_exe_per_spec() {
    // test_mint_writes_exactly_one_named_exe_per_spec: no versioned twin.
    let config = config_from_map(&env_map("/stage/bin", SPECS_JSON, "/tmp/w.py", SHEBANG))
        .expect("valid config");
    assert_eq!(
        planned_outputs(&config),
        vec![PathBuf::from("/stage/bin/hermes.exe")]
    );
    assert_eq!(
        plain_exe_path(&config.bin_dir, "hermes"),
        PathBuf::from("/stage/bin/hermes.exe")
    );
}

#[test]
fn split_keeps_plain_and_lists_twins_for_removal() {
    let plain = PathBuf::from("/stage/bin/hermes.exe");
    let twin = PathBuf::from("/stage/bin/hermes-3.14.exe");
    let twins = split_plain_and_twins(&[plain.clone(), twin.clone()], &plain)
        .expect("plain present");
    assert_eq!(twins, vec![twin]);
    let err = split_plain_and_twins(&[twin.clone()], &plain).expect_err("plain missing");
    assert!(matches!(
        err,
        MintLaunchersError::MintDidNotWrite { .. }
    ));
    assert!(err.to_string().contains("did not write"));
}

#[test]
fn wrapper_load_strips_bom_and_rejects_missing_file() {
    // utf-8-sig: tolerate a BOM the JS renderer might prepend.
    let dir = tempfile::tempdir().expect("tempdir");
    let wrapper = dir.path().join("wrapper.py");
    let mut bytes = b"\xef\xbb\xbf".to_vec();
    bytes.extend_from_slice(b"WRAPPER = 1\n");
    std::fs::write(&wrapper, bytes).expect("write wrapper");
    assert_eq!(
        load_wrapper_text(&wrapper).expect("bom wrapper"),
        "WRAPPER = 1\n"
    );
    let missing = dir.path().join("absent.py");
    assert!(matches!(
        load_wrapper_text(&missing),
        Err(MintLaunchersError::WrapperUnreadable { .. })
    ));
}

#[test]
fn bin_dir_created_and_twins_removed_on_disk() {
    let dir = tempfile::tempdir().expect("tempdir");
    let bin = dir.path().join("stage").join("bin");
    ensure_bin_dir(&bin).expect("makedirs");
    assert!(bin.is_dir());
    let plain = bin.join("hermes.exe");
    let twin = bin.join("hermes-3.14.exe");
    std::fs::write(&plain, b"stub").expect("plain");
    std::fs::write(&twin, b"stub").expect("twin");
    let twins = split_plain_and_twins(&[plain.clone(), twin.clone()], &plain).expect("split");
    remove_twins(&twins).expect("remove twins");
    assert!(plain.is_file());
    assert!(!twin.exists());
}

#[test]
fn mint_summary_prints_one_path_per_line() {
    // main() prints "\n".join(minted).
    let out = render_mint_summary(&[PathBuf::from("/stage/bin/hermes.exe")]);
    assert_eq!(out, "/stage/bin/hermes.exe");
    assert!(render_mint_summary(&[]).is_empty());
}
