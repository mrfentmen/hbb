//! Pure platform-support leaves (P4).
//!
//! PARITY: `plugins/platforms/*/send_targets.py`, `adapter_hint.py`,
//! `dashboard_card.py`, `adapter_sync.py`, `session_proxy.py`, and the pure
//! Telegram/Slack helpers @ a6d60ed. Async adapter lifecycle code stays out of
//! this module; every function below is synchronous and deterministic.

pub mod buzz_send_targets {
    //! PARITY: `plugins/platforms/buzz/send_targets.py` @ a6d60ed.

    fn is_uuid(value: &str) -> bool {
        let bytes = value.as_bytes();
        if bytes.len() != 36 {
            return false;
        }
        for (index, byte) in bytes.iter().enumerate() {
            if matches!(index, 8 | 13 | 18 | 23) {
                if *byte != b'-' {
                    return false;
                }
            } else if !byte.is_ascii_hexdigit() {
                return false;
            }
        }
        true
    }

    /// `regex_stripped_parser(_SEND_UUID_RE)`: the stripped UUID or `None`.
    pub fn parse_send_target(value: &str) -> Option<(String, Option<String>)> {
        let trimmed = value.trim();
        is_uuid(trimmed).then(|| (trimmed.to_string(), None))
    }
}

pub mod discord_send_targets {
    //! PARITY: `plugins/platforms/discord/send_targets.py` @ a6d60ed.

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct StandaloneSendPolicy {
        pub label: &'static str,
        pub media: bool,
        pub all_sends: bool,
        pub captionable: bool,
        pub empty_list_between_chunks: bool,
        pub reply_file_over: u32,
    }

    pub const STANDALONE_SEND: StandaloneSendPolicy = StandaloneSendPolicy {
        label: "Discord",
        media: true,
        all_sends: true,
        captionable: true,
        empty_list_between_chunks: true,
        reply_file_over: 8,
    };

    fn digits(value: &str) -> bool {
        !value.is_empty() && value.bytes().all(|byte| byte.is_ascii_digit())
    }

    fn channel(value: &str) -> bool {
        value
            .strip_prefix('-')
            .map(digits)
            .unwrap_or_else(|| digits(value))
    }

    /// `regex_groups_parser(^\\s*(-?\\d+)(?::(\\d+))?\\s*$)`.
    pub fn parse_send_target(value: &str) -> Option<(String, Option<String>)> {
        let trimmed = value.trim();
        let (channel_part, thread_part) = match trimmed.split_once(':') {
            Some((channel_part, thread_part)) => {
                if thread_part.contains(':') || !digits(thread_part) {
                    return None;
                }
                (channel_part, Some(thread_part.to_string()))
            }
            None => (trimmed, None),
        };
        if !channel(channel_part) {
            return None;
        }
        Some((channel_part.to_string(), thread_part))
    }
}

pub mod matrix_send_targets {
    //! PARITY: `plugins/platforms/matrix/send_targets.py` @ a6d60ed.

    /// `"<room>:$<event_id>"`; `rfind` because Matrix room ids contain `:`.
    pub fn parse_send_target(value: &str) -> Option<(String, Option<String>)> {
        let trimmed = value.trim();
        let split = trimmed.rfind(":$")?;
        if split == 0 {
            return None;
        }
        Some((
            trimmed[..split].to_string(),
            Some(trimmed[split + 1..].to_string()),
        ))
    }
}

pub mod discord_adapter_hint {
    //! PARITY: `plugins/platforms/discord/adapter_hint.py` @ a6d60ed.

    pub const PLATFORM_HINT: &str = concat!(
        "You are in a Discord server or group chat communicating with your user. Discord renders standard ",
        "markdown natively (bold, italic, code blocks, links); tables are NOT supported — use bullet lists ",
        "or labeled lines. You can send media files natively: include MEDIA:/absolute/path/to/file in your ",
        "response. Images (.png, .jpg, .webp) are sent as photo attachments, audio as file attachments. You ",
        "can also include image URLs in markdown format ![alt](url) and they will be sent as attachments."
    );
}

pub mod slack_adapter_hint {
    //! PARITY: `plugins/platforms/slack/adapter_hint.py` @ a6d60ed.

    pub const PLATFORM_HINT: &str = concat!(
        "You are in a Slack workspace communicating with your user. Standard markdown is auto-converted to Slack ",
        "formatting (bold, headers, links, code); tables are NOT supported — use bullet lists or labeled lines. You ",
        "can send media files natively: include MEDIA:/absolute/path/to/file in your response. Images (.png, .jpg, ",
        ".webp) are uploaded as photo attachments, audio as file attachments. You can also include image URLs in ",
        "markdown format ![alt](url) and they will be uploaded as attachments."
    );
}

pub mod matrix_adapter_hint {
    //! PARITY: `plugins/platforms/matrix/adapter_hint.py` @ a6d60ed.

    pub const PLATFORM_HINT: &str = concat!(
        "You are in a Matrix room. Your markdown converts to HTML — bold, italic, code, headings, lists, ",
        "blockquotes, and links render. Do NOT use tables (popular clients like Element X collapse them into run-on ",
        "text — use '**Label:** value' lines or bullets), and avoid ||spoilers||, ~~strikethrough~~, and ",
        "checkboxes (they appear as literal characters). Prefer [descriptive text](url) over bare URLs. ",
        "You can send files natively: write MEDIA:/absolute/path/to/file in your response. ",
        "Images send as inline photos, audio (.ogg, .mp3) as voice/audio ",
        "messages, video (.mp4) inline, other files as attachments."
    );
}

pub mod telegram_adapter_hint {
    //! PARITY: `plugins/platforms/telegram/adapter_hint.py` @ a6d60ed.

    pub const PLATFORM_HINT: &str = concat!(
        "You are on Telegram. Standard Markdown auto-converts: **bold**, ",
        "*italic*, ~~strikethrough~~, ||spoiler||, `code`, ```blocks```, ",
        "[links](url), ## headers. Prefer bullets or labeled lines for structured data (no tables). ",
        "You can send files natively: write MEDIA:/absolute/path/to/file in your response. ",
        "Images (.png, .jpg, .webp) send as photos, videos (.mp4) play inline; image URLs via ![alt](url) send as ",
        "photos. Audio: add [[audio_as_voice]] on its own line to send ANY audio file as a native voice bubble ",
        "(non-Opus transcodes automatically); without it, .mp3/.m4a arrive as audio files, other formats as documents."
    );

    pub const CLARIFY_TOOL_NOTE: &str = concat!(
        "To offer a small fixed set of choices, call `clarify`: its choices render as tappable buttons that send the ",
        "answer back to you. Never fake controls with numbered lists or copy-to-clipboard text; those return nothing."
    );
}

pub mod dashboard_cards {
    //! PARITY: `plugins/platforms/telegram/dashboard_card.py` and
    //! `plugins/platforms/slack/dashboard_card.py` @ a6d60ed.

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct EnvValueRule {
        pub key: &'static str,
        pub validate: fn(&str) -> bool,
        pub message: &'static str,
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct DashboardCard {
        pub description: &'static str,
        pub docs_url: &'static str,
        pub env_vars: &'static [&'static str],
        pub rules: &'static [EnvValueRule],
    }

    fn telegram_bot_token(value: &str) -> bool {
        let Some((digits, token)) = value.split_once(':') else {
            return false;
        };
        !digits.is_empty()
            && digits.bytes().all(|byte| byte.is_ascii_digit())
            && token.len() >= 30
            && token
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
    }

    fn telegram_allowed_users(value: &str) -> bool {
        value
            .split(',')
            .map(str::trim)
            .filter(|part| !part.is_empty())
            .all(|part| part.bytes().all(|byte| byte.is_ascii_digit()))
    }

    fn slack_member_id(value: &str) -> bool {
        let bytes = value.as_bytes();
        bytes.len() >= 3
            && matches!(bytes[0], b'U' | b'W')
            && bytes[1..]
                .iter()
                .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit())
    }

    fn slack_allowed_users(value: &str) -> bool {
        value
            .split(',')
            .map(str::trim)
            .filter(|part| !part.is_empty())
            .all(|part| part == "*" || slack_member_id(part))
    }

    fn slack_bot_token(value: &str) -> bool {
        value.starts_with("xoxb-")
    }

    fn slack_app_token(value: &str) -> bool {
        value.starts_with("xapp-")
    }

    pub const TELEGRAM: DashboardCard = DashboardCard {
        description: "Run Hermes from Telegram DMs, groups, and topics.",
        docs_url: "https://core.telegram.org/bots/features#botfather",
        env_vars: &[
            "TELEGRAM_BOT_TOKEN",
            "TELEGRAM_ALLOWED_USERS",
            "TELEGRAM_PROXY",
        ],
        rules: &[
            EnvValueRule {
                key: "TELEGRAM_BOT_TOKEN",
                validate: telegram_bot_token,
                message: "Telegram bot token must be the complete token from @BotFather, such as 123456789:ABC…",
            },
            EnvValueRule {
                key: "TELEGRAM_ALLOWED_USERS",
                validate: telegram_allowed_users,
                message: "Telegram allowed users must be comma-separated numeric user IDs.",
            },
        ],
    };

    pub const SLACK: DashboardCard = DashboardCard {
        description: "Use Hermes from Slack via Socket Mode. Add allowed Slack member IDs so connected bots can respond.",
        docs_url: "https://api.slack.com/apps",
        env_vars: &[
            "SLACK_BOT_TOKEN",
            "SLACK_APP_TOKEN",
            "SLACK_ALLOWED_USERS",
        ],
        rules: &[
            EnvValueRule {
                key: "SLACK_BOT_TOKEN",
                validate: slack_bot_token,
                message: "Slack Bot Token must start with xoxb-. Paste the bot token from OAuth & Permissions.",
            },
            EnvValueRule {
                key: "SLACK_APP_TOKEN",
                validate: slack_app_token,
                message: "Slack App Token must start with xapp-. Paste the app-level token from Basic Information > App-Level Tokens.",
            },
            EnvValueRule {
                key: "SLACK_ALLOWED_USERS",
                validate: slack_allowed_users,
                message: "Slack allowed user IDs must be comma-separated member IDs like U01ABC2DEF3.",
            },
        ],
    };

    pub fn validate(card: &DashboardCard, key: &str, value: &str) -> Result<(), &'static str> {
        match card.rules.iter().find(|rule| rule.key == key) {
            Some(rule) if !(rule.validate)(value) => Err(rule.message),
            _ => Ok(()),
        }
    }
}

pub mod discord_ffmpeg_utils {
    //! PARITY: `plugins/platforms/discord/ffmpeg_utils.py` @ a6d60ed.
    //!
    //! Env expansion and filesystem discovery are caller seams; this function
    //! pins the precedence: explicit > shared lookup > Windows winget > PATH.

    pub fn resolve_ffmpeg_executable(
        explicit: Option<&str>,
        shared: Option<String>,
        winget_candidates: &[String],
    ) -> String {
        if let Some(explicit) = explicit.map(str::trim).filter(|value| !value.is_empty()) {
            return explicit.to_string();
        }
        if let Some(shared) = shared.filter(|value| !value.is_empty()) {
            return shared;
        }
        if let Some(candidate) = winget_candidates.last() {
            return candidate.clone();
        }
        "ffmpeg".to_string()
    }
}

pub mod matrix_session_proxy {
    //! PARITY: `plugins/platforms/matrix/session_proxy.py` @ a6d60ed.

    /// The session dials `proxy_url` unless it is a SOCKS proxy whose connector
    /// is missing; otherwise it uses the environment proxy the trusted session
    /// would read. Both outside values are injected by the caller.
    pub fn matrix_redaction_proxy(
        proxy_url: Option<&str>,
        socks_connector_missing: bool,
        env_proxy: Option<String>,
    ) -> Option<String> {
        if let Some(proxy) = proxy_url.filter(|proxy| !proxy.is_empty()) {
            let scheme = proxy.split("://").next().unwrap_or("").to_ascii_lowercase();
            if !(scheme.starts_with("socks") && socks_connector_missing) {
                return Some(proxy.to_string());
            }
        }
        env_proxy
    }
}

pub mod matrix_adapter_sync {
    //! PARITY: `plugins/platforms/matrix/adapter_sync.py` @ a6d60ed.

    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct MatrixAuthError {
        pub errcode: Option<String>,
        pub http_status: Option<i32>,
    }

    /// Only structured auth signals are permanent. Timeouts, dropped
    /// connections, and 5xx bodies are retried.
    pub fn is_permanent_matrix_auth_error(error: &MatrixAuthError) -> bool {
        if let Some(errcode) = error.errcode.as_deref() {
            if matches!(
                errcode.trim().to_ascii_lowercase().as_str(),
                "m_unknown_token" | "m_missing_token" | "m_forbidden"
            ) {
                return true;
            }
        }
        matches!(error.http_status, Some(401 | 403))
    }
}

pub mod telegram_intake {
    //! PARITY: `plugins/platforms/telegram/telegram_intake.py` @ a6d60ed.
    //!
    //! Message objects cross the seam as their identity only; the adapter's
    //! observable rule is which update field is the effective message.

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct TelegramUpdate {
        pub effective_message: Option<u64>,
        pub message: Option<u64>,
        pub business_message: Option<u64>,
        pub edited_business_message: Option<u64>,
    }

    pub fn effective_update_message(update: &TelegramUpdate) -> Option<u64> {
        let message = update.effective_message.or(update.message)?;
        if Some(message) == update.business_message
            || Some(message) == update.edited_business_message
        {
            return None;
        }
        Some(message)
    }
}

pub mod slack_slash_payload {
    //! PARITY: `plugins/platforms/slack/adapter_slash_payload.py` @ a6d60ed.

    use std::collections::BTreeMap;

    #[derive(Debug, Clone, Default, PartialEq, Eq)]
    pub struct NestedTimestamps {
        pub thread_ts: Option<String>,
        pub message_ts: Option<String>,
    }

    #[derive(Debug, Clone, Default, PartialEq, Eq)]
    pub struct SlashPayload {
        pub command: Option<String>,
        pub text: Option<String>,
        pub thread_ts: Option<String>,
        pub message_ts: Option<String>,
        pub message: Option<NestedTimestamps>,
        pub container: Option<NestedTimestamps>,
    }

    pub fn slash_command_text(
        command: &SlashPayload,
        subcommands: &BTreeMap<String, String>,
    ) -> String {
        let slash_name = command
            .command
            .as_deref()
            .unwrap_or("")
            .trim_start_matches('/')
            .trim()
            .to_string();
        let raw_text = command.text.clone().unwrap_or_default();
        if slash_name != "hermes" && !slash_name.is_empty() {
            return if raw_text.is_empty() {
                format!("/{slash_name}")
            } else {
                format!("/{slash_name} {raw_text}")
            };
        }
        let legacy_text = raw_text.trim();
        let mut subcommands = subcommands.clone();
        subcommands.insert("compact".to_string(), "/compress".to_string());
        let first_word = legacy_text.split_whitespace().next().unwrap_or("");
        if let Some(mapped) = subcommands.get(first_word) {
            let rest = legacy_text[first_word.len()..].trim();
            return if rest.is_empty() {
                mapped.clone()
            } else {
                format!("{mapped} {rest}")
            };
        }
        if legacy_text.is_empty() {
            "/help".to_string()
        } else {
            legacy_text.to_string()
        }
    }

    pub fn slash_thread_id(command: &SlashPayload) -> Option<String> {
        let nested = [command.message.as_ref(), command.container.as_ref()];
        for key in ["thread_ts", "message_ts"] {
            let direct = match key {
                "thread_ts" => command.thread_ts.as_ref(),
                _ => command.message_ts.as_ref(),
            };
            if direct.is_some() {
                return direct.cloned();
            }
            for payload in nested.iter().flatten() {
                let value = match key {
                    "thread_ts" => payload.thread_ts.as_ref(),
                    _ => payload.message_ts.as_ref(),
                };
                if value.is_some() {
                    return value.cloned();
                }
            }
        }
        None
    }
}

pub mod telegram_draft_budget {
    //! PARITY: `plugins/platforms/telegram/telegram_draft_budget.py` @ a6d60ed.
    //!
    //! `chat_id` normalization is the caller's seam; the budget itself keeps one
    //! deque per peer and claims the slot before the request goes out.

    use std::collections::{BTreeMap, VecDeque};

    pub const WINDOWS: [(f64, usize); 2] = [(5.0, 20), (30.0, 40)];
    const LONGEST: f64 = 30.0;

    #[derive(Debug, Default)]
    pub struct TelegramAiActionBudget {
        calls_by_chat: BTreeMap<String, VecDeque<f64>>,
    }

    impl TelegramAiActionBudget {
        /// `0.0` when claimed; otherwise seconds until a slot frees.
        pub fn claim(&mut self, chat_id: &str, now: f64) -> f64 {
            let calls = self.calls_by_chat.entry(chat_id.to_string()).or_default();
            while calls.front().is_some_and(|first| now - first >= LONGEST) {
                calls.pop_front();
            }
            let mut delay = 0.0_f64;
            for (seconds, limit) in WINDOWS {
                if calls.len() >= limit {
                    delay = delay.max(calls[calls.len() - limit] + seconds - now);
                }
            }
            if delay > 0.0 {
                return delay;
            }
            calls.push_back(now);
            self.calls_by_chat
                .retain(|_, calls| calls.back().is_some_and(|last| now - last < LONGEST));
            0.0
        }
    }
}

pub mod slack_reactions_context {
    //! PARITY: `plugins/platforms/slack/adapter_reactions_context.py` @ a6d60ed.

    use serde_json::Value;

    pub const REACTION_MARKER_MAX: usize = 8;

    fn safe_name(raw: &str) -> String {
        raw.chars()
            .filter(|ch| {
                ch.is_alphanumeric() || matches!(ch, '_' | '+' | '\'' | '-' | ':')
            })
            .collect::<String>()
            .trim_matches(':')
            .to_string()
    }

    pub fn slack_reactions_marker(message: &Value) -> String {
        let Some(reactions) = message.get("reactions").and_then(Value::as_array) else {
            return String::new();
        };
        let mut parts = Vec::new();
        for reaction in reactions {
            let Some(reaction) = reaction.as_object() else {
                continue;
            };
            let name = safe_name(reaction.get("name").and_then(Value::as_str).unwrap_or(""));
            if name.is_empty() {
                continue;
            }
            let count = reaction.get("count").and_then(Value::as_i64).unwrap_or(0);
            parts.push(if count > 1 {
                format!(":{name}:×{count}")
            } else {
                format!(":{name}:")
            });
        }
        if parts.is_empty() {
            return String::new();
        }
        let extra = parts.len().saturating_sub(REACTION_MARKER_MAX);
        let mut shown: Vec<String> = parts.into_iter().take(REACTION_MARKER_MAX).collect();
        if extra > 0 {
            shown.push(format!("+{extra} more"));
        }
        format!("[reactions: {}]", shown.join(" "))
    }
}
