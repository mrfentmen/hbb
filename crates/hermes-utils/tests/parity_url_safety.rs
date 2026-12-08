//! Rust parity tests for `utils.url_safety` @ a6d60ed.
//!
//! // PARITY: tests/utils/test_url_safety.py @ a6d60ed
//! // PARITY: tests/utils/test_url_safety_authority.py @ a6d60ed
//! // PARITY: utils/url_safety.py @ a6d60ed
//!
//! Every test states its evidence tier in its name. DNS is injected in tests,
//! as upstream injects `socket.getaddrinfo`; production uses the real resolver.

use std::net::IpAddr;

use hermes_utils::url_safety::{
    is_always_blocked_ip, is_always_blocked_url_with, is_blocked_ip, is_safe_url_with,
    normalize_url_for_request, policy_from_inputs, redirect_target_from_response,
    resolved_http_connect_ips, SsrfConnectionBlocked, UrlPolicy, MAX_SSRF_CONNECT_IPS,
};

#[derive(Debug)]
struct Fixed(Vec<String>);

impl hermes_utils::url_safety::DnsResolver for Fixed {
    fn resolve(&self, _host: &str, _port: Option<u16>) -> Result<Vec<String>, std::io::Error> {
        Ok(self.0.clone())
    }
}

#[derive(Debug)]
struct DnsFailure;

impl hermes_utils::url_safety::DnsResolver for DnsFailure {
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

// TIER: unit — IRI to URI: IDNA host, percent-encoded non-ASCII path, existing escapes kept.
// PARITY: tests/utils/test_url_safety.py::TestNormalizeUrlForRequest @ a6d60ed
#[test]
fn unit_normalize_url_encodes_parts_without_collapsing_query_scheme() {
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

// TIER: mock — public verdict and unusable URLs (DNS injected).
// PARITY: tests/utils/test_url_safety.py::TestIsSafeUrl @ a6d60ed
#[test]
fn mock_is_safe_url_public_and_unusable() {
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

// TIER: mock — private/loopback/special-use answers are blocked.
// PARITY: tests/utils/test_url_safety.py::TestIsSafeUrl @ a6d60ed
#[test]
fn mock_private_and_loopback_targets_blocked() {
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

// TIER: mock — DNS failure fails closed without proxy; proxy delegates DNS, but the floor stays.
// PARITY: tests/utils/test_url_safety.py::TestProxyEnvironmentDnsDelegation @ a6d60ed
#[test]
fn mock_dns_failure_and_proxy_delegation() {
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

// TIER: mock — unparseable and scoped answers fail closed, not silently skipped.
// PARITY: tests/utils/test_url_safety.py::TestProxyEnvironmentDnsDelegation @ a6d60ed
#[test]
fn mock_scope_id_and_unparseable_answers_fail_closed() {
    assert!(!is_safe_url_with(
        "http://[fe80::1%eth0]/",
        &policy(),
        &resolves_to(&["fe80::1%eth0"])
    ));
    assert!(!is_safe_url_with(
        "http://example.invalid/",
        &policy(),
        &resolves_to(&["not-an-ip%garbage"])
    ));
}

// TIER: mock — parsed-authority divergence: other clients could dial a different host.
// PARITY: tests/utils/test_url_safety_authority.py @ a6d60ed
#[test]
fn mock_ambiguous_authority_refused() {
    let dns = resolves_to(&["1.1.1.1"]);
    let refused = [
        "http://127.0.0.1:8080\\@1.1.1.1",
        "http://127.0.0.1:8080\\\\@1.1.1.1",
        "http://127.0.0.1\\@1.1.1.1/",
        "http://1.1.1.1\\.127.0.0.1/",
        "http://\\127.0.0.1/",
        "http://%31%32%37.0.0.1/",
        "http://127.0.0.1:8080\t@1.1.1.1",
        "http://127.0.0.1:8080\n@1.1.1.1",
        "http://127.0.0.1:8080\r@1.1.1.1",
        "http://127.0.0.1:8080\u{0}@1.1.1.1",
        "http://exa\tmple.com/",
        "https://example.com/a\nb",
        "http://exa mple.com/",
        "http://1.1.1.1:99999/",
        "http://1.1.1.1:80x/",
        "http://127.0.0.1:8080%5C@1.1.1.1",
        "http://user:pass@1.1.1.1/",
        "http://1.1.1.1@1.1.1.1/",
        "https://@example.com/",
    ];
    for url in refused {
        assert!(
            !is_safe_url_with(url, &policy(), &dns),
            "must refuse: {url:?}"
        );
    }
}

// TIER: mock — legitimate URLs still pass after the authority ambiguity gate.
// PARITY: tests/utils/test_url_safety_authority.py @ a6d60ed
#[test]
fn mock_legitimate_authority_allowed() {
    let dns = resolves_to(&["1.1.1.1"]);
    for url in [
        "https://example.com/image.png",
        "https://example.com/a\\b?q=c\\d",
        "https://example.com/%5C@x",
        "https://example.com/p@q?x=@y#frag@z",
        "https://example.com/r?next=http://127.0.0.1\\@x",
        "https://example.com/path%20with%20spaces?q=a%40b",
        "https://example.com:8443/x",
        "http://[2606:4700:4700::1111]:8080/",
        "HTTPS://EXAMPLE.COM/",
        "  https://example.com/  ",
    ] {
        assert!(
            is_safe_url_with(url, &policy(), &dns),
            "must allow: {url:?}"
        );
    }
}

// TIER: mock — the narrower always-blocked floor: metadata only, not ordinary private URLs.
// PARITY: tests/utils/test_url_safety.py::TestIsAlwaysBlockedUrl @ a6d60ed
#[test]
fn mock_always_blocked_floor_is_metadata_only() {
    let public = resolves_to(&["1.1.1.1"]);
    for url in [
        "http://169.254.169.254\\@1.1.1.1/latest/meta-data/",
        "http:\\\\169.254.169.254\\latest",
        "http:///169.254.169.254/latest",
        "http://%31%36%39.254.169.254/",
        "http://169.254.169.254\t@1.1.1.1/",
    ] {
        assert!(is_always_blocked_url_with(url, &public), "{url:?}");
    }
    for url in [
        "https://user:pass@example.com/",
        "https://example.com/a\\b",
        "about:blank",
        "data:text/plain,line1\nline2",
    ] {
        assert!(!is_always_blocked_url_with(url, &public), "{url:?}");
    }
    assert!(is_always_blocked_url_with("http://169.254.42.1/", &public));
    assert!(is_always_blocked_url_with(
        "http://100.100.100.200/latest/meta-data/",
        &public
    ));
    assert!(!is_always_blocked_url_with(
        "http://127.0.0.1:8080/",
        &public
    ));
    assert!(!is_always_blocked_url_with("http://100.64.0.1/", &public));
    assert!(!is_always_blocked_url_with("not a url at all", &public));
    assert!(!is_always_blocked_url_with(
        "http://nonexistent.example.com/",
        &DnsFailure
    ));
    assert!(is_always_blocked_url_with(
        "http://metadata.google.internal/",
        &DnsFailure
    ));
    assert!(is_always_blocked_url_with(
        "http://attacker-controlled.example.com/",
        &resolves_to(&["::ffff:169.254.169.254%eth0"])
    ));
}

// TIER: mock — toggles cannot unblock the cloud metadata floor.
// PARITY: tests/utils/test_url_safety.py::TestAllowPrivateUrlsIntegration @ a6d60ed
#[test]
fn mock_toggle_allows_private_but_never_metadata() {
    let allowed = UrlPolicy {
        allow_private_urls: true,
        ..UrlPolicy::default()
    };
    for (answer, url) in [
        ("192.168.1.1", "http://router.local"),
        ("198.18.23.183", "https://nousresearch.com"),
    ] {
        assert!(is_safe_url_with(url, &allowed, &resolves_to(&[answer])));
    }
    for (answer, url) in [
        ("fd00:ec2::254", "http://[fd00:ec2::254]/latest/"),
        (
            "100.100.100.200",
            "http://100.100.100.200/latest/meta-data/",
        ),
        ("::ffff:0:a9fe:a9fe", "http://evil.example/"),
    ] {
        assert!(
            !is_safe_url_with(url, &allowed, &resolves_to(&[answer])),
            "{answer} for {url}"
        );
    }
    assert!(!is_safe_url_with(
        "http://metadata.google.internal/computeMetadata/v1/",
        &allowed,
        &DnsFailure
    ));
    assert!(!is_safe_url_with(
        "https://nonexistent.example.com",
        &allowed,
        &DnsFailure
    ));
    assert!(is_always_blocked_url_with(
        "http://169.254.169.254/",
        &resolves_to(&["1.1.1.1"])
    ));
}

// TIER: unit — benchmark space blocked; exact trusted host over https only.
// PARITY: tests/utils/test_url_safety.py::TestProxyEnvironmentDnsDelegation @ a6d60ed
#[test]
fn unit_trusted_private_host_exception_is_exact_and_https_only() {
    let dns = resolves_to(&["198.18.0.23"]);
    assert!(!is_safe_url_with(
        "https://example.com/file.jpg",
        &policy(),
        &dns
    ));
    assert!(is_safe_url_with(
        "https://multimedia.nt.qq.com.cn/download?id=123",
        &policy(),
        &dns
    ));
    assert!(!is_safe_url_with(
        "https://sub.multimedia.nt.qq.com.cn/download?id=123",
        &policy(),
        &dns
    ));
    assert!(!is_safe_url_with(
        "http://multimedia.nt.qq.com.cn/download?id=123",
        &policy(),
        &dns
    ));
}

// TIER: unit — IP class table, including IPv4-wrapped forms.
// PARITY: tests/utils/test_url_safety.py::TestIsBlockedIp @ a6d60ed
#[test]
fn unit_is_blocked_ip_table() {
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
        assert!(is_blocked_ip(ip(s)), "{s} must be blocked");
    }
    for s in [
        "100.0.0.1",
        "2606:4700::1",
        "2001:30::1",
        "2001:4860:4860::8888",
    ] {
        assert!(!is_blocked_ip(ip(s)), "{s} must be allowed");
    }
    for s in [
        "169.254.169.254",
        "::ffff:169.254.169.254",
        "::ffff:0:a9fe:a9fe",
        "fd00:ec2::254",
    ] {
        assert!(is_always_blocked_ip(ip(s)), "{s} must hit the floor");
    }
}

// TIER: mock — connect-time check validates every answer, past the candidate cap.
// PARITY: tests/utils/test_url_safety.py::TestSSRFGuardedHttpxClient @ a6d60ed
#[test]
fn mock_connect_ips_validate_beyond_candidate_cap() {
    let mut answers: Vec<String> = (1..=MAX_SSRF_CONNECT_IPS)
        .map(|i| format!("93.184.216.{i}"))
        .collect();
    answers.push("169.254.169.254".to_string());
    let result = resolved_http_connect_ips("example.com", 80, "http", &policy(), &Fixed(answers));
    match result {
        Err(SsrfConnectionBlocked(message)) => assert!(message.contains("metadata"), "{message}"),
        Ok(ips) => panic!("metadata answer must be rejected, got {ips:?}"),
    }
}

// TIER: unit — declared fake-ip block exempts only its own range.
// PARITY: tests/utils/test_url_safety.py::TestDeclaredFakeIpSentinelRanges @ a6d60ed
#[test]
fn unit_declared_fake_ip_range_is_narrow() {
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
        ),
        Ok(vec!["198.18.0.55".to_string()])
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
    assert!(!is_safe_url_with(
        "https://example.com/file.jpg",
        &policy(),
        &resolves_to(&["198.18.0.23"])
    ));
}

// TIER: unit — reserved classes cannot be declared as fake-ip exceptions.
// PARITY: tests/utils/test_url_safety.py::TestDeclaredFakeIpSentinelRanges @ a6d60ed
#[test]
fn unit_fake_ip_declaration_cannot_excuse_reserved_classes() {
    for (declared, answer) in [
        (["10.0.0.0/8", "198.18.0.0/15"].as_slice(), "10.0.0.5"),
        (["127.0.0.0/8", "198.18.0.0/15"].as_slice(), "127.0.0.1"),
        (["100.64.0.0/10", "198.18.0.0/15"].as_slice(), "100.64.0.1"),
        (["fc00::/7", "198.18.0.0/15"].as_slice(), "fd00::1"),
        (["0.0.0.0/0", "198.18.0.0/15"].as_slice(), "192.168.1.1"),
        (["::/0", "198.18.0.0/15"].as_slice(), "::1"),
    ] {
        let policy = UrlPolicy {
            fake_ip_ranges: declared.iter().map(|s| s.to_string()).collect(),
            ..UrlPolicy::default()
        };
        assert!(!is_safe_url_with(
            "https://example.com/",
            &policy,
            &resolves_to(&[answer])
        ));
        assert!(is_safe_url_with(
            "https://example.com/",
            &policy,
            &resolves_to(&["198.18.1.125"])
        ));
    }
}

// TIER: unit — policy precedence: managed pin > env (explicit false wins) > config > legacy.
// PARITY: utils/url_safety.py::_resolve_allow_private_urls / _managed_allow_private_urls @ a6d60ed
#[test]
fn unit_policy_precedence() {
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

// TIER: unit — redirect target comes from Location even when next_request is absent.
// PARITY: tests/utils/test_url_safety.py::TestRedirectTargetFromResponse @ a6d60ed
#[test]
fn unit_redirect_target_from_response() {
    assert_eq!(
        redirect_target_from_response(
            true,
            Some("http://169.254.169.254/latest/meta-data"),
            "https://public.example/image.png",
            None,
        ),
        Some("http://169.254.169.254/latest/meta-data".to_string())
    );
    assert_eq!(
        redirect_target_from_response(true, None, "", Some("http://10.0.0.1/meta")),
        Some("http://10.0.0.1/meta".to_string())
    );
    assert_eq!(
        redirect_target_from_response(false, Some("http://169.254.169.254/"), "", None),
        None
    );
}

// TIER: unit — the identifying User-Agent constant.
// PARITY: tests/utils/test_url_safety.py::TestDefaultUserAgent @ a6d60ed
#[test]
fn unit_default_user_agent_is_identifying() {
    assert_eq!(
        hermes_utils::url_safety::DEFAULT_USER_AGENT,
        "Mozilla/5.0 (compatible; HermesAgent/1.0)"
    );
}
