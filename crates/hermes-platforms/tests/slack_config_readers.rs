//! Parity tests for `plugins/platforms/slack/adapter_config_readers` @ a6d60ed.
//!
//! Upstream cases: `tests/gateway/test_slack_mention.py` (malformed strict
//! flag, channel env fallback, bare-int channel id),
//! `test_slack_require_mention_channels.py` (CSV and list),
//! `test_slack_thread_require_mention.py` (env over YAML parsing), and
//! `test_shared_platform_boilerplate.py` (extra/env precedence).
//! Executable checks deferred to CI — agent execution disabled.

use hermes_platforms::platforms::slack_config_readers::{
    extra_or_env_channel_set_getter, extra_or_env_flag_getter, SecretScope,
};
use serde_json::{json, Map, Value};
use std::collections::{BTreeSet, HashMap};

/// Scoped-secret test double: preloaded values, no process env.
struct TestSecrets(HashMap<String, String>);

impl SecretScope for TestSecrets {
    fn secret(&self, env_var: &str) -> Option<String> {
        self.0.get(env_var).cloned()
    }
}

fn scope(pairs: &[(&str, &str)]) -> TestSecrets {
    TestSecrets(
        pairs
            .iter()
            .map(|(key, value)| ((*key).to_string(), (*value).to_string()))
            .collect(),
    )
}

fn no_secrets() -> TestSecrets {
    scope(&[])
}

fn extra(value: Value) -> Map<String, Value> {
    value.as_object().expect("config.extra must be an object").clone()
}

fn set(items: &[&str]) -> BTreeSet<String> {
    items.iter().map(|item| (*item).to_string()).collect()
}

#[test]
fn flag_getter_binds_key_env_and_name() {
    let getter = extra_or_env_flag_getter("strict_mention", "SLACK_STRICT_MENTION", false);
    assert_eq!(getter.name(), "_slack_strict_mention");
    assert_eq!(getter.key, "strict_mention");
    assert_eq!(getter.env_var, "SLACK_STRICT_MENTION");
    assert!(!getter.strip);
}

#[test]
fn flag_true_spellings_and_malformed_stay_off() {
    let getter = extra_or_env_flag_getter("strict_mention", "SLACK_STRICT_MENTION", false);
    for raw in ["true", "TRUE", "1", "yes", "ON"] {
        let secrets = scope(&[("SLACK_STRICT_MENTION", raw)]);
        assert!(getter.read(&extra(json!({})), &secrets), "{raw} should be on");
    }
    for raw in ["false", "maybe", "0", "no", "off", ""] {
        let secrets = scope(&[("SLACK_STRICT_MENTION", raw)]);
        assert!(!getter.read(&extra(json!({})), &secrets), "{raw} should be off");
    }
}

#[test]
fn flag_env_beats_extra_and_strip_controls_whitespace() {
    let plain = extra_or_env_flag_getter("strict_mention", "SLACK_STRICT_MENTION", false);
    let stripped = extra_or_env_flag_getter("disable_dms", "SLACK_DISABLE_DMS", true);

    assert!(!plain.read(&extra(json!({"strict_mention": " on "})), &no_secrets()));
    assert!(stripped.read(&extra(json!({"disable_dms": " on "})), &no_secrets()));
    assert!(plain.read(&extra(json!({"strict_mention": 1})), &no_secrets()));

    let env_on = scope(&[("SLACK_STRICT_MENTION", "true")]);
    assert!(plain.read(&extra(json!({"strict_mention": false})), &env_on));
    let env_off = scope(&[("SLACK_STRICT_MENTION", "false")]);
    assert!(!plain.read(&extra(json!({"strict_mention": true})), &env_off));
}

#[test]
fn channel_getter_binds_key_env_and_name() {
    let getter =
        extra_or_env_channel_set_getter("allowed_channels", "SLACK_ALLOWED_CHANNELS", false);
    assert_eq!(getter.name(), "_slack_allowed_channels");
    assert_eq!(getter.key, "allowed_channels");
    assert_eq!(getter.env_var, "SLACK_ALLOWED_CHANNELS");
    assert!(!getter.coerce_scalar);
}

#[test]
fn channel_set_reads_csv_and_list_from_extra() {
    let getter = extra_or_env_channel_set_getter(
        "require_mention_channels",
        "SLACK_REQUIRE_MENTION_CHANNELS",
        false,
    );
    assert_eq!(
        getter.read(
            &extra(json!({"require_mention_channels": "C1, C2"})),
            &no_secrets()
        ),
        set(&["C1", "C2"])
    );
    assert_eq!(
        getter.read(
            &extra(json!({"require_mention_channels": ["C1", " C2 ", "", 3]})),
            &no_secrets()
        ),
        set(&["C1", "C2", "3"])
    );
}

#[test]
fn channel_set_env_fallback_and_blank_values() {
    let getter =
        extra_or_env_channel_set_getter("allowed_channels", "SLACK_ALLOWED_CHANNELS", false);
    let env = scope(&[("SLACK_ALLOWED_CHANNELS", "C_ENV1, ,C_ENV2")]);

    assert_eq!(getter.read(&extra(json!({})), &env), set(&["C_ENV1", "C_ENV2"]));
    assert_eq!(
        getter.read(&extra(json!({"allowed_channels": ["C_YAML"]})), &env),
        set(&["C_ENV1", "C_ENV2"])
    );

    let blank_env = scope(&[("SLACK_ALLOWED_CHANNELS", "  ")]);
    assert_eq!(
        getter.read(&extra(json!({"allowed_channels": "C_YAML"})), &blank_env),
        set(&["C_YAML"])
    );
    assert!(getter
        .read(&extra(json!({"allowed_channels": ""})), &no_secrets())
        .is_empty());
}

#[test]
fn channel_set_bare_int_needs_coerce_scalar() {
    let channel_id = 1491973769726791812u64;
    let config = extra(json!({"free_response_channels": channel_id}));

    let coerced = extra_or_env_channel_set_getter(
        "free_response_channels",
        "SLACK_FREE_RESPONSE_CHANNELS",
        true,
    );
    assert_eq!(
        coerced.read(&config, &no_secrets()),
        set(&["1491973769726791812"])
    );

    let strict = extra_or_env_channel_set_getter(
        "free_response_channels",
        "SLACK_FREE_RESPONSE_CHANNELS",
        false,
    );
    assert!(strict.read(&config, &no_secrets()).is_empty());
}
