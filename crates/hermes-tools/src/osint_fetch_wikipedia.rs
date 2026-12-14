//! Wikipedia + Wikidata entity lookup (OSINT investigation script port).
//!
//! PARITY: `optional-skills/research/osint-investigation/scripts/fetch_wikipedia.py`
//! @ a6d60ed (266 LOC, ported 1:1). HTTP transport matches that script's
//! sibling `_http.py` (`get`/`get_json`): `HERMES_OSINT_UA` user-agent,
//! 30 s timeout, 3 retries with `1.5 ** (attempt + 1)` backoff, `Retry-After`
//! honored on 500/502/503/504, HTTP 429 raised immediately with the host and
//! the first 300 body chars.
//!
//! Query flow (same order as upstream `fetch`):
//! 1. OpenSearch lists candidate articles (server-side `min(limit, 20)`).
//! 2. Per kept hit: REST summary for the bio, `pageprops` for the Wikidata
//!    QID (skipped with `no_wikidata`), `wbgetentities` claims + batched
//!    (50) label resolution for structured facts.
//! 3. Rows are written as CSV with [`COLUMNS`] order and Python `csv`
//!    `QUOTE_MINIMAL` escaping (`\r\n` line endings).
//!
//! DOCUMENTED DIVERGENCES: none. The public `fetch`/`fetch_with` take
//! `usize` limits; a negative CLI `--limit` has no meaning at this layer
//! (upstream `argparse` would pass it to `min()`/`[:]` server- and
//! client-side slicing).

use std::path::Path;
use std::time::Duration;

use indexmap::IndexMap;
use serde_json::Value;

/// Wikipedia OpenSearch endpoint (article candidates).
pub const WP_OPENSEARCH: &str = "https://en.wikipedia.org/w/api.php";
/// Wikipedia REST summary endpoint (per-article bio; title appended).
pub const WP_SUMMARY: &str = "https://en.wikipedia.org/api/rest_v1/page/summary/";
/// Wikidata Action API endpoint (QID lookup, claims, labels).
pub const WD_ACTION: &str = "https://www.wikidata.org/w/api.php";

/// Default `User-Agent` when `HERMES_OSINT_UA` is unset (matches `_http.py`).
pub const DEFAULT_UA: &str = "hermes-osint-investigation/0.2 (+https://github.com/NousResearch/hermes-agent; set HERMES_OSINT_UA env var to identify yourself per Wikimedia / SEC fair-use guidance)";
/// Env var overriding the `User-Agent` header.
pub const UA_ENV: &str = "HERMES_OSINT_UA";

/// CSV column order, byte-for-byte the upstream `COLUMNS` list.
pub const COLUMNS: &[&str] = &[
    "source",
    "label",
    "description",
    "qid",
    "wikipedia_title",
    "wikipedia_url",
    "wikidata_url",
    "instance_of",
    "country",
    "occupation",
    "employer",
    "date_of_birth",
    "place_of_birth",
    "summary",
];

/// Wikidata property → row slot (upstream `interesting` mapping order).
const INTERESTING: &[(&str, &str)] = &[
    ("P31", "instance_of"),
    ("P17", "country"),
    ("P27", "country"),
    ("P106", "occupation"),
    ("P108", "employer"),
    ("P569", "date_of_birth"),
    ("P19", "place_of_birth"),
];

/// Typed fetch failures. Carries no secret: messages name the host at most.
#[derive(Debug, thiserror::Error)]
pub enum WikiError {
    /// Transport / status failure.
    #[error("wikipedia fetch http failed: {0}")]
    Http(String),
    /// Response was not valid JSON.
    #[error("wikipedia fetch invalid json: {0}")]
    Json(String),
    /// Filesystem failure writing the CSV.
    #[error("wikipedia fetch io failed: {0}")]
    Io(String),
}

impl From<std::io::Error> for WikiError {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e.to_string())
    }
}

/// One OpenSearch candidate (upstream `_wp_search` hit dict).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WikiHit {
    /// Article title.
    pub title: String,
    /// OpenSearch description snippet.
    pub description: String,
    /// Article URL.
    pub url: String,
}

/// One output row in [`COLUMNS`] order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WikiRow {
    /// `"wikipedia+wikidata"` when a QID resolved, else `"wikipedia"`.
    pub source: String,
    /// Article title.
    pub label: String,
    /// REST summary description (fallback: hit description), trimmed.
    pub description: String,
    /// Wikidata QID (`""` when unresolved or `no_wikidata`).
    pub qid: String,
    /// Article title.
    pub wikipedia_title: String,
    /// Article URL.
    pub wikipedia_url: String,
    /// `https://www.wikidata.org/wiki/{qid}` or `""`.
    pub wikidata_url: String,
    /// `"; "`-joined labels.
    pub instance_of: String,
    /// `"; "`-joined labels (P17 + P27).
    pub country: String,
    /// `"; "`-joined labels.
    pub occupation: String,
    /// `"; "`-joined labels.
    pub employer: String,
    /// Joined dates, truncated to 10 chars (`""` when none).
    pub date_of_birth: String,
    /// `"; "`-joined labels.
    pub place_of_birth: String,
    /// REST `extract` with `\n` → space, truncated to 1000 chars.
    pub summary: String,
}

/// Slot → values, insertion-ordered like the upstream facts dict.
pub type Facts = IndexMap<String, Vec<String>>;

// ── URL encoding (urllib parity, no new deps) ─────────────────────────────

/// `urllib.parse.quote_plus(value, safe="")`: unreserved kept, space → `+`,
/// everything else `%XX` uppercase over UTF-8 bytes.
fn quote_plus(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char);
            }
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

/// `urllib.parse.quote(segment)` with the default `safe="/"`: like
/// [`quote_plus`] but `/` is kept and space becomes `%20`.
fn quote_path_segment(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' => {
                out.push(byte as char);
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

/// `urllib.parse.urlencode(pairs)` in the given order.
fn encode_params(pairs: &[(&str, &str)]) -> String {
    pairs
        .iter()
        .map(|(k, v)| format!("{}={}", quote_plus(k), quote_plus(v)))
        .collect::<Vec<_>>()
        .join("&")
}

// ── URL builders ──────────────────────────────────────────────────────────

/// OpenSearch URL for `query`, server-side clamped to `min(limit, 20)`.
pub fn opensearch_url(query: &str, limit: usize) -> String {
    let eff = limit.min(20).to_string();
    format!(
        "{WP_OPENSEARCH}?{}",
        encode_params(&[
            ("action", "opensearch"),
            ("search", query),
            ("limit", eff.as_str()),
            ("format", "json"),
        ])
    )
}

/// REST summary URL for `title` (spaces → underscores, then quoted).
pub fn summary_url(title: &str) -> String {
    format!(
        "{WP_SUMMARY}{}",
        quote_path_segment(&title.replace(' ', "_"))
    )
}

/// `pageprops` URL resolving the Wikidata QID for `title`.
pub fn qid_lookup_url(title: &str) -> String {
    format!(
        "{WP_OPENSEARCH}?{}",
        encode_params(&[
            ("action", "query"),
            ("format", "json"),
            ("prop", "pageprops"),
            ("ppprop", "wikibase_item"),
            ("titles", title),
            ("redirects", "1"),
        ])
    )
}

/// `wbgetentities` claims URL for `qid`.
pub fn claims_url(qid: &str) -> String {
    format!(
        "{WD_ACTION}?{}",
        encode_params(&[
            ("action", "wbgetentities"),
            ("ids", qid),
            ("props", "claims"),
            ("format", "json"),
        ])
    )
}

/// `wbgetentities` label URL for a batch of QIDs (caller keeps ≤ 50).
pub fn labels_url(batch: &[&str]) -> String {
    let ids = batch.join("|");
    format!(
        "{WD_ACTION}?{}",
        encode_params(&[
            ("action", "wbgetentities"),
            ("ids", ids.as_str()),
            ("props", "labels"),
            ("languages", "en"),
            ("format", "json"),
        ])
    )
}

// ── Parsers (pure; operate on fetched JSON) ────────────────────────────────

/// Parse an OpenSearch `[query, titles, descs, urls]` payload into hits.
/// Non-list or short (< 4) payloads yield no hits, as upstream does.
pub fn parse_wp_search(data: &Value) -> Vec<WikiHit> {
    let list = match data.as_array() {
        Some(l) if l.len() >= 4 => l,
        _ => return Vec::new(),
    };
    let titles = list[1].as_array().cloned().unwrap_or_default();
    let descs = list[2].as_array().cloned().unwrap_or_default();
    let urls = list[3].as_array().cloned().unwrap_or_default();
    titles
        .iter()
        .enumerate()
        .map(|(i, t)| WikiHit {
            title: t.as_str().unwrap_or("").to_string(),
            description: descs
                .get(i)
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            url: urls
                .get(i)
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
        })
        .collect()
}

/// First `wikibase_item` QID across `query.pages`, or `""` (upstream returns
/// `""` on any miss or transport failure; the failure swallow lives in
/// [`qid_for_title_with`]).
pub fn parse_qid_for_title(data: &Value) -> String {
    let pages = data
        .get("query")
        .and_then(|q| q.get("pages"))
        .and_then(Value::as_object);
    let pages = match pages {
        Some(p) => p,
        None => return String::new(),
    };
    for page in pages.values() {
        if let Some(qid) = page
            .get("pageprops")
            .and_then(|pp| pp.get("wikibase_item"))
            .and_then(Value::as_str)
        {
            if !qid.is_empty() {
                return qid.to_string();
            }
        }
    }
    String::new()
}

/// Extract `YYYY-MM-DD` from a Wikidata time literal such as
/// `+1955-10-28T00:00:00Z` (upstream regex `[+-]?(\d{4})-(\d{2})-(\d{2})`).
pub fn wikidata_date(raw: &str) -> Option<String> {
    let b = raw.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let mut j = i;
        if j < b.len() && (b[j] == b'+' || b[j] == b'-') {
            j += 1;
        }
        let ok = j + 10 <= b.len()
            && b[j..j + 4].iter().all(|c| c.is_ascii_digit())
            && b[j + 4] == b'-'
            && b[j + 5..j + 7].iter().all(|c| c.is_ascii_digit())
            && b[j + 7] == b'-'
            && b[j + 8..j + 10].iter().all(|c| c.is_ascii_digit());
        if ok {
            return Some(raw[j..j + 10].to_string());
        }
        i += 1;
    }
    None
}

/// Split a `claims` object into `(facts, qid_to_slots)`, visiting
/// [`INTERESTING`] in order. Time literals become dates, `string` values are
/// kept verbatim, entity references are deferred to label resolution.
pub fn collect_claim_facts(
    claims: &serde_json::Map<String, Value>,
) -> (Facts, IndexMap<String, Vec<String>>) {
    let mut facts: Facts = Facts::new();
    let mut qid_to_slots: IndexMap<String, Vec<String>> = IndexMap::new();
    for (prop_id, slot) in INTERESTING {
        let list = claims
            .get(*prop_id)
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        for claim in &list {
            let dv = claim
                .get("mainsnak")
                .and_then(|m| m.get("datavalue"))
                .and_then(Value::as_object);
            let dv = match dv {
                Some(d) => d,
                None => continue,
            };
            let vtype = dv.get("type").and_then(Value::as_str).unwrap_or("");
            let value = match dv.get("value") {
                Some(v) => v,
                None => continue,
            };
            if vtype == "wikibase-entityid" {
                if let Some(vqid) = value.get("id").and_then(Value::as_str) {
                    if !vqid.is_empty() {
                        let slots = qid_to_slots.entry(vqid.to_string()).or_default();
                        if !slots.contains(&slot.to_string()) {
                            slots.push(slot.to_string());
                        }
                    }
                }
            } else if vtype == "time" {
                if let Some(raw) = value.get("time").and_then(Value::as_str) {
                    if let Some(date) = wikidata_date(raw) {
                        facts.entry(slot.to_string()).or_default().push(date);
                    }
                }
            } else if vtype == "string" {
                if let Some(s) = value.as_str() {
                    facts
                        .entry(slot.to_string())
                        .or_default()
                        .push(s.to_string());
                }
            }
        }
    }
    (facts, qid_to_slots)
}

/// Append English labels for `entities` (`wbgetentities` response) to
/// `facts`; missing labels fall back to the QID itself.
pub fn apply_label_batch(
    facts: &mut Facts,
    qid_to_slots: &IndexMap<String, Vec<String>>,
    entities: &serde_json::Map<String, Value>,
) {
    for (vqid, ent) in entities {
        let label = ent
            .get("labels")
            .and_then(|l| l.get("en"))
            .and_then(|e| e.get("value"))
            .and_then(Value::as_str)
            .unwrap_or(vqid);
        let label = if label.is_empty() { vqid } else { label };
        if let Some(slots) = qid_to_slots.get(vqid) {
            for slot in slots {
                facts
                    .entry(slot.clone())
                    .or_default()
                    .push(label.to_string());
            }
        }
    }
}

/// Order-preserving per-slot dedup (upstream `deduped` pass).
pub fn dedup_facts(facts: &mut Facts) {
    for vals in facts.values_mut() {
        let mut seen = std::collections::HashSet::new();
        vals.retain(|v| seen.insert(v.clone()));
    }
}

/// Python `repr` for the stderr/stdout messages (`'...'` quoting).
fn python_repr(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('\'');
    for ch in s.chars() {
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

fn slot_joined(facts: &Facts, slot: &str) -> String {
    facts.get(slot).map(|v| v.join("; ")).unwrap_or_default()
}

/// Build one CSV row (upstream `fetch` row dict, key-for-key).
pub fn build_row(
    title: &str,
    hit_description: &str,
    hit_url: &str,
    summary: &Value,
    qid: &str,
    facts: &Facts,
) -> WikiRow {
    let summary_desc = summary
        .get("description")
        .and_then(Value::as_str)
        .unwrap_or("");
    let desc = if summary_desc.is_empty() {
        hit_description
    } else {
        summary_desc
    };
    let date_joined = slot_joined(facts, "date_of_birth");
    let date_of_birth = if facts.contains_key("date_of_birth") {
        date_joined.chars().take(10).collect()
    } else {
        String::new()
    };
    let extract = summary.get("extract").and_then(Value::as_str).unwrap_or("");
    WikiRow {
        source: if qid.is_empty() {
            "wikipedia".to_string()
        } else {
            "wikipedia+wikidata".to_string()
        },
        label: title.to_string(),
        description: desc.trim().to_string(),
        qid: qid.to_string(),
        wikipedia_title: title.to_string(),
        wikipedia_url: hit_url.to_string(),
        wikidata_url: if qid.is_empty() {
            String::new()
        } else {
            format!("https://www.wikidata.org/wiki/{qid}")
        },
        instance_of: slot_joined(facts, "instance_of"),
        country: slot_joined(facts, "country"),
        occupation: slot_joined(facts, "occupation"),
        employer: slot_joined(facts, "employer"),
        date_of_birth,
        place_of_birth: slot_joined(facts, "place_of_birth"),
        summary: extract.replace('\n', " ").chars().take(1000).collect(),
    }
}

// ── CSV (Python QUOTE_MINIMAL parity) ─────────────────────────────────────

/// Quote one field iff it holds `"`, `,`, `\n`, or `\r` (`"` doubled).
pub fn escape_csv_field(s: &str) -> String {
    if s.contains(['"', ',', '\n', '\r']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

fn row_record(row: &WikiRow) -> [String; 14] {
    [
        row.source.clone(),
        row.label.clone(),
        row.description.clone(),
        row.qid.clone(),
        row.wikipedia_title.clone(),
        row.wikipedia_url.clone(),
        row.wikidata_url.clone(),
        row.instance_of.clone(),
        row.country.clone(),
        row.occupation.clone(),
        row.employer.clone(),
        row.date_of_birth.clone(),
        row.place_of_birth.clone(),
        row.summary.clone(),
    ]
}

/// Render header + rows with `\r\n` endings (Python `csv` default dialect).
pub fn render_csv(rows: &[WikiRow]) -> String {
    let mut out = String::new();
    out.push_str(&COLUMNS.join(","));
    out.push_str("\r\n");
    for row in rows {
        let record = row_record(row);
        let escaped: Vec<String> = record.iter().map(|f| escape_csv_field(f)).collect();
        out.push_str(&escaped.join(","));
        out.push_str("\r\n");
    }
    out
}

/// Create parent dirs and write [`render_csv`] output (upstream `open(out)`).
pub fn write_csv_rows(out_path: &Path, rows: &[WikiRow]) -> Result<(), WikiError> {
    if let Some(parent) = out_path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    std::fs::write(out_path, render_csv(rows))?;
    Ok(())
}

// ── HTTP (sibling `_http.py` parity) ───────────────────────────────────────

/// Effective `User-Agent`: `HERMES_OSINT_UA` or [`DEFAULT_UA`].
pub fn user_agent() -> String {
    std::env::var(UA_ENV).unwrap_or_else(|_| DEFAULT_UA.to_string())
}

/// Host part of `url` for the 429 message (`urlsplit(url).netloc`).
fn host_of(url: &str) -> &str {
    let after = url.split_once("://").map(|(_, r)| r).unwrap_or(url);
    let end = after.find(['/', '?', '#']).unwrap_or(after.len());
    &after[..end]
}

fn backoff_duration(backoff: f64, attempt: u32) -> Duration {
    Duration::from_millis((1000.0 * backoff.powi(attempt as i32 + 1)) as u64)
}

fn transport_message(error: &reqwest::Error) -> String {
    if error.is_timeout() {
        return "request timed out".to_string();
    }
    if error.is_connect() {
        return "connection failed".to_string();
    }
    let first = error.to_string();
    let first = first.lines().next().unwrap_or("request failed");
    let cut = match first.find("http") {
        Some(i) => first[..i].trim_end().to_string(),
        None => first.to_string(),
    };
    if cut.trim().is_empty() {
        return "request failed".to_string();
    }
    cut.chars().take(200).collect()
}

/// GET bytes with `_http.py` retry semantics: 429 fails immediately,
/// 500/502/503/504 retry with `Retry-After` (digit seconds) else backoff.
pub fn http_get_bytes(url: &str) -> Result<Vec<u8>, WikiError> {
    http_get_bytes_with(url, 3, 1.5, Duration::from_secs(30))
}

fn http_get_bytes_with(
    url: &str,
    max_retries: u32,
    backoff: f64,
    timeout: Duration,
) -> Result<Vec<u8>, WikiError> {
    let ua = user_agent();
    let client = reqwest::blocking::Client::builder()
        .timeout(timeout)
        .build()
        .map_err(|e| WikiError::Http(e.to_string()))?;
    for attempt in 0..=max_retries {
        let response = match client.get(url).header("User-Agent", ua.clone()).send() {
            Ok(r) => r,
            Err(e) => {
                if attempt < max_retries {
                    std::thread::sleep(backoff_duration(backoff, attempt));
                    continue;
                }
                return Err(WikiError::Http(transport_message(&e)));
            }
        };
        let status = response.status().as_u16();
        if status == 429 {
            let body = response.text().unwrap_or_default();
            let snippet: String = body.chars().take(300).collect();
            return Err(WikiError::Http(format!(
                "HTTP 429 rate-limited by {}. Slow down or supply a real API key. Body: {snippet}",
                host_of(url)
            )));
        }
        if matches!(status, 500 | 502 | 503 | 504) {
            if attempt < max_retries {
                let wait = response
                    .headers()
                    .get("Retry-After")
                    .and_then(|v| v.to_str().ok())
                    .and_then(|s| s.trim().parse::<u64>().ok())
                    .map(Duration::from_secs)
                    .unwrap_or_else(|| backoff_duration(backoff, attempt));
                std::thread::sleep(wait);
                continue;
            }
            return Err(WikiError::Http(format!(
                "HTTP {status} from {}",
                host_of(url)
            )));
        }
        if !response.status().is_success() {
            return Err(WikiError::Http(format!(
                "HTTP {status} from {}",
                host_of(url)
            )));
        }
        let bytes = response
            .bytes()
            .map_err(|e| WikiError::Http(transport_message(&e)))?;
        return Ok(bytes.to_vec());
    }
    Err(WikiError::Http("unreachable".to_string()))
}

/// GET + JSON-decode (upstream `get_json`).
pub fn http_get_json(url: &str) -> Result<Value, WikiError> {
    let bytes = http_get_bytes(url)?;
    serde_json::from_slice(&bytes).map_err(|e| WikiError::Json(e.to_string()))
}

// ── Orchestration (upstream `fetch`) ───────────────────────────────────────

/// Summary lookup that swallows transport/JSON failures to `{}` with the
/// upstream stderr note (upstream `_wp_summary`).
fn summary_with(get: &dyn Fn(&str) -> Result<Value, WikiError>, title: &str) -> Value {
    match get(&summary_url(title)) {
        Ok(v) => v,
        Err(e) => {
            eprintln!(
                "Wikipedia summary lookup for {} failed: {e}",
                python_repr(title)
            );
            Value::Object(Default::default())
        }
    }
}

/// QID lookup that swallows every failure to `""` (upstream `_wd_qid_for_title`).
fn qid_for_title_with(get: &dyn Fn(&str) -> Result<Value, WikiError>, title: &str) -> String {
    match get(&qid_lookup_url(title)) {
        Ok(v) => parse_qid_for_title(&v),
        Err(_) => String::new(),
    }
}

/// Claims + batched label resolution for `qid` (upstream `_wd_lookup_by_qid`).
/// A failed claims fetch yields no facts; a failed label batch is skipped.
fn lookup_facts_with(get: &dyn Fn(&str) -> Result<Value, WikiError>, qid: &str) -> Facts {
    let claims_data = match get(&claims_url(qid)) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("Wikidata wbgetentities for {qid} failed: {e}");
            return Facts::new();
        }
    };
    let empty = serde_json::Map::new();
    let claims = claims_data
        .get("entities")
        .and_then(|e| e.get(qid))
        .and_then(|e| e.get("claims"))
        .and_then(Value::as_object)
        .unwrap_or(&empty);
    let (mut facts, qid_to_slots) = collect_claim_facts(claims);
    let qids: Vec<String> = qid_to_slots.keys().cloned().collect();
    for batch in qids.chunks(50) {
        let refs: Vec<&str> = batch.iter().map(String::as_str).collect();
        match get(&labels_url(&refs)) {
            Ok(v) => {
                let empty_ents = serde_json::Map::new();
                let entities = v
                    .get("entities")
                    .and_then(Value::as_object)
                    .unwrap_or(&empty_ents);
                apply_label_batch(&mut facts, &qid_to_slots, entities);
            }
            Err(e) => {
                eprintln!("Wikidata label batch failed: {e}");
            }
        }
    }
    dedup_facts(&mut facts);
    facts
}

/// Upstream `fetch` with an injectable JSON getter: production passes
/// [`http_get_json`]; tests pass recorded fixtures (no network).
pub fn fetch_with(
    query: &str,
    limit: usize,
    no_wikidata: bool,
    out_path: &Path,
    get: &dyn Fn(&str) -> Result<Value, WikiError>,
) -> Result<usize, WikiError> {
    let hits_data = get(&opensearch_url(query, limit))?;
    let hits = parse_wp_search(&hits_data);
    let mut rows: Vec<WikiRow> = Vec::new();
    for hit in hits.iter().take(limit) {
        if hit.title.is_empty() {
            continue;
        }
        let summary = summary_with(get, &hit.title);
        let qid = if no_wikidata {
            String::new()
        } else {
            qid_for_title_with(get, &hit.title)
        };
        let facts = if qid.is_empty() {
            Facts::new()
        } else {
            lookup_facts_with(get, &qid)
        };
        rows.push(build_row(
            &hit.title,
            &hit.description,
            &hit.url,
            &summary,
            &qid,
            &facts,
        ));
    }
    write_csv_rows(out_path, &rows)?;
    if rows.is_empty() {
        eprintln!(
            "Wikipedia: 0 articles for query={}. Private individuals not notable enough for a Wikipedia article won't appear here (the bar is real).",
            python_repr(query)
        );
    }
    Ok(rows.len())
}

/// Upstream `fetch` over the real network: resolve `query` to at most
/// `limit` articles, enrich via Wikidata unless `no_wikidata`, write the CSV
/// to `out_path`, and return the row count.
pub fn fetch(
    query: &str,
    limit: usize,
    no_wikidata: bool,
    out_path: &Path,
) -> Result<usize, WikiError> {
    fetch_with(query, limit, no_wikidata, out_path, &http_get_json)
}
