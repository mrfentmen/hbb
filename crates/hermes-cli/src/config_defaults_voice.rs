//! Voice defaults shared by configuration loaders and the gateway.
//!
//! PARITY: `hermes_cli/config_defaults_voice.py` @ a6d60ed (whole
//! module) — `VOICE_DEFAULTS`, verbatim.

use serde_json::{json, Value};

/// The shared voice defaults.
///
/// PARITY: `VOICE_DEFAULTS`. `voice_chat_mode`: `chained` is
/// STT -> Hermes turn -> TTS over the `stt.*` / `tts.*` providers;
/// `gpt-live` is one full-duplex voice model (OpenAI GPT-Live) owning
/// the mic and speaker and delegating every real request to Hermes
/// (needs an OpenAI API key; $0.05/min voice layer billing).
pub fn voice_defaults() -> Value {
    json!({
        "voice_chat_mode": "chained",
        "gpt_live": {
            "model": "gpt-live-1",
            "voice": "marin",
            "instructions": "",
        },
        "record_key": "ctrl+b",
        "submit_mode": "direct",
        "max_recording_seconds": 120,
        "auto_tts": false,
        "auto_tts_mode": "all",
        "client_direct": true,
        "beep_enabled": true,
        "beep_volume": 0.3,
        "thinking_sound": true,
        "silence_threshold": 200,
        "silence_duration": 3.0,
        "barge_in": true,
        "barge_in_grace_seconds": 0.5,
        "barge_in_threshold_multiplier": 3.0,
        "stop_phrases": ["stop"],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_upstream_values() {
        let defaults = voice_defaults();
        assert_eq!(defaults["voice_chat_mode"], json!("chained"));
        assert_eq!(defaults["gpt_live"]["model"], json!("gpt-live-1"));
        assert_eq!(defaults["gpt_live"]["voice"], json!("marin"));
        assert_eq!(defaults["gpt_live"]["instructions"], json!(""));
        assert_eq!(defaults["record_key"], json!("ctrl+b"));
        assert_eq!(defaults["submit_mode"], json!("direct"));
        assert_eq!(defaults["max_recording_seconds"], json!(120));
        assert_eq!(defaults["auto_tts"], json!(false));
        assert_eq!(defaults["auto_tts_mode"], json!("all"));
        assert_eq!(defaults["client_direct"], json!(true));
        assert_eq!(defaults["beep_enabled"], json!(true));
        assert_eq!(defaults["beep_volume"], json!(0.3));
        assert_eq!(defaults["thinking_sound"], json!(true));
        assert_eq!(defaults["silence_threshold"], json!(200));
        assert_eq!(defaults["silence_duration"], json!(3.0));
        assert_eq!(defaults["barge_in"], json!(true));
        assert_eq!(defaults["barge_in_grace_seconds"], json!(0.5));
        assert_eq!(defaults["barge_in_threshold_multiplier"], json!(3.0));
        assert_eq!(defaults["stop_phrases"], json!(["stop"]));
    }
}
