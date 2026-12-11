//! Documented Bedrock Responses speed tiers, separate from Converse serviceTier.
//!
//! PARITY: `agent/bedrock_service_tiers.py` @ a6d60ed (whole module, 23 lines).
//!
//! Do not infer support from an OpenAI family name or a Converse enum. AWS
//! documents Sol Ultrafast on Mantle in us-east-1; runtime inference
//! profiles still use Converse in Hermes and must not be silently rerouted
//! (different auth/guardrail contracts).
//! <https://docs.aws.amazon.com/bedrock/latest/userguide/model-card-openai-gpt-6-1-sol.html#model-card-openai-gpt-6-1-sol-tiers>

use serde_json::{Map, Value};

/// PARITY: `BEDROCK_ULTRAFAST_ROUTES` (upstream lines 10-12) — model id to
/// the documented Ultrafast endpoint set. This is the whole table; adding a
/// route requires a documented AWS source, not a family-name guess.
pub const BEDROCK_ULTRAFAST_ROUTES: &[(&str, &[&str])] = &[(
    "openai.gpt-6.1-sol",
    &["https://bedrock-mantle.us-east-1.api.aws/openai/v1"],
)];

/// PARITY: `bedrock_fast_mode_overrides` (upstream lines 15-23).
///
/// Opt in only to a documented model/endpoint/tier triple; no Priority
/// alias. The caller has already checked the Bedrock provider. Require the
/// resolved URL (trailing slashes stripped, as upstream `rstrip("/")`),
/// rather than guessing a region when called by an unresolved picker.
pub fn bedrock_fast_mode_overrides(
    model_id: Option<&str>,
    base_url: Option<&str>,
    tier: Option<&str>,
) -> Option<Map<String, Value>> {
    let routes = BEDROCK_ULTRAFAST_ROUTES
        .iter()
        .find(|(model, _)| *model == model_id.unwrap_or(""))
        .map_or(&[][..], |(_, urls)| urls);
    let url = base_url.unwrap_or("").trim_end_matches('/');
    if tier == Some("ultrafast") && routes.contains(&url) {
        let mut overrides = Map::new();
        overrides.insert(
            "service_tier".to_string(),
            Value::String("ultrafast".to_string()),
        );
        return Some(overrides);
    }
    None
}
