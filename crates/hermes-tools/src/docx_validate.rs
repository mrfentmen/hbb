//! Health-check a `.docx` package and report issues.
//!
//! PARITY: `skills/productivity/microsoft-office/scripts/docx_validate.py`
//! @ `a6d60ed` (156 LOC). Health-check tier, not XSD validation: the file
//! is a readable zip, required parts exist, every `.rels` relationship
//! resolves, `r:id` / `r:embed` / `r:link` references resolve, embedded
//! images are non-empty with known magic bytes, referenced paragraph and
//! run style ids exist in `styles.xml`, and the package opens.
//!
//! PORT SEAMS (documented divergences):
//! - `python-docx` is not a dependency. The final
//!   `python-docx-open-failed` check verifies that `[Content_Types].xml`
//!   and `word/document.xml` parse as XML instead of driving
//!   `python-docx`. A file `python-docx` would reject for non-XML reasons
//!   is out of scope; no such fixture exists upstream.
//! - A malformed `word/document.xml` raises uncaught upstream. Here it is
//!   reported as `python-docx-open-failed` and validation stops, since a
//!   library cannot crash the caller.
//! - A malformed `word/styles.xml` raises uncaught upstream. Here it is
//!   reported as `python-docx-open-failed` and style checks are skipped.
//! - CRC failures surface while reading entries (`corrupt-member` naming
//!   the first unreadable entry); `zip` validates on read, matching the
//!   upstream `testzip` outcome.
//! - `.rels` iteration is sorted for deterministic output. Upstream
//!   iterates a `set`, so issue order there is unspecified; tests compare
//!   code sets, not order.

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{BufReader, Read};
use std::path::Path;

/// WordprocessingML main namespace.
pub const W_NS: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
/// Office relationships namespace for `r:id` / `r:embed` / `r:link`.
pub const R_NS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
/// Package relationships namespace for `.rels` files.
pub const PR_NS: &str = "http://schemas.openxmlformats.org/package/2006/relationships";

/// Known image magic prefixes, in upstream `IMAGE_MAGIC` order.
pub const IMAGE_MAGIC: &[&[u8]] = &[
    b"\x89PNG\r\n\x1a\n",
    b"\xff\xd8\xff",
    b"GIF87a",
    b"GIF89a",
    b"BM",
    b"II*\x00",
    b"MM\x00*",
    b"\x01\x00\x00\x00",
    b"\xd7\xcd\xc6\x9a",
    b"\x01\x00\x09\x00",
    b"<?xml",
    b"<svg",
];

/// Issue severity: `error` fails validation, `warning` does not.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    Error,
    Warning,
}

impl Severity {
    /// Wire string used in the JSON report.
    pub fn as_str(&self) -> &'static str {
        match self {
            Severity::Error => "error",
            Severity::Warning => "warning",
        }
    }
}

/// One reported issue, mirroring upstream `{"severity", "code", "detail"}`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Issue {
    pub severity: Severity,
    pub code: String,
    pub detail: String,
}

impl Issue {
    pub fn new(severity: Severity, code: &str, detail: String) -> Self {
        Self {
            severity,
            code: code.to_string(),
            detail,
        }
    }

    /// JSON shape matching upstream `json.dumps` of the issue dict.
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "severity": self.severity.as_str(),
            "code": self.code,
            "detail": self.detail,
        })
    }
}

/// Validation report, mirroring upstream `{"ok", "issues"}`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    pub ok: bool,
    pub issues: Vec<Issue>,
}

impl Report {
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "ok": self.ok,
            "issues": self.issues.iter().map(Issue::to_json).collect::<Vec<_>>(),
        })
    }
}

/// Whether raw image bytes start with a known magic prefix.
pub fn is_supported_image(data: &[u8]) -> bool {
    IMAGE_MAGIC.iter().any(|m| data.starts_with(m))
}

fn posix_dirname(p: &str) -> &str {
    match p.rfind('/') {
        Some(i) => &p[..i],
        None => "",
    }
}

fn posix_join(a: &str, b: &str) -> String {
    if b.starts_with('/') {
        return b.to_string();
    }
    if a.is_empty() {
        return b.to_string();
    }
    if a.ends_with('/') {
        format!("{a}{b}")
    } else {
        format!("{a}/{b}")
    }
}

fn posix_normpath(p: &str) -> String {
    let absolute = p.starts_with('/');
    let mut stack: Vec<&str> = Vec::new();
    for part in p.split('/') {
        if part.is_empty() || part == "." {
            continue;
        }
        if part == ".." {
            if stack.pop().is_none() && !absolute {
                stack.push("..");
            }
            continue;
        }
        stack.push(part);
    }
    let mut out = stack.join("/");
    if absolute {
        out.insert(0, '/');
    }
    if out.is_empty() {
        return ".".to_string();
    }
    out
}

/// Port of upstream `_rel_target`: resolve a `.rels` target against the
/// source part, returning a zip-internal path without a leading slash.
pub fn rel_target(base_part: &str, target: &str) -> String {
    let base_dir = posix_dirname(base_part);
    let joined = posix_join(base_dir, target);
    posix_normpath(&joined)
        .trim_start_matches('/')
        .to_string()
}

/// Source part owning a `.rels` file, mirroring upstream
/// `normpath(join(dirname(rels_name), ".."))` with `.` mapped to `""`.
fn source_part_for_rels(rels_name: &str) -> String {
    let dir = posix_dirname(rels_name);
    let norm = posix_normpath(&posix_join(dir, ".."));
    if norm == "." {
        String::new()
    } else {
        norm
    }
}

fn push(issues: &mut Vec<Issue>, severity: Severity, code: &str, detail: String) {
    issues.push(Issue::new(severity, code, detail));
}

/// Health-check the `.docx` at `path`, mirroring upstream `validate()`.
pub fn validate(path: &Path) -> Report {
    let mut issues: Vec<Issue> = Vec::new();

    let file = match File::open(path) {
        Ok(f) => f,
        Err(e) => {
            push(&mut issues, Severity::Error, "not-a-zip", e.to_string());
            return Report { ok: false, issues };
        }
    };
    let mut zf = match zip::ZipArchive::new(BufReader::new(file)) {
        Ok(z) => z,
        Err(e) => {
            push(&mut issues, Severity::Error, "not-a-zip", e.to_string());
            return Report { ok: false, issues };
        }
    };

    let names: Vec<String> = zf.file_names().map(str::to_string).collect();
    let name_set: HashSet<&str> = names.iter().map(String::as_str).collect();

    // Read every entry once: the first unreadable entry is `corrupt-member`,
    // matching upstream `testzip` naming the bad member.
    let mut parts: HashMap<String, Vec<u8>> = HashMap::new();
    let mut corrupt: Option<String> = None;
    for name in &names {
        let mut entry = match zf.by_name(name.as_str()) {
            Ok(e) => e,
            Err(_) => {
                if corrupt.is_none() {
                    corrupt = Some(name.clone());
                }
                continue;
            }
        };
        let mut buf = Vec::new();
        match entry.read_to_end(&mut buf) {
            Ok(()) => {
                parts.insert(name.clone(), buf);
            }
            Err(_) => {
                if corrupt.is_none() {
                    corrupt = Some(name.clone());
                }
            }
        }
    }
    if let Some(bad) = corrupt {
        push(
            &mut issues,
            Severity::Error,
            "corrupt-member",
            format!("CRC check failed: {bad}"),
        );
    }

    for required in ["[Content_Types].xml", "word/document.xml"] {
        if !name_set.contains(required) {
            push(
                &mut issues,
                Severity::Error,
                "missing-part",
                format!("required part absent: {required}"),
            );
        }
    }
    if issues.iter().any(|i| i.severity == Severity::Error) {
        return Report { ok: false, issues };
    }

    // Every relationship in every `.rels` file resolves to a package part.
    // External targets are recorded but skipped, matching upstream.
    let mut rels_names: Vec<&str> = names.iter().map(String::as_str).filter(|n| n.ends_with(".rels")).collect();
    rels_names.sort();
    let mut rel_ids_by_source: HashMap<String, HashMap<String, String>> = HashMap::new();
    for rels_name in rels_names {
        let data = match parts.get(rels_name) {
            Some(d) => d.clone(),
            None => continue,
        };
        let xml = match String::from_utf8(data) {
            Ok(s) => s,
            Err(e) => {
                push(
                    &mut issues,
                    Severity::Error,
                    "bad-rels-xml",
                    format!("{rels_name}: {e}"),
                );
                continue;
            }
        };
        let doc = match roxmltree::Document::parse(&xml) {
            Ok(d) => d,
            Err(e) => {
                push(
                    &mut issues,
                    Severity::Error,
                    "bad-rels-xml",
                    format!("{rels_name}: {e}"),
                );
                continue;
            }
        };
        let source_part = source_part_for_rels(rels_name);
        let mut ids: HashMap<String, String> = HashMap::new();
        for node in doc.descendants().filter(|n| n.is_element()) {
            if node.tag_name().namespace() != Some(PR_NS) {
                continue;
            }
            if node.tag_name().name() != "Relationship" {
                continue;
            }
            let rid = node.attribute("Id").unwrap_or("").to_string();
            let target = node.attribute("Target").unwrap_or("").to_string();
            let mode = node.attribute("TargetMode").unwrap_or("Internal");
            ids.insert(rid.clone(), target.clone());
            if mode == "External" {
                continue;
            }
            let base = if source_part.is_empty() {
                "x".to_string()
            } else {
                format!("{source_part}/x")
            };
            let resolved = rel_target(&base, &target);
            if !name_set.contains(resolved.as_str()) {
                push(
                    &mut issues,
                    Severity::Error,
                    "dangling-rel",
                    format!("{rels_name}: {rid} -> {target} (missing part)"),
                );
            }
        }
        let key = if source_part.is_empty() {
            "_package".to_string()
        } else {
            source_part
        };
        rel_ids_by_source.insert(key, ids);
    }

    // `r:id` / `r:embed` / `r:link` references resolve to relationships.
    let doc_bytes = match parts.get("word/document.xml") {
        Some(b) => b.clone(),
        None => {
            return Report { ok: false, issues };
        }
    };
    let doc_xml = match String::from_utf8(doc_bytes) {
        Ok(s) => s,
        Err(e) => {
            push(
                &mut issues,
                Severity::Error,
                "python-docx-open-failed",
                format!("word/document.xml: {e}"),
            );
            return Report { ok: false, issues };
        }
    };
    let doc = match roxmltree::Document::parse(&doc_xml) {
        Ok(d) => d,
        Err(e) => {
            push(
                &mut issues,
                Severity::Error,
                "python-docx-open-failed",
                format!("word/document.xml: {e}"),
            );
            return Report { ok: false, issues };
        }
    };
    let empty_rels: HashMap<String, String> = HashMap::new();
    let doc_rels = rel_ids_by_source.get("word").unwrap_or(&empty_rels);
    for el in doc.descendants().filter(|n| n.is_element()) {
        for attr in ["id", "embed", "link"] {
            if let Some(rid) = el.attribute((R_NS, attr)) {
                if !doc_rels.contains_key(rid) {
                    push(
                        &mut issues,
                        Severity::Error,
                        "unresolved-reference",
                        format!("document.xml references {rid} with no relationship"),
                    );
                }
            }
        }
    }

    // Embedded images are non-empty with known magic bytes.
    let mut media_names: Vec<&String> = parts.keys().filter(|n| n.starts_with("word/media/")).collect();
    media_names.sort();
    for name in media_names {
        let data = &parts[name.as_str()];
        if data.is_empty() {
            push(
                &mut issues,
                Severity::Error,
                "empty-image",
                name.to_string(),
            );
        } else if !is_supported_image(data) {
            push(
                &mut issues,
                Severity::Warning,
                "unknown-image-format",
                format!("{name}: unrecognized magic bytes"),
            );
        }
    }

    // Referenced paragraph and run style ids exist in `styles.xml`.
    if name_set.contains("word/styles.xml") {
        let styles_bytes = parts["word/styles.xml"].clone();
        let styles_xml = match String::from_utf8(styles_bytes) {
            Ok(s) => s,
            Err(e) => {
                push(
                    &mut issues,
                    Severity::Error,
                    "python-docx-open-failed",
                    format!("word/styles.xml: {e}"),
                );
                let ok = !issues.iter().any(|i| i.severity == Severity::Error);
                return Report { ok, issues };
            }
        };
        match roxmltree::Document::parse(&styles_xml) {
            Ok(styles_doc) => {
                let mut defined: HashSet<String> = HashSet::new();
                for s in styles_doc.descendants().filter(|n| n.is_element()) {
                    if s.tag_name().namespace() != Some(W_NS) {
                        continue;
                    }
                    if s.tag_name().name() != "style" {
                        continue;
                    }
                    if let Some(id) = s.attribute((W_NS, "styleId")) {
                        defined.insert(id.to_string());
                    }
                }
                for el in doc.descendants().filter(|n| n.is_element()) {
                    if el.tag_name().namespace() != Some(W_NS) {
                        continue;
                    }
                    let want = match el.tag_name().name() {
                        "pStyle" | "rStyle" | "tblStyle" => true,
                        _ => false,
                    };
                    if !want {
                        continue;
                    }
                    if let Some(sid) = el.attribute((W_NS, "val")) {
                        if !defined.contains(sid) {
                            push(
                                &mut issues,
                                Severity::Error,
                                "missing-style",
                                format!("style id referenced but not defined: {sid}"),
                            );
                        }
                    }
                }
            }
            Err(e) => {
                push(
                    &mut issues,
                    Severity::Error,
                    "python-docx-open-failed",
                    format!("word/styles.xml: {e}"),
                );
            }
        }
    } else {
        for el in doc.descendants().filter(|n| n.is_element()) {
            if el.tag_name().namespace() != Some(W_NS) {
                continue;
            }
            let want = match el.tag_name().name() {
                "pStyle" | "rStyle" | "tblStyle" => true,
                _ => false,
            };
            if !want {
                continue;
            }
            if let Some(sid) = el.attribute((W_NS, "val")) {
                push(
                    &mut issues,
                    Severity::Error,
                    "missing-style",
                    format!("style id referenced but not defined: {sid}"),
                );
            }
        }
    }

    // `python-docx` open seam: the package parses as XML here.
    match parts.get("[Content_Types].xml") {
        Some(bytes) => match String::from_utf8(bytes.clone()) {
            Ok(text) => {
                if roxmltree::Document::parse(&text).is_err() {
                    push(
                        &mut issues,
                        Severity::Error,
                        "python-docx-open-failed",
                        "[Content_Types].xml does not parse as XML".to_string(),
                    );
                }
            }
            Err(e) => {
                push(
                    &mut issues,
                    Severity::Error,
                    "python-docx-open-failed",
                    format!("[Content_Types].xml: {e}"),
                );
            }
        },
        None => {
            push(
                &mut issues,
                Severity::Error,
                "python-docx-open-failed",
                "missing [Content_Types].xml".to_string(),
            );
        }
    }

    let ok = !issues.iter().any(|i| i.severity == Severity::Error);
    Report { ok, issues }
}
