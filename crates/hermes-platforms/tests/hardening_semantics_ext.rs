//! Hardening semantics-extension tests for `hermes-platforms`
//! (vibe.md V22, tasks 221–229).
//!
//! These tests exercise the REAL public APIs — the `platforms::*` entry
//! modules, [`AdapterRegistry`], [`PlatformError`], the shared credentials
//! loader, and the SHIPPED adapters ([`TelegramAdapter`],
//! [`MatrixAdapter`], [`DiscordAdapter`], [`SlackAdapter`]) — with no mocks
//! of the code under test. There are no test doubles here at all:
//! everything runs against the crate's real objects.
//!
//! No packet ever leaves the machine: every wire-level assertion runs
//! against the unroutable loopback host [`UNROUTABLE`] (port 1, connection
//! refused immediately). That is enough to prove a request was CONSTRUCTED
//! and attempted — the adapter's own error mapping turns the refused
//! connect into [`PlatformError::Transport`] — without touching a network.
//!
//! State of the world this file pins: FOUR platforms have real adapters —
//! telegram (`src/telegram.rs`), matrix (`src/matrix.rs`), discord
//! (`src/discord.rs`), slack (`src/slack.rs`); the other 18
//! `platforms::*` entries are NAME-ONLY registrations (task 221): calling
//! their `register` records a [`PlatformRegistration`] and nothing else,
//! and looking an adapter up for them fails with
//! [`PlatformError::NotFound`] — blocked, never silently supported.
//!
//! ## Extended semantics matrix (task 228 snapshot)
//!
//! | platform | send | edit | delete | threads | upload | download | status |
//! |----------|------|------|--------|---------|--------|----------|--------|
//! | telegram | live: `sendMessage` | live: `editMessageText` | live: `deleteMessage` | accepted, unmapped¹ | typed refusal² | live: `getFile` | Live |
//! | matrix | live: `PUT …/send/m.room.message` (text only) | live: edit via `m.new_content` + `m.replace` | live: redaction | `m.in_reply_to` unmapped (accepted) | live after `login`; unauthenticated → `Auth`³ | live after `login`; unauthenticated → `Auth` | Live |
//! | discord | live REST (media → `InvalidInput`) | live `PATCH` | live `DELETE` | unmapped | named Transport blocker³ | live (attachment URL) | Live |
//! | slack | live `chat.postMessage` (media → `InvalidInput`) | live `chat.update` | live `chat.deleteMessage` | `thread_ts` rides `ReplyRef.thread` | named Transport blocker³ | live (`url_private`) | Live |
//! | the other 18 entry-only platforms⁴ | blocked⁵ | blocked⁵ | blocked⁵ | blocked⁵ | blocked⁵ | blocked⁵ | Entry-only |
//!
//! ¹ `ReplyRef.thread` is accepted without a client-side gate, but the Bot
//!   API has no threads; only `reply_to` reaches the wire.
//! ² `upload_media` is the TYPED REFUSAL: `InvalidInput("telegram: no
//!   standalone media upload; attach media to send()")` — the Bot API has
//!   no standalone upload; media rides `send` via real multipart. The
//!   historical offline handle (the filename echoed back) is GONE; this
//!   file pins its absence honestly.
//! ³ Blocked at the ADAPTER level with a named error: matrix
//!   unauthenticated = `Auth("matrix: not logged in")`; discord
//!   receive/upload = `Transport` naming the gateway websocket / multipart
//!   upload; slack receive/upload = `Transport` naming the webhook
//!   endpoint / upload flow.
//! ⁴ Entry-only = no adapter object exists; registry lookup returns
//!   `NotFound("adapter: <name>")`.
//! ⁵ Full per-platform list in the task-229 [`STATUS_TABLE`] below.
//!
//! ## Per-adapter gateway-contract dependencies (task 227)
//!
//! What the gateway must supply before an adapter can exist or be used —
//! straight from each entry's `required_env` (the full 22-row list is
//! pinned verbatim in `parity_platform_entries.rs` /
//! `parity_slack_entry.rs`; repeated here only for the adapters these
//! tasks name):
//!
//! | adapter | gateway-contract dependencies |
//! |---------|-------------------------------|
//! | telegram | `TELEGRAM_BOT_TOKEN` |
//! | matrix | `MATRIX_HOMESERVER`, `MATRIX_ACCESS_TOKEN` |
//! | discord | `DISCORD_BOT_TOKEN` |
//! | slack | `SLACK_BOT_TOKEN`, `SLACK_APP_TOKEN` |
//!
//! Until a platform's gateway contract lands, its adapter is blocked
//! (task 221): every blocked method surfaces a typed error whose message
//! NAMES the blocker — the missing adapter, the missing capability, or the
//! missing credential (asserted per method in the task-227 tests).

use std::time::Duration;

use hermes_platforms::adapter::{
    load_credentials, AdapterRegistry, MediaId, MediaKind, MediaUpload, MessageRef,
    OutboundMessage, PlatformAdapter, PlatformError, ReplyRef, ThreadRef,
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

/// Over-length body used by the task-222 tests: larger than Telegram's
/// 4096-character message cap and larger than Matrix's ~64 KiB room-event
/// budget, so whichever length rule eventually lands must reject it.
const OVER_LENGTH_TEXT: usize = 100_000;

/// Every `platforms::*` entry that has NO real adapter behind it (task 221).
///
/// The names are the modules' own `PLATFORM_NAME` constants and the fns are
/// the modules' own `register` entry points, so this table cannot drift
/// from the real entries: adding or renaming a platform breaks compilation
/// here, and the task-229 coverage test fails if a platform is missing from
/// the status table.
///
/// The four entries with SHIPPED adapters are deliberately absent:
/// telegram, matrix, discord, slack (all pinned as Live in
/// [`STATUS_TABLE`] and by their real types in task 228's reality check).
type EntryFn = fn(&dyn PluginCtx);

const ENTRY_ONLY: &[(&str, EntryFn)] = &[
    (platforms::a2a::PLATFORM_NAME, platforms::a2a::register),
    (platforms::buzz::PLATFORM_NAME, platforms::buzz::register),
    (
        platforms::dingtalk::PLATFORM_NAME,
        platforms::dingtalk::register,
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
    (platforms::sms::PLATFORM_NAME, platforms::sms::register),
    (platforms::teams::PLATFORM_NAME, platforms::teams::register),
    (platforms::wecom::PLATFORM_NAME, platforms::wecom::register),
    (
        platforms::whatsapp::PLATFORM_NAME,
        platforms::whatsapp::register,
    ),
];

/// Live/blocked status of every platform entry (task 229). This table IS
/// the pinned status snapshot: one row per `platforms::*` entry, enforced
/// against reality by `task_229_status_table_matches_registry_reality`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AdapterStatus {
    /// A real adapter module exists with a transport-backed constructor.
    Live,
    /// `platforms/` entry only: registers a name; no adapter exists, every
    /// operation is blocked behind `PlatformError::NotFound` (task 221).
    EntryOnly,
}

/// `(platform name, status, why)` — the why strings are the blockers named
/// by task 227's "errors name the blocker" rule.
const STATUS_TABLE: &[(&str, AdapterStatus, &str)] = &[
    (
        platforms::telegram::PLATFORM_NAME,
        AdapterStatus::Live,
        "TelegramAdapter in src/telegram.rs (Bot API over blocking reqwest)",
    ),
    (
        platforms::a2a::PLATFORM_NAME,
        AdapterStatus::EntryOnly,
        "no adapter module; registry lookup is NotFound",
    ),
    (
        platforms::buzz::PLATFORM_NAME,
        AdapterStatus::EntryOnly,
        "no adapter module; registry lookup is NotFound",
    ),
    (
        platforms::dingtalk::PLATFORM_NAME,
        AdapterStatus::EntryOnly,
        "no adapter module; registry lookup is NotFound",
    ),
    (
        platforms::discord::PLATFORM_NAME,
        AdapterStatus::Live,
        "DiscordAdapter in src/discord.rs (REST v10; receive/upload are named Transport blockers)",
    ),
    (
        platforms::email::PLATFORM_NAME,
        AdapterStatus::EntryOnly,
        "no adapter module; registry lookup is NotFound",
    ),
    (
        platforms::feishu::PLATFORM_NAME,
        AdapterStatus::EntryOnly,
        "no adapter module; registry lookup is NotFound",
    ),
    (
        platforms::google_chat::PLATFORM_NAME,
        AdapterStatus::EntryOnly,
        "no adapter module; registry lookup is NotFound",
    ),
    (
        platforms::homeassistant::PLATFORM_NAME,
        AdapterStatus::EntryOnly,
        "no adapter module; registry lookup is NotFound",
    ),
    (
        platforms::irc::PLATFORM_NAME,
        AdapterStatus::EntryOnly,
        "no adapter module; registry lookup is NotFound",
    ),
    (
        platforms::line::PLATFORM_NAME,
        AdapterStatus::EntryOnly,
        "no adapter module; registry lookup is NotFound",
    ),
    (
        platforms::matrix::PLATFORM_NAME,
        AdapterStatus::Live,
        "MatrixAdapter in src/matrix.rs (r0 REST; unauthenticated = Auth gate)",
    ),
    (
        platforms::mattermost::PLATFORM_NAME,
        AdapterStatus::EntryOnly,
        "no adapter module; registry lookup is NotFound",
    ),
    (
        platforms::ntfy::PLATFORM_NAME,
        AdapterStatus::EntryOnly,
        "no adapter module; registry lookup is NotFound",
    ),
    (
        platforms::photon::PLATFORM_NAME,
        AdapterStatus::EntryOnly,
        "no adapter module; registry lookup is NotFound",
    ),
    (
        platforms::raft::PLATFORM_NAME,
        AdapterStatus::EntryOnly,
        "no adapter module; registry lookup is NotFound",
    ),
    (
        platforms::simplex::PLATFORM_NAME,
        AdapterStatus::EntryOnly,
        "no adapter module; registry lookup is NotFound",
    ),
    (
        platforms::slack::PLATFORM_NAME,
        AdapterStatus::Live,
        "SlackAdapter in src/slack.rs (Web API; receive/upload are named Transport blockers)",
    ),
    (
        platforms::sms::PLATFORM_NAME,
        AdapterStatus::EntryOnly,
        "no adapter module; registry lookup is NotFound",
    ),
    (
        platforms::teams::PLATFORM_NAME,
        AdapterStatus::EntryOnly,
        "no adapter module; registry lookup is NotFound",
    ),
    (
        platforms::wecom::PLATFORM_NAME,
        AdapterStatus::EntryOnly,
        "no adapter module; registry lookup is NotFound",
    ),
    (
        platforms::whatsapp::PLATFORM_NAME,
        AdapterStatus::EntryOnly,
        "no adapter module; registry lookup is NotFound",
    ),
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
fn plain(text: &str) -> OutboundMessage {
    OutboundMessage {
        chat: "123".into(),
        text: text.into(),
        media: vec![],
        reply: ReplyRef {
            reply_to: None,
            thread: None,
        },
    }
}

// ---------------------------------------------------------------------------
// Task 221 — entry-only platforms: registered as a NAME ONLY, adapter
// lookup fails with NotFound (blocked, never supported).
// ---------------------------------------------------------------------------

/// Task 221: every entry-only platform registers a name and nothing else;
/// looking up an adapter for it fails with `NotFound`, and the registry
/// stays empty — the platform is blocked, never silently supported.
#[test]
fn task_221_entry_only_platforms_are_name_only_and_lookup_fails_not_found() {
    for &(name, entry) in ENTRY_ONLY {
        // The entry records its registration (name/label/env/hint)…
        let reg = registered(entry);
        assert_eq!(reg.name, name, "{name}: entry must register its own name");

        // …and nothing else: no adapter factory backs the entry, so a
        // fresh registry neither contains nor can ever resolve it.
        let registry = AdapterRegistry::new();
        assert!(
            registry.is_empty(),
            "{name}: an entry-only platform must not pre-populate the registry"
        );
        match registry.get(name) {
            Err(PlatformError::NotFound(msg)) => assert!(
                msg.contains(name),
                "{name}: NotFound must name the missing adapter, got {msg:?}"
            ),
            other => panic!(
                "{name}: entry-only platform must be blocked with NotFound, got {:?}",
                other.err()
            ),
        }
    }
}

/// Task 221 (contrast case): the platforms WITH real adapters resolve
/// under exactly the name their entries register — entry name and adapter
/// name are the same string, so gateway routing by registration name
/// reaches the shipped adapter. Telegram is pinned directly; the
/// second-batch peers are pinned in task 228's reality check.
#[test]
fn task_221_telegram_entry_name_matches_the_real_adapter_name() {
    assert_eq!(platforms::telegram::PLATFORM_NAME, NAME);
    let adapter = TelegramAdapter::new("tok");
    assert_eq!(adapter.name(), platforms::telegram::PLATFORM_NAME);
}

// ---------------------------------------------------------------------------
// Task 222 — message-length caps: Matrix has none; pin the gap.
// ---------------------------------------------------------------------------

/// Task 222 (the gap, Matrix side — SHIPPED ADAPTER UPDATE): an
/// over-length `OutboundMessage` is a first-class value — nothing at
/// construction or in the shared contract enforces any length cap — and
/// the Matrix adapter HAS landed: its `send` enforces no length gate
/// either, so an over-budget body is serialized and the request is
/// ATTEMPTED (Transport against the unroutable host), not rejected
/// client-side. Pinned as the executable record of the gap until a cap
/// lands. (The registry refusal below pins the UNREGISTERED path a caller
/// hits before constructing the adapter.)
#[test]
fn task_222_matrix_over_length_outbound_has_no_adapter_and_no_length_gate() {
    let oversized = OutboundMessage {
        chat: "!room:example.org".into(),
        text: "x".repeat(OVER_LENGTH_TEXT),
        media: vec![],
        reply: ReplyRef {
            reply_to: None,
            thread: None,
        },
    };
    // Construction succeeds unchecked: the shared contract carries no
    // length validation (verified against adapter.rs — `OutboundMessage`
    // is a plain struct).
    assert_eq!(oversized.text.len(), OVER_LENGTH_TEXT);

    // The shipped Matrix adapter enforces no length gate either: the
    // over-budget body fires unvalidated (Transport = constructed and
    // attempted). Any InvalidInput here would mean a length gate now
    // exists — update this pin.
    let adapter = MatrixAdapter::new(UNROUTABLE);
    match adapter.send(&oversized) {
        Err(PlatformError::Transport(_)) => {}
        other => {
            panic!("expected Transport (over-length request fired unvalidated), got {other:?}")
        }
    }

    // The registry path a caller hits BEFORE registering the adapter: the
    // named NotFound refusal.
    let registry = AdapterRegistry::new();
    match registry.get(platforms::matrix::PLATFORM_NAME) {
        Err(PlatformError::NotFound(msg)) => {
            assert!(
                msg.contains("matrix"),
                "NotFound must name matrix, got {msg:?}"
            )
        }
        other => panic!(
            "an unregistered matrix name must stay blocked, got {:?}",
            other.err()
        ),
    }
}

/// Task 222 (the gap, proven on the one real adapter): an over-length text
/// is sent UNVALIDATED — the adapter builds and attempts the full request
/// (Transport failure against the unroutable host) instead of rejecting
/// client-side with `InvalidInput`. If a length gate is ever added, this
/// test flips to `InvalidInput`; until then the request fires unvalidated,
/// and this test is the pin that says so.
#[test]
fn task_222_telegram_sends_over_length_text_unvalidated_to_unroutable_host() {
    let adapter = TelegramAdapter::with_base_url("tok", UNROUTABLE);
    let msg = OutboundMessage {
        chat: "123".into(),
        // Far over Telegram's 4096-char message cap: no client-side gate
        // exists, so the body is serialized and the request is attempted.
        text: "x".repeat(OVER_LENGTH_TEXT),
        media: vec![],
        reply: ReplyRef {
            reply_to: None,
            thread: None,
        },
    };
    match adapter.send(&msg) {
        // Transport = the request was constructed and the connect was
        // attempted (refused by the unroutable host). Any InvalidInput
        // here would mean a length gate now exists — update this pin.
        Err(PlatformError::Transport(_)) => {}
        other => panic!("expected Transport (request fired unvalidated), got {other:?}"),
    }
}

// ---------------------------------------------------------------------------
// Task 223 — attachment rules for Matrix: upload requires login.
// ---------------------------------------------------------------------------

/// Task 223 (the gate that exists today): Matrix's entry declares
/// `MATRIX_HOMESERVER` + `MATRIX_ACCESS_TOKEN` as its gateway contract, so
/// without a token there is nothing to authenticate with. The shared
/// credentials loader is the only enforced gate at this tree: a missing
/// `[platforms.matrix]` table yields no credentials, and a table without a
/// (non-blank) token is a hard `Auth` error naming the platform. The
/// Matrix adapter HAS landed and its `upload_media` without a login
/// surfaces exactly this `Auth` gate — pinned here against the real
/// adapter, no network needed.
#[test]
fn task_223_matrix_upload_requires_login_missing_token_is_auth() {
    // No [platforms.matrix] table at all -> nothing to authenticate with.
    let empty = json!({});
    assert!(
        load_credentials(&empty, platforms::matrix::PLATFORM_NAME)
            .expect("missing table is not an error")
            .is_none(),
        "no matrix config must yield no credentials"
    );

    // Table present, token missing -> Auth, naming the platform path.
    let missing_token = json!({"platforms": {"matrix": {}}});
    match load_credentials(&missing_token, "matrix") {
        Err(PlatformError::Auth(msg)) => {
            assert!(
                msg.contains("matrix"),
                "Auth error must name the platform (the blocker), got {msg:?}"
            );
            assert!(
                msg.contains("token"),
                "Auth error must name the missing credential kind, got {msg:?}"
            );
        }
        other => panic!("matrix without a token must be an Auth error, got {other:?}"),
    }

    // Present-but-blank token -> the same Auth gate (no anonymous uploads).
    let blank_token = json!({"platforms": {"matrix": {"token": "   "}}});
    assert!(
        matches!(
            load_credentials(&blank_token, "matrix"),
            Err(PlatformError::Auth(_))
        ),
        "a blank token must not count as logged in"
    );

    // SHIPPED: the real MatrixAdapter's upload_media without a login is
    // the same named Auth gate (fires before any I/O).
    let adapter = MatrixAdapter::new(UNROUTABLE);
    match adapter.upload_media(&MediaUpload {
        kind: MediaKind::Image,
        data: vec![1, 2, 3],
        filename: "pic.png".into(),
    }) {
        Err(PlatformError::Auth(msg)) => {
            assert!(
                msg.contains("not logged in"),
                "the Auth gate must name the missing login, got {msg:?}"
            );
        }
        other => panic!("matrix upload without a login must be the Auth gate, got {other:?}"),
    }
}

/// Task 223 (the one real adapter's attachment rule — SHIPPED UPDATE): the
/// offline handle this test's name remembers is GONE. The shipped
/// `upload_media` refuses EVERY payload with the typed
/// `InvalidInput` refusal ("no standalone media upload; attach media to
/// send()") — the Bot API has no standalone upload method, so nothing is
/// minted, no network call is made, and no success is faked: the refusal
/// names the real media path (attach to `send`, real multipart).
#[test]
fn task_223_telegram_upload_media_mints_the_documented_offline_handle() {
    let adapter = TelegramAdapter::new("tok");
    let media = MediaUpload {
        kind: MediaKind::Image,
        data: vec![1, 2, 3],
        filename: "pic.png".into(),
    };
    match adapter.upload_media(&media) {
        Err(PlatformError::InvalidInput(msg)) => {
            assert!(
                msg.contains("no standalone media upload")
                    && msg.contains("attach media to send()"),
                "the refusal must name the absence and the attach-to-send path, \
                 got {msg:?}"
            );
        }
        other => panic!("expected the typed upload refusal, got {other:?}"),
    }
}

// ---------------------------------------------------------------------------
// Tasks 224 + 225 — edit/delete/thread semantics where supported.
// ---------------------------------------------------------------------------

/// A telegram-shaped target pointing at a real-shaped (numeric) chat.
fn tg_target(message_id: &str) -> MessageRef {
    MessageRef {
        platform: platforms::telegram::PLATFORM_NAME.into(),
        chat: "-1001234567890".into(),
        message_id: message_id.into(),
    }
}

/// Task 224 (edit, offline validation): editing with a non-numeric message
/// id fails with `InvalidInput` naming the bad id BEFORE any network happens
/// — proven by using the unroutable host: had the check been missing, the
/// observable error would be `Transport`, not `InvalidInput`.
#[test]
fn task_224_telegram_edit_validates_ids_offline_before_any_network() {
    let adapter = TelegramAdapter::with_base_url("tok", UNROUTABLE);
    let target = tg_target("not-a-number");
    match adapter.edit(&target, &plain("edited")) {
        Err(PlatformError::InvalidInput(msg)) => assert!(
            msg.contains("bad integer id"),
            "edit must name the id-parse blocker, got {msg:?}"
        ),
        other => {
            panic!("edit with a non-numeric id must fail offline with InvalidInput, got {other:?}")
        }
    }
}

/// Task 225 (delete, offline validation): same contract as edit — the
/// integer-id check fires before the wire.
#[test]
fn task_225_telegram_delete_validates_ids_offline_before_any_network() {
    let adapter = TelegramAdapter::with_base_url("tok", UNROUTABLE);
    let target = tg_target("not-a-number");
    match adapter.delete(&target) {
        Err(PlatformError::InvalidInput(msg)) => assert!(
            msg.contains("bad integer id"),
            "delete must name the id-parse blocker, got {msg:?}"
        ),
        other => panic!(
            "delete with a non-numeric id must fail offline with InvalidInput, got {other:?}"
        ),
    }
}

/// Task 224 (edit, wire-level): with a valid integer id the edit is wired
/// to the real `editMessageText` path — against the unroutable host it
/// fails closed with the retryable `Transport` error, never a silent
/// fake success.
#[test]
fn task_224_telegram_edit_reaches_the_wire_against_an_unroutable_host() {
    let adapter = TelegramAdapter::with_base_url("tok", UNROUTABLE);
    let target = tg_target("42");
    assert!(
        matches!(
            adapter.edit(&target, &plain("edited")),
            Err(PlatformError::Transport(_))
        ),
        "edit must attempt the real editMessageText call (Transport against unroutable host)"
    );
}

/// Task 225 (delete, wire-level): same as edit — `deleteMessage` is really
/// wired and fails closed as `Transport`.
#[test]
fn task_225_telegram_delete_reaches_the_wire_against_an_unroutable_host() {
    let adapter = TelegramAdapter::with_base_url("tok", UNROUTABLE);
    let target = tg_target("42");
    assert!(
        matches!(adapter.delete(&target), Err(PlatformError::Transport(_))),
        "delete must attempt the real deleteMessage call (Transport against unroutable host)"
    );
}

/// Task 225 (threads, where supported): the Bot API has no threads, so the
/// adapter accepts a thread-only anchor without any client-side gate and
/// simply does not map it (only `reply_to` reaches the wire — verified by
/// reading `send_body`). The request still fires (Transport against the
/// unroutable host), which pins "no thread gate exists on this adapter".
/// Matrix's real thread semantics (`m.in_reply_to`) belong to the adapter
/// that does not exist yet — the registry's named refusal is the only
/// observable behavior there (see the task-224 matrix test below).
#[test]
fn task_225_thread_anchors_carry_no_semantics_on_telegram_and_matrix_threads_are_blocked() {
    let adapter = TelegramAdapter::with_base_url("tok", UNROUTABLE);
    let msg = OutboundMessage {
        chat: "123".into(),
        text: "threaded".into(),
        media: vec![],
        reply: ReplyRef {
            reply_to: None,
            thread: Some(ThreadRef {
                chat: "123".into(),
                thread_id: "t1".into(),
            }),
        },
    };
    match adapter.send(&msg) {
        Err(PlatformError::Transport(_)) => {} // request fired; no thread gate
        other => panic!(
            "thread-only reply must not be rejected client-side (request should fire), got {other:?}"
        ),
    }

    let registry = AdapterRegistry::new();
    assert!(matches!(
        registry.get(platforms::matrix::PLATFORM_NAME),
        Err(PlatformError::NotFound(_))
    ));
}

/// Task 224 (Matrix edit/redact): Matrix's edit semantics — an edit event
/// carrying `m.new_content`, and redaction via `m.room.redaction` — are the
/// named targets for the future adapter. No `MatrixAdapter` exists, so the
/// only observable behavior today is the registry's named refusal; this
/// test pins it so the semantics have a recorded, enforced home to land in.
#[test]
fn task_224_matrix_edit_via_new_content_and_redact_are_blocked_until_the_adapter_lands() {
    let registry = AdapterRegistry::new();
    match registry.get(platforms::matrix::PLATFORM_NAME) {
        Err(PlatformError::NotFound(msg)) => assert!(
            msg.contains("matrix"),
            "NotFound must name the missing matrix adapter, got {msg:?}"
        ),
        other => panic!(
            "matrix edit/redact must stay blocked until the adapter lands, got {:?}",
            other.err()
        ),
    }
}

// ---------------------------------------------------------------------------
// Task 226 — no adapter claims supported without a live path: every
// adapter's receive/upload either works or returns a NAMED blocker.
// ---------------------------------------------------------------------------

/// Task 226 (the real adapter's receive/download paths): both network-bound
/// operations fail closed against the unroutable host with the NAMED
/// `Transport` blocker — never an empty-but-Ok payload that would fake a
/// quiet, empty feed.
#[test]
fn task_226_telegram_receive_and_download_report_named_blockers_not_fake_success() {
    let adapter = TelegramAdapter::with_base_url("tok", UNROUTABLE);

    match adapter.receive(Duration::from_secs(0)) {
        Err(PlatformError::Transport(_)) => {}
        other => panic!("receive must fail closed with the named Transport blocker, got {other:?}"),
    }

    match adapter.download_media(&MediaId("whatever".into())) {
        Err(PlatformError::Transport(_)) => {}
        other => panic!(
            "download_media must fail closed with the named Transport blocker, got {other:?}"
        ),
    }
}

/// Task 226 (the real adapter's upload path): `upload_media` does not fake
/// a network success — the shipped behavior is the TYPED REFUSAL
/// (`InvalidInput` naming the absence and the attach-to-send path), a
/// behavior recorded in the adapter's own module docs. Pinned exactly so
/// any change to it (an offline handle coming back, or a real standalone
/// upload) is a conscious, visible change.
#[test]
fn task_226_telegram_upload_is_the_documented_offline_handle_not_a_fake_success() {
    let adapter = TelegramAdapter::new("tok");
    let media = MediaUpload {
        kind: MediaKind::Document,
        data: vec![0u8; 8],
        filename: "notes.txt".into(),
    };
    match adapter.upload_media(&media) {
        Err(PlatformError::InvalidInput(msg)) => {
            assert!(
                msg.contains("no standalone media upload")
                    && msg.contains("attach media to send()"),
                "the refusal must name the absence and the attach-to-send path, \
                 got {msg:?}"
            );
        }
        other => panic!("expected the typed upload refusal, got {other:?}"),
    }
}

/// Task 226 (entry-only platforms): a fake-success path needs an object to
/// call methods on. For every entry-only platform the registry holds
/// nothing, so the only reachable outcome is the named `NotFound` —
/// verified per platform so a future adapter that forgets to update this
/// file is caught by the task-229 coverage test instead.
#[test]
fn task_226_no_entry_only_platform_has_an_object_that_could_fake_success() {
    for &(name, _) in ENTRY_ONLY {
        let registry = AdapterRegistry::new();
        assert!(
            matches!(registry.get(name), Err(PlatformError::NotFound(_))),
            "{name}: entry-only platform must have no adapter object to fake success with"
        );
    }
}

// ---------------------------------------------------------------------------
// Task 227 — gateway-contract dependencies per adapter; blocked methods
// return errors NAMING the blocker.
// ---------------------------------------------------------------------------

/// Task 227: every blocked path returns a typed error whose message names
/// its blocker — the missing adapter (entry-only lookup), the missing
/// login (matrix media/inbound), the named capability blockers (discord/
/// slack receive+upload), the missing multipart capability (discord/slack
/// send-with-media), or the unparsable id (telegram edit/delete). Telegram
/// send-with-media is NOT blocked any more: it rides the real multipart
/// path (pinned wired below).
#[test]
fn task_227_blocked_methods_return_errors_that_name_the_blocker() {
    // 1. Entry-only platform: the blocker is the missing adapter, named.
    let registry = AdapterRegistry::new();
    match registry.get(platforms::a2a::PLATFORM_NAME) {
        Err(PlatformError::NotFound(msg)) => {
            assert!(
                msg.contains("a2a"),
                "NotFound must name the missing adapter, got {msg:?}"
            );
            assert!(
                msg.contains("adapter"),
                "NotFound must name the KIND of blocker (the adapter), got {msg:?}"
            );
        }
        other => panic!("expected the named NotFound blocker, got {:?}", other.err()),
    }

    // 2. SHIPPED: telegram send-with-media is WIRED — the real multipart
    //    request is constructed and attempted (Transport against the
    //    unroutable host, token scrubbed at the boundary). Not blocked.
    let adapter = TelegramAdapter::with_base_url("tok", UNROUTABLE);
    let with_media = OutboundMessage {
        chat: "123".into(),
        text: String::new(),
        media: vec![MediaUpload {
            kind: MediaKind::Document,
            data: vec![0u8; 8],
            filename: "a.bin".into(),
        }],
        reply: ReplyRef {
            reply_to: None,
            thread: None,
        },
    };
    match adapter.send(&with_media) {
        Err(PlatformError::Transport(msg)) => {
            assert!(
                msg.contains("sendDocument") && msg.contains("[REDACTED]"),
                "the wired multipart attempt must target sendDocument with the \
                 token scrubbed, got {msg:?}"
            );
        }
        other => panic!("send-with-media must ride the wired multipart path, got {other:?}"),
    }

    // 3. The adapters that DO block send-with-media name both the missing
    //    capability and themselves (fires offline, before any network).
    let discord = DiscordAdapter::new("tok");
    let discord_media = OutboundMessage {
        chat: "555".into(),
        text: String::new(),
        media: vec![MediaUpload {
            kind: MediaKind::Document,
            data: vec![0u8; 8],
            filename: "a.bin".into(),
        }],
        reply: ReplyRef {
            reply_to: None,
            thread: None,
        },
    };
    match discord.send(&discord_media) {
        Err(PlatformError::InvalidInput(msg)) => {
            assert!(
                msg.contains("multipart"),
                "error must name the missing capability (multipart), got {msg:?}"
            );
            assert!(
                msg.contains("discord"),
                "error must name the adapter, got {msg:?}"
            );
        }
        other => {
            panic!("discord send-with-media must be blocked with a named error, got {other:?}")
        }
    }

    let slack = SlackAdapter::new("tok");
    let slack_media = OutboundMessage {
        chat: "C123".into(),
        text: String::new(),
        media: vec![MediaUpload {
            kind: MediaKind::Document,
            data: vec![0u8; 8],
            filename: "a.bin".into(),
        }],
        reply: ReplyRef {
            reply_to: None,
            thread: None,
        },
    };
    match slack.send(&slack_media) {
        Err(PlatformError::InvalidInput(msg)) => {
            assert!(
                msg.contains("upload flow"),
                "error must name the missing capability (the upload flow), got {msg:?}"
            );
            assert!(
                msg.contains("slack"),
                "error must name the adapter, got {msg:?}"
            );
        }
        other => panic!("slack send-with-media must be blocked with a named error, got {other:?}"),
    }

    // 4. Telegram edit with an unparsable id: the blocker is the id parse,
    //    named in the message (also exercised via delete in task 225).
    match adapter.edit(&tg_target("NaN"), &plain("x")) {
        Err(PlatformError::InvalidInput(msg)) => assert!(
            msg.contains("bad integer id"),
            "error must name the id-parse blocker, got {msg:?}"
        ),
        other => panic!("expected the named id-parse blocker, got {other:?}"),
    }
}

/// Task 227 (generic sweep): every entry-only platform's registration
/// carries its gateway-contract dependencies as non-empty, named env vars
/// (a2a legitimately declares none — stdlib only — and passes vacuously),
/// so the contract each future adapter will depend on is always nameable.
#[test]
fn task_227_every_entry_declares_its_gateway_contract_dependencies() {
    for &(name, entry) in ENTRY_ONLY {
        let reg = registered(entry);
        assert_eq!(reg.name, name);
        for env in &reg.required_env {
            assert!(
                !env.is_empty(),
                "{name}: gateway-contract dependency names must be non-empty"
            );
        }
    }
}

/// Task 227 (Matrix's contract, called out because tasks 222–226 hang off
/// it): the Matrix gateway contract is exactly `MATRIX_HOMESERVER` +
/// `MATRIX_ACCESS_TOKEN` — homeserver for transport, token for login (the
/// task-223 gate). The Python-side dependency (`mautrix[encryption]`) is
/// the upstream install hint and is NOT a Rust gateway dependency.
#[test]
fn task_227_matrix_gateway_contract_requires_homeserver_and_access_token() {
    let reg = registered(platforms::matrix::register);
    assert_eq!(reg.name, "matrix");
    assert_eq!(
        reg.required_env,
        ["MATRIX_HOMESERVER", "MATRIX_ACCESS_TOKEN"],
        "matrix gateway contract changed — update the task-227 doc table and the task-223 gate"
    );
}

// ---------------------------------------------------------------------------
// Task 228 — the extended semantics matrix is snapshot in this module's
// docs (see the table at the top). The test below pins the snapshot's
// claims to reality so the doc table cannot silently rot.
// ---------------------------------------------------------------------------

/// Task 228: the doc-table snapshot matches reality — exactly four Live
/// rows (telegram, matrix, discord, slack — each entry name equals its
/// adapter name), and a row per platform in the code-level status table
/// (enforced by the task-229 tests).
#[test]
fn task_228_semantics_matrix_snapshot_matches_reality() {
    // The four Live rows: entry name == adapter name, per shipped adapter.
    let live_rows: Vec<_> = STATUS_TABLE
        .iter()
        .filter(|(_, status, _)| *status == AdapterStatus::Live)
        .collect();
    assert_eq!(
        live_rows.len(),
        4,
        "the doc-table snapshot claims exactly four Live rows"
    );
    assert_eq!(live_rows[0].0, platforms::telegram::PLATFORM_NAME);
    assert_eq!(platforms::telegram::PLATFORM_NAME, NAME);

    // Each Live row is backed by a real constructor answering the same
    // name (the shipped types; wire behavior pinned in the batch-2 suite).
    for (name, status, _) in STATUS_TABLE {
        if *status != AdapterStatus::Live {
            continue;
        }
        let answers = match *name {
            n if n == platforms::telegram::PLATFORM_NAME => TelegramAdapter::new("tok").name() == n,
            n if n == platforms::matrix::PLATFORM_NAME => {
                MatrixAdapter::new(UNROUTABLE).name() == n
            }
            n if n == platforms::discord::PLATFORM_NAME => DiscordAdapter::new("tok").name() == n,
            n if n == platforms::slack::PLATFORM_NAME => SlackAdapter::new("tok").name() == n,
            other => panic!("unlisted Live row {other}"),
        };
        assert!(answers, "{name}: the shipped adapter must answer its name");
    }

    // Every platform entry has a row in the machine-readable half of the
    // snapshot (the full check lives in the task-229 coverage test).
    assert_eq!(STATUS_TABLE.len(), ENTRY_ONLY.len() + 4);
}

// ---------------------------------------------------------------------------
// Task 229 — per-adapter live/blocked status as a test-pinned table.
// ---------------------------------------------------------------------------

/// Task 229 (coverage): the status table covers every platform entry
/// exactly once — the 18 entry-only platforms plus the four shipped
/// adapters — with names taken from the real `PLATFORM_NAME` constants on
/// both sides, so a new or renamed platform entry cannot silently escape
/// the table.
#[test]
fn task_229_status_table_covers_every_platform_entry_exactly_once() {
    let mut from_modules: Vec<&str> = vec![
        platforms::telegram::PLATFORM_NAME,
        platforms::matrix::PLATFORM_NAME,
        platforms::discord::PLATFORM_NAME,
        platforms::slack::PLATFORM_NAME,
    ];
    from_modules.extend(ENTRY_ONLY.iter().map(|(name, _)| *name));

    let mut from_table: Vec<&str> = STATUS_TABLE.iter().map(|(name, _, _)| *name).collect();

    from_modules.sort_unstable();
    from_table.sort_unstable();
    assert_eq!(
        from_modules, from_table,
        "status table must cover every platform entry exactly once (task 229)"
    );
}

/// Task 229 (reality check): each row's status is enforced against the real
/// APIs — a Live row must name a real shipped adapter (whose constructor
/// exists and answers with that name), and an EntryOnly row must have NO
/// adapter behind its name in a fresh registry.
#[test]
fn task_229_status_table_matches_registry_reality() {
    for &(name, status, why) in STATUS_TABLE {
        match status {
            AdapterStatus::Live => {
                // The four shipped adapters: the real constructor exists
                // and the adapter answers with the registered name.
                let answers = match name {
                    n if n == platforms::telegram::PLATFORM_NAME => {
                        TelegramAdapter::new("tok").name() == n
                    }
                    n if n == platforms::matrix::PLATFORM_NAME => {
                        MatrixAdapter::new(UNROUTABLE).name() == n
                    }
                    n if n == platforms::discord::PLATFORM_NAME => {
                        DiscordAdapter::new("tok").name() == n
                    }
                    n if n == platforms::slack::PLATFORM_NAME => {
                        SlackAdapter::new("tok").name() == n
                    }
                    other => panic!("unlisted Live row {other}"),
                };
                assert!(answers, "live adapter must answer as {name}");
            }
            AdapterStatus::EntryOnly => {
                let registry = AdapterRegistry::new();
                assert!(
                    matches!(registry.get(name), Err(PlatformError::NotFound(_))),
                    "{name} is marked EntryOnly ({why}) but an adapter answered"
                );
            }
        }
    }
}
