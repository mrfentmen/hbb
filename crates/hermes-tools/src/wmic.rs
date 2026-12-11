//! `wmic ... shadowcopy ... delete` matcher for the approval gate.
//!
//! PARITY: `approval/detection/wmic.py` @ a6d60ed (67 LOC).
//!
//! Upstream moved this out of `approval.detection.patterns` (size cap):
//! `DANGEROUS_PATTERNS_COMPILED` swaps this matcher in for the `wmic
//! shadowcopy delete` row, which checks each command-position word (wrappers,
//! full paths, `cmd /c`, `pwsh`) instead of an unanchored regex over the
//! whole line. The observable contract is boolean: a command is dangerous
//! when the program word (bare, a full path, behind `sudo`/`env`/...) is
//! `wmic` and its own command segment carries `shadowcopy` and then `delete`.
//! The script of a carrier (`cmd`, `pwsh`, `powershell`, `start`, `call`,
//! `doas`, `wsl`, `xargs`, `ssh` hosts) is walked the same way. Nesting is
//! capped, so the scan stays linear.
//!
//! The matcher needs the shell-lexer surface of `patterns.py` (command
//! starts, command-position words, segment bounds, word deobfuscation). That
//! surface has no Rust port yet, so this module carries a scoped copy of
//! exactly the pieces `wmic.py` touches. When a shared shell-parser crate
//! lands, this module should delegate to it.
//!
//! DOCUMENTED DIVERGENCES (all fail-open toward quiet, none observed in the
//! upstream oracle `tests/approval/test_approval_windows.py`):
//! - No shared parser budget or memoization. Every scan here is a single
//!   linear pass (each nesting level rescans its own span once); the gate's
//!   budget lives in the future shared parser.
//! - Substitution bodies (`$(...)`, backticks, `${...}`) contribute command
//!   starts like upstream, but single-quoted regions inside them are lexed by
//!   the same walk rather than a fresh per-span lexer: an unbalanced quote
//!   inside a substitution can hide a later separator. Upstream re-lexes each
//!   span body independently.
//! - Heredoc bodies are not skipped: `<<'E'` bodies still scan as code.
//!   Upstream skips quoted-delimiter bodies in its depth walk.
//! - No ANSI-C `$'...'` expansion and no `~`/glob handling in program words.
//! - `${VAR/replacement}` and `${VAR:-default}` reduce like upstream; other
//!   `${...}` forms stay literal.
//!
//! Upstream `re` semantics that need `fancy-regex` downstream (lookahead in
//! `_START_TITLE_RE`, possessive runs in `_CARRIER_SWITCHES_RE`) compile
//! those two patterns with `fancy_regex::Regex`. Possessive quantifiers are
//! written greedy: both patterns are only used to strip a leading run (or a
//! lookahead-guarded title), where greedy and possessive accept the same
//! maximal run. Everything else is byte-level lexing.

use fancy_regex::Regex;
use std::sync::LazyLock;

/// Program words whose quoted script is walked like a command.
///
/// PARITY: `WmicShadowDeleteMatcher._CARRIERS`.
pub const CARRIERS: [&str; 9] = [
    "cmd",
    "pwsh",
    "powershell",
    "start",
    "call",
    "doas",
    "wsl",
    "xargs",
    "ssh",
];

/// How deep carrier scripts recurse (`cmd /c "ssh h wmic ..."`).
///
/// PARITY: `WmicShadowDeleteMatcher._MAX_DEPTH = 3`.
pub const MAX_DEPTH: u32 = 3;

/// `shadowcopy` then `delete` later in the same command segment.
///
/// PARITY: `_WMIC_DELETE_IN_SEGMENT_RE`.
fn delete_in_segment_re() -> &'static Regex {
    static RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?is)\sshadowcopy\b.*\sdelete\b").expect("wmic segment"));
    &RE
}

/// Leading switches of a carrier before its script.
///
/// PARITY: `_CARRIER_SWITCHES_RE` (possessives written greedy; see module docs).
fn carrier_switches_re() -> &'static Regex {
    static RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r#"(?i)(?:\s*(?:/\w+(?::\S*)?|-(?:ExecutionPolicy|ep|ex|WindowStyle|w|Version|v|WorkingDirectory|wd|ConfigurationName|config|Settings|settings|OutputFormat|of|InputFormat|inp|if|u|p|i|o|l|J|F|a)\s+(?:"[^"\n]*"|'[^'\n]*'|[^\s;&|]+)|--?\w*))*"#,
        )
        .expect("wmic carrier switches")
    });
    &RE
}

/// `start "title" prog`: the quoted window title before the program.
///
/// PARITY: `_START_TITLE_RE` (possessives written greedy; see module docs).
fn start_title_re() -> &'static Regex {
    static RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"^\s+"[^"\\\n]*"(?=\s*["\w\\/])"#).expect("wmic start title")
    });
    &RE
}

/// Strip the first match of `re` anchored at the start of `text`.
fn strip_first(re: &Regex, text: &str) -> String {
    match re.find(text) {
        Ok(Some(m)) if m.start() == 0 => {
            text[m.end()..].to_string()
        }
        _ => text.to_string(),
    }
}

/// Whether `b` separates shell words for the scanners below.
fn is_shell_space(b: u8) -> bool {
    b.is_ascii_whitespace() || b == 0x0b
}

/// Whether `b` ends a shell word or command segment.
fn is_word_stop(b: u8) -> bool {
    is_shell_space(b) || matches!(b, b';' | b'&' | b'|' | b'<' | b'>' | b'(' | b')')
}

/// Whether the `#` at `idx` starts a comment: it must begin a word, with an
/// even number of preceding backslashes.
///
/// PARITY: `ansi_c._is_shell_comment_start`.
fn is_comment_start(text: &[u8], idx: usize) -> bool {
    if text[idx] != b'#' || idx == 0 {
        return text[idx] == b'#';
    }
    let prev = text[idx - 1];
    if !(is_shell_space(prev) || matches!(prev, b';' | b'&' | b'|' | b'(' | b')' | b'<' | b'>')) {
        return false;
    }
    let mut j = idx as isize - 2;
    while j >= 0 && text[j as usize] == b'\\' {
        j -= 1;
    }
    (idx as isize - 2 - j) % 2 == 0
}

/// End offset (exclusive) of a balanced `$(...)` span at `start`.
///
/// PARITY: `parser_budget._dollar_paren_end` (quote/escape aware, no quote
/// leakage between nesting levels beyond what the single walk tracks).
fn dollar_paren_end(text: &[u8], start: usize) -> Option<usize> {
    let mut depth = 1usize;
    let mut i = start + 2;
    let mut quote: Option<u8> = None;
    while i < text.len() {
        let c = text[i];
        if quote == Some(b'\'') {
            if c == b'\'' {
                quote = None;
            }
            i += 1;
            continue;
        }
        if c == b'\\' {
            if i + 1 >= text.len() {
                return None;
            }
            i += 2;
            continue;
        }
        if quote == Some(b'"') {
            if c == b'"' {
                quote = None;
            }
            i += 1;
            continue;
        }
        if c == b'\'' || c == b'"' {
            quote = Some(c);
            i += 1;
            continue;
        }
        if c == b'$' && i + 1 < text.len() && text[i + 1] == b'(' {
            depth += 1;
            i += 2;
            continue;
        }
        if c == b')' {
            depth -= 1;
            if depth == 0 {
                return Some(i + 1);
            }
        }
        i += 1;
    }
    None
}

/// End offset (exclusive) of a backtick span at `start`.
///
/// PARITY: `parser_budget._backtick_end` (`(?:\\.|[^` + "`" + `\\])*` + "`" + ``, DOTALL).
fn backtick_end(text: &[u8], start: usize) -> Option<usize> {
    let mut i = start + 1;
    while i < text.len() {
        let c = text[i];
        if c == b'\\' {
            if i + 1 >= text.len() {
                return None;
            }
            i += 2;
            continue;
        }
        if c == b'`' {
            return Some(i + 1);
        }
        i += 1;
    }
    None
}

/// Read one shell word without executing expansions; `(start, end)` byte
/// offsets, `start == end` when only whitespace remains.
///
/// PARITY: `patterns._read_shell_word` (`subst="u"`, `brace=True`: spans only
/// unquoted; an unterminated span falls through as plain chars).
fn read_shell_word(text: &[u8], pos: usize) -> (usize, usize) {
    let mut i = pos;
    while i < text.len() && is_shell_space(text[i]) {
        i += 1;
    }
    let start = i;
    let mut quote: Option<u8> = None;
    while i < text.len() {
        let c = text[i];
        if quote == Some(b'\'') {
            if c == b'\'' {
                quote = None;
            }
            i += 1;
            continue;
        }
        if c == b'\\' && i + 1 < text.len() {
            i += 2;
            continue;
        }
        if quote == Some(b'"') {
            if c == b'"' {
                quote = None;
            }
            i += 1;
            continue;
        }
        if c == b'\'' || c == b'"' {
            quote = Some(c);
            i += 1;
            continue;
        }
        if c == b'$' && i + 1 < text.len() && text[i + 1] == b'(' {
            match dollar_paren_end(text, i) {
                Some(end) => i = end,
                None => i += 1,
            }
            continue;
        }
        if c == b'`' {
            match backtick_end(text, i) {
                Some(end) => i = end,
                None => i += 1,
            }
            continue;
        }
        if c == b'$' && i + 1 < text.len() && text[i + 1] == b'{' {
            match text[i + 2..].iter().position(|&b| b == b'}') {
                Some(off) => i = i + 2 + off + 1,
                None => i += 1,
            }
            continue;
        }
        if is_word_stop(c) {
            break;
        }
        i += 1;
    }
    (start, i)
}

/// Offsets where a command may start: 0 plus quote-aware positions after
/// separators, group openers, and substitution bodies.
///
/// PARITY: `patterns._iter_shell_command_starts` minus substitution-body
/// recursion detail (see module docs): `$(` and backtick bodies still
/// contribute an inner start; `{` only as its own word.
fn command_starts(text: &[u8]) -> Vec<usize> {
    let mut starts = vec![0usize];
    // Explicit stack instead of recursion: adversarial `$(` nesting cannot
    // overflow the call stack.
    let mut stack = vec![(0usize, text.len())];
    while let Some((span_start, span_end)) = stack.pop() {
        let mut i = span_start;
        let mut quote: Option<u8> = None;
        let mut skip_next = false;
        while i < span_end {
            let c = text[i];
            if skip_next {
                skip_next = false;
                i += 1;
                continue;
            }
            if quote == Some(b'\'') {
                if c == b'\'' {
                    quote = None;
                }
                i += 1;
                continue;
            }
            if c == b'\\' && i + 1 < span_end {
                i += 2;
                continue;
            }
            if quote.is_none() && c == b'#' && is_comment_start(text, i) {
                while i < span_end && text[i] != b'\n' {
                    i += 1;
                }
                continue;
            }
            if quote == Some(b'"') {
                if c == b'"' {
                    quote = None;
                    i += 1;
                    continue;
                }
                if c == b'$' && i + 1 < span_end && text[i + 1] == b'(' {
                    match dollar_paren_end(text, i) {
                        Some(end) => {
                            starts.push(i + 2);
                            stack.push((i + 2, end.min(span_end)));
                            i = end;
                        }
                        None => {
                            starts.push(i + 2);
                            stack.push((i + 2, span_end));
                            i = span_end;
                        }
                    }
                    continue;
                }
                if c == b'`' {
                    match backtick_end(text, i) {
                        Some(end) => {
                            starts.push(i + 1);
                            stack.push((i + 1, end.min(span_end)));
                            i = end;
                        }
                        None => {
                            i += 1;
                        }
                    }
                    continue;
                }
                i += 1;
                continue;
            }
            if c == b'\'' || c == b'"' {
                quote = Some(c);
                i += 1;
                continue;
            }
            if c == b'$' && i + 1 < span_end && text[i + 1] == b'(' {
                match dollar_paren_end(text, i) {
                    Some(end) => {
                        starts.push(i + 2);
                        stack.push((i + 2, end.min(span_end)));
                        i = end;
                    }
                    None => {
                        starts.push(i + 2);
                        stack.push((i + 2, span_end));
                        i = span_end;
                    }
                }
                continue;
            }
            if c == b'`' {
                match backtick_end(text, i) {
                    Some(end) => {
                        starts.push(i + 1);
                        stack.push((i + 1, end.min(span_end)));
                        i = end.min(span_end);
                    }
                    None => {
                        i += 1;
                    }
                }
                continue;
            }
            if c == b'$' && i + 1 < span_end && text[i + 1] == b'{' {
                match text[i + 2..span_end].iter().position(|&b| b == b'}') {
                    Some(off) => i = i + 2 + off + 1,
                    None => i += 1,
                }
                continue;
            }
            if c == b'(' || c == b';' || c == b'\n' {
                starts.push(i + 1);
            } else if c == b'&' || c == b'|' {
                if i + 1 < span_end && text[i + 1] == c {
                    skip_next = true;
                }
                starts.push(i + 1 + usize::from(skip_next));
            } else if c == b'{' && (i == 0 || is_shell_space(text[i - 1]) || matches!(text[i - 1], b'(' | b';' | b'&' | b'|' | b')')) {
                starts.push(i + 1);
            }
            i += 1;
        }
    }
    starts
}

/// Words a simple command may execute: `sudo`, `env`, redirections and
/// `VAR=...` assignments are skipped; lookup-only options stop the walk.
///
/// PARITY: `patterns._iter_shell_command_starts` + the wrapper walk of
/// `patterns._iter_shell_command_word_spans` (exact option tables, `--`
/// handling, `env -S` break, positional counts, transition keywords).
fn command_word_spans(text: &str) -> Vec<(usize, usize, String)> {
    const WRAPPERS: &[&str] = &[
        "sudo", "env", "exec", "nohup", "setsid", "time", "command", "builtin", "nice", "timeout",
        "stdbuf", "ionice", "chrt", "taskset", "chroot",
    ];
    const TRANSITIONS: &[&str] = &[
        "if", "then", "else", "elif", "do", "while", "until", "!", "coproc",
    ];
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut queue = command_starts(bytes);
    let mut qi = 0;
    while qi < queue.len() {
        let mut pos = queue[qi];
        qi += 1;
        while pos < bytes.len() && is_shell_space(bytes[pos]) {
            pos += 1;
        }
        if pos >= bytes.len() || !seen.insert(pos) || is_comment_start(bytes, pos) {
            continue;
        }
        let mut wrapper: Option<&str> = None;
        let mut options = true;
        let mut skip_arg = false;
        let mut positionals = 0u32;
        while pos < bytes.len() {
            if let Some(end) = match_redirect(bytes, pos) {
                let (_, wend, _) = read_shell_word(bytes, end);
                pos = wend;
                continue;
            }
            let (wstart, wend, _) = read_shell_word(bytes, pos);
            if wstart == wend {
                break;
            }
            pos = wend;
            let word = &text[wstart..wend];
            let deob = deobfuscate_shell_word(word);
            // `os.path.basename` splits `/` only; the backslash split belongs
            // to the matcher's own name computation below.
            let name = deob.rsplit('/').next().unwrap_or("").to_lowercase();
            if skip_arg {
                skip_arg = false;
                continue;
            }
            if wrapper.is_some() && options && deob == "--" {
                options = false;
                continue;
            }
            if wrapper.is_some() && options && deob.starts_with('-') {
                let option = deob.split('=').next().unwrap_or("");
                let query = match wrapper {
                    Some("command") => {
                        !option.starts_with("--")
                            && option[1..].chars().any(|c| c == 'v' || c == 'V')
                    }
                    Some("sudo") => is_sudo_query_option(option),
                    Some("chrt") => matches!(option, "-p" | "--pid"),
                    Some("ionice") => {
                        matches!(option, "-p" | "--pid" | "--pgid" | "--uid")
                    }
                    Some("taskset") => matches!(option, "-p" | "--pid"),
                    _ => false,
                };
                if query {
                    break;
                }
                if wrapper == Some("env")
                    && (option == "--split-string" || deob.starts_with("-S"))
                {
                    break;
                }
                skip_arg = !deob.contains('=')
                    && option_takes_arg(wrapper.unwrap_or(""), option);
                continue;
            }
            if positionals > 0 {
                positionals -= 1;
                continue;
            }
            if is_env_assignment(word) {
                continue;
            }
            out.push((wstart, wend, word.to_string()));
            if TRANSITIONS.contains(&name.as_str()) {
                // A transition word ends this chain; its end runs as a new
                // command start (fresh wrapper state).
                queue.push(pos);
                break;
            }
            if !WRAPPERS.contains(&name.as_str()) {
                break;
            }
            wrapper = None;
            for w in WRAPPERS {
                if name == *w {
                    wrapper = Some(*w);
                    break;
                }
            }
            options = true;
            positionals = match name.as_str() {
                "chroot" | "chrt" | "taskset" | "timeout" => 1,
                _ => 0,
            };
        }
    }
    out
}

/// Match a redirection operator at `pos` (after whitespace); the end offset
/// of the operator, so the caller can skip its target word.
///
/// PARITY: `patterns._SHELL_REDIRECTION_RE`.
fn match_redirect(text: &[u8], pos: usize) -> Option<usize> {
    let mut i = pos;
    while i < text.len() && is_shell_space(text[i]) {
        i += 1;
    }
    let mut j = i;
    while j < text.len() && text[j].is_ascii_digit() {
        j += 1;
    }
    let rest = &text[j..];
    for op in [">>", "<<", "<>", ">&", "<&", ">|"] {
        if rest.starts_with(op.as_bytes()) {
            return Some(j + op.len());
        }
    }
    if rest.starts_with(b"<") || rest.starts_with(b">") {
        return Some(j + 1);
    }
    None
}

/// `VAR=...` (no newline in the value): an assignment, not a program word.
///
/// PARITY: `patterns._ENV_ASSIGNMENT_RE` (fullmatch, no DOTALL).
fn is_env_assignment(word: &str) -> bool {
    let bytes = word.as_bytes();
    if bytes.is_empty() || !(bytes[0].is_ascii_alphabetic() || bytes[0] == b'_') {
        return false;
    }
    let mut i = 1;
    while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
        i += 1;
    }
    i < bytes.len() && bytes[i] == b'=' && !word.contains('\n')
}

/// Whether `option` (already `=`-stripped) owns the next word for `wrapper`.
///
/// PARITY: `patterns._COMMAND_WRAPPER_OPTIONS_WITH_ARG` (exact names; sudo
/// via `_SUDO_OPTIONS_WITH_ARG`).
fn option_takes_arg(wrapper: &str, option: &str) -> bool {
    match wrapper {
        "chroot" => matches!(option, "--groups" | "--userspec"),
        "sudo" => matches!(
            option,
            "-c" | "--close-from"
                | "-g" | "--group"
                | "-h" | "--host"
                | "-p" | "--prompt"
                | "-u" | "--user"
        ),
        "env" => matches!(
            option,
            "-a" | "--argv0"
                | "-C" | "--chdir"
                | "-S" | "--split-string"
                | "-u" | "--unset"
        ),
        "exec" => option == "-a",
        "nice" => matches!(option, "-n" | "--adjustment"),
        "time" => matches!(option, "-f" | "--format" | "-o" | "--output"),
        "timeout" => matches!(option, "-k" | "--kill-after" | "-s" | "--signal"),
        "stdbuf" => matches!(
            option,
            "-e" | "--error" | "-i" | "--input" | "-o" | "--output"
        ),
        "ionice" => matches!(option, "-c" | "--class" | "-n" | "--classdata"),
        _ => false,
    }
}

/// getopt walk of a short-option bundle for `sudo`.
///
/// PARITY: `wrappers._short_bundle` (valued = str + num operands of sudo).
fn sudo_short_bundle(word: &str) -> (String, Option<String>) {
    const VALUED: &[&str] = &[
        "-u", "-g", "-h", "-p", "-U", "-D", "-R", "-T", "-a", "-c", "-r", "-t", "-C",
    ];
    let chars: Vec<char> = word[1..].chars().collect();
    for (index, _) in chars.iter().enumerate() {
        let opt = format!("-{}", chars[index]);
        if VALUED.contains(&opt.as_str()) {
            let flags: String = chars[..index].iter().collect();
            return (flags, Some(opt));
        }
    }
    (chars.iter().collect(), None)
}

/// Whether a sudo option word only queries instead of running a command.
///
/// PARITY: `wrappers._is_query_option("sudo", ...)` (`-l/--list`,
/// `-v/--validate`, `-K/--remove-timestamp`; `-k` still runs).
fn is_sudo_query_option(word: &str) -> bool {
    const QUERIES: &[&str] = &[
        "-l",
        "--list",
        "-v",
        "--validate",
        "-K",
        "--remove-timestamp",
    ];
    if word.starts_with("--") {
        return QUERIES.contains(&word.split('=').next().unwrap_or(""));
    }
    let (flags, option) = sudo_short_bundle(word);
    if let Some(option) = option {
        if QUERIES.contains(&option.as_str()) {
            return true;
        }
    }
    flags.chars().any(|c| QUERIES.contains(&format!("-{c}").as_str()))
}

/// Bound a candidate to its command, preserving quoted argument bytes. A
/// `&`/`|` of `2>&1`, `<&3`, `>|` or `&>` is part of the command.
///
/// PARITY: `patterns._shell_command_segment`.
fn shell_command_segment(text: &str, start: usize) -> &str {
    let bytes = text.as_bytes();
    let mut end = bytes.len();
    let mut redirect_end: Option<usize> = None;
    let mut i = start;
    let mut quote: Option<u8> = None;
    while i < bytes.len() {
        let c = bytes[i];
        if quote == Some(b'\'') {
            if c == b'\'' {
                quote = None;
            }
            i += 1;
            continue;
        }
        if c == b'\\' && i + 1 < bytes.len() {
            i += 2;
            continue;
        }
        if quote.is_none() && c == b'#' && is_comment_start(bytes, i) {
            end = i;
            break;
        }
        if quote == Some(b'"') {
            if c == b'"' {
                quote = None;
                i += 1;
                continue;
            }
            if c == b'$' && i + 1 < bytes.len() && bytes[i + 1] == b'(' {
                match dollar_paren_end(bytes, i) {
                    Some(span_end) => i = span_end,
                    None => i += 1,
                }
                continue;
            }
            if c == b'`' {
                match backtick_end(bytes, i) {
                    Some(span_end) => i = span_end,
                    None => i += 1,
                }
                continue;
            }
            i += 1;
            continue;
        }
        if c == b'\'' || c == b'"' {
            quote = Some(c);
            i += 1;
            continue;
        }
        if c == b'$' && i + 1 < bytes.len() && bytes[i + 1] == b'(' {
            match dollar_paren_end(bytes, i) {
                Some(span_end) => i = span_end,
                None => i += 1,
            }
            continue;
        }
        if c == b'`' {
            match backtick_end(bytes, i) {
                Some(span_end) => i = span_end,
                None => i += 1,
            }
            continue;
        }
        if c == b'$' && i + 1 < bytes.len() && bytes[i + 1] == b'{' {
            match bytes[i + 2..].iter().position(|&b| b == b'}') {
                Some(off) => i = i + 2 + off + 1,
                None => i += 1,
            }
            continue;
        }
        if c == b'&'
            && (redirect_end == Some(i)
                || text[i + 1..].starts_with('>'))
        {
            redirect_end = None;
            i += 1;
            continue;
        }
        if c == b'|' && redirect_end == Some(i) && i > 0 && bytes[i - 1] == b'>' {
            redirect_end = None;
            i += 1;
            continue;
        }
        redirect_end = if c == b'<' || c == b'>' {
            Some(i + 1)
        } else {
            None
        };
        if matches!(c, b';' | b'&' | b'|' | b'\n' | b')') {
            end = i;
            break;
        }
        i += 1;
    }
    text[start..end].trim()
}

/// Drop quote characters; a backslash escape (outside single quotes) leaves
/// the escaped char.
///
/// PARITY: `patterns._strip_shell_word_syntax`.
fn strip_shell_word_syntax(word: &str) -> String {
    let bytes = word.as_bytes();
    let mut out = String::with_capacity(word.len());
    let mut i = 0;
    let mut quote: Option<u8> = None;
    while i < bytes.len() {
        let c = bytes[i];
        if quote == Some(b'\'') {
            if c == b'\'' {
                quote = None;
            } else {
                out.push(c as char);
            }
            i += 1;
            continue;
        }
        if c == b'\\' && i + 1 < bytes.len() {
            out.push(bytes[i + 1] as char);
            i += 2;
            continue;
        }
        if quote == Some(b'"') {
            if c == b'"' {
                quote = None;
            } else {
                out.push(c as char);
            }
            i += 1;
            continue;
        }
        if c == b'\'' || c == b'"' {
            quote = Some(c);
            i += 1;
            continue;
        }
        out.push(c as char);
        i += 1;
    }
    out
}

/// Split a tiny `echo`/`printf` literal script like POSIX shlex; `None` on
/// unclosed quoting (upstream `ValueError`).
fn shlex_split_tiny(script: &str) -> Option<Vec<String>> {
    let bytes = script.as_bytes();
    let mut words = Vec::new();
    let mut cur = String::new();
    let mut in_word = false;
    let mut i = 0;
    let mut quote: Option<u8> = None;
    while i < bytes.len() {
        let c = bytes[i];
        if quote == Some(b'\'') {
            if c == b'\'' {
                quote = None;
            } else {
                cur.push(c as char);
            }
            i += 1;
            continue;
        }
        if c == b'\\' && i + 1 < bytes.len() {
            cur.push(bytes[i + 1] as char);
            in_word = true;
            i += 2;
            continue;
        }
        if quote == Some(b'"') {
            if c == b'"' {
                quote = None;
            } else {
                cur.push(c as char);
            }
            i += 1;
            continue;
        }
        if c == b'\'' || c == b'"' {
            quote = Some(c);
            in_word = true;
            i += 1;
            continue;
        }
        if c.is_ascii_whitespace() {
            if in_word {
                words.push(std::mem::take(&mut cur));
                in_word = false;
            }
            i += 1;
            continue;
        }
        cur.push(c as char);
        in_word = true;
        i += 1;
    }
    if quote.is_some() {
        return None;
    }
    if in_word {
        words.push(cur);
    }
    Some(words)
}

/// Whether a literal substitution operand is a plain shell word.
///
/// PARITY: `patterns._SIMPLE_SHELL_LITERAL_RE`.
fn is_simple_shell_literal(s: &str) -> bool {
    !s.is_empty()
        && s.bytes().all(|b| matches!(
            b,
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'_' | b'/' | b'.' | b':' | b'@' | b'%' | b'+' | b'=' | b',' | b'-'
        ))
}

/// Resolve tiny literal `$(echo X)` / `` `echo X` `` / `$(printf %s X)`.
fn literal_command_substitution_output(script: &str) -> Option<String> {
    let tokens = shlex_split_tiny(script)?;
    if tokens.is_empty() {
        return None;
    }
    let command = tokens[0].to_lowercase();
    let mut args = &tokens[1..];
    if command == "echo" {
        while !args.is_empty()
            && args[0].len() > 1
            && args[0].starts_with('-')
            && args[0][1..].chars().all(|c| matches!(c, 'n' | 'E' | 'e'))
        {
            args = &args[1..];
        }
    } else if command != "printf" {
        return None;
    }
    if args.len() == 1 && is_simple_shell_literal(&args[0]) {
        return Some(args[0].clone());
    }
    if command == "printf"
        && args.len() == 2
        && args[0] == "%s"
        && is_simple_shell_literal(&args[1])
    {
        return Some(args[1].clone());
    }
    None
}

/// Replace `$(...)` / backtick spans holding tiny literals with their value.
fn replace_simple_command_substitutions(word: &str) -> String {
    let bytes = word.as_bytes();
    let mut out = String::with_capacity(word.len());
    let mut i = 0;
    while i < bytes.len() {
        let opener = if bytes[i..].starts_with(b"$(") {
            2
        } else if bytes[i] == b'`' {
            1
        } else {
            0
        };
        if opener == 0 {
            out.push(bytes[i] as char);
            i += 1;
            continue;
        }
        let end = if opener == 2 {
            dollar_paren_end(bytes, i)
        } else {
            backtick_end(bytes, i)
        };
        let replacement = end.and_then(|e| literal_command_substitution_output(&word[i + opener..e - 1]));
        match replacement {
            Some(text) => {
                out.push_str(&text);
                i = end.unwrap_or(i + 1);
            }
            None => {
                out.push(bytes[i] as char);
                i += 1;
            }
        }
    }
    out
}

/// Apply one `${VAR/pat/replacement}` or `${VAR:-default}` reduction.
///
/// Walks every `${` opener like `re.sub` (no rescan of spliced text) and
/// returns the rewritten word when at least one form reduced, else `None`.
fn reduce_brace_param(word: &str, is_default: bool) -> Option<String> {
    let bytes = word.as_bytes();
    let mut out = String::with_capacity(word.len());
    let mut i = 0;
    let mut changed = false;
    let mut last = 0;
    while i < bytes.len() {
        if !bytes[i..].starts_with(b"${") {
            i += 1;
            continue;
        }
        let mut j = i + 2;
        while j < bytes.len()
            && bytes[j] != b'}'
            && bytes[j] != b'/'
            && bytes[j] != b':'
            && !bytes[j].is_ascii_whitespace()
        {
            j += 1;
        }
        if is_default {
            if !bytes.get(j..).is_some_and(|r| r.starts_with(b":-")) {
                i += 1;
                continue;
            }
            let mut k = j + 2;
            while k < bytes.len() && bytes[k] != b'}' {
                k += 1;
            }
            if k >= bytes.len() {
                i += 1;
                continue;
            }
            // `${VAR:-default}` -> `default`, spliced in place.
            out.push_str(&word[last..i]);
            out.push_str(&word[j + 2..k]);
            last = k + 1;
            i = k + 1;
            changed = true;
            continue;
        }
        if bytes.get(j) != Some(&b'/') {
            i += 1;
            continue;
        }
        let mut k = j + 1;
        while k < bytes.len() && bytes[k] != b'}' && bytes[k] != b'/' {
            k += 1;
        }
        if k >= bytes.len() || bytes[k] != b'/' {
            i += 1;
            continue;
        }
        let mut m = k + 1;
        while m < bytes.len() && bytes[m] != b'}' {
            m += 1;
        }
        if m >= bytes.len() {
            i += 1;
            continue;
        }
        // `${VAR/pat/replacement}` -> `replacement`, spliced in place.
        out.push_str(&word[last..i]);
        out.push_str(&word[k + 1..m]);
        last = m + 1;
        i = m + 1;
        changed = true;
    }
    if !changed {
        return None;
    }
    out.push_str(&word[last..]);
    Some(out)
}

/// Approximate how shell syntax can spell a command word.
///
/// PARITY: `patterns._deobfuscate_shell_word_for_detection` (brace
/// alternation, two collapse passes of literal substitutions, `${...}`
/// reductions, quote/escape stripping).
fn deobfuscate_shell_word(word: &str) -> String {
    if word.starts_with('{') && word.ends_with('}') && word.contains(',') {
        let inner = &word[1..word.len() - 1];
        // Fullmatch of `{alt(,alt)+}`: no empty segments (upstream rejects
        // `{a,}` while a bare contains-check would fold it).
        if !inner.is_empty()
            && inner.bytes().all(|b| matches!(
                b,
                b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'_' | b'/' | b'.' | b':' | b'%' | b'@' | b'+' | b'=' | b'^' | b'-' | b','
            ))
            && inner.split(',').all(|s| !s.is_empty())
        {
            return inner.replace(',', " ");
        }
    }
    let mut current = word.to_string();
    for _ in 0..2 {
        let previous = current.clone();
        current = replace_simple_command_substitutions(&current);
        if let Some(reduced) = reduce_brace_param(&current, false) {
            current = reduced;
        }
        if let Some(reduced) = reduce_brace_param(&current, true) {
            current = reduced;
        }
        current = strip_shell_word_syntax(&current);
        if current == previous {
            break;
        }
    }
    current
}

/// `wmic ... shadowcopy ... delete` run as a command: the program word (bare,
/// a full path, behind sudo/env/nohup...) is wmic and its own command carries
/// shadowcopy and then delete. The script of a carrier (cmd /c, pwsh,
/// powershell, start, call, doas, wsl, xargs, ssh host) is walked the same
/// way, so `cmd /c "echo hi & wmic shadowcopy delete"` counts. Nesting is
/// capped, so the scan stays linear.
///
/// PARITY: `WmicShadowDeleteMatcher` in `approval/detection/wmic.py`.
pub struct WmicShadowDeleteMatcher;

impl WmicShadowDeleteMatcher {
    /// Scan `text` for a dangerous `wmic shadowcopy delete` invocation.
    pub fn search(&self, text: &str) -> bool {
        self.search_depth(text, 0)
    }

    fn search_depth(&self, text: &str, depth: u32) -> bool {
        if !text.to_lowercase().contains("wmic") {
            return false;
        }
        for (_, end, word) in command_word_spans(text) {
            // Split the path before deobfuscating: the shell reading drops
            // the backslashes of `C:\...\wmic`.
            let last = word.rsplit(|c| c == '/' || c == '\\').next().unwrap_or("");
            let name = deobfuscate_shell_word(last)
                .trim_matches(|c| c == '"' || c == '\'')
                .to_lowercase();
            let name = name.strip_suffix(".exe").unwrap_or(&name);
            if name == "wmic" {
                let segment = format!(" {}", shell_command_segment(text, end));
                if let Ok(Some(_)) = delete_in_segment_re().find(&segment) {
                    return true;
                }
            } else if CARRIERS.contains(&name) && depth < MAX_DEPTH {
                for script in Self::carrier_script(name, shell_command_segment(text, end)) {
                    if self.search_depth(&script, depth + 1) {
                        return true;
                    }
                }
            }
        }
        false
    }

    /// The script text a carrier runs: switches (and the `ssh` host, the
    /// `start` title, a leading `-c`) stripped; a leading quote opens either
    /// the whole script or just the program word, so both readings return.
    ///
    /// PARITY: `WmicShadowDeleteMatcher._carrier_script`.
    fn carrier_script(name: &str, rest: &str) -> Vec<String> {
        let mut rest = strip_first(carrier_switches_re(), rest);
        if name == "start" {
            rest = strip_first(carrier_switches_re(), &strip_first(start_title_re(), &rest));
        }
        let mut rest = rest.trim_start().to_string();
        if name == "ssh" {
            // The first word after the options is the host.
            let cut = rest
                .find(|c: char| c.is_whitespace() || c == ';' || c == '&' || c == '|')
                .unwrap_or(rest.len());
            rest = rest[cut..].to_string();
            rest = strip_first(carrier_switches_re(), &rest)
                .trim_start()
                .to_string();
        }
        rest = match delete_dash_c(&rest) {
            Some(stripped) => stripped,
            None => rest,
        };
        let rest = rest.trim_end().replace("\\\"", "\"");
        if !rest.starts_with('\'') && !rest.starts_with('"') {
            return vec![rest];
        }
        // A leading quote opens either the whole script or just the program
        // word; the normalized variant drops `\"` pairs, so its closing
        // quote can be missing. Read it both ways.
        let quote = rest.as_bytes()[0];
        let inner = if rest.len() > 1 && rest.as_bytes()[rest.len() - 1] == quote {
            rest[1..rest.len() - 1].to_string()
        } else {
            rest[1..].to_string()
        };
        vec![rest, inner]
    }
}

/// Strip a leading `-Command` / `-c` (case-insensitive) from `rest`.
///
/// PARITY: `re.sub(r"^-(?:Command|c)\b\s*", "", rest, flags=re.IGNORECASE)`.
/// Bytewise so non-ASCII tails cannot shift the cut point.
fn delete_dash_c(rest: &str) -> Option<String> {
    let bytes = rest.as_bytes();
    if bytes.first() != Some(&b'-') {
        return None;
    }
    let after = if bytes.len() >= 8 && bytes[1..8].eq_ignore_ascii_case(b"command") {
        8
    } else if bytes.len() >= 2 && bytes[1..2].eq_ignore_ascii_case(b"c") {
        2
    } else {
        return None;
    };
    let boundary = match bytes.get(after) {
        None => true,
        Some(&b) => !(b.is_ascii_alphanumeric() || b == b'_'),
    };
    if !boundary {
        return None;
    }
    let mut i = after;
    while i < bytes.len() && is_shell_space(bytes[i]) {
        i += 1;
    }
    Some(rest[i..].to_string())
}
