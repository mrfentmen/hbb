//! Write-approval gate + pending store for memory and skill writes.
//!
//! PARITY: `approval/write_approval.py` @ a6d60ed (whole module, 416 lines).
//!
//! SHIM: upstream `tools/write_approval.py` (34 LOC) is a generated shim that
//! forwards to `approval.write_approval`; this module ports the real target
//! (`approval/write_approval.py`), not the shim.
//!
//! PORT SEAMS (documented divergences):
//! - Config: upstream reads `hermes_cli.config.load_config()` / `cfg_get`.
//!   That CLI-owned reader is out of this lane, so `write_approval_enabled`
//!   reads `<HERMES_HOME>/config.yaml` through
//!   `hermes_utils::yaml::fast_safe_load` (same fail-closed rule: any
//!   unset/invalid value means gate off). `enabled_in_config` is the pure
//!   seam tests pin.
//! - Origin: `current_origin` delegates to
//!   `crate::skill_provenance::get_current_write_origin` (the same
//!   foreground/background_review ContextVar the background review fork
//!   sets upstream via `tools.skill_provenance`).
//! - Inline prompt: upstream calls the per-thread CLI approval callback from
//!   `tools.terminal_tool` with `approval.prompt.callback_accepts`
//!   introspection for the `title` kwarg. This crate owns a thread-local
//!   `InlineApprovalCallback TCLS` slot with the same fail-closed contract
//!   (missing channel, headless session, callback error, or unknown choice
//!   all stage instead of writing); the terminal_tool port bridges into it.
//!   The `title` kwarg introspection has no Rust analog (the header travels
//!   as the second callback argument).
//! - `no_user_can_answer` covers single-query, cron, and unattended
//!   platforms from process env. Upstream additionally consults
//!   `gateway.session_finite.finite_turn_required()`; without the gateway
//!   layer this port relies on `HERMES_SINGLE_QUERY_SESSION` alone.
//! - Skill lookup: upstream `_find_skill_path` imports
//!   `tools.skill_manager_tool._find_skill`; that tool is unported, so the
//!   resolver always takes the ImportError arm (None → empty base), exactly
//!   like an install with no skill manager.
//! - Patch folding: upstream folds through
//!   `tools.fuzzy_match.fuzzy_find_and_replace` (fuzzy, whitespace- and
//!   escape-tolerant). No fuzzy_match port exists in this crate, so
//!   `fold_patch` is an exact-match fold with the same
//!   `(folded, Option<error>)` contract and the same refusal cases
//!   (no match, repeated anchor without `replace_all`, whitespace-only or
//!   empty anchor, `old_string == new_string`). A preview therefore never
//!   fabricates a result the approve path would reject.
//! - Diff rendering: upstream uses `difflib.unified_diff`; this port emits a
//!   prefix/suffix-trimmed unified-style diff (`--- a/`, `+++ b/`, `-`/`+`
//!   lines). Changed lines are exact; hunk headers/offsets differ.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};
use std::time::{SystemTime, UNIX_EPOCH};

use hermes_constants::home::get_hermes_home;
use hermes_utils::atomic::atomic_json_write;
use hermes_utils::truthy::{TruthyValue, is_truthy};

/// Subsystem identifier for memory writes (`MEMORY.md` / `USER.md`).
pub const MEMORY: &str = "memory";
/// Subsystem identifier for skill writes (`SKILL.md` + files).
pub const SKILLS: &str = "skills";
/// Per-subsystem config key. Intentionally a single boolean with no "block
/// all writes" state — disable a subsystem with its own enable flag.
pub const CONFIG_KEY: &str = "write_approval";
/// Foreground turn origin (default).
pub const FOREGROUND: &str = "foreground";
/// Background-review fork origin.
pub const BACKGROUND_REVIEW: &str = "background_review";

/// Truthy strings for the gate (hand-edited configs; YAML already parses
/// bare on/off/yes/no). Superset of the shared truthy set: includes the
/// legacy `approve` and `enabled` spellings.
const TRUTHY_STRINGS: [&str; 6] = ["on", "true", "yes", "1", "approve", "enabled"];

fn is_supported_subsystem(subsystem: &str) -> bool {
    subsystem == MEMORY || subsystem == SKILLS
}

// --- Config resolution ---

/// Coerce a config value to bool; unknown → false (gate off).
///
/// PARITY: `_normalize_enabled` — bool passes through, strings match the
/// gate's truthy set case-insensitively after trim, everything else is off.
pub fn normalize_value(value: &serde_json::Value) -> bool {
    match value {
        serde_json::Value::Bool(b) => *b,
        serde_json::Value::String(s) => normalize_str(s),
        _ => false,
    }
}

/// Coerce a string config value; unknown → false.
pub fn normalize_str(s: &str) -> bool {
    TRUTHY_STRINGS.contains(&s.trim().to_lowercase().as_str())
}

/// Pure seam: read `<subsystem>.write_approval` from an already-parsed
/// config object; any unset/invalid value (or unknown subsystem) is off.
pub fn enabled_in_config(subsystem: &str, config: &serde_json::Value) -> bool {
    if !is_supported_subsystem(subsystem) {
        return false;
    }
    match config.get(subsystem).and_then(|s| s.get(CONFIG_KEY)) {
        Some(v) => normalize_value(v),
        None => false,
    }
}

/// Read `<subsystem>.write_approval` from `<HERMES_HOME>/config.yaml`.
/// Any unset/invalid/unreadable value means gate off.
pub fn write_approval_enabled(subsystem: &str) -> bool {
    if !is_supported_subsystem(subsystem) {
        return false;
    }
    let path = get_hermes_home().join("config.yaml");
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(_) => return false,
    };
    let doc = match hermes_utils::yaml::fast_safe_load(&text) {
        Ok(d) => d,
        Err(_) => return false,
    };
    let json = match serde_json::to_value(&doc) {
        Ok(v) => v,
        Err(_) => return false,
    };
    enabled_in_config(subsystem, &json)
}

// --- Pending store (file-backed) ---

/// `<home>/pending/<subsystem>` directory.
pub fn pending_dir_at(home: &Path, subsystem: &str) -> PathBuf {
    home.join("pending").join(subsystem)
}

/// `<home>/pending/<subsystem>/<id>.json`.
pub fn pending_path_at(home: &Path, subsystem: &str, pending_id: &str) -> PathBuf {
    pending_dir_at(home, subsystem).join(format!("{pending_id}.json"))
}

/// Pending directory under the active home.
pub fn pending_dir(subsystem: &str) -> PathBuf {
    pending_dir_at(&get_hermes_home(), subsystem)
}

/// Pending record path under the active home.
pub fn pending_path(subsystem: &str, pending_id: &str) -> PathBuf {
    pending_path_at(&get_hermes_home(), subsystem, pending_id)
}

fn now_secs() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

fn new_pending_id() -> String {
    use std::io::Read;
    let mut bytes = [0u8; 4];
    if let Ok(mut f) = std::fs::File::open("/dev/urandom") {
        if f.read_exact(&mut bytes).is_ok() {
            return bytes.iter().map(|b| format!("{b:02x}")).collect();
        }
    }
    static CTR: AtomicU64 = AtomicU64::new(0);
    let n = now_secs().to_bits() ^ (std::process::id() as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    let n = n ^ CTR.fetch_add(1, Ordering::Relaxed);
    format!("{:08x}", (n & 0xffff_ffff) as u32)
}

fn strip_bom(s: &str) -> &str {
    s.strip_prefix('\u{FEFF}').unwrap_or(s)
}

/// Persist a pending write and return its record (`id` + metadata).
/// `payload` is the exact kwargs to replay on approval; `origin` is
/// `foreground` or `background_review`. Best-effort: on disk failure it
/// logs and still returns the record — the write is lost, the safe failure
/// for an approval gate (nothing silently committed).
pub fn stage_write_at(
    home: &Path,
    subsystem: &str,
    payload: &serde_json::Value,
    summary: &str,
    origin: &str,
) -> serde_json::Value {
    let pid = new_pending_id();
    let origin = if origin.is_empty() { FOREGROUND } else { origin };
    let record = serde_json::json!({
        "id": pid,
        "subsystem": subsystem,
        "action": payload.get("action").and_then(|v| v.as_str()).unwrap_or(""),
        "summary": summary.trim(),
        "origin": origin,
        "created_at": now_secs(),
        "payload": payload,
    });
    let path = pending_path_at(home, subsystem, &pid);
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Err(e) = atomic_json_write(&path, &record, 2, Some(0o600), false) {
        log::error!("Failed to stage pending {subsystem} write: {e}");
    }
    record
}

/// Stage under the active home.
pub fn stage_write(
    subsystem: &str,
    payload: &serde_json::Value,
    summary: &str,
    origin: &str,
) -> serde_json::Value {
    let home = get_hermes_home();
    stage_write_at(&home, subsystem, payload, summary, origin)
}

/// All pending records for `subsystem`, oldest first. Parseable-but-non-object
/// files are skipped, never fatal.
pub fn list_pending_at(home: &Path, subsystem: &str) -> Vec<serde_json::Value> {
    let dir = pending_dir_at(home, subsystem);
    let entries = match std::fs::read_dir(&dir) {
        Ok(e) => e,
        Err(_) => return Vec::new(),
    };
    let mut records = Vec::new();
    for entry in entries.flatten() {
        let p = entry.path();
        if p.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        let text = match std::fs::read_to_string(&p) {
            Ok(t) => t,
            Err(_) => {
                log::warn!("Skipping unreadable pending record: {}", p.display());
                continue;
            }
        };
        let record: serde_json::Value = match serde_json::from_str(strip_bom(&text)) {
            Ok(v) => v,
            Err(_) => {
                log::warn!("Skipping unreadable pending record: {}", p.display());
                continue;
            }
        };
        if record.is_object() {
            records.push(record);
        } else {
            log::warn!("Skipping unreadable pending record: {}", p.display());
        }
    }
    records.sort_by(|a, b| {
        let ta = a.get("created_at").and_then(|v| v.as_f64()).unwrap_or(0.0);
        let tb = b.get("created_at").and_then(|v| v.as_f64()).unwrap_or(0.0);
        ta.partial_cmp(&tb).unwrap_or(std::cmp::Ordering::Equal)
    });
    records
}

/// List under the active home.
pub fn list_pending(subsystem: &str) -> Vec<serde_json::Value> {
    let home = get_hermes_home();
    list_pending_at(&home, subsystem)
}

/// One pending record by id, or None (missing, unreadable, or non-object).
pub fn get_pending_at(
    home: &Path,
    subsystem: &str,
    pending_id: &str,
) -> Option<serde_json::Value> {
    let path = pending_path_at(home, subsystem, pending_id);
    let text = std::fs::read_to_string(&path).ok()?;
    match serde_json::from_str::<serde_json::Value>(strip_bom(&text)).ok()? {
        serde_json::Value::Object(map) => Some(serde_json::Value::Object(map)),
        _ => None,
    }
}

/// Get under the active home.
pub fn get_pending(subsystem: &str, pending_id: &str) -> Option<serde_json::Value> {
    let home = get_hermes_home();
    get_pending_at(&home, subsystem, pending_id)
}

/// Delete a pending record. Returns true if it existed.
pub fn discard_pending_at(home: &Path, subsystem: &str, pending_id: &str) -> bool {
    let path = pending_path_at(home, subsystem, pending_id);
    if path.exists() {
        match std::fs::remove_file(&path) {
            Ok(()) => true,
            Err(e) => {
                log::error!("Failed to discard pending {subsystem}/{pending_id}: {e}");
                false
            }
        }
    } else {
        false
    }
}

/// Discard under the active home.
pub fn discard_pending(subsystem: &str, pending_id: &str) -> bool {
    let home = get_hermes_home();
    discard_pending_at(&home, subsystem, pending_id)
}

/// Cheap count of pending records (for notification badges).
pub fn pending_count_at(home: &Path, subsystem: &str) -> usize {
    let dir = pending_dir_at(home, subsystem);
    match std::fs::read_dir(&dir) {
        Ok(entries) => entries
            .flatten()
            .filter(|e| e.path().extension().and_then(|x| x.to_str()) == Some("json"))
            .count(),
        Err(_) => 0,
    }
}

/// Count under the active home.
pub fn pending_count(subsystem: &str) -> usize {
    let home = get_hermes_home();
    pending_count_at(&home, subsystem)
}

// --- Write origin ---

/// `foreground` or `background_review` — the skill-provenance slot the
/// background review fork sets; foreground turns leave it at the default.
pub fn current_origin() -> String {
    crate::skill_provenance::get_current_write_origin()
}

// --- Headless / surface helpers ---

/// Pure seam: does the ACTIVE turn have a human who can type
/// `/<subsystem> pending`? Headless worker contexts (cron, kanban, and the
/// unattended programmatic platforms) have nobody at a prompt.
pub fn slash_review_surface_with_env(env: &dyn Fn(&str) -> String) -> bool {
    if !env("HERMES_KANBAN_TASK").trim().is_empty() {
        return false;
    }
    if is_truthy(&TruthyValue::Str(&env("HERMES_CRON_SESSION")), false) {
        return false;
    }
    let mut platform = env("HERMES_SESSION_PLATFORM");
    if platform.trim().is_empty() {
        platform = env("HERMES_PLATFORM");
    }
    let platform = platform.trim().to_lowercase();
    !matches!(platform.as_str(), "webhook" | "msgraph_webhook" | "api_server")
}

/// Surface check against the process environment.
pub fn slash_review_surface() -> bool {
    slash_review_surface_with_env(&|k| std::env::var(k).unwrap_or_default())
}

/// Pure seam: true in single-query (-q), cron, and unattended-platform
/// sessions — a registered callback still means nobody answers there.
pub fn no_user_can_answer_with_env(env: &dyn Fn(&str) -> String) -> bool {
    if is_truthy(&TruthyValue::Str(&env("HERMES_SINGLE_QUERY_SESSION")), false) {
        return true;
    }
    if is_truthy(&TruthyValue::Str(&env("HERMES_CRON_SESSION")), false) {
        return true;
    }
    let platform = env("HERMES_SESSION_PLATFORM").trim().to_lowercase();
    matches!(platform.as_str(), "webhook" | "msgraph_webhook" | "api_server")
}

/// Headless check against the process environment.
pub fn no_user_can_answer() -> bool {
    no_user_can_answer_with_env(&|k| std::env::var(k).unwrap_or_default())
}

// --- Gate decision ---

/// Result of evaluating the write gate; exactly one flag is true.
/// `allow`: do the real write; `blocked`: user denied the inline prompt
/// (`message` says why); `stage`: caller must `stage_write` the payload
/// (`message` is the user-facing "staged for approval" note).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GateDecision {
    pub allow: bool,
    pub blocked: bool,
    pub stage: bool,
    pub message: String,
}

impl GateDecision {
    /// Gate off → write straight through.
    pub fn allow() -> Self {
        Self {
            allow: true,
            blocked: false,
            stage: false,
            message: String::new(),
        }
    }

    /// User actively denied the inline prompt.
    pub fn blocked(message: impl Into<String>) -> Self {
        Self {
            allow: false,
            blocked: true,
            stage: false,
            message: message.into(),
        }
    }

    /// Staged message for `subsystem` under `home`.
    pub fn staged_at(subsystem: &str, home: &Path) -> Self {
        Self {
            allow: false,
            blocked: false,
            stage: true,
            message: staged_message_at(subsystem, home),
        }
    }

    /// Staged message under the active home.
    pub fn staged(subsystem: &str) -> Self {
        let home = get_hermes_home();
        Self::staged_at(subsystem, &home)
    }
}

/// User-facing staged note. Slash surfaces name `/<subsystem> pending`;
/// headless surfaces name the pending dir instead (#98330).
pub fn staged_message_at(subsystem: &str, home: &Path) -> String {
    let command = format!("/{subsystem} pending");
    let location = if slash_review_surface() {
        format!("review with {command}")
    } else {
        format!(
            "pending records live in {} (review from an interactive CLI session with {command})",
            pending_dir_at(home, subsystem).display()
        )
    };
    format!("Staged for approval ({subsystem}.write_approval is on). Not yet saved — {location}.")
}

/// Pure seam for `evaluate_gate`: `enabled` and `origin` are injected so
/// tests pin the decision table without config files or threads; `prompt`
/// returns Some(true) approved / Some(false) denied / None no-channel.
pub fn evaluate_gate_with(
    subsystem: &str,
    enabled: bool,
    origin: &str,
    inline_summary: &str,
    inline_detail: &str,
    home: &Path,
    prompt: &dyn Fn(&str, &str) -> Option<bool>,
) -> GateDecision {
    if !enabled {
        return GateDecision::allow();
    }
    if subsystem == SKILLS || origin == BACKGROUND_REVIEW {
        return GateDecision::staged_at(subsystem, home);
    }
    match prompt(inline_summary, inline_detail) {
        None => GateDecision::staged_at(MEMORY, home),
        Some(true) => GateDecision::allow(),
        Some(false) => GateDecision::blocked("Memory write denied by user. The change was not saved."),
    }
}

/// Decide what to do with a pending write: gate off → allow; gate on +
/// skills (any origin) or background → stage; gate on + memory + foreground
/// → inline prompt when an interactive channel exists, else stage.
pub fn evaluate_gate(subsystem: &str, inline_summary: &str, inline_detail: &str) -> GateDecision {
    let home = get_hermes_home();
    let enabled = write_approval_enabled(subsystem);
    let origin = current_origin();
    evaluate_gate_with(
        subsystem,
        enabled,
        &origin,
        inline_summary,
        inline_detail,
        &home,
        &|s, d| prompt_inline_memory_approval(s, d),
    )
}

// --- Inline approval callback seam ---

/// Inline memory-approval callback: `(detail_text, header_text) -> choice`.
/// Choices mirror the CLI panel: `"once"` / `"session"` approve,
/// `"deny"` denies, anything else (timeout/cancel/unknown) stages.
pub type InlineApprovalCallback =
    dyn Fn(String, String) -> String + Send + Sync;

thread_local! {
    static INLINE_CB: RefCell<Option<Arc<InlineApprovalCallback>>> =
        const { RefCell::new(None) };
}

/// Install (or clear) the inline approval callback for this thread.
pub fn set_inline_approval_callback(cb: Option<Arc<InlineApprovalCallback>>) {
    INLINE_CB.with(|slot| *slot.borrow_mut() = cb);
}

fn get_inline_approval_callback() -> Option<Arc<InlineApprovalCallback>> {
    INLINE_CB.with(|slot| slot.borrow().clone())
}

/// Prompt inline for a memory write: Some(true) approved, Some(false)
/// denied, None → stage. A missing channel, a headless session, a callback
/// error, or an unknown outcome all stage instead of writing.
pub fn prompt_inline_memory_approval(summary: &str, detail: &str) -> Option<bool> {
    if no_user_can_answer() {
        return None;
    }
    let callback = get_inline_approval_callback()?;
    let header = {
        let s = summary.trim();
        if s.is_empty() {
            "Save to memory?".to_string()
        } else {
            s.to_string()
        }
    };
    let detail_text = {
        let d = detail.trim();
        if d.is_empty() {
            header.clone()
        } else {
            d.to_string()
        }
    };
    let header_text = format!("Save to memory: {header}");
    let choice = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        callback(detail_text, header_text)
    }));
    let choice = match choice {
        Ok(c) => c,
        Err(_) => {
            log::error!("Inline memory approval prompt failed");
            return None;
        }
    };
    match choice.as_str() {
        "once" | "session" => Some(true),
        "deny" => Some(false),
        _ => None,
    }
}

// --- Skill-specific helpers (gist + diff for the review affordances) ---

/// One-line heuristic gist (no model call) for a pending skill write.
pub fn skill_gist(
    action: &str,
    name: &str,
    content: &str,
    file_path: &str,
    old_string: &str,
    new_string: &str,
) -> String {
    if (action == "create" || action == "edit") && !content.is_empty() {
        let desc = frontmatter_description(content);
        let n = content.chars().count();
        let size = if n >= 1024 {
            format!("{} KB", n / 1024 + 1)
        } else {
            format!("{n} chars")
        };
        let verb = if action == "create" { "create" } else { "rewrite" };
        if desc.is_empty() {
            format!("{verb} '{name}' ({size})")
        } else {
            format!("{verb} '{name}' — {desc} ({size})")
        }
    } else if action == "patch" {
        let removed = if old_string.is_empty() {
            0
        } else {
            old_string.matches('\n').count() + 1
        };
        let added = if new_string.is_empty() {
            0
        } else {
            new_string.matches('\n').count() + 1
        };
        let file = if file_path.is_empty() { "SKILL.md" } else { file_path };
        format!("patch '{name}' {file} (+{added}/-{removed} lines)")
    } else {
        match action {
            "write_file" => format!("write {file_path} in '{name}'"),
            "remove_file" => format!("remove {file_path} from '{name}'"),
            "delete" => format!("delete skill '{name}'"),
            _ => format!("{action} '{name}'"),
        }
    }
}

/// Extract the `description:` value from SKILL.md YAML frontmatter (≤140 chars).
pub fn frontmatter_description(content: &str) -> String {
    for line in content.lines() {
        if let Some(rest) = line.strip_prefix("description:") {
            let mut v = rest.trim().to_string();
            if v.len() >= 2
                && ((v.starts_with('"') && v.ends_with('"'))
                    || (v.starts_with('\'') && v.ends_with('\'')))
            {
                v = v[1..v.len() - 1].to_string();
            }
            let v = v.trim().to_string();
            return v.chars().take(140).collect();
        }
    }
    String::new()
}

/// Staged-file view: `staged[name][target_label] = content`.
pub type StagedView = BTreeMap<String, BTreeMap<String, String>>;

/// Directory of an installed skill, or None if unknown / lookup
/// unavailable. The skill-manager tool is unported, so this always takes
/// the upstream ImportError arm (None) until that tool lands.
pub fn find_skill_path(_name: &str) -> Option<PathBuf> {
    None
}

/// What an op diffs against: staged content from earlier ops of the same
/// batch, else the on-disk copy (empty when the skill is unknown).
pub fn staged_base_in(
    staged: Option<&StagedView>,
    name: &str,
    target_label: &str,
    on_disk: Option<&str>,
) -> String {
    if let Some(files) = staged.and_then(|s| s.get(name)) {
        if let Some(content) = files.get(target_label) {
            return content.clone();
        }
    }
    on_disk.unwrap_or("").to_string()
}

/// Staged base without an explicit on-disk override (skill lookup is
/// unavailable, so misses resolve to empty — the upstream unknown-skill arm).
pub fn staged_base(name: &str, target_label: &str, staged: Option<&StagedView>) -> String {
    let _ = find_skill_path(name);
    staged_base_in(staged, name, target_label, None)
}

/// Fold one patch op through exact matching — the same contract the approve
/// path enforces, so a previewed diff is exactly what approval would commit.
/// Returns `(folded, None)` or `(base, Some(error))`.
pub fn fold_patch(
    base: &str,
    old_string: &str,
    new_string: &str,
    replace_all: bool,
) -> (String, Option<String>) {
    if old_string == new_string {
        return (
            base.to_string(),
            Some("old_string == new_string".to_string()),
        );
    }
    if old_string.trim().is_empty() {
        return (
            base.to_string(),
            Some("old_string is empty or whitespace-only".to_string()),
        );
    }
    let count = base.matches(old_string).count();
    if count == 0 {
        return (
            base.to_string(),
            Some("Could not find a match for old_string in the file".to_string()),
        );
    }
    if count > 1 && !replace_all {
        return (
            base.to_string(),
            Some("old_string matches multiple locations; set replace_all to replace all".to_string()),
        );
    }
    let folded = if replace_all {
        base.replace(old_string, new_string)
    } else {
        base.replacen(old_string, new_string, 1)
    };
    (folded, None)
}

/// Record what one op leaves in the staged view the next op diffs against.
pub fn fold_staged(staged: &mut StagedView, action: &str, name: &str, op: &serde_json::Value) {
    if name.is_empty() {
        return;
    }
    if action == "delete" {
        staged.remove(name);
        return;
    }
    let op_str = |k: &str| op.get(k).and_then(|v| v.as_str()).unwrap_or("");
    match action {
        "create" | "edit" => {
            staged
                .entry(name.to_string())
                .or_default()
                .insert("SKILL.md".to_string(), op_str("content").to_string());
        }
        "write_file" => {
            let label = {
                let f = op_str("file_path");
                if f.is_empty() { "SKILL.md" } else { f }
            };
            staged
                .entry(name.to_string())
                .or_default()
                .insert(label.to_string(), op_str("file_content").to_string());
        }
        "patch" => {
            let label = {
                let f = op_str("file_path");
                if f.is_empty() { "SKILL.md" } else { f }
            };
            let base = staged_base(name, label, Some(staged));
            let replace_all = op.get("replace_all").and_then(|v| v.as_bool()).unwrap_or(false);
            let (folded, err) = fold_patch(&base, op_str("old_string"), op_str("new_string"), replace_all);
            if err.is_none() {
                staged
                    .entry(name.to_string())
                    .or_default()
                    .insert(label.to_string(), folded);
            }
        }
        "remove_file" => {
            let label = {
                let f = op_str("file_path");
                if f.is_empty() { "SKILL.md" } else { f }
            };
            if let Some(files) = staged.get_mut(name) {
                files.remove(label);
            }
        }
        _ => {}
    }
}

fn render_unified_diff(old: &str, new: &str, label: &str) -> String {
    if old == new {
        return "(no textual change)".to_string();
    }
    let old_lines: Vec<&str> = old.lines().collect();
    let new_lines: Vec<&str> = new.lines().collect();
    let mut prefix = 0;
    while prefix < old_lines.len()
        && prefix < new_lines.len()
        && old_lines[prefix] == new_lines[prefix]
    {
        prefix += 1;
    }
    let mut suffix = 0;
    while suffix < old_lines.len() - prefix
        && suffix < new_lines.len() - prefix
        && old_lines[old_lines.len() - 1 - suffix] == new_lines[new_lines.len() - 1 - suffix]
    {
        suffix += 1;
    }
    let mut out = format!("--- a/{label}\n+++ b/{label}\n");
    for line in &old_lines[prefix..old_lines.len() - suffix] {
        out.push('-');
        out.push_str(line);
        out.push('\n');
    }
    for line in &new_lines[prefix..new_lines.len() - suffix] {
        out.push('+');
        out.push_str(line);
        out.push('\n');
    }
    out
}

/// Full content (create) or diff vs. the base file (edit/patch/write_file).
/// `staged` carries the file contents earlier ops of a batch left behind.
pub fn skill_pending_diff_with(
    record: &serde_json::Value,
    staged: Option<&StagedView>,
    resolve_base: &dyn Fn(&str, &str) -> String,
) -> String {
    let payload = record.get("payload").unwrap_or(record);
    let action = payload.get("action").and_then(|v| v.as_str()).unwrap_or("");
    let name = payload.get("name").and_then(|v| v.as_str()).unwrap_or("");
    if action == "batch" {
        return batch_pending_diff_with(payload, resolve_base);
    }
    if action == "create" {
        return payload
            .get("content")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
    }
    if !matches!(action, "edit" | "patch" | "write_file") {
        return match action {
            "remove_file" => {
                let f = payload.get("file_path").and_then(|v| v.as_str()).unwrap_or("");
                format!("remove file: {f} from skill '{name}'")
            }
            "delete" => format!("delete skill '{name}'"),
            _ => format!("({action} on '{name}')"),
        };
    }
    let target_label = if action == "edit" {
        "SKILL.md"
    } else {
        payload
            .get("file_path")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("SKILL.md")
    };
    let current = if let Some(files) = staged.and_then(|s| s.get(name)) {
        if let Some(c) = files.get(target_label) {
            c.clone()
        } else {
            resolve_base(name, target_label)
        }
    } else {
        resolve_base(name, target_label)
    };
    if action == "patch" {
        let old_s = payload.get("old_string").and_then(|v| v.as_str()).unwrap_or("");
        let new_s = payload.get("new_string").and_then(|v| v.as_str()).unwrap_or("");
        if current.is_empty() {
            return format!("(patch {old_s:?} → {new_s:?})");
        }
        let replace_all = payload
            .get("replace_all")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let (folded, err) = fold_patch(&current, old_s, new_s, replace_all);
        if let Some(e) = err {
            return format!("(patch would fail: {e})");
        }
        return render_unified_diff(&current, &folded, target_label);
    }
    let new = if action == "edit" {
        payload.get("content").and_then(|v| v.as_str()).unwrap_or("")
    } else {
        payload.get("file_content").and_then(|v| v.as_str()).unwrap_or("")
    };
    render_unified_diff(&current, new, target_label)
}

/// Diff using the real base resolver (staged map, else empty — the skill
/// lookup seam documented above).
pub fn skill_pending_diff(
    record: &serde_json::Value,
    staged: Option<&StagedView>,
) -> String {
    skill_pending_diff_with(record, staged, &|_, _| String::new())
}

/// Per-op diffs for a staged `batch` payload. Ops apply in order; each op
/// diffs against the earlier ops' staged content (disk only for files no
/// earlier op touched).
pub fn batch_pending_diff_with(
    payload: &serde_json::Value,
    resolve_base: &dyn Fn(&str, &str) -> String,
) -> String {
    let ops: Vec<serde_json::Value> = payload
        .get("operations")
        .and_then(|v| v.as_array())
        .map(|a| a.iter().filter(|v| v.is_object()).cloned().collect())
        .unwrap_or_default();
    let total = ops.len();
    let mut staged: StagedView = BTreeMap::new();
    let mut parts = Vec::new();
    for (i, op) in ops.iter().enumerate() {
        let op_action = op.get("action").and_then(|v| v.as_str()).unwrap_or("");
        let op_name = op.get("name").and_then(|v| v.as_str()).unwrap_or("");
        let gist = skill_gist(
            op_action,
            op_name,
            op.get("content").and_then(|v| v.as_str()).unwrap_or(""),
            op.get("file_path").and_then(|v| v.as_str()).unwrap_or(""),
            op.get("old_string").and_then(|v| v.as_str()).unwrap_or(""),
            op.get("new_string").and_then(|v| v.as_str()).unwrap_or(""),
        );
        let diff = skill_pending_diff_with(
            &serde_json::json!({"payload": op}),
            Some(&staged),
            resolve_base,
        );
        parts.push(format!("## op {}/{}: {gist}\n\n{diff}", i + 1, total));
        fold_staged(&mut staged, op_action, op_name, op);
    }
    if parts.is_empty() {
        "(empty batch)".to_string()
    } else {
        parts.join("\n\n")
    }
}

/// Batch diff with the real base resolver.
pub fn batch_pending_diff(payload: &serde_json::Value) -> String {
    batch_pending_diff_with(payload, &|_, _| String::new())
}
