//! Small helpers for composing URLs from configured network hosts.
//!
//! PARITY: hermes_cli/url_utils.py @ a6d60ed (`format_url_host`).

/// Return `host` in HTTP URL-authority form.
///
/// IPv6 literals require brackets when a port follows; already-bracketed
/// values are preserved so callers can pass either representation. Zone
/// identifiers are percent-escaped exactly once.
pub fn format_url_host(host: &str) -> String {
    let host = host.trim();
    if host.starts_with('[') && host.ends_with(']') {
        let inner = &host[1..host.len() - 1];
        if inner.contains(':') {
            return format!("[{}]", inner.replace('%', "%25"));
        }
        return host.to_string();
    }
    if host.contains(':') {
        return format!("[{}]", host.replace('%', "%25"));
    }
    host.to_string()
}
