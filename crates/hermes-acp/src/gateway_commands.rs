//! Editor slash commands on the gateway path; each one is an
//! existing gateway verb.
//!
//! PARITY: `acp_adapter/gateway_commands.py` @ a6d60ed (whole module).
//! Pure helpers (`deferred_pick_text`, `refused_pick_text`,
//! `_summary_text`, `_model_text`, `_tools_text`, `refusal`,
//! `retryable_user_text`) and the `ROUTES` table port exactly; the
//! async RPC handlers dispatch through injected [`GatewaySeams`]
//! (gateway client / mutations / snapshot adoption live in other
//! lanes) and return [`CommandOutcome`] — `(reply, None)` answered
//! here, `(None, text)` submit as prompt, or [`CommandError::Refused`]
//! shown as the command's reply. Route selection (`run_command`)
//! mirrors upstream precisely, including `_forward`'s
//! `unsupported_command` -> shared refusal mapping.

use serde_json::Value;

/// `PARITY_DOC` (`hermes_cli/gateway_chat_commands.py:23`).
pub const PARITY_DOC: &str =
    "https://hermes-agent.nousresearch.com/docs/developer-guide/gateway-command-parity";

/// The shared refusal (`gateway_chat_commands.refusal`).
pub fn refusal(name: &str) -> String {
    format!("/{name} is not available on the shared gateway yet. Parity table: {PARITY_DOC}")
}

/// A refusal the editor shows as the command's reply (the prompt
/// itself ends normally). PARITY: `CommandRefused`.
#[derive(Debug, Clone, PartialEq)]
pub struct CommandRefused(pub String);

impl std::fmt::Display for CommandRefused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}
impl std::error::Error for CommandRefused {}

/// Dispatch failure: a refusal (shown as reply) or an owner RPC error
/// message (propagated upstream as-is).
#[derive(Debug, Clone, PartialEq)]
pub enum CommandError {
    Refused(CommandRefused),
    /// Owner RPC error string (`GatewayRPCError`); `unsupported_command`
    /// is mapped to a refusal only on the `_forward` path, as upstream.
    Rpc(String),
}

impl From<CommandRefused> for CommandError {
    fn from(r: CommandRefused) -> Self {
        CommandError::Refused(r)
    }
}

/// `(reply, None)` answered here, or `(None, text)` to submit as prompt.
#[derive(Debug, Clone, PartialEq)]
pub enum CommandOutcome {
    Reply(String),
    Submit(String),
}

/// Which handler a routed command takes (the `ROUTES` second cell).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RouteKind {
    Branch,
    DiscardUnknown,
    Help,
    Prompt,
    Title,
    Rewind,
    Info,
    Mutation,
}

/// The one table of what ACP answers itself: command ->
/// (parity-table ACP cell, handler kind). PARITY: `ROUTES`.
/// Any command not here goes to the owner's `slash.exec` (`_forward`).
pub const ROUTES: &[(&str, &str, RouteKind)] = &[
    ("branch", "ACP fork_session", RouteKind::Branch),
    ("discard", "prompt.resolve_unknown", RouteKind::DiscardUnknown),
    ("help", "local", RouteKind::Help),
    ("steer", "session.steer", RouteKind::Prompt),
    ("queue", "prompt.submit", RouteKind::Prompt),
    ("title", "session.mutate rename (bare: slash.exec)", RouteKind::Title),
    ("undo", "session.mutate rewind", RouteKind::Rewind),
    ("retry", "session.mutate rewind + resubmit", RouteKind::Rewind),
    ("tools", "session.info", RouteKind::Info),
    ("model", "session.mutate model", RouteKind::Info),
    ("compress", "session.mutate compress", RouteKind::Mutation),
    ("new", "session.mutate reset", RouteKind::Mutation),
    ("clear", "session.mutate reset", RouteKind::Mutation),
];

/// The parity cell for a command, if routed (`ROUTES[cmd][0]`).
pub fn route_cell(command: &str) -> Option<&'static str> {
    ROUTES.iter().find(|(n, ..)| *n == command).map(|(_, cell, _)| *cell)
}

fn route_kind(command: &str) -> Option<RouteKind> {
    ROUTES.iter().find(|(n, ..)| *n == command).map(|(_, _, k)| *k)
}

// ---- i18n literals (en.yaml @ a6d60ed; upstream calls agent.i18n.t) ----

/// `cli.model.switch_cancelled` (`_cancelled_text`).
pub const SWITCH_CANCELLED: &str = "Model switch cancelled.";
/// `cli.voice.stop_phrase_typed`.
pub const STOP_PHRASE_TYPED: &str = "Stop phrase typed — ending voice chat.";
/// `cli.session.retry_no_user_message`.
pub const RETRY_NO_USER_MESSAGE: &str = "(._.) No user message found to retry.";
/// `cli.session.undo_no_user_message`.
pub const UNDO_NO_USER_MESSAGE: &str = "(._.) No user message found to undo.";

// ---- pure text helpers ----

/// `deferred_pick_text`.
pub fn deferred_pick_text(result: &Value) -> String {
    let model = result.get("model").and_then(|v| v.as_str()).filter(|s| !s.is_empty());
    format!("{} applies from your next message.", model.unwrap_or("The picked model"))
}

/// `refused_pick_text`: the owner's `session.updated` for a deferred
/// pick dropped at the turn boundary.
pub fn refused_pick_text(update: &Value) -> String {
    let mut current = update
        .get("model")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("the current model")
        .to_string();
    if let Some(provider) = update.get("provider").and_then(|v| v.as_str()).filter(|s| !s.is_empty()) {
        current += &format!(" ({provider})");
    }
    let target = update
        .get("target_model")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("the picked model");
    let reason = update.get("reason").and_then(|v| v.as_str()).filter(|s| !s.is_empty()).unwrap_or("refused");
    format!("Model switch to {target} was not applied ({reason}); still using {current}.")
}

/// `_summary_text`: headline/token_line/note joined, empties dropped.
pub fn summary_text(result: &Value) -> String {
    let empty = Value::Object(Default::default());
    let summary = result.get("summary").unwrap_or(&empty);
    ["headline", "token_line", "note"]
        .iter()
        .filter_map(|k| summary.get(*k).and_then(|v| v.as_str()).filter(|s| !s.is_empty()))
        .collect::<Vec<_>>()
        .join("\n")
}

/// `_model_text(label, fields)`.
pub fn model_text(label: &str, fields: &Value) -> String {
    let model = fields.get("model").and_then(|v| v.as_str()).filter(|s| !s.is_empty()).unwrap_or("unknown");
    let mut lines = vec![format!("{label}: {model}")];
    if let Some(provider) = fields.get("provider").and_then(|v| v.as_str()).filter(|s| !s.is_empty()) {
        lines.push(format!("Provider: {provider}"));
    }
    lines.join("\n")
}

/// `_tools_text(info)`: tools by toolset, sorted both ways.
pub fn tools_text(info: &Value) -> String {
    let groups = info.get("tools").and_then(|v| v.as_object());
    let mut names: Vec<String> = Vec::new();
    let mut sorted_groups: Vec<(&String, Vec<String>)> = Vec::new();
    if let Some(groups) = groups {
        for (toolset, tools) in groups {
            let mut list: Vec<String> = tools
                .as_array()
                .map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
                .unwrap_or_default();
            list.sort();
            list.dedup();
            for n in &list {
                if !names.contains(n) {
                    names.push(n.clone());
                }
            }
            if !list.is_empty() {
                sorted_groups.push((toolset, list));
            }
        }
    }
    names.sort();
    if names.is_empty() {
        let toolsets = info
            .get("enabled_toolsets")
            .and_then(|v| v.as_array())
            .map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect::<Vec<_>>())
            .unwrap_or_default();
        return if !toolsets.is_empty() {
            format!("Enabled toolsets: {}", toolsets.join(", "))
        } else {
            "No tools available.".to_string()
        };
    }
    sorted_groups.sort_by(|a, b| a.0.cmp(b.0));
    let mut lines = vec![format!("Available tools ({}):", names.len())];
    for (toolset, list) in sorted_groups {
        lines.push(format!("  {toolset}: {}", list.join(", ")));
    }
    lines.join("\n")
}

/// `retryable_user_text` (`session_rules/turns.py:837`): lossless
/// retry text, or the exact `ValueError` message (fails closed on
/// media/unknown/annotated parts).
pub fn retryable_user_text(content: &Value) -> Result<String, String> {
    let parts: Vec<&Value> = match content {
        Value::String(_) | Value::Array(_) => {
            if content.is_string() {
                vec![content]
            } else {
                content.as_array().unwrap().iter().collect()
            }
        }
        _ => return Err("retry does not support non-text content".to_string()),
    };
    let mut chunks = String::new();
    for part in parts {
        match part {
            Value::String(s) => chunks.push_str(s),
            Value::Object(map) => {
                let ty = map.get("type").and_then(|v| v.as_str()).unwrap_or("");
                if !["text", "input_text", "output_text"].contains(&ty) {
                    return Err("retry does not support media or unknown content parts".to_string());
                }
                if map.keys().any(|k| k != "type" && k != "text") {
                    return Err("retry cannot losslessly flatten annotated text parts".to_string());
                }
                match map.get("text") {
                    Some(Value::String(s)) => chunks.push_str(s),
                    _ => return Err("retry text parts must contain text".to_string()),
                }
            }
            _ => return Err("retry does not support non-text content".to_string()),
        }
    }
    if chunks.trim().is_empty() {
        return Err("retry found no text to send".to_string());
    }
    Ok(chunks)
}

/// `_UNCHANGED` reply for a mutation result that committed nothing.
/// `None` = status not in the unchanged table (answer changed state).
pub fn unchanged_text(result: &Value) -> Option<String> {
    match result.get("status").and_then(|v| v.as_str()) {
        Some("cancelled") => Some(SWITCH_CANCELLED.to_string()),
        Some("deferred") => Some(deferred_pick_text(result)),
        Some("preview") => Some(
            result
                .get("lines")
                .and_then(|v| v.as_array())
                .map(|a| a.iter().filter_map(|v| v.as_str()).collect::<Vec<_>>().join("\n"))
                .unwrap_or_default(),
        ),
        Some("noop") => {
            let text = summary_text(result);
            Some(if text.is_empty() { "No changes from compression.".to_string() } else { text })
        }
        _ => None,
    }
}

/// `_mutate`'s changed-state reply by operation (model/compress/reset).
pub fn mutation_reply(operation: &str, result: &Value) -> String {
    match operation {
        "model" => model_text("Model switched to", result),
        "compress" => {
            let text = summary_text(result);
            if text.is_empty() { "Context compressed.".to_string() } else { text }
        }
        "reset" => "Conversation history cleared.".to_string(),
        _ => String::new(),
    }
}

/// `/undo` success reply (`_rewind` non-retry branch).
pub fn undo_reply(turns: i64, count: &Value, removed: &str) -> String {
    let count_str = match count {
        Value::Number(n) => n.to_string(),
        Value::String(s) => s.clone(),
        _ => String::new(),
    };
    let mut text = format!("Undid {turns} turn{} ({count_str} message(s)).\n", if turns != 1 { "s" } else { "" });
    if !removed.is_empty() {
        text += &format!("Removed message: {removed}");
    }
    text.trim_end().to_string()
}

/// `_steer` queued reply (80-char preview).
pub fn steer_queued_text(text: &str) -> String {
    let preview: String = text.chars().take(80).collect();
    let suffix = if text.chars().count() > 80 { "..." } else { "" };
    format!("⏩ Steer queued for the active turn: {preview}{suffix}")
}

// ---- dispatch over injected seams ----

/// Host/gateway seams. Each mirrors the upstream awaitable it stands
/// for, returning the JSON payload upstream's `rpc`/`mutations.apply`
/// produced. `Err(String)` is the RPC error string upstream raised.
#[derive(Default)]
pub struct GatewaySeams<'a> {
    /// `client.rpc('session.info', ...)` / `'session.stats'` / `'session.resume'`.
    pub rpc_info: Option<&'a dyn Fn(&str, &str) -> Result<Value, String>>,
    /// `slash.exec` reply (`_forward`); error string mapped as upstream.
    pub slash_exec: Option<&'a dyn Fn(&str) -> Result<Value, String>>,
    /// `mutations.apply(client, sid, op, payload)` (rename/rewind/mutate).
    pub mutate: Option<&'a dyn Fn(&str, &Value) -> Result<Value, String>>,
    /// `mutations.acknowledge(...)` — fire-and-forget, no return used.
    pub acknowledge: Option<&'a dyn Fn(&str, &Value)>,
    /// `agent._adopt(sid, rpc('session.resume'))` + `_refresh_context`.
    pub adopt_resumed: Option<&'a dyn Fn()>,
    pub refresh_context: Option<&'a dyn Fn(&str)>,
    /// `agent._snapshots[sid]['pending']` rows for `/discard`.
    pub pending_rows: Option<&'a dyn Fn() -> Vec<Value>>,
    /// `agent._refresh_unknown(sid)`.
    pub refresh_unknown: Option<&'a dyn Fn()>,
    /// `client.rpc('prompt.resolve_unknown', ...)`
    /// (args: admission_id, execution_generation).
    pub resolve_unknown: Option<&'a dyn Fn(&str, &Value) -> Result<Value, String>>,
    /// `_steer` RPCs: `prompt.receipt` for our admission ->
    /// execution_generation (None admission / not-started -> None).
    pub own_admission_receipt: Option<&'a dyn Fn() -> Option<Result<Value, String>>>,
    /// `session.steer` (args: text, execution_generation).
    pub session_steer: Option<&'a dyn Fn(&str, &Value) -> Result<Value, String>>,
    /// `gateway_session_meta.help_text()` (gateway COMMANDS table).
    pub help_text: Option<&'a dyn Fn() -> String>,
    /// `slash_mutation('/'+command, arg) -> (operation, payload)`;
    /// `/new`/`/clear` short-circuit to reset upstream.
    pub slash_mutation: Option<&'a dyn Fn(&str, &str) -> Result<(String, Value), String>>,
    /// `_rewind_to(turns, retry)` target check on the CAS snapshot:
    /// `Err(msg)` = `GatewayClientError` -> refused reply.
    pub rewind_target_ok: Option<&'a dyn Fn(i64, bool) -> Result<(), String>>,
    /// `_forward` notice push (`conn.session_update` when conn open).
    pub send_notice: Option<&'a dyn Fn(&str)>,
}

fn rpc_err(e: String) -> CommandError {
    CommandError::Rpc(e)
}

/// `run_command`: routed commands dispatch locally; every other
/// command forwards to the owner's `slash.exec`.
pub fn run_command(
    command: &str,
    arg: &str,
    seams: &GatewaySeams<'_>,
) -> Result<CommandOutcome, CommandError> {
    match route_kind(command) {
        None => forward(command, arg, seams),
        Some(RouteKind::Branch) => Err(CommandRefused(
            "/branch: use your editor's fork session action (ACP session/fork)".to_string(),
        )
        .into()),
        Some(RouteKind::Help) => Ok(CommandOutcome::Reply(match seams.help_text {
            Some(f) => f(),
            None => return Err(rpc_err("help_text not available on the gateway surface".to_string())),
        })),
        Some(RouteKind::Prompt) => prompt(command, arg, seams),
        Some(RouteKind::Title) => {
            if arg.is_empty() {
                forward(command, arg, seams)
            } else {
                Ok(CommandOutcome::Reply(rename(arg, seams)?))
            }
        }
        Some(RouteKind::Info) => info(command, arg, seams),
        Some(RouteKind::Mutation) => Ok(CommandOutcome::Reply(mutate(command, arg, seams)?)),
        Some(RouteKind::Rewind) => rewind(command, arg, seams),
        Some(RouteKind::DiscardUnknown) => discard_unknown(arg, seams),
    }
}

/// `_forward`: owner's `slash.exec` answer. `unsupported_command`
/// becomes the shared refusal; `skill`/`send` submits the built turn
/// (notice pushed first when present); else output/notice text.
pub fn forward(command: &str, arg: &str, seams: &GatewaySeams<'_>) -> Result<CommandOutcome, CommandError> {
    let exec = seams.slash_exec.ok_or_else(|| rpc_err(format!("no slash.exec seam for /{command}")))?;
    let full = format!("/{command} {arg}");
    let reply = exec(full.trim()).map_err(|e| {
        if e == "unsupported_command" {
            CommandError::Refused(CommandRefused(refusal(command)))
        } else {
            CommandError::Rpc(e)
        }
    })?;
    let ty = reply.get("type").and_then(|v| v.as_str()).unwrap_or("");
    if ty == "skill" || ty == "send" {
        if let Some(notice) = reply.get("notice").and_then(|v| v.as_str()).filter(|s| !s.is_empty()) {
            if let Some(send) = seams.send_notice {
                send(&format!("{notice}\n"));
            }
        }
        let message = reply
            .get("message")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string();
        return Ok(CommandOutcome::Submit(message));
    }
    let output = reply.get("output").and_then(|v| v.as_str()).filter(|s| !s.is_empty());
    let notice = reply.get("notice").and_then(|v| v.as_str()).filter(|s| !s.is_empty());
    Ok(CommandOutcome::Reply(
        output.or(notice).map(str::to_string).unwrap_or_else(|| format!("/{command}: no output")),
    ))
}

/// `_prompt` (`/steer`, `/queue`): usage on empty; steer attempts the
/// owner's turn first, unsteered text submits as the prompt.
pub fn prompt(command: &str, arg: &str, seams: &GatewaySeams<'_>) -> Result<CommandOutcome, CommandError> {
    if arg.is_empty() {
        let noun = if command == "steer" { "guidance" } else { "prompt" };
        return Ok(CommandOutcome::Reply(format!("Usage: /{command} <{noun}>")));
    }
    let steered = if command == "steer" { steer(arg, seams)? } else { None };
    Ok(match steered {
        Some(text) => CommandOutcome::Reply(text),
        None => CommandOutcome::Submit(arg.to_string()),
    })
}

/// `_steer`: guidance for our own running admission only. `None` =
/// no turn of ours to steer (idle steer / ended meanwhile) — the
/// caller submits the text as the next prompt, upstream behaviour.
pub fn steer(text: &str, seams: &GatewaySeams<'_>) -> Result<Option<String>, CommandError> {
    let Some(receipt_fn) = seams.own_admission_receipt else { return Ok(None) };
    let Some(receipt) = receipt_fn() else { return Ok(None) };
    let receipt = receipt.map_err(rpc_err)?;
    if receipt.get("status").and_then(|v| v.as_str()) != Some("started") {
        return Ok(None);
    }
    let generation = receipt.get("execution_generation").cloned().unwrap_or(Value::Null);
    let Some(do_steer) = seams.session_steer else { return Ok(None) };
    let result = match do_steer(text, &generation) {
        Ok(r) => r,
        // A turn that ended meanwhile leaves the text for the next prompt.
        Err(e) if e == "stale_generation" => return Ok(None),
        Err(e) => return Err(CommandError::Rpc(e)),
    };
    if result.get("voice_stopped").and_then(|v| v.as_bool()) == Some(true) {
        return Ok(Some(STOP_PHRASE_TYPED.to_string()));
    }
    if result.get("status").and_then(|v| v.as_str()) != Some("queued") {
        return Ok(None);
    }
    Ok(Some(steer_queued_text(text)))
}

/// `_info`: `/model <arg>` mutates; `/tools` and bare `/model` read
/// `session.info`.
pub fn info(command: &str, arg: &str, seams: &GatewaySeams<'_>) -> Result<CommandOutcome, CommandError> {
    if command == "model" && !arg.is_empty() {
        return Ok(CommandOutcome::Reply(mutate(command, arg, seams)?));
    }
    let info_fn = seams.rpc_info.ok_or_else(|| rpc_err("session.info not available".to_string()))?;
    let info = info_fn("session.info", "").map_err(rpc_err)?;
    Ok(CommandOutcome::Reply(if command == "tools" {
        tools_text(&info)
    } else {
        model_text("Current model", &info)
    }))
}

/// `_rename`: apply + acknowledge, reply with the owner's title.
pub fn rename(title: &str, seams: &GatewaySeams<'_>) -> Result<String, CommandError> {
    let payload = serde_json::json!({"title": title});
    let apply = seams.mutate.ok_or_else(|| rpc_err("rename mutation not available".to_string()))?;
    let result = apply("rename", &payload).map_err(rpc_err)?;
    if let Some(ack) = seams.acknowledge {
        ack("rename", &payload);
    }
    let owner_title = result.get("title").and_then(|v| v.as_str()).filter(|s| !s.is_empty());
    Ok(format!("Session title set: {}", owner_title.unwrap_or(title)))
}

/// `_mutate`: `/new`/`/clear` -> reset; else `slash_mutation`.
/// Unchanged answers reply directly; changed ones adopt the resumed
/// snapshot, refresh context on reset/compress, then reply.
pub fn mutate(command: &str, arg: &str, seams: &GatewaySeams<'_>) -> Result<String, CommandError> {
    let (operation, payload) = if command == "new" || command == "clear" {
        ("reset".to_string(), serde_json::json!({}))
    } else {
        let f = seams
            .slash_mutation
            .ok_or_else(|| rpc_err(format!("slash_mutation not available for /{command}")))?;
        f(command, arg).map_err(rpc_err)?
    };
    let apply = seams.mutate.ok_or_else(|| rpc_err(format!("{operation} mutation not available")))?;
    let result = apply(&operation, &payload).map_err(rpc_err)?;
    let reply = if let Some(unchanged) = unchanged_text(&result) {
        unchanged
    } else {
        if let Some(adopt) = seams.adopt_resumed {
            adopt();
        }
        if operation == "reset" || operation == "compress" {
            if let Some(refresh) = seams.refresh_context {
                refresh(&operation);
            }
        }
        mutation_reply(&operation, &result)
    };
    if let Some(ack) = seams.acknowledge {
        ack(&operation, &payload);
    }
    Ok(reply)
}

/// `_rewind_command` + `_rewind` (`/undo [N]`, `/retry`).
pub fn rewind(command: &str, arg: &str, seams: &GatewaySeams<'_>) -> Result<CommandOutcome, CommandError> {
    let retry = command == "retry";
    if !retry && !arg.is_empty() && !(arg.bytes().all(|b| b.is_ascii_digit()) && arg.parse::<i64>().map(|n| n > 0).unwrap_or(false)) {
        return Err(CommandRefused("Usage: /undo [N]".to_string()).into());
    }
    let turns: i64 = if retry { 1 } else if arg.is_empty() { 1 } else { arg.parse().unwrap_or(1) };
    // Target check on the CAS snapshot (refusal = the command's reply).
    if let Some(check) = seams.rewind_target_ok {
        check(turns, retry).map_err(|e| CommandError::Refused(CommandRefused(e)))?;
    }
    let payload = serde_json::json!({"turns": turns, "retry": retry});
    let apply = seams.mutate.ok_or_else(|| rpc_err("rewind mutation not available".to_string()))?;
    let result = apply("rewind", &payload).map_err(rpc_err)?;
    let nothing = result.get("status").and_then(|v| v.as_str()) == Some("nothing");
    let count = result.get("rewound_count").cloned().unwrap_or(Value::Null);
    let zero = count.as_i64() == Some(0) || count.is_null();
    if nothing || zero {
        if let Some(ack) = seams.acknowledge {
            ack("rewind", &payload);
        }
        return Ok(CommandOutcome::Reply(
            if retry { RETRY_NO_USER_MESSAGE } else { UNDO_NO_USER_MESSAGE }.to_string(),
        ));
    }
    if let Some(adopt) = seams.adopt_resumed {
        adopt();
    }
    if let Some(ack) = seams.acknowledge {
        ack("rewind", &payload);
    }
    let empty = Value::Object(Default::default());
    let content = result.get("target_message").unwrap_or(&empty).get("content").cloned().unwrap_or(Value::Null);
    if retry {
        let text = retryable_user_text(&content)
            .map_err(|e| CommandError::Refused(CommandRefused(format!("/retry: {e}"))))?;
        if text.trim().is_empty() {
            return Ok(CommandOutcome::Reply(RETRY_NO_USER_MESSAGE.to_string()));
        }
        return Ok(CommandOutcome::Submit(text));
    }
    let removed = content.as_str().unwrap_or("").to_string();
    Ok(CommandOutcome::Reply(undo_reply(turns, &count, &removed)))
}

/// `_discard_unknown` (`/discard <lost admission id>`).
pub fn discard_unknown(admission_id: &str, seams: &GatewaySeams<'_>) -> Result<CommandOutcome, CommandError> {
    if admission_id.is_empty() {
        return Ok(CommandOutcome::Reply("Usage: /discard <lost admission id>".to_string()));
    }
    if let Some(refresh) = seams.refresh_unknown {
        refresh();
    }
    let rows = seams.pending_rows.map(|f| f()).unwrap_or_default();
    let lost = rows.iter().find(|row| {
        row.get("admission_id").and_then(|v| v.as_str()) == Some(admission_id)
            && row.get("status").and_then(|v| v.as_str()) == Some("unknown")
    });
    let Some(lost) = lost else {
        return Ok(CommandOutcome::Reply(format!(
            "No unknown (lost) admission with id {admission_id}; refresh the session and try again."
        )));
    };
    let generation = lost.get("execution_generation").cloned().unwrap_or(Value::Null);
    let resolve = seams
        .resolve_unknown
        .ok_or_else(|| rpc_err("prompt.resolve_unknown not available".to_string()))?;
    resolve(admission_id, &generation).map_err(rpc_err)?;
    if let Some(refresh) = seams.refresh_unknown {
        refresh();
    }
    Ok(CommandOutcome::Reply("Discarded the lost turn. Queued messages can continue.".to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn routes_table_matches_upstream_cells() {
        assert_eq!(route_cell("branch"), Some("ACP fork_session"));
        assert_eq!(route_cell("discard"), Some("prompt.resolve_unknown"));
        assert_eq!(route_cell("help"), Some("local"));
        assert_eq!(route_cell("steer"), Some("session.steer"));
        assert_eq!(route_cell("queue"), Some("prompt.submit"));
        assert_eq!(route_cell("title"), Some("session.mutate rename (bare: slash.exec)"));
        assert_eq!(route_cell("undo"), Some("session.mutate rewind"));
        assert_eq!(route_cell("retry"), Some("session.mutate rewind + resubmit"));
        assert_eq!(route_cell("tools"), Some("session.info"));
        assert_eq!(route_cell("model"), Some("session.mutate model"));
        assert_eq!(route_cell("compress"), Some("session.mutate compress"));
        assert_eq!(route_cell("new"), Some("session.mutate reset"));
        assert_eq!(route_cell("clear"), Some("session.mutate reset"));
        assert_eq!(route_cell("usage"), None);
        assert_eq!(ROUTES.len(), 13);
    }

    #[test]
    fn refusal_text_is_shared_wording() {
        assert_eq!(
            refusal("yolo"),
            "/yolo is not available on the shared gateway yet. Parity table: \
             https://hermes-agent.nousresearch.com/docs/developer-guide/gateway-command-parity"
        );
    }

    #[test]
    fn branch_refused_never_forwarded() {
        let err = run_command("branch", "", &GatewaySeams::default()).unwrap_err();
        assert_eq!(
            err,
            CommandError::Refused(CommandRefused(
                "/branch: use your editor's fork session action (ACP session/fork)".to_string()
            ))
        );
    }

    #[test]
    fn prompt_usage_and_idle_submit() {
        assert_eq!(
            prompt("steer", "", &GatewaySeams::default()).unwrap(),
            CommandOutcome::Reply("Usage: /steer <guidance>".to_string())
        );
        assert_eq!(
            prompt("queue", "", &GatewaySeams::default()).unwrap(),
            CommandOutcome::Reply("Usage: /queue <prompt>".to_string())
        );
        // No admission receipt seam -> idle steer submits as prompt.
        assert_eq!(
            prompt("steer", "do x", &GatewaySeams::default()).unwrap(),
            CommandOutcome::Submit("do x".to_string())
        );
        assert_eq!(
            prompt("queue", "next", &GatewaySeams::default()).unwrap(),
            CommandOutcome::Submit("next".to_string())
        );
    }

    #[test]
    fn steer_started_queued_and_voice_stop() {
        let seams = GatewaySeams {
            own_admission_receipt: Some(&|| Some(Ok(json!({"status": "started", "execution_generation": 7})))),
            session_steer: Some(&|text: &str, gen: &Value| {
                assert_eq!(*gen, json!(7));
                assert!(!text.is_empty());
                Ok(json!({"status": "queued"}))
            }),
            ..GatewaySeams::default()
        };
        assert_eq!(steer("guide", &seams).unwrap(), Some(steer_queued_text("guide")));

        let voice = GatewaySeams {
            own_admission_receipt: Some(&|| Some(Ok(json!({"status": "started", "execution_generation": 1})))),
            session_steer: Some(&|_t: &str, _g: &Value| Ok(json!({"voice_stopped": true}))),
            ..GatewaySeams::default()
        };
        assert_eq!(steer("stop", &voice).unwrap(), Some(STOP_PHRASE_TYPED.to_string()));

        let stale = GatewaySeams {
            own_admission_receipt: Some(&|| Some(Ok(json!({"status": "started", "execution_generation": 1})))),
            session_steer: Some(&|_t: &str, _g: &Value| Err("stale_generation".to_string())),
            ..GatewaySeams::default()
        };
        assert_eq!(steer("guide", &stale).unwrap(), None);

        let other = GatewaySeams {
            own_admission_receipt: Some(&|| Some(Ok(json!({"status": "started", "execution_generation": 1})))),
            session_steer: Some(&|_t: &str, _g: &Value| Err("not_ready".to_string())),
            ..GatewaySeams::default()
        };
        assert_eq!(other_err(&other), "not_ready");

        let waiting = GatewaySeams {
            own_admission_receipt: Some(&|| Some(Ok(json!({"status": "pending", "execution_generation": 1})))),
            ..GatewaySeams::default()
        };
        assert_eq!(steer("guide", &waiting).unwrap(), None);
    }

    fn other_err(seams: &GatewaySeams<'_>) -> String {
        match steer("guide", seams) {
            Err(CommandError::Rpc(e)) => e,
            other => panic!("expected rpc error, got {other:?}"),
        }
    }

    #[test]
    fn forward_skill_send_and_refusal() {
        let notices: std::cell::RefCell<Vec<String>> = Default::default();
        let seams = GatewaySeams {
            slash_exec: Some(&|cmd: &str| {
                assert_eq!(cmd, "/skillx hi");
                Ok(json!({"type": "skill", "message": "body", "notice": "heads up"}))
            }),
            send_notice: Some(&|n: &str| notices.borrow_mut().push(n.to_string())),
            ..GatewaySeams::default()
        };
        assert_eq!(run_command("skillx", "hi", &seams).unwrap(), CommandOutcome::Submit("body".to_string()));
        assert_eq!(notices.borrow().clone(), ["heads up\n"]);

        let report = GatewaySeams {
            slash_exec: Some(&|_c: &str| Ok(json!({"output": "the report"}))),
            ..GatewaySeams::default()
        };
        assert_eq!(run_command("usage", "", &report).unwrap(), CommandOutcome::Reply("the report".to_string()));

        let empty = GatewaySeams {
            slash_exec: Some(&|_c: &str| Ok(json!({}))),
            ..GatewaySeams::default()
        };
        assert_eq!(run_command("usage", "x", &empty).unwrap(), CommandOutcome::Reply("/usage: no output".to_string()));

        let refused = GatewaySeams {
            slash_exec: Some(&|_c: &str| Err("unsupported_command".to_string())),
            ..GatewaySeams::default()
        };
        assert_eq!(
            run_command("usage", "", &refused).unwrap_err(),
            CommandError::Refused(CommandRefused(refusal("usage")))
        );
        let boom = GatewaySeams {
            slash_exec: Some(&|_c: &str| Err("transport_gone".to_string())),
            ..GatewaySeams::default()
        };
        assert_eq!(run_command("usage", "", &boom).unwrap_err(), CommandError::Rpc("transport_gone".to_string()));
    }

    #[test]
    fn tools_and_model_texts() {
        let info = json!({
            "model": "m1", "provider": "p1",
            "tools": {"zeta": ["b", "a"], "alpha": ["c", "a"]},
            "enabled_toolsets": ["x"],
        });
        assert_eq!(tools_text(&info), "Available tools (3):\n  alpha: a, c\n  zeta: a, b");
        assert_eq!(tools_text(&json!({"enabled_toolsets": ["x", "y"]})), "Enabled toolsets: x, y");
        assert_eq!(tools_text(&json!({})), "No tools available.");
        assert_eq!(model_text("Current model", &info), "Current model: m1\nProvider: p1");
        assert_eq!(model_text("Current model", &json!({})), "Current model: unknown");
        assert_eq!(summary_text(&json!({"summary": {"headline": "H", "token_line": "", "note": "N"}})), "H\nN");
        assert_eq!(deferred_pick_text(&json!({"model": "m2"})), "m2 applies from your next message.");
        assert_eq!(deferred_pick_text(&json!({})), "The picked model applies from your next message.");
        assert_eq!(
            refused_pick_text(&json!({"model": "m1", "provider": "p1", "target_model": "m2", "reason": "busy"})),
            "Model switch to m2 was not applied (busy); still using m1 (p1)."
        );
        assert_eq!(
            refused_pick_text(&json!({})),
            "Model switch to the picked model was not applied (refused); still using the current model."
        );
    }

    #[test]
    fn unchanged_mutation_answers() {
        assert_eq!(unchanged_text(&json!({"status": "cancelled"})).as_deref(), Some(SWITCH_CANCELLED));
        assert_eq!(
            unchanged_text(&json!({"status": "deferred", "model": "m9"})).as_deref(),
            Some("m9 applies from your next message.")
        );
        assert_eq!(unchanged_text(&json!({"status": "preview", "lines": ["a", "b"]})).as_deref(), Some("a\nb"));
        assert_eq!(
            unchanged_text(&json!({"status": "noop", "summary": {"headline": "H"}})).as_deref(),
            Some("H")
        );
        assert_eq!(unchanged_text(&json!({"status": "noop"})).as_deref(), Some("No changes from compression."));
        assert_eq!(unchanged_text(&json!({"status": "committed"})), None);
        assert_eq!(mutation_reply("reset", &json!({})), "Conversation history cleared.");
        assert_eq!(mutation_reply("compress", &json!({})), "Context compressed.");
        assert_eq!(mutation_reply("model", &json!({"model": "m2"})), "Model switched to: m2");
    }

    #[test]
    fn title_rename_and_bare_forward() {
        let seams = GatewaySeams {
            mutate: Some(&|op: &str, payload: &Value| {
                assert_eq!(op, "rename");
                assert_eq!(*payload, json!({"title": "New"}));
                Ok(json!({"title": "Owner Title"}))
            }),
            slash_exec: Some(&|_c: &str| Ok(json!({"output": "bare report"}))),
            ..GatewaySeams::default()
        };
        assert_eq!(run_command("title", "New", &seams).unwrap(), CommandOutcome::Reply("Session title set: Owner Title".to_string()));
        assert_eq!(run_command("title", "", &seams).unwrap(), CommandOutcome::Reply("bare report".to_string()));
    }

    #[test]
    fn rewind_undo_retry_and_refusals() {
        // Usage guard.
        match rewind("undo", "abc", &GatewaySeams::default()) {
            Err(CommandError::Refused(r)) => assert_eq!(r.0, "Usage: /undo [N]"),
            other => panic!("expected refusal, got {other:?}"),
        }
        match rewind("undo", "0", &GatewaySeams::default()) {
            Err(CommandError::Refused(r)) => assert_eq!(r.0, "Usage: /undo [N]"),
            other => panic!("expected refusal, got {other:?}"),
        }
        // Nothing to rewind.
        let nothing = GatewaySeams {
            mutate: Some(&|_op: &str, _p: &Value| Ok(json!({"status": "nothing"}))),
            ..GatewaySeams::default()
        };
        assert_eq!(rewind("undo", "", &nothing).unwrap(), CommandOutcome::Reply(UNDO_NO_USER_MESSAGE.to_string()));
        assert_eq!(rewind("retry", "", &nothing).unwrap(), CommandOutcome::Reply(RETRY_NO_USER_MESSAGE.to_string()));
        // Undo success.
        let undone = GatewaySeams {
            mutate: Some(&|_op: &str, _p: &Value| {
                Ok(json!({"rewound_count": 3, "target_message": {"content": "gone text"}}))
            }),
            ..GatewaySeams::default()
        };
        assert_eq!(
            rewind("undo", "2", &undone).unwrap(),
            CommandOutcome::Reply("Undid 2 turns (3 message(s)).\nRemoved message: gone text".to_string())
        );
        assert_eq!(
            rewind("undo", "", &undone).unwrap(),
            CommandOutcome::Reply("Undid 1 turn (3 message(s)).\nRemoved message: gone text".to_string())
        );
        // Retry resubmits lossless text.
        assert_eq!(rewind("retry", "", &undone).unwrap(), CommandOutcome::Submit("gone text".to_string()));
        // Retry media part fails closed as refusal.
        let media = GatewaySeams {
            mutate: Some(&|_op: &str, _p: &Value| {
                Ok(json!({"rewound_count": 1, "target_message": {"content": [{"type": "image_url", "url": "x"}]}}))
            }),
            ..GatewaySeams::default()
        };
        match rewind("retry", "", &media) {
            Err(CommandError::Refused(r)) => {
                assert_eq!(r.0, "/retry: retry does not support media or unknown content parts")
            }
            other => panic!("expected refusal, got {other:?}"),
        }
        // CAS target-check refusal precedes any mutation.
        let checked = GatewaySeams {
            rewind_target_ok: Some(&|_t: i64, retry: bool| {
                assert!(retry);
                Err("/retry: retry does not support media or unknown content parts".to_string())
            }),
            mutate: Some(&|_op: &str, _p: &Value| panic!("must not mutate")),
            ..GatewaySeams::default()
        };
        match rewind("retry", "", &checked) {
            Err(CommandError::Refused(r)) => assert!(r.0.starts_with("/retry: ")),
            other => panic!("expected refusal, got {other:?}"),
        }
    }

    #[test]
    fn discard_unknown_flow() {
        assert_eq!(
            discard_unknown("", &GatewaySeams::default()).unwrap(),
            CommandOutcome::Reply("Usage: /discard <lost admission id>".to_string())
        );
        let seams = GatewaySeams {
            pending_rows: Some(&|| {
                vec![
                    json!({"admission_id": "a1", "status": "unknown", "execution_generation": 5}),
                    json!({"admission_id": "a2", "status": "pending", "execution_generation": 6}),
                ]
            }),
            resolve_unknown: Some(&|id: &str, gen: &Value| {
                assert_eq!(id, "a1");
                assert_eq!(*gen, json!(5));
                Ok(json!({}))
            }),
            refresh_unknown: Some(&|| {}),
            ..GatewaySeams::default()
        };
        assert_eq!(
            discard_unknown("a9", &seams).unwrap(),
            CommandOutcome::Reply("No unknown (lost) admission with id a9; refresh the session and try again.".to_string())
        );
        assert_eq!(
            discard_unknown("a1", &seams).unwrap(),
            CommandOutcome::Reply("Discarded the lost turn. Queued messages can continue.".to_string())
        );
    }

    #[test]
    fn info_model_switch_and_tools_read() {
        let info_seams = GatewaySeams {
            rpc_info: Some(&|what: &str, _a: &str| {
                assert_eq!(what, "session.info");
                Ok(json!({"model": "m1", "provider": "p1", "tools": {"ts": ["t1"]}}))
            }),
            ..GatewaySeams::default()
        };
        assert_eq!(run_command("tools", "", &info_seams).unwrap(), CommandOutcome::Reply("Available tools (1):\n  ts: t1".to_string()));
        assert_eq!(run_command("model", "", &info_seams).unwrap(), CommandOutcome::Reply("Current model: m1\nProvider: p1".to_string()));

        let switch_seams = GatewaySeams {
            slash_mutation: Some(&|cmd: &str, arg: &str| {
                assert_eq!(cmd, "model");
                assert_eq!(arg, "m2");
                Ok(("model".to_string(), json!({"model": "m2"})))
            }),
            mutate: Some(&|op: &str, _p: &Value| {
                assert_eq!(op, "model");
                Ok(json!({"model": "m2", "provider": "p2", "status": "committed"}))
            }),
            ..GatewaySeams::default()
        };
        assert_eq!(
            run_command("model", "m2", &switch_seams).unwrap(),
            CommandOutcome::Reply("Model switched to: m2\nProvider: p2".to_string())
        );
    }

    #[test]
    fn mutate_new_clear_are_reset() {
        let seams = GatewaySeams {
            mutate: Some(&|op: &str, p: &Value| {
                assert_eq!(op, "reset");
                assert_eq!(*p, json!({}));
                Ok(json!({"status": "committed"}))
            }),
            ..GatewaySeams::default()
        };
        assert_eq!(run_command("new", "", &seams).unwrap(), CommandOutcome::Reply("Conversation history cleared.".to_string()));
        assert_eq!(run_command("clear", "anything", &seams).unwrap(), CommandOutcome::Reply("Conversation history cleared.".to_string()));
    }

    #[test]
    fn retryable_user_text_lossless_rules() {
        assert_eq!(retryable_user_text(&json!("hi")).unwrap(), "hi");
        assert_eq!(
            retryable_user_text(&json!([{"type": "text", "text": "a"}, "b", {"type": "input_text", "text": "c"}])).unwrap(),
            "abc"
        );
        assert_eq!(
            retryable_user_text(&json!([{"type": "image_url", "url": "x"}])).unwrap_err(),
            "retry does not support media or unknown content parts"
        );
        assert_eq!(
            retryable_user_text(&json!([{"type": "text", "text": "a", "ref": 1}])).unwrap_err(),
            "retry cannot losslessly flatten annotated text parts"
        );
        assert_eq!(retryable_user_text(&json!([{"type": "text"}])).unwrap_err(), "retry text parts must contain text");
        assert_eq!(retryable_user_text(&json!(42)).unwrap_err(), "retry does not support non-text content");
        assert_eq!(retryable_user_text(&json!("  ")).unwrap_err(), "retry found no text to send");
        assert_eq!(retryable_user_text(&json!([1])).unwrap_err(), "retry does not support non-text content");
    }
}
