//! Private run-document diagnostics (`cron/scheduler_diagnostics.py` @ a6d60ed).
//!
//! PARITY: observable behavior of the two upstream helpers — chained error
//! rendering into a fenced markdown error block, and a redacted, bounded tail
//! of a cron worker's captured stderr.
//!
//! Divergences (documented per RULES §2): upstream redacts with
//! `agent.redact.redact_sensitive_text(force=True, redact_url_credentials=True)`.
//! The full credential-shape corpus lives in `hermes-logging`, which
//! `hermes-cron` cannot declare here (Cargo.toml frozen for this port); this
//! module applies the strict URL-credential pass the pinned test exercises.
//! Python traceback frames are not representable in Rust, so the chain is
//! rendered from `Error::source()` with the upstream headers and separators.

use std::error::Error;
use std::fs;
use std::path::Path;

/// `_WORKER_STDERR_TAIL_CHARS` @ scheduler_diagnostics.py:9.
pub const WORKER_STDERR_TAIL_CHARS: usize = 1500;

/// `_SENSITIVE_QUERY_PARAMS` subset used by the strict URL pass.
const SENSITIVE_QUERY_PARAMS: &[&str] = &[
    "access_token",
    "refresh_token",
    "id_token",
    "token",
    "api_key",
    "apikey",
    "client_secret",
    "password",
    "auth",
    "jwt",
    "session",
    "secret",
    "key",
    "code",
    "signature",
    "x-amz-signature",
];

fn is_sensitive_param(name: &str) -> bool {
    let canonical = name.replace('-', "_").to_ascii_lowercase();
    SENSITIVE_QUERY_PARAMS.contains(&canonical.as_str())
}

fn is_param_key_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'~' | b'+' | b'%' | b'-')
}

fn is_param_value_stop(b: u8) -> bool {
    matches!(b, b'#' | b'&' | b';' | b'\n' | b'\r' | b' ' | b'"' | b'\'' | b'<' | b'>')
}

/// Strict credential-named query params (`_redact_strict_url_credentials`).
fn redact_query_params(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < bytes.len() {
        if matches!(bytes[i], b'?' | b'&' | b';' | b'#') {
            out.push(bytes[i] as char);
            i += 1;
            let key_start = i;
            while i < bytes.len() && is_param_key_byte(bytes[i]) {
                i += 1;
            }
            if i > key_start && i < bytes.len() && bytes[i] == b'=' {
                let key = &text[key_start..i];
                out.push_str(key);
                out.push('=');
                i += 1;
                if is_sensitive_param(key) {
                    out.push_str("***");
                    while i < bytes.len() && !is_param_value_stop(bytes[i]) {
                        i += 1;
                    }
                }
                continue;
            }
            i = key_start;
            continue;
        }
        let ch = text[i..].chars().next().expect("char boundary");
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

/// Strict URL userinfo: `//user:pass@` -> `//user:***@`.
fn redact_userinfo(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
            out.push_str("//");
            i += 2;
            let start = i;
            while i < bytes.len()
                && !matches!(bytes[i], b'/' | b'?' | b'#' | b'@')
                && !bytes[i].is_ascii_whitespace()
            {
                i += 1;
            }
            if i < bytes.len() && bytes[i] == b'@' {
                match text[start..i].split_once(':') {
                    Some((user, _)) => {
                        out.push_str(user);
                        out.push_str(":***");
                    }
                    None => out.push_str("***"),
                }
                out.push('@');
                i += 1;
            } else {
                out.push_str(&text[start..i]);
            }
            continue;
        }
        let ch = text[i..].chars().next().expect("char boundary");
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn redact_diagnostics_text(text: &str) -> String {
    redact_userinfo(&redact_query_params(text))
}

/// `format_run_error` @ scheduler_diagnostics.py:12-17.
///
/// Retains chained causes without capturing locals or exposing URL
/// credentials. Rust has no Python traceback frames; the chain is rendered
/// in the same order and separators as `traceback.format_exception`.
pub fn format_run_error(error: &(dyn Error + 'static)) -> String {
    let mut chain: Vec<String> = Vec::new();
    let mut current: Option<&(dyn Error + 'static)> = Some(error);
    while let Some(cause) = current {
        chain.push(cause.to_string());
        current = cause.source();
    }
    chain.reverse();

    let mut traceback = String::new();
    for (index, message) in chain.iter().enumerate() {
        if index > 0 {
            traceback.push_str(
                "\nThe above exception was the direct cause of the following exception:\n\n",
            );
        }
        traceback.push_str("Traceback (most recent call last):\n");
        traceback.push_str(message);
        traceback.push('\n');
    }

    let redacted = redact_diagnostics_text(&traceback);
    format!("## Error\n\n```\n{redacted}\n```\n")
}

/// `external_worker_stderr_tail` @ scheduler_diagnostics.py:20-38.
///
/// Redacted tail of a restart-safe worker's captured stderr, as a message
/// suffix. Returns an empty string when nothing was captured. `utf-8-sig`
/// with replacement matches Python's `errors="replace"` decode.
pub fn external_worker_stderr_tail(path: &Path) -> String {
    let raw = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(_) => return String::new(),
    };
    let raw = raw.strip_prefix(&[0xEF, 0xBB, 0xBF][..]).unwrap_or(&raw);
    let text = String::from_utf8_lossy(raw).trim().to_string();
    if text.is_empty() {
        return String::new();
    }

    let count = text.chars().count();
    let tail = if count > WORKER_STDERR_TAIL_CHARS {
        format!(
            "…{}",
            text.chars()
                .skip(count - WORKER_STDERR_TAIL_CHARS)
                .collect::<String>()
        )
    } else {
        text
    };

    format!("; worker stderr: {}", redact_diagnostics_text(&tail))
}
