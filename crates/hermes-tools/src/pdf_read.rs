//! Read a PDF: per-page text, tables, metadata, or form fields, as JSON values.
//!
//! PARITY: `skills/productivity/pdf/scripts/pdf_read.py` @ a6d60ed
//! (153 LOC, whole module).
//!
//! The four upstream modes map to [`read_text`], [`read_tables`],
//! [`read_meta`], and [`read_fields`]. Each returns an ordered JSON value
//! with the same keys and value shapes as the script's `json.dump` payload:
//! text `{"page_count", "pages"}`, tables `{"table_count", "tables",
//! "csv_files"?}`, meta `{"encrypted", "page_count", "metadata", "pages",
//! "likely_scanned_pages", "note"?}` (or `{"encrypted", "note"}` when the
//! input is encrypted), fields `{"field_count", "fields"}`. [`ReadRequest`]
//! mirrors the `argparse` surface (`--text/--tables/--meta/--fields`,
//! `--csv-dir`, `--password`); [`dump_result`] renders the stdout payload
//! (`indent=2`, trailing newline, raw UTF-8 like `ensure_ascii=False`).
//!
//! PORT SEAMS (documented divergences):
//! - Upstream reads through `pypdf`/`pdfplumber` and exits `2` when they are
//!   missing. This port needs no third-party PDF library: a minimal
//!   std-only parser (xref table plus an object-scan fallback, indirect
//!   references, `/FlateDecode` via the built-in RFC 1951 inflate below,
//!   literal/hex/`UTF-16BE` strings) reads the same bytes, so there is no
//!   missing-dependency arm. [`EXIT_MISSING_DEPENDENCY`] keeps the upstream
//!   exit number for the CLI contract only.
//! - Encrypted files (`/Encrypt` in the trailer) cannot be decrypted here:
//!   PDF password auth needs cipher backends outside this crate's
//!   dependency set. `read_meta` returns the same `{"encrypted": true,
//!   "note"}` arm upstream returns without a usable password,
//!   `read_fields` fails with the exact upstream stderr text (exit `3`),
//!   and text/tables fail with [`ReadError::Encrypted`] (exit `1`, where
//!   upstream lets the `pdfplumber` traceback surface).
//! - Text comes from content-stream `Tj`/`TJ`/`'`/`"` shows positioned by
//!   `Tm`/`Td`/`TD`/`T*`/`cm`. Glyph widths, marked-content `ActualText`,
//!   and encoding differences (`/Differences`, multi-byte CMaps beyond
//!   UTF-16BE) are not resolved: the bytes decode as UTF-16BE when marked,
//!   else PDFDocEncoding (Latin-1 superset).
//! - Tables are text-gap clusters (lines split on wide fragment gaps,
//!   consecutive multi-cell lines with equal widths form a table), not
//!   `pdfplumber`'s ruling-line analysis. Empty cells decode as `""`
//!   (upstream emits `null` for truly empty cells).
//! - `likely_scanned_pages` marks pages with no text layer whose resources
//!   carry an image XObject (`/Subtype /Image`).
//! - Button-field `options` mirror `pypdf`'s appearance states: `/AP /N`
//!   keys when present, else `["/Off", <on>]` with `<on>` from `/V` (or
//!   `"/Yes"`), which yields upstream's `["/Off", "/Yes"]` for checkboxes.
//! - Only `/FlateDecode` (zlib or raw; the Adler-32 trailer is not
//!   verified) and `/ASCIIHexDecode` stream filters decode; other filters
//!   leave that stream's text empty. CSV uses
//!   `"\r\n"` row ends and minimal quoting like Python's `csv` module.

use std::collections::BTreeMap;
use std::path::Path;

use serde_json::{Map, Value};

/// Upstream exit code when the PDF libraries cannot be imported. No arm of
/// this port exits with it (the parser is std-only); kept for the contract.
pub const EXIT_MISSING_DEPENDENCY: i32 = 2;
/// Upstream exit code when `--fields` meets an encrypted file.
pub const EXIT_ENCRYPTED_FIELDS: i32 = 3;
/// Upstream stderr text for `--fields` on an encrypted file, word-for-word.
pub const ENCRYPTED_FIELDS_MESSAGE: &str = "File is encrypted; pass --password.";
/// Upstream `read_meta` note for encrypted input, word-for-word.
pub const ENCRYPTED_META_NOTE: &str =
    "Provide --password to read metadata of an encrypted file.";
/// Upstream scanned-page note, word-for-word.
pub const SCANNED_NOTE: &str = "Image-only pages detected: no text layer to extract. Use the references/ocr-extraction.md in this skill for OCR.";

/// Upstream `FIELD_TYPES`: `/Tx` text, `/Btn` button, `/Ch` choice,
/// `/Sig` signature. Missing `/FT` stringifies to `"None"` (as in pypdf);
/// any other raw name keeps its leading slash.
pub fn field_type_name(ft: Option<&str>) -> String {
    match ft {
        Some("Tx") => "text".to_string(),
        Some("Btn") => "button".to_string(),
        Some("Ch") => "choice".to_string(),
        Some("Sig") => "signature".to_string(),
        Some(other) => format!("/{other}"),
        None => "None".to_string(),
    }
}

/// Failure modes with upstream exit codes.
#[derive(Debug, thiserror::Error)]
pub enum ReadError {
    /// Filesystem failure reading the PDF or writing CSVs.
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    /// Input is a malformed (or unsupported-shape) PDF.
    #[error("invalid pdf: {0}")]
    InvalidPdf(String),
    /// Stream filter or object shape beyond the std-only parser.
    #[error("unsupported pdf feature: {0}")]
    Unsupported(String),
    /// Text/tables requested from an encrypted file (upstream: traceback).
    #[error("Error: file is encrypted; pass --password.")]
    Encrypted,
    /// `--fields` on an encrypted file (upstream stderr, exit 3).
    #[error("{}", ENCRYPTED_FIELDS_MESSAGE)]
    EncryptedFields,
}

impl ReadError {
    /// Upstream process exit code for this failure.
    pub fn exit_code(&self) -> i32 {
        match self {
            ReadError::EncryptedFields => EXIT_ENCRYPTED_FIELDS,
            _ => 1,
        }
    }
}

/// Upstream CLI mode (`--text` / `--tables` / `--meta` / `--fields`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadMode {
    Text,
    Tables,
    Meta,
    Fields,
}

/// Upstream `argparse` surface as data: input path, exactly one mode,
/// optional `--csv-dir` (tables only) and `--password`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadRequest {
    pub pdf: String,
    pub mode: ReadMode,
    pub csv_dir: Option<String>,
    pub password: Option<String>,
}

impl ReadRequest {
    pub fn new(pdf: impl Into<String>, mode: ReadMode) -> Self {
        Self {
            pdf: pdf.into(),
            mode,
            csv_dir: None,
            password: None,
        }
    }
}

/// Run one request from bytes: dispatch the mode, write CSVs for tables when
/// `csv_dir` is set, and return the stdout-equivalent JSON value.
pub fn run_request_bytes(
    req: &ReadRequest,
    data: &[u8],
) -> Result<(Value, Vec<String>), ReadError> {
    match req.mode {
        ReadMode::Text => Ok((read_text(data, req.password.as_deref())?.to_json(), vec![])),
        ReadMode::Tables => {
            let result = read_tables(data, req.password.as_deref())?;
            let mut written = Vec::new();
            if let Some(dir) = req.csv_dir.as_deref() {
                written = write_table_csvs(&result.tables, dir)?;
            }
            Ok((result.to_json(req.csv_dir.is_some(), written.clone()), written))
        }
        ReadMode::Meta => Ok((read_meta(data, req.password.as_deref())?.to_json(), vec![])),
        ReadMode::Fields => Ok((
            read_fields(data, req.password.as_deref())?.to_json(),
            vec![],
        )),
    }
}

/// Run one request from a file on disk.
pub fn run_request(req: &ReadRequest) -> Result<(Value, Vec<String>), ReadError> {
    let data = std::fs::read(&req.pdf).map_err(ReadError::Io)?;
    run_request_bytes(req, &data)
}

/// Render the stdout payload like upstream `json.dump(indent=2)` + `print`.
pub fn dump_result(value: &Value) -> String {
    let mut out = serde_json::to_string_pretty(value).expect("result JSON serializes");
    out.push('\n');
    out
}

// ---------------------------------------------------------------- results

/// Upstream `read_text` payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextResult {
    pub page_count: usize,
    pub pages: Vec<String>,
}

impl TextResult {
    pub fn to_json(&self) -> Value {
        let mut map = Map::with_capacity(2);
        map.insert("page_count".to_string(), Value::from(self.page_count));
        map.insert(
            "pages".to_string(),
            Value::Array(self.pages.iter().map(|p| Value::from(p.clone())).collect()),
        );
        Value::Object(map)
    }
}

/// One table: 1-based page, 0-based index, row/column cell strings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PdfTable {
    pub page: usize,
    pub index: usize,
    pub rows: Vec<Vec<String>>,
}

/// Upstream `read_tables` payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TablesResult {
    pub tables: Vec<PdfTable>,
}

impl TablesResult {
    pub fn table_count(&self) -> usize {
        self.tables.len()
    }

    pub fn to_json(&self, with_csv: bool, csv_files: Vec<String>) -> Value {
        let mut map = Map::with_capacity(3);
        map.insert("table_count".to_string(), Value::from(self.tables.len()));
        map.insert(
            "tables".to_string(),
            Value::Array(
                self.tables
                    .iter()
                    .map(|t| {
                        let mut m = Map::with_capacity(3);
                        m.insert("page".to_string(), Value::from(t.page));
                        m.insert("index".to_string(), Value::from(t.index));
                        m.insert(
                            "rows".to_string(),
                            Value::Array(
                                t.rows
                                    .iter()
                                    .map(|r| {
                                        Value::Array(
                                            r.iter().map(|c| Value::from(c.clone())).collect(),
                                        )
                                    })
                                    .collect(),
                            ),
                        );
                        Value::Object(m)
                    })
                    .collect(),
            ),
        );
        if with_csv {
            map.insert(
                "csv_files".to_string(),
                Value::Array(csv_files.into_iter().map(Value::from).collect()),
            );
        }
        Value::Object(map)
    }
}

/// One page's size/rotation row of the meta payload.
#[derive(Debug, Clone, PartialEq)]
pub struct PageInfo {
    pub page: usize,
    pub width: f64,
    pub height: f64,
    pub rotation: i64,
}

/// Upstream `read_meta` payload.
#[derive(Debug, Clone, PartialEq)]
pub enum MetaResult {
    Encrypted,
    Open {
        page_count: usize,
        metadata: Vec<(String, String)>,
        pages: Vec<PageInfo>,
        likely_scanned_pages: Vec<usize>,
    },
}

impl MetaResult {
    pub fn to_json(&self) -> Value {
        match self {
            MetaResult::Encrypted => {
                let mut map = Map::with_capacity(2);
                map.insert("encrypted".to_string(), Value::Bool(true));
                map.insert("note".to_string(), Value::from(ENCRYPTED_META_NOTE));
                Value::Object(map)
            }
            MetaResult::Open {
                page_count,
                metadata,
                pages,
                likely_scanned_pages,
            } => {
                let mut map = Map::with_capacity(6);
                map.insert("encrypted".to_string(), Value::Bool(false));
                map.insert("page_count".to_string(), Value::from(*page_count));
                let mut meta = Map::with_capacity(metadata.len());
                for (k, v) in metadata {
                    meta.insert(k.clone(), Value::from(v.clone()));
                }
                map.insert("metadata".to_string(), Value::Object(meta));
                map.insert(
                    "pages".to_string(),
                    Value::Array(
                        pages
                            .iter()
                            .map(|p| {
                                let mut m = Map::with_capacity(4);
                                m.insert("page".to_string(), Value::from(p.page));
                                m.insert("width".to_string(), Value::from(p.width));
                                m.insert("height".to_string(), Value::from(p.height));
                                m.insert("rotation".to_string(), Value::from(p.rotation));
                                Value::Object(m)
                            })
                            .collect(),
                    ),
                );
                map.insert(
                    "likely_scanned_pages".to_string(),
                    Value::Array(
                        likely_scanned_pages
                            .iter()
                            .map(|p| Value::from(*p))
                            .collect(),
                    ),
                );
                if !likely_scanned_pages.is_empty() {
                    map.insert("note".to_string(), Value::from(SCANNED_NOTE));
                }
                Value::Object(map)
            }
        }
    }
}

/// One AcroForm field entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldInfo {
    pub field_type: String,
    pub value: Option<String>,
    pub options: Option<Vec<String>>,
}

/// Upstream `read_fields` payload (insertion-ordered by field name).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldsResult {
    pub fields: Vec<(String, FieldInfo)>,
}

impl FieldsResult {
    pub fn field_count(&self) -> usize {
        self.fields.len()
    }

    pub fn to_json(&self) -> Value {
        let mut map = Map::with_capacity(2);
        map.insert("field_count".to_string(), Value::from(self.fields.len()));
        let mut fields = Map::with_capacity(self.fields.len());
        for (name, info) in &self.fields {
            let mut m = Map::with_capacity(3);
            m.insert("type".to_string(), Value::from(info.field_type.clone()));
            m.insert(
                "value".to_string(),
                info.value.clone().map(Value::from).unwrap_or(Value::Null),
            );
            if let Some(options) = &info.options {
                m.insert(
                    "options".to_string(),
                    Value::Array(options.iter().map(|o| Value::from(o.clone())).collect()),
                );
            }
            fields.insert(name.clone(), Value::Object(m));
        }
        map.insert("fields".to_string(), Value::Object(fields));
        Value::Object(map)
    }
}

// ---------------------------------------------------------------- entry points

/// Upstream `read_text`: per-page text of an unencrypted PDF.
pub fn read_text(data: &[u8], _password: Option<&str>) -> Result<TextResult, ReadError> {
    let doc = PdfDoc::parse(data)?;
    if doc.encrypted {
        return Err(ReadError::Encrypted);
    }
    let mut pages = Vec::with_capacity(doc.pages.len());
    for page in &doc.pages {
        pages.push(page_text(page));
    }
    Ok(TextResult {
        page_count: pages.len(),
        pages,
    })
}

/// Read per-page text from a file.
pub fn read_text_file(path: &Path, password: Option<&str>) -> Result<TextResult, ReadError> {
    let data = std::fs::read(path).map_err(ReadError::Io)?;
    read_text(&data, password)
}

/// Upstream `read_tables`: tables as row/column strings (CSV writing is the
/// separate [`write_table_csvs`], mirroring the `--csv-dir` branch).
pub fn read_tables(data: &[u8], _password: Option<&str>) -> Result<TablesResult, ReadError> {
    let doc = PdfDoc::parse(data)?;
    if doc.encrypted {
        return Err(ReadError::Encrypted);
    }
    let mut tables = Vec::new();
    for (idx, page) in doc.pages.iter().enumerate() {
        for (tidx, rows) in extract_tables(page).into_iter().enumerate() {
            tables.push(PdfTable {
                page: idx + 1,
                index: tidx,
                rows,
            });
        }
    }
    Ok(TablesResult { tables })
}

/// Read tables from a file.
pub fn read_tables_file(
    path: &Path,
    password: Option<&str>,
) -> Result<TablesResult, ReadError> {
    let data = std::fs::read(path).map_err(ReadError::Io)?;
    read_tables(&data, password)
}

/// Quote one CSV cell like Python's `csv` QUOTE_MINIMAL.
pub fn csv_cell(cell: &str) -> String {
    if cell.contains(['"', ',', '\n', '\r']) {
        format!("\"{}\"", cell.replace('"', "\"\""))
    } else {
        cell.to_string()
    }
}

/// Upstream `--csv-dir` branch: write `page{p}_table{i}.csv` per table,
/// creating the directory, and return the written paths in order.
pub fn write_table_csvs(tables: &[PdfTable], csv_dir: &str) -> Result<Vec<String>, ReadError> {
    std::fs::create_dir_all(csv_dir).map_err(ReadError::Io)?;
    let mut written = Vec::with_capacity(tables.len());
    for table in tables {
        let name = format!("page{}_table{}.csv", table.page, table.index);
        let path = Path::new(csv_dir).join(&name);
        let mut out = String::new();
        for row in &table.rows {
            let line: Vec<String> = row.iter().map(|c| csv_cell(c)).collect();
            out.push_str(&line.join(","));
            out.push_str("\r\n");
        }
        std::fs::write(&path, out.as_bytes()).map_err(ReadError::Io)?;
        written.push(path.to_string_lossy().into_owned());
    }
    Ok(written)
}

/// Upstream `read_meta`: encryption flag/note, page count, info-dict
/// metadata, page sizes, and the image-only-page heuristic.
pub fn read_meta(data: &[u8], _password: Option<&str>) -> Result<MetaResult, ReadError> {
    let doc = PdfDoc::parse(data)?;
    if doc.encrypted {
        return Ok(MetaResult::Encrypted);
    }
    let mut pages = Vec::with_capacity(doc.pages.len());
    let mut likely_scanned_pages = Vec::new();
    for (idx, page) in doc.pages.iter().enumerate() {
        let text = page_text(page);
        if text.trim().is_empty() && page.has_image {
            likely_scanned_pages.push(idx + 1);
        }
        pages.push(PageInfo {
            page: idx + 1,
            width: page.width,
            height: page.height,
            rotation: page.rotation,
        });
    }
    Ok(MetaResult::Open {
        page_count: pages.len(),
        metadata: doc.metadata,
        pages,
        likely_scanned_pages,
    })
}

/// Read metadata from a file.
pub fn read_meta_file(path: &Path, password: Option<&str>) -> Result<MetaResult, ReadError> {
    let data = std::fs::read(path).map_err(ReadError::Io)?;
    read_meta(&data, password)
}

/// Upstream `read_fields`: AcroForm fields with types, values, and options.
pub fn read_fields(data: &[u8], _password: Option<&str>) -> Result<FieldsResult, ReadError> {
    let doc = PdfDoc::parse(data)?;
    if doc.encrypted {
        return Err(ReadError::EncryptedFields);
    }
    Ok(FieldsResult {
        fields: doc.fields,
    })
}

/// Read form fields from a file.
pub fn read_fields_file(path: &Path, password: Option<&str>) -> Result<FieldsResult, ReadError> {
    let data = std::fs::read(path).map_err(ReadError::Io)?;
    read_fields(&data, password)
}

// ---------------------------------------------------------------- document model

struct PageData {
    width: f64,
    height: f64,
    rotation: i64,
    has_image: bool,
    frags: Vec<Frag>,
}

struct PdfDoc {
    encrypted: bool,
    metadata: Vec<(String, String)>,
    pages: Vec<PageData>,
    fields: Vec<(String, FieldInfo)>,
}

impl PdfDoc {
    fn parse(data: &[u8]) -> Result<PdfDoc, ReadError> {
        if !is_pdf(data) {
            return Err(ReadError::InvalidPdf("missing %PDF- header".to_string()));
        }
        let xref = XRef::build(data);
        let loader = Loader { data, xref };
        let trailer = loader.trailer()?;
        let encrypted = trailer.contains_key("Encrypt");
        if encrypted {
            // Password auth is out of scope (see PORT SEAMS); every mode
            // takes the encrypted arm upstream takes without a password.
            return Ok(PdfDoc {
                encrypted: true,
                metadata: Vec::new(),
                pages: Vec::new(),
                fields: Vec::new(),
            });
        }
        let root = loader.resolve_dict(
            trailer
                .get("Root")
                .ok_or_else(|| ReadError::InvalidPdf("trailer has no /Root".to_string()))?,
        )?;
        let metadata = loader.info_metadata(&trailer)?;
        let mut pages = Vec::new();
        let pages_ref = root
            .get("Pages")
            .ok_or_else(|| ReadError::InvalidPdf("catalog has no /Pages".to_string()))?;
        loader.walk_pages(pages_ref, &Inherit::default(), &mut pages)?;
        let fields = loader.acro_fields(&root)?;
        Ok(PdfDoc {
            encrypted: false,
            metadata,
            pages,
            fields,
        })
    }
}

fn is_pdf(data: &[u8]) -> bool {
    data.len() >= 5 && data[0..5] == b"%PDF-"[..]
}

#[derive(Debug, Clone, Default)]
struct Inherit {
    media: Option<[f64; 4]>,
    rotate: Option<i64>,
    resources: Option<Pv>,
}

// ---------------------------------------------------------------- PDF values

#[derive(Debug, Clone, PartialEq)]
enum Pv {
    Null,
    Bool(bool),
    Num(f64),
    Name(String),
    Str(Vec<u8>),
    Arr(Vec<Pv>),
    Dict(BTreeMap<String, Pv>),
    Ref(u32, u32),
}

#[derive(Debug, Clone)]
enum Obj {
    Val(Pv),
    Stream { dict: BTreeMap<String, Pv>, data: Vec<u8> },
}

struct XRef {
    /// (object number, generation) -> body start offset.
    offsets: BTreeMap<(u32, u32), usize>,
    trailer_pos: Option<usize>,
}

impl XRef {
    fn build(data: &[u8]) -> XRef {
        let mut offsets: BTreeMap<(u32, u32), usize> = BTreeMap::new();
        let mut trailer_pos = None;
        // Merge every xref section (incremental updates win by file order).
        for pos in find_all(data, b"xref") {
            if let Some((entries, tpos)) = parse_xref_at(data, pos) {
                for (key, off) in entries {
                    offsets.insert(key, off);
                }
                trailer_pos = Some(tpos);
            }
        }
        if offsets.is_empty() {
            // No xref table: scan for `N G obj` occurrences directly.
            for (num, gen, start) in scan_objects(data) {
                offsets.entry((num, gen)).or_insert(start);
            }
            // Last `trailer` dict wins.
            let mut positions = find_all(data, b"trailer");
            if let Some(pos) = positions.pop() {
                trailer_pos = Some(pos + b"trailer".len());
            }
        }
        XRef {
            offsets,
            trailer_pos,
        }
    }
}

fn find_all(data: &[u8], needle: &[u8]) -> Vec<usize> {
    let mut out = Vec::new();
    if needle.is_empty() || data.len() < needle.len() {
        return out;
    }
    let mut i = 0;
    while i + needle.len() <= data.len() {
        if &data[i..i + needle.len()] == needle {
            // `xref`/`trailer` must start at a token boundary-ish position:
            // preceded by whitespace (or file start for xref).
            let ok = match needle {
                b"xref" => {
                    i == 0
                        || matches!(data[i - 1], b'\r' | b'\n' | b' ' | b'\t' | 12)
                }
                _ => true,
            };
            if ok {
                out.push(i);
            }
            i += needle.len();
        } else {
            i += 1;
        }
    }
    out
}

fn parse_xref_at(data: &[u8], pos: usize) -> Option<(Vec<((u32, u32), usize)>, usize)> {
    let mut p = pos + b"xref".len();
    let mut entries = Vec::new();
    loop {
        skip_ws_comments(data, &mut p);
        if p + 7 <= data.len() && &data[p..p + 7] == b"trailer" {
            return Some((entries, p + 7));
        }
        let start = parse_u32(data, &mut p)?;
        skip_ws_comments(data, &mut p);
        let count = parse_u32(data, &mut p)? as usize;
        for num in 0..count {
            skip_ws_comments(data, &mut p);
            let off = parse_u32(data, &mut p)? as usize;
            skip_ws_comments(data, &mut p);
            let _gen = parse_u32(data, &mut p)?;
            skip_ws_comments(data, &mut p);
            let flag = *data.get(p)?;
            p += 1;
            if flag == b'n' {
                entries.push(((start + num as u32, _gen as u32), off));
            }
        }
    }
}

fn parse_u32(data: &[u8], pos: &mut usize) -> Option<u32> {
    let start = *pos;
    while let Some(&b) = data.get(*pos) {
        if b.is_ascii_digit() {
            *pos += 1;
        } else {
            break;
        }
    }
    if *pos == start {
        return None;
    }
    std::str::from_utf8(&data[start..*pos]).ok()?.parse().ok()
}

fn scan_objects(data: &[u8]) -> Vec<(u32, u32, usize)> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < data.len() {
        if data[i].is_ascii_digit() {
            let mut p = i;
            let num = parse_u32(data, &mut p);
            let mut q = p;
            skip_ws_only(data, &mut q);
            let gen = parse_u32(data, &mut q);
            let mut r = q;
            skip_ws_only(data, &mut r);
            if let (Some(n), Some(g)) = (num, gen) {
                if r + 3 <= data.len() && &data[r..r + 3] == b"obj" {
                    let after = r + 3;
                    if after >= data.len() || !data[after].is_ascii_alphanumeric() {
                        out.push((n, g as u32, after));
                        i = after;
                        continue;
                    }
                }
            }
        }
        i += 1;
    }
    out
}

// ---------------------------------------------------------------- low-level parsing

fn is_ws(b: u8) -> bool {
    matches!(b, 0 | 9 | 10 | 12 | 13 | 32)
}

fn is_delim(b: u8) -> bool {
    is_ws(b) || matches!(b, b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'{' | b'}' | b'/' | b'%')
}

fn skip_ws_only(data: &[u8], pos: &mut usize) {
    while let Some(&b) = data.get(*pos) {
        if is_ws(b) {
            *pos += 1;
        } else {
            break;
        }
    }
}

fn skip_ws_comments(data: &[u8], pos: &mut usize) {
    loop {
        skip_ws_only(data, pos);
        if data.get(*pos) == Some(&b'%') {
            while let Some(&b) = data.get(*pos) {
                *pos += 1;
                if b == b'\n' || b == b'\r' {
                    break;
                }
            }
        } else {
            break;
        }
    }
}

fn parse_name_at(data: &[u8], pos: &mut usize) -> Result<String, ReadError> {
    // Caller consumed '/'.
    let mut raw: Vec<u8> = Vec::new();
    while let Some(&b) = data.get(*pos) {
        if is_delim(b) {
            break;
        }
        if b == b'#' {
            let hex = data.get(*pos + 1..*pos + 3).unwrap_or(b"");
            if hex.len() == 2
                && hex[0].is_ascii_hexdigit()
                && hex[1].is_ascii_hexdigit()
            {
                let s = std::str::from_utf8(hex).unwrap_or("00");
                raw.push(u8::from_str_radix(s, 16).unwrap_or(0));
                *pos += 3;
                continue;
            }
        }
        raw.push(b);
        *pos += 1;
    }
    Ok(String::from_utf8_lossy(&raw).into_owned())
}

fn parse_literal_at(data: &[u8], pos: &mut usize) -> Result<Vec<u8>, ReadError> {
    // Caller consumed '('.
    let mut out: Vec<u8> = Vec::new();
    let mut depth = 1u32;
    while let Some(&b) = data.get(*pos) {
        *pos += 1;
        match b {
            b'(' => {
                depth += 1;
                out.push(b'(');
            }
            b')' => {
                depth -= 1;
                if depth == 0 {
                    break;
                }
                out.push(b')');
            }
            b'\\' => {
                let e = *data.get(*pos).ok_or_else(|| {
                    ReadError::InvalidPdf("unterminated string escape".to_string())
                })?;
                *pos += 1;
                match e {
                    b'n' => out.push(b'\n'),
                    b'r' => out.push(b'\r'),
                    b't' => out.push(b'\t'),
                    b'b' => out.push(8),
                    b'f' => out.push(12),
                    b'(' => out.push(b'('),
                    b')' => out.push(b')'),
                    b'\\' => out.push(b'\\'),
                    b'\r' => {
                        if data.get(*pos) == Some(&b'\n') {
                            *pos += 1;
                        }
                    }
                    b'\n' => {}
                    d if d.is_ascii_digit() => {
                        let mut val = (d - b'0') as u32;
                        for _ in 0..2 {
                            if let Some(&o) = data.get(*pos) {
                                if o.is_ascii_digit() && o < b'8' {
                                    val = val * 8 + (o - b'0') as u32;
                                    *pos += 1;
                                } else {
                                    break;
                                }
                            }
                        }
                        out.push((val & 0xFF) as u8);
                    }
                    other => out.push(other),
                }
            }
            _ => out.push(b),
        }
    }
    Ok(out)
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn parse_hex_at(data: &[u8], pos: &mut usize) -> Result<Vec<u8>, ReadError> {
    // Caller consumed '<' (single; '<<' is a dict).
    let mut nibbles: Vec<u8> = Vec::new();
    loop {
        let b = *data.get(*pos).ok_or_else(|| {
            ReadError::InvalidPdf("unterminated hex string".to_string())
        })?;
        *pos += 1;
        if b == b'>' {
            break;
        }
        if is_ws(b) {
            continue;
        }
        nibbles.push(hex_val(b).ok_or_else(|| {
            ReadError::InvalidPdf("bad hex digit".to_string())
        })?);
    }
    if nibbles.len() % 2 == 1 {
        nibbles.push(0);
    }
    let mut out = Vec::with_capacity(nibbles.len() / 2);
    let mut i = 0;
    while i < nibbles.len() {
        out.push((nibbles[i] << 4) | nibbles[i + 1]);
        i += 2;
    }
    Ok(out)
}

fn parse_number_at(data: &[u8], pos: &mut usize) -> Option<f64> {
    let start = *pos;
    if matches!(data.get(*pos), Some(b'+') | Some(b'-')) {
        *pos += 1;
    }
    let mut any = false;
    while matches!(data.get(*pos), Some(b) if b.is_ascii_digit()) {
        *pos += 1;
        any = true;
    }
    if data.get(*pos) == Some(&b'.') {
        *pos += 1;
        while matches!(data.get(*pos), Some(b) if b.is_ascii_digit()) {
            *pos += 1;
            any = true;
        }
    }
    if !any {
        *pos = start;
        return None;
    }
    std::str::from_utf8(data.get(start..*pos)?).ok()?.parse().ok()
}

fn parse_val(data: &[u8], pos: &mut usize) -> Result<Pv, ReadError> {
    skip_ws_comments(data, pos);
    let b = *data.get(*pos).ok_or_else(|| {
        ReadError::InvalidPdf("unexpected end of object".to_string())
    })?;
    match b {
        b'/' => {
            *pos += 1;
            Ok(Pv::Name(parse_name_at(data, pos)?))
        }
        b'(' => {
            *pos += 1;
            Ok(Pv::Str(parse_literal_at(data, pos)?))
        }
        b'<' => {
            if data.get(*pos + 1) == Some(&b'<') {
                *pos += 2;
                let mut map = BTreeMap::new();
                loop {
                    skip_ws_comments(data, pos);
                    if data.get(*pos) == Some(&b'>')
                        && data.get(*pos + 1) == Some(&b'>')
                    {
                        *pos += 2;
                        break;
                    }
                    if data.get(*pos) != Some(&b'/') {
                        return Err(ReadError::InvalidPdf("dict key must be a name".to_string()));
                    }
                    *pos += 1;
                    let key = parse_name_at(data, pos)?;
                    let val = parse_val(data, pos)?;
                    map.insert(key, val);
                }
                Ok(Pv::Dict(map))
            } else {
                *pos += 1;
                Ok(Pv::Str(parse_hex_at(data, pos)?))
            }
        }
        b'[' => {
            *pos += 1;
            let mut items = Vec::new();
            loop {
                skip_ws_comments(data, pos);
                if data.get(*pos) == Some(&b']') {
                    *pos += 1;
                    break;
                }
                if data.get(*pos).is_none() {
                    return Err(ReadError::InvalidPdf("unterminated array".to_string()));
                }
                items.push(parse_val(data, pos)?);
            }
            Ok(Pv::Arr(items))
        }
        b't' if data.get(*pos..*pos + 4) == Some(&b"true"[..]) => {
            *pos += 4;
            Ok(Pv::Bool(true))
        }
        b'f' if data.get(*pos..*pos + 5) == Some(&b"false"[..]) => {
            *pos += 5;
            Ok(Pv::Bool(false))
        }
        b'n' if data.get(*pos..*pos + 4) == Some(&b"null"[..]) => {
            *pos += 4;
            Ok(Pv::Null)
        }
        _ => {
            let num = parse_number_at(data, pos).ok_or_else(|| {
                ReadError::InvalidPdf("bad value".to_string())
            })?;
            // Indirect reference lookahead: `num num R`.
            let save = *pos;
            skip_ws_only(data, pos);
            if let Some(num2) = parse_number_at(data, pos) {
                // num2 must be an integer generation number.
                if num2.fract() == 0.0 && num2 >= 0.0 {
                    skip_ws_only(data, pos);
                    if data.get(*pos) == Some(&b'R') {
                        *pos += 1;
                        return Ok(Pv::Ref(num as u32, num2 as u32));
                    }
                }
            }
            *pos = save;
            Ok(Pv::Num(num))
        }
    }
}

// ---------------------------------------------------------------- object loader

struct Loader<'a> {
    data: &'a [u8],
    xref: XRef,
}

impl<'a> Loader<'a> {
    fn end_pos(&self, from: usize) -> Option<usize> {
        // Body runs to `endobj` at a token boundary.
        let mut i = from;
        while i + 6 <= self.data.len() {
            if &self.data[i..i + 6] == b"endobj"
                && (i == 0 || is_ws(self.data[i - 1]))
                && (i + 6 >= self.data.len() || !self.data[i + 6].is_ascii_alphanumeric())
            {
                return Some(i);
            }
            i += 1;
        }
        None
    }

    fn body_bounds(&self, num: u32, gen: u32) -> Option<(usize, usize)> {
        let start = *self.xref.offsets.get(&(num, gen))?;
        Some((start, self.end_pos(start)?))
    }

    fn parse_body(&self, num: u32, gen: u32) -> Result<Obj, ReadError> {
        let (start, _) = self.body_bounds(num, gen).ok_or_else(|| {
            ReadError::InvalidPdf(format!("missing object {num} {gen}"))
        })?;
        let mut p = start;
        let first = parse_val(self.data, &mut p)?;
        // Stream object: dict followed by `stream` ... `endstream`.
        if let Pv::Dict(dict) = first {
            let mut q = p;
            skip_ws_only(self.data, &mut q);
            if q + 6 <= self.data.len() && &self.data[q..q + 6] == b"stream" {
                q += 6;
                if self.data.get(q..q + 2) == Some(&b"\r\n"[..]) {
                    q += 2;
                } else if matches!(self.data.get(q), Some(b'\r') | Some(b'\n')) {
                    q += 1;
                }
                let len = self.stream_len(&dict)?;
                let data_end = match len {
                    Some(n) => q + n,
                    None => find_bytes(self.data, b"endstream", q).ok_or_else(|| {
                        ReadError::InvalidPdf("stream has no end".to_string())
                    })?,
                };
                // Search the object end past the stream data so binary
                // stream bytes containing `endobj` cannot truncate the body.
                let end = match len {
                    Some(n) => self.end_pos(q + n).ok_or_else(|| {
                        ReadError::InvalidPdf("stream has no end".to_string())
                    })?,
                    None => self.end_pos(start).ok_or_else(|| {
                        ReadError::InvalidPdf("stream has no end".to_string())
                    })?,
                };
                if data_end > end {
                    return Err(ReadError::InvalidPdf("stream overruns object".to_string()));
                }
                return Ok(Obj::Stream {
                    dict,
                    data: self.data[q..data_end.min(self.data.len())].to_vec(),
                });
            }
            return Ok(Obj::Val(Pv::Dict(dict)));
        }
        Ok(Obj::Val(first))
    }

    fn stream_len(&self, dict: &BTreeMap<String, Pv>) -> Result<Option<usize>, ReadError> {
        let len = match dict.get("Length") {
            None => return Ok(None),
            Some(v) => v.clone(),
        };
        match self.resolve_shallow(&len, 4)? {
            Pv::Num(n) => Ok(Some(n.max(0.0) as usize)),
            _ => Ok(None),
        }
    }

    fn resolve_shallow(&self, pv: &Pv, depth: u8) -> Result<Pv, ReadError> {
        let mut cur = pv.clone();
        for _ in 0..depth {
            match cur {
                Pv::Ref(n, g) => match self.parse_body(n, g)? {
                    Obj::Val(v) => cur = v,
                    Obj::Stream { dict, .. } => {
                        cur = Pv::Dict(dict);
                    }
                },
                _ => break,
            }
        }
        Ok(cur)
    }

    fn resolve(&self, pv: &Pv) -> Result<Pv, ReadError> {
        self.resolve_shallow(pv, 8)
    }

    fn resolve_dict(&self, pv: &Pv) -> Result<BTreeMap<String, Pv>, ReadError> {
        match self.resolve(pv)? {
            Pv::Dict(d) => Ok(d),
            _ => Err(ReadError::InvalidPdf("expected dict".to_string())),
        }
    }

    fn trailer(&self) -> Result<BTreeMap<String, Pv>, ReadError> {
        let pos = self.xref.trailer_pos.ok_or_else(|| {
            ReadError::InvalidPdf("no trailer".to_string())
        })?;
        let mut p = pos;
        match parse_val(self.data, &mut p)? {
            Pv::Dict(d) => Ok(d),
            _ => Err(ReadError::InvalidPdf("bad trailer".to_string())),
        }
    }

    fn info_metadata(
        &self,
        trailer: &BTreeMap<String, Pv>,
    ) -> Result<Vec<(String, String)>, ReadError> {
        let info = match trailer.get("Info") {
            Some(v) => self.resolve_dict(v)?,
            None => return Ok(Vec::new()),
        };
        let mut out = Vec::with_capacity(info.len());
        for (k, v) in &info {
            let val = match self.resolve(v)? {
                Pv::Str(s) => decode_text(&s),
                Pv::Name(n) => format!("/{n}"),
                Pv::Num(n) => format!("{n:?}"),
                Pv::Bool(b) => (if b { "True" } else { "False" }).to_string(),
                Pv::Null => continue,
                _ => continue,
            };
            out.push((k.clone(), val));
        }
        Ok(out)
    }

    fn walk_pages(
        &self,
        node: &Pv,
        inherit: &Inherit,
        out: &mut Vec<PageData>,
    ) -> Result<(), ReadError> {
        let dict = self.resolve_dict(node)?;
        let kind = match dict.get("Type") {
            Some(v) => match self.resolve(v)? {
                Pv::Name(n) => n,
                _ => String::new(),
            },
            None => String::new(),
        };
        if kind == "Pages" || dict.contains_key("Kids") {
            let mut next = inherit.clone();
            if let Some(v) = dict.get("MediaBox") {
                if let Some(r) = self.rect(v)? {
                    next.media = Some(r);
                }
            }
            if let Some(v) = dict.get("Rotate") {
                if let Pv::Num(n) = self.resolve(v)? {
                    next.rotate = Some(n as i64);
                }
            }
            if let Some(v) = dict.get("Resources") {
                next.resources = Some(v.clone());
            }
            let kids = match dict.get("Kids") {
                Some(v) => match self.resolve(v)? {
                    Pv::Arr(a) => a,
                    _ => {
                        return Err(ReadError::InvalidPdf("bad /Kids".to_string()));
                    }
                },
                None => return Ok(()),
            };
            for kid in &kids {
                self.walk_pages(kid, &next, out)?;
            }
            return Ok(());
        }
        // Leaf page (typed /Page, or carries page keys like /MediaBox,
        // /Contents, /Parent). Anything else (catalog, etc.) is malformed.
        let is_page = kind == "Page"
            || dict.contains_key("MediaBox")
            || dict.contains_key("Contents")
            || dict.contains_key("Parent");
        if !is_page {
            return Err(ReadError::InvalidPdf("bad page tree".to_string()));
        }
        let media = match dict.get("MediaBox") {
            Some(v) => self.rect(v)?,
            None => inherit.media,
        }
        .unwrap_or([0.0, 0.0, 612.0, 792.0]);
        let rotation = match dict.get("Rotate") {
            Some(v) => match self.resolve(v)? {
                Pv::Num(n) => n as i64,
                _ => inherit.rotate.unwrap_or(0),
            },
            None => inherit.rotate.unwrap_or(0),
        };
        let resources = match dict.get("Resources") {
            Some(v) => Some(v.clone()),
            None => inherit.resources.clone(),
        };
        let has_image = self.resources_have_image(&resources)?;
        let mut frags = Vec::new();
        if let Some(v) = dict.get("Contents") {
            let streams = self.content_streams(v)?;
            for bytes in &streams {
                frags.extend(extract_frags(bytes));
            }
        }
        out.push(PageData {
            width: media[2] - media[0],
            height: media[3] - media[1],
            rotation,
            has_image,
            frags,
        });
        Ok(())
    }

    fn rect(&self, pv: &Pv) -> Result<Option<[f64; 4]>, ReadError> {
        let arr = match self.resolve(pv)? {
            Pv::Arr(a) => a,
            _ => return Ok(None),
        };
        if arr.len() != 4 {
            return Ok(None);
        }
        let mut nums = [0.0f64; 4];
        for (i, v) in arr.iter().enumerate() {
            match self.resolve(v)? {
                Pv::Num(n) => nums[i] = n,
                _ => return Ok(None),
            }
        }
        Ok(Some(nums))
    }

    fn resources_have_image(&self, resources: &Option<Pv>) -> Result<bool, ReadError> {
        let dict = match resources {
            Some(v) => self.resolve_dict(v)?,
            None => return Ok(false),
        };
        let xo = match dict.get("XObject") {
            Some(v) => self.resolve(v)?,
            None => return Ok(false),
        };
        let xo_dict = match xo {
            Pv::Dict(d) => d,
            _ => return Ok(false),
        };
        for (_, v) in &xo_dict {
            if let Ok(Pv::Dict(d)) = self.resolve_dict(v) {
                if let Some(Pv::Name(n)) = d.get("Subtype").map(|s| self.resolve(s)).transpose()? {
                    if n == "Image" {
                        return Ok(true);
                    }
                }
            }
        }
        Ok(false)
    }

    fn content_streams(&self, contents: &Pv) -> Result<Vec<Vec<u8>>, ReadError> {
        let items = match self.resolve(contents)? {
            Pv::Arr(a) => a,
            single => vec![single],
        };
        let mut out = Vec::with_capacity(items.len());
        for item in &items {
            match item {
                Pv::Ref(n, g) => match self.parse_body(*n, *g)? {
                    Obj::Stream { dict, data } => out.push(self.decode_stream(&dict, &data)?),
                    Obj::Val(v) => {
                        if v != Pv::Null {
                            return Err(ReadError::InvalidPdf("bad page content".to_string()));
                        }
                    }
                },
                _ => {
                    return Err(ReadError::InvalidPdf("bad page content".to_string()));
                }
            }
        }
        Ok(out)
    }

    fn decode_stream(
        &self,
        dict: &BTreeMap<String, Pv>,
        data: &[u8],
    ) -> Result<Vec<u8>, ReadError> {
        let filters: Vec<String> = match dict.get("Filter") {
            None => Vec::new(),
            Some(Pv::Name(n)) => vec![n.clone()],
            Some(Pv::Arr(a)) => {
                let mut f = Vec::new();
                for v in a {
                    if let Pv::Name(n) = v {
                        f.push(n.clone());
                    }
                }
                f
            }
            Some(_) => Vec::new(),
        };
        let mut bytes = data.to_vec();
        for f in &filters {
            match f.as_str() {
                "FlateDecode" | "Fl" => match inflate_zlib_or_raw(&bytes) {
                    Ok(b) => bytes = b,
                    Err(_) => return Ok(Vec::new()),
                },
                "ASCIIHexDecode" | "AHx" => {
                    bytes = ascii_hex_decode(&bytes).unwrap_or_default();
                }
                _ => return Ok(Vec::new()),
            }
        }
        Ok(bytes)
    }

    fn acro_fields(
        &self,
        root: &BTreeMap<String, Pv>,
    ) -> Result<Vec<(String, FieldInfo)>, ReadError> {
        let acro = match root.get("AcroForm") {
            Some(v) => self.resolve_dict(v)?,
            None => return Ok(Vec::new()),
        };
        let list = match acro.get("Fields") {
            Some(v) => match self.resolve(v)? {
                Pv::Arr(a) => a,
                _ => return Ok(Vec::new()),
            },
            None => return Ok(Vec::new()),
        };
        let mut out: Vec<(String, FieldInfo)> = Vec::new();
        for item in &list {
            self.collect_field(item, String::new(), None, &mut out)?;
        }
        Ok(out)
    }

    fn collect_field(
        &self,
        node: &Pv,
        prefix: String,
        inherit_ft: Option<String>,
        out: &mut Vec<(String, FieldInfo)>,
    ) -> Result<(), ReadError> {
        let dict = self.resolve_dict(node)?;
        let local = match dict.get("T") {
            Some(v) => match self.resolve(v)? {
                Pv::Str(s) => Some(decode_text(&s)),
                Pv::Name(n) => Some(n),
                _ => None,
            },
            None => None,
        };
        let name = match (&prefix[..], &local) {
            ("", Some(t)) => t.clone(),
            ("", None) => String::new(),
            (_, Some(t)) => format!("{prefix}.{t}"),
            (_, None) => prefix.clone(),
        };
        let ft = match dict.get("FT") {
            Some(v) => match self.resolve(v)? {
                Pv::Name(n) => Some(n),
                _ => None,
            },
            None => None,
        }
        .or(inherit_ft);
        let kids: Vec<Pv> = match dict.get("Kids") {
            Some(v) => match self.resolve(v)? {
                Pv::Arr(a) => a,
                _ => Vec::new(),
            },
            None => Vec::new(),
        };
        if kids.is_empty() {
            if name.is_empty() {
                return Ok(());
            }
            let value = match dict.get("V") {
                Some(v) => field_value(&self.resolve(v)?),
                None => None,
            };
            let mut options = dict_states(&dict);
            if options.is_none() && ft.as_deref() == Some("Btn") {
                options = Some(button_states(&dict, value.as_deref()));
            }
            upsert_field(out, name, field_type_name(ft.as_deref()), value, options);
            return Ok(());
        }
        // Parent node: its own entry first (radio/dropdown parents carry /V).
        if !name.is_empty() {
            let value = match dict.get("V") {
                Some(v) => field_value(&self.resolve(v)?),
                None => None,
            };
            let mut states: Vec<String> = Vec::new();
            if let Some(s) = dict_states(&dict) {
                states.extend(s);
            }
            for kid in &kids {
                if let Ok(kd) = self.resolve_dict(kid) {
                    if !kd.contains_key("T") {
                        for key in ["AS", "V"] {
                            if let Some(v) = kd.get(key) {
                                if let Ok(r) = self.resolve(v) {
                                    if let Pv::Name(n) = r {
                                        let s = format!("/{n}");
                                        if !states.contains(&s) {
                                            states.push(s);
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            if ft.as_deref() == Some("Ch") {
                if let Some(o) = choice_options(&dict) {
                    states = o;
                }
            }
            let options = if states.is_empty() {
                dict_states(&dict)
            } else {
                Some(states)
            };
            upsert_field(out, name.clone(), field_type_name(ft.as_deref()), value, options);
        }
        for kid in &kids {
            // Kids without their own /T fold into the parent entry, which
            // already collected their states above; recurse only for named
            // children.
            let named = match self.resolve_dict(kid) {
                Ok(kd) => kd.contains_key("T"),
                Err(_) => false,
            };
            if named {
                self.collect_field(kid, name.clone(), ft.clone(), out)?;
            }
        }
        Ok(())
    }
}

fn upsert_field(
    out: &mut Vec<(String, FieldInfo)>,
    name: String,
    field_type: String,
    value: Option<String>,
    options: Option<Vec<String>>,
) {
    if let Some(entry) = out.iter_mut().find(|(n, _)| *n == name) {
        if entry.1.value.is_none() {
            entry.1.value = value;
        }
        if entry.1.options.is_none() {
            entry.1.options = options;
        }
    } else {
        out.push((
            name,
            FieldInfo {
                field_type,
                value,
                options,
            },
        ));
    }
}

fn field_value(pv: &Pv) -> Option<String> {
    match pv {
        Pv::Null => None,
        Pv::Name(n) => Some(format!("/{n}")),
        Pv::Str(s) => Some(decode_text(s)),
        Pv::Num(n) => Some(format!("{n:?}")),
        Pv::Bool(b) => Some((if *b { "True" } else { "False" }).to_string()),
        _ => None,
    }
}

/// Upstream `field.get("/_States_")` arm.
fn dict_states(dict: &BTreeMap<String, Pv>) -> Option<Vec<String>> {
    match dict.get("_States_") {
        Some(Pv::Arr(a)) => {
            let mut out = Vec::new();
            for v in a {
                match v {
                    Pv::Name(n) => out.push(format!("/{n}")),
                    Pv::Str(s) => out.push(decode_text(s)),
                    _ => {}
                }
            }
            Some(out)
        }
        _ => None,
    }
}

/// Checkbox-style fallback states mirroring pypdf appearance states.
fn button_states(dict: &BTreeMap<String, Pv>, value: Option<&str>) -> Vec<String> {
    // Prefer real appearance states when the widget carries them.
    if let Some(Pv::Dict(ap)) = dict.get("AP") {
        if let Some(Pv::Dict(n)) = ap.get("N") {
            let mut names: Vec<String> = n
                .keys()
                .map(|k| {
                    if k.starts_with('/') {
                        k.clone()
                    } else {
                        format!("/{k}")
                    }
                })
                .collect();
            names.sort();
            names.sort_by_key(|s| if s == "/Off" { 0 } else { 1 });
            if !names.is_empty() {
                return names;
            }
        }
    }
    let on = match value {
        Some(v) if v != "/Off" && v.starts_with('/') => v.to_string(),
        _ => "/Yes".to_string(),
    };
    if on == "/Off" {
        vec!["/Off".to_string()]
    } else {
        vec!["/Off".to_string(), on]
    }
}

/// Dropdown `/Opt` options: plain strings or `[export, label]` pairs.
fn choice_options(dict: &BTreeMap<String, Pv>) -> Option<Vec<String>> {
    match dict.get("Opt") {
        Some(Pv::Arr(a)) => {
            let mut out = Vec::new();
            for v in a {
                match v {
                    Pv::Str(s) => out.push(decode_text(s)),
                    Pv::Name(n) => out.push(format!("/{n}")),
                    Pv::Arr(pair) => {
                        if let Some(first) = pair.first() {
                            match first {
                                Pv::Str(s) => out.push(decode_text(s)),
                                Pv::Name(n) => out.push(format!("/{n}")),
                                _ => {}
                            }
                        }
                    }
                    _ => {}
                }
            }
            Some(out)
        }
        _ => None,
    }
}

fn find_bytes(data: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    if needle.is_empty() || from >= data.len() {
        return None;
    }
    let mut i = from;
    while i + needle.len() <= data.len() {
        if &data[i..i + needle.len()] == needle {
            return Some(i);
        }
        i += 1;
    }
    None
}

// ---------------------------------------------------------------- text

/// Decode a PDF string to Rust text: UTF-16BE when BOM-marked, else
/// PDFDocEncoding (Latin-1 superset).
pub fn decode_text(bytes: &[u8]) -> String {
    if bytes.len() >= 2 && bytes[0] == 0xFE && bytes[1] == 0xFF {
        let units: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|c| ((c[0] as u16) << 8) | c[1] as u16)
            .collect();
        return String::from_utf16_lossy(&units);
    }
    bytes.iter().map(|&b| b as char).collect()
}

#[derive(Debug, Clone)]
struct Frag {
    x: f64,
    y: f64,
    size: f64,
    text: String,
}

fn page_text(page: &PageData) -> String {
    lines_from_frags(&page.frags)
        .iter()
        .map(|line| line.text.clone())
        .collect::<Vec<_>>()
        .join("\n")
}

struct Line {
    text: String,
    cells: Vec<String>,
}

fn lines_from_frags(frags: &[Frag]) -> Vec<Line> {
    let mut sorted: Vec<&Frag> = frags.iter().filter(|f| !f.text.is_empty()).collect();
    sorted.sort_by(|a, b| {
        b.y.partial_cmp(&a.y)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a.x.partial_cmp(&b.x).unwrap_or(std::cmp::Ordering::Equal))
    });
    let mut rows: Vec<Vec<&Frag>> = Vec::new();
    for frag in sorted {
        let mut placed = false;
        if let Some(row) = rows.last_mut() {
            let y0 = row[0].y;
            let tol = (2.0f64).max(0.3 * row[0].size).max(0.3 * frag.size);
            if (frag.y - y0).abs() <= tol {
                row.push(frag);
                placed = true;
            }
        }
        if !placed {
            rows.push(vec![frag]);
        }
    }
    rows.iter()
        .map(|row| {
            let mut cells: Vec<&Frag> = row.clone();
            cells.sort_by(|a, b| {
                a.x.partial_cmp(&b.x).unwrap_or(std::cmp::Ordering::Equal)
            });
            let size = cells.first().map(|f| f.size).unwrap_or(12.0);
            let concat_gap = (1.0f64).max(0.2 * size);
            let split_gap = (6.0f64).max(0.6 * size);
            let mut cell_list: Vec<String> = Vec::new();
            let mut current = String::new();
            let mut prev_end: Option<f64> = None;
            for frag in &cells {
                if let Some(px) = prev_end {
                    let gap = frag.x - px;
                    if gap > split_gap {
                        cell_list.push(current.clone());
                        current.clear();
                    } else if gap > concat_gap && !current.is_empty() {
                        current.push(' ');
                    }
                }
                current.push_str(&frag.text);
                prev_end = Some(frag.x + frag.text.len() as f64 * 0.5 * size);
            }
            cell_list.push(current);
            // Display text keeps the column structure visible in `--text`.
            let display = cell_list.join("  ");
            Line {
                text: display,
                cells: cell_list.into_iter().map(|c| c.trim().to_string()).collect(),
            }
        })
        .collect()
}

/// Upstream `extract_tables` analog: runs of 2+ consecutive lines whose cell
/// counts agree (and are >= 2) form a table.
fn extract_tables(page: &PageData) -> Vec<Vec<Vec<String>>> {
    let lines = lines_from_frags(&page.frags);
    let mut tables = Vec::new();
    let mut run: Vec<Vec<String>> = Vec::new();
    let flush = |run: &mut Vec<Vec<String>>, tables: &mut Vec<Vec<Vec<String>>>| {
        if run.len() >= 2 && run.iter().all(|r| r.len() == run[0].len()) {
            tables.push(std::mem::take(run));
        }
        run.clear();
    };
    for line in &lines {
        if line.cells.len() >= 2 {
            if run.is_empty() || run[0].len() == line.cells.len() {
                run.push(line.cells.clone());
            } else {
                flush(&mut run, &mut tables);
                run.push(line.cells.clone());
            }
        } else {
            flush(&mut run, &mut tables);
        }
    }
    flush(&mut run, &mut tables);
    tables
}

// ---------------------------------------------------------------- content streams

#[derive(Debug, Clone)]
enum CTok {
    Str(Vec<u8>),
    Num(f64),
    Name(String),
    Arr(Vec<CTok>),
    Op(String),
}

fn tokenize_content(data: &[u8]) -> Vec<CTok> {
    let mut toks = Vec::new();
    let mut p = 0;
    while p < data.len() {
        let b = data[p];
        if is_ws(b) {
            p += 1;
            continue;
        }
        match b {
            b'%' => {
                while p < data.len() && data[p] != b'\n' && data[p] != b'\r' {
                    p += 1;
                }
            }
            b'(' => {
                p += 1;
                match parse_literal_at(data, &mut p) {
                    Ok(s) => toks.push(CTok::Str(s)),
                    Err(_) => break,
                }
            }
            b'<' => {
                if data.get(p + 1) == Some(&b'<') {
                    // Inline dict (e.g. in BDC): skip balanced.
                    p += 2;
                    let mut depth = 1;
                    while p < data.len() && depth > 0 {
                        if data[p] == b'<' && data.get(p + 1) == Some(&b'<') {
                            depth += 1;
                            p += 2;
                        } else if data[p] == b'>' && data.get(p + 1) == Some(&b'>') {
                            depth -= 1;
                            p += 2;
                        } else {
                            p += 1;
                        }
                    }
                } else {
                    p += 1;
                    match parse_hex_at(data, &mut p) {
                        Ok(s) => toks.push(CTok::Str(s)),
                        Err(_) => break,
                    }
                }
            }
            b'[' => {
                p += 1;
                let mut items = Vec::new();
                loop {
                    while p < data.len() && is_ws(data[p]) {
                        p += 1;
                    }
                    if p >= data.len() {
                        break;
                    }
                    if data[p] == b']' {
                        p += 1;
                        break;
                    }
                    if data[p] == b'(' {
                        p += 1;
                        match parse_literal_at(data, &mut p) {
                            Ok(s) => items.push(CTok::Str(s)),
                            Err(_) => break,
                        }
                    } else if data[p] == b'<' && data.get(p + 1) != Some(&b'<') {
                        p += 1;
                        match parse_hex_at(data, &mut p) {
                            Ok(s) => items.push(CTok::Str(s)),
                            Err(_) => break,
                        }
                    } else if data[p] == b'/' {
                        p += 1;
                        match parse_name_at(data, &mut p) {
                            Ok(n) => items.push(CTok::Name(n)),
                            Err(_) => break,
                        }
                    } else {
                        let save = p;
                        match parse_number_at(data, &mut p) {
                            Some(n) => items.push(CTok::Num(n)),
                            None => {
                                p = save + 1;
                            }
                        }
                    }
                }
                toks.push(CTok::Arr(items));
            }
            b'/' => {
                p += 1;
                match parse_name_at(data, &mut p) {
                    Ok(n) => toks.push(CTok::Name(n)),
                    Err(_) => break,
                }
            }
            b'\'' | b'"' => {
                toks.push(CTok::Op(b.to_string()));
                p += 1;
            }
            _ => {
                let save = p;
                if let Some(n) = parse_number_at(data, &mut p) {
                    toks.push(CTok::Num(n));
                } else if b.is_ascii_alphabetic() || b == b'*' {
                    let start = p;
                    while p < data.len()
                        && (data[p].is_ascii_alphanumeric() || data[p] == b'*')
                    {
                        p += 1;
                    }
                    if let Ok(op) = std::str::from_utf8(&data[start..p]) {
                        toks.push(CTok::Op(op.to_string()));
                    }
                } else {
                    p = save + 1;
                }
            }
        }
    }
    toks
}

fn mat_mul(m1: &[f64; 6], m2: &[f64; 6]) -> [f64; 6] {
    [
        m1[0] * m2[0] + m1[1] * m2[2],
        m1[0] * m2[1] + m1[1] * m2[3],
        m1[2] * m2[0] + m1[3] * m2[2],
        m1[2] * m2[1] + m1[3] * m2[3],
        m1[4] * m2[0] + m1[5] * m2[2] + m2[4],
        m1[4] * m2[1] + m1[5] * m2[3] + m2[5],
    ]
}

fn apply(m: &[f64; 6], x: f64, y: f64) -> (f64, f64) {
    (m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5])
}

fn extract_frags(data: &[u8]) -> Vec<Frag> {
    let toks = tokenize_content(data);
    let mut frags = Vec::new();
    let mut ctm = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
    let mut tlm = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
    let mut size = 12.0f64;
    let mut leading = 0.0f64;
    let mut args: Vec<CTok> = Vec::new();
    let mut skip_image = false;
    let mut show = |bytes: &[u8],
                    ctm: &[f64; 6],
                    tlm: &[f64; 6],
                    size: f64,
                    frags: &mut Vec<Frag>| {
        let text = decode_text(bytes);
        if text.is_empty() {
            return;
        }
        let combined = mat_mul(ctm, tlm);
        let (x, y) = apply(&combined, 0.0, 0.0);
        frags.push(Frag { x, y, size, text });
    };
    for tok in &toks {
        // Inline images (`BI ... ID <binary> EI`) carry no text: skip the
        // whole block so binary bytes never decode into fragments.
        if skip_image {
            if matches!(tok, CTok::Op(op) if op == "EI") {
                skip_image = false;
                args.clear();
            }
            continue;
        }
        match tok {
            CTok::Op(op) => {
                match op.as_str() {
                    "BI" => {
                        skip_image = true;
                    }
                    "BT" => {
                        tlm = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
                        leading = 0.0;
                    }
                    "ET" => {}
                    "Tm" => {
                        let n = nums_from(&args);
                        if n.len() >= 6 {
                            tlm = [n[0], n[1], n[2], n[3], n[4], n[5]];
                        }
                    }
                    "Td" => {
                        let n = nums_from(&args);
                        if n.len() >= 2 {
                            tlm = mat_mul(&[1.0, 0.0, 0.0, 1.0, n[0], n[1]], &tlm);
                        }
                    }
                    "TD" => {
                        let n = nums_from(&args);
                        if n.len() >= 2 {
                            leading = -n[1];
                            tlm = mat_mul(&[1.0, 0.0, 0.0, 1.0, n[0], n[1]], &tlm);
                        }
                    }
                    "T*" => {
                        tlm = mat_mul(&[1.0, 0.0, 0.0, 1.0, 0.0, -leading], &tlm);
                    }
                    "Tf" => {
                        for a in &args {
                            if let CTok::Num(n) = a {
                                size = *n;
                                break;
                            }
                        }
                    }
                    "TL" => {
                        let n = nums_from(&args);
                        if let Some(v) = n.first() {
                            leading = *v;
                        }
                    }
                    "cm" => {
                        let n = nums_from(&args);
                        if n.len() >= 6 {
                            ctm = mat_mul(&[n[0], n[1], n[2], n[3], n[4], n[5]], &ctm);
                        }
                    }
                    "Tj" => {
                        if let Some(s) = last_bytes(&args) {
                            show(&s, &ctm, &tlm, size, &mut frags);
                        }
                    }
                    "TJ" => {
                        if let Some(arr) = args.iter().rev().find_map(|a| match a {
                            CTok::Arr(items) => Some(items),
                            _ => None,
                        }) {
                            for item in arr {
                                if let CTok::Str(s) = item {
                                    show(s, &ctm, &tlm, size, &mut frags);
                                }
                            }
                        }
                    }
                    "'" => {
                        tlm = mat_mul(&[1.0, 0.0, 0.0, 1.0, 0.0, -leading], &tlm);
                        if let Some(s) = last_bytes(&args) {
                            show(&s, &ctm, &tlm, size, &mut frags);
                        }
                    }
                    "\"" => {
                        tlm = mat_mul(&[1.0, 0.0, 0.0, 1.0, 0.0, -leading], &tlm);
                        if let Some(s) = last_bytes(&args) {
                            show(&s, &ctm, &tlm, size, &mut frags);
                        }
                    }
                    _ => {}
                }
                args.clear();
            }
            _ => args.push(tok.clone()),
        }
    }
    frags
}

fn nums_from(args: &[CTok]) -> Vec<f64> {
    args.iter()
        .filter_map(|a| match a {
            CTok::Num(n) => Some(*n),
            _ => None,
        })
        .collect()
}

fn last_bytes(args: &[CTok]) -> Option<Vec<u8>> {
    args.iter().rev().find_map(|a| match a {
        CTok::Str(s) => Some(s.clone()),
        _ => None,
    })
}

// ---------------------------------------------------------------- inflate (RFC 1951)

fn ascii_hex_decode(data: &[u8]) -> Option<Vec<u8>> {
    let mut nibbles: Vec<u8> = Vec::new();
    for &b in data {
        if b == b'>' {
            break;
        }
        if is_ws(b) {
            continue;
        }
        nibbles.push(hex_val(b)?);
    }
    if nibbles.len() % 2 == 1 {
        nibbles.push(0);
    }
    let mut out = Vec::with_capacity(nibbles.len() / 2);
    let mut i = 0;
    while i < nibbles.len() {
        out.push((nibbles[i] << 4) | nibbles[i + 1]);
        i += 2;
    }
    Some(out)
}

fn inflate_zlib_or_raw(data: &[u8]) -> Result<Vec<u8>, ReadError> {
    if data.len() >= 6
        && data[0] & 0x0F == 8
        && (((data[0] as u32) << 8) | data[1] as u32) % 31 == 0
    {
        return inflate_raw(&data[2..data.len() - 4]);
    }
    inflate_raw(data)
}

struct BitRead<'a> {
    data: &'a [u8],
    bit: usize,
}

impl<'a> BitRead<'a> {
    fn read(&mut self, n: u32) -> Result<u32, ReadError> {
        let mut val = 0u32;
        for i in 0..n {
            let byte = *self.data.get(self.bit / 8).ok_or_else(|| {
                ReadError::InvalidPdf("truncated deflate stream".to_string())
            })?;
            let bit = (byte >> (self.bit % 8)) & 1;
            val |= (bit as u32) << i;
            self.bit += 1;
        }
        Ok(val)
    }
}

fn huffman_from_lengths(lengths: &[u8]) -> Vec<(u32, u8, u16)> {
    // Returns (code, bitlen, symbol) entries for canonical decode.
    let max = lengths.iter().copied().max().unwrap_or(0) as usize;
    let mut bl_count = vec![0u32; max + 1];
    for &l in lengths {
        if l != 0 {
            bl_count[l as usize] += 1;
        }
    }
    let mut next_code = vec![0u32; max + 1];
    let mut code = 0u32;
    for bits in 1..=max {
        code = (code + bl_count[bits - 1]) << 1;
        next_code[bits] = code;
    }
    let mut table = Vec::new();
    for (sym, &l) in lengths.iter().enumerate() {
        if l != 0 {
            table.push((next_code[l as usize], l, sym as u16));
            next_code[l as usize] += 1;
        }
    }
    table
}

fn huffman_decode(
    bits: &mut BitRead,
    table: &[(u32, u8, u16)],
) -> Result<u16, ReadError> {
    let mut code = 0u32;
    for len in 1..=15u8 {
        let b = bits.read(1)?;
        code = (code << 1) | b;
        for (c, l, s) in table {
            if *l == len && *c == code {
                return Ok(*s);
            }
        }
    }
    Err(ReadError::InvalidPdf("bad huffman code".to_string()))
}

const LEN_BASE: [u32; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115,
    131, 163, 195, 227, 258,
];
const LEN_EXTRA: [u32; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];
const DIST_BASE: [u32; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025,
    1537, 2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];
const DIST_EXTRA: [u32; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12,
    12, 13, 13,
];
const CL_ORDER: [usize; 19] = [
    16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
];

fn inflate_raw(data: &[u8]) -> Result<Vec<u8>, ReadError> {
    let mut bits = BitRead { data, bit: 0 };
    let mut out: Vec<u8> = Vec::new();
    loop {
        let fin = bits.read(1)?;
        let btype = bits.read(2)?;
        match btype {
            0 => {
                // Stored block: align to byte, LEN/NLEN, literals.
                bits.bit = (bits.bit + 7) & !7;
                let p = bits.bit / 8;
                let len = (data.get(p).copied().unwrap_or(0) as usize)
                    | ((data.get(p + 1).copied().unwrap_or(0) as usize) << 8);
                let nlen = (data.get(p + 2).copied().unwrap_or(0) as usize)
                    | ((data.get(p + 3).copied().unwrap_or(0) as usize) << 8);
                if len ^ 0xFFFF != nlen {
                    return Err(ReadError::InvalidPdf("bad stored block".to_string()));
                }
                let start = p + 4;
                let end = start + len;
                if end > data.len() {
                    return Err(ReadError::InvalidPdf("truncated stored block".to_string()));
                }
                out.extend_from_slice(&data[start..end]);
                bits.bit = end * 8;
            }
            1 | 2 => {
                let (lit_lengths, dist_lengths) = if btype == 1 {
                    let mut lit = vec![0u8; 288];
                    for i in 0..144 {
                        lit[i] = 8;
                    }
                    for i in 144..256 {
                        lit[i] = 9;
                    }
                    for i in 256..280 {
                        lit[i] = 7;
                    }
                    for i in 280..288 {
                        lit[i] = 8;
                    }
                    (lit, vec![5u8; 32])
                } else {
                    let hlit = bits.read(5)? as usize + 257;
                    let hdist = bits.read(5)? as usize + 1;
                    let hclen = bits.read(4)? as usize + 4;
                    if hlit > 288 || hdist > 32 {
                        return Err(ReadError::InvalidPdf("bad dynamic header".to_string()));
                    }
                    let mut cl_lens = vec![0u8; 19];
                    for i in 0..hclen {
                        cl_lens[CL_ORDER[i]] = bits.read(3)? as u8;
                    }
                    let cl_table = huffman_from_lengths(&cl_lens);
                    let mut all = Vec::with_capacity(hlit + hdist);
                    while all.len() < hlit + hdist {
                        let sym = huffman_decode(&mut bits, &cl_table)? as usize;
                        match sym {
                            0..=15 => all.push(sym as u8),
                            16 => {
                                let rep = bits.read(2)? as usize + 3;
                                let prev = *all.last().ok_or_else(|| {
                                    ReadError::InvalidPdf("bad length repeat".to_string())
                                })?;
                                for _ in 0..rep {
                                    all.push(prev);
                                }
                            }
                            17 => {
                                let rep = bits.read(3)? as usize + 3;
                                for _ in 0..rep {
                                    all.push(0);
                                }
                            }
                            _ => {
                                let rep = bits.read(7)? as usize + 11;
                                for _ in 0..rep {
                                    all.push(0);
                                }
                            }
                        }
                    }
                    let lit_lengths = all[..hlit].to_vec();
                    let dist_lengths = all[hlit..hlit + hdist].to_vec();
                    (lit_lengths, dist_lengths)
                };
                let lit_table = huffman_from_lengths(&lit_lengths);
                let dist_table = huffman_from_lengths(&dist_lengths);
                loop {
                    let sym = huffman_decode(&mut bits, &lit_table)?;
                    match sym {
                        0..=255 => out.push(sym as u8),
                        256 => break,
                        257..=285 => {
                            let idx = (sym - 257) as usize;
                            let mut len = LEN_BASE[idx];
                            if LEN_EXTRA[idx] > 0 {
                                len += bits.read(LEN_EXTRA[idx])?;
                            }
                            let dsym = huffman_decode(&mut bits, &dist_table)? as usize;
                            if dsym >= 30 {
                                return Err(ReadError::InvalidPdf("bad distance".to_string()));
                            }
                            let mut dist = DIST_BASE[dsym];
                            if DIST_EXTRA[dsym] > 0 {
                                dist += bits.read(DIST_EXTRA[dsym])?;
                            }
                            if dist as usize > out.len() || dist == 0 {
                                return Err(ReadError::InvalidPdf("bad match".to_string()));
                            }
                            let start = out.len() - dist as usize;
                            for i in 0..len as usize {
                                let b = out[start + i];
                                out.push(b);
                            }
                        }
                        _ => {
                            return Err(ReadError::InvalidPdf("bad literal".to_string()));
                        }
                    }
                }
            }
            _ => return Err(ReadError::InvalidPdf("bad block type".to_string())),
        }
        if fin == 1 {
            break;
        }
    }
    Ok(out)
}
