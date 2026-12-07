//! V37 — platform adapter wave two (`vibe.md` tasks 371–380).
//!
//! Integration tests for the [`PlatformAdapter`] contract and its one real
//! adapter body (Telegram over the blocking Bot API client). Everything
//! runs against a scripted loopback TCP transport on `127.0.0.1`: real
//! HTTP over real sockets, zero network, and no doubles of the code under
//! test — the only doubles are the scripted loopback transport and the
//! caller-side retry loop, both defined in this file, never in `src/`.
//!
//! ## Platform wave-two table (task 376)
//!
//! | #  | platform     | register entry                       | adapter body                    |
//! |----|--------------|--------------------------------------|---------------------------------|
//! | 1  | a2a          | `platforms::a2a::register`            | none (future row)               |
//! | 2  | buzz         | `platforms::buzz::register`           | none (future row)               |
//! | 3  | dingtalk     | `platforms::dingtalk::register`       | none (future row)               |
//! | 4  | discord      | `platforms::discord::register`        | blocking REST v10 (src/discord.rs) |
//! | 5  | email        | `platforms::email::register`          | none (future row)               |
//! | 6  | feishu       | `platforms::feishu::register`         | none (future row)               |
//! | 7  | google_chat  | `platforms::google_chat::register`    | none (future row)               |
//! | 8  | homeassistant| `platforms::homeassistant::register`  | none (future row)               |
//! | 9  | irc          | `platforms::irc::register`            | none (future row)               |
//! | 10 | line         | `platforms::line::register`           | none (future row)               |
//! | 11 | matrix       | `platforms::matrix::register`         | blocking client-server (src/matrix.rs) |
//! | 12 | mattermost   | `platforms::mattermost::register`     | none (future row)               |
//! | 13 | ntfy         | `platforms::ntfy::register`           | none (future row)               |
//! | 14 | photon       | `platforms::photon::register`         | none (future row)               |
//! | 15 | raft         | `platforms::raft::register`           | none (future row)               |
//! | 16 | simplex      | `platforms::simplex::register`        | none (future row)               |
//! | 17 | slack        | `platforms::slack::register`          | blocking Web API + HMAC (src/slack.rs) |
//! | 18 | sms          | `platforms::sms::register`            | none (future row)               |
//! | 19 | teams        | `platforms::teams::register`          | none (future row)               |
//! | 20 | telegram     | `platforms::telegram::register`       | blocking Bot API                |
//! | 21 | wecom        | `platforms::wecom::register`          | none (future row)               |
//! | 22 | whatsapp     | `platforms::whatsapp::register`       | none (future row)               |
//!
//! [`WAVE2_TABLE`] is the machine-readable snapshot; the pinning test
//! asserts it against the crate surface.
//!
//! ## Limits and residual risks (task 380)
//!
//! - Adapter bodies: telegram (blocking Bot API) plus discord (REST v10),
//!   matrix (client-server) and slack (Web API + HMAC verify) — each a
//!   real module (`src/{discord,matrix,slack}.rs`). The other 18 platforms
//!   are register entries (`EntryOnly`): they record intent and expose no
//!   send/receive capability at all. The register entries still do NOT
//!   auto-claim the new adapters (pinned by task 377).
//! - Retry ownership is split: the telegram adapter now retries ONLY
//!   `RateLimited` internally under a bounded `telegram::RetryPolicy`
//!   (default 2 attempts, 5s cap) and never retries `Transport`; every
//!   other class and the reconnect loop stay caller-owned (pinned by the
//!   1:1 attempt counts in the retry tests). The production caller-side
//!   policy EXISTS: `src/security.rs` `security::RetryPolicy` (task 81)
//!   with `delay_for`/`max_attempts`; the test-local [`CallerRetry`] and
//!   [`send_with_bounded_retries`] keep pinning the caller semantics.
//! - Transient platform 5xx map to `PlatformError::Transport` (telegram
//!   `error_from_response` 500..=599 arm) — the old InvalidInput mapping
//!   is gone, so a Transport-keyed caller retry now covers transient 5xx.
//! - Message-size caps exist as pure gates — `security::check_message_size`
//!   with `MAX_INBOUND_MESSAGE_BYTES`/`MAX_OUTBOUND_MESSAGE_BYTES`
//!   (1 MiB each) — but are NOT wired into the telegram send path yet: an
//!   over-cap text still fires as a normal request (pinned by test; the
//!   unwired gate is the task-375 residual).
//! - `telegram` `upload_media` REFUSES standalone uploads with a typed
//!   `InvalidInput` naming attach-to-send (the Bot API has no standalone
//!   upload method); media attached to `send()` goes out over REAL
//!   multipart (`sendPhoto`/`sendAudio`/`sendVideo`/`sendDocument`,
//!   pinned over the loopback under task 377).
//! - `receive` passes no getUpdates `offset`: unconfirmed updates
//!   re-deliver until a caller tracks `update_id` (upstream cut, carried).
//! - The loopback transport covers plain HTTP/1.1 request/response only:
//!   no TLS, no webhooks, no proxies (multipart bodies are exercised
//!   through it as opaque content-length bodies).
//!
//! Coverage: 371–379 pinned here as tests; 380 is the docs block above
//! (prose is not honestly testable; its machine-checkable parts — 376,
//! 378, 379 — are pinned as tests).

use std::fs;
use std::io::{ErrorKind, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::path::Path;
use std::thread;
use std::time::Duration;

use hermes_platforms::adapter::Backoff;
use hermes_platforms::platforms;
use hermes_platforms::telegram::TelegramAdapter;
use hermes_platforms::{
    AdapterRegistry, InboundMessage, MediaId, MediaKind, MediaUpload, MessageRef, OutboundMessage,
    PlatformAdapter, PlatformError, PluginCtx, RateLimitMeta, RecordingCtx, ReplyRef,
};

// --------------------------------------------------------------------------
// Fixture transport (task 372): a loopback HTTP/1.1 server on 127.0.0.1:0.
// --------------------------------------------------------------------------

/// Loopback host for the fixture transport (task 372: no network).
const LOOPBACK_HOST: &str = "127.0.0.1";

/// A one-shot telegram retry policy: ONE wire request per `send` call.
/// The shipped adapter retries only `RateLimited` internally under the
/// default `telegram::RetryPolicy` (2 attempts, 5s cap); the caller-side
/// tests here need the raw per-attempt errors, so the loopback adapter
/// pins the one-shot policy explicitly. The internal retry itself is
/// pinned by `v37_374_adapter_retries_429_internally_under_the_default_policy`.
fn one_shot() -> hermes_platforms::telegram::RetryPolicy {
    hermes_platforms::telegram::RetryPolicy {
        max_attempts: 1,
        max_delay_secs: 0,
    }
}

/// Stand-in credential for the loopback adapter. The fixture transport
/// never validates it and it matches no real credential shape.
const LOOPBACK_TOKEN: &str = "loopback-fixture-token";

/// Poll interval while waiting for the next scripted connection.
const POLL: Duration = Duration::from_millis(2);

/// Safety valve so a half-written request can never hang a test.
const READ_TIMEOUT: Duration = Duration::from_secs(10);

/// One scripted HTTP response.
struct ScriptedResponse {
    status: u16,
    reason: &'static str,
    body: String,
}

/// One scripted connection.
enum Script {
    /// Accept, read the request, close with no response — a real transport
    /// failure as far as the client is concerned.
    Break,
    /// Accept, read the request, answer with a scripted response.
    Respond(ScriptedResponse),
}

/// Serve `script` on `listener`, one connection per entry, recording every
/// request. The thread ends once the script is consumed, so `join` cannot
/// hang after the last scripted exchange.
fn serve_scripted(listener: TcpListener, script: Vec<Script>) -> thread::JoinHandle<Vec<String>> {
    thread::spawn(move || {
        let mut seen = Vec::new();
        listener
            .set_nonblocking(true)
            .expect("loopback: nonblocking listener");
        for step in script {
            let mut stream = loop {
                match listener.accept() {
                    Ok((s, _)) => break s,
                    Err(e) if e.kind() == ErrorKind::WouldBlock => {
                        thread::sleep(POLL);
                    }
                    Err(e) => panic!("loopback accept: {e}"),
                }
            };
            // Do not rely on platform inheritance of the listener's
            // non-blocking flag; be blocking, then keep the read valve.
            stream
                .set_nonblocking(false)
                .expect("loopback: blocking stream");
            let _ = stream.set_read_timeout(Some(READ_TIMEOUT));
            if let Some(request) = read_http_request(&mut stream) {
                seen.push(request);
            }
            match step {
                Script::Respond(resp) => write_http_response(&mut stream, &resp),
                Script::Break => {
                    let _ = stream.shutdown(Shutdown::Both);
                }
            }
        }
        seen
    })
}

/// Bind a fresh loopback listener and point a Telegram adapter at it.
/// The adapter carries the one-shot retry policy so every test here
/// observes one wire request per caller attempt (see [`one_shot`]).
fn loopback(script: Vec<Script>) -> (TelegramAdapter, thread::JoinHandle<Vec<String>>) {
    let listener = TcpListener::bind((LOOPBACK_HOST, 0)).expect("bind loopback listener");
    let port = listener.local_addr().expect("loopback addr").port();
    let server = serve_scripted(listener, script);
    let adapter =
        TelegramAdapter::with_base_url(LOOPBACK_TOKEN, format!("http://{LOOPBACK_HOST}:{port}"))
            .with_retry_policy(one_shot());
    (adapter, server)
}

/// Read one HTTP/1.1 request: head block plus the content-length body.
fn read_http_request(stream: &mut TcpStream) -> Option<String> {
    let mut data: Vec<u8> = Vec::new();
    let mut buf = [0u8; 4096];
    loop {
        match stream.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                data.extend_from_slice(&buf[..n]);
                if let Some(header_end) = find(&data, b"\r\n\r\n") {
                    let head = String::from_utf8_lossy(&data[..header_end]);
                    let content_length = head
                        .lines()
                        .find_map(|l| {
                            let (name, value) = l.split_once(':')?;
                            if name.trim().eq_ignore_ascii_case("content-length") {
                                value.trim().parse::<usize>().ok()
                            } else {
                                None
                            }
                        })
                        .unwrap_or(0);
                    if data.len() >= header_end + 4 + content_length {
                        break;
                    }
                }
            }
            Err(_) => break,
        }
    }
    if data.is_empty() {
        None
    } else {
        Some(String::from_utf8_lossy(&data).into_owned())
    }
}

/// Write one canned HTTP/1.1 response and close the write side.
fn write_http_response(stream: &mut TcpStream, resp: &ScriptedResponse) {
    let body = resp.body.as_bytes();
    let head = format!(
        "HTTP/1.1 {} {}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
        resp.status,
        resp.reason,
        body.len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(body);
    let _ = stream.flush();
    let _ = stream.shutdown(Shutdown::Write);
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.len() > haystack.len() {
        return None;
    }
    (0..=haystack.len() - needle.len()).find(|&i| &haystack[i..i + needle.len()] == needle)
}

// --------------------------------------------------------------------------
// Caller-side retry (task 373): the caller owns the reconnect policy.
// `hermes_platforms::security::RetryPolicy` (task 81) now provides the
// production curve; this test-local policy stays as the file's caller-side
// seam so the retry DECISIONS stay observable without sleeping.
// --------------------------------------------------------------------------

struct CallerRetry {
    /// Total tries, including the first. 1 means no retries.
    max_attempts: u32,
    /// Wait after the first failure; doubles per failure.
    base_delay: Duration,
    /// Cap on the computed backoff.
    max_delay: Duration,
}

impl CallerRetry {
    fn wait_after_failure(&self, failure: u32) -> Duration {
        let shift = failure.saturating_sub(1).min(16);
        self.base_delay
            .checked_mul(1u32 << shift)
            .map(|d| d.min(self.max_delay))
            .unwrap_or(self.max_delay)
    }
}

/// What the caller's retry loop decided, classified from the typed error.
#[derive(Debug, PartialEq)]
enum CallerOutcome {
    Sent(MessageRef),
    TransportExhausted {
        attempts: u32,
    },
    RateLimitExhausted {
        attempts: u32,
        retry_after_secs: u64,
    },
    Fatal {
        attempts: u32,
        kind: FatalKind,
    },
}

#[derive(Debug, PartialEq)]
enum FatalKind {
    Auth,
    NotFound,
    InvalidInput,
}

struct Attempted {
    outcome: CallerOutcome,
    /// Waits the caller decided on, in order. Recorded, not slept: the
    /// policy decision is the observable, not wall-clock behavior (the
    /// same seam as `hermes-providers`' pure `RetryPolicy::delay`).
    waits: Vec<Duration>,
}

/// The caller's bounded retry over a [`PlatformAdapter`]. Transport
/// failures retry; a rate limit honors its carried `retry_after` as a
/// floor on the wait; everything else is fatal on the first attempt.
fn send_with_bounded_retries(
    adapter: &dyn PlatformAdapter,
    msg: &OutboundMessage,
    policy: &CallerRetry,
) -> Attempted {
    let mut waits = Vec::new();
    let mut failure = 0u32;
    loop {
        failure += 1;
        match adapter.send(msg) {
            Ok(receipt) => {
                return Attempted {
                    outcome: CallerOutcome::Sent(receipt),
                    waits,
                }
            }
            Err(PlatformError::RateLimited {
                retry_after_secs, ..
            }) => {
                if failure >= policy.max_attempts {
                    return Attempted {
                        outcome: CallerOutcome::RateLimitExhausted {
                            attempts: failure,
                            retry_after_secs,
                        },
                        waits,
                    };
                }
                let wait = policy
                    .wait_after_failure(failure)
                    .max(Duration::from_secs(retry_after_secs));
                waits.push(wait);
            }
            Err(PlatformError::Transport(_)) => {
                if failure >= policy.max_attempts {
                    return Attempted {
                        outcome: CallerOutcome::TransportExhausted { attempts: failure },
                        waits,
                    };
                }
                waits.push(policy.wait_after_failure(failure));
            }
            Err(other) => {
                let kind = match &other {
                    PlatformError::Auth(_) => FatalKind::Auth,
                    PlatformError::NotFound(_) => FatalKind::NotFound,
                    _ => FatalKind::InvalidInput,
                };
                return Attempted {
                    outcome: CallerOutcome::Fatal {
                        attempts: failure,
                        kind,
                    },
                    waits,
                };
            }
        }
    }
}

// --------------------------------------------------------------------------
// Test adapter (task 371): the smallest [`PlatformAdapter`] that returns
// real receipts, used against the real [`AdapterRegistry`].
// --------------------------------------------------------------------------

struct SurfaceAdapter {
    name: String,
}

impl SurfaceAdapter {
    fn new(name: &str) -> Self {
        Self {
            name: name.to_string(),
        }
    }

    fn receipt(&self, message_id: &str) -> MessageRef {
        MessageRef {
            platform: self.name.clone(),
            chat: "c1".into(),
            message_id: message_id.into(),
        }
    }
}

impl PlatformAdapter for SurfaceAdapter {
    fn name(&self) -> &str {
        &self.name
    }

    fn send(&self, _msg: &OutboundMessage) -> Result<MessageRef, PlatformError> {
        Ok(self.receipt("m1"))
    }

    fn edit(
        &self,
        _target: &MessageRef,
        _msg: &OutboundMessage,
    ) -> Result<MessageRef, PlatformError> {
        Ok(self.receipt("m2"))
    }

    fn delete(&self, _target: &MessageRef) -> Result<(), PlatformError> {
        Ok(())
    }

    fn receive(&self, _timeout: Duration) -> Result<Vec<InboundMessage>, PlatformError> {
        Ok(Vec::new())
    }

    fn upload_media(&self, _media: &MediaUpload) -> Result<MediaId, PlatformError> {
        Ok(MediaId("med1".into()))
    }

    fn download_media(&self, _id: &MediaId) -> Result<Vec<u8>, PlatformError> {
        Ok(Vec::new())
    }
}

// --------------------------------------------------------------------------
// Shared builders.
// --------------------------------------------------------------------------

fn text_only_message(chat: &str, text: &str, reply_to: Option<MessageRef>) -> OutboundMessage {
    OutboundMessage {
        chat: chat.to_string(),
        text: text.to_string(),
        media: Vec::new(),
        reply: ReplyRef {
            reply_to,
            thread: None,
        },
    }
}

/// A scripted `sendMessage` success envelope for the loopback.
fn send_ok() -> ScriptedResponse {
    ScriptedResponse {
        status: 200,
        reason: "OK",
        body: r#"{"ok":true,"result":{"message_id":4242,"chat":{"id":-1001234567890,"type":"supergroup"}}}"#
            .to_string(),
    }
}

/// A scripted 429 carrying the platform's `retry_after`.
fn rate_limited(retry_after: u64) -> ScriptedResponse {
    ScriptedResponse {
        status: 429,
        reason: "Too Many Requests",
        body: format!(
            r#"{{"ok":false,"error_code":429,"description":"Too Many Requests","parameters":{{"retry_after":{retry_after}}}}}"#
        ),
    }
}

// --------------------------------------------------------------------------
// Task 371 — trait surface re-check: send, receive, receipt.
// --------------------------------------------------------------------------

/// V37 task 371: `send` returns `MessageRef` — the receipt — through the
/// real name-keyed registry; `receive`, `edit`, `delete` and both media
/// directions stay callable on the `dyn` handle.
#[test]
fn v37_371_trait_surface_send_receipt_receive_via_real_registry() {
    let mut registry = AdapterRegistry::new();
    registry
        .register(Box::new(SurfaceAdapter::new("wave2-surface")))
        .unwrap();
    let adapter = registry.get("wave2-surface").unwrap();

    // send returns the platform's message ref — the receipt.
    let receipt = adapter.send(&text_only_message("c1", "pin", None)).unwrap();
    assert_eq!(
        receipt,
        MessageRef {
            platform: "wave2-surface".into(),
            chat: "c1".into(),
            message_id: "m1".into(),
        }
    );

    // receive returns normalized inbound messages (empty here).
    let inbound = adapter.receive(Duration::ZERO).unwrap();
    assert!(inbound.is_empty());

    // edit / delete stay callable on the dyn handle.
    let edited = adapter
        .edit(&receipt, &text_only_message("c1", "pin2", None))
        .unwrap();
    assert_eq!(edited.message_id, "m2");
    adapter.delete(&edited).unwrap();

    // media directions stay callable on the dyn handle.
    let media = adapter
        .upload_media(&MediaUpload {
            kind: MediaKind::Document,
            data: vec![1],
            filename: "f.bin".into(),
        })
        .unwrap();
    assert_eq!(media, MediaId("med1".into()));
    assert!(adapter.download_media(&media).unwrap().is_empty());
}

/// V37 task 371: the typed error surface — all five variants construct and
/// match, and the rate-limit meta carries its optional fields.
#[test]
fn v37_371_typed_error_surface_and_rate_limit_meta() {
    let errors = [
        PlatformError::Auth("bad token".into()),
        PlatformError::RateLimited {
            retry_after_secs: 9,
            meta: RateLimitMeta::default(),
        },
        PlatformError::NotFound("chat".into()),
        PlatformError::InvalidInput("empty".into()),
        PlatformError::Transport("timeout".into()),
    ];
    assert!(matches!(errors[0], PlatformError::Auth(_)));
    match &errors[1] {
        PlatformError::RateLimited {
            retry_after_secs,
            meta,
        } => {
            assert_eq!(*retry_after_secs, 9);
            assert_eq!(meta.remaining, None);
            assert_eq!(meta.reset_in_secs, None);
            assert_eq!(meta.backoff, Backoff::None);
        }
        other => panic!("expected RateLimited, got {other:?}"),
    }
    assert!(matches!(errors[2], PlatformError::NotFound(_)));
    assert!(matches!(errors[3], PlatformError::InvalidInput(_)));
    assert!(matches!(errors[4], PlatformError::Transport(_)));
}

/// V37 task 371: adapter trait objects stay Send + Sync (the contract
/// requires it; the registry holds them across threads).
#[test]
fn v37_371_adapter_trait_objects_are_send_sync() {
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<Box<dyn PlatformAdapter>>();
    assert_send_sync::<TelegramAdapter>();
}

// --------------------------------------------------------------------------
// Task 372 — fixture transport, no network.
// --------------------------------------------------------------------------

/// V37 task 372: a real send round trip over the loopback fixture — the
/// adapter POSTs to the scripted listener, the request is parsed, the
/// response is parsed, and the receipt comes back as a `MessageRef`.
#[test]
fn v37_372_send_round_trips_over_loopback_fixture() {
    let (adapter, server) = loopback(vec![Script::Respond(send_ok())]);

    let receipt = adapter
        .send(&text_only_message("-1001234567890", "fixture ping", None))
        .unwrap();
    assert_eq!(
        receipt,
        MessageRef {
            platform: "telegram".into(),
            chat: "-1001234567890".into(),
            message_id: "4242".into(),
        }
    );

    let seen = server.join().unwrap();
    assert_eq!(seen.len(), 1);
    assert!(
        seen[0].starts_with("POST /bot"),
        "request line: {}",
        seen[0]
    );
    assert!(seen[0].contains("/sendMessage"));
    assert!(seen[0].contains(r#""text":"fixture ping""#));
    assert!(seen[0].contains(r#""chat_id":-1001234567890"#));
}

/// V37 task 372: a real receive round trip — long-poll `getUpdates` over
/// the loopback, envelope parsed, updates normalized to [`InboundMessage`].
#[test]
fn v37_372_receive_round_trips_over_loopback_fixture() {
    let (adapter, server) = loopback(vec![Script::Respond(ScriptedResponse {
        status: 200,
        reason: "OK",
        body: r#"{"ok":true,"result":[{"update_id":9001,"message":{"message_id":501,"from":{"id":42,"is_bot":false,"first_name":"Tester"},"date":1700000000,"chat":{"id":42,"type":"private"},"text":"loopback hello"}}]}"#
            .to_string(),
    })]);

    let inbound = adapter.receive(Duration::from_secs(1)).unwrap();
    assert_eq!(inbound.len(), 1);
    let m = &inbound[0];
    assert_eq!(m.platform, "telegram");
    assert_eq!(m.chat, "42");
    assert_eq!(m.message_id, "501");
    assert_eq!(m.from, "42");
    assert_eq!(m.text, "loopback hello");
    assert!(m.media.is_empty());
    assert!(m.reply.is_none());

    let seen = server.join().unwrap();
    assert_eq!(seen.len(), 1);
    assert!(seen[0].starts_with("GET /bot"), "request line: {}", seen[0]);
    assert!(seen[0].contains("/getUpdates"));
}

/// V37 task 372: the control plane — edit and delete round trip over the
/// loopback with their real method paths.
#[test]
fn v37_372_edit_and_delete_round_trip_over_loopback_fixture() {
    let (adapter, server) = loopback(vec![
        Script::Respond(ScriptedResponse {
            status: 200,
            reason: "OK",
            body: r#"{"ok":true,"result":{"message_id":4243,"chat":{"id":-1001234567890,"type":"supergroup"}}}"#
                .to_string(),
        }),
        Script::Respond(ScriptedResponse {
            status: 200,
            reason: "OK",
            body: r#"{"ok":true,"result":true}"#.to_string(),
        }),
    ]);

    let target = MessageRef {
        platform: "telegram".into(),
        chat: "-1001234567890".into(),
        message_id: "4242".into(),
    };
    let edited = adapter
        .edit(
            &target,
            &text_only_message("-1001234567890", "fixture edit", None),
        )
        .unwrap();
    assert_eq!(edited.message_id, "4243");
    adapter.delete(&target).unwrap();

    let seen = server.join().unwrap();
    assert_eq!(seen.len(), 2);
    assert!(seen[0].contains("/editMessage"));
    assert!(seen[0].contains(r#""message_id":4242"#));
    assert!(seen[1].contains("/deleteMessage"));
}

// --------------------------------------------------------------------------
// Task 373 — reconnect with bounded retries.
// --------------------------------------------------------------------------

/// V37 task 373: the adapter has no auto-reconnect — repeated failures
/// each return a fresh typed error and the adapter stays usable.
#[test]
fn v37_373_repeated_transport_failures_return_fresh_errors() {
    let (adapter, server) = loopback(vec![
        Script::Break,
        Script::Break,
        Script::Respond(send_ok()),
    ]);
    let msg = text_only_message("-1001234567890", "retry ping", None);

    let first = adapter.send(&msg).unwrap_err();
    let second = adapter.send(&msg).unwrap_err();
    assert!(matches!(first, PlatformError::Transport(_)));
    assert!(matches!(second, PlatformError::Transport(_)));

    // No state corruption: the very same adapter succeeds next.
    let third = adapter.send(&msg).unwrap();
    assert_eq!(third.message_id, "4242");
    assert_eq!(server.join().unwrap().len(), 3);
}

/// V37 task 373: the caller owns the retry policy — a bounded retry over a
/// failing-then-succeeding loopback. Exactly one request per caller
/// attempt (the adapter never retries on its own).
#[test]
fn v37_373_caller_bounded_retry_over_failing_then_succeeding_loopback() {
    let (adapter, server) = loopback(vec![
        Script::Break,
        Script::Break,
        Script::Respond(send_ok()),
    ]);
    let msg = text_only_message("-1001234567890", "retry loop", None);
    let policy = CallerRetry {
        max_attempts: 3,
        base_delay: Duration::from_millis(1),
        max_delay: Duration::from_millis(4),
    };

    let attempted = send_with_bounded_retries(&adapter, &msg, &policy);
    assert_eq!(
        attempted.outcome,
        CallerOutcome::Sent(MessageRef {
            platform: "telegram".into(),
            chat: "-1001234567890".into(),
            message_id: "4242".into(),
        })
    );
    // Backoff doubles per failure and stays capped.
    assert_eq!(
        attempted.waits,
        vec![Duration::from_millis(1), Duration::from_millis(2)]
    );
    // Exactly one request per caller attempt: the adapter never retried.
    assert_eq!(server.join().unwrap().len(), 3);
}

/// V37 task 373 (gap CLOSED): the production caller policy is built —
/// `hermes_platforms::security::RetryPolicy` (task 81), an attempt-bounded
/// exponential curve with a cap. This test now pins the real module: the
/// default policy, the doubling curve, the cap, and the attempt bound.
#[test]
fn v37_373_security_retry_policy_module_must_be_built() {
    let policy = hermes_platforms::security::RetryPolicy::default();
    assert_eq!(policy.max_attempts(), 5, "default attempt bound (task 81)");

    // The curve doubles from the 1s base and is capped at 60s: waits after
    // the 1st..6th failures, as pure decisions (no sleeping here).
    assert_eq!(policy.delay_for(0), Duration::from_secs(1));
    assert_eq!(policy.delay_for(1), Duration::from_secs(2));
    assert_eq!(policy.delay_for(2), Duration::from_secs(4));
    assert_eq!(policy.delay_for(5), Duration::from_secs(32));
    assert_eq!(
        policy.delay_for(6),
        Duration::from_secs(60),
        "the curve is capped at the 60s max delay"
    );
    assert_eq!(
        policy.delay_for(31),
        Duration::from_secs(60),
        "far-out attempts land on the cap, never overflow"
    );

    // The policy is a plain value: copyable and constructible with the
    // same field semantics via `Default` (the constructor surface shipped).
    let copied = policy;
    assert_eq!(copied.delay_for(2), policy.delay_for(2));
}

// --------------------------------------------------------------------------
// Task 374 — rate-limit handling with a typed outcome.
// --------------------------------------------------------------------------

/// V37 task 374: a scripted 429 maps to the typed
/// [`PlatformError::RateLimited`] carrying the platform's `retry_after`
/// and a fixed-backoff recommendation. The loopback adapter runs the
/// one-shot policy (see [`one_shot`]) so the 429 surfaces to the caller
/// instead of being consumed by the adapter's internal retry.
#[test]
fn v37_374_rate_limit_maps_to_typed_outcome_with_retry_after() {
    let (adapter, server) = loopback(vec![Script::Respond(rate_limited(17))]);

    let err = adapter
        .send(&text_only_message("-1001234567890", "too fast", None))
        .unwrap_err();
    match err {
        PlatformError::RateLimited {
            retry_after_secs,
            meta,
        } => {
            assert_eq!(retry_after_secs, 17);
            assert_eq!(meta.backoff, Backoff::Fixed { delay_secs: 17 });
            assert_eq!(meta.remaining, None);
            assert_eq!(meta.reset_in_secs, None);
        }
        other => panic!("expected RateLimited, got {other:?}"),
    }
    assert_eq!(server.join().unwrap().len(), 1);
}

/// V37 task 374: the caller's retry treats the platform's `retry_after`
/// as a floor on the wait, and an exhausted rate limit is a typed
/// outcome, not a tight retry loop. The loopback adapter runs the
/// one-shot policy (see [`one_shot`]) so each scripted 429 reaches the
/// caller exactly once.
#[test]
fn v37_374_caller_retry_treats_retry_after_as_the_wait_floor() {
    let (adapter, server) = loopback(vec![
        Script::Respond(rate_limited(17)),
        Script::Respond(send_ok()),
    ]);
    let policy = CallerRetry {
        max_attempts: 3,
        base_delay: Duration::from_millis(1),
        max_delay: Duration::from_millis(4),
    };

    let attempted = send_with_bounded_retries(
        &adapter,
        &text_only_message("-1001234567890", "again", None),
        &policy,
    );
    assert_eq!(
        attempted.outcome,
        CallerOutcome::Sent(MessageRef {
            platform: "telegram".into(),
            chat: "-1001234567890".into(),
            message_id: "4242".into(),
        })
    );
    // The platform's 17s floor beats the 1ms backoff.
    assert_eq!(attempted.waits, vec![Duration::from_secs(17)]);
    assert_eq!(server.join().unwrap().len(), 2);

    // An exhausted rate limit is a typed outcome: only one request when
    // the attempt bound is 1.
    let (adapter, server) = loopback(vec![Script::Respond(rate_limited(9))]);
    let policy_once = CallerRetry {
        max_attempts: 1,
        base_delay: Duration::from_millis(1),
        max_delay: Duration::from_millis(1),
    };
    let attempted = send_with_bounded_retries(
        &adapter,
        &text_only_message("-1001234567890", "once", None),
        &policy_once,
    );
    assert_eq!(
        attempted.outcome,
        CallerOutcome::RateLimitExhausted {
            attempts: 1,
            retry_after_secs: 9,
        }
    );
    assert!(attempted.waits.is_empty());
    assert_eq!(server.join().unwrap().len(), 1);
}

/// V37 task 374 (shipped internal retry): under the DEFAULT telegram
/// policy the adapter itself retries a 429 once (bounded by
/// `telegram::RetryPolicy`: 2 attempts, `retry_after` capped at the 5s
/// max delay) and never retries `Transport`. Scripted with `retry_after`
/// 0 so the internal wait is zero and the test stays fast.
#[test]
fn v37_374_adapter_retries_429_internally_under_the_default_policy() {
    let listener = TcpListener::bind((LOOPBACK_HOST, 0)).expect("bind loopback listener");
    let port = listener.local_addr().expect("loopback addr").port();
    let server = serve_scripted(
        listener,
        vec![Script::Respond(rate_limited(0)), Script::Respond(send_ok())],
    );
    // DEFAULT retry policy: no with_retry_policy override.
    let adapter =
        TelegramAdapter::with_base_url(LOOPBACK_TOKEN, format!("http://{LOOPBACK_HOST}:{port}"));
    let msg = text_only_message("-1001234567890", "internal 429", None);

    // The caller sees SUCCESS on the first call: the adapter consumed the
    // 429 and delivered on its second internal attempt.
    let receipt = adapter
        .send(&msg)
        .expect("internal retry must absorb one 429");
    assert_eq!(receipt.message_id, "4242");
    assert_eq!(
        server.join().unwrap().len(),
        2,
        "two wire hits: 429 then OK"
    );

    // Transport is NOT retried internally: a broken connection surfaces
    // after exactly one wire hit even under the default policy.
    let (adapter, server) = loopback(vec![Script::Break]);
    let err = adapter
        .send(&text_only_message(
            "-1001234567890",
            "no transport retry",
            None,
        ))
        .unwrap_err();
    assert!(matches!(err, PlatformError::Transport(_)));
    assert_eq!(
        server.join().unwrap().len(),
        1,
        "transport is caller-retried only"
    );
}

// --------------------------------------------------------------------------
// Task 375 — message-size caps with a typed error.
// --------------------------------------------------------------------------

/// V37 task 375 (current behavior): the adapter has no length gate — an
/// over-cap text fires as a normal request. Pinned so the future gate
/// shows up as a behavior change here.
#[test]
fn v37_375_oversized_text_fires_unchanged_today_no_length_gate() {
    let (adapter, server) = loopback(vec![Script::Respond(send_ok())]);

    let huge = "x".repeat(50_000); // 12x telegram's 4096-char sendMessage cap
    let receipt = adapter
        .send(&text_only_message("-1001234567890", &huge, None))
        .unwrap();
    assert_eq!(receipt.message_id, "4242");

    let seen = server.join().unwrap();
    assert_eq!(seen.len(), 1);
    assert!(
        seen[0].contains(huge.as_str()),
        "the full body must cross the wire"
    );
}

/// V37 task 375 (gap CLOSED at the security layer, still unwired in the
/// adapter): `security::check_message_size` exists — the pure pre-send /
/// pre-receive gate returning `PlatformError::InvalidInput` for over-cap
/// payloads (1 MiB both directions, task 87). Pinned live here; the
/// ADAPTER send path still does not call it (pinned by
/// `v37_375_oversized_text_fires_unchanged_today_no_length_gate`), so
/// wiring the gate into the adapters remains the open residual.
#[test]
fn v37_375_message_size_cap_must_be_built() {
    use hermes_platforms::{
        check_message_size, MAX_INBOUND_MESSAGE_BYTES, MAX_OUTBOUND_MESSAGE_BYTES,
    };

    // The caps are 1 MiB in both directions.
    assert_eq!(MAX_INBOUND_MESSAGE_BYTES, 1_048_576);
    assert_eq!(MAX_OUTBOUND_MESSAGE_BYTES, 1_048_576);

    // Under the cap: Ok, both directions.
    assert!(check_message_size(0, "outbound").is_ok());
    assert!(check_message_size(MAX_OUTBOUND_MESSAGE_BYTES, "outbound").is_ok());
    assert!(check_message_size(MAX_INBOUND_MESSAGE_BYTES, "inbound").is_ok());

    // Over the cap: typed InvalidInput naming the direction and the cap.
    let err = check_message_size(MAX_OUTBOUND_MESSAGE_BYTES + 1, "outbound").unwrap_err();
    match err {
        PlatformError::InvalidInput(msg) => {
            assert!(msg.contains("outbound"), "names the direction: {msg}");
            assert!(
                msg.contains("1048576") || msg.contains("1 MiB") || msg.contains("max"),
                "names the bound: {msg}"
            );
        }
        other => panic!("expected InvalidInput, got {other:?}"),
    }
    assert!(check_message_size(MAX_INBOUND_MESSAGE_BYTES + 1, "inbound").is_err());
}

// --------------------------------------------------------------------------
// Task 376 — the platform wave-two table.
// --------------------------------------------------------------------------

/// Adapter-body state per platform, as of this wave.
#[derive(Debug, Clone, Copy, PartialEq)]
enum AdapterState {
    /// Register entry only; the adapter body is a future row.
    EntryOnly,
    /// A real adapter body exists: telegram's blocking Bot API client.
    BlockingBotApi,
    /// A real adapter body exists as its own module (`src/{discord,matrix,
    /// slack}.rs`) while the `platforms/*` row stays a register entry.
    BlockingRestApi,
}

/// Which platforms carry a real adapter body module besides telegram.
const REST_BODY_PLATFORMS: &[&str] = &["discord", "matrix", "slack"];

/// V37 task 376: the platform wave-two table, snapshotted. One row per
/// package entry in `src/platforms/mod.rs`; the state column records
/// whether a real adapter body exists behind the entry.
/// One row of the wave-two capability table.
type Wave2Row = (&'static str, fn(&dyn PluginCtx), AdapterState);

const WAVE2_TABLE: &[Wave2Row] = &[
    (
        platforms::a2a::PLATFORM_NAME,
        platforms::a2a::register,
        AdapterState::EntryOnly,
    ),
    (
        platforms::buzz::PLATFORM_NAME,
        platforms::buzz::register,
        AdapterState::EntryOnly,
    ),
    (
        platforms::dingtalk::PLATFORM_NAME,
        platforms::dingtalk::register,
        AdapterState::EntryOnly,
    ),
    (
        platforms::discord::PLATFORM_NAME,
        platforms::discord::register,
        AdapterState::BlockingRestApi,
    ),
    (
        platforms::email::PLATFORM_NAME,
        platforms::email::register,
        AdapterState::EntryOnly,
    ),
    (
        platforms::feishu::PLATFORM_NAME,
        platforms::feishu::register,
        AdapterState::EntryOnly,
    ),
    (
        platforms::google_chat::PLATFORM_NAME,
        platforms::google_chat::register,
        AdapterState::EntryOnly,
    ),
    (
        platforms::homeassistant::PLATFORM_NAME,
        platforms::homeassistant::register,
        AdapterState::EntryOnly,
    ),
    (
        platforms::irc::PLATFORM_NAME,
        platforms::irc::register,
        AdapterState::EntryOnly,
    ),
    (
        platforms::line::PLATFORM_NAME,
        platforms::line::register,
        AdapterState::EntryOnly,
    ),
    (
        platforms::matrix::PLATFORM_NAME,
        platforms::matrix::register,
        AdapterState::BlockingRestApi,
    ),
    (
        platforms::mattermost::PLATFORM_NAME,
        platforms::mattermost::register,
        AdapterState::EntryOnly,
    ),
    (
        platforms::ntfy::PLATFORM_NAME,
        platforms::ntfy::register,
        AdapterState::EntryOnly,
    ),
    (
        platforms::photon::PLATFORM_NAME,
        platforms::photon::register,
        AdapterState::EntryOnly,
    ),
    (
        platforms::raft::PLATFORM_NAME,
        platforms::raft::register,
        AdapterState::EntryOnly,
    ),
    (
        platforms::simplex::PLATFORM_NAME,
        platforms::simplex::register,
        AdapterState::EntryOnly,
    ),
    (
        platforms::slack::PLATFORM_NAME,
        platforms::slack::register,
        AdapterState::BlockingRestApi,
    ),
    (
        platforms::sms::PLATFORM_NAME,
        platforms::sms::register,
        AdapterState::EntryOnly,
    ),
    (
        platforms::teams::PLATFORM_NAME,
        platforms::teams::register,
        AdapterState::EntryOnly,
    ),
    (
        platforms::telegram::PLATFORM_NAME,
        platforms::telegram::register,
        AdapterState::BlockingBotApi,
    ),
    (
        platforms::wecom::PLATFORM_NAME,
        platforms::wecom::register,
        AdapterState::EntryOnly,
    ),
    (
        platforms::whatsapp::PLATFORM_NAME,
        platforms::whatsapp::register,
        AdapterState::EntryOnly,
    ),
];

/// V37 task 376: the snapshot matches the crate surface — every row's
/// entry registers exactly once under the row's name, and the state
/// column matches what the crate actually provides.
#[test]
fn v37_376_wave_two_table_matches_the_crate_surface() {
    assert_eq!(WAVE2_TABLE.len(), 22);
    let mut names: Vec<&str> = WAVE2_TABLE.iter().map(|&(name, _, _)| name).collect();
    names.sort_unstable();
    names.dedup();
    assert_eq!(
        names.len(),
        22,
        "platform names must be unique in the table"
    );

    for &(name, register, state) in WAVE2_TABLE {
        let ctx = RecordingCtx::default();
        register(&ctx);
        let regs = ctx.registrations.lock().unwrap();
        assert_eq!(regs.len(), 1, "entry {name} registers exactly once");
        assert_eq!(regs[0].name, name);
        match state {
            AdapterState::EntryOnly => {
                assert!(
                    !REST_BODY_PLATFORMS.contains(&name) && name != "telegram",
                    "{name}: an entry-only row must not carry an adapter body module"
                );
            }
            AdapterState::BlockingBotApi => {
                assert_eq!(
                    name, "telegram",
                    "the blocking Bot API body belongs to telegram only"
                );
            }
            AdapterState::BlockingRestApi => {
                assert!(
                    REST_BODY_PLATFORMS.contains(&name),
                    "{name}: the REST-body state is reserved for {REST_BODY_PLATFORMS:?}"
                );
            }
        }
    }
}

// --------------------------------------------------------------------------
// Task 377 — no adapter claims support without a real caller.
// --------------------------------------------------------------------------

/// V37 task 377: no adapter claims support without a real caller — the 22
/// entries record intent only; a fresh registry answers `NotFound` naming
/// each platform, and a name becomes claimable only when a caller
/// registers a real adapter under it.
#[test]
fn v37_377_no_adapter_claims_support_without_a_real_caller() {
    let mut registry = AdapterRegistry::new();

    for &(name, register, _) in WAVE2_TABLE {
        // The entry registers intent; the registry does not grow.
        register(&RecordingCtx::default());
        assert!(
            matches!(registry.get(name), Err(PlatformError::NotFound(m)) if m.contains(name)),
            "platform {name} must not be claimable from a fresh registry"
        );
    }
    assert!(
        registry.is_empty(),
        "no adapter may appear from entry registration alone"
    );

    // A real caller registering a real adapter makes exactly that name
    // claimable — and nothing else.
    registry
        .register(Box::new(SurfaceAdapter::new("wave2-surface")))
        .unwrap();
    assert!(registry.get("wave2-surface").is_ok());
    for &(name, _, _) in WAVE2_TABLE {
        assert!(
            matches!(registry.get(name), Err(PlatformError::NotFound(m)) if m.contains(name)),
            "platform {name} must stay unclaimed"
        );
    }
}

/// V37 task 377 (shipped truth): `upload_media` REFUSES standalone
/// uploads with a typed `InvalidInput` naming attach-to-send — the Bot
/// API has no standalone upload method, so there is no MediaId producer
/// to fake. Media support has a REAL caller path instead: media attached
/// to `send()` goes out as a real multipart POST to
/// `sendPhoto`/`sendAudio`/`sendVideo`/`sendDocument` — pinned live over
/// the loopback below.
#[test]
fn v37_377_telegram_media_upload_gap_must_be_built() {
    // 1. The standalone surface is a typed refusal, before any I/O.
    let adapter =
        TelegramAdapter::with_base_url(LOOPBACK_TOKEN, format!("http://{LOOPBACK_HOST}:1"));
    let err = adapter
        .upload_media(&MediaUpload {
            kind: MediaKind::Image,
            data: vec![0x89],
            filename: "refused.png".into(),
        })
        .unwrap_err();
    match err {
        PlatformError::InvalidInput(msg) => {
            assert!(
                msg.contains("no standalone media upload"),
                "the refusal names the missing method: {msg}"
            );
            assert!(
                msg.contains("attach media to send()"),
                "the refusal names the real path: {msg}"
            );
        }
        other => panic!("expected the typed upload refusal, got {other:?}"),
    }

    // 2. The wired path: one attached image goes out as a real multipart
    // sendPhoto over the loopback — chat_id part, photo part with the
    // filename, and the attachment bytes all cross the wire.
    let (adapter, server) = loopback(vec![Script::Respond(send_ok())]);
    let mut msg = text_only_message("-1001234567890", "multipart caption", None);
    msg.media.push(MediaUpload {
        kind: MediaKind::Image,
        data: b"png-fixture-bytes".to_vec(),
        filename: "fixture.png".into(),
    });
    let receipt = adapter.send(&msg).expect("multipart send must deliver");
    assert_eq!(receipt.message_id, "4242");

    let seen = server.join().unwrap();
    assert_eq!(seen.len(), 1);
    assert!(
        seen[0].contains("/sendPhoto"),
        "attached media uses the real sendPhoto method: {}",
        seen[0].lines().next().unwrap_or("")
    );
    assert!(
        seen[0].contains("multipart/form-data; boundary="),
        "the request is a real multipart body"
    );
    assert!(seen[0].contains(r#"name="chat_id""#));
    assert!(seen[0].contains("-1001234567890"));
    assert!(seen[0].contains(r#"name="photo""#));
    assert!(seen[0].contains(r#"filename="fixture.png""#));
    assert!(
        seen[0].contains("png-fixture-bytes"),
        "the bytes cross the wire"
    );
    assert!(
        seen[0].contains("multipart caption"),
        "the caption rides along"
    );
}

// --------------------------------------------------------------------------
// Task 378 — no-double audit over the adapter sources.
// --------------------------------------------------------------------------

/// The adapter sources this wave audits: the contract, the one adapter
/// body, and every platform entry.
const AUDIT_FILES: &[&str] = &[
    "src/lib.rs",
    "src/adapter.rs",
    "src/telegram.rs",
    "src/platforms/mod.rs",
    "src/platforms/a2a.rs",
    "src/platforms/buzz.rs",
    "src/platforms/dingtalk.rs",
    "src/platforms/discord.rs",
    "src/platforms/email.rs",
    "src/platforms/feishu.rs",
    "src/platforms/google_chat.rs",
    "src/platforms/homeassistant.rs",
    "src/platforms/irc.rs",
    "src/platforms/line.rs",
    "src/platforms/matrix.rs",
    "src/platforms/mattermost.rs",
    "src/platforms/ntfy.rs",
    "src/platforms/photon.rs",
    "src/platforms/raft.rs",
    "src/platforms/simplex.rs",
    "src/platforms/slack.rs",
    "src/platforms/sms.rs",
    "src/platforms/teams.rs",
    "src/platforms/telegram.rs",
    "src/platforms/wecom.rs",
    "src/platforms/whatsapp.rs",
];

/// Needle word set for the audit — built via `concat!` so this file never
/// carries the raw words and stays scannable by other crates' audits.
const AUDIT_NEEDLES: &[&str] = &[
    concat!("mo", "ck"),
    concat!("st", "ub"),
    concat!("to", "do"),
    concat!("fi", "xme"),
    concat!("unimp", "lemented"),
    concat!("place", "holder"),
    concat!("fa", "ke"),
];

/// V37 task 378: no-double audit over the adapter sources — every audited
/// file exists, is non-empty, and carries no test-double markers outside
/// whole-line comments. (Inline comment trails after code are still
/// scanned; the audit is deliberately over-strict that way.)
#[test]
fn v37_378_no_double_audit_over_adapter_sources() {
    let manifest = env!("CARGO_MANIFEST_DIR");

    // Every platform entry in the table has an audited source file.
    for &(name, _, _) in WAVE2_TABLE {
        let entry_file = format!("src/platforms/{name}.rs");
        assert!(
            AUDIT_FILES.contains(&entry_file.as_str()),
            "audit list is missing the source for platform {name}"
        );
    }

    for rel in AUDIT_FILES {
        let path = Path::new(manifest).join(rel);
        let source =
            fs::read_to_string(&path).unwrap_or_else(|e| panic!("audit: cannot read {rel}: {e}"));
        assert!(!source.trim().is_empty(), "audit: {rel} is empty");
        for (line_no, line) in source.lines().enumerate() {
            let trimmed = line.trim_start();
            if trimmed.starts_with("//") {
                continue; // whole-line comments are skipped per the task
            }
            let lower = line.to_lowercase();
            for needle in AUDIT_NEEDLES {
                assert!(
                    !lower.contains(needle),
                    "audit: {rel}:{} carries {needle} outside a whole-line comment",
                    line_no + 1
                );
            }
        }
    }
}

// --------------------------------------------------------------------------
// Task 379 — secret scan over the platform fixtures.
// --------------------------------------------------------------------------

/// Known credential prefixes that must never appear in a fixture.
const SECRET_PREFIXES: &[&str] = &[
    "xoxb-",
    "xoxp-",
    "xoxa-",
    "xoxs-",
    "xoxr-",
    "xapp-",
    "ghp_",
    "gho_",
    "ghu_",
    "ghs_",
    "ghr_",
    "github_pat_",
    "AKIA",
    "ASIA",
    "AIza",
    "ya29.",
    "hooks.slack.com/services/",
];

/// Keys that must never carry a non-empty value in a fixture.
const SECRET_KEYS: &[&str] = &[
    "\"token\"",
    "\"password\"",
    "\"passphrase\"",
    "\"secret\"",
    "\"authorization\"",
    "\"api_key\"",
    "\"api-key\"",
];

/// V37 task 379: the platform fixtures stay free of secret-shaped
/// strings — known credential prefixes, telegram bot-token shape
/// (digits, colon, 30+ token chars), long mixed alnum runs, and
/// secret-named keys with values.
#[test]
fn v37_379_platform_fixtures_carry_no_secret_shaped_strings() {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures");
    let mut scanned = 0;
    for entry in fs::read_dir(&fixtures).expect("list fixtures dir") {
        let path = entry.expect("fixture entry").path();
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        scanned += 1;
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("?")
            .to_string();
        let text = fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("secret scan: cannot read {name}: {e}"));

        for prefix in SECRET_PREFIXES {
            assert!(
                !text.contains(prefix),
                "secret scan: {name} carries credential prefix {prefix}"
            );
        }
        assert!(
            !looks_like_bot_token(&text),
            "secret scan: {name} carries a telegram bot-token shaped string"
        );
        assert!(
            !has_long_mixed_alnum_run(&text, 40),
            "secret scan: {name} carries a long mixed alnum run"
        );
        for key in SECRET_KEYS {
            assert!(
                !has_secret_shaped_key(&text, key),
                "secret scan: {name} sets secret-named key {key} with a value"
            );
        }
    }
    assert!(
        scanned >= 3,
        "expected the telegram fixtures to be present, scanned {scanned}"
    );
}

/// Telegram bot-token shape: 7+ digits, a colon, then 30+ token chars.
fn looks_like_bot_token(text: &str) -> bool {
    let bytes = text.as_bytes();
    for i in 0..bytes.len() {
        if bytes[i] != b':' {
            continue;
        }
        let digit_run = bytes[..i]
            .iter()
            .rev()
            .take_while(|b| b.is_ascii_digit())
            .count();
        if digit_run < 7 {
            continue;
        }
        let token_run = bytes[i + 1..]
            .iter()
            .take_while(|b| b.is_ascii_alphanumeric() || **b == b'_' || **b == b'-')
            .count();
        if token_run >= 30 {
            return true;
        }
    }
    false
}

/// A run of 40+ mixed alnum chars — the generic credential shape.
fn has_long_mixed_alnum_run(text: &str, min: usize) -> bool {
    text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == '.'))
        .any(|run| {
            run.len() >= min
                && run.chars().any(|c| c.is_ascii_digit())
                && run.chars().any(|c| c.is_ascii_alphabetic())
        })
}

/// A `"<secret-key>": <non-empty value>` pair in raw JSON text.
fn has_secret_shaped_key(text: &str, key: &str) -> bool {
    let mut from = 0;
    while let Some(pos) = text[from..].find(key) {
        let at = from + pos;
        let after = text[at + key.len()..].trim_start();
        if let Some(rest) = after.strip_prefix(':') {
            let value = rest.trim_start();
            let empty = value.is_empty()
                || value.starts_with("null")
                || value.starts_with("\"\"")
                || value.starts_with("0")
                || value.starts_with("[]")
                || value.starts_with("{}");
            if !empty {
                return true;
            }
        }
        from = at + key.len();
    }
    false
}
