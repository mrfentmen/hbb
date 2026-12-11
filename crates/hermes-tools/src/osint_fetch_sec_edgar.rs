//! SEC EDGAR filings index fetcher.
//!
//! PARITY: `optional-skills/research/osint-investigation/scripts/fetch_sec_edgar.py`
//! @ a6d60ed (184 LOC, ported 1:1).
//!
//! Fetches the SEC EDGAR submissions index for a CIK
//! (`https://data.sec.gov/submissions/CIK{cik}.json`, CIK zero-padded to 10)
//! or resolves a company name through the EDGAR atom feed
//! (`https://www.sec.gov/cgi-bin/browse-edgar?action=getcompany&...&output=atom`),
//! filters by form type / filing date, and writes the 8-column CSV.
//!
//! DOCUMENTED DIVERGENCES:
//! - Upstream `fetch()` calls `_http.get` / `_http.get_json`, which retry 5xx
//!   with `Retry-After` backoff (`_http.py` @ a6d60ed). That retry lives in the
//!   `_http` port (inventory key
//!   `optional-skills.research.osint-investigation.scripts._http`), not here.
//!   The production fetchers below implement the same contract (30 s timeout,
//!   3 retries on 5xx/transport with `1.5 ** (attempt+1)` backoff, 429 raised
//!   immediately with a body snippet) over the workspace `reqwest` blocking
//!   client; tests inject stubs so no test sleeps or touches the network.
//! - Python `print(..., file=sys.stderr)` becomes the `warn` hook
//!   (production: `eprintln!`); `SystemExit` user errors become
//!   [`SecEdgarError`] with the exact upstream message text.
//! - Python `repr(x)` in messages is matched with single-quote styling
//!   (`'...'` with `\`, `'`, newline, CR, tab escapes); `{:?}` would emit
//!   double quotes and diverge.
//! - Non-string JSON cells read as empty instead of raising: upstream would
//!   propagate the `AttributeError`/`TypeError` out of `fetch()` and write
//!   nothing.

use std::collections::{HashMap, HashSet};
use std::io;
use std::path::Path;
use std::time::Duration;

use serde_json::Value;

/// Upstream `SUBMISSIONS_URL` template (`{cik}` is the 10-digit zero-padded CIK).
pub const SUBMISSIONS_URL_TEMPLATE: &str = "https://data.sec.gov/submissions/CIK{cik}.json";

/// Upstream company-resolve endpoint (`_resolve_cik` base URL).
pub const RESOLVE_URL: &str = "https://www.sec.gov/cgi-bin/browse-edgar";

/// CSV header, in upstream `COLUMNS` order.
pub const COLUMNS: [&str; 8] = [
    "cik",
    "company_name",
    "form_type",
    "filing_date",
    "accession_number",
    "primary_document",
    "filing_url",
    "reporting_period",
];

/// Env var carrying the SEC contact User-Agent (upstream `_ua`).
pub const SEC_UA_ENV: &str = "SEC_USER_AGENT";

/// Company-registrant form types for the insider-filer heuristic.
pub const COMPANY_TYPES: [&str; 6] = ["10-K", "10-Q", "8-K", "20-F", "DEF 14A", "S-1"];

/// Upstream `fetch()` arguments (`out` path included).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FetchRequest {
    pub cik: Option<String>,
    pub company: Option<String>,
    pub types: Vec<String>,
    pub since: Option<String>,
    pub out_path: String,
}

impl FetchRequest {
    pub fn new(out_path: impl Into<String>) -> Self {
        Self {
            cik: None,
            company: None,
            types: Vec::new(),
            since: None,
            out_path: out_path.into(),
        }
    }
}

/// Typed fetch failures. Message text matches the upstream `SystemExit`
/// strings exactly; transport text never carries secrets (RULES §8).
#[derive(Debug, thiserror::Error)]
pub enum SecEdgarError {
    /// Upstream `_ua()` exit when `SEC_USER_AGENT` is missing/blank.
    #[error("SEC requires a User-Agent with contact info. Set SEC_USER_AGENT='Your Name your@email'.")]
    MissingUserAgent,
    /// Upstream `fetch()` exit when neither `--cik` nor `--company` resolves.
    #[error("must supply --cik or --company")]
    MustSupply,
    /// Upstream `fetch()` exit when the submissions payload is not an object.
    #[error("Unexpected EDGAR response shape for CIK {0}")]
    UnexpectedShape(String),
    /// HTTP transport / status / decode failure (redacted to host + snippet).
    #[error("{0}")]
    Transport(String),
    /// Output file could not be written.
    #[error("cannot write SEC EDGAR output: {0}")]
    Io(String),
}

/// Upstream `_ua()` failure text.
pub fn missing_ua_message() -> &'static str {
    "SEC requires a User-Agent with contact info. Set SEC_USER_AGENT='Your Name your@email'."
}

/// Resolve the SEC contact UA from an env value (production reads
/// `SEC_USER_AGENT`); blank counts as missing, matching `_ua().strip()`.
pub fn user_agent_from(value: Option<&str>) -> Result<String, SecEdgarError> {
    match value.map(str::trim) {
        Some(ua) if !ua.is_empty() => Ok(ua.to_string()),
        _ => Err(SecEdgarError::MissingUserAgent),
    }
}

/// Production UA: `SEC_USER_AGENT` or [`SecEdgarError::MissingUserAgent`].
pub fn user_agent_from_env() -> Result<String, SecEdgarError> {
    user_agent_from(std::env::var(SEC_UA_ENV).ok().as_deref())
}

/// `urllib.parse.quote_plus` (`safe=''`): unreserved bytes bare, space to
/// `+`, everything else uppercase `%XX` over UTF-8 bytes.
pub fn quote_plus(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for b in value.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// Upstream resolve URL; param order matches the `urlencode(params)` dict:
/// `action`, `company`, `output`, `owner`.
pub fn build_resolve_url(company: &str) -> String {
    format!(
        "{RESOLVE_URL}?action=getcompany&company={}&output=atom&owner=include",
        quote_plus(company)
    )
}

/// Upstream `SUBMISSIONS_URL.format(cik=cik)` for a padded CIK.
pub fn submissions_url(cik10: &str) -> String {
    SUBMISSIONS_URL_TEMPLATE.replace("{cik}", cik10)
}

/// First `CIK=(\d{10})` match in an atom body (upstream `re.search`).
pub fn extract_cik(body: &str) -> Option<String> {
    let mut rest = body;
    while let Some(pos) = rest.find("CIK=") {
        let after = &rest[pos + 4..];
        let digits: String = after.chars().take(10).collect();
        if digits.len() == 10 && digits.bytes().all(|b| b.is_ascii_digit()) {
            return Some(digits);
        }
        rest = after;
    }
    None
}

/// First `<title>...</title>` whose inner text holds a `(10-digit)` group;
/// returns the prefix before that group, trimmed (upstream
/// `<title>([^<]+)\s*\((\d{10})\)</title>` group 1). Empty when absent.
pub fn extract_resolved_name(body: &str) -> String {
    let mut rest = body;
    while let Some(open) = rest.find("<title>") {
        let inner_start = open + "<title>".len();
        let Some(close_rel) = rest[inner_start..].find("</title>") else {
            break;
        };
        let inner = &rest[inner_start..inner_start + close_rel];
        if !inner.contains('<') {
            // Last `(dddddddddd)` group wins (greedy `[^<]+` upstream).
            let mut candidate: Option<&str> = None;
            let bytes = inner.as_bytes();
            let mut i = 0;
            while i + 12 <= bytes.len() {
                if bytes[i] == b'('
                    && bytes[i + 11] == b')'
                    && bytes[i + 1..i + 11].iter().all(|b| b.is_ascii_digit())
                {
                    candidate = Some(&inner[..i]);
                }
                i += 1;
            }
            if let Some(prefix) = candidate {
                return prefix.trim().to_string();
            }
        }
        rest = &rest[inner_start + close_rel + "</title>".len()..];
    }
    String::new()
}

/// `(cik, resolved_name)` from a resolve body, or `None` when no CIK is
/// present (upstream `_resolve_cik` `SystemExit` path).
pub fn parse_resolve_body(body: &str) -> Option<(String, String)> {
    extract_cik(body).map(|cik| {
        let name = extract_resolved_name(body);
        (cik, name)
    })
}

/// Upstream `_resolve_cik` failure text (`{company!r}` is Python repr).
pub fn resolve_failure_message(company: &str) -> String {
    format!("Could not resolve CIK for company={}", python_repr(company))
}

/// Upstream `fetch()` notice wrapping a resolve failure (`SEC EDGAR: {e}`).
pub fn resolve_error_notice(inner: &str) -> String {
    format!("SEC EDGAR: {inner}")
}

/// Upstream resolved-company notice (arrow is U+2192, company is repr).
pub fn resolved_message(company: &str, cik: &str, resolved: &str) -> String {
    format!(
        "Resolved company={} → CIK {cik} ({resolved})",
        python_repr(company)
    )
}

/// Upstream `fetch()` exit when neither flag resolves.
pub fn must_supply_message() -> &'static str {
    "must supply --cik or --company"
}

/// Upstream non-dict submissions payload exit.
pub fn unexpected_shape_message(cik: &str) -> String {
    format!("Unexpected EDGAR response shape for CIK {cik}")
}

/// Upstream `cik.zfill(10)`.
pub fn pad_cik(cik: &str) -> String {
    if cik.len() >= 10 {
        cik.to_string()
    } else {
        format!("{:0>10}", cik)
    }
}

/// Upstream `int(cik)` rendering inside `filing_url` (leading zeros dropped).
pub fn cik_int_part(cik10: &str) -> &str {
    let stripped = cik10.trim_start_matches('0');
    if stripped.is_empty() {
        "0"
    } else {
        stripped
    }
}

/// Upstream `filing_url` cell: empty unless both parts are present.
pub fn filing_url(cik10: &str, accession: &str, primary_doc: &str) -> String {
    if accession.is_empty() || primary_doc.is_empty() {
        return String::new();
    }
    let nodash: String = accession.chars().filter(|c| *c != '-').collect();
    format!(
        "https://www.sec.gov/Archives/edgar/data/{}/{nodash}/{primary_doc}",
        cik_int_part(cik10)
    )
}

/// Python `repr()` for message interpolation: single quotes with backslash,
/// quote, newline, carriage-return, and tab escapes.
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

/// Python `repr()` of the upstream `types` list (`['10-K', ...]`).
pub fn format_types_repr(types: &[String]) -> String {
    let parts: Vec<String> = types.iter().map(|t| python_repr(t)).collect();
    format!("[{}]", parts.join(", "))
}

/// Upstream `--types` split: keep raw comma pieces whose strip is non-empty.
pub fn split_types(raw: &str) -> Vec<String> {
    raw.split(',')
        .filter(|t| !t.trim().is_empty())
        .map(|t| t.to_string())
        .collect()
}

/// Upstream `type_set`: `None` for an empty list, else stripped uppercases.
pub fn build_type_set(types: &[String]) -> Option<HashSet<String>> {
    if types.is_empty() {
        return None;
    }
    Some(
        types
            .iter()
            .map(|t| t.trim().to_uppercase())
            .collect(),
    )
}

/// Upstream form filter (`ftype.upper()` membership; `ftype` not stripped).
pub fn type_matches(type_set: Option<&HashSet<String>>, form_type: &str) -> bool {
    match type_set {
        None => true,
        Some(set) => set.contains(&form_type.to_uppercase()),
    }
}

/// One CSV row, in [`COLUMNS`] order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FilingRow {
    pub cik: String,
    pub company_name: String,
    pub form_type: String,
    pub filing_date: String,
    pub accession_number: String,
    pub primary_document: String,
    pub filing_url: String,
    pub reporting_period: String,
}

impl FilingRow {
    /// Field values in [`COLUMNS`] order.
    pub fn to_record(&self) -> [String; 8] {
        [
            self.cik.clone(),
            self.company_name.clone(),
            self.form_type.clone(),
            self.filing_date.clone(),
            self.accession_number.clone(),
            self.primary_document.clone(),
            self.filing_url.clone(),
            self.reporting_period.clone(),
        ]
    }
}

fn str_array(obj: &serde_json::Map<String, Value>, key: &str) -> Vec<String> {
    match obj.get(key) {
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(|v| v.as_str().map(|s| s.to_string()))
            .collect(),
        _ => Vec::new(),
    }
}

/// Upstream `name` + `filings.recent` arrays (`or {}` / missing → empty).
pub fn extract_recent(
    payload: &Value,
) -> (
    String,
    Vec<String>,
    Vec<String>,
    Vec<String>,
    Vec<String>,
    Vec<String>,
) {
    let empty = serde_json::Map::new();
    let root = payload.as_object().unwrap_or(&empty);
    let name = root
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let filings = root
        .get("filings")
        .and_then(Value::as_object)
        .map(|m| m.clone())
        .unwrap_or_default();
    let recent = filings
        .get("recent")
        .and_then(Value::as_object)
        .map(|m| m.clone())
        .unwrap_or_default();
    (
        name,
        str_array(&recent, "form"),
        str_array(&recent, "filingDate"),
        str_array(&recent, "accessionNumber"),
        str_array(&recent, "primaryDocument"),
        str_array(&recent, "reportDate"),
    )
}

/// Upstream row fold with type + `since` (lexicographic `YYYY-MM-DD`) filters.
pub fn build_rows(
    company_name: &str,
    cik10: &str,
    forms: &[String],
    dates: &[String],
    accessions: &[String],
    primary_docs: &[String],
    periods: &[String],
    type_set: Option<&HashSet<String>>,
    since: Option<&str>,
) -> Vec<FilingRow> {
    let mut rows = Vec::new();
    for (i, form_type) in forms.iter().enumerate() {
        if !type_matches(type_set, form_type) {
            continue;
        }
        let filing_date = dates.get(i).cloned().unwrap_or_default();
        if let Some(since) = since {
            if !since.is_empty() && !filing_date.is_empty() && filing_date.as_str() < since {
                continue;
            }
        }
        let accession = accessions.get(i).cloned().unwrap_or_default();
        let primary_doc = primary_docs.get(i).cloned().unwrap_or_default();
        rows.push(FilingRow {
            cik: cik10.to_string(),
            company_name: company_name.to_string(),
            form_type: form_type.clone(),
            filing_date,
            accession_number: accession.clone(),
            primary_document: primary_doc.clone(),
            filing_url: filing_url(cik10, &accession, &primary_doc),
            reporting_period: periods.get(i).cloned().unwrap_or_default(),
        });
    }
    rows
}

/// Count available form types in first-appearance order, then stably sort by
/// count descending (matches `sorted(hist.items(), key=-n)`); take `n`.
pub fn top_form_types(forms: &[String], n: usize) -> Vec<(String, usize)> {
    let mut counts: HashMap<String, usize> = HashMap::new();
    let mut order: Vec<String> = Vec::new();
    for form in forms {
        if let std::collections::hash_map::Entry::Vacant(e) = counts.entry(form.clone()) {
            e.insert(0);
            order.push(form.clone());
        }
        counts[form] += 1;
    }
    let mut ranked: Vec<(String, usize)> =
        order.into_iter().map(|t| (t.clone(), counts[&t])).collect();
    ranked.sort_by(|a, b| b.1.cmp(&a.1));
    ranked.truncate(n);
    ranked
}

/// `t=n, ...` rendering of the top-types histogram.
pub fn format_histogram(top: &[(String, usize)]) -> String {
    top.iter()
        .map(|(t, n)| format!("{t}={n}"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Upstream zero-rows warning (only emitted when history is non-empty).
pub fn empty_match_warning(
    cik: &str,
    name: &str,
    total: usize,
    types: &[String],
    hist_text: &str,
) -> String {
    format!(
        "Warning: SEC EDGAR CIK {cik} ({name}) has {total} recent filings but NONE match types={}. Available form types: {hist_text}.",
        format_types_repr(types)
    )
}

/// Upstream insider-filer heuristic: no company-registrant types present.
pub fn looks_like_individual(forms: &[String]) -> bool {
    !forms.iter().any(|t| COMPANY_TYPES.contains(&t.as_str()))
}

/// Upstream individual-filer note (`company` renders as repr or `None`).
pub fn individual_filer_note(cik: &str, company: Option<&str>) -> String {
    let who = match company {
        Some(c) => python_repr(c),
        None => "None".to_string(),
    };
    format!(
        "Note: CIK {cik} appears to be an INDIVIDUAL filer (insider Form 3/4/5 only), not a corporate registrant. The resolver may have matched an officer/director named {who} rather than a company."
    )
}

/// Success line (upstream `main` stdout).
pub fn wrote_message(count: usize, out: &str) -> String {
    format!("Wrote {count} EDGAR filing rows to {out}")
}

/// Upstream `csv.DictWriter` `QUOTE_MINIMAL` escaping.
pub fn csv_escape_field(field: &str) -> String {
    if field.contains(|c| c == '"' || c == ',' || c == '\n' || c == '\r') {
        format!("\"{}\"", field.replace('"', "\"\""))
    } else {
        field.to_string()
    }
}

/// Header + rows with `\r\n` (the `csv` module default lineterminator).
pub fn render_csv(rows: &[FilingRow]) -> String {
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
pub fn write_rows_csv(out_path: &Path, rows: &[FilingRow]) -> io::Result<()> {
    if let Some(parent) = out_path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    std::fs::write(out_path, render_csv(rows))
}

/// Header-only CSV for the unresolvable-company path.
pub fn write_empty_csv(out_path: &Path) -> io::Result<()> {
    write_rows_csv(out_path, &[])
}

/// Host of `url` for redacted 429 text (scheme-split only, no `url` crate).
pub fn host_of(url: &str) -> &str {
    let after_scheme = url.split_once("://").map(|(_, rest)| rest).unwrap_or(url);
    let end = after_scheme
        .find(|c| c == '/' || c == '?' || c == '#')
        .unwrap_or(after_scheme.len());
    &after_scheme[..end]
}

fn io_err(e: io::Error) -> SecEdgarError {
    SecEdgarError::Io(e.to_string())
}

/// Upstream `fetch()` with injected seams (file writes are real; network and
/// stderr are injected). Resolve failure writes a header-only CSV and returns
/// `Ok(0)`; every other user error is `Err` with the upstream text.
pub fn fetch_to_csv_with<Fatom, Fjson>(
    req: &FetchRequest,
    user_agent: &str,
    fetch_atom: Fatom,
    fetch_json: Fjson,
    warn: &mut dyn FnMut(String),
) -> Result<usize, SecEdgarError>
where
    Fatom: Fn(&str) -> Result<String, String>,
    Fjson: Fn(&str) -> Result<Value, String>,
{
    if user_agent.trim().is_empty() {
        return Err(SecEdgarError::MissingUserAgent);
    }
    let out_path = Path::new(&req.out_path);
    let mut cik = req.cik.clone();
    if cik.is_none() {
        if let Some(company) = req.company.as_deref() {
            let url = build_resolve_url(company);
            match fetch_atom(&url) {
                Err(transport) => return Err(SecEdgarError::Transport(transport)),
                Ok(body) => match parse_resolve_body(&body) {
                    None => {
                        warn(resolve_error_notice(&resolve_failure_message(company)));
                        write_empty_csv(out_path)
                            .map_err(io_err)?;
                        return Ok(0);
                    }
                    Some((found, resolved)) => {
                        if !resolved.is_empty() {
                            warn(resolved_message(company, &found, &resolved));
                        }
                        cik = Some(found);
                    }
                },
            }
        }
    }
    let Some(cik_raw) = cik else {
        return Err(SecEdgarError::MustSupply);
    };
    let cik10 = pad_cik(&cik_raw);
    let url = submissions_url(&cik10);
    let payload = fetch_json(&url).map_err(SecEdgarError::Transport)?;
    if !payload.is_object() {
        return Err(SecEdgarError::UnexpectedShape(cik10));
    }
    let (name, forms, dates, accessions, primary_docs, periods) = extract_recent(&payload);
    let type_set = build_type_set(&req.types);
    let rows = build_rows(
        &name,
        &cik10,
        &forms,
        &dates,
        &accessions,
        &primary_docs,
        &periods,
        type_set.as_ref(),
        req.since.as_deref(),
    );
    write_rows_csv(out_path, &rows).map_err(io_err)?;
    if rows.is_empty() && !forms.is_empty() {
        let total = forms.len();
        let top = top_form_types(&forms, 8);
        warn(empty_match_warning(
            &cik10,
            &name,
            total,
            &req.types,
            &format_histogram(&top),
        ));
        if looks_like_individual(&forms) {
            warn(individual_filer_note(&cik10, req.company.as_deref()));
        }
    }
    Ok(rows.len())
}

fn sleep_backoff(attempt: usize, retry_after: Option<&str>) {
    if let Some(value) = retry_after {
        if !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit()) {
            if let Ok(secs) = value.parse::<u64>() {
                std::thread::sleep(Duration::from_secs(secs));
                return;
            }
        }
    }
    std::thread::sleep(Duration::from_secs_f64(1.5_f64.powi(attempt as i32 + 1)));
}

/// Single GET with the upstream `_http.get` contract: 429 fails immediately
/// with host + body snippet; 5xx/transport retry 3 times.
fn http_get_text(url: &str, user_agent: &str) -> Result<String, String> {
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|e| format!("SEC EDGAR request build failed: {e}"))?;
    let mut last_error = String::from("SEC EDGAR request failed");
    for attempt in 0..=3 {
        let response = match client
            .get(url)
            .header(reqwest::header::USER_AGENT, user_agent)
            .send()
        {
            Ok(response) => response,
            Err(e) => {
                last_error = format!("SEC EDGAR request failed: {e}");
                if attempt < 3 {
                    sleep_backoff(attempt, None);
                    continue;
                }
                return Err(last_error);
            }
        };
        let status = response.status().as_u16();
        if status == 429 {
            let body = response.text().unwrap_or_default();
            let snippet: String = body.chars().take(300).collect();
            return Err(format!(
                "HTTP 429 rate-limited by {}. Slow down or supply a real API key. Body: {snippet}",
                host_of(url)
            ));
        }
        if matches!(status, 500 | 502 | 503 | 504) {
            let retry_after = response
                .headers()
                .get("retry-after")
                .and_then(|v| v.to_str().ok())
                .map(|s| s.to_string());
            last_error = format!("SEC EDGAR HTTP {status}");
            if attempt < 3 {
                sleep_backoff(attempt, retry_after.as_deref());
                continue;
            }
            return Err(last_error);
        }
        if !(200..300).contains(&status) {
            return Err(format!("SEC EDGAR HTTP {status} from {}", host_of(url)));
        }
        return response
            .text()
            .map_err(|e| format!("SEC EDGAR decode failed: {e}"));
    }
    Err(last_error)
}

/// Real atom fetch (one outer attempt; retry lives inside [`http_get_text`]).
pub fn real_fetch_atom(url: &str, user_agent: &str) -> Result<String, String> {
    http_get_text(url, user_agent)
}

/// Real submissions JSON fetch.
pub fn real_fetch_json(url: &str, user_agent: &str) -> Result<Value, String> {
    let text = http_get_text(url, user_agent)?;
    serde_json::from_str(&text).map_err(|e| format!("SEC EDGAR decode failed: {e}"))
}

/// Production entry point: env UA, real network, stderr warnings.
pub fn fetch_to_csv(req: &FetchRequest) -> Result<usize, SecEdgarError> {
    let ua = user_agent_from_env()?;
    fetch_to_csv_with(
        req,
        &ua,
        |url| real_fetch_atom(url, &ua),
        |url| real_fetch_json(url, &ua),
        &mut |msg| eprintln!("{msg}"),
    )
}
