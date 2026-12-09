//! Parity tests for `tools/skills_hub_search.py` @ a6d60ed, mirroring
//! upstream `tests/tools/test_skills_hub.py` (dedup, provider filter,
//! fallback, timeout, index fetch) and the router-order check.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use serde_json::json;

use hermes_tools::skills_hub_search::{
    INDEX_MISS_FALLBACK_BUDGET, ROUTER_ORDER, dedupe_by_trust, filter_results_by_provider,
    hermes_index_cache_file, index_miss_fallback_sources, load_hermes_index_with,
    load_stale_index_cache, parallel_search_sources,
    parallel_search_sources_with_fallback_budget, provider_filter_of, read_json_if_fresh,
    router_order, search_one_source, select_active_sources, unified_search, trust_rank,
    IndexFetchError, SkillMeta, SkillSource, HERMES_INDEX_TTL_SECS,
};

struct FakeSource {
    sid: &'static str,
    sleep: Duration,
    results: Vec<SkillMeta>,
    calls: Arc<AtomicUsize>,
    available: bool,
    provider_aware: bool,
    panic_search: bool,
}

impl FakeSource {
    fn named(sid: &'static str) -> Self {
        Self {
            sid,
            sleep: Duration::ZERO,
            results: Vec::new(),
            calls: Arc::new(AtomicUsize::new(0)),
            available: false,
            provider_aware: false,
            panic_search: false,
        }
    }

    fn with_results(mut self, results: Vec<SkillMeta>) -> Self {
        self.results = results;
        self
    }

    fn arc(self) -> Arc<dyn SkillSource> {
        Arc::new(self)
    }
}

impl SkillSource for FakeSource {
    fn source_id(&self) -> &str {
        self.sid
    }

    fn search(&self, _query: &str, limit: usize) -> Vec<SkillMeta> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        if self.panic_search {
            panic!("boom");
        }
        if !self.sleep.is_zero() {
            std::thread::sleep(self.sleep);
        }
        self.results.iter().take(limit).cloned().collect()
    }

    fn is_available(&self) -> bool {
        self.available
    }

    fn supports_provider_filter(&self) -> bool {
        self.provider_aware
    }

    fn search_with_provider(
        &self,
        query: &str,
        limit: usize,
        provider: &str,
    ) -> Vec<SkillMeta> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        if !self.sleep.is_zero() {
            std::thread::sleep(self.sleep);
        }
        filter_results_by_provider(self.search_no_count(query, limit), provider)
    }
}

impl FakeSource {
    fn search_no_count(&self, _query: &str, limit: usize) -> Vec<SkillMeta> {
        self.results.iter().take(limit).cloned().collect()
    }
}

fn meta(source: &str, identifier: &str, trust: &str) -> SkillMeta {
    SkillMeta::new("skill", "x", source, identifier, trust)
}

fn meta_provider(identifier: &str, provider: &str) -> SkillMeta {
    let mut item = SkillMeta::new("s", "gpu", "github", identifier, "trusted");
    item.extra
        .insert("provider".to_string(), json!(provider));
    item
}

fn sources_of(ids: &[&'static str]) -> Vec<Arc<dyn SkillSource>> {
    ids.iter()
        .map(|sid| FakeSource::named(sid).arc())
        .collect()
}

// ── trust rank / dedupe ──────────────────────────────────────────────

#[test]
fn trust_rank_matches_upstream_table() {
    assert_eq!(trust_rank("builtin"), 2);
    assert_eq!(trust_rank("trusted"), 1);
    assert_eq!(trust_rank("community"), 0);
    assert_eq!(trust_rank("unknown"), 0);
}

#[test]
fn dedupe_keeps_first_seen_on_equal_trust() {
    let first = SkillMeta::new("skill", "from A", "a", "shared/skill", "community");
    let second = SkillMeta::new("skill", "from B", "b", "shared/skill", "community");
    let out = dedupe_by_trust(vec![first, second]);
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].description, "from A");
}

#[test]
fn dedupe_prefers_builtin_over_trusted() {
    let builtin = SkillMeta::new("skill", "builtin", "a", "shared/skill", "builtin");
    let trusted = SkillMeta::new("skill", "trusted", "b", "shared/skill", "trusted");
    let out = dedupe_by_trust(vec![trusted, builtin]);
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].trust_level, "builtin");
}

#[test]
fn unified_search_source_error_still_returns_other_hits() {
    let failing: Arc<dyn SkillSource> = Arc::new(FakeSource {
        panic_search: true,
        ..FakeSource::named("fail")
    });
    let ok: Arc<dyn SkillSource> = FakeSource::named("ok")
        .with_results(vec![meta("ok", "x", "community")])
        .arc();
    let out = unified_search("query", &[failing, ok], "all", 10);
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].source, "ok");
}

#[test]
fn unified_search_trust_rank_survives_limit_cut() {
    // High-volume community source finishes first; the builtin must still
    // win the truncated merge (stable trust sort before the cut).
    let mut community = Vec::new();
    for index in 0..10 {
        community.push(meta("clawhub", &format!("clawhub/{index}"), "community"));
    }
    let builtin = meta("official", "shared", "builtin");
    let community_src: Arc<dyn SkillSource> =
        FakeSource::named("clawhub").with_results(community).arc();
    let builtin_src: Arc<dyn SkillSource> =
        FakeSource::named("official").with_results(vec![builtin]).arc();
    let out = unified_search("s", &[community_src, builtin_src], "all", 1);
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].trust_level, "builtin");
}

// ── provider filter ──────────────────────────────────────────────────

#[test]
fn provider_filter_of_normalizes_known_values() {
    assert_eq!(provider_filter_of("nvidia"), "nvidia");
    assert_eq!(provider_filter_of(" NVIDIA "), "nvidia");
    assert_eq!(provider_filter_of("OpenAI"), "openai");
    assert_eq!(provider_filter_of("github"), "");
    assert_eq!(provider_filter_of("all"), "");
    assert_eq!(provider_filter_of(""), "");
}

#[test]
fn filter_results_by_provider_narrows_exactly() {
    let nv = meta_provider("NVIDIA/skills/a", "NVIDIA");
    let oai = meta_provider("openai/skills/b", "OpenAI");
    let official = SkillMeta::new("c", "", "official", "official/c", "builtin");
    let out = filter_results_by_provider(vec![nv.clone(), oai.clone(), official], "nvidia");
    assert_eq!(
        out.iter().map(|item| item.identifier.clone()).collect::<Vec<_>>(),
        vec!["NVIDIA/skills/a"]
    );
}

#[test]
fn unified_search_provider_filter_selects_like_all() {
    // A provider filter is not a source id: the hermes-index source is still
    // queried, then narrowed to the provider's rows.
    struct IndexSource {
        rows: Vec<SkillMeta>,
    }
    impl SkillSource for IndexSource {
        fn source_id(&self) -> &str {
            "hermes-index"
        }
        fn search(&self, _query: &str, limit: usize) -> Vec<SkillMeta> {
            self.rows.iter().take(limit).cloned().collect()
        }
        fn is_available(&self) -> bool {
            true
        }
        fn supports_provider_filter(&self) -> bool {
            true
        }
    }
    let nv = meta_provider("NVIDIA/skills/cuda", "NVIDIA");
    let other = SkillMeta::new("cuda-clone", "gpu", "clawhub", "clawhub/cuda-clone", "community");
    let src: Arc<dyn SkillSource> = Arc::new(IndexSource {
        rows: vec![nv.clone(), other],
    });
    let out = unified_search("cuda", &[src], "nvidia", 25);
    assert_eq!(
        out.iter().map(|item| item.identifier.clone()).collect::<Vec<_>>(),
        vec!["NVIDIA/skills/cuda"]
    );
}

// ── router order ─────────────────────────────────────────────────────

#[test]
fn router_order_lists_all_nine_sources_with_url_before_github() {
    let order = router_order();
    assert_eq!(
        order,
        vec![
            "official",
            "hermes-index",
            "skills-sh",
            "well-known",
            "url",
            "github",
            "clawhub",
            "lobehub",
            "browse-sh",
        ]
    );
    assert_eq!(ROUTER_ORDER.len(), 9);
    let url = order.iter().position(|id| *id == "url").unwrap();
    let github = order.iter().position(|id| *id == "github").unwrap();
    assert!(url < github);
}

// ── source selection ─────────────────────────────────────────────────

#[test]
fn select_active_sources_index_available_skips_api_sources() {
    let index: Arc<dyn SkillSource> = Arc::new(FakeSource {
        available: true,
        ..FakeSource::named("hermes-index")
    });
    let sources: Vec<Arc<dyn SkillSource>> = vec![
        index,
        FakeSource::named("official").arc(),
        FakeSource::named("github").arc(),
        FakeSource::named("skills-sh").arc(),
        FakeSource::named("url").arc(),
    ];
    let active = select_active_sources(&sources, "all");
    let ids: Vec<&str> = active.iter().map(|&idx| sources[idx].source_id()).collect();
    assert!(ids.contains(&"hermes-index"));
    assert!(ids.contains(&"official"));
    assert!(ids.contains(&"url"));
    assert!(!ids.contains(&"github"));
    assert!(!ids.contains(&"skills-sh"));
}

#[test]
fn select_active_sources_explicit_filter_keeps_official() {
    let sources = sources_of(&["official", "github", "clawhub", "url"]);
    let active = select_active_sources(&sources, "github");
    let ids: Vec<&str> = active.iter().map(|&idx| sources[idx].source_id()).collect();
    assert_eq!(ids, vec!["official", "github"]);
}

#[test]
fn select_active_sources_provider_filter_selects_like_all() {
    let mut index = FakeSource::named("hermes-index");
    index.available = true;
    let index: Arc<dyn SkillSource> = Arc::new(index);
    let sources: Vec<Arc<dyn SkillSource>> = vec![
        index,
        FakeSource::named("github").arc(),
        FakeSource::named("official").arc(),
    ];
    let active = select_active_sources(&sources, "nvidia");
    let ids: Vec<&str> = active.iter().map(|&idx| sources[idx].source_id()).collect();
    assert!(ids.contains(&"hermes-index"));
    assert!(ids.contains(&"official"));
    assert!(!ids.contains(&"github"));
}

// ── index-miss fallback ──────────────────────────────────────────────

fn fallback_sources(index_results: Vec<SkillMeta>) -> Vec<Arc<dyn SkillSource>> {
    let mut index = FakeSource::named("hermes-index").with_results(index_results);
    index.available = true;
    let index: Arc<dyn SkillSource> = Arc::new(index);
    vec![
        index,
        FakeSource::named("skills-sh")
            .with_results(vec![meta("skills-sh", "skills-sh/humanizar", "community")])
            .arc(),
        FakeSource::named("github")
            .with_results(vec![meta("github", "github/humanizar", "community")])
            .arc(),
    ]
}

#[test]
fn index_miss_consults_displaced_registries_but_not_github() {
    let sources = fallback_sources(Vec::new());
    let (results, counts, timed_out) = parallel_search_sources(
        &sources,
        "humanizar",
        None,
        "all",
        Duration::from_secs(5),
        None,
    );
    assert_eq!(
        results.iter().map(|item| item.identifier.clone()).collect::<Vec<_>>(),
        vec!["skills-sh/humanizar"]
    );
    assert_eq!(counts.get("hermes-index"), Some(&0));
    assert_eq!(counts.get("skills-sh"), Some(&1));
    assert!(timed_out.is_empty());
}

#[test]
fn index_hit_leaves_registries_untouched() {
    let skills_calls = Arc::new(AtomicUsize::new(0));
    let github_calls = Arc::new(AtomicUsize::new(0));
    let mut index = FakeSource::named("hermes-index").with_results(vec![meta(
        "hermes-index",
        "hermes-index/humanizar",
        "community",
    )]);
    index.available = true;
    let index: Arc<dyn SkillSource> = Arc::new(index);
    let skills_src: Arc<dyn SkillSource> = Arc::new(FakeSource {
        calls: Arc::clone(&skills_calls),
        ..FakeSource::named("skills-sh").with_results(vec![meta(
            "skills-sh",
            "skills-sh/humanizar",
            "community",
        )])
    });
    let github_src: Arc<dyn SkillSource> = Arc::new(FakeSource {
        calls: Arc::clone(&github_calls),
        ..FakeSource::named("github").with_results(vec![meta(
            "github",
            "github/humanizar",
            "community",
        )])
    });
    let sources: Vec<Arc<dyn SkillSource>> = vec![index, skills_src, github_src];
    let (results, _, _) = parallel_search_sources(
        &sources,
        "humanizar",
        None,
        "all",
        Duration::from_secs(5),
        None,
    );
    assert_eq!(
        results.iter().map(|item| item.identifier.clone()).collect::<Vec<_>>(),
        vec!["hermes-index/humanizar"]
    );
    assert_eq!(skills_calls.load(Ordering::SeqCst), 0);
    assert_eq!(github_calls.load(Ordering::SeqCst), 0);
}

#[test]
fn browse_with_empty_query_does_not_fan_out() {
    let skills_calls = Arc::new(AtomicUsize::new(0));
    let mut index = FakeSource::named("hermes-index");
    index.available = true;
    let index: Arc<dyn SkillSource> = Arc::new(index);
    let skills_src: Arc<dyn SkillSource> = Arc::new(FakeSource {
        calls: Arc::clone(&skills_calls),
        ..FakeSource::named("skills-sh")
    });
    let sources: Vec<Arc<dyn SkillSource>> = vec![index, skills_src];
    let (results, counts, _) = parallel_search_sources(
        &sources,
        "",
        None,
        "all",
        Duration::from_secs(5),
        None,
    );
    assert!(results.is_empty());
    // Only the index answered the browse; displaced registries stay quiet.
    assert_eq!(counts.get("skills-sh"), None);
    assert_eq!(skills_calls.load(Ordering::SeqCst), 0);
}

#[test]
fn provider_filter_miss_skips_registries_without_provider_data() {
    let mut index = FakeSource::named("hermes-index");
    index.available = true;
    let index: Arc<dyn SkillSource> = Arc::new(index);
    let sources: Vec<Arc<dyn SkillSource>> = vec![
        index,
        FakeSource::named("skills-sh").arc(),
        FakeSource::named("clawhub").arc(),
        FakeSource::named("github").arc(),
    ];
    let started = Instant::now();
    let (results, counts, timed_out) = parallel_search_sources(
        &sources,
        "foo",
        None,
        "nvidia",
        Duration::from_secs(5),
        None,
    );
    assert!(started.elapsed() < Duration::from_secs(2));
    assert!(results.is_empty());
    assert!(timed_out.is_empty());
    assert_eq!(counts.get("hermes-index"), Some(&0));
    assert_eq!(counts.get("skills-sh"), None);
}

#[test]
fn fallback_pass_has_its_own_short_budget() {
    let mut index = FakeSource::named("hermes-index");
    index.available = true;
    let index: Arc<dyn SkillSource> = Arc::new(index);
    let sources: Vec<Arc<dyn SkillSource>> = vec![
        index,
        FakeSource::named("skills-sh")
            .with_results(vec![meta("skills-sh", "skills-sh/humanizar", "community")])
            .arc(),
        FakeSource {
            sleep: Duration::from_secs(5),
            ..FakeSource::named("clawhub")
        }
        .arc(),
    ];
    let started = Instant::now();
    let (results, counts, timed_out) =
        parallel_search_sources_with_fallback_budget(
            &sources,
            "humanizar",
            None,
            "all",
            Duration::from_secs(30),
            Duration::from_millis(300),
            None,
        );
    assert!(started.elapsed() < Duration::from_secs(3));
    assert!(
        results.iter().any(|item| item.identifier == "skills-sh/humanizar")
    );
    assert_eq!(counts.get("hermes-index"), Some(&0));
    assert!(timed_out.contains(&"clawhub".to_string()));
}

#[test]
fn index_miss_helper_empty_for_browse_and_hits() {
    let sources = fallback_sources(Vec::new());
    let active = select_active_sources(&sources, "all");
    // Browse: empty query never falls back.
    assert!(
        index_miss_fallback_sources(&sources, &active, "", &HashMap::from([("hermes-index".to_string(), 0)]), "")
            .is_empty()
    );
    // Index hit: no fallback.
    assert!(
        index_miss_fallback_sources(&sources, &active, "q", &HashMap::from([("hermes-index".to_string(), 1)]), "")
            .is_empty()
    );
    // Provider filter: no fallback.
    assert!(
        index_miss_fallback_sources(
            &sources,
            &active,
            "q",
            &HashMap::from([("hermes-index".to_string(), 0)]),
            "nvidia",
        )
        .is_empty()
    );
    // Genuine miss: displaced registries except github.
    let fallback = index_miss_fallback_sources(
        &sources,
        &active,
        "q",
        &HashMap::from([("hermes-index".to_string(), 0)]),
        "",
    );
    let ids: Vec<&str> = fallback.iter().map(|&idx| sources[idx].source_id()).collect();
    assert!(ids.contains(&"skills-sh"));
    assert!(!ids.contains(&"github"));
}

// ── parallel timeout ─────────────────────────────────────────────────

#[test]
fn slow_source_does_not_block_caller() {
    let fast: Arc<dyn SkillSource> = FakeSource::named("fast")
        .with_results(vec![meta("fast", "fast/x", "community")])
        .arc();
    let slow: Arc<dyn SkillSource> = FakeSource {
        sleep: Duration::from_millis(400),
        ..FakeSource::named("slow")
    }
    .arc();
    let started = Instant::now();
    let (results, counts, timed_out) = parallel_search_sources(
        &[fast, slow],
        "q",
        None,
        "all",
        Duration::from_millis(80),
        None,
    );
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "timeout not honoured"
    );
    assert!(timed_out.contains(&"slow".to_string()));
    assert!(!timed_out.contains(&"fast".to_string()));
    assert_eq!(counts.get("fast"), Some(&1));
    assert!(results.iter().any(|item| item.source == "fast"));
}

#[test]
fn search_one_source_catches_panics_and_prefilters() {
    struct Panic;
    impl SkillSource for Panic {
        fn source_id(&self) -> &str {
            "fail"
        }
        fn search(&self, _query: &str, _limit: usize) -> Vec<SkillMeta> {
            panic!("boom")
        }
    }
    let (sid, results) = search_one_source(&Panic, "q", 10, "");
    assert_eq!(sid, "fail");
    assert!(results.is_empty());

    // Provider-aware sources narrow before the top-N cut.
    struct Mixed {
        rows: Vec<SkillMeta>,
    }
    impl SkillSource for Mixed {
        fn source_id(&self) -> &str {
            "github"
        }
        fn search(&self, _query: &str, limit: usize) -> Vec<SkillMeta> {
            self.rows.iter().take(limit).cloned().collect()
        }
        fn supports_provider_filter(&self) -> bool {
            true
        }
        fn search_with_provider(
            &self,
            _query: &str,
            limit: usize,
            provider: &str,
        ) -> Vec<SkillMeta> {
            filter_results_by_provider(self.rows.clone(), provider)
                .into_iter()
                .take(limit)
                .collect()
        }
    }
    let mut others = Vec::new();
    for index in 0..60 {
        others.push(meta_provider(&format!("openai/skills/gpu-other-{index}"), "OpenAI"));
    }
    let mut rows = others;
    rows.push(meta_provider("NVIDIA/skills/gpu-target", "NVIDIA"));
    let mixed = Mixed { rows };
    let (_, results) = search_one_source(&mixed, "gpu", 2, "nvidia");
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].identifier, "NVIDIA/skills/gpu-target");
}

// ── hermes index fetch ───────────────────────────────────────────────

fn cache_in(dir: &std::path::Path) -> std::path::PathBuf {
    hermes_index_cache_file(dir)
}

#[test]
fn fresh_cache_short_circuits_without_fetch() {
    let dir = tempfile::tempdir().unwrap();
    let cache = cache_in(dir.path());
    std::fs::write(&cache, r#"{"skills": [{"name": "x"}]}"#).unwrap();
    let calls = AtomicUsize::new(0);
    let out = load_hermes_index_with(&cache, &|_, _| {
        calls.fetch_add(1, Ordering::SeqCst);
        Ok(json!({"skills": []}))
    });
    assert_eq!(out, Some(json!({"skills": [{"name": "x"}]})));
    assert_eq!(calls.load(Ordering::SeqCst), 0);
}

#[test]
fn fetch_does_not_request_brotli_and_writes_cache() {
    use std::cell::RefCell;
    let dir = tempfile::tempdir().unwrap();
    let cache = cache_in(dir.path());
    let seen = RefCell::new(Vec::<String>::new());
    let out = load_hermes_index_with(&cache, &|_, encoding| {
        seen.borrow_mut().push(encoding.to_string());
        Ok(json!({"skills": [{"name": "x"}]}))
    });
    assert_eq!(out, Some(json!({"skills": [{"name": "x"}]})));
    let seen = seen.borrow();
    assert_eq!(*seen, vec!["gzip, deflate".to_string()]);
    for encoding in &seen {
        let tokens: Vec<String> = encoding
            .split(',')
            .map(|part| part.trim().to_string())
            .collect();
        assert!(!tokens.contains(&"br".to_string()));
    }
    // Valid payload is written back.
    let stored: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&cache).unwrap()).unwrap();
    assert_eq!(stored, json!({"skills": [{"name": "x"}]}));
}

#[test]
fn non_200_serves_stale_cache() {
    let dir = tempfile::tempdir().unwrap();
    let cache = cache_in(dir.path());
    std::fs::write(&cache, r#"{"skills": [{"name": "stale"}]}"#).unwrap();
    // Force expiry.
    backdate_cache(&cache);
    let out = load_hermes_index_with(&cache, &|_, _| Err(IndexFetchError::Status(500)));
    assert_eq!(out, Some(json!({"skills": [{"name": "stale"}]})));
}

#[test]
fn persistent_decoding_error_falls_back_to_stale_cache() {
    let dir = tempfile::tempdir().unwrap();
    let cache = cache_in(dir.path());
    std::fs::write(&cache, r#"{"skills": [{"name": "stale"}]}"#).unwrap();
    backdate_cache(&cache);
    let out = load_hermes_index_with(&cache, &|_, _| {
        Err(IndexFetchError::Decode("brotli boom".to_string()))
    });
    assert_eq!(out, Some(json!({"skills": [{"name": "stale"}]})));
}

#[test]
fn transport_error_and_bad_shape_serve_stale_cache() {
    let dir = tempfile::tempdir().unwrap();
    let cache = cache_in(dir.path());
    std::fs::write(&cache, r#"{"skills": [{"name": "stale"}]}"#).unwrap();
    backdate_cache(&cache);
    let stale = json!({"skills": [{"name": "stale"}]});
    let out = load_hermes_index_with(&cache, &|_, _| {
        Err(IndexFetchError::Transport("down".to_string()))
    });
    assert_eq!(out, Some(stale.clone()));
    // Valid JSON without "skills" is not a usable index.
    let out = load_hermes_index_with(&cache, &|_, _| Ok(json!({"other": 1})));
    assert_eq!(out, Some(stale));
}

#[test]
fn stale_cache_missing_returns_none() {
    let dir = tempfile::tempdir().unwrap();
    let cache = cache_in(dir.path());
    assert_eq!(load_stale_index_cache(&cache), None);
    let out = load_hermes_index_with(&cache, &|_, _| {
        Err(IndexFetchError::Transport("down".to_string()))
    });
    assert_eq!(out, None);
}

#[test]
fn read_json_if_fresh_respects_ttl() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("entry.json");
    std::fs::write(&path, r#"{"a": 1}"#).unwrap();
    assert_eq!(read_json_if_fresh(&path, 60.0), Some(json!({"a": 1})));
    backdate_cache(&path);
    assert_eq!(read_json_if_fresh(&path, 60.0), None);
    // Infinite TTL disables expiry.
    assert_eq!(
        read_json_if_fresh(&path, f64::INFINITY),
        Some(json!({"a": 1}))
    );
}

fn backdate_cache(path: &std::path::Path) {
    let old =
        std::time::SystemTime::now() - Duration::from_secs(HERMES_INDEX_TTL_SECS + 100);
    let file = std::fs::OpenOptions::new().write(true).open(path).unwrap();
    file.set_modified(old).unwrap();
}

#[test]
fn index_miss_fallback_budget_constant_matches_upstream() {
    assert_eq!(INDEX_MISS_FALLBACK_BUDGET, Duration::from_millis(8_000));
}
