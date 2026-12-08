//! Telegram Bot API adapter (`vibe.md` V4).
//!
//! Maps the [`PlatformAdapter`] contract onto `https://api.telegram.org`
//! over a blocking reqwest client: `getMe`, outbound text via
//! `sendMessage`, multipart media via `sendPhoto`/`sendAudio`/`sendVideo`/
//! `sendDocument`, inbound via long-poll `getUpdates` or webhook parsing,
//! media download via `getFile` + `/file/bot<token>/<path>`.
//!
//! V4 scope cuts: `receive` passes no getUpdates `offset`, so unconfirmed
//! updates re-deliver until a caller tracks `update_id`; `upload_media`
//! has no standalone Bot API method and returns a typed error (attach media
//! to `send` instead).

use crate::adapter::{
    Backoff, InboundMessage, MediaId, MediaKind, MediaRef, MediaUpload, MessageRef,
    OutboundMessage, PlatformAdapter, PlatformError, RateLimitMeta, ReplyRef,
};
use serde::de::DeserializeOwned;
use serde::Deserialize;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

/// Adapter name as registered.
pub const NAME: &str = "telegram";

/// Telegram adapter: blocking Bot API client ([`PlatformAdapter`]).
/// Bot identity returned by `getMe`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct BotIdentity {
    pub id: i64,
    pub is_bot: bool,
    pub first_name: String,
    #[serde(default)]
    pub username: Option<String>,
}

/// Bounded retry policy for Telegram 429 responses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RetryPolicy {
    pub max_attempts: u32,
    pub max_delay_secs: u64,
}

impl Default for RetryPolicy {
    fn default() -> Self {
        Self {
            max_attempts: 2,
            max_delay_secs: 5,
        }
    }
}

/// Telegram adapter: blocking Bot API client ([`PlatformAdapter`]).
pub struct TelegramAdapter {
    token: String,
    base_url: String,
    client: reqwest::blocking::Client,
    retry: RetryPolicy,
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
            retry: RetryPolicy::default(),
        }
    }

    /// Override the bounded 429 retry policy.
    pub fn with_retry_policy(mut self, retry: RetryPolicy) -> Self {
        self.retry = retry;
        self
    }

    /// Real Bot API authentication: calls `getMe` with the token in the URL.
    pub fn get_me(&self) -> Result<BotIdentity, PlatformError> {
        self.get_json("getMe", &[])
    }

    fn with_retry<T>(
        &self,
        mut call: impl FnMut() -> Result<T, PlatformError>,
    ) -> Result<T, PlatformError> {
        let attempts = self.retry.max_attempts.max(1);
        let mut attempt = 0;
        loop {
            attempt += 1;
            match call() {
                Err(PlatformError::RateLimited {
                    retry_after_secs, ..
                }) if attempt < attempts => {
                    let delay = retry_after_secs.min(self.retry.max_delay_secs);
                    if delay > 0 {
                        std::thread::sleep(Duration::from_secs(delay));
                    }
                }
                result => return result,
            }
        }
    }

    fn post_multipart<T: DeserializeOwned>(
        &self,
        method: &str,
        request: MultipartRequest,
    ) -> Result<T, PlatformError> {
        let content_type = request.content_type;
        let body = request.body;
        self.with_retry(|| {
            let resp = self
                .client
                .post(self.url(method))
                .header("Content-Type", content_type.as_str())
                .body(body.clone())
                .send()
                .map_err(|e| transport_with(e, &self.token))?;
            self.parse_response(method, resp)
        })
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
        self.with_retry(|| {
            let resp = self
                .client
                .post(self.url(method))
                .header("Content-Type", "application/json")
                .body(payload.clone())
                .send()
                .map_err(|e| transport_with(e, &self.token))?;
            self.parse_response(method, resp)
        })
    }

    fn get_json<T: DeserializeOwned>(
        &self,
        method: &str,
        query: &[(&str, &str)],
    ) -> Result<T, PlatformError> {
        self.with_retry(|| {
            let resp = self
                .client
                .get(self.url(method))
                .query(query)
                .send()
                .map_err(|e| transport_with(e, &self.token))?;
            self.parse_response(method, resp)
        })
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
        if msg.media.is_empty() {
            let body = send_body(msg)?;
            let sent: TgMessageRef = self.post_json("sendMessage", body)?;
            return Ok(sent.to_message_ref());
        }
        let (method, request) = multipart_request(msg)?;
        let sent: TgMessageRef = self.post_multipart(method, request)?;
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

    fn upload_media(&self, _media: &MediaUpload) -> Result<MediaId, PlatformError> {
        // Bot API has no standalone upload method: files are attached to a
        // chat by sendPhoto/sendAudio/sendVideo/sendDocument.
        Err(PlatformError::InvalidInput(
            "telegram: no standalone media upload; attach media to send()".into(),
        ))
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

/// Multipart request body for one media send.
struct MultipartRequest {
    content_type: String,
    body: Vec<u8>,
}

fn multipart_request(
    msg: &OutboundMessage,
) -> Result<(&'static str, MultipartRequest), PlatformError> {
    if msg.media.len() != 1 {
        return Err(PlatformError::InvalidInput(format!(
            "telegram: send takes exactly one media item, got {}",
            msg.media.len()
        )));
    }
    let media = &msg.media[0];
    let (method, field) = match media.kind {
        MediaKind::Image => ("sendPhoto", "photo"),
        MediaKind::Audio => ("sendAudio", "audio"),
        MediaKind::Video => ("sendVideo", "video"),
        MediaKind::Document => ("sendDocument", "document"),
    };
    let boundary = unique_boundary();
    let mut body = Vec::new();
    add_text_part(&mut body, &boundary, "chat_id", &msg.chat);
    if !msg.text.is_empty() {
        add_text_part(&mut body, &boundary, "caption", &msg.text);
    }
    if let Some(reply_to) = msg
        .reply
        .reply_to
        .as_ref()
        .and_then(|r| r.message_id.parse::<i64>().ok())
    {
        add_text_part(
            &mut body,
            &boundary,
            "reply_to_message_id",
            &reply_to.to_string(),
        );
    }
    add_file_part(&mut body, &boundary, field, &media.filename, &media.data);
    body.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());
    Ok((
        method,
        MultipartRequest {
            content_type: format!("multipart/form-data; boundary={boundary}"),
            body,
        },
    ))
}

fn unique_boundary() -> String {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    format!(
        "hbb-telegram-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    )
}

fn add_text_part(body: &mut Vec<u8>, boundary: &str, name: &str, value: &str) {
    body.extend_from_slice(
        format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n")
            .as_bytes(),
    );
    body.extend_from_slice(value.as_bytes());
    body.extend_from_slice(b"\r\n");
}

fn add_file_part(body: &mut Vec<u8>, boundary: &str, field: &str, filename: &str, data: &[u8]) {
    let filename = filename.replace(['"', '\r', '\n'], "_");
    body.extend_from_slice(
        format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"{field}\"; filename=\"{filename}\"\r\nContent-Type: application/octet-stream\r\n\r\n"
        )
        .as_bytes(),
    );
    body.extend_from_slice(data);
    body.extend_from_slice(b"\r\n");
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
        400 | 409 | 422 => PlatformError::InvalidInput(format!("telegram http {status}: {desc}")),
        401 | 403 => PlatformError::Auth(desc),
        404 => PlatformError::NotFound(desc),
        500..=599 => PlatformError::Transport(format!("telegram http {status}: {desc}")),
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

/// Parse one Telegram webhook update body; non-message updates are `None`.
pub fn parse_webhook_update(body: &str) -> Result<Option<InboundMessage>, PlatformError> {
    let update: TgUpdate = serde_json::from_str(body)
        .map_err(|e| PlatformError::InvalidInput(format!("telegram: bad webhook update: {e}")))?;
    Ok(update_message(&update).map(inbound_from_message))
}

fn update_message(update: &TgUpdate) -> Option<&TgApiMessage> {
    update.message.as_ref().or(update.channel_post.as_ref())
}

fn inbound_from_updates(updates: &[TgUpdate]) -> Vec<InboundMessage> {
    updates
        .iter()
        .filter_map(|u| update_message(u).map(inbound_from_message))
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
        (m.animation.as_ref(), MediaKind::Video),
        (m.video_note.as_ref(), MediaKind::Video),
        (m.audio.as_ref(), MediaKind::Audio),
        (m.voice.as_ref(), MediaKind::Audio),
        (m.document.as_ref(), MediaKind::Document),
        (m.sticker.as_ref(), MediaKind::Image),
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
    #[serde(default)]
    channel_post: Option<TgApiMessage>,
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
    #[serde(default)]
    animation: Option<TgFileLike>,
    #[serde(default)]
    video_note: Option<TgFileLike>,
    #[serde(default)]
    sticker: Option<TgFileLike>,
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
    fn multipart_request_maps_photo_and_caption() {
        let msg = OutboundMessage {
            chat: "42".into(),
            text: "hello".into(),
            media: vec![MediaUpload {
                kind: MediaKind::Image,
                data: b"png".to_vec(),
                filename: "x.png".into(),
            }],
            reply: ReplyRef {
                reply_to: None,
                thread: None,
            },
        };
        let (method, request) = multipart_request(&msg).unwrap();
        assert_eq!(method, "sendPhoto");
        let body = String::from_utf8(request.body).unwrap();
        assert!(body.contains("name=\"chat_id\""));
        assert!(body.contains("name=\"caption\""));
        assert!(body.contains("name=\"photo\"; filename=\"x.png\""));
    }

    #[test]
    fn multipart_request_rejects_multiple_media() {
        let media = |filename: &str| MediaUpload {
            kind: MediaKind::Image,
            data: vec![],
            filename: filename.into(),
        };
        let msg = OutboundMessage {
            chat: "1".into(),
            text: String::new(),
            media: vec![media("a.png"), media("b.png")],
            reply: ReplyRef {
                reply_to: None,
                thread: None,
            },
        };
        assert!(matches!(
            multipart_request(&msg),
            Err(PlatformError::InvalidInput(_))
        ));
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
        assert!(matches!(err, PlatformError::Transport(m) if m.contains("500")));
    }

    #[test]
    fn maps_403_and_500_to_typed_errors() {
        assert!(matches!(
            error_from_response(403, r#"{"ok":false,"description":"Forbidden"}"#),
            PlatformError::Auth(_)
        ));
        assert!(matches!(
            error_from_response(500, r#"{"ok":false,"description":"boom"}"#),
            PlatformError::Transport(_)
        ));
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

// PARITY: plugins/platforms/telegram/telegram_dm_topic_send.py @ a6d60ed.
// A dead private-chat topic falls back to the chat root without its anchor;
// it is never retried as direct_messages_topic_id, which Bot API ignores.
pub mod telegram_dm_topic_send {
    use serde_json::Value;

    const CREATED_FOR_SEND: &str = "telegram_dm_topic_created_for_send";

    /// Whether chat_id is a positive numeric private chat id.
    pub fn private_chat(chat_id: &str) -> bool {
        matches!(chat_id.trim().parse::<i128>(), Ok(id) if id > 0)
    }

    /// Whether the error means this chat's topic can no longer take messages.
    /// A parse, permission or flood error says nothing about the topic.
    pub fn topic_gone(chat_id: &str, error: &str) -> bool {
        let markers: &[&str] = if private_chat(chat_id) {
            &[
                "thread not found",
                "topic_deleted",
                "topic not found",
                "direct_messages_topic",
            ]
        } else {
            &["thread not found"]
        };
        let error = error.to_lowercase();
        markers.iter().any(|marker| error.contains(*marker))
    }

    /// A dead private topic may reach the chat root, unless the send targets
    /// a named topic: that fails closed so the router recreates the topic.
    pub fn dead_topic_may_reroute(chat_id: &str, metadata: Option<&Value>) -> bool {
        private_chat(chat_id)
            && !metadata
                .and_then(|m| m.get(CREATED_FOR_SEND))
                .is_some_and(json_truthy)
    }

    /// Python truthiness for a metadata value.
    fn json_truthy(value: &Value) -> bool {
        match value {
            Value::Null => false,
            Value::Bool(flag) => *flag,
            Value::Number(number) => number.as_f64() != Some(0.0),
            Value::String(text) => !text.is_empty(),
            Value::Array(items) => !items.is_empty(),
            Value::Object(fields) => !fields.is_empty(),
        }
    }

    /// Retry kwargs with both dead topic routes removed. A private chat also
    /// drops the reply anchor, which points into the dead topic.
    pub fn dead_topic_retry_kwargs(kwargs: &[(String, Value)]) -> Vec<(String, Value)> {
        let private = kwargs
            .iter()
            .find(|(key, _)| key.as_str() == "chat_id")
            .is_some_and(|(_, value)| match value {
                Value::String(chat_id) => private_chat(chat_id),
                other => private_chat(&other.to_string()),
            });

        kwargs
            .iter()
            .filter(|(key, _)| match key.as_str() {
                "message_thread_id" | "direct_messages_topic_id" => false,
                "reply_to_message_id" if private => false,
                _ => true,
            })
            .cloned()
            .collect()
    }
}

// PARITY: `plugins/platforms/telegram/telegram_ids.py` @ a6d60ed (62 LOC).
// Chat-identifier helpers at the send boundary: a bare `int(chat_id)` crashes
// on the `@username` form the Bot API also accepts. Divergence: numeric ids
// are i64 (Telegram's id width); Python's arbitrary-precision int outside that
// range stays a string here. Digits are ASCII, as Telegram ids/topics are.
pub mod telegram_ids {
    use std::fmt::Display;

    /// Upstream `int | str` chat id: numeric ids stay numbers, everything else
    /// (e.g. `@username`) stays a stripped string.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub enum ChatId {
        Int(i64),
        Text(String),
    }

    /// Upstream `normalize_telegram_chat_id`: `str(chat_id).strip()`, then
    /// `int(...)` when it parses, else the stripped string. Never raises.
    pub fn normalize_telegram_chat_id<V: Display>(chat_id: V) -> ChatId {
        let text = chat_id.to_string();
        let trimmed = text.trim();
        match trimmed.parse::<i64>() {
            Ok(id) => ChatId::Int(id),
            Err(_) => ChatId::Text(trimmed.to_string()),
        }
    }

    /// Upstream `looks_like_telegram_username`: `@` + 4..=32 ASCII
    /// letters/digits/underscores over the stripped value; 4-char legacy
    /// handles are tolerated.
    pub fn looks_like_telegram_username<V: Display>(chat_id: V) -> bool {
        let text = chat_id.to_string();
        match text.trim().strip_prefix('@') {
            Some(name) => {
                (4..=32).contains(&name.len())
                    && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
            }
            None => false,
        }
    }

    /// Upstream `parse_telegram_username_target`: the stripped value when it
    /// is an `@username`, else `None`.
    pub fn parse_telegram_username_target<V: Display>(target_ref: V) -> Option<String> {
        let text = target_ref.to_string();
        let trimmed = text.trim();
        if looks_like_telegram_username(trimmed) {
            Some(trimmed.to_string())
        } else {
            None
        }
    }

    /// Upstream `parse_send_target`: `(chat_id, thread_id)` for
    /// `<chat_id>[:<topic_id>]` or `<chat_id>:<named private-DM topic>`, an
    /// `@username` for public channels/groups, else `None` (core's generic
    /// rules decide). Usernames are never force-int'd.
    pub fn parse_send_target<V: Display>(target_ref: V) -> Option<(String, Option<String>)> {
        let text = target_ref.to_string();
        let trimmed = text.trim();
        if let Some(parsed) = parse_numeric_target(trimmed) {
            return Some(parsed);
        }
        if let Some(parsed) = parse_named_dm_topic(trimmed) {
            return Some(parsed);
        }
        if looks_like_telegram_username(trimmed) {
            Some((trimmed.to_string(), None))
        } else {
            None
        }
    }

    /// `^\s*(-?\d+)(?::(\d+))?\s*$` on an already-stripped value.
    fn parse_numeric_target(text: &str) -> Option<(String, Option<String>)> {
        let digits = text.strip_prefix('-').unwrap_or(text);
        let chat_len = digits.bytes().take_while(|b| b.is_ascii_digit()).count();
        if chat_len == 0 {
            return None;
        }
        let chat_end = usize::from(text.starts_with('-')) + chat_len;
        let chat = &text[..chat_end];
        let remainder = &text[chat_end..];
        if remainder.is_empty() {
            return Some((chat.to_string(), None));
        }
        let topic = remainder.strip_prefix(':')?;
        if topic.is_empty() || !topic.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        Some((chat.to_string(), Some(topic.to_string())))
    }

    /// `^\s*(\d+):([^:\s][^:]*?)\s*$` on an already-stripped value. Only
    /// positive chat ids are private DMs; groups keep numeric topics.
    fn parse_named_dm_topic(text: &str) -> Option<(String, Option<String>)> {
        let chat_end = text.bytes().take_while(|b| b.is_ascii_digit()).count();
        if chat_end == 0 || chat_end == text.len() || text.as_bytes()[chat_end] != b':' {
            return None;
        }
        let name = &text[chat_end + 1..];
        let first = name.chars().next()?;
        if first == ':' || first.is_whitespace() || name.contains(':') {
            return None;
        }
        Some((text[..chat_end].to_string(), Some(name.to_string())))
    }

    /// Upstream `parse_telegram_message_id`: a positive integer message id,
    /// else `None`. Synthetic JSON wake ids are opaque, never reply anchors.
    /// Upstream `None` is the caller's `Option`; `""` has the same result.
    pub fn parse_telegram_message_id<V: Display>(value: V) -> Option<i64> {
        let text = value.to_string();
        let text = text.trim();
        if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        text.parse::<i64>().ok().filter(|&id| id > 0)
    }
}
