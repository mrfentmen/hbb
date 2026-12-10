//! Parity test for `hermes_cli/dashboard_auth/__init__.py` @ a6d60ed.
//!
//! Upstream's body is only its `__all__` re-export surface; resolve every
//! name from the package root.

use hermes_cli::dashboard_auth::{
    assert_protocol_compliance, classify_jwks_lookup_error, clear_providers, get_provider,
    list_interactive_providers, list_providers, list_session_providers, list_token_providers,
    register_provider, DashboardAuthProvider, InvalidCodeError, InvalidCredentialsError,
    LoginStart, ProviderError, RefreshExpiredError, Session, TokenPrincipal,
};

#[test]
fn all_upstream_exports_resolve_from_the_package_root() {
    assert!(std::mem::size_of::<Session>() > 0);
    assert!(std::mem::size_of::<TokenPrincipal>() > 0);
    assert!(std::mem::size_of::<LoginStart>() > 0);
    assert!(std::mem::size_of::<InvalidCodeError>() > 0);
    assert!(std::mem::size_of::<InvalidCredentialsError>() > 0);
    assert!(std::mem::size_of::<ProviderError>() > 0);
    assert!(std::mem::size_of::<RefreshExpiredError>() > 0);
    assert!(std::mem::size_of_val(&assert_protocol_compliance) > 0);

    let _: Option<&str> = None;
    let _ = classify_jwks_lookup_error;
    let _: fn() = clear_providers;
    let _ = get_provider;
    let _ = list_interactive_providers;
    let _: fn(Option<&str>) = list_providers;
    let _ = list_session_providers;
    let _ = list_token_providers;
    let _ = register_provider;
    fn assert_trait_exists<T: ?Sized + DashboardAuthProvider>() {}
    assert_trait_exists::<dyn DashboardAuthProvider>();
}
