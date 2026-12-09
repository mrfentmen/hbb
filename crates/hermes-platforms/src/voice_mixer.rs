//! PARITY: `plugins/platforms/discord/voice_mixer.py` @ `a6d60ed` (225 LOC).
//!
//! Continuous 48 kHz / stereo / s16le PCM mixer: one looping ambient bed plus
//! one-shot speech that ducks the bed, summed clamped to int16 every 20 ms.
//! The Discord AudioSource and asyncio-thread lock are seams; this module owns
//! the frame geometry, fade/duck state and bytes.
//!
//! Divergence: upstream mixes with numpy float32 arrays and synthesises noise
//! with `default_rng(7)`. This crate has no numpy dependency, so it uses f32
//! arithmetic and a deterministic seed-7 generator for the same filtered-noise
//! shape; the exact noise samples differ. Windows WinGet ffmpeg discovery is
//! also left to `FFMPEG_PATH`/`PATH`. No code is executed by the agent.
//!
//! Checks deferred — agent execution disabled (RULES §0.1).

use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub const SAMPLE_RATE: usize = 48_000;
pub const CHANNELS: usize = 2;
pub const SAMPLE_WIDTH: usize = 2;
pub const FRAME_LENGTH_MS: usize = 20;
pub const SAMPLES_PER_FRAME: usize = SAMPLE_RATE * FRAME_LENGTH_MS / 1000;
pub const FRAME_SIZE: usize = SAMPLES_PER_FRAME * CHANNELS * SAMPLE_WIDTH;
pub const BYTES_PER_MS: usize = SAMPLE_RATE * CHANNELS * SAMPLE_WIDTH / 1000;
pub const SILENCE_FRAME: &[u8] = &[0u8; FRAME_SIZE];

/// One PCM stream feeding the mixer, with per-child gain and linear fade-in.
pub struct MixerChild {
    pcm: Vec<u8>,
    pos: usize,
    looping: bool,
    gain: f32,
    fade_frames: usize,
    fade_done: usize,
    finished: bool,
}

impl MixerChild {
    pub fn new(pcm: &[u8], looping: bool, gain: f32, fade_in_ms: usize) -> Self {
        let mut padded = pcm.to_vec();
        let padding = (FRAME_SIZE - padded.len() % FRAME_SIZE) % FRAME_SIZE;
        padded.resize(padded.len() + padding, 0);
        Self {
            pcm: padded,
            pos: 0,
            looping,
            gain,
            fade_frames: fade_in_ms / FRAME_LENGTH_MS,
            fade_done: 0,
            finished: false,
        }
    }

    /// Next 20 ms frame as float samples, or `None` when the child is done.
    pub fn read_frame(&mut self) -> Option<Vec<f32>> {
        if self.finished {
            return None;
        }
        if self.pos >= self.pcm.len() {
            if self.looping && !self.pcm.is_empty() {
                self.pos = 0;
            } else {
                self.finished = true;
                return None;
            }
        }
        let chunk = &self.pcm[self.pos..self.pos + FRAME_SIZE];
        self.pos += FRAME_SIZE;
        let mut samples = Vec::with_capacity(SAMPLES_PER_FRAME * CHANNELS);
        for pair in chunk.as_chunks::<SAMPLE_WIDTH>().0 {
            let value = i16::from_le_bytes([pair[0], pair[1]]);
            samples.push(value as f32);
        }
        let mut gain = self.gain;
        if self.fade_frames > 0 && self.fade_done < self.fade_frames {
            self.fade_done += 1;
            gain *= self.fade_done as f32 / self.fade_frames as f32;
        }
        if gain != 1.0 {
            for sample in &mut samples {
                *sample *= gain;
            }
        }
        Some(samples)
    }
}

#[derive(Default)]
struct MixerState {
    ambient: Option<MixerChild>,
    speech: Vec<MixerChild>,
    ambient_gain: f32,
    duck_gain: f32,
    speech_gain: f32,
    duck_release_frames: usize,
    duck_release_left: usize,
    closed: bool,
    speech_active: bool,
}

/// The `discord.AudioSource` replacement: never returns an empty frame, so
/// discord.py keeps draining it for the lifetime of the connection.
pub struct VoiceMixer {
    state: Mutex<MixerState>,
}

impl Default for VoiceMixer {
    fn default() -> Self {
        Self::new(0.18, 0.06, 1.0, 400)
    }
}

impl VoiceMixer {
    pub fn new(
        ambient_gain: f32,
        duck_gain: f32,
        speech_gain: f32,
        duck_release_ms: usize,
    ) -> Self {
        Self {
            state: Mutex::new(MixerState {
                ambient_gain,
                duck_gain,
                speech_gain,
                duck_release_frames: (duck_release_ms / FRAME_LENGTH_MS).max(1),
                ..MixerState::default()
            }),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, MixerState> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn is_opus(&self) -> bool {
        false
    }

    /// Install or clear the looping ambient bed.
    pub fn set_ambient(&self, pcm: Option<&[u8]>, gain: Option<f32>) {
        let mut state = self.lock();
        if let Some(gain) = gain {
            state.ambient_gain = gain;
        }
        let Some(pcm) = pcm.filter(|pcm| !pcm.is_empty()) else {
            state.ambient = None;
            return;
        };
        let gain_now = if state.speech_active {
            state.duck_gain
        } else {
            state.ambient_gain
        };
        state.ambient = Some(MixerChild::new(pcm, true, gain_now, 200));
    }

    /// Layer a one-shot speech clip over the ambient bed and duck the bed.
    pub fn play_speech(&self, pcm: &[u8], gain: Option<f32>, fade_in_ms: usize) {
        if pcm.is_empty() {
            return;
        }
        let mut state = self.lock();
        let child_gain = gain.unwrap_or(state.speech_gain);
        state
            .speech
            .push(MixerChild::new(pcm, false, child_gain, fade_in_ms));
        state.speech_active = true;
        state.duck_release_left = 0;
        let duck_gain = state.duck_gain;
        if let Some(ambient) = state.ambient.as_mut() {
            ambient.gain = duck_gain;
        }
    }

    pub fn speech_active(&self) -> bool {
        self.lock().speech_active
    }

    /// Drop in-flight speech and start ramping the ambient gain back up.
    pub fn stop_speech(&self) {
        let mut state = self.lock();
        state.speech.clear();
        state.speech_active = false;
        state.duck_release_left = state.duck_release_frames;
    }

    /// One 20 ms mixed frame, always `FRAME_SIZE` bytes.
    pub fn read(&self) -> Vec<u8> {
        let mut state = self.lock();
        if state.closed {
            return SILENCE_FRAME.to_vec();
        }
        let mut acc: Option<Vec<f32>> = None;
        if !state.speech.is_empty() {
            let mut still_live = Vec::new();
            for mut child in std::mem::take(&mut state.speech) {
                if let Some(frame) = child.read_frame() {
                    acc = Some(match acc {
                        None => frame,
                        Some(mixed) => mixed.into_iter().zip(frame).map(|(a, b)| a + b).collect(),
                    });
                    still_live.push(child);
                }
            }
            state.speech = still_live;
            if state.speech.is_empty() && state.speech_active {
                state.speech_active = false;
                state.duck_release_left = state.duck_release_frames;
            }
        }
        let mut next_gain = None;
        if state.ambient.is_some() {
            if state.duck_release_left > 0 && !state.speech_active {
                state.duck_release_left -= 1;
                let frac = 1.0 - state.duck_release_left as f32 / state.duck_release_frames as f32;
                next_gain = Some(state.duck_gain + (state.ambient_gain - state.duck_gain) * frac);
            } else if !state.speech_active && state.duck_release_left == 0 {
                next_gain = Some(state.ambient_gain);
            }
        }
        if let Some(ambient) = state.ambient.as_mut() {
            if let Some(gain) = next_gain {
                ambient.gain = gain;
            }
            if let Some(frame) = ambient.read_frame() {
                acc = Some(match acc {
                    None => frame,
                    Some(mixed) => mixed.into_iter().zip(frame).map(|(a, b)| a + b).collect(),
                });
            }
        }
        let Some(samples) = acc else {
            return SILENCE_FRAME.to_vec();
        };
        let mut out = Vec::with_capacity(FRAME_SIZE);
        for sample in samples {
            let clipped = sample.clamp(-32768.0, 32767.0) as i16;
            out.extend_from_slice(&clipped.to_le_bytes());
        }
        out
    }

    pub fn cleanup(&self) {
        let mut state = self.lock();
        state.closed = true;
        state.ambient = None;
        state.speech.clear();
    }
}

fn ffmpeg_executable() -> String {
    std::env::var("FFMPEG_PATH")
        .ok()
        .map(|path| path.trim().to_string())
        .filter(|path| !path.is_empty())
        .unwrap_or_else(|| "ffmpeg".to_string())
}

/// Decode any audio file to 48 kHz / stereo / s16le PCM via ffmpeg; `None` on
/// failure (timeout, missing executable or non-zero exit).
pub fn decode_to_pcm(path: &str, timeout: Duration) -> Option<Vec<u8>> {
    let rate = SAMPLE_RATE.to_string();
    let channels = CHANNELS.to_string();
    let mut child = Command::new(ffmpeg_executable())
        .args([
            "-y",
            "-loglevel",
            "error",
            "-i",
            path,
            "-f",
            "s16le",
            "-ar",
            rate.as_str(),
            "-ac",
            channels.as_str(),
            "pipe:1",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| eprintln!("[Discord] decode_to_pcm failed for {path}: {error}"))
        .ok()?;
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => {
                let output = child.wait_with_output().ok()?;
                if !output.status.success() {
                    let stderr = String::from_utf8_lossy(&output.stderr);
                    eprintln!(
                        "[Discord] ffmpeg decode failed for {path} (rc={}): {}",
                        output.status.code().unwrap_or(-1),
                        stderr.chars().take(200).collect::<String>()
                    );
                    return None;
                }
                return (!output.stdout.is_empty()).then_some(output.stdout);
            }
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(10)),
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                eprintln!("[Discord] decode_to_pcm timed out for {path}");
                return None;
            }
            Err(error) => {
                eprintln!("[Discord] decode_to_pcm failed for {path}: {error}");
                let _ = child.kill();
                return None;
            }
        }
    }
}

fn whole_cycle_frequency(target: f64, seconds: f64) -> f64 {
    (target * seconds).round().max(1.0) / seconds
}

fn standard_normal(state: &mut u64) -> f64 {
    let mut uniform = || {
        *state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (*state >> 11) as f64 / (1u64 << 53) as f64
    };
    let u1 = uniform().max(f64::MIN_POSITIVE);
    let u2 = uniform();
    (-2.0 * u1.ln()).sqrt() * (std::f64::consts::TAU * u2).cos()
}

/// A subtle looping bed: two detuned sine partials with a slow tremolo plus
/// filtered noise, normalised to a modest peak and duplicated mono -> stereo.
pub fn synth_ambient_pcm(seconds: f64) -> Vec<u8> {
    let n = (SAMPLE_RATE as f64 * seconds) as usize;
    if n == 0 {
        return Vec::new();
    }
    let f1 = whole_cycle_frequency(110.0, seconds);
    let f2 = whole_cycle_frequency(110.5, seconds);
    let trem = whole_cycle_frequency(0.5, seconds);
    let mut signal = Vec::with_capacity(n);
    let mut rng = 7u64;
    let mut noise = Vec::with_capacity(n);
    for i in 0..n {
        let time = i as f64 / SAMPLE_RATE as f64;
        let pad = 0.55 * (std::f64::consts::TAU * f1 * time).sin()
            + 0.45 * (std::f64::consts::TAU * f2 * time).sin();
        let tremolo = 0.6 + 0.4 * (0.5 * (1.0 + (std::f64::consts::TAU * trem * time).sin()));
        signal.push(pad * tremolo);
        noise.push(standard_normal(&mut rng));
    }
    // np.convolve(noise, ones(64)/64, mode="same"): window [i-32, i+31].
    let mut filtered = vec![0.0f64; n];
    for (i, slot) in filtered.iter_mut().enumerate() {
        let sum: f64 = noise
            .iter()
            .take((i + 31).min(n - 1) + 1)
            .skip(i.saturating_sub(32))
            .sum();
        *slot = sum / 64.0;
    }
    let mut peak = 0.0f64;
    for i in 0..n {
        signal[i] += 0.08 * filtered[i];
        peak = peak.max(signal[i].abs());
    }
    if peak == 0.0 {
        peak = 1.0;
    }
    let mut out = Vec::with_capacity(n * CHANNELS * SAMPLE_WIDTH);
    for value in signal {
        let mono = ((value / peak) * 0.5 * 32767.0) as i16;
        let bytes = mono.to_le_bytes();
        out.extend_from_slice(&bytes);
        out.extend_from_slice(&bytes);
    }
    out
}
