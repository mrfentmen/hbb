//! Slack Web API adapter (vibe.md V6, tasks 61–68 REST surface).
//!
//! Real Slack Web API client over the [`PlatformAdapter`] contract:
//! bot-token auth (`Authorization: Bearer <token>`), send (with thread
//! replies), edit, delete, media download via `url_private`, and Slack's
//! `v0=` request-signature verification for the Events API webhook.
//!
//! Blocked, named honestly (tasks 64/65): pure REST cannot long-poll —
//! inbound needs the Events API behind a public webhook endpoint with
//! signature verification, and file upload is the multipart
//! `files.getUploadURLExternal` flow. Both return
//! [`PlatformError::Transport`] naming the blocker. No fake inbound path.
//! Event *parsing* ([`parse_event`]) is real and exercised by tests, so
//! the webhook receiver can reuse it once the endpoint exists.

use crate::adapter::{
    Backoff, InboundMessage, MediaId, MediaKind, MediaRef, MediaUpload, MessageRef,
    OutboundMessage, PlatformAdapter, PlatformError, RateLimitMeta, ReplyRef, ThreadRef,
};
use crate::security::constant_time_eq;
use serde::de::DeserializeOwned;
use serde::Deserialize;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Adapter name as registered.
pub const NAME: &str = "slack";

/// Replay window Slack prescribes for signature timestamps (seconds).
const SIGNATURE_MAX_AGE_SECS: i64 = 300;

/// Slack adapter: blocking Web API client ([`PlatformAdapter`]).
pub struct SlackAdapter {
    token: String,
    base_url: String,
    signing_secret: Option<String>,
    client: reqwest::blocking::Client,
}

impl SlackAdapter {
    /// Token-only constructor against the public Web API host.
    pub fn new(token: impl Into<String>) -> Self {
        Self::with_base_url(token, "https://slack.com/api")
    }

    /// Build with an explicit base URL (tests point this at a local server).
    pub fn with_base_url(token: impl Into<String>, base_url: impl Into<String>) -> Self {
        Self {
            token: token.into(),
            base_url: base_url.into(),
            signing_secret: None,
            client: reqwest::blocking::Client::new(),
        }
    }

    /// Attach the app's signing secret for [`Self::verify_signature`].
    pub fn with_signing_secret(mut self, secret: impl Into<String>) -> Self {
        self.signing_secret = Some(secret.into());
        self
    }

    fn url(&self, method: &str) -> String {
        format!("{}/{}", self.base_url.trim_end_matches('/'), method)
    }

    fn authed(&self, req: reqwest::blocking::RequestBuilder) -> reqwest::blocking::RequestBuilder {
        req.header("Authorization", format!("Bearer {}", self.token))
    }

    fn post_json<T: DeserializeOwned>(&self, method: &str, body: &str) -> Result<T, PlatformError> {
        let resp = self
            .authed(self.client.post(self.url(method)))
            .header("Content-Type", "application/json")
            .body(body.to_string())
            .send()
            .map_err(|e| transport_with(e, &self.token))?;
        parse_response(method, resp)
    }

    /// Verify a Slack request signature (v0 scheme) over the raw body.
    ///
    /// `signature` is the `X-Slack-Signature` header, `timestamp` the
    /// `X-Slack-Request-Timestamp` header. Rejects timestamps older than
    /// [`SIGNATURE_MAX_AGE_SECS`] as replays.
    pub fn verify_signature(
        &self,
        timestamp: &str,
        body: &str,
        signature: &str,
    ) -> Result<(), PlatformError> {
        let secret = self
            .signing_secret
            .as_deref()
            .ok_or_else(|| PlatformError::Auth("slack: no signing secret configured".into()))?;
        let ts: i64 = timestamp.parse().map_err(|_| {
            PlatformError::Auth(format!(
                "slack: unparseable signature timestamp {timestamp:?}"
            ))
        })?;
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|e| PlatformError::Transport(format!("slack: clock before epoch: {e}")))?
            .as_secs() as i64;
        if now.saturating_sub(ts) > SIGNATURE_MAX_AGE_SECS {
            return Err(PlatformError::Auth(
                "slack: stale timestamp; replay rejected".into(),
            ));
        }
        let base = format!("v0:{timestamp}:{body}");
        let expected = format!(
            "v0={}",
            to_hex(&hmac_sha256(secret.as_bytes(), base.as_bytes()))
        );
        if !constant_time_eq(expected.as_bytes(), signature.as_bytes()) {
            return Err(PlatformError::Auth("signature mismatch".into()));
        }
        Ok(())
    }
}

impl PlatformAdapter for SlackAdapter {
    fn name(&self) -> &str {
        NAME
    }

    fn send(&self, msg: &OutboundMessage) -> Result<MessageRef, PlatformError> {
        let body = send_body(msg)?;
        let sent: SlackSentMessage = self.post_json("chat.postMessage", &body.to_string())?;
        Ok(sent.to_message_ref(&msg.chat))
    }

    fn edit(
        &self,
        target: &MessageRef,
        msg: &OutboundMessage,
    ) -> Result<MessageRef, PlatformError> {
        let body = serde_json::json!({
            "channel": target.chat,
            "ts": target.message_id,
            "text": msg.text,
        });
        let sent: SlackSentMessage = self.post_json("chat.update", &body.to_string())?;
        Ok(sent.to_message_ref(&target.chat))
    }

    fn delete(&self, target: &MessageRef) -> Result<(), PlatformError> {
        let body = serde_json::json!({
            "channel": target.chat,
            "ts": target.message_id,
        });
        let _: SlackSentMessage = self.post_json("chat.deleteMessage", &body.to_string())?;
        Ok(())
    }

    fn receive(&self, _timeout: Duration) -> Result<Vec<InboundMessage>, PlatformError> {
        // Named blocker: Slack inbound is Events API behind a public
        // webhook endpoint; `parse_event` is the seam for that receiver.
        Err(PlatformError::Transport(
            "slack: events api requires a public webhook endpoint; see signature verification in crate::security".into(),
        ))
    }

    fn upload_media(&self, _media: &MediaUpload) -> Result<MediaId, PlatformError> {
        // Named blocker: Slack's upload flow is files.getUploadURLExternal
        // + multipart POST to the returned URL + files.completeUploadExternal.
        Err(PlatformError::Transport(
            "slack: file upload flow not wired yet".into(),
        ))
    }

    fn download_media(&self, id: &MediaId) -> Result<Vec<u8>, PlatformError> {
        // Media ids carry the file's url_private (captured at receive time,
        // same convention as discord); the download needs the bot token.
        let resp = self
            .authed(self.client.get(id.0.as_str()))
            .send()
            .map_err(|e| transport_with(e, &self.token))?;
        let status = resp.status().as_u16();
        if !(200..300).contains(&status) {
            let body = resp.text().map_err(transport_plain)?;
            return Err(error_from_response(status, &body, None));
        }
        resp.bytes()
            .map(|b| b.to_vec())
            .map_err(|e| transport_with(e, &self.token))
    }
}

/// Wire body for `chat.postMessage`: `channel`, `text`, and `thread_ts`
/// only when the message continues a thread.
fn send_body(msg: &OutboundMessage) -> Result<serde_json::Value, PlatformError> {
    if !msg.media.is_empty() {
        return Err(PlatformError::InvalidInput(
            "slack: sendMessage takes text only; media needs the multipart upload flow (not wired)"
                .into(),
        ));
    }
    let mut body = serde_json::json!({
        "channel": msg.chat,
        "text": msg.text,
    });
    if let Some(thread) = &msg.reply.thread {
        body["thread_ts"] = serde_json::json!(thread.thread_id);
    }
    Ok(body)
}

/// Parse a Slack REST response into `T`, mapping HTTP errors onto the
/// typed error contract.
fn parse_response<T: DeserializeOwned>(
    method: &str,
    resp: reqwest::blocking::Response,
) -> Result<T, PlatformError> {
    let status = resp.status().as_u16();
    let retry_after = resp
        .headers()
        .get("Retry-After")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<u64>().ok());
    let body = resp.text().map_err(transport_plain)?;
    if !(200..300).contains(&status) {
        return Err(error_from_response(status, &body, retry_after));
    }
    let env: SlackEnvelope<T> = serde_json::from_str(&body).map_err(|e| {
        PlatformError::InvalidInput(format!("slack: unparseable {method} envelope: {e}"))
    })?;
    if !env.ok {
        return Err(error_from_slack_error(env.error.as_deref()));
    }
    Ok(env.payload)
}

/// Map a Slack error body onto the typed contract (task 68).
fn error_from_response(status: u16, body: &str, retry_after: Option<u64>) -> PlatformError {
    if status == 429 {
        return ratelimited(retry_after.unwrap_or(0));
    }
    let slack_error = serde_json::from_str::<SlackErrorBody>(body)
        .ok()
        .and_then(|e| e.error);
    match status {
        401 | 403 => {
            PlatformError::Auth(slack_error.unwrap_or_else(|| format!("slack: http {status}")))
        }
        _ => PlatformError::InvalidInput(
            slack_error.unwrap_or_else(|| format!("slack: http {status}: {body}")),
        ),
    }
}

/// Map a Slack `ok:false` error string onto the typed contract.
fn error_from_slack_error(error: Option<&str>) -> PlatformError {
    let error = error.unwrap_or("unspecified error").to_string();
    match error.as_str() {
        "invalid_auth" | "account_inactive" => PlatformError::Auth(error),
        "channel_not_found" | "message_not_found" => PlatformError::NotFound(error),
        "ratelimited" => ratelimited(0),
        _ => PlatformError::InvalidInput(error),
    }
}

fn ratelimited(retry_after_secs: u64) -> PlatformError {
    PlatformError::RateLimited {
        retry_after_secs,
        meta: RateLimitMeta {
            remaining: None,
            reset_in_secs: None,
            backoff: Backoff::Fixed {
                delay_secs: retry_after_secs,
            },
        },
    }
}

fn transport_plain(e: reqwest::Error) -> PlatformError {
    PlatformError::Transport(e.to_string())
}

fn transport_with(e: reqwest::Error, token: &str) -> PlatformError {
    PlatformError::Transport(crate::adapter::scrub_secret(e.to_string(), token))
}

/// Map a Slack file mimetype onto a media kind.
fn kind_of_mimetype(ct: Option<&str>) -> MediaKind {
    match ct.unwrap_or_default() {
        ct if ct.starts_with("image/") => MediaKind::Image,
        ct if ct.starts_with("audio/") => MediaKind::Audio,
        ct if ct.starts_with("video/") => MediaKind::Video,
        _ => MediaKind::Document,
    }
}

/// One Events API `event_callback` (or a bare `message` event).
#[derive(Debug, Clone, Deserialize, Default)]
struct SlackSentMessage {
    /// Message timestamp: Slack's message id.
    #[serde(default)]
    ts: String,
    #[serde(default)]
    channel: String,
}

impl SlackSentMessage {
    fn to_message_ref(&self, fallback_chat: &str) -> MessageRef {
        MessageRef {
            platform: NAME.into(),
            chat: if self.channel.is_empty() {
                fallback_chat.to_string()
            } else {
                self.channel.clone()
            },
            message_id: self.ts.clone(),
        }
    }
}

/// Slack response envelope: {ok, ts?, channel?, error?}.
#[derive(Debug, Clone, Deserialize)]
struct SlackEnvelope<T> {
    #[serde(default)]
    ok: bool,
    #[serde(default)]
    error: Option<String>,
    // Slack responses are FLAT: the payload fields (ts, channel, ...) sit
    // at the top level next to ok/error.
    #[serde(flatten)]
    payload: T,
}

/// Slack flat error body: {ok: false, error: "..."}.
#[derive(Debug, Clone, Deserialize, Default)]
struct SlackErrorBody {
    #[serde(default)]
    #[allow(dead_code)] // parsed for wire-shape fidelity; error string is the source of truth
    ok: Option<bool>,
    #[serde(default)]
    error: Option<String>,
}

#[derive(Deserialize)]
struct SlackEventCallback {
    #[serde(default)]
    event: Option<SlackEvent>,
}

#[derive(Deserialize)]
struct SlackEvent {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    channel: Option<String>,
    #[serde(default)]
    user: Option<String>,
    #[serde(default)]
    ts: Option<String>,
    #[serde(default)]
    text: Option<String>,
    #[serde(default)]
    thread_ts: Option<String>,
    #[serde(default)]
    files: Vec<SlackFile>,
}

#[derive(Deserialize)]
struct SlackFile {
    id: String,
    #[serde(default)]
    url_private: Option<String>,
    #[serde(default)]
    mimetype: Option<String>,
}

/// Parse one Events API `event_callback` payload into an inbound message.
/// Returns `Ok(None)` for events this adapter does not map (non-message
/// types). Production caller is the webhook receiver; the pure REST
/// [`SlackAdapter::receive`] is a named blocker, so this is exercised by
/// tests today.
#[allow(dead_code)]
fn parse_event(payload: &str) -> Result<Option<InboundMessage>, PlatformError> {
    let callback: SlackEventCallback = serde_json::from_str(payload)
        .map_err(|e| PlatformError::InvalidInput(format!("slack: unparseable event: {e}")))?;
    let Some(event) = callback.event else {
        return Ok(None);
    };
    if event.kind != "message" {
        return Ok(None);
    }
    let chat = event.channel.clone().unwrap_or_default();
    let thread_id = event
        .thread_ts
        .clone()
        .filter(|ts| Some(ts) != event.ts.as_ref());
    Ok(Some(InboundMessage {
        platform: NAME.into(),
        chat: chat.clone(),
        message_id: event.ts.clone().unwrap_or_default(),
        from: event.user.clone().unwrap_or_default(),
        text: event.text.clone().unwrap_or_default(),
        media: event
            .files
            .iter()
            .map(|f| MediaRef {
                kind: kind_of_mimetype(f.mimetype.as_deref()),
                id: f.url_private.clone().unwrap_or_else(|| f.id.clone()),
            })
            .collect(),
        reply: thread_id.map(|ts| ReplyRef {
            reply_to: None,
            thread: Some(ThreadRef {
                chat,
                thread_id: ts,
            }),
        }),
    }))
}

/// Lowercase hex, the form Slack signs and compares; length is public.
fn to_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

/// RFC 2104 HMAC-SHA256 over an inline FIPS 180-4 SHA-256.
fn hmac_sha256(key: &[u8], message: &[u8]) -> [u8; 32] {
    const BLOCK: usize = 64;
    let mut block = [0u8; BLOCK];
    if key.len() > BLOCK {
        block[..32].copy_from_slice(&sha256(key));
    } else {
        block[..key.len()].copy_from_slice(key);
    }
    let mut ipad = [0x36u8; BLOCK];
    let mut opad = [0x5cu8; BLOCK];
    for i in 0..BLOCK {
        ipad[i] ^= block[i];
        opad[i] ^= block[i];
    }
    let mut inner = Vec::with_capacity(BLOCK + message.len());
    inner.extend_from_slice(&ipad);
    inner.extend_from_slice(message);
    let mut outer = Vec::with_capacity(BLOCK + 32);
    outer.extend_from_slice(&opad);
    outer.extend_from_slice(&sha256(&inner));
    sha256(&outer)
}

/// FIPS 180-4 SHA-256, hand-rolled: the crate manifest is frozen against
/// new deps, so the hash core lives here instead of in the `sha2` crate.
fn sha256(data: &[u8]) -> [u8; 32] {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let mut msg = data.to_vec();
    let bit_len = (data.len() as u64).wrapping_mul(8);
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());
    for block in msg.as_chunks::<64>().0 {
        let mut w = [0u32; 64];
        for (i, word) in block.as_chunks::<4>().0.iter().enumerate() {
            w[i] = u32::from_be_bytes([word[0], word[1], word[2], word[3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let (mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh) =
            (h[0], h[1], h[2], h[3], h[4], h[5], h[6], h[7]);
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }
    let mut out = [0u8; 32];
    for (i, word) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapter::ThreadRef;

    #[test]
    fn constructor_defaults_and_override() {
        let a = SlackAdapter::new("tok");
        assert_eq!(a.base_url, "https://slack.com/api");
        assert_eq!(a.token, "tok");
        assert!(a.signing_secret.is_none());
        let b = SlackAdapter::with_base_url("tok", "http://127.0.0.1:9");
        assert_eq!(b.base_url, "http://127.0.0.1:9");
    }

    #[test]
    fn name_is_slack() {
        assert_eq!(SlackAdapter::new("tok").name(), "slack");
    }

    const EVENT_CALLBACK_JSON: &str = r#"{
        "token": "verification-token",
        "team_id": "T0123",
        "type": "event_callback",
        "event": {
            "type": "message",
            "channel": "C0123",
            "user": "U42",
            "ts": "1700000000.000100",
            "text": "hello from slack",
            "thread_ts": "1699999900.000050",
            "files": [
                {
                    "id": "F01",
                    "mimetype": "image/png",
                    "url_private": "https://files.slack.com/files-pri/T0123-F01/shot.png"
                }
            ]
        }
    }"#;

    #[test]
    fn parses_real_shaped_event_callback() {
        let inbound = parse_event(EVENT_CALLBACK_JSON).unwrap().unwrap();
        assert_eq!(inbound.platform, "slack");
        assert_eq!(inbound.chat, "C0123");
        assert_eq!(inbound.message_id, "1700000000.000100");
        assert_eq!(inbound.from, "U42");
        assert_eq!(inbound.text, "hello from slack");
        assert_eq!(inbound.media.len(), 1);
        assert_eq!(inbound.media[0].kind, MediaKind::Image);
        assert_eq!(
            inbound.media[0].id,
            "https://files.slack.com/files-pri/T0123-F01/shot.png"
        );
        let reply = inbound.reply.unwrap();
        assert!(reply.reply_to.is_none());
        let thread = reply.thread.unwrap();
        assert_eq!(thread.chat, "C0123");
        assert_eq!(thread.thread_id, "1699999900.000050");
    }

    #[test]
    fn non_message_event_yields_none() {
        let payload = r#"{"type":"event_callback","event":{"type":"app_mention"}}"#;
        assert!(parse_event(payload).unwrap().is_none());
    }

    #[test]
    fn maps_ok_false_error_strings() {
        assert!(matches!(
            error_from_slack_error(Some("invalid_auth")),
            PlatformError::Auth(_)
        ));
        assert!(matches!(
            error_from_slack_error(Some("account_inactive")),
            PlatformError::Auth(_)
        ));
        assert!(matches!(
            error_from_slack_error(Some("channel_not_found")),
            PlatformError::NotFound(_)
        ));
        assert!(matches!(
            error_from_slack_error(Some("message_not_found")),
            PlatformError::NotFound(_)
        ));
        assert!(matches!(
            error_from_slack_error(Some("ratelimited")),
            PlatformError::RateLimited { .. }
        ));
        assert!(matches!(
            error_from_slack_error(Some("no_text_provided")),
            PlatformError::InvalidInput(_)
        ));
    }

    #[test]
    fn maps_http_429_with_retry_after() {
        let e = error_from_response(429, r#"{"ok":false,"error":"ratelimited"}"#, Some(7));
        match e {
            PlatformError::RateLimited {
                retry_after_secs,
                meta,
            } => {
                assert_eq!(retry_after_secs, 7);
                assert_eq!(meta.backoff, Backoff::Fixed { delay_secs: 7 });
            }
            other => panic!("expected RateLimited, got {other:?}"),
        }
    }

    #[test]
    fn sha256_matches_fips_vectors() {
        assert_eq!(
            to_hex(&sha256(b"abc")),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            to_hex(&sha256(b"")),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }

    #[test]
    fn hmac_sha256_matches_rfc4231_vectors() {
        // RFC 4231 test case 1: key 0x0b x20, data "Hi There".
        assert_eq!(
            to_hex(&hmac_sha256(&[0x0b; 20], b"Hi There")),
            "b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7"
        );
        // RFC 4231 test case 2: key "Jefe", data "what do ya want for nothing?".
        assert_eq!(
            to_hex(&hmac_sha256(b"Jefe", b"what do ya want for nothing?")),
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
    }

    const EVENT_BODY: &str = r#"{"type":"event_callback","event":{"type":"message"}}"#;

    fn adapter_with_secret() -> SlackAdapter {
        SlackAdapter::new("tok").with_signing_secret("signing-secret")
    }

    fn now_secs() -> u64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs()
    }

    #[test]
    fn signature_base_string_is_v0_ts_body() {
        // Independently computed (python3 hmac): v0 sig of
        // "v0:1700000000:{\"type\":\"event_callback\",\"event\":{\"type\":\"message\"}}"
        // under the secret "signing-secret".
        let base = format!("v0:1700000000:{}", EVENT_BODY);
        assert_eq!(
            format!(
                "v0={}",
                to_hex(&hmac_sha256(b"signing-secret", base.as_bytes()))
            ),
            "v0=37b1f75c4661c7763d8fd9bd7af393d04e2ced8006ca712c79d9d90e5d249f02"
        );
    }

    #[test]
    fn verify_signature_accepts_valid_signature() {
        let adapter = adapter_with_secret();
        let ts = now_secs().to_string();
        let base = format!("v0:{ts}:{}", EVENT_BODY);
        let signature = format!(
            "v0={}",
            to_hex(&hmac_sha256(b"signing-secret", base.as_bytes()))
        );
        adapter
            .verify_signature(&ts, EVENT_BODY, &signature)
            .unwrap();
    }

    #[test]
    fn verify_signature_rejects_stale_timestamp() {
        let adapter = adapter_with_secret();
        let old = (now_secs() - 400).to_string();
        let signature = format!(
            "v0={}",
            to_hex(&hmac_sha256(
                b"signing-secret",
                format!("v0:{old}:{}", EVENT_BODY).as_bytes(),
            ))
        );
        let err = adapter
            .verify_signature(&old, EVENT_BODY, &signature)
            .unwrap_err();
        assert!(matches!(err, PlatformError::Auth(m) if m.contains("replay")));
    }

    #[test]
    fn verify_signature_rejects_mismatch() {
        let adapter = adapter_with_secret();
        let ts = now_secs().to_string();
        let err = adapter
            .verify_signature(&ts, EVENT_BODY, "v0=deadbeef")
            .unwrap_err();
        assert!(matches!(err, PlatformError::Auth(m) if m == "signature mismatch"));
    }

    #[test]
    fn verify_signature_requires_signing_secret() {
        let adapter = SlackAdapter::new("tok");
        let err = adapter
            .verify_signature(&now_secs().to_string(), EVENT_BODY, "v0=whatever")
            .unwrap_err();
        assert!(matches!(err, PlatformError::Auth(m) if m.contains("no signing secret")));
    }

    #[test]
    fn receive_names_webhook_blocker() {
        let adapter = SlackAdapter::new("tok");
        let e = adapter.receive(Duration::from_secs(1));
        assert!(matches!(
            e,
            Err(PlatformError::Transport(msg)) if msg.contains("webhook endpoint")
        ));
    }

    #[test]
    fn upload_media_names_blocker() {
        let adapter = SlackAdapter::new("tok");
        let media = MediaUpload {
            kind: MediaKind::Image,
            data: vec![1, 2, 3],
            filename: "x.png".into(),
        };
        assert!(matches!(
            adapter.upload_media(&media),
            Err(PlatformError::Transport(msg)) if msg.contains("not wired")
        ));
    }

    #[test]
    fn send_body_wire_format() {
        let msg = OutboundMessage {
            chat: "C0123".into(),
            text: "hi".into(),
            media: vec![],
            reply: ReplyRef {
                reply_to: None,
                thread: Some(ThreadRef {
                    chat: "C0123".into(),
                    thread_id: "1699999900.000050".into(),
                }),
            },
        };
        let body = send_body(&msg).unwrap();
        assert_eq!(body["channel"], "C0123");
        assert_eq!(body["text"], "hi");
        assert_eq!(body["thread_ts"], "1699999900.000050");

        let plain = OutboundMessage {
            chat: "C0123".into(),
            text: "hi".into(),
            media: vec![],
            reply: ReplyRef {
                reply_to: None,
                thread: None,
            },
        };
        let body = send_body(&plain).unwrap();
        assert!(body.get("thread_ts").is_none());
    }

    #[test]
    fn send_rejects_media_with_named_blocker() {
        let msg = OutboundMessage {
            chat: "C0123".into(),
            text: "with media".into(),
            media: vec![MediaUpload {
                kind: MediaKind::Image,
                data: vec![1, 2, 3],
                filename: "x.png".into(),
            }],
            reply: ReplyRef {
                reply_to: None,
                thread: None,
            },
        };
        assert!(matches!(
            send_body(&msg),
            Err(PlatformError::InvalidInput(_))
        ));
    }
}
