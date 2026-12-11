//! Rust parity tests for `agent.bedrock_service_tiers` @ a6d60ed.
//!
//! PARITY: `agent/bedrock_service_tiers.py` @ a6d60ed (whole module).
//!
//! No dedicated upstream test module for this resolver exists in the
//! pinned tree; these cases are derived from its documented contract
//! (documented model/endpoint/tier triple only, no Priority alias) and
//! make no oracle claim beyond the module's documented behavior.

use hermes_agent::bedrock_service_tiers::{bedrock_fast_mode_overrides, BEDROCK_ULTRAFAST_ROUTES};
use serde_json::{json, Value};

const MODEL: &str = "openai.gpt-6.1-sol";
const URL: &str = "https://bedrock-mantle.us-east-1.api.aws/openai/v1";

fn expected() -> Value {
    json!({"service_tier": "ultrafast"})
}

// TIER: unit — the documented triple opts in.
#[test]
fn unit_documented_triple_opts_in() {
    let overrides = bedrock_fast_mode_overrides(Some(MODEL), Some(URL), Some("ultrafast"));
    assert_eq!(Value::Object(overrides.unwrap()), expected());
}

// TIER: unit — trailing slashes on the resolved URL are stripped (rstrip).
#[test]
fn unit_trailing_slash_url_opts_in() {
    let overrides =
        bedrock_fast_mode_overrides(Some(MODEL), Some(&format!("{URL}/")), Some("ultrafast"));
    assert_eq!(Value::Object(overrides.unwrap()), expected());
    let overrides =
        bedrock_fast_mode_overrides(Some(MODEL), Some(&format!("{URL}///")), Some("ultrafast"));
    assert_eq!(Value::Object(overrides.unwrap()), expected());
}

// TIER: unit — wrong tier (including the Priority alias) never opts in.
#[test]
fn unit_non_ultrafast_tiers_never_opt_in() {
    for tier in [
        None,
        Some(""),
        Some("priority"),
        Some("fast"),
        Some("ULTRAFAST"),
    ] {
        assert_eq!(
            bedrock_fast_mode_overrides(Some(MODEL), Some(URL), tier),
            None
        );
    }
}

// TIER: unit — unknown model or undocumented endpoint never opts in.
#[test]
fn unit_unknown_model_or_endpoint_never_opts_in() {
    assert_eq!(
        bedrock_fast_mode_overrides(Some("openai.gpt-6.1"), Some(URL), Some("ultrafast")),
        None
    );
    assert_eq!(
        bedrock_fast_mode_overrides(
            Some(MODEL),
            Some("https://bedrock-runtime.us-east-1.amazonaws.com/openai/v1"),
            Some("ultrafast"),
        ),
        None
    );
}

// TIER: unit — missing model/url behave as upstream's `or ""` (no opt-in).
#[test]
fn unit_missing_model_or_url_never_opts_in() {
    assert_eq!(
        bedrock_fast_mode_overrides(None, Some(URL), Some("ultrafast")),
        None
    );
    assert_eq!(
        bedrock_fast_mode_overrides(Some(MODEL), None, Some("ultrafast")),
        None
    );
    assert_eq!(
        bedrock_fast_mode_overrides(Some(""), Some(URL), Some("ultrafast")),
        None
    );
}

// TIER: unit — the routes table is exactly upstream's one documented entry.
#[test]
fn unit_routes_table_matches_upstream() {
    assert_eq!(
        BEDROCK_ULTRAFAST_ROUTES,
        &[(
            "openai.gpt-6.1-sol",
            &["https://bedrock-mantle.us-east-1.api.aws/openai/v1"][..]
        )]
    );
}
