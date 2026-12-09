//! Provider API error summarising for the agent loop.
//!
//! PARITY: `agent/api_error_summary.py` @ a6d60ed (whole module, lines 1-271).
//!
//! Entitlement-failure detection, xAI subscription decoration, structured-detail
//! coercion, and log-safe redaction of provider error payloads.
//!
//! Shape divergences (dynamic Python exception objects have no Rust form):
//! - `_BindsAgentProvider` (upstream lines 77-90) is a descriptor that binds
//!   `provider=<agent.provider>` on attribute access. Here `provider` is an
//!   explicit `Option<&str>` argument on [`summarize_api_error`] and
//!   [`summarize_timeout_error`]; a non-string provider is unrepresentable and
//!   reads as absent (`"<provider>"`).
//! - Every exception read (`str()`, `isinstance`, `.body`/`.response`/`.status_code`,
//!   `type().__name__`, `__cause__`/`__context__`) arrives pre-read in
//!   [`ApiErrorShape`] (populated at the raise site); unreadable `response.text`
//!   and a missing `response` both read as `response_text: None`, exactly as
//!   upstream swallows read failures.
//! - The `__cause__`-or-`__context__` walk (network markers) arrives as
//!   `cause_chain_texts` (top error first; empty reads as the top message alone),
//!   and the `__cause__`-only walk (timeout phase) as `cause_type_names`. Both
//!   slices are caller-built and acyclic.
//! - `_mask_api_key_for_logs` takes `Option<&str>`: the Azure-callable arm
//!   (`"<entra-id-bearer>"`) is unrepresentable on `&str` — callables only exist
//!   as provider auth surfaces at runtime; the loop slice owns that arm.
//! - Truncation (`raw[:300]`/etc.) counts Unicode scalars (`chars`), as upstream
//!   slices code points.
//! - Redaction is `hermes_logging::redact_sensitive_text` with `force: false`
//!   (upstream calls it with defaults); truncation precedes redaction exactly as
//!   upstream orders the calls.
//!
//! Overlap note: `run_agent.rs` ports the same helper bodies from `run_agent.py`
//! (its own ledger row); this module is the `agent/api_error_summary.py` row and
//! stays dependency-free so either side can evolve with its pin.

use std::sync::OnceLock;

use hermes_logging::redact_sensitive_text;
use regex::Regex;
use serde_json::{Map, Value};

/// PARITY: `PROVIDER_STREAM_PARSE_MARKERS` (upstream lines 18-34). Substrings of
/// the plain `ValueError` the SDKs' SSE JSON parser raises for a truncated or
/// corrupted event-stream frame — wire trouble, not local validation. Classify
/// through [`is_provider_stream_parse_error`], never by scanning this directly.
pub const PROVIDER_STREAM_PARSE_MARKERS: [&str; 15] = [
    "expected ident at line",
    "expected value at line",
    "eof while parsing a value at line",
    "eof while parsing a string at line",
    "eof while parsing a list at line",
    "eof while parsing an object at line",
    "key must be a string at line",
    "trailing characters at line",
    "trailing comma at line",
    "expected `,` or `}` at line",
    "expected `,` or `]` at line",
    "expected `:` at line",
    "invalid escape at line",
    "invalid number at line",
    // Upstream line 33: "control character (\u0000-\u001F) found while ..."
    // shares this suffix with every other control-character span.
    "found while parsing a string at line",
];

/// PARITY: `_NETWORK_RESOLUTION_MARKERS` (upstream lines 44-51). Offline DNS
/// failures wrapped in a generic "Connection error" by SDKs — the chain is
/// inspected, not just the top error.
const NETWORK_RESOLUTION_MARKERS: [&str; 6] = [
    "temporary failure in name resolution",
    "name or service not known",
    "nodename nor servname provided, or not known",
    "getaddrinfo failed",
    "no address associated with hostname",
    "network is unreachable",
];

/// PARITY: `_XAI_ENTITLEMENT_HINT` (upstream lines 52-59), verbatim.
const XAI_ENTITLEMENT_HINT: &str = " — xAI rejected this OAuth account. NOTE: X Premium+ does NOT include xAI API access — only standalone SuperGrok subscribers can use this provider. Other possible causes: no Grok subscription, your tier doesn't include this model, or your quota is exhausted. Check https://grok.com/?_s=usage to see which, or run `/model` to switch providers.";

/// PARITY: `_ERROR_DETAIL_KEYS` (upstream line 60).
const ERROR_DETAIL_KEYS: [&str; 5] = ["message", "detail", "error", "code", "type"];

/// PARITY: `is_provider_stream_parse_error` (upstream lines 37-40).
///
/// True for a provider stream-parse `ValueError`: a value error that is neither
/// a unicode-encode error nor a JSON decode error, carrying one of
/// [`PROVIDER_STREAM_PARSE_MARKERS`] (matched case-insensitively, as upstream
/// lowers `str(error)`).
pub fn is_provider_stream_parse_error(
    message: &str,
    is_value_error: bool,
    is_unicode_encode_error: bool,
    is_json_decode_error: bool,
) -> bool {
    if !is_value_error || is_unicode_encode_error || is_json_decode_error {
        return false;
    }
    let lower = message.to_lowercase();
    PROVIDER_STREAM_PARSE_MARKERS
        .iter()
        .any(|marker| lower.contains(marker))
}

/// PARITY: `_is_xai_entitlement_text` (upstream lines 63-69). xAI's
/// permission-denied body text for an unsubscribed / under-tiered / exhausted
/// account. Takes the already-lowercased text, as upstream lowers at call site.
fn is_xai_entitlement_text(lower: &str) -> bool {
    lower.contains("do not have an active grok subscription")
        || (lower.contains("out of available resources") && lower.contains("grok"))
        || (lower.contains("does not have permission") && lower.contains("grok"))
}

/// PARITY: `_http_prefix` (upstream lines 72-74). `"HTTP {code}: "` when a
/// truthy status is present, else `""` (`Some(0)` reads as absent, like falsy
/// upstream).
pub fn http_prefix(status_code: Option<i64>) -> String {
    match status_code {
        Some(code) if code != 0 => format!("HTTP {code}: "),
        _ => String::new(),
    }
}

/// Python truthiness over JSON values, matching upstream `if msg:`: `None`,
/// `False`, `0`, `""`, `[]`, `{}` are falsy.
fn json_truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(b) => *b,
        // JSON has no NaN/inf; u64/i64 zero-ness survives the f64 cast.
        Value::Number(n) => n.as_f64().map(|f| f != 0.0).unwrap_or(true),
        Value::String(s) => !s.is_empty(),
        Value::Array(items) => !items.is_empty(),
        Value::Object(map) => !map.is_empty(),
    }
}

/// CPython `repr()` for floats: shortest round-trip digits with Python spelling
/// (`3.0`, `1e+28` — signed, ≥2-digit exponents). Digits come from serde's
/// shortest formatter; only the exponent layout is normalized. Non-finite
/// inputs are unreachable from JSON (`Number::from_f64` rejects them).
fn py_float_repr(value: f64) -> String {
    let Some(number) = serde_json::Number::from_f64(value) else {
        return format!("{value:?}");
    };
    let raw = number.to_string();
    let Some((mantissa, exp_text)) = raw.split_once(['e', 'E']) else {
        return raw;
    };
    let exp: i32 = exp_text.parse().unwrap_or(0);
    format!("{mantissa}e{exp:+03}")
}

/// Python `repr()` for short single-line strings: single quotes unless the
/// value contains `'` without `"`, mirroring CPython.
fn py_repr_str(value: &str) -> String {
    if value.contains('\'') && !value.contains('"') {
        return format!("\"{value}\"");
    }
    let mut quoted = String::with_capacity(value.len() + 2);
    quoted.push('\'');
    for ch in value.chars() {
        if ch == '\\' || ch == '\'' {
            quoted.push('\\');
        }
        quoted.push(ch);
    }
    quoted.push('\'');
    quoted
}

/// CPython `repr()` for JSON values: `None`/`True`/`False`, single quotes,
/// `', '`/`': '` separators, insertion order. Used where upstream formats
/// containers with `str()` (= `repr()`).
fn py_repr(value: &Value) -> String {
    match value {
        Value::Null => "None".to_string(),
        Value::Bool(true) => "True".to_string(),
        Value::Bool(false) => "False".to_string(),
        Value::Number(n) => n
            .as_i64()
            .map(|i| i.to_string())
            .unwrap_or_else(|| n.as_f64().map(py_float_repr).unwrap_or_default()),
        Value::String(s) => py_repr_str(s),
        Value::Array(items) => {
            let parts: Vec<String> = items.iter().map(py_repr).collect();
            format!("[{}]", parts.join(", "))
        }
        Value::Object(map) => {
            let parts: Vec<String> = map
                .iter()
                .map(|(key, item)| format!("{}: {}", py_repr_str(key), py_repr(item)))
                .collect();
            format!("{{{}}}", parts.join(", "))
        }
    }
}

/// PARITY: `ApiErrorSummaryMixin._is_entitlement_failure` (upstream lines 97-128,
/// staticmethod).
///
/// Subscription/entitlement 401/403s masquerading as auth failures. A stale-token
/// disambiguator for xAI (#29344): a `[WKE=unauthenticated:...]` suffix (or the
/// "access token could not be validated" phrasing) means refreshable credentials,
/// so this returns false and the credential-pool refresh path runs. A non-mapping
/// context can only arrive as `None` here (upstream returns False for non-dicts).
pub fn is_entitlement_failure(
    error_context: Option<&Map<String, Value>>,
    status_code: Option<i64>,
) -> bool {
    if !matches!(status_code, None | Some(401) | Some(403)) {
        return false;
    }
    let context = match error_context {
        Some(map) => map,
        None => return false,
    };
    // Single lowercase haystack over every field shape (`str(value or "")`:
    // every falsy JSON value reads as empty, containers render via `py_repr`
    // exactly as upstream's `str()`).
    let mut haystack = String::new();
    for key in ["message", "reason", "code", "error"] {
        haystack.push_str(&entitlement_field_text(context.get(key)));
        haystack.push(' ');
    }
    if haystack.trim().is_empty() {
        return false;
    }
    if haystack.contains("[wke=unauthenticated:") {
        return false;
    }
    if haystack.contains("oauth2 access token could not be validated") {
        return false;
    }
    is_xai_entitlement_text(&haystack)
}

/// `str(value or "")` lowered for haystack building: missing and every falsy
/// value read as empty; truthy containers render with [`py_repr`].
fn entitlement_field_text(value: Option<&Value>) -> String {
    let value = match value {
        None | Some(Value::Null) => return String::new(),
        Some(Value::Bool(false)) => return String::new(),
        Some(Value::Number(n))
            if n.as_i64() == Some(0) || n.as_f64() == Some(0.0) =>
        {
            return String::new()
        }
        Some(Value::String(s)) if s.is_empty() => return String::new(),
        Some(Value::Array(items)) if items.is_empty() => return String::new(),
        Some(Value::Object(map)) if map.is_empty() => return String::new(),
        Some(value) => value,
    };
    match value {
        Value::String(s) => s.to_lowercase(),
        _ => py_repr(value).to_lowercase(),
    }
}

/// PARITY: `ApiErrorSummaryMixin._decorate_xai_entitlement_error` (upstream
/// lines 130-143, staticmethod). Appends the SuperGrok hint to xAI
/// permission-denied detail; idempotent (a prior decoration is detected by the
/// hint's unique substring) and a passthrough for empty/non-entitlement input.
pub fn decorate_xai_entitlement_error(detail: &str) -> String {
    if detail.is_empty() {
        return String::new();
    }
    if !is_xai_entitlement_text(&detail.to_lowercase()) {
        return detail.to_string();
    }
    if detail.contains("X Premium+ does NOT include") {
        return detail.to_string();
    }
    format!("{detail}{XAI_ENTITLEMENT_HINT}")
}

/// PARITY: `ApiErrorSummaryMixin._coerce_api_error_detail` (upstream lines
/// 145-169, staticmethod). Display-safe string for structured provider error
/// fields: verbatim strings; dicts prefer the first non-blank of
/// message/detail/error/code/type, then recurse, then fall back to sorted-key
/// JSON; lists join non-blank items with `"; "`; `None` reads as empty; bools
/// use Python spellings (`True`/`False`).
pub fn coerce_api_error_detail(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Object(map) => {
            for key in ERROR_DETAIL_KEYS {
                if let Some(Value::String(nested)) = map.get(key) {
                    if !nested.trim().is_empty() {
                        return nested.clone();
                    }
                }
            }
            for key in ERROR_DETAIL_KEYS {
                if let Some(nested) = map.get(key) {
                    let coerced = coerce_api_error_detail(nested);
                    if !coerced.is_empty() {
                        return coerced;
                    }
                }
            }
            sorted_json(value)
        }
        Value::Array(items) => items
            .iter()
            .map(coerce_api_error_detail)
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join("; "),
        Value::Null => String::new(),
        Value::Bool(true) => "True".to_string(),
        Value::Bool(false) => "False".to_string(),
        Value::Number(n) => n.to_string(),
    }
}

/// Compact JSON with recursively sorted keys, mirroring
/// `json.dumps(value, ensure_ascii=False, sort_keys=True)` (default
/// `', '`/`': '` separators, UTF-8 raw, floats in `repr()` spelling).
fn sorted_json(value: &Value) -> String {
    match value {
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            let parts: Vec<String> = keys
                .iter()
                .map(|key| {
                    format!(
                        "{}: {}",
                        serde_json::to_string(key).unwrap_or_default(),
                        sorted_json(&map[*key])
                    )
                })
                .collect();
            format!("{{{}}}", parts.join(", "))
        }
        Value::Array(items) => {
            let parts: Vec<String> = items.iter().map(sorted_json).collect();
            format!("[{}]", parts.join(", "))
        }
        Value::Number(n) => n
            .as_i64()
            .map(|i| i.to_string())
            .unwrap_or_else(|| n.as_f64().map(py_float_repr).unwrap_or_default()),
        _ => serde_json::to_string(value).unwrap_or_default(),
    }
}

/// PARITY: `agent/timeout_error_summary.py::_timeout_phase` (upstream lines
/// 29-45), as read by `_summarize_api_error`'s local import. Walks the
/// `__cause__`-only type-name chain: connect wins immediately, a pooled/upload
/// timeout keeps the caller's summary (`None`), any other non-read type stops
/// the walk (`None` unless a read timeout was already seen).
pub fn timeout_phase(cause_type_names: &[&str]) -> Option<&'static str> {
    const CONNECT: [&str; 2] = ["ConnectTimeout", "ConnectTimeoutError"];
    const READ: [&str; 4] = [
        "ReadTimeout",
        "TimeoutException",
        "ReadTimeoutError",
        "APITimeoutError",
    ];
    const OTHER: [&str; 2] = ["PoolTimeout", "WriteTimeout"];
    let mut phase: Option<&'static str> = None;
    for name in cause_type_names {
        if CONNECT.contains(name) {
            return Some("connect");
        }
        if OTHER.contains(name) {
            return None;
        }
        if !READ.contains(name) {
            break;
        }
        phase = Some("read");
    }
    phase
}

/// PARITY: `agent/timeout_error_summary.py::summarize_timeout_error` (upstream
/// lines 48-63). Phase-specific one-liner naming the phase and the setting to
/// change, or `None` for any other error. Both lines keep the "timed out"
/// wording: cron failure notices and the error classifier re-read the summary
/// as text and match on it.
pub fn summarize_timeout_error(
    cause_type_names: &[&str],
    provider: Option<&str>,
) -> Option<String> {
    match timeout_phase(cause_type_names) {
        Some("connect") => Some(
            "Connection to the provider timed out before it was established (check the base_url and network path)"
                .to_string(),
        ),
        Some("read") => {
            let key = provider
                .map(str::trim)
                .filter(|key| !key.is_empty())
                .unwrap_or("<provider>");
            Some(format!(
                "Request timed out waiting for the provider to respond (if the model needs longer, raise providers.{key}.request_timeout_seconds in config.yaml)"
            ))
        }
        _ => None,
    }
}

/// Exception shape consumed by [`summarize_api_error`]. Upstream reads
/// everything off a live exception object; the loop caller populates this at
/// the raise site.
pub struct ApiErrorShape<'a> {
    /// `str(error)`.
    pub message: &'a str,
    /// Plain `isinstance(error, ValueError)` verdict.
    pub is_value_error: bool,
    /// `isinstance(error, UnicodeEncodeError)` carve-out (upstream line 39).
    pub is_unicode_encode_error: bool,
    /// `isinstance(error, json.JSONDecodeError)` carve-out (upstream line 39).
    pub is_json_decode_error: bool,
    /// `str()` of each link following `__cause__` or `__context__`, top error
    /// first. Empty reads as the top message alone.
    pub cause_chain_texts: &'a [&'a str],
    /// `type().__name__` of each link following `__cause__` only, top first.
    pub cause_type_names: &'a [&'a str],
    /// `error.status_code` when present. `Some(0)` reads as absent, like falsy
    /// upstream.
    pub status_code: Option<i64>,
    /// `type(error).__name__` (only `GeminiAPIError` is consulted).
    pub type_name: &'a str,
    /// Parsed SDK `body` when it is a mapping.
    pub body: Option<&'a Map<String, Value>>,
    /// Underlying HTTP `response.text`, pre-read (`None` = absent or
    /// unreadable — upstream swallows read failures).
    pub response_text: Option<&'a str>,
}

/// Take the first `limit` Unicode scalars, as upstream slices code points.
fn truncate_chars(text: &str, limit: usize) -> String {
    text.chars().take(limit).collect()
}

/// `str()` for non-string message values in the response-text path: strings
/// verbatim, everything else in `repr()` spelling via [`py_repr`].
fn render_msg_value(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        _ => py_repr(value),
    }
}

fn summarize_title_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)<title[^>]*>([^<]+)</title>").expect("html title pattern"))
}

fn summarize_ray_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    // Python `str`-pattern `\s` covers NBSP and C0 controls that Rust `\s`
    // (`White_Space`) excludes; the union reproduces it.
    RE.get_or_init(|| {
        Regex::new(r"Cloudflare Ray ID:[\s\x1c-\x1f ]*<strong[^>]*>([^<]+)</strong>")
            .expect("ray id pattern")
    })
}

/// PARITY: `ApiErrorSummaryMixin._summarize_api_error` (upstream lines 171-248).
///
/// Human-readable one-liner: network/DNS failures (even SDK-wrapped, via the
/// chain) → offline hint; transport timeouts → connect/read phase plus the
/// setting to raise; malformed-stream `ValueError`s → truncated raw text;
/// Cloudflare/proxy HTML pages → `<title>` (and Ray ID); pre-composed
/// `GeminiAPIError` messages (redacted, never re-extracted); SDK body dicts
/// (coerced and xAI-decorated); `response.text` payloads when the body is empty
/// (#36109, redacted); else the decorated raw string.
pub fn summarize_api_error(shape: &ApiErrorShape<'_>, provider: Option<&str>) -> String {
    let raw = shape.message;

    // Offline DNS failures wrapped in a generic "Connection error" — inspect
    // the chain, not just the top error (upstream lines 180-189).
    let chain: &[&str] = if shape.cause_chain_texts.is_empty() {
        std::slice::from_ref(&shape.message)
    } else {
        shape.cause_chain_texts
    };
    if chain.iter().any(|text| {
        let lower = text.to_lowercase();
        NETWORK_RESOLUTION_MARKERS
            .iter()
            .any(|marker| lower.contains(marker))
    }) {
        return "Hermes can't reach the model provider. You may be offline. Check your internet connection and try again."
            .to_string();
    }

    if let Some(timeout_summary) = summarize_timeout_error(shape.cause_type_names, provider) {
        return timeout_summary;
    }

    if is_provider_stream_parse_error(
        raw,
        shape.is_value_error,
        shape.is_unicode_encode_error,
        shape.is_json_decode_error,
    ) {
        return format!(
            "Malformed provider streaming response: {}",
            truncate_chars(raw, 300)
        );
    }

    let prefix = http_prefix(shape.status_code);
    // Cloudflare / proxy HTML pages: grab the `<title>` (and Ray ID) for a
    // clean summary (upstream lines 200-209).
    if raw.contains("<!DOCTYPE") || raw.contains("<html") {
        // No empty-filter: upstream keeps a whitespace-only title as `""`
        // (only a missing title reads as the placeholder).
        let title = summarize_title_re()
            .captures(raw)
            .and_then(|captured| captured.get(1))
            .map(|title| title.as_str().trim().to_string())
            .unwrap_or_else(|| "HTML error page (title not found)".to_string());
        let ray_id = summarize_ray_re()
            .captures(raw)
            .and_then(|captured| captured.get(1))
            .map(|ray| ray.as_str().trim().to_string())
            .filter(|ray| !ray.is_empty());
        let mut parts = Vec::new();
        if let Some(code) = shape.status_code {
            if code != 0 {
                parts.push(format!("HTTP {code}"));
            }
        }
        parts.push(title);
        if let Some(ray_id) = ray_id {
            parts.push(format!("Ray {ray_id}"));
        }
        return parts.join(" — ");
    }

    // GeminiAPIError already composes a clean one-liner with guidance; don't
    // re-extract the raw body (upstream lines 211-213).
    if shape.type_name == "GeminiAPIError" {
        return redact_sensitive_text(&truncate_chars(raw, 1000), false, false, false, false);
    }

    // JSON body errors from OpenAI/Anthropic SDKs (upstream lines 215-221).
    if let Some(body) = shape.body {
        let msg = match body.get("error") {
            Some(Value::Object(_)) => body.get("error").and_then(|error| error.get("message")),
            _ => body.get("message"),
        };
        if let Some(msg) = msg.filter(|msg| json_truthy(msg)) {
            let coerced = coerce_api_error_detail(msg);
            return decorate_xai_entitlement_error(&format!(
                "{prefix}{}",
                truncate_chars(&coerced, 300)
            ));
        }
    }

    // SDK may leave body empty while httpx has the payload. Redact: the body
    // is attacker-influenced and may echo Authorization / x-api-key / request
    // JSON, which would otherwise leak into final_response + logs (upstream
    // lines 223-245, #36109).
    if let Some(snippet) = shape
        .response_text
        .map(str::trim)
        .filter(|snippet| !snippet.is_empty())
    {
        if let Some(Value::Object(payload)) = serde_json::from_str(snippet).ok().as_ref() {
            if let Some(Value::Object(err)) = payload.get("error") {
                if let Some(message) = err.get("message").filter(|msg| json_truthy(msg)) {
                    return redact_sensitive_text(
                        &format!("{prefix}{}", truncate_chars(&render_msg_value(message), 300)),
                        false,
                        false,
                        false,
                        false,
                    );
                }
            }
            if let Some(message) = payload.get("message").filter(|msg| json_truthy(msg)) {
                return redact_sensitive_text(
                    &format!("{prefix}{}", truncate_chars(&render_msg_value(message), 300)),
                    false,
                    false,
                    false,
                    false,
                );
            }
        }
        return redact_sensitive_text(
            &format!("{prefix}{}", truncate_chars(snippet, 300)),
            false,
            false,
            false,
            false,
        );
    }

    // Fallback: truncate the raw string but give more room than 200 chars
    // (upstream line 248).
    decorate_xai_entitlement_error(&format!("{prefix}{}", truncate_chars(raw, 500)))
}

/// PARITY: `ApiErrorSummaryMixin._mask_api_key_for_logs` (upstream lines
/// 250-258). Falsy keys read as `None`; 12 chars or fewer collapse to `"***"`;
/// longer keys show first-8/last-4 (`len` counts Unicode scalars as upstream
/// counts code points).
pub fn mask_api_key_for_logs(key: Option<&str>) -> Option<String> {
    let key = key.filter(|k| !k.is_empty())?;
    let chars: Vec<char> = key.chars().collect();
    if chars.len() <= 12 {
        return Some("***".to_string());
    }
    let head: String = chars.iter().take(8).collect();
    let tail: String = chars
        .iter()
        .rev()
        .take(4)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    Some(format!("{head}...{tail}"))
}

/// PARITY: `ApiErrorSummaryMixin._clean_error_message` (upstream lines 260-271).
/// Empty reads as `"Unknown error"`; HTML pages collapse to the fixed notice;
/// otherwise whitespace-collapsed and capped at 150 chars (Unicode scalars, as
/// upstream slices code points) with a `"..."` suffix.
pub fn clean_error_message(error_msg: &str) -> String {
    if error_msg.is_empty() {
        return "Unknown error".to_string();
    }
    if error_msg.trim_start().starts_with("<!DOCTYPE html") || error_msg.contains("<html") {
        return "Service temporarily unavailable (HTML error page returned)".to_string();
    }
    let cleaned: String = error_msg.split_whitespace().collect::<Vec<_>>().join(" ");
    if cleaned.chars().count() > 150 {
        let truncated: String = cleaned.chars().take(150).collect();
        return format!("{truncated}...");
    }
    cleaned
}
