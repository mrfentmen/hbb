//! Parity tests for `gateway/run_config_loaders.py` @ a6d60ed.
//!
//! Upstream: `tests/gateway/test_platform_base.py` (`TestGetHumanDelay`),
//! `tests/gateway/test_reasoning_command.py`,
//! `tests/gateway/test_room_allow_silence.py`,
//! `tests/gateway/test_background_process_notifications.py`,
//! `tests/gateway/test_multiplex_busy_input_mode.py`,
//! `tests/gateway/test_gateway_shutdown.py`.
//! Executable check deferred to CI (RULES §0.1).

use std::cell::RefCell;

use hermes_gateway::run_config_loaders::{
    allow_silence_value, background_notifications_mode, busy_modes_from_config,
    busy_text_timing_from_config, cfg_str, channel_override_lookup_keys, effective_allow_silence,
    env_or_cfg_str, human_delay_from_config, load_busy_input_mode, load_busy_text_mode,
    parse_reasoning_command_args, platform_block_from_file, post_interrupt_grace_timeout,
    silence_allowed, silence_allowed_for_source, DEFAULT_HUMAN_DELAY_RANGE_MS,
};
use serde_json::json;

#[test]
fn config_strings_use_trimmed_env_then_config() {
    let config = json!({"display": {"busy_input_mode": "  queue  ", "busy_text_mode": null}});
    assert_eq!(
        cfg_str(Some(&config), "display", "busy_input_mode"),
        "queue"
    );
    assert_eq!(cfg_str(Some(&config), "display", "busy_text_mode"), "");
    assert_eq!(cfg_str(Some(&config), "missing", "key"), "");
    assert_eq!(cfg_str(None, "display", "key"), "");
    assert_eq!(
        env_or_cfg_str(Some(" steer "), Some(&config), "display", "busy_input_mode"),
        "steer"
    );
    assert_eq!(
        env_or_cfg_str(Some("  "), Some(&config), "display", "busy_input_mode"),
        "queue"
    );
}

#[test]
fn channel_override_keys_follow_chat_thread_parent_without_duplicates() {
    assert_eq!(
        channel_override_lookup_keys("chat", Some("thread"), Some("chat")),
        vec!["chat".to_owned(), "thread".to_owned()]
    );
    assert_eq!(
        channel_override_lookup_keys("chat", None, Some("parent")),
        vec!["chat".to_owned(), "parent".to_owned()]
    );
}

#[test]
fn allow_silence_only_accepts_real_booleans_or_falsy_tokens() {
    assert_eq!(allow_silence_value(Some(&json!(true))), Some(true));
    assert_eq!(allow_silence_value(Some(&json!(false))), Some(false));
    assert_eq!(allow_silence_value(Some(&json!("off"))), Some(false));
    assert_eq!(allow_silence_value(Some(&json!("false"))), Some(false));
    assert_eq!(allow_silence_value(Some(&json!("true"))), None);
    assert_eq!(allow_silence_value(Some(&json!(1))), None);
    assert_eq!(allow_silence_value(None), None);
}

#[test]
fn room_policy_reads_every_platform_block_layout() {
    let cases = [
        (
            json!({"platforms": {"telegram": {"channel_overrides": {"-1001": {"allow_silence": true}}}}}),
            Some(true),
        ),
        (
            json!({"telegram": {"channel_overrides": {"-1001": {"allow_silence": true}}}}),
            Some(true),
        ),
        (
            json!({
                "telegram": {"channel_overrides": {"-1001": {"allow_silence": false}}},
                "platforms": {"telegram": {"channel_overrides": {"-1001": {"allow_silence": true}}}}
            }),
            Some(false),
        ),
        (
            json!({
                "telegram": {"require_mention": true},
                "platforms": {"telegram": {"channel_overrides": {"-1001": {"allow_silence": true}}}}
            }),
            Some(true),
        ),
    ];
    let home = tempfile::tempdir().unwrap();
    let path = home.path().join("config.yaml");
    for (raw, expected) in cases {
        std::fs::write(&path, raw.to_string()).unwrap();
        let block = platform_block_from_file(&path, "telegram").unwrap();
        assert_eq!(
            effective_allow_silence(Some(&block), "-1001", None, None),
            expected
        );
    }
}

#[test]
fn silence_exemptions_and_shared_chat_warning_suppression() {
    let result = json!({"final_response": "NO_REPLY"});
    assert!(silence_allowed(
        Some("internal_notification"),
        None,
        None,
        None
    ));
    assert!(silence_allowed(Some("user"), Some(false), None, None));
    assert!(!silence_allowed(
        Some("user"),
        Some(true),
        None,
        Some(&result)
    ));
    assert!(silence_allowed(
        Some("user"),
        Some(true),
        Some(true),
        Some(&result)
    ));
    assert!(!silence_allowed(
        Some("user"),
        Some(true),
        Some(true),
        Some(&json!({"failed": true, "final_response": "NO_REPLY"}))
    ));

    assert!(silence_allowed_for_source(
        Some("user"),
        Some(true),
        Some(true),
        false,
        Some("group"),
        Some(&result)
    ));
    assert!(silence_allowed_for_source(
        Some("user"),
        Some(true),
        None,
        true,
        Some("group"),
        Some(&result)
    ));
    assert!(!silence_allowed_for_source(
        Some("user"),
        Some(true),
        None,
        true,
        Some("dm"),
        Some(&result)
    ));
}

#[test]
fn busy_modes_follow_the_profile_matrix() {
    let fallback = ("interrupt", "interrupt");
    assert_eq!(
        busy_modes_from_config(
            Some(&json!({"display": {"busy_input_mode": "queue"}})),
            fallback.0,
            fallback.1
        ),
        ("queue".to_owned(), "queue".to_owned())
    );
    assert_eq!(
        busy_modes_from_config(
            Some(&json!({"display": {"busy_input_mode": "steer"}})),
            fallback.0,
            fallback.1
        ),
        ("steer".to_owned(), "interrupt".to_owned())
    );
    assert_eq!(
        busy_modes_from_config(
            Some(&json!({"display": {"busy_input_mode": "interrupt"}})),
            fallback.0,
            fallback.1
        ),
        ("interrupt".to_owned(), "interrupt".to_owned())
    );
    assert_eq!(
        busy_modes_from_config(
            Some(&json!({"display": {"busy_text_mode": "queue"}})),
            fallback.0,
            fallback.1
        ),
        ("interrupt".to_owned(), "queue".to_owned())
    );
}

#[test]
fn busy_mode_loaders_apply_env_then_config_then_legacy() {
    let config = json!({"display": {"busy_input_mode": "steer"}});
    assert_eq!(load_busy_input_mode(None, Some(&config)), "steer");
    assert_eq!(load_busy_input_mode(Some("queue"), Some(&config)), "queue");
    assert_eq!(load_busy_input_mode(None, None), "interrupt");
    assert_eq!(load_busy_text_mode(None, None, "steer"), "interrupt");
    assert_eq!(load_busy_text_mode(None, None, "queue"), "queue");
    assert_eq!(
        load_busy_text_mode(
            None,
            Some(&json!({"display": {"busy_text_mode": "queue"}})),
            "steer"
        ),
        "queue"
    );
}

#[test]
fn busy_text_timing_rejects_bad_values_with_key_warnings() {
    let warnings: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let timing = busy_text_timing_from_config(
        Some(&json!({"display": {
            "busy_text_debounce_seconds": "fast",
            "busy_text_hard_cap_seconds": -3
        }})),
        &|message| warnings.borrow_mut().push(message.to_owned()),
    );
    assert_eq!(timing, (0.35, 1.0));
    let warnings = warnings.borrow();
    assert!(warnings[0].contains("busy_text_debounce_seconds"));
    assert!(warnings[1].contains("busy_text_hard_cap_seconds"));
}

#[test]
fn human_delay_bounds_are_validated_with_a_warning_naming_the_key() {
    let cases = [
        (
            json!({"human_delay": {"mode": "off", "min_ms": -5}}),
            None,
            "",
        ),
        (
            json!({"human_delay": {"mode": "natural", "min_ms": "oops", "max_ms": "bad"}}),
            Some(DEFAULT_HUMAN_DELAY_RANGE_MS),
            "",
        ),
        (
            json!({"human_delay": {"mode": "custom", "min_ms": 1000, "max_ms": 2000}}),
            Some((1000, 2000)),
            "",
        ),
        (
            json!({"human_delay": {"mode": "custom", "min_ms": "oops", "max_ms": 1000}}),
            Some((800, 1000)),
            "human_delay.min_ms",
        ),
        (
            json!({"human_delay": {"mode": "custom", "min_ms": 3000, "max_ms": 1000}}),
            Some(DEFAULT_HUMAN_DELAY_RANGE_MS),
            "human_delay.max_ms=1000",
        ),
    ];
    for (config, expected, warned_key) in cases {
        let warnings: RefCell<Vec<String>> = RefCell::new(Vec::new());
        let result = human_delay_from_config(Some(&config), &|message| {
            warnings.borrow_mut().push(message.to_owned())
        });
        assert_eq!(result, expected);
        if warned_key.is_empty() {
            assert!(warnings.borrow().is_empty());
        } else {
            assert!(warnings.borrow().iter().any(|w| w.contains(warned_key)));
        }
    }
}

#[test]
fn reasoning_command_args_accept_ascii_and_smart_global_flags() {
    assert_eq!(
        parse_reasoning_command_args("high --global"),
        ("high".to_owned(), true)
    );
    assert_eq!(
        parse_reasoning_command_args("—global xhigh"),
        ("xhigh".to_owned(), true)
    );
    assert_eq!(
        parse_reasoning_command_args("  MEDIUM  "),
        ("medium".to_owned(), false)
    );
}

#[test]
fn background_notification_mode_defaults_on_unknown_values() {
    let warnings: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let warn = |message: &str| warnings.borrow_mut().push(message.to_owned());
    let config = json!({"display": {"background_process_notifications": "error"}});
    assert_eq!(
        background_notifications_mode(None, Some(&config), &warn),
        "error"
    );
    let bogus = json!({"display": {"background_process_notifications": "bogus"}});
    assert_eq!(
        background_notifications_mode(None, Some(&bogus), &warn),
        "concise"
    );
    assert_eq!(
        background_notifications_mode(Some("all"), Some(&bogus), &warn),
        "all"
    );
    let off = json!({"display": {"background_process_notifications": false}});
    assert_eq!(
        background_notifications_mode(None, Some(&off), &warn),
        "off"
    );
    assert!(warnings.borrow()[0].contains("background_process_notifications"));
    assert_eq!(background_notifications_mode(None, None, &warn), "concise");
}

#[test]
fn post_interrupt_grace_uses_signal_grace_only_without_restart() {
    assert_eq!(post_interrupt_grace_timeout(true, false, 9.0), 9.0);
    assert_eq!(post_interrupt_grace_timeout(true, true, 9.0), 5.0);
    assert_eq!(post_interrupt_grace_timeout(false, false, 9.0), 5.0);
    assert_eq!(post_interrupt_grace_timeout(true, false, -1.0), 0.0);
}
