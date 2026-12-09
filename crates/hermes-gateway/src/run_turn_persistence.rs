//! Gateway turn-persistence decisions — port of `gateway/run_turn_persistence.py`
//! (pinned upstream `a6d60ed`, 958 LOC) and the small predicates it calls in
//! `gateway/response_filters.py`, `gateway/run.py`, `gateway/run_turn_context_overflow.py`,
//! `agent/turn_failure_copy.py` and `locales/en.yaml`.
//!
//! The upstream module is a mixin inherited by `GatewayTurnMixin`: most of its methods mutate a
//! live `GatewayRunner`, an async session store or a platform adapter. Those seams do not exist in
//! this crate yet, so this module ports the **decisions** they make as pure functions and returns
//! the side effects as explicit outcomes (session rotation, resume-pending clear, transcript
//! append, delivery). The owning runner layer performs them; no fallback policy lives here.
//!
//! Divergences (RULES §2), all local to this module:
//! - `t()` resolves a layered locale catalog. Only the bundled English strings this module uses
//!   are inlined; the locale-overlay and plugin-pack layers belong to the future config layer.
//! - Log records are not emitted here; the runner logs the outcomes at the same points.
//! - Secret redaction of provider envelopes lives in `gateway/run.py`; it is not duplicated here.
//! - Silence canonicalization drops the Unicode `Cf` and general-punctuation classes that need a
//!   Unicode tables crate; the embedded zero-width/format characters and ASCII punctuation that
//!   occur in the upstream regression cases are handled exactly.

use crate::bot_peer_notices::automatic_notices_allowed;
use serde_json::{Map, Value};

// ---- Copy tables (agent/turn_failure_copy.py, locales/en.yaml @ a6d60ed) -----------------------

/// `agent/turn_failure_copy.py` `FAILED_TURN_NOTICE`.
pub const FAILED_TURN_NOTICE: &str =
    "Your request was not processed. Send it again if you still want me to carry it out.";
/// `agent/turn_failure_copy.py` `PARTIAL_FAILED_TURN_NOTICE`.
pub const PARTIAL_FAILED_TURN_NOTICE: &str =
    "This turn did not complete. Some actions may already have run; verify their effects before resending.";
/// `agent/turn_failure_copy.py` `FAILED_TURN_DISPLAY_KIND`.
pub const FAILED_TURN_DISPLAY_KIND: &str = "failed_turn";
/// `agent/turn_failure_copy.py` `OPEN_TURN_TAIL_ROLES`.
pub const OPEN_TURN_TAIL_ROLES: &[&str] = &["user", "tool"];
/// `agent/turn_explainers.py` `EMPTY_RESPONSE_EXPLANATION`.
pub const EMPTY_RESPONSE_EXPLANATION: &str =
    "{model} didn't produce a reply this time, even after retries. Send `continue` to try again, or switch models with /model.";

/// `gateway.errors.context_overflow` (locale `en`).
pub const CONTEXT_OVERFLOW_REPLY: &str =
    "⚠️ This conversation has grown too long for me to read all at once. Use /compress to shorten the history, or /new to start a fresh conversation.";
/// `gateway.errors.unexpected_silence` (locale `en`); `_unexpected_silence_reply` in run_turn.py.
pub const UNEXPECTED_SILENCE_REPLY: &str =
    "⚠️ The model returned only a silence marker for a message that needed a reply. Try again or rephrase.";
/// `gateway.errors.generic_failed` (locale `en`).
pub const GENERIC_FAILED: &str =
    "⚠️ Something went wrong and I couldn't finish this reply. Use /retry to try again, or /new to start a fresh conversation. Technical details are in the gateway log (`hermes logs`).";
/// `gateway.errors.generic_failed_with_hint` (locale `en`).
pub const GENERIC_FAILED_WITH_HINT: &str =
    "⚠️ Something went wrong and I couldn't finish this reply.{hint}\nUse /retry to try again, or /new to start a fresh conversation. Technical details are in the gateway log (`hermes logs`).";
/// `gateway.errors.session.auto_reset_context_exhausted` (locale `en`).
pub const AUTO_RESET_CONTEXT_EXHAUSTED: &str =
    "\n\n🔄 Session auto-reset — the conversation exceeded the maximum context size and could not be compressed further. Your next message will start a fresh session.";
/// Prefix of `Operation interrupted: …` cancellation metadata (`agent/conversation_loop.py`).
pub const INTERRUPT_WAITING_FOR_MODEL_PREFIX: &str =
    "Operation interrupted: waiting for model response (";

/// `gateway.run` `_STATUS_HINTS`: chat-side next steps keyed by HTTP status.
pub const STATUS_HINTS: &[(u16, &str)] = &[
    (401, "gateway.errors.hint_auth"),
    (402, "gateway.errors.hint_quota"),
    (529, "gateway.errors.hint_overloaded"),
];

/// PARITY: `GatewayTurnPersistenceMixin._STATUS_HINTS` lookup.
pub fn status_hint_key(status_code: u16) -> Option<&'static str> {
    STATUS_HINTS
        .iter()
        .find(|(code, _)| *code == status_code)
        .map(|(_, key)| *key)
}

/// The bundled-English subset of `t()` used by this module. An unknown key falls back to the bare
/// key, matching `agent/i18n.py::t` when no locale layer supplies it.
pub fn translate(key: &str) -> &str {
    match key {
        "gateway.errors.hint_auth" =>
            " Your sign-in to the AI model service has expired or the API key is wrong. Use /login here, or run `{relogin}` on the host.",
        "gateway.errors.hint_quota" =>
            " Your AI model service balance or quota is used up. Top it up on the service's website, or use /model to switch models.",
        "gateway.errors.hint_overloaded" =>
            " The AI model service is temporarily overloaded. Wait a moment, then use /retry.",
        "gateway.errors.hint_rate_limited" =>
            " You are being rate-limited. Please wait a moment and try again.",
        "gateway.errors.hint_usage_limit" =>
            " Your plan's usage limit has been reached. Please wait until it resets.",
        "gateway.errors.hint_usage_limit_resets" =>
            " Your plan's usage limit has been reached. It resets in ~{hours}h.",
        "gateway.errors.hint_rejected" => " The AI model service rejected the request.",
        "gateway.errors.generic_failed" => GENERIC_FAILED,
        "gateway.errors.generic_failed_with_hint" => GENERIC_FAILED_WITH_HINT,
        "gateway.errors.unexpected_silence" => UNEXPECTED_SILENCE_REPLY,
        "gateway.errors.context_overflow" => CONTEXT_OVERFLOW_REPLY,
        "gateway.errors.empty_response_model_label" => "The model",
        "gateway.errors.interrupted_before_start" =>
            "⚠️ Your message was interrupted before processing started (likely by a recent /stop). Please send it again.",
        "gateway.errors.processing_incomplete" => "processing incomplete",
        "gateway.errors.stopped_before_finishing" =>
            "⚠️ I had to stop before finishing{reason}. Use /retry to try again, or /compress if this conversation has grown very long.",
        "gateway.errors.no_response" =>
            "⚠️ Processing completed but no response was generated. This may be a transient error — try sending your message again.",
        "gateway.errors.previous_turn_cleanup" =>
            "⚠️ Your message wasn't processed (the previous turn was still being cleaned up). Please send it again.",
        "gateway.errors.session_storage_unavailable" =>
            "⚠️ Session storage was temporarily unavailable, so this turn was stopped to protect your conversation history. Your message should already be saved — please send it again in a moment.",
        "gateway.errors.session_storage_unavailable_disk" =>
            "⚠️ Session storage was temporarily unavailable, so this turn was stopped to protect your conversation history. Please check available disk space, then send your message again.",
        "gateway.shared.warn_passthrough" => "⚠️ {error}",
        "gateway.shared.unknown_error" => "unknown error",
        "gateway.reasoning.quote_label_discord" => "-# 💭 Reasoning",
        "gateway.reasoning.quote_label_md" => "> 💭 **Reasoning:**",
        "gateway.reasoning.more_lines" => "\n_... ({count} more lines)_",
        "gateway.reasoning.block" => "💭 **Reasoning:**\n```\n{reasoning}\n```\n\n{response}",
        "gateway.session.auto_reset_context_exhausted" => AUTO_RESET_CONTEXT_EXHAUSTED,
        "gateway.errors.launch_credentials_unavailable" =>
            "⚠️ This chat can't use the API key it was started with any more{detail}, so nothing can run in it. An open chat never switches to a different key on its own, so /retry fails the same way. Use /new to start a new chat on your current key.",
        "explainer.empty_response" => EMPTY_RESPONSE_EXPLANATION,
        other => other,
    }
}

/// Minimal `str.format` for the `{name}` placeholders used by the strings above.
pub fn format_template(template: &str, args: &[(&str, &str)]) -> String {
    let mut out = template.to_owned();
    for (name, value) in args {
        out = out.replace(&format!("{{{name}}}"), value);
    }
    out
}

fn truthy(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) | Some(Value::Bool(false)) => false,
        Some(Value::Number(n)) => n.as_f64().is_none_or(|v| v != 0.0),
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Array(a)) => !a.is_empty(),
        Some(Value::Object(o)) => !o.is_empty(),
        Some(Value::Bool(true)) => true,
    }
}

fn string_of(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Null) | None => String::new(),
        Some(other) => other.to_string(),
    }
}

// ---- Silence markers (gateway/response_filters.py) ---------------------------------------------

/// `LIVE_GATEWAY_SILENT_MARKERS`, whole-response markers only.
pub const LIVE_GATEWAY_SILENT_MARKERS: &[&str] = &[
    "[SILENT]", "SILENT", "NO_REPLY", "NO REPLY", "[静默]", "静默", "[沉默]", "沉默", "[审核]",
    "审核",
];
/// `MACHINERY_DISPLAY_KINDS`.
pub const MACHINERY_DISPLAY_KINDS: &[&str] = &[
    "internal_notification",
    "process_complete",
    "async_delegation_complete",
];
/// `NOTIFICATION_NO_REPLY_EXIT`.
pub const NOTIFICATION_NO_REPLY_EXIT: &str = "notification_no_reply";
const MARKER_LENGTH_CAP: usize = 64;

fn is_format_char(c: char) -> bool {
    matches!(c,
        '\u{00AD}' | '\u{0600}'..='\u{0605}' | '\u{061C}' | '\u{06DD}' | '\u{070F}' | '\u{08E2}'
        | '\u{180E}' | '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2064}'
        | '\u{2066}'..='\u{206F}' | '\u{FEFF}' | '\u{FFF9}'..='\u{FFFB}')
}

fn strip_format_characters(text: &str) -> String {
    text.chars().filter(|c| !is_format_char(*c)).collect()
}

/// Python `re.sub(r"\[\s+", "[", re.sub(r"\s+\]", "]", text))`.
fn strip_bracket_padding(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '[' {
            out.push('[');
            while i + 1 < chars.len() && chars[i + 1].is_whitespace() {
                i += 1;
            }
        } else if chars[i] == ']' {
            while out.chars().last().is_some_and(char::is_whitespace) {
                out.pop();
            }
            out.push(']');
        } else {
            out.push(chars[i]);
        }
        i += 1;
    }
    out
}

fn canonical_silence_candidate(text: &str) -> String {
    let collapsed = strip_format_characters(text.trim())
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_uppercase();
    strip_bracket_padding(&collapsed)
}

fn is_edge_punctuation(c: char) -> bool {
    c != '['
        && c != ']'
        && (c.is_ascii_punctuation()
            || matches!(c,
        '\u{2010}'..='\u{2027}' | '\u{2030}'..='\u{205E}' | '\u{3001}'..='\u{303F}'))
}

fn strip_edge_silence_punctuation(text: &str) -> String {
    let trimmed = text.trim();
    let start = trimmed
        .char_indices()
        .find(|(_, c)| !is_edge_punctuation(*c))
        .map_or(trimmed.len(), |(i, _)| i);
    let end = trimmed
        .char_indices()
        .rev()
        .find(|(_, c)| !is_edge_punctuation(*c))
        .map_or(start, |(i, c)| i + c.len_utf8());
    trimmed[start..end].trim().to_owned()
}

/// `is_intentional_silence_response`: true only when `response` is exactly a silence marker.
pub fn is_intentional_silence_response(response: &str) -> bool {
    let stripped = response.trim();
    if stripped.is_empty() || stripped.chars().count() > MARKER_LENGTH_CAP {
        return false;
    }
    let depunctuated = strip_edge_silence_punctuation(stripped);
    let forms: Vec<&str> = if depunctuated == stripped {
        vec![stripped]
    } else {
        vec![stripped, depunctuated.as_str()]
    };
    forms.iter().any(|form| {
        LIVE_GATEWAY_SILENT_MARKERS.contains(&canonical_silence_candidate(form).as_str())
    })
}

/// `strip_trailing_silence_marker`: drop a marker closing a real reply on its own line; a bare
/// marker and a marker inside a line are returned unchanged.
pub fn strip_trailing_silence_marker(response: &str) -> String {
    let (head, tail) = match response.trim_end().rfind('\n') {
        Some(at) => (
            response.trim_end()[..at].trim_end(),
            &response.trim_end()[at + 1..],
        ),
        None => return response.to_owned(),
    };
    if !head.trim().is_empty() && is_intentional_silence_response(tail) {
        head.to_owned()
    } else {
        response.to_owned()
    }
}

/// `is_machinery_display_kind`.
pub fn is_machinery_display_kind(display_kind: Option<&str>) -> bool {
    display_kind.is_some_and(|kind| MACHINERY_DISPLAY_KINDS.contains(&kind))
}

/// `silence_allowed`: machinery and unaddressed turns keep the established exemptions; a room
/// opt-in additionally needs a healthy, completed result.
pub fn silence_allowed(
    display_kind: Option<&str>,
    reply_expected: Option<bool>,
    allow_silence: bool,
    agent_result: &Value,
) -> bool {
    if is_machinery_display_kind(display_kind) || reply_expected == Some(false) {
        return true;
    }
    allow_silence
        && agent_result.is_object()
        && !["failed", "partial", "interrupted", "error"]
            .iter()
            .any(|key| truthy(agent_result.get(*key)))
        && agent_result.get("completed") != Some(&Value::Bool(false))
}

/// `is_intentional_silence_agent_result`: success-only marker plus the machinery no-reply exit.
pub fn is_intentional_silence_agent_result(agent_result: &Value, response: &str) -> bool {
    if !agent_result.is_object() || truthy(agent_result.get("failed")) {
        return false;
    }
    if is_intentional_silence_response(response) {
        return true;
    }
    agent_result.get("turn_exit_reason").and_then(Value::as_str) == Some(NOTIFICATION_NO_REPLY_EXIT)
        && response.trim().is_empty()
}

// ---- Failed-turn boundary copy (run_turn_persistence.py lines 327-400) -------------------------

/// `_hmwa_add_failed_turn_notice`: append the notice without replacing provider-specific guidance.
pub fn hmwa_add_failed_turn_notice(response: Option<&str>, notice: &str) -> String {
    let response = response.unwrap_or("").trim();
    if response.is_empty() {
        notice.to_owned()
    } else {
        format!("{response}\n\n{notice}")
    }
}

/// `gateway/media_repair.py::_current_turn_messages`: the agent-visible slice; compression may
/// invalidate `history_offset`, in which case the last user row bounds the turn.
pub fn current_turn_messages(messages: &[Value], history_offset: usize) -> &[Value] {
    if history_offset == 0 || messages.len() >= history_offset {
        return &messages[history_offset.min(messages.len())..];
    }
    messages
        .iter()
        .rposition(|m| m.get("role").and_then(Value::as_str) == Some("user"))
        .map_or(&[][..], |index| &messages[index..])
}

/// `_hmwa_failed_turn_notice`: never claim "not processed" when a tool may already have run.
pub fn hmwa_failed_turn_notice(agent_result: &Value) -> &'static str {
    let messages = agent_result
        .get("messages")
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice);
    let offset = agent_result
        .get("history_offset")
        .and_then(Value::as_u64)
        .unwrap_or(0) as usize;
    for row in current_turn_messages(messages, offset) {
        let role = row.get("role").and_then(Value::as_str);
        if role == Some("tool") || (role == Some("assistant") && truthy(row.get("tool_calls"))) {
            return PARTIAL_FAILED_TURN_NOTICE;
        }
    }
    FAILED_TURN_NOTICE
}

/// `_hmwa_close_failed_turn` gate: append the boundary only when the durable tail is still open.
pub fn close_failed_turn_decision(tail_role: Option<&str>) -> bool {
    tail_role.is_some_and(|role| OPEN_TURN_TAIL_ROLES.contains(&role))
}

// ---- Context-overflow verdict (gateway/run_turn_context_overflow.py) ---------------------------

const CONTEXT_PRESSURE_REASONS: &[&str] =
    &["context_overflow", "payload_too_large", "long_context_tier"];
const GENERIC_REASONS: &[&str] = &["format_error", "unknown"];
const CONTEXT_OVERFLOW_PHRASES: &[&str] = &[
    "context length",
    "context size",
    "context window",
    "maximum context",
    "token limit",
    "too many tokens",
    "reduce the length",
    "exceeds the limit",
    "request entity too large",
    "prompt is too long",
    "payload too large",
    "input is too long",
];
const SITE_FAILURE_CODES: &[&str] = &[
    "context_overflow",
    "truncated",
    "invalid_response",
    "empty_response",
    "loop_error",
    "interpreter_shutdown",
    "session_busy",
    "gateway_connection",
    "host_error",
];

/// `_overflow_verdict` shared by the result and escaped-exception classifiers.
pub fn overflow_verdict(reason: &str, error: &str, history_len: usize) -> bool {
    if CONTEXT_PRESSURE_REASONS.contains(&reason) {
        return true;
    }
    if !reason.is_empty() && !GENERIC_REASONS.contains(&reason) {
        return false;
    }
    let lowered = error.to_lowercase();
    if CONTEXT_OVERFLOW_PHRASES.iter().any(|p| lowered.contains(p)) {
        return true;
    }
    reason.is_empty() && lowered.contains("400") && history_len > 50
}

/// `is_context_overflow_failure_result`: #1630 no-grow skip vs #7100 transient persistence.
pub fn is_context_overflow_failure_result(agent_result: &Value, history_len: usize) -> bool {
    if !truthy(agent_result.get("failed")) {
        return false;
    }
    if truthy(agent_result.get("compression_exhausted")) {
        return true;
    }
    let reason = string_of(agent_result.get("failure_reason"))
        .trim()
        .to_owned();
    overflow_verdict(
        &reason,
        &string_of(agent_result.get("error")).to_lowercase(),
        history_len,
    )
}

/// `gateway.run::_is_gateway_hidden_reasoning_incomplete_turn`.
pub fn is_gateway_hidden_reasoning_incomplete_turn(agent_result: &Value) -> bool {
    if !agent_result.is_object()
        || truthy(agent_result.get("failed"))
        || truthy(agent_result.get("interrupted"))
        || !truthy(agent_result.get("partial"))
    {
        return false;
    }
    let error = string_of(agent_result.get("error")).trim().to_lowercase();
    if !error.contains("remained incomplete after") {
        return false;
    }
    let final_response = string_of(agent_result.get("final_response"))
        .trim()
        .to_owned();
    final_response.is_empty() || final_response == string_of(agent_result.get("error")).trim()
}

/// `gateway.run::_should_clear_resume_pending_after_turn`.
pub fn should_clear_resume_pending_after_turn(agent_result: &Value) -> bool {
    if !agent_result.is_object() || truthy(agent_result.get("interrupted")) {
        return false;
    }
    if ["failed", "partial", "error"]
        .iter()
        .any(|k| truthy(agent_result.get(*k)))
    {
        return false;
    }
    agent_result.get("completed") != Some(&Value::Bool(false))
}

/// `_hmwa_classify_turn_failure` result triple.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FailureClass {
    pub agent_failed_early: bool,
    pub hidden_reasoning_incomplete: bool,
    pub is_context_overflow_failure: bool,
}

/// PARITY: `_hmwa_classify_turn_failure` (upstream lines 365-400).
pub fn hmwa_classify_turn_failure(agent_result: &Value, history_len: usize) -> FailureClass {
    FailureClass {
        agent_failed_early: truthy(agent_result.get("failed")),
        hidden_reasoning_incomplete: is_gateway_hidden_reasoning_incomplete_turn(agent_result),
        is_context_overflow_failure: is_context_overflow_failure_result(agent_result, history_len),
    }
}

// ---- Empty-response normalization (gateway/run.py) --------------------------------------------

/// `_looks_like_gateway_provider_error`: short, line-start provider failure envelope. The anchored
/// regex's common markers are matched directly so no regex dependency is needed.
pub fn looks_like_gateway_provider_error(text: &str) -> bool {
    if text.is_empty() {
        return false;
    }
    let body = text.trim();
    if body.chars().count() > 400 || body.matches('\n').count() > 4 {
        return false;
    }
    let lowered = body.to_lowercase();
    let front = lowered.trim_start_matches(|c: char| !c.is_alphanumeric());
    let markers = [
        "api failed",
        "api call failed",
        "provider authentication failed",
        "non-retryable error",
        "rate limited after",
        "error code:",
        "http ",
        "incorrect api key",
        "invalid api key",
        "unexpected status ",
        "all connection attempts failed",
        "connection error",
        "connection failed",
        "could not connect",
        "connection timed out",
    ];
    let has_marker = markers.iter().any(|m| front.starts_with(m));
    let has_http =
        front.starts_with("http ") && front[5..].chars().take(3).all(|c| c.is_ascii_digit());
    has_marker || has_http
}

/// `_normalize_empty_agent_response`: the shared empty / failed / interrupted reply rewrite.
pub fn normalize_empty_agent_response(
    agent_result: &Value,
    response: &str,
    history_len: usize,
) -> String {
    let is_overflow = is_context_overflow_failure_result(agent_result, history_len);
    if !response.is_empty() && !(is_overflow && looks_like_gateway_provider_error(response)) {
        return response.to_owned();
    }
    if truthy(agent_result.get("failed")) {
        let detail = match agent_result.get("error") {
            Some(v) if truthy(Some(v)) => string_of(Some(v)),
            _ => translate("gateway.shared.unknown_error").to_owned(),
        };
        let detail_lower = detail.to_lowercase();
        let reason = string_of(agent_result.get("failure_reason"));
        if reason.starts_with("session_persistence_failed")
            || detail_lower.contains("session storage")
        {
            if reason.ends_with(":disk") || detail_lower.contains("disk") {
                return translate("gateway.errors.session_storage_unavailable_disk").to_owned();
            }
            return translate("gateway.errors.session_storage_unavailable").to_owned();
        }
        if is_overflow {
            return CONTEXT_OVERFLOW_REPLY.to_owned();
        }
        return GENERIC_FAILED.to_owned();
    }
    let api_calls = agent_result
        .get("api_calls")
        .and_then(Value::as_i64)
        .unwrap_or(0);
    if truthy(agent_result.get("interrupted")) {
        return if api_calls == 0 {
            translate("gateway.errors.interrupted_before_start").to_owned()
        } else {
            response.to_owned()
        };
    }
    if api_calls > 0 {
        if is_gateway_hidden_reasoning_incomplete_turn(agent_result) {
            return String::new();
        }
        if truthy(agent_result.get("partial")) {
            let mut err = string_of(agent_result.get("error"));
            if err.is_empty() {
                err = translate("gateway.errors.processing_incomplete").to_owned();
            }
            let reason = string_of(agent_result.get("failure_reason"));
            if SITE_FAILURE_CODES.contains(&reason.as_str())
                && !err.trim().is_empty()
                && !looks_like_gateway_provider_error(&err)
            {
                return if err.starts_with("⚠️") {
                    err
                } else {
                    format!("⚠️ {err}")
                };
            }
            let reason = if looks_like_gateway_provider_error(&err) {
                String::new()
            } else {
                let short: String = err.chars().take(200).collect();
                format!(": {short}")
            };
            return format_template(
                translate("gateway.errors.stopped_before_finishing"),
                &[("reason", reason.as_str())],
            );
        }
        return translate("gateway.errors.no_response").to_owned();
    }
    if !truthy(agent_result.get("partial")) {
        return translate("gateway.errors.previous_turn_cleanup").to_owned();
    }
    response.to_owned()
}

/// Terminal `<|eos|>` run offset; the reverse of the platform adapter's sentinel recognizer.
fn terminal_sentinel_start(text: &str) -> Option<usize> {
    const SENTINEL: &str = "<|eos|>";
    let end = text.trim_end().len();
    let mut start = end;
    while start >= SENTINEL.len() && &text[start - SENTINEL.len()..start] == SENTINEL {
        start -= SENTINEL.len();
    }
    (start < end).then_some(start)
}

/// `_sanitize_gateway_final_response` for messaging surfaces (raw-text surfaces pass through).
pub fn sanitize_gateway_final_response(platform: Platform, text: &str) -> String {
    if text.is_empty() || platform.passes_raw_text() {
        return text.to_owned();
    }
    let out = match terminal_sentinel_start(text) {
        Some(at) => text[..at].trim_end().to_owned(),
        None => text.to_owned(),
    };
    if out
        .trim_start()
        .starts_with(INTERRUPT_WAITING_FOR_MODEL_PREFIX)
    {
        return String::new();
    }
    // Upstream additionally redacts user-facing secrets here; that layer lives in `gateway/run.py`
    // and is not duplicated in this crate.
    out
}

// ---- Reasoning projection (run_turn_persistence.py lines 210-297) ------------------------------

/// `Platform` values used by the persistence decisions; plugin platforms map to `Other`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    Local,
    Telegram,
    Mattermost,
    ApiServer,
    Webhook,
    MsGraphWebhook,
    Other,
}

impl Platform {
    /// `Platform.value` for the known members.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Local => "local",
            Self::Telegram => "telegram",
            Self::Mattermost => "mattermost",
            Self::ApiServer => "api_server",
            Self::Webhook => "webhook",
            Self::MsGraphWebhook => "msgraph_webhook",
            Self::Other => "",
        }
    }

    /// `_GATEWAY_RAW_TEXT_PLATFORMS` (run.py line 350).
    pub fn passes_raw_text(self) -> bool {
        matches!(
            self,
            Self::Local | Self::ApiServer | Self::Webhook | Self::MsGraphWebhook
        )
    }
}

/// `_REASONING_QUOTE_STYLES`: per-platform render style.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReasoningStyle {
    Subtext,
    Blockquote,
    Code,
}

/// PARITY: `reasoning_style` resolution (default `"code"`).
pub fn reasoning_style(name: Option<&str>) -> ReasoningStyle {
    match name {
        Some("subtext") => ReasoningStyle::Subtext,
        Some("blockquote") => ReasoningStyle::Blockquote,
        _ => ReasoningStyle::Code,
    }
}

fn escape_code_fences_for_display(text: &str) -> String {
    text.replace("```", "\\`\\`\\`")
}

/// `_acp_launch`: an editor session restores an `acp` local policy; a local route with no restored
/// policy (`AuthorityRefusal`) has no source and is not an editor launch.
pub fn acp_launch(local_policy_source: Option<&str>) -> bool {
    local_policy_source == Some("acp")
}

/// `_show_reasoning_for_source`: LOCAL viewers read reasoning off the event stream, never the
/// projected block. `resolved` is the config resolver's result; `None` models its failure, whose
/// fallback denies Mattermost and uses the gateway default elsewhere.
pub fn show_reasoning_for_source(
    platform: Platform,
    is_acp: bool,
    resolved: Option<bool>,
    gateway_default: bool,
) -> bool {
    if platform == Platform::Local && !is_acp {
        return false;
    }
    resolved.unwrap_or(platform != Platform::Mattermost && gateway_default)
}

/// `_hmwa_reasoning_block`: the rendered block for this turn, or `""` when none is shown.
pub fn hmwa_reasoning_block(
    agent_result: &Value,
    response: &str,
    intentional_silence: bool,
    show_reasoning: bool,
    style: ReasoningStyle,
) -> String {
    let reasoning = match agent_result.get("last_reasoning").and_then(Value::as_str) {
        Some(s) => s,
        None => return String::new(),
    };
    if !(show_reasoning
        && !response.is_empty()
        && !intentional_silence
        && !reasoning.trim().is_empty())
    {
        return String::new();
    }
    let lines: Vec<&str> = reasoning.trim().lines().collect();
    let display = if lines.len() > 15 {
        let more = (lines.len() - 15).to_string();
        format!(
            "{}{}",
            lines[..15].join("\n"),
            format_template(
                translate("gateway.reasoning.more_lines"),
                &[("count", more.as_str())]
            ),
        )
    } else {
        reasoning.trim().to_owned()
    };
    match style {
        ReasoningStyle::Subtext | ReasoningStyle::Blockquote => {
            let (header, prefix, empty) = if style == ReasoningStyle::Subtext {
                ("-# 💭 Reasoning", "-# ", "-#")
            } else {
                ("> 💭 **Reasoning:**", "> ", ">")
            };
            let quoted = display
                .lines()
                .map(|line| {
                    if line.is_empty() {
                        empty.to_owned()
                    } else {
                        format!("{prefix}{line}")
                    }
                })
                .collect::<Vec<_>>()
                .join("\n");
            format!("{header}\n{quoted}")
        }
        ReasoningStyle::Code => {
            let escaped = escape_code_fences_for_display(&display);
            let block = format_template(
                translate("gateway.reasoning.block"),
                &[("reasoning", escaped.as_str()), ("response", "")],
            );
            block.trim_end().to_owned()
        }
    }
}

/// `_hmwa_prepend_reasoning`: one message with the reasoning above the answer.
pub fn hmwa_prepend_reasoning(
    agent_result: &Value,
    response: &str,
    intentional_silence: bool,
    show_reasoning: bool,
    style: ReasoningStyle,
) -> String {
    let block = hmwa_reasoning_block(
        agent_result,
        response,
        intentional_silence,
        show_reasoning,
        style,
    );
    if block.is_empty() {
        response.to_owned()
    } else {
        format!("{block}\n\n{response}")
    }
}

/// `_hmwa_runtime_footer_line`: the footer rides only non-finite chat replies. `build` returns
/// `None` when the unported footer builder fails, matching upstream's fail-open `""`.
pub fn hmwa_runtime_footer_line<F>(finite_turn: bool, notices_allowed: bool, build: F) -> String
where
    F: FnOnce() -> Option<String>,
{
    if finite_turn || !notices_allowed {
        return String::new();
    }
    build().unwrap_or_default()
}

/// `chat_refusal_wording` Portal rewrites; the clock-dependent reset-window wording belongs to the
/// credits-tracker layer and is not duplicated here.
pub fn chat_refusal_wording(text: &str) -> String {
    text.replace(
        "turn on Keep going in /billing topup",
        "turn on Keep going in the Portal",
    )
    .replace("(turn on in /billing topup)", "(turn on in the Portal)")
    .replace("/billing topup to add credits", "add credits in the Portal")
    .replace("add credits in /billing topup", "add credits in the Portal")
}

/// `_usage_window_chat_wording`: only a usage-window refusal is rewritten.
pub fn usage_window_chat_wording(agent_result: &Value, response: &str) -> String {
    if truthy(agent_result.get("usage_window_message")) && !response.is_empty() {
        chat_refusal_wording(response)
    } else {
        response.to_owned()
    }
}

// ---- Transcript row identity (run_turn_persistence.py lines 539-564) ---------------------------

/// The bound admission presentation: `gateway/session_display.py` contextvars made explicit so the
/// caller can pass the frozen binding instead of a process-global.
#[derive(Debug, Clone, Default)]
pub struct AdmissionDisplay {
    pub message_id: Option<String>,
    pub submission_id: Option<String>,
    pub title_preview: Option<String>,
    pub display_kind: Option<String>,
}

/// Inputs to `_hmwa_user_transcript_entry` that the upstream code reads from `event` and
/// `prepared` objects.
#[derive(Debug, Clone, Default)]
pub struct UserTranscriptEvent {
    pub message_id: Option<String>,
    pub is_internal: bool,
    pub metadata: Map<String, Value>,
    pub admission: Option<AdmissionDisplay>,
    pub persist_user_message: Option<String>,
    pub message_text: String,
    pub persist_user_timestamp: Option<f64>,
    pub persist_user_display_kind: Option<String>,
    pub persistence_owner: Option<String>,
}

/// PARITY: `_hmwa_user_transcript_entry` (upstream lines 539-564).
pub fn hmwa_user_transcript_entry(event: &UserTranscriptEvent, ts: f64) -> Map<String, Value> {
    let mut row = Map::new();
    row.insert("role".into(), Value::from("user"));
    row.insert(
        "content".into(),
        Value::from(
            event
                .persist_user_message
                .clone()
                .unwrap_or_else(|| event.message_text.clone()),
        ),
    );
    row.insert(
        "timestamp".into(),
        serde_json::Number::from_f64(event.persist_user_timestamp.unwrap_or(ts))
            .map_or(Value::Null, Value::Number),
    );
    if let Some(kind) = &event.persist_user_display_kind {
        if !kind.is_empty() {
            row.insert("display_kind".into(), Value::from(kind.clone()));
        }
    }
    let bound = event.admission.as_ref().filter(|a| {
        a.message_id
            .as_deref()
            .is_some_and(|id| Some(id) == event.message_id.as_deref())
    });
    let mut metadata = Map::new();
    if event.is_internal {
        if let Some(kind) = event.metadata.get("display_kind").and_then(Value::as_str) {
            if MACHINERY_DISPLAY_KINDS.contains(&kind)
                && event
                    .metadata
                    .get("display_text")
                    .and_then(Value::as_str)
                    .is_some_and(|s| !s.trim().is_empty())
            {
                metadata.insert(
                    "display_text".into(),
                    event.metadata["display_text"].clone(),
                );
            }
        }
    }
    if let Some(preview) = bound
        .and_then(|a| a.title_preview.as_deref())
        .filter(|s| !s.is_empty())
    {
        metadata.insert("title_preview".into(), Value::from(preview));
    }
    if let Some(owner) = event.persistence_owner.as_deref().filter(|s| !s.is_empty()) {
        metadata.insert("gateway_input_owner".into(), Value::from(owner));
    }
    if let Some(id) = bound
        .and_then(|a| a.submission_id.as_deref())
        .filter(|s| !s.is_empty())
    {
        metadata.insert("submission_id".into(), Value::from(id));
    }
    if !metadata.is_empty() {
        row.insert("display_metadata".into(), Value::Object(metadata));
    }
    if let Some(id) = &event.message_id {
        if !id.is_empty() {
            row.insert("message_id".into(), Value::from(id.clone()));
        }
    }
    row
}

// ---- Response shaping (run_turn_persistence.py lines 103-208) ---------------------------------

/// Inputs to response shaping not carried by the agent result or the source.
#[derive(Debug, Clone, Default)]
pub struct ShapeContext<'a> {
    pub session_key: Option<&'a str>,
    pub session_id: &'a str,
    pub run_start_session_id: Option<&'a str>,
    pub history_len: usize,
    pub persist_user_display_kind: Option<&'a str>,
    pub reply_expected: Option<bool>,
    pub allow_silence: bool,
    /// Queued (/queue) chain terminal turn overrides; the opening event does not own the verdict.
    pub queued_terminal_display_kind: Option<&'a str>,
    pub queued_terminal_reply_expected: Option<bool>,
    pub queued_terminal_is_bot: Option<bool>,
}

/// The source as the shaping decisions see it. `chat_id` is only a log field upstream; the log
/// records belong to the owning runner, so it is not carried into this pure layer.
#[derive(Debug, Clone, Copy)]
pub struct ShapeSource {
    pub platform: Platform,
    pub is_bot: bool,
}

/// `_hmwa_shape_agent_response` outcome: the three upstream return values plus the side effects
/// the caller must perform on the owning runner.
#[derive(Debug, Clone)]
pub struct ShapeOutcome {
    pub response: String,
    pub intentional_silence: bool,
    pub agent_messages: Vec<Value>,
    pub clear_resume_pending: bool,
    pub rotated_session_id: Option<String>,
}

/// PARITY: `_hmwa_shape_agent_response` (upstream lines 103-208).
pub fn hmwa_shape_agent_response(
    agent_result: &Value,
    source: ShapeSource,
    ctx: ShapeContext<'_>,
) -> ShapeOutcome {
    // Hidden-reasoning-only retry exhaustion: the loop's sentinel doubles as final_response.
    let hidden_incomplete = is_gateway_hidden_reasoning_incomplete_turn(agent_result);
    let mut response = if hidden_incomplete {
        String::new()
    } else {
        string_of(agent_result.get("final_response"))
    };
    let mut intentional_silence = is_intentional_silence_agent_result(agent_result, &response);

    let silence_kind = ctx
        .queued_terminal_display_kind
        .or(ctx.persist_user_display_kind);
    let mut silence_reply_expected = ctx.queued_terminal_reply_expected.or(ctx.reply_expected);
    let silence_is_bot = ctx.queued_terminal_is_bot.unwrap_or(source.is_bot);
    // A bot peer expects no reply even when it addressed us.
    if !automatic_notices_allowed(Some(silence_is_bot)) {
        silence_reply_expected = Some(false);
    }
    if intentional_silence
        && !silence_allowed(
            silence_kind,
            silence_reply_expected,
            ctx.allow_silence,
            agent_result,
        )
    {
        intentional_silence = false;
        response = UNEXPECTED_SILENCE_REPLY.to_owned();
    }
    // On a machinery/opted-in turn the marker stays suppressed without a visible fallback.

    // A bot peer receives only the model's own words: runtime failure copy is a new inbound turn.
    if !automatic_notices_allowed(Some(source.is_bot))
        && (response == "(empty)" || truthy(agent_result.get("failed")))
    {
        response.clear();
    }
    if response == "(empty)" && !intentional_silence {
        let model = string_of(agent_result.get("model"));
        let model = model.trim();
        let model = if model.is_empty() {
            translate("gateway.errors.empty_response_model_label")
        } else {
            model
        };
        let explanation = format_template(EMPTY_RESPONSE_EXPLANATION, &[("model", model)]);
        response = format_template(
            translate("gateway.shared.warn_passthrough"),
            &[("error", explanation.as_str())],
        );
    }

    let agent_messages = agent_result
        .get("messages")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let clear_resume_pending =
        ctx.session_key.is_some() && should_clear_resume_pending_after_turn(agent_result);

    if !intentional_silence {
        response = strip_trailing_silence_marker(&response);
        if automatic_notices_allowed(Some(source.is_bot)) {
            response = normalize_empty_agent_response(agent_result, &response, ctx.history_len);
        }
        response = sanitize_gateway_final_response(source.platform, &response);
    }

    // Identity-guarded post-compression session_id propagation: only when the binding still points
    // at the session this run was launched against.
    let rotated_session_id = match agent_result.get("session_id").and_then(Value::as_str) {
        Some(new_id) if !new_id.is_empty() && new_id != ctx.session_id => {
            if ctx.run_start_session_id == Some(ctx.session_id) {
                Some(new_id.to_owned())
            } else {
                None
            }
        }
        _ => None,
    };

    ShapeOutcome {
        response,
        intentional_silence,
        agent_messages,
        clear_resume_pending,
        rotated_session_id,
    }
}

// ---- Final delivery decisions (run_turn_persistence.py lines 723-835) --------------------------

/// `ledger_attempted_final` gate: a timed-out streamed final on an adapter without the base ledger
/// contract keeps the old behaviour (no ledger row).
pub fn should_ledger_uncertain_final(
    adapter_has_ledger: bool,
    response: &str,
    delivery_uncertain: bool,
) -> bool {
    adapter_has_ledger && !response.is_empty() && delivery_uncertain
}

/// The reply text the adapter should send, or `None` when delivery already happened elsewhere.
/// PARITY: `_hmwa_deliver_turn_response` body, lines 790-835 (voice/media/footer side effects are
/// performed by the caller on the returned plan).
pub fn hmwa_deliver_turn_response(
    diagnostic_wake_muted: bool,
    intentional_silence: bool,
    already_sent: bool,
    failed: bool,
    response: &str,
) -> Option<String> {
    if diagnostic_wake_muted {
        return None;
    }
    let mut text = response.to_owned();
    if intentional_silence {
        text.clear();
    }
    // Streaming delivered the body; the queued-follow-up lane uploads its own attachments.
    if already_sent && !failed {
        return None;
    }
    Some(text)
}

/// `_deliver_turn_response_then_limit_offer` gate for the chat-side limit offer.
pub fn limit_offer_due(
    delivered: bool,
    already_sent: bool,
    intentional_silence: bool,
    has_offer: bool,
) -> bool {
    (delivered || already_sent) && !intentional_silence && has_offer
}

// ---- Exhaustion reset decisions (run_turn_persistence.py lines 402-500) -----------------------

/// What a compression-exhausted turn decided about its session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExhaustionDecision {
    pub append_guidance: Option<String>,
    pub defer_reset: bool,
    pub rotate_session: bool,
    pub append_auto_reset_notice: bool,
}

impl Default for ExhaustionDecision {
    fn default() -> Self {
        Self {
            append_guidance: None,
            defer_reset: false,
            rotate_session: false,
            append_auto_reset_notice: false,
        }
    }
}

/// PARITY: `_hmwa_compression_exhaustion_reset` (upstream lines 402-437).
pub fn hmwa_compression_exhaustion_reset(
    agent_result: &Value,
    platform: Platform,
    detached_route: bool,
    has_session: bool,
    defer_to_drain: bool,
    response: &str,
) -> (String, ExhaustionDecision) {
    let mut decision = ExhaustionDecision::default();
    let mut out = response.to_owned();
    if truthy(agent_result.get("compression_deferred")) {
        // The compression lock is held by a concurrent compressor; keep the session intact.
        return (out, decision);
    }
    if truthy(agent_result.get("compression_exhausted"))
        && (platform == Platform::ApiServer || detached_route)
    {
        let guidance = if detached_route {
            CONTEXT_OVERFLOW_REPLY
        } else {
            ""
        };
        if !guidance.is_empty() && !out.contains(guidance) {
            out = hmwa_add_failed_turn_notice(Some(&out), guidance);
            decision.append_guidance = Some(guidance.to_owned());
        }
        return (out, decision);
    }
    if truthy(agent_result.get("compression_exhausted")) && has_session {
        if defer_to_drain {
            decision.defer_reset = true;
        } else {
            decision.rotate_session = true;
        }
        out.push_str(translate("gateway.session.auto_reset_context_exhausted"));
        decision.append_auto_reset_notice = true;
    }
    (out, decision)
}

/// `_hmwa_replay_exhausted_request` gate: requeue the exhausted request once, on the fresh session,
/// never for an internal event, an acted turn, a voice note or a session with pending input.
#[derive(Debug, Clone, Default)]
pub struct ReplayContext<'a> {
    pub event_internal: bool,
    pub already_sent: bool,
    pub response_previewed: bool,
    pub has_event_audio: bool,
    pub executing_admission: bool,
    pub adapter_drains_after: bool,
    pub new_messages: &'a [Value],
    pub offset: usize,
    pub message_count: usize,
    pub fresh_has_pending_input: bool,
    pub adapter_has_pending: bool,
    pub replay_identity_matches: bool,
}

/// PARITY: `_hmwa_replay_exhausted_request` (upstream lines 439-474).
pub fn replay_exhausted_request_allowed(ctx: &ReplayContext<'_>) -> bool {
    if ctx.event_internal || ctx.already_sent || ctx.response_previewed || ctx.has_event_audio {
        return false;
    }
    if ctx.executing_admission && !ctx.adapter_drains_after {
        return false;
    }
    if ctx.offset > ctx.message_count && ctx.new_messages.is_empty() {
        return false;
    }
    if ctx.new_messages.iter().any(|m| {
        matches!(
            m.get("role").and_then(Value::as_str),
            Some("tool") | Some("function")
        ) || truthy(m.get("tool_calls"))
    }) || ctx.fresh_has_pending_input
    {
        return false;
    }
    ctx.adapter_has_pending && !ctx.replay_identity_matches
}

// ---- Error replies (run_turn_persistence.py lines 837-950) ------------------------------------

/// Inputs the error reply reads from the exception, the turn and the source.
#[derive(Debug, Clone, Default)]
pub struct AgentErrorContext<'a> {
    pub is_bot: bool,
    pub is_local: bool,
    pub status_code: Option<u16>,
    pub failure_reason: Option<&'a str>,
    pub error_message: &'a str,
    pub error_type_name: &'a str,
    /// `relogin_command_hint(provider)` from the owning agent layer.
    pub relogin_command: Option<&'a str>,
    /// The refusal's `field`/`detail`, rendered as `(field: detail)` when a launch route changed.
    pub credential_field: Option<&'a str>,
    pub credential_detail: Option<&'a str>,
    pub usage_limit_reached: bool,
    pub resets_in_seconds: Option<f64>,
}

/// `_STATUS_HINTS` + 429/400 branches of `_hmwa_agent_error_reply`.
pub fn status_hint(ctx: &AgentErrorContext<'_>) -> String {
    let code = ctx.status_code.unwrap_or(0);
    if code == 401 {
        let relogin = ctx.relogin_command.unwrap_or("hermes auth add <provider>");
        return format_template(
            translate(status_hint_key(401).unwrap()),
            &[("relogin", relogin)],
        );
    }
    if let Some(key) = status_hint_key(code) {
        return translate(key).to_owned();
    }
    if code == 429 {
        if ctx.usage_limit_reached {
            if let Some(seconds) = ctx.resets_in_seconds.filter(|s| *s > 0.0) {
                let hours = ((seconds / 3600.0).ceil() as i64).to_string();
                return format_template(
                    translate("gateway.errors.hint_usage_limit_resets"),
                    &[("hours", hours.as_str())],
                );
            }
            return translate("gateway.errors.hint_usage_limit").to_owned();
        }
        return translate("gateway.errors.hint_rate_limited").to_owned();
    }
    if code == 400 {
        return translate("gateway.errors.hint_rejected").to_owned();
    }
    String::new()
}

/// The committed result of a failed turn that never reached the agent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ErrorReply {
    pub reply: String,
    pub failure_reason: Option<String>,
    /// The real cause a local client shows as its details line; never sent to a chat.
    pub error_detail: Option<String>,
}

/// `_hmwa_agent_error_reply` copy decision (upstream lines 846-916). The caller records the failure
/// with `record_unexecuted_failure` and performs the transcript append/typing stop.
pub fn hmwa_agent_error_reply(ctx: &AgentErrorContext<'_>) -> Option<ErrorReply> {
    if !automatic_notices_allowed(Some(ctx.is_bot)) {
        return None;
    }
    if ctx.failure_reason == Some("launch_credentials_unavailable") {
        let named = ctx
            .credential_field
            .filter(|s| !s.is_empty())
            .map(|field| {
                let detail = ctx
                    .credential_detail
                    .filter(|s| !s.is_empty())
                    .unwrap_or("unavailable");
                format!(" ({field}: {detail})")
            })
            .unwrap_or_default();
        let body = format_template(
            translate("gateway.errors.launch_credentials_unavailable"),
            &[("detail", named.as_str())],
        );
        let reply = if named.is_empty() {
            body
        } else {
            format!("{body}\n\nDetails: launch_credentials_unavailable{named}")
        };
        return Some(ErrorReply {
            reply,
            failure_reason: Some("launch_credentials_unavailable".into()),
            error_detail: None,
        });
    }
    let hint = status_hint(ctx);
    let base = format_template(
        translate("gateway.errors.generic_failed_with_hint"),
        &[("hint", hint.as_str())],
    );
    let reply = hmwa_add_failed_turn_notice(Some(&base), PARTIAL_FAILED_TURN_NOTICE);
    let error_detail = if ctx.is_local {
        let mut detail = format!("{}: {}", ctx.error_type_name, ctx.error_message);
        if detail.chars().count() > 500 {
            detail = detail.chars().take(500).collect();
        }
        Some(detail)
    } else {
        None
    };
    Some(ErrorReply {
        reply,
        failure_reason: None,
        error_detail,
    })
}

/// `_hmwa_content_policy_error_reply` copy decision: a refusal, not a `/retry` offer.
pub fn hmwa_content_policy_error_reply(provider_label: &str, api_error_summary: &str) -> String {
    format!(
        "⚠️ {label}'s safety filter refused this request, so the model didn't answer. \
         That message has been left out of this conversation, so you're not stuck — just ask \
         something else and you can keep going. Rewording it, removing any sensitive attachments, \
         or switching models with /model can also help. If a later message is refused too, start a \
         new chat with /new (in a Bot Chat, Archive it from its tab menu).\n\nProvider said: {summary}",
        label = provider_label,
        summary = api_error_summary,
    )
}
