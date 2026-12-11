//! Parity oracles for `optional-skills/mcp/fastmcp/templates/api_wrapper.py`
//! @ a6d60ed. Upstream ships no dedicated test; the contract below is read
//! off the 54-line template, the "API Wrapper Pattern" section of
//! `optional-skills/mcp/fastmcp/SKILL.md`, and
//! `scripts/scaffold_fastmcp.py` (placeholder substitution).

use hermes_tools::api_wrapper::{
    ApiWrapperConfig, ApiWrapperError, DEFAULT_API_BASE_URL, DEFAULT_TIMEOUT_SECS,
    SERVER_NAME_PLACEHOLDER, TOOL_NAMES, get_resource_envelope, get_resource_path,
    get_resource_spec, headers, health_check_envelope, health_check_spec, join_url,
    parse_timeout, render_template, search_resources_envelope, search_resources_spec,
    tool_description,
};
use serde_json::json;

fn config() -> ApiWrapperConfig {
    ApiWrapperConfig::from_map(None, None, None).expect("defaults parse")
}

#[test]
fn defaults_match_template_module_constants() {
    let cfg = config();
    assert_eq!(cfg.base_url, DEFAULT_API_BASE_URL);
    assert_eq!(cfg.base_url, "https://api.example.com");
    assert_eq!(cfg.api_token, None);
    assert_eq!(cfg.timeout_secs, DEFAULT_TIMEOUT_SECS);
    assert_eq!(cfg.timeout_secs, 20.0);
}

#[test]
fn custom_values_pass_through_and_timeout_parses() {
    let cfg = ApiWrapperConfig::from_map(
        Some("https://acme.test/v2"),
        Some("tok-1"),
        Some("2.5"),
    )
    .expect("valid map");
    assert_eq!(cfg.base_url, "https://acme.test/v2");
    assert_eq!(cfg.api_token.as_deref(), Some("tok-1"));
    assert_eq!(cfg.timeout_secs, 2.5);
    assert_eq!(parse_timeout(" 20 ").expect("whitespace"), 20.0);
}

#[test]
fn non_numeric_timeout_is_a_typed_error() {
    // Template: float(os.getenv("API_TIMEOUT_SECONDS", "20")) raises.
    let err = ApiWrapperConfig::from_map(None, None, Some("soon"))
        .expect_err("must reject");
    assert_eq!(
        err,
        ApiWrapperError::InvalidTimeout("soon".to_string())
    );
    assert_eq!(
        err.to_string(),
        "invalid API_TIMEOUT_SECONDS 'soon': not a number"
    );
}

#[test]
fn headers_without_token_carry_only_accept() {
    assert_eq!(
        headers(&config()),
        vec![("Accept".to_string(), "application/json".to_string())]
    );
}

#[test]
fn headers_with_token_add_bearer_and_empty_token_counts_as_absent() {
    let cfg = ApiWrapperConfig::from_map(None, Some("s3cr3t"), None).expect("valid");
    assert_eq!(
        headers(&cfg),
        vec![
            ("Accept".to_string(), "application/json".to_string()),
            (
                "Authorization".to_string(),
                "Bearer s3cr3t".to_string()
            ),
        ]
    );
    // Upstream `if API_TOKEN:` treats "" as absent.
    let empty = ApiWrapperConfig::from_map(None, Some(""), None).expect("valid");
    assert_eq!(headers(&empty).len(), 1);
}

#[test]
fn join_url_strips_slashes_exactly_like_the_template() {
    assert_eq!(
        join_url("https://api.example.com", "/health"),
        "https://api.example.com/health"
    );
    assert_eq!(
        join_url("https://api.example.com///", "///health"),
        "https://api.example.com/health"
    );
    assert_eq!(join_url("", "/health"), "/health");
}

#[test]
fn health_check_spec_and_envelope() {
    let cfg = config();
    let spec = health_check_spec(&cfg);
    assert_eq!(spec.method, "GET");
    assert_eq!(spec.url, "https://api.example.com/health");
    assert!(spec.params.is_empty());
    assert_eq!(
        health_check_envelope(&cfg, json!({"ok": true})),
        json!({"base_url": "https://api.example.com", "result": {"ok": true}})
    );
}

#[test]
fn get_resource_spec_and_envelope() {
    let cfg = config();
    assert_eq!(get_resource_path("abc"), "/resources/abc");
    let spec = get_resource_spec(&cfg, "abc");
    assert_eq!(spec.method, "GET");
    assert_eq!(spec.url, "https://api.example.com/resources/abc");
    assert!(spec.params.is_empty());
    assert_eq!(
        get_resource_envelope("abc", json!({"id": "abc"})),
        json!({"resource_id": "abc", "data": {"id": "abc"}})
    );
}

#[test]
fn search_spec_params_and_envelope_use_default_limit() {
    // Template signature: search_resources(query, limit=10).
    let spec = search_resources_spec(&config(), "router", 10);
    assert_eq!(spec.method, "GET");
    assert_eq!(spec.url, "https://api.example.com/resources");
    assert_eq!(
        spec.params,
        vec![
            ("q".to_string(), "router".to_string()),
            ("limit".to_string(), "10".to_string()),
        ]
    );
    assert_eq!(
        search_resources_envelope("router", 10, json!([{"id": "r1"}])),
        json!({"query": "router", "limit": 10, "results": [{"id": "r1"}]})
    );
}

#[test]
fn tool_surface_matches_template_tools_and_docstrings() {
    assert_eq!(
        TOOL_NAMES,
        &["health_check", "get_resource", "search_resources"]
    );
    assert_eq!(
        tool_description("health_check"),
        Some("Check whether the upstream API is reachable.")
    );
    assert_eq!(
        tool_description("get_resource"),
        Some("Fetch one resource by ID from the upstream API.")
    );
    assert_eq!(
        tool_description("search_resources"),
        Some("Search upstream resources by query string.")
    );
    assert_eq!(tool_description("run"), None);
}

#[test]
fn render_template_replaces_every_server_name_placeholder() {
    // scaffold_fastmcp.render_template: plain str.replace of __SERVER_NAME__.
    let out = render_template(
        "mcp = FastMCP(\"__SERVER_NAME__\") # __SERVER_NAME__",
        "Acme API",
    );
    assert_eq!(out, "mcp = FastMCP(\"Acme API\") # Acme API");
    assert!(SERVER_NAME_PLACEHOLDER.contains("__SERVER_NAME__"));
}
