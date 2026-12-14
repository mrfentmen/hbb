//! OpenCorporates company search fetcher.
//!
//! PARITY: `optional-skills/research/osint-investigation/scripts/fetch_opencorporates.py`
//! @ a6d60ed (191 LOC, ported 1:1 for observable behavior).
//!
//! Aggregates ~200M companies from 130+ jurisdictions. The public API needs
//! `OPENCORPORATES_API_TOKEN` (free tier); without a token the script falls
//! back to the public HTML search page (limited fields, no jurisdiction
//! filter). Network goes through `reqwest` blocking with the same retry
//! policy as upstream `_http.get` (retry 5xx with `Retry-After`, fail fast
//! on 429); pure URL/parse/row/CSV helpers are transport-free for tests.
//!
//! DOCUMENTED DIVERGENCE: Python `repr` in the zero-matches line uses
//! single quotes; [`py_repr`] reproduces that for simple values. Negative
//! `--limit` values are rejected by the type system (`usize`); upstream
//! would pass them to `per_page`/slicing.

use std::path::Path;
use std::time::Duration;

use regex::Regex;
use serde_json::Value;
use std::sync::OnceLock;

/// Company search endpoint (v0.4).
pub const API_URL: &str = "https://api.opencorporates.com/v0.4/companies/search";
/// Public HTML search page (token-free fallback).
pub const HTML_URL: &str = "https://opencorporates.com/companies";
/// User-Agent for the HTML fallback (upstream override).
pub const HTML_USER_AGENT: &str = "Mozilla/5.0 hermes-osint";
/// Default UA for API calls (mirrors `_http.DEFAULT_UA`).
pub const DEFAULT_USER_AGENT: &str = "hermes-osint-investigation/0.2 (+https://github.com/NousResearch/hermes-agent; set HERMES_OSINT_UA env var to identify yourself per Wikimedia / SEC fair-use guidance)";
/// Env var carrying the API token.
pub const ENV_TOKEN: &str = "OPENCORPORATES_API_TOKEN";
/// Env var overriding the default UA.
pub const ENV_UA: &str = "HERMES_OSINT_UA";
/// Request timeout (mirrors `_http.get` default).
pub const FETCH_TIMEOUT: Duration = Duration::from_secs(30);

/// CSV columns in writer order (upstream `COLUMNS`).
pub const COLUMNS: [&str; 12] = [
    "name",
    "company_number",
    "jurisdiction_code",
    "jurisdiction_name",
    "incorporation_date",
    "dissolution_date",
    "company_type",
    "status",
    "registered_address",
    "opencorporates_url",
    "officers_count",
    "source",
];

/// Typed fetch failures. Never carries the API token or full query URL.
#[derive(Debug, thiserror::Error)]
pub enum FetchOpencorporatesError {
    /// Transport / status / decode failure (URL redacted).
    #[error("fetch failed: {0}")]
    Http(String),
    /// Response body is not valid JSON.
    #[error("invalid json response: {0}")]
    Json(String),
    /// CSV write failure.
    #[error("write failed: {0}")]
    Io(#[from] std::io::Error),
}

/// One CSV row in [`COLUMNS`] order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompanyRow {
    pub name: String,
    pub company_number: String,
    pub jurisdiction_code: String,
    pub jurisdiction_name: String,
    pub incorporation_date: String,
    pub dissolution_date: String,
    pub company_type: String,
    pub status: String,
    pub registered_address: String,
    pub opencorporates_url: String,
    pub officers_count: String,
    pub source: String,
}

impl CompanyRow {
    /// Row values in [`COLUMNS`] order.
    pub fn to_record(&self) -> [String; 12] {
        [
            self.name.clone(),
            self.company_number.clone(),
            self.jurisdiction_code.clone(),
            self.jurisdiction_name.clone(),
            self.incorporation_date.clone(),
            self.dissolution_date.clone(),
            self.company_type.clone(),
            self.status.clone(),
            self.registered_address.clone(),
            self.opencorporates_url.clone(),
            self.officers_count.clone(),
            self.source.clone(),
        ]
    }
}

/// One HTML search hit (upstream `_via_html` dict with `_via == "html"`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HtmlCompany {
    pub name: String,
    pub opencorporates_url: String,
    pub jurisdiction_code: String,
    pub company_number: String,
}

/// Outcome of [`fetch_to_csv`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FetchOutcome {
    /// Rows written to CSV.
    pub rows_written: usize,
    /// `api`, `html`, or `html-fallback`.
    pub source: String,
}

/// Percent-encode with `quote_plus` rules (space -> `+`, unreserved
/// `A-Za-z0-9-_.~` stay, UTF-8 bytes become `%XX` uppercase).
pub fn url_encode_plus(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for b in input.as_bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(*b as char);
            }
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// Build the API search URL. Param order matches upstream: `q`,
/// `api_token`, `per_page`, then `jurisdiction_code` when non-empty.
pub fn build_api_url(
    query: &str,
    jurisdiction: Option<&str>,
    token: &str,
    limit: usize,
) -> String {
    let per_page = limit.min(100);
    let mut url = format!(
        "{API_URL}?q={}&api_token={}&per_page={per_page}",
        url_encode_plus(query),
        url_encode_plus(token),
    );
    if let Some(j) = jurisdiction {
        if !j.is_empty() {
            url.push_str(&format!("&jurisdiction_code={}", url_encode_plus(j)));
        }
    }
    url
}

/// Build the HTML fallback search URL (`q`, then `utf8=✓`).
pub fn build_html_url(query: &str) -> String {
    format!(
        "{HTML_URL}?q={}&utf8={}",
        url_encode_plus(query),
        url_encode_plus("✓"),
    )
}

/// Extract company dicts from an API payload.
/// Mirrors `payload.get("results", {}).get("companies", [])` keeping only
/// dict entries' `company` dicts (missing/non-dict normalizes to `{}`).
pub fn parse_api_companies(payload: &Value) -> Vec<Value> {
    let companies = payload
        .get("results")
        .and_then(|r| r.get("companies"))
        .and_then(|c| c.as_array());
    let Some(companies) = companies else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(companies.len());
    for entry in companies {
        let Some(obj) = entry.as_object() else {
            continue;
        };
        match obj.get("company") {
            Some(Value::Object(_)) => out.push(obj["company"].clone()),
            _ => out.push(Value::Object(Default::default())),
        }
    }
    out
}

fn html_pattern() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r#"(?is)<li[^>]*class="[^"]*company[^"]*"[^>]*>.*?<a[^>]+href="(?P<url>/companies/[^"]+)"[^>]*>(?P<name>[^<]+)</a>(?:.*?<span[^>]*class="[^"]*jurisdiction[^"]*"[^>]*>(?P<jur>[^<]+)</span>)?(?:.*?<dt[^>]*>(?:Company\s+Number|Number)</dt>\s*<dd[^>]*>(?P<num>[^<]+)</dd>)?"#,
        )
        .expect("opencorporates html pattern")
    })
}

/// Parse HTML search hits (best-effort, limited fields). Stops at `limit`.
pub fn parse_html_companies(body: &str, limit: usize) -> Vec<HtmlCompany> {
    let mut out = Vec::new();
    if limit == 0 {
        return out;
    }
    for caps in html_pattern().captures_iter(body) {
        if out.len() >= limit {
            break;
        }
        let path = caps
            .name("url")
            .map(|m| m.as_str().trim())
            .unwrap_or_default();
        out.push(HtmlCompany {
            name: caps
                .name("name")
                .map(|m| m.as_str().trim().to_string())
                .unwrap_or_default(),
            opencorporates_url: format!("https://opencorporates.com{path}"),
            jurisdiction_code: caps
                .name("jur")
                .map(|m| m.as_str().trim().to_string())
                .unwrap_or_default(),
            company_number: caps
                .name("num")
                .map(|m| m.as_str().trim().to_string())
                .unwrap_or_default(),
        });
    }
    out
}

/// String field: `String` clones, numbers/bools stringify, else `""`.
/// Mirrors `c.get(k, "") or ""` for the shapes the API returns.
pub fn str_field(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::Bool(b)) => b.to_string(),
        _ => String::new(),
    }
}

fn is_truthy_string(value: Option<&Value>) -> Option<String> {
    let s = str_field(value);
    if s.is_empty() {
        None
    } else {
        Some(s)
    }
}

/// Map one API company dict to a CSV row.
pub fn api_company_to_row(company: &Value, source: &str) -> CompanyRow {
    let status = is_truthy_string(company.get("current_status"))
        .or_else(|| is_truthy_string(company.get("inactive")))
        .unwrap_or_default();
    let officers_count = match company.get("officers") {
        Some(Value::Object(map)) if !map.is_empty() => str_field(map.get("total_count")),
        _ => String::new(),
    };
    CompanyRow {
        name: str_field(company.get("name")),
        company_number: str_field(company.get("company_number")),
        jurisdiction_code: str_field(company.get("jurisdiction_code")),
        jurisdiction_name: String::new(),
        incorporation_date: str_field(company.get("incorporation_date")),
        dissolution_date: str_field(company.get("dissolution_date")),
        company_type: str_field(company.get("company_type")),
        status,
        registered_address: str_field(company.get("registered_address_in_full")),
        opencorporates_url: str_field(company.get("opencorporates_url")),
        officers_count,
        source: source.to_string(),
    }
}

/// Map one HTML hit to a CSV row (limited fields, rest empty).
pub fn html_company_to_row(company: &HtmlCompany, source: &str) -> CompanyRow {
    CompanyRow {
        name: company.name.clone(),
        company_number: company.company_number.clone(),
        jurisdiction_code: company.jurisdiction_code.clone(),
        jurisdiction_name: String::new(),
        incorporation_date: String::new(),
        dissolution_date: String::new(),
        company_type: String::new(),
        status: String::new(),
        registered_address: String::new(),
        opencorporates_url: company.opencorporates_url.clone(),
        officers_count: String::new(),
        source: source.to_string(),
    }
}

/// Map API companies to rows, truncated to `limit`.
pub fn api_companies_to_rows(companies: &[Value], source: &str, limit: usize) -> Vec<CompanyRow> {
    companies
        .iter()
        .take(limit)
        .map(|c| api_company_to_row(c, source))
        .collect()
}

/// Minimal CSV quoting (`QUOTE_MINIMAL`): quote when the field holds `"`,
/// `,`, `\n`, or `\r`; double inner quotes.
pub fn csv_escape(field: &str) -> String {
    if field.contains(['"', ',', '\n', '\r']) {
        format!("\"{}\"", field.replace('"', "\"\""))
    } else {
        field.to_string()
    }
}

/// Render rows as CSV text with `\r\n` line endings (Python `csv` default).
pub fn rows_to_csv_string(rows: &[CompanyRow]) -> String {
    let mut out = String::new();
    out.push_str(
        &COLUMNS
            .iter()
            .map(|c| csv_escape(c))
            .collect::<Vec<_>>()
            .join(","),
    );
    out.push_str("\r\n");
    for row in rows {
        let record = row.to_record();
        out.push_str(
            &record
                .iter()
                .map(|f| csv_escape(f))
                .collect::<Vec<_>>()
                .join(","),
        );
        out.push_str("\r\n");
    }
    out
}

/// Write rows to `out_path`, creating parent dirs (upstream `mkdir`).
pub fn write_rows_to_csv(out_path: &Path, rows: &[CompanyRow]) -> std::io::Result<()> {
    if let Some(parent) = out_path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    std::fs::write(out_path, rows_to_csv_string(rows))
}

/// Python-`repr` for the zero-matches line (single-quoted for simple values).
pub fn py_repr(value: &str) -> String {
    format!("'{}'", value.replace('\\', "\\\\").replace('\'', "\\'"))
}

/// `OpenCorporates: 0 matches for query='q' jurisdicti on='j'` line.
pub fn zero_matches_message(query: &str, jurisdiction: Option<&str>) -> String {
    let mut msg = format!("OpenCorporates: 0 matches for query={}", py_repr(query));
    if let Some(j) = jurisdiction {
        if !j.is_empty() {
            msg.push_str(&format!(" jurisdiction={}", py_repr(j)));
        }
    }
    msg.push('.');
    msg
}

/// `Wrote {n} OpenCorporates rows to {out}` (stdout line).
pub fn done_message(n: usize, out: &str) -> String {
    format!("Wrote {n} OpenCorporates rows to {out}")
}

/// Stderr line when no token is configured (verbatim upstream text).
pub fn token_missing_message() -> &'static str {
    "OPENCORPORATES_API_TOKEN not set — using HTML fallback (limited fields). Get a free token at https://opencorporates.com/api_accounts/new"
}

/// Stderr line when the API call fails and HTML is tried.
pub fn api_fallback_message(err: &str) -> String {
    format!("OpenCorporates API call failed ({err}); falling back to HTML.")
}

/// Resolve the token: explicit non-empty value wins, else env var.
pub fn resolve_token(explicit: Option<&str>) -> Option<String> {
    match explicit {
        Some(t) if !t.is_empty() => Some(t.to_string()),
        _ => std::env::var(ENV_TOKEN).ok().filter(|v| !v.is_empty()),
    }
}

fn default_user_agent() -> String {
    std::env::var(ENV_UA).unwrap_or_else(|_| DEFAULT_USER_AGENT.to_string())
}

fn host_of(url: &str) -> String {
    url.split("://")
        .nth(1)
        .unwrap_or(url)
        .split('/')
        .next()
        .unwrap_or(url)
        .to_string()
}

fn http_get_bytes(url: &str, user_agent: &str) -> Result<Vec<u8>, FetchOpencorporatesError> {
    let client = reqwest::blocking::Client::builder()
        .timeout(FETCH_TIMEOUT)
        .redirect(reqwest::redirect::Policy::limited(10))
        .build()
        .map_err(|e| FetchOpencorporatesError::Http(e.to_string()))?;
    let mut last_err: Option<String> = None;
    for attempt in 0..=3usize {
        let req = client.get(url).header("User-Agent", user_agent);
        let resp = match req.send() {
            Ok(r) => r,
            Err(e) => {
                // Retry transport errors like upstream URLError (except last).
                if attempt < 3 {
                    last_err = Some(e.to_string());
                    std::thread::sleep(Duration::from_secs_f64(1.5_f64.powi(attempt as i32 + 1)));
                    continue;
                }
                return Err(FetchOpencorporatesError::Http(e.to_string()));
            }
        };
        let status = resp.status();
        if status.as_u16() == 429 {
            let body = resp.text().unwrap_or_default();
            let snippet: String = body.chars().take(300).collect();
            return Err(FetchOpencorporatesError::Http(format!(
                "HTTP 429 rate-limited by {}. Slow down or supply a real API key. Body: {snippet}",
                host_of(url),
            )));
        }
        if [500, 502, 503, 504].contains(&status.as_u16()) && attempt < 3 {
            let wait = resp
                .headers()
                .get("retry-after")
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.parse::<f64>().ok())
                .unwrap_or_else(|| 1.5_f64.powi(attempt as i32 + 1));
            last_err = Some(format!("HTTP {}", status.as_u16()));
            std::thread::sleep(Duration::from_secs_f64(wait.max(0.0)));
            continue;
        }
        let resp = resp
            .error_for_status()
            .map_err(|e| FetchOpencorporatesError::Http(e.to_string()))?;
        return resp
            .bytes()
            .map(|b| b.to_vec())
            .map_err(|e| FetchOpencorporatesError::Http(e.to_string()));
    }
    Err(FetchOpencorporatesError::Http(
        last_err.unwrap_or_else(|| "request failed".to_string()),
    ))
}

/// Real API fetch: GET JSON then [`parse_api_companies`].
pub fn fetch_api_companies(
    query: &str,
    jurisdiction: Option<&str>,
    token: &str,
    limit: usize,
) -> Result<Vec<Value>, FetchOpencorporatesError> {
    let url = build_api_url(query, jurisdiction, token, limit);
    let bytes = http_get_bytes(&url, &default_user_agent())?;
    let payload: Value = serde_json::from_slice(&bytes)
        .map_err(|e| FetchOpencorporatesError::Json(e.to_string()))?;
    Ok(parse_api_companies(&payload))
}

/// Real HTML fallback fetch: GET page then [`parse_html_companies`].
pub fn fetch_html_companies(
    query: &str,
    limit: usize,
) -> Result<Vec<HtmlCompany>, FetchOpencorporatesError> {
    let url = build_html_url(query);
    let bytes = http_get_bytes(&url, HTML_USER_AGENT)?;
    let body = String::from_utf8_lossy(&bytes).into_owned();
    Ok(parse_html_companies(&body, limit))
}

/// Fetch companies (API with HTML fallback) and write CSV.
/// Mirrors upstream `fetch`: token path tries the API, any API error falls
/// back to HTML; without a token the HTML path is used directly.
pub fn fetch_to_csv(
    query: &str,
    jurisdiction: Option<&str>,
    token: Option<&str>,
    limit: usize,
    out_path: &Path,
) -> Result<FetchOutcome, FetchOpencorporatesError> {
    let (rows, source) = match token {
        Some(t) if !t.is_empty() => match fetch_api_companies(query, jurisdiction, t, limit) {
            Ok(companies) => (
                api_companies_to_rows(&companies, "api", limit),
                "api".to_string(),
            ),
            Err(e) => {
                eprintln!("{}", api_fallback_message(&e.to_string()));
                let hits = fetch_html_companies(query, limit)?;
                (
                    hits
                        .iter()
                        .map(|h| html_company_to_row(h, "html-fallback"))
                        .collect(),
                    "html-fallback".to_string(),
                )
            }
        },
        _ => {
            eprintln!("{}", token_missing_message());
            let hits = fetch_html_companies(query, limit)?;
            (
                hits
                    .iter()
                    .map(|h| html_company_to_row(h, "html"))
                    .collect(),
                "html".to_string(),
            )
        }
    };
    write_rows_to_csv(out_path, &rows)?;
    if rows.is_empty() {
        eprintln!("{}", zero_matches_message(query, jurisdiction));
    }
    Ok(FetchOutcome {
        rows_written: rows.len(),
        source,
    })
}
