//! Controllable-parameter extraction for ComfyUI API-format workflows.
//!
//! PARITY: `optional-skills/creative/comfyui/scripts/extract_schema.py` @ a6d60ed
//! (315 LOC, missing).
//!
//! Catalogs (`OUTPUT_NODES`, `PARAM_PATTERNS`, `PROMPT_FIELDS`, model-loader
//! table, sampler family, reroute wrappers, embedding pattern) are ported from
//! `optional-skills/creative/comfyui/scripts/_common.py` @ a6d60ed, scoped to
//! what `extract_schema.py` imports (`OUTPUT_NODES`, `PARAM_PATTERNS`,
//! `PROMPT_FIELDS`, `is_link`, `iter_embedding_refs`, `iter_model_deps`,
//! `iter_nodes`, `unwrap_workflow`).
//!
//! DOCUMENTED DIVERGENCES:
//! - Upstream `fval[:120]` slices 120 chars; the excerpt takes 120 chars on
//!   char boundaries.
//! - Upstream `str(node_id).zfill(8)` pads ASCII ids with `0`; the sort key
//!   uses the same left-zero-pad to width 8 (longer ids unchanged).
//! - The `embedding:...` scan uses `fancy-regex` with the upstream pattern
//!   verbatim (the std `regex` crate has no lookahead).
//! - The `main()` CLI (file read, `--output`, `--summary-only`) is not
//!   ported; the library surface (`unwrap_workflow` + `extract_schema`) is
//!   what the skill reuses. File I/O stays with the caller.

use fancy_regex::Regex;
use once_cell::sync::Lazy;
use serde_json::{Map, Value};
use std::collections::{HashMap, HashSet};

/// Sampler nodes whose `positive` / `negative` links trace to prompt encoders.
pub const SAMPLER_NODE_FAMILY: [&str; 7] = [
    "KSampler",
    "KSamplerAdvanced",
    "SamplerCustom",
    "SamplerCustomAdvanced",
    "BasicGuider",
    "CFGGuider",
    "DualCFGGuider",
];

/// Wrapper nodes `trace_to_node` hops through.
pub const REROUTE_CLASSES: [&str; 4] = ["Reroute", "PrimitiveNode", "Note", "easy showAnything"];

/// Output-node catalog from `_common.py` @ a6d60ed.
pub const OUTPUT_NODES: [&str; 18] = [
    "SaveImage",
    "PreviewImage",
    "SaveAudio",
    "SaveVideo",
    "PreviewAudio",
    "PreviewVideo",
    "SaveAnimatedWEBP",
    "SaveAnimatedPNG",
    "VHS_VideoCombine",
    "ImageSave",
    "Image Save",
    "easy imageSave",
    "Image Save With Metadata",
    "PreviewImage|pysssss",
    "ShowText|pysssss",
    "SaveLatent",
    "SaveGLB",
    "Save3D",
];

/// Output classes that mark a video workflow in the summary.
pub const VIDEO_OUTPUT_CLASSES: [&str; 4] = [
    "VHS_VideoCombine",
    "SaveVideo",
    "SaveAnimatedWEBP",
    "SaveAnimatedPNG",
];

/// Prompt-like fields scanned for `embedding:...` references.
pub const PROMPT_FIELDS: [&str; 7] = [
    "text", "text_g", "text_l", "t5xxl", "clip_l", "positive", "negative",
];

const NEGATIVE_TITLE_HINTS: [&str; 4] = ["negative", "neg", "-prompt", "anti"];

/// Encoder classes accepted at the end of a sampler `positive`/`negative` trace.
const PROMPT_ENCODER_EXACT: [&str; 2] = ["smZ CLIPTextEncode", "BNK_CLIPTextEncodeAdvanced"];

/// Flattened `_common.MODEL_LOADERS` @ a6d60ed: (class_type, field, folder).
pub const MODEL_LOADER_ENTRIES: [(&str, &str, &str); 32] = [
    ("CheckpointLoaderSimple", "ckpt_name", "checkpoints"),
    ("CheckpointLoader", "ckpt_name", "checkpoints"),
    ("CheckpointLoader (Simple)", "ckpt_name", "checkpoints"),
    ("ImageOnlyCheckpointLoader", "ckpt_name", "checkpoints"),
    ("unCLIPCheckpointLoader", "ckpt_name", "checkpoints"),
    ("LoraLoader", "lora_name", "loras"),
    ("LoraLoaderModelOnly", "lora_name", "loras"),
    ("LoraLoaderTagsQuery", "lora_name", "loras"),
    ("VAELoader", "vae_name", "vae"),
    ("ControlNetLoader", "control_net_name", "controlnet"),
    ("DiffControlNetLoader", "control_net_name", "controlnet"),
    ("ControlNetLoaderAdvanced", "control_net_name", "controlnet"),
    ("CLIPLoader", "clip_name", "clip"),
    ("DualCLIPLoader", "clip_name1", "clip"),
    ("DualCLIPLoader", "clip_name2", "clip"),
    ("TripleCLIPLoader", "clip_name1", "clip"),
    ("TripleCLIPLoader", "clip_name2", "clip"),
    ("TripleCLIPLoader", "clip_name3", "clip"),
    ("CLIPVisionLoader", "clip_name", "clip_vision"),
    ("UNETLoader", "unet_name", "unet"),
    ("DiffusionModelLoader", "model_name", "diffusion_models"),
    ("UNETLoaderGGUF", "unet_name", "unet"),
    ("UpscaleModelLoader", "model_name", "upscale_models"),
    ("StyleModelLoader", "style_model_name", "style_models"),
    ("GLIGENLoader", "gligen_name", "gligen"),
    ("HypernetworkLoader", "hypernetwork_name", "hypernetworks"),
    ("IPAdapterModelLoader", "ipadapter_file", "ipadapter"),
    ("InstantIDModelLoader", "instantid_file", "instantid"),
    (
        "ADE_LoadAnimateDiffModel",
        "model_name",
        "animatediff_models",
    ),
    (
        "ADE_AnimateDiffLoaderWithContext",
        "model_name",
        "animatediff_models",
    ),
    (
        "ADE_AnimateDiffLoaderGen1",
        "model_name",
        "animatediff_models",
    ),
    ("PhotoMakerLoader", "photomaker_model_name", "photomaker"),
];

/// `_common.PARAM_PATTERNS` @ a6d60ed: (class_type, field, friendly name).
pub const PARAM_PATTERNS: [(&str, &str, &str); 117] = [
    ("CLIPTextEncode", "text", "prompt"),
    ("CLIPTextEncodeSDXL", "text_g", "prompt"),
    ("CLIPTextEncodeSDXL", "text_l", "prompt_l"),
    ("CLIPTextEncodeSDXLRefiner", "text", "refiner_prompt"),
    ("CLIPTextEncodeFlux", "clip_l", "prompt_l"),
    ("CLIPTextEncodeFlux", "t5xxl", "prompt"),
    ("CLIPTextEncodeFlux", "guidance", "guidance"),
    ("smZ CLIPTextEncode", "text", "prompt"),
    ("BNK_CLIPTextEncodeAdvanced", "text", "prompt"),
    ("KSampler", "seed", "seed"),
    ("KSampler", "steps", "steps"),
    ("KSampler", "cfg", "cfg"),
    ("KSampler", "sampler_name", "sampler_name"),
    ("KSampler", "scheduler", "scheduler"),
    ("KSampler", "denoise", "denoise"),
    ("KSamplerAdvanced", "noise_seed", "seed"),
    ("KSamplerAdvanced", "steps", "steps"),
    ("KSamplerAdvanced", "cfg", "cfg"),
    ("KSamplerAdvanced", "sampler_name", "sampler_name"),
    ("KSamplerAdvanced", "scheduler", "scheduler"),
    ("KSamplerAdvanced", "start_at_step", "start_at_step"),
    ("KSamplerAdvanced", "end_at_step", "end_at_step"),
    ("RandomNoise", "noise_seed", "seed"),
    ("BasicScheduler", "steps", "steps"),
    ("BasicScheduler", "scheduler", "scheduler"),
    ("BasicScheduler", "denoise", "denoise"),
    ("KSamplerSelect", "sampler_name", "sampler_name"),
    ("CFGGuider", "cfg", "cfg"),
    ("DualCFGGuider", "cfg_conds", "cfg"),
    ("DualCFGGuider", "cfg_cond2_negative", "cfg_negative"),
    ("ModelSamplingFlux", "max_shift", "max_shift"),
    ("ModelSamplingFlux", "base_shift", "base_shift"),
    ("ModelSamplingFlux", "width", "model_width"),
    ("ModelSamplingFlux", "height", "model_height"),
    ("ModelSamplingSD3", "shift", "shift"),
    ("ModelSamplingDiscrete", "sampling", "sampling"),
    ("SDTurboScheduler", "steps", "steps"),
    ("SDTurboScheduler", "denoise", "denoise"),
    ("SamplerCustom", "noise_seed", "seed"),
    ("SamplerCustom", "cfg", "cfg"),
    ("EmptyLatentImage", "width", "width"),
    ("EmptyLatentImage", "height", "height"),
    ("EmptyLatentImage", "batch_size", "batch_size"),
    ("EmptySD3LatentImage", "width", "width"),
    ("EmptySD3LatentImage", "height", "height"),
    ("EmptySD3LatentImage", "batch_size", "batch_size"),
    ("EmptyHunyuanLatentVideo", "width", "width"),
    ("EmptyHunyuanLatentVideo", "height", "height"),
    ("EmptyHunyuanLatentVideo", "length", "length"),
    ("EmptyHunyuanLatentVideo", "batch_size", "batch_size"),
    ("EmptyMochiLatentVideo", "width", "width"),
    ("EmptyMochiLatentVideo", "height", "height"),
    ("EmptyMochiLatentVideo", "length", "length"),
    ("EmptyLTXVLatentVideo", "width", "width"),
    ("EmptyLTXVLatentVideo", "height", "height"),
    ("EmptyLTXVLatentVideo", "length", "length"),
    ("LatentUpscale", "width", "upscale_width"),
    ("LatentUpscale", "height", "upscale_height"),
    ("LatentUpscaleBy", "scale_by", "scale_by"),
    ("ImageScale", "width", "width"),
    ("ImageScale", "height", "height"),
    ("LoadImage", "image", "image"),
    ("LoadImageMask", "image", "mask_image"),
    ("LoadImageOutput", "image", "image"),
    ("VHS_LoadVideo", "video", "video"),
    ("VHS_LoadAudio", "audio", "audio"),
    ("CheckpointLoaderSimple", "ckpt_name", "ckpt_name"),
    ("CheckpointLoader", "ckpt_name", "ckpt_name"),
    ("ImageOnlyCheckpointLoader", "ckpt_name", "ckpt_name"),
    ("VAELoader", "vae_name", "vae_name"),
    ("UNETLoader", "unet_name", "unet_name"),
    ("DiffusionModelLoader", "model_name", "diffusion_model_name"),
    ("UpscaleModelLoader", "model_name", "upscale_model_name"),
    ("CLIPLoader", "clip_name", "clip_name"),
    ("DualCLIPLoader", "clip_name1", "clip_name1"),
    ("DualCLIPLoader", "clip_name2", "clip_name2"),
    ("ControlNetLoader", "control_net_name", "controlnet_name"),
    ("LoraLoader", "lora_name", "lora_name"),
    ("LoraLoader", "strength_model", "lora_strength"),
    ("LoraLoader", "strength_clip", "lora_strength_clip"),
    ("LoraLoaderModelOnly", "lora_name", "lora_name"),
    ("LoraLoaderModelOnly", "strength_model", "lora_strength"),
    ("ControlNetApply", "strength", "controlnet_strength"),
    ("ControlNetApplyAdvanced", "strength", "controlnet_strength"),
    (
        "ControlNetApplyAdvanced",
        "start_percent",
        "controlnet_start",
    ),
    ("ControlNetApplyAdvanced", "end_percent", "controlnet_end"),
    ("IPAdapterAdvanced", "weight", "ipadapter_weight"),
    ("IPAdapterAdvanced", "start_at", "ipadapter_start"),
    ("IPAdapterAdvanced", "end_at", "ipadapter_end"),
    ("IPAdapter", "weight", "ipadapter_weight"),
    ("ImageUpscaleWithModel", "upscale_method", "upscale_method"),
    (
        "ADE_AnimateDiffLoaderWithContext",
        "motion_scale",
        "motion_scale",
    ),
    ("ADE_AnimateDiffLoaderGen1", "motion_scale", "motion_scale"),
    ("VHS_VideoCombine", "frame_rate", "frame_rate"),
    ("VHS_VideoCombine", "format", "video_format"),
    ("VHS_VideoCombine", "filename_prefix", "filename_prefix"),
    ("SaveImage", "filename_prefix", "filename_prefix"),
    ("HunyuanVideoSampler", "seed", "seed"),
    ("HunyuanVideoSampler", "steps", "steps"),
    ("HunyuanVideoSampler", "cfg", "cfg"),
    ("WanVideoSampler", "seed", "seed"),
    ("WanVideoSampler", "steps", "steps"),
    ("WanVideoSampler", "cfg", "cfg"),
    ("LTXVScheduler", "max_shift", "max_shift"),
    ("LTXVScheduler", "base_shift", "base_shift"),
    ("Seed (rgthree)", "seed", "seed"),
    ("Image Comparer (rgthree)", "image_a", "image"),
    (
        "Power Lora Loader (rgthree)",
        "PowerLoraLoaderHeaderWidget",
        "_lora_header",
    ),
    ("PrimitiveNode", "value", "primitive_value"),
    ("easy seed", "seed", "seed"),
    ("easy positive", "positive", "prompt"),
    ("easy negative", "negative", "negative_prompt"),
    ("easy fullLoader", "ckpt_name", "ckpt_name"),
    ("easy fullLoader", "vae_name", "vae_name"),
    ("easy fullLoader", "lora_name", "lora_name"),
    ("easy fullLoader", "positive", "prompt"),
    ("easy fullLoader", "negative", "negative_prompt"),
];

/// Upstream `EMBEDDING_REGEX` from `_common.py` @ a6d60ed.
static EMBEDDING_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(
        r"(?i)(?:^|[\s,(\[])embedding\s*:\s*([A-Za-z0-9_\-\./\\]+?)(?:\.(?:pt|safetensors|bin))?(?=[\s:,)\(\]]|$)",
    )
    .expect("embedding regex")
});

/// Port of `_common.is_link`: a `[node_id, slot]` connection pair.
pub fn is_link(value: &Value) -> bool {
    match value.as_array() {
        Some(pair) => pair.len() == 2 && pair[0].is_string() && pair[1].as_u64().is_some(),
        None => false,
    }
}

/// Port of `_common.is_api_format`.
pub fn is_api_format(workflow: &Value) -> bool {
    let obj = match workflow.as_object() {
        Some(obj) => obj,
        None => return false,
    };
    if obj.contains_key("nodes") && obj.contains_key("links") {
        return false;
    }
    obj.values().any(|v| {
        v.as_object()
            .is_some_and(|node| node.contains_key("class_type"))
    })
}

/// Port of `_common.unwrap_workflow` with verbatim error text.
pub fn unwrap_workflow(payload: &Value) -> Result<Value, String> {
    if is_api_format(payload) {
        return Ok(payload.clone());
    }
    if let Some(obj) = payload.as_object() {
        if let Some(prompt) = obj.get("prompt") {
            if is_api_format(prompt) {
                return Ok(prompt.clone());
            }
        }
        if obj.contains_key("nodes") && obj.contains_key("links") {
            return Err("Workflow is in editor format (has top-level 'nodes' and 'links' arrays). Re-export from ComfyUI using 'Workflow → Export (API)' (newer UI) or 'Save (API Format)' (older UI).".to_string());
        }
    }
    Err(
        "Workflow is not in API format. Each top-level entry must have a 'class_type' field."
            .to_string(),
    )
}

fn workflow_object(workflow: &Value) -> Option<&Map<String, Value>> {
    workflow.as_object()
}

fn node_class(node: &Value) -> &str {
    node.get("class_type")
        .and_then(|v| v.as_str())
        .unwrap_or("")
}

fn node_inputs(node: &Value) -> Option<&Map<String, Value>> {
    node.get("inputs")?.as_object()
}

fn is_prompt_encoder(class_type: &str) -> bool {
    class_type.starts_with("CLIPTextEncode") || PROMPT_ENCODER_EXACT.contains(&class_type)
}

/// Port of `infer_type`.
pub fn infer_type(value: &Value) -> &'static str {
    match value {
        Value::Bool(_) => "bool",
        Value::Number(n) => {
            if n.is_i64() || n.is_u64() {
                "int"
            } else {
                "float"
            }
        }
        Value::String(_) => "string",
        Value::Array(_) => "link",
        Value::Object(_) => "object",
        Value::Null => "unknown",
    }
}

/// Follow a `[node_id, slot]` link through Reroute / Primitive wrappers.
/// Bounded by `max_hops` and a visited-set against pathological graphs.
pub fn trace_to_node_with_hops(workflow: &Value, link: &Value, max_hops: usize) -> Option<String> {
    if !is_link(link) {
        return None;
    }
    let obj = workflow_object(workflow)?;
    let mut nid: Option<String> = link
        .as_array()
        .and_then(|p| p[0].as_str().map(|s| s.to_string()));
    let mut visited: HashSet<String> = HashSet::new();
    for _ in 0..max_hops {
        let current = nid.clone()?;
        if !visited.insert(current.clone()) {
            return nid;
        }
        let node = obj.get(&current)?;
        if !node.is_object() {
            return None;
        }
        let cls = node_class(node);
        if REROUTE_CLASSES.contains(&cls) {
            let next = node_inputs(node).and_then(|map| map.values().find(|v| is_link(v)));
            match next {
                None => return nid,
                Some(found) => {
                    nid = found
                        .as_array()
                        .and_then(|p| p[0].as_str().map(|s| s.to_string()));
                }
            }
            continue;
        }
        return nid;
    }
    nid
}

/// Port of `trace_to_node` with the upstream default of 8 hops.
pub fn trace_to_node(workflow: &Value, link: &Value) -> Option<String> {
    trace_to_node_with_hops(workflow, link, 8)
}

/// Trace a sampler `field` (`positive` / `negative`) to its prompt encoder.
fn trace_sampler_field(workflow: &Value, field: &str) -> Option<String> {
    let obj = workflow_object(workflow)?;
    for node in obj.values() {
        if !node.is_object() {
            continue;
        }
        if !SAMPLER_NODE_FAMILY.contains(&node_class(node)) {
            continue;
        }
        let inputs = node_inputs(node)?;
        let edge = inputs.get(field)?;
        if !is_link(edge) {
            continue;
        }
        let src = trace_to_node(workflow, edge)?;
        let src_node = obj.get(&src)?;
        if is_prompt_encoder(node_class(src_node)) {
            return Some(src);
        }
    }
    None
}

/// Port of `find_negative_prompt_node`.
pub fn find_negative_prompt_node(workflow: &Value) -> Option<String> {
    trace_sampler_field(workflow, "negative")
}

/// Port of `find_positive_prompt_node`.
pub fn find_positive_prompt_node(workflow: &Value) -> Option<String> {
    trace_sampler_field(workflow, "positive")
}

/// Port of `_common.iter_model_deps` as owned JSON values.
pub fn model_dependencies(workflow: &Value) -> Vec<Value> {
    let mut out = Vec::new();
    let obj = match workflow_object(workflow) {
        Some(obj) => obj,
        None => return out,
    };
    for (node_id, node) in obj.iter() {
        if !node.is_object() {
            continue;
        }
        let cls = node_class(node);
        let inputs = match node_inputs(node) {
            Some(inputs) => inputs,
            None => continue,
        };
        for (loader_class, field, folder) in MODEL_LOADER_ENTRIES {
            if cls != loader_class {
                continue;
            }
            if let Some(s) = inputs.get(field).and_then(|v| v.as_str()) {
                if !s.is_empty() {
                    out.push(serde_json::json!({
                        "node_id": node_id,
                        "class_type": cls,
                        "field": field,
                        "value": s,
                        "folder": folder,
                    }));
                }
            }
        }
    }
    out
}

/// Embedding names inside one prompt string, in match order.
pub fn embedding_names_in_text(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for caps in EMBEDDING_RE.captures_iter(text) {
        if let Ok(caps) = caps {
            if let Some(m) = caps.get(1) {
                out.push(m.as_str().to_string());
            }
        }
    }
    out
}

/// Port of `_common.iter_embedding_refs`: `(node_id, embedding_name)` pairs.
pub fn embedding_refs(workflow: &Value) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let obj = match workflow_object(workflow) {
        Some(obj) => obj,
        None => return out,
    };
    for (node_id, node) in obj.iter() {
        let inputs = match node_inputs(node) {
            Some(inputs) => inputs,
            None => continue,
        };
        for (field, val) in inputs.iter() {
            if !PROMPT_FIELDS.contains(&field.as_str()) {
                continue;
            }
            let text = match val.as_str() {
                Some(text) => text,
                None => continue,
            };
            for name in embedding_names_in_text(text) {
                out.push((node_id.clone(), name));
            }
        }
    }
    out
}

fn pad_id(node_id: &str) -> String {
    if node_id.len() >= 8 {
        return node_id.to_string();
    }
    let mut padded = String::with_capacity(8);
    for _ in 0..(8 - node_id.len()) {
        padded.push('0');
    }
    padded.push_str(node_id);
    padded
}

struct RawParam {
    name_hint: String,
    node_id: String,
    field: String,
    type_name: String,
    value: Value,
    class_type: String,
}

/// Port of `extract_schema`.
pub fn extract_schema(workflow: &Value) -> Value {
    let valid: Vec<(&String, &Value)> = match workflow_object(workflow) {
        Some(map) => map
            .iter()
            .filter(|(_, v)| v.as_object().is_some_and(|n| n.contains_key("class_type")))
            .collect(),
        None => Vec::new(),
    };

    let pos_node = find_positive_prompt_node(workflow);
    let neg_node = find_negative_prompt_node(workflow);

    let mut output_nodes: Vec<String> = Vec::new();
    let mut raw_params: Vec<RawParam> = Vec::new();

    for (node_id, node) in valid {
        let cls = node_class(node);
        if OUTPUT_NODES.contains(&cls) {
            output_nodes.push(node_id.clone());
        }
        let inputs = node_inputs(node);
        let meta_title = node
            .get("_meta")
            .and_then(|m| m.as_object())
            .and_then(|m| m.get("title"))
            .and_then(|t| t.as_str())
            .unwrap_or("")
            .to_lowercase();
        for (p_class, p_field, friendly) in PARAM_PATTERNS {
            if cls != p_class {
                continue;
            }
            let value = match inputs.and_then(|m| m.get(p_field)) {
                Some(v) => v,
                None => continue,
            };
            let t = infer_type(value);
            if t == "link" {
                continue;
            }
            let mut actual = friendly.to_string();
            if friendly == "prompt" {
                if Some(node_id.clone()) == neg_node && pos_node != neg_node {
                    actual = "negative_prompt".to_string();
                } else if Some(node_id.clone()) == pos_node {
                    actual = "prompt".to_string();
                } else if NEGATIVE_TITLE_HINTS.iter().any(|h| meta_title.contains(*h)) {
                    actual = "negative_prompt".to_string();
                }
            }
            raw_params.push(RawParam {
                name_hint: actual,
                node_id: node_id.clone(),
                field: p_field.to_string(),
                type_name: t.to_string(),
                value: value.clone(),
                class_type: cls.to_string(),
            });
        }
    }

    let mut by_name: HashMap<String, Vec<RawParam>> = HashMap::new();
    for r in raw_params {
        by_name.entry(r.name_hint.clone()).or_default().push(r);
    }

    let mut parameters = Map::new();
    for (name, mut group) in by_name {
        if group.len() == 1 {
            let r = group.remove(0);
            parameters.insert(
                name,
                serde_json::json!({
                    "node_id": r.node_id,
                    "field": r.field,
                    "type": r.type_name,
                    "value": r.value,
                    "class_type": r.class_type,
                }),
            );
        } else {
            group.sort_by(|a, b| {
                (pad_id(&a.node_id), a.field.clone()).cmp(&(pad_id(&b.node_id), b.field.clone()))
            });
            for r in group {
                let full = format!("{}_{}", name, r.node_id);
                parameters.insert(
                    full,
                    serde_json::json!({
                        "node_id": r.node_id,
                        "field": r.field,
                        "type": r.type_name,
                        "value": r.value,
                        "class_type": r.class_type,
                        "alias_of": name,
                    }),
                );
            }
        }
    }

    let model_deps = model_dependencies(workflow);

    let mut seen: HashSet<(String, String)> = HashSet::new();
    let mut embedding_deps: Vec<Value> = Vec::new();
    let workflow_obj = workflow_object(workflow);
    for (nid, emb_name) in embedding_refs(workflow) {
        if !seen.insert((nid.clone(), emb_name.clone())) {
            continue;
        }
        let mut found_field: Option<String> = None;
        let mut excerpt: Option<String> = None;
        if let Some(map) = workflow_obj {
            if let Some(node) = map.get(&nid) {
                if let Some(inputs) = node_inputs(node) {
                    for (fname, fval) in inputs.iter() {
                        if let Some(text) = fval.as_str() {
                            if PROMPT_FIELDS.contains(&fname.as_str())
                                && text.contains(emb_name.as_str())
                            {
                                found_field = Some(fname.clone());
                                excerpt = Some(text.chars().take(120).collect());
                                break;
                            }
                        }
                    }
                }
            }
        }
        embedding_deps.push(serde_json::json!({
            "node_id": nid,
            "embedding_name": emb_name,
            "field": found_field,
            "value_excerpt": excerpt,
            "folder": "embeddings",
        }));
    }

    let has_seed =
        parameters.contains_key("seed") || parameters.keys().any(|k| k.starts_with("seed_"));
    let is_video = output_nodes.iter().any(|nid| {
        workflow_object(workflow)
            .and_then(|m| m.get(nid))
            .is_some_and(|n| VIDEO_OUTPUT_CLASSES.contains(&node_class(n)))
    });

    let summary = serde_json::json!({
        "parameter_count": parameters.len(),
        "output_node_count": output_nodes.len(),
        "model_dep_count": model_deps.len(),
        "embedding_dep_count": embedding_deps.len(),
        "has_negative_prompt": parameters.contains_key("negative_prompt"),
        "has_seed": has_seed,
        "is_video_workflow": is_video,
    });

    serde_json::json!({
        "parameters": Value::Object(parameters),
        "output_nodes": output_nodes,
        "model_dependencies": model_deps,
        "embedding_dependencies": embedding_deps,
        "summary": summary,
    })
}
