//! Parity oracles for `scripts/termux/launchers.py` @ a6d60ed.
//!
//! Upstream oracle: `tests/scripts/test_termux_launchers.py`
//! (`test_postinst_refuses_foreign_path_and_prerm_preserves_it`): postinst
//! links owned names, refuses foreign paths, skips correct symlinks;
//! prerm removes only owned symlinks. Shell execution is deferred to CI
//! (agent execution disabled); these tests pin the rendered script text,
//! the quoting, and the write/mode contract statically.

use std::fs;
use std::os::unix::fs::PermissionsExt;

use hermes_tools::termux_launchers::{
    join_names, maintainer_target, render_postinst, render_prerm, shlex_quote,
    write_maintainer_scripts, TERMUX_SHEBANG,
};

#[test]
fn names_join_quotes_like_shlex() {
    assert_eq!(join_names(&["hermes"]), "hermes");
    assert_eq!(
        join_names(&["hermes", "hermes-agent", "hermes-acp"]),
        "hermes hermes-agent hermes-acp"
    );
    assert_eq!(join_names(&[]), "");
    // Unsafe names are single-quoted, matching shlex.quote.
    assert_eq!(shlex_quote("has space"), "'has space'");
    assert_eq!(shlex_quote(""), "''");
    assert_eq!(shlex_quote("a'b"), "'a'\"'\"'b'");
}

#[test]
fn target_points_at_packaged_bin() {
    assert_eq!(
        maintainer_target("hermes"),
        "../lib/hermes-agent/bin/hermes"
    );
}

#[test]
fn postinst_links_refuses_foreign_and_skips_correct() {
    let text = render_postinst(&["hermes"]);
    assert!(text.starts_with(&format!("{TERMUX_SHEBANG}\n")));
    assert!(text.contains("set -eu\n"));
    assert!(text.contains(r#"PREFIX="${PREFIX:-/data/data/com.termux/files/usr}""#));
    assert!(text.contains("mkdir -p \"$PREFIX/bin\"\n"));
    assert!(text.contains("for name in hermes; do\n"));
    assert!(text.contains("target=\"../lib/hermes-agent/bin/$name\"\n"));
    // Skip when the owned symlink already points at the target.
    assert!(text.contains(
        r#"if [ -L "$link" ] && [ "$(readlink "$link")" = "$target" ]; then"#
    ));
    assert!(text.contains("continue\n"));
    // Refuse to replace a foreign path.
    assert!(text.contains("Refusing to replace foreign launcher"));
    assert!(text.contains("exit 1\n"));
    assert!(text.contains("ln -s \"$target\" \"$link\"\n"));
    assert!(!text.contains("__NAMES__"));
}

#[test]
fn prerm_only_removes_owned_symlinks() {
    let text = render_prerm(&["hermes"]);
    assert!(text.starts_with(&format!("{TERMUX_SHEBANG}\n")));
    assert!(text.contains("case \"${1:-remove}\" in\n"));
    assert!(text.contains("remove|deconfigure) ;;\n"));
    assert!(text.contains("*) exit 0 ;;\n"));
    assert!(text.contains("for name in hermes; do\n"));
    assert!(text.contains(
        r#"if [ -L "$link" ] && [ "$(readlink "$link")" = "../lib/hermes-agent/bin/$name" ]; then"#
    ));
    assert!(text.contains("rm -f \"$link\"\n"));
    assert!(!text.contains("__NAMES__"));
}

#[test]
fn empty_names_render_empty_loop_list() {
    // Upstream `" ".join([])` is `""`: `for name in ; do`.
    assert!(render_postinst(&[]).contains("for name in ; do\n"));
    assert!(render_prerm(&[]).contains("for name in ; do\n"));
}

#[test]
fn write_creates_both_scripts_executable_with_rendered_text() {
    let dir = std::env::temp_dir().join(format!(
        "hermes-termux-launchers-{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("temp control dir");
    write_maintainer_scripts(&dir, &["hermes"]).expect("write scripts");
    let postinst = fs::read_to_string(dir.join("postinst")).expect("read postinst");
    let prerm = fs::read_to_string(dir.join("prerm")).expect("read prerm");
    assert_eq!(postinst, render_postinst(&["hermes"]));
    assert_eq!(prerm, render_prerm(&["hermes"]));
    assert_eq!(
        fs::metadata(dir.join("postinst"))
            .expect("stat postinst")
            .permissions()
            .mode()
            & 0o777,
        0o755
    );
    assert_eq!(
        fs::metadata(dir.join("prerm"))
            .expect("stat prerm")
            .permissions()
            .mode()
            & 0o777,
        0o755
    );
    fs::remove_dir_all(&dir).ok();
}
