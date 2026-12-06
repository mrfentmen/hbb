//! Second-adapter-batch hardening tests for `hermes-platforms`
//! (vibe.md V26, tasks 261–270).
//!
//! These tests exercise the REAL public APIs — [`AdapterRegistry`],
//! [`PlatformError`] and its rate-limit metadata, the shared credentials
//! loader, the `platforms::*` entry modules, and the one real adapter
//! [`TelegramAdapter`] — with no mocks of the code under test. The only
//! test double here is [`StubAdapter`], a file-local adapter whose job is
//! to walk the REAL registry/trait path end to end (task 261); it never
//! stands in for crate code. No packet leaves the machine: wire-level
//! assertions run against the unroutable loopback host [`UNROUTABLE`]
//! (port 1, connection refused immediately), the convention established by
//! `hardening_semantics_ext.rs` (V22).
//!
//! ## State of the world this file pins (task 261, the honest state)
//!
//! Exactly ONE platform has a real adapter — telegram (`src/telegram.rs`).
//! The task brief's named surfaces (a MatrixAdapter with login, Discord and
//! Slack adapters with 429 mapping and upload) do not exist at this tree:
//! the 21 other `platforms::*` entries are NAME-ONLY registrations. There
//! are also NO live platform credentials in this environment, and the crate
//! reads none from the environment (task 267) — so a live end-to-end
//! second-platform round trip CANNOT be run here. LIVE PROOF IS BLOCKED ON
//! CREDENTIALS. What is provable offline is pinned instead:
//!
//! - every non-telegram platform is BLOCKED, and every blocking error names
//!   its blocker — `NotFound("adapter: <name>")` from the registry gate,
//!   the only reachable surface while no adapter object exists (tasks 261,
//!   262, 266). Telegram is the proof of what "fully implemented against a
//!   testable surface" looks like (`with_base_url` + the unroutable host);
//! - the registry path a second live caller must walk (register →
//!   name-keyed lookup → `&dyn PlatformAdapter` dispatch → typed results)
//!   is proven end to end with the file-local stub (task 261);
//! - mid-session auth rotation is proven at the levels that exist: the
//!   owned [`Credentials`] struct's `&mut` field replacement (task 263),
//!   and replacement-by-reconstruction for the live adapter, whose token
//!   field is private with no setter (task 263). A MatrixAdapter login that
//!   stores and replaces a token is blocked until that adapter lands;
//! - the rate-limit/backoff contract: `PlatformError::RateLimited` +
//!   `RateLimitMeta` + `Backoff` carry Backoff metadata through serde round
//!   trips and through the registry's trait-object path (task 264). That is
//!   the contract the future Discord/Slack 429 mappings must satisfy;
//!   telegram's own 429 mapping is private and exercised by the crate's
//!   unit tests.
//!
//! ## Two-adapter capability matrix (task 265 snapshot)
//!
//! | platform | send | edit | delete | receive (sync) | upload | download | signatures | status |
//! |----------|------|------|--------|----------------|--------|----------|------------|--------|
//! | telegram | live `sendMessage` | live `editMessageText` | live `deleteMessage` | live `getUpdates`¹ | offline handle only² | live `getFile` | n/a (token-in-URL auth) | **Live** (full REST) |
//! | matrix   | blocked³ (target: Matrix events) | blocked³ (target: `m.new_content`) | blocked³ (target: redaction) | blocked³ (target: `/sync`) | blocked³ | blocked³ | n/a | Entry-only |
//! | discord  | blocked³ | blocked³ | blocked³ | blocked³ | blocked³ | blocked³ | n/a | Entry-only |
//! | slack    | blocked³ | blocked³ | blocked³ | blocked³ | blocked³ | blocked³ | unimplemented — entry declares `SLACK_APP_TOKEN` | Entry-only |
//!
//! ¹ `receive` passes no getUpdates `offset`, so unconfirmed updates
//!   re-deliver until a caller tracks `update_id` (V4 scope cut, recorded
//!   in the adapter's module docs).
//! ² `upload_media` mints the documented offline handle (the filename);
//!   multipart sendPhoto/sendDocument lands later. Declared, not hidden.
//! ³ Blocked = no adapter object exists; the registry lookup returns
//!   `NotFound("adapter: <name>")`. Blocked rows document TARGET
//!   capabilities (what the adapters must implement), never working ones.
//!
//! [`CAPABILITY_MATRIX`] is the machine-readable half of this snapshot;
//! the task-265 test pins every row to reality.
//!
//! ## Limits and residual risks (task 270)
//!
//! Limits (what these tests can and cannot prove):
//! - One live adapter. Everything else is proven BLOCKED, never assumed.
//! - No live credentials exist and nothing in the crate reads the
//!   environment (asserted, task 267), so every credential in this file is
//!   a dummy literal and every wire assertion runs against the unroutable
//!   host. Live end-to-end proof for matrix/discord/slack is blocked on
//!   credentials landing, not on code alone.
//! - Rate-limit coverage is the typed contract only: the per-platform 429
//!   parser that exists (telegram's) is private and exercised by the
//!   crate's own unit tests; an integration test cannot reach it without a
//!   live wire.
//! - The secret scan (task 269) covers `tests/fixtures/` only, and only
//!   the named patterns (`sk-`, Bearer, Slack `xox*`); it is not a scan of
//!   source strings or of other crates.
//!
//! Residual risks (observed while reading the sources; documented here,
//! not fixed — fixing them is other files' work):
//! - The Telegram bot token is embedded in the URL path (`/bot<token>/…`),
//!   and reqwest error strings may embed the URL — so a
//!   `PlatformError::Transport` message can carry the token into logs.
//! - No mid-session rotation API exists on the live adapter (private token
//!   field, no setter): rotation means building a replacement adapter and
//!   swapping it at the call site; callers holding the old adapter keep the
//!   old token until they swap.
//! - Telegram `receive` re-delivers unconfirmed updates (no offset
//!   tracking) and no client-side length gate exists on outbound text —
//!   oversized sends are attempted, not rejected (pinned by V22's task-222
//!   tests, still true here).
//! - Matrix/Discord/Slack capabilities — including Slack request-signature
//!   verification — are entirely unimplemented: nothing validates anything
//!   for those platforms yet, and nothing pretends to.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use hermes_platforms::adapter::{
    load_credentials, AdapterRegistry, Backoff, Credentials, InboundMessage, MediaId, MediaKind,
    MediaUpload, MessageRef, OutboundMessage, PlatformAdapter, PlatformError, RateLimitMeta,
    ReplyRef,
};
use hermes_platforms::platforms;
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

/// Live/blocked status of the two-adapter scope named by tasks 261–265
/// (task 265). The `capabilities` strings for blocked rows describe TARGET
/// capabilities only — what the future adapter must implement — and the
/// task-265 test enforces that they stay prefixed `target: ` so a blocked
/// row can never drift into claiming a working capability.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AdapterStatus {
    /// A real adapter module exists with a transport-backed constructor.
    Live,
    /// `platforms/` entry only: no adapter exists; every operation is
    /// blocked behind the registry's named `NotFound` refusal.
    EntryOnly,
}

/// `(platform, status, capabilities, blocker)` — the machine-readable half
/// of the task-265 capability matrix in this file's module docs.
const CAPABILITY_MATRIX: &[(&str, AdapterStatus, &str, &str)] = &[
    (
        platforms::telegram::PLATFORM_NAME,
        AdapterStatus::Live,
        "live: send/edit/delete/receive/download over full REST; upload = \
         documented offline handle (no multipart yet)",
        "live; offline proof needs no credentials",
    ),
    (
        platforms::matrix::PLATFORM_NAME,
        AdapterStatus::EntryOnly,
        "target: send/edit/delete + media + /sync",
        "no adapter exists; every operation is the registry's named NotFound",
    ),
    (
        platforms::discord::PLATFORM_NAME,
        AdapterStatus::EntryOnly,
        "target: send/edit/delete",
        "no adapter exists; every operation is the registry's named NotFound",
    ),
    (
        platforms::slack::PLATFORM_NAME,
        AdapterStatus::EntryOnly,
        "target: send/edit/delete + request signatures (SLACK_APP_TOKEN)",
        "no adapter exists; every operation is the registry's named NotFound",
    ),
];

/// The blocked-operation surface of task 262: `(platform, operation)` for
/// every `PlatformAdapter` method of the three second-batch platforms. The
/// four rows task 262 names explicitly are marked. Until an adapter object
/// exists, EVERY operation resolves through the registry gate, so the
/// blocker each operation surfaces is `NotFound("adapter: <name>")`; when a
/// real adapter lands, its blocked methods must return errors naming the
/// SPECIFIC blocker instead — this table is what they must update.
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
// exist, so the tests assert the HONEST state: every non-telegram adapter is
// blocked behind a named error, and the caller path itself is proven with a
// file-local double through the REAL registry.
// ---------------------------------------------------------------------------

/// Task 261: every non-telegram platform is blocked, and the blocking error
/// NAMES the blocker. The live end-to-end proof for a second platform is
/// blocked on credentials (none exist; the crate reads none — task 267),
/// so this named-blocker state is the honest, testable substitute.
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
// Task 263 — second-adapter auth rotation mid-session. No MatrixAdapter
// exists (no login method, no network), so rotation is proven at the levels
// that exist: the real `Credentials` struct's &mut replacement, and
// replacement-by-reconstruction for the live adapter.
// ---------------------------------------------------------------------------

/// Task 263: the Matrix login path is blocked until the adapter lands —
/// and the credentials a future login WILL consume are exactly the
/// documented gateway contract (homeserver + access token).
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
// Task 264 — second-adapter rate limits with backoff. Discord/Slack 429
// mappings do not exist yet, so the Backoff-carrying contract is pinned via
// the typed error construction (the task's sanctioned fallback) and through
// the registry's trait-object path.
// ---------------------------------------------------------------------------

/// Task 264: the REAL error types carry Backoff metadata, survive a serde
/// round trip, and format the retry hint for operators. This is the shape
/// every future 429 mapping (discord/slack included) must produce.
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
/// caller intact: this is the contract discord/slack 429 mappings must
/// satisfy when they land.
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

/// Task 264 (honest state): no Discord/Slack adapter exists, so there is no
/// 429 mapping to exercise — the registry refuses with the named blocker.
/// Their gateway contracts (including Slack's signing secret) are declared:
/// the credentials a live 429 test will need once the adapters exist.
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
// Task 265 — the two-adapter capability matrix (in this file's module docs)
// pinned to reality.
// ---------------------------------------------------------------------------

/// Task 265: every row of the capability matrix in the module docs is
/// enforced against the real APIs — the Live row must be the telegram entry
/// naming the real adapter with every claimed capability actually wired;
/// every blocked row must have NO adapter behind its name and may only
/// document TARGET capabilities.
#[test]
fn task_265_capability_matrix_rows_pinned_to_reality() {
    let mut live_rows = 0;
    for &(name, status, capabilities, _blocker) in CAPABILITY_MATRIX {
        match status {
            AdapterStatus::Live => {
                live_rows += 1;
                assert_eq!(name, platforms::telegram::PLATFORM_NAME);
                assert_eq!(name, NAME);
                let adapter = TelegramAdapter::with_base_url(DUMMY_TOKEN, UNROUTABLE);
                assert_eq!(adapter.name(), name);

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

                // upload is the DOCUMENTED offline handle (the V4 scope cut),
                // not a fake success: nothing claims a network round trip.
                let id = adapter
                    .upload_media(&MediaUpload {
                        kind: MediaKind::Image,
                        data: vec![1, 2, 3],
                        filename: "cap-matrix.png".into(),
                    })
                    .expect("documented offline handle");
                assert_eq!(id, MediaId("cap-matrix.png".into()));
            }
            AdapterStatus::EntryOnly => {
                let registry = AdapterRegistry::new();
                match registry.get(name) {
                    Err(PlatformError::NotFound(msg)) => {
                        assert!(
                            msg.contains(name) && msg.contains("adapter"),
                            "{name}: refusal must name the missing adapter, got {msg:?}"
                        );
                    }
                    Ok(_) => panic!("{name}: marked blocked but an adapter answered"),
                    Err(other) => panic!("{name}: unexpected error shape, got {other:?}"),
                }
                assert!(
                    capabilities.starts_with("target: "),
                    "{name}: blocked rows document TARGET capabilities only, got {capabilities:?}"
                );
            }
        }
    }
    assert_eq!(live_rows, 1, "exactly one live adapter (telegram)");

    // The matrix covers exactly the two-adapter scope: telegram (live) plus
    // the three second-batch platforms named by tasks 261-264 — and every
    // row's name is a real platform entry (no phantom rows).
    let mut names: Vec<&str> = CAPABILITY_MATRIX
        .iter()
        .map(|(name, _, _, _)| *name)
        .collect();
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
/// fake-success paths exist — every non-telegram platform is refused with a
/// named error, and the one no-network Ok path on the live adapter is the
/// DOCUMENTED offline handle, not a success claim.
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

    // (3) No fake-success paths: every non-telegram platform is refused
    // with a NAMED error at the only reachable gate (the registry) —
    // there is no object whose methods could pretend success.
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
            Ok(_) => panic!("{name}: no adapter may answer for an entry-only platform"),
            Err(other) => panic!("{name}: unexpected error shape, got {other:?}"),
        }
    }

    // (4) The one no-network Ok path on the live adapter is the DOCUMENTED
    // offline handle (telegram upload_media; V4 scope cut recorded in the
    // adapter's module docs) — a declared behavior, not a success claim.
    let id = TelegramAdapter::new(DUMMY_TOKEN)
        .upload_media(&MediaUpload {
            kind: MediaKind::Document,
            data: vec![0, 1, 2],
            filename: "declared-handle.txt".into(),
        })
        .expect("the documented offline handle");
    assert_eq!(id, MediaId("declared-handle.txt".into()));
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
    // (1) Exactly one live adapter exists (telegram); everything else is
    // blocked behind the named registry refusal.
    let registry = AdapterRegistry::new();
    for &(name, _) in ALL_ENTRIES {
        if name == platforms::telegram::PLATFORM_NAME {
            continue;
        }
        assert!(
            matches!(registry.get(name), Err(PlatformError::NotFound(_))),
            "{name}: documented as blocked; an adapter appeared without a docs update"
        );
    }

    // (2) telegram upload_media is still the offline handle (no multipart).
    let adapter = TelegramAdapter::with_base_url(DUMMY_TOKEN, UNROUTABLE);
    assert_eq!(
        adapter
            .upload_media(&MediaUpload {
                kind: MediaKind::Audio,
                data: vec![0; 4],
                filename: "limit-check.bin".into(),
            })
            .expect("documented offline handle"),
        MediaId("limit-check.bin".into())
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
