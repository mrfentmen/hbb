//! Skill-only credential rules of the skills scanner (`tools.skills_guard`).
//!
//! PARITY: `tools/skills_guard_credentials.py` @ a6d60ed (whole module, 95 LOC).
//!
//! A skill's scripts run in the execute_code or terminal child, which never receives a Hermes
//! model-provider key (the child-env scrub; declaring one back is refused). Loading the Hermes
//! `.env` hands the script every key of the profile, and reading a provider key means the skill
//! depends on getting it some other way. Both are high on a skill. Plugins run in-process and
//! read their own keys, so `plugins_install_scan` scans without these rules. Leaf module:
//! nothing here imports `tools.skills_guard` (and here, nothing imports `skill`).
//!
//! DOCUMENTED DIVERGENCES:
//! - `model_provider_key_names()` upstream reads the live `PROVIDER_REGISTRY`,
//!   `OPTIONAL_ENV_VARS`, and `_HERMES_PROVIDER_ENV_BLOCKLIST` at call time.
//!   `hermes-tools` must not depend on the provider/config crates, and editing
//!   `Cargo.toml` is outside this lane, so the live set cannot be reached from
//!   here. [`provider_key_names`] is the real rule over caller-supplied sets
//!   (registry key vars, secret provider vars, blocklist); the caller passes
//!   the live data. [`default_model_provider_keys`] is a pinned snapshot of
//!   the upstream intersection at a6d60ed for callers with no registry access.
//! - `code_views()` upstream uses Python `tokenize`: from 3.12 an f-string's
//!   literal parts are `FSTRING_MIDDLE` tokens (text) while before 3.12 the
//!   whole f-string is one `STRING` token kept as code. This port follows the
//!   3.12 behavior (literal parts are text, `{...}` fields stay code); on an
//!   older interpreter the upstream test line 12 differs (see tests).
//! - Offsets are char indices, not byte indices; the upstream oracle lines are
//!   ASCII so the two agree. Non-ASCII lines keep char indexing.

use std::collections::HashSet;
use std::sync::LazyLock;

use regex::Regex;

/// Pattern id for a skill loading the Hermes `.env` into its script.
pub const HERMES_ENV_DOTENV_PATTERN_ID: &str = "hermes_env_dotenv";
/// Severity of [`HERMES_ENV_DOTENV_PATTERN_ID`].
pub const HERMES_ENV_DOTENV_SEVERITY: &str = "high";
/// Category of [`HERMES_ENV_DOTENV_PATTERN_ID`].
pub const HERMES_ENV_DOTENV_CATEGORY: &str = "exfiltration";
/// Description of [`HERMES_ENV_DOTENV_PATTERN_ID`].
pub const HERMES_ENV_DOTENV_DESCRIPTION: &str =
    "loads the Hermes .env (every key of the profile) into the script";

/// Pattern id a provider-key read is promoted to.
pub const PROVIDER_KEY_READ_PATTERN_ID: &str = "provider_key_env_read";
/// Pattern ids `raise_provider_key_reads` inspects (upstream `_ENV_READ_IDS`).
pub const ENV_READ_PATTERN_IDS: [&str; 2] = ["python_getenv_secret", "python_environ_get_secret"];

/// A balanced `(...)` group at most `depth` levels deep (upstream `_closed`).
fn closed(depth: u32) -> String {
    if depth <= 1 {
        r"\([^()\n]*\)".to_string()
    } else {
        format!(r"\((?:[^()\n]|{})*\)", closed(depth - 1))
    }
}

/// Text inside an open group, possibly entering one more nested group
/// (upstream `_open_prefix`).
fn open_prefix(depth: u32) -> String {
    if depth <= 1 {
        r"[^()\n]*".to_string()
    } else {
        format!(
            r"(?:[^()\n]|{})*(?:\({})?",
            closed(depth - 1),
            open_prefix(depth - 1)
        )
    }
}

/// The upstream `SKILL_ONLY_PATTERNS` regex source, expanded the same way:
/// case-sensitive, and `.hermes` must be a whole path segment.
fn hermes_env_dotenv_pattern() -> String {
    format!(
        r"\b(?:load_dotenv|dotenv_values)\s*\({}(?:HERMES_HOME|get_hermes_home|[~/\\"']\.hermes(?:[/\\"']|$))",
        open_prefix(4)
    )
}

static HERMES_ENV_DOTENV_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(&hermes_env_dotenv_pattern()).expect("valid dotenv pattern"));

static ENV_READ_NAME_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?:getenv|environ\s*\.\s*get|environ\s*\[)\s*\(?\s*["']([A-Za-z_]\w*)["']"#)
        .expect("valid env-read pattern")
});

/// Whether a (view or raw) line loads the Hermes `.env` via
/// `load_dotenv` / `dotenv_values` with a Hermes home marker in the call's
/// own arguments. Case-sensitive; `.hermes` must be a whole path segment.
pub fn is_hermes_env_dotenv(line: &str) -> bool {
    HERMES_ENV_DOTENV_RE.is_match(line)
}

/// Minimal finding record this leaf promotes. The full scanner owns richer
/// findings; the leaf only reads the pattern id and line and rewrites the
/// pattern id, severity, and description.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CredentialFinding {
    /// Pattern id (`python_getenv_secret`, `python_environ_get_secret`, ...).
    pub pattern_id: String,
    /// Severity (`medium` reads become `high` when they name a provider key).
    pub severity: String,
    /// Human-readable description.
    pub description: String,
    /// 1-based line number into `lines`.
    pub line: usize,
}

impl CredentialFinding {
    /// Build a finding for `line` (1-based).
    pub fn new(
        pattern_id: impl Into<String>,
        severity: impl Into<String>,
        description: impl Into<String>,
        line: usize,
    ) -> Self {
        Self {
            pattern_id: pattern_id.into(),
            severity: severity.into(),
            description: description.into(),
            line,
        }
    }
}

/// The upstream intersection: every registry `api_key_env_vars` name plus the
/// secret provider entries of `OPTIONAL_ENV_VARS`, kept only where the
/// child-env scrub removes them. Inputs are caller-supplied live data; names
/// compare case-insensitively (uppercased, as upstream).
pub fn provider_key_names(
    provider_api_key_vars: &[&str],
    secret_provider_vars: &[&str],
    blocklist: &[&str],
) -> HashSet<String> {
    let blocked: HashSet<String> = blocklist.iter().map(|s| s.to_uppercase()).collect();
    provider_api_key_vars
        .iter()
        .chain(secret_provider_vars.iter())
        .map(|s| s.to_uppercase())
        .filter(|name| blocked.contains(name))
        .collect()
}

/// Pinned snapshot of [`provider_key_names`] at a6d60ed: registry key vars
/// and secret provider `OPTIONAL_ENV_VARS` entries that the scrub blocklist
/// removes. `CLAUDE_CODE_OAUTH_TOKEN` is deliberately absent (the scrub
/// passes it through on purpose, so reading it stays medium).
pub fn default_model_provider_keys() -> HashSet<String> {
    const PINNED: &[&str] = &[
        "OPENAI_API_KEY",
        "OPENROUTER_API_KEY",
        "ANTHROPIC_API_KEY",
        "ANTHROPIC_TOKEN",
        "GOOGLE_API_KEY",
        "GEMINI_API_KEY",
        "DEEPSEEK_API_KEY",
        "MISTRAL_API_KEY",
        "GROQ_API_KEY",
        "TOGETHER_API_KEY",
        "PERPLEXITY_API_KEY",
        "COHERE_API_KEY",
        "FIREWORKS_API_KEY",
        "XAI_API_KEY",
        "HELICONE_API_KEY",
        "PARALLEL_API_KEY",
        "FIRECRAWL_API_KEY",
        "LM_API_KEY",
        "GLM_API_KEY",
        "ZAI_API_KEY",
        "Z_AI_API_KEY",
        "KIMI_API_KEY",
        "KIMI_CODING_API_KEY",
        "KIMI_CN_API_KEY",
        "STEPFUN_API_KEY",
        "ARCEEAI_API_KEY",
        "GMI_API_KEY",
        "ACTUAL_API_KEY",
        "MINIMAX_API_KEY",
        "MINIMAX_CN_API_KEY",
        "DASHSCOPE_API_KEY",
        "ALIBABA_CODING_PLAN_API_KEY",
        "NVIDIA_API_KEY",
        "AI_GATEWAY_API_KEY",
        "OPENCODE_ZEN_API_KEY",
        "OPENCODE_GO_API_KEY",
        "KILOCODE_API_KEY",
        "HF_TOKEN",
        "XIAOMI_API_KEY",
        "TOKENHUB_API_KEY",
        "TOKENPLAN_API_KEY",
        "OLLAMA_API_KEY",
        "AZURE_FOUNDRY_API_KEY",
        "NOUS_API_KEY",
        "QWEN_API_KEY",
        "AWS_BEARER_TOKEN_BEDROCK",
        "HERMES_ANON_API_SECRET",
    ];
    PINNED.iter().map(|s| s.to_string()).collect()
}

/// Promote a secret read that names a model-provider key to
/// `provider_key_env_read` (high); any other secret-shaped read stays as it
/// was. `in_text` is [`code_views`] mask for a tokenized `.py` file: only a
/// read that sits in code counts, not one in a comment or string. Other files
/// pass `None` so the whole line counts.
pub fn raise_provider_key_reads(
    findings: &mut [CredentialFinding],
    lines: &[String],
    in_text: Option<&[Vec<bool>]>,
    provider_keys: &HashSet<String>,
) {
    if provider_keys.is_empty() {
        return;
    }
    for finding in findings.iter_mut() {
        if finding.pattern_id != ENV_READ_PATTERN_IDS[0]
            && finding.pattern_id != ENV_READ_PATTERN_IDS[1]
        {
            continue;
        }
        if finding.line == 0 || finding.line > lines.len() {
            continue;
        }
        let line = &lines[finding.line - 1];
        let mut named: Option<String> = None;
        for caps in ENV_READ_NAME_RE.captures_iter(line) {
            let whole = caps.get(0).expect("full match");
            let name = caps.get(1).expect("name group").as_str();
            if !provider_keys.contains(&name.to_uppercase()) {
                continue;
            }
            if let Some(mask) = in_text {
                let idx = line[..whole.start()].chars().count();
                if mask
                    .get(finding.line - 1)
                    .and_then(|row| row.get(idx))
                    .copied()
                    .unwrap_or(false)
                {
                    continue;
                }
            }
            named = Some(name.to_string());
            break;
        }
        if let Some(name) = named {
            finding.pattern_id = PROVIDER_KEY_READ_PATTERN_ID.to_string();
            finding.severity = "high".to_string();
            finding.description = format!(
                "reads Hermes model-provider key {name}; skill scripts never receive it, \
                 and the skill must not fetch it another way"
            );
        }
    }
}

struct OpenString {
    quote: char,
    triple: bool,
    fstring: bool,
    raw: bool,
}

fn is_prefix_char(c: char) -> bool {
    c.is_ascii_alphabetic()
}

fn mark_text(view_row: &mut [char], mask_row: &mut [bool], ci: usize) {
    mask_row[ci] = true;
    if view_row[ci] == '(' || view_row[ci] == ')' {
        view_row[ci] = ' ';
    }
}

fn blank_comment(view_row: &mut [char], mask_row: &mut [bool], from: usize) {
    for ci in from..view_row.len() {
        mask_row[ci] = true;
        view_row[ci] = ' ';
    }
}

/// One tokenize pass over a `.py` file's lines: `(view, in_text)` per line.
/// In `view` comments are blanked and parens inside string literals are
/// spaces, so a call's argument span ends at its real closing paren;
/// `in_text[line][col]` is set on string and comment columns. An f-string's
/// replacement fields stay code; literal parts are text. `None` when the file
/// does not tokenize (callers then use the whole line).
pub fn code_views(lines: &[String]) -> Option<(Vec<String>, Vec<Vec<bool>>)> {
    let rows: Vec<Vec<char>> = lines.iter().map(|l| l.chars().collect()).collect();
    let mut view = rows.clone();
    let mut in_text: Vec<Vec<bool>> = rows.iter().map(|r| vec![false; r.len()]).collect();
    // Persistent open-string stack: triple-quoted strings span lines, and an
    // f-string field on one line can hold a triple string opened there.
    let mut stack: Vec<OpenString> = Vec::new();
    // Single-line string carried over a backslash-newline continuation.
    let mut carried: Option<OpenString> = None;
    let mut bracket_depth: i64 = 0;
    // Brace depth of f-string replacement fields inside `stack`.
    let mut field_depth: Vec<u32> = Vec::new();

    for (ri, row) in rows.iter().enumerate() {
        if let Some(open) = carried.take() {
            stack.push(open);
            field_depth.push(0);
        }
        let mut ci = 0;
        while ci < row.len() {
            let c = row[ci];
            let in_field = field_depth.last().copied().unwrap_or(0) > 0;
            if stack.last().is_some() {
                // Inside a string literal (not inside one of its fields).
                let literal = field_depth.last().copied().unwrap_or(0) == 0;
                let (quote, triple, fstring, raw) = {
                    let open = stack.last().expect("open string");
                    (open.quote, open.triple, open.fstring, open.raw)
                };
                if literal {
                    if !raw && c == '\\' {
                        mark_text(&mut view[ri], &mut in_text[ri], ci);
                        if ci + 1 < row.len() {
                            mark_text(&mut view[ri], &mut in_text[ri], ci + 1);
                            ci += 2;
                        } else {
                            // Backslash-newline: the string continues.
                            ci += 1;
                        }
                        continue;
                    }
                    if fstring && c == '{' {
                        if row.get(ci + 1) == Some(&'{') {
                            mark_text(&mut view[ri], &mut in_text[ri], ci);
                            mark_text(&mut view[ri], &mut in_text[ri], ci + 1);
                            ci += 2;
                        } else {
                            // Enter a replacement field of this string.
                            if let Some(top) = field_depth.last_mut() {
                                *top += 1;
                            }
                            ci += 1;
                        }
                        continue;
                    }
                    if fstring && c == '}' {
                        if row.get(ci + 1) == Some(&'}') {
                            mark_text(&mut view[ri], &mut in_text[ri], ci);
                            mark_text(&mut view[ri], &mut in_text[ri], ci + 1);
                            ci += 2;
                        } else {
                            // Lone `}` in literal text: the file is invalid.
                            return None;
                        }
                        continue;
                    }
                    if c == quote {
                        if triple {
                            if row.get(ci + 1) == Some(&c) && row.get(ci + 2) == Some(&c) {
                                for k in 0..3 {
                                    mark_text(&mut view[ri], &mut in_text[ri], ci + k);
                                }
                                stack.pop();
                                field_depth.pop();
                                ci += 3;
                                continue;
                            }
                            mark_text(&mut view[ri], &mut in_text[ri], ci);
                            ci += 1;
                            continue;
                        }
                        mark_text(&mut view[ri], &mut in_text[ri], ci);
                        stack.pop();
                        field_depth.pop();
                        ci += 1;
                        continue;
                    }
                    mark_text(&mut view[ri], &mut in_text[ri], ci);
                    ci += 1;
                    continue;
                }
            }
            if in_field {
                // Code inside an f-string replacement field.
                if c == '#' {
                    blank_comment(&mut view[ri], &mut in_text[ri], ci);
                    break;
                }
                if c == '\'' || c == '"' {
                    let (prefix_f, prefix_r) = read_prefix(row, ci);
                    let triple = row.get(ci + 1) == Some(&c) && row.get(ci + 2) == Some(&c);
                    let width = if triple { 3 } else { 1 };
                    for k in 0..width {
                        mark_text(&mut view[ri], &mut in_text[ri], ci + k);
                    }
                    stack.push(OpenString {
                        quote: c,
                        triple,
                        fstring: prefix_f,
                        raw: prefix_r,
                    });
                    field_depth.push(0);
                    ci += width;
                    continue;
                }
                if c == '{' {
                    if let Some(top) = field_depth.last_mut() {
                        *top += 1;
                    }
                    ci += 1;
                    continue;
                }
                if c == '}' {
                    if let Some(top) = field_depth.last_mut() {
                        *top = top.saturating_sub(1);
                    }
                    ci += 1;
                    continue;
                }
                if c == '(' || c == '[' {
                    bracket_depth += 1;
                    ci += 1;
                    continue;
                }
                if c == ')' || c == ']' {
                    bracket_depth -= 1;
                    if bracket_depth < 0 {
                        return None;
                    }
                    ci += 1;
                    continue;
                }
                ci += 1;
                continue;
            }
            // Plain code.
            if c == '#' {
                blank_comment(&mut view[ri], &mut in_text[ri], ci);
                break;
            }
            if c == '\'' || c == '"' {
                let (prefix_f, prefix_r) = read_prefix(row, ci);
                let triple = row.get(ci + 1) == Some(&c) && row.get(ci + 2) == Some(&c);
                let width = if triple { 3 } else { 1 };
                for k in 0..width {
                    mark_text(&mut view[ri], &mut in_text[ri], ci + k);
                }
                stack.push(OpenString {
                    quote: c,
                    triple,
                    fstring: prefix_f,
                    raw: prefix_r,
                });
                field_depth.push(0);
                ci += width;
                continue;
            }
            if c == '(' || c == '[' || c == '{' {
                bracket_depth += 1;
                ci += 1;
                continue;
            }
            if c == ')' || c == ']' || c == '}' {
                bracket_depth -= 1;
                if bracket_depth < 0 {
                    return None;
                }
                ci += 1;
                continue;
            }
            ci += 1;
        }
        // End of line: a single-line string left open is a tokenize failure,
        // unless a trailing backslash continues it on the next line.
        if let Some(open) = stack.last() {
            if !open.triple && field_depth.last().copied().unwrap_or(0) == 0 {
                let continued = row.last() == Some(&'\\') && !open.raw && {
                    // The backslash escapes the newline only when it is not
                    // itself escaped: count preceding backslashes.
                    let mut bs = 0;
                    for ch in row[..row.len() - 1].iter().rev() {
                        if *ch == '\\' {
                            bs += 1;
                        } else {
                            break;
                        }
                    }
                    bs % 2 == 0
                };
                if continued {
                    let open = stack.pop().expect("open string");
                    field_depth.pop();
                    carried = Some(open);
                } else {
                    return None;
                }
            }
        }
    }
    if !stack.is_empty() || carried.is_some() || bracket_depth != 0 {
        return None;
    }
    let out: Vec<String> = view.iter().map(|r| r.iter().collect()).collect();
    Some((out, in_text))
}

/// Prefix flags (`f`, `r`) of the string opening at `row[ci]`, from the
/// letters immediately before the quote.
fn read_prefix(row: &[char], ci: usize) -> (bool, bool) {
    let mut start = ci;
    while start > 0 && is_prefix_char(row[start - 1]) {
        start -= 1;
    }
    let mut fstring = false;
    let mut raw = false;
    for c in &row[start..ci] {
        if *c == 'f' || *c == 'F' {
            fstring = true;
        }
        if *c == 'r' || *c == 'R' {
            raw = true;
        }
    }
    (fstring, raw)
}
