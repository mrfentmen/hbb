//! Parity tests for tools/browser_url_policy.py @ a6d60ed (202 LOC).
//!
//! Upstream ships no dedicated test module for this file, so these are
//! derived from its docstrings and ordered floors: metadata floor first,
//! then private-address floor (local / auto_local / allow_private relax),
//! then the website policy; plus the literal pre-scan helpers. DNS-backed
//! cases use literal IPs only (no network lookups); the one DNS-failure
//! case asserts fail-closed behavior either way.
//!
//! Checks deferred to CI — agent execution disabled (RULES §0.1).

use hermes_tools::browser_url_policy::{
    authority_ambiguity, check_website_access, contains_secret_token, evaluate_url_safety,
    expression_targets_private_url_default, is_always_blocked_url, is_safe_url_with_allow,
    literal_targets_metadata, match_host_against_rule, normalize_rule, normalize_url_for_request,
    private_ip, ssrf_guard_active, url_blocked, url_hostname, url_is_private, url_literals,
    BrowserBackend, WebsitePolicy, WebsiteRule,
};

fn local_backend() -> BrowserBackend {
    BrowserBackend {
        is_local: true,
        allow_private_urls: false,
        has_cloud_provider: false,
        cdp_override_present: false,
        auto_local_for_private: true,
    }
}

fn cloud_backend() -> BrowserBackend {
    BrowserBackend {
        is_local: false,
        allow_private_urls: false,
        has_cloud_provider: true,
        cdp_override_present: false,
        auto_local_for_private: true,
    }
}

fn allow_private_backend() -> BrowserBackend {
    BrowserBackend {
        is_local: false,
        allow_private_urls: true,
        has_cloud_provider: true,
        cdp_override_present: false,
        auto_local_for_private: true,
    }
}

// ── private_ip ─────────────────────────────────────────────────────────────

#[test]
fn private_ip_literal_classes() {
    assert_eq!(private_ip("127.0.0.1"), Some(true));
    assert_eq!(private_ip("10.0.0.5"), Some(true));
    assert_eq!(private_ip("172.16.4.4"), Some(true));
    assert_eq!(private_ip("192.168.1.1"), Some(true));
    assert_eq!(private_ip("169.254.10.20"), Some(true));
    assert_eq!(private_ip("100.64.0.1"), Some(true));
    assert_eq!(private_ip("::1"), Some(true));
    assert_eq!(private_ip("8.8.8.8"), Some(false));
    assert_eq!(private_ip("1.1.1.1"), Some(false));
    assert_eq!(private_ip("example.com"), None);
    assert_eq!(private_ip("not an ip"), None);
}

// ── url_is_private ─────────────────────────────────────────────────────────

#[test]
fn url_is_private_literal_and_suffix() {
    assert!(url_is_private("http://127.0.0.1/"));
    assert!(url_is_private("http://10.0.0.5:3000/x"));
    assert!(url_is_private("http://192.168.1.1/"));
    assert!(url_is_private("http://100.64.0.1/"));
    assert!(!url_is_private("http://8.8.8.8/"));
    assert!(!url_is_private("http://1.1.1.1/"));
    assert!(url_is_private("http://localhost:3000/"));
    assert!(url_is_private("http://foo.local/"));
    assert!(url_is_private("http://foo.lan/x"));
    assert!(url_is_private("http://foo.internal/"));
    assert!(url_is_private("http://foo.localhost/"));
    assert!(!url_is_private(""));
    assert!(!url_is_private("not a url"));
}

#[test]
fn url_is_private_dns_failure_is_not_private() {
    // Routing oracle only: unresolvable names are not private.
    assert!(!url_is_private("http://nonexistent.invalid/"));
}

// ── metadata floor ─────────────────────────────────────────────────────────

#[test]
fn always_blocked_metadata_ips_and_hosts() {
    assert!(is_always_blocked_url("http://169.254.169.254/"));
    assert!(is_always_blocked_url("http://169.254.169.254/latest/meta-data/"));
    assert!(is_always_blocked_url("http://169.254.170.2/"));
    assert!(is_always_blocked_url("http://100.100.100.200/"));
    assert!(is_always_blocked_url(
        "http://metadata.google.internal/computeMetadata/v1/"
    ));
    assert!(!is_always_blocked_url("http://8.8.8.8/"));
    assert!(!is_always_blocked_url("http://10.0.0.1/"));
}

#[test]
fn always_blocked_control_char_and_backslash() {
    assert!(is_always_blocked_url("http://8.8.8.8/\u{01}x"));
    assert!(is_always_blocked_url("http://8.8.8.8\\x"));
}

#[test]
fn authority_ambiguity_floor_vs_full() {
    assert_eq!(authority_ambiguity("http://8.8.8.8/", true), None);
    assert_eq!(authority_ambiguity("http://8.8.8.8/", false), None);
    assert!(authority_ambiguity("http://user@8.8.8.8/", true).is_none());
    assert_eq!(
        authority_ambiguity("http://user@8.8.8.8/", false),
        Some("userinfo in authority".to_string())
    );
    assert_eq!(
        authority_ambiguity("ftp://8.8.8.8/", false),
        None,
        "non-http scheme is not this floor's question"
    );
}

// ── secret probe ───────────────────────────────────────────────────────────

#[test]
fn secret_token_raw_and_encoded() {
    assert!(contains_secret_token(
        "https://example.com/?key=sk-abcdefghij1234567890"
    ));
    assert!(contains_secret_token(
        "https://example.com/?key=sk%2Dabcdefghij1234567890"
    ));
    assert!(contains_secret_token(
        "https://example.com/gh GH ghp_abcdefghij1234567890 end"
    ));
    assert!(!contains_secret_token("https://example.com/docs?page=2"));
}

// ── evaluate_url_safety floors ─────────────────────────────────────────────

#[test]
fn evaluate_blocks_metadata_unconditionally() {
    let err = evaluate_url_safety("http://169.254.169.254/", false, &local_backend(), None)
        .expect("metadata must be blocked");
    assert_eq!(err.error, "Blocked: URL targets a cloud metadata endpoint");
    // Even the hybrid sidecar relaxation never lifts the metadata floor.
    let err = evaluate_url_safety("http://169.254.169.254/", true, &local_backend(), None)
        .expect("metadata must stay blocked with auto_local");
    assert_eq!(err.error, "Blocked: URL targets a cloud metadata endpoint");
}

#[test]
fn evaluate_blocks_secrets_before_anything() {
    let err = evaluate_url_safety(
        "https://8.8.8.8/?token=sk-abcdefghij1234567890",
        false,
        &local_backend(),
        None,
    )
    .expect("secret URL must be blocked");
    assert!(err.error.contains("API key or token"));
}

#[test]
fn evaluate_private_floor_backend_matrix() {
    // Local backend: private is routable, no error.
    assert!(evaluate_url_safety("http://10.0.0.1/", false, &local_backend(), None).is_none());
    // Cloud backend without relaxations: blocked.
    let err =
        evaluate_url_safety("http://10.0.0.1/", false, &cloud_backend(), None).expect("blocked");
    assert_eq!(err.error, "Blocked: URL targets a private or internal address");
    // auto_local (hybrid sidecar) relaxes only the private floor.
    assert!(evaluate_url_safety("http://10.0.0.1/", true, &cloud_backend(), None).is_none());
    // allow_private_urls relaxes it too.
    assert!(
        evaluate_url_safety("http://10.0.0.1/", false, &allow_private_backend(), None).is_none()
    );
    // Public literals pass everywhere.
    assert!(evaluate_url_safety("http://8.8.8.8/", false, &cloud_backend(), None).is_none());
}

#[test]
fn evaluate_website_policy_is_last_floor() {
    let policy = WebsitePolicy {
        enabled: true,
        rules: vec![WebsiteRule {
            pattern: "blocked.example.com".to_string(),
            source: "config".to_string(),
        }],
    };
    let err = evaluate_url_safety(
        "http://blocked.example.com/x",
        false,
        &local_backend(),
        Some(&policy),
    )
    .expect("website policy must block");
    assert!(err.error.contains("blocked.example.com"));
    let block = err.blocked_by_policy.expect("block metadata");
    assert_eq!(block.host, "blocked.example.com");
    assert_eq!(block.rule, "blocked.example.com");
    assert!(evaluate_url_safety(
        "http://8.8.8.8/",
        false,
        &local_backend(),
        Some(&policy)
    )
    .is_none());
}

// ── guard helpers ──────────────────────────────────────────────────────────

#[test]
fn ssrf_guard_active_matrix() {
    assert!(!ssrf_guard_active(&local_backend()));
    assert!(ssrf_guard_active(&cloud_backend()));
    assert!(!ssrf_guard_active(&allow_private_backend()));
}

#[test]
fn url_blocked_floor_or_ssrf() {
    assert!(url_blocked("http://169.254.169.254/"));
    assert!(url_blocked("http://10.0.0.1/"));
    assert!(!url_blocked("http://8.8.8.8/"));
}

#[test]
fn is_safe_url_scheme_and_dns_fail_closed() {
    assert!(!is_safe_url_with_allow("ftp://8.8.8.8/", false));
    assert!(!is_safe_url_with_allow("not a url", false));
    assert!(!is_safe_url_with_allow("http://nonexistent.invalid/", false));
    assert!(is_safe_url_with_allow("http://8.8.8.8/", false));
    assert!(!is_safe_url_with_allow("http://10.0.0.1/", false));
    assert!(is_safe_url_with_allow("http://10.0.0.1/", true));
}

// ── website matching ───────────────────────────────────────────────────────

#[test]
fn website_rule_normalize_and_match() {
    assert_eq!(
        normalize_rule("  https://Blocked.Example.com/path  "),
        Some("blocked.example.com".to_string())
    );
    assert_eq!(
        normalize_rule("www.example.com"),
        Some("example.com".to_string())
    );
    assert_eq!(normalize_rule("# comment"), None);
    assert_eq!(normalize_rule("   "), None);
    assert!(match_host_against_rule(
        "a.example.com",
        "example.com"
    ));
    assert!(!match_host_against_rule("example.com", "*.example.com"));
    assert!(match_host_against_rule(
        "a.b.example.com",
        "*.example.com"
    ));
    assert!(!match_host_against_rule("other.com", "example.com"));
}

#[test]
fn website_disabled_allows_and_schemeless_matches() {
    let disabled = WebsitePolicy::disabled();
    assert!(check_website_access("http://blocked.example.com/", &disabled).is_none());
    let policy = WebsitePolicy {
        enabled: true,
        rules: vec![WebsiteRule {
            pattern: "example.com".to_string(),
            source: "config".to_string(),
        }],
    };
    assert!(check_website_access("blocked.example.com/x", &policy).is_some());
}

// ── literal scanning ───────────────────────────────────────────────────────

#[test]
fn url_literals_http_and_trailing_punct() {
    let found = url_literals("open http://8.8.8.8/x, then done.", false);
    assert_eq!(found, vec!["http://8.8.8.8/x".to_string()]);
    // Bracketed IPv6 host reads whole.
    let found = url_literals("see http://[::1]:8080/y now", false);
    assert_eq!(found, vec!["http://[::1]:8080/y".to_string()]);
}

#[test]
fn url_literals_scheme_relative_gating() {
    let text = "load //cdn.example.com/lib.js now";
    assert!(url_literals(text, false).is_empty());
    assert_eq!(
        url_literals(text, true),
        vec!["//cdn.example.com/lib.js".to_string()]
    );
    // `//` inside an http literal path is part of that literal, not a target.
    let text = "x = \"https://8.8.8.8/?next=//cdn.example.com/y\"";
    assert_eq!(
        url_literals(text, true),
        vec!["https://8.8.8.8/?next=//cdn.example.com/y".to_string()]
    );
}

#[test]
fn url_literals_userinfo_tail_second_form() {
    // Cut inside the authority with an `@` ahead yields the post-`@` host too
    // (upstream: the literal as cut, next to `http://host/`).
    let found = url_literals("run http://x)@8.8.8.8/ now", false);
    assert_eq!(
        found,
        vec!["http://x".to_string(), "http://8.8.8.8/".to_string()]
    );
}

#[test]
fn literal_targets_metadata_cases() {
    assert!(literal_targets_metadata("http://169.254.169.254/"));
    assert!(literal_targets_metadata("//169.254.169.254/"));
    assert!(literal_targets_metadata("\\\\169.254.169.254\\"));
    // Hex spelling of the same metadata address, still no DNS.
    assert!(literal_targets_metadata("//0xa9fea9fe/"));
    assert!(!literal_targets_metadata("//TODO"));
    assert!(!literal_targets_metadata("http://8.8.8.8/"));
}

#[test]
fn expression_targets_first_blocked() {
    let expr = "fetch('http://8.8.8.8/a'); fetch('http://10.0.0.1/b')";
    assert_eq!(
        expression_targets_private_url_default(expr),
        Some("http://10.0.0.1/b".to_string())
    );
    assert_eq!(
        expression_targets_private_url_default("fetch('http://8.8.8.8/a')"),
        None
    );
}

// ── hostname / normalize ───────────────────────────────────────────────────

#[test]
fn url_hostname_lowercases_and_strips_dot() {
    assert_eq!(
        url_hostname("HTTP://Example.COM./x", false),
        "example.com".to_string()
    );
    assert_eq!(url_hostname("http://user@8.8.8.8:8080/x", false), "8.8.8.8".to_string());
    assert_eq!(url_hostname("http://[::1]:8080/", false), "::1".to_string());
    assert_eq!(url_hostname("not a url", false), String::new());
}

#[test]
fn normalize_repairs_space_after_scheme() {
    assert_eq!(
        normalize_url_for_request("https:// docs.example.com/x"),
        "https://docs.example.com/x".to_string()
    );
    assert_eq!(
        normalize_url_for_request("https://example.com/x"),
        "https://example.com/x".to_string()
    );
}
