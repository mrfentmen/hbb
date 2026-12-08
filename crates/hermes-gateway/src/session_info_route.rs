//! Display route for a chat's `channel_overrides` entry @ a6d60ed.
//!
//! PARITY: `gateway/session_info_route.py` (whole module, 39 LOC).
//!
//! Upstream `channel_override_route` looks up the override that resolves the
//! chat's next turn, resolves that provider's runtime credentials, and reports
//! the `(model, route, force_provider)` triple shown by `/new` banners and the
//! `/footer` preview. A broken override is logged at debug and reported as a
//! forced provider: display must never break the turn.
//!
//! BOUNDARY: `gateway.run` (`_get_channel_override`,
//! `_resolve_runtime_agent_kwargs_for_provider`) and
//! `hermes_cli.runtime_provider_custom.session_provider_identity` are not
//! ported. This module owns the override lookup and the route construction;
//! credential resolution is injected as a typed callback, and
//! [`ResolvedRuntime::provider`] is the already-computed provider identity
//! (the configured `custom:<name>` / `providers:` entry, not bare `custom`).
//! No stub resolver ships in production.

use std::collections::{BTreeMap, VecDeque};

use serde_json::{json, Value};

/// PARITY: `ChannelOverride.model` / `ChannelOverride.provider` from
/// `gateway/config.py` — only the fields this display route reads.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ChannelOverride {
    pub model: Option<String>,
    pub provider: Option<String>,
}

/// PARITY: `PlatformConfig.channel_overrides` (`gateway/config.py`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PlatformChannelConfig {
    pub channel_overrides: BTreeMap<String, ChannelOverride>,
}

/// PARITY: `GatewayConfig.platforms` (`gateway/config.py`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GatewayChannelConfig {
    pub platforms: BTreeMap<String, PlatformChannelConfig>,
}

/// PARITY: fields of `gateway.session.SessionSource` read upstream:
/// `platform`, `chat_id`, `thread_id`, `parent_chat_id`. IDs arrive already
/// stringified; an empty ID is falsy, as in upstream `str(x) if x else ""`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SessionSourceInfo {
    pub platform: String,
    pub chat_id: Option<String>,
    pub thread_id: Option<String>,
    pub parent_chat_id: Option<String>,
}

/// The route values the display needs from
/// `_resolve_runtime_agent_kwargs_for_provider`. `provider` is the resolved
/// identity (upstream's `session_provider_identity(...)` result).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ResolvedRuntime {
    pub provider: Option<String>,
    pub base_url: Option<String>,
    pub api_key: Option<String>,
    pub model: Option<String>,
}

/// `(model, route, force_provider)`; `route` is the upstream dict with keys
/// `provider`, `base_url`, `api_key`, `_runtime_resolved`.
pub type ChannelOverrideRoute = (Option<String>, Option<Value>, Option<String>);

fn configured(value: Option<&str>) -> Option<String> {
    value.filter(|text| !text.is_empty()).map(str::to_owned)
}

/// PARITY: `channel_override_route` (upstream lines 9-39).
///
/// `resolve` is called only when the override names a provider; it receives
/// that provider and the override model as `target_model`. `Err` means the
/// runtime could not be resolved, which upstream swallows after a debug log.
pub fn channel_override_route<E>(
    config: Option<&GatewayChannelConfig>,
    source: Option<&SessionSourceInfo>,
    resolve: impl FnOnce(&str, Option<&str>) -> Result<ResolvedRuntime, E>,
) -> ChannelOverrideRoute {
    let (Some(config), Some(source)) = (config, source) else {
        return (None, None, None);
    };
    let Some(platform) = config.platforms.get(source.platform.as_str()) else {
        return (None, None, None);
    };
    let overrides = &platform.channel_overrides;
    if overrides.is_empty() {
        return (None, None, None);
    }

    // PARITY: `_channel_override_lookup_keys` — chat id, then thread, then
    // parent, de-duplicated. Discord threads inherit the parent's override.
    let mut lookup: VecDeque<&str> = VecDeque::new();
    for id in [
        source.chat_id.as_deref(),
        source.thread_id.as_deref(),
        source.parent_chat_id.as_deref(),
    ]
    .into_iter()
    .flatten()
    .filter(|id| !id.is_empty())
    {
        if !lookup.contains(&id) {
            lookup.push_back(id);
        }
    }
    let Some(ch) = lookup.into_iter().find_map(|key| overrides.get(key)) else {
        return (None, None, None);
    };

    let model = configured(ch.model.as_deref());
    let Some(provider) = configured(ch.provider.as_deref()) else {
        return (model, None, None);
    };

    match resolve(&provider, model.as_deref()) {
        Ok(runtime) => {
            // Upstream falls back to the override's provider when identity
            // resolution returns nothing.
            let route_provider =
                configured(runtime.provider.as_deref()).unwrap_or_else(|| provider.clone());
            let route = json!({
                "provider": route_provider,
                "base_url": runtime.base_url.unwrap_or_default(),
                "api_key": runtime.api_key,
                "_runtime_resolved": true,
            });
            let route_model = model.or_else(|| configured(runtime.model.as_deref()));
            (route_model, Some(route), None)
        }
        Err(_) => {
            // A broken override must not break /new; keep only its name.
            log::debug!("Channel override provider {provider} unresolvable for display");
            (model, None, Some(provider))
        }
    }
}
