//! Catalog tests (LA4, tasks 25-26): the model list is read live
//! from the provider over loopback HTTP (the task 27 test server),
//! and the profile's documented fallback applies when the live
//! read is unavailable.

mod common;

use common::{Route, TestServer};
use hermes_providers::base::ProviderProfile;
use hermes_providers::catalog::{read_model_catalog, CatalogSource};
use hermes_providers::transport::ChatCompletionsProvider;

fn fixture(name: &str) -> Vec<u8> {
    let path = format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read(&path).unwrap_or_else(|error| panic!("read {path}: {error}"))
}

fn alpha_profile() -> ProviderProfile {
    ProviderProfile::new("alpha")
}

fn fallback_profile() -> ProviderProfile {
    let mut profile = ProviderProfile::new("deepseek");
    profile.fallback_models = vec!["deepseek-v4-pro".into(), "deepseek-v4-flash".into()];
    profile
}

#[test]
fn live_catalog_comes_from_the_provider() {
    let server = TestServer::start(vec![Route::new(
        "GET",
        "/v1/models",
        200,
        fixture("models_response.json"),
    )
    .header("content-type", "application/json")]);
    let base = format!("{}/v1", server.base_url());

    let catalog = read_model_catalog(&alpha_profile(), Some("test-key"), Some(&base), 5.0);
    assert_eq!(catalog.source, CatalogSource::Live);
    assert_eq!(catalog.models, ["model-1", "model-2"]);

    let recorded = server.requests();
    assert_eq!(recorded.len(), 1);
    assert_eq!(recorded[0].method, "GET");
    assert_eq!(recorded[0].path, "/v1/models");
    assert_eq!(recorded[0].header("authorization"), Some("Bearer test-key"));
}

#[test]
fn provider_catalog_uses_its_own_endpoint_and_credential() {
    let server = TestServer::start(vec![Route::new(
        "GET",
        "/v1/models",
        200,
        fixture("models_response.json"),
    )
    .header("content-type", "application/json")]);
    let base = format!("{}/v1", server.base_url());
    let provider =
        ChatCompletionsProvider::from_profile(alpha_profile(), Some(&base), Some("test-key"))
            .expect("provider");

    let catalog = provider.model_catalog();
    assert_eq!(catalog.source, CatalogSource::Live);
    assert_eq!(catalog.models, ["model-1", "model-2"]);
}

#[test]
fn fallback_applies_when_the_catalog_read_fails() {
    let server = TestServer::start(vec![Route::new(
        "GET",
        "/v1/models",
        500,
        b"{\"error\":{\"message\":\"down\"}}".to_vec(),
    )]);
    let base = format!("{}/v1", server.base_url());

    let catalog = read_model_catalog(&fallback_profile(), Some("test-key"), Some(&base), 5.0);
    assert_eq!(catalog.source, CatalogSource::Fallback);
    assert_eq!(catalog.models, ["deepseek-v4-pro", "deepseek-v4-flash"]);
}

#[test]
fn fallback_applies_when_the_endpoint_is_unreachable() {
    let catalog = read_model_catalog(
        &fallback_profile(),
        Some("test-key"),
        Some("http://127.0.0.1:1/v1"),
        5.0,
    );
    assert_eq!(catalog.source, CatalogSource::Fallback);
    assert_eq!(catalog.models, ["deepseek-v4-pro", "deepseek-v4-flash"]);

    // A profile with no shipped fallback yields an empty catalog,
    // never an invented list.
    let catalog = read_model_catalog(&alpha_profile(), None, Some("http://127.0.0.1:1/v1"), 5.0);
    assert_eq!(catalog.source, CatalogSource::Fallback);
    assert!(catalog.models.is_empty());
}
