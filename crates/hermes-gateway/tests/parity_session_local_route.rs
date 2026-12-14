// Tier: unit — mirrors `tests/gateway/test_session_local_route.py` at the
// a6d60ed pin plus the upstream branches the oracle leaves unexercised:
// explicit provider, simple `model.aliases`, env-var indirection, slash
// routes, and `entry_default_model`.

use hermes_gateway::session_local_route::{entry_default_model, resolve_launch_route};
use serde_json::{json, Map, Value};

const TEST_KEY_ENV: &str = "HBB_SESSION_LOCAL_ROUTE_TEST_KEY";

fn config() -> Map<String, Value> {
    json!({
        "model": {
            "provider": "custom",
            "base_url": "http://127.0.0.1:1/v1",
            "default": "model-main"
        },
        "providers": {
            "named-host": {
                "base_url": "http://127.0.0.1:2/v1",
                "model": "model-named"
            }
        },
        "model_aliases": {
            "alias-host": {
                "model": "model-alias",
                "provider": "custom",
                "base_url": "http://127.0.0.1:3/v1",
                "api_key": "sk-test-alias-literal"
            },
            "alias-env": {
                "model": "model-alias-env",
                "provider": "custom",
                "base_url": "http://127.0.0.1:3/v1",
                "key_env": TEST_KEY_ENV
            }
        }
    })
    .as_object()
    .unwrap()
    .clone()
}

// Oracle: test_alias_launch_carries_alias_endpoint_and_key (literal arm).
#[test]
fn alias_launch_carries_alias_endpoint_and_key() {
    let params = json!({"model": "alias-host", "source": "cli"});
    let resolved = resolve_launch_route(params.as_object().unwrap(), &config());

    assert_eq!(resolved["model"].as_str(), Some("model-alias"));
    assert_eq!(resolved["provider"].as_str(), Some("custom"));
    assert_eq!(resolved["base_url"].as_str(), Some("http://127.0.0.1:3/v1"));
    assert_eq!(resolved["api_key"].as_str(), Some("sk-test-alias-literal"));
    assert_eq!(resolved["source"].as_str(), Some("cli"));
}

// Oracle: test_alias_launch_carries_alias_endpoint_and_key (key_env arm).
#[test]
fn alias_launch_resolves_key_env() {
    std::env::set_var(TEST_KEY_ENV, "sk-test-alias-env");
    let params = json!({"model": "alias-env"});
    let resolved = resolve_launch_route(params.as_object().unwrap(), &config());

    assert_eq!(resolved["model"].as_str(), Some("model-alias-env"));
    assert_eq!(resolved["base_url"].as_str(), Some("http://127.0.0.1:3/v1"));
    assert_eq!(resolved["api_key"].as_str(), Some("sk-test-alias-env"));
    std::env::remove_var(TEST_KEY_ENV);
}

#[test]
fn alias_api_key_supports_env_indirection() {
    std::env::set_var(TEST_KEY_ENV, "sk-test-indirect");
    let config = json!({
        "model_aliases": {
            "indirect": {
                "model": "model-indirect",
                "base_url": "http://127.0.0.1:4/v1",
                "api_key": format!("${{{TEST_KEY_ENV}}}")
            }
        }
    });
    let params = json!({"model": "indirect"});
    let resolved = resolve_launch_route(
        params.as_object().unwrap(),
        config.as_object().unwrap(),
    );

    assert_eq!(resolved["model"].as_str(), Some("model-indirect"));
    assert_eq!(resolved["api_key"].as_str(), Some("sk-test-indirect"));
    std::env::remove_var(TEST_KEY_ENV);
}

// Oracle: qualified `custom:named-host:model-named`.
#[test]
fn qualified_custom_model_selects_named_provider() {
    let params = json!({"model": "custom:named-host:model-named"});
    let resolved = resolve_launch_route(params.as_object().unwrap(), &config());

    assert_eq!(resolved["model"].as_str(), Some("model-named"));
    assert_eq!(resolved["provider"].as_str(), Some("custom:named-host"));
    assert!(resolved.get("base_url").is_none());
    assert!(resolved.get("api_key").is_none());
}

// Oracle: a plain model id and an explicit endpoint launch pass untouched.
#[test]
fn plain_and_explicit_route_params_pass_through() {
    let plain = json!({"model": "model-main", "source": "cli"});
    assert_eq!(
        resolve_launch_route(plain.as_object().unwrap(), &config()),
        *plain.as_object().unwrap()
    );

    let explicit = json!({
        "model": "alias-host",
        "base_url": "http://127.0.0.1:9/v1"
    });
    assert_eq!(
        resolve_launch_route(explicit.as_object().unwrap(), &config()),
        *explicit.as_object().unwrap()
    );

    let with_key = json!({
        "model": "alias-host",
        "api_key": "sk-test-launch"
    });
    let resolved = resolve_launch_route(with_key.as_object().unwrap(), &config());
    assert_eq!(resolved["api_key"].as_str(), Some("sk-test-launch"));
    assert_eq!(resolved["model"].as_str(), Some("alias-host"));
    assert!(resolved.get("base_url").is_none());
}

#[test]
fn explicit_provider_wins_over_alias_label_and_drops_alias_key() {
    let params = json!({"model": "alias-host", "provider": "my-provider"});
    let resolved = resolve_launch_route(params.as_object().unwrap(), &config());

    assert_eq!(resolved["model"].as_str(), Some("model-alias"));
    assert_eq!(resolved["provider"].as_str(), Some("my-provider"));
    assert_eq!(resolved["base_url"].as_str(), Some("http://127.0.0.1:3/v1"));
    assert!(resolved.get("api_key").is_none());
}

#[test]
fn simple_model_alias_takes_provider_from_the_model_config() {
    let config = json!({
        "model": {
            "provider": "custom",
            "aliases": {"str-alias": "named/model-x"}
        }
    });
    let params = json!({"model": "str-alias"});
    let resolved = resolve_launch_route(
        params.as_object().unwrap(),
        config.as_object().unwrap(),
    );

    assert_eq!(resolved["model"].as_str(), Some("model-x"));
    assert_eq!(resolved["provider"].as_str(), Some("named"));
}

#[test]
fn configured_provider_slash_route_is_decoded() {
    let config = json!({
        "model": {"provider": "custom"},
        "providers": {"my-endpoint": {"base_url": "http://127.0.0.1:5/v1"}}
    });
    let params = json!({"model": "my-endpoint/model-y"});
    let resolved = resolve_launch_route(
        params.as_object().unwrap(),
        config.as_object().unwrap(),
    );

    assert_eq!(resolved["model"].as_str(), Some("model-y"));
    assert_eq!(resolved["provider"].as_str(), Some("my-endpoint"));
    assert!(resolved.get("base_url").is_none());
}

#[test]
fn slash_route_stays_on_a_routing_aggregator() {
    let config = json!({
        "model": {"provider": "openrouter"},
        "providers": {"anthropic": {"base_url": "http://127.0.0.1:7/v1"}}
    });
    let params = json!({"model": "anthropic/model-z"});
    let resolved = resolve_launch_route(
        params.as_object().unwrap(),
        config.as_object().unwrap(),
    );

    assert_eq!(resolved["model"].as_str(), Some("anthropic/model-z"));
    assert!(resolved.get("provider").is_none());
}

#[test]
fn malformed_model_params_are_untouched() {
    for model in [json!(42), json!("   "), json!(null)] {
        let params = json!({"model": model, "source": "cli"});
        assert_eq!(
            resolve_launch_route(params.as_object().unwrap(), &config()),
            *params.as_object().unwrap()
        );
    }
}

#[test]
fn entry_default_model_uses_the_named_provider_default() {
    let config = json!({
        "providers": {
            "my-box": {
                "name": "My Box",
                "base_url": "http://127.0.0.1:6/v1",
                "default_model": "box-model"
            },
            "off-box": {
                "base_url": "http://127.0.0.1:7/v1",
                "default_model": "off-model",
                "enabled": false
            }
        },
        "custom_providers": [
            {"name": "Legacy", "base_url": "http://127.0.0.1:8/v1", "model": "legacy-model"}
        ]
    });
    let config = config.as_object().unwrap();

    assert_eq!(
        entry_default_model(json!({"provider": "my-box"}).as_object().unwrap(), config),
        "box-model"
    );
    assert_eq!(
        entry_default_model(json!({"provider": "My Box"}).as_object().unwrap(), config),
        "box-model"
    );
    assert_eq!(
        entry_default_model(json!({"provider": "Legacy"}).as_object().unwrap(), config),
        "legacy-model"
    );
    assert_eq!(
        entry_default_model(json!({"provider": "off-box"}).as_object().unwrap(), config),
        ""
    );
    assert_eq!(
        entry_default_model(json!({"provider": "unknown"}).as_object().unwrap(), config),
        ""
    );
    assert_eq!(
        entry_default_model(
            json!({"provider": "my-box", "model": "typed"}).as_object().unwrap(),
            config
        ),
        ""
    );
    assert_eq!(
        entry_default_model(json!({"provider": "  "}).as_object().unwrap(), config),
        ""
    );
}
