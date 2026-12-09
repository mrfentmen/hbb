//! Headless slash commands for ACP sessions (`/help`, `/model`,
//! `/compress`, ...).
//!
//! PARITY: `acp_adapter/commands.py` @ a6d60ed (whole module);
//! compress-arg parsing from `hermes_cli/partial_compress.py` +
//! `agent/conversation_compression_manual.py` rendering.
//!
//! The host operations upstream reaches through the agent/session
//! objects (`_switch_model`, tool definitions, `compress_now`,
//! version info, token estimation, session save) are injected
//! [`CommandDeps`] seams — this module owns the registry, the
//! mid-turn guard, parsing, and every reply text. Nothing is faked:
//! a missing seam yields the same refusal upstream produced when the
//! capability was absent.

use std::collections::HashMap;

use serde_json::Value;

/// One advertised command (`AvailableCommand`): name, advertised
/// description, optional unstructured input hint.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AvailableCommand {
    pub name: String,
    pub description: String,
    pub input_hint: Option<String>,
}

/// Registry entry: (help text, advertised description, input hint).
///
/// PARITY: `SlashCommandsMixin._COMMANDS` (insertion order kept —
/// `/help` and the advertised list both iterate it).
pub const COMMANDS: &[(&str, &str, &str, Option<&str>)] = &[
    ("help", "Show available commands", "List available commands", None),
    (
        "model",
        "Show or change current model",
        "Show current model and provider, or switch models",
        Some("model name to switch to"),
    ),
    ("tools", "List available tools", "List available tools with descriptions", None),
    (
        "context",
        "Show conversation context info",
        "Show conversation message counts by role",
        None,
    ),
    ("reset", "Clear conversation history", "Clear conversation history", None),
    ("compress", "Compress conversation context", "Compress conversation context", None),
    (
        "steer",
        "Inject guidance into the currently running agent turn",
        "Inject guidance into the currently running agent turn",
        Some("guidance for the active turn"),
    ),
    (
        "queue",
        "Queue a prompt to run after the current turn finishes",
        "Queue a prompt to run after the current turn finishes",
        Some("prompt to run next"),
    ),
    ("version", "Show Hermes version", "Show Hermes version", None),
];

/// Commands that mutate shared turn state must not run beside a live
/// turn or beside each other.
///
/// PARITY: `_MID_TURN_BLOCKED_COMMANDS`.
pub const MID_TURN_BLOCKED_COMMANDS: &[&str] = &["reset", "compress", "model"];

fn command_entry(name: &str) -> Option<&'static (&'static str, &'static str, &'static str, Option<&'static str>)> {
    COMMANDS.iter().find(|(n, ..)| *n == name)
}

/// The advertised command list (`_available_commands`): advertised
/// description, `UnstructuredCommandInput(hint)` only when a hint
/// exists.
pub fn available_commands() -> Vec<AvailableCommand> {
    COMMANDS
        .iter()
        .map(|(name, _, desc, hint)| AvailableCommand {
            name: name.to_string(),
            description: desc.to_string(),
            input_hint: hint.map(str::to_string),
        })
        .collect()
}

/// The `available_commands_update` wire payload (`_send_available_commands_update`):
/// `sessionUpdate: "available_commands_update"` + `availableCommands`
/// (each `input: {hint}` only when present). The send itself is the
/// caller's transport; upstream sends nothing when no conn is open —
/// see [`available_commands_update_or_none`].
pub fn available_commands_update() -> Value {
    let cmds: Vec<Value> = available_commands()
        .iter()
        .map(|c| {
            let mut obj = serde_json::Map::new();
            obj.insert("name".into(), Value::String(c.name.clone()));
            obj.insert("description".into(), Value::String(c.description.clone()));
            if let Some(hint) = &c.input_hint {
                obj.insert("input".into(), serde_json::json!({"hint": hint}));
            }
            Value::Object(obj)
        })
        .collect();
    serde_json::json!({
        "sessionUpdate": "available_commands_update",
        "availableCommands": cmds,
    })
}

/// `None` when no connection is open, else the update payload.
pub fn available_commands_update_or_none(conn_open: bool) -> Option<Value> {
    conn_open.then(available_commands_update)
}

/// Read-only per-session state the handlers consult. Mirrors the
/// `SessionState` fields `commands.py` touches; the live session
/// types stay with the server lane.
#[derive(Debug, Clone, Default)]
pub struct SessionView {
    pub session_id: String,
    pub model: Option<String>,
    pub history: Vec<Value>,
    pub queued_prompts: Vec<String>,
    pub is_running: bool,
    pub command_op: bool,
}

/// Agent facts the handlers read through `getattr` upstream.
#[derive(Debug, Clone, Default)]
pub struct AgentView {
    pub model: Option<String>,
    pub provider: Option<String>,
    pub has_compress_context: bool,
    pub compression_enabled: bool,
    pub context_length: i64,
    pub threshold_tokens: i64,
}

/// Host operations behind injected seams. A `None` seam reproduces
/// upstream's absent-capability behaviour where one exists.
#[derive(Default)]
pub struct CommandDeps<'a> {
    /// `_switch_model(state, args) -> (current_provider, target_provider, new_model)`.
    pub switch_model: Option<&'a dyn Fn(&str) -> Result<(Option<String>, Option<String>, String), String>>,
    /// Tool listing: `(name, description)` pairs, already expanded/memory-injected.
    pub list_tools: Option<&'a dyn Fn() -> Result<Vec<(String, String)>, String>>,
    /// `agent.steer(text) -> bool` (only consulted while a turn runs).
    pub steer: Option<&'a dyn Fn(&str) -> Result<bool, String>>,
    /// `agent.reset_session_state()`; `Err` = raised.
    pub reset_agent_state: Option<&'a dyn Fn() -> Result<(), String>>,
    /// Persist the session (`session_manager.save_session`); called in
    /// a `finally` on reset/compress-success upstream.
    pub save_session: Option<&'a dyn Fn(&str)>,
    /// `estimate_request_tokens_rough(history, system_prompt, tools)`;
    /// `Err` = upstream estimate failure (logged, counted as 0).
    pub estimate_tokens: Option<&'a dyn Fn(&[Value]) -> Result<i64, String>>,
    /// `get_version_info().derived_version`.
    pub version: Option<&'a dyn Fn() -> String>,
    /// `compress_now(...)` core: returns the outcome to render/install.
    pub compress_now: Option<&'a dyn Fn(CompressRequest) -> Result<CompressOutcome, String>>,
    /// Sink for the `record_slash_command(command=..., surface="acp")` metric.
    pub record_slash_command: Option<&'a dyn Fn(&str)>,
}

/// `_queue_prompt`: append under the runtime lock; returns new depth.
pub fn queue_prompt(state: &mut SessionView, text: impl Into<String>) -> usize {
    state.queued_prompts.push(text.into());
    state.queued_prompts.len()
}

/// Split dispatch text like upstream: first token, `lstrip("/")`,
/// lowercased; the rest stripped as args. `None` command = no token
/// at all (upstream would index-error; callers only pass prompt text
/// that starts with `/`).
pub fn split_slash(text: &str) -> Option<(String, String)> {
    let mut parts = text.splitn(2, |c: char| c.is_whitespace());
    let first = parts.next()?;
    let cmd = first.trim_start_matches('/').to_lowercase();
    let args = parts.next().unwrap_or("").trim().to_string();
    Some((cmd, args))
}

/// Mid-turn refusal text (`_handle_slash_command`).
pub fn busy_text(cmd: &str) -> String {
    format!(
        "⏳ Session is busy; /{cmd} only works while the session is idle. \
         Wait for the current response or cancel first."
    )
}

/// Dispatch a slash command; `None` for unknown ones so they fall
/// through to the LLM (`_handle_slash_command`).
///
/// On return the caller owns the replies; `state.command_op` is
/// cleared for mutating commands exactly as upstream's `finally`.
/// Handler errors render as `Error executing /<cmd>: <err>`.
pub fn handle_slash_command(
    text: &str,
    state: &mut SessionView,
    agent: &AgentView,
    deps: &CommandDeps<'_>,
) -> Option<String> {
    let (cmd, args) = split_slash(text)?;
    if command_entry(&cmd).is_none() {
        return None;
    }
    if let Some(record) = deps.record_slash_command {
        record(&cmd);
    }
    let mutating = MID_TURN_BLOCKED_COMMANDS.contains(&cmd.as_str());
    if mutating {
        if state.is_running || state.command_op {
            return Some(busy_text(&cmd));
        }
        state.command_op = true;
    }
    let result = dispatch_known(
        &cmd,
        &args,
        state,
        agent,
        deps,
    );
    if mutating {
        state.command_op = false;
    }
    Some(match result {
        Ok(reply) => reply,
        Err(e) => format!("Error executing /{cmd}: {e}"),
    })
}

fn dispatch_known(
    cmd: &str,
    args: &str,
    state: &mut SessionView,
    agent: &AgentView,
    deps: &CommandDeps<'_>,
) -> Result<String, String> {
    match cmd {
        "help" => Ok(cmd_help()),
        "model" => cmd_model(args, state, agent, deps),
        "tools" => Ok(cmd_tools(deps)),
        "context" => Ok(cmd_context(state, agent, deps)),
        "reset" => Ok(cmd_reset(state, deps)),
        "compress" => Ok(cmd_compress(args, state, agent, deps)),
        "steer" => Ok(cmd_steer(args, state, deps)),
        "queue" => Ok(cmd_queue(args, state)),
        "version" => Ok(cmd_version(deps)),
        _ => unreachable!("registry checked by caller"),
    }
}

/// `_cmd_help`: `  /<name padded to 10>  <help>` rows.
pub fn cmd_help() -> String {
    let mut lines = vec!["Available commands:".to_string(), String::new()];
    for (name, help, _, _) in COMMANDS {
        lines.push(format!("  /{name:<10}  {help}"));
    }
    lines.push(String::new());
    lines.push("Unrecognized /commands are sent to the model as normal messages.".to_string());
    lines.join("\n")
}

fn or_auto(v: &Option<String>) -> String {
    v.clone().filter(|s| !s.is_empty()).unwrap_or_else(|| "auto".to_string())
}

/// `_cmd_model` (read path pure; switch behind the seam).
pub fn cmd_model(args: &str, state: &SessionView, agent: &AgentView, deps: &CommandDeps<'_>) -> Result<String, String> {
    if args.is_empty() {
        let model = state
            .model
            .clone()
            .filter(|s| !s.is_empty())
            .or_else(|| agent.model.clone())
            .unwrap_or_else(|| "unknown".to_string());
        return Ok(format!("Current model: {model}\nProvider: {}", or_auto(&agent.provider)));
    }
    let switch = deps.switch_model.ok_or_else(|| "model switching not available for this agent".to_string())?;
    let (current_provider, target_provider, new_model) = switch(args)?;
    let label = agent
        .provider
        .clone()
        .filter(|s| !s.is_empty())
        .or_else(|| target_provider.filter(|s| !s.is_empty()))
        .or_else(|| current_provider.filter(|s| !s.is_empty()))
        .unwrap_or_else(|| "openrouter".to_string());
    Ok(format!("Model switched to: {new_model}\nProvider: {label}"))
}

/// `_cmd_tools` rendering (listing behind the seam): 80-char trim
/// `desc[:77] + "..."`, `?`/empty name/description defaults.
pub fn render_tools(tools: &[(String, String)]) -> String {
    if tools.is_empty() {
        return "No tools available.".to_string();
    }
    let mut lines = vec![format!("Available tools ({}):", tools.len())];
    for (name, desc) in tools {
        let name = if name.is_empty() { "?" } else { name.as_str() };
        let desc = if desc.chars().count() > 80 {
            let cut: String = desc.chars().take(77).collect();
            format!("{cut}...")
        } else {
            desc.clone()
        };
        lines.push(format!("  {name}: {desc}"));
    }
    lines.join("\n")
}

fn cmd_tools(deps: &CommandDeps<'_>) -> String {
    let Some(list) = deps.list_tools else {
        // Upstream: any failure listing renders this prefix; a missing
        // capability is that failure, never a fake empty success.
        return "Could not list tools: tool listing not available".to_string();
    };
    match list() {
        Ok(tools) => render_tools(&tools),
        Err(e) => format!("Could not list tools: {e}"),
    }
}

fn fmt_commas(n: i64) -> String {
    let sign = if n < 0 { "-" } else { "" };
    let digits = n.unsigned_abs().to_string();
    let mut out = String::new();
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    format!("{sign}{out}")
}

/// `_cmd_context`: role counts, model/provider, usage + compression
/// guidance. Token math mirrors upstream formatting exactly
/// (`f"{x:,}"` grouping, `:.1f` percent, `:.0f` threshold percent).
pub fn cmd_context(state: &SessionView, agent: &AgentView, deps: &CommandDeps<'_>) -> String {
    let n = state.history.len();
    let mut roles: HashMap<String, usize> = HashMap::new();
    for msg in &state.history {
        let role = msg
            .get("role")
            .and_then(|v| v.as_str())
            .unwrap_or("unknown")
            .to_string();
        *roles.entry(role).or_default() += 1;
    }
    let model = state
        .model
        .clone()
        .filter(|s| !s.is_empty())
        .or_else(|| agent.model.clone())
        .unwrap_or_default();
    let provider = or_auto(&agent.provider);
    let context_length = agent.context_length;
    let mut threshold_tokens = agent.threshold_tokens;
    let approx_tokens = deps
        .estimate_tokens
        .and_then(|f| f(&state.history).ok())
        .unwrap_or(0);

    if threshold_tokens <= 0 && context_length > 0 {
        threshold_tokens = (context_length as f64 * 0.80) as i64;
    }

    let mut lines: Vec<String> = vec![
        if n > 0 {
            format!("Conversation: {n} messages")
        } else {
            "Conversation is empty (no messages yet).".to_string()
        },
        format!(
            "  user: {}, assistant: {}, tool: {}, system: {}",
            roles.get("user").copied().unwrap_or(0),
            roles.get("assistant").copied().unwrap_or(0),
            roles.get("tool").copied().unwrap_or(0),
            roles.get("system").copied().unwrap_or(0),
        ),
    ];
    if !model.is_empty() {
        lines.push(format!("Model: {model}"));
    }
    lines.push(format!("Provider: {provider}"));

    if approx_tokens > 0 && context_length > 0 {
        let pct = approx_tokens as f64 / context_length as f64 * 100.0;
        lines.push(format!(
            "Context usage: ~{} / {} tokens ({pct:.1}%)",
            fmt_commas(approx_tokens),
            fmt_commas(context_length)
        ));
    } else if approx_tokens > 0 {
        lines.push(format!("Context usage: ~{} tokens", fmt_commas(approx_tokens)));
    }

    if threshold_tokens > 0 && approx_tokens > 0 {
        let threshold_pct = if context_length > 0 {
            threshold_tokens as f64 / context_length as f64 * 100.0
        } else {
            0.0
        };
        let pct_note = if threshold_pct != 0.0 {
            format!(", {threshold_pct:.0}%")
        } else {
            String::new()
        };
        if approx_tokens >= threshold_tokens {
            lines.push(format!(
                "Compression: due now (threshold ~{}{pct_note}). Run /compress.",
                fmt_commas(threshold_tokens)
            ));
        } else {
            let remaining = (threshold_tokens - approx_tokens).max(0);
            lines.push(format!(
                "Compression: ~{} tokens until threshold (~{}{pct_note}).",
                fmt_commas(remaining),
                fmt_commas(threshold_tokens)
            ));
        }
    } else if threshold_tokens > 0 {
        lines.push(format!(
            "Compression threshold: ~{} tokens",
            fmt_commas(threshold_tokens)
        ));
    }

    lines.push(
        if !agent.compression_enabled {
            "Auto-compaction is disabled (compression.enabled: false); /compress still compresses manually."
        } else {
            "Tip: run /compress to compress manually before the threshold."
        }
        .to_string(),
    );
    lines.join("\n")
}

/// `_cmd_reset`: clear history, reset agent state, always save
/// (finally), failure wording preserved. Save runs even on reset
/// failure — upstream's `finally`.
pub fn cmd_reset(state: &mut SessionView, deps: &CommandDeps<'_>) -> String {
    state.history.clear();
    let result = match deps.reset_agent_state {
        Some(reset) => reset(),
        None => Ok(()),
    };
    if let Some(save) = deps.save_session {
        save(&state.session_id);
    }
    match result {
        Ok(()) => "Conversation history cleared.".to_string(),
        Err(_) => "Conversation history cleared. Agent session state reset failed; see logs.".to_string(),
    }
}

/// `--aggressive` refusal (`AGGRESSIVE_UNSUPPORTED`).
pub const AGGRESSIVE_UNSUPPORTED: &str =
    "--aggressive is not supported; use '/compress here [N]' to keep only recent exchanges, \
     or /undo to drop turns.";

/// Parsed `/compress` args (`parse_compress_args` composed of
/// `extract_compress_flags` + `parse_partial_compress_args`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompressRequest {
    pub preview: bool,
    pub aggressive: bool,
    pub partial: bool,
    pub keep_last: i64,
    pub focus_topic: Option<String>,
}

impl Default for CompressRequest {
    fn default() -> Self {
        Self { preview: false, aggressive: false, partial: false, keep_last: DEFAULT_KEEP_LAST, focus_topic: None }
    }
}

/// `DEFAULT_KEEP_LAST` (`partial_compress.py`).
pub const DEFAULT_KEEP_LAST: i64 = 2;
/// `MAX_KEEP_LAST` (`partial_compress.py`).
pub const MAX_KEEP_LAST: i64 = 100;

/// `_coerce_keep`: parse, clamp [1, 100], garbage -> default.
pub fn coerce_keep(value: &str) -> i64 {
    match value.trim().parse::<i64>() {
        Ok(n) => n.clamp(1, MAX_KEEP_LAST),
        Err(_) => DEFAULT_KEEP_LAST,
    }
}

/// `parse_compress_args`.
pub fn parse_compress_args(raw_args: &str) -> CompressRequest {
    let mut preview = false;
    let mut aggressive = false;
    let mut kept: Vec<&str> = Vec::new();
    for tok in raw_args.split_whitespace() {
        match tok.to_lowercase().as_str() {
            "--preview" | "--dry-run" | "--dryrun" => preview = true,
            "--aggressive" => aggressive = true,
            _ => kept.push(tok),
        }
    }
    let rest = kept.join(" ");
    let (partial, keep_last, focus_topic) = parse_partial_compress_args(&rest);
    CompressRequest { preview, aggressive, partial, keep_last, focus_topic }
}

/// `parse_partial_compress_args`.
pub fn parse_partial_compress_args(raw_args: &str) -> (bool, i64, Option<String>) {
    let text = raw_args.trim();
    if text.is_empty() {
        return (false, DEFAULT_KEEP_LAST, None);
    }
    // Upstream: `lowered = lowered[len("up to "):]`; text sliced alike,
    // so the remaining string starts at "here".
    let (lowered, text) = if text.to_lowercase().starts_with("up to here") {
        let cut = "up to ".len();
        (text.to_lowercase()[cut..].to_string(), &text[cut..])
    } else {
        (text.to_lowercase(), text)
    };
    let tokens: Vec<&str> = lowered.split_whitespace().collect();
    let head = tokens.first().copied().unwrap_or("");
    if head == "here" {
        let keep = if tokens.len() >= 2 { coerce_keep(tokens[1]) } else { DEFAULT_KEEP_LAST };
        return (true, keep, None);
    }
    if head == "--keep" || head == "-k" {
        if tokens.len() >= 2 {
            return (true, coerce_keep(tokens[1]), None);
        }
    }
    if let Some(v) = head.strip_prefix("--keep=") {
        return (true, coerce_keep(v), None);
    }
    (false, DEFAULT_KEEP_LAST, (!text.trim().is_empty()).then(|| text.trim().to_string()))
}

/// Outcome of the shared manual-compression core (`CompressResult`,
/// trimmed to what `_cmd_compress` renders/installs).
#[derive(Debug, Clone, PartialEq)]
pub struct CompressOutcome {
    /// `"preview" | "compressed" | "lock_skipped" | "nothing_to_do"`.
    pub status: String,
    pub before_messages: Vec<Value>,
    pub after_messages: Vec<Value>,
    pub before_tokens: i64,
    pub after_tokens: i64,
    /// Preview report lines.
    pub lines: Vec<String>,
    /// Lock holder: `Some(holder)` only for a confirmed other holder.
    pub lock_holder: Option<String>,
    /// Summary payload (`headline`/`token_line`/`note`) when compressed.
    pub summary: Option<Value>,
}

/// `render_compress_result` (no prefix on this surface) +
/// `describe_compression_lock_skip`.
pub fn render_compress_result(result: &CompressOutcome) -> Vec<String> {
    match result.status.as_str() {
        "preview" => result.lines.clone(),
        "lock_skipped" => vec![describe_compression_lock_skip(result.lock_holder.as_deref())],
        "nothing_to_do" => vec!["Nothing to compress yet.".to_string()],
        _ => summary_lines(result.summary.as_ref()),
    }
}

fn summary_lines(summary: Option<&Value>) -> Vec<String> {
    let Some(summary) = summary else { return Vec::new() };
    ["headline", "token_line", "note"]
        .iter()
        .filter_map(|k| summary.get(*k).and_then(|v| v.as_str()).filter(|s| !s.is_empty()))
        .map(str::to_string)
        .collect()
}

/// `describe_compression_lock_skip`.
pub fn describe_compression_lock_skip(lock_holder: Option<&str>) -> String {
    match lock_holder {
        Some(holder) if !holder.trim().is_empty() => format!(
            "⏳ Compression already in progress for this session (holder: {holder}). \
             Please wait for it to finish."
        ),
        _ => "⏳ Compression skipped: could not acquire this session's compression lock. Another compression may \
              still be running, or the lock check failed — try again shortly."
            .to_string(),
    }
}

/// `_cmd_compress`: empty-history and no-compressor refusals first,
/// `--aggressive` refusal, then the injected core. On `compressed`
/// the new history is installed and the session saved; every other
/// status renders via `render_compress_result` and installs nothing.
pub fn cmd_compress(
    args: &str,
    state: &mut SessionView,
    agent: &AgentView,
    deps: &CommandDeps<'_>,
) -> String {
    if state.history.is_empty() {
        return "Nothing to compress — conversation is empty.".to_string();
    }
    if !agent.has_compress_context {
        return "Context compression not available for this agent.".to_string();
    }
    let request = parse_compress_args(args);
    if request.aggressive {
        return AGGRESSIVE_UNSUPPORTED.to_string();
    }
    let Some(compress) = deps.compress_now else {
        return "Context compression not available for this agent.".to_string();
    };
    let result = match compress(request) {
        Ok(r) => r,
        Err(e) => return format!("Compression failed: {e}"),
    };
    if result.status != "compressed" {
        return render_compress_result(&result).join("\n");
    }
    let before_count = result.before_messages.len();
    state.history = result.after_messages.clone();
    if let Some(save) = deps.save_session {
        save(&state.session_id);
    }
    format!(
        "Context compressed: {before_count} -> {} messages\n~{} -> ~{} tokens",
        state.history.len(),
        fmt_commas(result.before_tokens),
        fmt_commas(result.after_tokens)
    )
}

/// `_cmd_steer`: inject into the running turn when the agent steers,
/// else queue for the next turn. 80-char preview with `...`.
pub fn cmd_steer(args: &str, state: &mut SessionView, deps: &CommandDeps<'_>) -> String {
    let text = args.trim();
    if text.is_empty() {
        return "Usage: /steer <guidance>".to_string();
    }
    if state.is_running {
        if let Some(steer) = deps.steer {
            match steer(text) {
                Ok(true) => {
                    let preview: String = text.chars().take(80).collect();
                    let suffix = if text.chars().count() > 80 { "..." } else { "" };
                    return format!("⏩ Steer queued for the active turn: {preview}{suffix}");
                }
                Ok(false) => {}
                Err(e) => return format!("⚠️ Steer failed: {e}"),
            }
        }
    }
    format!("No active turn — queued for the next turn. ({} queued)", queue_prompt(state, text))
}

/// `_cmd_queue`.
pub fn cmd_queue(args: &str, state: &mut SessionView) -> String {
    let text = args.trim();
    if text.is_empty() {
        return "Usage: /queue <prompt>".to_string();
    }
    format!("Queued for the next turn. ({} queued)", queue_prompt(text.to_string()))
}

/// `_cmd_version` behind the seam (`get_version_info().derived_version`).
pub fn cmd_version(deps: &CommandDeps<'_>) -> String {
    match deps.version {
        Some(version) => format!("Hermes Agent v{}", version()),
        None => "Error executing /version: version info not available".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state() -> SessionView {
        SessionView {
            session_id: "s1".to_string(),
            model: None,
            history: vec![],
            queued_prompts: vec![],
            is_running: false,
            command_op: false,
        }
    }

    fn deps_default() -> CommandDeps<'static> {
        CommandDeps::default()
    }

    #[test]
    fn registry_matches_upstream_order_and_hints() {
        let available = available_commands();
        let names: Vec<&str> = available.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["help", "model", "tools", "context", "reset", "compress", "steer", "queue", "version"]);
        assert_eq!(available[1].input_hint.as_deref(), Some("model name to switch to"));
        assert_eq!(available[0].input_hint, None);
        assert_eq!(available[7].description, "Queue a prompt to run after the current turn finishes");
    }

    #[test]
    fn available_update_wire_shape() {
        let update = available_commands_update();
        assert_eq!(update["sessionUpdate"], "available_commands_update");
        let cmds = update["availableCommands"].as_array().unwrap();
        assert_eq!(cmds.len(), 9);
        assert_eq!(cmds[6]["input"]["hint"], "guidance for the active turn");
        assert!(cmds[0].get("input").is_none());
        assert!(available_commands_update_or_none(false).is_none());
        assert!(available_commands_update_or_none(true).is_some());
    }

    #[test]
    fn unknown_command_falls_through() {
        let mut st = state();
        assert_eq!(handle_slash_command("/frobnicate x", &mut st, &AgentView::default(), &deps_default()), None);
        assert_eq!(handle_slash_command("plain prompt", &mut st, &AgentView::default(), &deps_default()), None);
    }

    #[test]
    fn help_lists_every_command() {
        // PARITY: _cmd_help
        let text = cmd_help();
        assert!(text.starts_with("Available commands:\n\n"));
        assert!(text.contains("  /help        Show available commands"));
        assert!(text.contains("  /compress    Compress conversation context"));
        assert!(text.ends_with("Unrecognized /commands are sent to the model as normal messages."));
    }

    #[test]
    fn mutating_commands_refused_while_running() {
        // PARITY: test_acp_reset_rejected_while_turn_running /
        // test_acp_compress_rejected_while_turn_running
        for cmd in ["reset", "compress", "model"] {
            let mut st = state();
            st.is_running = true;
            st.history = vec![serde_json::json!({"role": "user", "content": "earlier"})];
            let reply = handle_slash_command(&format!("/{cmd}"), &mut st, &AgentView::default(), &deps_default()).unwrap();
            assert_eq!(reply, busy_text(cmd), "{cmd}");
            assert_eq!(st.history.len(), 1, "{cmd}");
            assert!(!st.command_op, "{cmd}");
        }
    }

    #[test]
    fn mutating_command_claims_and_releases_command_op() {
        // PARITY: test_acp_prompt_during_mutating_command_queues_then_runs
        // (flag half): a nested mutating dispatch is refused while held.
        let mut st = state();
        st.command_op = true;
        let reply = handle_slash_command("/reset", &mut st, &AgentView::default(), &deps_default()).unwrap();
        assert_eq!(reply, busy_text("reset"));
        st.command_op = false;
        let reply = handle_slash_command("/reset", &mut st, &AgentView::default(), &deps_default()).unwrap();
        assert_eq!(reply, "Conversation history cleared.");
        assert!(!st.command_op);
    }

    #[test]
    fn cmd_parsing_case_and_slashes() {
        let mut st = state();
        let reply = handle_slash_command("///QUEUE  next prompt ", &mut st, &AgentView::default(), &deps_default()).unwrap();
        assert_eq!(reply, "Queued for the next turn. (1 queued)");
        assert_eq!(st.queued_prompts, ["next prompt"]);
    }

    #[test]
    fn queue_and_steer_usage_and_queueing() {
        let mut st = state();
        assert_eq!(cmd_queue("", &mut st), "Usage: /queue <prompt>");
        assert_eq!(cmd_queue("  ", &mut st), "Usage: /queue <prompt>");
        assert_eq!(cmd_steer("", &mut st, &deps_default()), "Usage: /steer <guidance>");
        // Idle steer queues for the next turn.
        assert_eq!(
            cmd_steer("prefer the simpler fix", &mut st, &deps_default()),
            "No active turn — queued for the next turn. (1 queued)"
        );
        assert_eq!(st.queued_prompts.len(), 1);
    }

    #[test]
    fn steer_injects_into_running_turn() {
        // PARITY: test_acp_steer_slash_command_injects_into_running_agent
        let mut st = state();
        st.is_running = true;
        let seen: std::cell::RefCell<Vec<String>> = std::cell::RefCell::new(vec![]);
        let deps = CommandDeps {
            steer: Some(&|text: &str| {
                seen.borrow_mut().push(text.to_string());
                Ok(true)
            }),
            ..CommandDeps::default()
        };
        let long = "x".repeat(90);
        let reply = cmd_steer(&long, &mut st, &deps);
        assert!(reply.starts_with("⏩ Steer queued for the active turn: "));
        assert!(reply.ends_with("..."));
        assert_eq!(seen.borrow().len(), 1);
        let reply = cmd_steer("short", &mut st, &deps);
        assert_eq!(reply, "⏩ Steer queued for the active turn: short");
    }

    #[test]
    fn steer_failure_wording() {
        let mut st = state();
        st.is_running = true;
        let deps = CommandDeps {
            steer: Some(&|_text: &str| Err("nope".to_string())),
            ..CommandDeps::default()
        };
        assert_eq!(cmd_steer("go", &mut st, &deps), "⚠️ Steer failed: nope");
    }

    #[test]
    fn model_read_path_defaults() {
        let mut st = state();
        st.model = Some("state-model".to_string());
        let agent = AgentView { model: Some("agent-model".to_string()), ..Default::default() };
        assert_eq!(
            cmd_model("", &st, &agent, &deps_default()).unwrap(),
            "Current model: state-model\nProvider: auto"
        );
        let bare = AgentView::default();
        assert_eq!(
            cmd_model("", &state(), &bare, &deps_default()).unwrap(),
            "Current model: unknown\nProvider: auto"
        );
    }

    #[test]
    fn model_switch_provider_label_fallback_chain() {
        let deps = CommandDeps {
            switch_model: Some(&|_args: &str| Ok((Some("cur".to_string()), Some("tgt".to_string()), "m2".to_string()))),
            ..CommandDeps::default()
        };
        let agent = AgentView { provider: Some("live".to_string()), ..Default::default() };
        assert_eq!(cmd_model("m2", &state(), &agent, &deps).unwrap(), "Model switched to: m2\nProvider: live");
        let bare = AgentView::default();
        assert_eq!(cmd_model("m2", &state(), &bare, &deps).unwrap(), "Model switched to: m2\nProvider: tgt");
        let deps2 = CommandDeps {
            switch_model: Some(&|_args: &str| Ok((None, None, "m2".to_string()))),
            ..CommandDeps::default()
        };
        assert_eq!(cmd_model("m2", &state(), &bare, &deps2).unwrap(), "Model switched to: m2\nProvider: openrouter");
    }

    #[test]
    fn tools_rendering_trims_and_defaults() {
        assert_eq!(render_tools(&[]), "No tools available.");
        let long = "d".repeat(90);
        let rendered = render_tools(&[("".to_string(), long.clone()), ("read".to_string(), "Reads".to_string())]);
        let lines: Vec<&str> = rendered.lines().collect();
        assert_eq!(lines[0], "Available tools (2):");
        assert_eq!(lines[1], format!("  ?: {}...", "d".repeat(77)));
        assert_eq!(lines[2], "  read: Reads");
        let deps = CommandDeps::default();
        assert_eq!(cmd_tools(&deps), "Could not list tools: tool listing not available");
    }

    #[test]
    fn context_counts_roles_and_guidance() {
        let mut st = state();
        st.history = vec![
            serde_json::json!({"role": "user", "content": "a"}),
            serde_json::json!({"role": "assistant", "content": "b"}),
            serde_json::json!({"role": "user", "content": "c"}),
            serde_json::json!({"content": "no role"}),
        ];
        let agent = AgentView {
            model: Some("m".to_string()),
            provider: Some("p".to_string()),
            context_length: 1000,
            threshold_tokens: 0,
            ..Default::default()
        };
        let deps = CommandDeps {
            estimate_tokens: Some(&|_h: &[Value]| Ok(900)),
            ..CommandDeps::default()
        };
        let text = cmd_context(&st, &agent, &deps);
        assert!(text.contains("Conversation: 4 messages"));
        assert!(text.contains("  user: 2, assistant: 1, tool: 0, system: 0"));
        assert!(text.contains("Model: m"));
        assert!(text.contains("Context usage: ~900 / 1,000 tokens (90.0%)"));
        assert!(text.contains("Compression: due now (threshold ~800, 80%). Run /compress."));

        let agent2 = AgentView { compression_enabled: false, ..agent.clone() };
        let deps2 = CommandDeps { estimate_tokens: Some(&|_h: &[Value]| Ok(100)), ..CommandDeps::default() };
        let text2 = cmd_context(&st, &agent2, &deps2);
        assert!(text2.contains("Compression: ~700 tokens until threshold (~800, 80%)."));
        assert!(text2.contains("Auto-compaction is disabled (compression.enabled: false); /compress still compresses manually."));

        // Empty conversation first line + tip.
        let empty = cmd_context(&state(), &AgentView::default(), &deps_default());
        assert!(empty.starts_with("Conversation is empty (no messages yet)."));
        assert!(empty.ends_with("Tip: run /compress to compress manually before the threshold."));
    }

    #[test]
    fn reset_clears_saves_and_reports_failure() {
        let mut st = state();
        st.history = vec![serde_json::json!({"role": "user"})];
        let saved: std::cell::RefCell<Vec<String>> = std::cell::RefCell::new(vec![]);
        let deps = CommandDeps {
            reset_agent_state: Some(&|| Err("boom".to_string())),
            save_session: Some(&|sid: &str| saved.borrow_mut().push(sid.to_string())),
            ..CommandDeps::default()
        };
        assert_eq!(
            cmd_reset(&mut st, &deps),
            "Conversation history cleared. Agent session state reset failed; see logs."
        );
        assert!(st.history.is_empty());
        assert_eq!(saved.borrow().clone(), ["s1"]);
    }

    #[test]
    fn parse_compress_args_variants() {
        assert_eq!(parse_compress_args(""), CompressRequest::default());
        assert_eq!(
            parse_compress_args("--preview here 3"),
            CompressRequest { preview: true, partial: true, keep_last: 3, ..Default::default() }
        );
        assert_eq!(parse_compress_args("--aggressive").aggressive, true);
        assert_eq!(
            parse_compress_args("up to here"),
            CompressRequest { partial: true, ..Default::default() }
        );
        assert_eq!(
            parse_compress_args("--keep=9999"),
            CompressRequest { partial: true, keep_last: 100, ..Default::default() }
        );
        assert_eq!(
            parse_compress_args("--keep nope"),
            CompressRequest { partial: true, keep_last: 2, ..Default::default() }
        );
        assert_eq!(parse_compress_args("-k 5").keep_last, 5);
        assert_eq!(parse_compress_args("focus on auth").focus_topic.as_deref(), Some("focus on auth"));
        assert_eq!(parse_compress_args("focus --dry-run").preview, true);
        assert_eq!(parse_compress_args("focus --dry-run").focus_topic.as_deref(), Some("focus"));
        assert_eq!(coerce_keep("0"), 1);
        assert_eq!(coerce_keep("-3"), 1);
        assert_eq!(coerce_keep("x"), 2);
    }

    #[test]
    fn compress_refusals_and_rendering() {
        let mut st = state();
        let agent = AgentView { has_compress_context: true, ..Default::default() };
        assert_eq!(cmd_compress("", &mut st, &agent, &deps_default()), "Nothing to compress — conversation is empty.");
        st.history = vec![serde_json::json!({"role": "user"})];
        assert_eq!(
            cmd_compress("", &mut st, &AgentView::default(), &deps_default()),
            "Context compression not available for this agent."
        );
        assert_eq!(cmd_compress("--aggressive", &mut st, &agent, &deps_default()), AGGRESSIVE_UNSUPPORTED);

        let deps = CommandDeps {
            compress_now: Some(&|_req: CompressRequest| {
                Ok(CompressOutcome {
                    status: "compressed".to_string(),
                    before_messages: vec![serde_json::json!({"role": "user"}); 4],
                    after_messages: vec![serde_json::json!({"role": "user"})],
                    before_tokens: 12345,
                    after_tokens: 678,
                    lines: vec![],
                    lock_holder: None,
                    summary: None,
                })
            }),
            ..CommandDeps::default()
        };
        assert_eq!(
            cmd_compress("", &mut st, &agent, &deps),
            "Context compressed: 4 -> 1 messages\n~12,345 -> ~678 tokens"
        );
        assert_eq!(st.history.len(), 1);

        let preview_deps = CommandDeps {
            compress_now: Some(&|_req: CompressRequest| {
                Ok(CompressOutcome {
                    status: "preview".to_string(),
                    before_messages: vec![],
                    after_messages: vec![],
                    before_tokens: 0,
                    after_tokens: 0,
                    lines: vec!["line1".to_string()],
                    lock_holder: None,
                    summary: None,
                })
            }),
            ..CommandDeps::default()
        };
        assert_eq!(cmd_compress("", &mut st, &agent, &preview_deps), "line1");
    }

    #[test]
    fn lock_skip_and_other_status_rendering() {
        assert_eq!(
            describe_compression_lock_skip(Some("worker-1")),
            "⏳ Compression already in progress for this session (holder: worker-1). Please wait for it to finish."
        );
        assert!(describe_compression_lock_skip(Some("  ")).starts_with("⏳ Compression skipped:"));
        assert!(describe_compression_lock_skip(None).starts_with("⏳ Compression skipped:"));
        let outcome = CompressOutcome {
            status: "lock_skipped".to_string(),
            before_messages: vec![], after_messages: vec![], before_tokens: 0, after_tokens: 0,
            lines: vec![], lock_holder: Some("h".to_string()), summary: None,
        };
        assert_eq!(render_compress_result(&outcome), vec![describe_compression_lock_skip(Some("h"))]);
        let nothing = CompressOutcome { status: "nothing_to_do".to_string(), before_messages: vec![], after_messages: vec![], before_tokens: 0, after_tokens: 0, lines: vec![], lock_holder: None, summary: None };
        assert_eq!(render_compress_result(&nothing), vec!["Nothing to compress yet.".to_string()]);
    }

    #[test]
    fn version_behind_seam() {
        let deps = CommandDeps { version: Some(&|| "1.2.3".to_string()), ..CommandDeps::default() };
        assert_eq!(cmd_version(&deps), "Hermes Agent v1.2.3");
        assert_eq!(cmd_version(&CommandDeps::default()), "Error executing /version: version info not available");
    }

}
