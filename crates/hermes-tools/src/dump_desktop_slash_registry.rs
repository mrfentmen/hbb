//! Offline dump of the desktop slash-command surface, ported from
//! `scripts/dump_desktop_slash_registry.py` @ a6d60ed.
//!
//! Chosen name: `dump_desktop_slash_registry` (the script's leaf name; no
//! collision — `desktop_ui.rs` bridges desktop-gated tools and
//! `slash_confirm.rs` owns the confirm flow).
//!
//! Upstream renders `hermes_cli.commands.desktop_surface_registry()` as JSON
//! with `indent=2, sort_keys=True` plus a trailing newline, and `--check`
//! compares the committed file byte-for-byte (read as UTF-8-SIG, so a BOM
//! is ignored). `main` exits 0 on write/fresh, 1 on stale, 2 on usage.
//!
//! Seam: the command table is passed in as [`DesktopCommand`] slices. The
//! canonical `COMMAND_REGISTRY` lives in the `hermes-cli` lane, so this
//! module never hard-codes it and never imports Python. `serde_json` pretty
//! output plus `"\n"` matches the Python separators exactly for this value
//! domain (`"/name"` keys, string-or-null dispositions).
//!
//! Byte-parity notes: keys sort via `BTreeMap` (== `sort_keys=True`);
//! `Some("")` maps to `null` exactly like upstream's `cmd.desktop or None`;
//! committed text is compared after stripping one leading U+FEFF (==
//! `utf-8-sig` decode); the stale hint keeps the upstream em dash.

use std::collections::BTreeMap;
use std::path::Path;

/// Minimal shape of `hermes_cli.commands.CommandDef` used by the dump:
/// canonical name (no slash), aliases, and the `desktop` disposition.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DesktopCommand<'a> {
    pub name: &'a str,
    pub aliases: &'a [&'a str],
    pub desktop: Option<&'a str>,
}

/// `"/name"` (and every alias) -> `desktop` disposition for every command.
/// Later entries win a key collision, as in the upstream dict comprehension.
pub fn desktop_surface_registry(
    commands: &[DesktopCommand<'_>],
) -> BTreeMap<String, Option<String>> {
    let mut out = BTreeMap::new();
    for cmd in commands {
        let disposition = cmd
            .desktop
            .filter(|d| !d.is_empty())
            .map(|d| d.to_string());
        out.insert(format!("/{}", cmd.name), disposition.clone());
        for &alias in cmd.aliases.iter() {
            out.insert(format!("/{alias}"), disposition.clone());
        }
    }
    out
}

/// Render the registry exactly as the script writes the committed JSON.
pub fn render_registry(commands: &[DesktopCommand<'_>]) -> String {
    let registry = desktop_surface_registry(commands);
    let mut rendered =
        serde_json::to_string_pretty(&registry).expect("slash registry is JSON-serializable");
    rendered.push('\n');
    rendered
}

/// Strip one leading BOM, mirroring an upstream `utf-8-sig` read.
pub fn strip_bom(text: &str) -> &str {
    text.strip_prefix('\u{FEFF}').unwrap_or(text)
}

/// True when committed text matches the rendered registry byte-for-byte.
pub fn is_fresh(committed: &str, expected: &str) -> bool {
    strip_bom(committed) == expected
}

/// File form of [`is_fresh`]: a missing file is stale, mirroring upstream's
/// `committed = ""` fallback. UTF-8 errors propagate like upstream's decode.
pub fn check_file(out: &Path, expected: &str) -> std::io::Result<bool> {
    if !out.exists() {
        return Ok(false);
    }
    let committed = std::fs::read_to_string(out)?;
    Ok(is_fresh(&committed, expected))
}

/// Write the rendered registry (UTF-8, no BOM), like the script's `main`.
pub fn write_registry(out: &Path, expected: &str) -> std::io::Result<()> {
    std::fs::write(out, expected)
}

/// Exit for `check`: 0 fresh, 1 stale.
pub fn check_exit(committed: &str, expected: &str) -> i32 {
    if is_fresh(committed, expected) {
        0
    } else {
        1
    }
}

/// Exit for bad usage (`usage: ... [--check]`, stderr, return 2 upstream).
pub fn usage_exit() -> i32 {
    2
}

/// What `main(argv)` would do: `[]` writes, `["--check"]` checks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DumpAction {
    Check,
    Write,
    Usage,
}

pub fn classify_args(argv: &[&str]) -> DumpAction {
    match argv {
        [] => DumpAction::Write,
        ["--check"] => DumpAction::Check,
        _ => DumpAction::Usage,
    }
}

/// Usage line the script prints to stderr for any other argv.
pub fn usage_line() -> &'static str {
    "usage: dump_desktop_slash_registry.py [--check]"
}

fn display_under_root(out: &Path, root: &Path) -> String {
    out.strip_prefix(root)
        .map(|rel| rel.to_string_lossy().into_owned())
        .unwrap_or_else(|_| out.to_string_lossy().into_owned())
}

/// Stale hint on stderr; `rel` is root-relative when `out` is under `root`.
pub fn stale_hint(out: &Path, root: &Path) -> String {
    format!(
        "{} is stale \u{2014} run scripts/dump_desktop_slash_registry.py",
        display_under_root(out, root)
    )
}

/// Success line on stdout after writing.
pub fn wrote_line(out: &Path, root: &Path) -> String {
    format!("wrote {}", display_under_root(out, root))
}
