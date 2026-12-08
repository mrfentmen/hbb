//! Create a PDF from a JSON document spec (reportlab platypus plan).
//!
//! PARITY: `skills/productivity/pdf/scripts/pdf_create.py` @ a6d60ed
//! (130 LOC, ported 1:1 for observable behavior).
//!
//! Upstream reads a UTF-8 JSON spec (`title`, `author`, `page_size`,
//! `page_numbers`, `elements` of `heading`/`paragraph`/`table`/`image`/
//! `pagebreak`), imports `reportlab`, builds a platypus story, draws
//! `Page N` footers, writes the output file, and prints
//! `{"output": ..., "elements": N}`.
//!
//! DOCUMENTED DIVERGENCE: `Cargo.toml` is frozen and carries no PDF crate, so
//! the byte-level render (`SimpleDocTemplate`, styles, `Table`/`TableStyle`,
//! image scaling, footer canvas ops) is the caller's job behind
//! [`PdfCreateBackend`]. This module owns everything around it: request
//! validation, page-size and heading-level normalization, table/image option
//! semantics, the exact stderr strings, exit codes, warning lines, page-number
//! geometry, and the result JSON. Exit codes are [`EXIT_SUCCESS`] and
//! [`EXIT_MISSING_DEPENDENCY`]; every other upstream traceback (bad JSON,
//! malformed element) surfaces as [`SpecError`] for the caller to map to a
//! non-zero exit.

use std::fmt;

/// Process exit code on success.
pub const EXIT_SUCCESS: i32 = 0;
/// Process exit code when `reportlab` is not importable.
pub const EXIT_MISSING_DEPENDENCY: i32 = 2;

/// Exact stderr line when `reportlab` cannot be imported.
pub const MISSING_REPORTLAB_MESSAGE: &str = "Missing dependency: 'reportlab' is not importable here; rerun with the documents interpreter $PY from the pdf skill's Prerequisites setup block";

/// Page size selected by `spec["page_size"]`: anything case-insensitively
/// equal to `"letter"` is letter, everything else (including missing) is A4.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PageSize {
    A4,
    Letter,
}

/// Resolve the page size exactly like upstream:
/// `letter if str(spec.get("page_size", "A4")).lower() == "letter" else A4`.
pub fn resolve_page_size(raw: Option<&serde_json::Value>) -> PageSize {
    let text = match raw {
        None | Some(serde_json::Value::Null) => String::from("A4"),
        Some(serde_json::Value::String(s)) => s.clone(),
        Some(serde_json::Value::Bool(b)) => b.to_string(),
        Some(serde_json::Value::Number(n)) => n.to_string(),
        Some(_) => String::new(),
    };
    if text.trim().to_lowercase() == "letter" {
        PageSize::Letter
    } else {
        PageSize::A4
    }
}

/// Reportlab `pagesizes` dimensions in points: A4 `(595.27.., 841.89..)`,
/// letter `(612.0, 792.0)`.
pub fn page_dimensions(size: PageSize) -> (f64, f64) {
    match size {
        PageSize::A4 => (595.2755905511812, 841.8897637795276),
        PageSize::Letter => (612.0, 792.0),
    }
}

/// Footer geometry: centred at half the page width, half an inch up
/// (`0.5 * inch`, inch = 72pt).
pub fn footer_position(size: PageSize) -> (f64, f64) {
    let (width, _) = page_dimensions(size);
    (width / 2.0, 36.0)
}

/// Footer text drawn on every page when page numbers are enabled.
pub fn page_number_text(page: u64) -> String {
    format!("Page {page}")
}

/// Python truthiness for JSON values, mirroring `spec.get("page_numbers",
/// True)` / `el.get("header", True)`: missing takes the default, otherwise
/// null is false, bools pass through, numbers compare against zero, strings
/// and containers test emptiness.
pub fn is_truthy_json(raw: Option<&serde_json::Value>, default: bool) -> bool {
    match raw {
        None => default,
        Some(serde_json::Value::Null) => false,
        Some(serde_json::Value::Bool(b)) => *b,
        Some(serde_json::Value::Number(n)) => {
            if let Some(i) = n.as_i64() {
                i != 0
            } else if let Some(u) = n.as_u64() {
                u != 0
            } else {
                n.as_f64().is_none_or(|f| f != 0.0)
            }
        }
        Some(serde_json::Value::String(s)) => !s.is_empty(),
        Some(serde_json::Value::Array(items)) => !items.is_empty(),
        Some(serde_json::Value::Object(map)) => !map.is_empty(),
    }
}

/// `spec.get("page_numbers", True)`.
pub fn page_numbers_enabled(spec: &serde_json::Value) -> bool {
    is_truthy_json(spec.get("page_numbers"), true)
}

/// `el.get("header", True)` mapped to platypus `repeatRows`.
pub fn repeat_header_rows(raw: Option<&serde_json::Value>) -> u8 {
    u8::from(is_truthy_json(raw, true))
}

/// `spec.get("title"|"text", "")`: missing/null become `""`, strings pass
/// through, scalars stringify, containers serialize as JSON.
pub fn spec_text(raw: Option<&serde_json::Value>) -> String {
    match raw {
        None | Some(serde_json::Value::Null) => String::new(),
        Some(serde_json::Value::String(s)) => s.clone(),
        Some(serde_json::Value::Number(n)) => n.to_string(),
        Some(serde_json::Value::Bool(b)) => b.to_string(),
        Some(v) => v.to_string(),
    }
}

/// Clamp a converted heading level into platypus `Heading1..=Heading3`.
pub fn clamp_heading_level(level: i64) -> u8 {
    level.clamp(1, 3) as u8
}

/// Typed failure planning one document spec.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpecError {
    /// The top-level spec is not a JSON object.
    NotAnObject,
    /// `spec["elements"]` is present but not an array.
    ElementsNotArray,
    /// `elements[i]` is not an object (`el.get` would raise upstream).
    ElementNotObject(usize),
    /// `heading` level is not coercible via `int(...)` (upstream `TypeError`).
    InvalidHeadingLevel(usize),
    /// `table` rows are present but not an array of arrays.
    InvalidTableRows(usize),
    /// `image` dimensions are not coercible via `float(...)`.
    InvalidImageSize(usize),
    /// `image` has no `path` (upstream `KeyError` on `el["path"]`).
    MissingImagePath(usize),
}

impl fmt::Display for SpecError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotAnObject => f.write_str("spec must be a JSON object"),
            Self::ElementsNotArray => f.write_str("spec \"elements\" must be an array"),
            Self::ElementNotObject(i) => write!(f, "elements[{i}] must be an object"),
            Self::InvalidHeadingLevel(i) => {
                write!(f, "elements[{i}] heading \"level\" must be an integer")
            }
            Self::InvalidTableRows(i) => {
                write!(f, "elements[{i}] table \"rows\" must be an array of arrays")
            }
            Self::InvalidImageSize(i) => {
                write!(f, "elements[{i}] image \"width\"/\"height\" must be numeric")
            }
            Self::MissingImagePath(i) => {
                write!(f, "elements[{i}] image element is missing \"path\"")
            }
        }
    }
}

impl std::error::Error for SpecError {}

/// `int(el.get("level", 1))` then clamped to 1..=3: missing/null become 1,
/// floats truncate toward zero, numeric strings parse, bools act as 1/0.
/// Anything else is [`SpecError::InvalidHeadingLevel`] (upstream raises).
pub fn parse_heading_level(raw: Option<&serde_json::Value>, index: usize) -> Result<u8, SpecError> {
    let invalid = SpecError::InvalidHeadingLevel(index);
    let level = match raw {
        None | Some(serde_json::Value::Null) => 1,
        Some(serde_json::Value::Bool(true)) => 1,
        Some(serde_json::Value::Bool(false)) => 0,
        Some(serde_json::Value::Number(n)) => {
            if let Some(i) = n.as_i64() {
                i
            } else if let Some(f) = n.as_f64() {
                f.trunc() as i64
            } else {
                return Err(invalid);
            }
        }
        Some(serde_json::Value::String(s)) => {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                return Err(invalid);
            }
            match trimmed.parse::<f64>() {
                Ok(v) => v.trunc() as i64,
                Err(_) => return Err(invalid),
            }
        }
        Some(_) => return Err(invalid),
    };
    Ok(clamp_heading_level(level))
}

/// `float(el["width"|"height"])` guarded by truthiness: missing, null, zero,
/// and empty string mean "not given" (`if el.get(...):` skips them).
pub fn parse_image_dim(
    raw: Option<&serde_json::Value>,
    index: usize,
) -> Result<Option<f64>, SpecError> {
    let invalid = SpecError::InvalidImageSize(index);
    match raw {
        None | Some(serde_json::Value::Null) => Ok(None),
        Some(serde_json::Value::Bool(true)) => Ok(Some(1.0)),
        Some(serde_json::Value::Bool(false)) => Ok(None),
        Some(serde_json::Value::Number(n)) => {
            let value = n.as_f64().ok_or(invalid)?;
            Ok(if value == 0.0 { None } else { Some(value) })
        }
        Some(serde_json::Value::String(s)) => {
            if s.trim().is_empty() {
                return Ok(None);
            }
            match s.trim().parse::<f64>() {
                Ok(value) => Ok(if value == 0.0 { None } else { Some(value) }),
                Err(_) => Err(invalid),
            }
        }
        Some(_) => Err(invalid),
    }
}

/// Aspect-ratio keep from upstream: with only `width` given, the backend
/// scales height as `width * imageHeight / imageWidth`. Degenerate natural
/// sizes fall back to the requested width alone.
pub fn resolve_image_size(
    requested_width: Option<f64>,
    requested_height: Option<f64>,
    natural: Option<(f64, f64)>,
) -> (Option<f64>, Option<f64>) {
    match (requested_width, requested_height, natural) {
        (Some(width), None, Some((native_w, native_h))) if native_w > 0.0 && native_h > 0.0 => {
            (Some(width), Some(width * native_h / native_w))
        }
        (width, height, _) => (width, height),
    }
}

/// Python `repr()` of an element `type` for the unknown-type warning.
/// Strings render single-quoted; scalars use Python spellings.
pub fn python_repr(value: &serde_json::Value) -> String {
    match value {
        serde_json::Value::Null => String::from("None"),
        serde_json::Value::Bool(true) => String::from("True"),
        serde_json::Value::Bool(false) => String::from("False"),
        serde_json::Value::Number(n) => n.to_string(),
        serde_json::Value::String(s) => {
            let mut out = String::with_capacity(s.len() + 2);
            out.push('\'');
            for ch in s.chars() {
                match ch {
                    '\\' => out.push_str("\\\\"),
                    '\'' => out.push_str("\\'"),
                    '\n' => out.push_str("\\n"),
                    '\r' => out.push_str("\\r"),
                    '\t' => out.push_str("\\t"),
                    _ => out.push(ch),
                }
            }
            out.push('\'');
            out
        }
        other => other.to_string(),
    }
}

fn is_known_type(element_type: Option<&serde_json::Value>) -> bool {
    match element_type {
        Some(serde_json::Value::String(s)) => {
            matches!(s.as_str(), "heading" | "paragraph" | "table" | "image" | "pagebreak")
        }
        _ => false,
    }
}

/// `Warning: unknown element type {etype!r}, skipped` when `type` is absent
/// or not one of the five known kinds; `None` for known kinds.
pub fn unknown_type_warning(element_type: Option<&serde_json::Value>) -> Option<String> {
    if is_known_type(element_type) {
        return None;
    }
    let rendered = match element_type {
        None => String::from("None"),
        Some(value) => python_repr(value),
    };
    Some(format!("Warning: unknown element type {rendered}, skipped"))
}

/// One planned story element in spec order.
#[derive(Debug, Clone, PartialEq)]
pub enum PlannedElement {
    Heading { level: u8, text: String },
    Paragraph { text: String },
    Table { rows: Vec<Vec<serde_json::Value>>, header: bool },
    Image { path: String, width: Option<f64>, height: Option<f64> },
    PageBreak,
}

/// Pure build plan: ordered story plus the warnings the backend prints to
/// stderr. `element_count` is the raw `len(spec["elements"])` that the result
/// JSON reports; `elements` omits skipped entries (empty tables, unknown
/// types) exactly like the upstream story.
#[derive(Debug, Clone, PartialEq)]
pub struct BuildPlan {
    pub title: String,
    pub author: String,
    pub page_size: PageSize,
    pub page_numbers: bool,
    pub elements: Vec<PlannedElement>,
    pub warnings: Vec<String>,
    pub element_count: usize,
}

/// Plan one parsed spec object (`serde_json::from_str` output).
pub fn plan_build(spec: &serde_json::Value) -> Result<BuildPlan, SpecError> {
    let map = spec.as_object().ok_or(SpecError::NotAnObject)?;
    let raw_elements: &[serde_json::Value] = match map.get("elements") {
        None => &[],
        Some(serde_json::Value::Array(items)) => items,
        Some(_) => return Err(SpecError::ElementsNotArray),
    };
    let mut elements = Vec::new();
    let mut warnings = Vec::new();
    for (index, element) in raw_elements.iter().enumerate() {
        let item = element.as_object().ok_or(SpecError::ElementNotObject(index))?;
        match item.get("type").and_then(serde_json::Value::as_str) {
            Some("heading") => {
                let level = parse_heading_level(item.get("level"), index)?;
                let text = spec_text(item.get("text"));
                elements.push(PlannedElement::Heading { level, text });
            }
            Some("paragraph") => {
                let text = spec_text(item.get("text"));
                elements.push(PlannedElement::Paragraph { text });
            }
            Some("table") => {
                let rows = match item.get("rows") {
                    None => Vec::new(),
                    Some(serde_json::Value::Array(rows)) => {
                        let mut parsed = Vec::with_capacity(rows.len());
                        for row in rows {
                            match row {
                                serde_json::Value::Array(cells) => parsed.push(cells.clone()),
                                _ => return Err(SpecError::InvalidTableRows(index)),
                            }
                        }
                        parsed
                    }
                    Some(_) => return Err(SpecError::InvalidTableRows(index)),
                };
                if rows.is_empty() {
                    continue;
                }
                let header = is_truthy_json(item.get("header"), true);
                elements.push(PlannedElement::Table { rows, header });
            }
            Some("image") => {
                let path = item
                    .get("path")
                    .and_then(serde_json::Value::as_str)
                    .ok_or(SpecError::MissingImagePath(index))?;
                let width = parse_image_dim(item.get("width"), index)?;
                let height = parse_image_dim(item.get("height"), index)?;
                elements.push(PlannedElement::Image {
                    path: path.to_string(),
                    width,
                    height,
                });
            }
            Some("pagebreak") => elements.push(PlannedElement::PageBreak),
            _ => {
                if let Some(warning) = unknown_type_warning(item.get("type")) {
                    warnings.push(warning);
                }
            }
        }
    }
    Ok(BuildPlan {
        title: spec_text(map.get("title")),
        author: spec_text(map.get("author")),
        page_size: resolve_page_size(map.get("page_size")),
        page_numbers: is_truthy_json(map.get("page_numbers"), true),
        elements,
        warnings,
        element_count: raw_elements.len(),
    })
}

/// Result JSON shape printed on success:
/// `{"output": ..., "elements": len(spec["elements"])}`.
pub fn result_json(output: &str, element_count: usize) -> serde_json::Value {
    serde_json::json!({
        "output": output,
        "elements": element_count,
    })
}

/// Validated CLI request: positional spec path plus required `-o/--output`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreateRequest {
    pub spec: String,
    pub output: String,
}

/// Typed validation failure for [`validate_request`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CreateRequestError {
    /// The positional spec path was missing or empty.
    MissingSpec,
    /// `-o/--output` was missing or empty (upstream marks it required).
    MissingOutput,
}

impl fmt::Display for CreateRequestError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingSpec => f.write_str("spec path is required"),
            Self::MissingOutput => f.write_str("output path is required (-o/--output)"),
        }
    }
}

impl std::error::Error for CreateRequestError {}

/// Validate raw CLI values into a [`CreateRequest`].
pub fn validate_request(spec: &str, output: &str) -> Result<CreateRequest, CreateRequestError> {
    if spec.is_empty() {
        return Err(CreateRequestError::MissingSpec);
    }
    if output.is_empty() {
        return Err(CreateRequestError::MissingOutput);
    }
    Ok(CreateRequest {
        spec: spec.to_string(),
        output: output.to_string(),
    })
}

/// Executor seam: byte-level PDF render using the caller's reportlab stack.
/// Must build the platypus story from `plan` in order (styles, table style
/// with grid/valign plus header background/font when `header`, image aspect
/// via [`resolve_image_size`], footers via [`footer_position`] and
/// [`page_number_text`] when `page_numbers`), write `output`, and print
/// [`result_json`]. A missing reportlab install exits with
/// [`EXIT_MISSING_DEPENDENCY`] and [`MISSING_REPORTLAB_MESSAGE`].
pub trait PdfCreateBackend {
    type Error: std::error::Error;
    fn build_pdf(&self, plan: &BuildPlan, output: &str) -> Result<(), Self::Error>;
}
