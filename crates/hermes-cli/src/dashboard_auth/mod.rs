//! Dashboard authentication provider framework.
//!
//! PARITY: `hermes_cli/dashboard_auth/__init__.py` @ a6d60ed (whole
//! module, 34 lines; the re-exports below match its `__all__`) + every
//! sibling: `base`, `registry`,
//! `public_paths`, `prefix`, `audit`, `token_auth`, `ws_tickets`,
//! `native_flow`, `cookies`, `request_utils`, `refresh_singleflight`,
//! `middleware` (decision tables + gate flow), `route_logic` (the pure
//! helpers of `routes.py`), `login_page` (escaping + render decisions).
//! The FastAPI route handlers and HTML templates ride with the
//! web-server surface; every portable decision is ported.
//!
//! The dashboard auth gate engages only when the dashboard binds to a
//! non-loopback host without `--insecure`. In that mode, every request
//! must carry a verified session from one of the registered
//! DashboardAuthProvider plugins. The Nous provider lives in
//! `plugins/dashboard-auth-nous/` and is the default; third parties
//! register their own providers via the plugin hook
//! `ctx.register_dashboard_auth_provider`.

pub use base::{
    assert_protocol_compliance, classify_jwks_lookup_error, DashboardAuthProvider,
    InvalidCodeError, InvalidCredentialsError, LoginStart, ProviderError, RefreshExpiredError,
    Session, TokenPrincipal,
};
pub use registry::{
    clear_providers, get_provider, list_interactive_providers, list_providers,
    list_session_providers, list_token_providers, register_provider,
};

pub mod audit;
pub mod base;
pub mod cookies;
pub mod login_page;
pub mod middleware;
pub mod native_flow;
pub mod prefix;
pub mod public_paths;
pub mod refresh_singleflight;
pub mod registry;
pub mod request_utils;
pub mod route_logic;
pub mod token_auth;
pub mod ws_tickets;
