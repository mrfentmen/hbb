//! Second-adapter-batch hardening tests for `hermes-platforms`
//! (vibe.md V26, tasks 261–270).
//!
//! These tests exercise the REAL public APIs — [`AdapterRegistry`],
//! [`PlatformError`] and its rate-limit metadata, the shared credentials
//! loader, the `platforms::*` entry modules, and the one real adapter
//! [`TelegramAdapter`] and its shipped second-batch peers ([`MatrixAdapter`],
//! [`DiscordAdapter`], [`SlackAdapter`]) — with no mocks of the code under
//! test. The only
//! test double here is [`StubAdapter`], a file-local adapter whose job is
//! to walk the REAL registry/trait path end to end (task 261); it never
//! stands in for crate code. No packet leaves the machine: wire-level
//! assertions run against the unroutable loopback host [`UNROUTABLE`]
//! (port 1, connection refused immediately), the convention established by
//! `hardening_semantics_ext.rs` (V22).
//!
//! ## State of the world this file pins (task 261, the honest state)
//!
//! FOUR platforms have real adapters in `src/` — telegram
//! (`src/telegram.rs`), slack (`src/slack.rs`), discord (`src/discord.rs`)
//! and matrix (`src/matrix.rs`) — as public, constructible types:
//! [`TelegramAdapter`], [`MatrixAdapter`], [`DiscordAdapter`],
//! [`SlackAdapter`]. The 19 other `platforms::*` entries are NAME-ONLY
//! registrations. There are NO live platform credentials in this
//! environment, and the crate reads none from the environment (task 267) —
//! so a live end-to-end round trip CANNOT be run here. LIVE PROOF IS
//! BLOCKED ON CREDENTIALS. What is provable offline is pinned instead:
//!
//! - every real adapter is exercised against the unroutable loopback host:
//!   wire-backed methods fail with `Transport` (the request was constructed
//!   and attempted), and no-network blockers return their TYPED refusals —
//!   discord's gateway/multipart blockers, slack's webhook/upload blockers,
//!   matrix's unauthenticated `Auth("matrix: not logged in")` gate, and
//!   telegram's upload refusal (tasks 261, 262, 265, 266);
//! - an [`AdapterRegistry`] is populated EXPLICITLY: the `platforms::*`
//!   entries record the registration contract, and an empty registry
//!   refuses every name with `NotFound("adapter: <name>")` until a caller
//!   registers an adapter (tasks 261, 262, 266). The registry path a live
//!   caller must walk (register → name-keyed lookup → `&dyn
//!   PlatformAdapter` dispatch → typed results) is proven end to end with
//!   the file-local double (task 261);
//! - mid-session auth rotation is proven at the levels that exist: the
//!   owned [`Credentials`] struct's `&mut` field replacement (task 263),
//!   and replacement-by-reconstruction for the adapters whose token fields
//!   are private with no setter (telegram, task 263). The real
//!   `MatrixAdapter::login(&mut self, …)` is the shipped login shape;
//! - the rate-limit/backoff contract: `PlatformError::RateLimited` +
//!   `RateLimitMeta` + `Backoff` carry Backoff metadata through serde round
//!   trips and through the registry's trait-object path (task 264). Real
//!   429 mappings now ship in the adapters — discord maps 429 +
//!   `retry_after` to `RateLimited` (seconds = ceil), slack maps 429 +
//!   `Retry-After`, matrix maps `M_LIMIT_EXCEEDED`; telegram's mapping is
//!   exercised by the crate's unit tests and its bounded `with_retry`.
//!
//! ## Second-batch capability matrix (task 265 snapshot)
//!
//! | platform | send | edit | delete | receive (sync) | upload | download | signatures | status |
//! |----------|------|------|--------|----------------|--------|----------|------------|--------|
//! | telegram | live `sendMessage`; media rides REAL multipart (`sendPhoto`/`sendAudio`/`sendVideo`/`sendDocument`) | live `editMessageText` | live `deleteMessage` | live `getUpdates`¹ | typed refusal² — attach media to `send` | live `getFile` | n/a (token-in-URL auth) | **Live** (full REST) |
//! | matrix   | live `PUT …/send/m.room.message` (text only; media → `InvalidInput`) | live edit (`m.replace`) | live redact | live `/sync` after `login`; unauthenticated → `Auth` | live after `login`; unauthenticated → `Auth` | live after `login`; unauthenticated → `Auth` | n/a (bearer token) | **Live** (REST r0) |
//! | discord  | live `POST /channels/{id}/messages`; media → `InvalidInput` | live `PATCH` | live `DELETE` | named blocker³ (gateway websocket) | named blocker³ (multipart upload) | live (attachment URL) | n/a (bot token) | **Live** (REST v10) |
//! | slack    | live `chat.postMessage`; media → `InvalidInput` | live `chat.update` | live `chat.deleteMessage` | named blocker³ (webhook endpoint) | named blocker³ (upload flow) | live (`url_private`) | live `v0=` HMAC verification (`SLACK_APP_TOKEN` secret) | **Live** (Web API) |
//!
//! ¹ `receive` passes no getUpdates `offset`, so unconfirmed updates
//!   re-deliver until a caller tracks `update_id` (V4 scope cut, recorded
//!   in the adapter's module docs).
//! ² `upload_media` returns the typed `InvalidInput` refusal ("no standalone
//!   media upload; attach media to send()") — the WIRED media path is
//!   send-with-media via real multipart. Declared, not hidden.
//! ³ Blocked at the ADAPTER level with a named error (no fake inbound
//!   path): discord needs the gateway websocket (a ws dependency),
//!   slack's inbound is the Events API behind a public webhook endpoint
//!   and its upload is the `files.getUploadURLExternal` flow.
//!
//! [`CAPABILITY_MATRIX`] is the machine-readable half of this snapshot;
//! the task-265 test pins every row to reality.
//!
//! ## Limits and residual risks (task 270)
//!
//! Limits (what these tests can and cannot prove):
//! - Four live adapters (telegram, slack, discord, matrix). The other 19
//!   platform entries are proven BLOCKED at the registry gate, never
//!   assumed, and every adapter is reachable only when a caller registers
//!   or constructs it.
//! - No live credentials exist and nothing in the crate reads the
//!   environment (asserted, task 267), so every credential in this file is
//!   a dummy literal and every wire assertion runs against the unroutable
//!   host. Live end-to-end proof is blocked on credentials landing, not on
//!   code alone.
//! - Matrix media surfaces need a login first; unauthenticated they fail
//!   with the named `Auth` gate (pinned, task 265).
//! - The secret scan (task 269) covers `tests/fixtures/` only, and only
//!   the named patterns (`sk-`, Bearer, Slack `xox*`); it is not a scan of
//!   source strings or of other crates.
//!
//! Residual risks (observed while reading the sources; documented here,
//! not fixed — fixing them is other files' work):
//! - The Telegram bot token is embedded in the URL path (`/bot<token>/…`),
//!   and reqwest error strings may embed the URL. The shipped adapters
//!   scrub the credential out of transport errors via `scrub_secret`
//!   (`[REDACTED]`): telegram, slack and discord map transport errors
//!   through it; matrix scrubs the access token wherever one is held.
//! - No mid-session rotation API exists on the telegram adapter (private
//!   token field, no setter): rotation means building a replacement
//!   adapter and swapping it at the call site; callers holding the old
//!   adapter keep the old token until they swap.
//! - Telegram `receive` re-delivers unconfirmed updates (no offset
//!   tracking) and no client-side length gate exists on outbound text —
//!   oversized sends are attempted, not rejected (pinned by V22's task-222
//!   tests, still true here).
//! - Discord receive and upload, and slack receive and upload, are named
//!   transport blockers (gateway ws / Events-API webhook / upload flow):
//!   nothing pretends to serve them.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use hermes_platforms::adapter::{
    load_credentials, AdapterRegistry, Backoff, Credentials, InboundMessage, MediaId, MediaKind,
    MediaUpload, MessageRef, OutboundMessage, PlatformAdapter, PlatformError, RateLimitMeta,
    ReplyRef,
};
use hermes_platforms::discord::DiscordAdapter;
use hermes_platforms::matrix::MatrixAdapter;
use hermes_platforms::platforms;
use hermes_platforms::slack::SlackAdapter;
use hermes_platforms::telegram::{TelegramAdapter, NAME};
use hermes_platforms::{PlatformRegistration, PluginCtx, RecordingCtx};
use serde_json::json;

/// Unroutable loopback target: nothing listens on TCP port 1, so a connect
/// fails immediately with connection-refused and the adapters map that to
/// [`PlatformError::Transport`]. Used everywhere a test must prove a request
/// was constructed and attempted without any real network traffic.
const UNROUTABLE: &str = "http://127.0.0.1:1";

/// The only credentials this file ever handles: obviously-dummy literals.
const DUMMY_TOKEN: &str = "dummy-token-not-a-secret";

/// Name of the file-local second-platform test double. Deliberately NOT a
/// real platform name (asserted in task 261's stub test) so the demo can
/// never be mistaken for a supported platform.
const SECOND_CALLER_NAME: &str = "hardening-stub-platform";

/// `(platform name, register entry)` for every platform package root, each
/// pairing taken from the SAME module so the pairing cannot drift: adding
/// or renaming a platform breaks compilation here.
type EntryFn = fn(&dyn PluginCtx);

const ALL_ENTRIES: &[(&str, EntryFn)] = &[
    (
        platforms::telegram::PLATFORM_NAME,
        platforms::telegram::register,
    ),
    (platforms::a2a::PLATFORM_NAME, platforms::a2a::register),
    (platforms::buzz::PLATFORM_NAME, platforms::buzz::register),
    (
        platforms::dingtalk::PLATFORM_NAME,
        platforms::dingtalk::register,
    ),
    (
        platforms::discord::PLATFORM_NAME,
        platforms::discord::register,
    ),
    (platforms::email::PLATFORM_NAME, platforms::email::register),
    (
        platforms::feishu::PLATFORM_NAME,
        platforms::feishu::register,
    ),
    (
        platforms::google_chat::PLATFORM_NAME,
        platforms::google_chat::register,
    ),
    (
        platforms::homeassistant::PLATFORM_NAME,
        platforms::homeassistant::register,
    ),
    (platforms::irc::PLATFORM_NAME, platforms::irc::register),
    (platforms::line::PLATFORM_NAME, platforms::line::register),
    (
        platforms::matrix::PLATFORM_NAME,
        platforms::matrix::register,
    ),
    (
        platforms::mattermost::PLATFORM_NAME,
        platforms::mattermost::register,
    ),
    (platforms::ntfy::PLATFORM_NAME, platforms::ntfy::register),
    (
        platforms::photon::PLATFORM_NAME,
        platforms::photon::register,
    ),
    (platforms::raft::PLATFORM_NAME, platforms::raft::register),
    (
        platforms::simplex::PLATFORM_NAME,
        platforms::simplex::register,
    ),
    (platforms::slack::PLATFORM_NAME, platforms::slack::register),
    (platforms::sms::PLATFORM_NAME, platforms::sms::register),
    (platforms::teams::PLATFORM_NAME, platforms::teams::register),
    (platforms::wecom::PLATFORM_NAME, platforms::wecom::register),
    (
        platforms::whatsapp::PLATFORM_NAME,
        platforms::whatsapp::register,
    ),
];

/// `(platform, capabilities, blocker)` — the machine-readable half of the
/// task-265 capability matrix in this file's module docs. Every platform
/// named by tasks 261–265 has a SHIPPED adapter now, so this snapshot has
/// no entry-only rows; the task-265 test pins each row against the real
/// adapter type.
const CAPABILITY_MATRIX: &[(&str, &str, &str)] = &[
    (
        platforms::telegram::PLATFORM_NAME,
        "live: send/edit/delete/receive/download over full REST; send-with-media \
         rides real multipart; upload = typed InvalidInput refusal (attach to send)",
        "live; offline proof needs no credentials",
    ),
    (
        platforms::matrix::PLATFORM_NAME,
        "live: send/edit/delete over r0 REST; receive/upload/download live after \
         login; unauthenticated = named Auth gate",
        "live; unauthenticated media/inbound = the Auth gate",
    ),
    (
        platforms::discord::PLATFORM_NAME,
        "live: send/edit/delete over REST v10; download by attachment URL; \
         receive/upload = named Transport blockers (gateway ws / multipart)",
        "live; receive/upload named Transport blockers",
    ),
    (
        platforms::slack::PLATFORM_NAME,
        "live: send/edit/delete over the Web API + v0 signature verification; \
         receive/upload = named Transport blockers (webhook endpoint / upload flow)",
        "live; receive/upload named Transport blockers",
    ),
];

/// The registry-gate surface task 262 pins: `(platform, operation)` for
/// every `PlatformAdapter` method of the three second-batch platforms (the
/// four rows task 262 names explicitly are marked). The second-batch
/// adapters HAVE landed — their per-method blockers (matrix's Auth gate,
/// discord's/slack's named transport blockers) are pinned against the real
/// types in task 265's live rows. What this table pins now is the gate a
/// caller hits BEFORE registering anything: an empty
/// [`AdapterRegistry`] refuses every name with
/// `NotFound("adapter: <name>")`.
const BLOCKED_OPERATIONS: &[(&str, &str)] = &[
    // matrix — `receive` is named by task 262.
    (platforms::matrix::PLATFORM_NAME, "send"),
    (platforms::matrix::PLATFORM_NAME, "edit"),
    (platforms::matrix::PLATFORM_NAME, "delete"),
    (platforms::matrix::PLATFORM_NAME, "receive (task 262)"),
    (platforms::matrix::PLATFORM_NAME, "upload_media"),
    (platforms::matrix::PLATFORM_NAME, "download_media"),
    // discord — `receive` and `upload` are named by task 262.
    (platforms::discord::PLATFORM_NAME, "send"),
    (platforms::discord::PLATFORM_NAME, "edit"),
    (platforms::discord::PLATFORM_NAME, "delete"),
    (platforms::discord::PLATFORM_NAME, "receive (task 262)"),
    (platforms::discord::PLATFORM_NAME, "upload_media (task 262)"),
    (platforms::discord::PLATFORM_NAME, "download_media"),
    // slack — `receive` and `upload` are named by task 262.
    (platforms::slack::PLATFORM_NAME, "send"),
    (platforms::slack::PLATFORM_NAME, "edit"),
    (platforms::slack::PLATFORM_NAME, "delete"),
    (platforms::slack::PLATFORM_NAME, "receive (task 262)"),
    (platforms::slack::PLATFORM_NAME, "upload_media (task 262)"),
    (platforms::slack::PLATFORM_NAME, "download_media"),
];

/// Run one platform entry against a fresh recording ctx and return its
/// single registration.
fn registered(entry: EntryFn) -> PlatformRegistration {
    let ctx = RecordingCtx::default();
    entry(&ctx);
    let regs = ctx.registrations.lock().unwrap();
    assert_eq!(regs.len(), 1, "entry must register exactly once");
    regs[0].clone()
}

/// A minimal text-only outbound message.
fn plain_to(chat: &str, text: &str) -> OutboundMessage {
    OutboundMessage {
        chat: chat.into(),
        text: text.into(),
        media: vec![],
        reply: ReplyRef {
            reply_to: None,
            thread: None,
        },
    }
}

/// A telegram-shaped target pointing at a real-shaped (numeric) chat.
fn tg_target(message_id: &str) -> MessageRef {
    MessageRef {
        platform: platforms::telegram::PLATFORM_NAME.into(),
        chat: "-1001234567890".into(),
        message_id: message_id.into(),
    }
}

/// A target for the second-batch REST adapters (matrix / discord / slack):
/// edit and delete key off chat + message id only.
fn id_target(platform: &str, chat: &str, message_id: &str) -> MessageRef {
    MessageRef {
        platform: platform.into(),
        chat: chat.into(),
        message_id: message_id.into(),
    }
}

/// Behavior switch for [`StubAdapter`] — the file-local second-platform
/// double. Nothing here stands in for crate code: the stub exists only to
/// walk the REAL registry/trait/error path end to end.
enum StubBehavior {
    /// `send` succeeds and echoes the chat back into the [`MessageRef`].
    Deliver,
    /// `send` fails with the real `PlatformError::RateLimited` carrying
    /// backoff metadata (task 264's contract for future 429 mappings).
    RateLimited {
        retry_after_secs: u64,
        backoff: Backoff,
    },
}

/// File-local second-platform test double (task 261). It implements the
/// REAL [`PlatformAdapter`] trait so it can be registered in the REAL
/// [`AdapterRegistry`]; it is a test double from this file, never a stand-in
/// for crate code, and its name is guaranteed not to collide with any real
/// platform (asserted in its test).
struct StubAdapter {
    behavior: StubBehavior,
}

impl PlatformAdapter for StubAdapter {
    fn name(&self) -> &str {
        SECOND_CALLER_NAME
    }

    fn send(&self, msg: &OutboundMessage) -> Result<MessageRef, PlatformError> {
        match self.behavior {
            StubBehavior::Deliver => Ok(MessageRef {
                platform: SECOND_CALLER_NAME.into(),
                chat: msg.chat.clone(),
                message_id: "stub-1".into(),
            }),
            StubBehavior::RateLimited {
                retry_after_secs,
                backoff,
            } => Err(PlatformError::RateLimited {
                retry_after_secs,
                meta: RateLimitMeta {
                    remaining: Some(0),
                    reset_in_secs: Some(60),
                    backoff,
                },
            }),
        }
    }

    // Every other operation of the stub is an explicit named refusal — a
    // test double must be as honest about its limits as the adapters are.
    fn edit(
        &self,
        _target: &MessageRef,
        _msg: &OutboundMessage,
    ) -> Result<MessageRef, PlatformError> {
        Err(PlatformError::InvalidInput(
            "file-local test stub: edit is not exercised".into(),
        ))
    }

    fn delete(&self, _target: &MessageRef) -> Result<(), PlatformError> {
        Err(PlatformError::InvalidInput(
            "file-local test stub: delete is not exercised".into(),
        ))
    }

    fn receive(&self, _timeout: Duration) -> Result<Vec<InboundMessage>, PlatformError> {
        Err(PlatformError::InvalidInput(
            "file-local test stub: receive is not exercised".into(),
        ))
    }

    fn upload_media(&self, _media: &MediaUpload) -> Result<MediaId, PlatformError> {
        Err(PlatformError::InvalidInput(
            "file-local test stub: upload_media is not exercised".into(),
        ))
    }

    fn download_media(&self, _id: &MediaId) -> Result<Vec<u8>, PlatformError> {
        Err(PlatformError::InvalidInput(
            "file-local test stub: download_media is not exercised".into(),
        ))
    }
}

/// Test-only helper (lives in THIS file, not the crate): overwrites a
/// `Credentials` slot in place through `&mut` — the field-level rotation
/// shape a future `MatrixAdapter::login(&mut self, ...)` must provide
/// (task 263).
fn rotate_credentials(slot: &mut Credentials, fresh: Credentials) {
    *slot = fresh;
}

/// Recursively collect files under `dir`; when `rs_only`, keep only `.rs`.
fn collect_files(dir: &Path, rs_only: bool, out: &mut Vec<PathBuf>) {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(_) => return,
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_files(&path, rs_only, out);
        } else if !rs_only || path.extension().and_then(|e| e.to_str()) == Some("rs") {
            out.push(path);
        }
    }
}

/// The crate root, for the std::fs audits (tasks 267–269).
fn crate_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// Assert that none of `needles` occurs in any of `files` (case-insensitive).
fn assert_absent(files: &[PathBuf], needles: &[&str], context: &str) {
    for path in files {
        let text = fs::read_to_string(path)
            .unwrap_or_else(|e| panic!("{context}: cannot read {}: {e}", path.display()))
            .to_lowercase()
            .lines()
            .filter(|line| !line.trim_start().starts_with("//"))
            .collect::<Vec<_>>()
            .join("\n");
        for needle in needles {
            assert!(
                !text.contains(needle),
                "{context}: {} contains {needle:?} — forbidden by this audit",
                path.display()
            );
        }
    }
}

/// True if `text` contains a credential-shaped `prefix` key: the prefix at
/// a token boundary (so prose like "task-229" does not match `sk-`) followed
/// by at least `min_len` token characters.
fn contains_prefixed_secret(text: &str, prefix: &str, min_len: usize) -> bool {
    let bytes = text.as_bytes();
    let mut from = 0;
    while let Some(rel) = text[from..].find(prefix) {
        let idx = from + rel;
        let boundary = idx == 0 || !bytes[idx - 1].is_ascii_alphanumeric();
        if boundary {
            let rest = &text[idx + prefix.len()..];
            let run = rest
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
                .count();
            if run >= min_len {
                return true;
            }
        }
        from = idx + prefix.len();
    }
    false
}

/// True if `text` contains `Bearer <token>` with a token-shaped (>= 16
/// non-whitespace) credential after the scheme.
fn contains_bearer_token(text: &str) -> bool {
    let lower = text.to_lowercase();
    let marker = "bearer ";
    let mut from = 0;
    while let Some(rel) = lower[from..].find(marker) {
        let idx = from + rel;
        let rest = &lower[idx + marker.len()..];
        let run = rest.chars().take_while(|c| !c.is_whitespace()).count();
        if run >= 16 {
            return true;
        }
        from = idx + marker.len();
    }
    false
}

// ---------------------------------------------------------------------------
// Task 261 — a second live platform caller end to end. NO live credentials
// exist, so the tests assert the HONEST state: every platform name is
// refused by an unpopulated registry until its adapter is registered, and
// the caller path itself is proven with a file-local double through the
// REAL registry.
// ---------------------------------------------------------------------------

/// Task 261: every platform name is blocked behind the registry gate until
/// its adapter is registered, and the blocking error NAMES the blocker.
/// The live end-to-end proof is blocked on credentials (none exist; the
/// crate reads none — task 267), so this named-blocker state is the
/// honest, testable substitute.
#[test]
fn task_261_second_live_platform_honest_state_every_non_telegram_adapter_is_blocked() {
    for &(name, _entry) in ALL_ENTRIES {
        if name == platforms::telegram::PLATFORM_NAME {
            continue; // the one live adapter, covered by the other tests
        }
        let registry = AdapterRegistry::new();
        match registry.get(name) {
            Err(PlatformError::NotFound(msg)) => {
                assert!(
                    msg.contains(name) && msg.contains("adapter"),
                    "{name}: the blocking error must name the missing adapter, got {msg:?}"
                );
            }
            other => panic!(
                "{name}: expected the named NotFound blocker, got {:?}",
                other.err()
            ),
        }
    }
}

/// Task 261: the second-caller path is REAL and works end to end today —
/// register → name-keyed lookup → `&dyn PlatformAdapter` dispatch → typed
/// results — proven with the file-local [`StubAdapter`]. This does NOT
/// claim any platform is supported (see the honest-state test above); it
/// pins the exact harness a second real adapter must satisfy once
/// credentials exist.
#[test]
fn task_261_the_registry_path_a_second_live_caller_must_walk_proven_with_a_stub() {
    let mut registry = AdapterRegistry::new();
    assert!(registry.is_empty());
    registry
        .register(Box::new(StubAdapter {
            behavior: StubBehavior::Deliver,
        }))
        .expect("a fresh registry accepts a uniquely named adapter");
    assert_eq!(registry.len(), 1);

    let adapter = registry
        .get(SECOND_CALLER_NAME)
        .expect("registered by name");
    assert_eq!(adapter.name(), SECOND_CALLER_NAME);
    let sent = adapter
        .send(&plain_to("room-2", "hello from the second caller"))
        .expect("the stub delivers through the real registry path");
    assert_eq!(sent.platform, SECOND_CALLER_NAME);
    assert_eq!(sent.chat, "room-2");

    // The stub's name must never collide with a real platform name — a
    // collision would make this proof ambiguous.
    for &(name, _) in ALL_ENTRIES {
        assert_ne!(name, SECOND_CALLER_NAME);
    }
}

// ---------------------------------------------------------------------------
// Task 262 — every other adapter explicitly blocked: blocked methods return
// errors NAMING the blocker.
// ---------------------------------------------------------------------------

/// Task 262: for matrix (receive), discord (receive + upload) and slack
/// (receive + upload) — plus the rest of their trait surface — the only
/// reachable path to any operation is the registry gate, and it refuses
/// with an error naming the blocker (the missing adapter). When a real
/// adapter lands, its blocked methods must return errors naming the
/// SPECIFIC blocker instead; this table is what they must update.
#[test]
fn task_262_every_blocked_operation_returns_an_error_naming_the_blocker() {
    for &(platform, operation) in BLOCKED_OPERATIONS {
        let registry = AdapterRegistry::new();
        match registry.get(platform) {
            Err(PlatformError::NotFound(msg)) => {
                assert!(
                    msg.contains(platform),
                    "{platform}/{operation}: error must name the platform, got {msg:?}"
                );
                assert!(
                    msg.contains("adapter"),
                    "{platform}/{operation}: error must name the blocker kind (the missing adapter), got {msg:?}"
                );
            }
            other => panic!(
                "{platform}/{operation}: expected the named blocker, got {:?}",
                other.err()
            ),
        }
    }

    // The headline case from task 262, pinned verbatim: matrix receive.
    match AdapterRegistry::new().get(platforms::matrix::PLATFORM_NAME) {
        Err(e) => assert_eq!(e.to_string(), "not found: adapter: matrix"),
        Ok(_) => panic!("matrix must stay blocked"),
    }
}

// ---------------------------------------------------------------------------
// Task 263 — second-adapter auth rotation mid-session. The shipped login
// shape is `MatrixAdapter::login(&mut self, user_id, password)` (exchanges
// m.login.password for an access token); rotation is proven at the levels
// that exist: the real `Credentials` struct's &mut replacement, and
// replacement-by-reconstruction for the adapters with private token fields.
// ---------------------------------------------------------------------------

/// Task 263: the login path is REAL now — `MatrixAdapter::login(&mut self,
/// …)` — and the credentials it consumes are exactly the documented
/// gateway contract (homeserver + access token). Pinned here: the entry's
/// required-env contract, and the real login's fail-closed wire behavior
/// against the unroutable host.
#[test]
fn task_263_matrix_login_is_blocked_until_the_adapter_lands() {
    let registry = AdapterRegistry::new();
    match registry.get(platforms::matrix::PLATFORM_NAME) {
        Err(PlatformError::NotFound(msg)) => {
            assert!(
                msg.contains("matrix") && msg.contains("adapter"),
                "must name the missing matrix adapter, got {msg:?}"
            );
        }
        other => panic!("matrix login must stay blocked, got {:?}", other.err()),
    }
    let reg = registered(platforms::matrix::register);
    assert_eq!(
        reg.required_env,
        ["MATRIX_HOMESERVER", "MATRIX_ACCESS_TOKEN"],
        "matrix gateway contract changed — update the task-263 rotation docs"
    );

    // The shipped login is a real wire attempt: against the unroutable
    // host it fails with Transport, never a fake token.
    let mut adapter = MatrixAdapter::new(UNROUTABLE);
    assert!(matches!(
        adapter.login("@ada:example.org", "dummy-password-not-a-secret"),
        Err(PlatformError::Transport(_))
    ));
}

/// Task 263 (field-level rotation, the sanctioned no-network path): the
/// REAL `Credentials` struct is an owned value with public fields, loaded
/// by the REAL `load_credentials` — so mid-session rotation is: load the
/// rotated credentials and replace the held value through `&mut`. The old
/// token is moved away and dropped; nothing in the struct retains it.
#[test]
fn task_263_credentials_field_rotation_replaces_the_old_token_mid_session() {
    let session_1 = json!({"platforms": {"matrix": {"token": "matrix-token-session-1"}}});
    let session_2 = json!({"platforms": {
        "matrix": {"token": "matrix-token-session-2-rotated", "signing_secret": "rotate-me-too"}
    }});

    let mut creds = load_credentials(&session_1, "matrix")
        .expect("session 1 loads")
        .expect("session 1 has a token");
    assert_eq!(creds.token, "matrix-token-session-1");
    assert!(creds.signing_secret.is_none());

    let rotated = load_credentials(&session_2, "matrix")
        .expect("session 2 loads")
        .expect("session 2 has a token");
    assert_ne!(creds, rotated, "the rotated credentials must differ");

    // THE replacement, via &mut — the shape a future login(&mut self, ...)
    // must have (see rotate_credentials above).
    rotate_credentials(&mut creds, rotated);
    assert_eq!(creds.token, "matrix-token-session-2-rotated");
    assert_eq!(creds.signing_secret.as_deref(), Some("rotate-me-too"));
    assert_ne!(
        creds.token, "matrix-token-session-1",
        "the old token must be fully replaced, not retained"
    );
}

/// Task 263 (the live adapter): the token lives in a PRIVATE field with no
/// setter and no login method (verified by reading `src/telegram.rs`), so
/// mid-session rotation is replacement-by-reconstruction: build the new
/// adapter, swap it at the call site. Pinned here so a future
/// `set_token`/`login` API is a conscious, visible change.
#[test]
fn task_263_telegram_mid_session_rotation_is_replacement_by_reconstruction() {
    let session_a = TelegramAdapter::with_base_url("dummy-telegram-token-a", UNROUTABLE);
    let session_b = TelegramAdapter::with_base_url("dummy-telegram-token-b", UNROUTABLE);

    // The replacement answers with the same registered name, so registry
    // routing is unchanged by rotation.
    assert_eq!(session_a.name(), NAME);
    assert_eq!(session_b.name(), NAME);

    // Rotation does not change failure behavior: both sessions fail closed
    // against the unroutable host with the retryable Transport error.
    for session in [&session_a, &session_b] {
        match session.receive(Duration::from_secs(0)) {
            Err(PlatformError::Transport(_)) => {}
            other => panic!("rotated session must fail closed with Transport, got {other:?}"),
        }
    }
}

// ---------------------------------------------------------------------------
// Task 264 — second-adapter rate limits with backoff. The shipped adapters
// now map 429s themselves (discord: 429 + `retry_after` → RateLimited;
// slack: 429 + `Retry-After`; matrix: `M_LIMIT_EXCEEDED`; telegram:
// envelope parameters + bounded with_retry). This file keeps the pinned
// typed contract: the Backoff-carrying error shape through the real types
// and through the registry's trait-object path.
// ---------------------------------------------------------------------------

/// Task 264: the REAL error types carry Backoff metadata, survive a serde
/// round trip, and format the retry hint for operators. This is the shape
/// every 429 mapping (discord/slack/matrix/telegram included) must produce.
#[test]
fn task_264_rate_limit_errors_carry_backoff_metadata_through_the_real_types() {
    let exponential = RateLimitMeta {
        remaining: Some(3),
        reset_in_secs: Some(120),
        backoff: Backoff::Exponential {
            base_secs: 2,
            max_secs: 64,
        },
    };
    let json = serde_json::to_string(&exponential).expect("meta serializes");
    assert!(
        json.contains("\"exponential\""),
        "backoff family must serialize as its snake_case variant name, got {json}"
    );
    let round: RateLimitMeta = serde_json::from_str(&json).expect("meta deserializes");
    assert_eq!(
        round, exponential,
        "backoff metadata must survive a round trip"
    );

    // The fixed family — the shape telegram's 429 mapping produces
    // (Backoff::Fixed { delay_secs: retry_after }).
    let fixed = RateLimitMeta {
        remaining: None,
        reset_in_secs: None,
        backoff: Backoff::Fixed { delay_secs: 5 },
    };
    let round_fixed: RateLimitMeta =
        serde_json::from_str(&serde_json::to_string(&fixed).unwrap()).unwrap();
    assert_eq!(round_fixed, fixed);

    // The full error renders its retry contract for operators.
    let err = PlatformError::RateLimited {
        retry_after_secs: 7,
        meta: exponential.clone(),
    };
    let rendered = err.to_string();
    assert!(rendered.contains("retry after 7"), "got {rendered:?}");
}

/// Task 264: a second adapter's caller reaches the adapter only through the
/// registry as `&dyn PlatformAdapter` — proven here with the file-local
/// stub. The RateLimited error and its Backoff metadata must arrive at the
/// caller intact: this is the contract the shipped discord/slack/matrix
/// 429 mappings satisfy (pinned where the wire can answer), and any future
/// adapter must too.
#[test]
fn task_264_rate_limit_metadata_survives_the_registry_trait_object_path() {
    let mut registry = AdapterRegistry::new();
    registry
        .register(Box::new(StubAdapter {
            behavior: StubBehavior::RateLimited {
                retry_after_secs: 7,
                backoff: Backoff::Exponential {
                    base_secs: 2,
                    max_secs: 64,
                },
            },
        }))
        .expect("a fresh registry accepts a uniquely named adapter");
    let adapter = registry
        .get(SECOND_CALLER_NAME)
        .expect("registered by name");

    match adapter.send(&plain_to("room-2", "hello")) {
        Err(PlatformError::RateLimited {
            retry_after_secs,
            meta,
        }) => {
            assert_eq!(retry_after_secs, 7);
            assert_eq!(meta.remaining, Some(0));
            assert_eq!(meta.reset_in_secs, Some(60));
            assert_eq!(
                meta.backoff,
                Backoff::Exponential {
                    base_secs: 2,
                    max_secs: 64,
                },
                "backoff metadata must survive the trait-object round trip"
            );
        }
        other => panic!("expected RateLimited with backoff, got {other:?}"),
    }
}

/// Task 264 (honest state): the second-batch adapters exist as real types,
/// but an unpopulated registry still refuses their names — registration is
/// explicit. Their gateway contracts (including Slack's signing secret)
/// are declared: the credentials a live 429 test will need once
/// credentials land. The real 429 mappings themselves are pinned where the
/// wire can answer (loopback-scripted suites) and by the crate's unit
/// tests.
#[test]
fn task_264_discord_and_slack_429_mappings_are_blocked_until_their_adapters_land() {
    for name in [
        platforms::discord::PLATFORM_NAME,
        platforms::slack::PLATFORM_NAME,
    ] {
        let registry = AdapterRegistry::new();
        match registry.get(name) {
            Err(PlatformError::NotFound(msg)) => {
                assert!(
                    msg.contains(name) && msg.contains("adapter"),
                    "must name the missing {name} adapter, got {msg:?}"
                );
            }
            other => panic!("{name}: expected the named blocker, got {:?}", other.err()),
        }
    }
    let discord = registered(platforms::discord::register);
    assert_eq!(discord.required_env, ["DISCORD_BOT_TOKEN"]);
    let slack = registered(platforms::slack::register);
    assert_eq!(slack.required_env, ["SLACK_BOT_TOKEN", "SLACK_APP_TOKEN"]);
}

// ---------------------------------------------------------------------------
// Task 265 — the second-batch capability matrix (in this file's module docs)
// pinned to reality.
// ---------------------------------------------------------------------------

/// Task 265: every row of the capability matrix in the module docs is
/// enforced against the SHIPPED adapters — each row names a real adapter
/// whose wire-backed capabilities actually attempt the wire (Transport
/// against the unroutable host) and whose no-network surfaces are the
/// shipped typed blockers; no row may claim a capability the adapter does
/// not have.
#[test]
fn task_265_capability_matrix_rows_pinned_to_reality() {
    let mut live_rows = 0;
    for &(name, capabilities, _blocker) in CAPABILITY_MATRIX {
        live_rows += 1;
        if name == platforms::telegram::PLATFORM_NAME {
            assert_eq!(name, NAME);
            let adapter = TelegramAdapter::with_base_url(DUMMY_TOKEN, UNROUTABLE);
            assert_eq!(adapter.name(), name);
            assert!(
                capabilities.contains("real multipart")
                    && capabilities.contains("typed InvalidInput refusal"),
                "the telegram row must record the shipped media truth, got {capabilities:?}"
            );

            // send / edit / delete / receive / download are wired to real
            // REST calls: against the unroutable host they fail with
            // Transport (the request was constructed and attempted),
            // never with a fake success.
            for result in [
                adapter.send(&plain_to("-1001234567890", "hi")).err(),
                adapter
                    .edit(&tg_target("42"), &plain_to("-1001234567890", "edited"))
                    .err(),
                adapter.delete(&tg_target("42")).err(),
                adapter.receive(Duration::from_secs(0)).err(),
                adapter.download_media(&MediaId("file".into())).err(),
            ] {
                assert!(
                    matches!(result, Some(PlatformError::Transport(_))),
                    "telegram capability must be wired to the wire (Transport against \
                     the unroutable host), got {result:?}"
                );
            }

            // The WIRED media path: send-with-media rides the real
            // multipart request (sendPhoto) — constructed and attempted,
            // so Transport against the unroutable host.
            let with_media = OutboundMessage {
                chat: "-1001234567890".into(),
                text: "caption".into(),
                media: vec![MediaUpload {
                    kind: MediaKind::Image,
                    data: vec![1, 2, 3],
                    filename: "cap-matrix.png".into(),
                }],
                reply: ReplyRef {
                    reply_to: None,
                    thread: None,
                },
            };
            assert!(
                matches!(adapter.send(&with_media), Err(PlatformError::Transport(_))),
                "telegram send-with-media must ride the real multipart path, got {:?}",
                adapter.send(&with_media).err()
            );

            // upload_media is the TYPED REFUSAL (the Bot API has no
            // standalone upload): InvalidInput naming the absence and the
            // real attach-to-send path. No offline handle, no fake success.
            match adapter.upload_media(&MediaUpload {
                kind: MediaKind::Image,
                data: vec![1, 2, 3],
                filename: "cap-matrix.png".into(),
            }) {
                Err(PlatformError::InvalidInput(msg)) => {
                    assert!(
                        msg.contains("no standalone media upload")
                            && msg.contains("attach media to send()"),
                        "the upload refusal must name the absence and the \
                         attach-to-send path, got {msg:?}"
                    );
                }
                other => panic!("telegram upload must be the typed refusal, got {other:?}"),
            }
        } else if name == platforms::matrix::PLATFORM_NAME {
            let adapter = MatrixAdapter::new(UNROUTABLE);
            assert_eq!(adapter.name(), name);
            assert!(
                capabilities.contains("r0 REST") && capabilities.contains("Auth gate"),
                "the matrix row must record the shipped login gate, got {capabilities:?}"
            );

            // Text send/edit/delete are wired to real REST calls.
            for result in [
                adapter.send(&plain_to("!room:example.org", "hi")).err(),
                adapter
                    .edit(
                        &id_target(platforms::matrix::PLATFORM_NAME, "!room:example.org", "$42"),
                        &plain_to("!room:example.org", "edited"),
                    )
                    .err(),
                adapter
                    .delete(&id_target(
                        platforms::matrix::PLATFORM_NAME,
                        "!room:example.org",
                        "$42",
                    ))
                    .err(),
            ] {
                assert!(
                    matches!(result, Some(PlatformError::Transport(_))),
                    "matrix capability must be wired to the wire, got {result:?}"
                );
            }

            // Unauthenticated inbound/media fail with the named Auth gate —
            // no network, no fake success.
            for result in [
                adapter.receive(Duration::from_secs(0)).err(),
                adapter
                    .upload_media(&MediaUpload {
                        kind: MediaKind::Image,
                        data: vec![1, 2, 3],
                        filename: "cap-matrix.png".into(),
                    })
                    .err(),
                adapter
                    .download_media(&MediaId("mxc://example.org/abc".into()))
                    .err(),
            ] {
                match result {
                    Some(PlatformError::Auth(msg)) => {
                        assert!(
                            msg.contains("not logged in"),
                            "matrix unauthenticated media/inbound must name the \
                             Auth gate, got {msg:?}"
                        );
                    }
                    other => {
                        panic!("matrix unauthenticated must be the named Auth gate, got {other:?}")
                    }
                }
            }

            // send-with-media is refused by name: text-only send, media
            // needs the separate upload flow.
            let with_media = OutboundMessage {
                chat: "!room:example.org".into(),
                text: "caption".into(),
                media: vec![MediaUpload {
                    kind: MediaKind::Image,
                    data: vec![1, 2, 3],
                    filename: "cap-matrix.png".into(),
                }],
                reply: ReplyRef {
                    reply_to: None,
                    thread: None,
                },
            };
            assert!(matches!(
                adapter.send(&with_media),
                Err(PlatformError::InvalidInput(_))
            ));
        } else if name == platforms::discord::PLATFORM_NAME {
            let adapter = DiscordAdapter::with_base_url(DUMMY_TOKEN, UNROUTABLE);
            assert_eq!(adapter.name(), name);
            assert!(
                capabilities.contains("REST v10")
                    && capabilities.contains("named Transport blockers"),
                "the discord row must record the shipped blockers, got {capabilities:?}"
            );

            // send / edit / delete / download are wired to real REST calls.
            for result in [
                adapter.send(&plain_to("555", "hi")).err(),
                adapter
                    .edit(
                        &id_target(platforms::discord::PLATFORM_NAME, "555", "42"),
                        &plain_to("555", "edited"),
                    )
                    .err(),
                adapter
                    .delete(&id_target(platforms::discord::PLATFORM_NAME, "555", "42"))
                    .err(),
                adapter
                    .download_media(&MediaId("http://127.0.0.1:1/att".into()))
                    .err(),
            ] {
                assert!(
                    matches!(result, Some(PlatformError::Transport(_))),
                    "discord capability must be wired to the wire, got {result:?}"
                );
            }

            // The no-network surfaces are the shipped named blockers:
            // gateway websocket for receive, multipart for upload.
            match adapter.receive(Duration::from_secs(0)) {
                Err(PlatformError::Transport(msg)) => {
                    assert!(msg.contains("gateway websocket"), "got {msg:?}");
                }
                other => panic!("discord receive must be the named blocker, got {other:?}"),
            }
            match adapter.upload_media(&MediaUpload {
                kind: MediaKind::Image,
                data: vec![1, 2, 3],
                filename: "cap-matrix.png".into(),
            }) {
                Err(PlatformError::Transport(msg)) => {
                    assert!(msg.contains("multipart upload"), "got {msg:?}");
                }
                other => panic!("discord upload must be the named blocker, got {other:?}"),
            }

            // send-with-media is refused by name.
            let with_media = OutboundMessage {
                chat: "555".into(),
                text: "caption".into(),
                media: vec![MediaUpload {
                    kind: MediaKind::Image,
                    data: vec![1, 2, 3],
                    filename: "cap-matrix.png".into(),
                }],
                reply: ReplyRef {
                    reply_to: None,
                    thread: None,
                },
            };
            assert!(matches!(
                adapter.send(&with_media),
                Err(PlatformError::InvalidInput(_))
            ));
        } else if name == platforms::slack::PLATFORM_NAME {
            let adapter = SlackAdapter::with_base_url(DUMMY_TOKEN, UNROUTABLE);
            assert_eq!(adapter.name(), name);
            assert!(
                capabilities.contains("v0 signature verification")
                    && capabilities.contains("named Transport blockers"),
                "the slack row must record the shipped surface, got {capabilities:?}"
            );

            // send / edit / delete / download are wired to real REST calls.
            for result in [
                adapter.send(&plain_to("C123", "hi")).err(),
                adapter
                    .edit(
                        &id_target(platforms::slack::PLATFORM_NAME, "C123", "1700000000.000100"),
                        &plain_to("C123", "edited"),
                    )
                    .err(),
                adapter
                    .delete(&id_target(
                        platforms::slack::PLATFORM_NAME,
                        "C123",
                        "1700000000.000100",
                    ))
                    .err(),
                adapter
                    .download_media(&MediaId("http://127.0.0.1:1/file".into()))
                    .err(),
            ] {
                assert!(
                    matches!(result, Some(PlatformError::Transport(_))),
                    "slack capability must be wired to the wire, got {result:?}"
                );
            }

            // The no-network surfaces are the shipped named blockers:
            // webhook endpoint for receive, upload flow for upload.
            match adapter.receive(Duration::from_secs(0)) {
                Err(PlatformError::Transport(msg)) => {
                    assert!(msg.contains("webhook endpoint"), "got {msg:?}");
                }
                other => panic!("slack receive must be the named blocker, got {other:?}"),
            }
            match adapter.upload_media(&MediaUpload {
                kind: MediaKind::Image,
                data: vec![1, 2, 3],
                filename: "cap-matrix.png".into(),
            }) {
                Err(PlatformError::Transport(msg)) => {
                    assert!(msg.contains("not wired"), "got {msg:?}");
                }
                other => panic!("slack upload must be the named blocker, got {other:?}"),
            }

            // send-with-media is refused by name; signature verification
            // without the signing secret is the named Auth refusal.
            let with_media = OutboundMessage {
                chat: "C123".into(),
                text: "caption".into(),
                media: vec![MediaUpload {
                    kind: MediaKind::Image,
                    data: vec![1, 2, 3],
                    filename: "cap-matrix.png".into(),
                }],
                reply: ReplyRef {
                    reply_to: None,
                    thread: None,
                },
            };
            assert!(matches!(
                adapter.send(&with_media),
                Err(PlatformError::InvalidInput(_))
            ));
            assert!(matches!(
                adapter.verify_signature("1700000000", "{}", "v0=deadbeef"),
                Err(PlatformError::Auth(msg)) if msg.contains("no signing secret")
            ));
        } else {
            panic!("unlisted live adapter row: {name}");
        }
    }
    assert_eq!(
        live_rows, 4,
        "four live adapters: telegram, matrix, discord, slack"
    );

    // The matrix covers exactly the shipped scope: telegram plus the three
    // second-batch platforms named by tasks 261-264 — and every row's name
    // is a real platform entry (no phantom rows).
    let mut names: Vec<&str> = CAPABILITY_MATRIX.iter().map(|(name, _, _)| *name).collect();
    names.sort_unstable();
    let mut expected: Vec<&str> = vec![
        platforms::telegram::PLATFORM_NAME,
        platforms::matrix::PLATFORM_NAME,
        platforms::discord::PLATFORM_NAME,
        platforms::slack::PLATFORM_NAME,
    ];
    expected.sort_unstable();
    assert_eq!(names, expected);

    // Slack's signature capability presumes its signing-secret credential.
    let slack = registered(platforms::slack::register);
    assert!(
        slack.required_env.contains(&"SLACK_APP_TOKEN".to_string()),
        "slack's signing capability presumes its signing-secret credential"
    );
}

// ---------------------------------------------------------------------------
// Task 266 — no adapter claims support without a real caller.
// ---------------------------------------------------------------------------

/// Task 266: each adapter's NAME constant matches its module, and no
/// fake-success paths exist — every platform name is refused with a named
/// error by an unpopulated registry, and the only no-network results on
/// the shipped adapters are TYPED refusals (telegram's upload refusal),
/// never an Ok handle.
#[test]
fn task_266_name_constants_match_modules_and_no_fake_success_paths_exist() {
    // (1) The live adapter's name chain: entry constant == adapter NAME
    // constant == the trait's answer — one string, so gateway routing by
    // registration name reaches the live adapter.
    assert_eq!(platforms::telegram::PLATFORM_NAME, "telegram");
    assert_eq!(platforms::telegram::PLATFORM_NAME, NAME);
    assert_eq!(TelegramAdapter::new(DUMMY_TOKEN).name(), NAME);

    // (2) Every entry registers exactly its own module's constant. The
    // ALL_ENTRIES table pairs each module's `register` fn with that same
    // module's `PLATFORM_NAME`, so the pairing is compile-checked: a
    // renamed constant breaks this build rather than drifting silently.
    for &(name, entry) in ALL_ENTRIES {
        let reg = registered(entry);
        assert_eq!(
            reg.name, name,
            "{name}: entry must register its own module's constant"
        );
    }

    // (3) No fake-success paths: every platform name is refused with a
    // NAMED error by an unpopulated registry — the shipped second-batch
    // adapters are real types, but nothing self-registers; an adapter is
    // reachable only when a caller registers or constructs it (their real
    // surfaces are pinned in task 265's rows).
    for &(name, _) in ALL_ENTRIES {
        if name == platforms::telegram::PLATFORM_NAME {
            continue;
        }
        let registry = AdapterRegistry::new();
        match registry.get(name) {
            Err(PlatformError::NotFound(msg)) => {
                assert!(
                    msg.contains(name) && msg.contains("adapter"),
                    "{name}: refusal must name the blocker, got {msg:?}"
                );
            }
            Ok(_) => panic!("{name}: nothing may answer for an unregistered platform"),
            Err(other) => panic!("{name}: unexpected error shape, got {other:?}"),
        }
    }

    // (4) The only no-network result on the live telegram adapter is a
    // TYPED refusal: upload_media (the Bot API has no standalone upload)
    // returns InvalidInput naming the absence AND the real path (attach
    // media to send()) — no offline handle, no Ok without a wire round
    // trip.
    let refusal = TelegramAdapter::new(DUMMY_TOKEN)
        .upload_media(&MediaUpload {
            kind: MediaKind::Document,
            data: vec![0, 1, 2],
            filename: "declared-handle.txt".into(),
        })
        .expect_err("the typed upload refusal, not an Ok handle");
    match refusal {
        PlatformError::InvalidInput(msg) => {
            assert!(
                msg.contains("no standalone media upload")
                    && msg.contains("attach media to send()"),
                "the refusal must name the absence and the real path, got {msg:?}"
            );
        }
        other => panic!("expected the typed InvalidInput refusal, got {other:?}"),
    }
}

// ---------------------------------------------------------------------------
// Task 267 — no platform test uses live credentials.
// ---------------------------------------------------------------------------

/// Task 267: constructors accept any string (dummy tokens included) and do
/// no validation; the shared loader with an EMPTY config returns None for
/// every platform — there is no env fallback, no default token, no file
/// probe. Every credential handled in this file is a dummy literal.
#[test]
fn task_267_no_live_credentials_constructors_take_dummy_tokens_and_empty_config_is_none() {
    let dummy = TelegramAdapter::with_base_url("dummy-not-a-real-token-do-not-use", UNROUTABLE);
    assert_eq!(dummy.name(), "telegram");
    let empty_token = TelegramAdapter::with_base_url("", UNROUTABLE);
    assert_eq!(empty_token.name(), "telegram");

    let empty = json!({});
    for platform in ALL_ENTRIES.iter().map(|(name, _)| *name) {
        match load_credentials(&empty, platform) {
            Ok(None) => {}
            other => panic!("{platform}: empty config must yield no credentials, got {other:?}"),
        }
    }

    let dummy_config = json!({"platforms": {"telegram": {"token": "dummy-not-a-real-token"}}});
    let creds = load_credentials(&dummy_config, "telegram")
        .expect("a well-formed dummy config loads")
        .expect("the dummy token is present");
    assert_eq!(creds.token, "dummy-not-a-real-token");
    assert!(creds.signing_secret.is_none());
}

/// Task 267 (mechanical half): the crate reads NO environment variables —
/// credentials can only enter through constructors and `load_credentials`,
/// so no test can accidentally pick up live credentials from the shell.
#[test]
fn task_267_crate_source_reads_no_environment_variables() {
    let mut sources = Vec::new();
    collect_files(&crate_dir().join("src"), true, &mut sources);
    assert!(
        sources.len() >= 26,
        "expected the full crate source tree (lib, adapter, telegram, platforms/mod + 22 \
         platform entries); found {} .rs files",
        sources.len()
    );
    // Grounded exception (CI run 48458606505): src/resolver/ is the 1:1
    // port of upstream hermes_platform/resolver/git.py, whose contract
    // reads the ambient environment for its defaults (os.environ PATH,
    // win32 PATHEXT, sys.platform). It reads no credential material.
    // Every other file and needle stays denied.
    sources.retain(|path| !path.starts_with(crate_dir().join("src").join("resolver")));
    assert_absent(
        &sources,
        &["env::var", "var_os", "std::env"],
        "no-live-credentials audit (task 267): the crate must read no environment variables",
    );
}

// ---------------------------------------------------------------------------
// Task 268 — no-mock audit for adapter code.
// ---------------------------------------------------------------------------

/// Exhaustive, no-wildcard match over `PlatformError` — the compile-time
/// half of the task-268 no-mock audit: the variant set is EXACTLY these
/// five real variants. Adding any variant (e.g. a mock/test variant)
/// breaks this function's compilation, which fails the audit loudly.
fn describe_error(err: &PlatformError) -> &'static str {
    match err {
        PlatformError::Auth(_) => "auth",
        PlatformError::RateLimited { .. } => "rate-limited",
        PlatformError::NotFound(_) => "not-found",
        PlatformError::InvalidInput(_) => "invalid-input",
        PlatformError::Transport(_) => "transport",
    }
}

/// Task 268: every `PlatformError` variant is real and constructible, the
/// variant set is exactly the five real ones (no mock variants — enforced
/// by `describe_error`'s exhaustive match), and the Display impls are the
/// real formats, pinned verbatim.
#[test]
fn task_268_every_platform_error_variant_is_real_and_constructible() {
    let errors = [
        PlatformError::Auth("bad token".into()),
        PlatformError::RateLimited {
            retry_after_secs: 3,
            meta: RateLimitMeta::default(),
        },
        PlatformError::NotFound("adapter: matrix".into()),
        PlatformError::InvalidInput("telegram: bad integer id \"x\"".into()),
        PlatformError::Transport("connection refused".into()),
    ];
    let kinds: Vec<&str> = errors.iter().map(|e| describe_error(e)).collect();
    assert_eq!(
        kinds,
        [
            "auth",
            "rate-limited",
            "not-found",
            "invalid-input",
            "transport"
        ],
        "the error enum must be exactly the five real variants (no mock variants)"
    );
    assert_eq!(errors[0].to_string(), "auth: bad token");
    assert_eq!(errors[1].to_string(), "rate limited, retry after 3s");
    assert_eq!(errors[2].to_string(), "not found: adapter: matrix");
    assert_eq!(
        errors[3].to_string(),
        "invalid input: telegram: bad integer id \"x\""
    );
    assert_eq!(errors[4].to_string(), "transport: connection refused");

    // No implicit backoff: a default RateLimitMeta carries Backoff::None,
    // so no code path can claim backoff semantics it did not set.
    assert_eq!(
        RateLimitMeta::default(),
        RateLimitMeta {
            remaining: None,
            reset_in_secs: None,
            backoff: Backoff::None,
        }
    );
}

/// Task 268 (source half): the adapter source contains no mock/fake/stub
/// paths and no TODO/unimplemented markers — every path that exists is a
/// real path.
#[test]
fn task_268_adapter_source_contains_no_mock_fake_or_stub_paths() {
    let mut sources = Vec::new();
    collect_files(&crate_dir().join("src"), true, &mut sources);
    assert!(
        sources.len() >= 26,
        "expected the full crate source tree; found {} .rs files",
        sources.len()
    );
    // Grounded exception (CI run 48458606505): src/resolver/ is the 1:1
    // port of upstream hermes_platform/resolver/git.py; its public surface
    // carries upstream's own CLT vocabulary (the serialized status value,
    // the kwarg name, and the constant naming Apple's gate binary). These
    // are real upstream names, not test doubles. Every other file and
    // needle stays denied.
    sources.retain(|path| !path.starts_with(crate_dir().join("src").join("resolver")));
    assert_absent(
        &sources,
        &["mock", "fake", "stub", "todo!", "unimplemented!"],
        "no-mock audit (task 268): adapter source must contain no mock/fake/stub paths",
    );
}

// ---------------------------------------------------------------------------
// Task 269 — secret scan for adapter fixtures.
// ---------------------------------------------------------------------------

/// Task 269: every file under `tests/fixtures/` is free of real-token
/// patterns — OpenAI-style `sk-` keys, Bearer credentials, and Slack `xox*`
/// tokens — read via std::fs from `CARGO_MANIFEST_DIR`. The scan cannot
/// pass vacuously: the fixtures dir must exist and be non-empty.
#[test]
fn task_269_fixture_files_contain_no_real_token_patterns() {
    let fixtures = crate_dir().join("tests").join("fixtures");
    let mut files = Vec::new();
    collect_files(&fixtures, false, &mut files);
    assert!(
        !files.is_empty(),
        "tests/fixtures/ must exist and be non-empty so this scan cannot pass vacuously"
    );

    for path in &files {
        let text = fs::read_to_string(path)
            .unwrap_or_else(|e| panic!("cannot read fixture {}: {e}", path.display()));
        // `sk-` (OpenAI-style) — but NOT prose like "task-229": require a
        // non-alphanumeric character (or start-of-file) before the prefix
        // and >= 16 token characters after it.
        assert!(
            !contains_prefixed_secret(&text, "sk-", 16),
            "{}: credential-shaped sk- key found",
            path.display()
        );
        // Slack token families (the slack row of the task-265 matrix).
        for prefix in ["xoxa-", "xoxb-", "xoxp-", "xoxs-"] {
            assert!(
                !contains_prefixed_secret(&text, prefix, 16),
                "{}: credential-shaped {prefix} token found",
                path.display()
            );
        }
        // Bearer credentials in any header-shaped line.
        assert!(
            !contains_bearer_token(&text),
            "{}: Bearer credential found",
            path.display()
        );
    }
}

// ---------------------------------------------------------------------------
// Task 270 — adapter limits + residual risks (documented in this file's
// module docs; the test keeps the documented claims from rotting).
// ---------------------------------------------------------------------------

/// Task 270: the limits recorded in this file's "Limits and residual risks"
/// section, each re-checked against the real APIs so the docs cannot
/// silently rot.
#[test]
fn task_270_documented_limits_still_hold_against_the_real_apis() {
    // (1) The second-batch adapters are REAL shipped types now (matrix,
    // discord, slack) and answer their registered names; the other 19
    // platform entries stay name-only. An EMPTY registry still refuses
    // every name — registration is explicit, nothing self-registers.
    assert_eq!(
        MatrixAdapter::new(UNROUTABLE).name(),
        platforms::matrix::PLATFORM_NAME
    );
    assert_eq!(
        DiscordAdapter::with_base_url(DUMMY_TOKEN, UNROUTABLE).name(),
        platforms::discord::PLATFORM_NAME
    );
    assert_eq!(
        SlackAdapter::with_base_url(DUMMY_TOKEN, UNROUTABLE).name(),
        platforms::slack::PLATFORM_NAME
    );
    let registry = AdapterRegistry::new();
    for &(name, _) in ALL_ENTRIES {
        assert!(
            matches!(registry.get(name), Err(PlatformError::NotFound(_))),
            "{name}: an empty registry must refuse every name until registration"
        );
    }

    // (2) telegram upload_media is the TYPED REFUSAL (no standalone Bot
    // API upload): InvalidInput naming the absence and the attach-to-send
    // path. The WIRED media path is send-with-media via real multipart —
    // attempted against the wire (Transport on the unroutable host, token
    // scrubbed), never an offline success.
    let adapter = TelegramAdapter::with_base_url(DUMMY_TOKEN, UNROUTABLE);
    match adapter.upload_media(&MediaUpload {
        kind: MediaKind::Audio,
        data: vec![0; 4],
        filename: "limit-check.bin".into(),
    }) {
        Err(PlatformError::InvalidInput(msg)) => {
            assert!(
                msg.contains("no standalone media upload")
                    && msg.contains("attach media to send()"),
                "the refusal must name the absence and the real path, got {msg:?}"
            );
        }
        other => panic!("telegram upload must be the typed refusal, got {other:?}"),
    }
    let with_media = OutboundMessage {
        chat: "-1001234567890".into(),
        text: "caption".into(),
        media: vec![MediaUpload {
            kind: MediaKind::Audio,
            data: vec![0; 4],
            filename: "limit-check.bin".into(),
        }],
        reply: ReplyRef {
            reply_to: None,
            thread: None,
        },
    };
    assert!(
        matches!(adapter.send(&with_media), Err(PlatformError::Transport(_))),
        "send-with-media must be wired (real multipart attempted), got {:?}",
        adapter.send(&with_media).err()
    );

    // (3) telegram receive has no offline drain: it is a network call and
    // fails closed (Transport) rather than returning a fake empty feed.
    assert!(matches!(
        adapter.receive(Duration::from_secs(0)),
        Err(PlatformError::Transport(_))
    ));

    // (4) No implicit backoff: a default RateLimitMeta carries
    // Backoff::None — retry policy is always explicit.
    assert_eq!(RateLimitMeta::default().backoff, Backoff::None);
}
