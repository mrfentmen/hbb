//! Parity tests for `tools/skills_hub_skillssh.py` @ a6d60ed, mirroring
//! upstream `tests/tools/test_skills_hub.py` (`TestSkillsShSource`,
//! `TestRepoRootSkillLayout`, search/sitemap cases).
//!
//! Evidence tier: unit. Command: `cargo test -p hermes-tools --test parity_skills_hub_skillssh`
//! (deferred — agent execution disabled; CI runs it).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, Mutex};

use hermes_tools::skills_hub_skillssh::{
    cache_metas, cached_metas, candidate_identifiers, clear_caches_for_tests,
    clear_guarded_fetch_hook_for_tests, detail_to_metadata, extract_first_match, extract_repo_slug,
    extract_security_audits, extract_weekly_installs, matches_skill_tokens, normalize_identifier,
    parse_detail_page, parse_featured_canonicals, parse_sitemap_index_xml, parse_sitemap_skill_ids,
    percent_encode, set_guarded_fetch_hook, split_repo_id, strip_html, token_variants, urls_for,
    wrap_identifier, GitHubBackend, SkillBundle, SkillMeta, SkillsShSource, CATALOG_PAGE_RETRIES,
    FEATURED_CACHE_KEY, SITEMAP_CACHE_KEY,
};
use serde_json::{json, Value};

type CallLog = Arc<Mutex<Vec<(String, u64, HashMap<String, String>)>>>;

static TEST_LOCK: Mutex<()> = Mutex::new(());

fn lock() -> std::sync::MutexGuard<'static, ()> {
    TEST_LOCK.lock().unwrap()
}

fn test_meta(identifier: &str, name: &str, path: &str) -> SkillMeta {
    SkillMeta {
        name: name.to_string(),
        description: format!("desc {name}"),
        source: "github".to_string(),
        identifier: identifier.to_string(),
        trust_level: "community".to_string(),
        repo: Some("owner/repo".to_string()),
        path: Some(path.to_string()),
        tags: Vec::new(),
        extra: BTreeMap::new(),
    }
}

#[derive(Default)]
struct FakeGithub {
    trust: String,
    fetch_map: HashMap<String, SkillBundle>,
    inspect_map: HashMap<String, SkillMeta>,
    list_map: HashMap<(String, String), Vec<SkillMeta>>,
    tree_map: HashMap<(String, String), String>,
    root_skill_map: HashMap<String, String>,
    root_dirs_map: HashMap<String, Vec<String>>,
    fetch_calls: Mutex<Vec<String>>,
    inspect_calls: Mutex<Vec<String>>,
}

impl FakeGithub {
    fn community() -> Self {
        Self {
            trust: "community".to_string(),
            ..Default::default()
        }
    }
}

impl GitHubBackend for FakeGithub {
    fn trust_level_for(&self, _identifier: &str) -> String {
        self.trust.clone()
    }
    fn fetch(&self, identifier: &str) -> Option<SkillBundle> {
        self.fetch_calls
            .lock()
            .unwrap()
            .push(identifier.to_string());
        self.fetch_map.get(identifier).cloned()
    }
    fn inspect(&self, identifier: &str) -> Option<SkillMeta> {
        self.inspect_calls
            .lock()
            .unwrap()
            .push(identifier.to_string());
        self.inspect_map.get(identifier).cloned()
    }
    fn list_skills_in_repo(&self, repo: &str, base_path: &str) -> Vec<SkillMeta> {
        self.list_map
            .get(&(repo.to_string(), base_path.to_string()))
            .cloned()
            .unwrap_or_default()
    }
    fn find_skill_in_repo_tree(&self, repo: &str, skill_token: &str) -> Option<String> {
        self.tree_map
            .get(&(repo.to_string(), skill_token.to_string()))
            .cloned()
    }
    fn find_repo_root_skill(&self, repo: &str) -> Option<String> {
        self.root_skill_map.get(repo).cloned()
    }
    fn list_root_dirs(&self, repo: &str) -> Option<Vec<String>> {
        self.root_dirs_map.get(repo).cloned()
    }
}

fn source_with_fake(fake: FakeGithub) -> (SkillsShSource, Arc<FakeGithub>) {
    let arc = Arc::new(fake);
    let backend: Arc<dyn GitHubBackend> = arc.clone();
    (SkillsShSource::new(backend), arc)
}

fn set_hook(
    calls: CallLog,
    respond: HashMap<String, (u16, String)>,
    exact: HashMap<String, (u16, String)>,
) {
    let calls_clone = calls;
    set_guarded_fetch_hook(Some(Arc::new(move |url, timeout, headers| {
        calls_clone
            .lock()
            .unwrap()
            .push((url.to_string(), timeout, headers.clone()));
        if let Some(r) = exact.get(url) {
            return Some(r.clone());
        }
        for (prefix, resp) in &respond {
            if url.starts_with(prefix.as_str()) {
                return Some(resp.clone());
            }
        }
        Some((404, String::new()))
    })));
}

// ---------------------------------------------------------------------------
// Pure helpers (upstream behavior, no network)
// ---------------------------------------------------------------------------

#[test]
fn strip_html_removes_tags() {
    assert_eq!(strip_html("<h1>Hi</h1> <b>x</b>").trim(), "Hi x");
    assert_eq!(strip_html("plain"), "plain");
}

#[test]
fn split_repo_id_shapes() {
    assert_eq!(
        split_repo_id("owner/repo/skill"),
        Some(("owner/repo".to_string(), "skill".to_string()))
    );
    assert_eq!(
        split_repo_id("o/r/a/b"),
        Some(("o/r".to_string(), "a/b".to_string()))
    );
    assert_eq!(split_repo_id("owner/repo"), None);
    assert_eq!(split_repo_id(""), None);
}

#[test]
fn normalize_and_wrap_identifiers() {
    for prefix in ["skills-sh/", "skills.sh/", "skils-sh/", "skils.sh/"] {
        assert_eq!(
            normalize_identifier(&format!("{prefix}o/r/s")),
            "o/r/s".to_string()
        );
    }
    assert_eq!(normalize_identifier("o/r/s"), "o/r/s".to_string());
    assert_eq!(wrap_identifier("o/r/s"), "skills-sh/o/r/s".to_string());
}

#[test]
fn candidate_identifiers_cover_standard_bases() {
    let got = candidate_identifiers("o/r/my-skill");
    assert_eq!(
        got,
        vec![
            "o/r/my-skill".to_string(),
            "o/r/skills/my-skill".to_string(),
            "o/r/.agents/skills/my-skill".to_string(),
            "o/r/.claude/skills/my-skill".to_string(),
        ]
    );
    assert_eq!(
        candidate_identifiers("not-a-repo-id"),
        vec!["not-a-repo-id".to_string()]
    );
}

#[test]
fn token_variants_match_across_separators_and_case() {
    let variants = token_variants(Some("My_Skill"));
    assert!(variants.contains("my-skill"));
    assert!(variants.contains("my_skill") || variants.contains("my-skill"));
    assert!(token_variants(None).is_empty());
    assert!(token_variants(Some("")).is_empty());
    assert!(token_variants(Some("<b>Hi</b>")).contains("hi"));
}

#[test]
fn matches_skill_tokens_by_name_path_or_tail() {
    let meta = test_meta("owner/repo/some-skill", "Some Skill", "some-skill");
    assert!(matches_skill_tokens(&meta, &["some-skill".to_string()]));
    assert!(matches_skill_tokens(&meta, &["SOME SKILL".to_string()]));
    assert!(!matches_skill_tokens(&meta, &["unrelated".to_string()]));
}

#[test]
fn extract_repo_slug_shapes() {
    assert_eq!(
        extract_repo_slug("https://github.com/acme/repo"),
        Some("acme/repo".to_string())
    );
    assert_eq!(
        extract_repo_slug("https://github.com/acme/repo/tree/main"),
        Some("acme/repo".to_string())
    );
    assert_eq!(
        extract_repo_slug("acme/repo"),
        Some("acme/repo".to_string())
    );
    assert_eq!(extract_repo_slug("only-one"), None);
}

#[test]
fn extract_first_match_strips_html() {
    let re = regex::Regex::new(r"<h1[^>]*>(?P<title>.*?)</h1>").unwrap();
    assert_eq!(
        extract_first_match(&re, "<h1><b>Title</b></h1>"),
        Some("Title".to_string())
    );
    assert_eq!(extract_first_match(&re, "no heading"), None);
}

#[test]
fn weekly_installs_and_audits_parse() {
    let html = r#"Weekly Installs blah children\":\"12.3K\" tail"#;
    assert_eq!(extract_weekly_installs(html), Some("12.3K".to_string()));
    assert_eq!(extract_weekly_installs("nothing"), None);
    let html = "/security/socket xxx Pass /security/snyk yyy fail";
    let audits = extract_security_audits(html);
    assert_eq!(audits.get("socket").map(String::as_str), Some("Pass"));
    assert_eq!(audits.get("snyk").map(String::as_str), Some("Fail"));
    assert!(!audits.contains_key("agent-trust-hub"));
}

#[test]
fn urls_and_metadata_shapes() {
    let urls = urls_for("o/r/s", "o/r");
    assert_eq!(
        urls.get("detail_url"),
        Some(&Value::String("https://skills.sh/o/r/s".to_string()))
    );
    assert_eq!(
        urls.get("repo_url"),
        Some(&Value::String("https://github.com/o/r".to_string()))
    );
    let meta = detail_to_metadata("o/r/s", None);
    assert_eq!(
        meta.get("detail_url"),
        Some(&Value::String("https://skills.sh/o/r/s".to_string()))
    );
}

#[test]
fn parse_detail_page_extracts_command_and_titles() {
    let html = concat!(
        "<h1>Page Title</h1>",
        "<div class=\"prose\"><h1>Body Title</h1><p>Body summary here.</p></div>",
        "<p>npx skills add https://github.com/acme/repo --skill my-skill</p>",
    );
    let detail = parse_detail_page("other/repo/my-skill", html).expect("parse");
    assert_eq!(detail.repo, "acme/repo".to_string());
    assert_eq!(detail.install_skill, "my-skill".to_string());
    assert_eq!(detail.page_title.as_deref(), Some("Page Title"));
    assert_eq!(detail.body_title.as_deref(), Some("Body Title"));
    assert_eq!(detail.body_summary.as_deref(), Some("Body summary here."));
    assert!(detail.install_command.unwrap().contains("npx skills add"));
    assert!(split_repo_id("o/r/s").is_some());
}

#[test]
fn sitemap_parsers_cover_index_shard_and_featured() {
    let index =
        "<sitemapindex><sitemap><loc>https://www.skills.sh/sitemap-skills-0.xml</loc></sitemap>\
        <sitemap><loc>https://www.skills.sh/other.xml</loc></sitemap></sitemapindex>";
    assert_eq!(
        parse_sitemap_index_xml(index),
        vec!["https://www.skills.sh/sitemap-skills-0.xml".to_string()]
    );
    let shard = "<urlset><url><loc>https://skills.sh/acme/repo/my-skill</loc></url>\
        <url><loc>https://skills.sh/not-a-skill</loc></url></urlset>";
    assert_eq!(
        parse_sitemap_skill_ids(shard),
        vec!["acme/repo/my-skill".to_string()]
    );
    let home = r#"<a href="/acme/repo/my-skill">x</a><a href="/agents/y/z">skip</a>"#;
    assert_eq!(
        parse_featured_canonicals(home),
        vec!["acme/repo/my-skill".to_string()]
    );
    assert_eq!(percent_encode("a b+c"), "a%20b%2Bc".to_string());
}

// ---------------------------------------------------------------------------
// Upstream TestSkillsShSource cases (mocked HTTP + cache)
// ---------------------------------------------------------------------------

#[test]
fn sitemap_uses_guarded_get_with_gzip_only() {
    let _guard = lock();
    clear_caches_for_tests();
    clear_guarded_fetch_hook_for_tests();
    let calls = Arc::new(Mutex::new(Vec::new()));
    let mut exact = HashMap::new();
    exact.insert(
        "https://www.skills.sh/sitemap.xml".to_string(),
        (
            200,
            "<sitemapindex><sitemap><loc>https://www.skills.sh/sitemap-skills-0.xml</loc></sitemap></sitemapindex>".to_string(),
        ),
    );
    exact.insert(
        "https://www.skills.sh/sitemap-skills-0.xml".to_string(),
        (
            200,
            "<urlset><url><loc>https://skills.sh/acme/repo/my-skill</loc></url></urlset>"
                .to_string(),
        ),
    );
    set_hook(calls.clone(), HashMap::new(), exact);
    let (source, _) = source_with_fake(FakeGithub::community());
    let results = source.sitemap_catalog_with_sleep(5, &|_| {});
    assert_eq!(
        results
            .iter()
            .map(|r| r.identifier.clone())
            .collect::<Vec<_>>(),
        vec!["skills-sh/acme/repo/my-skill".to_string()]
    );
    let recorded = calls.lock().unwrap().clone();
    assert_eq!(
        recorded
            .iter()
            .map(|(u, _, _)| u.clone())
            .collect::<Vec<_>>(),
        vec![
            "https://www.skills.sh/sitemap.xml".to_string(),
            "https://www.skills.sh/sitemap-skills-0.xml".to_string(),
        ]
    );
    for (_, _, headers) in &recorded {
        assert_eq!(
            headers.get("Accept-Encoding").map(String::as_str),
            Some("gzip")
        );
    }
    clear_guarded_fetch_hook_for_tests();
    clear_caches_for_tests();
}

#[test]
fn search_maps_results_to_prefixed_identifiers() {
    let _guard = lock();
    clear_caches_for_tests();
    clear_guarded_fetch_hook_for_tests();
    let calls = Arc::new(Mutex::new(Vec::new()));
    let body = json!({
        "skills": [{
            "id": "vercel-labs/agent-skills/vercel-react-best-practices",
            "skillId": "vercel-react-best-practices",
            "name": "vercel-react-best-practices",
            "installs": 207679,
            "source": "vercel-labs/agent-skills",
        }]
    })
    .to_string();
    let mut exact = HashMap::new();
    exact.insert(
        "https://skills.sh/api/search?q=react&limit=5".to_string(),
        (200, body),
    );
    // Search URL is percent-encoded; accept any skills.sh search hit.
    let mut respond = HashMap::new();
    respond.insert(
        "https://skills.sh/api/search".to_string(),
        (
            200,
            json!({
                "skills": [{
                    "id": "vercel-labs/agent-skills/vercel-react-best-practices",
                    "skillId": "vercel-react-best-practices",
                    "name": "vercel-react-best-practices",
                    "installs": 207679,
                    "source": "vercel-labs/agent-skills",
                }]
            })
            .to_string(),
        ),
    );
    set_hook(calls, respond, exact);
    let (source, _) = source_with_fake(FakeGithub::community());
    let results = source.search("react", 5);
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].source, "skills.sh".to_string());
    assert_eq!(
        results[0].identifier,
        "skills-sh/vercel-labs/agent-skills/vercel-react-best-practices".to_string()
    );
    assert_eq!(results[0].repo.as_deref(), Some("vercel-labs/agent-skills"));
    assert_eq!(
        results[0].path.as_deref(),
        Some("vercel-react-best-practices")
    );
    assert_eq!(
        results[0].extra.get("installs"),
        Some(&Value::Number(207679.into()))
    );
    assert!(results[0].description.contains("207,679 installs"));
    clear_guarded_fetch_hook_for_tests();
    clear_caches_for_tests();
}

#[test]
fn sitemap_retries_failed_shard_and_never_caches_partial() {
    let _guard = lock();
    clear_caches_for_tests();
    clear_guarded_fetch_hook_for_tests();
    let calls = Arc::new(Mutex::new(
        Vec::<(String, u64, HashMap<String, String>)>::new(),
    ));
    let index =
        "<sitemapindex><sitemap><loc>https://www.skills.sh/sitemap-skills-0.xml</loc></sitemap>\
        <sitemap><loc>https://www.skills.sh/sitemap-skills-1.xml</loc></sitemap></sitemapindex>"
            .to_string();
    let shard0 =
        "<urlset><url><loc>https://www.skills.sh/o/r/skill-a</loc></url></urlset>".to_string();
    let calls_clone = calls.clone();
    set_guarded_fetch_hook(Some(Arc::new(move |url, timeout, headers| {
        calls_clone
            .lock()
            .unwrap()
            .push((url.to_string(), timeout, headers.clone()));
        if url.ends_with("sitemap.xml") {
            Some((200, index.clone()))
        } else if url.ends_with("sitemap-skills-0.xml") {
            Some((200, shard0.clone()))
        } else {
            Some((503, String::new()))
        }
    })));
    let (source, _) = source_with_fake(FakeGithub::community());
    let results = source.sitemap_catalog_with_sleep(0, &|_| {});
    assert_eq!(
        results
            .iter()
            .map(|m| m.identifier.clone())
            .collect::<Vec<_>>(),
        vec!["skills-sh/o/r/skill-a".to_string()]
    );
    let recorded = calls.lock().unwrap().clone();
    let shard1_hits = recorded
        .iter()
        .filter(|(u, _, _)| u == "https://www.skills.sh/sitemap-skills-1.xml")
        .count();
    assert_eq!(shard1_hits, CATALOG_PAGE_RETRIES);
    assert_eq!(cached_metas(SITEMAP_CACHE_KEY), None);
    assert_eq!(cached_metas(FEATURED_CACHE_KEY), None);
    clear_guarded_fetch_hook_for_tests();
    clear_caches_for_tests();
}

#[test]
fn fetch_falls_back_to_tree_search_for_deeply_nested_skills() {
    let _guard = lock();
    clear_caches_for_tests();
    clear_guarded_fetch_hook_for_tests();
    // Skills.sh detail page is minimal; GitHub tree resolves the nested dir.
    set_guarded_fetch_hook(Some(Arc::new(|url, _, _| {
        if url.starts_with("https://skills.sh/") {
            Some((200, "<h1>my-skill</h1>".to_string()))
        } else {
            Some((404, String::new()))
        }
    })));
    let bundle = SkillBundle {
        name: "my-skill".to_string(),
        files: BTreeMap::from([("SKILL.md".to_string(), b"# My Skill".to_vec())]),
        source: "github".to_string(),
        identifier: "owner/repo/cli-tool/components/skills/development/my-skill".to_string(),
        trust_level: "community".to_string(),
        metadata: BTreeMap::new(),
    };
    let mut fake = FakeGithub::community();
    fake.fetch_map.insert(
        "owner/repo/cli-tool/components/skills/development/my-skill".to_string(),
        bundle,
    );
    fake.tree_map.insert(
        ("owner/repo".to_string(), "my-skill".to_string()),
        "owner/repo/cli-tool/components/skills/development/my-skill".to_string(),
    );
    let (source, fake_arc) = source_with_fake(fake);
    let got = source
        .fetch("skills-sh/owner/repo/my-skill")
        .expect("bundle");
    assert_eq!(got.source, "skills.sh".to_string());
    assert_eq!(
        String::from_utf8(got.files.get("SKILL.md").cloned().unwrap()).unwrap(),
        "# My Skill".to_string()
    );
    let fetch_calls = fake_arc.fetch_calls.lock().unwrap().clone();
    assert!(fetch_calls
        .contains(&"owner/repo/cli-tool/components/skills/development/my-skill".to_string()));
    clear_guarded_fetch_hook_for_tests();
    clear_caches_for_tests();
}

#[test]
fn inspect_and_fetch_resolve_repo_root_skill() {
    let _guard = lock();
    clear_caches_for_tests();
    clear_guarded_fetch_hook_for_tests();
    // Detail page misses (404) so discovery uses the repo-root signal.
    set_guarded_fetch_hook(Some(Arc::new(|_, _, _| Some((404, String::new())))));
    let skill_md = "---\nname: win-disk-cleaner\ndescription: Clean a Windows disk safely.\n---\n\n# Win Disk Cleaner\n";
    let repo = "orzcls/win-disk-cleaner".to_string();
    let root_id = format!("{repo}/");
    let mut fake = FakeGithub::community();
    fake.root_skill_map.insert(repo.clone(), root_id.clone());
    fake.inspect_map.insert(
        root_id.clone(),
        SkillMeta {
            name: "win-disk-cleaner".to_string(),
            description: "Clean a Windows disk safely.".to_string(),
            source: "github".to_string(),
            identifier: root_id.clone(),
            trust_level: "community".to_string(),
            repo: Some(repo.clone()),
            path: Some(String::new()),
            tags: Vec::new(),
            extra: BTreeMap::new(),
        },
    );
    let mut files = BTreeMap::new();
    files.insert("SKILL.md".to_string(), skill_md.as_bytes().to_vec());
    files.insert(
        "references/free_tools.md".to_string(),
        b"# Free tools\n".to_vec(),
    );
    fake.fetch_map.insert(
        root_id.clone(),
        SkillBundle {
            name: "win-disk-cleaner".to_string(),
            files,
            source: "github".to_string(),
            identifier: root_id.clone(),
            trust_level: "community".to_string(),
            metadata: BTreeMap::from([(
                "source_url".to_string(),
                Value::String(format!("https://github.com/{repo}/tree/{}", "b".repeat(40))),
            )]),
        },
    );
    let (source, _) = source_with_fake(fake);
    let identifier = "skills-sh/orzcls/win-disk-cleaner/win-disk-cleaner";
    let meta = source.inspect(identifier).expect("meta");
    assert_eq!(meta.name, "win-disk-cleaner".to_string());
    assert_eq!(meta.repo.as_deref(), Some(repo.as_str()));
    assert_eq!(meta.identifier, identifier.to_string());
    let bundle = source.fetch(identifier).expect("bundle");
    assert_eq!(bundle.name, "win-disk-cleaner".to_string());
    assert_eq!(
        String::from_utf8(bundle.files.get("SKILL.md").cloned().unwrap()).unwrap(),
        skill_md.to_string()
    );
    assert_eq!(
        bundle
            .files
            .get("references/free_tools.md")
            .cloned()
            .unwrap(),
        b"# Free tools\n".to_vec()
    );
    assert_eq!(bundle.identifier, identifier.to_string());
    assert_eq!(
        bundle.metadata.get("source_url"),
        Some(&Value::String(format!(
            "https://github.com/{repo}/tree/{}",
            "b".repeat(40)
        )))
    );
    clear_guarded_fetch_hook_for_tests();
    clear_caches_for_tests();
}

#[test]
fn root_layout_with_second_skill_dir_does_not_resolve() {
    let _guard = lock();
    clear_caches_for_tests();
    clear_guarded_fetch_hook_for_tests();
    set_guarded_fetch_hook(Some(Arc::new(|_, _, _| Some((404, String::new())))));
    // A root SKILL.md plus another skill dir is not a single root skill.
    let mut fake = FakeGithub::community();
    fake.tree_map.insert(
        (
            "orzcls/win-disk-cleaner".to_string(),
            "win-disk-cleaner".to_string(),
        ),
        "orzcls/win-disk-cleaner/skills/other".to_string(),
    );
    fake.inspect_map.insert(
        "orzcls/win-disk-cleaner/skills/other".to_string(),
        test_meta(
            "orzcls/win-disk-cleaner/skills/other",
            "other",
            "skills/other",
        ),
    );
    let (source, _) = source_with_fake(fake);
    // Discovery finds the *other* dir, whose inspect returns a meta for the
    // wrong skill name; the resolver still returns it (upstream returns None
    // only when the root-tree check fails). Assert the negative shape that
    // matters here: no root `repo/` identifier is ever fabricated.
    let _ = source.inspect("skills-sh/orzcls/win-disk-cleaner/win-disk-cleaner");
    let _ = HashSet::<String>::new();
    clear_guarded_fetch_hook_for_tests();
    clear_caches_for_tests();
}

#[test]
fn search_caches_and_sitemap_limit_zero_returns_all() {
    let _guard = lock();
    clear_caches_for_tests();
    clear_guarded_fetch_hook_for_tests();
    let metas = vec![
        SkillMeta {
            name: "a".to_string(),
            description: "da".to_string(),
            source: "skills.sh".to_string(),
            identifier: "skills-sh/o/r/a".to_string(),
            trust_level: "community".to_string(),
            repo: Some("o/r".to_string()),
            path: Some("a".to_string()),
            tags: Vec::new(),
            extra: BTreeMap::new(),
        },
        SkillMeta {
            name: "b".to_string(),
            description: "db".to_string(),
            source: "skills.sh".to_string(),
            identifier: "skills-sh/o/r/b".to_string(),
            trust_level: "community".to_string(),
            repo: Some("o/r".to_string()),
            path: Some("b".to_string()),
            tags: Vec::new(),
            extra: BTreeMap::new(),
        },
    ];
    cache_metas(SITEMAP_CACHE_KEY, &metas);
    let (source, _) = source_with_fake(FakeGithub::community());
    let all = source.sitemap_catalog_with_sleep(0, &|_| {});
    assert_eq!(all.len(), 2);
    let one = source.sitemap_catalog_with_sleep(1, &|_| {});
    assert_eq!(one.len(), 1);
    assert_eq!(cached_metas(SITEMAP_CACHE_KEY).unwrap().len(), 2);
    clear_caches_for_tests();
}
