//! Parity oracles for `tools/url_safety.py` @ a6d60ed (shim to
//! `utils/url_safety.py`). Real verdicts live in `hermes_utils::url_safety`;
//! this suite pins the `hermes_tools::url_safety` facade forwards them
//! unchanged. DNS is injected, as upstream patches `socket.getaddrinfo`.

use std::net::IpAddr;

use hermes_tools::url_safety::{
    DnsResolver, MAX_SSRF_CONNECT_IPS, UrlPolicy, is_always_blocked_ip,
    is_always_blocked_url_with, is_blocked_ip, is_safe_url_with, normalize_url_for_request,
    policy_from_inputs, redirect_target_from_response, resolved_http_connect_ips,
    DEFAULT_USER_AGENT,
};

#[derive(Debug)]
struct Fixed(Vec<String>);

impl DnsResolver for Fixed {
    fn resolve(&self, _host: &str, _port: Option<u16>) -> Result<Vec<String>, std::io::Error> {
        Ok(self.0.clone())
    }
}

#[derive(Debug)]
struct DnsFailure;

impl DnsResolver for DnsFailure {
    fn resolve(&self, _host: &str, _port: Option<u16>) -> Result<Vec<String>, std::io::Error> {
        Err(std::io::Error::other("DNS failure"))
    }
}

fn resolves_to(ips: &[&str]) -> Fixed {
    Fixed(ips.iter().map(|s| s.to_string()).collect())
}

fn policy() -> UrlPolicy {
    UrlPolicy::default()
}

fn ip(s: &str) -> IpAddr {
    s.parse().expect("valid IP")
}

// PARITY: tests/utils/test_url_safety.py::TestNormalizeUrlForRequest @ a6d60ed
#[test]
fn normalize_encodes_iri_without_collapsing_query_scheme() {
    assert_eq!(
        normalize_url_for_request("https://wttr.in/Köln"),
        "https://wttr.in/K%C3%B6ln"
    );
    assert_eq!(
        normalize_url_for_request("https://wttr.in/K%C3%B6ln"),
        "https://wttr.in/K%C3%B6ln"
    );
    assert_eq!(
        normalize_url_for_request("https://münich.example/Köln"),
        "https://xn--mnich-kva.example/K%C3%B6ln"
    );
    assert_eq!(
        normalize_url_for_request("https://example.com/r?next=https:// evil.example"),
        "https://example.com/r?next=https://%20evil.example"
    );
}

// PARITY: tests/utils/test_url_safety.py::TestIsSafeUrl (public + unusable) @ a6d60ed
#[test]
fn public_url_allowed_and_unusable_urls_blocked() {
    let dns = resolves_to(&["93.184.216.34"]);
    assert!(is_safe_url_with(
        "https://example.com/image.png",
        &policy(),
        &dns
    ));
    for url in [
        "ftp://example.com/file.txt",
        "example.com/path",
        "http://",
        "",
    ] {
        assert!(!is_safe_url_with(url, &policy(), &dns), "{url}");
    }
}

// PARITY: tests/utils/test_url_safety.py::TestIsSafeUrl private/loopback @ a6d60ed
#[test]
fn private_and_loopback_targets_blocked() {
    for (answer, url) in [
        ("127.0.0.1", "http://localhost:8080/secret"),
        ("10.0.0.1", "http://internal-service.local/api"),
        ("::1", "http://[::1]:8080/"),
        ("fec0::1", "http://site-local.example/"),
    ] {
        assert!(
            !is_safe_url_with(url, &policy(), &resolves_to(&[answer])),
            "{answer} for {url}"
        );
    }
}

// PARITY: tests/utils/test_url_safety.py::TestIsBlockedIp @ a6d60ed
#[test]
fn blocked_and_allowed_ip_classes() {
    for s in [
        "169.254.169.254",
        "0.0.0.0",
        "224.0.0.1",
        "100.64.0.1",
        "198.18.0.23",
        "fd12::1",
        "100::1",
        "2001:2::1",
        "2001:20::1",
        "fec0::1",
        "::ffff:169.254.169.254",
    ] {
        assert!(is_blocked_ip(ip(s)), "{s}");
    }
    for s in [
        "100.0.0.1",
        "2606:4700::1",
        "2001:30::1",
        "2001:4860:4860::8888",
    ] {
        assert!(!is_blocked_ip(ip(s)), "{s}");
    }
}

// PARITY: tests/utils/test_url_safety_authority.py ambiguous authority @ a6d60ed
#[test]
fn ambiguous_authority_refused_and_legitimate_allowed() {
    let dns = resolves_to(&["1.1.1.1"]);
    for url in [
        "http://127.0.0.1:8080\\@1.1.1.1",
        "http://\\127.0.0.1/",
        "http://%31%32%37.0.0.1/",
        "http://user:pass@1.1.1.1/",
        "http://1.1.1.1:99999/",
        "http://exa mple.com/",
    ] {
        assert!(!is_safe_url_with(url, &policy(), &dns), "{url}");
    }
    for url in [
        "https://example.com/image.png",
        "https://example.com/a\\b",
        "https://example.com:8443/x",
        "HTTPS://EXAMPLE.COM/",
    ] {
        assert!(is_safe_url_with(url, &policy(), &dns), "{url}");
    }
}

// PARITY: tests/utils/test_url_safety.py::TestProxyEnvironmentDnsDelegation @ a6d60ed
#[test]
fn dns_failure_closed_without_proxy_and_delegated_with_proxy() {
    assert!(!is_safe_url_with(
        "https://nonexistent.example.com",
        &policy(),
        &DnsFailure
    ));
    let proxied = UrlPolicy {
        proxy_configured: true,
        ..UrlPolicy::default()
    };
    assert!(is_safe_url_with(
        "https://api.openai.com/v1/models",
        &proxied,
        &DnsFailure
    ));
    assert!(!is_safe_url_with(
        "http://metadata.google.internal/computeMetadata/v1/",
        &proxied,
        &DnsFailure
    ));
    assert!(!is_safe_url_with(
        "http://169.254.169.254/latest/meta-data/",
        &proxied,
        &DnsFailure
    ));
}

// PARITY: tests/utils/test_url_safety.py::TestIsAlwaysBlockedUrl floor @ a6d60ed
#[test]
fn always_blocked_floor_is_narrower_than_full_check() {
    let public = resolves_to(&["93.184.216.34"]);
    assert!(is_always_blocked_url_with(
        "http://169.254.42.1/",
        &public
    ));
    assert!(is_always_blocked_url_with(
        "http://100.100.100.200/latest/meta-data/",
        &public
    ));
    assert!(!is_always_blocked_url_with(
        "https://example.com/path",
        &public
    ));
    assert!(!is_always_blocked_url_with(
        "http://127.0.0.1:8080/",
        &public
    ));
    assert!(!is_always_blocked_url_with(
        "http://100.64.0.1/",
        &public
    ));
    assert!(!is_always_blocked_url_with(
        "http://nonexistent.example.com/",
        &DnsFailure
    ));
    assert!(!is_always_blocked_url_with("not a url at all", &public));
}

// PARITY: tests/utils/test_url_safety.py::TestAllowPrivateUrlsIntegration metadata @ a6d60ed
#[test]
fn metadata_floor_ignores_allow_private_toggle() {
    let open = UrlPolicy {
        allow_private_urls: true,
        ..UrlPolicy::default()
    };
    assert!(!is_safe_url_with(
        "http://169.254.169.254/",
        &open,
        &resolves_to(&["169.254.169.254"])
    ));
    assert!(is_always_blocked_url_with(
        "http://169.254.169.254/",
        &resolves_to(&["169.254.169.254"])
    ));
    assert!(is_safe_url_with(
        "http://router.local",
        &open,
        &resolves_to(&["192.168.1.1"])
    ));
}

// PARITY: tests/utils/test_url_safety.py::TestDeclaredFakeIpSentinelRanges @ a6d60ed
#[test]
fn declared_fake_ip_range_is_narrow() {
    let declared = UrlPolicy {
        fake_ip_ranges: vec!["198.18.0.0/15".to_string()],
        ..UrlPolicy::default()
    };
    assert!(is_safe_url_with(
        "https://example.com/",
        &declared,
        &resolves_to(&["198.18.1.125"])
    ));
    assert_eq!(
        resolved_http_connect_ips(
            "example.com",
            443,
            "https",
            &declared,
            &resolves_to(&["198.18.0.55"])
        )
        .expect("declared sentinel dialable"),
        vec!["198.18.0.55".to_string()]
    );
    assert!(!is_safe_url_with(
        "https://example.com/",
        &declared,
        &resolves_to(&["192.168.99.99"])
    ));
    assert!(!is_safe_url_with(
        "http://example.com/",
        &declared,
        &resolves_to(&["169.254.169.254"])
    ));
}

// PARITY: tests/utils/test_url_safety.py connect-time cap validation @ a6d60ed
#[test]
fn connect_time_validates_every_answer_and_caps_dialable() {
    let mut answers: Vec<String> = (1..=MAX_SSRF_CONNECT_IPS + 1)
        .map(|i| format!("93.184.216.{i}"))
        .collect();
    answers[0] = "93.184.216.1".to_string();
    let leaked: Vec<&str> = answers.iter().map(String::as_str).collect();
    let ok = resolved_http_connect_ips(
        "example.com",
        80,
        "http",
        &policy(),
        &resolves_to(&leaked),
    )
    .expect("public answers dialable");
    assert_eq!(ok.len(), MAX_SSRF_CONNECT_IPS);
    let mut poisoned = answers.clone();
    poisoned.push("169.254.169.254".to_string());
    let leaked: Vec<&str> = poisoned.iter().map(String::as_str).collect();
    let err = resolved_http_connect_ips(
        "example.com",
        80,
        "http",
        &policy(),
        &resolves_to(&leaked),
    )
    .expect_err("metadata past the cap still blocks");
    assert!(err.to_string().contains("metadata"), "{err}");
}

// PARITY: tests/utils/test_url_safety.py::TestRedirectTargetFromResponse @ a6d60ed
#[test]
fn redirect_target_prefers_location_then_next_request() {
    assert_eq!(
        redirect_target_from_response(
            true,
            Some("http://169.254.169.254/latest/meta-data"),
            "https://public.example/image.png",
            None
        ),
        Some("http://169.254.169.254/latest/meta-data".to_string())
    );
    assert_eq!(
        redirect_target_from_response(true, None, "https://public.example/", Some("http://10.0.0.1/meta")),
        Some("http://10.0.0.1/meta".to_string())
    );
    assert_eq!(
        redirect_target_from_response(false, Some("http://10.0.0.1/"), "https://public.example/", None),
        None
    );
}

// PARITY: utils/url_safety.py::_resolve_allow_private_urls precedence @ a6d60ed
#[test]
fn policy_precedence_managed_then_env_then_profile() {
    assert!(!policy_from_inputs(None, None, None, None, &[], false).allow_private_urls);
    assert!(policy_from_inputs(None, Some("true"), None, None, &[], false).allow_private_urls);
    assert!(
        !policy_from_inputs(None, Some("false"), Some("true"), None, &[], false).allow_private_urls
    );
    assert!(!policy_from_inputs(None, None, Some("false"), None, &[], false).allow_private_urls);
    assert!(policy_from_inputs(None, None, None, Some("yes"), &[], false).allow_private_urls);
    assert!(
        !policy_from_inputs(Some("false"), Some("true"), None, None, &[], false).allow_private_urls
    );
    assert!(
        policy_from_inputs(Some("true"), Some("false"), None, None, &[], false).allow_private_urls
    );
}

// PARITY: upstream DEFAULT_USER_AGENT identity + metadata IP set @ a6d60ed
#[test]
fn user_agent_identity_and_metadata_ip_set() {
    assert_eq!(
        DEFAULT_USER_AGENT,
        "Mozilla/5.0 (compatible; HermesAgent/1.0)"
    );
    for s in [
        "169.254.169.254",
        "169.254.170.2",
        "169.254.169.253",
        "100.100.100.200",
        "::ffff:169.254.169.254",
        "fd00:ec2::254",
    ] {
        assert!(is_always_blocked_ip(ip(s)), "{s}");
    }
}
