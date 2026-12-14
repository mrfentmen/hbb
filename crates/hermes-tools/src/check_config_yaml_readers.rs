//! Config-yaml reader guard, ported from
//! `scripts/check_config_yaml_readers.py` @ a6d60ed (261 LOC).
//!
//! Upstream fails when a user `config.yaml` is read by anything but the
//! config backend (`hermes_cli.config_backend` — `get_config_backend()` and
//! the path helpers there) so a non-file backend sees every reader. A direct
//! `open` / `read_text` / `yaml.safe_load` / `fast_safe_load` /
//! `load_yaml_file_readonly` / `stat` of a config path silently keeps reading
//! the local file — the reader twin of the writer class, which regrew each
//! time a new caller picked the raw primitive. Existence checks count: for a
//! backend whose user layer is not a local file, "no local config.yaml" must
//! never mean "use defaults". This module is the observable rule set: which
//! trees are scanned, which call shapes flag, the suppression marker with its
//! required reason, and the exit-code contract.
//!
//! PARITY: default trees, allowed files, foreign-config prefixes, dumper and
//! reader name sets, config-path and yaml-helper patterns, suppression
//! marker and reason gate, problem-message shape, and the missing-target (2)
//! / problems (1) / ok (0) exit codes.
//!
//! DOCUMENTED DIVERGENCES (same names as in module docs):
//! - Upstream parses Python with `ast` and inspects `Call` nodes with
//!   `get_source_segment`, tracking `config_names` per function/class scope
//!   with a fixpoint over assignments, annotations, walrus bindings, `for`
//!   targets, tuple unpacking, and `self.attr` class attributes. There is no
//!   Python parser in `std` and no new dependency is allowed here, so this is
//!   a line-oriented scan: config-bound names are collected file-globally
//!   with a fixpoint over assignment and `for` lines (order-independent like
//!   upstream, but scope-insensitive), trailing `#` comments are stripped
//!   string-aware, and the first argument is extracted with a paren-depth
//!   walk. A call whose callee and `(` split across lines, or whose first
//!   argument sits two or more lines below the call, is missed (upstream sees
//!   it). The checked-in tree keeps reader calls on one line; a one-line
//!   lookahead covers `name(` at end of line. File-global names are
//!   fail-closed (a function-local alias flags everywhere); the guard costs a
//!   suppression marker, not a missed backend read.
//! - `#` inside a triple-quoted string truncates the line (single/double
//!   quotes only are tracked). Prose mentioning `open(` inside a docstring
//!   can flag; the guard is fail-closed.
//! - `original_path()` / `current_path()` move-table lookups are identity
//!   here: at this pin none of `DEFAULT_TREES`, `ALLOWED_FILES`, or
//!   `FOREIGN_CONFIG_FILES` moved (see `hermes_agent/compat/moves.py`), so
//!   rel paths are matched directly.
//! - Upstream `scan_file` raises on unreadable / non-UTF8 files (only
//!   `SyntaxError` is caught). `scan_file_path` returns no findings on read
//!   or UTF-8 failure (total, fail-open); guarded trees are UTF-8.
//! - Upstream `main` prints to stderr/stdout. `evaluate` returns the exit
//!   code plus the same texts without I/O, so tests assert without capturing
//!   streams.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use regex::Regex;

/// Trees scanned when no explicit paths are given.
///
/// PARITY: `DEFAULT_TREES` (upstream lines 34-56), order preserved.
pub const DEFAULT_TREES: &[&str] = &[
    "hermes_cli",
    "agent",
    "gateway",
    "tui_gateway",
    "cron",
    "plugins",
    "tools",
    "browser",
    "speech",
    "approval",
    "bots",
    "terminal_backends",
    "acp_adapter",
    "pm",
    "cli.py",
    "utils",
    "hermes_constants.py",
    "hermes_logging.py",
    "hermes_time.py",
    "run_agent.py",
    "model_tools.py",
    "batch_runner.py",
];

/// Suppression marker: a true false positive carries this on the call's line.
///
/// PARITY: `SUPPRESS = "# config-reader: ok"` (upstream line 61). The escape
/// only counts with a reason after a dash (see `SUPPRESS_RE`).
pub const SUPPRESS_MARKER: &str = "# config-reader: ok";

/// The backend module and the on-disk primitives it wraps; never flagged.
///
/// PARITY: `ALLOWED_FILES = {ROOT / "hermes_cli/config_backend.py",
/// ROOT / "utils/files.py"}` (upstream line 58).
pub const ALLOWED_REL_PATHS: &[&str] = &["hermes_cli/config_backend.py", "utils/files.py"];

/// Modules whose `config_path` / `path` names are their OWN config file,
/// never a hermes config.yaml.
///
/// PARITY: `FOREIGN_CONFIG_FILES` (upstream lines 63-66).
pub const FOREIGN_CONFIG_PREFIXES: &[&str] =
    &["plugins/memory/openviking", "agent/proxy_sources/iron_proxy.py"];

/// Header printed when problems are found.
///
/// PARITY: upstream `main` line 233.
pub const PROBLEMS_HEADER: &str =
    "config.yaml must only be read through hermes_cli.config_backend:";

/// Trailing seam note on every problem line.
///
/// PARITY: `" — go through hermes_cli.config_backend"` (upstream `flag`).
pub const SEAM_NOTE: &str = "go through hermes_cli.config_backend";

/// Parameters that conventionally carry the user config path.
///
/// PARITY: `CONFIG_PARAM_NAMES` (upstream line 67).
pub const CONFIG_PARAM_NAMES: &[&str] = &["config_path", "cfg_path", "config_yaml_path"];

/// `receiver.name()` shapes that read a path object.
///
/// PARITY: `PATH_METHOD_READS` (upstream line 68).
pub const PATH_METHOD_READS: &[&str] =
    &["open", "read_text", "read_bytes", "stat", "exists", "is_file"];

/// Bare-function read shapes (plus yaml helpers, see `YAML_HELPER_RE`).
///
/// PARITY: `FUNC_READS` (upstream lines 69-74).
pub const FUNC_READS: &[&str] = &[
    "exists",
    "isfile",
    "open",
    "getmtime",
    "getsize",
    "stat",
    "load_yaml_file_readonly",
    "fast_safe_load",
    "safe_load",
    "safe_load_all",
    "full_load",
    "full_load_all",
    "unsafe_load",
    "unsafe_load_all",
    "load_all",
    "compose",
    "compose_all",
    "read_bytes_or_none",
    "file_digest",
    "copy",
    "copy2",
    "copyfile",
];

/// Keyword arguments that can carry the read path when no positional arg.
///
/// PARITY: `PATH_KEYWORDS` (upstream line 75).
pub const PATH_KEYWORDS: &[&str] = &["file", "path", "filename", "stream", "src", "fp"];

/// Bypass writers: config-path writes that must also route through the
/// backend writer seam.
///
/// PARITY: `BYPASS_WRITERS` (upstream line 76).
pub const BYPASS_WRITERS: &[&str] = &[
    "atomic_roundtrip_yaml_update",
    "atomic_roundtrip_yaml_save",
    "atomic_write_text",
];

static CONFIG_PATH_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"["']config\.yaml["']|\w*config_path\(\)"#).expect("config path re")
});

static SUPPRESS_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"# config-reader: ok\s*(?:—|--?)\s*\S").expect("suppress re")
});

static YAML_HELPER_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(load|read)_yaml|yaml_(load|read)").expect("yaml helper re")
});

static CALL_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?P<func>(?:[A-Za-z_][A-Za-z0-9_]*\.)*[A-Za-z_][A-Za-z0-9_]*)\s*\(")
        .expect("call re")
});

static IDENT_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"self\.[A-Za-z_][A-Za-z0-9_]*|[A-Za-z_][A-Za-z0-9_]*").expect("ident re")
});

static DEF_LINE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\s*(async\s+def|def)\b|.*\blambda\b").expect("def re"));

/// `true` for the backend module and the on-disk primitives it wraps.
///
/// PARITY: `ALLOWED_FILES` on `resolve()`d paths; suffix match keeps
/// `sub/utils/files.py` style mounts allowed like the writers guard.
pub fn is_allowed_file(rel_posix: &str) -> bool {
    ALLOWED_REL_PATHS.iter().any(|a| *a == rel_posix)
        || rel_posix.ends_with("/utils/files.py")
        || rel_posix.ends_with("/hermes_cli/config_backend.py")
}

/// `true` when `rel` is one of the foreign-config modules (or under the
/// foreign directory): their `config_path` is never a hermes config.yaml.
///
/// PARITY: `any(original == p or original.startswith(p + "/") ...)` with
/// `original_path` identity at this pin.
pub fn is_foreign_config(rel_posix: &str) -> bool {
    FOREIGN_CONFIG_PREFIXES
        .iter()
        .any(|p| *p == rel_posix || rel_posix.starts_with(&format!("{p}/")))
}

/// `true` when the expression text names a config path literal.
///
/// PARITY: `CONFIG_PATH_EXPR_RE` (upstream line 65).
pub fn config_path_matches(expr: &str) -> bool {
    CONFIG_PATH_RE.is_match(expr)
}

/// Upstream problem-line shape: `{rel}:{lineno}: {why} — {SEAM_NOTE}`.
pub fn format_problem(rel: &str, lineno: usize, why: &str) -> String {
    format!("{rel}:{lineno}: {why} — {SEAM_NOTE}")
}

/// `{target} does not exist: ...` text for a moved scan root.
///
/// PARITY: upstream `main` missing-target branch.
pub fn missing_message(target: &Path) -> String {
    format!(
        "{} does not exist: a scan target that moved would be skipped in silence",
        target.display()
    )
}

/// `check_config_yaml_readers: OK ({n} files)` stdout text.
///
/// PARITY: upstream `main` ok branch.
pub fn ok_message(file_count: usize) -> String {
    format!("check_config_yaml_readers: OK ({file_count} files)")
}

/// Code part of a line: cut at the first `#` outside single/double quotes.
/// Triple-quoted strings are not tracked (documented divergence).
fn code_without_comment(line: &str) -> &str {
    let mut in_single = false;
    let mut in_double = false;
    let mut escaped = false;
    for (i, ch) in line.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if ch == '\\' && (in_single || in_double) {
            escaped = true;
            continue;
        }
        if ch == '\'' && !in_double {
            in_single = !in_single;
            continue;
        }
        if ch == '"' && !in_single {
            in_double = !in_double;
            continue;
        }
        if ch == '#' && !in_single && !in_double {
            return &line[..i];
        }
    }
    line
}

/// First argument of a call starting after its opening `(`: scan with paren
/// depth (string-aware for `'`/`"` with backslash escapes) until the comma
/// at depth 1 or the paren that closes to depth 0.
fn extract_first_arg(after_paren: &str) -> String {
    let mut depth = 1i32;
    let mut out = String::new();
    let mut in_single = false;
    let mut in_double = false;
    let mut escaped = false;
    for ch in after_paren.chars() {
        if escaped {
            out.push(ch);
            escaped = false;
            continue;
        }
        if ch == '\\' && (in_single || in_double) {
            out.push(ch);
            escaped = true;
            continue;
        }
        if ch == '\'' && !in_double {
            in_single = !in_single;
            out.push(ch);
            continue;
        }
        if ch == '"' && !in_single {
            in_double = !in_double;
            out.push(ch);
            continue;
        }
        if in_single || in_double {
            out.push(ch);
            continue;
        }
        match ch {
            '(' | '[' | '{' => {
                depth += 1;
                out.push(ch);
            }
            ')' | ']' | '}' => {
                depth -= 1;
                if depth <= 0 {
                    break;
                }
                out.push(ch);
            }
            ',' if depth == 1 => break,
            _ => out.push(ch),
        }
    }
    out.trim().to_string()
}

/// Value of `kw=` inside the call remainder (same depth walk as the first
/// argument). Empty when the keyword is absent.
fn extract_kw_value(after_paren: &str, kw: &str) -> String {
    let mut search = after_paren;
    loop {
        let Some(pos) = search.find(kw) else {
            return String::new();
        };
        let before_ok = pos == 0
            || !matches!(
                search.as_bytes()[pos - 1],
                b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'_' | b'.'
            );
        let after = &search[pos + kw.len()..];
        let after_trim = after.trim_start();
        if before_ok && after_trim.starts_with('=') {
            let value_start = &after_trim[1..];
            // Reuse the depth walk: pretend the value starts a fresh arg.
            let mut depth = 1i32;
            let mut out = String::new();
            let mut in_single = false;
            let mut in_double = false;
            let mut escaped = false;
            for ch in value_start.chars() {
                if escaped {
                    out.push(ch);
                    escaped = false;
                    continue;
                }
                if ch == '\\' && (in_single || in_double) {
                    out.push(ch);
                    escaped = true;
                    continue;
                }
                if ch == '\'' && !in_double {
                    in_single = !in_single;
                    out.push(ch);
                    continue;
                }
                if ch == '"' && !in_single {
                    in_double = !in_double;
                    out.push(ch);
                    continue;
                }
                if in_single || in_double {
                    out.push(ch);
                    continue;
                }
                match ch {
                    '(' | '[' | '{' => {
                        depth += 1;
                        out.push(ch);
                    }
                    ')' | ']' | '}' => {
                        depth -= 1;
                        if depth <= 0 {
                            break;
                        }
                        out.push(ch);
                    }
                    ',' if depth == 1 => break,
                    _ => out.push(ch),
                }
            }
            return out.trim().to_string();
        }
        search = &search[pos + kw.len()..];
        if search.is_empty() {
            return String::new();
        }
    }
}

/// Split a dotted callee into (receiver, name): `p.read_text` gives
/// (`p`, `read_text`); bare `open` gives (``, `open`).
fn split_callee(func: &str) -> (&str, &str) {
    match func.rfind('.') {
        Some(i) => (&func[..i], &func[i + 1..]),
        None => ("", func),
    }
}

/// Whether identifier `name` occurs in `expr` with identifier boundaries
/// (covers `str(cfg_path)`, `Path(cfg_path)`, `cfg_path.resolve()`).
fn contains_name(expr: &str, name: &str) -> bool {
    if name.is_empty() {
        return false;
    }
    let mut start = 0;
    while let Some(pos) = expr[start..].find(name) {
        let abs = start + pos;
        let before_ok = abs == 0
            || !matches!(
                expr.as_bytes()[abs - 1],
                b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'_' | b'.'
            );
        let end = abs + name.len();
        let after_ok = end >= expr.len()
            || !matches!(
                expr.as_bytes()[end],
                b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'_'
            );
        // For `self.attr` names the leading `self.` is part of the name, so
        // a preceding `.` check is folded into the name itself; a trailing
        // attribute access like `cfg_path.resolve` still matches `cfg_path`.
        if before_ok && after_ok {
            return true;
        }
        start = abs + 1;
        if start >= expr.len() {
            break;
        }
    }
    false
}

/// `true` when `expr` names a user config path: a literal / `*config_path()`
/// shape, or a tracked alias (including through `str` / `Path` wrappers and
/// boolean combinations, mirroring `_Scanner.is_config_path`).
fn is_config_expr(expr: &str, names: &HashSet<String>) -> bool {
    let trimmed = expr.trim();
    if trimmed.is_empty() {
        return false;
    }
    if config_path_matches(trimmed) {
        return true;
    }
    if names.contains(trimmed) {
        return true;
    }
    names.iter().any(|n| contains_name(trimmed, n))
}

/// Python keywords and wrapper types that must never become tracked names.
fn is_reserved_ident(name: &str) -> bool {
    const RESERVED: &[&str] = &[
        "for", "in", "as", "def", "class", "import", "from", "if", "else", "elif", "while",
        "with", "return", "True", "False", "None", "and", "or", "not", "is", "lambda", "self",
        "Path", "str",
    ];
    RESERVED.contains(&name)
}

/// Identifiers bound on the left-hand side (including `self.attr`; the
/// annotation part of `x: T` is dropped like upstream `_bind`).
fn lhs_idents(lhs: &str) -> Vec<String> {
    let before_annot = lhs.split(':').next().unwrap_or(lhs);
    IDENT_RE
        .find_iter(before_annot)
        .map(|m| m.as_str().to_string())
        .filter(|s| !is_reserved_ident(s))
        .collect()
}

/// Split on top-level commas (paren/bracket/brace and quote aware) for
/// tuple-unpack pairing.
fn split_top_level(s: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut depth = 0i32;
    let mut cur = String::new();
    let mut in_single = false;
    let mut in_double = false;
    let mut escaped = false;
    for ch in s.chars() {
        if escaped {
            cur.push(ch);
            escaped = false;
            continue;
        }
        if ch == '\\' && (in_single || in_double) {
            cur.push(ch);
            escaped = true;
            continue;
        }
        if ch == '\'' && !in_double {
            in_single = !in_single;
            cur.push(ch);
            continue;
        }
        if ch == '"' && !in_single {
            in_double = !in_double;
            cur.push(ch);
            continue;
        }
        if in_single || in_double {
            cur.push(ch);
            continue;
        }
        match ch {
            '(' | '[' | '{' => {
                depth += 1;
                cur.push(ch);
            }
            ')' | ']' | '}' => {
                depth -= 1;
                cur.push(ch);
            }
            ',' if depth == 0 => {
                parts.push(cur.trim().to_string());
                cur.clear();
            }
            _ => cur.push(ch),
        }
    }
    parts.push(cur.trim().to_string());
    parts
}

/// Find the assignment `=` in `code` (string/quote aware), skipping `==`,
/// `!=`, `<=`, `>=`. Returns the byte index of the `=`. `:=` (walrus) is
/// reported at its `=` too.
fn find_assign(code: &str) -> Option<usize> {
    let bytes = code.as_bytes();
    let mut in_single = false;
    let mut in_double = false;
    let mut escaped = false;
    let mut i = 0;
    while i < bytes.len() {
        let ch = bytes[i] as char;
        if escaped {
            escaped = false;
            i += 1;
            continue;
        }
        if ch == '\\' && (in_single || in_double) {
            escaped = true;
            i += 1;
            continue;
        }
        if ch == '\'' && !in_double {
            in_single = !in_single;
            i += 1;
            continue;
        }
        if ch == '"' && !in_single {
            in_double = !in_double;
            i += 1;
            continue;
        }
        if in_single || in_double {
            i += 1;
            continue;
        }
        if ch == '=' {
            let prev = if i > 0 { bytes[i - 1] as char } else { '\0' };
            let next = if i + 1 < bytes.len() {
                bytes[i + 1] as char
            } else {
                '\0'
            };
            if next == '=' {
                i += 2;
                continue;
            }
            if prev == '=' || prev == '!' || prev == '<' || prev == '>' {
                i += 1;
                continue;
            }
            return Some(i);
        }
        i += 1;
    }
    None
}

/// Bind targets of `lhs = rhs` when `rhs` is a config path: pairwise for
/// `(a, b) = (cfg, other)`, otherwise every LHS ident.
fn bind_assignment(lhs: &str, rhs: &str, names: &HashSet<String>, out: &mut Vec<String>) {
    if !is_config_expr(rhs, names) {
        return;
    }
    let lhs_parts = split_top_level(lhs);
    let rhs_parts = split_top_level(rhs);
    if lhs_parts.len() > 1 && lhs_parts.len() == rhs_parts.len() {
        for (l, r) in lhs_parts.iter().zip(rhs_parts.iter()) {
            if is_config_expr(r, names) {
                out.extend(lhs_idents(l));
            }
        }
    } else {
        out.extend(lhs_idents(lhs));
    }
}

/// Collect file-global config-bound names with a fixpoint (order-independent
/// like upstream `config_names`, but scope-insensitive by divergence).
fn collect_config_names(lines: &[&str]) -> HashSet<String> {
    let mut names: HashSet<String> = HashSet::new();
    // Seed conventional params only where a definition line mentions them,
    // mirroring per-function `CONFIG_PARAM_NAMES` binding.
    for line in lines {
        let code = code_without_comment(line);
        if DEF_LINE_RE.is_match(code) {
            for &param in CONFIG_PARAM_NAMES {
                if contains_name(code, param) {
                    names.insert(param.to_string());
                }
            }
        }
    }
    for _ in 0..8 {
        let before = names.len();
        let mut fresh: Vec<String> = Vec::new();
        for line in lines {
            let code = code_without_comment(line);
            let trimmed = code.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            // `for TARGET in ITER:` binds TARGET when ITER is a config path.
            if let Some(rest) = trimmed.strip_prefix("for ") {
                if let Some((target, iter)) = rest.split_once(" in ") {
                    let iter = iter.trim_end_matches(':').trim();
                    if is_config_expr(iter, &names) {
                        fresh.extend(lhs_idents(target));
                    }
                    continue;
                }
            }
            if trimmed.starts_with("for ") {
                continue;
            }
            if let Some(eq) = find_assign(code) {
                let lhs = code[..eq].trim();
                // Skip comparisons that slipped through and keyword args.
                if lhs.is_empty() {
                    continue;
                }
                let mut rhs = code[eq + 1..].trim();
                // Walrus `:=`: lhs ends with `:` (e.g. `(cfg := ...)`).
                let lhs = lhs.strip_suffix(':').map(str::trim).unwrap_or(lhs);
                if lhs.is_empty() {
                    continue;
                }
                // Drop a trailing `:` from compound headers (`if x = ...:` never
                // parses, but `for` is handled above; keep it simple).
                rhs = rhs.trim_end_matches(':').trim();
                bind_assignment(lhs, rhs, &names, &mut fresh);
            }
        }
        for n in fresh {
            names.insert(n);
        }
        if names.len() == before {
            break;
        }
    }
    names
}

/// `true` for `*_load_yaml*` / `*_read_yaml*` / `yaml_*load*` helpers.
///
/// PARITY: `YAML_HELPER_RE` (upstream line 77).
pub fn is_yaml_helper_call(name: &str) -> bool {
    YAML_HELPER_RE.is_match(name)
}

/// Whether `name` with `receiver` is a bare-function reader (PyYAML entry
/// points, byte reads, and file copies; `load` counts only on a yaml
/// receiver).
fn is_reader_call(name: &str, receiver: &str) -> bool {
    if FUNC_READS.contains(&name) {
        return true;
    }
    if is_yaml_helper_call(name) {
        return true;
    }
    if name == "load" && receiver.to_lowercase().contains("yaml") {
        return true;
    }
    false
}

fn truncate60(s: &str) -> String {
    s.chars().take(60).collect()
}

/// When the extracted first argument is itself a `kw=value` shape with a
/// path-bearing keyword (`open(path=p)`), return the value: upstream reads
/// the keyword value, not the `kw=value` text.
fn unwrap_kw_prefix(first: String) -> String {
    if let Some((k, v)) = first.split_once('=') {
        if v.starts_with('=') || k.ends_with('=') {
            return first;
        }
        if PATH_KEYWORDS.contains(&k.trim()) {
            return v.trim().to_string();
        }
    }
    first
}

/// Scan one source text. Returns formatted problem lines (upstream
/// `scan_file` return shape). `rel` is the posix root-relative path used for
/// message prefixes.
pub fn scan_source(rel: &str, src: &str) -> Vec<String> {
    let src = src.strip_prefix('\u{FEFF}').unwrap_or(src);
    let lines: Vec<&str> = src.lines().collect();
    let names = collect_config_names(&lines);
    let mut problems = Vec::new();
    for (idx, line) in lines.iter().enumerate() {
        let lineno = idx + 1;
        if SUPPRESS_RE.is_match(line) {
            continue;
        }
        let trimmed = line.trim_start();
        if trimmed.starts_with('#') {
            continue;
        }
        let code = code_without_comment(line);
        if code.trim().is_empty() {
            continue;
        }
        let matches: Vec<(String, usize)> = CALL_RE
            .find_iter(code)
            .map(|m| (m.as_str().to_string(), m.end()))
            .collect();
        for (raw, end) in matches {
            let func = raw
                .trim_end_matches(|c: char| c == '(' || c.is_whitespace())
                .trim_end()
                .to_string();
            let mut first = unwrap_kw_prefix(extract_first_arg(&code[end..]));
            if first.is_empty() && idx + 1 < lines.len() {
                let next_code = code_without_comment(lines[idx + 1]);
                if !SUPPRESS_RE.is_match(lines[idx + 1]) {
                    let probe = extract_first_arg(next_code.trim());
                    if !probe.is_empty() {
                        first = unwrap_kw_prefix(probe);
                    } else {
                        first = unwrap_kw_prefix(extract_first_arg(&format!("{next_code})")));
                    }
                }
            }
            // Re-run the shared check with the possibly extended first arg.
            let (receiver, name) = split_callee(&func);
            if name.is_empty() {
                continue;
            }
            if matches!(
                name,
                "if" | "for" | "while" | "def" | "class" | "with" | "return" | "assert" | "import"
            ) {
                continue;
            }
            let mut resolved_first = first;
            if resolved_first.is_empty() {
                let after = &code[end..];
                for &kw in PATH_KEYWORDS {
                    let v = extract_kw_value(after, kw);
                    if !v.is_empty() {
                        resolved_first = v;
                        break;
                    }
                }
                if resolved_first.is_empty() && idx + 1 < lines.len() {
                    let next_code = code_without_comment(lines[idx + 1]);
                    for &kw in PATH_KEYWORDS {
                        let v = extract_kw_value(&format!("{next_code})"), kw);
                        if !v.is_empty() {
                            resolved_first = v;
                            break;
                        }
                    }
                }
            }
            let flag = |why: String| {
                if SUPPRESS_RE.is_match(line) {
                    return;
                }
                let mut why = why;
                if line.contains(SUPPRESS_MARKER) {
                    why = format!(
                        "{why}; the escape needs a reason (`{SUPPRESS_MARKER} — <why>`)"
                    );
                }
                problems.push(format_problem(rel, lineno, &why));
            };
            if BYPASS_WRITERS.contains(&name)
                && !resolved_first.is_empty()
                && is_config_expr(&resolved_first, &names)
            {
                flag(format!(
                    "bypass write of a config path ({resolved_first})"
                ));
                continue;
            }
            if PATH_METHOD_READS.contains(&name)
                && !receiver.is_empty()
                && receiver != "Path"
                && is_config_expr(receiver, &names)
            {
                flag(format!("direct {name}() of a config path ({receiver})"));
                continue;
            }
            if PATH_METHOD_READS.contains(&name)
                && receiver == "Path"
                && !resolved_first.is_empty()
                && is_config_expr(&resolved_first, &names)
            {
                flag(format!(
                    "direct Path.{name}() of a config path ({resolved_first})"
                ));
                continue;
            }
            let qualified_builtin = matches!(receiver, "io" | "builtins" | "os");
            if is_reader_call(name, receiver)
                && !resolved_first.is_empty()
                && (receiver.is_empty() || name != "open" || qualified_builtin)
                && is_config_expr(&resolved_first, &names)
            {
                flag(format!(
                    "direct {name}() of a config path ({})",
                    truncate60(&resolved_first)
                ));
            }
        }
    }
    problems
}

/// Read `path` under `root` and scan it. Unreadable / non-UTF8 files yield
/// no findings (documented fail-open divergence); allowed and foreign files
/// are skipped.
pub fn scan_file_path(root: &Path, path: &Path) -> Vec<String> {
    let rel = path
        .strip_prefix(root)
        .map(|r| r.to_string_lossy().replace('\\', "/"))
        .unwrap_or_else(|_| path.to_string_lossy().replace('\\', "/"));
    if is_allowed_file(&rel) || is_foreign_config(&rel) {
        return Vec::new();
    }
    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(_) => return Vec::new(),
    };
    let start = if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        3
    } else {
        0
    };
    let src = match String::from_utf8(bytes[start..].to_vec()) {
        Ok(s) => s,
        Err(_) => return Vec::new(),
    };
    scan_source(&rel, &src)
}

fn collect_py_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let entries = match std::fs::read_dir(dir) {
        Ok(e) => e,
        Err(_) => return,
    };
    for entry in entries {
        let entry = match entry {
            Ok(e) => e,
            Err(_) => continue,
        };
        let path = entry.path();
        if path.is_dir() {
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            if name == "node_modules" || name == "tests" {
                continue;
            }
            // Nested `tests` anywhere up the tree is already pruned by not
            // descending; belt-and-braces for odd layouts.
            if path.components().any(|c| c.as_os_str() == "tests") {
                continue;
            }
            collect_py_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "py") {
            if path.components().any(|c| c.as_os_str() == "tests") {
                continue;
            }
            out.push(path);
        }
    }
}

/// Outcome of `evaluate`: the upstream exit-code contract without I/O.
///
/// - `2` when a scan target does not exist (moved tree would scan silent).
/// - `1` when findings exist.
/// - `0` when every collected file is clean.
pub struct Evaluation {
    pub exit_code: i32,
    pub files_checked: usize,
    pub problems: Vec<String>,
    pub missing: Option<PathBuf>,
}

/// Mirror of upstream `main(argv)` over `root`: collect `argv` (or
/// `DEFAULT_TREES` when empty), scan each `.py` file, skip the allowed
/// backend, the on-disk primitives, and foreign-config modules, and return
/// the exit code with its texts.
pub fn evaluate(root: &Path, argv: &[String]) -> Evaluation {
    let requested: Vec<String> = if argv.is_empty() {
        DEFAULT_TREES.iter().map(|s| s.to_string()).collect()
    } else {
        argv.to_vec()
    };
    let mut files: Vec<PathBuf> = Vec::new();
    for t in &requested {
        let target = root.join(t);
        if target.is_dir() {
            collect_py_files(&target, &mut files);
        } else if target.is_file() && target.extension().is_some_and(|e| e == "py") {
            files.push(target);
        } else if !target.exists() {
            return Evaluation {
                exit_code: 2,
                files_checked: 0,
                problems: Vec::new(),
                missing: Some(target),
            };
        }
    }
    files.sort();
    files.dedup();
    let count = files.len();
    let mut problems = Vec::new();
    for f in &files {
        problems.extend(scan_file_path(root, f));
    }
    let exit_code = if problems.is_empty() { 0 } else { 1 };
    Evaluation {
        exit_code,
        files_checked: count,
        problems,
        missing: None,
    }
}
