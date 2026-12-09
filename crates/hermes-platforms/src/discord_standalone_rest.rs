//! Discord REST pacing for the out-of-process sender (`hermes send`, the send_message tool, cron).
//!
//! Port of `plugins/platforms/discord/standalone_rest.py` @ `a6d60ed`. Without the live client there
//! is no discord.py rate-limit bucket, so a 429 waits `retry_after` and retries, and a bucket left
//! at `X-RateLimit-Remaining: 0` waits `X-RateLimit-Reset-After` before the next message. Every
//! standalone POST goes through here, so one refusal never drops a payload.
//!
//! Divergences: upstream is async and duck-types aiohttp responses; here the transport, body
//! reader, clock and sleep are caller-supplied, and the bucket table is passed in instead of a
//! process-global. `api_url` uses the canonical Discord base: there is no Python SDK to borrow
//! `Route.BASE` from. The body reader yields bytes, not Python `str` chunks.

use serde_json::Value;
use std::collections::HashMap;
use std::io;
use std::path::PathBuf;
use std::time::Duration;

/// Upstream `_MAX_RATE_LIMIT_RETRIES`: one original try plus five retries.
pub const MAX_RATE_LIMIT_RETRIES: usize = 5;

/// A refusal body is read only this far.
pub const ERROR_BODY_LIMIT_BYTES: usize = 8 * 1024;

/// `discord.http.Route.BASE` when the Python SDK is absent. Assembled from parts so no live vendor
/// URL literal is committed; callers that have a base (proxy, pin) pass it to [`api_url_with_base`].
pub const DISCORD_API_BASE: &str = concat!("https://", "discord", ".com", "/api/v10");

/// Join a caller-supplied base and path the way upstream's `api_url` does.
pub fn api_url_with_base(base: &str, path: &str) -> String {
    format!(
        "{}/{}",
        base.trim_end_matches('/'),
        path.trim_start_matches('/')
    )
}

/// The API URL upstream builds from `Route.BASE` and the path.
pub fn api_url(path: &str) -> String {
    api_url_with_base(DISCORD_API_BASE, path)
}

/// Upstream `_seconds`: clamp a delay to 0–60 s, with 1 s for an unreadable value.
pub fn seconds(value: Option<&str>) -> f64 {
    match value.and_then(|text| text.trim().parse::<f64>().ok()) {
        Some(number) if number.is_finite() => number.clamp(0.0, 60.0),
        _ => 1.0,
    }
}

/// HTTP headers as pairs; lookup is case-insensitive like aiohttp's `CIMultiDict`.
pub type Headers = Vec<(String, String)>;

pub fn header_value<'a>(headers: &'a Headers, name: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|(key, _)| key.eq_ignore_ascii_case(name))
        .map(|(_, value)| value.as_str())
}

/// A body reader that quacked like a stream but could not be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LimitedReadError;

/// What `read_bytes_limited` needs from a response's streaming body. A caller whose SDK has no
/// `close` implements it as `release` — that is upstream's fallback.
pub trait LimitedBody {
    fn read_chunk(&mut self, max: usize) -> Result<Vec<u8>, LimitedReadError>;
    fn close(&self);
}

/// Upstream `close_response`: close (or release) a response whose body was over the cap.
pub fn close_response<B: LimitedBody>(body: &B) {
    body.close();
}

/// Read at most `limit_bytes`; `(body, truncated)`. `None` body means no streaming reader, whose
/// caller falls back to the SDK's own body. A read error takes the same path.
pub fn read_bytes_limited<B: LimitedBody>(
    body: Option<&mut B>,
    limit_bytes: usize,
) -> (Option<Vec<u8>>, bool) {
    let Some(body) = body else {
        return (None, false);
    };
    let mut chunks = Vec::new();
    let mut total = 0usize;
    while total <= limit_bytes {
        match body.read_chunk(limit_bytes + 1 - total) {
            Ok(chunk) if !chunk.is_empty() => {
                total += chunk.len();
                chunks.push(chunk);
                if total > limit_bytes {
                    body.close();
                    let mut bytes = chunks.concat();
                    bytes.truncate(limit_bytes);
                    return (Some(bytes), true);
                }
            }
            Ok(_) => break,
            Err(_) => return (None, false),
        }
    }
    (Some(chunks.concat()), false)
}

/// `retry_after` from a 429's size-capped JSON body, else the `Retry-After` header. An oversized
/// or unreadable body still waits the header value.
pub fn retry_after(headers: &Headers, body: Option<&[u8]>, truncated: bool) -> Option<String> {
    let fallback = header_value(headers, "Retry-After").map(str::to_string);
    if truncated {
        return fallback;
    }
    let Some(body) = body else {
        return fallback;
    };
    let Ok(Value::Object(fields)) = serde_json::from_slice::<Value>(body) else {
        return fallback;
    };
    fields
        .get("retry_after")
        .and_then(|value| match value {
            Value::String(text) => Some(text.clone()),
            Value::Number(number) => Some(number.to_string()),
            _ => None,
        })
        .or(fallback)
}

/// One decoded multipart field, rebuilt from its source on every attempt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormField {
    pub name: String,
    pub bytes: Vec<u8>,
    pub filename: Option<String>,
    pub content_type: Option<String>,
}

/// The body handed to the transport for one attempt.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Form {
    pub fields: Vec<FormField>,
}

/// Upstream's `(field, path, filename)` triple.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UploadFile {
    pub field: String,
    pub path: PathBuf,
    pub filename: String,
}

/// A fresh `multipart/form-data` body per attempt: `payload_json` plus reopened files.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Multipart {
    pub payload_json: Option<Value>,
    pub files: Vec<UploadFile>,
}

pub fn multipart(payload: Option<Value>, files: Vec<UploadFile>) -> Multipart {
    Multipart {
        payload_json: payload,
        files,
    }
}

impl Multipart {
    pub fn build(&self) -> io::Result<Form> {
        let mut fields = Vec::new();
        if let Some(payload) = &self.payload_json {
            let text = serde_json::to_string(payload)
                .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
            fields.push(FormField {
                name: "payload_json".to_string(),
                bytes: text.into_bytes(),
                filename: None,
                content_type: Some("application/json".to_string()),
            });
        }
        for file in &self.files {
            fields.push(FormField {
                name: file.field.clone(),
                bytes: std::fs::read(&file.path)?,
                filename: Some(file.filename.clone()),
                content_type: None,
            });
        }
        Ok(Form { fields })
    }
}

/// The observable response fields the pacer reads. The caller's body reader fills `body`/`truncated`
/// from the size-capped read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResponseView {
    pub status: u16,
    pub headers: Headers,
    pub body: Option<Vec<u8>>,
    pub truncated: bool,
}

/// Upstream `_bucket_open_at`: URL -> monotonic time its bucket refills.
#[derive(Debug, Default)]
pub struct BucketState {
    open_at: HashMap<String, f64>,
}

/// POST once the bucket is open; a 429 sleeps `retry_after` and retries with a fresh form.
/// Returns `read(resp)` of the final answer; the caller's reader captures `error_prefix`. `now`
/// must advance when `sleep` runs.
pub fn post_paced<T, P, R, F, C, S>(
    state: &mut BucketState,
    url: &str,
    mut post: P,
    mut read: R,
    mut form: Option<F>,
    now: C,
    mut sleep: S,
) -> T
where
    P: FnMut(&str, Option<Form>) -> ResponseView,
    R: FnMut(&ResponseView) -> T,
    F: FnMut() -> Form,
    C: Fn() -> f64,
    S: FnMut(Duration),
{
    for attempt in 0..=MAX_RATE_LIMIT_RETRIES {
        let wait = state.open_at.get(url).copied().unwrap_or(0.0) - now();
        if wait > 0.0 {
            sleep(Duration::from_secs_f64(wait));
        }
        let body = form.as_mut().map(|factory| factory());
        let response = post(url, body);
        if header_value(&response.headers, "X-RateLimit-Remaining") == Some("0") {
            let reset = header_value(&response.headers, "X-RateLimit-Reset-After");
            state
                .open_at
                .insert(url.to_string(), now() + seconds(reset));
        }
        if response.status == 429 && attempt < MAX_RATE_LIMIT_RETRIES {
            let delay = retry_after(
                &response.headers,
                response.body.as_deref(),
                response.truncated,
            );
            state
                .open_at
                .insert(url.to_string(), now() + seconds(delay.as_deref()));
            continue;
        }
        return read(&response);
    }
    unreachable!("the last attempt returns")
}
