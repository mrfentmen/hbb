//! Parity tests for `gateway/platforms/api_server_config_guard.py` @ a6d60ed,
//! mirroring the API-server case in upstream
//! `tests/plugins/config_backends/test_remote_unavailable_consumers.py`
//! (`test_gateway_api_server_answers_503`).

use hermes_gateway::api_server_config_guard::{
    config_unavailable_middleware, ConfigBackendUnavailable,
};

const OUTAGE: &str =
    "Remote Config: cannot load the config for profile 'default' from https://plane: HTTP 503";

#[test]
fn config_backend_unavailable_becomes_503_json() {
    let result = config_unavailable_middleware(|| -> Result<(), ConfigBackendUnavailable> {
        Err(ConfigBackendUnavailable {
            code: OUTAGE.to_string(),
        })
    });

    let response = result.expect_err("the outage must be contained for this request");
    assert_eq!(response.status, 503);
    assert_eq!(response.body["error"]["code"], "config_backend_unavailable");
    assert_eq!(response.body["error"]["type"], "server_error");
    assert_eq!(response.body["error"]["message"], OUTAGE);
    assert_eq!(response.body.as_object().map(|o| o.len()), Some(1));
}

#[test]
fn successful_handler_result_passes_through() {
    let result = config_unavailable_middleware(|| Ok::<_, ConfigBackendUnavailable>("ok"));
    assert_eq!(result.expect("a successful handler is not an outage"), "ok");
}
