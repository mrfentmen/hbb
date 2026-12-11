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
