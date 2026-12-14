//! List, add, and delete comments in a `.docx`.
//!
//! PARITY: `skills/productivity/microsoft-office/scripts/docx_comments.py`
//! @ `a6d60ed` (289 LOC).
//!
//! Upstream subcommands (module docstring):
//! - `list` returns JSON per comment: `id`, `author`, `initials`, `date`,
//!   `text`, `anchored_text`.
//! - `add` anchors a comment to the first occurrence of `--target` text.
//! - `delete` removes a comment (and its range markers) by `--id`.
//!
//! Listing and deletion work at the XML level so they handle documents from
//! any producer. Adding uses the XML fallback path (`--xml`): range markers
//! (`w:commentRangeStart` / `w:commentRangeEnd`) wrap the anchor runs and a
//! `w:commentReference` run follows them.
//!
//! PORT SEAMS (documented divergences):
//! - `python-docx` is not a dependency. The zip is read with `zip` and
//!   scanned with namespace-aware string surgery (`roxmltree` only for
//!   reads); untouched bytes are preserved and the zip is rewritten with
//!   deflated entries in the original order, like the `docx_revisions`
//!   port. Real `.docx` files always use the `w:` prefix; the rewriter
//!   matches literal `w:comment` / `w:commentRangeStart` /
//!   `w:commentRangeEnd` / `w:commentReference` / `w:r` / `w:p` / `w:t`
//!   tags. A file rebinding the same namespace to a different prefix would
//!   list but not edit (no such files observed).
//! - Upstream prefers the native `python-docx` `add_comment` API when
//!   available and only builds `word/comments.xml` by hand otherwise.
//!   There is no native API here, so `add` always takes the XML path
//!   (upstream `--xml` behavior); [`AddSummary::native_api`] is `false`.
//! - Anchor search covers `word/document.xml` first, then the
//!   `word/header*.xml` / `word/footer*.xml` parts in sorted order. That is
//!   the on-disk shape of the upstream `iter_part_roots` set (body plus
//!   every header/footer part); section-slot order and sorted-file order
//!   agree whenever parts are numbered in slot order (the observed shape).
//! - Run splitting keeps the run's opening `<w:r ...>` tag and its
//!   `<w:rPr>` block and collapses each half to a single `w:t`. A run that
//!   also carries non-text children (`w:br`, `w:tab`, `w:drawing`) keeps
//!   the formatting but not the duplicate mark (no such fixtures observed).
//! - Byte offsets back the anchor mapping, sliced only at `find`-produced
//!   char boundaries, so non-ASCII targets match Python `str` semantics.

use std::collections::HashMap;
use std::fs::File;
use std::io::{BufReader, Read, Write};
use std::path::Path;

/// WordprocessingML main namespace.
pub const W_NS: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
/// Relationship type of the comments part.
pub const COMMENTS_RELTYPE: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/comments";
/// Comments part content type.
pub const COMMENTS_CT: &str =
    "application/vnd.openxmlformats-officedocument.wordprocessingml.comments+xml";
/// Comments part name.
pub const COMMENTS_PART: &str = "word/comments.xml";
/// Document relationships part name.
pub const DOCUMENT_RELS: &str = "word/_rels/document.xml.rels";
/// Package content-types part name.
pub const CONTENT_TYPES: &str = "[Content_Types].xml";

/// Upstream `q(tag)`: `{W}tag`.
pub fn qname(tag: &str) -> String {
    format!("{{{W_NS}}}{tag}")
}

/// Failure to read, parse, or rewrite a `.docx` comment set.
#[derive(Debug)]
pub struct DocxCommentsError(pub String);

impl std::fmt::Display for DocxCommentsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl std::error::Error for DocxCommentsError {}

/// One comment, mirroring upstream `list_comments` rows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Comment {
    pub id: Option<String>,
    pub author: Option<String>,
    pub initials: Option<String>,
    pub date: Option<String>,
    pub text: String,
    pub anchored_text: String,
}

impl Comment {
    /// JSON shape matching upstream
    /// `{"id", "author", "initials", "date", "text", "anchored_text"}`
    /// (`None` renders as `null`, as `json.dumps` does for Python `None`).
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "id": self.id.clone(),
            "author": self.author.clone(),
            "initials": self.initials.clone(),
            "date": self.date.clone(),
            "text": self.text.clone(),
            "anchored_text": self.anchored_text.clone(),
        })
    }
}

/// What `add` did: the new id, the anchor text, and the API path taken.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AddSummary {
    pub comment_id: String,
    pub anchored_to: String,
    /// Always `false` here: the XML fallback path (upstream `--xml`).
    pub native_api: bool,
}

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

/// Value of `w:id` inside an open tag, or `None` when absent.
fn parse_w_id(open_tag: &str) -> Option<String> {
    let mut rest = open_tag;
    loop {
        let pos = rest.find("w:id")?;
        let after = rest[pos + 4..].trim_start();
        if !after.starts_with('=') {
            rest = &rest[pos + 4..];
            continue;
        }
        let after = after[1..].trim_start();
        let quote = after.chars().next()?;
        if quote != '"' && quote != '\'' {
            rest = &rest[pos + 4..];
            continue;
        }
        let after = &after[1..];
        let end = after.find(quote)?;
        return Some(after[..end].to_string());
    }
}

fn is_elem(n: roxmltree::Node, name: &str) -> bool {
    n.is_element() && n.tag_name().namespace() == Some(W_NS) && n.tag_name().name() == name
}

// ---------------------------------------------------------------------------
// Zip plumbing (read-all-then-write; safe for output == input)
// ---------------------------------------------------------------------------

fn read_entries(path: &Path) -> Result<Vec<(String, Vec<u8>)>, DocxCommentsError> {
    let file = File::open(path).map_err(|e| DocxCommentsError(e.to_string()))?;
    let mut zf = zip::ZipArchive::new(BufReader::new(file))
        .map_err(|e| DocxCommentsError(format!("Not a valid DOCX: {e}")))?;
    let names: Vec<String> = zf.file_names().map(str::to_string).collect();
    let mut out = Vec::with_capacity(names.len());
    for name in &names {
        let mut entry = zf
            .by_name(name.as_str())
            .map_err(|e| DocxCommentsError(format!("Not a valid DOCX: {e}")))?;
        let mut buf = Vec::new();
        entry
            .read_to_end(&mut buf)
            .map_err(|e| DocxCommentsError(format!("Not a valid DOCX: {e}")))?;
        out.push((name.clone(), buf));
    }
    Ok(out)
}

fn write_entries(path: &Path, entries: &[(String, Vec<u8>)]) -> Result<(), DocxCommentsError> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(|e| DocxCommentsError(e.to_string()))?;
        }
    }
    let file = File::create(path).map_err(|e| DocxCommentsError(e.to_string()))?;
    let mut writer = zip::ZipWriter::new(file);
    for (name, bytes) in entries {
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        writer
            .start_file(name.as_str(), opts)
            .map_err(|e| DocxCommentsError(format!("Failed to write DOCX: {e}")))?;
        writer
            .write_all(bytes)
            .map_err(|e| DocxCommentsError(format!("Failed to write DOCX: {e}")))?;
    }
    writer
        .finish()
        .map_err(|e| DocxCommentsError(format!("Failed to write DOCX: {e}")))?;
    Ok(())
}

fn part_index(entries: &[(String, Vec<u8>)], name: &str) -> Option<usize> {
    entries.iter().position(|(n, _)| n == name)
}

fn part_str(entries: &[(String, Vec<u8>)], name: &str) -> Result<String, DocxCommentsError> {
    let idx =
        part_index(entries, name).ok_or_else(|| DocxCommentsError(format!("Missing {name}")))?;
    String::from_utf8(entries[idx].1.clone())
        .map_err(|e| DocxCommentsError(format!("Not a valid DOCX: {e}")))
}

fn text_part_names(entries: &[(String, Vec<u8>)]) -> Vec<String> {
    let mut out = Vec::new();
    if part_index(entries, "word/document.xml").is_some() {
        out.push("word/document.xml".to_string());
    }
    let mut rest: Vec<String> = entries
        .iter()
        .map(|(n, _)| n.clone())
        .filter(|n| {
            (n.starts_with("word/header") && n.ends_with(".xml"))
                || (n.starts_with("word/footer") && n.ends_with(".xml"))
        })
        .collect();
    rest.sort();
    out.extend(rest);
    out
}

// ---------------------------------------------------------------------------
// Reading: comments part + anchored texts
// ---------------------------------------------------------------------------

/// Comment bodies without anchors: upstream `list_comments` text is the
/// `w:t` text of each `w:p` joined with `\n`.
pub fn parse_comments_xml(xml: &str) -> Result<Vec<Comment>, DocxCommentsError> {
    let doc = roxmltree::Document::parse(xml)
        .map_err(|e| DocxCommentsError(format!("Malformed XML: {e}")))?;
    let mut out = Vec::new();
    for c in doc.descendants().filter(|n| is_elem(*n, "comment")) {
        let mut paras = Vec::new();
        for p in c.descendants().filter(|n| is_elem(*n, "p")) {
            // `descendants` of `c` already guarantees containment; a
            // nested `w:comment` never occurs in practice, so accept `p`.
            let mut t = String::new();
            for node in p.descendants().filter(|n| is_elem(*n, "t")) {
                if let Some(s) = node.text() {
                    t.push_str(s);
                }
            }
            paras.push(t);
        }
        out.push(Comment {
            id: c.attribute((W_NS, "id")).map(str::to_string),
            author: c.attribute((W_NS, "author")).map(str::to_string),
            initials: c.attribute((W_NS, "initials")).map(str::to_string),
            date: c.attribute((W_NS, "date")).map(str::to_string),
            text: paras.join("\n"),
            anchored_text: String::new(),
        });
    }
    Ok(out)
}

/// Map comment id to the `w:t` text between its range markers in one part.
pub fn anchored_texts_in_xml(xml: &str) -> Result<HashMap<String, String>, DocxCommentsError> {
    let doc = roxmltree::Document::parse(xml)
        .map_err(|e| DocxCommentsError(format!("Malformed XML: {e}")))?;
    let mut acc: HashMap<String, Vec<String>> = HashMap::new();
    let mut active: Vec<String> = Vec::new();
    for node in doc.descendants() {
        if !node.is_element() {
            continue;
        }
        if node.tag_name().namespace() != Some(W_NS) {
            continue;
        }
        match node.tag_name().name() {
            "commentRangeStart" => {
                if let Some(id) = node.attribute((W_NS, "id")) {
                    if !active.iter().any(|a| a == id) {
                        active.push(id.to_string());
                    }
                    acc.entry(id.to_string()).or_default();
                }
            }
            "commentRangeEnd" => {
                if let Some(id) = node.attribute((W_NS, "id")) {
                    active.retain(|a| a != id);
                }
            }
            "t" => {
                if !active.is_empty() {
                    if let Some(s) = node.text() {
                        for cid in &active {
                            acc.entry(cid.clone()).or_default().push(s.to_string());
                        }
                    }
                }
            }
            _ => {}
        }
    }
    Ok(acc.into_iter().map(|(k, v)| (k, v.concat())).collect())
}

fn anchored_texts(
    entries: &[(String, Vec<u8>)],
) -> Result<HashMap<String, String>, DocxCommentsError> {
    let mut merged: HashMap<String, String> = HashMap::new();
    for name in text_part_names(entries) {
        let xml = part_str(entries, &name)?;
        for (k, v) in anchored_texts_in_xml(&xml)? {
            merged.entry(k).or_default().push_str(&v);
        }
    }
    Ok(merged)
}

/// List every comment with its anchored text (body, headers, footers).
pub fn list_comments(path: &Path) -> Result<Vec<Comment>, DocxCommentsError> {
    let entries = read_entries(path)?;
    if part_index(&entries, COMMENTS_PART).is_none() {
        return Ok(Vec::new());
    }
    let xml = part_str(&entries, COMMENTS_PART)?;
    let mut comments = parse_comments_xml(&xml)?;
    let anchored = anchored_texts(&entries)?;
    for c in &mut comments {
        if let Some(id) = c.id.clone() {
            c.anchored_text = anchored.get(&id).cloned().unwrap_or_default();
        }
    }
    Ok(comments)
}

// ---------------------------------------------------------------------------
// Adding: anchor isolation + comments part wiring
// ---------------------------------------------------------------------------

/// Concatenated `w:t` text of one part range (entities unescaped).
fn t_texts_in(range: &str) -> String {
    let mut out = String::new();
    let mut pos = 0usize;
    while let Some(lt) = find_open(range, pos, "w:t") {
        let Some((gt, _, _, is_self)) = parse_tag(range, lt) else {
            break;
        };
        if is_self {
            pos = gt + 1;
            continue;
        }
        let Some(close) = find_close(range, lt, "w:t") else {
            break;
        };
        let inner_start = gt + 1;
        let inner_end = close;
        if inner_start <= inner_end && inner_end <= range.len() {
            out.push_str(&xml_unescape(&range[inner_start..inner_end]));
        }
        pos = close + "</w:t>".len();
    }
    out
}

/// Ranges of every `<w:p>...</w:p>` in a part, in document order.
fn all_paragraph_ranges(xml: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut pos = 0usize;
    while let Some(lt) = find_open(xml, pos, "w:p") {
        let Some((gt, _, _, is_self)) = parse_tag(xml, lt) else {
            break;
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

struct RunSpan {
    start: usize,
    end: usize,
    text: String,
    open_tag: String,
    rpr: String,
}

/// Every `<w:r>` in a paragraph: byte span plus concatenated `w:t` text.
fn run_spans(para: &str) -> Vec<RunSpan> {
    let mut out = Vec::new();
    let mut pos = 0usize;
    while let Some(lt) = find_open(para, pos, "w:r") {
        let Some((gt, _, _, is_self)) = parse_tag(para, lt) else {
            break;
        };
        if is_self {
            out.push(RunSpan {
                start: lt,
                end: gt + 1,
                text: String::new(),
                open_tag: para[lt..gt + 1].to_string(),
                rpr: String::new(),
            });
            pos = gt + 1;
            continue;
        }
        let Some(close) = find_close(para, lt, "w:r") else {
            break;
        };
        let end = close + "</w:r>".len();
        let body = &para[lt..end];
        let text = t_texts_in(body);
        let open_tag = para[lt..gt + 1].to_string();
        let rpr = match find_open(body, 0, "w:rPr") {
            Some(rlt) => match parse_tag(body, rlt) {
                Some((rgt, _, _, rself)) => {
                    if rself {
                        body[rlt..rgt + 1].to_string()
                    } else if let Some(rclose) = find_close(body, rlt, "w:rPr") {
                        body[rlt..rclose + "</w:rPr>".len()].to_string()
                    } else {
                        String::new()
                    }
                }
                None => String::new(),
            },
            None => String::new(),
        };
        out.push(RunSpan {
            start: lt,
            end,
            text,
            open_tag,
            rpr,
        });
        pos = end;
    }
    out
}

fn make_run(open_tag: &str, rpr: &str, text: &str) -> String {
    let mut open = open_tag.to_string();
    if open.trim_end().ends_with("/>") {
        // A self-closing run cannot carry text; reopen it with attributes.
        if let Some(gt) = open.rfind('>') {
            let inner = open[..gt].trim_end().trim_end_matches('/').to_string();
            open = format!("{inner}>");
        } else {
            open = "<w:r>".to_string();
        }
    }
    format!(
        "{open}{rpr}<w:t xml:space=\"preserve\">{}</w:t></w:r>",
        xml_escape(text)
    )
}

/// Next comment id: max numeric `w:id` + 1, else `0` (upstream `_next_id`).
pub fn next_comment_id(comments_xml: Option<&str>) -> Result<String, DocxCommentsError> {
    let Some(xml) = comments_xml else {
        return Ok("0".to_string());
    };
    let doc = roxmltree::Document::parse(xml)
        .map_err(|e| DocxCommentsError(format!("Malformed XML: {e}")))?;
    let mut max: Option<i64> = None;
    for c in doc.descendants().filter(|n| is_elem(*n, "comment")) {
        if let Some(id) = c.attribute((W_NS, "id")) {
            if !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()) {
                if let Ok(n) = id.parse::<i64>() {
                    max = Some(max.map_or(n, |m: i64| m.max(n)));
                }
            }
        }
    }
    Ok(max
        .map(|m| (m + 1).to_string())
        .unwrap_or_else(|| "0".to_string()))
}

fn ensure_content_type_override(
    entries: &mut Vec<(String, Vec<u8>)>,
) -> Result<(), DocxCommentsError> {
    let Some(idx) = part_index(entries, CONTENT_TYPES) else {
        return Ok(());
    };
    let ct = String::from_utf8(entries[idx].1.clone())
        .map_err(|e| DocxCommentsError(format!("Not a valid DOCX: {e}")))?;
    if ct.contains("/word/comments.xml") {
        return Ok(());
    }
    let insert_at = ct.rfind("</Types>").ok_or_else(|| {
        DocxCommentsError("Not a valid DOCX: malformed [Content_Types].xml".to_string())
    })?;
    let mut next = ct.clone();
    next.insert_str(
        insert_at,
        &format!("<Override PartName=\"/word/comments.xml\" ContentType=\"{COMMENTS_CT}\"/>"),
    );
    entries[idx].1 = next.into_bytes();
    Ok(())
}

fn ensure_document_rel(entries: &mut Vec<(String, Vec<u8>)>) -> Result<(), DocxCommentsError> {
    let Some(idx) = part_index(entries, DOCUMENT_RELS) else {
        let rels = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
<Relationship Id=\"rId1\" Type=\"{COMMENTS_RELTYPE}\" Target=\"comments.xml\"/>\
</Relationships>"
        );
        entries.push((DOCUMENT_RELS.to_string(), rels.into_bytes()));
        return Ok(());
    };
    let rels = String::from_utf8(entries[idx].1.clone())
        .map_err(|e| DocxCommentsError(format!("Not a valid DOCX: {e}")))?;
    if rels.contains(COMMENTS_RELTYPE) || rels.contains("comments.xml") {
        return Ok(());
    }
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
        DocxCommentsError("Not a valid DOCX: malformed document rels".to_string())
    })?;
    let mut next = rels.clone();
    next.insert_str(
        close,
        &format!(
            "<Relationship Id=\"{rid}\" Type=\"{COMMENTS_RELTYPE}\" Target=\"comments.xml\"/>"
        ),
    );
    entries[idx].1 = next.into_bytes();
    Ok(())
}

/// Create `word/comments.xml` when absent and wire rels + content types.
fn ensure_comments_part(entries: &mut Vec<(String, Vec<u8>)>) -> Result<usize, DocxCommentsError> {
    if let Some(idx) = part_index(entries, COMMENTS_PART) {
        return Ok(idx);
    }
    let xml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
<w:comments xmlns:w=\"{W_NS}\"></w:comments>"
    );
    entries.push((COMMENTS_PART.to_string(), xml.into_bytes()));
    ensure_content_type_override(entries)?;
    ensure_document_rel(entries)?;
    part_index(entries, COMMENTS_PART)
        .ok_or_else(|| DocxCommentsError("Not a valid DOCX: cannot create comments".to_string()))
}

fn append_comment(
    comments_xml: &str,
    cid: &str,
    author: &str,
    initials: &str,
    text: &str,
) -> Result<String, DocxCommentsError> {
    let date = chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string();
    let mut el = format!(
        "<w:comment w:id=\"{}\" w:author=\"{}\"",
        xml_escape(cid),
        xml_escape(author)
    );
    if !initials.is_empty() {
        el.push_str(&format!(" w:initials=\"{}\"", xml_escape(initials)));
    }
    el.push_str(&format!(
        " w:date=\"{}\"><w:p><w:r><w:t xml:space=\"preserve\">{}</w:t></w:r></w:p></w:comment>",
        xml_escape(&date),
        xml_escape(text)
    ));
    if let Some(close) = comments_xml.rfind("</w:comments>") {
        let mut next = comments_xml.to_string();
        next.insert_str(close, &el);
        return Ok(next);
    }
    // Empty self-closing `<w:comments .../>`: expand it.
    let Some(lt) = find_open(comments_xml, 0, "w:comments") else {
        return Err(DocxCommentsError(
            "Not a valid DOCX: malformed comments part".to_string(),
        ));
    };
    let Some((gt, _, _, is_self)) = parse_tag(comments_xml, lt) else {
        return Err(DocxCommentsError(
            "Not a valid DOCX: malformed comments part".to_string(),
        ));
    };
    if !is_self {
        return Err(DocxCommentsError(
            "Not a valid DOCX: malformed comments part".to_string(),
        ));
    }
    let open = comments_xml[lt..gt + 1].trim_end_matches("/>").to_string() + ">";
    Ok(format!("{open}{el}</w:comments>"))
}

/// Split one paragraph so `target` is covered by whole runs, then wrap the
/// covered runs with range markers plus a trailing reference run.
/// Returns the new paragraph XML, or `None` when the target is absent.
fn anchor_paragraph(para: &str, target: &str, cid: &str) -> Option<String> {
    if target.is_empty() {
        return None;
    }
    let full: String = run_spans(para)
        .iter()
        .map(|r| r.text.clone())
        .collect::<String>();
    let Some(start) = full.find(target) else {
        return None;
    };
    let end = start + target.len();
    let runs = run_spans(para);
    let mut pos = 0usize;
    let mut cursor = 0usize;
    let mut new_para = String::new();
    let mut covered: Vec<(usize, usize)> = Vec::new();
    for r in &runs {
        let r_start = pos;
        let r_end = pos + r.text.len();
        pos = r_end;
        if r_end <= start || r_start >= end {
            continue;
        }
        // Overlapping run: split into outside-left / overlap / outside-right.
        let lo = if r_start < start { start - r_start } else { 0 };
        let hi = if r_end > end {
            r.text.len() - (r_end - end)
        } else {
            r.text.len()
        };
        let outside_left = r.text[..lo].to_string();
        let overlap = r.text[lo..hi].to_string();
        let outside_right = r.text[hi..].to_string();
        // Splice the run span.
        let mut piece = String::new();
        if !outside_left.is_empty() {
            piece.push_str(&make_run(&r.open_tag, &r.rpr, &outside_left));
        }
        let cs = new_para.len() + para[cursor..r.start].len() + piece.len();
        let mid_run = make_run(&r.open_tag, &r.rpr, &overlap);
        piece.push_str(&mid_run);
        let ce = new_para.len() + para[cursor..r.start].len() + piece.len();
        covered.push((cs, ce));
        if !outside_right.is_empty() {
            piece.push_str(&make_run(&r.open_tag, &r.rpr, &outside_right));
        }
        // Append inter-run text then the replacement.
        new_para.push_str(&para[cursor..r.start]);
        new_para.push_str(&piece);
        cursor = r.end;
    }
    if covered.is_empty() {
        return None;
    }
    new_para.push_str(&para[cursor..]);
    // Insert markers around the covered span in the new paragraph.
    let first = covered.iter().map(|(s, _)| *s).min().expect("covered");
    let last = covered.iter().map(|(_, e)| *e).max().expect("covered");
    let start_mark = format!("<w:commentRangeStart w:id=\"{}\"/>", xml_escape(cid));
    let end_mark = format!("<w:commentRangeEnd w:id=\"{}\"/>", xml_escape(cid));
    let ref_run = format!(
        "<w:r><w:commentReference w:id=\"{}\"/></w:r>",
        xml_escape(cid)
    );
    let mut out = new_para.clone();
    // Insert from the back so offsets hold.
    let tail = format!("{end_mark}{ref_run}");
    out.insert_str(last, &tail);
    out.insert_str(first, &start_mark);
    Some(out)
}

/// Anchor `target`'s first occurrence across body + headers/footers.
/// Returns the part name that was edited.
fn anchor_target(
    entries: &mut [(String, Vec<u8>)],
    target: &str,
    cid: &str,
) -> Result<String, DocxCommentsError> {
    for name in text_part_names(entries) {
        let Some(idx) = part_index(entries, &name) else {
            continue;
        };
        let xml = String::from_utf8(entries[idx].1.clone())
            .map_err(|e| DocxCommentsError(format!("Not a valid DOCX: {e}")))?;
        let paras = all_paragraph_ranges(&xml);
        for (ps, pe) in paras {
            let para = xml[ps..pe].to_string();
            if !run_spans(&para)
                .iter()
                .map(|r| r.text.clone())
                .collect::<String>()
                .contains(target)
            {
                continue;
            }
            if let Some(next_para) = anchor_paragraph(&para, target, cid) {
                let mut next = xml.clone();
                next.replace_range(ps..pe, &next_para);
                entries[idx].1 = next.into_bytes();
                return Ok(name);
            }
        }
    }
    Err(DocxCommentsError(format!("target not found: {target}")))
}

/// Add a comment anchored to `target`'s first occurrence (XML path).
pub fn add_comment(
    input: &Path,
    output: &Path,
    target: &str,
    text: &str,
    author: &str,
    initials: &str,
) -> Result<AddSummary, DocxCommentsError> {
    let mut entries = read_entries(input)?;
    if part_index(&entries, "word/document.xml").is_none() {
        return Err(DocxCommentsError(
            "Not a valid DOCX: missing word/document.xml".to_string(),
        ));
    }
    let cidx = ensure_comments_part(&mut entries)?;
    let comments_xml = String::from_utf8(entries[cidx].1.clone())
        .map_err(|e| DocxCommentsError(format!("Not a valid DOCX: {e}")))?;
    let cid = next_comment_id(Some(comments_xml.as_str()))?;
    anchor_target(&mut entries, target, &cid)?;
    let comments_xml = String::from_utf8(entries[cidx].1.clone())
        .map_err(|e| DocxCommentsError(format!("Not a valid DOCX: {e}")))?;
    entries[cidx].1 = append_comment(&comments_xml, &cid, author, initials, text)?.into_bytes();
    write_entries(output, &entries)?;
    Ok(AddSummary {
        comment_id: cid,
        anchored_to: target.to_string(),
        native_api: false,
    })
}

// ---------------------------------------------------------------------------
// Deleting: comment element + range markers + reference runs
// ---------------------------------------------------------------------------

fn remove_comment_element(xml: &str, cid: &str) -> (String, bool) {
    let mut out = xml.to_string();
    let mut found = false;
    let mut pos = 0usize;
    while let Some(lt) = find_open(&out, pos, "w:comment") {
        let Some((gt, _, _, is_self)) = parse_tag(&out, lt) else {
            break;
        };
        let open = out[lt..gt + 1].to_string();
        if parse_w_id(&open).as_deref() != Some(cid) {
            pos = gt + 1;
            continue;
        }
        if is_self {
            out.replace_range(lt..gt + 1, "");
            found = true;
            pos = lt;
        } else if let Some(close) = find_close(&out, lt, "w:comment") {
            let end = close + "</w:comment>".len();
            out.replace_range(lt..end, "");
            found = true;
            pos = lt;
        } else {
            break;
        }
    }
    (out, found)
}

fn remove_empty_marks(xml: &str, tag: &str, cid: &str) -> (String, bool) {
    let mut out = xml.to_string();
    let mut found = false;
    let mut pos = 0usize;
    while let Some(lt) = find_open(&out, pos, tag) {
        let Some((gt, _, _, is_self)) = parse_tag(&out, lt) else {
            break;
        };
        let open = out[lt..gt + 1].to_string();
        if parse_w_id(&open).as_deref() != Some(cid) {
            pos = gt + 1;
            continue;
        }
        if is_self {
            out.replace_range(lt..gt + 1, "");
            found = true;
            pos = lt;
        } else if let Some(close) = find_close(&out, lt, tag) {
            let end = close + format!("</{tag}>").len();
            out.replace_range(lt..end, "");
            found = true;
            pos = lt;
        } else {
            break;
        }
    }
    (out, found)
}

/// Remove every `<w:r>` wrapping a matching `w:commentReference`.
fn remove_reference_runs(xml: &str, cid: &str) -> (String, bool) {
    let mut spans: Vec<(usize, usize)> = Vec::new();
    let mut pos = 0usize;
    while let Some(lt) = find_open(xml, pos, "w:r") {
        let Some((gt, _, _, is_self)) = parse_tag(xml, lt) else {
            break;
        };
        if is_self {
            pos = gt + 1;
            continue;
        }
        let Some(close) = find_close(xml, lt, "w:r") else {
            break;
        };
        let end = close + "</w:r>".len();
        let body = &xml[lt..end];
        let mut rpos = 0usize;
        let mut hit = false;
        while let Some(rlt) = find_open(body, rpos, "w:commentReference") {
            let Some((rgt, _, _, _)) = parse_tag(body, rlt) else {
                break;
            };
            let open = body[rlt..rgt + 1].to_string();
            if parse_w_id(&open).as_deref() == Some(cid) {
                hit = true;
                break;
            }
            rpos = rgt + 1;
        }
        if hit {
            spans.push((lt, end));
        }
        pos = end;
    }
    if spans.is_empty() {
        return (xml.to_string(), false);
    }
    let mut out = xml.to_string();
    for (s, e) in spans.iter().rev() {
        out.replace_range(*s..*e, "");
    }
    (out, true)
}

/// Delete a comment and its range markers. Returns `true` when anything was
/// removed (upstream `delete_comment` return).
pub fn delete_comment(input: &Path, output: &Path, cid: &str) -> Result<bool, DocxCommentsError> {
    let mut entries = read_entries(input)?;
    if part_index(&entries, "word/document.xml").is_none() {
        return Err(DocxCommentsError(
            "Not a valid DOCX: missing word/document.xml".to_string(),
        ));
    }
    let mut found = false;
    if let Some(idx) = part_index(&entries, COMMENTS_PART) {
        let xml = String::from_utf8(entries[idx].1.clone())
            .map_err(|e| DocxCommentsError(format!("Not a valid DOCX: {e}")))?;
        let (next, hit) = remove_comment_element(&xml, cid);
        entries[idx].1 = next.into_bytes();
        found = found || hit;
    }
    for name in text_part_names(&entries) {
        let Some(idx) = part_index(&entries, &name) else {
            continue;
        };
        let xml = String::from_utf8(entries[idx].1.clone())
            .map_err(|e| DocxCommentsError(format!("Not a valid DOCX: {e}")))?;
        let (a, fa) = remove_empty_marks(&xml, "w:commentRangeStart", cid);
        let (b, fb) = remove_empty_marks(&a, "w:commentRangeEnd", cid);
        let (c, fc) = remove_reference_runs(&b, cid);
        entries[idx].1 = c.into_bytes();
        found = found || fa || fb || fc;
    }
    write_entries(output, &entries)?;
    Ok(found)
}
