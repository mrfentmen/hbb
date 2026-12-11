//! OFAC SDN list fetcher (OSINT investigation skill script).
//!
//! PARITY: `optional-skills/research/osint-investigation/scripts/fetch_ofac_sdn.py`
//! @ a6d60ed (175 LOC, ported 1:1).
//!
//! Fetches the OFAC Specially Designated Nationals CSV plus the address
//! (`add.csv`) and alias (`alt.csv`) companions, joins them on `ent_num`,
//! applies the upstream `--program` / `--entity-type` filters, extracts
//! DOB/POB from individual remarks, and writes the 12-column normalized CSV.
//!
//! DOCUMENTED DIVERGENCES:
//! - Upstream transport is `_http.get` (`scripts/_http.py` @ a6d60ed: UA
//!   enforcement, 429 raised immediately with a body snippet, 5xx retried
//!   with `Retry-After` else `1.5 ** (attempt + 1)`, `URLError` retried).
//!   That retry lives in [`BlockingOfacHttp`] here (60 s timeout per the
//!   script's `get(..., timeout=60)`); the join/filter/DOB/CSV shape below
//!   is verbatim.
//! - Upstream decodes bodies with `latin-1` (never fails); [`decode_latin1`]
//!   maps each byte to U+0000..U+00FF the same way.
//! - Upstream CSV uses the `csv` module `excel` dialect; parsing and the
//!   `QUOTE_MINIMAL` writer (`"` doubling, `\r\n`) are implemented on std
//!   only, so no `csv` dependency was added.
//! - Python `str.strip()` vs Rust `trim()` differ on exotic Unicode
//!   whitespace; OFAC fields use ASCII spaces, so behavior matches.
//! - The upstream `--program` filter bug is preserved: membership is tested
//!   against `progs.upper().split(";")` with no per-item trim, so
//!   `"SDGT; IRAN"` does not match `--program IRAN` (leading space).
//! - Error text never carries URLs or bodies beyond the 429 snippet cap
//!   (RULES §8); the 429 wording keeps the upstream shape.

use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::time::Duration;

/// Upstream `SDN_URL`.
pub const SDN_URL: &str = "https://www.treasury.gov/ofac/downloads/sdn.csv";
/// Upstream `ADD_URL`.
pub const ADD_URL: &str = "https://www.treasury.gov/ofac/downloads/add.csv";
/// Upstream `ALT_URL`.
pub const ALT_URL: &str = "https://www.treasury.gov/ofac/downloads/alt.csv";

/// Upstream `SDN_COLS` (12 columns, no header row upstream).
pub const SDN_COLS: [&str; 12] = [
    "ent_num",
    "sdn_name",
    "sdn_type",
    "program",
    "title",
    "call_sign",
    "vess_type",
    "tonnage",
    "grt",
    "vess_flag",
    "vess_owner",
    "remarks",
];

/// Upstream `ADD_COLS`.
pub const ADD_COLS: [&str; 6] = [
    "ent_num",
    "add_num",
    "address",
    "city_state_zip",
    "country",
    "add_remarks",
];

/// Upstream `ALT_COLS`.
pub const ALT_COLS: [&str; 5] = [
    "ent_num",
    "alt_num",
    "alt_type",
    "alt_name",
    "alt_remarks",
];

/// Upstream `COLUMNS` (output header, in order).
pub const COLUMNS: [&str; 12] = [
    "entity_id",
    "name",
    "entity_type",
    "program_list",
    "title",
    "nationalities",
    "aka_list",
    "addresses",
    "dob",
    "pob",
    "remarks",
    "last_updated",
];

/// Upstream `--entity-type` choices.
pub const VALID_ENTITY_TYPES: [&str; 4] = ["individual", "entity", "vessel", "aircraft"];

/// Upstream `_http.DEFAULT_UA`.
pub const DEFAULT_UA: &str = "hermes-osint-investigation/0.2 (+https://github.com/NousResearch/hermes-agent; set HERMES_OSINT_UA env var to identify yourself per Wikimedia / SEC fair-use guidance)";

/// Env override for the User-Agent (upstream `_http.get`).
pub const UA_ENV_VAR: &str = "HERMES_OSINT_UA";

/// Upstream `get(..., timeout=60)` for this script.
pub const REQUEST_TIMEOUT_SECS: u64 = 60;

/// Upstream `_http.get` retry budget (`max_retries=3`, i.e. up to 4 attempts).
pub const MAX_RETRIES: u32 = 3;

/// Upstream `_http.get` backoff base.
pub const BACKOFF_BASE: f64 = 1.5;

/// Upstream `fetch()` arguments (`--program`, `--entity-type`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FetchParams {
    pub program: Option<String>,
    pub entity_type: Option<String>,
}

/// Typed fetch failures. Transport text is redacted (RULES §8): first line
/// only, capped, never the full URL or token (there is no token here).
#[derive(Debug, thiserror::Error)]
pub enum OfacFetchError {
    /// Upstream argparse `choices` rejection for `--entity-type`.
    #[error("invalid entity type: {0}")]
    InvalidEntityType(String),
    /// HTTP transport / status / decode failure (URL redacted to host).
    #[error("OFAC request failed: {0}")]
    Transport(String),
    /// Upstream `_http.get` 429 path: raised immediately, body snippet kept.
    #[error("HTTP 429 rate-limited by www.treasury.gov. Slow down or supply a real API key. Body: {0}")]
    RateLimited(String),
    /// Output file could not be written.
    #[error("cannot write OFAC output: {0}")]
    Io(String),
}

impl From<std::io::Error> for OfacFetchError {
    fn from(e: std::io::Error) -> Self {
        OfacFetchError::Io(e.to_string())
    }
}

/// One normalized output row, in [`COLUMNS`] order.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct OfacRow {
    pub entity_id: String,
    pub name: String,
    pub entity_type: String,
    pub program_list: String,
    pub title: String,
    pub nationalities: String,
    pub aka_list: String,
    pub addresses: String,
    pub dob: String,
    pub pob: String,
    pub remarks: String,
    pub last_updated: String,
}

impl OfacRow {
    /// Field values in [`COLUMNS`] order.
    pub fn to_record(&self) -> [String; 12] {
        [
            self.entity_id.clone(),
            self.name.clone(),
            self.entity_type.clone(),
            self.program_list.clone(),
            self.title.clone(),
            self.nationalities.clone(),
            self.aka_list.clone(),
            self.addresses.clone(),
            self.dob.clone(),
            self.pob.clone(),
            self.remarks.clone(),
            self.last_updated.clone(),
        ]
    }
}

/// Effective User-Agent: `HERMES_OSINT_UA` or [`DEFAULT_UA`].
pub fn user_agent() -> String {
    std::env::var(UA_ENV_VAR).unwrap_or_else(|_| DEFAULT_UA.to_string())
}

/// Upstream `--entity-type` choices check.
pub fn is_valid_entity_type(value: &str) -> bool {
    VALID_ENTITY_TYPES.contains(&value)
}

/// Upstream argparse validation: `None` passes; anything outside the four
/// choices fails (argparse would exit 2; here it is a typed error).
pub fn validate_entity_type(value: Option<&str>) -> Result<(), OfacFetchError> {
    match value {
        None => Ok(()),
        Some(v) if v.is_empty() => Ok(()),
        Some(v) if is_valid_entity_type(v) => Ok(()),
        Some(v) => Err(OfacFetchError::InvalidEntityType(v.to_string())),
    }
}

/// Upstream `_strip_quotes`: strip whitespace, remove one surrounding
/// `"` pair, then map the `"-0-"` sentinel to `""`.
pub fn strip_quotes(raw: &str) -> String {
    let s = raw.trim();
    let unquoted = if s.len() >= 2 && s.starts_with('"') && s.ends_with('"') {
        &s[1..s.len() - 1]
    } else {
        s
    };
    if unquoted == "-0-" {
        String::new()
    } else {
        unquoted.to_string()
    }
}

/// Upstream `.decode("latin-1", errors="replace")`: every byte maps to the
/// same codepoint, so decoding never fails.
pub fn decode_latin1(bytes: &[u8]) -> String {
    bytes.iter().map(|&b| b as char).collect()
}

/// Parse one CSV body with the `excel` dialect upstream `csv.reader` uses:
/// `,` delimiter, `"` quotechar, `""` escape, embedded `\n`/`\r\n` inside
/// quotes kept, `\r\n` or `\n` ending a record when outside quotes.
pub fn parse_csv_records(text: &str) -> Vec<Vec<String>> {
    let mut records: Vec<Vec<String>> = Vec::new();
    let mut record: Vec<String> = Vec::new();
    let mut field = String::new();
    let mut in_quotes = false;
    let mut chars = text.chars().peekable();
    let mut seen_any = false;
    while let Some(c) = chars.next() {
        seen_any = true;
        match c {
            '"' => {
                if in_quotes && chars.peek() == Some(&'"') {
                    field.push('"');
                    chars.next();
                } else {
                    in_quotes = !in_quotes;
                }
            }
            ',' if !in_quotes => {
                record.push(std::mem::take(&mut field));
            }
            '\r' if !in_quotes => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                record.push(std::mem::take(&mut field));
                records.push(std::mem::take(&mut record));
                seen_any = false;
            }
            '\n' if !in_quotes => {
                record.push(std::mem::take(&mut field));
                records.push(std::mem::take(&mut record));
                seen_any = false;
            }
            _ => field.push(c),
        }
    }
    if seen_any || !field.is_empty() || !record.is_empty() {
        record.push(field);
        records.push(record);
    }
    records
}

/// Upstream `_read_csv` shaping (minus the network): skip truly empty rows
/// (`if not row`), then pad with `""` or truncate to `columns.len()` and
/// zip into dicts.
pub fn map_csv_records(
    records: Vec<Vec<String>>,
    columns: &[&str],
) -> Vec<HashMap<String, String>> {
    let mut out = Vec::with_capacity(records.len());
    for row in records {
        if row.is_empty() {
            continue;
        }
        let mut padded = row;
        padded.truncate(columns.len());
        while padded.len() < columns.len() {
            padded.push(String::new());
        }
        let mut map = HashMap::with_capacity(columns.len());
        for (key, value) in columns.iter().zip(padded.into_iter()) {
            map.insert((*key).to_string(), value);
        }
        out.push(map);
    }
    out
}

/// Parse + shape one CSV body (the `_read_csv` body after `get`).
pub fn read_csv_mapped(body: &str, columns: &[&str]) -> Vec<HashMap<String, String>> {
    map_csv_records(parse_csv_records(body), columns)
}

/// Upstream `_TYPE_MAP.get(stripped.lower(), stripped)`: the four known
/// types map to themselves; anything else passes through with case kept.
pub fn normalize_entity_type(raw: &str) -> String {
    let stripped = strip_quotes(raw);
    let lowered = stripped.to_lowercase();
    match lowered.as_str() {
        "individual" | "entity" | "vessel" | "aircraft" => lowered,
        _ => stripped,
    }
}

/// Upstream program filter, bug included:
/// `program.upper() not in progs.upper().split(";")`.
/// `None`/empty filter matches everything.
pub fn program_matches(progs_stripped: &str, filter: Option<&str>) -> bool {
    match filter {
        None => true,
        Some(f) if f.is_empty() => true,
        Some(f) => {
            let needle = f.to_uppercase();
            progs_stripped
                .to_uppercase()
                .split(';')
                .any(|cell| cell == needle)
        }
    }
}

/// Upstream output cell:
/// `"; ".join(p.strip() for p in progs.split(";") if p.strip())`.
pub fn format_program_list(progs_stripped: &str) -> String {
    progs_stripped
        .split(';')
        .map(|p| p.trim())
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join("; ")
}

/// Upstream DOB/POB scrape from individual remarks: split on `;`, strip
/// each chunk, take the text after the first whitespace run for `DOB...`
/// / `POB...` chunks (last one wins). Non-individuals yield `("", "")`.
pub fn extract_dob_pob(normalized_type: &str, remarks_stripped: &str) -> (String, String) {
    if normalized_type != "individual" || remarks_stripped.is_empty() {
        return (String::new(), String::new());
    }
    let mut dob = String::new();
    let mut pob = String::new();
    for chunk in remarks_stripped.split(';') {
        let ch = chunk.trim();
        let upper = ch.to_uppercase();
        if upper.starts_with("DOB") {
            dob = text_after_first_space(ch);
        } else if upper.starts_with("POB") {
            pob = text_after_first_space(ch);
        }
    }
    (dob, pob)
}

fn text_after_first_space(chunk: &str) -> String {
    if !chunk.contains(char::is_whitespace) {
        return String::new();
    }
    let mut parts = chunk.splitn(2, char::is_whitespace);
    parts.next();
    parts.next().unwrap_or("").trim_start().to_string()
}

fn cell(map: &HashMap<String, String>, key: &str) -> String {
    map.get(key).cloned().unwrap_or_default()
}

/// Upstream address grouping: `", ".join` of the non-empty stripped
/// `address` / `city_state_zip` / `country` parts, keyed by stripped
/// `ent_num`. Entries with no parts are dropped.
pub fn group_addresses(
    add_records: &[HashMap<String, String>],
) -> HashMap<String, Vec<String>> {
    let mut out: HashMap<String, Vec<String>> = HashMap::new();
    for a in add_records {
        let ent = strip_quotes(&cell(a, "ent_num"));
        let mut parts = Vec::new();
        for key in ["address", "city_state_zip", "country"] {
            let v = strip_quotes(&cell(a, key));
            if !v.is_empty() {
                parts.push(v);
            }
        }
        if !parts.is_empty() {
            out.entry(ent).or_default().push(parts.join(", "));
        }
    }
    out
}

/// Upstream alias grouping: non-empty stripped `alt_name` values keyed by
/// stripped `ent_num`, in encounter order.
pub fn group_akas(aka_records: &[HashMap<String, String>]) -> HashMap<String, Vec<String>> {
    let mut out: HashMap<String, Vec<String>> = HashMap::new();
    for k in aka_records {
        let ent = strip_quotes(&cell(k, "ent_num"));
        let name = strip_quotes(&cell(k, "alt_name"));
        if !name.is_empty() {
            out.entry(ent).or_default().push(name);
        }
    }
    out
}

/// Upstream `fetch()` join/filter core over already-fetched tables.
/// Skips blank `ent_num`, applies the entity-type and program filters,
/// then builds the 12-column rows.
pub fn build_rows(
    sdn_records: &[HashMap<String, String>],
    add_records: &[HashMap<String, String>],
    aka_records: &[HashMap<String, String>],
    program: Option<&str>,
    entity_type: Option<&str>,
) -> Vec<OfacRow> {
    let addr_by_ent = group_addresses(add_records);
    let aka_by_ent = group_akas(aka_records);
    let mut rows = Vec::new();
    for r in sdn_records {
        let ent_num = strip_quotes(&cell(r, "ent_num"));
        if ent_num.is_empty() {
            continue;
        }
        let sdn_type = normalize_entity_type(&cell(r, "sdn_type"));
        if let Some(want) = entity_type {
            if !want.is_empty() && sdn_type != want {
                continue;
            }
        }
        let progs = strip_quotes(&cell(r, "program"));
        if !program_matches(&progs, program) {
            continue;
        }
        let remarks = strip_quotes(&cell(r, "remarks"));
        let (dob, pob) = extract_dob_pob(&sdn_type, &remarks);
        rows.push(OfacRow {
            entity_id: ent_num.clone(),
            name: strip_quotes(&cell(r, "sdn_name")),
            entity_type: sdn_type,
            program_list: format_program_list(&progs),
            title: strip_quotes(&cell(r, "title")),
            nationalities: String::new(),
            aka_list: aka_by_ent.get(&ent_num).map(|v| v.join("; ")).unwrap_or_default(),
            addresses: addr_by_ent
                .get(&ent_num)
                .map(|v| v.join("; "))
                .unwrap_or_default(),
            dob,
            pob,
            remarks,
            last_updated: String::new(),
        });
    }
    rows
}

/// Quote one CSV field like Python `QUOTE_MINIMAL`.
pub fn escape_csv_field(field: &str) -> String {
    if field.contains('"') || field.contains(',') || field.contains('\n') || field.contains('\r') {
        format!("\"{}\"", field.replace('"', "\"\""))
    } else {
        field.to_string()
    }
}

/// Render rows as CSV text with header and `\r\n` line endings (upstream
/// `csv.DictWriter` defaults).
pub fn rows_to_csv(rows: &[OfacRow]) -> String {
    let mut out = String::new();
    out.push_str(&COLUMNS.join(","));
    out.push_str("\r\n");
    for row in rows {
        let record = row.to_record();
        let line: Vec<String> = record.iter().map(|f| escape_csv_field(f)).collect();
        out.push_str(&line.join(","));
        out.push_str("\r\n");
    }
    out
}

/// Write rows to `out_path`, creating parents (upstream
/// `Path(out_path).parent.mkdir(parents=True, exist_ok=True)`).
pub fn write_rows_csv(out_path: &Path, rows: &[OfacRow]) -> Result<(), OfacFetchError> {
    if let Some(parent) = out_path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|e| OfacFetchError::Io(e.to_string()))?;
        }
    }
    fs::write(out_path, rows_to_csv(rows)).map_err(|e| OfacFetchError::Io(e.to_string()))
}

/// Upstream stdout confirmation (`print(f"Wrote {n} OFAC SDN rows to ...")`).
pub fn wrote_message(count: usize, out_path: &Path) -> String {
    format!("Wrote {count} OFAC SDN rows to {}", out_path.display())
}

/// Host part of a URL for redacted error text.
pub fn host_of(url: &str) -> &str {
    let after_scheme = url.split_once("://").map(|(_, rest)| rest).unwrap_or(url);
    let end = after_scheme
        .find(|c| c == '/' || c == '?' || c == '#')
        .unwrap_or(after_scheme.len());
    &after_scheme[..end]
}

/// First line, capped, with newlines flattened (never echo full URLs).
fn redact_error(message: &str) -> String {
    let first = message.lines().next().unwrap_or("request failed");
    first.replace('\r', " ").replace('\n', " ").chars().take(200).collect::<String>().trim().to_string()
}

/// Byte transport seam (the `from _http import get` import). Production
/// uses [`BlockingOfacHttp`]; tests inject recorded bodies.
pub trait OfacHttp: Send + Sync {
    fn get_bytes(&self, url: &str) -> Result<Vec<u8>, OfacFetchError>;
}

/// Real transport: `reqwest` blocking with rustls, the upstream UA,
/// 60 s timeout, up to 3 retries on 5xx honoring `Retry-After`, 429
/// surfaced immediately with a body snippet (upstream `_http.get`).
pub struct BlockingOfacHttp {
    client: reqwest::blocking::Client,
    user_agent: String,
}

impl BlockingOfacHttp {
    pub fn new(user_agent: Option<String>) -> Result<Self, OfacFetchError> {
        let client = reqwest::blocking::Client::builder()
            .timeout(Duration::from_secs(REQUEST_TIMEOUT_SECS))
            .redirect(reqwest::redirect::Policy::limited(10))
            .build()
            .map_err(|e| OfacFetchError::Transport(redact_error(&e.to_string())))?;
        Ok(Self {
            client,
            user_agent: user_agent.unwrap_or_else(user_agent),
        })
    }
}

impl OfacHttp for BlockingOfacHttp {
    fn get_bytes(&self, url: &str) -> Result<Vec<u8>, OfacFetchError> {
        let mut last_error: Option<OfacFetchError> = None;
        for attempt in 0..=MAX_RETRIES {
            let response = match self
                .client
                .get(url)
                .header(reqwest::header::USER_AGENT, self.user_agent.as_str())
                .send()
            {
                Ok(response) => response,
                Err(e) => {
                    let msg = if e.is_timeout() {
                        "OFAC request timed out".to_string()
                    } else {
                        format!("OFAC request failed: {}", redact_error(&e.to_string()))
                    };
                    if attempt < MAX_RETRIES {
                        let wait = BACKOFF_BASE.powi(attempt as i32 + 1);
                        if wait > 0.0 {
                            std::thread::sleep(Duration::from_secs_f64(wait));
                        }
                        last_error = Some(OfacFetchError::Transport(msg));
                        continue;
                    }
                    return Err(OfacFetchError::Transport(msg));
                }
            };
            let status = response.status().as_u16();
            if status == 429 {
                let body = response.text().unwrap_or_default();
                let snippet: String = body.chars().take(300).collect();
                return Err(OfacFetchError::RateLimited(snippet));
            }
            if matches!(status, 500 | 502 | 503 | 504) && attempt < MAX_RETRIES {
                let retry_after = response
                    .headers()
                    .get(reqwest::header::RETRY_AFTER)
                    .and_then(|v| v.to_str().ok())
                    .filter(|v| !v.trim().is_empty() && v.trim().bytes().all(|b| b.is_ascii_digit()));
                let wait = retry_after
                    .and_then(|v| v.trim().parse::<f64>().ok())
                    .unwrap_or_else(|| BACKOFF_BASE.powi(attempt as i32 + 1));
                if wait > 0.0 {
                    std::thread::sleep(Duration::from_secs_f64(wait));
                }
                last_error = Some(OfacFetchError::Transport(format!(
                    "HTTP {status} from {}",
                    host_of(url)
                )));
                continue;
            }
            if !(200..300).contains(&status) {
                return Err(OfacFetchError::Transport(format!(
                    "HTTP {status} from {}",
                    host_of(url)
                )));
            }
            return response
                .bytes()
                .map(|b| b.to_vec())
                .map_err(|e| OfacFetchError::Transport(redact_error(&e.to_string())));
        }
        Err(last_error.unwrap_or(OfacFetchError::Transport("unreachable".to_string())))
    }
}

/// Upstream `fetch()` with an injectable byte getter: fetch the three CSVs,
/// decode `latin-1`, join, filter, write, return the row count.
pub fn fetch_with_http(
    params: &FetchParams,
    out_path: &Path,
    http: &dyn OfacHttp,
) -> Result<usize, OfacFetchError> {
    validate_entity_type(params.entity_type.as_deref())?;
    let sdn_body = decode_latin1(&http.get_bytes(SDN_URL)?);
    let add_body = decode_latin1(&http.get_bytes(ADD_URL)?);
    let alt_body = decode_latin1(&http.get_bytes(ALT_URL)?);
    let sdn = read_csv_mapped(&sdn_body, &SDN_COLS);
    let adds = read_csv_mapped(&add_body, &ADD_COLS);
    let akas = read_csv_mapped(&alt_body, &ALT_COLS);
    let rows = build_rows(
        &sdn,
        &adds,
        &akas,
        params.program.as_deref(),
        params.entity_type.as_deref(),
    );
    write_rows_csv(out_path, &rows)?;
    Ok(rows.len())
}

/// Upstream `fetch()` with the real transport.
pub fn fetch(params: &FetchParams, out_path: &Path) -> Result<usize, OfacFetchError> {
    let http = BlockingOfacHttp::new(None)?;
    fetch_with_http(params, out_path, &http)
}
