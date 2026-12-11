//! Rewrite bash/zsh ANSI-C quoting (`$'...'`) into plain single quotes.
//!
//! PARITY: `approval/detection/ansi_c.py` @ a6d60ed (whole module).
//! Every detection scanner lexes `$'` as `$` plus an ordinary single-quoted
//! string. That leaves escapes encoded (`$'\x72\x6d'` never reads as `rm`)
//! and lets `\'` end the quote early, so quote state drifts and a following
//! command reads as quoted data. Rewriting each span to the single-quoted
//! literal the shell would produce lets quote-aware machinery see real words.
//! Non-executing: only escape sequences are decoded.
//!
//! Chosen file name `approval_ansi_c.rs` (not bare `ansi_c`) to avoid
//! collision with the existing `ansi_strip` display-sanitizer concepts.

fn is_hex_digit(ch: char) -> bool {
    ch.is_ascii_hexdigit()
}

fn is_octal_digit(ch: char) -> bool {
    ('0'..='7').contains(&ch)
}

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

/// Apply the upstream `_ESCAPE_RE` substitution to an ANSI-C body.
fn decode_escapes(body: &[char]) -> String {
    let mut out = String::with_capacity(body.len());
    let mut i = 0;
    while i < body.len() {
        if body[i] != '\\' {
            out.push(body[i]);
            i += 1;
            continue;
        }
        if i + 1 >= body.len() {
            out.push('\\');
            i += 1;
            continue;
        }
        let nxt = body[i + 1];
        if nxt == 'x' {
            let mut j = i + 2;
            while j < body.len() && j - (i + 2) < 2 && is_hex_digit(body[j]) {
                j += 1;
            }
            if j > i + 2 {
                let hex: String = body[i + 2..j].iter().collect();
                let code = u32::from_str_radix(&hex, 16).unwrap_or(0);
                match char::from_u32(code) {
                    Some(ch) => out.push(ch),
                    None => out.extend(body[i..j].iter()),
                }
                i = j;
            } else {
                out.push('\\');
                out.push('x');
                i += 2;
            }
            continue;
        }
        if nxt == 'u' || nxt == 'U' {
            let cap = if nxt == 'u' { 4 } else { 8 };
            let mut j = i + 2;
            while j < body.len() && j - (i + 2) < cap && is_hex_digit(body[j]) {
                j += 1;
            }
            if j > i + 2 {
                let hex: String = body[i + 2..j].iter().collect();
                match u32::from_str_radix(&hex, 16)
                    .ok()
                    .and_then(char::from_u32)
                {
                    Some(ch) => out.push(ch),
                    None => out.extend(body[i..j].iter()),
                }
                i = j;
            } else {
                out.push('\\');
                out.push(nxt);
                i += 2;
            }
            continue;
        }
        if is_octal_digit(nxt) {
            let mut j = i + 1;
            while j < body.len() && j - (i + 1) < 3 && is_octal_digit(body[j]) {
                j += 1;
            }
            let oct: String = body[i + 1..j].iter().collect();
            let value = u32::from_str_radix(&oct, 8).unwrap_or(0) & 0xFF;
            out.push(char::from_u32(value).unwrap_or('\u{FFFD}'));
            i = j;
            continue;
        }
        if nxt == 'c' {
            if i + 2 < body.len() {
                let code = (body[i + 2] as u32) & 0x1F;
                out.push(char::from_u32(code).unwrap_or('\u{FFFD}'));
                i += 3;
            } else {
                out.push('\\');
                out.push('c');
                i += 2;
            }
            continue;
        }
        match named_escape(nxt) {
            Some(ch) => out.push(ch),
            None => {
                out.push('\\');
                out.push(nxt);
            }
        }
        i += 2;
    }
    out
}

/// Bash ends the string at a decoded NUL. A literal `'` is spelled `"'"`,
/// not `'\''`: detection normalization strips backslashes, which would turn
/// `'\''` into an unbalanced quote again.
fn single_quoted(body: &[char]) -> String {
    let decoded = decode_escapes(body);
    let truncated = match decoded.find('\0') {
        Some(idx) => &decoded[..idx],
        None => &decoded,
    };
    let mut out = String::with_capacity(truncated.len() + 2);
    out.push('\'');
    out.push_str(&truncated.replace('\'', "'\"'\"'"));
    out.push('\'');
    out
}

/// Offset just past the closing quote of the `$'...'` at `start`;
/// `None` if unterminated. `start + 2` is the body start (callers pass
/// `after - 1` so continuations between `$` and `'` are skipped).
fn ansi_c_span_end(cmd: &[char], start: usize) -> Option<usize> {
    let mut pos = start.saturating_add(2);
    while pos < cmd.len() {
        if cmd[pos] == '\\' {
            if pos + 1 >= cmd.len() {
                return None;
            }
            pos += 2;
        } else if cmd[pos] == '\'' {
            return Some(pos + 1);
        } else {
            pos += 1;
        }
    }
    None
}

/// Whether the `#` at `index` starts a comment: it must begin a word. An
/// escaped separator (`echo \ #`) is part of the previous word, so its `#`
/// is literal and what follows runs.
fn is_shell_comment_start(cmd: &[char], index: usize) -> bool {
    if cmd[index] != '#' {
        return false;
    }
    if index == 0 {
        return true;
    }
    let prev = cmd[index - 1];
    if !(prev.is_whitespace() || matches!(prev, ';' | '&' | '|' | '(' | ')' | '<' | '>')) {
        return false;
    }
    let mut run = 0;
    let mut k = index.wrapping_sub(2);
    while k < cmd.len() && cmd[k] == '\\' {
        run += 1;
        if k == 0 {
            break;
        }
        k -= 1;
    }
    run % 2 == 0
}

fn skip_continuations(cmd: &[char], mut i: usize) -> usize {
    while i + 1 < cmd.len() && cmd[i] == '\\' && cmd[i + 1] == '\n' {
        i += 2;
    }
    i
}

fn step(cmd: &[char], i: usize, stack: &mut Vec<(char, usize)>, out: &mut String) -> usize {
    let ch = cmd[i];
    let context = stack.last().map(|(c, _)| *c).unwrap_or('u');
    if i + 1 < cmd.len() && ch == '\\' && cmd[i + 1] == '\n' {
        // A line continuation is removed before tokenizing (also inside
        // double quotes), so it can sit between `$` and the quote.
        return i + 2;
    }
    if ch == '\\' {
        out.push('\\');
        if i + 1 < cmd.len() {
            out.push(cmd[i + 1]);
            return i + 2;
        }
        return i + 1;
    }
    // Offset of the character the shell sees right after a `$`.
    let after = if ch == '$' {
        skip_continuations(cmd, i + 1)
    } else {
        i + 1
    };
    let following = if after < cmd.len() {
        Some(cmd[after])
    } else {
        None
    };
    if ch == '$' && following == Some('$') {
        // `$$` is the PID; a `'`, `"`, `(` after it starts a new token.
        out.push_str("$$");
        return after + 1;
    }
    if context == '"' {
        if ch == '"' {
            stack.pop();
        } else if (ch == '$' && following == Some('(')) || ch == '`' {
            if ch == '$' {
                stack.push(('(', 0));
                out.push_str("$(");
                return after + 1;
            }
            stack.push(('`', 0));
            out.push('`');
            return i + 1;
        }
        out.push(ch);
        return i + 1;
    }
    if ch == '$' && following == Some('\'') {
        if let Some(end) = ansi_c_span_end(cmd, after.saturating_sub(1)) {
            out.push_str(&single_quoted(&cmd[after + 1..end - 1]));
            return end;
        }
    }
    if ch == '$' && following == Some('"') {
        return after;
    }
    if ch == '\'' {
        let mut end = cmd.len();
        for (offset, c) in cmd.iter().enumerate().skip(i + 1) {
            if *c == '\'' {
                end = offset + 1;
                break;
            }
        }
        out.extend(cmd[i..end].iter());
        return end;
    }
    if ch == '#' && is_shell_comment_start(cmd, i) {
        let mut end = cmd.len();
        for (offset, c) in cmd.iter().enumerate().skip(i) {
            if *c == '\n' {
                end = offset;
                break;
            }
        }
        out.extend(cmd[i..end].iter());
        return end;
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
        if stack.last().map(|(_, d)| *d).unwrap_or(0) > 0 {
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

/// Return `command` with each shell-recognized `$'...'` span rewritten as
/// `'decoded'`.
///
/// `$'` is ANSI-C quoting only outside quotes, including inside a `$(...)` /
/// backtick substitution nested in double quotes; inside double quotes it is
/// a literal `$'`. `$"..."` (locale translation) is a double-quoted string,
/// so its `$` is dropped. An unterminated `$'` is left as is.
pub fn expand_ansi_c_quotes(command: &str) -> String {
    if !command.contains('$') {
        return command.to_string();
    }
    let chars: Vec<char> = command.chars().collect();
    // Contexts: 'u' (unquoted), '"' (double quotes), '(' ($(...) opened
    // inside double quotes, with its own paren depth) and '`' (backtick
    // opened inside double quotes).
    let mut stack: Vec<(char, usize)> = vec![('u', 0)];
    let mut out = String::with_capacity(command.len());
    let mut i = 0;
    while i < chars.len() {
        i = step(&chars, i, &mut stack, &mut out);
    }
    out
}
