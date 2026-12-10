//! Parity oracles for `video_generate`, mirroring upstream
//! tests/tools/test_video_generation_dispatch.py (136 LOC) and
//! tests/tools/test_video_generate_schema.py (199 LOC) @ a6d60ed.
//!
//! Evidence tier: unit. Command (deferred — agent execution disabled):
//! cargo test -p hermes-tools --test parity_video_generation_tool
//!
//! The upstream suite monkeypatches `_read_configured_video_provider`,
//! `_ensure_plugins_discovered`, and the provider registry; the Rust port
//! drives the same seams (`set_video_gen_config_reader`,
//! `set_video_gen_discovery_hook`, `register_video_gen_provider`) with
//! recording test doubles. Confinement/inlining go through the module's
//! hooks, mirroring the upstream image-pipeline helpers.

use std::sync::{Arc, Mutex};

use hermes_tools::video_generation_tool::{
    build_dynamic_video_schema, check_video_generation_requirements, clear_video_gen_providers,
    coerce_bool, coerce_int, error_response, fit_inline_budget, handle_video_generate,
    normalize_reference_images, register_video_gen_provider, set_video_gen_confine_hook,
    set_video_gen_config_reader, set_video_gen_discovery_hook, set_video_gen_inline_hook,
    set_video_gen_shrink_hook, GenerateArgs, GenerateError, VideoGenProvider,
    COMMON_ASPECT_RATIOS, COMMON_RESOLUTIONS, DEFAULT_ASPECT_RATIO, DEFAULT_RESOLUTION,
    GENERIC_DESCRIPTION, VIDEO_GENERATE_COMPAT_ARGS, VIDEO_GENERATE_SCHEMA,
};
use serde_json::{json, Value};

// Global seam slots are process-wide; serialize every test here (cargo
// runs tests in one binary concurrently).
static TEST_LOCK: Mutex<()> = Mutex::new(());

struct Guard;

impl Guard {
    fn lock() -> std::sync::MutexGuard<'static, ()> {
        let guard = TEST_LOCK.lock().unwrap();
        clear_video_gen_providers();
        set_video_gen_config_reader(None);
        set_video_gen_discovery_hook(None);
        set_video_gen_confine_hook(None);
        set_video_gen_inline_hook(None);
        set_video_gen_shrink_hook(None);
        guard
    }
}

fn parse_out(raw: &str) -> Value {
    serde_json::from_str(raw).expect("handler returns JSON")
}

/// Configure `video_gen.provider` / `video_gen.model` (upstream
/// `_read_configured_video_provider` patch).
fn set_config(provider: Option<&str>, model: Option<&str>) {
    let provider = provider.map(str::to_string);
    let model = model.map(str::to_string);
    set_video_gen_config_reader(Some(Arc::new(move |key: &str| match key {
        "provider" => provider.clone(),
        "model" => model.clone(),
        _ => None,
    })));
}

/// Recording provider: captures the kwargs the tool layer hands it.
/// PARITY: `_RecordingProvider` in test_video_generation_dispatch.py.
struct RecordingProvider {
    name: String,
    caps: Mutex<Value>,
    last: Mutex<Option<(String, GenerateArgs)>>,
}

impl RecordingProvider {
    fn new(name: &str) -> Arc<Self> {
        Arc::new(Self {
            name: name.to_string(),
            caps: Mutex::new(json!({"modalities": ["text", "image"]})),
            last: Mutex::new(None),
        })
    }

    fn with_caps(name: &str, caps: Value) -> Arc<Self> {
        let p = Self::new(name);
        *p.caps.lock().unwrap() = caps;
        p
    }

    fn last_kwargs(&self) -> GenerateArgs {
        self.last
            .lock()
            .unwrap()
            .clone()
            .expect("generate called")
            .1
    }
}

impl VideoGenProvider for RecordingProvider {
    fn name(&self) -> String {
        self.name.clone()
    }

    fn default_model(&self) -> Option<String> {
        Some("model-a".to_string())
    }

    fn is_available(&self) -> bool {
        true
    }

    fn capabilities(&self) -> Value {
        self.caps.lock().unwrap().clone()
    }

    fn list_models(&self) -> Vec<Value> {
        vec![json!({"id": "model-a"})]
    }

    fn generate(&self, prompt: &str, args: GenerateArgs) -> Result<Value, GenerateError> {
        *self.last.lock().unwrap() = Some((prompt.to_string(), args.clone()));
        let modality = if args.image_url.is_some() {
            "image"
        } else {
            "text"
        };
        Ok(json!({
            "success": true,
            "video": "https://example.com/v.mp4",
            "model": args.model.clone().unwrap_or_else(|| "model-a".to_string()),
            "prompt": prompt,
            "modality": modality,
            "aspect_ratio": args.aspect_ratio,
            "duration": args.duration.unwrap_or(0),
            "provider": self.name,
        }))
    }
}

struct RaisingProvider;

impl VideoGenProvider for RaisingProvider {
    fn name(&self) -> String {
        "raises".to_string()
    }

    fn default_model(&self) -> Option<String> {
        Some("m".to_string())
    }

    fn is_available(&self) -> bool {
        true
    }

    fn capabilities(&self) -> Value {
        json!({"modalities": ["text"]})
    }

    fn list_models(&self) -> Vec<Value> {
        vec![]
    }

    fn generate(&self, _prompt: &str, _args: GenerateArgs) -> Result<Value, GenerateError> {
        Err(GenerateError::Failed("boom".to_string()))
    }
}

struct NonDictProvider;

impl VideoGenProvider for NonDictProvider {
    fn name(&self) -> String {
        "nondict".to_string()
    }

    fn default_model(&self) -> Option<String> {
        Some("m".to_string())
    }

    fn is_available(&self) -> bool {
        true
    }

    fn capabilities(&self) -> Value {
        json!({"modalities": ["text"]})
    }

    fn list_models(&self) -> Vec<Value> {
        vec![]
    }

    fn generate(&self, _prompt: &str, _args: GenerateArgs) -> Result<Value, GenerateError> {
        Ok(Value::String("not a dict".to_string()))
    }
}

// ---------------------------------------------------------------------------
// Dispatch (test_video_generation_dispatch.py)
// ---------------------------------------------------------------------------

#[test]
fn no_provider_returns_clear_error() {
    let _guard = Guard::lock();
    set_config(None, None);
    let result = parse_out(&handle_video_generate(&json!({"prompt": "a dog"}), None));
    assert_eq!(result["success"], json!(false));
    assert_eq!(result["error_type"], json!("no_provider_configured"));
}

#[test]
fn unknown_provider_returns_clear_error() {
    let _guard = Guard::lock();
    set_config(Some("ghost"), None);
    let result = parse_out(&handle_video_generate(&json!({"prompt": "a dog"}), None));
    assert_eq!(result["success"], json!(false));
    assert_eq!(result["error_type"], json!("provider_not_registered"));
    assert!(result["error"].as_str().unwrap().contains("ghost"));
}

#[test]
fn missing_prompt_is_rejected_before_provider_lookup() {
    let _guard = Guard::lock();
    set_config(None, None);
    let result = parse_out(&handle_video_generate(&json!({}), None));
    assert_eq!(
        result,
        json!({"error": "prompt is required for video generation"})
    );
}

#[test]
fn edit_operations_are_rejected() {
    let _guard = Guard::lock();
    let provider = RecordingProvider::new("fake");
    register_video_gen_provider(provider);
    set_config(Some("fake"), None);
    for args in [
        json!({"prompt": "a dog", "operation": "extend"}),
        json!({"prompt": "a dog", "video_url": "https://example.com/v.mp4"}),
    ] {
        let result = parse_out(&handle_video_generate(&args, None));
        assert!(result.get("error").is_some(), "{args}");
        assert!(result["error"]
            .as_str()
            .unwrap()
            .contains("only supports text-to-video"));
    }
}

#[test]
fn upscale_forwarded_when_set_and_omitted_when_unset() {
    let _guard = Guard::lock();
    let provider = RecordingProvider::new("fake");
    register_video_gen_provider(provider.clone());
    set_config(Some("fake"), None);
    let result = parse_out(&handle_video_generate(
        &json!({"prompt": "a dog", "upscale": true}),
        None,
    ));
    assert_eq!(result["success"], json!(true));
    assert_eq!(provider.last_kwargs().upscale, Some(true));

    handle_video_generate(&json!({"prompt": "a dog"}), None);
    assert_eq!(provider.last_kwargs().upscale, None);
}

#[test]
fn local_image_path_reaches_provider_as_data_url() {
    let _guard = Guard::lock();
    // Upstream `_inline_local_sources` resolves the still through the
    // guarded resolver; the hook seam stands in for the image pipeline.
    set_video_gen_inline_hook(Some(Arc::new(|sources: Vec<String>| {
        Ok(sources
            .into_iter()
            .map(|s| {
                if s.starts_with("http") || s.starts_with("data:") {
                    s
                } else {
                    "data:image/png;base64,AAA".to_string()
                }
            })
            .collect())
    })));
    let provider = RecordingProvider::new("fake");
    register_video_gen_provider(provider.clone());
    set_config(Some("fake"), None);
    let result = parse_out(&handle_video_generate(
        &json!({"prompt": "a dog", "image_url": "/tmp/still.png",
                "reference_image_urls": ["https://example.com/ref.png"]}),
        None,
    ));
    assert_eq!(result["success"], json!(true));
    let kwargs = provider.last_kwargs();
    assert!(kwargs
        .image_url
        .as_deref()
        .unwrap()
        .starts_with("data:image/png;base64,"));
    assert_eq!(
        kwargs.reference_image_urls,
        Some(vec!["https://example.com/ref.png".to_string()])
    );
}

#[test]
fn inline_images_shrink_only_under_a_declared_budget() {
    let _guard = Guard::lock();
    let big = format!("data:image/png;base64,{}", "A".repeat(300_000));
    // No budget: the caller's data URL arrives byte-for-byte.
    let provider = RecordingProvider::new("fake");
    register_video_gen_provider(provider.clone());
    set_config(Some("fake"), None);
    let result = parse_out(&handle_video_generate(
        &json!({"prompt": "a dog", "image_url": big}),
        None,
    ));
    assert_eq!(result["success"], json!(true));
    assert_eq!(provider.last_kwargs().image_url.as_deref(), Some(big.as_str()));

    // Declared budget: sources are downscaled to fit it.
    clear_video_gen_providers();
    let capped = RecordingProvider::with_caps(
        "fake",
        json!({"modalities": ["text", "image"], "max_inline_image_chars": 200_000}),
    );
    register_video_gen_provider(capped.clone());
    set_config(Some("fake"), None);
    let result = parse_out(&handle_video_generate(
        &json!({"prompt": "a dog", "image_url": big}),
        None,
    ));
    assert_eq!(result["success"], json!(true));
    let sent = capped.last_kwargs().image_url.unwrap();
    assert!(sent.starts_with("data:image/"));
    assert!(sent.len() <= 200_000);
}

#[test]
fn provider_exception_maps_to_provider_exception_envelope() {
    let _guard = Guard::lock();
    register_video_gen_provider(Arc::new(RaisingProvider));
    set_config(Some("raises"), None);
    let result = parse_out(&handle_video_generate(&json!({"prompt": "a dog"}), None));
    assert_eq!(result["success"], json!(false));
    assert_eq!(result["error_type"], json!("provider_exception"));
    assert!(result["error"].as_str().unwrap().contains("boom"));
    assert_eq!(result["provider"], json!("raises"));
}

#[test]
fn non_dict_result_maps_to_provider_contract() {
    let _guard = Guard::lock();
    register_video_gen_provider(Arc::new(NonDictProvider));
    set_config(Some("nondict"), None);
    let result = parse_out(&handle_video_generate(&json!({"prompt": "a dog"}), None));
    assert_eq!(result["success"], json!(false));
    assert_eq!(result["error_type"], json!("provider_contract"));
}

#[test]
fn confine_error_short_circuits_dispatch() {
    let _guard = Guard::lock();
    let provider = RecordingProvider::new("fake");
    register_video_gen_provider(provider);
    set_config(Some("fake"), None);
    set_video_gen_confine_hook(Some(Arc::new(
        |image_url: Option<String>,
         refs: Option<Vec<String>>,
         _task_id: Option<String>| {
            (
                image_url,
                refs,
                Some("{\"error\":\"denied\"}".to_string()),
            )
        },
    )));
    let raw = handle_video_generate(&json!({"prompt": "a dog", "image_url": "x"}), None);
    assert_eq!(parse_out(&raw), json!({"error": "denied"}));
}

#[test]
fn check_fn_true_when_a_provider_is_available() {
    let _guard = Guard::lock();
    assert!(!check_video_generation_requirements());
    register_video_gen_provider(RecordingProvider::new("fake"));
    assert!(check_video_generation_requirements());
}

// ---------------------------------------------------------------------------
// Coercions
// ---------------------------------------------------------------------------

#[test]
fn coerce_int_matches_python_int() {
    assert_eq!(coerce_int(&Value::Null), None);
    assert_eq!(coerce_int(&json!("")), None);
    assert_eq!(coerce_int(&json!(5)), Some(5));
    assert_eq!(coerce_int(&json!("7")), Some(7));
    assert_eq!(coerce_int(&json!("  7  ")), Some(7));
    assert_eq!(coerce_int(&json!(true)), Some(1));
    assert_eq!(coerce_int(&json!(false)), Some(0));
    assert_eq!(coerce_int(&json!(3.9)), Some(3));
    assert_eq!(coerce_int(&json!("3.9")), None);
    assert_eq!(coerce_int(&json!("abc")), None);
    assert_eq!(coerce_int(&json!([])), None);
}

#[test]
fn coerce_bool_matches_bool_words() {
    for word in ["true", "1", "yes", "on", " True ", "YES"] {
        assert_eq!(coerce_bool(&json!(word)), Some(true), "{word}");
    }
    for word in ["false", "0", "no", "off", " Off "] {
        assert_eq!(coerce_bool(&json!(word)), Some(false), "{word}");
    }
    assert_eq!(coerce_bool(&json!(true)), Some(true));
    assert_eq!(coerce_bool(&json!(false)), Some(false));
    assert_eq!(coerce_bool(&json!("maybe")), None);
    assert_eq!(coerce_bool(&json!(2)), None);
    assert_eq!(coerce_bool(&Value::Null), None);
}

#[test]
fn normalize_reference_images_filters_blanks() {
    assert_eq!(
        normalize_reference_images(&json!(" https://a.example/x ")),
        Some(vec!["https://a.example/x".to_string()])
    );
    assert_eq!(normalize_reference_images(&json!("   ")), None);
    assert_eq!(
        normalize_reference_images(&json!([" a ", "", 1, "b"])),
        Some(vec!["a".to_string(), "b".to_string()])
    );
    assert_eq!(normalize_reference_images(&json!([])), None);
    assert_eq!(normalize_reference_images(&json!(42)), None);
    assert_eq!(normalize_reference_images(&Value::Null), None);
}

#[test]
fn error_response_shape_matches_provider_envelope() {
    assert_eq!(
        error_response("e", "t", "p", "m", "q", "16:9"),
        json!({
            "success": false, "video": null, "error": "e", "error_type": "t",
            "model": "m", "prompt": "q", "aspect_ratio": "16:9", "provider": "p",
        })
    );
}

#[test]
fn fit_inline_budget_partitions_like_upstream() {
    // Under budget: returned as-is.
    let urls = vec!["data:a".to_string(), "https://x.example/v".to_string()];
    assert_eq!(fit_inline_budget(urls.clone(), 100), urls);
    // Over budget: only the data: URLs shrink, remote URLs pass through.
    let urls = vec![format!("data:{}", "A".repeat(100)), "https://x.example/v".to_string()];
    let fitted = fit_inline_budget(urls, 10);
    assert_eq!(fitted[1], "https://x.example/v");
    assert!(fitted[0].starts_with("data:"));
    assert!(fitted[0].len() <= 10);
}

// ---------------------------------------------------------------------------
// Static schema + constants
// ---------------------------------------------------------------------------

#[test]
fn static_schema_carries_prompt_only_required() {
    assert_eq!(VIDEO_GENERATE_SCHEMA["name"], json!("video_generate"));
    assert_eq!(
        VIDEO_GENERATE_SCHEMA["parameters"]["required"],
        json!(["prompt"])
    );
    let props = VIDEO_GENERATE_SCHEMA["parameters"]["properties"]
        .as_object()
        .unwrap();
    for key in ["prompt", "duration", "aspect_ratio", "resolution"] {
        assert!(props.contains_key(key), "{key}");
    }
    // `#83080 ruling`: no `model` — the backend is user configuration.
    assert!(!props.contains_key("model"));
    // `#95681 diet`: capability-gated args are added dynamically only.
    for key in ["negative_prompt", "audio", "seed", "upscale", "image_url"] {
        assert!(!props.contains_key(key), "{key}");
    }
    assert_eq!(
        VIDEO_GENERATE_SCHEMA["parameters"]["properties"]["aspect_ratio"]["default"],
        json!(DEFAULT_ASPECT_RATIO)
    );
}

#[test]
fn provider_constants_match_upstream() {
    assert_eq!(
        COMMON_ASPECT_RATIOS,
        ["16:9", "9:16", "1:1", "4:3", "3:4", "3:2", "2:3", "21:9"]
    );
    assert_eq!(DEFAULT_ASPECT_RATIO, "16:9");
    assert_eq!(COMMON_RESOLUTIONS, ["480p", "540p", "720p", "768p", "1080p"]);
    assert_eq!(DEFAULT_RESOLUTION, "720p");
    assert_eq!(
        VIDEO_GENERATE_COMPAT_ARGS,
        [
            "operation",
            "video_url",
            "image_url",
            "reference_image_urls",
            "negative_prompt",
            "audio",
            "seed",
            "upscale"
        ]
    );
    assert!(GENERIC_DESCRIPTION.contains("image_url"));
}

// ---------------------------------------------------------------------------
// Dynamic schema (test_video_generate_schema.py)
// ---------------------------------------------------------------------------

/// Fake backend with the given capabilities + model catalog entry, wired
/// as the active provider. PARITY: `_schema_with`.
fn schema_with_caps(caps: Value, model_meta: Option<Value>) -> Value {
    struct Prov {
        caps: Value,
        meta: Option<Value>,
    }
    impl VideoGenProvider for Prov {
        fn name(&self) -> String {
            "fake".to_string()
        }
        fn default_model(&self) -> Option<String> {
            Some("m1".to_string())
        }
        fn is_available(&self) -> bool {
            true
        }
        fn capabilities(&self) -> Value {
            self.caps.clone()
        }
        fn list_models(&self) -> Vec<Value> {
            vec![match &self.meta {
                Some(meta) => {
                    let mut m = meta.clone();
                    m["id"] = json!("m1");
                    m
                }
                None => json!({"id": "m1"}),
            }]
        }
        fn generate(&self, _prompt: &str, _args: GenerateArgs) -> Result<Value, GenerateError> {
            Ok(json!({}))
        }
    }
    clear_video_gen_providers();
    register_video_gen_provider(Arc::new(Prov { caps, meta: model_meta }));
    set_config(None, Some("m1"));
    build_dynamic_video_schema()
}

fn props(schema: &Value) -> &serde_json::Map<String, Value> {
    schema["parameters"]["properties"].as_object().unwrap()
}

#[test]
fn full_featured_backend_gets_all_params() {
    let _guard = Guard::lock();
    let schema = schema_with_caps(
        json!({
            "modalities": ["text", "image"],
            "aspect_ratios": ["16:9"], "resolutions": ["720p"],
            "min_duration": 2, "max_duration": 12,
            "supports_audio": true, "supports_negative_prompt": true,
            "supports_seed": true, "supports_upscale": true,
            "max_reference_images": 7,
        }),
        None,
    );
    let p = props(&schema);
    for key in [
        "image_url",
        "reference_image_urls",
        "negative_prompt",
        "audio",
        "seed",
        "upscale",
    ] {
        assert!(p.contains_key(key), "{key}");
    }
    assert_eq!(p["reference_image_urls"]["maxItems"], json!(7));
    assert_eq!(p["duration"]["minimum"], json!(2));
    assert_eq!(p["duration"]["maximum"], json!(12));
    assert_eq!(p["aspect_ratio"]["enum"], json!(["16:9"]));
}

#[test]
fn minimal_backend_gets_bare_params() {
    let _guard = Guard::lock();
    let schema = schema_with_caps(
        json!({
            "modalities": ["text"],
            "supports_audio": false, "supports_negative_prompt": false,
            "supports_seed": false, "supports_upscale": false,
            "max_reference_images": 0,
        }),
        None,
    );
    let p = props(&schema);
    for key in [
        "image_url",
        "reference_image_urls",
        "negative_prompt",
        "audio",
        "seed",
        "upscale",
    ] {
        assert!(!p.contains_key(key), "{key}");
    }
    assert!(schema["description"]
        .as_str()
        .unwrap()
        .contains("text-to-video only"));
}

#[test]
fn i2v_only_model_overrides_backend_union() {
    let _guard = Guard::lock();
    let schema = schema_with_caps(
        json!({"modalities": ["text", "image"], "max_reference_images": 0,
             "supports_audio": false, "supports_negative_prompt": false,
             "supports_seed": false, "supports_upscale": false}),
        Some(json!({"modalities": ["image"]})),
    );
    assert!(props(&schema).contains_key("image_url"));
    assert!(schema["description"]
        .as_str()
        .unwrap()
        .contains("image-to-video only"));
}

#[test]
fn no_provider_serves_prompt_only() {
    let _guard = Guard::lock();
    set_config(None, None);
    let schema = build_dynamic_video_schema();
    assert_eq!(
        props(&schema).keys().collect::<Vec<_>>(),
        vec!["prompt"]
    );
    assert!(schema["description"]
        .as_str()
        .unwrap()
        .contains("No video backend is available"));
}

#[test]
fn always_on_audio_surfaces_in_description_not_param() {
    let _guard = Guard::lock();
    let schema = schema_with_caps(
        json!({
            "modalities": ["text", "image"],
            "supports_audio": false, "audio_always_on": true,
            "supports_negative_prompt": false, "supports_seed": false,
            "supports_upscale": false, "max_reference_images": 0,
        }),
        None,
    );
    assert!(!props(&schema).contains_key("audio"));
    assert!(schema["description"]
        .as_str()
        .unwrap()
        .contains("always on"));
}

#[test]
fn aspect_ratios_tighten_to_backend_set() {
    let _guard = Guard::lock();
    let schema = schema_with_caps(
        json!({"modalities": ["text"], "aspect_ratios": ["21:9"],
             "supports_audio": false, "supports_negative_prompt": false,
             "supports_seed": false, "supports_upscale": false,
             "max_reference_images": 0}),
        None,
    );
    assert_eq!(props(&schema)["aspect_ratio"]["enum"], json!(["21:9"]));
}
