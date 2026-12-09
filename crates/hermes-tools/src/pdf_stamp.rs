//! Stamp text or an image at coordinates onto selected PDF pages.
//!
//! PARITY: skills/productivity/pdf/scripts/pdf_stamp.py @ a6d60ed (143 LOC).
//!
//! Upstream builds an in-memory single-page overlay with reportlab, then merges
//! it onto each selected page with pypdf. Coordinates are PDF points, origin
//! bottom-left. Covers 'sign here' arrows, diagonal DRAFT banners, and
//! page-corner labels.
//!
//! PORT SEAMS (documented divergences):
//! - PDF byte I/O (`pypdf.PdfReader`/`PdfWriter`, reportlab canvas, PIL image
//!   open) has no analog without new dependencies (task forbids new deps), so
//!   this module ports the pure, observable layer verbatim: page-spec parsing,
//!   request defaults/validation, hex-color parsing (reportlab `HexColor`),
//!   image draw-size resolution (PIL aspect branch), overlay placement spec
//!   (translate/rotate/alpha/text-vs-image), overlay-cache planning (one
//!   overlay per distinct page size), result-JSON shape, and the exact
//!   error-message/exit-code contract (2 missing dep, 3 encrypted, 4 bad
//!   pages). Byte execution (read/merge/write) belongs to a future backend
//!   crate; the missing-dependency message is preserved word-for-word so the
//!   unconfigured state stays observable.
//! - `argparse` stays a data contract ([`StampRequest`] defaults mirror every
//!   upstream default); argv tokenizing lives in the CLI layer, not here.
//! - `HexColor` accepts `#RRGGBB` (the only shape upstream tests exercise);
//!   anything else is an error rather than a traceback (same failure, clean
//!   message, exit 1 — upstream leaves it uncaught).

use std::collections::BTreeSet;
use std::fmt;

/// Upstream `--pages` default: all pages (`1-`).
pub const DEFAULT_PAGES_SPEC: &str = "1-";
/// Upstream `--font` default.
pub const DEFAULT_FONT: &str = "Helvetica";
/// Upstream `--font-size` default (points).
pub const DEFAULT_FONT_SIZE: f64 = 24.0;
/// Upstream `--color` default.
pub const DEFAULT_COLOR: &str = "#000000";
/// Upstream `--rotation` default (degrees counterclockwise).
pub const DEFAULT_ROTATION: f64 = 0.0;
/// Upstream `--opacity` default.
pub const DEFAULT_OPACITY: f64 = 1.0;

/// Upstream exit code when `pypdf`/`reportlab` cannot be imported.
pub const EXIT_MISSING_DEPENDENCY: i32 = 2;
/// Upstream exit code when the input is encrypted and `--password` is absent/wrong.
pub const EXIT_ENCRYPTED: i32 = 3;
/// Upstream exit code when `--pages` selects pages outside `1-page_count`.
pub const EXIT_BAD_PAGES: i32 = 4;

/// Upstream missing-dependency stderr, word-for-word.
pub const MISSING_DEPENDENCY_MESSAGE: &str = "Missing dependency: 'pypdf reportlab' is not importable here; rerun with the documents interpreter $PY from the pdf skill's Prerequisites setup block";
/// Upstream encrypted-input stderr.
pub const ENCRYPTED_MESSAGE: &str = "Error: input is encrypted; pass --password";

/// What gets stamped (upstream `--text` vs `--image` exclusive group).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StampKind {
    Text,
    Image,
}

impl fmt::Display for StampKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StampKind::Text => write!(f, "text"),
            StampKind::Image => write!(f, "image"),
        }
    }
}

/// Failure modes with upstream exit codes.
#[derive(Debug, Clone, PartialEq)]
pub enum StampError {
    /// `pages out of range 1-{page_count}: {sorted}` or bad-int literal.
    BadPages(String),
    /// Encrypted input without a usable password.
    Encrypted,
    /// `pypdf`/`reportlab` unavailable.
    MissingDependency,
    /// Bad request shape (both/neither of text/image, bad color).
    InvalidRequest(String),
}

impl fmt::Display for StampError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StampError::BadPages(msg) => write!(f, "Error: {msg}"),
            StampError::Encrypted => write!(f, "{ENCRYPTED_MESSAGE}"),
            StampError::MissingDependency => write!(f, "{MISSING_DEPENDENCY_MESSAGE}"),
            StampError::InvalidRequest(msg) => write!(f, "Error: {msg}"),
        }
    }
}

impl std::error::Error for StampError {}

impl StampError {
    /// Upstream process exit code for this failure.
    pub fn exit_code(&self) -> i32 {
        match self {
            StampError::MissingDependency => EXIT_MISSING_DEPENDENCY,
            StampError::Encrypted => EXIT_ENCRYPTED,
            StampError::BadPages(_) => EXIT_BAD_PAGES,
            // Upstream leaves color/shape misuse uncaught (traceback, exit 1).
            StampError::InvalidRequest(_) => 1,
        }
    }
}

/// Upstream CLI contract as data (mirrors every `argparse` default).
#[derive(Debug, Clone, PartialEq)]
pub struct StampRequest {
    pub pdf: String,
    pub output: String,
    pub text: Option<String>,
    pub image: Option<String>,
    pub x: f64,
    pub y: f64,
    pub pages_spec: String,
    pub font: String,
    pub font_size: f64,
    pub color: String,
    pub rotation: f64,
    pub opacity: f64,
    pub width: Option<f64>,
    pub height: Option<f64>,
    pub under: bool,
    pub password: Option<String>,
}

impl StampRequest {
    /// Minimal constructor; remaining fields carry upstream defaults.
    pub fn new(
        pdf: impl Into<String>,
        output: impl Into<String>,
        x: f64,
        y: f64,
    ) -> Self {
        Self {
            pdf: pdf.into(),
            output: output.into(),
            text: None,
            image: None,
            x,
            y,
            pages_spec: DEFAULT_PAGES_SPEC.to_string(),
            font: DEFAULT_FONT.to_string(),
            font_size: DEFAULT_FONT_SIZE,
            color: DEFAULT_COLOR.to_string(),
            rotation: DEFAULT_ROTATION,
            opacity: DEFAULT_OPACITY,
            width: None,
            height: None,
            under: false,
            password: None,
        }
    }

    /// Upstream mutually-exclusive required group: exactly one of text/image.
    pub fn kind(&self) -> Result<StampKind, StampError> {
        match (self.text.as_ref(), self.image.as_ref()) {
            (Some(_), None) => Ok(StampKind::Text),
            (None, Some(_)) => Ok(StampKind::Image),
            (Some(_), Some(_)) => Err(StampError::InvalidRequest(
                "not both --text and --image".to_string(),
            )),
            (None, None) => Err(StampError::InvalidRequest(
                "one of --text or --image is required".to_string(),
            )),
        }
    }

    /// Validate color + kind eagerly (upstream fails inside `build_overlay`).
    pub fn validate(&self) -> Result<StampKind, StampError> {
        let kind = self.kind()?;
        parse_hex_color(&self.color)?;
        Ok(kind)
    }
}

/// Upstream `parse_pages`: 1-based ranges like `1-3,5` (default: all).
/// Empty parts are skipped; `start-` means `start-page_count`, `-end` means
/// `1-end`, `-` means all. Out-of-range pages raise listing every offender
/// sorted; bad integers raise with the Python literal message.
pub fn parse_pages(spec: &str, page_count: usize) -> Result<Vec<usize>, StampError> {
    let mut pages: BTreeSet<i128> = BTreeSet::new();
    for part in spec.split(',') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        if let Some((start_s, end_s)) = part.split_once('-') {
            let start: i128 = if start_s.trim().is_empty() {
                1
            } else {
                parse_int(start_s.trim())?
            };
            let end: i128 = if end_s.trim().is_empty() {
                page_count as i128
            } else {
                parse_int(end_s.trim())?
            };
            // Upstream `range(start, end + 1)` is empty when end < start.
            if end >= start {
                for p in start..=end {
                    pages.insert(p);
                }
            }
        } else {
            pages.insert(parse_int(part)?);
        }
    }
    let count = page_count as i128;
    let bad: Vec<i128> = pages.iter().copied().filter(|p| *p < 1 || *p > count).collect();
    if !bad.is_empty() {
        return Err(StampError::BadPages(format!(
            "pages out of range 1-{page_count}: {bad:?}"
        )));
    }
    Ok(pages.into_iter().map(|p| p as usize).collect())
}

fn parse_int(s: &str) -> Result<i128, StampError> {
    // Mirror Python `int(s)`: optional sign, ASCII digits only, unbounded.
    let t = s.trim();
    let digits = match t.strip_prefix(['+', '-']) {
        Some(rest) => rest,
        None => t,
    };
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return Err(StampError::BadPages(format!(
            "invalid literal for int() with base 10: '{s}'"
        )));
    }
    t.parse::<i128>().map_err(|_| {
        StampError::BadPages(format!("invalid literal for int() with base 10: '{s}'"))
    })
}

/// Upstream `reportlab.lib.colors.HexColor` for the `#RRGGBB` shapes the skill
/// uses (`#cc0000`, `#000000`). Anything else is an error.
pub fn parse_hex_color(s: &str) -> Result<(u8, u8, u8), StampError> {
    let hex = s.strip_prefix('#').ok_or_else(|| {
        StampError::InvalidRequest(format!("invalid color '{s}': expected #RRGGBB"))
    })?;
    if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(StampError::InvalidRequest(format!(
            "invalid color '{s}': expected #RRGGBB"
        )));
    }
    let r = u8::from_str_radix(&hex[0..2], 16).map_err(|_| {
        StampError::InvalidRequest(format!("invalid color '{s}': expected #RRGGBB"))
    })?;
    let g = u8::from_str_radix(&hex[2..4], 16).map_err(|_| {
        StampError::InvalidRequest(format!("invalid color '{s}': expected #RRGGBB"))
    })?;
    let b = u8::from_str_radix(&hex[4..6], 16).map_err(|_| {
        StampError::InvalidRequest(format!("invalid color '{s}': expected #RRGGBB"))
    })?;
    Ok((r, g, b))
}

/// Upstream `build_overlay` image-size branch: explicit width/height win; when
/// only width is given the height preserves the PIL aspect
/// (`width * h / w`). No natural size (no PIL) leaves height unset.
pub fn resolve_image_draw_size(
    width: Option<f64>,
    height: Option<f64>,
    natural: Option<(f64, f64)>,
) -> (Option<f64>, Option<f64>) {
    match (width, height, natural) {
        (Some(w), None, Some((nw, nh))) if nw != 0.0 => (Some(w), Some(w * nh / nw)),
        (w, h, _) => (w, h),
    }
}

/// Pure overlay placement spec mirroring `build_overlay` canvas calls:
/// `setFillAlpha/setStrokeAlpha(opacity)` (very old reportlab without alpha is
/// ignored upstream — the spec always carries it), `translate(x, y)`,
/// optional `rotate(rotation)`, then text (`setFont`/`HexColor`/`drawString`)
/// or image (`drawImage` with resolved size, `mask="auto"`).
#[derive(Debug, Clone, PartialEq)]
pub struct OverlaySpec {
    pub page_width: f64,
    pub page_height: f64,
    pub x: f64,
    pub y: f64,
    pub rotation: f64,
    pub opacity: f64,
    pub content: OverlayContent,
}

#[derive(Debug, Clone, PartialEq)]
pub enum OverlayContent {
    Text {
        text: String,
        font: String,
        font_size: f64,
        color: (u8, u8, u8),
    },
    Image {
        path: String,
        width: Option<f64>,
        height: Option<f64>,
    },
}

/// Build the overlay spec for one page size (no PDF bytes emitted).
pub fn build_overlay_spec(
    req: &StampRequest,
    page_width: f64,
    page_height: f64,
    natural_image: Option<(f64, f64)>,
) -> Result<OverlaySpec, StampError> {
    let kind = req.kind()?;
    let content = match kind {
        StampKind::Text => {
            let color = parse_hex_color(&req.color)?;
            OverlayContent::Text {
                text: req.text.clone().expect("kind==Text"),
                font: req.font.clone(),
                font_size: req.font_size,
                color,
            }
        }
        StampKind::Image => {
            let (width, height) =
                resolve_image_draw_size(req.width, req.height, natural_image);
            OverlayContent::Image {
                path: req.image.clone().expect("kind==Image"),
                width,
                height,
            }
        }
    };
    Ok(OverlaySpec {
        page_width,
        page_height,
        x: req.x,
        y: req.y,
        rotation: req.rotation,
        opacity: req.opacity,
        content,
    })
}

/// Upstream `overlay_cache`: one overlay per distinct `(width, height)` among
/// stamped pages, first-seen order. `page_sizes[i]` is the `(w, h)` of 1-based
/// page `i + 1`; `stamped` holds 1-based page numbers.
pub fn plan_overlay_sizes(
    page_sizes: &[(f64, f64)],
    stamped: &[usize],
) -> Vec<(f64, f64)> {
    let mut distinct: Vec<(f64, f64)> = Vec::new();
    for &idx in stamped {
        let Some(&(w, h)) = page_sizes.get(idx.saturating_sub(1)) else {
            continue;
        };
        if !distinct.iter().any(|&(ew, eh)| ew == w && eh == h) {
            distinct.push((w, h));
        }
    }
    distinct
}

/// Upstream success stdout: `{"output":…, "stamped_pages":…, "kind":…}`
/// with `ensure_ascii=False` (raw UTF-8, insertion order output/stamped/kind).
pub fn result_json(output: &str, stamped_pages: &[usize], kind: StampKind) -> String {
    let value = serde_json::json!({
        "output": output,
        "stamped_pages": stamped_pages,
        "kind": kind.to_string(),
    });
    serde_json::to_string(&value).expect("result JSON serializes")
}
