//! web_extract helpers: URL validation, provider resolution, per-URL policy
//! and cache gates for extracted page content.
//!
//! PARITY: tools/web_tools_extract.py @ a6d60ed (310 LOC).
//!
//! Order of controls (each is a gate, never skipped by a cache hit):
//! secret-URL refusal -> SSRF filter -> provider resolution (strict
//! selection) -> per-URL website policy -> disk cache -> vendor call with
//! one-shot keyless rescue -> website policy + SSRF re-gate on every page
//! reported under a URL that was not requested (redirect targets).
//!
//! PORT SEAMS (all intentional; async and unported-subsystem boundaries):
//! - Upstream is `asyncio` throughout (`_fetch_with_rescue`,
//!   `_dispatch_extract`, `_extract_safe_urls`, `_gate_final_urls`,
//!   `_final_url_refusal`, `_cached_final_url_allowed`). This crate is
//!   synchronous (same seam as `ToolHandler` in `registry.rs`: async Python
//!   handlers are adapted by their tool crates before registration). This
//!   module ports the synchronous decision cores — validation, error
//!   constructors, merge order, timeout coercion, whole-batch predicate,
//!   provider resolution, redirect-gate predicates, cache-slot selection —
//!   and leaves the async vendor dispatch, disk cache (`tools/web_result_cache`),
//!   keyless rescue (`tools/web_tools_rescue`), website-policy check
//!   (`tools/website_policy`, still a stub in this repo), and the async SSRF
//!   re-gate to the registry/provider seam when those land. The pure gates
//!   they call are pinned here so the control order cannot drift.
//! - `agent.web_search_registry` (provider objects, active-provider walk,
//!   `_disabled_web_plugin_for`) is unported: providers resolve against an
//!   injected snapshot ([`set_extract_providers_for_test`], wired by the
//!   registry owner at startup when it lands); unwired, resolution returns
//!   the honest "no provider configured" error, never a fake provider.
//!   The disabled-plugin lookup is the same shape of seam
//!   ([`set_disabled_web_plugin_hook_for_test`]); unwired, the fallback
//!   error is used, matching upstream when no plugin is disabled.
//! - `tools.web_tools._load_web_config` (extract timeout) is unported (CLI
//!   config crate): the reader is an injectable loader hook
//!   ([`set_extract_timeout_loader`]); unwired, the 120s default applies.
//! - Secret-URL refusal mirrors `agent.redact._PREFIX_RE` searched over the
//!   raw, percent-decoded, normalized, and decoded-normalized spellings.
//!   The gate compiles the `_PREFIX_PATTERNS` vendor family plus the
//!   `KEY=value` assignment shapes from the same upstream redact module
//!   (all patterns verified verbatim @ a6d60ed); the logging crate owns the
//!   exact `_PREFIX_RE` alternation when it re-ports.
//! - `float()` coercion for the timeout rejects numeric strings with
//!   underscores (default) while Python accepts them; every other shape
//!   matches.
//! - `merge_in_order` raises on a position the caller never supplied (the
//!   upstream `KeyError` arm): fixed + fetch positions must cover
//!   `0..total`, which `validate_extract_urls` guarantees by construction.

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

use once_cell::sync::Lazy;
use serde_json::{Value, json};

/// Whole-batch failure marker when a provider returns nothing usable.
pub const NO_RESULT_ERROR: &str = "Extract backend returned no result for this URL";

/// Wall-clock cap for one provider `extract()` dispatch in seconds.
pub const DEFAULT_EXTRACT_TIMEOUT_S: f64 = 120.0;

/// Backends named in the search-only / no-provider guidance.
pub const EXTRACT_BACKENDS_HINT: &str = "firecrawl, tavily, keenable, exa, or parallel.";

/// Whole-call refusal when any URL carries what looks like a secret.
pub const SECRET_URL_REFUSAL: &str =
    "Blocked: URL contains what appears to be an API key or token. Secrets must not be sent in URLs.";

/// Upstream `_INVALID_ITEM_ERROR` template (`{}` is the item index).
pub fn invalid_item_error(index: usize) -> String {
    format!(
        "Invalid URL item at index {index}: expected a URL string or an object with a string 'url' or 'href' field"
    )
}

// ---------------------------------------------------------------------------
// Secret-URL gate (upstream `agent.redact._PREFIX_RE`)
// ---------------------------------------------------------------------------

/// Vendor key prefixes (`_PREFIX_PATTERNS` @ a6d60ed, verified verbatim).
const VENDOR_PREFIX_PATTERNS: &[&str] = &[
    "sk-[A-Za-z0-9_-](?:\\.?[A-Za-z0-9_-]){9,}",
    "ctx7sk-[A-Za-z0-9_-]{10,}",
    "ghp_[A-Za-z0-9]{10,}",
    "github_pat_[A-Za-z0-9_]{10,}",
    "gho_[A-Za-z0-9]{10,}",
    "ghu_[A-Za-z0-9]{10,}",
    "ghs_[A-Za-z0-9]{10,}",
    "ghr_[A-Za-z0-9]{10,}",
    "xapp-\\d+-[A-Za-z0-9-]{10,}",
    "xox[baprs]-[A-Za-z0-9-]{10,}",
    "AIza[A-Za-z0-9_-]{30,}",
    "GOCSPX-[A-Za-z0-9_-]{8,}",
    "ya29\\.(?:[a-z]\\.)?[A-Za-z0-9_-]{20,}",
    "AQ\\.[A-Za-z0-9_-]{40,}",
    "1//0[A-Za-z0-9_-]{20,}",
    "pplx-[A-Za-z0-9]{10,}",
    "fal_[A-Za-z0-9_-]{10,}",
    "fc-[A-Za-z0-9]{10,}",
    "bb_live_[A-Za-z0-9_-]{10,}",
    "gAAAA[A-Za-z0-9_=-]{20,}",
    "AKIA[A-Z0-9]{16}",
    "sk_live_[A-Za-z0-9]{10,}",
    "sk_test_[A-Za-z0-9]{10,}",
    "rk_live_[A-Za-z0-9]{10,}",
    "SG\\.(?:[A-Za-z0-9_-]{22,}\\.[A-Za-z0-9_-]{10,}|(?![a-z0-9_]{22,}(?![A-Za-z0-9_-]))(?![A-Z0-9_]{22,}(?![A-Za-z0-9_-]))[A-Za-z0-9_-]{22,}(?!\\()",
    "hf_[A-Za-z0-9]{10,}",
    "r8_[A-Za-z0-9]{10,}",
    "npm_[A-Za-z0-9]{10,}",
    "pypi-[A-Za-z0-9_-]{10,}",
    "dop_v1_[A-Za-z0-9]{10,}",
    "doo_v1_[A-Za-z0-9]{10,}",
    "am_(?:org_)?[A-Za-z0-9]{20,}",
    "sk_[A-Za-z0-9_]{10,}",
    "tvly-(?:[A-Za-z0-9]{1,8}-){0,3}[A-Za-z0-9]{10,}",
    "exa_[A-Za-z0-9]{10,}",
    "gsk_[A-Za-z0-9]{10,}",
    "syt_[A-Za-z0-9]{10,}",
    "retaindb_[A-Za-z0-9]{10,}",
    "hsk-[A-Za-z0-9]{10,}",
    "mem0_[A-Za-z0-9]{10,}",
    "brv_[A-Za-z0-9]{10,}",
    "xai-[A-Za-z0-9]{30,}",
    "ntn_[A-Za-z0-9]{10,}",
    "fw-[A-Za-z0-9]{30,}",
    "fw_[A-Za-z0-9]{30,}",
    "fpk_[A-Za-z0-9]{30,}",
    "glpat-[A-Za-z0-9_\\-]{10,}",
    "gloas-[A-Za-z0-9_\\-]{10,}",
    "gldt-[A-Za-z0-9_\\-]{10,}",
    "glrt-[A-Za-z0-9_.\\-]{10,}",
    "glrtr-[A-Za-z0-9_.\\-]{10,}",
    "glcbt-[A-Za-z0-9_\\-]{10,}",
    "glptt-[A-Za-z0-9_\\-]{10,}",
    "glft-[A-Za-z0-9_\\-]{10,}",
    "glimt-[A-Za-z0-9_\\-]{10,}",
    "glagent-[A-Za-z0-9_\\-]{10,}",
    "glsoat-[A-Za-z0-9_\\-]{10,}",
    "glffct-[A-Za-z0-9_\\-]{10,}",
    "glwt-[A-Za-z0-9_\\-]{10,}",
    "GR1348941[A-Za-z0-9_\\-]{10,}",
    "glsa_[A-Za-z0-9]{10,}(?:_[A-Fa-f0-9]{8})?",
    "glc_eyJ[A-Za-z0-9+/]{29,}={0,3}",
    "pk-lf-[A-Za-z0-9\\-]{8,}",
];

/// Uppercase `KEY=value` shape (`_ENV_ASSIGN_RE` @ a6d60ed, verbatim).
const ENV_ASSIGN_PATTERN: &str = r#"([A-Z0-9_]{0,50}(?:API_?KEY|KEY|TOKEN|SECRET|PASSWORD|PASSWD|PASS|PW|CREDENTIAL|AUTH)[A-Z0-9_]{0,50})\s*=\s*(['"]?)(\S+)\2"#;

/// Underscore-boundary lowercase `key=value` shape (`_ENV_ASSIGN_LOWER_RE`
/// @ a6d60ed, verbatim; case-insensitive).
const ENV_ASSIGN_LOWER_PATTERN: &str = r#"((?<![a-z0-9_])[a-z0-9_]+(?:_|^)(?:key|pass|pw|token|secret|password|passwd|credential|auth)(?=[^a-z0-9_]|$)\s*=\s*(['"]?)(\S+)\2)"#;

static SECRET_PREFIX_RE: Lazy<fancy_regex::Regex> = Lazy::new(|| {
    fancy_regex::Regex::new(&VENDOR_PREFIX_PATTERNS.join("|"))
        .expect("web_tools_extract vendor secret patterns compile")
});

static SECRET_ENV_RE: Lazy<fancy_regex::Regex> = Lazy::new(|| {
    fancy_regex::Regex::new(ENV_ASSIGN_PATTERN).expect("web_tools_extract env-assign pattern compiles")
});

static SECRET_ENV_LOWER_RE: Lazy<fancy_regex::Regex> = Lazy::new(|| {
    fancy_regex::RegexBuilder::new(ENV_ASSIGN_LOWER_PATTERN)
        .case_insensitive(true)
        .build()
        .expect("web_tools_extract lowercase env-assign pattern compiles")
});

/// True when `candidate` looks like it carries a secret (vendor-prefixed
/// token or a `KEY=value` assignment). Fail-closed on engine error.
pub fn url_contains_secret(candidate: &str) -> bool {
    if SECRET_PREFIX_RE.is_match(candidate).unwrap_or(true) {
        return true;
    }
    if SECRET_ENV_RE.is_match(candidate).unwrap_or(true) {
        return true;
    }
    if SECRET_ENV_LOWER_RE.is_match(candidate).unwrap_or(true) {
        return true;
    }
    false
}

/// `urllib.parse.unquote`: `%HH` decodes to bytes (UTF-8, lossy); `+`
/// stays `+`; malformed `%` stays literal.
pub fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = |b: u8| (b as char).to_digit(16);
            match (bytes.get(i + 1), bytes.get(i + 2)) {
                (Some(&h), Some(&l)) => match (hex(h), hex(l)) {
                    (Some(h), Some(l)) => {
                        out.push((h * 16 + l) as u8);
                        i += 3;
                    }
                    _ => {
                        out.push(b'%');
                        i += 1;
                    }
                },
                _ => {
                    out.push(b'%');
                    i += 1;
                }
            }
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

// ---------------------------------------------------------------------------
// Model-supplied item handling
// ---------------------------------------------------------------------------

/// Python truthiness over JSON values (upstream `or` in `_web_extract_url`).
fn json_truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                i != 0
            } else if let Some(u) = n.as_u64() {
                u != 0
            } else if let Some(f) = n.as_f64() {
                f != 0.0
            } else {
                true
            }
        }
        Value::String(s) => !s.is_empty(),
        Value::Array(items) => !items.is_empty(),
        Value::Object(map) => !map.is_empty(),
    }
}

/// URL from a model-supplied extract item (str, or dict with `url`/`href`);
/// None when unusable. A truthy non-string never falls through to `href`.
pub fn web_extract_url(value: &Value) -> Option<String> {
    match value {
        Value::String(s) => {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_string())
            }
        }
        Value::Object(map) => {
            let raw = match map.get("url") {
                Some(v) if json_truthy(v) => Some(v),
                _ => map.get("href"),
            };
            match raw {
                Some(Value::String(s)) => {
                    let trimmed = s.trim();
                    if trimmed.is_empty() {
                        None
                    } else {
                        Some(trimmed.to_string())
                    }
                }
                _ => None,
            }
        }
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// Provider errors (strict selection)
// ---------------------------------------------------------------------------

/// Error text when the configured backend's bundled plugin is disabled.
pub fn disabled_plugin_error(capability: &str, disabled_key: &str) -> String {
    let vendor = disabled_key.splitn(2, '/').nth(1).unwrap_or(disabled_key);
    format!(
        "web.{capability}_backend is set to '{vendor}', but its plugin ('{disabled_key}') is disabled \
in config. Re-enable it with `hermes plugins enable {disabled_key}` \
(or remove it from plugins.disabled)."
    )
}

/// Disabled-plugin lookup seam (`agent.web_search_registry.
/// _disabled_web_plugin_for`); unwired until the registry lands.
pub type DisabledPluginHook = fn(&str) -> Option<String>;

static DISABLED_PLUGIN_HOOK: Mutex<Option<DisabledPluginHook>> = Mutex::new(None);

/// Test/wiring seam for the disabled-plugin lookup.
#[doc(hidden)]
pub fn set_disabled_web_plugin_hook_for_test(hook: Option<DisabledPluginHook>) {
    *DISABLED_PLUGIN_HOOK
        .lock()
        .unwrap_or_else(|e| e.into_inner()) = hook;
}

fn disabled_web_plugin_for(capability: &str) -> Option<String> {
    DISABLED_PLUGIN_HOOK
        .lock()
        .map(|guard| *guard)
        .unwrap_or(None)
        .and_then(|hook| hook(capability))
}

/// Error when no provider resolved: name the disabled bundled plugin when
/// that is the real cause, else the fallback.
pub fn no_provider_error(capability: &str, fallback: &str) -> String {
    match disabled_web_plugin_for(capability) {
        Some(key) => disabled_plugin_error(capability, &key),
        None => fallback.to_string(),
    }
}

/// Error for a stored-but-unregistered backend. Strict selection never
/// silently switches to whatever the availability walk finds.
pub fn strict_selection_error(capability: &str, backend: &str) -> String {
    let failure = "no registered web extract provider has that name";
    let quoted = format!("'{backend}'");
    let err = crate::tool_backend_helpers::selection_error("web", &quoted, failure);
    no_provider_error(capability, &err)
}

// ---------------------------------------------------------------------------
// Result entries and merge order
// ---------------------------------------------------------------------------

/// One per-URL result entry (`title`/`content` empty when `error` is set).
pub fn result_entry(url: &str, error: Option<&str>) -> Value {
    let error_value = error.map(Value::from).unwrap_or(Value::Null);
    json!({
        "url": url,
        "title": "",
        "content": "",
        "error": error_value,
    })
}

/// Whole-call JSON error envelope (`{"success": false, "error": ...}`).
pub fn extract_error_json(error: &str) -> String {
    serde_json::to_string(&json!({"success": false, "error": error})).unwrap_or_default()
}

/// Whole-call refusal JSON (exfiltration prevention): the caller drops all
/// normalized state and returns this envelope.
pub fn refuse_all(error: &str) -> String {
    extract_error_json(error)
}

/// Rebuild a `total`-long result list: `fixed` entries by position, fetched
/// `results` at `fetch_positions` (a short provider list yields
/// [`NO_RESULT_ERROR`] entries for the rest).
pub fn merge_in_order(
    total: usize,
    fixed: &HashMap<usize, Value>,
    fetch_positions: &[usize],
    fetch_urls: &[String],
    results: &[Value],
) -> Vec<Value> {
    let mut merged: HashMap<usize, Value> = fixed.clone();
    for (pos, position) in fetch_positions.iter().enumerate() {
        let entry = match results.get(pos) {
            Some(result) => result.clone(),
            None => result_entry(
                fetch_urls.get(pos).map(String::as_str).unwrap_or(""),
                Some(NO_RESULT_ERROR),
            ),
        };
        merged.insert(*position, entry);
    }
    (0..total)
        .map(|i| {
            merged
                .remove(&i)
                .expect("merge_in_order: position missing from fixed + fetch_positions")
        })
        .collect()
}

// ---------------------------------------------------------------------------
// URL validation
// ---------------------------------------------------------------------------

/// Outcome of [`validate_extract_urls`].
#[derive(Debug, Clone, Default)]
pub struct ValidatedUrls {
    /// Normalized fetch targets, in input order.
    pub normalized_urls: Vec<String>,
    /// Input positions of `normalized_urls`.
    pub normalized_indices: Vec<usize>,
    /// Per-position entries for unusable items.
    pub invalid: HashMap<usize, Value>,
    /// Whole-call refusal envelope (exfiltration prevention), if any.
    pub blocked_json: Option<String>,
}

/// Normalize model-supplied items and block URLs carrying secrets
/// (percent-encoded forms are unquoted and checked too). A secret anywhere
/// refuses the whole call: all normalized state is dropped and
/// `blocked_json` carries the refusal.
pub fn validate_extract_urls(urls: &[Value]) -> ValidatedUrls {
    let mut normalized_urls = Vec::new();
    let mut normalized_indices = Vec::new();
    let mut invalid: HashMap<usize, Value> = HashMap::new();
    for (index, item) in urls.iter().enumerate() {
        let raw = match web_extract_url(item) {
            Some(url) => url,
            None => {
                invalid.insert(index, result_entry("", Some(&invalid_item_error(index))));
                continue;
            }
        };
        let normalized = hermes_utils::url_safety::normalize_url_for_request(&raw);
        let spellings = [
            raw.clone(),
            percent_decode(&raw),
            normalized.clone(),
            percent_decode(&normalized),
        ];
        if spellings.iter().any(|c| url_contains_secret(c)) {
            return ValidatedUrls {
                normalized_urls: Vec::new(),
                normalized_indices: Vec::new(),
                invalid: HashMap::new(),
                blocked_json: Some(refuse_all(SECRET_URL_REFUSAL)),
            };
        }
        normalized_indices.push(index);
        normalized_urls.push(normalized);
    }
    ValidatedUrls {
        normalized_urls,
        normalized_indices,
        invalid,
        blocked_json: None,
    }
}

// ---------------------------------------------------------------------------
// Provider resolution (registry seam)
// ---------------------------------------------------------------------------

/// Extract-capable (or search-only) provider record from the web registry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtractProviderInfo {
    /// Registry name (`web.extract_backend` value).
    pub name: String,
    /// Human-readable name used in the search-only error.
    pub display_name: String,
    /// Whether the backend implements `extract()`.
    pub supports_extract: bool,
}

/// Registry snapshot seam (`agent.web_search_registry`); `None` until the
/// registry lands. Never a fake provider: empty means "none registered".
static EXTRACT_PROVIDERS: Mutex<Option<Vec<ExtractProviderInfo>>> = Mutex::new(None);

/// Test/wiring seam for the provider snapshot.
#[doc(hidden)]
pub fn set_extract_providers_for_test(providers: Option<Vec<ExtractProviderInfo>>) {
    *EXTRACT_PROVIDERS.lock().unwrap_or_else(|e| e.into_inner()) = providers;
}

/// Outcome of [`resolve_extract_provider`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExtractResolution {
    /// The provider to dispatch to.
    Provider(ExtractProviderInfo),
    /// JSON error envelope; dispatch must not proceed.
    ErrorJson(String),
}

/// Resolve the extract provider for `backend`. A registered search-only
/// backend is a typed error (never a silent switch). An unregistered name
/// with a stored web selection is a strict-selection error; with no
/// selection, fall through to the availability walk (first extract-capable
/// registry entry); with nothing available, the no-provider error.
pub fn resolve_extract_provider(backend: &str) -> ExtractResolution {
    let snapshot: Vec<ExtractProviderInfo> = EXTRACT_PROVIDERS
        .lock()
        .map(|guard| guard.clone())
        .unwrap_or(None)
        .unwrap_or_default();
    if !backend.is_empty() {
        if let Some(provider) = snapshot.iter().find(|p| p.name == backend) {
            if provider.supports_extract {
                return ExtractResolution::Provider(provider.clone());
            }
            return ExtractResolution::ErrorJson(extract_error_json(&format!(
                "{} is a search-only backend and cannot extract URL content. Set web.extract_backend to {EXTRACT_BACKENDS_HINT}",
                provider.display_name
            )));
        }
        if crate::tool_backend_helpers::selection_exists("web") {
            return ExtractResolution::ErrorJson(extract_error_json(&strict_selection_error(
                "extract", backend,
            )));
        }
    }
    if let Some(provider) = snapshot.iter().find(|p| p.supports_extract) {
        return ExtractResolution::Provider(provider.clone());
    }
    ExtractResolution::ErrorJson(extract_error_json(&no_provider_error(
        "extract",
        &format!("No web extract provider configured. Set web.extract_backend to {EXTRACT_BACKENDS_HINT}"),
    )))
}

// ---------------------------------------------------------------------------
// Extract timeout (`web.extract_timeout`)
// ---------------------------------------------------------------------------

/// Config-reader hook (`tools.web_tools._load_web_config`); returns the web
/// config mapping, or `None` when unavailable. Unwired = built-in default.
pub type ExtractTimeoutLoader = fn() -> Option<Value>;

static EXTRACT_TIMEOUT_LOADER: Mutex<Option<ExtractTimeoutLoader>> = Mutex::new(None);

/// Wire the web-config reader (owned by the config crate when it lands).
#[doc(hidden)]
pub fn set_extract_timeout_loader(loader: Option<ExtractTimeoutLoader>) {
    *EXTRACT_TIMEOUT_LOADER
        .lock()
        .unwrap_or_else(|e| e.into_inner()) = loader;
}

/// `float()` over the JSON shapes a YAML config can yield. `None` means
/// "fall back to [`DEFAULT_EXTRACT_TIMEOUT_S`]" (upstream `TypeError` /
/// `ValueError` arms); bools coerce as `1.0` / `0.0` like Python.
fn coerce_timeout_seconds(value: Option<&Value>) -> Option<f64> {
    match value {
        None | Some(Value::Null) => None,
        Some(Value::Bool(true)) => Some(1.0),
        Some(Value::Bool(false)) => Some(0.0),
        Some(Value::Number(n)) => n.as_f64(),
        Some(Value::String(s)) => s.trim().parse::<f64>().ok(),
        Some(Value::Array(_)) | Some(Value::Object(_)) => None,
    }
}

/// Wall-clock cap for one provider `extract()` dispatch (`web.
/// extract_timeout`, default 120s). 0 or a negative value disables the cap;
/// any unreadable value falls back to the default. Never raises.
pub fn extract_timeout_seconds() -> f64 {
    let raw: Option<Value> = match EXTRACT_TIMEOUT_LOADER.lock().map(|guard| *guard) {
        Ok(Some(loader)) => std::panic::catch_unwind(std::panic::AssertUnwindSafe(loader))
            .ok()
            .flatten(),
        _ => None,
    };
    let value = match raw.as_ref() {
        Some(Value::Object(map)) => map.get("extract_timeout"),
        _ => None,
    };
    coerce_timeout_seconds(value).unwrap_or(DEFAULT_EXTRACT_TIMEOUT_S)
}

// ---------------------------------------------------------------------------
// Whole-batch failure predicate
// ---------------------------------------------------------------------------

/// True when the WHOLE batch failed with non-origin errors (backend outage,
/// not per-page problems): every result carries a non-empty error and none
/// of them is an origin HTTP 4xx/5xx (the page's own answer, via
/// `plugins.web._common.is_origin_http_error`, passed in as the predicate).
pub fn backend_failed_whole_batch(
    results: &[Value],
    is_origin_http_error: &dyn Fn(&str) -> bool,
) -> bool {
    if results.is_empty() {
        return false;
    }
    let mut errors: Vec<&str> = Vec::with_capacity(results.len());
    for result in results {
        match result.get("error").and_then(Value::as_str) {
            Some(error) if !error.is_empty() => errors.push(error),
            _ => return false,
        }
    }
    !errors.iter().any(|error| is_origin_http_error(error))
}

// ---------------------------------------------------------------------------
// Redirect re-gating cores (async dispatch calls these)
// ---------------------------------------------------------------------------

/// True when a page must pass the website-policy + SSRF gates again: it is
/// reported under a URL other than one asked for (a redirect target or a
/// canonicalised host) and carries no error. Covers every provider shape —
/// the vendor's own URL, `metadata.sourceURL`, and rescued batches alike.
pub fn needs_final_url_gate(fetched: &Value, requested: &HashSet<String>) -> bool {
    let url = fetched.get("url").and_then(Value::as_str).unwrap_or("");
    let has_error = fetched
        .get("error")
        .and_then(Value::as_str)
        .is_some_and(|error| !error.is_empty());
    !url.is_empty() && !requested.contains(url) && !has_error
}

/// Website-policy block record (upstream `blocked` dict subset).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PolicyBlock {
    /// Blocked host.
    pub host: String,
    /// Rule that blocked it.
    pub rule: String,
    /// Policy source.
    pub source: String,
    /// Human-readable message (the refusal `error` when set).
    pub message: String,
}

/// Refusal entry for a redirect target that fails the website-policy or
/// SSRF gate, in the shape Firecrawl's own redirect re-check returns. A
/// policy check that raises refuses fail-closed with a check-failure error.
pub fn final_url_refusal_entry(
    final_url: &str,
    title: &str,
    error: &str,
    policy: Option<&PolicyBlock>,
) -> Value {
    let mut entry = json!({
        "url": final_url,
        "title": title,
        "content": "",
        "raw_content": "",
        "error": error,
    });
    if let Some(block) = policy {
        let host = block.host.clone();
        let rule = block.rule.clone();
        let source = block.source.clone();
        entry["blocked_by_policy"] = json!({
            "host": host,
            "rule": rule,
            "source": source,
        });
    }
    entry
}

/// Preferred content for the cache write: `raw_content`, else `content`.
pub fn fetch_gate_content(fetched: &Value) -> &str {
    let raw = fetched
        .get("raw_content")
        .and_then(Value::as_str)
        .unwrap_or("");
    if !raw.is_empty() {
        return raw;
    }
    fetched.get("content").and_then(Value::as_str).unwrap_or("")
}

/// Cache slot for one fetched page, or `None` when the page must be served
/// but never cached. Never by list position (providers omit failed URLs or
/// return successes out of request order, and a positional write filed one
/// page's text under another URL's key for the whole TTL):
/// `metadata.sourceURL` counts because Keenable/Firecrawl put the requested
/// URL there when `url` is the redirect target. An entry naming no requested
/// URL is served but not cached (a miss re-fetches; a mis-key poisons).
pub fn cache_slot_for_fetch(
    fetched_url: Option<&str>,
    metadata_source: Option<&str>,
    requested: &HashSet<String>,
) -> Option<String> {
    [fetched_url, metadata_source]
        .into_iter()
        .flatten()
        .find(|candidate| requested.contains(*candidate))
        .map(str::to_string)
}

/// Whether one fetched page may be written to the disk cache: it names a
/// requested URL ([`cache_slot_for_fetch`]), carries content, and has no
/// error. Rescued batches are never cached (checked by the caller).
pub fn should_cache_fetch(fetched: &Value, requested: &HashSet<String>) -> Option<String> {
    let has_error = fetched
        .get("error")
        .and_then(Value::as_str)
        .is_some_and(|error| !error.is_empty());
    if has_error || fetch_gate_content(fetched).is_empty() {
        return None;
    }
    let fetched_url = fetched.get("url").and_then(Value::as_str);
    let source = fetched
        .get("metadata")
        .and_then(|meta| meta.as_object())
        .and_then(|meta| meta.get("sourceURL"))
        .and_then(Value::as_str);
    cache_slot_for_fetch(fetched_url, source, requested)
}
