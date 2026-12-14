//! Tool result persistence -- preserves large outputs instead of truncating.
//!
//! PARITY: `tools/tool_result_storage.py` @ a6d60ed (34-line shim that
//! forwards to `tools/results.py`) plus the portable surface of
//! `tools/results.py` @ a6d60ed. Layers against context overflow: (1)
//! per-tool caps inside each tool; (2) `maybe_persist_tool_result` —
//! output over the tool's threshold is persisted and replaced by a
//! preview + path, with JSON/MCP-envelope results spilled as pageable
//! text + metadata blocks; canonical home is ALWAYS host-side
//! `$HERMES_HOME/cache/spillover/{id}.txt`, remote backends get the
//! translated in-sandbox path (probed for readability) else a copy in
//! the sandbox temp dir; (3) `enforce_turn_budget`, including
//! multimodal part lists. Plus the pure classification helpers
//! (`tool_may_have_side_effect`, `is_guardrail_refusal`,
//! `has_failure_marker`, `is_rate_limited`, `shape_failure_error`,
//! `file_mutation_result_landed`, `sanitize_tool_error`) and the pure
//! archive-pointer helpers (`has_archive_pointer`,
//! `expired_archive_fields`, `is_pruned_archive`, `strip_archive_list`).
//!
//! NOT ported (blocked, need seams this crate does not own): the
//! `cache/pruned` retention sweep (needs `state.db` reference scan via
//! `session_rules.media` + `persistence_assembly`), `write_pruned_original`
//! / `archive_pruned_originals` / `archive_compaction_drops` (need the
//! terminal-backend policy + archive stub paths), `_persist_hosted`
//! (needs `hosted_scope`), `_is_host_side_env`'s backend branch (needs
//! `terminal_backends.environment`), the `tool_output` limits section
//! (lives in `tool_output_limits.rs`), `truncate_head_tail` (needs the
//! agent exact-value redaction), and the `mcp_result_size` budget knob
//! (needs a `BudgetConfig` field in `budget_config.rs`).
//!
//! The sandbox write seam (`SandboxExecutor`) replaces Python's
//! `env.execute`: callers (the agent environment layer) supply an
//! executor; the storage module never shells out itself. Host-side
//! paths resolve through `hermes_constants::get_hermes_home` (the
//! `get_spillover_dir` contract); the sandbox-visible translation and
//! readability probe arrive via the [`SandboxEnv`] seam.

use std::collections::{BTreeMap, HashSet};
use std::sync::{Mutex, OnceLock};

use regex::Regex;
use sha2::{Digest, Sha256};

use crate::budget_config::{BudgetConfig, BudgetThreshold};

pub const PERSISTED_OUTPUT_TAG: &str = "<persisted-output>";
pub const PERSISTED_OUTPUT_CLOSING_TAG: &str = "</persisted-output>";
pub const STORAGE_DIR: &str = "/tmp/hermes-results";
pub const SPILLOVER_SUBDIR: &str = "cache/spillover";
pub const SPILLOVER_MAX_AGE_HOURS: i64 = 24;
const BUDGET_TOOL_NAME: &str = "__budget_enforcement__";
const MAX_RESULT_FILENAME_STEM: usize = 120;
/// MCP envelope member keys (`tools/mcp/handlers.py` shape, not an
/// arbitrary tool's JSON payload).
pub const MCP_ENVELOPE_KEYS: &[&str] = &["result", "structuredContent", "_meta"];
pub const ENVELOPE_METADATA_TAG: &str = "<mcp-result-metadata>";
pub const ENVELOPE_METADATA_CLOSING_TAG: &str = "</mcp-result-metadata>";
pub const TOOL_METADATA_TAG: &str = "<tool-result-metadata>";
pub const TOOL_METADATA_CLOSING_TAG: &str = "</tool-result-metadata>";
/// Separator between a prune stub and the archive it names.
pub const ARCHIVE_POINTER_SEP: &str = " — full result: ";
/// Heading of the archive list a compaction appends to the summary.
pub const ARCHIVE_LIST_HEADING: &str =
    "Archived tool output (exact originals; read_file a path to recover one):";
const PREVIEW_TAIL_CHARS: usize = 400;
const PREVIEW_MARKER_SLACK: usize = 96;
/// Tools whose interrupted/dangling execution is safe to discard.
/// Unknown/plugin/MCP tools stay effect-capable by default.
pub const NO_EFFECT_TOOL_NAMES: &[&str] = &[
    "read_file",
    "search_files",
    "session_search",
    "skill_view",
    "skills_list",
    "web_extract",
    "web_search",
    "vision_analyze",
    "browser_snapshot",
    "browser_get_images",
    "browser_console",
    "read_terminal",
    "read_window_below",
    "kanban_show",
    "kanban_list",
    "kanban_attachments",
];
pub const FILE_MUTATING_TOOL_NAMES: &[&str] = &["write_file", "patch"];
/// Set by a tool that REFUSED a call the harness judged redundant.
pub const GUARDRAIL_REFUSAL_KEY: &str = "guardrail_refusal";
/// Shared with `tools/registry.py`: error text never passes two
/// different caps with two different markers.
const TOOL_ERROR_MAX_LEN: usize = 2048;

/// The env.execute seam: runs a command in the sandbox with stdin data.
/// Returns (returncode, stdout).
pub trait SandboxExecutor {
    fn execute(&self, cmd: &str, timeout_secs: u64, stdin_data: &str) -> SandboxResult;
}

pub struct SandboxResult {
    pub returncode: i32,
    pub output: String,
}

impl SandboxResult {
    pub fn ok() -> Self {
        SandboxResult {
            returncode: 0,
            output: String::new(),
        }
    }

    pub fn ok_with_output(output: &str) -> Self {
        SandboxResult {
            returncode: 0,
            output: output.to_string(),
        }
    }
}

/// Remote-backend surface the spillover layer needs: temp dir, sync,
/// readability probe, stdin mode. Local backends never implement this
/// (host-side writes cover them).
pub trait SandboxEnv {
    /// Sandbox temp dir for fallback writes (`_resolve_storage_dir`).
    fn temp_dir(&self) -> Option<String> {
        None
    }
    /// Force a sync for synced backends (best-effort).
    fn sync(&self) {}
    /// Probe readability of a translated path (the `test -r` probe).
    fn probe_readable(&self, translated_path: &str) -> bool {
        let _ = translated_path;
        false
    }
    /// `"heredoc"` when stdin appends exactly one trailing newline.
    fn stdin_mode(&self) -> &str {
        "pipe"
    }
    /// Translate a host path into the sandbox view (the image tools'
    /// helper); None when untranslatable.
    fn translate_host_path(&self, host_path: &str) -> Option<String> {
        let _ = host_path;
        None
    }
    /// Execute a command, returning (returncode, stdout).
    fn execute(&self, cmd: &str, timeout_secs: u64, stdin_data: &str) -> (i32, String);
}

/// Return $HERMES_HOME/cache/spillover (not created).
///
/// PARITY: `get_spillover_dir` (upstream).
pub fn spillover_dir() -> std::path::PathBuf {
    hermes_constants::get_hermes_home().join(SPILLOVER_SUBDIR)
}

/// Delete spillover files older than `max_age_hours`; returns count
/// removed (same contract as the other `cleanup_*_cache` helpers the
/// gateway housekeeping loop runs hourly).
///
/// PARITY: `cleanup_spillover_cache` (upstream; the `cache/pruned`
/// sweep and the transcript-reference guard need `state.db` access and
/// are documented as blocked above).
pub fn cleanup_spillover_cache(max_age_hours: i64) -> usize {
    let cutoff = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
        - max_age_hours * 3600;
    let entries = match std::fs::read_dir(spillover_dir()) {
        Ok(entries) => entries,
        Err(_) => return 0,
    };
    let mut removed = 0;
    for entry in entries.flatten() {
        let path = entry.path();
        let old = std::fs::metadata(&path)
            .and_then(|m| m.modified())
            .map(|t| {
                t.duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_secs() as i64)
                    .unwrap_or(i64::MAX)
            })
            .unwrap_or(i64::MAX)
            < cutoff;
        if !old {
            continue;
        }
        if std::fs::metadata(&path)
            .map(|m| m.is_file())
            .unwrap_or(false)
            && std::fs::remove_file(&path).is_ok()
        {
            removed += 1;
        }
    }
    removed
}

static PRUNE_LOCK: Mutex<()> = Mutex::new(());
static PRUNED_HOMES: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();

fn pruned_homes() -> &'static Mutex<HashSet<String>> {
    PRUNED_HOMES.get_or_init(|| Mutex::new(HashSet::new()))
}

/// Best-effort prune, at most once per process PER PROFILE HOME
/// (CLI-only installs never run housekeeping; a multiplexed gateway
/// must sweep every profile's cache/spillover).
///
/// PARITY: `_prune_spillover_once` (upstream).
/// `home_key` is `hermes_home_key()` (caller-wired until that helper
/// lands in hermes-constants).
pub fn prune_spillover_once(home_key: &str) {
    {
        let mut pruned = pruned_homes().lock().unwrap_or_else(|e| e.into_inner());
        let _guard = PRUNE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        if !pruned.insert(home_key.to_string()) {
            return;
        }
    }
    let removed = cleanup_spillover_cache(SPILLOVER_MAX_AGE_HOURS);
    if removed > 0 {
        log::debug!("Pruned {removed} expired spillover file(s)");
    }
}

/// Canonical prune entry: sweeps the current home and records it.
pub fn prune_spillover_for_current_home(home_key: &str) {
    let removed = cleanup_spillover_cache(SPILLOVER_MAX_AGE_HOURS);
    if removed > 0 {
        log::debug!("Pruned {removed} expired spillover file(s)");
    }
    let _ = home_key;
}

/// Write host-side to $HERMES_HOME/cache/spillover; returns path str or
/// None.
///
/// The write is read back and compared byte-for-byte before the caller
/// tells the model "Full output saved": a partially-flushed or corrupted
/// file (quota, ENOSPC race) fails closed to the bounded inline
/// truncation instead of referencing an archive that silently lost bytes.
///
/// PARITY: `_write_to_spillover` (upstream). All modes are byte-exact;
/// the old heredoc `+1` leniency is gone upstream (a `+1` is a loss).
pub fn write_to_spillover(content: &str, filename: &str) -> Option<String> {
    write_to_spillover_with_mode(content, filename, "pipe")
}

/// Test seam: `stdin_mode` is accepted for API compatibility and ignored;
/// verification is byte-exact in every mode.
pub fn write_to_spillover_with_mode(
    content: &str,
    filename: &str,
    stdin_mode: &str,
) -> Option<String> {
    let _ = stdin_mode;
    let data = content.as_bytes();
    let dir = spillover_dir();
    if std::fs::create_dir_all(&dir).is_err() {
        log::warn!("Spillover write failed for {filename}: cannot create dir");
        return None;
    }
    let path = dir.join(filename);
    if std::fs::write(&path, data).is_err() {
        log::warn!("Spillover write failed for {filename}: write error");
        return None;
    }
    let persisted = std::fs::read(&path).unwrap_or_default();
    if persisted.as_slice() != data {
        log::warn!(
            "Spillover write for {filename} is not lossless ({} bytes on disk, \
             expected {}, or the bytes differ) — discarding archive",
            persisted.len(),
            data.len(),
        );
        let _ = std::fs::remove_file(&path);
        return None;
    }
    prune_spillover_for_current_home(&hermes_home_key_fallback());
    Some(path.to_string_lossy().into_owned())
}

fn hermes_home_key_fallback() -> String {
    hermes_constants::get_hermes_home()
        .to_string_lossy()
        .into_owned()
}

/// Path where a remote backend can read `host_path`, or None.
/// Translates via the sandbox seam, forces a sync, then PROBES
/// readability — a persistent container created before spillover
/// joined the mount list lacks the bind mount and must fall back to
/// the in-sandbox write.
///
/// PARITY: `_sandbox_visible_spillover_path` (upstream).
pub fn sandbox_visible_spillover_path(
    host_path: Option<&str>,
    env: &dyn SandboxEnv,
) -> Option<String> {
    let host_path = host_path?;
    let visible = env.translate_host_path(host_path)?;
    env.sync();
    if env.probe_readable(&visible) {
        Some(visible)
    } else {
        None
    }
}

/// Return the best temp-backed storage dir for this environment.
///
/// PARITY: `_resolve_storage_dir` (upstream).
pub fn resolve_storage_dir(env: Option<&dyn SandboxEnv>) -> String {
    if let Some(env) = env {
        if let Some(temp_dir) = env.temp_dir() {
            let trimmed = temp_dir.trim_end_matches('/').to_string();
            if !trimmed.is_empty() {
                return format!("{trimmed}/hermes-results");
            }
            return "/hermes-results".to_string();
        }
    }
    STORAGE_DIR.to_string()
}

/// A single safe filename for a tool result id.
///
/// PARITY: `_safe_result_filename` (upstream). `ext` defaults to `txt`;
/// use [`safe_result_filename_with_ext`] for archive extensions.
pub fn safe_result_filename(tool_use_id: &str) -> String {
    safe_result_filename_with_ext(tool_use_id, "txt")
}

/// [`safe_result_filename`] with an explicit extension (upstream `ext`).
pub fn safe_result_filename_with_ext(tool_use_id: &str, ext: &str) -> String {
    let raw_id = if tool_use_id.is_empty() {
        "tool_result"
    } else {
        tool_use_id
    };
    let mut safe_stem: String = raw_id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-') {
                c
            } else {
                '_'
            }
        })
        .collect();
    safe_stem = safe_stem
        .trim_matches(|c: char| c == '.' || c == '_' || c == '-')
        .to_string();
    let changed = safe_stem != raw_id;

    let changed = if safe_stem.is_empty() { true } else { changed };
    let mut safe_stem = if safe_stem.is_empty() {
        "tool_result".to_string()
    } else {
        safe_stem
    };

    if changed || safe_stem.chars().count() > MAX_RESULT_FILENAME_STEM {
        let digest = short_sha256(raw_id);
        let cut: String = safe_stem.chars().take(MAX_RESULT_FILENAME_STEM).collect();
        let cut = cut.trim_end_matches(['.', '_', '-']).to_string();
        safe_stem = format!(
            "{}_{}",
            if cut.is_empty() { "tool_result" } else { &cut },
            digest
        );
    }
    format!("{safe_stem}.{ext}")
}

fn short_sha256(input: &str) -> String {
    let digest = Sha256::digest(input.as_bytes());
    let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    hex[..12].to_string()
}

/// Truncate at last newline within max_chars. Returns (preview, has_more).
///
/// PARITY: `generate_preview` (upstream). Python slices characters;
/// the char-boundary implementation here matches exactly.
pub fn generate_preview(content: &str, max_chars: usize) -> (String, bool) {
    if content.chars().count() <= max_chars {
        return (content.to_string(), false);
    }
    // Byte-wise rfind over the first max_chars chars (upstream cuts
    // bytes; the newline sought is ASCII so the index is a char
    // boundary either way).
    let head: String = content.chars().take(max_chars).collect();
    let last_nl = head.rfind('\n');
    let cut_at = match last_nl {
        Some(idx) if head[..idx].chars().count() > max_chars / 2 => idx + 1,
        _ => head.len(),
    };
    (head[..cut_at].to_string(), true)
}

fn shell_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// Write content into the sandbox; True on success (round-trip
/// verified). Content goes through stdin, not the command string:
/// Linux MAX_ARG_STRLEN caps one argv element at 128 KB.
///
/// The storage dir is created owner-only (`umask 077` + `chmod 700`,
/// mirroring `_private_dirs_cmd`): archived results can hold secrets
/// under a shared temp root. The write is round-trip verified with
/// `wc -c`: a zero exit from `cat` does not prove the bytes landed. A
/// measured mismatch removes the archive and fails closed; an
/// unprobeable backend stays best-effort success. Verification is
/// byte-exact in every mode; `stdin_mode` is accepted for API
/// compatibility and ignored.
///
/// PARITY: `_write_to_sandbox` (upstream).
pub fn write_to_sandbox(
    content: &str,
    remote_path: &str,
    executor: &dyn SandboxExecutor,
    stdin_mode: &str,
) -> bool {
    let _ = stdin_mode;
    // Full parent directory (upstream os.path.dirname), not just the
    // last segment.
    let storage_dir = remote_path
        .rsplit_once('/')
        .map(|(parent, _)| parent)
        .unwrap_or("/tmp");
    let cmd = format!(
        "umask 077 && mkdir -p {} && chmod 700 {} && cat > {}",
        shell_quote(storage_dir),
        shell_quote(storage_dir),
        shell_quote(remote_path)
    );
    let result = executor.execute(&cmd, 30, content);
    if result.returncode != 0 {
        return false;
    }
    let expected = content.len();
    let probe = executor.execute(&format!("wc -c < {}", shell_quote(remote_path)), 15, "");
    if probe.returncode != 0 {
        return true;
    }
    let raw = probe.output.split_whitespace().collect::<Vec<_>>();
    let Some(last) = raw.last() else {
        return true;
    };
    let Ok(persisted_size) = last.parse::<usize>() else {
        return true;
    };
    if persisted_size == expected {
        return true;
    }
    log::warn!(
        "Sandbox spill for {remote_path} is not lossless ({persisted_size} bytes in sandbox, \
         expected {expected}) — discarding archive",
    );
    let _ = executor.execute(&format!("rm -f {}", shell_quote(remote_path)), 15, "");
    false
}

/// Build the <persisted-output> replacement block.
///
/// PARITY: `_build_persisted_message` (upstream).
fn build_persisted_message(
    preview: &str,
    has_more: bool,
    original_size: usize,
    file_path: &str,
) -> String {
    let size_kb = original_size as f64 / 1024.0;
    let size_str = if size_kb >= 1024.0 {
        format!("{:.1} MB", size_kb / 1024.0)
    } else {
        format!("{size_kb:.1} KB")
    };
    let mut msg = String::new();
    msg.push_str(PERSISTED_OUTPUT_TAG);
    msg.push('\n');
    msg.push_str(&format!(
        "This tool result was too large ({} characters, {}).\n",
        group_thousands(original_size),
        size_str
    ));
    msg.push_str(&format!("Full output saved to: {file_path}\n"));
    msg.push_str(
        "Use the read_file tool with offset and limit to access specific sections of this output.\n",
    );
    msg.push_str(
        "Recovery: page through the saved file with read_file (offset/limit) or process it \
         with execute_code — do NOT re-request the same data from the remote API; the archive \
         is kept while this session's transcript references it. If it is missing, inspect the \
         current state before retrying — the call that produced it may already have taken \
         effect.\n\n",
    );
    msg.push_str(&format!(
        "Preview (first {} chars):\n",
        preview.chars().count()
    ));
    msg.push_str(preview);
    if has_more {
        msg.push_str("\n...");
    }
    msg.push('\n');
    msg.push_str(PERSISTED_OUTPUT_CLOSING_TAG);
    msg
}

fn persisted_path_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?m)^Full output saved to: (.+)$").expect("valid regex"))
}

/// File path from a <persisted-output> block, or None.
///
/// PARITY: `extract_persisted_path` (upstream).
pub fn extract_persisted_path(content: &str) -> Option<String> {
    if !content.contains(PERSISTED_OUTPUT_TAG) {
        return None;
    }
    persisted_path_regex()
        .captures(content)
        .and_then(|caps| caps.get(1))
        .map(|m| m.as_str().trim().to_string())
        .filter(|path| !path.is_empty())
}

/// A spill file laid out as `lead + text + trail`; only `text` is the
/// result's own text.
///
/// PARITY: `_Pageable` (upstream). Persisting a JSON result verbatim
/// put the whole document on one line with escaped newlines, so the
/// `read_file` offset/limit pagination the `<persisted-output>` block
/// recommends could not be used. Recognized by SHAPE, not by tool name.
#[derive(Debug, Clone, PartialEq)]
pub struct Pageable {
    pub text: String,
    pub lead: String,
    pub trail: String,
    pub command_output: bool,
}

impl Pageable {
    fn whole(content: &str) -> Self {
        Pageable {
            text: content.to_string(),
            lead: String::new(),
            trail: String::new(),
            command_output: false,
        }
    }

    /// The spill file bytes: metadata blocks plus the pageable text.
    pub fn content(&self) -> String {
        format!("{}{}{}", self.lead, self.text, self.trail)
    }
}

/// `json.dumps(value, ensure_ascii=False, indent=1, sort_keys=True)`.
fn json_pretty_1(value: &serde_json::Value, indent: usize) -> String {
    match value {
        serde_json::Value::Null => "null".to_string(),
        serde_json::Value::Bool(b) => b.to_string(),
        serde_json::Value::Number(n) => n.to_string(),
        serde_json::Value::String(s) => serde_json::to_string(s).unwrap_or_default(),
        serde_json::Value::Array(items) => {
            if items.is_empty() {
                return "[]".to_string();
            }
            let pad = " ".repeat(indent + 1);
            let end = " ".repeat(indent);
            let inner = items
                .iter()
                .map(|v| format!("{pad}{}", json_pretty_1(v, indent + 1)))
                .collect::<Vec<_>>()
                .join(",\n");
            format!("[\n{inner}\n{end}]")
        }
        serde_json::Value::Object(map) => {
            if map.is_empty() {
                return "{}".to_string();
            }
            let mut entries: Vec<(&String, &serde_json::Value)> = map.iter().collect();
            entries.sort_by(|a, b| a.0.cmp(b.0));
            let pad = " ".repeat(indent + 1);
            let end = " ".repeat(indent);
            let inner = entries
                .iter()
                .map(|(k, v)| {
                    let key = serde_json::to_string(k).unwrap_or_default();
                    format!("{pad}{key}: {}", json_pretty_1(v, indent + 1))
                })
                .collect::<Vec<_>>()
                .join(",\n");
            format!("{{\n{inner}\n{end}}}")
        }
    }
}

fn tool_metadata_block(fields: &BTreeMap<String, serde_json::Value>) -> String {
    let value = serde_json::Value::Object(fields.iter().map(|(k, v)| (k.clone(), v.clone())).collect());
    format!(
        "{TOOL_METADATA_TAG}\n{}\n{TOOL_METADATA_CLOSING_TAG}",
        json_pretty_1(&value, 0)
    )
}

/// Split a JSON tool result into the text it wraps and its metadata.
/// Its scalar keys (`status`, `exit_code`, `error`, notes, paths) go in
/// a metadata block BEFORE the text so they stay in the inline preview;
/// its lists and dicts go in a block AFTER it. Nothing is dropped.
///
/// PARITY: `_pageable_tool_json` (upstream).
fn pageable_tool_json(
    content: &str,
    payload: &serde_json::Map<String, serde_json::Value>,
) -> Pageable {
    let mut strings: Vec<(&String, &str)> = payload
        .iter()
        .filter_map(|(k, v)| v.as_str().map(|s| (k, s)))
        .collect();
    if strings.is_empty() {
        return Pageable::whole(content);
    }
    strings.sort_by_key(|(_, s)| std::cmp::Reverse(s.chars().count()));
    let (key, text) = strings[0];
    if !text.contains('\n') || text.contains('\0') || text.chars().count() < content.chars().count() / 2 {
        return Pageable::whole(content);
    }
    let mut header: BTreeMap<String, serde_json::Value> = BTreeMap::new();
    let mut trailer: BTreeMap<String, serde_json::Value> = BTreeMap::new();
    header.insert("text_field".to_string(), serde_json::Value::String(key.clone()));
    for (name, value) in payload {
        if name == key {
            continue;
        }
        if value.is_object() || value.is_array() {
            trailer.insert(name.clone(), value.clone());
        } else {
            header.insert(name.clone(), value.clone());
        }
    }
    let trail = if trailer.is_empty() {
        String::new()
    } else {
        format!("\n\n{}\n", tool_metadata_block(&trailer))
    };
    Pageable {
        text: text.to_string(),
        lead: format!("{}\n\n", tool_metadata_block(&header)),
        trail,
        command_output: payload.contains_key("exit_code"),
    }
}

/// Split a JSON tool result into the text it wraps and its metadata,
/// else keep `content` whole. The MCP envelope (keys a subset of
/// `{"result", "structuredContent", "_meta"}`) unwraps `result` and
/// appends its sibling members after the text.
///
/// PARITY: `_pageable_text` (upstream).
pub fn pageable_text(content: &str) -> Pageable {
    let payload: serde_json::Value = match serde_json::from_str(content) {
        Ok(value) => value,
        Err(_) => return Pageable::whole(content),
    };
    let map = match payload.as_object() {
        Some(map) if !map.is_empty() => map,
        _ => return Pageable::whole(content),
    };
    if map.contains_key("result")
        && map.keys().all(|k| MCP_ENVELOPE_KEYS.contains(&k.as_str()))
    {
        match map.get("result").and_then(serde_json::Value::as_str) {
            Some(text) if !text.is_empty() => {
                let mut extras: BTreeMap<String, serde_json::Value> = BTreeMap::new();
                for (k, v) in map {
                    if k != "result" {
                        extras.insert(k.clone(), v.clone());
                    }
                }
                if extras.is_empty() {
                    return Pageable {
                        text: text.to_string(),
                        lead: String::new(),
                        trail: String::new(),
                        command_output: false,
                    };
                }
                let metadata = json_pretty_1(
                    &serde_json::Value::Object(
                        extras.into_iter().collect::<serde_json::Map<_, _>>(),
                    ),
                    0,
                );
                return Pageable {
                    text: text.to_string(),
                    lead: String::new(),
                    trail: format!(
                        "\n\n{ENVELOPE_METADATA_TAG}\n{metadata}\n{ENVELOPE_METADATA_CLOSING_TAG}\n"
                    ),
                    command_output: false,
                };
            }
            Some(_) | None => return Pageable::whole(content),
        }
    }
    pageable_tool_json(content, map)
}

/// Lead + head window + elision marker + tail window for command output.
/// `generate_preview` is a head truncation: even with `exit_code`/`error`
/// in the lead, a failing build's error line sits at the END of a large
/// output. `None` when the page is not command output, fits whole, or has
/// no room for a meaningful tail. The elision is preview-only; the
/// spillover file keeps the full output.
///
/// PARITY: `_head_tail_preview` (upstream).
pub fn head_tail_preview(page: &Pageable, max_chars: usize) -> Option<(String, bool)> {
    if !page.command_output {
        return None;
    }
    let lead_len = page.lead.chars().count() as i64;
    let out_len = page.text.chars().count() as i64;
    if out_len <= max_chars as i64 - lead_len {
        return None;
    }
    let tail_target =
        (PREVIEW_TAIL_CHARS as i64).max((max_chars as i64 - lead_len) / 5);
    let mut tail: String = page
        .text
        .chars()
        .skip(out_len.saturating_sub(tail_target).max(0) as usize)
        .collect();
    if !tail.is_empty() {
        let body = &tail[..tail.len().saturating_sub(1)];
        if body.contains('\n') {
            if let Some(idx) = tail.find('\n') {
                tail = tail[idx + 1..].to_string();
            }
        }
    }
    let tail_len = tail.chars().count() as i64;
    let head_budget = max_chars as i64 - lead_len - tail_len - PREVIEW_MARKER_SLACK as i64;
    let head_len = page.text.chars().count() as i64;
    if head_budget <= 0 || head_len - tail_len <= head_budget {
        return None;
    }
    let mut head: String = page.text.chars().take(head_budget as usize).collect();
    if let Some(idx) = head.rfind('\n') {
        if head[..idx].chars().count() > head_budget as usize / 2 {
            head.truncate(idx + 1);
        }
    }
    let hidden = head_len - head.chars().count() as i64 - tail_len;
    // Neutral on purpose: the inline fallback for a failed save reuses
    // this preview, so the marker must not claim a saved file.
    let marker = format!("\n[... {hidden} chars elided ...]\n");
    Some((format!("{}{head}{marker}{tail}", page.lead), true))
}

/// Layer 2: persist an oversized result, return preview + path.
/// `threshold` overrides `config.resolve_threshold(tool_name)`; falls
/// back to inline truncation when no write location succeeds.
///
/// Always persists host-side first (the canonical home); remote
/// backends reference the mounted path when readable, else write into
/// the sandbox temp dir.
///
/// PARITY: `maybe_persist_tool_result` (upstream).
#[allow(clippy::too_many_arguments)]
pub fn maybe_persist_tool_result(
    content: &str,
    tool_name: &str,
    tool_use_id: &str,
    executor: Option<&dyn SandboxExecutor>,
    sandbox_env: Option<&dyn SandboxEnv>,
    _temp_dir: Option<&str>,
    config: &BudgetConfig,
    threshold: Option<BudgetThreshold>,
) -> String {
    let effective_threshold = match threshold {
        Some(t) => t,
        None => config.resolve_threshold(tool_name),
    };
    if effective_threshold.is_infinite() {
        return content.to_string();
    }
    let threshold_chars = match effective_threshold {
        BudgetThreshold::Chars(c) => c,
        BudgetThreshold::Infinite => return content.to_string(),
    };
    let len = content.chars().count();
    if len <= threshold_chars {
        return content.to_string();
    }
    // The size decision stays on the raw inline result (that is what
    // cost context); the file and the preview carry the pageable text
    // inside an MCP envelope.
    let page = pageable_text(content);
    let persisted_content = page.content();
    let persisted_len = persisted_content.chars().count();

    let filename = safe_result_filename(tool_use_id);
    let (preview, has_more) = head_tail_preview(&page, config.preview_size)
        .unwrap_or_else(|| generate_preview(&persisted_content, config.preview_size));
    let build = |path: &str| build_persisted_message(&preview, has_more, persisted_len, path);

    // Always persist host-side first: cache/spillover is the single
    // canonical home.
    let host_path = write_to_spillover(&persisted_content, &filename);
    let host_side = sandbox_env.is_none();
    if host_side {
        if let Some(path) = host_path {
            log::info!(
                "Persisted large tool result: {tool_name} ({tool_use_id}, {len} chars -> {path})"
            );
            return build(&path);
        }
    } else if let Some(env) = sandbox_env {
        // Remote backend: reference the mounted path when readable, else
        // the sandbox temp dir.
        if let Some(visible) = sandbox_visible_spillover_path(host_path.as_deref(), env) {
            let host_suffix = host_path
                .map(|p| format!(" [host: {p}]"))
                .unwrap_or_default();
            log::info!(
                "Persisted large tool result: {tool_name} ({tool_use_id}, {len} chars -> \
                 {visible}{host_suffix})"
            );
            return build_persisted_message(&preview, has_more, persisted_len, &visible);
        }
        let remote_path = format!("{}/{}", resolve_storage_dir(Some(env)), filename);
        if let Some(executor) = executor {
            match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                write_to_sandbox(&persisted_content, &remote_path, executor, env.stdin_mode())
            })) {
                Ok(true) => {
                    log::info!(
                        "Persisted large tool result: {tool_name} ({tool_use_id}, {len} chars -> \
                         {remote_path})"
                    );
                    return build(&remote_path);
                }
                _ => {
                    log::warn!("Sandbox write failed for {tool_use_id}");
                }
            }
        }
    }
    log::info!("Inline-truncating large tool result: {tool_name} ({len} chars, no sandbox write)");
    format!(
        "{}\n\n[Truncated: tool response was {} chars. Full output could not be saved to sandbox.]",
        preview,
        group_thousands(len)
    )
}

/// Characters of TEXT a tool message carries: a string's length, or the
/// summed text parts of a multimodal part list (image parts are governed
/// by the vision embed budget, and a list's `len` counts parts).
///
/// PARITY: `_content_text_size` (upstream).
pub fn content_text_size(content: &serde_json::Value) -> usize {
    match content {
        serde_json::Value::String(s) => s.chars().count(),
        serde_json::Value::Array(parts) => parts
            .iter()
            .filter_map(|p| {
                if p.get("type").and_then(serde_json::Value::as_str) == Some("text") {
                    p.get("text")
                        .and_then(serde_json::Value::as_str)
                        .map(|t| t.chars().count())
                } else {
                    None
                }
            })
            .sum(),
        _ => 0,
    }
}

/// Persist the largest non-persisted text part of a multimodal list;
/// `(new parts, chars saved)`. `None` when nothing spilled.
///
/// PARITY: `_spill_largest_text_part` (upstream).
fn spill_largest_text_part(
    parts: &[serde_json::Value],
    tool_use_id: &str,
    executor: Option<&dyn SandboxExecutor>,
    sandbox_env: Option<&dyn SandboxEnv>,
    temp_dir: Option<&str>,
    config: &BudgetConfig,
) -> Option<(Vec<serde_json::Value>, usize)> {
    let mut best: Option<(usize, usize)> = None;
    for (i, part) in parts.iter().enumerate() {
        let is_text = part.get("type").and_then(serde_json::Value::as_str) == Some("text");
        let text = part.get("text").and_then(serde_json::Value::as_str);
        if let (true, Some(text)) = (is_text, text) {
            if text.contains(PERSISTED_OUTPUT_TAG) {
                continue;
            }
            let size = text.chars().count();
            if best.map_or(true, |(_, best_size)| size > best_size) {
                best = Some((i, size));
            }
        }
    }
    let (idx, _) = best?;
    let text = parts[idx]
        .get("text")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("");
    let replacement = maybe_persist_tool_result(
        text,
        BUDGET_TOOL_NAME,
        &format!("{tool_use_id}_part{idx}"),
        executor,
        sandbox_env,
        temp_dir,
        config,
        Some(BudgetThreshold::Chars(0)),
    );
    if replacement == text {
        return None;
    }
    let saved = text
        .chars()
        .count()
        .saturating_sub(replacement.chars().count());
    let mut new_parts = parts.to_vec();
    new_parts[idx]["text"] = serde_json::Value::String(replacement);
    Some((new_parts, saved))
}

/// Layer 3: enforce aggregate budget across all tool results in a turn.
/// Persists the largest non-persisted results first until the turn's
/// aggregate is under budget. A multimodal result (part list) counts its
/// text characters and spills its largest text part; its images stay
/// inline. Mutates the list in-place.
///
/// PARITY: `enforce_turn_budget` (upstream).
#[allow(clippy::too_many_arguments)]
pub fn enforce_turn_budget(
    tool_messages: &mut [serde_json::Value],
    executor: Option<&dyn SandboxExecutor>,
    sandbox_env: Option<&dyn SandboxEnv>,
    temp_dir: Option<&str>,
    config: &BudgetConfig,
) {
    let mut candidates: Vec<(usize, usize)> = Vec::new();
    let mut total_size: usize = 0;
    for (i, msg) in tool_messages.iter().enumerate() {
        let content = msg.get("content").map(content_text_size).unwrap_or(0);
        total_size += content;
        let is_list = msg.get("content").map_or(false, |c| c.is_array());
        let persisted = msg
            .get("content")
            .and_then(serde_json::Value::as_str)
            .map_or(false, |s| s.contains(PERSISTED_OUTPUT_TAG));
        if is_list || !persisted {
            candidates.push((i, content));
        }
    }
    if total_size <= config.turn_budget {
        return;
    }
    candidates.sort_by_key(|(_, size)| std::cmp::Reverse(*size));

    for (idx, size) in candidates {
        if total_size <= config.turn_budget {
            break;
        }
        let tool_use_id = tool_messages[idx]
            .get("tool_call_id")
            .and_then(serde_json::Value::as_str)
            .map(|s| s.to_string())
            .unwrap_or_else(|| format!("budget_{idx}"));
        if tool_messages[idx]
            .get("content")
            .map_or(false, |c| c.is_array())
        {
            let parts = tool_messages[idx]["content"]
                .as_array()
                .cloned()
                .unwrap_or_default();
            if let Some((new_parts, saved)) =
                spill_largest_text_part(&parts, &tool_use_id, executor, sandbox_env, temp_dir, config)
            {
                total_size = total_size.saturating_sub(saved);
                if let Some(obj) = tool_messages[idx].as_object_mut() {
                    obj.insert(
                        "content".to_string(),
                        serde_json::Value::Array(new_parts),
                    );
                }
                log::info!(
                    "Budget enforcement: persisted a text part of tool result {tool_use_id} ({saved} chars)"
                );
            }
            continue;
        }
        let content = tool_messages[idx]
            .get("content")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("")
            .to_string();
        let replacement = maybe_persist_tool_result(
            &content,
            BUDGET_TOOL_NAME,
            &tool_use_id,
            executor,
            sandbox_env,
            temp_dir,
            config,
            Some(BudgetThreshold::Chars(0)),
        );
        if replacement != content {
            total_size = total_size.saturating_sub(size) + replacement.chars().count();
            if let Some(obj) = tool_messages[idx].as_object_mut() {
                obj.insert(
                    "content".to_string(),
                    serde_json::Value::String(replacement),
                );
            }
            log::info!("Budget enforcement: persisted tool result {tool_use_id} ({size} chars)");
        }
    }
}

/// Comma-group a usize for display (Python's `:,` formatting).
fn group_thousands(n: usize) -> String {
    let digits = n.to_string();
    let bytes = digits.as_bytes();
    let mut out = String::new();
    for (i, b) in bytes.iter().enumerate() {
        if i > 0 && (bytes.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(*b as char);
    }
    out
}

// --- Classification ---

/// True when a tool result proves the tool may have changed state.
/// Unknown/plugin/MCP tools stay effect-capable by default.
///
/// PARITY: `tool_may_have_side_effect` (upstream).
pub fn tool_may_have_side_effect(tool_name: &str) -> bool {
    !NO_EFFECT_TOOL_NAMES.contains(&tool_name)
}

/// True when `result` (JSON string) is a harness guardrail refusal: the
/// body still carries `"error"` so the model reads it as a stop signal,
/// but nothing failed.
///
/// PARITY: `is_guardrail_refusal` (upstream, string form).
pub fn is_guardrail_refusal(result: &str) -> bool {
    match serde_json::from_str::<serde_json::Value>(result.trim()) {
        Ok(value) => is_guardrail_refusal_value(&value),
        Err(_) => false,
    }
}

/// [`is_guardrail_refusal`] for an already-parsed result.
pub fn is_guardrail_refusal_value(result: &serde_json::Value) -> bool {
    result
        .get(GUARDRAIL_REFUSAL_KEY)
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false)
}

fn failure_marker_regex() -> &'static fancy_regex::Regex {
    static RE: OnceLock<fancy_regex::Regex> = OnceLock::new();
    RE.get_or_init(|| {
        fancy_regex::Regex::new(
            r#""(?:error|failed)"(?!\s*:\s*(?:null|false|0|""|\[\]|\{\})\s*(?:[,}\]]|$))"#,
        )
        .expect("valid regex")
    })
}

/// Last-resort text test for a failed tool result: a non-empty
/// `"error"`/`"failed"` STARTING in the first 500 chars (a quoted key
/// whose value is empty — `"error": null`, `"failed": 0` — is not a
/// failure), or a body starting with `Error`. The value is read past
/// the cut, so an `"error": null` straddling char 500 is not mistaken
/// for a truncated one.
///
/// PARITY: `has_failure_marker` (upstream).
pub fn has_failure_marker(result: &str) -> bool {
    let head: String = result.chars().take(600).collect();
    let fail_in_head = failure_marker_regex()
        .find_iter(&head)
        .filter_map(Result::ok)
        .any(|m| head[..m.start()].chars().count() < 500);
    fail_in_head || result.starts_with("Error")
}

fn rate_limit_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)rate[\s_-]?limit|too many requests|\b429\b").expect("valid regex")
    })
}

fn retry_after_value(value: &serde_json::Value) -> bool {
    match value {
        serde_json::Value::Null => false,
        serde_json::Value::Bool(b) => *b,
        serde_json::Value::Number(n) => n.as_f64().map_or(false, |f| f != 0.0),
        serde_json::Value::String(s) => !s.is_empty(),
        serde_json::Value::Array(a) => !a.is_empty(),
        serde_json::Value::Object(m) => !m.is_empty(),
    }
}

/// True when a FAILED result says the backend throttled the call (a
/// `retry_after` field, a 429 status, or rate-limit wording in its
/// error). Only meaningful for results already judged failed.
///
/// PARITY: `is_rate_limited` (upstream, string form).
pub fn is_rate_limited(result: &str) -> bool {
    match serde_json::from_str::<serde_json::Value>(result.trim()) {
        Ok(value) => is_rate_limited_value(&value),
        Err(_) => rate_limit_regex()
            .is_match(&result.chars().take(500).collect::<String>())
            .unwrap_or(false),
    }
}

/// [`is_rate_limited`] for an already-parsed result.
pub fn is_rate_limited_value(result: &serde_json::Value) -> bool {
    let data = match result.as_object() {
        Some(map) => map,
        None => return false,
    };
    for key in ["retry_after", "retryAfter", "retry_after_seconds", "retry_after_ms"] {
        if data.get(key).map_or(false, retry_after_value) {
            return true;
        }
    }
    for key in ["status", "status_code", "code"] {
        let is_429 = match data.get(key) {
            Some(serde_json::Value::Number(n)) => n.as_i64() == Some(429),
            Some(serde_json::Value::String(s)) => s == "429",
            _ => false,
        };
        if is_429 {
            return true;
        }
    }
    let text = match data.get("error") {
        Some(serde_json::Value::Object(err)) => err
            .get("message")
            .or_else(|| err.get("code"))
            .and_then(|v| v.as_str())
            .unwrap_or(""),
        Some(serde_json::Value::String(s)) => s.as_str(),
        _ => return false,
    };
    rate_limit_regex().is_match(text).unwrap_or(false)
}

/// Error text when a JSON-object result failed by SHAPE rather than by
/// its top-level `error`: a `status` of failed/error, or a `results`
/// batch where EVERY item carries an error. None for a clean or partial
/// result.
///
/// PARITY: `shape_failure_error` (upstream).
pub fn shape_failure_error(data: &serde_json::Map<String, serde_json::Value>) -> Option<String> {
    if let Some(status) = data.get("status").and_then(serde_json::Value::as_str) {
        if status.eq_ignore_ascii_case("failed") || status.eq_ignore_ascii_case("error") {
            return Some(status.to_string());
        }
    }
    let items = data.get("results").and_then(serde_json::Value::as_array)?;
    if items.is_empty() || !items.iter().all(|i| i.is_object()) {
        return None;
    }
    let errors: Vec<&serde_json::Value> = items
        .iter()
        .map(|i| i.get("error").unwrap_or(&serde_json::Value::Null))
        .collect();
    if errors.iter().any(|e| !retry_after_value(e)) {
        return None;
    }
    match errors[0] {
        serde_json::Value::String(s) => Some(s.clone()),
        serde_json::Value::Object(err) => Some(
            err.get("message")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string())
                .unwrap_or_else(|| errors[0].to_string()),
        ),
        other => Some(other.to_string()),
    }
}

/// True when a file mutation result proves the write landed.
///
/// PARITY: `file_mutation_result_landed` (upstream).
pub fn file_mutation_result_landed(tool_name: &str, result: &str) -> bool {
    if !FILE_MUTATING_TOOL_NAMES.contains(&tool_name) {
        return false;
    }
    let data: serde_json::Value = match serde_json::from_str(result.trim()) {
        Ok(value) => value,
        Err(_) => return false,
    };
    let data = match data.as_object() {
        Some(map) => map,
        None => return false,
    };
    if data.get("error").map_or(false, retry_after_value) {
        return false;
    }
    match tool_name {
        "write_file" => data.contains_key("bytes_written"),
        "patch" => data.get("success").and_then(serde_json::Value::as_bool).unwrap_or(false),
        _ => false,
    }
}

fn tool_error_strip_regexes() -> &'static Vec<Regex> {
    static RES: OnceLock<Vec<Regex>> = OnceLock::new();
    RES.get_or_init(|| {
        [
            r"(?i)</?(?:tool_call|function_call|result|response|output|input|system|assistant|user)>",
            r"(?m)^\s*```(?:json|xml|html|markdown)?\s*",
            r"(?m)\s*```\s*$",
            r"(?s)<!\[CDATA\[.*?\]\]>",
        ]
        .iter()
        .map(|p| Regex::new(p).expect("valid regex"))
        .collect()
    })
}

/// Strip structural framing tokens from a tool error before the model
/// sees it, and cap the length.
///
/// PARITY: `_sanitize_tool_error` (upstream).
pub fn sanitize_tool_error(error_msg: &str) -> String {
    if error_msg.is_empty() {
        return "[TOOL_ERROR] ".to_string();
    }
    let mut sanitized = error_msg.to_string();
    for pattern in tool_error_strip_regexes() {
        sanitized = pattern.replace_all(&sanitized, "").into_owned();
    }
    if sanitized.chars().count() > TOOL_ERROR_MAX_LEN {
        sanitized = sanitized.chars().take(TOOL_ERROR_MAX_LEN - 3).collect::<String>();
        sanitized.push_str("...");
    }
    format!("[TOOL_ERROR] {sanitized}")
}

// --- Archive pointers ---

fn archive_path_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?:^|[/\\])(?:spillover|hermes-results|pruned)[/\\][^/\\]+$").expect("valid regex")
    })
}

fn pruned_archive_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?:^|[/\\])cache[/\\]pruned[/\\][^/\\]+\.(?:json|txt)$").expect("valid regex")
    })
}

fn archive_pointer_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r" — full result: \S*cache/pruned/[A-Za-z0-9_.-]+").expect("valid regex")
    })
}

fn archive_list_block_regex() -> &'static fancy_regex::Regex {
    static RE: OnceLock<fancy_regex::Regex> = OnceLock::new();
    RE.get_or_init(|| {
        fancy_regex::Regex::new(
            &format!(
                r"\n*{}(?:\n- [^\n]*cache/pruned/[A-Za-z0-9_.-]+)+(?=\n|$)",
                regex::escape(ARCHIVE_LIST_HEADING)
            ),
        )
        .expect("valid regex")
    })
}

/// Extra read_file not-found fields for a persisted-tool-result path:
/// the archive was pruned, so the model gets "expired" instead of a
/// generic miss it might take for a typo. None for other paths.
///
/// PARITY: `expired_archive_fields` (upstream); the hint string is the
/// payload, its presence marks expiry.
pub fn expired_archive_fields(path: &str) -> Option<String> {
    if !archive_path_regex().is_match(path).unwrap_or(false) {
        return None;
    }
    Some(
        "This was a persisted tool result archive and it has expired (pruned with its \
         session or by the cache sweep); the full output is no longer recoverable. Inspect \
         the current state before re-running the original tool — the call that produced it \
         may already have taken effect."
            .to_string(),
    )
}

/// True for a prune archive (`cache/pruned/<name>.json|.txt`):
/// `read_file` pages its text.
///
/// PARITY: `is_pruned_archive` (upstream).
pub fn is_pruned_archive(path: &str) -> bool {
    pruned_archive_regex().is_match(path).unwrap_or(false)
}

/// True for a prune stub that names its archived original: already
/// shortened, never re-summarized.
///
/// PARITY: `has_archive_pointer` (upstream).
pub fn has_archive_pointer(content: &str) -> bool {
    content.len() < 2_000
        && content.contains(ARCHIVE_POINTER_SEP)
        && archive_pointer_regex().is_match(content).unwrap_or(false)
}

/// `summary` without the archive list block(s) a compaction appended.
/// Only the generated shape matches, so a quoted heading in summary
/// text survives.
///
/// PARITY: `strip_archive_list` (upstream).
pub fn strip_archive_list(summary: &str) -> String {
    if !summary.contains(ARCHIVE_LIST_HEADING) {
        return summary.to_string();
    }
    match archive_list_block_regex().replace_all(summary, "") {
        Ok(stripped) => stripped.trim_end().to_string(),
        Err(_) => summary.to_string(),
    }
}
