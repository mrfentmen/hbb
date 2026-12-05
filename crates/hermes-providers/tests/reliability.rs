//! Reliability tests (LA3, tasks 19-23): the retry schedule as a
//! pure function, the production retry driver over scripted
//! outcomes, the proxy resolver's order, and client construction
//! (proxy, custom CA). No live network: the driver tests use tiny
//! real delays, and client tests only build clients.

use std::cell::Cell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use hermes_providers::contract::{parse_retry_after, ProviderError};
use hermes_providers::retry::{run_with_retry, RetryPolicy};
use hermes_providers::transport::{build_client, proxy_url_from_env};

fn rate_limit(retry_after: Option<Duration>) -> ProviderError {
    ProviderError::RateLimit {
        provider: "alpha".into(),
        retry_after,
    }
}

fn transport_error() -> ProviderError {
    ProviderError::Transport {
        provider: "alpha".into(),
        message: "HTTP 503".into(),
    }
}

fn policy() -> RetryPolicy {
    RetryPolicy {
        max_attempts: 3,
        base_delay: Duration::from_millis(500),
        max_delay: Duration::from_secs(30),
        max_total_wait: Duration::from_secs(90),
    }
}

#[test]
fn only_transient_errors_are_transient() {
    assert!(rate_limit(None).is_transient());
    assert!(transport_error().is_transient());
    assert!(!ProviderError::Auth {
        provider: "alpha".into()
    }
    .is_transient());
    assert!(!ProviderError::Payment {
        provider: "alpha".into()
    }
    .is_transient());
    assert!(!ProviderError::Context {
        provider: "alpha".into(),
        message: "context length exceeded".into()
    }
    .is_transient());
    assert!(!ProviderError::Model {
        provider: "alpha".into(),
        model: "model-1".into()
    }
    .is_transient());
}

#[test]
fn retry_after_parses_delta_seconds_only() {
    assert_eq!(parse_retry_after("5"), Some(Duration::from_secs(5)));
    assert_eq!(parse_retry_after(" 12 "), Some(Duration::from_secs(12)));
    assert_eq!(parse_retry_after("0"), Some(Duration::ZERO));
    assert_eq!(parse_retry_after("Wed, 21 Oct 2015 07:28:00 GMT"), None);
    assert_eq!(parse_retry_after(""), None);
    assert_eq!(parse_retry_after("-3"), None);
}

#[test]
fn delay_doubles_with_jitter_between_half_and_full() {
    let policy = policy();
    let error = transport_error();
    assert_eq!(
        policy.delay(1, &error, 0.0),
        Some(Duration::from_millis(250))
    );
    assert_eq!(
        policy.delay(1, &error, 1.0),
        Some(Duration::from_millis(500))
    );
    assert_eq!(policy.delay(2, &error, 1.0), Some(Duration::from_secs(1)));
}

#[test]
fn delay_is_capped_and_stops_at_the_attempt_bound() {
    let mut capped = policy();
    capped.max_attempts = 20;
    let error = transport_error();
    assert_eq!(capped.delay(10, &error, 1.0), Some(Duration::from_secs(30)));
    assert_eq!(capped.delay(20, &error, 1.0), None);
    assert_eq!(policy().delay(3, &error, 1.0), None);
}

#[test]
fn delay_honors_retry_after_as_a_floor() {
    let policy = policy();
    // The provider's delay wins over the computed backoff.
    assert_eq!(
        policy.delay(1, &rate_limit(Some(Duration::from_secs(5))), 1.0),
        Some(Duration::from_secs(5))
    );
    // A zero Retry-After still waits the backoff: no tight loop.
    assert_eq!(
        policy.delay(1, &rate_limit(Some(Duration::ZERO)), 1.0),
        Some(Duration::from_millis(500))
    );
}

#[test]
fn rate_limit_sequence_succeeds_without_a_tight_loop() {
    let policy = RetryPolicy {
        max_attempts: 3,
        base_delay: Duration::from_millis(10),
        max_delay: Duration::from_secs(1),
        max_total_wait: Duration::from_secs(30),
    };
    let attempts = Cell::new(0);
    let started = Instant::now();
    let result = run_with_retry(&policy, || {
        attempts.set(attempts.get() + 1);
        if attempts.get() < 3 {
            Err(rate_limit(Some(Duration::from_millis(30))))
        } else {
            Ok("done")
        }
    });
    assert_eq!(result, Ok("done"));
    assert_eq!(attempts.get(), 3);
    // Two waits of at least the provider's 30 ms: the loop waited,
    // it did not spin.
    assert!(started.elapsed() >= Duration::from_millis(50));
}

#[test]
fn auth_failure_is_not_retried() {
    let attempts = Cell::new(0);
    let result: Result<(), ProviderError> = run_with_retry(&policy(), || {
        attempts.set(attempts.get() + 1);
        Err(ProviderError::Auth {
            provider: "alpha".into(),
        })
    });
    assert_eq!(
        result.err(),
        Some(ProviderError::Auth {
            provider: "alpha".into()
        })
    );
    assert_eq!(attempts.get(), 1);
}

#[test]
fn retry_exhaustion_returns_the_last_error() {
    let policy = RetryPolicy {
        max_attempts: 3,
        base_delay: Duration::from_millis(1),
        max_delay: Duration::from_millis(2),
        max_total_wait: Duration::from_secs(30),
    };
    let attempts = Cell::new(0);
    let result: Result<(), ProviderError> = run_with_retry(&policy, || {
        attempts.set(attempts.get() + 1);
        Err(rate_limit(None))
    });
    assert_eq!(result.err(), Some(rate_limit(None)));
    assert_eq!(attempts.get(), 3);
}

#[test]
fn total_wait_bound_stops_before_a_long_retry_after() {
    let policy = RetryPolicy {
        max_attempts: 3,
        base_delay: Duration::from_millis(1),
        max_delay: Duration::from_secs(30),
        max_total_wait: Duration::from_millis(50),
    };
    let attempts = Cell::new(0);
    let started = Instant::now();
    let result: Result<(), ProviderError> = run_with_retry(&policy, || {
        attempts.set(attempts.get() + 1);
        Err(rate_limit(Some(Duration::from_secs(60))))
    });
    assert_eq!(
        result.err(),
        Some(rate_limit(Some(Duration::from_secs(60))))
    );
    assert_eq!(attempts.get(), 1);
    assert!(started.elapsed() < Duration::from_secs(5));
}

fn env_getter(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
    let map: HashMap<String, String> = pairs
        .iter()
        .map(|(key, value)| (key.to_string(), value.to_string()))
        .collect();
    move |name| map.get(name).cloned()
}

#[test]
fn proxy_resolution_order_and_empty_skip() {
    assert_eq!(
        proxy_url_from_env(env_getter(&[
            ("HTTPS_PROXY", "http://proxy-a:3128"),
            ("HTTP_PROXY", "http://proxy-b:3128"),
        ])),
        Some("http://proxy-a:3128".to_string())
    );
    assert_eq!(
        proxy_url_from_env(env_getter(&[
            ("HTTPS_PROXY", "  "),
            ("http_proxy", "http://proxy-c:3128"),
        ])),
        Some("http://proxy-c:3128".to_string())
    );
    assert_eq!(proxy_url_from_env(env_getter(&[])), None);
}

fn fixture_ca() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/test-ca.pem")
}

#[test]
fn client_builds_with_a_custom_ca_bundle() {
    assert!(build_client("alpha", None, Some(&fixture_ca())).is_ok());
    // A bundle holding the same certificate twice still builds:
    // every block in the file is added.
    let doubled = format!(
        "{}{}",
        std::fs::read_to_string(fixture_ca()).unwrap(),
        std::fs::read_to_string(fixture_ca()).unwrap()
    );
    let file = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(file.path(), doubled).unwrap();
    assert!(build_client("alpha", None, Some(file.path())).is_ok());
}

#[test]
fn client_rejects_a_missing_or_invalid_ca_bundle() {
    let missing = build_client("alpha", None, Some(Path::new("/nonexistent/ca.pem")));
    assert!(matches!(
        missing,
        Err(ProviderError::Transport { ref message, .. })
            if message.contains("SSL_CERT_FILE")
    ));

    let file = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(file.path(), "this is not a pem bundle").unwrap();
    let invalid = build_client("alpha", None, Some(file.path()));
    assert!(matches!(
        invalid,
        Err(ProviderError::Transport { ref message, .. })
            if message.contains("SSL_CERT_FILE")
    ));
}

#[test]
fn client_builds_with_a_valid_proxy_and_rejects_an_invalid_one() {
    assert!(build_client("alpha", Some("http://127.0.0.1:3128"), None).is_ok());

    // The proxy URL embeds credentials: the error must not echo it.
    let error = build_client("alpha", Some("http://user:secretpass@bad host:3128"), None)
        .err()
        .unwrap();
    let text = format!("{error}");
    assert!(!text.contains("secretpass"));
    assert!(!text.contains("bad host"));
}
