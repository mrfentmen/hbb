//! Create a non-overwriting presenter-video job from minimal inputs.
//!
//! PARITY: optional-skills/creative/ai-presenter-video/scripts/init_job.py
//! @ a6d60ed (151 LOC, ported 1:1).
//!
//! Upstream is a small CLI (`parse_args` + `main`) around three pure pieces:
//! `slugify`, `absolute_existing`, and the aspect table. The Rust port keeps
//! the same observable behavior: the same defaults, the same validation
//! messages, the same manifest fields, the same 15 directories, and the same
//! `job.json` + `{"job": ..., "state": "intake"}` outputs.
//!
//! Documented divergences (same names as upstream):
//! - `parse_args` (argparse) becomes [`InitJobOptions`]: every flag is a
//!   field with the argparse default. Argparse rejections (missing required
//!   flag, bad `--fps`/`--aspect` choice, `--topic` with `--script`) are
//!   typed `Err` here: [`validate_source`], [`validate_fps`],
//!   [`resolve_dimensions`]. Messages mirror argparse wording.
//! - `main`'s `ValueError` becomes `Err(String)` with the identical text;
//!   the CLI `"ERROR: {e}"` + exit 2 mapping lives with the caller.
//! - `Path.expanduser().resolve()` becomes tilde expansion via `shellexpand`
//!   plus canonicalize-or-lexical resolution (same convention as
//!   `file_safety::resolve_tolerant`): existing paths resolve symlinks,
//!   missing paths stay lexical absolute so error messages still show the
//!   absolute path.
//! - A template missing its `input`/`creative` objects raised `KeyError` in
//!   Python; here [`build_manifest`] returns `Err` naming the missing key.
//! - `SKILL_DIR`/`TEMPLATE` path constants are not carried: the caller
//!   supplies the parsed template (the pinned
//!   `assets/job.template.json`), so this module never touches the skill
//!   tree. [`JOB_DIRECTORIES`] is the exact 15-entry list from `main`.

use std::path::{Path, PathBuf};

use serde_json::Value;

/// Upstream `ASPECT_DEFAULTS` insertion order: 9:16, 16:9, 1:1, 4:5.
/// Argparse shows them sorted; validation accepts the same four keys.
pub const ASPECT_DEFAULTS: [(&str, u32, u32); 4] = [
    ("9:16", 1080, 1920),
    ("16:9", 1920, 1080),
    ("1:1", 1080, 1080),
    ("4:5", 1080, 1350),
];

/// Upstream `--aspect` choices, sorted (argparse `choices=sorted(...)`).
pub const ASPECT_CHOICES: [&str; 4] = ["1:1", "16:9", "4:5", "9:16"];

/// Upstream `--fps` choices in listed order.
pub const ALLOWED_FPS: [u32; 5] = [24, 25, 30, 50, 60];

/// Argparse defaults for the creative flags.
pub const DEFAULT_LANGUAGE: &str = "auto";
pub const DEFAULT_AUDIENCE: &str = "general";
pub const DEFAULT_DURATION_S: f64 = 60.0;
pub const DEFAULT_ASPECT: &str = "9:16";
pub const DEFAULT_FPS: u32 = 30;
pub const DEFAULT_STYLE: &str = "credible contemporary presenter";

/// The 15 subdirectories `main` creates under the job dir, in order.
pub const JOB_DIRECTORIES: [&str; 15] = [
    "docs",
    "assets/source",
    "assets/audio/reference",
    "assets/audio/raw",
    "assets/audio/final",
    "assets/video/candidates",
    "assets/video/selected",
    "assets/video/render",
    "assets/captions",
    "qa/requests",
    "qa/asr",
    "qa/contacts",
    "qa/reports",
    "renders",
    "outputs",
];

/// Every `init_job` flag. Required flags have no default (`topic`/`script`
/// are exactly-one-of, see [`validate_source`]); the rest carry the argparse
/// defaults above. `supporting_media` defaults to empty.
#[derive(Debug, Clone)]
pub struct InitJobOptions {
    pub topic: Option<String>,
    pub script: Option<String>,
    pub presenter_image: String,
    pub voice_sample: Option<String>,
    pub supporting_media: Vec<String>,
    pub language: String,
    pub audience: String,
    pub duration: f64,
    pub aspect: String,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub fps: u32,
    pub style: String,
    pub watermark: String,
    pub cta: String,
    pub rights_confirmed: bool,
    pub adult_presenter_confirmed: bool,
    pub remote_upload_approved: bool,
    pub voice_clone_approved: bool,
}

/// What [`create_job`] wrote. `stdout_json` is the exact text `main` prints:
/// `{"job": "<job.json path>", "state": "intake"}` (compact JSON).
#[derive(Debug, Clone)]
pub struct CreatedJob {
    pub job_path: PathBuf,
    pub job_id: String,
    pub stdout_json: String,
}

/// PARITY: `slugify` — `re.sub(r"[^a-z0-9]+", "-", value.lower()).strip("-")`
/// with `"presenter-video"` fallback. Lowercasing is Unicode (Python
/// `str.lower`); the kept class is ASCII `a-z0-9`, so non-ASCII lowers to a
/// `-` run exactly as upstream.
pub fn slugify(value: &str) -> String {
    let lower = value.to_lowercase();
    let mut out = String::with_capacity(lower.len());
    let mut dash_run = false;
    for ch in lower.chars() {
        if ch.is_ascii_lowercase() || ch.is_ascii_digit() {
            out.push(ch);
            dash_run = false;
        } else if !dash_run {
            out.push('-');
            dash_run = true;
        }
    }
    let trimmed = out.trim_matches('-');
    if trimmed.is_empty() {
        "presenter-video".to_string()
    } else {
        trimmed.to_string()
    }
}

/// Dimensions for an aspect key, or `None` for an unknown aspect.
///
/// PARITY: `ASPECT_DEFAULTS[args.aspect]`.
pub fn aspect_dimensions(aspect: &str) -> Option<(u32, u32)> {
    ASPECT_DEFAULTS
        .iter()
        .find(|(name, _, _)| *name == aspect)
        .map(|(_, w, h)| (*w, *h))
}

/// Validate `--aspect` against the four upstream choices.
///
/// Rust-side typing of the argparse `choices` rejection.
pub fn validate_aspect(aspect: &str) -> Result<(), String> {
    if ASPECT_CHOICES.contains(&aspect) {
        Ok(())
    } else {
        Err(format!(
            "invalid aspect {aspect}: must be one of 1:1, 16:9, 4:5, 9:16"
        ))
    }
}

/// Validate `--fps` against the five upstream choices.
///
/// Rust-side typing of the argparse `choices` rejection.
pub fn validate_fps(fps: u32) -> Result<(), String> {
    if ALLOWED_FPS.contains(&fps) {
        Ok(())
    } else {
        Err(format!(
            "invalid fps {fps}: must be one of 24, 25, 30, 50, 60"
        ))
    }
}

/// Enforce the mutually exclusive, required `--topic` / `--script` group.
///
/// Messages mirror argparse: both present is `not allowed with`, neither is
/// `one of ... is required`.
pub fn validate_source(topic: &Option<String>, script: &Option<String>) -> Result<(), String> {
    match (topic.is_some(), script.is_some()) {
        (true, false) | (false, true) => Ok(()),
        (true, true) => Err("argument --script: not allowed with argument --topic".to_string()),
        (false, false) => Err("one of the arguments --topic --script is required".to_string()),
    }
}

/// PARITY: `if not 5 <= args.duration <= 1800: raise ValueError(...)`.
/// NaN fails the range check and is rejected, as in Python.
pub fn validate_duration(duration: f64) -> Result<(), String> {
    if 5.0 <= duration && duration <= 1800.0 {
        Ok(())
    } else {
        Err("--duration must be between 5 and 1800 seconds".to_string())
    }
}

/// Resolve the output dimensions.
///
/// PARITY: `--width`/`--height` must be supplied together; without them the
/// aspect default applies; custom values must satisfy
/// `min >= 256` and `max <= 7680`.
pub fn resolve_dimensions(
    aspect: &str,
    width: Option<u32>,
    height: Option<u32>,
) -> Result<(u32, u32), String> {
    if width.is_some() != height.is_some() {
        return Err("--width and --height must be supplied together".to_string());
    }
    if let (Some(w), Some(h)) = (width, height) {
        let (lo, hi) = if w <= h { (w, h) } else { (h, w) };
        if lo < 256 || hi > 7680 {
            return Err("custom dimensions must be between 256 and 7680 pixels".to_string());
        }
        return Ok((w, h));
    }
    validate_aspect(aspect)?;
    aspect_dimensions(aspect)
        .ok_or_else(|| "invalid aspect {aspect}: must be one of 1:1, 16:9, 4:5, 9:16".to_string())
}

/// Expand `~`, then resolve to an absolute path: canonicalize when the path
/// exists (resolves symlinks like `Path.resolve()`), else lexical absolute
/// so missing-path errors still show the absolute path.
fn resolve_absolute(path_text: &str) -> PathBuf {
    let expanded = shellexpand::tilde(path_text).into_owned();
    let path = PathBuf::from(expanded);
    if path.is_absolute() {
        if let Ok(canonical) = std::fs::canonicalize(&path) {
            return canonical;
        }
        return path;
    }
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let joined = cwd.join(&path);
    if let Ok(canonical) = std::fs::canonicalize(&joined) {
        return canonical;
    }
    joined
}

/// PARITY: `absolute_existing` — resolve and require an existing file.
///
/// Error text is identical: `"{label} does not exist or is not a file: {path}"`
/// where `{path}` is the resolved absolute path.
pub fn absolute_existing(path_text: &str, label: &str) -> Result<String, String> {
    let resolved = resolve_absolute(path_text);
    if resolved.is_file() {
        Ok(resolved.to_string_lossy().into_owned())
    } else {
        Err(format!(
            "{label} does not exist or is not a file: {}",
            resolved.display()
        ))
    }
}

/// Resolved file inputs for [`build_manifest`]: the `main` values after
/// `absolute_existing` and topic stripping, plus the `job_id` from the job
/// directory name.
#[derive(Debug, Clone)]
pub struct ResolvedInputs {
    pub job_id: String,
    pub topic: String,
    pub script_path: String,
    pub presenter_image: String,
    pub voice_sample: String,
    pub supporting_media: Vec<String>,
}

/// Fill a parsed `job.template.json` with the resolved inputs.
/// Clones the template so unknown keys survive; `creative` update replaces
/// the ten upstream keys. Missing `input`/`creative` (upstream `KeyError`)
/// surfaces as `Err`.
pub fn build_manifest(
    template: &Value,
    resolved: &ResolvedInputs,
    opts: &InitJobOptions,
    width: u32,
    height: u32,
) -> Result<Value, String> {
    let mut manifest = template.clone();
    let Some(root) = manifest.as_object_mut() else {
        return Err("template must be a JSON object".to_string());
    };
    let Some(input) = root
        .get_mut("input")
        .and_then(|v| v.as_object_mut())
    else {
        return Err("template is missing \"input\" object".to_string());
    };
    input.insert("topic".to_string(), Value::String(resolved.topic.clone()));
    input.insert(
        "script_path".to_string(),
        Value::String(resolved.script_path.clone()),
    );
    input.insert(
        "presenter_image".to_string(),
        Value::String(resolved.presenter_image.clone()),
    );
    input.insert(
        "voice_sample".to_string(),
        Value::String(resolved.voice_sample.clone()),
    );
    input.insert(
        "supporting_media".to_string(),
        Value::Array(
            resolved
                .supporting_media
                .iter()
                .map(|s| Value::String(s.clone()))
                .collect(),
        ),
    );
    input.insert(
        "rights_confirmed".to_string(),
        Value::Bool(opts.rights_confirmed),
    );
    input.insert(
        "adult_presenter_confirmed".to_string(),
        Value::Bool(opts.adult_presenter_confirmed),
    );
    input.insert(
        "remote_upload_approved".to_string(),
        Value::Bool(opts.remote_upload_approved),
    );
    input.insert(
        "voice_clone_approved".to_string(),
        Value::Bool(opts.voice_clone_approved),
    );

    let Some(creative) = root
        .get_mut("creative")
        .and_then(|v| v.as_object_mut())
    else {
        return Err("template is missing \"creative\" object".to_string());
    };
    creative.insert(
        "language".to_string(),
        Value::String(opts.language.clone()),
    );
    creative.insert(
        "audience".to_string(),
        Value::String(opts.audience.clone()),
    );
    creative.insert(
        "duration_target_s".to_string(),
        Value::from(opts.duration),
    );
    creative.insert("aspect".to_string(), Value::String(opts.aspect.clone()));
    creative.insert("width".to_string(), Value::from(width));
    creative.insert("height".to_string(), Value::from(height));
    creative.insert("fps".to_string(), Value::from(opts.fps));
    creative.insert("style".to_string(), Value::String(opts.style.clone()));
    creative.insert(
        "watermark".to_string(),
        Value::String(opts.watermark.clone()),
    );
    creative.insert("cta".to_string(), Value::String(opts.cta.clone()));

    manifest
        .as_object_mut()
        .expect("template object")
        .insert(
            "job_id".to_string(),
            Value::String(resolved.job_id.clone()),
        );
    Ok(manifest)
}

/// Run the `main` body: validate, resolve, create the job tree, write
/// `job.json`, and return the `{"job", "state"}` stdout payload.
///
/// Order mirrors upstream `main`: duration, width/height, job-dir
/// emptiness, file resolutions (`script`, `presenter_image`, `voice_sample`,
/// `supporting_media` in order), manifest fill, directory creation,
/// `job.json` write. The caller prints `stdout_json` and maps `Err` to
/// `"ERROR: {e}"` + exit 2.
pub fn create_job(
    job_dir: &Path,
    template: &Value,
    opts: &InitJobOptions,
) -> Result<CreatedJob, String> {
    validate_source(&opts.topic, &opts.script)?;
    validate_duration(opts.duration)?;
    validate_fps(opts.fps)?;
    let (width, height) = resolve_dimensions(&opts.aspect, opts.width, opts.height)?;

    // Upstream resolves the CLI text (`expanduser().resolve()`); accept both
    // `~/...` and relative inputs by expanding here so messages and `job_id`
    // use the absolute path.
    let job_dir = resolve_absolute(&job_dir.to_string_lossy());

    if job_dir.exists() {
        let non_empty = match std::fs::read_dir(&job_dir) {
            Ok(mut entries) => entries.next().is_some(),
            Err(_) => true,
        };
        if non_empty {
            return Err(format!(
                "job directory must be absent or empty: {}",
                job_dir.display()
            ));
        }
    }
    std::fs::create_dir_all(&job_dir)
        .map_err(|e| format!("cannot create job directory {}: {e}", job_dir.display()))?;

    let job_id = slugify(
        job_dir
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default()
            .as_str(),
    );
    let topic = opts.topic.clone().unwrap_or_default();
    let topic = topic.trim().to_string();
    let script_path = match &opts.script {
        Some(script) => absolute_existing(script, "script")?,
        None => String::new(),
    };
    let presenter_image = absolute_existing(&opts.presenter_image, "presenter image")?;
    let voice_sample = match &opts.voice_sample {
        Some(sample) => absolute_existing(sample, "voice sample")?,
        None => String::new(),
    };
    let mut supporting_media = Vec::with_capacity(opts.supporting_media.len());
    for item in &opts.supporting_media {
        supporting_media.push(absolute_existing(item, "supporting media")?);
    }

    let resolved = ResolvedInputs {
        job_id: job_id.clone(),
        topic,
        script_path,
        presenter_image,
        voice_sample,
        supporting_media,
    };
    let manifest = build_manifest(template, &resolved, opts, width, height)?;

    for relative in JOB_DIRECTORIES {
        std::fs::create_dir_all(job_dir.join(relative))
            .map_err(|e| format!("cannot create {}: {e}", job_dir.join(relative).display()))?;
    }

    let job_path = job_dir.join("job.json");
    let pretty = serde_json::to_string_pretty(&manifest)
        .map_err(|e| format!("cannot encode job.json: {e}"))?;
    std::fs::write(&job_path, format!("{pretty}\n"))
        .map_err(|e| format!("cannot write {}: {e}", job_path.display()))?;

    let stdout_json = serde_json::to_string(&serde_json::json!({
        "job": job_path.to_string_lossy(),
        "state": "intake",
    }))
    .map_err(|e| format!("cannot encode result: {e}"))?;

    Ok(CreatedJob {
        job_path,
        job_id,
        stdout_json,
    })
}
