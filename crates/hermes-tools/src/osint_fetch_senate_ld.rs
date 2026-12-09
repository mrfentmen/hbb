//! Senate Lobbying Disclosure (LD-1 / LD-2) filing fetcher.
//!
//! PARITY: `optional-skills/research/osint-investigation/scripts/fetch_senate_ld.py`
//! @ a6d60ed (146 LOC, ported 1:1) plus the transport contract of sibling
//! `scripts/_http.py` @ a6d60ed (`get`/`get_json`: UA enforcement, 429 raised
//! immediately with body, 5xx retried with `Retry-After` else `1.5 ** attempt`).
//!
//! Observable behavior mirrored here:
//! - `ENDPOINT` and the 15 `COLUMNS` in order; CSV written with a header row.
//! - First page requests `filing_year` + `page_size` (+ `client_name` /
//!   `registrant_name` when set); later pages follow the payload `next` URL
//!   verbatim with no re-attached params.
//! - `Authorization: Token <token>` only when a token is configured.
//! - Page delay 1.0 s anonymous, 0.3 s with token; transport errors print
//!   `Senate LDA error on page {n}: {e}` to stderr and stop with rows so far.
//! - Non-object payloads stop pagination; output parents are created.
//! - `fetch` requires at least one of client/registrant upstream (`main`
//!   argparse error: `must supply at least one of --client / --registrant`).
//!
//! DOCUMENTED DIVERGENCES (same names as upstream seams):
//! - Upstream sleeps via `time.sleep` and reads `SENATE_LDA_TOKEN` /
//!   `HERMES_OSINT_UA` inside `main`/`_http.get`; here the token and UA flow
//!   through [`FetchParams`] and [`BlockingSenateHttp`] so tests never touch
//!   the environment or the network.
//! - CSV quoting follows the `csv` module `QUOTE_MINIMAL` dialect upstream
//!   uses (quote fields holding `"`, `,`, `\r`, `\n`; `""` escape; `\r\n`
//!   terminators), implemented on std only — no `csv` dependency was added.
//! - Query encoding follows `urllib.parse.urlencode` (`quote_plus`: space to
//!   `+`, unreserved `[A-Za-z0-9_.~-]` bare, all else `%XX`).
//! - Non-array inner shapes (`lobbying_activities`, `lobbyists`,
//!   `government_entities`) read as empty instead of raising: upstream would
//!   propagate the `TypeError` out of `fetch()` and write nothing.

use std::fs;
use std::path::Path;
use std::time::Duration;

/// Upstream `ENDPOINT`.
pub const ENDPOINT: &str = "https://lda.senate.gov/api/v1/filings/";

/// Upstream `COLUMNS`, in order.
pub const COLUMNS: [&str; 15] = [
    "filing_uuid",
    "filing_type",
    "filing_year",
    "filing_period",
    "registrant_name",
    "registrant_id",
    "client_name",
    "client_id",
    "client_general_description",
    "income",
    "expenses",
    "lobbyists",
    "issues",
    "government_entities",
    "filing_date",
];

/// Upstream `_http.DEFAULT_UA`, sent on every request unless overridden.
pub const DEFAULT_USER_AGENT: &str = concat!(
    "hermes-osint-investigation/0.2 ",
    "(+https://github.com/NousResearch/hermes-agent; ",
    "set HERMES_OSINT_UA env var to identify yourself per ",
    "Wikimedia / SEC fair-use guidance)"
);

/// Anonymous inter-page delay (upstream `time.sleep(1.0)`).
pub const ANON_PAGE_DELAY: Duration = Duration::from_secs(1);
/// Authenticated inter-page delay (upstream `time.sleep(0.3)`).
pub const TOKEN_PAGE_DELAY: Duration = Duration::from_millis(300);

/// Upstream `fetch()` arguments. `SENATE_LDA_TOKEN` / CLI defaults live with
/// the caller; this struct only carries the resolved values.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FetchParams {
    pub client: Option<String>,
    pub registrant: Option<String>,
    pub year: i32,
    pub token: Option<String>,
    pub page_size: usize,
    pub max_pages: usize,
}

impl Default for FetchParams {
    /// Upstream CLI defaults: `--year 2024`, `--max-pages 25`.
    fn default() -> Self {
        Self {
            client: None,
            registrant: None,
            year: 2024,
            token: None,
            page_size: 100,
            max_pages: 25,
        }
    }
}

/// Typed fetch failures. Transport text never carries secrets: the token is
/// never interpolated into any message.
#[derive(Debug, thiserror::Error)]
pub enum SenateFetchError {
    /// Upstream `main` argparse error when both filters are absent.
    #[error("must supply at least one of --client / --registrant")]
    MissingFilter,
    /// HTTP transport / status / decode / JSON failure (URL redacted).
    #[error("Senate LDA request failed: {0}")]
    Transport(String),
    /// Upstream `_http.get` 429 path: raised immediately, body snippet kept.
    #[error("HTTP 429 rate-limited by lda.senate.gov. Slow down or supply a real API key. Body: {0}")]
    RateLimited(String),
    /// Output file could not be written.
    #[error("cannot write Senate LDA output: {0}")]
    Io(String),
}

/// Upstream `fetch()` filter check (`main`: `p.error(...)` when neither flag).
pub fn validate_filters(
    client: Option<&str>,
    registrant: Option<&str>,
) -> Result<(), SenateFetchError> {
    let has_client = client.is_some_and(|c| !c.is_empty());
    let has_registrant = registrant.is_some_and(|r| !r.is_empty());
    if has_client || has_registrant {
        Ok(())
    } else {
        Err(SenateFetchError::MissingFilter)
    }
}

/// Upstream `Authorization` header: `Token {token}` iff a token is set.
pub fn authorization_header(token: Option<&str>) -> Option<String> {
    token
        .filter(|t| !t.is_empty())
        .map(|t| format!("Token {t}"))
}

/// `urllib.parse.urlencode` equivalent (`quote_plus`, `safe=''`): spaces to
/// `+`, `[A-Za-z0-9_.~-]` bare, everything else `%XX` (uppercase hex).
pub fn quote_plus(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for b in value.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            b' ' => out.push('+'),
            _ => {
                const HEX: &[u8; 16] = b"0123456789ABCDEF";
                out.push('%');
                out.push(HEX[(b >> 4) as usize] as char);
                out.push(HEX[(b & 0xF) as usize] as char);
            }
        }
    }
    // `char` pushes above are literal; hex digits are emitted uppercase
    // inline, so no post-pass case fold touches the payload.
    out
}

/// First-page URL: `filing_year`, `page_size`, then `client_name` /
/// `registrant_name` when set (upstream dict insertion order).
pub fn initial_url(params: &FetchParams) -> String {
    let mut url = format!(
        "{ENDPOINT}?filing_year={}&page_size={}",
        params.year, params.page_size
    );
    if let Some(client) = params.client.as_deref().filter(|c| !c.is_empty()) {
        url.push_str(&format!("&client_name={}", quote_plus(client)));
    }
    if let Some(registrant) = params
        .registrant
        .as_deref()
        .filter(|r| !r.is_empty())
    {
        url.push_str(&format!("&registrant_name={}", quote_plus(registrant)));
    }
    url
}

/// Upstream `str(value or "")`: null/missing/empty/zero numerics render empty;
/// other scalars render as text (`bool` uses Python `True`/`False` spelling).
fn scalar_text(value: Option<&serde_json::Value>) -> String {
    match value {
        None | Some(serde_json::Value::Null) => String::new(),
        Some(serde_json::Value::String(s)) => s.clone(),
        Some(serde_json::Value::Number(n)) => {
            if n.as_i64() == Some(0) || n.as_u64() == Some(0) {
                // `0 or ""` is `""` upstream; keep the falsy collapse here and
                // let the year fallback handle its own case below.
                String::new()
            } else {
                n.to_string()
            }
        }
        Some(serde_json::Value::Bool(true)) => "True".to_string(),
        Some(serde_json::Value::Bool(false)) => String::new(),
        Some(_) => String::new(),
    }
}

/// Upstream `str(r.get("filing_year", "") or year)`.
fn filing_year_text(filing: &serde_json::Value, fallback_year: i32) -> String {
    let text = scalar_text(filing.get("filing_year"));
    if text.is_empty() {
        fallback_year.to_string()
    } else {
        text
    }
}

/// Shared empty object for missing `client` / `registrant` / `lobbyist` nodes
/// (upstream `or {}` defaults).
static NULL_VALUE: serde_json::Value = serde_json::Value::Null;

/// Upstream lobbying-activity fold: lobbyist `first_name`/`last_name` joined
/// with a space (empties dropped), `description`s in order, government-entity
/// `name`s collected. Lobbyists and entities are deduplicated then sorted
/// (upstream `sorted(set(...))`); issues keep encounter order.
fn fold_activities(activities: &[serde_json::Value]) -> (Vec<String>, Vec<String>, Vec<String>) {
    let mut lobbyists: Vec<String> = Vec::new();
    let mut issues: Vec<String> = Vec::new();
    let mut entities: Vec<String> = Vec::new();
    for activity in activities {
        let lobbyist_entries = activity
            .get("lobbyists")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        for entry in &lobbyist_entries {
            let person = entry.get("lobbyist").unwrap_or(&NULL_VALUE);
            let first = person
                .get("first_name")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let last = person
                .get("last_name")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let name: Vec<&str> = [first, last]
                .into_iter()
                .filter(|part| !part.is_empty())
                .collect();
            if !name.is_empty() {
                lobbyists.push(name.join(" "));
            }
        }
        if let Some(description) = activity.get("description").and_then(|v| v.as_str()) {
            if !description.is_empty() {
                issues.push(description.to_string());
            }
        }
        let entity_entries = activity
            .get("government_entities")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        for entity in &entity_entries {
            if let Some(name) = entity.get("name").and_then(|v| v.as_str()) {
                if !name.is_empty() {
                    entities.push(name.to_string());
                }
            }
        }
    }
    lobbyists.sort();
    lobbyists.dedup();
    entities.sort();
    entities.dedup();
    (lobbyists, issues, entities)
}

/// Map one API filing object to a [`COLUMNS`]-ordered row (upstream
/// `rows.append({...})` verbatim, including `(dt_posted or "")[:10]`).
pub fn filing_to_row(filing: &serde_json::Value, fallback_year: i32) -> Vec<String> {
    let client_obj = filing.get("client").unwrap_or(&NULL_VALUE);
    let registrant_obj = filing.get("registrant").unwrap_or(&NULL_VALUE);
    let activities = filing
        .get("lobbying_activities")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let (lobbyists, issues, entities) = fold_activities(&activities);
    let posted = filing
        .get("dt_posted")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    vec![
        scalar_text(filing.get("filing_uuid")),
        scalar_text(filing.get("filing_type")),
        filing_year_text(filing, fallback_year),
        scalar_text(filing.get("filing_period")),
        scalar_text(registrant_obj.get("name")),
        scalar_text(registrant_obj.get("id")),
        scalar_text(client_obj.get("name")),
        scalar_text(client_obj.get("id")),
        scalar_text(client_obj.get("general_description")),
        scalar_text(filing.get("income")),
        scalar_text(filing.get("expenses")),
        lobbyists.join("; "),
        issues.join("; "),
        entities.join("; "),
        posted.chars().take(10).collect(),
    ]
}

/// Render rows as CSV in the `csv` module `QUOTE_MINIMAL` dialect upstream
/// writes: header + rows, `\r\n` terminators, `"`-wrapping iff a field holds
/// `"`, `,`, `\r`, or `\n`, with `"` escaped as `""`.
pub fn rows_to_csv(rows: &[Vec<String>]) -> String {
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
        for (index, field) in row.iter().enumerate() {
            if index > 0 {
                out.push(',');
            }
            push_field(&mut out, field);
        }
        out.push_str("\r\n");
    }
    out
}

/// Write the CSV, creating missing parents (upstream `Path(out_path).parent
/// .mkdir(parents=True, exist_ok=True)`).
pub fn write_csv(out_path: &Path, rows: &[Vec<String>]) -> Result<(), SenateFetchError> {
    if let Some(parent) = out_path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|e| SenateFetchError::Io(e.to_string()))?;
        }
    }
    let csv = rows_to_csv(rows);
    fs::write(out_path, csv).map_err(|e| SenateFetchError::Io(e.to_string()))
}

/// Paginated JSON transport seam. Production uses [`BlockingSenateHttp`];
/// tests inject recorded payloads. Mirrors upstream `_http.get_json`.
pub trait SenateHttp: Send + Sync {
    fn get_json(&self, url: &str) -> Result<serde_json::Value, SenateFetchError>;
}

/// Real transport: `reqwest` blocking with rustls (already a workspace dep),
/// the upstream UA, optional `Token` auth, 30 s timeout, at most 3 retries on
/// 5xx honoring `Retry-After`, 429 surfaced immediately with a body snippet.
pub struct BlockingSenateHttp {
    client: reqwest::blocking::Client,
    user_agent: String,
    token: Option<String>,
}

impl BlockingSenateHttp {
    pub fn new(token: Option<String>, user_agent: Option<String>) -> Result<Self, SenateFetchError> {
        let client = reqwest::blocking::Client::builder()
            .timeout(std::time::Duration::from_secs(30))
            .build()
            .map_err(|e| SenateFetchError::Transport(e.to_string()))?;
        Ok(Self {
            client,
            user_agent: user_agent.unwrap_or_else(|| DEFAULT_USER_AGENT.to_string()),
            token: token.filter(|t| !t.is_empty()),
        })
    }
}

impl SenateHttp for BlockingSenateHttp {
    fn get_json(&self, url: &str) -> Result<serde_json::Value, SenateFetchError> {
        let mut last_error: Option<SenateFetchError> = None;
        for attempt in 0..=3usize {
            let mut request = self
                .client
                .get(url)
                .header("User-Agent", self.user_agent.as_str());
            if let Some(token) = self.token.as_deref() {
                request = request.header("Authorization", format!("Token {token}"));
            }
            let response = request
                .send()
                .map_err(|e| SenateFetchError::Transport(e.to_string()))?;
            let status = response.status().as_u16();
            if status == 429 {
                let body = response.text().unwrap_or_default();
                let snippet: String = body.chars().take(300).collect();
                return Err(SenateFetchError::RateLimited(snippet));
            }
            if matches!(status, 500 | 502 | 503 | 504) && attempt < 3 {
                let retry_after = response
                    .headers()
                    .get("Retry-After")
                    .and_then(|v| v.to_str().ok())
                    .filter(|v| v.chars().all(|c| c.is_ascii_digit()))
                    .and_then(|v| v.parse::<u64>().ok());
                match retry_after {
                    Some(secs) => std::thread::sleep(Duration::from_secs(secs)),
                    // Upstream `_http.get`: `backoff ** (attempt + 1)`.
                    None => std::thread::sleep(Duration::from_secs_f64(
                        1.5f64.powi(attempt as i32 + 1),
                    )),
                }
                last_error = Some(SenateFetchError::Transport(format!(
                    "HTTP {status} from Senate LDA"
                )));
                continue;
            }
            if !response.status().is_success() {
                return Err(SenateFetchError::Transport(format!(
                    "HTTP {status} from Senate LDA"
                )));
            }
            let bytes = response
                .bytes()
                .map_err(|e| SenateFetchError::Transport(e.to_string()))?;
            let text = String::from_utf8(bytes.to_vec())
                .map_err(|e| SenateFetchError::Transport(e.to_string()))?;
            return serde_json::from_str(&text)
                .map_err(|e| SenateFetchError::Transport(e.to_string()));
        }
        Err(last_error.unwrap_or_else(|| SenateFetchError::Transport("unreachable".to_string())))
    }
}

/// Upstream `fetch()` pagination core: first page uses the parameterized URL,
/// later pages follow `next` verbatim; transport errors print the upstream
/// stderr line and stop with rows collected so far; non-object payloads stop.
/// `sleep` receives the page delay so tests observe it without waiting.
pub fn fetch_to_csv(
    params: &FetchParams,
    out_path: &Path,
    http: &dyn SenateHttp,
    sleep: &dyn Fn(Duration),
) -> Result<usize, SenateFetchError> {
    validate_filters(params.client.as_deref(), params.registrant.as_deref())?;
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut url = initial_url(params);
    let mut page: usize = 0;
    while page < params.max_pages {
        let payload = match http.get_json(&url) {
            Ok(payload) => payload,
            Err(e) => {
                eprintln!("Senate LDA error on page {}: {e}", page + 1);
                break;
            }
        };
        let Some(object) = payload.as_object() else {
            break;
        };
        let results = object
            .get("results")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        for filing in &results {
            rows.push(filing_to_row(filing, params.year));
        }
        let next = object
            .get("next")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        if next.is_empty() {
            break;
        }
        url = next.to_string();
        page += 1;
        sleep(if params.token.is_some() {
            TOKEN_PAGE_DELAY
        } else {
            ANON_PAGE_DELAY
        });
    }
    write_csv(out_path, &rows)?;
    Ok(rows.len())
}

/// Upstream `fetch()` with the real transport and real page delays.
pub fn fetch(params: &FetchParams, out_path: &Path) -> Result<usize, SenateFetchError> {
    let http = BlockingSenateHttp::new(params.token.clone(), None)?;
    fetch_to_csv(params, out_path, &http, &|delay| std::thread::sleep(delay))
}
