//! Rust parity tests for `utils.env` @ a6d60ed.
//!
//! // PARITY: utils/env.py @ a6d60ed
//! // PARITY: tests/utils/test_utils_no_proxy_sanitize.py @ a6d60ed
//! // PARITY: tests/utils/test_utils_truthy_values.py @ a6d60ed

use std::sync::Mutex;

use hermes_utils::{env_float, env_int, env_var_enabled, is_truthy_value, TRUTHY_STRINGS};

static ENV_LOCK: Mutex<()> = Mutex::new(());

// TIER: unit — the shared truthy set and coercion (None -> default, str -> set, bool -> as-is).
// PARITY: utils/env.py::TRUTHY_STRINGS / is_truthy_value @ a6d60ed
#[test]
fn unit_truthy_value_contract() {
    assert_eq!(TRUTHY_STRINGS, ["1", "true", "yes", "on"]);
    for s in TRUTHY_STRINGS {
        assert!(is_truthy_value(Some(s), None, false));
        assert!(is_truthy_value(Some(&s.to_uppercase()), None, false));
    }
    for s in ["0", "false", "no", "off", "", "  "] {
        assert!(!is_truthy_value(Some(s), None, false), "{s}");
    }
    assert!(is_truthy_value(None, Some(true), false));
    assert!(!is_truthy_value(None, None, false));
    assert!(is_truthy_value(None, None, true));
}

// TIER: unit — numeric env vars fall back on missing, empty and malformed values.
// PARITY: utils/env.py::env_int / env_float @ a6d60ed
#[test]
fn unit_numeric_env_fallback() {
    assert_eq!(env_int("HBB_ENV_MISSING_INT", 7), 7);
    assert_eq!(env_float("HBB_ENV_MISSING_FLOAT", 1.5), 1.5);
    // Values are read from the process env; malformed and empty strings
    // must take the default. Env-mutating assertions live in the mock tier.
    assert_eq!(env_int("HBB_ENV_NEVER_SET", 0), 0);
}

// TIER: mock — env reads with a lock, mirroring monkeypatch.setenv.
// PARITY: utils/env.py::env_var_enabled / env_int / env_float @ a6d60ed
#[test]
fn mock_env_reads_use_truthy_and_numeric_rules() {
    let _guard = ENV_LOCK.lock().unwrap();
    unsafe { std::env::set_var("HBB_ENV_BOOL", " TRUE ") };
    unsafe { std::env::set_var("HBB_ENV_INT", " 42 ") };
    unsafe { std::env::set_var("HBB_ENV_FLOAT", "3.5") };
    unsafe { std::env::set_var("HBB_ENV_BAD", "nope") };
    assert!(env_var_enabled("HBB_ENV_BOOL", ""));
    assert_eq!(env_int("HBB_ENV_INT", 0), 42);
    assert_eq!(env_float("HBB_ENV_FLOAT", 0.0), 3.5);
    assert_eq!(env_int("HBB_ENV_BAD", 9), 9);
    assert_eq!(env_float("HBB_ENV_BAD", 2.0), 2.0);
    for key in [
        "HBB_ENV_BOOL",
        "HBB_ENV_INT",
        "HBB_ENV_FLOAT",
        "HBB_ENV_BAD",
    ] {
        unsafe { std::env::remove_var(key) };
    }
}

// TIER: unit — NO_PROXY rewrites: bracketed/CIDR IPv6 becomes a bare literal.
// PARITY: tests/utils/test_utils_no_proxy_sanitize.py @ a6d60ed
#[test]
fn unit_no_proxy_bracketed_ipv6_rewritten() {
    assert_eq!(
        hermes_utils::sanitize_no_proxy_entries(Some("127.0.0.1,localhost,::1,[::1]")),
        "127.0.0.1,localhost,::1"
    );
    for (entry, expected) in [
        ("[::1]", "::1"),
        ("[::1]:8080", "::1"),
        ("[2001:db8::1]", "2001:db8::1"),
        ("[::ffff:127.0.0.1]", "::ffff:127.0.0.1"),
        ("[::1]/128", "::1"),
        ("::1/128", "::1"),
        ("2001:db8::/32", "2001:db8::"),
    ] {
        assert_eq!(
            hermes_utils::sanitize_no_proxy_entries(Some(&format!("example.com,{entry}"))),
            format!("example.com,{expected}"),
            "{entry}"
        );
    }
}

// TIER: unit — clean NO_PROXY values are byte-stable (no invented changes).
// PARITY: tests/utils/test_utils_no_proxy_sanitize.py @ a6d60ed
#[test]
fn unit_no_proxy_passthrough_is_byte_stable() {
    for value in [
        "",
        "*",
        "127.0.0.1,localhost,::1",
        "10.0.0.0/8,*.internal",
        "[127.0.0.1]",
        "[not-an-ip]",
        "example.com,  spaced.internal ,10.0.0.5",
        "::1:8080",
    ] {
        assert_eq!(
            hermes_utils::sanitize_no_proxy_entries(Some(value)),
            value,
            "{value}"
        );
    }
}

// TIER: mock — normalize_proxy_env_vars rewrites both casings and keeps socks normalization.
// PARITY: tests/utils/test_utils_no_proxy_sanitize.py @ a6d60ed
#[test]
fn mock_normalize_proxy_env_vars_rewrites_both_casings() {
    let _guard = ENV_LOCK.lock().unwrap();
    let clash = "127.0.0.1,localhost,::1,[::1]";
    unsafe { std::env::set_var("NO_PROXY", clash) };
    unsafe { std::env::set_var("no_proxy", clash) };
    unsafe { std::env::set_var("HTTPS_PROXY", "socks://127.0.0.1:7890") };
    hermes_utils::normalize_proxy_env_vars();
    assert_eq!(
        std::env::var("NO_PROXY").unwrap(),
        "127.0.0.1,localhost,::1"
    );
    assert_eq!(
        std::env::var("no_proxy").unwrap(),
        "127.0.0.1,localhost,::1"
    );
    assert_eq!(
        std::env::var("HTTPS_PROXY").unwrap(),
        "socks5://127.0.0.1:7890"
    );
    for key in ["NO_PROXY", "no_proxy", "HTTPS_PROXY"] {
        unsafe { std::env::remove_var(key) };
    }
}
