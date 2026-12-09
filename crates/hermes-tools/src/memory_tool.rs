//! Memory tool: persistent curated memory (MEMORY.md = agent notes,
//! USER.md = user profile).
//!
//! PARITY: `tools/memory_tool.py` @ a6d60ed (whole module, 479 lines) plus the
//! store it drives, `tools/memory_tool_store.py` @ a6d60ed (746 lines). Both
//! enter the system prompt as a FROZEN snapshot at session start; mid-session
//! writes hit disk but never change the prompt (prefix cache intact). One
//! `memory` tool: add/patch/remove or a batch `operations` list.
//!
//! The store lives here (not a separate `memory_tool_store` module) so the
//! one-file owner covers the whole `tools.memory_tool` surface.
//!
//! DOCUMENTED DIVERGENCES (same names as in module docs):
//! - Write-approval gate (`_gate_or_stage` / `_apply_write_gate`): the
//!   approval lane (`approval.write_approval`) is not a dependency of this
//!   crate, so the gate is fail-open allow — exactly the upstream branch
//!   taken when the approval module cannot load. Staged/blocked outcomes
//!   (`staged`, `pending_id`) are produced by the approval lane, not here.
//! - Background-review delete gate (#105921): unattended-review
//!   patch/remove (single or batch) is denied fail-closed with the upstream
//!   denial text. Upstream stages a pending proposal instead; staging needs
//!   the approval store (another lane), so no `proposal_staged` /
//!   `pending_id` is returned here. The safety property (nothing is applied
//!   unattended) is preserved.
//! - Metrics (`record_builtin_memory_call`, `FAILURE_CLASS` export): no
//!   metrics crate is wired in this lane; the failure class is kept as a
//!   thread-local because `_mutate` reads it for the drift-vs-budget branch,
//!   but nothing exports it.
//! - Config (`get_builtin_memory_config`): read from
//!   `<HERMES_HOME>/config.yaml` with a minimal indentation-aware scan for
//!   the top-level `memory:` mapping (no YAML dependency in this crate).
//!   Missing/malformed config fails open to upstream defaults.
//! - Locking: `MemoryStore._file_lock` (fcntl/msvcrt on a sidecar `.lock`
//!   file, 0600, symlink-refused) is ported with `flock(LOCK_EX)` on Unix;
//!   non-Unix targets skip the lock (upstream has no lock there either —
//!   both `fcntl` and `msvcrt` are `None`).
//! - `check_memory_requirements` has no cross-call snapshot: the schema
//!   override reads the same config file, so availability and the advertised
//!   target surface cannot diverge within a call.
//! - Error bodies are not truncated (`_bound_error_text` lives in the
//!   registry lane); success/error shapes are otherwise verbatim.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::{json, Map, Value};

use crate::registry::{registry, tool_error, CheckFn, ToolHandler, ToolResult};
use crate::threat_patterns::{first_threat_message, scan_for_threats};

// ---------------------------------------------------------------------------
// Constants
// ---------------------------------------------------------------------------

/// Entries are joined by this delimiter; a bare `§` never splits an entry.
///
/// PARITY: `ENTRY_DELIMITER` (memory_tool_store.py).
pub const ENTRY_DELIMITER: &str = "\n§\n";

/// System-prompt block headers, keyed by target.
///
/// PARITY: `MEMORY_BLOCK_HEADERS` (memory_tool_store.py). Kept in lockstep
/// with the compression lane, which matches them to detect a leftover block
/// for an emptied target.
pub const MEMORY_BLOCK_HEADER: &str = "MEMORY (your personal notes)";
pub const USER_BLOCK_HEADER: &str = "USER PROFILE (who the user is)";

/// Hint appended when a patch is asked to delete text.
///
/// PARITY: `PATCH_DROP_HINT` (memory_tool_store.py).
pub const PATCH_DROP_HINT: &str =
    "To drop text inside an entry, patch a longer span that contains it; 'remove' deletes the whole entry.";

/// `replace` is no longer offered to the model; it stays for staged replays.
///
/// PARITY: `_REPLACE_REMOVED` (memory_tool.py).
pub const REPLACE_REMOVED: &str = "'replace' is not available; use 'patch'. old_text is the exact span to change and \
    content is its new text; the rest of the entry is kept. To rewrite a whole entry, \
    set old_text to the whole entry. Nothing was written.";

/// Actions the background-review gate treats as destructive.
///
/// PARITY: `_BG_DELETE_ACTIONS` (memory_tool.py).
pub const BG_DELETE_ACTIONS: [&str; 3] = ["replace", "remove", "patch"];

/// Failed consolidation attempts allowed per turn before a TERMINAL result.
///
/// PARITY: `MemoryStore._MAX_CONSOLIDATION_FAILURES_PER_TURN` (#42405).
pub const MAX_CONSOLIDATION_FAILURES_PER_TURN: u32 = 3;

/// Upstream default budgets (chars, model-independent).
///
/// PARITY: `MemoryStore.__init__` defaults (memory_tool_store.py).
pub const DEFAULT_MEMORY_CHAR_LIMIT: usize = 2200;
pub const DEFAULT_USER_CHAR_LIMIT: usize = 1375;

// ---------------------------------------------------------------------------
// Thread-local state (upstream ContextVars)
// ---------------------------------------------------------------------------

thread_local! {
    /// Why the last refusal/failure happened (closed name set, metrics only).
    ///
    /// PARITY: `FAILURE_CLASS` ContextVar (memory_tool_store.py).
    static FAILURE_CLASS: RefCell<String> = RefCell::new("other".to_string());
    /// Whether the current review fork was explicitly requested (`/refine`).
    ///
    /// PARITY: `_review_attended` ContextVar (skill_provenance.py). An
    /// attended fork keeps the background_review origin (skill guards still
    /// apply) but the unattended-only memory delete gate does not.
    static REVIEW_ATTENDED: RefCell<bool> = const { RefCell::new(false) };
    /// Session store for the registered handler (mirrors the `store=` kwarg
    /// injection; same seam as `todo_tool::set_todo_store`).
    static MEMORY_STORE: RefCell<Option<MemoryStore>> = const { RefCell::new(None) };
}

fn set_failure_class(class: &str) {
    FAILURE_CLASS.with(|slot| *slot.borrow_mut() = class.to_string());
}

fn failure_class() -> String {
    FAILURE_CLASS.with(|slot| slot.borrow().clone())
}

/// Opaque reset token for [`set_review_attended`].
///
/// PARITY: `contextvars.Token[bool]`.
#[derive(Debug, Clone, Copy)]
pub struct ReviewAttendedToken(bool);

/// Mark the current review fork attended (`/refine`).
///
/// PARITY: `set_review_attended` (skill_provenance.py).
pub fn set_review_attended(attended: bool) -> ReviewAttendedToken {
    REVIEW_ATTENDED.with(|slot| {
        let prev = *slot.borrow();
        *slot.borrow_mut() = attended;
        ReviewAttendedToken(prev)
    })
}

/// Restore the prior attended flag.
///
/// PARITY: `reset_review_attended` (skill_provenance.py).
pub fn reset_review_attended(token: ReviewAttendedToken) {
    REVIEW_ATTENDED.with(|slot| *slot.borrow_mut() = token.0);
}

/// True inside an *unattended* background-review fork.
///
/// PARITY: `is_unattended_review` (skill_provenance.py).
pub fn is_unattended_review() -> bool {
    crate::skill_provenance::is_background_review()
        && !REVIEW_ATTENDED.with(|slot| *slot.borrow())
}

/// Install the session memory store for this thread.
pub fn set_memory_store(store: Option<MemoryStore>) {
    MEMORY_STORE.with(|slot| *slot.borrow_mut() = store);
}

// ---------------------------------------------------------------------------
// Paths and config
// ---------------------------------------------------------------------------

/// Profile-scoped memories dir, resolved per call.
///
/// PARITY: `get_memory_dir` (memory_tool.py).
pub fn memory_dir() -> PathBuf {
    hermes_constants::get_hermes_home().join("memories")
}

/// Narrow slice of the `memory:` config section.
///
/// PARITY: `get_builtin_memory_config` (memory_tool.py). Missing/malformed
/// config fails open to defaults (both stores enabled, default budgets).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MemoryConfig {
    pub memory_enabled: bool,
    pub user_profile_enabled: bool,
    pub memory_char_limit: usize,
    pub user_char_limit: usize,
}

impl Default for MemoryConfig {
    fn default() -> Self {
        Self {
            memory_enabled: true,
            user_profile_enabled: true,
            memory_char_limit: DEFAULT_MEMORY_CHAR_LIMIT,
            user_char_limit: DEFAULT_USER_CHAR_LIMIT,
        }
    }
}

fn parse_truthy(raw: &str, default: bool) -> bool {
    let v = raw.trim().trim_matches(|c| c == '"' || c == '\'').to_lowercase();
    match v.as_str() {
        "1" | "true" | "yes" | "on" => true,
        "0" | "false" | "no" | "off" => false,
        _ => default,
    }
}

/// Read `<HERMES_HOME>/config.yaml` and extract the `memory:` mapping.
///
/// Minimal indentation-aware scan (no YAML dependency in this crate): only a
/// top-level `memory:` key is honored; deeper `memory:` keys are ignored.
pub fn builtin_memory_config() -> MemoryConfig {
    builtin_memory_config_at(&hermes_constants::get_hermes_home().join("config.yaml"))
}

fn builtin_memory_config_at(path: &Path) -> MemoryConfig {
    let mut cfg = MemoryConfig::default();
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(_) => return cfg,
    };
    let mut in_memory = false;
    for line in text.lines() {
        if line.trim().is_empty() || line.trim_start().starts_with('#') {
            continue;
        }
        let indent = line.len() - line.trim_start().len();
        if indent == 0 {
            in_memory = line.trim() == "memory:";
            continue;
        }
        if !in_memory {
            continue;
        }
        let Some((k, v)) = line.split_once(':') else {
            continue;
        };
        match k.trim() {
            "memory_enabled" => cfg.memory_enabled = parse_truthy(v, true),
            "user_profile_enabled" => cfg.user_profile_enabled = parse_truthy(v, true),
            "memory_char_limit" => {
                if let Ok(n) = v.trim().trim_matches(|c| c == '"' || c == '\'').parse::<usize>() {
                    cfg.memory_char_limit = n;
                }
            }
            "user_char_limit" => {
                if let Ok(n) = v.trim().trim_matches(|c| c == '"' || c == '\'').parse::<usize>() {
                    cfg.user_char_limit = n;
                }
            }
            _ => {}
        }
    }
    cfg
}

/// `(memory_enabled, user_profile_enabled)` from resolved config.
///
/// PARITY: `get_builtin_memory_store_flags` (memory_tool.py).
pub fn builtin_memory_store_flags() -> (bool, bool) {
    let cfg = builtin_memory_config();
    (cfg.memory_enabled, cfg.user_profile_enabled)
}

/// Whether the built-in tool is available.
///
/// PARITY: `check_memory_requirements` (memory_tool.py).
pub fn check_memory_requirements() -> bool {
    let (memory, user) = builtin_memory_store_flags();
    memory || user
}

// ---------------------------------------------------------------------------
// Scanning and match helpers
// ---------------------------------------------------------------------------

/// Error string when `content` matches injection/exfil patterns.
///
/// PARITY: `_scan_memory_content` (memory_tool_store.py). Strict scope:
/// memory enters the system prompt, so a poisoned entry persists.
pub fn scan_memory_content(content: &str) -> Option<String> {
    first_threat_message(content, "strict").unwrap_or(None)
}

fn store_target(filename: &str) -> &str {
    if filename == "USER.md" {
        "user"
    } else {
        "memory"
    }
}

fn drift_error(path: &Path, bak_path: &str) -> Value {
    let name = path.file_name().and_then(|s| s.to_str()).unwrap_or("MEMORY.md");
    err(
        &format!(
            "Refusing to write {name}: it holds an entry larger than the whole store's char limit, \
             i.e. free-form text written without § delimiters (the patch tool, a shell append, a manual \
             edit). Rewriting it would lose that text. A snapshot was saved to {bak_path}. Resolve the drift first — \
             either rewrite the file as a clean §-delimited list of entries, or move the extra \
             content out — then retry. This guard exists to prevent silent data loss (issue #26045)."
        ),
        "drift",
        &[
            ("drift_backup".to_string(), json!(bak_path)),
            (
                "remediation".to_string(),
                json!(format!(
                    "Open the .bak file, integrate the missing entries into the memory tool with one add op per entry via \
                     memory(target='{}', operations=[{{action: 'add', content: ...}}]), then remove or \
                     rewrite the original file to a clean state.",
                    store_target(name)
                )),
            ),
        ],
    )
}

fn read_failed_error(path: &Path) -> Value {
    let name = path.file_name().and_then(|s| s.to_str()).unwrap_or("MEMORY.md");
    err(
        &format!(
            "Refusing to write {name}: the file exists on disk but could not be read right now \
             (temporarily locked by another program, a permission change, invalid/corrupt text encoding, \
             or a filesystem error). Treating an unreadable file as empty and saving would wipe existing \
             memory, so the write is refused. Nothing was changed — retry in a moment."
        ),
        "read_failed",
        &[],
    )
}

/// Quote/dash/whitespace-folded form for tolerant old_text matching.
///
/// PARITY: `_normalize_for_match` (memory_tool_store.py).
fn normalize_for_match(text: &str) -> String {
    let folded: String = text
        .replace("\\n", " ")
        .chars()
        .map(|c| match c {
            '"' | '`' | '\u{2018}' | '\u{2019}' | '\u{201A}' | '\u{201B}' | '\u{201C}' | '\u{201D}'
            | '\u{201E}' | '\u{201F}' => '\'',
            '\u{2010}' | '\u{2011}' | '\u{2012}' | '\u{2013}' | '\u{2014}' | '\u{2015}'
            | '\u{2212}' => '-',
            _ => c,
        })
        .collect();
    folded.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Indices of entries containing `old_text`: byte-exact first, else folded.
///
/// PARITY: `_substring_matches` (memory_tool_store.py).
fn substring_matches(entries: &[String], old_text: &str) -> Vec<usize> {
    let exact: Vec<usize> = entries
        .iter()
        .enumerate()
        .filter(|(_, e)| e.contains(old_text))
        .map(|(i, _)| i)
        .collect();
    if !exact.is_empty() {
        return exact;
    }
    let needle = normalize_for_match(old_text);
    if !needle.chars().any(|c| c.is_alphanumeric()) {
        return Vec::new();
    }
    entries
        .iter()
        .enumerate()
        .filter(|(_, e)| normalize_for_match(e).contains(&needle))
        .map(|(i, _)| i)
        .collect()
}

/// `(index, ambiguous)` for entries matching `old_text`.
///
/// PARITY: `_find_unique_match` (memory_tool_store.py). A whole-entry EXACT
/// match wins outright; distinct substring matches are ambiguous.
fn find_unique_match(entries: &[String], old_text: &str) -> (Option<usize>, bool) {
    let exact: Vec<usize> = entries
        .iter()
        .enumerate()
        .filter(|(_, e)| *e == old_text)
        .map(|(i, _)| i)
        .collect();
    let matches = if !exact.is_empty() {
        exact
    } else {
        substring_matches(entries, old_text)
    };
    let distinct: HashSet<&String> = matches.iter().map(|&i| &entries[i]).collect();
    if distinct.len() > 1 {
        return (None, true);
    }
    (matches.first().copied(), false)
}

fn words(text: &str) -> HashSet<String> {
    text.split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .filter(|w| !w.is_empty())
        .map(|w| w.to_lowercase())
        .collect()
}

/// Zero-match error naming the fix: closest entries + delimiter hint.
///
/// PARITY: `_no_match_error` (memory_tool_store.py).
fn no_match_error(
    entries: &[String],
    old_text: &str,
    verb: &str,
) -> (String, Option<Vec<String>>) {
    let query = words(old_text);
    let mut scored: Vec<(f64, usize)> = Vec::new();
    if !query.is_empty() {
        for (i, e) in entries.iter().enumerate() {
            let entry_words = words(e);
            let shared = query.intersection(&entry_words).count() as f64 / query.len() as f64;
            scored.push((shared, i));
        }
        scored.sort_by(|a, b| {
            b.0.partial_cmp(&a.0)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.1.cmp(&b.1))
        });
    }
    let closest: Vec<String> = scored
        .iter()
        .take(3)
        .filter(|(s, _)| *s >= 0.3)
        .map(|(_, i)| entries[*i].clone())
        .collect();
    let hint = if old_text.contains('§') {
        " old_text must come from ONE entry ('§' separates entries); use one op per entry."
    } else {
        ""
    };
    let message = format!(
        "No entry matched '{old_text}'.{hint} Retry the {verb} with old_text copied verbatim \
         from the intended entry{}",
        if closest.is_empty() {
            "."
        } else {
            " (closest_entries below)."
        }
    );
    (
        message,
        if closest.is_empty() {
            None
        } else {
            Some(closest)
        },
    )
}

fn over_limit(new_total: usize, limit: usize) -> String {
    format!(
        "would put memory at {}/{} chars: free at least {} chars",
        fmt_int(new_total),
        fmt_int(limit),
        fmt_int(new_total.saturating_sub(limit))
    )
}

fn fmt_int(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

fn repeated_span_message(old_text: &str, count: usize) -> String {
    format!(
        "'{old_text}' appears {count} times in the matched entry, and patch edits one span. \
         Include more surrounding text so old_text occurs once."
    )
}

/// Occurrences of `span` in `text`, overlapping included.
///
/// PARITY: `_span_occurrences` (memory_tool_store.py).
fn span_occurrences(text: &str, span: &str) -> usize {
    if span.is_empty() {
        return 0;
    }
    let text: Vec<char> = text.chars().collect();
    let span: Vec<char> = span.chars().collect();
    if span.len() > text.len() {
        return 0;
    }
    (0..=text.len() - span.len())
        .filter(|&i| text[i..i + span.len()] == span[..])
        .count()
}

/// `(patched entry)` or `(message, failure class)`.
///
/// PARITY: `_patch_entry` (memory_tool_store.py).
fn patch_entry(entry: &str, old_text: &str, new_text: &str) -> Result<String, (String, &'static str)> {
    let count = span_occurrences(entry, old_text);
    if count > 1 {
        return Err((repeated_span_message(old_text, count), "ambiguous"));
    }
    let patched = entry.replacen(old_text, new_text, 1);
    if patched == entry {
        return Err((
            format!("Patch is a no-op: '{old_text}' -> '{new_text}' leaves the entry unchanged."),
            "invalid_args",
        ));
    }
    if let Some(scan_error) = scan_memory_content(&patched) {
        return Err((scan_error, "scan_blocked"));
    }
    Ok(patched)
}

fn pinned_index(entries: &[String], matched_entry: &str) -> Option<usize> {
    entries.iter().position(|e| e == matched_entry)
}

fn stale_entry_message(entry: &str) -> String {
    format!(
        "Entry changed since it was staged, so this write was not applied: '{entry}' is no longer \
         in memory as reviewed. Recreate the change against the current entry or reject it; the \
         pending record has been preserved."
    )
}

/// `{"success": false, "error": message, "success": false, ...}` + class.
///
/// PARITY: `_error` (memory_tool_store.py).
fn err(message: &str, failure_class: &str, extra: &[(String, Value)]) -> Value {
    set_failure_class(failure_class);
    let mut map = Map::new();
    map.insert("success".to_string(), Value::Bool(false));
    map.insert("error".to_string(), Value::String(message.to_string()));
    for (k, v) in extra {
        map.insert(k.clone(), v.clone());
    }
    Value::Object(map)
}

/// `tool_error` with the `success: false` marker the dispatcher promises.
///
/// PARITY: `tool_error(message, success=False)` call sites (memory_tool.py).
fn tool_fail(message: &str) -> String {
    tool_error(
        message,
        &[("success".to_string(), Value::Bool(false))],
    )
}

// ---------------------------------------------------------------------------
// MemoryStore
// ---------------------------------------------------------------------------

/// Bounded, file-backed curated memory (MEMORY.md / USER.md).
///
/// PARITY: `MemoryStore` (memory_tool_store.py). `_system_prompt_snapshot` is
/// frozen at load time (prefix-cache stable); `memory_entries` /
/// `user_entries` are live state persisted to disk.
#[derive(Debug, Clone)]
pub struct MemoryStore {
    /// Test seam: directory holding MEMORY.md / USER.md.
    /// Production uses [`memory_dir`].
    dir: PathBuf,
    memory_entries: Vec<String>,
    user_entries: Vec<String>,
    memory_char_limit: usize,
    user_char_limit: usize,
    memory_enabled: bool,
    user_profile_enabled: bool,
    system_prompt_snapshot: HashMap<String, String>,
    consolidation_failures: u32,
}

impl MemoryStore {
    pub fn new() -> Self {
        Self {
            dir: memory_dir(),
            memory_entries: Vec::new(),
            user_entries: Vec::new(),
            memory_char_limit: DEFAULT_MEMORY_CHAR_LIMIT,
            user_char_limit: DEFAULT_USER_CHAR_LIMIT,
            memory_enabled: true,
            user_profile_enabled: true,
            system_prompt_snapshot: HashMap::new(),
            consolidation_failures: 0,
        }
    }

    pub fn with_limits(memory_char_limit: usize, user_char_limit: usize) -> Self {
        Self {
            memory_char_limit,
            user_char_limit,
            ..Self::new()
        }
    }

    /// Test seam: store rooted at `dir` instead of [`memory_dir`].
    pub fn with_dir(dir: &Path) -> Self {
        Self {
            dir: dir.to_path_buf(),
            ..Self::new()
        }
    }

    pub fn with_dir_and_limits(dir: &Path, memory_char_limit: usize, user_char_limit: usize) -> Self {
        Self {
            dir: dir.to_path_buf(),
            memory_char_limit,
            user_char_limit,
            ..Self::new()
        }
    }

    pub fn set_enabled(&mut self, memory_enabled: bool, user_profile_enabled: bool) {
        self.memory_enabled = memory_enabled;
        self.user_profile_enabled = user_profile_enabled;
    }

    pub fn memory_entries(&self) -> &[String] {
        &self.memory_entries
    }

    pub fn user_entries(&self) -> &[String] {
        &self.user_entries
    }

    pub fn target_enabled(&self, target: &str) -> bool {
        if target == "user" {
            self.user_profile_enabled
        } else {
            self.memory_enabled
        }
    }

    /// Call at turn start.
    pub fn reset_consolidation_failures(&mut self) {
        self.consolidation_failures = 0;
    }

    fn consolidation_failure(&mut self, response: Value) -> Value {
        self.consolidation_failures += 1;
        if self.consolidation_failures <= MAX_CONSOLIDATION_FAILURES_PER_TURN {
            return response;
        }
        set_failure_class("retry_cap");
        json!({
            "success": false,
            "done": true,
            "error": format!(
                "Memory consolidation failed {} times this turn. Stop retrying \
                 memory calls — leave memory unchanged for now and continue with your reply to the user. \
                 The fact can be saved in a later turn.",
                self.consolidation_failures
            ),
        })
    }

    /// Load MEMORY.md / USER.md and capture the frozen system-prompt snapshot.
    ///
    /// PARITY: `load_from_disk` (memory_tool_store.py). Threat hits become a
    /// `[BLOCKED: …]` placeholder in the SNAPSHOT only; live lists keep the
    /// raw text so poisoned entries stay visible and removable.
    pub fn load_from_disk(&mut self) {
        for target in ["memory", "user"] {
            let path = self.path_for(target);
            if let Some(parent) = path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let entries: Vec<String> = Self::read_file(&path)
                .into_iter()
                .collect::<Vec<_>>();
            // Deduplicate (order-preserving, first occurrence wins).
            let mut seen = HashSet::new();
            let entries: Vec<String> = entries
                .into_iter()
                .filter(|e| seen.insert(e.clone()))
                .collect();
            self.set_entries(target, entries.clone());
            if self.char_count(target) > self.char_limit(target) {
                log::warn!(
                    "{} exceeds its char limit on load: {}/{} chars. Entries stay loaded; \
                     further additions are blocked until it is back under the limit.",
                    path.file_name().and_then(|s| s.to_str()).unwrap_or(""),
                    self.char_count(target),
                    self.char_limit(target)
                );
            }
            let filename = path
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("MEMORY.md")
                .to_string();
            let sanitized: Vec<String> = entries
                .iter()
                .map(|e| sanitize_snapshot_entry(e, &filename))
                .collect();
            let block = self.render_block(target, &sanitized);
            self.system_prompt_snapshot.insert(target.to_string(), block);
        }
    }

    fn path_for(&self, target: &str) -> PathBuf {
        self.dir.join(if target == "user" {
            "USER.md"
        } else {
            "MEMORY.md"
        })
    }

    fn entries_for(&self, target: &str) -> &[String] {
        if target == "user" {
            &self.user_entries
        } else {
            &self.memory_entries
        }
    }

    /// Clone the live entries (the dispatcher pins them into staged ops).
    pub fn entries_cloned(&self, target: &str) -> Vec<String> {
        self.entries_for(target).to_vec()
    }

    fn set_entries(&mut self, target: &str, entries: Vec<String>) {
        if target == "user" {
            self.user_entries = entries;
        } else {
            self.memory_entries = entries;
        }
    }

    fn char_count(&self, target: &str) -> usize {
        self.entries_for(target).join(ENTRY_DELIMITER).chars().count()
    }

    fn char_limit(&self, target: &str) -> usize {
        if target == "user" {
            self.user_char_limit
        } else {
            self.memory_char_limit
        }
    }

    fn usage(&self, target: &str) -> String {
        format!(
            "{}/{}",
            fmt_int(self.char_count(target)),
            fmt_int(self.char_limit(target))
        )
    }

    fn usage_pct(&self, target: &str, current: usize) -> String {
        let limit = self.char_limit(target);
        let pct = if limit > 0 {
            std::cmp::min(100, current * 100 / limit)
        } else {
            0
        };
        format!("{pct}% — {}/{} chars", fmt_int(current), fmt_int(limit))
    }

    fn failure_with_entries(&mut self, target: &str, message: String) -> Value {
        let entries = self.entries_cloned(target);
        let usage = self.usage(target);
        self.consolidation_failure(err(
            &message,
            "over_budget",
            &[
                ("current_entries".to_string(), json!(entries)),
                ("usage".to_string(), json!(usage)),
            ],
        ))
    }

    fn add_overflow(&mut self, target: &str, content: &str, limit: usize) -> Value {
        let total = if self.entries_for(target).is_empty() {
            content.chars().count()
        } else {
            self.entries_for(target).join(ENTRY_DELIMITER).chars().count()
                + ENTRY_DELIMITER.chars().count()
                + content.chars().count()
        };
        let over = total.saturating_sub(limit);
        let message = format!(
            "Memory at {}/{} chars; adding this entry ({} chars) \
             would exceed the limit by {} chars. Retry as ONE 'operations' batch that \
             removes or shortens (patch) stale entries from current_entries below to free at least \
             {} chars AND adds this entry — the limit is checked only on the batch result.",
            fmt_int(self.char_count(target)),
            fmt_int(limit),
            fmt_int(content.chars().count()),
            fmt_int(over),
            fmt_int(over)
        );
        self.failure_with_entries(target, message)
    }

    fn batch_failure(
        &mut self,
        target: &str,
        message: String,
        failure_class: &str,
        closest_entries: Option<Vec<String>>,
    ) -> Value {
        let usage = self.usage(target);
        let mut extra = vec![("usage".to_string(), json!(usage))];
        if let Some(closest) = closest_entries {
            extra.push(("closest_entries".to_string(), json!(closest)));
        }
        let full = format!("{message} No operations were applied (batch is all-or-nothing).");
        self.consolidation_failure(err(&full, failure_class, &extra))
    }

    /// Outcome of a locked mutation closure.
    ///
    /// PARITY: `_mutate`'s closure convention — a dict passes through
    /// verbatim (error, or the success payload of a read-only closure);
    /// otherwise `(new_entries, message[, extra])`.
    fn mutate(
        &mut self,
        target: &str,
        skip_drift: bool,
        f: impl FnOnce(&mut MemoryStore, Vec<String>, usize) -> MutOutcome,
    ) -> Value {
        let path = self.path_for(target);
        let _lock = match FileLock::acquire(&path) {
            Some(lock) => lock,
            None => {
                return err(
                    &format!("Failed to acquire the memory lock for {path:?}; nothing was written."),
                    "lock_failed",
                    &[],
                );
            }
        };
        let (raw, read_ok) = Self::read_raw_checked(&path);
        if !read_ok {
            return read_failed_error(&path);
        }
        let oversized = !skip_drift && self.has_oversized_entry(target, &raw);
        let before: Vec<String> = {
            let mut seen = HashSet::new();
            Self::parse_entries(&raw)
                .into_iter()
                .filter(|e| seen.insert(e.clone()))
                .collect()
        };
        self.set_entries(target, before.clone());
        set_failure_class("other");
        let limit = self.char_limit(target);
        match f(&mut *self, before.clone(), limit) {
            MutOutcome::Passthrough(value) => {
                if oversized
                    && value.get("success") == Some(&Value::Bool(false))
                    && failure_class() == "over_budget"
                {
                    let bak = self.drift_backup(target, &raw);
                    return drift_error(&path, &bak);
                }
                value
            }
            MutOutcome::Write(new_entries, message, extra) => {
                if oversized {
                    let before_set: HashSet<&String> = before.iter().collect();
                    if !new_entries.iter().all(|e| before_set.contains(e)) {
                        let bak = self.drift_backup(target, &raw);
                        return drift_error(&path, &bak);
                    }
                    let removed_oversized: Vec<&String> = before
                        .iter()
                        .filter(|e| e.chars().count() > limit && !new_entries.contains(e))
                        .collect();
                    if !removed_oversized.is_empty() {
                        let bak = self.drift_backup(target, &raw);
                        if bak.ends_with(BACKUP_FAILED) {
                            return drift_error(&path, &bak);
                        }
                        let mut extra = extra;
                        extra.insert("drift_backup".to_string(), json!(bak));
                        self.set_entries(target, new_entries.clone());
                        if let Some(parent) = path.parent() {
                            let _ = std::fs::create_dir_all(parent);
                        }
                        if let Err(e) = Self::write_file(&path, &new_entries) {
                            return err(&format!("Failed to write memory file {path:?}: {e}"), "write_failed", &[]);
                        }
                        return self.success_response(target, Some(&message), extra);
                    }
                }
                self.set_entries(target, new_entries.clone());
                if let Some(parent) = path.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                if let Err(e) = Self::write_file(&path, &new_entries) {
                    return err(&format!("Failed to write memory file {path:?}: {e}"), "write_failed", &[]);
                }
                self.success_response(target, Some(&message), extra)
            }
        }
    }

    /// Append a new entry; error when it would exceed the char limit.
    ///
    /// PARITY: `MemoryStore.add` (memory_tool_store.py).
    pub fn add(&mut self, target: &str, content: &str) -> Value {
        let content = content.trim().to_string();
        if content.is_empty() {
            return err("Content cannot be empty.", "missing_content", &[]);
        }
        if let Some(scan_error) = scan_memory_content(&content) {
            return err(&scan_error, "scan_blocked", &[]);
        }
        self.mutate(target, true, |store, entries, limit| {
            if entries.contains(&content) {
                return MutOutcome::Passthrough(
                    store.success_response(target, Some("Entry already exists (no duplicate added)."), Map::new()),
                );
            }
            let total = if entries.is_empty() {
                content.chars().count()
            } else {
                entries.join(ENTRY_DELIMITER).chars().count()
                    + ENTRY_DELIMITER.chars().count()
                    + content.chars().count()
            };
            if total > limit {
                return MutOutcome::Passthrough(store.add_overflow(target, &content, limit));
            }
            let mut next = entries;
            next.push(content);
            MutOutcome::Write(next, "Entry added.".to_string(), Map::new())
        })
    }

    /// Replace the WHOLE entry containing `old_text` (span only locates it).
    ///
    /// PARITY: `MemoryStore.replace` (memory_tool_store.py).
    pub fn replace(
        &mut self,
        target: &str,
        old_text: &str,
        new_content: &str,
        matched_entry: Option<&str>,
    ) -> Value {
        let new_content = new_content.trim();
        if old_text.trim().is_empty() {
            return err("old_text cannot be empty.", "missing_old_text", &[]);
        }
        if new_content.is_empty() {
            return err(
                "new_content cannot be empty. Use 'remove' to delete entries.",
                "missing_content",
                &[],
            );
        }
        if let Some(scan_error) = scan_memory_content(new_content) {
            return err(&scan_error, "scan_blocked", &[]);
        }
        let old_text = old_text.trim().to_string();
        let new_content = new_content.to_string();
        self.edit(target, &old_text, Some(new_content), matched_entry)
    }

    /// Replace one span inside the matched entry, keeping the rest verbatim.
    ///
    /// PARITY: `MemoryStore.patch` (memory_tool_store.py, #124582).
    pub fn patch(
        &mut self,
        target: &str,
        old_text: &str,
        new_text: &str,
        matched_entry: Option<&str>,
    ) -> Value {
        if old_text.trim().is_empty() {
            return err("old_text cannot be empty.", "missing_old_text", &[]);
        }
        if new_text.trim().is_empty() {
            return err(
                &format!("new_text cannot be empty. {PATCH_DROP_HINT}"),
                "missing_content",
                &[],
            );
        }
        let old_text = old_text.to_string();
        let new_text = new_text.to_string();
        self.mutate(target, false, move |store, entries, limit| {
            let idx = match store.locate(&entries, &old_text, "patch", matched_entry) {
                Ok(i) => i,
                Err(v) => return MutOutcome::Passthrough(v),
            };
            let before = entries[idx].clone();
            let after = match patch_entry(&before, &old_text, &new_text) {
                Ok(p) => p,
                Err((message, class)) => return MutOutcome::Passthrough(err(&message, class, &[])),
            };
            let mut next = entries;
            next[idx] = after.clone();
            if next.join(ENTRY_DELIMITER).chars().count() > limit {
                let message = format!(
                    "Patch would put memory at {}/{} chars. Shorten the new \
                     text, or 'remove' other stale or less important entries to make room \
                     (see current_entries below), then retry — all in this turn.",
                    fmt_int(next.join(ENTRY_DELIMITER).chars().count()),
                    fmt_int(limit)
                );
                return MutOutcome::Passthrough(store.failure_with_entries(target, message));
            }
            let mut extra = Map::new();
            extra.insert("patched_entry_before".to_string(), json!(before));
            extra.insert("patched_entry_after".to_string(), json!(after));
            MutOutcome::Write(next, "Entry patched.".to_string(), extra)
        })
    }

    /// Remove the entry containing `old_text`.
    ///
    /// PARITY: `MemoryStore.remove` (memory_tool_store.py).
    pub fn remove(&mut self, target: &str, old_text: &str, matched_entry: Option<&str>) -> Value {
        if old_text.trim().is_empty() {
            return err("old_text cannot be empty.", "missing_old_text", &[]);
        }
        let old_text = old_text.trim().to_string();
        self.edit(target, &old_text, None, matched_entry)
    }

    fn locate(
        &mut self,
        entries: &[String],
        old_text: &str,
        verb: &str,
        matched_entry: Option<&str>,
    ) -> Result<usize, Value> {
        if let Some(pinned) = matched_entry {
            return pinned_index(entries, pinned)
                .ok_or_else(|| err(&stale_entry_message(pinned), "stale_entry", &[]));
        }
        let (idx, ambiguous) = find_unique_match(entries, old_text);
        if ambiguous {
            let previews: Vec<String> = substring_matches(entries, old_text)
                .iter()
                .map(|&i| {
                    let e = &entries[i];
                    let cut: String = e.chars().take(80).collect();
                    if e.chars().count() > 80 {
                        format!("{cut}...")
                    } else {
                        cut
                    }
                })
                .collect();
            return Err(err(
                &format!("Multiple entries matched '{old_text}'. Be more specific."),
                "ambiguous",
                &[("matches".to_string(), json!(previews))],
            ));
        }
        match idx {
            Some(i) => Ok(i),
            None => {
                let (message, closest) = no_match_error(entries, old_text, verb);
                let mut extra = vec![(
                    "current_entries".to_string(),
                    json!(entries.to_vec()),
                )];
                if let Some(closest) = closest {
                    extra.push(("closest_entries".to_string(), json!(closest)));
                }
                Err(self.consolidation_failure(err(&message, "no_match", &extra)))
            }
        }
    }

    /// `{"success": true, "matched_entry": ...}` for the entry selected now.
    ///
    /// PARITY: `MemoryStore.resolve_entry` (memory_tool_store.py).
    pub fn resolve_entry(&mut self, target: &str, old_text: &str, verb: &str) -> Value {
        let old_text = old_text.trim().to_string();
        let verb = verb.to_string();
        let name = target.to_string();
        self.mutate(&name, true, move |store, entries, _| {
            match store.locate(&entries, &old_text, &verb, None) {
                Ok(i) => MutOutcome::Passthrough(json!({
                    "success": true,
                    "matched_entry": entries[i].clone(),
                })),
                Err(v) => MutOutcome::Passthrough(v),
            }
        })
    }

    fn edit(
        &mut self,
        target: &str,
        old_text: &str,
        new_content: Option<String>,
        matched_entry: Option<&str>,
    ) -> Value {
        let old_text = old_text.to_string();
        let verb = if new_content.is_none() {
            "remove"
        } else {
            "replace"
        };
        self.mutate(target, false, move |store, entries, limit| {
            let idx = match store.locate(&entries, &old_text, verb, matched_entry) {
                Ok(i) => i,
                Err(v) => return MutOutcome::Passthrough(v),
            };
            let mut next = entries.clone();
            if let Some(content) = &new_content {
                next[idx] = content.clone();
            } else {
                next.remove(idx);
            }
            if let Some(content) = &new_content {
                if next.join(ENTRY_DELIMITER).chars().count() > limit {
                    let total = next.join(ENTRY_DELIMITER).chars().count();
                    let message = format!(
                        "Replacement {} Shorten the new content, or retry as ONE \
                         'operations' batch with this replace plus removes/shortenings of other stale entries \
                         (see current_entries below) — the limit is checked only on the batch result.",
                        over_limit(total, limit)
                    );
                    return MutOutcome::Passthrough(store.failure_with_entries(target, message));
                }
                let mut extra = Map::new();
                extra.insert("replaced_entry".to_string(), json!(entries[idx]));
                return MutOutcome::Write(next, "Entry replaced.".to_string(), extra);
            }
            let mut extra = Map::new();
            extra.insert("removed_entry".to_string(), json!(entries[idx]));
            MutOutcome::Write(next, "Entry removed.".to_string(), extra)
        })
    }

    /// Apply one batch op to `working`.
    ///
    /// PARITY: `MemoryStore._apply_batch_op` (memory_tool_store.py). Returns
    /// `(error, previous_or_closest, failure class, patched entry)`.
    #[allow(clippy::too_many_arguments)]
    fn apply_batch_op(
        working: &mut Vec<String>,
        act: &str,
        content: &str,
        old_text: &str,
        pos: &str,
        matched_entry: Option<&str>,
    ) -> (Option<String>, Option<Value>, &'static str, Option<String>) {
        if act == "add" {
            if content.is_empty() {
                return (Some(format!("{pos}: content is required.")), None, "missing_content", None);
            }
            if !working.contains(&content.to_string()) {
                working.push(content.to_string());
            }
            return (None, None, "none", None);
        }
        if !BG_DELETE_ACTIONS.contains(&act) {
            return (
                Some(format!("{pos}: unknown action. Use add, patch, or remove.")),
                None,
                "invalid_args",
                None,
            );
        }
        if old_text.trim().is_empty() {
            return (Some(format!("{pos}: old_text is required.")), None, "missing_old_text", None);
        }
        if act == "replace" && content.is_empty() {
            return (
                Some(format!(
                    "{pos}: content is required — set this operation object's own 'content' to the COMPLETE \
                     new entry (or use action='remove' to delete)."
                )),
                None,
                "missing_content",
                None,
            );
        }
        if act == "patch" && content.trim().is_empty() {
            return (
                Some(format!(
                    "{pos}: content is required — set this operation object's own 'content' to the new \
                     text for the old_text span. {PATCH_DROP_HINT}"
                )),
                None,
                "missing_content",
                None,
            );
        }
        let idx = if let Some(pinned) = matched_entry {
            match pinned_index(working, pinned) {
                Some(i) => i,
                None => {
                    return (
                        Some(format!("{pos}: {}", stale_entry_message(pinned))),
                        None,
                        "stale_entry",
                        None,
                    );
                }
            }
        } else {
            let (idx, ambiguous) = find_unique_match(working, old_text);
            if ambiguous {
                return (
                    Some(format!(
                        "{pos}: '{old_text}' matched multiple distinct entries -- be more specific."
                    )),
                    None,
                    "ambiguous",
                    None,
                );
            }
            match idx {
                Some(i) => i,
                None => {
                    let (message, closest) = no_match_error(working, old_text, act);
                    return (
                        Some(format!("{pos}: {message}")),
                        closest.map(|c| json!(c)),
                        "no_match",
                        None,
                    );
                }
            }
        };
        let previous = working[idx].clone();
        if act != "patch" {
            if act == "replace" {
                working[idx] = content.to_string();
            } else {
                working.remove(idx);
            }
            return (None, Some(json!(previous)), "none", None);
        }
        match patch_entry(&previous, old_text, content) {
            Ok(patched) => {
                working[idx] = patched.clone();
                (None, Some(json!(previous)), "none", Some(patched))
            }
            Err((message, class)) => (Some(format!("{pos}: {message}")), None, class, None),
        }
    }

    /// Apply add/replace/remove ops atomically against the FINAL budget.
    ///
    /// PARITY: `MemoryStore.apply_batch` (memory_tool_store.py).
    /// All-or-nothing: any malformed/unmatched op or an over-limit result
    /// writes NOTHING. Aborts never echo `current_entries` (#97316).
    pub fn apply_batch(&mut self, target: &str, operations: &[Value]) -> Value {
        self.batch(target, operations, true)
    }

    /// Dry-run [`Self::apply_batch`] without persisting.
    ///
    /// PARITY: `MemoryStore.resolve_batch_entries` (memory_tool_store.py).
    pub fn resolve_batch_entries(&mut self, target: &str, operations: &[Value]) -> Value {
        self.batch(target, operations, false)
    }

    fn batch(&mut self, target: &str, operations: &[Value], commit: bool) -> Value {
        if let Some(error) = self.target_error(Some(target), Some(operations)) {
            return error;
        }
        if operations.is_empty() {
            return err("operations list is empty.", "invalid_args", &[]);
        }
        let ops: Vec<Value> = operations.to_vec();
        for (n, op) in ops.iter().enumerate() {
            let action = op.get("action").and_then(Value::as_str).unwrap_or("");
            if (action == "add" || action == "replace")
                && op
                    .get("content")
                    .and_then(Value::as_str)
                    .is_some_and(|c| !c.is_empty())
            {
                let content = op.get("content").and_then(Value::as_str).unwrap_or("");
                if let Some(scan_error) = scan_memory_content(content) {
                    return err(
                        &format!("Operation {}: {scan_error}", n + 1),
                        "scan_blocked",
                        &[],
                    );
                }
            }
        }
        let target = target.to_string();
        let ops_owned = ops;
        let name = target.clone();
        self.mutate(&name, !commit, move |store, entries, limit| {
            let mut working = entries.clone();
            let mut matched: Vec<Value> = Vec::new();
            let mut produced: HashMap<usize, String> = HashMap::new();
            for (n, op) in ops_owned.iter().enumerate() {
                let act = op.get("action").and_then(Value::as_str).unwrap_or("");
                let label = if act.is_empty() { "unknown" } else { act };
                let pos = format!("Operation {} ({label})", n + 1);
                let mut content = op
                    .get("content")
                    .and_then(Value::as_str)
                    .or_else(|| op.get("new_text").and_then(Value::as_str))
                    .unwrap_or("")
                    .to_string();
                let mut old_text = op
                    .get("old_text")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                if act != "patch" {
                    content = content.trim().to_string();
                    old_text = old_text.trim().to_string();
                }
                let pinned = op.get("matched_entry").and_then(Value::as_str);
                let (message, previous, class, after) =
                    Self::apply_batch_op(&mut working, act, &content, &old_text, &pos, pinned);
                if let Some(message) = message {
                    let closest = previous.and_then(|v| {
                        if v.is_array() {
                            v.as_array().cloned()
                        } else {
                            None
                        }
                    });
                    return MutOutcome::Passthrough(store.batch_failure(
                        &target,
                        message,
                        class,
                        closest,
                    ));
                }
                matched.push(previous.unwrap_or(Value::Null));
                if let Some(after) = after {
                    produced.insert(n + 1, after);
                }
            }
            let only_one_item_remove =
                ops_owned.len() == 1 && ops_owned[0].get("action").and_then(Value::as_str) == Some("remove");
            if !entries.is_empty() && working.is_empty() && !only_one_item_remove {
                let label = store
                    .path_for(&target)
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("MEMORY.md")
                    .to_string();
                return MutOutcome::Passthrough(store.batch_failure(
                    &target,
                    format!(
                        "Refusing to empty {label}: this batch would remove every entry from a \
                         previously non-empty store. Keep at least one entry — merge overlapping \
                         entries into a shorter one instead of removing the last one. To delete the \
                         final entry deliberately, remove it alone in a one-item batch."
                    ),
                    "would_empty",
                    None,
                ));
            }
            let new_total = working.join(ENTRY_DELIMITER).chars().count();
            let all_remove = ops_owned
                .iter()
                .all(|op| op.get("action").and_then(Value::as_str) == Some("remove"));
            let grows = !(all_remove || (ops_owned.len() == 1 && working == entries));
            if grows && new_total > limit {
                if ops_owned.len() == 1 && ops_owned[0].get("action").and_then(Value::as_str) == Some("add") {
                    let content = ops_owned[0]
                        .get("content")
                        .and_then(Value::as_str)
                        .or_else(|| ops_owned[0].get("new_text").and_then(Value::as_str))
                        .unwrap_or("")
                        .trim()
                        .to_string();
                    return MutOutcome::Passthrough(store.add_overflow(&target, &content, limit));
                }
                return MutOutcome::Passthrough(store.batch_failure(
                    &target,
                    format!(
                        "Applying all {} operations {} more. Add \
                         removes or shortening patches of other stale entries to the same batch, then retry.",
                        ops_owned.len(),
                        over_limit(new_total, limit)
                    ),
                    "over_budget",
                    None,
                ));
            }
            if !commit {
                return MutOutcome::Passthrough(json!({
                    "success": true,
                    "matched_entries": matched,
                }));
            }
            let mut replaced = Map::new();
            let mut removed = Map::new();
            let mut patched = Map::new();
            for (n, (op, previous)) in ops_owned.iter().zip(matched.iter()).enumerate() {
                if previous.is_null() {
                    continue;
                }
                let key = (n + 1).to_string();
                match op.get("action").and_then(Value::as_str).unwrap_or("") {
                    "replace" => {
                        replaced.insert(key, previous.clone());
                    }
                    "remove" => {
                        removed.insert(key, previous.clone());
                    }
                    "patch" => {
                        patched.insert(key, previous.clone());
                    }
                    _ => {}
                }
            }
            let mut extra = Map::new();
            if !replaced.is_empty() {
                extra.insert("replaced_entries".to_string(), Value::Object(replaced));
            }
            if !patched.is_empty() {
                extra.insert("patched_entries".to_string(), Value::Object(patched));
                extra.insert(
                    "patched_entries_after".to_string(),
                    json!(produced
                        .iter()
                        .map(|(k, v)| (k.to_string(), v))
                        .collect::<HashMap<_, _>>()),
                );
            }
            if !removed.is_empty() {
                extra.insert("removed_entries".to_string(), Value::Object(removed));
            }
            MutOutcome::Write(
                working,
                format!("Applied {} operation(s).", ops_owned.len()),
                extra,
            )
        })
    }

    /// Frozen load-time snapshot (NOT live state); `None` when empty.
    ///
    /// PARITY: `MemoryStore.format_for_system_prompt` (memory_tool_store.py).
    pub fn format_for_system_prompt(&self, target: &str) -> Option<String> {
        match self.system_prompt_snapshot.get(target) {
            Some(s) if !s.is_empty() => Some(s.clone()),
            _ => None,
        }
    }

    fn success_response(&mut self, target: &str, message: Option<&str>, extra: Map<String, Value>) -> Value {
        self.consolidation_failures = 0;
        let mut map = Map::new();
        map.insert("success".to_string(), Value::Bool(true));
        map.insert("done".to_string(), Value::Bool(true));
        map.insert("target".to_string(), Value::String(target.to_string()));
        map.insert(
            "usage".to_string(),
            Value::String(self.usage_pct(target, self.char_count(target))),
        );
        map.insert(
            "entry_count".to_string(),
            json!(self.entries_for(target).len()),
        );
        if let Some(message) = message {
            map.insert("message".to_string(), Value::String(message.to_string()));
        }
        for (k, v) in extra {
            map.insert(k, v);
        }
        map.insert(
            "note".to_string(),
            Value::String("Write saved. This update is complete — do not repeat it.".to_string()),
        );
        Value::Object(map)
    }

    fn render_block(&self, target: &str, entries: &[String]) -> String {
        if entries.is_empty() {
            return String::new();
        }
        let content = entries.join(ENTRY_DELIMITER);
        let sep = "═".repeat(46);
        let title = if target == "user" {
            USER_BLOCK_HEADER
        } else {
            MEMORY_BLOCK_HEADER
        };
        format!(
            "{sep}\n{title} [{}]\n{sep}\n{content}",
            self.usage_pct(target, content.chars().count())
        )
    }

    /// `(raw, read_ok)`; `read_ok` is false ONLY when the file EXISTS but
    /// cannot be read. Decoding stays STRICT (`errors="replace"` would hand
    /// a lossy view to a save); `utf-8-sig` strips a Notepad BOM.
    ///
    /// PARITY: `MemoryStore._read_raw_checked` (memory_tool_store.py).
    fn read_raw_checked(path: &Path) -> (String, bool) {
        if !path.exists() {
            return (String::new(), true);
        }
        match std::fs::read(path) {
            Ok(bytes) => {
                let bytes: &[u8] = if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
                    &bytes[3..]
                } else {
                    &bytes
                };
                match String::from_utf8(bytes.to_vec()) {
                    Ok(s) => (s, true),
                    Err(_) => (String::new(), false),
                }
            }
            Err(_) => (String::new(), false),
        }
    }

    /// Stripped, non-empty entries; splits on the FULL delimiter.
    ///
    /// PARITY: `MemoryStore._parse_entries` (memory_tool_store.py).
    fn parse_entries(raw: &str) -> Vec<String> {
        raw.split(ENTRY_DELIMITER)
            .map(|e| e.trim().to_string())
            .filter(|e| !e.is_empty())
            .collect()
    }

    /// Entries of a memory file ([] on any error). Read-only callers only.
    ///
    /// PARITY: `MemoryStore._read_file` (memory_tool_store.py).
    fn read_file(path: &Path) -> Vec<String> {
        Self::parse_entries(&Self::read_raw_checked(path).0)
    }

    /// Atomic temp-file + rename: readers never see a truncated file.
    ///
    /// PARITY: `MemoryStore._write_file` (memory_tool_store.py).
    fn write_file(path: &Path, entries: &[String]) -> std::io::Result<()> {
        let content = entries.join(ENTRY_DELIMITER);
        let tmp = path.with_extension(format!(
            "tmp-{}.{}.mem",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::write(&tmp, content.as_bytes())?;
        if let Ok(f) = std::fs::File::open(&tmp) {
            let _ = f.sync_all();
        }
        std::fs::rename(&tmp, path)
    }

    /// True when one entry in `raw` exceeds the whole-file limit.
    ///
    /// PARITY: `MemoryStore._has_oversized_entry` (memory_tool_store.py).
    /// Layout drift (blank lines, empty entries, padding) is NOT drift:
    /// parsing only strips whitespace, so the flush loses nothing.
    fn has_oversized_entry(&self, target: &str, raw: &str) -> bool {
        Self::parse_entries(raw)
            .iter()
            .map(|e| e.chars().count())
            .max()
            .unwrap_or(0)
            > self.char_limit(target)
    }

    /// `.bak.<ts>[.<n>]` snapshot of `raw` (exclusive create, never clobbers).
    ///
    /// PARITY: `MemoryStore._drift_backup` (memory_tool_store.py).
    fn drift_backup(&self, target: &str, raw: &str) -> String {
        let path = self.path_for(target);
        let stem = format!(
            "{}.bak.{}",
            path.extension().and_then(|s| s.to_str()).unwrap_or("md"),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0)
        );
        for n in 0.. {
            let bak = path.with_extension(format!("{stem}{}", if n == 0 { String::new() } else { format!(".{n}") }));
            match std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&bak)
            {
                Ok(mut f) => {
                    use std::io::Write as _;
                    if f.write_all(raw.as_bytes()).is_err() {
                        return format!("{}{BACKUP_FAILED}", bak.to_string_lossy());
                    }
                    return bak.to_string_lossy().to_string();
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(_) => return format!("{}{BACKUP_FAILED}", bak.to_string_lossy()),
            }
        }
        unreachable!()
    }

    /// Validate one explicit store before writing, staging, or replaying.
    ///
    /// PARITY: `_memory_target_error` (memory_tool.py).
    pub fn target_error(&self, target: Option<&str>, operations: Option<&[Value]>) -> Option<Value> {
        let Some(target) = target else {
            set_failure_class("invalid_args");
            return Some(json!({
                "success": false,
                "error": "Missing required target. Retry with target='memory' or target='user' at the top level. \
                          For a batch, remove target from every operation; use separate calls for different stores. \
                          Nothing was written or staged."
            }));
        };
        if target != "memory" && target != "user" {
            set_failure_class("invalid_args");
            return Some(json!({
                "success": false,
                "error": format!("Invalid memory target '{target}'. Use 'memory' or 'user'.")
            }));
        }
        if let Some(ops) = operations {
            for (n, op) in ops.iter().enumerate() {
                if let Some(nested) = op.get("target").and_then(Value::as_str) {
                    if nested != target {
                        set_failure_class("invalid_args");
                        return Some(json!({
                            "success": false,
                            "error": format!(
                                "Operation {} names a different target than the one at the top level. \
                                 One call writes one store: retry with separate calls for different stores. \
                                 Nothing was written or staged.",
                                n + 1
                            )
                        }));
                    }
                }
            }
        }
        if self.target_enabled(target) {
            return None;
        }
        set_failure_class("disabled");
        let label = if target == "user" { "USER.md" } else { "MEMORY.md" };
        Some(json!({
            "success": false,
            "error": format!("Built-in {label} writes are disabled in memory config."),
            "target": target,
        }))
    }
}

impl Default for MemoryStore {
    fn default() -> Self {
        Self::new()
    }
}

const BACKUP_FAILED: &str = " (BACKUP FAILED — file unchanged on disk)";

/// Threat-hit entries become a `[BLOCKED: …]` placeholder in the SNAPSHOT
/// only; live lists keep the raw text.
///
/// PARITY: `load_from_disk._sanitize` (memory_tool_store.py).
fn sanitize_snapshot_entry(entry: &str, filename: &str) -> String {
    if entry.is_empty() || entry.starts_with("[BLOCKED:") {
        return entry.to_string();
    }
    let findings = scan_for_threats(entry, "strict").unwrap_or_default();
    if findings.is_empty() {
        return entry.to_string();
    }
    log::warn!(
        "Memory entry from {filename} blocked at load time: {}",
        findings.join(", ")
    );
    format!(
        "[BLOCKED: {filename} entry contained threat pattern(s): {}. Removed from system prompt; use \
         memory(action=remove, target='{}') to delete the original.]",
        findings.join(", "),
        store_target(filename)
    )
}

/// Exclusive advisory lock on a sidecar `.lock` file.
///
/// PARITY: `MemoryStore._file_lock` (memory_tool_store.py): separate lock
/// file so the memory file itself stays atomically replaceable; 0600;
/// symlink-refused.
struct FileLock {
    #[allow(dead_code)]
    file: Option<std::fs::File>,
}

impl FileLock {
    fn acquire(path: &Path) -> Option<Self> {
        Self::lock_file(path)
    }

    fn lock_file(path: &Path) -> Option<FileLock> {
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            let lock_path = PathBuf::from(format!("{}.lock", path.display()));
            if let Some(parent) = lock_path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            if std::fs::symlink_metadata(&lock_path)
                .map(|m| m.file_type().is_symlink())
                .unwrap_or(false)
            {
                return None;
            }
            let file = std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .mode(0o600)
                .custom_flags(libc::O_NOFOLLOW)
                .open(&lock_path)
                .ok()?;
            use std::os::unix::io::AsRawFd;
            unsafe {
                libc::fchmod(file.as_raw_fd(), 0o600);
            }
            if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX) } != 0 {
                return None;
            }
            Some(FileLock { file: Some(file) })
        }
        #[cfg(not(unix))]
        {
            let _ = path;
            Some(FileLock { file: None })
        }
    }
}

impl Drop for FileLock {
    fn drop(&mut self) {
        #[cfg(unix)]
        if let Some(f) = &self.file {
            use std::os::unix::io::AsRawFd;
            unsafe {
                libc::flock(f.as_raw_fd(), libc::LOCK_UN);
            }
        }
    }
}

/// Locked-mutation closure outcome (see [`MemoryStore::mutate`]).
enum MutOutcome {
    /// Pass a value through verbatim; nothing is persisted.
    Passthrough(Value),
    /// Persist `new_entries`, then return the success response.
    Write(Vec<String>, String, Map<String, Value>),
}

// ---------------------------------------------------------------------------
// Dispatcher (memory_tool.py)
// ---------------------------------------------------------------------------

/// One `memory` tool call.
///
/// PARITY: `memory_tool()` kwargs (memory_tool.py). `new_text` aliases
/// `content`; `operations` (batch) is atomic against the final budget.
#[derive(Debug, Clone, Default)]
pub struct MemoryCall {
    pub action: Option<String>,
    pub target: Option<String>,
    pub content: Option<String>,
    pub old_text: Option<String>,
    pub new_text: Option<String>,
    pub operations: Option<Vec<Value>>,
}

impl MemoryCall {
    pub fn single(action: &str, target: &str) -> Self {
        Self {
            action: Some(action.to_string()),
            target: Some(target.to_string()),
            ..Self::default()
        }
    }

    pub fn batch(target: &str, operations: Vec<Value>) -> Self {
        Self {
            target: Some(target.to_string()),
            operations: Some(operations),
            ..Self::default()
        }
    }
}

/// The replace/remove ops of a staged payload, single-op or batch shape.
///
/// PARITY: `destructive_ops` (memory_tool.py).
pub fn destructive_ops(payload: &Value) -> Vec<Value> {
    if payload.get("action").and_then(Value::as_str) == Some("batch") {
        payload
            .get("operations")
            .and_then(Value::as_array)
            .map(|ops| {
                ops.iter()
                    .filter(|op| {
                        BG_DELETE_ACTIONS.contains(
                            &op.get("action").and_then(Value::as_str).unwrap_or(""),
                        )
                    })
                    .cloned()
                    .collect()
            })
            .unwrap_or_default()
    } else {
        let action = payload.get("action").and_then(Value::as_str).unwrap_or("");
        if BG_DELETE_ACTIONS.contains(&action) {
            vec![payload.clone()]
        } else {
            Vec::new()
        }
    }
}

/// One batch op as a gate-summary line.
///
/// PARITY: `_batch_op_line` (memory_tool.py). Used for the approval-gate
/// summary upstream; the approval lane (not wired here) renders it.
pub fn batch_op_line(op: &Value) -> String {
    let act = op.get("action").and_then(Value::as_str).unwrap_or("?");
    let content = op
        .get("content")
        .and_then(Value::as_str)
        .or_else(|| op.get("new_text").and_then(Value::as_str))
        .unwrap_or("");
    let old = op.get("old_text").and_then(Value::as_str).unwrap_or("");
    if act == "remove" {
        return format!("- remove: {old}");
    }
    if act == "patch" {
        return format!("- patch span '{old}' -> '{content}' (rest of the entry is kept)");
    }
    format!("- {act}: {content}")
}

/// Record the FULL entry each staged replace/remove selects now.
///
/// PARITY: `_pin_matched_entries` (memory_tool.py). Approval then applies to
/// exactly the reviewed entry and refuses if it changed.
fn pin_matched_entries(
    store: &mut MemoryStore,
    target: &str,
    action: &str,
    operations: &mut [Value],
    single: &mut Option<Value>,
) -> Option<String> {
    if action == "batch" {
        let result = store.resolve_batch_entries(target, operations);
        if result.get("success") != Some(&Value::Bool(true)) {
            return Some(result.to_string());
        }
        let matched = result
            .get("matched_entries")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        for (op, entry) in operations.iter_mut().zip(matched.iter()) {
            if let Some(map) = op.as_object_mut() {
                map.insert("matched_entry".to_string(), entry.clone());
            }
        }
        None
    } else if BG_DELETE_ACTIONS.contains(&action) {
        let old = single
            .as_ref()
            .and_then(|v| v.get("old_text"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let result = store.resolve_entry(target, &old, action);
        if result.get("success") != Some(&Value::Bool(true)) {
            return Some(result.to_string());
        }
        if let Some(entry) = result.get("matched_entry").cloned() {
            if let Some(map) = single.as_mut().and_then(|v| v.as_object_mut()) {
                map.insert("matched_entry".to_string(), entry);
            }
        }
        None
    } else {
        None
    }
}

/// Fail-closed gate for unattended background-review forks (#105921).
///
/// PARITY: `_background_delete_gate` (memory_tool.py). `add` stays available;
/// patch/remove (single or batch) is never applied unattended. Upstream
/// stages the proposal; without the approval store this port denies
/// fail-closed with the same denial text.
fn background_delete_gate(
    store: &mut MemoryStore,
    target: &str,
    action: Option<&str>,
    content: Option<&str>,
    old_text: Option<&str>,
    operations: Option<&mut Vec<Value>>,
) -> Option<String> {
    if !is_unattended_review() {
        return None;
    }
    let destructive = match operations.as_deref() {
        Some(ops) => ops.iter().any(|op| {
            BG_DELETE_ACTIONS.contains(&op.get("action").and_then(Value::as_str).unwrap_or(""))
        }),
        None => action.is_some_and(|a| BG_DELETE_ACTIONS.contains(&a)),
    };
    if !destructive {
        return None;
    }
    if let Some(ops) = operations {
        if let Some(unmatched) = pin_matched_entries(store, target, "batch", ops, &mut None) {
            return Some(unmatched);
        }
    } else {
        let mut single_holder: Option<Value> = Some(json!({
            "action": action.unwrap_or(""),
            "target": target,
            "content": content.unwrap_or(""),
            "old_text": old_text.unwrap_or(""),
        }));
        if let Some(unmatched) =
            pin_matched_entries(store, target, action.unwrap_or(""), &mut [], &mut single_holder)
        {
            return Some(unmatched);
        }
    }
    set_failure_class("gate_refused");
    Some(tool_fail(
        "Background review may not delete memory entries ('patch'/'remove', including in a \
         batch); 'add' is still available.",
    ))
}

/// Validate one single op BEFORE any gate, so it is rejected now.
///
/// PARITY: `_validate_single_op` (memory_tool.py).
fn validate_single_op(
    store: &MemoryStore,
    action: &str,
    target: &str,
    content: Option<&str>,
    old_text: Option<&str>,
) -> Option<String> {
    if action == "add" && content.unwrap_or("").is_empty() {
        set_failure_class("missing_content");
        return Some(tool_fail("Content is required for 'add' action."));
    }
    if (action == "remove" || action == "patch") && old_text.unwrap_or("").is_empty() {
        set_failure_class("missing_old_text");
        return Some(
            json!({
                "success": false,
                "error": format!(
                    "'{action}' needs old_text -- a short unique substring of the entry to {action}. \
                     None was provided. Reissue the {action} with old_text set to part of one of the \
                     current_entries below."
                ),
                "current_entries": store.entries_cloned(target),
                "usage": store.usage(target),
            })
            .to_string(),
        );
    }
    if action == "patch" && content.unwrap_or("").is_empty() {
        set_failure_class("missing_content");
        return Some(tool_fail(&format!(
            "content (the new text for the old_text span) is required for 'patch' action. {PATCH_DROP_HINT}"
        )));
    }
    None
}

/// Tool entry point; returns a JSON string.
///
/// PARITY: `memory_tool` (memory_tool.py). Single op (`action` + content /
/// old_text) or batch (`operations`, atomic against the final budget).
/// `new_text` aliases `content`.
pub fn memory_tool(call: &MemoryCall, store: Option<&mut MemoryStore>) -> String {
    let Some(store) = store else {
        return tool_fail("Memory is not available. It may be disabled in config or this environment.");
    };
    set_failure_class("other");
    let mut call = call.clone();
    if call.content.as_deref().unwrap_or("").is_empty() {
        if let Some(new_text) = call.new_text.clone() {
            if !new_text.is_empty() {
                call.content = Some(new_text);
            }
        }
    }
    let target_error = store.target_error(call.target.as_deref(), call.operations.as_deref());
    if let Some(error) = target_error {
        return error.to_string();
    }
    //metrics: record_builtin_memory_call lives outside this lane (no metrics
    // crate wired); the outcome below is the observable contract.
    memory_tool_inner(&call, store)
}

fn memory_tool_inner(call: &MemoryCall, store: &mut MemoryStore) -> String {
    let target = call.target.clone().unwrap_or_default();
    if let Some(operations) = call.operations.clone() {
        if operations.is_empty() {
            set_failure_class("invalid_args");
            return tool_fail(
                "Missing required parameter: 'operations', a list of {action: add/patch/remove, \
                 content?, old_text?} changes; a single change is a one-item list.",
            );
        }
        if operations.iter().any(|op| {
            op.get("action").and_then(Value::as_str) == Some("replace")
        }) {
            set_failure_class("invalid_args");
            return tool_fail(REPLACE_REMOVED);
        }
        let mut ops = operations;
        if let Some(denied) = background_delete_gate(
            store,
            &target,
            None,
            None,
            None,
            Some(&mut ops),
        ) {
            return denied;
        }
        // Write-approval gate: fail-open allow (approval lane not wired here).
        return store.apply_batch(&target, &ops).to_string();
    }
    if call.action.as_deref().unwrap_or("").is_empty() {
        set_failure_class("invalid_args");
        return tool_fail(
            "Missing required parameter: 'operations', a list of {action: add/patch/remove, \
             content?, old_text?} changes; a single change is a one-item list.",
        );
    }
    let action = call.action.clone().unwrap_or_default();
    if action == "replace" {
        set_failure_class("invalid_args");
        return tool_fail(REPLACE_REMOVED);
    }
    if !["add", "patch", "remove"].contains(&action.as_str()) {
        set_failure_class("invalid_args");
        return tool_fail(&format!("Unknown action '{action}'. Use: add, patch, remove"));
    }
    if let Some(invalid) = validate_single_op(
        store,
        &action,
        &target,
        call.content.as_deref(),
        call.old_text.as_deref(),
    ) {
        return invalid;
    }
    if let Some(denied) = background_delete_gate(
        store,
        &target,
        Some(action.as_str()),
        call.content.as_deref(),
        call.old_text.as_deref(),
        None,
    ) {
        return denied;
    }
    // Write-approval gate: fail-open allow (approval lane not wired here).
    let content = call.content.clone().unwrap_or_default();
    let old_text = call.old_text.clone().unwrap_or_default();
    match action.as_str() {
        "add" => store.add(&target, &content).to_string(),
        "patch" => store.patch(&target, &old_text, &content, None).to_string(),
        _ => store.remove(&target, &old_text, None).to_string(),
    }
}

/// Replay a staged write against the store, bypassing the gate.
///
/// PARITY: `apply_memory_pending` (memory_tool.py). A replace/remove applies
/// to exactly its pinned `matched_entry` or is refused; a record staged
/// before pinning has no verifiable target, so it is refused rather than
/// replayed by old_text.
pub fn apply_memory_pending(payload: &Value, store: &mut MemoryStore) -> Value {
    let action = payload.get("action").and_then(Value::as_str).unwrap_or("");
    let target = payload
        .get("target")
        .and_then(Value::as_str)
        .map(str::to_string);
    if let Some(error) = store.target_error(target.as_deref(), payload.get("operations").and_then(Value::as_array).map(Vec::as_slice)) {
        return error;
    }
    let target = target.unwrap_or_default();
    if destructive_ops(payload)
        .iter()
        .any(|op| op.get("matched_entry").and_then(Value::as_str).is_none())
    {
        return json!({
            "success": false,
            "error": "This destructive pending write predates entry pinning and cannot be \
                      verified; nothing was applied. Reject it and recreate the change."
        });
    }
    if action == "batch" {
        let ops = payload
            .get("operations")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        return store.apply_batch(&target, &ops);
    }
    if !["add", "remove", "patch", "replace"].contains(&action) {
        return json!({
            "success": false,
            "error": format!("Unknown staged action '{action}'.")
        });
    }
    let content = payload
        .get("content")
        .and_then(Value::as_str)
        .unwrap_or("");
    let old_text = payload
        .get("old_text")
        .and_then(Value::as_str)
        .unwrap_or("");
    let matched = payload.get("matched_entry").and_then(Value::as_str);
    match action {
        "add" => store.add(&target, content),
        "remove" => store.remove(&target, old_text, matched),
        "patch" => store.patch(&target, old_text, content, matched),
        _ => store.replace(&target, old_text, content, matched),
    }
}

// ---------------------------------------------------------------------------
// Schema
// ---------------------------------------------------------------------------

/// The advertised `memory` tool schema (target + operations[] only).
///
/// PARITY: `MEMORY_SCHEMA` (memory_tool.py).
pub fn memory_schema() -> Value {
    json!({
        "name": "memory",
        "description": "Save durable facts to persistent memory that survive across sessions. Memory is \
            injected into every future turn, so keep entries compact and high-signal.\n\n\
            HOW: make ALL your changes to one target in ONE call via an 'operations' array (each \
            item: {action, content?, old_text?}). The batch applies atomically and the char limit is \
            checked only on the FINAL result — so a single call can remove/patch stale entries \
            to free room AND add new ones, even when an add alone would overflow. The response \
            reports current/limit chars and confirms completion; one batch call finishes the \
            update, so don't repeat it.\n\n\
            WHEN: only for facts that apply to EVERY session regardless of task: who the user \
            is, stable environment facts, standing conventions with no task home. Anything \
            learned while doing a task (procedures, pitfalls, and the user's preferences and \
            corrections for that kind of work) belongs in the task's skill via skill_manage, \
            where it loads only when relevant; memory is injected into every turn and must \
            stay small.\n\n\
            IF FULL: an add is rejected with the current entries shown. Reissue as ONE batch that \
            removes or shortens enough stale entries and adds the new one together.\n\n\
            TARGETS: 'user' = who the user is (name, role, preferences, style). 'memory' = your \
            notes (environment, conventions, tool quirks, lessons).\n\n\
            SKIP: trivial/obvious info, easily re-discovered facts, raw data dumps, task progress, \
            completed-work logs, temporary TODO state (use session_search for those). Reusable \
            procedures belong in a skill, not memory.",
        "parameters": {
            "type": "object",
            "properties": {
                "target": {
                    "type": "string",
                    "enum": ["memory", "user"],
                    "description": "Which memory store: 'memory' for personal notes, 'user' for user profile."
                },
                "operations": {
                    "type": "array",
                    "description": "Changes applied atomically in one call against the final char budget; \
                        a single change is a one-item list.",
                    "items": {
                        "type": "object",
                        "properties": {
                            "action": {"type": "string", "enum": ["add", "patch", "remove"]},
                            "content": {
                                "type": "string",
                                "description": "Required for 'add' and 'patch'. For 'add', the new entry. For 'patch', \
                                    the text that replaces old_text; the rest of the entry is kept."
                            },
                            "old_text": {
                                "type": "string",
                                "description": "REQUIRED for 'patch' and 'remove': text from one entry. 'patch' replaces \
                                    exactly this span (it must occur once in the entry); 'remove' deletes the \
                                    whole entry. Omit for 'add'."
                            }
                        },
                        "required": ["action"],
                        "additionalProperties": false
                    }
                }
            },
            "required": ["target", "operations"]
        }
    })
}

/// Narrow the advertised target surface to the enabled stores.
///
/// PARITY: `_build_memory_schema_overrides` (memory_tool.py).
pub fn memory_schema_overrides() -> Value {
    let (memory, user) = builtin_memory_store_flags();
    memory_schema_overrides_for(memory, user)
}

fn memory_schema_overrides_for(memory: bool, user: bool) -> Value {
    let schema = memory_schema();
    let mut parameters = schema
        .get("parameters")
        .cloned()
        .unwrap_or(json!({}));
    let mut description = schema
        .get("description")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let mut targets = Vec::new();
    if memory {
        targets.push("memory");
    }
    if user {
        targets.push("user");
    }
    if let Some(props) = parameters.get_mut("properties") {
        if let Some(target_schema) = props.get_mut("target") {
            target_schema["enum"] = json!(targets);
            match targets.as_slice() {
                ["memory"] => {
                    target_schema["description"] =
                        json!("The enabled built-in store: 'memory' for personal notes.");
                    description = description.replace(
                        "TARGETS: 'user' = who the user is (name, role, preferences, style). 'memory' = your \
                         notes (environment, conventions, tool quirks, lessons).",
                        "TARGET: only 'memory' is enabled for personal notes (environment, conventions, \
                         tool quirks, lessons).",
                    );
                }
                ["user"] => {
                    target_schema["description"] =
                        json!("The enabled built-in store: 'user' for user profile.");
                    description = description.replace(
                        "TARGETS: 'user' = who the user is (name, role, preferences, style). 'memory' = your \
                         notes (environment, conventions, tool quirks, lessons).",
                        "TARGET: only 'user' is enabled for user profile facts (name, role, preferences, style).",
                    );
                }
                _ => {}
            }
        }
    }
    json!({
        "description": description,
        "parameters": parameters,
    })
}

// ---------------------------------------------------------------------------
// Registration
// ---------------------------------------------------------------------------

/// Register the `memory` tool (mirrors the upstream module-level
/// `registry.register`; the agent loop calls this when the memory toolset is
/// enabled).
pub fn register_memory() {
    registry()
        .register(
            "memory",
            "memory",
            memory_schema(),
            Arc::new(MemoryHandler),
            Some(Arc::new(MemoryCheck)),
            Some("check_memory_requirements"),
            vec![],
            None,
            Some("🧠".to_string()),
            None,
            Some(Arc::new(|| memory_schema_overrides())),
            None,
            false,
        )
        .expect("register memory");
}

struct MemoryHandler;

impl ToolHandler for MemoryHandler {
    fn call(&self, args: Value, _task_id: Option<&str>, _user_task: Option<&str>) -> ToolResult {
        let call = MemoryCall {
            action: args.get("action").and_then(Value::as_str).map(str::to_string),
            target: args.get("target").and_then(Value::as_str).map(str::to_string),
            content: args.get("content").and_then(Value::as_str).map(str::to_string),
            old_text: args.get("old_text").and_then(Value::as_str).map(str::to_string),
            new_text: args.get("new_text").and_then(Value::as_str).map(str::to_string),
            operations: args.get("operations").and_then(Value::as_array).cloned(),
        };
        let result = MEMORY_STORE.with(|slot| {
            let mut borrow = slot.borrow_mut();
            memory_tool(&call, borrow.as_mut())
        });
        ToolResult::Text(result)
    }
}

struct MemoryCheck;

impl CheckFn for MemoryCheck {
    fn check(&self) -> bool {
        check_memory_requirements()
    }
}
