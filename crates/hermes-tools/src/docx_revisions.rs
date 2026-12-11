//! Inspect and resolve tracked changes (`w:ins` / `w:del`) in a `.docx`.
//!
//! PARITY: `skills/productivity/microsoft-office/scripts/docx_revisions.py`
//! @ `a6d60ed` (146 LOC) plus the `iter_part_roots` semantics from
//! `skills/productivity/microsoft-office/scripts/docx_common.py` (body plus
//! every header/footer part, tables included since the whole part XML is
//! scanned).
//!
//! Upstream semantics (module docstring):
//! - `list` returns `{id, author, date, type, text}` per revision, where
//!   `type` is `"insertion"` for `w:ins` and `"deletion"` for `w:del`, and
//!   `text` joins descendant `w:t` (insertions) or `w:delText` (deletions).
//! - accept `w:ins` unwraps (keeps runs); reject `w:ins` removes.
//! - accept `w:del` removes; reject `w:del` renames `w:delText` to `w:t`
//!   and unwraps.
//! - `resolve` counts every matching element (including a nested match
//!   skipped as already detached), mirroring `len(targets)`.
//!
//! PORT SEAMS (documented divergences):
//! - python-docx drives lxml trees; here listing parses with `roxmltree`
//!   (namespace-aware) and resolving rewrites the part XML with targeted
//!   string surgery so untouched bytes are preserved. Real `.docx` files
//!   always use the `w:` prefix; the rewriter matches literal `w:ins` /
//!   `w:del` / `w:delText` tags. A file rebinding the same namespace to a
//!   different prefix would list but not resolve (no such files observed).
//! - Header/footer parts are enumerated as `word/document.xml` plus
//!   `word/header*.xml` / `word/footer*.xml` present in the zip, which is
//!   the on-disk shape of python-docx section header/footer parts.
//! - The zip is rewritten with deflated entries (python-docx also writes
//!   deflated); entry order and names are preserved. Resolving in place
//!   (output == input) is safe: every entry is read before writing.

use std::fs::File;
use std::io::{BufReader, Read, Write};
use std::path::Path;

/// WordprocessingML main namespace.
pub const W_NS: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";

/// Upstream `q(tag)`: `{W}tag`.
pub fn qname(tag: &str) -> String {
    format!("{{{W_NS}}}{tag}")
}

/// Revision kind: `w:ins` vs `w:del`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RevisionType {
    Insertion,
    Deletion,
}

impl RevisionType {
    /// Wire name used in the JSON record (`"insertion"` / `"deletion"`).
    pub fn as_str(&self) -> &'static str {
        match self {
            RevisionType::Insertion => "insertion",
            RevisionType::Deletion => "deletion",
        }
    }
}

/// One tracked change, mirroring upstream `_rev_record`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Revision {
    pub id: Option<String>,
    pub author: Option<String>,
    pub date: Option<String>,
    pub revision_type: RevisionType,
    pub text: String,
}

impl Revision {
    /// JSON shape matching upstream `{"id", "author", "date", "type", "text"}`
    /// (`None` renders as `null`, as `json.dumps` does for Python `None`).
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "id": self.id.clone(),
            "author": self.author.clone(),
            "date": self.date.clone(),
            "type": self.revision_type.as_str(),
            "text": self.text.clone(),
        })
    }
}

/// Failure to read, parse, or rewrite a `.docx` revision set.
#[derive(Debug)]
pub struct DocxRevisionsError(pub String);

impl std::fmt::Display for DocxRevisionsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl std::error::Error for DocxRevisionsError {}

fn is_revision_part(name: &str) -> bool {
    name == "word/document.xml"
        || (name.starts_with("word/header") && name.ends_with(".xml"))
        || (name.starts_with("word/footer") && name.ends_with(".xml"))
}

/// List revisions in one part XML string.
pub fn parse_revisions_xml(xml: &str) -> Result<Vec<Revision>, DocxRevisionsError> {
    let doc = roxmltree::Document::parse(xml)
        .map_err(|e| DocxRevisionsError(format!("Malformed XML: {e}")))?;
    let mut out = Vec::new();
    for node in doc.descendants() {
        if !node.is_element() {
            continue;
        }
        if node.tag_name().namespace() != Some(W_NS) {
            continue;
        }
        let is_ins = node.tag_name().name() == "ins";
        let is_del = node.tag_name().name() == "del";
        if !is_ins && !is_del {
            continue;
        }
        let revision_type = if is_ins {
            RevisionType::Insertion
        } else {
            RevisionType::Deletion
        };
        let want = if is_ins { "t" } else { "delText" };
        let mut text = String::new();
        for t in node.descendants() {
            if t.is_element()
                && t.tag_name().namespace() == Some(W_NS)
                && t.tag_name().name() == want
            {
                if let Some(s) = t.text() {
                    text.push_str(s);
                }
            }
        }
        out.push(Revision {
            id: node.attribute((W_NS, "id")).map(str::to_string),
            author: node.attribute((W_NS, "author")).map(str::to_string),
            date: node.attribute((W_NS, "date")).map(str::to_string),
            revision_type,
            text,
        });
    }
    Ok(out)
}

/// List every `w:ins` / `w:del` revision in body, headers, and footers.
pub fn list_revisions(path: &Path) -> Result<Vec<Revision>, DocxRevisionsError> {
    let file = File::open(path).map_err(|e| DocxRevisionsError(e.to_string()))?;
    let mut zf = zip::ZipArchive::new(BufReader::new(file))
        .map_err(|e| DocxRevisionsError(format!("Not a valid DOCX: {e}")))?;
    let names: Vec<String> = zf.file_names().map(str::to_string).collect();
    let mut parts: Vec<String> = names
        .into_iter()
        .filter(|n| is_revision_part(n.as_str()))
        .collect();
    parts.sort_by(|a, b| {
        let a_body = a.as_str() == "word/document.xml";
        let b_body = b.as_str() == "word/document.xml";
        match (a_body, b_body) {
            (true, false) => std::cmp::Ordering::Less,
            (false, true) => std::cmp::Ordering::Greater,
            _ => a.cmp(b),
        }
    });
    if !parts.iter().any(|n| n.as_str() == "word/document.xml") {
        return Err(DocxRevisionsError(
            "Missing word/document.xml".to_string(),
        ));
    }
    let mut out = Vec::new();
    for name in &parts {
        let mut entry = zf
            .by_name(name.as_str())
            .map_err(|e| DocxRevisionsError(format!("Not a valid DOCX: {e}")))?;
        let mut bytes = Vec::new();
        entry
            .read_to_end(&mut bytes)
            .map_err(|e| DocxRevisionsError(format!("Not a valid DOCX: {e}")))?;
        let xml = String::from_utf8(bytes)
            .map_err(|e| DocxRevisionsError(format!("Not a valid DOCX: {e}")))?;
        out.extend(parse_revisions_xml(&xml)?);
    }
    Ok(out)
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct RawRev {
    start: usize,
    end: usize,
    inner_start: usize,
    inner_end: usize,
    rev_type: RevisionType,
    id: Option<String>,
}

fn parse_w_id(tag: &str) -> Option<String> {
    let mut rest = tag;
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

fn find_revisions(xml: &str) -> Vec<RawRev> {
    struct Open {
        kind: RevisionType,
        start: usize,
        inner_start: usize,
        id: Option<String>,
    }
    let mut stack: Vec<Open> = Vec::new();
    let mut out: Vec<RawRev> = Vec::new();
    let mut i = 0usize;
    while i < xml.len() {
        let rel = match xml[i..].find('<') {
            Some(p) => p,
            None => break,
        };
        let lt = i + rel;
        if xml[lt..].starts_with("<!--") {
            if let Some(end) = xml[lt + 4..].find("-->") {
                i = lt + 4 + end + 3;
                continue;
            }
            break;
        }
        if xml[lt..].starts_with("<![CDATA[") {
            if let Some(end) = xml[lt + 9..].find("]]>") {
                i = lt + 9 + end + 3;
                continue;
            }
            break;
        }
        if xml[lt..].starts_with("<?") || xml[lt..].starts_with("<!") {
            match find_gt(xml, lt + 1) {
                Some(gt) => {
                    i = gt + 1;
                    continue;
                }
                None => break,
            }
        }
        let gt = match find_gt(xml, lt + 1) {
            Some(g) => g,
            None => break,
        };
        let content = &xml[lt + 1..gt];
        let trimmed = content.trim();
        let is_close = trimmed.starts_with('/');
        let is_self = trimmed.ends_with('/');
        let name = if is_close {
            trimmed[1..]
                .trim_start()
                .split(|c: char| c.is_whitespace() || c == '/' || c == '>')
                .next()
                .unwrap_or("")
        } else {
            trimmed
                .split(|c: char| c.is_whitespace() || c == '/' || c == '>')
                .next()
                .unwrap_or("")
        };
        if name == "w:ins" || name == "w:del" {
            let kind = if name == "w:ins" {
                RevisionType::Insertion
            } else {
                RevisionType::Deletion
            };
            if is_close {
                if let Some(open) = stack.last() {
                    if open.kind == kind {
                        let open = stack.pop().expect("checked");
                        out.push(RawRev {
                            start: open.start,
                            end: gt + 1,
                            inner_start: open.inner_start,
                            inner_end: lt,
                            rev_type: kind,
                            id: open.id,
                        });
                    }
                }
            } else if is_self {
                out.push(RawRev {
                    start: lt,
                    end: gt + 1,
                    inner_start: lt,
                    inner_end: lt,
                    rev_type: kind,
                    id: parse_w_id(content),
                });
            } else {
                stack.push(Open {
                    kind,
                    start: lt,
                    inner_start: gt + 1,
                    id: parse_w_id(content),
                });
            }
        }
        i = gt + 1;
    }
    out
}

fn transform_part(xml: &str, accept: bool, rev_id: Option<&str>) -> (String, usize) {
    let all = find_revisions(xml);
    let mut matching: Vec<&RawRev> = all
        .iter()
        .filter(|r| rev_id.map_or(true, |wanted| r.id.as_deref() == Some(wanted)))
        .collect();
    let count = matching.len();
    if count == 0 {
        return (xml.to_string(), 0);
    }
    matching.sort_by(|a, b| a.start.cmp(&b.start).then(a.end.cmp(&b.end)));
    let mut outer: Vec<&RawRev> = Vec::new();
    for r in matching {
        if outer
            .iter()
            .any(|k| k.start <= r.start && r.end <= k.end)
        {
            continue;
        }
        outer.push(r);
    }
    outer.sort_by(|a, b| b.start.cmp(&a.start));
    let mut out = xml.to_string();
    for r in outer {
        let replacement = match (r.rev_type, accept) {
            (RevisionType::Insertion, true) => out[r.inner_start..r.inner_end].to_string(),
            (RevisionType::Insertion, false) => String::new(),
            (RevisionType::Deletion, true) => String::new(),
            (RevisionType::Deletion, false) => {
                let inner = &out[r.inner_start..r.inner_end];
                inner
                    .replace("<w:delText", "<w:t")
                    .replace("</w:delText", "</w:t")
            }
        };
        out.replace_range(r.start..r.end, &replacement);
    }
    (out, count)
}

/// Accept (`accept == true`) or reject (`false`) revisions in a `.docx`.
///
/// `rev_id == None` resolves every revision (upstream `accept-all` /
/// `reject-all`); `Some(id)` resolves only that `w:id` (upstream `accept` /
/// `reject`). Returns the upstream `resolve()` count. A `Some(id)` with no
/// match returns `Ok(0)`; the CLI layer maps that to the
/// `no revision with id ...` error.
pub fn resolve_docx(
    input: &Path,
    output: &Path,
    accept: bool,
    rev_id: Option<&str>,
) -> Result<usize, DocxRevisionsError> {
    let file = File::open(input).map_err(|e| DocxRevisionsError(e.to_string()))?;
    let mut zf = zip::ZipArchive::new(BufReader::new(file))
        .map_err(|e| DocxRevisionsError(format!("Not a valid DOCX: {e}")))?;
    let names: Vec<String> = zf.file_names().map(str::to_string).collect();
    let mut entries: Vec<(String, Vec<u8>)> = Vec::with_capacity(names.len());
    for name in &names {
        let mut entry = zf
            .by_name(name.as_str())
            .map_err(|e| DocxRevisionsError(format!("Not a valid DOCX: {e}")))?;
        let mut buf = Vec::new();
        entry
            .read_to_end(&mut buf)
            .map_err(|e| DocxRevisionsError(format!("Not a valid DOCX: {e}")))?;
        entries.push((name.clone(), buf));
    }
    let mut total = 0usize;
    for (name, bytes) in entries.iter_mut() {
        if !is_revision_part(name.as_str()) {
            continue;
        }
        let xml = String::from_utf8(bytes.clone())
            .map_err(|e| DocxRevisionsError(format!("Not a valid DOCX: {e}")))?;
        let (next, n) = transform_part(&xml, accept, rev_id);
        total += n;
        *bytes = next.into_bytes();
    }
    let out_file = File::create(output).map_err(|e| DocxRevisionsError(e.to_string()))?;
    let mut writer = zip::ZipWriter::new(out_file);
    for (name, bytes) in &entries {
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        writer
            .start_file(name.as_str(), opts)
            .map_err(|e| DocxRevisionsError(format!("Failed to write DOCX: {e}")))?;
        writer
            .write_all(bytes)
            .map_err(|e| DocxRevisionsError(format!("Failed to write DOCX: {e}")))?;
    }
    writer
        .finish()
        .map_err(|e| DocxRevisionsError(format!("Failed to write DOCX: {e}")))?;
    Ok(total)
}
