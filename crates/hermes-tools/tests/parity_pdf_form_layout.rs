//! Parity oracles for skills/productivity/pdf/scripts/pdf_form_layout.py
//! @ a6d60ed, mirroring upstream tests/test_pdf_skill.py layout cases.
//!
//! Evidence tier: unit (pure JSON validation plus overlay geometry, no I/O).
//!
//! DEFERRED (need unported subsystems):
//! - Pixel overlay PNG assertions (`test_form_layout_overlay*`): need PIL
//!   plus a pypdfium2/pdftoppm backend; [`render_overlay`] documents the
//!   seam and these tests pin the no-backend shape instead.

use hermes_tools::pdf_form_layout::{
    available_backends, box_gap, boxes_overlap, check_box, missing_hints, overlay_plan, page_size,
    render_overlay, to_px, validate, MAX_LABEL_GAP, MIN_H, MIN_TEXT_H, MIN_W,
};
use serde_json::{Value, json};

/// Upstream `FORM_SPEC` (test_pdf_skill.py lines 212-227), verbatim geometry.
fn form_spec() -> Value {
    json!({
        "title": "Example Intake Form",
        "page_size": "A4",
        "fields": [
            {"name": "surname", "type": "text", "page": 1, "label": "Surname",
             "label_box": [72, 700, 150, 714], "entry_box": [160, 696, 400, 716]},
            {"name": "agree", "type": "checkbox", "page": 1, "label": "I agree",
             "label_box": [72, 660, 150, 674], "entry_box": [160, 658, 176, 674]},
            {"name": "color", "type": "radio", "page": 1, "label": "Color",
             "label_box": [72, 620, 150, 634], "entry_box": [160, 616, 400, 636],
             "options": ["red", "blue"], "value": "blue"},
            {"name": "size", "type": "dropdown", "page": 1, "label": "Size",
             "label_box": [72, 580, 150, 594], "entry_box": [160, 576, 300, 596],
             "options": ["small", "large"], "value": "small"},
        ],
    })
}

/// Upstream `test_form_layout_valid_spec`: clean spec validates.
#[test]
fn valid_spec_ok() {
    let report = validate(&form_spec());
    assert_eq!(report["ok"], json!(true));
    assert_eq!(report["errors"], json!(0));
    assert_eq!(report["field_count"], json!(4));
    let fields = report["fields"].as_array().expect("fields array");
    assert!(fields.iter().all(|f| f["ok"] == json!(true)));
    let w = report["page_size"][0].as_f64().expect("width");
    let h = report["page_size"][1].as_f64().expect("height");
    assert!((w - 595.27).abs() < 1e-9);
    assert!((h - 841.89).abs() < 1e-9);
}

/// Upstream `test_form_layout_detects_problems`: each failure class fires.
#[test]
fn detects_problems() {
    let bad = json!({
        "page_size": "A4",
        "fields": [
            {"name": "wide", "type": "text", "page": 1, "label": "Wide",
             "label_box": [10, 700, 60, 714], "entry_box": [70, 696, 900, 716]},
            {"name": "one", "type": "text", "page": 1, "label": "One",
             "label_box": [10, 600, 60, 614], "entry_box": [70, 596, 300, 616]},
            {"name": "two", "type": "text", "page": 1, "label": "Two",
             "label_box": [10, 560, 60, 574], "entry_box": [200, 600, 400, 620]},
            {"name": "lost", "type": "text", "page": 1, "label": "Lost",
             "label_box": [10, 100, 60, 114], "entry_box": [400, 500, 500, 520]},
            {"name": "tiny", "type": "text", "page": 1,
             "entry_box": [10, 50, 14, 54]},
        ],
    });
    let report = validate(&bad);
    assert_eq!(report["ok"], json!(false));
    let fields = report["fields"].as_array().expect("fields array");
    let by_name: std::collections::HashMap<&str, &Value> = fields
        .iter()
        .map(|f| (f["name"].as_str().expect("name"), f))
        .collect();
    let problems = |name: &str| -> Vec<&str> {
        by_name[name]["problems"]
            .as_array()
            .expect("problems array")
            .iter()
            .map(|p| p.as_str().expect("problem text"))
            .collect()
    };
    assert!(problems("wide").iter().any(|p| p.contains("bounds")));
    assert!(
        problems("two")
            .iter()
            .any(|p| p.contains("overlaps field"))
    );
    assert!(
        problems("lost")
            .iter()
            .any(|p| p.contains("from its entry"))
    );
    assert!(
        problems("tiny")
            .iter()
            .any(|p| p.contains("minimum size"))
    );
    // No label key: only entry problems, never label problems.
    assert!(
        problems("tiny")
            .iter()
            .all(|p| !p.contains("label"))
    );
    // First of the overlapping pair reports clean.
    assert_eq!(by_name["one"]["ok"], json!(true));
}

// Upstream `_page_size`: default, alias, explicit pair.
#[test]
fn page_size_variants() {
    assert_eq!(page_size(&json!({})), (595.27, 841.89));
    assert_eq!(page_size(&json!({"page_size": "A4"})), (595.27, 841.89));
    assert_eq!(page_size(&json!({"page_size": "letter"})), (612.0, 792.0));
    assert_eq!(page_size(&json!({"page_size": "Letter"})), (612.0, 792.0));
    assert_eq!(
        page_size(&json!({"page_size": [600, 800]})),
        (600.0, 800.0)
    );
    assert_eq!(
        page_size(&json!({"page_size": "tabloid"})),
        (595.27, 841.89)
    );
}

// Upstream `min_h`: text/dropdown need 12pt, checkbox needs 8pt.
#[test]
fn min_height_typing() {
    // 20x10 box: tall enough for a checkbox, too short for text.
    let entry = json!([0, 0, 20, 10]);
    let text_spec = json!({"fields": [{"name": "t", "type": "text", "entry_box": entry}]});
    let check_spec =
        json!({"fields": [{"name": "c", "type": "checkbox", "entry_box": entry}]});
    let drop_spec =
        json!({"fields": [{"name": "d", "type": "dropdown", "entry_box": entry}]});
    assert_eq!(validate(&text_spec)["ok"], json!(false));
    assert_eq!(validate(&check_spec)["ok"], json!(true));
    assert_eq!(validate(&drop_spec)["ok"], json!(false));
    // Constants match the upstream module attributes.
    assert_eq!((MIN_W, MIN_H, MIN_TEXT_H, MAX_LABEL_GAP), (8.0, 8.0, 12.0, 150.0));
}

// Upstream `_check_box`: missing and malformed shapes.
#[test]
fn missing_and_malformed_boxes() {
    let missing = check_box(None, 595.27, 841.89, MIN_W, MIN_TEXT_H, "entry");
    assert!(missing.iter().any(|p| p.contains("missing")));
    let malformed = check_box(
        Some(&json!([10, 10, 5, 20])),
        595.27,
        841.89,
        MIN_W,
        MIN_TEXT_H,
        "entry",
    );
    assert!(malformed.iter().any(|p| p.contains("malformed")));
    // A malformed entry never accuses another field of overlap.
    let spec = json!({"fields": [
        {"name": "bad", "type": "text", "entry_box": [10, 10, 5, 20]},
        {"name": "good", "type": "text", "entry_box": [10, 10, 100, 30]},
    ]});
    let report = validate(&spec);
    let good = report["fields"]
        .as_array()
        .expect("fields")
        .iter()
        .find(|f| f["name"] == json!("good"))
        .expect("good field");
    assert!(
        !good["problems"]
            .as_array()
            .expect("problems")
            .iter()
            .any(|p| p.as_str().unwrap_or("").contains("overlaps field"))
    );
}

// Label pairing: far label gaps, overlapping labels.
#[test]
fn label_gap_and_self_overlap() {
    let far = json!({"fields": [{"name": "f", "type": "text", "label": "F",
        "label_box": [10, 100, 60, 114], "entry_box": [400, 500, 500, 520]}]});
    let far_problems = validate(&far)["fields"][0]["problems"].clone();
    assert!(
        far_problems
            .as_array()
            .expect("problems")
            .iter()
            .any(|p| p.as_str().unwrap_or("").contains("from its entry"))
    );
    let same = json!({"fields": [{"name": "s", "type": "checkbox", "label": "S",
        "label_box": [70, 696, 400, 716], "entry_box": [70, 696, 400, 716]}]});
    let same_problems = validate(&same)["fields"][0]["problems"].clone();
    assert!(
        same_problems
            .as_array()
            .expect("problems")
            .iter()
            .any(|p| p.as_str().unwrap_or("").contains("overlaps its own entry_box"))
    );
}

// Overlaps are per-page: identical boxes on different pages are clean.
#[test]
fn cross_page_no_overlap() {
    let spec = json!({"fields": [
        {"name": "a", "type": "checkbox", "page": 1, "entry_box": [70, 596, 300, 616]},
        {"name": "b", "type": "checkbox", "page": 2, "entry_box": [70, 596, 300, 616]},
    ]});
    let report = validate(&spec);
    assert_eq!(report["ok"], json!(true));
}

// Upstream `_boxes_overlap` / `_box_gap` edge semantics.
#[test]
fn overlap_and_gap_edges() {
    let a = [0.0, 0.0, 10.0, 10.0];
    let touching = [10.0, 0.0, 20.0, 10.0];
    let over = [5.0, 5.0, 15.0, 15.0];
    assert!(!boxes_overlap(&a, &touching));
    assert!(boxes_overlap(&a, &over));
    assert_eq!(box_gap(&a, &touching), 0.0);
    assert_eq!(box_gap(&a, &over), 0.0);
    let far = [13.0, 14.0, 20.0, 20.0];
    assert!((box_gap(&a, &far) - 5.0).abs() < 1e-9);
}

// Upstream `to_px`: points to pixels with flipped y.
#[test]
fn to_px_mapping() {
    let scale = 100.0 / 72.0;
    let img_h = 841.89 * scale;
    let px = to_px(&[72.0, 696.0, 400.0, 716.0], scale, img_h);
    assert_eq!(px[0], 72.0 * scale);
    assert_eq!(px[2], 400.0 * scale);
    assert_eq!(px[1], img_h - 716.0 * scale);
    assert_eq!(px[3], img_h - 696.0 * scale);
    assert!(px[0] < px[2] && px[1] < px[3]);
}

// No-backend shape: mirrors upstream when no rasterizer is installed.
#[test]
fn overlay_no_backend_shape() {
    assert!(available_backends().is_empty());
    let hints = missing_hints();
    assert_eq!(hints.len(), 2);
    assert!(hints[0].contains("pypdfium2"));
    assert!(hints[1].contains("pdftoppm"));
    let with_pdf = render_overlay(&form_spec(), Some("form.pdf"), 1, "o.png", 100.0);
    assert_eq!(with_pdf["rendered"], json!(false));
    assert!(with_pdf["missing"].as_array().expect("missing").len() == 2);
    // Blank page also skips drawing here: no image writer is vendored
    // (upstream renders blank pages via PIL). Validation is unaffected.
    let blank = render_overlay(&form_spec(), None, 1, "o.png", 100.0);
    assert_eq!(blank["rendered"], json!(false));
}

// Draw-loop geometry without an image writer: scale, size, paging, legend.
#[test]
fn overlay_plan_geometry() {
    let plan = overlay_plan(&form_spec(), 1, 100.0);
    let scale = 100.0 / 72.0;
    assert!((plan["scale"].as_f64().expect("scale") - scale).abs() < 1e-9);
    assert_eq!(plan["size"], json!([826, 1169]));
    assert_eq!(plan["entries"].as_array().expect("entries").len(), 4);
    assert_eq!(plan["labels"].as_array().expect("labels").len(), 4);
    assert_eq!(plan["legend"]["entry_box"], json!("red"));
    assert_eq!(plan["legend"]["label_box"], json!("blue"));
    let other = overlay_plan(&form_spec(), 2, 100.0);
    assert!(other["entries"].as_array().expect("entries").is_empty());
    assert!(other["labels"].as_array().expect("labels").is_empty());
}
