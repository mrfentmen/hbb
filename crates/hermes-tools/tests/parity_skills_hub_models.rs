//! Parity tests for `tools/skills_hub_models.py` @ a6d60ed.
//! Upstream coverage: `tests/tools/test_skills_hub.py` (`TestParseFrontmatter`,
//! `TestUrlSource` support-path cases) plus the models seams exercised by the
//! github/skillsh/lobehub adapters.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};

use serde_json::{Map, Value};

use hermes_tools::skills_hub_models::{
    HubBackend, HubHttpResponse, SkillBundle, SkillMeta, SkillSource, _cache_metas,
    _cached_metas, _dedupe_by_trust, _first_matching, _get_json, _get_text, _guarded_fetch_bytes,
    _guarded_fetch_text, _hermes_tags, _matches_query, _memo_json, _normalize_bundle_path,
    _normalize_lock_install_path, _parse_frontmatter, _query_is_concrete,
    _referenced_support_paths, _skill_meta_to_dict, _validate_bundle_rel_path,
    _validate_install_parent_path, _validate_skill_name, source_url_for_bundle, trust_rank,
};

struct FakeHub {
    cache: RefCell<HashMap<String, Value>>,
    http: HashMap<String, HubHttpResponse>,
    guarded: HashMap<String, HubHttpResponse>,
}

impl FakeHub {
    fn new() -> Self {
        Self {
            cache: RefCell::new(HashMap::new()),
            http: HashMap::new(),
            guarded: HashMap::new(),
        }
    }
}

impl HubBackend for FakeHub {
    fn read_index_cache(&self, key: &str) -> Option<Value> {
        self.cache.borrow().get(key).cloned()
    }
    fn write_index_cache(&self, key: &str, value: &Value) {
        self.cache.borrow_mut().insert(key.to_string(), value.clone());
    }
    fn skills_hub_http_get(&self, url: &str, _timeout_secs: u64) -> Option<HubHttpResponse> {
        self.http.get(url).cloned()
    }
    fn guarded_http_get(&self, url: &str, _timeout_secs: u64) -> Option<HubHttpResponse> {
        self.guarded.get(url).cloned()
    }
}

fn meta(id: &str, trust: &str) -> SkillMeta {
    SkillMeta::new("skill", "d", "github", id, trust)
}

// --- _parse_frontmatter (upstream TestParseFrontmatter) ---

#[test]
fn parse_frontmatter_valid_including_nested_yaml() {
    let fm = _parse_frontmatter("---\nname: test-skill\ndescription: A test.\n---\n\n# Body\n");
    assert_eq!(fm.get("name").and_then(|v| v.as_str()), Some("test-skill"));
    assert_eq!(
        fm.get("description").and_then(|v| v.as_str()),
        Some("A test.")
    );

    let nested = _parse_frontmatter("---\nname: test\nmetadata:\n  hermes:\n    tags: [a, b]\n---\n\nBody.\n");
    assert_eq!(
        nested
            .get("metadata")
            .and_then(|m| m.get("hermes"))
            .and_then(|h| h.get("tags")),
        Some(&Value::Array(vec![
            Value::String("a".to_string()),
            Value::String("b".to_string())
        ]));
}

#[test]
fn parse_frontmatter_degenerate_returns_empty_object() {
    for content in [
        "# Just a heading\nSome body text.\n",
        "---\nname: test\nno closing here\n",
        "",
        "---\n: : : invalid{{\n---\n\nBody.\n",
        "---\n- just a list\n- of items\n---\n\nBody.\n",
    ] {
        assert_eq!(_parse_frontmatter(content), Value::Object(Map::new()), "{content:?}");
    }
}

#[test]
fn parse_frontmatter_tolerates_bom_and_block_sequence_tags() {
    let fm = _parse_frontmatter("\u{FEFF}---\nname: x\ntags:\n  - a\n  - b\n---\nbody\n");
    assert_eq!(
        fm.get("tags"),
        Some(&Value::Array(vec![
            Value::String("a".to_string()),
            Value::String("b".to_string())
        ]));
    }
}

#[test]
fn hermes_tags_returns_tags_or_empty_array() {
    let fm = _parse_frontmatter("---\nname: t\nmetadata:\n  hermes:\n    tags: [a, b]\n---\n");
    assert_eq!(
        _hermes_tags(&fm),
        Value::Array(vec![
            Value::String("a".to_string()),
            Value::String("b".to_string())
        ])
    );
    assert_eq!(
        _hermes_tags(&_parse_frontmatter("---\nname: t\n---\n")),
        Value::Array(Vec::new())
    );
}

// --- source_url_for_bundle ---

#[test]
fn source_url_prefers_explicit_metadata_and_github_shape() {
    let mut b = SkillBundle::new("s", "github", "owner/repo/path/to/skill", "community");
    b.metadata
        .insert("source_url".to_string(), Value::String("https://example.com/x".to_string()));
    assert_eq!(source_url_for_bundle(&b), "https://example.com/x");

    let mut b2 = SkillBundle::new("s", "github", "owner/repo/path/to/skill", "community");
    b2.metadata
        .insert("url".to_string(), Value::String("https://example.com/y".to_string()));
    assert_eq!(source_url_for_bundle(&b2), "https://example.com/y");

    let b3 = SkillBundle::new("s", "github", "owner/repo", "community");
    assert_eq!(source_url_for_bundle(&b3), "https://github.com/owner/repo");

    let b4 = SkillBundle::new("s", "github", "owner/repo/skills/my-skill", "community");
    assert_eq!(
        source_url_for_bundle(&b4),
        "https://github.com/owner/repo/tree/main/skills/my-skill"
    );

    let b5 = SkillBundle::new("s", "other", "some-id", "community");
    assert_eq!(source_url_for_bundle(&b5), "some-id");
}

// --- path validation ---

#[test]
fn validate_skill_name_accepts_single_segment_only() {
    assert_eq!(_validate_skill_name("my-skill").unwrap(), "my-skill");
    for bad in ["", "a/b", "../evil", "a:b", "/abs", ".", ".."] {
        assert!(_validate_skill_name(bad).is_err(), "{bad:?}");
    }
}

#[test]
fn validate_bundle_paths_allow_nested_but_reject_escapes() {
    assert_eq!(
        _validate_bundle_rel_path("references/guide.md").unwrap(),
        "references/guide.md"
    );
    assert_eq!(
        _validate_install_parent_path("mlops/training").unwrap(),
        "mlops/training"
    );
    for bad in ["", "/abs/x.md", "a/../../b", "C:foo", "references/../evil.md"] {
        assert!(_validate_bundle_rel_path(bad).is_err(), "{bad:?}");
    }
    // Backslashes normalize to separators; colons never pass.
    assert_eq!(_normalize_bundle_path("a\\b", "bundle file path", true).unwrap(), "a/b");
    assert!(_normalize_bundle_path("a:b", "bundle file path", true).is_err());
}

#[test]
fn normalize_lock_install_path_must_end_with_skill_name() {
    assert_eq!(
        _normalize_lock_install_path("mlops/training/my-skill", "my-skill").unwrap(),
        "mlops/training/my-skill"
    );
    assert!(_normalize_lock_install_path("mlops/training/other", "my-skill").is_err());
    assert!(_normalize_lock_install_path("", "my-skill").is_err());
    assert!(_normalize_lock_install_path("my-skill", "../evil").is_err());
}

// --- query helpers ---

#[test]
fn matches_query_is_case_insensitive_and_empty_matches_all() {
    assert!(_matches_query("", ["anything".to_string()]));
    assert!(_matches_query("react", ["Vercel React best practices".to_string()]));
    assert!(!_matches_query("vue", ["react guide".to_string()]));
    // List fields are space-joined by the caller, like upstream.
    let tags = ["a".to_string(), "b".to_string()].join(" ");
    assert!(_matches_query("b", [tags]));
}

#[test]
fn trust_rank_and_dedupe_keep_higher_trust_first_wins_ties() {
    assert_eq!(trust_rank("builtin"), 2);
    assert_eq!(trust_rank("trusted"), 1);
    assert_eq!(trust_rank("community"), 0);
    assert_eq!(trust_rank("unknown"), 0);

    let a = meta("x", "community");
    let mut b = meta("x", "trusted");
    b.description = "new".to_string();
    assert_eq!(_dedupe_by_trust(vec![a.clone(), b.clone()])[0].trust_level, "trusted");
    assert_eq!(_dedupe_by_trust(vec![b.clone(), a.clone()])[0].description, "new");
}

#[test]
fn first_matching_searches_in_order_until_limit() {
    let items = vec!["react guide".to_string(), "vue guide".to_string(), "react native".to_string()];
    let out = _first_matching(
        "react",
        &items,
        |s| vec![s.clone()],
        |s| {
            Some(SkillMeta::new(
                s,
                "d",
                "github",
                &format!("id-{s}"),
                "community",
            ))
        },
        1,
    );
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].name, "react guide");
}

// --- _query_is_concrete ---

#[test]
fn query_is_concrete_accepts_key_value_and_rfc_tokens() {
    for q in [
        "raw=1",
        "plain&download=1",
        "view&inline&theme=dark",
        "download",
        ".well-known=1",
        "a%20b",
    ] {
        assert!(_query_is_concrete(q), "{q:?}");
    }
    for q in ["", "x.md", "?.md", "*.md", "file?[ab]", "?"] {
        assert!(!_query_is_concrete(q), "{q:?}");
    }
}

// --- _referenced_support_paths (upstream TestUrlSource cases) ---

#[test]
fn support_path_extraction_ignores_glob_shaped_prose() {
    for glob in [
        "references/*.md",
        "references/file?",
        "references/file?.md",
        "references/file%3F.md",
        "references/[ab].md",
    ] {
        let md = format!("See [the web reference](references/web.md) for details.\nComplex cases are documented under `{glob}`.\n");
        assert_eq!(
            _referenced_support_paths(&md),
            Some(BTreeSet::from(["references/web.md".to_string()])),
            "{glob:?}"
        );
    }
}

#[test]
fn support_path_extraction_preserves_concrete_url_suffixes() {
    for (reference, expected) in [
        ("templates/report.md?raw=1", "templates/report.md"),
        ("references/LICENSE?download", "references/LICENSE"),
        ("references/guide.md?view", "references/guide.md"),
        ("references/guide.md#usage", "references/guide.md"),
        ("references/my%20guide.md", "references/my guide.md"),
        ("references/foo%23bar.md", "references/foo#bar.md"),
    ] {
        assert_eq!(
            _referenced_support_paths(&format!("Use `{reference}`.")),
            Some(BTreeSet::from([expected.to_string()])),
            "{reference:?}"
        );
    }
}

#[test]
fn referenced_support_paths_fail_closed_on_traversal() {
    assert_eq!(
        _referenced_support_paths("see `references/../evil.md`"),
        None
    );
    assert_eq!(
        _referenced_support_paths("see [x](references/ok.md) and [y](./helper.md)"),
        Some(BTreeSet::from([
            "references/ok.md".to_string(),
            "helper.md".to_string()
        ]))
    );
}

#[test]
fn samedir_outside_links_are_skipped_and_collisions_dropped() {
    // `../../` link is prose: left dangling, bundle still resolves.
    let md = "see [doc](../../tools/REGISTRY.md) and [a](./helper.md)";
    assert_eq!(
        _referenced_support_paths(md),
        Some(BTreeSet::from(["helper.md".to_string()]))
    );
    // Case-folded collision drops the pair.
    let md2 = "see [a](./A.md) and [b](./a.md)";
    assert_eq!(_referenced_support_paths(md2), Some(BTreeSet::new()));
}

// --- hub seams ---

#[test]
fn cached_metas_roundtrip_and_memo_json_writeback() {
    let hub = FakeHub::new();
    assert_eq!(_cached_metas(&hub, "k"), None);
    _cache_metas(&hub, "k", &[meta("a", "community")]);
    assert_eq!(_cached_metas(&hub, "k").unwrap().len(), 1);

    let v = _memo_json(&hub, "m", || Some(Value::String("hi".to_string()))).unwrap();
    assert_eq!(v, Value::String("hi".to_string()));
    // Cached value wins without recomputing.
    let v2 = _memo_json(&hub, "m", || -> Option<Value> {
        panic!("must not recompute on cache hit")
    })
    .unwrap();
    assert_eq!(v2, v);
}

#[test]
fn get_json_and_text_require_200_and_valid_json() {
    let mut hub = FakeHub::new();
    hub.http.insert(
        "https://x/j".to_string(),
        HubHttpResponse::ok_text(r#"{"a":1}"#),
    );
    hub.http.insert("https://x/404".to_string(), HubHttpResponse::status(404));
    hub.http.insert(
        "https://x/bad".to_string(),
        HubHttpResponse::ok_text("not json"),
    );
    assert_eq!(_get_json(&hub, "https://x/j", 20).unwrap()["a"], Value::from(1));
    assert_eq!(_get_json(&hub, "https://x/404", 20), None);
    assert_eq!(_get_json(&hub, "https://x/bad", 20), None);
    assert_eq!(_get_json(&hub, "https://x/missing", 20), None);
    assert_eq!(
        _get_text(&hub, "https://x/j", 20).unwrap(),
        r#"{"a":1}"#.to_string()
    );
    assert_eq!(_get_text(&hub, "https://x/404", 20), None);
}

#[test]
fn guarded_fetch_helpers_require_200() {
    let mut hub = FakeHub::new();
    hub.guarded.insert(
        "https://x/a".to_string(),
        HubHttpResponse::ok_bytes(b"body"),
    );
    hub.guarded.insert("https://x/b".to_string(), HubHttpResponse::status(500));
    assert_eq!(_guarded_fetch_text(&hub, "https://x/a").unwrap(), "body");
    assert_eq!(_guarded_fetch_bytes(&hub, "https://x/a").unwrap(), b"body");
    assert_eq!(_guarded_fetch_text(&hub, "https://x/b"), None);
    assert_eq!(_guarded_fetch_text(&hub, "https://x/missing"), None);
}

struct DummySource;

impl SkillSource for DummySource {
    const SOURCE_ID: &'static str = "dummy";
    fn search(&self, _query: &str, _limit: usize) -> Vec<SkillMeta> {
        Vec::new()
    }
    fn fetch(&self, _identifier: &str) -> Option<SkillBundle> {
        None
    }
    fn inspect(&self, _identifier: &str) -> Option<SkillMeta> {
        None
    }
}

#[test]
fn skill_source_defaults_match_upstream() {
    let s = DummySource;
    assert_eq!(s.source_id(), "dummy");
    assert_eq!(s.trust_level_for("anything"), "community");
    assert_eq!(s.current_revision("anything"), "");
    assert_eq!(<DummySource as SkillSource>::CATALOG_PAGE_RETRIES, 5);
}

#[test]
fn skill_meta_dict_roundtrip_preserves_all_fields() {
    let mut m = meta("owner/repo/skill", "trusted");
    m.repo = Some("owner/repo".to_string());
    m.path = Some("skill".to_string());
    m.tags = vec!["a".to_string()];
    m.extra.insert("category".to_string(), Value::String("c".to_string()));
    let v = _skill_meta_to_dict(&m);
    assert_eq!(SkillMeta::from_value(&v).unwrap(), m);
    // Corrupt cache entries read as a miss.
    assert_eq!(SkillMeta::from_value(&Value::String("x".to_string())), None);
}

#[test]
fn bundle_files_unify_text_and_bytes() {
    let b = SkillBundle::new("demo", "official", "demo", "trusted")
        .with_text_file("SKILL.md", "---\nname: demo\n---\n")
        .with_bytes_file("references/blob.bin", b"\x00\x01");
    assert!(b.files["SKILL.md"] == b"---\nname: demo\n---\n");
    assert_eq!(b.files["references/blob.bin"], vec![0u8, 1u8]);
    let mut tagged: BTreeMap<String, Value> = BTreeMap::new();
    tagged.insert("a".to_string(), Value::String("b".to_string()));
    let _ = tagged;
}
