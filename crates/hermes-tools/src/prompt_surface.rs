//! Model-facing prompt surface snapshot and diff.
//!
//! PARITY: `scripts/ci/prompt_surface.py` @ `a6d60ed` (382 LOC).
//!
//! The surface is what a model reads before the first user message on a stock
//! install: the system prompt as `agent.system_prompt.build_system_prompt_parts`
//! assembles it plus the `tools[]` array the agent sends. Upstream `render`s
//! both through the production code into `tests/fixtures/prompt_surface/` and
//! `diff`s two snapshots as stdlib-only Markdown for PR review.
//!
//! This module ports the deterministic half: surface/model constants, path
//! scrubbing, snapshot I/O (`_write_snapshot` / `_load`), token estimates,
//! tool-schema changes, unified hunks, and the `summarize` report. Every
//! assertion in `tests/parity_prompt_surface.rs` traces to an upstream line.
//!
//! DIVERGENCES (documented):
//! - Live rendering (`render`, `_render_child`, `_render_surface`,
//!   `_pin_environment`, `_enabled_toolsets`, the import-failure handler)
//!   requires the Python agent runtime (`AIAgent`, `tools.registry`, skill
//!   sync, config). It is not reimplemented here; the owning agent lane
//!   performs the live render. This crate never shells out to the Python
//!   agent (RULES data-ownership rule).
//! - Token counts use Unicode scalar counts (`chars().count()`, matching
//!   Python `len(str)`) over a Python-separator JSON dump (`, ` / `: `,
//!   sorted keys, ASCII-escaped). Pretty snapshot files use sorted keys with
//!   `serde_json` pretty output, matching upstream `indent=2` / `sort_keys`
//!   for UTF-8 schemas.
//! - Hunks use an LCS diff with 1 line of context. Upstream uses
//!   `difflib.SequenceMatcher` heuristics, so hunk grouping can differ on
//!   complex edits; added/removed lines themselves are preserved.
//! - The `argparse` CLI (`render` / `diff` / `_child`) is not ported; binary
//!   surface belongs to its home lane. [`write_summary_file`] preserves the
//!   `diff --output` behavior (write file, report changed/unchanged).

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use once_cell::sync::Lazy;
use regex::Regex;
use serde_json::Value;

/// Committed snapshot manifest file name.
pub const MANIFEST: &str = "surfaces.json";

/// Rough chars-per-token estimate (`agent.model_metadata.CHARS_PER_TOKEN`).
pub const CHARS_PER_TOKEN: usize = 4;

/// Default hunk line cap for [`summarize`].
pub const LINE_LIMIT_DEFAULT: usize = 80;

/// Default summary char cap for [`summarize`].
pub const CHAR_LIMIT_DEFAULT: usize = 30_000;

/// Model family to default model id, in upstream `MODELS` order.
pub const MODELS: [(&str, &str); 4] = [
    ("claude", "anthropic/claude-sonnet-4.5"),
    ("gpt", "openai/gpt-5"),
    ("gemini", "google/gemini-2.5-pro"),
    ("hermes", "nousresearch/hermes-4-405b"),
];

/// One snapshot surface row: `(surface, platform, model family, code workspace)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SurfaceSpec {
    pub surface: &'static str,
    pub platform: &'static str,
    pub family: &'static str,
    pub code_workspace: bool,
}

/// Snapshot matrix, in upstream `SURFACES` order.
pub const SURFACES: [SurfaceSpec; 9] = [
    SurfaceSpec {
        surface: "cli.claude",
        platform: "cli",
        family: "claude",
        code_workspace: false,
    },
    SurfaceSpec {
        surface: "cli.gpt",
        platform: "cli",
        family: "gpt",
        code_workspace: false,
    },
    SurfaceSpec {
        surface: "cli.gemini",
        platform: "cli",
        family: "gemini",
        code_workspace: false,
    },
    SurfaceSpec {
        surface: "cli.hermes",
        platform: "cli",
        family: "hermes",
        code_workspace: false,
    },
    SurfaceSpec {
        surface: "cli-code.claude",
        platform: "cli",
        family: "claude",
        code_workspace: true,
    },
    SurfaceSpec {
        surface: "desktop.claude",
        platform: "desktop",
        family: "claude",
        code_workspace: false,
    },
    SurfaceSpec {
        surface: "telegram.claude",
        platform: "telegram",
        family: "claude",
        code_workspace: false,
    },
    SurfaceSpec {
        surface: "discord.claude",
        platform: "discord",
        family: "claude",
        code_workspace: false,
    },
    SurfaceSpec {
        surface: "cron.claude",
        platform: "cron",
        family: "claude",
        code_workspace: false,
    },
];

/// Platforms resolved through the TUI gateway instead of platform toolsets.
pub const TUI_GATEWAY_PLATFORMS: [&str; 1] = ["desktop"];

/// Pinned render clock (`FIXED_NOW`), RFC 3339.
pub const FIXED_NOW_RFC3339: &str = "2026-01-15T12:00:00+00:00";

/// Session id embedding the pinned stamp.
pub const SESSION_ID: &str = "20260115_120000_prompt_surface";

/// Prompt tiers in upstream write order.
pub const PROMPT_TIERS: [&str; 3] = ["stable", "context", "volatile"];

static SCRUB_TAIL_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r#"<(?:HERMES_HOME|HOME)>[^\s"'`]*"#).expect("scrub tail regex"));

/// Typed failure for snapshot I/O and malformed snapshots.
#[derive(Debug, thiserror::Error)]
pub enum PromptSurfaceError {
    /// Filesystem failure with context.
    #[error("io: {0}")]
    Io(String),
    /// Malformed JSON with context.
    #[error("json: {0}")]
    Json(String),
    /// Well-formed but unexpected snapshot shape.
    #[error("{0}")]
    Data(String),
}

impl From<std::io::Error> for PromptSurfaceError {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error.to_string())
    }
}

impl From<serde_json::Error> for PromptSurfaceError {
    fn from(error: serde_json::Error) -> Self {
        Self::Json(error.to_string())
    }
}

/// Model id for a family name (`MODELS` lookup).
pub fn model_for_family(family: &str) -> Option<&'static str> {
    MODELS
        .iter()
        .find(|(name, _)| *name == family)
        .map(|(_, model)| *model)
}

/// Upstream `_signed`: `+n` for positive, plain otherwise.
pub fn signed(n: i64) -> String {
    if n > 0 {
        format!("+{n}")
    } else {
        n.to_string()
    }
}

/// Upstream `_tok` for prompt text: `len(text) // CHARS_PER_TOKEN`.
pub fn token_count_text(text: &str) -> usize {
    text.chars().count() / CHARS_PER_TOKEN
}

fn escape_python_string(value: &str, ensure_ascii: bool) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0C}' => out.push_str("\\f"),
            ch if (ch as u32) < 0x20 => {
                out.push_str(&format!("\\u{:04x}", ch as u32));
            }
            ch if ensure_ascii && (ch as u32) > 0x7F => {
                let n = ch as u32;
                if n > 0xFFFF {
                    let v = n - 0x10000;
                    out.push_str(&format!(
                        "\\u{:04x}\\u{:04x}",
                        0xD800 + (v >> 10),
                        0xDC00 + (v & 0x3FF)
                    ));
                } else {
                    out.push_str(&format!("\\u{n:04x}"));
                }
            }
            ch => out.push(ch),
        }
    }
    out.push('"');
    out
}

/// Python `json.dumps(value, sort_keys=True)` with default separators.
pub fn python_dumps_sorted(value: &Value) -> String {
    match value {
        Value::Null => "null".to_string(),
        Value::Bool(flag) => flag.to_string(),
        Value::Number(number) => number.to_string(),
        Value::String(text) => escape_python_string(text, true),
        Value::Array(items) => {
            let parts: Vec<String> = items.iter().map(python_dumps_sorted).collect();
            format!("[{}]", parts.join(", "))
        }
        Value::Object(map) => {
            let mut entries: Vec<(&String, &Value)> = map.iter().collect();
            entries.sort_by(|a, b| a.0.cmp(b.0));
            let parts: Vec<String> = entries
                .iter()
                .map(|(key, value)| {
                    format!(
                        "{}: {}",
                        escape_python_string(key, true),
                        python_dumps_sorted(value)
                    )
                })
                .collect();
            format!("{{{}}}", parts.join(", "))
        }
    }
}

/// Upstream `_tok` for tool maps: `len(json.dumps(value, sort_keys=True)) // 4`.
pub fn token_count_value(value: &Value) -> usize {
    python_dumps_sorted(value).chars().count() / CHARS_PER_TOKEN
}

/// Upstream `_scrub`: replace home paths and host OS, then POSIX-ify tails.
pub fn scrub(text: &str, home: &Path, host_os: &str) -> String {
    let hermes_home = home.join(".hermes").to_string_lossy().into_owned();
    let home_str = home.to_string_lossy().into_owned();
    let mut replacements: Vec<(String, &str)> = vec![
        (hermes_home, "<HERMES_HOME>"),
        (home_str, "<HOME>"),
        (host_os.to_string(), "<HOST_OS>"),
    ];
    replacements.sort_by_key(|a| std::cmp::Reverse(a.0.len()));
    let mut out = text.to_string();
    for (raw, token) in &replacements {
        if !raw.is_empty() {
            out = out.replace(raw, token);
        }
    }
    SCRUB_TAIL_RE
        .replace_all(&out, |caps: &regex::Captures| caps[0].replace('\\', "/"))
        .into_owned()
}

/// Upstream `_scrub_obj`: scrub every string key and value in a JSON value.
pub fn scrub_value(value: &Value, home: &Path, host_os: &str) -> Value {
    match value {
        Value::String(text) => Value::String(scrub(text, home, host_os)),
        Value::Array(items) => Value::Array(
            items
                .iter()
                .map(|item| scrub_value(item, home, host_os))
                .collect(),
        ),
        Value::Object(map) => Value::Object(
            map.iter()
                .map(|(key, item)| (scrub(key, home, host_os), scrub_value(item, home, host_os)))
                .collect(),
        ),
        _ => value.clone(),
    }
}

fn sorted_value(value: &Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut entries: Vec<(&String, &Value)> = map.iter().collect();
            entries.sort_by(|a, b| a.0.cmp(b.0));
            let mut sorted = serde_json::Map::with_capacity(map.len());
            for (key, item) in entries {
                sorted.insert(key.clone(), sorted_value(item));
            }
            Value::Object(sorted)
        }
        Value::Array(items) => Value::Array(items.iter().map(sorted_value).collect()),
        _ => value.clone(),
    }
}

/// Sorted-keys pretty JSON matching upstream `indent=2, sort_keys=True`.
pub fn pretty_sorted(value: &Value) -> String {
    serde_json::to_string_pretty(&sorted_value(value)).unwrap_or_else(|_| "null".to_string())
}

fn ordered_surfaces(tools_by_surface: &BTreeMap<String, BTreeMap<String, Value>>) -> Vec<String> {
    let mut ordered: Vec<String> = SURFACES
        .iter()
        .map(|spec| spec.surface.to_string())
        .filter(|surface| tools_by_surface.contains_key(surface))
        .collect();
    for surface in tools_by_surface.keys() {
        if !ordered.iter().any(|known| known == surface) {
            ordered.push(surface.clone());
        }
    }
    ordered
}

fn prompt_text(tiers: &BTreeMap<String, String>) -> Result<String, PromptSurfaceError> {
    let mut missing: Option<&str> = None;
    for tier in PROMPT_TIERS {
        if !tiers.contains_key(tier) {
            missing = Some(tier);
        }
    }
    if let Some(tier) = missing {
        return Err(PromptSurfaceError::Data(format!(
            "prompt tiers missing tier: {tier}"
        )));
    }
    Ok(PROMPT_TIERS
        .iter()
        .map(|tier| {
            format!(
                "===== {tier} =====\n{}\n",
                tiers[*tier].trim_end_matches('\n')
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
        + "\n")
}

/// Upstream `_write_snapshot`: one prompt file per surface, one schema file per
/// tool (plus per-surface copies only where the schema differs), and the
/// `surfaces.json` manifest.
pub fn write_snapshot(
    out: &Path,
    prompts: &BTreeMap<String, BTreeMap<String, String>>,
    tools_by_surface: &BTreeMap<String, BTreeMap<String, Value>>,
) -> Result<(), PromptSurfaceError> {
    std::fs::create_dir_all(out.join("prompts"))?;
    std::fs::create_dir_all(out.join("tools"))?;
    let mut manifest = serde_json::Map::new();
    for (surface, tiers) in prompts {
        let tools = tools_by_surface.get(surface).ok_or_else(|| {
            PromptSurfaceError::Data(format!("tools missing for surface: {surface}"))
        })?;
        let text = prompt_text(tiers)?;
        std::fs::write(out.join("prompts").join(format!("{surface}.txt")), text)?;
        let mut prompt_tokens = serde_json::Map::new();
        for tier in PROMPT_TIERS {
            prompt_tokens.insert(
                tier.to_string(),
                Value::from(token_count_text(&tiers[tier]) as u64),
            );
        }
        let tools_value = Value::Object(
            tools
                .iter()
                .map(|(name, schema)| (name.clone(), schema.clone()))
                .collect(),
        );
        let mut names: Vec<String> = tools.keys().cloned().collect();
        names.sort();
        manifest.insert(
            surface.clone(),
            Value::Object(
                [
                    ("prompt_tokens".to_string(), Value::Object(prompt_tokens)),
                    (
                        "tool_tokens".to_string(),
                        Value::from(token_count_value(&tools_value) as u64),
                    ),
                    (
                        "tools".to_string(),
                        Value::Array(names.into_iter().map(Value::String).collect()),
                    ),
                ]
                .into_iter()
                .collect(),
            ),
        );
    }
    let mut tool_names = BTreeSet::new();
    for tools in tools_by_surface.values() {
        tool_names.extend(tools.keys().cloned());
    }
    let order = ordered_surfaces(tools_by_surface);
    for name in tool_names {
        let mut variants: Vec<(String, String)> = Vec::new();
        for surface in &order {
            if let Some(schema) = tools_by_surface[surface].get(&name) {
                variants.push((surface.clone(), pretty_sorted(schema) + "\n"));
            }
        }
        let mut counts: HashMap<String, (usize, usize)> = HashMap::new();
        for (index, (_, text)) in variants.iter().enumerate() {
            counts
                .entry(text.clone())
                .and_modify(|entry| entry.0 += 1)
                .or_insert((1, index));
        }
        let mut ranked: Vec<(String, usize, usize)> = counts
            .into_iter()
            .map(|(text, (count, first))| (text, count, first))
            .collect();
        ranked.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.2.cmp(&b.2)));
        let common = ranked
            .first()
            .map(|entry| entry.0.clone())
            .unwrap_or_default();
        std::fs::write(out.join("tools").join(format!("{name}.json")), &common)?;
        for (surface, text) in variants {
            if text != common {
                std::fs::write(
                    out.join("tools").join(format!("{name}.{surface}.json")),
                    text,
                )?;
            }
        }
    }
    std::fs::write(
        out.join(MANIFEST),
        pretty_sorted(&Value::Object(manifest)) + "\n",
    )?;
    Ok(())
}

fn read_text_stripping_bom(path: &Path) -> Result<String, PromptSurfaceError> {
    let text = std::fs::read_to_string(path)?;
    Ok(text.strip_prefix('\u{FEFF}').unwrap_or(&text).to_string())
}

/// Loaded snapshot: manifest plus resolved prompts and tool schemas.
#[derive(Debug, Clone, Default)]
pub struct SnapshotData {
    pub manifest: Value,
    pub prompts: BTreeMap<String, String>,
    pub tools: BTreeMap<String, BTreeMap<String, Value>>,
}

/// Upstream `_load`: manifest plus prompts, with each surface's tool schemas
/// resolved through per-surface variant files. A missing manifest loads empty.
pub fn load_snapshot(snapshot: &Path) -> Result<SnapshotData, PromptSurfaceError> {
    let manifest_path = snapshot.join(MANIFEST);
    if !manifest_path.exists() {
        return Ok(SnapshotData::default());
    }
    let manifest: Value = serde_json::from_str(&read_text_stripping_bom(&manifest_path)?)?;
    let empty = SnapshotData {
        manifest,
        ..SnapshotData::default()
    };
    let surfaces: Vec<String> = empty
        .manifest
        .as_object()
        .map(|map| {
            let mut names: Vec<String> = map.keys().cloned().collect();
            names.sort();
            names
        })
        .unwrap_or_default();
    let mut prompts = BTreeMap::new();
    let mut tools: BTreeMap<String, BTreeMap<String, Value>> = BTreeMap::new();
    for surface in &surfaces {
        prompts.insert(
            surface.clone(),
            read_text_stripping_bom(&snapshot.join("prompts").join(format!("{surface}.txt")))?,
        );
        let mut schemas = BTreeMap::new();
        let names: Vec<String> = empty
            .manifest
            .get(surface)
            .and_then(|entry| entry.get("tools"))
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        for name in names {
            let variant = snapshot
                .join("tools")
                .join(format!("{name}.{surface}.json"));
            let path: PathBuf = if variant.exists() {
                variant
            } else {
                snapshot.join("tools").join(format!("{name}.json"))
            };
            schemas.insert(
                name,
                serde_json::from_str(&read_text_stripping_bom(&path)?)?,
            );
        }
        tools.insert(surface.clone(), schemas);
    }
    Ok(SnapshotData {
        manifest: empty.manifest,
        prompts,
        tools,
    })
}

fn tool_properties(schema: &Value) -> BTreeMap<String, Value> {
    schema
        .get("parameters")
        .and_then(|parameters| parameters.get("properties"))
        .and_then(Value::as_object)
        .map(|map| {
            map.iter()
                .map(|(key, value)| (key.clone(), value.clone()))
                .collect()
        })
        .unwrap_or_default()
}

/// Upstream `_tool_changes`: added/removed schemas plus description, parameter,
/// and required-list edits for shared tools.
pub fn tool_changes(base: &BTreeMap<String, Value>, head: &BTreeMap<String, Value>) -> Vec<String> {
    let base_names: BTreeSet<&String> = base.keys().collect();
    let head_names: BTreeSet<&String> = head.keys().collect();
    let mut lines: Vec<String> = head_names
        .difference(&base_names)
        .map(|name| {
            format!(
                "- `{name}` **added** ({} tok)",
                token_count_value(&head[*name])
            )
        })
        .collect();
    lines.extend(base_names.difference(&head_names).map(|name| {
        format!(
            "- `{name}` **removed** ({} tok)",
            token_count_value(&base[*name])
        )
    }));
    let mut shared: Vec<&&String> = base_names.intersection(&head_names).collect();
    shared.sort();
    for name in shared {
        let mine = &base[*name];
        let theirs = &head[*name];
        if mine == theirs {
            continue;
        }
        let mut bits: Vec<String> = Vec::new();
        if mine.get("description") != theirs.get("description") {
            let before = mine
                .get("description")
                .map(|value| match value {
                    Value::String(text) => token_count_text(text),
                    other => token_count_value(other),
                })
                .unwrap_or(0);
            let after = theirs
                .get("description")
                .map(|value| match value {
                    Value::String(text) => token_count_text(text),
                    other => token_count_value(other),
                })
                .unwrap_or(0);
            bits.push(format!(
                "description {} tok",
                signed(after as i64 - before as i64)
            ));
        }
        let before_props = tool_properties(mine);
        let after_props = tool_properties(theirs);
        let before_keys: BTreeSet<&String> = before_props.keys().collect();
        let after_keys: BTreeSet<&String> = after_props.keys().collect();
        let added: Vec<String> = after_keys
            .difference(&before_keys)
            .map(|key| format!("`{key}`"))
            .collect();
        if !added.is_empty() {
            bits.push(format!("param added: {}", added.join(", ")));
        }
        let removed: Vec<String> = before_keys
            .difference(&after_keys)
            .map(|key| format!("`{key}`"))
            .collect();
        if !removed.is_empty() {
            bits.push(format!("param removed: {}", removed.join(", ")));
        }
        let mut edited: Vec<String> = before_keys
            .intersection(&after_keys)
            .filter(|key| before_props[key.as_str()] != after_props[key.as_str()])
            .map(|key| format!("`{key}`"))
            .collect();
        edited.sort();
        if !edited.is_empty() {
            bits.push(format!("param changed: {}", edited.join(", ")));
        }
        if mine
            .get("parameters")
            .and_then(|value| value.get("required"))
            != theirs
                .get("parameters")
                .and_then(|value| value.get("required"))
        {
            bits.push("required list changed".to_string());
        }
        lines.push(format!(
            "- `{name}`: {}",
            if bits.is_empty() {
                "schema changed".to_string()
            } else {
                bits.join("; ")
            }
        ));
    }
    lines
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DiffOp {
    Equal,
    Delete,
    Insert,
}

fn diff_ops(base: &[&str], head: &[&str]) -> Vec<DiffOp> {
    let mut prefix = 0;
    while prefix < base.len() && prefix < head.len() && base[prefix] == head[prefix] {
        prefix += 1;
    }
    let mut suffix = 0;
    while suffix < base.len() - prefix
        && suffix < head.len() - prefix
        && base[base.len() - 1 - suffix] == head[head.len() - 1 - suffix]
    {
        suffix += 1;
    }
    let middle_base = &base[prefix..base.len() - suffix];
    let middle_head = &head[prefix..head.len() - suffix];
    let mut table = vec![vec![0u32; middle_head.len() + 1]; middle_base.len() + 1];
    for (row, base_line) in middle_base.iter().enumerate() {
        for (col, head_line) in middle_head.iter().enumerate() {
            table[row + 1][col + 1] = if base_line == head_line {
                table[row][col] + 1
            } else {
                table[row + 1][col].max(table[row][col + 1])
            };
        }
    }
    let mut middle_ops = Vec::new();
    let (mut row, mut col) = (middle_base.len(), middle_head.len());
    while row > 0 || col > 0 {
        if row > 0 && col > 0 && middle_base[row - 1] == middle_head[col - 1] {
            middle_ops.push(DiffOp::Equal);
            row -= 1;
            col -= 1;
        } else if col > 0 && (row == 0 || table[row][col - 1] >= table[row - 1][col]) {
            middle_ops.push(DiffOp::Insert);
            col -= 1;
        } else {
            middle_ops.push(DiffOp::Delete);
            row -= 1;
        }
    }
    middle_ops.reverse();
    let mut ops = vec![DiffOp::Equal; prefix];
    ops.extend(middle_ops);
    ops.extend(vec![DiffOp::Equal; suffix]);
    ops
}

/// Upstream `_hunks`: unified diff with 1 line of context, capped at `limit`
/// lines. Returns `""` when the texts match.
pub fn diff_hunks(base: &str, head: &str, limit: usize) -> String {
    if base == head {
        return String::new();
    }
    let base_lines: Vec<&str> = base.lines().collect();
    let head_lines: Vec<&str> = head.lines().collect();
    let ops = diff_ops(&base_lines, &head_lines);
    let context = 1usize;
    let mut groups: Vec<(usize, usize)> = Vec::new();
    let mut start: Option<usize> = None;
    let mut last_change: usize = 0;
    for (index, op) in ops.iter().enumerate() {
        if *op != DiffOp::Equal {
            if start.is_none() {
                start = Some(index.saturating_sub(context));
            }
            last_change = index;
        } else if let Some(group_start) = start {
            if index - last_change > context * 2 {
                groups.push((group_start, last_change + context + 1));
                start = None;
            }
        }
    }
    if let Some(group_start) = start {
        groups.push((group_start, (last_change + context + 1).min(ops.len())));
    }
    if groups.is_empty() {
        return String::new();
    }
    let mut out: Vec<String> = Vec::new();
    for (group_start, group_end) in groups {
        let mut group_base = 1usize;
        let mut group_head = 1usize;
        for op in ops.iter().take(group_start) {
            match op {
                DiffOp::Equal => {
                    group_base += 1;
                    group_head += 1;
                }
                DiffOp::Delete => group_base += 1,
                DiffOp::Insert => group_head += 1,
            }
        }
        let mut base_count = 0usize;
        let mut head_count = 0usize;
        for op in ops.iter().take(group_end).skip(group_start) {
            match op {
                DiffOp::Equal => {
                    base_count += 1;
                    head_count += 1;
                }
                DiffOp::Delete => base_count += 1,
                DiffOp::Insert => head_count += 1,
            }
        }
        out.push(format!(
            "@@ -{group_base},{base_count} +{group_head},{head_count} @@"
        ));
        let mut walk_base = group_base - 1;
        let mut walk_head = group_head - 1;
        for op in ops.iter().take(group_end).skip(group_start) {
            match op {
                DiffOp::Equal => {
                    out.push(format!(" {}", base_lines[walk_base]));
                    walk_base += 1;
                    walk_head += 1;
                }
                DiffOp::Delete => {
                    out.push(format!("-{}", base_lines[walk_base]));
                    walk_base += 1;
                }
                DiffOp::Insert => {
                    out.push(format!("+{}", head_lines[walk_head]));
                    walk_head += 1;
                }
            }
        }
    }
    let mut lines: Vec<String> = out
        .into_iter()
        .filter(|line| !line.starts_with("---") && !line.starts_with("+++"))
        .collect();
    if lines.len() > limit {
        let extra = lines.len() - limit;
        lines.truncate(limit);
        lines.push(format!("... {extra} more lines: see the Files tab"));
    }
    lines.join("\n")
}

/// Loaded prompt/tool pair for one snapshot directory.
struct LoadedSnapshot {
    manifest: Value,
    prompts: BTreeMap<String, String>,
    tools: BTreeMap<String, BTreeMap<String, Value>>,
}

fn load_for_summary(dir: &Path) -> Result<LoadedSnapshot, PromptSurfaceError> {
    let loaded = load_snapshot(dir)?;
    Ok(LoadedSnapshot {
        manifest: loaded.manifest,
        prompts: loaded.prompts,
        tools: loaded.tools,
    })
}

fn surface_names(manifest: &Value) -> Vec<String> {
    manifest
        .as_object()
        .map(|map| {
            let mut names: Vec<String> = map.keys().cloned().collect();
            names.sort();
            names
        })
        .unwrap_or_default()
}

/// Upstream `summarize` with explicit caps.
pub fn summarize_with_limits(
    base_dir: &Path,
    head_dir: &Path,
    line_limit: usize,
    char_limit: usize,
) -> Result<String, PromptSurfaceError> {
    let base = load_for_summary(base_dir)?;
    let head = load_for_summary(head_dir)?;
    let base_surfaces = surface_names(&base.manifest);
    let head_surfaces = surface_names(&head.manifest);
    if base_surfaces.is_empty() && !head_surfaces.is_empty() {
        return Ok(format!(
            "Prompt-surface snapshot introduced: {} surfaces ({}). Later PRs get a per-surface diff here.\n",
            head_surfaces.len(),
            head_surfaces.join(", ")
        ));
    }
    let mut union: BTreeSet<String> = BTreeSet::new();
    union.extend(base_surfaces.iter().cloned());
    union.extend(head_surfaces.iter().cloned());
    let mut rows: Vec<String> = Vec::new();
    for surface in &union {
        let base_prompt = base.prompts.get(surface);
        let head_prompt = head.prompts.get(surface);
        let base_tools = base.tools.get(surface);
        let head_tools = head.tools.get(surface);
        if base_prompt == head_prompt && base_tools == head_tools {
            continue;
        }
        let base_prompt_tok = token_count_text(base_prompt.map(String::as_str).unwrap_or(""));
        let head_prompt_tok = token_count_text(head_prompt.map(String::as_str).unwrap_or(""));
        let base_tools_tok = base_tools
            .map(|tools| {
                token_count_value(&Value::Object(
                    tools
                        .iter()
                        .map(|(name, schema)| (name.clone(), schema.clone()))
                        .collect(),
                ))
            })
            .unwrap_or(0);
        let head_tools_tok = head_tools
            .map(|tools| {
                token_count_value(&Value::Object(
                    tools
                        .iter()
                        .map(|(name, schema)| (name.clone(), schema.clone()))
                        .collect(),
                ))
            })
            .unwrap_or(0);
        rows.push(format!(
            "| {surface} | {base_prompt_tok}→{head_prompt_tok} ({}) | {}→{} tools, {base_tools_tok}→{head_tools_tok} ({}) |",
            signed(head_prompt_tok as i64 - base_prompt_tok as i64),
            base_tools.map(BTreeMap::len).unwrap_or(0),
            head_tools.map(BTreeMap::len).unwrap_or(0),
            signed(head_tools_tok as i64 - base_tools_tok as i64),
        ));
    }
    if rows.is_empty() {
        return Ok(String::new());
    }
    let mut out = vec![
        "| surface | system prompt tok | tools |".to_string(),
        "|---|---|---|".to_string(),
    ];
    out.extend(rows.iter().cloned());
    out.push(String::new());
    let mut by_diff: Vec<(String, Vec<String>)> = Vec::new();
    for surface in &union {
        let before = base.prompts.get(surface);
        let after = head.prompts.get(surface);
        if before != after {
            let hunks = diff_hunks(
                before.map(String::as_str).unwrap_or(""),
                after.map(String::as_str).unwrap_or(""),
                line_limit,
            );
            match by_diff.iter_mut().find(|(body, _)| *body == hunks) {
                Some((_, surfaces)) => surfaces.push(surface.clone()),
                None => by_diff.push((hunks, vec![surface.clone()])),
            }
        }
    }
    if !by_diff.is_empty() {
        out.push("#### System prompt".to_string());
        out.push(String::new());
        for (body, surfaces) in &by_diff {
            out.push(format!(
                "<details><summary>{}</summary>",
                surfaces.join(", ")
            ));
            out.push(String::new());
            out.push("```diff".to_string());
            out.push(body.clone());
            out.push("```".to_string());
            out.push("</details>".to_string());
            out.push(String::new());
        }
    }
    let mut by_change: Vec<(String, Vec<String>)> = Vec::new();
    for surface in &union {
        let before = base.tools.get(surface);
        let after = head.tools.get(surface);
        if before != after {
            let empty = BTreeMap::new();
            let changes =
                tool_changes(before.unwrap_or(&empty), after.unwrap_or(&empty)).join("\n");
            match by_change.iter_mut().find(|(body, _)| *body == changes) {
                Some((_, surfaces)) => surfaces.push(surface.clone()),
                None => by_change.push((changes, vec![surface.clone()])),
            }
        }
    }
    if !by_change.is_empty() {
        out.push("#### Tool schemas".to_string());
        out.push(String::new());
        for (body, surfaces) in &by_change {
            out.push(format!("**{}**", surfaces.join(", ")));
            out.push(String::new());
            out.push(body.clone());
            out.push(String::new());
        }
    }
    let mut text = out.join("\n");
    text = text.trim_end().to_string() + "\n";
    if text.chars().count() > char_limit {
        let truncated: String = text.chars().take(char_limit).collect();
        let head = truncated
            .rsplit_once('\n')
            .map(|(kept, _)| kept.to_string())
            .unwrap_or(truncated);
        text = head
            + "\n\n... summary truncated: the full change is in tests/fixtures/prompt_surface/ (Files tab).\n";
    }
    Ok(text)
}

/// Upstream `summarize(base, head)` with default caps.
pub fn summarize(base_dir: &Path, head_dir: &Path) -> Result<String, PromptSurfaceError> {
    summarize_with_limits(base_dir, head_dir, LINE_LIMIT_DEFAULT, CHAR_LIMIT_DEFAULT)
}

/// Upstream `diff --output`: write the summary file and report whether the
/// surfaces changed. Returns `true` when changed.
pub fn write_summary_file(
    base_dir: &Path,
    head_dir: &Path,
    output: &Path,
) -> Result<bool, PromptSurfaceError> {
    let text = summarize(base_dir, head_dir)?;
    std::fs::write(output, &text)?;
    Ok(!text.is_empty())
}
