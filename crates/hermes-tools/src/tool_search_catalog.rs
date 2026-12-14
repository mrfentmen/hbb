//! Deferred-tool catalog for tool search: BM25 retrieval over deferrable tool
//! defs plus the budgeted, byte-stable catalog listing embedded in the bridge.
//!
//! PARITY: `tools/tool_search_catalog.py` @ a6d60ed (whole module, 336 LOC,
//! ported 1:1 for observable behavior).
//!
//! DOCUMENTED DIVERGENCES:
//! - Snowball stemming (`snowballstemmer`, English) is approximated by the
//!   embedded Porter stemmer below (`stem_word`). No stemming crate is added
//!   (task forbids new dependencies); `tokenize` stems index and query with
//!   the same function so the upstream contract ("issues" matches
//!   `create_issue`) holds. Exact Snowball outputs may differ on rare words.
//! - Upstream `_stem` memoizes with `lru_cache` and keeps one stemmer per
//!   thread because Snowball stemmers carry mutable parse state. The Rust
//!   stemmer is a pure function with no shared state, so no cache or
//!   thread-local is needed; concurrent calls are deterministic by
//!   construction.
//! - Upstream lazy-imports `tools.registry`, `hermes_platform.declaration`
//!   and `tools.mcp.liveness` inside functions so tests can patch them. The
//!   Rust port reads `crate::registry::registry()` directly; the patch points
//!   are explicit `*_with` variants taking a `toolset_of` lookup and hidden
//!   rows (`build_catalog_with_lookup`, `build_catalog_listing_with_form_with`,
//!   `hidden_declared_sources_with`, `classify_source_with`). Production
//!   wrappers call the `_with` core with the global registry.
//! - `hidden_declared_sources` needs the platform declaration index and MCP
//!   liveness sentences, which live in unported crates. The grouping,
//!   availability, and sorting logic lives in `hidden_declared_sources_with`
//!   (fully ported); the zero-arg wrapper wires the global registry with
//!   "nothing declared" defaults, so it returns an empty vec until those
//!   crates land. The listing treats that as "no hidden servers", matching
//!   upstream when nothing is hidden.
//! - Python `len(text)` counts Unicode scalar values; all budgets here use
//!   `chars().count()`, never byte length, so the em-dash summary lines and
//!   the `CHARS_PER_TOKEN` gate match upstream on non-ASCII text.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use fancy_regex::Regex;
use once_cell::sync::Lazy;
use serde_json::Value;

/// Reserved bridge tool called to search the deferred catalog.
pub const TOOL_SEARCH_NAME: &str = "tool_search";
/// Reserved bridge tool called to describe deferred tools.
pub const TOOL_DESCRIBE_NAME: &str = "tool_describe";
/// Reserved bridge tool called to invoke a deferred tool.
pub const TOOL_CALL_NAME: &str = "tool_call";
/// All reserved bridge names (user/plugin/MCP tools may not take them).
pub const BRIDGE_TOOL_NAMES: [&str; 3] =
    [TOOL_SEARCH_NAME, TOOL_DESCRIBE_NAME, TOOL_CALL_NAME];
/// Chars-per-token rule of thumb; 4.0 slightly underestimates (fewer false activations).
pub const CHARS_PER_TOKEN: f64 = 4.0;
/// A catalog line is its tool's first sentence, clipped to this many chars.
pub const CATALOG_SUMMARY_MAX_CHARS: usize = 80;
/// Fraction of a long query's answerable terms a document must carry.
pub const MIN_QUERY_TERM_COVERAGE: f64 = 0.5;
/// Coverage only engages from this many answerable terms up.
pub const MIN_ANSWERABLE_TERMS_FOR_COVERAGE: usize = 4;
/// BM25 saturation parameter (upstream `_bm25_score` default `k1=1.5`).
const BM25_K1: f64 = 1.5;
/// BM25 length-normalization parameter (upstream default `b=0.75`).
const BM25_B: f64 = 0.75;

/// One deferrable tool, in a form the bridge tools can search and serve.
///
/// PARITY: `CatalogEntry` dataclass @ a6d60ed (upstream `_tokens` is `tokens` here).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogEntry {
    /// Verbatim tool name.
    pub name: String,
    /// Human description from the function block.
    pub description: String,
    /// The full `{"type":"function","function":{...}}` definition.
    pub schema: Value,
    /// `"mcp" | "plugin" | "other"`.
    pub source: String,
    /// Toolset name, e.g. `"mcp-github"` or `"kanban"`.
    pub source_name: String,
    /// Pre-tokenized search text for BM25.
    pub tokens: Vec<String>,
}

/// BM25 statistics shared by every query over a catalog.
///
/// PARITY: `_CorpusStats` tuple @ a6d60ed.
#[derive(Debug, Clone)]
pub struct CorpusStats {
    /// Token count per document, in catalog order.
    pub doc_lengths: Vec<usize>,
    /// Mean document length.
    pub avg_dl: f64,
    /// Token -> number of documents carrying it.
    pub doc_freq: HashMap<String, usize>,
    /// Number of documents.
    pub n_docs: usize,
}

/// Deterministic summary for a declared MCP server hidden by its check.
///
/// PARITY: dicts returned by `hidden_declared_sources` @ a6d60ed
/// (`{"name","tool_count","unavailable"}`). `tool_count` is `Option` because
/// the listing renders a `None` count as "tools unavailable" (upstream
/// `row.get("tool_count") is None` branch); this function always fills it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HiddenSourceRow {
    /// Server name without the `mcp-` prefix, e.g. `"github"`.
    pub name: String,
    /// Number of tools on the server.
    pub tool_count: Option<usize>,
    /// User-facing unavailability sentence.
    pub unavailable: String,
}

// ── tokenization + stemming ──────────────────────────────────────────────

fn is_consonant(word: &[u8], i: usize) -> bool {
    match word[i] as char {
        'a' | 'e' | 'i' | 'o' | 'u' => false,
        'y' => {
            if i == 0 {
                true
            } else {
                !is_consonant(word, i - 1)
            }
        }
        _ => true,
    }
}

fn measure(stem: &[u8]) -> usize {
    let mut m = 0;
    let mut i = 0;
    let n = stem.len();
    while i < n && is_consonant(stem, i) {
        i += 1;
    }
    loop {
        while i < n && !is_consonant(stem, i) {
            i += 1;
        }
        if i >= n {
            return m;
        }
        m += 1;
        while i < n && is_consonant(stem, i) {
            i += 1;
        }
        if i >= n {
            return m;
        }
    }
}

fn contains_vowel(word: &[u8]) -> bool {
    (0..word.len()).any(|i| !is_consonant(word, i))
}

fn ends_double_consonant(word: &[u8]) -> bool {
    let n = word.len();
    n >= 2 && word[n - 1] == word[n - 2] && is_consonant(word, n - 1)
}

fn cvc(word: &[u8]) -> bool {
    let n = word.len();
    if n < 3 {
        return false;
    }
    // Last: consonant, not w/x/y. Middle: vowel. First: consonant.
    if !is_consonant(word, n - 1) {
        return false;
    }
    if matches!(word[n - 1] as char, 'w' | 'x' | 'y') {
        return false;
    }
    if is_consonant(word, n - 2) {
        return false;
    }
    if !is_consonant(word, n - 3) {
        return false;
    }
    true
}

fn porter_step1a(mut w: Vec<u8>) -> Vec<u8> {
    if w.ends_with(b"sses") {
        w.truncate(w.len() - 2);
    } else if w.ends_with(b"ies") {
        w.truncate(w.len() - 2);
    } else if w.ends_with(b"ss") {
        // keep
    } else if w.ends_with(b"s") {
        w.truncate(w.len() - 1);
    }
    w
}

fn porter_tail(w: &mut Vec<u8>, suffix: &[u8], replacement: &[u8], min_m: usize) -> bool {
    if w.len() >= suffix.len() && w.ends_with(suffix) {
        let stem_len = w.len() - suffix.len();
        if measure(&w[..stem_len]) > min_m {
            w.truncate(stem_len);
            w.extend_from_slice(replacement);
            return true;
        }
    }
    false
}

/// Porter English stem of an already-lowercased ASCII token.
///
/// PARITY: `_stem` @ a6d60ed (Snowball English approximated; see module docs).
pub fn stem_word(token: &str) -> String {
    let mut w: Vec<u8> = token.as_bytes().to_vec();
    if w.len() <= 2 {
        return token.to_string();
    }
    // Step 1a.
    w = porter_step1a(w);
    // Step 1b.
    if w.ends_with(b"eed") {
        let stem_len = w.len() - 3;
        if measure(&w[..stem_len]) > 0 {
            w.truncate(w.len() - 1);
        }
    } else if w.ends_with(b"ed") {
        let stem_len = w.len() - 2;
        if contains_vowel(&w[..stem_len]) {
            w.truncate(stem_len);
            if w.ends_with(b"at") || w.ends_with(b"bl") || w.ends_with(b"iz") {
                w.push(b'e');
            } else if ends_double_consonant(&w)
                && !w.ends_with(b"l")
                && !w.ends_with(b"s")
                && !w.ends_with(b"z")
            {
                w.truncate(w.len() - 1);
            } else if measure(&w) == 1 && cvc(&w) {
                w.push(b'e');
            }
        }
    } else if w.ends_with(b"ing") {
        let stem_len = w.len() - 3;
        if contains_vowel(&w[..stem_len]) {
            w.truncate(stem_len);
            if w.ends_with(b"at") || w.ends_with(b"bl") || w.ends_with(b"iz") {
                w.push(b'e');
            } else if ends_double_consonant(&w)
                && !w.ends_with(b"l")
                && !w.ends_with(b"s")
                && !w.ends_with(b"z")
            {
                w.truncate(w.len() - 1);
            } else if measure(&w) == 1 && cvc(&w) {
                w.push(b'e');
            }
        }
    }
    // Step 1c.
    if w.ends_with(b"y") && contains_vowel(&w[..w.len() - 1]) {
        w.pop();
        w.push(b'i');
    }
    // Step 2.
    let step2: &[(&[u8], &[u8])] = &[
        (b"ational", b"ate"),
        (b"tional", b"tion"),
        (b"enci", b"ence"),
        (b"anci", b"ance"),
        (b"izer", b"ize"),
        (b"bli", b"ble"),
        (b"alli", b"al"),
        (b"entli", b"ent"),
        (b"eli", b"e"),
        (b"ousli", b"ous"),
        (b"ization", b"ize"),
        (b"ation", b"ate"),
        (b"ator", b"ate"),
        (b"alism", b"al"),
        (b"iveness", b"ive"),
        (b"fulness", b"ful"),
        (b"ousness", b"ous"),
        (b"aliti", b"al"),
        (b"iviti", b"ive"),
        (b"biliti", b"ble"),
        (b"logi", b"log"),
    ];
    for (suffix, rep) in step2 {
        let mut tmp = w.clone();
        if porter_tail(&mut tmp, suffix, rep, 0) {
            w = tmp;
            break;
        }
    }
    // Step 3.
    let step3: &[(&[u8], &[u8])] = &[
        (b"icate", b"ic"),
        (b"ative", b""),
        (b"alize", b"al"),
        (b"iciti", b"ic"),
        (b"ical", b"ic"),
        (b"ful", b""),
        (b"ness", b""),
    ];
    for (suffix, rep) in step3 {
        let mut tmp = w.clone();
        if porter_tail(&mut tmp, suffix, rep, 0) {
            w = tmp;
            break;
        }
    }
    // Step 4.
    let step4: &[&[u8]] = &[
        b"al", b"ance", b"ence", b"er", b"ic", b"able", b"ible", b"ant", b"ement",
        b"ment", b"ent", b"ou", b"ism", b"ate", b"iti", b"ous", b"ive", b"ize",
    ];
    let mut handled_ion = false;
    for suffix in step4 {
        let mut tmp = w.clone();
        if porter_tail(&mut tmp, suffix, b"", 1) {
            w = tmp;
            handled_ion = true;
            break;
        }
    }
    if !handled_ion && w.ends_with(b"ion") {
        let stem_len = w.len() - 3;
        if measure(&w[..stem_len]) > 1
            && (w[..stem_len].ends_with(b"s") || w[..stem_len].ends_with(b"t"))
        {
            w.truncate(stem_len);
        }
    }
    // Step 5a.
    if w.ends_with(b"e") {
        let stem_len = w.len() - 1;
        let m = measure(&w[..stem_len]);
        if m > 1 || (m == 1 && !cvc(&w[..stem_len])) {
            w.truncate(stem_len);
        }
    }
    // Step 5b.
    if measure(&w) > 1 && ends_double_consonant(&w) && w.ends_with(b"l") {
        w.truncate(w.len() - 1);
    }
    String::from_utf8(w).unwrap_or_else(|_| token.to_string())
}

/// Lowercase alphanumeric tokens, stemmed; shared by index and query paths.
///
/// PARITY: `_tokenize` @ a6d60ed.
pub fn tokenize(text: &str) -> Vec<String> {
    if text.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut current = String::new();
    for ch in text.chars() {
        if ch.is_ascii_alphanumeric() {
            current.push(ch.to_ascii_lowercase());
        } else if !current.is_empty() {
            out.push(stem_word(&current));
            current.clear();
        }
    }
    if !current.is_empty() {
        out.push(stem_word(&current));
    }
    out
}

// ── registry + search-text seams ─────────────────────────────────────────

fn function_object(td: &Value) -> Option<&serde_json::Map<String, Value>> {
    td.get("function")?.as_object()
}

fn function_name(td: &Value) -> &str {
    function_object(td)
        .and_then(|f| f.get("name"))
        .and_then(Value::as_str)
        .unwrap_or("")
}

fn function_description(td: &Value) -> &str {
    function_object(td)
        .and_then(|f| f.get("description"))
        .and_then(Value::as_str)
        .unwrap_or("")
}

fn function_param_names(td: &Value) -> Vec<String> {
    function_object(td)
        .and_then(|f| f.get("parameters"))
        .and_then(Value::as_object)
        .and_then(|p| p.get("properties"))
        .and_then(Value::as_object)
        .map(|props| props.keys().cloned().collect())
        .unwrap_or_default()
}

/// Toolset of a registered tool; `None` when unregistered.
///
/// PARITY: `_registry_toolset` @ a6d60ed (lookup failures never fail a call).
pub fn registry_toolset(name: &str) -> Option<String> {
    crate::registry::registry()
        .get_entry(name)
        .map(|e| e.toolset.clone())
}

/// Search-text blob: split name words + source label + description + top-level
/// parameter names. The `mcp__` prefix is dropped; the source label lets a
/// service-name query reach a tool whose own name omits the vendor.
///
/// PARITY: `_entry_search_text` @ a6d60ed.
pub fn entry_search_text(td: &Value, source_label: &str) -> String {
    let raw_name = function_name(td);
    let stripped = raw_name.strip_prefix("mcp__").unwrap_or(raw_name);
    let name_words: String = stripped
        .chars()
        .map(|c| {
            if matches!(c, '_' | '.' | ':' | '-') {
                ' '
            } else {
                c
            }
        })
        .collect();
    let extra = if !source_label.is_empty()
        && !name_words.split_whitespace().any(|w| w == source_label)
    {
        source_label
    } else {
        ""
    };
    let param_names = function_param_names(td).join(" ");
    format!(
        "{} {} {} {}",
        name_words,
        extra,
        function_description(td),
        param_names
    )
}

/// `(source_kind, source_name)` for a registered tool name.
///
/// PARITY: `_classify_source` @ a6d60ed.
pub fn classify_source(name: &str) -> (String, String) {
    classify_source_with(name, &|n| registry_toolset(n))
}

/// Test seam for [`classify_source`] (upstream patches `registry.get_entry`).
pub fn classify_source_with(
    name: &str,
    toolset_of: &dyn Fn(&str) -> Option<String>,
) -> (String, String) {
    match toolset_of(name) {
        None => ("other".to_string(), String::new()),
        Some(toolset) if toolset.starts_with("mcp-") => ("mcp".to_string(), toolset),
        Some(toolset) => ("plugin".to_string(), toolset),
    }
}

/// Build the deferred-tool catalog from the deferrable subset of tool-defs.
///
/// PARITY: `build_catalog` @ a6d60ed (reads the global registry).
pub fn build_catalog(tool_defs: &[Value]) -> Vec<CatalogEntry> {
    build_catalog_with_lookup(tool_defs, &|n| registry_toolset(n))
}

/// Test seam for [`build_catalog`] (upstream builds catalogs without the registry).
pub fn build_catalog_with_lookup(
    tool_defs: &[Value],
    toolset_of: &dyn Fn(&str) -> Option<String>,
) -> Vec<CatalogEntry> {
    let mut catalog = Vec::new();
    for td in tool_defs {
        let name = function_name(td);
        if name.is_empty() {
            continue;
        }
        let (source, source_name) = classify_source_with(name, toolset_of);
        let source_label = if source_name.is_empty() {
            String::new()
        } else {
            listing_group_label(&source_name)
        };
        catalog.push(CatalogEntry {
            name: name.to_string(),
            description: function_description(td).to_string(),
            schema: td.clone(),
            source,
            source_name,
            tokens: tokenize(&entry_search_text(td, &source_label)),
        });
    }
    catalog
}

// ── BM25 ─────────────────────────────────────────────────────────────────

/// Standard BM25 for one query against one document.
///
/// PARITY: `_bm25_score` @ a6d60ed (k1=1.5, b=0.75 inlined here).
pub fn bm25_score(
    query_tokens: &[String],
    doc_tokens: &[String],
    doc_lengths: &[usize],
    avg_dl: f64,
    doc_freq: &HashMap<String, usize>,
    n_docs: usize,
) -> f64 {
    let mut score = 0.0;
    let dl = doc_tokens.len();
    let mut doc_tf: HashMap<&str, usize> = HashMap::new();
    for tok in doc_tokens {
        *doc_tf.entry(tok.as_str()).or_insert(0) += 1;
    }
    for q in query_tokens {
        let df = doc_freq.get(q).copied().unwrap_or(0);
        let tf = doc_tf.get(q.as_str()).copied().unwrap_or(0);
        if df > 0 && tf > 0 {
            let idf = ((1.0 + (n_docs as f64 - df as f64 + 0.5) / (df as f64 + 0.5))).ln();
            let denom = tf as f64
                + BM25_K1 * (1.0 - BM25_B + BM25_B * dl as f64 / avg_dl.max(1.0));
            score += idf * tf as f64 * (BM25_K1 + 1.0) / denom;
        }
    }
    let _ = doc_lengths;
    score
}

/// BM25 statistics shared by every query over a catalog.
///
/// PARITY: `_corpus_stats` @ a6d60ed.
pub fn corpus_stats(catalog: &[CatalogEntry]) -> CorpusStats {
    let doc_lengths: Vec<usize> = catalog.iter().map(|e| e.tokens.len()).collect();
    let avg_dl = if doc_lengths.is_empty() {
        0.0
    } else {
        doc_lengths.iter().sum::<usize>() as f64 / doc_lengths.len() as f64
    };
    let mut doc_freq: HashMap<String, usize> = HashMap::new();
    for entry in catalog {
        let unique: HashSet<&String> = entry.tokens.iter().collect();
        for tok in unique {
            *doc_freq.entry(tok.clone()).or_insert(0) += 1;
        }
    }
    CorpusStats {
        doc_lengths,
        avg_dl,
        doc_freq,
        n_docs: catalog.len(),
    }
}

fn idf(token: &str, doc_freq: &HashMap<String, usize>, n_docs: usize) -> f64 {
    let df = doc_freq.get(token).copied().unwrap_or(0) as f64;
    (1.0 + (n_docs as f64 - df + 0.5) / (df + 0.5)).ln()
}

/// The query token with the highest IDF: the word that names the intent.
///
/// PARITY: `_gate_token` @ a6d60ed.
pub fn gate_token(
    query_tokens: &[String],
    doc_freq: &HashMap<String, usize>,
    n_docs: usize,
) -> String {
    let mut best = query_tokens[0].clone();
    let mut best_idf = idf(&best, doc_freq, n_docs);
    for tok in &query_tokens[1..] {
        let v = idf(tok, doc_freq, n_docs);
        if v > best_idf {
            best_idf = v;
            best = tok.clone();
        }
    }
    best
}

/// How many of a query's answerable unique terms a document must match.
///
/// PARITY: `_required_term_coverage` @ a6d60ed.
pub fn required_term_coverage(answerable_term_count: usize) -> usize {
    if answerable_term_count < MIN_ANSWERABLE_TERMS_FOR_COVERAGE {
        1
    } else {
        (answerable_term_count as f64 * MIN_QUERY_TERM_COVERAGE).ceil() as usize
    }
}

/// Top-`limit` catalog entries for `query` by BM25 (exact name match first).
///
/// Admission is by the query's rarest token, not by `score > 0`; long queries
/// additionally need [`required_term_coverage`] of their answerable terms.
///
/// PARITY: `search_catalog` @ a6d60ed.
pub fn search_catalog(
    catalog: &[CatalogEntry],
    query: &str,
    limit: usize,
    corpus_stats: Option<&CorpusStats>,
) -> Vec<CatalogEntry> {
    let query_tokens = if catalog.is_empty() || limit == 0 {
        Vec::new()
    } else {
        tokenize(query)
    };
    if query_tokens.is_empty() {
        return Vec::new();
    }
    match corpus_stats {
        Some(stats) => search_catalog_exact(catalog, query, &query_tokens, limit, stats),
        None => {
            let stats = corpus_stats_for(catalog);
            search_catalog_exact(catalog, query, &query_tokens, limit, &stats)
        }
    }
}

fn corpus_stats_for(catalog: &[CatalogEntry]) -> CorpusStats {
    corpus_stats(catalog)
}

/// Internal: search with the raw lowered query available for exact matching.
fn search_catalog_exact(
    catalog: &[CatalogEntry],
    raw_query: &str,
    query_tokens: &[String],
    limit: usize,
    stats: &CorpusStats,
) -> Vec<CatalogEntry> {
    let gate = gate_token(query_tokens, &stats.doc_freq, stats.n_docs);
    let answerable: HashSet<&String> = query_tokens
        .iter()
        .filter(|t| stats.doc_freq.get(*t).copied().unwrap_or(0) > 0)
        .collect();
    let required_terms = required_term_coverage(answerable.len());
    let exact_name = raw_query.trim().to_lowercase();
    let mut scored: Vec<(f64, &CatalogEntry)> = Vec::new();
    for entry in catalog {
        let is_exact = entry.name.to_lowercase() == exact_name;
        if !is_exact {
            let tokens: HashSet<&String> = entry.tokens.iter().collect();
            if !tokens.contains(&gate) {
                continue;
            }
            let matched = answerable.iter().filter(|t| tokens.contains(**t)).count();
            if matched < required_terms {
                continue;
            }
        }
        let score = if is_exact {
            f64::INFINITY
        } else {
            bm25_score(
                query_tokens,
                &entry.tokens,
                &stats.doc_lengths,
                stats.avg_dl,
                &stats.doc_freq,
                stats.n_docs,
            )
        };
        scored.push((score, entry));
    }
    // Stable descending sort keeps catalog order on ties (upstream `sort(reverse=True)`).
    scored.sort_by(|a, b| {
        b.0.partial_cmp(&a.0)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    scored
        .into_iter()
        .take(limit)
        .map(|(_, e)| e.clone())
        .collect()
}

// ── short descriptions ───────────────────────────────────────────────────

static SENTENCE_END_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?<!\be\.g)(?<!\bi\.e)(?<!\betc)[.!?](?=\s|$)")
        .expect("sentence-end regex")
});

/// First sentence of a tool description, clipped to `max_chars` on a word boundary.
///
/// PARITY: `_short_desc` @ a6d60ed.
pub fn short_desc_with_max(description: &str, max_chars: usize) -> String {
    let text: String = description.split_whitespace().collect::<Vec<_>>().join(" ");
    let first: &str = match SENTENCE_END_RE.find(&text) {
        Ok(Some(m)) => &text[..m.end()],
        _ => text.as_str(),
    };
    if first.chars().count() <= max_chars {
        return first.to_string();
    }
    let clipped: String = first.chars().take(max_chars).collect();
    let clipped = match clipped.rfind(' ') {
        Some(idx) => clipped[..idx].to_string(),
        None => clipped,
    };
    let clipped = clipped.trim_end_matches(|c| c == ',' || c == ';' || c == ':' || c == ' ');
    format!("{clipped}…")
}

/// [`short_desc_with_max`] with [`CATALOG_SUMMARY_MAX_CHARS`].
pub fn short_desc(description: &str) -> String {
    short_desc_with_max(description, CATALOG_SUMMARY_MAX_CHARS)
}

/// Human-facing group heading for a toolset, e.g. `mcp-github` -> `github`.
///
/// PARITY: `_listing_group_label` @ a6d60ed.
pub fn listing_group_label(source_name: &str) -> String {
    let label = if source_name.is_empty() {
        "other"
    } else {
        source_name
    };
    label.strip_prefix("mcp-").unwrap_or(label).to_string()
}

// ── hidden declared sources ──────────────────────────────────────────────

/// Grouped availability scan behind [`hidden_declared_sources`].
///
/// `tool_entries` carries `(toolset, check_available)` where `None` means the
/// tool has no check (always available). `is_declared` mirrors
/// `declaration.lookup(server) is not None`; `unavailable_sentence` mirrors
/// the sentence from `unavailable_details(server)`.
pub fn hidden_declared_sources_with(
    tool_entries: &[(String, Option<bool>)],
    is_declared: &dyn Fn(&str) -> bool,
    unavailable_sentence: &dyn Fn(&str) -> Option<String>,
) -> Vec<HiddenSourceRow> {
    let mut grouped: BTreeMap<String, Vec<Option<bool>>> = BTreeMap::new();
    for (toolset, available) in tool_entries {
        if let Some(server) = toolset.strip_prefix("mcp-") {
            grouped
                .entry(server.to_string())
                .or_default()
                .push(*available);
        }
    }
    let mut rows = Vec::new();
    for (server_name, entries) in &grouped {
        if !is_declared(server_name) {
            continue;
        }
        if entries
            .iter()
            .any(|a| a.is_none() || *a == Some(true))
        {
            continue;
        }
        let Some(sentence) = unavailable_sentence(server_name) else {
            continue;
        };
        rows.push(HiddenSourceRow {
            name: server_name.clone(),
            tool_count: Some(entries.len()),
            unavailable: sentence,
        });
    }
    rows
}

/// Deterministic summaries for declared MCP servers hidden by their check.
///
/// Production wrapper: reads the global registry and applies the
/// fail-open defaults for the unported declaration/liveness crates (see
/// module docs), so it returns an empty vec until those land.
pub fn hidden_declared_sources() -> Vec<HiddenSourceRow> {
    let reg = crate::registry::registry();
    let scope = reg.cache_scope();
    // Snapshot (toolset, availability) without holding the lock while probing.
    let snapshot: Vec<(String, Arc<crate::registry::ToolEntry>)> = {
        // `get_all_tool_names` + `get_entry` keeps this within the public API.
        reg.get_all_tool_names()
            .iter()
            .filter_map(|n| reg.get_entry(n).map(|e| (n.clone(), e)))
            .collect()
    };
    let tool_entries: Vec<(String, Option<bool>)> = snapshot
        .iter()
        .map(|(_, e)| {
            let available = e.check_fn.as_ref().map(|check| {
                reg.check_fn_cache.cached(check, &scope)
            });
            (e.toolset.clone(), available)
        })
        .collect();
    hidden_declared_sources_with(
        &tool_entries,
        &|_| false,
        &|_| None,
    )
}

// ── budgeted listing ─────────────────────────────────────────────────────

fn render_group(
    label: &str,
    tools: &[(String, String)],
    mode: &str,
    tool_search_name: &str,
) -> String {
    let mut sorted = tools.to_vec();
    sorted.sort();
    if mode == "summary" {
        return format!(
            "{label} ({} tools — names not listed; discover via `{tool_search_name}`)",
            sorted.len()
        );
    }
    let lines: Vec<String> = if mode == "full" {
        sorted
            .iter()
            .map(|(name, desc)| {
                if desc.is_empty() {
                    format!("- {name}")
                } else {
                    format!("- {name}: {desc}")
                }
            })
            .collect()
    } else if sorted.len() > 1 {
        vec![sorted
            .iter()
            .map(|(name, _)| name.clone())
            .collect::<Vec<_>>()
            .join(", ")]
    } else {
        vec![format!("- {}", sorted[0].0)]
    };
    if sorted.len() == 1 {
        lines.join("\n")
    } else {
        format!("{} tools ({}):\n{}", label, sorted.len(), lines.join("\n"))
    }
}

fn listing_text_len_chars(text: &str) -> usize {
    text.chars().count()
}

fn assemble_listing(
    header: &str,
    groups: &BTreeMap<String, Vec<(String, String)>>,
    hidden: &[HiddenSourceRow],
    modes: &BTreeMap<String, String>,
    tool_search_name: &str,
    max_tokens: usize,
) -> Option<String> {
    let mut singles = Vec::new();
    for label in groups.keys() {
        let mode = modes.get(label).map(String::as_str).unwrap_or("full");
        if groups[label].len() == 1 && mode != "summary" {
            singles.push(render_group(label, &groups[label], mode, tool_search_name));
        }
    }
    let mut available_blocks: BTreeMap<String, String> = BTreeMap::new();
    for (label, tools) in groups {
        let mode = modes.get(label).map(String::as_str).unwrap_or("full");
        if tools.len() > 1 || mode == "summary" {
            available_blocks.insert(
                label.clone(),
                render_group(label, tools, mode, tool_search_name),
            );
        }
    }
    let mut unavailable_blocks: BTreeMap<String, String> = BTreeMap::new();
    for row in hidden {
        let text = match row.tool_count {
            Some(count) => format!(
                "{} ({count} tools unavailable: {})",
                row.name, row.unavailable
            ),
            None => format!("{} (tools unavailable: {})", row.name, row.unavailable),
        };
        unavailable_blocks.insert(row.name.clone(), text);
    }
    let mut labels: BTreeSet<String> = BTreeSet::new();
    labels.extend(available_blocks.keys().cloned());
    labels.extend(unavailable_blocks.keys().cloned());
    let mut blocks = Vec::new();
    for label in labels {
        if let Some(text) = available_blocks.get(&label) {
            blocks.push(text.clone());
        } else if let Some(text) = unavailable_blocks.get(&label) {
            blocks.push(text.clone());
        }
    }
    let mut parts = vec![header.to_string()];
    parts.extend(singles);
    parts.extend(blocks);
    let text = parts.join("\n");
    if (listing_text_len_chars(&text) as f64 / CHARS_PER_TOKEN).ceil() as usize <= max_tokens {
        Some(text)
    } else {
        None
    }
}

/// Render the deferred-catalog manifest: `- name: short desc` lines grouped
/// per source. Returns `(text, form)`; form is `"full"`, `"names"`, `"mixed"`,
/// `"groups"` or `"none"` (over budget even summarized -> text is `None`).
///
/// PARITY: `build_catalog_listing_with_form` @ a6d60ed (reads the global registry).
pub fn build_catalog_listing_with_form(
    deferrable: &[Value],
    max_tokens: usize,
) -> (Option<String>, String) {
    let hidden = hidden_declared_sources();
    build_catalog_listing_with_form_with(
        deferrable,
        &hidden,
        &|n| registry_toolset(n),
        max_tokens,
    )
}

/// Test seam for [`build_catalog_listing_with_form`].
pub fn build_catalog_listing_with_form_with(
    deferrable: &[Value],
    hidden: &[HiddenSourceRow],
    toolset_of: &dyn Fn(&str) -> Option<String>,
    max_tokens: usize,
) -> (Option<String>, String) {
    let mut groups: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
    for td in deferrable {
        let name = function_name(td);
        if name.is_empty() {
            continue;
        }
        let (_, source_name) = classify_source_with(name, toolset_of);
        let label = listing_group_label(&source_name);
        groups.entry(label).or_default().push((
            name.to_string(),
            short_desc(function_description(td)),
        ));
    }
    if groups.is_empty() && hidden.is_empty() {
        return (None, "none".to_string());
    }
    let header = format!(
        "Deferred tool catalog (call schemas via `{TOOL_DESCRIBE_NAME}`, invoke via `{TOOL_CALL_NAME}`):"
    );
    for mode in ["full", "names"] {
        let modes: BTreeMap<String, String> = groups
            .keys()
            .map(|lbl| (lbl.clone(), mode.to_string()))
            .collect();
        if let Some(text) = assemble_listing(
            &header,
            &groups,
            hidden,
            &modes,
            TOOL_SEARCH_NAME,
            max_tokens,
        ) {
            return (Some(text), mode.to_string());
        }
    }
    // Collapse the LARGEST rendered groups first (deterministic: size then label).
    let mut order: Vec<String> = groups.keys().cloned().collect();
    order.sort_by(|a, b| {
        let la = listing_text_len_chars(&render_group(a, &groups[a], "names", TOOL_SEARCH_NAME));
        let lb = listing_text_len_chars(&render_group(b, &groups[b], "names", TOOL_SEARCH_NAME));
        lb.cmp(&la).then_with(|| a.cmp(b))
    });
    let mut summarized: HashSet<String> = HashSet::new();
    for lbl in order {
        summarized.insert(lbl.clone());
        for rest in ["full", "names"] {
            let modes: BTreeMap<String, String> = groups
                .keys()
                .map(|g| {
                    let mode = if summarized.contains(g) {
                        "summary"
                    } else {
                        rest
                    };
                    (g.clone(), mode.to_string())
                })
                .collect();
            if let Some(text) = assemble_listing(
                &header,
                &groups,
                hidden,
                &modes,
                TOOL_SEARCH_NAME,
                max_tokens,
            ) {
                let form = if summarized.len() == groups.len() {
                    "groups"
                } else {
                    "mixed"
                };
                return (Some(text), form.to_string());
            }
        }
    }
    (None, "none".to_string())
}

