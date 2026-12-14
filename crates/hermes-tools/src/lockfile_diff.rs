//! Semantic diff of JS lockfiles for PR comments.
//!
//! PARITY: `scripts/ci/lockfile_diff.py` @ `a6d60ed` (whole module) plus the
//! `section` / `section_keys` reader it imports from `scripts/ci/pnpm_lock.py`
//! @ `a6d60ed` (pnpm writes its own fixed shape; no YAML parser is used).
//!
//! Text diffs on lockfiles are unreadable (reordered entries, hash churn),
//! so both sides reduce to `{package: version}` and set-diff the dicts.
//! pnpm (`pnpm-lock.yaml`, lockfileVersion 9.0) has no install paths, so
//! besides `{package: versions}` rows the report lists a project's direct
//! dependency (`semver *(web)*`) or a package's dependency
//! (`semver *(via node-gyp@10.3.1)*`) that moved, appeared, or went between
//! versions locked on both sides, plus one `project <path>` row per
//! workspace project that appears or disappears.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::process::Command;

use once_cell::sync::Lazy;
use regex::Regex;

/// Direct-dependency fields read per pnpm importer.
pub const DEP_FIELDS: [&str; 3] = ["dependencies", "devDependencies", "optionalDependencies"];

/// Snapshot edge fields read per pnpm snapshot.
const SNAPSHOT_FIELDS: [&str; 2] = ["dependencies", "optionalDependencies"];

static ENTRY_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r#"^('(?:[^']|'')*'|"(?:[^"\\]|\\.)*"|[^'"\s].*?):(?: (.*))?$"#)
        .expect("entry regex")
});
static TOP_LEVEL_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r#"^(?:\w.*?|'(?:[^']|'')*'|"(?:[^"\\]|\\.)*"):(?: .*)?$"#)
        .expect("top-level regex")
});

/// Typed failure for unreadable locks, unsupported formats, and git errors.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum LockfileError {
    /// A `pnpm-lock.yaml` line, document, or reference this reader rejects.
    #[error("{0}")]
    Parse(String),
    /// A `package-lock.json` that is not valid JSON or not an object map.
    #[error("invalid package-lock.json: {0}")]
    Json(String),
    /// A git probe (`ls-tree`) that failed.
    #[error("git failed: {0}")]
    Git(String),
}

impl From<serde_json::Error> for LockfileError {
    fn from(e: serde_json::Error) -> Self {
        LockfileError::Json(e.to_string())
    }
}

/// Set-diff of two `{path: version}` maps.
///
/// `added` / `removed` hold `[(path, version)]`; `updated` holds
/// `[(path, base_version, head_version)]`. Each vec is sorted by path.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LockDiff {
    pub added: Vec<(String, String)>,
    pub removed: Vec<(String, String)>,
    pub updated: Vec<(String, String, String)>,
}

impl LockDiff {
    /// Total rows across all three kinds.
    pub fn row_count(&self) -> usize {
        self.added.len() + self.removed.len() + self.updated.len()
    }

    /// True when no version changed.
    pub fn is_empty(&self) -> bool {
        self.row_count() == 0
    }
}

/// A pnpm section node: block maps, `- item` lists, or raw strings.
#[derive(Debug, Clone, PartialEq, Eq)]
enum PnpmValue {
    Map(BTreeMap<String, PnpmValue>),
    List(Vec<String>),
    Str(String),
}

impl PnpmValue {
    fn is_empty_map(&self) -> bool {
        matches!(self, PnpmValue::Map(m) if m.is_empty())
    }
}

fn get_mut<'a>(root: &'a mut PnpmValue, path: &[String]) -> &'a mut PnpmValue {
    let mut cur = root;
    for key in path {
        cur = match cur {
            PnpmValue::Map(m) => m
                .get_mut(key)
                .unwrap_or_else(|| panic!("pnpm path missing: {key}")),
            _ => panic!("pnpm path through non-map"),
        };
    }
    cur
}

/// Unquote a pnpm key: single quotes (`''` escape), JSON double quotes, else raw.
fn unquote(key: &str) -> Result<String, LockfileError> {
    if key.len() >= 2 && key.starts_with('\'') && key.ends_with('\'') {
        Ok(key[1..key.len() - 1].replace("''", "'"))
    } else if key.len() >= 2 && key.starts_with('"') && key.ends_with('"') {
        serde_json::from_str::<String>(key)
            .map_err(|e| LockfileError::Parse(format!("pnpm-lock.yaml: bad quoted key {key}: {e}")))
    } else {
        Ok(key.to_string())
    }
}

/// Lines of the lock's single YAML document, after checking `lockfileVersion`.
fn document_lines(text: &str) -> Result<Vec<String>, LockfileError> {
    let mut chunks: Vec<Vec<String>> = vec![Vec::new()];
    for raw in text.split('\n') {
        let line = raw.strip_suffix('\r').unwrap_or(raw);
        if line == "---" {
            chunks.push(Vec::new());
        } else {
            chunks.last_mut().expect("chunk").push(line.to_string());
        }
    }
    let docs: Vec<Vec<String>> = chunks
        .into_iter()
        .filter(|c| c.iter().any(|l| !l.trim().is_empty()))
        .collect();
    if docs.len() != 1 {
        return Err(LockfileError::Parse(format!(
            "pnpm-lock.yaml: expected one YAML document, found {}",
            docs.len()
        )));
    }
    let lines = &docs[0];
    let version = lines
        .iter()
        .find(|l| l.starts_with("lockfileVersion:"));
    if version.map(|s| s.as_str()) != Some("lockfileVersion: '9.0'") {
        return Err(LockfileError::Parse(format!(
            "pnpm-lock.yaml: unsupported {}",
            version
                .map(|s| s.as_str())
                .unwrap_or("lockfileVersion <missing>")
        )));
    }
    Ok(lines.clone())
}

/// Raw body lines of top-level section `name` (empty when absent).
fn section_lines(text: &str, name: &str) -> Result<Vec<String>, LockfileError> {
    let lines = document_lines(text)?;
    let header = format!("{name}:");
    let start = match lines.iter().position(|l| *l == header) {
        Some(i) => i,
        None => return Ok(Vec::new()),
    };
    let mut body: Vec<String> = Vec::new();
    for line in lines.iter().skip(start + 1) {
        if !body.is_empty() && body.last().map(|s| s.starts_with("  ? ")).unwrap_or(false) && line.starts_with("  : ") {
            let prev = body.pop().expect("prev");
            let key = prev[4..].to_string();
            let value = line[4..].to_string();
            if value == "{}" {
                body.push(format!("  {key}: {{}}"));
            } else {
                body.push(format!("  {key}:"));
                body.push(format!("    {value}"));
            }
        } else if line.starts_with(' ') || line.trim().is_empty() {
            body.push(line.clone());
        } else if TOP_LEVEL_RE.is_match(line) {
            break;
        } else {
            return Err(LockfileError::Parse(format!(
                "pnpm-lock.yaml: unreadable {name} line: {line}"
            )));
        }
    }
    Ok(body)
}

/// Parse a top-level map (`importers`, `packages`, `snapshots`) into nested values.
fn section(text: &str, name: &str) -> Result<BTreeMap<String, PnpmValue>, LockfileError> {
    let mut root = PnpmValue::Map(BTreeMap::new());
    // (indent of lines this frame holds, path from root to this map/list)
    let mut stack: Vec<(usize, Vec<String>)> = vec![(2, Vec::new())];
    for line in section_lines(text, name)? {
        if line.trim().is_empty() {
            continue;
        }
        let indent = line.bytes().take_while(|b| *b == b' ').count();
        while stack.len() > 1 && indent < stack.last().expect("frame").0 {
            stack.pop();
        }
        let (level, path) = stack.last().expect("frame").clone();
        if indent != level {
            return Err(LockfileError::Parse(format!(
                "pnpm-lock.yaml: unreadable {name} line: {line}"
            )));
        }
        let body = &line[indent..];
        if let Some(item) = body.strip_prefix("- ") {
            let node_is_list = matches!(get_mut(&mut root, &path), PnpmValue::List(_));
            let node_is_empty_map = get_mut(&mut root, &path).is_empty_map();
            if !node_is_list {
                if node_is_empty_map && !path.is_empty() {
                    let parent_len = path.len() - 1;
                    let key = path[path.len() - 1].clone();
                    let parent_path = path[..parent_len].to_vec();
                    let parent = get_mut(&mut root, &parent_path);
                    if let PnpmValue::Map(m) = parent {
                        m.insert(key, PnpmValue::List(Vec::new()));
                    }
                } else {
                    return Err(LockfileError::Parse(format!(
                        "pnpm-lock.yaml: unreadable {name} line: {line}"
                    )));
                }
            }
            match get_mut(&mut root, &path) {
                PnpmValue::List(items) => items.push(unquote(item)?),
                _ => {
                    return Err(LockfileError::Parse(format!(
                        "pnpm-lock.yaml: unreadable {name} line: {line}"
                    )))
                }
            }
            continue;
        }
        let caps = ENTRY_RE.captures(body).ok_or_else(|| {
            LockfileError::Parse(format!("pnpm-lock.yaml: unreadable {name} line: {line}"))
        })?;
        let raw_key = caps.get(1).expect("key").as_str();
        let inline = caps.get(2).map(|m| m.as_str());
        let entry = unquote(raw_key)?;
        let is_map = matches!(get_mut(&mut root, &path), PnpmValue::Map(_));
        if !is_map {
            return Err(LockfileError::Parse(format!(
                "pnpm-lock.yaml: unreadable {name} line: {line}"
            )));
        }
        match inline {
            None => {
                if let PnpmValue::Map(m) = get_mut(&mut root, &path) {
                    m.insert(entry.clone(), PnpmValue::Map(BTreeMap::new()));
                }
                let mut child = path.clone();
                child.push(entry);
                stack.push((indent + 2, child));
            }
            Some(v) => {
                let value = if v == "{}" {
                    PnpmValue::Map(BTreeMap::new())
                } else {
                    PnpmValue::Str(unquote(v)?)
                };
                if let PnpmValue::Map(m) = get_mut(&mut root, &path) {
                    m.insert(entry, value);
                }
            }
        }
    }
    match root {
        PnpmValue::Map(m) => Ok(m),
        _ => Ok(BTreeMap::new()),
    }
}

/// Keys of a top-level map, without depending on each entry's field shape.
pub fn section_keys(text: &str, name: &str) -> Result<Vec<String>, LockfileError> {
    let mut keys = Vec::new();
    for line in section_lines(text, name)? {
        if line.trim().is_empty() || line.starts_with("   ") {
            continue;
        }
        let body = if let Some(rest) = line.strip_prefix("  ") {
            rest
        } else {
            return Err(LockfileError::Parse(format!(
                "pnpm-lock.yaml: unreadable {name} line: {line}"
            )));
        };
        let caps = ENTRY_RE.captures(body).ok_or_else(|| {
            LockfileError::Parse(format!("pnpm-lock.yaml: unreadable {name} line: {line}"))
        })?;
        keys.push(unquote(caps.get(1).expect("key").as_str())?);
    }
    Ok(keys)
}

fn as_map<'a>(value: &'a PnpmValue, location: &str) -> Result<&'a BTreeMap<String, PnpmValue>, LockfileError> {
    match value {
        PnpmValue::Map(m) => Ok(m),
        _ => Err(LockfileError::Parse(format!(
            "pnpm-lock.yaml: {location} is not a block map: {value:?}"
        ))),
    }
}

/// Reduce `package-lock.json` to `{install path: version}`.
///
/// The root entry (`""`) is skipped, as are versionless link entries.
pub fn parse_lockfile(text: &str) -> Result<BTreeMap<String, String>, LockfileError> {
    let data: serde_json::Value = serde_json::from_str(text)?;
    let mut out = BTreeMap::new();
    if let Some(packages_val) = data.get("packages") {
        let packages = packages_val.as_object().ok_or_else(|| {
            LockfileError::Json("packages is not an object".to_string())
        })?;
        for (path, meta) in packages {
            if path.is_empty() {
                continue;
            }
            if let Some(version) = meta.get("version").and_then(|v| v.as_str()) {
                if !version.is_empty() {
                    out.insert(path.clone(), version.to_string());
                }
            }
        }
    }
    Ok(out)
}

/// Split `name@version`, past a scope's leading `@`.
pub fn split_key(key: &str) -> Result<(String, String), LockfileError> {
    let pos = key
        .char_indices()
        .skip(1)
        .find(|(_, c)| *c == '@')
        .map(|(i, _)| i)
        .ok_or_else(|| LockfileError::Parse(format!("invalid pnpm package key: {key:?}")))?;
    Ok((key[..pos].to_string(), key[pos + 1..].to_string()))
}

/// Drop pnpm's peer suffix: `0.33.0(react@19.3.0)` becomes `0.33.0`.
pub fn bare(version: &str) -> &str {
    version.split('(').next().unwrap_or(version)
}

fn joined(found: BTreeMap<String, BTreeSet<String>>) -> BTreeMap<String, String> {
    found
        .into_iter()
        .map(|(k, vs)| (k, vs.into_iter().collect::<Vec<_>>().join(", ")))
        .collect()
}

/// Reduce `pnpm-lock.yaml` to `{package name: versions}`.
///
/// A package locked at several versions maps to all of them
/// (`"17.0.2, 18.0.0"`), so moving any one updates that package.
pub fn parse_pnpm_lockfile(text: &str) -> Result<BTreeMap<String, String>, LockfileError> {
    pnpm_package_versions(text)
}

fn pnpm_package_versions(text: &str) -> Result<BTreeMap<String, String>, LockfileError> {
    let mut versions: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for key in section_keys(text, "packages")? {
        let (name, version) = split_key(&key)?;
        versions.entry(name).or_default().insert(version);
    }
    Ok(joined(versions))
}

/// A locked dependency reference without its peer suffix.
fn reference(name: &str, value: Option<&PnpmValue>, location: &str) -> Result<String, LockfileError> {
    match value {
        Some(PnpmValue::Str(s)) => Ok(bare(s).to_string()),
        Some(other) => Err(LockfileError::Parse(format!(
            "pnpm-lock.yaml: {location} {name} has no version: {other:?}"
        ))),
        None => Err(LockfileError::Parse(format!(
            "pnpm-lock.yaml: {location} {name} has no version: None"
        ))),
    }
}

/// The `packages` entry a reference points to: `(real name, version)`.
///
/// An `npm:` alias keeps the real package in front (`string-width@4.2.3`):
/// pnpm writes a reference as an alias when an `@` comes before any `(` or `:`.
fn target(name: &str, reference: &str) -> (String, String) {
    let head = reference.split(':').next().unwrap_or(reference);
    if head.contains('@') {
        match split_key(reference) {
            Ok((real, version)) => (real, version),
            Err(_) => (name.to_string(), reference.to_string()),
        }
    } else {
        (name.to_string(), reference.to_string())
    }
}

/// `{project: {dependency name: reference}}` for each workspace project.
fn pnpm_projects(text: &str) -> Result<BTreeMap<String, BTreeMap<String, String>>, LockfileError> {
    let importers = section(text, "importers")?;
    let mut projects = BTreeMap::new();
    for (project, fields_val) in &importers {
        let fields = as_map(fields_val, &format!("importer {project}"))?;
        let mut found = BTreeMap::new();
        for field in DEP_FIELDS {
            let deps = match fields.get(field) {
                None => continue,
                Some(v) => as_map(v, &format!("{project} {field}"))?,
            };
            for (dep_name, entry_val) in deps {
                let entry = as_map(entry_val, &format!("{project} {field} {dep_name}"))?;
                let reference = reference(
                    dep_name,
                    entry.get("version"),
                    project,
                )?;
                if !reference.starts_with("link:") {
                    found.insert(dep_name.clone(), reference);
                }
            }
        }
        projects.insert(project.clone(), found);
    }
    Ok(projects)
}

/// `{"consumer@version": {dependency name: references}}` from `snapshots`.
///
/// Peer variants of one consumer collapse into one entry.
fn pnpm_snapshot_edges(
    text: &str,
) -> Result<BTreeMap<String, BTreeMap<String, String>>, LockfileError> {
    let snapshots = section(text, "snapshots")?;
    let mut found: BTreeMap<String, BTreeMap<String, BTreeSet<String>>> = BTreeMap::new();
    for (key, entry_val) in &snapshots {
        let (name, version) = split_key(key)?;
        let entry = as_map(entry_val, &format!("snapshot {key}"))?;
        let consumer = format!("{}@{}", name, bare(&version));
        let edges = found.entry(consumer).or_default();
        for field in SNAPSHOT_FIELDS {
            let deps = match entry.get(field) {
                None => continue,
                Some(v) => as_map(v, &format!("{key} {field}"))?,
            };
            for (dep, target_val) in deps {
                let reference = match target_val {
                    PnpmValue::Str(s) => bare(s).to_string(),
                    other => {
                        return Err(LockfileError::Parse(format!(
                            "pnpm-lock.yaml: {key} {dep} has no version: {other:?}"
                        )))
                    }
                };
                edges.entry(dep.clone()).or_default().insert(reference);
            }
        }
    }
    Ok(found
        .into_iter()
        .map(|(consumer, edges)| (consumer, joined(edges)))
        .collect())
}

/// Set-diff two `{path: version}` maps, each vec sorted by path.
pub fn diff_locks(base: &BTreeMap<String, String>, head: &BTreeMap<String, String>) -> LockDiff {
    let mut added: Vec<(String, String)> = head
        .iter()
        .filter(|(p, _)| !base.contains_key(*p))
        .map(|(p, v)| (p.clone(), v.clone()))
        .collect();
    let mut removed: Vec<(String, String)> = base
        .iter()
        .filter(|(p, _)| !head.contains_key(*p))
        .map(|(p, v)| (p.clone(), v.clone()))
        .collect();
    let mut updated: Vec<(String, String, String)> = base
        .iter()
        .filter_map(|(p, b)| {
            head.get(p).and_then(|h| {
                if b != h {
                    Some((p.clone(), b.clone(), h.clone()))
                } else {
                    None
                }
            })
        })
        .collect();
    added.sort();
    removed.sort();
    updated.sort();
    LockDiff {
        added,
        removed,
        updated,
    }
}

/// Diff two pnpm locks, plus the dependency moves the package rows hide.
pub fn diff_pnpm_locks(base_text: &str, head_text: &str) -> Result<LockDiff, LockfileError> {
    let base = if base_text.is_empty() {
        BTreeMap::new()
    } else {
        parse_pnpm_lockfile(base_text)?
    };
    let head = if head_text.is_empty() {
        BTreeMap::new()
    } else {
        parse_pnpm_lockfile(head_text)?
    };
    let mut diff = diff_locks(&base, &head);

    let hidden = |name: &str, references: &[&str]| -> bool {
        for reference in references {
            for one in reference.split(", ") {
                let (real, version) = target(name, one);
                let base_set: BTreeSet<&str> = base
                    .get(&real)
                    .map(|s| s.as_str())
                    .unwrap_or("")
                    .split(", ")
                    .collect();
                let head_set: BTreeSet<&str> = head
                    .get(&real)
                    .map(|s| s.as_str())
                    .unwrap_or("")
                    .split(", ")
                    .collect();
                if !base_set.intersection(&head_set).any(|v| *v == version) {
                    return false;
                }
            }
        }
        true
    };

    let mut extra_added: Vec<(String, String)> = Vec::new();
    let mut extra_removed: Vec<(String, String)> = Vec::new();
    let mut extra_updated: Vec<(String, String, String)> = Vec::new();
    let mut moves = |old: &BTreeMap<String, String>, new: &BTreeMap<String, String>, location: &str| {
        let sub = diff_locks(old, new);
        for (path, version) in sub.added {
            if hidden(path.as_str(), &[version.as_str()]) {
                extra_added.push((format!("{path} *({location})*"), version));
            }
        }
        for (path, version) in sub.removed {
            if hidden(path.as_str(), &[version.as_str()]) {
                extra_removed.push((format!("{path} *({location})*"), version));
            }
        }
        for (path, old_v, new_v) in sub.updated {
            if hidden(path.as_str(), &[old_v.as_str(), new_v.as_str()]) {
                extra_updated.push((format!("{path} *({location})*"), old_v, new_v));
            }
        }
    };

    let base_projects = if base_text.is_empty() {
        BTreeMap::new()
    } else {
        pnpm_projects(base_text)?
    };
    let head_projects = if head_text.is_empty() {
        BTreeMap::new()
    } else {
        pnpm_projects(head_text)?
    };
    let mut common_projects: Vec<&String> = base_projects
        .keys()
        .filter(|p| head_projects.contains_key(*p))
        .collect();
    common_projects.sort();
    for project in common_projects {
        let location = if project.as_str() == "." {
            "root".to_string()
        } else {
            project.to_string()
        };
        moves(
            &base_projects[project],
            &head_projects[project],
            &location,
        );
    }
    let mut added_projects: Vec<&String> = head_projects
        .keys()
        .filter(|p| !base_projects.contains_key(*p))
        .collect();
    added_projects.sort();
    for project in added_projects {
        let count = head_projects[project].len();
        diff.added.push((
            format!("project {project}"),
            format!(
                "{count} locked dependenc{}",
                if count == 1 { "y" } else { "ies" }
            ),
        ));
    }
    let mut removed_projects: Vec<&String> = base_projects
        .keys()
        .filter(|p| !head_projects.contains_key(*p))
        .collect();
    removed_projects.sort();
    for project in removed_projects {
        let count = base_projects[project].len();
        diff.removed.push((
            format!("project {project}"),
            format!(
                "{count} locked dependenc{}",
                if count == 1 { "y" } else { "ies" }
            ),
        ));
    }

    let base_edges = if base_text.is_empty() {
        BTreeMap::new()
    } else {
        pnpm_snapshot_edges(base_text)?
    };
    let head_edges = if head_text.is_empty() {
        BTreeMap::new()
    } else {
        pnpm_snapshot_edges(head_text)?
    };
    let mut common_consumers: Vec<&String> = base_edges
        .keys()
        .filter(|c| head_edges.contains_key(*c))
        .collect();
    common_consumers.sort();
    for consumer in common_consumers {
        moves(
            &base_edges[consumer],
            &head_edges[consumer],
            &format!("via {consumer}"),
        );
    }

    diff.added.extend(extra_added);
    diff.removed.extend(extra_removed);
    diff.updated.extend(extra_updated);
    diff.added.sort();
    diff.removed.sort();
    diff.updated.sort();
    Ok(diff)
}

/// Diff two `package-lock.json` texts.
pub fn diff_npm_locks(base_text: &str, head_text: &str) -> Result<LockDiff, LockfileError> {
    let base = if base_text.is_empty() {
        BTreeMap::new()
    } else {
        parse_lockfile(base_text)?
    };
    let head = if head_text.is_empty() {
        BTreeMap::new()
    } else {
        parse_lockfile(head_text)?
    };
    Ok(diff_locks(&base, &head))
}

/// True when `path`'s basename is a lockfile this module diffs.
pub fn is_supported_lockfile(path: &str) -> bool {
    let base = path.rsplit('/').next().unwrap_or(path);
    base == "package-lock.json" || base == "pnpm-lock.yaml"
}

fn differ_for(path: &str) -> fn(&str, &str) -> Result<LockDiff, LockfileError> {
    if path.rsplit('/').next().unwrap_or(path) == "package-lock.json" {
        diff_npm_locks
    } else {
        diff_pnpm_locks
    }
}

/// `node_modules/foo/node_modules/@scope/bar` becomes
/// `@scope/bar (nested under foo)`.
pub fn display_name(path: &str) -> String {
    let parts: Vec<&str> = path.split("node_modules/").collect();
    let name = parts.last().unwrap_or(&"").trim_end_matches('/');
    if parts.len() > 2 {
        let parents: Vec<String> = parts[1..parts.len() - 1]
            .iter()
            .map(|p| p.trim_end_matches('/').to_string())
            .collect();
        format!("{name} *(nested under {})*", parents.join(" → "))
    } else {
        name.to_string()
    }
}

/// Render per-lockfile diffs as a Markdown fragment.
///
/// Lockfiles with no version changes are omitted; `""` means nothing
/// changed anywhere (the caller skips the section entirely).
pub fn render_markdown(diffs: &BTreeMap<String, LockDiff>) -> String {
    let mut sections: Vec<String> = Vec::new();
    for (lockfile, d) in diffs {
        if d.is_empty() {
            continue;
        }
        let mut lines = vec![
            format!("#### `{lockfile}`"),
            String::new(),
            "| Package | Before | After |".to_string(),
            "| --- | --- | --- |".to_string(),
        ];
        for (path, old, new) in &d.updated {
            lines.push(format!("| {} | `{old}` | `{new}` |", display_name(path)));
        }
        for (path, version) in &d.added {
            lines.push(format!("| ➕ {} | — | `{version}` |", display_name(path)));
        }
        for (path, version) in &d.removed {
            lines.push(format!("| ➖ {} | `{version}` | — |", display_name(path)));
        }
        sections.push(lines.join("\n"));
    }
    if sections.is_empty() {
        return String::new();
    }
    sections.join("\n\n") + "\n"
}

/// Contents of `path` at `git_ref`, or `None` when absent there.
pub fn git_show(git_ref: &str, path: &str, repo_root: &Path) -> Option<String> {
    let out = Command::new("git")
        .arg("show")
        .arg(format!("{git_ref}:{path}"))
        .current_dir(repo_root)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Every JS lockfile tracked at `git_ref`.
pub fn tracked_lockfiles(
    git_ref: &str,
    repo_root: &Path,
) -> Result<BTreeSet<String>, LockfileError> {
    let out = Command::new("git")
        .arg("ls-tree")
        .arg("-r")
        .arg("--name-only")
        .arg(git_ref)
        .current_dir(repo_root)
        .output()
        .map_err(|e| LockfileError::Git(e.to_string()))?;
    if !out.status.success() {
        return Err(LockfileError::Git(format!(
            "ls-tree {git_ref} failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        )));
    }
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    Ok(text
        .lines()
        .filter(|line| is_supported_lockfile(line))
        .map(|s| s.to_string())
        .collect())
}

/// Diff every JS lockfile tracked at either ref.
pub fn diff_refs(
    base: &str,
    head: &str,
    repo_root: &Path,
) -> Result<BTreeMap<String, LockDiff>, LockfileError> {
    let mut lockfiles = tracked_lockfiles(base, repo_root)?;
    lockfiles.extend(tracked_lockfiles(head, repo_root)?);
    let mut paths: Vec<String> = lockfiles.into_iter().collect();
    paths.sort();
    let mut diffs = BTreeMap::new();
    for path in paths {
        let differ = differ_for(&path);
        let base_text = git_show(base, &path, repo_root).unwrap_or_default();
        let head_text = git_show(head, &path, repo_root).unwrap_or_default();
        diffs.insert(path.clone(), differ(&base_text, &head_text)?);
    }
    Ok(diffs)
}
