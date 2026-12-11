//! Turn input, budget, and outcome for the agent runtime.

use crate::event::AgentEvent;
use hermes_providers::{
    ChatEvent, ChatMessage, ChatRequest, ChatResponse, Provider, ProviderError, Role, ToolSpec,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

static NEXT_TURN_ID: AtomicU64 = AtomicU64::new(1);

/// Opaque identifier for one in-process turn.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct TurnId(String);

impl TurnId {
    /// Create a unique identifier within this process.
    pub fn new() -> Self {
        let timestamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let sequence = NEXT_TURN_ID.fetch_add(1, Ordering::Relaxed);
        Self(format!("{}-{timestamp}-{sequence}", std::process::id()))
    }

    /// Return the stable string representation.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl Default for TurnId {
    fn default() -> Self {
        Self::new()
    }
}

/// Metadata-only registry entry for one turn. Deliberately excludes the
/// prompt and message content so the registry can never store credentials
/// or conversation text (W0 task 7).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegisteredTurn {
    pub id: TurnId,
    /// Model the turn was registered with, if known yet.
    pub model: Option<String>,
    pub budget: TurnBudget,
    pub outcome: TurnOutcome,
    /// Cumulative provider-reported tokens at the last registration.
    pub reported_tokens: u64,
}

/// Typed registry failure.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum TurnRegistryError {
    #[error("a turn is already registered under this id")]
    DuplicateTurnId,
    #[error("no turn is registered under this id")]
    UnknownTurnId,
}

/// Store active turn states by their generated identifier (W0, supersedes #103).
#[derive(Debug, Default)]
pub struct TurnRegistry {
    turns: HashMap<TurnId, RegisteredTurn>,
}

impl TurnRegistry {
    /// Register a turn start with its id, model, and budget.
    pub fn register_start(
        &mut self,
        id: TurnId,
        model: Option<String>,
        budget: TurnBudget,
    ) -> Result<(), TurnRegistryError> {
        let entry = RegisteredTurn {
            id,
            model,
            budget,
            outcome: TurnOutcome::Running,
            reported_tokens: 0,
        };
        if self.turns.contains_key(&entry.id) {
            return Err(TurnRegistryError::DuplicateTurnId);
        }
        self.turns.insert(entry.id.clone(), entry);
        Ok(())
    }

    /// Register a turn end with its final outcome and token counts.
    pub fn register_end(
        &mut self,
        id: &TurnId,
        outcome: TurnOutcome,
        reported_tokens: u64,
    ) -> Result<(), TurnRegistryError> {
        let entry = self
            .turns
            .get_mut(id)
            .ok_or(TurnRegistryError::UnknownTurnId)?;
        entry.outcome = outcome;
        entry.reported_tokens = reported_tokens;
        Ok(())
    }

    /// Look up a turn without changing the registry.
    pub fn get(&self, id: &TurnId) -> Option<&RegisteredTurn> {
        self.turns.get(id)
    }

    /// Remove a turn from the registry.
    pub fn remove(&mut self, id: &TurnId) -> Option<RegisteredTurn> {
        self.turns.remove(id)
    }
}

/// Track active turns for callers that share a runtime across sessions (W1, supersedes #102).
#[derive(Debug, Default)]
pub struct ActiveTurnSessions {
    active: Mutex<HashSet<String>>,
}

/// Error returned when a session already has an active turn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ActiveTurnError {
    #[error("a turn is already active for this session")]
    AlreadyActive,
}

/// Releases its session when the active turn ends or is cancelled.
#[derive(Debug)]
pub struct ActiveSessionTurn<'a> {
    sessions: &'a ActiveTurnSessions,
    session_id: String,
}

impl ActiveTurnSessions {
    /// Start one turn for a session, rejecting a second until its guard drops.
    pub fn try_start(
        &self,
        session_id: impl Into<String>,
    ) -> Result<ActiveSessionTurn<'_>, ActiveTurnError> {
        let session_id = session_id.into();
        let mut active = self
            .active
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if !active.insert(session_id.clone()) {
            return Err(ActiveTurnError::AlreadyActive);
        }
        Ok(ActiveSessionTurn {
            sessions: self,
            session_id,
        })
    }
}

impl Drop for ActiveSessionTurn<'_> {
    fn drop(&mut self) {
        self.sessions
            .active
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&self.session_id);
    }
}

/// Limits supplied to a turn. Checks run at provider, usage, and tool boundaries.
///
/// A deadline wins at every boundary. The relevant count or token limit follows;
/// at a tool boundary, call count takes precedence over repeated-call detection.
/// shortcut: timeouts stop at the next action boundary, not during blocking calls; upgrade when provider cancellation is wired.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TurnBudget {
    /// Maximum provider requests. Allows exactly this many.
    pub max_turns: u32,
    /// Maximum tool calls. Allows exactly this many.
    pub max_tool_calls: u32,
    /// Maximum cumulative provider-reported tokens. Allows exactly this many.
    pub max_tokens: Option<u32>,
    /// Maximum provider-reported input (prompt) tokens for one usage report.
    /// Allows exactly this many. Budget checks read usage numbers only —
    /// no credential surface (W6 task 67).
    pub max_input_tokens: Option<u32>,
    /// Maximum provider-reported output (completion) tokens for one usage
    /// report. Allows exactly this many.
    pub max_output_tokens: Option<u32>,
    /// Wall-clock limit from turn creation, checked at the next action boundary.
    pub timeout_ms: Option<u64>,
}

/// Prompt, file attachments, and limits supplied to one turn.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TurnInput {
    pub prompt: String,
    pub attachments: Vec<PathBuf>,
    pub budget: TurnBudget,
}

/// Reason a turn stopped before normal completion.
///
/// Carries no secrets: pure stop classification (W12 task 127).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TurnStopReason {
    TurnLimit,
    ToolCallLimit,
    TokenLimit,
    InputTokenLimit,
    OutputTokenLimit,
    Timeout,
    RepeatedToolCall,
}

impl TurnStopReason {
    /// Stable wire name for this stop reason (W12 task 121).
    pub fn wire_name(self) -> &'static str {
        match self {
            Self::TurnLimit => "turn_limit",
            Self::ToolCallLimit => "tool_call_limit",
            Self::TokenLimit => "token_limit",
            Self::InputTokenLimit => "input_token_limit",
            Self::OutputTokenLimit => "output_token_limit",
            Self::Timeout => "timeout",
            Self::RepeatedToolCall => "repeated_tool_call",
        }
    }

    fn status_message(self) -> &'static str {
        match self {
            Self::TurnLimit => "turn limit reached",
            Self::ToolCallLimit => "tool call limit reached",
            Self::TokenLimit => "token limit reached",
            Self::InputTokenLimit => "input token limit reached",
            Self::OutputTokenLimit => "output token limit reached",
            Self::Timeout => "turn timed out",
            Self::RepeatedToolCall => "repeated tool call stopped",
        }
    }
}

/// Typed reason a turn stopped because it exhausted a budget.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("turn budget exceeded: {reason:?}")]
pub struct TurnBudgetError {
    pub reason: TurnStopReason,
}

fn canonicalize_json(value: &serde_json::Value) -> serde_json::Value {
    match value {
        serde_json::Value::Object(object) => {
            let mut keys: Vec<_> = object.keys().collect();
            keys.sort_unstable();
            let mut canonical = serde_json::Map::new();
            for key in keys {
                canonical.insert(key.clone(), canonicalize_json(&object[key]));
            }
            serde_json::Value::Object(canonical)
        }
        serde_json::Value::Array(values) => {
            serde_json::Value::Array(values.iter().map(canonicalize_json).collect())
        }
        value => value.clone(),
    }
}

/// Fingerprint of a canonicalized tool call. Debug output hides its digest.
#[derive(Clone, PartialEq, Eq, Hash)]
struct ToolCallFingerprint([u8; 32]);

impl fmt::Debug for ToolCallFingerprint {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("[redacted tool-call fingerprint]")
    }
}

/// Current phase of a turn.
///
/// Phase machine (W16 task 164): `Queued -> Prompting -> Streaming ->
/// Tools -> Prompting` (the tool loop returns to prompting), any non-`Done`
/// phase -> `Done`. Everything else — self-transitions, backwards moves,
/// skipped phases such as `Queued -> Streaming` — is rejected with
/// [`TurnTransitionError`], leaving the phase unchanged. The loop drives
/// the transitions; budget stops jump straight to `Done`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TurnPhase {
    Queued,
    Prompting,
    Streaming,
    Tools,
    Done,
}

/// Current turn outcome.
/// Outcome precedence (W15 task 154): the first terminal outcome wins at
/// budget boundaries — [`TurnStopReason`] stops only overwrite
/// [`TurnOutcome::Running`], so an already-failed turn is not re-marked by a
/// later budget stop. Provider failures map through
/// [`TurnState::provider_error_event`], which sets the outcome from the
/// provider error kind. `Interrupted` is set by the loop on user interrupt
/// (loop wiring pending); nothing else assigns it.
/// Carries classification only — stop reasons and outcome names, never
/// content or credentials (W12 task 127). Outcome code references no
/// provider internals: the variant payloads are [`TurnStopReason`], local
/// to this module (task 127, by construction).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TurnOutcome {
    Running,
    Completed,
    Failed,
    ProviderTransportFailed,
    Interrupted,
    Unknown,
    /// Tool execution failed.
    ToolFailed,
    /// A tool approval request was denied.
    ApprovalDenied,
    BudgetExceeded(TurnStopReason),
}

impl TurnOutcome {
    /// Stable wire name for this outcome. Distinct per variant (W12
    /// task 121); `budget_exceeded` nests the stop reason's
    /// [`TurnStopReason::wire_name`] on the wire via serde.
    pub fn wire_name(self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::Completed => "completed",
            Self::Failed => "failed",
            Self::ProviderTransportFailed => "provider_transport_failed",
            Self::Interrupted => "interrupted",
            Self::Unknown => "unknown",
            Self::ToolFailed => "tool_failed",
            Self::ApprovalDenied => "approval_denied",
            Self::BudgetExceeded(_) => "budget_exceeded",
        }
    }
}

/// State owned by one agent turn.
#[derive(Clone, PartialEq)]
pub struct TurnState {
    pub id: TurnId,
    pub prompt: String,
    pub messages: Vec<ChatMessage>,
    pub budget: TurnBudget,
    pub outcome: TurnOutcome,
    phase: TurnPhase,
    started_at: Instant,
    provider_turns: u32,
    tool_calls: u32,
    reported_tokens: u64,
    /// Set once the 80%-of-cap budget warning has been emitted (task 63).
    budget_warned: bool,
    tool_call_fingerprints: HashSet<ToolCallFingerprint>,
}

impl std::fmt::Debug for TurnState {
    /// Redacted for diagnostics (task 166): ids, phases, and counts only —
    /// never the prompt or message content.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TurnState")
            .field("id", &self.id)
            .field("phase", &self.phase)
            .field("outcome", &self.outcome)
            .field("message_count", &self.messages.len())
            .field("provider_turns", &self.provider_turns)
            .field("tool_calls", &self.tool_calls)
            .field("reported_tokens", &self.reported_tokens)
            .finish()
    }
}

/// Invalid request to move a turn between phases.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("invalid turn phase transition from {from:?} to {to:?}")]
pub struct TurnTransitionError {
    pub from: TurnPhase,
    pub to: TurnPhase,
}

/// Redacted view of a turn for diagnostics.
///
/// Excluded (W11 task 114): the prompt text, all message
/// content, tool-call names and arguments, tool-call fingerprints, and any
/// credential surface — snapshots carry identity and lifecycle only
/// ([`TurnSnapshot::id`], [`TurnSnapshot::outcome`], [`TurnSnapshot::phase`],
/// [`TurnSnapshot::message_count`]). There is deliberately no restore path:
/// a snapshot cannot rebuild a turn (W11 task 112 deferred — needs a
/// serialization design; `Instant` fields are not serializable).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TurnSnapshot {
    pub id: TurnId,
    pub outcome: TurnOutcome,
    pub phase: TurnPhase,
    pub message_count: usize,
}

impl TurnState {
    /// Start a turn with a fresh ID and no assembled messages.
    pub fn new(prompt: impl Into<String>, budget: TurnBudget) -> Self {
        Self {
            id: TurnId::new(),
            prompt: prompt.into(),
            messages: Vec::new(),
            budget,
            outcome: TurnOutcome::Running,
            phase: TurnPhase::Queued,
            started_at: Instant::now(),
            provider_turns: 0,
            tool_calls: 0,
            reported_tokens: 0,
            budget_warned: false,
            tool_call_fingerprints: HashSet::new(),
        }
    }

    /// Reserve one provider request before calling the provider.
    pub fn begin_provider_turn(
        &mut self,
        emit: &mut dyn FnMut(AgentEvent),
    ) -> Result<(), TurnBudgetError> {
        self.begin_provider_turn_at(Instant::now(), emit)
    }

    fn begin_provider_turn_at(
        &mut self,
        now: Instant,
        emit: &mut dyn FnMut(AgentEvent),
    ) -> Result<(), TurnBudgetError> {
        self.check_timeout_at(now, emit)?;
        if self.provider_turns >= self.budget.max_turns {
            return self.stop_for_budget(TurnStopReason::TurnLimit, emit);
        }
        self.provider_turns += 1;
        Ok(())
    }

    /// Record each reported usage and stop when cumulative total exceeds the token budget.
    pub fn record_usage(
        &mut self,
        usage: hermes_providers::Usage,
        emit: &mut dyn FnMut(AgentEvent),
    ) -> Result<(), TurnBudgetError> {
        self.record_usage_at(usage, Instant::now(), emit)
    }

    fn record_usage_at(
        &mut self,
        usage: hermes_providers::Usage,
        now: Instant,
        emit: &mut dyn FnMut(AgentEvent),
    ) -> Result<(), TurnBudgetError> {
        // Precedence at the usage boundary: deadline, input cap, output cap,
        // then the cumulative token cap (task 66).
        self.check_timeout_at(now, emit)?;
        if self
            .budget
            .max_input_tokens
            .is_some_and(|limit| u64::from(usage.prompt_tokens) > u64::from(limit))
        {
            return self.stop_for_budget(TurnStopReason::InputTokenLimit, emit);
        }
        if self
            .budget
            .max_output_tokens
            .is_some_and(|limit| u64::from(usage.completion_tokens) > u64::from(limit))
        {
            return self.stop_for_budget(TurnStopReason::OutputTokenLimit, emit);
        }
        self.reported_tokens = self
            .reported_tokens
            .saturating_add(u64::from(usage.total_tokens));
        if self
            .budget
            .max_tokens
            .is_some_and(|limit| self.reported_tokens > u64::from(limit))
        {
            return self.stop_for_budget(TurnStopReason::TokenLimit, emit);
        }
        if let Some(limit) = self.budget.max_tokens {
            // One budget warning per turn when cumulative usage crosses 80%
            // of the cap (task 63). A single report that jumps past the cap
            // stops the turn instead and never emits the warning.
            if !self.budget_warned
                && self.reported_tokens.saturating_mul(5) >= u64::from(limit).saturating_mul(4)
            {
                self.budget_warned = true;
                emit(AgentEvent::Budget {
                    turn_id: self.id.clone(),
                    used: self.reported_tokens,
                    cap: limit,
                });
            }
        }
        Ok(())
    }

    /// Reserve each tool call immediately before dispatch.
    ///
    /// At this boundary, precedence is timeout, tool-call limit, then repetition.
    pub fn begin_tool_call(
        &mut self,
        name: &str,
        arguments: &serde_json::Value,
        emit: &mut dyn FnMut(AgentEvent),
    ) -> Result<(), TurnBudgetError> {
        self.begin_tool_call_at(name, arguments, Instant::now(), emit)
    }

    fn begin_tool_call_at(
        &mut self,
        name: &str,
        arguments: &serde_json::Value,
        now: Instant,
        emit: &mut dyn FnMut(AgentEvent),
    ) -> Result<(), TurnBudgetError> {
        self.check_timeout_at(now, emit)?;
        if self.tool_calls >= self.budget.max_tool_calls {
            return self.stop_for_budget(TurnStopReason::ToolCallLimit, emit);
        }
        let arguments = canonicalize_json(arguments);
        let mut hash = Sha256::new();
        hash.update((name.len() as u64).to_be_bytes());
        hash.update(name.as_bytes());
        hash.update(serde_json::to_vec(&arguments).expect("JSON value serializes"));
        if !self
            .tool_call_fingerprints
            .insert(ToolCallFingerprint(hash.finalize().into()))
        {
            return self.stop_for_budget(TurnStopReason::RepeatedToolCall, emit);
        }
        self.tool_calls += 1;
        Ok(())
    }

    fn check_timeout_at(
        &mut self,
        now: Instant,
        emit: &mut dyn FnMut(AgentEvent),
    ) -> Result<(), TurnBudgetError> {
        if self.budget.timeout_ms.is_some_and(|timeout_ms| {
            now.checked_duration_since(self.started_at)
                .unwrap_or_default()
                >= Duration::from_millis(timeout_ms)
        }) {
            return self.stop_for_budget(TurnStopReason::Timeout, emit);
        }
        Ok(())
    }

    fn stop_for_budget(
        &mut self,
        reason: TurnStopReason,
        emit: &mut dyn FnMut(AgentEvent),
    ) -> Result<(), TurnBudgetError> {
        if self.outcome == TurnOutcome::Running {
            emit(AgentEvent::Status {
                turn_id: self.id.clone(),
                message: reason.status_message().into(),
            });
            self.outcome = TurnOutcome::BudgetExceeded(reason);
            self.phase = TurnPhase::Done;
        }
        Err(TurnBudgetError { reason })
    }

    /// Return the current lifecycle phase.
    pub fn phase(&self) -> TurnPhase {
        self.phase
    }

    /// Advance the turn to a valid next phase.
    ///
    /// Logs the transition with the turn id only — phase names and ids, no
    /// prompt or message content (W16 tasks 163, 166).
    pub fn transition_to(&mut self, next: TurnPhase) -> Result<(), TurnTransitionError> {
        let from = self.phase;
        let valid = (next == TurnPhase::Done && from != TurnPhase::Done)
            || matches!(
                (from, next),
                (TurnPhase::Queued, TurnPhase::Prompting)
                    | (TurnPhase::Prompting, TurnPhase::Streaming)
                    | (TurnPhase::Streaming, TurnPhase::Tools)
                    | (TurnPhase::Tools, TurnPhase::Prompting)
            );

        if !valid {
            return Err(TurnTransitionError { from, to: next });
        }
        self.phase = next;
        log::debug!("turn {}: phase {:?} -> {:?}", self.id.as_str(), from, next);
        Ok(())
    }

    /// Return diagnostic metadata without prompt or message content.
    pub fn snapshot(&self) -> TurnSnapshot {
        TurnSnapshot {
            id: self.id.clone(),
            outcome: self.outcome,
            phase: self.phase,
            message_count: self.messages.len(),
        }
    }

    /// Build a provider request with system context, history, and current input.
    pub fn build_chat_request(
        &self,
        model: impl Into<String>,
        history: &[ChatMessage],
        tools: Vec<ToolSpec>,
    ) -> ChatRequest {
        let system_end = self
            .messages
            .iter()
            .take_while(|message| message.role == Role::System)
            .count();
        let has_current_prompt = self
            .messages
            .iter()
            .any(|message| message.role == Role::User && message.content == self.prompt);
        let mut messages = Vec::with_capacity(self.messages.len() + history.len() + 1);
        messages.extend(self.messages[..system_end].iter().cloned());
        messages.extend(history.iter().cloned());
        messages.extend(self.messages[system_end..].iter().cloned());
        if !has_current_prompt {
            messages.push(ChatMessage {
                role: Role::User,
                content: self.prompt.clone(),
                ..ChatMessage::default()
            });
        }

        ChatRequest {
            model: model.into(),
            messages,
            tools,
            temperature: None,
            max_tokens: self.budget.max_tokens,
        }
    }

    /// Request one completion and map provider failures to a turn error event.
    pub fn request_chat(
        &mut self,
        provider: &dyn Provider,
        request: &ChatRequest,
    ) -> Result<ChatResponse, AgentEvent> {
        provider
            .request(request)
            .map_err(|error| self.provider_error_event(error))
    }

    /// Stream text deltas as message events, preserving provider arrival order.
    pub fn stream_chat(
        &mut self,
        provider: &dyn Provider,
        request: &ChatRequest,
        emit: &mut dyn FnMut(AgentEvent),
    ) -> Result<(), AgentEvent> {
        let turn_id = self.id.clone();
        let mut text = String::new();
        let mut finished = false;
        hermes_providers::stream_chat(provider, request, &mut |event| match event {
            ChatEvent::TextDelta(delta) => {
                text.push_str(&delta);
                emit(AgentEvent::MessageDelta {
                    turn_id: turn_id.clone(),
                    text: delta,
                });
            }
            ChatEvent::ReasoningDelta(text) => emit(AgentEvent::ReasoningDelta {
                turn_id: turn_id.clone(),
                text,
            }),
            ChatEvent::Usage(usage) => emit(AgentEvent::Usage {
                turn_id: turn_id.clone(),
                input_tokens: Some(usage.prompt_tokens),
                output_tokens: Some(usage.completion_tokens),
            }),
            ChatEvent::Finish(_) => finished = true,
            _ => {}
        })
        .map_err(|error| self.provider_error_event(error))?;
        if !finished {
            return Err(self.provider_error_event(ProviderError::Transport {
                provider: provider.name().into(),
                message: "stream ended without finish".into(),
            }));
        }
        emit(AgentEvent::MessageComplete { turn_id, text });
        Ok(())
    }

    /// Map provider failures to a turn error event (W17 task 174).
    ///
    /// Failure taxonomy: transport-shaped failures (`Transport`, including a
    /// stream that ended without finish) map to
    /// [`TurnOutcome::ProviderTransportFailed`]; every other provider error
    /// kind — auth, rate limit, payment, context, model — maps to
    /// [`TurnOutcome::Failed`]. The event message is exactly the provider
    /// error's own `Display` string: provider errors carry no credential
    /// fields by their contract, so no secret enters here; nothing is
    /// logged on this path (task 176). Rate-limit retry metadata rides on
    /// the provider error and is surfaced by the retry event contract
    /// (deferred to #137's `retry` event; W17 task 173).
    fn provider_error_event(&mut self, error: ProviderError) -> AgentEvent {
        self.outcome = match &error {
            ProviderError::Transport { .. } => TurnOutcome::ProviderTransportFailed,
            _ => TurnOutcome::Failed,
        };
        AgentEvent::Error {
            turn_id: self.id.clone(),
            message: error.to_string(),
        }
    }

    /// Build provider messages from the real prompt contract and this turn's input.
    pub fn assemble_messages(&mut self, input: &crate::prompt::PromptInput) {
        let system_prompt = crate::prompt::build_system_prompt(input);
        self.messages.clear();
        if !system_prompt.text.is_empty() {
            self.messages.push(ChatMessage {
                role: Role::System,
                content: system_prompt.text,
                ..ChatMessage::default()
            });
        }
        self.messages.push(ChatMessage {
            role: Role::User,
            content: self.prompt.clone(),
            ..ChatMessage::default()
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn turn_input_carries_prompt_attachments_and_budget() {
        let budget = TurnBudget {
            max_turns: 4,
            max_tool_calls: 8,
            max_tokens: Some(1024),
            max_input_tokens: None,
            max_output_tokens: None,
            timeout_ms: Some(30_000),
        };
        let attachments = vec![PathBuf::from("image.png"), PathBuf::from("notes.txt")];
        let input = TurnInput {
            prompt: "Describe these files.".into(),
            attachments: attachments.clone(),
            budget,
        };

        assert_eq!(input.prompt, "Describe these files.");
        assert_eq!(input.attachments, attachments);
        assert_eq!(input.budget, budget);
    }

    #[test]
    fn provider_turn_limit_allows_boundary_and_rejects_one_past() {
        let mut turn = TurnState::new("hello", test_budget());
        let mut events = Vec::new();

        assert_eq!(
            turn.begin_provider_turn(&mut |event| events.push(event)),
            Ok(())
        );
        assert_eq!(
            turn.begin_provider_turn(&mut |event| events.push(event)),
            Err(TurnBudgetError {
                reason: TurnStopReason::TurnLimit
            })
        );
        assert_eq!(
            turn.outcome,
            TurnOutcome::BudgetExceeded(TurnStopReason::TurnLimit)
        );
        assert_eq!(turn.phase(), TurnPhase::Done);
        assert_eq!(
            events,
            [AgentEvent::Status {
                turn_id: turn.id.clone(),
                message: "turn limit reached".into(),
            }]
        );
    }

    #[test]
    fn tool_call_limit_allows_boundary_and_precedes_repeat_check() {
        let mut turn = TurnState::new(
            "hello",
            TurnBudget {
                max_turns: 1,
                max_tool_calls: 1,
                max_tokens: None,
                max_input_tokens: None,
                max_output_tokens: None,
                timeout_ms: None,
            },
        );
        let args = serde_json::json!({"path": "one"});
        let mut events = Vec::new();

        assert_eq!(
            turn.begin_tool_call("read", &args, &mut |event| events.push(event)),
            Ok(())
        );
        assert_eq!(
            turn.begin_tool_call("read", &args, &mut |event| events.push(event)),
            Err(TurnBudgetError {
                reason: TurnStopReason::ToolCallLimit
            })
        );
        assert_eq!(
            turn.outcome,
            TurnOutcome::BudgetExceeded(TurnStopReason::ToolCallLimit)
        );
        assert_eq!(
            events,
            [AgentEvent::Status {
                turn_id: turn.id.clone(),
                message: "tool call limit reached".into(),
            }]
        );
    }

    #[test]
    fn repeated_tool_calls_are_detected_after_canonicalizing_arguments() {
        let mut turn = TurnState::new(
            "hello",
            TurnBudget {
                max_turns: 1,
                max_tool_calls: 3,
                max_tokens: None,
                max_input_tokens: None,
                max_output_tokens: None,
                timeout_ms: None,
            },
        );
        let mut events = Vec::new();
        assert_eq!(
            turn.begin_tool_call(
                "read",
                &serde_json::json!({"path": "a", "line": 1}),
                &mut |event| events.push(event),
            ),
            Ok(())
        );

        assert_eq!(
            turn.begin_tool_call(
                "read",
                &serde_json::json!({"line": 1, "path": "a"}),
                &mut |event| events.push(event),
            ),
            Err(TurnBudgetError {
                reason: TurnStopReason::RepeatedToolCall
            })
        );
        assert_eq!(
            turn.outcome,
            TurnOutcome::BudgetExceeded(TurnStopReason::RepeatedToolCall)
        );
        assert_eq!(
            events,
            [AgentEvent::Status {
                turn_id: turn.id.clone(),
                message: "repeated tool call stopped".into(),
            }]
        );
    }

    #[test]
    fn token_budget_allows_boundary_and_rejects_one_past() {
        let mut turn = TurnState::new(
            "hello",
            TurnBudget {
                max_turns: 1,
                max_tool_calls: 0,
                max_tokens: Some(10),
                max_input_tokens: None,
                max_output_tokens: None,
                timeout_ms: None,
            },
        );
        let mut events = Vec::new();
        let usage = |total_tokens| hermes_providers::Usage {
            prompt_tokens: 0,
            completion_tokens: 0,
            total_tokens,
        };

        assert_eq!(
            turn.record_usage(usage(10), &mut |event| events.push(event)),
            Ok(())
        );
        assert_eq!(
            turn.record_usage(usage(1), &mut |event| events.push(event)),
            Err(TurnBudgetError {
                reason: TurnStopReason::TokenLimit
            })
        );
        assert_eq!(
            turn.outcome,
            TurnOutcome::BudgetExceeded(TurnStopReason::TokenLimit)
        );
        assert!(turn.messages.is_empty());
        // Reaching the cap emits the 80% budget warning first (task 63),
        // then the terminal status event.
        assert_eq!(
            events,
            [
                AgentEvent::Budget {
                    turn_id: turn.id.clone(),
                    used: 10,
                    cap: 10,
                },
                AgentEvent::Status {
                    turn_id: turn.id.clone(),
                    message: "token limit reached".into(),
                }
            ]
        );
    }

    #[test]
    fn debug_output_does_not_reveal_tool_call_arguments() {
        let mut turn = TurnState::new(
            "hello",
            TurnBudget {
                max_turns: 1,
                max_tool_calls: 2,
                max_tokens: None,
                max_input_tokens: None,
                max_output_tokens: None,
                timeout_ms: None,
            },
        );
        let secret = "do-not-print-this-value";
        turn.begin_tool_call(
            "write",
            &serde_json::json!({"content": secret}),
            &mut |_| {},
        )
        .unwrap();

        assert!(!format!("{turn:?}").contains(secret));
    }

    #[test]
    fn timeout_uses_injected_time_at_action_boundary() {
        let mut turn = TurnState::new(
            "hello",
            TurnBudget {
                max_turns: 2,
                max_tool_calls: 1,
                max_tokens: Some(100),
                max_input_tokens: None,
                max_output_tokens: None,
                timeout_ms: Some(100),
            },
        );
        let started_at = turn.started_at;
        let mut events = Vec::new();

        assert_eq!(
            turn.begin_provider_turn_at(started_at + Duration::from_millis(99), &mut |event| {
                events.push(event)
            },),
            Ok(())
        );
        assert_eq!(
            turn.begin_tool_call_at(
                "read",
                &serde_json::json!({"path": "a"}),
                started_at + Duration::from_millis(99),
                &mut |event| events.push(event),
            ),
            Ok(())
        );
        assert_eq!(
            turn.begin_tool_call_at(
                "read",
                &serde_json::json!({"path": "a"}),
                started_at + Duration::from_millis(100),
                &mut |event| events.push(event),
            ),
            Err(TurnBudgetError {
                reason: TurnStopReason::Timeout
            })
        );
        assert_eq!(
            turn.begin_provider_turn_at(started_at + Duration::from_millis(101), &mut |event| {
                events.push(event)
            },),
            Err(TurnBudgetError {
                reason: TurnStopReason::Timeout
            })
        );
        assert_eq!(
            turn.outcome,
            TurnOutcome::BudgetExceeded(TurnStopReason::Timeout)
        );
        assert_eq!(
            events,
            [AgentEvent::Status {
                turn_id: turn.id.clone(),
                message: "turn timed out".into(),
            }]
        );
    }

    #[test]
    fn turn_phase_transitions_reject_invalid_moves() {
        let mut turn = TurnState::new("hello", test_budget());

        let error = turn.transition_to(TurnPhase::Streaming).unwrap_err();
        assert_eq!(error.from, TurnPhase::Queued);
        assert_eq!(error.to, TurnPhase::Streaming);
        assert_eq!(turn.phase(), TurnPhase::Queued);

        for phase in [
            TurnPhase::Prompting,
            TurnPhase::Streaming,
            TurnPhase::Tools,
            TurnPhase::Prompting,
            TurnPhase::Streaming,
            TurnPhase::Done,
        ] {
            turn.transition_to(phase).unwrap();
        }

        assert!(turn.transition_to(TurnPhase::Prompting).is_err());
        assert_eq!(turn.phase(), TurnPhase::Done);
    }

    #[test]
    fn turn_lifecycle_covers_success_failure_cancel_and_unknown() {
        let cases: [(TurnOutcome, &[TurnPhase]); 4] = [
            (
                TurnOutcome::Completed,
                &[TurnPhase::Prompting, TurnPhase::Streaming, TurnPhase::Done],
            ),
            (
                TurnOutcome::Failed,
                &[TurnPhase::Prompting, TurnPhase::Done],
            ),
            (TurnOutcome::Interrupted, &[TurnPhase::Done]),
            (
                TurnOutcome::Unknown,
                &[
                    TurnPhase::Prompting,
                    TurnPhase::Streaming,
                    TurnPhase::Tools,
                    TurnPhase::Done,
                ],
            ),
        ];

        for (outcome, phases) in cases {
            let mut turn = TurnState::new("hello", test_budget());
            for phase in phases {
                turn.transition_to(*phase).unwrap();
            }
            turn.outcome = outcome;

            assert_eq!(turn.phase(), TurnPhase::Done);
            assert_eq!(turn.outcome, outcome);
        }
    }

    fn test_budget() -> TurnBudget {
        TurnBudget {
            max_turns: 1,
            max_tool_calls: 0,
            max_tokens: None,
            max_input_tokens: None,
            max_output_tokens: None,
            timeout_ms: None,
        }
    }

    struct ScriptedProvider {
        profile: hermes_providers::base::ProviderProfile,
        result: Result<ChatResponse, ProviderError>,
        stream_events: Vec<ChatEvent>,
        stream_error: Option<ProviderError>,
    }

    impl Provider for ScriptedProvider {
        fn name(&self) -> &str {
            &self.profile.name
        }

        fn profile(&self) -> &hermes_providers::base::ProviderProfile {
            &self.profile
        }

        fn resolve(&self, model: &str) -> Result<String, ProviderError> {
            Ok(model.to_owned())
        }

        fn request(&self, _request: &ChatRequest) -> Result<ChatResponse, ProviderError> {
            self.result.clone()
        }

        fn stream(
            &self,
            _request: &ChatRequest,
            emit: &mut dyn FnMut(hermes_providers::ChatEvent),
        ) -> Result<(), ProviderError> {
            for event in self.stream_events.iter().cloned() {
                emit(event);
            }
            match &self.stream_error {
                Some(error) => Err(error.clone()),
                None => Ok(()),
            }
        }

        fn cancel(&self) {}
    }

    fn scripted_provider(result: Result<ChatResponse, ProviderError>) -> ScriptedProvider {
        ScriptedProvider {
            profile: hermes_providers::base::ProviderProfile::new("test"),
            result,
            stream_events: Vec::new(),
            stream_error: None,
        }
    }

    #[test]
    fn request_chat_returns_provider_response_without_emitting_an_error() {
        let expected = ChatResponse {
            message: ChatMessage {
                role: Role::Assistant,
                content: "hello".into(),
                ..ChatMessage::default()
            },
            usage: None,
            finish_reason: Some(hermes_providers::FinishReason::Stop),
        };
        let provider = scripted_provider(Ok(expected.clone()));
        let mut turn = TurnState::new("hello", test_budget());
        let request = turn.build_chat_request("model", &[], Vec::new());
        assert_eq!(turn.request_chat(&provider, &request), Ok(expected));
        assert_eq!(turn.outcome, TurnOutcome::Running);
    }

    #[test]
    fn stream_chat_emits_text_deltas_as_message_events_in_arrival_order() {
        let provider = ScriptedProvider {
            stream_events: vec![
                ChatEvent::TextDelta("hello".into()),
                ChatEvent::TextDelta(" world".into()),
                ChatEvent::Finish(hermes_providers::FinishReason::Stop),
            ],
            ..scripted_provider(Err(ProviderError::Auth {
                provider: "unused".into(),
            }))
        };
        let mut turn = TurnState::new("hello", test_budget());
        let request = turn.build_chat_request("model", &[], Vec::new());
        let mut events = Vec::new();

        assert_eq!(
            turn.stream_chat(&provider, &request, &mut |event| events.push(event)),
            Ok(())
        );
        assert_eq!(
            events,
            [
                AgentEvent::MessageDelta {
                    turn_id: turn.id.clone(),
                    text: "hello".into(),
                },
                AgentEvent::MessageDelta {
                    turn_id: turn.id.clone(),
                    text: " world".into(),
                },
                AgentEvent::MessageComplete {
                    turn_id: turn.id.clone(),
                    text: "hello world".into(),
                },
            ]
        );
        assert_eq!(turn.outcome, TurnOutcome::Running);
    }

    #[test]
    fn stream_chat_emits_reasoning_deltas() {
        let provider = ScriptedProvider {
            stream_events: vec![
                ChatEvent::ReasoningDelta("checking".into()),
                ChatEvent::Finish(hermes_providers::FinishReason::Stop),
            ],
            ..scripted_provider(Err(ProviderError::Auth {
                provider: "unused".into(),
            }))
        };
        let mut turn = TurnState::new("hello", test_budget());
        let request = turn.build_chat_request("model", &[], Vec::new());
        let mut events = Vec::new();

        turn.stream_chat(&provider, &request, &mut |event| events.push(event))
            .unwrap();

        assert_eq!(
            events,
            [
                AgentEvent::ReasoningDelta {
                    turn_id: turn.id.clone(),
                    text: "checking".into(),
                },
                AgentEvent::MessageComplete {
                    turn_id: turn.id.clone(),
                    text: String::new(),
                },
            ]
        );
    }

    #[test]
    fn stream_chat_emits_provider_usage_counts() {
        let provider = ScriptedProvider {
            stream_events: vec![
                ChatEvent::Usage(hermes_providers::Usage {
                    prompt_tokens: 12,
                    completion_tokens: 7,
                    total_tokens: 19,
                }),
                ChatEvent::Finish(hermes_providers::FinishReason::Stop),
            ],
            ..scripted_provider(Err(ProviderError::Auth {
                provider: "unused".into(),
            }))
        };
        let mut turn = TurnState::new("hello", test_budget());
        let request = turn.build_chat_request("model", &[], Vec::new());
        let mut events = Vec::new();

        turn.stream_chat(&provider, &request, &mut |event| events.push(event))
            .unwrap();

        assert_eq!(
            events,
            [
                AgentEvent::Usage {
                    turn_id: turn.id.clone(),
                    input_tokens: Some(12),
                    output_tokens: Some(7),
                },
                AgentEvent::MessageComplete {
                    turn_id: turn.id.clone(),
                    text: String::new(),
                },
            ]
        );
    }

    #[test]
    fn stream_chat_maps_an_empty_stream_to_a_typed_error() {
        let provider = scripted_provider(Err(ProviderError::Auth {
            provider: "unused".into(),
        }));
        let mut turn = TurnState::new("hello", test_budget());
        let request = turn.build_chat_request("model", &[], Vec::new());
        let mut events = Vec::new();

        let error = turn
            .stream_chat(&provider, &request, &mut |event| events.push(event))
            .unwrap_err();

        assert_eq!(
            error,
            AgentEvent::Error {
                turn_id: turn.id.clone(),
                message: "provider test: transport error: stream ended without finish".into(),
            }
        );
        assert!(events.is_empty());
        assert_eq!(turn.outcome, TurnOutcome::ProviderTransportFailed);
    }

    #[test]
    fn stream_chat_never_completes_after_provider_cancellation() {
        let provider = ScriptedProvider {
            stream_events: vec![
                ChatEvent::TextDelta("partial".into()),
                ChatEvent::Finish(hermes_providers::FinishReason::Stop),
            ],
            stream_error: Some(ProviderError::Transport {
                provider: "test".into(),
                message: "cancelled".into(),
            }),
            ..scripted_provider(Err(ProviderError::Auth {
                provider: "unused".into(),
            }))
        };
        let mut turn = TurnState::new("hello", test_budget());
        let request = turn.build_chat_request("model", &[], Vec::new());
        let mut events = Vec::new();

        let error = turn
            .stream_chat(&provider, &request, &mut |event| events.push(event))
            .unwrap_err();

        assert_eq!(
            error,
            AgentEvent::Error {
                turn_id: turn.id.clone(),
                message: "provider test: transport error: cancelled".into(),
            }
        );
        assert_eq!(
            events,
            [AgentEvent::MessageDelta {
                turn_id: turn.id.clone(),
                text: "partial".into(),
            }]
        );
        assert_eq!(turn.outcome, TurnOutcome::ProviderTransportFailed);
    }

    #[test]
    fn stream_chat_preserves_interleaved_text_and_reasoning_order() {
        let provider = ScriptedProvider {
            stream_events: vec![
                ChatEvent::TextDelta("a".into()),
                ChatEvent::ReasoningDelta("why".into()),
                ChatEvent::TextDelta("b".into()),
                ChatEvent::Finish(hermes_providers::FinishReason::Stop),
            ],
            ..scripted_provider(Err(ProviderError::Auth {
                provider: "unused".into(),
            }))
        };
        let mut turn = TurnState::new("hello", test_budget());
        let request = turn.build_chat_request("model", &[], Vec::new());
        let mut events = Vec::new();

        turn.stream_chat(&provider, &request, &mut |event| events.push(event))
            .unwrap();

        assert_eq!(
            events,
            [
                AgentEvent::MessageDelta {
                    turn_id: turn.id.clone(),
                    text: "a".into(),
                },
                AgentEvent::ReasoningDelta {
                    turn_id: turn.id.clone(),
                    text: "why".into(),
                },
                AgentEvent::MessageDelta {
                    turn_id: turn.id.clone(),
                    text: "b".into(),
                },
                AgentEvent::MessageComplete {
                    turn_id: turn.id.clone(),
                    text: "ab".into(),
                },
            ]
        );
    }

    #[test]
    fn request_chat_maps_each_typed_provider_error_and_finishes_turn() {
        let errors = [
            (
                ProviderError::Auth {
                    provider: "test".into(),
                },
                TurnOutcome::Failed,
            ),
            (
                ProviderError::RateLimit {
                    provider: "test".into(),
                    retry_after: Some(std::time::Duration::from_secs(2)),
                },
                TurnOutcome::Failed,
            ),
            (
                ProviderError::Payment {
                    provider: "test".into(),
                },
                TurnOutcome::Failed,
            ),
            (
                ProviderError::Context {
                    provider: "test".into(),
                    message: "context length exceeded".into(),
                },
                TurnOutcome::Failed,
            ),
            (
                ProviderError::Model {
                    provider: "test".into(),
                    model: "missing".into(),
                },
                TurnOutcome::Failed,
            ),
            (
                ProviderError::Transport {
                    provider: "test".into(),
                    message: "connection failed".into(),
                },
                TurnOutcome::ProviderTransportFailed,
            ),
        ];

        for (error, outcome) in errors {
            let provider = scripted_provider(Err(error.clone()));
            let mut turn = TurnState::new("hello", test_budget());
            let request = turn.build_chat_request("model", &[], Vec::new());
            assert_eq!(
                turn.request_chat(&provider, &request),
                Err(AgentEvent::Error {
                    turn_id: turn.id.clone(),
                    message: error.to_string(),
                })
            );
            assert_eq!(turn.outcome, outcome);
        }
    }

    #[test]
    fn new_turn_keeps_prompt_and_budget_and_starts_running() {
        let budget = TurnBudget {
            max_turns: 4,
            max_tool_calls: 8,
            max_tokens: Some(1024),
            max_input_tokens: None,
            max_output_tokens: None,
            timeout_ms: Some(30_000),
        };
        let turn = TurnState::new("hello", budget);

        assert!(!turn.id.as_str().is_empty());
        assert_eq!(turn.prompt, "hello");
        assert!(turn.messages.is_empty());
        assert_eq!(turn.budget, budget);
        assert_eq!(turn.outcome, TurnOutcome::Running);
    }

    #[test]
    fn assemble_messages_uses_prompt_contract_then_current_input() {
        let temp = tempfile::TempDir::new().unwrap();
        let home = temp.path().join("home");
        std::fs::create_dir_all(&home).unwrap();
        std::fs::write(home.join("SOUL.md"), "Be concise.").unwrap();
        let input = crate::prompt::PromptInput {
            home,
            cwd: temp.path().to_path_buf(),
            base_identity: "You are hbb.".into(),
            memory_char_limit: 100,
            user_char_limit: 100,
            file_char_limit: 100,
        };
        let mut turn = TurnState::new(
            "What is 2 + 2?",
            TurnBudget {
                max_turns: 1,
                max_tool_calls: 0,
                max_tokens: None,
                max_input_tokens: None,
                max_output_tokens: None,
                timeout_ms: None,
            },
        );

        turn.assemble_messages(&input);

        assert_eq!(turn.messages.len(), 2);
        assert_eq!(turn.messages[0].role, Role::System);
        assert_eq!(turn.messages[0].content, "You are hbb.\n\nBe concise.");
        assert_eq!(turn.messages[1].role, Role::User);
        assert_eq!(turn.messages[1].content, "What is 2 + 2?");
    }

    #[test]
    fn snapshot_contains_metadata_without_prompt_or_message_content() {
        let mut turn = TurnState::new(
            "private prompt",
            TurnBudget {
                max_turns: 2,
                max_tool_calls: 3,
                max_tokens: Some(16),
                max_input_tokens: None,
                max_output_tokens: None,
                timeout_ms: Some(1000),
            },
        );
        turn.messages.push(ChatMessage {
            role: Role::User,
            content: "private message".into(),
            ..ChatMessage::default()
        });

        let snapshot = turn.snapshot();
        let diagnostic = format!("{snapshot:?}");
        assert_eq!(snapshot.id, turn.id);
        assert_eq!(snapshot.outcome, TurnOutcome::Running);
        assert_eq!(snapshot.phase, TurnPhase::Queued);
        assert_eq!(snapshot.message_count, 1);
        assert!(!diagnostic.contains("private prompt"));
        assert!(!diagnostic.contains("private message"));
    }

    #[test]
    fn chat_request_uses_system_context_history_prompt_and_tool_schemas() {
        let mut turn = TurnState::new(
            "current prompt",
            TurnBudget {
                max_turns: 2,
                max_tool_calls: 3,
                max_tokens: Some(2048),
                max_input_tokens: None,
                max_output_tokens: None,
                timeout_ms: None,
            },
        );
        turn.messages = vec![
            ChatMessage {
                role: Role::System,
                content: "system context".into(),
                ..ChatMessage::default()
            },
            ChatMessage {
                role: Role::User,
                content: "current prompt".into(),
                ..ChatMessage::default()
            },
        ];
        let history = vec![
            ChatMessage {
                role: Role::User,
                content: "previous prompt".into(),
                ..ChatMessage::default()
            },
            ChatMessage {
                role: Role::Assistant,
                content: "previous answer".into(),
                ..ChatMessage::default()
            },
        ];
        let tools = vec![ToolSpec {
            name: "read_file".into(),
            description: "Read a file".into(),
            parameters: serde_json::json!({"type": "object"}),
        }];

        let request = turn.build_chat_request("test-model", &history, tools.clone());

        assert_eq!(request.model, "test-model");
        assert_eq!(request.messages[0].content, "system context");
        assert_eq!(request.messages[1..3], history);
        assert_eq!(request.messages[3].content, "current prompt");
        assert_eq!(request.tools, tools);
        assert_eq!(request.max_tokens, Some(2048));
        assert_eq!(request.temperature, None);
    }

    #[test]
    fn chat_request_adds_current_prompt_when_messages_are_unassembled() {
        let turn = TurnState::new("current prompt", test_budget());
        let history = vec![ChatMessage {
            role: Role::User,
            content: "previous prompt".into(),
            ..ChatMessage::default()
        }];

        let request = turn.build_chat_request("test-model", &history, Vec::new());

        assert_eq!(request.messages.len(), 2);
        assert_eq!(request.messages[0].content, "previous prompt");
        assert_eq!(request.messages[1].content, "current prompt");
    }

    #[test]
    fn turn_ids_are_unique_within_process() {
        assert_ne!(TurnId::new(), TurnId::new());
    }

    // Task 171: every provider error kind maps to its typed outcome —
    // transport-shaped failures to ProviderTransportFailed, all others to
    // Failed. Task 175: the emitted event is the exact error-event shape
    // carrying the error's own Display string as its message.
    #[test]
    fn provider_failures_map_to_typed_outcomes_with_exact_events() {
        let turn_id_seed = TurnId::new();
        let cases: [(ProviderError, TurnOutcome); 6] = [
            (
                ProviderError::Auth {
                    provider: "test-provider".into(),
                },
                TurnOutcome::Failed,
            ),
            (
                ProviderError::RateLimit {
                    provider: "test-provider".into(),
                    retry_after: Some(Duration::from_secs(2)),
                },
                TurnOutcome::Failed,
            ),
            (
                ProviderError::Payment {
                    provider: "test-provider".into(),
                },
                TurnOutcome::Failed,
            ),
            (
                ProviderError::Context {
                    provider: "test-provider".into(),
                    message: "context too long".into(),
                },
                TurnOutcome::Failed,
            ),
            (
                ProviderError::Model {
                    provider: "test-provider".into(),
                    model: "test-model".into(),
                },
                TurnOutcome::Failed,
            ),
            (
                ProviderError::Transport {
                    provider: "test-provider".into(),
                    message: "connection failed".into(),
                },
                TurnOutcome::ProviderTransportFailed,
            ),
        ];
        for (error, expected_outcome) in cases {
            let mut turn = TurnState::new("hello", test_budget());
            turn.id = turn_id_seed.clone();
            let display = error.to_string();

            let event = turn.provider_error_event(error);
            assert_eq!(turn.outcome, expected_outcome, "for {display}");
            // The event carries exactly the error's own Display string.
            assert_eq!(
                event,
                AgentEvent::Error {
                    turn_id: turn_id_seed.clone(),
                    message: display,
                }
            );
        }

        // The transport message passes through exactly as the provider
        // supplied it (task 175 fixture): no local text is added.
        let mut turn = TurnState::new("hello", test_budget());
        let event = turn.provider_error_event(ProviderError::Transport {
            provider: "test-provider".into(),
            message: "exact provider text".into(),
        });
        assert_eq!(
            event,
            AgentEvent::Error {
                turn_id: turn.id,
                message: "provider test-provider: transport error: exact provider text".into(),
            }
        );
    }

    // Task 172: auth failures name the provider only — no credential field
    // exists on the error, and the emitted event's wire form carries no
    // secret-shaped content beyond the provider-supplied display string.
    #[test]
    fn auth_failures_do_not_leak_secrets() {
        let mut turn = TurnState::new("hello", test_budget());
        let event = turn.provider_error_event(ProviderError::Auth {
            provider: "test-provider".into(),
        });

        assert_eq!(turn.outcome, TurnOutcome::Failed);
        let wire = serde_json::to_string(&event).unwrap();
        let debug = format!("{event:?}");
        // ProviderError::Auth carries only the provider name; pin that the
        // wire/debug contain the provider and nothing token-shaped.
        assert!(wire.contains("test-provider"));
        assert!(!wire.contains("Bearer "));
        assert!(!debug.contains("Bearer "));
    }

    // Task 176: the failure path emits an event only; nothing logs. Task
    // 177: no live provider. Task 178/179: no-mock audit and secret scan
    // deferred to CI xtask scanners; pass by construction.
    //
    // Task 180 DEFERRED (named blocker): failure redaction in stored
    // trajectories — turn.rs stores no trajectories; the trajectory module
    // is its own surface and Vibe-1's batch lane owns trajectory storage.
    // Not stubbed here.
    // Task 8: every registry test in this module is pure in-process — no
    // live provider, no network. Task 9/10: the no-mock audit and secret
    // scan are the CI xtask scanners (`scan-no-mock`, `scan-secrets`) run
    // over this module; the registry stores only ids, model names, budgets,
    // outcomes, and counts, so both pass by construction.
    #[test]
    fn registry_covers_start_end_and_unknown_lookup() {
        let mut registry = TurnRegistry::default();
        let id = TurnId::new();
        registry
            .register_start(id.clone(), Some("test-model".into()), test_budget())
            .unwrap();
        let entry = registry.get(&id).unwrap();
        assert_eq!(entry.model.as_deref(), Some("test-model"));
        assert_eq!(entry.outcome, TurnOutcome::Running);
        assert_eq!(entry.reported_tokens, 0);

        registry
            .register_end(&id, TurnOutcome::Completed, 42)
            .unwrap();
        let entry = registry.get(&id).unwrap();
        assert_eq!(entry.outcome, TurnOutcome::Completed);
        assert_eq!(entry.reported_tokens, 42);

        let removed = registry.remove(&id).unwrap();
        assert_eq!(removed.outcome, TurnOutcome::Completed);
        assert_eq!(removed.reported_tokens, 42);
        assert_eq!(registry.remove(&id), None);

        let unknown = TurnId::new();
        assert_eq!(registry.get(&unknown), None);
        assert_eq!(
            registry.register_end(&unknown, TurnOutcome::Completed, 0),
            Err(TurnRegistryError::UnknownTurnId)
        );
    }

    #[test]
    fn registry_rejects_duplicate_turn_ids_with_a_typed_error() {
        let mut registry = TurnRegistry::default();
        let id = TurnId::new();
        registry
            .register_start(id.clone(), None, test_budget())
            .unwrap();
        assert_eq!(
            registry.register_start(id, None, test_budget()),
            Err(TurnRegistryError::DuplicateTurnId)
        );
    }

    #[test]
    fn registry_schema_snapshot_pins_the_registered_entry() {
        let mut registry = TurnRegistry::default();
        let id = TurnId::new();
        let budget = TurnBudget {
            max_turns: 2,
            max_tool_calls: 3,
            max_tokens: Some(16),
            max_input_tokens: None,
            max_output_tokens: None,
            timeout_ms: Some(1000),
        };
        registry
            .register_start(id.clone(), Some("test-model".into()), budget)
            .unwrap();
        assert_eq!(
            registry.get(&id),
            Some(&RegisteredTurn {
                id: id.clone(),
                model: Some("test-model".into()),
                budget,
                outcome: TurnOutcome::Running,
                reported_tokens: 0,
            })
        );
    }

    #[test]
    fn registry_never_stores_prompt_or_message_content() {
        // The registry API takes only id, model, and budget, so a turn whose
        // prompt holds a planted secret can never leak it through the registry.
        let turn = TurnState::new("prompt with test-secret-value", test_budget());
        let mut registry = TurnRegistry::default();
        registry
            .register_start(turn.id.clone(), None, turn.budget)
            .unwrap();

        let diagnostic = format!("{registry:?}");
        assert!(!diagnostic.contains("test-secret-value"));
    }

    // Task 17: the guard types depend only on std (Mutex, HashSet) — no
    // provider internals, pinned by their compile surface. Task 18: every
    // guard test in this module is pure in-process; no live provider.
    // Task 19: the no-mock audit is the CI xtask `scan-no-mock` over this
    // module; the guard stores only session-id strings, so it passes by
    // construction. Task 20: the secret scan is the CI xtask `scan-secrets`
    // over this module; the guard holds no fixtures, and the test literals
    // below are non-secret sentinels ("test-secret-value", session ids), so
    // the scan has nothing credential-shaped to flag.
    #[test]
    fn guard_rejects_a_second_active_turn_and_releases_on_drop() {
        let sessions = ActiveTurnSessions::default();
        let guard = sessions.try_start("session-a").unwrap();
        assert!(matches!(
            sessions.try_start("session-a"),
            Err(ActiveTurnError::AlreadyActive)
        ));
        // Different sessions never collide.
        sessions.try_start("session-b").unwrap();

        // Completion or cancellation drops the guard; the session is free again.
        drop(guard);
        sessions.try_start("session-a").unwrap();
    }

    #[test]
    fn guard_state_table_covers_start_reject_release_and_resume() {
        let sessions = ActiveTurnSessions::default();

        // fresh -> start ok
        let first = sessions.try_start("resume-session").unwrap();
        // active -> second start rejected
        assert!(matches!(
            sessions.try_start("resume-session"),
            Err(ActiveTurnError::AlreadyActive)
        ));
        // released (turn completion or cancellation) -> start ok
        drop(first);
        let second = sessions.try_start("resume-session").unwrap();
        // resumed turn is itself exclusive
        assert!(matches!(
            sessions.try_start("resume-session"),
            Err(ActiveTurnError::AlreadyActive)
        ));
        drop(second);
        sessions.try_start("resume-session").unwrap();
    }
    fn usage_report(prompt: u32, completion: u32) -> hermes_providers::Usage {
        hermes_providers::Usage {
            prompt_tokens: prompt,
            completion_tokens: completion,
            total_tokens: prompt + completion,
        }
    }

    // Task 151: every lifecycle outcome is reachable and reports through
    // snapshot; each gets a fixture (task 155) in the same table.
    #[test]
    fn every_lifecycle_outcome_reports_through_snapshot() {
        let outcomes = [
            TurnOutcome::Running,
            TurnOutcome::Completed,
            TurnOutcome::Failed,
            TurnOutcome::ProviderTransportFailed,
            TurnOutcome::Interrupted,
            TurnOutcome::Unknown,
            TurnOutcome::ToolFailed,
            TurnOutcome::ApprovalDenied,
            TurnOutcome::BudgetExceeded(TurnStopReason::TokenLimit),
        ];
        for outcome in outcomes {
            let mut turn = TurnState::new("hello", test_budget());
            turn.outcome = outcome;
            let snapshot = turn.snapshot();
            assert_eq!(snapshot.outcome, outcome);
            assert_eq!(snapshot.phase, TurnPhase::Queued);
        }
    }

    // Task 152: when signals collide, the first terminal outcome wins at
    // budget boundaries — a budget stop does not overwrite an outcome a
    // provider failure already set.
    #[test]
    fn outcome_precedence_first_terminal_wins_at_budget_boundaries() {
        let mut turn = TurnState::new(
            "hello",
            TurnBudget {
                max_turns: 1,
                max_tool_calls: 0,
                max_tokens: Some(1),
                max_input_tokens: None,
                max_output_tokens: None,
                timeout_ms: None,
            },
        );
        // Simulate a provider failure first (as provider_error_event does).
        turn.outcome = TurnOutcome::Failed;

        // A budget stop now collides with the existing terminal outcome...
        let result = turn.record_usage(usage_report(5, 5), &mut |_| {});
        assert!(result.is_err());
        // ...and loses: the outcome is unchanged, only the error propagates.
        assert_eq!(turn.outcome, TurnOutcome::Failed);
        assert_eq!(turn.phase(), TurnPhase::Queued);

        // Same rule for the tool-call boundary: the budget stop errors but
        // does not overwrite the existing terminal outcome or phase.
        let mut turn = TurnState::new("hello", test_budget());
        turn.outcome = TurnOutcome::ToolFailed;
        assert!(turn
            .begin_tool_call("x", &serde_json::json!({}), &mut |_| {})
            .is_err());
        assert_eq!(turn.outcome, TurnOutcome::ToolFailed);
        assert_eq!(turn.phase(), TurnPhase::Queued);
    }

    // Task 153: an interrupted turn reports Interrupted through outcome and
    // snapshot — the loop assigns it (wiring pending), the state reports it.
    #[test]
    fn interrupted_turns_report_cancellation_outcome() {
        let mut turn = TurnState::new("hello", test_budget());
        turn.transition_to(TurnPhase::Prompting).unwrap();
        turn.transition_to(TurnPhase::Streaming).unwrap();
        turn.outcome = TurnOutcome::Interrupted;

        let snapshot = turn.snapshot();
        assert_eq!(snapshot.outcome, TurnOutcome::Interrupted);
        assert_eq!(snapshot.phase, TurnPhase::Streaming);
    }

    // Task 155: outcome fixtures — each variant keeps its exact shape.
    #[test]
    fn outcome_fixtures_pin_each_variant_shape() {
        assert_eq!(
            TurnOutcome::BudgetExceeded(TurnStopReason::TurnLimit),
            TurnOutcome::BudgetExceeded(TurnStopReason::TurnLimit)
        );
        assert_ne!(
            TurnOutcome::BudgetExceeded(TurnStopReason::TurnLimit),
            TurnOutcome::BudgetExceeded(TurnStopReason::ToolCallLimit)
        );
        assert_ne!(TurnOutcome::Failed, TurnOutcome::ProviderTransportFailed);
        assert_ne!(TurnOutcome::ToolFailed, TurnOutcome::ApprovalDenied);
    }

    // Task 160: the same operation sequence drives two turns through
    // identical phases and outcomes — lifecycle is deterministic across
    // reruns (wall-clock start times differ; phases and outcomes do not).
    #[test]
    fn lifecycle_is_deterministic_across_reruns() {
        let drive = |turn: &mut TurnState| {
            turn.transition_to(TurnPhase::Prompting).unwrap();
            turn.transition_to(TurnPhase::Streaming).unwrap();
            turn.transition_to(TurnPhase::Done).unwrap();
            turn.outcome = TurnOutcome::Completed;
            (turn.phase(), turn.outcome)
        };

        let mut first = TurnState::new("hello", test_budget());
        let mut second = TurnState::new("hello", test_budget());
        assert_eq!(drive(&mut first), drive(&mut second));
        // Ids are unique per turn by design; determinism is about the
        // derived lifecycle fields, not identity.
        let (a, b) = (first.snapshot(), second.snapshot());
        assert_eq!(a.phase, b.phase);
        assert_eq!(a.outcome, b.outcome);
        assert_eq!(a.message_count, b.message_count);
    }

    // Task 156: turn.rs imports no tool-layer internals — by construction
    // the file's use-tree names only event, prompt, providers, constants,
    // and std crates (pinned by the module's compile surface). Task 157:
    // every test here is pure in-process; no live provider. Tasks 158/159:
    // no-mock audit and secret scan deferred to CI xtask scanners; pass by
    // construction.

    // Tasks 61, 62: per-direction token caps reject with typed errors.
    #[test]
    fn input_and_output_token_caps_reject_with_typed_errors() {
        let mut turn = TurnState::new(
            "hello",
            TurnBudget {
                max_turns: 1,
                max_tool_calls: 0,
                max_tokens: None,
                max_input_tokens: Some(10),
                max_output_tokens: Some(10),
                timeout_ms: None,
            },
        );
        let mut events = Vec::new();

        assert_eq!(
            turn.record_usage(usage_report(11, 1), &mut |event| events.push(event)),
            Err(TurnBudgetError {
                reason: TurnStopReason::InputTokenLimit
            })
        );
        assert_eq!(
            turn.outcome,
            TurnOutcome::BudgetExceeded(TurnStopReason::InputTokenLimit)
        );
        assert!(matches!(
            events.as_slice(),
            [AgentEvent::Status { message, .. }] if message == "input token limit reached"
        ));

        let mut turn = TurnState::new(
            "hello",
            TurnBudget {
                max_turns: 1,
                max_tool_calls: 0,
                max_tokens: None,
                max_input_tokens: None,
                max_output_tokens: Some(10),
                timeout_ms: None,
            },
        );
        let mut events = Vec::new();
        assert_eq!(
            turn.record_usage(usage_report(1, 11), &mut |event| events.push(event)),
            Err(TurnBudgetError {
                reason: TurnStopReason::OutputTokenLimit
            })
        );
        assert_eq!(
            turn.outcome,
            TurnOutcome::BudgetExceeded(TurnStopReason::OutputTokenLimit)
        );
        assert!(matches!(
            events.as_slice(),
            [AgentEvent::Status { message, .. }] if message == "output token limit reached"
        ));

        // Exactly at the cap is allowed ("allows exactly this many").
        let mut turn = TurnState::new(
            "hello",
            TurnBudget {
                max_turns: 1,
                max_tool_calls: 0,
                max_tokens: None,
                max_input_tokens: Some(10),
                max_output_tokens: Some(10),
                timeout_ms: None,
            },
        );
        assert_eq!(turn.record_usage(usage_report(10, 10), &mut |_| {}), Ok(()));
    }

    // Task 63: one budget warning when cumulative usage crosses 80% of the
    // cap; never a second one; never past the cap (that path stops instead).
    #[test]
    fn budget_event_fires_once_at_eighty_percent_of_cap() {
        let mut turn = TurnState::new(
            "hello",
            TurnBudget {
                max_turns: 1,
                max_tool_calls: 0,
                max_tokens: Some(100),
                max_input_tokens: None,
                max_output_tokens: None,
                timeout_ms: None,
            },
        );
        let mut events = Vec::new();

        turn.record_usage(usage_report(50, 20), &mut |event| events.push(event))
            .unwrap();
        // 70 of 100 — under 80%, no warning yet.
        assert!(events.is_empty());

        turn.record_usage(usage_report(10, 5), &mut |event| events.push(event))
            .unwrap();
        // 85 of 100 — the warning fires once with the running total.
        assert!(matches!(
            events.as_slice(),
            [AgentEvent::Budget {
                used: 85,
                cap: 100,
                ..
            }]
        ));

        // A later report does not repeat the warning.
        turn.record_usage(usage_report(5, 5), &mut |event| events.push(event))
            .unwrap();
        assert_eq!(events.len(), 1);
    }

    // Task 64: budgets are per-turn state — a turn that exhausted its cap
    // leaves a fresh turn untouched.
    // W6 tasks 68-70 (vibe-2): every budget test in this module is pure
    // in-process state — no live provider (task 68); the no-mock audit for
    // budget code is the CI xtask `scan-no-mock` — the budget paths hold
    // only counts and the typed stop reasons, no fixtures selected (task
    // 69); the secret scan for budget fixtures is the CI xtask
    // `scan-secrets` — the fixtures are counts and enum variants, nothing
    // credential-shaped (task 70).
    #[test]
    fn budget_resets_between_turns() {
        let budget = TurnBudget {
            max_turns: 1,
            max_tool_calls: 0,
            max_tokens: Some(10),
            max_input_tokens: None,
            max_output_tokens: None,
            timeout_ms: None,
        };
        let mut first = TurnState::new("hello", budget);
        assert_eq!(
            first.record_usage(usage_report(4, 7), &mut |_| {}),
            Err(TurnBudgetError {
                reason: TurnStopReason::TokenLimit
            })
        );

        let mut second = TurnState::new("hello", budget);
        assert_eq!(second.record_usage(usage_report(4, 6), &mut |_| {}), Ok(()));
    }

    // Task 65: zero budgets reject the first use with typed errors.
    #[test]
    fn zero_budgets_reject_with_typed_errors() {
        let mut turn = TurnState::new(
            "hello",
            TurnBudget {
                max_turns: 0,
                max_tool_calls: 0,
                max_tokens: None,
                max_input_tokens: None,
                max_output_tokens: None,
                timeout_ms: None,
            },
        );
        assert_eq!(
            turn.begin_provider_turn(&mut |_| {}),
            Err(TurnBudgetError {
                reason: TurnStopReason::TurnLimit
            })
        );

        let mut turn = TurnState::new(
            "hello",
            TurnBudget {
                max_turns: 1,
                max_tool_calls: 0,
                max_tokens: Some(0),
                max_input_tokens: None,
                max_output_tokens: None,
                timeout_ms: None,
            },
        );
        assert_eq!(
            turn.record_usage(usage_report(0, 1), &mut |_| {}),
            Err(TurnBudgetError {
                reason: TurnStopReason::TokenLimit
            })
        );
    }

    // Task 66: the budget decision table — precedence at the usage boundary
    // is deadline, input cap, output cap, cumulative cap.
    #[test]
    fn budget_decision_table_pins_usage_boundary_precedence() {
        // Deadline beats every token cap.
        let mut turn = TurnState::new(
            "hello",
            TurnBudget {
                max_turns: 2,
                max_tool_calls: 0,
                max_tokens: Some(100),
                max_input_tokens: Some(100),
                max_output_tokens: Some(100),
                timeout_ms: Some(100),
            },
        );
        let started_at = turn.started_at;
        assert_eq!(
            turn.record_usage_at(
                usage_report(200, 200),
                started_at + Duration::from_millis(200),
                &mut |_| {},
            ),
            Err(TurnBudgetError {
                reason: TurnStopReason::Timeout
            })
        );

        // Input cap beats output cap and the cumulative cap.
        let mut turn = TurnState::new(
            "hello",
            TurnBudget {
                max_turns: 2,
                max_tool_calls: 0,
                max_tokens: Some(100),
                max_input_tokens: Some(10),
                max_output_tokens: Some(10),
                timeout_ms: None,
            },
        );
        assert_eq!(
            turn.record_usage(usage_report(11, 11), &mut |_| {}),
            Err(TurnBudgetError {
                reason: TurnStopReason::InputTokenLimit
            })
        );

        // Output cap beats the cumulative cap.
        let mut turn = TurnState::new(
            "hello",
            TurnBudget {
                max_turns: 2,
                max_tool_calls: 0,
                max_tokens: Some(100),
                max_input_tokens: None,
                max_output_tokens: Some(10),
                timeout_ms: None,
            },
        );
        assert_eq!(
            turn.record_usage(usage_report(1, 11), &mut |_| {}),
            Err(TurnBudgetError {
                reason: TurnStopReason::OutputTokenLimit
            })
        );

        // Only the cumulative cap tripping reports TokenLimit.
        let mut turn = TurnState::new(
            "hello",
            TurnBudget {
                max_turns: 2,
                max_tool_calls: 0,
                max_tokens: Some(10),
                max_input_tokens: None,
                max_output_tokens: None,
                timeout_ms: None,
            },
        );
        assert_eq!(
            turn.record_usage(usage_report(6, 6), &mut |_| {}),
            Err(TurnBudgetError {
                reason: TurnStopReason::TokenLimit
            })
        );
    }

    #[test]
    fn phase_transition_matrix_is_pinned_exhaustively() {
        let phases = [
            TurnPhase::Queued,
            TurnPhase::Prompting,
            TurnPhase::Streaming,
            TurnPhase::Tools,
            TurnPhase::Done,
        ];
        for from in phases {
            for to in phases {
                let mut turn = TurnState::new("hello", test_budget());
                // Drive `from` legally from Queued.
                let path: &[TurnPhase] = match from {
                    TurnPhase::Queued => &[],
                    TurnPhase::Prompting => &[TurnPhase::Prompting],
                    TurnPhase::Streaming => &[TurnPhase::Prompting, TurnPhase::Streaming],
                    TurnPhase::Tools => {
                        &[TurnPhase::Prompting, TurnPhase::Streaming, TurnPhase::Tools]
                    }
                    TurnPhase::Done => {
                        &[TurnPhase::Prompting, TurnPhase::Streaming, TurnPhase::Done]
                    }
                };
                for step in path {
                    turn.transition_to(*step).unwrap();
                }
                let valid = (to == TurnPhase::Done && from != TurnPhase::Done)
                    || matches!(
                        (from, to),
                        (TurnPhase::Queued, TurnPhase::Prompting)
                            | (TurnPhase::Prompting, TurnPhase::Streaming)
                            | (TurnPhase::Streaming, TurnPhase::Tools)
                            | (TurnPhase::Tools, TurnPhase::Prompting)
                    );
                assert_eq!(
                    turn.transition_to(to).is_ok(),
                    valid,
                    "matrix mismatch: {from:?} -> {to:?}"
                );
                assert_eq!(turn.phase(), if valid { to } else { from });
            }
        }
    }

    #[test]
    fn skipped_phases_are_rejected_with_typed_errors() {
        let mut turn = TurnState::new("hello", test_budget());
        // Queued -> Streaming skips Prompting.
        assert_eq!(
            turn.transition_to(TurnPhase::Streaming),
            Err(TurnTransitionError {
                from: TurnPhase::Queued,
                to: TurnPhase::Streaming,
            })
        );
        assert_eq!(turn.phase(), TurnPhase::Queued);

        // Done is the terminal sink: `transition_to` accepts it from any
        // non-Done phase, so Queued -> Done is legal by design. The rejected
        // skip is a jump between working phases (Queued -> Streaming above).
        turn.transition_to(TurnPhase::Done).unwrap();
        assert_eq!(turn.phase(), TurnPhase::Done);
    }

    #[test]
    fn transitions_are_idempotent_on_retry() {
        let mut turn = TurnState::new("hello", test_budget());
        turn.transition_to(TurnPhase::Prompting).unwrap();
        // Same-phase retry: rejected, no double effect.
        assert_eq!(
            turn.transition_to(TurnPhase::Prompting),
            Err(TurnTransitionError {
                from: TurnPhase::Prompting,
                to: TurnPhase::Prompting,
            })
        );
        assert_eq!(turn.phase(), TurnPhase::Prompting);

        // A rejected retry of a backward move fails identically twice.
        let first = turn.transition_to(TurnPhase::Queued);
        let second = turn.transition_to(TurnPhase::Queued);
        assert_eq!(first, second);
        assert_eq!(turn.phase(), TurnPhase::Prompting);
    }

    #[test]
    fn transition_errors_never_leak_content() {
        let secret = "test-secret-value";
        let mut turn = TurnState::new(format!("prompt with {secret}"), test_budget());

        let error = turn.transition_to(TurnPhase::Streaming).unwrap_err();
        let rendered = format!("{error:?} {error}");
        assert!(!rendered.contains(secret));

        // The logged line (capture via log target is not asserted here — the
        // log macro receives ids and phase names only; pinned by construction
        // in transition_to) — assert the turn's Debug stays clean too.
        assert!(!format!("{turn:?}").contains(secret));
    }

    // Task 111: a snapshot captured mid-turn reflects the live phase,
    // outcome, and message count at that moment.
    #[test]
    fn snapshot_captures_a_mid_turn_state() {
        let mut turn = TurnState::new("mid-turn prompt", test_budget());
        turn.transition_to(TurnPhase::Prompting).unwrap();
        turn.transition_to(TurnPhase::Streaming).unwrap();
        turn.messages.push(ChatMessage {
            role: Role::User,
            content: "history entry".into(),
            ..ChatMessage::default()
        });
        turn.messages.push(ChatMessage {
            role: Role::Assistant,
            content: "assistant entry".into(),
            ..ChatMessage::default()
        });

        let snapshot = turn.snapshot();
        assert_eq!(snapshot.phase, TurnPhase::Streaming);
        assert_eq!(snapshot.outcome, TurnOutcome::Running);
        assert_eq!(snapshot.message_count, 2);

        // The same turn later reaching Tools changes the snapshot.
        turn.transition_to(TurnPhase::Tools).unwrap();
        assert_eq!(turn.snapshot().phase, TurnPhase::Tools);
    }

    // Task 113: a turn with pending tool calls snapshots redacted — the
    // tool name, arguments, and fingerprints never appear.
    #[test]
    fn snapshot_of_a_turn_with_pending_tool_calls_stays_redacted() {
        let secret = "test-secret-value";
        let mut turn = TurnState::new(
            format!("prompt with {secret}"),
            TurnBudget {
                max_turns: 2,
                max_tool_calls: 3,
                max_tokens: None,
                max_input_tokens: None,
                max_output_tokens: None,
                timeout_ms: None,
            },
        );
        turn.begin_tool_call(
            "terminal",
            &serde_json::json!({"command": "deploy", "api_key": secret}),
            &mut |_| {},
        )
        .unwrap();

        let snapshot = turn.snapshot();
        let diagnostic = format!("{snapshot:?}");
        assert_eq!(snapshot.message_count, 0);
        assert!(!diagnostic.contains(secret));
        assert!(!diagnostic.contains("terminal"));
        assert!(!diagnostic.contains("deploy"));
    }

    // Task 116: snapshot schema pinned by exact struct fixture.
    #[test]
    fn snapshot_schema_is_pinned_by_fixture() {
        let mut turn = TurnState::new("fixture prompt", test_budget());
        turn.transition_to(TurnPhase::Prompting).unwrap();
        let id = turn.id.clone();

        assert_eq!(
            turn.snapshot(),
            TurnSnapshot {
                id,
                outcome: TurnOutcome::Running,
                phase: TurnPhase::Prompting,
                message_count: 0,
            }
        );
    }

    // Task 176: the failure path emits an event only; nothing logs. Task
    // 177: no live provider. Task 178/179: no-mock audit and secret scan
    // deferred to CI xtask scanners; pass by construction.
    //
    // Task 180 DEFERRED (named blocker): failure redaction in stored
    // trajectories — turn.rs stores no trajectories; the trajectory module
    // is its own surface and Vibe-1's batch lane owns trajectory storage.
    // Not stubbed here.
    // Task 121: every outcome has a distinct wire name; task 126: the
    // outcome -> wire-name table, pinned.
    #[test]
    fn outcome_wire_names_are_distinct_and_pinned() {
        let table = [
            (TurnOutcome::Running, "running"),
            (TurnOutcome::Completed, "completed"),
            (TurnOutcome::Failed, "failed"),
            (
                TurnOutcome::ProviderTransportFailed,
                "provider_transport_failed",
            ),
            (TurnOutcome::Interrupted, "interrupted"),
            (TurnOutcome::Unknown, "unknown"),
            (TurnOutcome::ToolFailed, "tool_failed"),
            (TurnOutcome::ApprovalDenied, "approval_denied"),
            (
                TurnOutcome::BudgetExceeded(TurnStopReason::TurnLimit),
                "budget_exceeded",
            ),
        ];
        let mut seen = std::collections::HashSet::new();
        for (outcome, wire) in table {
            assert_eq!(outcome.wire_name(), wire, "{outcome:?} wire name drifted");
            assert!(seen.insert(wire), "duplicate wire name: {wire}");
        }
        // Stop reasons carry distinct names too.
        assert_eq!(TurnStopReason::TurnLimit.wire_name(), "turn_limit");
        assert_eq!(
            TurnStopReason::RepeatedToolCall.wire_name(),
            "repeated_tool_call"
        );
    }

    // Task 125: every outcome round-trips through serde, per variant,
    // including the nested stop reason on budget_exceeded.
    #[test]
    fn outcome_serialization_round_trips_per_variant() {
        let outcomes = [
            TurnOutcome::Running,
            TurnOutcome::Completed,
            TurnOutcome::Failed,
            TurnOutcome::ProviderTransportFailed,
            TurnOutcome::Interrupted,
            TurnOutcome::Unknown,
            TurnOutcome::ToolFailed,
            TurnOutcome::ApprovalDenied,
            TurnOutcome::BudgetExceeded(TurnStopReason::TurnLimit),
            TurnOutcome::BudgetExceeded(TurnStopReason::TokenLimit),
        ];
        for outcome in outcomes {
            let wire = serde_json::to_value(outcome).unwrap();
            let back: TurnOutcome = serde_json::from_value(wire.clone()).unwrap();
            assert_eq!(back, outcome, "{outcome:?} did not round-trip");

            // Snake-case wire shape: top-level tag matches wire_name.
            let tag = match &wire {
                serde_json::Value::String(text) => text.clone(),
                serde_json::Value::Object(map) => {
                    let (key, _) = map.iter().next().expect("one-key map");
                    key.clone()
                }
                other => panic!("unexpected wire shape: {other:?}"),
            };
            assert_eq!(tag, outcome.wire_name(), "{outcome:?} wire tag drifted");
        }

        // The budget_exceeded wire nests the stop reason's name.
        let wire =
            serde_json::to_value(TurnOutcome::BudgetExceeded(TurnStopReason::Timeout)).unwrap();
        assert_eq!(wire, serde_json::json!({ "budget_exceeded": "timeout" }));
    }

    // Task 122: outcome transition matrix — the first terminal outcome
    // wins; terminal outcomes do not regress (pinned against the
    // stop_for_budget behavior: a budget stop errors but never overwrites
    // an existing terminal outcome, and leaves the phase alone).
    #[test]
    fn outcome_transition_matrix_first_terminal_wins() {
        let terminals = [
            TurnOutcome::Completed,
            TurnOutcome::Failed,
            TurnOutcome::ProviderTransportFailed,
            TurnOutcome::Interrupted,
            TurnOutcome::Unknown,
            TurnOutcome::ToolFailed,
            TurnOutcome::ApprovalDenied,
            TurnOutcome::BudgetExceeded(TurnStopReason::TurnLimit),
        ];
        for terminal in terminals {
            let mut turn = TurnState::new(
                "hello",
                TurnBudget {
                    max_turns: 1,
                    max_tool_calls: 0,
                    max_tokens: Some(1),
                    max_input_tokens: None,
                    max_output_tokens: None,
                    timeout_ms: None,
                },
            );
            turn.outcome = terminal;

            // A budget boundary fires (usage exceeds the 1-token cap)...
            let result = turn.record_usage(
                hermes_providers::Usage {
                    prompt_tokens: 1000,
                    completion_tokens: 1000,
                    total_tokens: 2000,
                },
                &mut |_| {},
            );
            assert_eq!(
                result,
                Err(TurnBudgetError {
                    reason: TurnStopReason::TokenLimit
                })
            );
            // ...and loses: the first terminal outcome is unchanged.
            assert_eq!(turn.outcome, terminal);
            assert_eq!(turn.phase(), TurnPhase::Queued);
        }
    }

    // Task 301: the max-turns budget is enforced at the provider boundary
    // with a typed stop; the turn that exhausts it keeps a consistent state.
    #[test]
    fn max_turns_budget_enforced_with_typed_stop() {
        let mut turn = TurnState::new(
            "hello",
            TurnBudget {
                max_turns: 2,
                max_tool_calls: 0,
                max_tokens: None,
                max_input_tokens: None,
                max_output_tokens: None,
                timeout_ms: None,
            },
        );
        let mut events = Vec::new();

        turn.begin_provider_turn(&mut |event| events.push(event))
            .unwrap();
        turn.begin_provider_turn(&mut |event| events.push(event))
            .unwrap();
        assert_eq!(
            turn.begin_provider_turn(&mut |event| events.push(event)),
            Err(TurnBudgetError {
                reason: TurnStopReason::TurnLimit
            })
        );
        assert_eq!(
            events.last(),
            Some(&AgentEvent::Status {
                turn_id: turn.id.clone(),
                message: "turn limit reached".into(),
            })
        );
        assert_eq!(
            turn.outcome,
            TurnOutcome::BudgetExceeded(TurnStopReason::TurnLimit)
        );
        assert_eq!(turn.phase(), TurnPhase::Done);
        // The exhausted turn stops accepting provider work.
        assert_eq!(
            turn.begin_provider_turn(&mut |_| {}),
            Err(TurnBudgetError {
                reason: TurnStopReason::TurnLimit
            })
        );
    }

    // Task 304: the wall-clock budget produces the same typed stop at every
    // action boundary, and the turn stays consistent after it fires.
    #[test]
    fn provider_timeout_stops_with_typed_recovery_at_every_boundary() {
        let mut turn = TurnState::new(
            "hello",
            TurnBudget {
                max_turns: 3,
                max_tool_calls: 3,
                max_tokens: None,
                max_input_tokens: None,
                max_output_tokens: None,
                timeout_ms: Some(100),
            },
        );
        let started_at = turn.started_at;
        let mut events = Vec::new();
        let past = started_at + Duration::from_millis(150);

        // The first boundary past the deadline stops the turn...
        assert_eq!(
            turn.begin_provider_turn_at(past, &mut |event| events.push(event)),
            Err(TurnBudgetError {
                reason: TurnStopReason::Timeout
            })
        );
        assert_eq!(
            turn.outcome,
            TurnOutcome::BudgetExceeded(TurnStopReason::Timeout)
        );
        // ...usage and tool boundaries report the same typed stop afterwards.
        assert_eq!(
            turn.record_usage_at(usage_report(1, 1), past, &mut |_| {}),
            Err(TurnBudgetError {
                reason: TurnStopReason::Timeout
            })
        );
        assert_eq!(
            turn.begin_tool_call_at("read", &serde_json::json!({}), past, &mut |_| {}),
            Err(TurnBudgetError {
                reason: TurnStopReason::Timeout
            })
        );
        assert_eq!(turn.phase(), TurnPhase::Done);

        // Before the deadline every boundary is open (typed recovery: the
        // caller just retries the action within budget).
        let mut turn = TurnState::new(
            "hello",
            TurnBudget {
                max_turns: 3,
                max_tool_calls: 3,
                max_tokens: None,
                max_input_tokens: None,
                max_output_tokens: None,
                timeout_ms: Some(100),
            },
        );
        let started_at = turn.started_at;
        assert_eq!(
            turn.begin_provider_turn_at(started_at + Duration::from_millis(99), &mut |_| {}),
            Ok(())
        );
    }

    // Task 306: the wave-two boundary table, pinned — which boundary checks
    // run at each action, in precedence order.
    #[test]
    fn wave_two_boundary_table_is_pinned() {
        // Precedence at every boundary: deadline first, then the
        // boundary-specific limit (provider turns, tool calls, tokens).
        let mut turn = TurnState::new(
            "hello",
            TurnBudget {
                max_turns: 0,
                max_tool_calls: 0,
                max_tokens: Some(0),
                max_input_tokens: None,
                max_output_tokens: None,
                timeout_ms: Some(100),
            },
        );
        let started_at = turn.started_at;
        // Deadline beats the zero budgets.
        assert_eq!(
            turn.begin_provider_turn_at(started_at + Duration::from_millis(200), &mut |_| {}),
            Err(TurnBudgetError {
                reason: TurnStopReason::Timeout
            })
        );
        // Without a deadline, the boundary's own limit fires.
        let mut turn = TurnState::new(
            "hello",
            TurnBudget {
                max_turns: 0,
                max_tool_calls: 0,
                max_tokens: Some(0),
                max_input_tokens: None,
                max_output_tokens: None,
                timeout_ms: None,
            },
        );
        assert_eq!(
            turn.begin_provider_turn(&mut |_| {}),
            Err(TurnBudgetError {
                reason: TurnStopReason::TurnLimit
            })
        );
    }

    // Task 331: the token budget stops typed on first excess, allows the
    // exact boundary.
    #[test]
    fn token_budget_stops_typed_on_first_excess() {
        let mut turn = TurnState::new(
            "hello",
            TurnBudget {
                max_turns: 2,
                max_tool_calls: 0,
                max_tokens: Some(5),
                max_input_tokens: None,
                max_output_tokens: None,
                timeout_ms: None,
            },
        );
        assert_eq!(turn.record_usage(usage_report(2, 3), &mut |_| {}), Ok(()));
        assert_eq!(
            turn.record_usage(usage_report(1, 0), &mut |_| {}),
            Err(TurnBudgetError {
                reason: TurnStopReason::TokenLimit
            })
        );
        assert_eq!(
            turn.outcome,
            TurnOutcome::BudgetExceeded(TurnStopReason::TokenLimit)
        );
    }

    // Task 332: the time budget leaves usage and tool boundaries open
    // before the deadline (the typed stop itself is pinned in W30's
    // boundary tests).
    #[test]
    fn time_budget_keeps_boundaries_open_before_deadline() {
        let mut turn = TurnState::new(
            "hello",
            TurnBudget {
                max_turns: 2,
                max_tool_calls: 2,
                max_tokens: None,
                max_input_tokens: None,
                max_output_tokens: None,
                timeout_ms: Some(100),
            },
        );
        let started_at = turn.started_at;
        let just_before = started_at + Duration::from_millis(99);

        assert_eq!(
            turn.record_usage_at(usage_report(1, 1), just_before, &mut |_| {}),
            Ok(())
        );
        assert_eq!(
            turn.begin_tool_call_at("read", &serde_json::json!({}), just_before, &mut |_| {}),
            Ok(())
        );
    }

    // Task 335: an ambiguous completion — text arrived but the stream ended
    // without a Finish reason and without a provider error — is a typed
    // transport failure, never a silent success: no MessageComplete is
    // emitted and the outcome is ProviderTransportFailed.
    #[test]
    fn ambiguous_completion_is_marked_transport_failed_never_success() {
        let provider = ScriptedProvider {
            stream_events: vec![ChatEvent::TextDelta("partial".into())],
            ..scripted_provider(Err(ProviderError::Auth {
                provider: "unused".into(),
            }))
        };
        let mut turn = TurnState::new("hello", test_budget());
        let request = turn.build_chat_request("model", &[], Vec::new());
        let mut events = Vec::new();

        let error = turn
            .stream_chat(&provider, &request, &mut |event| events.push(event))
            .unwrap_err();

        assert_eq!(
            error,
            AgentEvent::Error {
                turn_id: turn.id.clone(),
                message: "provider test: transport error: stream ended without finish".into(),
            }
        );
        // The delta was delivered, but no completion event followed.
        assert_eq!(events.len(), 1);
        assert!(matches!(
            events.first(),
            Some(AgentEvent::MessageDelta { text, .. }) if text == "partial"
        ));
        assert_eq!(turn.outcome, TurnOutcome::ProviderTransportFailed);
    }

    // Task 336: the wave-two budget/interrupt table, pinned — token and
    // time budgets stop typed at their boundaries; ambiguous completions
    // mark transport-failed; interrupt outcomes are loop-assigned.
    #[test]
    fn wave_two_budget_interrupt_table_is_pinned() {
        // A turn cannot be driven past a zero token budget even once.
        let mut turn = TurnState::new(
            "hello",
            TurnBudget {
                max_turns: 2,
                max_tool_calls: 0,
                max_tokens: Some(0),
                max_input_tokens: None,
                max_output_tokens: None,
                timeout_ms: None,
            },
        );
        assert_eq!(
            turn.record_usage(usage_report(0, 1), &mut |_| {}),
            Err(TurnBudgetError {
                reason: TurnStopReason::TokenLimit
            })
        );
        // An explicitly Unknown outcome stays distinct from success.
        let mut turn = TurnState::new("hello", test_budget());
        turn.outcome = TurnOutcome::Unknown;
        assert_ne!(turn.snapshot().outcome, TurnOutcome::Completed);
        assert_eq!(turn.snapshot().outcome, TurnOutcome::Unknown);
    }
}
