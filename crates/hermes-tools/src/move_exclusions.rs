//! Sites the move rewrite leaves alone.
//!
//! PARITY: `scripts/move/exclusions.py` @ a6d60ed (140 LOC, ported 1:1).
//!
//! `EXCLUDED` rows are `(path, anchor, reason)`; `BY_HAND` rows are
//! `(path, anchor)`: a rewrite inside the anchored site is flagged as
//! `by-hand` instead. An excluded site is neither rewritten nor flagged, and
//! the run prints each reason once with its site count.
//!
//! `path` is the file's path before any move; it also matches the file's new
//! path after this move and the moves already in the compat MOVES table.
//! `anchor` is exact source text: every place it occurs is a site, widened to
//! the whole statement when it starts a `def`, `class`, assignment or
//! `return`. An empty anchor is the whole file. No line numbers, so a row
//! holds while the lines around the site shift, and a row whose anchor is
//! gone is flagged.
//!
//! TRANSLATION NOTES (Rust has no `ast`):
//! - `anchor_spans` matches upstream exactly for empty anchors, occurrence
//!   scanning (`str.find` from `at + 1`), line counting (`"\n"`), and column
//!   as the UTF-8 byte length of the line prefix (Python's
//!   `len(prefix.encode("utf-8"))`).
//! - Statement widening covers upstream's six node kinds
//!   (`FunctionDef`, `AsyncFunctionDef`, `ClassDef`, `Assign`, `AnnAssign`,
//!   `Return`) via a bracket/triple-quote-aware scanner: the header colon at
//!   depth 0 ends a `def`/`class` header, the logical line (brackets,
//!   triple-quotes, trailing `\`) ends an assignment/`return`, and a
//!   `def`/`class` body ends at the first dedented code line. Decorators stay
//!   outside the span exactly like upstream (`lineno` is the `def` line).
//! - Whole-file SyntaxError fallback: unbalanced triple-quotes/brackets, a
//!   `def`/`class` header without its depth-0 colon, or a module-level
//!   `return` yields no widening (empty statement table), mirroring
//!   `ast.parse` raising and `tree = None`.
//! - DIVERGENCE (documented): full CPython syntax validation is out of scope.
//!   A file that CPython rejects for a reason the lightweight check does not
//!   model (e.g. an indented `return` outside any `def`, bad indentation, a
//!   call-target assignment) may still widen where upstream widens nothing.
//!   All valid-Python inputs used by the move tool match exactly.

use std::collections::HashMap;

/// Called by shipped updaters and installers of earlier releases.
pub const SHIPPED: &str = "called by shipped updaters and installers of earlier releases";
/// Text persisted into units, launchers, desktop entries and the Codex MCP config that outlive this tree.
pub const PERSISTED: &str =
    "text persisted into units, launchers, desktop entries and the Codex MCP config that outlive this tree";
/// Matches processes started before the move by their old command line.
pub const IDENTITY: &str = "matches processes started before the move by their old command line";
/// Frozen code for historical updaters.
pub const FROZEN: &str = "frozen code for historical updaters";
/// Torn-update fallback that reads the directory a killed update moved aside.
pub const TORN_UPDATE: &str = "torn-update fallback that reads the directory a killed update moved aside";
/// A test of how old top-level names resolve, so it names them on purpose.
pub const OLD_NAMES: &str = "a test of how old top-level names resolve, so it names them on purpose";
/// Run with a checkout from before the move on PYTHONPATH, so it imports that checkout's names.
pub const LEGACY_CHECKOUT: &str =
    "run with a checkout from before the move on PYTHONPATH, so it imports that checkout's names";

/// Reasons whose sites keep module names that tests may mirror: those names are flagged in test argv, not rewritten.
pub const KEPT_NAMES: [&str; 3] = [SHIPPED, PERSISTED, IDENTITY];

/// Excluded sites: `(path, anchor, reason)`.
pub const EXCLUDED: &[(&str, &str, &str)] = &[
    ("hermes_cli/_old_updater.py", "", FROZEN),
    ("tests/compat/old_updater_dependencies.py", "", FROZEN),
    ("tests/gateway/fixtures/legacy_bot_mailbox.py", "", LEGACY_CHECKOUT),
    ("hermes_cli/_launchers.py", "def runtime_command(", PERSISTED),
    ("hermes_cli/_launchers.py", "_CLOSURE_REPAIR = \"\"\"\\", PERSISTED),
    ("hermes_cli/_launchers.py", "return (\n        # The repair's own stdlib", PERSISTED),
    ("hermes_cli/_launchers.py", "def print_runtime_command(", PERSISTED),
    ("hermes_bootstrap.py", "def _settle_interrupted_update(", TORN_UPDATE),
    (
        ".github/actions/plugin-validate/action.yml",
        "\"$_VALIDATOR_PYTHON\" -I -m hermes_cli.main plugins validate \"$_PLUGIN_PATH\"",
        SHIPPED,
    ),
    (
        "apps/bootstrap-installer/src-tauri/src/update.rs",
        "if install_root.join(\"hermes_cli/_launchers.py\").is_file() {",
        SHIPPED,
    ),
    (
        "apps/desktop/electron/desktop-uninstall.ts",
        "return ['-m', 'hermes_cli.uninstall', '--mode', mode]",
        SHIPPED,
    ),
    (
        "apps/desktop/electron/main.ts",
        "return directoryExists(root) && fileExists(path.join(root, 'hermes_cli', 'main.py'))",
        SHIPPED,
    ),
    (
        "apps/desktop/electron/main.ts",
        "script: path.join(root, 'hermes_cli', 'backup_sqlite.py'),",
        SHIPPED,
    ),
    (
        "apps/desktop/electron/main.ts",
        "['-m', 'hermes_cli.main', 'uninstall', '--gui-summary'],",
        SHIPPED,
    ),
    (
        "apps/desktop/electron/source-backend.ts",
        "if (!existsSync(path.join(root, 'hermes_cli', 'main.py'))) {",
        SHIPPED,
    ),
    (
        "apps/desktop/electron/source-backend.ts",
        "args: ['-m', 'hermes_cli.main', ...args],",
        SHIPPED,
    ),
    (
        "apps/desktop/electron/updater-process.ts",
        "if (!stagedFileExists(path.join(updateRoot, 'hermes_cli', '_launchers.py'))) {",
        SHIPPED,
    ),
    (
        "apps/desktop/electron/updater-process.ts",
        "if (root && existsSync(path.join(root, 'hermes_cli', 'main.py'))) {",
        SHIPPED,
    ),
    (
        "apps/desktop/electron/updater/checkout-source.ts",
        "? ['--run-module', 'hermes_cli.source_check']",
        SHIPPED,
    ),
    (
        "apps/desktop/electron/updater/checkout-source.ts",
        "'from pathlib import Path; import runpy; p = Path(\"hermes_cli/source_check.py\"); entry = runpy.run_path(str(p)).get(\"main\") if p.is_file() else None; entry() if callable(entry) else print(\"null\")'",
        SHIPPED,
    ),
    (
        "apps/desktop/electron/updater/state-db-preflight.ts",
        "const args: string[] = launcher ? ['--run-module', 'hermes_cli.backup_sqlite', home] : ['-I', '-S', script, home]",
        SHIPPED,
    ),
    (
        "apps/desktop/electron/windows-hermes-path.ts",
        "args: ['-m', 'hermes_cli.main', ...backendArgs],",
        SHIPPED,
    ),
    (
        "apps/desktop/electron/windows-runtime-command.ts",
        "return [runtime.hermesPath, '--run-module', 'hermes_cli.windows_ssh_runtime', operation, ...args]",
        SHIPPED,
    ),
    ("gateway/status.py", "def _read_process_cmdline(", IDENTITY),
    ("gateway/status.py", "def _record_looks_like_gateway(", IDENTITY),
    ("gateway/status.py", "def profile_flag_value(", IDENTITY),
    ("gateway/status.py", "def _record_matches_live_gateway_pid(", IDENTITY),
    ("hermes_cli/_launchers.py", "def installation_command(", PERSISTED),
    ("hermes_cli/_launchers.py", "\"hermes\": (\"hermes_cli.main\", \"main\"),", PERSISTED),
    ("hermes_cli/_launchers.py", "\"hermes-acp\": (\"acp_adapter.entry\", \"main\"),", PERSISTED),
    (
        "hermes_cli/_launchers.py",
        "\"        from hermes_cli import _early_recovery\\n\"",
        PERSISTED,
    ),
    (
        "hermes_cli/_launchers.py",
        "\"    from hermes_cli._launchers import print_runtime_command\\n\"",
        PERSISTED,
    ),
    ("hermes_cli/_launchers.py", "\"    import hermes_bootstrap\\n\"", PERSISTED),
    (
        "hermes_cli/_launchers.py",
        "command = ([str(root / \".hermes/bin/hermes\"), \"--run-module\", \"run_agent\"]",
        PERSISTED,
    ),
    ("hermes_cli/_subprocess_compat.py", "def _text_names_hermes(", IDENTITY),
    (
        "hermes_cli/codex_runtime_plugin_migration.py",
        "\"args\": [\"-P\", \"-m\", \"agent.transports.hermes_tools_mcp_server\"],",
        PERSISTED,
    ),
    (
        "hermes_cli/container_boot.py",
        "if any(\"main-wrapper.sh\" in part for part in argv):",
        IDENTITY,
    ),
    ("hermes_cli/dashboard_procs.py", "def _dashboard_subcommand_index(", IDENTITY),
    (
        "hermes_cli/data_cleanup.py",
        "if (canonical / \"hermes_cli\" / \"__init__.py\").is_file():",
        SHIPPED,
    ),
    (
        "hermes_cli/gateway.py",
        "if (parent.name() or \"\").lower() == \"services.exe\":",
        IDENTITY,
    ),
    (
        "hermes_cli/gateway.py",
        "_LEGACY_UNIT_EXECSTART_MARKERS: tuple[str, ...] = (",
        IDENTITY,
    ),
    (
        "hermes_cli/gateway.py",
        "cleanup = installation_command(project_root, module=\"gateway.cgroup_cleanup\",",
        PERSISTED,
    ),
    (
        "hermes_cli/gateway.py",
        "stop_mark = installation_command(project_root, module=\"gateway.systemd_stop_mark\",",
        PERSISTED,
    ),
    (
        "hermes_cli/gateway_connections_ssh_remote.py",
        "raw=open(f\"/proc/{{pid}}/cmdline\",\"rb\").read()",
        IDENTITY,
    ),
    (
        "hermes_cli/gateway_launchd.py",
        "module=\"hermes_cli.stderr_timestamp\", python=_gw().get_python_path())",
        PERSISTED,
    ),
    (
        "hermes_cli/gateway_windows.py",
        "argv = [python_exe, \"-m\", \"hermes_cli.main\"]",
        PERSISTED,
    ),
    (
        "hermes_cli/linux_desktop_entry.py",
        "argv = [interpreter, \"-m\", \"hermes_cli.main\", *_desktop_argv_tail(project_root)]",
        PERSISTED,
    ),
    (
        "hermes_cli/main_dashboard.py",
        "if cmdline is not None and _norm(list(cmdline)) == _norm(argv):",
        IDENTITY,
    ),
    (
        "hermes_cli/main_desktop.py",
        "return release_dir in Path(proc.exe()).resolve().parents",
        IDENTITY,
    ),
    ("hermes_cli/main_desktop.py", "exe = proc.info.get(\"exe\") or \"\"", IDENTITY),
    (
        "hermes_cli/source_completion.py",
        "if not (root / \"hermes_cli/source_completion.py\").is_file():",
        SHIPPED,
    ),
    (
        "hermes_cli/update_cmd_windows.py",
        "\"hermes_cli.main\" in cmdline_low and (root_prefix in cmdline_low or _cwd_prefix(proc).startswith(root_prefix))",
        IDENTITY,
    ),
    (
        "hermes_cli/update_cmd_windows.py",
        "return \"hermes_cli.main\" in (cmdline or \"\").lower() and _hermes_holder_subcommand(cmdline) in _BACKEND_PURPOSES",
        IDENTITY,
    ),
    (
        "hermes_cli/update_completion.py",
        "str(root / \"hermes_cli/update_completion.py\"),",
        SHIPPED,
    ),
    (
        "hermes_cli/update_handoff.py",
        "return [str(post_swap_python()), \"-m\", \"hermes_cli.main\", \"update\", *argv_tail,",
        SHIPPED,
    ),
    (
        "hermes_cli/update_owning_install.py",
        "owner = venv.parent if (venv.parent / \"hermes_cli\" / \"main.py\").is_file() else _pm_environment_owner(venv)",
        SHIPPED,
    ),
    (
        "hermes_cli/update_owning_install.py",
        "if install_key(owner) != state.name or not (owner / \"hermes_cli\" / \"main.py\").is_file():",
        SHIPPED,
    ),
    (
        "hermes_cli/update_owning_install.py",
        "code = subprocess.call([sys.executable, \"-m\", \"hermes_cli.main\", *sys.argv[1:]], cwd=owner, env=env)",
        SHIPPED,
    ),
    ("persistence/sqlite/_state/holders.py", "def _argv_scoped_to_other_home(", IDENTITY),
    ("scripts/code_health/py_rules.py", "def argv_identity(", IDENTITY),
    (
        "scripts/desktop-update/posix.sh",
        "UPDATE_INVOKE=(\"$bin/python\" -m hermes_cli.main)",
        SHIPPED,
    ),
    (
        "scripts/desktop-update/posix.sh",
        "if [ -f \"$INSTALL_ROOT/hermes_cli/_launchers.py\" ]; then",
        SHIPPED,
    ),
    ("scripts/desktop-update/runtime.ps1", "[string]$Module = 'hermes_cli.main'", SHIPPED),
    (
        "scripts/desktop-update/runtime.ps1",
        "if (Test-Path -LiteralPath (Join-Path $InstallRoot 'hermes_cli/_launchers.py') -PathType Leaf) {",
        SHIPPED,
    ),
    (
        "scripts/desktop-update/windows.ps1",
        "$verifyCommand = @(Get-HermesRuntimeCommand -InstallRoot $InstallRoot -Module 'hermes_cli.desktop_update_verify')",
        SHIPPED,
    ),
    (
        "scripts/install.ps1",
        "$completionArgs = @('-I', '-B', '-X', 'utf8', 'hermes_cli/source_completion.py', '--source', $InstallDir)",
        SHIPPED,
    ),
    (
        "scripts/install.ps1",
        "Invoke-Logged \"Publishing the hermes command\" { & $bootPy -I -X utf8 hermes_cli/_launchers.py $binDir }",
        SHIPPED,
    ),
    (
        "scripts/install.sh",
        "\"$boot_py\" -I -B -X utf8 hermes_cli/source_completion.py \"${args[@]}\") \\",
        SHIPPED,
    ),
    (
        "setup-hermes.sh",
        "if ! \"$boot_py\" -I -X utf8 hermes_cli/_launchers.py \"$bin_dir\"; then",
        SHIPPED,
    ),
    ("tests/hermes_cli/test_stale_root_module_bridge.py", "def pre_handoff_purge(", OLD_NAMES),
    (
        "tests/test_hermes_bootstrap.py",
        "program = r\"\"\"\nimport importlib.util, os, sys\nfrom importlib.abc import MetaPathFinder",
        OLD_NAMES,
    ),
    (
        "tools/mcp/lifecycle.py",
        "\"tui_gateway.slash_worker\", \"tui_gateway.entry\",",
        IDENTITY,
    ),
    (
        "tui_gateway/host_supervisor.py",
        "return \"tui_gateway.compute_host\" in _pid_command(pid)",
        IDENTITY,
    ),
    (
        "scripts/build/launcher_wrapper.py",
        "importlib.import_module(\"hermes_bootstrap\")",
        PERSISTED,
    ),
];

/// By-hand sites: `(path, anchor)`.
pub const BY_HAND: &[(&str, &str)] = &[
    (
        "cron/lifecycle_guard.py",
        "r\"|(?:\\b(?:p?kill|taskkill|stop-process)\\b[^\\n]*\\bhermes\\b[^\\n]*\\bgateway)\"",
    ),
    (
        "cron/lifecycle_guard.py",
        "_GATEWAY_CMDLINE_TOKEN_RE = re.compile(r\"(?i)hermes_cli|\\bhermes\\b[^\\n]*\\bgateway\\b|\\bgateway\\b[^\\n]*\\bhermes\\b\")",
    ),
    ("gateway/status.py", "def _gateway_command_subcommand("),
    ("gateway/status.py", "entry = sys.modules.get(\"hermes_cli.main\")"),
    (
        "gateway/status_inline_source.py",
        "r\"\\s*from\\s+(?P<target>hermes_cli\\.main)\\s+import\\s+main\\s*;\\s*sys\\.exit\\(\\s*main\\(\\)\\s*\\)\")),",
    ),
    (
        "hermes_cli/gateway_runtime_service_identity.py",
        "module = next((name for name in (",
    ),
    ("hermes_cli/profiles.py", "_HERMES_ARGV_MARKERS = ("),
    ("hermes_cli/update_cmd_windows.py", "def _is_entry("),
    (
        "hermes_cli/update_receipt.py",
        "if (parent / \"hermes_cli\" / \"main.py\").is_file():",
    ),
    (
        "hermes_cli/windows_ssh_runtime.py",
        "launches_module = logical_argv[1:3] == [\"-m\", \"hermes_cli.main\"]",
    ),
    ("persistence/sqlite/_state/holders.py", "_HERMES_PYTHON_MODULES = frozenset({"),
    (
        "tools/skill_lock.py",
        "if verb == \"hermes\" or (verb.startswith(\"python\") and \"hermes_cli.main\" in args):",
    ),
];

/// First and last line of every site `anchor` marks in `source`.
///
/// Empty anchor is the whole file `(1, newline count + 1)`. Otherwise every
/// occurrence is widened to the whole statement when it starts a `def`,
/// `class`, assignment or `return`, exactly like upstream's `ast` table of
/// `(lineno, col_offset) -> end_lineno` with `col_offset` in UTF-8 bytes.
pub fn anchor_spans(source: &str, anchor: &str) -> Vec<(usize, usize)> {
    if anchor.is_empty() {
        return vec![(1, source.matches('\n').count() + 1)];
    }
    let statements = statement_end_lines(source);
    let mut spans = Vec::new();
    let mut start = 0usize;
    while start <= source.len() {
        let rest = &source[start..];
        let Some(rel) = rest.find(anchor) else { break };
        let at = start + rel;
        let line = source[..at].matches('\n').count() + 1;
        let line_start = source[..at].rfind('\n').map(|i| i + 1).unwrap_or(0);
        let column = source[line_start..at].len();
        let anchor_lines = anchor.matches('\n').count();
        let base_end = line + anchor_lines;
        let end = statements.get(&(line, column)).copied().unwrap_or(base_end).max(base_end);
        spans.push((line, end));
        // Upstream resumes at `at + 1`; the anchor starts with ASCII so the
        // next byte is always a char boundary.
        start = at + 1;
    }
    spans
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Triple {
    Double3,
    Single3,
}

impl Triple {
    fn token(self) -> &'static str {
        match self {
            Triple::Double3 => "\"\"\"",
            Triple::Single3 => "'''",
        }
    }
}

/// Scan one physical line, tracking triple-quoted strings and bracket depth.
///
/// Returns `(code_end, out_triple, out_depth)`: `code_end` is the byte index
/// where a `#` comment starts outside strings (or the line length when there
/// is none). Backslash escapes are honored inside single-line strings and
/// before triple terminators.
fn scan_line(line: &str, triple_in: Option<Triple>, depth_in: i32) -> (usize, Option<Triple>, i32) {
    let bytes = line.as_bytes();
    let mut i = 0usize;
    let mut triple = triple_in;
    let mut depth = depth_in;
    // Only track single-line strings when outside a triple string.
    let mut single: Option<u8> = None;
    let mut code_end: Option<usize> = None;
    while i < bytes.len() {
        if let Some(q) = triple {
            let tok = q.token().as_bytes();
            if bytes[i..].starts_with(tok) && !is_escaped(bytes, i) {
                triple = None;
                i += tok.len();
                continue;
            }
            i += 1;
            continue;
        }
        if let Some(q) = single {
            if bytes[i] == b'\\' {
                i += 2.min(bytes.len().saturating_sub(i).max(1));
                continue;
            }
            if bytes[i] == q {
                single = None;
            }
            i += 1;
            continue;
        }
        if bytes[i..].starts_with(b"\"\"\"") {
            triple = Some(Triple::Double3);
            i += 3;
            continue;
        }
        if bytes[i..].starts_with(b"'''") {
            triple = Some(Triple::Single3);
            i += 3;
            continue;
        }
        match bytes[i] {
            b'#' => {
                code_end = Some(i);
                break;
            }
            b'\'' | b'"' => {
                single = Some(bytes[i]);
                i += 1;
            }
            b'(' | b'[' | b'{' => {
                depth += 1;
                i += 1;
            }
            b')' | b']' | b'}' => {
                depth -= 1;
                i += 1;
            }
            b'\\' => {
                i += 2.min(bytes.len().saturating_sub(i).max(1));
            }
            _ => i += 1,
        }
    }
    (code_end.unwrap_or(bytes.len()), triple, depth)
}

fn is_escaped(bytes: &[u8], at: usize) -> bool {
    let mut backslashes = 0usize;
    let mut i = at;
    while i > 0 {
        i -= 1;
        if bytes[i] == b'\\' {
            backslashes += 1;
        } else {
            break;
        }
    }
    backslashes % 2 == 1
}

fn indent_len(line: &str) -> usize {
    line.bytes().take_while(|&b| b == b' ' || b == b'\t').count()
}

/// Strip the trailing `#` comment outside strings; returns the code prefix.
fn code_part<'a>(line: &'a str, triple_in: Option<Triple>, depth_in: i32) -> &'a str {
    let (code_end, _, _) = scan_line(line, triple_in, depth_in);
    &line[..code_end]
}

fn starts_word(code: &str, word: &str) -> bool {
    if let Some(rest) = code.strip_prefix(word) {
        match rest.chars().next() {
            None => true,
            Some(c) => matches!(c, ' ' | '\t' | '(' | ':' | '\n' | '\r'),
        }
    } else {
        false
    }
}

fn starts_return(code_trimmed: &str) -> bool {
    if let Some(rest) = code_trimmed.strip_prefix("return") {
        match rest.chars().next() {
            None => true,
            Some(c) => matches!(
                c,
                ' ' | '\t' | '(' | ':' | '\n' | '\r' | ';' | '#' | '"' | '\'' | '[' | '{' | '-' | '+' | '~'
            ),
        }
    } else {
        false
    }
}

/// Whole-file validity mirroring `ast.parse`: any structural failure means
/// the upstream tree is `None` and no site widens.
fn file_is_valid(lines: &[&str]) -> bool {
    let mut triple: Option<Triple> = None;
    let mut depth: i32 = 0;
    for line in lines {
        // Module-level `return` is always a SyntaxError in Python.
        if triple.is_none() && depth == 0 {
            let code = code_part(line, triple, depth);
            let trimmed = code.trim_start();
            if starts_return(trimmed) {
                let indent = indent_len(line);
                if indent == 0 {
                    return false;
                }
            }
        }
        let (_, next_triple, next_depth) = scan_line(line, triple, depth);
        // A `def`/`class` header must terminate in a depth-0 colon; a missing
        // colon is a SyntaxError. Detect eagerly per header below in the map
        // builder, but a line that opens a header shape without any colon at
        // all on a single-line def is already invalid when brackets balance.
        triple = next_triple;
        depth = next_depth;
        if depth < 0 {
            return false;
        }
    }
    if triple.is_some() || depth != 0 {
        return false;
    }
    // Trailing backslash outside strings continues a logical line past EOF.
    if let Some(last) = lines.last() {
        // Recompute the start state of the last line.
        let mut t: Option<Triple> = None;
        let mut d: i32 = 0;
        for line in &lines[..lines.len() - 1] {
            let (_, nt, nd) = scan_line(line, t, d);
            t = nt;
            d = nd;
        }
        let (code_end, _, _) = scan_line(last, t, d);
        // Re-scan from scratch for the last line state is complex; approximate:
        // a final odd backslash in code means continuation past EOF.
        let code = &last[..code_end.min(last.len())];
        let trimmed_end = code.trim_end();
        if trimmed_end.as_bytes().last() == Some(&b'\\') {
            let bytes = trimmed_end.as_bytes();
            let mut count = 0usize;
            for &b in bytes.iter().rev() {
                if b == b'\\' {
                    count += 1;
                } else {
                    break;
                }
            }
            if count % 2 == 1 {
                return false;
            }
        }
    }
    true
}

fn find_header_colon(
    lines: &[&str],
    start_idx: usize,
    triple_at_start: Option<Triple>,
    depth_at_start: i32,
) -> Option<usize> {
    let mut triple = triple_at_start;
    let mut depth = depth_at_start;
    for idx in start_idx..lines.len() {
        let line = lines[idx];
        let bytes = line.as_bytes();
        let mut i = 0usize;
        let mut single: Option<u8> = None;
        while i < bytes.len() {
            if let Some(q) = triple {
                let tok = q.token().as_bytes();
                if bytes[i..].starts_with(tok) && !is_escaped(bytes, i) {
                    triple = None;
                    i += tok.len();
                    continue;
                }
                i += 1;
                continue;
            }
            if let Some(q) = single {
                if bytes[i] == b'\\' {
                    i += 2.min(bytes.len().saturating_sub(i).max(1));
                    continue;
                }
                if bytes[i] == q {
                    single = None;
                }
                i += 1;
                continue;
            }
            if bytes[i..].starts_with(b"\"\"\"") {
                triple = Some(Triple::Double3);
                i += 3;
                continue;
            }
            if bytes[i..].starts_with(b"'''") {
                triple = Some(Triple::Single3);
                i += 3;
                continue;
            }
            match bytes[i] {
                b'#' => break,
                b'\'' | b'"' => {
                    single = Some(bytes[i]);
                    i += 1;
                }
                b'(' | b'[' | b'{' => {
                    depth += 1;
                    i += 1;
                }
                b')' | b']' | b'}' => {
                    depth -= 1;
                    i += 1;
                }
                b':' => {
                    if depth == depth_at_start {
                        // A `:` at the header depth ends the header unless it
                        // is `:=` (walrus) or part of a slice `::`.
                        let next = bytes.get(i + 1).copied();
                        let prev = if i > 0 { Some(bytes[i - 1]) } else { None };
                        if next == Some(b'=') || next == Some(b':') || prev == Some(b':') {
                            i += 1;
                            continue;
                        }
                        return Some(idx);
                    }
                    i += 1;
                }
                _ => i += 1,
            }
        }
        if triple.is_none() && depth == depth_at_start {
            // End of this physical line without finding the colon; keep
            // scanning (multiline header). A blank/comment-only continuation
            // is fine.
        }
        if depth < depth_at_start {
            return None;
        }
    }
    None
}

/// End of the logical line starting at `start_idx` (brackets, triple-quotes,
/// trailing backslash). Returns the 1-based end line, or `None` when the
/// construct never closes (caller treats the file as invalid).
fn logical_end(
    lines: &[&str],
    start_idx: usize,
    triple_at_start: Option<Triple>,
    depth_at_start: i32,
) -> Option<usize> {
    let mut triple = triple_at_start;
    let mut depth = depth_at_start;
    for idx in start_idx..lines.len() {
        let line = lines[idx];
        let (code_end, next_triple, next_depth) = scan_line(line, triple, depth);
        let code = &line[..code_end];
        triple = next_triple;
        depth = next_depth;
        if triple.is_some() || depth > depth_at_start {
            continue;
        }
        if depth < depth_at_start {
            return None;
        }
        // Depth balanced and outside strings: a trailing odd backslash in
        // code continues the logical line.
        let trimmed = code.trim_end();
        if let Some(last) = trimmed.as_bytes().last() {
            if *last == b'\\' {
                let mut count = 0usize;
                for &b in trimmed.as_bytes().iter().rev() {
                    if b == b'\\' {
                        count += 1;
                    } else {
                        break;
                    }
                }
                if count % 2 == 1 {
                    continue;
                }
            }
        }
        return Some(idx + 1);
    }
    None
}

fn is_assignment_statement(code_trimmed: &str) -> bool {
    // `code_trimmed` is already comment-stripped and left-trimmed.
    let bytes = code_trimmed.as_bytes();
    let mut i = 0usize;
    let mut single: Option<u8> = None;
    let mut depth: i32 = 0;
    while i < bytes.len() {
        match single {
            Some(q) => {
                if bytes[i] == b'\\' {
                    i += 2;
                    continue;
                }
                if bytes[i] == q {
                    single = None;
                }
                i += 1;
                continue;
            }
            None => {}
        }
        if bytes[i..].starts_with(b"\"\"\"") || bytes[i..].starts_with(b"'''") {
            // A triple quote on the statement line starts a multiline string;
            // any `=` before it already decided the outcome, and any `=`
            // after it is string content.
            break;
        }
        match bytes[i] {
            b'\'' | b'"' => {
                single = Some(bytes[i]);
                i += 1;
            }
            b'(' | b'[' | b'{' => {
                depth += 1;
                i += 1;
            }
            b')' | b']' | b'}' => {
                depth -= 1;
                i += 1;
            }
            b'=' if depth == 0 => {
                let prev = if i > 0 { Some(bytes[i - 1]) } else { None };
                let next = bytes.get(i + 1).copied();
                if next == Some(b'=') {
                    i += 2;
                    continue;
                }
                if matches!(prev, Some(b'!' | b'<' | b'>' | b':' | b'=')) {
                    i += 1;
                    continue;
                }
                if matches!(next, Some(b'>')) {
                    i += 1;
                    continue;
                }
                // `->` return annotation contains no `=`; `=>` is invalid
                // Python, so treat a bare `=` as assignment.
                let left = code_trimmed[..i].trim();
                if left.is_empty() {
                    i += 1;
                    continue;
                }
                return true;
            }
            _ => i += 1,
        }
    }
    // Possible `x: T` annotation without a value (AnnAssign).
    is_bare_annotation(code_trimmed)
}

fn is_bare_annotation(code_trimmed: &str) -> bool {
    // Skip control-flow and declaration lines where `:` is not an annotation.
    for kw in ["def ", "class ", "if ", "elif ", "else", "for ", "while ", "with ", "try", "except", "finally"] {
        if code_trimmed == kw.trim_end() || code_trimmed.starts_with(kw) {
            return false;
        }
    }
    if code_trimmed.starts_with('@')
        || code_trimmed.starts_with("return")
        || code_trimmed.starts_with("import ")
        || code_trimmed.starts_with("from ")
    {
        return false;
    }
    let bytes = code_trimmed.as_bytes();
    let mut i = 0usize;
    let mut single: Option<u8> = None;
    let mut depth: i32 = 0;
    while i < bytes.len() {
        if let Some(q) = single {
            if bytes[i] == b'\\' {
                i += 2;
                continue;
            }
            if bytes[i] == q {
                single = None;
            }
            i += 1;
            continue;
        }
        match bytes[i] {
            b'\'' | b'"' => {
                single = Some(bytes[i]);
                i += 1;
            }
            b'(' | b'[' | b'{' => {
                depth += 1;
                i += 1;
            }
            b')' | b']' | b'}' => {
                depth -= 1;
                i += 1;
            }
            b':' if depth == 0 => {
                let next = bytes.get(i + 1).copied();
                let prev = if i > 0 { Some(bytes[i - 1]) } else { None };
                if next == Some(b'=') || next == Some(b':') || prev == Some(b':') {
                    i += 1;
                    continue;
                }
                let left = code_trimmed[..i].trim();
                let right = code_trimmed[i + 1..].trim();
                if right.is_empty() {
                    return false;
                }
                // Annotated name: `name`, `a.b`, `a[0]` (no spaces/parens).
                if !left.is_empty()
                    && left.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'.' || b == b'[' || b == b']')
                    && left.bytes().next().is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
                {
                    return true;
                }
                return false;
            }
            _ => i += 1,
        }
    }
    false
}

/// Map `(1-based line, UTF-8 byte column) -> end line` for the six widened
/// statement kinds. Empty when the file is not valid Python.
fn statement_end_lines(source: &str) -> HashMap<(usize, usize), usize> {
    let lines: Vec<&str> = source.split('\n').collect();
    let mut out: HashMap<(usize, usize), usize> = HashMap::new();
    if !file_is_valid(&lines) {
        return out;
    }
    // Track triple/depth state at each line start for correct statement-start
    // detection.
    let mut triple: Option<Triple> = None;
    let mut depth: i32 = 0;
    // Per-line start states (needed by forward scanners).
    let mut starts: Vec<(Option<Triple>, i32)> = Vec::with_capacity(lines.len());
    for line in &lines {
        starts.push((triple, depth));
        let (_, next_triple, next_depth) = scan_line(line, triple, depth);
        triple = next_triple;
        depth = next_depth;
    }
    for (idx, line) in lines.iter().enumerate() {
        let line_no = idx + 1;
        let (triple_at, depth_at) = starts[idx];
        if triple_at.is_some() || depth_at != 0 {
            continue;
        }
        let code = code_part(line, triple_at, depth_at);
        if code.trim().is_empty() {
            continue;
        }
        let indent = indent_len(line);
        let trimmed = code.trim_start();
        // Skip decorators; the `def` line itself carries the span upstream.
        if trimmed.starts_with('@') {
            continue;
        }
        let is_def = trimmed.starts_with("def ")
            || trimmed.starts_with("async def ")
            || trimmed.starts_with("class ");
        // `async def` has the statement column at `def`, like `ast`
        // (`col_offset` points at `def`, not `async`).
        let (key_col, def_kind) = if trimmed.starts_with("async def ") {
            (indent + "async ".len(), true)
        } else if is_def {
            (indent, true)
        } else {
            (indent, false)
        };
        if def_kind {
            let Some(header_idx) = find_header_colon(&lines, idx, triple_at, depth_at) else {
                // Missing colon: the whole file is invalid Python; upstream
                // parses nothing.
                return HashMap::new();
            };
            let header_line = lines[header_idx];
            // Recompute state up to the colon to test for a same-line body.
            // Approximate: code after the header colon on its line.
            let header_end_line_no = header_idx + 1;
            // Find the header colon's code remainder on its line.
            let body_on_same_line = {
                // Scan the header line for its depth-0 colon and check the tail.
                let bytes = header_line.as_bytes();
                let mut i = 0usize;
                let mut single: Option<u8> = None;
                let mut d: i32 = starts[header_idx].1;
                let mut t = starts[header_idx].0;
                let mut colon_at: Option<usize> = None;
                while i < bytes.len() {
                    if let Some(q) = t {
                        let tok = q.token().as_bytes();
                        if bytes[i..].starts_with(tok) && !is_escaped(bytes, i) {
                            t = None;
                            i += tok.len();
                            continue;
                        }
                        i += 1;
                        continue;
                    }
                    if let Some(q) = single {
                        if bytes[i] == b'\\' {
                            i += 2.min(bytes.len() - i);
                            continue;
                        }
                        if bytes[i] == q {
                            single = None;
                        }
                        i += 1;
                        continue;
                    }
                    if bytes[i..].starts_with(b"\"\"\"") {
                        t = Some(Triple::Double3);
                        i += 3;
                        continue;
                    }
                    if bytes[i..].starts_with(b"'''") {
                        t = Some(Triple::Single3);
                        i += 3;
                        continue;
                    }
                    match bytes[i] {
                        b'#' => break,
                        b'\'' | b'"' => {
                            single = Some(bytes[i]);
                            i += 1;
                        }
                        b'(' | b'[' | b'{' => {
                            d += 1;
                            i += 1;
                        }
                        b')' | b']' | b'}' => {
                            d -= 1;
                            i += 1;
                        }
                        b':' if d == starts[header_idx].1 => {
                            let next = bytes.get(i + 1).copied();
                            let prev = if i > 0 { Some(bytes[i - 1]) } else { None };
                            if next == Some(b'=') || next == Some(b':') || prev == Some(b':') {
                                i += 1;
                                continue;
                            }
                            colon_at = Some(i);
                            break;
                        }
                        _ => i += 1,
                    }
                }
                colon_at.is_some_and(|c| {
                    let tail = &header_line[c + 1..];
                    let (end, _, _) = scan_line(tail, t, d);
                    !tail[..end].trim().is_empty() && !tail[..end].trim_start().starts_with('#')
                })
            };
            if body_on_same_line {
                out.insert((line_no, key_col), header_end_line_no.max(line_no));
                continue;
            }
            // Body: first dedented code line ends the block.
            let base = indent;
            let mut last = header_end_line_no;
            let bt = starts.get(header_idx + 1).copied().unwrap_or((None, 0));
            let mut bd = bt.1;
            let mut btriple = bt.0;
            let mut j = header_idx + 1;
            while j < lines.len() {
                let l = lines[j];
                let (code_end, nt, nd) = scan_line(l, btriple, bd);
                let is_code = !l[..code_end].trim().is_empty();
                if btriple.is_some() || bd > 0 || nt.is_some() || nd > 0 {
                    // Inside a string or continuation: part of the body.
                    if is_code || btriple.is_some() {
                        last = j + 1;
                    } else if !l.trim().is_empty() {
                        last = j + 1;
                    }
                    btriple = nt;
                    bd = nd;
                    j += 1;
                    continue;
                }
                if !is_code {
                    btriple = nt;
                    bd = nd;
                    j += 1;
                    continue;
                }
                if indent_len(l) <= base {
                    break;
                }
                last = j + 1;
                btriple = nt;
                bd = nd;
                j += 1;
            }
            out.insert((line_no, key_col), last.max(line_no));
            continue;
        }
        if starts_return(trimmed) {
            // `return` outside any function is a SyntaxError; the validity
            // pass already rejects module-level (`indent == 0`) returns.
            // Widen to the logical line end.
            let Some(end) = logical_end(&lines, idx, triple_at, depth_at) else {
                return HashMap::new();
            };
            out.insert((line_no, indent), end);
            continue;
        }
        if is_assignment_statement(trimmed) {
            let Some(end) = logical_end(&lines, idx, triple_at, depth_at) else {
                return HashMap::new();
            };
            out.insert((line_no, indent), end);
        }
    }
    out
}
