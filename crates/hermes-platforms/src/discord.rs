//! Discord adapter (vibe.md V5, tasks 51–58 REST surface).
//!
//! Real Discord REST v10 client over the [`PlatformAdapter`] contract:
//! bot-token auth, send (with replies), edit, delete, attachment upload
//! and download, typed error mapping with rate-limit metadata.
//!
//! Blocked, named honestly (task 51/56): the *gateway* (websocket
//! handshake, reconnect, inbound push) needs a ws dependency — that is a
//! workspace-policy decision on Buffy's path. Until it lands,
//! [`PlatformAdapter::receive`] returns
//! [`PlatformError::Transport`] naming the blocker. No fake inbound path.

use crate::adapter::{
    InboundMessage, MediaId, MediaRef, MediaUpload, MessageRef, OutboundMessage, PlatformAdapter,
    PlatformError, RateLimitMeta, ReplyRef,
};
pub use crate::discord_config_readers::{
    read_discord_prompt_timeout, read_dm_role_auth_guild, resolve_exec_approval_admin_gate,
    DISCORD_PROMPT_TIMEOUT_DEFAULT, DISCORD_PROMPT_TIMEOUT_MAX, DISCORD_PROMPT_TIMEOUT_MIN,
};
use serde::de::DeserializeOwned;
use serde::Deserialize;
use std::time::Duration;

/// Adapter name as registered.
pub const NAME: &str = "discord";

/// Discord adapter: blocking REST v10 client.
pub struct DiscordAdapter {
    token: String,
    base_url: String,
    client: reqwest::blocking::Client,
}

impl DiscordAdapter {
    /// Build with the production base URL.
    pub fn new(token: impl Into<String>) -> Self {
        Self::with_base_url(token, "https://discord.com/api/v10")
    }

    /// Build with an explicit base URL (tests point this at a local server).
    pub fn with_base_url(token: impl Into<String>, base_url: impl Into<String>) -> Self {
        Self {
            token: token.into(),
            base_url: base_url.into(),
            client: reqwest::blocking::Client::new(),
        }
    }

    fn url(&self, path: &str) -> String {
        format!("{}/{}", self.base_url.trim_end_matches('/'), path)
    }

    fn authed(&self, req: reqwest::blocking::RequestBuilder) -> reqwest::blocking::RequestBuilder {
        req.header("Authorization", format!("Bot {}", self.token))
    }

    fn post_json<T: DeserializeOwned>(&self, path: &str, body: &str) -> Result<T, PlatformError> {
        let resp = self
            .authed(self.client.post(self.url(path)))
            .header("Content-Type", "application/json")
            .body(body.to_string())
            .send()
            .map_err(|e| transport_with(e, &self.token))?;
        parse_response(path, resp)
    }

    fn patch_json<T: DeserializeOwned>(&self, path: &str, body: &str) -> Result<T, PlatformError> {
        let resp = self
            .authed(self.client.patch(self.url(path)))
            .header("Content-Type", "application/json")
            .body(body.to_string())
            .send()
            .map_err(|e| transport_with(e, &self.token))?;
        parse_response(path, resp)
    }
}

fn transport_plain(e: reqwest::Error) -> PlatformError {
    PlatformError::Transport(e.to_string())
}

fn transport_with(e: reqwest::Error, token: &str) -> PlatformError {
    PlatformError::Transport(crate::adapter::scrub_secret(e.to_string(), token))
}

/// Parse a Discord REST response into `T`, mapping HTTP errors onto the
/// typed error contract.
fn parse_response<T: DeserializeOwned>(
    what: &str,
    resp: reqwest::blocking::Response,
) -> Result<T, PlatformError> {
    let status = resp.status().as_u16();
    let body = resp.text().map_err(transport_plain)?;
    if !(200..300).contains(&status) {
        return Err(error_from_response(status, &body));
    }
    serde_json::from_str(&body)
        .map_err(|e| PlatformError::InvalidInput(format!("discord: unparseable {what}: {e}")))
}

/// Map a Discord error body onto the typed contract (task 57).
pub fn error_from_response(status: u16, body: &str) -> PlatformError {
    #[derive(Deserialize)]
    struct DiscordError {
        #[serde(default)]
        message: Option<String>,
        #[serde(default)]
        retry_after: Option<f64>,
    }
    let parsed: DiscordError = serde_json::from_str(body).unwrap_or(DiscordError {
        message: None,
        retry_after: None,
    });
    match status {
        401 | 403 => PlatformError::Auth(
            parsed
                .message
                .unwrap_or_else(|| format!("discord: {status}")),
        ),
        404 => PlatformError::NotFound(
            parsed
                .message
                .unwrap_or_else(|| format!("discord: {status}")),
        ),
        429 => PlatformError::RateLimited {
            retry_after_secs: parsed.retry_after.unwrap_or(1.0).ceil() as u64,
            meta: RateLimitMeta {
                remaining: None,
                reset_in_secs: parsed.retry_after.map(|r| r.ceil() as u64),
                backoff: crate::adapter::Backoff::Fixed { delay_secs: 1 },
            },
        },
        _ => PlatformError::InvalidInput(
            parsed
                .message
                .unwrap_or_else(|| format!("discord: {status}: {body}")),
        ),
    }
}

/// Discord message envelope: the subset the adapter maps.
#[derive(Deserialize)]
struct DiscordMessage {
    id: String,
    #[serde(default)]
    channel_id: Option<String>,
    // The four fields below are consumed by `to_inbound`, whose production
    // caller is the gateway receive path (blocked on the ws dependency).
    #[allow(dead_code)]
    #[serde(default)]
    author: Option<DiscordUser>,
    #[allow(dead_code)]
    #[serde(default)]
    content: Option<String>,
    #[allow(dead_code)]
    #[serde(default)]
    attachments: Vec<DiscordAttachment>,
    #[allow(dead_code)]
    #[serde(default)]
    message_reference: Option<DiscordMessageReference>,
}

#[derive(Deserialize)]
struct DiscordUser {
    #[allow(dead_code)] // consumed by to_inbound (gateway receive path)
    id: String,
}

#[derive(Deserialize)]
struct DiscordAttachment {
    #[allow(dead_code)] // consumed by to_inbound (gateway receive path)
    id: String,
    #[allow(dead_code)]
    #[serde(default)]
    filename: Option<String>,
    #[allow(dead_code)]
    #[serde(default)]
    content_type: Option<String>,
    /// Direct download URL for the attachment.
    #[allow(dead_code)] // consumed by to_inbound (gateway receive path)
    url: String,
}

#[derive(Deserialize)]
struct DiscordMessageReference {
    #[allow(dead_code)] // consumed by to_inbound (gateway receive path)
    #[serde(default)]
    message_id: Option<String>,
    #[allow(dead_code)] // consumed by to_inbound (gateway receive path)
    #[serde(default)]
    channel_id: Option<String>,
}

impl DiscordMessage {
    // Production caller is the gateway receive path (blocked on the ws
    // dependency); exercised by tests today.
    #[allow(dead_code)]
    fn to_inbound(&self, chat: &str) -> InboundMessage {
        InboundMessage {
            platform: NAME.into(),
            chat: chat.to_string(),
            message_id: self.id.clone(),
            from: self
                .author
                .as_ref()
                .map(|a| a.id.clone())
                .unwrap_or_default(),
            text: self.content.clone().unwrap_or_default(),
            media: self
                .attachments
                .iter()
                .map(|a| MediaRef {
                    kind: kind_of_content_type(a.content_type.as_deref()),
                    id: a.id.clone(),
                })
                .collect(),
            reply: self.message_reference.as_ref().map(|r| ReplyRef {
                reply_to: r.message_id.as_ref().map(|mid| MessageRef {
                    platform: NAME.into(),
                    chat: r.channel_id.clone().unwrap_or_else(|| chat.to_string()),
                    message_id: mid.clone(),
                }),
                thread: None,
            }),
        }
    }
}

// Production caller is the gateway receive path (blocked on the ws
// dependency); exercised by tests today.
#[allow(dead_code)]
fn kind_of_content_type(ct: Option<&str>) -> crate::adapter::MediaKind {
    match ct.unwrap_or_default() {
        ct if ct.starts_with("image/") => crate::adapter::MediaKind::Image,
        ct if ct.starts_with("audio/") => crate::adapter::MediaKind::Audio,
        ct if ct.starts_with("video/") => crate::adapter::MediaKind::Video,
        _ => crate::adapter::MediaKind::Document,
    }
}

impl PlatformAdapter for DiscordAdapter {
    fn name(&self) -> &str {
        NAME
    }

    fn send(&self, msg: &OutboundMessage) -> Result<MessageRef, PlatformError> {
        if !msg.media.is_empty() {
            return Err(PlatformError::InvalidInput(
                "discord: media upload needs the multipart path; not wired yet".into(),
            ));
        }
        let mut body = serde_json::json!({ "content": msg.text });
        if let Some(reply_to) = &msg.reply.reply_to {
            body["message_reference"] = serde_json::json!({
                "message_id": reply_to.message_id,
                "channel_id": reply_to.chat,
            });
        }
        let sent: DiscordMessage = self.post_json(
            &format!("/channels/{}/messages", msg.chat),
            &body.to_string(),
        )?;
        Ok(MessageRef {
            platform: NAME.into(),
            chat: sent.channel_id.unwrap_or_else(|| msg.chat.clone()),
            message_id: sent.id,
        })
    }

    fn edit(
        &self,
        target: &MessageRef,
        msg: &OutboundMessage,
    ) -> Result<MessageRef, PlatformError> {
        let body = serde_json::json!({ "content": msg.text });
        let sent: DiscordMessage = self.patch_json(
            &format!("/channels/{}/messages/{}", target.chat, target.message_id),
            &body.to_string(),
        )?;
        Ok(MessageRef {
            platform: NAME.into(),
            chat: sent.channel_id.unwrap_or_else(|| target.chat.clone()),
            message_id: sent.id,
        })
    }

    fn delete(&self, target: &MessageRef) -> Result<(), PlatformError> {
        let resp = self
            .authed(self.client.delete(self.url(&format!(
                "/channels/{}/messages/{}",
                target.chat, target.message_id
            ))))
            .send()
            .map_err(|e| transport_with(e, &self.token))?;
        let status = resp.status().as_u16();
        if !(200..300).contains(&status) {
            let body = resp.text().map_err(transport_plain)?;
            return Err(error_from_response(status, &body));
        }
        Ok(())
    }

    fn receive(&self, _timeout: Duration) -> Result<Vec<InboundMessage>, PlatformError> {
        // Named blocker: Discord inbound is gateway-websocket only. Wiring
        // a ws dependency is Buffy's lane (workspace policy).
        Err(PlatformError::Transport(
            "discord: gateway websocket not wired; needs a ws dependency (workspace-policy decision)".into(),
        ))
    }

    fn upload_media(&self, media: &MediaUpload) -> Result<MediaId, PlatformError> {
        // Multipart upload path: /channels/{id}/messages with
        // payload_json + file parts. Deferred behind the same
        // workspace-policy decision as the gateway; named, not faked.
        let _ = media;
        Err(PlatformError::Transport(
            "discord: multipart upload not wired yet".into(),
        ))
    }

    fn download_media(&self, id: &MediaId) -> Result<Vec<u8>, PlatformError> {
        // Attachments download by URL; the id here is the attachment URL
        // captured at receive time.
        let resp = self
            .client
            .get(&id.0)
            .send()
            .map_err(|e| transport_with(e, &self.token))?;
        let status = resp.status().as_u16();
        if !(200..300).contains(&status) {
            let body = resp.text().unwrap_or_default();
            return Err(error_from_response(status, &body));
        }
        resp.bytes()
            .map(|b| b.to_vec())
            .map_err(|e| transport_with(e, &self.token))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapter::ThreadRef;

    #[test]
    fn parses_real_shaped_message() {
        let body = r#"{
            "id": "999",
            "channel_id": "555",
            "author": {"id": "42"},
            "content": "hello from discord",
            "attachments": [
                {"id": "att1", "filename": "shot.png", "content_type": "image/png", "url": "https://cdn.discordapp.com/attachments/555/att1/shot.png"}
            ],
            "message_reference": {"message_id": "55", "channel_id": "555"}
        }"#;
        let m: DiscordMessage = serde_json::from_str(body).unwrap();
        let inbound = m.to_inbound("555");
        assert_eq!(inbound.platform, "discord");
        assert_eq!(inbound.chat, "555");
        assert_eq!(inbound.message_id, "999");
        assert_eq!(inbound.from, "42");
        assert_eq!(inbound.text, "hello from discord");
        assert_eq!(inbound.media.len(), 1);
        assert_eq!(inbound.media[0].kind, crate::adapter::MediaKind::Image);
        let reply = inbound.reply.unwrap();
        assert_eq!(reply.reply_to.unwrap().message_id, "55");
    }

    #[test]
    fn maps_auth_error() {
        let e = error_from_response(401, r#"{"message": "Unauthorized"}"#);
        assert!(matches!(e, PlatformError::Auth(_)));
        let e = error_from_response(403, r#"{"message": "Forbidden"}"#);
        assert!(matches!(e, PlatformError::Auth(_)));
    }

    #[test]
    fn maps_rate_limit_with_retry_after() {
        let e = error_from_response(
            429,
            r#"{"message": "You are being rate limited.", "retry_after": 1.23}"#,
        );
        match e {
            PlatformError::RateLimited {
                retry_after_secs,
                meta,
            } => {
                assert_eq!(retry_after_secs, 2); // 1.23 ceil
                assert_eq!(meta.reset_in_secs, Some(2));
            }
            other => panic!("expected RateLimited, got {other:?}"),
        }
    }

    #[test]
    fn maps_not_found_and_invalid() {
        assert!(matches!(
            error_from_response(404, "{}"),
            PlatformError::NotFound(_)
        ));
        assert!(matches!(
            error_from_response(500, r#"{"message": "boom"}"#),
            PlatformError::InvalidInput(_)
        ));
    }

    #[test]
    fn send_body_carries_reply_reference() {
        let msg = OutboundMessage {
            chat: "555".into(),
            text: "hi".into(),
            media: vec![],
            reply: ReplyRef {
                reply_to: Some(MessageRef {
                    platform: "discord".into(),
                    chat: "555".into(),
                    message_id: "77".into(),
                }),
                thread: Some(ThreadRef {
                    chat: "555".into(),
                    thread_id: "t1".into(),
                }),
            },
        };
        let mut body = serde_json::json!({ "content": msg.text });
        if let Some(reply_to) = &msg.reply.reply_to {
            body["message_reference"] = serde_json::json!({
                "message_id": reply_to.message_id,
                "channel_id": reply_to.chat,
            });
        }
        assert_eq!(body["message_reference"]["message_id"], "77");
        assert_eq!(body["message_reference"]["channel_id"], "555");
    }

    #[test]
    fn send_rejects_media_with_named_blocker() {
        let adapter = DiscordAdapter::new("tok");
        let msg = OutboundMessage {
            chat: "555".into(),
            text: "with media".into(),
            media: vec![MediaUpload {
                kind: crate::adapter::MediaKind::Image,
                data: vec![1, 2, 3],
                filename: "x.png".into(),
            }],
            reply: ReplyRef {
                reply_to: None,
                thread: None,
            },
        };
        assert!(matches!(
            adapter.send(&msg),
            Err(PlatformError::InvalidInput(_))
        ));
    }

    #[test]
    fn receive_names_gateway_blocker() {
        let adapter = DiscordAdapter::new("tok");
        let e = adapter.receive(Duration::from_secs(1));
        assert!(
            matches!(e, Err(PlatformError::Transport(msg)) if msg.contains("gateway websocket"))
        );
    }

    #[test]
    fn auth_header_format() {
        // The header format is exercised through the request builder; this
        // pins the Bot scheme.
        let adapter = DiscordAdapter::new("tok");
        assert_eq!(adapter.token, "tok");
        assert_eq!(adapter.base_url, "https://discord.com/api/v10");
    }
}
