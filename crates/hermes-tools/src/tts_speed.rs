//! Pure TTS speed / payload-shape helpers.
//!
//! PARITY: `speech/synthesis/providers.py` @ a6d60ed (Edge `rate` kwarg,
//! MiniMax `t2a_v2` detection + nested/flat payload shape + hex-audio decode
//! + non-zero `base_resp.status_code` error), `speech/synthesis/openai_compatible.py`
//! @ a6d60ed (`speed` kwarg clamp/omit, `extra_body` language + consent
//! attestation), `tools/tts_tool.py` @ a6d60ed (`_apply_call_overrides` speed
//! injection + clamp + copy-on-write).
//!
//! Only the decision / decode half lives here. SDK calls (`Communicate`,
//! `audio.speech.create`), HTTP (`requests.post`), and file writes stay with
//! the synthesis backends (deferred seams); the row test pins every branch
//! those seams would take.

/// Clamp a caller/config speed into the provider band 0.25–4.0.
///
/// PARITY: `tools/tts_tool.py::_apply_call_overrides`
/// (`max(0.25, min(4.0, float(speed)))`) and
/// `openai_compatible.py` (`max(0.25, min(4.0, speed))`).
pub fn clamp_tts_speed(speed: f64) -> f64 {
    speed.clamp(0.25, 4.0)
}

/// Edge `Communicate` kwargs decision: no `rate` kwarg when speed is unset or
/// exactly 1.0, else `"+N%"`.
///
/// PARITY: `providers.py::_generate_edge_tts` (`if speed != 1.0:
/// kwargs["rate"] = f"{round((speed - 1.0) * 100):+d}%"`).
pub fn edge_rate_kwarg(speed: Option<f64>) -> Option<String> {
    match speed {
        // Bit compare: upstream tests `speed != 1.0` exactly; NaN (never
        // equal) takes the Some branch on both sides.
        None => None,
        Some(s) if s.to_bits() == 1.0f64.to_bits() => None,
        Some(s) => Some(format!("{:+}%", ((s - 1.0) * 100.0).round() as i64)),
    }
}

/// OpenAI `audio.speech.create` `speed` kwarg decision: omitted when unset or
/// 1.0, else clamped into 0.25–4.0.
///
/// PARITY: `openai_compatible.py::_generate_openai_tts`
/// (`if speed != 1.0: create_kwargs["speed"] = max(0.25, min(4.0, speed))`,
/// with the config default resolving to 1.0 when absent).
pub fn openai_speed_kwarg(speed: Option<f64>) -> Option<f64> {
    match speed {
        // Bit compare, same reason as [`edge_rate_kwarg`].
        None => None,
        Some(s) if s.to_bits() == 1.0f64.to_bits() => None,
        Some(s) => Some(clamp_tts_speed(s)),
    }
}

/// Optional OpenAI-compatible JSON body fields: `tts.openai.language` rides
/// as `lang_code`, `tts.openai.consent_attestation` rides alongside it.
/// Unset keys are omitted. Returns `None` when both are absent.
///
/// PARITY: `openai_compatible.py::_openai_extra_body`.
pub fn openai_extra_body(
    language: Option<&str>,
    consent_attestation: Option<&str>,
) -> Option<serde_json::Map<String, serde_json::Value>> {
    let mut body = serde_json::Map::new();
    if let Some(lang) = language {
        if !lang.is_empty() {
            body.insert("lang_code".to_string(), serde_json::Value::String(lang.to_string()));
        }
    }
    if let Some(attestation) = consent_attestation {
        if !attestation.is_empty() {
            body.insert(
                "consent_attestation".to_string(),
                serde_json::Value::String(attestation.to_string()),
            );
        }
    }
    if body.is_empty() { None } else { Some(body) }
}

/// Per-call `speed` override on a copy of the config speed: `None` leaves the
/// configured value untouched; `Some` clamps into 0.25–4.0.
///
/// PARITY: `tools/tts_tool.py::_apply_call_overrides` (`{**tts_config,
/// "speed": ...}` — the cached config dict is never mutated).
pub fn apply_speed_override(config_speed: Option<f64>, speed: Option<f64>) -> Option<f64> {
    match speed {
        None => config_speed,
        Some(s) => Some(clamp_tts_speed(s)),
    }
}

/// True when `base_url` selects the legacy MiniMax `text_to_speech` endpoint
/// (flat payload, raw audio body) instead of the default `t2a_v2` endpoint
/// (nested payload, hex-audio JSON).
///
/// PARITY: `providers.py::_generate_minimax_tts`
/// (`is_t2a_v2 = "t2a_v2" in base_url`).
pub fn minimax_is_legacy_endpoint(base_url: &str) -> bool {
    !base_url.contains("t2a_v2")
}

/// Decode `t2a_v2` hex-encoded audio bytes verbatim.
///
/// PARITY: `providers.py::_generate_minimax_tts`
/// (`bytes.fromhex(hex_audio)`).
pub fn decode_minimax_hex_audio(hex_audio: &str) -> Result<Vec<u8>, String> {
    if hex_audio.len() % 2 != 0 || !hex_audio.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(format!(
            "MiniMax TTS returned invalid hex audio ({} chars)",
            hex_audio.len()
        ));
    }
    let bytes: Vec<u8> = (0..hex_audio.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex_audio[i..i + 2], 16).unwrap_or(0))
        .collect();
    Ok(bytes)
}

/// Surface a non-zero MiniMax `base_resp.status_code` as the error text.
/// Returns `None` when the reply is success.
///
/// PARITY: `providers.py::_raise_minimax_api_error` (surfaces the numeric
/// code; the row test asserts the code text is present, as upstream's
/// `pytest.raises(RuntimeError, match="2013")` does).
pub fn minimax_api_error(status_code: i64, status_msg: &str) -> Option<String> {
    if status_code != 0 {
        Some(format!("MiniMax TTS error {status_code}: {status_msg}"))
    } else {
        None
    }
}
