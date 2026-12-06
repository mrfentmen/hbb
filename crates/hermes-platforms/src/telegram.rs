//! Telegram Bot API adapter (`vibe.md` V4).
//!
//! Maps the [`PlatformAdapter`] contract onto `https://api.telegram.org`
//! over a blocking reqwest client: outbound text via `sendMessage`,
//! inbound via long-poll `getUpdates`, media download via `getFile` +
//! `/file/bot<token>/<path>`.
//!
//! V4 scope cuts: media *upload* is not wired (`upload_media` only mints
//! an offline handle from the filename; multipart sendPhoto/sendDocument
//! lands later), and `receive` passes no getUpdates `offset`, so
//! unconfirmed updates re-deliver until a caller tracks `update_id`.

use crate::adapter::{
    Backoff, InboundMessage, MediaId, MediaKind, MediaRef, MediaUpload, MessageRef,
    OutboundMessage, PlatformAdapter, PlatformError, RateLimitMeta, ReplyRef,
};
use serde::de::DeserializeOwned;
use serde::Deserialize;
use std::time::Duration;

/// Adapter name as registered.
pub const NAME: &str = "telegram";

/// Telegram adapter: blocking Bot API client ([`PlatformAdapter`]).
pub struct TelegramAdapter {
    token: String,
    base_url: String,
    client: reqwest::blocking::Client,
}

impl TelegramAdapter {
    /// Token-only constructor against the public Bot API host.
    pub fn new(token: impl Into<String>) -> Self {
        Self::with_base_url(token, "https://api.telegram.org")
    }

    /// Test constructor: same client, overridden API host.
    pub fn with_base_url(token: impl Into<String>, base_url: impl Into<String>) -> Self {
        Self {
            token: token.into(),
            base_url: base_url.into(),
            client: reqwest::blocking::Client::new(),
        }
    }

    fn url(&self, method: &str) -> String {
        format!(
            "{}/bot{}/{}",
            self.base_url.trim_end_matches('/'),
            self.token,
            method
        )
    }

    fn post_json<T: DeserializeOwned>(
        &self,
        method: &str,
        body: serde_json::Value,
    ) -> Result<T, PlatformError> {
        let payload = serde_json::to_vec(&body).map_err(|e| {
            PlatformError::InvalidInput(format!("telegram: serialize {method}: {e}"))
        })?;
        let resp = self
            .client
            .post(self.url(method))
            .header("Content-Type", "application/json")
            .body(payload)
            .send()
            .map_err(|e| transport_with(e, &self.token))?;
        self.parse_response(method, resp)
    }

    fn get_json<T: DeserializeOwned>(
        &self,
        method: &str,
        query: &[(&str, &str)],
    ) -> Result<T, PlatformError> {
        let resp = self
            .client
            .get(self.url(method))
            .query(query)
            .send()
            .map_err(|e| transport_with(e, &self.token))?;
        self.parse_response(method, resp)
    }

    fn parse_response<T: DeserializeOwned>(
        &self,
        method: &str,
        resp: reqwest::blocking::Response,
    ) -> Result<T, PlatformError> {
        let status = resp.status().as_u16();
        let body = resp.text().map_err(|e| transport_with(e, &self.token))?;
        if !(200..300).contains(&status) {
            return Err(error_from_response(status, &body));
        }
        let env: TgEnvelope<T> = serde_json::from_str(&body).map_err(|e| {
            PlatformError::InvalidInput(format!("telegram: unparseable {method} envelope: {e}"))
        })?;
        env.result.ok_or_else(|| {
            PlatformError::InvalidInput(
                env.description
                    .unwrap_or_else(|| "telegram: envelope not ok".into()),
            )
        })
    }
}

impl PlatformAdapter for TelegramAdapter {
    fn name(&self) -> &str {
        NAME
    }

    fn send(&self, msg: &OutboundMessage) -> Result<MessageRef, PlatformError> {
        let body = send_body(msg)?;
        let sent: TgMessageRef = self.post_json("sendMessage", body)?;
        Ok(sent.to_message_ref())
    }

    fn edit(
        &self,
        target: &MessageRef,
        msg: &OutboundMessage,
    ) -> Result<MessageRef, PlatformError> {
        let body = serde_json::json!({
            "chat_id": chat_id_value(&target.chat),
            "message_id": parse_int_id(&target.message_id)?,
            "text": msg.text,
        });
        let sent: TgMessageRef = self.post_json("editMessageText", body)?;
        Ok(sent.to_message_ref())
    }

    fn delete(&self, target: &MessageRef) -> Result<(), PlatformError> {
        let body = serde_json::json!({
            "chat_id": chat_id_value(&target.chat),
            "message_id": parse_int_id(&target.message_id)?,
        });
        let _: serde_json::Value = self.post_json("deleteMessage", body)?;
        Ok(())
    }

    fn receive(&self, timeout: Duration) -> Result<Vec<InboundMessage>, PlatformError> {
        let secs = timeout.as_secs().to_string();
        let updates: Vec<TgUpdate> = self.get_json("getUpdates", &[("timeout", secs.as_str())])?;
        Ok(inbound_from_updates(&updates))
    }

    fn upload_media(&self, media: &MediaUpload) -> Result<MediaId, PlatformError> {
        // V4: no multipart upload — the filename doubles as the opaque
        // handle; real uploads land with multipart support.
        Ok(MediaId(media.filename.clone()))
    }

    fn download_media(&self, id: &MediaId) -> Result<Vec<u8>, PlatformError> {
        let file: TgGetFile = self.get_json("getFile", &[("file_id", id.0.as_str())])?;
        let Some(path) = file.file_path else {
            return Err(PlatformError::NotFound(format!(
                "telegram: getFile returned no file_path for file_id {}",
                id.0
            )));
        };
        let url = format!(
            "{}/file/bot{}/{}",
            self.base_url.trim_end_matches('/'),
            self.token,
            path
        );
        let resp = self
            .client
            .get(&url)
            .send()
            .map_err(|e| transport_with(e, &self.token))?;
        let status = resp.status().as_u16();
        if !(200..300).contains(&status) {
            let body = resp.text().map_err(|e| transport_with(e, &self.token))?;
            return Err(error_from_response(status, &body));
        }
        Ok(resp
            .bytes()
            .map_err(|e| transport_with(e, &self.token))?
            .to_vec())
    }
}

/// Wire body for `sendMessage`: numeric chat ids go as numbers,
/// `reply_to_message_id` only when a parseable reply anchor is set.
fn send_body(msg: &OutboundMessage) -> Result<serde_json::Value, PlatformError> {
    if !msg.media.is_empty() {
        return Err(PlatformError::InvalidInput(
            "telegram: sendMessage takes text only; media needs multipart (out of scope for v4)"
                .into(),
        ));
    }
    let mut body = serde_json::json!({
        "chat_id": chat_id_value(&msg.chat),
        "text": msg.text,
    });
    if let Some(reply_to) = msg
        .reply
        .reply_to
        .as_ref()
        .and_then(|r| r.message_id.parse::<i64>().ok())
    {
        body["reply_to_message_id"] = serde_json::json!(reply_to);
    }
    Ok(body)
}

fn chat_id_value(chat: &str) -> serde_json::Value {
    match chat.parse::<i64>() {
        Ok(id) => serde_json::json!(id),
        Err(_) => serde_json::json!(chat),
    }
}

fn parse_int_id(id: &str) -> Result<i64, PlatformError> {
    id.parse::<i64>()
        .map_err(|_| PlatformError::InvalidInput(format!("telegram: bad integer id {id:?}")))
}

fn transport_with(e: reqwest::Error, token: &str) -> PlatformError {
    PlatformError::Transport(crate::adapter::scrub_secret(e.to_string(), token))
}

fn error_from_response(status: u16, body: &str) -> PlatformError {
    let env: TgEnvelope<serde_json::Value> = serde_json::from_str(body).unwrap_or_default();
    let desc = env
        .description
        .unwrap_or_else(|| format!("telegram http {status}"));
    match status {
        401 => PlatformError::Auth(desc),
        404 => PlatformError::NotFound(desc),
        429 => {
            let retry = env.parameters.and_then(|p| p.retry_after).unwrap_or(0);
            PlatformError::RateLimited {
                retry_after_secs: retry,
                meta: RateLimitMeta {
                    remaining: None,
                    reset_in_secs: None,
                    backoff: Backoff::Fixed { delay_secs: retry },
                },
            }
        }
        _ => PlatformError::InvalidInput(format!("telegram http {status}: {desc}")),
    }
}

fn inbound_from_updates(updates: &[TgUpdate]) -> Vec<InboundMessage> {
    updates
        .iter()
        .filter_map(|u| u.message.as_ref().map(inbound_from_message))
        .collect()
}

fn inbound_from_message(m: &TgApiMessage) -> InboundMessage {
    let chat = m.chat.id.to_string();
    InboundMessage {
        platform: NAME.into(),
        chat: chat.clone(),
        message_id: m.message_id.to_string(),
        from: m
            .from
            .as_ref()
            .map(|u| u.id.to_string())
            .unwrap_or_default(),
        text: m
            .text
            .clone()
            .or_else(|| m.caption.clone())
            .unwrap_or_default(),
        media: media_of(m),
        reply: m.reply_to_message.as_ref().map(|r| ReplyRef {
            reply_to: Some(MessageRef {
                platform: NAME.into(),
                chat: chat.clone(),
                message_id: r.message_id.to_string(),
            }),
            thread: None,
        }),
    }
}

fn media_of(m: &TgApiMessage) -> Vec<MediaRef> {
    let mut out = Vec::new();
    if let Some(photos) = &m.photo {
        if let Some(last) = photos.last() {
            out.push(MediaRef {
                kind: MediaKind::Image,
                id: last.file_id.clone(),
            });
        }
    }
    for (file, kind) in [
        (m.video.as_ref(), MediaKind::Video),
        (m.audio.as_ref(), MediaKind::Audio),
        (m.voice.as_ref(), MediaKind::Audio),
        (m.document.as_ref(), MediaKind::Document),
    ] {
        if let Some(f) = file {
            out.push(MediaRef {
                kind,
                id: f.file_id.clone(),
            });
        }
    }
    out
}

#[derive(Deserialize)]
struct TgEnvelope<T> {
    #[serde(default)]
    #[allow(dead_code)] // read via serde; envelope ok-ness checked through result/description
    ok: bool,
    // Option<T> is implicitly optional: no #[serde(default)] needed (and it
    // would force `T: Default` in the generated impl).
    result: Option<T>,
    description: Option<String>,
    parameters: Option<TgErrorParams>,
}

impl<T> Default for TgEnvelope<T> {
    fn default() -> Self {
        TgEnvelope {
            ok: false,
            result: None,
            description: None,
            parameters: None,
        }
    }
}

#[derive(Deserialize)]
struct TgErrorParams {
    #[serde(default)]
    retry_after: Option<u64>,
}

#[derive(Deserialize)]
struct TgUpdate {
    #[serde(default)]
    message: Option<TgApiMessage>,
}

#[derive(Deserialize)]
struct TgApiMessage {
    message_id: i64,
    chat: TgChat,
    #[serde(default)]
    from: Option<TgFrom>,
    #[serde(default)]
    text: Option<String>,
    #[serde(default)]
    caption: Option<String>,
    #[serde(default)]
    reply_to_message: Option<Box<TgApiMessage>>,
    #[serde(default)]
    photo: Option<Vec<TgFileLike>>,
    #[serde(default)]
    video: Option<TgFileLike>,
    #[serde(default)]
    audio: Option<TgFileLike>,
    #[serde(default)]
    voice: Option<TgFileLike>,
    #[serde(default)]
    document: Option<TgFileLike>,
}

#[derive(Deserialize)]
struct TgChat {
    id: i64,
}

#[derive(Deserialize)]
struct TgFrom {
    id: i64,
}

#[derive(Deserialize)]
struct TgFileLike {
    file_id: String,
}

#[derive(Deserialize)]
struct TgMessageRef {
    message_id: i64,
    chat: TgChat,
}

impl TgMessageRef {
    fn to_message_ref(&self) -> MessageRef {
        MessageRef {
            platform: NAME.into(),
            chat: self.chat.id.to_string(),
            message_id: self.message_id.to_string(),
        }
    }
}

#[derive(Deserialize)]
struct TgGetFile {
    #[serde(default)]
    file_path: Option<String>,
}

#[cfg(test)]
mod tests {
    /// Parse a status+body pair through the envelope, returning the result
    /// or the typed error (test-only seam over `parse_response`).
    fn parse_envelope<T: DeserializeOwned>(status: u16, body: &str) -> Result<T, PlatformError> {
        let _adapter = TelegramAdapter::new("tok");
        if !(200..300).contains(&status) {
            return Err(error_from_response(status, body));
        }
        let env: TgEnvelope<T> = serde_json::from_str(body)
            .map_err(|e| PlatformError::InvalidInput(format!("unparseable envelope: {e}")))?;
        env.result.ok_or_else(|| {
            PlatformError::InvalidInput(env.description.unwrap_or_else(|| "envelope not ok".into()))
        })
    }

    use super::*;

    const UPDATES_JSON: &str = r#"{
        "ok": true,
        "result": [
            {
                "update_id": 1001,
                "message": {
                    "message_id": 42,
                    "from": { "id": 777000, "is_bot": false, "first_name": "Ada" },
                    "chat": { "id": -1001234567890, "title": "Ops", "type": "supergroup" },
                    "date": 1700000000,
                    "text": "hello from telegram",
                    "reply_to_message": {
                        "message_id": 41,
                        "chat": { "id": -1001234567890, "type": "supergroup" },
                        "date": 1699999900,
                        "text": "earlier"
                    }
                }
            },
            {
                "update_id": 1002,
                "message": {
                    "message_id": 43,
                    "from": { "id": 777000, "is_bot": false, "first_name": "Ada" },
                    "chat": { "id": -1001234567890, "type": "supergroup" },
                    "photo": [
                        { "file_id": "photo-small", "width": 90, "height": 90 },
                        { "file_id": "photo-large", "width": 1280, "height": 1280 }
                    ],
                    "caption": "screenshot"
                }
            },
            {
                "update_id": 1003,
                "edited_message": {
                    "message_id": 44,
                    "chat": { "id": -1001234567890, "type": "supergroup" },
                    "text": "edited, not new"
                }
            }
        ]
    }"#;

    #[test]
    fn constructor_defaults_and_override() {
        let a = TelegramAdapter::new("tok");
        assert_eq!(a.base_url, "https://api.telegram.org");
        assert_eq!(a.token, "tok");
        let b = TelegramAdapter::with_base_url("tok", "http://127.0.0.1:9");
        assert_eq!(b.base_url, "http://127.0.0.1:9");
    }

    #[test]
    fn name_is_telegram() {
        assert_eq!(TelegramAdapter::new("t").name(), "telegram");
    }

    #[test]
    fn parses_real_shaped_get_updates() {
        let updates: Vec<TgUpdate> = parse_envelope(200, UPDATES_JSON).unwrap();
        let msgs: Vec<InboundMessage> = updates
            .iter()
            .filter_map(|u| u.message.as_ref().map(inbound_from_message))
            .collect();
        assert_eq!(msgs.len(), 2); // edited_message-only update skipped

        let m = &msgs[0];
        assert_eq!(m.platform, "telegram");
        assert_eq!(m.chat, "-1001234567890");
        assert_eq!(m.message_id, "42");
        assert_eq!(m.from, "777000");
        assert_eq!(m.text, "hello from telegram");
        let r = m.reply.as_ref().unwrap();
        let reply_to = r.reply_to.as_ref().unwrap();
        assert_eq!(reply_to.message_id, "41");

        let photo = &msgs[1];
        assert_eq!(photo.media.len(), 1);
        assert_eq!(photo.media[0].kind, MediaKind::Image);
        assert_eq!(photo.media[0].id, "photo-large");
        assert_eq!(photo.text, "screenshot");
    }

    #[test]
    fn extracts_message_ref_from_send_envelope() {
        let body = r#"{"ok":true,"result":{"message_id":555,"chat":{"id":-1001234567890,"type":"supergroup"},"date":1700000100,"text":"sent"}}"#;
        let sent: TgMessageRef = parse_envelope(200, body).unwrap();
        let r = sent.to_message_ref();
        assert_eq!(r.platform, "telegram");
        assert_eq!(r.chat, "-1001234567890");
        assert_eq!(r.message_id, "555");
    }

    #[test]
    fn send_body_maps_chat_and_reply() {
        let msg = OutboundMessage {
            chat: "-1001234567890".into(),
            text: "hi".into(),
            media: vec![],
            reply: ReplyRef {
                reply_to: Some(MessageRef {
                    platform: "telegram".into(),
                    chat: "-1001234567890".into(),
                    message_id: "41".into(),
                }),
                thread: None,
            },
        };
        let body = send_body(&msg).unwrap();
        assert_eq!(body["chat_id"], serde_json::json!(-1001234567890i64));
        assert_eq!(body["reply_to_message_id"], 41);
        assert_eq!(body["text"], "hi");
    }

    #[test]
    fn send_with_media_is_rejected() {
        let msg = OutboundMessage {
            chat: "1".into(),
            text: String::new(),
            media: vec![MediaUpload {
                kind: MediaKind::Image,
                data: vec![],
                filename: "x.png".into(),
            }],
            reply: ReplyRef {
                reply_to: None,
                thread: None,
            },
        };
        assert!(send_body(&msg).is_err());
    }

    #[test]
    fn maps_401_404_429() {
        assert!(matches!(
            error_from_response(
                401,
                r#"{"ok":false,"error_code":401,"description":"Unauthorized"}"#
            ),
            PlatformError::Auth(_)
        ));
        assert!(matches!(
            error_from_response(
                404,
                r#"{"ok":false,"error_code":404,"description":"Not Found"}"#
            ),
            PlatformError::NotFound(_)
        ));
        match error_from_response(
            429,
            r#"{"ok":false,"error_code":429,"description":"Too Many Requests","parameters":{"retry_after":5}}"#,
        ) {
            PlatformError::RateLimited {
                retry_after_secs,
                meta,
            } => {
                assert_eq!(retry_after_secs, 5);
                assert_eq!(meta.backoff, Backoff::Fixed { delay_secs: 5 });
            }
            other => panic!("expected RateLimited, got {other:?}"),
        }
    }

    #[test]
    fn non_json_error_body_falls_back_to_status_message() {
        let err = error_from_response(500, "<html>boom</html>");
        assert!(matches!(err, PlatformError::InvalidInput(m) if m.contains("500")));
    }

    #[test]
    fn envelope_not_ok_is_invalid_input() {
        let err = parse_envelope::<serde_json::Value>(
            200,
            r#"{"ok":false,"description":"chat not found"}"#,
        )
        .unwrap_err();
        assert!(matches!(err, PlatformError::InvalidInput(m) if m.contains("chat not found")));
    }
}
