//! Port of `plugins/platforms/telegram/telegram_topic_transfer.py` (pinned `a6d60ed`).
//!
//! Opt-in root-DM -> fresh topic transfer for Telegram `/topic` mode. The transfer hook runs at
//! ingress, before session keying: the turn, its session, and its reply all use the chosen topic.
//! Commands, internal wakes, routed events, non-DM traffic, and unauthorized senders are never
//! moved. A created topic cannot anchor a reply to the root DM, so the reply anchor is cleared.
//!
//! Divergences: upstream hooks are async and may throw; here a hook returns a
//! `Result<Option<TopicTransfer>, _>` and any `Err` is the same no-op as an upstream exception.
//! `replace_source` is a clone of this small source struct, so wire-invisible provenance fields
//! the gateway owns are not modelled. Topic-cache reload is not needed: the caller supplies the
//! complete topic config through [`TopicTransferAdapter`].

use serde_json::{Map, Value};

/// `(thread_id, created)`: `created = false` is the lobby-recovery fallback topic.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TopicTransfer {
    pub thread_id: String,
    pub created: bool,
}

/// `TopicTransferFn` outcome. `Err` means the hook failed: log it at debug level in the host and
/// leave the event unchanged.
pub type TransferResult = Result<Option<TopicTransfer>, String>;

/// Observable subset of upstream `SessionSource` used by the transfer hook.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Source {
    pub platform: String,
    pub chat_id: String,
    pub chat_type: String,
    pub user_id: Option<String>,
    pub thread_id: Option<String>,
    pub chat_topic: Option<String>,
    pub message_id: Option<String>,
}

impl Default for Source {
    fn default() -> Self {
        Self {
            platform: "telegram".to_string(),
            chat_id: String::new(),
            chat_type: "dm".to_string(),
            user_id: None,
            thread_id: None,
            chat_topic: None,
            message_id: None,
        }
    }
}

/// Upstream `MessageType`: only TEXT may be coerced from plaintext to a gateway command.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MessageKind {
    #[default]
    Text,
    Other,
}

/// Observable subset of upstream `MessageEvent` used by the transfer hook.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct MessageEvent {
    pub text: String,
    pub message_type: MessageKind,
    pub source: Option<Source>,
    pub message_id: Option<String>,
    pub internal: bool,
    pub allow_gateway_control: bool,
    pub metadata: Map<String, Value>,
    pub reply_anchor_override: Option<String>,
    pub auto_skill: Option<String>,
    pub channel_prompt: Option<String>,
}

/// Upstream transfer hook seam.
pub type TopicTransferFn = Box<dyn FnMut(&Source) -> TransferResult>;

/// Upstream sender authorization seam.
pub type AuthorizationCheckFn = Box<dyn Fn(&str, &str, &str) -> bool>;

/// Seams the upstream module reads off its adapter. All are data or caller-supplied closures;
/// nothing here reads the process environment, config files, or the network.
#[derive(Default)]
pub struct TopicTransferAdapter {
    pub topic_transfer_fn: Option<TopicTransferFn>,
    pub authorization_check: Option<AuthorizationCheckFn>,
    /// Upstream `adapter.config.extra`, used for `channel_prompts`.
    pub config_extra: Map<String, Value>,
    /// Upstream `adapter._dm_topics`: `(chat_id:topic_name, thread_id)` cache entries.
    pub dm_topics: Vec<(String, i64)>,
    /// Upstream `adapter._dm_topics_config`: per-chat topic dictionaries.
    pub dm_topics_config: Vec<Value>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct TopicInfo {
    name: Option<String>,
    skill: Option<String>,
}

/// Rewrite `event.source` onto the topic the transfer hook picks; no-op when it declines.
/// Runs before session keying so the turn and its reply use the new topic.
pub fn apply_root_dm_topic_transfer(adapter: &mut TopicTransferAdapter, event: &mut MessageEvent) {
    let Some(source) = event.source.clone() else {
        return;
    };
    if adapter.topic_transfer_fn.is_none() || source.chat_type != "dm" {
        return;
    }
    if event.allow_gateway_control {
        coerce_plaintext_gateway_command(event); // "restart gateway" is a lobby command too
    }
    if event.internal || command_name(event).is_some() {
        return;
    }
    if event
        .metadata
        .get("gateway_session_key")
        .and_then(py_str)
        .is_some_and(|key| !key.trim().is_empty())
    {
        return;
    }
    // Upstream treats a missing user id or an absent check as "trust unknown", never as a denial.
    if let (Some(user_id), Some(check)) = (
        source.user_id.as_deref().filter(|id| !id.is_empty()),
        adapter.authorization_check.as_deref(),
    ) {
        if !check(user_id, &source.chat_type, &source.chat_id) {
            return;
        }
    }

    let decided = match adapter.topic_transfer_fn.as_mut() {
        Some(transfer) => transfer(&source),
        None => return,
    };
    let Ok(Some(transfer)) = decided else {
        return;
    };

    let mut moved = source.clone();
    moved.thread_id = Some(transfer.thread_id);
    if transfer.created {
        // The root DM lives outside the new topic; it cannot anchor a reply there. An empty
        // override plus no source.message_id sends the first reply by message_thread_id alone.
        moved.message_id = None;
        event.reply_anchor_override = Some(String::new());
    }
    event.source = Some(moved);
    apply_topic_prompt_inputs(adapter, event);
}

/// Topic recovery plus the recovered topic's own prompt inputs. Re-applying the lobby's inputs
/// would flip a recovered session's pinned context and channel prompts on every turn.
pub fn apply_topic_recovery_with_inputs(
    adapter: &TopicTransferAdapter,
    event: &mut MessageEvent,
    recover: impl FnOnce(&mut MessageEvent),
) {
    let before = event
        .source
        .as_ref()
        .and_then(|source| source.thread_id.clone());
    recover(event);
    if event.source.is_some()
        && event
            .source
            .as_ref()
            .and_then(|source| source.thread_id.clone())
            != before
    {
        apply_topic_prompt_inputs(adapter, event);
    }
}

/// Give an event moved into a topic that topic's name, skill, and channel prompt.
pub fn apply_topic_prompt_inputs(adapter: &TopicTransferAdapter, event: &mut MessageEvent) {
    let Some(source) = event.source.as_ref() else {
        return;
    };
    let chat_id = source.chat_id.clone();
    let thread_id = source.thread_id.clone();
    let topic = adapter.dm_topic_info(&chat_id, thread_id.as_deref());

    if let Some(source) = event.source.as_mut() {
        source.chat_topic = topic.as_ref().and_then(|info| info.name.clone());
    }
    event.auto_skill = topic.and_then(|info| info.skill);
    event.channel_prompt = resolve_channel_prompt(
        &adapter.config_extra,
        thread_id.as_deref(),
        Some(chat_id.as_str()),
    );
}

impl TopicTransferAdapter {
    fn dm_topic_info(&self, chat_id: &str, thread_id: Option<&str>) -> Option<TopicInfo> {
        let tid = thread_id?.parse::<i64>().ok()?;
        let prefix = format!("{chat_id}:");
        let name = self
            .dm_topics
            .iter()
            .find(|(key, cached)| *cached == tid && key.starts_with(&prefix))
            .map(|(key, _)| key[prefix.len()..].to_string())?;

        for entry in &self.dm_topics_config {
            if entry.get("chat_id").and_then(py_str).as_deref() != Some(chat_id) {
                continue;
            }
            let Some(topics) = entry.get("topics").and_then(Value::as_array) else {
                continue;
            };
            for topic in topics {
                if topic.get("name").and_then(py_str).as_deref() == Some(name.as_str()) {
                    return Some(TopicInfo {
                        name: Some(name),
                        skill: topic.get("skill").and_then(py_str),
                    });
                }
            }
        }
        Some(TopicInfo {
            name: Some(name),
            skill: None,
        })
    }
}

/// Per-channel ephemeral prompt from `config_extra["channel_prompts"]`: exact thread id first,
/// then the parent chat. Blank prompts count as absent.
fn resolve_channel_prompt(
    config_extra: &Map<String, Value>,
    channel_id: Option<&str>,
    parent_id: Option<&str>,
) -> Option<String> {
    let prompts = config_extra.get("channel_prompts")?.as_object()?;
    for key in [channel_id, parent_id].into_iter().flatten() {
        if let Some(prompt) = prompts.get(key).and_then(py_str) {
            let prompt = prompt.trim();
            if !prompt.is_empty() {
                return Some(prompt.to_string());
            }
        }
    }
    None
}

/// Upstream `coerce_plaintext_gateway_command`: exact DM plaintext admin phrases become a slash
/// command before command detection, so a self-restart never reaches the LLM/tool path.
fn coerce_plaintext_gateway_command(event: &mut MessageEvent) {
    if event.message_type != MessageKind::Text {
        return;
    }
    let text = event.text.trim();
    if text.is_empty() || text.starts_with('/') {
        return;
    }
    if event
        .source
        .as_ref()
        .is_some_and(|source| source.chat_type == "dm")
        && is_restart_phrase(text)
    {
        event.text = "/restart".to_string();
    }
}

fn is_restart_phrase(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    let words: Vec<&str> = lower
        .trim_end_matches(|c: char| c.is_whitespace() || matches!(c, '.' | '!' | '?'))
        .split_whitespace()
        .collect();
    let rest = match words.first().copied() {
        Some("restart") => &words[1..],
        Some("please") if words.get(1) == Some(&"restart") => &words[2..],
        _ => return false,
    };
    matches!(
        rest,
        ["gateway"]
            | ["the", "gateway"]
            | ["hermes"]
            | ["hermes", "gateway"]
            | ["the", "hermes", "gateway"]
    )
}

/// Upstream `MessageEvent.get_command()`: commands are only a thing when gateway control is
/// allowed. Desktop attachment refs are stripped before command detection.
fn command_name(event: &MessageEvent) -> Option<String> {
    if !event.allow_gateway_control {
        return None;
    }
    let text = strip_attachment_refs(&event.text);
    let first = text.split_whitespace().next()?;
    let name = first
        .strip_prefix('/')?
        .split('@')
        .next()?
        .to_ascii_lowercase();
    (!name.is_empty() && !name.contains('/')).then_some(name)
}

fn strip_attachment_refs(text: &str) -> &str {
    let mut rest = text.trim_start();
    loop {
        let lower = rest.to_ascii_lowercase();
        let prefix = ["@image:", "@file:", "@url:"]
            .into_iter()
            .find(|prefix| lower.starts_with(*prefix) && rest.len() > prefix.len());
        let Some(prefix) = prefix else {
            return rest.trim_start();
        };
        match rest[prefix.len()..].find('\n') {
            Some(newline) => rest = rest[prefix.len() + newline + 1..].trim_start(),
            None => return "",
        }
    }
}

/// JSON scalar to text for config/metadata keys. Null and complex values are absent; blank
/// strings are kept here so the caller can apply upstream's `.strip()` rule.
fn py_str(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        Value::Bool(flag) => Some(if *flag { "True" } else { "False" }.to_string()),
        Value::Null | Value::Array(_) | Value::Object(_) => None,
    }
}
