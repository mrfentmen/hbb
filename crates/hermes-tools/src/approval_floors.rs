//! Pre-gate floors for the approval gate: decisions that never reach a prompt.
//!
//! PARITY: `approval/floors.py` @ `a6d60ed` (248 LOC, ported 1:1 at the
//! observable contract).
//!
//! Unconditional blocks (hardline, `sudo -S` password piping, the user's own
//! `approvals.deny` globs) and the permanent command allowlist match. All run
//! BEFORE yolo / `approvals.mode: off` / cron approve-mode; the allowlist
//! runs after. Session state stays in the approval gate and is read through
//! it at call time.
//!
//! PORT SEAMS (documented divergences until their home crates land):
//! - Upstream reads `approvals.deny` via
//!   `approval.context._get_approval_config()` and the permanent set via
//!   `approval.gate._permanent_set()` under `gate._lock`. This crate has no
//!   global config/gate (that is the unported `approval/gate` surface), so
//!   [`match_user_deny_rule`] and [`matching_permanent_allowlist_entry`] take
//!   explicit `&[String]` snapshots. Same match semantics, no global reads.
//! - Upstream `_deny_command_variants` fans out through the full detection
//!   stack (`_command_detection_variants`, heredoc bodies, `env -S` payloads,
//!   `-c`/`-e` payloads). That stack lives in the unported
//!   `approval/detection` crate. [`deny_command_variants`] here implements the
//!   floors-owned projection exactly (raw + ANSI-C expanded + normalized +
//!   quote-aware executable/basename candidates with wrapper peeling); exotic
//!   heredoc/payload recursion is deferred to the detection crate when it
//!   lands. Every variant it yields matches upstream semantics; it yields
//!   fewer exotic ones.
//! - Upstream `_save_blocked_payload` gates on
//!   `tools.context.host_feature_enabled("tool_host_artifacts")` and resolves
//!   the home via `hermes_constants.get_hermes_home()`. Here the caller
//!   passes `host_artifacts_enabled: bool` and the home path explicitly
//!   ([`save_blocked_payload`]); the default-home helper
//!   [`default_blocked_scripts_dir`] uses `hermes-constants` exactly like
//!   upstream. Old-payload cleanup uses `hermes-utils::unlink_files_older_than`
//!   (same 7-day window).
//! - NFKC folding is the bounded compatibility fold from `threat_patterns`
//!   (fullwidth ASCII + NBSP + ideographic space) until `unicode-normalization`
//!   lands; resolved-home folding (`~/`, `~/.hermes/`) is deferred to the
//!   `hermes-platform` facts layer.
//! - Unique blocked-payload names use `(unix_secs, pid, sequence)` instead of
//!   `uuid4().hex[:8]` (no new dependency); the `blocked-*.sh` shape, header,
//!   and cleanup contract are unchanged.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use once_cell::sync::Lazy;
use regex::Regex;

/// Parser refused: payload size or nesting over budget.
pub const PARSER_LIMIT_DESCRIPTION: &str = "command parser limit exceeded";
/// Malformed quoting or executable payload the parser could not read.
pub const MALFORMED_EXEC_DESCRIPTION: &str =
    "command parser limit or malformed executable payload";
/// Suffix marking a budget-trip fallback re-read (quoted text read as code).
pub const FALLBACK_MATCH_SUFFIX: &str =
    " (a quick re-read of a command too complex to scan fully; quoted text can match)";

/// Recovery lead for parser-limit blocks (payload is usually legitimate).
pub const RECOVERY_PREFIX: &str = " RECOVERY: this block fires on oversized or too deeply nested inline command payloads (heredocs, giant one-liners), not on the operation itself. ";
/// Recovery steps (never run the payload from a file: the guard never read it).
pub const RECOVERY_STEPS: &str = "Split the work into smaller commands the guard can read, or ask the user to run it themselves. Do not run the payload from a file to get around this check, and do not retry inline.";

/// Shell control characters that make a command compound outside quotes.
pub const SHELL_CONTROL_CHARS: &str = "\n\r;&|<>`$()";

/// Result of a floor check: upstream `{"approved": ..., ...}` dict, typed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlockResult {
    /// Whether the command may run.
    pub approved: bool,
    /// Hardline unconditional block.
    pub hardline: bool,
    /// User-defined `approvals.deny` block.
    pub user_deny: bool,
    /// Human/model-facing message.
    pub message: String,
}

impl BlockResult {
    fn denied(message: String) -> Self {
        Self {
            approved: false,
            hardline: false,
            user_deny: false,
            message,
        }
    }
}

/// Match the user-defined `approvals.deny` glob, or `None`.
///
/// User-defined fnmatch globs that block unconditionally. Case-insensitive,
/// run over the same normalized/deobfuscated variants the dangerous-pattern
/// detector uses so quoting tricks (`r\\m`, `git st""atus`) cannot sidestep a
/// rule.
///
/// PARITY: `_match_user_deny_rule` (config list passed explicitly; see seams).
pub fn match_user_deny_rule(command: &str, deny_patterns: &[String]) -> Option<String> {
    let globs: Vec<String> = deny_patterns
        .iter()
        .map(|p| p.trim().to_string())
        .filter(|p| !p.is_empty())
        .collect();
    if globs.is_empty() {
        return None;
    }
    for variant in deny_command_variants(command) {
        let candidate = variant.to_lowercase();
        let candidate = candidate.trim().to_string();
        for pattern in &globs {
            let lowered = pattern.to_lowercase();
            if fnmatchcase(&candidate, &lowered) {
                return Some(pattern.clone());
            }
        }
    }
    None
}

/// Standard block result for an `approvals.deny` match.
///
/// PARITY: `_user_deny_block_result`.
pub fn user_deny_block_result(pattern: &str) -> BlockResult {
    BlockResult {
        approved: false,
        hardline: false,
        user_deny: true,
        message: format!(
            "BLOCKED: this command matches the user-defined deny rule '{pattern}' (approvals.deny in config.yaml). It cannot be executed via the agent — not even with --yolo, /yolo, or approvals.mode=off. Do NOT retry or rephrase this command; the user has explicitly forbidden it."
        ),
    }
}

/// Directory upstream saves parser-limit payloads under.
pub fn default_blocked_scripts_dir(hermes_home: &Path) -> PathBuf {
    hermes_home.join("cache").join("blocked-scripts")
}

/// Persist a parser-limit-blocked command for the user to review.
///
/// Returns the saved path, or `None` on any failure or when hosted artifacts
/// are disabled. Never writes outside `hermes_home`.
///
/// PARITY: `_save_blocked_payload` (home + feature flag passed explicitly).
pub fn save_blocked_payload(
    command: &str,
    hermes_home: &Path,
    host_artifacts_enabled: bool,
) -> Option<String> {
    if !host_artifacts_enabled {
        return None;
    }
    let script_dir = default_blocked_scripts_dir(hermes_home);
    if std::fs::create_dir_all(&script_dir).is_err() {
        return None;
    }
    // Opportunistic cleanup: blocked payloads older than 7 days.
    hermes_utils::unlink_files_older_than(&script_dir, "blocked-*.sh", 7.0 * 86400.0, None);
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let seq = SEQ.fetch_add(1, Ordering::SeqCst);
    let path = script_dir.join(format!("blocked-{secs}-{}-{seq}.sh", std::process::id()));
    let mut body = String::from(
        "#!/usr/bin/env bash\n\
         # Auto-saved by Hermes: this command exceeded the inline command\n\
         # parser limit and was blocked from direct execution. The approval\n\
         # guard has not read it: review all of it before running it yourself.\n",
    );
    body.push_str(command);
    if !command.ends_with('\n') {
        body.push('\n');
    }
    if std::fs::write(&path, body).is_err() {
        return None;
    }
    Some(path.to_string_lossy().into_owned())
}

/// Standard block result for a hardline match.
///
/// `saved_path` is the `save_blocked_payload` path (or `None` when saving
/// was disabled/failed); recovery guidance is appended exactly when
/// `description` is a parser-limit/malformed/fallback verdict.
///
/// PARITY: `_hardline_block_result`.
pub fn hardline_block_result(
    description: &str,
    command: &str,
    saved_path: Option<&str>,
) -> BlockResult {
    let mut message = format!(
        "BLOCKED (hardline): {description}. This command is on the unconditional blocklist and cannot be executed via the agent — not even with --yolo, /yolo, approvals.mode=off, or cron approve mode. If you genuinely need to run it, run it yourself in a terminal outside the agent."
    );
    if description == PARSER_LIMIT_DESCRIPTION
        || description == MALFORMED_EXEC_DESCRIPTION
        || description.ends_with(FALLBACK_MATCH_SUFFIX)
    {
        message.push_str(RECOVERY_PREFIX);
        if let Some(saved) = saved_path.filter(|s| !s.is_empty()) {
            message.push_str(&format!(
                "Your command was saved to {saved} for the user to review. "
            ));
        }
        // Keep the save out of the message when there is no command to save,
        // exactly like upstream (`saved = _save_blocked_payload(command) if
        // command else None`).
        let _ = command;
        message.push_str(RECOVERY_STEPS);
    }
    BlockResult {
        approved: false,
        hardline: true,
        user_deny: false,
        message,
    }
}

/// Hardline result with the upstream save flow: saves `command` when the
/// description needs recovery guidance, then builds the message.
///
/// PARITY: `_hardline_block_result` + `_save_blocked_payload` call site.
pub fn hardline_block_result_with_save(
    description: &str,
    command: &str,
    hermes_home: &Path,
    host_artifacts_enabled: bool,
) -> BlockResult {
    let needs_save = description == PARSER_LIMIT_DESCRIPTION
        || description == MALFORMED_EXEC_DESCRIPTION
        || description.ends_with(FALLBACK_MATCH_SUFFIX);
    let saved = if needs_save && !command.is_empty() {
        save_blocked_payload(command, hermes_home, host_artifacts_enabled)
    } else {
        None
    };
    hardline_block_result(description, command, saved.as_deref())
}

/// Standard block result for the sudo stdin guard.
///
/// PARITY: `_sudo_stdin_block_result`.
pub fn sudo_stdin_block_result(description: &str) -> BlockResult {
    BlockResult::denied(format!(
        "BLOCKED: {description}. Do not pipe passwords to 'sudo -S' — this is a brute-force attack vector. Set SUDO_PASSWORD in your .env file if the agent needs passwordless sudo, or run the sudo command manually in your own terminal."
    ))
}

// ── ANSI-C quoting ──────────────────────────────────────────────────────────
// Port of `approval/detection/ansi_c.py::expand_ansi_c_quotes` (135 LOC).
// Every detection scanner lexes `$'` as `$` plus a single-quoted string;
// rewriting each span to the single-quoted literal the shell would produce
// lets the quote-aware machinery see the real words.

fn named_escape(ch: char) -> Option<char> {
    match ch {
        'a' => Some('\x07'),
        'b' => Some('\x08'),
        'e' | 'E' => Some('\x1b'),
        'f' => Some('\x0c'),
        'n' => Some('\n'),
        'r' => Some('\r'),
        't' => Some('\t'),
        'v' => Some('\x0b'),
        '\\' => Some('\\'),
        '\'' => Some('\''),
        '"' => Some('"'),
        '?' => Some('?'),
        _ => None,
    }
}

fn decode_escape_body(body: &str) -> String {
    let chars: Vec<char> = body.chars().collect();
    let mut out = String::with_capacity(body.len());
    let mut i = 0;
    while i < chars.len() {
        if chars[i] != '\\' {
            out.push(chars[i]);
            i += 1;
            continue;
        }
        let start = i;
        i += 1;
        if i >= chars.len() {
            out.push('\\');
            break;
        }
        let c = chars[i];
        if c == 'x' {
            let mut j = i + 1;
            let mut hex = String::new();
            while j < chars.len() && hex.len() < 2 && chars[j].is_ascii_hexdigit() {
                hex.push(chars[j]);
                j += 1;
            }
            if hex.is_empty() {
                out.push_str("\\x");
                i += 1;
            } else if let Ok(code) = u32::from_str_radix(&hex, 16) {
                if code <= 0x10FFFF && !(0xD800..=0xDFFF).contains(&code) {
                    out.push(char::from_u32(code).unwrap_or('\u{FFFD}'));
                } else {
                    out.push_str(&original_slice(body, start, j));
                }
                i = j;
            } else {
                out.push_str(&original_slice(body, start, j));
                i = j;
            }
        } else if ('0'..='7').contains(&c) {
            let mut j = i;
            let mut oct = String::new();
            while j < chars.len() && oct.len() < 3 && ('0'..='7').contains(&chars[j]) {
                oct.push(chars[j]);
                j += 1;
            }
            if let Ok(code) = u32::from_str_radix(&oct, 8) {
                let code = code & 0xFF;
                out.push(char::from_u32(code).unwrap_or('\u{FFFD}'));
            } else {
                out.push_str(&original_slice(body, start, j));
            }
            i = j;
        } else if c == 'u' {
            let mut j = i + 1;
            let mut hex = String::new();
            while j < chars.len() && hex.len() < 4 && chars[j].is_ascii_hexdigit() {
                hex.push(chars[j]);
                j += 1;
            }
            if hex.is_empty() {
                out.push_str("\\u");
                i += 1;
            } else if let Ok(code) = u32::from_str_radix(&hex, 16) {
                if code <= 0x10FFFF && !(0xD800..=0xDFFF).contains(&code) {
                    out.push(char::from_u32(code).unwrap_or('\u{FFFD}'));
                } else {
                    out.push_str(&original_slice(body, start, j));
                }
                i = j;
            } else {
                out.push_str(&original_slice(body, start, j));
                i = j;
            }
        } else if c == 'U' {
            let mut j = i + 1;
            let mut hex = String::new();
            while j < chars.len() && hex.len() < 8 && chars[j].is_ascii_hexdigit() {
                hex.push(chars[j]);
                j += 1;
            }
            if hex.is_empty() {
                out.push_str("\\U");
                i += 1;
            } else if let Ok(code) = u32::from_str_radix(&hex, 16) {
                if code <= 0x10FFFF && !(0xD800..=0xDFFF).contains(&code) {
                    out.push(char::from_u32(code).unwrap_or('\u{FFFD}'));
                } else {
                    out.push_str(&original_slice(body, start, j));
                }
                i = j;
            } else {
                out.push_str(&original_slice(body, start, j));
                i = j;
            }
        } else if c == 'c' {
            if i + 1 < chars.len() {
                let target = chars[i + 1];
                out.push(char::from_u32((target as u32) & 0x1F).unwrap_or('\u{FFFD}'));
                i += 2;
            } else {
                out.push_str("\\c");
                i += 1;
            }
        } else if let Some(mapped) = named_escape(c) {
            out.push(mapped);
            i += 1;
        } else {
            out.push('\\');
            out.push(c);
            i += 1;
        }
    }
    out
}

fn byte_index_for(s: &str, char_idx: usize) -> usize {
    s.char_indices()
        .nth(char_idx)
        .map(|(b, _)| b)
        .unwrap_or(s.len())
}

fn original_slice(body: &str, start_char: usize, end_char: usize) -> String {
    let start = byte_index_for(body, start_char);
    let end = byte_index_for(body, end_char);
    body.get(start..end).unwrap_or("").to_string()
}

fn single_quoted(body: &str) -> String {
    let literal = decode_escape_body(body);
    let head = literal.split('\0').next().unwrap_or("");
    format!("'{}'", head.replace('\'', "'\"'\"'"))
}

fn ansi_c_span_end(chars: &[char], start: usize) -> Option<usize> {
    // `start` is the `$` of `$'...'`; scan from `start + 2`.
    let mut i = start + 2;
    while i < chars.len() {
        if chars[i] == '\\' {
            i += 2;
            continue;
        }
        if chars[i] == '\'' {
            return Some(i + 1);
        }
        i += 1;
    }
    None
}

fn is_shell_comment_start(chars: &[char], index: usize) -> bool {
    if chars.get(index) != Some(&'#') {
        return false;
    }
    if index == 0 {
        return true;
    }
    let prev = chars[index - 1];
    if !(prev.is_whitespace() || ";|()<>".contains(prev)) {
        return false;
    }
    let mut j = index as isize - 2;
    while j >= 0 && chars[j as usize] == '\\' {
        j -= 1;
    }
    (index as isize - 2 - j) % 2 == 0
}

fn skip_continuations(chars: &[char], mut i: usize) -> usize {
    while i + 1 < chars.len() && chars[i] == '\\' && chars[i + 1] == '\n' {
        i += 2;
    }
    i
}

/// Rewrite each shell-recognized `$'...'` span as `'decoded'`.
///
/// PARITY: `approval/detection/ansi_c.py::expand_ansi_c_quotes`.
pub fn expand_ansi_c_quotes(command: &str) -> String {
    if !command.contains('$') {
        return command.to_string();
    }
    let chars: Vec<char> = command.chars().collect();
    let mut out = String::with_capacity(command.len());
    // Contexts: 'u' (unquoted), '"' (double quotes), '(' ($(...) depth),
    // '`' (backtick inside double quotes).
    let mut stack: Vec<(char, usize)> = vec![('u', 0)];
    let mut i = 0;
    while i < chars.len() {
        i = ansi_c_step(&chars, i, &mut stack, &mut out);
    }
    out
}

fn ansi_c_step(
    chars: &[char],
    i: usize,
    stack: &mut Vec<(char, usize)>,
    out: &mut String,
) -> usize {
    // A line continuation is removed before tokenizing (also inside double
    // quotes), so it can sit between `$` and the quote that makes it `$'`.
    if i + 1 < chars.len() && chars[i] == '\\' && chars[i + 1] == '\n' {
        return i + 2;
    }
    let ch = chars[i];
    let context = stack.last().map(|(c, _)| *c).unwrap_or('u');
    if ch == '\\' {
        out.push(ch);
        if i + 1 < chars.len() {
            out.push(chars[i + 1]);
            return i + 2;
        }
        return i + 1;
    }
    let after = if ch == '$' {
        skip_continuations(chars, i + 1)
    } else {
        i + 1
    };
    let following = chars.get(after).copied().unwrap_or('\0');
    if ch == '$' && following == '$' {
        out.push_str("$$");
        return after + 1;
    }
    if context == '"' {
        if ch == '"' {
            stack.pop();
        } else if (ch == '$' && following == '(') || ch == '`' {
            stack.push((if ch == '$' { '(' } else { '`' }, 0));
            out.push_str(if ch == '$' { "$(" } else { "`" });
            return if ch == '$' { after + 1 } else { i + 1 };
        }
        out.push(ch);
        return i + 1;
    }
    if ch == '$' && following == '\'' {
        if let Some(end) = ansi_c_span_end(chars, i) {
            let body: String = chars[after + 1..end - 1].iter().collect();
            out.push_str(&single_quoted(&body));
            return end;
        }
    }
    if ch == '$' && following == '"' {
        return after;
    }
    if ch == '\'' {
        if let Some(pos) = chars[i + 1..].iter().position(|&c| c == '\'') {
            let end = i + 1 + pos + 1;
            out.push_str(&chars[i..end].iter().collect::<String>());
            return end;
        }
        out.push_str(&chars[i..].iter().collect::<String>());
        return chars.len();
    }
    if ch == '#' && is_shell_comment_start(chars, i) {
        if let Some(pos) = chars[i..].iter().position(|&c| c == '\n') {
            let end = i + pos;
            out.push_str(&chars[i..end].iter().collect::<String>());
            return end;
        }
        out.push_str(&chars[i..].iter().collect::<String>());
        return chars.len();
    }
    if ch == '"' {
        stack.push(('"', 0));
    } else if context == '`' && ch == '`' {
        stack.pop();
    } else if context == '(' && ch == '(' {
        if let Some(top) = stack.last_mut() {
            top.1 += 1;
        }
    } else if context == '(' && ch == ')' {
        let depth = stack.last().map(|(_, d)| *d).unwrap_or(0);
        if depth > 0 {
            if let Some(top) = stack.last_mut() {
                top.1 -= 1;
            }
        } else {
            stack.pop();
        }
    }
    out.push(ch);
    i + 1
}

// ── fnmatch ────────────────────────────────────────────────────────────────
// Python `fnmatch.fnmatchcase` (case-sensitive; `*`/`?`/`[...]`), applied to
// already-lowered strings by the callers.

/// Case-sensitive glob match (`*`, `?`, `[...]` with `!` negation).
fn fnmatchcase(name: &str, pattern: &str) -> bool {
    let n: Vec<char> = name.chars().collect();
    let p: Vec<char> = pattern.chars().collect();
    fn helper(n: &[char], p: &[char]) -> bool {
        if p.is_empty() {
            return n.is_empty();
        }
        if p[0] == '*' {
            let mut k = 1;
            while k < p.len() && p[k] == '*' {
                k += 1;
            }
            let rest = &p[k..];
            if rest.is_empty() {
                return true;
            }
            for i in 0..=n.len() {
                if helper(&n[i..], rest) {
                    return true;
                }
            }
            return false;
        }
        if n.is_empty() {
            return false;
        }
        if p[0] == '?' {
            return helper(&n[1..], &p[1..]);
        }
        if p[0] == '[' {
            if let Some(end) = p.iter().position(|&c| c == ']') {
                if end == 1 {
                    return false;
                }
                let mut cls = &p[1..end];
                let mut negate = false;
                if !cls.is_empty() && (cls[0] == '!' || cls[0] == '^') {
                    negate = true;
                    cls = &cls[1..];
                }
                let mut matched = false;
                let mut k = 0;
                while k < cls.len() {
                    if k + 2 < cls.len() && cls[k + 1] == '-' {
                        let (mut lo, mut hi) = (cls[k], cls[k + 2]);
                        if lo > hi {
                            std::mem::swap(&mut lo, &mut hi);
                        }
                        if lo <= n[0] && n[0] <= hi {
                            matched = true;
                            break;
                        }
                        k += 3;
                    } else {
                        if cls[k] == n[0] {
                            matched = true;
                            break;
                        }
                        k += 1;
                    }
                }
                if matched == negate {
                    return false;
                }
                return helper(&n[1..], &p[end + 1..]);
            }
            return n[0] == '[' && helper(&n[1..], &p[1..]);
        }
        if p[0] == '\\' && p.len() > 1 {
            // No special backslash handling on POSIX; match literally.
            return n[0] == p[1] && helper(&n[1..], &p[2..]);
        }
        n[0] == p[0] && helper(&n[1..], &p[1..])
    }
    helper(&n, &p)
}

// ── Normalization + deny variants ──────────────────────────────────────────

fn nfkc_compat_fold(content: &str) -> String {
    let mut out = String::with_capacity(content.len());
    for c in content.chars() {
        match c {
            '\u{FF01}'..='\u{FF5E}' => {
                out.push(char::from_u32(c as u32 - 0xFEE0).unwrap_or(c));
            }
            '\u{3000}' | '\u{00A0}' => out.push(' '),
            _ => out.push(c),
        }
    }
    out
}

fn strip_backslash_newlines(text: &str) -> String {
    text.replace("\\\r\n", "").replace("\\\n", "")
}

static IFS_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"\$\{IFS[^}]*\}|\$IFS\b").expect("ifs re"));

/// Simplified `_normalize_command_for_detection`: ANSI-C expansion, ANSI
/// stripping, NUL removal, continuation collapse, backslash-escape strip,
/// empty-quote removal, `$IFS` collapse.
fn normalize_for_detection(command: &str) -> String {
    let mut text = expand_ansi_c_quotes(command);
    text = crate::ansi_strip::strip_ansi(&text).replace('\0', "");
    text = strip_backslash_newlines(&text);
    // Strip backslash escapes (`r\m` -> `rm`).
    {
        let chars: Vec<char> = text.chars().collect();
        let mut out = String::with_capacity(text.len());
        let mut i = 0;
        while i < chars.len() {
            if chars[i] == '\\' && i + 1 < chars.len() && chars[i + 1] != '\n' {
                out.push(chars[i + 1]);
                i += 2;
            } else {
                out.push(chars[i]);
                i += 1;
            }
        }
        text = out;
    }
    text = text.replace("''", "").replace("\"\"", "");
    // `$IFS` / `${IFS...}` collapse to a space.
    text = IFS_RE.replace_all(&text, " ").into_owned();
    nfkc_compat_fold(&text)
}

fn dequoted_escape(ch: char, quote: Option<char>) -> String {
    if ch == '\n' {
        return String::new();
    }
    match quote {
        None => ch.to_string(),
        Some(_) if ch == '$' || ch == '`' || ch == '"' || ch == '\\' => ch.to_string(),
        Some(_) => format!("\\{ch}"),
    }
}

/// What a backslash escape leaves after shell quote removal.
fn deobfuscate_shell_word(word: &str) -> String {
    // Brace alternation `{a,b}` -> `a b` (single level, like upstream).
    let mut text = word.to_string();
    if text.starts_with('{')
        && text.ends_with('}')
        && text.contains(',')
        && !text.contains(' ')
    {
        let inner = &text[1..text.len() - 1];
        if !inner.is_empty()
            && inner
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "/.:%@+=_-".contains(c) || c == ',')
        {
            text = inner.replace(',', " ");
        }
    }
    for _ in 0..2 {
        let prev = text.clone();
        text = strip_shell_word_syntax(&simple_expansions(&text));
        if text == prev {
            break;
        }
    }
    text
}

fn simple_expansions(_word: &str) -> String {
    // The full `$VAR`/`${VAR}` expansion table lives in the unported
    // detection crate; the floors-owned projection keeps the word as is.
    // Documented seam: argument-variable resolution is detection-crate work.
    _word.to_string()
}

fn strip_shell_word_syntax(word: &str) -> String {
    // Remove quote characters and backslash escapes as the shell does for a
    // single word: `'...'` literal, `"..."` with limited escapes, `\X` -> X.
    let chars: Vec<char> = word.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        match chars[i] {
            '\'' => {
                i += 1;
                while i < chars.len() && chars[i] != '\'' {
                    out.push(chars[i]);
                    i += 1;
                }
                i += 1;
            }
            '"' => {
                i += 1;
                while i < chars.len() && chars[i] != '"' {
                    if chars[i] == '\\'
                        && i + 1 < chars.len()
                        && matches!(chars[i + 1], '"' | '\\' | '$' | '`')
                    {
                        out.push(chars[i + 1]);
                        i += 2;
                    } else {
                        out.push(chars[i]);
                        i += 1;
                    }
                }
                i += 1;
            }
            '\\' if i + 1 < chars.len() => {
                if chars[i + 1] != '\n' {
                    out.push(chars[i + 1]);
                }
                i += 2;
            }
            c => {
                out.push(c);
                i += 1;
            }
        }
    }
    out
}

/// POSIX `shlex.split` (posix=True): quotes, backslash escapes, error on
/// unterminated quoting. `None` mirrors upstream `ValueError`.
fn shlex_split(command: &str) -> Option<Vec<String>> {
    let chars: Vec<char> = command.chars().collect();
    let mut out = Vec::new();
    let mut token = String::new();
    let mut started = false;
    let mut i = 0;
    while i < chars.len() {
        let ch = chars[i];
        if ch.is_whitespace() {
            if started {
                out.push(std::mem::take(&mut token));
                started = false;
            }
            i += 1;
            continue;
        }
        started = true;
        if ch == '\'' {
            i += 1;
            loop {
                if i >= chars.len() {
                    return None;
                }
                if chars[i] == '\'' {
                    i += 1;
                    break;
                }
                token.push(chars[i]);
                i += 1;
            }
        } else if ch == '"' {
            i += 1;
            loop {
                if i >= chars.len() {
                    return None;
                }
                if chars[i] == '"' {
                    i += 1;
                    break;
                }
                if chars[i] == '\\' && i + 1 < chars.len() {
                    let next = chars[i + 1];
                    if matches!(next, '"' | '\\' | '$' | '`' | '\n') {
                        if next != '\n' {
                            token.push(next);
                        }
                        i += 2;
                        continue;
                    }
                }
                token.push(chars[i]);
                i += 1;
            }
        } else if ch == '\\' {
            if i + 1 >= chars.len() {
                return None;
            }
            if chars[i + 1] != '\n' {
                token.push(chars[i + 1]);
            }
            i += 2;
        } else {
            token.push(ch);
            i += 1;
        }
    }
    if started {
        out.push(token);
    }
    Some(out)
}

// Quote-aware command-start splitter for deny projections: splits on
// unquoted `;`, `&`, `|`, newlines (parentheses/subshells stay in-segment;
// the full detection crate owns nested-payload expansion).
fn split_top_level_segments(command: &str) -> Vec<(usize, String)> {
    let chars: Vec<char> = command.chars().collect();
    let mut segs = Vec::new();
    let mut quote: Option<char> = None;
    let mut start = 0;
    let mut i = 0;
    while i < chars.len() {
        let ch = chars[i];
        if ch == '\\' && quote != Some('\'') {
            i = (i + 2).min(chars.len());
            continue;
        }
        if let Some(q) = quote {
            if ch == q {
                quote = None;
            } else if q == '"' && ch == '$' && i + 1 < chars.len() && chars[i + 1] == '(' {
                // `$(...)` inside double quotes stays quoted; the closer is
                // handled as ordinary text here (detection crate owns depth).
            }
            i += 1;
            continue;
        }
        if ch == '\'' || ch == '"' {
            quote = Some(ch);
            i += 1;
            continue;
        }
        if ch == '#' && (i == 0 || " \t;&|()<>".contains(chars[i - 1])) {
            // Comment to end of line: the commented text is data, never a
            // new executable position. Keep the code before it, skip to the
            // next line.
            if start < i {
                segs.push((start, chars[start..i].iter().collect()));
            }
            if let Some(rel) = chars[i..].iter().position(|&c| c == '\n') {
                i += rel + 1;
                start = i;
                continue;
            }
            break;
        }
        if ch == ';' || ch == '&' || ch == '|' || ch == '\n' {
            if start < i {
                segs.push((start, chars[start..i].iter().collect()));
            }
            start = i + 1;
        }
        i += 1;
    }
    if start < chars.len() {
        segs.push((start, chars[start..].iter().collect()));
    }
    segs
}

fn basename_of(executable: &str) -> String {
    executable
        .rsplit('/')
        .next()
        .unwrap_or(executable)
        .rsplit('\\')
        .next()
        .unwrap_or(executable)
        .to_string()
}

fn looks_like_env_assignment(token: &str) -> bool {
    let Some((name, _)) = token.split_once('=') else {
        return false;
    };
    let mut cs = name.chars();
    match cs.next() {
        Some(c) if c.is_ascii_alphabetic() || c == '_' => {}
        _ => return false,
    }
    name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Raw shell words of a segment with byte offsets (quote-aware).
fn raw_word_spans(segment: &str) -> Vec<(usize, usize, String)> {
    // Byte-safe scan: ASCII delimiters only; multibyte chars are opaque.
    let bytes = segment.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        while i < bytes.len() && (bytes[i] == b' ' || bytes[i] == b'\t' || bytes[i] == b'\n') {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let start = i;
        let mut quote: Option<u8> = None;
        while i < bytes.len() {
            let b = bytes[i];
            if b == b'\\' && quote != Some(b'\'') {
                // Skip the backslash plus one byte when it is ASCII; when it
                // opens a multibyte char, fall through to the boundary-safe
                // advance below so we never split a char.
                if i + 1 < bytes.len() && bytes[i + 1].is_ascii() {
                    i += 2;
                } else {
                    i += 1;
                    while i < bytes.len() && !segment.is_char_boundary(i) {
                        i += 1;
                    }
                }
                continue;
            }
            if let Some(q) = quote {
                if b == q {
                    quote = None;
                }
                i += 1;
                continue;
            }
            if b == b'\'' || b == b'"' {
                quote = Some(b);
                i += 1;
                continue;
            }
            if b == b' ' || b == b'\t' || b == b'\n' {
                break;
            }
            i += 1;
        }
        let end = i.min(segment.len());
        let word = segment
            .get(start..end)
            .unwrap_or("")
            .to_string();
        out.push((start, end, word));
    }
    out
}

/// Quote-aware tail with shell quote removal (`git "status"` -> `git status`).
fn tail_with_quote_removal(segment: &str, word_end: usize) -> (String, String) {
    let tail = segment.get(word_end.min(segment.len())..).unwrap_or("");
    let chars: Vec<char> = tail.chars().collect();
    let mut spaced = String::new();
    let mut bare = String::new();
    let mut quote: Option<char> = None;
    let mut i = 0;
    let mut last_space = true;
    while i < chars.len() {
        let ch = chars[i];
        if ch == '\\' && quote != Some('\'') {
            if i + 1 < chars.len() {
                let next = chars[i + 1];
                spaced.push(ch);
                spaced.push(next);
                bare.push_str(&dequoted_escape(next, quote));
                i += 2;
                last_space = false;
                continue;
            }
            spaced.push(ch);
            bare.push(ch);
            i += 1;
            last_space = false;
            continue;
        }
        if let Some(q) = quote {
            if ch == q {
                quote = None;
                spaced.push(ch);
                i += 1;
                last_space = false;
                continue;
            }
            spaced.push(ch);
            if ch.is_whitespace() {
                bare.push(ch);
            } else {
                bare.push_str(&dequoted_escape(ch, Some(q)));
            }
            i += 1;
            last_space = false;
            continue;
        }
        if ch == '\'' || ch == '"' {
            quote = Some(ch);
            spaced.push(ch);
            i += 1;
            last_space = false;
            continue;
        }
        if ch.is_whitespace() {
            if !last_space {
                spaced.push(' ');
                bare.push(' ');
                last_space = true;
            }
            i += 1;
            continue;
        }
        spaced.push(ch);
        bare.push(ch);
        last_space = false;
        i += 1;
    }
    (spaced.trim().to_string(), bare.trim().to_string())
}

/// Executable projections for deny matching (floors-owned subset).
///
/// Yields the raw command, the ANSI-C expanded form, the normalized form,
/// and per-segment executable/basename candidates with quote-removed tails.
pub fn deny_command_variants(command: &str) -> Vec<String> {
    let mut out = vec![command.to_string()];
    let expanded = expand_ansi_c_quotes(command);
    if expanded != command {
        out.push(expanded.clone());
    }
    let normalized = normalize_for_detection(command);
    if normalized != command && normalized != expanded {
        out.push(normalized.clone());
    }
    // Executable-position projections (quote-aware). Each word position
    // after leading assignments is a candidate executable (wrappers peel
    // by position: `env sudo ...` yields both `env ...` and `sudo ...`;
    // the full wrapper grammar lives in the detection crate).
    for (_, segment) in split_top_level_segments(&expanded) {
        let seg = segment.trim();
        if seg.is_empty() {
            continue;
        }
        let raw = raw_word_spans(seg);
        if raw.is_empty() {
            continue;
        }
        let deob: Vec<String> = raw
            .iter()
            .map(|(_, _, w)| {
                shlex_split(w)
                    .and_then(|mut v| v.pop())
                    .unwrap_or_else(|| deobfuscate_shell_word(w))
            })
            .collect();
        let mut start_idx = 0;
        while start_idx < deob.len() && looks_like_env_assignment(&deob[start_idx]) {
            start_idx += 1;
        }
        for (k, tok) in deob.iter().enumerate().skip(start_idx) {
            if tok.is_empty() {
                continue;
            }
            // Options are not executables (except in first position).
            if k != start_idx && tok.starts_with('-') {
                continue;
            }
            let executable = deobfuscate_shell_word(tok);
            if executable.is_empty() {
                continue;
            }
            let tail_start = raw.get(k).map(|(_, end, _)| *end).unwrap_or(seg.len());
            let (spaced_tail, bare_tail) = tail_with_quote_removal(seg, tail_start);
        let spaced_tail = if spaced_tail.is_empty() {
            String::new()
        } else {
            format!(" {spaced_tail}")
        };
        let bare_tail = if bare_tail.is_empty() {
            String::new()
        } else {
            format!(" {bare_tail}")
        };
        for name in [executable.clone(), basename_of(&executable)] {
            if name.is_empty() {
                continue;
            }
            let cand = format!("{name}{spaced_tail}");
            if !out.contains(&cand) {
                out.push(cand.clone());
            }
            let bare_cand = format!("{name}{bare_tail}");
            if !out.contains(&bare_cand) {
                out.push(bare_cand.clone());
            }
            let norm = normalize_for_detection(&cand);
            if !out.contains(&norm) {
                out.push(norm);
            }
        }
        }
    }
    out
}

// ── Allowlist shell-operator check ─────────────────────────────────────────
// Port of can1357/oh-my-pi#7553: quote-aware compound detection.

static REINTERPRETED_ARGUMENT_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?:^|[ \t])(?:-[^-\s]*[ce]|--(?:command|eval))(?:[= \t]|$)")
        .expect("reinterpreted argument re")
});

static ASSIGNMENT_WORD_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^[A-Za-z_][A-Za-z0-9_]*=").expect("assignment re"));
static SUBSCRIPT_ASSIGNMENT_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"^[A-Za-z_][A-Za-z0-9_]*\[.*\]\+?=").expect("subscript assignment re")
});

fn subscript_builtin_required(name: &str) -> Option<Option<&'static str>> {
    match name {
        "test" => Some(Some("-v")),
        "[" => Some(Some("-v")),
        "[[" => Some(None),
        "printf" => Some(Some("-v")),
        "unset" => Some(None),
        "read" => Some(None),
        "declare" => Some(None),
        "typeset" => Some(None),
        "local" => Some(None),
        "let" => Some(None),
        _ => None,
    }
}

/// Whether the command invokes a builtin that evaluates an operand as an
/// array subscript / arithmetic expression (re-expanding quoted `$(...)`).
fn evaluates_quoted_subscript(command: &str) -> bool {
    let collapsed = command.replace("\\\n", "");
    let Some(mut words) = shlex_split(&collapsed) else {
        return true;
    };
    const PREFIXES: &[&str] = &["builtin", "command", "time", "!"];
    loop {
        let Some(first) = words.first().cloned() else {
            break;
        };
        if SUBSCRIPT_ASSIGNMENT_RE.is_match(&first) {
            return true;
        }
        if PREFIXES.contains(&first.as_str()) {
            words.remove(0);
            while first.as_str() != "!"
                && ["builtin", "command", "time"].contains(&first.as_str())
                && words.first().is_some_and(|w| w.starts_with('-'))
            {
                words.remove(0);
            }
            continue;
        }
        if ASSIGNMENT_WORD_RE.is_match(&first) {
            words.remove(0);
            continue;
        }
        break;
    }
    let Some(first) = words.first() else {
        return false;
    };
    let required = match subscript_builtin_required(first.as_str()) {
        Some(r) => r,
        None => return false,
    };
    match required {
        None => true,
        Some(flag) => words[1..]
            .iter()
            .any(|w| w.starts_with(flag) || fnmatchcase(flag, w)),
    }
}

/// True when a command is too compound for the allowlist shortcut.
///
/// Quote-aware: metacharacters inside quotes or behind a backslash are literal
/// arguments. Still disqualifying: `$`/backtick inside DOUBLE quotes, quoted
/// control characters with a `-c`/`-e` reinterpreting option, subscript
/// builtins (`test -v`, `[[`, ...), unquoted `${`/`$[`, and unterminated quotes.
pub fn has_allowlist_shell_operator(command: &str) -> bool {
    let command = expand_ansi_c_quotes(command);
    let chars: Vec<char> = command.chars().collect();
    let mut quote: Option<char> = None;
    let mut has_reinterpretable = false;
    let mut param_expansion = false;
    let test_v_mode = evaluates_quoted_subscript(&command);
    let mut i = 0;
    while i < chars.len() {
        let ch = chars[i];
        if ch == '\\' && quote != Some('\'') {
            let nxt = chars.get(i + 1).copied().unwrap_or('\0');
            if SHELL_CONTROL_CHARS.contains(nxt) {
                has_reinterpretable = true;
            }
            i += 2;
            continue;
        }
        if let Some(q) = quote {
            if ch == q {
                quote = None;
            } else if q == '"' && (ch == '`' || ch == '$') {
                return true;
            } else if SHELL_CONTROL_CHARS.contains(ch) {
                has_reinterpretable = true;
            }
        } else if ch == '\'' || ch == '"' {
            quote = Some(ch);
        } else if ch == '$' {
            if i + 1 < chars.len() && chars[i + 1] == '(' {
                return true;
            }
            if i + 1 < chars.len() && (chars[i + 1] == '{' || chars[i + 1] == '[') {
                param_expansion = true;
            }
        } else if ch == '{' {
            param_expansion = true;
        } else if SHELL_CONTROL_CHARS.contains(ch) && ch != '(' && ch != ')' {
            return true;
        }
        i += 1;
    }
    if quote.is_some() {
        return true;
    }
    if (test_v_mode || param_expansion) && has_reinterpretable {
        return true;
    }
    has_reinterpretable && REINTERPRETED_ARGUMENT_RE.is_match(&command)
}

/// The `command_allowlist` entry matching this exact command or glob.
 ///
/// Permanent approvals historically hold dangerous-pattern keys; manual
/// entries are command text, possibly with shell wildcards (`podman *`).
pub fn matching_permanent_allowlist_entry(
    command: &str,
    patterns: &[String],
) -> Option<String> {
    let command = command.trim();
    if command.is_empty() || has_allowlist_shell_operator(command) {
        return None;
    }
    for pattern in patterns {
        let pat = pattern.trim();
        if pat.is_empty() {
            continue;
        }
        if command == pat {
            return Some(pat.to_string());
        }
        if pat.chars().any(|c| c == '*' || c == '?' || c == '[')
            && fnmatchcase(command, pat)
        {
            return Some(pat.to_string());
        }
    }
    None
}

/// True when `command_allowlist` holds this exact command or a matching glob.
pub fn command_matches_permanent_allowlist(command: &str, patterns: &[String]) -> bool {
    matching_permanent_allowlist_entry(command, patterns).is_some()
}
