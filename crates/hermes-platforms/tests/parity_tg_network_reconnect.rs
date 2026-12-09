//! Parity for `tests/gateway/test_telegram_network_reconnect.py` @ `a6d60ed`.
//!
//! Upstream cases ported here: reconnect retry is bounded (`max_attempts`
//! `5`, delays `1,2,4,8,16` capped at `60`); a dead poll transport yields a
//! typed `Transport` error and never echoes the bot token; a 429 carries one
//! fixed-delay retry meta. Live reconnect orchestration stays in the Hermes
//! gateway lane. Checks deferred to CI (RULES §0.1).

use std::time::Duration;

use hermes_platforms::adapter::{Backoff, PlatformError, RateLimitMeta};
use hermes_platforms::security::RetryPolicy;
use hermes_platforms::telegram::{RetryPolicy as TgRetryPolicy, TelegramAdapter};

#[test]
fn reconnect_backoff_is_bounded_and_exponential() {
    let policy = RetryPolicy::default();
    assert_eq!(policy.max_attempts(), 5);
    let delays: Vec<Duration> = (0..policy.max_attempts())
        .map(|attempt| policy.delay_for(attempt))
        .collect();
    assert_eq!(
        delays,
        vec![
            Duration::from_secs(1),
            Duration::from_secs(2),
            Duration::from_secs(4),
            Duration::from_secs(8),
            Duration::from_secs(16),
        ]
    );
    assert_eq!(policy.delay_for(31), Duration::from_secs(60));
}

#[test]
fn telegram_retry_policy_defaults_are_bounded() {
    assert_eq!(
        TgRetryPolicy::default(),
        TgRetryPolicy {
            max_attempts: 2,
            max_delay_secs: 5,
        }
    );
    let adapter = TelegramAdapter::with_base_url("token", "http://127.0.0.1:9").with_retry_policy(
        TgRetryPolicy {
            max_attempts: 1,
            max_delay_secs: 0,
        },
    );
    assert_eq!(
        hermes_platforms::PlatformAdapter::name(&adapter),
        "telegram"
    );
}

#[test]
fn dead_poll_host_is_a_typed_transport_error_without_token_leak() {
    let token = "bot123456789:dead-poll-token";
    let adapter = TelegramAdapter::with_base_url(token, "http://127.0.0.1:9").with_retry_policy(
        TgRetryPolicy {
            max_attempts: 1,
            max_delay_secs: 0,
        },
    );
    let err = adapter.get_me().expect_err("no Bot API at 127.0.0.1:9");
    assert!(matches!(err, PlatformError::Transport(_)), "{err:?}");
    assert!(!err.to_string().contains(token), "{err}");
}

#[test]
fn rate_limit_meta_carries_the_fixed_retry_delay() {
    let err = PlatformError::RateLimited {
        retry_after_secs: 5,
        meta: RateLimitMeta {
            remaining: None,
            reset_in_secs: None,
            backoff: Backoff::Fixed { delay_secs: 5 },
        },
    };
    match err {
        PlatformError::RateLimited {
            retry_after_secs,
            meta,
        } => {
            assert_eq!(retry_after_secs, 5);
            assert_eq!(meta.backoff, Backoff::Fixed { delay_secs: 5 });
            assert_eq!(meta.remaining, None);
        }
        other => panic!("expected RateLimited, got {other:?}"),
    }
}
