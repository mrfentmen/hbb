//! Parse `wrangler deploy --temporary` output into structured facts.
//!
//! Ported from
//! `optional-skills/web-development/cloudflare-temporary-deploy/scripts/parse_deploy_output.py`
//! @ a6d60ed (122 LOC, stdlib only).
//!
//! Upstream reads wrangler's stdout/stderr from stdin and extracts the live
//! `workers.dev` URL, the claim URL, the temporary account name/state, the
//! claim window, and whether a deploy happened. This module ports the pure
//! `parse()` function; stdin/argv handling stays with the caller (the
//! [`exit_code`] helper mirrors `main()`'s `0 if live_url else 1` rule).
//!
//! DOCUMENTED DIVERGENCES:
//! - Python `re.IGNORECASE` uses full Unicode case folding; the Rust `regex`
//!   crate uses Unicode simple case folding. Every upstream fixture is ASCII,
//!   where the two agree.
//! - Python returns a `dict` with `None` slots; here that is [`DeployFacts`]
//!   with `Option` fields and identical JSON key names via [`DeployFacts::to_json`].

use std::sync::LazyLock;

use regex::Regex;
use serde_json::{Map, Value};

static LIVE_URL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"https://[A-Za-z0-9._-]+\.workers\.dev\S*").expect("live URL regex")
});
static CLAIM_URL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)https://\S*claim\S*claimToken=\S+").expect("claim URL regex")
});
static ACCOUNT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)Account:\s*(?P<name>.+?)\s*\((?P<state>created|reused)\)")
        .expect("account regex")
});
static CLAIM_WITHIN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)Claim within:\s*(?P<minutes>\d+)\s*minutes?").expect("claim window regex")
});
static DEPLOYED: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?im)^\s*(Deployed|Uploaded)\b").expect("deployed regex")
});

/// Structured facts extracted from one `wrangler deploy --temporary` log.
///
/// JSON key names match the upstream `parse()` dict exactly.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeployFacts {
    pub live_url: Option<String>,
    pub claim_url: Option<String>,
    pub account: Option<String>,
    pub account_state: Option<String>,
    pub expires_minutes: Option<u32>,
    pub deployed: bool,
}

impl DeployFacts {
    /// Encode exactly like upstream `json.dumps(parse(text), indent=2)` keys.
    pub fn to_json(&self) -> Value {
        let mut map = Map::with_capacity(6);
        map.insert(
            "live_url".to_string(),
            self.live_url.clone().map_or(Value::Null, Value::String),
        );
        map.insert(
            "claim_url".to_string(),
            self.claim_url.clone().map_or(Value::Null, Value::String),
        );
        map.insert(
            "account".to_string(),
            self.account.clone().map_or(Value::Null, Value::String),
        );
        map.insert(
            "account_state".to_string(),
            self.account_state
                .clone()
                .map_or(Value::Null, Value::String),
        );
        map.insert(
            "expires_minutes".to_string(),
            self.expires_minutes
                .map_or(Value::Null, |m| Value::Number(m.into())),
        );
        map.insert("deployed".to_string(), Value::Bool(self.deployed));
        Value::Object(map)
    }

    /// Pretty form of [`DeployFacts::to_json`], mirroring `indent=2`.
    pub fn to_pretty_json(&self) -> String {
        serde_json::to_string_pretty(&self.to_json()).expect("facts are JSON-encodable")
    }
}

/// Strip log punctuation clinging to a matched URL (`.,);]`), like upstream `_first`.
fn first_match(re: &Regex, text: &str) -> Option<String> {
    re.find(text).map(|m| {
        m.as_str()
            .trim_end_matches(|c| matches!(c, '.' | ',' | ')' | ';' | ']'))
            .to_string()
    })
}

/// Extract deploy facts from wrangler output text. Mirrors upstream `parse()`.
pub fn parse(text: &str) -> DeployFacts {
    let account = ACCOUNT.captures(text);
    let claim_within = CLAIM_WITHIN.captures(text);
    DeployFacts {
        live_url: first_match(&LIVE_URL, text),
        claim_url: first_match(&CLAIM_URL, text),
        account: account
            .as_ref()
            .map(|c| c["name"].to_string()),
        account_state: account
            .as_ref()
            .map(|c| c["state"].to_ascii_lowercase()),
        expires_minutes: claim_within
            .as_ref()
            .and_then(|c| c["minutes"].parse::<u32>().ok()),
        deployed: DEPLOYED.is_match(text),
    }
}

/// Mirror upstream `main()` exit status: `0` when a live URL was found, else `1`.
pub fn exit_code(facts: &DeployFacts) -> i32 {
    if facts.live_url.is_some() {
        0
    } else {
        1
    }
}
