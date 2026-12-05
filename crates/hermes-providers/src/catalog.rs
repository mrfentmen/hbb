//! Provider model catalog (LA4, tasks 25-26).
//!
//! The models a provider serves are read live from the provider
//! (`ProviderProfile::fetch_models`): no hard-coded list is trusted,
//! because provider catalogs change without a client release.
//!
//! Fallback: when the live catalog cannot be read (network failure,
//! the provider does not support model listing, or no catalog
//! endpoint is configured), the catalog is the profile's
//! `fallback_models` — the short list the profile ships for exactly
//! this case. The fallback is labelled `CatalogSource::Fallback` so
//! a caller can tell a possibly stale list from a live one and weigh
//! it accordingly. A profile with no fallback models yields an
//! empty fallback catalog.

use crate::base::ProviderProfile;

/// Seconds the catalog read waits before the fallback applies.
pub const CATALOG_TIMEOUT_SECS: f64 = 10.0;

/// Where a model catalog came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CatalogSource {
    /// Read from the provider just now.
    Live,
    /// The live read was unavailable; the list is the profile's
    /// shipped `fallback_models` and may be stale.
    Fallback,
}

/// A provider's model catalog and the source it came from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelCatalog {
    pub models: Vec<String>,
    pub source: CatalogSource,
}

/// Read the provider's model catalog: the live list first, the
/// documented fallback when the live read is unavailable.
pub fn read_model_catalog(
    profile: &ProviderProfile,
    api_key: Option<&str>,
    base_url: Option<&str>,
    timeout_secs: f64,
) -> ModelCatalog {
    match profile.fetch_models(api_key, base_url, timeout_secs) {
        Some(models) => ModelCatalog {
            models,
            source: CatalogSource::Live,
        },
        None => ModelCatalog {
            models: profile.fallback_models.clone(),
            source: CatalogSource::Fallback,
        },
    }
}
