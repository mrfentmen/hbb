//! Cron's standalone delivery lane: the out-of-process send for a target the
//! live adapter did not deliver, and the delivery-ledger hand-off for a payload
//! both lanes failed.
//!
//! PARITY: `cron/scheduler_delivery_standalone.py` @ a6d60ed and
//! `tests/cron/test_cron_standalone_queue_gates.py`,
//! `test_cron_standalone_no_duplicate_replay.py`,
//! `test_cron_reconnect_only_rejection.py`.
//!
//! The two invariants are anti-duplication rules. A standalone timeout or a
//! lost answer leaves `standalone_in_flight` set: the payload may already be in
//! the chat, so it must never be queued for a post-reconnect replay. Queueing
//! is allowed only after a definitive, provably-never-left failure, and only
//! for a live rejection the adapter flagged retryable (or the reconnect-only
//! `send_path_degraded` string).
//!
//! Divergence: upstream runs an `asyncio.run` sender with a `wait_for` bound
//! and a thread fallback for a running loop. Rust's seam is a synchronous
//! [`StandaloneSender`] run on a worker thread with a receive deadline; there
//! is no asyncio loop to fall back from. The gateway ledger and platform
//! senders are supplied by their owning lanes through [`DeliveryLedger`] and
//! [`StandaloneSender`] — this crate owns the gates, keys, ids, and notes.

use std::fmt;
use std::sync::{mpsc, Arc};
use std::thread;
use std::time::Duration;

/// Live rejections that prove nothing was sent only when the adapter flagged
/// them retryable (`_PRE_SEND_LIVE_REJECTIONS`).
pub const PRE_SEND_LIVE_REJECTIONS: [&str; 1] = ["Not connected"];
/// `gateway.delivery_ledger._RUNTIME_RETRYABLE_ERRORS`.
pub const RECONNECT_ONLY_ERROR: &str = "send_path_degraded";
/// `gateway.platforms._shared._NEVER_LEFT_ERRORS` — names, not messages.
pub const NEVER_LEFT_ERRORS: [&str; 8] = [
    "ConnectError",
    "ConnectTimeout",
    "PoolTimeout",
    "ClientConnectorError",
    "ClientConnectorDNSError",
    "ClientProxyConnectionError",
    "ConnectionTimeoutError",
    "ConnectionRefusedError",
];

/// `gateway.platforms.helpers.MIN_MEDIA_UPLOAD_RATE` (B/s).
const MIN_MEDIA_UPLOAD_RATE: f64 = 128.0 * 1024.0;
/// `gateway.platforms.helpers.MEDIA_UPLOAD_DEADLINE_MAX` (s).
const MEDIA_UPLOAD_DEADLINE_MAX: f64 = 3600.0;

/// An exception chain: `request_never_left` walks causes and contexts, never
/// just the top-level message.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ErrorChain {
    pub name: String,
    pub cause: Option<Box<ErrorChain>>,
    pub context: Option<Box<ErrorChain>>,
}

impl fmt::Display for ErrorChain {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.name)
    }
}

/// One on-disk attachment. URLs and ids have size 0 upstream, so they do not
/// widen the send deadline.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MediaFile {
    pub bytes: u64,
    pub is_voice: bool,
}

/// The adapter's in-process redelivery arming callback.
pub type FloodScheduler = Arc<dyn Fn(&str, Option<&str>) + Send + Sync>;

/// The fields of `_TargetDelivery` the standalone lane reads.
#[derive(Clone, Default)]
pub struct TargetDelivery {
    pub job_id: String,
    /// `t.where` — already includes the thread topic when there is one.
    pub where_label: String,
    pub platform_name: String,
    pub chat_id: String,
    pub thread_id: Option<String>,
    pub live_error: Option<String>,
    pub live_retryable: bool,
    pub adapter_profile: Option<String>,
    /// Whether the cron worker can marshal onto a gateway loop.
    pub has_loop: bool,
    pub flood_scheduler: Option<FloodScheduler>,
    pub standalone_in_flight: bool,
    pub notify_delivery: bool,
    pub force_document: bool,
}

/// A standalone sender's result envelope (`delivery_state` reads it).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StandaloneSendResult {
    pub error: Option<String>,
    pub retryable: bool,
    pub delivery: Option<String>,
    pub warnings: Vec<String>,
}

/// The real sender seam (`gateway.outbound.send._send_to_platform`).
pub trait StandaloneSender: Send + Sync {
    fn send(
        &self,
        target: &TargetDelivery,
        content: &str,
        media_files: &[MediaFile],
        notify: bool,
        force_document: bool,
    ) -> Result<StandaloneSendResult, ErrorChain>;
}

/// `(result, None)` or `(None, error)` from `_standalone_send`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StandaloneSendOutcome {
    pub result: Option<StandaloneSendResult>,
    pub error: Option<String>,
}

/// One row handed to the gateway delivery ledger.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Obligation {
    pub id: String,
    pub session_key: String,
    pub platform: String,
    pub chat_id: String,
    pub thread_id: Option<String>,
    pub content: String,
    pub adapter_profile: Option<String>,
    pub error: String,
}

/// The delivery-ledger seam (`gateway.delivery_ledger`).
pub trait DeliveryLedger {
    fn enabled(&self) -> bool;
    fn record_obligation(&self, obligation: &Obligation) -> Result<(), String>;
    fn mark_failed(&self, id: &str, error: &str) -> Result<(), String>;
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct QueueOutcome {
    pub obligation: Option<Obligation>,
    pub note: Option<String>,
}

/// `gateway.delivery_ledger.is_reconnect_only`: trimmed, lowercased exact match.
pub fn is_reconnect_only(error: Option<&str>) -> bool {
    error
        .unwrap_or("")
        .trim()
        .eq_ignore_ascii_case(RECONNECT_ONLY_ERROR)
}

/// `gateway.platforms._shared.request_never_left`: walk cause and context
/// chains; a name in [`NEVER_LEFT_ERRORS`] proves the request never left.
pub fn request_never_left(error: &ErrorChain) -> bool {
    let mut seen: Vec<*const ErrorChain> = Vec::new();
    let mut stack = vec![error];
    while let Some(current) = stack.pop() {
        let ptr = current as *const ErrorChain;
        if seen.contains(&ptr) {
            continue;
        }
        seen.push(ptr);
        if NEVER_LEFT_ERRORS.contains(&current.name.as_str()) {
            return true;
        }
        if let Some(cause) = &current.cause {
            stack.push(cause);
        }
        if let Some(context) = &current.context {
            stack.push(context);
        }
    }
    false
}

/// `gateway.platforms._shared.delivery_state`: only NONE licenses a replay.
pub fn delivery_state(result: &StandaloneSendResult) -> &'static str {
    if result.error.is_none() {
        return "delivered";
    }
    match result.delivery.as_deref() {
        Some("partial") => "partial",
        Some("uncertain") => "uncertain",
        Some("none") => "none",
        _ if result.retryable => "none",
        _ => "uncertain",
    }
}

/// `cron.scheduler_script._media_scaled_timeout`: widen by 1.5x upload time,
/// never below `base`, never above one hour.
pub fn media_scaled_timeout(base: f64, media_files: &[MediaFile]) -> f64 {
    let upload_seconds: f64 = media_files
        .iter()
        .map(|media| media.bytes as f64)
        .sum::<f64>()
        / MIN_MEDIA_UPLOAD_RATE;
    if upload_seconds <= 0.0 {
        return base;
    }
    base.max(MEDIA_UPLOAD_DEADLINE_MAX.min(base + 1.5 * upload_seconds))
}

/// `gateway.delivery_ledger.compute_obligation_id`: first 24 hex chars of
/// SHA-256(`session|message_ref|content`). SHA-256 is inlined so the crate
/// gains no dependency for one stable id.
pub fn compute_obligation_id(session_key: &str, message_ref: &str, content: &str) -> String {
    let text = format!("{session_key}|{message_ref}|{content}");
    let digest = sha256(text.as_bytes());
    let mut id = String::with_capacity(24);
    for &byte in digest.iter().take(12) {
        id.push_str(&format!("{byte:02x}"));
    }
    id
}

/// `cron.scheduler_delivery_standalone._standalone_send` with a synchronous
/// sender seam. A timed-out worker thread is left running: the dispatch shield
/// in upstream has the same in-flight ambiguity, so the caller must not queue.
pub fn standalone_send(
    target: &mut TargetDelivery,
    content: &str,
    media_files: &[MediaFile],
    base_timeout: f64,
    interpreter_shutting_down: bool,
    sender: Arc<dyn StandaloneSender>,
) -> StandaloneSendOutcome {
    let send_timeout = media_scaled_timeout(base_timeout, media_files);
    let shutdown_msg = format!(
        "delivery to {} skipped — interpreter is shutting down",
        target.where_label
    );
    let warned = |msg: String| {
        log::warn!("Job '{}': {}", target.job_id, msg);
        StandaloneSendOutcome {
            result: None,
            error: Some(msg),
        }
    };
    if interpreter_shutting_down {
        return warned(shutdown_msg);
    }
    if content.trim().is_empty() && media_files.is_empty() {
        return warned(format!(
            "standalone send skipped (empty text and no media) for {}",
            target.where_label
        ));
    }

    let snapshot = target.clone();
    let content = content.to_owned();
    let media = media_files.to_vec();
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let result = sender.send(
            &snapshot,
            &content,
            &media,
            snapshot.notify_delivery,
            snapshot.force_document,
        );
        let _ = tx.send(result);
    });
    match rx.recv_timeout(Duration::from_secs_f64(send_timeout)) {
        Ok(Ok(result)) => StandaloneSendOutcome {
            result: Some(result),
            error: None,
        },
        Ok(Err(err)) => failed(target, &err),
        Err(mpsc::RecvTimeoutError::Timeout) => in_flight(target, send_timeout),
        Err(mpsc::RecvTimeoutError::Disconnected) => failed(
            target,
            &ErrorChain {
                name: "sender thread ended without a result".to_owned(),
                ..Default::default()
            },
        ),
    }
}

fn failed(target: &mut TargetDelivery, err: &ErrorChain) -> StandaloneSendOutcome {
    let msg = format!("delivery to {} failed: {err}", target.where_label);
    log::error!("Job '{}': {}", target.job_id, msg);
    target.standalone_in_flight |= !request_never_left(err);
    StandaloneSendOutcome {
        result: None,
        error: Some(msg),
    }
}

fn in_flight(target: &mut TargetDelivery, seconds: f64) -> StandaloneSendOutcome {
    let msg = format!(
        "standalone send to {} timed out after {}s (the send may still be in flight)",
        target.where_label,
        format_seconds(seconds)
    );
    log::error!("Job '{}': {}", target.job_id, msg);
    target.standalone_in_flight = true;
    StandaloneSendOutcome {
        result: None,
        error: Some(msg),
    }
}

fn format_seconds(seconds: f64) -> String {
    if seconds.fract() == 0.0 {
        format!("{}", seconds as u64)
    } else {
        format!("{seconds}")
    }
}

/// `cron.scheduler_delivery_standalone._queue_for_live_reconnect`. A ledger
/// error fails open (no note, no row) like upstream's broad `except`.
pub fn queue_for_live_reconnect(
    target: &TargetDelivery,
    content: &str,
    media_files: &[MediaFile],
    ledger: &dyn DeliveryLedger,
    delivery_errors: &mut Vec<String>,
) -> Result<QueueOutcome, String> {
    let live_error = target.live_error.as_deref().unwrap_or("");
    let retryable = is_reconnect_only(Some(live_error))
        || (target.live_retryable && PRE_SEND_LIVE_REJECTIONS.contains(&live_error));
    if !retryable || !ledger.enabled() {
        return Ok(QueueOutcome::default());
    }

    let session_key = format!("cron:{}:{}", target.platform_name, target.chat_id)
        + &target
            .thread_id
            .as_ref()
            .map(|thread| format!(":{thread}"))
            .unwrap_or_default();
    let message_ref = format!("job:{}", target.job_id);
    let id = compute_obligation_id(&session_key, &message_ref, content);
    let obligation = Obligation {
        id: id.clone(),
        session_key,
        platform: target.platform_name.clone(),
        chat_id: target.chat_id.clone(),
        thread_id: target.thread_id.clone(),
        content: content.to_owned(),
        adapter_profile: target.adapter_profile.clone(),
        error: live_error.to_owned(),
    };
    ledger.record_obligation(&obligation)?;
    ledger.mark_failed(&id, live_error)?;
    if let (true, Some(schedule)) = (target.has_loop, &target.flood_scheduler) {
        schedule.as_ref()(&target.platform_name, target.adapter_profile.as_deref());
    }

    let mut note = format!(
        "queued text for {} for redelivery once the live adapter reconnects",
        target.where_label
    );
    if !media_files.is_empty() {
        note.push_str(&format!(
            " ({} attachment(s) not queued)",
            media_files.len()
        ));
    }
    log::warn!("Job '{}': {}", target.job_id, note);
    delivery_errors.push(note.clone());
    Ok(QueueOutcome {
        obligation: Some(obligation),
        note: Some(note),
    })
}

// SHA-256 (FIPS 180-4), inlined to avoid adding a dependency for one id.
const SHA256_K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

fn sha256(data: &[u8]) -> [u8; 32] {
    let mut h = [
        0x6a09e667u32,
        0xbb67ae85,
        0x3c6ef372,
        0xa54ff53a,
        0x510e527f,
        0x9b05688c,
        0x1f83d9ab,
        0x5be0cd19,
    ];
    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut padded = data.to_vec();
    padded.push(0x80);
    while padded.len() % 64 != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());

    for block in padded.as_chunks::<64>().0 {
        let mut w = [0u32; 64];
        for (i, word) in w.iter_mut().enumerate().take(16) {
            let offset = 4 * i;
            *word = u32::from_be_bytes([
                block[offset],
                block[offset + 1],
                block[offset + 2],
                block[offset + 3],
            ]);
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
            let big_s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = hh
                .wrapping_add(big_s1)
                .wrapping_add(ch)
                .wrapping_add(SHA256_K[i])
                .wrapping_add(w[i]);
            let big_s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = big_s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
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
    let mut digest = [0u8; 32];
    for (i, word) in h.iter().enumerate() {
        digest[4 * i..4 * i + 4].copy_from_slice(&word.to_be_bytes());
    }
    digest
}
