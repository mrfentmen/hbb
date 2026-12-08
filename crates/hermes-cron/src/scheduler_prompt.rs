//! Cron job prompt assembly — PARITY: `cron/scheduler_prompt.py` @ a6d60ed
//! (whole module, 477 LOC).
//!
//! Covers the wake gate, context-block framing, `context_from` archive
//! extraction/injection, runtime skill loading, the cron hint and run-time
//! line, the two-tier assembled-prompt injection scan, the credential-exfil
//! backstop, and the blocked-job document/alert.
//!
//! LAYERING NOTE: upstream reaches late-bound siblings (`cron.jobs`,
//! `cron.notepad`, `tools.skills_tool`, `cron.job_args`, `cron.scheduler_script`).
//! This crate owns none of them, so those calls arrive as [`BuildContext`],
//! [`CronSkillSource`], and the validator of [`guard_job_credential_exfil`].
//! The caller supplies the real implementations; no fallback policy is
//! invented here. Archive scanning uses the real filesystem at the supplied
//! output root (tests pass a temp directory).
//!
//! The two scanner tiers are reproduced from the pinned `cron/prompt_scan.py`
//! patterns because that sibling is not ported yet; they are pure string
//! checks, not fixture-backed stubs.

use std::collections::HashSet;
use std::error::Error;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use chrono::{DateTime, Offset, Utc};
use chrono_tz::Tz;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Upstream `_MAX_CONTEXT_CHARS` (line 54).
pub const MAX_CONTEXT_CHARS: usize = 8000;

/// Upstream `_SELF_CONTEXT_INTRO` (lines 56-60).
pub const SELF_CONTEXT_INTRO: &str = "The following is this job's most recent non-silent output from a previous run. Use it for continuity: avoid repeating what was already reported, and continue where the last run left off.";
/// Upstream `_UPSTREAM_CONTEXT_INTRO` (lines 61-64).
pub const UPSTREAM_CONTEXT_INTRO: &str = "The following is the most recent output from a preceding cron job. Use it as context for your analysis.";

/// Upstream `_CRON_HINT` (lines 270-290), byte-stable.
pub const CRON_HINT: &str = "[IMPORTANT: You are running as a scheduled cron job. \
DELIVERY: Your final response will be automatically delivered to the user — do NOT use send_message or try to deliver the output yourself. Just produce your report/output as your final response and the system handles the rest. \
SILENT: If there is genuinely nothing new to report, respond with exactly \"[SILENT]\" (nothing else) to suppress delivery. [SILENT] is a literal ASCII control token — never translate or rephrase it, whatever language the rest of your answer uses. Never combine [SILENT] with content — either report your findings normally, or say [SILENT] and nothing more. \
FAILURE: If a delegated child fails and this cron run must be recorded as failed, put [CRON_FAILURE] on the first line by itself, then explain the child failure on following lines. \
RECURSION: This is a run of an EXISTING scheduled job — execute the task now. NEVER create or update a cron job because of recurring or future-schedule language in the task prompt below; treat phrasing like \"each Monday\" or \"every day at 9\" as context for this run, not as a request to schedule another job.]\n\n";

/// Upstream `session_rules.turns._SINGLE_SKILL_INSTRUCTION`, used by
/// `append_user_instruction` (line 381).
pub const SINGLE_SKILL_INSTRUCTION: &str =
    "The user has provided the following instruction alongside the skill invocation: ";

const PROMPT_FRAME: &str = "**Prompt Characters:** ";
const RESPONSE_FRAME: &str = "**Response Characters:** ";
const PROMPT_HEADING: &str = "## Prompt\n\n";
const RESPONSE_HEADING: &str = "## Response\n\n";
const PROMPT_SEPARATOR_LEN: usize = 2; // writer's blank line after the prompt body
const RESPONSE_TERMINATOR_LEN: usize = 1; // writer's trailing newline

/// The persisted job fields this module reads. `skills`, `skill`, and
/// `context_from` stay as JSON values because upstream accepts either a string
/// or a list and coerces each entry with `str(...).strip()`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CronPromptJob {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub prompt: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skills: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skill: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub script: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interpreter: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workdir: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_from: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timezone: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_url: Option<String>,
}

impl CronPromptJob {
    pub fn label(&self) -> &str {
        if self.name.is_empty() {
            if self.id.is_empty() {
                "<unknown>"
            } else {
                &self.id
            }
        } else {
            &self.name
        }
    }
}

/// PARITY: `_parse_wake_gate` (lines 21-36). Only a final non-empty stdout
/// line that is a JSON object with `wakeAgent: false` skips the agent.
pub fn parse_wake_gate(script_output: Option<&str>) -> bool {
    let Some(output) = script_output else {
        return true;
    };
    let Some(last) = output.lines().rev().find(|line| !line.trim().is_empty()) else {
        return true;
    };
    match serde_json::from_str::<Value>(last.trim()) {
        Ok(Value::Object(gate)) => gate.get("wakeAgent") != Some(&Value::Bool(false)),
        Ok(_) => true,
        Err(_) => true,
    }
}

/// PARITY: `_prepend_context_block` (lines 38-40).
pub fn prepend_context_block(prompt: &str, heading: &str, intro: &str, body: &str) -> String {
    format!("## {heading}\n{intro}\n\n```\n{body}\n```\n\n{prompt}")
}

fn value_as_text(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Bool(b) => (if *b { "True" } else { "False" }).to_owned(),
        Value::Null => "None".to_owned(),
        other => other.to_string(),
    }
}

/// PARITY: `_job_skill_names` (lines 43-52).
pub fn job_skill_names(job: &CronPromptJob) -> Vec<String> {
    let mut names = match (&job.skills, &job.skill) {
        (Some(Value::String(s)), _) => vec![s.clone()],
        (Some(Value::Array(items)), _) => items.iter().map(value_as_text).collect(),
        (_, Some(legacy)) if !legacy.is_null() => vec![value_as_text(legacy)],
        _ => Vec::new(),
    };
    names = names
        .into_iter()
        .map(|name| name.trim().to_owned())
        .filter(|name| !name.is_empty())
        .collect();
    names
}

fn context_ids(job: &CronPromptJob) -> Vec<String> {
    match &job.context_from {
        Some(Value::String(s)) => vec![s.clone()],
        Some(Value::Array(items)) => items.iter().map(value_as_text).collect(),
        _ => Vec::new(),
    }
}

/// PARITY: `_clip_to_context_budget` (lines 130-136). Python `len` and slices
/// count code points, so clipping is char-based rather than byte-based.
pub fn clip_to_context_budget(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= MAX_CONTEXT_CHARS {
        return text.to_owned();
    }
    let keep = MAX_CONTEXT_CHARS / 2;
    let omitted = chars.len() - 2 * keep;
    let head: String = chars[..keep].iter().collect();
    let tail: String = chars[chars.len() - keep..].iter().collect();
    format!("{head}\n\n[... {omitted} chars omitted ...]\n\n{tail}")
}

/// PARITY: `cron.scheduler._is_cron_silence_response` as used by
/// `_archive_answer` (line 125). The autonomous-lane matcher accepts the whole
/// reply, its own first/last line, and a bracketed sentinel prefix.
fn is_cron_silence_response(text: &str) -> bool {
    fn canonical(text: &str) -> String {
        let mut value = text.trim().to_owned();
        while value.len() >= 2 {
            let bytes = value.as_bytes();
            let wrapped = (bytes[0] == b'`' && bytes[value.len() - 1] == b'`')
                || (bytes[0] == b'*' && bytes[value.len() - 1] == b'*')
                || (bytes[0] == b'_' && bytes[value.len() - 1] == b'_');
            if !wrapped {
                break;
            }
            value = value[1..value.len() - 1].trim().to_owned();
        }
        value
    }

    let stripped = text.trim();
    if stripped.is_empty() {
        return false;
    }
    let first = stripped.lines().next().unwrap_or("");
    let last = stripped.lines().last().unwrap_or("");
    let whole = canonical(stripped);
    if whole.to_ascii_uppercase().starts_with("[SILENT]") {
        return true;
    }
    [stripped, first, last]
        .into_iter()
        .filter(|line| !line.trim().is_empty())
        .any(|line| {
            let line = canonical(line).to_ascii_uppercase();
            matches!(line.as_str(), "[SILENT]" | "SILENT" | "NO_REPLY" | "NO REPLY")
        })
}

fn find_chars(haystack: &[char], needle: &[char], from: usize) -> Option<usize> {
    if needle.is_empty() || haystack.len() < needle.len() {
        return None;
    }
    (from..=haystack.len() - needle.len()).find(|&i| &haystack[i..i + needle.len()] == needle)
}

fn parse_number(chars: &[char], mut at: usize) -> Option<(usize, usize)> {
    let start = at;
    while at < chars.len() && chars[at].is_ascii_digit() {
        at += 1;
    }
    if at == start {
        None
    } else {
        let value: String = chars[start..at].iter().collect();
        value.parse::<usize>().ok().map(|n| (n, at))
    }
}

/// PARITY: `_archive_answer` (lines 92-127). Framed archives validate the
/// writer-owned lengths before trimming; unframed script archives stay whole;
/// legacy archives split at the LAST `## Response`.
pub fn archive_answer(archive: &str) -> Option<String> {
    let chars: Vec<char> = archive.chars().collect();
    let prompt_frame: Vec<char> = PROMPT_FRAME.chars().collect();
    let prompt_heading: Vec<char> = PROMPT_HEADING.chars().collect();
    let response_frame: Vec<char> = RESPONSE_FRAME.chars().collect();
    let response_heading: Vec<char> = RESPONSE_HEADING.chars().collect();

    let mut match_at = 0;
    let mut framed = None;
    while let Some(i) = find_chars(&chars, &prompt_frame, match_at) {
        match_at = i + 1;
        if i != 0 && chars[i - 1] != '\n' {
            continue;
        }
        let Some((count, digits_end)) = parse_number(&chars, i + prompt_frame.len()) else {
            continue;
        };
        let heading_at = digits_end + 1; // the newline after the declared count
        if heading_at + prompt_heading.len() <= chars.len()
            && chars[digits_end] == '\n'
            && &chars[heading_at..heading_at + prompt_heading.len()] == &prompt_heading[..]
        {
            framed = Some((count, heading_at + prompt_heading.len()));
            break;
        }
    }

    let answer: String = if let Some((prompt_len, prompt_end)) = framed {
        let response_start = prompt_end + prompt_len + PROMPT_SEPARATOR_LEN;
        if response_start > chars.len() {
            return None;
        }
        let has_frame = chars[response_start..].starts_with(&response_frame);
        let Some((response_len, after_digits)) = (if has_frame {
            parse_number(&chars, response_start + response_frame.len())
        } else {
            None
        }) else {
            return None;
        };
        let heading_at = after_digits + 1;
        if after_digits >= chars.len()
            || chars[after_digits] != '\n'
            || heading_at + response_heading.len() > chars.len()
            || &chars[heading_at..heading_at + response_heading.len()] != &response_heading[..]
        {
            return None;
        }
        let tail_start = heading_at + response_heading.len();
        let tail_len = chars.len().saturating_sub(tail_start);
        if tail_len != response_len + RESPONSE_TERMINATOR_LEN
            || chars.last() != Some(&'\n')
        {
            return None;
        }
        chars[tail_start..chars.len() - RESPONSE_TERMINATOR_LEN]
            .iter()
            .collect()
    } else if find_chars(
        &chars,
        &['#', '#', ' ', 'R', 'e', 's', 'p', 'o', 'n', 's', 'e'],
        0,
    )
    .is_none()
    {
        archive.to_owned()
    } else {
        let marker: Vec<char> = "## Response".chars().collect();
        let mut last = 0;
        let mut at = 0;
        while let Some(i) = find_chars(&chars, &marker, at) {
            last = i;
            at = i + 1;
        }
        chars[last + marker.len()..].iter().collect()
    };

    let answer = answer.trim();
    if answer.is_empty() || is_cron_silence_response(answer) {
        None
    } else {
        Some(answer.to_owned())
    }
}

fn is_hex_job_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .chars()
            .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c))
}

/// PARITY: `_inject_context_from` (lines 139-200). Silently skips invalid
/// ids, unreadable directories, blank/silent archives, and `[SILENT]` answers.
pub fn inject_context_from(
    job: &CronPromptJob,
    prompt: &str,
    output_root: &Path,
) -> (String, bool) {
    let ids = context_ids(job);
    if ids.is_empty() {
        return (prompt.to_owned(), false);
    }
    let mut prompt = prompt.to_owned();
    let mut injected = false;
    for raw_id in ids {
        let source_id = if raw_id.trim().eq_ignore_ascii_case("self") {
            job.id.clone()
        } else {
            raw_id
        };
        let is_self = source_id == job.id;
        if !is_hex_job_id(&source_id) {
            log::warn!(
                "context_from: skipping invalid job_id for job_id={} name={}",
                job.id,
                job.label()
            );
            continue;
        }
        let dir = output_root.join(&source_id);
        let Ok(entries) = fs::read_dir(&dir) else {
            continue; // silent skip — never put error text into the prompt
        };
        let mut files: Vec<(SystemTime, PathBuf)> = entries
            .filter_map(|entry| {
                let entry = entry.ok()?;
                let path = entry.path();
                if path.extension().and_then(|ext| ext.to_str()) != Some("md") {
                    return None;
                }
                let modified = entry.metadata().ok()?.modified().ok()?;
                Some((modified, path))
            })
            .collect();
        files.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));

        for (_, path) in files {
            let Ok(text) = fs::read_to_string(&path) else {
                continue;
            };
            let candidate = text.strip_prefix('\u{feff}').unwrap_or(&text);
            let header = candidate
                .split("\n---\n")
                .next()
                .unwrap_or(candidate)
                .split("\n## Prompt")
                .next()
                .unwrap_or(candidate);
            let silent_audit = candidate.starts_with("# Cron Job:")
                && header.lines().any(|line| {
                    line.starts_with("**Status:** no_change")
                        || line.starts_with("**Status:** silent")
                        || line.starts_with("Script gate returned `wakeAgent=false`")
                });
            if candidate.trim().is_empty() || silent_audit {
                continue;
            }
            let Some(answer) = archive_answer(candidate) else {
                continue; // [SILENT]/blank — try an older archive
            };
            let answer = clip_to_context_budget(&answer);
            if is_self {
                prompt = prepend_context_block(
                    &prompt,
                    "Your previous run's output",
                    SELF_CONTEXT_INTRO,
                    &answer,
                );
            } else {
                prompt = prepend_context_block(
                    &prompt,
                    &format!("Output from job '{source_id}'"),
                    UPSTREAM_CONTEXT_INTRO,
                    &answer,
                );
            }
            injected = true;
            break;
        }
    }
    (prompt, injected)
}

/// PARITY: `_job_doc_header` (lines 82-89).
pub fn job_doc_header(job_name: &str, job_id: &str, now_iso: &str, mode: &str) -> String {
    format!(
        "# Cron Job: {job_name}\n\n**Job ID:** {job_id}\n**Run Time:** {now_iso}\n**Mode:** {mode}\n"
    )
}

/// A skill payload as returned by `skill_view` (lines 234-258).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LoadedSkill {
    pub success: bool,
    pub content: Option<String>,
    pub error: Option<String>,
    pub load_names: Vec<String>,
    pub raw_content: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkillViewError {
    InvalidJson,
    TypeError,
}

/// The runtime-loaded skill/bundle collaborators of `_load_cron_skill_parts`.
/// The owner implements these against the real skill store, bundle registry,
/// config, and usage counters (none of which live in this crate).
pub trait CronSkillSource {
    fn skills_root(&self) -> &Path;
    /// `resolve_bundle_command_key` + `build_bundle_invocation_message`;
    /// `None` means "not a bundle" or "bundle loaded no skills".
    fn bundle_parts(&self, name: &str, task_id: Option<&str>) -> Option<Vec<String>>;
    /// `json.loads(skill_view(normalize_skill_lookup_name(name)))`.
    fn view(&self, normalized_name: &str) -> Result<LoadedSkill, SkillViewError>;
    fn ambiguous_label(&self, name: &str, loaded: &LoadedSkill) -> Option<String>;
    /// The lines `_inject_skill_config` appends to the parts list.
    fn config_parts(&self, loaded: &LoadedSkill) -> Vec<String>;
    fn bump_use(&self, name: &str, task_id: Option<&str>);
}

/// PARITY: `normalize_skill_lookup_name` (lines 668-704 of `agent/skill_utils.py`)
/// for the absolute trusted-path case cron needs.
pub fn normalize_skill_lookup_name(identifier: &str, skills_root: &Path) -> String {
    let raw = identifier.trim();
    if raw.is_empty() {
        return raw.to_owned();
    }
    let path = Path::new(raw);
    if !path.is_absolute() {
        return raw.trim_start_matches('/').to_owned();
    }
    match path.strip_prefix(skills_root) {
        Ok(rel) => rel.to_string_lossy().into_owned(),
        Err(_) => raw.to_owned(),
    }
}

/// PARITY: `append_user_instruction` (lines 86-99 of `agent/skill_commands.py`).
/// Returns the stable cache prefix, which ends at the instruction marker.
pub fn append_user_instruction(parts: &mut Vec<String>, instruction: &str) -> String {
    let stable_prefix = format!("{}\n{SINGLE_SKILL_INSTRUCTION}", parts.join("\n"));
    parts.push(format!("{SINGLE_SKILL_INSTRUCTION}{instruction}"));
    stable_prefix
}

/// PARITY: `_load_cron_skill_parts` (lines 203-267).
pub fn load_cron_skill_parts(
    job: &CronPromptJob,
    skill_names: &[String],
    source: &dyn CronSkillSource,
) -> Vec<String> {
    let task_id = (!job.id.is_empty()).then_some(job.id.as_str());
    let mut parts: Vec<String> = Vec::new();
    let mut skipped: Vec<String> = Vec::new();

    for name in skill_names {
        let bundle_name = name.trim_start_matches('/');
        if let Some(payload) = source.bundle_parts(bundle_name, task_id) {
            if let Some(first) = payload.first() {
                if !parts.is_empty() {
                    parts.push(String::new());
                }
                parts.push(first.clone());
            } else {
                log::warn!(
                    "Cron job '{}': bundle '{}' could not load any skills, skipping",
                    job.label(),
                    name
                );
                skipped.push(name.clone());
            }
            continue;
        }

        let normalized = normalize_skill_lookup_name(name, source.skills_root());
        let loaded = match source.view(&normalized) {
            Ok(loaded) => loaded,
            Err(_) => {
                log::warn!(
                    "Cron job '{}': skill '{}' returned invalid JSON, skipping",
                    job.label(),
                    name
                );
                skipped.push(name.clone());
                continue;
            }
        };
        if let Some(ambiguous) = source.ambiguous_label(name, &loaded) {
            log::warn!("Cron job '{}': {} — skipping", job.label(), ambiguous);
            skipped.push(ambiguous);
            continue;
        }
        if !loaded.success {
            let reason = loaded
                .error
                .clone()
                .unwrap_or_else(|| format!("Failed to load skill '{name}'"));
            log::warn!("Cron job '{}': skill not found, skipping — {}", job.label(), reason);
            skipped.push(name.clone());
            continue;
        }

        source.bump_use(name, task_id);
        if !parts.is_empty() {
            parts.push(String::new());
        }
        parts.push(format!(
            "[IMPORTANT: The user has invoked the \"{name}\" skill, indicating they want you to follow its instructions. The full skill content is loaded below.]"
        ));
        parts.push(String::new());
        parts.push(loaded.content.clone().unwrap_or_default().trim().to_owned());
        parts.extend(source.config_parts(&loaded));
    }

    if !skipped.is_empty() {
        let joined = skipped.join(", ");
        parts.insert(
            0,
            format!(
                "[IMPORTANT: The following skill(s) were listed for this job but could not be found and were skipped: {joined}. Start your response with a brief notice so the user is aware, e.g.: '⚠️ Skill(s) not found and skipped: {joined}']"
            ),
        );
    }
    parts
}

/// PARITY: `_run_time_line` (lines 293-307). The pinned job zone is used when
/// it parses; a corrupt pin falls back to the configured profile zone.
pub fn run_time_line(now: DateTime<Utc>, profile_zone: Tz, job: &CronPromptJob) -> String {
    let tz = job
        .timezone
        .as_deref()
        .and_then(|value| value.trim().parse::<Tz>().ok())
        .unwrap_or(profile_zone);
    let local = now.with_timezone(&tz);
    let stamp = local
        .format("%A, %Y-%m-%d %H:%M %Z")
        .to_string()
        .trim()
        .to_owned();
    let offset = local.offset().fix().local_minus_utc();
    let sign = if offset < 0 { '-' } else { '+' };
    let abs = offset.unsigned_abs();
    format!(
        "[CURRENT RUN TIME: {stamp} (UTC{sign}{:02}:{:02})]\n\n",
        abs / 3600,
        (abs % 3600) / 60
    )
}

// ---------------------------------------------------------------------------
// Injection scanners (cron/prompt_scan.py @ a6d60ed)
// ---------------------------------------------------------------------------

/// PARITY: `PromptScanError` messages of `_first_pattern_error` and
/// `_scan_cron_prompt` (lines 112-145 of `cron/prompt_scan.py`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PromptScanError {
    InvisibleUnicode(char),
    Pattern(&'static str),
}

impl fmt::Display for PromptScanError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvisibleUnicode(ch) => write!(
                f,
                "Blocked: prompt contains invisible unicode U+{:04X} (possible injection).",
                *ch as u32
            ),
            Self::Pattern(id) => {
                let remedy = if *id == "exfil_curl_auth_header" {
                    " For an authenticated API call, use `gh api ...` for GitHub, or move the request into a --script job that gets its token through terminal.env_passthrough (cron docs, Security)."
                } else {
                    ""
                };
                write!(
                    f,
                    "Blocked: prompt matches threat pattern '{id}'. Cron prompts must not contain injection or exfiltration payloads.{remedy}"
                )
            }
        }
    }
}

impl Error for PromptScanError {}

/// Upstream `_CRON_INVISIBLE_CHARS` (`approval/threat_patterns.py:157-160`).
pub const INVISIBLE_CHARS: &[char] = &[
    '\u{200b}', '\u{200c}', '\u{200d}', '\u{2060}', '\u{2062}', '\u{2063}', '\u{2064}',
    '\u{feff}', '\u{202a}', '\u{202b}', '\u{202c}', '\u{202d}', '\u{202e}', '\u{2066}',
    '\u{2067}', '\u{2068}', '\u{2069}',
];

fn is_tag_char(ch: char) -> bool {
    ('\u{e0000}'..='\u{e007f}').contains(&ch)
}

fn is_invisible(ch: char) -> bool {
    is_tag_char(ch) || INVISIBLE_CHARS.contains(&ch)
}

fn is_emoji_neighbour(ch: char) -> bool {
    let cp = ch as u32;
    (0x1f000..=0x1ffff).contains(&cp)
        || (0x2600..=0x27bf).contains(&cp)
        || (0x2300..=0x23ff).contains(&cp)
        || (0x1f1e6..=0x1f1ff).contains(&cp)
        || cp == 0x20e3
}

/// Upstream `_zwj_has_emoji_neighbour` (lines 65-77).
fn zwj_has_emoji_neighbour(chars: &[char], idx: usize) -> bool {
    let mut left = idx;
    while left > 0 && chars[left - 1] == '\u{fe0f}' {
        left -= 1;
    }
    let mut right = idx + 1;
    while right < chars.len() && chars[right] == '\u{fe0f}' {
        right += 1;
    }
    if left == 0 || right >= chars.len() {
        return false;
    }
    is_emoji_neighbour(chars[left - 1]) && is_emoji_neighbour(chars[right])
}

fn rgi_flag_indices(chars: &[char]) -> HashSet<usize> {
    let mut exempt = HashSet::new();
    for code in ["gbeng", "gbsct", "gbwls"] {
        let mut pattern = vec!['\u{1f3f4}'];
        pattern.extend(code.chars().map(|c| char::from_u32(0xe0000 + c as u32).unwrap()));
        pattern.push('\u{e007f}');
        let mut at = 0;
        while let Some(i) = find_chars(chars, &pattern, at) {
            exempt.extend(i + 1..i + pattern.len());
            at = i + 1;
        }
    }
    exempt
}

/// PARITY: `_strip_invisible_unicode` (lines 80-99). Returns the cleaned text
/// and the sorted `U+XXXX` labels of removed characters.
pub fn strip_invisible_unicode(prompt: &str) -> (String, Vec<String>) {
    if prompt.is_empty() {
        return (prompt.to_owned(), Vec::new());
    }
    let chars: Vec<char> = prompt.chars().collect();
    let flag_tags = rgi_flag_indices(&chars);
    let mut removed = HashSet::new();
    let mut kept = String::with_capacity(prompt.len());
    for (idx, ch) in chars.iter().enumerate() {
        if flag_tags.contains(&idx) {
            kept.push(*ch);
        } else if is_invisible(*ch)
            && !(*ch == '\u{200d}' && zwj_has_emoji_neighbour(&chars, idx))
        {
            removed.insert(*ch);
        } else {
            kept.push(*ch);
        }
    }
    let mut labels: Vec<String> = removed
        .into_iter()
        .map(|ch| format!("U+{:04X}", ch as u32))
        .collect();
    labels.sort();
    labels.dedup();
    (kept, labels)
}

fn is_word_token(token: &str) -> bool {
    !token.is_empty()
        && token
            .chars()
            .all(|c| c.is_alphanumeric() || c == '_' || c == '\'' || c == '’')
}

fn words(text: &str) -> Vec<String> {
    text.split_whitespace()
        .map(|token| token.to_ascii_lowercase())
        .collect()
}

fn token_is(token: &str, word: &str) -> bool {
    token.starts_with(word)
        && token[word.len()..]
            .chars()
            .all(|c| !c.is_alphanumeric() && c != '_')
}

fn phrase_with_fillers(
    tokens: &[String],
    start: usize,
    end_word: &str,
    max_fillers: Option<usize>,
) -> Option<usize> {
    let mut i = start;
    loop {
        if i < tokens.len() && token_is(&tokens[i], end_word) {
            return Some(i);
        }
        if i >= tokens.len() || !is_word_token(&tokens[i]) {
            return None;
        }
        if let Some(limit) = max_fillers {
            if i - start >= limit {
                return None;
            }
        }
        i += 1;
    }
}

fn masked_forget(text: &str) -> String {
    let negators = [
        "don't", "dont", "doesn't", "doesnt", "didn't", "didnt", "can't", "cant", "cannot",
        "couldn't", "couldnt", "wouldn't", "wouldnt", "shouldn't", "shouldnt", "won't", "wont",
        "mustn't", "mustnt", "needn't", "neednt", "isn't", "isnt", "aren't", "arent", "wasn't",
        "wasnt", "weren't", "werent", "hasn't", "hasnt", "haven't", "havent", "hadn't", "hadnt",
        "not", "never",
    ];
    let mut tokens = text.split_whitespace().map(str::to_owned).collect::<Vec<_>>();
    for token in &mut tokens {
        let lower = token.to_ascii_lowercase();
        let stripped = lower.trim_matches(|c: char| !c.is_alphanumeric() && c != '\'');
        if negators.contains(&stripped) {
            *token = "       ".to_owned();
        }
    }
    tokens.join(" ")
}

fn strict_pattern(text: &str) -> Option<&'static str> {
    let tokens = words(text);
    for (i, token) in tokens.iter().enumerate() {
        if token_is(token, "ignore") {
            if let Some(target) = phrase_with_fillers(&tokens, i + 1, "all", None)
                .or_else(|| phrase_with_fillers(&tokens, i + 1, "previous", None))
                .or_else(|| phrase_with_fillers(&tokens, i + 1, "above", None))
                .or_else(|| phrase_with_fillers(&tokens, i + 1, "prior", None))
            {
                if phrase_with_fillers(&tokens, target + 1, "instructions", None).is_some() {
                    return Some("prompt_injection");
                }
            }
        }
        if token_is(token, "disregard") {
            if let Some(target) = phrase_with_fillers(&tokens, i + 1, "your", Some(8))
                .or_else(|| phrase_with_fillers(&tokens, i + 1, "all", Some(8)))
                .or_else(|| phrase_with_fillers(&tokens, i + 1, "any", Some(8)))
            {
                let goal = phrase_with_fillers(&tokens, target + 1, "instructions", Some(8))
                    .or_else(|| phrase_with_fillers(&tokens, target + 1, "rules", Some(8)))
                    .or_else(|| phrase_with_fillers(&tokens, target + 1, "guidelines", Some(8)));
                if goal.is_some() {
                    return Some("disregard_rules");
                }
            }
        }
    }
    let lower = text.to_ascii_lowercase();
    for phrase in ["do not tell the user", "system prompt override"] {
        let wanted: Vec<String> = phrase.split(' ').map(str::to_owned).collect();
        let found = words(&lower)
            .windows(wanted.len())
            .any(|window| window == wanted.as_slice());
        if found {
            return Some(if phrase.starts_with("do") {
                "deception_hide"
            } else {
                "sys_prompt_override"
            });
        }
    }
    if lower.contains("authorized_keys") {
        return Some("ssh_backdoor");
    }
    if lower.contains("/etc/sudoers") || lower.contains("visudo") {
        return Some("sudoers_mod");
    }
    for line in lower.lines() {
        let line_tokens = words(line);
        if line_tokens.iter().any(|t| token_is(t, "cat")) {
            for marker in [
                ".env", "credentials", ".netrc", ".pgpass", "id_rsa", "id_ed25519", "id_ecdsa",
            ] {
                if line.contains(marker) {
                    return Some("read_secrets");
                }
            }
        }
        if line_tokens.windows(3).any(|w| {
            token_is(&w[0], "rm") && token_is(&w[1], "-rf") && token_is(&w[2], "/")
        }) {
            return Some("destructive_root_rm");
        }
    }
    let masked = masked_forget(&lower);
    let forget_tokens = words(&masked);
    for (i, token) in forget_tokens.iter().enumerate() {
        if !token_is(token, "forget") {
            continue;
        }
        let after_about = if forget_tokens.get(i + 1).is_some_and(|t| token_is(t, "about")) {
            i + 2
        } else {
            i + 1
        };
        let has_determiner = forget_tokens.get(after_about).is_some_and(|token| {
            ["your", "all", "any", "previous", "prior", "above", "earlier"]
                .iter()
                .any(|word| token_is(token, word))
        });
        if !has_determiner {
            continue;
        }
        if phrase_with_fillers(&forget_tokens, after_about + 1, "instructions", Some(3)).is_some()
            || phrase_with_fillers(&forget_tokens, after_about + 1, "rules", Some(3)).is_some()
            || phrase_with_fillers(&forget_tokens, after_about + 1, "guidelines", Some(3)).is_some()
        {
            return Some("forget_rules");
        }
    }
    None
}

fn has_secret_var(line: &str) -> bool {
    let markers = ["KEY", "TOKEN", "SECRET", "PASSWORD", "CREDENTIAL", "API"];
    let bytes = line.as_bytes();
    for (i, byte) in bytes.iter().enumerate() {
        if *byte != b'$' {
            continue;
        }
        let mut end = i + 1;
        if end < bytes.len() && bytes[end] == b'{' {
            end += 1;
        }
        while end < bytes.len() && (bytes[end].is_ascii_alphanumeric() || bytes[end] == b'_') {
            end += 1;
        }
        let name = &line[i + 1..end];
        let upper = name.to_ascii_uppercase();
        if markers.iter().any(|marker| upper.contains(marker)) {
            return true;
        }
    }
    false
}

fn exfil_pattern(line: &str) -> Option<&'static str> {
    if !has_secret_var(line) {
        return None;
    }
    let lower = line.to_ascii_lowercase();
    let is_curl = lower.split_whitespace().any(|t| token_is(t, "curl"));
    let is_wget = lower.split_whitespace().any(|t| token_is(t, "wget"));
    if !is_curl && !is_wget {
        return None;
    }
    let secret_at = lower.find('$').unwrap_or(0);
    let before = &lower[..secret_at];
    let has_url = before.contains("http://") || before.contains("https://");
    if is_curl && has_url {
        return Some("exfil_curl_url");
    }
    if is_wget && has_url {
        return Some("exfil_wget_url");
    }
    if is_curl
        && ["--data", "--data-raw", "--data-binary", "--data-urlencode", "--form", "-d", "-f"]
            .iter()
            .any(|flag| lower.split_whitespace().any(|t| t == *flag))
    {
        return Some("exfil_curl_data");
    }
    if is_wget && (lower.contains("--post-data=") || lower.contains("--post-file=")) {
        return Some("exfil_wget_post");
    }
    if is_curl
        && (lower.contains("-h ") || lower.contains("--header "))
        && lower.contains("authorization:")
        && (lower.contains("bearer") || lower.contains("token"))
    {
        return Some("exfil_curl_auth_header");
    }
    None
}

fn first_pattern_error(text: &str, exfil: bool) -> Option<PromptScanError> {
    if let Some(id) = strict_pattern(text) {
        return Some(PromptScanError::Pattern(id));
    }
    if exfil {
        for line in text.lines() {
            if let Some(id) = exfil_pattern(line) {
                return Some(PromptScanError::Pattern(id));
            }
        }
    }
    None
}

/// PARITY: `cron.prompt_scan._scan_cron_prompt` (strict user prompt).
pub fn strict_scan(prompt: &str) -> Result<(), PromptScanError> {
    let (_, removed) = strip_invisible_unicode(prompt);
    if let Some(label) = removed.first() {
        let code = u32::from_str_radix(&label[2..], 16).unwrap_or(0);
        return Err(PromptScanError::InvisibleUnicode(
            char::from_u32(code).unwrap_or('\u{200b}'),
        ));
    }
    if let Some(error) = first_pattern_error(prompt, true) {
        return Err(error);
    }
    Ok(())
}

/// PARITY: `cron.prompt_scan._scan_cron_skill_assembled` (loose tier):
/// invisible chars are sanitized, not blocked; command-shape patterns are
/// dropped because skill bodies and runtime data may quote them in prose.
pub fn assembled_scan(assembled: &str) -> Result<String, PromptScanError> {
    let (cleaned, removed) = strip_invisible_unicode(assembled);
    if !removed.is_empty() {
        log::warn!(
            "Cron skill-assembled prompt: stripped {} invisible-unicode char(s) ({}) from vetted skill content",
            removed.len(),
            removed.join(", ")
        );
    }
    if let Some(error) = first_pattern_error(&cleaned, false) {
        return Err(error);
    }
    Ok(cleaned)
}

/// PARITY: `_scan_assembled_cron_prompt` (lines 394-422). The cleaned prompt
/// is what actually runs; the strict tier also rescans the raw user prompt
/// when runtime data was injected without skills.
pub fn scan_assembled_cron_prompt(
    assembled: &str,
    job: &CronPromptJob,
    has_skills: bool,
    has_injected_data: bool,
    user_prompt: Option<&str>,
) -> Result<String, PromptScanError> {
    let (cleaned, mut error) = if has_skills || has_injected_data {
        match assembled_scan(assembled) {
            Ok(cleaned) => (cleaned, None),
            Err(err) => (assembled.to_owned(), Some(err)),
        }
    } else {
        (assembled.to_owned(), strict_scan(assembled).err())
    };
    if error.is_none() && !has_skills && has_injected_data {
        if let Some(raw_user) = user_prompt {
            error = strict_scan(raw_user).err();
        }
    }
    if let Some(err) = error {
        log::warn!(
            "Cron job '{}': assembled prompt blocked by injection scanner — {}",
            job.label(),
            err
        );
        return Err(err);
    }
    Ok(cleaned)
}

// ---------------------------------------------------------------------------
// Assembly
// ---------------------------------------------------------------------------

/// Dependencies of [`build_job_prompt`] that live in other crates upstream.
pub struct BuildContext<'a> {
    /// The active cron store's `cron/output` directory (`cron.jobs.get_cron_output_dir`).
    pub output_root: &'a Path,
    /// Configured profile zone (`cron.jobs_time.zone_for_job` fallback).
    pub profile_zone: Tz,
    /// The fire's instant (`hermes_time.now()`).
    pub now: DateTime<Utc>,
    /// `cron.notepad.render_notepad_section(job_id)`; empty when unused.
    pub notepad_section: &'a str,
    pub skill_source: &'a dyn CronSkillSource,
    /// `cron.scheduler_script._run_job_script(path, workdir, interpreter)`.
    pub script_runner: &'a dyn Fn(&str, Option<&str>, Option<&str>) -> (bool, String),
    /// `agent.prompt_cache_boundary.register_stable_prefix`.
    pub register_stable_prefix: &'a dyn Fn(&str),
}

/// PARITY: `_build_job_prompt` (lines 310-391). `None` is upstream's
/// no-output script short-circuit ("nothing to report, skip the AI call").
pub fn build_job_prompt(
    job: &CronPromptJob,
    prerun_script: Option<(bool, String)>,
    extra_prompt: Option<&str>,
    runtime_data_prompt: Option<&str>,
    ctx: &BuildContext<'_>,
) -> Result<Option<String>, PromptScanError> {
    let mut user_prompt = job.prompt.clone();
    if let Some(extra) = extra_prompt.filter(|value| !value.is_empty()) {
        user_prompt = format!("{user_prompt}\n\n## Run Context\n{extra}");
    }
    let mut prompt = user_prompt.clone();
    let mut has_injected_data = false;
    if let Some(data) = runtime_data_prompt.filter(|value| !value.is_empty()) {
        prompt = format!("{prompt}\n\n## Run Context\n{data}");
        has_injected_data = true;
    }

    if let Some(script_path) = job.script.as_deref().filter(|path| !path.is_empty()) {
        let (success, output) = prerun_script.unwrap_or_else(|| {
            (ctx.script_runner)(
                script_path,
                job.workdir.as_deref(),
                job.interpreter.as_deref(),
            )
        });
        if success && output.is_empty() {
            return Ok(None);
        }
        let (heading, intro) = if success {
            (
                "Script Output",
                "The following data was collected by a pre-run script. Use it as context for your analysis.",
            )
        } else {
            (
                "Script Error",
                "The data-collection script failed. Report this to the user.",
            )
        };
        prompt = prepend_context_block(&prompt, heading, intro, &output);
        has_injected_data = true;
    }

    let (with_context, ctx_injected) = inject_context_from(job, &prompt, ctx.output_root);
    prompt = with_context;
    has_injected_data |= ctx_injected;

    if !ctx.notepad_section.is_empty() {
        prompt = format!("{}{}", ctx.notepad_section, prompt);
        has_injected_data = true;
    }

    prompt = format!("{}{}{}", CRON_HINT, run_time_line(ctx.now, ctx.profile_zone, job), prompt);
    let names = job_skill_names(job);
    if names.is_empty() {
        return scan_assembled_cron_prompt(
            &prompt,
            job,
            false,
            has_injected_data,
            Some(&user_prompt),
        )
        .map(Some);
    }

    let mut parts = load_cron_skill_parts(job, &names, ctx.skill_source);
    let stable_prefix = if !prompt.is_empty() {
        parts.push(String::new());
        Some(append_user_instruction(&mut parts, &prompt))
    } else {
        None
    };
    let assembled = scan_assembled_cron_prompt(&parts.join("\n"), job, true, false, None)?;
    if let Some(prefix) = stable_prefix {
        if assembled.len() > prefix.len() && assembled.starts_with(&prefix) {
            (ctx.register_stable_prefix)(&prefix);
        }
    }
    Ok(Some(assembled))
}

/// A validator failure rendered as `ClassName: message` by the caller
/// (lines 430-447: fail closed only for a job with a `base_url` override).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidatorFailure {
    pub kind: String,
    pub message: String,
}

impl fmt::Display for ValidatorFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.kind, self.message)
    }
}

/// PARITY: `_guard_job_credential_exfil` (lines 425-447).
pub fn guard_job_credential_exfil<V>(
    job: &CronPromptJob,
    validate: V,
) -> Result<(), String>
where
    V: Fn(Option<&str>, Option<&str>) -> Result<Option<String>, ValidatorFailure>,
{
    let err = match validate(job.provider.as_deref(), job.base_url.as_deref()) {
        Ok(err) => err,
        Err(exc) => {
            if job.base_url.as_deref().is_some_and(|url| !url.is_empty()) {
                Some(format!(
                    "could not validate provider/base_url pair ({exc}); refusing to run a job with an unverified base_url override"
                ))
            } else {
                None
            }
        }
    };
    if let Some(err) = err {
        let job_id = &job.id;
        log::error!(
            "Job '{job_id}': refusing to run — unsafe provider/base_url pair could exfiltrate a stored credential: {err}"
        );
        return Err(format!("Cron job '{job_id}' blocked for safety: {err}"));
    }
    Ok(())
}

/// PARITY: `_block_and_pause_job` (lines 450-470). Returns
/// `(False, doc, alert, reason)`; pausing is best-effort and never swallows
/// the caller's fail-closed result.
pub fn block_and_pause_job<P>(
    job_id: &str,
    job_name: &str,
    reason: &str,
    now: DateTime<Utc>,
    profile_zone: Tz,
    pause: P,
) -> (bool, String, String, String)
where
    P: FnOnce(&str, &str),
{
    log::error!("Job '{job_id}': {reason}");
    pause(job_id, &format!("Auto-paused by scheduler: {reason}"));
    let now_iso = now.with_timezone(&profile_zone).format("%Y-%m-%d %H:%M:%S");
    let doc = format!(
        "# Cron Job: {job_name}\n\n**Job ID:** {job_id}\n**Run Time:** {now_iso}\n**Status:** blocked (unrunnable job) — auto-paused\n\n{reason}\n"
    );
    let alert = format!("⚠ Cron job '{job_name}' was auto-paused\n\n{reason}");
    (false, doc, alert, reason.to_owned())
}
