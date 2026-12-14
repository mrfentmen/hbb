//! ChEMBL target search, ported from
//! `optional-skills/research/drug-discovery/scripts/chembl_target.py` @ a6d60ed
//! (53 LOC, no upstream tests; contract derived from the script itself).
//!
//! Upstream flow: search `/target/search?q=<quoted>&limit=5&format=json`,
//! take `targets[0]`, then list `/activity?...&assay_type=B&limit=<n>&
//! order_by=-pchembl_value&format=json`, dedupe rows by
//! `molecule_chembl_id`, and print a fixed-width table.
//!
//! Transport seam: [`ChemblFetch`] is the only network boundary. Production
//! uses [`BlockingChemblFetch`] (workspace `reqwest` blocking client, 15 s
//! timeout, `Accept: application/json`, matching `urllib` in `get()`).
//! Tests implement the trait with recorded JSON fixtures; no live calls.

use std::time::Duration;

/// API root (`BASE` upstream).
pub const CHEMBL_BASE: &str = "https://www.ebi.ac.uk/chembl/api/data";
/// Default `--min-pchembl` (upstream argparse default).
pub const DEFAULT_MIN_PCHEMBL: f64 = 6.0;
/// Default `--limit` (upstream argparse default).
pub const DEFAULT_LIMIT: u32 = 10;
/// Target search page size (hard-coded `limit=5` upstream).
pub const TARGET_SEARCH_LIMIT: u32 = 5;
/// Network timeout matching `urlopen(..., timeout=15)` in `get()`.
const FETCH_TIMEOUT: Duration = Duration::from_secs(15);

/// Typed failures. URLs and bodies never travel in an error (cf. `web.rs`).
#[derive(Debug, thiserror::Error, PartialEq)]
pub enum ChemblError {
    /// Empty target query (upstream argparse requires the positional).
    #[error("target must not be empty")]
    EmptyTarget,
    /// Target search returned no usable `targets` entry (exit 1 upstream).
    #[error("No targets found.")]
    NoTargets,
    /// Transport / status / decode failure; URL redacted out.
    #[error("API error: {0}")]
    Api(String),
}

/// One entry of the `targets` array. Missing keys fall back exactly as the
/// script's `.get()` defaults do (`""` for the id, `"N/A"` at render time).
#[derive(Debug, Clone, PartialEq)]
pub struct ChemblTarget {
    pub target_chembl_id: String,
    pub pref_name: Option<String>,
    pub target_type: Option<String>,
    pub organism: Option<String>,
}

/// One entry of the `activities` array.
#[derive(Debug, Clone, PartialEq)]
pub struct ChemblActivity {
    pub molecule_chembl_id: String,
    pub pchembl_value: Option<String>,
    pub standard_type: Option<String>,
    pub standard_value: Option<String>,
    pub standard_units: Option<String>,
}

/// Minimal transport seam: GET a full URL, return parsed JSON.
/// `None` upstream (any exception in `get()`) surfaces as [`ChemblError::Api`].
pub trait ChemblFetch {
    fn get_json(&self, url: &str) -> Result<serde_json::Value, ChemblError>;
}

/// Real transport over the workspace `reqwest` blocking client.
pub struct BlockingChemblFetch;

impl ChemblFetch for BlockingChemblFetch {
    fn get_json(&self, url: &str) -> Result<serde_json::Value, ChemblError> {
        let client = reqwest::blocking::Client::builder()
            .timeout(FETCH_TIMEOUT)
            .build()
            .map_err(|e| ChemblError::Api(redact(&e.to_string())))?;
        let body = client
            .get(url)
            .header("Accept", "application/json")
            .send()
            .map_err(|e| ChemblError::Api(redact(&e.to_string())))?;
        let body = body
            .error_for_status()
            .map_err(|e| ChemblError::Api(redact(&e.to_string())))?;
        let bytes = body
            .bytes()
            .map_err(|e| ChemblError::Api(redact(&e.to_string())))?;
        serde_json::from_slice(&bytes).map_err(|e| ChemblError::Api(redact(&e.to_string())))
    }
}

/// Percent-encode like `urllib.parse.quote(s)` with the default `safe='/'`:
/// unreserved bytes plus `/` pass through, every other byte becomes `%XX`.
pub fn quote_query(value: &str) -> String {
    const UNRESERVED: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789_.-~/";
    let mut out = String::with_capacity(value.len());
    for b in value.as_bytes() {
        if UNRESERVED.contains(b) {
            out.push(*b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// `/target/search?q=<quoted>&limit=5&format=json` path. Empty query is a
/// typed error; upstream would send `q=` and find nothing.
pub fn target_search_endpoint(target: &str) -> Result<String, ChemblError> {
    if target.is_empty() {
        return Err(ChemblError::EmptyTarget);
    }
    Ok(format!(
        "/target/search?q={}&limit={TARGET_SEARCH_LIMIT}&format=json",
        quote_query(target)
    ))
}

/// `/activity?...&assay_type=B&...&order_by=-pchembl_value&format=json` path.
/// Floats render Python `!s`-style (`7.0`, not `7`), matching the f-string URL.
pub fn activity_endpoint(target_chembl_id: &str, min_pchembl: f64, limit: u32) -> String {
    format!(
        "/activity?target_chembl_id={target_chembl_id}\
         &pchembl_value__gte={}\
         &assay_type=B&limit={limit}&order_by=-pchembl_value&format=json",
        py_float(min_pchembl)
    )
}

/// Parse the `targets` array; entries without an object shape are skipped.
pub fn parse_targets(value: &serde_json::Value) -> Vec<ChemblTarget> {
    let Some(list) = value.get("targets").and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    list.iter()
        .filter_map(|t| {
            let obj = t.as_object()?;
            Some(ChemblTarget {
                target_chembl_id: obj
                    .get("target_chembl_id")
                    .and_then(json_string)
                    .unwrap_or_default(),
                pref_name: obj.get("pref_name").and_then(json_string),
                target_type: obj.get("target_type").and_then(json_string),
                organism: obj.get("organism").and_then(json_string),
            })
        })
        .collect()
}

/// Parse the `activities` array; entries without an object shape are skipped.
pub fn parse_activities(value: &serde_json::Value) -> Vec<ChemblActivity> {
    let Some(list) = value.get("activities").and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    list.iter()
        .filter_map(|a| {
            let obj = a.as_object()?;
            Some(ChemblActivity {
                molecule_chembl_id: obj
                    .get("molecule_chembl_id")
                    .and_then(json_string)
                    .unwrap_or_else(|| "N/A".to_string()),
                pchembl_value: obj.get("pchembl_value").and_then(json_string),
                standard_type: obj.get("standard_type").and_then(json_string),
                standard_value: obj.get("standard_value").and_then(json_string),
                standard_units: obj.get("standard_units").and_then(json_string),
            })
        })
        .collect()
}

/// First-seen order dedupe by `molecule_chembl_id` (the `seen` set upstream).
pub fn dedupe_activities(activities: Vec<ChemblActivity>) -> Vec<ChemblActivity> {
    let mut seen = std::collections::HashSet::new();
    activities
        .into_iter()
        .filter(|a| seen.insert(a.molecule_chembl_id.clone()))
        .collect()
}

/// Render the full stdout report: target header, table, unique-molecule total.
/// Numbers-as-strings keep Python `!s` formatting (`8.1`, not `8.10`).
pub fn render_report(
    target: &ChemblTarget,
    min_pchembl: f64,
    activities: &[ChemblActivity],
) -> String {
    let mut out = String::new();
    out.push_str(&format!(
        "\nTarget: {} ({})\n",
        target.pref_name.as_deref().unwrap_or("N/A"),
        target.target_chembl_id
    ));
    out.push_str(&format!(
        "Type: {} | Organism: {}\n",
        target.target_type.as_deref().unwrap_or("N/A"),
        target.organism.as_deref().unwrap_or("N/A")
    ));
    out.push_str(&format!(
        "\nFetching compounds with pChEMBL \u{2265} {}...\n\n",
        py_float(min_pchembl)
    ));
    out.push_str(&format!(
        "{:<18} {:>8} {:<12} {:<10} {}\n",
        "Molecule", "pChEMBL", "Type", "Value", "Units"
    ));
    out.push_str(&format!("{}\n", "-".repeat(65)));
    for a in activities {
        out.push_str(&format!(
            "{:<18} {:>8} {:<12} {:<10} {}\n",
            a.molecule_chembl_id,
            a.pchembl_value.as_deref().unwrap_or("N/A"),
            a.standard_type.as_deref().unwrap_or("N/A"),
            a.standard_value.as_deref().unwrap_or("N/A"),
            a.standard_units.as_deref().unwrap_or("N/A")
        ));
    }
    out.push_str(&format!("\nTotal: {} unique molecules\n", activities.len()));
    out
}

/// End-to-end flow against any [`ChemblFetch`]: search, take `targets[0]`,
/// list activities, dedupe, render. Empty activities render
/// `"No activities found."` (exit 0 upstream); empty targets is
/// [`ChemblError::NoTargets`] (exit 1 upstream). Per-row `sleep(0.1)`
/// pacing is omitted: the report renders as one batch string.
pub fn run(
    fetch: &impl ChemblFetch,
    target: &str,
    min_pchembl: f64,
    limit: u32,
) -> Result<String, ChemblError> {
    let search = fetch.get_json(&format!(
        "{CHEMBL_BASE}{}",
        target_search_endpoint(target)?
    ))?;
    let targets = parse_targets(&search);
    let Some(first) = targets.into_iter().next() else {
        return Err(ChemblError::NoTargets);
    };
    let acts = fetch.get_json(&format!(
        "{CHEMBL_BASE}{}",
        activity_endpoint(&first.target_chembl_id, min_pchembl, limit)
    ))?;
    let activities = dedupe_activities(parse_activities(&acts));
    if activities.is_empty() {
        return Ok("No activities found.".to_string());
    }
    Ok(render_report(&first, min_pchembl, &activities))
}

/// Float to Python `str(float)` form: `6.0` keeps `.0`, `inf`/`nan` lowercase.
fn py_float(value: f64) -> String {
    if value.is_nan() {
        return "nan".to_string();
    }
    if value.is_infinite() {
        return if value.is_sign_positive() {
            "inf".to_string()
        } else {
            "-inf".to_string()
        };
    }
    if value.fract() == 0.0 {
        format!("{value:.1}")
    } else {
        format!("{value}")
    }
}

/// JSON scalar to display string: numbers keep shortest form like `!s`.
fn json_string(value: &serde_json::Value) -> Option<String> {
    match value {
        serde_json::Value::String(s) => Some(s.clone()),
        serde_json::Value::Number(n) => Some(n.to_string()),
        serde_json::Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

/// First error line with any echoed URL cut (URLs may carry query terms).
fn redact(message: &str) -> String {
    let first = message.lines().next().unwrap_or("request failed");
    let trimmed = match first.find("http") {
        Some(i) => first[..i].trim_end(),
        None => first,
    };
    trimmed.chars().take(200).collect()
}
