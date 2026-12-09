//! Unified tool-result budget, truncation, storage and classification.
//!
//! PARITY: `tools/results.py` @ a6d60ed (1:1 observable behavior, not
//! line-for-line translation). Sections, in upstream order: budget, output
//! limits, truncation, storage (spillover / archive / pageable / persist /
//! turn budget), classification (side effects, guardrails, failure markers,
//! rate limits, error shape, mutation landing, error sanitizing).
//!
//! Reuse (ponytail: no duplication): output-limit resolution and the
//! sandbox-execution traits live in their existing modules and are
//! re-exported here; this module owns the unified `BudgetConfig` shape
//! (with the `mcp_result_size` knob), truncation, pageable rendering,
//! archive pointers, persistence entry points and classification.
//! `crate::budget_config` / `crate::tool_result_storage` are the older
//! b9aa928 / 5d59366 splits; behavior there is unchanged.
//!
//! DOCUMENTED DIVERGENCES (same names as upstream where one exists):
//! - `redact_exact_values` (agent redaction crate, unported) is an injectable
//!   hook (`set_redact_hook`); default is identity. Non-secret text is
//!   byte-identical either way.
//! - `budget_for_context_window` / spillover-retention read
//!   `hermes_cli.config` upstream; here they read injectable hooks
//!   (`set_mcp_result_size_loader`, `set_retention_days_loader`) defaulting to
//!   the built-in defaults. Same pattern as `tool_output_limits`.
//! - Hosted scope (`terminal_backends.hosted_scope`, `_persist_hosted`) and
//!   the sandbox archive-backend probe (`terminal_env`, credential-file path
//!   translation) are deferred: outside a hosted scope upstream also takes
//!   the host-spillover path, which is what this module implements.
//! - `referenced_archive_refs` (state.db scan via persistence) is a hook
//!   (`set_referenced_loader`); default `None` means UNKNOWN, so the sweep
//!   fails closed and keeps files, exactly like upstream on unreadable DB.
//! - `BudgetConfig` is `Clone`, not frozen-identity: `budget_for_context_window(None)`
//!   returns an equal value, not the same object (upstream `is DEFAULT_BUDGET`).
//! - `enforce_turn_budget` mutates in place and returns `()` (Rust cannot
//!   return the borrowed slice); same object, same order, same content updates.
//! - `shape_failure_error` renders a non-string scalar via JSON (`true` not
//!   `True`); string errors — the only ones tests assert — are identical.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use fancy_regex::Regex as FancyRegex;
use once_cell::sync::Lazy;
use regex::Regex;
use serde_json::Value;
use sha2::{Digest, Sha256};

pub use crate::budget_config::BudgetThreshold;
pub use crate::tool_result_storage::{
    SandboxEnv, SandboxExecutor, PERSISTED_OUTPUT_CLOSING_TAG, PERSISTED_OUTPUT_TAG,
    SPILLOVER_SUBDIR,
};
pub use crate::tool_output_limits::{
    get_max_bytes, get_max_line_length, get_max_lines, get_tool_output_limits,
    reset_tool_output_limits_cache, ToolOutputLimits, DEFAULT_MAX_BYTES, DEFAULT_MAX_LINES,
    DEFAULT_MAX_LINE_LENGTH,
};

// --- Budget ---

/// Tools whose thresholds are never overridden. `read_file=inf` prevents
/// infinite persist->read->persist loops.
pub const PINNED_TOOL_READ_FILE: &str = "read_file";

/// Single source of truth for the defaults.
pub const DEFAULT_RESULT_SIZE_CHARS: usize = 100_000;
pub const DEFAULT_TURN_BUDGET_CHARS: usize = 200_000;
pub const DEFAULT_PREVIEW_SIZE_CHARS: usize = 1_500;

/// Tighter per-result default for `mcp_` tools (config `tool_budget.mcp_result_size_chars`).
pub const DEFAULT_MCP_RESULT_SIZE_CHARS: usize = 50_000;
/// Same prefix the untrusted-content wrapper keys on.
pub const MCP_TOOL_PREFIX: &str = "mcp_";

const CHARS_PER_TOKEN: i64 = 4;
const PER_RESULT_WINDOW_FRACTION: f64 = 0.15;
const PER_TURN_WINDOW_FRACTION: f64 = 0.30;
const MIN_RESULT_SIZE_CHARS: i64 = 8_000;
const MIN_TURN_BUDGET_CHARS: i64 = 16_000;

/// PRUNED originals live here (`session_rules.media`).
pub const PRUNED_SUBDIR: &str = "cache/pruned";

/// Config-reader hook for `tool_budget.mcp_result_size_chars`.
pub type McpSizeLoader = fn() -> Option<usize>;
static MCP_SIZE_LOADER: Mutex<Option<McpSizeLoader>> = Mutex::new(None);

/// Wire the config reader (owned by hermes-config when that crate lands).
pub fn set_mcp_result_size_loader(loader: McpSizeLoader) {
    *MCP_SIZE_LOADER.lock().unwrap_or_else(|e| e.into_inner()) = Some(loader);
}

/// Clear the injected config reader (restores built-in default).
pub fn clear_mcp_result_size_loader() {
    *MCP_SIZE_LOADER.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

fn configured_mcp_result_size() -> usize {
    let opt: Option<McpSizeLoader> =
        *MCP_SIZE_LOADER.lock().unwrap_or_else(|e| e.into_inner());
    let raw = opt
        .and_then(|f| std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).ok())
        .flatten();
    match raw {
        Some(n) if n > 0 => n,
        _ => DEFAULT_MCP_RESULT_SIZE_CHARS,
    }
}

/// Immutable budget constants: per-result threshold, per-turn aggregate,
/// inline snippet size, MCP per-result size, per-tool overrides.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BudgetConfig {
    pub default_result_size: usize,
    pub turn_budget: usize,
    pub preview_size: usize,
    pub mcp_result_size: usize,
    pub tool_overrides: HashMap<String, usize>,
}

impl Default for BudgetConfig {
    fn default() -> Self {
        BudgetConfig {
            default_result_size: DEFAULT_RESULT_SIZE_CHARS,
            turn_budget: DEFAULT_TURN_BUDGET_CHARS,
            preview_size: DEFAULT_PREVIEW_SIZE_CHARS,
            mcp_result_size: DEFAULT_MCP_RESULT_SIZE_CHARS,
            tool_overrides: HashMap::new(),
        }
    }
}

/// The default budget — matches the historical hardcoded behavior exactly.
pub static DEFAULT_BUDGET: Lazy<BudgetConfig> = Lazy::new(BudgetConfig::default);

impl BudgetConfig {
    /// Priority: pinned -> tool_overrides -> mcp_ prefix -> registry -> default.
    /// MCP and registry values are capped at `default_result_size`.
    pub fn resolve_threshold(&self, tool_name: &str) -> BudgetThreshold {
        if tool_name == PINNED_TOOL_READ_FILE {
            return BudgetThreshold::Infinite;
        }
        if let Some(v) = self.tool_overrides.get(tool_name) {
            return BudgetThreshold::Chars(*v);
        }
        if tool_name.starts_with(MCP_TOOL_PREFIX) {
            return BudgetThreshold::Chars(self.mcp_result_size.min(self.default_result_size));
        }
        let registry_value =
            crate::registry::registry().get_max_result_size(tool_name, Some(self.default_result_size as i64));
        if registry_value >= i64::MAX {
            return BudgetThreshold::Infinite;
        }
        if registry_value < 0 {
            return BudgetThreshold::Chars(self.default_result_size);
        }
        BudgetThreshold::Chars((registry_value as usize).min(self.default_result_size))
    }
}

/// Budget scaled to the model's context window; proportional values are
/// clamped to the defaults as a CAP and floored so a preview survives.
pub fn budget_for_context_window(context_length: Option<i64>) -> BudgetConfig {
    let mcp_result_size = configured_mcp_result_size();
    let context_length = context_length.unwrap_or(0);
    if context_length <= 0 {
        if mcp_result_size == DEFAULT_MCP_RESULT_SIZE_CHARS {
            return BudgetConfig::default();
        }
        return BudgetConfig {
            mcp_result_size,
            ..BudgetConfig::default()
        };
    }
    let window_chars = context_length * CHARS_PER_TOKEN;
    BudgetConfig {
        default_result_size: (MIN_RESULT_SIZE_CHARS)
            .max(((window_chars as f64) * PER_RESULT_WINDOW_FRACTION) as i64)
            .min(DEFAULT_RESULT_SIZE_CHARS as i64) as usize,
        turn_budget: (MIN_TURN_BUDGET_CHARS)
            .max(((window_chars as f64) * PER_TURN_WINDOW_FRACTION) as i64)
            .min(DEFAULT_TURN_BUDGET_CHARS as i64) as usize,
        preview_size: DEFAULT_PREVIEW_SIZE_CHARS,
        mcp_result_size,
        tool_overrides: HashMap::new(),
    }
}

// --- Truncation ---

/// 40% head / 60% tail split.
pub const HEAD_RATIO: f64 = 0.4;

/// Redaction hook replacing `agent.redaction.exact_stream.redact_exact_values`.
pub type RedactHook = fn(&str) -> String;
static REDACT_HOOK: Mutex<Option<RedactHook>> = Mutex::new(None);

/// Wire the secret-redaction hook (owned by the agent redaction crate).
pub fn set_redact_hook(hook: RedactHook) {
    *REDACT_HOOK.lock().unwrap_or_else(|e| e.into_inner()) = Some(hook);
}

/// Clear the redaction hook (restores identity).
pub fn clear_redact_hook() {
    *REDACT_HOOK.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

fn redact_exact_values(text: &str) -> String {
    let opt: Option<RedactHook> = *REDACT_HOOK.lock().unwrap_or_else(|e| e.into_inner());
    match opt {
        Some(f) => std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(text)))
            .unwrap_or_else(|_| text.to_string()),
        None => text.to_string(),
    }
}

/// `... [LABEL TRUNCATED - OMITTED unit omitted out of TOTAL total] ...`
/// with Python `:,` thousands grouping.
pub fn truncation_notice(omitted: usize, total: usize, label: &str, unit: &str) -> String {
    format!(
        "\n\n... [{} TRUNCATED - {} {} omitted out of {} total] ...\n\n",
        label,
        group_thousands(omitted),
        unit,
        group_thousands(total)
    )
}

/// `(head, tail)` character budgets for `budget` total.
pub fn head_tail_split(budget: usize) -> (usize, usize) {
    let head = (budget as f64 * HEAD_RATIO) as usize;
    (head, budget - head)
}

fn take_chars(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

fn last_chars(s: &str, n: usize) -> String {
    let total: usize = s.chars().count();
    s.chars().skip(total.saturating_sub(n)).collect()
}

/// `text` unchanged when it fits `max_chars`; otherwise head + notice + tail
/// (kept text is exactly `max_chars`; the notice rides on top).
pub fn truncate_head_tail(text: &str, max_chars: usize, label: &str) -> String {
    if text.chars().count() <= max_chars {
        return text.to_string();
    }
    let redacted = redact_exact_values(text);
    if redacted.chars().count() <= max_chars {
        return redacted;
    }
    let (head, tail) = head_tail_split(max_chars);
    let len = redacted.chars().count();
    let omitted = len.saturating_sub(head + tail);
    format!(
        "{}{}{}",
        take_chars(&redacted, head),
        truncation_notice(omitted, len, label, "chars"),
        last_chars(&redacted, tail)
    )
}

// --- Storage ---

/// Canonical home is host-side `$HERMES_HOME/cache/spillover/{id}.txt`.
pub fn get_spillover_dir() -> PathBuf {
    hermes_constants::get_hermes_home().join(SPILLOVER_SUBDIR)
}

/// Fallback spillover age only (unreadable config); the real default is the
/// session retention window.
pub const SPILLOVER_MAX_AGE_HOURS: i64 = 24;

/// Retention-days hook replacing `hermes_cli.config.load_config_readonly`
/// for `sessions.retention_days`. `None` = unreadable config.
pub type RetentionDaysLoader = fn() -> Option<f64>;
static RETENTION_LOADER: Mutex<Option<RetentionDaysLoader>> = Mutex::new(None);

/// Wire the retention config reader.
pub fn set_retention_days_loader(loader: RetentionDaysLoader) {
    *RETENTION_LOADER.lock().unwrap_or_else(|e| e.into_inner()) = Some(loader);
}

/// Clear the retention config reader.
pub fn clear_retention_days_loader() {
    *RETENTION_LOADER.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// Default spillover age = session retention window, floored at the legacy
/// 24h cache age (`retention_days: 0` must not delete a just-written spill).
pub fn spillover_retention_hours() -> i64 {
    let opt: Option<RetentionDaysLoader> =
        *RETENTION_LOADER.lock().unwrap_or_else(|e| e.into_inner());
    let days = opt
        .and_then(|f| std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).ok())
        .flatten();
    match days {
        Some(d) if d.is_finite() => SPILLOVER_MAX_AGE_HOURS.max((d * 24.0) as i64),
        _ => SPILLOVER_MAX_AGE_HOURS,
    }
}

const STORAGE_FALLBACK_DIR: &str = "hermes-results";
const MAX_RESULT_FILENAME_STEM: usize = 120;
const BUDGET_TOOL_NAME: &str = "__budget_enforcement__";

/// The exact key set `tools/mcp/handlers.py::_render_call_tool_result` emits.
const MCP_ENVELOPE_KEYS: &[&str] = &["result", "structuredContent", "_meta"];
const ENVELOPE_METADATA_TAG: &str = "<mcp-result-metadata>";
const ENVELOPE_METADATA_CLOSING_TAG: &str = "</mcp-result-metadata>";
const TOOL_METADATA_TAG: &str = "<tool-result-metadata>";
const TOOL_METADATA_CLOSING_TAG: &str = "</tool-result-metadata>";

/// Reference-set hook replacing the state.db scan. `None` = UNKNOWN
/// (unreadable database) so the sweep fails closed and keeps files.
pub type ReferencedLoader = fn(&Path) -> Option<HashSet<String>>;
static REFERENCED_LOADER: Mutex<Option<ReferencedLoader>> = Mutex::new(None);

/// Wire the transcript-reference reader (owned by the persistence crate).
pub fn set_referenced_loader(loader: ReferencedLoader) {
    *REFERENCED_LOADER.lock().unwrap_or_else(|e| e.into_inner()) = Some(loader);
}

/// Clear the transcript-reference reader.
pub fn clear_referenced_loader() {
    *REFERENCED_LOADER.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

fn referenced_names(archive_dir: &Path) -> Option<HashSet<String>> {
    let opt: Option<ReferencedLoader> =
        *REFERENCED_LOADER.lock().unwrap_or_else(|e| e.into_inner());
    opt.and_then(|f| {
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(archive_dir))).ok()
    })
    .flatten()
}

fn cutoff_secs(max_age_hours: i64) -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
        - max_age_hours as f64 * 3600.0
}

fn mtime_secs(path: &Path) -> Option<f64> {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .map(|d| d.as_secs_f64())
}

/// Unlink files in `archive_dir` older than `cutoff_secs` that no transcript
/// references. `referenced=None` (unknown set) fails closed and keeps all.
pub fn sweep_archive_dir(
    archive_dir: &Path,
    cutoff: f64,
    referenced: Option<&HashSet<String>>,
) -> usize {
    let entries = match std::fs::read_dir(archive_dir) {
        Ok(e) => e,
        Err(_) => return 0,
    };
    let mut expired: Vec<PathBuf> = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let old = mtime_secs(&path).map(|t| t < cutoff).unwrap_or(false);
        let is_file = std::fs::metadata(&path)
            .map(|m| m.is_file())
            .unwrap_or(false);
        if old && is_file {
            expired.push(path);
        }
    }
    if expired.is_empty() {
        return 0;
    }
    let referenced = match referenced {
        Some(r) => r,
        None => return 0,
    };
    let mut removed = 0;
    for f in expired {
        let name = f.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if referenced.contains(name) {
            continue;
        }
        if std::fs::remove_file(&f).is_ok() {
            removed += 1;
        }
    }
    removed
}

/// Delete archive files (`cache/spillover` and prune originals in
/// `cache/pruned`) older than `max_age_hours` (`None` = session retention
/// window). Referenced archives leave with their session, not the sweep.
pub fn cleanup_spillover_cache(max_age_hours: Option<i64>) -> usize {
    let age = max_age_hours.unwrap_or_else(spillover_retention_hours);
    let cutoff = cutoff_secs(age);
    let home = hermes_constants::get_hermes_home();
    [SPILLOVER_SUBDIR, PRUNED_SUBDIR]
        .iter()
        .map(|sub| {
            let dir = home.join(sub);
            let refs = referenced_names(&dir);
            sweep_archive_dir(&dir, cutoff, refs.as_ref())
        })
        .sum()
}

/// A single safe filename for a tool result id.
pub fn safe_result_filename(tool_use_id: &str) -> String {
    safe_result_filename_ext(tool_use_id, "txt")
}

/// [`safe_result_filename`] with an explicit extension (`json` for archives
/// whose body parses as JSON).
pub fn safe_result_filename_ext(tool_use_id: &str, ext: &str) -> String {
    let raw_id = if tool_use_id.is_empty() {
        "tool_result".to_string()
    } else {
        tool_use_id.to_string()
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
    safe_stem = safe_stem.trim_matches(|c| c == '.' || c == '_' || c == '-').to_string();
    let changed = safe_stem != raw_id;
    if safe_stem.is_empty() {
        safe_stem = "tool_result".to_string();
    }
    let mut stem = safe_stem;
    if changed || stem.chars().count() > MAX_RESULT_FILENAME_STEM {
        let mut hasher = Sha256::new();
        hasher.update(raw_id.as_bytes());
        let digest = format!("{:x}", hasher.finalize());
        let cut: String = stem.chars().take(MAX_RESULT_FILENAME_STEM).collect();
        let cut = cut.trim_end_matches(['.', '_', '-']).to_string();
        let cut = if cut.is_empty() { "tool_result".to_string() } else { cut };
        stem = format!("{}_{}", cut, &digest[..12]);
    }
    format!("{stem}.{ext}")
}

/// Truncate at last newline within max_chars. Returns (preview, has_more).
pub fn generate_preview(content: &str, max_chars: usize) -> (String, bool) {
    if content.chars().count() <= max_chars {
        return (content.to_string(), false);
    }
    let head: String = content.chars().take(max_chars).collect();
    let last_nl = head.rfind('\n');
    let cut_at = match last_nl {
        Some(idx) if idx > max_chars / 2 => idx + 1,
        _ => head.len(),
    };
    (head[..cut_at].to_string(), true)
}

/// A spill file laid out as `lead + text + trail`; only `text` is the
/// result's own text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pageable {
    pub text: String,
    pub lead: String,
    pub trail: String,
    pub command_output: bool,
}

impl Pageable {
    pub fn content(&self) -> String {
        format!("{}{}{}", self.lead, self.text, self.trail)
    }
}

fn tool_metadata_block(fields: &serde_json::Map<String, Value>) -> String {
    let metadata =
        serde_json::to_string_pretty(&Value::Object(fields.clone())).unwrap_or_else(|_| "{}".to_string());
    format!("{TOOL_METADATA_TAG}\n{metadata}\n{TOOL_METADATA_CLOSING_TAG}")
}

fn pageable_tool_json(content: &str, payload: &serde_json::Map<String, Value>) -> Pageable {
    let mut strings: Vec<(&String, &String)> = payload
        .iter()
        .filter_map(|(k, v)| v.as_str().map(|s| (k, s)))
        .collect();
    if strings.is_empty() {
        return Pageable {
            text: content.to_string(),
            lead: String::new(),
            trail: String::new(),
            command_output: false,
        };
    }
    strings.sort_by_key(|(_, v)| v.chars().count());
    let (k, v) = strings[strings.len() - 1];
    let key: String = (*k).clone();
    let text: String = (*v).clone();
    if !text.contains('\n') || text.contains('\0') || text.chars().count() < content.chars().count() / 2 {
        return Pageable {
            text: content.to_string(),
            lead: String::new(),
            trail: String::new(),
            command_output: false,
        };
    }
    let mut header = serde_json::Map::new();
    let mut trailer = serde_json::Map::new();
    header.insert("text_field".to_string(), Value::String(key.clone()));
    for (name, value) in payload {
        if name == &key {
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
        text,
        lead: format!("{}\n\n", tool_metadata_block(&header)),
        trail,
        command_output: payload.contains_key("exit_code"),
    }
}

/// Split a JSON tool result into the text it wraps and its metadata, else
/// keep `content` whole. Recognized by SHAPE, not tool name.
pub fn pageable_text(content: &str) -> Pageable {
    let payload: Value = match serde_json::from_str(content) {
        Ok(v) => v,
        Err(_) => {
            return Pageable {
                text: content.to_string(),
                lead: String::new(),
                trail: String::new(),
                command_output: false,
            }
        }
    };
    let map = match payload.as_object() {
        Some(m) if !m.is_empty() => m,
        _ => {
            return Pageable {
                text: content.to_string(),
                lead: String::new(),
                trail: String::new(),
                command_output: false,
            }
        }
    };
    if !map.contains_key("result") || !map.keys().all(|k| MCP_ENVELOPE_KEYS.contains(&k.as_str())) {
        return pageable_tool_json(content, map);
    }
    let text = match map.get("result").and_then(Value::as_str) {
        Some(t) if !t.is_empty() => t.to_string(),
        _ => {
            return Pageable {
                text: content.to_string(),
                lead: String::new(),
                trail: String::new(),
                command_output: false,
            }
        }
    };
    let extras: serde_json::Map<String, Value> = map
        .iter()
        .filter(|(k, _)| k.as_str() != "result")
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    if extras.is_empty() {
        return Pageable {
            text,
            lead: String::new(),
            trail: String::new(),
            command_output: false,
        };
    }
    let metadata =
        serde_json::to_string_pretty(&Value::Object(extras)).unwrap_or_else(|_| "{}".to_string());
    Pageable {
        text,
        lead: String::new(),
        trail: format!("\n\n{ENVELOPE_METADATA_TAG}\n{metadata}\n{ENVELOPE_METADATA_CLOSING_TAG}\n"),
        command_output: false,
    }
}

static PRUNED_ARCHIVE_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?:^|[/\\])cache[/\\]pruned[/\\][^/\\]+\.(?:json|txt)$").expect("pruned archive regex")
});

/// True for a prune archive (`cache/pruned/<name>.json|.txt`).
pub fn is_pruned_archive(path: &str) -> bool {
    PRUNED_ARCHIVE_RE.is_match(path)
}

fn json_archive_text(raw: &str) -> String {
    if raw.trim_start().starts_with('[') {
        if let Ok(Value::Array(items)) = serde_json::from_str::<Value>(raw) {
            return serde_json::to_string_pretty(&Value::Array(items)).unwrap_or_else(|_| raw.to_string());
        }
    }
    pageable_text(raw).content()
}

/// The pageable rendering of a prune archive, wrapping lines longer than
/// `max_line_length`. Returns (rendered, wrapped_any).
pub fn pageable_archive_text(raw: &str, path: &str, max_line_length: usize) -> (String, bool) {
    let text = if path.ends_with(".json") {
        json_archive_text(raw)
    } else {
        raw.to_string()
    };
    let width = max_line_length.max(1);
    let lines: Vec<&str> = text.split('\n').collect();
    if lines.iter().all(|l| l.chars().count() <= width) {
        return (text, false);
    }
    let mut out: Vec<String> = Vec::new();
    for line in lines {
        let chars: Vec<char> = line.chars().collect();
        if chars.is_empty() {
            out.push(String::new());
            continue;
        }
        for chunk in chars.chunks(width) {
            out.push(chunk.iter().collect());
        }
    }
    (out.join("\n"), true)
}

const PREVIEW_TAIL_CHARS: usize = 400;
const PREVIEW_MARKER_SLACK: usize = 96;

fn head_tail_preview(page: &Pageable, max_chars: usize) -> Option<(String, bool)> {
    if !page.command_output {
        return None;
    }
    let (lead, output) = (page.lead.clone(), page.text.clone());
    let lead_len = lead.chars().count();
    let output_len = output.chars().count();
    if output_len <= max_chars.saturating_sub(lead_len) {
        return None;
    }
    let tail_target = output_len.min(PREVIEW_TAIL_CHARS.max(
        max_chars.saturating_sub(lead_len) / 5,
    ));
    let mut tail = last_chars(&output, tail_target);
    let tail_chars = tail.chars().count();
    if tail.chars().take(tail_chars.saturating_sub(1)).any(|c| c == '\n') {
        if let Some(idx) = tail.find('\n') {
            tail = tail[idx + 1..].to_string();
        }
    }
    let tail_len = tail.chars().count();
    let head_budget = max_chars
        .saturating_sub(lead_len)
        .saturating_sub(tail_len)
        .saturating_sub(PREVIEW_MARKER_SLACK);
    if head_budget == 0 || output_len.saturating_sub(tail_len) <= head_budget {
        return None;
    }
    let mut head = take_chars(&output, head_budget);
    if let Some(idx) = head.rfind('\n') {
        if idx > head_budget / 2 {
            head = head[..idx + 1].to_string();
        }
    }
    let hidden = output_len
        .saturating_sub(head.chars().count())
        .saturating_sub(tail_len);
    let marker = format!("\n[... {} chars elided ...]\n", group_thousands(hidden));
    (format!("{lead}{head}{marker}{tail}"), true)
}

/// Build the `<persisted-output>` replacement block.
pub fn build_persisted_message(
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
        "Recovery: page through the saved file with read_file (offset/limit) or \
         process it with execute_code — do NOT re-request the same data from the \
         remote API; the archive is kept while this session's transcript references \
         it. If it is missing, inspect the current state before retrying — the call \
         that produced it may already have taken effect.\n\n",
    );
    msg.push_str(&format!("Preview (first {} chars):\n", preview.chars().count()));
    msg.push_str(preview);
    if has_more {
        msg.push_str("\n...");
    }
    msg.push('\n');
    msg.push_str(PERSISTED_OUTPUT_CLOSING_TAG);
    msg
}

static PERSISTED_PATH_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?m)^Full output saved to: (.+)$").expect("persisted path regex"));

/// File path from a `<persisted-output>` block, or `None`.
pub fn extract_persisted_path(content: &str) -> Option<String> {
    if !content.contains(PERSISTED_OUTPUT_TAG) {
        return None;
    }
    PERSISTED_PATH_RE
        .captures(content)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().trim().to_string())
        .filter(|p| !p.is_empty())
}

/// Layer 2: persist an oversized result, return preview + path. `threshold`
/// overrides `config.resolve_threshold(tool_name)`; falls back to inline
/// truncation when no write location succeeds.
pub fn maybe_persist_tool_result(
    content: &str,
    tool_name: &str,
    tool_use_id: &str,
    executor: Option<&dyn SandboxExecutor>,
    sandbox_env: Option<&dyn SandboxEnv>,
    config: &BudgetConfig,
    threshold: Option<BudgetThreshold>,
) -> String {
    let effective = threshold.unwrap_or_else(|| config.resolve_threshold(tool_name));
    if effective.is_infinite() {
        return content.to_string();
    }
    let BudgetThreshold::Chars(limit) = effective else {
        return content.to_string();
    };
    if content.chars().count() <= limit {
        return content.to_string();
    }
    // The size decision stays on the raw inline result; the file and the
    // preview carry the pageable text inside an MCP envelope.
    let page = pageable_text(content);
    let persisted_content = page.content();
    let filename = safe_result_filename(tool_use_id);
    let (preview, has_more) = head_tail_preview(&page, config.preview_size)
        .unwrap_or_else(|| generate_preview(&persisted_content, config.preview_size));
    let persisted_len = persisted_content.chars().count();

    // Always persist host-side first: cache/spillover is the single canonical home.
    let host_path = crate::tool_result_storage::write_to_spillover(&persisted_content, &filename);
    let host_side = sandbox_env.is_none();
    if host_side {
        if let Some(path) = host_path {
            log::info!(
                "Persisted large tool result: {tool_name} ({tool_use_id}, {persisted_len} chars -> {path})"
            );
            return build_persisted_message(&preview, has_more, persisted_len, &path);
        }
    } else if let Some(env) = sandbox_env {
        let visible = crate::tool_result_storage::sandbox_visible_spillover_path(
            host_path.as_deref(),
            env,
        );
        if let Some(visible) = visible {
            let with_host = match &host_path {
                Some(h) => format!("{visible} [host: {h}]"),
                None => visible.clone(),
            };
            log::info!(
                "Persisted large tool result: {tool_name} ({tool_use_id}, {persisted_len} chars -> {with_host})"
            );
            return build_persisted_message(&preview, has_more, persisted_len, &visible);
        }
        let remote_path = format!(
            "{}/{}",
            crate::tool_result_storage::resolve_storage_dir(Some(env)),
            filename
        );
        if let Some(exec) = executor {
            let wrote = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                crate::tool_result_storage::write_to_sandbox(
                    &persisted_content,
                    &remote_path,
                    exec,
                    env.stdin_mode(),
                )
            }))
            .unwrap_or(false);
            if wrote {
                log::info!(
                    "Persisted large tool result: {tool_name} ({tool_use_id}, {persisted_len} chars -> {remote_path})"
                );
                return build_persisted_message(&preview, has_more, persisted_len, &remote_path);
            }
            log::warn!("Sandbox write failed for {tool_use_id}");
        }
    }
    inline_truncated(&preview, tool_name, content)
}

fn inline_truncated(preview: &str, tool_name: &str, content: &str) -> String {
    log::info!(
        "Inline-truncating large tool result: {tool_name} ({} chars, no sandbox write)",
        content.chars().count()
    );
    format!(
        "{preview}\n\n[Truncated: tool response was {} chars. Full output could not be saved to sandbox.]",
        group_thousands(content.chars().count())
    )
}

fn content_text_size(content: &Value) -> usize {
    match content {
        Value::String(s) => s.chars().count(),
        Value::Array(parts) => parts
            .iter()
            .filter_map(|p| {
                if p.get("type").and_then(Value::as_str) == Some("text") {
                    p.get("text").and_then(Value::as_str).map(|t| t.chars().count())
                } else {
                    None
                }
            })
            .sum(),
        _ => 0,
    }
}

fn spill_largest_text_part(
    parts: &mut Vec<Value>,
    tool_use_id: &str,
    executor: Option<&dyn SandboxExecutor>,
    sandbox_env: Option<&dyn SandboxEnv>,
    config: &BudgetConfig,
) -> usize {
    let mut best: Option<(usize, String)> = None;
    for (i, part) in parts.iter().enumerate() {
        let is_text = part.get("type").and_then(Value::as_str) == Some("text");
        let text = part.get("text").and_then(Value::as_str);
        let persisted = part
            .get("text")
            .and_then(Value::as_str)
            .map(|t| t.contains(PERSISTED_OUTPUT_TAG))
            .unwrap_or(false);
        if is_text {
            if let Some(t) = text {
                if !persisted && best.as_ref().map(|(_, b): &(_, String)| t.chars().count() > b.chars().count()).unwrap_or(true) {
                    best = Some((i, t.to_string()));
                }
            }
        }
    }
    let Some((idx, text)) = best else {
        return 0;
    };
    let replacement = maybe_persist_tool_result(
        &text,
        BUDGET_TOOL_NAME,
        &format!("{tool_use_id}_part{idx}"),
        executor,
        sandbox_env,
        config,
        Some(BudgetThreshold::Chars(0)),
    );
    if replacement == text {
        return 0;
    }
    let saved = text.chars().count().saturating_sub(replacement.chars().count());
    if let Some(slot) = parts.get_mut(idx) {
        if let Some(obj) = slot.as_object_mut() {
            obj.insert("text".to_string(), Value::String(replacement));
        }
    }
    saved
}

/// Layer 3: persist the largest non-persisted results first until the turn's
/// aggregate is under budget. Mutates the list in place.
pub fn enforce_turn_budget(
    tool_messages: &mut [Value],
    executor: Option<&dyn SandboxExecutor>,
    sandbox_env: Option<&dyn SandboxEnv>,
    config: &BudgetConfig,
) {
    let mut sizes: Vec<usize> = tool_messages
        .iter()
        .map(|m| content_text_size(m.get("content").unwrap_or(&Value::Null)))
        .collect();
    let mut total: usize = sizes.iter().sum();
    if total <= config.turn_budget {
        return;
    }
    let mut order: Vec<usize> = (0..tool_messages.len()).collect();
    order.sort_by_key(|&i| std::cmp::Reverse(sizes[i]));
    for idx in order {
        if total <= config.turn_budget {
            break;
        }
        let is_list = tool_messages[idx].get("content").map(Value::is_array).unwrap_or(false);
        let is_persisted = tool_messages[idx]
            .get("content")
            .and_then(Value::as_str)
            .map(|s| s.contains(PERSISTED_OUTPUT_TAG))
            .unwrap_or(false);
        if !is_list && is_persisted {
            continue;
        }
        let tool_use_id = tool_messages[idx]
            .get("tool_call_id")
            .and_then(Value::as_str)
            .map(|s| s.to_string())
            .unwrap_or_else(|| format!("budget_{idx}"));
        if is_list {
            let mut parts: Vec<Value> = tool_messages[idx]
                .get("content")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let saved = spill_largest_text_part(&mut parts, &tool_use_id, executor, sandbox_env, config);
            if saved > 0 {
                total = total.saturating_sub(saved);
                if let Some(obj) = tool_messages[idx].as_object_mut() {
                    obj.insert("content".to_string(), Value::Array(parts));
                }
                log::info!("Budget enforcement: persisted a text part of tool result {tool_use_id} ({saved} chars)");
            }
            continue;
        }
        let content = tool_messages[idx]
            .get("content")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let replacement = maybe_persist_tool_result(
            &content,
            BUDGET_TOOL_NAME,
            &tool_use_id,
            executor,
            sandbox_env,
            config,
            Some(BudgetThreshold::Chars(0)),
        );
        if replacement != content {
            total = total
                .saturating_sub(sizes[idx])
                .saturating_add(replacement.chars().count());
            sizes[idx] = replacement.chars().count();
            if let Some(obj) = tool_messages[idx].as_object_mut() {
                obj.insert("content".to_string(), Value::String(replacement));
            }
            log::info!("Budget enforcement: persisted tool result {tool_use_id} ({} chars)", sizes[idx]);
        }
    }
}

// --- Archive-before-stub ---

/// Separator between a prune stub and its archive path.
pub const ARCHIVE_POINTER_SEP: &str = " — full result: ";
static ARCHIVE_POINTER_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r" — full result: \S*cache/pruned/[A-Za-z0-9_.-]+").expect("archive pointer regex")
});
static ARCHIVE_PATH_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?:^|[/\\])(?:spillover|hermes-results|pruned)[/\\][^/\\]+$").expect("archive path regex")
});

/// True for a prune stub that names its archived original.
pub fn has_archive_pointer(content: &str) -> bool {
    content.chars().count() < 2_000
        && content.contains(ARCHIVE_POINTER_SEP)
        && ARCHIVE_POINTER_RE.is_match(content)
}

/// Stub `content` with the archive pointer.
pub fn with_archive_pointer_text(content: &str, display_path: &str) -> String {
    format!("{content}{ARCHIVE_POINTER_SEP}{display_path}")
}

/// Stub a multimodal part list with the archive pointer.
pub fn with_archive_pointer_parts(mut parts: Vec<Value>, display_path: &str) -> Vec<Value> {
    let pointer = format!("{ARCHIVE_POINTER_SEP}{display_path}");
    let text = pointer
        .trim_matches(|c| c == ' ' || c == '\u{2014}')
        .to_string();
    parts.push(serde_json::json!({"type": "text", "text": text}));
    parts
}

/// Extra read_file not-found fields for a persisted-tool-result path.
pub fn expired_archive_hint(path: &str) -> Option<String> {
    if !ARCHIVE_PATH_RE.is_match(path) {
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

static SPILLOVER_REF_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"spillover(?:/|\\)+([A-Za-z0-9_.-]+)").expect("spillover ref regex"));
static PRUNED_REF_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"cache/pruned/([A-Za-z0-9_.-]+)").expect("pruned ref regex"));

/// `"<subdir>/<name>"` archive keys every transcript text points at.
pub fn archive_refs_in_text(texts: &[&str]) -> HashSet<String> {
    let mut refs = HashSet::new();
    for text in texts {
        for cap in SPILLOVER_REF_RE.captures_iter(text) {
            if let Some(m) = cap.get(1) {
                refs.insert(format!("{SPILLOVER_SUBDIR}/{}", m.as_str()));
            }
        }
        for cap in PRUNED_REF_RE.captures_iter(text) {
            if let Some(m) = cap.get(1) {
                refs.insert(format!("{PRUNED_SUBDIR}/{}", m.as_str()));
            }
        }
    }
    refs
}

fn row_text(row: &Value) -> String {
    match row.get("content") {
        Some(Value::String(s)) => s.clone(),
        Some(other) => serde_json::to_string(other).unwrap_or_default(),
        None => String::new(),
    }
}

/// `cache/pruned/<name>` archives the message rows point at.
pub fn pruned_archive_refs(rows: &[Value]) -> HashSet<String> {
    let texts: Vec<String> = rows.iter().map(row_text).collect();
    let borrowed: Vec<&str> = texts.iter().map(String::as_str).collect();
    archive_refs_in_text(&borrowed)
        .into_iter()
        .filter(|r| r.starts_with(&format!("{PRUNED_SUBDIR}/")))
        .collect()
}

/// Where the model's `read_file` finds the archive: the `~/`-relative
/// display path (local backend). Always `/`-separated.
pub fn archive_stub_path_local(host_path: &Path) -> String {
    let display = hermes_constants::display_hermes_home();
    let home = hermes_constants::get_hermes_home();
    match host_path.strip_prefix(&home) {
        Ok(rel) => {
            let rel = rel
                .components()
                .map(|c| c.as_os_str().to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join("/");
            format!("{display}/{rel}")
        }
        Err(_) => host_path.to_string_lossy().replace('\\', "/"),
    }
}

/// Archived originals of tool rows.
pub const ARCHIVE_LIST_HEADING: &str =
    "Archived tool output (exact originals; read_file a path to recover one):";

/// `summary` without the archive list block(s) a compaction appended.
pub fn strip_archive_list(summary: &str) -> String {
    if !summary.contains(ARCHIVE_LIST_HEADING) {
        return summary.to_string();
    }
    static RE: Lazy<FancyRegex> = Lazy::new(|| {
        FancyRegex::new(
            r"(?s)\n*Archived tool output \(exact originals; read_file a path to recover one\):(?:\n- [^\n]*cache/pruned/[A-Za-z0-9_.-]+)+(?=\n|$)",
        )
        .expect("archive list regex")
    });
    RE.replace_all(summary, "").trim_end().to_string()
}

/// The `named` archives no row of `kept` points at, as a deterministic list
/// to append to the committed summary; `""` when none.
pub fn archive_list_for_summary(named: &HashSet<String>, kept: &[Value]) -> String {
    let pointed: HashSet<String> = pruned_archive_refs(kept);
    let mut missing: Vec<&String> = named.iter().filter(|n| !pointed.contains(*n)).collect();
    if missing.is_empty() {
        return String::new();
    }
    missing.sort();
    let home = hermes_constants::get_hermes_home();
    let mut out = format!("\n\n{ARCHIVE_LIST_HEADING}");
    for name in missing {
        let stub = archive_stub_path_local(&home.join(name));
        out.push_str(&format!("\n- {stub}"));
    }
    out
}

/// Unlink archives written for a prune that did not commit.
pub fn discard_archives(paths: &[String]) {
    for path in paths {
        let _ = std::fs::remove_file(path);
    }
}

// --- Classification ---

/// Tools whose result proves a write landed.
pub const FILE_MUTATING_TOOL_NAMES: &[&str] = &["write_file", "patch"];

/// Tools whose interrupted execution is safe to discard: no external or
/// session-state mutation. Unknown/plugin/MCP tools stay effect-capable.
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

/// True unless the tool is known side-effect-free.
pub fn tool_may_have_side_effect(tool_name: &str) -> bool {
    !NO_EFFECT_TOOL_NAMES.contains(&tool_name)
}

/// Set by a tool that REFUSED a redundant call. The body still carries
/// `"error"`; failure classifiers must not count it.
pub const GUARDRAIL_REFUSAL_KEY: &str = "guardrail_refusal";

/// True when `data` is a harness refusal.
pub fn is_guardrail_refusal_value(data: &Value) -> bool {
    data.get(GUARDRAIL_REFUSAL_KEY) == Some(&Value::Bool(true))
}

/// True when `result` (JSON string) is a harness refusal.
pub fn is_guardrail_refusal_text(result: &str) -> bool {
    let data: Value = match serde_json::from_str(result.trim()) {
        Ok(v) => v,
        Err(_) => return false,
    };
    is_guardrail_refusal_value(&data)
}

static FAILURE_MARKER_RE: Lazy<FancyRegex> = Lazy::new(|| {
    FancyRegex::new(
        r#"(?i)"(?:error|failed)"(?!\s*:\s*(?:null|false|0|""|\[\]|\{\})\s*(?:[,}\]]|$))"#,
    )
    .expect("failure marker regex")
});

/// Last-resort text test for a failed tool result.
pub fn has_failure_marker(result: &str) -> bool {
    if result.starts_with("Error") {
        return true;
    }
    let head: String = result.chars().take(600).collect();
    let char_at: Vec<usize> = {
        let mut offsets = vec![0usize; head.len() + 1];
        let mut count = 0;
        for (byte, _) in head.char_indices() {
            offsets[byte] = count;
            count += 1;
        }
        offsets[head.len()] = count;
        offsets
    };
    FAILURE_MARKER_RE
        .find_iter(&head)
        .filter_map(|m| m.ok())
        .any(|m| char_at.get(m.start()).copied().unwrap_or(usize::MAX) < 500)
}

static RATE_LIMIT_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)rate[\s_-]?limit|too many requests|\b429\b").expect("rate limit regex")
});
const RETRY_AFTER_KEYS: &[&str] = &[
    "retry_after",
    "retryAfter",
    "retry_after_seconds",
    "retry_after_ms",
];

fn value_is_truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_i64() != Some(0) && n.as_u64() != Some(0),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

/// True when a FAILED result says the backend throttled the call.
pub fn is_rate_limited_value(data: &Value) -> bool {
    let map = match data.as_object() {
        Some(m) => m,
        None => return false,
    };
    if RETRY_AFTER_KEYS.iter().any(|k| map.get(*k).map(value_is_truthy).unwrap_or(false)) {
        return true;
    }
    for key in ["status", "status_code", "code"] {
        if map.get(key).and_then(Value::as_i64) == Some(429) {
            return true;
        }
    }
    let text: Option<&str> = match map.get("error") {
        Some(Value::Object(e)) => e
            .get("message")
            .and_then(Value::as_str)
            .or_else(|| e.get("code").and_then(Value::as_str)),
        Some(Value::String(s)) => Some(s.as_str()),
        _ => None,
    };
    text.map(|t| RATE_LIMIT_RE.is_match(t)).unwrap_or(false)
}

/// String entry point for [`is_rate_limited_value`]: parses JSON, else
/// scans the first 500 chars for rate-limit wording.
pub fn is_rate_limited_text(result: &str) -> bool {
    match serde_json::from_str::<Value>(result.trim()) {
        Ok(v) => is_rate_limited_value(&v),
        Err(_) => RATE_LIMIT_RE.is_match(&result.chars().take(500).collect::<String>()),
    }
}

const FAILED_STATUSES: &[&str] = &["failed", "error"];

/// Error text when a JSON-object result failed by SHAPE rather than its
/// top-level `error`. `None` for a clean or partial result.
pub fn shape_failure_error(data: &Value) -> Option<String> {
    let status = data.get("status").and_then(Value::as_str).unwrap_or("");
    if FAILED_STATUSES.contains(&status.to_lowercase().as_str()) {
        return Some(status.to_string());
    }
    let items = data.get("results")?.as_array()?;
    if items.is_empty() || items.iter().any(|i| !i.is_object()) {
        return None;
    }
    let errors: Vec<&Value> = items.iter().map(|i| &i["error"]).collect();
    if errors.iter().any(|e| !value_is_truthy(e)) {
        return None;
    }
    let first = errors[0];
    Some(match first {
        Value::Object(_) => first
            .get("message")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string())
            .unwrap_or_else(|| serde_json::to_string(first).unwrap_or_default()),
        Value::String(s) => s.clone(),
        other => other.to_string(),
    })
}

/// True when a file mutation result proves the write landed.
pub fn file_mutation_result_landed(tool_name: &str, result_json: &str) -> bool {
    if !FILE_MUTATING_TOOL_NAMES.contains(&tool_name) {
        return false;
    }
    let data: Value = match serde_json::from_str(result_json.trim()) {
        Ok(v) => v,
        Err(_) => return false,
    };
    let map = match data.as_object() {
        Some(m) => m,
        None => return false,
    };
    if map.get("error").map(value_is_truthy).unwrap_or(false) {
        return false;
    }
    match tool_name {
        "write_file" => map.contains_key("bytes_written"),
        "patch" => map.get("success") == Some(&Value::Bool(true)),
        _ => false,
    }
}

// --- Tool error text ---

/// Cap shared with `tools/registry.py` so error text never passes two
/// different caps with two different markers.
pub const TOOL_ERROR_MAX_LEN: usize = 2048;

static TOOL_ERROR_STRIP_RES: Lazy<Vec<Regex>> = Lazy::new(|| {
    vec![
        Regex::new(r"(?i)</?(?:tool_call|function_call|result|response|output|input|system|assistant|user)>")
            .expect("tool error tag regex"),
        Regex::new(r"(?m)^\s*```(?:json|xml|html|markdown)?\s*").expect("fence open regex"),
        Regex::new(r"(?m)\s*```\s*$").expect("fence close regex"),
        Regex::new(r"(?s)<!\[CDATA\[.*?\]\]>").expect("cdata regex"),
    ]
});

/// Strip structural framing tokens from a tool error before the model sees it.
pub fn sanitize_tool_error(error_msg: &str) -> String {
    if error_msg.is_empty() {
        return "[TOOL_ERROR] ".to_string();
    }
    let mut sanitized = error_msg.to_string();
    for re in TOOL_ERROR_STRIP_RES.iter() {
        sanitized = re.replace_all(&sanitized, "").into_owned();
    }
    if sanitized.chars().count() > TOOL_ERROR_MAX_LEN {
        sanitized = format!("{}...", take_chars(&sanitized, TOOL_ERROR_MAX_LEN - 3));
    }
    format!("[TOOL_ERROR] {sanitized}")
}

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

/// Return the temp-backed `hermes-results` dir name (no env probe).
pub fn fallback_storage_dir() -> PathBuf {
    std::env::temp_dir().join(STORAGE_FALLBACK_DIR)
}
