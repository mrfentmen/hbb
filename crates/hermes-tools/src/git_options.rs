//! Git global-option grammar for the destructive-git approval rules.
//!
//! PARITY: `approval/detection/git_options.py` @ a6d60ed (52 LOC, ported 1:1).
//!
//! The rules in `approval/detection/patterns.py` match the SUBCOMMAND past
//! git's global options (`git -C <dir> reset --hard`); `join_escaped_word_chars`
//! feeds its escaped-separator variant. Upstream builds the grammar as module
//! constants; here each composite is a function returning the same bytes
//! (rebuilt per call — this module is tiny and call sites cache the compiled
//! regex). `GIT_NO_VALUE` and `GIT_SUBST_DEPTH` are constants.
//!
//! Upstream `re` semantics need `fancy-regex` downstream: the grammar uses
//! atomic groups (`(?>...)`), possessive quantifiers (`++`, `*+`) and
//! lookarounds, which the std `regex` crate rejects. Compile these fragments
//! with `fancy_regex::Regex`.
//!
//! DOCUMENTED DIVERGENCES: none in behavior. `join_escaped_word_chars` is a
//! hand-rolled lexer instead of `re.sub`, with identical observable behavior
//! (see its doc comment for the edge rules).

/// Nesting depth of `$(...)` inside a git option value (`-C $(realpath $(pwd))`).
///
/// PARITY: `_GIT_SUBST_DEPTH = 4`.
pub const GIT_SUBST_DEPTH: usize = 4;

/// Options that never take a value (`--no-pager`, `--bare`, `-p`, ...).
///
/// PARITY: `_GIT_NO_VALUE`.
pub const GIT_NO_VALUE: &str = r#"(?:--no-pager|--paginate|--bare|--no-replace-objects|--no-lazy-fetch|--no-optional-locks|--no-advice|--(?:literal|glob|noglob|icase)-pathspecs|--(?:html|man|info)-path|--version|--help|-[pPvh])"#;

/// A `$(...)` group, nested up to [`GIT_SUBST_DEPTH`] levels.
///
/// PARITY: `_GIT_PARENS`, built by the same loop (base `\([^()\n]*\)`,
/// then `GIT_SUBST_DEPTH - 1` wraps of `\((?>[^()\n]|<prev>)*+\)`).
pub fn git_parens() -> String {
    let mut parens = String::from(r"\([^()\n]*\)");
    for _ in 0..GIT_SUBST_DEPTH - 1 {
        parens = format!(r"\((?>[^()\n]|{parens})*+\)");
    }
    parens
}

/// One shell word: double/single-quoted run, `$(...)`, backtick run, or plain.
///
/// A word may hold quoted runs (`-C "/a b"`) or a command substitution
/// (`-C $(git rev-parse --show-toplevel)`), which the shell passes as one
/// argument. Words are possessive; each word rejects a trailing `git`
/// (`-c git` starts its own search downstream).
///
/// PARITY: `_GIT_WORD`.
pub fn git_word() -> String {
    format!(
        r#"(?:"[^"]*"|'[^']*'|\${parens}|`[^`\n]*`|[^\s;|&"'])++(?<!\bgit)"#,
        parens = git_parens()
    )
}

/// `git` plus the global options that may sit before the subcommand.
///
/// Value-taking options consume their separate value word; any other option
/// is a single dash token. An option missing from the list still takes a
/// separate value when another option follows it (`--opt val --flag`),
/// unless that value is a gated verb or the option is a known value-less one.
///
/// PARITY: `_GIT`.
pub fn git() -> String {
    let word = git_word();
    format!(
        r#"\bgit(?>\s+(?:(?:-c|--git-dir|--work-tree|--namespace|--exec-path|--super-prefix|--config-env|--attr-source)\s+{word}|(?!{no_value}\s)(?:--[^\s=;|&"'`$]++|[^\s;|&"'`$-])\s+(?!-|(?:push|reset|clean|branch)\s){word}(?=\s+-)|-(?:{word}|(?=\s))))*\s+"#,
        word = word,
        no_value = GIT_NO_VALUE,
    )
}

/// The `git ... push` prefix (global options, then the subcommand).
///
/// PARITY: `_GIT_PUSH`.
pub fn git_push() -> String {
    format!(r"{}push\b", git())
}

/// The push's own arguments, bounded to ONE command segment.
///
/// A quoted string is one atom, so a quoted `;`/`&`/`|` (`-o 'ci;skip'`)
/// does not end the segment; a redirection's `&`/`|` (`2>&1`, `&>`, `>|`)
/// stays inside too. The scan stops at a nested push, whose own search
/// covers the rest.
///
/// PARITY: `_GIT_PUSH_ARGS`.
pub fn git_push_args() -> String {
    format!(
        r#"(?:(?>'[^']*'|"(?:[^"\\]|\\[\s\S])*")|'(?![^']*')|"(?![^"]*")|\\[\s\S]|(?!{push})[^;&|\n'"\\]|(?<=[<>])&|(?<![<>])&(?=>)|(?<=>)\|)*"#,
        push = git_push(),
    )
}

/// Join escaped word characters so they stay literal text inside their word.
///
/// Turns each escaped `;`/`&`/`|`, space, tab or quote into `_` (what tab
/// completion inserts: `git -C my\ repo push --force`). Inside single quotes
/// a backslash is literal, so only the separators are joined there. Matches
/// upstream exactly:
/// - outer scan is `'[^']*'` (needs its closing quote), `"(?:[^"\\]|\\[\s\S])*"`
///   (needs its closing quote), or `\\[\s\S]` (any escaped char, newline
///   included); an unclosed quote is left alone and its content rescans.
/// - inner join is `\\(.)` with NO dot-all: `\<newline>` is never joined.
/// - the replacement set is `;&|` inside single quotes, `;&| \t"'`` ` else;
///   anything else (including `\\` itself) keeps its backslash.
///
/// PARITY: `_join_escaped_word_chars`.
pub fn join_escaped_word_chars(command: &str) -> String {
    let chars: Vec<(usize, char)> = command.char_indices().collect();
    let len = chars.len();
    let mut spans: Vec<(usize, usize)> = Vec::new();
    let mut i = 0;
    while i < len {
        let (byte, c) = chars[i];
        if c == '\'' {
            let mut j = i + 1;
            while j < len && chars[j].1 != '\'' {
                j += 1;
            }
            if j < len {
                spans.push((byte, chars[j].0 + 1));
                i = j + 1;
            } else {
                i += 1;
            }
        } else if c == '"' {
            let mut k = i + 1;
            let mut closed: Option<usize> = None;
            while k < len {
                let ck = chars[k].1;
                if ck == '\\' {
                    if k + 1 >= len {
                        break;
                    }
                    k += 2;
                } else if ck == '"' {
                    closed = Some(k);
                    break;
                } else {
                    k += 1;
                }
            }
            if let Some(k) = closed {
                spans.push((byte, chars[k].0 + 1));
                i = k + 1;
            } else {
                i += 1;
            }
        } else if c == '\\' {
            if i + 1 < len {
                let end = chars[i + 1].0 + chars[i + 1].1.len_utf8();
                spans.push((byte, end));
                i += 2;
            } else {
                i += 1;
            }
        } else {
            i += 1;
        }
    }
    if spans.is_empty() {
        return command.to_string();
    }
    let mut out = String::with_capacity(command.len());
    let mut cursor = 0;
    for (start, end) in spans {
        out.push_str(&command[cursor..start]);
        out.push_str(&join_span(&command[start..end]));
        cursor = end;
    }
    out.push_str(&command[cursor..]);
    out
}

fn join_span(span: &str) -> String {
    // Single-quote spans only join separators; other backslashes stay literal.
    let single_quoted = span.starts_with('\'');
    let chars: Vec<char> = span.chars().collect();
    let mut out = String::with_capacity(span.len());
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '\\' && i + 1 < chars.len() && chars[i + 1] != '\n' {
            let next = chars[i + 1];
            let joinable = next == ';'
                || next == '&'
                || next == '|'
                || (!single_quoted && (next == ' ' || next == '\t' || next == '"' || next == '\'' || next == '`'));
            if joinable {
                out.push('_');
                i += 2;
            } else {
                out.push('\\');
                i += 1;
            }
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}
