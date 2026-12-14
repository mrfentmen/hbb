//! arXiv search helper, ported from
//! `skills/research/arxiv/scripts/search_arxiv.py` @ a6d60ed (114 LOC).
//!
//! Pure request/validation logic plus an executor seam. No new HTTP
//! dependencies: the real fetch uses the workspace `reqwest` blocking client
//! (already used by [`crate::web`]), mirroring the upstream
//! `urllib.request.urlopen(..., timeout=15)` call with `User-Agent:
//! HermesAgent/1.0`.
//!
//! DOCUMENTED DIVERGENCES:
//! - Upstream prints `Error: provide a query, --author, --category, or --id`
//!   and calls `sys.exit(1)` when no selector is given; here
//!   [`SearchArxivError::MissingQuery`] carries that exact message and
//!   [`build_query_url`] returns it instead of exiting.
//! - Upstream prints `No results found.` and returns `None`; here
//!   [`parse_atom_xml`] returns an empty entry list and [`format_results`]
//!   renders that same line, so callers decide how to surface it.
//! - Upstream version split is `full_id.split('v')[0]`; mirrored exactly
//!   (first `v` wins), including old-format ids without `/abs/`.

use std::time::Duration;

const API_BASE: &str = "https://export.arxiv.org/api/query";

/// Request header set by the upstream script.
pub const USER_AGENT: &str = "HermesAgent/1.0";

/// Upstream `urlopen(..., timeout=15)`.
pub const FETCH_TIMEOUT: Duration = Duration::from_secs(15);

/// Upstream abstract truncation: `summary[:300]` plus `...` when longer.
pub const MAX_ABSTRACT_CHARS: usize = 300;

/// Exact upstream message when no selector is provided.
pub const MISSING_QUERY_MESSAGE: &str = "Error: provide a query, --author, --category, or --id";

/// Exact upstream line when a feed has no entries.
pub const NO_RESULTS_MESSAGE: &str = "No results found.";

/// Typed failures. Never carries URL bodies or secrets.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum SearchArxivError {
    /// No query, author, category, or id was provided.
    #[error("{0}")]
    MissingQuery(String),
    /// `--max` was not a valid integer.
    #[error("invalid --max value: {0}")]
    InvalidMaxResults(String),
    /// Transport failure (redacted, no URL echoed).
    #[error("arxiv fetch failed: {0}")]
    Http(String),
    /// Atom XML could not be parsed or a required field was missing.
    #[error("arxiv parse failed: {0}")]
    Parse(String),
}

/// Search parameters mirroring the upstream `search(...)` signature.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchArxivParams {
    pub query: Option<String>,
    pub author: Option<String>,
    pub category: Option<String>,
    pub ids: Option<String>,
    pub max_results: u32,
    pub sort: String,
}

impl Default for SearchArxivParams {
    fn default() -> Self {
        Self {
            query: None,
            author: None,
            category: None,
            ids: None,
            max_results: 5,
            sort: "relevance".to_string(),
        }
    }
}

/// One parsed Atom entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArxivEntry {
    /// Base id without version (`2402.03300`).
    pub arxiv_id: String,
    /// Version suffix including the `v` (`v7`) or empty when unversioned.
    pub version: String,
    /// Full id with version (`2402.03300v7`).
    pub full_id: String,
    pub title: String,
    pub published: String,
    pub updated: String,
    pub authors: Vec<String>,
    pub summary: String,
    pub categories: Vec<String>,
}

impl ArxivEntry {
    /// `https://arxiv.org/abs/{base}` (upstream link form strips the version).
    pub fn abs_url(&self) -> String {
        format!("https://arxiv.org/abs/{}", self.arxiv_id)
    }

    /// `https://arxiv.org/pdf/{base}` (upstream link form strips the version).
    pub fn pdf_url(&self) -> String {
        format!("https://arxiv.org/pdf/{}", self.arxiv_id)
    }
}

/// Parsed feed: optional OpenSearch total plus entries in feed order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedFeed {
    pub total: Option<u64>,
    pub entries: Vec<ArxivEntry>,
}

/// `urllib.parse.quote` with the default `safe='/'`: unreserved plus `/`
/// pass through, everything else becomes uppercase `%XX`.
pub fn percent_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for b in input.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~' | b'/') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Upstream `sort_map.get(sort, sort)`.
pub fn map_sort(sort: &str) -> &str {
    match sort {
        "relevance" => "relevance",
        "date" => "submittedDate",
        "updated" => "lastUpdatedDate",
        _ => sort,
    }
}

fn non_empty(value: &Option<String>) -> Option<&str> {
    value.as_deref().filter(|s| !s.trim().is_empty())
}

/// Build the upstream `search_query` value, or `None` when `ids` is set.
/// Errors with [`SearchArxivError::MissingQuery`] when no selector exists.
pub fn build_search_query(params: &SearchArxivParams) -> Result<Option<String>, SearchArxivError> {
    if let Some(ids) = non_empty(&params.ids) {
        let _ = ids;
        return Ok(None);
    }
    let mut parts: Vec<String> = Vec::new();
    if let Some(q) = non_empty(&params.query) {
        parts.push(format!("all:{}", percent_encode(q)));
    }
    if let Some(a) = non_empty(&params.author) {
        parts.push(format!("au:{}", percent_encode(a)));
    }
    if let Some(c) = non_empty(&params.category) {
        parts.push(format!("cat:{}", c.trim()));
    }
    if parts.is_empty() {
        return Err(SearchArxivError::MissingQuery(
            MISSING_QUERY_MESSAGE.to_string(),
        ));
    }
    Ok(Some(parts.join("+AND+")))
}

/// Build the exact upstream query URL. Parameter order matches the script:
/// `search_query` (or `id_list`), then `max_results`, `sortBy`, `sortOrder`.
pub fn build_query_url(params: &SearchArxivParams) -> Result<String, SearchArxivError> {
    let mut pairs: Vec<(String, String)> = Vec::new();
    match build_search_query(params)? {
        None => pairs.push((
            "id_list".to_string(),
            params.ids.as_deref().unwrap_or("").trim().to_string(),
        )),
        Some(q) => pairs.push(("search_query".to_string(), q)),
    }
    pairs.push(("max_results".to_string(), params.max_results.to_string()));
    pairs.push(("sortBy".to_string(), map_sort(&params.sort).to_string()));
    pairs.push(("sortOrder".to_string(), "descending".to_string()));
    let query = pairs
        .iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join("&");
    Ok(format!("{API_BASE}?{query}"))
}

/// Collect concatenated descendant text of an element.
fn element_text(node: roxmltree::Node) -> String {
    let mut buf = String::new();
    for descendant in node.descendants() {
        if let Some(text) = descendant.text() {
            buf.push_str(text);
        }
    }
    buf
}

/// First child element with a given local name (namespace-agnostic, matching
/// the upstream `a:` Atom lookup).
fn child_text(parent: roxmltree::Node, local: &str) -> Option<String> {
    parent
        .children()
        .find(|n| n.is_element() && n.tag_name().name() == local)
        .map(element_text)
}

fn required_text(
    entry: roxmltree::Node,
    local: &str,
    raw_id_hint: &str,
) -> Result<String, SearchArxivError> {
    child_text(entry, local).filter(|s| !s.trim().is_empty()).map_or_else(
        || {
            Err(SearchArxivError::Parse(format!(
                "entry {raw_id_hint} is missing <{local}>"
            )))
        },
        Ok,
    )
}

/// Upstream title/summary normalization: strip, then `\n` becomes a space.
fn clean_inline(raw: &str) -> String {
    raw.trim().replace('\n', " ")
}

/// Mirror `full_id.split('v')[0]` plus the version remainder.
fn split_version(full_id: &str) -> (String, String) {
    match full_id.find('v') {
        Some(idx) => (full_id[..idx].to_string(), full_id[idx..].to_string()),
        None => (full_id.to_string(), String::new()),
    }
}

fn parse_entry(entry: roxmltree::Node) -> Result<ArxivEntry, SearchArxivError> {
    let raw_id = required_text(entry, "id", "(unknown id)")?;
    let raw_id = raw_id.trim().to_string();
    let full_id = match raw_id.split_once("/abs/") {
        Some((_, tail)) => tail.to_string(),
        None => raw_id.clone(),
    };
    let (arxiv_id, version) = split_version(&full_id);
    let title = clean_inline(&required_text(entry, "title", &full_id)?);
    let published_full = required_text(entry, "published", &full_id)?;
    let updated_full = required_text(entry, "updated", &full_id)?;
    let summary = clean_inline(&required_text(entry, "summary", &full_id)?);
    let authors = entry
        .children()
        .filter(|n| n.is_element() && n.tag_name().name() == "author")
        .filter_map(|a| {
            a.children()
                .find(|n| n.is_element() && n.tag_name().name() == "name")
                .map(element_text)
        })
        .collect::<Vec<_>>();
    let categories = entry
        .children()
        .filter(|n| n.is_element() && n.tag_name().name() == "category")
        .filter_map(|c| c.attribute("term").map(str::to_string))
        .collect::<Vec<_>>();
    Ok(ArxivEntry {
        arxiv_id,
        version,
        full_id,
        title,
        published: published_full.chars().take(10).collect(),
        updated: updated_full.chars().take(10).collect(),
        authors,
        summary,
        categories,
    })
}

/// Parse an arXiv Atom response. Missing `totalResults` yields `total: None`.
pub fn parse_atom_xml(xml: &str) -> Result<ParsedFeed, SearchArxivError> {
    let doc =
        roxmltree::Document::parse(xml).map_err(|e| SearchArxivError::Parse(e.to_string()))?;
    let root = doc.root_element();
    let total = root
        .descendants()
        .find(|n| n.is_element() && n.tag_name().name() == "totalResults")
        .and_then(|n| n.text().map(str::trim).map(str::to_string))
        .map(|s| {
            s.parse::<u64>()
                .map_err(|_| SearchArxivError::Parse(format!("invalid totalResults: {s}")))
        })
        .transpose()?;
    let mut entries = Vec::new();
    for entry in root
        .children()
        .filter(|n| n.is_element() && n.tag_name().name() == "entry")
    {
        entries.push(parse_entry(entry)?);
    }
    Ok(ParsedFeed { total, entries })
}

/// Truncate to `MAX_ABSTRACT_CHARS` chars, appending `...` when longer.
pub fn truncate_abstract(summary: &str) -> String {
    if summary.chars().count() > MAX_ABSTRACT_CHARS {
        let head: String = summary.chars().take(MAX_ABSTRACT_CHARS).collect();
        format!("{head}...")
    } else {
        summary.to_string()
    }
}

/// Render one entry exactly like the upstream `print` block (1-based index).
pub fn format_entry(index: usize, entry: &ArxivEntry) -> String {
    format!(
        "{}. {}\n   ID: {}{} | Published: {} | Updated: {}\n   Authors: {}\n   Categories: {}\n   Abstract: {}\n   Links: {} | {}\n",
        index,
        entry.title,
        entry.arxiv_id,
        entry.version,
        entry.published,
        entry.updated,
        entry.authors.join(", "),
        entry.categories.join(", "),
        truncate_abstract(&entry.summary),
        entry.abs_url(),
        entry.pdf_url(),
    )
}

/// Render a full result set like the script: the `Found ...` header when the
/// feed carries a total, one block per entry, or `No results found.`.
pub fn format_results(feed: &ParsedFeed) -> String {
    if feed.entries.is_empty() {
        return format!("{NO_RESULTS_MESSAGE}\n");
    }
    let mut out = String::new();
    if let Some(total) = feed.total {
        out.push_str(&format!(
            "Found {total} results (showing {})\n\n",
            feed.entries.len()
        ));
    }
    for (i, entry) in feed.entries.iter().enumerate() {
        out.push_str(&format_entry(i + 1, entry));
        out.push('\n');
    }
    out
}

/// Real fetch over `reqwest` blocking with the upstream timeout and header.
pub fn fetch_atom_xml(url: &str) -> Result<String, SearchArxivError> {
    let client = reqwest::blocking::Client::builder()
        .timeout(FETCH_TIMEOUT)
        .user_agent(USER_AGENT)
        .build()
        .map_err(|e| SearchArxivError::Http(first_line(&e.to_string())))?;
    let response = client
        .get(url)
        .send()
        .map_err(|e| SearchArxivError::Http(map_fetch_error(&e)))?;
    let response = response
        .error_for_status()
        .map_err(|e| SearchArxivError::Http(first_line(&e.to_string())))?;
    response
        .text()
        .map_err(|e| SearchArxivError::Http(first_line(&e.to_string())))
}

fn map_fetch_error(error: &reqwest::Error) -> String {
    if error.is_timeout() {
        return "request timed out".to_string();
    }
    if error.is_connect() {
        return "connection failed".to_string();
    }
    first_line(&error.to_string())
}

fn first_line(message: &str) -> String {
    let first = message.lines().next().unwrap_or("request failed");
    let cut = match first.find("http") {
        Some(i) => first[..i].trim_end().to_string(),
        None => first.to_string(),
    };
    let cut = cut.trim();
    if cut.is_empty() {
        return "request failed".to_string();
    }
    cut.chars().take(200).collect()
}

/// Full search with an injected fetch (tests pass a fixture; production
/// passes [`fetch_atom_xml`]). Pure URL building plus parsing; the only
/// network lives inside `fetch`.
pub fn search_with_fetch(
    params: &SearchArxivParams,
    fetch: impl Fn(&str) -> Result<String, SearchArxivError>,
) -> Result<ParsedFeed, SearchArxivError> {
    let url = build_query_url(params)?;
    let xml = fetch(&url)?;
    parse_atom_xml(&xml)
}

/// Full search against the live arXiv API.
pub fn search(params: &SearchArxivParams) -> Result<ParsedFeed, SearchArxivError> {
    search_with_fetch(params, fetch_atom_xml)
}

/// CLI action mirroring the `__main__` block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CliAction {
    Help,
    Search(SearchArxivParams),
}

/// Parse CLI args exactly like the script: positional words join into the
/// query; `--max/--sort/--author/--category/--id` take a value; no args or
/// `-h`/`--help` first shows help.
pub fn parse_cli_args(args: &[String]) -> Result<CliAction, SearchArxivError> {
    if args.is_empty() || args[0] == "-h" || args[0] == "--help" {
        return Ok(CliAction::Help);
    }
    let mut query: Option<String> = None;
    let mut author: Option<String> = None;
    let mut category: Option<String> = None;
    let mut ids: Option<String> = None;
    let mut max_results: u32 = 5;
    let mut sort = "relevance".to_string();
    let mut positional: Vec<String> = Vec::new();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--max" if i + 1 < args.len() => {
                max_results = args[i + 1].parse::<u32>().map_err(|_| {
                    SearchArxivError::InvalidMaxResults(args[i + 1].clone())
                })?;
                i += 2;
            }
            "--sort" if i + 1 < args.len() => {
                sort = args[i + 1].clone();
                i += 2;
            }
            "--author" if i + 1 < args.len() => {
                author = Some(args[i + 1].clone());
                i += 2;
            }
            "--category" if i + 1 < args.len() => {
                category = Some(args[i + 1].clone());
                i += 2;
            }
            "--id" if i + 1 < args.len() => {
                ids = Some(args[i + 1].clone());
                i += 2;
            }
            _ => {
                positional.push(args[i].clone());
                i += 1;
            }
        }
    }
    if !positional.is_empty() {
        query = Some(positional.join(" "));
    }
    Ok(CliAction::Search(SearchArxivParams {
        query,
        author,
        category,
        ids,
        max_results,
        sort,
    }))
}
