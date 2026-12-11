//! Form-spec layout validation: boxes, overlaps, label pairing.
//!
//! PARITY: skills/productivity/pdf/scripts/pdf_form_layout.py @ a6d60ed
//! (168 LOC, behavior ported 1:1 except where noted).
//!
//! PORT SEAMS (documented divergences):
//! - Overlay rasterization needs PIL plus a pypdfium2/pdftoppm backend.
//!   Neither is vendored here (no new dependencies), so [`render_overlay`]
//!   returns the upstream no-backend shape
//!   (`{"rendered": false, "missing": [...]}`) for both the pdf-backed and
//!   the blank-page paths. Validation stays usable when the overlay is
//!   skipped, exactly like upstream when no rasterizer is installed.
//! - [`overlay_plan`] exposes the pure geometry half of upstream's draw
//!   loop (scale, image size, per-box pixel rects) so oracles can pin it
//!   without an image writer.

use std::collections::HashMap;

use serde_json::{Value, json};

/// Upstream `MIN_W` (line 30): minimum entry-box width in points.
pub const MIN_W: f64 = 8.0;
/// Upstream `MIN_H` (line 31): minimum entry-box height in points.
pub const MIN_H: f64 = 8.0;
/// Upstream `MIN_TEXT_H` (line 32): minimum height for text/dropdown entries.
pub const MIN_TEXT_H: f64 = 12.0;
/// Upstream `MAX_LABEL_GAP` (line 33): maximum label-to-entry gap in points.
pub const MAX_LABEL_GAP: f64 = 150.0;

/// Upstream `_boxes_overlap` (line 36): true when the rects intersect.
pub fn boxes_overlap(a: &[f64; 4], b: &[f64; 4]) -> bool {
    !(a[2] <= b[0] || b[2] <= a[0] || a[3] <= b[1] || b[3] <= a[1])
}

/// Upstream `_box_gap` (line 40): edge-to-edge distance, 0 when touching.
pub fn box_gap(a: &[f64; 4], b: &[f64; 4]) -> f64 {
    let dx = (b[0] - a[2]).max(a[0] - b[2]).max(0.0);
    let dy = (b[1] - a[3]).max(a[1] - b[3]).max(0.0);
    (dx * dx + dy * dy).sqrt()
}

/// Upstream `_page_size` (line 46): A4 default, `letter` alias, explicit pair.
pub fn page_size(spec: &Value) -> (f64, f64) {
    const A4: (f64, f64) = (595.27, 841.89);
    const LETTER: (f64, f64) = (612.0, 792.0);
    match spec.get("page_size") {
        Some(Value::Array(pair)) if pair.len() == 2 => {
            match (json_num(&pair[0]), json_num(&pair[1])) {
                (Some(x), Some(y)) => (x, y),
                _ => A4,
            }
        }
        Some(Value::String(name)) if name.to_lowercase() == "letter" => LETTER,
        _ => A4,
    }
}

/// Upstream `available_backends` (via `_raster`): no rasterizer is vendored
/// in this crate, so the list is always empty (a real upstream state).
pub fn available_backends() -> Vec<String> {
    Vec::new()
}

/// Upstream `_raster.missing_hints`: install hints, verbatim.
pub fn missing_hints() -> Vec<String> {
    vec![
        "pypdfium2: rerun with the documents interpreter $PY from the pdf skill's Prerequisites setup block"
            .to_string(),
        "poppler-utils (provides pdftoppm), e.g. apt-get install poppler-utils".to_string(),
    ]
}

/// Upstream `_check_box` (line 54): missing/malformed/bounds/size problems.
pub fn check_box(
    box_val: Option<&Value>,
    width: f64,
    height: f64,
    min_w: f64,
    min_h: f64,
    kind: &str,
) -> Vec<String> {
    let raw = match box_val {
        Some(v) => v,
        None => return vec![format!("{kind}_box missing")],
    };
    let coords = match box_to_array(raw) {
        Some(c) => c,
        None => {
            return vec![format!(
                "{kind}_box malformed (need x0<x1 and y0<y1): {}",
                format_box_value(raw)
            )];
        }
    };
    let [x0, y0, x1, y1] = coords;
    if x0 >= x1 || y0 >= y1 {
        return vec![format!(
            "{kind}_box malformed (need x0<x1 and y0<y1): {}",
            format_box_value(raw)
        )];
    }
    let mut problems = Vec::new();
    if x0 < 0.0 || y0 < 0.0 || x1 > width || y1 > height {
        problems.push(format!(
            "{kind}_box outside page bounds {width}x{height}: {}",
            format_box_value(raw)
        ));
    }
    if x1 - x0 < min_w || y1 - y0 < min_h {
        problems.push(format!(
            "{kind}_box below minimum size {min_w}x{min_h}: {}",
            format_box_value(raw)
        ));
    }
    problems
}

/// Upstream `validate` (line 69): per-field report plus totals.
pub fn validate(spec: &Value) -> Value {
    let (width, height) = page_size(spec);
    let fields = spec
        .get("fields")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut report = Vec::with_capacity(fields.len());
    let mut errors = 0usize;
    let mut entry_boxes: HashMap<i64, Vec<(String, [f64; 4])>> = HashMap::new();
    for f in &fields {
        let name = field_name(f);
        let page = field_page(f);
        let mut problems = Vec::new();
        let field_type = f.get("type").and_then(Value::as_str).unwrap_or("text");
        let min_h = if field_type == "text" || field_type == "dropdown" {
            MIN_TEXT_H
        } else {
            MIN_H
        };
        problems.extend(check_box(
            f.get("entry_box"),
            width,
            height,
            MIN_W,
            min_h,
            "entry",
        ));
        if f.get("label").map(is_truthy).unwrap_or(false) {
            problems.extend(check_box(
                f.get("label_box"),
                width,
                height,
                4.0,
                4.0,
                "label",
            ));
        }
        let entry_present = f.get("entry_box").map(is_truthy).unwrap_or(false);
        let label_present = f.get("label_box").map(is_truthy).unwrap_or(false);
        if entry_present && label_present && problems.is_empty() {
            if let (Some(entry), Some(label)) = (
                f.get("entry_box").and_then(box_to_array),
                f.get("label_box").and_then(box_to_array),
            ) {
                let gap = box_gap(&label, &entry);
                if gap > MAX_LABEL_GAP {
                    problems.push(format!(
                        "label is {gap:.0}pt from its entry box (max {MAX_LABEL_GAP:.0})"
                    ));
                }
                if boxes_overlap(&label, &entry) {
                    problems.push("label_box overlaps its own entry_box".to_string());
                }
            }
        }
        let fatal = problems
            .iter()
            .any(|p| p.contains("malformed") || p.contains("missing"));
        if entry_present && !fatal {
            if let Some(ebox) = f.get("entry_box").and_then(box_to_array) {
                if let Some(prior) = entry_boxes.get(&page) {
                    for (other_name, other_box) in prior {
                        if boxes_overlap(&ebox, other_box) {
                            problems.push(format!("entry_box overlaps field '{other_name}'"));
                        }
                    }
                }
                entry_boxes
                    .entry(page)
                    .or_default()
                    .push((name.clone(), ebox));
            }
        }
        let ok = problems.is_empty();
        if !ok {
            errors += 1;
        }
        report.push(json!({"name": name, "page": page, "ok": ok, "problems": problems}));
    }
    json!({"ok": errors == 0, "page_size": [width, height],
        "field_count": report.len(), "errors": errors, "fields": report})
}

/// Upstream `to_px` closure inside `render_overlay` (line 120): PDF points
/// to image pixels (y flipped: origin bottom-left to top-left).
pub fn to_px(box4: &[f64; 4], scale: f64, img_height: f64) -> [f64; 4] {
    [
        box4[0] * scale,
        img_height - box4[3] * scale,
        box4[2] * scale,
        img_height - box4[1] * scale,
    ]
}

/// Pure geometry half of upstream's draw loop (lines 124-132): which boxes
/// would be drawn for `page` at `dpi`, in pixels. Test seam: the real
/// drawing needs an image writer (see [`render_overlay`]).
pub fn overlay_plan(spec: &Value, page: i64, dpi: f64) -> Value {
    let (width, height) = page_size(spec);
    let scale = dpi / 72.0;
    let img_w = (width * scale) as u32;
    let img_h = (height * scale) as u32;
    let img_h_f = f64::from(img_h);
    let mut entries = Vec::new();
    let mut labels = Vec::new();
    if let Some(fields) = spec.get("fields").and_then(Value::as_array) {
        for f in fields {
            if field_page(f) != page {
                continue;
            }
            if let Some(e) = f.get("entry_box").and_then(box_to_array) {
                entries.push(json!({"name": field_name(f), "box_px": to_px(&e, scale, img_h_f)}));
            }
            if let Some(l) = f.get("label_box").and_then(box_to_array) {
                labels.push(json!({"box_px": to_px(&l, scale, img_h_f)}));
            }
        }
    }
    json!({"page": page, "scale": scale, "size": [img_w, img_h],
        "entries": entries, "labels": labels,
        "legend": {"entry_box": "red", "label_box": "blue"}})
}

/// Upstream `render_overlay` (line 102): rasterize plus annotate.
///
/// Seam: raster backends and the image writer are not vendored (no new
/// dependencies), so this always returns the upstream no-backend shape.
/// Validation stays usable when the overlay is skipped, like upstream.
pub fn render_overlay(
    _spec: &Value,
    _pdf_path: Option<&str>,
    _page: i64,
    _out_png: &str,
    _dpi: f64,
) -> Value {
    json!({"rendered": false, "missing": missing_hints()})
}

fn json_num(v: &Value) -> Option<f64> {
    v.as_f64()
        .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
}

fn box_to_array(v: &Value) -> Option<[f64; 4]> {
    let a = v.as_array()?;
    if a.len() != 4 {
        return None;
    }
    Some([
        json_num(&a[0])?,
        json_num(&a[1])?,
        json_num(&a[2])?,
        json_num(&a[3])?,
    ])
}

fn format_box_value(v: &Value) -> String {
    match v {
        Value::Array(items) => {
            let parts: Vec<String> = items.iter().map(ToString::to_string).collect();
            format!("[{}]", parts.join(", "))
        }
        _ => v.to_string(),
    }
}

fn is_truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|x| x != 0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(m) => !m.is_empty(),
    }
}

fn field_page(f: &Value) -> i64 {
    match f.get("page") {
        Some(Value::Number(n)) => n
            .as_i64()
            .or_else(|| n.as_f64().map(|x| x as i64))
            .unwrap_or(1),
        Some(Value::String(s)) => s.parse().unwrap_or(1),
        _ => 1,
    }
}

fn field_name(f: &Value) -> String {
    f.get("name")
        .and_then(Value::as_str)
        .unwrap_or("?")
        .to_string()
}
