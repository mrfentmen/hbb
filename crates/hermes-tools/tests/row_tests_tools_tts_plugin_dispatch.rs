//! Row parity: `tests.tools.test_tts_plugin_dispatch` @ a6d60ed.
//!
//! Mirrors every upstream case through the real
//! `hermes_tools::tts_plugin` dispatcher: built-ins short-circuit (even
//! case-insensitively, defensively); a same-named `type: command` config
//! beats a plugin; a registered plugin fires and a miss falls through;
//! plugin exceptions propagate; a different return path is honored;
//! `voice_compatible` true/false/exploding-property; PCM streaming opt-in
//! (route + rate + voice kwargs) and all seven non-opt-in refusals.
//!
//! Deferred seams: plugin discovery (`_ensure_plugins_discovered`) and the
//! real `TTSProvider.synthesize` / `stream` calls. Dispatch takes a
//! `PluginRegistry` lookup; tests use the in-memory fake, which records
//! the kwargs the real call would receive.

use hermes_tools::tts_plugin::{
    dispatch_to_plugin_provider, plugin_pcm_streaming_provider, plugin_provider_is_voice_compatible,
    plugin_route_key, plugin_voice_kwargs, test_registry::FakeRegistry, BUILTIN_TTS_PROVIDERS,
    PluginDescriptor,
};
use serde_json::json;

fn plugin(name: &str) -> PluginDescriptor {
    PluginDescriptor {
        name: name.to_string(),
        voice_compatible: Ok(false),
        synthesize_result: Ok(None),
        streams_pcm: false,
        stream_sample_rate: None,
        available: true,
    }
}

fn command_config(name: &str) -> serde_json::Value {
    json!({"providers": {name: {"type": "command", "command": "echo 'hi' > {output_path}"}}})
}

// ── Resolution invariants: built-ins always win ─────────────────────────────

#[test]
fn dispatcher_short_circuits_builtin() {
    // Upstream: every built-in name returns None without touching plugins.
    assert!(!BUILTIN_TTS_PROVIDERS.is_empty());
    let registry = FakeRegistry::new(vec![plugin("edge")]);
    for builtin in BUILTIN_TTS_PROVIDERS {
        let builtin: &str = builtin;
        assert_eq!(
            dispatch_to_plugin_provider("hello", "/tmp/out.mp3", builtin, &json!({}), &registry),
            Ok(None),
            "built-in {builtin:?} must short-circuit plugin dispatch"
        );
        assert_eq!(plugin_route_key(builtin, &json!({})), None);
    }
    assert!(registry.calls.borrow().is_empty());
}

#[test]
fn dispatcher_short_circuits_builtin_case_insensitive() {
    let registry = FakeRegistry::new(vec![]);
    for variant in ["EDGE", "Edge", "  edge  ", "eDgE"] {
        assert_eq!(
            dispatch_to_plugin_provider("hello", "/tmp/x.mp3", variant, &json!({}), &registry),
            Ok(None),
        );
    }
}

// ── Command provider wins over plugin ───────────────────────────────────────

#[test]
fn command_config_beats_plugin() {
    // Upstream: local command-provider config outranks a same-named plugin.
    let registry = FakeRegistry::new(vec![plugin("my-tts")]);
    let config = command_config("my-tts");
    assert_eq!(
        dispatch_to_plugin_provider("hello", "/tmp/out.mp3", "my-tts", &config, &registry),
        Ok(None),
    );
    assert!(registry.calls.borrow().is_empty());
}

// ── Happy path + fall-through + errors ───────────────────────────────────────

#[test]
fn registered_plugin_called() {
    let registry = FakeRegistry::new(vec![plugin("cartesia")]);
    let result = dispatch_to_plugin_provider(
        "hello world",
        "/tmp/out.mp3",
        "cartesia",
        &json!({}),
        &registry,
    );
    assert_eq!(result, Ok(Some("/tmp/out.mp3".to_string())));
    let calls = registry.calls.borrow();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].get("text").map(String::as_str), Some("hello world"));
    assert_eq!(
        calls[0].get("output_path").map(String::as_str),
        Some("/tmp/out.mp3"),
    );
}

#[test]
fn plugin_returning_different_path_is_honored() {
    let mut descriptor = plugin("cartesia");
    descriptor.synthesize_result = Ok(Some("/tmp/real-out.ogg".to_string()));
    let registry = FakeRegistry::new(vec![descriptor]);
    assert_eq!(
        dispatch_to_plugin_provider("hi", "/tmp/out.mp3", "cartesia", &json!({}), &registry),
        Ok(Some("/tmp/real-out.ogg".to_string())),
    );
}

#[test]
fn unregistered_name_returns_none() {
    let registry = FakeRegistry::new(vec![]);
    assert_eq!(
        dispatch_to_plugin_provider("hello", "/tmp/out.mp3", "unknown-tts", &json!({}), &registry),
        Ok(None),
    );
}

#[test]
fn provider_exception_bubbles_up() {
    // Upstream: plugin exceptions are NOT swallowed; the outer tool converts
    // them to the standard error envelope.
    let mut descriptor = plugin("cartesia");
    descriptor.synthesize_result = Err("network down".to_string());
    let registry = FakeRegistry::new(vec![descriptor]);
    let result = dispatch_to_plugin_provider(
        "hi",
        "/tmp/out.mp3",
        "cartesia",
        &json!({}),
        &registry,
    );
    assert!(matches!(result, Err(e) if e.contains("network down")));
}

// ── voice_compatible flag ───────────────────────────────────────────────────

#[test]
fn voice_compatible_true() {
    let mut descriptor = plugin("cartesia");
    descriptor.voice_compatible = Ok(true);
    let registry = FakeRegistry::new(vec![descriptor]);
    assert!(plugin_provider_is_voice_compatible("cartesia", &registry));
}

#[test]
fn unregistered_provider_returns_false() {
    let registry = FakeRegistry::new(vec![]);
    assert!(!plugin_provider_is_voice_compatible("unknown", &registry));
}

#[test]
fn provider_property_exception_returns_false() {
    // Upstream: a buggy `voice_compatible` property raising must not crash
    // the TTS pipeline.
    let mut descriptor = plugin("cartesia");
    descriptor.voice_compatible = Err("boom".to_string());
    let registry = FakeRegistry::new(vec![descriptor]);
    assert!(!plugin_provider_is_voice_compatible("cartesia", &registry));
}

// ── PCM streaming opt-in ────────────────────────────────────────────────────

fn pcm_plugin(streams_pcm: bool, rate: Option<f64>, available: bool) -> PluginDescriptor {
    PluginDescriptor {
        name: "fake-pcm".to_string(),
        voice_compatible: Ok(false),
        synthesize_result: Ok(None),
        streams_pcm,
        stream_sample_rate: rate,
        available,
    }
}

#[test]
fn opted_in_plugin_resolves_pcm_route_with_configured_voice() {
    // Upstream: the opted-in plugin streams PCM in the configured voice; the
    // voice/model/speed from sync config carry over (streaming never swaps
    // the voice). The byte stream itself stays with the synthesis layer.
    for streaming in [json!({}), json!({"provider": "auto"}), json!({"provider": "fake-pcm"})] {
        let registry = FakeRegistry::new(vec![pcm_plugin(true, Some(22050.0), true)]);
        let mut cfg = json!({"provider": "fake-pcm", "voice": "v1", "speed": 1.25});
        cfg["streaming"] = streaming;
        assert_eq!(
            plugin_pcm_streaming_provider("fake-pcm", &cfg, &registry),
            Some(("fake-pcm".to_string(), 22050)),
        );
        let kwargs = plugin_voice_kwargs(&cfg);
        assert_eq!(kwargs.voice, Some("v1"));
        assert_eq!(kwargs.model, None);
        assert_eq!(kwargs.speed, Some(1.25));
    }
}

#[test]
fn plugin_without_full_opt_in_falls_back_to_synthesis() {
    // Upstream: streams_pcm off / missing-or-bad rate / unavailable plugin /
    // same-named command provider => no streaming route, no plugin call.
    let cases: Vec<(PluginDescriptor, serde_json::Value)> = vec![
        (pcm_plugin(false, Some(22050.0), true), json!({})),
        (pcm_plugin(true, None, true), json!({})),
        (pcm_plugin(true, Some(0.0), true), json!({})),
        (pcm_plugin(true, Some(0.5), true), json!({})),
        (pcm_plugin(true, Some(f64::NAN), true), json!({})),
        (pcm_plugin(true, Some(22050.0), false), json!({})),
        (
            pcm_plugin(true, Some(22050.0), true),
            json!({"providers": {"fake-pcm": {"type": "command", "command": "say {input_path}"}}}),
        ),
    ];
    for (descriptor, extra) in &cases {
        let registry = FakeRegistry::new(vec![descriptor.clone()]);
        let mut cfg = json!({"provider": "fake-pcm"});
        if let Some(map) = extra.as_object() {
            for (k, v) in map {
                cfg[k] = v.clone();
            }
        }
        assert_eq!(plugin_pcm_streaming_provider("fake-pcm", &cfg, &registry), None);
        assert!(registry.calls.borrow().is_empty());
    }
}
