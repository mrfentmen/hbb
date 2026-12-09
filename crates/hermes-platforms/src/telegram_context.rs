//! Port of `plugins/platforms/telegram/telegram_context.py` (pinned `a6d60ed`, 108 LOC).
//!
//! Group addressing decisions must read a session-stable bot identity: the identity line rides in
//! `channel_prompt`, so it is derived from the bot username only, never from per-message facts.
//! The module answers whether another participant was named, whether a reply is expected, when to
//! strip our own trigger handle, and what identity line to append.
//!
//! Divergences: PTB messages and the adapter's regex/PTB lookups are caller-supplied data and
//! closures ([`ContextAdapter`]); nothing here reads the network, env, config, or Python. Entity
//! spans use Telegram's UTF-16 offsets, matching upstream `_telegram_entity_text`.

/// An entity's kind. Upstream `_entity_type` lowercases the PTB type after its last dot; only
/// `mention` and `text_mention` carry meaning in this module.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntityKind {
    Mention,
    TextMention,
    Other,
}

/// A Telegram message entity, with the fields the addressing checks read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entity {
    pub kind: EntityKind,
    /// UTF-16 code-unit offset into the source text.
    pub offset: usize,
    pub length: usize,
    /// `text_mention.user.id` when present.
    pub user_id: Option<i64>,
}

/// The message this one quote-replies to.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Reply {
    pub message_id: Option<i64>,
    /// `from_user.id`; `None` is upstream's unknown author.
    pub author_id: Option<i64>,
    /// Upstream `sender_chat`: a linked channel's auto-forward or an anonymous admin.
    pub sender_chat: bool,
}

/// Observable subset of a PTB message used by the addressing rules.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Message {
    pub text: String,
    pub caption: String,
    /// `rich_message_text(message, urls=False)`: hidden link URLs left out, code kept.
    pub rich_text: String,
    pub entities: Vec<Entity>,
    pub caption_entities: Vec<Entity>,
    /// Mention/command entities Telegram would have emitted for [`Message::rich_text`].
    pub rich_entities: Vec<Entity>,
    pub is_topic_message: bool,
    /// `message.chat.type` as a string, for the caller's `is_group_chat` seam.
    pub chat_type: String,
    pub message_id: Option<i64>,
    pub message_thread_id: Option<i64>,
    pub reply_to: Option<Reply>,
    pub voice: bool,
    pub video_note: bool,
    pub audio: bool,
}

/// Identity of the bot: `id` comes from `adapter._bot.id`, `username` from
/// `_current_bot_username()` (already lowercased and without `@` when supplied by a host).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Bot {
    pub id: Option<i64>,
    pub username: Option<String>,
}

pub type MessageCheck = Box<dyn Fn(&Message) -> bool>;
pub type TriggerCleaner = Box<dyn Fn(Option<&str>) -> Option<String>>;

/// Seams the upstream module reads off its adapter. All are data or caller-supplied closures:
/// the regex and PTB lookups stay in the host, the decisions stay here.
#[derive(Default)]
pub struct ContextAdapter {
    pub bot: Option<Bot>,
    pub is_group_chat: Option<MessageCheck>,
    pub is_reply_to_bot: Option<MessageCheck>,
    pub mentions_bot: Option<MessageCheck>,
    pub matches_mention_patterns: Option<MessageCheck>,
    pub clean_bot_trigger_text: Option<TriggerCleaner>,
}

impl ContextAdapter {
    fn bot_id(&self) -> Option<i64> {
        self.bot.as_ref().and_then(|bot| bot.id)
    }

    fn current_bot_username(&self) -> Option<String> {
        self.bot
            .as_ref()
            .and_then(|bot| bot.username.as_deref())
            .map(|name| name.trim_start_matches('@').to_lowercase())
            .filter(|name| !name.is_empty())
    }
}

/// `addressing_text`: text, else caption, else the rich text with hidden URLs left out.
pub fn addressing_text(message: &Message) -> &str {
    if !message.text.is_empty() {
        &message.text
    } else if !message.caption.is_empty() {
        &message.caption
    } else {
        &message.rich_text
    }
}

/// Entity text at Telegram's UTF-16 offsets, or `None` when the span is unusable.
fn entity_span(source: &str, entity: &Entity) -> Option<String> {
    if entity.length == 0 {
        return None;
    }
    let units: Vec<u16> = source.encode_utf16().collect();
    let start = entity.offset.checked_mul(2)?;
    let end = entity.offset.checked_add(entity.length)?.checked_mul(2)?;
    let span = units.get(start..end)?;
    String::from_utf16(span).ok()
}

/// `(source_text, entity)` for every mention in text, caption or rich blocks.
fn mention_entities(message: &Message) -> Vec<(&str, &Entity)> {
    let mut found = Vec::new();
    for (text, entities) in [
        (&message.text, &message.entities),
        (&message.caption, &message.caption_entities),
    ] {
        found.extend(entities.iter().filter_map(|entity| match entity.kind {
            EntityKind::Mention | EntityKind::TextMention => Some((text.as_str(), entity)),
            EntityKind::Other => None,
        }));
    }
    if message.text.is_empty() && message.caption.is_empty() {
        found.extend(message.rich_entities.iter().filter_map(|entity| {
            matches!(entity.kind, EntityKind::Mention | EntityKind::TextMention)
                .then_some((message.rich_text.as_str(), entity))
        }));
    }
    found
}

fn is_other_participant(adapter: &ContextAdapter, source: &str, entity: &Entity) -> bool {
    match entity.kind {
        EntityKind::TextMention => {
            entity.user_id.is_some() && entity.user_id != adapter.bot_id()
        }
        EntityKind::Mention => {
            let Some(span) = entity_span(source, entity) else {
                return false;
            };
            let handle = span.trim().trim_start_matches('@').to_lowercase();
            !handle.is_empty() && Some(handle.as_str()) != adapter.current_bot_username().as_deref()
        }
        EntityKind::Other => false,
    }
}

/// True when a `mention`/`text_mention` names someone other than this bot.
pub fn mentions_other_participants(adapter: &ContextAdapter, message: &Message) -> bool {
    mention_entities(message)
        .into_iter()
        .any(|(source, entity)| is_other_participant(adapter, source, entity))
}

/// True when the leading mention names another participant.
pub fn starts_with_other_participant_mention(
    adapter: &ContextAdapter,
    message: &Message,
) -> bool {
    mention_entities(message).into_iter().any(|(source, entity)| {
        let leading = source.chars().count() - source.trim_start().chars().count();
        entity.offset == leading && is_other_participant(adapter, source, entity)
    })
}

/// The quoted message, ignoring the topic root Telegram attaches to every forum post.
fn quoted_reply(message: &Message) -> Option<&Reply> {
    let replied = message.reply_to.as_ref()?;
    if message.is_topic_message && replied.message_id == message.message_thread_id {
        return None;
    }
    Some(replied)
}

fn check(checker: &Option<MessageCheck>, message: &Message) -> bool {
    checker.as_ref().is_some_and(|check| check(message))
}

/// Whether an admitted message needs a reply; `None` keeps the visible silence fallback.
pub fn group_reply_expected(
    adapter: &ContextAdapter,
    message: &Message,
    chat_type: &str,
) -> Option<bool> {
    if chat_type != "group" {
        return (chat_type == "dm").then_some(true);
    }
    let text = addressing_text(message);
    let addressed = text.trim_start().starts_with('/')
        || check(&adapter.is_reply_to_bot, message)
        || check(&adapter.mentions_bot, message)
        || check(&adapter.matches_mention_patterns, message);
    if addressed {
        return Some(true);
    }
    if adapter.current_bot_username().is_none() || adapter.bot_id().is_none() {
        return None;
    }
    if let Some(replied) = quoted_reply(message) {
        let unknown = replied.author_id.is_none() || replied.sender_chat;
        return (!unknown).then_some(false);
    }
    if starts_with_other_participant_mention(adapter, message) {
        return Some(false);
    }
    let spoken = text.is_empty() && (message.voice || message.video_note || message.audio);
    (!text.contains('?') && !spoken).then_some(false)
}

/// Strip our own handle only when we are the sole addressee.
pub fn group_trigger_text(
    adapter: &ContextAdapter,
    message: &Message,
    text: Option<&str>,
) -> Option<String> {
    if check(&adapter.is_group_chat, message) && mentions_other_participants(adapter, message) {
        text.map(str::to_owned)
    } else {
        adapter
            .clean_bot_trigger_text
            .as_ref()
            .and_then(|clean| clean(text))
    }
}

/// Session-stable identity line: the model must read retained `@mentions` as itself or not.
pub fn group_identity_prompt(
    adapter: &ContextAdapter,
    message: &Message,
    channel_prompt: Option<&str>,
) -> Option<String> {
    if !check(&adapter.is_group_chat, message) || adapter.bot.is_none() {
        return channel_prompt.map(str::to_owned);
    }
    let Some(username) = adapter.current_bot_username() else {
        return channel_prompt.map(str::to_owned);
    };
    let identity = format!(
        "Your Telegram bot username in this group: @{username}. \
         Mentions of other bots are not requests for you to relay the message."
    );
    match channel_prompt.filter(|prompt| !prompt.is_empty()) {
        Some(prompt) => Some(format!("{prompt}\n\n{identity}")),
        None => Some(identity),
    }
}
