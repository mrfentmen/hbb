//! SQLite backend import guard.
//!
//! PARITY: `scripts/ci/check_backend_imports.py` @ a6d60ed (192 LOC, ported
//! 1:1 for the observable surfaces: import/home-read detection, storage-layer
//! allowlist, exit codes, and report wording).
//!
//! Callers reach storage through `persistence/` and `persistence_assembly.py`
//! (`open_persistence`, `open_persistence_reader`, `open_store_admin`). Only
//! those two places name `persistence.sqlite`; tests may import the backend
//! they exercise.
//!
//! DOCUMENTED DIVERGENCE: upstream parses Python with `ast`. This port scans
//! lines (comment- and triple-quote-aware, multiline `from … import (…)` and
//! indented imports included). A file that does not parse as Python is still
//! scanned line-wise here (fail-closed) while upstream returns no findings
//! for it (fail-open). Triple-quoted strings are blanked so docstrings never
//! flag; single/double-quoted strings never flag as imports, and dynamic
//! imports require a quoted literal (`import_module('…')` / `__import__('…')`).

use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// Backend module every guard rule is about.
pub const BACKEND: &str = "persistence.sqlite";

/// Backend directory scanned for process-home reads.
pub const BACKEND_DIR: &str = "persistence/sqlite";

/// Storage-layer owners that may name the backend (prefix match, like
/// upstream `rel.startswith(_OWNERS)`).
pub const OWNERS: &[&str] = &["persistence/", "persistence_assembly.py"];

/// Directory basenames never descended into by the backend-import walk.
pub const SKIP_DIRS: &[&str] = &[
    ".git",
    ".venv",
    "venv",
    "node_modules",
    "__pycache__",
    "tests",
];

/// Files outside the storage layer allowed to import the backend, with the
/// reason upstream records beside each entry.
pub const ALLOWED: &[(&str, &str)] = &[
    (
        "hermes_state_loop_guard.py",
        "the debug loop guard wraps the backend holder's two choke points",
    ),
    (
        "tools/session_search_tool.py",
        "the browse-preview redactor recognises the backend's preview cut by its length",
    ),
];

/// Attribute/import names that read the process or task home.
pub const HOME_READERS: &[&str] = &[
    "get_hermes_home",
    "get_hermes_home_override",
    "get_process_hermes_home",
    "profile_cli_selector",
    "display_hermes_home",
    "get_default_hermes_root",
    "load_config_readonly",
];

/// `(rel, name, reason)` reads inside the backend that are listed with a
/// reason. Any other home-reader import/attribute read in the backend, or
/// any `hermes_state` import there, is an offender.
pub const HOME_READS: &[(&str, &str, &str)] = &[
    (
        "persistence/sqlite/conversation/_store/sessions.py",
        "get_default_hermes_root",
        "the owner name the store stamps: default for the install root, the profile name under <root>/profiles",
    ),
    (
        "persistence/sqlite/admin/_reconcile.py",
        "get_default_hermes_root",
        "the repair command the reconciler prints targets the install the operator's shell resolves",
    ),
    (
        "persistence/sqlite/_state/holders.py",
        "profile_cli_selector",
        "the held-store refusal's -p guidance names the process's active profile",
    ),
    (
        "persistence/sqlite/_state/repair.py",
        "profile_cli_selector",
        "the exhausted-repair error's -p guidance names the process's active profile",
    ),
    (
        "persistence/sqlite/_state/repair.py",
        "get_hermes_home",
        "the writability preflight checks the process home",
    ),
    (
        "persistence/sqlite/_backend.py",
        "get_hermes_home",
        "a store's open binds its own profile folder as the home only when it differs from the current one",
    ),
];

/// Reason an out-of-layer file may import the backend, if listed.
pub fn allowed_reason(rel: &str) -> Option<&'static str> {
    ALLOWED
        .iter()
        .find(|(path, _)| *path == rel)
        .map(|(_, reason)| *reason)
}

/// Reason a `(rel, name)` home read is listed, if listed.
pub fn home_read_reason(rel: &str, name: &str) -> Option<&'static str> {
    HOME_READS
        .iter()
        .find(|(r, n, _)| *r == rel && *n == name)
        .map(|(_, _, reason)| *reason)
}

/// Upstream `_names_backend`: exact match or a dotted child.
pub fn names_backend(name: Option<&str>) -> bool {
    match name {
        Some(n) => n == BACKEND || n.starts_with(&format!("{BACKEND}.")),
        None => false,
    }
}

fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Blank triple-quoted regions on one physical line, tracking state across
/// lines. Contents and delimiters become spaces; other text is kept.
fn blank_triple_line(line: &str, in_single: &mut bool, in_double: &mut bool) -> String {
    let chars: Vec<char> = line.chars().collect();
    let mut out = String::with_capacity(line.len());
    let mut i = 0;
    while i < chars.len() {
        if *in_single {
            if i + 2 < chars.len()
                && chars[i] == '\''
                && chars[i + 1] == '\''
                && chars[i + 2] == '\''
            {
                out.push_str("   ");
                i += 3;
                *in_single = false;
            } else {
                out.push(' ');
                i += 1;
            }
        } else if *in_double {
            if i + 2 < chars.len()
                && chars[i] == '"'
                && chars[i + 1] == '"'
                && chars[i + 2] == '"'
            {
                out.push_str("   ");
                i += 3;
                *in_double = false;
            } else {
                out.push(' ');
                i += 1;
            }
        } else if i + 2 < chars.len()
            && chars[i] == '\''
            && chars[i + 1] == '\''
            && chars[i + 2] == '\''
        {
            out.push_str("   ");
            i += 3;
            *in_single = true;
        } else if i + 2 < chars.len()
            && chars[i] == '"'
            && chars[i + 1] == '"'
            && chars[i + 2] == '"'
        {
            out.push_str("   ");
            i += 3;
            *in_double = true;
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

/// Drop a `#` comment that starts outside a single/double-quoted string.
fn code_without_comment(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let chars: Vec<char> = line.chars().collect();
    let mut i = 0;
    let mut in_single = false;
    let mut in_double = false;
    let mut escaped = false;
    while i < chars.len() {
        let c = chars[i];
        if in_single {
            out.push(c);
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '\'' {
                in_single = false;
            }
        } else if in_double {
            out.push(c);
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                in_double = false;
            }
        } else if c == '\'' {
            in_single = true;
            out.push(c);
        } else if c == '"' {
            in_double = true;
            out.push(c);
        } else if c == '#' {
            break;
        } else {
            out.push(c);
        }
        i += 1;
    }
    out
}

/// Split `from X import Y` remainder at the `import` keyword.
/// Returns `(module, after_import)` with `import` matched as a whole word.
fn split_from_rest(rest: &str) -> Option<(String, String)> {
    for (idx, _) in rest.match_indices("import") {
        let prev = rest[..idx].chars().next_back();
        let next = rest[idx + "import".len()..].chars().next();
        let prev_ok = prev.map_or(true, |c| !is_ident_char(c));
        let next_ok = next.map_or(true, |c| !is_ident_char(c));
        if prev_ok && next_ok {
            return Some((
                rest[..idx].trim().to_string(),
                rest[idx + "import".len()..].to_string(),
            ));
        }
    }
    None
}

fn paren_balance(s: &str) -> i32 {
    let mut depth = 0i32;
    for c in s.chars() {
        if c == '(' {
            depth += 1;
        } else if c == ')' {
            depth -= 1;
        }
    }
    depth
}

/// First whitespace-separated token without trailing `;`/`,` noise.
fn first_token(part: &str) -> &str {
    part.split_whitespace()
        .next()
        .unwrap_or("")
        .trim_end_matches([';', ','])
}

/// Aliases of a `from … import …` list: first token of each comma part,
/// `as`-targets dropped, `;`-tails cut.
fn parse_imported_aliases(combined: &str) -> Vec<String> {
    let list = combined.split(';').next().unwrap_or("");
    let cleaned: String = list
        .chars()
        .map(|c| if c == '(' || c == ')' { ' ' } else { c })
        .collect();
    let mut out = Vec::new();
    for part in cleaned.split(',') {
        let name = first_token(part.trim());
        if !name.is_empty() {
            out.push(name.to_string());
        }
    }
    out
}

fn imported_names_contain_sqlite(combined: &str) -> bool {
    parse_imported_aliases(combined)
        .iter()
        .any(|name| name == "sqlite")
}

/// True when `code` calls `import_module('…')` or `__import__('…')` outside
/// a string with a quoted literal naming the backend.
fn contains_backend_dynamic_import(code: &str) -> bool {
    let chars: Vec<char> = code.chars().collect();
    let mut i = 0;
    let mut in_single = false;
    let mut in_double = false;
    let mut escaped = false;
    while i < chars.len() {
        let c = chars[i];
        if in_single {
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '\'' {
                in_single = false;
            }
            i += 1;
            continue;
        }
        if in_double {
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                in_double = false;
            }
            i += 1;
            continue;
        }
        if c == '\'' {
            in_single = true;
            i += 1;
            continue;
        }
        if c == '"' {
            in_double = true;
            i += 1;
            continue;
        }
        if c == '#' {
            break;
        }
        let rest: String = chars[i..].iter().collect();
        let hit = if rest.starts_with("import_module") {
            let prev = if i == 0 { None } else { Some(chars[i - 1]) };
            let next = chars.get(i + "import_module".len()).copied();
            let prev_ok = prev.map_or(true, |p| !is_ident_char(p));
            let next_ok = next.map_or(true, |p| !is_ident_char(p));
            if prev_ok && next_ok {
                Some("import_module".len())
            } else {
                None
            }
        } else if rest.starts_with("__import__") {
            let prev = if i == 0 { None } else { Some(chars[i - 1]) };
            let next = chars.get(i + "__import__".len()).copied();
            let prev_ok = prev.map_or(true, |p| !is_ident_char(p));
            let next_ok = next.map_or(true, |p| !is_ident_char(p));
            if prev_ok && next_ok {
                Some("__import__".len())
            } else {
                None
            }
        } else {
            None
        };
        if let Some(len) = hit {
            let mut j = i + len;
            while j < chars.len() && chars[j].is_whitespace() {
                j += 1;
            }
            if j < chars.len() && chars[j] == '(' {
                j += 1;
                while j < chars.len() && chars[j].is_whitespace() {
                    j += 1;
                }
                // Optional bytes/text prefixes (r/u/b combinations).
                while j < chars.len() && "rRuUbB".contains(chars[j]) {
                    if j + 1 < chars.len() && (chars[j + 1] == '\'' || chars[j + 1] == '"') {
                        j += 1;
                        break;
                    }
                    break;
                }
                if j < chars.len() && (chars[j] == '\'' || chars[j] == '"') {
                    let quote = chars[j];
                    j += 1;
                    let mut lit = String::new();
                    let mut esc = false;
                    while j < chars.len() {
                        let q = chars[j];
                        if esc {
                            lit.push(q);
                            esc = false;
                        } else if q == '\\' {
                            esc = true;
                        } else if q == quote {
                            break;
                        } else {
                            lit.push(q);
                        }
                        j += 1;
                    }
                    if names_backend(Some(lit.trim())) {
                        return true;
                    }
                }
            }
            i += len;
        } else {
            i += 1;
        }
    }
    false
}

/// Attribute readers on one comment-stripped, triple-blanked line:
/// every `.name` outside strings whose name is a home reader.
fn attribute_readers_on_line(code: &str) -> Vec<String> {
    let readers: HashSet<&str> = HOME_READERS.iter().copied().collect();
    let chars: Vec<char> = code.chars().collect();
    let mut found = Vec::new();
    let mut i = 0;
    let mut in_single = false;
    let mut in_double = false;
    let mut escaped = false;
    while i < chars.len() {
        let c = chars[i];
        if in_single {
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '\'' {
                in_single = false;
            }
            i += 1;
            continue;
        }
        if in_double {
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                in_double = false;
            }
            i += 1;
            continue;
        }
        if c == '\'' {
            in_single = true;
            i += 1;
            continue;
        }
        if c == '"' {
            in_double = true;
            i += 1;
            continue;
        }
        if c == '#' {
            break;
        }
        if c == '.' {
            let mut j = i + 1;
            while j < chars.len() && chars[j].is_whitespace() {
                j += 1;
            }
            let start = j;
            while j < chars.len() && is_ident_char(chars[j]) {
                j += 1;
            }
            if start < j {
                let name: String = chars[start..j].iter().collect();
                if readers.contains(name.as_str()) && !found.contains(&name) {
                    found.push(name);
                }
                i = j;
                continue;
            }
        }
        i += 1;
    }
    found
}

fn preprocess_lines(source: &str) -> Vec<String> {
    let source = source.strip_prefix('\u{FEFF}').unwrap_or(source);
    let mut in_single = false;
    let mut in_double = false;
    source
        .lines()
        .map(|line| {
            let blanked = blank_triple_line(line, &mut in_single, &mut in_double);
            code_without_comment(&blanked)
        })
        .collect()
}

/// Line numbers of the backend imports in `source`.
///
/// PARITY: `backend_import_lines` — `import persistence.sqlite…`,
/// `from persistence.sqlite… import`, `from persistence import sqlite`
/// (alone or among names, any layout incl. parenthesised multiline), and
/// `importlib.import_module('persistence.sqlite…')` / `__import__` with a
/// literal name. Relative `from . import …` never counts.
pub fn backend_import_lines(source: &str) -> Vec<usize> {
    let codes = preprocess_lines(source);
    let mut lines: Vec<usize> = Vec::new();
    let mut i = 0;
    while i < codes.len() {
        let lineno = i + 1;
        let stripped = codes[i].trim_start().to_string();
        let mut flagged = false;
        if stripped.starts_with("import ") || stripped.starts_with("import\t") {
            let remainder = stripped
                .strip_prefix("import")
                .unwrap_or("")
                .trim_start()
                .to_string();
            let list = remainder.split(';').next().unwrap_or("");
            for part in list.split(',') {
                if names_backend(Some(first_token(part.trim()))) {
                    flagged = true;
                    break;
                }
            }
        } else if stripped.starts_with("from ") || stripped.starts_with("from\t") {
            let rest = stripped
                .strip_prefix("from")
                .unwrap_or("")
                .trim_start()
                .to_string();
            if let Some((module, after)) = split_from_rest(&rest) {
                if !module.starts_with('.') {
                    if names_backend(Some(module.trim())) {
                        flagged = true;
                    } else if module.trim() == "persistence" {
                        let mut combined = after.clone();
                        let mut j = i;
                        while paren_balance(&combined) > 0 && j + 1 < codes.len() {
                            j += 1;
                            combined.push(' ');
                            combined.push_str(codes[j].trim());
                        }
                        if imported_names_contain_sqlite(&combined) {
                            flagged = true;
                        }
                        if j != i {
                            if flagged {
                                lines.push(lineno);
                            }
                            if contains_backend_dynamic_import(&codes[i]) {
                                if !flagged {
                                    lines.push(lineno);
                                }
                            }
                            i = j + 1;
                            continue;
                        }
                    }
                }
            }
        }
        if contains_backend_dynamic_import(&codes[i]) {
            flagged = true;
        }
        if flagged {
            lines.push(lineno);
        }
        i += 1;
    }
    lines.sort_unstable();
    lines.dedup();
    lines
}

/// `(line, name)` of each home-reader import/attribute read and each
/// `hermes_state` import in `source`.
///
/// PARITY: `home_read_lines` — `import hermes_state…`,
/// `from hermes_state… import …`, `from … import <reader>` (any module,
/// even relative), and any `.<reader>` attribute read.
pub fn home_read_lines(source: &str) -> Vec<(usize, String)> {
    let codes = preprocess_lines(source);
    let readers: HashSet<&str> = HOME_READERS.iter().copied().collect();
    let mut found: HashSet<(usize, String)> = HashSet::new();
    let mut i = 0;
    while i < codes.len() {
        let lineno = i + 1;
        let stripped = codes[i].trim_start().to_string();
        if stripped.starts_with("import ") || stripped.starts_with("import\t") {
            let remainder = stripped
                .strip_prefix("import")
                .unwrap_or("")
                .trim_start()
                .to_string();
            let list = remainder.split(';').next().unwrap_or("");
            for part in list.split(',') {
                let name = first_token(part.trim());
                if name.starts_with("hermes_state") {
                    found.insert((lineno, "hermes_state".to_string()));
                }
            }
        } else if stripped.starts_with("from ") || stripped.starts_with("from\t") {
            let rest = stripped
                .strip_prefix("from")
                .unwrap_or("")
                .trim_start()
                .to_string();
            if let Some((module, after)) = split_from_rest(&rest) {
                let module_trim = module.trim().to_string();
                if !module_trim.starts_with('.') && module_trim.starts_with("hermes_state") {
                    found.insert((lineno, "hermes_state".to_string()));
                }
                let mut combined = after.clone();
                let mut j = i;
                while paren_balance(&combined) > 0 && j + 1 < codes.len() {
                    j += 1;
                    combined.push(' ');
                    combined.push_str(codes[j].trim());
                }
                for alias in parse_imported_aliases(&combined) {
                    if readers.contains(alias.as_str()) {
                        found.insert((lineno, alias));
                    }
                }
                for name in attribute_readers_on_line(&codes[i]) {
                    found.insert((lineno, name));
                }
                if j != i {
                    i = j + 1;
                    continue;
                }
            }
        }
        for name in attribute_readers_on_line(&codes[i]) {
            found.insert((lineno, name));
        }
        i += 1;
    }
    let mut out: Vec<(usize, String)> = found.into_iter().collect();
    out.sort();
    out
}

fn posix_rel(root: &Path, path: &Path) -> Option<String> {
    path.strip_prefix(root)
        .ok()
        .map(|rel| rel.to_string_lossy().replace('\\', "/"))
}

fn is_owner_rel(rel: &str) -> bool {
    OWNERS.iter().any(|owner| rel.starts_with(owner))
}

fn is_allowed_rel(rel: &str) -> bool {
    ALLOWED.iter().any(|(path, _)| *path == rel)
}

fn read_source(path: &Path) -> Option<String> {
    let bytes = std::fs::read(path).ok()?;
    let text = String::from_utf8(bytes).ok()?;
    Some(
        text.strip_prefix('\u{FEFF}')
            .unwrap_or(&text)
            .to_string(),
    )
}

fn visit_sorted(dir: &Path, skip_dirs: bool, out: &mut Vec<PathBuf>) {
    let entries = match std::fs::read_dir(dir) {
        Ok(r) => r,
        Err(_) => return,
    };
    let mut files: Vec<PathBuf> = Vec::new();
    let mut subdirs: Vec<PathBuf> = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let file_type = match entry.file_type() {
            Ok(t) => t,
            Err(_) => continue,
        };
        if file_type.is_symlink() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        if file_type.is_dir() {
            if skip_dirs && SKIP_DIRS.contains(&name.as_str()) {
                continue;
            }
            subdirs.push(path);
        } else if file_type.is_file() && name.ends_with(".py") {
            files.push(path);
        }
    }
    files.sort();
    subdirs.sort();
    out.extend(files);
    for dir in subdirs {
        visit_sorted(&dir, skip_dirs, out);
    }
}

/// `(path, line)` of every backend import outside the storage layer.
///
/// PARITY: `find_backend_imports` — skips `persistence/`,
/// `persistence_assembly.py`, `_ALLOWED` files, `_SKIP_DIRS` subtrees, and
/// unreadable files; skips files without `sqlite` before parsing.
pub fn find_backend_imports(root: &Path) -> Result<Vec<(String, usize)>, String> {
    if !root.is_dir() {
        return Err(format!(
            "repository root is not a directory: {}",
            root.display()
        ));
    }
    let mut paths: Vec<PathBuf> = Vec::new();
    visit_sorted(root, true, &mut paths);
    let mut offenders = Vec::new();
    for path in paths {
        let Some(rel) = posix_rel(root, &path) else {
            continue;
        };
        if is_owner_rel(&rel) || is_allowed_rel(&rel) {
            continue;
        }
        let Some(source) = read_source(&path) else {
            continue;
        };
        if !source.contains("sqlite") {
            continue;
        }
        for line in backend_import_lines(&source) {
            offenders.push((rel.clone(), line));
        }
    }
    Ok(offenders)
}

/// `(offenders, listed-present)` for the backend tree.
///
/// PARITY: `find_backend_home_reads` — every unlisted home-reader or
/// `hermes_state` read under `persistence/sqlite/`, plus the listed reads
/// still present.
pub fn find_backend_home_reads(
    root: &Path,
) -> (
    Vec<(String, usize, String)>,
    HashSet<(String, String)>,
) {
    let base = root.join(BACKEND_DIR);
    if !base.is_dir() {
        return (Vec::new(), HashSet::new());
    }
    let mut paths: Vec<PathBuf> = Vec::new();
    visit_sorted(&base, false, &mut paths);
    paths.sort();
    let mut offenders = Vec::new();
    let mut listed = HashSet::new();
    for path in paths {
        let Some(rel) = posix_rel(root, &path) else {
            continue;
        };
        let Some(source) = read_source(&path) else {
            continue;
        };
        for (line, name) in home_read_lines(&source) {
            if home_read_reason(&rel, &name).is_some() {
                listed.insert((rel.clone(), name));
            } else {
                offenders.push((rel.clone(), line, name));
            }
        }
    }
    (offenders, listed)
}

/// `_ALLOWED` entries whose file is gone (notes, never failures).
pub fn missing_allowed(root: &Path) -> Vec<String> {
    let mut out: Vec<String> = ALLOWED
        .iter()
        .map(|(rel, _)| (*rel).to_string())
        .filter(|rel| !root.join(rel).exists())
        .collect();
    out.sort();
    out
}

/// Listed `_HOME_READS` pairs no longer present (notes, never failures).
pub fn stale_home_reads(
    root: &Path,
    listed: &HashSet<(String, String)>,
) -> Vec<(String, String)> {
    if !root.join(BACKEND_DIR).is_dir() {
        return Vec::new();
    }
    let mut out: Vec<(String, String)> = HOME_READS
        .iter()
        .map(|(rel, name, _)| (rel.to_string(), name.to_string()))
        .filter(|pair| !listed.contains(pair))
        .collect();
    out.sort();
    out
}

/// Outcome of the repository check (mirrors `main` without exiting).
pub struct CheckOutcome {
    /// Backend imports outside the storage layer.
    pub backend_offenders: Vec<(String, usize)>,
    /// Unlisted home reads / stand-in imports inside the backend.
    pub home_offenders: Vec<(String, usize, String)>,
    /// Allowlist entries whose file is gone.
    pub missing_allowed: Vec<String>,
    /// Listed home reads no longer present.
    pub stale_reads: Vec<(String, String)>,
}

impl CheckOutcome {
    /// True when the check fails (offenders present; notes never fail).
    pub fn failed(&self) -> bool {
        !self.backend_offenders.is_empty() || !self.home_offenders.is_empty()
    }

    /// Process exit code: 1 on violation, 0 when clean.
    pub fn exit_code(&self) -> i32 {
        if self.failed() {
            1
        } else {
            0
        }
    }

    /// Report lines in upstream `main` order.
    pub fn messages(&self) -> Vec<String> {
        let mut out = Vec::new();
        for rel in &self.missing_allowed {
            out.push(format!(
                "note: {rel} is gone; drop its entry from _ALLOWED in scripts/ci/check_backend_imports.py"
            ));
        }
        for (rel, name) in &self.stale_reads {
            out.push(format!(
                "note: {rel} no longer reads {name}; drop its entry from _HOME_READS in scripts/ci/check_backend_imports.py"
            ));
        }
        if !self.backend_offenders.is_empty() {
            out.push(format!("::error::{BACKEND} is imported outside the storage layer"));
            for (rel, line) in &self.backend_offenders {
                out.push(format!("  {rel}:{line}"));
            }
            out.push(
                "Open storage through persistence_assembly (open_persistence, open_persistence_reader, open_store_admin) and use the contracts in persistence/.".to_string(),
            );
        }
        if !self.home_offenders.is_empty() {
            out.push(
                "::error::the SQLite backend reads the process or task home, or imports hermes_state, where _HOME_READS lists no reason".to_string(),
            );
            for (rel, line, name) in &self.home_offenders {
                out.push(format!("  {rel}:{line} {name}"));
            }
            out.push(
                "A store reads beside its own profile folder (its ProfileScope); a process-home read the backend needs goes in _HOME_READS with its reason.".to_string(),
            );
        }
        if !self.failed() {
            out.push(format!(
                "No {BACKEND} imports outside persistence/ and persistence_assembly.py, and no unlisted home read in it."
            ));
        }
        out
    }
}

/// Run the full guard against `root` (mirrors `main`).
///
/// `Err` when `root` is not a directory. Otherwise the outcome carries the
/// offenders plus the gone/stale notes; `exit_code`/`messages` render it.
pub fn check_repository(root: &Path) -> Result<CheckOutcome, String> {
    if !root.is_dir() {
        return Err(format!(
            "repository root is not a directory: {}",
            root.display()
        ));
    }
    let backend_offenders = find_backend_imports(root)?;
    let (home_offenders, listed) = find_backend_home_reads(root);
    Ok(CheckOutcome {
        backend_offenders,
        home_offenders,
        missing_allowed: missing_allowed(root),
        stale_reads: stale_home_reads(root, &listed),
    })
}
