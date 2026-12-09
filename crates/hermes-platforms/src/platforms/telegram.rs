//! Telegram platform package entry (P4).
//!
//! PARITY: `plugins/platforms/telegram/__init__.py` @ 5d59366 (whole module):
//! `from .adapter import register` + `__all__ = ["register"]`. Values are
//! independent literals from the adapter's `register()`.
//! Adapter body is a separate missing row; `register` records the entry
//! contract only.

use crate::{PlatformRegistration, PluginCtx};

/// Upstream `register_platform(name="telegram", …)`.
pub const PLATFORM_NAME: &str = "telegram";

// PARITY: `register(ctx)` entry point.
/// Package entry point — registers Telegram with the plugin system.
pub fn register(ctx: &dyn PluginCtx) {
    ctx.register_platform(PlatformRegistration {
        name: PLATFORM_NAME.to_string(),
        label: "Telegram".to_string(),
        required_env: vec!["TELEGRAM_BOT_TOKEN".to_string()],
        install_hint: "Run `hermes setup` to install Telegram support.".to_string(),
    });
}

// PARITY: `plugins/platforms/telegram/telegram_ingress.py` @ a6d60ed (79 LOC).
// A shared contact has no `text`, so no text/media handler matches it; render it
// as a text turn. A photo/album still buffered when /stop, /new or /reset ends
// the session must not flush into a new turn after that reset boundary.
// Divergence: the async PTB handler's adapter calls (authorization, group
// observation, event building) belong to the gateway adapter, not this crate;
// the handler's branch structure is exposed as `contact_disposition` and the
// buffer/task state it mutates is ported verbatim. No process environment or
// sockets are read here.
pub mod telegram_ingress {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;

    /// A Telegram `Contact`: only fields the upstream renderer reads.
    #[derive(Debug, Clone, Default, PartialEq, Eq)]
    pub struct Contact {
        pub first_name: Option<String>,
        pub last_name: Option<String>,
        pub phone_number: Option<String>,
        /// Telegram's optional integer `user_id`; 0 is absent to upstream.
        pub user_id: Option<i64>,
        pub vcard: Option<String>,
    }

    /// The agent-facing text block for a Telegram `Contact`.
    ///
    /// Header first, then non-empty Name / Phone / Telegram user id lines,
    /// then a `vCard:` marker and the raw card. Matches upstream's `if value`
    /// truthiness: empty strings and a zero user id add no line.
    pub fn contact_text(contact: &Contact) -> String {
        let mut parts = vec!["[The user shared a contact card.]".to_string()];
        let name = [contact.first_name.as_deref(), contact.last_name.as_deref()]
            .into_iter()
            .flatten()
            .filter(|p| !p.is_empty())
            .collect::<Vec<&str>>()
            .join(" ");
        let user_id = contact
            .user_id
            .filter(|id| *id != 0)
            .map(|id| id.to_string());
        for (label, value) in [
            ("Name", Some(name.as_str())),
            ("Phone", contact.phone_number.as_deref()),
            ("Telegram user id", user_id.as_deref()),
        ] {
            if let Some(value) = value.filter(|v| !v.is_empty()) {
                parts.push(format!("{label}: {value}"));
            }
        }
        if let Some(vcard) = contact.vcard.as_deref().filter(|v| !v.is_empty()) {
            parts.push("vCard:".to_string());
            parts.push(vcard.to_string());
        }
        parts.join("\n")
    }

    /// Outcome of a contact update, matching `_handle_contact_message`'s
    /// branch order. `proceed` is `_should_process_message`; `observe` is
    /// `_should_observe_unmentioned_group_message`.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum ContactDisposition {
        /// No contact on the effective message: nothing to do.
        NoContact,
        /// Sender not authorized: log and drop.
        Blocked,
        /// Unmentioned group chatter: keep the card for a later mention.
        Observe,
        /// Deliver the rendered card as a text turn.
        Turn,
    }

    /// Pure gate for the contact handler. A card delivered as a turn or held
    /// for observation is rendered with `contact_text` by the caller.
    pub fn contact_disposition(
        has_contact: bool,
        authorized: bool,
        proceed: bool,
        observe: bool,
    ) -> ContactDisposition {
        if !has_contact {
            ContactDisposition::NoContact
        } else if !authorized {
            ContactDisposition::Blocked
        } else if !proceed {
            if observe {
                ContactDisposition::Observe
            } else {
                ContactDisposition::NoContact
            }
        } else {
            ContactDisposition::Turn
        }
    }

    /// One buffered burst/album entry with the session it will surface as a
    /// turn for. `key` is the upstream dict key (batch key / album id).
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct BufferedEvent {
        pub key: String,
        pub session_key: String,
    }

    /// Shared cancellation state of a pending flush. A clone stays valid after
    /// the task is removed from its buffer map, so a caller can prove the
    /// reset boundary cancelled it.
    #[derive(Debug, Clone, Default)]
    pub struct CancelFlag(Arc<AtomicBool>);

    impl CancelFlag {
        /// Whether cancellation was observed on this flush.
        pub fn is_cancelled(&self) -> bool {
            self.0.load(Ordering::SeqCst)
        }
    }

    /// One pending flush timer for a buffered burst/album.
    #[derive(Debug, Clone)]
    pub struct FlushTask {
        pub key: String,
        /// Mirrors asyncio `Task.done()`: a finished timer is not cancelled.
        pub done: bool,
        cancelled: CancelFlag,
    }

    impl FlushTask {
        pub fn new(key: impl Into<String>, done: bool) -> Self {
            Self {
                key: key.into(),
                done,
                cancelled: CancelFlag::default(),
            }
        }

        /// Handle that observes cancellation after this task is dropped.
        pub fn cancel_flag(&self) -> CancelFlag {
            self.cancelled.clone()
        }
    }

    /// The two photo-burst and two album buffers the Telegram adapter holds.
    /// Values are caller-owned; this crate never creates timers or reads env.
    #[derive(Debug, Clone, Default)]
    pub struct MediaBuffers {
        pub pending_photo_batches: Vec<BufferedEvent>,
        pub photo_batch_tasks: Vec<FlushTask>,
        pub media_group_events: Vec<BufferedEvent>,
        pub media_group_tasks: Vec<FlushTask>,
    }

    /// Drop every buffered event whose session is `session_key`, removing and
    /// cancelling its flush task unless the task is already done. Returns the
    /// number of buffered events dropped.
    fn drop_matching(
        pending: &mut Vec<BufferedEvent>,
        tasks: &mut Vec<FlushTask>,
        session_key: &str,
    ) -> usize {
        let keys: Vec<String> = pending
            .iter()
            .filter(|buffered| buffered.session_key == session_key)
            .map(|buffered| buffered.key.clone())
            .collect();
        pending.retain(|buffered| buffered.session_key != session_key);
        let mut dropped = 0;
        for key in keys {
            if let Some(index) = tasks.iter().position(|task| task.key == key) {
                let task = tasks.remove(index);
                if !task.done {
                    task.cancelled.0.store(true, Ordering::SeqCst);
                }
            }
            dropped += 1;
        }
        dropped
    }

    /// Drop `session_key`'s buffered photo bursts and albums so they cannot
    /// surface as a turn after a reset boundary. Returns the count dropped.
    pub fn discard_session_media_buffers(buffers: &mut MediaBuffers, session_key: &str) -> usize {
        drop_matching(
            &mut buffers.pending_photo_batches,
            &mut buffers.photo_batch_tasks,
            session_key,
        ) + drop_matching(
            &mut buffers.media_group_events,
            &mut buffers.media_group_tasks,
            session_key,
        )
    }
}

// PARITY: `plugins/platforms/telegram/telegram_intake.py` @ a6d60ed (18 LOC).
// Which inbound Telegram updates core treats as messages to the bot:
// the effective message for normal messages and channel posts, with
// Business updates (the owner's own chats with third parties, relayed
// because the bot is connected as a Telegram Business chatbot) dropped —
// never a DM to the bot, so answering one as the owner's command would
// send the reply to the contact. Core drops them; a Business plugin
// claims them in an earlier handler group. Upstream identity is `is`
// (object identity), not equality; the reference view below keeps that
// with pointer equality on the shared message objects.
pub mod telegram_intake {
    /// Caller-owned reference view of one Telegram update: only the
    /// fields upstream intake reads. Each slot is the message object
    /// itself (or None when absent), mirroring `getattr(update, field,
    /// None)`; `effective_message` may carry the channel post (PTB
    /// resolves it), `message` the plain message.
    #[derive(Debug, Clone, Copy)]
    pub struct IntakeUpdate<'a, M> {
        pub effective_message: Option<&'a M>,
        pub message: Option<&'a M>,
        pub business_message: Option<&'a M>,
        pub edited_business_message: Option<&'a M>,
    }

    impl<M> Default for IntakeUpdate<'_, M> {
        fn default() -> Self {
            Self {
                effective_message: None,
                message: None,
                business_message: None,
                edited_business_message: None,
            }
        }
    }

    /// PARITY: `effective_update_message` (upstream lines 12-18):
    /// `getattr(update, "effective_message", None) or getattr(update,
    /// "message", None)` — first present wins (upstream `or` truthiness
    /// on the payload object itself; for PTB Message objects presence
    /// is truthiness, and the documented Rust-shaped seam is `Option`
    /// presence, same divergence pattern as telegram_ingress) — then
    /// dropped (None) when that exact object IS the business message
    /// or the edited business message (identity `is`, kept here as
    /// pointer equality so equal-but-distinct payloads never drop).
    pub fn effective_update_message<'a, M>(update: &IntakeUpdate<'a, M>) -> Option<&'a M> {
        let message = update.effective_message.or(update.message)?;
        let is_business = update
            .business_message
            .is_some_and(|business| std::ptr::eq(message, business));
        let is_edited_business = update
            .edited_business_message
            .is_some_and(|business| std::ptr::eq(message, business));
        if is_business || is_edited_business {
            None
        } else {
            Some(message)
        }
    }
}

// PARITY: `plugins/platforms/telegram/adapter_hint.py` @ a6d60ed (22 LOC).
// System-prompt platform hint bytes + per-tool notes, kept out of the
// adapter facade upstream. These bytes land in every cached system
// prompt for this platform: edit deliberately (upstream warning kept).
pub mod adapter_hint {
    /// PARITY: `PLATFORM_HINT` — appended to the Telegram system prompt verbatim.
    pub const PLATFORM_HINT: &str = r#"You are on Telegram. Standard Markdown auto-converts: **bold**, *italic*, ~~strikethrough~~, ||spoiler||, `code`, ```blocks```, [links](url), ## headers. Prefer bullets or labeled lines for structured data (no tables). You can send files natively: write MEDIA:/absolute/path/to/file in your response. Images (.png, .jpg, .webp) send as photos, videos (.mp4) play inline; image URLs via ![alt](url) send as photos. Audio: add [[audio_as_voice]] on its own line to send ANY audio file as a native voice bubble (non-Opus transcodes automatically); without it, .mp3/.m4a arrive as audio files, other formats as documents."#;

    /// PARITY: `PLATFORM_HINT_TOOL_NOTES` — single `clarify` entry,
    /// appended only when the session toolset has `clarify`.
    pub const PLATFORM_HINT_TOOL_NOTES_CLARIFY: &str = concat!(
        r#"To offer a small fixed set of choices, call `clarify`: its choices render as tappable buttons that send the answer back to you. Never fa"#,
        r#"ke controls with numbered lists or copy-to-clipboard text; those return nothing."#
    );

    /// The tool-note pairs upstream exposes, in upstream order.
    pub const PLATFORM_HINT_TOOL_NOTES: [(&str, &str); 1] =
        [("clarify", PLATFORM_HINT_TOOL_NOTES_CLARIFY)];

    /// PARITY: `PLATFORM_HINT_TOOL_NOTES.get(name)` — None for tools
    /// without a note.
    pub fn tool_note(name: &str) -> Option<&'static str> {
        PLATFORM_HINT_TOOL_NOTES
            .iter()
            .find(|(key, _)| *key == name)
            .map(|(_, note)| *note)
    }
}

// PARITY: `plugins/platforms/telegram/dashboard_card.py` @ a6d60ed (25 LOC).
// Telegram's Channels-page card: the PlatformEntry `dashboard_*` /
// `docs_url` fields register() spreads in, kept apart from adapter.py.
// Write checks reject credentials pasted into the wrong field; allowlists
// split like the adapter parser (comma, strip, drop empties) so a trailing
// comma the runtime accepts is not refused here. Regexes are hand-rolled
// matchers (no regex dependency in hermes-platforms): `\d+:` prefix then
// 30+ of `[A-Za-z0-9_-]`, and all-ASCII-digit user ids — ASCII-only is the
// documented divergence (Python `\d` also matches Unicode decimal digits).
pub mod dashboard_card {
    /// PARITY: `_BOT_TOKEN_RE.fullmatch` — `<digits>:<30+ token chars>`.
    pub fn bot_token_write_ok(value: &str) -> bool {
        let Some(rest) = value.split_once(':') else {
            return false;
        };
        let (digits, token) = rest;
        !digits.is_empty()
            && digits.bytes().all(|b| b.is_ascii_digit())
            && token.len() >= 30
            && token
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    }

    /// PARITY: the allowed-users lambda — every comma-separated,
    /// non-blank entry (after strip) is all digits; an all-blank value
    /// passes (`all` of an empty sequence, matching upstream).
    pub fn allowed_users_write_ok(value: &str) -> bool {
        value.split(',').all(|u| {
            let u = u.trim();
            u.is_empty() || u.bytes().all(|b| b.is_ascii_digit())
        })
    }

    /// One `ENV_VALUE_RULES` row: (env var, write check, error message).
    pub type EnvValueRule = (&'static str, fn(&str) -> bool, &'static str);

    /// PARITY: `ENV_VALUE_RULES` — in upstream order.
    pub const ENV_VALUE_RULES: [EnvValueRule; 2] = [
        (
            "TELEGRAM_BOT_TOKEN",
            bot_token_write_ok,
            "Telegram bot token must be the complete token from @BotFather, such as 123456789:ABC\u{2026}",
        ),
        (
            "TELEGRAM_ALLOWED_USERS",
            allowed_users_write_ok,
            "Telegram allowed users must be comma-separated numeric user IDs.",
        ),
    ];

    /// PARITY: `DASHBOARD_CARD["dashboard_description"]`.
    pub const DASHBOARD_DESCRIPTION: &str = "Run Hermes from Telegram DMs, groups, and topics.";

    /// PARITY: `DASHBOARD_CARD["docs_url"]`.
    pub const DOCS_URL: &str = "https://core.telegram.org/bots/features#botfather";

    /// PARITY: `DASHBOARD_CARD["dashboard_env_vars"]`.
    pub const DASHBOARD_ENV_VARS: [&str; 3] = [
        "TELEGRAM_BOT_TOKEN",
        "TELEGRAM_ALLOWED_USERS",
        "TELEGRAM_PROXY",
    ];
}

// PARITY: `plugins/platforms/telegram/telegram_addressing.py` @ a6d60ed (127 LOC).
// Who a group message is addressed to. Only a LEADING run of handles addresses anyone: a foreign
// handle later in the text only talks about that bot (#136236). `/cmd@ourbot args` keeps one space
// before its arguments (#56337). `addressing_sources` from `telegram_entities.py` is inlined here
// because it is the seam this module reads through; no richer message state is invented.
// Divergence: upstream `Any`/regex objects become typed data plus explicit scanners; entity
// offsets stay in UTF-16 units as Telegram sends them.
pub mod telegram_addressing {
    use serde_json::Value;
    use std::collections::{BTreeSet, HashMap};

    const SEPARATORS: &[char] = &[' ', '\t', '\n', '\r', ',', ':', ';'];
    const RICH_MASK_TYPES: [&str; 5] = ["code", "pre", "url", "link", "text_link"];
    const RICH_PLACEHOLDER: &str = "\u{fffc}";
    const MAX_RICH_DEPTH: usize = 64;

    /// Upstream `entity.type`, lowercased after the last dot (`MessageEntityType.MENTION` -> mention).
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub enum EntityKind {
        Mention,
        BotCommand,
        Other(String),
    }

    impl EntityKind {
        pub fn from_type_name(name: &str) -> Self {
            match name
                .rsplit('.')
                .next()
                .unwrap_or("")
                .to_ascii_lowercase()
                .as_str()
            {
                "mention" => Self::Mention,
                "bot_command" => Self::BotCommand,
                _ => Self::Other(name.to_string()),
            }
        }
    }

    /// Upstream Telegram entity: `type`, `offset`, `length` (UTF-16 code units).
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct Entity {
        pub kind: EntityKind,
        pub offset: i64,
        pub length: i64,
    }

    /// Observable message fields the addressing checks read.
    #[derive(Debug, Clone, Default, PartialEq)]
    pub struct Message {
        pub text: Option<String>,
        pub caption: Option<String>,
        pub entities: Vec<Entity>,
        pub caption_entities: Vec<Entity>,
        /// `rich_message` for a text-less message (plain field or `api_kwargs` entry).
        pub rich_message: Option<Value>,
    }

    fn is_word(c: char) -> bool {
        c.is_alphanumeric() || c == '_'
    }

    fn is_handle_char(c: u8) -> bool {
        c.is_ascii_alphanumeric() || c == b'_'
    }

    fn utf16_len(text: &str) -> usize {
        text.encode_utf16().count()
    }

    /// `offsets[utf16_index] -> byte index`; a surrogate pair's low half maps to the pair itself.
    fn utf16_offsets(text: &str) -> Vec<usize> {
        let mut offsets = Vec::with_capacity(text.len() + 1);
        for (index, ch) in text.char_indices() {
            offsets.push(index);
            if (ch as u32) > 0xFFFF {
                offsets.push(index);
            }
        }
        offsets.push(text.len());
        offsets
    }

    fn entity_handle(kind: &EntityKind, span: &str) -> Option<String> {
        let span = span.trim();
        match kind {
            EntityKind::Mention => Some(span.trim_start_matches('@').to_ascii_lowercase()),
            EntityKind::BotCommand => {
                let at = span.find('@')?;
                Some(span[at + 1..].trim().to_ascii_lowercase())
            }
            EntityKind::Other(_) => None,
        }
    }

    /// `(?:/[A-Za-z0-9_]+)?@([A-Za-z0-9_]{2,31})\b` at `pos`, with a Python-like `\b`.
    fn raw_leading_handle(text: &str, pos: usize) -> Option<(usize, String)> {
        let bytes = text.as_bytes();
        let mut p = pos;
        if bytes.get(p) == Some(&b'/') {
            p += 1;
            let start = p;
            while p < bytes.len() && is_handle_char(bytes[p]) {
                p += 1;
            }
            if p == start {
                return None;
            }
        }
        if bytes.get(p) != Some(&b'@') {
            return None;
        }
        p += 1;
        let start = p;
        while p < bytes.len() && is_handle_char(bytes[p]) {
            p += 1;
        }
        if !(2..=31).contains(&(p - start)) {
            return None;
        }
        if text[p..].chars().next().is_some_and(is_word) {
            return None;
        }
        Some((p, text[start..p].to_ascii_lowercase()))
    }

    /// Handles at the head of one source. With entities a handle counts only where a
    /// mention/bot_command entity starts; without them the raw text is scanned.
    fn leading_handles(text: &str, entities: &[Entity]) -> Vec<String> {
        let mut found = Vec::new();
        let mut starts: HashMap<usize, (usize, Option<String>)> = HashMap::new();
        if !entities.is_empty() {
            let offsets = utf16_offsets(text);
            for entity in entities {
                if !matches!(entity.kind, EntityKind::Mention | EntityKind::BotCommand)
                    || entity.length <= 0
                    || entity.offset < 0
                {
                    continue;
                }
                let (off, length) = (entity.offset as usize, entity.length as usize);
                if off >= offsets.len() || off + length >= offsets.len() {
                    continue;
                }
                let start = offsets[off];
                let end = offsets[off + length];
                let handle = entity_handle(&entity.kind, &text[start..end]);
                starts.entry(start).or_insert((end, handle));
            }
        }
        let mut pos = text.len() - text.trim_start().len();
        while pos < text.len() {
            let (next, handle) = if !entities.is_empty() {
                match starts.get(&pos) {
                    Some((end, handle)) => (*end, handle.clone()),
                    None => return found,
                }
            } else {
                match raw_leading_handle(text, pos) {
                    Some((end, handle)) => (end, Some(handle)),
                    None => return found,
                }
            };
            let Some(handle) = handle else {
                return found;
            };
            found.push(handle);
            pos = next;
            while pos < text.len() {
                let ch = text[pos..].chars().next().unwrap_or(' ');
                if SEPARATORS.contains(&ch) {
                    pos += ch.len_utf8();
                } else {
                    break;
                }
            }
        }
        found
    }

    fn py_truthy_str(value: Option<&Value>) -> Option<String> {
        match value {
            Some(Value::String(s)) if !s.is_empty() => Some(s.clone()),
            Some(Value::Number(n)) if n.as_i64().is_none_or(|v| v != 0) => Some(n.to_string()),
            Some(Value::Bool(true)) => Some("True".to_string()),
            _ => None,
        }
    }

    fn py_truthy(value: Option<&Value>) -> bool {
        match value {
            None | Some(Value::Null) | Some(Value::Bool(false)) => false,
            Some(Value::String(s)) => !s.is_empty(),
            Some(Value::Array(items)) => !items.is_empty(),
            Some(Value::Object(map)) => !map.is_empty(),
            Some(Value::Number(n)) => n.as_i64().is_none_or(|v| v != 0),
        }
    }

    /// `telegram_entities.rich_message_text(..., skip_code=True)`: code/link spans become a
    /// placeholder and hidden URLs are left out, so a `?u=@bot` in a URL cannot wake the bot.
    fn rich_inline(value: &Value, depth: usize, urls: bool) -> String {
        if depth > MAX_RICH_DEPTH {
            return String::new();
        }
        match value {
            Value::String(s) => s.clone(),
            Value::Array(items) => items
                .iter()
                .map(|part| rich_inline(part, depth + 1, urls))
                .collect(),
            Value::Object(map) => {
                if map
                    .get("type")
                    .and_then(Value::as_str)
                    .is_some_and(|kind| RICH_MASK_TYPES.contains(&kind))
                {
                    return RICH_PLACEHOLDER.to_string();
                }
                for key in ["text", "children"] {
                    if let Some(inner) = map.get(key) {
                        if inner.is_null() {
                            continue;
                        }
                        let text = rich_inline(inner, depth + 1, urls);
                        let url = if urls {
                            map.get("url").and_then(Value::as_str)
                        } else {
                            None
                        };
                        return match url {
                            Some(url) if !url.is_empty() && url != text => {
                                format!("{text} ({url})")
                            }
                            _ => text,
                        };
                    }
                }
                ["url", "expression", "alternative_text"]
                    .iter()
                    .find_map(|key| py_truthy_str(map.get(*key)))
                    .unwrap_or_default()
            }
            _ => String::new(),
        }
    }

    fn rich_lines(blocks: Option<&Value>, prefix: &str, depth: usize, urls: bool) -> Vec<String> {
        let mut lines = Vec::new();
        if depth > MAX_RICH_DEPTH {
            return lines;
        }
        let Some(blocks) = blocks.and_then(Value::as_array) else {
            return lines;
        };
        let mut prefix = prefix.to_string();
        for block in blocks {
            let Some(map) = block.as_object() else {
                continue;
            };
            if map
                .get("type")
                .and_then(Value::as_str)
                .is_some_and(|kind| RICH_MASK_TYPES.contains(&kind))
            {
                lines.push(format!("{prefix}{RICH_PLACEHOLDER}"));
                prefix.clear();
                continue;
            }
            for key in ["text", "summary", "expression"] {
                if let Some(inner) = map.get(key) {
                    lines.push(format!("{prefix}{}", rich_inline(inner, depth + 1, urls)));
                    prefix.clear();
                }
            }
            if let Some(cells) = map.get("cells").and_then(Value::as_array) {
                for row in cells.iter().filter_map(Value::as_array) {
                    let parts: Vec<String> = row
                        .iter()
                        .filter_map(Value::as_object)
                        .map(|cell| {
                            rich_inline(cell.get("text").unwrap_or(&Value::Null), depth + 1, urls)
                        })
                        .collect();
                    lines.push(parts.join(" | "));
                }
            }
            if let Some(items) = map.get("items").and_then(Value::as_array) {
                for item in items.iter().filter_map(Value::as_object) {
                    let label = py_truthy_str(item.get("label")).unwrap_or_else(|| "-".to_string());
                    let child: Value = if py_truthy(item.get("blocks")) {
                        item.get("blocks").cloned().unwrap_or(Value::Null)
                    } else {
                        Value::Array(vec![Value::Object(item.clone())])
                    };
                    lines.extend(rich_lines(
                        Some(&child),
                        &format!("{label} "),
                        depth + 1,
                        urls,
                    ));
                }
            }
            if py_truthy(map.get("blocks")) {
                lines.extend(rich_lines(map.get("blocks"), &prefix, depth + 1, urls));
            }
        }
        lines
    }

    /// Upstream `addressing_sources`: text, caption, else the rich blocks synthesized into
    /// mention/bot_command entities at the UTF-16 offsets Telegram would have sent.
    fn addressing_sources(message: &Message) -> Vec<(String, Vec<Entity>)> {
        let text = message.text.clone().unwrap_or_default();
        let caption = message.caption.clone().unwrap_or_default();
        let mut sources = vec![
            (text.clone(), message.entities.clone()),
            (caption.clone(), message.caption_entities.clone()),
        ];
        if text.is_empty() && caption.is_empty() {
            let rich = rich_lines(
                message.rich_message.as_ref().and_then(|v| v.get("blocks")),
                "",
                0,
                false,
            )
            .join("\n")
            .trim()
            .to_string();
            sources.push((rich.clone(), rich_addressing_entities(&rich)));
        }
        sources
    }

    fn rich_addressing_entities(text: &str) -> Vec<Entity> {
        let mut found: Vec<(usize, usize, EntityKind)> = Vec::new();
        for (start, ch) in text.char_indices() {
            if ch == '@' {
                let prev = text[..start].chars().next_back();
                if prev.is_some_and(
                    |c| matches!(c, 'A'..='Z' | 'a'..='z' | '0'..='9' | '_' | '`' | '/'),
                ) {
                    continue;
                }
                let mut end = start + 1;
                while end < text.len() && is_handle_char(text.as_bytes()[end]) && end - start <= 31
                {
                    end += 1;
                }
                if !(2..=31).contains(&(end - start - 1)) {
                    continue;
                }
                if text[end..].chars().next().is_some_and(is_word) {
                    continue;
                }
                found.push((start, end, EntityKind::Mention));
            } else if ch == '/' {
                if text[..start]
                    .chars()
                    .next_back()
                    .is_some_and(|c| !c.is_whitespace())
                {
                    continue;
                }
                let mut end = start + 1;
                while end < text.len() && is_handle_char(text.as_bytes()[end]) && end - start <= 64
                {
                    end += 1;
                }
                if end == start + 1 {
                    continue;
                }
                if text.as_bytes().get(end) == Some(&b'@') {
                    let mut handle_end = end + 1;
                    while handle_end < text.len()
                        && is_handle_char(text.as_bytes()[handle_end])
                        && handle_end - end <= 32
                    {
                        handle_end += 1;
                    }
                    if handle_end > end + 1 && handle_end - end - 1 >= 2 {
                        end = handle_end;
                    }
                }
                if text[end..]
                    .chars()
                    .next()
                    .is_some_and(|c| is_word(c) || matches!(c, '@' | '/' | '\\'))
                {
                    continue;
                }
                found.push((start, end, EntityKind::BotCommand));
            }
        }
        found.sort_by_key(|(start, _, _)| *start);
        found
            .into_iter()
            .map(|(start, end, kind)| Entity {
                kind,
                offset: utf16_len(&text[..start]) as i64,
                length: utf16_len(&text[start..end]) as i64,
            })
            .collect()
    }

    /// Bot handles the head of the message text, caption or rich blocks is addressed to.
    pub fn leading_bot_handles(
        message: &Message,
        is_bot_handle: impl Fn(&str) -> bool,
    ) -> BTreeSet<String> {
        let mut found = BTreeSet::new();
        for (text, entities) in addressing_sources(message) {
            for handle in leading_handles(&text, &entities) {
                if is_bot_handle(&handle) {
                    found.insert(handle);
                }
            }
        }
        found
    }

    #[derive(Debug, Clone, PartialEq, Eq)]
    struct CommandMatch {
        /// Includes the leading `/`, like upstream's `group(1)`.
        command: String,
        target: Option<String>,
        start: usize,
        end: usize,
    }

    fn starts_with_ignore_ascii_case(text: &str, at: usize, needle: &str) -> bool {
        let tail = &text[at..];
        tail.len() >= needle.len()
            && tail.as_bytes()[..needle.len()].eq_ignore_ascii_case(needle.as_bytes())
    }

    fn address_at(text: &str, pos: usize, bot: &str) -> Option<usize> {
        if text.as_bytes().get(pos) != Some(&b'@') || bot.is_empty() {
            return None;
        }
        let after = pos + 1;
        if !starts_with_ignore_ascii_case(text, after, bot) {
            return None;
        }
        let end = after + bot.len();
        if text[end..].chars().next().is_some_and(is_word) {
            return None;
        }
        let mut p = end;
        while matches!(
            text.as_bytes().get(p),
            Some(&b',') | Some(&b':') | Some(&b'-')
        ) {
            p += 1;
        }
        while text[p..].chars().next().is_some_and(char::is_whitespace) {
            p += text[p..].chars().next().unwrap_or(' ').len_utf8();
        }
        Some(p)
    }

    fn lookahead_ok(text: &str, pos: usize, has_entities: bool) -> bool {
        if has_entities {
            !matches!(text.as_bytes().get(pos), Some(&b'/') | Some(&b'\\'))
        } else {
            text[pos..]
                .chars()
                .next()
                .is_none_or(|c| c.is_whitespace() || matches!(c, ',' | ':' | ';' | '-'))
        }
    }

    /// `_command_after_address`: an opening `/cmd` (optionally after our address) with its
    /// `@target` suffix. Without entities Telegram's menu form needs a separator afterwards.
    fn command_after_address(text: &str, bot: &str, has_entities: bool) -> Option<CommandMatch> {
        let bytes = text.as_bytes();
        let mut pos = 0;
        while text[pos..].chars().next().is_some_and(char::is_whitespace) {
            pos += text[pos..].chars().next().unwrap_or(' ').len_utf8();
        }
        while let Some(next) = address_at(text, pos, bot) {
            pos = next;
        }
        if bytes.get(pos) != Some(&b'/') {
            return None;
        }
        let start = pos;
        pos += 1;
        let name_start = pos;
        while pos < bytes.len() && (is_handle_char(bytes[pos]) || bytes[pos] == b'-') {
            pos += 1;
        }
        if pos == name_start {
            return None;
        }
        let command = text[start..pos].to_string();
        let mut target = None;
        let mut end = pos;
        if bytes.get(pos) == Some(&b'@') {
            let handle_start = pos + 1;
            let mut available = 0;
            while handle_start + available < bytes.len()
                && is_handle_char(bytes[handle_start + available])
                && available < 32
            {
                available += 1;
            }
            let mut matched = false;
            for len in (1..=available).rev() {
                let after = handle_start + len;
                if lookahead_ok(text, after, has_entities) {
                    target = Some(text[handle_start..after].to_ascii_lowercase());
                    end = after;
                    matched = true;
                    break;
                }
            }
            if !matched && !lookahead_ok(text, pos, has_entities) {
                return None;
            }
        } else if !lookahead_ok(text, pos, has_entities) {
            return None;
        }
        Some(CommandMatch {
            command,
            target,
            start,
            end,
        })
    }

    /// Only an opening command, optionally after our address, can override our later mention.
    pub fn foreign_command_target(message: &Message, bot_username: &str) -> Option<String> {
        for (text, entities) in addressing_sources(message) {
            let Some(command) = command_after_address(&text, bot_username, !entities.is_empty())
            else {
                continue;
            };
            let Some(target) = command.target.as_deref() else {
                continue;
            };
            if target.eq_ignore_ascii_case(bot_username) {
                continue;
            }
            let offset = utf16_len(&text[..command.start]) as i64;
            let matches_entity = entities.iter().any(|entity| {
                entity.kind == EntityKind::BotCommand
                    && entity.offset == offset
                    && (entity.length == (command.end - command.start) as i64
                        || command
                            .command
                            .as_bytes()
                            .get(entity.length.max(0) as usize)
                            == Some(&b'-'))
            });
            if entities.is_empty() || matches_entity {
                return Some(target.to_ascii_lowercase());
            }
        }
        None
    }

    fn strip_prefix_separators(rest: &str) -> &str {
        let mut p = 0;
        while matches!(
            rest.as_bytes().get(p),
            Some(&b',') | Some(&b':') | Some(&b'-')
        ) {
            p += 1;
        }
        while rest[p..].chars().next().is_some_and(char::is_whitespace) {
            p += rest[p..].chars().next().unwrap_or(' ').len_utf8();
        }
        &rest[p..]
    }

    /// `^(\s*)(?:@bot\b[,:-]*\s*)+` -> `\1`: drop leading addressee mentions.
    fn strip_leading_addresses(rest: &str, bot: &str) -> String {
        let whitespace = rest.len() - rest.trim_start().len();
        let (prefix, mut body) = rest.split_at(whitespace);
        let mut removed = false;
        while let Some(next) = address_at(body, 0, bot) {
            body = &body[next..];
            removed = true;
        }
        if removed {
            format!("{prefix}{body}")
        } else {
            rest.to_string()
        }
    }

    fn is_dash(c: char) -> bool {
        matches!(c, '-' | '\u{2013}' | '\u{2014}')
    }

    /// `(?:@bot\b[,:-]*\s*+)+(?=$|[-–—]++\w)` -> `""`: a mention at the tail or before a
    /// dash-prefixed argument is an addressee, not a word in the command arguments.
    fn strip_addressed_tail(rest: &str, bot: &str) -> String {
        let lookahead = |at: usize| match rest[at..].chars().next() {
            None => true,
            Some(ch) if is_dash(ch) => rest[at..]
                .chars()
                .skip_while(|c| is_dash(*c))
                .next()
                .is_some_and(is_word),
            _ => false,
        };
        let mut out = String::with_capacity(rest.len());
        let mut pos = 0;
        while pos < rest.len() {
            let mut ends = Vec::new();
            let mut at = pos;
            while let Some(next) = address_at(&rest[at..], 0, bot) {
                at += next;
                ends.push(at);
            }
            // The `+` group backtracks: try the longest run of addressees first.
            if let Some(end) = ends.into_iter().rev().find(|end| lookahead(*end)) {
                pos = end;
                continue;
            }
            let ch = rest[pos..].chars().next().unwrap_or(' ');
            out.push(ch);
            pos += ch.len_utf8();
        }
        out
    }

    /// Global `@bot\b[,:-]*\s*` removal for prose and for the legacy `/cmd@bot` path.
    fn strip_all_addresses(text: &str, bot: &str) -> String {
        let mut out = String::with_capacity(text.len());
        let mut pos = 0;
        while pos < text.len() {
            if let Some(next) = address_at(&text[pos..], 0, bot) {
                pos += next;
                continue;
            }
            let ch = text[pos..].chars().next().unwrap_or(' ');
            out.push(ch);
            pos += ch.len_utf8();
        }
        out
    }

    /// Legacy `(?i)\s*(/[A-Za-z0-9_]+)@bot\b[,:-]*\s*` at the head of non-command text.
    fn legacy_command(text: &str, bot: &str) -> Option<(String, usize)> {
        let bytes = text.as_bytes();
        let mut pos = 0;
        while text[pos..].chars().next().is_some_and(char::is_whitespace) {
            pos += text[pos..].chars().next().unwrap_or(' ').len_utf8();
        }
        if bytes.get(pos) != Some(&b'/') {
            return None;
        }
        pos += 1;
        let start = pos;
        while pos < bytes.len() && is_handle_char(bytes[pos]) {
            pos += 1;
        }
        if pos == start {
            return None;
        }
        let command = text[start..pos].to_string();
        address_at(text, pos, bot).map(|end| (command, end))
    }

    /// Drop our `@handle` from trigger text. A leading `/cmd@ourbot` keeps one space before its
    /// arguments (`/reasoning@Bot medium` -> `/reasoning medium`), never gluing them to the command.
    pub fn clean_bot_trigger_text(text: Option<&str>, bot_username: &str) -> Option<String> {
        let text = text?;
        if text.is_empty() || bot_username.is_empty() {
            return Some(text.to_string());
        }
        if let Some(command) = command_after_address(text, bot_username, false) {
            if command
                .target
                .as_deref()
                .is_none_or(|target| target.eq_ignore_ascii_case(bot_username))
            {
                let mut rest = text[command.end..].to_string();
                if command.target.is_some() {
                    rest = format!(" {}", strip_prefix_separators(&rest));
                }
                rest = strip_leading_addresses(&rest, bot_username);
                rest = strip_addressed_tail(&rest, bot_username);
                return Some(format!("{}{}", command.command, rest).trim().to_string());
            }
        }
        if let Some((command, end)) = legacy_command(text, bot_username) {
            let rest = strip_all_addresses(&text[end..], bot_username);
            let rest = rest.trim();
            return Some(if rest.is_empty() {
                format!("/{command}")
            } else {
                format!("/{command} {rest}")
            });
        }
        let cleaned = strip_all_addresses(text, bot_username);
        let trimmed = cleaned.trim();
        Some(if trimmed.is_empty() {
            text.to_string()
        } else {
            trimmed.to_string()
        })
    }
}
