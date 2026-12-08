//! Fill `{{placeholder}}` tokens in a `.docx` from a JSON mapping.
//!
//! Ported from `skills/productivity/microsoft-office/scripts/docx_template.py`
//! (70 LOC) @ a6d60ed, with run-preserving replacement from
//! `skills/productivity/microsoft-office/scripts/docx_common.py`
//! (`replace_in_paragraph`, `iter_all_paragraphs`). Upstream behavior is
//! pinned by `skills/productivity/microsoft-office/tests/test_docx_skill.py`
//! (`TestTemplate`: fill everywhere incl. split runs, tables, headers and
//! footers, non-ASCII values; strict mode exits 1 with `ok: false`).
//!
//! Tokens match `\{\{\s*([A-Za-z0-9_.-]+)\s*\}\}` and are replaced
//! everywhere: body paragraphs, tables (including nested tables), headers
//! and footers. Run formatting is preserved; tokens split across runs are
//! handled by collapsing the matched runs with the replacement inheriting
//! the formatting of the run where the match starts.
//!
//! Implementation: the `.docx` is a zip; every `word/document.xml`,
//! `word/header*.xml` and `word/footer*.xml` part is rewritten at the
//! `<w:t>` text-node level with all other XML untouched. Available crate
//! dependencies (`zip` with `deflate`, `roxmltree`, `regex`,
//! `serde_json`) cover the whole job, so there is no executor seam: file
//! and in-memory bytes paths are both real.
//!
//! DOCUMENTED DIVERGENCES from the Python scripts:
//! - Token iteration order is sorted, not `set()` order. Results are
//!   identical whenever tokens are disjoint (the normal case).
//! - Replacement values are inserted literally and never re-scanned, so a
//!   value containing `{{token}}` syntax is left as-is. Upstream may
//!   replace it depending on `set()` order.
//! - Cross-run collapse is capped at 10,000 iterations per paragraph
//!   (upstream loops until absent, hanging when the replacement itself
//!   contains the needle).
//! - Directory entries inside the zip are not reproduced (readers do not
//!   require them); file compression methods are preserved; zip comments,
//!   permissions and timestamps are not.
//! - File output is atomic (temp file in the same directory + rename).
//! - JSON values are stringified Python-style: strings as-is, numbers via
//!   their JSON spelling, `true`/`false` as `True`/`False`, `null` as
//!   `None`.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Write};
use std::path::Path;

use once_cell::sync::Lazy;

static TOKEN_RE: Lazy<regex::Regex> = Lazy::new(|| {
    regex::Regex::new(r"\{\{\s*([A-Za-z0-9_.-]+)\s*\}\}").expect("token regex")
});
static PARA_RE: Lazy<regex::Regex> =
    Lazy::new(|| regex::Regex::new(r"(?s)<w:p\b[^>]*?>.*?</w:p\s*>").expect("para regex"));
static T_RE: Lazy<regex::Regex> = Lazy::new(|| {
    regex::Regex::new(r"(?s)<w:t\b([^>]*)>(.*?)</w:t\s*>").expect("text-node regex")
});

/// Maximum cross-run collapse steps per paragraph (fail-closed hang guard).
const MAX_COLLAPSE_STEPS: usize = 10_000;

/// A template part is the body plus every header/footer variant part.
pub fn is_template_part(name: &str) -> bool {
    name == "word/document.xml"
        || (name.starts_with("word/header") && name.ends_with(".xml"))
        || (name.starts_with("word/footer") && name.ends_with(".xml"))
}

/// Sorted distinct token names (`{{ name }}` -> `name`) in plain text.
pub fn token_names_in(text: &str) -> Vec<String> {
    let mut names = BTreeSet::new();
    for cap in TOKEN_RE.captures_iter(text) {
        names.insert(cap[1].to_string());
    }
    names.into_iter().collect()
}

/// Sorted distinct full variant literals (`{{ date }}`) for one token name.
pub fn variant_literals_for(text: &str, name: &str) -> Vec<String> {
    let mut variants = BTreeSet::new();
    for cap in TOKEN_RE.captures_iter(text) {
        if &cap[1] == name {
            variants.insert(cap[0].to_string());
        }
    }
    variants.into_iter().collect()
}

/// Sorted distinct token names remaining in plain text.
pub fn remaining_tokens(text: &str) -> Vec<String> {
    token_names_in(text)
}

/// Fill tokens in one plain-text paragraph. Returns the filled text plus
/// per-token replacement counts. Mirrors the `docx_template.py` main loop
/// without run bookkeeping (the run-level twin is `fill_xml_part`).
pub fn fill_text(
    para_text: &str,
    values: &BTreeMap<String, String>,
) -> (String, BTreeMap<String, u64>) {
    let mut out = para_text.to_string();
    let mut filled = BTreeMap::new();
    for name in token_names_in(para_text) {
        let Some(value) = values.get(&name) else {
            continue;
        };
        for variant in variant_literals_for(&out, &name) {
            if variant.is_empty() || !out.contains(&variant) {
                continue;
            }
            let n = out.matches(variant.as_str()).count() as u64;
            out = out.replace(&variant, value);
            *filled.entry(name.clone()).or_insert(0) += n;
        }
    }
    (out, filled)
}

/// Replace `needle` with `replacement` across run texts, preserving the
/// `docx_common.replace_in_paragraph` strategy: within-run replacements
/// first (formatting fully preserved), then cross-run occurrences collapsed
/// so the replacement lands in the run where the match starts. Returns the
/// number of replacements made.
fn replace_literal_in_run_texts(
    runs: &mut [String],
    needle: &str,
    replacement: &str,
) -> u64 {
    if needle.is_empty() {
        return 0;
    }
    let mut count = 0u64;
    for run in runs.iter_mut() {
        if run.contains(needle) {
            count += run.matches(needle).count() as u64;
            *run = run.replace(needle, replacement);
        }
    }
    let mut steps = 0usize;
    loop {
        let joined: String = runs.concat();
        let Some(start) = joined.find(needle) else {
            break;
        };
        if steps >= MAX_COLLAPSE_STEPS {
            break;
        }
        steps += 1;
        let end = start + needle.len();
        let mut pos = 0usize;
        let mut first: Option<usize> = None;
        for (i, run) in runs.iter().enumerate() {
            let run_start = pos;
            let run_end = pos + run.len();
            pos = run_end;
            if run_end > start && run_start < end && !run.is_empty() {
                if first.is_none() {
                    first = Some(i);
                }
            }
        }
        let Some(first_idx) = first else {
            break;
        };
        // Rebuild: replacement goes into the run where the match starts;
        // matched slices are cut out of every spanned run.
        let mut pos = 0usize;
        for (i, run) in runs.iter_mut().enumerate() {
            let run_start = pos;
            pos += run.len();
            let run_end = pos;
            if run_end <= start || run_start >= end {
                continue;
            }
            let cut_start = start.max(run_start) - run_start;
            let cut_end = end.min(run_end) - run_start;
            let text = std::mem::take(run);
            if i == first_idx {
                run.push_str(&text[..cut_start]);
                run.push_str(replacement);
                run.push_str(&text[cut_end..]);
            } else {
                run.push_str(&text[..cut_start]);
                run.push_str(&text[cut_end..]);
            }
        }
        count += 1;
    }
    count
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

/// Fill every paragraph in one document/header/footer XML part. Returns the
/// rewritten XML; per-token counts accumulate into `filled`.
pub fn fill_xml_part(
    xml: &str,
    values: &BTreeMap<String, String>,
    filled: &mut BTreeMap<String, u64>,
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

fn fill_paragraph_chunk(
    chunk: &str,
    values: &BTreeMap<String, String>,
    filled: &mut BTreeMap<String, u64>,
) -> String {
    let caps: Vec<(String, String)> = T_RE
        .captures_iter(chunk)
        .map(|c| (c[1].to_string(), unescape_xml_text(&c[2])))
        .collect();
    if caps.is_empty() {
        return chunk.to_string();
    }
    let mut runs: Vec<String> = caps.iter().map(|(_, text)| text.clone()).collect();
    let original_joined = runs.concat();
    for name in token_names_in(&original_joined) {
        let Some(value) = values.get(&name) else {
            continue;
        };
        // Variants are recomputed on current text like upstream, which
        // re-reads `para.text` per token after earlier replacements.
        let current = runs.concat();
        for variant in variant_literals_for(&current, &name) {
            let n = replace_literal_in_run_texts(&mut runs, &variant, value);
            if n > 0 {
                *filled.entry(name.clone()).or_insert(0) += n;
            }
        }
    }
    if runs.iter().map(|r| r.as_str()).eq(caps.iter().map(|pair| pair.1.as_str())) {
        return chunk.to_string();
    }
    // Rebuild the chunk with updated text nodes, keeping every open tag
    // and adding xml:space="preserve" where the new text needs it.
    let mut rebuilt = String::with_capacity(chunk.len());
    let mut cursor = 0usize;
    let mut idx = 0usize;
    for t in T_RE.find_iter(chunk) {
        rebuilt.push_str(&chunk[cursor..t.start()]);
        let attrs = T_RE.captures(t.as_str()).expect("re-match")[1].to_string();
        let new_text = &runs[idx];
        idx += 1;
        let mut open = format!("<w:t{attrs}>");
        if needs_preserve(new_text) && !attrs.contains("xml:space") {
            open = format!("<w:t{attrs} xml:space=\"preserve\">");
        }
        rebuilt.push_str(&open);
        rebuilt.push_str(&escape_xml_text(new_text));
        rebuilt.push_str("</w:t>");
        cursor = t.end();
    }
    rebuilt.push_str(&chunk[cursor..]);
    rebuilt
}

/// Collect remaining token names from the text nodes of an XML part.
pub fn remaining_tokens_in_part(xml: &str) -> Vec<String> {
    let mut texts = String::new();
    for t in T_RE.captures_iter(xml) {
        texts.push_str(&unescape_xml_text(&t[2]));
        texts.push('\n');
    }
    let source: &str = if texts.is_empty() { xml } else { texts.as_str() };
    remaining_tokens(source)
}

/// Outcome mirroring the script's JSON payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FillOutcome {
    /// Per-token replacement counts across every processed part.
    pub filled: BTreeMap<String, u64>,
    /// Sorted token names still present after processing.
    pub unfilled_tokens: Vec<String>,
    /// `true` unless `strict` was set and tokens remain.
    pub ok: bool,
}

/// Errors for template loading, parsing, and output writes.
#[derive(Debug, thiserror::Error)]
pub enum DocxTemplateError {
    /// The template file cannot be read.
    #[error("cannot read template {0}: {1}")]
    ReadTemplate(String, #[source] std::io::Error),
    /// The template is not a zip archive.
    #[error("not a valid docx: {0}")]
    NotZip(String),
    /// A required package part is missing or unreadable.
    #[error("missing {0}")]
    MissingPart(String),
    /// A template part is not well-formed XML.
    #[error("malformed XML in {0}: {1}")]
    MalformedXml(String, String),
    /// The values JSON cannot be parsed.
    #[error("cannot parse values {0}: {1}")]
    ValuesParse(String, String),
    /// The output file cannot be written.
    #[error("cannot write output {0}: {1}")]
    WriteOutput(String, #[source] std::io::Error),
}

/// Parse a values JSON object with Python `str()` semantics: strings
/// pass through, numbers keep their JSON spelling, `true`/`false` become
/// `True`/`False`, and `null` becomes `None`.
pub fn parse_values_json(text: &str) -> Result<BTreeMap<String, String>, DocxTemplateError> {
    let err = |detail: String| DocxTemplateError::ValuesParse("values".to_string(), detail);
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
                return Err(DocxTemplateError::ValuesParse(
                    "values".to_string(),
                    format!("value for {key:?} must be a scalar"),
                ));
            }
        };
        out.insert(key.clone(), s);
    }
    Ok(out)
}

/// Fill a `.docx` held in memory. The output bytes are a complete `.docx`;
/// with `strict` set, `ok` is `false` when tokens remain (the file is still
/// produced, matching the script which saves before returning 1).
pub fn fill_docx_bytes(
    template: &[u8],
    values: &BTreeMap<String, String>,
    strict: bool,
) -> Result<(Vec<u8>, FillOutcome), DocxTemplateError> {
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(template))
        .map_err(|e| DocxTemplateError::NotZip(e.to_string()))?;
    let names: Vec<String> = archive.file_names().map(|s| s.to_string()).collect();
    if !names.iter().any(|n| n == "word/document.xml") {
        return Err(DocxTemplateError::MissingPart("word/document.xml".to_string()));
    }
    let mut filled: BTreeMap<String, u64> = BTreeMap::new();
    let mut parts: Vec<(String, Vec<u8>, zip::CompressionMethod)> =
        Vec::with_capacity(names.len());
    for name in &names {
        if name.ends_with('/') {
            continue;
        }
        let mut file = archive
            .by_name(name)
            .map_err(|e| DocxTemplateError::NotZip(format!("{name}: {e}")))?;
        let compression = file.compression();
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)
            .map_err(|e| DocxTemplateError::NotZip(format!("{name}: {e}")))?;
        drop(file);
        if !is_template_part(name) {
            parts.push((name.clone(), bytes, compression));
            continue;
        }
        let xml = String::from_utf8(bytes)
            .map_err(|e| DocxTemplateError::MalformedXml(name.clone(), e.to_string()))?;
        roxmltree::Document::parse(&xml)
            .map_err(|e| DocxTemplateError::MalformedXml(name.clone(), e.to_string()))?;
        let rewritten = fill_xml_part(&xml, values, &mut filled);
        parts.push((name.clone(), rewritten.into_bytes(), compression));
    }
    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, bytes, compression) in &parts {
        let options =
            zip::write::SimpleFileOptions::default().compression_method(*compression);
        writer.start_file(name.as_str(), options).map_err(|e| {
            DocxTemplateError::WriteOutput(
                name.to_string(),
                std::io::Error::other(e.to_string()),
            )
        })?;
        writer.write_all(bytes).map_err(|e| {
            DocxTemplateError::WriteOutput(
                name.to_string(),
                std::io::Error::other(e.to_string()),
            )
        })?;
    }
    let cursor = writer.finish().map_err(|e| {
        DocxTemplateError::WriteOutput(
            "output".to_string(),
            std::io::Error::other(e.to_string()),
        )
    })?;
    let bytes = cursor.into_inner();
    // Remaining tokens come from the rewritten parts, like upstream which
    // re-reads `para.text` after the save.
    let mut remaining = BTreeSet::new();
    for (name, bytes, _) in &parts {
        if !is_template_part(name) {
            continue;
        }
        let xml = String::from_utf8_lossy(bytes);
        for token in remaining_tokens_in_part(&xml) {
            remaining.insert(token);
        }
    }
    let unfilled_tokens: Vec<String> = remaining.into_iter().collect();
    let ok = !(strict && !unfilled_tokens.is_empty());
    Ok((
        bytes,
        FillOutcome {
            filled,
            unfilled_tokens,
            ok,
        },
    ))
}

/// Fill `template_path` with `values`, writing atomically to `output_path`.
pub fn fill_docx_files(
    template_path: &Path,
    values: &BTreeMap<String, String>,
    output_path: &Path,
    strict: bool,
) -> Result<FillOutcome, DocxTemplateError> {
    let template = std::fs::read(template_path)
        .map_err(|e| DocxTemplateError::ReadTemplate(template_path.display().to_string(), e))?;
    let (bytes, outcome) = fill_docx_bytes(&template, values, strict)?;
    if let Some(parent) = output_path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(|e| {
                DocxTemplateError::WriteOutput(output_path.display().to_string(), e)
            })?;
        }
    }
    let tmp = output_path.with_extension("docx.tmp");
    std::fs::write(&tmp, &bytes)
        .map_err(|e| DocxTemplateError::WriteOutput(tmp.display().to_string(), e))?;
    std::fs::rename(&tmp, output_path)
        .map_err(|e| DocxTemplateError::WriteOutput(output_path.display().to_string(), e))?;
    Ok(outcome)
}
