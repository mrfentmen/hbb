//! Module renames recorded by a move commit: the paths `git mv` changed, as dotted module names.
//!
//! PARITY: scripts/move/renames.py @ a6d60ed (whole module, 199 LOC).
//!
//! Pure helpers (`current_name`, `emptied_folders`, `MovedPaths`) are
//! deterministic string/set rewrites. The `renamed_paths` / `moved_modules` /
//! `module_renames` / `config_keys` probes shell out to `git` with a 120s
//! timeout, mirroring upstream `subprocess.run(..., check=True, timeout=120)`.
//! `config_keys` parses `DEFAULT_CONFIG` with a small dict-literal reader
//! that collects the same dotted string-key paths as the upstream AST walk
//! (dict values only; lists, calls, and non-string keys contribute nothing).

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Timeout for every `git` probe, mirroring upstream `timeout=120`.
pub const GIT_TIMEOUT_SECS: u64 = 120;

/// Failure of a `git` probe.
#[derive(Debug)]
pub enum GitError {
    /// Spawning or waiting on `git` failed.
    Io(String),
    /// `git` did not finish within [`GIT_TIMEOUT_SECS`].
    Timeout,
    /// `git` exited non-zero; carries stderr.
    Failed(String),
}

impl fmt::Display for GitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => write!(f, "git io error: {e}"),
            Self::Timeout => write!(f, "git timed out"),
            Self::Failed(e) => write!(f, "git failed: {e}"),
        }
    }
}

impl std::error::Error for GitError {}

/// Run `git -C <repo> <args>`, capturing stdout. Non-zero exit is an error.
pub fn git(repo: &Path, args: &[&str]) -> Result<String, GitError> {
    let mut command = Command::new("git");
    command
        .arg("-C")
        .arg(repo)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command.spawn().map_err(|e| GitError::Io(e.to_string()))?;
    let deadline = Instant::now() + Duration::from_secs(GIT_TIMEOUT_SECS);
    let status = loop {
        match child.try_wait().map_err(|e| GitError::Io(e.to_string()))? {
            Some(status) => break status,
            None => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(GitError::Timeout);
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    };
    let mut stdout = String::new();
    let mut stderr = String::new();
    if let Some(mut out) = child.stdout.take() {
        use std::io::Read as _;
        let _ = out.read_to_string(&mut stdout);
    }
    if let Some(mut err) = child.stderr.take() {
        use std::io::Read as _;
        let _ = err.read_to_string(&mut stderr);
    }
    if status.code().unwrap_or(-1) != 0 {
        return Err(GitError::Failed(stderr));
    }
    Ok(stdout)
}

/// The new name for `name` by its longest dotted prefix that is a key of `renames`.
pub fn current_name(name: &str, renames: &HashMap<String, String>) -> Option<String> {
    let parts: Vec<&str> = name.split('.').collect();
    for size in (1..=parts.len()).rev() {
        let old = parts[..size].join(".");
        if let Some(new) = renames.get(&old) {
            return Some(format!("{}{}", new, &name[old.len()..]));
        }
    }
    None
}

/// Last path component of a posix path (`a/b.py` -> `b.py`).
fn posix_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// Posix parent (`a/b.py` -> `a`; `a` -> `.`), mirroring `PurePosixPath.parent`.
fn posix_parent(path: &str) -> String {
    match path.rfind('/') {
        Some(0) => "/".to_string(),
        Some(i) => path[..i].to_string(),
        None => ".".to_string(),
    }
}

/// Every ancestor directory of a posix path, ending in `.`.
fn posix_parents(path: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = posix_parent(path);
    loop {
        out.push(cur.clone());
        if cur == "." || cur == "/" {
            break;
        }
        cur = posix_parent(&cur);
    }
    out
}

/// Folders the move took away: those above a moved file whose every tracked file moved.
///
/// `tree` is every tracked path before the move. A folder that keeps one file
/// stayed, however many left it.
pub fn emptied_folders<'a>(
    tree: impl IntoIterator<Item = &'a str>,
    paths: &[(String, String)],
) -> HashSet<String> {
    let moved: HashSet<&str> = paths.iter().map(|(old, _)| old.as_str()).collect();
    let mut kept: HashSet<String> = HashSet::new();
    for path in tree {
        if moved.contains(path) {
            continue;
        }
        for parent in posix_parents(path) {
            kept.insert(parent);
        }
    }
    let mut above: HashSet<String> = HashSet::new();
    for (old, _) in paths {
        for parent in posix_parents(old) {
            above.insert(parent);
        }
    }
    above
        .into_iter()
        .filter(|p| !kept.contains(p) && p != ".")
        .collect()
}

/// What a move took away, as path text: the files it renamed and the folders it emptied.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MovedPaths {
    /// `(old, new)` path pairs the move renamed.
    pub paths: Vec<(String, String)>,
    /// Folders left with no tracked files.
    pub emptied: HashSet<String>,
}

impl MovedPaths {
    /// Build from renamed pairs and emptied folders.
    pub fn new(paths: Vec<(String, String)>, emptied: HashSet<String>) -> Self {
        Self { paths, emptied }
    }

    /// Path-shaped text that starts with the top-level name of a moved path.
    fn pattern_source(&self) -> Option<String> {
        let mut seen: HashSet<String> = HashSet::new();
        for (old, _) in &self.paths {
            let top = old.split('/').next().unwrap_or(old).to_string();
            seen.insert(top);
        }
        if seen.is_empty() {
            return None;
        }
        let mut tops: Vec<String> = seen.into_iter().collect();
        tops.sort_by(|a, b| b.len().cmp(&a.len()).then_with(|| a.cmp(b)));
        let alts = tops
            .iter()
            .map(|t| regex::escape(t))
            .collect::<Vec<_>>()
            .join("|");
        Some(format!(
            r"(?<![\w/.-])((?:{alts})(?:/[\w.-]+)*/?)"
        ))
    }

    /// Compiled [`pattern_source`][Self::pattern_source]; `None` when nothing moved.
    pub fn path_pattern(&self) -> Option<fancy_regex::Regex> {
        self.pattern_source()
            .map(|pat| fancy_regex::Regex::new(&pat).expect("move_renames path pattern"))
    }

    /// Every old file path this move renamed and every folder it emptied.
    pub fn old_tree(&self) -> HashSet<String> {
        let mut out: HashSet<String> = HashSet::new();
        for (old, _) in &self.paths {
            out.insert(old.clone());
        }
        for e in &self.emptied {
            out.insert(e.clone());
        }
        out
    }

    /// Old -> new path text a by-path literal can carry: each moved file and
    /// each moved directory, longest old path first.
    pub fn old_paths(&self) -> Vec<(String, String)> {
        let mut order: Vec<String> = Vec::new();
        let mut map: HashMap<String, String> = HashMap::new();
        for (old, new) in &self.paths {
            if old.ends_with(".py") && !map.contains_key(old) {
                order.push(old.clone());
            }
            if old.ends_with(".py") {
                map.insert(old.clone(), new.clone());
            }
        }
        for (old, new) in &self.paths {
            let old_dir = posix_parent(old);
            let new_dir = posix_parent(new);
            if self.emptied.contains(&old_dir) && old_dir != new_dir {
                let key = format!("{old_dir}/");
                let val = format!("{new_dir}/");
                if !map.contains_key(&key) {
                    order.push(key.clone());
                }
                map.insert(key, val);
            }
        }
        let mut out: Vec<(String, String)> = order
            .into_iter()
            .map(|k| {
                let v = map.remove(&k).expect("move_renames order/map sync");
                (k, v)
            })
            .collect();
        out.sort_by(|a, b| b.0.len().cmp(&a.0.len()));
        out
    }

    /// Old -> new path lookup backing [`find_path`][Self::find_path].
    pub fn new_path(&self) -> HashMap<String, String> {
        self.old_paths().into_iter().collect()
    }

    /// The name of the outermost file or folder each moved path lost.
    pub fn folders(&self) -> HashSet<String> {
        let tree = self.old_tree();
        let mut out: HashSet<String> = HashSet::new();
        for (old, _) in &self.paths {
            let parts: Vec<&str> = old.split('/').collect();
            for size in 1..=parts.len() {
                if tree.contains(&parts[..size].join("/")) {
                    out.insert(parts[size - 1].to_string());
                    break;
                }
            }
        }
        out
    }

    /// Names of the files that left a folder that stays.
    pub fn departed_files(&self) -> HashSet<String> {
        let mut out: HashSet<String> = HashSet::new();
        for (old, _) in &self.paths {
            let parent = posix_parent(old);
            if parent != "." && !self.emptied.contains(&parent) {
                out.insert(posix_name(old).to_string());
            }
        }
        out
    }

    /// `(old, new)` for the first moved file or folder `text` names.
    pub fn find_path(&self, text: &str) -> Option<(String, String)> {
        let re = self.path_pattern()?;
        let tree = self.old_tree();
        let news = self.new_path();
        if text.ends_with('/')
            && !text[..text.len() - 1].contains('/')
            && tree.contains(&text[..text.len() - 1])
        {
            return Some((
                text.to_string(),
                news.get(text).cloned().unwrap_or_default(),
            ));
        }
        for caps in re.captures_iter(text) {
            let Ok(caps) = caps else { continue };
            let Some(m) = caps.get(1) else { continue };
            let stripped = m.as_str().trim_end_matches('/');
            if stripped.is_empty() {
                continue;
            }
            let parts: Vec<&str> = stripped.split('/').collect();
            for size in (1..=parts.len()).rev() {
                let old = parts[..size].join("/");
                if tree.contains(&old) && (size > 1 || old.ends_with(".py")) {
                    let key = if old.ends_with(".py") {
                        old.clone()
                    } else {
                        format!("{old}/")
                    };
                    let val = news.get(&key).cloned().unwrap_or_default();
                    return Some((key, val));
                }
            }
        }
        None
    }
}

/// Old -> new paths of every file `commit` renamed, `__init__.py` files paired by directory.
pub fn renamed_paths(repo: &Path, commit: &str) -> Result<Vec<(String, String)>, GitError> {
    let parent = format!("{commit}^");
    let status = git(repo, &["diff", "-M", "--name-status", &parent, commit])?;
    let mut moved: Vec<(String, String)> = Vec::new();
    let mut inits: Vec<(String, String)> = Vec::new();
    let mut deleted: Vec<String> = Vec::new();
    let mut added: HashSet<String> = HashSet::new();
    for line in status.lines() {
        if line.is_empty() {
            continue;
        }
        let mut cols = line.split('\t');
        let Some(kind) = cols.next() else { continue };
        let rest: Vec<&str> = cols.collect();
        if kind.starts_with('R') {
            if rest.len() >= 2 && posix_name(rest[0]) == "__init__.py" {
                inits.push((rest[0].to_string(), rest[1].to_string()));
                deleted.push(rest[0].to_string());
                added.insert(rest[1].to_string());
            } else if rest.len() >= 2 {
                moved.push((rest[0].to_string(), rest[1].to_string()));
            }
        } else if kind == "D" {
            if let Some(p) = rest.first() {
                deleted.push(p.to_string());
            }
        } else if kind == "A" {
            if let Some(p) = rest.first() {
                added.insert(p.to_string());
            }
        }
    }
    let mut directories: HashMap<String, String> = HashMap::new();
    for (old, new) in &moved {
        let mut old_dir = posix_parent(old);
        let mut new_dir = posix_parent(new);
        while old_dir != "." && old_dir != new_dir && posix_name(&old_dir) == posix_name(&new_dir) {
            directories.entry(old_dir.clone()).or_insert_with(|| new_dir.clone());
            old_dir = posix_parent(&old_dir);
            new_dir = posix_parent(&new_dir);
        }
    }
    let git_pairs: HashMap<String, String> = inits.into_iter().collect();
    for old in &deleted {
        if posix_name(old) != "__init__.py" {
            continue;
        }
        let old_dir = posix_parent(old);
        let next = if let Some(d) = directories.get(&old_dir) {
            Some(format!("{d}/__init__.py"))
        } else {
            git_pairs.get(old).cloned()
        };
        if let Some(next) = next {
            if added.contains(&next) {
                moved.push((old.clone(), next));
            }
        }
    }
    Ok(moved)
}

/// Dotted name of a `.py` path; the import root is the nearest parent without `__init__.py`.
pub fn _module_name(path: &str, packages: &HashSet<String>) -> String {
    let stripped = match path.rfind('/') {
        Some(slash) => {
            let (dir, base) = (&path[..slash], &path[slash + 1..]);
            match base.rfind('.') {
                Some(dot) => format!("{dir}/{}", &base[..dot]),
                None => path.to_string(),
            }
        }
        None => match path.rfind('.') {
            Some(dot) => path[..dot].to_string(),
            None => path.to_string(),
        },
    };
    let mut parts: Vec<&str> = if stripped.is_empty() {
        Vec::new()
    } else {
        stripped.split('/').collect()
    };
    if parts.last() == Some(&"__init__") {
        parts.pop();
    }
    if parts.is_empty() {
        return String::new();
    }
    let mut root = parts.len() - 1;
    while root > 0 && packages.contains(&parts[..root].join("/")) {
        root -= 1;
    }
    parts[root..].join(".")
}

/// Directories holding an `__init__.py` at `commit`.
pub fn _packages(repo: &Path, commit: &str) -> Result<HashSet<String>, GitError> {
    let out = git(repo, &["ls-tree", "-r", "--name-only", commit])?;
    let mut set: HashSet<String> = HashSet::new();
    for line in out.lines() {
        if line.is_empty() || posix_name(line) != "__init__.py" {
            continue;
        }
        set.insert(posix_parent(line));
    }
    Ok(set)
}

/// Old dotted name -> (new dotted name, new path) of every `.py` file `commit` renamed.
pub fn moved_modules(
    repo: &Path,
    commit: &str,
) -> Result<HashMap<String, (String, String)>, GitError> {
    let old_packages = _packages(repo, &format!("{commit}^"))?;
    let new_packages = _packages(repo, commit)?;
    let mut modules: HashMap<String, (String, String)> = HashMap::new();
    for (old_path, new_path) in renamed_paths(repo, commit)? {
        if old_path.ends_with(".py") && new_path.ends_with(".py") {
            let old = _module_name(&old_path, &old_packages);
            let new = _module_name(&new_path, &new_packages);
            if old != new {
                modules.insert(old, (new, new_path));
            }
        }
    }
    Ok(modules)
}

/// Old -> new dotted module names for the `.py` files `commit` renamed.
///
/// A moved package maps once by its prefix; its modules that kept their
/// place under it add no entry.
pub fn module_renames(repo: &Path, commit: &str) -> Result<HashMap<String, String>, GitError> {
    let mut renames: HashMap<String, String> = moved_modules(repo, commit)?
        .into_iter()
        .map(|(old, (new, _))| (old, new))
        .collect();
    let mut olds: Vec<String> = renames.keys().cloned().collect();
    olds.sort_by(|a, b| b.len().cmp(&a.len()));
    for old in olds {
        let Some(current) = renames.get(&old).cloned() else {
            continue;
        };
        let others: HashMap<String, String> = renames
            .iter()
            .filter(|(k, _)| *k != &old)
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        if current_name(&old, &others).as_deref() == Some(current.as_str()) {
            renames.remove(&old);
        }
    }
    Ok(renames)
}

fn skip_ws_comments(chars: &[char], pos: &mut usize) {
    while *pos < chars.len() {
        let c = chars[*pos];
        if c == ' ' || c == '\t' || c == '\r' || c == '\n' {
            *pos += 1;
        } else if c == '#' {
            while *pos < chars.len() && chars[*pos] != '\n' {
                *pos += 1;
            }
        } else {
            break;
        }
    }
}

fn parse_python_string(chars: &[char], pos: &mut usize) -> Option<String> {
    if *pos >= chars.len() {
        return None;
    }
    let quote = chars[*pos];
    if quote != '\'' && quote != '"' {
        return None;
    }
    let triple = *pos + 2 < chars.len() && chars[*pos + 1] == quote && chars[*pos + 2] == quote;
    if triple {
        *pos += 3;
        let mut out = String::new();
        while *pos < chars.len() {
            if chars[*pos] == '\\' && *pos + 1 < chars.len() {
                *pos += 1;
                match chars[*pos] {
                    'n' => out.push('\n'),
                    't' => out.push('\t'),
                    'r' => out.push('\r'),
                    other => out.push(other),
                }
                *pos += 1;
            } else if chars[*pos] == quote
                && *pos + 2 < chars.len()
                && chars[*pos + 1] == quote
                && chars[*pos + 2] == quote
            {
                *pos += 3;
                return Some(out);
            } else {
                out.push(chars[*pos]);
                *pos += 1;
            }
        }
        return None;
    }
    *pos += 1;
    let mut out = String::new();
    while *pos < chars.len() {
        let c = chars[*pos];
        if c == '\\' && *pos + 1 < chars.len() {
            *pos += 1;
            match chars[*pos] {
                'n' => out.push('\n'),
                't' => out.push('\t'),
                'r' => out.push('\r'),
                other => out.push(other),
            }
            *pos += 1;
        } else if c == quote {
            *pos += 1;
            return Some(out);
        } else if c == '\n' {
            return None;
        } else {
            out.push(c);
            *pos += 1;
        }
    }
    None
}

/// Skip one expression, stopping before `,`/`}`/`]`/`)`/`:` at depth zero.
fn skip_value(chars: &[char], pos: &mut usize) {
    let mut round: i64 = 0;
    let mut square: i64 = 0;
    let mut brace: i64 = 0;
    while *pos < chars.len() {
        skip_ws_comments(chars, pos);
        if *pos >= chars.len() {
            break;
        }
        let c = chars[*pos];
        if c == '\'' || c == '"' {
            if parse_python_string(chars, pos).is_none() {
                *pos += 1;
            }
            continue;
        }
        match c {
            '(' => {
                round += 1;
                *pos += 1;
            }
            '[' => {
                square += 1;
                *pos += 1;
            }
            '{' => {
                brace += 1;
                *pos += 1;
            }
            ')' => {
                if round == 0 && square == 0 && brace == 0 {
                    break;
                }
                if round > 0 {
                    round -= 1;
                }
                *pos += 1;
            }
            ']' => {
                if round == 0 && square == 0 && brace == 0 {
                    break;
                }
                if square > 0 {
                    square -= 1;
                }
                *pos += 1;
            }
            '}' => {
                if round == 0 && square == 0 && brace == 0 {
                    break;
                }
                if brace > 0 {
                    brace -= 1;
                }
                *pos += 1;
            }
            ',' | ':' => {
                if round == 0 && square == 0 && brace == 0 {
                    break;
                }
                *pos += 1;
            }
            '#' => {
                while *pos < chars.len() && chars[*pos] != '\n' {
                    *pos += 1;
                }
            }
            _ => {
                *pos += 1;
            }
        }
    }
}

/// Skip to the `:` ending a non-string dict key. `true` when found (pos at `:`).
fn skip_until_colon(chars: &[char], pos: &mut usize) -> bool {
    let mut round: i64 = 0;
    let mut square: i64 = 0;
    let mut brace: i64 = 0;
    while *pos < chars.len() {
        skip_ws_comments(chars, pos);
        if *pos >= chars.len() {
            return false;
        }
        let c = chars[*pos];
        if c == '\'' || c == '"' {
            if parse_python_string(chars, pos).is_none() {
                *pos += 1;
            }
            continue;
        }
        match c {
            '(' => {
                round += 1;
                *pos += 1;
            }
            '[' => {
                square += 1;
                *pos += 1;
            }
            '{' => {
                brace += 1;
                *pos += 1;
            }
            ')' => {
                if round > 0 {
                    round -= 1;
                }
                *pos += 1;
            }
            ']' => {
                if square > 0 {
                    square -= 1;
                }
                *pos += 1;
            }
            '}' => {
                if brace > 0 {
                    brace -= 1;
                    *pos += 1;
                } else {
                    return false;
                }
            }
            ':' => {
                if round == 0 && square == 0 && brace == 0 {
                    return true;
                }
                *pos += 1;
            }
            ',' => {
                if round == 0 && square == 0 && brace == 0 {
                    return false;
                }
                *pos += 1;
            }
            '#' => {
                while *pos < chars.len() && chars[*pos] != '\n' {
                    *pos += 1;
                }
            }
            _ => {
                *pos += 1;
            }
        }
    }
    false
}

fn parse_dict_body(chars: &[char], pos: &mut usize, prefix: &str, out: &mut HashSet<String>) {
    // Caller guarantees chars[*pos] == '{'.
    *pos += 1;
    loop {
        skip_ws_comments(chars, pos);
        if *pos >= chars.len() {
            break;
        }
        if chars[*pos] == '}' {
            *pos += 1;
            break;
        }
        if chars[*pos] == ',' {
            *pos += 1;
            continue;
        }
        if chars[*pos] == '*' {
            skip_value(chars, pos);
            continue;
        }
        let save = *pos;
        if let Some(key) = parse_python_string(chars, pos) {
            skip_ws_comments(chars, pos);
            if *pos < chars.len() && chars[*pos] == ':' {
                *pos += 1;
                skip_ws_comments(chars, pos);
                out.insert(format!("{prefix}{key}"));
                if *pos < chars.len() && chars[*pos] == '{' {
                    let child = format!("{prefix}{key}.");
                    parse_dict_body(chars, pos, &child, out);
                } else {
                    skip_value(chars, pos);
                }
                continue;
            }
            *pos = save;
            skip_value(chars, pos);
            if *pos < chars.len() && chars[*pos] == ':' {
                *pos += 1;
                skip_value(chars, pos);
            }
        } else if skip_until_colon(chars, pos) {
            *pos += 1;
            skip_value(chars, pos);
        } else {
            skip_value(chars, pos);
        }
    }
}

fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn parse_default_config_keys(text: &str) -> HashSet<String> {
    let text = text.strip_prefix('\u{FEFF}').unwrap_or(text);
    let chars: Vec<char> = text.chars().collect();
    let mut out: HashSet<String> = HashSet::new();
    let needle: Vec<char> = "DEFAULT_CONFIG".chars().collect();
    let mut from = 0usize;
    while from + needle.len() <= chars.len() {
        let Some(rel) = chars[from..]
            .windows(needle.len())
            .position(|w| w == needle.as_slice())
        else {
            break;
        };
        let at = from + rel;
        let before_ok = at == 0 || !is_ident_char(chars[at - 1]);
        let after = at + needle.len();
        let after_ok = after >= chars.len() || !is_ident_char(chars[after]);
        from = after;
        if !(before_ok && after_ok) {
            continue;
        }
        let mut pos = after;
        skip_ws_comments(&chars, &mut pos);
        if pos < chars.len() && chars[pos] == ':' {
            // Annotated assignment (`DEFAULT_CONFIG: dict = {...}`): skip to `=`.
            pos += 1;
            skip_ws_comments(&chars, &mut pos);
            // Skip annotation expression until `=`.
            let mut round: i64 = 0;
            let mut square: i64 = 0;
            while pos < chars.len() {
                let c = chars[pos];
                if c == '(' {
                    round += 1;
                    pos += 1;
                } else if c == '[' {
                    square += 1;
                    pos += 1;
                } else if c == ')' && round > 0 {
                    round -= 1;
                    pos += 1;
                } else if c == ']' && square > 0 {
                    square -= 1;
                    pos += 1;
                } else if c == '=' && round == 0 && square == 0 {
                    break;
                } else if c == '\'' || c == '"' {
                    if parse_python_string(&chars, &mut pos).is_none() {
                        pos += 1;
                    }
                } else {
                    pos += 1;
                }
            }
        }
        if pos >= chars.len() || chars[pos] != '=' {
            continue;
        }
        // Reject `==`.
        if pos + 1 < chars.len() && chars[pos + 1] == '=' {
            continue;
        }
        pos += 1;
        skip_ws_comments(&chars, &mut pos);
        if pos < chars.len() && chars[pos] == '{' {
            parse_dict_body(&chars, &mut pos, "", &mut out);
        }
        from = pos;
    }
    out
}

/// Every dotted key path of `DEFAULT_CONFIG` (`agent`, `agent.max_turns`, ...).
pub fn config_keys(root: &Path) -> Result<HashSet<String>, GitError> {
    let listing = git(root, &["ls-files", "*hermes_cli/config_defaults.py"])?;
    let mut out: HashSet<String> = HashSet::new();
    for rel in listing.split_whitespace() {
        let path = root.join(rel);
        let body = std::fs::read_to_string(&path).map_err(|e| GitError::Io(e.to_string()))?;
        out.extend(parse_default_config_keys(&body));
    }
    Ok(out)
}
