//! Polymarket CLI helper — query prediction market data.
//!
//! PARITY: optional-skills/finance/polymarket/scripts/polymarket.py @ a6d60ed
//! (284 LOC, ported 1:1).
//!
//! Pure formatting, URL building, response rendering, and CLI dispatch live
//! here so tests exercise them without the network. [`fetch_json`] performs
//! the real GET (blocking `reqwest` with `hermes-agent/1.0` and a 15s
//! timeout), mirroring upstream `_get`.
//!
//! DOCUMENTED DIVERGENCES:
//! - Upstream `_get` prints `HTTP {code}: {reason}` / `Connection error:
//!   {reason}` to stderr and `sys.exit(1)`. Here those become
//!   [`PolymarketError::Http`] / [`PolymarketError::Connection`] with the
//!   same message text; the caller decides how to exit.
//! - Upstream `_print_market` / `cmd_*` print directly. Here every renderer
//!   returns the same text as a `String` (`render_*`); printing is the
//!   caller's one line.
//! - Upstream crashes (KeyError/ValueError/Traceback) on malformed payloads
//!   and bad `--limit`/`--fidelity` values. Here malformed scalar fields fall
//!   back to `?`/`None`/`0`-equivalents and bad flag values return `Err`
//!   instead of panicking; valid payloads render byte-for-byte like upstream.
//! - Timestamps use `chrono::Utc` (already a workspace dependency) with the
//!   same `%Y-%m-%d %H:%M` UTC rendering as upstream
//!   `datetime.fromtimestamp(..., tz=UTC)`.

use std::time::Duration;

use chrono::{TimeZone, Utc};
use serde_json::Value;

/// Gamma (markets/events/search) API base.
pub const GAMMA: &str = "https://gamma-api.polymarket.com";
/// CLOB (price/book/history) API base.
pub const CLOB: &str = "https://clob.polymarket.com";
/// Data (trades) API base.
pub const DATA: &str = "https://data-api.polymarket.com";
/// User-Agent sent on every GET (mirrors upstream `_get`).
pub const USER_AGENT: &str = "hermes-agent/1.0";
/// GET timeout in seconds (mirrors `urlopen(..., timeout=15)`).
pub const FETCH_TIMEOUT_SECS: u64 = 15;

/// CLI usage text (mirrors the upstream module docstring).
pub const USAGE: &str = "Polymarket CLI helper \u{2014} query prediction market data.\n\nUsage:\n    python3 polymarket.py search \"bitcoin\"\n    python3 polymarket.py trending [--limit 10]\n    python3 polymarket.py market <slug>\n    python3 polymarket.py event <slug>\n    python3 polymarket.py price <token_id>\n    python3 polymarket.py book <token_id>\n    python3 polymarket.py history <condition_id> [--interval all] [--fidelity 50]\n    python3 polymarket.py trades [--limit 10] [--market CONDITION_ID]";

/// Typed fetch failures. Display matches the upstream stderr text.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum PolymarketError {
    /// Upstream `HTTP {code}: {reason}` arm.
    #[error("HTTP {code}: {reason}")]
    Http { code: u16, reason: String },
    /// Upstream `Connection error: {reason}` arm.
    #[error("Connection error: {0}")]
    Connection(String),
    /// Response body was not JSON.
    #[error("JSON error: {0}")]
    Json(String),
}

/// Real GET returning parsed JSON (mirrors upstream `_get`).
pub fn fetch_json(url: &str) -> Result<Value, PolymarketError> {
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(FETCH_TIMEOUT_SECS))
        .build()
        .map_err(|e| PolymarketError::Connection(redact_reqwest(&e.to_string())))?;
    let response = client
        .get(url)
        .header("User-Agent", USER_AGENT)
        .send()
        .map_err(|e| PolymarketError::Connection(map_fetch_error(&e)))?;
    let status = response.status();
    if !status.is_success() {
        return Err(PolymarketError::Http {
            code: status.as_u16(),
            reason: status.canonical_reason().unwrap_or("").to_string(),
        });
    }
    let text = response
        .text()
        .map_err(|e| PolymarketError::Connection(redact_reqwest(&e.to_string())))?;
    serde_json::from_str::<Value>(&text).map_err(|e| PolymarketError::Json(e.to_string()))
}

/// reqwest error text with any embedded URL stripped.
fn redact_reqwest(message: &str) -> String {
    let first = message.lines().next().unwrap_or("request failed");
    let cut = match first.find("http") {
        Some(i) => first[..i].trim_end().to_string(),
        None => first.to_string(),
    };
    let cut = cut.trim();
    if cut.is_empty() {
        return "request failed".to_string();
    }
    cut.chars().take(200).collect()
}

fn map_fetch_error(error: &reqwest::Error) -> String {
    if error.is_timeout() {
        return "timed out".to_string();
    }
    if error.is_connect() {
        return "connection failed".to_string();
    }
    redact_reqwest(&error.to_string())
}

/// Display a JSON scalar the way upstream f-strings would: strings pass
/// through, numbers/bools render plainly, null renders as `None`.
fn value_to_string(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Null => "None".to_string(),
        _ => value.to_string(),
    }
}

/// `obj[key]` as display text, or `default` when the key is missing.
fn field_string(obj: &Value, key: &str, default: &str) -> String {
    match obj.get(key) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::Bool(b)) => b.to_string(),
        Some(Value::Null) | None => default.to_string(),
        Some(other) => other.to_string(),
    }
}

/// Upstream `float(vol)` duck-typing: numbers pass through, strings parse
/// (whitespace-tolerant), bools become 1.0/0.0, everything else is `None`.
fn parse_f64(value: &Value) -> Option<f64> {
    match value {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse::<f64>().ok(),
        Value::Bool(true) => Some(1.0),
        Value::Bool(false) => Some(0.0),
        _ => None,
    }
}

/// Parse double-encoded JSON fields (`outcomePrices`, `outcomes`,
/// `clobTokenIds`). A string is decoded as JSON; a decode failure (or a
/// non-string) yields the original value.
pub fn parse_json_field(value: &Value) -> Value {
    match value {
        Value::String(s) => match serde_json::from_str::<Value>(s) {
            Ok(parsed) => parsed,
            Err(_) => value.clone(),
        },
        _ => value.clone(),
    }
}

/// Format a price string as a percentage (upstream `_fmt_pct`).
pub fn fmt_pct(raw: &str) -> String {
    match raw.trim().parse::<f64>() {
        Ok(f) => format!("{:.1}%", f * 100.0),
        Err(_) => raw.to_string(),
    }
}

/// `_fmt_pct` over a JSON scalar (upstream call sites pass strings, numbers,
/// or the `"?"` default).
pub fn fmt_pct_value(value: &Value) -> String {
    match parse_f64(value) {
        Some(f) => format!("{:.1}%", f * 100.0),
        None => value_to_string(value),
    }
}

/// Format a volume as human-readable (upstream `_fmt_volume`).
pub fn fmt_volume(value: &Value) -> String {
    match parse_f64(value) {
        Some(v) => {
            if v >= 1_000_000.0 {
                format!("${:.1}M", v / 1_000_000.0)
            } else if v >= 1_000.0 {
                format!("${:.1}K", v / 1_000.0)
            } else {
                format!("${:.0}", v)
            }
        }
        None => value_to_string(value),
    }
}

/// `urllib.parse.quote(s)` with the default `safe='/'`: alphanumerics and
/// `-_.~/` pass through, space becomes `%20`, every other byte becomes
/// uppercase `%XX` over the UTF-8 encoding.
pub fn percent_quote(input: &str) -> String {
    let mut out = String::new();
    for &b in input.as_bytes() {
        match b {
            b'A'..=b'Z'
            | b'a'..=b'z'
            | b'0'..=b'9'
            | b'-'
            | b'_'
            | b'.'
            | b'~'
            | b'/' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// `GET {GAMMA}/public-search?q={query}`.
pub fn search_url(query: &str) -> String {
    format!("{GAMMA}/public-search?q={}", percent_quote(query))
}

/// `GET {GAMMA}/events?...` for the trending command.
pub fn trending_url(limit: i64) -> String {
    format!("{GAMMA}/events?limit={limit}&active=true&closed=false&order=volume&ascending=false")
}

/// `GET {GAMMA}/markets?slug={slug}`.
pub fn market_url(slug: &str) -> String {
    format!("{GAMMA}/markets?slug={}", percent_quote(slug))
}

/// `GET {GAMMA}/events?slug={slug}`.
pub fn event_url(slug: &str) -> String {
    format!("{GAMMA}/events?slug={}", percent_quote(slug))
}

/// `GET {CLOB}/price?token_id={id}&side=buy`.
pub fn price_buy_url(token_id: &str) -> String {
    format!("{CLOB}/price?token_id={token_id}&side=buy")
}

/// `GET {CLOB}/midpoint?token_id={id}`.
pub fn price_midpoint_url(token_id: &str) -> String {
    format!("{CLOB}/midpoint?token_id={token_id}")
}

/// `GET {CLOB}/spread?token_id={id}`.
pub fn price_spread_url(token_id: &str) -> String {
    format!("{CLOB}/spread?token_id={token_id}")
}

/// `GET {CLOB}/book?token_id={id}`.
pub fn book_url(token_id: &str) -> String {
    format!("{CLOB}/book?token_id={token_id}")
}

/// `GET {CLOB}/prices-history?market=...&interval=...&fidelity=...`.
pub fn history_url(condition_id: &str, interval: &str, fidelity: i64) -> String {
    format!("{CLOB}/prices-history?market={condition_id}&interval={interval}&fidelity={fidelity}")
}

/// `GET {DATA}/trades?limit=...` with an optional `&market=...`.
pub fn trades_url(limit: i64, market: Option<&str>) -> String {
    let mut url = format!("{DATA}/trades?limit={limit}");
    if let Some(m) = market {
        url.push_str("&market=");
        url.push_str(m);
    }
    url
}

/// Render one market summary (upstream `_print_market`).
pub fn render_market(market: &Value, indent: &str) -> String {
    let question = field_string(market, "question", "?");
    let vol = fmt_volume(
        &market
            .get("volume")
            .cloned()
            .unwrap_or(Value::from(0)),
    );
    let closed = market.get("closed").and_then(Value::as_bool).unwrap_or(false);
    let status = if closed { " [CLOSED]" } else { "" };
    let prices = parse_json_field(
        &market
            .get("outcomePrices")
            .cloned()
            .unwrap_or(Value::String("[]".to_string())),
    );
    let outcomes = parse_json_field(
        &market
            .get("outcomes")
            .cloned()
            .unwrap_or(Value::String("[]".to_string())),
    );

    let mut out = String::new();
    let mut two_sided = false;
    if let Value::Array(prices_arr) = &prices {
        if prices_arr.len() >= 2 {
            let labels: Vec<String> = match &outcomes {
                Value::Array(items) => items.iter().map(value_to_string).collect(),
                _ => vec!["Yes".to_string(), "No".to_string()],
            };
            let n = prices_arr.len().min(labels.len());
            let parts: Vec<String> = (0..n)
                .map(|i| format!("{}: {}", labels[i], fmt_pct_value(&prices_arr[i])))
                .collect();
            out.push_str(&format!("{indent}{question}{status}\n"));
            out.push_str(&format!(
                "{indent}  {}  |  Volume: {vol}\n",
                parts.join(" / ")
            ));
            two_sided = true;
        }
    }
    if !two_sided {
        out.push_str(&format!("{indent}{question}{status}  |  Volume: {vol}\n"));
    }
    if let Some(Value::String(slug)) = market.get("slug") {
        if !slug.is_empty() {
            out.push_str(&format!("{indent}  slug: {slug}\n"));
        }
    }
    out
}

/// Render `cmd_search` output for an already-fetched `public-search` body.
pub fn render_search(query: &str, data: &Value) -> String {
    let events: Vec<Value> = data
        .get("events")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let total = data
        .get("pagination")
        .and_then(|p| p.get("totalResults"))
        .and_then(Value::as_u64)
        .map(|v| v as usize)
        .unwrap_or(events.len());
    let mut out = format!("Found {total} results for \"{query}\":\n\n");
    for evt in events.iter().take(10) {
        let title = field_string(evt, "title", "?");
        let vol = fmt_volume(&evt.get("volume").cloned().unwrap_or(Value::from(0)));
        let slug = field_string(evt, "slug", "");
        out.push_str(&format!("=== {title} ===\n"));
        out.push_str(&format!("  Volume: {vol}  |  slug: {slug}\n"));
        let markets: Vec<Value> = evt
            .get("markets")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        for m in markets.iter().take(5) {
            out.push_str(&render_market(m, "  "));
        }
        if markets.len() > 5 {
            out.push_str(&format!("  ... and {} more markets\n", markets.len() - 5));
        }
        out.push('\n');
    }
    out
}

/// Render `cmd_trending` output for an already-fetched events list.
pub fn render_trending(events: &Value) -> String {
    let list: Vec<Value> = events.as_array().cloned().unwrap_or_default();
    let mut out = format!("Top {} trending events:\n\n", list.len());
    for (i, evt) in list.iter().enumerate() {
        let title = field_string(evt, "title", "?");
        let vol = fmt_volume(&evt.get("volume").cloned().unwrap_or(Value::from(0)));
        let slug = field_string(evt, "slug", "");
        let markets: Vec<Value> = evt
            .get("markets")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        out.push_str(&format!("{}. {title}\n", i + 1));
        out.push_str(&format!("   Volume: {vol}  |  Markets: {}\n", markets.len()));
        out.push_str(&format!("   slug: {slug}\n"));
        for m in markets.iter().take(3) {
            out.push_str(&render_market(m, "   "));
        }
        if markets.len() > 3 {
            out.push_str(&format!("   ... and {} more markets\n", markets.len() - 3));
        }
        out.push('\n');
    }
    out
}

/// Render `cmd_market` output for an already-fetched markets list.
pub fn render_market_detail(slug: &str, markets: &Value) -> String {
    let list: Vec<Value> = markets.as_array().cloned().unwrap_or_default();
    if list.is_empty() {
        return format!("No market found with slug: {slug}\n");
    }
    let m = &list[0];
    let question = field_string(m, "question", "?");
    let status = if m.get("closed").and_then(Value::as_bool).unwrap_or(false) {
        "CLOSED"
    } else {
        "ACTIVE"
    };
    let mut out = String::new();
    out.push_str(&format!("Market: {question}\n"));
    out.push_str(&format!("Status: {status}\n"));
    out.push_str(&render_market(m, ""));
    let condition = field_string(m, "conditionId", "N/A");
    out.push_str(&format!("\n  conditionId: {condition}\n"));
    let tokens = parse_json_field(
        &m.get("clobTokenIds")
            .cloned()
            .unwrap_or(Value::String("[]".to_string())),
    );
    if let Value::Array(arr) = &tokens {
        let outcomes = parse_json_field(
            &m.get("outcomes")
                .cloned()
                .unwrap_or(Value::String("[]".to_string())),
        );
        let outcome_list: Option<&Vec<Value>> = match &outcomes {
            Value::Array(items) => Some(items),
            _ => None,
        };
        for (i, t) in arr.iter().enumerate() {
            let label = match outcome_list {
                Some(items) if i < items.len() => value_to_string(&items[i]),
                _ => format!("Outcome {i}"),
            };
            out.push_str(&format!("  token ({label}): {}\n", value_to_string(t)));
        }
    }
    if let Some(Value::String(desc)) = m.get("description") {
        if !desc.is_empty() {
            let short: String = desc.chars().take(500).collect();
            out.push_str(&format!("\n  Description: {short}\n"));
        }
    }
    out
}

/// Render `cmd_event` output for an already-fetched events list.
pub fn render_event_detail(slug: &str, events: &Value) -> String {
    let list: Vec<Value> = events.as_array().cloned().unwrap_or_default();
    if list.is_empty() {
        return format!("No event found with slug: {slug}\n");
    }
    let evt = &list[0];
    let title = field_string(evt, "title", "?");
    let vol = fmt_volume(&evt.get("volume").cloned().unwrap_or(Value::from(0)));
    let status = if evt.get("closed").and_then(Value::as_bool).unwrap_or(false) {
        "CLOSED"
    } else {
        "ACTIVE"
    };
    let markets: Vec<Value> = evt
        .get("markets")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut out = String::new();
    out.push_str(&format!("Event: {title}\n"));
    out.push_str(&format!("Volume: {vol}\n"));
    out.push_str(&format!("Status: {status}\n"));
    out.push_str(&format!("Markets: {}\n\n", markets.len()));
    for m in &markets {
        out.push_str(&render_market(m, "  "));
        out.push('\n');
    }
    out
}

/// Render `cmd_price` output for already-fetched buy/mid/spread bodies.
pub fn render_price(token_id: &str, buy: &Value, mid: &Value, spread: &Value) -> String {
    let short: String = token_id.chars().take(30).collect();
    let buy_price = fmt_pct_value(
        &buy.get("price")
            .cloned()
            .unwrap_or(Value::String("?".to_string())),
    );
    let mid_price = fmt_pct_value(
        &mid.get("mid")
            .cloned()
            .unwrap_or(Value::String("?".to_string())),
    );
    let spread_raw = match spread.get("spread") {
        Some(Value::String(s)) => s.clone(),
        Some(v) => value_to_string(v),
        None => "?".to_string(),
    };
    format!(
        "Token: {short}...\n  Buy price: {buy_price}\n  Midpoint:  {mid_price}\n  Spread:    {spread_raw}\n"
    )
}

/// Sort key for orderbook levels (upstream `float(x.get("price", 0))`).
fn level_price(level: &Value) -> f64 {
    level
        .get("price")
        .and_then(|v| parse_f64(v))
        .unwrap_or(0.0)
}

/// Format an orderbook size (upstream `float(size)` with `>10.2f`).
fn fmt_size(value: &Value) -> String {
    match parse_f64(value) {
        Some(v) => format!("{:>10.2}", v),
        None => format!("{:>10}", value_to_string(value)),
    }
}

/// Render `cmd_book` output for an already-fetched book body.
pub fn render_book(token_id: &str, book: &Value) -> String {
    let short: String = token_id.chars().take(30).collect();
    let mut bids: Vec<Value> = book
        .get("bids")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut asks: Vec<Value> = book
        .get("asks")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    bids.sort_by(|a, b| {
        level_price(b)
            .partial_cmp(&level_price(a))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    asks.sort_by(|a, b| {
        level_price(a)
            .partial_cmp(&level_price(b))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let last = fmt_pct_value(
        &book
            .get("last_trade_price")
            .cloned()
            .unwrap_or(Value::String("?".to_string())),
    );
    let tick = match book.get("tick_size") {
        Some(Value::String(s)) => s.clone(),
        Some(v) => value_to_string(v),
        None => "?".to_string(),
    };
    let mut out = format!("Orderbook for {short}...\n");
    out.push_str(&format!("Last trade: {last}  |  Tick size: {tick}\n"));
    out.push_str(&format!("\n  Top bids ({} total):\n", bids.len()));
    for b in bids.iter().take(10) {
        let price = fmt_pct_value(
            &b.get("price")
                .cloned()
                .unwrap_or(Value::String("?".to_string())),
        );
        let size = fmt_size(
            &b.get("size")
                .cloned()
                .unwrap_or(Value::String("?".to_string())),
        );
        out.push_str(&format!("    {price:>7}  |  Size: {size}\n"));
    }
    out.push_str(&format!("\n  Top asks ({} total):\n", asks.len()));
    for a in asks.iter().take(10) {
        let price = fmt_pct_value(
            &a.get("price")
                .cloned()
                .unwrap_or(Value::String("?".to_string())),
        );
        let size = fmt_size(
            &a.get("size")
                .cloned()
                .unwrap_or(Value::String("?".to_string())),
        );
        out.push_str(&format!("    {price:>7}  |  Size: {size}\n"));
    }
    out
}

/// Render `cmd_history` output for an already-fetched history body.
pub fn render_history(history_data: &Value, interval: &str) -> String {
    let history: Vec<Value> = history_data
        .get("history")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if history.is_empty() {
        return "No price history available for this market.\n".to_string();
    }
    let mut out = format!("Price history ({} points, interval={interval}):\n\n", history.len());
    for pt in &history {
        let t = pt.get("t").and_then(|v| parse_f64(v)).unwrap_or(0.0);
        let secs = t.floor() as i64;
        let nanos = ((t - t.floor()) * 1_000_000_000.0).max(0.0) as u32;
        let ts = Utc
            .timestamp_opt(secs, nanos)
            .single()
            .map(|dt| dt.format("%Y-%m-%d %H:%M").to_string())
            .unwrap_or_else(|| "?".to_string());
        let price_val = pt
            .get("p")
            .cloned()
            .unwrap_or(Value::String("?".to_string()));
        let price = fmt_pct_value(&price_val);
        let bar_len = parse_f64(&price_val)
            .map(|f| {
                if f <= 0.0 {
                    0
                } else {
                    (f * 40.0) as usize
                }
            })
            .unwrap_or(0);
        let bar = "\u{2588}".repeat(bar_len);
        out.push_str(&format!("  {ts}  {price:>7}  {bar}\n"));
    }
    out
}

/// Render `cmd_trades` output for an already-fetched trades body.
pub fn render_trades(trades: &Value) -> String {
    let list: Vec<Value> = match trades.as_array() {
        Some(items) => items.clone(),
        None => return format!("Unexpected response: {trades}\n"),
    };
    let mut out = format!("Recent trades ({}):\n\n", list.len());
    for t in &list {
        let side = field_string(t, "side", "?");
        let price = fmt_pct_value(
            &t.get("price")
                .cloned()
                .unwrap_or(Value::String("?".to_string())),
        );
        let size = t.get("size").and_then(|v| parse_f64(v)).unwrap_or(0.0);
        let outcome = field_string(t, "outcome", "?");
        let title_full = field_string(t, "title", "?");
        let title: String = title_full.chars().take(50).collect();
        out.push_str(&format!("  {side:<4}  {price:>7}  x{size:>8.2}  [{outcome}]  {title}\n"));
    }
    out
}

/// Parsed CLI command (mirrors upstream `main` dispatch).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PolymarketCommand {
    Search { query: String },
    Trending { limit: i64 },
    Market { slug: String },
    Event { slug: String },
    Price { token_id: String },
    Book { token_id: String },
    History {
        condition_id: String,
        interval: String,
        fidelity: i64,
    },
    Trades { limit: i64, market: Option<String> },
}

fn unknown_command(cmd: &str) -> String {
    format!("Unknown command: {cmd}\n{USAGE}")
}

fn flag_int(args: &[String], flag: &str, default: i64) -> Result<i64, String> {
    match args.iter().position(|a| a == flag) {
        Some(idx) if idx + 1 < args.len() => args[idx + 1].parse::<i64>().map_err(|_| {
            format!("invalid {flag} value: {}", args[idx + 1])
        }),
        _ => Ok(default),
    }
}

fn flag_str(args: &[String], flag: &str, default: &str) -> String {
    match args.iter().position(|a| a == flag) {
        Some(idx) if idx + 1 < args.len() => args[idx + 1].clone(),
        _ => default.to_string(),
    }
}

fn flag_opt(args: &[String], flag: &str) -> Option<String> {
    match args.iter().position(|a| a == flag) {
        Some(idx) if idx + 1 < args.len() => Some(args[idx + 1].clone()),
        _ => None,
    }
}

/// Parse `sys.argv[1:]`. `Ok(None)` means print usage (no args or help);
/// `Err(msg)` means print `msg` (unknown command or bad flag value).
pub fn parse_args(args: &[String]) -> Result<Option<PolymarketCommand>, String> {
    if args.is_empty() {
        return Ok(None);
    }
    if matches!(args[0].as_str(), "-h" | "--help" | "help") {
        return Ok(None);
    }
    let cmd = args[0].as_str();
    match cmd {
        "search" => {
            if args.len() >= 2 {
                Ok(Some(PolymarketCommand::Search {
                    query: args[1..].join(" "),
                }))
            } else {
                Err(unknown_command(cmd))
            }
        }
        "trending" => {
            let limit = flag_int(args, "--limit", 10)?;
            Ok(Some(PolymarketCommand::Trending { limit }))
        }
        "market" => {
            if args.len() >= 2 {
                Ok(Some(PolymarketCommand::Market {
                    slug: args[1].clone(),
                }))
            } else {
                Err(unknown_command(cmd))
            }
        }
        "event" => {
            if args.len() >= 2 {
                Ok(Some(PolymarketCommand::Event {
                    slug: args[1].clone(),
                }))
            } else {
                Err(unknown_command(cmd))
            }
        }
        "price" => {
            if args.len() >= 2 {
                Ok(Some(PolymarketCommand::Price {
                    token_id: args[1].clone(),
                }))
            } else {
                Err(unknown_command(cmd))
            }
        }
        "book" => {
            if args.len() >= 2 {
                Ok(Some(PolymarketCommand::Book {
                    token_id: args[1].clone(),
                }))
            } else {
                Err(unknown_command(cmd))
            }
        }
        "history" => {
            if args.len() >= 2 {
                let interval = flag_str(args, "--interval", "all");
                let fidelity = flag_int(args, "--fidelity", 50)?;
                Ok(Some(PolymarketCommand::History {
                    condition_id: args[1].clone(),
                    interval,
                    fidelity,
                }))
            } else {
                Err(unknown_command(cmd))
            }
        }
        "trades" => {
            let limit = flag_int(args, "--limit", 10)?;
            let market = flag_opt(args, "--market");
            Ok(Some(PolymarketCommand::Trades { limit, market }))
        }
        _ => Err(unknown_command(cmd)),
    }
}
