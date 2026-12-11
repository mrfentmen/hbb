//! Skills Hub skills.sh adapter: catalog discovery via skills.sh, content via GitHub.
//!
//! PARITY: `tools/skills_hub_skillssh.py` @ a6d60ed (381 lines, whole module).
//!
//! A skill is addressed as `owner/repo/skill` (canonical). The public
//! identifier wraps it as `skills-sh/owner/repo/skill`. Discovery walks the
//! skills.sh sitemap index; content comes from the underlying GitHub repo.
//!
//! DOCUMENTED DIVERGENCES:
//! - Python `hashlib.md5` cache keys become readable string keys
//!   (`skills_sh_search_<query>|<limit>`, `skills_sh_detail_<id>`); the key
//!   text is an internal cache detail, never observable behavior.
//! - `GitHubAuth` threading belongs to the future `skills_hub_github` port.
//!   This module takes an `Arc<dyn GitHubBackend>` directly, with the same
//!   method shapes the adapter calls (`trust_level_for`, `fetch`, `inspect`,
//!   `list_skills_in_repo`, `find_skill_in_repo_tree`, `find_repo_root_skill`,
//!   `list_root_dirs` for the repo-root fallback scan).
//! - `hub()._guarded_http_get` / `hub()._skills_hub_http_get` collapse into one
//!   guarded GET (reqwest blocking with rustls, already a workspace dep).
//!   Tests inject a hook via `set_guarded_fetch_hook`, mirroring upstream's
//!   `patch("tools.skills_hub._ssrf_safe_http_get")`.
//! - `time.sleep` retries use `std::thread::sleep`; tests drive
//!   `sitemap_catalog_with_sleep` with a no-op, mirroring upstream's
//!   `patch("tools.skills_hub_skillssh.time.sleep")`.
//! - Upstream private helpers are `pub` here so integration tests under
//!   `tests/` can call them; behavior is unchanged.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use once_cell::sync::Lazy;
use regex::Regex;
use serde_json::Value;

/// Upstream `SkillsShSource.BASE_URL`.
pub const BASE_URL: &str = "https://skills.sh";
/// Upstream `SkillsShSource.SEARCH_URL`.
pub const SEARCH_URL: &str = "https://skills.sh/api/search";
/// Upstream `SkillsShSource.SITEMAP_INDEX_URL`.
pub const SITEMAP_INDEX_URL: &str = "https://www.skills.sh/sitemap.xml";
/// Upstream `SkillsShSource.SOURCE_ID`.
pub const SOURCE_ID: &str = "skills-sh";
/// Upstream `SkillSource.CATALOG_PAGE_RETRIES`.
pub const CATALOG_PAGE_RETRIES: usize = 5;
/// Upstream `_STANDARD_BASE_PATHS`.
pub const STANDARD_BASE_PATHS: [&str; 3] = ["skills/", ".agents/skills/", ".claude/skills/"];
/// Upstream `_ID_PREFIX_ALIASES`.
pub const ID_PREFIX_ALIASES: [&str; 4] = ["skills-sh/", "skills.sh/", "skils-sh/", "skils.sh/"];
/// Sitemap cache key (upstream `skills_sh_sitemap_v1`).
pub const SITEMAP_CACHE_KEY: &str = "skills_sh_sitemap_v1";
/// Featured cache key (upstream `skills_sh_featured`).
pub const FEATURED_CACHE_KEY: &str = "skills_sh_featured";

fn sitemap_headers() -> HashMap<String, String> {
    let mut m = HashMap::new();
    m.insert("Accept-Encoding".to_string(), "gzip".to_string());
    m
}

static STRIP_HTML_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"<[^>]+>").expect("strip html regex"));
static SITEMAP_LOC_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?i)<loc>([^<]+)</loc>").expect("sitemap loc regex"));
static SITEMAP_SKILL_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)^https?://(?:www\.)?skills\.sh/(?P<owner>[^/]+)/(?P<repo>[^/]+)/(?P<skill>[^/]+)/?$")
        .expect("sitemap skill regex")
});
static SKILL_LINK_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r#"href=["']/([^"'/]+/[^"'/]+/[^"'/]+)["']"#).expect("skill link regex")
});
static INSTALL_CMD_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)npx\s+skills\s+add\s+(?P<repo>https?://github\.com/[^\s<]+|[^\s<]+)(?:\s+--skill\s+(?P<skill>[^\s<]+))?")
        .expect("install cmd regex")
});
static PAGE_H1_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?is)<h1[^>]*>(?P<title>.*?)</h1>").expect("page h1 regex"));
static PROSE_H1_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r#"(?is)<div[^>]*class=["'][^"']*prose[^"']*["'][^>]*>.*?<h1[^>]*>(?P<title>.*?)</h1>"#)
        .expect("prose h1 regex")
});
static PROSE_P_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r#"(?is)<div[^>]*class=["'][^"']*prose[^"']*["'][^>]*>.*?<p[^>]*>(?P<body>.*?)</p>"#)
        .expect("prose p regex")
});
static WEEKLY_INSTALLS_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r#"(?s)Weekly Installs.*?children\\":\\"(?P<count>[0-9.,Kk]+)\\""#)
        .expect("weekly installs regex")
});
static SANITIZE_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"[^a-z0-9/_-]+").expect("sanitize regex"));
static AUDIT_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?i)(Pass|Warn|Fail)").expect("audit regex"));

/// PARITY: `tools/skills_hub_models.SkillMeta`.
#[derive(Debug, Clone, PartialEq)]
pub struct SkillMeta {
    pub name: String,
    pub description: String,
    pub source: String,
    pub identifier: String,
    pub trust_level: String,
    pub repo: Option<String>,
    pub path: Option<String>,
    pub tags: Vec<String>,
    pub extra: BTreeMap<String, Value>,
}

/// PARITY: `tools/skills_hub_models.SkillBundle` (`files` values are bytes here).
#[derive(Debug, Clone, PartialEq)]
pub struct SkillBundle {
    pub name: String,
    pub files: BTreeMap<String, Vec<u8>>,
    pub source: String,
    pub identifier: String,
    pub trust_level: String,
    pub metadata: BTreeMap<String, Value>,
}

/// Parsed skills.sh detail page (upstream `_parse_detail_page` dict).
#[derive(Debug, Clone, PartialEq)]
pub struct DetailPage {
    pub repo: String,
    pub install_skill: String,
    pub page_title: Option<String>,
    pub body_title: Option<String>,
    pub body_summary: Option<String>,
    pub weekly_installs: Option<String>,
    pub install_command: Option<String>,
    pub detail_url: String,
    pub repo_url: String,
    pub security_audits: BTreeMap<String, String>,
}

/// PARITY: `_strip_html`.
pub fn strip_html(value: &str) -> String {
    STRIP_HTML_RE.replace_all(value, "").into_owned()
}

/// PARITY: `tools/skills_hub_github._split_repo_id`.
pub fn split_repo_id(identifier: &str) -> Option<(String, String)> {
    let mut it = identifier.splitn(3, '/');
    let owner = it.next()?;
    let repo = it.next()?;
    let path = it.next()?;
    if owner.is_empty() || repo.is_empty() {
        return None;
    }
    Some((format!("{owner}/{repo}"), path.to_string()))
}

/// PARITY: `SkillsShSource._normalize_identifier`.
pub fn normalize_identifier(identifier: &str) -> String {
    for prefix in ID_PREFIX_ALIASES {
        if let Some(rest) = identifier.strip_prefix(prefix) {
            return rest.to_string();
        }
    }
    identifier.to_string()
}

/// PARITY: `SkillsShSource._wrap_identifier`.
pub fn wrap_identifier(identifier: &str) -> String {
    format!("skills-sh/{identifier}")
}

/// PARITY: `SkillsShSource._candidate_identifiers`.
pub fn candidate_identifiers(identifier: &str) -> Vec<String> {
    let Some((repo, path)) = split_repo_id(identifier) else {
        return vec![identifier.to_string()];
    };
    let path = path.trim_start_matches('/').to_string();
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for cand in std::iter::once(format!("{repo}/{path}"))
        .chain(STANDARD_BASE_PATHS.iter().map(|b| format!("{repo}/{b}{path}")))
    {
        if seen.insert(cand.clone()) {
            out.push(cand);
        }
    }
    out
}

/// PARITY: `SkillsShSource._token_variants`.
pub fn token_variants(value: Option<&str>) -> HashSet<String> {
    let Some(raw) = value else {
        return HashSet::new();
    };
    let plain = strip_html(raw).trim().trim_matches('/').to_lowercase();
    if plain.is_empty() {
        return HashSet::new();
    }
    let base = plain.rsplit('/').next().unwrap_or("").to_string();
    let sanitized = SANITIZE_RE
        .replace_all(&plain, "-")
        .trim_matches('-')
        .to_string();
    let tail = base.trim_start_matches('@').to_string();
    let mut out = HashSet::new();
    for v in [
        plain.clone(),
        plain.replace('_', "-"),
        plain.replace('/', "-"),
        base.clone(),
        base.replace('_', "-"),
        sanitized.clone(),
        sanitized.replace('/', "-"),
        sanitized.rsplit('/').next().unwrap_or("").to_string(),
        tail.clone(),
        tail.replace('_', "-"),
    ] {
        if !v.is_empty() {
            out.insert(v);
        }
    }
    out
}

/// PARITY: `SkillsShSource._matches_skill_tokens`.
pub fn matches_skill_tokens(meta: &SkillMeta, skill_tokens: &[String]) -> bool {
    let mut candidates = token_variants(Some(&meta.name));
    candidates.extend(token_variants(meta.path.as_deref()));
    let tail = meta.identifier.splitn(3, '/').last().unwrap_or("");
    candidates.extend(token_variants(Some(tail)));
    skill_tokens.iter().any(|t| {
        let tv = token_variants(Some(t));
        tv.iter().any(|v| candidates.contains(v))
    })
}

/// PARITY: `SkillsShSource._extract_repo_slug`.
pub fn extract_repo_slug(repo_value: &str) -> Option<String> {
    let v = repo_value
        .trim()
        .strip_prefix("https://github.com/")
        .unwrap_or(repo_value.trim())
        .trim()
        .trim_matches('/')
        .to_string();
    let parts: Vec<&str> = v.split('/').collect();
    if parts.len() >= 2 && !parts[0].is_empty() && !parts[1].is_empty() {
        Some(format!("{}/{}", parts[0], parts[1]))
    } else {
        None
    }
}

/// PARITY: `SkillsShSource._extract_first_match`.
pub fn extract_first_match(pattern: &Regex, text: &str) -> Option<String> {
    let caps = pattern.captures(text)?;
    for i in 1..caps.len() {
        if let Some(m) = caps.get(i) {
            let v = strip_html(m.as_str()).trim().to_string();
            if !v.is_empty() {
                return Some(v);
            }
        }
    }
    None
}

/// PARITY: `SkillsShSource._extract_weekly_installs`.
pub fn extract_weekly_installs(html: &str) -> Option<String> {
    WEEKLY_INSTALLS_RE
        .captures(html)
        .and_then(|c| c.name("count"))
        .map(|m| m.as_str().to_string())
}

/// Title-case an audit verdict (`Pass`/`Warn`/`Fail`, upstream `.title()`).
fn titlecase(s: &str) -> String {
    let lower = s.to_lowercase();
    let mut chars = lower.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}

/// PARITY: `SkillsShSource._extract_security_audits`.
pub fn extract_security_audits(html: &str) -> BTreeMap<String, String> {
    let mut audits = BTreeMap::new();
    for audit in ["agent-trust-hub", "socket", "snyk"] {
        let needle = format!("/security/{audit}");
        let Some(idx) = html.find(&needle) else {
            continue;
        };
        let end = (idx + 500).min(html.len());
        let slice = &html[idx..end];
        if let Some(m) = AUDIT_RE.find(slice) {
            audits.insert(audit.to_string(), titlecase(m.as_str()));
        }
    }
    audits
}

/// PARITY: `SkillsShSource._urls_for`.
pub fn urls_for(canonical: &str, repo: &str) -> BTreeMap<String, Value> {
    let mut m = BTreeMap::new();
    m.insert(
        "detail_url".to_string(),
        Value::String(format!("{BASE_URL}/{canonical}")),
    );
    m.insert(
        "repo_url".to_string(),
        Value::String(format!("https://github.com/{repo}")),
    );
    m
}

/// PARITY: `SkillsShSource._detail_to_metadata`.
pub fn detail_to_metadata(
    canonical: &str,
    detail: Option<&DetailPage>,
) -> BTreeMap<String, Value> {
    let mut metadata = BTreeMap::new();
    metadata.insert(
        "detail_url".to_string(),
        Value::String(format!("{BASE_URL}/{canonical}")),
    );
    let parts: Vec<&str> = canonical.split('/').collect();
    if parts.len() >= 2 {
        metadata.insert(
            "repo_url".to_string(),
            Value::String(format!("https://github.com/{}/{}", parts[0], parts[1])),
        );
    }
    let Some(d) = detail else {
        return metadata;
    };
    if let Some(v) = &d.weekly_installs {
        if !v.is_empty() {
            metadata.insert("weekly_installs".to_string(), Value::String(v.clone()));
        }
    }
    if let Some(v) = &d.install_command {
        if !v.is_empty() {
            metadata.insert("install_command".to_string(), Value::String(v.clone()));
        }
    }
    if !d.repo_url.is_empty() {
        metadata.insert("repo_url".to_string(), Value::String(d.repo_url.clone()));
    }
    if !d.detail_url.is_empty() {
        metadata.insert(
            "detail_url".to_string(),
            Value::String(d.detail_url.clone()),
        );
    }
    if !d.security_audits.is_empty() {
        let mut obj = serde_json::Map::new();
        for (k, v) in &d.security_audits {
            obj.insert(k.clone(), Value::String(v.clone()));
        }
        metadata.insert("security_audits".to_string(), Value::Object(obj));
    }
    metadata
}

/// PARITY: `SkillsShSource._parse_detail_page`.
pub fn parse_detail_page(identifier: &str, html: &str) -> Option<DetailPage> {
    let (mut repo, mut install_skill) = split_repo_id(identifier)?;
    let mut install_command: Option<String> = None;
    if let Some(caps) = INSTALL_CMD_RE.captures(html) {
        if let Some(full) = caps.get(0) {
            install_command = Some(full.as_str().trim().to_string());
        }
        if let Some(m) = caps.name("skill") {
            let s = m.as_str().trim();
            if !s.is_empty() {
                install_skill = s.to_string();
            }
        }
        if let Some(m) = caps.name("repo") {
            let s = m.as_str().trim();
            if !s.is_empty() {
                if let Some(slug) = extract_repo_slug(s) {
                    repo = slug;
                }
            }
        }
    }
    let page_title = extract_first_match(&PAGE_H1_RE, html);
    let body_title = extract_first_match(&PROSE_H1_RE, html);
    let body_summary = extract_first_match(&PROSE_P_RE, html);
    let weekly_installs = extract_weekly_installs(html);
    let urls = urls_for(identifier, &repo);
    let detail_url = urls
        .get("detail_url")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let repo_url = urls
        .get("repo_url")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    Some(DetailPage {
        repo,
        install_skill,
        page_title,
        body_title,
        body_summary,
        weekly_installs,
        install_command,
        detail_url,
        repo_url,
        security_audits: extract_security_audits(html),
    })
}

/// Sitemap index `<loc>` entries containing `sitemap-skills`.
pub fn parse_sitemap_index_xml(xml: &str) -> Vec<String> {
    let mut out = Vec::new();
    for caps in SITEMAP_LOC_RE.captures_iter(xml) {
        if let Some(m) = caps.get(1) {
            let loc = m.as_str().trim().to_string();
            if loc.contains("sitemap-skills") {
                out.push(loc);
            }
        }
    }
    out
}

/// Canonical `owner/repo/skill` ids from one per-skill sitemap shard.
pub fn parse_sitemap_skill_ids(xml: &str) -> Vec<String> {
    let mut out = Vec::new();
    for caps in SITEMAP_LOC_RE.captures_iter(xml) {
        let Some(m) = caps.get(1) else {
            continue;
        };
        let loc = m.as_str().trim();
        if let Some(skill_caps) = SITEMAP_SKILL_RE.captures(loc) {
            let owner = skill_caps
                .name("owner")
                .map(|v| v.as_str())
                .unwrap_or("");
            let repo = skill_caps.name("repo").map(|v| v.as_str()).unwrap_or("");
            let skill = skill_caps
                .name("skill")
                .map(|v| v.as_str())
                .unwrap_or("");
            if !owner.is_empty() && !repo.is_empty() && !skill.is_empty() {
                out.push(format!("{owner}/{repo}/{skill}"));
            }
        }
    }
    out
}

/// Raw `owner/repo/skill` link targets from the featured homepage, in order.
pub fn parse_featured_canonicals(html: &str) -> Vec<String> {
    let mut out = Vec::new();
    for caps in SKILL_LINK_RE.captures_iter(html) {
        if let Some(m) = caps.get(1) {
            let id = m.as_str().to_string();
            if id.starts_with("agents/")
                || id.starts_with("_next/")
                || id.starts_with("api/")
            {
                continue;
            }
            out.push(id);
        }
    }
    out
}

/// Minimal percent-encoding for query params (unreserved set left bare).
pub fn percent_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.as_bytes() {
        if matches!(*b, b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~')
        {
            out.push(*b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// `1,234`-style grouping (upstream `f"{int(n):,}"`).
pub fn format_with_commas_u64(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().rev().enumerate() {
        if i > 0 && i % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out.chars().rev().collect()
}

/// `1,234`-style grouping for signed values.
pub fn format_with_commas_i64(n: i64) -> String {
    if n < 0 {
        format!("-{}", format_with_commas_u64(n.unsigned_abs()))
    } else {
        format_with_commas_u64(n as u64)
    }
}

// ---------------------------------------------------------------------------
// Shared index cache + guarded HTTP seams (test-patch targets)
// ---------------------------------------------------------------------------

static META_CACHE: Lazy<Mutex<HashMap<String, Vec<SkillMeta>>>> =
    Lazy::new(|| Mutex::new(HashMap::new()));
static DETAIL_CACHE: Lazy<Mutex<HashMap<String, DetailPage>>> =
    Lazy::new(|| Mutex::new(HashMap::new()));

/// PARITY: `_cached_metas`.
pub fn cached_metas(key: &str) -> Option<Vec<SkillMeta>> {
    META_CACHE.lock().ok()?.get(key).cloned()
}

/// PARITY: `_cache_metas`.
pub fn cache_metas(key: &str, metas: &[SkillMeta]) {
    if let Ok(mut guard) = META_CACHE.lock() {
        guard.insert(key.to_string(), metas.to_vec());
    }
}

/// Detail-page memo read (upstream `_memo_json` valid-dict branch).
pub fn cached_detail(key: &str) -> Option<DetailPage> {
    DETAIL_CACHE.lock().ok()?.get(key).cloned()
}

/// Detail-page memo write (upstream `_memo_json` write-back).
pub fn cache_detail(key: &str, detail: &DetailPage) {
    if let Ok(mut guard) = DETAIL_CACHE.lock() {
        guard.insert(key.to_string(), detail.clone());
    }
}

/// Clear both caches (test isolation; mirrors patching `_read/_write_index_cache`).
pub fn clear_caches_for_tests() {
    if let Ok(mut guard) = META_CACHE.lock() {
        guard.clear();
    }
    if let Ok(mut guard) = DETAIL_CACHE.lock() {
        guard.clear();
    }
}

/// Guarded GET hook: `(url, timeout_secs, headers) -> (status, body)`.
pub type GuardedFetchHook =
    dyn Fn(&str, u64, &HashMap<String, String>) -> Option<(u16, String)> + Send + Sync;

static FETCH_HOOK: Lazy<Mutex<Option<Arc<GuardedFetchHook>>>> =
    Lazy::new(|| Mutex::new(None));

/// Install (or clear with `None`) the guarded-GET hook.
pub fn set_guarded_fetch_hook(hook: Option<Arc<GuardedFetchHook>>) {
    if let Ok(mut guard) = FETCH_HOOK.lock() {
        *guard = hook;
    }
}

/// Clear the guarded-GET hook (test isolation).
pub fn clear_guarded_fetch_hook_for_tests() {
    set_guarded_fetch_hook(None);
}

fn guarded_fetch_hook() -> Option<Arc<GuardedFetchHook>> {
    FETCH_HOOK.lock().ok()?.clone()
}

/// Policy-checked GET: hook first, else reqwest blocking (rustls).
pub fn guarded_get(
    url: &str,
    timeout_secs: u64,
    headers: &HashMap<String, String>,
) -> Option<(u16, String)> {
    if let Some(hook) = guarded_fetch_hook() {
        return hook(url, timeout_secs, headers);
    }
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(timeout_secs))
        .build()
        .ok()?;
    let mut req = client.get(url);
    for (k, v) in headers {
        req = req.header(k.as_str(), v.as_str());
    }
    let resp = req.send().ok()?;
    let status = resp.status().as_u16();
    let body = resp.text().ok()?;
    Some((status, body))
}

/// PARITY: `_get_text` (body on 200, else `None`).
pub fn hub_get_text(url: &str, timeout_secs: u64) -> Option<String> {
    let (status, body) = guarded_get(url, timeout_secs, &HashMap::new())?;
    if status == 200 {
        Some(body)
    } else {
        None
    }
}

/// PARITY: `_get_json` (decoded JSON on 200, else `None`).
pub fn hub_get_json(url: &str, timeout_secs: u64) -> Option<Value> {
    let (status, body) = guarded_get(url, timeout_secs, &HashMap::new())?;
    if status != 200 {
        return None;
    }
    serde_json::from_str(&body).ok()
}

// ---------------------------------------------------------------------------
// GitHub seam + source
// ---------------------------------------------------------------------------

/// GitHub operations `SkillsShSource` needs (owned by the future github port).
pub trait GitHubBackend: Send + Sync {
    /// PARITY: `GitHubSource.trust_level_for`.
    fn trust_level_for(&self, identifier: &str) -> String;
    /// PARITY: `GitHubSource.fetch`.
    fn fetch(&self, identifier: &str) -> Option<SkillBundle>;
    /// PARITY: `GitHubSource.inspect`.
    fn inspect(&self, identifier: &str) -> Option<SkillMeta>;
    /// PARITY: `GitHubSource._list_skills_in_repo` (empty on miss).
    fn list_skills_in_repo(&self, repo: &str, base_path: &str) -> Vec<SkillMeta>;
    /// PARITY: `GitHubSource._find_skill_in_repo_tree`.
    fn find_skill_in_repo_tree(&self, repo: &str, skill_token: &str) -> Option<String>;
    /// PARITY: `GitHubSource._find_repo_root_skill`.
    fn find_repo_root_skill(&self, repo: &str) -> Option<String>;
    /// Repo-root directory names for the fallback scan
    /// (upstream `_get_json(.../contents/)` filtered to `type == "dir"`).
    fn list_root_dirs(&self, repo: &str) -> Option<Vec<String>>;
}

/// PARITY: `SkillsShSource`.
pub struct SkillsShSource {
    github: Arc<dyn GitHubBackend>,
}

impl SkillsShSource {
    /// Upstream `__init__(auth)` wires `GitHubSource(auth)`; the auth half
    /// lives in the future github port, so this takes the backend directly.
    pub fn new(github: Arc<dyn GitHubBackend>) -> Self {
        Self { github }
    }

    /// PARITY: `trust_level_for` (normalizes, then delegates to GitHub).
    pub fn trust_level_for(&self, identifier: &str) -> String {
        self.github
            .trust_level_for(&normalize_identifier(identifier))
    }

    fn make_meta(
        &self,
        canonical: &str,
        name: &str,
        description: &str,
        path: &str,
        extra: BTreeMap<String, Value>,
    ) -> SkillMeta {
        SkillMeta {
            name: name.to_string(),
            description: description.to_string(),
            source: "skills.sh".to_string(),
            identifier: wrap_identifier(canonical),
            trust_level: self.github.trust_level_for(canonical),
            repo: Some(canonical.split('/').take(2).collect::<Vec<_>>().join("/")),
            path: Some(path.to_string()),
            tags: Vec::new(),
            extra,
        }
    }

    /// PARITY: `search`.
    pub fn search(&self, query: &str, limit: usize) -> Vec<SkillMeta> {
        if query.trim().is_empty() {
            return self.sitemap_catalog(limit);
        }
        let cache_key = format!("skills_sh_search_{query}|{limit}");
        if let Some(cached) = cached_metas(&cache_key) {
            return cached.into_iter().take(limit).collect();
        }
        let url = format!(
            "{SEARCH_URL}?q={}&limit={limit}",
            percent_encode(query)
        );
        let data = hub_get_json(&url, 20);
        let Some(data) = data else {
            return Vec::new();
        };
        let items: Vec<Value> = match data.as_object().and_then(|o| o.get("skills")) {
            Some(Value::Array(arr)) => arr.clone(),
            _ => return Vec::new(),
        };
        let mut results = Vec::new();
        for item in items.iter().take(limit) {
            if let Some(m) = self.meta_from_search_item(item) {
                results.push(m);
            }
        }
        cache_metas(&cache_key, &results);
        results
    }

    /// PARITY: `_meta_from_search_item`.
    pub fn meta_from_search_item(&self, item: &Value) -> Option<SkillMeta> {
        let obj = item.as_object()?;
        let mut canonical = obj
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        if canonical.matches('/').count() < 2 {
            let repo = obj.get("source").and_then(Value::as_str)?;
            let skill_path = obj.get("skillId").and_then(Value::as_str)?;
            if repo.is_empty() || skill_path.is_empty() {
                return None;
            }
            canonical = format!("{repo}/{skill_path}");
        }
        let (repo, skill_path) = split_repo_id(&canonical)?;
        let installs = obj.get("installs").cloned().unwrap_or(Value::Null);
        let installs_label = match &installs {
            Value::Number(n) if n.is_i64() => {
                format!(" · {} installs", format_with_commas_i64(n.as_i64()?))
            }
            Value::Number(n) if n.is_u64() => {
                format!(" · {} installs", format_with_commas_u64(n.as_u64()?))
            }
            _ => String::new(),
        };
        let name = match obj.get("name").and_then(Value::as_str) {
            Some(s) if !s.is_empty() => s.to_string(),
            _ => skill_path.rsplit('/').next().unwrap_or(&skill_path).to_string(),
        };
        let mut extra = BTreeMap::new();
        extra.insert("installs".to_string(), installs);
        for (k, v) in urls_for(&canonical, &repo) {
            extra.insert(k, v);
        }
        Some(self.make_meta(
            &canonical,
            &name,
            &format!("Indexed by skills.sh from {repo}{installs_label}"),
            &skill_path,
            extra,
        ))
    }

    /// PARITY: `fetch`.
    pub fn fetch(&self, identifier: &str) -> Option<SkillBundle> {
        let canonical = normalize_identifier(identifier);
        let detail = self.fetch_detail_page(&canonical);
        for candidate in candidate_identifiers(&canonical) {
            if let Some(bundle) = self.relabel_fetch(&candidate, &canonical, detail.as_ref()) {
                return Some(bundle);
            }
        }
        let discovered = self.discover_identifier(&canonical, detail.as_ref())?;
        self.relabel_fetch(&discovered, &canonical, detail.as_ref())
    }

    fn relabel_fetch(
        &self,
        github_id: &str,
        canonical: &str,
        detail: Option<&DetailPage>,
    ) -> Option<SkillBundle> {
        let mut bundle = self.github.fetch(github_id)?;
        bundle.source = "skills.sh".to_string();
        bundle.identifier = wrap_identifier(canonical);
        if bundle.name == "skills" {
            let slug = canonical
                .trim_end_matches('/')
                .rsplit('/')
                .next()
                .unwrap_or(&bundle.name)
                .to_string();
            bundle.name = slug;
        }
        for (k, v) in detail_to_metadata(canonical, detail) {
            bundle.metadata.insert(k, v);
        }
        Some(bundle)
    }

    /// PARITY: `inspect`.
    pub fn inspect(&self, identifier: &str) -> Option<SkillMeta> {
        let canonical = normalize_identifier(identifier);
        let detail = self.fetch_detail_page(&canonical);
        let meta = self.resolve_github_meta(&canonical, detail.as_ref())?;
        Some(self.finalize_inspect_meta(meta, &canonical, detail.as_ref()))
    }

    /// PARITY: `_sitemap_catalog`.
    pub fn sitemap_catalog(&self, limit: usize) -> Vec<SkillMeta> {
        self.sitemap_catalog_with_sleep(limit, &|secs| std::thread::sleep(Duration::from_secs(secs)))
    }

    /// Same as `sitemap_catalog` with injectable sleep (test seam).
    pub fn sitemap_catalog_with_sleep(
        &self,
        limit: usize,
        sleep_fn: &dyn Fn(u64),
    ) -> Vec<SkillMeta> {
        if let Some(cached) = cached_metas(SITEMAP_CACHE_KEY) {
            if limit == 0 {
                return cached;
            }
            return cached.into_iter().take(limit).collect();
        }
        let headers = sitemap_headers();
        let xml = |url: &str, timeout: u64| -> Option<String> {
            let (status, body) = guarded_get(url, timeout, &headers)?;
            if status == 200 {
                Some(body)
            } else {
                None
            }
        };
        let index_xml = xml(SITEMAP_INDEX_URL, 20);
        let skill_sitemap_urls = parse_sitemap_index_xml(index_xml.as_deref().unwrap_or(""));
        if skill_sitemap_urls.is_empty() {
            return self.featured_skills(limit);
        }
        let mut seen = HashSet::new();
        let mut results = Vec::new();
        let mut partial = false;
        for sitemap_url in &skill_sitemap_urls {
            let mut fetched: Option<String> = None;
            for attempt in 1..=CATALOG_PAGE_RETRIES {
                let attempt_xml = xml(sitemap_url, 30);
                if attempt_xml.is_some() || attempt == CATALOG_PAGE_RETRIES {
                    fetched = attempt_xml;
                    break;
                }
                let wait = std::cmp::min(1u64 << attempt, 8);
                sleep_fn(wait);
            }
            let Some(shard) = fetched else {
                partial = true;
                continue;
            };
            for canonical in parse_sitemap_skill_ids(&shard) {
                if !seen.insert(canonical.clone()) {
                    continue;
                }
                let parts: Vec<&str> = canonical.split('/').collect();
                if parts.len() < 3 {
                    continue;
                }
                let repo = format!("{}/{}", parts[0], parts[1]);
                let skill = parts[2].to_string();
                let mut extra = BTreeMap::new();
                extra.insert(
                    "detail_url".to_string(),
                    Value::String(format!("{BASE_URL}/{canonical}")),
                );
                extra.insert(
                    "repo_url".to_string(),
                    Value::String(format!("https://github.com/{repo}")),
                );
                results.push(self.make_meta(
                    &canonical,
                    &skill,
                    &format!("Indexed by skills.sh from {repo}"),
                    &skill,
                    extra,
                ));
            }
        }
        if results.is_empty() {
            return self.featured_skills(limit);
        }
        if !partial {
            cache_metas(SITEMAP_CACHE_KEY, &results);
        }
        if limit == 0 {
            results
        } else {
            results.into_iter().take(limit).collect()
        }
    }

    /// PARITY: `_featured_skills`.
    pub fn featured_skills(&self, limit: usize) -> Vec<SkillMeta> {
        if let Some(cached) = cached_metas(FEATURED_CACHE_KEY) {
            return cached.into_iter().take(limit).collect();
        }
        let Some(html) = hub_get_text(BASE_URL, 20) else {
            return Vec::new();
        };
        let mut seen = HashSet::new();
        let mut results = Vec::new();
        for canonical in parse_featured_canonicals(&html) {
            if !seen.insert(canonical.clone()) {
                continue;
            }
            let Some((repo, skill_path)) = split_repo_id(&canonical) else {
                continue;
            };
            let name = skill_path
                .rsplit('/')
                .next()
                .unwrap_or(&skill_path)
                .to_string();
            results.push(self.make_meta(
                &canonical,
                &name,
                &format!("Featured on skills.sh from {repo}"),
                &skill_path,
                BTreeMap::new(),
            ));
            if results.len() >= limit {
                break;
            }
        }
        cache_metas(FEATURED_CACHE_KEY, &results);
        results
    }

    fn fetch_detail_page(&self, identifier: &str) -> Option<DetailPage> {
        let key = format!("skills_sh_detail_{identifier}");
        if let Some(cached) = cached_detail(&key) {
            return Some(cached);
        }
        let url = format!("{BASE_URL}/{identifier}");
        let html = hub_get_text(&url, 20)?;
        let parsed = parse_detail_page(identifier, &html)?;
        cache_detail(&key, &parsed);
        Some(parsed)
    }

    fn discover_identifier(
        &self,
        identifier: &str,
        detail: Option<&DetailPage>,
    ) -> Option<String> {
        let (default_repo, skill_path) = split_repo_id(identifier)?;
        let repo = detail
            .map(|d| d.repo.clone())
            .unwrap_or(default_repo);
        let skill_token = skill_path
            .rsplit('/')
            .next()
            .unwrap_or(&skill_path)
            .to_string();
        let mut tokens = vec![skill_token.clone()];
        if let Some(d) = detail {
            tokens.push(d.install_skill.clone());
            tokens.extend(d.page_title.clone());
            tokens.extend(d.body_title.clone());
        }
        let match_in = |base_path: &str| -> Option<String> {
            let skills = self.github.list_skills_in_repo(&repo, base_path);
            skills
                .into_iter()
                .find(|m| matches_skill_tokens(m, &tokens))
                .map(|m| m.identifier.clone())
        };
        for base in STANDARD_BASE_PATHS {
            if let Some(found) = match_in(base) {
                return Some(found);
            }
        }
        if let Some(found) = self.github.find_skill_in_repo_tree(&repo, &skill_token) {
            return Some(found);
        }
        if let Some(found) = self.github.find_repo_root_skill(&repo) {
            return Some(found);
        }
        let root_dirs = self.github.list_root_dirs(&repo)?;
        for dir_name in root_dirs {
            if dir_name.starts_with('.') || dir_name.starts_with('_') {
                continue;
            }
            if matches!(dir_name.as_str(), "skills" | ".agents" | ".claude") {
                continue;
            }
            if let Some(meta) = self
                .github
                .inspect(&format!("{repo}/{dir_name}/{skill_token}"))
            {
                return Some(meta.identifier);
            }
            if let Some(found) = match_in(&format!("{dir_name}/")) {
                return Some(found);
            }
        }
        None
    }

    fn resolve_github_meta(
        &self,
        identifier: &str,
        detail: Option<&DetailPage>,
    ) -> Option<SkillMeta> {
        for candidate in candidate_identifiers(identifier) {
            if let Some(meta) = self.github.inspect(&candidate) {
                return Some(meta);
            }
        }
        let resolved = self.discover_identifier(identifier, detail)?;
        self.github.inspect(&resolved)
    }

    fn finalize_inspect_meta(
        &self,
        mut meta: SkillMeta,
        canonical: &str,
        detail: Option<&DetailPage>,
    ) -> SkillMeta {
        meta.source = "skills.sh".to_string();
        meta.identifier = wrap_identifier(canonical);
        meta.trust_level = self.trust_level_for(canonical);
        for (k, v) in detail_to_metadata(canonical, detail) {
            meta.extra.insert(k, v);
        }
        if let Some(d) = detail {
            if let Some(summary) = &d.body_summary {
                if !summary.is_empty() {
                    meta.description = summary.clone();
                } else if !meta.description.is_empty() {
                    if let Some(weekly) = &d.weekly_installs {
                        if !weekly.is_empty() {
                            meta.description =
                                format!("{} · {weekly} weekly installs on skills.sh", meta.description);
                        }
                    }
                }
            } else if !meta.description.is_empty() {
                if let Some(weekly) = &d.weekly_installs {
                    if !weekly.is_empty() {
                        meta.description =
                            format!("{} · {weekly} weekly installs on skills.sh", meta.description);
                    }
                }
            }
        }
        meta
    }
}
