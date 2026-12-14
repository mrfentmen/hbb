//! Parity oracles for the presenter-video preflight check, mirroring
//! `optional-skills/creative/ai-presenter-video/scripts/preflight.py`
//! @ `a6d60ed` (177 LOC, code-derived: no dedicated upstream test module).
//!
//! Evidence tier: unit + temp-dir integration (filesystem + injected ffprobe
//! doubles, no real `ffprobe` binary, no network).
//!
//! Command (deferred — agent execution disabled):
//! `cargo test -p hermes-tools --test parity_ai_preflight`

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use hermes_tools::ai_preflight::{
    EXIT_ERROR, EXIT_OK, EXIT_USAGE, EXIT_VALIDATION, FFPROBE_MISSING_MESSAGE, USAGE_MESSAGE,
    argv_job_path, check_creative, check_input, check_manual, clear_test_seams, expand_and_resolve,
    ffprobe_lookup, is_truthy, job_missing_message, presenter_image_findings, probe,
    py_str_field, require_file, run_preflight, set_ffprobe_override_for_test,
    set_probe_hook_for_test, voice_sample_findings, write_atomic, SetupError,
};
use serde_json::{Value, json};

static TEST_LOCK: Mutex<()> = Mutex::new(());

fn lock() -> std::sync::MutexGuard<'static, ()> {
    TEST_LOCK.lock().unwrap()
}

fn video_probe(width: i64, height: i64) -> Value {
    json!({
        "streams": [
            {"index": 0, "codec_type": "video", "codec_name": "png",
             "width": width, "height": height}
        ],
        "format": {"duration": "1.000", "size": "100", "bit_rate": "800"}
    })
}

fn audio_probe(duration: &str) -> Value {
    json!({
        "streams": [
            {"index": 0, "codec_type": "audio", "codec_name": "pcm_s16le",
             "sample_rate": "44100", "channels": 1}
        ],
        "format": {"duration": duration, "size": "100", "bit_rate": "800"}
    })
}

fn input_with(presenter: &str, voice: &str) -> Value {
    json!({
        "topic": "hello",
        "script_path": "",
        "presenter_image": presenter,
        "voice_sample": voice,
        "supporting_media": [],
        "rights_confirmed": true,
        "adult_presenter_confirmed": true,
        "remote_upload_approved": true,
        "voice_clone_approved": true,
    })
}

fn good_job(input: Value) -> Value {
    json!({
        "input": input,
        "manual_input_review": {
            "image_viewed": true,
            "single_clear_face": true,
            "image_has_no_unwanted_text": true,
            "voice_sample_listened": true,
            "single_clear_speaker": true
        },
        "creative": {"duration_target_s": 60, "width": 1080, "height": 1920, "fps": 30},
    })
}

fn write_job(dir: &Path, job: &Value) -> PathBuf {
    let path = dir.join("job.json");
    std::fs::write(&path, serde_json::to_string_pretty(job).unwrap() + "\n").unwrap();
    path
}

// --- constants ------------------------------------------------------------

#[test]
fn usage_and_exit_codes_match_upstream() {
    assert_eq!(
        USAGE_MESSAGE,
        "Usage: preflight.py ~/Videos/my-presenter-video/job.json"
    );
    assert_eq!(FFPROBE_MISSING_MESSAGE, "ERROR: ffprobe is required");
    assert_eq!(EXIT_USAGE, 64);
    assert_eq!(EXIT_ERROR, 2);
    assert_eq!(EXIT_VALIDATION, 1);
    assert_eq!(EXIT_OK, 0);
}

#[test]
fn argv_guard_matches_main_len_check() {
    assert_eq!(
        argv_job_path(&[]).unwrap_err(),
        (USAGE_MESSAGE.to_string(), 64)
    );
    assert_eq!(
        argv_job_path(&["a".to_string(), "b".to_string()]).unwrap_err(),
        (USAGE_MESSAGE.to_string(), 64)
    );
    let resolved = argv_job_path(&["job.json".to_string()]).unwrap();
    assert!(resolved.is_absolute());
}

#[test]
fn job_missing_message_names_resolved_path() {
    let path = PathBuf::from("/tmp/my-presenter-video/job.json");
    assert_eq!(
        job_missing_message(&path),
        "ERROR: job manifest does not exist: /tmp/my-presenter-video/job.json"
    );
}

// --- require_file ----------------------------------------------------------

#[test]
fn require_file_empty_is_missing() {
    let mut errors = Vec::new();
    assert!(require_file("", "script", &mut errors).is_none());
    assert_eq!(errors, vec!["missing script".to_string()]);
}

#[test]
fn require_file_missing_path_reports_resolved() {
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("nope.png");
    let mut errors = Vec::new();
    assert!(require_file(
        missing.to_str().unwrap(),
        "presenter image",
        &mut errors
    )
    .is_none());
    assert_eq!(errors.len(), 1);
    assert!(errors[0].starts_with("presenter image is not a file: "));
    assert!(errors[0].contains("nope.png"));
}

#[test]
fn require_file_ok_returns_resolved_file() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("script.md");
    std::fs::write(&file, "hello").unwrap();
    let mut errors = Vec::new();
    let out = require_file(file.to_str().unwrap(), "script", &mut errors).unwrap();
    assert!(errors.is_empty());
    assert_eq!(out, std::fs::canonicalize(&file).unwrap());
}

// --- write_atomic -----------------------------------------------------------

#[test]
fn write_atomic_round_trips_without_staging_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("preflight.json");
    write_atomic(&path, "{\"ok\":true}\n").unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "{\"ok\":true}\n");
    assert!(!dir.path().join("preflight.json.tmp").exists());
    write_atomic(&path, "{\"ok\":false}\n").unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "{\"ok\":false}\n");
    assert!(!dir.path().join("preflight.json.tmp").exists());
}

// --- expand_and_resolve ------------------------------------------------------

#[test]
fn expand_and_resolve_keeps_missing_tail() {
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("qa").join("reports").join("preflight.json");
    let resolved = expand_and_resolve(missing.to_str().unwrap());
    assert!(resolved.to_string_lossy().ends_with("qa/reports/preflight.json"));
}

// --- truthiness + str --------------------------------------------------------

#[test]
fn python_truthiness_matches_script_ors() {
    assert!(!is_truthy(None));
    assert!(!is_truthy(Some(&Value::Null)));
    assert!(!is_truthy(Some(&json!(false))));
    assert!(is_truthy(Some(&json!(true))));
    assert!(!is_truthy(Some(&json!(0))));
    assert!(!is_truthy(Some(&json!(0.0))));
    assert!(is_truthy(Some(&json!(1))));
    assert!(!is_truthy(Some(&json!(""))));
    assert!(is_truthy(Some(&json!("x"))));
    assert!(!is_truthy(Some(&json!([]))));
    assert!(!is_truthy(Some(&json!({}))));
    assert!(is_truthy(Some(&json!([1]))));
}

#[test]
fn py_str_field_uses_python_spellings() {
    let obj = json!({"a": "x", "b": true, "c": false, "d": null, "e": 7});
    assert_eq!(py_str_field(&obj, "missing"), "");
    assert_eq!(py_str_field(&obj, "a"), "x");
    assert_eq!(py_str_field(&obj, "b"), "True");
    assert_eq!(py_str_field(&obj, "c"), "False");
    assert_eq!(py_str_field(&obj, "d"), "None");
    assert_eq!(py_str_field(&obj, "e"), "7");
}

// --- presenter findings -------------------------------------------------------

#[test]
fn presenter_requires_video_stream() {
    let probe = json!({"streams": [{"codec_type": "audio"}]});
    assert_eq!(
        presenter_image_findings(&probe).unwrap_err(),
        "presenter image has no decodable image/video stream"
    );
    let empty = json!({});
    assert_eq!(
        presenter_image_findings(&empty).unwrap_err(),
        "presenter image has no decodable image/video stream"
    );
}

#[test]
fn presenter_low_resolution_warns_on_min_side() {
    assert_eq!(
        presenter_image_findings(&video_probe(1920, 1080)).unwrap(),
        None
    );
    assert_eq!(
        presenter_image_findings(&video_probe(400, 900)).unwrap(),
        Some("presenter image is low resolution: 400x900".to_string())
    );
}

// --- voice findings ------------------------------------------------------------

#[test]
fn voice_requires_audio_stream() {
    let probe = json!({"streams": [{"codec_type": "video"}]});
    assert_eq!(
        voice_sample_findings(&probe).unwrap_err(),
        "voice sample has no audio stream"
    );
}

#[test]
fn voice_short_and_long_thresholds() {
    assert_eq!(
        voice_sample_findings(&audio_probe("10.0")).unwrap(),
        Vec::<String>::new()
    );
    assert_eq!(
        voice_sample_findings(&audio_probe("2.5")).unwrap(),
        vec!["voice sample is short: 2.500s".to_string()]
    );
    assert_eq!(
        voice_sample_findings(&audio_probe("61.25")).unwrap(),
        vec!["voice sample is unusually long: 61.250s".to_string()]
    );
}

#[test]
fn voice_bad_duration_is_decode_error() {
    let probe = json!({
        "streams": [{"codec_type": "audio"}],
        "format": {"duration": "abc"}
    });
    assert!(voice_sample_findings(&probe).is_err());
}

// --- creative + manual ----------------------------------------------------------

#[test]
fn creative_accepts_valid_combo() {
    let mut errors = Vec::new();
    check_creative(
        &json!({"duration_target_s": 60, "width": 1080, "height": 1920, "fps": 30}),
        &mut errors,
    );
    assert!(errors.is_empty());
}

#[test]
fn creative_rejects_each_bad_field() {
    let mut errors = Vec::new();
    check_creative(
        &json!({"duration_target_s": 4, "width": 1080, "height": 1920, "fps": 30}),
        &mut errors,
    );
    assert!(errors.contains(
        &"creative.duration_target_s must be between 5 and 1800".to_string()
    ));

    let mut errors = Vec::new();
    check_creative(
        &json!({"duration_target_s": 60, "width": 100, "height": 100, "fps": 30}),
        &mut errors,
    );
    assert!(errors.contains(
        &"creative width/height must be between 256 and 7680".to_string()
    ));

    let mut errors = Vec::new();
    check_creative(
        &json!({"duration_target_s": 60, "width": 1080, "height": 1920, "fps": 29}),
        &mut errors,
    );
    assert!(
        errors.contains(&"creative.fps must be one of 24, 25, 30, 50, or 60".to_string())
    );
}

#[test]
fn manual_gates_voice_flags_only_with_sample() {
    let job = json!({"manual_input_review": {
        "image_viewed": true, "single_clear_face": true,
        "image_has_no_unwanted_text": true,
    }});
    let mut errors = Vec::new();
    check_manual(&job, false, &mut errors);
    assert!(errors.is_empty());

    let mut errors = Vec::new();
    check_manual(&job, true, &mut errors);
    assert_eq!(errors.len(), 2);
    assert!(errors.contains(
        &"manual_input_review.voice_sample_listened must be true".to_string()
    ));
    assert!(errors
        .contains(&"manual_input_review.single_clear_speaker must be true".to_string()));
}

// --- probe seam ------------------------------------------------------------------

#[test]
fn probe_hook_drives_check_input_errors() {
    let _guard = lock();
    clear_test_seams();
    set_ffprobe_override_for_test(Some(Some(PathBuf::from("/usr/bin/ffprobe"))));
    set_probe_hook_for_test(Some(Arc::new(|_| {
        Err(hermes_tools::ai_preflight::ProbeError::Exit(
            1,
            "boom".to_string(),
        ))
    })));

    let dir = tempfile::tempdir().unwrap();
    let image = dir.path().join("presenter.png");
    std::fs::write(&image, "x").unwrap();
    let input = json!({
        "topic": "t", "script_path": "", "presenter_image": image.to_str().unwrap(),
        "voice_sample": "", "supporting_media": [],
        "rights_confirmed": true, "adult_presenter_confirmed": true,
        "remote_upload_approved": true,
    });
    let mut errors = Vec::new();
    let mut blockers = Vec::new();
    let mut warnings = Vec::new();
    let mut media = serde_json::Map::new();
    check_input(&input, &mut errors, &mut blockers, &mut warnings, &mut media);
    assert!(errors.iter().any(|e| e
        .starts_with("could not decode presenter image: ffprobe exited with status 1")));
    clear_test_seams();
}

#[test]
fn probe_fn_uses_hook_result() {
    let _guard = lock();
    clear_test_seams();
    set_probe_hook_for_test(Some(Arc::new(|_| Ok(video_probe(64, 64)))));
    let out = probe(Path::new("/nonexistent.png")).unwrap();
    assert_eq!(out, video_probe(64, 64));
    clear_test_seams();
}

// --- run_preflight ---------------------------------------------------------------

fn install_good_hook() {
    set_ffprobe_override_for_test(Some(Some(PathBuf::from("/usr/bin/ffprobe"))));
    set_probe_hook_for_test(Some(Arc::new(|path: &Path| {
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if name.contains("presenter") {
            Ok(video_probe(1080, 1920))
        } else if name.contains("voice") {
            Ok(audio_probe("10.0"))
        } else {
            Ok(video_probe(640, 640))
        }
    })));
}

#[test]
fn run_preflight_success_writes_report_and_updates_job() {
    let _guard = lock();
    clear_test_seams();
    install_good_hook();

    let dir = tempfile::tempdir().unwrap();
    let presenter = dir.path().join("presenter.png");
    let voice = dir.path().join("voice.wav");
    let support = dir.path().join("clip.mp4");
    for file in [&presenter, &voice, &support] {
        std::fs::write(file, "bytes").unwrap();
    }
    let mut input = input_with(
        presenter.to_str().unwrap(),
        voice.to_str().unwrap(),
    );
    input["supporting_media"] = json!([support.to_str().unwrap()]);
    let job_path = write_job(dir.path(), &good_job(input));

    let out = run_preflight(&job_path).unwrap();
    assert_eq!(out.exit_code, 0);
    assert_eq!(out.report["ok"], json!(true));
    assert_eq!(out.report["remote_ready"], json!(true));
    assert_eq!(out.report["job"], json!("job.json"));
    assert!(out.report["errors"].as_array().unwrap().is_empty());
    assert!(out.report["remote_blockers"].as_array().unwrap().is_empty());
    assert_eq!(
        out.report["media"]["supporting_media"].as_array().unwrap().len(),
        1
    );
    assert_eq!(
        out.report["media"]["supporting_media"][0]["file"],
        json!("clip.mp4")
    );

    let report_path = dir.path().join("qa").join("reports").join("preflight.json");
    assert!(report_path.is_file());
    let on_disk: Value =
        serde_json::from_str(&std::fs::read_to_string(&report_path).unwrap()).unwrap();
    assert_eq!(on_disk, out.report);

    let job: Value =
        serde_json::from_str(&std::fs::read_to_string(&job_path).unwrap()).unwrap();
    assert_eq!(job["qa"]["preflight_report"], json!("qa/reports/preflight.json"));
    clear_test_seams();
}

#[test]
fn run_preflight_errors_exit_1_and_remote_not_ready() {
    let _guard = lock();
    clear_test_seams();
    install_good_hook();

    let dir = tempfile::tempdir().unwrap();
    let presenter = dir.path().join("presenter.png");
    std::fs::write(&presenter, "bytes").unwrap();
    let input = json!({
        "topic": "", "script_path": "",
        "presenter_image": presenter.to_str().unwrap(),
        "voice_sample": "",
        "supporting_media": [],
        "rights_confirmed": false,
        "adult_presenter_confirmed": false,
        "remote_upload_approved": false,
    });
    let mut job = good_job(input);
    job["manual_input_review"] = json!({});
    job["creative"] = json!({"duration_target_s": 1, "width": 10, "height": 10, "fps": 7});
    let job_path = write_job(dir.path(), &job);

    let out = run_preflight(&job_path).unwrap();
    assert_eq!(out.exit_code, 1);
    assert_eq!(out.report["ok"], json!(false));
    assert_eq!(out.report["remote_ready"], json!(false));
    let errors = out.report["errors"].as_array().unwrap();
    assert!(errors.iter().any(|e| e == "topic or script_path is required"));
    assert!(errors.iter().any(|e| e
        == "creative.duration_target_s must be between 5 and 1800"));
    assert!(errors
        .iter()
        .any(|e| e == "creative width/height must be between 256 and 7680"));
    assert!(errors
        .iter()
        .any(|e| e == "creative.fps must be one of 24, 25, 30, 50, or 60"));
    let blockers = out.report["remote_blockers"].as_array().unwrap();
    assert_eq!(blockers.len(), 3);
    clear_test_seams();
}

#[test]
fn run_preflight_requires_ffprobe_and_manifest() {
    let _guard = lock();
    clear_test_seams();
    set_ffprobe_override_for_test(Some(None));
    let dir = tempfile::tempdir().unwrap();
    let job_path = dir.path().join("job.json");
    std::fs::write(&job_path, "{}").unwrap();
    assert_eq!(
        run_preflight(&job_path).unwrap_err(),
        SetupError::MissingFfprobe
    );

    set_ffprobe_override_for_test(Some(Some(PathBuf::from("/usr/bin/ffprobe"))));
    let missing = dir.path().join("absent.json");
    let err = run_preflight(&missing).unwrap_err();
    assert!(matches!(err, SetupError::MissingJob(_)));
    assert!(err.to_string().starts_with("ERROR: job manifest does not exist: "));
    clear_test_seams();
}

#[test]
fn run_preflight_rejects_invalid_job_json() {
    let _guard = lock();
    clear_test_seams();
    set_ffprobe_override_for_test(Some(Some(PathBuf::from("/usr/bin/ffprobe"))));
    let dir = tempfile::tempdir().unwrap();
    let job_path = dir.path().join("job.json");
    std::fs::write(&job_path, "{not json").unwrap();
    assert!(matches!(
        run_preflight(&job_path).unwrap_err(),
        SetupError::InvalidJson(_)
    ));
    clear_test_seams();
}

#[test]
fn ffprobe_lookup_override_forces_missing_and_present() {
    let _guard = lock();
    clear_test_seams();
    set_ffprobe_override_for_test(Some(None));
    assert_eq!(ffprobe_lookup(), None);
    let forced = PathBuf::from("/forced/ffprobe");
    set_ffprobe_override_for_test(Some(Some(forced.clone())));
    assert_eq!(ffprobe_lookup(), Some(forced));
    clear_test_seams();
}
