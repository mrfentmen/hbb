//! Matrix Client-Server API r0 adapter.
//!
//! Outbound text rides `PUT /rooms/{roomId}/send/m.room.message/{txnId}`;
//! inbound `/sync` long-poll needs an async runtime, so [`receive`] is a
//! named transport blocker until a websocket-gateway inbound lands. Auth
//! is a bearer access token from `login`; media upload/download is not
//! wired.

use crate::adapter::{
    Backoff, InboundMessage, MediaId, MediaUpload, MessageRef, OutboundMessage, PlatformAdapter,
    PlatformError, RateLimitMeta,
};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

/// Adapter name as registered.
pub const NAME: &str = "matrix";

/// Matrix adapter: blocking Client-Server r0 client bound to one homeserver.
///
/// Unauthenticated until [`MatrixAdapter::login`] stores an access token;
/// outbound text rides `PUT /rooms/{id}/send/m.room.message/{txn}`.
pub struct MatrixAdapter {
    homeserver: String,
    access_token: Option<String>,
    client: reqwest::blocking::Client,
    txn: AtomicU64,
}

impl MatrixAdapter {
    /// Homeserver-only constructor; unauthenticated until `login`.
    pub fn new(homeserver: impl Into<String>) -> Self {
        Self {
            homeserver: homeserver.into(),
            access_token: None,
            client: reqwest::blocking::Client::new(),
            txn: AtomicU64::new(0),
        }
    }

    /// Exchanges user credentials for an access token (r0 `m.login.password`)
    /// and stores it on the adapter for later calls.
    pub fn login(&mut self, user_id: &str, password: &str) -> Result<String, PlatformError> {
        let body = LoginRequest {
            login_type: "m.login.password",
            identifier: LoginIdentifier {
                id_type: "m.id.user",
                user: user_id,
            },
            password,
        };
        let resp: LoginResponse = self.post_json("login", &body)?;
        self.access_token = Some(resp.access_token.clone());
        Ok(resp.access_token)
    }

    fn url(&self, path: &str) -> String {
        format!(
            "{}/_matrix/client/r0/{path}",
            self.homeserver.trim_end_matches('/')
        )
    }

    fn post_json<T: DeserializeOwned>(
        &self,
        path: &str,
        body: &impl Serialize,
    ) -> Result<T, PlatformError> {
        let resp = self
            .client
            .post(self.url(path))
            .header("Content-Type", "application/json")
            .body(serde_json::to_vec(body).map_err(|e| {
                PlatformError::InvalidInput(format!("matrix: serialize {path}: {e}"))
            })?)
            .send()
            .map_err(transport_plain)?;
        let status = resp.status().as_u16();
        let text = resp
            .text()
            .map_err(|e| transport_with(e, self.access_token.as_deref().unwrap_or("")))?;
        if !(200..300).contains(&status) {
            return Err(error_from_response(status, &text));
        }
        serde_json::from_str(&text).map_err(|e| {
            PlatformError::InvalidInput(format!("matrix: unparseable {path} response: {e}"))
        })
    }

    fn put_json<T: DeserializeOwned>(
        &self,
        path: &str,
        body: &impl Serialize,
    ) -> Result<T, PlatformError> {
        let resp = self
            .client
            .put(self.url(path))
            .header("Content-Type", "application/json")
            .body(serde_json::to_vec(body).map_err(|e| {
                PlatformError::InvalidInput(format!("matrix: serialize {path}: {e}"))
            })?)
            .send()
            .map_err(|e| transport_with(e, self.access_token.as_deref().unwrap_or("")))?;
        let status = resp.status().as_u16();
        let text = resp
            .text()
            .map_err(|e| transport_with(e, self.access_token.as_deref().unwrap_or("")))?;
        if !(200..300).contains(&status) {
            return Err(error_from_response(status, &text));
        }
        serde_json::from_str(&text).map_err(|e| {
            PlatformError::InvalidInput(format!("matrix: unparseable {path} response: {e}"))
        })
    }

    fn next_txn(&self) -> String {
        format!("hbb-{}", self.txn.fetch_add(1, Ordering::Relaxed))
    }
}

/// Parse a Matrix HTTP response into `T`, mapping the error envelope.
fn parse_response<T: DeserializeOwned>(
    resp: reqwest::blocking::Response,
) -> Result<T, PlatformError> {
    let status = resp.status().as_u16();
    let body = resp.text().map_err(transport_plain)?;
    if !(200..300).contains(&status) {
        return Err(error_from_response(status, &body));
    }
    serde_json::from_str(&body)
        .map_err(|e| PlatformError::InvalidInput(format!("matrix: unparseable response: {e}")))
}

/// /sync response: the joined-rooms timeline slice we consume.
#[derive(Debug, Deserialize)]
struct MatrixSyncResponse {
    #[serde(default)]
    rooms: MatrixRooms,
}

#[derive(Debug, Deserialize, Default)]
struct MatrixRooms {
    #[serde(default, rename = "join")]
    join: std::collections::HashMap<String, MatrixJoinedRoom>,
}

#[derive(Debug, Deserialize)]
struct MatrixJoinedRoom {
    #[serde(default)]
    timeline: MatrixTimeline,
}

#[derive(Debug, Deserialize, Default)]
struct MatrixTimeline {
    #[serde(default)]
    events: Vec<MatrixTimelineEvent>,
}

/// One timeline event: only `m.room.message` events map to inbound
/// messages.
#[derive(Debug, Deserialize)]
struct MatrixTimelineEvent {
    #[serde(rename = "type", default)]
    event_type: String,
    #[serde(default)]
    event_id: String,
    #[serde(default)]
    sender: String,
    #[serde(default)]
    content: serde_json::Value,
}

impl MatrixTimelineEvent {
    fn to_inbound(&self, room_id: &str) -> InboundMessage {
        InboundMessage {
            platform: NAME.into(),
            chat: room_id.to_string(),
            message_id: self.event_id.clone(),
            from: self.sender.clone(),
            text: self
                .content
                .get("body")
                .and_then(|b| b.as_str())
                .unwrap_or_default()
                .to_string(),
            media: Vec::new(),
            reply: None,
        }
    }
}

/// /upload response: the mxc:// uri of the stored content.
#[derive(Debug, Deserialize)]
struct MatrixUploadResponse {
    content_uri: String,
}

fn transport_plain(e: reqwest::Error) -> PlatformError {
    PlatformError::Transport(e.to_string())
}

fn transport_with(e: reqwest::Error, token: &str) -> PlatformError {
    PlatformError::Transport(crate::adapter::scrub_secret(e.to_string(), token))
}

impl PlatformAdapter for MatrixAdapter {
    fn name(&self) -> &str {
        NAME
    }

    fn send(&self, msg: &OutboundMessage) -> Result<MessageRef, PlatformError> {
        if !msg.media.is_empty() {
            return Err(PlatformError::InvalidInput(
                "matrix: send takes text only; media needs multipart (not wired)".into(),
            ));
        }
        let event: SendResponse = self.put_json(
            &format!("rooms/{}/send/m.room.message/{}", msg.chat, self.next_txn()),
            &TextMessageEvent {
                msgtype: "m.text",
                body: msg.text.clone(),
                new_content: None,
                relates_to: None,
            },
        )?;
        Ok(MessageRef {
            platform: NAME.into(),
            chat: msg.chat.clone(),
            message_id: event.event_id,
        })
    }

    fn edit(
        &self,
        target: &MessageRef,
        msg: &OutboundMessage,
    ) -> Result<MessageRef, PlatformError> {
        let txn = self.next_txn();
        let event: SendResponse = self.put_json(
            &format!("rooms/{}/send/m.room.message/{}", target.chat, txn),
            &TextMessageEvent {
                msgtype: "m.text",
                body: format!("* {}", msg.text),
                new_content: Some(Box::new(TextMessageEvent {
                    msgtype: "m.text",
                    body: msg.text.clone(),
                    new_content: None,
                    relates_to: None,
                })),
                relates_to: Some(ReplaceRef {
                    rel_type: "m.replace",
                    event_id: target.message_id.clone(),
                }),
            },
        )?;
        Ok(MessageRef {
            platform: NAME.into(),
            chat: target.chat.clone(),
            message_id: event.event_id,
        })
    }

    fn delete(&self, target: &MessageRef) -> Result<(), PlatformError> {
        let path = format!(
            "rooms/{}/redact/{}/{}",
            target.chat,
            target.message_id,
            self.next_txn()
        );
        let _: SendResponse = self.put_json(
            &path,
            &RedactRequest {
                reason: "deleted by hbb".into(),
            },
        )?;
        Ok(())
    }

    fn receive(&self, timeout: Duration) -> Result<Vec<InboundMessage>, PlatformError> {
        // Blocking long-poll: /sync holds the HTTP request open for
        // `timeout` server-side; no async runtime needed for one poll.
        let token = self
            .access_token
            .as_ref()
            .ok_or_else(|| PlatformError::Auth("matrix: not logged in".into()))?;
        let ms = timeout.as_millis();
        let resp = self
            .client
            .get(self.url("/_matrix/client/r0/sync"))
            .query(&[("timeout", ms.to_string())])
            .timeout(timeout + Duration::from_secs(5))
            .header("Authorization", format!("Bearer {token}"))
            .send()
            .map_err(|e| transport_with(e, self.access_token.as_deref().unwrap_or("")))?;
        let sync: MatrixSyncResponse = parse_response(resp)?;
        let mut inbound = Vec::new();
        for (room_id, room) in sync.rooms.join {
            for event in room.timeline.events {
                if event.event_type == "m.room.message" {
                    inbound.push(event.to_inbound(&room_id));
                }
            }
        }
        Ok(inbound)
    }

    fn upload_media(&self, media: &MediaUpload) -> Result<MediaId, PlatformError> {
        // Matrix media upload is targetless: content lands on the
        // homeserver and returns an mxc:// uri; it is attached to messages
        // at send time.
        let token = self
            .access_token
            .as_ref()
            .ok_or_else(|| PlatformError::Auth("matrix: not logged in".into()))?;
        let content_type = match media.kind {
            crate::adapter::MediaKind::Image => "image/png",
            crate::adapter::MediaKind::Audio => "audio/ogg",
            crate::adapter::MediaKind::Video => "video/mp4",
            crate::adapter::MediaKind::Document => "application/octet-stream",
        };
        let resp = self
            .client
            .post(self.url("/_matrix/client/r0/upload"))
            .query(&[("filename", media.filename.as_str())])
            .header("Authorization", format!("Bearer {token}"))
            .header("Content-Type", content_type)
            .body(media.data.clone())
            .send()
            .map_err(|e| transport_with(e, self.access_token.as_deref().unwrap_or("")))?;
        let uploaded: MatrixUploadResponse = parse_response(resp)?;
        Ok(MediaId(uploaded.content_uri))
    }

    fn download_media(&self, id: &MediaId) -> Result<Vec<u8>, PlatformError> {
        let token = self
            .access_token
            .as_ref()
            .ok_or_else(|| PlatformError::Auth("matrix: not logged in".into()))?;
        // MediaId carries the mxc:// uri from upload or an event's media.
        let (server, media) =
            id.0.strip_prefix("mxc://")
                .and_then(|rest| rest.split_once('/'))
                .ok_or_else(|| PlatformError::InvalidInput("matrix: not an mxc:// uri".into()))?;
        let resp = self
            .client
            .get(self.url(&format!(
                "/_matrix/client/r0/media/download/{server}/{media}"
            )))
            .header("Authorization", format!("Bearer {token}"))
            .send()
            .map_err(|e| transport_with(e, self.access_token.as_deref().unwrap_or("")))?;
        let status = resp.status().as_u16();
        if !(200..300).contains(&status) {
            let body = resp.text().map_err(transport_plain)?;
            return Err(error_from_response(status, &body));
        }
        resp.bytes()
            .map(|b| b.to_vec())
            .map_err(|e| transport_with(e, self.access_token.as_deref().unwrap_or("")))
    }
}

/// Matrix standard error envelope: `{errcode, error}` plus the optional
/// `retry_after_ms` that accompanies `M_LIMIT_EXCEEDED`.
#[derive(Deserialize, Default)]
struct MxError {
    #[serde(default)]
    errcode: Option<String>,
    #[serde(default)]
    error: Option<String>,
    #[serde(default)]
    retry_after_ms: Option<u64>,
}

fn error_from_response(status: u16, body: &str) -> PlatformError {
    let env: MxError = serde_json::from_str(body).unwrap_or_default();
    let desc = env.error.unwrap_or_else(|| format!("matrix http {status}"));
    let limited = status == 429 || env.errcode.as_deref() == Some("M_LIMIT_EXCEEDED");
    match status {
        401 | 403 => PlatformError::Auth(desc),
        404 => PlatformError::NotFound(desc),
        _ if limited => PlatformError::RateLimited {
            retry_after_secs: env.retry_after_ms.unwrap_or(0).div_ceil(1000),
            meta: RateLimitMeta {
                remaining: None,
                reset_in_secs: None,
                backoff: Backoff::Fixed {
                    delay_secs: env.retry_after_ms.unwrap_or(0) / 1000,
                },
            },
        },
        _ => PlatformError::InvalidInput(format!("matrix http {status}: {desc}")),
    }
}

/// Wire shape for the `m.login.password` request body.
#[derive(Serialize)]
struct LoginRequest<'a> {
    #[serde(rename = "type")]
    login_type: &'a str,
    identifier: LoginIdentifier<'a>,
    password: &'a str,
}

/// `m.id.user` identifier: login by full user ID.
#[derive(Serialize)]
struct LoginIdentifier<'a> {
    #[serde(rename = "type")]
    id_type: &'a str,
    user: &'a str,
}

/// `m.room.message` content: plain text, or an edit carrying
/// `m.new_content` plus an `m.replace` relation to the original event.
#[derive(Serialize)]
struct TextMessageEvent {
    msgtype: &'static str,
    body: String,
    #[serde(rename = "m.new_content", skip_serializing_if = "Option::is_none")]
    new_content: Option<Box<TextMessageEvent>>,
    #[serde(rename = "m.relates_to", skip_serializing_if = "Option::is_none")]
    relates_to: Option<ReplaceRef>,
}

/// `m.replace` relation pointing at the event an edit replaces.
#[derive(Serialize)]
struct ReplaceRef {
    rel_type: &'static str,
    event_id: String,
}

/// Redaction request body.
#[derive(Serialize)]
struct RedactRequest {
    reason: String,
}

/// Response to `PUT .../send/...`, `PUT .../redact/...`: the allocated event id.
#[derive(Debug, Clone, Deserialize)]
struct LoginResponse {
    #[allow(dead_code)] // wire-shape fidelity: upstream returns user_id with the token
    user_id: String,
    access_token: String,
}

#[derive(Deserialize)]
struct SendResponse {
    event_id: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOGIN_JSON: &str = r#"{"user_id":"@ada:example.org","access_token":"syt_ada_1"}"#;
    const SEND_JSON: &str = r#"{"event_id":"$ev1:example.org"}"#;

    #[test]
    fn parses_login_response() {
        let r: LoginResponse = serde_json::from_str(LOGIN_JSON).unwrap();
        assert_eq!(r.user_id, "@ada:example.org");
        assert_eq!(r.access_token, "syt_ada_1");
    }

    #[test]
    fn parses_send_response() {
        let r: SendResponse = serde_json::from_str(SEND_JSON).unwrap();
        assert_eq!(r.event_id, "$ev1:example.org");
    }

    #[test]
    fn maps_401_403_to_auth() {
        assert!(matches!(
            error_from_response(
                401,
                r#"{"errcode":"M_UNKNOWN_TOKEN","error":"Invalid token"}"#
            ),
            PlatformError::Auth(_)
        ));
        assert!(matches!(
            error_from_response(403, r#"{"errcode":"M_FORBIDDEN","error":"Forbidden"}"#),
            PlatformError::Auth(_)
        ));
    }

    #[test]
    fn maps_404_to_not_found() {
        let err = error_from_response(404, r#"{"errcode":"M_NOT_FOUND","error":"Room not found"}"#);
        assert!(matches!(err, PlatformError::NotFound(_)));
    }

    #[test]
    fn maps_limit_exceeded_to_rate_limited() {
        let err = error_from_response(
            429,
            r#"{"errcode":"M_LIMIT_EXCEEDED","error":"Too many requests","retry_after_ms":2000}"#,
        );
        match err {
            PlatformError::RateLimited {
                retry_after_secs,
                meta,
            } => {
                assert_eq!(retry_after_secs, 2);
                assert_eq!(meta.backoff, Backoff::Fixed { delay_secs: 2 });
            }
            other => panic!("expected RateLimited, got {other:?}"),
        }
    }

    #[test]
    fn maps_unknown_error_to_invalid_input() {
        let err = error_from_response(500, r#"{"errcode":"M_UNKNOWN","error":"boom"}"#);
        assert!(matches!(err, PlatformError::InvalidInput(_)));
    }

    #[test]
    fn txn_counter_increments() {
        let a = MatrixAdapter::new("https://matrix.example.org");
        let first = a.next_txn();
        let second = a.next_txn();
        assert_ne!(first, second);
    }
}
