//! Parity tests for `gateway/run_agent_cache.py` @ a6d60ed.
//!
//! Upstream: `tests/gateway/test_agent_cache.py`,
//! `test_skip_context_files_wiring.py`, `test_agent_cache_pressure.rs`.
//! Executable check deferred to CI (RULES §0.1).

use std::collections::{BTreeMap, HashSet};

use hermes_gateway::run_agent_cache::{
    agent_config_signature, apply_session_model_override, extract_cache_busting_config,
    plan_cap_evictions, plan_idle_evictions, plan_pressure_evictions, restored_override,
    snapshot_override, CacheEntry, RunGenerations, SidecarNotes, SignatureInput,
};
use serde_json::{json, Map, Value};

fn signature(model: &str, api_key: &str, provider: &str) -> String {
    agent_config_signature(SignatureInput {
        model,
        api_key,
        provider,
        base_url: "https://openrouter.ai/api/v1",
        ..Default::default()
    })
}

#[test]
fn signature_separates_credentials_and_full_tokens() {
    assert_ne!(
        signature("claude-sonnet-4", "k", "p"),
        signature("claude-opus-4.6", "k", "p")
    );
    assert_ne!(
        signature("gpt-5.3-codex", "eyJhbGci.token-a", "openai-codex"),
        signature("gpt-5.3-codex", "eyJhbGci.token-b", "openai-codex")
    );
    assert_ne!(
        signature("m", "k", "openrouter"),
        signature("m", "k", "anthropic")
    );

    let mut capabilities = BTreeMap::new();
    capabilities.insert("openai_native_compaction".to_owned(), "true".to_owned());
    assert_ne!(
        agent_config_signature(SignatureInput {
            model: "gpt-5.6",
            capabilities: capabilities.clone(),
            ..Default::default()
        }),
        agent_config_signature(SignatureInput {
            model: "gpt-5.6",
            capabilities: BTreeMap::from([(
                "openai_native_compaction".to_owned(),
                "false".to_owned(),
            )]),
            ..Default::default()
        })
    );

    let mut first_keys = BTreeMap::new();
    first_keys.insert("compression.threshold".to_owned(), "0.5".to_owned());
    first_keys.insert("model.context_length".to_owned(), "200000".to_owned());
    let mut second_keys = BTreeMap::new();
    second_keys.insert("model.context_length".to_owned(), "200000".to_owned());
    second_keys.insert("compression.threshold".to_owned(), "0.5".to_owned());
    assert_eq!(
        agent_config_signature(SignatureInput {
            model: "m",
            cache_keys: first_keys,
            ..Default::default()
        }),
        agent_config_signature(SignatureInput {
            model: "m",
            cache_keys: second_keys,
            ..Default::default()
        })
    );
}

#[test]
fn cache_busting_config_uses_defaults_and_legacy_toggle() {
    let defaults = json!({
        "compression": {"enabled": true, "threshold_tokens": 1000},
        "checkpoints": {"enabled": false, "max_snapshots": 3},
        "memory": {"provider": null}
    })
    .as_object()
    .unwrap()
    .clone();
    let empty = Map::new();
    let out = extract_cache_busting_config(None, &defaults, Some(&json!(7)), &BTreeMap::new());
    assert_eq!(out["compression.enabled"], json!(true));
    assert_eq!(out["compression.threshold_tokens"], json!(1000));
    assert_eq!(out["tools.registry_generation"], json!(7));

    let explicit = json!({"compression": {"threshold_tokens": 1500}})
        .as_object()
        .unwrap()
        .clone();
    let changed = extract_cache_busting_config(Some(&explicit), &defaults, None, &BTreeMap::new());
    assert_eq!(changed["compression.threshold_tokens"], json!(1500));

    let legacy = json!({"checkpoints": true}).as_object().unwrap().clone();
    let modern = json!({"checkpoints": {"enabled": true}})
        .as_object()
        .unwrap()
        .clone();
    let legacy_out = extract_cache_busting_config(Some(&legacy), &defaults, None, &BTreeMap::new());
    let modern_out = extract_cache_busting_config(Some(&modern), &defaults, None, &BTreeMap::new());
    let checkpoints = |out: &BTreeMap<String, Value>| -> Vec<(String, Value)> {
        out.iter()
            .filter(|(key, _)| key.starts_with("checkpoints."))
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect()
    };
    assert_eq!(checkpoints(&legacy_out), checkpoints(&modern_out));

    let broken = json!({"compression": "broken"})
        .as_object()
        .unwrap()
        .clone();
    let safe = extract_cache_busting_config(Some(&broken), &defaults, None, &BTreeMap::new());
    assert_eq!(safe["compression.enabled"], json!(true));

    let identity = BTreeMap::from([("peer".to_owned(), json!("bound"))]);
    let with_identity = extract_cache_busting_config(Some(&empty), &defaults, None, &identity);
    assert_eq!(with_identity["memory.peer"], json!("bound"));
}

#[test]
fn partial_model_override_never_clobbers_defaults() {
    let mut runtime = json!({
        "api_key": "default-key", "base_url": "default-url", "credential_pool": null,
        "provider": "default-provider"
    })
    .as_object()
    .unwrap()
    .clone();
    let partial = json!({"model": "gpt-5", "api_key": "new-key", "request_overrides": null})
        .as_object()
        .unwrap()
        .clone();
    let model = apply_session_model_override("claude", &mut runtime, Some(&partial), |provider| {
        (provider == "gpt-provider").then(|| "pool-for-gpt".to_owned())
    });
    assert_eq!(model, "gpt-5");
    assert_eq!(runtime["api_key"], json!("new-key"));
    assert_eq!(runtime["base_url"], json!("default-url"));
    assert_eq!(runtime["request_overrides"], Value::Null);

    let snapshot = snapshot_override(Some(&partial));
    assert_eq!(snapshot.had_override, true);
    assert_eq!(restored_override(&snapshot), Some(partial));
    assert_eq!(restored_override(&snapshot_override(None)), None);
}

#[test]
fn run_generations_are_monotonic_and_one_shot_notes_are_consumed() {
    let mut generations = RunGenerations::default();
    assert_eq!(generations.begin("k"), 1);
    assert_eq!(generations.invalidate("k"), 2);
    assert!(generations.is_current("k", 2));
    assert!(!generations.is_current("k", 1));
    assert!(
        generations.is_current("", 99),
        "empty key is always current"
    );

    let mut notes = SidecarNotes::default();
    notes.set("k", vec!["must deliver".to_owned()]);
    assert_eq!(notes.consume("k"), vec!["must deliver".to_owned()]);
    assert!(notes.consume("k").is_empty());
}

#[test]
fn cache_entries_unwrap_only_the_agent_shape() {
    let bare = CacheEntry::Bare("agent".to_owned());
    let tuple = CacheEntry::Tuple(vec![json!("agent"), json!("sig")]);
    assert_eq!(bare.first_agent(), Some("agent"));
    assert_eq!(bare.tuple_agent(), None);
    assert_eq!(tuple.first_agent(), Some("agent"));
    assert_eq!(tuple.tuple_agent(), Some("agent"));
}

#[test]
fn eviction_plans_protect_mid_turn_and_recent_sessions() {
    let ordered = vec![
        ("old".to_owned(), Some("a".to_owned())),
        ("active".to_owned(), Some("running".to_owned())),
        ("warm".to_owned(), Some("b".to_owned())),
    ];
    let running = HashSet::from(["running".to_owned()]);
    assert_eq!(
        plan_cap_evictions(&ordered, 2, &running),
        vec!["old".to_owned()]
    );

    let idle = vec![
        ("fresh".to_owned(), Some(90.0)),
        ("stale".to_owned(), Some(10.0)),
        ("busy".to_owned(), Some(1.0)),
    ];
    let mut busy = running.clone();
    busy.insert("busy".to_owned());
    assert_eq!(
        plan_idle_evictions(&idle, 100.0, 60.0, &busy),
        vec!["stale".to_owned()]
    );

    let pressure = vec![
        ("mru".to_owned(), "a".to_owned()),
        ("protected".to_owned(), "b".to_owned()),
        ("old".to_owned(), "c".to_owned()),
        ("midturn".to_owned(), "running".to_owned()),
    ];
    assert_eq!(
        plan_pressure_evictions(&pressure, |_key, agent| agent != "running", 2, 2),
        vec!["old".to_owned()]
    );
}
