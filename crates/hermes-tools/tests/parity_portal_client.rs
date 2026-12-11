//! Parity oracles for `tools/connectors/portal/client.py` @ a6d60ed.
//!
//! Upstream has no dedicated `test_portal_client.py`; the observable contract
//! is in the module itself (`validate_slug`, every client method, `_request`
//! error mapping, `_parse` strictness, `_route_key`) plus the wire-identity
//! expectations in `tests/tools/test_connector_wire_identity.py`. Each test
//! below names the upstream lines it pins.
//!
//! No executable check is run by the agent: `cargo test -p hermes-tools
//! --test parity_portal_client` is deferred to CI.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard};

use hermes_tools::portal_client::{
    default_portal_base_url, parse_gateway_error, percent_encode, response_request_id,
    route_key, validate_slug, GatewayError, PortalClientError, PortalConnectorClient,
    PortalHttpResponse, PortalTransport, RemovedConnectorAccount, ToolFacet, ToolsResult,
    DEFAULT_NOUS_PORTAL_URL,
};
use hermes_tools::portal_errors::PortalError;
use serde_json::{json, Value};

/// Process-global env reads are serialized: cargo runs tests in one binary.
static ENV_LOCK: Mutex<()> = Mutex::new(());

struct EnvGuard {
    _guard: MutexGuard<'static, ()>,
    saved: Vec<(&'static str, Option<String>)>,
}

impl EnvGuard {
    fn lock() -> Self {
        Self {
            _guard: ENV_LOCK.lock().unwrap(),
            saved: Vec::new(),
        }
    }

    fn set(mut self, key: &'static str, value: &str) -> Self {
        self.saved.push((key, std::env::var(key).ok()));
        std::env::set_var(key, value);
        self
    }

    fn unset(mut self, key: &'static str) -> Self {
        self.saved.push((key, std::env::var(key).ok()));
        std::env::remove_var(key);
        self
    }
}

impl Drop for EnvGuard {
    fn drop(&mut self) {
        for (key, value) in &self.saved {
            match value {
                Some(v) => std::env::set_var(key, v),
                None => std::env::remove_var(key),
            }
        }
    }
}

#[derive(Debug)]
struct RecordedCall {
    method: String,
    url: String,
    headers: HashMap<String, String>,
    body: Option<Value>,
}

struct FakeTransport {
    calls: Mutex<Vec<RecordedCall>>,
    script: Mutex<VecDeque<Result<PortalHttpResponse, String>>>,
}

impl FakeTransport {
    fn reply(status: u16, body: Option<Value>, headers: HashMap<String, String>) -> PortalHttpResponse {
        PortalHttpResponse::new(status, body, headers)
    }

    fn ok(body: Value) -> Result<PortalHttpResponse, String> {
        Ok(Self::reply(200, Some(body), HashMap::new()))
    }
}

impl PortalTransport for FakeTransport {
    fn request(
        &self,
        method: &str,
        url: &str,
        headers: &HashMap<String, String>,
        json_body: Option<&Value>,
        _timeout_secs: f64,
    ) -> Result<PortalHttpResponse, String> {
        self.calls.lock().unwrap().push(RecordedCall {
            method: method.to_string(),
            url: url.to_string(),
            headers: headers.clone(),
            body: json_body.cloned(),
        });
        self.script
            .lock()
            .unwrap()
            .pop_front()
            .expect("fake transport script exhausted")
    }
}

fn bearer_headers() -> HashMap<String, String> {
    let mut headers = HashMap::new();
    headers.insert("Authorization".to_string(), "Bearer tok-123".to_string());
    headers
}

fn client_with(
    script: Vec<Result<PortalHttpResponse, String>>,
    authed: bool,
) -> (PortalConnectorClient, Arc<FakeTransport>) {
    let fake = Arc::new(FakeTransport {
        calls: Mutex::new(Vec::new()),
        script: Mutex::new(script.into()),
    });
    let transport: Arc<dyn PortalTransport> = fake.clone();
    let endpoint: Arc<dyn Fn() -> String + Send + Sync> =
        Arc::new(|| "https://portal.test".to_string());
    let provider: Arc<dyn Fn(&str) -> HashMap<String, String> + Send + Sync> = if authed {
        Arc::new(|_: &str| bearer_headers())
    } else {
        Arc::new(|_: &str| HashMap::new())
    };
    (
        PortalConnectorClient::new(Some(transport), Some(endpoint), Some(provider)),
        fake,
    )
}

fn account_body(connection_id: &str) -> Value {
    json!({
        "connectionId": connection_id,
        "connector": "gmail",
        "status": "active",
        "label": "Work",
        "alias": "primary",
        "active": true,
        "createdAt": "2026-01-01T00:00:00Z",
        "updatedAt": "2026-01-02T00:00:00Z",
    })
}

fn listing_body() -> Value {
    json!({
        "connector": "gmail",
        "toolkitVersion": "v3",
        "etag": "body-etag",
        "tools": [
            {
                "slug": "read_mail",
                "name": "Read mail",
                "description": "Read a message",
                "facet": "read",
                "hints": ["fast"],
                "categories": ["Mail", "READ"],
                "noAuth": false,
                "deprecated": false,
            },
            {
                "slug": "blast",
                "name": "Blast",
                "description": "Unknown facet",
                "facet": "quantum",
                "hints": [],
                "categories": [],
                "noAuth": true,
                "deprecated": true,
            },
        ],
    })
}

// ── validate_slug (client.py:51-53) ──────────────────────────────────────────

#[test]
fn slug_accepts_lowercase_digits_dashes_underscores() {
    for slug in ["gmail", "a", "0abc", "x-y_z", "a1-_9"] {
        validate_slug(slug).unwrap_or_else(|_| panic!("slug {slug:?} must validate"));
    }
}

#[test]
fn slug_rejects_anything_off_the_class() {
    for slug in ["", "Gmail", "-lead", "_lead", "a b", "a/b", "a.b", "UPPER", "ä"] {
        let err = validate_slug(slug).expect_err("slug must not validate");
        assert_eq!(err.message(), "connector must be a slug");
        assert!(err.is_invalid_connector_slug());
        assert!(err.gateway_fields().is_none());
    }
}

// ── origin / defaults ───────────────────────────────────────────────────────

#[test]
fn origin_strips_trailing_slashes() {
    let endpoint: Arc<dyn Fn() -> String + Send + Sync> =
        Arc::new(|| "https://portal.test///".to_string());
    let client = PortalConnectorClient::new(None, Some(endpoint), None);
    assert_eq!(client.origin(), "https://portal.test");
}

#[test]
fn default_endpoint_prefers_hermes_override_then_default() {
    let _env = EnvGuard::lock()
        .unset("HERMES_PORTAL_BASE_URL")
        .unset("NOUS_PORTAL_BASE_URL");
    assert_eq!(default_portal_base_url(), DEFAULT_NOUS_PORTAL_URL);

    let _env = EnvGuard::lock().set("NOUS_PORTAL_BASE_URL", "https://nous.example.com/");
    assert_eq!(default_portal_base_url(), "https://nous.example.com");

    let _env = EnvGuard::lock()
        .set("HERMES_PORTAL_BASE_URL", "https://hermes.example.com///")
        .set("NOUS_PORTAL_BASE_URL", "https://nous.example.com");
    assert_eq!(default_portal_base_url(), "https://hermes.example.com");
}

// ── authorization (client.py:87-101) ────────────────────────────────────────

#[test]
fn require_authentication_fails_without_bearer() {
    let (client, fake) = client_with(vec![], false);
    let err = client.require_authentication().expect_err("no token");
    match &err {
        PortalClientError::Gateway(GatewayError::Auth(body)) => {
            assert_eq!(body.message, "portal authorization required");
            assert_eq!(body.code, "NO_TOKEN");
            assert_eq!(body.status, Some(401));
        }
        other => panic!("expected GatewayAuthError, got {other:?}"),
    }
    assert!(fake.calls.lock().unwrap().is_empty());
}

#[test]
fn require_authentication_passes_with_bearer() {
    let (client, _) = client_with(vec![], true);
    client.require_authentication().expect("bearer set");
}

#[test]
fn authorization_token_parses_bearer_case_insensitively() {
    let (client, _) = client_with(vec![], true);
    assert_eq!(client.authorization_token().as_deref(), Some("tok-123"));

    for raw in ["bearer spaced ", "BEARER tok-123", "Bearer   tok-123  "] {
        let mut headers = HashMap::new();
        headers.insert("Authorization".to_string(), raw.to_string());
        let provider: Arc<dyn Fn(&str) -> HashMap<String, String> + Send + Sync> =
            Arc::new(move |_: &str| headers.clone());
        let endpoint: Arc<dyn Fn() -> String + Send + Sync> =
            Arc::new(|| "https://portal.test".to_string());
        let client = PortalConnectorClient::new(None, Some(endpoint), Some(provider));
        assert_eq!(client.authorization_token().as_deref(), Some("tok-123"));
    }
}

#[test]
fn authorization_token_rejects_non_bearer() {
    for raw in ["Token tok-123", "tok-123", "Bearer  "] {
        let mut headers = HashMap::new();
        headers.insert("Authorization".to_string(), raw.to_string());
        let provider: Arc<dyn Fn(&str) -> HashMap<String, String> + Send + Sync> =
            Arc::new(move |_: &str| headers.clone());
        let endpoint: Arc<dyn Fn() -> String + Send + Sync> =
            Arc::new(|| "https://portal.test".to_string());
        let client = PortalConnectorClient::new(None, Some(endpoint), Some(provider));
        assert_eq!(client.authorization_token(), None, "raw {raw:?}");
    }
}

// ── tools (client.py:103-120) ───────────────────────────────────────────────

#[test]
fn tools_rejects_bad_slug_without_touching_transport() {
    let (client, fake) = client_with(vec![], true);
    let err = client.tools("Bad Slug!", None).expect_err("bad slug");
    match &err {
        PortalClientError::Portal(portal) => assert!(portal.is_invalid_connector_slug()),
        other => panic!("expected portal slug error, got {other:?}"),
    }
    assert!(fake.calls.lock().unwrap().is_empty());
}

#[test]
fn tools_returns_not_modified_on_304() {
    let (client, fake) = client_with(
        vec![Ok(FakeTransport::reply(304, None, HashMap::new()))],
        true,
    );
    let result = client.tools("gmail", Some("etag-1")).expect("304");
    assert_eq!(result, ToolsResult::NotModified(hermes_tools::portal_client::NotModified));
    let calls = fake.calls.lock().unwrap();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].method, "GET");
    assert_eq!(
        calls[0].url,
        "https://portal.test/api/v1/connectors/gmail/tools"
    );
    assert_eq!(
        calls[0].headers.get("If-None-Match").map(String::as_str),
        Some("etag-1")
    );
}

#[test]
fn tools_listing_normalizes_facet_and_categories_and_etag() {
    let mut headers = HashMap::new();
    headers.insert("ETag".to_string(), "header-etag".to_string());
    let (client, fake) = client_with(
        vec![Ok(FakeTransport::reply(200, Some(listing_body()), headers))],
        true,
    );
    match client.tools("gmail", None).expect("listing") {
        ToolsResult::Listing(listing) => {
            assert_eq!(listing.connector, "gmail");
            assert_eq!(listing.toolkit_version, "v3");
            assert_eq!(listing.etag, "header-etag");
            assert_eq!(listing.tools.len(), 2);
            assert_eq!(listing.tools[0].facet, ToolFacet::Read);
            assert_eq!(listing.tools[0].categories, vec!["mail", "read"]);
            assert!(!listing.tools[0].no_auth);
            assert_eq!(listing.tools[1].facet, ToolFacet::Unclassified);
            assert!(listing.tools[1].no_auth);
        }
        ToolsResult::NotModified(_) => panic!("expected listing"),
    }
    assert!(fake.calls.lock().unwrap()[0]
        .headers
        .get("If-None-Match")
        .is_none());
}

#[test]
fn tools_listing_keeps_body_etag_without_header() {
    let (client, _) = client_with(vec![FakeTransport::ok(listing_body())], true);
    match client.tools("gmail", None).expect("listing") {
        ToolsResult::Listing(listing) => assert_eq!(listing.etag, "body-etag"),
        ToolsResult::NotModified(_) => panic!("expected listing"),
    }
}

#[test]
fn tools_invalid_body_is_tools_unavailable_with_request_id() {
    let mut headers = HashMap::new();
    headers.insert("x-request-id".to_string(), "bad-id".to_string());
    let (client, _) = client_with(
        vec![Ok(FakeTransport::reply(200, Some(json!([])), headers))],
        true,
    );
    let err = client.tools("gmail", None).expect_err("non-object body");
    match &err {
        PortalClientError::Portal(portal) => {
            assert_eq!(portal.message(), "portal tools unavailable");
            assert!(portal.is_portal_tools_unavailable());
            let fields = portal.gateway_fields().expect("gateway fields");
            assert_eq!(fields.code, "INVALID_RESPONSE");
            assert_eq!(fields.status, Some(200));
            assert_eq!(fields.request_id.as_deref(), Some("bad-id"));
            assert!(!fields.retryable);
        }
        other => panic!("expected PortalToolsUnavailable, got {other:?}"),
    }
}

#[test]
fn tools_rewrites_exact_tool_error_preserving_fields() {
    let body = Some(json!({"error": {"code": "BOOM", "message": "down"}}));
    let (client, _) = client_with(vec![Ok(FakeTransport::reply(503, body, HashMap::new()))], true);
    let err = client.tools("gmail", None).expect_err("503");
    match &err {
        PortalClientError::Portal(portal) => {
            assert_eq!(portal.message(), "portal tools unavailable");
            let fields = portal.gateway_fields().expect("gateway fields");
            assert_eq!(fields.code, "BOOM");
            assert_eq!(fields.status, Some(503));
            assert!(fields.retryable);
        }
        other => panic!("expected rewrite, got {other:?}"),
    }
}

#[test]
fn tools_rewrites_unavailable_missing_route_but_not_known_miss() {
    // GatewayUnavailable with a fresh code: missing route -> rewritten.
    let body = Some(json!({"error": {"code": "GONE", "message": "gone"}}));
    let (client, _) = client_with(vec![Ok(FakeTransport::reply(404, body, HashMap::new()))], true);
    let err = client.tools("gmail", None).expect_err("404 gone");
    assert!(matches!(
        err,
        PortalClientError::Portal(ref portal)
            if portal.is_portal_tools_unavailable()
    ));

    // GatewayUnavailable with connector_not_found: the known miss propagates.
    let body = Some(json!({"error": "connector_not_found"}));
    let (client, _) = client_with(vec![Ok(FakeTransport::reply(404, body, HashMap::new()))], true);
    let err = client.tools("gmail", None).expect_err("404 miss");
    match &err {
        PortalClientError::Gateway(GatewayError::Unavailable(body)) => {
            assert_eq!(body.code, "connector_not_found");
        }
        other => panic!("expected gateway passthrough, got {other:?}"),
    }
}

#[test]
fn tools_propagates_auth_failures_untouched() {
    let body = Some(json!({"error": {"code": "BAD", "message": "no"}}));
    let (client, _) = client_with(vec![Ok(FakeTransport::reply(401, body, HashMap::new()))], true);
    let err = client.tools("gmail", None).expect_err("401");
    assert!(matches!(
        err,
        PortalClientError::Gateway(GatewayError::Auth(_))
    ));
}

#[test]
fn transport_failure_is_retryable_metadata_unavailable() {
    let (client, _) = client_with(vec![Err("dial failed".to_string())], true);
    let err = client.catalog().expect_err("transport");
    match &err {
        PortalClientError::Portal(portal) => {
            assert_eq!(portal.message(), "portal connector metadata unavailable");
            assert!(portal.is_portal_connector_unavailable());
            let fields = portal.gateway_fields().expect("gateway fields");
            assert_eq!(fields.code, "TRANSPORT_ERROR");
            assert_eq!(fields.status, None);
            assert!(fields.retryable);
        }
        other => panic!("expected transport portal error, got {other:?}"),
    }
}

// ── catalog / public_catalog ────────────────────────────────────────────────

#[test]
fn catalog_parses_rows_and_ignores_unknown_fields() {
    let body = json!({
        "connectors": [
            {
                "slug": "gmail",
                "name": "Gmail",
                "description": "Mail",
                "category": "mail",
                "logoUrl": "https://example.com/g.png",
                "future": 1,
            },
            {
                "slug": "drive",
                "name": "Drive",
                "description": "Files",
                "category": "files",
            },
        ],
        "future": true,
    });
    let (client, fake) = client_with(vec![FakeTransport::ok(body)], true);
    let catalog = client.catalog().expect("catalog");
    assert_eq!(catalog.connectors.len(), 2);
    assert_eq!(
        catalog.connectors[0].logo_url.as_deref(),
        Some("https://example.com/g.png")
    );
    assert_eq!(catalog.connectors[1].logo_url, None);
    let calls = fake.calls.lock().unwrap();
    assert_eq!(calls[0].method, "GET");
    assert_eq!(
        calls[0].url,
        "https://portal.test/api/v1/connectors/catalog"
    );
    assert!(calls[0]
        .headers
        .get("Authorization")
        .is_some());
}

#[test]
fn catalog_invalid_row_is_connector_unavailable() {
    let body = json!({"connectors": [{"slug": "gmail"}]});
    let (client, _) = client_with(vec![FakeTransport::ok(body)], true);
    let err = client.catalog().expect_err("short row");
    match &err {
        PortalClientError::Portal(portal) => {
            assert_eq!(portal.message(), "portal catalog unavailable");
            assert!(portal.is_portal_connector_unavailable());
            assert!(!portal.is_portal_tools_unavailable());
            assert_eq!(
                portal.gateway_fields().expect("fields").code,
                "INVALID_RESPONSE"
            );
        }
        other => panic!("expected catalog portal error, got {other:?}"),
    }
}

#[test]
fn public_catalog_sends_no_bearer() {
    let body = json!({"connectors": []});
    let (client, fake) = client_with(vec![FakeTransport::ok(body)], false);
    let catalog = client.public_catalog().expect("public catalog");
    assert!(catalog.connectors.is_empty());
    let calls = fake.calls.lock().unwrap();
    assert_eq!(
        calls[0].url,
        "https://portal.test/api/v1/connectors/catalog/public"
    );
    assert!(calls[0].headers.get("Authorization").is_none());
    assert_eq!(
        calls[0].headers.get("Accept").map(String::as_str),
        Some("application/json")
    );
}

// ── accounts ────────────────────────────────────────────────────────────────

#[test]
fn list_accounts_returns_typed_rows() {
    let body = json!({"accounts": [account_body("c1"), account_body("c2")]});
    let (client, _) = client_with(vec![FakeTransport::ok(body)], true);
    let accounts = client.list_accounts().expect("accounts");
    assert_eq!(accounts.len(), 2);
    assert_eq!(accounts[0].connection_id, "c1");
    assert_eq!(accounts[0].status, "active");
    assert!(!accounts[0].disabled);
    let dumped = accounts[0].to_aliased();
    assert_eq!(dumped["connectionId"], json!("c1"));
    assert_eq!(dumped["connector"], json!("gmail"));
    assert_eq!(dumped["active"], json!(true));
}

#[test]
fn accounts_reject_unknown_status_and_empty_label() {
    let mut bad = account_body("c1");
    bad["status"] = json!("mystery");
    let (client, _) = client_with(vec![FakeTransport::ok(json!({"accounts": [bad]}))], true);
    let err = client.list_accounts().expect_err("bad status");
    assert_eq!(err.message(), "portal accounts unavailable");

    let mut bad = account_body("c1");
    bad["label"] = json!("");
    let (client, _) = client_with(vec![FakeTransport::ok(json!({"accounts": [bad]}))], true);
    client.list_accounts().expect_err("empty label");
}

#[test]
fn rename_account_encodes_id_and_sends_alias() {
    let (client, fake) = client_with(vec![FakeTransport::ok(account_body("a/b c"))], true);
    let account = client.rename_account("a/b c", "Primary").expect("rename");
    assert_eq!(account.alias.as_deref(), Some("primary"));
    let calls = fake.calls.lock().unwrap();
    assert_eq!(calls[0].method, "PATCH");
    assert_eq!(
        calls[0].url,
        "https://portal.test/api/v1/connectors/accounts/a%2Fb%20c"
    );
    assert_eq!(calls[0].body.as_ref().unwrap()["alias"], json!("Primary"));
}

#[test]
fn delete_account_returns_removed_shape() {
    let body = json!({
        "connectionId": "c9",
        "connector": "gmail",
        "status": "removed",
    });
    let (client, fake) = client_with(vec![FakeTransport::ok(body)], true);
    let removed: RemovedConnectorAccount = client.delete_account("c9").expect("delete");
    assert_eq!(removed.connection_id, "c9");
    assert_eq!(
        removed.to_aliased()["status"],
        json!("removed")
    );
    assert_eq!(fake.calls.lock().unwrap()[0].method, "DELETE");

    let body = json!({
        "connectionId": "c9",
        "connector": "gmail",
        "status": "active",
    });
    let (client, _) = client_with(vec![FakeTransport::ok(body)], true);
    client.delete_account("c9").expect_err("non-removed status");
}

// ── policy ──────────────────────────────────────────────────────────────────

fn allow_policy_body() -> Value {
    json!({
        "layers": [
            {
                "kind": "org",
                "body": {"mode": "deny-all"},
                "revision": "r1",
            },
        ],
        "effective": {
            "version": 1,
            "revision": "r2",
            "issuedAtMs": 1_700_000_000_000i64,
            "mode": "allow",
            "connectors": ["gmail"],
            "tools": {"gmail": {"disable": ["blast"]}},
            "tags": {"enable": ["t1"], "disable": null},
        },
    })
}

#[test]
fn policy_parses_allow_effective() {
    let (client, fake) = client_with(vec![FakeTransport::ok(allow_policy_body())], true);
    let policy = client.policy().expect("policy");
    assert_eq!(policy.layers.len(), 1);
    assert_eq!(policy.layers[0].kind, "org");
    assert_eq!(policy.layers[0].id, None);
    match &policy.effective {
        hermes_tools::portal_client::PolicyEffective::Allow {
            connectors, tools, ..
        } => {
            assert_eq!(connectors, &vec!["gmail".to_string()]);
            assert_eq!(
                tools["gmail"].disable,
                vec!["blast".to_string()]
            );
        }
        other => panic!("expected allow effective, got {other:?}"),
    }
    assert_eq!(fake.calls.lock().unwrap()[0].method, "GET");
}

#[test]
fn set_policy_puts_body_and_parses_write_response() {
    let response = json!({
        "revision": "r3",
        "effective": {
            "version": 1,
            "revision": "r3",
            "issuedAtMs": 1,
            "mode": "deny-all",
        },
    });
    let (client, fake) = client_with(vec![FakeTransport::ok(response)], true);
    let sent = json!({"mode": "deny-all"});
    let write = client.set_policy(sent.clone()).expect("set_policy");
    assert_eq!(write.revision, "r3");
    assert_eq!(write.effective.mode(), "deny-all");
    let calls = fake.calls.lock().unwrap();
    assert_eq!(calls[0].method, "PUT");
    assert_eq!(calls[0].body.as_ref().unwrap(), &sent);
}

#[test]
fn policy_rejects_unknown_mode() {
    let body = json!({
        "layers": [],
        "effective": {
            "version": 1,
            "revision": "r1",
            "issuedAtMs": 1,
            "mode": "sometimes",
        },
    });
    let (client, _) = client_with(vec![FakeTransport::ok(body)], true);
    let err = client.policy().expect_err("unknown mode");
    assert_eq!(err.message(), "portal policy unavailable");
    assert!(matches!(
        err,
        PortalClientError::Portal(ref portal)
            if portal.gateway_fields().expect("fields").code == "INVALID_RESPONSE"
    ));
}

// ── route_key / gateway parsing / misc ──────────────────────────────────────

#[test]
fn route_key_keeps_only_known_words() {
    assert_eq!(
        route_key("/api/v1/connectors/gmail/tools"),
        "portal.connectors.tools"
    );
    assert_eq!(
        route_key("/api/v1/connectors/catalog/public"),
        "portal.connectors.catalog.public"
    );
    assert_eq!(route_key("/api/v1/connectors/policy"), "portal.connectors.policy");
    assert_eq!(route_key("/api/v1/connectors/accounts/abc"), "portal.connectors.accounts");
    assert_eq!(route_key("/api/v1/nope/nothing"), "portal");
}

#[test]
fn gateway_error_shapes_follow_status_and_envelope() {
    let headers = HashMap::new();
    // Object envelope on a 400 -> exact tool error, retryable false.
    let body = json!({"error": {"code": "BAD", "message": "bad"}});
    match parse_gateway_error(400, Some(&body), &headers) {
        GatewayError::Tool(b) => {
            assert_eq!(b.code, "BAD");
            assert_eq!(b.message, "bad");
            assert!(!b.retryable);
        }
        other => panic!("expected tool, got {other:?}"),
    }
    // String envelope on the account routes.
    let body = json!({"error": "connector_not_found"});
    match parse_gateway_error(404, Some(&body), &headers) {
        GatewayError::Unavailable(b) => assert_eq!(b.code, "connector_not_found"),
        other => panic!("expected unavailable, got {other:?}"),
    }
    // 401 and 403 are auth; 409 is a conflict.
    for status in [401u16, 403] {
        assert!(matches!(
            parse_gateway_error(status, None, &headers),
            GatewayError::Auth(_)
        ));
    }
    assert!(matches!(
        parse_gateway_error(409, None, &headers),
        GatewayError::Conflict(_)
    ));
    // 5xx is retryable with a default message when the body is empty.
    match parse_gateway_error(500, None, &headers) {
        GatewayError::Tool(b) => {
            assert!(b.retryable);
            assert_eq!(b.message, "tool gateway request failed with status 500");
        }
        other => panic!("expected tool, got {other:?}"),
    }
    // 429 prefers the Retry-After header over retryAfterMs.
    let body = json!({"code": "SLOW", "message": "slow", "retryAfterMs": 2500});
    let mut headers = HashMap::new();
    headers.insert("Retry-After".to_string(), "3".to_string());
    match parse_gateway_error(429, Some(&body), &headers) {
        GatewayError::RateLimited { body, retry_after } => {
            assert_eq!(body.code, "SLOW");
            assert_eq!(retry_after, 3.0);
        }
        other => panic!("expected rate limited, got {other:?}"),
    }
    match parse_gateway_error(429, Some(&body), &HashMap::new()) {
        GatewayError::RateLimited { retry_after, .. } => assert_eq!(retry_after, 2.5),
        other => panic!("expected rate limited, got {other:?}"),
    }
}

#[test]
fn response_request_id_matches_any_case() {
    let mut headers = HashMap::new();
    headers.insert("X-Request-Id".to_string(), "abc".to_string());
    assert_eq!(response_request_id(&headers).as_deref(), Some("abc"));
    let mut headers = HashMap::new();
    headers.insert("x-request-id".to_string(), "def".to_string());
    assert_eq!(response_request_id(&headers).as_deref(), Some("def"));
    assert_eq!(response_request_id(&HashMap::new()), None);
}

#[test]
fn percent_encode_quotes_only_unreserved() {
    assert_eq!(percent_encode("abcXYZ019-_.~"), "abcXYZ019-_.~");
    assert_eq!(percent_encode("a/b c"), "a%2Fb%20c");
    assert_eq!(percent_encode(""), "");
}

#[test]
fn portal_error_predicates_mirror_except_clauses() {
    let tools: PortalError = PortalError::portal_tools_unavailable(
        "portal tools unavailable",
        hermes_tools::portal_errors::ToolGatewayErrorFields::default(),
    );
    assert!(tools.is_portal_tools_unavailable());
    assert!(tools.is_portal_connector_unavailable());
}
