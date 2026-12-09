//! Public-surface diff: dropped public names, methods, and test defs.
//!
//! PARITY: scripts/ci/check_public_surface.py @ a6d60ed (190 LOC, ported 1:1).
//!
//! Advisory by default (prints the report, exit 0). `--strict` exits 1 on any
//! finding. A PUBLIC top-level name or public/dunder method of a module
//! present on BOTH sides may be moved and re-exported or deprecated, never
//! silently removed. A deleted MODULE is not a drop here. A `tests/**` file
//! present on both sides must not end with fewer `def test_` than it started
//! with.
//!
//! DOCUMENTED DIVERGENCES:
//! - `original_path` embeds the `MOVES` table (old -> new) from
//!   `hermes_agent/compat/moves.py` @ a6d60ed and replicates `_map`/`_undo`
//!   for `.py` files and directory prefixes. Non-`.py` edge cases (trailing
//!   `/`, dotted filenames) follow the same rules; the table is frozen at the
//!   pin, while upstream reads the checkout's own `moves.py`.
//! - `changed_py` runs `git diff --name-status -M -l0 -z --no-color base head`
//!   and keeps `M`/`R` rows ending in `.py`, like upstream's
//!   `gitio.changed_files(..., "-l0")`. The shim-generator pairing
//!   (`_pair_moves`) and generated-file exclusion (`.gitattributes` block)
//!   are not reproduced; renames git itself detects are still paired.
//! - Python `ast` is replaced by a line-oriented parser: top-level means
//!   column 0 outside triple-quoted strings and bracket continuations;
//!   decorators, `;`-separated statements, and `#` comments are handled.
//!   `a: T = v` contributes only `a` (never the annotation); `a.b = v`
//!   contributes `a` (never the attribute); `import a.b as c` contributes
//!   `c`'s head. Methods directly under `class` (including under a
//!   same-indent decorator) count; methods nested inside `if`/`def` inside
//!   the class do not. One-line `class K: ...` has no methods. Syntax-error
//!   files yield `None` for top-level names (skipped, like upstream) and an
//!   empty method set.
//! - `serde_json` pretty-prints with two-space indent where Python
//!   `json.dump(indent=1)` uses one space; values and key order match.
//! - Git calls have no timeout (upstream `timeout=120`); a hung git would
//!   block instead of failing closed.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;
use std::process::{Command, Stdio};

use once_cell::sync::Lazy;
use regex::Regex;

/// Source top-level directories judged by `original_path`, mirroring upstream.
pub const SRC_DIRS: &[&str] = &[
    "agent",
    "gateway",
    "hermes_cli",
    "tools",
    "browser",
    "speech",
    "approval",
    "bots",
    "tui_gateway",
    "cron",
    "acp_adapter",
    "plugins",
    "hermes_agent",
];

/// Old module -> new module, from `hermes_agent/compat/moves.py` @ a6d60ed.
pub const MOVES: &[(&str, &str)] = &[
    ("tools.ansi_strip", "utils.text"),
    ("tools.approval", "approval.gate"),
    ("tools.approval_context", "approval.context"),
    ("tools.approval_notify_lease", "approval.notify_lease"),
    ("tools.approval_wrappers", "approval.detection.wrappers"),
    ("tools.approval_yolo", "approval.yolo"),
    ("tools.bot_delivery_status", "bots.delivery_status"),
    ("tools.bot_desktop", "bots.desktop"),
    ("tools.bot_desktop.browser", "browser.desktop_profile"),
    ("tools.bot_failure_reasons", "bots.failure_reasons"),
    ("tools.bot_live_delivery", "bots.live_delivery"),
    ("tools.bot_mode_dm", "bots.dm_delivery"),
    ("tools.bot_mode_dm_chain", "bots.dm_chain"),
    ("tools.bot_mode_dm_coordination", "bots.dm_coordination"),
    ("tools.bot_mode_dm_outcome", "bots.dm_outcome"),
    ("tools.bot_mode_probe", "bots.roster_probe"),
    ("tools.bot_relay", "bots.relay"),
    ("tools.browser_session", "browser.session"),
    ("tools.browser_session_cloud", "browser.session_cloud"),
    ("tools.browser_supervisor", "browser.supervisor"),
    ("tools.browser_supervisor_capture", "browser.supervisor_capture"),
    ("tools.checkpoint_manager", "agent.checkpoints.manager"),
    ("tools.environments", "terminal_backends"),
    ("tools.environments.base", "terminal_backends.environment"),
    ("tools.clarify_gateway", "approval.clarify_gateway"),
    ("tools.credential_files", "terminal_backends.credential_files"),
    ("tools.daemon_pool", "agent.daemon_pool"),
    ("tools.env_passthrough", "terminal_backends.env_passthrough"),
    ("tools.file_tools_paths", "terminal_backends.workspace_paths"),
    ("tools.human_input_hooks", "approval.human_input_hooks"),
    ("tools.interpreter_shutdown", "agent.interpreter_shutdown"),
    ("tools.mcp_elicitation_form", "tools.mcp.elicitation_form"),
    ("tools.mcp_oauth", "tools.mcp.oauth"),
    ("tools.mcp_tool_agent", "agent.tool_snapshot"),
    ("tools.mcp_tool_discovery", "tools.mcp.discovery"),
    ("tools.path_security", "utils.path_safety"),
    ("tools.plugin_guard", "hermes_cli.plugins_install_scan"),
    ("tools.process_registry", "terminal_backends.process_registry"),
    ("tools.process_registry_awaiting", "agent.completion_notices.awaiting"),
    ("tools.pty_query_responder", "terminal_backends.pty_query_responder"),
    ("tools.self_repo_guard", "approval.detection.self_repo_guard"),
    ("tools.slash_confirm", "approval.slash_confirm"),
    ("tools.terminal_scope", "terminal_backends.terminal_scope"),
    ("tools.terminal_tool_backends", "terminal_backends.backends"),
    ("tools.terminal_tool_lifecycle", "terminal_backends.lifecycle"),
    ("tools.terminal_tool_macos_open", "terminal_backends.macos_open"),
    ("tools.terminal_tool_sudo", "terminal_backends.sudo"),
    ("tools.tts_streaming", "speech.synthesis.streaming"),
    ("tools.url_safety", "utils.url_safety"),
    ("tools.write_approval", "approval.write_approval"),
    ("tools.interrupt", "tools.context"),
    ("tools.hosted_tool_policy", "tools.context"),
    ("tools.thread_context", "tools.context"),
    ("tools.tool_result_storage", "tools.results"),
    ("tools.tool_output_limits", "tools.results"),
    ("toolsets", "tools.toolsets"),
    ("tools.tool_search", "tools.deferral"),
    ("tools.tool_search_validation", "tools.deferral"),
    ("tools.approval_detection", "approval.detection.patterns"),
    ("tools.approval_floors", "approval.floors"),
    ("tools.approval_prompt", "approval.prompt"),
    ("tools.approval_smart", "approval.smart"),
    ("tools.async_delegation", "agent.subagents.background"),
    ("tools.browser_session_cdp", "browser.session_cdp"),
    ("tools.browser_session_lifecycle", "browser.session_lifecycle"),
    ("tools.delegate_tool", "agent.subagents.spawn"),
    ("tools.delegate_tool_config", "agent.subagents.config"),
    ("tools.delegate_tool_registry", "agent.subagents.registry"),
    ("tools.delegation_live_log", "agent.subagents.live_log"),
    ("tools.environments.base_output", "terminal_backends.environment_output"),
    ("tools.hook_output_spill", "agent.hook_output_spill"),
    ("tools.mcp_oauth_manager", "tools.mcp.oauth_manager"),
    ("tools.mcp_tool", "tools.mcp.client"),
    ("tools.mcp_tool_common", "tools.mcp.common"),
    ("tools.mcp_tool_config", "tools.mcp.config"),
    ("tools.mcp_tool_handlers", "tools.mcp.handlers"),
    ("tools.mcp_tool_schema", "tools.mcp.schema"),
    ("tools.mcp_tool_scope", "tools.mcp.scope"),
    ("tools.send_message_targets", "gateway.outbound.targets"),
    ("tools.send_message_tool", "gateway.outbound.send"),
    ("tools.threat_patterns", "approval.threat_patterns"),
    ("tools.transcription_cloud", "speech.transcription.cloud"),
    ("tools.transcription_tools", "speech.transcription.transcriber"),
    ("tools.tts_text_normalize", "speech.synthesis.text_normalize"),
    ("tools.tts_tool_providers", "speech.synthesis.providers"),
    ("tools.voice_live", "speech.voice.live"),
    ("tools.voice_mode", "speech.voice.mode"),
    ("tools.voice_mode_transcript", "speech.voice_mode_transcript"),
    ("agent.message_content", "session_rules.turns"),
    ("hermes_state_wal", "sqlite_support"),
];

static TEST_DEF_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?m)^\s*(?:async\s+)?def test_").expect("test def re"));
static DEF_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"^(?:async\s+)?def\s+([A-Za-z_][A-Za-z0-9_]*)").expect("def re")
});
static CLASS_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^class\s+([A-Za-z_][A-Za-z0-9_]*)").expect("class re"));
static IMPORT_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^import\s+(.+)$").expect("import re"));
static FROM_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^from\s+(\S+)\s+import\s+(.+)$").expect("from re"));
static IDENT_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"[A-Za-z_][A-Za-z0-9_]*").expect("ident re"));
static ANN_NO_VALUE_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"^([A-Za-z_][A-Za-z0-9_]*)\s*:[^:=]+$").expect("annassign re")
});

fn inverse_moves() -> HashMap<String, String> {
    let mut inverse = HashMap::new();
    for (old, new) in MOVES {
        inverse.entry(new.to_string()).or_insert_with(|| old.to_string());
    }
    inverse
}

fn current_name(name: &str, table: &HashMap<String, String>) -> Option<String> {
    let parts: Vec<&str> = name.split('.').collect();
    for size in (1..=parts.len()).rev() {
        let old = parts[..size].join(".");
        if let Some(mapped) = table.get(&old) {
            return Some(format!("{}{}", mapped, &name[old.len()..]));
        }
    }
    None
}

fn map_directory(path: &str, table: &HashMap<String, String>) -> String {
    let parts: Vec<&str> = path.split('/').collect();
    if parts.iter().any(|p| p.is_empty()) || parts.iter().any(|p| p.contains('.')) {
        return path.to_string();
    }
    let dotted = parts.join(".");
    match current_name(&dotted, table) {
        Some(mapped) => mapped.replace('.', "/"),
        None => path.to_string(),
    }
}

fn map_path_once(path: &str, table: &HashMap<String, String>) -> String {
    if path.is_empty() {
        return path.to_string();
    }
    if path.ends_with('/') {
        let inner = &path[..path.len() - 1];
        return format!("{}/", map_directory(inner, table));
    }
    match path.rfind('/') {
        Some(idx) => {
            let (head, last) = (&path[..idx], &path[idx + 1..]);
            if last == "__init__.py" {
                if head.is_empty() {
                    return path.to_string();
                }
                return format!("{}/__init__.py", map_directory(head, table));
            }
            if last.ends_with(".py") {
                let stem = &last[..last.len() - 3];
                let module = if head.is_empty() {
                    stem.to_string()
                } else {
                    format!("{head}/{stem}")
                };
                return format!("{}.py", map_directory(&module, table));
            }
            if last.contains('.') {
                if head.is_empty() {
                    return path.to_string();
                }
                return format!("{}/{}", map_directory(head, table), last);
            }
            map_directory(path, table)
        }
        None => {
            if path == "__init__.py" {
                return path.to_string();
            }
            if let Some(stem) = path.strip_suffix(".py") {
                return format!("{}.py", map_directory(stem, table));
            }
            if path.contains('.') {
                return path.to_string();
            }
            map_directory(path, table)
        }
    }
}

/// `original_path`, mirroring `hermes_agent.compat.paths.original`.
pub fn original_path(path: &str) -> String {
    let table = inverse_moves();
    if table.is_empty() {
        return path.to_string();
    }
    let mut name = path.to_string();
    for _ in 0..8 {
        let mapped = map_path_once(&name, &table);
        if mapped == name {
            break;
        }
        name = mapped;
    }
    name
}

/// Upstream `_is_source`: judged by the original path.
pub fn is_source(path: &str) -> bool {
    let original = original_path(path);
    match original.split_once('/') {
        None => true,
        Some((head, _)) => SRC_DIRS.contains(&head),
    }
}

/// Upstream `_is_public_method`.
pub fn is_public_method(name: &str) -> bool {
    !name.starts_with('_') || name.starts_with("__")
}

/// Number of `def test_` lines, mirroring `_TEST_DEF_RE`.
pub fn count_test_defs(src: &str) -> usize {
    TEST_DEF_RE.find_iter(src).count()
}

fn strip_comment(line: &str) -> &str {
    let bytes = line.as_bytes();
    let mut in_single = false;
    let mut in_double = false;
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i] as char;
        if in_single {
            if c == '\\' {
                i += 2;
                continue;
            }
            if c == '\'' {
                in_single = false;
            }
            i += 1;
            continue;
        }
        if in_double {
            if c == '\\' {
                i += 2;
                continue;
            }
            if c == '"' {
                in_double = false;
            }
            i += 1;
            continue;
        }
        if c == '\'' {
            in_single = true;
            i += 1;
            continue;
        }
        if c == '"' {
            in_double = true;
            i += 1;
            continue;
        }
        if c == '#' {
            return &line[..i];
        }
        i += 1;
    }
    line
}

fn indent_of(line: &str) -> usize {
    line.chars().take_while(|c| *c == ' ' || *c == '\t').count()
}

fn split_statements(code: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut start = 0;
    let mut in_single = false;
    let mut in_double = false;
    let bytes = code.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i] as char;
        if in_single {
            if c == '\\' {
                i += 2;
                continue;
            }
            if c == '\'' {
                in_single = false;
            }
            i += 1;
            continue;
        }
        if in_double {
            if c == '\\' {
                i += 2;
                continue;
            }
            if c == '"' {
                in_double = false;
            }
            i += 1;
            continue;
        }
        if c == '\'' {
            in_single = true;
        } else if c == '"' {
            in_double = true;
        } else if c == ';' {
            parts.push(code[start..i].trim());
            start = i + 1;
        }
        i += 1;
    }
    parts.push(code[start..].trim());
    parts.into_iter().filter(|s| !s.is_empty()).collect()
}

fn plain_assign_lhs(stmt: &str) -> Option<&str> {
    let bytes = stmt.as_bytes();
    let mut in_single = false;
    let mut in_double = false;
    let mut depth_paren = 0i32;
    let mut depth_brack = 0i32;
    let mut depth_brace = 0i32;
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i] as char;
        if in_single {
            if c == '\\' {
                i += 2;
                continue;
            }
            if c == '\'' {
                in_single = false;
            }
            i += 1;
            continue;
        }
        if in_double {
            if c == '\\' {
                i += 2;
                continue;
            }
            if c == '"' {
                in_double = false;
            }
            i += 1;
            continue;
        }
        match c {
            '\'' => in_single = true,
            '"' => in_double = true,
            '(' => depth_paren += 1,
            ')' => depth_paren -= 1,
            '[' => depth_brack += 1,
            ']' => depth_brack -= 1,
            '{' => depth_brace += 1,
            '}' => depth_brace -= 1,
            '=' => {
                if depth_paren != 0 || depth_brack != 0 || depth_brace != 0 {
                    i += 1;
                    continue;
                }
                let prev = if i > 0 { bytes[i - 1] as char } else { '\0' };
                let next = if i + 1 < bytes.len() {
                    bytes[i + 1] as char
                } else {
                    '\0'
                };
                if prev == '=' || prev == '!' || prev == '<' || prev == '>' || prev == ':' {
                    i += 1;
                    continue;
                }
                if next == '=' {
                    i += 1;
                    continue;
                }
                if "+-*/%@&|^".contains(prev) {
                    i += 1;
                    continue;
                }
                if prev == ':' && next == '=' {
                    i += 1;
                    continue;
                }
                // Walrus `:=` handled above via prev == ':'; plain `=` here.
                return Some(stmt[..i].trim());
            }
            _ => {}
        }
        i += 1;
    }
    None
}

fn names_in_lhs(lhs: &str) -> Vec<String> {
    let target = match lhs.split_once(':') {
        Some((before, _)) => before.trim(),
        None => lhs.trim(),
    };
    let mut out = Vec::new();
    for m in IDENT_RE.find_iter(target) {
        let s = m.start();
        let bytes = target.as_bytes();
        let mut k = s;
        while k > 0 && bytes[k - 1].is_ascii_whitespace() {
            k -= 1;
        }
        let preceded_by_dot = k > 0 && bytes[k - 1] == b'.';
        if preceded_by_dot {
            continue;
        }
        out.push(m.as_str().to_string());
    }
    out
}

fn parse_import_names(rest: &str) -> Vec<String> {
    let mut out = Vec::new();
    for part in rest.split(',') {
        let part = part.trim().trim_matches(|c| c == '(' || c == ')').trim();
        if part.is_empty() {
            continue;
        }
        let (name, alias) = match part.split_once(" as ") {
            Some((n, a)) => (n.trim(), Some(a.trim())),
            None => {
                let mut it = part.split_whitespace();
                let n = it.next().unwrap_or("");
                let a = it.next();
                if a == Some("as") {
                    (n, it.next())
                } else if a.is_some() {
                    (n, a)
                } else {
                    (n, None)
                }
            }
        };
        let chosen = alias.unwrap_or(name).trim();
        if chosen.is_empty() {
            continue;
        }
        let head = chosen.split('.').next().unwrap_or("").trim();
        if head.is_empty() {
            continue;
        }
        out.push(head.to_string());
    }
    out
}

fn parse_from_names(rest: &str) -> Vec<String> {
    let cleaned = rest.trim().trim_matches(|c| c == '(' || c == ')').trim();
    if cleaned == "*" {
        return vec!["*".to_string()];
    }
    let mut out = Vec::new();
    for part in cleaned.split(',') {
        let part = part.trim().trim_matches(|c| c == '(' || c == ')').trim();
        if part.is_empty() {
            continue;
        }
        if part == "*" {
            out.push("*".to_string());
            continue;
        }
        let (name, alias) = match part.split_once(" as ") {
            Some((n, a)) => (n.trim(), Some(a.trim())),
            None => (part, None),
        };
        let chosen = alias.unwrap_or(name).trim();
        if chosen.is_empty() {
            continue;
        }
        let head = chosen.split('.').next().unwrap_or("").trim();
        if head.is_empty() {
            continue;
        }
        out.push(head.to_string());
    }
    out
}

struct TopLine {
    code: String,
}

/// Column-0 logical lines: skip triple-quoted strings and bracket continuations.
fn top_lines(src: &str) -> Option<Vec<TopLine>> {
    let mut out = Vec::new();
    let mut in_triple_single = false;
    let mut in_triple_double = false;
    let mut depth: i32 = 0;
    for raw in src.lines() {
        let depth_before = depth;
        let mut in_single = false;
        let mut in_double = false;
        let bytes = raw.as_bytes();
        let mut i = 0;
        let mut triple_single_here = 0;
        let mut triple_double_here = 0;
        while i < bytes.len() {
            if !in_single && !in_double {
                if !in_triple_single && !in_triple_double {
                    if raw[i..].starts_with("'''") {
                        triple_single_here += 1;
                        i += 3;
                        continue;
                    }
                    if raw[i..].starts_with("\"\"\"") {
                        triple_double_here += 1;
                        i += 3;
                        continue;
                    }
                } else if in_triple_single && raw[i..].starts_with("'''") {
                    triple_single_here += 1;
                    i += 3;
                    continue;
                } else if in_triple_double && raw[i..].starts_with("\"\"\"") {
                    triple_double_here += 1;
                    i += 3;
                    continue;
                }
            }
            if in_triple_single || in_triple_double {
                i += 1;
                continue;
            }
            let c = bytes[i] as char;
            if in_single {
                if c == '\\' {
                    i += 2;
                    continue;
                }
                if c == '\'' {
                    in_single = false;
                }
                i += 1;
                continue;
            }
            if in_double {
                if c == '\\' {
                    i += 2;
                    continue;
                }
                if c == '"' {
                    in_double = false;
                }
                i += 1;
                continue;
            }
            match c {
                '\'' => in_single = true,
                '"' => in_double = true,
                '(' | '[' | '{' => depth += 1,
                ')' | ']' | '}' => depth -= 1,
                _ => {}
            }
            i += 1;
        }
        let inside_triple = in_triple_single || in_triple_double;
        if triple_single_here % 2 == 1 {
            in_triple_single = !in_triple_single;
        }
        if triple_double_here % 2 == 1 {
            in_triple_double = !in_triple_double;
        }
        if inside_triple {
            continue;
        }
        if depth_before != 0 {
            continue;
        }
        if in_triple_single || in_triple_double {
            continue;
        }
        let indent = indent_of(raw);
        let code = strip_comment(raw).trim().to_string();
        if code.is_empty() {
            continue;
        }
        if indent != 0 {
            continue;
        }
        if code.starts_with('@') {
            continue;
        }
        out.push(TopLine { code });
    }
    if in_triple_single || in_triple_double || depth != 0 {
        return None;
    }
    Some(out)
}

/// Public top-level names, `None` on syntax error like upstream `ast.parse`.
pub fn public_toplevel(src: &str) -> Option<BTreeSet<String>> {
    let lines = top_lines(src)?;
    let mut names: BTreeSet<String> = BTreeSet::new();
    for line in &lines {
        for stmt in split_statements(&line.code) {
            let stmt = stmt.trim();
            if stmt.is_empty() || stmt.starts_with('@') {
                continue;
            }
            if let Some(cap) = DEF_RE.captures(stmt) {
                names.insert(cap[1].to_string());
                continue;
            }
            if let Some(cap) = CLASS_RE.captures(stmt) {
                names.insert(cap[1].to_string());
                continue;
            }
            if stmt.starts_with("def ") || stmt.starts_with("class ") {
                return None;
            }
            if let Some(cap) = IMPORT_RE.captures(stmt) {
                for n in parse_import_names(&cap[1]) {
                    names.insert(n);
                }
                continue;
            }
            if let Some(cap) = FROM_RE.captures(stmt) {
                for n in parse_from_names(&cap[2]) {
                    names.insert(n);
                }
                continue;
            }
            if stmt.starts_with("import ") || stmt.starts_with("from ") {
                return None;
            }
            if let Some(lhs) = plain_assign_lhs(stmt) {
                for n in names_in_lhs(lhs) {
                    names.insert(n);
                }
                continue;
            }
            if let Some(cap) = ANN_NO_VALUE_RE.captures(stmt) {
                names.insert(cap[1].to_string());
            }
        }
    }
    Some(names.into_iter().filter(|n| !n.starts_with('_')).collect())
}

#[derive(Debug, Clone)]
struct ClassInfo {
    bases: Vec<String>,
}

fn parse_class_header(stmt: &str) -> Option<(String, Vec<String>)> {
    let cap = CLASS_RE.captures(stmt)?;
    let name = cap[1].to_string();
    let rest = stmt[cap[0].len()..].trim();
    if !rest.starts_with('(') {
        return Some((name, Vec::new()));
    }
    let mut depth = 0;
    let mut end = None;
    for (i, c) in rest.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    end = Some(i);
                    break;
                }
            }
            _ => {}
        }
    }
    let end = end?;
    let inside = &rest[1..end];
    let mut bases = Vec::new();
    for base in inside.split(',') {
        let base = base.trim();
        if base.is_empty() {
            continue;
        }
        if let Some(m) = IDENT_RE.find_iter(base).last() {
            // Attribute access contributes its attr; calls/subscripts are ignored.
            let text = base.trim();
            if text == m.as_str() {
                bases.push(m.as_str().to_string());
            } else if text.rsplit('.').next().map(str::trim) == Some(m.as_str())
                && !text.contains('(')
                && !text.contains('[')
            {
                bases.push(m.as_str().to_string());
            }
        }
    }
    Some((name, bases))
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum BlockKind {
    Class(String),
    Def,
    Other,
}

/// `Class.method` for public/dunder methods reachable on each top-level class.
pub fn public_methods(src: &str) -> BTreeSet<String> {
    let mut classes: BTreeMap<String, ClassInfo> = BTreeMap::new();
    let mut own: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let Some(lines) = all_code_lines(src) else {
        return BTreeSet::new();
    };
    for line in lines.iter().filter(|l| l.indent == 0) {
        for stmt in split_statements(&line.code) {
            if let Some((name, bases)) = parse_class_header(stmt.trim()) {
                classes.insert(name.clone(), ClassInfo { bases });
                own.entry(name).or_default();
            }
        }
    }
    if classes.is_empty() {
        return BTreeSet::new();
    }
    let mut stack: Vec<(usize, BlockKind)> = Vec::new();
    let Some(all) = all_code_lines(src) else {
        return BTreeSet::new();
    };
    for line in &all {
        while let Some((ind, _)) = stack.last() {
            if *ind >= line.indent {
                stack.pop();
            } else {
                break;
            }
        }
        let stmt = line.code.trim();
        let first = split_statements(stmt).into_iter().next().unwrap_or_default();
        if let Some((name, _)) = parse_class_header(first.trim()) {
            if line.indent == 0 && classes.contains_key(&name) {
                stack.push((line.indent, BlockKind::Class(name)));
            } else {
                stack.push((line.indent, BlockKind::Other));
            }
            continue;
        }
        if DEF_RE.is_match(first.trim()) {
            if let Some((_, BlockKind::Class(cls))) = stack.last() {
                if classes.contains_key(cls) {
                    let cap = DEF_RE.captures(first.trim()).expect("def re");
                    own.entry(cls.clone()).or_default().insert(cap[1].to_string());
                }
            }
            stack.push((line.indent, BlockKind::Def));
            continue;
        }
        if is_compound(first.trim()) {
            stack.push((line.indent, BlockKind::Other));
        }
    }
    fn reachable(
        name: &str,
        classes: &BTreeMap<String, ClassInfo>,
        own: &BTreeMap<String, BTreeSet<String>>,
        seen: &mut BTreeSet<String>,
    ) -> BTreeSet<String> {
        if !seen.insert(name.to_string()) {
            return BTreeSet::new();
        }
        let mut acc = own.get(name).cloned().unwrap_or_default();
        if let Some(info) = classes.get(name) {
            for base in &info.bases {
                if classes.contains_key(base) {
                    acc.extend(reachable(base, classes, own, seen));
                }
            }
        }
        seen.remove(name);
        acc
    }
    let mut out = BTreeSet::new();
    for name in classes.keys() {
        let mut seen = BTreeSet::new();
        for m in reachable(name, &classes, &own, &mut seen) {
            if is_public_method(&m) {
                out.insert(format!("{name}.{m}"));
            }
        }
    }
    out
}

struct CodeLine {
    indent: usize,
    code: String,
}

fn all_code_lines(src: &str) -> Option<Vec<CodeLine>> {
    let mut out = Vec::new();
    let mut in_triple_single = false;
    let mut in_triple_double = false;
    for raw in src.lines() {
        let mut in_single = false;
        let mut in_double = false;
        let bytes = raw.as_bytes();
        let mut i = 0;
        let mut ts = 0;
        let mut td = 0;
        while i < bytes.len() {
            if !in_single && !in_double {
                if !in_triple_single && !in_triple_double {
                    if raw[i..].starts_with("'''") {
                        ts += 1;
                        i += 3;
                        continue;
                    }
                    if raw[i..].starts_with("\"\"\"") {
                        td += 1;
                        i += 3;
                        continue;
                    }
                } else if in_triple_single && raw[i..].starts_with("'''") {
                    ts += 1;
                    i += 3;
                    continue;
                } else if in_triple_double && raw[i..].starts_with("\"\"\"") {
                    td += 1;
                    i += 3;
                    continue;
                }
            }
            if in_triple_single || in_triple_double {
                i += 1;
                continue;
            }
            let c = bytes[i] as char;
            if in_single {
                if c == '\\' {
                    i += 2;
                    continue;
                }
                if c == '\'' {
                    in_single = false;
                }
                i += 1;
                continue;
            }
            if in_double {
                if c == '\\' {
                    i += 2;
                    continue;
                }
                if c == '"' {
                    in_double = false;
                }
                i += 1;
                continue;
            }
            if c == '\'' {
                in_single = true;
            } else if c == '"' {
                in_double = true;
            }
            i += 1;
        }
        let inside = in_triple_single || in_triple_double;
        if ts % 2 == 1 {
            in_triple_single = !in_triple_single;
        }
        if td % 2 == 1 {
            in_triple_double = !in_triple_double;
        }
        if inside {
            continue;
        }
        if in_triple_single || in_triple_double {
            continue;
        }
        let code = strip_comment(raw).trim().to_string();
        if code.is_empty() {
            continue;
        }
        if code.starts_with('@') {
            continue;
        }
        out.push(CodeLine {
            indent: indent_of(raw),
            code,
        });
    }
    if in_triple_single || in_triple_double {
        return None;
    }
    Some(out)
}

fn is_compound(stmt: &str) -> bool {
    for kw in [
        "if ", "elif ", "else:", "else ", "for ", "while ", "try:", "try ", "except", "finally:",
        "finally ", "with ", "match ", "case ",
    ] {
        if stmt.starts_with(kw) || stmt == kw.trim_end() {
            return true;
        }
    }
    false
}

/// One changed `.py` report.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SurfaceReport {
    pub dropped_names: BTreeMap<String, Vec<String>>,
    pub dropped_methods: BTreeMap<String, Vec<String>>,
    pub test_drops: BTreeMap<String, (usize, usize)>,
}

impl SurfaceReport {
    pub fn has_findings(&self) -> bool {
        !self.dropped_names.is_empty()
            || !self.dropped_methods.is_empty()
            || !self.test_drops.is_empty()
    }
}

fn run_git_in(repo: &Path, args: &[&str]) -> (i32, String) {
    let mut cmd = Command::new("git");
    cmd.args(args)
        .current_dir(repo)
        .stdin(Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let Ok(out) = cmd.output() else {
        return (-1, String::new());
    };
    let code = out.status.code().unwrap_or(-1);
    (code, String::from_utf8_lossy(&out.stdout).into_owned())
}

/// `(old, new)` for every modified/renamed `.py` file.
pub fn changed_py_in(repo: &Path, base: &str, head: &str) -> Vec<(String, String)> {
    let (_, out) = run_git_in(
        repo,
        &[
            "diff",
            "--name-status",
            "-M",
            "-l0",
            "-z",
            "--no-color",
            base,
            head,
        ],
    );
    let fields: Vec<&str> = out.split('\0').collect();
    let mut out_pairs = Vec::new();
    let mut i = 0;
    while i < fields.len() {
        let status = fields[i];
        if status.is_empty() {
            break;
        }
        let code = status.chars().next().unwrap_or(' ');
        if code == 'R' || code == 'C' {
            if i + 2 >= fields.len() {
                break;
            }
            let old = fields[i + 1].to_string();
            let new = fields[i + 2].to_string();
            if code == 'R' && new.ends_with(".py") {
                out_pairs.push((old, new));
            }
            i += 3;
        } else {
            if i + 1 >= fields.len() {
                break;
            }
            let path = fields[i + 1].to_string();
            if code == 'M' && path.ends_with(".py") {
                out_pairs.push((path.clone(), path));
            }
            i += 2;
        }
    }
    out_pairs
}

/// `git show rev:path`, `None` when missing.
pub fn show_in(repo: &Path, rev: &str, path: &str) -> Option<String> {
    let (code, out) = run_git_in(repo, &["show", &format!("{rev}:{path}")]);
    if code == 0 {
        Some(out)
    } else {
        None
    }
}

/// Diff two revisions in `repo`, mirroring upstream `diff_surface`.
pub fn diff_surface_in(repo: &Path, base: &str, head: &str) -> SurfaceReport {
    let mut report = SurfaceReport::default();
    for (old, path) in changed_py_in(repo, base, head) {
        let (Some(before), Some(after)) = (show_in(repo, base, &old), show_in(repo, head, &path))
        else {
            continue;
        };
        if old.starts_with("tests/") {
            let (nb, na) = (count_test_defs(&before), count_test_defs(&after));
            if na < nb {
                report.test_drops.insert(path, (nb, na));
            }
            continue;
        }
        if !(is_source(&old) || is_source(&path)) {
            continue;
        }
        if let (Some(pb), Some(pa)) = (public_toplevel(&before), public_toplevel(&after)) {
            let gone: Vec<String> = pb.difference(&pa).cloned().collect();
            if !gone.is_empty() {
                report.dropped_names.insert(path.clone(), gone);
            }
        }
        let gone_m: Vec<String> = public_methods(&before)
            .difference(&public_methods(&after))
            .cloned()
            .collect();
        if !gone_m.is_empty() {
            report.dropped_methods.insert(path, gone_m);
        }
    }
    report
}

/// Diff two revisions in the current directory.
pub fn diff_surface(base: &str, head: &str) -> SurfaceReport {
    diff_surface_in(Path::new("."), base, head)
}

/// Render the report, mirroring upstream `render`.
pub fn render(report: &SurfaceReport) -> String {
    let n_names: usize = report.dropped_names.values().map(Vec::len).sum();
    let n_meth: usize = report.dropped_methods.values().map(Vec::len).sum();
    let n_tests: usize = report
        .test_drops
        .values()
        .map(|(b, a)| b.saturating_sub(*a))
        .sum();
    let mut lines = vec![format!(
        "public-surface: {n_names} public top-level name(s) dropped in {} module(s); {n_meth} public/dunder method(s) dropped in {}; {n_tests} test def(s) dropped in {} file(s)",
        report.dropped_names.len(),
        report.dropped_methods.len(),
        report.test_drops.len()
    )];
    for (path, names) in &report.dropped_names {
        let shown = names.iter().take(12).cloned().collect::<Vec<_>>().join(", ");
        let more = if names.len() > 12 { " …" } else { "" };
        lines.push(format!("  {path}: -{shown}{more}"));
    }
    for (path, names) in &report.dropped_methods {
        let shown = names.iter().take(8).cloned().collect::<Vec<_>>().join(", ");
        let more = if names.len() > 8 { " …" } else { "" };
        lines.push(format!("  {path}: -{shown}{more}"));
    }
    for (path, (b, a)) in &report.test_drops {
        lines.push(format!("  {path}: {b} -> {a} test defs"));
    }
    if report.has_findings() {
        lines.push("  A public name may be moved and re-exported or deprecated, never silently removed (in-tree refs say nothing about plugins); a test file must not lose test defs unless the commit names the private symbol they pinned.".to_string());
    }
    lines.join("\n")
}

/// `git rev-parse --verify --quiet <ref>^{commit}` success in `repo`.
pub fn ref_exists_in(repo: &Path, r: &str) -> bool {
    run_git_in(repo, &["rev-parse", "--verify", "--quiet", &format!("{r}^{{commit}}")]).0 == 0
}

/// Merge-base of two refs in `repo`, `""` when none.
pub fn merge_base_in(repo: &Path, a: &str, b: &str) -> String {
    let (code, out) = run_git_in(repo, &["merge-base", a, b]);
    if code == 0 {
        out.trim().to_string()
    } else {
        String::new()
    }
}

/// Exit code for a report under `--strict`.
pub fn exit_code(report: &SurfaceReport, strict: bool) -> i32 {
    if strict && report.has_findings() {
        1
    } else {
        0
    }
}

/// CLI options mirroring upstream `--base/--head/--strict/--json`.
#[derive(Debug, Clone)]
pub struct Options {
    pub base: String,
    pub head: String,
    pub strict: bool,
    pub json_out: Option<String>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            base: "origin/main".to_string(),
            head: "HEAD".to_string(),
            strict: false,
            json_out: None,
        }
    }
}

/// Parse `std::env::args`-style arguments (program name first, like upstream).
pub fn parse_args(args: &[String]) -> Options {
    let mut opts = Options::default();
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--base" => {
                i += 1;
                if i < args.len() {
                    opts.base = args[i].clone();
                }
            }
            "--head" => {
                i += 1;
                if i < args.len() {
                    opts.head = args[i].clone();
                }
            }
            "--strict" => opts.strict = true,
            "--json" => {
                i += 1;
                if i < args.len() {
                    opts.json_out = Some(args[i].clone());
                }
            }
            arg if arg.starts_with("--base=") => {
                opts.base = arg["--base=".len()..].to_string();
            }
            arg if arg.starts_with("--head=") => {
                opts.head = arg["--head=".len()..].to_string();
            }
            arg if arg.starts_with("--json=") => {
                opts.json_out = Some(arg["--json=".len()..].to_string());
            }
            _ => {}
        }
        i += 1;
    }
    opts
}

/// Run the check in `repo`; prints the report, writes `--json` when set.
/// Returns the process exit code (0 advisory, 1 findings under `--strict`,
/// 2 unresolvable ref or missing merge-base).
pub fn run_in(repo: &Path, opts: &Options) -> i32 {
    use std::io::Write as _;
    for r in [&opts.base, &opts.head] {
        if !ref_exists_in(repo, r) {
            let _ = writeln!(
                std::io::stderr(),
                "public-surface: cannot resolve ref '{r}' (fetch it first); refusing to report a clean diff"
            );
            return 2;
        }
    }
    let base = merge_base_in(repo, &opts.base, &opts.head);
    if base.is_empty() {
        let _ = writeln!(
            std::io::stderr(),
            "public-surface: no merge-base between '{}' and '{}'",
            opts.base,
            opts.head
        );
        return 2;
    }
    let report = diff_surface_in(repo, &base, &opts.head);
    println!("{}", render(&report));
    if let Some(json_path) = &opts.json_out {
        let value = serde_json::json!({
            "dropped_names": report.dropped_names,
            "dropped_methods": report.dropped_methods,
            "test_drops": report.test_drops,
        });
        let full = if Path::new(json_path).is_absolute() {
            json_path.clone()
        } else {
            repo.join(json_path).to_string_lossy().into_owned()
        };
        let _ = std::fs::write(full, format!("{value:#}"));
    }
    exit_code(&report, opts.strict)
}

/// Run the check in the current directory with real process args.
pub fn run() -> i32 {
    let args: Vec<String> = std::env::args().collect();
    run_in(Path::new("."), &parse_args(&args))
}
