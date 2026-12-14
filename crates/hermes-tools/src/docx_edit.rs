//! Edit an existing `.docx` in place (or to a new file).
//!
//! PARITY: `skills/productivity/microsoft-office/scripts/docx_edit.py`
//! @ `a6d60ed` (250 LOC) plus the paragraph-iteration and run-preserving
//! replacement semantics from `skills/productivity/microsoft-office/scripts/docx_common.py`
//! (`iter_all_paragraphs`, `replace_in_paragraph`).
//!
//! Upstream subcommands (module docstring):
//! - `replace`: find-and-replace text, preserving run formatting.
//! - `set-cell`: set the text of a table cell.
//! - `insert`: insert a paragraph before a body paragraph index.
//! - `delete`: delete a body paragraph by index.
//! - `style`: apply a paragraph style to a body paragraph by index.
//! - `normalize`: merge adjacent runs with identical formatting.
//! - `toc`: insert a Table of Contents field at a body paragraph index.
//! - `page-numbers`: add "Page X of Y" (PAGE/NUMPAGES fields) to the footer.
//!
//! Field results (TOC entries, page numbers) are computed by Word or
//! LibreOffice when the document is opened, not here; the fields carry
//! placeholder text until then.
//!
//! PORT SEAMS (documented divergences):
//! - `python-docx` is not a dependency. The zip is read with `zip` and
//!   scanned with namespace-aware string surgery (`roxmltree` only for the
//!   `styles.xml` name-to-id map); untouched bytes are preserved and the
//!   zip is rewritten with deflated entries in the original order, like
//!   the `docx_revisions` port. Real `.docx` files always use the `w:`
//!   prefix; the rewriter matches literal `w:p` / `w:r` / `w:t` /
//!   `w:tbl` / `w:tr` / `w:tc` tags. A file rebinding the same namespace
//!   to a different prefix would read but not edit (no such files observed).
//! - `replace` runs one left-to-right non-overlapping pass over each
//!   paragraph's concatenated `w:t` text. Upstream does a within-run pass
//!   then a cross-run `while old in para.text` loop; the totals agree
//!   whenever the replacement does not itself contain the needle (the only
//!   shape the oracle exercises). A replacement containing the needle would
//!   loop upstream; here it terminates after the single pass.
//! - `set-cell` keeps the cell's existing `w:tcPr` (grid, shading, width)
//!   and replaces the remaining content with one paragraph holding the new
//!   text, matching the observable `cell.text` outcome.
//! - Style names resolve through `word/styles.xml` (`w:name` -> `w:styleId`);
//!   an unknown name (or a missing `styles.xml`) errors instead of the
//!   upstream `KeyError`, with the name in the message.
//! - Body-paragraph indices address top-level `w:p` children of `w:body`
//!   (python-docx `Document.paragraphs`), and table indices address
//!   top-level `w:tbl` children (python-docx `Document.tables`).
//! - `page-numbers` edits the first `word/footer*.xml` part (sorted).
//!   When no footer part exists one is created and wired through
//!   `[Content_Types].xml`, `word/_rels/document.xml.rels`, and the
//!   `w:sectPr` footer reference, mirroring what python-docx materializes.

use std::fs::File;
use std::io::{BufReader, Read, Write};
use std::path::Path;

/// WordprocessingML main namespace.
pub const W_NS: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";

/// Upstream `_add_field` TOC instruction (`cmd_toc`).
pub const TOC_INSTR: &str = " TOC \\o \"1-3\" \\h \\z \\u ";
/// Upstream `cmd_toc` placeholder result text.
pub const TOC_PLACEHOLDER: &str =
    "Table of contents - open in Word/LibreOffice and update fields to populate.";
/// Upstream `cmd_page_numbers` field instructions and placeholders.
pub const PAGE_INSTR: &str = " PAGE ";
pub const NUMPAGES_INSTR: &str = " NUMPAGES ";
pub const PAGE_PLACEHOLDER: &str = "1";

/// Failure to read, parse, or rewrite the `.docx`.
#[derive(Debug)]
pub struct DocxEditError(pub String);

impl std::fmt::Display for DocxEditError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl std::error::Error for DocxEditError {}

// ---------------------------------------------------------------------------
// Small XML helpers (quote-aware tag scanning, entity coding)
// ---------------------------------------------------------------------------

fn find_gt(xml: &str, from: usize) -> Option<usize> {
    let bytes = xml.as_bytes();
    let mut in_single = false;
    let mut in_double = false;
    let mut i = from;
    while i < bytes.len() {
        match bytes[i] {
            b'\'' if !in_double => in_single = !in_single,
            b'"' if !in_single => in_double = !in_double,
            b'>' if !in_single && !in_double => return Some(i),
            _ => {}
        }
        i += 1;
    }
    None
}

fn tag_name_of(content: &str, is_close: bool) -> &str {
    let mut s = content;
    if is_close {
        s = s[1..].trim_start();
    }
    let mut end = s.len();
    for (i, c) in s.char_indices() {
        if c.is_whitespace() || c == '/' || c == '>' {
            end = i;
            break;
        }
    }
    &s[..end]
}

fn parse_tag(xml: &str, lt: usize) -> Option<(usize, String, bool, bool)> {
    let gt = find_gt(xml, lt + 1)?;
    let content = &xml[lt + 1..gt];
    let trimmed = content.trim();
    if trimmed.is_empty() {
        return None;
    }
    let is_close = trimmed.starts_with('/');
    let is_self = trimmed.ends_with('/');
    let name = tag_name_of(trimmed, is_close).to_string();
    Some((gt, name, is_close, is_self))
}

/// Byte index of the next `<tag` open tag at or after `from` (exact tag
/// name; `<w:pPr` does not match `w:p`). Returns `None` when absent.
fn find_open(xml: &str, from: usize, tag: &str) -> Option<usize> {
    let needle = format!("<{tag}");
    let mut pos = from;
    while let Some(rel) = xml[pos..].find(needle.as_str()) {
        let lt = pos + rel;
        let after = lt + needle.len();
        let ok = xml[after..]
            .chars()
            .next()
            .is_some_and(|c| c.is_whitespace() || c == '>' || c == '/');
        if ok {
            return Some(lt);
        }
        pos = lt + 1;
        if pos >= xml.len() {
            break;
        }
    }
    None
}

/// Byte index of the next exact `</tag>` at or after `from`.
fn find_close(xml: &str, from: usize, tag: &str) -> Option<usize> {
    let needle = format!("</{tag}>");
    xml[from..].find(needle.as_str()).map(|p| from + p)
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

fn xml_unescape(s: &str) -> String {
    s.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

/// Complex field runs (`_add_field` in `docx_edit.py`): begin / instr /
/// separate / placeholder result / end. Results render when Word opens the file.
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

fn text_run(text: &str) -> String {
    format!(
        "<w:r><w:t xml:space=\"preserve\">{}</w:t></w:r>",
        xml_escape(text)
    )
}

fn para_xml(style_id: Option<&str>, body: &str) -> String {
    match style_id {
        Some(id) => format!(
            "<w:p><w:pPr><w:pStyle w:val=\"{}\"/></w:pPr>{body}</w:p>",
            xml_escape(id)
        ),
        None => format!("<w:p>{body}</w:p>"),
    }
}

// ---------------------------------------------------------------------------
// Zip plumbing (read-all-then-write; safe for output == input)
// ---------------------------------------------------------------------------

fn read_entries(path: &Path) -> Result<Vec<(String, Vec<u8>)>, DocxEditError> {
    let file = File::open(path).map_err(|e| DocxEditError(e.to_string()))?;
    let mut zf = zip::ZipArchive::new(BufReader::new(file))
        .map_err(|e| DocxEditError(format!("Not a valid DOCX: {e}")))?;
    let names: Vec<String> = zf.file_names().map(str::to_string).collect();
    let mut out = Vec::with_capacity(names.len());
    for name in &names {
        let mut entry = zf
            .by_name(name.as_str())
            .map_err(|e| DocxEditError(format!("Not a valid DOCX: {e}")))?;
        let mut buf = Vec::new();
        entry
            .read_to_end(&mut buf)
            .map_err(|e| DocxEditError(format!("Not a valid DOCX: {e}")))?;
        out.push((name.clone(), buf));
    }
    Ok(out)
}

fn write_entries(path: &Path, entries: &[(String, Vec<u8>)]) -> Result<(), DocxEditError> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(|e| DocxEditError(e.to_string()))?;
        }
    }
    let file = File::create(path).map_err(|e| DocxEditError(e.to_string()))?;
    let mut writer = zip::ZipWriter::new(file);
    for (name, bytes) in entries {
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        writer
            .start_file(name.as_str(), opts)
            .map_err(|e| DocxEditError(format!("Failed to write DOCX: {e}")))?;
        writer
            .write_all(bytes)
            .map_err(|e| DocxEditError(format!("Failed to write DOCX: {e}")))?;
    }
    writer
        .finish()
        .map_err(|e| DocxEditError(format!("Failed to write DOCX: {e}")))?;
    Ok(())
}

fn part_index(entries: &[(String, Vec<u8>)], name: &str) -> Option<usize> {
    entries.iter().position(|(n, _)| n == name)
}

fn part_str(entries: &[(String, Vec<u8>)], name: &str) -> Result<String, DocxEditError> {
    let idx = part_index(entries, name).ok_or_else(|| DocxEditError(format!("Missing {name}")))?;
    String::from_utf8(entries[idx].1.clone())
        .map_err(|e| DocxEditError(format!("Not a valid DOCX: {e}")))
}

fn header_footer_parts(entries: &[(String, Vec<u8>)]) -> Vec<usize> {
    let mut idx: Vec<usize> = entries
        .iter()
        .enumerate()
        .filter(|(_, (n, _))| {
            (n.starts_with("word/header") && n.ends_with(".xml"))
                || (n.starts_with("word/footer") && n.ends_with(".xml"))
        })
        .map(|(i, _)| i)
        .collect();
    idx.sort_by(|a, b| entries[*a].0.cmp(&entries[*b].0));
    idx
}

// ---------------------------------------------------------------------------
// Styles: name -> id through word/styles.xml
// ---------------------------------------------------------------------------

fn style_id_for_name(styles_xml: &str, name: &str) -> Option<String> {
    let doc = roxmltree::Document::parse(styles_xml).ok()?;
    for style in doc.descendants().filter(|n| {
        n.is_element() && n.tag_name().namespace() == Some(W_NS) && n.tag_name().name() == "style"
    }) {
        let id = style.attribute((W_NS, "styleId"))?;
        for child in style.children().filter(|n| n.is_element()) {
            if child.tag_name().namespace() == Some(W_NS)
                && child.tag_name().name() == "name"
                && child.attribute((W_NS, "val")) == Some(name)
            {
                return Some(id.to_string());
            }
        }
    }
    None
}

fn resolve_style(entries: &[(String, Vec<u8>)], name: &str) -> Result<String, DocxEditError> {
    let xml = part_str(entries, "word/styles.xml")
        .map_err(|_| DocxEditError(format!("unknown style: {name}")))?;
    style_id_for_name(&xml, name).ok_or_else(|| DocxEditError(format!("unknown style: {name}")))
}

// ---------------------------------------------------------------------------
// Paragraph / run / table scanning over raw part XML
// ---------------------------------------------------------------------------

/// Ranges of every `<w:p>...</w:p>` in the part, in document order
/// (body, nested tables, headers/footers alike — the `iter_all_paragraphs`
/// set for `replace`/`normalize`).
fn all_paragraph_ranges(xml: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut pos = 0usize;
    while let Some(lt) = find_open(xml, pos, "w:p") {
        let (gt, _, _, is_self) = match parse_tag(xml, lt) {
            Some(v) => v,
            None => break,
        };
        if is_self {
            out.push((lt, gt + 1));
            pos = gt + 1;
        } else if let Some(close) = find_close(xml, lt, "w:p") {
            let end = close + "</w:p>".len();
            out.push((lt, end));
            pos = end;
        } else {
            break;
        }
    }
    out
}

fn body_bounds(xml: &str) -> Result<(usize, usize), DocxEditError> {
    let lt = find_open(xml, 0, "w:body")
        .ok_or_else(|| DocxEditError("Not a valid DOCX: missing w:body".to_string()))?;
    let gt = find_gt(xml, lt + 1)
        .ok_or_else(|| DocxEditError("Not a valid DOCX: missing w:body".to_string()))?;
    let close = find_close(xml, lt, "w:body")
        .ok_or_else(|| DocxEditError("Not a valid DOCX: missing w:body".to_string()))?;
    Ok((gt + 1, close))
}

/// Ranges of top-level `<w:p>` children of `w:body` (python-docx
/// `Document.paragraphs`: tables excluded).
fn body_paragraph_ranges(xml: &str) -> Result<Vec<(usize, usize)>, DocxEditError> {
    let (start, end) = body_bounds(xml)?;
    let mut out = Vec::new();
    let mut tbl_depth = 0usize;
    let mut pos = start;
    while pos < end {
        let rel = match xml[pos..end].find('<') {
            Some(p) => p,
            None => break,
        };
        let lt = pos + rel;
        // Skip comments, CDATA, PIs.
        if xml[lt..].starts_with("<!--") {
            if let Some(e) = xml[lt + 4..end].find("-->") {
                pos = lt + 4 + e + 3;
                continue;
            }
            break;
        }
        if xml[lt..].starts_with("<![CDATA[") {
            if let Some(e) = xml[lt + 9..end].find("]]>") {
                pos = lt + 9 + e + 3;
                continue;
            }
            break;
        }
        if xml[lt..].starts_with("<?") || xml[lt..].starts_with("<!") {
            match find_gt(xml, lt + 1) {
                Some(gt) => {
                    pos = gt + 1;
                    continue;
                }
                None => break,
            }
        }
        let (gt, name, is_close, is_self) = match parse_tag(xml, lt) {
            Some(v) => v,
            None => break,
        };
        if gt >= end && !is_close {
            // Tag runs past body end; stop.
            break;
        }
        match name.as_str() {
            "w:tbl" => {
                if !is_close && !is_self {
                    tbl_depth += 1;
                } else if is_close && tbl_depth > 0 {
                    tbl_depth -= 1;
                }
                pos = gt + 1;
            }
            "w:p" => {
                if is_close {
                    pos = gt + 1;
                } else if tbl_depth == 0 {
                    if is_self {
                        out.push((lt, gt + 1));
                        pos = gt + 1;
                    } else if let Some(close) = find_close(xml, lt, "w:p") {
                        let pend = close + "</w:p>".len();
                        out.push((lt, pend));
                        pos = pend;
                    } else {
                        break;
                    }
                } else {
                    pos = gt + 1;
                }
            }
            _ => pos = gt + 1,
        }
    }
    Ok(out)
}

/// Range of the top-level `<w:tbl>` at `index` (python-docx `Document.tables`).
fn body_table_range(xml: &str, index: usize) -> Result<(usize, usize), DocxEditError> {
    let (start, end) = body_bounds(xml)?;
    let mut tables = Vec::new();
    let mut tbl_depth = 0usize;
    let mut pos = start;
    while pos < end {
        let rel = match xml[pos..end].find('<') {
            Some(p) => p,
            None => break,
        };
        let lt = pos + rel;
        if xml[lt..].starts_with("<!--")
            || xml[lt..].starts_with("<![CDATA[")
            || xml[lt..].starts_with("<?")
            || xml[lt..].starts_with("<!")
        {
            match find_gt(xml, lt + 1) {
                Some(gt) => {
                    // Skip comment/CDATA bodies conservatively.
                    if xml[lt..].starts_with("<!--") {
                        if let Some(e) = xml[lt + 4..end].find("-->") {
                            pos = lt + 4 + e + 3;
                            continue;
                        }
                        break;
                    }
                    pos = gt + 1;
                    continue;
                }
                None => break,
            }
        }
        let (gt, name, is_close, is_self) = match parse_tag(xml, lt) {
            Some(v) => v,
            None => break,
        };
        if name == "w:tbl" {
            if is_close {
                tbl_depth = tbl_depth.saturating_sub(1);
                pos = gt + 1;
            } else if is_self {
                if tbl_depth == 0 {
                    tables.push((lt, gt + 1));
                }
                pos = gt + 1;
            } else if tbl_depth == 0 {
                // Find the matching close with nesting.
                let mut depth = 1usize;
                let mut p = gt + 1;
                let mut found = None;
                while p < end {
                    let r = match xml[p..end].find('<') {
                        Some(v) => v,
                        None => break,
                    };
                    let l = p + r;
                    let (g, n, c, s) = match parse_tag(xml, l) {
                        Some(v) => v,
                        None => break,
                    };
                    if n == "w:tbl" {
                        if c {
                            depth -= 1;
                            if depth == 0 {
                                found = Some(g + 1);
                                break;
                            }
                        } else if !s {
                            depth += 1;
                        }
                    }
                    p = g + 1;
                }
                match found {
                    Some(e) => {
                        tables.push((lt, e));
                        pos = e;
                    }
                    None => break,
                }
            } else {
                tbl_depth += 1;
                pos = gt + 1;
            }
        } else {
            pos = gt + 1;
        }
    }
    tables
        .into_iter()
        .nth(index)
        .ok_or_else(|| DocxEditError("table index out of range".to_string()))
}

/// Direct `<w:tr>` children of a `<w:tbl>` element (nested tables excluded).
fn direct_rows(table_xml: &str) -> Vec<(usize, usize)> {
    // Strip the outer open/close so nested-depth counting starts inside.
    let open_end = match find_open(table_xml, 0, "w:tbl").and_then(|lt| find_gt(table_xml, lt + 1))
    {
        Some(g) => g + 1,
        None => return Vec::new(),
    };
    let close_start = match table_xml.rfind("</w:tbl>") {
        Some(p) => p,
        None => return Vec::new(),
    };
    let inner = &table_xml[open_end..close_start];
    let mut out = Vec::new();
    let mut depth = 0usize;
    let mut pos = 0usize;
    while pos < inner.len() {
        let rel = match inner[pos..].find('<') {
            Some(p) => p,
            None => break,
        };
        let lt = pos + rel;
        let (gt, name, is_close, is_self) = match parse_tag(inner, lt) {
            Some(v) => v,
            None => break,
        };
        if name == "w:tbl" {
            if is_close {
                depth = depth.saturating_sub(1);
            } else if !is_self {
                depth += 1;
            }
            pos = gt + 1;
        } else if name == "w:tr" && depth == 0 {
            if is_close {
                pos = gt + 1;
            } else if is_self {
                out.push((open_end + lt, open_end + gt + 1));
                pos = gt + 1;
            } else if let Some(close) = find_close(inner, lt, "w:tr") {
                let e = close + "</w:tr>".len();
                out.push((open_end + lt, open_end + e));
                pos = e;
            } else {
                break;
            }
        } else {
            pos = gt + 1;
        }
    }
    out
}

/// Direct `<w:tc>` children of a `<w:tr>` element (nested tables excluded).
fn direct_cells(table_xml: &str, row_range: (usize, usize)) -> Vec<(usize, usize)> {
    let row_xml = &table_xml[row_range.0..row_range.1];
    let open_end = match find_open(row_xml, 0, "w:tr").and_then(|lt| find_gt(row_xml, lt + 1)) {
        Some(g) => g + 1,
        None => return Vec::new(),
    };
    let close_start = match row_xml.rfind("</w:tr>") {
        Some(p) => p,
        None => return Vec::new(),
    };
    let inner = &row_xml[open_end..close_start];
    let mut out = Vec::new();
    let mut depth = 0usize;
    let mut pos = 0usize;
    while pos < inner.len() {
        let rel = match inner[pos..].find('<') {
            Some(p) => p,
            None => break,
        };
        let lt = pos + rel;
        let (gt, name, is_close, is_self) = match parse_tag(inner, lt) {
            Some(v) => v,
            None => break,
        };
        if name == "w:tbl" {
            if is_close {
                depth = depth.saturating_sub(1);
            } else if !is_self {
                depth += 1;
            }
            pos = gt + 1;
        } else if name == "w:tc" && depth == 0 {
            if is_close {
                pos = gt + 1;
            } else if is_self {
                out.push((row_range.0 + open_end + lt, row_range.0 + open_end + gt + 1));
                pos = gt + 1;
            } else if let Some(close) = find_close(inner, lt, "w:tc") {
                let e = close + "</w:tc>".len();
                out.push((row_range.0 + open_end + lt, row_range.0 + open_end + e));
                pos = e;
            } else {
                break;
            }
        } else {
            pos = gt + 1;
        }
    }
    out
}

struct RunInfo {
    start: usize,
    end: usize,
    rpr_key: String,
    plain: bool,
    first_t: Option<(usize, usize, String)>,
}

/// All `<w:r>` runs inside one `<w:p>` element (paragraph-relative offsets
/// are absolute into the part XML).
fn paragraph_runs(xml: &str, para: (usize, usize)) -> Vec<RunInfo> {
    let (ps, pe) = para;
    let body = &xml[ps..pe];
    // Locate runs within the paragraph element.
    let mut runs = Vec::new();
    let mut pos = 0usize;
    while let Some(rel) = body[pos..].find("<w:r") {
        let lt = pos + rel;
        // Exact-name check: `<w:rPr` / `<w:rsid` must not match.
        let after = lt + "<w:r".len();
        let ok = body[after..]
            .chars()
            .next()
            .is_some_and(|c| c.is_whitespace() || c == '>' || c == '/');
        if !ok {
            pos = lt + 1;
            continue;
        }
        let gt = match find_gt(body, lt + 1) {
            Some(g) => g,
            None => break,
        };
        let self_closing = body[lt..gt + 1]
            .trim_end_matches('>')
            .trim_end()
            .ends_with('/');
        if self_closing {
            runs.push((ps + lt, ps + gt + 1));
            pos = gt + 1;
            continue;
        }
        match find_close(body, lt, "w:r") {
            Some(close) => {
                let e = close + "</w:r>".len();
                runs.push((ps + lt, ps + e));
                pos = e;
            }
            None => break,
        }
    }
    runs.into_iter()
        .map(|(s, e)| {
            let run_xml = &xml[s..e];
            let (rpr_key, plain, first_t) = analyze_run(xml, s, e, run_xml);
            RunInfo {
                start: s,
                end: e,
                rpr_key,
                plain,
                first_t,
            }
        })
        .collect()
}

/// `rPr` canonical key plus plain-text verdict plus first `w:t` for a run.
fn analyze_run(
    xml: &str,
    start: usize,
    end: usize,
    run_xml: &str,
) -> (String, bool, Option<(usize, usize, String)>) {
    // rPr key: exact substring of the first rPr element, "" when absent.
    let mut rpr_key = String::new();
    if let Some(lt) = find_open(run_xml, 0, "w:rPr") {
        let rgt = find_gt(run_xml, lt + 1).unwrap_or(lt);
        let self_closing = run_xml[lt..rgt + 1]
            .trim_end_matches('>')
            .trim_end()
            .ends_with('/');
        if self_closing {
            rpr_key = run_xml[lt..rgt + 1].to_string();
        } else if let Some(close) = find_close(run_xml, lt, "w:rPr") {
            let e = close + "</w:rPr>".len();
            rpr_key = run_xml[lt..e].to_string();
        }
    }
    // Plain-text verdict: every element tag inside the run is rPr or t.
    let open_len = find_open(run_xml, 0, "w:r")
        .and_then(|lt| find_gt(run_xml, lt + 1).map(|g| g + 1))
        .unwrap_or(0);
    let inner_end = run_xml.rfind("</w:r>").unwrap_or(run_xml.len());
    // Formatting elements are not content: skip the rPr element when judging.
    let mut inner_start = open_len;
    if let Some(close) =
        find_open(run_xml, 0, "w:rPr").and_then(|lt| find_close(run_xml, lt, "w:rPr"))
    {
        inner_start = close + "</w:rPr>".len();
    }
    let inner = if inner_start <= inner_end {
        &run_xml[inner_start..inner_end]
    } else {
        ""
    };
    let mut plain = true;
    let mut p = 0usize;
    while let Some(rel) = inner[p..].find('<') {
        let lt = p + rel;
        if inner[lt..].starts_with("<!--") || inner[lt..].starts_with("<![CDATA[") {
            plain = false;
            break;
        }
        if inner[lt..].starts_with("<?") || inner[lt..].starts_with("<!") {
            plain = false;
            break;
        }
        let (gt, name, _, _) = match parse_tag(inner, lt) {
            Some(v) => v,
            None => {
                plain = false;
                break;
            }
        };
        if name != "w:rPr" && name != "w:t" {
            plain = false;
            break;
        }
        p = gt + 1;
    }
    // First w:t content.
    let mut first_t = None;
    if let Some(lt) = find_open(run_xml, 0, "w:t") {
        let abs_lt = start + lt;
        let rgt = find_gt(xml, abs_lt + 1).unwrap_or(abs_lt);
        let self_closing = xml[abs_lt..rgt + 1]
            .trim_end_matches('>')
            .trim_end()
            .ends_with('/');
        if self_closing {
            first_t = Some((abs_lt, rgt + 1, String::new()));
        } else if let Some(close) = find_close(xml, abs_lt, "w:t") {
            let cs = rgt + 1;
            let decoded = xml_unescape(&xml[cs..close]);
            first_t = Some((cs, close, decoded));
        }
    }
    let _ = end;
    (rpr_key, plain, first_t)
}

struct TPart {
    content_start: usize,
    content_end: usize,
    decoded: String,
}

fn paragraph_t_parts(xml: &str, para: (usize, usize)) -> Vec<TPart> {
    let mut out = Vec::new();
    let mut pos = para.0;
    while let Some(lt) = find_open(xml, pos, "w:t") {
        if lt >= para.1 {
            break;
        }
        let gt = match find_gt(xml, lt + 1) {
            Some(g) => g,
            None => break,
        };
        if gt >= para.1 {
            break;
        }
        let self_closing = xml[lt..gt + 1]
            .trim_end_matches('>')
            .trim_end()
            .ends_with('/');
        // Ensure the tag really lies inside this paragraph element.
        if self_closing {
            out.push(TPart {
                content_start: gt + 1,
                content_end: gt + 1,
                decoded: String::new(),
            });
            pos = gt + 1;
            continue;
        }
        match find_close(xml, lt, "w:t") {
            Some(close) if close < para.1 => {
                let cs = gt + 1;
                out.push(TPart {
                    content_start: cs,
                    content_end: close,
                    decoded: xml_unescape(&xml[cs..close]),
                });
                pos = close + "</w:t>".len();
            }
            _ => break,
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Core paragraph transforms (pure string surgery, used by file operations)
// ---------------------------------------------------------------------------

/// Replace `old` with `new` inside one `<w:p>` element, preserving run
/// formatting (upstream `replace_in_paragraph` in `docx_common.py`).
///
/// Returns the rewritten paragraph plus the replacement count.
pub fn replace_in_paragraph_xml(para_xml: &str, old: &str, new: &str) -> (String, usize) {
    if old.is_empty() {
        return (para_xml.to_string(), 0);
    }
    let parts = paragraph_t_parts(para_xml, (0, para_xml.len()));
    if parts.is_empty() {
        return (para_xml.to_string(), 0);
    }
    let full: String = parts.iter().map(|t| t.decoded.as_str()).collect();
    if !full.contains(old) {
        return (para_xml.to_string(), 0);
    }
    // Non-overlapping match byte ranges in the concatenated text.
    let mut matches = Vec::new();
    let mut from = 0usize;
    while let Some(rel) = full[from..].find(old) {
        let s = from + rel;
        matches.push((s, s + old.len()));
        from = s + old.len();
    }
    let count = matches.len();
    // Full-text offsets of each t part.
    let mut spans = Vec::with_capacity(parts.len());
    let mut acc = 0usize;
    for t in &parts {
        let len = t.decoded.len();
        spans.push((acc, acc + len));
        acc += len;
    }
    // Apply right-to-left so earlier offsets stay valid.
    let mut decoded: Vec<String> = parts.iter().map(|t| t.decoded.clone()).collect();
    for (s, e) in matches.iter().rev() {
        let mut first = true;
        for (i, (ts, te)) in spans.iter().enumerate() {
            if *te <= *s || *ts >= *e || ts == te {
                continue;
            }
            let cs = (*s).max(*ts) - *ts;
            let ce = (*e).min(*te) - *ts;
            let cur = decoded[i].clone();
            if !cur.is_char_boundary(cs) || !cur.is_char_boundary(ce) || cs > ce || ce > cur.len() {
                continue;
            }
            decoded[i] = if first {
                first = false;
                format!("{}{}{}", &cur[..cs], new, &cur[ce..])
            } else {
                format!("{}{}", &cur[..cs], &cur[ce..])
            };
        }
    }
    let mut out = para_xml.to_string();
    for (i, t) in parts.iter().enumerate().rev() {
        if decoded[i] != t.decoded {
            out.replace_range(t.content_start..t.content_end, &xml_escape(&decoded[i]));
        }
    }
    (out, count)
}

/// Merge adjacent plain-text runs with identical `w:rPr` inside one `<w:p>`
/// element (upstream `cmd_normalize`). Returns the rewritten paragraph plus
/// the merged-run count.
pub fn normalize_paragraph_xml(para_xml: &str) -> (String, usize) {
    // Split the paragraph element into open tag / inner / close tag.
    let open_end = match find_open(para_xml, 0, "w:p")
        .and_then(|lt| find_gt(para_xml, lt + 1).map(|g| g + 1))
    {
        Some(v) => v,
        None => return (para_xml.to_string(), 0),
    };
    if para_xml[..open_end].trim_end().ends_with("/>") {
        return (para_xml.to_string(), 0);
    }
    let close_start = match para_xml.rfind("</w:p>") {
        Some(p) => p,
        None => return (para_xml.to_string(), 0),
    };
    // Tokenize inner into runs and gaps; gaps containing markup reset merging.
    struct Token {
        start: usize,
        end: usize,
        run: Option<RunInfo>,
    }
    let mut tokens: Vec<Token> = Vec::new();
    let mut pos = open_end;
    // Reuse the run finder on absolute coordinates.
    let runs = paragraph_runs(para_xml, (0, para_xml.len()));
    // Keep only runs fully inside this paragraph element.
    let runs: Vec<RunInfo> = runs
        .into_iter()
        .filter(|r| r.start >= open_end && r.end <= close_start)
        .collect();
    for r in runs {
        if r.start > pos {
            tokens.push(Token {
                start: pos,
                end: r.start,
                run: None,
            });
        }
        let end = r.end;
        tokens.push(Token {
            start: r.start,
            end,
            run: Some(r),
        });
        pos = end;
    }
    if pos < close_start {
        tokens.push(Token {
            start: pos,
            end: close_start,
            run: None,
        });
    }
    // Merge pass over run tokens.
    let mut merged = 0usize;
    // updated run xml for kept runs, keyed by run start.
    let mut updated: std::collections::HashMap<usize, String> = std::collections::HashMap::new();
    // Index into tokens.
    let mut prev_idx: Option<usize> = None;
    // Map token index -> current first-t text (decoded) for kept runs.
    let mut kept_text: std::collections::HashMap<usize, Option<String>> =
        std::collections::HashMap::new();
    let mut drop_token = vec![false; tokens.len()];
    for i in 0..tokens.len() {
        let is_gap = tokens[i].run.is_none();
        if is_gap {
            let gap = &para_xml[tokens[i].start..tokens[i].end];
            if gap.contains('<') {
                prev_idx = None;
            }
            continue;
        }
        let (plain, key) = {
            let r = tokens[i].run.as_ref().expect("run");
            (r.plain, r.rpr_key.clone())
        };
        if !plain {
            prev_idx = None;
            continue;
        }
        match prev_idx {
            Some(pi) => {
                let (pplain, pkey) = {
                    let r = tokens[pi].run.as_ref().expect("prev run");
                    (r.plain, r.rpr_key.clone())
                };
                if pplain && pkey == key {
                    // Merge current into previous: combine first-t texts.
                    let cur_text = tokens[i]
                        .run
                        .as_ref()
                        .and_then(|r| r.first_t.as_ref().map(|(_, _, d)| d.clone()))
                        .unwrap_or_default();
                    let prev_text = kept_text
                        .get(&pi)
                        .and_then(|o| o.clone())
                        .or_else(|| {
                            tokens[pi]
                                .run
                                .as_ref()
                                .and_then(|r| r.first_t.as_ref().map(|(_, _, d)| d.clone()))
                        })
                        .unwrap_or_default();
                    let combined = format!("{prev_text}{cur_text}");
                    kept_text.insert(pi, Some(combined));
                    drop_token[i] = true;
                    merged += 1;
                } else {
                    prev_idx = Some(i);
                }
            }
            None => prev_idx = Some(i),
        }
    }
    if merged == 0 {
        return (para_xml.to_string(), 0);
    }
    // Materialize kept runs with combined first-t text.
    for (i, text) in &kept_text {
        let text = text.as_deref().unwrap_or_default();
        let run = tokens[*i].run.as_ref().expect("kept run");
        let orig = &para_xml[run.start..run.end];
        let replacement = match &run.first_t {
            Some((cs, ce, _)) => {
                let mut s = orig.to_string();
                let rs = cs - run.start;
                let re = ce - run.start;
                if orig.get(rs..re).is_some_and(|sub| sub.starts_with("<w:t")) {
                    // Self-closing <w:t/> holds no content: swap in a real element.
                    s.replace_range(
                        rs..re,
                        &format!("<w:t xml:space=\"preserve\">{}</w:t>", xml_escape(text)),
                    );
                } else {
                    s.replace_range(rs..re, &xml_escape(text));
                }
                // Ensure xml:space="preserve" on the merged t.
                ensure_space_preserve(&s)
            }
            None => {
                // No w:t: insert one before </w:r>.
                match orig.rfind("</w:r>") {
                    Some(p) => {
                        let (head, tail) = orig.split_at(p);
                        format!(
                            "{head}<w:t xml:space=\"preserve\">{}</w:t>{tail}",
                            xml_escape(text)
                        )
                    }
                    None => orig.to_string(),
                }
            }
        };
        updated.insert(run.start, replacement);
    }
    let mut out = String::with_capacity(para_xml.len());
    out.push_str(&para_xml[..open_end]);
    for (i, tok) in tokens.iter().enumerate() {
        if drop_token[i] {
            continue;
        }
        if let Some(run) = tok.run.as_ref() {
            if let Some(rep) = updated.get(&run.start) {
                out.push_str(rep);
            } else {
                out.push_str(&para_xml[tok.start..tok.end]);
            }
        } else {
            out.push_str(&para_xml[tok.start..tok.end]);
        }
    }
    out.push_str(&para_xml[close_start..]);
    (out, merged)
}

/// Add `xml:space="preserve"` to the first `<w:t` in a run when missing.
fn ensure_space_preserve(run_xml: &str) -> String {
    let Some(lt) = find_open(run_xml, 0, "w:t") else {
        return run_xml.to_string();
    };
    let Some(gt) = find_gt(run_xml, lt + 1) else {
        return run_xml.to_string();
    };
    let tag = &run_xml[lt..gt + 1];
    if tag.contains("xml:space") {
        return run_xml.to_string();
    }
    // Insert before '>' (or before '/' for self-closing, which never holds text).
    if tag.trim_end().ends_with("/>") {
        return run_xml.to_string();
    }
    let mut s = run_xml.to_string();
    s.insert_str(gt, " xml:space=\"preserve\"");
    s
}

// ---------------------------------------------------------------------------
// File operations mirroring the upstream subcommands
// ---------------------------------------------------------------------------

fn replace_parts(
    entries: &mut [(String, Vec<u8>)],
    indexes: &[usize],
    old: &str,
    new: &str,
) -> usize {
    let mut total = 0usize;
    for idx in indexes {
        let xml = String::from_utf8(entries[*idx].1.clone()).unwrap_or_default();
        let ranges = all_paragraph_ranges(&xml);
        if ranges.is_empty() {
            continue;
        }
        let mut out = xml.clone();
        // Splice right-to-left so earlier ranges stay valid.
        let mut edits: Vec<(usize, usize, String, usize)> = Vec::new();
        for (s, e) in &ranges {
            let (next, n) = replace_in_paragraph_xml(&out[*s..*e], old, new);
            if n > 0 {
                edits.push((*s, *e, next, n));
            }
        }
        for (s, e, next, n) in edits.into_iter().rev() {
            out.replace_range(s..e, &next);
            total += n;
        }
        entries[*idx].1 = out.into_bytes();
    }
    total
}

/// `replace`: find-and-replace text, preserving run formatting.
/// `body_only` skips headers/footers (upstream `--body-only`).
/// Returns the replacement count.
pub fn replace_in_docx(
    input: &Path,
    output: &Path,
    find: &str,
    replace: &str,
    body_only: bool,
) -> Result<usize, DocxEditError> {
    if find.is_empty() {
        let entries = read_entries(input)?;
        write_entries(output, &entries)?;
        return Ok(0);
    }
    let mut entries = read_entries(input)?;
    let doc_idx = part_index(&entries, "word/document.xml")
        .ok_or_else(|| DocxEditError("Not a valid DOCX: missing word/document.xml".to_string()))?;
    let mut indexes = vec![doc_idx];
    if !body_only {
        indexes.extend(header_footer_parts(&entries));
    }
    let total = replace_parts(&mut entries, &indexes, find, replace);
    write_entries(output, &entries)?;
    Ok(total)
}

/// `set-cell`: set the text of a table cell.
pub fn set_table_cell(
    input: &Path,
    output: &Path,
    table: usize,
    row: usize,
    col: usize,
    text: &str,
) -> Result<(), DocxEditError> {
    let mut entries = read_entries(input)?;
    let doc_idx = part_index(&entries, "word/document.xml")
        .ok_or_else(|| DocxEditError("Not a valid DOCX: missing word/document.xml".to_string()))?;
    let xml = String::from_utf8(entries[doc_idx].1.clone())
        .map_err(|e| DocxEditError(format!("Not a valid DOCX: {e}")))?;
    let (ts, te) = body_table_range(&xml, table)?;
    let table_xml = xml[ts..te].to_string();
    let rows = direct_rows(&table_xml);
    let row_rel = rows
        .into_iter()
        .nth(row)
        .ok_or_else(|| DocxEditError("row index out of range".to_string()))?;
    // direct_cells expects table-relative coordinates; row_range is table-relative here.
    let cells = direct_cells(&table_xml, row_rel);
    let (cs, ce) = cells
        .into_iter()
        .nth(col)
        .ok_or_else(|| DocxEditError("column index out of range".to_string()))?;
    let cell_xml = &table_xml[cs..ce];
    // Preserve the cell properties; replace everything else with one paragraph.
    let tcpr = match find_open(cell_xml, 0, "w:tcPr") {
        Some(lt) => {
            let gt = find_gt(cell_xml, lt + 1)
                .ok_or_else(|| DocxEditError("Not a valid DOCX: malformed w:tc".to_string()))?;
            if cell_xml[..gt + 1].trim_end().ends_with("/>") {
                cell_xml[lt..gt + 1].to_string()
            } else if let Some(close) = find_close(cell_xml, lt, "w:tcPr") {
                let e = close + "</w:tcPr>".len();
                cell_xml[lt..e].to_string()
            } else {
                String::new()
            }
        }
        None => String::new(),
    };
    // Preserve the opening <w:tc ...> attributes.
    let tc_open = {
        let gt = find_gt(cell_xml, 0)
            .ok_or_else(|| DocxEditError("Not a valid DOCX: malformed w:tc".to_string()))?;
        let tag = &cell_xml[..gt + 1];
        if tag.trim_end().ends_with("/>") {
            "<w:tc>".to_string()
        } else {
            tag.to_string()
        }
    };
    let new_cell = format!("{tc_open}{tcpr}{}</w:tc>", para_xml(None, &text_run(text)));
    let mut doc = xml.clone();
    // Absolute coordinates: table starts at ts.
    doc.replace_range(ts + cs..ts + ce, &new_cell);
    entries[doc_idx].1 = doc.into_bytes();
    write_entries(output, &entries)?;
    Ok(())
}

fn sectpr_pos(xml: &str) -> Option<usize> {
    find_open(xml, 0, "w:sectPr")
}

/// `insert`: insert a paragraph before body paragraph `index`
/// (appends when past the end, like upstream).
pub fn insert_paragraph(
    input: &Path,
    output: &Path,
    index: usize,
    text: &str,
    style: Option<&str>,
) -> Result<(), DocxEditError> {
    let mut entries = read_entries(input)?;
    let style_id = match style {
        Some(name) => Some(resolve_style(&entries, name)?),
        None => None,
    };
    let doc_idx = part_index(&entries, "word/document.xml")
        .ok_or_else(|| DocxEditError("Not a valid DOCX: missing word/document.xml".to_string()))?;
    let xml = String::from_utf8(entries[doc_idx].1.clone())
        .map_err(|e| DocxEditError(format!("Not a valid DOCX: {e}")))?;
    let paras = body_paragraph_ranges(&xml)?;
    let para = para_xml(style_id.as_deref(), &text_run(text));
    let mut doc = xml.clone();
    if index < paras.len() {
        doc.insert_str(paras[index].0, &para);
    } else if let Some(sp) = sectpr_pos(&doc) {
        doc.insert_str(sp, &para);
    } else {
        // No sectPr: append before </w:body>.
        let close = find_close(&doc, 0, "w:body")
            .ok_or_else(|| DocxEditError("Not a valid DOCX: missing w:body".to_string()))?;
        doc.insert_str(close, &para);
    }
    entries[doc_idx].1 = doc.into_bytes();
    write_entries(output, &entries)?;
    Ok(())
}

/// `delete`: delete the body paragraph at `index`.
pub fn delete_paragraph(input: &Path, output: &Path, index: usize) -> Result<(), DocxEditError> {
    let mut entries = read_entries(input)?;
    let doc_idx = part_index(&entries, "word/document.xml")
        .ok_or_else(|| DocxEditError("Not a valid DOCX: missing word/document.xml".to_string()))?;
    let xml = String::from_utf8(entries[doc_idx].1.clone())
        .map_err(|e| DocxEditError(format!("Not a valid DOCX: {e}")))?;
    let paras = body_paragraph_ranges(&xml)?;
    let (s, e) = paras
        .into_iter()
        .nth(index)
        .ok_or_else(|| DocxEditError("paragraph index out of range".to_string()))?;
    let mut doc = xml.clone();
    doc.replace_range(s..e, "");
    entries[doc_idx].1 = doc.into_bytes();
    write_entries(output, &entries)?;
    Ok(())
}

fn set_paragraph_style(para_xml: &str, style_id: &str) -> String {
    let pstyle = format!("<w:pStyle w:val=\"{}\"/>", xml_escape(style_id));
    if let Some(lt) = find_open(para_xml, 0, "w:pPr") {
        let Some(gt) = find_gt(para_xml, lt + 1) else {
            return para_xml.to_string();
        };
        if para_xml[..gt + 1].trim_end().ends_with("/>") {
            // Self-closing <w:pPr/>: expand with the style.
            let mut s = para_xml.to_string();
            s.replace_range(lt..gt + 1, &format!("<w:pPr>{pstyle}</w:pPr>"));
            return s;
        }
        let Some(close) = find_close(para_xml, lt, "w:pPr") else {
            return para_xml.to_string();
        };
        let inner_end = close;
        let ppr = &para_xml[lt..inner_end + "</w:pPr>".len()];
        if let Some(slt) = find_open(ppr, 0, "w:pStyle") {
            let sgt = find_gt(ppr, slt + 1).unwrap_or(slt);
            if ppr[..sgt + 1].trim_end().ends_with("/>") {
                let mut s = para_xml.to_string();
                let abs_s = lt + slt;
                let abs_e = lt + sgt + 1;
                s.replace_range(abs_s..abs_e, &pstyle);
                return s;
            }
            if let Some(sclose) = find_close(ppr, slt, "w:pStyle") {
                let mut s = para_xml.to_string();
                let abs_s = lt + slt;
                let abs_e = lt + sclose + "</w:pStyle>".len();
                s.replace_range(abs_s..abs_e, &pstyle);
                return s;
            }
            para_xml.to_string()
        } else {
            // pPr without pStyle: insert right after the pPr open tag.
            let mut s = para_xml.to_string();
            s.insert_str(gt + 1, &pstyle);
            s
        }
    } else {
        // No pPr: insert after the <w:p ...> open tag.
        let Some(lt) = find_open(para_xml, 0, "w:p") else {
            return para_xml.to_string();
        };
        let Some(gt) = find_gt(para_xml, lt + 1) else {
            return para_xml.to_string();
        };
        let mut s = para_xml.to_string();
        s.insert_str(gt + 1, &format!("<w:pPr>{pstyle}</w:pPr>"));
        s
    }
}

/// `style`: apply a paragraph style to the body paragraph at `index`.
pub fn apply_style(
    input: &Path,
    output: &Path,
    index: usize,
    style: &str,
) -> Result<(), DocxEditError> {
    let mut entries = read_entries(input)?;
    let style_id = resolve_style(&entries, style)?;
    let doc_idx = part_index(&entries, "word/document.xml")
        .ok_or_else(|| DocxEditError("Not a valid DOCX: missing word/document.xml".to_string()))?;
    let xml = String::from_utf8(entries[doc_idx].1.clone())
        .map_err(|e| DocxEditError(format!("Not a valid DOCX: {e}")))?;
    let paras = body_paragraph_ranges(&xml)?;
    let (s, e) = paras
        .into_iter()
        .nth(index)
        .ok_or_else(|| DocxEditError("paragraph index out of range".to_string()))?;
    let next = set_paragraph_style(&xml[s..e], &style_id);
    let mut doc = xml.clone();
    doc.replace_range(s..e, &next);
    entries[doc_idx].1 = doc.into_bytes();
    write_entries(output, &entries)?;
    Ok(())
}

/// `normalize`: merge adjacent runs with identical formatting everywhere
/// (body, tables, headers, footers). Returns the merged-run count.
pub fn normalize_runs(input: &Path, output: &Path) -> Result<usize, DocxEditError> {
    let mut entries = read_entries(input)?;
    let doc_idx = part_index(&entries, "word/document.xml")
        .ok_or_else(|| DocxEditError("Not a valid DOCX: missing word/document.xml".to_string()))?;
    let mut indexes = vec![doc_idx];
    indexes.extend(header_footer_parts(&entries));
    let mut total = 0usize;
    for idx in indexes {
        let xml = String::from_utf8(entries[idx].1.clone())
            .map_err(|e| DocxEditError(format!("Not a valid DOCX: {e}")))?;
        let ranges = all_paragraph_ranges(&xml);
        let mut out = xml.clone();
        let mut edits: Vec<(usize, usize, String, usize)> = Vec::new();
        for (s, e) in &ranges {
            let (next, n) = normalize_paragraph_xml(&out[*s..*e]);
            if n > 0 {
                edits.push((*s, *e, next, n));
            }
        }
        for (s, e, next, n) in edits.into_iter().rev() {
            out.replace_range(s..e, &next);
            total += n;
        }
        entries[idx].1 = out.into_bytes();
    }
    write_entries(output, &entries)?;
    Ok(total)
}

/// `toc`: insert a Table of Contents field paragraph before body paragraph
/// `index` (appends when past the end, like upstream).
pub fn insert_toc(input: &Path, output: &Path, index: usize) -> Result<(), DocxEditError> {
    let mut entries = read_entries(input)?;
    let doc_idx = part_index(&entries, "word/document.xml")
        .ok_or_else(|| DocxEditError("Not a valid DOCX: missing word/document.xml".to_string()))?;
    let xml = String::from_utf8(entries[doc_idx].1.clone())
        .map_err(|e| DocxEditError(format!("Not a valid DOCX: {e}")))?;
    let paras = body_paragraph_ranges(&xml)?;
    let toc = para_xml(None, &field_runs(TOC_INSTR, TOC_PLACEHOLDER));
    let mut doc = xml.clone();
    if index < paras.len() {
        doc.insert_str(paras[index].0, &toc);
    } else if let Some(sp) = sectpr_pos(&doc) {
        doc.insert_str(sp, &toc);
    } else {
        let close = find_close(&doc, 0, "w:body")
            .ok_or_else(|| DocxEditError("Not a valid DOCX: missing w:body".to_string()))?;
        doc.insert_str(close, &toc);
    }
    entries[doc_idx].1 = doc.into_bytes();
    write_entries(output, &entries)?;
    Ok(())
}

fn footer_names_sorted(entries: &[(String, Vec<u8>)]) -> Vec<usize> {
    let mut idx: Vec<usize> = entries
        .iter()
        .enumerate()
        .filter(|(_, (n, _))| n.starts_with("word/footer") && n.ends_with(".xml"))
        .map(|(i, _)| i)
        .collect();
    idx.sort_by(|a, b| entries[*a].0.cmp(&entries[*b].0));
    idx
}

fn append_runs_to_first_paragraph(footer_xml: &str, runs: &str) -> Result<String, DocxEditError> {
    if let Some(lt) = find_open(footer_xml, 0, "w:p") {
        let gt = find_gt(footer_xml, lt + 1)
            .ok_or_else(|| DocxEditError("Not a valid DOCX: malformed footer".to_string()))?;
        if footer_xml[..gt + 1].trim_end().ends_with("/>") {
            let mut s = footer_xml.to_string();
            s.replace_range(lt..gt + 1, &format!("<w:p>{runs}</w:p>"));
            return Ok(s);
        }
        let close = find_close(footer_xml, lt, "w:p")
            .ok_or_else(|| DocxEditError("Not a valid DOCX: malformed footer".to_string()))?;
        let mut s = footer_xml.to_string();
        s.insert_str(close, runs);
        return Ok(s);
    }
    // No paragraph: append one before the footer close.
    let root_close = footer_xml
        .rfind("</w:ftr>")
        .ok_or_else(|| DocxEditError("Not a valid DOCX: malformed footer".to_string()))?;
    let mut s = footer_xml.to_string();
    s.insert_str(root_close, &format!("<w:p>{runs}</w:p>"));
    Ok(s)
}

fn ensure_footer_part(entries: &mut Vec<(String, Vec<u8>)>) -> Result<usize, DocxEditError> {
    if let Some(idx) = footer_names_sorted(&entries[..]).first().copied() {
        return Ok(idx);
    }
    // Create word/footer1.xml with one empty paragraph.
    let footer_xml = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
<w:ftr xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" \
xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\">\
<w:p></w:p></w:ftr>"
        .to_string();
    entries.push(("word/footer1.xml".to_string(), footer_xml.into_bytes()));
    // Content type override.
    if let Some(ct_idx) = part_index(&entries[..], "[Content_Types].xml") {
        let ct = String::from_utf8(entries[ct_idx].1.clone())
            .map_err(|e| DocxEditError(format!("Not a valid DOCX: {e}")))?;
        if !ct.contains("/word/footer1.xml") {
            let insert_at = ct.rfind("</Types>").ok_or_else(|| {
                DocxEditError("Not a valid DOCX: malformed [Content_Types].xml".to_string())
            })?;
            let mut next = ct.clone();
            next.insert_str(
                insert_at,
                "<Override PartName=\"/word/footer1.xml\" \
ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.footer+xml\"/>",
            );
            entries[ct_idx].1 = next.into_bytes();
        }
    }
    // Document rel: next free rId.
    let rels_name = "word/_rels/document.xml.rels";
    if let Some(rels_idx) = part_index(&entries[..], rels_name) {
        let rels = String::from_utf8(entries[rels_idx].1.clone())
            .map_err(|e| DocxEditError(format!("Not a valid DOCX: {e}")))?;
        let mut max = 0u32;
        let mut pos = 0usize;
        while pos < rels.len() {
            let Some(p) = rels[pos..].find("rId") else {
                break;
            };
            let a = pos + p + 3;
            let digits: String = rels[a..]
                .chars()
                .take_while(|c| c.is_ascii_digit())
                .collect();
            if let Ok(n) = digits.parse::<u32>() {
                max = max.max(n);
            }
            pos = a + digits.len().max(1);
        }
        let rid = format!("rId{}", max + 1);
        let close = rels.rfind("</Relationships>").ok_or_else(|| {
            DocxEditError("Not a valid DOCX: malformed document rels".to_string())
        })?;
        let mut next = rels.clone();
        next.insert_str(
            close,
            &format!(
                "<Relationship Id=\"{rid}\" \
Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/footer\" \
Target=\"footer1.xml\"/>"
            ),
        );
        entries[rels_idx].1 = next.into_bytes();
        // sectPr footer reference.
        if let Some(doc_idx) = part_index(&entries[..], "word/document.xml") {
            let doc = String::from_utf8(entries[doc_idx].1.clone())
                .map_err(|e| DocxEditError(format!("Not a valid DOCX: {e}")))?;
            if !doc.contains("footerReference") {
                let next_doc = if let Some(sp) = find_open(&doc, 0, "w:sectPr") {
                    let gt = find_gt(&doc, sp + 1).ok_or_else(|| {
                        DocxEditError("Not a valid DOCX: malformed sectPr".to_string())
                    })?;
                    if doc[..gt + 1].trim_end().ends_with("/>") {
                        doc.clone()
                    } else if let Some(close) = find_close(&doc, sp, "w:sectPr") {
                        let mut d = doc.clone();
                        d.insert_str(
                            close,
                            &format!("<w:footerReference w:type=\"default\" r:id=\"{rid}\"/>"),
                        );
                        d
                    } else {
                        doc.clone()
                    }
                } else {
                    doc.clone()
                };
                entries[doc_idx].1 = next_doc.into_bytes();
            }
        }
    }
    footer_names_sorted(&entries[..])
        .first()
        .copied()
        .ok_or_else(|| DocxEditError("Not a valid DOCX: cannot create footer".to_string()))
}

/// `page-numbers`: append "Page X of Y" (PAGE/NUMPAGES fields) to the footer.
pub fn add_page_numbers(input: &Path, output: &Path) -> Result<(), DocxEditError> {
    let mut entries = read_entries(input)?;
    if part_index(&entries, "word/document.xml").is_none() {
        return Err(DocxEditError(
            "Not a valid DOCX: missing word/document.xml".to_string(),
        ));
    }
    let idx = ensure_footer_part(&mut entries)?;
    let xml = String::from_utf8(entries[idx].1.clone())
        .map_err(|e| DocxEditError(format!("Not a valid DOCX: {e}")))?;
    let runs = format!(
        "{}{}{}{}",
        text_run("Page "),
        field_runs(PAGE_INSTR, PAGE_PLACEHOLDER),
        text_run(" of "),
        field_runs(NUMPAGES_INSTR, PAGE_PLACEHOLDER),
    );
    let next = append_runs_to_first_paragraph(&xml, &runs)?;
    entries[idx].1 = next.into_bytes();
    write_entries(output, &entries)?;
    Ok(())
}
