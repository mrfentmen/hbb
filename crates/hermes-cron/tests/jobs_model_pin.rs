//! Parity tests for `cron/jobs_model_pin.py` @ a6d60ed and
//! `tests/cron/test_cron_provider_pin.py::TestPinnedLocksTheMainModel` /
//! `TestPinnedCustomRouteReplays`.
//!
//! `_main_model_pin` reads the current main model from config and resolves the
//! provider it runs on. The config backend, runtime resolver, named-custom
//! lookup, and canonical-identity recovery are injected seams; every decision
//! below is the ported module's own behavior.

use std::sync::Arc;

use hermes_cron::jobs_model_pin::{main_model_pin, ModelPinSources, RuntimeInfo};
use serde_json::{json, Value};

fn sources(config: Value, provider: Option<&str>) -> ModelPinSources {
    let provider = provider.map(str::to_owned);
    ModelPinSources {
        config: Ok(config),
        resolve_runtime: Arc::new(move || {
            provider
                .as_deref()
                .map(|provider| RuntimeInfo::new(provider))
        }),
        ..Default::default()
    }
}

#[test]
fn main_model_pin_uses_default_model_and_lowercases_the_provider() {
    let deps = sources(
        json!({"model": {"default": "main-model", "provider": "openrouter"}}),
        Some("OpenRouter"),
    );
    assert_eq!(
        main_model_pin(&deps).unwrap(),
        (Some("openrouter".to_owned()), Some("main-model".to_owned()))
    );
}

#[test]
fn model_key_is_the_fallback_and_default_wins_when_both_are_set() {
    let fallback = sources(
        json!({"model": {"model": "  older-key  "}}),
        Some("openrouter"),
    );
    assert_eq!(
        main_model_pin(&fallback).unwrap().1.as_deref(),
        Some("older-key")
    );

    let both = sources(
        json!({"model": {"default": " winner ", "model": "loser"}}),
        Some("openrouter"),
    );
    assert_eq!(main_model_pin(&both).unwrap().1.as_deref(), Some("winner"));
}

#[test]
fn bare_string_model_and_non_string_config_yield_no_pin() {
    let bare = sources(json!({"model": "  direct-model  "}), Some("openrouter"));
    assert_eq!(
        main_model_pin(&bare).unwrap().1.as_deref(),
        Some("direct-model")
    );

    let numeric = sources(json!({"model": {"default": 42}}), Some("openrouter"));
    assert_eq!(main_model_pin(&numeric).unwrap(), (None, None));
    let empty = sources(
        json!({"model": {"default": "   ", "model": "also-empty"}}),
        Some("openrouter"),
    );
    // A whitespace-only default is falsy after normalization but truthy in the
    // raw config, so it wins the `or` and the pin stays unset.
    assert_eq!(main_model_pin(&empty).unwrap().1, None);
}

#[test]
fn no_model_configured_returns_none_without_resolving_a_provider() {
    let deps = sources(json!({}), Some("openrouter"));
    assert_eq!(main_model_pin(&deps).unwrap(), (None, None));
}

#[test]
fn backend_unavailable_refuses_the_pin_with_its_error_code() {
    let deps = ModelPinSources {
        config: Err("ConfigBackendUnavailable(code=backend-offline)".to_owned()),
        ..Default::default()
    };
    assert_eq!(
        main_model_pin(&deps).unwrap_err(),
        "cannot pin the job to the main model: ConfigBackendUnavailable(code=backend-offline)"
    );
}

#[test]
fn runtime_resolution_failure_is_suppressed_but_the_model_survives() {
    let deps = ModelPinSources {
        config: Ok(json!({"model": {"default": "main-model"}})),
        resolve_runtime: Arc::new(|| None),
        ..Default::default()
    };
    assert_eq!(
        main_model_pin(&deps).unwrap(),
        (None, Some("main-model".to_owned()))
    );
}

#[test]
fn custom_route_replays_a_requested_name_no_config_entry_claims() {
    let mut deps = sources(json!({"model": {"default": "local-model"}}), Some("custom"));
    let requested = Arc::new(|| {
        Some(RuntimeInfo {
            provider: Some("custom".to_owned()),
            requested_provider: Some("llamacpp".to_owned()),
            base_url: Some("http://127.0.0.1:18434/v1".to_owned()),
        })
    });
    deps.resolve_runtime = requested;
    deps.named_custom_exists = Arc::new(|name| name != "llamacpp");
    deps.canonical_identity = Arc::new(|_| Some("custom:omniroute".to_owned()));

    assert_eq!(
        main_model_pin(&deps).unwrap().0.as_deref(),
        Some("llamacpp")
    );
}

#[test]
fn bare_custom_pins_the_durable_identity_not_the_billing_class() {
    let config = json!({"model": {"default": "local-model"}});
    for requested in ["custom", "auto", "configured-entry"] {
        let mut deps = sources(config.clone(), Some("custom"));
        deps.resolve_runtime = Arc::new(move || {
            Some(RuntimeInfo {
                provider: Some("custom".to_owned()),
                requested_provider: Some(requested.to_owned()),
                base_url: Some("http://127.0.0.1:18434/v1".to_owned()),
            })
        });
        deps.named_custom_exists = Arc::new(|_| true);
        deps.canonical_identity = Arc::new(|runtime| {
            assert_eq!(
                runtime.base_url.as_deref(),
                Some("http://127.0.0.1:18434/v1")
            );
            Some("custom:omniroute".to_owned())
        });

        assert_eq!(
            main_model_pin(&deps).unwrap().0.as_deref(),
            Some("custom:omniroute")
        );
    }
}

#[test]
fn custom_identity_recovery_failure_keeps_the_bare_custom_pin() {
    let mut deps = sources(json!({"model": {"default": "local-model"}}), Some("custom"));
    deps.named_custom_exists = Arc::new(|_| true);
    deps.canonical_identity = Arc::new(|_| None);

    assert_eq!(main_model_pin(&deps).unwrap().0.as_deref(), Some("custom"));
}

#[test]
fn a_non_custom_provider_needs_no_custom_identity_lookup() {
    let mut deps = sources(json!({"model": {"default": "main-model"}}), Some("Nous"));
    deps.named_custom_exists = Arc::new(|_| panic!("no named lookup for a normal provider"));
    deps.canonical_identity = Arc::new(|_| panic!("no identity recovery for a normal provider"));

    assert_eq!(main_model_pin(&deps).unwrap().0.as_deref(), Some("nous"));
}
