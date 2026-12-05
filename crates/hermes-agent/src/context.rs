//! Context assembly: slots 6–8 of the frozen prompt order
//! (`research/option-b/contracts.md`, "Slot order (prompt)").
//!
//! [`crate::prompt::build_system_prompt`] covers slots 1–5 (the system
//! prompt proper). This module assembles the full context the loop hands
//! to a provider:
//!
//! 6. toolset descriptions and real tool schemas,
//! 7. conversation history with tool-call/result pairing,
//! 8. the current input as the final message.
//!
//! Tool schemas and toolset descriptions (tasks 43–44): the caller
//! supplies them in the exact shapes the real registry emits —
//! `hermes_tools::registry::ToolRegistry::get_definitions` returns
//! `{"type": "function", "function": {..., "name": ...}}` values, and
//! `hermes_toolsets::get_toolset_info` returns a toolset's `name` and
//! `description`. `hermes-agent` does not depend on `hermes-tools` or
//! `hermes-toolsets` (see `crates/hermes-agent/Cargo.toml`), and adding
//! the dependency edits a shared manifest, so the population step —
//! registry → [`ContextInput`] — belongs to the caller (loop/CLI) until
//! Buffy wires the dependency. Nothing here invents a schema or a
//! description: values pass through, sorted by name for determinism,
//! and a schema without a usable `function.name` is dropped and counted
//! in [`AssembledContext::dropped_schemas`]. Schemas are carried as the
//! request's tool list, never pasted into the system-prompt text;
//! toolset descriptions are carried on the context and in the snapshot.
//!
//! Skills/memory injection (task 45): the frozen slot order is the
//! oracle evidence in this repo, and it has no skills slot. Memory
//! enters through slots 3–4 (`MEMORY.md` / `USER.md`, LA5). SPEC.md §11
//! says to include skills/memory only when the upstream prompt includes
//! them, so this module adds no skills injection; if the oracle gains
//! one, it lands as a slot change in `contracts.md` first.
//!
//! Pairing (task 47): [`assemble_history`] enforces the invariant at
//! assembly time — a tool result is emitted only with the tool call it
//! answers, and a tool call is emitted only when its result follows it
//! in the same group. Orphan results and unanswered calls are dropped
//! and counted, never passed on to the provider. LA8 truncation must
//! preserve the same invariant; it consumes the messages built here.
//!
//! Snapshot (task 48): [`context_snapshot`] renders an assembled context
//! in a fixed format — slot records in frozen order, tool and toolset
//! names sorted, messages in order, newlines escaped — with no
//! timestamps or randomness, so tests (and LA9's oracle diff) can
//! compare contexts byte for byte.
//!
//! Budget and truncation (LA8, tasks 49–52): [`TokenCounter`] counts a
//! context's tokens, [`enforce_budget`] drops the oldest eligible
//! history groups until the count fits the selected model's context
//! budget, and [`TruncationReport`] records exactly what was dropped
//! and why. Truncation moves in whole groups, so the pairing invariant
//! above survives it: a tool call and its results drop together or not
//! at all.

use serde_json::{json, Value};

use crate::prompt::{
    build_system_prompt, PromptInput, PromptSlot, PromptSlotKind, SlotStatus, SystemPrompt,
};

/// One toolset description for slot 6, in the shape
/// `hermes_toolsets::get_toolset_info` reports (`name`, `description`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolsetInjection {
    pub name: String,
    pub description: String,
}

/// Role of a plain-text history message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextRole {
    System,
    User,
    Assistant,
}

impl TextRole {
    fn wire_name(self) -> &'static str {
        match self {
            TextRole::System => "system",
            TextRole::User => "user",
            TextRole::Assistant => "assistant",
        }
    }
}

/// One tool call on an assistant message. `arguments` is the raw JSON
/// argument string, as providers carry it on the wire.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolCallRef {
    pub id: String,
    pub name: String,
    pub arguments: String,
}

/// One conversation message before assembly. Tool calls and their
/// results are separate messages, as the transcript stores them
/// (SPEC.md §9.3); pairing is enforced by [`assemble_history`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HistoryMessage {
    Text {
        role: TextRole,
        content: String,
    },
    /// An assistant message carrying tool calls, with optional text.
    ToolCalls {
        content: Option<String>,
        calls: Vec<ToolCallRef>,
    },
    /// A tool result answering the call with this id.
    ToolResult {
        call_id: String,
        content: String,
    },
}

impl HistoryMessage {
    fn content_chars(&self) -> usize {
        match self {
            HistoryMessage::Text { content, .. } => content.chars().count(),
            HistoryMessage::ToolCalls { content, calls } => {
                content.as_deref().unwrap_or("").chars().count()
                    + calls
                        .iter()
                        .map(|c| c.arguments.chars().count())
                        .sum::<usize>()
            }
            HistoryMessage::ToolResult { content, .. } => content.chars().count(),
        }
    }

    /// The chat wire shape for this message. Tool calls ride on an
    /// assistant message; a result is a `tool` message keyed by
    /// `tool_call_id` (SPEC.md §9.3: roles, tool calls, and tool
    /// results are preserved, never flattened).
    pub fn to_wire(&self) -> Value {
        match self {
            HistoryMessage::Text { role, content } => json!({
                "role": role.wire_name(),
                "content": content,
            }),
            HistoryMessage::ToolCalls { content, calls } => json!({
                "role": "assistant",
                "content": content,
                "tool_calls": calls.iter().map(|c| json!({
                    "id": c.id,
                    "type": "function",
                    "function": { "name": c.name, "arguments": c.arguments },
                })).collect::<Vec<_>>(),
            }),
            HistoryMessage::ToolResult { call_id, content } => json!({
                "role": "tool",
                "tool_call_id": call_id,
                "content": content,
            }),
        }
    }
}

/// The outcome of history assembly: the messages that survive, in
/// order, plus what pairing dropped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryAssembly {
    pub messages: Vec<HistoryMessage>,
    /// Results dropped because no pending call in their group matched.
    pub dropped_orphan_results: usize,
    /// Calls dropped because no result followed them in their group.
    pub dropped_unanswered_calls: usize,
}

/// Assemble conversation history with tool-call/result pairing.
///
/// A tool-call group is an assistant [`HistoryMessage::ToolCalls`]
/// message plus the maximal run of [`HistoryMessage::ToolResult`]
/// messages immediately after it. Inside a group, a call and a result
/// survive only as a pair (first result per call id wins). A result
/// outside any group is an orphan and is dropped. An assistant message
/// whose calls all go unanswered keeps its text, if it has any, as a
/// plain assistant message. Every drop is counted in the return value.
pub fn assemble_history(history: &[HistoryMessage]) -> HistoryAssembly {
    let mut messages: Vec<HistoryMessage> = Vec::new();
    let mut dropped_orphan_results = 0usize;
    let mut dropped_unanswered_calls = 0usize;

    let mut i = 0;
    while i < history.len() {
        match &history[i] {
            HistoryMessage::Text { .. } => {
                messages.push(history[i].clone());
                i += 1;
            }
            HistoryMessage::ToolResult { .. } => {
                // No group is open: results are consumed by the group
                // branch below, so a result here answers nothing.
                dropped_orphan_results += 1;
                i += 1;
            }
            HistoryMessage::ToolCalls { content, calls } => {
                // The group: this message plus the result run after it.
                let mut end = i + 1;
                let mut results: Vec<&HistoryMessage> = Vec::new();
                while end < history.len() {
                    match &history[end] {
                        HistoryMessage::ToolResult { .. } => {
                            results.push(&history[end]);
                            end += 1;
                        }
                        _ => break,
                    }
                }
                // Match calls to results; first result per id wins.
                let mut used = vec![false; results.len()];
                let mut kept_calls: Vec<ToolCallRef> = Vec::new();
                for call in calls {
                    let found = results.iter().enumerate().find_map(|(idx, r)| match r {
                        HistoryMessage::ToolResult { call_id, .. }
                            if !used[idx] && call_id == &call.id =>
                        {
                            Some(idx)
                        }
                        _ => None,
                    });
                    match found {
                        Some(idx) => {
                            used[idx] = true;
                            kept_calls.push(call.clone());
                        }
                        None => dropped_unanswered_calls += 1,
                    }
                }
                dropped_orphan_results += used.iter().filter(|u| !**u).count();

                if kept_calls.is_empty() {
                    // No pair survives: keep the text, if any, as a
                    // plain assistant message; the calls are gone.
                    if let Some(text) = content {
                        if !text.is_empty() {
                            messages.push(HistoryMessage::Text {
                                role: TextRole::Assistant,
                                content: text.clone(),
                            });
                        }
                    }
                } else {
                    messages.push(HistoryMessage::ToolCalls {
                        content: content.clone(),
                        calls: kept_calls,
                    });
                    // Matched results in the order they arrived.
                    for (idx, result) in results.iter().enumerate() {
                        if used[idx] {
                            messages.push((*result).clone());
                        }
                    }
                }
                i = end;
            }
        }
    }

    HistoryAssembly {
        messages,
        dropped_orphan_results,
        dropped_unanswered_calls,
    }
}

/// Inputs for [`assemble_context`]. Tool values come from the caller
/// (see the module docs for the registry wiring gap).
#[derive(Debug, Clone)]
pub struct ContextInput {
    /// Slots 1–5 inputs, passed to [`build_system_prompt`].
    pub prompt: PromptInput,
    /// Slot 6: toolset descriptions from the real distribution.
    pub toolsets: Vec<ToolsetInjection>,
    /// Slot 6: tool schemas in the registry `get_definitions` shape
    /// (`{"type": "function", "function": {..., "name": ...}}`).
    pub tool_schemas: Vec<Value>,
    /// Slot 7: raw conversation history, pairing not yet enforced.
    pub history: Vec<HistoryMessage>,
    /// Slot 8: the current input; becomes the final message.
    pub current_input: String,
}

/// The assembled context the loop hands to a provider: system prompt
/// (slots 1–5), tools (slot 6), paired history plus the current input
/// (slots 7–8), and the record of every slot in frozen order.
#[derive(Debug, Clone, PartialEq)]
pub struct AssembledContext {
    pub system: SystemPrompt,
    /// Toolset descriptions, sorted by name.
    pub toolsets: Vec<ToolsetInjection>,
    /// Tool schemas, sorted by `function.name`.
    pub tools: Vec<Value>,
    /// Schemas dropped for having no usable `function.name`.
    pub dropped_schemas: usize,
    pub history: HistoryAssembly,
    /// History messages followed by the current input, in order.
    pub messages: Vec<HistoryMessage>,
    /// Slot records for all eight slots, in frozen order (slot 5
    /// repeats per project file, as in [`SystemPrompt::slots`]).
    pub slots: Vec<PromptSlot>,
}

fn schema_name(schema: &Value) -> Option<&str> {
    schema
        .get("function")?
        .get("name")?
        .as_str()
        .filter(|n| !n.is_empty())
}

fn slot_record(
    kind: PromptSlotKind,
    status: SlotStatus,
    original_chars: usize,
    included_chars: usize,
) -> PromptSlot {
    PromptSlot {
        kind,
        source: None,
        status,
        original_chars,
        included_chars,
        truncated: false,
        filtered_lines: 0,
    }
}

/// Assemble the complete context in the frozen slot order.
pub fn assemble_context(input: &ContextInput) -> AssembledContext {
    let system = build_system_prompt(&input.prompt);

    // Slot 6: toolsets sorted by name; schemas sorted by function
    // name, unusable ones dropped and counted.
    let mut toolsets = input.toolsets.clone();
    toolsets.sort_by(|a, b| a.name.cmp(&b.name));
    let mut tools: Vec<Value> = Vec::new();
    let mut dropped_schemas = 0usize;
    for schema in &input.tool_schemas {
        if schema_name(schema).is_some() {
            tools.push(schema.clone());
        } else {
            dropped_schemas += 1;
        }
    }
    tools.sort_by(|a, b| {
        schema_name(a)
            .unwrap_or("")
            .cmp(schema_name(b).unwrap_or(""))
    });
    let tool_chars: usize = toolsets
        .iter()
        .map(|t| t.description.chars().count())
        .sum::<usize>()
        + tools
            .iter()
            .map(|t| t.to_string().chars().count())
            .sum::<usize>();

    // Slot 7: history with pairing enforced.
    let history = assemble_history(&input.history);
    let history_original: usize = input.history.iter().map(|m| m.content_chars()).sum();
    let history_included: usize = history.messages.iter().map(|m| m.content_chars()).sum();

    // Slot 8: the current input is the final message.
    let mut messages = history.messages.clone();
    messages.push(HistoryMessage::Text {
        role: TextRole::User,
        content: input.current_input.clone(),
    });

    let mut slots = system.slots.clone();
    slots.push(slot_record(
        PromptSlotKind::ToolSchemas,
        if toolsets.is_empty() && tools.is_empty() {
            SlotStatus::Empty
        } else {
            SlotStatus::Loaded
        },
        tool_chars,
        tool_chars,
    ));
    slots.push(slot_record(
        PromptSlotKind::History,
        if history.messages.is_empty() {
            SlotStatus::Empty
        } else {
            SlotStatus::Loaded
        },
        history_original,
        history_included,
    ));
    slots.push(slot_record(
        PromptSlotKind::CurrentInput,
        if input.current_input.is_empty() {
            SlotStatus::Empty
        } else {
            SlotStatus::Loaded
        },
        input.current_input.chars().count(),
        input.current_input.chars().count(),
    ));

    AssembledContext {
        system,
        toolsets,
        tools,
        dropped_schemas,
        history,
        messages,
        slots,
    }
}

fn slot_kind_name(kind: PromptSlotKind) -> &'static str {
    match kind {
        PromptSlotKind::BaseIdentity => "base-identity",
        PromptSlotKind::Soul => "soul",
        PromptSlotKind::Memory => "memory",
        PromptSlotKind::User => "user",
        PromptSlotKind::ProjectRules => "project-rules",
        PromptSlotKind::ToolSchemas => "tool-schemas",
        PromptSlotKind::History => "history",
        PromptSlotKind::CurrentInput => "current-input",
    }
}

fn slot_status_name(status: SlotStatus) -> &'static str {
    match status {
        SlotStatus::Loaded => "loaded",
        SlotStatus::Missing => "missing",
        SlotStatus::Empty => "empty",
        SlotStatus::InvalidUtf8 => "invalid-utf8",
        SlotStatus::Binary => "binary",
        SlotStatus::Unreadable => "unreadable",
    }
}

fn escape(text: &str) -> String {
    text.replace('\\', "\\\\").replace('\n', "\\n")
}

fn snapshot_message(message: &HistoryMessage) -> String {
    match message {
        HistoryMessage::Text { role, content } => {
            format!("{}: {}", role.wire_name(), escape(content))
        }
        HistoryMessage::ToolCalls { content, calls } => {
            let calls: Vec<String> = calls
                .iter()
                .map(|c| format!("{}={}({})", c.id, c.name, escape(&c.arguments)))
                .collect();
            match content {
                Some(text) => format!(
                    "assistant: {} | tool_calls: {}",
                    escape(text),
                    calls.join(", ")
                ),
                None => format!("assistant tool_calls: {}", calls.join(", ")),
            }
        }
        HistoryMessage::ToolResult { call_id, content } => {
            format!("tool result for {}: {}", call_id, escape(content))
        }
    }
}

/// Render an assembled context as a deterministic snapshot (task 48):
/// fixed layout, slot records in frozen order, tool and toolset names
/// sorted, no timestamps or randomness. The fixture LA9 diffs against
/// the oracle.
pub fn context_snapshot(context: &AssembledContext) -> String {
    let mut out = String::new();
    for slot in &context.slots {
        out.push_str(&format!(
            "slot {} status={} chars={}\n",
            slot_kind_name(slot.kind),
            slot_status_name(slot.status),
            slot.included_chars
        ));
    }
    let tool_names: Vec<&str> = context
        .tools
        .iter()
        .filter_map(|t| schema_name(t))
        .collect();
    out.push_str(&format!("tools: {}\n", tool_names.join(", ")));
    let toolset_names: Vec<&str> = context.toolsets.iter().map(|t| t.name.as_str()).collect();
    out.push_str(&format!("toolsets: {}\n", toolset_names.join(", ")));
    out.push_str(&format!(
        "dropped: schemas={} orphan-results={} unanswered-calls={}\n",
        context.dropped_schemas,
        context.history.dropped_orphan_results,
        context.history.dropped_unanswered_calls
    ));
    out.push_str("system:\n");
    out.push_str(&context.system.text);
    out.push_str("\nmessages:\n");
    for (idx, message) in context.messages.iter().enumerate() {
        out.push_str(&format!("[{}] {}\n", idx, snapshot_message(message)));
    }
    out
}

/// Token counter for the selected model (task 49).
///
/// The workspace carries no model tokenizer (no BPE crate exists in
/// `Cargo.toml`/`Cargo.lock`), so counting uses the one estimator the
/// repo documents: `hermes_jev::compaction::estimate_tokens`, the
/// tokenizer-free estimate ported from upstream's fast-jev-compaction.
/// It prices a word at one token plus one per six extra letters, a
/// digit at half a token, and any other symbol at 0.9, and its own doc
/// states it errs high. What it counts here is message *content*: text
/// bodies, tool-call names and argument strings, and tool-result
/// bodies. What it does not count: role names, tool-call ids, and wire
/// JSON framing. A provider's own BPE count for the same text can
/// differ in either direction for symbol-dense content; for prose the
/// estimate runs high, which is the safe side for a budget gate. When a
/// real per-model tokenizer lands in the workspace, it replaces
/// [`TokenCounter::count_text`] and every caller keeps its shape.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TokenCounter {
    model: String,
}

impl TokenCounter {
    pub fn new(model: impl Into<String>) -> Self {
        TokenCounter {
            model: model.into(),
        }
    }

    /// The model this counter was selected for.
    pub fn model(&self) -> &str {
        &self.model
    }

    /// Estimated tokens in one text body.
    pub fn count_text(&self, text: &str) -> usize {
        hermes_jev::compaction::estimate_tokens(text)
    }

    /// Estimated tokens in one message's content.
    pub fn count_message(&self, message: &HistoryMessage) -> usize {
        match message {
            HistoryMessage::Text { content, .. } => self.count_text(content),
            HistoryMessage::ToolCalls { content, calls } => {
                self.count_text(content.as_deref().unwrap_or(""))
                    + calls
                        .iter()
                        .map(|c| self.count_text(&c.name) + self.count_text(&c.arguments))
                        .sum::<usize>()
            }
            HistoryMessage::ToolResult { content, .. } => self.count_text(content),
        }
    }

    /// Estimated tokens in a message list's content.
    pub fn count_messages(&self, messages: &[HistoryMessage]) -> usize {
        messages.iter().map(|m| self.count_message(m)).sum()
    }

    /// Estimated tokens for a whole assembled context, split by part.
    pub fn count_context(&self, context: &AssembledContext) -> ContextTokenCount {
        let system = self.count_text(&context.system.text);
        let tools = context
            .toolsets
            .iter()
            .map(|t| self.count_text(&t.description))
            .sum::<usize>()
            + context
                .tools
                .iter()
                .map(|t| self.count_text(&t.to_string()))
                .sum::<usize>();
        let messages = self.count_messages(&context.messages);
        ContextTokenCount {
            system,
            tools,
            messages,
            total: system + tools + messages,
        }
    }
}

/// A [`TokenCounter::count_context`] result, split by context part.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ContextTokenCount {
    pub system: usize,
    pub tools: usize,
    pub messages: usize,
    pub total: usize,
}

/// The context budget for one provider call (task 50).
///
/// `context_length` is the selected model's context length in tokens,
/// as the caller resolved it from config (`model.context_length`) or
/// the provider catalog; `reserved_output` is the output allowance the
/// caller plans to request (the profile's max-token value). Neither
/// number is invented here: with no known context length there is no
/// budget to enforce, and the caller must not call
/// [`enforce_budget`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ContextBudget {
    pub context_length: usize,
    pub reserved_output: usize,
}

impl ContextBudget {
    pub fn new(context_length: usize, reserved_output: usize) -> Self {
        ContextBudget {
            context_length,
            reserved_output,
        }
    }

    /// Tokens available to the input (system, tools, and messages).
    pub fn input_limit(&self) -> usize {
        self.context_length.saturating_sub(self.reserved_output)
    }
}

/// Why one history group was truncated (task 52).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TruncationReason {
    /// The context was over the input budget; groups drop oldest
    /// first until it fits.
    OverBudget,
}

impl std::fmt::Display for TruncationReason {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            TruncationReason::OverBudget => write!(f, "over context budget"),
        }
    }
}

/// One dropped history group in a [`TruncationReport`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TruncatedGroup {
    /// Index of the group's first message in the original list.
    pub first_index: usize,
    /// Messages in the group (a tool-call group counts its results).
    pub message_count: usize,
    /// Estimated tokens the group carried.
    pub tokens: usize,
    pub reason: TruncationReason,
}

/// The truncation record (task 52): the budget applied, the token
/// totals before and after, and every dropped group with its reason.
/// Deterministic for a given input: same context, counter, and budget
/// always produce the same report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TruncationReport {
    /// The model the counter was selected for.
    pub model: String,
    /// The input limit enforced (see [`ContextBudget::input_limit`]).
    pub input_limit: usize,
    /// Total estimated tokens before truncation (fixed + messages).
    pub tokens_before: usize,
    /// Total estimated tokens after truncation.
    pub tokens_after: usize,
    /// Dropped groups, oldest first.
    pub dropped_groups: Vec<TruncatedGroup>,
}

impl TruncationReport {
    pub fn truncated(&self) -> bool {
        !self.dropped_groups.is_empty()
    }

    pub fn dropped_messages(&self) -> usize {
        self.dropped_groups.iter().map(|g| g.message_count).sum()
    }

    pub fn dropped_tokens(&self) -> usize {
        self.dropped_groups.iter().map(|g| g.tokens).sum()
    }
}

/// The result of [`enforce_budget`]: the surviving messages plus the
/// report of what was dropped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BudgetOutcome {
    pub messages: Vec<HistoryMessage>,
    pub report: TruncationReport,
}

/// Budget enforcement failure (task 50): even after every eligible
/// history group was dropped, the context is still over the input
/// limit. The caller must not send the request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BudgetError {
    OverBudget {
        /// Estimated tokens remaining after all eligible drops.
        tokens: usize,
        /// The input limit that had to be met.
        limit: usize,
        /// Tokens in fixed content (system prompt and tools) that
        /// truncation can never drop.
        fixed_tokens: usize,
    },
}

impl std::fmt::Display for BudgetError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            BudgetError::OverBudget {
                tokens,
                limit,
                fixed_tokens,
            } => write!(
                f,
                "context needs {tokens} tokens after dropping all eligible history, \
                 over the {limit} token input limit ({fixed_tokens} tokens are fixed \
                 system/tool content)"
            ),
        }
    }
}

impl std::error::Error for BudgetError {}

/// Split messages into truncation groups: a text message alone, or a
/// tool-call message plus the run of tool results after it — the same
/// grouping [`assemble_history`] enforces. Returns (first index,
/// message count) per group.
fn message_groups(messages: &[HistoryMessage]) -> Vec<(usize, usize)> {
    let mut groups = Vec::new();
    let mut i = 0;
    while i < messages.len() {
        if matches!(messages[i], HistoryMessage::ToolCalls { .. }) {
            let mut end = i + 1;
            while end < messages.len() && matches!(messages[end], HistoryMessage::ToolResult { .. })
            {
                end += 1;
            }
            groups.push((i, end - i));
            i = end;
        } else {
            groups.push((i, 1));
            i += 1;
        }
    }
    groups
}

/// Enforce the context budget before the provider call (tasks 50–51).
///
/// `fixed_tokens` is the estimated cost of content truncation may
/// never drop (system prompt plus tools, from
/// [`TokenCounter::count_context`]); `messages` is the assembled
/// message list (history plus the current input last). Groups drop
/// from the oldest eligible end until fixed + surviving messages fit
/// [`ContextBudget::input_limit`]. Never eligible: a leading system
/// text message, and the final group, which carries the current input.
/// A tool-call group drops whole or not at all, so no tool result is
/// ever orphaned. If the protected content alone is over the limit,
/// this returns [`BudgetError::OverBudget`] and nothing is sent.
pub fn enforce_budget(
    messages: &[HistoryMessage],
    fixed_tokens: usize,
    counter: &TokenCounter,
    budget: &ContextBudget,
) -> Result<BudgetOutcome, BudgetError> {
    let limit = budget.input_limit();
    let groups = message_groups(messages);
    let group_tokens: Vec<usize> = groups
        .iter()
        .map(|&(start, len)| counter.count_messages(&messages[start..start + len]))
        .collect();
    let tokens_before = fixed_tokens + group_tokens.iter().sum::<usize>();

    let protected = |group_idx: usize| -> bool {
        if group_idx + 1 == groups.len() {
            return true; // the final group carries the current input
        }
        let (start, _) = groups[group_idx];
        group_idx == 0
            && matches!(
                messages[start],
                HistoryMessage::Text {
                    role: TextRole::System,
                    ..
                }
            )
    };

    let mut total = tokens_before;
    let mut dropped: Vec<bool> = vec![false; groups.len()];
    let mut dropped_groups: Vec<TruncatedGroup> = Vec::new();
    for (idx, &(start, len)) in groups.iter().enumerate() {
        if total <= limit {
            break;
        }
        if protected(idx) {
            continue;
        }
        dropped[idx] = true;
        total -= group_tokens[idx];
        dropped_groups.push(TruncatedGroup {
            first_index: start,
            message_count: len,
            tokens: group_tokens[idx],
            reason: TruncationReason::OverBudget,
        });
    }
    if total > limit {
        return Err(BudgetError::OverBudget {
            tokens: total,
            limit,
            fixed_tokens,
        });
    }

    let mut surviving: Vec<HistoryMessage> = Vec::new();
    for (idx, &(start, len)) in groups.iter().enumerate() {
        if !dropped[idx] {
            surviving.extend_from_slice(&messages[start..start + len]);
        }
    }
    Ok(BudgetOutcome {
        messages: surviving,
        report: TruncationReport {
            model: counter.model().to_string(),
            input_limit: limit,
            tokens_before,
            tokens_after: total,
            dropped_groups,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prompt::SLOT_ORDER;
    use std::fs;
    use std::path::Path;

    fn schema(name: &str) -> Value {
        // The registry `get_definitions` shape: the tool's schema with
        // `name` inserted, wrapped as a function definition.
        json!({
            "type": "function",
            "function": {
                "name": name,
                "description": format!("{name} description"),
                "parameters": {"type": "object", "properties": {}},
            },
        })
    }

    fn prompt_input(home: &Path, cwd: &Path) -> PromptInput {
        PromptInput {
            home: home.to_path_buf(),
            cwd: cwd.to_path_buf(),
            base_identity: "You are the test identity.".to_string(),
            memory_char_limit: 1_000,
            user_char_limit: 1_000,
            file_char_limit: 1_000,
        }
    }

    fn input(home: &Path, cwd: &Path) -> ContextInput {
        ContextInput {
            prompt: prompt_input(home, cwd),
            toolsets: Vec::new(),
            tool_schemas: Vec::new(),
            history: Vec::new(),
            current_input: "What changed?".to_string(),
        }
    }

    fn call(id: &str, name: &str) -> ToolCallRef {
        ToolCallRef {
            id: id.to_string(),
            name: name.to_string(),
            arguments: "{}".to_string(),
        }
    }

    fn result(id: &str, content: &str) -> HistoryMessage {
        HistoryMessage::ToolResult {
            call_id: id.to_string(),
            content: content.to_string(),
        }
    }

    fn text(role: TextRole, content: &str) -> HistoryMessage {
        HistoryMessage::Text {
            role,
            content: content.to_string(),
        }
    }

    #[test]
    fn schemas_are_sorted_by_name_and_unusable_ones_dropped() {
        let td = tempfile::TempDir::new().unwrap();
        let mut inp = input(td.path(), td.path());
        inp.tool_schemas = vec![
            schema("terminal"),
            json!({"type": "function", "function": {"description": "no name"}}),
            schema("read_file"),
            json!("not an object"),
        ];
        let ctx = assemble_context(&inp);
        let names: Vec<&str> = ctx.tools.iter().filter_map(schema_name).collect();
        assert_eq!(names, ["read_file", "terminal"]);
        assert_eq!(ctx.dropped_schemas, 2);
        let slot = ctx
            .slots
            .iter()
            .find(|s| s.kind == PromptSlotKind::ToolSchemas)
            .unwrap();
        assert_eq!(slot.status, SlotStatus::Loaded);
    }

    #[test]
    fn toolsets_are_sorted_by_name() {
        let td = tempfile::TempDir::new().unwrap();
        let mut inp = input(td.path(), td.path());
        inp.toolsets = vec![
            ToolsetInjection {
                name: "web".to_string(),
                description: "Web tools.".to_string(),
            },
            ToolsetInjection {
                name: "core".to_string(),
                description: "Core tools.".to_string(),
            },
        ];
        let ctx = assemble_context(&inp);
        let names: Vec<&str> = ctx.toolsets.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, ["core", "web"]);
    }

    #[test]
    fn plain_history_keeps_roles_and_order() {
        let history = vec![
            text(TextRole::User, "first question"),
            text(TextRole::Assistant, "first answer"),
            text(TextRole::User, "second question"),
        ];
        let out = assemble_history(&history);
        assert_eq!(out.messages, history);
        assert_eq!(out.dropped_orphan_results, 0);
        assert_eq!(out.dropped_unanswered_calls, 0);
    }

    #[test]
    fn orphan_results_are_dropped_wherever_they_appear() {
        let history = vec![
            result("c1", "stray at start"),
            text(TextRole::User, "question"),
            result("c2", "stray after user"),
            text(TextRole::Assistant, "answer"),
            result("c3", "stray at end"),
        ];
        let out = assemble_history(&history);
        assert_eq!(out.dropped_orphan_results, 3);
        assert_eq!(
            out.messages,
            [
                text(TextRole::User, "question"),
                text(TextRole::Assistant, "answer"),
            ]
        );
    }

    #[test]
    fn paired_group_survives_intact() {
        let history = vec![
            text(TextRole::User, "check the file"),
            HistoryMessage::ToolCalls {
                content: Some("Reading it.".to_string()),
                calls: vec![call("c1", "read_file"), call("c2", "terminal")],
            },
            result("c2", "terminal output"),
            result("c1", "file contents"),
            text(TextRole::Assistant, "Done."),
        ];
        let out = assemble_history(&history);
        assert_eq!(out.messages, history);
        assert_eq!(out.dropped_orphan_results, 0);
        assert_eq!(out.dropped_unanswered_calls, 0);
    }

    #[test]
    fn unknown_and_duplicate_results_in_a_group_are_dropped() {
        let history = vec![
            HistoryMessage::ToolCalls {
                content: None,
                calls: vec![call("c1", "read_file")],
            },
            result("c9", "answers a call that was never made"),
            result("c1", "the real result"),
            result("c1", "a duplicate"),
        ];
        // The duplicate lands outside the group run only if something
        // follows; here all three results are in the group run: c9 is
        // unknown, the second c1 is a duplicate. Both drop.
        let out = assemble_history(&history);
        assert_eq!(out.dropped_orphan_results, 2);
        assert_eq!(out.dropped_unanswered_calls, 0);
        assert_eq!(
            out.messages,
            [
                HistoryMessage::ToolCalls {
                    content: None,
                    calls: vec![call("c1", "read_file")],
                },
                result("c1", "the real result"),
            ]
        );
    }

    #[test]
    fn unanswered_calls_are_stripped_and_text_is_kept() {
        let history = vec![
            HistoryMessage::ToolCalls {
                content: Some("Let me look.".to_string()),
                calls: vec![call("c1", "read_file"), call("c2", "terminal")],
            },
            result("c1", "file contents"),
            text(TextRole::User, "next question"),
        ];
        let out = assemble_history(&history);
        assert_eq!(out.dropped_unanswered_calls, 1);
        assert_eq!(
            out.messages,
            [
                HistoryMessage::ToolCalls {
                    content: Some("Let me look.".to_string()),
                    calls: vec![call("c1", "read_file")],
                },
                result("c1", "file contents"),
                text(TextRole::User, "next question"),
            ]
        );
    }

    #[test]
    fn fully_unanswered_group_keeps_only_its_text() {
        let history = vec![
            HistoryMessage::ToolCalls {
                content: Some("Trying.".to_string()),
                calls: vec![call("c1", "read_file")],
            },
            text(TextRole::User, "never mind"),
        ];
        let out = assemble_history(&history);
        assert_eq!(out.dropped_unanswered_calls, 1);
        assert_eq!(
            out.messages,
            [
                text(TextRole::Assistant, "Trying."),
                text(TextRole::User, "never mind"),
            ]
        );
    }

    #[test]
    fn fully_unanswered_group_without_text_disappears() {
        let history = vec![
            HistoryMessage::ToolCalls {
                content: None,
                calls: vec![call("c1", "read_file")],
            },
            text(TextRole::User, "hello"),
        ];
        let out = assemble_history(&history);
        assert_eq!(out.dropped_unanswered_calls, 1);
        assert_eq!(out.messages, [text(TextRole::User, "hello")]);
    }

    #[test]
    fn a_result_separated_from_its_call_by_a_user_message_is_an_orphan() {
        let history = vec![
            HistoryMessage::ToolCalls {
                content: None,
                calls: vec![call("c1", "read_file")],
            },
            text(TextRole::User, "interrupt"),
            result("c1", "too late"),
        ];
        let out = assemble_history(&history);
        // The call goes unanswered (its group is empty) and the late
        // result is an orphan: neither side reaches the provider.
        assert_eq!(out.dropped_unanswered_calls, 1);
        assert_eq!(out.dropped_orphan_results, 1);
        assert_eq!(out.messages, [text(TextRole::User, "interrupt")]);
    }

    #[test]
    fn current_input_is_the_final_message_and_slots_follow_the_frozen_order() {
        let td = tempfile::TempDir::new().unwrap();
        let mut inp = input(td.path(), td.path());
        inp.history = vec![text(TextRole::User, "earlier")];
        let ctx = assemble_context(&inp);
        assert_eq!(
            ctx.messages.last(),
            Some(&text(TextRole::User, "What changed?"))
        );
        // Every slot kind in the record appears in SLOT_ORDER order.
        let positions: Vec<usize> = ctx
            .slots
            .iter()
            .map(|s| SLOT_ORDER.iter().position(|k| *k == s.kind).unwrap())
            .collect();
        assert!(positions.windows(2).all(|w| w[0] <= w[1]));
        let kinds: Vec<PromptSlotKind> = ctx.slots.iter().map(|s| s.kind).collect();
        assert_eq!(
            kinds,
            [
                PromptSlotKind::BaseIdentity,
                PromptSlotKind::Soul,
                PromptSlotKind::Memory,
                PromptSlotKind::User,
                PromptSlotKind::ToolSchemas,
                PromptSlotKind::History,
                PromptSlotKind::CurrentInput,
            ]
        );
    }

    #[test]
    fn wire_shape_preserves_calls_and_results() {
        let calls = HistoryMessage::ToolCalls {
            content: None,
            calls: vec![call("c1", "read_file")],
        };
        assert_eq!(
            calls.to_wire(),
            json!({
                "role": "assistant",
                "content": null,
                "tool_calls": [{
                    "id": "c1",
                    "type": "function",
                    "function": {"name": "read_file", "arguments": "{}"},
                }],
            })
        );
        assert_eq!(
            result("c1", "contents").to_wire(),
            json!({"role": "tool", "tool_call_id": "c1", "content": "contents"})
        );
    }

    #[test]
    fn snapshot_is_deterministic_across_input_orderings() {
        let td = tempfile::TempDir::new().unwrap();
        let home = td.path().join("home");
        fs::create_dir_all(home.join("memories")).unwrap();
        fs::write(home.join("memories").join("MEMORY.md"), "Memory text.").unwrap();

        let mut a = input(&home, td.path());
        a.toolsets = vec![
            ToolsetInjection {
                name: "web".to_string(),
                description: "Web tools.".to_string(),
            },
            ToolsetInjection {
                name: "core".to_string(),
                description: "Core tools.".to_string(),
            },
        ];
        a.tool_schemas = vec![schema("terminal"), schema("read_file")];
        a.history = vec![
            text(TextRole::User, "check the file"),
            HistoryMessage::ToolCalls {
                content: None,
                calls: vec![call("c1", "read_file")],
            },
            result("c1", "file contents"),
        ];

        let mut b = input(&home, td.path());
        b.toolsets = a.toolsets.iter().rev().cloned().collect();
        b.tool_schemas = a.tool_schemas.iter().rev().cloned().collect();
        b.history = a.history.clone();

        let snap_a = context_snapshot(&assemble_context(&a));
        let snap_b = context_snapshot(&assemble_context(&b));
        assert_eq!(snap_a, snap_b);
        // Building twice from the same input is byte-identical too.
        assert_eq!(snap_a, context_snapshot(&assemble_context(&a)));
    }

    #[test]
    fn snapshot_fixture_is_exact() {
        let td = tempfile::TempDir::new().unwrap();
        let mut inp = input(td.path(), td.path());
        inp.tool_schemas = vec![schema("read_file")];
        inp.history = vec![
            text(TextRole::User, "check the file"),
            HistoryMessage::ToolCalls {
                content: None,
                calls: vec![call("c1", "read_file")],
            },
            result("c1", "file contents"),
        ];
        let snap = context_snapshot(&assemble_context(&inp));
        let expected = "\
slot base-identity status=loaded chars=26
slot soul status=missing chars=0
slot memory status=missing chars=0
slot user status=missing chars=0
slot tool-schemas status=loaded chars=136
slot history status=loaded chars=29
slot current-input status=loaded chars=13
tools: read_file
toolsets:\x20
dropped: schemas=0 orphan-results=0 unanswered-calls=0
system:
You are the test identity.
messages:
[0] user: check the file
[1] assistant tool_calls: c1=read_file({})
[2] tool result for c1: file contents
[3] user: What changed?
";
        assert_eq!(snap, expected);
    }

    #[test]
    fn every_slot_is_exercised_in_one_full_context() {
        // Task 55: one fixture with content in all eight slots. The
        // slot record lists every kind exactly once, in frozen order,
        // all Loaded, and the snapshot carries a line per slot.
        let td = tempfile::TempDir::new().unwrap();
        let home = td.path().join("home");
        let proj = td.path().join("proj");
        fs::create_dir_all(home.join("memories")).unwrap();
        fs::write(home.join("SOUL.md"), "Soul text.").unwrap();
        fs::write(home.join("memories").join("MEMORY.md"), "Memory text.").unwrap();
        fs::write(home.join("memories").join("USER.md"), "User text.").unwrap();
        fs::create_dir_all(&proj).unwrap();
        fs::write(proj.join("AGENTS.md"), "Root rules.").unwrap();
        fs::create_dir_all(proj.join(".git")).unwrap();

        let mut inp = input(&home, &proj);
        inp.toolsets = vec![ToolsetInjection {
            name: "core".to_string(),
            description: "Core tools.".to_string(),
        }];
        inp.tool_schemas = vec![schema("read_file")];
        inp.history = vec![
            text(TextRole::User, "check the file"),
            HistoryMessage::ToolCalls {
                content: None,
                calls: vec![call("c1", "read_file")],
            },
            result("c1", "file contents"),
        ];
        let ctx = assemble_context(&inp);
        let kinds: Vec<PromptSlotKind> = ctx.slots.iter().map(|s| s.kind).collect();
        assert_eq!(kinds, SLOT_ORDER);
        assert!(ctx.slots.iter().all(|s| s.status == SlotStatus::Loaded));
        let snap = context_snapshot(&ctx);
        for name in [
            "base-identity",
            "soul",
            "memory",
            "user",
            "project-rules",
            "tool-schemas",
            "history",
            "current-input",
        ] {
            assert!(
                snap.contains(&format!("slot {name} status=loaded")),
                "snapshot missing slot {name}:\n{snap}"
            );
        }
        assert!(snap.contains("tools: read_file"));
        assert!(snap.contains("toolsets: core"));
    }

    #[test]
    fn redaction_holds_in_snapshot_and_debug_output() {
        // Task 57: secrets planted in file-loaded slots never reach
        // the context snapshot or the Debug rendering of the
        // assembled context — the two surfaces LA9's evidence and a
        // caller's logging would print.
        let td = tempfile::TempDir::new().unwrap();
        let home = td.path().join("home");
        let proj = td.path().join("proj");
        fs::create_dir_all(home.join("memories")).unwrap();
        fs::write(
            home.join("SOUL.md"),
            "Soul line.\nservice_password = soulsecretvalue1\n",
        )
        .unwrap();
        fs::create_dir_all(&proj).unwrap();
        fs::write(
            proj.join("AGENTS.md"),
            "Rules line.\nOPENAI_API_KEY=sk-agentssecret00000\n",
        )
        .unwrap();
        fs::create_dir_all(proj.join(".git")).unwrap();

        let inp = input(&home, &proj);
        let ctx = assemble_context(&inp);
        for surface in [context_snapshot(&ctx), format!("{:?}", ctx)] {
            assert!(!surface.contains("soulsecretvalue1"), "{surface}");
            assert!(!surface.contains("sk-agentssecret00000"), "{surface}");
        }
        assert!(ctx.system.text.contains("Soul line."));
        assert!(ctx.system.text.contains("Rules line."));
    }

    /// `n` one-token words: the repo estimator prices each short word
    /// at one token and whitespace at zero.
    fn words(n: usize) -> String {
        vec!["word"; n].join(" ")
    }

    fn counter() -> TokenCounter {
        TokenCounter::new("test-model")
    }

    #[test]
    fn counter_uses_the_repo_estimator() {
        let c = counter();
        assert_eq!(c.model(), "test-model");
        // Same values the hermes-jev parity tests pin for the
        // estimator this counter delegates to.
        assert_eq!(c.count_text("abcdefg"), 2);
        assert_eq!(c.count_text(""), 0);
        assert_eq!(c.count_text(&words(10)), 10);
    }

    #[test]
    fn counter_counts_tool_call_names_arguments_and_results() {
        let c = counter();
        let calls = HistoryMessage::ToolCalls {
            content: None,
            calls: vec![ToolCallRef {
                id: "c1".to_string(),
                name: words(2),
                arguments: words(3),
            }],
        };
        assert_eq!(c.count_message(&calls), 5);
        assert_eq!(c.count_message(&result("c1", &words(4))), 4);
    }

    #[test]
    fn count_context_splits_system_tools_and_messages() {
        let td = tempfile::TempDir::new().unwrap();
        let mut inp = input(td.path(), td.path());
        inp.tool_schemas = vec![schema("read_file")];
        let ctx = assemble_context(&inp);
        let count = counter().count_context(&ctx);
        assert_eq!(count.system, counter().count_text(&ctx.system.text));
        assert!(count.tools > 0);
        assert_eq!(count.messages, counter().count_messages(&ctx.messages));
        assert_eq!(count.total, count.system + count.tools + count.messages);
    }

    #[test]
    fn budget_under_limit_keeps_everything_and_reports_no_truncation() {
        let messages = vec![
            text(TextRole::User, &words(5)),
            text(TextRole::Assistant, &words(5)),
            text(TextRole::User, &words(5)),
        ];
        let budget = ContextBudget::new(1_000, 100);
        let out = enforce_budget(&messages, 10, &counter(), &budget).unwrap();
        assert_eq!(out.messages, messages);
        assert!(!out.report.truncated());
        assert_eq!(out.report.input_limit, 900);
        assert_eq!(out.report.tokens_before, 25);
        assert_eq!(out.report.tokens_after, 25);
    }

    #[test]
    fn truncation_drops_oldest_groups_first_and_keeps_the_current_input() {
        // 4 groups of 10 tokens each; limit fits fixed 0 + 2 groups.
        let messages = vec![
            text(TextRole::User, &words(10)),
            text(TextRole::Assistant, &words(10)),
            text(TextRole::User, &words(10)),
            text(TextRole::User, &words(10)),
        ];
        let budget = ContextBudget::new(20, 0);
        let out = enforce_budget(&messages, 0, &counter(), &budget).unwrap();
        assert_eq!(out.messages, messages[2..]);
        assert_eq!(out.report.tokens_before, 40);
        assert_eq!(out.report.tokens_after, 20);
        assert_eq!(out.report.dropped_messages(), 2);
        assert_eq!(out.report.dropped_tokens(), 20);
        let dropped: Vec<usize> = out
            .report
            .dropped_groups
            .iter()
            .map(|g| g.first_index)
            .collect();
        assert_eq!(dropped, [0, 1]);
        assert!(out
            .report
            .dropped_groups
            .iter()
            .all(|g| g.reason == TruncationReason::OverBudget));
    }

    #[test]
    fn truncation_never_splits_a_tool_group() {
        let pair = vec![
            HistoryMessage::ToolCalls {
                content: None,
                // Name priced at 2 tokens by the estimator, empty
                // arguments at 0: the pair costs 2 + 10 = 12 total.
                calls: vec![ToolCallRef {
                    id: "c1".to_string(),
                    name: "readfile".to_string(),
                    arguments: String::new(),
                }],
            },
            result("c1", &words(10)),
        ];
        let mut messages = vec![text(TextRole::User, &words(10))];
        messages.extend(pair.iter().cloned());
        messages.push(text(TextRole::User, &words(5)));
        // Total 10 + (0 + 2 + 10) + 5 = 27; limit 17 fits the pair and
        // the current input only if the oldest text drops.
        let out = enforce_budget(&messages, 0, &counter(), &ContextBudget::new(17, 0)).unwrap();
        let mut expected = pair.clone();
        expected.push(text(TextRole::User, &words(5)));
        assert_eq!(out.messages, expected);
        // Tighten to 5: only the current input can stay; the pair must
        // drop whole, leaving no orphan result behind.
        let out = enforce_budget(&messages, 0, &counter(), &ContextBudget::new(5, 0)).unwrap();
        assert_eq!(out.messages, [text(TextRole::User, &words(5))]);
        assert_eq!(out.report.dropped_messages(), 3);
    }

    #[test]
    fn truncation_protects_a_leading_system_message() {
        let messages = vec![
            text(TextRole::System, &words(10)),
            text(TextRole::User, &words(10)),
            text(TextRole::User, &words(10)),
        ];
        let out = enforce_budget(&messages, 0, &counter(), &ContextBudget::new(20, 0)).unwrap();
        assert_eq!(out.messages, [messages[0].clone(), messages[2].clone()]);
        assert_eq!(out.report.dropped_groups[0].first_index, 1);
    }

    #[test]
    fn protected_content_alone_over_budget_is_an_error_not_a_send() {
        let messages = vec![
            text(TextRole::System, &words(10)),
            text(TextRole::User, &words(10)),
        ];
        let err = enforce_budget(&messages, 0, &counter(), &ContextBudget::new(15, 0)).unwrap_err();
        assert_eq!(
            err,
            BudgetError::OverBudget {
                tokens: 20,
                limit: 15,
                fixed_tokens: 0,
            }
        );
    }

    #[test]
    fn fixed_content_alone_over_budget_is_an_error() {
        let messages = vec![text(TextRole::User, &words(5))];
        let err =
            enforce_budget(&messages, 50, &counter(), &ContextBudget::new(40, 0)).unwrap_err();
        assert_eq!(
            err,
            BudgetError::OverBudget {
                tokens: 55,
                limit: 40,
                fixed_tokens: 50,
            }
        );
    }

    #[test]
    fn truncation_is_deterministic() {
        let messages = vec![
            text(TextRole::User, &words(10)),
            text(TextRole::Assistant, &words(10)),
            text(TextRole::User, &words(10)),
        ];
        let budget = ContextBudget::new(10, 0);
        let a = enforce_budget(&messages, 0, &counter(), &budget).unwrap();
        let b = enforce_budget(&messages, 0, &counter(), &budget).unwrap();
        assert_eq!(a, b);
    }
}
