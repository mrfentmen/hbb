//! Regenerate `apps/shared/src/slash-exec-verdicts.json`, ported from
//! `scripts/dump_slash_exec_verdicts.py` @ a6d60ed (50 LOC).
//!
//! For every registry command name and alias, whether the shared gateway's
//! `slash.exec` runs the bare command for a local session. The client tests
//! (ui-tui, apps/desktop) read the committed dump as the owner's truth: a
//! command a client offers and forwards to `slash.exec` must be one the owner
//! runs. It is the same value `commands.catalog` serves as `slash_exec`.
//! `tests/hermes_cli/test_slash_exec_verdicts.py` fails until the committed
//! copy matches; `--check` writes nothing and exits 1 on drift.
//!
//! PORT SEAMS (documented divergences):
//! - Upstream reads `COMMAND_REGISTRY` and `command_verdict` live from the
//!   Python tree. This crate carries the verdict tables (the `_READ` /
//!   `_CONTROL` / `_HANDLER_CONTROLS` / `_PROMPT` / `_SETTING` /
//!   `_APPROVAL` / `_INFO_READS` / `_OWNER_COMMANDS` frozensets plus the
//!   `_REFUSED` / `_READ_ARGUMENTS` / `_CONTROL_ARGUMENTS` forms from
//!   `gateway/session_commands.py`) and takes the registry as an explicit
//!   `&[SlashCommand]` parameter, so the dump is computable without Python.
//! - Upstream `command_verdict` raises `AuthorityRefusal('invalid_params')`
//!   on an unclosed quote (shlex split of `/cron` / `/kanban` args). Here
//!   that surfaces as `Err(VerdictError::InvalidParams)`; the dump path
//!   uses the bare form (`arg == ""`), which never splits, so it stays
//!   infallible like upstream `verdicts()`.
//! - `render` uses `serde_json` with `BTreeMap` key ordering, matching
//!   upstream `json.dumps(..., indent=2, sort_keys=True) + "\n"`.

use std::collections::BTreeMap;
use std::fmt;

use serde_json::to_string_pretty;

/// Repo-relative output path of the committed dump.
pub const OUT_REL: &str = "apps/shared/src/slash-exec-verdicts.json";

/// Stderr hint printed by `--check` on drift (mirrors the script).
pub const STALE_HINT: &str =
    "apps/shared/src/slash-exec-verdicts.json is stale — run scripts/dump_slash_exec_verdicts.py";

/// Usage line for non-`--check` arguments (mirrors the script).
pub const USAGE: &str = "usage: dump_slash_exec_verdicts.py [--check]";

/// Minimal registry entry: canonical name plus aliases (mirrors the
/// `CommandDef.name` / `CommandDef.aliases` fields the script iterates).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SlashCommand {
    pub name: String,
    pub aliases: Vec<String>,
}

impl SlashCommand {
    pub fn new(name: impl Into<String>, aliases: &[&str]) -> Self {
        Self {
            name: name.into(),
            aliases: aliases.iter().map(|a| a.to_string()).collect(),
        }
    }
}

/// Owner verdict for a canonical registry command on a local session:
/// `read` / `control` / `refused` (mirrors `command_verdict`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Read,
    Control,
    Refused,
}

impl Verdict {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::Control => "control",
            Self::Refused => "refused",
        }
    }

    /// The `slash_exec` flag the dump records: every non-refused verdict runs.
    pub fn runs_bare(self) -> bool {
        self != Self::Refused
    }
}

/// Shlex failure on `/cron` / `/kanban` args (mirrors `AuthorityRefusal`
/// with `invalid_params` from `_split`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerdictError {
    pub detail: String,
}

impl fmt::Display for VerdictError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "invalid_params: {}", self.detail)
    }
}

impl std::error::Error for VerdictError {}

// --- verdict tables (gateway/session_commands.py, verbatim membership) ---

const READ_COMMANDS: &[&str] = &[
    "help",
    "status",
    "context",
    "version",
    "whoami",
    "usage",
    "insights",
    "profile",
    "diff",
    "memory",
    "kanban",
    "billing",
    "suggestions",
    "bundles",
    "skills",
];
const CONTROL_COMMANDS: &[&str] = &["title"];
const HANDLER_CONTROLS: &[&str] = &[
    "goal",
    "loop",
    "review",
    "refine",
    "debug",
    "curator",
    "login",
    "autoprune",
    "pause",
];
const PROMPT_COMMANDS: &[&str] = &["plan", "learn", "init", "moa", "blueprint"];
const SETTING_COMMANDS: &[&str] = &[
    "reasoning",
    "voice",
    "approvals",
    "footer",
    "busy",
    "verbose",
    "yolo",
    "fast",
    "personality",
];
const APPROVAL_COMMANDS: &[&str] = &["approve", "deny"];
const INFO_READS: &[&str] = &["toolsets", "platforms"];
const OWNER_COMMANDS: &[&str] = &["cron"];
const KANBAN_READS: &[&str] = &[
    "",
    "help",
    "--help",
    "-h",
    "?",
    "list",
    "ls",
    "show",
    "stats",
    "assignees",
    "context",
    "runs",
    "log",
    "diagnostics",
    "diag",
];

fn contains(table: &[&str], name: &str) -> bool {
    table.iter().any(|entry| *entry == name)
}

/// First whitespace-separated word, lowercased (mirrors `_first_word`: a
/// quote later in the line belongs to the argument).
fn first_word(arg: &str) -> String {
    arg.split_whitespace()
        .next()
        .unwrap_or("")
        .to_ascii_lowercase()
}

/// Minimal `shlex.split` for verdict args: whitespace splitting with single-
/// and double-quote grouping; unclosed quotes error like Python's shlex.
fn shlex_split(arg: &str) -> Result<Vec<String>, VerdictError> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut in_token = false;
    let mut quote: Option<char> = None;
    let mut chars = arg.chars().peekable();
    while let Some(ch) = chars.next() {
        match quote {
            Some(q) => {
                if ch == q {
                    quote = None;
                } else {
                    current.push(ch);
                }
            }
            None => match ch {
                '\'' | '"' => {
                    quote = Some(ch);
                    in_token = true;
                }
                c if c.is_whitespace() => {
                    if in_token {
                        tokens.push(std::mem::take(&mut current));
                        in_token = false;
                    }
                }
                _ => {
                    current.push(ch);
                    in_token = true;
                }
            },
        }
    }
    if quote.is_some() {
        return Err(VerdictError {
            detail: "No closing quotation".to_string(),
        });
    }
    if in_token {
        tokens.push(current);
    }
    Ok(tokens)
}

/// `/kanban` verb as its handler parses it (mirrors `_first_token`: skips
/// `--board <name>` / `--board=<name>` forms).
fn kanban_verb(arg: &str) -> Result<String, VerdictError> {
    let tokens = shlex_split(arg)?;
    let mut iter = tokens.into_iter();
    while let Some(token) = iter.next() {
        if token == "--board" {
            iter.next();
        } else if !token.starts_with("--board=") {
            return Ok(token.to_ascii_lowercase());
        }
    }
    Ok(String::new())
}

/// `cron_read`: `'overview'` / `'list'` / `'list-all'` for the read forms of
/// the shlex-split `/cron` argument; `None` for a write (mirrors
/// `gateway/session_cron_commands.py::cron_read`).
fn cron_read(tokens: &[String]) -> Option<&'static str> {
    if tokens.is_empty() {
        return Some("overview");
    }
    if tokens[0].to_ascii_lowercase() == "list"
        && tokens[1..]
            .iter()
            .all(|t| t == "--all" || t == "-a")
    {
        return Some(if tokens.len() == 1 { "list" } else { "list-all" });
    }
    None
}

fn refused_by_arg(name: &str, arg: &str) -> bool {
    match name {
        "voice" => arg.trim().to_ascii_lowercase() == "tts",
        "platforms" => matches!(first_word(arg).as_str(), "pause" | "resume"),
        _ => false,
    }
}

fn read_by_arg(name: &str, arg: &str) -> Result<bool, VerdictError> {
    let ok = match name {
        "skills" => matches!(first_word(arg).as_str(), "" | "pending" | "diff"),
        "usage" => arg.trim().is_empty(),
        "memory" => matches!(first_word(arg).as_str(), "" | "pending"),
        "suggestions" => arg.trim().is_empty(),
        "kanban" => contains(KANBAN_READS, kanban_verb(arg)?.as_str()),
        _ => true,
    };
    Ok(ok)
}

fn control_by_arg(name: &str, arg: &str) -> bool {
    match name {
        "model" => first_word(arg) == "--runtime",
        "skills" | "memory" => matches!(
            first_word(arg).as_str(),
            "approve" | "apply" | "reject" | "deny" | "drop" | "approval" | "mode"
        ),
        _ => false,
    }
}

/// Owner verdict for a canonical command name and raw argument string.
/// `Err` only when arg shlex-splitting fails (unclosed quote), mirroring
/// upstream's `AuthorityRefusal('invalid_params')`.
pub fn command_verdict(name: &str, arg: &str) -> Result<Verdict, VerdictError> {
    if refused_by_arg(name, arg) {
        return Ok(Verdict::Refused);
    }
    if contains(OWNER_COMMANDS, name) {
        let tokens = if arg.trim().is_empty() {
            Vec::new()
        } else {
            shlex_split(arg)?
        };
        return Ok(if cron_read(&tokens).is_some() {
            // Bare `/cron` and `list` read; every other form is a control
            // that writes the store. (The connection-scoped write refusal is
            // enforced by the runner, not the dump.)
            Verdict::Read
        } else {
            Verdict::Control
        });
    }
    if contains(CONTROL_COMMANDS, name)
        || contains(HANDLER_CONTROLS, name)
        || contains(PROMPT_COMMANDS, name)
        || contains(SETTING_COMMANDS, name)
        || contains(APPROVAL_COMMANDS, name)
        || control_by_arg(name, arg)
    {
        return Ok(Verdict::Control);
    }
    if contains(INFO_READS, name) || (contains(READ_COMMANDS, name) && read_by_arg(name, arg)?) {
        return Ok(Verdict::Read);
    }
    Ok(Verdict::Refused)
}

/// Verdict for the bare command the dump records (`arg == ""`; infallible
/// like upstream, whose `verdicts()` passes no arg).
pub fn bare_verdict(name: &str) -> Verdict {
    // Empty args never shlex-split, so this cannot fail.
    command_verdict(name, "").unwrap_or(Verdict::Refused)
}

/// For every registry command and alias: whether slash.exec runs the bare
/// command for a local session (mirrors `verdicts()`; keys are `/`-prefixed).
pub fn verdicts(commands: &[SlashCommand]) -> BTreeMap<String, bool> {
    let mut out = BTreeMap::new();
    for cmd in commands {
        let runs = bare_verdict(&cmd.name).runs_bare();
        out.insert(format!("/{}", cmd.name), runs);
        for alias in &cmd.aliases {
            out.insert(format!("/{alias}"), runs);
        }
    }
    out
}

/// Sorted, two-space-indented JSON dump with trailing newline (mirrors
/// `json.dumps(verdicts(), indent=2, sort_keys=True) + "\n"`).
pub fn render(commands: &[SlashCommand]) -> String {
    format!("{}\n", to_string_pretty(&verdicts(commands)).unwrap_or_else(|_| "{}".to_string()))
}

/// `--check` comparison: true when the committed text already matches.
pub fn check(committed: &str, commands: &[SlashCommand]) -> bool {
    committed == render(commands)
}

/// CLI arg routing (mirrors `main(argv)`): `Ok(true)` means the caller
/// should write `rendered` to [`OUT_REL`], `Ok(false)` means already
/// current under `--check`, `Err(code)` carries the process exit (`1`
/// drift — caller prints [`STALE_HINT`]; `2` usage error — caller prints
/// [`USAGE`)).
pub fn route_argv(argv: &[&str], committed: Option<&str>, rendered: &str) -> Result<bool, i32> {
    match argv {
        ["--check"] => {
            if committed.unwrap_or("") == rendered {
                Ok(false)
            } else {
                Err(1)
            }
        }
        [] => Ok(true),
        _ => Err(2),
    }
}
