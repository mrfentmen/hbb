//! Create a `.docx` document from a JSON spec.
//!
//! PARITY: skills/productivity/microsoft-office/scripts/docx_create.py @ a6d60ed
//! (177 LOC, ported 1:1).
//!
//! Spec shape mirrors the upstream module docstring: optional `page`
//! (width/height/margins in mm), `header` / `footer` strings, `styles`
//! (paragraph styles with font/size/bold/italic/color), and `blocks`
//! (`heading`, `paragraph`, `bullet_list`, `numbered_list`, `table`,
//! `image`, `page_break`, `toc`). Top-level `footer_page_numbers` adds a
//! "Page X of Y" footer built from PAGE/NUMPAGES fields, and a `toc` block
//! inserts a Table of Contents field. Field results are computed by
//! Word/LibreOffice when the file is opened, not here.
//!
//! PORT SEAMS (documented divergences):
//! - python-docx starts from its bundled default template; this port emits
//!   the minimal OOXML package from scratch (`zip` with deflate, the only
//!   Office-capable dep already in the tree). Page geometry uses the same
//!   units: twips for section size/margins, EMU for image extents.
//! - Image bytes come from disk like upstream (`doc.add_picture(path)`);
//!   native dimensions are sniffed from PNG IHDR / JPEG SOF headers with
//!   stdlib code (no Pillow here). `width_mm` scales height by aspect;
//!   without it the native size lands at 96dpi (9525 EMU/px).
//! - The CLI print (`{"ok", "output", "blocks"}`) is a caller concern:
//!   [`create_docx`] returns [`CreateSummary`] with the same values.

use std::io::Write;
use std::path::Path;

use serde_json::Value;

/// Raised when the spec or an asset cannot be turned into a document.
#[derive(Debug)]
pub struct DocxError(pub String);

impl std::fmt::Display for DocxError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl std::error::Error for DocxError {}

/// One formatted run inside a paragraph (`add_runs` item).
#[derive(Debug, Clone)]
pub struct RunSpec {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
}

/// One paragraph style (`add_styles` item).
#[derive(Debug, Clone)]
pub struct StyleSpec {
    pub name: String,
    pub base: Option<String>,
    pub font: Option<String>,
    pub size_pt: Option<f64>,
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub color: Option<String>,
}

/// Page geometry in millimetres (`apply_page` input).
#[derive(Debug, Clone, Default)]
pub struct PageSpec {
    pub width_mm: Option<f64>,
    pub height_mm: Option<f64>,
    pub margin_top_mm: Option<f64>,
    pub margin_bottom_mm: Option<f64>,
    pub margin_left_mm: Option<f64>,
    pub margin_right_mm: Option<f64>,
}

/// One content block (`add_block` input).
#[derive(Debug, Clone)]
pub enum Block {
    Heading { text: String, level: u32 },
    Paragraph { style: Option<String>, runs: Vec<RunSpec> },
    BulletList { items: Vec<String> },
    NumberedList { items: Vec<String> },
    Table {
        header: Vec<String>,
        rows: Vec<Vec<String>>,
        style: Option<String>,
        header_bold: bool,
    },
    Image { path: String, width_mm: Option<f64> },
    PageBreak,
    Toc,
}

/// Parsed document spec (the JSON object `main` loads).
#[derive(Debug, Clone, Default)]
pub struct DocxSpec {
    pub page: Option<PageSpec>,
    pub header: Option<String>,
    pub footer: Option<String>,
    pub styles: Vec<StyleSpec>,
    pub blocks: Vec<Block>,
    pub footer_page_numbers: bool,
}

/// What `main` prints: success flag, output path, and block count.
#[derive(Debug, Clone)]
pub struct CreateSummary {
    pub output: String,
    pub blocks: usize,
}

const NS_W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const NS_R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const TOC_INSTR: &str = " TOC \\o \"1-3\" \\h \\z \\u ";
const TOC_PLACEHOLDER: &str = "Table of contents - open in Word/LibreOffice and update fields to populate.";

/// python-docx default section: Letter 8.5x11in with 1in margins (twips).
const DEFAULT_PAGE_W_TWIPS: i64 = 12240;
const DEFAULT_PAGE_H_TWIPS: i64 = 15840;
const DEFAULT_MARGIN_TWIPS: i64 = 1440;

/// Built-in styles the default template provides (name, style id, kind).
const BUILTIN_STYLES: &[(&str, &str, &str)] = &[
    ("Normal", "Normal", "paragraph"),
    ("Heading 1", "Heading1", "paragraph"),
    ("Heading 2", "Heading2", "paragraph"),
    ("Heading 3", "Heading3", "paragraph"),
    ("List Bullet", "ListBullet", "paragraph"),
    ("List Number", "ListNumber", "paragraph"),
    ("Table Grid", "TableGrid", "table"),
    ("Light Grid Accent 1", "LightGridAccent1", "table"),
];

/// Millimetres to twips (section geometry), matching `Mm` through docx.
pub fn mm_to_twips(mm: f64) -> i64 {
    (mm * 1440.0 / 25.4).round() as i64
}

/// Millimetres to EMU (image extents), matching `Mm` through docx.
pub fn mm_to_emu(mm: f64) -> i64 {
    (mm * 36000.0).round() as i64
}

/// Built-in style id derivation: upstream drops spaces (`Table Grid` -> `TableGrid`).
pub fn style_id(name: &str) -> String {
    name.replace(' ', "")
}

fn xml_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(ch),
        }
    }
    out
}

fn opt_str<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key).and_then(Value::as_str)
}

fn opt_f64(v: &Value, key: &str) -> Option<f64> {
    v.get(key).and_then(Value::as_f64)
}

fn opt_bool(v: &Value, key: &str) -> Option<bool> {
    v.get(key).and_then(Value::as_bool)
}

fn cell_text(v: &Value) -> String {
    v.as_str().map(str::to_string).unwrap_or_else(|| v.to_string())
}

fn str_list(v: &Value, key: &str) -> Vec<String> {
    v.get(key)
        .and_then(Value::as_array)
        .map(|a| a.iter().map(cell_text).collect())
        .unwrap_or_default()
}

/// Parse one `runs` entry; missing `runs` means the `text` shortcut (one plain run).
fn parse_runs(block: &Value) -> Vec<RunSpec> {
    match block.get("runs").and_then(Value::as_array) {
        Some(runs) => runs
            .iter()
            .map(|r| RunSpec {
                text: r.get("text").and_then(Value::as_str).unwrap_or("").to_string(),
                bold: r.get("bold").and_then(Value::as_bool).unwrap_or(false),
                italic: r.get("italic").and_then(Value::as_bool).unwrap_or(false),
                underline: r.get("underline").and_then(Value::as_bool).unwrap_or(false),
            })
            .collect(),
        None => vec![RunSpec {
            text: block.get("text").and_then(Value::as_str).unwrap_or("").to_string(),
            bold: false,
            italic: false,
            underline: false,
        }],
    }
}

/// Parse the JSON spec object `main` loads from the spec file.
pub fn parse_spec(spec: &Value) -> Result<DocxSpec, DocxError> {
    let mut out = DocxSpec::default();
    if let Some(page) = spec.get("page") {
        let m = page.get("margins_mm");
        let side = |name: &str| m.and_then(|v| v.get(name)).and_then(Value::as_f64);
        out.page = Some(PageSpec {
            width_mm: opt_f64(page, "width_mm"),
            height_mm: opt_f64(page, "height_mm"),
            margin_top_mm: side("top"),
            margin_bottom_mm: side("bottom"),
            margin_left_mm: side("left"),
            margin_right_mm: side("right"),
        });
    }
    out.header = opt_str(spec, "header").map(str::to_string);
    out.footer = opt_str(spec, "footer").map(str::to_string);
    if let Some(styles) = spec.get("styles").and_then(Value::as_array) {
        for s in styles {
            let name = s
                .get("name")
                .and_then(Value::as_str)
                .ok_or_else(|| DocxError("spec.styles[]: missing \"name\"".to_string()))?;
            if let Some(color) = opt_str(s, "color") {
                let ok = color.len() == 6 && color.bytes().all(|b| b.is_ascii_hexdigit());
                if !ok {
                    return Err(DocxError(format!("invalid color: {color}")));
                }
            }
            out.styles.push(StyleSpec {
                name: name.to_string(),
                base: opt_str(s, "base").map(str::to_string),
                font: opt_str(s, "font").map(str::to_string),
                size_pt: opt_f64(s, "size_pt"),
                bold: opt_bool(s, "bold"),
                italic: opt_bool(s, "italic"),
                color: opt_str(s, "color").map(str::to_string),
            });
        }
    }
    if let Some(blocks) = spec.get("blocks").and_then(Value::as_array) {
        for (i, b) in blocks.iter().enumerate() {
            let btype = b.get("type").and_then(Value::as_str).ok_or_else(|| {
                DocxError(format!("spec.blocks[{i}]: missing \"type\""))
            })?;
            out.blocks.push(match btype {
                "heading" => Block::Heading {
                    text: b.get("text").and_then(Value::as_str).unwrap_or("").to_string(),
                    level: b.get("level").and_then(Value::as_u64).unwrap_or(1) as u32,
                },
                "paragraph" => Block::Paragraph {
                    style: opt_str(b, "style").map(str::to_string),
                    runs: parse_runs(b),
                },
                "bullet_list" => Block::BulletList { items: str_list(b, "items") },
                "numbered_list" => Block::NumberedList { items: str_list(b, "items") },
                "table" => {
                    let rows: Vec<Vec<String>> = b
                        .get("rows")
                        .and_then(Value::as_array)
                        .map(|rs| {
                            rs.iter()
                                .map(|r| {
                                    r.as_array()
                                        .map(|cells| {
                                            cells.iter().map(cell_text).collect()
                                        })
                                        .unwrap_or_default()
                                })
                                .collect()
                        })
                        .unwrap_or_default();
                    Block::Table {
                        header: str_list(b, "header"),
                        rows,
                        style: opt_str(b, "style").map(str::to_string),
                        header_bold: b.get("header_bold").and_then(Value::as_bool).unwrap_or(true),
                    }
                }
                "image" => {
                    let path = b.get("path").and_then(Value::as_str).ok_or_else(|| {
                        DocxError(format!("spec.blocks[{i}]: image block missing \"path\""))
                    })?;
                    Block::Image {
                        path: path.to_string(),
                        width_mm: opt_f64(b, "width_mm"),
                    }
                }
                "page_break" => Block::PageBreak,
                "toc" => Block::Toc,
                other => return Err(DocxError(format!("unknown block type: {other}"))),
            });
        }
    }
    out.footer_page_numbers = spec
        .get("footer_page_numbers")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    Ok(out)
}

fn run_xml(run: &RunSpec) -> String {
    let mut s = String::from("<w:r>");
    if run.bold || run.italic || run.underline {
        s.push_str("<w:rPr>");
        if run.bold {
            s.push_str("<w:b/>");
        }
        if run.italic {
            s.push_str("<w:i/>");
        }
        if run.underline {
            s.push_str("<w:u w:val=\"single\"/>");
        }
        s.push_str("</w:rPr>");
    }
    s.push_str(&format!(
        "<w:t xml:space=\"preserve\">{}</w:t></w:r>",
        xml_escape(&run.text)
    ));
    s
}

/// Complex field runs (`_add_field` in docx_edit.py): begin / instr / separate /
/// placeholder result / end. Results render when Word opens the file.
fn field_runs(instr: &str, placeholder: &str) -> String {
    format!(
        "<w:r><w:fldChar w:fldCharType=\"begin\"/></w:r>\
<w:r><w:instrText xml:space=\"preserve\">{}</w:instrText></w:r>\
<w:r><w:fldChar w:fldCharType=\"separate\"/></w:r>\
<w:r><w:t xml:space=\"preserve\">{}</w:t></w:r>\
<w:r><w:fldChar w:fldCharType=\"end\"/></w:r>",
        xml_escape(instr),
        xml_escape(placeholder)
    )
}

fn para_xml(style: Option<&str>, num_id: Option<u32>, body: &str) -> String {
    let mut s = String::from("<w:p>");
    if style.is_some() || num_id.is_some() {
        s.push_str("<w:pPr>");
        if let Some(st) = style {
            s.push_str(&format!("<w:pStyle w:val=\"{}\"/>", xml_escape(st)));
        }
        if let Some(n) = num_id {
            s.push_str(&format!("<w:numPr><w:numId w:val=\"{n}\"/></w:numPr>"));
        }
        s.push_str("</w:pPr>");
    }
    s.push_str(body);
    s.push_str("</w:p>");
    s
}

fn png_dims(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() >= 24
        && bytes[0..8] == *b"\x89PNG\r\n\x1a\n"
        && bytes[12..16] == *b"IHDR"
    {
        let w = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
        let h = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
        if w > 0 && h > 0 {
            return Some((w, h));
        }
    }
    None
}

fn jpeg_dims(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() < 4 || bytes[0] != 0xFF || bytes[1] != 0xD8 {
        return None;
    }
    let mut i = 2;
    while i + 4 <= bytes.len() {
        if bytes[i] != 0xFF {
            i += 1;
            continue;
        }
        let m = bytes[i + 1];
        if m == 0xD8 || m == 0xD9 || m == 0x01 || (0xD0..=0xD7).contains(&m) {
            i += 2;
            continue;
        }
        let len = u16::from_be_bytes([bytes[i + 2], bytes[i + 3]]) as usize;
        if len < 2 || i + 2 + len > bytes.len() {
            break;
        }
        if matches!(
            m,
            0xC0 | 0xC1 | 0xC2 | 0xC3 | 0xC5 | 0xC6 | 0xC7 | 0xC9 | 0xCA | 0xCB | 0xCD | 0xCE | 0xCF
        ) && len >= 7
        {
            let h = u16::from_be_bytes([bytes[i + 5], bytes[i + 6]]) as u32;
            let w = u16::from_be_bytes([bytes[i + 7], bytes[i + 8]]) as u32;
            if w > 0 && h > 0 {
                return Some((w, h));
            }
        }
        i += 2 + len;
    }
    None
}

struct ImageAsset {
    part: String,
    bytes: Vec<u8>,
    content_type: &'static str,
    cx: i64,
    cy: i64,
}

fn image_content_type(ext: &str) -> &'static str {
    match ext {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "bmp" => "image/bmp",
        "tif" | "tiff" => "image/tiff",
        _ => "image/png",
    }
}

fn load_image(path: &str, width_mm: Option<f64>, index: usize) -> Result<ImageAsset, DocxError> {
    let bytes =
        std::fs::read(path).map_err(|e| DocxError(format!("cannot read image {path}: {e}")))?;
    let ext = Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_else(|| "png".to_string());
    let dims = png_dims(&bytes).or_else(|| jpeg_dims(&bytes));
    let (cx, cy) = match (width_mm, dims) {
        (Some(mm), Some((w, h))) => {
            let cx = mm_to_emu(mm);
            (cx, cx * h as i64 / w as i64)
        }
        (Some(mm), None) => {
            let cx = mm_to_emu(mm);
            (cx, cx)
        }
        (None, Some((w, h))) => (w as i64 * 9525, h as i64 * 9525),
        (None, None) => (914400, 914400),
    };
    Ok(ImageAsset {
        part: format!("word/media/image{index}.{ext}"),
        bytes,
        content_type: image_content_type(&ext),
        cx,
        cy,
    })
}

fn image_paragraph(asset_index: usize, rid: u32, cx: i64, cy: i64) -> String {
    let id = asset_index + 1;
    format!(
        "<w:p><w:r><w:drawing><wp:inline distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\">\
<wp:extent cx=\"{cx}\" cy=\"{cy}\"/><wp:docPr id=\"{id}\" name=\"Picture {id}\"/>\
<wp:cNvGraphicFramePr><a:graphicFrameLocks xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" noChangeAspect=\"1\"/></wp:cNvGraphicFramePr>\
<a:graphic xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\"><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/picture\">\
<pic:pic xmlns:pic=\"http://schemas.openxmlformats.org/drawingml/2006/picture\">\
<pic:nvPicPr><pic:cNvPr id=\"{id}\" name=\"Picture {id}\"/><pic:cNvPicPr/></pic:nvPicPr>\
<pic:blipFill><a:blip r:embed=\"rId{rid}\"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill>\
<pic:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"{cx}\" cy=\"{cy}\"/></a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></pic:spPr>\
</pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>"
    )
}

fn table_xml(
    header: &[String],
    rows: &[Vec<String>],
    style: &str,
    header_bold: bool,
    ncols: usize,
) -> String {
    let mut s = String::from("<w:tbl><w:tblPr>");
    s.push_str(&format!("<w:tblStyle w:val=\"{}\"/>", xml_escape(style)));
    s.push_str("<w:tblW w:w=\"0\" w:type=\"auto\"/></w:tblPr><w:tblGrid>");
    for _ in 0..ncols {
        s.push_str("<w:gridCol w:w=\"2880\"/>");
    }
    s.push_str("</w:tblGrid>");
    let mut row_xml = |cells: &[String], bold: bool| {
        s.push_str("<w:tr>");
        for i in 0..ncols {
            let text = cells.get(i).map(String::as_str).unwrap_or("");
            s.push_str("<w:tc><w:tcPr><w:tcW w:w=\"0\" w:type=\"auto\"/></w:tcPr>");
            s.push_str(&run_xml_to_para(&RunSpec {
                text: text.to_string(),
                bold,
                italic: false,
                underline: false,
            }));
            s.push_str("</w:tc>");
        }
        s.push_str("</w:tr>");
    };
    if !header.is_empty() {
        row_xml(header, header_bold);
    }
    for row in rows {
        row_xml(row, false);
    }
    s.push_str("</w:tbl>");
    s
}

fn run_xml_to_para(run: &RunSpec) -> String {
    format!("<w:p>{}</w:p>", run_xml(run))
}

fn header_footer_part(root: &str, text_runs: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
<{root} xmlns:w=\"{NS_W}\" xmlns:r=\"{NS_R}\"><w:p>{text_runs}</w:p></{root}>"
    )
}

/// Build the `.docx` bytes for a parsed spec (reads image files from disk).
pub fn build_docx(spec: &DocxSpec) -> Result<Vec<u8>, DocxError> {
    for style in &spec.styles {
        if let Some(base) = &style.base {
            let known = BUILTIN_STYLES.iter().any(|(n, _, _)| n == base)
                || spec.styles.iter().any(|s| &s.name == base);
            if !known {
                return Err(DocxError(format!("unknown base style: {base}")));
            }
        }
    }

    let mut images: Vec<ImageAsset> = Vec::new();
    let mut body = String::new();
    // rId1 styles, rId2 numbering, rId3 header, rId4 footer; images from rId5.
    let mut next_rid: u32 = 5;
    let mut image_rids: Vec<u32> = Vec::new();
    for block in &spec.blocks {
        match block {
            Block::Heading { text, level } => {
                let style = format!("Heading{level}");
                body.push_str(&para_xml(
                    Some(&style),
                    None,
                    &run_xml(&RunSpec {
                        text: text.clone(),
                        bold: false,
                        italic: false,
                        underline: false,
                    }),
                ));
            }
            Block::Paragraph { style, runs } => {
                let style_id_opt = style.as_ref().map(|n| style_id(n));
                let mut inner = String::new();
                for r in runs {
                    inner.push_str(&run_xml(r));
                }
                body.push_str(&para_xml(style_id_opt.as_deref(), None, &inner));
            }
            Block::BulletList { items } => {
                for item in items {
                    body.push_str(&para_xml(
                        Some("ListBullet"),
                        Some(1),
                        &run_xml(&RunSpec {
                            text: item.clone(),
                            bold: false,
                            italic: false,
                            underline: false,
                        }),
                    ));
                }
            }
            Block::NumberedList { items } => {
                for item in items {
                    body.push_str(&para_xml(
                        Some("ListNumber"),
                        Some(2),
                        &run_xml(&RunSpec {
                            text: item.clone(),
                            bold: false,
                            italic: false,
                            underline: false,
                        }),
                    ));
                }
            }
            Block::Table { header, rows, style, header_bold } => {
                let style_name = style.as_deref().unwrap_or("Table Grid");
                let ncols = header.len().max(rows.first().map(Vec::len).unwrap_or(0)).max(1);
                body.push_str(&table_xml(header, rows, &style_id(style_name), *header_bold, ncols));
            }
            Block::Image { path, width_mm } => {
                let asset = load_image(path, *width_mm, images.len() + 1)?;
                let rid = next_rid;
                next_rid += 1;
                let para = image_paragraph(images.len(), rid, asset.cx, asset.cy);
                images.push(asset);
                image_rids.push(rid);
                body.push_str(&para);
            }
            Block::PageBreak => {
                body.push_str("<w:p><w:r><w:br w:type=\"page\"/></w:r></w:p>");
            }
            Block::Toc => {
                body.push_str(&para_xml(None, None, &field_runs(TOC_INSTR, TOC_PLACEHOLDER)));
            }
        }
    }

    let (page_w, page_h) = match &spec.page {
        Some(p) => (
            p.width_mm.map(mm_to_twips).unwrap_or(DEFAULT_PAGE_W_TWIPS),
            p.height_mm.map(mm_to_twips).unwrap_or(DEFAULT_PAGE_H_TWIPS),
        ),
        None => (DEFAULT_PAGE_W_TWIPS, DEFAULT_PAGE_H_TWIPS),
    };
    let margins = match &spec.page {
        Some(p) => (
            p.margin_top_mm.map(mm_to_twips).unwrap_or(DEFAULT_MARGIN_TWIPS),
            p.margin_right_mm.map(mm_to_twips).unwrap_or(DEFAULT_MARGIN_TWIPS),
            p.margin_bottom_mm.map(mm_to_twips).unwrap_or(DEFAULT_MARGIN_TWIPS),
            p.margin_left_mm.map(mm_to_twips).unwrap_or(DEFAULT_MARGIN_TWIPS),
        ),
        None => (
            DEFAULT_MARGIN_TWIPS,
            DEFAULT_MARGIN_TWIPS,
            DEFAULT_MARGIN_TWIPS,
            DEFAULT_MARGIN_TWIPS,
        ),
    };
    body.push_str(&format!(
        "<w:sectPr><w:pgSz w:w=\"{page_w}\" w:h=\"{page_h}\"/>\
<w:pgMar w:top=\"{}\" w:right=\"{}\" w:bottom=\"{}\" w:left=\"{}\" w:header=\"720\" w:footer=\"720\" w:gutter=\"0\"/>\
<w:headerReference w:type=\"default\" r:id=\"rId3\"/>\
<w:footerReference w:type=\"default\" r:id=\"rId4\"/></w:sectPr>",
        margins.0, margins.1, margins.2, margins.3
    ));
    let document = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
<w:document xmlns:w=\"{NS_W}\" xmlns:r=\"{NS_R}\" \
xmlns:wp=\"http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing\">\
<w:body>{body}</w:body></w:document>"
    );

    let mut styles = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
<w:styles xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">",
    );
    for (name, id, kind) in BUILTIN_STYLES {
        styles.push_str(&format!(
            "<w:style w:type=\"{kind}\" w:styleId=\"{id}\"><w:name w:val=\"{name}\"/></w:style>"
        ));
    }
    for style in &spec.styles {
        let id = style_id(&style.name);
        styles.push_str(&format!(
            "<w:style w:type=\"paragraph\" w:styleId=\"{}\"><w:name w:val=\"{}\"/>",
            xml_escape(&id),
            xml_escape(&style.name)
        ));
        if let Some(base) = &style.base {
            styles.push_str(&format!("<w:basedOn w:val=\"{}\"/>", xml_escape(&style_id(base))));
        }
        styles.push_str("<w:rPr>");
        if let Some(font) = &style.font {
            styles.push_str(&format!(
                "<w:rFonts w:ascii=\"{}\" w:hAnsi=\"{}\"/>",
                xml_escape(font),
                xml_escape(font)
            ));
        }
        if let Some(pt) = style.size_pt {
            let half = (pt * 2.0).round() as i64;
            styles.push_str(&format!("<w:sz w:val=\"{half}\"/><w:szCs w:val=\"{half}\"/>"));
        }
        if style.bold == Some(true) {
            styles.push_str("<w:b/>");
        }
        if style.italic == Some(true) {
            styles.push_str("<w:i/>");
        }
        if let Some(color) = &style.color {
            styles.push_str(&format!("<w:color w:val=\"{}\"/>", xml_escape(color)));
        }
        styles.push_str("</w:rPr></w:style>");
    }
    styles.push_str("</w:styles>");

    let numbering = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
<w:numbering xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">\
<w:abstractNum w:abstractNumId=\"0\"><w:lvl w:ilvl=\"0\"><w:start w:val=\"1\"/>\
<w:numFmt w:val=\"bullet\"/><w:lvlText w:val=\"\u{2022}\"/><w:lvlJc w:val=\"left\"/>\
<w:pPr><w:ind w:left=\"720\" w:hanging=\"360\"/></w:pPr></w:lvl></w:abstractNum>\
<w:abstractNum w:abstractNumId=\"1\"><w:lvl w:ilvl=\"0\"><w:start w:val=\"1\"/>\
<w:numFmt w:val=\"decimal\"/><w:lvlText w:val=\"%1.\"/><w:lvlJc w:val=\"left\"/>\
<w:pPr><w:ind w:left=\"720\" w:hanging=\"360\"/></w:pPr></w:lvl></w:abstractNum>\
<w:num w:numId=\"1\"><w:abstractNumId w:val=\"0\"/></w:num>\
<w:num w:numId=\"2\"><w:abstractNumId w:val=\"1\"/></w:num></w:numbering>"
        .to_string();

    let header_runs = match &spec.header {
        Some(h) => run_xml(&RunSpec {
            text: h.clone(),
            bold: false,
            italic: false,
            underline: false,
        }),
        None => String::new(),
    };
    let mut footer_runs = match &spec.footer {
        Some(f) => run_xml(&RunSpec {
            text: f.clone(),
            bold: false,
            italic: false,
            underline: false,
        }),
        None => String::new(),
    };
    if spec.footer_page_numbers {
        footer_runs.push_str(&run_xml(&RunSpec {
            text: "Page ".to_string(),
            bold: false,
            italic: false,
            underline: false,
        }));
        footer_runs.push_str(&field_runs(" PAGE ", "1"));
        footer_runs.push_str(&run_xml(&RunSpec {
            text: " of ".to_string(),
            bold: false,
            italic: false,
            underline: false,
        }));
        footer_runs.push_str(&field_runs(" NUMPAGES ", "1"));
    }

    let mut content_types = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
<Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
<Default Extension=\"xml\" ContentType=\"application/xml\"/>\
<Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/>\
<Override PartName=\"/word/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml\"/>\
<Override PartName=\"/word/numbering.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.numbering+xml\"/>\
<Override PartName=\"/word/header1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.header+xml\"/>\
<Override PartName=\"/word/footer1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.footer+xml\"/>",
    );
    for asset in &images {
        content_types.push_str(&format!(
            "<Override PartName=\"/{}\" ContentType=\"{}\"/>",
            asset.part, asset.content_type
        ));
    }
    content_types.push_str("</Types>");

    let mut rels =
        String::from("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
<Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles\" Target=\"styles.xml\"/>\
<Relationship Id=\"rId2\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/numbering\" Target=\"numbering.xml\"/>\
<Relationship Id=\"rId3\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/header\" Target=\"header1.xml\"/>\
<Relationship Id=\"rId4\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/footer\" Target=\"footer1.xml\"/>");
    for (asset, rid) in images.iter().zip(image_rids.iter()) {
        let target = asset.part.trim_start_matches("word/");
        rels.push_str(&format!(
            "<Relationship Id=\"rId{rid}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/image\" Target=\"{target}\"/>"
        ));
    }
    rels.push_str("</Relationships>");

    let package_rels = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
<Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"word/document.xml\"/>\
</Relationships>"
        .to_string();

    let mut buf = std::io::Cursor::new(Vec::new());
    {
        let mut zip = zip::ZipWriter::new(&mut buf);
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        let mut part = |name: &str, data: &[u8]| -> Result<(), DocxError> {
            zip.start_file(name, opts)
                .map_err(|e| DocxError(format!("cannot write {name}: {e}")))?;
            zip.write_all(data)
                .map_err(|e| DocxError(format!("cannot write {name}: {e}")))?;
            Ok(())
        };
        part("[Content_Types].xml", content_types.as_bytes())?;
        part("_rels/.rels", package_rels.as_bytes())?;
        part("word/document.xml", document.as_bytes())?;
        part("word/styles.xml", styles.as_bytes())?;
        part("word/numbering.xml", numbering.as_bytes())?;
        part("word/header1.xml", header_footer_part("w:hdr", &header_runs).as_bytes())?;
        part("word/footer1.xml", header_footer_part("w:ftr", &footer_runs).as_bytes())?;
        part("word/_rels/document.xml.rels", rels.as_bytes())?;
        for asset in &images {
            part(&asset.part, &asset.bytes)?;
        }
        zip.finish()
            .map_err(|e| DocxError(format!("cannot finish .docx: {e}")))?;
    }
    Ok(buf.into_inner())
}

/// Read a JSON spec file, build the document, and write it to `output`.
///
/// Mirrors `main`: UTF-8 spec read, page/styles/header/footer/blocks/field
/// footer application, then save. Returns the values `main` prints.
pub fn create_docx(spec_path: &Path, output: &Path) -> Result<CreateSummary, DocxError> {
    let raw = std::fs::read_to_string(spec_path)
        .map_err(|e| DocxError(format!("cannot read spec {}: {e}", spec_path.display())))?;
    let value: Value = serde_json::from_str(&raw)
        .map_err(|e| DocxError(format!("invalid spec JSON: {e}")))?;
    let spec = parse_spec(&value)?;
    let bytes = build_docx(&spec)?;
    if let Some(parent) = output.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)
                .map_err(|e| DocxError(format!("cannot create {}: {e}", parent.display())))?;
        }
    }
    std::fs::write(output, &bytes)
        .map_err(|e| DocxError(format!("cannot write {}: {e}", output.display())))?;
    Ok(CreateSummary {
        output: output.to_string_lossy().into_owned(),
        blocks: spec.blocks.len(),
    })
}
