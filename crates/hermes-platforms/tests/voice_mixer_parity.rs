//! Parity for `plugins/platforms/discord/voice_mixer.py` @ `a6d60ed`.
//!
//! Exact assertions from `tests/gateway/test_discord_voice_mixer.py` plus the
//! mixer's frame/fade/duck contract. Checks deferred — agent execution disabled
//! (RULES §0.1).

use hermes_platforms::voice_mixer::{
    synth_ambient_pcm, MixerChild, VoiceMixer, BYTES_PER_MS, CHANNELS, FRAME_LENGTH_MS, FRAME_SIZE,
    SAMPLE_RATE, SILENCE_FRAME,
};

fn peak(frame: &[u8]) -> i16 {
    frame
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| i16::from_le_bytes([pair[0], pair[1]]))
        .fold(0i16, |best, sample| best.max(sample.abs()))
}

fn constant_pcm(value: i16, count: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(count * 2);
    for _ in 0..count {
        out.extend_from_slice(&value.to_le_bytes());
    }
    out
}

#[test]
fn empty_mixer_returns_silence_frames() {
    let mixer = VoiceMixer::default();
    for _ in 0..5 {
        let frame = mixer.read();
        assert_eq!(frame.len(), FRAME_SIZE);
        assert_eq!(frame.as_slice(), SILENCE_FRAME);
    }
}

#[test]
fn raw_pcm_is_not_opus() {
    assert!(!VoiceMixer::default().is_opus());
}

#[test]
fn ambient_loops_and_stays_below_the_configured_gain() {
    let mixer = VoiceMixer::new(0.2, 0.06, 1.0, 400);
    let ambient = synth_ambient_pcm(0.5);
    assert_eq!(ambient.len() % FRAME_SIZE, 0);
    mixer.set_ambient(Some(&ambient), Some(0.2));
    let peaks: Vec<i16> = (0..100).map(|_| peak(&mixer.read())).collect();
    assert!(peaks[10..].iter().any(|p| *p > 0));
    assert!(peaks.iter().copied().max().unwrap_or(0) < 16_383);
}

#[test]
fn frame_geometry_matches_discord_native_pcm() {
    assert_eq!(SAMPLE_RATE, 48_000);
    assert_eq!(CHANNELS, 2);
    assert_eq!(FRAME_LENGTH_MS, 20);
    assert_eq!(FRAME_SIZE, 3840);
    assert_eq!(BYTES_PER_MS, 192);
    assert_eq!(SILENCE_FRAME.len(), FRAME_SIZE);
}

#[test]
fn child_fade_in_pads_and_loops() {
    let pcm = constant_pcm(1000, 100); // 200 bytes -> padded to one 3840-byte frame
    let mut child = MixerChild::new(&pcm, true, 1.0, 40);
    let first = child.read_frame().unwrap();
    assert_eq!(first.len(), FRAME_SIZE / 2);
    assert_eq!(first[0], 500.0f32); // 1/2 of the two-frame fade
    assert_eq!(child.read_frame().unwrap()[0], 1000.0f32);
    for _ in 0..(FRAME_SIZE / pcm.len()) {
        child.read_frame();
    }
    assert!(child.read_frame().is_some()); // looping never finishes
}

#[test]
fn speech_ducks_the_bed_and_stop_speech_releases_it() {
    let mixer = VoiceMixer::default();
    let bed = synth_ambient_pcm(0.5);
    mixer.set_ambient(Some(&bed), Some(0.2));
    assert!(!mixer.speech_active());
    let speech = constant_pcm(12_000, 480);
    mixer.play_speech(&speech, None, 40);
    assert!(mixer.speech_active());
    let frame = mixer.read();
    assert_eq!(frame.len(), FRAME_SIZE);
    mixer.stop_speech();
    assert!(!mixer.speech_active());
    let released = mixer.read();
    assert_eq!(released.len(), FRAME_SIZE);
    assert_ne!(released.as_slice(), SILENCE_FRAME);
}

#[test]
fn cleanup_keeps_the_source_alive_but_silent() {
    let mixer = VoiceMixer::default();
    mixer.set_ambient(Some(&synth_ambient_pcm(0.5)), None);
    mixer.cleanup();
    for _ in 0..3 {
        assert_eq!(mixer.read().as_slice(), SILENCE_FRAME);
    }
}
