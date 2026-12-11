//! What an MCP consent row will run or contact, worded for the card.
//!
//! PARITY: `tools/connectors/mcp_launch.py` @ a6d60ed (303 LOC, ported 1:1
//! for observable behavior).
//!
//! Install reads the catalog manifest's transport; enable and authorize read
//! the configured `mcp_servers` entry. The line is display-only and never
//! carries env values or headers. The whole command is on the line, never
//! cut; a value is masked only when its own name says it is secret, never a
//! positional, short flag, package, image, script or URL path. Invisible,
//! reordering and combining code points show as escapes.
//!
//! PORT SEAMS (deferred, no behavior change for representable inputs):
//! - `hermes_cli.mcp_catalog.get_entry` / `installed_servers` are an
//!   injectable [`CatalogLookup`]; tests stand in with a fake entry map,
//!   mirroring the upstream `unittest.mock.patch` hooks. Production wires
//!   the real catalog when that crate lands.
//! - `agent.redact.sanitize_command_for_display`
//!   (`agent/redact_approval_display.py` @ a6d60ed) is inlined here as a
//!   private helper; `agent.redact_headers.SECRET_HEADER_NAME_LIST` is
//!   inlined as [`SECRET_HEADER_NAME_LIST`]. No new dependency.
//! - Upstream `Any` coercions (`str(a)`, `isinstance` guards, non-dict env)
//!   are Rust types: non-string argv/env cannot be constructed, so those
//!   arms are unrepresentable rather than branched.

use std::collections::BTreeMap;

use fancy_regex::Regex as FancyRegex;
use once_cell::sync::Lazy;
use regex::Regex;

/// API-key style header names from `agent/redact_headers.py` @ a6d60ed.
pub const SECRET_HEADER_NAME_LIST: &[&str] = &[
    "x-api-key",
    "x-goog-api-key",
    "api-key",
    "apikey",
    "x-api-token",
    "x-auth-token",
    "x-access-token",
];

static SECRET_NAME_RE: Lazy<FancyRegex> = Lazy::new(|| {
    FancyRegex::new(
        r"(?:token|secret|passw(?:or)?d|api-?key|credentials?|private-?key|bearer)(?=-|$)|(?:^|-)auth(?:orization)?(?=-|$)|^(?:pass|pwd)$",
    )
    .expect("secret name re")
});
static NOT_A_VALUE_RE: Lazy<FancyRegex> = Lazy::new(|| {
    FancyRegex::new(
        r"-(?:file|path|dir|env|var|name|url|uri|stdin|prompt|type|mode|method|scheme|helper|cmd|command)$|^(?:no|disable|enable|skip|use|with|without)-",
    )
    .expect("not-a-value re")
});
static ASSIGN_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?s)^([^\s=]*?)([A-Za-z_][A-Za-z0-9_]*)=(.*)$").expect("assign re")
});
static INTERPRETER_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(
        r"(?i)^(?:sh|bash|zsh|dash|ksh|mksh|ash|fish|csh|tcsh|rc|python[\d.]*|pypy[\d.]*|node(?:js)?|deno|bun|tsx|ts-node|ruby|perl[\d.]*|php[\d.]*|lua(?:jit)?|pwsh|powershell|osascript|tclsh|r|rscript|elixir)(?:\.exe)?$",
    )
    .expect("interpreter re")
});
static INLINE_CODE_FLAG_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?is)^(-[ceEpr]|--eval|--print|--?command)(=?)(.*)$")
        .expect("inline code flag re")
});
static SECRET_ENV_RE: Lazy<FancyRegex> = Lazy::new(|| {
    FancyRegex::new(
        r"(?i)TOKEN|SECRET|PASSW(?:OR)?D|API_?KEY|AUTH(?!OR(?!IZ))|CREDENTIAL|PRIVATE_?KEY",
    )
    .expect("secret env re")
});
static SECRET_HEADER_ARG_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(
        r"(?is)^((?:--header[=:]?|-H)?[ \t]*(?:(?:proxy-)?authorization[ \t]*:[ \t]*(?:(?:bearer|basic|token|digest)[ \t]+)?|(?:x-goog-api-key|x-access-token|x-auth-token|x-api-token|x-api-key|api-key|cookie|apikey)[ \t]*:[ \t]*))(\S.*)$",
    )
    .expect("secret header arg re")
});
static LONG_FLAG_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^--([^=:]+)([=:]?)").expect("long flag re"));
static URL_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"\b[A-Za-z][A-Za-z0-9+.-]*://[^\s]+").expect("url re")
});
static NEEDS_QUOTE_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r#"[\s'"\\;|&$`<>(){}]"#).expect("needs quote re"));

static RE_C: Lazy<Regex> = Lazy::new(|| Regex::new(r"\p{C}").expect("cat C"));
static RE_Z: Lazy<Regex> = Lazy::new(|| Regex::new(r"\p{Z}").expect("cat Z"));
static RE_MN: Lazy<Regex> = Lazy::new(|| Regex::new(r"\p{Mn}").expect("cat Mn"));
static RE_ME: Lazy<Regex> = Lazy::new(|| Regex::new(r"\p{Me}").expect("cat Me"));
static RE_MC: Lazy<Regex> = Lazy::new(|| Regex::new(r"\p{Mc}").expect("cat Mc"));
static RE_ZL: Lazy<Regex> = Lazy::new(|| Regex::new(r"\p{Zl}").expect("cat Zl"));
static RE_ZP: Lazy<Regex> = Lazy::new(|| Regex::new(r"\p{Zp}").expect("cat Zp"));

/// Commands that run a following command; the real command is found past them.
const WRAPPERS: &[&str] = &[
    "env", "sudo", "doas", "nohup", "setsid", "nice", "ionice", "time", "timeout", "stdbuf",
    "command", "exec", "busybox", "chroot", "xargs", "uv", "uvx", "npx", "pnpm", "bunx", "pipx",
    "poetry", "yarn",
];

fn is_cat_c(ch: char) -> bool {
    let s = ch.to_string();
    RE_C.is_match(&s)
}
fn is_cat_z(ch: char) -> bool {
    let s = ch.to_string();
    RE_Z.is_match(&s)
}
fn is_mn(ch: char) -> bool {
    RE_MN.is_match(&ch.to_string())
}
fn is_me(ch: char) -> bool {
    RE_ME.is_match(&ch.to_string())
}
fn is_mn_me_mc(ch: char) -> bool {
    let s = ch.to_string();
    RE_MN.is_match(&s) || RE_ME.is_match(&s) || RE_MC.is_match(&s)
}
fn is_zl_zp(ch: char) -> bool {
    let s = ch.to_string();
    RE_ZL.is_match(&s) || RE_ZP.is_match(&s)
}

/// Python `str.isprintable`: ASCII space stays printable; any Other/Separator
/// category does not. Combining marks stay printable here (they are hidden
/// by the explicit Mn/Me/Mc arm in [`is_hidden`], matching upstream).
fn py_isprintable(ch: char) -> bool {
    if ch == ' ' {
        return true;
    }
    !(is_cat_c(ch) || is_cat_z(ch))
}

/// True when a flag's or query parameter's own name says its value is secret.
fn is_secret_name(name: &str) -> bool {
    let chars: Vec<char> = name.chars().collect();
    let mut folded = String::with_capacity(name.len() + 4);
    for (i, &ch) in chars.iter().enumerate() {
        if i > 0 && ch.is_ascii_uppercase() {
            let prev = chars[i - 1];
            if prev.is_ascii_lowercase() || prev.is_ascii_digit() {
                folded.push('-');
            }
        }
        folded.push(ch);
    }
    let norm = folded.to_lowercase().replace('_', "-").replace('.', "-");
    let secret = SECRET_NAME_RE.is_match(&norm).unwrap_or(false);
    secret && !NOT_A_VALUE_RE.is_match(&norm).unwrap_or(false)
}

/// `(shown, mask_next)` for one argv entry.
fn mask_arg(arg: &str, interpreter: bool) -> (String, bool) {
    if let Some(caps) = SECRET_HEADER_ARG_RE.captures(arg) {
        let head = caps.get(1).map(|m| m.as_str()).unwrap_or("");
        let value = caps.get(2).map(|m| m.as_str()).unwrap_or("");
        if is_plain_header_value(value) {
            return (format!("{head}***"), false);
        }
    }
    if arg.starts_with("--") {
        if let Some(caps) = LONG_FLAG_RE.captures(arg) {
            let name = caps.get(1).map(|m| m.as_str()).unwrap_or("");
            let sep = caps.get(2).map(|m| m.as_str()).unwrap_or("");
            if is_secret_name(name) {
                if sep.is_empty() {
                    return (arg.to_string(), !interpreter);
                }
                let full = caps.get(0).map(|m| m.as_str()).unwrap_or(arg);
                return (format!("{full}***"), false);
            }
            if !sep.is_empty() {
                let end = caps.get(0).map(|m| m.end()).unwrap_or(arg.len());
                let prefix = caps.get(0).map(|m| m.as_str()).unwrap_or("");
                return (
                    format!("{prefix}{}", mask_assignment(&arg[end..], true)),
                    false,
                );
            }
        }
        return (arg.to_string(), false);
    }
    (mask_assignment(arg, false), false)
}

/// A `KEY=VALUE` whose key names a secret, with the value masked.
fn mask_assignment(text: &str, force: bool) -> String {
    let Some(caps) = ASSIGN_RE.captures(text) else {
        return text.to_string();
    };
    let pre = caps.get(1).map(|m| m.as_str()).unwrap_or("");
    let key = caps.get(2).map(|m| m.as_str()).unwrap_or("");
    let value = caps.get(3).map(|m| m.as_str()).unwrap_or("");
    if SECRET_ENV_RE.is_match(key).unwrap_or(false) && (force || is_plain_value(value)) {
        return format!("{pre}{key}=***");
    }
    text.to_string()
}

/// Only a data-only value is masked bare; code-shaped values stay visible.
fn is_plain_value(v: &str) -> bool {
    !v.is_empty()
        && v.chars().all(|c| {
            !c.is_whitespace()
                && !matches!(
                    c,
                    ';' | '|' | '&'
                        | '$' | '`'
                        | '<' | '>'
                        | '(' | ')'
                        | '{' | '}'
                        | '\'' | '"'
                        | '\\'
                )
        })
}

/// A header value is masked whole; a line break or control keeps it visible.
fn is_plain_header_value(v: &str) -> bool {
    !v.is_empty()
        && v.chars().all(|c| {
            let o = c as u32;
            !(o <= 0x1f || o == 0x7f)
        })
}

fn is_interpreter(word: &str) -> bool {
    let base = word.rsplit(&['/', '\\'][..]).next().unwrap_or(word);
    INTERPRETER_RE.is_match(base)
}

/// Whether the command that actually runs is an interpreter, past wrappers.
fn effective_is_interpreter(command: &str, args: &[String]) -> bool {
    if is_interpreter(command) {
        return true;
    }
    let base = command
        .rsplit(&['/', '\\'][..])
        .next()
        .unwrap_or(command);
    if !WRAPPERS.contains(&base) {
        return false;
    }
    args.iter()
        .any(|a| !a.starts_with('-') && !a.contains('=') && is_interpreter(a))
}

fn mask_flag_values(command: &str, args: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::with_capacity(args.len());
    let mut interp = is_interpreter(command);
    let allow_env_force = !effective_is_interpreter(command, args);
    let mut code_next = false;
    let mut mask_next = false;
    let mut env_next = false;
    for arg in args {
        if code_next {
            out.push(arg.clone());
            code_next = false;
            interp = false;
            continue;
        }
        if mask_next {
            mask_next = false;
            if !arg.starts_with('-') {
                out.push("***".to_string());
                continue;
            }
        }
        if env_next {
            out.push(mask_assignment(arg, true));
            env_next = false;
            continue;
        }
        if interp {
            if let Some(caps) = INLINE_CODE_FLAG_RE.captures(arg) {
                let g2 = caps.get(2).map(|m| m.as_str()).unwrap_or("");
                let g3 = caps.get(3).map(|m| m.as_str()).unwrap_or("");
                out.push(arg.clone());
                code_next = g2.is_empty() && g3.is_empty();
                interp = code_next;
                continue;
            }
        }
        if interp && !arg.starts_with('-') {
            interp = false;
        }
        if allow_env_force && (arg == "-e" || arg == "--env") {
            out.push(arg.clone());
            env_next = true;
            continue;
        }
        let (shown, next) = mask_arg(arg, interp);
        out.push(shown);
        mask_next = next;
    }
    out
}

fn mask_query_pair(pair: &str) -> String {
    match pair.find('=') {
        Some(idx) => {
            let (key, _) = pair.split_at(idx);
            if key.eq_ignore_ascii_case("key") || is_secret_name(key) {
                return format!("{key}=***");
            }
            pair.to_string()
        }
        None => pair.to_string(),
    }
}

/// A userinfo password and secret-named query values become `***`.
fn mask_url(url: &str) -> String {
    let (head, sep, rest) = match url.find("://") {
        Some(i) => (&url[..i], "://", &url[i + 3..]),
        None => return url.to_string(),
    };
    let (rest, hash, fragment) = match rest.find('#') {
        Some(i) => (&rest[..i], "#", &rest[i + 1..]),
        None => (rest, "", ""),
    };
    let (rest, qmark, query) = match rest.find('?') {
        Some(i) => (&rest[..i], "?", &rest[i + 1..]),
        None => (rest, "", ""),
    };
    let (authority, slash, path) = match rest.find('/') {
        Some(i) => (&rest[..i], "/", &rest[i + 1..]),
        None => (rest, "", ""),
    };
    let mut authority = authority.to_string();
    if let Some(at) = authority.rfind('@') {
        let userinfo = authority[..at].to_string();
        let host = authority[at + 1..].to_string();
        if userinfo.contains(':') {
            let user = userinfo.split(':').next().unwrap_or("");
            authority = format!("{user}:***@{host}");
        }
    }
    let mut out = format!("{head}{sep}{authority}{slash}{path}");
    if !qmark.is_empty() {
        let masked: Vec<String> = query.split('&').map(mask_query_pair).collect();
        out.push('?');
        out.push_str(&masked.join("&"));
    }
    if !hash.is_empty() {
        out.push('#');
        out.push_str(fragment);
    }
    out
}

// --- approval-display sanitizer (agent/redact_approval_display.py @ a6d60ed)

fn is_blank_glyph(ch: char) -> bool {
    matches!(
        ch,
        '\u{034f}'
            | '\u{115f}'
            | '\u{1160}'
            | '\u{17b4}'
            | '\u{17b5}'
            | '\u{180b}'
            | '\u{180c}'
            | '\u{180d}'
            | '\u{180f}'
            | '\u{2800}'
            | '\u{3164}'
            | '\u{ffa0}'
            | '\u{fe00}'..='\u{fe0f}'
            | '\u{e0100}'..='\u{e01ef}'
    )
}

fn is_approval_space(ch: char) -> bool {
    matches!(
        ch,
        ' ' | '\t'
            | '\u{a0}'
            | '\u{1680}'
            | '\u{2000}'..='\u{200a}'
            | '\u{202f}'
            | '\u{205f}'
            | '\u{3000}'
    )
}

/// Python `unicode_escape` for one char (`\r` keeps its short escape).
fn unicode_escape(ch: char) -> String {
    if ch == '\r' {
        return "\\r".to_string();
    }
    let o = ch as u32;
    if o <= 0xff {
        format!("\\x{o:02x}")
    } else if o <= 0xffff {
        format!("\\u{o:04x}")
    } else {
        format!("\\U{o:08x}")
    }
}

fn escape_approval_run(run: &str) -> String {
    let mut out = String::with_capacity(run.len());
    let mut chars = run.chars().peekable();
    while let Some(ch) = chars.next() {
        let mut n = 1usize;
        while chars.peek() == Some(&ch) {
            chars.next();
            n += 1;
        }
        let hidden = is_blank_glyph(ch) || is_cat_c(ch) || is_zl_zp(ch);
        if !hidden {
            for _ in 0..n {
                out.push(ch);
            }
        } else {
            let esc = unicode_escape(ch);
            if n >= 4 {
                out.push_str(&format!("⟨{esc} ×{n}⟩"));
            } else {
                for _ in 0..n {
                    out.push_str(&esc);
                }
            }
        }
    }
    out
}

fn is_approval_visible_ascii(ch: char) -> bool {
    matches!(ch, '\x20'..='\x7e' | '\t' | '\n')
}

/// Make hidden content in an approval-prompt string visible.
fn sanitize_command_for_display(text: &str) -> String {
    if text.is_empty() {
        return String::new();
    }
    // Non-ASCII/control runs become visible escapes.
    let mut staged = String::with_capacity(text.len());
    let mut run = String::new();
    let flush = |staged: &mut String, run: &mut String| {
        if !run.is_empty() {
            staged.push_str(&escape_approval_run(run));
            run.clear();
        }
    };
    for ch in text.chars() {
        if is_approval_visible_ascii(ch) {
            flush(&mut staged, &mut run);
            staged.push(ch);
        } else {
            run.push(ch);
        }
    }
    flush(&mut staged, &mut run);
    // 3+ consecutive blank/whitespace-only lines collapse to a marker.
    let collapsed = collapse_blank_lines(&staged);
    // Mid-line runs of 21+ (after visible text) and line-leading runs of
    // 65+ collapse to a marker.
    collapse_padding(&collapsed)
}

fn collapse_blank_lines(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0usize;
    while i < chars.len() {
        if chars[i] == '\n' {
            let mut j = i + 1;
            let mut groups = 0usize;
            let mut newlines = 1usize;
            loop {
                let mut k = j;
                while k < chars.len() && is_approval_space(chars[k]) && chars[k] != '\n' {
                    k += 1;
                }
                if k < chars.len() && chars[k] == '\n' {
                    groups += 1;
                    newlines += 1;
                    j = k + 1;
                } else {
                    break;
                }
            }
            if groups >= 3 {
                out.push('\n');
                out.push_str(&format!("⟨+{} blank lines⟩", newlines - 1));
                out.push('\n');
                i = j;
                continue;
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

fn collapse_padding(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0usize;
    while i < chars.len() {
        if is_approval_space(chars[i]) && chars[i] != '\n' {
            let start = i;
            while i < chars.len() && is_approval_space(chars[i]) && chars[i] != '\n' {
                i += 1;
            }
            let len = i - start;
            let at_line_start = start == 0 || chars[start - 1] == '\n';
            let prev_visible = !at_line_start && !chars[start - 1].is_whitespace();
            if (prev_visible && len >= 21) || (at_line_start && len >= 65) {
                out.push_str(&format!(" ⟨+{len} whitespace chars⟩ "));
                continue;
            }
            for k in start..i {
                out.push(chars[k]);
            }
            continue;
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

// --- visible / scrub / word

fn escape_composing(ch: char) -> String {
    if ch == '\u{fffc}' || is_mn(ch) || is_me(ch) {
        unicode_escape(ch)
    } else {
        ch.to_string()
    }
}

/// Every control, format, separator and combining code point as an escape.
fn visible(text: &str) -> String {
    let translated = text.replace('\t', "\\t").replace('\n', "\\n");
    let shown = sanitize_command_for_display(&translated);
    if shown.is_ascii() {
        shown
    } else {
        shown.chars().map(escape_composing).collect::<String>()
    }
}

/// One value as written (spaces kept), named secrets in URLs masked.
pub fn scrub(text: &str) -> String {
    let replaced = URL_RE
        .replace_all(text, |caps: &regex::Captures| {
            mask_url(caps.get(0).map(|m| m.as_str()).unwrap_or(""))
        })
        .into_owned();
    visible(&replaced)
}

/// A control, format, non-space separator or combining code point.
fn is_hidden(ch: char) -> bool {
    if ch == '\u{fffc}' || is_mn_me_mc(ch) {
        return true;
    }
    !py_isprintable(ch)
}

fn escape_cp(ch: char) -> String {
    match ch {
        '\n' => "\\n".to_string(),
        '\t' => "\\t".to_string(),
        '\r' => "\\r".to_string(),
        _ => unicode_escape(ch),
    }
}

/// An arg holding hidden code points as a bash `$'…'` word.
fn ansi_c_quote(text: &str) -> String {
    let mut body = String::with_capacity(text.len() + 2);
    for c in text.chars() {
        if c == '\\' {
            body.push_str("\\\\");
        } else if is_hidden(c) {
            body.push_str(&escape_cp(c));
        } else {
            body.push(c);
        }
    }
    format!("$'{}'", body.replace('\'', "\\'"))
}

/// Python `shlex.quote`.
fn shlex_quote(s: &str) -> String {
    if s.is_empty() {
        return "''".to_string();
    }
    if s.chars().all(|c| matches!(
        c,
        'a'..='z' | 'A'..='Z' | '0'..='9' | '@' | '%' | '_' | '+' | '=' | ':' | ',' | '.' | '/' | '-'
    )) {
        return s.to_string();
    }
    format!("'{}'", s.replace('\'', "'\"'\"'"))
}

/// One argv entry as one shell word.
fn word(arg: &str) -> String {
    let shown = URL_RE
        .replace_all(arg, |caps: &regex::Captures| {
            mask_url(caps.get(0).map(|m| m.as_str()).unwrap_or(""))
        })
        .into_owned();
    if shown.chars().any(is_hidden) {
        return ansi_c_quote(&shown);
    }
    if shown.is_empty() || NEEDS_QUOTE_RE.is_match(&shown) {
        return shlex_quote(&shown);
    }
    shown
}

fn env_keys(env: &BTreeMap<String, String>) -> Vec<String> {
    env.keys()
        .filter(|k| !k.trim().is_empty())
        .map(|k| scrub(k))
        .collect()
}

// --- launch_target / launch_for

/// The consent-card line: `remote` names a URL, `stdio` names argv.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LaunchKind {
    Remote,
    Stdio,
}

impl LaunchKind {
    /// `"remote"` or `"stdio"`.
    pub fn as_str(&self) -> &'static str {
        match self {
            LaunchKind::Remote => "remote",
            LaunchKind::Stdio => "stdio",
        }
    }
}

/// `{"kind", "target"}` plus `env` (names only) and `cwd` for stdio rows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaunchTarget {
    /// Remote URL vs stdio argv.
    pub kind: LaunchKind,
    /// Display-only line; never carries env values or headers.
    pub target: String,
    /// Child env names only, sorted; absent when the entry sets none.
    pub env: Option<Vec<String>>,
    /// Working directory word; absent when the entry sets none.
    pub cwd: Option<String>,
}

/// Upstream `args: Any`: `None`, a bare string (one argument), or a list.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum LaunchArgs {
    /// `None` / missing: no arguments.
    #[default]
    None,
    /// A bare string `args` is one argument, not a char sequence.
    Single(String),
    /// A sequence of arguments.
    List(Vec<String>),
}

/// `{"kind": "remote"|"stdio", "target": text}`, plus `env`/`cwd` for stdio.
pub fn launch_target(
    url: Option<&str>,
    command: Option<&str>,
    args: &LaunchArgs,
    env: Option<&BTreeMap<String, String>>,
    cwd: Option<&str>,
) -> Option<LaunchTarget> {
    if let Some(u) = url {
        if !u.trim().is_empty() {
            return Some(LaunchTarget {
                kind: LaunchKind::Remote,
                target: scrub(u.trim()),
                env: None,
                cwd: None,
            });
        }
    }
    let cmd = match command {
        Some(c) if !c.trim().is_empty() => c,
        _ => return None,
    };
    let argv: Vec<String> = match args {
        LaunchArgs::None => Vec::new(),
        LaunchArgs::Single(s) => vec![s.clone()],
        LaunchArgs::List(v) => v.clone(),
    };
    let shown = mask_flag_values(cmd, &argv);
    let mut parts: Vec<String> = Vec::with_capacity(1 + shown.len());
    parts.push(word(cmd));
    for a in &shown {
        parts.push(word(a));
    }
    let mut out = LaunchTarget {
        kind: LaunchKind::Stdio,
        target: parts.join(" "),
        env: None,
        cwd: None,
    };
    if let Some(e) = env {
        let keys = env_keys(e);
        if !keys.is_empty() {
            out.env = Some(keys);
        }
    }
    if let Some(c) = cwd {
        if !c.trim().is_empty() {
            out.cwd = Some(word(c));
        }
    }
    Some(out)
}

/// Catalog transport for an `install` row (manifest `transport` block).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CatalogTransport {
    /// HTTP transport URL; `None` for stdio entries.
    pub url: Option<String>,
    /// Stdio command; `None` for remote entries.
    pub command: Option<String>,
    /// Stdio arguments.
    pub args: Vec<String>,
    /// Static stdio env (values never reach the card).
    pub env: BTreeMap<String, String>,
}

/// Configured `mcp_servers.<name>` entry for enable/authorize rows.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InstalledServer {
    /// Remote URL when the entry is a remote server.
    pub url: Option<String>,
    /// Stdio command when the entry spawns locally.
    pub command: Option<String>,
    /// Entry args (a bare string counts as one argument upstream).
    pub args: LaunchArgs,
    /// Extra child env (names only reach the card).
    pub env: Option<BTreeMap<String, String>>,
    /// Entry working directory.
    pub cwd: Option<String>,
}

/// Catalog/config reader seam for [`launch_for`].
pub trait CatalogLookup {
    /// Manifest transport for `install` rows (`None` when unreadable).
    fn get_entry(&self, name: &str) -> Option<CatalogTransport>;
    /// Configured entry for enable/authorize rows.
    fn installed_server(&self, name: &str) -> Option<InstalledServer>;
}

/// The line for one MCP row; `None` when nothing readable resolves.
pub fn launch_for(
    lookup: &dyn CatalogLookup,
    action: &str,
    name: &str,
) -> Option<LaunchTarget> {
    if action == "install" {
        let entry = lookup.get_entry(name)?;
        let args = LaunchArgs::List(entry.args.clone());
        return launch_target(
            entry.url.as_deref(),
            entry.command.as_deref(),
            &args,
            if entry.env.is_empty() {
                None
            } else {
                Some(&entry.env)
            },
            None,
        );
    }
    let cfg = lookup.installed_server(name)?;
    launch_target(
        cfg.url.as_deref(),
        cfg.command.as_deref(),
        &cfg.args,
        cfg.env.as_ref(),
        cfg.cwd.as_deref(),
    )
}
