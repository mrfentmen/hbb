//! Provider profiles and registry surfaces from `providers/`, plus
//! the runtime provider contract the agent loop calls.

pub mod base;
/// Config-backed provider selection and request defaults.
pub mod config;
/// Provider model catalog: the live model list, with the profile's
/// documented fallback when the live read is unavailable.
pub mod catalog;
/// Runtime provider contract: `Provider`, `ChatRequest`, `ChatEvent`,
/// typed errors, and the `stream_chat` entry point.
pub mod contract;
/// Pure and injected Z.AI endpoint discovery helpers.
pub mod zai;

pub use zai::{
    cached_zai_base_url, choose_zai_endpoint, detect_zai_endpoint, detect_zai_endpoint_with_probe,
    probe_zai_endpoint, probe_zai_endpoint_http, probe_zai_endpoint_http_at, resolve_zai_base_url,
    resolve_zai_base_url_with_cache, serialize_zai_endpoint_result, zai_api_key_hash,
    zai_endpoint_specs, ZaiEndpointResult, ZaiEndpointSpec, ZAI_ENDPOINTS,
};
pub(crate) mod profiles;
pub mod registry;
/// Bounded retry for transient provider failures.
pub mod retry;
/// First transport: OpenAI-compatible chat completions.
pub mod transport;

pub use base::{FixedTemperature, ModelsFetchMode, ProviderProfile, OMIT_TEMPERATURE};
pub use catalog::{read_model_catalog, CatalogSource, ModelCatalog};
pub use config::{provider_from_config, ProviderConfig};
pub use contract::{
    parse_retry_after, stream_chat, ChatEvent, ChatMessage, ChatRequest, ChatResponse,
    FinishReason, Provider, ProviderError, Role, ToolCall, ToolSpec, Usage,
};
pub use registry::{
    create_provider, discover_with_loader, get_provider_profile, list_providers,
    normalize_provider_name, plugin_module_name, register_provider, register_provider_factory,
    user_plugins_dir, ProviderFactory, ProviderSource,
};
pub use retry::{run_with_retry, RetryPolicy};
pub use transport::{register_chat_completions_transport, ChatCompletionsProvider};
