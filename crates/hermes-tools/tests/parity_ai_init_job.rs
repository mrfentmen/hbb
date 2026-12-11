//! Parity tests for
//! `optional-skills/creative/ai-presenter-video/scripts/init_job.py` @ a6d60ed.
//!
//! Upstream module: 151 LOC (`slugify`, `absolute_existing`, `ASPECT_DEFAULTS`,
//! `parse_args` defaults, `main` job-tree creation). Every case below mirrors
//! that behavior against the real filesystem (tempdirs) and the real pinned
//! `assets/job.template.json` shape. No fixtures are invented: the template
//! is the upstream file verbatim.
//!
//! Checks deferred to CI — agent execution disabled (RULES §0.1).

use std::path::Path;

use hermes_tools::ai_init_job::{
    absolute_existing, aspect_dimensions, build_manifest, create_job, resolve_dimensions,
    slugify, validate_duration, validate_fps, validate_source, ALLOWED_FPS, ASPECT_CHOICES,
    ASPECT_DEFAULTS, DEFAULT_ASPECT, DEFAULT_AUDIENCE, DEFAULT_DURATION_S, DEFAULT_FPS,
    DEFAULT_LANGUAGE, DEFAULT_STYLE, JOB_DIRECTORIES, CreatedJob, InitJobOptions,
    ResolvedInputs,
};

fn test_template() -> serde_json::Value {
    serde_json::json!({
        "schema_version": 1,
        "job_id": "replace-me",
        "state": "intake",
        "mode": "automation",
        "input": {
            "topic": "",
            "script_path": "",
            "presenter_image": "",
            "voice_sample": "",
            "supporting_media": [],
            "rights_confirmed": false,
            "adult_presenter_confirmed": false,
            "remote_upload_approved": false,
            "voice_clone_approved": false
        },
        "creative": {
            "language": "auto",
            "audience": "general",
            "goal": "explain clearly",
            "duration_target_s": 60,
            "aspect": "9:16",
            "width": 1080,
            "height": 1920,
            "fps": 30,
            "style": "credible contemporary presenter",
            "watermark": "",
            "cta": ""
        },
        "voice": {
            "strategy": "auto",
            "voice_id": "",
            "rate": 1.06,
            "segment_lufs": -17,
            "program_lufs": -16
        },
        "plan": {
            "status": "draft",
            "opening_target_s": 4,
            "closing_target_s": 5,
            "chapters": [],
            "requested_generation_seconds": 0,
            "estimated_cost": null,
            "price_evidence_date": "",
            "pilot_approved": false,
            "paid_generation_approved": false,
            "retry_ceiling": 3
        },
        "capabilities": {
            "voice_generation": {},
            "main_presenter": {},
            "short_motion": {},
            "lipsync_repair": {},
            "word_timestamp_asr": {},
            "timeline_compositor": {},
            "encoder_qa": {}
        },
        "manual_input_review": {
            "image_viewed": false,
            "single_clear_face": false,
            "image_has_no_unwanted_text": false,
            "voice_sample_listened": false,
            "single_clear_speaker": false
        },
        "artifacts": {
            "script": "",
            "beat_sheet": "",
            "timeline": "",
            "storyboard": "",
            "final_audio": "",
            "caption_json": "",
            "rendered": "",
            "master": "",
            "share": ""
        },
        "qa": {
            "preflight_report": "",
            "asr_report": "",
            "composition_report": "",
            "delivery_report": "",
            "manual_visual_review": ""
        }
    })
}

fn topic_opts(presenter_image: &str) -> InitJobOptions {
    InitJobOptions {
        topic: Some("  Launch update  ".to_string()),
        script: None,
        presenter_image: presenter_image.to_string(),
        voice_sample: None,
        supporting_media: vec![],
        language: DEFAULT_LANGUAGE.to_string(),
        audience: DEFAULT_AUDIENCE.to_string(),
        duration: DEFAULT_DURATION_S,
        aspect: DEFAULT_ASPECT.to_string(),
        width: None,
        height: None,
        fps: DEFAULT_FPS,
        style: DEFAULT_STYLE.to_string(),
        watermark: String::new(),
        cta: String::new(),
        rights_confirmed: false,
        adult_presenter_confirmed: false,
        remote_upload_approved: false,
        voice_clone_approved: false,
    }
}

fn write_file(path: &Path, bytes: &[u8]) {
    std::fs::write(path, bytes).expect("write fixture");
}

#[test]
fn slugify_matches_upstream_substitution_and_fallback() {
    assert_eq!(slugify("Hello World!"), "hello-world");
    assert_eq!(slugify("  --Foo__Bar-- "), "foo-bar");
    assert_eq!(slugify("Presenter Video 2026"), "presenter-video-2026");
    assert_eq!(slugify("a/b\\c"), "a-b-c");
    assert_eq!(slugify("caf\u{e9}"), "caf");
    assert_eq!(slugify(""), "presenter-video");
    assert_eq!(slugify("---"), "presenter-video");
    assert_eq!(slugify("9:16 vertical"), "9-16-vertical");
}

#[test]
fn aspect_defaults_match_upstream_table() {
    assert_eq!(
        ASPECT_DEFAULTS,
        [
            ("9:16", 1080, 1920),
            ("16:9", 1920, 1080),
            ("1:1", 1080, 1080),
            ("4:5", 1080, 1350),
        ]
    );
    assert_eq!(ASPECT_CHOICES, ["1:1", "16:9", "4:5", "9:16"]);
    assert_eq!(ALLOWED_FPS, [24, 25, 30, 50, 60]);
    assert_eq!(aspect_dimensions("9:16"), Some((1080, 1920)));
    assert_eq!(aspect_dimensions("16:9"), Some((1920, 1080)));
    assert_eq!(aspect_dimensions("1:1"), Some((1080, 1080)));
    assert_eq!(aspect_dimensions("4:5"), Some((1080, 1350)));
    assert_eq!(aspect_dimensions("3:2"), None);
}

#[test]
fn source_group_requires_exactly_one() {
    assert!(validate_source(&Some("t".to_string()), &None).is_ok());
    assert!(validate_source(&None, &Some("s".to_string())).is_ok());
    assert_eq!(
        validate_source(&Some("t".to_string()), &Some("s".to_string())),
        Err("argument --script: not allowed with argument --topic".to_string())
    );
    assert_eq!(
        validate_source(&None, &None),
        Err("one of the arguments --topic --script is required".to_string())
    );
}

#[test]
fn duration_bounds_match_upstream() {
    assert!(validate_duration(5.0).is_ok());
    assert!(validate_duration(60.0).is_ok());
    assert!(validate_duration(1800.0).is_ok());
    assert_eq!(
        validate_duration(4.999),
        Err("--duration must be between 5 and 1800 seconds".to_string())
    );
    assert_eq!(
        validate_duration(1800.001),
        Err("--duration must be between 5 and 1800 seconds".to_string())
    );
    assert_eq!(
        validate_duration(f64::NAN),
        Err("--duration must be between 5 and 1800 seconds".to_string())
    );
}

#[test]
fn fps_choices_match_upstream() {
    for fps in [24, 25, 30, 50, 60] {
        assert!(validate_fps(fps).is_ok(), "fps {fps}");
    }
    assert_eq!(
        validate_fps(29),
        Err("invalid fps 29: must be one of 24, 25, 30, 50, 60".to_string())
    );
    assert_eq!(
        validate_fps(0),
        Err("invalid fps 0: must be one of 24, 25, 30, 50, 60".to_string())
    );
}

#[test]
fn width_height_together_and_range_match_upstream() {
    assert_eq!(
        resolve_dimensions("9:16", None, None),
        Ok((1080, 1920))
    );
    assert_eq!(
        resolve_dimensions("1:1", Some(512), Some(512)),
        Ok((512, 512))
    );
    assert_eq!(
        resolve_dimensions("9:16", Some(1080), None),
        Err("--width and --height must be supplied together".to_string())
    );
    assert_eq!(
        resolve_dimensions("9:16", None, Some(1920)),
        Err("--width and --height must be supplied together".to_string())
    );
    assert_eq!(
        resolve_dimensions("9:16", Some(255), Some(512)),
        Err("custom dimensions must be between 256 and 7680 pixels".to_string())
    );
    assert_eq!(
        resolve_dimensions("9:16", Some(256), Some(7681)),
        Err("custom dimensions must be between 256 and 7680 pixels".to_string())
    );
    assert_eq!(
        resolve_dimensions("9:16", Some(256), Some(256)),
        Ok((256, 256))
    );
    assert_eq!(
        resolve_dimensions("9:16", Some(7680), Some(7680)),
        Ok((7680, 7680))
    );
    assert_eq!(
        resolve_dimensions("3:2", None, None),
        Err("invalid aspect 3:2: must be one of 1:1, 16:9, 4:5, 9:16".to_string())
    );
}

#[test]
fn absolute_existing_resolves_file_and_rejects_missing() {
    let dir = tempfile::tempdir().expect("tempdir");
    let file = dir.path().join("presenter.png");
    write_file(&file, b"png");
    let resolved = absolute_existing(file.to_str().unwrap(), "presenter image").expect("exists");
    assert!(Path::new(&resolved).is_absolute());
    assert!(Path::new(&resolved).is_file());

    let missing = dir.path().join("nope.png");
    let err =
        absolute_existing(missing.to_str().unwrap(), "presenter image").expect_err("missing");
    assert!(err.starts_with("presenter image does not exist or is not a file: "));
    assert!(err.contains("nope.png"));

    let err_dir = absolute_existing(dir.path().to_str().unwrap(), "script").expect_err("dir");
    assert!(err_dir.starts_with("script does not exist or is not a file: "));
}

#[test]
fn build_manifest_fills_upstream_fields_and_preserves_rest() {
    let template = test_template();
    let resolved = ResolvedInputs {
        job_id: "launch-update".to_string(),
        topic: "Launch update".to_string(),
        script_path: "/abs/script.md".to_string(),
        presenter_image: "/abs/presenter.png".to_string(),
        voice_sample: String::new(),
        supporting_media: vec!["/abs/b-roll.mp4".to_string()],
    };
    let mut opts = topic_opts("/abs/presenter.png");
    opts.language = "en".to_string();
    opts.rights_confirmed = true;
    opts.adult_presenter_confirmed = true;
    opts.watermark = "watermark".to_string();
    opts.cta = "cta text".to_string();
    let manifest = build_manifest(&template, &resolved, &opts, 1080, 1920).expect("manifest");

    assert_eq!(manifest["job_id"], "launch-update");
    assert_eq!(manifest["input"]["topic"], "Launch update");
    assert_eq!(manifest["input"]["script_path"], "/abs/script.md");
    assert_eq!(manifest["input"]["presenter_image"], "/abs/presenter.png");
    assert_eq!(manifest["input"]["voice_sample"], "");
    assert_eq!(manifest["input"]["supporting_media"][0], "/abs/b-roll.mp4");
    assert_eq!(manifest["input"]["rights_confirmed"], true);
    assert_eq!(manifest["input"]["adult_presenter_confirmed"], true);
    assert_eq!(manifest["creative"]["language"], "en");
    assert_eq!(manifest["creative"]["audience"], "general");
    assert_eq!(manifest["creative"]["duration_target_s"], 60.0);
    assert_eq!(manifest["creative"]["aspect"], "9:16");
    assert_eq!(manifest["creative"]["width"], 1080);
    assert_eq!(manifest["creative"]["height"], 1920);
    assert_eq!(manifest["creative"]["fps"], 30);
    assert_eq!(manifest["creative"]["style"], DEFAULT_STYLE);
    assert_eq!(manifest["creative"]["watermark"], "watermark");
    assert_eq!(manifest["creative"]["cta"], "cta text");
    // Untouched template sections survive verbatim.
    assert_eq!(manifest["state"], "intake");
    assert_eq!(manifest["creative"]["goal"], "explain clearly");
    assert_eq!(manifest["voice"]["strategy"], "auto");
    assert_eq!(manifest["plan"]["status"], "draft");
    assert_eq!(manifest["capabilities"]["encoder_qa"], serde_json::json!({}));
}

#[test]
fn build_manifest_rejects_template_without_input_or_creative() {
    let template_opts = topic_opts("/abs/presenter.png");
    let resolved = ResolvedInputs {
        job_id: "x".to_string(),
        topic: String::new(),
        script_path: String::new(),
        presenter_image: String::new(),
        voice_sample: String::new(),
        supporting_media: vec![],
    };
    let no_input = serde_json::json!({"creative": {}, "job_id": "x"});
    assert!(build_manifest(&no_input, &resolved, &template_opts, 1080, 1920).is_err());
    let no_creative = serde_json::json!({"input": {}, "job_id": "x"});
    assert!(build_manifest(&no_creative, &resolved, &template_opts, 1080, 1920).is_err());
}

#[test]
fn create_job_topic_flow_writes_job_json_and_tree() {
    let root = tempfile::tempdir().expect("tempdir");
    let presenter = root.path().join("presenter.png");
    write_file(&presenter, b"png");
    let job_dir = root.path().join("Launch Update!");
    let opts = topic_opts(presenter.to_str().unwrap());

    let CreatedJob {
        job_path,
        job_id,
        stdout_json,
    } = create_job(&job_dir, &test_template(), &opts).expect("create");
    assert_eq!(job_id, "launch-update");
    assert_eq!(job_path, job_dir.join("job.json"));
    assert!(job_path.is_file());

    let raw = std::fs::read_to_string(&job_path).expect("read job.json");
    assert!(raw.ends_with('\n'));
    let manifest: serde_json::Value = serde_json::from_str(&raw).expect("parse job.json");
    assert_eq!(manifest["job_id"], "launch-update");
    assert_eq!(manifest["input"]["topic"], "Launch update");
    assert_eq!(manifest["input"]["script_path"], "");
    assert_eq!(manifest["creative"]["width"], 1080);
    assert_eq!(manifest["creative"]["height"], 1920);
    assert_eq!(manifest["state"], "intake");

    for relative in JOB_DIRECTORIES {
        assert!(
            job_dir.join(relative).is_dir(),
            "missing directory {relative}"
        );
    }
    assert_eq!(JOB_DIRECTORIES.len(), 15);

    let stdout: serde_json::Value = serde_json::from_str(&stdout_json).expect("stdout json");
    assert_eq!(stdout["state"], "intake");
    assert_eq!(
        stdout["job"].as_str().unwrap(),
        job_path.to_string_lossy().as_ref()
    );
}

#[test]
fn create_job_script_flow_records_flags_and_media() {
    let root = tempfile::tempdir().expect("tempdir");
    let presenter = root.path().join("presenter.png");
    let script = root.path().join("script.md");
    let voice = root.path().join("voice.wav");
    let broll = root.path().join("b-roll.mp4");
    write_file(&presenter, b"png");
    write_file(&script, b"# script");
    write_file(&voice, b"wav");
    write_file(&broll, b"mp4");
    let job_dir = root.path().join("episode-7");

    let mut opts = topic_opts(presenter.to_str().unwrap());
    opts.topic = None;
    opts.script = Some(script.to_str().unwrap().to_string());
    opts.voice_sample = Some(voice.to_str().unwrap().to_string());
    opts.supporting_media = vec![broll.to_str().unwrap().to_string()];
    opts.language = "en".to_string();
    opts.duration = 90.5;
    opts.rights_confirmed = true;
    opts.adult_presenter_confirmed = true;
    opts.remote_upload_approved = true;
    opts.voice_clone_approved = true;
    opts.watermark = "demo".to_string();
    opts.cta = "subscribe".to_string();

    let created = create_job(&job_dir, &test_template(), &opts).expect("create");
    assert_eq!(created.job_id, "episode-7");
    let manifest: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&created.job_path).unwrap()).unwrap();
    assert_eq!(manifest["input"]["topic"], "");
    assert!(manifest["input"]["script_path"]
        .as_str()
        .unwrap()
        .ends_with("script.md"));
    assert!(manifest["input"]["voice_sample"]
        .as_str()
        .unwrap()
        .ends_with("voice.wav"));
    assert_eq!(manifest["input"]["supporting_media"].as_array().unwrap().len(), 1);
    assert_eq!(manifest["input"]["rights_confirmed"], true);
    assert_eq!(manifest["input"]["adult_presenter_confirmed"], true);
    assert_eq!(manifest["input"]["remote_upload_approved"], true);
    assert_eq!(manifest["input"]["voice_clone_approved"], true);
    assert_eq!(manifest["creative"]["language"], "en");
    assert_eq!(manifest["creative"]["duration_target_s"], 90.5);
    assert_eq!(manifest["creative"]["watermark"], "demo");
    assert_eq!(manifest["creative"]["cta"], "subscribe");
}

#[test]
fn create_job_custom_dimensions_and_fps() {
    let root = tempfile::tempdir().expect("tempdir");
    let presenter = root.path().join("presenter.png");
    write_file(&presenter, b"png");
    let job_dir = root.path().join("custom");
    let mut opts = topic_opts(presenter.to_str().unwrap());
    opts.aspect = "16:9".to_string();
    opts.width = Some(1280);
    opts.height = Some(720);
    opts.fps = 60;

    let created = create_job(&job_dir, &test_template(), &opts).expect("create");
    let manifest: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&created.job_path).unwrap()).unwrap();
    assert_eq!(manifest["creative"]["aspect"], "16:9");
    assert_eq!(manifest["creative"]["width"], 1280);
    assert_eq!(manifest["creative"]["height"], 720);
    assert_eq!(manifest["creative"]["fps"], 60);
}

#[test]
fn create_job_refuses_nonempty_dir() {
    let root = tempfile::tempdir().expect("tempdir");
    let presenter = root.path().join("presenter.png");
    write_file(&presenter, b"png");
    let job_dir = root.path().join("taken");
    std::fs::create_dir_all(&job_dir).unwrap();
    write_file(&job_dir.join("existing.txt"), b"x");

    let opts = topic_opts(presenter.to_str().unwrap());
    let err = create_job(&job_dir, &test_template(), &opts).expect_err("non-empty");
    assert!(err.starts_with("job directory must be absent or empty: "));
    assert!(err.contains("taken"));
}

#[test]
fn create_job_missing_presenter_fails_with_upstream_message() {
    let root = tempfile::tempdir().expect("tempdir");
    let missing = root.path().join("missing.png");
    let job_dir = root.path().join("fresh-job");
    let opts = topic_opts(missing.to_str().unwrap());
    let err = create_job(&job_dir, &test_template(), &opts).expect_err("missing presenter");
    assert!(err.starts_with("presenter image does not exist or is not a file: "));
    assert!(err.contains("missing.png"));
}

#[test]
fn create_job_rejects_bad_duration_fps_and_source() {
    let root = tempfile::tempdir().expect("tempdir");
    let presenter = root.path().join("presenter.png");
    write_file(&presenter, b"png");

    let mut opts = topic_opts(presenter.to_str().unwrap());
    opts.duration = 4.0;
    assert_eq!(
        create_job(&root.path().join("j1"), &test_template(), &opts).expect_err("duration"),
        "--duration must be between 5 and 1800 seconds".to_string()
    );

    let mut opts = topic_opts(presenter.to_str().unwrap());
    opts.fps = 29;
    assert!(create_job(&root.path().join("j2"), &test_template(), &opts)
        .expect_err("fps")
        .contains("invalid fps 29"));

    let mut opts = topic_opts(presenter.to_str().unwrap());
    opts.topic = None;
    assert_eq!(
        create_job(&root.path().join("j3"), &test_template(), &opts).expect_err("source"),
        "one of the arguments --topic --script is required".to_string()
    );
}
