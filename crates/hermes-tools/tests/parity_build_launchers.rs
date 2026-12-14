//! Parity oracles for `scripts/build/launchers.py` @ a6d60ed.
//! Upstream has no test file named for this module; its observable
//! contract is in the callers: `render_wrapper` in
//! `tests/scripts/test_desktop_cli_wrapper.py` (substitution, path
//! order, configure hygiene, live dispatch) and
//! `tests/scripts/test_mint_launchers.py:110-114` (the win32 entry),
//! the unresolved-placeholder rejection in
//! `tests/scripts/test_bundle_payload.py:84-91`, the live POSIX runs
//! in `test_bundle_payload.py:116-149` (relocation, args, exit code,
//! `--run-module`), and the exact `-c` bootstrap source in
//! `tests/gateway/test_gateway_inline_bootstrap_identity.py:82-86`
//! that gateway process matching depends on.

use std::path::Path;

use hermes_tools::build_launchers::{
    bootstrap_code, expected_commands, is_bionic_target, is_windows_target, posix_launcher,
    python_repr, render_wrapper, shell_path, shlex_quote, split_entry, verify_commands,
    windows_mint_env, windows_plain_exe, windows_shebang_python, windows_wrapper_text,
    write_posix_launchers, BuildLaunchersError, LauncherEntry, DEFAULT_BIN_DIR,
    MINT_SCRIPT_NAME, POSIX_SHEBANG, TERMUX_SHEBANG,
};

const TEMPLATE: &str = "mod=__HERMES_ENTRY_MODULE__ func=__HERMES_ENTRY_FUNC__ repo=__HERMES_REPO_REL__ site=__HERMES_SITE_REL__\n";

#[test]
fn render_substitutes_all_four_placeholders() {
    // test_desktop_cli_wrapper.py:32 renders this exact entry/rel pair.
    let out = render_wrapper(TEMPLATE, "stubmod.entry:main", "../repo", "../venv/Lib/site-packages")
        .expect("render");
    assert_eq!(
        out,
        "mod=stubmod.entry func=main repo=../repo site=../venv/Lib/site-packages\n"
    );
}

#[test]
fn render_strips_a_leading_bom_like_utf_8_sig() {
    let out = render_wrapper(
        &format!("\u{FEFF}{TEMPLATE}"),
        "stubmod.entry:main",
        "../repo",
        "../site",
    )
    .expect("render");
    assert!(out.starts_with("mod=stubmod.entry"));
}

#[test]
fn render_rejects_values_with_quote_newline_or_dunder() {
    // Upstream names the offending key in order ENTRY_MODULE, ENTRY_FUNC,
    // REPO_REL, SITE_REL.
    assert_eq!(
        render_wrapper(TEMPLATE, "mo\"dule:func", "../repo", "../site"),
        Err(BuildLaunchersError::InvalidLauncherValue {
            key: "ENTRY_MODULE"
        })
    );
    assert_eq!(
        render_wrapper(TEMPLATE, "module:fu\nnc", "../repo", "../site"),
        Err(BuildLaunchersError::InvalidLauncherValue { key: "ENTRY_FUNC" })
    );
    assert_eq!(
        render_wrapper(TEMPLATE, "module:func", "../re__po", "../site"),
        Err(BuildLaunchersError::InvalidLauncherValue { key: "REPO_REL" })
    );
    assert_eq!(
        render_wrapper(TEMPLATE, "module:func", "../repo", "../si\"te"),
        Err(BuildLaunchersError::InvalidLauncherValue { key: "SITE_REL" })
    );
}

#[test]
fn render_rejects_an_unresolved_placeholder_naming_it() {
    // test_bundle_payload.py:84-91 expects the match in the message.
    let template = "entry = \"__HERMES_ENTRY_MODULE__\"\nmissing = \"__HERMES_NEW__\"\n";
    let err = render_wrapper(template, "entry:run", "../app", "../venv/Lib/site-packages")
        .expect_err("unresolved");
    assert_eq!(
        err,
        BuildLaunchersError::UnresolvedPlaceholder("__HERMES_NEW__".to_string())
    );
    assert_eq!(
        err.to_string(),
        "unresolved launcher placeholder: __HERMES_NEW__"
    );
}

#[test]
fn render_rejects_an_entry_without_a_colon() {
    assert_eq!(
        render_wrapper(TEMPLATE, "nocolon", "../repo", "../site"),
        Err(BuildLaunchersError::EntryNotQualified("nocolon".to_string()))
    );
}

#[test]
fn split_entry_splits_on_the_first_colon_only() {
    assert_eq!(split_entry("a:b:c"), Ok(("a", "b:c")));
    assert_eq!(
        split_entry("abc"),
        Err(BuildLaunchersError::EntryNotQualified("abc".to_string()))
    );
}

#[test]
fn shlex_quote_matches_cpython_for_paths_and_argv() {
    assert_eq!(shlex_quote(""), "''");
    assert_eq!(shlex_quote("python3"), "python3");
    assert_eq!(shlex_quote("tools/python/bin/python3"), "tools/python/bin/python3");
    assert_eq!(shlex_quote("payload with spaces"), "'payload with spaces'");
    // test_bundle_payload.py:127 passes "$(nope)" through the launcher.
    assert_eq!(shlex_quote("$(nope)"), "'$(nope)'");
    assert_eq!(shlex_quote("a'b"), "'a'\"'\"'b'");
}

#[test]
fn python_repr_matches_cpython_for_launcher_names() {
    assert_eq!(python_repr("hermes"), "'hermes'");
    assert_eq!(python_repr("a'b"), "\"a'b\"");
    assert_eq!(python_repr("a\\b"), "'a\\\\b'");
}

#[test]
fn shell_path_prefixes_relative_paths_with_root() {
    assert_eq!(shell_path("python"), "\"$root\"/python");
    assert_eq!(
        shell_path("payload with spaces"),
        "\"$root\"/'payload with spaces'"
    );
    assert_eq!(shell_path("/opt/venv/bin/python3"), "/opt/venv/bin/python3");
    assert_eq!(
        shell_path("/opt/my dir/python"),
        "'/opt/my dir/python'"
    );
}

#[test]
fn bootstrap_code_is_the_gateway_identity_source() {
    // Exact source from test_gateway_inline_bootstrap_identity.py:82-86:
    // gateway process matching reads this argv form.
    assert_eq!(
        bootstrap_code("hermes", "hermes_cli.main", "main"),
        "import os, site, sys; sys.argv[0]='hermes'; \
         site.addsitedir(os.environ['HERMES_SITE']); \
         from hermes_cli.main import main; sys.exit(main())"
    );
}

#[test]
fn posix_launcher_standard_target_renders_bash_head_and_paths() {
    let script = posix_launcher("custom", "entry:run", "python", "app", "deps", "linux-x64")
        .expect("render");
    assert!(script.starts_with("#!/usr/bin/env bash\n"));
    assert!(script.contains("PYTHON=\"$root\"/python\n"));
    assert!(script.contains("REPO=\"$root\"/app\n"));
    assert!(script.contains("SITE=\"$root\"/deps\n"));
    assert!(!script.contains("LD_LIBRARY_PATH"));
    assert!(script.contains("custom: --run-module needs a module"));
    assert!(script.contains(
        "runpy.run_module('$module', run_name='__main__', alter_sys=True)"
    ));
    assert!(script.contains(
        "export PYTHONPYCACHEPREFIX=\"${PYTHONPYCACHEPREFIX:-${XDG_CACHE_HOME:-$HOME/.cache}/hermes-pycache}\""
    ));
    assert!(script.ends_with("\"$@\"\n"));
    let code = bootstrap_code("custom", "entry", "run");
    let expected_exec = format!("exec \"$PYTHON\" -P -c {} \"$@\"", shlex_quote(&code));
    assert!(script.contains(&expected_exec));
}

#[test]
fn posix_launcher_full_output_matches_upstream() {
    let script = posix_launcher("custom", "entry:run", "python", "app", "deps", "linux-x64")
        .expect("render");
    let expected = r#"#!/usr/bin/env bash
set -eu
self="$0"
while [ -L "$self" ]; do
    target="$(readlink "$self")"
    case "$target" in
        /*) self="$target" ;;
        *) self="$(dirname "$self")/$target" ;;
    esac
done
root="$(cd "$(dirname "$self")/.." && pwd)"
PYTHON="$root"/python
REPO="$root"/app
SITE="$root"/deps
[ -x "$PYTHON" ] || { printf '%s\n' 'Bundled interpreter missing; reinstall Hermes.' >&2; exit 2; }
unset PYTHONPATH PYTHONHOME
export PYTHONPATH="$REPO:$SITE"
# PYTHONPATH cannot process .pth files (only site.addsitedir() can), and
# the venv's .pth files are load-bearing (pywin32.pth -> win32\lib ->
# `import pywintypes` on Windows bundles; the win32 wrapper mirrors this
# in launcher_wrapper.py). The -c bootstrap below runs addsitedir() on it.
export HERMES_SITE="$SITE"
export PYTHONPYCACHEPREFIX="${PYTHONPYCACHEPREFIX:-${XDG_CACHE_HOME:-$HOME/.cache}/hermes-pycache}"
if [ "${1-}" = --run-module ]; then
    # The store launcher's switch (hermes_cli/_launchers.py): a macOS bundle's services run their
    # other modules (the launchd stderr wrapper) through this launcher. The name is checked before
    # it is spliced into the source, which keeps it visible to the gateway's process matching.
    case "${2-}" in
        ""|[!A-Za-z_]*|*[!A-Za-z0-9_.]*) printf '%s\n' 'custom: --run-module needs a module' >&2; exit 2 ;;
    esac
    module=$2
    shift 2
    exec "$PYTHON" -P -c "import os, sys, runpy; import site; site.addsitedir(os.environ['HERMES_SITE']); runpy.run_module('$module', run_name='__main__', alter_sys=True)" "$@"
fi
exec "$PYTHON" -P -c 'import os, site, sys; sys.argv[0]='"'"'custom'"'"'; site.addsitedir(os.environ['"'"'HERMES_SITE'"'"']); from entry import run; sys.exit(run())' "$@"
"#;
    assert_eq!(script, expected);
}

#[test]
fn posix_launcher_bionic_target_uses_termux_shell_and_env_block() {
    // Oracle parametrize target in test_bundle_payload.py:117.
    let script = posix_launcher("custom", "entry:run", "python", "app", "deps", "linux-arm64-bionic")
        .expect("render");
    assert!(script.starts_with(&format!("{TERMUX_SHEBANG}\n")));
    assert!(script.contains("export LD_LIBRARY_PATH="));
    assert!(script.contains("export HERMES_NODE="));
    assert!(script.contains("export HERMES_RUNTIME_DIR="));
    assert!(script.contains("custom: --run-module needs a module"));
}

#[test]
fn posix_launcher_absolute_python_is_quoted_without_root() {
    // test_gateway_service_mac_bundle.py renders with a store interpreter.
    let script = posix_launcher(
        "hermes",
        "hermes_cli.main:main",
        "/opt/venv/bin/python3",
        "hermes-agent",
        "venv/lib/python3.14/site-packages",
        "darwin-arm64",
    )
    .expect("render");
    assert!(script.contains("PYTHON=/opt/venv/bin/python3\n"));
    assert!(script.contains("REPO=\"$root\"/hermes-agent\n"));
}

#[test]
fn target_predicates_match_upstream_prefix_and_suffix() {
    assert!(is_windows_target("win32"));
    assert!(is_windows_target("win32-arm64"));
    assert!(!is_windows_target("linux-x64"));
    assert!(!is_windows_target("darwin-arm64"));
    assert!(is_bionic_target("linux-arm64-bionic"));
    assert!(!is_bionic_target("linux-x64"));
    assert!(!is_bionic_target("darwin-arm64"));
}

#[test]
fn expected_commands_add_exe_only_on_windows() {
    let entries = vec![
        LauncherEntry::new("hermes", "hermes_cli.main:main"),
        LauncherEntry::new("custom", "entry:run"),
    ];
    assert_eq!(
        expected_commands(&entries, false, DEFAULT_BIN_DIR),
        vec!["bin/hermes".to_string(), "bin/custom".to_string()]
    );
    assert_eq!(
        expected_commands(&entries, true, DEFAULT_BIN_DIR),
        vec!["bin/hermes.exe".to_string(), "bin/custom.exe".to_string()]
    );
}

#[test]
fn write_posix_launchers_writes_scripts_and_passes_the_gate() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let entries = vec![
        LauncherEntry::new("hermes", "hermes_cli.main:main"),
        LauncherEntry::new("custom", "entry:run"),
    ];
    let commands = write_posix_launchers(
        tmp.path(),
        &entries,
        "python",
        "app",
        "deps",
        "linux-x64",
        DEFAULT_BIN_DIR,
    )
    .expect("write");
    assert_eq!(commands, vec!["bin/hermes".to_string(), "bin/custom".to_string()]);
    let text = std::fs::read_to_string(tmp.path().join("bin/hermes")).expect("read");
    assert!(text.starts_with(POSIX_SHEBANG));
    assert!(text.contains("from hermes_cli.main import main"));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(tmp.path().join("bin/hermes"))
            .expect("metadata")
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o755);
    }
}

#[test]
fn verify_commands_names_the_first_missing_launcher() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let commands = vec!["bin/hermes".to_string(), "bin/custom".to_string()];
    let err = verify_commands(tmp.path(), &commands).expect_err("missing");
    assert_eq!(
        err,
        BuildLaunchersError::MissingLauncher("bin/hermes".to_string())
    );
    assert_eq!(err.to_string(), "payload launcher missing: bin/hermes");
}

#[test]
fn windows_wrapper_text_uses_payload_relative_restems() {
    let out = windows_wrapper_text(TEMPLATE, "hermes_cli.main:main", "repo", "venv/Lib/site-packages")
        .expect("render");
    assert_eq!(
        out,
        "mod=hermes_cli.main func=main repo=../repo site=../venv/Lib/site-packages\n"
    );
}

#[test]
fn windows_shebang_python_builds_the_launcher_dir_placeholder() {
    // test_mint_launchers.py:103 drives the mint with this shebang form.
    assert_eq!(
        windows_shebang_python("tools/py-1/python.exe"),
        "<launcher_dir>\\..\\tools\\py-1\\python.exe"
    );
}

#[test]
fn windows_mint_env_mirrors_the_write_launchers_dict() {
    let bin_dir = Path::new("/tmp/stage/bin");
    let env = windows_mint_env(
        bin_dir,
        "hermes",
        "hermes_cli.main:main",
        Path::new("/tmp/wrapper.py"),
        "<launcher_dir>\\..\\tools\\py-1\\python.exe",
    )
    .expect("env");
    let get = |key: &str| {
        env.iter()
            .find(|(k, _)| k == key)
            .unwrap_or_else(|| panic!("missing {key}"))
            .1
            .clone()
    };
    assert_eq!(get("HERMES_MINT_BIN_DIR"), "/tmp/stage/bin");
    assert_eq!(
        get("HERMES_MINT_SPECS"),
        "[{\"name\": \"hermes\", \"module\": \"hermes_cli.main\", \"func\": \"main\"}]"
    );
    assert_eq!(get("HERMES_MINT_WRAPPER"), "/tmp/wrapper.py");
    assert_eq!(
        get("HERMES_MINT_PYTHON"),
        "<launcher_dir>\\..\\tools\\py-1\\python.exe"
    );
    // The mint script name travels with the driver argv.
    assert_eq!(MINT_SCRIPT_NAME, "mint_launchers.py");
    assert_eq!(
        windows_plain_exe(bin_dir, "hermes"),
        Path::new("/tmp/stage/bin/hermes.exe")
    );
}

#[test]
fn error_display_names_keys_and_commands() {
    assert_eq!(
        BuildLaunchersError::InvalidLauncherValue { key: "REPO_REL" }.to_string(),
        "invalid launcher value: REPO_REL"
    );
    assert!(format!("{}", BuildLaunchersError::EntryNotQualified("x".to_string()))
        .contains("module:func"));
}
