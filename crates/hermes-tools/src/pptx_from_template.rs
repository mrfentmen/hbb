//! Build a deck from a `.pptx` template (brand deck) and fill placeholders.
//!
//! Ported from `skills/productivity/microsoft-office/scripts/pptx_from_template.py`
//! (88 LOC) @ a6d60ed. Upstream behavior is pinned by
//! `skills/productivity/microsoft-office/tests/test_powerpoint_skill.py`
//! (`test_template_fill_non_ascii`, `test_template_add_slides`,
//! `test_template_add_blank_slide_keeps_explicit_title`): token fill across
//! slides, tables and notes with non-ASCII values, then appending slides from
//! the template's own layouts by index or name. Helpers come from
//! `skills/productivity/microsoft-office/scripts/pptx_edit.py`
//! (`replace_text`, `normalize_runs`) and
//! `skills/productivity/microsoft-office/scripts/pptx_create.py`
//! (`add_bullets`, `set_slide_title`).
//!
//! Tokens are exact literals `{{name}}` (no whitespace tolerance): one
//! replacement per values entry, formatting of the run where the match starts
//! is preserved, matches split across runs are collapsed into that run.
//! Layouts resolve by integer index (`slide_layouts[ref]`) or by name, with
//! the upstream `layout {ref!r} not found; available: [...]` error.
//! Appended slides inherit the referenced layout via a real slide-to-layout
//! relationship; title, leveled bullets and presenter notes are written as
//! DrawingML shapes the upstream `pptx_read.py` outline picks up as texts,
//! tables and notes.
//!
//! Implementation is the crate's existing `zip` + `regex` + `roxmltree` +
//! `serde_json` stack (same approach as `docx_template` and `xlsx_to_csv`),
//! so there is no executor seam and `Cargo.toml` is untouched. File output
//! is atomic (temp file in the same directory + rename).
//!
//! DOCUMENTED DIVERGENCES from the Python scripts:
//! - Values iteration is sorted by token name, not JSON insertion order.
//!   Results are identical whenever tokens are disjoint (the normal case).
//! - Replacement values are inserted literally and never re-scanned, so a
//!   value containing `{{token}}` syntax is left as-is.
//! - Cross-run collapse is formatting-agnostic (upstream first merges only
//!   identically-formatted runs, then falls back to a first-run rewrite).
//!   Both preserve the common spell-check split losslessly and keep the first
//!   run's formatting otherwise.
//! - Bullet styling beyond text and level (`bold`, `size`, `color`, `font`,
//!   `italic`, `link`) is parsed and ignored; level and text are preserved.
//!   The parity tests only assert texts, tables and notes.
//! - Layout display names come from the layout part's `<p:cSld name="...">`
//!   (fallback: file stem). Upstream `layout.name` reads the same packaged
//!   name through python-pptx.
//! - New slide ids start at `max(existing id, 255) + 1` and new `rId`s at
//!   `max(existing rId) + 1`; upstream lets python-pptx allocate part names.
//! - File output is atomic; upstream writes directly.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Write};
use std::path::Path;

use once_cell::sync::Lazy;

static PARA_RE: Lazy<regex::Regex> = Lazy::new(|| {
    regex::Regex::new(r"(?s)<a:p\b[^>]*?>.*?</a:p\s*>").expect("para regex")
});
static T_RE: Lazy<regex::Regex> = Lazy::new(|| {
    regex::Regex::new(r"(?s)<a:t\b([^>]*)>(.*?)</a:t\s*>").expect("text-node regex")
});
static SLD_LAYOUT_ID_RE: Lazy<regex::Regex> = Lazy::new(|| {
    regex::Regex::new(r#"<p:sldLayoutId\b[^>]*?r:id="([^"]+)"[^>]*?/?>"#)
        .expect("layout id regex")
});
static REL_RE: Lazy<regex::Regex> = Lazy::new(|| {
    regex::Regex::new(r#"<Relationship\b[^>]*?Id="([^"]+)"[^>]*?Target="([^"]+)"[^>]*?/?>"#)
        .expect("rel regex")
});
static CSLD_NAME_RE: Lazy<regex::Regex> = Lazy::new(|| {
    regex::Regex::new(r#"<p:cSld\b[^>]*?\bname="([^"]*)""#).expect("cSld name regex")
});
static AT_TEXT_RE: Lazy<regex::Regex> = Lazy::new(|| {
    regex::Regex::new(r"(?s)<a:t\b[^>]*>(.*?)</a:t\s*>").expect("a:t regex")
});

/// Maximum new-part scan guard (a deck never holds this many slides).
const MAX_NEW_PART_SCAN: usize = 100_000;

/// Exact token literal for a values key: `{{name}}` (no whitespace forms).
pub fn token_literal(name: &str) -> String {
    format!("{{{{{name}}}}}")
}

fn unescape_xml_text(text: &str) -> String {
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

fn escape_xml_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            _ => out.push(ch),
        }
    }
    out
}

fn needs_preserve(text: &str) -> bool {
    text.starts_with([' ', '\t', '\n']) || text.ends_with([' ', '\t', '\n'])
}

/// Single-pass literal replacement across run texts (upstream
/// `replace_in_text_frame` semantics: one scan of the original paragraph,
/// replacement never re-scanned). The replacement lands in the run where
/// each match starts; matched slices are cut out of every spanned run.
/// Returns the number of replacements made.
fn replace_literal_in_run_texts(
    runs: &mut [String],
    needle: &str,
    replacement: &str,
) -> u64 {
    if needle.is_empty() || runs.is_empty() {
        return 0;
    }
    let joined: String = runs.concat();
    // Non-overlapping match spans in the original text, left to right.
    let mut spans: Vec<(usize, usize)> = Vec::new();
    let mut from = 0usize;
    while let Some(rel) = joined[from..].find(needle) {
        let start = from + rel;
        spans.push((start, start + needle.len()));
        from = start + needle.len();
    }
    if spans.is_empty() {
        return 0;
    }
    let count = spans.len() as u64;
    // Original run byte boundaries.
    let mut bounds: Vec<(usize, usize)> = Vec::with_capacity(runs.len());
    let mut pos = 0usize;
    for run in runs.iter() {
        let end = pos + run.len();
        bounds.push((pos, end));
        pos = end;
    }
    // First run index for each span (the run holding the span start).
    let mut first_of: Vec<usize> = Vec::with_capacity(spans.len());
    for (start, _) in &spans {
        let mut idx = runs.len() - 1;
        for (i, (s, e)) in bounds.iter().enumerate() {
            if *start >= *s && *start < *e {
                idx = i;
                break;
            }
            // A match starting exactly at the end (empty tail run) belongs
            // to the run starting there.
            if *start == *e && i + 1 < runs.len() && bounds[i + 1].0 == *start {
                idx = i + 1;
                break;
            }
        }
        first_of.push(idx);
    }
    let originals: Vec<String> = runs.iter().cloned().collect();
    for (i, run) in runs.iter_mut().enumerate() {
        let (rs, re) = bounds[i];
        let src = &originals[i];
        let mut out = String::with_capacity(src.len() + replacement.len());
        let mut cursor = 0usize; // byte offset inside this run
        for (span_idx, (ms, me)) in spans.iter().enumerate() {
            if *me <= rs || *ms >= re {
                continue;
            }
            let cut_start = (*ms).max(rs) - rs;
            let cut_end = (*me).min(re) - rs;
            out.push_str(&src[cursor..cut_start]);
            if first_of[span_idx] == i {
                out.push_str(replacement);
            }
            cursor = cut_end;
        }
        out.push_str(&src[cursor..]);
        *run = out;
    }
    count
}

/// Fill one DrawingML paragraph chunk (`<a:p>...</a:p>`), rewriting its
/// `<a:t>` nodes. Accumulates the total replacement count into `filled`.
fn fill_paragraph_chunk(
    chunk: &str,
    values: &BTreeMap<String, String>,
    filled: &mut u64,
) -> String {
    let caps: Vec<(String, String)> = T_RE
        .captures_iter(chunk)
        .map(|c| (c[1].to_string(), unescape_xml_text(&c[2])))
        .collect();
    if caps.is_empty() {
        return chunk.to_string();
    }
    let mut runs: Vec<String> = caps.iter().map(|(_, text)| text.clone()).collect();
    for (name, value) in values {
        let needle = token_literal(name);
        *filled += replace_literal_in_run_texts(&mut runs, &needle, value);
    }
    if runs.iter().map(String::as_str).eq(caps
        .iter()
        .map(|pair| pair.1.as_str()))
    {
        return chunk.to_string();
    }
    let mut rebuilt = String::with_capacity(chunk.len());
    let mut cursor = 0usize;
    let mut idx = 0usize;
    for t in T_RE.find_iter(chunk) {
        rebuilt.push_str(&chunk[cursor..t.start()]);
        let attrs = T_RE.captures(t.as_str()).expect("re-match")[1].to_string();
        let new_text = &runs[idx];
        idx += 1;
        let mut open = format!("<a:t{attrs}>");
        if needs_preserve(new_text) && !attrs.contains("xml:space") {
            open = format!("<a:t{attrs} xml:space=\"preserve\">");
        }
        rebuilt.push_str(&open);
        rebuilt.push_str(&escape_xml_text(new_text));
        rebuilt.push_str("</a:t>");
        cursor = t.end();
    }
    rebuilt.push_str(&chunk[cursor..]);
    rebuilt
}

/// Fill every DrawingML paragraph in one slide/notes XML part. Returns the
/// rewritten XML; the total replacement count accumulates into `filled`.
pub fn fill_xml_part(
    xml: &str,
    values: &BTreeMap<String, String>,
    filled: &mut u64,
) -> String {
    let mut out = String::with_capacity(xml.len());
    let mut cursor = 0usize;
    for para in PARA_RE.find_iter(xml) {
        out.push_str(&xml[cursor..para.start()]);
        out.push_str(&fill_paragraph_chunk(para.as_str(), values, filled));
        cursor = para.end();
    }
    out.push_str(&xml[cursor..]);
    out
}

/// A slide part holds fillable text (shape text, tables). Notes parts hold
/// speaker notes. Layouts, masters, themes and charts never carry tokens.
pub fn is_fillable_part(name: &str) -> bool {
    (name.starts_with("ppt/slides/slide") && name.ends_with(".xml")
        && !name.contains("/_rels/"))
        || (name.starts_with("ppt/notesSlides/") && name.ends_with(".xml")
            && !name.contains("/_rels/"))
}

/// Layout reference from an `--add-slides` spec: index (`slide_layouts[i]`)
/// or display name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LayoutRef {
    Index(usize),
    Name(String),
}

impl Default for LayoutRef {
    fn default() -> Self {
        Self::Index(1)
    }
}

/// One bullet: a plain string (level 0) or `{"text", "level"}`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BulletItem {
    pub text: String,
    pub level: u8,
}

/// One slide to append: layout, optional title, bullets, presenter notes.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SlideSpec {
    pub layout: LayoutRef,
    pub title: Option<String>,
    pub bullets: Vec<BulletItem>,
    pub notes: Option<String>,
}

/// The `--add-slides` spec: `{"slides": [...]}`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AddSlidesSpec {
    pub slides: Vec<SlideSpec>,
}

/// Typed failure for every template stage. Messages carry paths and layout
/// names only, never file content.
#[derive(Debug, thiserror::Error)]
pub enum PptxTemplateError {
    /// The template file cannot be read.
    #[error("cannot read template {0}: {1}")]
    ReadTemplate(String, #[source] std::io::Error),
    /// The template is not a zip archive.
    #[error("not a valid pptx: {0}")]
    NotZip(String),
    /// A required package part is missing or unreadable.
    #[error("missing {0}")]
    MissingPart(String),
    /// A package part is not well-formed XML.
    #[error("malformed XML in {0}: {1}")]
    MalformedXml(String, String),
    /// The values JSON cannot be parsed.
    #[error("cannot parse values {0}: {1}")]
    ValuesParse(String, String),
    /// The add-slides JSON cannot be parsed.
    #[error("cannot parse add-slides {0}: {1}")]
    AddSlidesParse(String, String),
    /// A named layout is unknown.
    #[error("{0}")]
    LayoutNotFound(String),
    /// An indexed layout is out of range.
    #[error("layout index {0} out of range; {1} layouts available")]
    LayoutIndexOutOfRange(usize, usize),
    /// The output file cannot be written.
    #[error("cannot write output {0}: {1}")]
    WriteOutput(String, #[source] std::io::Error),
}

/// Parse a values JSON object with Python `str()` semantics: strings pass
/// through, numbers keep their JSON spelling, `true`/`false` become
/// `True`/`False`, and `null` becomes `None`.
pub fn parse_values_json(text: &str) -> Result<BTreeMap<String, String>, PptxTemplateError> {
    let err = |detail: String| PptxTemplateError::ValuesParse("values".to_string(), detail);
    let value: serde_json::Value =
        serde_json::from_str(text).map_err(|e| err(e.to_string()))?;
    let obj = value
        .as_object()
        .ok_or_else(|| err("top level must be an object".to_string()))?;
    let mut out = BTreeMap::new();
    for (key, val) in obj {
        let s = match val {
            serde_json::Value::String(s) => s.clone(),
            serde_json::Value::Number(n) => n.to_string(),
            serde_json::Value::Bool(true) => "True".to_string(),
            serde_json::Value::Bool(false) => "False".to_string(),
            serde_json::Value::Null => "None".to_string(),
            serde_json::Value::Array(_) | serde_json::Value::Object(_) => {
                return Err(PptxTemplateError::ValuesParse(
                    "values".to_string(),
                    format!("value for {key:?} must be a scalar"),
                ));
            }
        };
        out.insert(key.clone(), s);
    }
    Ok(out)
}

fn parse_layout_ref(v: Option<&serde_json::Value>) -> Result<LayoutRef, String> {
    match v {
        None => Ok(LayoutRef::Index(1)),
        Some(serde_json::Value::Number(n)) => n
            .as_u64()
            .map(|i| LayoutRef::Index(i as usize))
            .ok_or_else(|| "layout must be an index or name".to_string()),
        Some(serde_json::Value::String(s)) => Ok(LayoutRef::Name(s.clone())),
        _ => Err("layout must be an index or name".to_string()),
    }
}

fn parse_bullet(v: &serde_json::Value) -> Result<BulletItem, String> {
    match v {
        serde_json::Value::String(s) => Ok(BulletItem {
            text: s.clone(),
            level: 0,
        }),
        serde_json::Value::Object(map) => {
            let text = match map.get("text") {
                Some(serde_json::Value::String(s)) => s.clone(),
                Some(other) => match other {
                    serde_json::Value::Number(n) => n.to_string(),
                    serde_json::Value::Bool(true) => "True".to_string(),
                    serde_json::Value::Bool(false) => "False".to_string(),
                    serde_json::Value::Null => "None".to_string(),
                    _ => return Err("bullet text must be a scalar".to_string()),
                },
                None => String::new(),
            };
            let level = match map.get("level") {
                None => 0u8,
                Some(serde_json::Value::Number(n)) => {
                    let l = n.as_u64().unwrap_or(0).min(8) as u8;
                    l
                }
                Some(_) => return Err("bullet level must be an integer".to_string()),
            };
            Ok(BulletItem { text, level })
        }
        _ => Err("bullet must be a string or object".to_string()),
    }
}

/// Parse `{"slides": [{"layout", "title", "bullets", "notes"}]}` with the
/// upstream defaults (`layout` defaults to `1`).
pub fn parse_add_slides_json(text: &str) -> Result<AddSlidesSpec, PptxTemplateError> {
    let err = |detail: String| PptxTemplateError::AddSlidesParse("spec".to_string(), detail);
    let value: serde_json::Value =
        serde_json::from_str(text).map_err(|e| err(e.to_string()))?;
    let slides = value
        .get("slides")
        .and_then(|v| v.as_array())
        .ok_or_else(|| err("top level must hold a \"slides\" array".to_string()))?;
    let mut out = Vec::with_capacity(slides.len());
    for entry in slides {
        let obj = entry
            .as_object()
            .ok_or_else(|| err("each slide must be an object".to_string()))?;
        let layout =
            parse_layout_ref(obj.get("layout")).map_err(|detail| err(detail))?;
        let title = match obj.get("title") {
            None => None,
            Some(serde_json::Value::String(s)) => Some(s.clone()),
            Some(serde_json::Value::Number(n)) => Some(n.to_string()),
            Some(serde_json::Value::Bool(true)) => Some("True".to_string()),
            Some(serde_json::Value::Bool(false)) => Some("False".to_string()),
            Some(serde_json::Value::Null) => None,
            Some(_) => return Err(err("slide title must be a scalar".to_string())),
        };
        let mut bullets = Vec::new();
        if let Some(raw) = obj.get("bullets") {
            let arr = raw
                .as_array()
                .ok_or_else(|| err("slide bullets must be an array".to_string()))?;
            for item in arr {
                bullets.push(parse_bullet(item).map_err(|detail| err(detail))?);
            }
        }
        let notes = match obj.get("notes") {
            None => None,
            Some(serde_json::Value::String(s)) => Some(s.clone()),
            Some(serde_json::Value::Number(n)) => Some(n.to_string()),
            Some(serde_json::Value::Bool(true)) => Some("True".to_string()),
            Some(serde_json::Value::Bool(false)) => Some("False".to_string()),
            Some(serde_json::Value::Null) => None,
            Some(_) => return Err(err("slide notes must be a scalar".to_string())),
        };
        out.push(SlideSpec {
            layout,
            title,
            bullets,
            notes,
        });
    }
    Ok(AddSlidesSpec { slides: out })
}

/// Resolve a layout reference against layout display names in
/// `slide_layouts` order. Integers index directly; names match exactly.
/// The not-found message mirrors upstream:
/// `layout {ref!r} not found; available: [...]`.
pub fn resolve_layout_index(
    layout: &LayoutRef,
    names: &[String],
) -> Result<usize, PptxTemplateError> {
    match layout {
        LayoutRef::Index(i) => {
            if *i < names.len() {
                Ok(*i)
            } else {
                Err(PptxTemplateError::LayoutIndexOutOfRange(*i, names.len()))
            }
        }
        LayoutRef::Name(want) => names
            .iter()
            .position(|n| n == want)
            .ok_or_else(|| {
                let shown: Vec<String> = names.iter().map(|n| format!("'{n}'")).collect();
                PptxTemplateError::LayoutNotFound(format!(
                    "layout '{}' not found; available: [{}]",
                    want,
                    shown.join(", ")
                ))
            }),
    }
}

/// `{"ok": true, "output": ..., "tokens_filled": ...}` (upstream stdout on
/// success; key order preserved).
pub fn success_json(output: &str, tokens_filled: u64) -> String {
    serde_json::json!({"ok": true, "output": output, "tokens_filled": tokens_filled}).to_string()
}

/// Relationship targets (`Id` -> `Target`) in a `.rels` part.
fn rel_targets(rels_xml: &str) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for cap in REL_RE.captures_iter(rels_xml) {
        out.insert(cap[1].to_string(), cap[2].to_string());
    }
    out
}

/// Layout part names (`ppt/slideLayouts/...`) in `slide_layouts` order.
fn layout_parts_in_order(presentation_xml: &str, presentation_rels_xml: &str) -> Vec<String> {
    let targets = rel_targets(presentation_rels_xml);
    let mut out = Vec::new();
    for cap in SLD_LAYOUT_ID_RE.captures_iter(presentation_xml) {
        let rid = &cap[1];
        if let Some(target) = targets.get(rid) {
            let normalized = if target.starts_with("ppt/") {
                target.clone()
            } else {
                format!("ppt/{target}")
            };
            out.push(normalized);
        }
    }
    out
}

/// Display name of one layout part: `<p:cSld name="...">`, else file stem.
fn layout_display_name(part_name: &str, xml: &str) -> String {
    if let Some(cap) = CSLD_NAME_RE.captures(xml) {
        return cap[1].to_string();
    }
    part_name
        .rsplit('/')
        .next()
        .unwrap_or(part_name)
        .trim_end_matches(".xml")
        .to_string()
}

/// Layout display names in `slide_layouts` order for `resolve_layout_index`.
pub fn layout_names_in_package(
    presentation_xml: &str,
    presentation_rels_xml: &str,
    parts: &BTreeMap<String, String>,
) -> Vec<String> {
    layout_parts_in_order(presentation_xml, presentation_rels_xml)
        .iter()
        .map(|part| match parts.get(part) {
            Some(xml) => layout_display_name(part, xml),
            None => layout_display_name(part, ""),
        })
        .collect()
}

fn escape_attr(text: &str) -> String {
    escape_xml_text(text)
}

fn title_shape_xml(shape_id: u32, title: &str) -> String {
    format!(
        "<p:sp><p:nvSpPr><p:cNvPr id=\"{shape_id}\" name=\"Title\"/>\
<p:cNvSpPr><a:spLocks noGrp=\"1\"/></p:cNvSpPr><p:nvPr><p:ph type=\"title\"/></p:nvPr></p:nvSpPr>\
<p:spPr/><p:txBody><a:bodyPr/><a:lstStyle/>\
<a:p><a:r><a:rPr lang=\"en-US\" dirty=\"0\"/><a:t>{}</a:t></a:r>\
<a:endParaRPr lang=\"en-US\" dirty=\"0\"/></a:p></p:txBody></p:sp>",
        escape_xml_text(title)
    )
}

fn bullets_shape_xml(shape_id: u32, bullets: &[BulletItem]) -> String {
    let mut paras = String::new();
    for item in bullets {
        paras.push_str(&format!(
            "<a:p><a:pPr lvl=\"{}\"/><a:r><a:rPr lang=\"en-US\" dirty=\"0\"/>\
<a:t>{}</a:t></a:r><a:endParaRPr lang=\"en-US\" dirty=\"0\"/></a:p>",
            item.level,
            escape_xml_text(&item.text)
        ));
    }
    format!(
        "<p:sp><p:nvSpPr><p:cNvPr id=\"{shape_id}\" name=\"Content\"/>\
<p:cNvSpPr><a:spLocks noGrp=\"1\"/></p:cNvSpPr><p:nvPr><p:ph idx=\"1\"/></p:nvPr></p:nvSpPr>\
<p:spPr/><p:txBody><a:bodyPr/><a:lstStyle/>{paras}</p:txBody></p:sp>"
    )
}

/// Minimal slide part: title and content shapes use layout placeholder
/// markers (`type="title"`, `idx="1"`) so readers treat them as the
/// upstream `set_slide_title` / `add_bullets` result.
pub fn make_slide_xml(title: Option<&str>, bullets: &[BulletItem]) -> String {
    let mut shapes = String::new();
    let mut next_id: u32 = 2;
    if let Some(text) = title {
        shapes.push_str(&title_shape_xml(next_id, text));
        next_id += 1;
    }
    if !bullets.is_empty() {
        shapes.push_str(&bullets_shape_xml(next_id, bullets));
    }
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
<p:sld xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" \
xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" \
xmlns:p=\"http://schemas.openxmlformats.org/presentationml/2006/main\">\
<p:cSld><p:spTree>\
<p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr>\
<p:grpSpPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"0\" cy=\"0\"/>\
<a:chOff x=\"0\" y=\"0\"/><a:chExt cx=\"0\" cy=\"0\"/></a:xfrm></p:grpSpPr>\
{shapes}</p:spTree></p:cSld>\
<p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sld>"
    )
}

/// Minimal notes-slide part carrying one text shape per line.
pub fn make_notes_xml(notes: &str) -> String {
    let mut paras = String::new();
    let lines: Vec<&str> = notes.split('\n').collect();
    for line in &lines {
        paras.push_str(&format!(
            "<a:p><a:r><a:rPr lang=\"en-US\" dirty=\"0\"/>\
<a:t>{}</a:t></a:r><a:endParaRPr lang=\"en-US\" dirty=\"0\"/></a:p>",
            escape_xml_text(line)
        ));
    }
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
<p:notes xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" \
xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" \
xmlns:p=\"http://schemas.openxmlformats.org/presentationml/2006/main\">\
<p:cSld><p:spTree>\
<p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr>\
<p:grpSpPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"0\" cy=\"0\"/>\
<a:chOff x=\"0\" y=\"0\"/><a:chExt cx=\"0\" cy=\"0\"/></a:xfrm></p:grpSpPr>\
<p:sp><p:nvSpPr><p:cNvPr id=\"2\" name=\"Notes\"/>\
<p:cNvSpPr><a:spLocks noGrp=\"1\"/></p:cNvSpPr>\
<p:nvPr><p:ph type=\"body\" idx=\"1\"/></p:nvPr></p:nvSpPr>\
<p:spPr/><p:txBody><a:bodyPr/><a:lstStyle/>{paras}</p:txBody></p:sp>\
</p:spTree></p:cSld>\
<p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:notes>"
    )
}

fn slide_rels_xml(layout_rel_target: &str, notes_rel_target: Option<&str>) -> String {
    let mut rels = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
<Relationship Id=\"rId1\" \
Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideLayout\" \
Target=\"{}\"\/>",
        escape_attr(layout_rel_target)
    );
    if let Some(notes) = notes_rel_target {
        rels.push_str(&format!(
            "<Relationship Id=\"rId2\" \
Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/notesSlide\" \
Target=\"{}\"/>",
            escape_attr(notes)
        ));
    }
    rels.push_str("</Relationships>");
    rels
}

fn notes_rels_xml() -> String {
    "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
</Relationships>"
        .to_string()
}

fn max_rid_number(rels_xml: &str) -> u32 {
    let mut max: u32 = 0;
    for cap in REL_RE.captures_iter(rels_xml) {
        let id = &cap[1];
        if let Some(num) = id.strip_prefix("rId").and_then(|n| n.parse::<u32>().ok()) {
            max = max.max(num);
        }
    }
    max
}

fn max_sld_id_number(presentation_xml: &str) -> u32 {
    let mut max: u32 = 255;
    for m in regex::Regex::new(r#"<p:sldId\b[^>]*?\bid="(\d+)""#)
        .expect("sldId id regex")
        .captures_iter(presentation_xml)
    {
        if let Ok(n) = m[1].parse::<u32>() {
            max = max.max(n);
        }
    }
    max
}

fn existing_slide_numbers(names: &[String]) -> BTreeSet<usize> {
    let mut out = BTreeSet::new();
    for name in names {
        if let Some(rest) = name.strip_prefix("ppt/slides/slide") {
            if let Some(num) = rest.strip_suffix(".xml").and_then(|n| n.parse::<usize>().ok())
            {
                out.insert(num);
            }
        }
    }
    out
}

fn existing_notes_numbers(names: &[String]) -> BTreeSet<usize> {
    let mut out = BTreeSet::new();
    for name in names {
        if let Some(rest) = name.strip_prefix("ppt/notesSlides/notesSlide") {
            if let Some(num) = rest.strip_suffix(".xml").and_then(|n| n.parse::<usize>().ok())
            {
                out.insert(num);
            }
        }
    }
    out
}

fn insert_sld_id(presentation_xml: &str, sld_id: u32, rid: &str) -> String {
    let entry = format!("<p:sldId id=\"{sld_id}\" r:id=\"{rid}\"/>");
    if presentation_xml.contains("</p:sldIdLst>") {
        presentation_xml.replacen("</p:sldIdLst>", &format!("{entry}</p:sldIdLst>"), 1)
    } else if let Some(pos) = presentation_xml.find("<p:sldIdLst/>") {
        let mut out = presentation_xml.to_string();
        out.replace_range(pos..pos + "<p:sldIdLst/>".len(), &format!("<p:sldIdLst>{entry}</p:sldIdLst>"));
        out
    } else {
        presentation_xml.replacen(
            "</p:presentation>",
            &format!("<p:sldIdLst>{entry}</p:sldIdLst></p:presentation>"),
            1,
        )
    }
}

fn insert_presentation_rel(rels_xml: &str, rid: &str, target: &str) -> String {
    let entry = format!(
        "<Relationship Id=\"{}\" \
Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/slide\" \
Target=\"{}\"/>",
        escape_attr(rid),
        escape_attr(target)
    );
    if rels_xml.contains("</Relationships>") {
        rels_xml.replacen("</Relationships>", &format!("{entry}</Relationships>"), 1)
    } else {
        format!("{rels_xml}{entry}")
    }
}

fn ensure_content_override(content_types: &str, part: &str, content_type: &str) -> String {
    let needle = format!("PartName=\"/{part}\"");
    if content_types.contains(&needle) {
        return content_types.to_string();
    }
    let entry = format!(
        "<Override PartName=\"/{part}\" ContentType=\"{content_type}\"/>"
    );
    if content_types.contains("</Types>") {
        content_types.replacen("</Types>", &format!("{entry}</Types>"), 1)
    } else {
        format!("{content_types}{entry}")
    }
}

/// Fill tokens in a `.pptx` held in memory. Returns the rewritten package
/// plus the total replacement count (`tokens_filled`).
pub fn fill_pptx_bytes(
    template: &[u8],
    values: &BTreeMap<String, String>,
) -> Result<(Vec<u8>, u64), PptxTemplateError> {
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(template))
        .map_err(|e| PptxTemplateError::NotZip(e.to_string()))?;
    let names: Vec<String> = archive.file_names().map(|s| s.to_string()).collect();
    if !names.iter().any(|n| n == "ppt/presentation.xml") {
        return Err(PptxTemplateError::MissingPart(
            "ppt/presentation.xml".to_string(),
        ));
    }
    let mut filled: u64 = 0;
    let mut parts: Vec<(String, Vec<u8>, zip::CompressionMethod)> =
        Vec::with_capacity(names.len());
    for name in &names {
        if name.ends_with('/') {
            continue;
        }
        let mut file = archive
            .by_name(name)
            .map_err(|e| PptxTemplateError::NotZip(format!("{name}: {e}")))?;
        let compression = file.compression();
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)
            .map_err(|e| PptxTemplateError::NotZip(format!("{name}: {e}")))?;
        drop(file);
        if !is_fillable_part(name) {
            parts.push((name.clone(), bytes, compression));
            continue;
        }
        let xml = String::from_utf8(bytes)
            .map_err(|e| PptxTemplateError::MalformedXml(name.clone(), e.to_string()))?;
        roxmltree::Document::parse(&xml)
            .map_err(|e| PptxTemplateError::MalformedXml(name.clone(), e.to_string()))?;
        let rewritten = fill_xml_part(&xml, values, &mut filled);
        parts.push((name.clone(), rewritten.into_bytes(), compression));
    }
    let bytes = write_parts(&parts)?;
    Ok((bytes, filled))
}

fn write_parts(
    parts: &[(String, Vec<u8>, zip::CompressionMethod)],
) -> Result<Vec<u8>, PptxTemplateError> {
    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, bytes, compression) in parts {
        let options =
            zip::write::SimpleFileOptions::default().compression_method(*compression);
        writer.start_file(name.as_str(), options).map_err(|e| {
            PptxTemplateError::WriteOutput(
                name.to_string(),
                std::io::Error::other(e.to_string()),
            )
        })?;
        writer.write_all(bytes).map_err(|e| {
            PptxTemplateError::WriteOutput(
                name.to_string(),
                std::io::Error::other(e.to_string()),
            )
        })?;
    }
    let cursor = writer.finish().map_err(|e| {
        PptxTemplateError::WriteOutput(
            "output".to_string(),
            std::io::Error::other(e.to_string()),
        )
    })?;
    Ok(cursor.into_inner())
}

/// Append slides from `spec` to a `.pptx` held in memory, resolving each
/// layout against the package's own layouts. Returns the rewritten package.
pub fn append_slides_bytes(
    pptx: &[u8],
    spec: &AddSlidesSpec,
) -> Result<Vec<u8>, PptxTemplateError> {
    if spec.slides.is_empty() {
        return Ok(pptx.to_vec());
    }
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(pptx))
        .map_err(|e| PptxTemplateError::NotZip(e.to_string()))?;
    let names: Vec<String> = archive.file_names().map(|s| s.to_string()).collect();
    let mut parts: Vec<(String, Vec<u8>, zip::CompressionMethod)> =
        Vec::with_capacity(names.len() + spec.slides.len() * 3);
    let mut texts: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    for name in &names {
        if name.ends_with('/') {
            continue;
        }
        let mut file = archive
            .by_name(name)
            .map_err(|e| PptxTemplateError::NotZip(format!("{name}: {e}")))?;
        let compression = file.compression();
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)
            .map_err(|e| PptxTemplateError::NotZip(format!("{name}: {e}")))?;
        drop(file);
        texts.insert(name.clone(), bytes.clone());
        parts.push((name.clone(), bytes, compression));
    }
    let presentation_xml = String::from_utf8(
        texts
            .get("ppt/presentation.xml")
            .ok_or_else(|| {
                PptxTemplateError::MissingPart("ppt/presentation.xml".to_string())
            })?
            .clone(),
    )
    .map_err(|e| PptxTemplateError::MalformedXml("ppt/presentation.xml".to_string(), e.to_string()))?;
    let presentation_rels_xml = String::from_utf8(
        texts
            .get("ppt/_rels/presentation.xml.rels")
            .ok_or_else(|| {
                PptxTemplateError::MissingPart(
                    "ppt/_rels/presentation.xml.rels".to_string(),
                )
            })?
            .clone(),
    )
    .map_err(|e| {
        PptxTemplateError::MalformedXml(
            "ppt/_rels/presentation.xml.rels".to_string(),
            e.to_string(),
        )
    })?;
    let mut content_types_xml = String::from_utf8(
        texts
            .get("[Content_Types].xml")
            .ok_or_else(|| PptxTemplateError::MissingPart("[Content_Types].xml".to_string()))?
            .clone(),
    )
    .map_err(|e| {
        PptxTemplateError::MalformedXml("[Content_Types].xml".to_string(), e.to_string())
    })?;
    roxmltree::Document::parse(&presentation_xml).map_err(|e| {
        PptxTemplateError::MalformedXml("ppt/presentation.xml".to_string(), e.to_string())
    })?;

    // Layout catalog in slide_layouts order.
    let xml_parts: BTreeMap<String, String> = texts
        .iter()
        .filter_map(|(name, bytes)| {
            String::from_utf8(bytes.clone()).ok().map(|xml| (name.clone(), xml))
        })
        .collect();
    let layout_targets = layout_parts_in_order(&presentation_xml, &presentation_rels_xml);
    if layout_targets.is_empty() {
        return Err(PptxTemplateError::MissingPart(
            "no slide layouts in ppt/presentation.xml".to_string(),
        ));
    }
    let layout_names = layout_names_in_package(
        &presentation_xml,
        &presentation_rels_xml,
        &xml_parts,
    );

    let mut used_slides = existing_slide_numbers(&names);
    let mut used_notes = existing_notes_numbers(&names);
    let mut next_sld_id = max_sld_id_number(&presentation_xml);
    let mut next_rid = max_rid_number(&presentation_rels_xml);
    // Slide rIds already present in the presentation rels.
    let mut seen_rids: BTreeSet<String> = REL_RE
        .captures_iter(&presentation_rels_xml)
        .map(|c| c[1].to_string())
        .collect();

    let mut presentation_xml = presentation_xml;
    let mut presentation_rels_xml = presentation_rels_xml;

    for slide_spec in &spec.slides {
        let layout_idx = resolve_layout_index(&slide_spec.layout, &layout_names)?;
        let layout_part = &layout_targets[layout_idx];
        // Layout target relative to ppt/slides/.
        let layout_file = layout_part
            .strip_prefix("ppt/")
            .unwrap_or(layout_part);
        let layout_rel_target = format!("../{layout_file}");

        let mut slide_no = 1usize;
        while used_slides.contains(&slide_no) && slide_no < MAX_NEW_PART_SCAN {
            slide_no += 1;
        }
        used_slides.insert(slide_no);
        let slide_part = format!("ppt/slides/slide{slide_no}.xml");
        let slide_rels_part = format!("ppt/slides/_rels/slide{slide_no}.xml.rels");

        let mut notes_part_opt: Option<String> = None;
        if let Some(notes) = &slide_spec.notes {
            let mut notes_no = slide_no;
            while used_notes.contains(&notes_no) && notes_no < MAX_NEW_PART_SCAN {
                notes_no += 1;
            }
            used_notes.insert(notes_no);
            let notes_part = format!("ppt/notesSlides/notesSlide{notes_no}.xml");
            let notes_rels_part =
                format!("ppt/notesSlides/_rels/notesSlide{notes_no}.xml.rels");
            let notes_xml = make_notes_xml(notes);
            roxmltree::Document::parse(&notes_xml).map_err(|e| {
                PptxTemplateError::MalformedXml(notes_part.clone(), e.to_string())
            })?;
            parts.push((
                notes_part.clone(),
                notes_xml.into_bytes(),
                zip::CompressionMethod::Deflated,
            ));
            parts.push((
                notes_rels_part,
                notes_rels_xml().into_bytes(),
                zip::CompressionMethod::Deflated,
            ));
            content_types_xml = ensure_content_override(
                &content_types_xml,
                &notes_part,
                "application/vnd.openxmlformats-officedocument.presentationml.notesSlide+xml",
            );
            notes_part_opt = Some(format!("../notesSlides/notesSlide{notes_no}.xml"));
        }

        let slide_xml = make_slide_xml(slide_spec.title.as_deref(), &slide_spec.bullets);
        roxmltree::Document::parse(&slide_xml).map_err(|e| {
            PptxTemplateError::MalformedXml(slide_part.clone(), e.to_string())
        })?;
        let rels_xml = slide_rels_xml(&layout_rel_target, notes_part_opt.as_deref());
        parts.push((
            slide_part.clone(),
            slide_xml.into_bytes(),
            zip::CompressionMethod::Deflated,
        ));
        parts.push((
            slide_rels_part.clone(),
            rels_xml.into_bytes(),
            zip::CompressionMethod::Deflated,
        ));
        content_types_xml = ensure_content_override(
            &content_types_xml,
            &slide_part,
            "application/vnd.openxmlformats-officedocument.presentationml.slide+xml",
        );

        next_sld_id += 1;
        next_rid += 1;
        while seen_rids.contains(&format!("rId{next_rid}")) {
            next_rid += 1;
        }
        let new_rid = format!("rId{next_rid}");
        seen_rids.insert(new_rid.clone());
        presentation_xml = insert_sld_id(&presentation_xml, next_sld_id, &new_rid);
        let slide_target = format!("slides/slide{slide_no}.xml");
        presentation_rels_xml =
            insert_presentation_rel(&presentation_rels_xml, &new_rid, &slide_target);
    }

    for (name, bytes, _) in parts.iter_mut() {
        if name == "ppt/presentation.xml" {
            *bytes = presentation_xml.clone().into_bytes();
        } else if name == "ppt/_rels/presentation.xml.rels" {
            *bytes = presentation_rels_xml.clone().into_bytes();
        } else if name == "[Content_Types].xml" {
            *bytes = content_types_xml.clone().into_bytes();
        }
    }
    roxmltree::Document::parse(&presentation_xml).map_err(|e| {
        PptxTemplateError::MalformedXml("ppt/presentation.xml".to_string(), e.to_string())
    })?;
    write_parts(&parts)
}

/// Successful run report mirroring the script's stdout JSON.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TemplateReport {
    pub output: String,
    pub tokens_filled: u64,
}

/// Fill `template_path` with `values`, append `add_slides` when present, and
/// write atomically to `output_path`. Mirrors `main()` without argparse.
pub fn apply_template_files(
    template_path: &Path,
    values: Option<&BTreeMap<String, String>>,
    add_slides: Option<&AddSlidesSpec>,
    output_path: &Path,
) -> Result<TemplateReport, PptxTemplateError> {
    let template = std::fs::read(template_path).map_err(|e| {
        PptxTemplateError::ReadTemplate(template_path.display().to_string(), e)
    })?;
    let empty = BTreeMap::new();
    let values = values.unwrap_or(&empty);
    let (filled_bytes, tokens_filled) = fill_pptx_bytes(&template, values)?;
    let final_bytes = match add_slides {
        Some(spec) => append_slides_bytes(&filled_bytes, spec)?,
        None => filled_bytes,
    };
    if let Some(parent) = output_path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(|e| {
                PptxTemplateError::WriteOutput(output_path.display().to_string(), e)
            })?;
        }
    }
    let tmp = output_path.with_extension("pptx.tmp");
    std::fs::write(&tmp, &final_bytes)
        .map_err(|e| PptxTemplateError::WriteOutput(tmp.display().to_string(), e))?;
    std::fs::rename(&tmp, output_path)
        .map_err(|e| PptxTemplateError::WriteOutput(output_path.display().to_string(), e))?;
    Ok(TemplateReport {
        output: output_path.display().to_string(),
        tokens_filled,
    })
}

/// All `<a:t>` texts in a slide/notes part, unescaped, in document order.
pub fn part_text_nodes(xml: &str) -> Vec<String> {
    AT_TEXT_RE
        .captures_iter(xml)
        .map(|c| unescape_xml_text(&c[1]))
        .collect()
}

/// Joined visible text of a part (`<a:t>` nodes concatenated).
pub fn part_joined_text(xml: &str) -> String {
    part_text_nodes(xml).concat()
}
