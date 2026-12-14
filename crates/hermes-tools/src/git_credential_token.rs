//! First unambiguous GitHub token in a git credential-store file.
//!
//! PARITY: `skills/software-development/github/scripts/git-credential-token.py`
//! @ a6d60ed (65 LOC).
//!
//! DOCUMENTED DIVERGENCES:
//! - Upstream returns `""` for reject and prints the token; here reject is
//!   `None` and printing stays with the caller, so secrets never flow through
//!   `Display`/`Debug` and empty tokens are unrepresentable.
//! - Upstream exit codes map to `Option`: `None` means exit 1 (no token or
//!   unreadable file), `Some` means exit 0.
//! - URL parsing reimplements the `urlsplit` checks the script relies on
//!   (https scheme, `github.com` host, port None/443, reject a bad port)
//!   without a URL crate, so there is no new dependency.

use std::path::Path;

const TOKEN_PREFIXES: [&str; 6] = [
    "ghp_",
    "github_pat_",
    "gho_",
    "ghu_",
    "ghs_",
    "ghr_",
];

fn is_hex_digit(byte: u8) -> bool {
    byte.is_ascii_hexdigit()
}

fn has_invalid_escape(value: &str) -> bool {
    let bytes = value.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if i + 2 >= bytes.len()
                || !is_hex_digit(bytes[i + 1])
                || !is_hex_digit(bytes[i + 2])
            {
                return true;
            }
            i += 3;
        } else {
            i += 1;
        }
    }
    false
}

fn hex_val(byte: u8) -> u8 {
    match byte {
        b'0'..=b'9' => byte - b'0',
        b'a'..=b'f' => byte - b'a' + 10,
        b'A'..=b'F' => byte - b'A' + 10,
        _ => 0,
    }
}

// Upstream `unquote` (UTF-8 with replacement); invalid escapes never reach
// here because the caller rejects them first.
fn percent_decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            out.push(hex_val(bytes[i + 1]) << 4 | hex_val(bytes[i + 2]));
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn has_control_char(value: &str) -> bool {
    value.chars().any(|c| {
        let n = c as u32;
        n <= 0x1F || (0x7F..=0x9F).contains(&n)
    })
}

/// Decode one userinfo field; `None` on missing, bad escape, empty, or
/// control characters (mirrors upstream `_decode` returning `""`).
pub fn decode_value(value: Option<&str>) -> Option<String> {
    let raw = value?;
    if has_invalid_escape(raw) {
        return None;
    }
    let decoded = percent_decode(raw);
    if decoded.is_empty() || has_control_char(&decoded) {
        return None;
    }
    Some(decoded)
}

/// First unambiguous token in one credential line; `None` means skip it.
pub fn token_from_url(line: &str) -> Option<String> {
    if line.contains('\r') || line.contains('\n') {
        return None;
    }
    let scheme_end = line.find(':')?;
    if !line[..scheme_end].eq_ignore_ascii_case("https") {
        return None;
    }
    let after_scheme = &line[scheme_end + 1..];
    let authority = after_scheme.strip_prefix("//")?;
    let authority_end = authority
        .find(['/', '?', '#'])
        .unwrap_or(authority.len());
    let authority = &authority[..authority_end];
    let at = authority.rfind('@')?;
    let (userinfo, hostport) = (&authority[..at], &authority[at + 1..]);
    if hostport.is_empty() {
        return None;
    }
    let (host, port) = if let Some(colon) = hostport.rfind(':') {
        let (host, port_str) = (&hostport[..colon], &hostport[colon + 1..]);
        if port_str.is_empty() {
            (host, None)
        } else if !port_str.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        } else {
            let port: u32 = port_str.parse().ok()?;
            if port > 65535 {
                return None;
            }
            (host, Some(port))
        }
    } else {
        (hostport, None)
    };
    if !host.eq_ignore_ascii_case("github.com") {
        return None;
    }
    if port.is_some_and(|p| p != 443) {
        return None;
    }
    let (username_raw, password_raw) = match userinfo.find(':') {
        Some(colon) => (&userinfo[..colon], Some(&userinfo[colon + 1..])),
        None => (userinfo, None),
    };
    let username = decode_value(Some(username_raw))?;
    // Upstream `_decode` failure is `""` (falsy), which falls through to the
    // prefix check; `unwrap_or_default` keeps that shape exactly.
    let password = decode_value(password_raw).unwrap_or_default();
    if !password.is_empty() && password != "x-oauth-basic" {
        return Some(password);
    }
    if password == "x-oauth-basic" {
        return Some(username);
    }
    if TOKEN_PREFIXES.iter().any(|p| username.starts_with(p)) {
        Some(username)
    } else {
        None
    }
}

/// First token in credential-file bytes split on `\n`; skips non-UTF-8 lines.
pub fn first_token_in_bytes(data: &[u8]) -> Option<String> {
    data.split(|b| *b == b'\n')
        .filter_map(|chunk| std::str::from_utf8(chunk).ok())
        .filter_map(token_from_url)
        .next()
}

/// Read a credential file; `None` on I/O error or no token (caller exits 1).
pub fn first_token_in_file(path: &Path) -> Option<String> {
    first_token_in_bytes(&std::fs::read(path).ok()?)
}
