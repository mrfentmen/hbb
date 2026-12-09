//! Telegram platform package entry (P4).
//!
//! PARITY: `plugins/platforms/telegram/__init__.py` @ 5d59366 (whole module):
//! `from .adapter import register` + `__all__ = ["register"]`. Values are
//! independent literals from the adapter's `register()`.
//! Adapter body is a separate missing row; `register` records the entry
//! contract only.

use crate::{PlatformRegistration, PluginCtx};

/// Upstream `register_platform(name="telegram", …)`.
pub const PLATFORM_NAME: &str = "telegram";

// PARITY: `register(ctx)` entry point.
/// Package entry point — registers Telegram with the plugin system.
pub fn register(ctx: &dyn PluginCtx) {
    ctx.register_platform(PlatformRegistration {
        name: PLATFORM_NAME.to_string(),
        label: "Telegram".to_string(),
        required_env: vec!["TELEGRAM_BOT_TOKEN".to_string()],
        install_hint: "Run `hermes setup` to install Telegram support.".to_string(),
    });
}

// PARITY: `plugins/platforms/telegram/telegram_ingress.py` @ a6d60ed (79 LOC).
// A shared contact has no `text`, so no text/media handler matches it; render it
// as a text turn. A photo/album still buffered when /stop, /new or /reset ends
// the session must not flush into a new turn after that reset boundary.
// Divergence: the async PTB handler's adapter calls (authorization, group
// observation, event building) belong to the gateway adapter, not this crate;
// the handler's branch structure is exposed as `contact_disposition` and the
// buffer/task state it mutates is ported verbatim. No process environment or
// sockets are read here.
pub mod telegram_ingress {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;

    /// A Telegram `Contact`: only fields the upstream renderer reads.
    #[derive(Debug, Clone, Default, PartialEq, Eq)]
    pub struct Contact {
        pub first_name: Option<String>,
        pub last_name: Option<String>,
        pub phone_number: Option<String>,
        /// Telegram's optional integer `user_id`; 0 is absent to upstream.
        pub user_id: Option<i64>,
        pub vcard: Option<String>,
    }

    /// The agent-facing text block for a Telegram `Contact`.
    ///
    /// Header first, then non-empty Name / Phone / Telegram user id lines,
    /// then a `vCard:` marker and the raw card. Matches upstream's `if value`
    /// truthiness: empty strings and a zero user id add no line.
    pub fn contact_text(contact: &Contact) -> String {
        let mut parts = vec!["[The user shared a contact card.]".to_string()];
        let name = [contact.first_name.as_deref(), contact.last_name.as_deref()]
            .into_iter()
            .flatten()
            .filter(|p| !p.is_empty())
            .collect::<Vec<&str>>()
            .join(" ");
        let user_id = contact
            .user_id
            .filter(|id| *id != 0)
            .map(|id| id.to_string());
        for (label, value) in [
            ("Name", Some(name.as_str())),
            ("Phone", contact.phone_number.as_deref()),
            ("Telegram user id", user_id.as_deref()),
        ] {
            if let Some(value) = value.filter(|v| !v.is_empty()) {
                parts.push(format!("{label}: {value}"));
            }
        }
        if let Some(vcard) = contact.vcard.as_deref().filter(|v| !v.is_empty()) {
            parts.push("vCard:".to_string());
            parts.push(vcard.to_string());
        }
        parts.join("\n")
    }

    /// Outcome of a contact update, matching `_handle_contact_message`'s
    /// branch order. `proceed` is `_should_process_message`; `observe` is
    /// `_should_observe_unmentioned_group_message`.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum ContactDisposition {
        /// No contact on the effective message: nothing to do.
        NoContact,
        /// Sender not authorized: log and drop.
        Blocked,
        /// Unmentioned group chatter: keep the card for a later mention.
        Observe,
        /// Deliver the rendered card as a text turn.
        Turn,
    }

    /// Pure gate for the contact handler. A card delivered as a turn or held
    /// for observation is rendered with `contact_text` by the caller.
    pub fn contact_disposition(
        has_contact: bool,
        authorized: bool,
        proceed: bool,
        observe: bool,
    ) -> ContactDisposition {
        if !has_contact {
            ContactDisposition::NoContact
        } else if !authorized {
            ContactDisposition::Blocked
        } else if !proceed {
            if observe {
                ContactDisposition::Observe
            } else {
                ContactDisposition::NoContact
            }
        } else {
            ContactDisposition::Turn
        }
    }

    /// One buffered burst/album entry with the session it will surface as a
    /// turn for. `key` is the upstream dict key (batch key / album id).
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct BufferedEvent {
        pub key: String,
        pub session_key: String,
    }

    /// Shared cancellation state of a pending flush. A clone stays valid after
    /// the task is removed from its buffer map, so a caller can prove the
    /// reset boundary cancelled it.
    #[derive(Debug, Clone, Default)]
    pub struct CancelFlag(Arc<AtomicBool>);

    impl CancelFlag {
        /// Whether cancellation was observed on this flush.
        pub fn is_cancelled(&self) -> bool {
            self.0.load(Ordering::SeqCst)
        }
    }

    /// One pending flush timer for a buffered burst/album.
    #[derive(Debug, Clone)]
    pub struct FlushTask {
        pub key: String,
        /// Mirrors asyncio `Task.done()`: a finished timer is not cancelled.
        pub done: bool,
        cancelled: CancelFlag,
    }

    impl FlushTask {
        pub fn new(key: impl Into<String>, done: bool) -> Self {
            Self {
                key: key.into(),
                done,
                cancelled: CancelFlag::default(),
            }
        }

        /// Handle that observes cancellation after this task is dropped.
        pub fn cancel_flag(&self) -> CancelFlag {
            self.cancelled.clone()
        }
    }

    /// The two photo-burst and two album buffers the Telegram adapter holds.
    /// Values are caller-owned; this crate never creates timers or reads env.
    #[derive(Debug, Clone, Default)]
    pub struct MediaBuffers {
        pub pending_photo_batches: Vec<BufferedEvent>,
        pub photo_batch_tasks: Vec<FlushTask>,
        pub media_group_events: Vec<BufferedEvent>,
        pub media_group_tasks: Vec<FlushTask>,
    }

    /// Drop every buffered event whose session is `session_key`, removing and
    /// cancelling its flush task unless the task is already done. Returns the
    /// number of buffered events dropped.
    fn drop_matching(
        pending: &mut Vec<BufferedEvent>,
        tasks: &mut Vec<FlushTask>,
        session_key: &str,
    ) -> usize {
        let keys: Vec<String> = pending
            .iter()
            .filter(|buffered| buffered.session_key == session_key)
            .map(|buffered| buffered.key.clone())
            .collect();
        pending.retain(|buffered| buffered.session_key != session_key);
        let mut dropped = 0;
        for key in keys {
            if let Some(index) = tasks.iter().position(|task| task.key == key) {
                let task = tasks.remove(index);
                if !task.done {
                    task.cancelled.0.store(true, Ordering::SeqCst);
                }
            }
            dropped += 1;
        }
        dropped
    }

    /// Drop `session_key`'s buffered photo bursts and albums so they cannot
    /// surface as a turn after a reset boundary. Returns the count dropped.
    pub fn discard_session_media_buffers(buffers: &mut MediaBuffers, session_key: &str) -> usize {
        drop_matching(
            &mut buffers.pending_photo_batches,
            &mut buffers.photo_batch_tasks,
            session_key,
        ) + drop_matching(
            &mut buffers.media_group_events,
            &mut buffers.media_group_tasks,
            session_key,
        )
    }
}

// PARITY: `plugins/platforms/telegram/telegram_overflow_edit.py` @ a6d60ed (86 LOC).
// An oversized final/preview edit goes out as an edit of the existing message plus replies to the
// previous chunk, so later quote-replies resolve through the sent-text index (#147287). The first
// chunk's failure is the only hard failure; a later stop is a retryable partial delivery.
// Divergences: the splitter (`telegram_chunking`), text helpers (`telegram_split`) and Bot API
// calls are caller-supplied seams — those are separate upstream modules, not this one. Upstream's
// logger calls are omitted; the typed result carries every fact the host would log.
pub mod telegram_overflow_edit {
    use serde_json::{json, Map, Value};

    /// The warning template upstream passes to its MarkdownV2-then-plain edit fallback.
    pub const EDIT_FALLBACK_WARNING: &str = concat!(
        "[%s] Overflow split: MarkdownV2 first-chunk edit failed, ",
        "falling back to plain text: %s"
    );

    /// Outcome of one continuation send. A flood refusal posted nothing, so the rest is known
    /// undelivered; `Failed` leaves that uncertain.
    #[derive(Debug, Clone, PartialEq)]
    pub enum ContinuationOutcome {
        Sent(String),
        Flooded {
            error: Option<String>,
            retry_after: Option<f64>,
        },
        Failed,
    }

    /// One continuation send, with the reply anchor and thread metadata the adapter needs.
    pub struct ContinuationRequest<'a> {
        pub chat_id: &'a str,
        pub chunk: &'a str,
        pub reply_to_id: Option<i64>,
        pub thread_kwargs: &'a Map<String, Value>,
        pub thread_id: Option<&'a str>,
        pub metadata: &'a Map<String, Value>,
        pub finalize: bool,
    }

    /// Observable subset of the gateway's `SendResult` that this path returns.
    #[derive(Debug, Clone, PartialEq)]
    pub struct OverflowResult {
        pub success: bool,
        pub message_id: Option<String>,
        pub error: Option<String>,
        pub retryable: bool,
        pub retry_after: Option<f64>,
        pub raw_response: Map<String, Value>,
        pub continuation_message_ids: Vec<String>,
    }

    impl OverflowResult {
        fn delivered(message_id: String, continuation_message_ids: Vec<String>) -> Self {
            Self {
                success: true,
                message_id: Some(message_id),
                error: None,
                retryable: false,
                retry_after: None,
                raw_response: Map::new(),
                continuation_message_ids,
            }
        }

        fn first_edit_failed(error: String) -> Self {
            Self {
                success: false,
                message_id: None,
                error: Some(error),
                retryable: false,
                retry_after: None,
                raw_response: Map::new(),
                continuation_message_ids: Vec::new(),
            }
        }
    }

    /// Capabilities the upstream module reads off its adapter. All of them are data or caller
    /// code; nothing here reads the process environment, config, or the network.
    pub trait OverflowAdapter {
        fn format_message(&self, text: &str) -> String;
        fn separate_chunk_indicator(&self, text: &str) -> String;
        fn quotable_text(&self, text: &str) -> String;
        fn strip_mdv2(&self, text: &str) -> String;
        fn redact_error(&self, error: &str) -> String;

        fn edit_markdown_or_plain(
            &mut self,
            chat_id: &str,
            message_id: &str,
            formatted: &str,
            plain: &str,
            warning: &str,
        ) -> Result<(), String>;
        fn edit_text(&mut self, chat_id: &str, message_id: &str, text: &str) -> Result<(), String>;
        fn record_sent_text(&mut self, chat_id: &str, message_id: &str, content: &str);
        fn metadata_thread_id(&self, metadata: &Map<String, Value>) -> Option<String>;
        fn thread_kwargs_for_send(
            &self,
            chat_id: &str,
            thread_id: Option<&str>,
            metadata: &Map<String, Value>,
            reply_to_message_id: Option<i64>,
        ) -> Map<String, Value>;
        fn send_continuation(&mut self, request: &ContinuationRequest<'_>) -> ContinuationOutcome;
    }

    /// `re.sub(r" \(\d+/\d+\)$", "", text)` for the visible delivered prefix.
    fn strip_chunk_indicator(text: &str) -> &str {
        let Some(at) = text.rfind(" (") else {
            return text;
        };
        let inner = &text[at + 2..];
        let Some(body) = inner.strip_suffix(')') else {
            return text;
        };
        let Some((count, total)) = body.split_once('/') else {
            return text;
        };
        if !count.is_empty()
            && !total.is_empty()
            && count.bytes().all(|c| c.is_ascii_digit())
            && total.bytes().all(|c| c.is_ascii_digit())
        {
            &text[..at]
        } else {
            text
        }
    }

    /// Facts fixed for the whole split; grouped so the result builder stays small.
    struct PartialPlan<'a> {
        message_id: &'a str,
        effective: &'a [String],
        raw_chunks: &'a [String],
        finalize: bool,
    }

    fn partial_result<A: OverflowAdapter>(
        adapter: &A,
        plan: &PartialPlan<'_>,
        delivered_chunks: &[String],
        continuation_ids: &[String],
        prev_id: &str,
        flood: Option<(Option<String>, Option<f64>)>,
    ) -> OverflowResult {
        let delivered_prefix: String = plan
            .raw_chunks
            .iter()
            .take(delivered_chunks.len())
            .map(strip_chunk_indicator)
            .collect();
        let mut raw = Map::new();
        raw.insert("partial_overflow".to_string(), Value::Bool(true));
        raw.insert(
            "delivered_chunks".to_string(),
            json!(1 + continuation_ids.len()),
        );
        raw.insert("total_chunks".to_string(), json!(plan.effective.len()));
        raw.insert("last_message_id".to_string(), json!(prev_id));
        raw.insert("delivered_prefix".to_string(), json!(delivered_prefix));
        raw.insert(
            "continuation_message_ids".to_string(),
            json!(continuation_ids),
        );
        if let Some((error, retry_after)) = &flood {
            if plan.finalize {
                let undelivered: Vec<String> = plan
                    .effective
                    .iter()
                    .skip(delivered_chunks.len())
                    .map(|rest| {
                        let formatted = adapter.format_message(rest);
                        adapter.separate_chunk_indicator(&formatted)
                    })
                    .collect();
                raw.insert("undelivered_chunks".to_string(), json!(undelivered));
                let mut delivered_ids = vec![plan.message_id.to_string()];
                delivered_ids.extend_from_slice(continuation_ids);
                raw.insert("delivered_message_ids".to_string(), json!(delivered_ids));
            }
            return OverflowResult {
                success: false,
                message_id: Some(prev_id.to_string()),
                error: error.clone(),
                retryable: true,
                retry_after: *retry_after,
                raw_response: raw,
                continuation_message_ids: continuation_ids.to_vec(),
            };
        }
        OverflowResult {
            success: false,
            message_id: Some(prev_id.to_string()),
            error: Some("overflow_continuation_failed".to_string()),
            retryable: true,
            retry_after: None,
            raw_response: raw,
            continuation_message_ids: continuation_ids.to_vec(),
        }
    }

    /// Everything the caller fixes before the split starts. `chunks` are the emphasis-carried
    /// pieces from `telegram_chunking`; `raw_chunks` are their uncarried cuts for the prefix.
    pub struct OverflowRequest<'a> {
        pub chat_id: &'a str,
        pub message_id: &'a str,
        pub content: &'a str,
        pub chunks: &'a [String],
        pub raw_chunks: &'a [String],
        pub finalize: bool,
        pub metadata: &'a Map<String, Value>,
    }

    /// Edit chunk 1 in place, send the rest as replies to the previous chunk, and return the last
    /// message id so the consumer keeps editing the newest message.
    pub fn edit_overflow_split<A: OverflowAdapter>(
        adapter: &mut A,
        request: &OverflowRequest<'_>,
    ) -> OverflowResult {
        let OverflowRequest {
            chat_id,
            message_id,
            content,
            chunks,
            raw_chunks,
            finalize,
            metadata,
        } = request;
        let effective: Vec<String> = if chunks.len() <= 1 {
            vec![(*content).to_string()]
        } else {
            chunks.to_vec()
        };
        let first = &effective[0];
        let first_edit = if *finalize {
            let formatted = adapter.format_message(first);
            let formatted = adapter.separate_chunk_indicator(&formatted);
            let plain = adapter.strip_mdv2(first);
            adapter.edit_markdown_or_plain(
                chat_id,
                message_id,
                &formatted,
                &plain,
                EDIT_FALLBACK_WARNING,
            )
        } else {
            adapter.edit_text(chat_id, message_id, first)
        };
        if let Err(error) = first_edit {
            // An identical first chunk is not a failure: still send the continuations.
            if !error.to_ascii_lowercase().contains("not modified") {
                return OverflowResult::first_edit_failed(adapter.redact_error(&error));
            }
        }
        if *finalize {
            let quoted = adapter.quotable_text(first);
            adapter.record_sent_text(chat_id, message_id, &quoted);
        }

        let plan = PartialPlan {
            message_id,
            effective: &effective,
            raw_chunks,
            finalize: *finalize,
        };
        let thread_id = adapter.metadata_thread_id(metadata);
        let mut continuation_ids: Vec<String> = Vec::new();
        let mut delivered_chunks: Vec<String> = vec![first.clone()];
        let mut prev_id = message_id.to_string();
        for chunk in effective.iter().skip(1) {
            let reply_to = prev_id.parse::<i64>().ok();
            let thread_kwargs = adapter.thread_kwargs_for_send(
                chat_id,
                thread_id.as_deref(),
                metadata,
                reply_to,
            );
            let continuation = ContinuationRequest {
                chat_id,
                chunk,
                reply_to_id: reply_to,
                thread_kwargs: &thread_kwargs,
                thread_id: thread_id.as_deref(),
                metadata,
                finalize: *finalize,
            };
            let outcome = adapter.send_continuation(&continuation);
            match outcome {
                ContinuationOutcome::Sent(sent_id) => {
                    let new_id = if sent_id.is_empty() {
                        prev_id.clone()
                    } else {
                        sent_id
                    };
                    if *finalize && new_id != prev_id {
                        let quoted = adapter.quotable_text(chunk);
                        adapter.record_sent_text(chat_id, &new_id, &quoted);
                    }
                    continuation_ids.push(new_id.clone());
                    delivered_chunks.push(chunk.clone());
                    prev_id = new_id;
                }
                ContinuationOutcome::Flooded { error, retry_after } => {
                    return partial_result(
                        adapter,
                        &plan,
                        &delivered_chunks,
                        &continuation_ids,
                        &prev_id,
                        Some((error, retry_after)),
                    );
                }
                ContinuationOutcome::Failed => {
                    return partial_result(
                        adapter,
                        &plan,
                        &delivered_chunks,
                        &continuation_ids,
                        &prev_id,
                        None,
                    );
                }
            }
        }
        let last = continuation_ids
            .last()
            .cloned()
            .unwrap_or_else(|| message_id.to_string());
        OverflowResult::delivered(last, continuation_ids)
    }
}
