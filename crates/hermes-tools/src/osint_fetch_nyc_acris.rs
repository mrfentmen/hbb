//! NYC ACRIS property-record fetcher.
//!
//! PARITY: `optional-skills/research/osint-investigation/scripts/fetch_nyc_acris.py`
//! @ a6d60ed (203 lines, whole module) plus the transport contract of sibling
//! `scripts/_http.py` @ a6d60ed (`get`/`get_json`: UA enforcement, 429 raised
//! immediately with body, 5xx retried with `Retry-After` else `1.5 ** attempt`).
//!
//! Observable behavior mirrored here:
//! - `PARTIES_URL` / `MASTER_URL` and the 16 `COLUMNS` in order; CSV written
//!   with a header row (`QUOTE_MINIMAL`, `\r\n` terminators).
//! - Parties `$where` built from upper-cased `LIKE` filters (`'` doubled),
//!   `party_type` only when one of `1`/`2`/`3`; `$limit` follows `$where`.
//! - Master enrichment batches doc ids 100 per request with
//!   `document_id in ('a','b',...)` and `$limit 100`; a failing chunk prints
//!   `ACRIS master lookup failed for chunk: ...` to stderr and continues.
//! - Row mapping is verbatim: `party_role` from `PARTY_TYPE`, borough names
//!   from `BOROUGH` (unknown codes pass through), `doc_date` /
//!   `recorded_date` truncated to 10 chars, `filing_url` empty without a doc
//!   id, `name`/`address` both absent rejected with
//!   `must supply --name or --address`, non-list parties payload rejected
//!   with `Unexpected ACRIS response: ...`, zero rows printing the NYC-only
//!   stderr notice.
//!
//! DOCUMENTED DIVERGENCES (same names as upstream seams):
//! - Upstream sleeps via `time.sleep` and reads `HERMES_OSINT_UA` inside
//!   `_http.get`; here the UA flows through [`BlockingAcrisHttp`] /
//!   [`user_agent`] so tests never touch the network.
//! - CSV quoting follows the `csv` module `QUOTE_MINIMAL` dialect upstream
//!   uses (quote fields holding `"`, `,`, `\r`, `\n`; `""` escape; `\r\n`
//!   terminators), implemented on std only — no `csv` dependency was added.
//! - Query encoding follows `urllib.parse.urlencode` (`quote_plus`: space to
//!   `+`, unreserved `[A-Za-z0-9_.~-]` bare, all else `%XX` uppercase hex).
//! - `x.get(k, "") or ""` falsy collapse (None/missing/`""`/`0`/`False`
//!   render empty; `True` renders `True`) lives in [`cell_text`]; the year
//!   fallback this pattern needs elsewhere does not apply here.
//! - HTTP failures on the parties request propagate as [`AcrisError`];
//!   only master-chunk failures are swallowed with the upstream stderr line.

use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::time::Duration;

use serde_json::Value;

/// Socrata Parties dataset (upstream `PARTIES_URL`).
pub const PARTIES_URL: &str = "https://data.cityofnewyork.us/resource/636b-3b5g.json";
/// Socrata Master dataset (upstream `MASTER_URL`).
pub const MASTER_URL: &str = "https://data.cityofnewyork.us/resource/bnx9-e6tj.json";

/// Upstream `_http.DEFAULT_UA`, sent on every request unless overridden.
pub const DEFAULT_UA: &str = concat!(
    "hermes-osint-investigation/0.2 ",
    "(+https://github.com/NousResearch/hermes-agent; ",
    "set HERMES_OSINT_UA env var to identify yourself per ",
    "Wikimedia / SEC fair-use guidance)"
);

/// Upstream argparse `--party-type` choices.
pub const VALID_PARTY_TYPES: [&str; 3] = ["1", "2", "3"];

/// Upstream `COLUMNS`, in order.
pub const COLUMNS: [&str; 16] = [
    "document_id",
    "name",
    "party_type",
    "party_role",
    "address_1",
    "address_2",
    "city",
    "state",
    "zip",
    "country",
    "doc_type",
    "doc_date",
    "recorded_date",
    "borough",
    "amount",
    "filing_url",
];

/// Upstream master batch size (`doc_ids[i : i + 100]`).
pub const MASTER_CHUNK_SIZE: usize = 100;
/// Upstream master `$limit` (`"100"`).
pub const MASTER_LIMIT: &str = "100";
/// Upstream CLI default (`--limit`, `200`).
pub const DEFAULT_LIMIT: i64 = 200;

/// Upstream `fetch()` arguments. CLI defaults live with the caller; this
/// struct only carries the resolved values.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FetchParams {
    pub name: Option<String>,
    pub address: Option<String>,
    pub party_type: Option<String>,
    pub limit: i64,
    pub enrich: bool,
}

impl Default for FetchParams {
    /// Upstream CLI defaults: `--limit 200`, enrichment on.
    fn default() -> Self {
        Self {
            name: None,
            address: None,
            party_type: None,
            limit: DEFAULT_LIMIT,
            enrich: true,
        }
    }
}

/// Typed fetch failures. Transport text never carries secrets: ACRIS needs
/// no credentials, so there is no token to redact.
#[derive(Debug, thiserror::Error)]
pub enum AcrisError {
    /// Upstream `fetch` guard when both filters are absent.
    #[error("must supply --name or --address")]
    MissingFilter,
    /// Upstream `SystemExit(f"Unexpected ACRIS response: {parties!r}")`.
    #[error("Unexpected ACRIS response: {0}")]
    UnexpectedResponse(String),
    /// HTTP transport / status / decode / JSON failure.
    #[error("{0}")]
    Transport(String),
    /// Output file could not be written.
    #[error("cannot write ACRIS output: {0}")]
    Io(String),
}

/// Upstream `--party-type` choices (`argparse` `choices=["1","2","3"]`).
pub fn is_valid_party_type(party_type: &str) -> bool {
    VALID_PARTY_TYPES.contains(&party_type)
}

/// Upstream `fetch()` filter check (`if not (name or address)`).
pub fn validate_filters(name: Option<&str>, address: Option<&str>) -> Result<(), AcrisError> {
    let has_name = name.is_some_and(|v| !v.is_empty());
    let has_address = address.is_some_and(|v| !v.is_empty());
    if has_name || has_address {
        Ok(())
    } else {
        Err(AcrisError::MissingFilter)
    }
}

/// Upstream `value.upper().replace("'", "''")` for `LIKE` filters.
pub fn escape_like_term(value: &str) -> String {
    value.to_uppercase().replace('\'', "''")
}

/// Upstream `$where` assembly (`" AND ".join(where_clauses)`); `None` when
/// no clause exists (callers reject that case via [`validate_filters`]).
pub fn build_where_clause(
    name: Option<&str>,
    address: Option<&str>,
    party_type: Option<&str>,
) -> Option<String> {
    let mut clauses: Vec<String> = Vec::new();
    if let Some(name) = name.filter(|v| !v.is_empty()) {
        clauses.push(format!("upper(name) like '%{}%'", escape_like_term(name)));
    }
    if let Some(address) = address.filter(|v| !v.is_empty()) {
        clauses.push(format!(
            "upper(address_1) like '%{}%'",
            escape_like_term(address)
        ));
    }
    if let Some(party) = party_type.filter(|v| is_valid_party_type(v)) {
        clauses.push(format!("party_type='{party}'"));
    }
    if clauses.is_empty() {
        None
    } else {
        Some(clauses.join(" AND "))
    }
}

/// `urllib.parse.urlencode` equivalent (`quote_plus`): spaces to `+`,
/// `[A-Za-z0-9_.~-]` bare, everything else `%XX` (uppercase hex).
pub fn quote_plus(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char);
            }
            b' ' => out.push('+'),
            _ => {
                const HEX: &[u8; 16] = b"0123456789ABCDEF";
                out.push('%');
                out.push(HEX[(byte >> 4) as usize] as char);
                out.push(HEX[(byte & 0xF) as usize] as char);
            }
        }
    }
    out
}

/// Upstream parties URL (`f"{PARTIES_URL}?{urlencode(params)}"` with
/// `$where` then `$limit` insertion order).
pub fn build_parties_url(params: &FetchParams) -> Result<String, AcrisError> {
    validate_filters(params.name.as_deref(), params.address.as_deref())?;
    let where_clause = build_where_clause(
        params.name.as_deref(),
        params.address.as_deref(),
        params.party_type.as_deref(),
    )
    .expect("validated filters always yield a where clause");
    Ok(format!(
        "{}?{}={}&{}={}",
        PARTIES_URL,
        quote_plus("$where"),
        quote_plus(&where_clause),
        quote_plus("$limit"),
        quote_plus(&params.limit.to_string())
    ))
}

/// Upstream doc-id collection (`sorted({d for ... if d})`).
pub fn doc_ids_from_parties(parties: &[Value]) -> Vec<String> {
    let mut ids: Vec<String> = parties
        .iter()
        .filter_map(|p| {
            let id = cell_text(p.get("document_id"));
            if id.is_empty() { None } else { Some(id) }
        })
        .collect();
    ids.sort();
    ids.dedup();
    ids
}

/// Upstream chunking (`for i in range(0, len(doc_ids), 100)`).
pub fn chunk_doc_ids(ids: &[String]) -> Vec<Vec<String>> {
    ids.chunks(MASTER_CHUNK_SIZE).map(<[String]>::to_vec).collect()
}

/// Upstream master URL (`document_id in ('a','b',...)`, `$limit 100`).
pub fn build_master_url(chunk: &[String]) -> String {
    let id_list = chunk
        .iter()
        .map(|id| format!("'{id}'"))
        .collect::<Vec<_>>()
        .join(",");
    format!(
        "{}?{}={}&{}={}",
        MASTER_URL,
        quote_plus("$where"),
        quote_plus(&format!("document_id in ({id_list})")),
        quote_plus("$limit"),
        quote_plus(MASTER_LIMIT)
    )
}

/// Upstream `x.get(k, "") or ""`: null/missing/empty/zero numerics and
/// `False` render empty; other scalars render as text (`True` keeps Python
/// spelling).
pub fn cell_text(value: Option<&Value>) -> String {
    match value {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => {
            if n.as_i64() == Some(0) || n.as_u64() == Some(0) {
                String::new()
            } else if let Some(f) = n.as_f64() {
                if f == 0.0 {
                    String::new()
                } else {
                    n.to_string()
                }
            } else {
                n.to_string()
            }
        }
        Some(Value::Bool(true)) => "True".to_string(),
        Some(Value::Bool(false)) => String::new(),
        Some(_) => String::new(),
    }
}

/// Upstream `PARTY_TYPE.get(...)`: unknown codes render empty.
pub fn party_role(code: &str) -> &'static str {
    match code {
        "1" => "grantor (seller / mortgagor / debtor)",
        "2" => "grantee (buyer / mortgagee / creditor)",
        "3" => "other party",
        _ => "",
    }
}

/// Upstream `BOROUGH.get(code, code)`: unknown codes pass through.
pub fn borough_name(code: &str) -> &str {
    match code {
        "1" => "Manhattan",
        "2" => "Bronx",
        "3" => "Brooklyn",
        "4" => "Queens",
        "5" => "Staten Island",
        other => other,
    }
}

/// Upstream `_filing_url`: empty without a doc id, replay link otherwise.
pub fn filing_url_for(document_id: &str) -> String {
    if document_id.is_empty() {
        String::new()
    } else {
        format!(
            "https://a836-acris.nyc.gov/DS/DocumentSearch/DocumentImageView?doc_id={document_id}"
        )
    }
}

/// Python `repr` for filter strings (single-quoted, upstream `{name!r}`).
pub fn python_repr(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('\'');
    for ch in value.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '\'' => out.push_str("\\'"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            _ => out.push(ch),
        }
    }
    out.push('\'');
    out
}

/// Python-ish `repr` of a JSON payload for the unexpected-response message
/// (upstream `{parties!r}`).
pub fn python_value_repr(value: &Value) -> String {
    match value {
        Value::Null => "None".to_string(),
        Value::Bool(true) => "True".to_string(),
        Value::Bool(false) => "False".to_string(),
        Value::Number(n) => n.to_string(),
        Value::String(s) => python_repr(s),
        Value::Array(items) => {
            let inner = items
                .iter()
                .map(python_value_repr)
                .collect::<Vec<_>>()
                .join(", ");
            format!("[{inner}]")
        }
        Value::Object(map) => {
            let inner = map
                .iter()
                .map(|(k, v)| format!("{}: {}", python_repr(k), python_value_repr(v)))
                .collect::<Vec<_>>()
                .join(", ");
            format!("{{{inner}}}")
        }
    }
}

/// Upstream unexpected-parties message.
pub fn format_unexpected_response(payload: &Value) -> String {
    format!("Unexpected ACRIS response: {}", python_value_repr(payload))
}

/// Upstream stderr notice when no rows are written.
pub fn format_zero_records_message(name: Option<&str>, address: Option<&str>) -> String {
    let mut filters: Vec<String> = Vec::new();
    if let Some(name) = name.filter(|v| !v.is_empty()) {
        filters.push(format!("name={}", python_repr(name)));
    }
    if let Some(address) = address.filter(|v| !v.is_empty()) {
        filters.push(format!("address={}", python_repr(address)));
    }
    format!(
        "NYC ACRIS: 0 records for {}. ACRIS covers ONLY NYC (5 boroughs). For property records elsewhere, search the relevant county recorder directly.",
        filters.join(", ")
    )
}

/// Upstream stdout confirmation (upstream `print(f"Wrote ...")`).
pub fn format_wrote_message(count: usize, out_path: &str) -> String {
    format!("Wrote {count} NYC ACRIS rows to {out_path}")
}

/// Upstream master-chunk stderr line.
pub fn format_master_chunk_error(err: &str) -> String {
    format!("ACRIS master lookup failed for chunk: {err}")
}

/// One CSV row (upstream `out_rows` dict entries, [`COLUMNS`] order).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AcrisRow {
    pub document_id: String,
    pub name: String,
    pub party_type: String,
    pub party_role: String,
    pub address_1: String,
    pub address_2: String,
    pub city: String,
    pub state: String,
    pub zip: String,
    pub country: String,
    pub doc_type: String,
    pub doc_date: String,
    pub recorded_date: String,
    pub borough: String,
    pub amount: String,
    pub filing_url: String,
}

impl AcrisRow {
    /// [`COLUMNS`]-ordered fields for CSV rendering.
    pub fn to_fields(&self) -> [String; 16] {
        [
            self.document_id.clone(),
            self.name.clone(),
            self.party_type.clone(),
            self.party_role.clone(),
            self.address_1.clone(),
            self.address_2.clone(),
            self.city.clone(),
            self.state.clone(),
            self.zip.clone(),
            self.country.clone(),
            self.doc_type.clone(),
            self.doc_date.clone(),
            self.recorded_date.clone(),
            self.borough.clone(),
            self.amount.clone(),
            self.filing_url.clone(),
        ]
    }
}

/// Map one parties entry plus its master record to a row (upstream
/// `out_rows.append({...})` verbatim, including `[:10]` date truncation).
pub fn party_to_row(party: &Value, masters: &HashMap<String, Value>) -> AcrisRow {
    let document_id = cell_text(party.get("document_id"));
    let party_type = cell_text(party.get("party_type"));
    let empty = Value::Null;
    let master: &Value = if document_id.is_empty() {
        &empty
    } else {
        masters.get(&document_id).unwrap_or(&empty)
    };
    let doc_date: String = cell_text(master.get("document_date")).chars().take(10).collect();
    let recorded_date: String = cell_text(master.get("recorded_datetime"))
        .chars()
        .take(10)
        .collect();
    let borough_code = cell_text(master.get("recorded_borough"));
    AcrisRow {
        filing_url: filing_url_for(&document_id),
        document_id,
        name: cell_text(party.get("name")),
        party_role: party_role(&party_type).to_string(),
        party_type,
        address_1: cell_text(party.get("address_1")),
        address_2: cell_text(party.get("address_2")),
        city: cell_text(party.get("city")),
        state: cell_text(party.get("state")),
        zip: cell_text(party.get("zip")),
        country: cell_text(party.get("country")),
        doc_type: cell_text(master.get("doc_type")),
        doc_date,
        recorded_date,
        borough: borough_name(&borough_code).to_string(),
        amount: cell_text(master.get("document_amt")),
    }
}

/// Map every parties entry to rows in payload order (upstream loop).
pub fn rows_from_parties(
    parties: &[Value],
    masters: &HashMap<String, Value>,
) -> Vec<AcrisRow> {
    parties.iter().map(|p| party_to_row(p, masters)).collect()
}

/// Fold master rows into the lookup map (upstream `masters[did] = r`;
/// later duplicates win). Falsy doc ids are skipped.
pub fn collect_masters(rows: &[Value], masters: &mut HashMap<String, Value>) {
    for row in rows {
        let id = cell_text(row.get("document_id"));
        if !id.is_empty() {
            masters.insert(id, row.clone());
        }
    }
}

/// Render rows as CSV in the `csv` module `QUOTE_MINIMAL` dialect upstream
/// writes: header + rows, `\r\n` terminators, `"`-wrapping iff a field holds
/// `"`, `,`, `\r`, or `\n`, with `"` escaped as `""`.
pub fn rows_to_csv(rows: &[AcrisRow]) -> String {
    fn field_needs_quote(field: &str) -> bool {
        field
            .bytes()
            .any(|b| b == b'"' || b == b',' || b == b'\r' || b == b'\n')
    }
    fn push_field(out: &mut String, field: &str) {
        if field_needs_quote(field) {
            out.push('"');
            for ch in field.chars() {
                if ch == '"' {
                    out.push_str("\"\"");
                } else {
                    out.push(ch);
                }
            }
            out.push('"');
        } else {
            out.push_str(field);
        }
    }
    let mut out = String::new();
    for (index, column) in COLUMNS.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        push_field(&mut out, column);
    }
    out.push_str("\r\n");
    for row in rows {
        let fields = row.to_fields();
        for (index, field) in fields.iter().enumerate() {
            if index > 0 {
                out.push(',');
            }
            push_field(&mut out, field);
        }
        out.push_str("\r\n");
    }
    out
}

/// Write the CSV, creating missing parents (upstream
/// `Path(out_path).parent.mkdir(parents=True, exist_ok=True)`).
pub fn write_csv(out_path: &Path, rows: &[AcrisRow]) -> Result<(), AcrisError> {
    if let Some(parent) = out_path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|e| AcrisError::Io(e.to_string()))?;
        }
    }
    fs::write(out_path, rows_to_csv(rows)).map_err(|e| AcrisError::Io(e.to_string()))
}

/// Effective `User-Agent` (upstream `_http.get` header).
pub fn user_agent() -> String {
    std::env::var("HERMES_OSINT_UA")
        .ok()
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| DEFAULT_UA.to_string())
}

/// Host part of a URL for error messages (upstream `urlsplit(url).netloc`).
fn host_of(url: &str) -> &str {
    let after_scheme = match url.split_once("://") {
        Some((_, rest)) => rest,
        None => url,
    };
    let end = after_scheme
        .find(|ch| ch == '/' || ch == '?' || ch == '#')
        .unwrap_or(after_scheme.len());
    &after_scheme[..end]
}

/// JSON transport seam. Production uses [`BlockingAcrisHttp`]; tests inject
/// recorded payloads. Mirrors upstream `_http.get_json`.
pub trait AcrisHttp: Send + Sync {
    fn get_json(&self, url: &str) -> Result<Value, AcrisError>;
}

/// Real transport: `reqwest` blocking with rustls (already a workspace dep),
/// the upstream UA, 30 s timeout, at most 3 retries on 5xx honoring
/// `Retry-After`, 429 surfaced immediately with a body snippet.
pub struct BlockingAcrisHttp {
    client: reqwest::blocking::Client,
    user_agent: String,
}

impl BlockingAcrisHttp {
    pub fn new(user_agent: Option<String>) -> Result<Self, AcrisError> {
        let client = reqwest::blocking::Client::builder()
            .timeout(Duration::from_secs(30))
            .redirect(reqwest::redirect::Policy::limited(10))
            .build()
            .map_err(|e| AcrisError::Transport(e.to_string()))?;
        Ok(Self {
            client,
            user_agent: user_agent.unwrap_or_else(user_agent),
        })
    }
}

impl AcrisHttp for BlockingAcrisHttp {
    fn get_json(&self, url: &str) -> Result<Value, AcrisError> {
        const MAX_RETRIES: u32 = 3;
        const BACKOFF_BASE: f64 = 1.5;
        let mut attempt: u32 = 0;
        loop {
            match self
                .client
                .get(url)
                .header(reqwest::header::USER_AGENT, self.user_agent.clone())
                .send()
            {
                Ok(response) => {
                    let status = response.status();
                    let code = status.as_u16();
                    if code == 429 {
                        let body = response.text().unwrap_or_default();
                        let snippet: String = body.chars().take(300).collect();
                        return Err(AcrisError::Transport(format!(
                            "HTTP 429 rate-limited by {}. Slow down or supply a real API key. Body: {}",
                            host_of(url),
                            snippet
                        )));
                    }
                    if matches!(code, 500 | 502 | 503 | 504) && attempt < MAX_RETRIES {
                        let wait = response
                            .headers()
                            .get(reqwest::header::RETRY_AFTER)
                            .and_then(|v| v.to_str().ok())
                            .map(str::trim)
                            .filter(|v| !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit()))
                            .and_then(|v| v.parse::<f64>().ok())
                            .unwrap_or_else(|| BACKOFF_BASE.powi((attempt + 1) as i32));
                        std::thread::sleep(Duration::from_secs_f64(wait));
                        attempt += 1;
                        continue;
                    }
                    if !status.is_success() {
                        return Err(AcrisError::Transport(format!(
                            "HTTP {code} error from {}",
                            host_of(url)
                        )));
                    }
                    let text = response
                        .text()
                        .map_err(|e| AcrisError::Transport(e.to_string()))?;
                    return serde_json::from_str(&text)
                        .map_err(|e| AcrisError::Transport(e.to_string()));
                }
                Err(err) => {
                    if attempt < MAX_RETRIES {
                        std::thread::sleep(Duration::from_secs_f64(
                            BACKOFF_BASE.powi((attempt + 1) as i32),
                        ));
                        attempt += 1;
                        continue;
                    }
                    return Err(AcrisError::Transport(err.to_string()));
                }
            }
        }
    }
}

/// Upstream `fetch()` core: parties request, chunked master enrichment
/// (failures print the upstream stderr line and continue), CSV write, and
/// the zero-row NYC-only notice. Only filesystem failures propagate beyond
/// the typed validation/payload errors; master-chunk transport failures do
/// not fail the run.
pub fn fetch_to_csv(
    params: &FetchParams,
    out_path: &Path,
    http: &dyn AcrisHttp,
) -> Result<usize, AcrisError> {
    let url = build_parties_url(params)?;
    let parties = http.get_json(&url)?;
    let entries = match parties.as_array() {
        Some(entries) => entries,
        None => return Err(AcrisError::UnexpectedResponse(python_value_repr(&parties))),
    };

    let mut masters: HashMap<String, Value> = HashMap::new();
    if params.enrich {
        for chunk in chunk_doc_ids(&doc_ids_from_parties(entries)) {
            let master_url = build_master_url(&chunk);
            match http.get_json(&master_url) {
                Ok(rows) => {
                    if let Some(list) = rows.as_array() {
                        collect_masters(list, &mut masters);
                    }
                }
                Err(err) => {
                    eprintln!("{}", format_master_chunk_error(&err.to_string()));
                }
            }
        }
    }

    let rows = rows_from_parties(entries, &masters);
    write_csv(out_path, &rows)?;
    if rows.is_empty() {
        eprintln!(
            "{}",
            format_zero_records_message(params.name.as_deref(), params.address.as_deref())
        );
    }
    Ok(rows.len())
}

/// Upstream `fetch()` with the real transport.
pub fn fetch(params: &FetchParams, out_path: &Path) -> Result<usize, AcrisError> {
    let http = BlockingAcrisHttp::new(None)?;
    fetch_to_csv(params, out_path, &http)
}
