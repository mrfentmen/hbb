//! Old module names a move leaves in `pyproject.toml`: entry points and
//! package-data keys follow their module, package-list rows with no generated
//! old-path file behind them go, `[tool.hermes] update-startup-files` follows
//! its files; the rest is flagged.
//!
//! PARITY: `scripts/move/rewrite_toml.py` @ a6d60ed (whole module, 198 LOC).
//!
//! Pure line rewrite; the only filesystem reads are `pyproject.toml`,
//! `hermes_agent/compat/required_names.py`, `hermes_agent/compat/moves.py`,
//! and the `generate_shims.py` existence probe plus target `__init__.py`/`.py`
//! probes for the generated set.
//!
//! DOCUMENTED DIVERGENCES:
//! - Upstream imports `generate_shims` as Python and calls
//!   `generated()`/`hand_written()` (which raises `SystemExit` when a moved
//!   target is missing from the tree). Here the same two sets are recomputed
//!   from `required_names.py` + `moves.py` with target-existence probes, and a
//!   missing target is skipped instead of aborting the whole rewrite.
//! - `BOM` handling is byte-exact (`EF BB BF` prefix preserved on write).

use std::collections::{HashMap, HashSet};
use std::path::Path;

/// `[project.scripts]`-style tables whose values are `module:attr` entry points.
pub const ENTRY_TABLES: [&str; 2] = ["project.scripts", "project.gui-scripts"];
/// Tables holding a package list (`"pkg"`, `"pkg.*"` rows).
pub const PACKAGE_TABLES: [&str; 1] = ["tool.setuptools.packages.find"];
/// Startup-list table and key.
pub const STARTUP_TABLE: &str = "tool.hermes";
/// Startup-list key.
pub const STARTUP_KEY: &str = "update-startup-files";
/// A startup-list line longer than this is wrapped when it is a plain row.
pub const STARTUP_WIDTH: usize = 120;

const MODULE_ATTRIBUTES: [&str; 8] = [
    "__file__",
    "__name__",
    "__path__",
    "__spec__",
    "__loader__",
    "__dict__",
    "__all__",
    "__doc__",
];

const PATH_KINDS: [&str; 3] = ["by-path", "exists", "copy"];
const KNOWN_KINDS: [&str; 6] = ["package", "module", "by-path", "exists", "copy", "hand"];

/// What a move took away, as path text.
#[derive(Debug, Clone, Default)]
pub struct MovedPaths {
    /// Old -> new path pairs.
    pub paths: Vec<(String, String)>,
    /// Folders the move emptied.
    pub emptied: HashSet<String>,
}

impl MovedPaths {
    /// Every old file path plus every emptied folder.
    pub fn old_tree(&self) -> HashSet<String> {
        let mut out: HashSet<String> = self.paths.iter().map(|(o, _)| o.clone()).collect();
        for e in &self.emptied {
            out.insert(e.clone());
        }
        out
    }

    /// Old -> new path text a by-path literal can carry.
    pub fn new_path_map(&self) -> HashMap<String, String> {
        let mut pairs: HashMap<String, String> = HashMap::new();
        for (old, new) in &self.paths {
            if old.ends_with(".py") {
                pairs.insert(old.clone(), new.clone());
            }
        }
        for (old, new) in &self.paths {
            let old_dir = parent_dir(old);
            let new_dir = parent_dir(new);
            match (old_dir, new_dir) {
                (Some(o), Some(n)) => {
                    if self.emptied.contains(o) && o != n {
                        pairs.insert(format!("{o}/"), format!("{n}/"));
                    }
                }
                _ => {}
            }
        }
        pairs
    }

    /// `(old, new)` for the first moved file or folder `text` names.
    pub fn find_path(&self, text: &str) -> Option<(String, String)> {
        let old_tree = self.old_tree();
        let new_path = self.new_path_map();
        if text.ends_with('/')
            && !text[..text.len() - 1].contains('/')
            && old_tree.contains(&text[..text.len() - 1].to_string())
        {
            let new = new_path.get(text).cloned().unwrap_or_default();
            return Some((text.to_string(), new));
        }
        let tops: Vec<String> = {
            let mut set: HashSet<String> = HashSet::new();
            for (old, _) in &self.paths {
                let top = old.split('/').next().unwrap_or("").to_string();
                if !top.is_empty() {
                    set.insert(top);
                }
            }
            let mut v: Vec<String> = set.into_iter().collect();
            v.sort_by(|a, b| b.len().cmp(&a.len()));
            v
        };
        // Longest-first already sorted.
        let bytes = text.as_bytes();
        let mut i = 0;
        while i < text.len() {
            if i > 0 && is_path_word(bytes[i - 1]) {
                i += 1;
                continue;
            }
            for top in &tops {
                if text[i..].starts_with(top.as_str()) {
                    let mut k = i + top.len();
                    loop {
                        if k < text.len() && bytes[k] == b'/' {
                            let mut n = k + 1;
                            while n < text.len() && is_segment_word(bytes[n]) {
                                n += 1;
                            }
                            if n > k + 1 {
                                k = n;
                                continue;
                            }
                        }
                        break;
                    }
                    if k < text.len() && bytes[k] == b'/' {
                        k += 1;
                    }
                    let matched = &text[i..k];
                    let trimmed = matched.trim_end_matches('/');
                    let parts: Vec<&str> = trimmed.split('/').collect();
                    for size in (1..=parts.len()).rev() {
                        let old = parts[..size].join("/");
                        if old_tree.contains(&old) && (size > 1 || old.ends_with(".py")) {
                            let folder = !old.ends_with(".py");
                            let key = if folder { format!("{old}/") } else { old.clone() };
                            let new = new_path.get(&key).cloned().unwrap_or_default();
                            return Some((key, new));
                        }
                    }
                    break;
                }
            }
            i += 1;
        }
        None
    }
}

/// Move plan surface `rewrite_toml.py` reads.
#[derive(Debug, Clone, Default)]
pub struct Plan {
    /// Old -> new dotted module names for this move.
    pub renames: HashMap<String, String>,
    /// Compat MOVES table: earlier chunks' old names.
    pub moves: HashMap<String, String>,
    /// What this move renamed, as paths.
    pub moved: MovedPaths,
    /// Every moved module's old name -> names its top level binds.
    pub names: HashMap<String, HashSet<String>>,
    /// Dotted `DEFAULT_CONFIG` keys: never flagged as modules.
    pub config_keys: HashSet<String>,
}

impl Plan {
    /// New name for `name` by longest dotted prefix in `renames`.
    pub fn new_name(&self, name: &str) -> Option<String> {
        current_name(name, &self.renames)
    }

    /// `text` is exactly a moved module, package, or namespace folder.
    pub fn is_module(&self, text: &str) -> bool {
        self.names.contains_key(text)
    }

    /// `module`, `module.attr`, or `module:attr` where the attr is bound.
    pub fn is_target(&self, text: &str) -> bool {
        if let Some((module, attr)) = text.split_once(':') {
            let first = attr.split('.').next().unwrap_or("");
            return self
                .names
                .get(module)
                .map_or(false, |bound| bound.contains(first));
        }
        let parts: Vec<&str> = text.split('.').collect();
        for size in (1..=parts.len()).rev() {
            let prefix = parts[..size].join(".");
            if let Some(bound) = self.names.get(&prefix) {
                if size == parts.len() {
                    return true;
                }
                let next = parts[size];
                if MODULE_ATTRIBUTES.contains(&next) {
                    return true;
                }
                if bound.contains(next) || bound.contains("__getattr__") {
                    return true;
                }
            }
        }
        false
    }
}

/// New name for `name` by longest dotted prefix in `renames`.
pub fn current_name(name: &str, renames: &HashMap<String, String>) -> Option<String> {
    let parts: Vec<&str> = name.split('.').collect();
    for size in (1..=parts.len()).rev() {
        let old = parts[..size].join(".");
        if let Some(new) = renames.get(&old) {
            return Some(format!("{new}{}", &name[old.len()..]));
        }
    }
    None
}

fn is_path_word(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'/' || b == b'.' || b == b'-'
}

fn is_segment_word(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'.' || b == b'-'
}

fn parent_dir(p: &str) -> Option<&str> {
    p.rfind('/').map(|i| &p[..i])
}

fn strip_bom(s: &str) -> &str {
    s.strip_prefix('\u{FEFF}').unwrap_or(s)
}

/// Table name of a `[table]` / `[[table]]` header, quotes stripped.
pub fn parse_header_table(line: &str) -> Option<String> {
    let s = line.trim_end_matches(|c| c == '\r' || c == '\n');
    let t = s.trim_start_matches(|c| c == ' ' || c == '\t' || c == '\x0B' || c == '\x0C');
    let rest0 = t.strip_prefix('[')?;
    let (double, mut rest) = match rest0.strip_prefix('[') {
        Some(r) => (true, r),
        None => (false, rest0),
    };
    rest = rest.trim_start_matches(|c| c == ' ' || c == '\t');
    let close = rest.find(']')?;
    let inner = rest[..close].trim_end_matches(|c| c == ' ' || c == '\t');
    if inner.is_empty() {
        return None;
    }
    let mut after = &rest[close + 1..];
    if double {
        after = after.strip_prefix(']')?;
    }
    let after_trim = after.trim_start_matches(|c| c == ' ' || c == '\t');
    if after_trim.is_empty() || after_trim.starts_with('#') {
        Some(inner.chars().filter(|&c| c != '"' && c != '\'').collect())
    } else {
        None
    }
}

/// `(start, end, module)` of an entry-point value in `line`.
pub fn parse_entry_module(line: &str) -> Option<(usize, usize, String)> {
    let b = line.as_bytes();
    let mut i = 0;
    while i < b.len() && matches!(b[i], b' ' | b'\t' | b'\n' | b'\r' | 0x0B | 0x0C) {
        i += 1;
    }
    if i >= b.len() {
        return None;
    }
    if b[i] == b'"' {
        i += 1;
        while i < b.len() && b[i] != b'"' {
            i += 1;
        }
        if i >= b.len() {
            return None;
        }
        i += 1;
    } else if b[i] == b'\'' {
        i += 1;
        while i < b.len() && b[i] != b'\'' {
            i += 1;
        }
        if i >= b.len() {
            return None;
        }
        i += 1;
    } else {
        let start = i;
        while i < b.len()
            && (b[i].is_ascii_alphanumeric() || b[i] == b'_' || b[i] == b'.' || b[i] == b'-')
        {
            i += 1;
        }
        if i == start {
            return None;
        }
    }
    while i < b.len() && matches!(b[i], b' ' | b'\t' | b'\n' | b'\r' | 0x0B | 0x0C) {
        i += 1;
    }
    if i >= b.len() || b[i] != b'=' {
        return None;
    }
    i += 1;
    while i < b.len() && matches!(b[i], b' ' | b'\t' | b'\n' | b'\r' | 0x0B | 0x0C) {
        i += 1;
    }
    if i >= b.len() || (b[i] != b'"' && b[i] != b'\'') {
        return None;
    }
    let q = b[i];
    i += 1;
    let start = i;
    while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_' || b[i] == b'.') {
        i += 1;
    }
    if i == start {
        return None;
    }
    let end = i;
    let module = line[start..end].to_string();
    if i < b.len() && b[i] == b':' {
        let mut k = i + 1;
        while k < b.len() && (b[k].is_ascii_alphanumeric() || b[k] == b'_' || b[k] == b'.') {
            k += 1;
        }
        if k > i + 1 {
            i = k;
        }
    }
    if i >= b.len() || b[i] != q {
        return None;
    }
    Some((start, end, module))
}

/// `(indent, key, sep, end)` of a `[tool.setuptools.package-data]` key row.
pub fn parse_data_key(line: &str) -> Option<(String, String, String, usize)> {
    let b = line.as_bytes();
    let mut i = 0;
    while i < b.len() && matches!(b[i], b' ' | b'\t' | b'\n' | b'\r' | 0x0B | 0x0C) {
        i += 1;
    }
    let indent = line[..i].to_string();
    if i >= b.len() {
        return None;
    }
    let name: String;
    if b[i] == b'"' {
        i += 1;
        let s = i;
        while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_' || b[i] == b'.') {
            i += 1;
        }
        if i == s {
            return None;
        }
        name = line[s..i].to_string();
        if i >= b.len() || b[i] != b'"' {
            return None;
        }
        i += 1;
    } else if b[i] == b'\'' {
        i += 1;
        let s = i;
        while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_' || b[i] == b'.') {
            i += 1;
        }
        if i == s {
            return None;
        }
        name = line[s..i].to_string();
        if i >= b.len() || b[i] != b'\'' {
            return None;
        }
        i += 1;
    } else {
        let s = i;
        while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
            i += 1;
        }
        if i == s {
            return None;
        }
        name = line[s..i].to_string();
    }
    let sep_start = i;
    while i < b.len() && matches!(b[i], b' ' | b'\t' | b'\n' | b'\r' | 0x0B | 0x0C) {
        i += 1;
    }
    if i >= b.len() || b[i] != b'=' {
        return None;
    }
    i += 1;
    let sep = line[sep_start..i].to_string();
    Some((indent, name, sep, i))
}

/// Package name of a `"pkg"` / `"pkg.*"` row; `None` when not such a row.
pub fn parse_package_row(line: &str) -> Option<String> {
    let t = line.trim_end_matches(|c| c == '\r' || c == '\n');
    let b = t.as_bytes();
    let mut i = 0;
    while i < b.len() && (b[i] == b' ' || b[i] == b'\t') {
        i += 1;
    }
    if i >= b.len() || (b[i] != b'"' && b[i] != b'\'') {
        return None;
    }
    let q = b[i];
    i += 1;
    let inner_start = i;
    while i < b.len() && b[i] != q {
        i += 1;
    }
    if i >= b.len() {
        return None;
    }
    let inner = &t[inner_start..i];
    i += 1;
    let pkg: String = if let Some(stripped) = inner.strip_suffix(".*") {
        if stripped.is_empty()
            || !stripped
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'.')
        {
            return None;
        }
        stripped.to_string()
    } else {
        if inner.is_empty()
            || !inner
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'.')
        {
            return None;
        }
        inner.to_string()
    };
    while i < b.len() && (b[i] == b' ' || b[i] == b'\t') {
        i += 1;
    }
    if i < b.len() && b[i] == b',' {
        i += 1;
    }
    while i < b.len() && (b[i] == b' ' || b[i] == b'\t') {
        i += 1;
    }
    if i < b.len() {
        if b[i] != b'#' {
            return None;
        }
    }
    Some(pkg)
}

/// Inner texts of `'..'` / `".."` strings without a newline or mixed quotes.
pub fn quoted_string_inners(line: &str) -> Vec<String> {
    let b = line.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'"' || b[i] == b'\'' {
            let q = b[i];
            let mut j = i + 1;
            while j < b.len() && b[j] != b'"' && b[j] != b'\'' && b[j] != b'\n' && b[j] != b'\r'
            {
                j += 1;
            }
            if j < b.len() && b[j] == q {
                out.push(line[i + 1..j].to_string());
                i = j + 1;
                continue;
            }
        }
        i += 1;
    }
    out
}

/// Every `"..."` entry of startup-list text (no backslash, no newline).
pub fn startup_entries(text: &str) -> Vec<String> {
    let b = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'"' {
            let mut j = i + 1;
            while j < b.len() && b[j] != b'"' && b[j] != b'\\' && b[j] != b'\n' && b[j] != b'\r'
            {
                j += 1;
            }
            if j < b.len() && b[j] == b'"' && j > i + 1 {
                out.push(text[i + 1..j].to_string());
                i = j + 1;
                continue;
            }
        }
        i += 1;
    }
    out
}

fn strip_startup_entries(line: &str) -> String {
    let b = line.as_bytes();
    let mut out = String::with_capacity(line.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'"' {
            let mut j = i + 1;
            while j < b.len() && b[j] != b'"' && b[j] != b'\\' && b[j] != b'\n' && b[j] != b'\r'
            {
                j += 1;
            }
            if j < b.len() && b[j] == b'"' && j > i + 1 {
                i = j + 1;
                continue;
            }
        }
        out.push(line[i..].chars().next().unwrap());
        i += line[i..].chars().next().unwrap().len_utf8();
    }
    out
}

fn split_ending(line: &str) -> (&str, &str) {
    if line.ends_with("\r\n") {
        (&line[..line.len() - 2], &line[line.len() - 2..])
    } else if line.ends_with('\n') || line.ends_with('\r') {
        (&line[..line.len() - 1], &line[line.len() - 1..])
    } else {
        (line, "")
    }
}

/// First and last index of the `[tool.hermes] update-startup-files` array.
pub fn startup_span(lines: &[String]) -> Option<(usize, usize)> {
    let mut table = String::new();
    let mut first: Option<usize> = None;
    for (index, line) in lines.iter().enumerate() {
        if first.is_none() {
            if let Some(h) = parse_header_table(line) {
                table = h;
            } else if table == STARTUP_TABLE && is_startup_start(line) {
                first = Some(index);
            }
        }
        let f = match first {
            Some(v) => v,
            None => continue,
        };
        let code = strip_startup_entries(line).split('#').next().unwrap_or("").to_string();
        let hay = if index == f {
            match code.split_once('[') {
                Some((_, after)) => after.to_string(),
                None => String::new(),
            }
        } else {
            code
        };
        if hay.contains(']') {
            return Some((f, index));
        }
    }
    None
}

fn is_startup_start(line: &str) -> bool {
    let b = line.as_bytes();
    let mut i = 0;
    while i < b.len() && (b[i] == b' ' || b[i] == b'\t') {
        i += 1;
    }
    let key = STARTUP_KEY.as_bytes();
    if b.len() < i + key.len() || &b[i..i + key.len()] != key {
        return false;
    }
    i += key.len();
    while i < b.len() && (b[i] == b' ' || b[i] == b'\t') {
        i += 1;
    }
    if i >= b.len() || b[i] != b'=' {
        return false;
    }
    i += 1;
    while i < b.len() && (b[i] == b' ' || b[i] == b'\t') {
        i += 1;
    }
    i < b.len() && b[i] == b'['
}

/// Rewrite one TOML line: `(new line, or None to drop; changed?)`.
pub fn rewrite_line(
    line: &str,
    table: &str,
    plan: &Plan,
    shimmed: &HashSet<String>,
) -> (Option<String>, bool) {
    if (ENTRY_TABLES.contains(&table) || table.starts_with("project.entry-points."))
        && let Some((s, e, module)) = parse_entry_module(line)
        && let Some(new) = current_name(&module, &plan.renames)
    {
        return (Some(format!("{}{}{}", &line[..s], new, &line[e..])), true);
    }
    if table == "tool.setuptools.package-data"
        && let Some((indent, key, sep, end)) = parse_data_key(line)
        && let Some(new) = current_name(&key, &plan.renames)
    {
        return (Some(format!("{indent}\"{new}\"{sep}{}", &line[end..])), true);
    }
    if PACKAGE_TABLES.contains(&table)
        && let Some(pkg) = parse_package_row(line)
        && plan.is_module(&pkg)
        && !shimmed.contains(&pkg)
    {
        return (None, true);
    }
    (Some(line.to_string()), false)
}

/// Startup-list lines with each moved entry respelled: `(new lines, changed)`.
pub fn rewrite_startup(
    block: &[String],
    moved: &HashMap<String, String>,
    generated: &HashSet<String>,
) -> (Vec<String>, usize) {
    let joined = block.join("");
    let mut present: HashSet<String> = startup_entries(&joined).into_iter().collect();
    let mut count = 0usize;
    let mut out: Vec<String> = Vec::new();
    for line in block {
        let (body, ending) = split_ending(line);
        let rewritten_body = rewrite_startup_body(body, moved, generated, &mut present, &mut count);
        let new_line = format!("{rewritten_body}{ending}");
        if new_line == *line {
            out.push(line.clone());
        } else if rewritten_body.trim().is_empty() {
            continue;
        } else {
            out.extend(wrapped(&new_line));
        }
    }
    (out, count)
}

fn rewrite_startup_body(
    body: &str,
    moved: &HashMap<String, String>,
    generated: &HashSet<String>,
    present: &mut HashSet<String>,
    count: &mut usize,
) -> String {
    let b = body.as_bytes();
    let mut out = String::with_capacity(body.len() + 16);
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'"' {
            let mut j = i + 1;
            while j < b.len() && b[j] != b'"' && b[j] != b'\\' && b[j] != b'\n' && b[j] != b'\r'
            {
                j += 1;
            }
            if j < b.len() && b[j] == b'"' && j > i + 1 {
                let old = body[i + 1..j].to_string();
                let mut sep_end = j + 1;
                let mut has_sep = false;
                let mut s = j + 1;
                while s < b.len() && (b[s] == b' ' || b[s] == b'\t' || b[s] == b'\r') {
                    s += 1;
                }
                if s < b.len() && b[s] == b',' {
                    s += 1;
                    while s < b.len() && (b[s] == b' ' || b[s] == b'\t') {
                        s += 1;
                    }
                    has_sep = true;
                    sep_end = s;
                }
                let whole = body[i..sep_end].to_string();
                if old.contains('\n') || old.contains('\\') {
                    out.push_str(&whole);
                    i = sep_end;
                    continue;
                }
                match moved.get(&old) {
                    None => {
                        out.push_str(&whole);
                    }
                    Some(new_path) => {
                        let mut names: Vec<String> = Vec::new();
                        if generated.contains(&old) {
                            names.push(old.clone());
                        }
                        if !present.contains(new_path) {
                            names.push(new_path.clone());
                        }
                        present.insert(new_path.clone());
                        if names == vec![old.clone()] {
                            out.push_str(&whole);
                        } else {
                            *count += 1;
                            if names.is_empty() {
                                // drop the entry and its separator
                            } else {
                                let sep = if has_sep { body[j + 1..sep_end].to_string() } else { String::new() };
                                out.push_str(
                                    &names
                                        .iter()
                                        .map(|n| format!("\"{n}\""))
                                        .collect::<Vec<_>>()
                                        .join(", "),
                                );
                                out.push_str(&sep);
                            }
                        }
                    }
                }
                i = sep_end;
                continue;
            }
        }
        out.push(body[i..].chars().next().unwrap());
        i += body[i..].chars().next().unwrap().len_utf8();
    }
    out
}

/// Split a long plain row of entries into `STARTUP_WIDTH`-bounded lines.
pub fn wrapped(line: &str) -> Vec<String> {
    let (body, ending) = split_ending(line);
    if body.len() <= STARTUP_WIDTH || !is_plain_row(body) {
        return vec![line.to_string()];
    }
    let indent_len = body.len() - body.trim_start_matches(|c| c == ' ' || c == '\t').len();
    let indent = body[..indent_len].to_string();
    let mut rows: Vec<String> = Vec::new();
    let mut row = String::new();
    for name in startup_entries_allow_empty(body) {
        let piece = format!("\"{name}\",");
        if !row.is_empty() && indent.len() + row.len() + 1 + piece.len() > STARTUP_WIDTH {
            rows.push(row);
            row = piece;
        } else if row.is_empty() {
            row = piece;
        } else {
            row = format!("{row} {piece}");
        }
    }
    rows.push(row);
    rows.into_iter()
        .map(|r| format!("{indent}{r}{ending}"))
        .collect()
}

fn startup_entries_allow_empty(body: &str) -> Vec<String> {
    let b = body.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'"' {
            let mut j = i + 1;
            while j < b.len() && b[j] != b'"' && b[j] != b'\n' && b[j] != b'\r' {
                j += 1;
            }
            if j < b.len() && b[j] == b'"' {
                out.push(body[i + 1..j].to_string());
                i = j + 1;
                continue;
            }
        }
        i += 1;
    }
    out
}

fn is_plain_row(body: &str) -> bool {
    let b = body.as_bytes();
    let mut i = 0;
    while i < b.len() && (b[i] == b' ' || b[i] == b'\t' || b[i] == b'\r') {
        i += 1;
    }
    let mut found = false;
    loop {
        if i >= b.len() || b[i] != b'"' {
            return false;
        }
        let mut j = i + 1;
        while j < b.len() && b[j] != b'"' && b[j] != b'\n' && b[j] != b'\r' {
            j += 1;
        }
        if j >= b.len() || b[j] != b'"' {
            return false;
        }
        i = j + 1;
        found = true;
        if i < b.len() && b[i] == b',' {
            i += 1;
            while i < b.len() && (b[i] == b' ' || b[i] == b'\t' || b[i] == b'\r') {
                i += 1;
            }
            if i >= b.len() {
                return found;
            }
            continue;
        }
        while i < b.len() && (b[i] == b' ' || b[i] == b'\t' || b[i] == b'\r') {
            i += 1;
        }
        return found && i >= b.len();
    }
}

fn old_module_for_name(name: &str, kind: &str) -> String {
    let mut old = if PATH_KINDS.contains(&kind) {
        path_to_dotted(name)
    } else {
        name.to_string()
    };
    if let Some(stripped) = old.strip_suffix(".__init__") {
        old = stripped.to_string();
    }
    old
}

fn path_to_dotted(name: &str) -> String {
    let mut parts: Vec<String> = name.split('/').map(|s| s.to_string()).collect();
    if let Some(last) = parts.last_mut() {
        if let Some(pos) = last.rfind('.') {
            if pos > 0 {
                last.truncate(pos);
            }
        }
    }
    parts.join(".")
}

fn dotted_to_py_path(name: &str) -> String {
    format!("{}.py", name.replace('.', "/"))
}

fn parse_string_pairs(text: &str) -> Vec<(String, String)> {
    let b = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'"' || b[i] == b'\'' {
            let q = b[i];
            let mut j = i + 1;
            while j < b.len() && b[j] != q && b[j] != b'\n' && b[j] != b'\r' {
                j += 1;
            }
            if j < b.len() && b[j] == q {
                let key = text[i + 1..j].to_string();
                let mut k = j + 1;
                while k < b.len()
                    && (b[k] == b' ' || b[k] == b'\t' || b[k] == b'\n' || b[k] == b'\r')
                {
                    k += 1;
                }
                if k < b.len() && b[k] == b':' {
                    k += 1;
                    while k < b.len()
                        && (b[k] == b' ' || b[k] == b'\t' || b[k] == b'\n' || b[k] == b'\r')
                    {
                        k += 1;
                    }
                    if k < b.len() && (b[k] == b'"' || b[k] == b'\'') {
                        let q2 = b[k];
                        let mut m = k + 1;
                        while m < b.len() && b[m] != q2 && b[m] != b'\n' && b[m] != b'\r' {
                            m += 1;
                        }
                        if m < b.len() && b[m] == q2 {
                            out.push((key, text[k + 1..m].to_string()));
                            i = m + 1;
                            continue;
                        }
                    }
                }
            }
        }
        i += 1;
    }
    out
}

/// `REQUIRED_NAMES` entries filtered to known shim kinds.
pub fn parse_required_names(text: &str) -> HashMap<String, String> {
    parse_string_pairs(text)
        .into_iter()
        .filter(|(_, v)| KNOWN_KINDS.contains(&v.as_str()))
        .collect()
}

/// `MOVES` table entries.
pub fn parse_moves_table(text: &str) -> HashMap<String, String> {
    parse_string_pairs(text).into_iter().collect()
}

/// Old package names keeping a generated old-path file under them.
pub fn shimmed_packages_from_maps(
    required: &HashMap<String, String>,
    combined: &HashMap<String, String>,
) -> HashSet<String> {
    let mut out = HashSet::new();
    for (name, kind) in required {
        let old = old_module_for_name(name, kind);
        if current_name(&old, combined).is_none() {
            continue;
        }
        let parts: Vec<&str> = old.split('.').collect();
        for size in 1..=parts.len() {
            out.insert(parts[..size].join("."));
        }
    }
    out
}

/// Repository paths keeping a file once their module moved.
pub fn generated_paths_from_maps(
    root: &Path,
    required: &HashMap<String, String>,
    moves: &HashMap<String, String>,
) -> HashSet<String> {
    let mut out = HashSet::new();
    for (name, kind) in required {
        if kind == "hand" {
            continue;
        }
        let old = old_module_for_name(name, kind);
        let Some(new) = current_name(&old, moves) else {
            continue;
        };
        if *kind == "copy" && Path::new(name).extension().and_then(|s| s.to_str()) != Some("py") {
            out.insert(name.clone());
            continue;
        }
        let target: std::path::PathBuf = root.join(new.replace('.', "/"));
        if target.join("__init__.py").is_file() || target.with_extension("py").is_file() {
            out.insert(name.clone());
        }
    }
    for (name, kind) in required {
        if kind == "hand" && current_name(name, moves).is_some() {
            out.insert(dotted_to_py_path(name));
        }
    }
    out
}

fn shimmed_packages_fs(root: &Path, plan: &Plan) -> HashSet<String> {
    let file = root.join("hermes_agent/compat/required_names.py");
    if !file.is_file() {
        return HashSet::new();
    }
    let Ok(bytes) = std::fs::read(&file) else {
        return HashSet::new();
    };
    let text = String::from_utf8_lossy(&bytes);
    let required = parse_required_names(strip_bom(&text));
    let mut combined = plan.moves.clone();
    for (k, v) in &plan.renames {
        combined.insert(k.clone(), v.clone());
    }
    shimmed_packages_from_maps(&required, &combined)
}

fn generated_paths_fs(root: &Path) -> HashSet<String> {
    if !root.join("scripts/move/generate_shims.py").is_file() {
        return HashSet::new();
    }
    let req_path = root.join("hermes_agent/compat/required_names.py");
    let moves_path = root.join("hermes_agent/compat/moves.py");
    let (Ok(req_bytes), Ok(moves_bytes)) = (std::fs::read(&req_path), std::fs::read(&moves_path))
    else {
        return HashSet::new();
    };
    let req_text = String::from_utf8_lossy(&req_bytes);
    let moves_text = String::from_utf8_lossy(&moves_bytes);
    let required = parse_required_names(strip_bom(&req_text));
    let moves = parse_moves_table(strip_bom(&moves_text));
    generated_paths_from_maps(root, &required, &moves)
}

/// Flag lines for TOML values still naming a moved module or path.
pub fn flags_for_line(line: &str, number: usize, table: &str, plan: &Plan) -> Vec<String> {
    let mut out = Vec::new();
    for text in quoted_string_inners(line) {
        let name = text.strip_suffix(".*").unwrap_or(&text).split(':').next().unwrap_or("").to_string();
        if plan.is_target(&name) && !plan.config_keys.contains(&text) {
            let reason = if table.starts_with("tool.setuptools") {
                "package list names a moved package; keep the old name only while a shim lives there"
            } else {
                "TOML value names a moved module; fix by hand"
            };
            out.push(format!("pyproject.toml:{number}  toml  {text}  {reason}"));
        } else if let Some((old, new)) = plan.moved.find_path(&text) {
            out.push(format!(
                "pyproject.toml:{number}  toml  {old}  TOML value names a moved path (now {new})"
            ));
        }
    }
    out
}

fn split_keepends(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut start = 0;
    let b = s.as_bytes();
    for (idx, &c) in b.iter().enumerate() {
        if c == b'\n' {
            out.push(s[start..idx + 1].to_string());
            start = idx + 1;
        }
    }
    if start < s.len() {
        out.push(s[start..].to_string());
    }
    out
}

/// Pure core: rewrite already-split `pyproject.toml` lines.
pub fn rewrite_pyproject_lines(
    mut lines: Vec<String>,
    plan: &Plan,
    shimmed: &HashSet<String>,
    generated: &HashSet<String>,
) -> (Vec<String>, usize, Vec<String>) {
    let moved_map: HashMap<String, String> = plan.moved.paths.iter().cloned().collect();
    let mut count = 0usize;
    let mut startup: Option<(usize, usize)> = startup_span(&lines);
    if let Some((first, last)) = startup {
        let (new_lines, n) = rewrite_startup(&lines[first..=last].to_vec(), &moved_map, generated);
        count = n;
        lines = [&lines[..first], &new_lines[..], &lines[last + 1..]].concat();
        startup = Some((first, first + new_lines.len().saturating_sub(1)));
    }
    let mut table = String::new();
    let mut flags: Vec<String> = Vec::new();
    let mut out: Vec<String> = Vec::new();
    for (idx, line) in lines.iter().enumerate() {
        let number = idx + 1;
        if let Some((s, e)) = startup {
            if s <= idx && idx <= e {
                let _ = number;
                out.push(line.clone());
                continue;
            }
        }
        if line.trim_start_matches(|c| c == ' ' || c == '\t').starts_with('#') {
            out.push(line.clone());
            continue;
        }
        if let Some(h) = parse_header_table(line) {
            table = h;
            out.push(line.clone());
            continue;
        }
        let (new_line, changed) = rewrite_line(line, &table, plan, shimmed);
        if changed {
            count += 1;
            if let Some(nl) = new_line {
                out.push(nl);
            }
            continue;
        }
        out.push(line.clone());
        let is_shimmed_row = PACKAGE_TABLES.contains(&table.as_str())
            && parse_package_row(line)
                .map(|pkg| shimmed.contains(&pkg))
                .unwrap_or(false);
        if !is_shimmed_row {
            flags.extend(flags_for_line(line, number, &table, plan));
        }
    }
    (out, count, flags)
}

/// Rewrite `pyproject.toml` under `root`; return `(sites rewritten, flags)`.
pub fn rewrite_pyproject(
    root: &Path,
    plan: &Plan,
    write: bool,
) -> std::io::Result<(usize, Vec<String>)> {
    let file = root.join("pyproject.toml");
    if !file.is_file() {
        return Ok((0, Vec::new()));
    }
    let bytes = std::fs::read(&file)?;
    let bom = if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        "\u{FEFF}"
    } else {
        ""
    };
    let text = String::from_utf8(
        bytes
            .strip_prefix(&[0xEF, 0xBB, 0xBF][..])
            .unwrap_or(&bytes)
            .to_vec(),
    )
    .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    let lines = split_keepends(&text);
    let shimmed = shimmed_packages_fs(root, plan);
    let generated = generated_paths_fs(root);
    let (out, count, flags) = rewrite_pyproject_lines(lines, plan, &shimmed, &generated);
    if count > 0 && write {
        let mut data = String::from(bom);
        for l in &out {
            data.push_str(l);
        }
        std::fs::write(&file, data.as_bytes())?;
    }
    Ok((count, flags))
}
