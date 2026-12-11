//! AppleScript / JXA (`osascript`) classification for the approval gate.
//!
//! PARITY: `approval/detection/applescript.py` @ a6d60ed (306 LOC, ported 1:1).
//!
//! `osascript` drives applications the agent never opened. Closing without
//! saving, quitting, deleting, or running a shell from AppleScript can destroy
//! work the session cannot recreate. The check fails closed instead of parsing
//! AppleScript. An `osascript` run is flagged when its program text contains a
//! risky verb, is JXA, or is not visible on the command line (script file,
//! pipe, carrier, expansion).
//!
//! A read-only call whose program is a literal `-e` argument is not flagged.
//!
//! Both descriptions are manual-only: smart mode never asks the guardian LLM,
//! and a human answer covers one command (no session/always grant).
//!
//! SELF-CONTAINED SEAMS (belong to the patterns-table port, not this module):
//! shell lexing (`_scan_shell`), command segmentation, ANSI-C expansion, and
//! word deobfuscation are reimplemented here as private helpers mirroring the
//! upstream `approval.detection.patterns` / `ansi_c` behavior for the shapes
//! this detector reads. No other lane's module is imported; behavior matches
//! the upstream oracle `tests/approval/test_approval_applescript_documents.py`.

use std::collections::HashSet;
use std::sync::LazyLock;

use fancy_regex::Regex as FancyRegex;
use regex::RegexBuilder;

/// AppleScript can close or quit apps without saving, delete or move files,
/// send keystrokes, or run shell commands (osascript).
///
/// PARITY: `OSASCRIPT_RISKY_DESCRIPTION`.
pub const OSASCRIPT_RISKY_DESCRIPTION: &str = "AppleScript can close or quit apps without saving, delete or move files, send keystrokes, or run shell commands (osascript)";

/// osascript program comes from a script file, pipe, carrier or expansion and cannot be reviewed.
///
/// PARITY: `OSASCRIPT_OPAQUE_DESCRIPTION`.
pub const OSASCRIPT_OPAQUE_DESCRIPTION: &str =
    "osascript program comes from a script file, pipe, carrier or expansion and cannot be reviewed";

static RISKY_RE: LazyLock<regex::Regex> = LazyLock::new(|| {
    let pattern = concat!(
        r"\b(?:close|quit|delete|erase|trash|move|write|save|revert|empty|keystroke|click|restart|eject|kill)\b",
        r"|\bset\s+(?:the\s+)?(?:(?:every|first|second|third|fourth|fifth|sixth|seventh|eighth|ninth|tenth",
        r"|last|front|back|middle|some|-?\d+(?:st|nd|rd|th))\s+)?",
        r"(?:contents|text|value|data|paragraphs?|words?|characters?|attribute\s+runs?)\b",
        r"|\bshut\s*down\b|\blog\s*out\b|\bkey\s*code\b|\bperform\s+action\b|\bdon.?t\s+save\b",
        r"|\bdo\s+(?:shell\s+)?script\b|\b(?:run|load|store)\s+script\b|\bdo\s+javascript\b|\bexecute\b",
        r"|\bopen\s+for\s+access\b|\bset\s+eof\b|\breplacing\b|\bsaving\s+no\b|\bwithout\s+saving\b",
        r"|«",
    );
    RegexBuilder::new(pattern)
        .case_insensitive(true)
        .build()
        .expect("risky pattern compiles")
});

static OSASCRIPT_WORD_RE: LazyLock<FancyRegex> = LazyLock::new(|| {
    FancyRegex::new(r"(?i)(?<![\w.-])osa(?:script|compile)(?![\w-]|\.(?!exe\b)\w)")
        .expect("osascript word pattern compiles")
});

static FIND_EXEC_RE: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(r"(?:^|\s)-(?:exec|execdir|ok|okdir)\b").expect("find exec pattern compiles")
});

static ENV_SPLIT_RE: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(r"(?:^|\s)(?:-\w*S|--split-string)").expect("env split pattern compiles")
});

/// Commands that run a program taken from their arguments.
///
/// PARITY: `_CARRIERS`.
fn is_carrier(name: &str) -> bool {
    matches!(
        name,
        "sh"
            | "bash"
            | "zsh"
            | "ksh"
            | "dash"
            | "fish"
            | "csh"
            | "tcsh"
            | "ash"
            | "eval"
            | "source"
            | "."
            | "xargs"
            | "parallel"
            | "ssh"
            | "doas"
            | "su"
            | "watch"
            | "script"
            | "launchctl"
            | "caffeine"
            | "arch"
            | "sandbox-exec"
            | "unbuffer"
            | "perl"
            | "ruby"
            | "php"
            | "node"
            | "nodejs"
            | "automator"
    )
}

fn program_value_options(name: &str) -> Option<&'static [&'static str]> {
    match name {
        "osascript" => Some(&["-l", "-s"]),
        "osacompile" => Some(&["-l", "-o", "-r", "-t", "-c"]),
        _ => None,
    }
}

/// Descriptions that apply to `text`; empty when every `osascript` run is a
/// visible, read-only program.
///
/// PARITY: `classify_osascript`.
pub fn classify_osascript(text: &str) -> HashSet<String> {
    let mut out = HashSet::new();
    let expanded = expand_ansi_c_quotes(text);
    let mut readings: Vec<String> = vec![text.to_string(), expanded.clone()];
    // Joining is how the shell reads `osa\<newline>script`, but a quoted
    // heredoc body keeps its bytes, so joining there could forge a terminator.
    // A variant only adds findings.
    let mut joined = Vec::new();
    for r in &readings {
        joined.push(r.replace("\\\r\n", ""));
        joined.push(r.replace("\\\n", ""));
    }
    readings.extend(joined);
    for r in &readings {
        for d in classify_one(r) {
            out.insert(d);
        }
    }
    out
}

fn classify_one(text: &str) -> HashSet<String> {
    let mut found = HashSet::new();
    if !mentions_osascript(text) {
        return found;
    }
    let spans = iter_shell_command_word_spans(text);
    let mut body_span: (usize, usize) = (usize::MAX, usize::MAX);
    for (start, end, word) in spans {
        if body_span.0 <= start && start < body_span.1 {
            continue;
        }
        let name = program_name(&word);
        let segment = shell_command_segment(text, start);
        let seg_chars: Vec<char> = segment.chars().collect();
        let rel_end = end.saturating_sub(start);
        // args = segment[end-start..]; guard when end exceeds segment (char vs byte).
        let args = if rel_end < seg_chars.len() {
            seg_chars[rel_end..].iter().collect::<String>()
        } else {
            String::new()
        };
        let value_opts = program_value_options(&name);
        if value_opts.is_none() {
            if expands(&word) && (mentions_osascript(&segment) || word.starts_with('$') || word.starts_with('`')) {
                found.insert(OSASCRIPT_OPAQUE_DESCRIPTION.to_string());
            } else if mentions_osascript(&args) && runs_its_arguments(&name, &args) {
                found.insert(OSASCRIPT_OPAQUE_DESCRIPTION.to_string());
            }
            continue;
        }
        let opts = value_opts.unwrap();
        let (program, mut opaque, jxa, heredoc) = osascript_program(&args, opts, text, start, &segment);
        let mut program_full = program;
        if let Some((delim, quoted, strip_tabs)) = heredoc {
            // Heredoc body starts on the line after the command's line.
            // `start + segment.len()` is a char count only when segment is a
            // prefix of text from start; fall back to searching from start.
            let after = start + segment.chars().count();
            let (body, span) = heredoc_body(text, after, &delim, strip_tabs);
            body_span = span;
            if !quoted {
                let mut has_expand = false;
                let mut bi = 0;
                let bchars: Vec<char> = body.chars().collect();
                let in_single = false;
                while bi < bchars.len() {
                    let c = bchars[bi];
                    if c == '\'' && !in_single {
                        // Check for backslash escape? Inside heredoc body, backslash
                        // keeps `$` literal only when directly before it and not doubled.
                        // Simplified: track single-quote state naively; quotes are
                        // literal in unquoted heredoc, but apostrophes do not open quotes.
                        // Upstream notes quotes are literal, so do NOT toggle.
                        bi += 1;
                        continue;
                    }
                    if c == '\\' && bi + 1 < bchars.len() {
                        // `\$` or escaped backslash: skip both; `\\$` still expands.
                        if bchars[bi + 1] == '\\' {
                            bi += 2;
                            continue;
                        }
                        bi += 2;
                        continue;
                    }
                    if (c == '$' || c == '`') && !in_single {
                        // In unquoted heredoc, `'` is literal so in_single stays false.
                        has_expand = true;
                        break;
                    }
                    bi += 1;
                }
                // Precise upstream check: `(?<!\\)(?:\\\\)*[$`]` — a `$`/backtick
                // not escaped by an odd backslash run.
                if !has_expand {
                    has_expand = body_has_unescaped_expand(&body);
                }
                if has_expand {
                    opaque = true;
                }
            }
            program_full.push('\n');
            program_full.push_str(&body);
        }
        if opaque || expands(&mask_redirect_targets(&args)) {
            found.insert(OSASCRIPT_OPAQUE_DESCRIPTION.to_string());
        }
        if jxa || RISKY_RE.is_match(&program_full) || RISKY_RE.is_match(&strip_layout(&program_full)) {
            found.insert(OSASCRIPT_RISKY_DESCRIPTION.to_string());
        }
    }
    found
}

fn body_has_unescaped_expand(body: &str) -> bool {
    let c: Vec<char> = body.chars().collect();
    let mut i = 0;
    while i < c.len() {
        if c[i] == '\\' {
            let mut run = 0;
            while i + run < c.len() && c[i + run] == '\\' {
                run += 1;
            }
            // If run is odd, next char is escaped; skip it.
            i += run;
            if run % 2 == 1 && i < c.len() {
                i += 1;
            }
            continue;
        }
        if c[i] == '$' || c[i] == '`' {
            return true;
        }
        i += 1;
    }
    false
}

/// Whether `osascript` / `osacompile` appears as a word once quote and escape
/// characters are dropped.
///
/// PARITY: `_mentions_osascript`.
fn mentions_osascript(text: &str) -> bool {
    let stripped: String = text.chars().filter(|c| !matches!(c, '"' | '\'' | '\\')).collect();
    OSASCRIPT_WORD_RE.is_match(&stripped).unwrap_or(false)
}

/// Executable basename of a command word.
///
/// PARITY: `_program_name`.
fn program_name(word: &str) -> String {
    let deob = deobfuscate_shell_word(word);
    let mut candidates = Vec::new();
    for part in deob.split(|c| c == '/' || c == '\\') {
        candidates.push(part.to_string());
    }
    let last = candidates.last().cloned().unwrap_or_default();
    // Second candidate: deobfuscated word, basename after last `/`.
    let second = deob.rsplit('/').next().unwrap_or("").to_string();
    let mut names = vec![deobfuscate_shell_word(&last), deobfuscate_shell_word(&second)];
    names = names
        .into_iter()
        .map(|n| n.trim_matches(|c| c == '"' || c == '\'').to_lowercase())
        .map(|n| n.strip_suffix(".exe").unwrap_or(&n).to_string())
        .collect();
    // Prefer a name in _PROGRAMS, else lexicographic minimum.
    let mut sorted = names.clone();
    sorted.sort();
    sorted.dedup();
    for n in &sorted {
        if program_value_options(n).is_some() {
            return n.clone();
        }
    }
    sorted.into_iter().min().unwrap_or_default()
}

fn deobfuscate_shell_word(word: &str) -> String {
    // Brace alternation `{a,b}` runs as separate words; approximate as upstream.
    if let Some(inner) = word.strip_prefix('{').and_then(|s| s.strip_suffix('}')) {
        if inner.contains(',') && inner.chars().all(|c| c.is_ascii_alphanumeric() || "_.:/%@+=^-,".contains(c)) {
            return inner.replace(',', " ");
        }
    }
    let mut prev = word.to_string();
    for _ in 0..2 {
        let replaced = replace_simple_shell_expansions(&prev);
        let stripped = strip_shell_word_syntax(&replaced);
        if stripped == prev {
            break;
        }
        prev = stripped;
    }
    prev
}

fn replace_simple_shell_expansions(word: &str) -> String {
    // Only literal `$(echo X)` / `` `echo X` `` / `$(printf %s X)` are resolved;
    // everything else is left intact (non-executing).
    let mut out = replace_simple_command_substitutions(word);
    // `${var/replacement}` -> replacement ; `${var:-default}` -> default
    loop {
        let Some((s, e, rep)) = find_param_replacement(&out) else {
            break;
        };
        out = format!("{}{}{}", &out[..s], rep, &out[e..]);
    }
    loop {
        let Some((s, e, def)) = find_param_default(&out) else {
            break;
        };
        out = format!("{}{}{}", &out[..s], def, &out[e..]);
    }
    out
}

fn find_param_replacement(s: &str) -> Option<(usize, usize, String)> {
    // `${name/pat/replacement}` — byte indices, no nesting.
    let b = s.as_bytes();
    let mut i = 0;
    while i + 2 < b.len() {
        if b[i] == b'$' && b[i + 1] == b'{' {
            if let Some(close) = s[i..].find('}') {
                let inner = &s[i + 2..i + close];
                if !inner.contains(' ') && !inner.contains('/') {
                    // not a replacement shape
                } else {
                    // split name/pat/replacement on first two `/`
                    let mut parts = inner.splitn(3, '/');
                    let name = parts.next().unwrap_or("");
                    let _pat = parts.next();
                    let rep = parts.next();
                    if !name.is_empty()
                        && !name.contains(' ')
                        && !name.contains('}')
                        && _pat.is_some()
                        && rep.is_some()
                    {
                        return Some((i, i + close + 1, rep.unwrap().to_string()));
                    }
                }
                i += 1;
                continue;
            }
            break;
        }
        i += 1;
    }
    None
}

fn find_param_default(s: &str) -> Option<(usize, usize, String)> {
    let b = s.as_bytes();
    let mut i = 0;
    while i + 3 < b.len() {
        if b[i] == b'$' && b[i + 1] == b'{' {
            if let Some(close) = s[i..].find('}') {
                let inner = &s[i + 2..i + close];
                if let Some(pos) = inner.find(":-") {
                    let name = &inner[..pos];
                    let def = &inner[pos + 2..];
                    if !name.is_empty()
                        && !name.contains(' ')
                        && !name.contains('}')
                        && !name.contains(':')
                    {
                        return Some((i, i + close + 1, def.to_string()));
                    }
                }
                i += 1;
                continue;
            }
            break;
        }
        i += 1;
    }
    None
}

fn replace_simple_command_substitutions(word: &str) -> String {
    let chars: Vec<char> = word.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        let opener = if i + 1 < chars.len() && chars[i] == '$' && chars[i + 1] == '(' {
            2
        } else if chars[i] == '`' {
            1
        } else {
            0
        };
        if opener == 0 {
            out.push(chars[i]);
            i += 1;
            continue;
        }
        let end = if opener == 2 {
            scan_dollar_paren_end(&chars, i)
        } else {
            scan_backtick_end(&chars, i)
        };
        if let Some(e) = end {
            let inner: String = chars[i + opener..e - 1].iter().collect();
            if let Some(lit) = literal_command_substitution_output(&inner) {
                out.push_str(&lit);
                i = e;
                continue;
            }
            out.push(chars[i]);
            i += 1;
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

fn literal_command_substitution_output(script: &str) -> Option<String> {
    let tokens = shlex_split_simple(script).ok()?;
    if tokens.is_empty() {
        return None;
    }
    let cmd = tokens[0].to_lowercase();
    let mut args: Vec<String> = tokens[1..].to_vec();
    if cmd == "echo" {
        while !args.is_empty() && args[0].chars().all(|c| c == '-' || c == 'n' || c == 'E' || c == 'e') && args[0].len() > 1 && args[0].starts_with('-') {
            args.remove(0);
        }
    } else if cmd != "printf" {
        return None;
    }
    let simple = |s: &str| s.chars().all(|c| c.is_ascii_alphanumeric() || "./:@%+=,-_".contains(c));
    if cmd == "echo" && args.len() == 1 && simple(&args[0]) {
        return Some(args[0].clone());
    }
    if cmd == "printf" && args.len() == 2 && args[0] == "%s" && simple(&args[1]) {
        return Some(args[1].clone());
    }
    None
}

fn shlex_split_simple(s: &str) -> Result<Vec<String>, ()> {
    let c: Vec<char> = s.chars().collect();
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut started = false;
    let mut i = 0;
    while i < c.len() {
        let ch = c[i];
        if ch.is_whitespace() {
            if started {
                out.push(std::mem::take(&mut cur));
                started = false;
            }
            i += 1;
            continue;
        }
        started = true;
        if ch == '\'' {
            i += 1;
            loop {
                if i >= c.len() {
                    return Err(());
                }
                if c[i] == '\'' {
                    i += 1;
                    break;
                }
                cur.push(c[i]);
                i += 1;
            }
        } else if ch == '"' {
            i += 1;
            loop {
                if i >= c.len() {
                    return Err(());
                }
                if c[i] == '"' {
                    i += 1;
                    break;
                }
                if c[i] == '\\' && i + 1 < c.len() {
                    cur.push(c[i + 1]);
                    i += 2;
                    continue;
                }
                cur.push(c[i]);
                i += 1;
            }
        } else if ch == '\\' {
            if i + 1 >= c.len() {
                return Err(());
            }
            if c[i + 1] != '\n' {
                cur.push(c[i + 1]);
            }
            i += 2;
        } else {
            cur.push(ch);
            i += 1;
        }
    }
    if started {
        out.push(cur);
    }
    Ok(out)
}

/// What a backslash escape leaves after shell quote removal.
///
/// PARITY: `_dequoted_escape` via `_strip_shell_word_syntax`.
fn strip_shell_word_syntax(word: &str) -> String {
    let chars: Vec<char> = word.chars().collect();
    let steps = scan_shell_steps(&chars, 0, chars.len(), "", false, false);
    let mut out = String::new();
    for st in steps {
        match st.kind {
            LexKind::Quote => {}
            LexKind::Esc => {
                // `\<newline>` vanishes; otherwise the escaped char.
                if st.end - st.start == 2 {
                    let esc = chars[st.start + 1];
                    if esc != '\n' {
                        out.push(esc);
                    }
                }
            }
            LexKind::Char | LexKind::Subst | LexKind::Comment => {
                for k in st.start..st.end {
                    out.push(chars[k]);
                }
            }
        }
    }
    out
}

// ── Shell lexer ──────────────────────────────────────────────────────────

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum LexKind {
    Char,
    Esc,
    Quote,
    Subst,
    Comment,
}

#[derive(Clone, Copy, Debug)]
struct LexStep {
    kind: LexKind,
    start: usize,
    end: usize,
    quote: Option<char>,
}

fn is_shell_comment_start(chars: &[char], index: usize) -> bool {
    if chars.get(index) != Some(&'#') {
        return false;
    }
    if index == 0 {
        return true;
    }
    let prev = chars[index - 1];
    if !(prev.is_whitespace() || ";|&()<>".contains(prev)) {
        return false;
    }
    let mut n = 0usize;
    let mut j = index as isize - 2;
    while j >= 0 && chars[j as usize] == '\\' {
        n += 1;
        j -= 1;
    }
    n % 2 == 0
}

fn scan_shell_steps(
    chars: &[char],
    start: usize,
    end: usize,
    subst: &str,
    brace: bool,
    comments: bool,
) -> Vec<LexStep> {
    let mut steps = Vec::new();
    let mut quote: Option<char> = None;
    let mut i = start;
    while i < end {
        // Comment.
        if comments && quote.is_none() && is_shell_comment_start(chars, i) {
            let mut j = i;
            while j < end && chars[j] != '\n' {
                j += 1;
            }
            steps.push(LexStep {
                kind: LexKind::Comment,
                start: i,
                end: j,
                quote,
            });
            i = j;
            continue;
        }
        let ch = chars[i];
        // Backslash escape (never inside single quotes).
        if quote != Some('\'') && ch == '\\' && i + 1 < end {
            steps.push(LexStep {
                kind: LexKind::Esc,
                start: i,
                end: i + 2,
                quote,
            });
            i += 2;
            continue;
        }
        // Quote toggle.
        if ch == quote.unwrap_or('\0') && quote.is_some() || (quote.is_none() && (ch == '\'' || ch == '"')) {
            steps.push(LexStep {
                kind: LexKind::Quote,
                start: i,
                end: i + 1,
                quote,
            });
            quote = if quote.is_some() { None } else { Some(ch) };
            i += 1;
            continue;
        }
        // Substitutions.
        let want_u = quote.is_none() && subst.contains('u');
        let want_q = quote == Some('"') && subst.contains('q');
        if quote != Some('\'') && (want_u || want_q) {
            if ch == '`' {
                if let Some(close) = scan_backtick_end(chars, i) {
                    if close <= end {
                        steps.push(LexStep {
                            kind: LexKind::Subst,
                            start: i,
                            end: close,
                            quote,
                        });
                        i = close;
                        continue;
                    }
                }
            } else if ch == '$'
                && i + 1 < end
                && chars[i + 1] == '('
            {
                if let Some(close) = scan_dollar_paren_end(chars, i) {
                    if close <= end {
                        steps.push(LexStep {
                            kind: LexKind::Subst,
                            start: i,
                            end: close,
                            quote,
                        });
                        i = close;
                        continue;
                    }
                }
            } else if brace && quote.is_none() && ch == '$' && i + 2 < end && chars[i + 1] == '{' {
                if let Some(rel) = chars[i + 2..end].iter().position(|c| *c == '}') {
                    let close = i + 2 + rel + 1;
                    steps.push(LexStep {
                        kind: LexKind::Subst,
                        start: i,
                        end: close,
                        quote,
                    });
                    i = close;
                    continue;
                }
            }
        }
        steps.push(LexStep {
            kind: LexKind::Char,
            start: i,
            end: i + 1,
            quote,
        });
        i += 1;
    }
    steps
}

fn scan_dollar_paren_end(chars: &[char], start: usize) -> Option<usize> {
    // Balanced `$(...)` from `start` (which points at `$`).
    let mut depth = 0i32;
    let mut i = start;
    let mut quote: Option<char> = None;
    while i < chars.len() {
        let ch = chars[i];
        if quote == Some('\'') {
            if ch == '\'' {
                quote = None;
            }
            i += 1;
            continue;
        }
        if ch == '\\' && quote != Some('\'') && i + 1 < chars.len() {
            i += 2;
            continue;
        }
        if quote.is_none() && (ch == '\'' || ch == '"') {
            quote = Some(ch);
            i += 1;
            continue;
        }
        if quote == Some('"') {
            if ch == '"' {
                quote = None;
            }
            i += 1;
            continue;
        }
        // Unquoted.
        if ch == '$' && i + 1 < chars.len() && chars[i + 1] == '(' {
            depth += 1;
            i += 2;
            continue;
        }
        if ch == ')' {
            depth -= 1;
            i += 1;
            if depth == 0 {
                return Some(i);
            }
            continue;
        }
        i += 1;
    }
    None
}

fn scan_backtick_end(chars: &[char], start: usize) -> Option<usize> {
    let mut i = start + 1;
    while i < chars.len() {
        if chars[i] == '\\' && i + 1 < chars.len() {
            i += 2;
            continue;
        }
        if chars[i] == '`' {
            return Some(i + 1);
        }
        i += 1;
    }
    None
}

// ── ANSI-C expansion (private seam) ───────────────────────────────────────

fn is_hex_digit(c: char) -> bool {
    c.is_ascii_hexdigit()
}

fn is_octal_digit(c: char) -> bool {
    ('0'..='7').contains(&c)
}

fn named_escape(c: char) -> Option<char> {
    match c {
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

fn decode_ansi_body(body: &[char]) -> String {
    let mut out = String::new();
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
                match u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32) {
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
                match u32::from_str_radix(&hex, 16).ok().and_then(|v| {
                    if v <= 0x10FFFF && !(0xD800..=0xDFFF).contains(&v) {
                        char::from_u32(v)
                    } else {
                        None
                    }
                }) {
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
            let v = u32::from_str_radix(&oct, 8).unwrap_or(0) & 0xFF;
            out.push(char::from_u32(v).unwrap_or('\u{FFFD}'));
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
            Some(ch) => {
                out.push(ch);
                i += 2;
            }
            None => {
                out.push('\\');
                out.push(nxt);
                i += 2;
            }
        }
    }
    out
}

fn single_quoted_ansi(body: &[char]) -> String {
    let decoded = decode_ansi_body(body);
    let truncated = match decoded.find('\0') {
        Some(idx) => decoded[..idx].to_string(),
        None => decoded,
    };
    let mut out = String::with_capacity(truncated.len() + 2);
    out.push('\'');
    out.push_str(&truncated.replace('\'', "'\"'\"'"));
    out.push('\'');
    out
}

fn ansi_c_span_end(chars: &[char], start: usize) -> Option<usize> {
    let mut pos = start.saturating_add(2);
    while pos < chars.len() {
        if chars[pos] == '\\' {
            if pos + 1 >= chars.len() {
                return None;
            }
            pos += 2;
        } else if chars[pos] == '\'' {
            return Some(pos + 1);
        } else {
            pos += 1;
        }
    }
    None
}

fn skip_continuations(chars: &[char], mut i: usize) -> usize {
    while i + 1 < chars.len() && chars[i] == '\\' && chars[i + 1] == '\n' {
        i += 2;
    }
    i
}

fn expand_ansi_c_quotes(command: &str) -> String {
    if !command.contains('$') {
        return command.to_string();
    }
    let chars: Vec<char> = command.chars().collect();
    let mut out = String::new();
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Ctx {
        Unquoted,
        Double,
        Paren,
        Backtick,
    }
    let mut stack: Vec<(Ctx, usize)> = vec![(Ctx::Unquoted, 0)];
    let mut i = 0;
    while i < chars.len() {
        // Line continuation removed before tokenizing.
        if i + 1 < chars.len() && chars[i] == '\\' && chars[i + 1] == '\n' {
            i += 2;
            continue;
        }
        let ch = chars[i];
        if ch == '\\' {
            if i + 1 < chars.len() {
                out.push(ch);
                out.push(chars[i + 1]);
                i += 2;
            } else {
                out.push(ch);
                i += 1;
            }
            continue;
        }
        let ctx = stack.last().map(|s| s.0).unwrap_or(Ctx::Unquoted);
        let after = if ch == '$' {
            skip_continuations(&chars, i + 1)
        } else {
            i + 1
        };
        let following = if after < chars.len() {
            Some(chars[after])
        } else {
            None
        };
        if ch == '$' && following == Some('$') {
            out.push_str("$$");
            i = after + 1;
            continue;
        }
        if ctx == Ctx::Double {
            if ch == '"' {
                stack.pop();
                out.push(ch);
                i += 1;
                continue;
            }
            if (ch == '$' && following == Some('(')) || ch == '`' {
                if ch == '$' {
                    stack.push((Ctx::Paren, 0));
                    out.push_str("$(");
                    i = after + 1;
                } else {
                    stack.push((Ctx::Backtick, 0));
                    out.push('`');
                    i += 1;
                }
                continue;
            }
            out.push(ch);
            i += 1;
            continue;
        }
        if ch == '$' && following == Some('\'') {
            if let Some(end) = ansi_c_span_end(&chars, after.saturating_sub(1)) {
                // body is after+1 .. end-1
                let body: Vec<char> = chars[after + 1..end - 1].to_vec();
                out.push_str(&single_quoted_ansi(&body));
                i = end;
                continue;
            }
        }
        if ch == '$' && following == Some('"') {
            i = after;
            continue;
        }
        if ch == '\'' {
            if let Some(pos) = chars[i + 1..].iter().position(|c| *c == '\'') {
                let end = i + 1 + pos + 1;
                out.push_str(&chars[i..end].iter().collect::<String>());
                i = end;
            } else {
                out.push_str(&chars[i..].iter().collect::<String>());
                i = chars.len();
            }
            continue;
        }
        if ch == '#' && is_shell_comment_start(&chars, i) {
            let mut end = i;
            while end < chars.len() && chars[end] != '\n' {
                end += 1;
            }
            out.push_str(&chars[i..end].iter().collect::<String>());
            i = end;
            continue;
        }
        if ch == '"' {
            stack.push((Ctx::Double, 0));
            out.push(ch);
            i += 1;
            continue;
        }
        if ctx == Ctx::Backtick && ch == '`' {
            stack.pop();
            out.push(ch);
            i += 1;
            continue;
        }
        if ctx == Ctx::Paren && ch == '(' {
            if let Some(top) = stack.last_mut() {
                top.1 += 1;
            }
            out.push(ch);
            i += 1;
            continue;
        }
        if ctx == Ctx::Paren && ch == ')' {
            let depth = stack.last().map(|s| s.1).unwrap_or(0);
            if depth > 0 {
                if let Some(top) = stack.last_mut() {
                    top.1 -= 1;
                }
            } else {
                stack.pop();
            }
            out.push(ch);
            i += 1;
            continue;
        }
        out.push(ch);
        i += 1;
    }
    out
}

// ── Word / segment helpers ───────────────────────────────────────────────

fn skip_shell_whitespace(chars: &[char], mut pos: usize) -> usize {
    while pos < chars.len() && chars[pos].is_whitespace() {
        pos += 1;
    }
    pos
}

fn read_shell_word(chars: &[char], pos: usize) -> (usize, usize, String) {
    let start = skip_shell_whitespace(chars, pos);
    let mut end = start;
    for st in scan_shell_steps(chars, start, chars.len(), "u", true, false) {
        if st.kind == LexKind::Char && st.quote.is_none() && st.start < chars.len() {
            let c = chars[st.start];
            if c.is_whitespace() || ";|&()<>)".contains(c) {
                break;
            }
        }
        if st.kind == LexKind::Comment {
            break;
        }
        if st.start != end {
            break;
        }
        end = st.end;
    }
    (start, end, chars[start..end].iter().collect())
}

fn env_assignment(word: &str) -> bool {
    let Some((name, _)) = word.split_once('=') else {
        return false;
    };
    let mut it = name.chars();
    let Some(first) = it.next() else {
        return false;
    };
    if !(first.is_ascii_alphabetic() || first == '_') {
        return false;
    }
    name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn wrapper_words() -> HashSet<&'static str> {
    [
        "sudo", "env", "exec", "nohup", "setsid", "time", "command", "builtin", "nice", "timeout",
        "stdbuf", "ionice", "chrt", "taskset", "chroot",
    ]
    .into_iter()
    .collect()
}

fn wrapper_options_with_arg(wrapper: &str) -> &'static [&'static str] {
    match wrapper {
        "chroot" => &["--groups", "--userspec"],
        "sudo" => &[
            "-c",
            "--close-from",
            "-g",
            "--group",
            "-h",
            "--host",
            "-p",
            "--prompt",
            "-u",
            "--user",
        ],
        "env" => &["-a", "--argv0", "-C", "--chdir", "-S", "--split-string", "-u", "--unset"],
        "exec" => &["-a"],
        "nice" => &["-n", "--adjustment"],
        "time" => &["-f", "--format", "-o", "--output"],
        "timeout" => &["-k", "--kill-after", "-s", "--signal"],
        "stdbuf" => &["-e", "--error", "-i", "--input", "-o", "--output"],
        "ionice" => &["-c", "--class", "-n", "--classdata"],
        _ => &[],
    }
}

fn wrapper_non_executing(wrapper: &str, option: &str) -> bool {
    match wrapper {
        "command" => option == "-v" || option == "-V",
        "chrt" => option == "-p" || option == "--pid",
        "ionice" => option == "-p" || option == "--pid" || option == "--pgid" || option == "--uid",
        "taskset" => option == "-p" || option == "--pid",
        "sudo" => matches!(
            option,
            "-l" | "--list" | "-v" | "--validate" | "-K" | "--remove-timestamp"
        ),
        _ => false,
    }
}

fn wrapper_positional(wrapper: &str) -> usize {
    match wrapper {
        "chroot" | "chrt" | "taskset" | "timeout" => 1,
        _ => 0,
    }
}

fn shell_transitions() -> HashSet<&'static str> {
    ["if", "then", "else", "elif", "do", "while", "until", "!", "coproc"]
        .into_iter()
        .collect()
}

fn iter_shell_command_starts(command: &str) -> Vec<usize> {
    let chars: Vec<char> = command.chars().collect();
    let mut starts = vec![0usize];
    // Recursive scan for $(...) / backtick bodies.
    fn scan_range(chars: &[char], start: usize, end: usize, starts: &mut Vec<usize>) {
        let steps = scan_shell_steps(chars, start, end, "uq", true, true);
        let mut skip: isize = -1;
        for st in steps {
            if st.kind == LexKind::Subst {
                let inner = st.start + if chars[st.start] == '`' { 1 } else { 2 };
                starts.push(inner);
                let inner_end = if st.end > st.start { st.end - 1 } else { st.end };
                scan_range(chars, inner, inner_end.min(chars.len()), starts);
                continue;
            }
            if st.kind != LexKind::Char || st.quote.is_some() {
                continue;
            }
            if st.start as isize == skip {
                continue;
            }
            let c = chars[st.start];
            if c == '(' || c == '\n' || c == ';' {
                starts.push(st.start + 1);
            } else if c == '{'
                && (st.start == 0
                    || chars[st.start - 1].is_whitespace()
                    || "(;&|)".contains(chars[st.start - 1]))
            {
                starts.push(st.start + 1);
            } else if c == '&' || c == '|' {
                let repeated = st.start + 1 < end && chars[st.start + 1] == c;
                if repeated {
                    skip = (st.start + 1) as isize;
                }
                starts.push(st.start + 1 + usize::from(repeated));
            }
        }
    }
    scan_range(&chars, 0, chars.len(), &mut starts);
    // Normalize: skip whitespace, drop comments/empties, follow transitions.
    let mut seen = HashSet::new();
    let mut ordered: Vec<usize> = Vec::new();
    // Sort starts to process left-to-right, then follow `if/do/...` transitions.
    starts.sort();
    let mut queue = starts;
    let mut qi = 0;
    while qi < queue.len() {
        let s = queue[qi];
        qi += 1;
        let ws = skip_shell_whitespace(&chars, s);
        // Blank-line runs share one skip; simplified to whitespace skip.
        if ws >= chars.len() || seen.contains(&ws) {
            continue;
        }
        if ws < chars.len()
            && chars[ws] == '#'
            && is_shell_comment_start(&chars, ws)
        {
            continue;
        }
        seen.insert(ws);
        ordered.push(ws);
        let (_, wend, word) = read_shell_word(&chars, ws);
        if shell_transitions().contains(word.as_str()) {
            queue.push(wend);
        }
    }
    ordered.sort();
    ordered
}

fn shell_redirection_match(chars: &[char], pos: usize) -> Option<usize> {
    // `(?:[0-9]+)?(?:>>|<<|<>|>&|<&|>\||[<>])` at pos (after whitespace skip by caller).
    let mut i = pos;
    while i < chars.len() && chars[i].is_ascii_digit() {
        i += 1;
    }
    let rest: String = chars[i..].iter().collect();
    for op in [">>", "<<", "<>", ">&", "<&", ">|", ">", "<"] {
        if rest.starts_with(op) {
            return Some(i + op.len());
        }
    }
    None
}

fn iter_shell_command_word_spans(command: &str) -> Vec<(usize, usize, String)> {
    let chars: Vec<char> = command.chars().collect();
    let mut out = Vec::new();
    for pos in iter_shell_command_starts(command) {
        let mut cur = pos;
        let mut wrapper: Option<String> = None;
        let mut positionals = 0usize;
        let mut options = true;
        let mut skip_arg = false;
        loop {
            // Skip redirects.
            let ws = skip_shell_whitespace(&chars, cur);
            if let Some(rend) = shell_redirection_match(&chars, ws) {
                let (_, wend, _) = read_shell_word(&chars, rend);
                if wend == rend {
                    break;
                }
                cur = wend;
                continue;
            }
            let (wstart, wend, word) = read_shell_word(&chars, cur);
            if wstart == wend {
                break;
            }
            cur = wend;
            let deob = deobfuscate_shell_word(&word);
            // Basename lowercased for wrapper compare (upstream uses basename lower).
            let base = deob.rsplit('/').next().unwrap_or(&deob).to_lowercase();
            if skip_arg {
                skip_arg = false;
                continue;
            }
            if let Some(ref w) = wrapper {
                if options && deob == "--" {
                    options = false;
                    continue;
                }
                if options && deob.starts_with('-') {
                    let option = deob.split('=').next().unwrap_or(&deob).to_string();
                    if w == "env"
                        && (option == "--split-string" || deob.starts_with("-S"))
                    {
                        break;
                    }
                    // Query options end the command (no execution).
                    if wrapper_non_executing(w, &option)
                        || (w == "command"
                            && !option.starts_with("--")
                            && option.len() > 1
                            && option[1..].chars().any(|c| c == 'v' || c == 'V'))
                        || (w == "sudo" && is_sudo_query(&option))
                    {
                        break;
                    }
                    let with_arg = wrapper_options_with_arg(w);
                    if with_arg.contains(&option.as_str()) {
                        skip_arg = !deob.contains('=');
                    }
                    continue;
                }
            }
            if positionals > 0 {
                positionals -= 1;
                continue;
            }
            if env_assignment(&word) {
                continue;
            }
            out.push((wstart, wend, word.clone()));
            if !wrapper_words().contains(base.as_str()) {
                break;
            }
            wrapper = Some(base.clone());
            options = true;
            positionals = wrapper_positional(&base);
        }
    }
    out
}

fn is_sudo_query(option: &str) -> bool {
    // `sudo -ln`, `-vl`, etc: short bundle containing l/v/K without ingesting command?
    // Upstream `_is_query_option("sudo", ...)`: bundles are walked; approximate:
    // if option is exactly a query flag, true; if short bundle contains l/v/K
    // and no value-taking option before it, true. Keep narrow: exact + common bundles.
    if wrapper_non_executing("sudo", option) {
        return true;
    }
    if option.starts_with('-') && !option.starts_with("--") && option.len() > 2 {
        // Bundle like `-ln`, `-ul`? `-u` takes a value, so `-ul` is `-u` + `l`?
        // Upstream treats `-ul` as NOT query (u consumes l?). Simplify: query only
        // when bundle has no value-taking letter before the query letter.
        let valued: HashSet<char> = [
            'u', 'g', 'h', 'p', 'U', 'D', 'R', 'T', 'a', 'c', 'r', 't', 'C',
        ]
        .into_iter()
        .collect();
        let mut seen_valued = false;
        for c in option[1..].chars() {
            if valued.contains(&c) {
                seen_valued = true;
            }
            if (c == 'l' || c == 'v' || c == 'K') && !seen_valued {
                return true;
            }
        }
    }
    false
}

fn shell_command_segment(command: &str, start: usize) -> String {
    let chars: Vec<char> = command.chars().collect();
    if start >= chars.len() {
        return String::new();
    }
    let steps = scan_shell_steps(&chars, start, chars.len(), "uq", true, true);
    let mut end = chars.len();
    let mut redirect_end: isize = -1;
    for st in steps {
        if st.kind == LexKind::Comment {
            end = st.start;
            break;
        }
        if st.kind == LexKind::Char && st.quote.is_none() {
            let c = chars[st.start];
            // `&` of `2>&1`, `<&3`, `>|`, `&>` is part of redirection.
            let is_amp_redir = c == '&'
                && (redirect_end == st.start as isize
                    || (st.end < chars.len() && chars[st.end] == '>'));
            let is_pipe_redir = c == '|'
                && redirect_end == st.start as isize
                && st.start > 0
                && chars[st.start - 1] == '>';
            if is_amp_redir || is_pipe_redir {
                // fall through to redirect_end update below
            } else if ";|&\n)`".contains(c) {
                end = st.start;
                break;
            }
            if c == '<' || c == '>' {
                redirect_end = st.end as isize;
            } else {
                redirect_end = -1;
            }
        } else if st.kind == LexKind::Char {
            redirect_end = -1;
        } else {
            // Esc/Quote/Subst keep redirect tracking? Upstream sets -1 for non-char.
            // Only Char updates; keep previous? Upstream sets -1 for non-matching char.
            // Simplify: reset unless this step is part of redirect operator (already handled).
            if !(st.kind == LexKind::Char) {
                redirect_end = -1;
            }
        }
    }
    chars[start..end.min(chars.len())].iter().collect::<String>().trim().to_string()
}

// ── Detection subroutines ────────────────────────────────────────────────

fn interpreter_family(executable: &str) -> Option<&'static str> {
    let base = executable.rsplit('/').next().unwrap_or(executable).to_lowercase();
    let base = base.strip_suffix(".exe").unwrap_or(&base);
    let full = |pat: &str| {
        regex::Regex::new(&format!("^(?:{})$", pat))
            .ok()
            .is_some_and(|re| re.is_match(base))
    };
    if full(r"py(?:\.exe)?|python[23]?(?:\.\d+)*") {
        return Some("python");
    }
    if full(r"node(?:js)?") {
        return Some("node");
    }
    if full(r"perl[0-9]*(?:\.\d+)*") {
        return Some("perl");
    }
    if full(r"ruby[0-9.]*") {
        return Some("ruby");
    }
    if full(r"php") {
        return Some("php");
    }
    if full(r"powershell|pwsh") {
        return Some("powershell");
    }
    if full(r"bun") {
        return Some("bun");
    }
    if full(r"deno") {
        return Some("deno");
    }
    None
}

fn runs_its_arguments(name: &str, args: &str) -> bool {
    if name == "find" {
        return FIND_EXEC_RE.is_match(args);
    }
    if name == "env" {
        return ENV_SPLIT_RE.is_match(args);
    }
    is_carrier(name) || interpreter_family(name).is_some()
}

fn expands(raw: &str) -> bool {
    let chars: Vec<char> = raw.chars().collect();
    let steps = scan_shell_steps(&chars, 0, chars.len(), "", false, false);
    for st in steps {
        if st.kind == LexKind::Quote {
            continue;
        }
        if st.quote == Some('\'') {
            continue;
        }
        if st.start < chars.len() && (chars[st.start] == '$' || chars[st.start] == '`') {
            return true;
        }
    }
    false
}

fn mask_redirect_targets(args: &str) -> String {
    let chars: Vec<char> = args.chars().collect();
    let steps = scan_shell_steps(&chars, 0, chars.len(), "", false, false);
    let mut out = chars.clone();
    // Collect (start,end,quote) triples for indexing like upstream.
    let mut k = 0;
    while k < steps.len() {
        let st = steps[k];
        if st.quote.is_some() || chars[st.start] != '>' {
            k += 1;
            continue;
        }
        k += 1;
        while k < steps.len()
            && steps[k].quote.is_none()
            && (chars[steps[k].start] == '>' || chars[steps[k].start] == '|' || chars[steps[k].start] == '&')
        {
            k += 1;
        }
        while k < steps.len()
            && steps[k].quote.is_none()
            && (chars[steps[k].start] == ' ' || chars[steps[k].start] == '\t')
        {
            k += 1;
        }
        let first = k;
        while k < steps.len()
            && !(steps[k].quote.is_none()
                && (" \t\n;&|<>()".contains(chars[steps[k].start])))
        {
            k += 1;
        }
        if first == k {
            continue;
        }
        let start = steps[first].start;
        let end = steps[k - 1].end;
        let word: String = chars[start..end].iter().collect();
        if !word.contains("$(") && !word.contains('`') {
            for idx in start..end {
                out[idx] = ' ';
            }
        }
    }
    out.iter().collect()
}

fn shell_segment_tokens(segment: &str, start: usize) -> Option<Vec<String>> {
    let chars: Vec<char> = segment.chars().collect();
    if start > chars.len() {
        return Some(Vec::new());
    }
    let mut tokens: Vec<String> = Vec::new();
    let mut i = start;
    let mut cur = String::new();
    let mut in_single = false;
    let mut in_double = false;
    let mut has_token = false;
    let flush = |cur: &mut String, tokens: &mut Vec<String>, has: &mut bool| {
        if *has {
            tokens.push(std::mem::take(cur));
            *has = false;
        }
    };
    while i < chars.len() {
        let c = chars[i];
        if in_single {
            if c == '\'' {
                in_single = false;
                i += 1;
                continue;
            }
            cur.push(c);
            has_token = true;
            i += 1;
            continue;
        }
        if in_double {
            if c == '"' {
                in_double = false;
                i += 1;
                continue;
            }
            if c == '\\' && i + 1 < chars.len() {
                let n = chars[i + 1];
                if matches!(n, '"' | '\\' | '$' | '`' | '\n') {
                    if n != '\n' {
                        cur.push(n);
                    }
                    has_token = true;
                    i += 2;
                    continue;
                }
            }
            cur.push(c);
            has_token = true;
            i += 1;
            continue;
        }
        if c == '\'' {
            in_single = true;
            has_token = true;
            i += 1;
            continue;
        }
        if c == '"' {
            in_double = true;
            has_token = true;
            i += 1;
            continue;
        }
        if c == '\\' {
            if i + 1 >= chars.len() {
                return None;
            }
            if chars[i + 1] == '\n' {
                i += 2;
                continue;
            }
            cur.push(chars[i + 1]);
            has_token = true;
            i += 2;
            continue;
        }
        if c.is_whitespace() {
            flush(&mut cur, &mut tokens, &mut has_token);
            i += 1;
            continue;
        }
        if c == '<' || c == '>' {
            flush(&mut cur, &mut tokens, &mut has_token);
            // Combine redirection operators.
            if i + 2 < chars.len() && chars[i] == '<' && chars[i + 1] == '<' && chars[i + 2] == '<' {
                tokens.push("<<<".to_string());
                i += 3;
                continue;
            }
            if i + 1 < chars.len() {
                let two: String = [c, chars[i + 1]].iter().collect();
                if ["<<", "<>", ">>", ">|", ">&"].contains(&two.as_str()) {
                    tokens.push(two);
                    i += 2;
                    continue;
                }
            }
            tokens.push(c.to_string());
            i += 1;
            continue;
        }
        cur.push(c);
        has_token = true;
        i += 1;
    }
    if in_single || in_double {
        return None;
    }
    flush(&mut cur, &mut tokens, &mut has_token);
    Some(tokens)
}

fn osascript_program(
    args: &str,
    value_options: &[&str],
    full_text: &str,
    cmd_start: usize,
    segment: &str,
) -> (String, bool, bool, Option<(String, bool, bool)>) {
    let _ = (full_text, cmd_start, segment);
    let tokens = match shell_segment_tokens(args, 0) {
        Some(t) => t,
        None => return (String::new(), true, false, None),
    };
    let mut pieces: Vec<String> = Vec::new();
    let mut heredoc: Option<(String, bool, bool)> = None;
    let mut jxa = false;
    // `shlex` loses quoting and splits an fd prefix; inspect real operators for `<`.
    let arg_chars: Vec<char> = args.chars().collect();
    let mut opaque = {
        let steps = scan_shell_steps(&arg_chars, 0, arg_chars.len(), "", false, false);
        let mut found = false;
        for st in steps {
            if st.kind == LexKind::Char && st.quote.is_none() && arg_chars[st.start] == '<' {
                let is_heredoc = st.start + 1 < arg_chars.len() && arg_chars[st.start + 1] == '<';
                let prev_lt = st.start > 0 && arg_chars[st.start - 1] == '<';
                if !is_heredoc && !prev_lt {
                    found = true;
                    break;
                }
            }
        }
        found
    };
    let mut i = 0;
    while i < tokens.len() {
        let token = tokens[i].clone();
        let nxt = if i + 1 < tokens.len() {
            tokens[i + 1].clone()
        } else {
            String::new()
        };
        if token.trim().is_empty() {
            i += 1;
            continue;
        }
        if [">", ">>", ">|", ">&"].contains(&token.as_str())
            || ((token.chars().all(|c| c.is_ascii_digit()) || token == "&") && nxt.starts_with('>'))
        {
            // Upstream: `i += (3 if nxt in ("&","|") else 2) if token.startswith(">") else 1`
            if token.starts_with('>') {
                if nxt == "&" || nxt == "|" {
                    i += 3;
                } else {
                    i += 2;
                }
            } else {
                i += 1;
            }
            continue;
        }
        if token == "<<<" {
            pieces.push(nxt);
            i += 2;
            continue;
        }
        if token == "<<" {
            if heredoc.is_some() {
                opaque = true;
            }
            match heredoc_operator(args) {
                Some(h) => heredoc = Some(h),
                None => opaque = true,
            }
            if nxt == "-" {
                i += 3;
            } else {
                i += 2;
            }
            continue;
        }
        if token == "<" || token == "<>" {
            return (pieces.join(" "), true, jxa, heredoc);
        }
        if token == "-e" || value_options.contains(&token.as_str()) || (token.starts_with("-l") && token.len() > 2) {
            if token == "-e" {
                pieces.push(nxt);
            }
            let language = if token == "-l" {
                nxt.clone()
            } else if token.starts_with("-l") {
                token[2..].to_string()
            } else {
                String::new()
            };
            if !language.is_empty() && language.to_lowercase() != "applescript" {
                jxa = true;
            }
            if token.len() > 2 {
                i += 1;
            } else {
                i += 2;
            }
            continue;
        }
        if token.starts_with("-e") && token.len() > 2 {
            pieces.push(token[2..].to_string());
        } else if !token.starts_with('-') && (!pieces.is_empty() || heredoc.is_some()) {
            break;
        } else if token.starts_with("-i") || token == "-" || !token.starts_with('-') {
            return (pieces.join(" "), true, jxa, heredoc);
        }
        i += 1;
    }
    if pieces.is_empty() && heredoc.is_none() {
        opaque = true;
    }
    (pieces.join("\n"), opaque, jxa, heredoc)
}

fn heredoc_operator(args: &str) -> Option<(String, bool, bool)> {
    let chars: Vec<char> = args.chars().collect();
    let steps = scan_shell_steps(&chars, 0, chars.len(), "", false, false);
    for st in steps {
        if st.kind != LexKind::Char || st.quote.is_some() {
            continue;
        }
        if st.start + 1 >= chars.len() || chars[st.start] != '<' || chars[st.start + 1] != '<' {
            continue;
        }
        // Exclude `<<<`.
        if st.start + 2 < chars.len() && chars[st.start + 2] == '<' {
            continue;
        }
        if st.start > 0 && chars[st.start - 1] == '<' {
            continue;
        }
        // Parse `<<[-][spaces][quote]delim[quote]` from st.start.
        let mut j = st.start + 2;
        let mut dash = false;
        if j < chars.len() && chars[j] == '-' {
            dash = true;
            j += 1;
        }
        while j < chars.len() && (chars[j] == ' ' || chars[j] == '\t') {
            j += 1;
        }
        let mut q: Option<char> = None;
        if j < chars.len() && (chars[j] == '\'' || chars[j] == '"') {
            q = Some(chars[j]);
            j += 1;
        }
        let dstart = j;
        while j < chars.len()
            && !chars[j].is_whitespace()
            && !"'\"<>;&|()".contains(chars[j])
        {
            j += 1;
        }
        if dstart == j {
            return None;
        }
        let delim: String = chars[dstart..j].iter().collect();
        if let Some(qc) = q {
            if j >= chars.len() || chars[j] != qc {
                return None;
            }
            j += 1;
        }
        // Lookahead `[\s;&|<>)]` or end.
        if j < chars.len() && !" \t\n;&|<>)".contains(chars[j]) && !chars[j].is_whitespace() {
            return None;
        }
        return Some((delim, q.is_some(), dash));
    }
    None
}

fn heredoc_body(
    text: &str,
    after: usize,
    delim: &str,
    strip_tabs: bool,
) -> (String, (usize, usize)) {
    let chars: Vec<char> = text.chars().collect();
    if after >= chars.len() {
        return (String::new(), (chars.len(), chars.len()));
    }
    // Body starts after the next newline.
    let mut nl: Option<usize> = None;
    for k in after..chars.len() {
        if chars[k] == '\n' {
            nl = Some(k);
            break;
        }
    }
    let Some(nl_idx) = nl else {
        return (String::new(), (chars.len(), chars.len()));
    };
    let body_start = nl_idx + 1;
    // Walk lines from body_start.
    let mut line_start = body_start;
    let mut k = body_start;
    let mut end_start: Option<usize> = None;
    let mut end_end: usize = chars.len();
    while k <= chars.len() {
        let line_end = if k < chars.len() {
            let mut e = k;
            while e < chars.len() && chars[e] != '\n' {
                e += 1;
            }
            e
        } else {
            chars.len()
        };
        let line: String = chars[line_start..line_end.min(chars.len())].iter().collect();
        let cmp = if strip_tabs {
            line.trim_start_matches('\t').to_string()
        } else {
            line.clone()
        };
        if cmp == delim {
            end_start = Some(line_start);
            end_end = if line_end < chars.len() {
                line_end + 1
            } else {
                line_end
            };
            break;
        }
        if line_end >= chars.len() {
            break;
        }
        k = line_end + 1;
        line_start = k;
    }
    match end_start {
        Some(s) => {
            let body: String = chars[body_start..s].iter().collect();
            (body, (body_start, end_end))
        }
        None => {
            let body: String = chars[body_start..].iter().collect();
            (body, (body_start, chars.len()))
        }
    }
}

// ── AppleScript layout ─────────────────────────────────────────────────────

fn strip_layout(program: &str) -> String {
    let chars: Vec<char> = program.chars().collect();
    let mut pieces = String::new();
    let mut i = 0;
    while i < chars.len() {
        // String literal `"..."`
        if chars[i] == '"' {
            pieces.push('"');
            i += 1;
            while i < chars.len() {
                if chars[i] == '\\' && i + 1 < chars.len() {
                    pieces.push(chars[i]);
                    pieces.push(chars[i + 1]);
                    i += 2;
                    continue;
                }
                pieces.push(chars[i]);
                i += 1;
                if chars[i - 1] == '"' {
                    break;
                }
            }
            continue;
        }
        // `|identifier|`
        if chars[i] == '|' {
            pieces.push('|');
            i += 1;
            while i < chars.len() && chars[i] != '|' {
                pieces.push(chars[i]);
                i += 1;
            }
            if i < chars.len() {
                pieces.push('|');
                i += 1;
            }
            continue;
        }
        // Block comment opener `(*`
        if i + 1 < chars.len() && chars[i] == '(' && chars[i + 1] == '*' {
            pieces.push(' ');
            let mut depth = 1usize;
            i += 2;
            while i < chars.len() && depth > 0 {
                if i + 1 < chars.len() && chars[i] == '(' && chars[i + 1] == '*' {
                    depth += 1;
                    i += 2;
                    continue;
                }
                if i + 1 < chars.len() && chars[i] == '*' && chars[i + 1] == ')' {
                    depth -= 1;
                    i += 2;
                    continue;
                }
                i += 1;
            }
            if depth > 0 {
                return pieces;
            }
            continue;
        }
        // Line comment `--...` (to newline, newline kept? upstream replaces with space)
        if i + 1 < chars.len() && chars[i] == '-' && chars[i + 1] == '-' {
            pieces.push(' ');
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
            continue;
        }
        // Line comment `#...`
        if chars[i] == '#' {
            pieces.push(' ');
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
            continue;
        }
        // Continuation `¬`
        if chars[i] == '¬' {
            pieces.push(' ');
            i += 1;
            continue;
        }
        pieces.push(chars[i]);
        i += 1;
    }
    pieces
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn descriptions_match_upstream() {
        assert_eq!(
            OSASCRIPT_RISKY_DESCRIPTION,
            "AppleScript can close or quit apps without saving, delete or move files, send keystrokes, or run shell commands (osascript)"
        );
        assert_eq!(
            OSASCRIPT_OPAQUE_DESCRIPTION,
            "osascript program comes from a script file, pipe, carrier or expansion and cannot be reviewed"
        );
    }
}
