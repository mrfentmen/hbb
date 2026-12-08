//! Rust parity test for `agent/bedrock_service_tiers.py` @ a6d60ed.
//!
//! Mirrors the pure core of `tests/agent/test_bedrock_ultrafast.py`
//! (`test_bedrock_ultrafast_is_exact_model_route_and_tier`): exact model key,
//! exact `"ultrafast"` tier, and whole-string URL membership after Python
//! `rstrip("/")`. The upstream entry point is
//! `hermes_cli.models.resolve_fast_mode_overrides`, which first gates on
//! `normalize_provider(provider) == "bedrock"`; that resolver is a higher
//! layer, so these tests call the module seam directly — the provider gate
//! stays in the resolver (documented divergence in the module docs).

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
        bedrock_fast_mode_overrides(
            Some(SOL),
            Some("https://bedrock-mantle.us-east-1.api.aws/openai/v1///"),
            Some("ultrafast")
        ),
        Some(json!({"service_tier": "ultrafast"}))
    );
}

// TIER: unit — the route must be the documented one; a guessed region or any
// other URL keeps the Converse path (no silent rerouting).
// PARITY: agent/bedrock_service_tiers.py lines 19-22
#[test]
fn undocumented_endpoint_stays_none() {
    assert_eq!(
        bedrock_fast_mode_overrides(
            Some(SOL),
            Some("https://bedrock-mantle.eu-west-1.api.aws/openai/v1"),
            Some("ultrafast")
        ),
        None
    );
    assert_eq!(
        bedrock_fast_mode_overrides(
            Some(SOL),
            Some("https://bedrock-runtime.us-east-1.amazonaws.com"),
            Some("ultrafast")
        ),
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
// missing id looks up the empty key and finds nothing. No prefix stripping, no
// inference-profile expansion, no version-suffix tolerance, no family match.
// PARITY: tests/agent/test_bedrock_ultrafast.py lines 24-26
#[test]
fn undocumented_model_stays_none() {
    for model in [
        "gpt-6.1-sol",
        "openai.gpt-6.1-sol-pro",
        "openai.gpt-6-astra",
        "us.openai.gpt-6.1-sol",
        "global.openai.gpt-6.1-sol",
        "anthropic.claude-opus-5-5",
        "openai.gpt-6.1-sol:0",
    ] {
        assert_eq!(
            bedrock_fast_mode_overrides(Some(model), Some(MANTLE), Some("ultrafast")),
            None,
            "{model}"
        );
    }
    assert_eq!(
        bedrock_fast_mode_overrides(None, Some(MANTLE), Some("ultrafast")),
        None
    );
}

// TIER: unit — the whole URL is compared as a string: scheme, host, port,
// path, query, fragment, and userinfo must all match exactly. That strictness
// is the tested security property; no URL parsing or normalization exists.
// PARITY: tests/agent/test_bedrock_ultrafast.py lines 27-33
#[test]
fn url_reject_matrix_matches_upstream() {
    let region = MANTLE.replace("us-east-1", "us-west-2");
    let attacker_host = MANTLE.replace(".api.aws", ".api.aws.attacker.test");
    let http = MANTLE.replace("https:", "http:");
    let path = MANTLE.replace("/openai/v1", "/v1");
    for base in [
        region.as_str(),
        attacker_host.as_str(),
        http.as_str(),
        path.as_str(),
        "https://bedrock-mantle.us-east-1.api.aws/openai/v1?route=other",
        "https://bedrock-mantle.us-east-1.api.aws/openai/v1#fragment",
        "https://bedrock-mantle.us-east-1.api.aws:8443/openai/v1",
        "https://bedrock-runtime.us-east-1.amazonaws.com/openai/v1",
        "https://bedrock-mantle.us-east-1.api.aws@attacker.test/openai/v1",
    ] {
        assert_eq!(
            bedrock_fast_mode_overrides(Some(SOL), Some(base), Some("ultrafast")),
            None,
            "{base}"
        );
    }
}

// TIER: unit — every non-ultrafast tier word is rejected, including the
// canonical static tiers other providers accept; there is no Priority alias.
// PARITY: tests/agent/test_bedrock_ultrafast.py lines 22-23
#[test]
fn tier_reject_matrix_matches_upstream() {
    for tier in [
        None,
        Some(""),
        Some("priority"),
        Some("auto"),
        Some("cold"),
        Some("flex"),
        Some("reserved"),
        Some("default"),
    ] {
        assert_eq!(
            bedrock_fast_mode_overrides(Some(SOL), Some(MANTLE), tier),
            None,
            "{tier:?}"
        );
    }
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
