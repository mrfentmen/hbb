//! Parity tests for the render surface of
//! `hermes_cli/dashboard_auth/login_page.py` @ a6d60ed.

use hermes_cli::dashboard_auth::login_page::{
    render_login_html, render_native_provider_choice_html, render_native_sign_in_done_html,
    render_private_launch_html, PASSWORD_FORM_SCRIPT,
};

fn provider(name: &str, display: &str, password: bool) -> (String, String, bool) {
    (name.to_string(), display.to_string(), password)
}

#[test]
fn empty_roster_renders_the_sign_in_unavailable_notice() {
    let html = render_login_html(&[], &[], "", "");
    assert!(html.contains("<title>Sign-in unavailable — Hermes Agent</title>"));
    assert!(html.contains("<h1>Sign-in unavailable</h1>"));
    assert!(html.contains("bind to <code>127.0.0.1</code>"));
}

#[test]
fn provisioned_only_roster_renders_the_token_mode_notice() {
    let session = [provider("session-token", "Session <Token>", false)];
    let html = render_login_html(&session, &[], "", "");
    assert!(html.contains("<h1>Token-gated dashboard</h1>"));
    assert!(html.contains("Session &lt;Token&gt;"));
    assert!(html.contains("<code>Authorization: Bearer</code>"));
    assert!(!html.contains("{note}"));
}

#[test]
fn oauth_roster_renders_prefixed_anchor_with_encoded_next() {
    let session = [provider("nous", "Nous \"Portal\"", false)];
    let html = render_login_html(&session, &session, "/sessions?x=1", "/hermes");
    assert!(html.contains("<main data-prefix=\"/hermes\">"));
    assert!(html.contains(
        "href=\"/hermes/auth/login?provider=nous&next=%2Fsessions%3Fx%3D1\""
    ));
    assert!(html.contains("Sign in with Nous &quot;Portal&quot;</a>"));
    assert!(!html.contains("<script>"), "OAuth-only pages stay script-free");
}

#[test]
fn password_roster_renders_the_form_and_script_once() {
    let session = [provider("local", "Local <Admin>", true)];
    let html = render_login_html(&session, &session, "/a\"b", "");
    assert!(html.contains("<form class=\"provider-form\" data-provider=\"local\""));
    assert!(html.contains("Sign in with Local &lt;Admin&gt;"));
    assert!(html.contains("name=\"next\" value=\"/a&quot;b\""));
    assert_eq!(
        html.matches(PASSWORD_FORM_SCRIPT).count(),
        1,
        "one shared script drives every form"
    );
    assert_eq!(html.matches("data-prefix=").count(), 0);
}

#[test]
fn native_choice_uses_quote_plus_and_reenters_authorize() {
    let providers = [
        ("one".to_string(), "One & Two".to_string()),
        ("other".to_string(), "Other".to_string()),
    ];
    let html = render_native_provider_choice_html(
        &providers,
        "/hermes/auth/native/authorize",
        "abc",
        "S256",
        "http://127.0.0.1/cb",
        "s t",
        "/hermes",
    );
    assert!(html.contains(
        "href=\"/hermes/auth/native/authorize?code_challenge=abc&amp;code_challenge_method=S256&amp;redirect_uri=http%3A%2F%2F127.0.0.1%2Fcb&amp;state=s+t&amp;provider=one\""
    ));
    assert!(html.contains("Sign in with One &amp; Two</a>"));
    assert!(html.contains("<main data-prefix=\"/hermes\">"));
    assert!(!html.contains(PASSWORD_FORM_SCRIPT));
}

#[test]
fn notice_pages_have_their_headings() {
    assert!(render_private_launch_html().contains("<h1>Open with hermes webapp</h1>"));
    assert!(render_native_sign_in_done_html()
        .contains("<h1>You can return to the app</h1>"));
}
