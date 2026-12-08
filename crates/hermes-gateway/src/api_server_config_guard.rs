//! Contain a config-backend outage inside the API request that hit it.
//!
//! PARITY: `gateway/platforms/api_server_config_guard.py` @ a6d60ed (whole
//! module). Upstream `ConfigBackendUnavailable` is a `SystemExit` on purpose:
//! a config reader must fail closed instead of serving defaults. Escaping an
//! aiohttp handler, that `SystemExit` stops the event loop, so a remote-config
//! blip during one request took the whole gateway down. The middleware turns
//! it into that request's 503 JSON response.
//!
//! TRANSLATION NOTE: aiohttp's `web.json_response(..., status=503)` is
//! represented by [`JsonErrorResponse`] (status plus JSON body). This crate
//! has no HTTP stack at this layer, so the guard stays transport agnostic and
//! leaves the body serialization to the caller.

use serde_json::{json, Value};

/// PARITY: `hermes_cli.config_backend.ConfigBackendUnavailable`. Its `code`
/// is the `SystemExit` payload — the outage detail string.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigBackendUnavailable {
    pub code: String,
}

/// PARITY: the `web.json_response(..., status=503)` this guard returns.
#[derive(Debug, Clone, PartialEq)]
pub struct JsonErrorResponse {
    pub status: u16,
    pub body: Value,
}

/// PARITY: `config_unavailable_middleware` (upstream lines 16-23).
///
/// Run a handler and, on a config-backend outage, return the 503 error
/// envelope for that request instead of letting the process exit. A
/// successful handler result passes through unchanged.
pub fn config_unavailable_middleware<T>(
    handler: impl FnOnce() -> Result<T, ConfigBackendUnavailable>,
) -> Result<T, JsonErrorResponse> {
    handler().map_err(|exc| JsonErrorResponse {
        status: 503,
        body: json!({
            "error": {
                "message": exc.code,
                "type": "server_error",
                "code": "config_backend_unavailable",
            }
        }),
    })
}
