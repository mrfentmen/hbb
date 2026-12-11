//! USDA FoodData Central nutrition search, ported from
//! `optional-skills/health/fitness-nutrition/scripts/nutrition_search.py` @ a6d60ed
//! (85 LOC, status missing).
//!
//! Upstream is a stdlib-only CLI: it reads `USDA_API_KEY` (falls back to
//! `DEMO_KEY`), builds a `GET {BASE}/foods/search` URL with
//! `urllib.parse.quote`, fetches with `urllib.request.urlopen` (15 s
//! timeout), prints `API error: ...` to stderr and returns `None` on any
//! exception, then renders each food's key nutrients with `display()` and
//! iterates queries from argv (or stdin when argv is `["-"]`).
//!
//! SEAM (documented): the live HTTP fetch is NOT in this module. Upstream's
//! `urllib.request.urlopen` maps to the workspace `reqwest` client, which is
//! owned by the caller. This module builds the exact request
//! ([`SearchRequest`]) and parses/formats the response; the caller executes
//! it via [`SearchExecutor`]. Tests use recorded JSON fixtures and a local
//! test-double executor only — never the network.
//!
//! DOCUMENTED DIVERGENCES:
//! - Upstream sends an empty query to the server; Rust rejects it with
//!   [`NutritionSearchError::EmptyQuery`] before any I/O.
//! - Upstream passes `max_results` through unchecked; Rust rejects `0` with
//!   [`NutritionSearchError::InvalidMaxResults`].
//! - Upstream prints `API error: ...` to stderr and returns `None`; Rust
//!   returns typed [`NutritionSearchError`] values and lets the caller
//!   decide how to report them.

use std::fmt;

/// USDA FoodData Central API root (`BASE` upstream).
pub const API_BASE: &str = "https://api.nal.usda.gov/fdc/v1";

/// Fallback key when `USDA_API_KEY` is unset (upstream `API_KEY` default).
pub const DEMO_KEY: &str = "DEMO_KEY";

/// Name of the environment variable upstream reads.
pub const API_KEY_ENV_VAR: &str = "USDA_API_KEY";

/// `Accept` header upstream sends on every request.
pub const ACCEPT_HEADER: &str = "application/json";

/// Upstream `urlopen(req, timeout=15)`.
pub const REQUEST_TIMEOUT_SECS: u64 = 15;

/// Upstream `time.sleep(1)` between queries when more than one is given.
pub const RATE_LIMIT_DELAY_SECS: u64 = 1;

/// Data types pinned in the upstream query string.
pub const DATA_TYPES: &str = "Foundation,SR Legacy";

/// Default `max_results` of upstream `search()` (its `main()` passes 2).
pub const DEFAULT_MAX_RESULTS: u32 = 3;

/// Upstream `main()` page size.
pub const MAIN_PAGE_SIZE: u32 = 2;

/// Typed failures for the pure request/response layer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NutritionSearchError {
    /// No queries supplied (upstream prints usage and exits 1).
    MissingQueries,
    /// Query is empty or all whitespace (upstream would send it; refused here).
    EmptyQuery,
    /// `max_results` is 0 (upstream would send `pageSize=0`).
    InvalidMaxResults(u32),
    /// Transport failure text (upstream `API error: ...` on stderr).
    ApiError(String),
    /// Response body is not valid search JSON.
    ParseError(String),
}

impl fmt::Display for NutritionSearchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingQueries => write!(f, "no food query supplied"),
            Self::EmptyQuery => write!(f, "food query must not be empty"),
            Self::InvalidMaxResults(n) => write!(f, "invalid page size: {n}"),
            Self::ApiError(msg) => write!(f, "API error: {msg}"),
            Self::ParseError(msg) => write!(f, "invalid search response: {msg}"),
        }
    }
}

impl std::error::Error for NutritionSearchError {}

/// Resolve the API key exactly like upstream: env value when set and
/// non-empty, otherwise `DEMO_KEY`.
pub fn resolve_api_key(env_value: Option<&str>) -> String {
    match env_value {
        Some(v) if !v.is_empty() => v.to_string(),
        _ => DEMO_KEY.to_string(),
    }
}

/// Read `USDA_API_KEY` from the process environment (upstream module-level
/// `os.environ.get`).
pub fn api_key() -> String {
    resolve_api_key(std::env::var(API_KEY_ENV_VAR).ok().as_deref())
}

/// True when the resolved key is the rate-limited demo key.
pub fn is_demo_key(key: &str) -> bool {
    key == DEMO_KEY
}

/// `urllib.parse.quote(query)` with the default `safe='/'`: keep
/// `A-Za-z0-9_.-~/`, percent-encode every other UTF-8 byte with uppercase
/// hex.
pub fn quote_query(query: &str) -> String {
    let mut out = String::with_capacity(query.len());
    for b in query.as_bytes() {
        match b {
            b'A'..=b'Z'
            | b'a'..=b'z'
            | b'0'..=b'9'
            | b'_'
            | b'.'
            | b'-'
            | b'~'
            | b'/' => out.push(*b as char),
            _ => {
                out.push('%');
                out.push(char::from_digit((*b >> 4) as u32, 16).unwrap_or('0').to_ascii_uppercase());
                out.push(char::from_digit(((*b & 0x0F)) as u32, 16).unwrap_or('0').to_ascii_uppercase());
            }
        }
    }
    out
}

/// Build the exact upstream search URL. The `dataType` suffix keeps the
/// upstream literal `Foundation,SR%20Legacy` (comma unescaped, space as
/// `%20`).
pub fn build_search_url(
    base: &str,
    api_key: &str,
    query: &str,
    max_results: u32,
) -> Result<String, NutritionSearchError> {
    if query.trim().is_empty() {
        return Err(NutritionSearchError::EmptyQuery);
    }
    if max_results == 0 {
        return Err(NutritionSearchError::InvalidMaxResults(max_results));
    }
    let base = base.trim_end_matches('/');
    Ok(format!(
        "{base}/foods/search?api_key={api_key}&query={}&pageSize={max_results}&dataType=Foundation,SR%20Legacy",
        quote_query(query),
    ))
}

/// The executable form of [`build_search_url`]: URL plus the headers and
/// timeout upstream applies. A [`SearchExecutor`] turns this into bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchRequest {
    pub url: String,
    pub accept: String,
    pub timeout_secs: u64,
}

/// Build a [`SearchRequest`] for one query (upstream `search()` URL plus
/// the `Accept: application/json` header and 15 s timeout).
pub fn build_search_request(
    query: &str,
    max_results: u32,
    api_key: &str,
) -> Result<SearchRequest, NutritionSearchError> {
    Ok(SearchRequest {
        url: build_search_url(API_BASE, api_key, query, max_results)?,
        accept: ACCEPT_HEADER.to_string(),
        timeout_secs: REQUEST_TIMEOUT_SECS,
    })
}

/// Executor seam for the live fetch (upstream `urlopen`). Implemented by
/// the caller with the workspace HTTP client; test doubles live in tests.
pub trait SearchExecutor {
    /// Fetch `request.url` and return the raw JSON body. Transport failures
    /// surface as [`NutritionSearchError::ApiError`].
    fn fetch_json(&self, request: &SearchRequest) -> Result<String, NutritionSearchError>;
}

/// One `foodNutrients` entry: the nutrient name plus its raw JSON value
/// (`None` when the entry has no `value`, matching upstream `.get("value",
/// "?")`).
#[derive(Debug, Clone, PartialEq)]
pub struct FoodNutrient {
    pub nutrient_name: String,
    pub value: Option<serde_json::Value>,
}

/// One food from the `foods` array.
#[derive(Debug, Clone, PartialEq)]
pub struct Food {
    pub description: Option<String>,
    pub fdc_id: Option<serde_json::Value>,
    pub nutrients: Vec<FoodNutrient>,
}

/// Parsed `foods/search` response. A missing `foods` key means zero foods
/// (upstream `data.get("foods")` falsy prints "No results found").
#[derive(Debug, Clone, PartialEq)]
pub struct SearchResponse {
    pub foods: Vec<Food>,
}

/// Parse a raw `foods/search` JSON body into [`SearchResponse`].
pub fn parse_search_response(body: &str) -> Result<SearchResponse, NutritionSearchError> {
    let value: serde_json::Value =
        serde_json::from_str(body).map_err(|e| NutritionSearchError::ParseError(e.to_string()))?;
    let foods = value
        .get("foods")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let mut out = Vec::with_capacity(foods.len());
    for item in &foods {
        let nutrients = item
            .get("foodNutrients")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default()
            .iter()
            .map(|n| FoodNutrient {
                nutrient_name: n
                    .get("nutrientName")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
                    .to_string(),
                value: n.get("value").cloned(),
            })
            .collect();
        out.push(Food {
            description: item
                .get("description")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string()),
            fdc_id: item.get("fdcId").cloned(),
            nutrients,
        });
    }
    Ok(SearchResponse { foods: out })
}

/// Look up one nutrient by upstream display name; `None` when absent.
pub fn nutrient_value<'a>(food: &'a Food, name: &str) -> Option<&'a serde_json::Value> {
    food.nutrients
        .iter()
        .find(|n| n.nutrient_name == name)
        .and_then(|n| n.value.as_ref())
}

/// Render one raw nutrient value like upstream's f-string: numbers as-is,
/// strings verbatim, missing/null as `?`.
pub fn format_nutrient_value(value: Option<&serde_json::Value>) -> String {
    match value {
        None => "?".to_string(),
        Some(serde_json::Value::Null) => "?".to_string(),
        Some(serde_json::Value::Number(n)) => n.to_string(),
        Some(serde_json::Value::String(s)) => s.clone(),
        Some(serde_json::Value::Bool(true)) => "True".to_string(),
        Some(serde_json::Value::Bool(false)) => "False".to_string(),
        Some(other) => other.to_string(),
    }
}

fn json_scalar_text(value: Option<&serde_json::Value>, fallback: &str) -> String {
    match value {
        Some(serde_json::Value::String(s)) => s.clone(),
        Some(serde_json::Value::Number(n)) => n.to_string(),
        Some(serde_json::Value::Bool(true)) => "True".to_string(),
        Some(serde_json::Value::Bool(false)) => "False".to_string(),
        _ => fallback.to_string(),
    }
}

/// Render one food exactly like upstream `display()`: five lines, `?` for
/// every missing nutrient, `N/A` for a missing description or FDC id.
pub fn format_food(food: &Food) -> String {
    let cal = format_nutrient_value(nutrient_value(food, "Energy"));
    let prot = format_nutrient_value(nutrient_value(food, "Protein"));
    let fat = format_nutrient_value(nutrient_value(food, "Total lipid (fat)"));
    let carb = format_nutrient_value(nutrient_value(food, "Carbohydrate, by difference"));
    let fib = format_nutrient_value(nutrient_value(food, "Fiber, total dietary"));
    let sug = format_nutrient_value(nutrient_value(food, "Sugars, total including NLEA"));
    let description = food.description.as_deref().unwrap_or("N/A");
    let fdc_id = json_scalar_text(food.fdc_id.as_ref(), "N/A");
    format!(
        "  {description}\n    Calories : {cal} kcal\n    Protein  : {prot}g\n    Fat      : {fat}g\n    Carbs    : {carb}g (fiber: {fib}g, sugar: {sug}g)\n    FDC ID   : {fdc_id}"
    )
}

/// Upstream per-query banner: `\n--- {QUERY.UPPER()} (per 100g) ---`.
pub fn format_header(query: &str) -> String {
    format!("\n--- {} (per 100g) ---", query.to_uppercase())
}

/// Upstream `main()` query collection: argv `["-"]` reads non-blank stdin
/// lines, otherwise argv items are used verbatim. Empty input is
/// [`NutritionSearchError::MissingQueries`] (upstream prints usage/exit 1).
pub fn collect_queries(argv: &[String], stdin_lines: &[String]) -> Result<Vec<String>, NutritionSearchError> {
    if argv.len() < 2 {
        return Err(NutritionSearchError::MissingQueries);
    }
    if argv[1] == "-" {
        let queries: Vec<String> = stdin_lines
            .iter()
            .map(|line| line.trim().to_string())
            .filter(|line| !line.is_empty())
            .collect();
        if queries.is_empty() {
            return Err(NutritionSearchError::MissingQueries);
        }
        return Ok(queries);
    }
    Ok(argv[1..].to_vec())
}

/// Upstream DEMO_KEY tip (two lines) or `None` for a real key.
pub fn demo_tip(api_key: &str) -> Option<String> {
    if is_demo_key(api_key) {
        Some(
            "\nTip: using DEMO_KEY (30 req/hr). Set USDA_API_KEY for 1000 req/hr.\nFree signup: https://fdc.nal.usda.gov/api-key-signup/"
                .to_string(),
        )
    } else {
        None
    }
}
