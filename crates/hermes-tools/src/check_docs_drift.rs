//! Docs drift ratchet: every `DEFAULT_CONFIG` key and slash command is documented.
//!
//! PARITY: scripts/ci/check_docs_drift.py @ a6d60ed (191 LOC, ported 1:1).
//!
//! A config key counts as documented when the docs mention its dotted path
//! (``agent.max_turns``), a placeholder path covers it
//! (``auxiliary.<task>.timeout``), or a YAML example in the docs nests it
//! under the right parents. A slash command counts when ``/name`` appears in
//! ``website/docs/reference/slash-commands.md``.
//!
//! What was undocumented when the ratchet landed lives in
//! ``docs_drift_baseline.json``. Only NEW gaps fail; documenting a baselined
//! item or deleting it never breaks anything (``--update`` prunes the
//! baseline).
//!
//! DOCUMENTED DIVERGENCES:
//! - `config_leaves` takes the already-loaded config value instead of
//!   importing `hermes_cli.config_defaults.DEFAULT_CONFIG`; the walk (skip
//!   `_`-prefixed keys, empty dicts are leaves, sorted output) is identical.
//! - Slash commands are injected as a string slice instead of importing
//!   `hermes_cli.commands.COMMAND_REGISTRY`; the sorted contract is kept by
//!   the caller.
//! - Filesystem roots are injected (`docs_text_in`, `find_gaps_at`) instead of
//!   `Path(__file__).parents[2]`; `DOCS_RELATIVE`, `SLASH_PAGE_RELATIVE`,
//!   and `BASELINE_FILENAME` carry the upstream layout.
//! - YAML fences are parsed by a small indentation-subset reader (mappings,
//!   plain/single-/double-quoted scalars, `#` comments, `---`/`...` markers,
//!   `|`/`>` literal blocks skipped, one leading BOM stripped) instead of
//!   `hermes_yaml.safe_load` (ruamel). A fence the subset cannot classify
//!   yields no paths for that fence, surfacing as the same gap verdict
//!   upstream returns when ruamel raises `YAMLError`. Flow mappings on one
//!   line (`key: {a: b}`) stay a leaf here; docs examples never use them.
//! - `baseline_json` renders `json.dumps(..., indent=1, sort_keys=True)` byte
//!   for byte (one-space levels, `[]` for empty arrays) instead of
//!   `serde_json::to_string_pretty` (two spaces).

use fancy_regex::Regex;
use once_cell::sync::Lazy;
use std::collections::{BTreeSet, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// `website/docs` relative to the repo root (upstream `DOCS`).
pub const DOCS_RELATIVE: &str = "website/docs";
/// `website/docs/reference/slash-commands.md` relative to the repo root.
pub const SLASH_PAGE_RELATIVE: &str = "website/docs/reference/slash-commands.md";
/// Baseline file next to the script (upstream `BASELINE`).
pub const BASELINE_FILENAME: &str = "docs_drift_baseline.json";

/// Undocumented surface: `config` leaves plus missing `slash_commands`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Gaps {
    pub config: Vec<String>,
    pub slash_commands: Vec<String>,
}

static FENCE_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?s)```ya?ml[^\n]*\n(.*?)```").expect("fence re compiles")
});
static DOTTED_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?<![\w.])[A-Za-z_][\w-]*(?:\.[A-Za-z_][\w-]*)+").expect("dotted re compiles")
});
static PLACEHOLDER_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(
        r"(?<![\w.])((?:[a-z_][\w-]*\.)+(?:<[\w-]+>|\*)(?:\.(?:[a-z_][\w-]*|<[\w-]+>|\*))*)",
    )
    .expect("placeholder re compiles")
});
static CODE_SPAN_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"`([^`\n]+)`").expect("code span re compiles"));
static WORD_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?<![\w.])[A-Za-z_][\w-]*(?![\w.])").expect("word re compiles")
});

/// Python `re.escape`: every char except ASCII letters, digits and `_` is backslashed.
pub fn py_re_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    for c in text.chars() {
        if c.is_ascii_alphanumeric() || c == '_' {
            out.push(c);
        } else {
            out.push('\\');
            out.push(c);
        }
    }
    out
}

fn is_placeholder_seg(seg: &str) -> bool {
    if seg == "*" {
        return true;
    }
    let bytes = seg.as_bytes();
    if bytes.len() >= 3 && bytes[0] == b'<' && bytes[bytes.len() - 1] == b'>' {
        let inner = &seg[1..seg.len() - 1];
        !inner.is_empty()
            && inner
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    } else {
        false
    }
}

/// Upstream `config_leaves`: walk the config mapping, skip `_`-prefixed keys,
/// treat empty dicts as leaves, return sorted dotted paths.
pub fn config_leaves(config: &serde_json::Value) -> Vec<String> {
    fn walk(node: &serde_json::Value, prefix: &mut Vec<String>, out: &mut Vec<String>) {
        if let Some(map) = node.as_object() {
            for (key, value) in map {
                if key.starts_with('_') {
                    continue;
                }
                prefix.push(key.clone());
                match value.as_object() {
                    Some(inner) if !inner.is_empty() => walk(value, prefix, out),
                    _ => out.push(prefix.join(".")),
                }
                prefix.pop();
            }
        }
    }
    let mut out = Vec::new();
    walk(config, &mut Vec::new(), &mut out);
    out.sort();
    out
}

/// Every dotted path in the text plus each parent prefix (`a.b.c` yields
/// `a.b` too). Mirrors upstream `_dotted_mentions`.
pub fn dotted_mentions(text: &str) -> HashSet<String> {
    let mut seen = HashSet::new();
    for hit in DOTTED_RE.captures_iter(text) {
        let Ok(hit) = hit else { continue };
        let Some(m) = hit.get(0) else { continue };
        let dotted = m.as_str().trim_end_matches('.');
        let parts: Vec<&str> = dotted.split('.').collect();
        for i in 2..=parts.len() {
            seen.insert(parts[..i].join("."));
        }
    }
    seen
}

/// Top-level single-word keys. Mirrors the upstream `words` set.
pub fn single_words(text: &str) -> HashSet<String> {
    let mut out = HashSet::new();
    for hit in WORD_RE.captures_iter(text) {
        let Ok(hit) = hit else { continue };
        let Some(m) = hit.get(0) else { continue };
        out.insert(m.as_str().to_string());
    }
    out
}

fn count_indent(line: &str) -> Option<usize> {
    let mut count = 0usize;
    for c in line.chars() {
        match c {
            ' ' => count += 1,
            '\t' => return None,
            _ => break,
        }
    }
    Some(count)
}

fn strip_quotes(key: &str) -> String {
    let key = key.trim();
    if key.len() >= 2 {
        let bytes = key.as_bytes();
        if (bytes[0] == b'\'' && bytes[key.len() - 1] == b'\'')
            || (bytes[0] == b'"' && bytes[key.len() - 1] == b'"')
        {
            return key[1..key.len() - 1].to_string();
        }
    }
    key.to_string()
}

fn find_mapping_colon(content: &str) -> Option<usize> {
    let bytes = content.as_bytes();
    let mut in_single = false;
    let mut in_double = false;
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if in_single {
            if b == b'\'' {
                if i + 1 < bytes.len() && bytes[i + 1] == b'\'' {
                    i += 1;
                } else {
                    in_single = false;
                }
            }
        } else if in_double {
            if b == b'\\' {
                i += 1;
            } else if b == b'"' {
                in_double = false;
            }
        } else if b == '\'' {
            in_single = true;
        } else if b == '"' {
            in_double = true;
        } else if b == ':' {
            match bytes.get(i + 1).copied() {
                None => return Some(i),
                Some(b' ' | b'\t' | b'#') => return Some(i),
                _ => {}
            }
        }
        i += 1;
    }
    None
}

/// One YAML fence body to dotted paths. `None` means unparseable: the fence
/// documents nothing, mirroring upstream swallowing `YAMLError`.
fn yaml_doc_paths(doc: &str) -> Option<HashSet<String>> {
    if doc.contains("{{") || doc.contains("}}") || doc.contains("{%") || doc.contains("%}") {
        return None;
    }
    let mut paths: HashSet<String> = HashSet::new();
    let mut stack: Vec<(usize, String)> = Vec::new();
    let mut literal_indent: Option<usize> = None;
    let mut seen_key = false;
    for raw in doc.lines() {
        let line = raw.strip_suffix('\r').unwrap_or(raw);
        if let Some(parent) = literal_indent {
            if line.trim().is_empty() {
                continue;
            }
            let Some(indent) = count_indent(line) else {
                return None;
            };
            if indent > parent {
                continue;
            }
            literal_indent = None;
        }
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if trimmed == "---" || trimmed == "..." || trimmed.starts_with("--- ") {
            continue;
        }
        let Some(indent) = count_indent(line) else {
            return None;
        };
        let content = &line[indent..];
        if content == "-" || content.starts_with("- ") || content.starts_with("-\t") {
            if !seen_key {
                return Some(HashSet::new());
            }
            continue;
        }
        let Some(colon) = find_mapping_colon(content) else {
            return None;
        };
        let raw_key = &content[..colon];
        let raw_val = &content[colon + 1..];
        let key = strip_quotes(raw_key);
        if key.is_empty() {
            return None;
        }
        let val = raw_val.trim();
        if (val.contains('[') && !val.contains(']'))
            || (val.contains('{') && !val.contains('}'))
            || (val.contains(']') && !val.contains('['))
            || (val.contains('}') && !val.contains('{'))
        {
            return None;
        }
        while let Some((top, _)) = stack.last() {
            if indent <= *top {
                stack.pop();
            } else {
                break;
            }
        }
        let mut full: Vec<String> = stack.iter().map(|(_, k)| k.clone()).collect();
        full.push(key.clone());
        paths.insert(full.join("."));
        seen_key = true;
        if val.is_empty() || val.starts_with('#') {
            stack.push((indent, key));
        } else if val.starts_with('|') || val.starts_with('>') {
            literal_indent = Some(indent);
        }
    }
    Some(paths)
}

/// Dotted paths contributed by every ```yaml fence whose body parses as a
/// mapping. Mirrors upstream `_yaml_paths`.
pub fn yaml_paths(text: &str) -> HashSet<String> {
    let mut out = HashSet::new();
    for hit in FENCE_RE.captures_iter(text) {
        let Ok(hit) = hit else { continue };
        let Some(body) = hit.get(1) else { continue };
        if let Some(paths) = yaml_doc_paths(body.as_str()) {
            out.extend(paths);
        }
    }
    out
}

fn code_spans(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for hit in CODE_SPAN_RE.captures_iter(text) {
        let Ok(hit) = hit else { continue };
        if let Some(span) = hit.get(1) {
            out.push(span.as_str().to_string());
        }
    }
    out
}

/// Sorted regex bodies for placeholder coverage. `a.<task>.b` covers one
/// segment; a trailing `.*` covers every leaf below but needs two segments
/// ahead of it (`auxiliary.<task>.*` counts, `agent.*` does not).
pub fn placeholder_sources(text: &str) -> Vec<String> {
    let mut pats = BTreeSet::new();
    for span in code_spans(text) {
        for hit in PLACEHOLDER_RE.captures_iter(span.as_str()) {
            let Ok(hit) = hit else { continue };
            let Some(m) = hit.get(1) else { continue };
            let mut segs: Vec<&str> = m.as_str().split('.').collect();
            let mut tail = String::new();
            if segs.last() == Some(&"*") {
                tail = r"(?:\..+)?".to_string();
                segs.pop();
            }
            let parts: Vec<String> = segs
                .iter()
                .map(|s| {
                    if is_placeholder_seg(s) {
                        "[^.]+".to_string()
                    } else {
                        py_re_escape(s)
                    }
                })
                .collect();
            if parts.len() >= 2 {
                pats.insert(format!("{}{}", parts.join(r"\."), tail));
            }
        }
    }
    pats.into_iter().collect()
}

/// Compiled placeholder patterns, each anchored like upstream
/// `re.compile(p + "$")` used with `p.match` (full match).
pub fn placeholder_patterns(text: &str) -> Vec<Regex> {
    placeholder_sources(text)
        .iter()
        .filter_map(|src| Regex::new(&format!("^(?:{src})$")).ok())
        .collect()
}

/// Upstream `documented`: dotted mention, YAML path, bare top-level word, or
/// any placeholder pattern.
pub fn is_documented(
    dotted: &str,
    mentions: &HashSet<String>,
    words: &HashSet<String>,
    placeholders: &[Regex],
) -> bool {
    if mentions.contains(dotted) {
        return true;
    }
    if !dotted.contains('.') && words.contains(dotted) {
        return true;
    }
    placeholders
        .iter()
        .any(|p| p.is_match(dotted).unwrap_or(false))
}

/// Upstream slash rule: ``/name`` must appear in the slash page as inline
/// code; ``/foo`` followed by a word char or `-` does not count.
pub fn is_slash_missing(command: &str, slash_text: &str) -> bool {
    let pattern = format!("`/{}(?![\\w-])", py_re_escape(command));
    match Regex::new(&pattern) {
        Ok(re) => !re.is_match(slash_text).unwrap_or(false),
        Err(_) => true,
    }
}

/// Pure upstream `find_gaps` over injected inputs.
pub fn find_gaps_with(
    docs_text: &str,
    slash_text: &str,
    config: &[String],
    commands: &[String],
) -> Gaps {
    let mut mentions = dotted_mentions(docs_text);
    mentions.extend(yaml_paths(docs_text));
    let words = single_words(docs_text);
    let placeholders = placeholder_patterns(docs_text);
    let mut config_gaps: Vec<String> = config
        .iter()
        .filter(|key| !is_documented(key, &mentions, &words, &placeholders))
        .cloned()
        .collect();
    config_gaps.sort();
    let mut slash_gaps: Vec<String> = commands
        .iter()
        .filter(|c| is_slash_missing(c, slash_text))
        .cloned()
        .collect();
    slash_gaps.sort();
    Gaps {
        config: config_gaps,
        slash_commands: slash_gaps,
    }
}

/// Upstream `compare`: `(new, stale)`, each sorted.
pub fn compare(gaps: &Gaps, baseline: &Gaps) -> (Gaps, Gaps) {
    fn minus(left: &[String], right: &[String]) -> Vec<String> {
        let right: BTreeSet<&str> = right.iter().map(String::as_str).collect();
        let mut out: Vec<String> = left
            .iter()
            .filter(|item| !right.contains(item.as_str()))
            .cloned()
            .collect();
        out.sort();
        out
    }
    (
        Gaps {
            config: minus(&gaps.config, &baseline.config),
            slash_commands: minus(&gaps.slash_commands, &baseline.slash_commands),
        },
        Gaps {
            config: minus(&baseline.config, &gaps.config),
            slash_commands: minus(&baseline.slash_commands, &gaps.slash_commands),
        },
    )
}

/// Upstream `failure_message`, line for line.
pub fn failure_message(new: &Gaps) -> String {
    let mut lines = vec!["Undocumented user-facing surface (docs drift ratchet):".to_string()];
    if !new.config.is_empty() {
        lines.push(
            "  config keys (mention the dotted path, or add a YAML example, in website/docs/ \
             -- usually user-guide/configuration.md):"
                .to_string(),
        );
        lines.extend(new.config.iter().map(|k| format!("    {k}")));
    }
    if !new.slash_commands.is_empty() {
        lines.push(
            "  slash commands (add a row to website/docs/reference/slash-commands.md):".to_string(),
        );
        lines.extend(new.slash_commands.iter().map(|c| format!("    /{c}")));
    }
    lines.push(
        "Deliberately undocumented? `python scripts/ci/check_docs_drift.py --update` adds it to \
         the baseline; reviewers see that in the diff."
            .to_string(),
    );
    lines.join("\n")
}

/// Upstream ok line: `docs drift: ok (N config keys, M slash commands ...)`.
pub fn ok_message(gaps: &Gaps) -> String {
    format!(
        "docs drift: ok ({} config keys, {} slash commands still baselined)",
        gaps.config.len(),
        gaps.slash_commands.len()
    )
}

/// Upstream stale note per kind.
pub fn stale_note(kind: &str, items: &[String]) -> String {
    format!(
        "note: {} baselined {kind} now documented or removed; `--update` shrinks the baseline",
        items.len()
    )
}

/// Upstream `--update` line.
pub fn update_message(gaps: &Gaps) -> String {
    format!(
        "baseline: {} config keys, {} slash commands",
        gaps.config.len(),
        gaps.slash_commands.len()
    )
}

/// Upstream `_load_baseline`: missing file means empty; an unreadable or
/// unparseable file also means empty (fail-closed: every current gap is new).
pub fn load_baseline_at(path: &Path) -> Gaps {
    let Ok(bytes) = fs::read(path) else {
        return Gaps::default();
    };
    let text = strip_bom_bytes(&bytes);
    let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) else {
        return Gaps::default();
    };
    Gaps {
        config: string_list(&value, "config"),
        slash_commands: string_list(&value, "slash_commands"),
    }
}

fn string_list(value: &serde_json::Value, key: &str) -> Vec<String> {
    value
        .get(key)
        .and_then(|v| v.as_array())
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

/// Upstream `json.dumps(gaps, indent=1, sort_keys=True) + "\n"`.
pub fn baseline_json(gaps: &Gaps) -> String {
    fn array(items: &[String]) -> String {
        if items.is_empty() {
            return "[]".to_string();
        }
        let mut sorted = items.to_vec();
        sorted.sort();
        sorted.dedup();
        let mut out = "[\n".to_string();
        for (i, item) in sorted.iter().enumerate() {
            let encoded = serde_json::to_string(item).unwrap_or_else(|_| "\"\"".to_string());
            out.push_str("  ");
            out.push_str(&encoded);
            if i + 1 < sorted.len() {
                out.push(',');
            }
            out.push('\n');
        }
        out.push_str(" ]");
        out
    }
    format!(
        "{{\n \"config\": {},\n \"slash_commands\": {}\n}}\n",
        array(&gaps.config),
        array(&gaps.slash_commands)
    )
}

fn strip_bom_bytes(bytes: &[u8]) -> String {
    let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    String::from_utf8_lossy(bytes).into_owned()
}

/// Read UTF-8 with a single leading BOM stripped (upstream `utf-8-sig`).
pub fn read_utf8_sig(path: &Path) -> io::Result<String> {
    let bytes = fs::read(path)?;
    let bytes = bytes
        .strip_prefix(&[0xEF, 0xBB, 0xBF])
        .unwrap_or(&bytes);
    String::from_utf8(bytes.to_vec())
        .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))
}

/// Upstream `_docs_text`: every `*.md*` file under `website/docs`, sorted,
/// joined with `\n`.
pub fn docs_text_in(docs_dir: &Path) -> io::Result<String> {
    let mut files: Vec<PathBuf> = Vec::new();
    let mut stack = vec![docs_dir.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let entries = fs::read_dir(&dir)?;
        for entry in entries {
            let entry = entry?;
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if path.is_file()
                && path
                    .file_name()
                    .is_some_and(|name| name.to_string_lossy().contains(".md"))
            {
                files.push(path);
            }
        }
    }
    files.sort();
    let mut parts = Vec::with_capacity(files.len());
    for file in files {
        parts.push(read_utf8_sig(&file)?);
    }
    Ok(parts.join("\n"))
}

/// Filesystem `find_gaps`: docs plus slash page plus injected config value and
/// command list.
pub fn find_gaps_at(
    docs_dir: &Path,
    slash_page: &Path,
    config_value: &serde_json::Value,
    commands: &[String],
) -> io::Result<Gaps> {
    let docs_text = docs_text_in(docs_dir)?;
    let slash_text = read_utf8_sig(slash_page)?;
    let leaves = config_leaves(config_value);
    Ok(find_gaps_with(&docs_text, &slash_text, &leaves, commands))
}
