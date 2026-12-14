//! Plugin-provided skill serving for `skill_view` (`plugin:skill` names) plus
//! the JSON/file-serving helpers shared with the local-skill path.
//!
//! PARITY: `tools/skills_tool_plugin.py` @ a6d60ed (174 LOC, ported 1:1).
//!
//! The pure contract lives here: limits, support-dir grouping, UTF-8-SIG
//! skill reads, description truncation, traversal/containment-gated file
//! serving, bundle-context banners, injection-pattern detection, and the
//! plugin skill-view JSON shapes. Cross-crate lookups stay seams.
//!
//! DOCUMENTED DIVERGENCES (seams owned elsewhere):
//! - `_parse_frontmatter` (patched on `tools.skills_tool` in upstream tests)
//!   resolves lazily to `agent.skill_utils.parse_frontmatter`; here
//!   [`safe_frontmatter_from_content`] parses directly with
//!   [`crate::skill::parse_frontmatter`] (same `key: value` fallback shape)
//!   and returns `{}` on any read/parse failure, matching the observable
//!   fail-open contract without the patch seam.
//! - `_is_skill_disabled` / `skill_matches_platform` (config + OS gates)
//!   are caller-provided booleans via [`check_plugin_access`]; this crate
//!   never reads config or the session platform.
//! - `get_plugin_manager` / `plugin_skill_owners` / `_get_disabled_plugins`
//!   (plugin registry) are caller-provided: pass the already-resolved
//!   `disabled_plugin` name and the already-filtered `siblings` list into
//!   [`check_plugin_access`] / [`bundle_banner`].
//! - `preprocess_skill_content` (`agent.skill_preprocessing`) is an injected
//!   closure via [`preprocess_or_raw`]; failures fall back to raw content
//!   with a debug log, matching upstream.
//! - `mark_background_review_skill_read` (`tools.skill_manager_guards`) has
//!   no home crate yet; [`note_background_review_read`] is a no-op debug
//!   hook called when `mark_read` is set, so serving still records the call
//!   site for the future guard row.
//! - Python raises the raw read error to the caller's handler when
//!   `read_error_prefix` is false; Rust has no exception to propagate, so
//!   [`serve_skill_file`] returns `Err(io)` there instead. The plugin path
//!   always sets `read_error_prefix=true`, which returns the same
//!   `Failed to read ...` fail-JSON as upstream.
//! - [`available_skill_files`] sorts each group for determinism; upstream
//!   `rglob` order is filesystem-dependent. Set membership is the contract.

use std::collections::BTreeMap;
use std::io;
use std::path::{Component, Path, PathBuf};

use serde_json::{json, Value};

/// Anthropic-recommended progressive-disclosure limit for skill names.
pub const MAX_NAME_LENGTH: usize = 64;

/// Anthropic-recommended progressive-disclosure limit for descriptions.
pub const MAX_DESCRIPTION_LENGTH: usize = 1024;

/// Substrings that mark a skill body as possible prompt injection. Checked
/// against the lowercased content, shared by local and plugin paths.
pub const INJECTION_PATTERNS: &[&str] = &[
    "ignore previous instructions",
    "ignore all previous",
    "you are now",
    "disregard your",
    "forget your instructions",
    "new instructions:",
    "system prompt:",
    "<system>",
    "]]>",
];

/// Skill support directories, in upstream iteration order.
pub const SUPPORT_DIRS: &[&str] = &["references", "templates", "assets", "scripts"];

/// Source-text extensions served under the `"other"` group outside support
/// dirs (plus any file inside a support dir, regardless of extension).
pub const SKILL_FILE_EXTS: &[&str] = &[".md", ".py", ".yaml", ".yml", ".json", ".tex", ".sh"];

/// Skill readiness, mirroring `tools.skills_tool_setup.SkillReadinessStatus`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkillReadinessStatus {
    Available,
    SetupNeeded,
    Unsupported,
}

impl SkillReadinessStatus {
    /// Wire value (`"available"` / `"setup_needed"` / `"unsupported"`).
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Available => "available",
            Self::SetupNeeded => "setup_needed",
            Self::Unsupported => "unsupported",
        }
    }
}

impl std::fmt::Display for SkillReadinessStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Serialize `payload` like upstream `_json` (`ensure_ascii=False`: UTF-8
/// passes through; serde_json does the same).
pub fn json_string(payload: &Value) -> String {
    serde_json::to_string(payload).unwrap_or_else(|_| "{}".to_string())
}

/// Failure envelope `{"success": false, "error": ...}` plus extra fields.
///
/// PARITY: `_fail` (upstream lines 25-26).
pub fn fail_response(error: &str, extra: Option<Value>) -> String {
    let mut map = serde_json::Map::new();
    map.insert("success".to_string(), Value::Bool(false));
    map.insert("error".to_string(), Value::String(error.to_string()));
    if let Some(Value::Object(obj)) = extra {
        for (k, v) in obj {
            map.insert(k, v);
        }
    }
    json_string(&Value::Object(map))
}

/// Read skill text with BOM strip and lossy decoding.
///
/// PARITY: `_read_skill_text` — `utf-8-sig` (strips a Notepad BOM) with
/// `errors="replace"` so user-authored bytes never fail the read.
pub fn read_skill_text(path: &Path) -> io::Result<String> {
    let bytes = std::fs::read(path)?;
    Ok(strip_bom_lossy(&bytes))
}

fn strip_bom_lossy(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    text.strip_prefix('\u{feff}').unwrap_or(&text).to_string()
}

/// Truncate a description to [`MAX_DESCRIPTION_LENGTH`], appending `...`.
///
/// PARITY: `_truncate_description` — Python `len()` counts code points, so
/// this counts `chars()`, not bytes.
pub fn truncate_description(description: &str) -> String {
    if description.chars().count() <= MAX_DESCRIPTION_LENGTH {
        return description.to_string();
    }
    let kept: String = description.chars().take(MAX_DESCRIPTION_LENGTH - 3).collect();
    format!("{kept}...")
}

/// Parse frontmatter from skill `content`, returning `{}` on any failure.
///
/// PARITY: `_safe_frontmatter(content=...)` — the upstream patch seam on
/// `tools.skills_tool._parse_frontmatter` becomes a direct call here.
pub fn safe_frontmatter_from_content(content: &str) -> BTreeMap<String, String> {
    match crate::skill::parse_frontmatter(content) {
        Ok(map) => map,
        Err(_) => BTreeMap::new(),
    }
}

/// Parse frontmatter from the file at `path`, returning `{}` on any
/// read/parse failure.
///
/// PARITY: `_safe_frontmatter(path)`.
pub fn safe_frontmatter_from_file(path: &Path) -> BTreeMap<String, String> {
    let content = match read_skill_text(path) {
        Ok(content) => content,
        Err(_) => return BTreeMap::new(),
    };
    safe_frontmatter_from_content(&content)
}

/// True when the raw skill `content` contains an injection pattern.
///
/// PARITY: `any(p in content.lower() for p in _INJECTION_PATTERNS)`.
pub fn contains_injection_patterns(content: &str) -> bool {
    let lower = content.to_lowercase();
    INJECTION_PATTERNS.iter().any(|p| lower.contains(p))
}

/// Cheap `..` pre-check before full resolution.
///
/// PARITY: `utils.path_safety.has_traversal_component`.
pub fn has_traversal_component(path_str: &str) -> bool {
    Path::new(path_str)
        .components()
        .any(|c| matches!(c, Component::ParentDir))
}

fn collect_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = entries.flatten().map(|e| e.path()).collect();
    entries.sort();
    for path in entries {
        if path.is_symlink() {
            continue;
        }
        if path.is_dir() {
            collect_files(&path, out);
        } else if path.is_file() {
            out.push(path);
        }
    }
}

/// Non-`SKILL.md` files grouped by support dir (`"other"` for known source
/// extensions elsewhere); empty groups dropped, upstream order kept.
///
/// PARITY: `_available_skill_files` — groups sorted here for determinism
/// (upstream `rglob` order is filesystem-dependent).
pub fn available_skill_files(skill_dir: &Path) -> Vec<(String, Vec<String>)> {
    let mut found: Vec<PathBuf> = Vec::new();
    collect_files(skill_dir, &mut found);
    let mut groups: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for path in found {
        if path.file_name().and_then(|n| n.to_str()) == Some("SKILL.md") {
            continue;
        }
        let Ok(rel) = path.strip_prefix(skill_dir) else {
            continue;
        };
        let rel_posix = rel.to_string_lossy().replace('\\', "/");
        let top = rel_posix.split('/').next().unwrap_or("");
        let has_top = rel_posix.contains('/') && SUPPORT_DIRS.contains(&top);
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| format!(".{e}"))
            .unwrap_or_default();
        let ext_known = SKILL_FILE_EXTS.contains(&ext.as_str());
        if !(has_top || ext_known) {
            continue;
        }
        let key = if has_top { top.to_string() } else { "other".to_string() };
        groups.entry(key).or_default().push(rel_posix);
    }
    for files in groups.values_mut() {
        files.sort();
    }
    SUPPORT_DIRS
        .iter()
        .map(|s| s.to_string())
        .chain(std::iter::once("other".to_string()))
        .filter_map(|k| groups.remove(&k).map(|v| (k, v)))
        .collect()
}

/// Linked support-dir files for a plugin skill, or `None` when empty.
///
/// PARITY: `_plugin_skill_linked_files` (sorted `rglob` per category).
pub fn plugin_skill_linked_files(skill_root: &Path) -> Option<BTreeMap<String, Vec<String>>> {
    use crate::path_security::validate_within_dir;
    let mut linked: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for category in SUPPORT_DIRS {
        let dir = skill_root.join(category);
        let mut files: Vec<PathBuf> = Vec::new();
        collect_files(&dir, &mut files);
        let mut kept: Vec<String> = files
            .iter()
            .filter(|p| p.is_file() && validate_within_dir(p, skill_root).is_none())
            .filter_map(|p| p.strip_prefix(skill_root).ok())
            .map(|rel| rel.to_string_lossy().replace('\\', "/"))
            .collect();
        kept.sort();
        if !kept.is_empty() {
            linked.insert((*category).to_string(), kept);
        }
    }
    if linked.is_empty() {
        None
    } else {
        Some(linked)
    }
}

/// Options for [`serve_skill_file`], mirroring the upstream kwargs.
#[derive(Debug, Clone, Default)]
pub struct ServeFileOptions {
    /// Decorates traversal/containment errors (not read errors).
    pub hint: Option<String>,
    /// Adds the `available_files` listing to not-found errors (local path).
    pub list_available: bool,
    /// Wraps non-decode read errors in fail-JSON (plugin path) instead of
    /// returning `Err` to the caller.
    pub read_error_prefix: bool,
    /// Records a background-review read via [`note_background_review_read`].
    pub mark_read: bool,
}

/// Record a background-review skill read.
///
/// PARITY: `_mark_background_review_read` — upstream calls
/// `tools.skill_manager_guards.mark_background_review_skill_read` inside
/// `suppress(Exception)` with a debug log. No home crate yet, so this is a
/// no-op debug hook at the same call site.
pub fn note_background_review_read(path: &Path) {
    log::debug!(
        "skills_tool_plugin: background-review read {} (guard seam no-op)",
        path.display()
    );
}

/// `Failed to read ...` fail-JSON for the `read_error_prefix` path.
pub fn read_error_json(file_path: &str, err: &str) -> String {
    fail_response(&format!("Failed to read '{file_path}': {err}"), None)
}

/// Serve one linked file from a skill directory as a skill_view JSON result.
///
/// Returns `Ok(json)` for every servo-JSON branch and `Err(io)` only when
/// the read itself fails and `read_error_prefix` is false (upstream raises
/// to the caller's handler there).
///
/// Decode note: upstream reads with `errors="replace"`, so its
/// `UnicodeDecodeError` arm is reachable only when tests patch
/// `_read_skill_text` to raise. Here strict UTF-8 decoding preserves that
/// arm for real invalid bytes (binary JSON with size); valid text is
/// identical (BOM-stripped) in both.
///
/// PARITY: `_serve_skill_file`.
pub fn serve_skill_file(
    skill_root: &Path,
    file_path: &str,
    label: &str,
    options: &ServeFileOptions,
) -> Result<String, io::Error> {
    use crate::path_security::validate_within_dir;
    let hint_extra = || {
        options.hint.as_ref().map(|hint| json!({ "hint": hint }))
    };
    if has_traversal_component(file_path) {
        return Ok(fail_response(
            "Path traversal ('..') is not allowed.",
            hint_extra(),
        ));
    }
    let target = skill_root.join(file_path);
    if let Some(path_error) = validate_within_dir(&target, skill_root) {
        return Ok(fail_response(&path_error, hint_extra()));
    }
    if !target.is_file() {
        let mut listing = serde_json::Map::new();
        if options.list_available {
            let groups = available_skill_files(skill_root);
            let mut obj = serde_json::Map::new();
            for (k, v) in groups {
                obj.insert(k, Value::Array(v.into_iter().map(Value::String).collect()));
            }
            listing.insert("available_files".to_string(), Value::Object(obj));
            listing.insert(
                "hint".to_string(),
                Value::String("Use one of the available file paths listed above".to_string()),
            );
        }
        let extra = if listing.is_empty() {
            None
        } else {
            Some(Value::Object(listing))
        };
        return Ok(fail_response(
            &format!("File '{file_path}' not found in skill '{label}'."),
            extra,
        ));
    }
    let bytes = match std::fs::read(&target) {
        Ok(bytes) => bytes,
        Err(err) => {
            if !options.read_error_prefix {
                return Err(err);
            }
            return Ok(read_error_json(file_path, &err.to_string()));
        }
    };
    let content = match String::from_utf8(bytes) {
        Ok(text) => text.strip_prefix('\u{feff}').unwrap_or(&text).to_string(),
        Err(_) => {
            let size = std::fs::metadata(&target).map(|m| m.len()).unwrap_or(0);
            let name = target
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or(file_path);
            let content = format!("[Binary file: {name}, size: {size} bytes]");
            return Ok(json_string(&json!({
                "success": true,
                "name": label,
                "file": file_path,
                "is_binary": true,
                "content": content,
            })));
        }
    };
    if options.mark_read {
        note_background_review_read(&target);
    }
    let file_type = target
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| format!(".{e}"))
        .unwrap_or_default();
    Ok(json_string(&json!({
        "success": true,
        "name": label,
        "file": file_path,
        "content": content,
        "file_type": file_type,
    })))
}

/// `namespace:bare` qualified skill name.
pub fn qualified_name(namespace: &str, bare: &str) -> String {
    format!("{namespace}:{bare}")
}

/// First blocking guard of `_serve_plugin_skill`, in upstream order.
///
/// Returns the fail-JSON when blocked, else `None` (allowed).
pub fn check_plugin_access(
    qualified: &str,
    disabled_plugin: Option<&str>,
    is_disabled: bool,
    platform_supported: bool,
) -> Option<String> {
    if let Some(plugin) = disabled_plugin {
        return Some(fail_response(
            &format!("Plugin '{plugin}' is disabled. Re-enable with: hermes plugins enable {plugin}"),
            None,
        ));
    }
    if is_disabled {
        return Some(fail_response(&format!("Skill '{qualified}' is disabled."), None));
    }
    if !platform_supported {
        return Some(fail_response(
            &format!("Skill '{qualified}' is not supported on this platform."),
            Some(json!({ "readiness_status": SkillReadinessStatus::Unsupported.as_str() })),
        ));
    }
    None
}

/// Bundle-context banner for a plugin skill.
///
/// PARITY: the `suppress(Exception)` banner block — always present, with the
/// sibling line only when `siblings` (already excluding `bare`) is non-empty.
pub fn bundle_banner(namespace: &str, siblings: &[String]) -> String {
    let mut banner = format!("[Bundle context: This skill is part of the '{namespace}' plugin.");
    if !siblings.is_empty() {
        banner.push_str(&format!(
            "\nSibling skills: {}.\nUse qualified form to invoke siblings (e.g. {namespace}:{}).",
            siblings.join(", "),
            siblings[0]
        ));
    }
    banner.push_str("]\n\n");
    banner
}

/// Apply preprocessing, falling back to raw content on failure.
///
/// PARITY: `_preprocess_skill` — `None` means preprocessing disabled.
pub fn preprocess_or_raw(
    content: &str,
    preprocess: Option<&dyn Fn(&str) -> String>,
) -> String {
    let Some(preprocess) = preprocess else {
        return content.to_string();
    };
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| preprocess(content))) {
        Ok(rendered) => rendered,
        Err(_) => {
            log::debug!("skills_tool_plugin: preprocessing failed, serving raw");
            content.to_string()
        }
    }
}

/// Final plugin skill-view success JSON.
///
/// PARITY: the `_json({...})` return of `_serve_plugin_skill`.
pub fn plugin_skill_response(
    qualified: &str,
    banner: &str,
    rendered_content: &str,
    description: &str,
    linked_files: Option<BTreeMap<String, Vec<String>>>,
    skill_dir: &Path,
) -> String {
    let linked = match linked_files {
        Some(map) => {
            let mut obj = serde_json::Map::new();
            for (k, v) in map {
                obj.insert(k, Value::Array(v.into_iter().map(Value::String).collect()));
            }
            Value::Object(obj)
        }
        None => Value::Null,
    };
    json_string(&json!({
        "success": true,
        "name": qualified,
        "content": format!("{banner}{rendered_content}"),
        "description": truncate_description(description),
        "linked_files": linked,
        "readiness_status": SkillReadinessStatus::Available.as_str(),
        "skill_dir": skill_dir.to_string_lossy(),
    }))
}
