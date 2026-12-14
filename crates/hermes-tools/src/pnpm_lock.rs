//! Minimal pnpm-lock.yaml reader without a YAML parser.
//!
//! PARITY: `scripts/ci/pnpm_lock.py` @ a6d60ed (132 LOC, ported 1:1).
//!
//! CI runs on the runner's bare Python before any dependency is installed, so
//! upstream reads the lock with regexes over pnpm's fixed shape (two-space
//! indent, one key per line) and fails loudly on anything else. This module
//! mirrors that contract: same document/version checks, same explicit
//! `? key` / `: value` folding, same nested map/list building, same
//! `unreadable <section> line` errors.
//!
//! DOCUMENTED DIVERGENCES:
//! - Python raises `ValueError` (and `json.JSONDecodeError` for a bad
//!   double-quoted key); here every failure is `Err(PnpmLockError::Invalid)`
//!   with the same `pnpm-lock.yaml: ...` message text.
//! - Python `dict` preserves insertion order; here maps are `IndexMap`.
//! - Python `str.splitlines` also splits on lone `\r`/`\x0b`; here `str::lines`
//!   covers the `\n` / `\r\n` lockfiles pnpm writes.

use std::sync::LazyLock;

use indexmap::IndexMap;
use regex::Regex;

/// Failure reading a lockfile; message text mirrors upstream `ValueError`.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PnpmLockError {
    /// Message already prefixed with `pnpm-lock.yaml: ...`.
    #[error("{0}")]
    Invalid(String),
}

fn invalid(message: impl Into<String>) -> PnpmLockError {
    PnpmLockError::Invalid(message.into())
}

/// A block map (`Map`), a `- item` block (`List` of unquoted strings), or an
/// inline scalar (`Text`). Empty `{}` is `Map` with no entries, exactly like
/// upstream's `{}` placeholder that a later `- item` line can turn into a list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Node {
    /// Block map; insertion order preserved.
    Map(IndexMap<String, Node>),
    /// `- item` block; items are already unquoted.
    List(Vec<String>),
    /// Inline scalar value (maybe unquoted from a quoted source).
    Text(String),
}

/// Upstream `_ENTRY`: quoted key or plain key up to the first `:`.
static ENTRY_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"^('(?:[^']|'')*'|"(?:[^"\\]|\\.)*"|[^'"\s].*?):(?: (.*))?$"#)
        .expect("pnpm entry re")
});

/// Upstream `_TOP_LEVEL`: any column-0 `key:` line ends the current section.
static TOP_LEVEL_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"^(?:\w.*?|'(?:[^']|'')*'|"(?:[^"\\]|\\.)*"):(?: .*)$"#)
        .expect("pnpm top-level re")
});

/// Upstream `re.split(r"^---\r?\n", text, flags=re.MULTILINE)`.
static DOCUMENT_SPLIT_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?m)^---\r?\n").expect("pnpm document split re"));

/// Upstream `_unquote`: `''` inside single quotes is one `'`; double quotes
/// are JSON; anything else passes through.
pub fn unquote(key: &str) -> Result<String, PnpmLockError> {
    if key.len() >= 2 && key.starts_with('\'') && key.ends_with('\'') {
        let inner = &key[1..key.len() - 1];
        Ok(inner.replace("''", "'"))
    } else if key.starts_with('"') && key.ends_with('"') {
        serde_json::from_str::<String>(key)
            .map_err(|e| invalid(format!("pnpm-lock.yaml: invalid JSON key {key:?}: {e}")))
    } else if key == "'" {
        // Python `"'""[1:-1]` is `""`.
        Ok(String::new())
    } else {
        Ok(key.to_string())
    }
}

/// Upstream `_scalar`: `{}` stays an empty map, everything else is text.
pub fn scalar(value: &str) -> Result<Node, PnpmLockError> {
    if value == "{}" {
        Ok(Node::Map(IndexMap::new()))
    } else {
        Ok(Node::Text(unquote(value)?))
    }
}

/// Upstream `_document_lines`: the lock's only YAML document, after checking
/// `lockfileVersion: '9.0'`.
pub fn document_lines(text: &str) -> Result<Vec<String>, PnpmLockError> {
    let parts: Vec<&str> = DOCUMENT_SPLIT_RE.split(text).collect();
    let docs: Vec<&str> = parts
        .into_iter()
        .filter(|part| !part.trim().is_empty())
        .collect();
    if docs.len() != 1 {
        return Err(invalid(format!(
            "pnpm-lock.yaml: expected one YAML document, found {}",
            docs.len()
        )));
    }
    let lines: Vec<String> = docs[0].lines().map(|line| line.to_string()).collect();
    let version = lines
        .iter()
        .find(|line| line.starts_with("lockfileVersion:"));
    match version {
        Some(found) if found.as_str() == "lockfileVersion: '9.0'" => Ok(lines),
        Some(found) => Err(invalid(format!("pnpm-lock.yaml: unsupported {found}"))),
        None => Err(invalid(
            "pnpm-lock.yaml: unsupported lockfileVersion <missing>",
        )),
    }
}

/// Upstream `_section_lines`: lines of top-level section `name`, folding
/// pnpm's long-key `? key` / `: value` pairs back into `key:` lines.
pub fn section_lines(text: &str, name: &str) -> Result<Vec<String>, PnpmLockError> {
    let lines = document_lines(text)?;
    let header = format!("{name}:");
    let Some(start) = lines.iter().position(|line| line == &header) else {
        return Ok(Vec::new());
    };
    let mut body: Vec<String> = Vec::new();
    for line in lines.iter().skip(start + 1) {
        if !body.is_empty()
            && body.last().is_some_and(|last| last.starts_with("  ? "))
            && line.starts_with("  : ")
        {
            let key = body.pop().expect("checked non-empty")[4..].to_string();
            let value = line[4..].to_string();
            if value == "{}" {
                body.push(format!("  {key}: {{}}"));
            } else {
                body.push(format!("  {key}:"));
                body.push(format!("    {value}"));
            }
            continue;
        }
        if line.starts_with(' ') || line.trim().is_empty() {
            body.push(line.clone());
            continue;
        }
        if TOP_LEVEL_RE.is_match(line) {
            break;
        }
        return Err(invalid(format!(
            "pnpm-lock.yaml: unreadable {name} line: {line}"
        )));
    }
    Ok(body)
}

fn entry_parts(body: &str) -> Option<(String, Option<String>)> {
    let caps = ENTRY_RE.captures(body)?;
    let raw_key = caps.get(1)?.as_str().to_string();
    let raw_value = caps.get(2).map(|found| found.as_str().to_string());
    Some((raw_key, raw_value))
}

fn node_at_mut<'a>(
    root: &'a mut IndexMap<String, Node>,
    path: &[String],
) -> Option<&'a mut Node> {
    let (first, rest) = path.split_first()?;
    let mut current = root.get_mut(first)?;
    for key in rest {
        match current {
            Node::Map(map) => current = map.get_mut(key)?,
            _ => return None,
        }
    }
    Some(current)
}

fn unreadable(name: &str, line: &str) -> PnpmLockError {
    invalid(format!("pnpm-lock.yaml: unreadable {name} line: {line}"))
}

/// Upstream `section`: a top-level map (`importers`, `packages`,
/// `snapshots`) as nested maps; `- item` blocks become lists.
pub fn section(text: &str, name: &str) -> Result<IndexMap<String, Node>, PnpmLockError> {
    let mut root: IndexMap<String, Node> = IndexMap::new();
    let mut stack: Vec<(usize, Vec<String>)> = vec![(2, Vec::new())];
    for line in section_lines(text, name)? {
        if line.trim().is_empty() {
            continue;
        }
        let indent = line.len() - line.trim_start_matches(' ').len();
        while stack.len() > 1 && indent < stack.last().expect("stack non-empty").0 {
            stack.pop();
        }
        let level = stack.last().expect("stack non-empty").0;
        if indent != level {
            return Err(unreadable(name, &line));
        }
        let body = &line[indent..];
        if let Some(item) = body.strip_prefix("- ") {
            let path = stack.last().expect("stack non-empty").1.clone();
            if path.is_empty() {
                return Err(unreadable(name, &line));
            }
            let node = node_at_mut(&mut root, &path).ok_or_else(|| unreadable(name, &line))?;
            let needs_list = matches!(node, Node::Map(map) if map.is_empty());
            if needs_list {
                *node = Node::List(Vec::new());
            }
            match node {
                Node::List(items) => items.push(unquote(item)?),
                _ => return Err(unreadable(name, &line)),
            }
            continue;
        }
        let Some((raw_key, raw_value)) = entry_parts(body) else {
            return Err(unreadable(name, &line));
        };
        let key = unquote(&raw_key)?;
        let path = stack.last().expect("stack non-empty").1.clone();
        if path.is_empty() {
            match raw_value {
                None => {
                    root.insert(key.clone(), Node::Map(IndexMap::new()));
                    stack.push((indent + 2, vec![key]));
                }
                Some(value) => {
                    root.insert(key, scalar(&value)?);
                }
            }
            continue;
        }
        let node = node_at_mut(&mut root, &path).ok_or_else(|| unreadable(name, &line))?;
        let Node::Map(map) = node else {
            return Err(unreadable(name, &line));
        };
        match raw_value {
            None => {
                map.insert(key.clone(), Node::Map(IndexMap::new()));
                let mut child = path.clone();
                child.push(key);
                stack.push((indent + 2, child));
            }
            Some(value) => {
                map.insert(key, scalar(&value)?);
            }
        }
    }
    Ok(root)
}

/// Upstream `section_keys`: keys of a top-level map, ignoring each entry's
/// own fields.
pub fn section_keys(text: &str, name: &str) -> Result<Vec<String>, PnpmLockError> {
    let mut keys = Vec::new();
    for line in section_lines(text, name)? {
        if line.trim().is_empty() || line.starts_with("   ") {
            continue;
        }
        if !line.starts_with("  ") {
            return Err(unreadable(name, &line));
        }
        let Some((raw_key, _)) = entry_parts(&line[2..]) else {
            return Err(unreadable(name, &line));
        };
        keys.push(unquote(&raw_key)?);
    }
    Ok(keys)
}
