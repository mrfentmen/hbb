//! Parity oracles for
//! `optional-skills/creative/comfyui/scripts/extract_schema.py` @ a6d60ed.
//!
//! Upstream ships no dedicated test; the contract below is the script's own
//! observable behavior: type inference, link tracing (incl. Reroute hops and
//! loop guard), positive/negative prompt resolution, parameter extraction
//! with symmetric duplicate renaming, model/embedding dependencies, and the
//! summary flags.
//!
//! Evidence tier: unit. Command: cargo test -p hermes-tools --test parity_comfyui_extract_schema
//! (deferred to CI — agent execution disabled).

use hermes_tools::comfyui_extract_schema::{
    embedding_names_in_text, embedding_refs, extract_schema, find_negative_prompt_node,
    find_positive_prompt_node, infer_type, is_api_format, is_link, model_dependencies,
    trace_to_node, unwrap_workflow, MODEL_LOADER_ENTRIES, OUTPUT_NODES, PARAM_PATTERNS,
    PROMPT_FIELDS,
};
use serde_json::json;

fn workflow() -> serde_json::Value {
    json!({
        "1": {"class_type": "CheckpointLoaderSimple", "inputs": {"ckpt_name": "sd15.safetensors"}},
        "2": {"class_type": "CLIPTextEncode", "inputs": {"text": "a cat embedding:EasyNegative"}} ,
        "3": {"class_type": "CLIPTextEncode", "_meta": {"title": "Negative prompt"}, "inputs": {"text": "blurry"}},
        "4": {"class_type": "KSampler", "inputs": {
            "seed": 42, "steps": 20, "cfg": 7.5,
            "sampler_name": "euler", "scheduler": "normal", "denoise": 1.0,
            "positive": ["2", 0], "negative": ["3", 0], "latent_image": ["5", 0]
        }},
        "5": {"class_type": "EmptyLatentImage", "inputs": {"width": 512, "height": 512, "batch_size": 1}},
        "6": {"class_type": "SaveImage", "inputs": {"filename_prefix": "out", "images": ["4", 0]}}
    })
}

#[test]
fn infer_type_matches_upstream_order() {
    assert_eq!(infer_type(&json!(true)), "bool");
    assert_eq!(infer_type(&json!(1)), "int");
    assert_eq!(infer_type(&json!(1.5)), "float");
    assert_eq!(infer_type(&json!("x")), "string");
    assert_eq!(infer_type(&json!(["2", 0])), "link");
    assert_eq!(infer_type(&json!({"a": 1})), "object");
    assert_eq!(infer_type(&json!(null)), "unknown");
}

#[test]
fn is_link_shape() {
    assert!(is_link(&json!(["2", 0])));
    assert!(!is_link(&json!(["2", "0"])));
    assert!(!is_link(&json!(["2"])));
    assert!(!is_link(&json!("x")));
    assert!(!is_link(&json!(42)));
}

#[test]
fn unwrap_variants_match_common() {
    let wf = workflow();
    assert_eq!(unwrap_workflow(&wf).unwrap(), wf);
    let wrapped = json!({"prompt": wf.clone()});
    assert_eq!(unwrap_workflow(&wrapped).unwrap(), wf);
    let editor = json!({"nodes": [], "links": []});
    assert!(unwrap_workflow(&editor).unwrap_err().contains("editor format"));
    assert!(!is_api_format(&editor));
    assert!(is_api_format(&wf));
    let bad = json!({"1": {"inputs": {}}});
    assert!(unwrap_workflow(&bad).unwrap_err().contains("API format"));
}

#[test]
fn trace_direct_and_reroute_and_loop() {
    let wf = json!({
        "2": {"class_type": "CLIPTextEncode", "inputs": {"text": "hi"}},
        "7": {"class_type": "Reroute", "inputs": {"x": ["2", 0]}},
        "8": {"class_type": "KSampler", "inputs": {"positive": ["7", 0]}}
    });
    assert_eq!(trace_to_node(&wf, &json!(["2", 0])).as_deref(), Some("2"));
    assert_eq!(trace_to_node(&wf, &json!(["7", 0])).as_deref(), Some("2"));
    assert_eq!(trace_to_node(&wf, &json!("x")), None);
    assert_eq!(trace_to_node(&wf, &json!(["99", 0])), None);
    let looping = json!({
        "a": {"class_type": "Reroute", "inputs": {"x": ["b", 0]}},
        "b": {"class_type": "Reroute", "inputs": {"x": ["a", 0]}}
    });
    let back = trace_to_node(&looping, &json!(["a", 0]));
    assert!(back == Some("a".to_string()) || back == Some("b".to_string()));
}

#[test]
fn prompt_nodes_traced_by_connection_not_title() {
    let wf = workflow();
    assert_eq!(find_positive_prompt_node(&wf).as_deref(), Some("2"));
    assert_eq!(find_negative_prompt_node(&wf).as_deref(), Some("3"));
}

#[test]
fn extract_parameters_and_summary() {
    let schema = extract_schema(&workflow());
    let params = schema["parameters"].as_object().unwrap();
    assert_eq!(params["prompt"]["node_id"], json!("2"));
    assert_eq!(params["negative_prompt"]["node_id"], json!("3"));
    assert_eq!(params["seed"]["value"], json!(42));
    assert_eq!(params["seed"]["type"], json!("int"));
    assert_eq!(params["cfg"]["type"], json!("float"));
    assert_eq!(params["width"]["value"], json!(512));
    assert_eq!(params["ckpt_name"]["value"], json!("sd15.safetensors"));
    // Link-valued inputs are not controllable.
    assert!(!params.values().any(|p| p["field"] == json!("positive")));
    assert_eq!(schema["output_nodes"], json!(["6"]));
    let summary = &schema["summary"];
    assert_eq!(summary["output_node_count"], json!(1));
    assert_eq!(summary["has_negative_prompt"], json!(true));
    assert_eq!(summary["has_seed"], json!(true));
    assert_eq!(summary["is_video_workflow"], json!(false));
    assert_eq!(
        summary["parameter_count"],
        json!(params.len() as u64)
    );
}

#[test]
fn duplicate_friendly_names_all_get_suffix() {
    let wf = json!({
        "2": {"class_type": "CLIPTextEncode", "inputs": {"text": "one"}},
        "3": {"class_type": "CLIPTextEncode", "inputs": {"text": "two"}}
    });
    let schema = extract_schema(&wf);
    let params = schema["parameters"].as_object().unwrap();
    assert!(!params.contains_key("prompt"));
    assert!(params.contains_key("prompt_2"));
    assert!(params.contains_key("prompt_3"));
    assert_eq!(params["prompt_2"]["alias_of"], json!("prompt"));
    assert_eq!(params["prompt_3"]["alias_of"], json!("prompt"));
}

#[test]
fn meta_title_fallback_names_negative_prompt() {
    let wf = json!({
        "9": {"class_type": "CLIPTextEncode", "_meta": {"title": "NEGATIVE"}, "inputs": {"text": "bad"}}
    });
    let schema = extract_schema(&wf);
    let params = schema["parameters"].as_object().unwrap();
    assert_eq!(params["negative_prompt"]["node_id"], json!("9"));
    assert_eq!(schema["summary"]["has_negative_prompt"], json!(true));
}

#[test]
fn model_and_embedding_dependencies() {
    let wf = workflow();
    let deps = model_dependencies(&wf);
    assert_eq!(deps.len(), 1);
    assert_eq!(deps[0]["node_id"], json!("1"));
    assert_eq!(deps[0]["folder"], json!("checkpoints"));
    assert_eq!(deps[0]["value"], json!("sd15.safetensors"));
    let refs = embedding_refs(&wf);
    assert_eq!(refs, vec![("2".to_string(), "EasyNegative".to_string())]);
    assert_eq!(
        embedding_names_in_text("a embedding:foo.safetensors bar"),
        vec!["foo".to_string()]
    );
    let schema = extract_schema(&wf);
    let emb = schema["embedding_dependencies"].as_array().unwrap();
    assert_eq!(emb.len(), 1);
    assert_eq!(emb[0]["embedding_name"], json!("EasyNegative"));
    assert_eq!(emb[0]["field"], json!("text"));
    assert_eq!(emb[0]["folder"], json!("embeddings"));
    assert_eq!(schema["summary"]["embedding_dep_count"], json!(1));
    assert_eq!(schema["summary"]["model_dep_count"], json!(1));
}

#[test]
fn video_output_sets_flag_and_seed_suffix_counts() {
    let wf = json!({
        "1": {"class_type": "KSampler", "inputs": {"seed": 1}},
        "2": {"class_type": "KSamplerAdvanced", "inputs": {"noise_seed": 2}},
        "3": {"class_type": "VHS_VideoCombine", "inputs": {"frame_rate": 24}}
    });
    let schema = extract_schema(&wf);
    assert_eq!(schema["summary"]["is_video_workflow"], json!(true));
    assert_eq!(schema["summary"]["has_seed"], json!(true));
    let params = schema["parameters"].as_object().unwrap();
    assert!(params.contains_key("seed_1"));
    assert!(params.contains_key("seed_2"));
}

#[test]
fn catalogs_cover_upstream_contract() {
    assert_eq!(PARAM_PATTERNS.len(), 117);
    assert!(PARAM_PATTERNS.contains(&("KSampler", "seed", "seed")));
    assert!(PARAM_PATTERNS.contains(&("VHS_VideoCombine", "frame_rate", "frame_rate")));
    assert!(OUTPUT_NODES.contains(&"SaveImage"));
    assert!(OUTPUT_NODES.contains(&"VHS_VideoCombine"));
    assert_eq!(MODEL_LOADER_ENTRIES.len(), 32);
    assert!(MODEL_LOADER_ENTRIES.contains(&("CheckpointLoaderSimple", "ckpt_name", "checkpoints")));
    assert!(PROMPT_FIELDS.contains(&"text"));
}
