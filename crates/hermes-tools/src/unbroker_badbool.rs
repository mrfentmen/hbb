//! Pull and parse the Big-Ass Data Broker Opt-Out List (BADBOOL) into broker records.
//!
//! PARITY: `optional-skills/security/unbroker/scripts/badbool.py` @ `a6d60ed`
//! (177 LOC, ported 1:1).
//!
//! BADBOOL (<https://github.com/yaelwrites/Big-Ass-Data-Broker-Opt-Out-List>) is a
//! maintained, frequently-updated markdown list. `refresh` fetches it and parses the
//! "People Search Sites" section into records that merge UNDER the curated DB (curated
//! records always win). Auto-parsed records carry `source="BADBOOL-auto"` and
//! `confidence="auto"` so the agent treats their URLs as best guesses to verify first.
//!
//! `parse` is pure (markdown in, records out) so it is tested offline; `fetch` is
//! the only network call and can be bypassed by passing markdown directly to refresh.

use std::path::Path;
use std::sync::LazyLock;
use std::time::Duration;

use regex::Regex;

/// Default BADBOOL raw markdown URL.
pub const DEFAULT_URL: &str = "https://raw.githubusercontent.com/yaelwrites/Big-Ass-Data-Broker-Opt-Out-List/master/README.md";

/// User-Agent sent on BADBOOL fetches.
pub const USER_AGENT: &str = "Mozilla/5.0 (compatible; unbroker/1.0; data opt-out)";

/// BADBOOL's People Search section lists ~47 entries; far fewer means the
/// upstream layout moved and the caller should check the parser.
pub const MIN_EXPECTED: usize = 20;

/// BADBOOL legend symbols.
pub const SYMBOL_CRUCIAL: char = '\u{1F490}'; // 💐
pub const SYMBOL_HIGH: char = '\u{2620}'; // ☠
pub const SYMBOL_GOV_ID: char = '\u{1F3AB}'; // 🎫
pub const SYMBOL_PHONE: char = '\u{1F4DE}'; // 📞
pub const SYMBOL_PAYMENT: char = '\u{1F4B0}'; // 💰

static LINK_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\[([^\]]+)\]\(([^)]+)\)").expect("bad LINK_RE"));
static OPTOUT_HINT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)opt[\- ]?out|optout|removal|remove|suppress|control-privacy|delete")
        .expect("bad OPTOUT_HINT")
});
static FIND_HINT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)find|your information|search|look ?up|look for").expect("bad FIND_HINT")
});
static SUFFIX_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\.(com|org|info)\b").expect("bad SUFFIX_RE"));
static WS_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s+").expect("bad WS_RE"));

/// Typed BADBOOL fetch / IO failures. Upstream raises; Rust returns these.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum BadboolError {
    /// HTTP fetch failed (transport, status, or client build).
    #[error("fetch failed: {0}")]
    Fetch(String),
    /// Cache directory creation / file write / rename failed.
    #[error("io failed: {0}")]
    Io(String),
    /// Record JSON serialization failed.
    #[error("json failed: {0}")]
    Json(String),
}

/// Legend flags decoded from a `###` heading.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BrokerFlags {
    pub crucial: bool,
    pub high: bool,
    pub gov_id: bool,
    pub phone: bool,
    pub payment: bool,
}

/// One markdown link.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrokerLink {
    pub text: String,
    pub url: String,
}

/// Search half of a broker record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrokerSearch {
    pub method: String,
    pub url: Option<String>,
    pub fetch: String,
    pub match_signal: String,
    pub by: Vec<String>,
}

/// `requires` half of the opt-out block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrokerRequires {
    pub gov_id: bool,
    pub phone_voice: bool,
    pub payment: bool,
    pub email_verification: bool,
    pub captcha: bool,
    pub account: bool,
    pub phone_callback: bool,
}

/// Opt-out half of a broker record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrokerOptout {
    pub method: String,
    pub url: Option<String>,
    pub email: Option<String>,
    pub requires: BrokerRequires,
    pub inputs: Vec<String>,
    pub notes: String,
    pub links: Vec<BrokerLink>,
    pub est_processing_days: u32,
}

/// One auto-parsed BADBOOL broker record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrokerRecord {
    pub id: String,
    pub name: String,
    pub category: String,
    pub priority: String,
    pub jurisdictions: Vec<String>,
    pub search: BrokerSearch,
    pub optout: BrokerOptout,
    pub source: String,
    pub confidence: String,
    pub last_verified: Option<String>,
}

/// Outcome of [`refresh`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefreshOutcome {
    pub parsed: usize,
    pub cache_path: String,
    pub source_url: String,
    pub warning: Option<String>,
}

/// Drop a trailing `.com`/`.org`/`.info` on the displayed name so
/// `"FastPeopleSearch.com"` matches the curated id `"fastpeoplesearch"`;
/// keep `.net`/`.id` so distinct sites differ.
pub fn slug(name: &str) -> String {
    let stripped = SUFFIX_RE.replace_all(name.trim(), "");
    stripped
        .to_lowercase()
        .chars()
        .filter(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        .collect()
}

/// Split legend symbols out of a `###` heading.
///
/// Returns the display name plus the decoded flags.
pub fn heading_flags(heading: &str) -> (String, BrokerFlags) {
    let flags = BrokerFlags {
        crucial: heading.contains(SYMBOL_CRUCIAL),
        high: heading.contains(SYMBOL_HIGH),
        gov_id: heading.contains(SYMBOL_GOV_ID),
        phone: heading.contains(SYMBOL_PHONE),
        payment: heading.contains(SYMBOL_PAYMENT),
    };
    let mut name = heading.to_string();
    for sym in [
        SYMBOL_CRUCIAL,
        SYMBOL_HIGH,
        SYMBOL_GOV_ID,
        SYMBOL_PHONE,
        SYMBOL_PAYMENT,
    ] {
        name = name.replace(sym, "");
    }
    name = name.replace('\u{FE0F}', "");
    (name.trim().to_string(), flags)
}

/// Map legend flags to a priority bucket.
pub fn priority(flags: &BrokerFlags) -> &'static str {
    if flags.crucial {
        "crucial"
    } else if flags.high {
        "high"
    } else {
        "standard"
    }
}

fn pick(links: &[(String, String)], hint: &Regex) -> Option<String> {
    for (_, url) in links {
        if hint.is_match(url) {
            return Some(url.clone());
        }
    }
    for (text, url) in links {
        if hint.is_match(text) {
            return Some(url.clone());
        }
    }
    None
}

fn clean(text: &str) -> String {
    WS_RE
        .replace_all(text, " ")
        .trim()
        .chars()
        .take(600)
        .collect()
}

fn build(name: &str, flags: &BrokerFlags, body: &str) -> BrokerRecord {
    let links: Vec<(String, String)> = LINK_RE
        .captures_iter(body)
        .map(|c| (c[1].to_string(), c[2].to_string()))
        .collect();
    let web: Vec<(String, String)> = links
        .iter()
        .filter(|(_, u)| u.to_lowercase().starts_with("http"))
        .cloned()
        .collect();
    let mailtos: Vec<String> = links
        .iter()
        .filter_map(|(_, u)| {
            if u.to_lowercase().starts_with("mailto:") {
                Some(u[7..].to_string())
            } else {
                None
            }
        })
        .collect();
    let optout_url = pick(&web, &OPTOUT_HINT);
    let search_url = pick(&web, &FIND_HINT).or_else(|| web.first().map(|(_, u)| u.clone()));

    let method = if flags.phone {
        "phone"
    } else if optout_url.is_some() {
        "web_form"
    } else if !mailtos.is_empty() {
        "email"
    } else {
        "manual"
    };

    BrokerRecord {
        id: slug(name),
        name: name.to_string(),
        category: "people_search".to_string(),
        priority: priority(flags).to_string(),
        jurisdictions: vec!["US".to_string()],
        search: BrokerSearch {
            method: "url_pattern".to_string(),
            url: search_url,
            fetch: "browser".to_string(),
            match_signal: "result".to_string(),
            by: vec![
                "name".to_string(),
                "phone".to_string(),
                "address".to_string(),
            ],
        },
        optout: BrokerOptout {
            method: method.to_string(),
            url: optout_url,
            email: mailtos.into_iter().next(),
            requires: BrokerRequires {
                gov_id: flags.gov_id,
                phone_voice: flags.phone,
                payment: flags.payment,
                email_verification: false,
                captcha: false,
                account: false,
                phone_callback: false,
            },
            inputs: vec!["full_name".to_string(), "contact_email".to_string()],
            notes: clean(body),
            links: links
                .into_iter()
                .map(|(text, url)| BrokerLink { text, url })
                .collect(),
            est_processing_days: 14,
        },
        source: "BADBOOL-auto".to_string(),
        confidence: "auto".to_string(),
        last_verified: None,
    }
}

/// Parse the 'People Search Sites' section of BADBOOL into broker records.
pub fn parse(markdown: &str) -> Vec<BrokerRecord> {
    let mut records: Vec<BrokerRecord> = Vec::new();
    let mut in_people = false;
    let mut heading: Option<String> = None;
    let mut body: Vec<String> = Vec::new();

    let mut flush = |heading: &mut Option<String>, body: &mut Vec<String>| {
        if let Some(h) = heading.take() {
            let (name, flags) = heading_flags(&h);
            if !name.is_empty() {
                let joined = body.join("\n");
                records.push(build(&name, &flags, joined.trim()));
            }
        }
        body.clear();
    };

    for line in markdown.lines() {
        if line.starts_with("## ") {
            flush(&mut heading, &mut body);
            in_people = line[3..].trim().to_lowercase().starts_with("people search");
            continue;
        }
        if !in_people {
            continue;
        }
        if line.starts_with("### ") {
            flush(&mut heading, &mut body);
            heading = Some(line[4..].trim().to_string());
        } else if heading.is_some() {
            body.push(line.to_string());
        }
    }
    flush(&mut heading, &mut body);
    records
}

/// Fetch BADBOOL markdown with the unbroker User-Agent.
///
/// `timeout` bounds the whole request; the body is decoded as UTF-8 with
/// replacement exactly like upstream's `errors="replace"`.
pub fn fetch(url: &str, timeout: Duration) -> Result<String, BadboolError> {
    let client = reqwest::blocking::Client::builder()
        .timeout(timeout)
        .user_agent(USER_AGENT)
        .build()
        .map_err(|e| BadboolError::Fetch(first_line(&e.to_string())))?;
    let response = client
        .get(url)
        .send()
        .map_err(|e| BadboolError::Fetch(map_reqwest(&e)))?;
    let response = response
        .error_for_status()
        .map_err(|e| BadboolError::Fetch(first_line(&e.to_string())))?;
    let bytes = response
        .bytes()
        .map_err(|e| BadboolError::Fetch(first_line(&e.to_string())))?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

fn first_line(message: &str) -> String {
    let first = message.lines().next().unwrap_or("request failed");
    let cut = first.chars().take(200).collect::<String>();
    let cut = cut.trim();
    if cut.is_empty() {
        "request failed".to_string()
    } else {
        cut.to_string()
    }
}

fn map_reqwest(error: &reqwest::Error) -> String {
    if error.is_timeout() {
        return "request timed out".to_string();
    }
    if error.is_connect() {
        return "connection failed".to_string();
    }
    first_line(&error.to_string())
}

fn record_to_json(record: &BrokerRecord) -> serde_json::Value {
    serde_json::json!({
        "id": record.id,
        "name": record.name,
        "category": record.category,
        "priority": record.priority,
        "jurisdictions": record.jurisdictions,
        "search": {
            "method": record.search.method,
            "url": record.search.url,
            "fetch": record.search.fetch,
            "match_signal": record.search.match_signal,
            "by": record.search.by,
        },
        "optout": {
            "method": record.optout.method,
            "url": record.optout.url,
            "email": record.optout.email,
            "requires": {
                "gov_id": record.optout.requires.gov_id,
                "phone_voice": record.optout.requires.phone_voice,
                "payment": record.optout.requires.payment,
                "email_verification": record.optout.requires.email_verification,
                "captcha": record.optout.requires.captcha,
                "account": record.optout.requires.account,
                "phone_callback": record.optout.requires.phone_callback,
            },
            "inputs": record.optout.inputs,
            "notes": record.optout.notes,
            "links": record.optout.links.iter().map(|l| serde_json::json!({"text": l.text, "url": l.url})).collect::<Vec<_>>(),
            "est_processing_days": record.optout.est_processing_days,
        },
        "source": record.source,
        "confidence": record.confidence,
        "last_verified": record.last_verified,
    })
}

fn write_json_cache(path: &Path, records: &[BrokerRecord]) -> Result<(), BadboolError> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)
                .map_err(|e| BadboolError::Io(format!("{:?}", e.kind())))?;
        }
    }
    let values: Vec<serde_json::Value> = records.iter().map(record_to_json).collect();
    let mut text = serde_json::to_string_pretty(&values)
        .map_err(|e| BadboolError::Json(e.to_string()))?;
    text.push('\n');
    let file_name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "badbool.json".to_string());
    let tmp = path.with_file_name(format!("{file_name}.tmp"));
    std::fs::write(&tmp, text.as_bytes())
        .map_err(|e| BadboolError::Io(format!("{:?}", e.kind())))?;
    std::fs::rename(&tmp, path).map_err(|e| BadboolError::Io(format!("{:?}", e.kind())))?;
    Ok(())
}

/// Fetch (or accept) BADBOOL markdown, parse it, and write the snapshot cache.
///
/// Pass `markdown` to bypass the network (the offline-tested path);
/// otherwise `url` is fetched with a 30s timeout. Mirrors upstream's
/// `{parsed, cache_path, source_url[, warning]}` dict.
pub fn refresh(
    cache_path: &Path,
    url: &str,
    markdown: Option<&str>,
) -> Result<RefreshOutcome, BadboolError> {
    let md = match markdown {
        Some(text) => text.to_string(),
        None => fetch(url, Duration::from_secs(30))?,
    };
    let records = parse(&md);
    write_json_cache(cache_path, &records)?;
    let warning = if records.len() < MIN_EXPECTED {
        Some(format!(
            "only {} parsed (expected >{}); BADBOOL's 'People Search Sites' section may have moved/reorganized - check the parser",
            records.len(),
            MIN_EXPECTED
        ))
    } else {
        None
    };
    Ok(RefreshOutcome {
        parsed: records.len(),
        cache_path: cache_path.to_string_lossy().into_owned(),
        source_url: url.to_string(),
        warning,
    })
}
