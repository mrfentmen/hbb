//! Structural + convention linter for `SKILL.md` files.
//!
//! PARITY: `tools/skill_linter.py` @ `a6d60ed` (227 LOC, ported 1:1).
//!
//! The hard validator (`skill_manager_tool._validate_frontmatter`) blocks the
//! non-negotiables; this is the advisory companion encoding the
//! CONTRIBUTING.md "Skill authoring standards" a human reviewer would
//! otherwise catch. Findings never block by themselves — [`lint_content`]
//! returns [`LintFinding`] rows and the caller decides. Frontmatter parsing
//! keeps the BOM handling and the prompt-description budget in one place.
//!
//! DOCUMENTED DIVERGENCES (same names as in module docs):
//! - Frontmatter YAML is a hand-rolled subset parser (scalars, flow lists,
//!   block lists, nested maps for `metadata`/`platforms`) so this crate
//!   gains no new dependency. Full `serde_yaml` mapping (anchors, folded
//!   scalars, duplicate-key rejection) is out of scope; the shapes the
//!   authoring standard uses parse identically.
//! - `get_skill_desc_limit()` returns [`SKILL_PROMPT_DESC_LIMIT`] (60).
//!   Upstream resolves `agent.skill_utils.get_skill_desc_limit` dynamically
//!   with the same 60 fallback; at the pinned commit the value is 60.
//! - `lint_skill` returns `io::Result` (Python raises on unreadable files).
//! - Character counts use Unicode scalar values (`chars().count()`), matching
//!   Python `len()` on `str`; byte length is never used.
//! - The incident-reference `(?<![\w/])` lookbehind is a preceding-char
//!   check around one leftmost-match pass (the std `regex` crate has no
//!   lookbehind); `PR #123` counts once, like the upstream alternation.

use std::collections::{BTreeMap, HashSet};
use std::path::Path;
use std::sync::LazyLock;

/// Advisory error severity.
pub const ERROR: &str = "error";
/// Advisory warning severity.
pub const WARNING: &str = "warning";

/// Prompt-index description budget (chars).
///
/// PARITY: `agent.skill_utils.SKILL_PROMPT_DESC_LIMIT` fallback (60).
pub const SKILL_PROMPT_DESC_LIMIT: usize = 60;
/// Max `references/` markdown files before the hoarding shape fires.
pub const MAX_REFERENCE_FILES: usize = 60;
/// Soft `SKILL.md` body budget (chars, ~3x the ~200-line authoring standard).
pub const BODY_SOFT_BUDGET_CHARS: usize = 24_000;

const INCIDENT_REF_MIN: usize = 4;
const INCIDENT_REF_PER_KCHAR: f64 = 0.5;

/// Shell utilities already wrapped as native tools (banned in prose).
const SHELL_UTIL_TO_TOOL: &[(&str, &str)] = &[
    ("grep", "search_files"),
    ("rg", "search_files"),
    ("cat", "read_file"),
    ("head", "read_file"),
    ("tail", "read_file"),
    ("sed", "patch"),
    ("awk", "patch"),
    ("find", "search_files (target='files')"),
    ("ls", "search_files (target='files')"),
];
const MARKETING_WORDS: &[&str] = &[
    "powerful",
    "comprehensive",
    "seamless",
    "advanced",
    "cutting-edge",
    "state-of-the-art",
    "revolutionary",
    "robust",
];
/// POSIX-only primitives requiring `platforms:` when a bundled script uses them.
const POSIX_PRIMITIVES: &[&str] = &[
    "fcntl",
    "termios",
    "os.setsid",
    "signal.SIGKILL",
    "osascript",
    "/proc/",
    "apt-get",
    "systemctl",
];
/// Scaffolding files a skill must not ship.
const FORBIDDEN_FILES: &[&str] = &[
    "README.md",
    "CHANGELOG.md",
    "install.sh",
    ".env",
    ".env.example",
    ".gitignore",
];
/// The load-bearing section is presence-checked, not order-checked.
const EXPECTED_SECTIONS: &[&str] = &["When to Use", "When to use"];
const VALID_PLATFORMS: &[&str] = &["linux", "macos", "windows", "darwin"];

/// Prompt-index description budget.
pub fn get_skill_desc_limit() -> usize {
    SKILL_PROMPT_DESC_LIMIT
}

/// A single advisory lint result. Severity is caller metadata.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LintFinding {
    /// [`ERROR`] | [`WARNING`].
    pub severity: String,
    /// Machine-stable rule id (e.g. `name-format`).
    pub rule: String,
    /// Human-readable explanation.
    pub message: String,
}

fn err(rule: &str, message: String) -> LintFinding {
    LintFinding {
        severity: ERROR.to_string(),
        rule: rule.to_string(),
        message,
    }
}

fn warn(rule: &str, message: String) -> LintFinding {
    LintFinding {
        severity: WARNING.to_string(),
        rule: rule.to_string(),
        message,
    }
}

fn with_commas(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, c) in s.chars().rev().enumerate() {
        if i > 0 && i % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out.chars().rev().collect()
}

fn python_str_list(items: &[String]) -> String {
    let inner: Vec<String> = items.iter().map(|s| format!("'{s}'")).collect();
    format!("[{}]", inner.join(", "))
}

// ---------------------------------------------------------------------------
// Frontmatter subset parser.
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
enum FVal {
    Str(String),
    List(Vec<FVal>),
    Map(BTreeMap<String, FVal>),
    Null,
}

impl FVal {
    fn as_str_owned(&self) -> String {
        match self {
            FVal::Str(s) => s.clone(),
            FVal::Null => "None".to_string(),
            FVal::List(items) => {
                let inner: Vec<String> =
                    items.iter().map(|v| format!("'{}'", v.as_str_owned())).collect();
                format!("[{}]", inner.join(", "))
            }
            FVal::Map(m) => {
                let inner: Vec<String> = m
                    .iter()
                    .map(|(k, v)| format!("'{k}': '{v}'", v = v.as_str_owned()))
                    .collect();
                format!("{{{}}}", inner.join(", "))
            }
        }
    }

    fn is_truthy(&self) -> bool {
        match self {
            FVal::Null => false,
            FVal::Str(s) => !s.is_empty(),
            FVal::List(v) => !v.is_empty(),
            FVal::Map(m) => !m.is_empty(),
        }
    }
}

#[derive(Debug, Clone, Default)]
struct Frontmatter {
    map: BTreeMap<String, FVal>,
}

impl Frontmatter {
    fn contains(&self, key: &str) -> bool {
        self.map.contains_key(key)
    }

    fn get(&self, key: &str) -> Option<&FVal> {
        self.map.get(key)
    }
}

struct RawLine {
    indent: usize,
    content: String,
}

fn strip_inline_comment(s: &str) -> &str {
    let b = s.as_bytes();
    let mut in_single = false;
    let mut in_double = false;
    let mut i = 0;
    while i < b.len() {
        let c = b[i] as char;
        if in_single {
            if c == '\'' {
                in_single = false;
            }
            i += 1;
            continue;
        }
        if in_double {
            if c == '\\' {
                i += 2;
                continue;
            }
            if c == '"' {
                in_double = false;
            }
            i += 1;
            continue;
        }
        match c {
            '\'' => in_single = true,
            '"' => in_double = true,
            '#' if i == 0 || b[i - 1] == b' ' || b[i - 1] == b'\t' => {
                let mut start = i;
                while start > 0 && (b[start - 1] == b' ' || b[start - 1] == b'\t') {
                    start -= 1;
                }
                return s[..start].trim_end();
            }
            _ => {}
        }
        i += 1;
    }
    s
}

fn unquote(s: &str) -> String {
    let t = s.trim();
    if t.len() >= 2
        && ((t.starts_with('\'') && t.ends_with('\'')) || (t.starts_with('"') && t.ends_with('"')))
    {
        t[1..t.len() - 1].to_string()
    } else {
        t.to_string()
    }
}

fn parse_flow_list(inner: &str) -> Vec<FVal> {
    let mut items = Vec::new();
    let mut cur = String::new();
    let mut in_single = false;
    let mut in_double = false;
    for c in inner.chars() {
        match c {
            '\'' if !in_double => {
                in_single = !in_single;
                cur.push(c);
            }
            '"' if !in_single => {
                in_double = !in_double;
                cur.push(c);
            }
            ',' if !in_single && !in_double => {
                if !cur.trim().is_empty() {
                    items.push(FVal::Str(unquote(cur.trim())));
                }
                cur.clear();
            }
            _ => cur.push(c),
        }
    }
    if !cur.trim().is_empty() {
        items.push(FVal::Str(unquote(cur.trim())));
    }
    items
}

fn parse_map(lines: &[RawLine], pos: &mut usize, min_indent: usize) -> BTreeMap<String, FVal> {
    let mut map = BTreeMap::new();
    while *pos < lines.len() {
        if lines[*pos].indent < min_indent {
            break;
        }
        if lines[*pos].indent > min_indent {
            break;
        }
        let content = lines[*pos].content.clone();
        if content.starts_with("- ") || content == "-" {
            break;
        }
        let Some(colon) = content.find(':') else {
            *pos += 1;
            continue;
        };
        let key = unquote(content[..colon].trim());
        if key.is_empty() {
            *pos += 1;
            continue;
        }
        let rest = strip_inline_comment(content[colon + 1..].trim()).to_string();
        if rest.is_empty() {
            let next = *pos + 1;
            if next < lines.len() && lines[next].indent > min_indent {
                let child_indent = lines[next].indent;
                *pos += 1;
                if lines[*pos].content.starts_with("- ") || lines[*pos].content == "-" {
                    let list = parse_list(lines, pos, child_indent);
                    map.insert(key, FVal::List(list));
                } else {
                    let sub = parse_map(lines, pos, child_indent);
                    map.insert(key, FVal::Map(sub));
                }
            } else {
                map.insert(key, FVal::Null);
                *pos += 1;
            }
        } else if rest.starts_with('[') {
            if let Some(end) = rest.find(']') {
                map.insert(key, FVal::List(parse_flow_list(&rest[1..end])));
            } else {
                map.insert(key, FVal::Str(unquote(&rest)));
            }
            *pos += 1;
        } else if rest == "[]" {
            map.insert(key, FVal::List(Vec::new()));
            *pos += 1;
        } else if rest == "{}" {
            map.insert(key, FVal::Map(BTreeMap::new()));
            *pos += 1;
        } else {
            map.insert(key, FVal::Str(unquote(&rest)));
            *pos += 1;
        }
    }
    map
}

fn parse_list(lines: &[RawLine], pos: &mut usize, min_indent: usize) -> Vec<FVal> {
    let mut items = Vec::new();
    // Caller has advanced past the key line; pos is at the first item.
    let mut i = *pos;
    while i < lines.len() {
        if lines[i].indent < min_indent {
            break;
        }
        if lines[i].indent > min_indent {
            break;
        }
        let c = lines[i].content.clone();
        if !(c.starts_with("- ") || c == "-") {
            break;
        }
        let after = if c == "-" {
            String::new()
        } else {
            strip_inline_comment(c[2..].trim()).to_string()
        };
        if after.is_empty() {
            items.push(FVal::Null);
        } else {
            items.push(FVal::Str(unquote(&after)));
        }
        i += 1;
    }
    *pos = i;
    items
}

/// Split `content` into `(frontmatter, body)`.
///
/// PARITY: `agent.skill_utils.parse_frontmatter` — leading BOM stripped,
/// `---` fence search via `\n---\s*\n` on `content[3..]`, malformed YAML
/// falls back to tolerant line splitting (this parser is already tolerant).
fn parse_frontmatter(content: &str) -> (Frontmatter, String) {
    let s = content.strip_prefix('\u{FEFF}').unwrap_or(content);
    if !s.starts_with("---") {
        return (Frontmatter::default(), s.to_string());
    }
    let rest = &s[3..];
    let fence = regex::Regex::new(r"\n---\s*\n").expect("fence regex");
    let Some(m) = fence.find(rest) else {
        return (Frontmatter::default(), s.to_string());
    };
    let yaml_content = &s[3..m.start() + 3];
    let body = s[m.end() + 3..].to_string();
    let mut raw = Vec::new();
    for line in yaml_content.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let indent = line.len() - line.trim_start().len();
        raw.push(RawLine {
            indent,
            content: trimmed.to_string(),
        });
    }
    let mut pos = 0;
    let map = parse_map(&raw, &mut pos, 0);
    (Frontmatter { map }, body)
}

// ---------------------------------------------------------------------------
// Checks.
// ---------------------------------------------------------------------------

static NAME_RE: LazyLock<regex::Regex> =
    LazyLock::new(|| regex::Regex::new(r"^[a-z0-9][a-z0-9_-]*$").expect("name regex"));

static SECTION_RES: LazyLock<Vec<regex::Regex>> = LazyLock::new(|| {
    EXPECTED_SECTIONS
        .iter()
        .map(|s| regex::Regex::new(&format!(r"(?m)^#+\s+{}", regex::escape(s))).expect("section regex"))
        .collect()
});

static CODE_BLOCK_RE: LazyLock<regex::Regex> =
    LazyLock::new(|| regex::Regex::new(r"(?s)```.*?```").expect("code block regex"));

static DANGLING_RE: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(r"(references|templates|assets)/[\w./-]+").expect("dangling regex")
});

static MARKETING_RES: LazyLock<Vec<(String, regex::Regex)>> = LazyLock::new(|| {
    MARKETING_WORDS
        .iter()
        .map(|w| {
            (
                (*w).to_string(),
                regex::Regex::new(&format!(r"(?i)\b{}\b", regex::escape(w)))
                    .expect("marketing regex"),
            )
        })
        .collect()
});

fn strip_code_blocks(body: &str) -> String {
    CODE_BLOCK_RE.replace_all(body, "").into_owned()
}

fn check_frontmatter(fm: &Frontmatter, skill_dir: Option<&Path>) -> Vec<LintFinding> {
    let mut out = Vec::new();
    let name = fm
        .get("name")
        .map(|v| v.as_str_owned())
        .unwrap_or_default()
        .trim()
        .to_string();
    if !name.is_empty() && !NAME_RE.is_match(&name) {
        out.push(err(
            "name-format",
            format!(
                "name '{name}' must be lowercase letters, digits, hyphens, and underscores only."
            ),
        ));
    }
    if let Some(dir) = skill_dir {
        if !name.is_empty() {
            if let Some(dir_name) = dir.file_name().and_then(|s| s.to_str()) {
                if name != dir_name {
                    out.push(err(
                        "name-dir-mismatch",
                        format!(
                            "frontmatter name '{name}' does not match directory '{dir_name}'; they must be identical."
                        ),
                    ));
                }
            }
        }
    }
    // Measure the raw authored value: the prompt index truncates, so the raw
    // length is what loses routing signal.
    let raw_desc = fm.get("description").map(|v| v.as_str_owned()).unwrap_or_default();
    let desc = raw_desc.trim().trim_matches(|c| c == '\'' || c == '"').to_string();
    let limit = get_skill_desc_limit();
    if desc.chars().count() > limit {
        out.push(warn(
            "description-length",
            format!(
                "description is {} chars; the skill index shows {limit} and clips the rest, losing routing signal. Keep it to one sentence.",
                desc.chars().count()
            ),
        ));
    }
    let lowered = desc.to_lowercase();
    let hits: Vec<String> = MARKETING_RES
        .iter()
        .filter(|(_, re)| re.is_match(&lowered))
        .map(|(w, _)| w.clone())
        .collect();
    if !hits.is_empty() {
        out.push(warn(
            "description-marketing",
            format!(
                "description contains marketing words {}; state the capability, not adjectives.",
                python_str_list(&hits)
            ),
        ));
    }
    for key in ["version", "author", "license"] {
        if !fm.contains(key) {
            out.push(warn(
                "missing-metadata",
                format!("frontmatter is missing '{key}'; every peer skill has it."),
            ));
        }
    }
    match fm.get("metadata") {
        Some(FVal::Map(meta)) => match meta.get("hermes") {
            Some(FVal::Map(hermes)) => {
                if !hermes.contains_key("tags") {
                    out.push(warn("missing-metadata", "metadata.hermes.tags is missing.".to_string()));
                }
            }
            _ => out.push(warn(
                "missing-metadata",
                "frontmatter is missing metadata.hermes.{tags, related_skills}.".to_string(),
            )),
        },
        _ => out.push(warn(
            "missing-metadata",
            "frontmatter is missing metadata.hermes.{tags, related_skills}.".to_string(),
        )),
    }
    let author = fm.get("author").map(|v| v.as_str_owned()).unwrap_or_default();
    if !author.is_empty() {
        let lowered = author.trim().to_lowercase();
        if (lowered == "hermes" || lowered == "agent" || lowered == "hermes agent")
            && author != "Hermes Agent"
        {
            out.push(warn(
                "author-caps",
                format!(
                    "author '{author}' should be 'Hermes Agent' (proper caps) or a real contributor name."
                ),
            ));
        }
    }
    if let Some(platforms) = fm.get("platforms") {
        if platforms.is_truthy() {
            let items: Vec<String> = match platforms {
                FVal::List(v) => v.iter().map(|x| x.as_str_owned()).collect(),
                other => vec![other.as_str_owned()],
            };
            let bad: Vec<String> = items
                .iter()
                .filter(|p| !VALID_PLATFORMS.contains(&p.to_lowercase().as_str()))
                .cloned()
                .collect();
            if !bad.is_empty() {
                let mut valid: Vec<String> =
                    VALID_PLATFORMS.iter().map(|s| (*s).to_string()).collect();
                valid.sort();
                out.push(warn(
                    "platforms-value",
                    format!(
                        "platforms contains unrecognized value(s) {}; expected a subset of {}.",
                        python_str_list(&bad),
                        python_str_list(&valid)
                    ),
                ));
            }
        }
    }
    out
}

fn is_word_or_slash(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '/'
}

fn count_incident_refs(prose: &str) -> usize {
    // PARITY: `(?<![\w/])#\d{3,6}\b|\b(?:PR|issue)\s*#?\\d{3,6}\b`.
    // The std regex crate has no lookbehind, so the `#...` branch checks
    // the preceding char by hand. One leftmost-match pass (like the
    // upstream alternation) avoids double-counting `PR #123`.
    static RE: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"(?i)\b(?:PR|issue)\s*#?\d{3,6}\b|#\d{3,6}\b").expect("incident regex")
    });
    let mut n = 0;
    for m in RE.find_iter(prose) {
        let mat = m.as_str();
        if mat.starts_with('#') {
            let before = prose[..m.start()].chars().next_back();
            if before.is_some_and(is_word_or_slash) {
                continue;
            }
        }
        n += 1;
    }
    n
}

fn check_body(body: &str, skill_dir: Option<&Path>) -> Vec<LintFinding> {
    let mut out = Vec::new();
    let len_chars = body.chars().count();
    if len_chars > BODY_SOFT_BUDGET_CHARS {
        out.push(warn(
            "oversized-body",
            format!(
                "SKILL.md body is {} chars (~{} tokens); skill_view loads all of it and it stays in context for every later call of the session. Keep the always-on rules here (~200 lines) and move topic depth into references/<topic>.md, linked from the body.",
                with_commas(len_chars),
                with_commas(len_chars / 4)
            ),
        ));
    }
    let prose = strip_code_blocks(body);
    for (util, tool) in SHELL_UTIL_TO_TOOL {
        if prose.contains(&format!("`{util}`")) {
            out.push(warn(
                "shell-utility-reference",
                format!("prose references `{util}`; name the native tool `{tool}` instead."),
            ));
        }
    }
    if !SECTION_RES.iter().any(|re| re.is_match(body)) {
        out.push(warn(
            "missing-section",
            "no '## When to Use' section found; skills need explicit trigger conditions near the top."
                .to_string(),
        ));
    }
    let refs = count_incident_refs(&prose);
    let prose_len = prose.chars().count().max(1);
    if refs >= INCIDENT_REF_MIN && refs as f64 / prose_len as f64 * 1000.0 >= INCIDENT_REF_PER_KCHAR
    {
        out.push(warn(
            "incident-log-shape",
            format!(
                "{refs} PR/issue references in prose; write the generalizable rule + why and drop the incident numbers \u{2014} the rule must stand without the story."
            ),
        ));
    }
    let Some(dir) = skill_dir else {
        return out;
    };
    let mut seen: HashSet<String> = HashSet::new();
    for m in DANGLING_RE.find_iter(&prose) {
        let Ok(m) = m else { continue };
        let rel = m.as_str().to_string();
        if seen.contains(&rel) || rel.contains('*') || rel.ends_with('/') {
            continue;
        }
        seen.insert(rel.clone());
        if !dir.join(&rel).exists() {
            out.push(warn(
                "dangling-reference",
                format!("body references '{rel}' but that file does not exist in the skill directory."),
            ));
        }
    }
    out
}

fn visit_files(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = entries.filter_map(|e| e.ok()).collect();
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let path = entry.path();
        if path.is_dir() {
            visit_files(&path, out);
        } else {
            out.push(path);
        }
    }
}

fn check_files(fm: &Frontmatter, skill_dir: &Path) -> Vec<LintFinding> {
    let mut out = Vec::new();
    let platforms_set = fm.get("platforms").is_some_and(|v| v.is_truthy());
    if !platforms_set {
        let scripts_dir = skill_dir.join("scripts");
        if scripts_dir.is_dir() {
            let mut all = Vec::new();
            visit_files(&scripts_dir, &mut all);
            all.sort();
            let mut offenders: Vec<(String, Vec<String>)> = Vec::new();
            for script in all {
                let ext_ok = script
                    .extension()
                    .and_then(|s| s.to_str())
                    .is_some_and(|e| e == "py" || e == "sh" || e == "bash");
                if !ext_ok || !script.is_file() {
                    continue;
                }
                let Ok(bytes) = std::fs::read(&script) else {
                    continue;
                };
                let text = String::from_utf8_lossy(&bytes);
                let hit: Vec<String> = POSIX_PRIMITIVES
                    .iter()
                    .filter(|p| text.contains(**p))
                    .map(|p| (*p).to_string())
                    .collect();
                if !hit.is_empty() {
                    let name = script
                        .file_name()
                        .map(|s| s.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    offenders.push((name, hit));
                }
            }
            if !offenders.is_empty() {
                offenders.sort_by(|a, b| a.0.cmp(&b.0));
                let detail = offenders
                    .iter()
                    .map(|(k, v)| format!("{k}: {}", python_str_list(v)))
                    .collect::<Vec<_>>()
                    .join("; ");
                out.push(warn(
                    "platforms-gating",
                    format!(
                        "scripts use POSIX-only primitives ({detail}) but no 'platforms:' frontmatter is declared. Fix cross-platform or gate with platforms: [linux, macos]."
                    ),
                ));
            }
        }
    }
    for fname in FORBIDDEN_FILES {
        if skill_dir.join(fname).exists() {
            out.push(warn(
                "forbidden-file",
                format!("skill ships '{fname}'; skills should not include scaffolding/config files."),
            ));
        }
    }
    let refs_dir = skill_dir.join("references");
    if refs_dir.is_dir() {
        let mut all = Vec::new();
        visit_files(&refs_dir, &mut all);
        let mut n = 0;
        for p in all {
            if p.extension().and_then(|s| s.to_str()) != Some("md") {
                continue;
            }
            let skip = p
                .components()
                .any(|c| c.as_os_str().to_string_lossy().starts_with('_'));
            if !skip {
                n += 1;
            }
        }
        if n > MAX_REFERENCE_FILES {
            out.push(warn(
                "references-sprawl",
                format!(
                    "{n} files under references/; that is a per-session log, not topical depth. Merge same-topic files into one rule set and drop incident narration."
                ),
            ));
        }
    }
    out
}

/// Lint raw `SKILL.md` content.
///
/// `skill_dir` enables on-disk checks (name/dir match, dangling links,
/// POSIX gating, forbidden files); without it only content checks run, which
/// is what the create path needs before the file exists.
pub fn lint_content(content: &str, skill_dir: Option<&Path>) -> Vec<LintFinding> {
    let (fm, body) = parse_frontmatter(content);
    let mut findings = check_frontmatter(&fm, skill_dir);
    findings.extend(check_body(&body, skill_dir));
    if let Some(dir) = skill_dir {
        findings.extend(check_files(&fm, dir));
    }
    findings
}

/// Lint a `SKILL.md` file on disk, with all on-disk checks enabled.
pub fn lint_skill(skill_md_path: &Path) -> std::io::Result<Vec<LintFinding>> {
    let bytes = std::fs::read(skill_md_path)?;
    let content = String::from_utf8_lossy(&bytes).into_owned();
    let parent = skill_md_path.parent();
    Ok(lint_content(&content, parent))
}
