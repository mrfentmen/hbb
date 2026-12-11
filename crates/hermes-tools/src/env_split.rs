//! GNU `env -S` / `--split-string` projection for the approval detectors.
//!
//! Port of `approval/detection/env_split.py` @ a6d60ed (103 LOC).
//! Chosen leaf name `env_split`: no collision in `crates/hermes-tools/src`
//! (`env_probe` is the only `env_*` neighbor); mirrors the upstream leaf.
//!
//! Upstream `_split_env_string` projects a GNU env `-S` literal into argv
//! (not POSIX shell words); dynamic `${NAME}` expansion is deliberately not
//! evaluated. Upstream `_env_split_payload` scans an `env` argv for the
//! split-string option and returns the re-parsed command as a shell-joined
//! string. Public names drop the leading underscore per Rust convention.

/// Options of `env` that own the next word (`patterns.py:979`).
const ENV_OPTIONS_WITH_ARG: &[&str] = &[
    "-a", "--argv0", "-C", "--chdir", "-S", "--split-string", "-u", "--unset",
];

/// Short options of `env` that own a value (`wrappers.py:35-36`).
fn env_valued_short(option: char) -> bool {
    matches!(option, 'u' | 'C' | 'a' | 'S')
}

/// getopt walk of a short-option bundle: (leading flags, first option owning
/// a value, the rest of the word). Mirrors `wrappers._short_bundle`.
fn short_bundle(word: &str) -> (String, Option<char>, String) {
    let bytes = word.as_bytes();
    let mut i = 1;
    while i < bytes.len() {
        let char = bytes[i] as char;
        if env_valued_short(char) {
            return (
                word[1..i].to_string(),
                Some(char),
                word[i + 1..].to_string(),
            );
        }
        i += 1;
    }
    (word[1..].to_string(), None, String::new())
}

fn escape_value(escaped: char) -> Option<char> {
    match escaped {
        'f' => Some('\u{000C}'),
        'n' => Some('\n'),
        'r' => Some('\r'),
        't' => Some('\t'),
        'v' => Some('\u{000B}'),
        '#' => Some('#'),
        '$' => Some('$'),
        '"' => Some('"'),
        '\'' => Some('\''),
        '\\' => Some('\\'),
        '_' => Some(' '),
        _ => None,
    }
}

fn is_shell_space(char: char) -> bool {
    matches!(char, ' ' | '\t' | '\n' | '\r' | '\u{000B}' | '\u{000C}')
}

/// Project a GNU env `-S` literal into argv. `None` means the literal does
/// not resolve statically (`$VAR`, bad escape, unclosed quote, `c` break
/// inside quotes). Mirrors `_split_env_string`.
pub fn split_env_string(payload: &str) -> Option<Vec<String>> {
    let chars: Vec<char> = payload.chars().collect();
    let mut args: Vec<String> = Vec::new();
    let mut word = String::new();
    let mut quote: Option<char> = None;
    let mut started = false;
    let mut index = 0;
    while index < chars.len() {
        let char = chars[index];
        index += 1;
        if char == '\\' {
            if index == chars.len() {
                return None;
            }
            let escaped = chars[index];
            if quote == Some('\'') && escaped != '\'' && escaped != '\\' {
                word.push(char);
                started = true;
                continue;
            }
            index += 1;
            if escaped == 'c' {
                if quote.is_some() {
                    return None;
                }
                break;
            }
            if escaped == '_' && quote.is_none() {
                if started {
                    args.push(std::mem::take(&mut word));
                }
                word.clear();
                started = false;
                continue;
            }
            match escape_value(escaped) {
                Some(mapped) => {
                    word.push(mapped);
                    started = true;
                }
                None => return None,
            }
            continue;
        }
        if (char == '\'' || char == '"') && (quote.is_none() || quote == Some(char)) {
            quote = if quote.is_none() { Some(char) } else { None };
            started = true;
            continue;
        }
        if quote.is_none() && is_shell_space(char) {
            if started {
                args.push(std::mem::take(&mut word));
            }
            word.clear();
            started = false;
            continue;
        }
        if quote.is_none() && char == '#' && !started {
            break;
        }
        if char == '$' && quote != Some('\'') {
            return None;
        }
        word.push(char);
        started = true;
    }
    if quote.is_some() {
        return None;
    }
    if started {
        args.push(word);
    }
    Some(args)
}

fn shlex_quote(token: &str) -> String {
    if token.is_empty() {
        return "''".to_string();
    }
    let safe = token.chars().all(|c| {
        c.is_ascii_alphanumeric() || matches!(c, '_' | '@' | '%' | '+' | '=' | ':' | ',' | '.' | '/' | '-' )
    });
    if safe {
        return token.to_string();
    }
    format!("'{}'", token.replace('\'', "'\"'\"'"))
}

fn shlex_join(parts: &[String]) -> String {
    parts
        .iter()
        .map(|part| shlex_quote(part))
        .collect::<Vec<_>>()
        .join(" ")
}

fn env_split_payload_depth(tokens: &[String], depth: usize) -> Option<String> {
    let mut index = 1;
    while index < tokens.len() {
        let token = &tokens[index];
        if token == "--" || !token.starts_with('-') {
            return None;
        }
        let (option, has_eq, value) = match token.find('=') {
            Some(eq) => (token[..eq].to_string(), true, token[eq + 1..].to_string()),
            None => (token.clone(), false, String::new()),
        };
        let attached: Option<String>;
        if option == "--split-string" {
            attached = if has_eq { Some(value) } else { None };
        } else if token.starts_with("--") {
            index += if !has_eq && ENV_OPTIONS_WITH_ARG.contains(&option.as_str()) {
                2
            } else {
                1
            };
            continue;
        } else {
            let (_, owner, rest) = short_bundle(token);
            if owner != Some('S') {
                index += if owner.is_some() && rest.is_empty() { 2 } else { 1 };
                continue;
            }
            attached = if rest.is_empty() { None } else { Some(rest) };
        }
        if attached.is_none() {
            index += 1;
        }
        let payload: &str = match attached.as_deref() {
            Some(value) => value,
            None => {
                if index < tokens.len() {
                    &tokens[index]
                } else {
                    ""
                }
            }
        };
        let args = split_env_string(payload)?;
        let mut rebuilt: Vec<String> = args;
        if index + 1 < tokens.len() {
            rebuilt.extend_from_slice(&tokens[index + 1..]);
        }
        if !rebuilt.is_empty() && rebuilt[0].starts_with('-') && depth < 8 {
            let mut nested_input = vec!["env".to_string()];
            nested_input.extend(rebuilt.clone());
            if let Some(nested) = env_split_payload_depth(&nested_input, depth + 1) {
                return Some(nested);
            }
        }
        return Some(shlex_join(&rebuilt));
    }
    None
}

/// The re-parsed command carried by `env -S` / `--split-string`, shell-joined.
/// `None` means no split-string option or an unresolvable literal.
/// Mirrors `_env_split_payload` (depth starts at 0, recursion caps at 8).
pub fn env_split_payload(tokens: &[String]) -> Option<String> {
    env_split_payload_depth(tokens, 0)
}
