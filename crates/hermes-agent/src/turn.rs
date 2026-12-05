//! Turn input, budget, and outcome for the agent runtime.

use hermes_providers::{ChatMessage, Role};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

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

/// Limits supplied to a turn. Enforcement belongs to the loop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TurnBudget {
    pub max_turns: u32,
    pub max_tool_calls: u32,
    pub max_tokens: Option<u32>,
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
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TurnStopReason {
    TurnLimit,
    ToolCallLimit,
    TokenLimit,
    Timeout,
}

/// Current phase of a turn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TurnPhase {
    Queued,
    Prompting,
    Streaming,
    Tools,
    Done,
}

/// Current turn outcome.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TurnOutcome {
    Running,
    Completed,
    Failed,
    Interrupted,
    Unknown,
    /// Tool execution failed.
    ToolFailed,
    /// A tool approval request was denied.
    ApprovalDenied,
    BudgetExceeded(TurnStopReason),
}

/// State owned by one agent turn.
#[derive(Debug, Clone, PartialEq)]
pub struct TurnState {
    pub id: TurnId,
    pub prompt: String,
    pub messages: Vec<ChatMessage>,
    pub budget: TurnBudget,
    pub outcome: TurnOutcome,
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
    fn new_turn_keeps_prompt_and_budget_and_starts_running() {
        let budget = TurnBudget {
            max_turns: 4,
            max_tool_calls: 8,
            max_tokens: Some(1024),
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
    fn turn_ids_are_unique_within_process() {
        assert_ne!(TurnId::new(), TurnId::new());
    }
}
