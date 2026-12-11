//! Termux APT maintainer hooks, ported from
//! `scripts/termux/launchers.py` @ a6d60ed (62 LOC).
//!
//! Chosen name: `termux_launchers`, not `launchers`. Upstream says it
//! directly: "agent entrypoints belong to `scripts.build.launchers`".
//! The bare leaf `launchers` would collide with that future port; the
//! prefix keeps the two script families apart.
//!
//! Upstream `write_maintainer_scripts` renders `DEBIAN/postinst` (link
//! every entry into `$PREFIX/bin`, refusing foreign paths) and
//! `DEBIAN/prerm` (remove only the symlinks this package owns), then
//! chmods both to `0o755`. Upstream `main()` parses `--payload` and
//! `--control` and lists entries via
//! `scripts.build.inputs.project_entries`; entry listing is a seam owned
//! by that row, so this module takes the names as input.
//!
//! DOCUMENTED DIVERGENCES:
//! - `shlex.quote` is reimplemented as `shlex_quote` (POSIX safe-char
//!   fast path, single-quote otherwise); byte-identical for entry names.
//! - `chmod 0o755` applies on unix only; on non-unix the files are
//!   written without a mode change (upstream tests are posix-marked).
//! - No CLI parsing here; `--payload`/`--control` wiring belongs to the
//!   packaging caller, mirroring upstream `main()` without argparse.

use std::fs;
use std::io;
use std::path::Path;

/// First line of both maintainer scripts: the on-device Termux shell.
pub const TERMUX_SHEBANG: &str = "#!/data/data/com.termux/files/usr/bin/sh";

/// Symlink target rendered inside both scripts for one entry name.
pub fn maintainer_target(name: &str) -> String {
    format!("../lib/hermes-agent/bin/{name}")
}

/// POSIX `shlex.quote`: safe names pass through, anything else is
/// single-quoted with embedded quotes escaped as `'"'"'`.
pub fn shlex_quote(name: &str) -> String {
    fn is_safe(b: u8) -> bool {
        matches!(
            b,
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'@' | b'%' | b'_' | b'+' | b'=' | b':' | b',' | b'.' | b'/' | b'-'
        )
    }
    if !name.is_empty() && name.bytes().all(is_safe) {
        return name.to_string();
    }
    let mut out = String::with_capacity(name.len() + 2);
    out.push('\'');
    for ch in name.chars() {
        if ch == '\'' {
            out.push_str("'\"'\"'");
        } else {
            out.push(ch);
        }
    }
    out.push('\'');
    out
}

/// Upstream `" ".join(shlex.quote(name) for name in names)`.
pub fn join_names(names: &[&str]) -> String {
    names
        .iter()
        .map(|n| shlex_quote(n))
        .collect::<Vec<_>>()
        .join(" ")
}

const POSTINST_TEMPLATE: &str = r#"#!/data/data/com.termux/files/usr/bin/sh
set -eu
PREFIX="${PREFIX:-/data/data/com.termux/files/usr}"
mkdir -p "$PREFIX/bin"
for name in __NAMES__; do
    link="$PREFIX/bin/$name"
    target="../lib/hermes-agent/bin/$name"
    if [ -L "$link" ] && [ "$(readlink "$link")" = "$target" ]; then
        continue
    fi
    if [ -e "$link" ] || [ -L "$link" ]; then
        printf 'Refusing to replace foreign launcher: %s\n' "$link" >&2
        exit 1
    fi
    ln -s "$target" "$link"
done
"#;

const PRERM_TEMPLATE: &str = r#"#!/data/data/com.termux/files/usr/bin/sh
set -eu
PREFIX="${PREFIX:-/data/data/com.termux/files/usr}"
case "${1:-remove}" in
    remove|deconfigure) ;;
    *) exit 0 ;;
esac
for name in __NAMES__; do
    link="$PREFIX/bin/$name"
    if [ -L "$link" ] && [ "$(readlink "$link")" = "../lib/hermes-agent/bin/$name" ]; then
        rm -f "$link"
    fi
done
"#;

/// Render `DEBIAN/postinst` for `names`.
pub fn render_postinst(names: &[&str]) -> String {
    POSTINST_TEMPLATE.replace("__NAMES__", &join_names(names))
}

/// Render `DEBIAN/prerm` for `names`.
pub fn render_prerm(names: &[&str]) -> String {
    PRERM_TEMPLATE.replace("__NAMES__", &join_names(names))
}

/// Mirror of upstream `write_maintainer_scripts`: write `control/postinst`
/// and `control/prerm`, then chmod both to `0o755` on unix.
pub fn write_maintainer_scripts(control: &Path, names: &[&str]) -> io::Result<()> {
    let postinst = control.join("postinst");
    let prerm = control.join("prerm");
    fs::write(&postinst, render_postinst(names))?;
    fs::write(&prerm, render_prerm(names))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::Permissions::from_mode(0o755);
        fs::set_permissions(&postinst, mode.clone())?;
        fs::set_permissions(&prerm, mode)?;
    }
    Ok(())
}
