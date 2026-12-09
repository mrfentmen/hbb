//! Parity for `plugins/platforms/discord/adapter_media.py` @ `a6d60ed`.
//!
//! Mirrors `tests/gateway/test_discord_send.py` (upload-limit floor, oversized preflight,
//! image-batch skip) and `tests/gateway/test_discord_audio_delivery.py` (Ogg/Opus duration from
//! page granules, native voice payload, plain named attachment). No network and no non-loopback
//! URL literals; file I/O is confined to a per-test temp path. Executable checks deferred to CI.

use hermes_platforms::discord_adapter_media::{
    ogg_opus_duration, plan_local_images, plan_voice, preflight_upload, reply_message_count,
    upload_limit_bytes, LocalImage, VoicePlan, DISCORD_DEFAULT_UPLOAD_LIMIT_BYTES,
};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

static NEXT_FILE: AtomicUsize = AtomicUsize::new(0);

struct TempFile {
    dir: PathBuf,
    path: PathBuf,
}

impl TempFile {
    fn new(name: &str, data: &[u8]) -> Self {
        // A per-test directory keeps the real basename intact: the plain-audio branch must
        // preserve the caller's filename, not a uniquifier added by the test helper.
        let dir = std::env::temp_dir().join(format!(
            "discord_media_{}_{}",
            std::process::id(),
            NEXT_FILE.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).expect("test directory");
        let path = dir.join(name);
        std::fs::write(&path, data).expect("test file");
        Self { dir, path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
        let _ = std::fs::remove_dir(&self.dir);
    }
}

/// Minimal Ogg/Opus stream: an OpusHead page and a final page whose granule ends the audio.
fn page(header_type: u8, granule: i64, seq: u32, packet: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(b"OggS");
    out.push(0);
    out.push(header_type);
    out.extend_from_slice(&granule.to_le_bytes());
    out.extend_from_slice(&1u32.to_le_bytes());
    out.extend_from_slice(&seq.to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    out.push(1);
    out.push(packet.len() as u8);
    out.extend_from_slice(packet);
    out
}

fn ogg_opus(seconds: f64, pre_skip: u16, last_packet: &[u8]) -> Vec<u8> {
    let mut head = Vec::new();
    head.extend_from_slice(b"OpusHead");
    head.extend_from_slice(&[1, 1]);
    head.extend_from_slice(&pre_skip.to_le_bytes());
    head.extend_from_slice(&48_000u32.to_le_bytes());
    head.extend_from_slice(&[0; 3]);
    let mut stream = page(2, 0, 0, &head);
    stream.extend(page(
        4,
        (seconds * 48_000.0) as i64 + pre_skip as i64,
        1,
        last_packet,
    ));
    stream
}

#[test]
fn ogg_opus_duration_reads_page_granules_not_embedded_byte_runs() {
    assert_eq!(
        ogg_opus_duration(&ogg_opus(3.0, 312, &[0xfc; 8])),
        Some(3.0)
    );
    assert_eq!(
        ogg_opus_duration(&ogg_opus(
            2.5,
            312,
            b"\xfcOggS\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00"
        )),
        Some(2.5)
    );
    assert_eq!(ogg_opus_duration(b"ID3\x04\x00\x00\x00\x00"), None);
    assert_eq!(ogg_opus_duration(b"OggS"), None);
}

#[test]
fn upload_limit_floors_a_stale_guild_constant() {
    let mib = 1024 * 1024;
    assert_eq!(upload_limit_bytes(Some(50 * mib)), 50 * mib);
    assert_eq!(
        upload_limit_bytes(Some(10 * mib)),
        DISCORD_DEFAULT_UPLOAD_LIMIT_BYTES
    );
    assert_eq!(upload_limit_bytes(None), DISCORD_DEFAULT_UPLOAD_LIMIT_BYTES);
    assert_eq!(
        upload_limit_bytes(Some(0)),
        DISCORD_DEFAULT_UPLOAD_LIMIT_BYTES
    );
    assert_eq!(reply_message_count(2_000, 2_000), 1);
    assert_eq!(reply_message_count(2_001, 2_000), 2);
}

#[test]
fn oversized_preflight_names_the_size_and_the_channel_limit() {
    let reject = preflight_upload(
        DISCORD_DEFAULT_UPLOAD_LIMIT_BYTES + 1,
        "clip.mp4",
        DISCORD_DEFAULT_UPLOAD_LIMIT_BYTES,
    )
    .expect("a file one byte over the cap is rejected");
    assert!(
        reject.error.contains("clip.mp4 is 20.0 MB (limit 20 MB)"),
        "{}",
        reject.error
    );
    assert!(reject.notice.contains("Could not attach") && reject.notice.contains("clip.mp4"));
    assert!(reject.notice.contains("exceeds"));
    assert_eq!(
        preflight_upload(
            DISCORD_DEFAULT_UPLOAD_LIMIT_BYTES,
            "ok.mp4",
            DISCORD_DEFAULT_UPLOAD_LIMIT_BYTES
        ),
        None
    );
}

#[test]
fn voice_delivery_uses_real_duration_or_a_named_attachment() {
    let opus = TempFile::new("reply.ogg", &ogg_opus(3.0, 312, &[0xfc; 8]));
    let voice = match plan_voice(None, opus.path(), None, |_| None).expect("voice") {
        VoicePlan::Voice(voice) => voice,
        VoicePlan::Attachment { .. } => panic!("Ogg/Opus with voice intent is a voice message"),
    };
    assert_eq!(voice.duration_secs, 3.0);
    assert_eq!(voice.data, std::fs::read(opus.path()).unwrap());

    let payload: Value = serde_json::from_str(&voice.json()).unwrap();
    assert_eq!(payload["flags"], 8192);
    assert_eq!(payload["attachments"][0]["id"], "0");
    assert_eq!(payload["attachments"][0]["filename"], "voice-message.ogg");
    assert_eq!(payload["attachments"][0]["duration_secs"], 3.0);
    assert_eq!(
        payload["attachments"][0]["waveform"]
            .as_str()
            .unwrap()
            .len(),
        344
    );
    assert!(payload.get("message_reference").is_none());

    let mp3 = TempFile::new("spoken.mp3", b"ID3\x04\x00\x00\x00\x00");
    let filename = match plan_voice(Some(true), mp3.path(), None, |_| None).unwrap() {
        VoicePlan::Attachment { filename, .. } => filename,
        VoicePlan::Voice(_) => panic!("no transcode means a plain attachment"),
    };
    assert_eq!(filename, "spoken.mp3");
    let filename = match plan_voice(Some(false), mp3.path(), None, |_| {
        panic!("plain audio never transcodes")
    })
    .unwrap()
    {
        VoicePlan::Attachment { filename, .. } => filename,
        VoicePlan::Voice(_) => panic!("is_voice=false is a named attachment"),
    };
    assert_eq!(filename, "spoken.mp3");

    let converted = ogg_opus(2.5, 312, &[0xfc; 8]);
    let voice = match plan_voice(Some(true), mp3.path(), Some("42"), |_| {
        Some(converted.clone())
    })
    .unwrap()
    {
        VoicePlan::Voice(voice) => voice,
        VoicePlan::Attachment { .. } => panic!("a transcode into Ogg/Opus is a voice message"),
    };
    assert_eq!(voice.duration_secs, 2.5);
    let payload: Value = serde_json::from_str(&voice.json()).unwrap();
    assert_eq!(payload["message_reference"]["message_id"], "42");
}

#[test]
fn image_batch_skips_an_oversized_sibling_without_dropping_the_rest() {
    let small = PathBuf::from("small.png");
    let big = PathBuf::from("big.png");
    let plan = plan_local_images(
        &[
            LocalImage {
                path: small.clone(),
                size: 2,
            },
            LocalImage {
                path: big.clone(),
                size: DISCORD_DEFAULT_UPLOAD_LIMIT_BYTES + 1,
            },
        ],
        DISCORD_DEFAULT_UPLOAD_LIMIT_BYTES,
    );
    assert_eq!(plan.accepted, vec![small]);
    assert_eq!(plan.skipped.len(), 1);
    assert!(plan.skipped[0].contains("big.png") && plan.skipped[0].contains("exceeds"));

    let all_big = plan_local_images(
        &[LocalImage {
            path: big,
            size: DISCORD_DEFAULT_UPLOAD_LIMIT_BYTES + 1,
        }],
        DISCORD_DEFAULT_UPLOAD_LIMIT_BYTES,
    );
    assert!(all_big.accepted.is_empty());
    assert_eq!(all_big.skipped.len(), 1);
}
