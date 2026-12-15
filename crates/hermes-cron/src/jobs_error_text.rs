//! Error text bound for cron's durable stores (jobs.json, executions.db).
//! PARITY: `cron/jobs_error_text.py` @ a6d60ed (`MAX_PERSISTED_ERROR_CHARS`,
//! `sanitize_persisted_error`, `scrub_retained_stamps`).
//!
//! Raw provider/stderr text must not reach a store that survives restarts and
//! gets backed up. A redactor failure stores a placeholder, never the scanned
//! text, and never raises to the caller recording the run outcome.
//!
//! Divergence: `hermes_logging::redact_sensitive_text(force=true,
//! redact_url_credentials=true)` is the full upstream redactor, but this crate
//! cannot declare that dependency while `Cargo.toml` is owned by another
//! agent. The masks below cover the secret shapes that reach cron errors
//! (known token prefixes, URL credentials, bearer tokens, private-key blocks,
//! secret env assignments); swapping in the shared redactor is a Cargo.toml
//! ownership change, not a behavior change.

/// Bound on persisted error text (`cron/jobs_error_text.py:9`).
pub const MAX_PERSISTED_ERROR_CHARS: usize = 2000;

/// Stored when redaction fails (`cron/jobs_error_text.py:28`).
pub const REDACTION_FAILED_PLACEHOLDER: &str = "[REDACTED - redaction failed]";

/// Known token prefixes and their minimum suffix length, from
/// `agent/redact.py:_PREFIX_PATTERNS` (via hermes-logging/redact.rs:81-137).
const TOKEN_PREFIXES: &[(&str, usize)] = &[
    ("sk-", 10),
    ("ghp_", 10),
    ("github_pat_", 10),
    ("gho_", 10),
    ("ghu_", 10),
    ("ghs_", 10),
    ("ghr_", 10),
    ("xapp-", 10),
    ("xoxb-", 10),
    ("xoxa-", 10),
    ("xoxp-", 10),
    ("xoxr-", 10),
    ("xoxs-", 10),
    ("AIza", 30),
    ("pplx-", 10),
    ("fal_", 10),
    ("fc-", 10),
    ("bb_live_", 10),
    ("gAAAA", 20),
    ("AKIA", 16),
    ("sk_live_", 10),
    ("sk_test_", 10),
    ("rk_live_", 10),
    ("SG.", 10),
    ("hf_", 10),
    ("r8_", 10),
    ("npm_", 10),
    ("pypi-", 10),
    ("dop_v1_", 10),
    ("doo_v1_", 10),
    ("am_", 10),
    ("sk_", 10),
    ("tvly-", 10),
    ("exa_", 10),
    ("gsk_", 10),
    ("syt_", 10),
    ("retaindb_", 10),
    ("hsk-", 10),
    ("mem0_", 10),
    ("brv_", 10),
    ("xai-", 30),
    ("ntn_", 10),
    ("fw-", 30),
    ("fw_", 30),
    ("fpk_", 30),
    ("glpat-", 10),
    ("gloas-", 10),
    ("gldt-", 10),
    ("glrt-", 10),
    ("glrtr-", 10),
    ("glcbt-", 10),
    ("glptt-", 10),
    ("glft-", 10),
    ("glimt-", 10),
    ("glagent-", 10),
    ("glsoat-", 10),
    ("glffct-", 10),
    ("glwt-", 10),
    ("GR1348941", 10),
];

/// Key names whose assigned value is a secret (`redact.rs:175-187`).
const SECRET_KEY_WORDS: &[&str] = &[
    "API_KEY",
    "APIKEY",
    "KEY",
    "TOKEN",
    "SECRET",
    "PASSWORD",
    "PASSWD",
    "CREDENTIAL",
    "AUTH",
];

/// `agent/redact.py:_SENSITIVE_QUERY_PARAMS` (redact.rs:24-45).
fn is_sensitive_query_param(name: &str) -> bool {
    matches!(
        name,
        "access_token"
            | "refresh_token"
            | "id_token"
            | "token"
            | "api_key"
            | "apikey"
            | "client_secret"
            | "password"
            | "auth"
            | "jwt"
            | "session"
            | "secret"
            | "key"
            | "code"
            | "signature"
            | "x-amz-signature"
    )
}

/// Scrub and bound error text bound for `jobs.json` / `executions.db`.
/// `None` (no error) stays `None`; an empty error stays empty (upstream
/// `if not error: return error`).
pub fn sanitize_persisted_error(error: Option<&str>) -> Option<String> {
    sanitize_persisted_error_with(error, |text| Ok::<_, ()>(redact_error_text(text)))
}

/// Same scrub with an injected redactor. Rust has no exception channel, so a
/// redactor failure is `Err`, mirroring the upstream `try/except` seam; the
/// production path always supplies the real redactor.
pub fn sanitize_persisted_error_with<E>(
    error: Option<&str>,
    redactor: impl FnOnce(&str) -> Result<String, E>,
) -> Option<String> {
    let error = error?;
    if error.is_empty() {
        return Some(String::new());
    }
    match redactor(error) {
        Ok(text) => Some(text.chars().take(MAX_PERSISTED_ERROR_CHARS).collect()),
        Err(_) => {
            log::warn!("Failed to redact cron error before persisting it");
            Some(REDACTION_FAILED_PLACEHOLDER.to_string())
        }
    }
}

/// Scrub the sticky stamps kept across run-outcome rewrites
/// (`jobs_error_text.py:32-40`): `last_failure` / `last_fire_error` dicts with
/// a `detail`. Absent, non-object, or empty stamps are untouched.
pub fn scrub_retained_stamps(job: &mut serde_json::Map<String, serde_json::Value>) {
    for field in ["last_failure", "last_fire_error"] {
        let Some(serde_json::Value::Object(stamp)) = job.get_mut(field) else {
            continue;
        };
        let Some(detail) = stamp.get("detail") else {
            continue;
        };
        if !is_truthy(detail) {
            continue;
        }
        let text = match detail {
            serde_json::Value::String(s) => s.clone(),
            other => other.to_string(),
        };
        if let Some(safe) = sanitize_persisted_error(Some(&text)) {
            stamp.insert("detail".to_string(), serde_json::Value::String(safe));
        }
    }
}

/// Python truthiness, limited to JSON values (upstream skips a falsy detail).
fn is_truthy(value: &serde_json::Value) -> bool {
    match value {
        serde_json::Value::Null => false,
        serde_json::Value::Bool(b) => *b,
        serde_json::Value::Number(n) => n.as_f64() != Some(0.0),
        serde_json::Value::String(s) => !s.is_empty(),
        serde_json::Value::Array(a) => !a.is_empty(),
        serde_json::Value::Object(o) => !o.is_empty(),
    }
}

fn redact_error_text(text: &str) -> String {
    let text = redact_private_keys(text);
    let text = redact_token_prefixes(&text);
    let text = redact_urls(&text);
    let text = redact_bearer(&text);
    redact_env_assignments(&text)
}

/// `_mask_token` (redact.rs:408-413): first 6 + `...` + last 4, floor 18.
fn mask_token(token: &str) -> String {
    let chars: Vec<char> = token.chars().collect();
    if chars.len() < 18 {
        return "***".to_string();
    }
    let head: String = chars.iter().take(6).collect();
    let tail: String = chars
        .iter()
        .rev()
        .take(4)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    format!("{head}...{tail}")
}

/// Copy `text` while `next` replaces selected spans `(start, end, text)`.
fn rewrite(
    text: &str,
    mut next: impl FnMut(&str, usize) -> Option<(usize, usize, String)>,
) -> String {
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < text.len() {
        if let Some((start, end, replacement)) = next(text, i) {
            if i <= start && start < end && end <= text.len() {
                out.push_str(&text[i..start]);
                out.push_str(&replacement);
                i = end;
                continue;
            }
        }
        let ch = text[i..].chars().next().expect("non-empty slice");
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn redact_token_prefixes(text: &str) -> String {
    rewrite(text, |text, i| {
        for (prefix, min_tail) in TOKEN_PREFIXES {
            if !text[i..].starts_with(*prefix) {
                continue;
            }
            let start = i;
            let mut end = i + prefix.len();
            let bytes = text.as_bytes();
            while end < bytes.len()
                && (bytes[end].is_ascii_alphanumeric()
                    || matches!(bytes[end], b'_' | b'-' | b'.' | b'=' | b'+' | b'/'))
            {
                end += 1;
            }
            if end - (i + prefix.len()) >= *min_tail {
                return Some((start, end, mask_token(&text[start..end])));
            }
        }
        None
    })
}

fn redact_urls(text: &str) -> String {
    rewrite(text, |text, i| {
        let scheme_sep = i + text[i..].find("://")?;
        let bytes = text.as_bytes();
        let mut start = scheme_sep;
        while start > i
            && (bytes[start - 1].is_ascii_alphanumeric()
                || matches!(bytes[start - 1], b'+' | b'-' | b'.'))
        {
            start -= 1;
        }
        let mut end = scheme_sep + 3;
        while end < bytes.len()
            && !bytes[end].is_ascii_whitespace()
            && !matches!(bytes[end], b'"' | b'\'' | b'<' | b'>' | b'`')
        {
            end += 1;
        }
        Some((start, end, redact_url(&text[start..end])))
    })
}

fn redact_url(url: &str) -> String {
    let Some(scheme_end) = url.find("://") else {
        return url.to_string();
    };
    let prefix = &url[..scheme_end + 3];
    let mut rest = &url[scheme_end + 3..];
    let mut fragment = "";
    if let Some(idx) = rest.find('#') {
        fragment = &rest[idx..];
        rest = &rest[..idx];
    }
    let (base, query) = match rest.split_once('?') {
        Some((base, query)) => (base, Some(query)),
        None => (rest, None),
    };
    let (authority, path) = match base.find('/') {
        Some(idx) => (&base[..idx], &base[idx..]),
        None => (base, ""),
    };
    let authority = match authority.rsplit_once('@') {
        Some((userinfo, host)) => match userinfo.split_once(':') {
            Some((user, _password)) => format!("{user}:***@{host}"),
            None => format!("***@{host}"),
        },
        None => authority.to_string(),
    };
    let mut out = format!("{prefix}{authority}{path}");
    if let Some(query) = query {
        out.push('?');
        for (idx, pair) in query.split('&').enumerate() {
            if idx > 0 {
                out.push('&');
            }
            match pair.split_once('=') {
                Some((key, _)) if is_sensitive_query_param(&key.to_ascii_lowercase()) => {
                    out.push_str(key);
                    out.push_str("=***");
                }
                _ => out.push_str(pair),
            }
        }
    }
    out.push_str(fragment);
    out
}

fn redact_bearer(text: &str) -> String {
    rewrite(text, |text, i| {
        let lower = text[i..].to_ascii_lowercase();
        let rel = lower.find("bearer ")?;
        let start = i + rel;
        let value_start = start + "bearer ".len();
        if text[value_start..].starts_with('[') {
            return None; // already masked
        }
        let mut end = value_start;
        let bytes = text.as_bytes();
        while end < bytes.len()
            && !bytes[end].is_ascii_whitespace()
            && !matches!(bytes[end], b',' | b';' | b')' | b'"' | b'\'')
        {
            end += 1;
        }
        if end == value_start {
            return None;
        }
        Some((
            start,
            end,
            format!("{}[redacted]", &text[start..value_start]),
        ))
    })
}

fn redact_private_keys(text: &str) -> String {
    rewrite(text, |text, i| {
        let begin = i + text[i..].find("-----BEGIN")?;
        let end_line = begin + text[begin..].find("-----END")?;
        let after_end = end_line + "-----END".len();
        let closing = after_end + text[after_end..].find("-----")? + 5;
        Some((begin, closing, "[REDACTED PRIVATE KEY]".to_string()))
    })
}

fn redact_env_assignments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut start = 0;
    for (idx, ch) in text.char_indices() {
        if ch.is_whitespace() {
            out.push_str(&mask_assignment(&text[start..idx]));
            out.push(ch);
            start = idx + ch.len_utf8();
        }
    }
    out.push_str(&mask_assignment(&text[start..]));
    out
}

fn mask_assignment(token: &str) -> String {
    let Some((key, value)) = token.split_once('=') else {
        return token.to_string();
    };
    if key.is_empty()
        || value.is_empty()
        || !key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    {
        return token.to_string();
    }
    let upper = key.to_ascii_uppercase();
    if !SECRET_KEY_WORDS.iter().any(|word| upper.contains(word)) {
        return token.to_string();
    }
    format!("{key}={}", mask_token(value.trim_matches(['"', '\''])))
}
