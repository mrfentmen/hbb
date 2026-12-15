//! Platform adapter contract (vibe.md V3, tasks 31–40).
//!
//! Freezes the adapter-facing surface: normalized inbound/outbound
//! messages, reply/thread references, typed platform errors, rate-limit
//! and retry metadata, and the name-keyed adapter registry. Platform
//! adapters map their wire formats onto these types; nothing
//! platform-specific crosses this contract.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::time::Duration;
use thiserror::Error;

/// A platform-specific pointer to one message: chat + platform message id.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessageRef {
    pub platform: String,
    pub chat: String,
    pub message_id: String,
}

/// A normalized message received from a platform (task 32).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InboundMessage {
    pub platform: String,
    /// Chat, channel, or room id.
    pub chat: String,
    pub message_id: String,
    /// Platform user id of the sender.
    pub from: String,
    /// Plain text content; media-only messages leave this empty.
    pub text: String,
    /// Media attached to the message.
    pub media: Vec<MediaRef>,
    /// The reply/thread anchor this message carries, if any.
    pub reply: Option<ReplyRef>,
}

/// Reply and thread anchors carried with messages (task 34).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReplyRef {
    /// Message being replied to.
    pub reply_to: Option<MessageRef>,
    /// Thread the message belongs to, when the platform has threads.
    pub thread: Option<ThreadRef>,
}

/// Thread reference (task 34).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThreadRef {
    pub chat: String,
    pub thread_id: String,
}

/// A media attachment on a message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MediaRef {
    pub kind: MediaKind,
    /// Platform's media/file id.
    pub id: String,
}

/// Platform-neutral media kinds (task 31: media boundaries).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MediaKind {
    Image,
    Audio,
    Video,
    Document,
}

/// Media payload to upload with an outbound message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MediaUpload {
    pub kind: MediaKind,
    pub data: Vec<u8>,
    pub filename: String,
}

/// A normalized message to send to a platform (task 33).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutboundMessage {
    pub chat: String,
    pub text: String,
    /// Media to upload with the message.
    pub media: Vec<MediaUpload>,
    /// Reply/thread anchors.
    pub reply: ReplyRef,
}

/// Typed platform errors (task 35). Adapters map their wire errors into
/// these; nothing platform-specific crosses the contract.
#[derive(Debug, Error)]
pub enum PlatformError {
    /// Credentials missing, invalid, or expired.
    #[error("auth: {0}")]
    Auth(String),
    /// Platform rate limit hit; retry metadata attached (task 36).
    #[error("rate limited, retry after {retry_after_secs}s")]
    RateLimited {
        retry_after_secs: u64,
        meta: RateLimitMeta,
    },
    /// Target (chat or message) does not exist or is not visible.
    #[error("not found: {0}")]
    NotFound(String),
    /// Invalid input: empty text with no media, oversized payload, etc.
    #[error("invalid input: {0}")]
    InvalidInput(String),
    /// Transport failure (network, timeout); retryable.
    #[error("transport: {0}")]
    Transport(String),
}

/// Rate-limit and retry metadata attached to [`PlatformError::RateLimited`]
/// (task 36).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct RateLimitMeta {
    /// Requests remaining in the current window, when the platform reports it.
    pub remaining: Option<u64>,
    /// Seconds until the window resets, when the platform reports it.
    pub reset_in_secs: Option<u64>,
    /// Backoff family the adapter recommends for retries.
    pub backoff: Backoff,
}

/// Backoff families the runner may apply on retries (task 36).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Backoff {
    #[default]
    None,
    /// Fixed-delay retries.
    Fixed { delay_secs: u64 },
    /// Exponential backoff, capped.
    Exponential { base_secs: u64, max_secs: u64 },
}

/// The adapter contract (task 31): send, receive, edit, delete, media.
pub trait PlatformAdapter: Send + Sync {
    /// Adapter name as registered (e.g. "telegram").
    fn name(&self) -> &str;
    /// Send one outbound message; returns the platform's message ref.
    fn send(&self, msg: &OutboundMessage) -> Result<MessageRef, PlatformError>;
    /// Edit a previously sent message.
    fn edit(&self, target: &MessageRef, msg: &OutboundMessage)
        -> Result<MessageRef, PlatformError>;
    /// Delete a previously sent message.
    fn delete(&self, target: &MessageRef) -> Result<(), PlatformError>;
    /// Receive inbound messages, waiting up to `timeout` (long-poll or
    /// drain depending on the platform transport).
    fn receive(&self, timeout: Duration) -> Result<Vec<InboundMessage>, PlatformError>;
    /// Upload media; returns the platform's media id.
    fn upload_media(&self, media: &MediaUpload) -> Result<MediaId, PlatformError>;
    /// Download media by id.
    fn download_media(&self, id: &MediaId) -> Result<Vec<u8>, PlatformError>;
}

/// Handle returned by a successful media upload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MediaId(pub String);

/// Name-keyed adapter registry (tasks 38–39): duplicate adapter names are
/// rejected, unknown names are [`PlatformError::NotFound`].
#[derive(Default)]
pub struct AdapterRegistry {
    adapters: HashMap<String, Box<dyn PlatformAdapter>>,
}

impl AdapterRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Register an adapter; rejects a duplicate adapter name (task 39).
    pub fn register(&mut self, adapter: Box<dyn PlatformAdapter>) -> Result<(), PlatformError> {
        let name = adapter.name().to_string();
        if self.adapters.contains_key(&name) {
            return Err(PlatformError::InvalidInput(format!(
                "duplicate adapter name: {name}"
            )));
        }
        self.adapters.insert(name, adapter);
        Ok(())
    }

    /// Look up an adapter by name; unknown names are
    /// [`PlatformError::NotFound`] (task 38).
    pub fn get(&self, name: &str) -> Result<&dyn PlatformAdapter, PlatformError> {
        self.adapters
            .get(name)
            .map(|a| a.as_ref())
            .ok_or_else(|| PlatformError::NotFound(format!("adapter: {name}")))
    }

    /// Number of registered adapters.
    pub fn len(&self) -> usize {
        self.adapters.len()
    }

    /// Whether the registry is empty.
    pub fn is_empty(&self) -> bool {
        self.adapters.is_empty()
    }
}

/// Credentials for one platform, loaded from the config's
/// `platforms.<name>` table (task 37). Tokens are held opaquely; the
/// adapter owns how it presents them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Credentials {
    /// Platform token (bot token, app token).
    pub token: String,
    /// Optional secondary credential (webhook signing secret).
    pub signing_secret: Option<String>,
}

/// Load a platform's credentials from a `[platforms.<name>]` config table.
/// Missing platform → `None`; present-but-empty token → [`PlatformError::Auth`].
pub fn load_credentials(
    config: &serde_json::Value,
    platform: &str,
) -> Result<Option<Credentials>, PlatformError> {
    let Some(table) = config.get("platforms").and_then(|p| p.get(platform)) else {
        return Ok(None);
    };
    let token = table
        .get("token")
        .and_then(|t| t.as_str())
        .ok_or_else(|| PlatformError::Auth(format!("platforms.{platform}: missing token")))?;
    if token.trim().is_empty() {
        return Err(PlatformError::Auth(format!(
            "platforms.{platform}: empty token"
        )));
    }
    Ok(Some(Credentials {
        token: token.to_string(),
        signing_secret: table
            .get("signing_secret")
            .and_then(|s| s.as_str())
            .map(String::from),
    }))
}

/// Scrub a secret out of an error message: transport errors embed the
/// request URL, and the Telegram/Slack URL paths carry the bot token. A
/// leaked token in an error string ends up in logs (RULES: never log
/// secrets).
pub(crate) fn scrub_secret(mut message: String, secret: &str) -> String {
    if !secret.is_empty() {
        message = message.replace(secret, "[REDACTED]");
    }
    message
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TestAdapter {
        fail_auth: bool,
    }

    impl PlatformAdapter for TestAdapter {
        fn name(&self) -> &str {
            "test"
        }
        fn send(&self, _msg: &OutboundMessage) -> Result<MessageRef, PlatformError> {
            if self.fail_auth {
                return Err(PlatformError::Auth("bad token".into()));
            }
            Ok(MessageRef {
                platform: "test".into(),
                chat: "c1".into(),
                message_id: "m1".into(),
            })
        }
        fn edit(&self, _t: &MessageRef, _m: &OutboundMessage) -> Result<MessageRef, PlatformError> {
            Ok(MessageRef {
                platform: "test".into(),
                chat: "c1".into(),
                message_id: "m2".into(),
            })
        }
        fn delete(&self, _t: &MessageRef) -> Result<(), PlatformError> {
            Ok(())
        }
        fn receive(&self, _timeout: Duration) -> Result<Vec<InboundMessage>, PlatformError> {
            Ok(vec![])
        }
        fn upload_media(&self, _m: &MediaUpload) -> Result<MediaId, PlatformError> {
            Ok(MediaId("med1".into()))
        }
        fn download_media(&self, _id: &MediaId) -> Result<Vec<u8>, PlatformError> {
            Ok(vec![])
        }
    }

    #[test]
    fn registry_rejects_duplicate_names() {
        let mut reg = AdapterRegistry::new();
        reg.register(Box::new(TestAdapter { fail_auth: false }))
            .unwrap();
        let dup = Box::new(TestAdapter { fail_auth: true });
        assert!(matches!(
            reg.register(dup),
            Err(PlatformError::InvalidInput(msg)) if msg.contains("duplicate")
        ));
    }

    #[test]
    fn registry_get_unknown_is_not_found() {
        let reg = AdapterRegistry::new();
        assert!(matches!(reg.get("nope"), Err(PlatformError::NotFound(_))));
    }

    #[test]
    fn load_credentials_missing_platform_is_none() {
        let cfg = serde_json::json!({});
        assert!(load_credentials(&cfg, "telegram").unwrap().is_none());
    }

    #[test]
    fn load_credentials_empty_token_is_auth_error() {
        let cfg = serde_json::json!({"platforms": {"telegram": {"token": ""}}});
        assert!(matches!(
            load_credentials(&cfg, "telegram"),
            Err(PlatformError::Auth(_))
        ));
    }

    #[test]
    fn load_credentials_ok() {
        let cfg = serde_json::json!({"platforms": {"telegram": {"token": "t"}}});
        let c = load_credentials(&cfg, "telegram").unwrap().unwrap();
        assert_eq!(c.token, "t");
        assert!(c.signing_secret.is_none());
    }

    #[test]
    fn round_trips_serde_types() {
        let m = OutboundMessage {
            chat: "c1".into(),
            text: "hi".into(),
            media: vec![],
            reply: ReplyRef {
                reply_to: None,
                thread: None,
            },
        };
        let json = serde_json::to_string(&m).unwrap();
        assert_eq!(serde_json::from_str::<OutboundMessage>(&json).unwrap(), m);
    }
}
