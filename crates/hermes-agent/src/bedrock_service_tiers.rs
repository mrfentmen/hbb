//! Documented Bedrock Responses speed tiers, separate from Converse serviceTier.
//!
//! PARITY: `agent/bedrock_service_tiers.py` @ a6d60ed (whole module, lines 1-23).
//!
//! Do not infer support from an OpenAI family name or a Converse enum. AWS
//! documents Sol Ultrafast on Mantle in us-east-1; runtime inference profiles
//! still use Converse in Hermes and must not be silently rerouted (different
//! auth/guardrail contracts).
//! https://docs.aws.amazon.com/bedrock/latest/userguide/model-card-openai-gpt-6-1-sol.html#model-card-openai-gpt-6-1-sol-tiers
//!
//! Divergence note: upstream's bounded auto/cold fast windows
//! (`agent/fast_mode.effective_request_overrides`) call the resolver with no
//! `tier`, so this module returns `None` on that path — Bedrock ultrafast is
//! only reachable as a static pinned tier (`"ultrafast"`), never a windowed
//! one. The provider gate itself (`normalize_provider(provider) ==
//! "bedrock"`) lives in `hermes_cli.models.resolve_fast_mode_overrides`; this
//! module performs no provider check, exactly like the source.

use serde_json::{json, Value};

/// PARITY: `BEDROCK_ULTRAFAST_ROUTES` (upstream lines 10-12): model id → the
/// set of documented ultrafast routes. One entry upstream, so a flat pair
/// table keeps the same lookup shape without a set dependency.
pub const BEDROCK_ULTRAFAST_ROUTES: &[(&str, &[&str])] = &[(
    "openai.gpt-6.1-sol",
    &["https://bedrock-mantle.us-east-1.api.aws/openai/v1"],
)];

/// Opt in only to a documented model/endpoint/tier triple; no Priority alias.
///
/// The caller has already checked the Bedrock provider. Require the resolved
/// URL, rather than guessing a region when called by an unresolved picker or
/// shell.
///
/// Returns the upstream override fragment `{"service_tier": "ultrafast"}` or
/// `None`. PARITY: `bedrock_fast_mode_overrides` (upstream lines 15-23): the
/// route lookup uses `model_id or ""`, the tier comparison is exact
/// (`"ultrafast"`), and the URL membership strips every trailing `/` the way
/// Python's `rstrip("/")` does.
pub fn bedrock_fast_mode_overrides(
    model_id: Option<&str>,
    base_url: Option<&str>,
    tier: Option<&str>,
) -> Option<Value> {
    let model = model_id.unwrap_or("");
    let routes = BEDROCK_ULTRAFAST_ROUTES
        .iter()
        .find(|(id, _)| *id == model)
        .map(|(_, urls)| *urls)
        .unwrap_or(&[]);
    if tier == Some("ultrafast")
        && routes.contains(&base_url.unwrap_or("").trim_end_matches('/'))
    {
        return Some(json!({"service_tier": "ultrafast"}));
    }
    None
}
