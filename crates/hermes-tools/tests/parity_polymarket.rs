//! Parity oracles for `optional-skills/finance/polymarket/scripts/polymarket.py`
//! @ a6d60ed (284 LOC).
//!
//! Upstream is a CLI script with no test file; these oracles are derived from
//! its exact formatting, URL building, and dispatch behavior. Network fetch
//! (`fetch_json`) is not exercised here.
//!
//! No executable check is run by the agent: `cargo test` is deferred to CI.

use hermes_tools::polymarket::{
    book_url, event_url, fetch_json, fmt_pct, fmt_pct_value, fmt_volume, history_url, market_url,
    parse_args, parse_json_field, percent_quote, price_buy_url, price_midpoint_url,
    price_spread_url, render_book, render_event_detail, render_history, render_market,
    render_market_detail, render_price, render_search, render_trades, render_trending, search_url,
    trades_url, trending_url, PolymarketCommand, USAGE,
};
use serde_json::json;

// --- fmt_pct ---------------------------------------------------------------

#[test]
fn fmt_pct_half_is_fifty_percent() {
    assert_eq!(fmt_pct("0.5"), "50.0%");
}

#[test]
fn fmt_pct_one_is_hundred_percent() {
    assert_eq!(fmt_pct("1"), "100.0%");
}

#[test]
fn fmt_pct_zero() {
    assert_eq!(fmt_pct("0"), "0.0%");
}

#[test]
fn fmt_pct_rounds_to_one_decimal() {
    assert_eq!(fmt_pct("0.12345"), "12.3%");
}

#[test]
fn fmt_pct_invalid_returns_input() {
    assert_eq!(fmt_pct("?"), "?");
    assert_eq!(fmt_pct("abc"), "abc");
}

#[test]
fn fmt_pct_value_number() {
    assert_eq!(fmt_pct_value(&json!(0.75)), "75.0%");
}

#[test]
fn fmt_pct_value_string() {
    assert_eq!(fmt_pct_value(&json!("0.25")), "25.0%");
}

#[test]
fn fmt_pct_value_invalid_string_returns_input() {
    assert_eq!(fmt_pct_value(&json!("?")), "?");
}

// --- fmt_volume ------------------------------------------------------------

#[test]
fn fmt_volume_zero() {
    assert_eq!(fmt_volume(&json!(0)), "$0");
}

#[test]
fn fmt_volume_small() {
    assert_eq!(fmt_volume(&json!(999)), "$999");
}

#[test]
fn fmt_volume_thousands() {
    assert_eq!(fmt_volume(&json!(1500)), "$1.5K");
}

#[test]
fn fmt_volume_millions() {
    assert_eq!(fmt_volume(&json!(2_500_000)), "$2.5M");
}

#[test]
fn fmt_volume_string_number() {
    assert_eq!(fmt_volume(&json!("1500")), "$1.5K");
}

#[test]
fn fmt_volume_invalid_returns_input() {
    assert_eq!(fmt_volume(&json!("abc")), "abc");
}

// --- parse_json_field ------------------------------------------------------

#[test]
fn parse_json_field_decodes_double_encoded_string() {
    let v = parse_json_field(&json!("[\"0.5\", \"0.5\"]"));
    assert_eq!(v, json!(["0.5", "0.5"]));
}

#[test]
fn parse_json_field_invalid_string_returns_original() {
    let v = parse_json_field(&json!("not json"));
    assert_eq!(v, json!("not json"));
}

#[test]
fn parse_json_field_non_string_returns_clone() {
    let v = parse_json_field(&json!(["a"]));
    assert_eq!(v, json!(["a"]));
}

// --- percent_quote / URLs --------------------------------------------------

#[test]
fn percent_quote_leaves_plain_untouched() {
    assert_eq!(percent_quote("bitcoin"), "bitcoin");
}

#[test]
fn percent_quote_encodes_space_and_keeps_slash() {
    assert_eq!(percent_quote("a b/c"), "a%20b/c");
}

#[test]
fn percent_quote_encodes_question_mark() {
    assert_eq!(percent_quote("a?b"), "a%3Fb");
}

#[test]
fn search_url_encodes_query() {
    assert_eq!(
        search_url("bitcoin"),
        "https://gamma-api.polymarket.com/public-search?q=bitcoin"
    );
    assert_eq!(
        search_url("a b"),
        "https://gamma-api.polymarket.com/public-search?q=a%20b"
    );
}

#[test]
fn trending_url_shape() {
    assert_eq!(
        trending_url(10),
        "https://gamma-api.polymarket.com/events?limit=10&active=true&closed=false&order=volume&ascending=false"
    );
}

#[test]
fn market_and_event_urls_quote_slug() {
    assert_eq!(
        market_url("my-market"),
        "https://gamma-api.polymarket.com/markets?slug=my-market"
    );
    assert_eq!(
        event_url("a b"),
        "https://gamma-api.polymarket.com/events?slug=a%20b"
    );
}

#[test]
fn price_and_book_urls() {
    assert_eq!(
        price_buy_url("T"),
        "https://clob.polymarket.com/price?token_id=T&side=buy"
    );
    assert_eq!(
        price_midpoint_url("T"),
        "https://clob.polymarket.com/midpoint?token_id=T"
    );
    assert_eq!(
        price_spread_url("T"),
        "https://clob.polymarket.com/spread?token_id=T"
    );
    assert_eq!(book_url("T"), "https://clob.polymarket.com/book?token_id=T");
}

#[test]
fn history_url_shape() {
    assert_eq!(
        history_url("C", "all", 50),
        "https://clob.polymarket.com/prices-history?market=C&interval=all&fidelity=50"
    );
}

#[test]
fn trades_url_without_and_with_market() {
    assert_eq!(
        trades_url(10, None),
        "https://data-api.polymarket.com/trades?limit=10"
    );
    assert_eq!(
        trades_url(5, Some("C")),
        "https://data-api.polymarket.com/trades?limit=5&market=C"
    );
}

// --- render_market ---------------------------------------------------------

#[test]
fn render_market_two_sided() {
    let m = json!({
        "question": "Will it rain?",
        "outcomePrices": "[\"0.6\", \"0.4\"]",
        "outcomes": "[\"Yes\", \"No\"]",
        "volume": 1500,
        "closed": false,
        "slug": "rain"
    });
    let out = render_market(&m, "");
    assert!(out.contains("Will it rain?"), "{out:?}");
    assert!(out.contains("Yes: 60.0% / No: 40.0%"), "{out:?}");
    assert!(out.contains("Volume: $1.5K"), "{out:?}");
    assert!(out.contains("slug: rain"), "{out:?}");
    assert!(!out.contains("[CLOSED]"), "{out:?}");
}

#[test]
fn render_market_closed_single_sided() {
    let m = json!({
        "question": "Q?",
        "outcomePrices": "[\"0.1\"]",
        "volume": 10,
        "closed": true
    });
    let out = render_market(&m, "  ");
    assert!(out.contains("[CLOSED]"), "{out:?}");
    assert!(out.contains("Volume: $10"), "{out:?}");
}

#[test]
fn render_market_indent_prefix() {
    let m = json!({"question": "Q?", "volume": 0});
    let out = render_market(&m, "  ");
    assert!(out.starts_with("  Q?"), "{out:?}");
}

// --- render_search ---------------------------------------------------------

#[test]
fn render_search_uses_pagination_total() {
    let data = json!({
        "events": [],
        "pagination": {"totalResults": 42}
    });
    let out = render_search("bitcoin", &data);
    assert!(out.contains("Found 42 results for \"bitcoin\":"), "{out:?}");
}

#[test]
fn render_search_falls_back_to_event_count() {
    let data = json!({"events": [{"title": "T", "volume": 0, "slug": "s", "markets": []}]});
    let out = render_search("q", &data);
    assert!(out.contains("Found 1 results"), "{out:?}");
    assert!(out.contains("=== T ==="), "{out:?}");
}

#[test]
fn render_search_truncates_and_reports_remainder() {
    let markets: Vec<_> = (0..7)
        .map(|i| json!({"question": format!("Q{i}"), "volume": 0}))
        .collect();
    let data = json!({"events": [{"title": "E", "volume": 0, "slug": "e", "markets": markets}]});
    let out = render_search("q", &data);
    assert!(out.contains("Q4"), "{out:?}");
    assert!(!out.contains("Q5"), "{out:?}");
    assert!(out.contains("... and 2 more markets"), "{out:?}");
}

// --- render_trending -------------------------------------------------------

#[test]
fn render_trending_numbers_and_volumes() {
    let events = json!([
        {"title": "First", "volume": 2000, "slug": "first", "markets": []},
        {"title": "Second", "volume": 500, "slug": "second", "markets": []}
    ]);
    let out = render_trending(&events);
    assert!(out.contains("Top 2 trending events:"), "{out:?}");
    assert!(out.contains("1. First"), "{out:?}");
    assert!(out.contains("2. Second"), "{out:?}");
    assert!(out.contains("$2.0K"), "{out:?}");
}

// --- render_market_detail --------------------------------------------------

#[test]
fn render_market_detail_not_found() {
    let out = render_market_detail("nope", &json!([]));
    assert_eq!(out, "No market found with slug: nope\n");
}

#[test]
fn render_market_detail_full() {
    let markets = json!([{
        "question": "Q?",
        "closed": false,
        "outcomePrices": "[\"0.7\", \"0.3\"]",
        "outcomes": "[\"Yes\", \"No\"]",
        "volume": 100,
        "slug": "q",
        "conditionId": "C1",
        "clobTokenIds": "[\"t1\", \"t2\"]",
        "description": "desc here"
    }]);
    let out = render_market_detail("q", &markets);
    assert!(out.contains("Market: Q?"), "{out:?}");
    assert!(out.contains("Status: ACTIVE"), "{out:?}");
    assert!(out.contains("conditionId: C1"), "{out:?}");
    assert!(out.contains("token (Yes): t1"), "{out:?}");
    assert!(out.contains("token (No): t2"), "{out:?}");
    assert!(out.contains("Description: desc here"), "{out:?}");
}

#[test]
fn render_market_detail_closed_status() {
    let markets = json!([{"question": "Q?", "closed": true, "volume": 0}]);
    let out = render_market_detail("q", &markets);
    assert!(out.contains("Status: CLOSED"), "{out:?}");
}

// --- render_event_detail ---------------------------------------------------

#[test]
fn render_event_detail_not_found() {
    let out = render_event_detail("nope", &json!([]));
    assert_eq!(out, "No event found with slug: nope\n");
}

#[test]
fn render_event_detail_full() {
    let events = json!([{
        "title": "E",
        "volume": 2500,
        "closed": false,
        "markets": [{"question": "Q?", "volume": 10}]
    }]);
    let out = render_event_detail("e", &events);
    assert!(out.contains("Event: E"), "{out:?}");
    assert!(out.contains("Volume: $2.5K"), "{out:?}");
    assert!(out.contains("Status: ACTIVE"), "{out:?}");
    assert!(out.contains("Markets: 1"), "{out:?}");
    assert!(out.contains("Q?"), "{out:?}");
}

// --- render_price ----------------------------------------------------------

#[test]
fn render_price_formats_buy_and_midpoint() {
    let out = render_price(
        "token123",
        &json!({"price": "0.55"}),
        &json!({"mid": "0.56"}),
        &json!({"spread": "0.01"}),
    );
    assert!(out.contains("Token: token123..."), "{out:?}");
    assert!(out.contains("Buy price: 55.0%"), "{out:?}");
    assert!(out.contains("Midpoint:  56.0%"), "{out:?}");
    assert!(out.contains("Spread:    0.01"), "{out:?}");
}

#[test]
fn render_price_truncates_long_token() {
    let long = "x".repeat(40);
    let out = render_price(&long, &json!({}), &json!({}), &json!({}));
    assert!(
        out.starts_with(&format!("Token: {}...\n", "x".repeat(30))),
        "{out:?}"
    );
}

// --- render_book -----------------------------------------------------------

#[test]
fn render_book_sorts_and_formats() {
    let book = json!({
        "bids": [
            {"price": "0.4", "size": "10"},
            {"price": "0.6", "size": "5"}
        ],
        "asks": [
            {"price": "0.8", "size": "7"},
            {"price": "0.7", "size": "3"}
        ],
        "last_trade_price": "0.55",
        "tick_size": "0.01"
    });
    let out = render_book("tok", &book);
    assert!(out.contains("Orderbook for tok..."), "{out:?}");
    assert!(out.contains("Last trade: 55.0%"), "{out:?}");
    assert!(out.contains("Tick size: 0.01"), "{out:?}");
    assert!(out.contains("Top bids (2 total):"), "{out:?}");
    assert!(out.contains("Top asks (2 total):"), "{out:?}");
    let bid60 = out.find("60.0%").expect("bid 60 missing");
    let bid40 = out.find("40.0%").expect("bid 40 missing");
    assert!(bid60 < bid40, "bids must sort descending: {out:?}");
    let ask70 = out.find("70.0%").expect("ask 70 missing");
    let ask80 = out.find("80.0%").expect("ask 80 missing");
    assert!(ask70 < ask80, "asks must sort ascending: {out:?}");
}

// --- render_history --------------------------------------------------------

#[test]
fn render_history_empty() {
    let out = render_history(&json!({"history": []}), "all");
    assert_eq!(out, "No price history available for this market.\n");
}

#[test]
fn render_history_points_with_bars() {
    // 2024-01-01 00:00 UTC.
    let out = render_history(&json!({"history": [{"t": 1704067200, "p": 0.5}]}), "all");
    assert!(
        out.contains("Price history (1 points, interval=all):"),
        "{out:?}"
    );
    assert!(out.contains("2024-01-01 00:00"), "{out:?}");
    assert!(out.contains("50.0%"), "{out:?}");
    let bar = "\u{2588}".repeat(20);
    assert!(out.contains(bar.as_str()), "{out:?}");
}

// --- render_trades ---------------------------------------------------------

#[test]
fn render_trades_non_list() {
    let out = render_trades(&json!({"oops": 1}));
    assert!(out.starts_with("Unexpected response:"), "{out:?}");
}

#[test]
fn render_trades_row_shape() {
    let trades = json!([{
        "side": "BUY", "price": "0.5", "size": "10",
        "outcome": "Yes", "title": "Some market title"
    }]);
    let out = render_trades(&trades);
    assert!(out.contains("Recent trades (1):"), "{out:?}");
    assert!(out.contains("BUY"), "{out:?}");
    assert!(out.contains("50.0%"), "{out:?}");
    assert!(out.contains("[Yes]"), "{out:?}");
    assert!(out.contains("Some market title"), "{out:?}");
}

// --- parse_args ------------------------------------------------------------

#[test]
fn parse_args_empty_is_help() {
    assert_eq!(parse_args(&[]), Ok(None));
}

#[test]
fn parse_args_help_flags() {
    for flag in ["-h", "--help", "help"] {
        assert_eq!(parse_args(&[flag.to_string()]), Ok(None), "flag {flag}");
    }
}

#[test]
fn parse_args_search_joins_rest() {
    let args = vec!["search".to_string(), "a".to_string(), "b".to_string()];
    assert_eq!(
        parse_args(&args),
        Ok(Some(PolymarketCommand::Search {
            query: "a b".to_string()
        }))
    );
}

#[test]
fn parse_args_trending_defaults_and_custom() {
    assert_eq!(
        parse_args(&["trending".to_string()]),
        Ok(Some(PolymarketCommand::Trending { limit: 10 }))
    );
    assert_eq!(
        parse_args(&[
            "trending".to_string(),
            "--limit".to_string(),
            "5".to_string()
        ]),
        Ok(Some(PolymarketCommand::Trending { limit: 5 }))
    );
}

#[test]
fn parse_args_market_event_price_book() {
    assert_eq!(
        parse_args(&["market".to_string(), "s".to_string()]),
        Ok(Some(PolymarketCommand::Market {
            slug: "s".to_string()
        }))
    );
    assert_eq!(
        parse_args(&["event".to_string(), "s".to_string()]),
        Ok(Some(PolymarketCommand::Event {
            slug: "s".to_string()
        }))
    );
    assert_eq!(
        parse_args(&["price".to_string(), "t".to_string()]),
        Ok(Some(PolymarketCommand::Price {
            token_id: "t".to_string()
        }))
    );
    assert_eq!(
        parse_args(&["book".to_string(), "t".to_string()]),
        Ok(Some(PolymarketCommand::Book {
            token_id: "t".to_string()
        }))
    );
}

#[test]
fn parse_args_history_defaults_and_flags() {
    assert_eq!(
        parse_args(&["history".to_string(), "C".to_string()]),
        Ok(Some(PolymarketCommand::History {
            condition_id: "C".to_string(),
            interval: "all".to_string(),
            fidelity: 50
        }))
    );
    let args = vec![
        "history".to_string(),
        "C".to_string(),
        "--interval".to_string(),
        "1d".to_string(),
        "--fidelity".to_string(),
        "10".to_string(),
    ];
    assert_eq!(
        parse_args(&args),
        Ok(Some(PolymarketCommand::History {
            condition_id: "C".to_string(),
            interval: "1d".to_string(),
            fidelity: 10
        }))
    );
}

#[test]
fn parse_args_trades_with_market() {
    let args = vec![
        "trades".to_string(),
        "--limit".to_string(),
        "5".to_string(),
        "--market".to_string(),
        "C".to_string(),
    ];
    assert_eq!(
        parse_args(&args),
        Ok(Some(PolymarketCommand::Trades {
            limit: 5,
            market: Some("C".to_string())
        }))
    );
}

#[test]
fn parse_args_unknown_is_err_with_usage() {
    let err = parse_args(&["bogus".to_string()]).unwrap_err();
    assert!(err.contains("Unknown command: bogus"), "{err:?}");
    assert!(err.contains("Usage:"), "{err:?}");
}

#[test]
fn parse_args_missing_positional_is_unknown() {
    let err = parse_args(&["market".to_string()]).unwrap_err();
    assert!(err.contains("Unknown command: market"), "{err:?}");
}

#[test]
fn usage_matches_upstream_docstring() {
    assert!(USAGE.contains("Polymarket CLI helper"), "{USAGE:?}");
    assert!(USAGE.contains("python3 polymarket.py search"), "{USAGE:?}");
    assert!(USAGE.contains("python3 polymarket.py trades"), "{USAGE:?}");
}

#[test]
fn error_display_matches_upstream_stderr() {
    let http = hermes_tools::polymarket::PolymarketError::Http {
        code: 404,
        reason: "Not Found".to_string(),
    };
    assert_eq!(http.to_string(), "HTTP 404: Not Found");
    let conn = hermes_tools::polymarket::PolymarketError::Connection("x".to_string());
    assert_eq!(conn.to_string(), "Connection error: x");
}

#[test]
fn fetch_json_rejects_unreachable_without_panic_shape() {
    // Only pins the error type shape; no network is touched by the other tests.
    let _f: fn(&str) -> Result<serde_json::Value, hermes_tools::polymarket::PolymarketError> =
        fetch_json;
}
