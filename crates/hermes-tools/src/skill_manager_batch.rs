//! Atomic multi-op batch path for `skill_manage`.
//!
//! PARITY: `tools/skill_manager_batch.py` @ a6d60ed (308 LOC, ported 1:1 for
//! the batch-owned logic).
//!
//! The batch snapshots every touched skill before applying anything; any
//! failure rolls ALL of them back (batch-created skills are removed).
//!
//! Seams (values the Python module imports rather than defines):
//! - The per-op dispatch (`skill_manage` / `_skill_manage_from`), the write
//!   gate (`_run_write_gate`), and the mutation locks
//!   (`_skill_mutation_locks`) stay with the `skill_manage` owner. This
//!   module owns validation, snapshot/rollback, and the JSON envelopes, and
//!   takes the two foreign checks as caller-supplied data: `category`
//!   validation is implemented locally (same rules as
//!   `skill_manager_tool._validate_category`), while the background-review
//!   preflight (`skill_manager_guards._background_review_preflight`) arrives
//!   as a `preflight` callback returning a refusal JSON value (or `None` to
//!   proceed). Passing `|_, _| None` reproduces an unlocked, foreground
//!   caller.
//! - Skill lookup (`_find_skill`) and create-target resolution
//!   (`_resolve_skill_dir`) arrive as callbacks/inputs for the same reason:
//!   the skill roots live with the `skill_manage` owner.
//!
//! DIVERGENCES:
//! - Python falsy (`not v`) on `content`/`file_path`/`old_string` means
//!   `None` or `""`; `file_content`/`new_string` use `is None` (empty text
//!   is present). [`BatchOp`] keeps that split via `is_missing` vs `is_none`.
//! - `posixpath.normpath` becomes [`normalize_posix`] (POSIX lexical
//!   normalization only; the caller already strips leading `/`).

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use once_cell::sync::Lazy;
use regex::Regex;
use serde_json::{Map, Value};

/// Batchable actions. `delete` is only legal as the SOLE op and routes to the
/// single-op handler; `edit` is a single-op shape the batch never applies.
pub const BATCH_OP_ACTIONS: [&str; 4] = ["create", "patch", "remove_file", "write_file"];

/// Upstream cap: at most 20 ops per call.
pub const BATCH_MAX_OPS: usize = 20;

/// Advisory payload keys that ride on a success row so linter findings stay
/// visible to the model.
pub const ADVISORY_KEYS: [&str; 2] = ["lint_warnings", "lint_hint"];

/// `content` is required for `create`.
pub const CREATE_CONTENT_REQUIRED: &str = "content is required for 'create'. Provide the full SKILL.md text (frontmatter + body).";
/// `content` is required for a full rewrite.
pub const EDIT_CONTENT_REQUIRED: &str =
    "content is required for a full rewrite. Provide the full updated SKILL.md text.";
/// `file_path` is required for `write_file`.
pub const WRITE_FILE_PATH_REQUIRED: &str =
    "file_path is required for 'write_file'. Example: 'references/api-guide.md'";
/// `file_content` is required for `write_file` (empty text counts as present).
pub const WRITE_FILE_CONTENT_REQUIRED: &str = "file_content is required for 'write_file'.";
/// `file_path` is required for `remove_file`.
pub const REMOVE_FILE_PATH_REQUIRED: &str = "file_path is required for 'remove_file'.";
/// Every patch shape miss is decided before any effect, so a batch never
/// applies op[0] only to roll it back over op[1]'s missing text.
pub const PATCH_NEEDS_OLD_STRING: &str = "old_string is required for 'patch' and must be the EXACT text currently in the file. Read the target file first (read_file on the skill's SKILL.md, or the file named by file_path) and copy the snippet verbatim, then retry 'patch'. Do NOT fall back to action='write_file' — that rewrites the entire file and destroys unrelated content.";
/// `new_string` is required for a targeted patch (empty string deletes).
pub const PATCH_NEEDS_NEW_STRING: &str =
    "new_string is required for 'patch'. Use an empty string to delete matched text.";
/// `content` and `old_string`/`new_string` must not be mixed.
pub const PATCH_EITHER_OR: &str =
    "Pass EITHER content (full SKILL.md rewrite) OR old_string/new_string (targeted replacement), not both.";

/// Max skill/category name length, mirroring `skill_manager_tool`.
pub const MAX_NAME_LENGTH: usize = 64;
/// Name rule shared by skill and category validation.
pub const NAME_RULE: &str = "Use lowercase letters, numbers, hyphens, dots, and underscores.";

static VALID_NAME_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^[a-z0-9][a-z0-9._-]*$").expect("valid name regex"));

/// One batch operation. String slots mirror the Python dict: `None` is a
/// missing key; `Some("")` is present-but-empty (missing for `content`,
/// `file_path`, and `old_string`; present for `file_content`/`new_string`).
/// `category` keeps the raw JSON value so a non-string category becomes a
/// JSON error (never a type error).
#[derive(Debug, Clone, Default)]
pub struct BatchOp {
    pub action: String,
    pub name: Option<String>,
    pub content: Option<String>,
    pub old_string: Option<String>,
    pub new_string: Option<String>,
    pub file_path: Option<String>,
    pub file_content: Option<String>,
    pub category: Option<Value>,
    pub absorbed_into: Option<String>,
}

impl BatchOp {
    pub fn new(action: impl Into<String>) -> Self {
        Self {
            action: action.into(),
            ..Self::default()
        }
    }
}

/// `not v`: missing for `content`, `file_path`, and `old_string`.
fn is_missing(value: &Option<String>) -> bool {
    value.as_deref().map(str::is_empty).unwrap_or(true)
}

/// `v is None`: missing only when the key is absent (empty text is present).
fn is_none(value: &Option<String>) -> bool {
    value.is_none()
}

fn text_owner(key: &str) -> &'static str {
    match key {
        "content" => "create (and a full-rewrite patch)",
        "new_string" => "a targeted patch (with old_string)",
        _ => "write_file",
    }
}

/// Sentence naming the text-slot key(s) this op carries that `action` never
/// reads, or `""`. Pure function.
pub fn misplaced_text_hint(op: &BatchOp) -> String {
    let (reads, destination): (&[&str], &str) = match op.action.as_str() {
        "create" | "edit" => (&["content"], "'content'"),
        "patch" => (
            &["content", "new_string"],
            "old_string/new_string (targeted) or 'content' (full rewrite, last resort)",
        ),
        "write_file" => (&["file_content"], "'file_content'"),
        _ => return String::new(),
    };
    let mut stray: Vec<String> = Vec::new();
    for key in ["content", "new_string", "file_content"] {
        if reads.contains(&key) {
            continue;
        }
        let present = match key {
            "content" => op.content.is_some(),
            "new_string" => op.new_string.is_some(),
            _ => op.file_content.is_some(),
        };
        if present {
            stray.push(format!("'{key}' (that key is for {})", text_owner(key)));
        }
    }
    if stray.is_empty() {
        return String::new();
    }
    format!(
        " Note: this op carries {} — move that text to {}.",
        stray.join(" and "),
        destination
    )
}

/// Argument-shape error text for one op, or `None`. Only shape misses carry
/// the misplaced-text hint: a patch whose real problem is an unmatched
/// `old_string` must not be steered to a full rewrite. Pure function.
pub fn op_shape_error(op: &BatchOp) -> Option<String> {
    match op.action.as_str() {
        "create" => {
            if is_missing(&op.content) {
                return Some(format!(
                    "{CREATE_CONTENT_REQUIRED}{}",
                    misplaced_text_hint(op)
                ));
            }
            None
        }
        "edit" => {
            if is_missing(&op.content) {
                return Some(format!(
                    "{EDIT_CONTENT_REQUIRED}{}",
                    misplaced_text_hint(op)
                ));
            }
            None
        }
        "write_file" => {
            if is_missing(&op.file_path) {
                return Some(format!(
                    "{WRITE_FILE_PATH_REQUIRED}{}",
                    misplaced_text_hint(op)
                ));
            }
            if is_none(&op.file_content) {
                return Some(format!(
                    "{WRITE_FILE_CONTENT_REQUIRED}{}",
                    misplaced_text_hint(op)
                ));
            }
            None
        }
        "remove_file" => {
            if is_missing(&op.file_path) {
                return Some(format!(
                    "{REMOVE_FILE_PATH_REQUIRED}{}",
                    misplaced_text_hint(op)
                ));
            }
            None
        }
        "patch" => {
            let has_content = !is_missing(&op.content);
            let has_old = !is_missing(&op.old_string);
            if has_content && (has_old || !is_none(&op.new_string)) {
                return Some(PATCH_EITHER_OR.to_string());
            }
            if !has_old && !has_content {
                return Some(format!(
                    "{PATCH_NEEDS_OLD_STRING}{}",
                    misplaced_text_hint(op)
                ));
            }
            if !has_content && is_none(&op.new_string) {
                return Some(PATCH_NEEDS_NEW_STRING.to_string());
            }
            None
        }
        _ => None,
    }
}

/// Mirror of `skill_manager_tool._validate_category`: `None`/blank is no
/// category; a non-string is a JSON error, never a type error.
pub fn validate_category(category: Option<&Value>) -> Option<String> {
    let value = category?;
    if value.is_null() {
        return None;
    }
    let Value::String(raw) = value else {
        return Some("Category must be a string.".to_string());
    };
    let category = raw.trim();
    if category.is_empty() {
        return None;
    }
    if category.contains('/') || category.contains('\\') {
        return Some(format!(
            "Invalid category '{category}'. {NAME_RULE} Categories must be a single directory name."
        ));
    }
    if category.chars().count() > MAX_NAME_LENGTH {
        return Some(format!("Category exceeds {MAX_NAME_LENGTH} characters."));
    }
    if !VALID_NAME_RE.is_match(category) {
        return Some(format!(
            "Invalid category '{category}'. {NAME_RULE} Categories must be a single directory name."
        ));
    }
    None
}

/// POSIX lexical normalization (`posixpath.normpath` for a relative path).
pub fn normalize_posix(path: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for component in path.split('/') {
        if component.is_empty() || component == "." {
            continue;
        }
        if component == ".." {
            if parts.last().is_some_and(|last| *last != "..") {
                parts.pop();
            } else {
                parts.push("..");
            }
            continue;
        }
        parts.push(component);
    }
    if parts.is_empty() {
        ".".to_string()
    } else {
        parts.join("/")
    }
}

/// Which file an op touches: `create` and full-rewrite patches always hit
/// `SKILL.md`; otherwise the normalized `file_path` (paths are normalized
/// against spelling variants like `./references//d.md`).
pub fn batch_target(action: &str, file_path: Option<&str>, has_content: bool) -> String {
    let full_rewrite = action == "patch" && has_content;
    let fp = file_path.unwrap_or("").trim();
    if action == "create" || full_rewrite || fp.is_empty() {
        return "SKILL.md".to_string();
    }
    normalize_posix(fp.trim_start_matches('/'))
}

/// `{"error": message, "success": false}` envelope for validation rejects.
pub fn tool_error_json(message: &str) -> String {
    let mut obj = Map::with_capacity(2);
    obj.insert("error".to_string(), Value::String(message.to_string()));
    obj.insert("success".to_string(), Value::Bool(false));
    Value::Object(obj).to_string()
}

fn fail(index: usize, message: String) -> String {
    tool_error_json(&format!("operations[{index}]{message}"))
}

/// How the top-level envelope validated: a sole `delete` routes to the
/// single-op handler; anything else proceeds as a validated batch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BatchValidation {
    DeleteSole { name: String },
    Ready { names: Vec<String> },
}

/// Validate the whole batch with no side effects: envelope limits, the sole-
/// `delete` rule, then [`validate_batch_ops`]. `preflight(action, name)` is
/// the background-review guard; it returns a refusal JSON value or `None`.
/// The `Err` is already the JSON string the caller returns.
pub fn validate_batch(
    ops: &[BatchOp],
    default_name: Option<&str>,
    preflight: &dyn Fn(&str, &str) -> Option<Value>,
) -> Result<BatchValidation, String> {
    if ops.is_empty() {
        return Err(tool_error_json("operations must be a non-empty array."));
    }
    if ops.len() > BATCH_MAX_OPS {
        return Err(tool_error_json(&format!(
            "operations is capped at {BATCH_MAX_OPS} ops per call."
        )));
    }
    if ops.iter().any(|op| op.action == "delete") {
        if ops.len() != 1 {
            return Err(tool_error_json(
                "delete must be the SOLE op in its call — it doesn't compose with other ops' rollback.",
            ));
        }
        let name = ops[0]
            .name
            .clone()
            .filter(|name| !name.is_empty())
            .or_else(|| {
                default_name
                    .filter(|name| !name.is_empty())
                    .map(str::to_string)
            });
        let Some(name) = name else {
            return Err(tool_error_json("operations[0] (delete) needs a 'name'."));
        };
        return Ok(BatchValidation::DeleteSole { name });
    }
    let names = validate_batch_ops(ops, default_name, preflight)?;
    Ok(BatchValidation::Ready { names })
}

/// Shape checks with no side effects. Returns the resolved per-op skill names
/// or the JSON error string. `preflight` refusal JSON is returned verbatim
/// (it is already the full tool result, not an `operations[i]` wrapper).
pub fn validate_batch_ops(
    ops: &[BatchOp],
    default_name: Option<&str>,
    preflight: &dyn Fn(&str, &str) -> Option<Value>,
) -> Result<Vec<String>, String> {
    let mut names: Vec<String> = Vec::with_capacity(ops.len());
    for (i, op) in ops.iter().enumerate() {
        if op.action.is_empty() {
            return Err(fail(i, " needs an 'action'.".to_string()));
        }
        let act = op.action.as_str();
        if !BATCH_OP_ACTIONS.contains(&act) {
            let batchable = BATCH_OP_ACTIONS.join(", ");
            return Err(fail(
                i,
                format!(": unknown action '{act}'. Batchable: {batchable}; delete must be sole."),
            ));
        }
        let name = op
            .name
            .clone()
            .filter(|name| !name.is_empty())
            .or_else(|| {
                default_name
                    .filter(|name| !name.is_empty())
                    .map(str::to_string)
            });
        let Some(nm) = name else {
            return Err(fail(i, " needs a 'name' (the skill it targets).".to_string()));
        };
        // Reject a misfiled op before any sibling is applied: a runtime
        // failure on op[1] would first apply op[0] then roll it back.
        if let Some(shape_err) = op_shape_error(op) {
            return Err(fail(i, format!(" ({act} on '{nm}'): {shape_err}")));
        }
        // `create`'s category resolves to a target dir before the snapshot:
        // reject a bad one here so it never leaks the snapshot tempdir.
        if act == "create" {
            if let Some(cat_err) = validate_category(op.category.as_ref()) {
                return Err(fail(i, format!(" ({act} on '{nm}'): {cat_err}")));
            }
        }
        if act == "create" && names.contains(&nm) {
            return Err(fail(
                i,
                format!(": create for '{nm}' must precede that skill's other ops."),
            ));
        }
        if let Some(refusal) = preflight(act, &nm) {
            return Err(refusal.to_string());
        }
        names.push(nm);
    }
    // Clobber guard: a DESTRUCTIVE op (create/write_file/remove_file/full
    // rewrite) on a file an earlier op touched would SILENTLY discard its
    // work — rejected. Additive patches are always legal.
    let mut touched: BTreeMap<(String, String), ()> = BTreeMap::new();
    for (i, op) in ops.iter().enumerate() {
        let act = op.action.as_str();
        let nm = &names[i];
        let full_rewrite = act == "patch" && !is_missing(&op.content);
        let target = batch_target(act, op.file_path.as_deref(), full_rewrite);
        let key = (nm.clone(), target.clone());
        if (act == "create" || act == "write_file" || act == "remove_file" || full_rewrite)
            && touched.contains_key(&key)
        {
            return Err(fail(
                i,
                format!(
                    ": {act} on '{target}' of skill '{nm}' — an earlier op in this batch already touched that file, and this op would silently discard its work. One destructive op (write_file/remove_file/full rewrite) per file per batch; put it first, or fold the change in. Patch chains are fine."
                ),
            ));
        }
        touched.insert(key, ());
    }
    Ok(names)
}

/// Snapshot of one touched skill: the live dir (if any), the snapshot copy
/// (if the skill pre-existed as a dir), and whether an empty create target
/// pre-dated the batch (adopted leftover: rollback unlinks only batch files).
#[derive(Debug, Clone)]
pub struct SnapshotEntry {
    pub pre_dir: Option<PathBuf>,
    pub snap: Option<PathBuf>,
    pub dir_pre_existed: bool,
}

fn copy_dir_recursive(source: &Path, dest: &Path) -> io::Result<()> {
    fs::create_dir_all(dest)?;
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let file_type = entry.file_type()?;
        let target = dest.join(entry.file_name());
        if file_type.is_dir() {
            copy_dir_recursive(&entry.path(), &target)?;
        } else {
            fs::copy(entry.path(), &target)?;
        }
    }
    Ok(())
}

/// Copy every touched skill aside. `create_targets` maps a name with no skill
/// yet to the dir its `create` op will use. Returns the snapshots or the
/// `tool_error` text (`Could not snapshot ...`), matching upstream.
pub fn snapshot_skills(
    names: &[String],
    snap_root: &Path,
    find_skill: &dyn Fn(&str) -> Option<PathBuf>,
    create_targets: &BTreeMap<String, PathBuf>,
) -> Result<BTreeMap<String, SnapshotEntry>, String> {
    let mut snapshots: BTreeMap<String, SnapshotEntry> = BTreeMap::new();
    let mut seen: Vec<&String> = Vec::new();
    for name in names {
        if seen.contains(&name) {
            continue;
        }
        seen.push(name);
        let pre_dir = find_skill(name);
        let snap = match &pre_dir {
            Some(dir) if dir.is_dir() => Some(snap_root.join(name)),
            _ => None,
        };
        if let (Some(dir), Some(snap)) = (&pre_dir, &snap) {
            if let Err(exc) = copy_dir_recursive(dir, snap) {
                return Err(format!("Could not snapshot '{name}' for atomic batch: {exc}"));
            }
        }
        let dir_pre_existed = match (&pre_dir, create_targets.get(name)) {
            (None, Some(target)) => target.is_dir(),
            _ => false,
        };
        snapshots.insert(
            name.clone(),
            SnapshotEntry {
                pre_dir,
                snap,
                dir_pre_existed,
            },
        );
    }
    Ok(snapshots)
}

fn remove_dir_if_empty(dir: &Path) {
    // `rmdir` fails on anything left, so a file that landed out-of-band
    // survives instead of being deleted.
    let _ = fs::remove_dir(dir);
}

/// Restore one snapshot. Mirrors `_restore_snapshot`, including the adopted-
/// dir branch and the move-aside restore that never leaves nothing behind.
pub fn restore_snapshot(
    pre_dir: Option<&Path>,
    snap: Option<&Path>,
    post_dir: Option<&Path>,
    dir_pre_existed: bool,
    written: &[String],
) -> io::Result<()> {
    let post_exists = post_dir.is_some_and(|dir| dir.is_dir());
    if snap.is_none() {
        let Some(post) = post_dir else {
            return Ok(());
        };
        if !post_exists {
            return Ok(());
        }
        if !dir_pre_existed {
            // Batch created this skill: remove the partial result.
            fs::remove_dir_all(post)?;
            return Ok(());
        }
        // The dir predates the batch (adopted empty leftover): unlink exactly
        // the files the batch wrote there, then rmdir() the now-empty dirs up
        // to and including the skill dir.
        let mut rels: Vec<&str> = vec!["SKILL.md"];
        rels.extend(written.iter().map(String::as_str));
        for rel in rels {
            let target = post.join(rel);
            let _ = fs::remove_file(&target);
            let mut current = target.parent();
            while let Some(dir) = current {
                if Some(dir) == post_dir || !dir.starts_with(post) {
                    break;
                }
                remove_dir_if_empty(dir);
                current = dir.parent();
            }
        }
        remove_dir_if_empty(post);
        return Ok(());
    }
    let snap = snap.expect("snapshot path");
    if !post_exists {
        let Some(pre) = pre_dir else {
            return Ok(());
        };
        copy_dir_recursive(snap, pre)?;
        return Ok(());
    }
    let post = post_dir.expect("post path");
    let pre = pre_dir.expect("pre path");
    // Move the broken state aside and delete it only after the snapshot is
    // back, so a failed copytree (disk full, locked file) can't mean total loss.
    let file_name = post
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let aside = post.with_file_name(format!("{file_name}.rollback-broken"));
    if aside.exists() {
        let _ = fs::remove_dir_all(&aside);
    }
    fs::rename(post, &aside)?;
    if let Err(exc) = copy_dir_recursive(snap, pre) {
        // Restore failed: put the half-applied state back rather than nothing.
        let _ = fs::remove_dir_all(pre);
        let _ = fs::rename(&aside, pre);
        return Err(exc);
    }
    let _ = fs::remove_dir_all(&aside);
    Ok(())
}

/// One applied op, for adopted-dir rollback bookkeeping.
#[derive(Debug, Clone)]
pub struct AppliedOp {
    pub name: String,
    pub action: String,
    pub file_path: Option<String>,
}

/// Restore every snapshot. Returns the upstream note
/// (`all touched skills rolled back` or `ROLLBACK FAILED ...`) and whether
/// any restore failed (the caller then keeps the snapshot root).
pub fn rollback(
    snapshots: &BTreeMap<String, SnapshotEntry>,
    find_skill: &dyn Fn(&str) -> Option<PathBuf>,
    results: &[AppliedOp],
) -> (String, bool) {
    let mut notes: Vec<String> = Vec::new();
    for (nm, entry) in snapshots {
        let written: Vec<String> = results
            .iter()
            .filter(|result| {
                result.name == *nm
                    && result.action == "write_file"
                    && result.file_path.as_deref().is_some_and(|fp| !fp.is_empty())
            })
            .map(|result| {
                normalize_posix(
                    result
                        .file_path
                        .as_deref()
                        .unwrap_or("")
                        .trim_start_matches('/'),
                )
            })
            .collect();
        let post = find_skill(nm);
        if let Err(exc) = restore_snapshot(
            entry.pre_dir.as_deref(),
            entry.snap.as_deref(),
            post.as_deref(),
            entry.dir_pre_existed,
            &written,
        ) {
            let mut note = format!("ROLLBACK FAILED for '{nm}' ({exc})");
            if let Some(snap) = &entry.snap {
                note.push_str(&format!("; snapshot preserved at '{}'", snap.display()));
            }
            notes.push(note);
        }
    }
    if notes.is_empty() {
        ("all touched skills rolled back".to_string(), false)
    } else {
        (notes.join("; "), true)
    }
}

/// One compact success row. Advisory payloads (linter findings) ride on the
/// op result; the compact row would otherwise hide them.
#[derive(Debug, Clone, Default)]
pub struct BatchResultRow {
    pub name: String,
    pub action: String,
    pub file_path: Option<String>,
    pub advisory: Map<String, Value>,
}

impl BatchResultRow {
    pub fn new(
        name: impl Into<String>,
        action: impl Into<String>,
        file_path: Option<String>,
    ) -> Self {
        Self {
            name: name.into(),
            action: action.into(),
            file_path,
            advisory: Map::new(),
        }
    }

    /// Insert an advisory payload (`lint_warnings` / `lint_hint`); other keys
    /// are ignored so success rows stay compact.
    pub fn insert_advisory(&mut self, key: &str, value: Value) {
        if ADVISORY_KEYS.contains(&key) && !value.is_null() {
            self.advisory.insert(key.to_string(), value);
        }
    }
}

/// `{"success": true, "operations_applied": n, "results": [...]}`. Key order
/// is wire-visible: `name`, `action`, `file_path`, `success`, then advisories.
pub fn batch_success(rows: &[BatchResultRow]) -> String {
    let results: Vec<Value> = rows
        .iter()
        .map(|row| {
            let mut obj = Map::with_capacity(4 + row.advisory.len());
            obj.insert("name".to_string(), Value::String(row.name.clone()));
            obj.insert("action".to_string(), Value::String(row.action.clone()));
            obj.insert(
                "file_path".to_string(),
                row.file_path
                    .clone()
                    .map(Value::String)
                    .unwrap_or(Value::Null),
            );
            obj.insert("success".to_string(), Value::Bool(true));
            for key in ADVISORY_KEYS {
                if let Some(value) = row.advisory.get(key) {
                    obj.insert(key.to_string(), value.clone());
                }
            }
            Value::Object(obj)
        })
        .collect();
    let mut top = Map::with_capacity(3);
    top.insert("success".to_string(), Value::Bool(true));
    top.insert(
        "operations_applied".to_string(),
        Value::from(rows.len() as u64),
    );
    top.insert("results".to_string(), Value::Array(results));
    Value::Object(top).to_string()
}

/// Mid-batch failure envelope. Key order is wire-visible: `success`,
/// `error`, `failed_index`, `completed_before_failure`, then the failing
/// op's teaching payload (every non-null key but `success`/`error`).
pub fn batch_failure_with_extra(
    failed_index: usize,
    action: &str,
    name: &str,
    op_error: &str,
    rollback_note: &str,
    extra: &Map<String, Value>,
) -> String {
    let mut obj = Map::new();
    obj.insert("success".to_string(), Value::Bool(false));
    obj.insert(
        "error".to_string(),
        Value::String(format!(
            "operations[{failed_index}] ({action} on '{name}') failed: {op_error} — batch aborted, {rollback_note}."
        )),
    );
    obj.insert(
        "failed_index".to_string(),
        Value::from(failed_index as u64),
    );
    obj.insert(
        "completed_before_failure".to_string(),
        Value::from(failed_index as u64),
    );
    for (key, value) in extra {
        if key == "success" || key == "error" || value.is_null() {
            continue;
        }
        if !obj.contains_key(key) {
            obj.insert(key.clone(), value.clone());
        }
    }
    Value::Object(obj).to_string()
}

/// [`batch_failure_with_extra`] without a teaching payload.
pub fn batch_failure(
    failed_index: usize,
    action: &str,
    name: &str,
    op_error: &str,
    rollback_note: &str,
) -> String {
    batch_failure_with_extra(
        failed_index,
        action,
        name,
        op_error,
        rollback_note,
        &Map::new(),
    )
}
