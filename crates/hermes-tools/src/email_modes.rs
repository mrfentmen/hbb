//! Email modes A/B/C helpers + anti-phishing verification-link extraction.
//!
//! PARITY: `optional-skills/security/unbroker/scripts/email_modes.py` @ a6d60ed
//! (76 LOC).
//!
//! Mode A (default): render a ready-to-send draft to disk; the operator sends
//! it. Mode B/C: the agent SENDS via a Hermes email mechanism and READS the
//! reply to resolve the verification link with `extract_verification_link`.
//! Those transports are driven by the agent through native tools; this module
//! stays network-free exactly like upstream.
//!
//! DOCUMENTED DIVERGENCES:
//! - Upstream `render_draft` / `render_request_draft` render the body via
//!   `legal.render_optout_email` / `legal.render_request` (template files
//!   under the skill `templates/` tree) and default `out_dir` to
//!   `paths.data_dir() / "drafts"`. Neither `legal` nor `paths` is ported in
//!   this crate yet, so this module takes the already-rendered `body: &str`
//!   from the caller and requires an explicit `out_dir`. Filename selection
//!   (`{id}.txt` / `{id}-{kind}.txt`) and the `mkdir -p` + write + return-path
//!   behavior are 1:1. Once the `legal`/`paths` ports land, thin wrappers can
//!   restore the exact upstream signatures without changing this file's logic.
//! - Upstream takes `broker: dict` with nested `optout.url` / `search.url`.
//!   Here the two URLs are carried on [`BrokerUrls`]; missing/empty URLs
//!   behave exactly like a missing dict key (no domain boost).
//! - Upstream keeps `domain` unlowercased and tests `domain in low` where
//!   `low` is the lowercased link. This port mirrors that exactly (an
//!   uppercase broker domain never matches), rather than "fixing" it.
//! - `str.replace("www.", "")` removes every occurrence upstream; Rust
//!   `str::replace` does the same, so `www.` handling is identical.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use regex::Regex;

/// Substrings that mark a URL as opt-out/verification-scoped.
///
/// PARITY: `_VERIFY_HINTS`.
pub const VERIFY_HINTS: &[&str] = &[
    "opt",
    "remov",
    "verif",
    "confirm",
    "unsubscrib",
    "suppress",
    "delete",
    "privacy",
];

/// Minimal broker URL view needed for link scoring.
///
/// PARITY: `(broker.get("optout") or {}).get("url")` and
/// `(broker.get("search") or {}).get("url")`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BrokerUrls {
    /// `broker["optout"]["url"]` when present.
    pub optout_url: Option<String>,
    /// `broker["search"]["url"]` when present.
    pub search_url: Option<String>,
}

impl BrokerUrls {
    /// Build from optional URL strings.
    pub fn new(optout_url: Option<&str>, search_url: Option<&str>) -> Self {
        Self {
            optout_url: optout_url.map(str::to_string),
            search_url: search_url.map(str::to_string),
        }
    }
}

static LINK_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"https?://[^\s"'<>)\]]+"#).expect("email_modes link regex")
});

static DOMAIN_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"https?://([^/]+)").expect("email_modes domain regex"));

/// Extract the broker host used for the anti-phishing domain boost.
///
/// PARITY: `re.search(r"https?://([^/]+)", url)` on the optout URL with
/// fallback to the search URL, then `.replace("www.", "")`. Empty when no
/// URL matches. `None` broker behaves like upstream `broker=None`.
pub fn broker_domain(broker: Option<&BrokerUrls>) -> String {
    let url = broker
        .and_then(|b| {
            b.optout_url
                .as_deref()
                .filter(|u| !u.is_empty())
                .or_else(|| b.search_url.as_deref().filter(|u| !u.is_empty()))
        })
        .unwrap_or("");
    match DOMAIN_RE.captures(url).and_then(|c| c.get(1)) {
        Some(m) => m.as_str().replace("www.", ""),
        None => String::new(),
    }
}

/// Return the most likely opt-out/verification link from an email body.
///
/// PARITY: `extract_verification_link`. A link scores +2 for containing an
/// opt-out hint and +3 for containing the broker domain; arbitrary links
/// score 0 and are ignored (`best_score` starts at 0 with strict `>`).
/// First link wins ties. `None` when no link scores above 0.
pub fn extract_verification_link(
    email_body: &str,
    broker: Option<&BrokerUrls>,
) -> Option<String> {
    let mut candidates: Vec<&str> = LINK_RE
        .find_iter(email_body)
        .map(|m| m.as_str())
        .collect();
    if candidates.is_empty() {
        return None;
    }
    // Keep upstream iteration order (first max wins via strict `>`).
    let domain = broker_domain(broker);
    let mut best_score = 0;
    let mut best_link: Option<String> = None;
    for link in candidates.drain(..) {
        let low = link.to_lowercase();
        let mut score = 0;
        if VERIFY_HINTS.iter().any(|h| low.contains(h)) {
            score += 2;
        }
        if !domain.is_empty() && low.contains(domain.as_str()) {
            score += 3;
        }
        if score > best_score {
            best_score = score;
            best_link = Some(link.to_string());
        }
    }
    best_link
}

/// Select the draft filename for a broker id and request kind.
///
/// PARITY: `render_draft` writes `f"{id}.txt"`; `render_request_draft`
/// writes `f"{id}{suffix}.txt"` with `suffix = ""` for `"generic"` and
/// `f"-{kind}"` otherwise (unknown kinds still suffix; only the template
/// falls back to generic upstream). `None` id behaves like a missing dict
/// key (`"broker"`).
pub fn draft_filename(broker_id: Option<&str>, kind: &str) -> String {
    let id = broker_id.unwrap_or("broker");
    if kind == "generic" {
        format!("{id}.txt")
    } else {
        format!("{id}-{kind}.txt")
    }
}

/// Join a drafts directory onto an explicit data dir.
///
/// The caller supplies `data_dir` (the `paths.data_dir()` port when it
/// lands); this keeps env reads out of this module. Upstream default is
/// `paths.data_dir() / "drafts"`.
pub fn drafts_subdir(data_dir: &Path) -> PathBuf {
    data_dir.join("drafts")
}

/// Write an already-rendered draft body to `out_dir/filename`.
///
/// PARITY: `out_dir.mkdir(parents=True, exist_ok=True)` then
/// `write_text(body)` and return the path. Real filesystem I/O; errors
/// propagate, never swallowed.
pub fn write_draft(out_dir: &Path, filename: &str, body: &str) -> io::Result<PathBuf> {
    std::fs::create_dir_all(out_dir)?;
    let fp = out_dir.join(filename);
    std::fs::write(&fp, body.as_bytes())?;
    Ok(fp)
}
