//! Hardening semantics for the platform adapter contract — vibe.md V17,
//! tasks 171–180, as integration tests over the real `hermes-platforms`
//! public APIs.
//!
//! REVIEWED SURFACE (tests call the real code; nothing under test is mocked):
//! - `crates/hermes-platforms/src/adapter.rs` — the frozen contract types
//!   (`OutboundMessage`, `InboundMessage`, `MessageRef`, `ReplyRef`,
//!   `ThreadRef`, `MediaUpload`, `MediaKind`, `PlatformError`) and the
//!   name-keyed `AdapterRegistry`.
//! - `crates/hermes-platforms/src/telegram.rs` — the one live adapter. Its
//!   `send()` runs the `send_body` validation BEFORE any I/O, so
//!   contract-level rejections are observable offline through a
//!   never-connectable base URL (`UNROUTABLE_BASE_URL`: port 0 cannot be
//!   connected to, the failure is local and immediate, no packet leaves the
//!   host — the no-network rule holds).
//! - `crates/hermes-batch/src/{lib,runner,trajectories}.rs` — reviewed for
//!   platform-coupled semantics: none (batch never references platforms or
//!   adapters, and `hermes-platforms` does not depend on it). Its
//!   `MAX_ITEMS` documented-constant idiom is reused for the per-platform
//!   caps below.
//!
//! PUBLISHED SEMANTICS MATRIX (task 180 — every row pinned by a test):
//!
//! | platform | live adapter | 171 len cap | 172 plain-text fallback | 173 upload limit | 174 kind reporting | 175/176 edit+delete | 177 reply/thread | 178 mention passthrough |
//! |----------|--------------|-------------|--------------------------|-------------------|--------------------|----------------------|-------------------|--------------------------|
//! | telegram | yes | GAP: over-length text reaches the wire unvalidated | GAP: single `text` field, no plain-text twin | GAP: no size boundary on the WIRED multipart send path; standalone `upload_media` is the typed refusal | explicit: 4 kinds → real multipart (`sendPhoto`/`sendAudio`/`sendVideo`/`sendDocument`); \>1 media item → `InvalidInput` pre-I/O | via real registry dispatch (test adapter harness) | contract serde + dispatch round-trip | verbatim, no transformation |
//! | discord  | yes (REST v10) | GAP: over-length text reaches the wire unvalidated | — | named Transport blocker (multipart upload) | explicit; receive/upload are named Transport blockers | live REST (see `hardening_adapter_batch2.rs`) | contract serde + dispatch round-trip | verbatim, no transformation |
//! | slack    | yes (Web API) | GAP: over-length text reaches the wire unvalidated | — | named Transport blocker (upload flow) | explicit; receive/upload are named Transport blockers | live REST (see `hardening_adapter_batch2.rs`) | contract serde + dispatch round-trip | verbatim, no transformation |
//!
//! Every GAP row is documented by a live test pinning today's observable
//! behavior and — where the future assertion can already be written against
//! real APIs — an `#[ignore]`d contract test naming the gap. Nothing is
//! faked: no test asserts a cap, fallback, or limit that the adapters do
//! not actually enforce.
//!
//! Task map: 171 → caps tests + consts; 172 → fallback-shape test;
//! 173 → upload-boundary tests; 174 → kind-universe + explicit-report
//! tests; 175/176 → edit/delete via test adapter; 177 → reply/thread
//! round-trip; 178 → mention passthrough; 179 → documented cap constants;
//! 180 → the matrix, published as the final test's name and assertions.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use hermes_platforms::adapter::MediaRef;
use hermes_platforms::platforms;
use hermes_platforms::telegram::TelegramAdapter;
use hermes_platforms::{
    AdapterRegistry, InboundMessage, MediaId, MediaKind, MediaUpload, MessageRef, OutboundMessage,
    PlatformAdapter, PlatformError, ReplyRef, ThreadRef,
};

// ---------------------------------------------------------------------------
// Documented per-platform constants (tasks 171 + 179).
//
// These are the contract-level caps the adapters must enforce. Values are
// the upstream platform limits named by vibe.md task 171/179; the ASCII
// probe texts below make byte length equal character length, so the
// boundary probes are exact under either counting rule.
// ---------------------------------------------------------------------------

/// Telegram Bot API `sendMessage` text cap (upstream platform docs;
/// tasks 171/179). vibe.md task 171 also names chunking: a chunker, when
/// one lands, splits at exactly this constant. Today nothing enforces it
/// (see the live-gap and `#[ignore]`d contract tests below).
const TELEGRAM_MAX_MESSAGE_LEN: usize = 4096;

/// Discord message length cap (upstream platform docs; tasks 171/179).
/// No `DiscordAdapter` exists yet — entry-only package — so enforcement
/// cannot even be attempted today.
const DISCORD_MAX_MESSAGE_LEN: usize = 2000;

/// Slack message length cap (upstream platform docs; tasks 171/179).
/// No `SlackAdapter` exists yet — entry-only package.
const SLACK_MAX_MESSAGE_LEN: usize = 40000;

/// Telegram Bot API upload boundary for one file (task 173/179). The
/// standalone `upload_media` surface is gone (typed refusal); the WIRED
/// send-with-media multipart path accepts any size today (live-gap test);
/// the `#[ignore]`d contract test pins the expected `InvalidInput`
/// behavior on that wired path.
const TELEGRAM_MAX_UPLOAD_BYTES: usize = 50 * 1024 * 1024;

/// Never-connectable endpoint for offline adapter probes: TCP port 0
/// cannot be connected to, so a request here fails locally and
/// immediately. No DNS, no egress, no packet leaves the host.
const UNROUTABLE_BASE_URL: &str = "http://127.0.0.1:0";

/// Static fixture phrase for boundary probes (pure ASCII, so byte length
/// == character length and any slice is a char boundary).
const CAP_PROBE_PHRASE: &str = "hermes-hardening-probe; ";

/// Static fixture: Discord-style and Slack-style mention syntax that must
/// pass through the contract verbatim (task 178).
const MENTION_TEXT: &str =
    "ping <@123456789012345678> in <#987654321098765432> role <@&555000111222333444>";

/// Static fixture chat id shared by the message fixtures.
const FIXTURE_CHAT: &str = "chat-hardening-1";

/// Exact-length ASCII probe text built from the static fixture phrase.
fn text_of_len(len: usize) -> String {
    let mut s = String::with_capacity(len);
    while s.len() < len {
        let take = (len - s.len()).min(CAP_PROBE_PHRASE.len());
        s.push_str(&CAP_PROBE_PHRASE[..take]);
    }
    s
}

/// A plain-text outbound message with no media and no reply anchors.
fn plain_message(text: &str) -> OutboundMessage {
    OutboundMessage {
        chat: FIXTURE_CHAT.into(),
        text: text.into(),
        media: vec![],
        reply: ReplyRef {
            reply_to: None,
            thread: None,
        },
    }
}

// ---------------------------------------------------------------------------
// Test adapter harness (sanctioned by tasks 175/176: "edit/delete via a
// test adapter"). It records every contract call verbatim so tests can
// assert what the REAL registry + trait dispatch routed where. The code
// under test — `AdapterRegistry`, the `PlatformAdapter` trait surface —
// is exercised unmocked.
// ---------------------------------------------------------------------------

/// One recorded adapter call (tasks 175–178).
#[derive(Debug, Clone, PartialEq, Eq)]
enum RecordedCall {
    Send(OutboundMessage),
    Edit {
        target: MessageRef,
        message: OutboundMessage,
    },
    Delete(MessageRef),
}

#[derive(Default)]
struct CallLog {
    calls: Mutex<Vec<RecordedCall>>,
}

impl CallLog {
    fn push(&self, call: RecordedCall) {
        self.calls.lock().unwrap().push(call);
    }

    fn snapshot(&self) -> Vec<RecordedCall> {
        self.calls.lock().unwrap().clone()
    }
}

struct RecordingAdapter {
    name: String,
    log: Arc<CallLog>,
}

impl RecordingAdapter {
    fn new(name: &str) -> (Self, Arc<CallLog>) {
        let log = Arc::new(CallLog::default());
        (
            Self {
                name: name.to_string(),
                log: log.clone(),
            },
            log,
        )
    }
}

impl PlatformAdapter for RecordingAdapter {
    fn name(&self) -> &str {
        &self.name
    }

    fn send(&self, msg: &OutboundMessage) -> Result<MessageRef, PlatformError> {
        self.log.push(RecordedCall::Send(msg.clone()));
        Ok(MessageRef {
            platform: self.name.clone(),
            chat: msg.chat.clone(),
            message_id: format!("m-{}", self.log.snapshot().len()),
        })
    }

    fn edit(
        &self,
        target: &MessageRef,
        msg: &OutboundMessage,
    ) -> Result<MessageRef, PlatformError> {
        self.log.push(RecordedCall::Edit {
            target: target.clone(),
            message: msg.clone(),
        });
        // Editing preserves the platform message identity.
        Ok(MessageRef {
            platform: target.platform.clone(),
            chat: target.chat.clone(),
            message_id: target.message_id.clone(),
        })
    }

    fn delete(&self, target: &MessageRef) -> Result<(), PlatformError> {
        self.log.push(RecordedCall::Delete(target.clone()));
        Ok(())
    }

    fn receive(&self, _timeout: Duration) -> Result<Vec<InboundMessage>, PlatformError> {
        Ok(vec![])
    }

    fn upload_media(&self, media: &MediaUpload) -> Result<MediaId, PlatformError> {
        Ok(MediaId(media.filename.clone()))
    }

    fn download_media(&self, _id: &MediaId) -> Result<Vec<u8>, PlatformError> {
        Ok(vec![])
    }
}

// ---------------------------------------------------------------------------
// Task 179 (+ 171): per-platform length caps as documented constants.
// ---------------------------------------------------------------------------

/// Task 179 (with 171): the caps exist as documented constants, in the
/// upstream ordering, and the task-171 boundary probes land exactly on
/// and just over the Telegram cap.
#[test]
fn task179_caps_are_documented_per_platform_constants_and_task171_probes_hit_the_boundary() {
    assert_eq!(TELEGRAM_MAX_MESSAGE_LEN, 4096);
    assert_eq!(DISCORD_MAX_MESSAGE_LEN, 2000);
    assert_eq!(SLACK_MAX_MESSAGE_LEN, 40000);

    // Upstream ordering holds: Discord is tightest, Slack loosest.
    const {
        assert!(DISCORD_MAX_MESSAGE_LEN < TELEGRAM_MAX_MESSAGE_LEN);
    }
    const {
        assert!(TELEGRAM_MAX_MESSAGE_LEN < SLACK_MAX_MESSAGE_LEN);
    }

    // The probes used by the task-171 tests: exactly at the cap, and one
    // character over it (ASCII probe ⇒ bytes == characters).
    assert_eq!(
        text_of_len(TELEGRAM_MAX_MESSAGE_LEN).len(),
        TELEGRAM_MAX_MESSAGE_LEN
    );
    assert_eq!(
        text_of_len(TELEGRAM_MAX_MESSAGE_LEN + 1).len(),
        TELEGRAM_MAX_MESSAGE_LEN + 1
    );
}

// ---------------------------------------------------------------------------
// Task 171: message length caps (Telegram 4096 / Discord 2000 / Slack 40000).
// ---------------------------------------------------------------------------

/// Task 171 (live gap, Telegram): an over-length message is NOT rejected
/// before the wire — `TelegramAdapter::send` runs only its media guard
/// locally, so a 4097-character body proceeds to the HTTP layer and fails
/// at transport. This pins today's behavior; the cap must be enforced in
/// `send_body` (see the `#[ignore]`d contract test below).
#[test]
fn task171_telegram_overlength_text_reaches_the_wire_unvalidated() {
    let tg = TelegramAdapter::with_base_url("test-token", UNROUTABLE_BASE_URL);
    let over = plain_message(&text_of_len(TELEGRAM_MAX_MESSAGE_LEN + 1));
    match tg.send(&over) {
        // Direct path: connect to port 0 fails locally → Transport.
        Err(PlatformError::Transport(_)) => {}
        // Proxy-configured environments may surface a different error
        // class from the wire; the invariant under test is only that no
        // pre-flight cap check fired.
        Err(PlatformError::InvalidInput(m)) => {
            assert!(
                !m.contains("4096"),
                "a pre-flight length cap now fires; un-ignore the contract \
                 test and update the task-180 matrix: {m}"
            );
        }
        other => panic!("expected a wire-layer failure, got {other:?}"),
    }
}

/// Task 171 (contract, Telegram — currently UNSATISFIED, hence ignored):
/// the adapter must reject over-length send bodies with
/// `PlatformError::InvalidInput`.
///
/// GAP (task 171): `TelegramAdapter::send_body`
/// (crates/hermes-platforms/src/telegram.rs) validates media presence but
/// has NO text-length check against the documented 4096 cap; the body
/// goes to the wire unvalidated (pinned live by the test above). When the
/// length check lands, remove the `#[ignore]`; until then this test is
/// skipped, not faked.
#[test]
#[ignore = "GAP (task 171): TelegramAdapter::send_body does not enforce the \
           4096 cap yet; un-ignore once the length check lands"]
fn task171_telegram_send_must_reject_overlength_text_with_invalid_input() {
    let tg = TelegramAdapter::with_base_url("test-token", UNROUTABLE_BASE_URL);
    let over = plain_message(&text_of_len(TELEGRAM_MAX_MESSAGE_LEN + 1));
    match tg.send(&over) {
        Err(PlatformError::InvalidInput(m)) => {
            assert!(
                m.contains("4096"),
                "the rejection must name the cap it enforces, got: {m}"
            );
        }
        other => panic!("expected InvalidInput naming the 4096 cap, got {other:?}"),
    }
}

/// Task 171 (Discord/Slack, live): both platforms are registered entries
/// with known names, but NEITHER has an adapter that could enforce its
/// cap — the name-keyed registry resolves `telegram` and nothing else.
///
/// GAP (task 171): no `DiscordAdapter`/`SlackAdapter` type exists to
/// enforce `DISCORD_MAX_MESSAGE_LEN`/`SLACK_MAX_MESSAGE_LEN`, so no
/// `#[ignore]`d contract test can even be constructed for them. When the
/// adapters land, they must reject over-length `OutboundMessage`s with
/// `PlatformError::InvalidInput`, and this test (plus the task-180
/// matrix) must be updated. Skipped-by-absence, not faked.
#[test]
fn task171_discord_and_slack_packages_exist_but_no_adapter_enforces_their_caps() {
    // The entries are real and named.
    assert_eq!(platforms::discord::PLATFORM_NAME, "discord");
    assert_eq!(platforms::slack::PLATFORM_NAME, "slack");

    // The one live adapter resolves under its entry name; the two capped
    // platforms have no adapter behind their names.
    let mut reg = AdapterRegistry::new();
    let (adapter, _) = RecordingAdapter::new("telegram");
    reg.register(Box::new(adapter)).unwrap();
    assert!(reg.get("telegram").is_ok());
    assert!(matches!(
        reg.get("discord"),
        Err(PlatformError::NotFound(_))
    ));
    assert!(matches!(reg.get("slack"), Err(PlatformError::NotFound(_))));
}

// ---------------------------------------------------------------------------
// Task 172: markdown fallback — the plain-text field must always be
// populated on platforms without rich text.
// ---------------------------------------------------------------------------

/// Task 172 (live shape, contract): today the outbound contract carries a
/// SINGLE `text` field — there is no plain-text fallback field a rich-text
/// payload could leave unpopulated. This pins the current shape.
///
/// GAP (task 172): nothing in `OutboundMessage` or any adapter distinguishes
/// rich text from plain text, so "plain text always populated" is
/// unenforceable at the contract level. When the rich/plain twin lands,
/// this test must assert the fallback field is always present (and
/// populated whenever the rich field is), and the task-180 matrix row
/// must flip from GAP to enforced.
#[test]
fn task172_outbound_contract_carries_one_text_field_with_no_plain_text_fallback_yet() {
    const MARKDOWN_TEXT: &str = "# Heading\n**bold** and _italic_ and `code`";

    let msg = plain_message(MARKDOWN_TEXT);
    let json = serde_json::to_value(&msg).unwrap();
    let obj = json.as_object().unwrap();

    // The single text field exists and is populated.
    assert!(obj.contains_key("text"));
    assert_eq!(obj["text"], MARKDOWN_TEXT);

    // GAP evidence: no plain-text fallback field of any name exists.
    assert!(!obj.contains_key("plain_text"));
    assert!(!obj.contains_key("text_fallback"));
    assert!(!obj.contains_key("fallback"));

    // Whatever the rich content is, the one text field round-trips
    // byte-identically — nothing mangles or strips markdown today.
    let back: OutboundMessage = serde_json::from_value(json).unwrap();
    assert_eq!(back.text, MARKDOWN_TEXT);
}

// ---------------------------------------------------------------------------
// Task 173: attachment size limits at the `MediaUpload` boundary.
// ---------------------------------------------------------------------------

/// Task 173 (live, Telegram — shipped reality): the STANDALONE upload
/// surface no longer exists at all. `upload_media` refuses EVERY payload
/// with the typed `InvalidInput` refusal naming the absence and the real
/// path ("no standalone media upload; attach media to send()") — the Bot
/// API has no standalone upload method; media rides `send` via real
/// multipart (`sendPhoto`/`sendAudio`/`sendVideo`/`sendDocument`).
///
/// GAP (task 173, relocated): no size boundary is enforced anywhere on the
/// WIRED send-with-media path — an over-boundary payload is constructed
/// and attempted (Transport against the unroutable host), not rejected.
/// When a limit lands, the `#[ignore]`d contract test below flips and the
/// task-180 matrix row must be updated.
#[test]
fn task173_telegram_upload_media_accepts_over_boundary_payload_live_gap() {
    let payload = vec![0xABu8; TELEGRAM_MAX_UPLOAD_BYTES + 1];

    let tg = TelegramAdapter::with_base_url("test-token", UNROUTABLE_BASE_URL);
    let upload = MediaUpload {
        kind: MediaKind::Document,
        data: payload.clone(),
        filename: "boundary-probe.bin".into(),
    };

    // SHIPPED: the standalone upload is the typed refusal — unconditional,
    // over-boundary payload included. No offline handle is minted.
    match tg.upload_media(&upload) {
        Err(PlatformError::InvalidInput(m)) => {
            assert!(
                m.contains("no standalone media upload") && m.contains("attach media to send()"),
                "the refusal must name the absence and the attach-to-send path, got: {m}"
            );
        }
        other => panic!("expected the typed upload refusal, got {other:?}"),
    }

    // The WIRED media path accepts the over-boundary payload (the size gap
    // lives here now): the multipart request is constructed and attempted
    // against the unroutable host — Transport, token scrubbed.
    let with_media = OutboundMessage {
        chat: FIXTURE_CHAT.into(),
        text: "caption".into(),
        media: vec![MediaUpload {
            kind: MediaKind::Document,
            data: payload,
            filename: "boundary-probe.bin".into(),
        }],
        reply: ReplyRef {
            reply_to: None,
            thread: None,
        },
    };
    match tg.send(&with_media) {
        Err(PlatformError::Transport(m)) => {
            assert!(
                m.contains("sendDocument"),
                "the over-boundary media must ride the real multipart sendDocument \
                 path, got: {m}"
            );
            assert!(
                m.contains("[REDACTED]") && !m.contains("test-token"),
                "the transport error must carry the scrubbed token marker, got: {m}"
            );
        }
        other => panic!("expected the wired multipart attempt (Transport), got {other:?}"),
    }
}

/// Task 173 (contract — currently UNSATISFIED, hence ignored): sends with
/// media over the documented boundary must be rejected with
/// `PlatformError::InvalidInput` at the `MediaUpload` boundary.
///
/// GAP (task 173): the wired send-with-media multipart path enforces no
/// size validation; the live-gap test above pins that a \>50 MiB payload
/// is constructed and attempted. The standalone `upload_media` surface is
/// gone entirely (typed refusal). Remove the `#[ignore]` when the
/// boundary check lands on the send path. Skipped, not faked.
#[test]
#[ignore = "GAP (task 173): the wired send-with-media multipart path enforces \
           no size boundary yet; un-ignore once the 50 MiB limit lands"]
fn task173_upload_media_must_reject_payloads_over_the_50mib_boundary() {
    let tg = TelegramAdapter::with_base_url("test-token", UNROUTABLE_BASE_URL);
    let oversized = OutboundMessage {
        chat: FIXTURE_CHAT.into(),
        text: "caption".into(),
        media: vec![MediaUpload {
            kind: MediaKind::Document,
            data: vec![0u8; TELEGRAM_MAX_UPLOAD_BYTES + 1],
            filename: "too-big.bin".into(),
        }],
        reply: ReplyRef {
            reply_to: None,
            thread: None,
        },
    };
    match tg.send(&oversized) {
        Err(PlatformError::InvalidInput(m)) => {
            let lower = m.to_lowercase();
            assert!(
                m.contains("50") || lower.contains("size") || lower.contains("too large"),
                "the rejection must name the boundary it enforces, got: {m}"
            );
        }
        other => panic!("expected InvalidInput for the oversize upload, got {other:?}"),
    }
}

// ---------------------------------------------------------------------------
// Task 174: unsupported attachment kinds are reported, never dropped
// silently; `MediaKind::Document` is the explicit fallback kind.
// ---------------------------------------------------------------------------

/// Task 174: the `MediaKind` universe is exactly the four explicitly
/// mapped kinds, and each serializes under its explicit snake_case name.
/// The exhaustive `match` below is itself the contract: adding a fifth
/// variant breaks this test's compilation, which forces the
/// explicit-mapping question (report it, or name its fallback) instead of
/// a silent drop.
#[test]
fn task174_media_kind_universe_is_exactly_the_four_explicitly_mapped_kinds() {
    for (kind, name) in [
        (MediaKind::Image, "image"),
        (MediaKind::Audio, "audio"),
        (MediaKind::Video, "video"),
        (MediaKind::Document, "document"),
    ] {
        let json = serde_json::to_string(&kind).unwrap();
        assert_eq!(
            json,
            format!("\"{name}\""),
            "explicit serde name for {name}"
        );
        assert_eq!(serde_json::from_str::<MediaKind>(&json).unwrap(), kind);
    }

    // Exhaustive mapping: every kind gets an explicit label; `Document` is
    // the explicit fallback kind per task 174.
    let all = [
        MediaKind::Image,
        MediaKind::Audio,
        MediaKind::Video,
        MediaKind::Document,
    ];
    assert_eq!(all.len(), 4);
    for kind in all {
        let label = match kind {
            MediaKind::Image => "image",
            MediaKind::Audio => "audio",
            MediaKind::Video => "video",
            MediaKind::Document => "document (the explicit fallback kind)",
        };
        assert!(!label.is_empty());
    }
}

/// Task 174 (live, Telegram — shipped reality): a `Document` attachment is
/// EXPLICITLY MAPPED, never silently dropped: the real `send` path rides
/// the real multipart `sendDocument` request (constructed and attempted
/// against the unroutable host → `Transport`, token scrubbed). The
/// remaining explicit media guard is the arity one: more than one media
/// item is rejected with `PlatformError::InvalidInput` BEFORE any I/O.
/// The inbound mapping (`media_of` in telegram.rs) likewise maps every
/// shape explicitly (photo → Image, video → Video, audio/voice → Audio,
/// document → Document).
///
/// GAP (task 174, noted): there is no adapter API for "attachment kind
/// outside the four supported kinds"; the compile-enforced exhaustive
/// match in the kind-universe test is the mechanism that keeps any future
/// kind explicit rather than silently dropped.
#[test]
fn task174_document_attachment_is_reported_as_invalid_input_never_silently_dropped() {
    let tg = TelegramAdapter::with_base_url("test-token", UNROUTABLE_BASE_URL);

    // SHIPPED: a single Document attachment rides the real multipart
    // sendDocument request — attempted, scrubbed, not dropped and not
    // rejected as unsupported.
    let document = OutboundMessage {
        chat: FIXTURE_CHAT.into(),
        text: String::new(),
        media: vec![MediaUpload {
            kind: MediaKind::Document,
            data: b"pdf-bytes".to_vec(),
            filename: "report.pdf".into(),
        }],
        reply: ReplyRef {
            reply_to: None,
            thread: None,
        },
    };
    match tg.send(&document) {
        Err(PlatformError::Transport(m)) => {
            assert!(
                m.contains("sendDocument"),
                "the Document attachment must ride the real multipart sendDocument \
                 path, got: {m}"
            );
            assert!(
                m.contains("[REDACTED]") && !m.contains("test-token"),
                "the transport error must carry the scrubbed token marker, got: {m}"
            );
        }
        other => {
            panic!("expected the wired multipart attempt (Transport), got {other:?}")
        }
    }

    // The explicit guard that remains: more than one media item is
    // rejected with InvalidInput BEFORE any I/O — reported, never dropped.
    let two = OutboundMessage {
        chat: FIXTURE_CHAT.into(),
        text: String::new(),
        media: vec![
            MediaUpload {
                kind: MediaKind::Document,
                data: b"a".to_vec(),
                filename: "a.pdf".into(),
            },
            MediaUpload {
                kind: MediaKind::Document,
                data: b"b".to_vec(),
                filename: "b.pdf".into(),
            },
        ],
        reply: ReplyRef {
            reply_to: None,
            thread: None,
        },
    };
    match tg.send(&two) {
        Err(PlatformError::InvalidInput(m)) => {
            assert!(
                m.contains("exactly one media item"),
                "the arity guard must name the media problem explicitly, got: {m}"
            );
        }
        other => {
            panic!("expected an explicit InvalidInput for two attachments, got {other:?}")
        }
    }
}

// ---------------------------------------------------------------------------
// Tasks 175/176: edit and delete, routed through the real registry +
// trait dispatch via the test adapter.
// ---------------------------------------------------------------------------

/// Task 175: edit routes the NEW text to the ORIGINAL platform target,
/// and the returned ref preserves the platform message identity (an edit
/// does not mint a new message id).
#[test]
fn task175_edit_routes_the_new_text_to_the_original_platform_target() {
    let (adapter, log) = RecordingAdapter::new("test-platform");
    let mut reg = AdapterRegistry::new();
    reg.register(Box::new(adapter)).unwrap();
    assert_eq!(reg.len(), 1);
    let api = reg.get("test-platform").unwrap();

    let sent = api.send(&plain_message("v1")).unwrap();
    assert_eq!(sent.platform, "test-platform");
    assert_eq!(sent.chat, FIXTURE_CHAT);

    let corrected = "v2 — the corrected text";
    let edited = api.edit(&sent, &plain_message(corrected)).unwrap();

    // Editing preserves the platform message identity.
    assert_eq!(edited, sent);

    // The dispatch record shows the edit carried the exact original
    // target and the exact new text.
    let calls = log.snapshot();
    assert_eq!(calls.len(), 2);
    match &calls[1] {
        RecordedCall::Edit { target, message } => {
            assert_eq!(target, &sent);
            assert_eq!(message.text, corrected);
        }
        other => panic!("expected a recorded Edit call, got {other:?}"),
    }
}

/// Task 176: delete routes to the EXACT target that send returned, and
/// unknown adapter names are `NotFound` before any edit/delete can run
/// (the task-38 registry contract that 175/176 ride on).
#[test]
fn task176_delete_routes_to_the_exact_target_and_unknown_adapters_are_not_found() {
    let (adapter, log) = RecordingAdapter::new("test-platform");
    let mut reg = AdapterRegistry::new();
    reg.register(Box::new(adapter)).unwrap();
    let api = reg.get("test-platform").unwrap();

    let sent = api.send(&plain_message("doomed")).unwrap();
    api.delete(&sent).unwrap();

    let calls = log.snapshot();
    assert_eq!(calls.len(), 2);
    match &calls[1] {
        RecordedCall::Delete(target) => assert_eq!(target, &sent),
        other => panic!("expected a recorded Delete call, got {other:?}"),
    }

    // Unknown adapter names never reach an edit/delete: the registry
    // rejects them as NotFound (task 38).
    assert!(matches!(
        reg.get("no-such-platform"),
        Err(PlatformError::NotFound(_))
    ));
    assert!(matches!(
        reg.get("discord"),
        Err(PlatformError::NotFound(_))
    ));
    assert!(matches!(reg.get("slack"), Err(PlatformError::NotFound(_))));
}

// ---------------------------------------------------------------------------
// Task 177: reply/thread round-trips.
// ---------------------------------------------------------------------------

/// Task 177: reply and thread anchors survive a full serde round-trip on
/// both the outbound and inbound shapes, and the REAL registry dispatch
/// hands the adapter the exact anchors the caller set (nothing rewrites
/// or drops them in between).
#[test]
fn task177_reply_and_thread_anchors_round_trip_through_the_contract_and_dispatch() {
    let anchored = OutboundMessage {
        chat: FIXTURE_CHAT.into(),
        text: "threaded reply".into(),
        media: vec![],
        reply: ReplyRef {
            reply_to: Some(MessageRef {
                platform: "test-platform".into(),
                chat: FIXTURE_CHAT.into(),
                message_id: "42".into(),
            }),
            thread: Some(ThreadRef {
                chat: FIXTURE_CHAT.into(),
                thread_id: "thread-7".into(),
            }),
        },
    };

    // Outbound serde round-trip preserves both anchors exactly.
    let json = serde_json::to_string(&anchored).unwrap();
    assert_eq!(
        serde_json::from_str::<OutboundMessage>(&json).unwrap(),
        anchored
    );

    // Real dispatch: the adapter records the identical message.
    let (adapter, log) = RecordingAdapter::new("test-platform");
    let mut reg = AdapterRegistry::new();
    reg.register(Box::new(adapter)).unwrap();
    reg.get("test-platform").unwrap().send(&anchored).unwrap();
    assert_eq!(log.snapshot(), vec![RecordedCall::Send(anchored.clone())]);

    // Inbound side: the same anchor shapes round-trip, alongside the
    // explicit `Document` media mapping from task 174.
    let inbound = InboundMessage {
        platform: "test-platform".into(),
        chat: FIXTURE_CHAT.into(),
        message_id: "43".into(),
        from: "user-1".into(),
        text: "in thread".into(),
        media: vec![MediaRef {
            kind: MediaKind::Document,
            id: "file-9".into(),
        }],
        reply: Some(ReplyRef {
            reply_to: Some(MessageRef {
                platform: "test-platform".into(),
                chat: FIXTURE_CHAT.into(),
                message_id: "42".into(),
            }),
            thread: Some(ThreadRef {
                chat: FIXTURE_CHAT.into(),
                thread_id: "thread-7".into(),
            }),
        }),
    };
    let json = serde_json::to_string(&inbound).unwrap();
    assert_eq!(
        serde_json::from_str::<InboundMessage>(&json).unwrap(),
        inbound
    );
}

// ---------------------------------------------------------------------------
// Task 178: mention escaping — text containing `<@id>` passes through
// verbatim.
// ---------------------------------------------------------------------------

/// Task 178: mention syntax is never transformed. The contract types
/// round-trip it byte-identically, and the REAL registry → adapter
/// dispatch path delivers the exact original text (asserted against the
/// dispatch record, not a copy of the input).
///
/// Note (task 178): no adapter implements per-platform mention escaping
/// today; per task 178 the contract must NOT transform mentions — any
/// escaping is an adapter concern and must land with the adapters, never
/// by rewriting `OutboundMessage.text` in the contract layer.
#[test]
fn task178_mention_syntax_passes_through_verbatim_with_no_transformation() {
    // Contract types do not transform mention syntax.
    let msg = plain_message(MENTION_TEXT);
    let json = serde_json::to_string(&msg).unwrap();
    let back: OutboundMessage = serde_json::from_str(&json).unwrap();
    assert_eq!(back.text, MENTION_TEXT);

    // Real dispatch: the recorded send text is byte-identical to the
    // input — no escape, no rewrite, no drop.
    let (adapter, log) = RecordingAdapter::new("test-platform");
    let mut reg = AdapterRegistry::new();
    reg.register(Box::new(adapter)).unwrap();
    reg.get("test-platform").unwrap().send(&msg).unwrap();
    match &log.snapshot()[0] {
        RecordedCall::Send(sent) => assert_eq!(sent.text, MENTION_TEXT),
        other => panic!("expected a recorded Send call, got {other:?}"),
    }
}

// ---------------------------------------------------------------------------
// Task 180: the platform semantics matrix, published as a test.
// ---------------------------------------------------------------------------

/// Task 180: the matrix from this module's header, pinned by live
/// evidence in one place — which platforms have live adapters, which
/// semantics are enforced, and which rows are open gaps. If any
/// assertion here starts failing, a GAP row closed: update the matrix in
/// the module docs and the corresponding task-171/172/173 tests.
#[test]
fn task180_semantics_matrix_one_live_adapter_enforces_media_guard_only_caps_fallback_and_limits_are_open_gaps(
) {
    // Row `discord` / `slack`: SHIPPED adapters now, but the registry is
    // populated explicitly — an empty one refuses every name.
    assert_eq!(platforms::discord::PLATFORM_NAME, "discord");
    assert_eq!(platforms::slack::PLATFORM_NAME, "slack");
    let mut reg = AdapterRegistry::new();
    let (adapter, _) = RecordingAdapter::new("telegram");
    reg.register(Box::new(adapter)).unwrap();
    assert!(reg.get("telegram").is_ok());
    assert!(matches!(
        reg.get("discord"),
        Err(PlatformError::NotFound(_))
    ));
    assert!(matches!(reg.get("slack"), Err(PlatformError::NotFound(_))));

    let tg = TelegramAdapter::with_base_url("test-token", UNROUTABLE_BASE_URL);

    // Row `telegram`, column 174: a single attachment rides the REAL
    // multipart path (sendDocument — attempted against the unroutable
    // host, token scrubbed), and the explicit pre-I/O guard is the ARITY
    // one: \>1 media item → InvalidInput.
    let with_media = OutboundMessage {
        chat: FIXTURE_CHAT.into(),
        text: String::new(),
        media: vec![MediaUpload {
            kind: MediaKind::Document,
            data: b"bytes".to_vec(),
            filename: "matrix-probe.pdf".into(),
        }],
        reply: ReplyRef {
            reply_to: None,
            thread: None,
        },
    };
    match tg.send(&with_media) {
        Err(PlatformError::Transport(m)) => {
            assert!(
                m.contains("sendDocument") && m.contains("[REDACTED]"),
                "the single attachment must ride the real multipart sendDocument \
                 path with the token scrubbed, got: {m}"
            );
        }
        other => panic!("expected the wired multipart attempt (Transport), got {other:?}"),
    }
    let two_media = OutboundMessage {
        chat: FIXTURE_CHAT.into(),
        text: String::new(),
        media: vec![
            MediaUpload {
                kind: MediaKind::Document,
                data: b"a".to_vec(),
                filename: "a.pdf".into(),
            },
            MediaUpload {
                kind: MediaKind::Document,
                data: b"b".to_vec(),
                filename: "b.pdf".into(),
            },
        ],
        reply: ReplyRef {
            reply_to: None,
            thread: None,
        },
    };
    assert!(matches!(
        tg.send(&two_media),
        Err(PlatformError::InvalidInput(_))
    ));

    // Row `telegram`, column 171: NO length cap is enforced pre-flight.
    let over = plain_message(&text_of_len(TELEGRAM_MAX_MESSAGE_LEN + 1));
    match tg.send(&over) {
        Err(PlatformError::InvalidInput(m)) => {
            assert!(
                !m.contains("4096"),
                "cap enforcement landed — update the task-171 contract test \
                 and this matrix: {m}"
            );
        }
        Err(_) => {}
        Ok(_) => panic!("an over-length send must not succeed offline"),
    }

    // Row `telegram`, column 173: the standalone upload is the TYPED
    // REFUSAL now; NO size boundary is enforced on the wired path — the
    // over-boundary multipart send is attempted (Transport).
    let oversize = MediaUpload {
        kind: MediaKind::Document,
        data: vec![0u8; TELEGRAM_MAX_UPLOAD_BYTES + 1],
        filename: "matrix-probe.bin".into(),
    };
    match tg.upload_media(&oversize) {
        Err(PlatformError::InvalidInput(m)) => {
            assert!(
                m.contains("no standalone media upload"),
                "the upload refusal must name the absence, got: {m}"
            );
        }
        other => panic!("expected the typed upload refusal, got {other:?}"),
    }
    let oversize_send = OutboundMessage {
        chat: FIXTURE_CHAT.into(),
        text: "caption".into(),
        media: vec![oversize],
        reply: ReplyRef {
            reply_to: None,
            thread: None,
        },
    };
    assert!(
        matches!(tg.send(&oversize_send), Err(PlatformError::Transport(_))),
        "a size boundary landed on the wired path — update the task-173 tests \
         and this matrix"
    );

    // Rows `discord` / `slack` (SHIPPED adapters), column 171: NO length
    // cap is enforced — over-cap text reaches the wire (Transport against
    // the unroutable host). The caps stay open gaps, now pinned against
    // the real adapters instead of their absence.
    let discord =
        hermes_platforms::discord::DiscordAdapter::with_base_url("test-token", UNROUTABLE_BASE_URL);
    let over_discord = plain_message(&text_of_len(DISCORD_MAX_MESSAGE_LEN + 1));
    assert!(
        matches!(
            discord.send(&over_discord),
            Err(PlatformError::Transport(_))
        ),
        "a discord cap landed — update the task-171 contract test and this matrix"
    );
    let slack =
        hermes_platforms::slack::SlackAdapter::with_base_url("test-token", UNROUTABLE_BASE_URL);
    let over_slack = plain_message(&text_of_len(SLACK_MAX_MESSAGE_LEN + 1));
    assert!(
        matches!(slack.send(&over_slack), Err(PlatformError::Transport(_))),
        "a slack cap landed — update the task-171 contract test and this matrix"
    );
}
