//! Rust parity test for `agent/bedrock_service_tiers.py` @ a6d60ed.
//!
//! Source-as-oracle: upstream ships no dedicated test package for this module
//! (its only consumer is `hermes_cli/models.py`), so the tests below are
//! derived from the module source itself — the documented triple, the exact
//! tier comparison, and Python `rstrip("/")` URL membership.

use hermes_agent::bedrock_service_tiers::{bedrock_fast_mode_overrides, BEDROCK_ULTRAFAST_ROUTES};
use serde_json::json;

const SOL: &str = "openai.gpt-6.1-sol";
const MANTLE: &str = "https://bedrock-mantle.us-east-1.api.aws/openai/v1";

// TIER: unit — documented model/endpoint/tier triple opts in.
// PARITY: agent/bedrock_service_tiers.py lines 16-19
#[test]
fn documented_triple_returns_the_ultrafast_override() {
    assert_eq!(
        bedrock_fast_mode_overrides(Some(SOL), Some(MANTLE), Some("ultrafast")),
        Some(json!({"service_tier": "ultrafast"}))
    );
}

// TIER: unit — Python `rstrip("/")` membership: trailing slashes never
// disqualify a documented route.
// PARITY: agent/bedrock_service_tiers.py line 20
#[test]
fn trailing_slashes_are_stripped_before_membership() {
    assert_eq!(
        bedrock_fast_mode_overrides(Some(SOL), Some("https://bedrock-mantle.us-east-1.api.aws/openai/v1///"), Some("ultrafast")),
        Some(json!({"service_tier": "ultrafast"}))
    );
}

// TIER: unit — the route must be the documented one; a guessed region or any
// other URL keeps the Converse path (no silent rerouting).
// PARITY: agent/bedrock_service_tiers.py lines 19-22
#[test]
fn undocumented_endpoint_stays_none() {
    assert_eq!(
        bedrock_fast_mode_overrides(Some(SOL), Some("https://bedrock-mantle.eu-west-1.api.aws/openai/v1"), Some("ultrafast")),
        None
    );
    assert_eq!(
        bedrock_fast_mode_overrides(Some(SOL), Some("https://bedrock-runtime.us-east-1.amazonaws.com"), Some("ultrafast")),
        None
    );
    assert_eq!(
        bedrock_fast_mode_overrides(Some(SOL), Some(""), Some("ultrafast")),
        None
    );
    assert_eq!(
        bedrock_fast_mode_overrides(Some(SOL), None, Some("ultrafast")),
        None
    );
}

// TIER: unit — exact tier comparison: no Priority alias, no casing games.
// PARITY: agent/bedrock_service_tiers.py line 20 (docstring line 8: "no Priority alias")
#[test]
fn non_ultrafast_or_unknown_tier_stays_none() {
    assert_eq!(
        bedrock_fast_mode_overrides(Some(SOL), Some(MANTLE), Some("ULTRAFAST")),
        None
    );
    assert_eq!(
        bedrock_fast_mode_overrides(Some(SOL), Some(MANTLE), Some("priority")),
        None
    );
    assert_eq!(
        bedrock_fast_mode_overrides(Some(SOL), Some(MANTLE), None),
        None
    );
}

// TIER: unit — only the documented model id routes; `model_id or ""` means a
// missing id looks up the empty key and finds nothing.
// PARITY: agent/bedrock_service_tiers.py lines 17-18
#[test]
fn undocumented_model_stays_none() {
    assert_eq!(
        bedrock_fast_mode_overrides(Some("openai.gpt-5"), Some(MANTLE), Some("ultrafast")),
        None
    );
    assert_eq!(
        bedrock_fast_mode_overrides(None, Some(MANTLE), Some("ultrafast")),
        None
    );
}

// TIER: unit — the routes table carries exactly the documented AWS entry.
// PARITY: agent/bedrock_service_tiers.py lines 10-12
#[test]
fn routes_table_matches_the_documented_entry() {
    assert_eq!(
        BEDROCK_ULTRAFAST_ROUTES,
        &[(
            "openai.gpt-6.1-sol",
            &["https://bedrock-mantle.us-east-1.api.aws/openai/v1"][..]
        )]
    );
}
