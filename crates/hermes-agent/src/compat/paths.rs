//! Repo paths through the same `MOVES` table the import finder reads.
//!
//! PARITY: `hermes_agent/compat/paths.py` @ a6d60ed (whole module).
//!
//! Guards, lint baselines and scan lists name files by the path they had
//! before a move. [`PathMoves::current`] says where such a path lives now (to
//! find files); [`PathMoves::original`] says what a file's path was before any
//! move (to judge a file against keys written in the old paths). A data file
//! follows its directory. Both leave a path alone when nothing moved it, so
//! with `MOVES` empty they are the identity.
//!
//! DIVERGENCE: upstream imports `MOVES` from `hermes_agent/compat/moves.py`
//! and `current_name` from `hermes_agent/compat/finder.py`. Neither lane has
//! landed here yet, so [`DEFAULT_MOVES`] and [`current_name`] are verbatim
//! local mirrors (documented at each item). When those lanes land, dedupe
//! against `crate::compat::moves::MOVES` / the finder port.
//!
//! DIVERGENCE: Python raises on the error paths (`ValueError` from
//! `literal_eval`, `SyntaxError` from `ast.parse`, `OSError` from
//! `read_text`). The Rust port returns [`Result`]s with
//! [`MovesParseError`]/[`TreeMovesError`] instead of panicking, and
//! `tree_moves` returns `Arc<PathMoves>` so the process-wide
//! `functools.cache` can share one instance per root.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

/// PARITY: `MOVES` from `hermes_agent/compat/moves.py` @ a6d60ed, verbatim in
/// insertion order ("path guards judge the target by the first key that names
/// it, so the oldest one is listed first"). Private pending the
/// `hermes_agent.compat.moves` lane; dedupe when it lands.
static DEFAULT_MOVES: &[(&str, &str)] = &[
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
    (
        "tools.browser_supervisor_capture",
        "browser.supervisor_capture",
    ),
    ("tools.checkpoint_manager", "agent.checkpoints.manager"),
    ("tools.environments", "terminal_backends"),
    ("tools.environments.base", "terminal_backends.environment"),
    ("tools.clarify_gateway", "approval.clarify_gateway"),
    (
        "tools.credential_files",
        "terminal_backends.credential_files",
    ),
    ("tools.daemon_pool", "agent.daemon_pool"),
    ("tools.env_passthrough", "terminal_backends.env_passthrough"),
    (
        "tools.file_tools_paths",
        "terminal_backends.workspace_paths",
    ),
    ("tools.human_input_hooks", "approval.human_input_hooks"),
    ("tools.interpreter_shutdown", "agent.interpreter_shutdown"),
    ("tools.mcp_elicitation_form", "tools.mcp.elicitation_form"),
    ("tools.mcp_oauth", "tools.mcp.oauth"),
    ("tools.mcp_tool_agent", "agent.tool_snapshot"),
    ("tools.mcp_tool_discovery", "tools.mcp.discovery"),
    ("tools.path_security", "utils.path_safety"),
    ("tools.plugin_guard", "hermes_cli.plugins_install_scan"),
    (
        "tools.process_registry",
        "terminal_backends.process_registry",
    ),
    (
        "tools.process_registry_awaiting",
        "agent.completion_notices.awaiting",
    ),
    (
        "tools.pty_query_responder",
        "terminal_backends.pty_query_responder",
    ),
    (
        "tools.self_repo_guard",
        "approval.detection.self_repo_guard",
    ),
    ("tools.slash_confirm", "approval.slash_confirm"),
    ("tools.terminal_scope", "terminal_backends.terminal_scope"),
    ("tools.terminal_tool_backends", "terminal_backends.backends"),
    (
        "tools.terminal_tool_lifecycle",
        "terminal_backends.lifecycle",
    ),
    (
        "tools.terminal_tool_macos_open",
        "terminal_backends.macos_open",
    ),
    ("tools.terminal_tool_sudo", "terminal_backends.sudo"),
    ("tools.tts_streaming", "speech.synthesis.streaming"),
    ("tools.url_safety", "utils.url_safety"),
    ("tools.write_approval", "approval.write_approval"),
    // tools/context.py holds three old modules; tools.interrupt comes first
    // because path guards judge a file by its first key.
    ("tools.interrupt", "tools.context"),
    ("tools.hosted_tool_policy", "tools.context"),
    ("tools.thread_context", "tools.context"),
    // tools/results.py holds five old modules; releases reach these two. The
    // largest comes first.
    ("tools.tool_result_storage", "tools.results"),
    ("tools.tool_output_limits", "tools.results"),
    // Releases import it in a fresh process after an update.
    ("toolsets", "tools.toolsets"),
    // tools/deferral.py holds both; tools.tool_search comes first because path
    // guards judge a file by its first key.
    ("tools.tool_search", "tools.deferral"),
    ("tools.tool_search_validation", "tools.deferral"),
    ("tools.approval_detection", "approval.detection.patterns"),
    ("tools.approval_floors", "approval.floors"),
    ("tools.approval_prompt", "approval.prompt"),
    ("tools.approval_smart", "approval.smart"),
    ("tools.async_delegation", "agent.subagents.background"),
    ("tools.browser_session_cdp", "browser.session_cdp"),
    (
        "tools.browser_session_lifecycle",
        "browser.session_lifecycle",
    ),
    ("tools.delegate_tool", "agent.subagents.spawn"),
    ("tools.delegate_tool_config", "agent.subagents.config"),
    ("tools.delegate_tool_registry", "agent.subagents.registry"),
    ("tools.delegation_live_log", "agent.subagents.live_log"),
    (
        "tools.environments.base_output",
        "terminal_backends.environment_output",
    ),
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
    (
        "tools.transcription_tools",
        "speech.transcription.transcriber",
    ),
    (
        "tools.tts_text_normalize",
        "speech.synthesis.text_normalize",
    ),
    ("tools.tts_tool_providers", "speech.synthesis.providers"),
    ("tools.voice_live", "speech.voice.live"),
    ("tools.voice_mode", "speech.voice.mode"),
    (
        "tools.voice_mode_transcript",
        "speech.voice_mode_transcript",
    ),
    // Folded into session_rules.turns by the storage interface (#149567).
    ("agent.message_content", "session_rules.turns"),
    // Folded into sqlite_support by the storage interface (#151855).
    ("hermes_state_wal", "sqlite_support"),
];

/// PARITY: `hermes_agent/compat/finder.py` `current_name` @ a6d60ed. The
/// current name for `name` by its longest dotted prefix that is a key of
/// `moves`. Local mirror pending the finder lane.
fn current_name(name: &str, moves: &HashMap<String, String>) -> Option<String> {
    let parts: Vec<&str> = name.split('.').collect();
    for size in (1..=parts.len()).rev() {
        let old = parts[..size].join(".");
        if let Some(new) = moves.get(&old) {
            // `old` is an exact byte prefix of `name` (joined from its own
            // parts), so slicing at `old.len()` is a char boundary.
            return Some(format!("{}{}", new, &name[old.len()..]));
        }
    }
    None
}

/// PARITY: `_directory` (upstream lines 15-21).
fn directory(path: &str, table: &HashMap<String, String>) -> String {
    let parts: Vec<&str> = path.split('/').collect();
    if parts.iter().any(|part| part.is_empty()) || parts.iter().any(|part| part.contains('.')) {
        return path.to_string();
    }
    match current_name(&parts.join("."), table) {
        None => path.to_string(),
        Some(mapped) => mapped.replace('.', "/"),
    }
}

/// PARITY: `_map` (upstream lines 24-35).
fn map_path(path: &str, table: &HashMap<String, String>) -> String {
    if table.is_empty() {
        return path.to_string();
    }
    if let Some(stripped) = path.strip_suffix('/') {
        return format!("{}/", directory(stripped, table));
    }
    let (head, last) = match path.rfind('/') {
        Some(index) => (&path[..index], &path[index + 1..]),
        None => ("", path),
    };
    if last == "__init__.py" {
        return if head.is_empty() {
            path.to_string()
        } else {
            format!("{}/__init__.py", directory(head, table))
        };
    }
    if let Some(stem) = last.strip_suffix(".py") {
        let module_path = if head.is_empty() {
            stem.to_string()
        } else {
            format!("{}/{}", head, stem)
        };
        return format!("{}.py", directory(&module_path, table));
    }
    if last.contains('.') {
        return if head.is_empty() {
            path.to_string()
        } else {
            format!("{}/{}", directory(head, table), last)
        };
    }
    directory(path, table)
}

/// Error from reading a `MOVES` table out of a `moves.py` text.
///
/// PARITY: the `ValueError`/`SyntaxError` upstream raises from
/// `ast.literal_eval`/`ast.parse`.
#[derive(Debug, thiserror::Error)]
#[error("invalid MOVES table in moves.py source: {0}")]
pub struct MovesParseError(String);

impl MovesParseError {
    fn new(message: impl Into<String>) -> Self {
        MovesParseError(message.into())
    }
}

/// PARITY: `moves_from_source` (upstream lines 38-45): the `MOVES` table in
/// the text of a `moves.py`, read without importing it (any tree's copy).
///
/// Returns the pairs in the dict literal's insertion order, with a duplicate
/// key keeping its first position and its last value (Python dict semantics).
///
/// DIVERGENCE: the parser accepts exactly the form every `moves.py` copy uses
/// — a top-level `MOVES = {...}` / `MOVES: dict[str, str] = {...}` holding a
/// dict display of string to string, with comments, blank lines, trailing
/// commas, single/double-quoted strings, `r`/`u` prefixes, and the common
/// escapes (plus `\x` and `\u`). Other literal shapes (list-of-pairs, bytes or
/// f-strings, non-string entries) raise [`MovesParseError`] here, where
/// upstream defers the breakage to the first call into the table. Anything the
/// real `ast` would reject (statement-level handling only) may be accepted.
pub fn moves_from_source(source: Option<&str>) -> Result<Vec<(String, String)>, MovesParseError> {
    let chars: Vec<char> = source.unwrap_or("").chars().collect();
    let mut index = 0;
    // True until any non-newline character is consumed on the current line, so
    // only module-top-level (column 0) statements can start an assignment,
    // like `ast.parse(...).body`.
    let mut line_start = true;
    while index < chars.len() {
        let character = chars[index];
        if character == '\n' {
            line_start = true;
            index += 1;
            continue;
        }
        if character == ' ' || character == '\t' || character == '\r' {
            line_start = false;
            index += 1;
            continue;
        }
        if character == '#' {
            while index < chars.len() && chars[index] != '\n' {
                index += 1;
            }
            continue;
        }
        if character == '"' || character == '\'' {
            skip_string(&chars, &mut index);
            line_start = false;
            continue;
        }
        if character == '\\' {
            if chars.get(index + 1) == Some(&'\n') {
                index += 2;
                continue;
            }
            line_start = false;
            index += 1;
            continue;
        }
        if line_start && starts_moves_token(&chars, index) {
            if let Some(pairs) = try_moves_assignment(&chars, &mut index)? {
                return Ok(pairs);
            }
            // Not an assignment after all (`MOVES == x`, bare `MOVES`, ...):
            // keep scanning the rest of the line.
            line_start = false;
            index += "MOVES".len();
            continue;
        }
        line_start = false;
        index += 1;
    }
    Ok(Vec::new())
}

/// Whether the identifier at `index` is exactly `MOVES`.
fn starts_moves_token(chars: &[char], index: usize) -> bool {
    chars[index..].starts_with(&['M', 'O', 'V', 'E', 'S'])
        && !chars
            .get(index + 5)
            .is_some_and(|next| next.is_alphanumeric() || *next == '_')
}

/// From a just-matched `MOVES` token at `*index`, attempt to read the value of
/// an assignment. On success advances `*index` past the statement; otherwise
/// leaves `*index` at the `MOVES` token.
fn try_moves_assignment(
    chars: &[char],
    index: &mut usize,
) -> Result<Option<Vec<(String, String)>>, MovesParseError> {
    let mut probe = *index + "MOVES".len();
    while matches!(chars.get(probe), Some(' ' | '\t')) {
        probe += 1;
    }
    match chars.get(probe) {
        Some('=') if chars.get(probe + 1) != Some(&'=') => {}
        Some(':') => {
            // Annotated assignment: find the `=` outside brackets and strings.
            probe += 1;
            let mut depth = 0i32;
            while probe < chars.len() {
                let character = chars[probe];
                if character == '"' || character == '\'' {
                    skip_string(chars, &mut probe);
                    continue;
                }
                if character == '\\' && chars.get(probe + 1) == Some(&'\n') {
                    probe += 2;
                    continue;
                }
                match character {
                    '[' | '(' | '{' => depth += 1,
                    ']' | ')' | '}' => depth -= 1,
                    '=' if depth == 0 && chars.get(probe + 1) != Some(&'=') => break,
                    '\n' if depth <= 0 => return Ok(None),
                    _ => {}
                }
                probe += 1;
            }
            if probe >= chars.len() || chars[probe] != '=' {
                return Ok(None);
            }
        }
        _ => return Ok(None),
    }
    // Skip whitespace and continuation backslashes before the value.
    let mut value_start = probe + 1;
    loop {
        while matches!(chars.get(value_start), Some(' ' | '\t' | '\r')) {
            value_start += 1;
        }
        if chars.get(value_start) == Some(&'\\') && chars.get(value_start + 1) == Some(&'\n') {
            value_start += 2;
        } else {
            break;
        }
    }
    let value_end = literal_end(chars, value_start)?;
    // After the literal only a comment or the end of the line may follow.
    let mut after = value_end;
    loop {
        while matches!(chars.get(after), Some(' ' | '\t' | '\r')) {
            after += 1;
        }
        if chars.get(after) == Some(&'\\') && chars.get(after + 1) == Some(&'\n') {
            after += 2;
        } else {
            break;
        }
    }
    if after < chars.len() && chars[after] != '\n' && chars[after] != '#' {
        return Err(MovesParseError::new(
            "MOVES assignment is not a bare dict literal",
        ));
    }
    let pairs = parse_string_pairs(&chars[value_start..value_end])?;
    *index = after;
    Ok(Some(pairs))
}

/// End of a literal expression starting at `start`: the close of the outer
/// bracket for `{...}`/`[...]`/`(...)`, or the end of the line for a scalar.
fn literal_end(chars: &[char], start: usize) -> Result<usize, MovesParseError> {
    let mut index = start;
    let mut depth = 0i32;
    let mut seen_bracket = false;
    while index < chars.len() {
        let character = chars[index];
        if character == '"' || character == '\'' {
            skip_string(chars, &mut index);
            continue;
        }
        if character == '#' {
            while index < chars.len() && chars[index] != '\n' {
                index += 1;
            }
            continue;
        }
        match character {
            '[' | '(' | '{' => {
                depth += 1;
                seen_bracket = true;
                index += 1;
            }
            ']' | ')' | '}' => {
                depth -= 1;
                index += 1;
                if depth == 0 && seen_bracket {
                    return Ok(index);
                }
                if depth < 0 {
                    return Err(MovesParseError::new("unbalanced brackets in MOVES value"));
                }
            }
            '\n' if depth == 0 && !seen_bracket => return Ok(index),
            _ => index += 1,
        }
    }
    if seen_bracket && depth != 0 {
        return Err(MovesParseError::new("unterminated MOVES value"));
    }
    Ok(index)
}

/// Skip whitespace, comments and line continuations.
fn skip_ws_comments(chars: &[char], index: &mut usize) {
    while *index < chars.len() {
        match chars[*index] {
            ' ' | '\t' | '\r' | '\n' => *index += 1,
            '#' => {
                while *index < chars.len() && chars[*index] != '\n' {
                    *index += 1;
                }
            }
            '\\' if chars.get(*index + 1) == Some(&'\n') => *index += 2,
            _ => break,
        }
    }
}

/// Consume a string literal without decoding it (used by the statement walker).
fn skip_string(chars: &[char], index: &mut usize) {
    let Some(&quote) = chars.get(*index) else {
        return;
    };
    if quote != '"' && quote != '\'' {
        return;
    }
    let triple = chars.get(*index + 1) == Some(&quote) && chars.get(*index + 2) == Some(&quote);
    *index += if triple { 3 } else { 1 };
    while *index < chars.len() {
        if chars[*index] == '\\' {
            *index += 2;
            continue;
        }
        if chars[*index] == quote {
            if !triple {
                *index += 1;
                return;
            }
            if chars.get(*index + 1) == Some(&quote) && chars.get(*index + 2) == Some(&quote) {
                *index += 3;
                return;
            }
        }
        if !triple && chars[*index] == '\n' {
            return;
        }
        *index += 1;
    }
}

/// Parse one string literal at `*index`, decoding escapes.
fn parse_string(chars: &[char], index: &mut usize) -> Result<String, MovesParseError> {
    let mut raw = false;
    loop {
        match chars.get(*index) {
            Some('r') => {
                raw = true;
                *index += 1;
            }
            Some('u') => *index += 1,
            _ => break,
        }
    }
    let Some(&quote @ ('"' | '\'')) = chars.get(*index) else {
        return Err(MovesParseError::new(
            "MOVES table entries must be string literals",
        ));
    };
    let triple = chars.get(*index + 1) == Some(&quote) && chars.get(*index + 2) == Some(&quote);
    *index += if triple { 3 } else { 1 };
    let mut out = String::new();
    loop {
        let Some(&character) = chars.get(*index) else {
            return Err(MovesParseError::new("unterminated string in MOVES table"));
        };
        if character == '\\' {
            *index += 1;
            let Some(&escaped) = chars.get(*index) else {
                return Err(MovesParseError::new("unterminated string in MOVES table"));
            };
            *index += 1;
            if raw {
                // A raw literal keeps the backslash, except it cannot end in
                // one; an escaped quote does not close it.
                out.push('\\');
                out.push(escaped);
                continue;
            }
            match escaped {
                '\\' => out.push('\\'),
                '\'' => out.push('\''),
                '"' => out.push('"'),
                'n' => out.push('\n'),
                'r' => out.push('\r'),
                't' => out.push('\t'),
                '\n' => {} // line continuation inside the literal
                'x' => {
                    let value = parse_hex(chars, index, 2)?;
                    out.push(value);
                }
                'u' => {
                    let value = parse_hex(chars, index, 4)?;
                    out.push(value);
                }
                // A non-raw literal keeps the backslash for unknown escapes.
                other => {
                    out.push('\\');
                    out.push(other);
                }
            }
            continue;
        }
        if character == quote {
            if !triple {
                *index += 1;
                return Ok(out);
            }
            if chars.get(*index + 1) == Some(&quote) && chars.get(*index + 2) == Some(&quote) {
                *index += 3;
                return Ok(out);
            }
            out.push(character);
            *index += 1;
            continue;
        }
        if !triple && character == '\n' {
            return Err(MovesParseError::new("unterminated string in MOVES table"));
        }
        out.push(character);
        *index += 1;
    }
}

/// Read `digits` hex digits at `*index` after an escape.
fn parse_hex(chars: &[char], index: &mut usize, digits: usize) -> Result<char, MovesParseError> {
    let mut value: u32 = 0;
    for _ in 0..digits {
        let Some(&digit) = chars.get(*index) else {
            return Err(MovesParseError::new("truncated hex escape in MOVES table"));
        };
        let Some(weight) = digit.to_digit(16) else {
            return Err(MovesParseError::new("invalid hex escape in MOVES table"));
        };
        value = value * 16 + weight;
        *index += 1;
    }
    char::from_u32(value).ok_or_else(|| MovesParseError::new("invalid hex escape in MOVES table"))
}

/// Parse the captured dict-display value into ordered string pairs.
fn parse_string_pairs(chars: &[char]) -> Result<Vec<(String, String)>, MovesParseError> {
    let mut index = 0;
    skip_ws_comments(chars, &mut index);
    if chars.get(index) != Some(&'{') {
        return Err(MovesParseError::new(
            "MOVES value must be a dict display of strings",
        ));
    }
    index += 1;
    let mut pairs: Vec<(String, String)> = Vec::new();
    loop {
        skip_ws_comments(chars, &mut index);
        match chars.get(index) {
            None => return Err(MovesParseError::new("unterminated MOVES dict")),
            Some('}') => break,
            Some(',') => {
                index += 1;
            }
            Some(_) => {
                let key = parse_string(chars, &mut index)?;
                skip_ws_comments(chars, &mut index);
                if chars.get(index) != Some(&':') {
                    return Err(MovesParseError::new("expected ':' in MOVES dict"));
                }
                index += 1;
                skip_ws_comments(chars, &mut index);
                let value = parse_string(chars, &mut index)?;
                // A duplicate key keeps its first position and its last value.
                if let Some(slot) = pairs.iter_mut().find(|(existing, _)| *existing == key) {
                    slot.1 = value;
                } else {
                    pairs.push((key, value));
                }
                skip_ws_comments(chars, &mut index);
                match chars.get(index) {
                    Some(',') | Some('}') => {}
                    _ => return Err(MovesParseError::new("expected ',' or '}' in MOVES dict")),
                }
            }
        }
    }
    index += 1;
    skip_ws_comments(chars, &mut index);
    if index < chars.len() {
        return Err(MovesParseError::new(
            "trailing characters after the MOVES dict literal",
        ));
    }
    Ok(pairs)
}

/// `name` stepped back through the inverse table until it stops changing.
///
/// PARITY: `_undo` (upstream lines 48-55). A module moved again inside a
/// package that had already moved needs two steps back; the loop is capped at
/// eight applications, matching the upstream `range(8)`.
fn undo(name: &str, step: &dyn Fn(&str) -> String) -> String {
    let mut name = name.to_string();
    for _ in 0..8 {
        let before = name.clone();
        name = step(&before);
        if name == before {
            break;
        }
    }
    name
}

/// A `MOVES` table bound to its inverse.
///
/// PARITY: `PathMoves` (upstream lines 58-103). DIVERGENCE: the `.moves` and
/// `.inverse` attributes are private; no upstream consumer reads them.
#[derive(Debug, Clone)]
pub struct PathMoves {
    moves: HashMap<String, String>,
    inverse: HashMap<String, String>,
}

impl PathMoves {
    /// Build from `(old, new)` pairs in table order.
    ///
    /// PARITY: `PathMoves.__init__`. After a second move both the first name
    /// and the intermediate one under `hermes_agent/` map to the last name;
    /// the first name, which lies outside `hermes_agent/`, is the original.
    pub fn new<'a, I>(moves: I) -> Self
    where
        I: IntoIterator<Item = (&'a str, &'a str)>,
    {
        let pairs: Vec<(String, String)> = moves
            .into_iter()
            .map(|(old, new)| (old.to_string(), new.to_string()))
            .collect();
        let moves: HashMap<String, String> = pairs.iter().cloned().collect();
        let mut ordered: Vec<&(String, String)> = pairs.iter().collect();
        // Stable sort matching the upstream key `old.startswith("hermes_agent.")`.
        ordered.sort_by_key(|item| item.0.starts_with("hermes_agent."));
        let mut inverse: HashMap<String, String> = HashMap::new();
        for (old, new) in ordered {
            inverse.entry(new.clone()).or_insert_with(|| old.clone());
        }
        PathMoves { moves, inverse }
    }

    /// PARITY: `PathMoves.current` — where the path lives now.
    pub fn current(&self, path: &str) -> String {
        map_path(path, &self.moves)
    }

    /// PARITY: `PathMoves.original` — what the path was before any move.
    pub fn original(&self, path: &str) -> String {
        undo(path, &|path| map_path(path, &self.inverse))
    }

    /// PARITY: `PathMoves.module` — the current module name, or `name`.
    pub fn module(&self, name: &str) -> String {
        current_name(name, &self.moves).unwrap_or_else(|| name.to_string())
    }

    /// PARITY: `PathMoves.original_module` — the first module name.
    pub fn original_module(&self, name: &str) -> String {
        undo(name, &|name| {
            current_name(name, &self.inverse).unwrap_or_else(|| name.to_string())
        })
    }

    /// PARITY: `PathMoves.current_globs` — `pattern` and the patterns that
    /// find its moved matches, for a glob over old paths. Upstream returns a
    /// tuple; the pattern is first and the rest are sorted.
    pub fn current_globs(&self, pattern: &str) -> Vec<String> {
        if self.moves.is_empty() || !pattern.chars().any(|c| matches!(c, '*' | '?' | '[')) {
            return vec![self.current(pattern)];
        }
        let (head, tail) = match pattern.rfind('/') {
            Some(index) => (&pattern[..index], &pattern[index + 1..]),
            None => ("", pattern),
        };
        let mut found: Vec<String> = vec![pattern.to_string()];
        if !head.is_empty() && !head.chars().any(|c| matches!(c, '*' | '?' | '[')) {
            found.push(format!("{}/{}", self.current(head), tail));
        }
        for old in self.moves.keys() {
            let candidate = format!("{}.py", old.replace('.', "/"));
            if fnmatch(pattern, &candidate) {
                let new = self.current(&candidate);
                let same_name = last_segment(&new) == last_segment(&candidate);
                if same_name {
                    let new_dir = match new.rfind('/') {
                        Some(index) => &new[..index],
                        None => "",
                    };
                    found.push(format!("{}/{}", new_dir, tail));
                } else {
                    found.push(new);
                }
            }
        }
        let mut rest: Vec<String> = found.into_iter().filter(|found| found != pattern).collect();
        rest.sort();
        rest.dedup();
        let mut result = vec![pattern.to_string()];
        result.extend(rest);
        result
    }
}

fn last_segment(path: &str) -> &str {
    match path.rfind('/') {
        Some(index) => &path[index + 1..],
        None => path,
    }
}

/// PARITY: `tree_moves` (upstream lines 106-110): `MOVES` as the checkout at
/// `root` holds it, for a guard that scans a tree other than its own.
///
/// DIVERGENCE: `functools.cache` becomes a process-wide cache keyed by the
/// root, returning `Arc<PathMoves>`; errors are not cached, matching
/// `functools.cache`.
pub fn tree_moves(root: &Path) -> Result<Arc<PathMoves>, TreeMovesError> {
    static TREE_CACHE: OnceLock<Mutex<HashMap<PathBuf, Arc<PathMoves>>>> = OnceLock::new();
    let cache = TREE_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let mut cache = cache.lock().expect("tree_moves cache mutex poisoned");
    if let Some(found) = cache.get(root) {
        return Ok(Arc::clone(found));
    }
    let moves = Arc::new(PathMoves::new(
        read_tree_moves(root)?
            .iter()
            .map(|(old, new)| (old.as_str(), new.as_str())),
    ));
    cache.insert(root.to_path_buf(), Arc::clone(&moves));
    Ok(moves)
}

/// Error from reading a tree's `moves.py`.
#[derive(Debug, thiserror::Error)]
pub enum TreeMovesError {
    #[error("failed to read {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error(transparent)]
    Parse(#[from] MovesParseError),
}

fn read_tree_moves(root: &Path) -> Result<Vec<(String, String)>, TreeMovesError> {
    let moves_file = root.join("hermes_agent").join("compat").join("moves.py");
    if !moves_file.is_file() {
        return Ok(Vec::new());
    }
    let source = std::fs::read_to_string(&moves_file).map_err(|source| TreeMovesError::Io {
        path: moves_file.clone(),
        source,
    })?;
    // Upstream reads with encoding="utf-8-sig", which strips one leading BOM.
    let source = source.strip_prefix('\u{feff}').unwrap_or(&source);
    moves_from_source(Some(source)).map_err(TreeMovesError::Parse)
}

/// PARITY: `_DEFAULT = PathMoves(MOVES)` plus the module-level aliases.
fn default_moves() -> &'static PathMoves {
    static DEFAULT: OnceLock<PathMoves> = OnceLock::new();
    DEFAULT.get_or_init(|| PathMoves::new(DEFAULT_MOVES.iter().copied()))
}

/// PARITY: `current_path`.
pub fn current_path(path: &str) -> String {
    default_moves().current(path)
}

/// PARITY: `original_path`.
pub fn original_path(path: &str) -> String {
    default_moves().original(path)
}

/// PARITY: `current_module`.
pub fn current_module(name: &str) -> String {
    default_moves().module(name)
}

/// PARITY: `original_module`.
pub fn original_module(name: &str) -> String {
    default_moves().original_module(name)
}

/// PARITY: `current_globs`.
pub fn current_globs(pattern: &str) -> Vec<String> {
    default_moves().current_globs(pattern)
}

/// PARITY: `fnmatch.fnmatch` as `current_globs` uses it. POSIX `normcase` is
/// the identity; on Windows it lowercases and flips `/` to `\`, so the port
/// mirrors `os.path.normcase` per platform.
#[cfg(windows)]
fn normcase(text: &str) -> String {
    text.to_lowercase().replace('/', "\\")
}

#[cfg(not(windows))]
fn normcase(text: &str) -> String {
    text.to_string()
}

fn fnmatch(pattern: &str, name: &str) -> bool {
    match_chars(
        &normcase(pattern).chars().collect::<Vec<_>>(),
        &normcase(name).chars().collect::<Vec<_>>(),
    )
}

fn match_chars(pattern: &[char], name: &[char]) -> bool {
    let Some((&head, pattern_rest)) = pattern.split_first() else {
        return name.is_empty();
    };
    match head {
        '*' => {
            let mut rest = pattern_rest;
            while rest.first() == Some(&'*') {
                rest = &rest[1..];
            }
            (0..=name.len()).any(|skip| match_chars(rest, &name[skip..]))
        }
        '?' => match name.split_first() {
            Some((_, name_rest)) => match_chars(pattern_rest, name_rest),
            None => false,
        },
        '[' => match_class(pattern, name),
        literal => match name.split_first() {
            Some((&first, name_rest)) if first == literal => match_chars(pattern_rest, name_rest),
            _ => false,
        },
    }
}

/// Match a `[...]` class the way `fnmatch.translate` reads it: `!` negates
/// when it is the first member, a leading `]` is a member, an unterminated `[`
/// is a literal, and `a-z` style ranges apply.
fn match_class(pattern: &[char], name: &[char]) -> bool {
    let mut index = 1;
    let negate = pattern.get(index) == Some(&'!');
    if negate {
        index += 1;
    }
    let members_start = index;
    if pattern.get(index) == Some(&']') {
        index += 1;
    }
    while index < pattern.len() && pattern[index] != ']' {
        index += 1;
    }
    if index >= pattern.len() {
        // Unterminated: the `[` is a literal character.
        return match name.split_first() {
            Some(('[', name_rest)) => match_chars(&pattern[1..], name_rest),
            _ => false,
        };
    }
    let body = &pattern[members_start..index];
    let after = &pattern[index + 1..];
    let Some((&first, name_rest)) = name.split_first() else {
        return false;
    };
    if class_hit(body, first) != negate {
        match_chars(after, name_rest)
    } else {
        false
    }
}

/// DIVERGENCE: an empty range (`[a-!]`) matches nothing here; Python's
/// translate mangles it into a degenerate class (for `[a-!]` a class that
/// excludes exactly `-`).
fn class_hit(body: &[char], candidate: char) -> bool {
    let mut index = 0;
    while index < body.len() {
        if index + 2 < body.len() && body[index + 1] == '-' {
            if candidate >= body[index] && candidate <= body[index + 2] {
                return true;
            }
            index += 3;
        } else {
            if body[index] == candidate {
                return true;
            }
            index += 1;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_table_is_the_identity() {
        let moves = PathMoves::new(Vec::<(&str, &str)>::new());
        assert_eq!(moves.current("any/path.py"), "any/path.py");
        assert_eq!(moves.original("any/path.py"), "any/path.py");
        assert_eq!(moves.module("any.module"), "any.module");
        assert_eq!(moves.original_module("any.module"), "any.module");
        assert_eq!(moves.current_globs("any/*.py"), vec!["any/*.py"]);
    }

    #[test]
    fn current_maps_moved_files_packages_and_data_files() {
        let moves = PathMoves::new([("pkg", "hermes_agent.pkg")]);
        assert_eq!(moves.current("pkg/mod.py"), "hermes_agent/pkg/mod.py");
        assert_eq!(moves.current("pkg"), "hermes_agent/pkg");
        assert_eq!(moves.current("pkg/"), "hermes_agent/pkg/");
        // A data file follows its directory.
        assert_eq!(
            moves.current("pkg/sub/file.txt"),
            "hermes_agent/pkg/sub/file.txt"
        );
        assert_eq!(
            moves.current("pkg/__init__.py"),
            "hermes_agent/pkg/__init__.py"
        );
        assert_eq!(moves.current("__init__.py"), "__init__.py");
    }

    #[test]
    fn current_module_maps_longest_dotted_prefix() {
        let moves = PathMoves::new([("a.b", "x.y")]);
        assert_eq!(moves.module("a.b.c"), "x.y.c");
        assert_eq!(moves.module("a.b"), "x.y");
        assert_eq!(moves.module("a"), "a");
        assert_eq!(moves.module("zzz"), "zzz");
    }

    #[test]
    fn current_is_a_single_application_not_a_chain() {
        let moves = PathMoves::new([("a", "pkg.b"), ("pkg.b", "pkg.c")]);
        assert_eq!(moves.module("a"), "pkg.b");
    }

    #[test]
    fn original_steps_back_until_it_stops_changing() {
        let moves = PathMoves::new([("a", "pkg.b"), ("pkg.b", "pkg.c")]);
        // A module moved again inside a package that had already moved needs
        // two steps back.
        assert_eq!(moves.original("pkg/c.py"), "a.py");
        assert_eq!(moves.original_module("pkg.c"), "a");
        assert_eq!(moves.original_module("pkg.b"), "a");
    }

    #[test]
    fn undo_is_capped_at_eight_applications() {
        let nine: Vec<(String, String)> = (0..9)
            .map(|index| (format!("m{index}"), format!("m{}", index + 1)))
            .collect();
        let moves = PathMoves::new(nine.iter().map(|(old, new)| (old.as_str(), new.as_str())));
        // Eight steps back from m9 lands on m1, not the fixpoint m0.
        assert_eq!(moves.original_module("m9"), "m1");

        let eight: Vec<(String, String)> = (0..8)
            .map(|index| (format!("m{index}"), format!("m{}", index + 1)))
            .collect();
        let moves = PathMoves::new(eight.iter().map(|(old, new)| (old.as_str(), new.as_str())));
        assert_eq!(moves.original_module("m8"), "m0");
    }

    #[test]
    fn a_hermes_agent_key_never_becomes_the_original() {
        // Mirror of test_install_root_lint.py::test_a_file_moved_twice_...
        let moves = PathMoves::new([
            ("hermes_agent.hermes_constants", "hermes_agent.constants"),
            ("hermes_agent.pkg.old", "hermes_agent.pkg.new"),
            ("hermes_constants", "hermes_agent.constants"),
            ("pkg", "hermes_agent.pkg"),
        ]);
        assert_eq!(
            moves.original("hermes_agent/constants.py"),
            "hermes_constants.py"
        );
        assert_eq!(moves.original("hermes_agent/pkg/new.py"), "pkg/old.py");
        assert_eq!(
            moves.current("hermes_constants.py"),
            "hermes_agent/constants.py"
        );
        assert_eq!(moves.current("pkg/old.py"), "hermes_agent/pkg/old.py");
        // Upstream `_map` applies the table once: "pkg.old" maps by the "pkg"
        // key; the renamed file is found through `original`, not `current`.
    }

    #[test]
    fn hermes_agent_sorting_is_order_insensitive() {
        let forward = PathMoves::new([
            ("hermes_agent.hermes_constants", "hermes_agent.constants"),
            ("hermes_constants", "hermes_agent.constants"),
        ]);
        let backward = PathMoves::new([
            ("hermes_constants", "hermes_agent.constants"),
            ("hermes_agent.hermes_constants", "hermes_agent.constants"),
        ]);
        assert_eq!(
            forward.original("hermes_agent/constants.py"),
            "hermes_constants.py"
        );
        assert_eq!(
            backward.original("hermes_agent/constants.py"),
            "hermes_constants.py"
        );
    }

    #[test]
    fn a_published_module_moved_under_hermes_agent_is_original_outside() {
        // Mirror of test_plugin_validate_private_imports.py
        // ::test_a_published_module_moved_under_hermes_agent_is_public_...
        let moves = PathMoves::new([("hermes_constants", "hermes_agent.hermes_constants")]);
        assert_eq!(
            moves.original_module("hermes_agent.hermes_constants"),
            "hermes_constants"
        );
        assert_eq!(
            moves.module("hermes_constants"),
            "hermes_agent.hermes_constants"
        );
    }

    #[test]
    fn a_package_moved_into_hermes_agent_maps_both_ways() {
        // Mirror of test_install_root_lint.py::test_a_moved_file_is_judged_...
        let moves = PathMoves::new([("pkg", "hermes_agent.pkg")]);
        assert_eq!(moves.original("hermes_agent/pkg/fixed.py"), "pkg/fixed.py");
        assert_eq!(moves.current("pkg/fixed.py"), "hermes_agent/pkg/fixed.py");
    }

    #[test]
    fn an_old_path_regex_still_matches_a_moved_adapter() {
        // Mirror of test_check_profile_scope_patterns.py
        let moves = PathMoves::new([("gateway", "hermes_agent.gateway")]);
        assert_eq!(
            moves.original("hermes_agent/gateway/platforms/acme.py"),
            "gateway/platforms/acme.py"
        );
        assert_eq!(
            moves.original("plugins/platforms/acme/adapter.py"),
            "plugins/platforms/acme/adapter.py"
        );
    }

    #[test]
    fn default_table_maps_files_directories_and_data_files() {
        assert_eq!(current_path("tools/approval.py"), "approval/gate.py");
        assert_eq!(current_path("tools/interrupt.py"), "tools/context.py");
        assert_eq!(
            current_path("tools/bot_desktop/browser.py"),
            "browser/desktop_profile.py"
        );
        assert_eq!(
            current_path("tools/environments/base.py"),
            "terminal_backends/environment.py"
        );
        assert_eq!(current_path("tools/environments"), "terminal_backends");
        // A data file follows its directory.
        assert_eq!(
            current_path("tools/environments/README.md"),
            "terminal_backends/README.md"
        );
        assert_eq!(current_path("toolsets"), "tools/toolsets");
        // Paths the table does not touch stay alone, including the
        // hermes_agent/ prefix itself.
        assert_eq!(current_path("tools"), "tools");
        assert_eq!(
            current_path("hermes_agent/tools/approval.py"),
            "hermes_agent/tools/approval.py"
        );
        assert_eq!(current_path("some/random.py"), "some/random.py");
    }

    #[test]
    fn default_table_maps_back_to_original_paths() {
        assert_eq!(original_path("approval/gate.py"), "tools/approval.py");
        assert_eq!(original_path("tools/context.py"), "tools/interrupt.py");
        assert_eq!(
            original_path("terminal_backends/environment.py"),
            "tools/environments/base.py"
        );
        // A data file follows its directory back.
        assert_eq!(
            original_path("terminal_backends/README.md"),
            "tools/environments/README.md"
        );
        // Old paths stay old.
        assert_eq!(original_path("tools/approval.py"), "tools/approval.py");
    }

    #[test]
    fn default_table_maps_modules() {
        assert_eq!(current_module("tools.approval"), "approval.gate");
        assert_eq!(current_module("toolsets"), "tools.toolsets");
        assert_eq!(current_module("tools.toolsets"), "tools.toolsets");
        assert_eq!(original_module("tools.context"), "tools.interrupt");
        assert_eq!(
            original_module("tools.results"),
            "tools.tool_result_storage"
        );
        assert_eq!(original_module("tools.deferral"), "tools.tool_search");
        assert_eq!(original_module("some.module"), "some.module");
    }

    #[test]
    fn default_table_current_globs() {
        // A literal path maps without keeping the pattern.
        assert_eq!(
            current_globs("tools/bot_desktop/browser.py"),
            vec!["browser/desktop_profile.py"]
        );
        // voice_mode keeps its file name under speech/, so the pattern grows a
        // directory pattern; voice_mode.py is renamed, so it maps to the file.
        assert_eq!(
            current_globs("tools/voice_mode*.py"),
            vec![
                "tools/voice_mode*.py",
                "speech/voice/mode.py",
                "speech/voice_mode*.py",
            ]
        );
    }

    #[test]
    fn current_globs_grows_directory_patterns_for_same_name_moves() {
        let moves = PathMoves::new([("pkg.file", "new.dir.file")]);
        assert_eq!(
            moves.current_globs("pkg/*.py"),
            vec!["pkg/*.py", "new/dir/*.py"]
        );
    }

    #[test]
    fn current_globs_adds_renamed_matches() {
        let moves = PathMoves::new([
            ("pkg.old_name", "new.dir.old_name"),
            ("pkg.other", "new2.other2"),
        ]);
        assert_eq!(
            moves.current_globs("pkg/*.py"),
            vec!["pkg/*.py", "new/dir/*.py", "new2/other2.py"]
        );
    }

    #[test]
    fn current_globs_skips_wildcard_heads() {
        let moves = PathMoves::new([("pkg.old_name", "new.dir.old_name")]);
        assert_eq!(moves.current_globs("pkg/old*/x.py"), vec!["pkg/old*/x.py"]);
    }

    #[test]
    fn current_globs_handles_top_level_moves() {
        let moves = PathMoves::new([("mod", "mod2")]);
        assert_eq!(moves.current_globs("*.py"), vec!["*.py", "mod2.py"]);
        // A move to a name with no directory still adds `/{tail}` (upstream
        // f-string behavior on an empty `rpartition('/')[0]`).
        let identity = PathMoves::new([("mod", "mod")]);
        assert_eq!(identity.current_globs("*.py"), vec!["*.py", "/*.py"]);
    }

    #[test]
    fn current_globs_supports_question_mark_and_classes() {
        let moves = PathMoves::new([("pkg.ab", "x.y")]);
        assert_eq!(
            moves.current_globs("pkg/a?.py"),
            vec!["pkg/a?.py", "x/y.py"]
        );

        let moves = PathMoves::new([("pkg.a", "x.one"), ("pkg.b", "x.two"), ("pkg.c", "x.three")]);
        assert_eq!(
            moves.current_globs("pkg/[ab].py"),
            vec!["pkg/[ab].py", "x/one.py", "x/two.py"]
        );
    }

    #[test]
    fn fnmatch_star_crosses_slashes_like_python() {
        let moves = PathMoves::new([("a.b", "c.d")]);
        assert_eq!(moves.current_globs("*.py"), vec!["*.py", "c/d.py"]);
    }

    #[test]
    fn fnmatch_treats_an_unterminated_bracket_as_a_literal() {
        let moves = PathMoves::new([("pkg.a", "x.one")]);
        assert_eq!(moves.current_globs("pkg/[ab.py"), vec!["pkg/[ab.py"]);
    }

    #[test]
    fn moves_from_source_parses_the_dict_display() {
        assert_eq!(
            moves_from_source(Some("MOVES = {'a.b': 'c.d'}\n")).unwrap(),
            vec![("a.b".to_string(), "c.d".to_string())]
        );
        assert_eq!(
            moves_from_source(Some(
                "MOVES: dict[str, str] = {'x.y': 'z.w', 'tools.approval': 'approval.gate'}\n"
            ))
            .unwrap(),
            vec![
                ("x.y".to_string(), "z.w".to_string()),
                ("tools.approval".to_string(), "approval.gate".to_string()),
            ]
        );
        assert_eq!(moves_from_source(Some("MOVES = {}")).unwrap(), vec![]);
    }

    #[test]
    fn moves_from_source_accepts_none_and_empty() {
        assert_eq!(moves_from_source(None).unwrap(), vec![]);
        assert_eq!(moves_from_source(Some("")).unwrap(), vec![]);
    }

    #[test]
    fn moves_from_source_returns_empty_without_a_moves_assignment() {
        assert_eq!(
            moves_from_source(Some("OTHER = {'a': 'b'}\n")).unwrap(),
            vec![]
        );
        // A bare name, a comparison, an augmented assignment, and an
        // indented assignment are not the module-level MOVES table.
        assert_eq!(moves_from_source(Some("MOVES\n")).unwrap(), vec![]);
        assert_eq!(
            moves_from_source(Some("MOVES == {'a': 'b'}\n")).unwrap(),
            vec![]
        );
        assert_eq!(moves_from_source(Some("MOVES += {}\n")).unwrap(), vec![]);
        assert_eq!(
            moves_from_source(Some("def f():\n    MOVES = {'a': 'b'}\n")).unwrap(),
            vec![]
        );
        assert_eq!(
            moves_from_source(Some("XMOVES = {'a': 'b'}\n")).unwrap(),
            vec![]
        );
    }

    #[test]
    fn moves_from_source_takes_the_first_assignment() {
        assert_eq!(
            moves_from_source(Some("MOVES = {'a': '1'}\nMOVES = {'b': '2'}\n")).unwrap(),
            vec![("a".to_string(), "1".to_string())]
        );
    }

    #[test]
    fn moves_from_source_duplicate_keys_keep_the_last_value() {
        assert_eq!(
            moves_from_source(Some("MOVES = {'a': '1', 'a': '2'}")).unwrap(),
            vec![("a".to_string(), "2".to_string())]
        );
    }

    #[test]
    fn moves_from_source_skips_comments_blank_lines_and_continuations() {
        let source = "MOVES = { # comment\n    'a.b': 'c.d',  # trailing\n\n    'e.f': 'g.h',\n}\n";
        assert_eq!(
            moves_from_source(Some(source)).unwrap(),
            vec![
                ("a.b".to_string(), "c.d".to_string()),
                ("e.f".to_string(), "g.h".to_string()),
            ]
        );
        assert_eq!(
            moves_from_source(Some("MOVES = \\\n    {'a.b': 'c.d'}\n")).unwrap(),
            vec![("a.b".to_string(), "c.d".to_string())]
        );
    }

    #[test]
    fn moves_from_source_decodes_string_literals() {
        assert_eq!(
            moves_from_source(Some(
                "MOVES = {'a\\'b': \"c\\\"d\", 'e': 'f\\\\g', 'h': r'i\\j'}"
            ))
            .unwrap(),
            vec![
                ("a'b".to_string(), "c\"d".to_string()),
                ("e".to_string(), "f\\g".to_string()),
                ("h".to_string(), "i\\j".to_string()),
            ]
        );
    }

    #[test]
    fn moves_from_source_ignores_moves_inside_strings() {
        let source = "\"\"\"\nMOVES = {'x': 'y'}\n\"\"\"\n";
        assert_eq!(moves_from_source(Some(source)).unwrap(), vec![]);
    }

    #[test]
    fn moves_from_source_rejects_non_literal_and_non_string_values() {
        assert!(moves_from_source(Some("MOVES = dict()\n")).is_err());
        assert!(moves_from_source(Some("MOVES = {'a': 1}\n")).is_err());
        assert!(moves_from_source(Some("MOVES = [('a', 'b')]\n")).is_err());
        assert!(moves_from_source(Some("MOVES = {'a': 'b'} ['a']\n")).is_err());
        assert!(moves_from_source(Some("MOVES = {'a': 'b'")).is_err());
    }

    #[test]
    fn tree_moves_reads_a_tree_copy() {
        let root = tempfile::tempdir().unwrap();
        let moves_dir = root.path().join("hermes_agent").join("compat");
        std::fs::create_dir_all(&moves_dir).unwrap();
        std::fs::write(
            moves_dir.join("moves.py"),
            "MOVES = {'tools.approval': 'approval.gate'}\n",
        )
        .unwrap();
        let moves = tree_moves(root.path()).unwrap();
        assert_eq!(moves.current("tools/approval.py"), "approval/gate.py");
    }

    #[test]
    fn tree_moves_reads_a_bom_copy() {
        let root = tempfile::tempdir().unwrap();
        let moves_dir = root.path().join("hermes_agent").join("compat");
        std::fs::create_dir_all(&moves_dir).unwrap();
        std::fs::write(
            moves_dir.join("moves.py"),
            "\u{feff}MOVES = {'tools.approval': 'approval.gate'}\n",
        )
        .unwrap();
        let moves = tree_moves(root.path()).unwrap();
        assert_eq!(moves.current("tools/approval.py"), "approval/gate.py");
    }

    #[test]
    fn tree_moves_without_a_moves_file_is_the_identity() {
        let root = tempfile::tempdir().unwrap();
        let moves = tree_moves(root.path()).unwrap();
        assert_eq!(moves.current("tools/approval.py"), "tools/approval.py");
    }

    #[test]
    fn tree_moves_propagates_a_non_literal_table() {
        let root = tempfile::tempdir().unwrap();
        let moves_dir = root.path().join("hermes_agent").join("compat");
        std::fs::create_dir_all(&moves_dir).unwrap();
        std::fs::write(moves_dir.join("moves.py"), "MOVES = dict()\n").unwrap();
        assert!(tree_moves(root.path()).is_err());
    }

    #[test]
    fn tree_moves_caches_per_root() {
        let first = tempfile::tempdir().unwrap();
        let second = tempfile::tempdir().unwrap();
        let cached = tree_moves(first.path()).unwrap();
        assert!(Arc::ptr_eq(&cached, &tree_moves(first.path()).unwrap()));
        assert!(!Arc::ptr_eq(&cached, &tree_moves(second.path()).unwrap()));
    }
}
