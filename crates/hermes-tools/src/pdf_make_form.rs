//! Create a fillable AcroForm PDF from a JSON spec.
//!
//! PARITY: `skills/productivity/pdf/scripts/pdf_make_form.py` @ a6d60ed
//! (145 LOC, whole module).
//!
//! Spec shape (coordinates in PDF points, origin bottom-left):
//! `title`, `page_size` (`"A4"`, `"letter"`, or `[w, h]`), `page_count`,
//! and `fields` with `name`, `type` (`text`/`checkbox`/`radio`/`dropdown`),
//! `page`, `label`, `label_box`, `entry_box`, `value`/`checked`/`options`,
//! `tooltip`, `label_size`. The same `label_box`/`entry_box`/`page` triple
//! is what `pdf_form_layout.py` validates, so lint the layout first.
//!
//! PORT SEAMS (documented divergences):
//! - Upstream renders through `reportlab` (`canvas` + `acroForm`) and exits
//!   `2` with a "Missing dependency: 'reportlab' ..." message when the
//!   import fails. This port writes a minimal PDF 1.4 file with std only
//!   (always available): same observable — a valid `%PDF-` file with one
//!   content stream per page, Helvetica label draws, an `/AcroForm` field
//!   per spec entry, and the `{"output","pages","fields"}` summary. There
//!   is no missing-dependency exit.
//! - Upstream prints the summary JSON to stdout and warnings (`radio ... has
//!   no options`, `unknown field type ...`) to stderr. Here
//!   [`build_form`] returns [`BuildSummary`] (summary + collected
//!   `warnings`) and [`summary_json`] renders the stdout payload, so
//!   callers route the streams themselves.
//! - Upstream `float(v)` accepts numbers and numeric strings; `as_f64`
//!   mirrors that. Upstream `int(v)` truncates floats toward zero;
//!   `as_page_no` mirrors that for `page`/`page_count`.
//! - Upstream calls `c.showPage()` after every page number in
//!   `1..=page_count`, so trailing pages with no fields still exist.
//!   This writer emits exactly `pages` page objects for the same range.

use std::collections::BTreeMap;
use std::path::Path;

use serde_json::Value;

/// ReportLab `A4` page width in points (210 mm at 72 dpi).
pub const A4_WIDTH: f64 = 595.2755905511812;
/// ReportLab `A4` page height in points (297 mm at 72 dpi).
pub const A4_HEIGHT: f64 = 841.8897637795276;
/// ReportLab `letter` page width in points (8.5 in at 72 dpi).
pub const LETTER_WIDTH: f64 = 612.0;
/// ReportLab `letter` page height in points (11 in at 72 dpi).
pub const LETTER_HEIGHT: f64 = 792.0;

/// Default label size in points (upstream `label_size` default `10`).
pub const DEFAULT_LABEL_SIZE: f64 = 10.0;
/// Radio option-label size in points (upstream hard-codes `8`).
pub const RADIO_OPTION_LABEL_SIZE: f64 = 8.0;
/// Radio widget size cap in points (upstream `min(..., 16)`).
pub const RADIO_MAX_SIZE: f64 = 16.0;

/// Typed failure modes for spec parsing and PDF writing.
#[derive(Debug, thiserror::Error)]
pub enum MakeFormError {
    /// Filesystem failure reading the spec or writing the PDF.
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    /// Spec file is not valid JSON.
    #[error("invalid spec JSON: {0}")]
    Json(#[from] serde_json::Error),
    /// Spec shape error (missing `name`/`entry_box`, bad numbers).
    #[error("invalid spec: {0}")]
    Spec(String),
}

/// One created field, mirroring upstream `created` entries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldSummary {
    /// Field name (`f["name"]`).
    pub name: String,
    /// Field type as written (`f.get("type", "text")`).
    pub field_type: String,
    /// 1-based page number the field was placed on.
    pub page: i64,
}

/// Build result: the upstream stdout payload plus collected stderr warnings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuildSummary {
    /// Output path as given (upstream `"output"` echoes the CLI argument).
    pub output: String,
    /// Total page count (upstream `"pages"`).
    pub pages: i64,
    /// Created fields in placement order (upstream `"fields"`).
    pub fields: Vec<FieldSummary>,
    /// Warning lines upstream prints to stderr (skipped radio/unknown type).
    pub warnings: Vec<String>,
}

impl BuildSummary {
    /// Upstream stdout payload: `{"output","pages","fields"}` only.
    pub fn to_json(&self) -> Value {
        let fields: Vec<Value> = self
            .fields
            .iter()
            .map(|f| {
                serde_json::json!({
                    "name": f.name,
                    "type": f.field_type,
                    "page": f.page,
                })
            })
            .collect();
        serde_json::json!({
            "output": self.output,
            "pages": self.pages,
            "fields": fields,
        })
    }
}

/// Render the upstream stdout payload for a build.
pub fn summary_json(summary: &BuildSummary) -> Value {
    summary.to_json()
}

/// Accept numbers and numeric strings like upstream `float(v)`.
fn as_f64(value: &Value) -> Option<f64> {
    match value {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse::<f64>().ok(),
        _ => None,
    }
}

/// Mirror upstream `int(v)` for `page`/`page_count`: truncate toward zero.
fn as_page_no(value: &Value) -> Option<i64> {
    match value {
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                Some(i)
            } else if let Some(u) = n.as_u64() {
                i64::try_from(u).ok()
            } else {
                n.as_f64().map(|f| f.trunc() as i64)
            }
        }
        Value::String(s) => {
            let t = s.trim();
            t.parse::<i64>()
                .ok()
                .or_else(|| t.parse::<f64>().ok().map(|f| f.trunc() as i64))
        }
        _ => None,
    }
}

/// Upstream `_page_size`: `[w, h]` list wins; `"letter"` (any case) selects
/// letter; everything else (including missing) is A4.
pub fn page_size(spec: &Value) -> (f64, f64) {
    if let Some(ps) = spec.get("page_size") {
        if let Some(arr) = ps.as_array() {
            if arr.len() == 2 {
                if let (Some(w), Some(h)) = (as_f64(&arr[0]), as_f64(&arr[1])) {
                    return (w, h);
                }
            }
        }
        if let Some(s) = ps.as_str() {
            if s.to_lowercase() == "letter" {
                return (LETTER_WIDTH, LETTER_HEIGHT);
            }
        }
    }
    (A4_WIDTH, A4_HEIGHT)
}

fn spec_string(spec: &Value, key: &str) -> Option<String> {
    spec.get(key).and_then(|v| match v {
        Value::String(s) => Some(s.clone()),
        Value::Number(_) | Value::Bool(_) => Some(value_to_string(v)),
        _ => None,
    })
}

fn field_string(field: &Value, key: &str, default: &str) -> String {
    field
        .get(key)
        .map(value_to_string)
        .unwrap_or_else(|| default.to_string())
}

fn value_to_string(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        Value::Bool(b) => b.to_string(),
        Value::Null => String::new(),
        Value::Array(_) | Value::Object(_) => v.to_string(),
    }
}

fn field_bool(field: &Value, key: &str) -> bool {
    match field.get(key) {
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => {
            n.as_i64().map(|i| i != 0).unwrap_or_else(|| {
                n.as_u64().map(|u| u != 0).unwrap_or_else(|| {
                    n.as_f64().map(|f| f != 0.0).unwrap_or(false)
                })
            })
        }
        Some(Value::String(s)) => {
            let t = s.trim().to_lowercase();
            !(t.is_empty() || t == "false" || t == "0" || t == "no" || t == "off")
        }
        _ => false,
    }
}

fn entry_rect(field: &Value) -> Result<(f64, f64, f64, f64), MakeFormError> {
    let name = field
        .get("name")
        .map(value_to_string)
        .unwrap_or_else(|| "<unnamed>".to_string());
    let entry = field.get("entry_box").ok_or_else(|| {
        MakeFormError::Spec(format!("field {name:?} is missing \"entry_box\""))
    })?;
    let arr = entry.as_array().ok_or_else(|| {
        MakeFormError::Spec(format!("field {name:?} has a non-list \"entry_box\""))
    })?;
    if arr.len() != 4 {
        return Err(MakeFormError::Spec(format!(
            "field {name:?} \"entry_box\" needs 4 numbers"
        )));
    }
    let mut nums = [0.0f64; 4];
    for (i, v) in arr.iter().enumerate() {
        nums[i] = as_f64(v).ok_or_else(|| {
            MakeFormError::Spec(format!("field {name:?} \"entry_box\" is not numeric"))
        })?;
    }
    Ok((nums[0], nums[1], nums[2], nums[3]))
}

fn label_text(field: &Value) -> Option<String> {
    match field.get("label") {
        Some(Value::String(s)) if !s.is_empty() => Some(s.clone()),
        Some(Value::Number(_)) | Some(Value::Bool(_)) => {
            Some(value_to_string(field.get("label").unwrap()))
        }
        _ => None,
    }
}

fn label_pos(field: &Value, ex0: f64, ey0: f64) -> Option<(f64, f64)> {
    label_text(field)?;
    let (lx, ly) = match field.get("label_box").and_then(|v| v.as_array()) {
        Some(arr) if arr.len() >= 2 => match (as_f64(&arr[0]), as_f64(&arr[1])) {
            (Some(x), Some(y)) => (x, y),
            _ => (ex0 - 90.0, ey0 + 4.0),
        },
        _ => (ex0 - 90.0, ey0 + 4.0),
    };
    Some((lx, ly))
}

/// Encode a PDF string object: literal `(...)` for ASCII, UTF-16BE hex for
/// anything else (handles the upstream unicode fill values on read-back).
fn pdf_string(text: &str) -> String {
    if text.is_ascii() {
        let mut out = String::with_capacity(text.len() + 2);
        out.push('(');
        for ch in text.chars() {
            match ch {
                '(' => out.push_str("\\("),
                ')' => out.push_str("\\)"),
                '\\' => out.push_str("\\\\"),
                '\n' => out.push_str("\\n"),
                '\r' => out.push_str("\\r"),
                '\t' => out.push_str("\\t"),
                c if (c as u32) < 32 => {
                    out.push_str(&format!("\\{:03o}", c as u8));
                }
                c => out.push(c),
            }
        }
        out.push(')');
        out
    } else {
        let mut units: Vec<u16> = vec![0xFEFF];
        for c in text.encode_utf16() {
            units.push(c);
        }
        let mut out = String::with_capacity(units.len() * 4 + 2);
        out.push('<');
        for u in units {
            out.push_str(&format!("{u:04X}"));
        }
        out.push('>');
        out
    }
}

fn content_text(x: f64, y: f64, size: f64, text: &str) -> String {
    format!("BT /F1 {size} Tf {x:.2} {y:.2} Td {} Tj ET\n", pdf_string(text))
}

struct PageData {
    labels: String,
    annots: Vec<usize>,
}

fn fmt_num(v: f64) -> String {
    if v.is_finite() && v.fract() == 0.0 && v.abs() < 1e12 {
        format!("{}", v as i64)
    } else {
        format!("{v:.2}")
    }
}

/// Reserve a new PDF object number (bodies live at `objects[n - 1]`).
fn alloc_obj(objects: &mut Vec<String>) -> usize {
    objects.push(String::new());
    objects.len()
}

/// Build the PDF bytes plus the field summary for a parsed spec value.
fn render_pdf(
    spec: &Value,
    out_path: &str,
    page_count: i64,
    ordered: &[(i64, usize)],
    fields: &[Value],
) -> Result<BuildSummary, MakeFormError> {
    let (width, height) = page_size(spec);
    let title = spec_string(spec, "title");
    let author = spec_string(spec, "author");

    let mut by_page: BTreeMap<i64, Vec<usize>> = BTreeMap::new();
    for (pageno, idx) in ordered {
        by_page.entry(*pageno).or_default().push(*idx);
    }

    let mut pages: Vec<PageData> = Vec::new();
    for _ in 0..page_count {
        pages.push(PageData {
            labels: String::new(),
            annots: Vec::new(),
        });
    }

    // Object bodies in order; index 0 is unused so object N lives at N-1.
    let mut objects: Vec<String> = Vec::new();

    // Reserve catalog/pages first so numbering reads top-down.
    let catalog_no = alloc_obj(&mut objects);
    let pages_no = alloc_obj(&mut objects);
    let font_no = alloc_obj(&mut objects);
    objects[font_no - 1] =
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string();

    let mut page_nos: Vec<usize> = Vec::new();
    let mut content_nos: Vec<usize> = Vec::new();
    for _ in 0..page_count {
        page_nos.push(alloc_obj(&mut objects));
        content_nos.push(alloc_obj(&mut objects));
    }

    let mut field_refs: Vec<usize> = Vec::new();
    let mut warnings: Vec<String> = Vec::new();
    let mut created: Vec<FieldSummary> = Vec::new();

    for pageno in 1..=page_count {
        let page_idx = (pageno - 1) as usize;
        let members = by_page.get(&pageno).cloned().unwrap_or_default();
        for idx in members {
            let f = &fields[idx];
            let name = f
                .get("name")
                .map(value_to_string)
                .ok_or_else(|| MakeFormError::Spec("field is missing \"name\"".to_string()))?;
            let ftype = f
                .get("type")
                .map(value_to_string)
                .unwrap_or_else(|| "text".to_string());
            let (ex0, ey0, ex1, ey1) = entry_rect(f)?;
            let ew = ex1 - ex0;
            let eh = ey1 - ey0;
            let tooltip = field_string(f, "tooltip", "");

            if let Some(label) = label_text(f) {
                let (lx, ly) = label_pos(f, ex0, ey0).unwrap_or((ex0 - 90.0, ey0 + 4.0));
                let size = f
                    .get("label_size")
                    .and_then(as_f64)
                    .unwrap_or(DEFAULT_LABEL_SIZE);
                pages[page_idx].labels += &content_text(lx, ly + 2.0, size, &label);
            }

            match ftype.as_str() {
                "text" => {
                    let value = field_string(f, "value", "");
                    let obj = alloc_obj(&mut objects);
                    objects[obj - 1] = format!(
                        "<< /Type /Annot /Subtype /Widget /Rect [{} {} {} {}] /FT /Tx /T {} /TU {} /V {} /DA {} /F 4 /BS << /W 0.5 >> >>",
                        fmt_num(ex0),
                        fmt_num(ey0),
                        fmt_num(ex1),
                        fmt_num(ey1),
                        pdf_string(&name),
                        pdf_string(&tooltip),
                        pdf_string(&value),
                        pdf_string("/F1 10 Tf 0 g"),
                    );
                    pages[page_idx].annots.push(obj);
                    field_refs.push(obj);
                    created.push(FieldSummary {
                        name,
                        field_type: ftype,
                        page: pageno,
                    });
                }
                "checkbox" => {
                    let checked = field_bool(f, "checked");
                    let state = if checked { "/Yes" } else { "/Off" };
                    let obj = alloc_obj(&mut objects);
                    objects[obj - 1] = format!(
                        "<< /Type /Annot /Subtype /Widget /Rect [{} {} {} {}] /FT /Btn /T {} /TU {} /V {} /AS {} /F 4 /BS << /W 0.5 >> >>",
                        fmt_num(ex0),
                        fmt_num(ey0),
                        fmt_num(ex1),
                        fmt_num(ey1),
                        pdf_string(&name),
                        pdf_string(&tooltip),
                        state,
                        state,
                    );
                    pages[page_idx].annots.push(obj);
                    field_refs.push(obj);
                    created.push(FieldSummary {
                        name,
                        field_type: ftype,
                        page: pageno,
                    });
                }
                "radio" => {
                    let options: Vec<String> = f
                        .get("options")
                        .and_then(|v| v.as_array())
                        .map(|arr| arr.iter().map(value_to_string).collect())
                        .unwrap_or_default();
                    if options.is_empty() {
                        warnings.push(format!(
                            "Warning: radio {name:?} has no options, skipped"
                        ));
                        continue;
                    }
                    let sel = field_string(f, "value", "");
                    let n = options.len() as f64;
                    let size = eh.min(ew / n * 0.5).min(RADIO_MAX_SIZE).max(1.0);
                    let slot = if n > 0.0 { ew / n } else { ew };
                    let current = if options.iter().any(|o| *o == sel) {
                        format!("/{}", pdf_radio_state(&sel))
                    } else {
                        "/Off".to_string()
                    };
                    let parent = alloc_obj(&mut objects);
                    let mut kids: Vec<usize> = Vec::new();
                    for (i, opt) in options.iter().enumerate() {
                        let ox = ex0 + i as f64 * slot;
                        let kid = alloc_obj(&mut objects);
                        let on = *opt == sel;
                        let state = if on {
                            format!("/{}", pdf_radio_state(opt))
                        } else {
                            "/Off".to_string()
                        };
                        objects[kid - 1] = format!(
                            "<< /Type /Annot /Subtype /Widget /Rect [{} {} {} {}] /Parent {parent} 0 R /AS {} /F 4 /BS << /W 0.5 >> >>",
                            fmt_num(ox),
                            fmt_num(ey0),
                            fmt_num(ox + size),
                            fmt_num(ey0 + size),
                            state,
                        );
                        kids.push(kid);
                        pages[page_idx].labels +=
                            &content_text(ox + size + 2.0, ey0 + size / 3.0, RADIO_OPTION_LABEL_SIZE, opt);
                    }
                    let kids_list = kids
                        .iter()
                        .map(|k| format!("{k} 0 R"))
                        .collect::<Vec<_>>()
                        .join(" ");
                    objects[parent - 1] = format!(
                        "<< /FT /Btn /Ff 32768 /T {} /TU {} /V {} /Kids [{}] >>",
                        pdf_string(&name),
                        pdf_string(&tooltip),
                        current,
                        kids_list,
                    );
                    for k in &kids {
                        pages[page_idx].annots.push(*k);
                    }
                    field_refs.push(parent);
                    created.push(FieldSummary {
                        name,
                        field_type: ftype,
                        page: pageno,
                    });
                }
                "dropdown" => {
                    let options: Vec<String> = f
                        .get("options")
                        .and_then(|v| v.as_array())
                        .map(|arr| arr.iter().map(value_to_string).collect())
                        .unwrap_or_default();
                    let first = options.first().cloned().unwrap_or_default();
                    let value = f
                        .get("value")
                        .map(value_to_string)
                        .unwrap_or(first);
                    let opts = options
                        .iter()
                        .map(|o| pdf_string(o))
                        .collect::<Vec<_>>()
                        .join(" ");
                    let obj = alloc_obj(&mut objects);
                    objects[obj - 1] = format!(
                        "<< /Type /Annot /Subtype /Widget /Rect [{} {} {} {}] /FT /Ch /T {} /TU {} /V {} /Opt [{}] /F 4 /BS << /W 0.5 >> >>",
                        fmt_num(ex0),
                        fmt_num(ey0),
                        fmt_num(ex1),
                        fmt_num(ey1),
                        pdf_string(&name),
                        pdf_string(&tooltip),
                        pdf_string(&value),
                        opts,
                    );
                    pages[page_idx].annots.push(obj);
                    field_refs.push(obj);
                    created.push(FieldSummary {
                        name,
                        field_type: ftype,
                        page: pageno,
                    });
                }
                other => {
                    warnings.push(format!(
                        "Warning: unknown field type {other:?} for {name:?}, skipped"
                    ));
                    continue;
                }
            }
        }
    }

    let field_list = field_refs
        .iter()
        .map(|r| format!("{r} 0 R"))
        .collect::<Vec<_>>()
        .join(" ");

    for (i, pageno_obj) in page_nos.iter().enumerate() {
        let annots = pages[i]
            .annots
            .iter()
            .map(|r| format!("{r} 0 R"))
            .collect::<Vec<_>>()
            .join(" ");
        objects[*pageno_obj - 1] = format!(
            "<< /Type /Page /Parent {pages_no} 0 R /MediaBox [0 0 {} {}] /Resources << /Font << /F1 {font_no} 0 R >> >> /Contents {} 0 R /Annots [{}] >>",
            fmt_num(width),
            fmt_num(height),
            content_nos[i],
        );
    }
    for (i, content_no) in content_nos.iter().enumerate() {
        let stream = &pages[i].labels;
        objects[*content_no - 1] = format!(
            "<< /Length {} >>\nstream\n{}endstream",
            stream.len(),
            stream,
        );
    }

    objects[catalog_no - 1] = format!(
        "<< /Type /Catalog /Pages {pages_no} 0 R /AcroForm << /Fields [{field_list}] /NeedAppearances true >> >>"
    );
    let kids = page_nos
        .iter()
        .map(|n| format!("{n} 0 R"))
        .collect::<Vec<_>>()
        .join(" ");
    objects[pages_no - 1] = format!(
        "<< /Type /Pages /Kids [{kids}] /Count {page_count} >>"
    );

    let mut info_no: Option<usize> = None;
    if title.is_some() || author.is_some() {
        let n = alloc_obj(&mut objects);
        let mut parts = vec!["<<".to_string()];
        if let Some(t) = &title {
            parts.push(format!("/Title {}", pdf_string(t)));
        }
        if let Some(a) = &author {
            parts.push(format!("/Author {}", pdf_string(a)));
        }
        parts.push(">>".to_string());
        objects[n - 1] = parts.join(" ");
        info_no = Some(n);
    }

    let mut pdf: Vec<u8> = Vec::new();
    pdf.extend_from_slice(b"%PDF-1.4\n%\xe2\xe3\xcf\xd3\n");
    let mut offsets: Vec<usize> = vec![0];
    for (i, body) in objects.iter().enumerate() {
        offsets.push(pdf.len());
        let num = i + 1;
        pdf.extend_from_slice(format!("{num} 0 obj\n").as_bytes());
        pdf.extend_from_slice(body.as_bytes());
        pdf.extend_from_slice(b"\nendobj\n");
    }
    let xref_at = pdf.len();
    pdf.extend_from_slice(format!("xref\n0 {}\n", objects.len() + 1).as_bytes());
    pdf.extend_from_slice(b"0000000000 65535 f \n");
    for off in offsets.iter().skip(1) {
        pdf.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
    }
    pdf.extend_from_slice(b"trailer\n<< ");
    pdf.extend_from_slice(format!("/Size {} /Root {catalog_no} 0 R", objects.len() + 1).as_bytes());
    if let Some(n) = info_no {
        pdf.extend_from_slice(format!(" /Info {n} 0 R").as_bytes());
    }
    pdf.extend_from_slice(b" >>\nstartxref\n");
    pdf.extend_from_slice(format!("{xref_at}\n").as_bytes());
    pdf.extend_from_slice(b"%%EOF\n");

    std::fs::write(out_path, &pdf).map_err(MakeFormError::Io)?;
    Ok(BuildSummary {
        output: out_path.to_string(),
        pages: page_count,
        fields: created,
        warnings,
    })
}

fn pdf_radio_state(opt: &str) -> String {
    let mut s: String = opt
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect();
    if s.is_empty() {
        s.push_str("choice");
    }
    s
}

/// Build a fillable PDF from an already-parsed spec value.
///
/// Mirrors upstream `build_form`: groups fields by
/// `int(f.get("page", 1))`, widens `page_count` to cover the highest
/// referenced page, draws labels, creates one widget per field (one per
/// radio option), then saves and returns the summary.
pub fn build_form(spec: &Value, out_path: &Path) -> Result<BuildSummary, MakeFormError> {
    let raw_count = spec
        .get("page_count")
        .and_then(as_page_no)
        .unwrap_or(1);
    let fields: Vec<Value> = spec
        .get("fields")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let mut max_page = raw_count;
    let mut ordered: Vec<(i64, usize)> = Vec::new();
    for (idx, f) in fields.iter().enumerate() {
        let p = f.get("page").and_then(as_page_no).unwrap_or(1);
        if p > max_page {
            max_page = p;
        }
        ordered.push((p, idx));
    }
    let page_count = max_page.max(1);
    render_pdf(
        spec,
        &out_path.to_string_lossy(),
        page_count,
        &ordered,
        &fields,
    )
}

/// Read a UTF-8 JSON spec file and build the PDF (upstream `main` I/O half).
pub fn build_form_from_file(
    spec_path: &Path,
    out_path: &Path,
) -> Result<BuildSummary, MakeFormError> {
    let text = std::fs::read_to_string(spec_path).map_err(MakeFormError::Io)?;
    let spec: Value = serde_json::from_str(&text).map_err(MakeFormError::Json)?;
    build_form(&spec, out_path)
}
