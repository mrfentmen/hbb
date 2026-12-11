//! The sudo stdin guard: refuse commands that make sudo read its password from stdin.
//!
//! PARITY: approval/detection/sudo_stdin.py @ a6d60ed (186 LOC).
//!
//! With no `SUDO_PASSWORD` configured, a command that makes sudo read its
//! password from stdin (`-S` / `--stdin`) is the model piping a guessed
//! password, so it is refused on every approval mode. With `SUDO_PASSWORD`
//! set for the bound profile, `_transform_sudo_command` adds `-S` itself and
//! the guard stays off.
//!
//! Detection reuses the hardline floor's command-position machinery (wrapper
//! peeling, carried `sh -c` / `env -S` / `su -c` payloads, subshells and
//! compound commands), then parses sudo's own option grammar at each
//! `sudo` / `sudoedit` word: getopt bundles (`-ES` is `-E -S`, `-uS` is
//! `-u S`), operand-taking options, unambiguous long-option prefixes
//! (`--st` is `--stdin`), interspersed `VAR=value` words and redirections
//! between options.
//!
//! DOCUMENTED DIVERGENCES (same names as in sibling modules):
//! - `agent.secret_scope.get_secret` (profile scope, fail-closed multiplex
//!   `UnscopedSecretError`) degrades to a plain `SUDO_PASSWORD` env presence
//!   read, the upstream behavior outside a multiplexed gateway turn. There is
//!   no multiplexer inside hermes-tools, so presence (even empty) counts as
//!   configured, exactly like upstream's `is not None` check.
//! - `approval.detection.parser_budget` (scan budget, memoization,
//!   `_command_parser_limit_exceeded`, the fallback regex) has no equivalent:
//!   this scan is linear over the command with a bounded carrier depth, so it
//!   always runs to completion and never emits the parser-limit description.
//! - The full hardline variant projection (normalization, ANSI-C expansion,
//!   home folding, `$IFS` folding, heredoc masking) is narrowed to quote and
//!   backslash deobfuscation plus case-insensitive `sudo` spelling. Any `$`,
//!   backtick, or `{` still forces the full walk, so computed spellings fail
//!   toward inspection, and `)` splitting subsumes `_case_bodies_marked`.
//! - Heredoc bodies are scanned as code (fail-closed) rather than masked.
//! - The shell scanner and the sudo/wrapper option tables that upstream
//!   imports from `patterns` / `wrappers` live here as private code so this
//!   module is self-contained; no other lane's module is touched.

use std::env;

/// Upstream `SUDO_STDIN_DESCRIPTION`.
pub const SUDO_STDIN_DESCRIPTION: &str = "sudo password guessing via stdin (sudo -S/--stdin)";

/// Maximum carrier recursion (`sh -c`, `env -S`, `su -c` payloads).
const MAX_CARRIER_DEPTH: u8 = 3;

// ── sudo option grammar (from approval/detection/wrappers.py) ───────────────

const SUDO_STR_OPTIONS: &[&str] = &[
    "-u",
    "-g",
    "-h",
    "-p",
    "-U",
    "-D",
    "-R",
    "-T",
    "-a",
    "-c",
    "-r",
    "-t",
    "--user",
    "--group",
    "--host",
    "--prompt",
    "--chdir",
    "--auth-type",
    "--login-class",
    "--role",
    "--type",
    "--chroot",
    "--command-timeout",
    "--other-user",
];
const SUDO_NUM_OPTIONS: &[&str] = &["-C", "--close-from"];
const SUDO_QUERY_OPTIONS: &[&str] = &[
    "-l",
    "--list",
    "-v",
    "--validate",
    "-K",
    "--remove-timestamp",
];
const SUDO_LONG_FLAGS: &[&str] = &[
    "--askpass",
    "--background",
    "--bell",
    "--preserve-env",
    "--edit",
    "--set-home",
    "--help",
    "--login",
    "--reset-timestamp",
    "--non-interactive",
    "--stdin",
    "--shell",
    "--version",
];

const DOAS_STR_OPTIONS: &[&str] = &["-u", "-C"];
const ENV_STR_OPTIONS: &[&str] = &[
    "-u",
    "-C",
    "-a",
    "-S",
    "--unset",
    "--chdir",
    "--argv0",
    "--split-string",
];
const EXEC_STR_OPTIONS: &[&str] = &["-a"];
const IONICE_STR_OPTIONS: &[&str] = &["-c", "-p", "--class", "--pid"];
const IONICE_NUM_OPTIONS: &[&str] = &["-n", "--classdata"];
const IONICE_QUERY_OPTIONS: &[&str] = &["-p", "--pid", "--pgid", "--uid"];
const STDBUF_STR_OPTIONS: &[&str] = &["-i", "-o", "-e", "--input", "--output", "--error"];
const TIME_STR_OPTIONS: &[&str] = &["-f", "-o", "--format", "--output"];
const TIMEOUT_STR_OPTIONS: &[&str] = &["-s", "-k", "--signal", "--kill-after"];
const XARGS_STR_OPTIONS: &[&str] = &[
    "-a",
    "-d",
    "-E",
    "-I",
    "-L",
    "-n",
    "-P",
    "-s",
    "--arg-file",
    "--delimiter",
    "--max-args",
    "--max-procs",
    "--max-chars",
    "--process-slot-var",
];
const NICE_NUM_OPTIONS: &[&str] = &["-n", "--adjustment"];
const COMMAND_QUERY_OPTIONS: &[&str] = &["-v", "-V"];

/// Words that wrap a real program (upstream `_WRAPPER_WORDS`).
const WRAPPER_WORDS: &[&str] = &[
    "sudo",
    "doas",
    "env",
    "exec",
    "nohup",
    "setsid",
    "time",
    "command",
    "builtin",
    "nice",
    "ionice",
    "stdbuf",
    "timeout",
    "xargs",
];
/// Multi-call binaries whose applet is argv[1].
const MULTI_CALL_WORDS: &[&str] = &["busybox", "toybox"];
/// Shells whose `-c` payload runs as a command of its own.
const SHELL_CARRIERS: &[&str] = &["sh", "bash", "zsh", "ksh", "dash"];
/// `su` / `runuser` command options.
const SU_COMMAND_LONG: &[&str] = &["--command", "--session-command"];
const SU_VALUE_SHORT: &[char] = &['s', 'g', 'G', 'w', 'u'];
const SU_VALUE_LONG: &[&str] = &[
    "--shell",
    "--group",
    "--supp-group",
    "--whitelist-environment",
    "--user",
];
/// Keywords after which the next word still starts a command.
const COMMAND_KEYWORDS: &[&str] = &[
    "if",
    "then",
    "else",
    "elif",
    "do",
    "done",
    "while",
    "until",
    "for",
    "in",
    "case",
    "esac",
    "select",
    "function",
    "coproc",
    "!",
    "{",
];

/// Whether the bound profile configures `SUDO_PASSWORD`.
///
/// PARITY: `_sudo_password_configured` — presence (even empty) counts, matching
/// upstream's `get_secret(...) is not None`. The multiplex fail-closed read has
/// no multiplexer here; see the module docs.
pub fn sudo_password_configured() -> bool {
    env::var("SUDO_PASSWORD").is_ok()
}

/// Fast prefilter: a command can only spell sudo reading stdin when, with
/// quoting and escapes removed, it names sudo and holds a short bundle with S
/// or a `--st...` long option — unless an expansion could build either, in
/// which case the full walk must run.
pub fn may_request_sudo_stdin(command: &str) -> bool {
    if command.bytes().any(|b| b == b'$' || b == b'`' || b == b'{') {
        return true;
    }
    let stripped: String = command
        .chars()
        .filter(|c| *c != '\\' && *c != '\'' && *c != '"')
        .collect();
    if !stripped.to_lowercase().contains("sudo") {
        return false;
    }
    has_stdin_hint(&stripped)
}

/// Upstream `_STDIN_FLAG_HINT_RE` (`-[A-Za-z]*S|--st`), case-sensitive.
fn has_stdin_hint(text: &str) -> bool {
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'-' {
            if bytes[i..].starts_with(b"--st") {
                return true;
            }
            if bytes.get(i + 1) != Some(&b'-') {
                let mut j = i + 1;
                while j < bytes.len() && bytes[j].is_ascii_alphabetic() {
                    if bytes[j] == b'S' {
                        return true;
                    }
                    j += 1;
                }
            }
        }
        i += 1;
    }
    false
}

/// `(is_blocked, description)` for a command that makes sudo read a password
/// from stdin. Stays off when `SUDO_PASSWORD` is configured.
pub fn check_sudo_stdin_guard(command: &str) -> (bool, Option<&'static str>) {
    check_sudo_stdin_guard_with_password(command, sudo_password_configured())
}

/// Guard core with an explicit password flag.
///
/// Test seam mirroring upstream's `monkeypatch` of `get_secret`: callers pass
/// `false` for the unconfigured guard-on path and `true` for the configured
/// guard-off path without mutating the shared process environment.
pub fn check_sudo_stdin_guard_with_password(
    command: &str,
    password_configured: bool,
) -> (bool, Option<&'static str>) {
    if password_configured || !may_request_sudo_stdin(command) {
        return (false, None);
    }
    if scan_text(command, 0) {
        (true, Some(SUDO_STDIN_DESCRIPTION))
    } else {
        (false, None)
    }
}

/// Whether the simple command `segment`, starting at a sudo/sudoedit word,
/// sets `-S` before its command operand.
///
/// PARITY: `_sudo_requests_stdin` — the getopt walk with bundles (`-ES` holds
/// S, `-uS` is `-u S`), operand-taking options, unambiguous `--st` prefixes,
/// interspersed `VAR=value` words and redirections between options.
pub fn sudo_requests_stdin(segment: &str) -> bool {
    let (_, first_end) = read_word_span(segment, 0);
    let mut pos = first_end;
    loop {
        pos = skip_redirects(segment, pos);
        let (start, end) = read_word_span(segment, pos);
        if start == end {
            return false;
        }
        if segment[start..].starts_with('#') {
            return false;
        }
        let raw = &segment[start..end];
        let token = expand_long_option("sudo", &deobfuscate_word(raw));
        if token == "--" || token == "-" {
            return false;
        }
        if !token.starts_with('-') {
            if is_env_assignment(&token) {
                pos = end;
                continue;
            }
            return false;
        }
        if token.starts_with("--") {
            let name = token.split('=').next().unwrap_or(&token);
            if name == "--stdin" {
                return true;
            }
        } else if short_bundle_for("sudo", &token).0.contains('S') {
            return true;
        }
        if !token.contains('=') && option_kind_for("sudo", &token).is_some() {
            pos = skip_operand_word(segment, end);
        } else {
            pos = end;
        }
    }
}

/// Read the operand word of an option that owns the next word.
fn skip_operand_word(segment: &str, option_end: usize) -> usize {
    let after = skip_redirects(segment, option_end);
    let (_, end) = read_word_span(segment, after);
    end
}

// ── option grammar helpers (upstream _short_bundle / _long_option / _option_kind)

fn wrapper_str_options(base: &str) -> &[&str] {
    match base {
        "sudo" => SUDO_STR_OPTIONS,
        "doas" => DOAS_STR_OPTIONS,
        "env" => ENV_STR_OPTIONS,
        "exec" => EXEC_STR_OPTIONS,
        "ionice" => IONICE_STR_OPTIONS,
        "stdbuf" => STDBUF_STR_OPTIONS,
        "time" => TIME_STR_OPTIONS,
        "timeout" => TIMEOUT_STR_OPTIONS,
        "xargs" => XARGS_STR_OPTIONS,
        _ => &[],
    }
}

fn wrapper_num_options(base: &str) -> &[&str] {
    match base {
        "sudo" => SUDO_NUM_OPTIONS,
        "ionice" => IONICE_NUM_OPTIONS,
        "nice" => NICE_NUM_OPTIONS,
        _ => &[],
    }
}

fn wrapper_query_options(base: &str) -> &[&str] {
    match base {
        "sudo" => SUDO_QUERY_OPTIONS,
        "ionice" => IONICE_QUERY_OPTIONS,
        "command" => COMMAND_QUERY_OPTIONS,
        _ => &[],
    }
}

/// Getopt walk of a short-option bundle: leading flags, first option owning a
/// value, and the rest of the word (that option's attached value).
fn short_bundle_for(base: &str, word: &str) -> (String, Option<String>, String) {
    let chars: Vec<char> = word.chars().collect();
    if chars.len() < 2 || chars[0] != '-' {
        return (String::new(), None, String::new());
    }
    for (i, ch) in chars.iter().enumerate().skip(1) {
        let option = format!("-{ch}");
        if wrapper_str_options(base).contains(&option.as_str())
            || wrapper_num_options(base).contains(&option.as_str())
        {
            let flags: String = chars[1..i].iter().collect();
            let rest: String = chars[i + 1..].iter().collect();
            return (flags, Some(option), rest);
        }
    }
    let flags: String = chars[1..].iter().collect();
    (flags, None, String::new())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum OptionKind {
    Str,
    Num,
}

/// `'str'` / `'num'` when `word` owns the next word, else `None`.
fn option_kind_for(base: &str, word: &str) -> Option<OptionKind> {
    if word.starts_with("--") {
        let name = word.split('=').next().unwrap_or(word);
        if wrapper_str_options(base).contains(&name) {
            return Some(OptionKind::Str);
        }
        if wrapper_num_options(base).contains(&name) {
            return Some(OptionKind::Num);
        }
        return None;
    }
    let (_, owner, attached) = short_bundle_for(base, word);
    let owner = owner?;
    if !attached.is_empty() {
        return None;
    }
    if wrapper_str_options(base).contains(&owner.as_str()) {
        return Some(OptionKind::Str);
    }
    if wrapper_num_options(base).contains(&owner.as_str()) {
        return Some(OptionKind::Num);
    }
    None
}

/// Full name of an unambiguous abbreviated sudo long option (`--chd=x` is
/// `--chdir=x`); other words unchanged.
fn expand_long_option(base: &str, word: &str) -> String {
    if base != "sudo" || !word.starts_with("--") {
        return word.to_string();
    }
    let mut parts = word.splitn(2, '=');
    let name = parts.next().unwrap_or(word);
    let rest = parts.next();
    let known: Vec<&str> = SUDO_STR_OPTIONS
        .iter()
        .chain(SUDO_NUM_OPTIONS.iter())
        .chain(SUDO_QUERY_OPTIONS.iter())
        .chain(SUDO_LONG_FLAGS.iter())
        .copied()
        .filter(|option| option.starts_with("--"))
        .collect();
    if known.contains(&name) {
        return word.to_string();
    }
    let hits: Vec<&&str> = known.iter().filter(|option| option.starts_with(name)).collect();
    if hits.len() == 1 {
        let expanded = hits[0];
        match rest {
            Some(value) => format!("{expanded}={value}"),
            None => expanded.to_string(),
        }
    } else {
        word.to_string()
    }
}

fn is_query_option(base: &str, word: &str) -> bool {
    let queries = wrapper_query_options(base);
    if word.starts_with("--") {
        let name = word.split('=').next().unwrap_or(word);
        return queries.contains(&name);
    }
    let (flags, owner, _) = short_bundle_for(base, word);
    if let Some(owner) = owner {
        if queries.contains(&owner.as_str()) {
            return true;
        }
    }
    flags.chars().any(|ch| queries.contains(&format!("-{ch}").as_str()))
}

fn is_env_split_option(word: &str) -> bool {
    if word.starts_with("--") {
        return word.split('=').next().unwrap_or(word) == "--split-string";
    }
    short_bundle_for("env", word).1.as_deref() == Some("-S")
}

// ── shell words ─────────────────────────────────────────────────────────────

fn is_env_assignment(word: &str) -> bool {
    let Some(eq) = word.find('=') else {
        return false;
    };
    let name = &word[..eq];
    let mut chars = name.chars();
    match chars.next() {
        Some(c) if c.is_ascii_alphabetic() || c == '_' => {}
        _ => return false,
    }
    name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

/// Approximate how shell syntax can spell a word: collapse quoting and
/// escaping. Intentionally narrow and non-executing.
fn deobfuscate_word(word: &str) -> String {
    if !word.bytes().any(|b| b == b'\'' || b == b'"' || b == b'\\') {
        return word.to_string();
    }
    let chars: Vec<char> = word.chars().collect();
    let mut out = String::with_capacity(word.len());
    let mut i = 0;
    while i < chars.len() {
        match chars[i] {
            '\'' => {
                i += 1;
                while i < chars.len() && chars[i] != '\'' {
                    out.push(chars[i]);
                    i += 1;
                }
                if i < chars.len() {
                    i += 1;
                }
            }
            '"' => {
                i += 1;
                while i < chars.len() && chars[i] != '"' {
                    if chars[i] == '\\' && i + 1 < chars.len() {
                        if chars[i + 1] != '\n' {
                            out.push(chars[i + 1]);
                        }
                        i += 2;
                    } else {
                        out.push(chars[i]);
                        i += 1;
                    }
                }
                if i < chars.len() {
                    i += 1;
                }
            }
            '\\' => {
                if i + 1 < chars.len() {
                    if chars[i + 1] != '\n' {
                        out.push(chars[i + 1]);
                    }
                    i += 2;
                } else {
                    i += 1;
                }
            }
            c => {
                out.push(c);
                i += 1;
            }
        }
    }
    out
}

fn basename_lower(word: &str) -> String {
    let plain = deobfuscate_word(word);
    plain.rsplit(|c| c == '/' || c == '\\').next().unwrap_or("").to_lowercase()
}

fn is_sudo_word(word: &str) -> bool {
    let base = basename_lower(word);
    base == "sudo" || base == "sudoedit"
}

/// Skip ASCII whitespace, then read one shell word (quotes and backslash
/// escapes kept). Returns byte offsets; empty when there is no word (end of
/// input or a `#` comment).
fn read_word_span(text: &str, pos: usize) -> (usize, usize) {
    let bytes = text.as_bytes();
    let mut start = pos;
    while start < bytes.len() && matches!(bytes[start], b' ' | b'\t' | b'\r' | b'\n') {
        start += 1;
    }
    if start < bytes.len() && bytes[start] == b'#' {
        return (start, start);
    }
    let mut i = start;
    while i < bytes.len() {
        match bytes[i] {
            b'\'' => {
                i += 1;
                while i < bytes.len() && bytes[i] != b'\'' {
                    i += 1;
                }
                if i < bytes.len() {
                    i += 1;
                }
            }
            b'"' => {
                i += 1;
                while i < bytes.len() {
                    if bytes[i] == b'\\' {
                        i += if i + 1 < bytes.len() { 2 } else { 1 };
                        continue;
                    }
                    if bytes[i] == b'"' {
                        i += 1;
                        break;
                    }
                    i += 1;
                }
            }
            b'\\' => {
                i += if i + 1 < bytes.len() { 2 } else { 1 };
            }
            other => {
                if other.is_ascii_whitespace() || is_word_terminator(other) {
                    break;
                }
                i += 1;
            }
        }
    }
    (start, i)
}

/// Shell metacharacters that end an unquoted word (redirections included, so
/// `skip_redirects` sees them whole).
fn is_word_terminator(byte: u8) -> bool {
    matches!(byte, b';' | b'&' | b'|' | b'(' | b')' | b'<' | b'>')
}

/// Offset after any redirections (operator and target word) at `pos`.
fn skip_redirects(text: &str, pos: usize) -> usize {
    let bytes = text.as_bytes();
    let mut current = pos;
    loop {
        let mut cursor = current;
        while cursor < bytes.len() && matches!(bytes[cursor], b' ' | b'\t' | b'\r') {
            cursor += 1;
        }
        let mut after_fd = cursor;
        while after_fd < bytes.len() && bytes[after_fd].is_ascii_digit() {
            after_fd += 1;
        }
        if after_fd == cursor && after_fd < bytes.len() && bytes[after_fd] == b'&' {
            if bytes.get(after_fd + 1) == Some(&b'>') {
                after_fd += 1;
            }
        }
        let rest = &bytes[after_fd..];
        let op_len = if rest.starts_with(b"<<<") {
            Some(3)
        } else if rest.len() >= 2
            && (rest.starts_with(b">>")
                || rest.starts_with(b">&")
                || rest.starts_with(b">|")
                || rest.starts_with(b"<>")
                || rest.starts_with(b"<<"))
        {
            Some(2)
        } else if !rest.is_empty() && (rest[0] == b'>' || rest[0] == b'<') {
            Some(1)
        } else {
            None
        };
        let Some(op_len) = op_len else {
            return cursor;
        };
        if bytes.get(after_fd + op_len) == Some(&b'<')
            || bytes.get(after_fd + op_len) == Some(&b'(')
        {
            return cursor;
        }
        let (_, target_end) = read_word_span(text, after_fd + op_len);
        let (target_start, _) = read_word_span(text, after_fd + op_len);
        if target_start == target_end {
            return pos;
        }
        current = target_end;
    }
}

/// Next word at or after `pos`, skipping redirections. `None` when there is
/// no word (end of input or a comment).
fn next_significant_word(text: &str, pos: usize) -> Option<(usize, usize)> {
    let after = skip_redirects(text, pos);
    let (start, end) = read_word_span(text, after);
    if start == end {
        return None;
    }
    if text[start..].starts_with('#') {
        return None;
    }
    Some((start, end))
}

// ── command splitting ───────────────────────────────────────────────────────

/// Byte spans of the top-level simple commands: cut at `;`, `&&`, `||`, `|`,
/// `&`, newlines, groups, substitutions and backticks (quote-aware), so a
/// `sudo` inside `$(...)`, `(...)`, `` `...` `` or a `case` body `a) ...`
/// surfaces as its own part. `{` / `}` cut unless part of `${...}`.
fn split_command_parts(command: &str) -> Vec<(usize, usize)> {
    let bytes = command.as_bytes();
    let mut parts = Vec::new();
    let mut seg_start = 0;
    let mut i = 0;
    let mut in_single = false;
    let mut in_double = false;
    while i < bytes.len() {
        if in_single {
            if bytes[i] == b'\'' {
                in_single = false;
            }
            i += 1;
            continue;
        }
        if in_double {
            if bytes[i] == b'\\' {
                i += if i + 1 < bytes.len() { 2 } else { 1 };
                continue;
            }
            if bytes[i] == b'"' {
                in_double = false;
            }
            i += 1;
            continue;
        }
        match bytes[i] {
            b'\'' => {
                in_single = true;
                i += 1;
            }
            b'"' => {
                in_double = true;
                i += 1;
            }
            b'\\' => {
                i += if i + 1 < bytes.len() { 2 } else { 1 };
            }
            b'#' => {
                let prev = if i == 0 { b'\n' } else { bytes[i - 1] };
                if is_comment_start(prev) {
                    cut_part(&mut parts, &mut seg_start, i, i);
                    while i < bytes.len() && bytes[i] != b'\n' {
                        i += 1;
                    }
                    seg_start = i;
                } else {
                    i += 1;
                }
            }
            b';' | b'\n' | b'(' | b')' | b'`' => {
                let end = i;
                i += 1;
                cut_part(&mut parts, &mut seg_start, end, i);
            }
            b'{' => {
                if i > 0 && bytes[i - 1] == b'$' {
                    i += 1;
                } else {
                    let end = i;
                    i += 1;
                    cut_part(&mut parts, &mut seg_start, end, i);
                }
            }
            b'}' => {
                let end = i;
                i += 1;
                cut_part(&mut parts, &mut seg_start, end, i);
            }
            b'&' => {
                let next = bytes.get(i + 1).copied().unwrap_or(0);
                let prev = if i == 0 { 0 } else { bytes[i - 1] };
                if next == b'>' || prev == b'>' || prev == b'<' {
                    i += 1;
                } else {
                    let end = i;
                    i += 1;
                    if bytes.get(i) == Some(&b'&') {
                        i += 1;
                    }
                    cut_part(&mut parts, &mut seg_start, end, i);
                }
            }
            b'|' => {
                let end = i;
                i += 1;
                if bytes.get(i) == Some(&b'|') {
                    i += 1;
                }
                cut_part(&mut parts, &mut seg_start, end, i);
            }
            _ => {
                i += 1;
            }
        }
    }
    if seg_start < bytes.len() {
        parts.push((seg_start, bytes.len()));
    }
    parts
}

/// Push the finished part `[seg_start, end)` and resume after it.
fn cut_part(parts: &mut Vec<(usize, usize)>, seg_start: &mut usize, end: usize, next: usize) {
    if *seg_start < end {
        parts.push((*seg_start, end));
    }
    *seg_start = next;
}

/// A `#` starts a comment when it opens a word: at the input start or after
/// whitespace, a separator, or a substitution opener.
fn is_comment_start(prev: u8) -> bool {
    matches!(prev, b' ' | b'\t' | b'\r' | b'\n' | b';' | b'&' | b'|' | b'(' | b'$' | b'`')
}

// ── wrapper peeling ─────────────────────────────────────────────────────────

fn is_timeout_duration(word: &str) -> bool {
    let lower = word.to_lowercase();
    if lower == "inf" || lower == "infinity" {
        return true;
    }
    let rest = word.strip_prefix('+').unwrap_or(word);
    let rest = rest
        .strip_suffix(|c: char| matches!(c, 's' | 'm' | 'h' | 'd'))
        .unwrap_or(rest);
    if rest.len() > 2 && (rest.starts_with("0x") || rest.starts_with("0X")) {
        return rest[2..].bytes().all(|b| b.is_ascii_hexdigit());
    }
    let number = rest;
    if number.is_empty() {
        return false;
    }
    let mut chars = number.bytes().peekable();
    let mut digits = 0;
    while chars.peek().is_some_and(|b| b.is_ascii_digit()) {
        chars.next();
        digits += 1;
    }
    if chars.peek() == Some(&b'.') {
        chars.next();
        while chars.peek().is_some_and(|b| b.is_ascii_digit()) {
            chars.next();
            digits += 1;
        }
    }
    if digits == 0 {
        return false;
    }
    if matches!(chars.peek(), Some(b'e') | Some(b'E')) {
        chars.next();
        if matches!(chars.peek(), Some(b'+') | Some(b'-')) {
            chars.next();
        }
        let mut exp_digits = 0;
        while chars.peek().is_some_and(|b| b.is_ascii_digit()) {
            chars.next();
            exp_digits += 1;
        }
        if exp_digits == 0 {
            return false;
        }
    }
    chars.next().is_none()
}

fn is_integer(word: &str) -> bool {
    let rest = word.strip_prefix('+').or_else(|| word.strip_prefix('-')).unwrap_or(word);
    !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit())
}

/// Offset of the real program plus the offsets of the leading wrapper words.
/// `None` when the prefix runs nothing (empty, lookup-only options, or an
/// invalid numeric operand — the wrapper errors here, mirroring upstream).
fn peel_program(part: &str) -> Option<(usize, Vec<usize>)> {
    let mut wrappers: Vec<usize> = Vec::new();
    let mut seen_prefix = false;
    let mut pos = 0;
    loop {
        let advanced = skip_redirects(part, pos);
        if advanced != pos {
            seen_prefix = true;
        }
        pos = advanced;
        let (word_start, word_end) = read_word_span(part, pos);
        if word_start == word_end {
            return if seen_prefix { None } else { Some((0, wrappers)) };
        }
        if part[word_start..].starts_with('#') {
            return None;
        }
        let word = &part[word_start..word_end];
        if is_env_assignment(&deobfuscate_word(word)) {
            seen_prefix = true;
            pos = word_end;
            continue;
        }
        let base = basename_lower(word);
        if MULTI_CALL_WORDS.contains(&base.as_str()) {
            let (next_start, next_end) = read_word_span(part, word_end);
            if next_start == next_end || part[next_start..next_end].starts_with('-') {
                return None;
            }
            seen_prefix = true;
            pos = word_end;
            continue;
        }
        if !WRAPPER_WORDS.contains(&base.as_str()) {
            let program = if seen_prefix { word_start } else { 0 };
            return Some((program, wrappers));
        }
        seen_prefix = true;
        wrappers.push(word_start);
        pos = word_end;
        // This wrapper's options, assignments and leading positionals.
        let peeled: Option<usize> = 'options: loop {
            let advanced = skip_redirects(part, pos);
            pos = advanced;
            let (option_start, option_end) = read_word_span(part, pos);
            if option_start == option_end {
                break 'options Some(option_end);
            }
            if part[option_start..].starts_with('#') {
                break 'options Some(option_end);
            }
            let raw = &part[option_start..option_end];
            let option = expand_long_option(&base, raw);
            if option == "--" {
                if base == "timeout" {
                    if let Some((value_start, value_end)) = next_significant_word(part, option_end)
                    {
                        if is_timeout_duration(&part[value_start..value_end]) {
                            break 'options Some(value_end);
                        }
                    }
                }
                break 'options Some(option_end);
            }
            if option.starts_with('-') && option != "-" {
                if is_query_option(&base, &option) {
                    break 'options None;
                }
                if base == "env" && is_env_split_option(&option) {
                    break 'options Some(word_start);
                }
                if option.contains('=') {
                    pos = option_end;
                    continue;
                }
                match option_kind_for(&base, &option) {
                    None => {
                        pos = option_end;
                    }
                    Some(kind) => {
                        match next_significant_word(part, option_end) {
                            None => {
                                pos = option_end;
                            }
                            Some((value_start, value_end)) => {
                                if kind == OptionKind::Num
                                    && !is_integer(&part[value_start..value_end])
                                {
                                    break 'options None;
                                }
                                pos = value_end;
                            }
                        }
                    }
                }
                continue;
            }
            if base == "env" && is_env_assignment(&deobfuscate_word(raw)) {
                pos = option_end;
                continue;
            }
            if base == "timeout" && is_timeout_duration(raw) {
                pos = option_end;
                continue;
            }
            break 'options Some(option_start);
        };
        match peeled {
            None => return None,
            Some(next) => {
                // `env -S` keeps env as the program; otherwise the program follows.
                if next == word_start {
                    return Some((word_start, wrappers));
                }
                pos = next;
            }
        }
    }
}

// ── carried payloads ─────────────────────────────────────────────────────────

/// Words of `part` from `pos`, skipping redirections.
fn significant_words(part: &str, pos: usize) -> Vec<(usize, usize)> {
    let mut words = Vec::new();
    let mut cursor = pos;
    while let Some((start, end)) = next_significant_word(part, cursor) {
        words.push((start, end));
        cursor = end;
    }
    words
}

/// Literal `-c` / `--command` payload of an `sh` / `su` family invocation, or
/// `None` when there is no literal payload to inspect.
fn extract_c_payload(part: &str, program_end: usize, base: &str) -> Option<String> {
    let words = significant_words(part, program_end);
    let texts: Vec<&str> = words.iter().map(|(start, end)| &part[*start..*end]).collect();
    let mut index = 0;
    while index < texts.len() {
        let token = texts[index];
        if base == "su" || base == "runuser" {
            if token == "--" {
                return None;
            }
            if token.starts_with("--") {
                let (name, equals, value) = split_assignment(token);
                if SU_COMMAND_LONG.contains(&name) {
                    if equals {
                        return Some(value.to_string());
                    }
                    return texts.get(index + 1).map(|value| (*value).to_string());
                }
                if SU_VALUE_LONG.contains(&name) {
                    index += if equals { 1 } else { 2 };
                    continue;
                }
                index += 1;
                continue;
            }
            if token.starts_with('-') && token != "-" && token.len() > 1 {
                let chars: Vec<char> = token[1..].chars().collect();
                let mut offset = 0;
                let mut consumed = 1;
                while offset < chars.len() {
                    let flag = chars[offset];
                    if flag == 'c' {
                        let attached: String = chars[offset + 1..].iter().collect();
                        if !attached.is_empty() {
                            return Some(attached);
                        }
                        return texts.get(index + 1).map(|value| (*value).to_string());
                    }
                    if SU_VALUE_SHORT.contains(&flag) {
                        let attached: String = chars[offset + 1..].iter().collect();
                        if attached.is_empty() {
                            consumed = 2;
                        }
                        break;
                    }
                    offset += 1;
                }
                index += consumed;
                continue;
            }
            index += 1;
            continue;
        }
        // sh family: `-c` (exact, attached, or bundled like `-lc`).
        if token == "--" {
            index += 1;
            continue;
        }
        if token.starts_with("--") {
            index += 1;
            continue;
        }
        if token.starts_with('-') && token != "-" && token.len() > 1 {
            if let Some(c_pos) = token[1..].find('c') {
                let attached = &token[1 + c_pos + 1..];
                if !attached.is_empty() {
                    return Some(attached.to_string());
                }
                return texts.get(index + 1).map(|value| (*value).to_string());
            }
            index += 1;
            continue;
        }
        index += 1;
    }
    None
}

fn split_assignment(token: &str) -> (&str, bool, &str) {
    match token.find('=') {
        Some(index) => (&token[..index], true, &token[index + 1..]),
        None => (token, false, ""),
    }
}

/// Raw `env -S` / `--split-string` operand, or `None`.
fn extract_env_split_operand(part: &str, program_end: usize) -> Option<String> {
    let words = significant_words(part, program_end);
    let texts: Vec<&str> = words.iter().map(|(start, end)| &part[*start..*end]).collect();
    let mut index = 0;
    while index < texts.len() {
        let token = texts[index];
        if token == "--" || !token.starts_with('-') {
            return None;
        }
        if token.starts_with("--") {
            let (name, equals, value) = split_assignment(token);
            if name == "--split-string" {
                if equals {
                    return Some(value.to_string());
                }
                return texts.get(index + 1).map(|value| (*value).to_string());
            }
            let takes_value = ENV_STR_OPTIONS.contains(&name);
            index += if !equals && takes_value { 2 } else { 1 };
            continue;
        }
        let (_, owner, rest) = short_bundle_for("env", token);
        if owner.as_deref() != Some("-S") {
            let takes_value = owner.is_some() && rest.is_empty();
            index += if takes_value { 2 } else { 1 };
            continue;
        }
        if !rest.is_empty() {
            return Some(rest);
        }
        return texts.get(index + 1).map(|value| (*value).to_string());
    }
    None
}

/// Quote-aware whitespace split for a literal env split-string payload.
fn split_env_words(payload: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut current = String::new();
    let mut started = false;
    let mut quote: Option<char> = None;
    let mut chars = payload.chars().peekable();
    while let Some(ch) = chars.next() {
        if let Some(open) = quote {
            if ch == open {
                quote = None;
            } else if ch == '\\' && open == '"' {
                if let Some(next) = chars.next() {
                    current.push(next);
                } else {
                    return Vec::new();
                }
            } else {
                current.push(ch);
            }
            started = true;
            continue;
        }
        match ch {
            '\'' | '"' => {
                quote = Some(ch);
                started = true;
            }
            '\\' => match chars.next() {
                Some(next) => {
                    current.push(next);
                    started = true;
                }
                None => return Vec::new(),
            },
            c if c.is_whitespace() => {
                if started {
                    words.push(std::mem::take(&mut current));
                    started = false;
                }
            }
            c => {
                current.push(c);
                started = true;
            }
        }
    }
    if quote.is_some() {
        return Vec::new();
    }
    if started {
        words.push(current);
    }
    words
}

/// Upstream `_unprojected_env_split_runs_sudo`: `env -S 'F=-S sudo ${F} id'`
/// expands `${NAME}` in its split string, which the literal projection
/// declines to evaluate. A sudo program word there may take its flags from the
/// expansion, so it fails closed.
fn unprojected_env_split_runs_sudo(operand: &str) -> bool {
    if !operand.contains('$') {
        return false;
    }
    let mut without_expansions = String::with_capacity(operand.len());
    let mut chars = operand.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '$' && chars.peek() == Some(&'{') {
            chars.next();
            for inner in chars.by_ref() {
                if inner == '}' {
                    break;
                }
            }
            without_expansions.push(' ');
        } else {
            without_expansions.push(ch);
        }
    }
    let mut words = split_env_words(&without_expansions)
        .into_iter()
        .filter(|word| !is_env_assignment(word));
    words.next().is_some_and(|first| is_sudo_word(&first))
}

// ── top-level scan ────────────────────────────────────────────────────────────

/// Strip leading block keywords (`if`, `then`, `{`, `!`, ...) so the peeled
/// program starts at the real command. Returns the offset of the first
/// significant word, or `None` when the part holds no word.
fn strip_leading_keywords(part: &str) -> Option<usize> {
    let mut pos = 0;
    loop {
        let Some((start, end)) = next_significant_word(part, pos) else {
            return None;
        };
        let word = deobfuscate_word(&part[start..end]);
        if COMMAND_KEYWORDS.contains(&word.as_str()) {
            pos = end;
            continue;
        }
        if is_env_assignment(&word) {
            pos = end;
            continue;
        }
        return Some(start);
    }
}

fn scan_text(text: &str, depth: u8) -> bool {
    if depth > MAX_CARRIER_DEPTH {
        return may_request_sudo_stdin(text);
    }
    for (span_start, span_end) in split_command_parts(text) {
        let part = text[span_start..span_end].trim();
        if part.is_empty() {
            continue;
        }
        let Some(keyword_end) = strip_leading_keywords(part) else {
            continue;
        };
        let body = &part[keyword_end..];
        let Some((program, wrappers)) = peel_program(body) else {
            continue;
        };
        let mut candidates = wrappers;
        candidates.push(program);
        candidates.sort_unstable();
        candidates.dedup();
        for offset in candidates {
            let (word_start, word_end) = read_word_span(body, offset);
            if word_start != offset || word_start == word_end {
                continue;
            }
            if !is_sudo_word(&body[word_start..word_end]) {
                continue;
            }
            if sudo_requests_stdin(&body[word_start..]) {
                return true;
            }
        }
        let (program_start, program_end) = read_word_span(body, program);
        if program_start == program_end {
            continue;
        }
        let base = basename_lower(&body[program_start..program_end]);
        if base == "env" {
            if let Some(operand) = extract_env_split_operand(body, program_end) {
                let plain = deobfuscate_word(&operand);
                if plain.contains('$') || plain.contains('`') {
                    if unprojected_env_split_runs_sudo(&operand) {
                        return true;
                    }
                } else {
                    let rebuilt = split_env_words(&plain).join(" ");
                    if !rebuilt.is_empty() && scan_text(&rebuilt, depth + 1) {
                        return true;
                    }
                }
            }
            continue;
        }
        if SHELL_CARRIERS.contains(&base.as_str()) || base == "su" || base == "runuser" {
            if let Some(payload) = extract_c_payload(body, program_end, &base) {
                let plain = deobfuscate_word(&payload);
                if plain.contains('$') || plain.contains('`') {
                    continue;
                }
                if scan_text(&plain, depth + 1) {
                    return true;
                }
            }
        }
    }
    false
}
