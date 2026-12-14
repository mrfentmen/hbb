//! Read a `.docx`: text, structure outline, styles, images, revision detection.
//!
//! PARITY: `skills/productivity/microsoft-office/scripts/docx_read.py`
//! @ `a6d60ed` (174 LOC).
//!
//! Upstream behavior (module docstring + `test_docx_skill.py`):
//! - `--text` returns `{"body", "tables", "headers", "footers"}`. Body text
//!   is the accepted/as-is text: `w:t` joined (deleted `w:delText` excluded,
//!   inserted `w:t` inside `w:ins` included). Tables are top-level only;
//!   a cell flattens its paragraphs and nested tables in document order,
//!   skipping empties, joined by `"\n"`. Headers/footers collect every
//!   header/footer variant, deduped by shared part.
//! - `--structure` returns `{outline, paragraph_count, table_count, tables,
//!   section_count}`. Outline holds top-level `Heading*` paragraphs with
//!   `level` from the trailing number (`"Heading"` alone is level 1).
//! - `--styles` returns `{"styles": [...]}` sorted, from body paragraph
//!   styles, body run styles, table styles, and direct cell-paragraph styles.
//! - `--images DIR` extracts `word/media/*` entries to `DIR`, returning
//!   `{"images": [...]}`.
//! - `--revisions` scans raw `word/*.xml` parts for `<w:ins `, `<w:del `,
//!   `<w:rPrChange` plus `word/comments*` presence.
//!
//! PORT SEAMS (documented divergences):
//! - `python-docx` is not a dependency. The zip is read with `zip` and XML
//!   parsed with `roxmltree` (already crate dependencies).
//! - Header/footer variants are enumerated as `word/header*.xml` plus
//!   `word/footer*.xml` present in the zip (the on-disk shape of
//!   python-docx section parts). Shared parts appear once, matching the
//!   upstream `seen` dedupe.
//! - `section_count` counts `w:sectPr` elements (minimum 1), matching the
//!   python-docx section list for normally-saved files.
//! - Table `cols` is the max cell count across rows (python-docx grid
//!   width matches this for normally-saved tables).
//! - Header/footer table entries use a Python-`json.dumps` compatible
//!   rendering (`", "` separators, UTF-8 unescaped) so the embedded JSON
//!   strings match upstream byte-for-byte for string tables.

use std::collections::{BTreeSet, HashMap};
use std::fs::File;
use std::io::{BufReader, Read, Write};
use std::path::Path;

/// WordprocessingML main namespace.
pub const W_NS: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";

/// Failure to read or parse the `.docx`.
#[derive(Debug)]
pub struct DocxReadError(pub String);

impl std::fmt::Display for DocxReadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl std::error::Error for DocxReadError {}

fn is_elem(n: roxmltree::Node, ns: &str, name: &str) -> bool {
    n.is_element() && n.tag_name().namespace() == Some(ns) && n.tag_name().name() == name
}

/// Concatenated descendant `w:t` text. Excludes `w:delText`, includes
/// `w:t` inside `w:ins`: the accepted/as-is text.
pub fn paragraph_text(p: roxmltree::Node) -> String {
    let mut out = String::new();
    for t in p.descendants().filter(|n| is_elem(*n, W_NS, "t")) {
        if let Some(s) = t.text() {
            out.push_str(s);
        }
    }
    out
}

fn p_style_id(p: roxmltree::Node) -> Option<String> {
    for child in p.children().filter(|n| n.is_element()) {
        if !is_elem(child, W_NS, "pPr") {
            continue;
        }
        for inner in child.children().filter(|n| n.is_element()) {
            if is_elem(inner, W_NS, "pStyle") {
                if let Some(v) = inner.attribute((W_NS, "val")) {
                    return Some(v.to_string());
                }
            }
        }
    }
    None
}

fn r_style_id(r: roxmltree::Node) -> Option<String> {
    for child in r.children().filter(|n| n.is_element()) {
        if !is_elem(child, W_NS, "rPr") {
            continue;
        }
        for inner in child.children().filter(|n| n.is_element()) {
            if is_elem(inner, W_NS, "rStyle") {
                if let Some(v) = inner.attribute((W_NS, "val")) {
                    return Some(v.to_string());
                }
            }
        }
    }
    None
}

fn tbl_style_id(tbl: roxmltree::Node) -> Option<String> {
    for child in tbl.children().filter(|n| n.is_element()) {
        if !is_elem(child, W_NS, "tblPr") {
            continue;
        }
        for inner in child.children().filter(|n| n.is_element()) {
            if is_elem(inner, W_NS, "tblStyle") {
                if let Some(v) = inner.attribute((W_NS, "val")) {
                    return Some(v.to_string());
                }
            }
        }
    }
    None
}

/// Flatten one `w:tc`: paragraphs and nested tables in document order,
/// skipping empties, joined by `"\n"`.
pub fn cell_text(tc: roxmltree::Node) -> String {
    let mut parts: Vec<String> = Vec::new();
    for child in tc.children().filter(|n| n.is_element()) {
        if is_elem(child, W_NS, "p") {
            let t = paragraph_text(child);
            if !t.is_empty() {
                parts.push(t);
            }
        } else if is_elem(child, W_NS, "tbl") {
            for row in table_to_rows(child) {
                for text in row {
                    if !text.is_empty() {
                        parts.push(text);
                    }
                }
            }
        }
    }
    parts.join("\n")
}

/// Rows of one `w:tbl` as cell texts.
pub fn table_to_rows(tbl: roxmltree::Node) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    for tr in tbl.children().filter(|n| is_elem(*n, W_NS, "tr")) {
        let mut row = Vec::new();
        for tc in tr.children().filter(|n| is_elem(*n, W_NS, "tc")) {
            row.push(cell_text(tc));
        }
        rows.push(row);
    }
    rows
}

/// Python `json.dumps(rows, ensure_ascii=False)` rendering for string
/// tables: `", "` separators, UTF-8 preserved.
pub fn table_to_json_string(rows: &[Vec<String>]) -> String {
    let mut out = String::from("[");
    for (i, row) in rows.iter().enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        out.push('[');
        for (j, cell) in row.iter().enumerate() {
            if j > 0 {
                out.push_str(", ");
            }
            out.push_str(&serde_json::to_string(cell).unwrap_or_else(|_| "\"\"".to_string()));
        }
        out.push(']');
    }
    out.push(']');
    out
}

fn styles_id_to_name(styles_xml: Option<&str>) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let Some(text) = styles_xml else {
        return map;
    };
    let Ok(doc) = roxmltree::Document::parse(text) else {
        return map;
    };
    for s in doc.descendants().filter(|n| is_elem(*n, W_NS, "style")) {
        let Some(id) = s.attribute((W_NS, "styleId")) else {
            continue;
        };
        let mut name: Option<String> = None;
        for child in s.children().filter(|n| n.is_element()) {
            if is_elem(child, W_NS, "name") {
                if let Some(v) = child.attribute((W_NS, "val")) {
                    name = Some(v.to_string());
                    break;
                }
            }
        }
        map.insert(id.to_string(), name.unwrap_or_else(|| id.to_string()));
    }
    map
}

fn style_name(map: &HashMap<String, String>, id: &str) -> String {
    map.get(id).cloned().unwrap_or_else(|| id.to_string())
}

fn read_part_string(
    zf: &mut zip::ZipArchive<BufReader<File>>,
    name: &str,
) -> Result<String, DocxReadError> {
    let mut entry = zf
        .by_name(name)
        .map_err(|e| DocxReadError(format!("Not a valid DOCX: {e}")))?;
    let mut bytes = Vec::new();
    entry
        .read_to_end(&mut bytes)
        .map_err(|e| DocxReadError(format!("Not a valid DOCX: {e}")))?;
    String::from_utf8(bytes).map_err(|e| DocxReadError(format!("Not a valid DOCX: {e}")))
}

fn open_zip(path: &Path) -> Result<zip::ZipArchive<BufReader<File>>, DocxReadError> {
    let file = File::open(path).map_err(|e| DocxReadError(e.to_string()))?;
    zip::ZipArchive::new(BufReader::new(file))
        .map_err(|e| DocxReadError(format!("Not a valid DOCX: {e}")))
}

/// `--text` output.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextOutput {
    pub body: Vec<String>,
    pub tables: Vec<Vec<Vec<String>>>,
    pub headers: Vec<String>,
    pub footers: Vec<String>,
}

impl TextOutput {
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "body": self.body,
            "tables": self.tables,
            "headers": self.headers,
            "footers": self.footers,
        })
    }
}

fn header_footer_texts(
    xml: &str,
) -> Result<(Vec<String>, Vec<String>), DocxReadError> {
    let doc = roxmltree::Document::parse(xml)
        .map_err(|e| DocxReadError(format!("Not a valid DOCX: {e}")))?;
    let root = doc
        .root()
        .children()
        .find(|n| n.is_element())
        .ok_or_else(|| DocxReadError("Not a valid DOCX: empty part".to_string()))?;
    let mut paras = Vec::new();
    let mut tables = Vec::new();
    for child in root.children().filter(|n| n.is_element()) {
        if is_elem(child, W_NS, "p") {
            paras.push(paragraph_text(child));
        } else if is_elem(child, W_NS, "tbl") {
            tables.push(table_to_json_string(&table_to_rows(child)));
        }
    }
    Ok((paras, tables))
}

/// Extract body text, top-level tables, headers, and footers.
pub fn extract_text(path: &Path) -> Result<TextOutput, DocxReadError> {
    let mut zf = open_zip(path)?;
    let names: Vec<String> = zf.file_names().map(str::to_string).collect();
    if !names.iter().any(|n| n == "word/document.xml") {
        return Err(DocxReadError("Not a valid DOCX: missing word/document.xml".to_string()));
    }
    let doc_xml = read_part_string(&mut zf, "word/document.xml")?;
    let doc = roxmltree::Document::parse(&doc_xml)
        .map_err(|e| DocxReadError(format!("Not a valid DOCX: {e}")))?;
    let body = doc
        .descendants()
        .find(|n| is_elem(*n, W_NS, "body"))
        .ok_or_else(|| DocxReadError("Not a valid DOCX: missing w:body".to_string()))?;
    let mut out_body = Vec::new();
    let mut out_tables = Vec::new();
    for child in body.children().filter(|n| n.is_element()) {
        if is_elem(child, W_NS, "p") {
            out_body.push(paragraph_text(child));
        } else if is_elem(child, W_NS, "tbl") {
            out_tables.push(table_to_rows(child));
        }
    }
    let mut header_names: Vec<String> = names
        .iter()
        .filter(|n| n.starts_with("word/header") && n.ends_with(".xml"))
        .cloned()
        .collect();
    header_names.sort();
    let mut footer_names: Vec<String> = names
        .iter()
        .filter(|n| n.starts_with("word/footer") && n.ends_with(".xml"))
        .cloned()
        .collect();
    footer_names.sort();
    let mut headers = Vec::new();
    for name in &header_names {
        let xml = read_part_string(&mut zf, name.as_str())?;
        let (paras, tables) = header_footer_texts(&xml)?;
        headers.extend(paras);
        headers.extend(tables);
    }
    let mut footers = Vec::new();
    for name in &footer_names {
        let xml = read_part_string(&mut zf, name.as_str())?;
        let (paras, tables) = header_footer_texts(&xml)?;
        footers.extend(paras);
        footers.extend(tables);
    }
    Ok(TextOutput {
        body: out_body,
        tables: out_tables,
        headers,
        footers,
    })
}

/// One heading entry in the structure outline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutlineEntry {
    pub index: usize,
    pub level: u32,
    pub text: String,
}

impl OutlineEntry {
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "index": self.index,
            "level": self.level,
            "text": self.text,
        })
    }
}

/// One table's dimensions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TableInfo {
    pub rows: usize,
    pub cols: usize,
}

impl TableInfo {
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "rows": self.rows,
            "cols": self.cols,
        })
    }
}

/// `--structure` output.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StructureOutput {
    pub outline: Vec<OutlineEntry>,
    pub paragraph_count: usize,
    pub table_count: usize,
    pub tables: Vec<TableInfo>,
    pub section_count: usize,
}

impl StructureOutput {
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "outline": self.outline.iter().map(OutlineEntry::to_json).collect::<Vec<_>>(),
            "paragraph_count": self.paragraph_count,
            "table_count": self.table_count,
            "tables": self.tables.iter().map(TableInfo::to_json).collect::<Vec<_>>(),
            "section_count": self.section_count,
        })
    }
}

fn heading_level(style_name: &str) -> Option<u32> {
    if !style_name.starts_with("Heading") {
        return None;
    }
    match style_name.split_whitespace().last() {
        Some(last) => Some(last.parse::<u32>().unwrap_or(1)),
        None => Some(1),
    }
}

/// Extract the heading outline plus document counts.
pub fn extract_structure(path: &Path) -> Result<StructureOutput, DocxReadError> {
    let mut zf = open_zip(path)?;
    if zf.file_names().all(|n| n != "word/document.xml") {
        return Err(DocxReadError("Not a valid DOCX: missing word/document.xml".to_string()));
    }
    let doc_xml = read_part_string(&mut zf, "word/document.xml")?;
    let styles_xml = match zf.by_name("word/styles.xml") {
        Ok(mut e) => {
            let mut bytes = Vec::new();
            e.read_to_end(&mut bytes)
                .map_err(|e| DocxReadError(format!("Not a valid DOCX: {e}")))?;
            String::from_utf8(bytes).ok()
        }
        Err(_) => None,
    };
    let map = styles_id_to_name(styles_xml.as_deref());
    let doc = roxmltree::Document::parse(&doc_xml)
        .map_err(|e| DocxReadError(format!("Not a valid DOCX: {e}")))?;
    let body = doc
        .descendants()
        .find(|n| is_elem(*n, W_NS, "body"))
        .ok_or_else(|| DocxReadError("Not a valid DOCX: missing w:body".to_string()))?;
    let mut paras: Vec<roxmltree::Node> = Vec::new();
    let mut tbls: Vec<roxmltree::Node> = Vec::new();
    for child in body.children().filter(|n| n.is_element()) {
        if is_elem(child, W_NS, "p") {
            paras.push(child);
        } else if is_elem(child, W_NS, "tbl") {
            tbls.push(child);
        }
    }
    let mut outline = Vec::new();
    for (i, p) in paras.iter().enumerate() {
        let name = p_style_id(*p).map(|id| style_name(&map, &id)).unwrap_or_default();
        if let Some(level) = heading_level(&name) {
            outline.push(OutlineEntry {
                index: i,
                level,
                text: paragraph_text(*p),
            });
        }
    }
    let mut infos = Vec::new();
    for tbl in &tbls {
        let mut rows = 0usize;
        let mut cols = 0usize;
        for tr in tbl.children().filter(|n| is_elem(*n, W_NS, "tr")) {
            rows += 1;
            let c = tr.children().filter(|n| is_elem(*n, W_NS, "tc")).count();
            cols = cols.max(c);
        }
        infos.push(TableInfo { rows, cols });
    }
    let sect_count = doc
        .descendants()
        .filter(|n| is_elem(*n, W_NS, "sectPr"))
        .count()
        .max(1);
    Ok(StructureOutput {
        outline,
        paragraph_count: paras.len(),
        table_count: tbls.len(),
        tables: infos,
        section_count: sect_count,
    })
}

/// Sorted style names actually used (body + top-level tables).
pub fn styles_used(path: &Path) -> Result<Vec<String>, DocxReadError> {
    let mut zf = open_zip(path)?;
    if zf.file_names().all(|n| n != "word/document.xml") {
        return Err(DocxReadError("Not a valid DOCX: missing word/document.xml".to_string()));
    }
    let doc_xml = read_part_string(&mut zf, "word/document.xml")?;
    let styles_xml = match zf.by_name("word/styles.xml") {
        Ok(mut e) => {
            let mut bytes = Vec::new();
            e.read_to_end(&mut bytes)
                .map_err(|e| DocxReadError(format!("Not a valid DOCX: {e}")))?;
            String::from_utf8(bytes).ok()
        }
        Err(_) => None,
    };
    let map = styles_id_to_name(styles_xml.as_deref());
    let doc = roxmltree::Document::parse(&doc_xml)
        .map_err(|e| DocxReadError(format!("Not a valid DOCX: {e}")))?;
    let body = doc
        .descendants()
        .find(|n| is_elem(*n, W_NS, "body"))
        .ok_or_else(|| DocxReadError("Not a valid DOCX: missing w:body".to_string()))?;
    let mut used = BTreeSet::new();
    for child in body.children().filter(|n| n.is_element()) {
        if is_elem(child, W_NS, "p") {
            if let Some(id) = p_style_id(child) {
                used.insert(style_name(&map, &id));
            }
            for r in child.descendants().filter(|n| is_elem(*n, W_NS, "r")) {
                if let Some(id) = r_style_id(r) {
                    used.insert(style_name(&map, &id));
                }
            }
        } else if is_elem(child, W_NS, "tbl") {
            if let Some(id) = tbl_style_id(child) {
                used.insert(style_name(&map, &id));
            }
            for tr in child.children().filter(|n| is_elem(*n, W_NS, "tr")) {
                for tc in tr.children().filter(|n| is_elem(*n, W_NS, "tc")) {
                    for p in tc.children().filter(|n| is_elem(*n, W_NS, "p")) {
                        if let Some(id) = p_style_id(p) {
                            used.insert(style_name(&map, &id));
                        }
                    }
                }
            }
        }
    }
    Ok(used.into_iter().collect())
}

/// Extract `word/media/*` entries into `outdir`, returning written paths.
pub fn extract_images(path: &Path, outdir: &Path) -> Result<Vec<String>, DocxReadError> {
    std::fs::create_dir_all(outdir).map_err(|e| DocxReadError(e.to_string()))?;
    let file = File::open(path).map_err(|e| DocxReadError(e.to_string()))?;
    let mut zf = zip::ZipArchive::new(BufReader::new(file))
        .map_err(|e| DocxReadError(format!("Not a valid DOCX: {e}")))?;
    let len = zf.len();
    let mut written = Vec::new();
    for i in 0..len {
        let mut entry = zf
            .by_index(i)
            .map_err(|e| DocxReadError(format!("Not a valid DOCX: {e}")))?;
        let name = entry.name().to_string();
        if !name.starts_with("word/media/") {
            continue;
        }
        let base = name.rsplit('/').next().unwrap_or(&name).to_string();
        let target = outdir.join(&base);
        let mut bytes = Vec::new();
        entry
            .read_to_end(&mut bytes)
            .map_err(|e| DocxReadError(format!("Not a valid DOCX: {e}")))?;
        let mut f = File::create(&target).map_err(|e| DocxReadError(e.to_string()))?;
        f.write_all(&bytes).map_err(|e| DocxReadError(e.to_string()))?;
        written.push(target.to_string_lossy().to_string());
    }
    Ok(written)
}

fn bytes_contain(hay: &[u8], needle: &[u8]) -> bool {
    if needle.is_empty() || hay.len() < needle.len() {
        return false;
    }
    hay.windows(needle.len()).any(|w| w == needle)
}

/// `--revisions` output.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RevisionInfo {
    pub insertions: bool,
    pub deletions: bool,
    pub format_changes: bool,
    pub comments: bool,
    pub has_tracked_changes: bool,
}

impl RevisionInfo {
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "insertions": self.insertions,
            "deletions": self.deletions,
            "format_changes": self.format_changes,
            "comments": self.comments,
            "has_tracked_changes": self.has_tracked_changes,
        })
    }
}

/// Scan raw `word/*.xml` parts for tracked-change markers.
pub fn detect_revisions(path: &Path) -> Result<RevisionInfo, DocxReadError> {
    let file = File::open(path).map_err(|e| DocxReadError(e.to_string()))?;
    let mut zf = zip::ZipArchive::new(BufReader::new(file))
        .map_err(|e| DocxReadError(format!("Not a valid DOCX: {e}")))?;
    let names: Vec<String> = zf.file_names().map(str::to_string).collect();
    let comments = names.iter().any(|n| n.starts_with("word/comments"));
    let mut insertions = false;
    let mut deletions = false;
    let mut format_changes = false;
    for name in &names {
        if !(name.starts_with("word/") && name.ends_with(".xml")) {
            continue;
        }
        let mut entry = zf
            .by_name(name.as_str())
            .map_err(|e| DocxReadError(format!("Not a valid DOCX: {e}")))?;
        let mut data = Vec::new();
        entry
            .read_to_end(&mut data)
            .map_err(|e| DocxReadError(format!("Not a valid DOCX: {e}")))?;
        if bytes_contain(&data, b"<w:ins ") {
            insertions = true;
        }
        if bytes_contain(&data, b"<w:del ") {
            deletions = true;
        }
        if bytes_contain(&data, b"<w:rPrChange") {
            format_changes = true;
        }
    }
    Ok(RevisionInfo {
        insertions,
        deletions,
        format_changes,
        comments,
        has_tracked_changes: insertions || deletions || format_changes,
    })
}
