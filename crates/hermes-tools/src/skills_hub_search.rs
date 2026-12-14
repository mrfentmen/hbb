//! Skills Hub discovery: centralized index fetch, source router order, and
//! parallel/unified search across source adapters.
//!
//! PARITY: `tools/skills_hub_search.py` @ a6d60ed (whole module, 270 lines).
//!
//! Upstream splits this out of `tools/skills_hub.py`; hub state (cache dir,
//! taps, JSON reads) is read from that module at call time. The same seams
//! apply here:
//! - `SkillMeta` mirrors `tools/skills_hub_models.py::SkillMeta` field for
//!   field (the models module is not yet ported; the shape is copied, not
//!   referenced, so this file stays buildable on its own).
//! - Provider labels mirror `tools/skills_hub_github.py` (`extra.provider`,
//!   lowercased tap labels); only the filter helpers live here.
//! - Sources are `Arc<dyn SkillSource>` (upstream passes object lists;
//!   `Arc` shares them with detached fan-out threads, same objects, no
//!   copies). `supports_provider_filter` stands in for the
//!   `isinstance(HermesIndexSource | GitHubSource)` check.
//! - `ROUTER_ORDER` is the `create_source_router` list literal. Object
//!   construction waits on the adapter modules (official, index, skills-sh,
//!   well-known, url, github, clawhub, lobehub, browse-sh); the order and
//!   the url-before-github invariant are tested here.
//! - Index transport is injectable (`load_hermes_index_with`); production
//!   uses `blocking_fetch_json` (reqwest blocking, 15 s timeout).
//! - Fan-out threads are detached (never joined), mirroring
//!   `shutdown(wait=False, cancel_futures=True)`: a slow source is reported
//!   in `timed_out_ids`, never blocks the caller.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use serde_json::Value;

/// Centralized skills index URL (docs site, rebuilt daily).
///
/// PARITY: `HERMES_INDEX_URL`.
pub const HERMES_INDEX_URL: &str =
    "https://hermes-agent.nousresearch.com/docs/api/skills-index.json";

/// Index cache TTL: 6 hours.
///
/// PARITY: `HERMES_INDEX_TTL`.
pub const HERMES_INDEX_TTL_SECS: u64 = 6 * 3600;

/// External API sources the centralized index stands in for when available.
///
/// PARITY: `_API_SOURCE_IDS`.
pub const API_SOURCE_IDS: &[&str] = &["github", "skills-sh", "clawhub", "lobehub", "well-known"];

/// Registries re-asked after an index miss. GitHub stays out: one miss would
/// burn an unauthenticated user's whole hourly budget.
///
/// PARITY: `_INDEX_MISS_FALLBACK_IDS`.
pub const INDEX_MISS_FALLBACK_IDS: &[&str] = &["skills-sh", "clawhub", "lobehub", "well-known"];

/// Cap on the fallback pass so a slow registry cannot turn an instant index
/// miss into a 30 s stall.
///
/// PARITY: `_INDEX_MISS_FALLBACK_BUDGET` (8.0 s).
pub const INDEX_MISS_FALLBACK_BUDGET: Duration = Duration::from_millis(8_000);

/// Default per-source result window when the caller passes no limits.
///
/// PARITY: `per_source_limits.get(source_id, 50)`.
pub const DEFAULT_PER_SOURCE_LIMIT: usize = 50;

/// Default overall search timeout used by [`unified_search`].
///
/// PARITY: `parallel_search_sources(..., overall_timeout=30)`.
pub const OVERALL_TIMEOUT_DEFAULT: Duration = Duration::from_secs(30);

/// `create_source_router` order, highest priority first.
///
/// PARITY: the list literal in `create_source_router`. Object construction
/// waits on the adapter modules; the order itself is load-bearing (url beats
/// github when both could claim a URL) and is pinned by test.
pub const ROUTER_ORDER: &[&str] = &[
    "official",
    "hermes-index",
    "skills-sh",
    "well-known",
    "url",
    "github",
    "clawhub",
    "lobehub",
    "browse-sh",
];

/// Ordered router source ids.
///
/// PARITY: `create_source_router` list order (ids only; adapters unported).
pub fn router_order() -> Vec<&'static str> {
    ROUTER_ORDER.to_vec()
}

/// Minimal skill metadata returned by search results.
///
/// PARITY: `tools/skills_hub_models.py::SkillMeta` (field for field).
#[derive(Debug, Clone, PartialEq)]
pub struct SkillMeta {
    /// Display name.
    pub name: String,
    /// Short description.
    pub description: String,
    /// Source id (`"official"`, `"github"`, `"clawhub"`, ...).
    pub source: String,
    /// Source-specific id (e.g. `"openai/skills/skill-creator"`).
    pub identifier: String,
    /// `"builtin"` | `"trusted"` | `"community"`.
    pub trust_level: String,
    /// Owning repo for github-backed skills.
    pub repo: Option<String>,
    /// Path within the repo.
    pub path: Option<String>,
    /// Search tags.
    pub tags: Vec<String>,
    /// Adapter extras; provider filter reads `extra["provider"]`.
    pub extra: HashMap<String, Value>,
}

impl SkillMeta {
    /// Build a metadata record with empty optionals.
    pub fn new(
        name: &str,
        description: &str,
        source: &str,
        identifier: &str,
        trust_level: &str,
    ) -> Self {
        Self {
            name: name.to_string(),
            description: description.to_string(),
            source: source.to_string(),
            identifier: identifier.to_string(),
            trust_level: trust_level.to_string(),
            repo: None,
            path: None,
            tags: Vec::new(),
            extra: HashMap::new(),
        }
    }

    /// Build from a centralized-index entry dict.
    ///
    /// PARITY: `HermesIndexSource._to_meta` defaults.
    pub fn from_index_entry(entry: &Value) -> Self {
        let get_str = |key: &str| {
            entry
                .get(key)
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string()
        };
        let tags = entry
            .get("tags")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        let extra = entry
            .get("extra")
            .and_then(Value::as_object)
            .map(|map| map.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
            .unwrap_or_default();
        Self {
            name: get_str("name"),
            description: get_str("description"),
            source: entry
                .get("source")
                .and_then(Value::as_str)
                .unwrap_or("hermes-index")
                .to_string(),
            identifier: get_str("identifier"),
            trust_level: entry
                .get("trust_level")
                .and_then(Value::as_str)
                .unwrap_or("community")
                .to_string(),
            repo: entry
                .get("repo")
                .and_then(Value::as_str)
                .map(str::to_string),
            path: entry
                .get("path")
                .and_then(Value::as_str)
                .map(str::to_string),
            tags,
            extra,
        }
    }

    /// Lowercased `extra["provider"]`, or `""` when absent.
    pub fn provider(&self) -> String {
        self.extra
            .get("provider")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_lowercase()
    }
}

/// Trust rank: builtin 2, trusted 1, community (and unknown) 0.
///
/// PARITY: `TRUST_RANK.get(level, 0)`.
pub fn trust_rank(level: &str) -> i32 {
    match level {
        "builtin" => 2,
        "trusted" => 1,
        _ => 0,
    }
}

/// Dedupe by identifier, keeping the higher-trust copy (first wins ties).
///
/// PARITY: `_dedupe_by_trust`.
pub fn dedupe_by_trust(results: Vec<SkillMeta>) -> Vec<SkillMeta> {
    let mut seen: HashMap<String, SkillMeta> = HashMap::new();
    let mut order: Vec<String> = Vec::new();
    for item in results {
        match seen.get(&item.identifier) {
            None => {
                order.push(item.identifier.clone());
                seen.insert(item.identifier.clone(), item);
            }
            Some(kept) => {
                if trust_rank(&item.trust_level) > trust_rank(&kept.trust_level) {
                    seen.insert(item.identifier.clone(), item);
                }
            }
        }
    }
    order
        .into_iter()
        .filter_map(|id| seen.remove(&id))
        .collect()
}

/// Accepted `--source` provider filters (lowercased tap labels).
///
/// PARITY: `_PROVIDER_FILTER_VALUES` from `GITHUB_TAP_PROVIDERS`.
pub const PROVIDER_FILTER_VALUES: &[&str] = &[
    "openai",
    "anthropic",
    "huggingface",
    "nvidia",
    "voltagent",
    "gstack",
    "minimax",
    "weights & biases",
    "qdrant",
    "pinecone",
    "notion",
    "airtable",
    "shopify",
];

/// Normalized provider filter when `--source` names one, else `""`.
///
/// PARITY: `_provider_filter_of`.
pub fn provider_filter_of(source_filter: &str) -> String {
    let value = source_filter.trim().to_lowercase();
    if PROVIDER_FILTER_VALUES.contains(&value.as_str()) {
        value
    } else {
        String::new()
    }
}

/// Keep only results whose `extra.provider` matches (case-insensitive).
///
/// PARITY: `_filter_results_by_provider`.
pub fn filter_results_by_provider(results: Vec<SkillMeta>, provider: &str) -> Vec<SkillMeta> {
    let want = provider.trim().to_lowercase();
    results
        .into_iter()
        .filter(|item| item.provider() == want)
        .collect()
}

/// Source adapter contract.
///
/// PARITY: `tools/skills_hub_models.py::SkillSource` (search surface only;
/// fetch/inspect belong to the install path in their own modules).
pub trait SkillSource: Send + Sync {
    /// Unique source id (e.g. `"github"`).
    fn source_id(&self) -> &str;
    /// Search for matching skills, up to `limit`.
    fn search(&self, query: &str, limit: usize) -> Vec<SkillMeta>;
    /// True when the source has a usable catalog (hermes-index only).
    fn is_available(&self) -> bool {
        false
    }
    /// True for sources that narrow before their top-N cut (index, github).
    fn supports_provider_filter(&self) -> bool {
        false
    }
    /// Provider-narrowed search for mixed-provider catalogs.
    ///
    /// Default filters after the cut; index/github adapters narrow before it.
    fn search_with_provider(
        &self,
        query: &str,
        limit: usize,
        provider: &str,
    ) -> Vec<SkillMeta> {
        filter_results_by_provider(self.search(query, limit), provider)
    }
}

/// Search a single source, swallowing panics to `[]`.
///
/// PARITY: `_search_one_source` (`except Exception -> []`).
pub fn search_one_source(
    src: &dyn SkillSource,
    query: &str,
    limit: usize,
    provider_filter: &str,
) -> (String, Vec<SkillMeta>) {
    let sid = src.source_id().to_string();
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        if !provider_filter.is_empty() && src.supports_provider_filter() {
            src.search_with_provider(query, limit, provider_filter)
        } else {
            src.search(query, limit)
        }
    }));
    match outcome {
        Ok(results) => (sid, results),
        Err(_) => {
            log::debug!("Search failed for {sid}");
            (sid, Vec::new())
        }
    }
}

/// Indices of `sources` to query for `source_filter`.
///
/// A provider filter selects like `"all"`; when the index is available it
/// stands in for the external API sources; `"official"` always runs
/// alongside an explicit source filter.
///
/// PARITY: `_select_active_sources`.
pub fn select_active_sources(
    sources: &[Arc<dyn SkillSource>],
    source_filter: &str,
) -> Vec<usize> {
    let effective = if provider_filter_of(source_filter).is_empty() {
        source_filter.to_string()
    } else {
        "all".to_string()
    };
    let index_available = effective == "all"
        && sources.iter().any(|src| {
            src.source_id() == "hermes-index" && src.is_available()
        });
    sources
        .iter()
        .enumerate()
        .filter_map(|(idx, src)| {
            let sid = src.source_id();
            if effective != "all" && sid != effective && sid != "official" {
                return None;
            }
            if index_available && API_SOURCE_IDS.contains(&sid) {
                return None;
            }
            Some(idx)
        })
        .collect()
}

/// Registries to consult after the index stood in for them and found nothing.
///
/// Empty for a browse, when the index was not consulted, on an index hit, on
/// an index timeout (no budget left), or under a provider filter.
///
/// PARITY: `_index_miss_fallback_sources`.
pub fn index_miss_fallback_sources(
    sources: &[Arc<dyn SkillSource>],
    active: &[usize],
    query: &str,
    source_counts: &HashMap<String, usize>,
    provider_filter: &str,
) -> Vec<usize> {
    if query.trim().is_empty() || !provider_filter.is_empty() {
        return Vec::new();
    }
    let active_set: HashSet<usize> = active.iter().copied().collect();
    if !active.iter().any(|&idx| sources[idx].source_id() == "hermes-index") {
        return Vec::new();
    }
    if source_counts.get("hermes-index") != Some(&0) {
        return Vec::new();
    }
    sources
        .iter()
        .enumerate()
        .filter_map(|(idx, src)| {
            if INDEX_MISS_FALLBACK_IDS.contains(&src.source_id()) && !active_set.contains(&idx) {
                Some(idx)
            } else {
                None
            }
        })
        .collect()
}

/// Query `active` in parallel until `deadline`, merging into the accumulators.
///
/// Slow sources land in `timed_out_ids`; worker threads are detached (never
/// joined), mirroring `shutdown(wait=False, cancel_futures=True)`.
///
/// PARITY: `_fan_out`.
#[allow(clippy::too_many_arguments)]
pub fn fan_out(
    sources: &[Arc<dyn SkillSource>],
    active: &[usize],
    query: &str,
    per_source_limits: &HashMap<String, usize>,
    provider_filter: &str,
    deadline: Instant,
    on_source_done: Option<&dyn Fn(&str, usize)>,
    all_results: &mut Vec<SkillMeta>,
    source_counts: &mut HashMap<String, usize>,
    timed_out_ids: &mut Vec<String>,
) {
    if active.is_empty() {
        return;
    }
    if Instant::now() >= deadline {
        timed_out_ids.extend(active.iter().map(|&idx| sources[idx].source_id().to_string()));
        return;
    }
    let (tx, rx) = mpsc::channel::<(String, Vec<SkillMeta>)>();
    let mut pending: HashSet<String> = HashSet::new();
    for &idx in active {
        let src = Arc::clone(&sources[idx]);
        let sid = src.source_id().to_string();
        pending.insert(sid.clone());
        let tx = tx.clone();
        let query = query.to_string();
        let provider = provider_filter.to_string();
        let limit = per_source_limits
            .get(sid.as_str())
            .copied()
            .unwrap_or(DEFAULT_PER_SOURCE_LIMIT);
        // Detached on purpose: never joined, so a wedged source cannot hold
        // the caller past `deadline` (upstream `shutdown(wait=False)`).
        std::thread::spawn(move || {
            let (_, results) = search_one_source(&**src, &query, limit, &provider);
            let _ = tx.send((sid, results));
        });
    }
    drop(tx);
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            break;
        }
        match rx.recv_timeout(remaining) {
            Ok((sid, mut results)) => {
                pending.remove(&sid);
                if !provider_filter.is_empty() {
                    // One owner for the merged provider cut (upstream `_fan_out`).
                    results = filter_results_by_provider(results, provider_filter);
                }
                if let Some(cb) = on_source_done {
                    cb(&sid, results.len());
                }
                source_counts.insert(sid, results.len());
                all_results.extend(results);
                if pending.is_empty() {
                    break;
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => break,
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    if !pending.is_empty() {
        let mut late: Vec<String> = pending.into_iter().collect();
        late.sort();
        if !late.is_empty() {
            log::debug!("Skills browse timed out waiting for: {}", late.join(", "));
        }
        timed_out_ids.extend(late);
    }
}

/// Search all sources in parallel with an overall timeout.
///
/// Returns `(all_results, source_counts, timed_out_ids)`. Under a provider
/// filter every source's results are narrowed before counting/merging.
///
/// PARITY: `parallel_search_sources`.
pub fn parallel_search_sources(
    sources: &[Arc<dyn SkillSource>],
    query: &str,
    per_source_limits: Option<&HashMap<String, usize>>,
    source_filter: &str,
    overall_timeout: Duration,
    on_source_done: Option<&dyn Fn(&str, usize)>,
) -> (Vec<SkillMeta>, HashMap<String, usize>, Vec<String>) {
    parallel_search_sources_with_fallback_budget(
        sources,
        query,
        per_source_limits,
        source_filter,
        overall_timeout,
        INDEX_MISS_FALLBACK_BUDGET,
        on_source_done,
    )
}

/// [`parallel_search_sources`] with an explicit fallback cap (test seam for
/// `_INDEX_MISS_FALLBACK_BUDGET`; production passes the constant).
pub fn parallel_search_sources_with_fallback_budget(
    sources: &[Arc<dyn SkillSource>],
    query: &str,
    per_source_limits: Option<&HashMap<String, usize>>,
    source_filter: &str,
    overall_timeout: Duration,
    fallback_budget: Duration,
    on_source_done: Option<&dyn Fn(&str, usize)>,
) -> (Vec<SkillMeta>, HashMap<String, usize>, Vec<String>) {
    let empty_limits = HashMap::new();
    let limits = per_source_limits.unwrap_or(&empty_limits);
    let active = select_active_sources(sources, source_filter);
    let provider_filter = provider_filter_of(source_filter);
    let mut all_results = Vec::new();
    let mut source_counts = HashMap::new();
    let mut timed_out_ids = Vec::new();
    if active.is_empty() {
        return (all_results, source_counts, timed_out_ids);
    }
    let deadline = Instant::now() + overall_timeout;
    fan_out(
        sources,
        &active,
        query,
        limits,
        &provider_filter,
        deadline,
        on_source_done,
        &mut all_results,
        &mut source_counts,
        &mut timed_out_ids,
    );
    let fallback = index_miss_fallback_sources(
        sources,
        &active,
        query,
        &source_counts,
        &provider_filter,
    );
    if !fallback.is_empty() {
        let fallback_deadline = deadline.min(Instant::now() + fallback_budget);
        fan_out(
            sources,
            &fallback,
            query,
            limits,
            &provider_filter,
            fallback_deadline,
            on_source_done,
            &mut all_results,
            &mut source_counts,
            &mut timed_out_ids,
        );
    }
    (all_results, source_counts, timed_out_ids)
}

/// Search all sources (in parallel) and merge results.
///
/// Dedupes by identifier, stable-sorts builtin first, then truncates.
///
/// PARITY: `unified_search`.
pub fn unified_search(
    query: &str,
    sources: &[Arc<dyn SkillSource>],
    source_filter: &str,
    limit: usize,
) -> Vec<SkillMeta> {
    let (all_results, _, _) = parallel_search_sources(
        sources,
        query,
        None,
        source_filter,
        OVERALL_TIMEOUT_DEFAULT,
        None,
    );
    let mut deduped = dedupe_by_trust(all_results);
    // Stable sort: trust cut never drops a builtin because a high-volume
    // community source finished first.
    deduped.sort_by_key(|item| -trust_rank(&item.trust_level));
    deduped.truncate(limit);
    deduped
}

/// Cache file for the centralized index under `index_cache_dir`.
///
/// PARITY: `_hermes_index_cache_file` (the dir itself comes from
/// `tools.skills_hub`, unported; callers pass it in).
pub fn hermes_index_cache_file(index_cache_dir: &Path) -> PathBuf {
    index_cache_dir.join("hermes-index.json")
}

/// Parsed JSON from `path` when it exists and is younger than `ttl`.
///
/// PARITY: `_read_json_if_fresh` (BOM-tolerant read; `f64::INFINITY`
/// disables expiry for the stale fallback).
pub fn read_json_if_fresh(path: &Path, ttl_secs: f64) -> Option<Value> {
    let metadata = fs::metadata(path).ok()?;
    if ttl_secs.is_finite() {
        let age = std::time::SystemTime::now()
            .duration_since(metadata.modified().ok()?)
            .unwrap_or(Duration::ZERO);
        if age.as_secs_f64() > ttl_secs {
            return None;
        }
    }
    let bytes = fs::read(path).ok()?;
    let text = String::from_utf8(bytes).ok()?;
    let stripped = text.strip_prefix('\u{FEFF}').unwrap_or(&text);
    serde_json::from_str(stripped).ok()
}

/// Stale index cache regardless of age.
///
/// PARITY: `_load_stale_index_cache`.
pub fn load_stale_index_cache(cache_file: &Path) -> Option<Value> {
    read_json_if_fresh(cache_file, f64::INFINITY)
}

/// Index fetch failure modes.
///
/// `Decode` retries with the next encoding; every other failure serves the
/// stale cache immediately (upstream `DecodingError` vs the rest).
#[derive(Debug, Clone, PartialEq)]
pub enum IndexFetchError {
    /// Non-200 status (carries the status code).
    Status(u16),
    /// Body undecodable under this encoding (retry with the next one).
    Decode(String),
    /// Transport failure.
    Transport(String),
    /// Body parsed but is not usable JSON.
    InvalidJson(String),
}

/// Fetch and parse the index with `Accept-Encoding: {encoding}`.
///
/// Production transport; tests inject a fake into [`load_hermes_index_with`].
pub fn blocking_fetch_json(url: &str, encoding: &str) -> Result<Value, IndexFetchError> {
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(15))
        .build()
        .map_err(|e| IndexFetchError::Transport(e.to_string()))?;
    let resp = client
        .get(url)
        .header("Accept-Encoding", encoding)
        .send()
        .map_err(|e| {
            if e.is_decode() {
                IndexFetchError::Decode(e.to_string())
            } else {
                IndexFetchError::Transport(e.to_string())
            }
        })?;
    let status = resp.status().as_u16();
    if status != 200 {
        return Err(IndexFetchError::Status(status));
    }
    let bytes = resp.bytes().map_err(|e| {
        if e.is_decode() {
            IndexFetchError::Decode(e.to_string())
        } else {
            IndexFetchError::Transport(e.to_string())
        }
    })?;
    // Raw gzip bytes are not UTF-8: retry uncompressed (upstream Brotli path).
    let text = String::from_utf8(bytes.to_vec())
        .map_err(|e| IndexFetchError::Decode(e.to_string()))?;
    serde_json::from_str(&text).map_err(|e| IndexFetchError::InvalidJson(e.to_string()))
}

/// Load the centralized index, cached for [`HERMES_INDEX_TTL_SECS`].
///
/// Tries `gzip, deflate` then `identity` (Brotli is never negotiated);
/// any failure serves the stale cache. Valid payloads are written back
/// (write errors ignored).
///
/// PARITY: `_load_hermes_index`.
pub fn load_hermes_index(cache_file: &Path) -> Option<Value> {
    load_hermes_index_with(cache_file, &blocking_fetch_json)
}

/// [`load_hermes_index`] with injectable transport (test seam).
pub fn load_hermes_index_with(
    cache_file: &Path,
    fetch: &dyn Fn(&str, &str) -> Result<Value, IndexFetchError>,
) -> Option<Value> {
    if let Some(cached) = read_json_if_fresh(cache_file, HERMES_INDEX_TTL_SECS as f64) {
        return Some(cached);
    }
    let mut data: Option<Value> = None;
    for encoding in ["gzip, deflate", "identity"] {
        match fetch(HERMES_INDEX_URL, encoding) {
            Ok(value) => {
                data = Some(value);
                break;
            }
            Err(IndexFetchError::Decode(e)) => {
                log::debug!("Hermes index decode failed: {e}");
            }
            Err(IndexFetchError::Status(status)) => {
                log::debug!("Hermes index fetch returned {status}");
                return load_stale_index_cache(cache_file);
            }
            Err(IndexFetchError::Transport(e)) | Err(IndexFetchError::InvalidJson(e)) => {
                log::debug!("Hermes index fetch failed: {e}");
                return load_stale_index_cache(cache_file);
            }
        }
    }
    let data = data?;
    if data.get("skills").is_none() {
        return load_stale_index_cache(cache_file);
    }
    if let Some(parent) = cache_file.parent() {
        let _ = fs::create_dir_all(parent);
    }
    // Best effort: a full disk never blanks the in-memory result.
    let _ = fs::write(cache_file, serde_json::to_string(&data).unwrap_or_default());
    Some(data)
}
