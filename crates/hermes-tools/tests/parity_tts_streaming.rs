//! Parity oracles for `speech.synthesis.streaming` @ a6d60ed, offline contract.
//! Mirrors `tests/speech/test_tts_streaming.py` for everything that runs
//! without network, audio hardware, or provider SDKs: `SentenceChunker`,
//! the interruption latch, the resolver no-swap rule, the byte cap, and the
//! PCM sample-rate negotiation. Live paths (ElevenLabs/OpenAI/Gemini/xAI wire
//! calls, `sounddevice` playback, prefetch, temp-file sync fallback) need
//! their SDKs and devices and are deferred to CI with real backends —
//! `resolve_streaming_name` returning `None` is the fail-closed assertion
//! that the sync fallback owns those cases.

use hermes_tools::tts_streaming::{
    SentenceChunker, barge_is_recent, cap_chunks, chunker_min_len_from_config,
    openai_expected_sample_rate, resolve_streaming_name, sample_rate_from_headers,
    take_speech_interrupted, INTERRUPT_TTL_S, PROVIDER_PRIORITY,
    SPEECH_INTERRUPTED_NOTE, STREAM_SENTENCE_BYTE_CAP,
    DEFAULT_SAMPLE_RATE, mark_speech_interrupted,
};

fn config_with_min_len(v: serde_json::Value) -> serde_json::Value {
    serde_json::json!({"provider": "edge", "streaming": {"min_len": v}})
}

// ── SentenceChunker ──────────────────────────────────────────────────────

#[test]
fn cuts_sentence_the_moment_its_boundary_arrives() {
    let mut c = SentenceChunker::new(20);
    assert_eq!(c.feed("This is the first full"), Vec::<String>::new());
    assert_eq!(
        c.feed(" sentence of it all. And"),
        vec!["This is the first full sentence of it all. ".to_string()]
    );
    assert_eq!(c.flush(), vec!["And".to_string()]);
}

#[test]
fn think_blocks_are_stripped_even_across_deltas() {
    let mut c = SentenceChunker::new(20);
    // "<think>secret reason" — open tag arrives alone, held back.
    assert_eq!(
        c.feed("\u{3c}think\u{3e}secret reason"),
        Vec::<String>::new()
    );
    assert_eq!(
        c.feed("ing\u{3c}/think\u{3e}The actual spoken answer. "),
        vec!["The actual spoken answer. ".to_string()]
    );
}

#[test]
fn paragraph_break_is_a_boundary() {
    let mut c = SentenceChunker::new(20);
    assert_eq!(
        c.feed("A paragraph without punctuation\n\nnext one"),
        vec!["A paragraph without punctuation\n\n".to_string()]
    );
}

#[test]
fn short_head_merges_into_following_sentence() {
    // min_len 20: "Hi. " (4) is too short, rides behind the next sentence.
    let mut c = SentenceChunker::new(20);
    assert_eq!(c.feed("Hi. "), Vec::<String>::new());
    assert_eq!(
        c.feed("This second sentence is long enough. "),
        vec!["Hi. This second sentence is long enough. ".to_string()]
    );
}

#[test]
fn flush_drops_unterminated_think_tail() {
    let tags = [
        "\u{3c}think\u{3e}",
        "\u{3c}thinking\u{3e}",
        "\u{3c}THINK\u{3e}",
        "\u{3c}reasoning\u{3e}",
    ];
    for tag in tags {
        let mut c = SentenceChunker::new(20);
        let got = c.feed(&format!("The spoken part. {tag}half-formed reas"));
        assert_eq!(got, Vec::<String>::new(), "tag {tag}");
        assert_eq!(c.flush(), vec!["The spoken part.".to_string()], "tag {tag}");
    }
}

#[test]
fn flush_drains_tail_without_boundary() {
    let mut c = SentenceChunker::new(20);
    assert_eq!(c.feed("Trailing words with no stop"), Vec::<String>::new());
    assert_eq!(c.flush(), vec!["Trailing words with no stop".to_string()]);
}

#[test]
fn flush_empty_is_empty() {
    let mut c = SentenceChunker::new(20);
    assert_eq!(c.flush(), Vec::<String>::new());
}

// ── min_len config ───────────────────────────────────────────────────────

#[test]
fn min_len_defaults_to_20() {
    assert_eq!(
        chunker_min_len_from_config(&serde_json::json!({"provider": "edge"})),
        20
    );
    assert_eq!(
        chunker_min_len_from_config(&serde_json::json!({"streaming": {}})),
        20
    );
    assert_eq!(
        chunker_min_len_from_config(&serde_json::json!({"streaming": {"min_len": "bogus"}})),
        20
    );
    assert_eq!(
        chunker_min_len_from_config(&serde_json::json!({"streaming": {"min_len": [1]}})),
        20
    );
}

#[test]
fn min_len_honours_cjk_opener_setting() {
    // #96927: a 7-char CJK opener streams alone instead of riding behind.
    let cfg = config_with_min_len(serde_json::json!(6));
    assert_eq!(chunker_min_len_from_config(&cfg), 6);
    let mut c = SentenceChunker::from_config(&cfg);
    assert_eq!(
        c.feed("记得，叫团团。"),
        vec!["记得，叫团团。".to_string()]
    );
}

#[test]
fn min_len_floors_at_one() {
    assert_eq!(
        chunker_min_len_from_config(&config_with_min_len(serde_json::json!(0))),
        1
    );
    assert_eq!(
        chunker_min_len_from_config(&config_with_min_len(serde_json::json!(-3))),
        1
    );
}

#[test]
fn min_len_parses_numbers_and_numeric_strings() {
    assert_eq!(
        chunker_min_len_from_config(&config_with_min_len(serde_json::json!("7"))),
        7
    );
    // Python int(6.9) truncates toward zero.
    assert_eq!(
        chunker_min_len_from_config(&config_with_min_len(serde_json::json!(6.9))),
        6
    );
}

// ── Interruption latch ───────────────────────────────────────────────────

#[test]
fn interruption_note_text_is_exact() {
    assert_eq!(
        SPEECH_INTERRUPTED_NOTE,
        "[Note: the user interrupted your previous spoken reply before it finished.]"
    );
}

#[test]
fn latch_pops_and_reports_recent_barge() {
    mark_speech_interrupted();
    assert!(take_speech_interrupted());
    assert!(!take_speech_interrupted()); // one-shot
}

#[test]
fn stale_barge_expires() {
    assert!((INTERRUPT_TTL_S - 120.0).abs() < f64::EPSILON);
    assert!(barge_is_recent(0.0));
    assert!(barge_is_recent(INTERRUPT_TTL_S - 0.001));
    assert!(!barge_is_recent(INTERRUPT_TTL_S));
    assert!(!barge_is_recent(INTERRUPT_TTL_S + 1.0));
}

// ── Registry + resolver ──────────────────────────────────────────────────

#[test]
fn provider_priority_order_is_pinned() {
    assert_eq!(PROVIDER_PRIORITY, &["elevenlabs", "gemini", "openai", "xai"]);
}

#[test]
fn never_swaps_provider_for_streaming() {
    // A registered streamer must NOT be substituted when the user picked
    // another (non-streaming) provider — that would silently change voice.
    let available = |name: &str| name == "elevenlabs";
    assert_eq!(
        resolve_streaming_name("", "edge", None, &available),
        None
    );
    assert_eq!(
        resolve_streaming_name("", "edge", Some("edge"), &available),
        None
    );
}

#[test]
fn pinned_name_is_honoured_when_usable() {
    let available = |name: &str| name == "openai";
    assert_eq!(
        resolve_streaming_name("OpenAI ", "edge", None, &available),
        Some("openai".to_string())
    );
}

#[test]
fn pinned_unknown_never_substitutes() {
    let available = |name: &str| name == "elevenlabs";
    assert_eq!(
        resolve_streaming_name("gemini", "elevenlabs", None, &available),
        None
    );
}

#[test]
fn auto_picks_first_usable_in_priority() {
    let available = |name: &str| matches!(name, "gemini" | "openai");
    assert_eq!(
        resolve_streaming_name("auto", "edge", None, &available),
        Some("gemini".to_string())
    );
}

#[test]
fn auto_falls_back_to_configured_plugin_provider() {
    // No built-in usable: the configured provider streams iff it opted in.
    let available = |name: &str| name == "myplugin";
    assert_eq!(
        resolve_streaming_name("auto", "myplugin", None, &available),
        Some("myplugin".to_string())
    );
    let none = |_: &str| false;
    assert_eq!(resolve_streaming_name("auto", "edge", None, &none), None);
}

#[test]
fn preferred_used_when_no_pin() {
    let available = |_: &str| true;
    assert_eq!(
        resolve_streaming_name("", "edge", Some("xai"), &available),
        Some("xai".to_string())
    );
}

// ── Byte cap ─────────────────────────────────────────────────────────────

#[test]
fn stream_cap_is_16mib() {
    assert_eq!(STREAM_SENTENCE_BYTE_CAP, 16 * 1024 * 1024);
}

#[test]
fn stream_cap_truncates_runaway_upstream() {
    let chunks = vec![vec![0u8; 64], vec![0u8; 64], vec![0u8; 64]];
    let out = cap_chunks(&chunks, 100);
    assert_eq!(out.len(), 1); // 64 ok, 128 > cap → stop
    assert!(out.iter().map(|c| c.len()).sum::<usize>() <= 100);
}

#[test]
fn stream_cap_passes_exact_fit() {
    let chunks = vec![vec![1u8; 50], vec![2u8; 50]];
    assert_eq!(cap_chunks(&chunks, 100), chunks);
}

// ── Sample-rate negotiation (#76466) ──────────────────────────────────────

#[test]
fn explicit_header_wins_over_content_type() {
    assert_eq!(
        sample_rate_from_headers(Some("44100"), Some("audio/L16; rate=16000")),
        Some(44100)
    );
}

#[test]
fn rate_parsed_from_content_type() {
    assert_eq!(
        sample_rate_from_headers(None, Some("audio/L16; rate=16000")),
        Some(16000)
    );
    assert_eq!(sample_rate_from_headers(None, Some("audio/pcm")), None);
    assert_eq!(sample_rate_from_headers(None, None), None);
    assert_eq!(sample_rate_from_headers(Some("bogus"), None), None);
    assert_eq!(sample_rate_from_headers(Some("0"), None), None);
}

#[test]
fn openai_expected_rate_validates_config() {
    assert_eq!(DEFAULT_SAMPLE_RATE, 24000);
    assert_eq!(openai_expected_sample_rate(None), 24000);
    assert_eq!(openai_expected_sample_rate(Some("22050")), 22050);
    assert_eq!(openai_expected_sample_rate(Some(" 44100 ")), 44100);
    // Unparseable or zero config falls back to the default.
    assert_eq!(openai_expected_sample_rate(Some("bogus")), 24000);
    assert_eq!(openai_expected_sample_rate(Some("")), 24000);
    assert_eq!(openai_expected_sample_rate(Some("0")), 24000);
}
