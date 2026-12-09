//! Gateway lifecycle guard for cron jobs — port of `cron/lifecycle_guard.py`
//! (pinned upstream `a6d60ed`, 1,651 LOC) and its shell-heredoc dependency
//! `approval/detection/shell_heredoc.py`.
//!
//! A cron job that restarts/stops the gateway from inside the gateway kills
//! the process, the supervisor revives it, and auto-resume re-runs the turn:
//! a SIGTERM-respawn loop. Every creation path must reject command-shaped
//! lifecycle specs. Patterns are anchored on concrete command identifiers so
//! they cannot fire on prose. This is defence in depth, not an approval layer.
//!
//! Divergences (RULES §2), all local to this module:
//! - Upstream detects a *live* SQLite connection through its in-process
//!   registry. Rust has no such registry; a referenced file carrying the
//!   SQLite header is refused as unscannable instead. Static SQLite files are
//!   therefore fail-closed where upstream would read them as text.
//! - Upstream reads the gateway PID from its supervisor registry; here the
//!   caller passes `gateway_pid` only when the command shares its PID namespace.
//! - `~user` expansion needs a passwd database; only `~`/`~/` (HOME) is
//!   expanded. Other `~user` values are treated as unresolvable paths.

use std::collections::HashSet;
use std::fs::{File, OpenOptions};
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::sync::OnceLock;

use thiserror::Error;

/// Per-file cap on a referenced script read (`_MAX_REFERENCED_SCRIPT_BYTES`).
pub const MAX_REFERENCED_SCRIPT_BYTES: usize = 1024 * 1024;
/// Maximum recursion depth of the referenced-script walk.
pub const MAX_REFERENCED_SCRIPT_DEPTH: usize = 8;

/// Rejection text shared by every tool surface that runs the interpreter-kill check.
pub const HOST_INTERPRETER_KILL_REJECTION: &str = "Blocked: this command kills every process whose \
    image/name matches the Python interpreter, which is the process hosting this gateway (and this \
    command). Stop only the process you own instead: process(action=\"kill\", session_id=\"proc_…\") \
    for a background job Hermes started, or kill/taskkill by its explicit PID.";

const GENERIC_BLOCK_MESSAGE: &str = "Blocked: cron job contains a gateway lifecycle command or \
    persistent launchctl submit operation. This is blocked to prevent agent-driven SIGTERM-respawn \
    loops under launchd/systemd supervision (#30719). Run `hermes gateway restart` from a shell \
    outside the running gateway instead.";

const CLOUD_SCRIPT_MESSAGE: &str = "Blocked: the cron script lives on a cloud-synced path \
    (iCloud Drive / ~/Library/CloudStorage). Opening an evicted FileProvider placeholder can hang \
    the guard's preflight scan indefinitely, so it is refused without being read. Move the script \
    to a local, non-cloud path (e.g. ~/.hermes/scripts/) and recreate the job.";

const SCAN_FAILURE_MESSAGE: &str = "Blocked: the lifecycle guard could not scan this cron job or \
    referenced script: {reason}. Nothing in the job is known to contain a gateway lifecycle \
    command, but a script the job executes must be scannable (a regular text file under 1 MiB) \
    before it can run.";

/// Raised when a cron job spec contains a gateway-lifecycle command.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{0}")]
pub struct GatewayLifecycleBlocked(pub String);

/// Callback used by remote backends to read a script that is not on the local disk.
pub type ReadRemoteScriptFn = dyn Fn(&str) -> Option<String>;

/// Work limits for one complete referenced-script walk. Tests may lower them
/// without touching module globals; production uses `Default`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScanLimits {
    pub max_bytes: usize,
    pub max_lines: usize,
    pub max_line_bytes: usize,
    pub max_paths: usize,
    pub max_remote_reads: usize,
    pub max_referenced_script_bytes: usize,
    pub max_depth: usize,
}

impl Default for ScanLimits {
    fn default() -> Self {
        Self {
            max_bytes: MAX_REFERENCED_SCRIPT_BYTES,
            max_lines: 16_384,
            max_line_bytes: 64 * 1024,
            max_paths: 1024,
            max_remote_reads: 64,
            max_referenced_script_bytes: MAX_REFERENCED_SCRIPT_BYTES,
            max_depth: MAX_REFERENCED_SCRIPT_DEPTH,
        }
    }
}

#[derive(Debug)]
struct ScanBudget {
    limits: ScanLimits,
    bytes_remaining: usize,
    lines_remaining: usize,
    paths_remaining: usize,
    remote_reads_remaining: usize,
    refusal: Option<String>,
    scanned_bodies: HashSet<String>,
}

impl ScanBudget {
    fn new(limits: ScanLimits) -> Self {
        Self {
            limits,
            bytes_remaining: limits.max_bytes,
            lines_remaining: limits.max_lines,
            paths_remaining: limits.max_paths,
            remote_reads_remaining: limits.max_remote_reads,
            refusal: None,
            scanned_bodies: HashSet::new(),
        }
    }

    /// Charge text before tokenization. A written heredoc body is a substring
    /// of already-charged text: only its first scan is free.
    fn charge_text(&mut self, text: &str, written_body: bool) -> bool {
        if written_body && !self.scanned_bodies.contains(text) {
            self.scanned_bodies.insert(text.to_owned());
            return true;
        }
        if text.len() > self.bytes_remaining {
            return false;
        }
        let lines = text.bytes().filter(|byte| *byte == b'\n').count() + 1;
        if lines > self.lines_remaining {
            return false;
        }
        let longest = text
            .split('\n')
            .map(|line| line.chars().count())
            .max()
            .unwrap_or(0);
        if longest > self.limits.max_line_bytes {
            return false;
        }
        self.bytes_remaining -= text.len();
        self.lines_remaining -= lines;
        true
    }

    fn charge_path(&mut self) -> bool {
        if self.paths_remaining == 0 {
            return false;
        }
        self.paths_remaining -= 1;
        true
    }

    fn charge_remote_read(&mut self) -> bool {
        if self.remote_reads_remaining == 0 {
            return false;
        }
        self.remote_reads_remaining -= 1;
        true
    }
}

fn budget_exhausted(budget: &mut ScanBudget, what: &str, depth: usize) -> bool {
    log::warn!("lifecycle guard scan budget exhausted ({what} at depth {depth}); failing closed");
    budget.refusal = Some(format!(
        "the scan budget was exhausted ({what} at depth {depth})"
    ));
    true
}

fn refuse_unreadable(budget: &mut ScanBudget, path: &Path, reason: String) -> bool {
    log::warn!(
        "lifecycle guard cannot scan referenced script {}: {}; failing closed",
        path.display(),
        reason
    );
    budget.refusal = Some(reason);
    true
}

// --- byte/string helpers ----------------------------------------------------

fn eq_ci(left: &str, right: &str) -> bool {
    left.eq_ignore_ascii_case(right)
}

fn find_ci(haystack: &str, needle: &str) -> Option<usize> {
    find_ci_from(haystack, needle, 0)
}

fn find_ci_from(haystack: &str, needle: &str, start: usize) -> Option<usize> {
    if needle.is_empty() || start > haystack.len() {
        return None;
    }
    let hay = haystack.as_bytes();
    let pat = needle.as_bytes();
    if pat.len() > hay.len() {
        return None;
    }
    (start..=hay.len() - pat.len()).find(|&index| {
        hay[index..index + pat.len()]
            .iter()
            .zip(pat)
            .all(|(a, b)| a.to_ascii_lowercase() == b.to_ascii_lowercase())
    })
}

fn starts_with_ci(text: &str, prefix: &str) -> bool {
    text.len() >= prefix.len()
        && text
            .as_bytes()
            .iter()
            .zip(prefix.as_bytes())
            .all(|(a, b)| a.to_ascii_lowercase() == b.to_ascii_lowercase())
}

fn char_before(text: &str, index: usize) -> Option<char> {
    if index == 0 || index > text.len() {
        return None;
    }
    text[..index].chars().next_back()
}

fn char_at(text: &str, index: usize) -> Option<char> {
    text.get(index..).and_then(|rest| rest.chars().next())
}

fn is_word_char(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

fn boundary_before(text: &str, index: usize) -> bool {
    char_before(text, index).is_none_or(|ch| !is_word_char(ch))
        && char_at(text, index).is_some_and(is_word_char)
}

fn boundary_after(text: &str, index: usize) -> bool {
    char_before(text, index).is_some_and(is_word_char)
        && char_at(text, index).is_none_or(|ch| !is_word_char(ch))
}

fn find_ci_word(haystack: &str, needle: &str) -> Option<usize> {
    let mut cursor = 0;
    while let Some(index) = find_ci_from(haystack, needle, cursor) {
        if boundary_before(haystack, index) && boundary_after(haystack, index + needle.len()) {
            return Some(index);
        }
        cursor = index + 1;
    }
    None
}

fn is_shell_space(byte: u8) -> bool {
    byte == b' ' || byte == b'\t' || byte == b'\n' || byte == b'\r' || byte == 0x0c || byte == 0x0b
}

fn is_shell_space_char(ch: char) -> bool {
    ch.is_whitespace()
}

fn skip_space(text: &str, mut index: usize) -> usize {
    while index < text.len() && is_shell_space(text.as_bytes()[index]) {
        index += 1;
    }
    index
}

fn normalize_continuations(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(text.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'\\' {
            let mut after = index + 1;
            if after < bytes.len() && bytes[after] == b'\r' {
                after += 1;
            }
            if after < bytes.len() && bytes[after] == b'\n' {
                after += 1;
                while after < bytes.len() && (bytes[after] == b' ' || bytes[after] == b'\t') {
                    after += 1;
                }
                out.push(b' ');
                index = after;
                continue;
            }
        }
        out.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn first_word(text: &str) -> &str {
    let trimmed = text.trim_start_matches(is_shell_space_char);
    trimmed.split(is_shell_space_char).next().unwrap_or("")
}

fn strip_first_word(text: &str) -> &str {
    let word = first_word(text);
    text[word.len()..].trim_start_matches(is_shell_space_char)
}

fn executable_name(token: &str) -> &str {
    Path::new(token)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(token)
}

fn strip_exe(name: &str) -> &str {
    name.strip_suffix(".exe").unwrap_or(name)
}

fn is_env_assignment(token: &str) -> bool {
    let Some(equal) = token.find('=') else {
        return false;
    };
    if equal == 0 {
        return false;
    }
    let name = &token[..equal];
    let mut chars = name.chars();
    match chars.next() {
        Some(first) if first.is_ascii_alphabetic() || first == '_' => {
            chars.all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
        }
        _ => false,
    }
}

// --- shell tokenization -----------------------------------------------------

const CONTROL_CHARS: &str = ";&|()";

/// POSIX-tokenize one shell line, honoring quotes, escapes and `#` comments.
/// Mirrors `shlex.shlex(line, posix=True, punctuation_chars=...)`.
fn shlex_tokens(line: &str, punctuation: &str) -> Result<Vec<String>, ()> {
    let bytes = line.as_bytes();
    let mut tokens = Vec::new();
    let mut token = String::new();
    let mut has_token = false;
    let mut quote: Option<u8> = None;
    let mut index = 0;

    while index < bytes.len() {
        let byte = bytes[index];
        if let Some(delimiter) = quote {
            if byte == delimiter && delimiter == b'\'' {
                quote = None;
                index += 1;
            } else if delimiter == b'"' {
                if byte == b'\\' && index + 1 < bytes.len() {
                    let next = bytes[index + 1];
                    if matches!(next, b'$' | b'`' | b'"' | b'\\' | b'\n') {
                        push_char_at(&mut token, line, &mut index);
                        index += 1;
                    } else {
                        push_char_at(&mut token, line, &mut index);
                    }
                } else if byte == b'"' {
                    quote = None;
                    index += 1;
                } else {
                    push_char_at(&mut token, line, &mut index);
                }
            } else {
                push_char_at(&mut token, line, &mut index);
            }
            continue;
        }

        if byte == b'\'' || byte == b'"' {
            quote = Some(byte);
            has_token = true;
            index += 1;
        } else if byte == b'\\' && index + 1 < bytes.len() {
            has_token = true;
            index += 1;
            push_char_at(&mut token, line, &mut index);
        } else if byte == b'#'
            && (index == 0
                || bytes[index - 1].is_ascii_whitespace()
                || CONTROL_CHARS.as_bytes().contains(&bytes[index - 1]))
        {
            break;
        } else if punctuation.as_bytes().contains(&byte) {
            if has_token {
                tokens.push(std::mem::take(&mut token));
                has_token = false;
            }
            let start = index;
            while index < bytes.len() && punctuation.as_bytes().contains(&bytes[index]) {
                index += 1;
            }
            tokens.push(line[start..index].to_owned());
        } else if is_shell_space(byte) {
            if has_token {
                tokens.push(std::mem::take(&mut token));
                has_token = false;
            }
            index += 1;
        } else {
            has_token = true;
            push_char_at(&mut token, line, &mut index);
        }
    }
    if quote.is_some() {
        return Err(());
    }
    if has_token {
        tokens.push(token);
    }
    Ok(tokens)
}

fn utf8_len(byte: u8) -> usize {
    if byte < 0x80 {
        1
    } else if byte < 0xe0 {
        2
    } else if byte < 0xf0 {
        3
    } else {
        4
    }
}

fn push_char_at(token: &mut String, line: &str, index: &mut usize) {
    let Some(ch) = line[*index..].chars().next() else {
        return;
    };
    token.push(ch);
    *index += ch.len_utf8();
}

fn split_logical_lines(text: &str) -> Vec<String> {
    let mut lines = Vec::new();
    let mut current = String::new();
    let mut in_single = false;
    let mut in_double = false;
    let mut escape = false;
    for ch in text.chars() {
        if escape {
            escape = false;
        } else if ch == '\\' {
            escape = true;
        } else if ch == '\'' && !in_double {
            in_single = !in_single;
        } else if ch == '"' && !in_single {
            in_double = !in_double;
        } else if ch == '\n' && !in_single && !in_double {
            lines.push(std::mem::take(&mut current));
            continue;
        }
        current.push(ch);
    }
    if !current.is_empty() {
        lines.push(current);
    }
    lines
}

fn is_control_token(token: &str) -> bool {
    !token.is_empty() && token.chars().all(|ch| CONTROL_CHARS.contains(ch))
}

fn split_segments(tokens: Vec<String>, keep_controls: bool) -> Vec<Vec<String>> {
    let mut segments = Vec::new();
    let mut segment = Vec::new();
    for token in tokens {
        if is_control_token(&token) {
            if !segment.is_empty() {
                segments.push(std::mem::take(&mut segment));
            }
            if keep_controls {
                segments.push(vec![token]);
            }
            continue;
        }
        segment.push(token);
    }
    if !segment.is_empty() {
        segments.push(segment);
    }
    segments
}

fn iter_command_segments(command: &str) -> Vec<Vec<String>> {
    let compact = command.replace("\\\n", "");
    let mut segments = Vec::new();
    for line in split_logical_lines(&compact) {
        match shlex_tokens(&line, CONTROL_CHARS) {
            Ok(tokens) => segments.extend(split_segments(tokens, false)),
            Err(()) => {
                for physical in split_logical_lines(&line) {
                    if let Ok(tokens) = shlex_tokens(&physical, CONTROL_CHARS) {
                        segments.extend(split_segments(tokens, false));
                    }
                }
            }
        }
    }
    segments
}

// --- direct command patterns ------------------------------------------------

const GATEWAY_LABELS: [&str; 2] = ["hermes.gateway", "hermes-gateway"];
const LAUNCHCTL_LIFECYCLE_VERBS: [&str; 11] = [
    "kickstart",
    "unload",
    "load",
    "stop",
    "restart",
    "submit",
    "bootstrap",
    "bootout",
    "remove",
    "disable",
    "kill",
];
const LAUNCHCTL_ORDER_VERBS: [&str; 9] = [
    "kickstart",
    "unload",
    "load",
    "stop",
    "restart",
    "bootout",
    "kill",
    "disable",
    "remove",
];

fn gateway_label_at(text: &str, from: usize) -> bool {
    let line_end = text[from..]
        .find('\n')
        .map_or(text.len(), |offset| from + offset);
    let slice = &text[from..line_end];
    GATEWAY_LABELS
        .iter()
        .filter_map(|label| find_ci(slice, label))
        .any(|index| boundary_before(slice, index))
}

fn match_branch_a(text: &str) -> Option<(usize, usize)> {
    const EXTS: [&str; 5] = [".exe", ".cmd", ".bat", ".com", ".ps1"];
    let mut cursor = 0;
    while let Some(index) = find_ci_from(text, "hermes", cursor) {
        cursor = index + 1;
        if let Some(previous) = char_before(text, index) {
            if previous == '/' || previous == '.' || previous == '-' || is_word_char(previous) {
                continue;
            }
        }
        let mut position = index + "hermes".len();
        for extension in EXTS {
            if starts_with_ci(&text[position..], extension) {
                position += extension.len();
                break;
            }
        }
        if position >= text.len() || !is_shell_space(text.as_bytes()[position]) {
            continue;
        }
        position = skip_space(text, position);
        if !starts_with_ci(&text[position..], "gateway") {
            continue;
        }
        position += "gateway".len();
        if position >= text.len() || !is_shell_space(text.as_bytes()[position]) {
            continue;
        }
        position = skip_space(text, position);
        for verb in ["restart", "stop", "uninstall"] {
            if starts_with_ci(&text[position..], verb) {
                let end = position + verb.len();
                if boundary_after(text, end) {
                    return Some((index, end));
                }
            }
        }
    }
    None
}

fn verb_at(text: &str, position: usize, verbs: &[&str]) -> Option<usize> {
    for verb in verbs {
        if starts_with_ci(&text[position..], verb) {
            let end = position + verb.len();
            if boundary_after(text, end) {
                return Some(end);
            }
        }
    }
    None
}

fn match_branch_b(text: &str) -> Option<(usize, usize)> {
    let mut cursor = 0;
    while let Some(index) = find_ci_from(text, "launchctl", cursor) {
        cursor = index + 1;
        if !boundary_before(text, index) {
            continue;
        }
        let mut position = index + "launchctl".len();
        if position >= text.len() || !is_shell_space(text.as_bytes()[position]) {
            continue;
        }
        position = skip_space(text, position);
        let Some(after_verb) = verb_at(text, position, &LAUNCHCTL_LIFECYCLE_VERBS) else {
            continue;
        };
        if gateway_label_at(text, after_verb) {
            let line_end = text[after_verb..]
                .find('\n')
                .map(|offset| after_verb + offset)
                .unwrap_or(text.len());
            return Some((index, line_end));
        }
    }
    None
}

fn match_branch_c(text: &str) -> Option<(usize, usize)> {
    let mut cursor = 0;
    while let Some(index) = find_ci_from(text, "systemctl", cursor) {
        cursor = index + 1;
        if !boundary_before(text, index) {
            continue;
        }
        let mut position = index + "systemctl".len();
        if position >= text.len() || !is_shell_space(text.as_bytes()[position]) {
            continue;
        }
        position = skip_space(text, position);
        while position < text.len() && text.as_bytes()[position] == b'-' {
            let word_end = skip_space(text, position + 1);
            let token_end = text[position..]
                .find(is_shell_space_char)
                .map(|offset| position + offset)
                .unwrap_or(text.len());
            if token_end == position {
                break;
            }
            position = word_end.max(token_end);
            position = skip_space(text, position);
        }
        let Some(after_verb) = verb_at(text, position, &["restart", "stop", "start"]) else {
            continue;
        };
        if gateway_label_at(text, after_verb) {
            let line_end = text[after_verb..]
                .find('\n')
                .map(|offset| after_verb + offset)
                .unwrap_or(text.len());
            return Some((index, line_end));
        }
    }
    None
}

fn match_branch_d(text: &str) -> Option<(usize, usize)> {
    for verb in ["pkill", "kill", "taskkill", "stop-process"] {
        let mut cursor = 0;
        while let Some(index) = find_ci_from(text, verb, cursor) {
            cursor = index + 1;
            if !boundary_before(text, index) || !boundary_after(text, index + verb.len()) {
                continue;
            }
            let line_end = text[index..]
                .find('\n')
                .map(|offset| index + offset)
                .unwrap_or(text.len());
            let tail = &text[index + verb.len()..line_end];
            if find_ci_word(tail, "hermes").is_some() && find_ci_word(tail, "gateway").is_some() {
                return Some((index, line_end));
            }
        }
    }
    None
}

fn match_gateway_pattern(text: &str) -> Option<String> {
    match_branch_a(text)
        .or_else(|| match_branch_b(text))
        .or_else(|| match_branch_c(text))
        .or_else(|| match_branch_d(text))
        .map(|(start, end)| text[start..end].to_owned())
}

fn contains_gateway_pattern(text: &str) -> bool {
    match_gateway_pattern(text).is_some()
}

fn contains_launchctl_gateway_lifecycle(text: &str) -> bool {
    let mut verb = false;
    let mut cursor = 0;
    while let Some(index) = find_ci_from(text, "launchctl", cursor) {
        cursor = index + 1;
        if !boundary_before(text, index) {
            continue;
        }
        let mut position = index + "launchctl".len();
        if position < text.len() && is_shell_space(text.as_bytes()[position]) {
            position = skip_space(text, position);
            if verb_at(text, position, &LAUNCHCTL_ORDER_VERBS).is_some() {
                verb = true;
                break;
            }
        }
    }
    let gateway_label = GATEWAY_LABELS
        .iter()
        .filter_map(|label| find_ci(text, label))
        .any(|index| boundary_before(text, index));
    verb && gateway_label
}

fn current_profile_name() -> Option<String> {
    for key in ["HERMES_PROFILE", "HERMES_PROFILE_NAME"] {
        if let Ok(value) = std::env::var(key) {
            if !value.trim().is_empty() {
                return Some(value.trim().to_owned());
            }
        }
    }
    let home = hermes_home()?;
    home.file_name()
        .and_then(|name| name.to_str())
        .filter(|name| !name.is_empty() && *name != "hermes")
        .map(ToOwned::to_owned)
}

fn contains_profile_flag_lifecycle(text: &str, profile: Option<&str>) -> bool {
    let Some(profile) = profile else {
        return false;
    };
    for segment in iter_command_segments(text) {
        let Some(start) = segment
            .iter()
            .position(|token| eq_ci(executable_name(token), "hermes"))
        else {
            continue;
        };
        let mut index = start + 1;
        index = skip_global_flags(&segment, index);
        let Some((named, after_selector)) = parse_profile_selector(&segment, index) else {
            continue;
        };
        if !eq_ci(named, profile) {
            continue;
        }
        let mut index = skip_global_flags(&segment, after_selector);
        if index < segment.len() && eq_ci(&segment[index], "gateway") {
            index += 1;
            if index < segment.len()
                && matches!(
                    segment[index].to_ascii_lowercase().as_str(),
                    "restart" | "stop"
                )
            {
                return true;
            }
        }
    }
    false
}

fn is_flag_keyword(token: &str) -> bool {
    matches!(
        token.to_ascii_lowercase().as_str(),
        "gateway" | "restart" | "stop" | "start"
    )
}

fn is_profile_selector_token(token: &str) -> bool {
    eq_ci(token, "-p") || eq_ci(token, "--profile") || token.starts_with("--profile=")
}

fn skip_global_flags(tokens: &[String], mut index: usize) -> usize {
    while index < tokens.len()
        && tokens[index].starts_with('-')
        && !is_profile_selector_token(&tokens[index])
    {
        index += 1;
        if index < tokens.len()
            && (tokens[index] == "-" || !tokens[index].starts_with('-'))
            && !is_flag_keyword(&tokens[index])
        {
            index += 1;
        }
    }
    index
}

fn parse_profile_selector(tokens: &[String], index: usize) -> Option<(&str, usize)> {
    let token = tokens.get(index)?;
    if let Some(value) = token.strip_prefix("--profile=") {
        return Some((value, index + 1));
    }
    if eq_ci(token, "-p") || eq_ci(token, "--profile") {
        let value = tokens.get(index + 1)?;
        return Some((value.as_str(), index + 2));
    }
    None
}

// --- Branch E: interpreter-image process killers ----------------------------

const NAME_KILLERS: [&str; 4] = ["pkill", "killall", "taskkill", "stop-process"];
const NAME_ENUMERATORS: [&str; 3] = ["pgrep", "pidof", "get-process"];
const KILL_VERBS: [&str; 3] = ["kill", "taskkill", "stop-process"];
const PKILL_VALUE_OPTIONS: [&str; 28] = [
    "-g",
    "--pgroup",
    "-G",
    "--group",
    "-P",
    "--parent",
    "-s",
    "--session",
    "-t",
    "--terminal",
    "-u",
    "--euid",
    "-U",
    "--uid",
    "-F",
    "--pidfile",
    "--ns",
    "--nslist",
    "-d",
    "--delimiter",
    "--signal",
    "-O",
    "--older",
    "-r",
    "--runstates",
    "--cgroup",
    "-A",
    "--ignore-ancestors",
];
const KILLALL_VALUE_OPTIONS: [&str; 10] = [
    "-s",
    "--signal",
    "-u",
    "--user",
    "-o",
    "--older-than",
    "-y",
    "--younger-than",
    "-n",
    "--ns",
];
const PIDOF_VALUE_OPTIONS: [&str; 3] = ["-o", "--omit-pid", "-S"];

static HOST_INTERPRETER_NAME: OnceLock<String> = OnceLock::new();

fn host_interpreter_name() -> &'static str {
    HOST_INTERPRETER_NAME.get_or_init(|| {
        std::env::current_exe()
            .ok()
            .and_then(|path| {
                path.file_name()
                    .and_then(|name| name.to_str())
                    .map(ToOwned::to_owned)
            })
            .unwrap_or_default()
            .to_ascii_lowercase()
    })
}

fn python_image_syntax(name: &str) -> bool {
    let rest = name
        .strip_prefix("pythonw")
        .or_else(|| name.strip_prefix("python"));
    let Some(rest) = rest else {
        return false;
    };
    if rest.is_empty() {
        return true;
    }
    let mut segments = rest.split('.');
    let mut count = 0;
    loop {
        let Some(segment) = segments.next() else {
            return count > 0;
        };
        if segment.is_empty() || !segment.bytes().all(|byte| byte.is_ascii_digit()) {
            return false;
        }
        count += 1;
    }
}

fn is_interpreter_image(value: &str, substring: bool) -> bool {
    let name = value
        .trim()
        .trim_matches(|ch| ch == '\'' || ch == '"')
        .to_ascii_lowercase();
    let name = strip_exe(&name);
    if name.is_empty() {
        return false;
    }
    if let Some(prefix) = name.strip_suffix('*') {
        return "python".starts_with(prefix) || host_interpreter_name().starts_with(prefix);
    }
    if python_image_syntax(name) || name == strip_exe(host_interpreter_name()) {
        return true;
    }
    substring && name.chars().count() >= 2 && "python".starts_with(name)
}

fn ere_tail_index(text: &str) -> Option<usize> {
    text.char_indices()
        .find(|(_, ch)| {
            matches!(
                ch,
                '.' | '*' | '+' | '?' | '\\' | '[' | ']' | '(' | ')' | '{' | '}' | '|'
            )
        })
        .map(|(index, _)| index)
}

fn gateway_cmdline_token(text: &str) -> bool {
    if find_ci(text, "hermes_cli").is_some() {
        return true;
    }
    match (find_ci_word(text, "hermes"), find_ci_word(text, "gateway")) {
        (Some(hermes), Some(gateway)) => hermes < gateway || gateway < hermes,
        _ => false,
    }
}

fn pattern_reaches_host_interpreter(pattern: &str, full_cmdline: bool, exact: bool) -> bool {
    let core = pattern
        .trim()
        .trim_matches(|ch| ch == '\'' || ch == '"')
        .trim_start_matches('^');
    let core = core.strip_suffix('$').unwrap_or(core);
    let (head, rest) = if full_cmdline {
        match core.find(' ') {
            Some(space) => (&core[..space], &core[space + 1..]),
            None => (core, ""),
        }
    } else {
        (core, "")
    };
    let mut head = head;
    let mut rest = rest.to_owned();
    if !is_interpreter_image(head, !exact) {
        if let Some(position) = ere_tail_index(head) {
            rest = format!("{} {}", &head[position..], rest);
            head = &head[..position];
        }
    }
    if !is_interpreter_image(head, !exact) {
        return full_cmdline && gateway_cmdline_token(core);
    }
    let rest = rest.trim();
    rest.is_empty()
        || rest
            .chars()
            .all(|ch| matches!(ch, '.' | '*' | '+' | '?' | '$') || ch.is_whitespace())
        || rest.to_ascii_lowercase().contains("hermes")
}

fn killer_value_option(name: &str, token: &str) -> bool {
    match name {
        "pkill" | "pgrep" => PKILL_VALUE_OPTIONS.contains(&token),
        "killall" => KILLALL_VALUE_OPTIONS.contains(&token),
        "pidof" => PIDOF_VALUE_OPTIONS.contains(&token),
        _ => false,
    }
}

fn taskkill_image_filter(value: &str) -> Option<&str> {
    let trimmed = value
        .trim_start()
        .trim_start_matches(|ch| ch == '\'' || ch == '"');
    let rest = trimmed.to_ascii_lowercase();
    let rest = rest.strip_prefix("imagename")?;
    let rest = rest.trim_start();
    let rest = rest.strip_prefix("eq")?;
    let target = rest.trim_start().split_whitespace().next()?;
    let offset = value.to_ascii_lowercase().find(target)?;
    value.get(offset..offset + target.len())
}

fn killer_targets_host_interpreter(name: &str, args: &[String]) -> bool {
    match name {
        "pkill" | "pgrep" | "killall" | "pidof" => {
            let exact = name == "pidof"
                || (name == "killall")
                    != args.iter().any(|token| {
                        matches!(token.as_str(), "-r" | "--regexp" | "-x" | "--exact")
                    });
            let full_cmdline = matches!(name, "pkill" | "pgrep")
                && args
                    .iter()
                    .any(|token| matches!(token.as_str(), "-f" | "--full"));
            let mut operands: Vec<&str> = Vec::new();
            let mut position = 0;
            while position < args.len() {
                let token = args[position].as_str();
                if token == "--" {
                    operands.extend(args[position + 1..].iter().map(String::as_str));
                    break;
                }
                if killer_value_option(name, token) {
                    position += 2;
                    continue;
                }
                if !token.starts_with('-') {
                    operands.push(token);
                }
                position += 1;
            }
            operands
                .iter()
                .any(|operand| pattern_reaches_host_interpreter(operand, full_cmdline, exact))
        }
        "taskkill" => {
            for pair in args.windows(2) {
                let option = pair[0].to_ascii_lowercase();
                let option = option.trim_start_matches(|ch| ch == '/' || ch == '-');
                let value = pair[1].as_str();
                if option == "im" && is_interpreter_image(value, false) {
                    return true;
                }
                if option == "fi" {
                    if let Some(image) = taskkill_image_filter(value) {
                        if is_interpreter_image(image, false) {
                            return true;
                        }
                    }
                }
            }
            false
        }
        _ => {
            let mut values: Vec<&str> = Vec::new();
            for (position, token) in args.iter().enumerate() {
                let (option, inline) = match token.split_once(':') {
                    Some((option, inline)) => (option, Some(inline)),
                    None => (token.as_str(), None),
                };
                if matches!(
                    option.to_ascii_lowercase().as_str(),
                    "-name" | "-processname" | "-n"
                ) {
                    if let Some(inline) = inline {
                        values.push(inline);
                    } else if let Some(next) = args.get(position + 1) {
                        values.push(next);
                    }
                } else if name == "get-process"
                    && !token.starts_with('-')
                    && (position == 0 || !args[position - 1].starts_with('-'))
                {
                    values.push(token);
                }
            }
            values.iter().any(|value| {
                value
                    .split(',')
                    .any(|part| is_interpreter_image(part, false))
            })
        }
    }
}

fn segment_names_host_interpreter(tokens: &[String], killers: &[&str]) -> bool {
    let mut candidates = Vec::new();
    if let Some(index) = executed_command_index(tokens) {
        candidates.push(index);
    }
    for (index, token) in tokens.iter().enumerate() {
        let lowered = executable_name(token).to_ascii_lowercase();
        let name = strip_exe(&lowered);
        if killers.iter().any(|killer| eq_ci(name, killer)) {
            candidates.push(index);
        }
    }
    for position in candidates {
        let name = strip_exe(&executable_name(&tokens[position]).to_ascii_lowercase()).to_owned();
        if killers.iter().any(|killer| eq_ci(&name, killer))
            && killer_targets_host_interpreter(&name, &tokens[position + 1..])
        {
            return true;
        }
    }
    false
}

fn contains_host_interpreter_kill(text: &str) -> bool {
    let normalized = normalize_continuations(text);
    let kill_verb_present = KILL_VERBS
        .iter()
        .any(|verb| find_ci_word(&normalized, verb).is_some());
    for segment in iter_command_segments(&normalized) {
        let joined = segment.join(" ");
        let stripped = joined.replace('[', " ").replace(']', " ").replace(',', " ");
        let variants: Vec<Vec<String>> = if stripped == joined {
            vec![segment]
        } else {
            vec![
                segment,
                stripped.split_whitespace().map(ToOwned::to_owned).collect(),
            ]
        };
        for tokens in variants {
            if segment_names_host_interpreter(&tokens, &NAME_KILLERS) {
                return true;
            }
            if kill_verb_present && segment_names_host_interpreter(&tokens, &NAME_ENUMERATORS) {
                return true;
            }
        }
    }
    false
}

// --- data-sink argument exemption -------------------------------------------

const DATA_SINK_EXECUTABLES: [&str; 9] = [
    "grep",
    "egrep",
    "fgrep",
    "rg",
    "ag",
    "ack",
    "journalctl",
    "sqlite3",
    "psql",
];
const UNSAFE_DATA_ARG_MARKERS: [&str; 5] = ["`", "$(", "<(", ">(", "\\!"];

fn dot_command_argument(argument: &str) -> bool {
    let mut chars = argument.chars();
    chars.next() == Some('.') && chars.next().is_some_and(|ch| ch.is_ascii_alphabetic())
}

fn pipe_to_interpreter(line: &str) -> bool {
    let bytes = line.as_bytes();
    for (index, byte) in bytes.iter().enumerate() {
        if *byte != b'|' {
            continue;
        }
        let mut position = index + 1;
        if position < bytes.len() && bytes[position] == b'&' {
            position += 1;
        }
        position = skip_space(line, position);
        if starts_with_ci(&line[position..], "sudo") {
            position = skip_space(line, position + 4);
        }
        let word = first_word(&line[position..]);
        if matches!(
            word,
            "sh" | "bash" | "dash" | "ksh" | "zsh" | "xargs" | "eval" | "source"
        ) && boundary_after(line, position + word.len())
        {
            return true;
        }
    }
    false
}

fn mask_data_sink_arguments(text: &str) -> String {
    let mut lines_out = Vec::new();
    let mut changed = false;
    for line in text.lines() {
        if pipe_to_interpreter(line) {
            lines_out.push(line.to_owned());
            continue;
        }
        let Ok(tokens) = shlex_tokens(line, CONTROL_CHARS) else {
            lines_out.push(line.to_owned());
            continue;
        };
        let mut rebuilt = Vec::new();
        for segment in split_segments(tokens, true) {
            let Some(index) = command_token_index(&segment) else {
                rebuilt.extend(segment);
                continue;
            };
            let executable = executable_name(&segment[index]);
            let is_sink = DATA_SINK_EXECUTABLES
                .iter()
                .any(|sink| eq_ci(executable, sink));
            let arguments = &segment[index + 1..];
            let unsafe_arguments = arguments.iter().any(|argument| {
                dot_command_argument(argument)
                    || UNSAFE_DATA_ARG_MARKERS
                        .iter()
                        .any(|marker| argument.contains(marker))
            });
            if is_sink && !unsafe_arguments {
                changed = true;
                rebuilt.extend_from_slice(&segment[..=index]);
                rebuilt.extend(arguments.iter().map(|_| "arg".to_owned()));
                continue;
            }
            rebuilt.extend(segment);
        }
        lines_out.push(rebuilt.join(" "));
    }
    if changed {
        lines_out.join("\n")
    } else {
        text.to_owned()
    }
}

fn lifecycle_scan_with_data_exemption(text: &str, profile: Option<&str>) -> bool {
    let profile = profile.map(ToOwned::to_owned).or_else(current_profile_name);
    if !contains_gateway_lifecycle_command(text, profile.as_deref()) {
        return false;
    }
    let normalized = normalize_continuations(text);
    contains_gateway_lifecycle_command(&mask_data_sink_arguments(&normalized), profile.as_deref())
}

// --- heredocs: inert-body masking and written-script recovery ---------------

#[derive(Debug, Clone)]
struct HeredocSpec {
    delimiter: String,
    strip_tabs: bool,
    quoted: bool,
    opener: usize,
}

#[derive(Debug)]
struct CommandUnit {
    end: usize,
    specs: Vec<HeredocSpec>,
    unknown: bool,
    operators: Vec<(usize, String)>,
    owner_start: usize,
}

fn is_fd_redirect_ampersand(command: &str, index: usize) -> bool {
    let bytes = command.as_bytes();
    let before = if index == 0 { 0 } else { bytes[index - 1] };
    let after = bytes.get(index + 1).copied().unwrap_or(0);
    before == b'<' || before == b'>' || after == b'>'
}

fn parse_heredoc_operator(command: &str, index: usize) -> Option<(usize, String, bool, bool)> {
    let bytes = command.as_bytes();
    if !command[index..].starts_with("<<") || command[index..].starts_with("<<<") {
        return None;
    }
    let strip_tabs = bytes.get(index + 2) == Some(&b'-');
    let mut cursor = index + if strip_tabs { 3 } else { 2 };
    while cursor < bytes.len() && matches!(bytes[cursor], b' ' | b'\t') {
        cursor += 1;
    }
    if cursor >= bytes.len() || matches!(bytes[cursor], b'\r' | b'\n') {
        return None;
    }
    let mut delimiter = String::new();
    let mut quoted = false;
    while cursor < bytes.len() {
        let byte = bytes[cursor];
        if byte.is_ascii_whitespace() || b";&|<>()".contains(&byte) {
            break;
        }
        if byte == b'$' {
            return None;
        }
        if byte == b'\\' {
            let Some(next) = bytes.get(cursor + 1) else {
                return None;
            };
            if matches!(*next, b'\r' | b'\n') {
                return None;
            }
            quoted = true;
            push_char_at(&mut delimiter, command, &mut cursor);
            continue;
        }
        if byte == b'\'' || byte == b'"' {
            quoted = true;
            let quote = byte;
            cursor += 1;
            loop {
                if cursor >= bytes.len() {
                    return None;
                }
                let current = bytes[cursor];
                if current == quote {
                    cursor += 1;
                    break;
                }
                if matches!(current, b'\r' | b'\n') {
                    return None;
                }
                if quote == b'"' && current == b'\\' {
                    if cursor + 1 >= bytes.len() {
                        return None;
                    }
                    if matches!(bytes[cursor + 1], b'$' | b'`' | b'"' | b'\\' | b'\n') {
                        cursor += 1;
                    }
                }
                push_char_at(&mut delimiter, command, &mut cursor);
            }
            continue;
        }
        push_char_at(&mut delimiter, command, &mut cursor);
    }
    if delimiter.is_empty() && !quoted {
        return None;
    }
    Some((cursor, delimiter, strip_tabs, quoted))
}

fn scan_heredoc_command_unit(command: &str, start: usize) -> CommandUnit {
    let bytes = command.as_bytes();
    let mut cursor = start;
    let mut quote: Option<u8> = None;
    let mut comment = false;
    let mut specs = Vec::new();
    let mut unknown = false;
    let mut operators = Vec::new();
    let mut owner_start = start;

    while cursor < bytes.len() {
        let byte = bytes[cursor];
        if byte == b'\n' && (comment || quote.is_none()) {
            break;
        }
        let escaped = byte == b'\\' && quote != Some(b'\'') && !comment && cursor + 1 < bytes.len();
        if comment || quote.is_some() || escaped {
            if !escaped && Some(byte) == quote {
                quote = None;
            }
            if escaped {
                cursor += 1 + bytes.get(cursor + 1).map_or(1, |next| utf8_len(*next));
            } else {
                cursor += utf8_len(byte);
            }
        } else if matches!(byte, b'\'' | b'"' | b'`') {
            quote = Some(byte);
            cursor += 1;
        } else if byte == b'#'
            && (cursor == start
                || bytes[cursor - 1].is_ascii_whitespace()
                || b";&|()".contains(&bytes[cursor - 1]))
        {
            comment = true;
            cursor += 1;
        } else if command[cursor..].starts_with("<<<") {
            cursor += 3;
        } else if command[cursor..].starts_with("<<") {
            match parse_heredoc_operator(command, cursor) {
                Some((end, delimiter, strip_tabs, quoted)) => {
                    specs.push(HeredocSpec {
                        delimiter,
                        strip_tabs,
                        quoted,
                        opener: cursor,
                    });
                    cursor = end;
                }
                None => {
                    unknown = true;
                    cursor += 2;
                }
            }
        } else if b";|&".contains(&byte) && !is_fd_redirect_ampersand(command, cursor) {
            let pair = &command[cursor..];
            let operator =
                if pair.starts_with("||") || pair.starts_with("|&") || pair.starts_with("&&") {
                    &pair[..2]
                } else {
                    &pair[..1]
                };
            operators.push((cursor, operator.to_owned()));
            cursor += operator.len();
            if specs.is_empty() {
                owner_start = cursor;
            }
        } else {
            cursor += utf8_len(byte);
        }
    }
    CommandUnit {
        end: cursor,
        specs,
        unknown,
        operators,
        owner_start,
    }
}

fn find_heredoc_close(
    command: &str,
    body_start: usize,
    delimiter: &str,
    strip_tabs: bool,
) -> Option<usize> {
    let mut cursor = body_start;
    loop {
        let newline = command[cursor..].find('\n').map(|offset| cursor + offset);
        let after = newline.map_or(command.len(), |index| index + 1);
        let mut line = &command[cursor..after];
        if let Some(stripped) = line.strip_suffix('\n') {
            line = stripped;
        }
        if let Some(stripped) = line.strip_suffix('\r') {
            line = stripped;
        }
        let candidate = if strip_tabs {
            line.trim_start_matches('\t')
        } else {
            line
        };
        if candidate == delimiter {
            return Some(after);
        }
        match newline {
            Some(index) => cursor = index + 1,
            None => return None,
        }
    }
}

fn mask_simple_quotes(command: &str) -> String {
    let bytes = command.as_bytes();
    let mut out = String::with_capacity(command.len());
    let mut cursor = 0;
    while cursor < bytes.len() {
        let byte = bytes[cursor];
        if byte == b'\'' || byte == b'"' {
            let quote = byte;
            let mut end = cursor + 1;
            while end < bytes.len() {
                if bytes[end] == quote {
                    end += 1;
                    break;
                }
                if quote == b'"' && bytes[end] == b'\\' && end + 1 < bytes.len() {
                    end += 2;
                } else {
                    end += 1;
                }
            }
            let segment = &command[cursor..end];
            if !segment.ends_with(quote as char) {
                out.push_str(&command[cursor..]);
                break;
            }
            if quote == b'"' && (segment.contains("$(") || segment.contains('`')) {
                out.push_str(segment);
            } else {
                out.push(quote as char);
                out.push(quote as char);
            }
            cursor = end;
        } else if byte == b'`' {
            let mut end = cursor + 1;
            while end < bytes.len() {
                if bytes[end] == b'`' {
                    end += 1;
                    break;
                }
                if bytes[end] == b'\\' && end + 1 < bytes.len() {
                    end += 2;
                } else {
                    end += 1;
                }
            }
            out.push_str(&command[cursor..end]);
            cursor = end;
        } else {
            push_char_at(&mut out, command, &mut cursor);
        }
    }
    out
}

fn is_inert_consumer_name(name: &str) -> bool {
    if eq_ci(name, "cat") || eq_ci(name, "osascript") {
        return true;
    }
    let lowered = name.to_ascii_lowercase();
    if lowered == "python" {
        return true;
    }
    let Some(version) = lowered.strip_prefix("python3") else {
        return false;
    };
    if version.is_empty() {
        return true;
    }
    version.starts_with('.')
        && version[1..]
            .split('.')
            .all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()))
}

fn strip_value_only_wrappers(mut rest: &str) -> &str {
    loop {
        let word = first_word(rest);
        let lowered = word.to_ascii_lowercase();
        let tail = rest[word.len()..].trim_start();
        match lowered.as_str() {
            "nohup" => rest = tail,
            "nice" => {
                let next = first_word(tail);
                if next.starts_with("-n") {
                    let after_flag = tail[next.len()..].trim_start();
                    rest = if next.len() > 2 {
                        after_flag
                    } else {
                        strip_first_word(after_flag)
                    };
                } else if next.starts_with('-')
                    && next.len() > 1
                    && next[1..].bytes().all(|byte| byte.is_ascii_digit())
                {
                    rest = tail[next.len()..].trim_start();
                } else {
                    rest = tail;
                }
            }
            "timeout" => {
                let mut cursor = tail;
                loop {
                    let word = first_word(cursor);
                    if word.starts_with('-') {
                        cursor = cursor[word.len()..].trim_start();
                        continue;
                    }
                    let numeric = word
                        .trim_end_matches(|ch: char| matches!(ch, 's' | 'm' | 'h' | 'd'))
                        .parse::<f64>();
                    if numeric.is_ok() && !word.is_empty() {
                        rest = cursor[word.len()..].trim_start();
                    } else {
                        rest = tail;
                    }
                    break;
                }
            }
            "stdbuf" | "ionice" => {
                let mut cursor = tail;
                loop {
                    let word = first_word(cursor);
                    if word.starts_with("-i")
                        || word.starts_with("-o")
                        || word.starts_with("-e")
                        || word.starts_with("-c")
                        || word.starts_with("-n")
                        || word.starts_with("-p")
                    {
                        cursor = cursor[word.len()..].trim_start();
                    } else {
                        rest = cursor;
                        break;
                    }
                }
            }
            _ => break,
        }
    }
    rest
}

fn inert_heredoc_owner(text: &str, strict: bool) -> bool {
    let mut rest = text.trim_start();
    loop {
        let word = first_word(rest);
        if is_env_assignment(word) {
            rest = rest[word.len()..].trim_start();
        } else {
            break;
        }
    }
    if eq_ci(first_word(rest), "env") {
        rest = rest[4..].trim_start();
    }
    rest = strip_value_only_wrappers(rest);
    let word = first_word(rest);
    let consumer = word.rsplit('/').next().unwrap_or(word);
    let tail = &rest[word.len()..];
    let allowed = if strict {
        eq_ci(consumer, "cat")
    } else {
        is_inert_consumer_name(consumer)
    };
    allowed && (tail.is_empty() || is_shell_space(tail.as_bytes()[0]))
}

fn pipe_filter(text: &str) -> bool {
    matches!(
        first_word(text),
        "grep"
            | "egrep"
            | "fgrep"
            | "head"
            | "tail"
            | "uniq"
            | "wc"
            | "cut"
            | "tr"
            | "column"
            | "jq"
            | "cat"
    )
}

fn feeds_only_inert_owner(
    command: &str,
    unit: &CommandUnit,
    start: usize,
    opener: usize,
    strict: bool,
) -> bool {
    let before_end = unit
        .operators
        .iter()
        .filter(|(index, _)| *index < opener)
        .map(|(index, operator)| index + operator.len())
        .last()
        .unwrap_or(start);
    let after: Vec<&(usize, String)> = unit
        .operators
        .iter()
        .filter(|(index, _)| *index > opener)
        .collect();
    if after
        .iter()
        .any(|(_, operator)| operator.as_str() != "|" && operator.as_str() != "|&")
    {
        return false;
    }
    let mut bounds: Vec<usize> = after.iter().map(|(index, _)| *index).collect();
    bounds.push(unit.end);
    let owner_text = &command[before_end..bounds[0]];
    if !inert_heredoc_owner(&mask_simple_quotes(owner_text), strict) {
        return false;
    }
    for (position, (index, operator)) in after.iter().enumerate() {
        let segment = &command[index + operator.len()..bounds[position + 1]];
        if !pipe_filter(&mask_simple_quotes(segment)) {
            return false;
        }
    }
    true
}

fn replace_ranges(command: &str, ranges: &[(usize, usize)]) -> String {
    let mut out = String::with_capacity(command.len());
    let mut previous = 0;
    for (start, end) in ranges {
        out.push_str(&command[previous..*start]);
        for _ in 0..command[*start..*end]
            .bytes()
            .filter(|byte| *byte == b'\n')
            .count()
        {
            out.push('\n');
        }
        previous = *end;
    }
    out.push_str(&command[previous..]);
    out
}

fn strip_inert_heredoc_bodies(command: &str, mask_code_consumers: bool) -> String {
    if !command.contains("<<") {
        return command.to_owned();
    }
    let last_opener = command.rfind("<<").unwrap_or(0);
    let mut ranges = Vec::new();
    let mut command_start = 0;
    while command_start <= last_opener {
        let unit = scan_heredoc_command_unit(command, command_start);
        if unit.unknown {
            return command.to_owned();
        }
        if unit.specs.is_empty() {
            if unit.end >= command.len() {
                break;
            }
            command_start = unit.end + 1;
            continue;
        }
        if unit.end >= command.len() {
            return command.to_owned();
        }
        let mut body_cursor = unit.end + 1;
        let mut body_ranges = Vec::new();
        for spec in &unit.specs {
            let Some(close) =
                find_heredoc_close(command, body_cursor, &spec.delimiter, spec.strip_tabs)
            else {
                return command.to_owned();
            };
            body_ranges.push((body_cursor, close));
            body_cursor = close;
        }
        let masked_opener = mask_simple_quotes(&command[command_start..unit.end]);
        let markers = ["$(", "`", "<(", ">(", "(", ")", "{", "}"];
        if unit.specs.iter().all(|spec| spec.quoted)
            && !markers.iter().any(|marker| masked_opener.contains(marker))
            && feeds_only_inert_owner(
                command,
                &unit,
                command_start,
                unit.specs[0].opener,
                !mask_code_consumers,
            )
        {
            ranges.extend(body_ranges);
        }
        command_start = body_cursor;
    }
    replace_ranges(command, &ranges)
}

fn iter_heredoc_bodies(command: &str) -> Vec<(String, String)> {
    if !command.contains("<<") {
        return Vec::new();
    }
    let mut bodies = Vec::new();
    let mut command_start = 0;
    while command_start < command.len() {
        let unit = scan_heredoc_command_unit(command, command_start);
        if unit.unknown {
            break;
        }
        if unit.specs.is_empty() {
            command_start = unit.end + 1;
            continue;
        }
        let mut body_cursor = unit.end + 1;
        let mut collected = String::new();
        for spec in &unit.specs {
            let Some(close) =
                find_heredoc_close(command, body_cursor, &spec.delimiter, spec.strip_tabs)
            else {
                return bodies;
            };
            let terminator = command[body_cursor..close]
                .rfind('\n')
                .map_or(body_cursor, |offset| body_cursor + offset + 1);
            collected.push_str(&command[body_cursor..terminator.max(body_cursor)]);
            body_cursor = close;
        }
        bodies.push((command[unit.owner_start..unit.end].to_owned(), collected));
        command_start = body_cursor;
    }
    bodies
}

// --- transparent command prefixes ------------------------------------------

const TRANSPARENT_COMMAND_PREFIXES: [&str; 20] = [
    "sudo",
    "doas",
    "env",
    "nohup",
    "setsid",
    "nice",
    "ionice",
    "stdbuf",
    "timeout",
    "exec",
    "command",
    "builtin",
    "eatmydata",
    "pkexec",
    "su",
    "runuser",
    "setpriv",
    "systemd-run",
    "nsenter",
    "unshare",
];
const MAX_PREFIX_PEELS: usize = 8;

fn prefix_value_options(name: &str, token: &str) -> bool {
    match name {
        "sudo" => matches!(
            token,
            "-u" | "-g"
                | "-U"
                | "-C"
                | "-p"
                | "-r"
                | "-t"
                | "-T"
                | "--user"
                | "--group"
                | "--prompt"
        ),
        "doas" => matches!(token, "-u" | "-C"),
        "env" => matches!(
            token,
            "-u" | "--unset" | "-S" | "--split-string" | "-C" | "--chdir"
        ),
        "nice" => matches!(token, "-n" | "--adjustment"),
        "ionice" => matches!(token, "-c" | "-n" | "-p" | "--class" | "--classdata"),
        "stdbuf" => matches!(
            token,
            "-i" | "-o" | "-e" | "--input" | "--output" | "--error"
        ),
        "timeout" => matches!(token, "-s" | "-k" | "--signal" | "--kill-after"),
        "pkexec" => token == "--user",
        "su" => matches!(
            token,
            "-s" | "--shell" | "-g" | "--group" | "-G" | "--supp-group"
        ),
        "runuser" => matches!(
            token,
            "-u" | "--user" | "-s" | "--shell" | "-g" | "--group" | "-G" | "--supp-group"
        ),
        "setpriv" => matches!(
            token,
            "--reuid"
                | "--regid"
                | "--groups"
                | "--inh-caps"
                | "--ambient-caps"
                | "--bounding-set"
                | "--selinux-label"
                | "--apparmor-profile"
        ),
        "systemd-run" => matches!(
            token,
            "-u" | "--unit"
                | "-p"
                | "--property"
                | "-E"
                | "--setenv"
                | "--slice"
                | "--description"
                | "--uid"
                | "--gid"
                | "--on-calendar"
                | "--service-type"
        ),
        "nsenter" => matches!(
            token,
            "-t" | "--target"
                | "-S"
                | "--setuid"
                | "-G"
                | "--setgid"
                | "-r"
                | "--root"
                | "-w"
                | "--wd"
        ),
        "unshare" => matches!(
            token,
            "--map-user" | "--map-group" | "--setgroups" | "-R" | "--root" | "-w" | "--wd"
        ),
        _ => false,
    }
}

fn string_command_options(name: &str) -> &'static [&'static str] {
    match name {
        "env" => &["-S", "--split-string"],
        "su" | "runuser" => &["-c", "--command"],
        _ => &[],
    }
}

fn command_token_index(segment: &[String]) -> Option<usize> {
    segment.iter().position(|token| !is_env_assignment(token))
}

fn peel_transparent_prefixes(segment: &[String], mut index: usize) -> usize {
    for _ in 0..MAX_PREFIX_PEELS {
        if index >= segment.len() {
            return index;
        }
        let name = executable_name(&segment[index]);
        if !TRANSPARENT_COMMAND_PREFIXES
            .iter()
            .any(|prefix| eq_ci(name, prefix))
        {
            return index;
        }
        let name = name.to_ascii_lowercase();
        index += 1;
        while index < segment.len() {
            let token = segment[index].as_str();
            if token == "--" {
                index += 1;
                break;
            }
            if prefix_value_options(&name, token) {
                index += 2;
                continue;
            }
            if token.starts_with('-') || is_env_assignment(token) {
                index += 1;
                continue;
            }
            break;
        }
        let operands = if name == "timeout" { 1 } else { 0 };
        for _ in 0..operands {
            if index < segment.len() && !segment[index].starts_with('-') {
                index += 1;
            }
        }
    }
    index
}

fn executed_command_index(segment: &[String]) -> Option<usize> {
    let index = command_token_index(segment)?;
    let peeled = peel_transparent_prefixes(segment, index);
    (peeled < segment.len()).then_some(peeled)
}

fn contains_launchctl_submit_command(command: &str) -> bool {
    for segment in iter_command_segments(command) {
        let Some(index) = executed_command_index(&segment) else {
            continue;
        };
        if !eq_ci(executable_name(&segment[index]), "launchctl") {
            continue;
        }
        if let Some(verb) = segment.get(index + 1) {
            if matches!(verb.to_ascii_lowercase().as_str(), "submit" | "bootstrap") {
                return true;
            }
        }
    }
    false
}

fn iter_option_values(segment: &[String], start: usize, option: &str) -> Vec<String> {
    let mut values = Vec::new();
    let prefix = format!("{option}=");
    for position in start + 1..segment.len() {
        let token = &segment[position];
        if token == option {
            if let Some(next) = segment.get(position + 1) {
                values.push(next.clone());
            }
        } else if let Some(value) = token.strip_prefix(&prefix) {
            values.push(value.to_owned());
        }
    }
    values
}

// --- path handling ----------------------------------------------------------

fn hermes_home() -> Option<PathBuf> {
    if let Ok(value) = std::env::var("HERMES_HOME") {
        if !value.is_empty() {
            return Some(PathBuf::from(value));
        }
    }
    let home = std::env::var("HOME")
        .ok()
        .filter(|value| !value.is_empty())?;
    Some(PathBuf::from(home).join(".hermes"))
}

fn expand_candidate_path(candidate: &str) -> Option<PathBuf> {
    if candidate.is_empty() || candidate.contains('\0') {
        return None;
    }
    if candidate == "~" || candidate.starts_with("~/") {
        let home = std::env::var("HOME")
            .ok()
            .filter(|value| !value.is_empty())?;
        let tail = candidate.strip_prefix("~").unwrap_or(candidate);
        return Some(PathBuf::from(home).join(tail.trim_start_matches('/')));
    }
    Some(PathBuf::from(candidate))
}

fn resolve_lenient(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

fn is_cloud_placeholder_path(path: &Path) -> bool {
    let parts: Vec<&str> = path
        .components()
        .filter_map(|component| match component {
            Component::Normal(value) => value.to_str(),
            _ => None,
        })
        .collect();
    parts.windows(2).any(|window| {
        window[0] == "Library" && matches!(window[1], "Mobile Documents" | "CloudStorage")
    })
}

fn on_cloud_path(path: &Path) -> bool {
    is_cloud_placeholder_path(path) || is_cloud_placeholder_path(&resolve_lenient(path))
}

fn resolved_or_nothing(candidate: &str, cwd: Option<&Path>) -> Option<PathBuf> {
    let path = expand_candidate_path(candidate)?;
    if path.is_absolute() {
        return Some(path);
    }
    let base = match cwd {
        Some(directory) => directory.to_path_buf(),
        None => std::env::current_dir().ok()?,
    };
    Some(base.join(path))
}

fn resolve_script_path_with_home(script_path: &str, home: Option<&Path>) -> Option<PathBuf> {
    let raw = expand_candidate_path(script_path)?;
    if raw.is_absolute() {
        return Some(raw);
    }
    let home = home.map(Path::to_path_buf).or_else(hermes_home)?;
    Some(home.join("scripts").join(raw))
}

fn resolve_script_directory_with_home(script_path: &str, home: Option<&Path>) -> Option<PathBuf> {
    resolve_script_path_with_home(script_path, home)
        .and_then(|path| path.parent().map(Path::to_path_buf))
}

fn references_at(segment: &[String], index: usize, cwd: Option<&Path>) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    let Some(executable) = segment.get(index) else {
        return paths;
    };
    let name = executable_name(executable);
    if matches!(name, "." | "source") {
        if let Some(next) = segment.get(index + 1) {
            if let Some(path) = resolved_or_nothing(next, cwd) {
                paths.push(path);
            }
        }
        return paths;
    }
    if matches!(name, "sh" | "bash" | "dash" | "ksh" | "zsh") {
        let arguments = &segment[index + 1..];
        let mut arg_index = 0;
        while arg_index < arguments.len() {
            let argument = arguments[arg_index].as_str();
            if argument == "--" {
                arg_index += 1;
                break;
            }
            if matches!(argument, "-c" | "--command") {
                break;
            }
            if matches!(argument, "-O" | "+O" | "-o" | "+o") {
                arg_index += 2;
                continue;
            }
            if argument.starts_with('-') {
                arg_index += 1;
                continue;
            }
            break;
        }
        if let Some(argument) = arguments.get(arg_index) {
            if !matches!(argument.as_str(), "-c" | "--command") {
                if let Some(path) = resolved_or_nothing(argument, cwd) {
                    paths.push(path);
                }
            }
        }
        return paths;
    }
    if !executable.trim_matches('/').is_empty()
        && (executable.contains('/')
            || executable.ends_with(".sh")
            || executable.ends_with(".bash")
            || executable.ends_with(".zsh"))
    {
        if let Some(path) = resolved_or_nothing(executable, cwd) {
            paths.push(path);
        }
    }
    paths
}

fn iter_referenced_shell_scripts(command: &str, cwd: Option<&Path>) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    for segment in iter_command_segments(command) {
        let Some(index) = command_token_index(&segment) else {
            continue;
        };
        paths.extend(references_at(&segment, index, cwd));
        let peeled = peel_transparent_prefixes(&segment, index);
        if peeled != index {
            paths.extend(references_at(&segment, peeled, cwd));
        }
    }
    paths
}

fn iter_shell_command_payloads(command: &str) -> Vec<String> {
    let mut payloads = Vec::new();
    for segment in iter_command_segments(command) {
        let Some(index) = command_token_index(&segment) else {
            continue;
        };
        for option in string_command_options(executable_name(&segment[index])) {
            payloads.extend(iter_option_values(&segment, index, option));
        }
        let Some(index) = executed_command_index(&segment) else {
            continue;
        };
        if !matches!(
            executable_name(&segment[index]),
            "sh" | "bash" | "dash" | "ksh" | "zsh"
        ) {
            continue;
        }
        let arguments = &segment[index + 1..];
        for pair in arguments.windows(2) {
            if matches!(pair[0].as_str(), "-c" | "--command") {
                payloads.push(pair[1].clone());
                break;
            }
        }
    }
    payloads
}

fn heredoc_write_targets(unit: &str) -> Vec<String> {
    let Ok(tokens) = shlex_tokens(unit, ";&|()<>") else {
        return Vec::new();
    };
    let mut targets = Vec::new();
    for segment in split_segments(tokens, false) {
        let Some(index) = executed_command_index(&segment) else {
            continue;
        };
        let executable = executable_name(&segment[index]);
        if !matches!(executable, "cat" | "tee") {
            continue;
        }
        let mut operator: Option<&str> = None;
        for token in &segment[index + 1..] {
            if let Some(op) = operator {
                if matches!(op, ">" | ">>" | ">|" | "&>" | "&>>") {
                    targets.push(token.clone());
                }
                operator = None;
            } else if token.chars().all(|ch| matches!(ch, '<' | '>' | '|' | '&')) {
                operator = Some(token);
            } else if executable == "tee" && !token.starts_with('-') {
                targets.push(token.clone());
            }
        }
    }
    targets
}

fn collect_heredoc_written_scripts(
    command: &str,
    cwd: Option<&Path>,
    written: &mut Vec<(PathBuf, Vec<String>)>,
) {
    for (unit, body) in iter_heredoc_bodies(command) {
        for target in heredoc_write_targets(&unit) {
            let Some(path) = resolved_or_nothing(&target, cwd) else {
                continue;
            };
            let key = resolve_lenient(&path);
            if let Some(position) = written.iter().position(|(candidate, _)| *candidate == key) {
                let bodies = &mut written[position].1;
                if !bodies.contains(&body) {
                    bodies.push(body.clone());
                }
            } else {
                written.push((key, vec![body.clone()]));
            }
        }
    }
}

// --- bounded script reads ---------------------------------------------------

const BINARY_MAGICS: [&[u8]; 10] = [
    b"\x7fELF",
    b"\xfe\xed\xfa\xce",
    b"\xfe\xed\xfa\xcf",
    b"\xce\xfa\xed\xfe",
    b"\xcf\xfa\xed\xfe",
    b"\xca\xfe\xba\xbe",
    b"MZ",
    b"!<arch>",
    b"\x1f\x8b",
    b"PK\x03\x04",
];
const BINARY_SNIFF_BYTES: usize = 4096;
const SQLITE_HEADER: &[u8] = b"SQLite format 3\x00";

fn has_binary_magic(data: &[u8]) -> bool {
    if data.starts_with(b"#!") {
        return false;
    }
    BINARY_MAGICS.iter().any(|magic| data.starts_with(magic))
}

fn read_referenced_script(
    path: &Path,
    max_bytes: Option<usize>,
    limits: ScanLimits,
) -> (Option<String>, bool) {
    let byte_limit = max_bytes
        .map(|value| limits.max_referenced_script_bytes.min(value))
        .unwrap_or(limits.max_referenced_script_bytes);
    if on_cloud_path(path) {
        return (None, true);
    }
    let Ok(metadata) = std::fs::metadata(path) else {
        return (None, false);
    };
    if !metadata.is_file() {
        return (None, !metadata.is_dir());
    }
    let Ok(mut file) = OpenOptions::new().read(true).open(path) else {
        return (None, false);
    };
    let mut data = vec![0u8; BINARY_SNIFF_BYTES.min(byte_limit.max(1))];
    let Ok(read) = file.read(&mut data) else {
        return (None, false);
    };
    data.truncate(read);
    if has_binary_magic(&data) {
        return (None, false);
    }
    if data.starts_with(SQLITE_HEADER) {
        return (None, true);
    }
    if metadata.len() as usize > byte_limit {
        return (None, true);
    }
    let mut buffer = Vec::with_capacity(byte_limit + 1);
    buffer.extend_from_slice(&data);
    let mut chunk = [0u8; 8192];
    loop {
        let Ok(count) = file.read(&mut chunk) else {
            return (None, false);
        };
        if count == 0 {
            break;
        }
        if buffer.len() + count > byte_limit {
            return (None, true);
        }
        buffer.extend_from_slice(&chunk[..count]);
    }
    if has_binary_magic(&buffer) {
        return (None, false);
    }
    if buffer.len() > byte_limit {
        return (None, true);
    }
    let without_nul: Vec<u8> = buffer.into_iter().filter(|byte| *byte != 0).collect();
    (
        Some(String::from_utf8_lossy(&without_nul).into_owned()),
        false,
    )
}

fn sanitize_remote_script_text(
    text: Option<String>,
    max_bytes: Option<usize>,
    limits: ScanLimits,
) -> (Option<String>, bool) {
    let Some(text) = text else {
        return (None, false);
    };
    if text.is_empty() || text.contains('\0') {
        return (None, false);
    }
    let byte_limit = max_bytes
        .map(|value| limits.max_referenced_script_bytes.min(value))
        .unwrap_or(limits.max_referenced_script_bytes);
    if text.len() > byte_limit {
        return (None, true);
    }
    if text.as_bytes().len() > byte_limit {
        return (None, true);
    }
    (Some(text), false)
}

fn is_sqlite_path(path: &Path) -> bool {
    let Ok(mut file) = File::open(path) else {
        return false;
    };
    let mut header = [0u8; 16];
    matches!(file.read_exact(&mut header), Ok(())) && header == SQLITE_HEADER
}

fn unreadable_reason(path: &Path, limits: ScanLimits) -> String {
    if is_sqlite_path(path) {
        return format!(
            "`{}` is a SQLite database open in this gateway process",
            path.display()
        );
    }
    if on_cloud_path(path) {
        return format!(
            "`{}` lives on a cloud-synced path (iCloud Drive / ~/Library/CloudStorage) that \
             the guard refuses to open",
            path.display()
        );
    }
    if let Ok(metadata) = std::fs::metadata(path) {
        if !metadata.is_file() && !metadata.is_dir() {
            return format!("`{}` is not a regular file", path.display());
        }
    }
    format!(
        "`{}` is larger than the scan cap ({} bytes) or the remaining walk budget",
        path.display(),
        limits.max_referenced_script_bytes
    )
}

fn read_script_for_scanning_with_home(
    script: &str,
    home: Option<&Path>,
    limits: ScanLimits,
) -> (String, Option<String>) {
    let Some(resolved) = resolve_script_path_with_home(script, home) else {
        return (String::new(), None);
    };
    let (text, unsafe_read) = read_referenced_script(&resolved, None, limits);
    if unsafe_read {
        return (String::new(), Some(unreadable_reason(&resolved, limits)));
    }
    (text.unwrap_or_default(), None)
}

// --- literal gateway-PID kills ----------------------------------------------

const PID_SCAN_SYNTAX_PREFIXES: [&str; 10] = [
    "then", "do", "else", "elif", "if", "while", "until", "!", "{", "time",
];
const KILL_LISTING_OPTIONS: [&str; 4] = ["-l", "-L", "--list", "--table"];
const KILL_SIGNAL_VALUE_OPTIONS: [&str; 3] = ["-s", "-n", "--signal"];
const STOP_PROCESS_VALUE_PARAMS: [&str; 5] = ["-id", "-name", "-n", "-processname", "-inputobject"];
const WHATIF_SWITCHES: [&str; 4] = ["-whatif", "-wi", "-whatif:$true", "-wi:$true"];
const STOP_PROCESS_SWITCHES: [&str; 12] = [
    "-force",
    "-passthru",
    "-confirm",
    "-cf",
    "-verbose",
    "-vb",
    "-debug",
    "-db",
    "-whatif",
    "-wi",
    "-whatif:$true",
    "-wi:$true",
];
const PREVIEW_COMMANDS: [&str; 3] = ["stop-process", "spps", "kill"];
const STRING_RUNNERS: [&str; 4] = ["eval", "powershell", "pwsh", "cmd"];

fn nonlethal_signals() -> HashSet<&'static str> {
    let mut set: HashSet<&'static str> = HashSet::from(["0", "USR2"]);
    if cfg!(target_os = "macos") {
        set.insert("31");
    } else {
        set.insert("12");
    }
    set
}

fn is_nonlethal_signal(spec: &str) -> bool {
    let upper = spec.to_ascii_uppercase();
    let name = upper.strip_prefix("SIG").unwrap_or(&upper);
    nonlethal_signals().contains(name)
}

fn is_nonlethal_signal_option(argument: &str) -> bool {
    if !argument.starts_with('-') {
        return false;
    }
    let without_signal = argument.strip_prefix("--signal=").unwrap_or(argument);
    let stripped = without_signal.trim_start_matches('-');
    if is_nonlethal_signal(stripped) {
        return true;
    }
    (argument.starts_with("-s") || argument.starts_with("-n"))
        && is_nonlethal_signal(&argument[2..])
}

fn is_pid_operand(token: &str, pid: u32, group: bool) -> bool {
    let token = if token.starts_with('+') || (group && token.starts_with('-')) {
        &token[1..]
    } else {
        token
    };
    !token.is_empty()
        && token.is_ascii()
        && token.bytes().all(|byte| byte.is_ascii_digit())
        && token.trim_start_matches('0') == pid.to_string()
}

fn redirect_operator(token: &str) -> Option<usize> {
    let digits = token
        .bytes()
        .take_while(|byte| byte.is_ascii_digit())
        .count();
    let rest = &token[digits..];
    for operator in ["<<<", "<<-", "<<", "<>", ">>", ">|", "<", ">"] {
        if rest.starts_with(operator) {
            return Some(digits + operator.len());
        }
    }
    None
}

fn kill_targets_pid(args: &[String], pid: u32) -> bool {
    let mut position = 0;
    let mut signal_given = false;
    while position < args.len() {
        let argument = args[position].as_str();
        if argument == "--" {
            return args[position + 1..]
                .iter()
                .any(|token| is_pid_operand(token, pid, true));
        }
        if KILL_LISTING_OPTIONS.contains(&argument)
            || (!signal_given && is_nonlethal_signal_option(argument))
        {
            return false;
        }
        if KILL_SIGNAL_VALUE_OPTIONS.contains(&argument) {
            if is_nonlethal_signal(args.get(position + 1).map_or("", String::as_str)) {
                return false;
            }
            signal_given = true;
            position += 2;
            continue;
        }
        if is_pid_operand(argument, pid, signal_given) {
            return true;
        }
        if let Some(end) = redirect_operator(argument) {
            position += if end == argument.len() { 2 } else { 1 };
            continue;
        }
        if !argument.starts_with('-') {
            return args[position + 1..]
                .iter()
                .any(|token| is_pid_operand(token, pid, true));
        }
        signal_given = true;
        position += 1;
    }
    false
}

fn preview_words(command: &str) -> Option<Vec<(String, bool)>> {
    let mut words = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    let mut quoted = false;
    for ch in command.chars() {
        if quote.is_some() || !matches!(ch, ' ' | '\t') {
            if quote.is_none() && matches!(ch, '\'' | '"') {
                quote = Some(ch);
                quoted = true;
            } else if Some(ch) == quote {
                quote = None;
            }
            current.push(ch);
        } else if !current.is_empty() {
            words.push((std::mem::take(&mut current), quoted));
            quoted = false;
        }
    }
    if quote.is_some() {
        return None;
    }
    if !current.is_empty() {
        words.push((current, quoted));
    }
    Some(words)
}

fn whatif_disqualified(command: &str) -> bool {
    if command.contains("--")
        || find_ci(command, "powershell").is_some()
        || find_ci(command, "pwsh").is_some()
    {
        return true;
    }
    command.chars().any(|ch| {
        (ch.is_whitespace() && !matches!(ch, ' ' | '\t'))
            || matches!(
                ch,
                ';' | '|'
                    | '&'
                    | '{'
                    | '}'
                    | '('
                    | ')'
                    | '@'
                    | '$'
                    | '#'
                    | '`'
                    | ','
                    | '%'
                    | '\\'
                    | '<'
                    | '>'
            )
            || ('\u{2010}'..='\u{201f}').contains(&ch)
    })
}

fn whatif_bound(word: &str) -> bool {
    let lowered = word.to_ascii_lowercase();
    let Some(after) = lowered
        .strip_prefix("-wh")
        .or_else(|| lowered.strip_prefix("-wi"))
    else {
        return false;
    };
    if after.starts_with(':') {
        return true;
    }
    let letters = after
        .chars()
        .take_while(|ch| ch.is_ascii_lowercase())
        .count();
    letters > 0 && after[letters..].starts_with(':')
}

fn is_stop_process_whatif_preview(command: &str) -> bool {
    let Some(words) = preview_words(command) else {
        return false;
    };
    let Some((first, first_quoted)) = words.first() else {
        return false;
    };
    if *first_quoted || !PREVIEW_COMMANDS.iter().any(|verb| eq_ci(first, verb)) {
        return false;
    }
    let others: Vec<&(String, bool)> = words
        .iter()
        .filter(|(word, _)| !WHATIF_SWITCHES.iter().any(|switch| eq_ci(word, switch)))
        .collect();
    if others
        .iter()
        .any(|(word, _)| whatif_bound(word) || whatif_disqualified(word))
    {
        return false;
    }
    for (previous, current) in words.iter().zip(words.iter().skip(1)) {
        let previous = previous.0.to_ascii_lowercase();
        let after_value_param = previous.starts_with('-')
            && (previous.ends_with(':')
                || (!previous.contains(':')
                    && !STOP_PROCESS_SWITCHES.contains(&previous.as_str())));
        if !current.1
            && WHATIF_SWITCHES
                .iter()
                .any(|switch| eq_ci(&current.0, switch))
            && !after_value_param
        {
            return true;
        }
    }
    false
}

fn windows_killer_targets_pid(name: &str, args: &[String], pid: u32, whatif_preview: bool) -> bool {
    let joined = args.join(" ");
    let compact = joined
        .split(',')
        .map(|part| part.trim())
        .collect::<Vec<_>>()
        .join(",");
    let args: Vec<&str> = compact.split_whitespace().collect();
    let lowered: Vec<String> = args.iter().map(|arg| arg.to_ascii_lowercase()).collect();
    if name == "stop-process" && whatif_preview {
        return false;
    }
    if name == "taskkill" && lowered.iter().any(|arg| arg == "/s") {
        return false;
    }
    let flags: &[&str] = if name == "taskkill" {
        &["/pid", "-pid"]
    } else {
        &["-id"]
    };
    let mut values = Vec::new();
    let mut position = 0;
    while position < args.len() {
        let (flag, inline) = match lowered[position].split_once(':') {
            Some((flag, inline)) => (flag, Some(inline)),
            None => (lowered[position].as_str(), None),
        };
        if flags.contains(&flag) {
            if let Some(inline) = inline {
                values.push(inline.to_owned());
            } else if let Some(next) = args.get(position + 1) {
                values.push((*next).to_owned());
            }
        } else if name == "stop-process" && !lowered[position].starts_with('-') {
            values.push(args[position].to_owned());
        }
        if name == "stop-process" && STOP_PROCESS_VALUE_PARAMS.contains(&flag) && inline.is_none() {
            position += 1;
        }
        position += 1;
    }
    values
        .iter()
        .flat_map(|value| value.split(','))
        .any(|part| is_pid_operand(part, pid, false))
}

fn string_runner_payload(name: &str, args: &[String]) -> Option<String> {
    let flags: Option<&[&str]> = match name {
        "eval" => None,
        "powershell" | "pwsh" => Some(&["-c", "-command"]),
        "cmd" => Some(&["/c", "/k"]),
        _ => return None,
    };
    match flags {
        None => Some(args.join(" ")),
        Some(flags) => {
            for (index, argument) in args.iter().enumerate() {
                if flags.iter().any(|flag| eq_ci(argument, flag)) {
                    return Some(args[index + 1..].join(" "));
                }
            }
            None
        }
    }
}

fn substitution_bodies(command: &str) -> Vec<String> {
    let bytes = command.as_bytes();
    let mut bodies = Vec::new();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'`' {
            if let Some(end) = command[index + 1..].find('`') {
                bodies.push(command[index + 1..index + 1 + end].to_owned());
                index = index + 2 + end;
                continue;
            }
        }
        if command[index..].starts_with("$(") {
            if let Some(end) = command[index + 2..].find(')') {
                let body = &command[index + 2..index + 2 + end];
                if !body.contains('(') && !body.contains(')') {
                    bodies.push(body.to_owned());
                    index = index + 3 + end;
                    continue;
                }
            }
        }
        index += command[index..]
            .chars()
            .next()
            .map_or(1, |ch| ch.len_utf8());
    }
    bodies
}

// --- recursive walk ---------------------------------------------------------

fn targets_gateway_pid(
    command: &str,
    pid: u32,
    depth: usize,
    rescan: &mut dyn FnMut(&str) -> bool,
) -> bool {
    let whatif_preview = depth == 0 && is_stop_process_whatif_preview(command);
    let command = strip_inert_heredoc_bodies(command, true);
    for body in substitution_bodies(&command) {
        if targets_gateway_pid(&body, pid, depth + 1, &mut |_| false) {
            return true;
        }
    }
    for raw_segment in iter_command_segments(&command) {
        let mut offset = 0;
        while offset < raw_segment.len() {
            let token = raw_segment[offset].as_str();
            if PID_SCAN_SYNTAX_PREFIXES.contains(&token) {
                offset += if token == "time"
                    && raw_segment.get(offset + 1).is_some_and(|next| next == "-p")
                {
                    2
                } else {
                    1
                };
                continue;
            }
            if let Some(end) = redirect_operator(token) {
                offset += if end == token.len() { 2 } else { 1 };
                continue;
            }
            break;
        }
        let segment = &raw_segment[offset..];
        let Some(index) = executed_command_index(segment) else {
            continue;
        };
        let name = strip_exe(&executable_name(&segment[index]).to_ascii_lowercase()).to_owned();
        let name = if name == "spps" {
            "stop-process".to_owned()
        } else {
            name
        };
        let args = &segment[index + 1..];
        if name == "kill" && kill_targets_pid(args, pid) {
            return true;
        }
        if matches!(name.as_str(), "taskkill" | "stop-process")
            && windows_killer_targets_pid(&name, args, pid, whatif_preview)
        {
            return true;
        }
        if STRING_RUNNERS.contains(&name.as_str()) {
            if let Some(payload) = string_runner_payload(&name, args) {
                if !payload.is_empty() && rescan(&payload) {
                    return true;
                }
            }
        }
    }
    false
}

fn direct_lifecycle_scan(command: &str, profile: Option<&str>) -> bool {
    lifecycle_scan_with_data_exemption(command, profile)
        || contains_launchctl_submit_command(command)
}

#[allow(clippy::too_many_arguments)]
fn scan_written_bodies(
    bodies: &[String],
    cwd: Option<&Path>,
    depth: usize,
    visited: &mut HashSet<PathBuf>,
    budget: &mut ScanBudget,
    read_remote: Option<&ReadRemoteScriptFn>,
    executed: bool,
    written: &mut Vec<(PathBuf, Vec<String>)>,
    gateway_pid: Option<u32>,
    profile: Option<&str>,
    limits: ScanLimits,
) -> bool {
    let mut unique: Vec<&String> = Vec::new();
    for body in bodies {
        if !body.is_empty() && !unique.contains(&body) {
            unique.push(body);
        }
    }
    for body in &unique {
        if contains_unsafe_gateway_action(
            body,
            cwd,
            depth + 1,
            visited,
            budget,
            read_remote,
            executed,
            written,
            false,
            gateway_pid,
            profile,
            limits,
        ) {
            return true;
        }
    }
    if unique.len() > 1 {
        let joined: String = unique.iter().map(|body| body.as_str()).collect();
        if contains_unsafe_gateway_action(
            &joined,
            cwd,
            depth + 1,
            visited,
            budget,
            read_remote,
            executed,
            written,
            true,
            gateway_pid,
            profile,
            limits,
        ) {
            return true;
        }
    }
    false
}

#[allow(clippy::too_many_arguments)]
fn contains_unsafe_gateway_action(
    command: &str,
    cwd: Option<&Path>,
    depth: usize,
    visited: &mut HashSet<PathBuf>,
    budget: &mut ScanBudget,
    read_remote: Option<&ReadRemoteScriptFn>,
    executed: bool,
    written: &mut Vec<(PathBuf, Vec<String>)>,
    charge: bool,
    gateway_pid: Option<u32>,
    profile: Option<&str>,
    limits: ScanLimits,
) -> bool {
    if !budget.charge_text(command, !charge) {
        let _ = budget_exhausted(budget, "text", depth);
        return executed;
    }
    collect_heredoc_written_scripts(command, cwd, written);

    let mut pid_hit = false;
    if let Some(pid) = gateway_pid {
        if executed {
            let mut rescan = |text: &str| {
                contains_unsafe_gateway_action(
                    text,
                    cwd,
                    depth + 1,
                    visited,
                    budget,
                    read_remote,
                    true,
                    written,
                    true,
                    gateway_pid,
                    profile,
                    limits,
                )
            };
            pid_hit = targets_gateway_pid(command, pid, depth, &mut rescan);
        }
    }
    if direct_lifecycle_scan(command, profile) || pid_hit {
        return true;
    }
    if depth >= limits.max_depth {
        return executed;
    }

    // The walk uses the lenient masked view so a path mentioned only inside an
    // inert heredoc body is still READ, but a scan failure there is not a block.
    let walk_command = strip_inert_heredoc_bodies(command, true);
    for payload in iter_shell_command_payloads(&walk_command) {
        if contains_unsafe_gateway_action(
            &payload,
            cwd,
            depth + 1,
            visited,
            budget,
            read_remote,
            executed,
            written,
            true,
            gateway_pid,
            profile,
            limits,
        ) {
            return true;
        }
    }

    let mut candidates: Vec<(PathBuf, bool)> = iter_referenced_shell_scripts(&walk_command, cwd)
        .into_iter()
        .map(|path| (path, executed))
        .collect();
    if walk_command != command {
        candidates.extend(
            iter_referenced_shell_scripts(command, cwd)
                .into_iter()
                .map(|path| (path, false)),
        );
    }

    for (path, candidate_executed) in candidates {
        let key = resolve_lenient(&path);
        if let Some(position) = written.iter().position(|(candidate, _)| *candidate == key) {
            let bodies = std::mem::take(&mut written[position].1);
            if scan_written_bodies(
                &bodies,
                cwd,
                depth,
                visited,
                budget,
                read_remote,
                candidate_executed,
                written,
                gateway_pid,
                profile,
                limits,
            ) {
                return true;
            }
        }
        if on_cloud_path(&path) {
            if candidate_executed {
                let reason = format!(
                    "`{}` lives on a cloud-synced path (iCloud Drive / ~/Library/CloudStorage) \
                     that the guard refuses to open",
                    path.display()
                );
                return refuse_unreadable(budget, &path, reason);
            }
            continue;
        }
        if visited.contains(&key) {
            continue;
        }
        if !budget.charge_path() {
            if candidate_executed {
                return budget_exhausted(budget, "paths", depth);
            }
            break;
        }
        visited.insert(key.clone());
        let (mut text, unsafe_read) =
            read_referenced_script(&path, Some(budget.bytes_remaining), limits);
        if unsafe_read {
            if candidate_executed {
                let reason = unreadable_reason(&path, limits);
                return refuse_unreadable(budget, &path, reason);
            }
            continue;
        }
        if text.is_none() {
            if let Some(reader) = read_remote {
                if !budget.charge_remote_read() {
                    if candidate_executed {
                        return budget_exhausted(budget, "remote reads", depth);
                    }
                    break;
                }
                let sanitized = sanitize_remote_script_text(
                    reader(&path.to_string_lossy()),
                    Some(budget.bytes_remaining),
                    limits,
                );
                if sanitized.1 {
                    if candidate_executed {
                        let reason = format!(
                            "`{}` read from the backend exceeds the scan cap ({} bytes) or the \
                             remaining walk budget",
                            path.display(),
                            limits.max_referenced_script_bytes
                        );
                        return refuse_unreadable(budget, &path, reason);
                    }
                    continue;
                }
                text = sanitized.0;
            }
        }
        let Some(text) = text.filter(|value| !value.is_empty()) else {
            continue;
        };
        let child_cwd = key.parent().or(cwd).map(Path::to_path_buf);
        if contains_unsafe_gateway_action(
            &text,
            child_cwd.as_deref(),
            depth + 1,
            visited,
            budget,
            read_remote,
            candidate_executed,
            written,
            true,
            gateway_pid,
            profile,
            limits,
        ) {
            return true;
        }
    }
    false
}

// --- public contract --------------------------------------------------------

/// Whether *text* contains a command-shaped gateway lifecycle operation.
pub fn contains_gateway_lifecycle_command(text: &str, profile: Option<&str>) -> bool {
    if text.is_empty() {
        return false;
    }
    let stripped = strip_inert_heredoc_bodies(text, false);
    let normalized = normalize_continuations(&stripped);
    if contains_gateway_pattern(&normalized) {
        return true;
    }
    if contains_profile_flag_lifecycle(&normalized, profile) {
        return true;
    }
    for segment in iter_command_segments(&normalized) {
        let joined = segment.join(" ");
        if contains_gateway_pattern(&joined) {
            return true;
        }
        let stripped = joined.replace('[', " ").replace(']', " ").replace(',', " ");
        if stripped != joined && contains_gateway_pattern(&stripped) {
            return true;
        }
    }
    contains_launchctl_gateway_lifecycle(&normalized) || contains_host_interpreter_kill(&normalized)
}

/// The command-shaped span the direct scan keyed on, for rejection text.
pub fn first_gateway_lifecycle_match(text: &str) -> Option<String> {
    if text.is_empty() {
        return None;
    }
    let normalized = normalize_continuations(&strip_inert_heredoc_bodies(text, false));
    if let Some(found) = match_gateway_pattern(&normalized) {
        return Some(found);
    }
    for segment in iter_command_segments(&normalized) {
        let joined = segment.join(" ");
        for candidate in [
            joined.clone(),
            joined.replace('[', " ").replace(']', " ").replace(',', " "),
        ] {
            if let Some(found) = match_gateway_pattern(&candidate) {
                return Some(found);
            }
        }
    }
    None
}

/// `(unsafe, refusal)` for a command and its bounded referenced-script walk.
/// `refusal` names a non-lifecycle reason the walk failed closed, if any.
pub fn scan_gateway_lifecycle_with_limits(
    command: &str,
    cwd: Option<&Path>,
    read_remote: Option<&ReadRemoteScriptFn>,
    gateway_pid: Option<u32>,
    profile: Option<&str>,
    limits: ScanLimits,
) -> (bool, Option<String>) {
    let mut budget = ScanBudget::new(limits);
    let verdict = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        contains_unsafe_gateway_action(
            command,
            cwd,
            0,
            &mut HashSet::new(),
            &mut budget,
            read_remote,
            true,
            &mut Vec::new(),
            true,
            gateway_pid,
            profile,
            limits,
        )
    }));
    let unsafe_verdict = match verdict {
        Ok(value) => value,
        Err(_) => {
            log::warn!("lifecycle guard walk failed; falling back to the direct-scan verdict");
            let profile_name = profile.map(ToOwned::to_owned).or_else(current_profile_name);
            lifecycle_scan_with_data_exemption(command, profile_name.as_deref())
                || contains_launchctl_submit_command(command)
                || contains_profile_flag_lifecycle(command, profile_name.as_deref())
                || gateway_pid
                    .is_some_and(|pid| targets_gateway_pid(command, pid, 0, &mut |_| false))
        }
    };
    let refusal = if unsafe_verdict {
        budget.refusal.take()
    } else {
        None
    };
    (unsafe_verdict, refusal)
}

/// `scan_gateway_lifecycle` with the production work limits.
pub fn scan_gateway_lifecycle(
    command: &str,
    cwd: Option<&Path>,
    read_remote: Option<&ReadRemoteScriptFn>,
    gateway_pid: Option<u32>,
    profile: Option<&str>,
) -> (bool, Option<String>) {
    scan_gateway_lifecycle_with_limits(
        command,
        cwd,
        read_remote,
        gateway_pid,
        profile,
        ScanLimits::default(),
    )
}

/// Detect lifecycle/submit commands, including bounded nested scripts.
pub fn contains_gateway_lifecycle_command_or_referenced_script(
    command: &str,
    cwd: Option<&Path>,
    read_remote: Option<&ReadRemoteScriptFn>,
    profile: Option<&str>,
) -> bool {
    scan_gateway_lifecycle(command, cwd, read_remote, None, profile).0
}

/// Whether *text* fits a fresh scan budget. `false` is not a verdict: callers
/// must still run the full guard (`lifecycle_scan_root_within_budget` upstream).
pub fn lifecycle_scan_root_within_budget(text: &str) -> bool {
    ScanBudget::new(ScanLimits::default()).charge_text(text, false)
}

/// Raise `GatewayLifecycleBlocked` if the prompt or cron script contains a
/// gateway-lifecycle command. *hermes_home* is the profile home that owns
/// `<home>/scripts/`; *profile* is the profile executing the guard.
pub fn check_gateway_lifecycle(
    prompt: Option<&str>,
    script: Option<&str>,
    hermes_home: Option<&Path>,
    profile: Option<&str>,
) -> Result<(), GatewayLifecycleBlocked> {
    check_gateway_lifecycle_with_limits(prompt, script, hermes_home, profile, ScanLimits::default())
}

/// `check_gateway_lifecycle` with explicit scan limits.
pub fn check_gateway_lifecycle_with_limits(
    prompt: Option<&str>,
    script: Option<&str>,
    hermes_home: Option<&Path>,
    profile: Option<&str>,
    limits: ScanLimits,
) -> Result<(), GatewayLifecycleBlocked> {
    let mut combined = prompt.unwrap_or("").to_owned();
    let mut python_script = false;
    let mut refusal = None;

    if let Some(script) = script {
        let fallback_home = self::hermes_home();
        let resolved = if Path::new(script).is_absolute() {
            Some(PathBuf::from(script))
        } else {
            hermes_home
                .or_else(|| fallback_home.as_deref())
                .map(|home| home.join("scripts").join(script))
        };
        if let Some(path) = resolved.as_ref() {
            if on_cloud_path(path) {
                return Err(GatewayLifecycleBlocked(CLOUD_SCRIPT_MESSAGE.to_owned()));
            }
            python_script = path.extension().and_then(|ext| ext.to_str()) == Some("py");
        }
        let (text, script_refusal) =
            read_script_for_scanning_with_home(script, hermes_home, limits);
        refusal = script_refusal;
        if !text.is_empty() {
            combined.push('\n');
            combined.push_str(&text);
        }
    }

    let unsafe_verdict = if refusal.is_some() {
        true
    } else if python_script {
        let mut budget = ScanBudget::new(limits);
        if !budget.charge_text(&combined, false) {
            budget_exhausted(&mut budget, "text", 0);
            refusal = budget.refusal.take();
            true
        } else {
            lifecycle_scan_with_data_exemption(&combined, profile)
        }
    } else {
        let cwd = script.and_then(|value| resolve_script_directory_with_home(value, hermes_home));
        let (value, scan_refusal) = scan_gateway_lifecycle_with_limits(
            &combined,
            cwd.as_deref(),
            None,
            None,
            profile,
            limits,
        );
        refusal = scan_refusal;
        value
    };

    if unsafe_verdict {
        if let Some(reason) = refusal {
            return Err(GatewayLifecycleBlocked(
                SCAN_FAILURE_MESSAGE.replace("{reason}", &reason),
            ));
        }
        return Err(GatewayLifecycleBlocked(GENERIC_BLOCK_MESSAGE.to_owned()));
    }
    Ok(())
}
