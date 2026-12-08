//! Sudo plumbing for the terminal tool: quote-aware shell scan plus the
//! real-sudo and compound-background rewrites.
//!
//! PARITY: `tools/terminal_tool_sudo.py` @ a6d60ed is a 34-line generated shim
//! that forwards to `terminal_backends/sudo.py` (569 lines). This module ports
//! the shim target's pure core: env-assignment detection, the shell scanner,
//! the real-sudo rewrite and counter, the compound-background rewrite, the
//! wrong-password detector, the headless-failure tip, the piped-password
//! origin, and an explicit-scope password cache.
//!
//! DOCUMENTED DIVERGENCES (same names as in module docs):
//! - Scope resolution (`_current_session_key`, the sudo-password callback
//!   identity, thread identity) lives in `tools/terminal_tool`, which is not
//!   ported here. Callers pass the resolved scope string explicitly; the cache
//!   stores exactly what it is given.
//! - Secret handling (`agent.secret_scope.get_secret`, `HERMES_HOME` publish
//!   via `_register_piped_sudo_password`) belongs to the secret-scope lane.
//!   [`sudo_password_origin`] computes the same `sudo-password:<sha256[:16]>`
//!   origin string; publishing it stays with the caller.
//! - Interaction (`_prompt_for_sudo_password`, `/dev/tty`, `human_wait`,
//!   approval hooks) belongs to the approval/terminal lanes. Use
//!   [`transform_sudo_command_with_password`] with the already-resolved
//!   password (configured, cached, or prompted by the caller).
//! - Backend seams (`sudo_nopasswd_check`, `askpass_supported`, the
//!   `sudo_askpass` prologue, `SUDO_ASKPASS_TIMEOUT_TOKEN`,
//!   `has_own_stdin_or_askpass`, `sudo_command_words`,
//!   `has_background_sudo`) belong to `BaseEnvironment` /
//!   `terminal_backends/sudo_askpass.py`. The `askpass` rewrite below emits the
//!   same prefix/suffix words those helpers define; the prologue itself is not
//!   built here.

use std::collections::HashMap;
use std::fmt;
use std::sync::OnceLock;

use once_cell::sync::Lazy;
use parking_lot::Mutex;
use regex::Regex;
use sha2::{Digest, Sha256};

/// Upstream `SUDO_ASKPASS_PREFIX` / `SUDO_ASKPASS_SUFFIX` (canonical values
/// live in `terminal_backends/sudo_askpass.py`; copied so the askpass rewrite
/// emits the exact words the prologue defines).
pub const SUDO_ASKPASS_PREFIX: &str = "SUDO_ASKPASS=\"$__hermes_sudo_dir/a\" ";
pub const SUDO_ASKPASS_SUFFIX: &str = " \"${__hermes_sudo_o[@]}\"";

/// Headless sudo failures that earn a `SUDO_PASSWORD` tip.
pub const SUDO_HEADLESS_FAILURES: [&str; 3] = [
    "sudo: a password is required",
    "sudo: no tty present",
    "sudo: a terminal is required",
];

/// Cheap cue pre-filter for the diagnostic matcher.
pub const SUDO_DIAGNOSTIC_CUES: [&str; 3] = ["sudo", "sorry", "authentication"];

static WRONG_PASSWORD_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(
        r"(?im)^[ \t]*(?:\[sudo[^\]\n]*\][^\n]*?:[ \t]*)?(?:sudo(?:-rs)?:[ \t]*(?:(?:maximum[ \t]+)?\d+[ \t]+)?(?:incorrect (?:password|authentication) attempts?|authentication failed)|(?:sudo(?:-rs)?:[ \t]*)?(?:sorry|authentication failed), try again)",
    )
    .expect("sudo wrong-password regex")
});

fn cache() -> &'static Mutex<HashMap<String, String>> {
    static CACHE: OnceLock<Mutex<HashMap<String, String>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Clear all cached sudo passwords (tests / process teardown).
pub fn reset_cached_sudo_passwords() {
    cache().lock().clear();
}

/// Cached sudo password for an explicitly resolved scope, or "".
pub fn cached_sudo_password_for_scope(scope: &str) -> String {
    cache().lock().get(scope).cloned().unwrap_or_default()
}

/// Persist a sudo password for a scope ("" drops the entry).
pub fn set_cached_sudo_password_for_scope(scope: &str, password: &str) {
    let mut guard = cache().lock();
    if password.is_empty() {
        guard.remove(scope);
    } else {
        guard.insert(scope.to_string(), password.to_string());
    }
}

/// Upstream `_register_piped_sudo_password` origin: `sudo-password:` plus the
/// first 16 hex chars of the SHA-256 of the password. Short typed passwords
/// keep their own origin and never lower the vault-value floor; callers
/// publish the value, this only names it.
pub fn sudo_password_origin(password: &str) -> String {
    let digest = Sha256::digest(password.as_bytes());
    let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    format!("sudo-password:{}", &hex[..16])
}

/// True when `token` is a leading shell environment assignment (`NAME=value`).
pub fn looks_like_env_assignment(token: &str) -> bool {
    let Some(eq) = token.find('=') else {
        return false;
    };
    if eq == 0 {
        return false;
    }
    let (name, _) = token.split_at(eq);
    let mut chars = name.chars();
    match chars.next() {
        Some(c) if c.is_ascii_alphabetic() || c == '_' => {}
        _ => return false,
    }
    if !chars.all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return false;
    }
    true
}

/// One scanned shell unit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShellKind {
    Ws,
    Comment,
    Op,
    Word,
    Escape,
    Skip,
}

/// `(kind, char-index start, char-index end, at_command_start)`; tiles input.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShellEvent {
    pub kind: ShellKind,
    pub start: usize,
    pub end: usize,
    pub at_start: bool,
}

fn read_shell_token(chars: &[char], start: usize) -> usize {
    let n = chars.len();
    let mut i = start;
    while i < n {
        let c = chars[i];
        if c == '\'' {
            i += 1;
            while i < n && chars[i] != '\'' {
                i += 1;
            }
            if i < n {
                i += 1; // closing quote (unterminated ok: stays open to end)
            }
        } else if c == '"' {
            i += 1;
            while i < n && chars[i] != '"' {
                if chars[i] == '\\' && i + 1 < n {
                    i += 2;
                } else {
                    i += 1;
                }
            }
            if i < n {
                i += 1;
            }
        } else if c == '\\' {
            i += if i + 1 < n { 2 } else { 1 };
        } else if c.is_whitespace() || matches!(c, ';' | '|' | '&' | '(' | ')') {
            break;
        } else {
            i += 1;
        }
    }
    i
}

/// Quote-aware shell scan shared by both rewriters. Char indices, not bytes.
pub fn scan_shell(command: &str, background: bool) -> Vec<ShellEvent> {
    let chars: Vec<char> = command.chars().collect();
    let n = chars.len();
    let mut out = Vec::new();
    let mut i = 0;
    let mut at_start = true;
    let mut parens: i64 = 0;
    let mut braces: i64 = 0;
    while i < n {
        let ch = chars[i];
        let grouped = parens != 0 || braces != 0;
        let was_start = at_start;
        if ch.is_whitespace() {
            let kind = if grouped {
                ShellKind::Skip
            } else {
                ShellKind::Ws
            };
            at_start = at_start || ch == '\n';
            out.push(ShellEvent {
                kind,
                start: i,
                end: i + 1,
                at_start: was_start,
            });
            i += 1;
        } else if ch == '#' {
            let mut end = i;
            while end < n && chars[end] != '\n' {
                end += 1;
            }
            out.push(ShellEvent {
                kind: ShellKind::Comment,
                start: i,
                end,
                at_start: was_start,
            });
            i = end;
        } else if background && ch == '\\' && i + 1 < n {
            out.push(ShellEvent {
                kind: ShellKind::Escape,
                start: i,
                end: i + 2,
                at_start: was_start,
            });
            i += 2;
        } else if background && (ch == '\'' || ch == '"') {
            let end = read_shell_token(&chars, i);
            out.push(ShellEvent {
                kind: ShellKind::Word,
                start: i,
                end,
                at_start: was_start,
            });
            i = end;
        } else if background
            && (ch == '('
                || ch == ')'
                || (ch == '{' && i + 1 < n && chars[i + 1].is_whitespace())
                || (ch == '}' && braces != 0))
        {
            parens = (parens + i64::from(ch == '(') - i64::from(ch == ')')).max(0);
            braces += i64::from(ch == '{') - i64::from(ch == '}');
            out.push(ShellEvent {
                kind: ShellKind::Op,
                start: i,
                end: i + 1,
                at_start: was_start,
            });
            i += 1;
        } else if background && grouped {
            out.push(ShellEvent {
                kind: ShellKind::Skip,
                start: i,
                end: i + 1,
                at_start: was_start,
            });
            i += 1;
        } else {
            let two: Option<&str> = if background {
                if i + 1 < n {
                    match (ch, chars[i + 1]) {
                        ('&', '&') => Some("&&"),
                        ('|', '|') => Some("||"),
                        ('&', '>') => Some("&>"),
                        _ => None,
                    }
                } else {
                    None
                }
            } else if i + 1 < n {
                match (ch, chars[i + 1]) {
                    ('&', '&') => Some("&&"),
                    ('|', '|') => Some("||"),
                    (';', ';') => Some(";;"),
                    _ => None,
                }
            } else {
                None
            };
            if two.is_some() {
                out.push(ShellEvent {
                    kind: ShellKind::Op,
                    start: i,
                    end: i + 2,
                    at_start: was_start,
                });
                at_start = true;
                i += 2;
            } else if matches!(ch, ';' | '|' | '&' | '(' | ')') {
                at_start = ch != ')';
                out.push(ShellEvent {
                    kind: ShellKind::Op,
                    start: i,
                    end: i + 1,
                    at_start: was_start,
                });
                i += 1;
            } else {
                let end = read_shell_token(&chars, i);
                let token: String = chars[i..end].iter().collect();
                let is_env = looks_like_env_assignment(&token);
                at_start = at_start && is_env;
                out.push(ShellEvent {
                    kind: ShellKind::Word,
                    start: i,
                    end,
                    at_start: was_start,
                });
                i = end;
            }
        }
    }
    out
}

/// Minimal POSIX `shlex.split` for the single-word check: `None` on
/// unterminated quotes or anything but exactly one word.
fn shlex_single_word(text: &str) -> Option<String> {
    let chars: Vec<char> = text.chars().collect();
    let n = chars.len();
    let mut words: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut has_word = false;
    let mut i = 0;
    let mut in_single = false;
    let mut in_double = false;
    while i < n {
        let c = chars[i];
        if in_single {
            if c == '\'' {
                in_single = false;
                i += 1;
            } else {
                cur.push(c);
                i += 1;
            }
        } else if in_double {
            if c == '"' {
                in_double = false;
                i += 1;
            } else if c == '\\' && i + 1 < n {
                cur.push(chars[i + 1]);
                has_word = true;
                i += 2;
            } else {
                cur.push(c);
                i += 1;
            }
        } else if c.is_whitespace() {
            if has_word {
                words.push(std::mem::take(&mut cur));
                has_word = false;
            }
            i += 1;
        } else if c == '\'' {
            in_single = true;
            has_word = true;
            i += 1;
        } else if c == '"' {
            in_double = true;
            has_word = true;
            i += 1;
        } else if c == '\\' && i + 1 < n {
            cur.push(chars[i + 1]);
            has_word = true;
            i += 2;
        } else {
            cur.push(c);
            has_word = true;
            i += 1;
        }
    }
    if in_single || in_double {
        return None;
    }
    if has_word {
        words.push(cur);
    }
    if words.len() == 1 {
        words.into_iter().next()
    } else {
        None
    }
}

fn has_shell_expansion(text: &str) -> bool {
    text.chars()
        .any(|c| matches!(c, '$' | '`' | '*' | '?' | '[' | ']' | '~' | '<' | '>' | '{' | '}'))
}

const VALUE_OPTIONS: [&str; 6] = ["-u", "--unset", "-C", "--chdir", "-a", "--argv0"];
const FLAG_OPTIONS: [&str; 6] = [
    "-i",
    "--ignore-environment",
    "-0",
    "--null",
    "-v",
    "--debug",
];

/// Rewrite literal sudo words, preserving spelling. Returns the rewritten
/// command and the counted sudo invocations. `askpass` emits the askpass
/// prefix/suffix words instead of ` -S -p ''`.
pub fn rewrite_real_sudo_invocations(command: &str, askpass: bool) -> (String, usize) {
    let chars: Vec<char> = command.chars().collect();
    let events = scan_shell(command, false);
    let mut out = String::new();
    let mut sudo_count = 0;
    let mut in_env = false;
    let mut env_operand = false;
    let mut env_options = false;
    for ev in events {
        let text: String = chars[ev.start..ev.end].iter().collect();
        if ev.kind == ShellKind::Op
            || (ev.kind == ShellKind::Ws && text == "\n")
        {
            in_env = false;
            env_operand = false;
            env_options = false;
        }
        let mut rewritten = text.clone();
        let mut counted = false;
        if ev.kind == ShellKind::Word && (ev.at_start || in_env) {
            match shlex_single_word(&text) {
                None => {
                    in_env = false;
                }
                Some(word) => {
                    if word.is_empty() || has_shell_expansion(&text) {
                        in_env = false;
                    } else if in_env {
                        if env_operand {
                            env_operand = false;
                        } else if env_options && (word == "-" || word == "--") {
                            env_options = false;
                        } else if env_options && VALUE_OPTIONS.contains(&word.as_str()) {
                            env_operand = true;
                        } else if env_options
                            && (FLAG_OPTIONS.contains(&word.as_str())
                                || VALUE_OPTIONS
                                    .iter()
                                    .filter(|o| o.starts_with("--"))
                                    .any(|o| word.starts_with(&format!("{o}=")))
                                || [("-u", 2), ("-C", 2), ("-a", 2)].iter().any(
                                    |(o, len)| word.starts_with(o) && word.len() > *len,
                                ))
                        {
                            // an env flag/option word: stay in env mode
                        } else if env_options && word.starts_with('-') {
                            in_env = false;
                        } else if looks_like_env_assignment(&word) {
                            env_options = false;
                        } else {
                            let executable =
                                word.rsplit('/').next().unwrap_or_default().to_string();
                            in_env = false;
                            env_options = false;
                            env_operand = false;
                            if executable == "sudo" {
                                if askpass {
                                    rewritten = format!(
                                        "{SUDO_ASKPASS_PREFIX}{text}{SUDO_ASKPASS_SUFFIX}"
                                    );
                                } else {
                                    rewritten = format!("{text} -S -p ''");
                                }
                                counted = true;
                            } else if executable == "env" {
                                in_env = true;
                                env_options = true;
                            }
                        }
                    } else if looks_like_env_assignment(&text) {
                        // leading assignment before any command word: skip
                    } else {
                        let executable = word.rsplit('/').next().unwrap_or(&word);
                        in_env = executable == "env";
                        env_options = in_env;
                        if executable == "sudo" {
                            if askpass {
                                rewritten = format!(
                                    "{SUDO_ASKPASS_PREFIX}{text}{SUDO_ASKPASS_SUFFIX}"
                                );
                            } else {
                                rewritten = format!("{text} -S -p ''");
                            }
                            counted = true;
                        }
                    }
                }
            }
        }
        out.push_str(&rewritten);
        if counted {
            sudo_count += 1;
        }
    }
    (out, sudo_count)
}

/// How many real sudo command words appear in `command`.
pub fn count_real_sudo_invocations(command: &str) -> usize {
    rewrite_real_sudo_invocations(command, false).1
}

/// Wrap `A && B &` (or `A || B &`) as `A && { B & }` at depth 0 so bash does
/// not fork a subshell that waits on B. Redirects, quotes, comments and
/// `(...)`/`{ ... }` bodies never count as the backgrounding `&`; idempotent.
pub fn rewrite_compound_background(command: &str) -> String {
    let chars: Vec<char> = command.chars().collect();
    let events = scan_shell(command, true);
    let mut chain_end: Option<usize> = None;
    let mut rewrites: Vec<(usize, usize)> = Vec::new();
    for ev in events {
        let text: String = chars[ev.start..ev.end].iter().collect();
        if ev.kind == ShellKind::Op && (text == "&&" || text == "||") {
            chain_end = Some(ev.end);
        } else if (ev.kind == ShellKind::Ws && text == "\n")
            || (ev.kind == ShellKind::Op && [";", "|", "}"].contains(&text.as_str()))
        {
            chain_end = None;
        } else if ev.kind == ShellKind::Op && text == "&" {
            let mut j = ev.start;
            let mut is_redirect = false;
            while j > 0 {
                j -= 1;
                if chars[j].is_whitespace() {
                    continue;
                }
                is_redirect = matches!(chars[j], '<' | '>');
                break;
            }
            if ev.start == 0 {
                chain_end = None;
                continue;
            }
            if is_redirect {
                continue;
            }
            if let Some(end) = chain_end {
                rewrites.push((end, ev.start));
            }
            chain_end = None;
        }
    }
    let mut result: Vec<char> = chars;
    for (chain_end, amp_pos) in rewrites.into_iter().rev() {
        let mut insert_pos = chain_end;
        while insert_pos < amp_pos && result[insert_pos].is_whitespace() {
            insert_pos += 1;
        }
        let suffix: String = result[amp_pos + 1..].iter().collect();
        let tail = suffix.trim_start_matches([' ', '\t']);
        let needs_separator = !tail.is_empty()
            && (!";\n&|)}".contains(tail.chars().next().unwrap_or(';'))
                || tail.starts_with("&>"));
        let separator = if needs_separator { " ;" } else { "" };
        let mut next: Vec<char> = Vec::with_capacity(result.len() + 4);
        next.extend_from_slice(&result[..insert_pos]);
        next.extend("{ ".chars());
        next.extend_from_slice(&result[insert_pos..amp_pos]);
        next.extend("& }".chars());
        next.extend(separator.chars());
        next.extend_from_slice(&result[amp_pos + 1..]);
        result = next;
    }
    result.iter().collect()
}

/// True when sudo rejected a piped password.
pub fn sudo_wrong_password_failure(output: &str) -> bool {
    if output.is_empty() {
        return false;
    }
    WRONG_PASSWORD_RE.is_match(output)
}

/// Drop a scope-cached sudo password after sudo rejects it. Env-configured
/// passwords are never cache entries, so `env_has_password` vetoes. Returns
/// whether the entry was dropped.
pub fn invalidate_cached_sudo_for_scope(
    command: &str,
    output: &str,
    scope: &str,
    env_has_password: bool,
) -> bool {
    if env_has_password
        || !sudo_wrong_password_failure(output)
        || count_real_sudo_invocations(command) == 0
        || cached_sudo_password_for_scope(scope).is_empty()
    {
        return false;
    }
    set_cached_sudo_password_for_scope(scope, "");
    true
}

/// Append the headless `SUDO_PASSWORD` tip when a sudo failure is shown with
/// no user to prompt. Pure: callers pass the already-resolved gateway and
/// no-user verdicts plus the display home.
pub fn handle_sudo_failure(
    output: &str,
    is_gateway: bool,
    no_user: bool,
    display_home: &str,
) -> String {
    if !(is_gateway || no_user)
        || !SUDO_HEADLESS_FAILURES
            .iter()
            .any(|f| output.contains(f))
    {
        return output.to_string();
    }
    if no_user {
        return format!(
            "{output}\n\n💡 Tip: This session cannot prompt for a sudo password. Add SUDO_PASSWORD to {display_home}/.env on the agent machine, or run the command without sudo."
        );
    }
    format!("{output}\n\n💡 Tip: To enable sudo over messaging, add SUDO_PASSWORD to {display_home}/.env on the agent machine.")
}

/// True when text looks like sudo's own diagnostic line (headless failure or
/// wrong-password rejection). Masking pre-filter; callers check cues first.
pub fn is_sudo_diagnostic(text: &str) -> bool {
    let lower = text.to_lowercase();
    if !SUDO_DIAGNOSTIC_CUES
        .iter()
        .any(|cue| lower.contains(cue))
    {
        return false;
    }
    SUDO_HEADLESS_FAILURES
        .iter()
        .any(|f| lower.contains(&f.to_lowercase()))
        || sudo_wrong_password_failure(text)
}

/// Pure core of `_transform_sudo_command` once the password is resolved:
/// with `Some(password)` ("" counts as explicit empty) every counted sudo
/// gets ` -S -p ''` and one password line per invocation for stdin; with
/// `None` the command returns unchanged so sudo fails gracefully. The
/// secret lookup, NOPASSWD probe, interactive prompt, and askpass prologue
/// stay with their lanes (see module docs).
pub fn transform_sudo_command_with_password(
    command: Option<&str>,
    password: Option<&str>,
) -> (Option<String>, Option<String>) {
    let Some(cmd) = command else {
        return (None, None);
    };
    let (transformed, sudo_count) = rewrite_real_sudo_invocations(cmd, false);
    if sudo_count == 0 {
        return (Some(cmd.to_string()), None);
    }
    match password {
        Some(pw) => {
            let lines = pw.to_string() + "\n";
            (Some(transformed), Some(lines.repeat(sudo_count)))
        }
        None => (Some(cmd.to_string()), None),
    }
}

/// Upstream `str` shape for sudo cache errors is the message itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SudoError {
    message: String,
}

impl SudoError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }

    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for SudoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for SudoError {}
