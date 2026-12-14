//! Fold the resolved user home and HERMES_HOME in a command to `~/` / `~/.hermes/`.
//!
//! PARITY: `approval/detection/home_fold.py` @ a6d60ed (193 LOC, whole module).
//!
//! Detection-time normalization for the dangerous-command patterns: the patterns
//! name Hermes's own files through `~/.hermes` / `$HERMES_HOME` spellings, so every
//! spelling a shell uses for the resolved homes (native, Git Bash `/c/...`, `~`,
//! `$HOME`, `$LOCALAPPDATA`, ...) is rewritten into those forms first.
//!
//! PORT SEAMS (documented divergences):
//! - Python's `functools.lru_cache(maxsize=64)` is performance-only; Rust
//!   recompiles the prefix/bare regex per call (same observable behavior).
//! - `facts.os_family()` (`"win32"` vs other) is `cfg!(windows)`; on macOS the
//!   code follows the same non-`win32` branch upstream takes for `"darwin"`.
//! - `os.path.expanduser("~")` is `shellexpand::tilde("~")` (HOME first, same
//!   as Python on POSIX; Windows falls back the same way the tool crate does).
//! - `Path.resolve(strict=False)` / `os.path.realpath` is
//!   `hermes_constants::home::resolve_tolerant` (canonicalize what exists,
//!   keep the rest lexical).
//! - Lookaround patterns use `fancy-regex` (the std `regex` crate has none);
//!   the single capturing group `(?P<tail>...)` is a plain group 1 in Rust.

use fancy_regex::{Captures, Regex};
use std::path::PathBuf;

use hermes_constants::home::{get_hermes_home, resolve_tolerant};

fn is_windows() -> bool {
    cfg!(windows)
}

/// *component* as a regex, tolerating the optional escape Git Bash writes
/// before a space.
///
/// PARITY: `_spell_component` (upstream lines 18–25).
fn spell_component(component: &str) -> String {
    regex::escape(component).replace("\\ ", r"\\? ")
}

/// `pattern.sub(replace, command)`, except where a match ends on the backslash
/// of a `\ ` (the last of an odd run; `\\` is one literal backslash, and a
/// space after it splits words).
///
/// PARITY: `_fold_matches` (upstream lines 28–62).
fn fold_matches(
    pattern: &Regex,
    command: &str,
    mut replace: impl FnMut(&Captures) -> String,
) -> String {
    let mut out = String::with_capacity(command.len());
    let mut last = 0usize;
    let mut iter = pattern.captures_iter(command);
    loop {
        let next = iter.next();
        let caps = match next {
            None => break,
            Some(Err(_)) => return command.to_string(),
            Some(Ok(caps)) => caps,
        };
        let m0 = match caps.get(0) {
            Some(m) => m,
            None => continue,
        };
        let start = m0.start();
        let end = m0.end();
        out.push_str(&command[last..start]);
        let text = &command[start..end];
        let trailing = text.len() - text.trim_end_matches('\\').len();
        let next_is_blank = command[end..].starts_with(' ') || command[end..].starts_with('\t');
        if next_is_blank && trailing % 2 == 1 {
            let tail = caps.get(1).map(|m| m.as_str()).unwrap_or("");
            if tail.trim_matches('\\').is_empty() {
                out.push_str(text);
                last = end;
                continue;
            }
            let shorter_end = end - 1;
            let mut shorter_rep: Option<(String, usize)> = None;
            if shorter_end > start {
                let prefix = &command[..shorter_end];
                let mut inner = pattern.captures_iter(prefix);
                let mut first_at_start: Option<(String, usize)> = None;
                let mut exact: Option<(String, usize)> = None;
                while let Some(Ok(c)) = inner.next() {
                    let Some(m) = c.get(0) else { continue };
                    if m.start() != start {
                        continue;
                    }
                    if first_at_start.is_none() {
                        first_at_start = Some((replace(&c), m.end()));
                    }
                    if m.end() == shorter_end {
                        exact = Some((replace(&c), m.end()));
                        break;
                    }
                }
                shorter_rep = exact.or(first_at_start);
            }
            match shorter_rep {
                Some((rep, rep_end)) => {
                    out.push_str(&rep);
                    out.push_str(&command[rep_end..end]);
                }
                None => out.push_str(text),
            }
            last = end;
            continue;
        }
        out.push_str(&replace(&caps));
        last = end;
    }
    out.push_str(&command[last..]);
    out
}

/// Compile a regex matching *path* as an absolute directory prefix.
///
/// PARITY: `_home_prefix_fold_regex` (upstream lines 65–88).
fn home_prefix_fold_regex(path: &str) -> Option<Regex> {
    home_prefix_fold_regex_inner(path, is_windows())
}

fn home_prefix_fold_regex_inner(path: &str, windows: bool) -> Option<Regex> {
    let components: Vec<&str> = path
        .split(|c| c == '/' || c == '\\')
        .filter(|c| !c.is_empty())
        .collect();
    if components.is_empty() {
        return None;
    }
    if components.len() == 1 {
        let c = components[0];
        if c.len() == 2 && c.as_bytes()[1] == b':' && c.as_bytes()[0].is_ascii_alphabetic() {
            return None;
        }
    }
    let single = components.len() == 1;
    let posix_single = single && !windows && path.starts_with('/');
    let sep = if posix_single { r"(?:\\?/)" } else { r"[/\\]" };
    let lookbehind = r"(?<![\w.~$}/\\-])";
    let lead = if single {
        let mut s = String::from(lookbehind);
        s.push_str(sep);
        s.push('+');
        s
    } else {
        let mut s = String::from(sep);
        s.push('*');
        s
    };
    let tail = if sep == r"[/\\]" {
        r#"((?:[/\\][^/\\\s'"`;|&<>()]*)+)"#.to_string()
    } else {
        r#"((?:\\?/[^/\\\s'"`;|&<>()]*)+)"#.to_string()
    };
    let joined = components
        .iter()
        .map(|c| spell_component(c))
        .collect::<Vec<_>>()
        .join(&[sep, "+"].concat());
    let mut pattern = String::from(lead);
    pattern.push_str(&joined);
    pattern.push_str(&tail);
    Regex::new(&pattern).ok()
}

/// Fold each resolved home prefix in *command* to *replacement*.
///
/// PARITY: `_fold_home_prefixes` (upstream lines 91–99).
fn fold_home_prefixes(command: &str, paths: &[String], replacement: &str) -> String {
    let mut ordered: Vec<&String> = paths.iter().filter(|p| !p.is_empty()).collect();
    ordered.sort_by(|a, b| {
        b.chars()
            .count()
            .cmp(&a.chars().count())
            .then_with(|| b.cmp(a))
    });
    let mut seen: Vec<&str> = Vec::new();
    let mut out = command.to_string();
    for path in ordered {
        if seen.contains(&path.as_str()) {
            continue;
        }
        seen.push(path.as_str());
        if let Some(pattern) = home_prefix_fold_regex(path) {
            let replacement = replacement.to_string();
            out = fold_matches(&pattern, &out, |caps| {
                let tail = caps.get(1).map(|m| m.as_str()).unwrap_or("");
                let normalized = tail.replace("\\/", "/").replace('\\', "/");
                format!("{replacement}{normalized}")
            });
        }
    }
    out
}

/// `/c/Users/me` (and the capital-drive form) for `C:\Users\me`.
///
/// PARITY: `_msys_drive_spellings` (upstream lines 102–107).
fn msys_drive_spellings(path: &str) -> Vec<String> {
    let bytes = path.as_bytes();
    if bytes.len() >= 4
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'/' || bytes[2] == b'\\')
    {
        let letter = bytes[0] as char;
        let rest = &path[3..];
        if rest.is_empty() {
            return Vec::new();
        }
        return vec![
            format!("/{}/{}", letter.to_ascii_lowercase(), rest),
            format!("/{}/{}", letter.to_ascii_uppercase(), rest),
        ];
    }
    Vec::new()
}

/// *path* relative to *root* when it sits underneath, else `None`.
///
/// PARITY: `_path_below` (upstream lines 110–124).
pub fn path_below(root: &str, path: &str) -> Option<String> {
    path_below_inner(root, path, is_windows())
}

fn path_below_inner(root: &str, path: &str, windows: bool) -> Option<String> {
    let root_parts: Vec<&str> = root
        .split(|c| c == '/' || c == '\\')
        .filter(|p| !p.is_empty())
        .collect();
    let path_parts: Vec<&str> = path
        .split(|c| c == '/' || c == '\\')
        .filter(|p| !p.is_empty())
        .collect();
    if root_parts.is_empty() || path_parts.len() <= root_parts.len() {
        return None;
    }
    let head = &path_parts[..root_parts.len()];
    if windows {
        let head_lower: Vec<String> = head.iter().map(|s| s.to_ascii_lowercase()).collect();
        let want_lower: Vec<String> = root_parts.iter().map(|s| s.to_ascii_lowercase()).collect();
        if head_lower != want_lower {
            return None;
        }
    } else if head != root_parts.as_slice() {
        return None;
    }
    Some(path_parts[root_parts.len()..].join("/"))
}

/// Every spelling a shell uses for one of *paths*.
///
/// PARITY: `_home_spellings` (upstream lines 127–151).
fn home_spellings(paths: &[String], command: &str) -> Vec<String> {
    let mut absolute: Vec<String> = Vec::new();
    for path in paths {
        for s in std::iter::once(path.clone()).chain(msys_drive_spellings(path)) {
            if !absolute.contains(&s) {
                absolute.push(s);
            }
        }
    }
    if !command.contains('~') && !command.contains('$') && !command.contains('%') {
        return absolute;
    }
    let home = std::env::var("HOME")
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| shellexpand::tilde("~").into_owned());
    let local_appdata = std::env::var("LOCALAPPDATA").unwrap_or_default();
    let roaming = std::env::var("APPDATA").unwrap_or_default();
    let profile = std::env::var("USERPROFILE").unwrap_or_default();
    let named: Vec<(&str, String)> = vec![
        ("HOME", home),
        ("LOCALAPPDATA", local_appdata),
        ("APPDATA", roaming),
        ("USERPROFILE", profile),
    ];
    let mut roots: Vec<(String, String)> = Vec::new();
    roots.push(("~".to_string(), named[0].1.clone()));
    for (name, root) in named.iter() {
        roots.push((format!("${}", name), root.clone()));
        roots.push((format!("${{{}}}", name), root.clone()));
        roots.push((format!("%{}%", name), root.clone()));
    }
    let mut relative: Vec<String> = Vec::new();
    for (prefix, root) in &roots {
        let mut spelled_roots: Vec<String> = Vec::new();
        for s in std::iter::once(root.clone()).chain(msys_drive_spellings(root)) {
            if !spelled_roots.contains(&s) {
                spelled_roots.push(s);
            }
        }
        for spelled_root in &spelled_roots {
            for candidate in &absolute {
                if let Some(tail) = path_below(spelled_root, candidate) {
                    let spelled = format!("{}/{}", prefix, tail);
                    if !relative.contains(&spelled) && !absolute.contains(&spelled) {
                        relative.push(spelled);
                    }
                }
            }
        }
    }
    absolute.extend(relative);
    absolute
}

/// User home (`expanduser` / `realpath` / `$HOME`) -> `~/`.
///
/// PARITY: `_rewrite_resolved_user_home` (upstream lines 154–164).
pub fn rewrite_resolved_user_home(command: &str) -> String {
    let home = shellexpand::tilde("~").into_owned();
    let real = resolve_tolerant(&PathBuf::from(home.as_str()))
        .to_string_lossy()
        .into_owned();
    let env_home = std::env::var("HOME").unwrap_or_default();
    let mut paths = vec![home, real, env_home];
    let base = paths.clone();
    for path in base {
        if path.is_empty() {
            continue;
        }
        for spelling in msys_drive_spellings(&path) {
            paths.push(spelling);
        }
    }
    fold_home_prefixes(command, &paths, "~")
}

/// Resolved HERMES_HOME -> `~/.hermes/`.
///
/// PARITY: `_rewrite_resolved_hermes_home` (upstream lines 167–184).
pub fn rewrite_resolved_hermes_home(command: &str) -> String {
    let raw = get_hermes_home();
    let expanded = shellexpand::tilde(&raw.to_string_lossy()).into_owned();
    let resolved = resolve_tolerant(&PathBuf::from(expanded.as_str()))
        .to_string_lossy()
        .into_owned();
    let paths = home_spellings(&[expanded, resolved], command);
    let mut out = fold_home_prefixes(command, &paths, "~/.hermes");
    let mut ordered: Vec<&String> = paths.iter().filter(|p| !p.is_empty()).collect();
    ordered.sort_by(|a, b| {
        b.chars()
            .count()
            .cmp(&a.chars().count())
            .then_with(|| b.cmp(a))
    });
    let mut seen: Vec<&str> = Vec::new();
    for path in ordered {
        if seen.contains(&path.as_str()) {
            continue;
        }
        seen.push(path.as_str());
        if let Some(pattern) = bare_home_fold_regex(path) {
            out = fold_matches(&pattern, &out, |_| "~/.hermes".to_string());
        }
    }
    out
}

/// *path* as a whole shell word (optional trailing separator).
///
/// PARITY: `_bare_home_fold_regex` (upstream lines 187–193).
fn bare_home_fold_regex(path: &str) -> Option<Regex> {
    let components: Vec<&str> = path
        .split(|c| c == '/' || c == '\\')
        .filter(|c| !c.is_empty())
        .collect();
    if components.len() < 2 {
        return None;
    }
    let joined = components
        .iter()
        .map(|c| spell_component(c))
        .collect::<Vec<_>>()
        .join(r"[/\\]+");
    let pattern = format!(
        r#"(?<![^\s'"`=;|&<>(])[/\\]*{joined}[/\\]?(?=[\s'"`;|&<>()]*|$)"#
    );
    Regex::new(&pattern).ok()
}
