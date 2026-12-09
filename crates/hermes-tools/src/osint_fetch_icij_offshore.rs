//! ICIJ Offshore Leaks bulk-database search.
//!
//! PARITY: `optional-skills/research/osint-investigation/scripts/fetch_icij_offshore.py`
//! @ a6d60ed (234 LOC, ported 1:1).
//!
//! The old reconcile endpoint (`https://offshoreleaks.icij.org/reconcile`)
//! returns 404, so the stable access path is the public bulk download
//! (`full-oldb.LATEST.zip`, ~70 MB, ~6 CSVs). It is cached under
//! `$HERMES_OSINT_CACHE/icij/` (default: `~/.cache/hermes-osint/icij/`) and
//! searched locally so the agent does not re-download for every query.
//!
//! DOCUMENTED DIVERGENCES:
//! - Python `print(..., file=sys.stderr)` becomes the `warn` hook (production:
//!   `eprintln!`); `argparse` user errors become [`IcijOffshoreError`] with the
//!   exact upstream message text.
//! - Python `repr(x)` in messages is matched with single-quote styling
//!   (`'...'` with `\`, `'`, newline, CR, tab escapes); `{:?}` would emit
//!   double quotes and diverge.
//! - CSV is parsed/written by hand (no `csv` crate in the workspace):
//!   `QUOTE_MINIMAL` escaping with `\r\n`, matching the `csv` module defaults.
//!   ZIP text is decoded lossy, mirroring upstream `errors="replace"`.
//! - The chunked `urllib` download maps onto the workspace `reqwest` blocking
//!   client (120 s timeout, same User-Agent, atomic tmp-file replace); the
//!   30-day cache check reads the file mtime like upstream `stat().st_mtime`.

use std::collections::HashMap;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Upstream `BULK_URL`.
pub const BULK_URL: &str =
    "https://offshoreleaks-data.icij.org/offshoreleaks/csv/full-oldb.LATEST.zip";

/// Upstream `User-Agent` header (`urllib.request.Request(headers=...)`).
pub const USER_AGENT: &str = "hermes-agent osint-investigation skill";

/// Upstream cache env override (`_cache_dir`).
pub const CACHE_ENV_VAR: &str = "HERMES_OSINT_CACHE";

/// Cache subdirectory appended to the base (`Path(base) / "icij"`).
pub const CACHE_SUBDIR: &str = "icij";

/// Cached bulk ZIP filename (`dest / "full-oldb.zip"`).
pub const ZIP_NAME: &str = "full-oldb.zip";

/// Atomic replace extension (`with_extension("zip.tmp")` → `full-oldb.zip.tmp`,
/// like upstream `with_suffix(".zip.tmp")`); visible on interrupted downloads.
pub const TMP_SUFFIX: &str = "zip.tmp";

/// Upstream re-download window: reuse a cached ZIP younger than 30 days.
pub const STALE_DAYS: f64 = 30.0;

/// Upstream `--limit` default.
pub const DEFAULT_LIMIT: usize = 500;

/// CSV header, in upstream `COLUMNS` order.
pub const COLUMNS: [&str; 11] = [
    "node_id",
    "name",
    "node_type",
    "country_codes",
    "countries",
    "jurisdiction",
    "incorporation_date",
    "inactivation_date",
    "source",
    "entity_url",
    "connections",
];

/// Upstream scan targets in order: `(node_type, csv substring)`.
pub const TARGETS: [(&str, &str); 3] = [
    ("Entity", "nodes-entities"),
    ("Officer", "nodes-officers"),
    ("Intermediary", "nodes-intermediaries"),
];

/// Search options (upstream `fetch()` parameters plus the `out` path).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FetchOptions {
    pub entity: Option<String>,
    pub officer: Option<String>,
    pub jurisdiction: Option<String>,
    pub limit: usize,
    pub out_path: String,
    pub cache_dir: PathBuf,
    pub force_refresh: bool,
}

impl FetchOptions {
    pub fn new(out_path: impl Into<String>, cache_dir: PathBuf) -> Self {
        Self {
            entity: None,
            officer: None,
            jurisdiction: None,
            limit: DEFAULT_LIMIT,
            out_path: out_path.into(),
            cache_dir,
            force_refresh: false,
        }
    }
}

/// Typed fetch failures. User-error text matches the upstream `argparse`
/// message exactly; transport text never carries secrets (RULES §8).
#[derive(Debug, thiserror::Error)]
pub enum IcijOffshoreError {
    /// Upstream `p.error(...)` when none of the three filters is supplied.
    #[error("must supply at least one of --entity / --officer / --jurisdiction")]
    MustSupply,
    /// Cache download failure (redacted to host/status).
    #[error("{0}")]
    Transport(String),
    /// Bulk ZIP open/read/decode failure.
    #[error("cannot read ICIJ bulk ZIP: {0}")]
    Zip(String),
    /// Output CSV write failure.
    #[error("cannot write ICIJ output: {0}")]
    Io(String),
}

/// Upstream `p.error(...)` text.
pub fn must_supply_message() -> &'static str {
    "must supply at least one of --entity / --officer / --jurisdiction"
}

/// Upstream `main` stdout line.
pub fn wrote_message(count: usize, out: &str) -> String {
    format!("Wrote {count} ICIJ Offshore Leaks rows to {out}")
}

/// Upstream `_download` stderr notice.
pub fn downloading_message(zip_path: &Path) -> String {
    format!(
        "Downloading ICIJ bulk database (~70 MB) to {}",
        zip_path.display()
    )
}

/// Python `repr()` for the empty-result message: single quotes with
/// backslash, quote, newline, carriage-return, and tab escapes.
pub fn python_repr(raw: &str) -> String {
    let mut inner = String::with_capacity(raw.len());
    for c in raw.chars() {
        match c {
            '\\' => inner.push_str("\\\\"),
            '\'' => inner.push_str("\\'"),
            '\n' => inner.push_str("\\n"),
            '\r' => inner.push_str("\\r"),
            '\t' => inner.push_str("\\t"),
            _ => inner.push(c),
        }
    }
    format!("'{inner}'")
}

/// Upstream zero-rows stderr text (`{entity!r}` style bits, joined).
pub fn empty_matches_message(
    entity: Option<&str>,
    officer: Option<&str>,
    jurisdiction: Option<&str>,
) -> String {
    let mut bits = Vec::new();
    if let Some(e) = entity.filter(|s| !s.is_empty()) {
        bits.push(format!("entity={}", python_repr(e)));
    }
    if let Some(o) = officer.filter(|s| !s.is_empty()) {
        bits.push(format!("officer={}", python_repr(o)));
    }
    if let Some(j) = jurisdiction.filter(|s| !s.is_empty()) {
        bits.push(format!("jurisdiction={}", python_repr(j)));
    }
    format!(
        "ICIJ: 0 matches for {}. The bulk database covers offshore leaks (Panama, Paradise, Pandora, Bahamas, Offshore Leaks). Most private US individuals are NOT in it.",
        bits.join(", ")
    )
}

/// Upstream `_cache_dir()`: `$HERMES_OSINT_CACHE/icij`, else
/// `~/.cache/hermes-osint/icij`. Empty env values fall through like falsy.
pub fn cache_dir_from_env(env_value: Option<&str>, home: &Path) -> PathBuf {
    match env_value {
        Some(base) if !base.is_empty() => Path::new(base).join(CACHE_SUBDIR),
        _ => home.join(".cache").join("hermes-osint").join(CACHE_SUBDIR),
    }
}

/// Production cache dir (reads `HERMES_OSINT_CACHE` and `HOME`).
pub fn default_cache_dir() -> PathBuf {
    let home = std::env::var("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("."));
    cache_dir_from_env(std::env::var(CACHE_ENV_VAR).ok().as_deref(), &home)
}

/// Upstream `_normalize_query`: upper, non-word/non-space to space, collapse.
pub fn normalize_query(raw: &str) -> String {
    let mut spaced = String::with_capacity(raw.len());
    for c in raw.to_uppercase().chars() {
        if c.is_alphanumeric() || c == '_' || c.is_whitespace() {
            spaced.push(c);
        } else {
            spaced.push(' ');
        }
    }
    spaced.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Upstream `_match`: `needle_norm in hay.upper()`.
pub fn needle_matches(needle_norm: &str, hay: &str) -> bool {
    hay.to_uppercase().contains(needle_norm)
}

/// Upstream `fetch()` needle list: `(kind, normalized)` for each non-empty
/// filter. Empty strings contribute nothing (falsy upstream).
pub fn build_needles(
    entity: Option<&str>,
    officer: Option<&str>,
) -> Vec<(String, String)> {
    let mut needles = Vec::new();
    if let Some(e) = entity.filter(|s| !s.is_empty()) {
        needles.push(("Entity".to_string(), normalize_query(e)));
    }
    if let Some(o) = officer.filter(|s| !s.is_empty()) {
        needles.push(("Officer".to_string(), normalize_query(o)));
    }
    needles
}

/// Upstream `jur_norm`: normalized only when a jurisdiction filter is present
/// (possibly empty when it holds no word characters — still `Some`).
pub fn normalize_jurisdiction(jurisdiction: Option<&str>) -> Option<String> {
    jurisdiction
        .filter(|s| !s.is_empty())
        .map(normalize_query)
}

/// Upstream `if not (a.entity or a.officer or a.jurisdiction)` gate.
pub fn has_search_target(
    entity: Option<&str>,
    officer: Option<&str>,
    jurisdiction: Option<&str>,
) -> bool {
    [entity, officer, jurisdiction]
        .iter()
        .any(|v| v.is_some_and(|s| !s.is_empty()))
}

/// Upstream `_download` reuse decision: cached, not forced, younger than
/// 30 days (`age_days < 30` is strict).
pub fn should_reuse_zip(exists: bool, force_refresh: bool, age_days: f64) -> bool {
    exists && !force_refresh && age_days < STALE_DAYS
}

/// Upstream `_open_csv`: first entry whose lowercase name contains the
/// lowercase pattern and ends with `.csv`.
pub fn select_csv_index(names: &[&str], pattern: &str) -> Option<usize> {
    let pat = pattern.to_lowercase();
    names.iter().position(|n| {
        let lower = n.to_lowercase();
        lower.contains(pat.as_str()) && lower.ends_with(".csv")
    })
}

/// Host of `url` for redacted error text (scheme-split only, no `url` crate).
pub fn host_of(url: &str) -> &str {
    let after_scheme = url.split_once("://").map(|(_, rest)| rest).unwrap_or(url);
    let end = after_scheme
        .find(|c| c == '/' || c == '?' || c == '#')
        .unwrap_or(after_scheme.len());
    &after_scheme[..end]
}

/// One CSV row, in [`COLUMNS`] order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IcijRow {
    pub node_id: String,
    pub name: String,
    pub node_type: String,
    pub country_codes: String,
    pub countries: String,
    pub jurisdiction: String,
    pub incorporation_date: String,
    pub inactivation_date: String,
    pub source: String,
    pub entity_url: String,
    pub connections: String,
}

impl IcijRow {
    /// Field values in [`COLUMNS`] order.
    pub fn to_record(&self) -> [String; 11] {
        [
            self.node_id.clone(),
            self.name.clone(),
            self.node_type.clone(),
            self.country_codes.clone(),
            self.countries.clone(),
            self.jurisdiction.clone(),
            self.incorporation_date.clone(),
            self.inactivation_date.clone(),
            self.source.clone(),
            self.entity_url.clone(),
            self.connections.clone(),
        ]
    }
}

/// A CSV entry read from the bulk ZIP (name plus decoded text).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NamedCsv {
    pub name: String,
    pub text: String,
}

fn cell(record: &HashMap<String, String>, key: &str) -> String {
    record.get(key).cloned().unwrap_or_default()
}

/// First non-empty of `a`, `b` (Python `a or b` on strings), else `""`.
fn first_present(a: Option<&str>, b: Option<&str>) -> &str {
    match a {
        Some(s) if !s.is_empty() => s,
        _ => match b {
            Some(s) if !s.is_empty() => s,
            _ => "",
        },
    }
}

/// Upstream per-row mapping. `None` when the stripped name is empty.
pub fn map_record(node_type: &str, record: &HashMap<String, String>) -> Option<IcijRow> {
    let name = cell(record, "name").trim().to_string();
    if name.is_empty() {
        return None;
    }
    let node_id = cell(record, "node_id").trim().to_string();
    let jur = first_present(
        record.get("jurisdiction_description").map(String::as_str),
        record.get("country_codes").map(String::as_str),
    )
    .trim()
    .to_string();
    let source = first_present(
        record.get("sourceID").map(String::as_str),
        record.get("source").map(String::as_str),
    )
    .to_string();
    let entity_url = if node_id.is_empty() {
        String::new()
    } else {
        format!("https://offshoreleaks.icij.org/nodes/{node_id}")
    };
    Some(IcijRow {
        node_id,
        name,
        node_type: node_type.to_string(),
        country_codes: cell(record, "country_codes"),
        countries: cell(record, "countries"),
        jurisdiction: jur,
        incorporation_date: cell(record, "incorporation_date"),
        inactivation_date: cell(record, "inactivation_date"),
        source,
        entity_url,
        connections: String::new(),
    })
}

/// Split CSV text into rows (quote-aware; `""` is an escaped quote, quotes
/// only special at field start, `\r`, `\n`, `\r\n` all end rows).
fn parse_csv_rows(text: &str) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let mut field = String::new();
    let mut row: Vec<String> = Vec::new();
    let mut in_quotes = false;
    let mut row_open = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        row_open = true;
        if in_quotes {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    field.push('"');
                } else {
                    in_quotes = false;
                }
            } else {
                field.push(c);
            }
        } else if c == '"' && field.is_empty() {
            in_quotes = true;
        } else if c == ',' {
            row.push(std::mem::take(&mut field));
        } else if c == '\n' || c == '\r' {
            if c == '\r' && chars.peek() == Some(&'\n') {
                chars.next();
            }
            row.push(std::mem::take(&mut field));
            rows.push(std::mem::take(&mut row));
            row_open = false;
        } else {
            field.push(c);
        }
    }
    if row_open || !field.is_empty() || !row.is_empty() {
        row.push(field);
        rows.push(row);
    }
    rows
}

/// Upstream `csv.DictReader`: header row plus one map per row (short rows
/// pad with `""`, extra cells ignored).
pub fn parse_csv(text: &str) -> (Vec<String>, Vec<HashMap<String, String>>) {
    let mut rows = parse_csv_rows(text);
    if rows.is_empty() {
        return (Vec::new(), Vec::new());
    }
    let header = rows.remove(0);
    let maps = rows
        .into_iter()
        .map(|fields| {
            header
                .iter()
                .enumerate()
                .map(|(i, h)| {
                    (
                        h.clone(),
                        fields.get(i).cloned().unwrap_or_default(),
                    )
                })
                .collect()
        })
        .collect();
    (header, maps)
}

/// Upstream `csv.DictWriter` `QUOTE_MINIMAL` escaping.
pub fn csv_escape_field(field: &str) -> String {
    if field.contains(|c| c == '"' || c == ',' || c == '\n' || c == '\r') {
        format!("\"{}\"", field.replace('"', "\"\""))
    } else {
        field.to_string()
    }
}

/// Header + rows with `\r\n` (the `csv` module default `lineterminator`).
pub fn render_csv(rows: &[IcijRow]) -> String {
    let mut out = String::new();
    out.push_str(&COLUMNS.join(","));
    out.push_str("\r\n");
    for row in rows {
        let record = row.to_record();
        let line: Vec<String> = record.iter().map(|f| csv_escape_field(f)).collect();
        out.push_str(&line.join(","));
        out.push_str("\r\n");
    }
    out
}

/// Upstream CSV write: `mkdir -p` the parent, header + rows.
pub fn write_rows_csv(out_path: &Path, rows: &[IcijRow]) -> io::Result<()> {
    if let Some(parent) = out_path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    std::fs::write(out_path, render_csv(rows))
}

/// Upstream fetch loop over [`TARGETS`], in order: per-target needle skip
/// (`needles and not applicable and not jur_norm`), first matching CSV,
/// substring name match (falling back to all needles when the target has
/// none), jurisdiction filter over `jurisdiction` then `countries`, and the
/// shared `limit` with inner + outer breaks.
pub fn collect_matches(
    csvs: &[NamedCsv],
    needles: &[(String, String)],
    jurisdiction: Option<&str>,
    limit: usize,
) -> Vec<IcijRow> {
    let jur_norm = normalize_jurisdiction(jurisdiction);
    let has_jur = jur_norm.as_deref().is_some_and(|s| !s.is_empty());
    let names: Vec<&str> = csvs.iter().map(|c| c.name.as_str()).collect();
    let mut rows: Vec<IcijRow> = Vec::new();
    for (node_type, substring) in TARGETS {
        // `relevant` covers every needle kind the target loop can hold
        // (`{node_type, "Entity", "Officer"}`); kinds are only ever
        // Entity/Officer, so this is all needles — kept literal.
        let relevant: Vec<&str> = needles
            .iter()
            .filter(|(k, _)| {
                k.as_str() == node_type || k.as_str() == "Entity" || k.as_str() == "Officer"
            })
            .map(|(_, n)| n.as_str())
            .collect();
        let applicable: Vec<&str> = needles
            .iter()
            .filter(|(k, _)| k.as_str() == node_type)
            .map(|(_, n)| n.as_str())
            .collect();
        if !needles.is_empty() && applicable.is_empty() && !has_jur {
            continue;
        }
        let Some(idx) = select_csv_index(&names, substring) else {
            continue;
        };
        let (_, maps) = parse_csv(&csvs[idx].text);
        // `applicable or relevant`, exactly like upstream.
        let active = if applicable.is_empty() {
            relevant.as_slice()
        } else {
            applicable.as_slice()
        };
        for record in &maps {
            let name = cell(record, "name").trim().to_string();
            if name.is_empty() {
                continue;
            }
            let name_u = name.to_uppercase();
            let mut matched = false;
            for n in active {
                if needle_matches(n, &name_u) {
                    matched = true;
                    break;
                }
            }
            if needles.is_empty() {
                matched = true;
            }
            if !matched {
                continue;
            }
            if has_jur {
                let want = jur_norm.as_deref().unwrap_or_default();
                let jur = first_present(
                    record.get("jurisdiction_description").map(String::as_str),
                    record.get("country_codes").map(String::as_str),
                )
                .trim()
                .to_uppercase();
                let countries = cell(record, "countries").to_uppercase();
                if !jur.contains(want) && !countries.contains(want) {
                    continue;
                }
            }
            if let Some(row) = map_record(node_type, record) {
                rows.push(row);
                if rows.len() >= limit {
                    break;
                }
            }
        }
        if rows.len() >= limit {
            break;
        }
    }
    rows
}

/// Upstream `fetch()` with injected seams (file writes are real; network,
/// ZIP reads, and stderr are injected). Zero rows still writes the header
/// and warns with the exact upstream text.
pub fn fetch_to_csv_with<F, L>(
    opts: &FetchOptions,
    ensure_zip: F,
    load_entries: L,
    warn: &mut dyn FnMut(String),
) -> Result<usize, IcijOffshoreError>
where
    F: Fn(&Path, bool, &mut dyn FnMut(String)) -> Result<PathBuf, String>,
    L: Fn(&Path) -> Result<Vec<NamedCsv>, String>,
{
    if !has_search_target(
        opts.entity.as_deref(),
        opts.officer.as_deref(),
        opts.jurisdiction.as_deref(),
    ) {
        return Err(IcijOffshoreError::MustSupply);
    }
    let zip_path = ensure_zip(&opts.cache_dir, opts.force_refresh, warn)
        .map_err(IcijOffshoreError::Transport)?;
    let entries = load_entries(&zip_path).map_err(IcijOffshoreError::Zip)?;
    let needles = build_needles(opts.entity.as_deref(), opts.officer.as_deref());
    let rows = collect_matches(
        &entries,
        &needles,
        opts.jurisdiction.as_deref(),
        opts.limit,
    );
    let out_path = Path::new(&opts.out_path);
    write_rows_csv(out_path, &rows)
        .map_err(|e| IcijOffshoreError::Io(e.to_string()))?;
    if rows.is_empty() {
        warn(empty_matches_message(
            opts.entity.as_deref(),
            opts.officer.as_deref(),
            opts.jurisdiction.as_deref(),
        ));
    }
    Ok(rows.len())
}

/// Upstream `_download`: reuse a fresh cached ZIP, else stream the bulk
/// download to `full-oldb.zip.tmp` and atomically replace.
pub fn ensure_cached_zip(
    cache_dir: &Path,
    force_refresh: bool,
    warn: &mut dyn FnMut(String),
) -> Result<PathBuf, String> {
    std::fs::create_dir_all(cache_dir)
        .map_err(|e| format!("cannot create ICIJ cache dir {}: {e}", cache_dir.display()))?;
    let zip_path = cache_dir.join(ZIP_NAME);
    if zip_path.exists() && !force_refresh {
        let age_days = std::fs::metadata(&zip_path)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .map(|d| d.as_secs_f64() / 86400.0);
        if age_days.is_some_and(|a| should_reuse_zip(true, false, a)) {
            return Ok(zip_path);
        }
    }
    warn(downloading_message(&zip_path));
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(120))
        .build()
        .map_err(|e| format!("ICIJ request build failed: {e}"))?;
    let mut resp = client
        .get(BULK_URL)
        .header(reqwest::header::USER_AGENT, USER_AGENT)
        .send()
        .map_err(|e| format!("ICIJ download failed: {e}"))?;
    let status = resp.status();
    if !status.is_success() {
        return Err(format!(
            "ICIJ HTTP {} from {}",
            status.as_u16(),
            host_of(BULK_URL)
        ));
    }
    let tmp = zip_path.with_extension(TMP_SUFFIX);
    let mut fh = std::fs::File::create(&tmp)
        .map_err(|e| format!("cannot write ICIJ download tmp: {e}"))?;
    resp.copy_to(&mut fh)
        .map_err(|e| format!("ICIJ download failed: {e}"))?;
    drop(fh);
    std::fs::rename(&tmp, &zip_path)
        .map_err(|e| format!("cannot replace ICIJ bulk ZIP: {e}"))?;
    Ok(zip_path)
}

/// Read every `.csv` entry from the bulk ZIP (lossy UTF-8, like
/// `errors="replace"`).
pub fn load_zip_csvs(zip_path: &Path) -> Result<Vec<NamedCsv>, String> {
    let file = std::fs::File::open(zip_path)
        .map_err(|e| format!("cannot open {}: {e}", zip_path.display()))?;
    let mut zf = zip::ZipArchive::new(file)
        .map_err(|e| format!("cannot open {}: {e}", zip_path.display()))?;
    let mut out = Vec::new();
    for i in 0..zf.len() {
        let mut entry = zf
            .by_index(i)
            .map_err(|e| format!("cannot read entry: {e}"))?;
        if entry.is_dir() {
            continue;
        }
        let name = entry.name().to_string();
        if !name.to_lowercase().ends_with(".csv") {
            continue;
        }
        let mut buf = Vec::new();
        entry
            .read_to_end(&mut buf)
            .map_err(|e| format!("cannot read {name}: {e}"))?;
        out.push(NamedCsv {
            name,
            text: String::from_utf8_lossy(&buf).into_owned(),
        });
    }
    Ok(out)
}

/// Production entry point: real cache/download, real ZIP, stderr warnings.
pub fn fetch_to_csv(opts: &FetchOptions) -> Result<usize, IcijOffshoreError> {
    fetch_to_csv_with(
        opts,
        |dir, force, warn| ensure_cached_zip(dir, force, warn),
        load_zip_csvs,
        &mut |msg| eprintln!("{msg}"),
    )
}
