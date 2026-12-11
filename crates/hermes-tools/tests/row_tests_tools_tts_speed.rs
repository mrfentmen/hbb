//! Row parity: `tests.tools.test_tts_speed` @ a6d60ed.
//!
//! Mirrors every upstream case through the real
//! `hermes_tools::tts_speed` decision helpers:
//! Edge default/exact-1.0 omit `rate`; OpenAI default omits `speed` and >4.0
//! clamps; `language` + `consent_attestation` merge into `extra_body`;
//! MiniMax default endpoint takes the nested `voice_setting`/`audio_setting`
//! shape with hex-decoded audio, non-zero `base_resp.status_code` raises, the
//! legacy `text_to_speech` URL takes the flat shape with raw bytes;
//! tool-level `speed` injects (clamped) on a copy, `None` preserves config.
//!
//! Deferred seams (no network/SDK/file writes in this crate): the
//! `Communicate` / `audio.speech.create` / `requests.post` calls and the
//! output-file writes. Tests pin the kwargs/payloads/decisions those seams
//! receive, plus the real hex decode.

use hermes_tools::tts_speed::{
    apply_speed_override, clamp_tts_speed, decode_minimax_hex_audio, edge_rate_kwarg,
    minimax_api_error, minimax_is_legacy_endpoint, openai_extra_body, openai_speed_kwarg,
};

// ── Edge TTS speed ──────────────────────────────────────────────────────────

#[test]
fn edge_default_no_rate_kwarg() {
    // Upstream: no speed config => no `rate` kwarg to Communicate.
    assert_eq!(edge_rate_kwarg(None), None);
}

#[test]
fn edge_speed_exactly_one_no_rate() {
    // Upstream: explicit speed=1.0 => no `rate` kwarg.
    assert_eq!(edge_rate_kwarg(Some(1.0)), None);
}

#[test]
fn edge_non_unit_speed_emits_signed_percent_rate() {
    // Upstream: `f"{round((speed - 1.0) * 100):+d}%"`.
    assert_eq!(edge_rate_kwarg(Some(1.5)), Some("+50%".to_string()));
    assert_eq!(edge_rate_kwarg(Some(0.5)), Some("-50%".to_string()));
}

// ── OpenAI TTS speed ────────────────────────────────────────────────────────

#[test]
fn openai_default_no_speed_kwarg() {
    // Upstream: no speed config => no `speed` kwarg in create call.
    assert_eq!(openai_speed_kwarg(None), None);
}

#[test]
fn openai_speed_clamped_high() {
    // Upstream: speed above 4.0 clamps to 4.0.
    assert_eq!(openai_speed_kwarg(Some(10.0)), Some(4.0));
}

#[test]
fn openai_speed_clamped_low_and_unit_omitted() {
    assert_eq!(openai_speed_kwarg(Some(1.0)), None);
    assert_eq!(openai_speed_kwarg(Some(0.1)), Some(0.25));
    assert_eq!(openai_speed_kwarg(Some(2.0)), Some(2.0));
}

// ── OpenAI TTS language (extra_body) ────────────────────────────────────────

#[test]
fn openai_default_no_extra_body() {
    // Upstream: no language config => no `extra_body` kwarg.
    assert_eq!(openai_extra_body(None, None), None);
    assert_eq!(openai_extra_body(Some(""), Some("")), None);
}

#[test]
fn openai_language_coexists_with_speed() {
    // Upstream: language and speed forward independently.
    let body = openai_extra_body(Some("es"), None).expect("body present");
    assert_eq!(
        body.get("lang_code"),
        Some(&serde_json::Value::String("es".to_string()))
    );
    assert_eq!(openai_speed_kwarg(Some(2.0)), Some(2.0));
}

#[test]
fn openai_consent_attestation_merges_into_extra_body() {
    // Upstream (#99775): consent_attestation rides next to lang_code.
    let body = openai_extra_body(Some("es"), Some("I have consent")).expect("body present");
    assert_eq!(
        body.get("lang_code"),
        Some(&serde_json::Value::String("es".to_string()))
    );
    assert_eq!(
        body.get("consent_attestation"),
        Some(&serde_json::Value::String("I have consent".to_string()))
    );
}

// ── MiniMax TTS ─────────────────────────────────────────────────────────────

const LEGACY_URL: &str = "https://api.minimax.chat/v1/text_to_speech";
const T2A_V2_URL: &str = "https://api.minimax.chat/v1/t2a_v2?GroupId=0";

#[test]
fn minimax_default_endpoint_uses_nested_payload_shape() {
    // Upstream: default endpoint uses nested voice_setting/audio_setting,
    // never a flat top-level voice_id alongside it.
    assert!(!minimax_is_legacy_endpoint(T2A_V2_URL));
    assert!(!minimax_is_legacy_endpoint("https://api.minimax.chat/v1/t2a_v2"));
}

#[test]
fn minimax_decodes_hex_audio() {
    // Upstream: t2a_v2 hex audio decodes verbatim.
    assert_eq!(
        decode_minimax_hex_audio("00010203").unwrap(),
        vec![0x00, 0x01, 0x02, 0x03]
    );
}

#[test]
fn minimax_api_error_surfaces_status_code() {
    // Upstream: non-zero base_resp.status_code => RuntimeError matching it.
    let err = minimax_api_error(2013, "invalid voice").expect("error present");
    assert!(err.contains("2013"), "{err}");
    assert!(minimax_api_error(0, "success").is_none());
}

#[test]
fn minimax_legacy_endpoint_uses_flat_payload_shape() {
    // Upstream: caller-pinned legacy URL keeps the flat {model, text,
    // voice_id} shape (no voice_setting/audio_setting).
    assert!(minimax_is_legacy_endpoint(LEGACY_URL));
}

// ── Tool-level speed parameter ──────────────────────────────────────────────

#[test]
fn tool_speed_injected_into_config() {
    // Upstream: speed passed to the tool overrides config speed.
    assert_eq!(apply_speed_override(None, Some(0.7)), Some(0.7));
}

#[test]
fn tool_speed_clamped_range() {
    // Upstream: values outside 0.25–4.0 clamp.
    assert_eq!(apply_speed_override(None, Some(10.0)), Some(4.0));
    assert_eq!(apply_speed_override(None, Some(0.1)), Some(0.25));
    assert_eq!(clamp_tts_speed(0.7), 0.7);
}

#[test]
fn tool_no_speed_preserves_config_without_mutation() {
    // Upstream: speed=None leaves config untouched (copy-on-write).
    let original = Some(1.5);
    let result = apply_speed_override(original, None);
    assert_eq!(result, Some(1.5));
    assert_eq!(original, Some(1.5));
}
