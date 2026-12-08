//! Askpass delivery of the sudo password for the terminal tool.
//!
//! PARITY: terminal_backends/sudo_askpass.py @ a6d60ed (372 LOC).
//!
//! The password is handed to counted sudo invocations through a helper served
//! by a FIFO, instead of through the stdin shared by the whole command. The
//! caller reads one password line per counted sudo from stdin, prepends them
//! to the command's stdin, and runs the prologue returned by
//! [`build_prologue`] before the rewritten command. Runtime setup checks in
//! the prologue fall back to `sudo -S -p ''` without touching stdin, so a
//! failed helper setup leaves every password line in place for the stdin form.
//!
//! Divergences: the Python backend object's probe/caching attributes become
//! explicit arguments to [`sudo_askpass_supported_once`]; its `_run_bash` /
//! `_wait_for_process` call becomes the `probe` closure, which must run
//! [`CAPABILITY_PROBE`] with [`PROBE_TIMEOUT_S`]. Errors and timeouts map to
//! `false`. The scanner and rewrite helpers that upstream imports from
//! `terminal_backends.sudo` live here as private code so this module is
//! self-contained; no other lane's module is touched.

pub const SUDO_ASKPASS_TIMEOUT_TOKEN: &str = "__HERMES_SUDO_ASKPASS_T__";
pub const SUDO_ASKPASS_PREFIX: &str = "SUDO_ASKPASS=\"$__hermes_sudo_dir/a\" ";
pub const SUDO_ASKPASS_SUFFIX: &str = " \"${__hermes_sudo_o[@]}\"";

const TIMEOUT_SLACK_S: i64 = 30;
const FALLBACK_TIMEOUT_S: i64 = 120;
pub const PROBE_TIMEOUT_S: f64 = 3.0;

const PROLOGUE_HEAD: &str = "__hermes_sudo_pw=; __hermes_sudo_o=(-S -p '')\n";

/// bash 3.2-compatible prologue. `@SUDO_CHECKS@` is one `-A -V` check per
/// sudo word; `@COUNT@`, `@TIMEOUT@` and `@BG@` are filled by
/// [`build_prologue_with`]. Literal `\n` sequences are shell `printf` escapes.
const PROLOGUE_TEMPLATE: &str = r##"__hermes_sudo_pw=; __hermes_sudo_o=(-S -p '')
__hermes_sudo_dir=$(\builtin umask 077 && \command mktemp -d "${TMPDIR:-/tmp}/hermes-sudo.XXXXXXXXXX" 2>/dev/null) || __hermes_sudo_dir=
case $__hermes_sudo_dir in *[\"\\\$`]*) \command rm -rf -- "$__hermes_sudo_dir" 2>/dev/null; __hermes_sudo_dir= ;; esac
if \builtin test -n "$__hermes_sudo_dir" &&
@SUDO_CHECKS@  \builtin test -x /bin/cat && \builtin test -x /bin/rm && \builtin test -x /bin/sleep &&
  \command mkfifo "$__hermes_sudo_dir/p" "$__hermes_sudo_dir/l" 2>/dev/null &&
  \builtin printf '#!/bin/sh\nexit 0\n' > "$__hermes_sudo_dir/a" 2>/dev/null &&
  \command chmod 700 "$__hermes_sudo_dir/a" 2>/dev/null &&
  "$__hermes_sudo_dir/a" </dev/null >/dev/null 2>&1 &&
  \builtin printf '#!/bin/sh\nd="%s"\nuntil (set -C; : > "$d/k") 2>/dev/null; do [ -d "$d" ] || exit 1; /bin/sleep 0.1 2>/dev/null || /bin/sleep 1; done\n/bin/cat -- "$d/p" 2>/dev/null; r=$?\n/bin/rm -f "$d/k"\nexit $r\n' "$__hermes_sudo_dir" >| "$__hermes_sudo_dir/a" 2>/dev/null && \command chmod 700 "$__hermes_sudo_dir/a" 2>/dev/null &&
  \exec 19<>"$__hermes_sudo_dir/l"; then
  IFS= \builtin read -r __hermes_sudo_pw || \builtin :
  __hermes_sudo_i=1
  while \builtin test "$__hermes_sudo_i" -lt @COUNT@; do
    IFS= \builtin read -r __hermes_sudo_x || \builtin break; __hermes_sudo_i=$((__hermes_sudo_i + 1))
  done
  \builtin unset __hermes_sudo_x __hermes_sudo_i
  __hermes_sudo_o=(-A)
( ( \exec 8<"$__hermes_sudo_dir/l" 19>&- </dev/null >/dev/null 2>&1
    \builtin trap '' HUP PIPE; \builtin trap '\builtin :' TERM
    __hermes_sudo_n=@COUNT@
    { __hermes_sudo_i=0
  while \builtin test "$__hermes_sudo_i" -lt "$__hermes_sudo_n"; do
    __hermes_sudo_i=$((__hermes_sudo_i + 1))
    { if \builtin test "$__hermes_sudo_i" -lt "$__hermes_sudo_n"; then
        ( \command mkfifo "$__hermes_sudo_dir/q" ) && ( \command mv -f "$__hermes_sudo_dir/q" "$__hermes_sudo_dir/p" )
      else ( \command rm -f "$__hermes_sudo_dir/p" ); fi >/dev/null 2>&1
      \builtin printf '%s\n' "$__hermes_sudo_pw"; } > "$__hermes_sudo_dir/p" || \builtin break
  done; } 8<&- &
    __hermes_sudo_w=$!
    \builtin unset __hermes_sudo_pw
    __hermes_sudo_t=@TIMEOUT@; __hermes_sudo_g=0
    while \builtin :; do
      SECONDS=0; \builtin read -r -t 2 __hermes_sudo_x <&8; __hermes_sudo_r=$?
      if \builtin test "$__hermes_sudo_r" -le 128 && \builtin test "$SECONDS" -lt 1; then \builtin break; fi
      if \builtin kill -0 $$ 2>/dev/null; then \builtin continue; fi
      if \builtin test @BG@ -eq 0; then \builtin break; fi
      __hermes_sudo_g=$((__hermes_sudo_g + 2))
      if \builtin test "$__hermes_sudo_g" -ge "$__hermes_sudo_t"; then \builtin break; fi
    done
\builtin kill "$__hermes_sudo_w" 2>/dev/null
\exec 7<>"$__hermes_sudo_dir/p" 2>/dev/null
\command rm -rf "$__hermes_sudo_dir"
\exec 7>&-
  ) & )
else
  \builtin test -z "$__hermes_sudo_dir" || \command rm -rf -- "$__hermes_sudo_dir" 2>/dev/null
  __hermes_sudo_dir=
fi
\builtin unset __hermes_sudo_pw
"##;

/// Exit 0 only when sudo accepts `-A` and a 0700 helper runs next to a FIFO.
pub const CAPABILITY_PROBE: &str = r##"SUDO_ASKPASS=/bin/false sudo -A -V >/dev/null 2>&1 || exit 1
for t in /bin/cat /bin/rm /bin/sleep; do [ -x "$t" ] || exit 1; done
d=$(umask 077 && mktemp -d "${TMPDIR:-/tmp}/hermes-sudo.XXXXXXXXXX" 2>/dev/null) || exit 1
case $d in *[\"\\\$`]*) rm -rf -- "$d"; exit 1 ;; esac
r=1
if mkfifo "$d/l" 2>/dev/null && printf '#!/bin/sh\nexec /bin/cat -- /dev/null\n' > "$d/a" && chmod 700 "$d/a"; then
  ( exec 3<>"$d/l" ) 2>/dev/null && "$d/a" </dev/null >/dev/null 2>&1 && r=0
fi
rm -rf -- "$d"
exit $r
"##;

/// Shell text for the default case: one sudo word, backgrounded sudo allowed.
pub fn build_prologue(count: i64, timeout_token: &str) -> String {
    build_prologue_with(count, timeout_token, true, &["sudo"])
}

/// Shell text that serves one stdin password line to each of `count` askpass
/// calls. `timeout_token` is a literal number or [`SUDO_ASKPASS_TIMEOUT_TOKEN`]
/// for [`fill_timeout_token`]. `background` says whether a counted sudo can
/// still ask after the command shell exits. `sudo_words` are the sudo words
/// the command runs, as written, so the checks run the same executables.
pub fn build_prologue_with(
    count: i64,
    timeout_token: &str,
    background: bool,
    sudo_words: &[&str],
) -> String {
    let mut checks = String::new();
    for word in sudo_words {
        checks.push_str("  ( SUDO_ASKPASS=/bin/false ");
        checks.push_str(word);
        checks.push_str(" -A -V ) </dev/null >/dev/null 2>&1 &&\n");
    }
    PROLOGUE_TEMPLATE
        .replace("@SUDO_CHECKS@", &checks)
        .replace("@COUNT@", &count.to_string())
        .replace("@TIMEOUT@", timeout_token)
        .replace("@BG@", if background { "1" } else { "0" })
}

/// Replace the prologue's one timeout token with `timeout + 30`. Other text,
/// including a token outside a prologue, stays byte-for-byte unchanged.
/// `None` uses the 120 s backstop.
pub fn fill_timeout_token(command: &str, timeout: Option<i64>) -> String {
    if !command.starts_with(PROLOGUE_HEAD) {
        return command.to_string();
    }
    let seconds = timeout.unwrap_or(FALLBACK_TIMEOUT_S);
    command.replacen(
        SUDO_ASKPASS_TIMEOUT_TOKEN,
        &(seconds + TIMEOUT_SLACK_S).to_string(),
        1,
    )
}

/// Text form of [`fill_timeout_token`] for callers with a string timeout;
/// unparseable values use the backstop, as Python's `int(timeout)` failure does.
pub fn fill_timeout_token_str(command: &str, timeout: &str) -> String {
    if !command.starts_with(PROLOGUE_HEAD) {
        return command.to_string();
    }
    let seconds = parse_int(timeout).unwrap_or(FALLBACK_TIMEOUT_S);
    command.replacen(
        SUDO_ASKPASS_TIMEOUT_TOKEN,
        &(seconds + TIMEOUT_SLACK_S).to_string(),
        1,
    )
}

fn parse_int(text: &str) -> Option<i64> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    let (sign, digits) = match text.as_bytes()[0] {
        b'+' => (1i128, &text[1..]),
        b'-' => (-1i128, &text[1..]),
        _ => (1i128, text),
    };
    if digits.is_empty() {
        return None;
    }
    let mut value: i128 = 0;
    let mut previous_digit = false;
    for ch in digits.chars() {
        if ch == '_' {
            if !previous_digit {
                return None;
            }
            previous_digit = false;
            continue;
        }
        if !ch.is_ascii_digit() {
            return None;
        }
        value = value * 10 + i128::from(ch as u8 - b'0');
        previous_digit = true;
    }
    if !previous_digit {
        return None;
    }
    i64::try_from(sign * value).ok()
}

/// True when any counted sudo already carries `-S`, `-A`, `--stdin` or
/// `--askpass`; such a command keeps the stdin form (sudo rejects `-A` with
/// `-S`). Values of value-taking options and text after `--` are skipped.
pub fn has_own_stdin_or_askpass(command: Option<&str>) -> bool {
    let Some(command) = command else {
        return false;
    };
    if command.is_empty() {
        return false;
    }
    let (_count, lists) = counted_sudo_words(command);
    lists.iter().any(|words| {
        let options: &[String] = if words.len() > 2 { &words[2..] } else { &[] };
        option_words_carry_own_input(options)
    })
}

/// Distinct sudo words of the counted invocations, as written in `command`.
/// `None` when they cannot be collected, or a word holds `$` or a backquote.
pub fn sudo_command_words(command: Option<&str>) -> Option<Vec<String>> {
    let command = command?;
    if command.is_empty() {
        return None;
    }
    let (count, lists) = counted_sudo_words(command);
    if count == 0 || lists.len() != count || lists.iter().any(Vec::is_empty) {
        return None;
    }
    let mut words: Vec<String> = Vec::new();
    for list in lists {
        let word = &list[0];
        if word.contains('$') || word.contains('`') {
            return None;
        }
        if !words.contains(word) {
            words.push(word.clone());
        }
    }
    Some(words)
}

/// True when a counted sudo may still ask after the command shell exits.
/// Errs toward true: missing a backgrounded sudo would stop serving it.
pub fn has_background_sudo(command: Option<&str>) -> bool {
    let Some(command) = command else {
        return false;
    };
    if command.is_empty() {
        return false;
    }
    let (marked, count) = rewrite_real_sudo_invocations(command, true);
    if count == 0 {
        return false;
    }
    let chars: Vec<char> = marked.chars().collect();
    let events = scan_shell(&chars);
    if events.iter().any(|event| {
        event.kind == Kind::Word
            && matches!(
                chars[event.start..event.end]
                    .iter()
                    .collect::<String>()
                    .as_str(),
                "case" | "coproc"
            )
    }) {
        return true;
    }
    let prefix_word = SUDO_ASKPASS_PREFIX.trim();
    let mut depth: i64 = 0;
    let mut in_list = false;
    let mut in_group = false;
    for event in &events {
        let text: String = chars[event.start..event.end].iter().collect();
        match event.kind {
            Kind::Op => {
                if text == "(" {
                    depth += 1;
                } else if text == ")" {
                    depth = (depth - 1).max(0);
                } else if text == "&" {
                    let previous = event.start.checked_sub(1).map(|i| chars[i]);
                    let next_is_gt = chars.get(event.end) == Some(&'>');
                    if previous == Some('<') || previous == Some('>') || next_is_gt {
                        continue; // part of a redirection
                    }
                    if in_list || in_group {
                        return true;
                    }
                } else if (text == ";" || text == ";;") && depth == 0 {
                    in_list = false;
                }
            }
            Kind::Ws if text == "\n" && depth == 0 => in_list = false,
            Kind::Word => {
                if text == "{" {
                    depth += 1;
                } else if text == "}" {
                    depth = (depth - 1).max(0);
                } else if text == prefix_word {
                    in_list = true;
                    in_group = in_group || depth > 0;
                }
            }
            _ => {}
        }
    }
    false
}

/// Run `CAPABILITY_PROBE` once per environment and cache the answer.
///
/// `runtime_checked` marks a backend whose prologue checks sudo itself, so
/// no separate command runs. `passwordless_probe_supported` marks backends
/// that can run probes at all; local Windows backends never do. The `probe`
/// closure runs the script with [`PROBE_TIMEOUT_S`] and returns whether it
/// exited 0; an error or timeout must be reported as `Err` and maps to false.
pub fn sudo_askpass_supported_once<E, F>(
    cached: &mut Option<bool>,
    runtime_checked: bool,
    passwordless_probe_supported: bool,
    local_windows: bool,
    probe: F,
) -> bool
where
    F: FnOnce() -> Result<bool, E>,
{
    if let Some(supported) = *cached {
        return supported;
    }
    let supported = if runtime_checked {
        true
    } else if !passwordless_probe_supported || local_windows {
        false
    } else {
        probe().unwrap_or(false)
    };
    *cached = Some(supported);
    supported
}

const VALUE_SHORT_OPTIONS: &str = "ugpCDrtUTRhc";
const ENV_VALUE_OPTIONS: &[&str] = &["-u", "--unset", "-C", "--chdir", "-a", "--argv0"];
const ENV_FLAG_OPTIONS: &[&str] = &[
    "-i",
    "--ignore-environment",
    "-0",
    "--null",
    "-v",
    "--debug",
];

fn env_flag_option(word: &str) -> bool {
    if ENV_FLAG_OPTIONS.contains(&word) {
        return true;
    }
    for opt in ["--unset", "--chdir", "--argv0"] {
        let mut prefixed = String::from(opt);
        prefixed.push('=');
        if word.starts_with(prefixed.as_str()) {
            return true;
        }
    }
    ["-u", "-C", "-a"]
        .iter()
        .any(|opt| word.starts_with(*opt) && word.chars().count() > 2)
}

fn is_value_long_option(word: &str) -> bool {
    matches!(
        word,
        "--user"
            | "--group"
            | "--prompt"
            | "--close-from"
            | "--chdir"
            | "--chroot"
            | "--role"
            | "--type"
            | "--other-user"
            | "--command-timeout"
            | "--host"
            | "--login-class"
    )
}

fn option_words_carry_own_input(words: &[String]) -> bool {
    let mut skip_value = false;
    for raw in words {
        if skip_value {
            skip_value = false;
            continue;
        }
        if redirection_re(raw) {
            skip_value = bare_redirection_re(raw);
            continue;
        }
        if raw.contains('$') || raw.contains('`') {
            return true; // an expansion could produce the option
        }
        let parsed = match shlex_split(raw) {
            Ok(parsed) => parsed,
            Err(()) => return true,
        };
        if parsed.len() != 1 {
            return true;
        }
        let word = &parsed[0];
        if word == "--stdin" || word == "--askpass" {
            return true;
        }
        if word == "--" || !word.starts_with('-') || word == "-" {
            return false;
        }
        if word.starts_with("--") {
            skip_value = is_value_long_option(word);
            continue;
        }
        let chars: Vec<char> = word.chars().collect();
        for (index, ch) in chars[1..].iter().enumerate() {
            let index = index + 1;
            if *ch == 'S' || *ch == 'A' {
                return true;
            }
            if VALUE_SHORT_OPTIONS.contains(*ch) {
                skip_value = index == chars.len() - 1;
                break;
            }
        }
    }
    false
}

fn redirection_re(raw: &str) -> bool {
    let chars: Vec<char> = raw.chars().collect();
    let mut i = 0;
    while i < chars.len() && chars[i].is_ascii_digit() {
        i += 1;
    }
    match chars.get(i) {
        Some('&') => chars.get(i + 1) == Some(&'>'),
        Some('<') | Some('>') => true,
        _ => false,
    }
}

fn bare_redirection_re(raw: &str) -> bool {
    let chars: Vec<char> = raw.chars().collect();
    let mut i = 0;
    while i < chars.len() && chars[i].is_ascii_digit() {
        i += 1;
    }
    matches!(
        &chars[i..],
        ['<', '<', '<']
            | ['<', '<', '-']
            | ['<', '<']
            | ['<', '>']
            | ['>', '>']
            | ['>', '|']
            | ['<']
            | ['>']
    )
}

/// Python `shlex.split` with posix=True: quotes, backslash escapes, and an
/// error on unterminated quotes.
fn shlex_split(raw: &str) -> Result<Vec<String>, ()> {
    let chars: Vec<char> = raw.chars().collect();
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
                if i == chars.len() {
                    return Err(());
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
                if i == chars.len() {
                    return Err(());
                }
                if chars[i] == '"' {
                    i += 1;
                    break;
                }
                if chars[i] == '\\' && i + 1 < chars.len() {
                    let next = chars[i + 1];
                    if matches!(next, '"' | '\\' | '$' | '`' | '\n') {
                        token.push(next);
                        i += 2;
                        continue;
                    }
                }
                token.push(chars[i]);
                i += 1;
            }
        } else if ch == '\\' {
            if i + 1 == chars.len() {
                return Err(());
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
    Ok(out)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Ws,
    Comment,
    Op,
    Word,
}

struct Event {
    kind: Kind,
    start: usize,
    end: usize,
    at_start: bool,
}

fn looks_like_env_assignment(token: &str) -> bool {
    let Some((name, _)) = token.split_once('=') else {
        return false;
    };
    let Some(first) = name.bytes().next() else {
        return false;
    };
    if !first.is_ascii_alphabetic() && first != b'_' {
        return false;
    }
    name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

/// One shell token, preserving quotes and escapes. Mirrors the upstream
/// `_SHELL_WORD_RE`: quoted runs (unterminated quotes allowed), backslash
/// escapes, and any char other than whitespace or `;|&()`.
fn read_shell_token(chars: &[char], start: usize) -> usize {
    let mut i = start;
    while i < chars.len() {
        let ch = chars[i];
        if ch == '\'' {
            i += 1;
            while i < chars.len() && chars[i] != '\'' {
                i += 1;
            }
            if i < chars.len() {
                i += 1;
            }
        } else if ch == '"' {
            i += 1;
            while i < chars.len() {
                if chars[i] == '\\' && i + 1 < chars.len() {
                    i += 2;
                    continue;
                }
                if chars[i] == '"' {
                    i += 1;
                    break;
                }
                i += 1;
            }
        } else if ch == '\\' {
            i += if i + 1 < chars.len() { 2 } else { 1 };
        } else if ch.is_whitespace() || ";|&()".contains(ch) {
            break;
        } else {
            i += 1;
        }
    }
    i
}

/// Quote-aware scanner that tiles the command into `ws`, `comment`, `op` and
/// `word` events. The fourth field is the command-start flag at the event's
/// beginning; `env` assignments keep the following word at command start.
fn scan_shell(chars: &[char]) -> Vec<Event> {
    let mut events = Vec::new();
    let mut i = 0;
    let mut at_start = true;
    while i < chars.len() {
        let ch = chars[i];
        let was_start = at_start;
        let (kind, end);
        if ch.is_whitespace() {
            kind = Kind::Ws;
            end = i + 1;
            at_start = at_start || ch == '\n';
        } else if ch == '#' {
            kind = Kind::Comment;
            end = chars[i..]
                .iter()
                .position(|c| *c == '\n')
                .map_or(chars.len(), |p| i + p);
        } else if chars[i..].starts_with(&['&', '&'])
            || chars[i..].starts_with(&['|', '|'])
            || chars[i..].starts_with(&[';', ';'])
        {
            kind = Kind::Op;
            end = i + 2;
            at_start = true;
        } else if ";|&()".contains(ch) {
            kind = Kind::Op;
            end = i + 1;
            at_start = ch != ')';
        } else {
            end = read_shell_token(chars, i);
            let token: String = chars[i..end].iter().collect();
            kind = Kind::Word;
            at_start = was_start && looks_like_env_assignment(&token);
        }
        events.push(Event {
            kind,
            start: i,
            end,
            at_start: was_start,
        });
        i = end;
    }
    events
}

/// Word lists of each counted sudo after the askpass marker. Text containing
/// the marker can add a chunk, so lists can outnumber `count`.
fn counted_sudo_words(command: &str) -> (usize, Vec<Vec<String>>) {
    let (marked, count) = rewrite_real_sudo_invocations(command, true);
    if count == 0 {
        return (0, Vec::new());
    }
    let chars: Vec<char> = marked.chars().collect();
    let prefix: Vec<char> = SUDO_ASKPASS_PREFIX.chars().collect();
    let mut chunks: Vec<Vec<char>> = Vec::new();
    let mut i = 0;
    while i + prefix.len() <= chars.len() {
        if chars[i..i + prefix.len()] != prefix[..] {
            i += 1;
            continue;
        }
        let start = i + prefix.len();
        let mut j = start;
        while j + prefix.len() <= chars.len() && chars[j..j + prefix.len()] != prefix[..] {
            j += 1;
        }
        chunks.push(chars[start..j].to_vec());
        i = j;
    }
    let mut lists = Vec::new();
    for chunk in &chunks {
        let mut words = Vec::new();
        for event in scan_shell(chunk) {
            let text: String = chunk[event.start..event.end].iter().collect();
            if event.kind == Kind::Op
                && text == "&"
                && (event
                    .start
                    .checked_sub(1)
                    .is_some_and(|i| matches!(chunk[i], '<' | '>'))
                    || chunk.get(event.end) == Some(&'>'))
            {
                continue; // part of a redirection, not the end of the command
            }
            if matches!(event.kind, Kind::Op | Kind::Comment)
                || (event.kind == Kind::Ws && text == "\n")
            {
                break;
            }
            if event.kind == Kind::Word {
                words.push(text);
            }
        }
        lists.push(words);
    }
    (count, lists)
}

/// Rewrite literal sudo executable words, preserving their spelling. With
/// `askpass`, each counted sudo gets the marker prefix and option suffix.
fn rewrite_real_sudo_invocations(command: &str, askpass: bool) -> (String, usize) {
    let chars: Vec<char> = command.chars().collect();
    let mut out: Vec<char> = Vec::with_capacity(chars.len());
    let mut count = 0;
    let mut in_env = false;
    let mut env_operand = false;
    let mut env_options = false;
    for event in scan_shell(&chars) {
        let slice = &chars[event.start..event.end];
        let text: String = slice.iter().collect();
        if event.kind == Kind::Op || (event.kind == Kind::Ws && text == "\n") {
            in_env = false;
            env_operand = false;
            env_options = false;
        }
        let mut counted = false;
        if event.kind == Kind::Word && (event.at_start || in_env) {
            let parsed = match shlex_split(&text) {
                Ok(parsed) => parsed,
                Err(()) => {
                    in_env = false;
                    Vec::new()
                }
            };
            if parsed.len() != 1 || text.chars().any(|c| "$`*?[]~<>{}".contains(c)) {
                in_env = false;
            } else {
                let word = &parsed[0];
                let mut skipped = false;
                if in_env {
                    if env_operand {
                        env_operand = false;
                        skipped = true;
                    } else if env_options && (word == "-" || word == "--") {
                        env_options = false;
                        skipped = true;
                    } else if env_options && ENV_VALUE_OPTIONS.contains(&word.as_str()) {
                        env_operand = true;
                        skipped = true;
                    } else if env_options && env_flag_option(word) {
                        skipped = true;
                    } else if env_options && word.starts_with('-') {
                        in_env = false;
                        skipped = true;
                    } else if looks_like_env_assignment(word) {
                        env_options = false;
                        skipped = true;
                    }
                } else if looks_like_env_assignment(&text) {
                    skipped = true;
                }
                if !skipped {
                    let executable = word.rsplit('/').next().unwrap_or(word);
                    in_env = executable == "env";
                    env_options = in_env;
                    if executable == "sudo" {
                        counted = true;
                        count += 1;
                    }
                }
            }
        }
        if counted && askpass {
            out.extend(SUDO_ASKPASS_PREFIX.chars());
            out.extend(slice.iter().copied());
            out.extend(SUDO_ASKPASS_SUFFIX.chars());
        } else {
            out.extend(slice.iter().copied());
            if counted {
                out.extend(" -S -p ''".chars());
            }
        }
    }
    (out.iter().collect(), count)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PRE: &str = SUDO_ASKPASS_PREFIX;
    const OPT: &str = SUDO_ASKPASS_SUFFIX;

    #[test]
    fn rewrite_preserves_spelling_and_counts_env_sudos() {
        let command = "sudo a && '/opt/my tools/sudo' -u root b; env -i sudo c";
        let (stdin_form, count) = rewrite_real_sudo_invocations(command, false);
        assert_eq!(count, 3);
        assert_eq!(
            stdin_form,
            "sudo -S -p '' a && '/opt/my tools/sudo' -S -p '' -u root b; env -i sudo -S -p '' c"
        );

        let (askpass_form, count) = rewrite_real_sudo_invocations(command, true);
        assert_eq!(count, 3);
        assert_eq!(
            askpass_form,
            format!(
                "{PRE}sudo{OPT} a && {PRE}'/opt/my tools/sudo'{OPT} -u root b; env -i {PRE}sudo{OPT} c"
            )
        );
    }

    #[test]
    fn diagnostic_counted_sudo_words() {
        let (count, lists) =
            counted_sudo_words("sudo id -u && /usr/bin/sudo whoami; env FOO=1 sudo true");
        assert_eq!((count, lists), (usize::MAX, Vec::<Vec<String>>::new()));
    }
}
