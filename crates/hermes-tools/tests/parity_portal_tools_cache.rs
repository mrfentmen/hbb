//! Parity oracles for `tools/connectors/portal/tools_cache.py` @ a6d60ed.
//!
//! Upstream ships no dedicated test for this module; every oracle below is
//! derived from the module source itself (148 LOC): `validate_slug`
//! (client.py:51-53), `_member_key` (43-57), `_cache_path` (60-62),
//! `_cached` (65-79), `_store` (82-94), `read_tools` (97-148),
//! plus the wire shapes (`wire.py:12-39`) the cache round-trips.
//! Checks are deferred to CI (agent execution disabled).

use hermes_tools::portal_tools_cache as ptc;
use serde_json::json;

/// Serialize home-override tests: the override is process-global.
static HOME_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn with_home(tmp: &std::path::Path, f: impl FnOnce()) {
    let _guard = HOME_LOCK.lock().unwrap();
    let token = hermes_constants::home::set_hermes_home_override(Some(tmp));
    f();
    hermes_constants::home::reset_hermes_home_override(token);
}

fn temp(name: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!(
        "hermes_portal_tools_cache_{}_{name}",
        std::process::id()
    ))
}

fn sample_tool(slug: &str) -> ptc::ConnectorTool {
    ptc::ConnectorTool {
        slug: slug.to_string(),
        name: "Gmail".to_string(),
        description: "Read mail".to_string(),
        facet: ptc::ToolFacet::Read,
        hints: vec!["inbox".to_string()],
        categories: vec!["mail".to_string()],
        no_auth: false,
        deprecated: false,
    }
}

fn sample_listing(etag: &str) -> ptc::ConnectorToolsListing {
    ptc::ConnectorToolsListing {
        connector: "gmail".to_string(),
        toolkit_version: "v1".to_string(),
        etag: etag.to_string(),
        tools: vec![sample_tool("gmail_search")],
    }
}

fn jwt_with_sub(sub: &str) -> String {
    use base64::Engine as _;
    let enc = base64::engine::general_purpose::URL_SAFE_NO_PAD;
    let header = enc.encode(br#"{"alg":"none"}"#);
    let payload = enc.encode(format!(r#"{{"sub":{sub:?}}}"#).as_bytes());
    format!("{header}.{payload}.sig")
}

fn jwt_with_raw_payload(raw: &str) -> String {
    use base64::Engine as _;
    let enc = base64::engine::general_purpose::URL_SAFE_NO_PAD;
    let header = enc.encode(br#"{"alg":"none"}"#);
    let payload = enc.encode(raw.as_bytes());
    format!("{header}.{payload}.sig")
}

struct FnClient {
    origin: String,
    token: Option<String>,
    func: Box<dyn Fn(&str, Option<&str>) -> Result<ptc::ToolsOutcome, ptc::ToolsCacheError>>,
}

impl ptc::ToolsClient for FnClient {
    fn origin(&self) -> String {
        self.origin.clone()
    }
    fn authorization_token(&self) -> Option<String> {
        self.token.clone()
    }
    fn tools(
        &self,
        slug: &str,
        if_none_match: Option<&str>,
    ) -> Result<ptc::ToolsOutcome, ptc::ToolsCacheError> {
        (self.func)(slug, if_none_match)
    }
}

fn network_client(origin: &str, token: Option<String>, listing: ptc::ConnectorToolsListing) -> FnClient {
    FnClient {
        origin: origin.to_string(),
        token,
        func: Box::new(move |_slug, _etag| Ok(ptc::ToolsOutcome::Listing(listing.clone()))),
    }
}

#[test]
fn slug_accepts_lower_digits_dash_underscore() {
    for slug in ["gmail", "a", "0abc", "a1", "a-b_c", "abc-123_def", "z9_-"] {
        assert!(ptc::validate_slug(slug).is_ok(), "slug {slug}");
    }
}

#[test]
fn slug_rejects_bad_shapes_with_exact_message() {
    for slug in ["", "A", "Gmail", "-abc", "_abc", "abc!", "abc def", "a/b", "ABC", "."] {
        let err = ptc::validate_slug(slug).expect_err("must reject");
        assert_eq!(
            err,
            ptc::ToolsCacheError::InvalidConnectorSlug {
                message: "connector must be a slug".to_string()
            }
        );
        assert_eq!(err.message(), "connector must be a slug");
    }
}

#[test]
fn member_key_none_without_usable_token() {
    assert_eq!(ptc::member_key(None), None);
    assert_eq!(ptc::member_key(Some("")), None);
    assert_eq!(ptc::member_key(Some("abc")), None);
    assert_eq!(ptc::member_key(Some("a.b")), None);
    assert_eq!(ptc::member_key(Some("a.b.c.d")), None);
    assert_eq!(ptc::member_key(Some("not-a-jwt")), None);
}

#[test]
fn member_key_rejects_bad_payloads() {
    assert_eq!(ptc::member_key(Some("h!!!.p!!!.s!!!")), None);
    assert_eq!(
        ptc::member_key(Some(&jwt_with_raw_payload("not json"))),
        None
    );
    assert_eq!(ptc::member_key(Some(&jwt_with_raw_payload("[1,2]"))), None);
    assert_eq!(ptc::member_key(Some(&jwt_with_raw_payload("{}"))), None);
    assert_eq!(
        ptc::member_key(Some(&jwt_with_raw_payload(r#"{"sub":""}"#))),
        None
    );
    assert_eq!(
        ptc::member_key(Some(&jwt_with_raw_payload(r#"{"sub":123}"#))),
        None
    );
    assert_eq!(
        ptc::member_key(Some(&jwt_with_raw_payload(r#"{"nope":"x"}"#))),
        None
    );
}

#[test]
fn member_key_is_16_hex_deterministic_and_sub_scoped() {
    let a = ptc::member_key(Some(&jwt_with_sub("alice"))).expect("alice");
    let a2 = ptc::member_key(Some(&jwt_with_sub("alice"))).expect("alice again");
    let b = ptc::member_key(Some(&jwt_with_sub("bob"))).expect("bob");
    assert_eq!(a, a2);
    assert_ne!(a, b);
    assert_eq!(a.len(), 16);
    assert!(a.chars().all(|c| c.is_ascii_hexdigit()));
    assert!(b.chars().all(|c| c.is_ascii_hexdigit()));
}

#[test]
fn cache_path_uses_home_and_16_hex_segments() {
    let tmp = temp("cache_path_uses_home");
    let _ = std::fs::remove_dir_all(&tmp);
    with_home(&tmp, || {
        let path = ptc::cache_path("https://portal.test", "memberkey12345678", "gmail");
        let text = path.to_string_lossy().into_owned();
        assert!(text.contains("cache/connectors"), "{text}");
        assert!(text.ends_with("gmail.json"), "{text}");
        assert!(text.starts_with(&tmp.to_string_lossy().into_owned()), "{text}");
        let file = path.file_name().unwrap().to_string_lossy().into_owned();
        assert_eq!(file, "gmail.json");
        let member = path.parent().unwrap().file_name().unwrap().to_string_lossy().into_owned();
        assert_eq!(member, "memberkey12345678");
        let origin_dir = path.parent().unwrap().parent().unwrap();
        let origin_key = origin_dir.file_name().unwrap().to_string_lossy().into_owned();
        assert_eq!(origin_key.len(), 16);
        assert!(origin_key.chars().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(
            ptc::cache_path("https://a.test", "m", "s"),
            ptc::cache_path("https://b.test", "m", "s"),
            "origin scopes the key"
        );
    });
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn cached_none_when_missing_or_corrupt() {
    let tmp = temp("cached_none_when_missing");
    let _ = std::fs::remove_dir_all(&tmp);
    with_home(&tmp, || {
        let missing = tmp.join("nope.json");
        assert!(ptc::cached(&missing).is_none());
        let bad = tmp.join("bad.json");
        std::fs::create_dir_all(tmp.as_path()).unwrap();
        std::fs::write(&bad, "{not json").unwrap();
        assert!(ptc::cached(&bad).is_none());
        std::fs::write(&bad, "[1,2]").unwrap();
        assert!(ptc::cached(&bad).is_none());
        std::fs::write(&bad, "{}").unwrap();
        assert!(ptc::cached(&bad).is_none());
        std::fs::write(
            &bad,
            json!({"connector": "g", "toolkit_version": "v", "etag": "e", "fetched_at": 1.0}).to_string(),
        )
        .unwrap();
        assert!(ptc::cached(&bad).is_none(), "missing tools");
        std::fs::write(
            &bad,
            json!({"connector": "g", "toolkit_version": "v", "etag": "e", "fetched_at": "nope", "tools": []}).to_string(),
        )
        .unwrap();
        assert!(ptc::cached(&bad).is_none(), "bad fetched_at");
    });
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn cached_rejects_invalid_tool_strict() {
    let tmp = temp("cached_rejects_invalid_tool");
    let _ = std::fs::remove_dir_all(&tmp);
    with_home(&tmp, || {
        let path = tmp.join("t.json");
        std::fs::create_dir_all(tmp.as_path()).unwrap();
        std::fs::write(
            &path,
            json!({
                "connector": "gmail",
                "toolkit_version": "v1",
                "etag": "e1",
                "fetched_at": 100.0,
                "tools": [{"slug": "x"}],
            })
            .to_string(),
        )
        .unwrap();
        assert!(ptc::cached(&path).is_none());
    });
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn store_then_cached_round_trip() {
    let tmp = temp("store_then_cached");
    let _ = std::fs::remove_dir_all(&tmp);
    with_home(&tmp, || {
        let key = ptc::member_key(Some(&jwt_with_sub("alice"))).unwrap();
        let path = ptc::cache_path("https://portal.test", &key, "gmail");
        let entry = ptc::ToolsRead {
            connector: "gmail".to_string(),
            toolkit_version: "v1".to_string(),
            etag: "etag-1".to_string(),
            fetched_at: 1000.0,
            source: ptc::ToolSource::Network,
            stale: false,
            tools: vec![sample_tool("gmail_search")],
        };
        let stored = ptc::store(&path, &entry).expect("store");
        assert_eq!(stored.etag, "etag-1");
        let hit = ptc::cached(&path).expect("cached");
        assert_eq!(hit.connector, "gmail");
        assert_eq!(hit.toolkit_version, "v1");
        assert_eq!(hit.etag, "etag-1");
        assert_eq!(hit.fetched_at, 1000.0);
        assert_eq!(hit.source, ptc::ToolSource::Cache);
        assert!(!hit.stale);
        assert_eq!(hit.tools, entry.tools);
        let raw: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(raw["etag"].as_str(), Some("etag-1"));
        assert_eq!(raw["connector"].as_str(), Some("gmail"));
        assert_eq!(raw["tools"][0]["noAuth"], json!(false));
        assert!(raw["tools"][0].get("no_auth").is_none(), "by_alias on disk");
    });
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn read_without_member_key_hits_network_without_cache() {
    let client = network_client("https://portal.test", None, sample_listing("e1"));
    let out = ptc::read_tools_at("gmail", &client, false, 500.0).expect("network");
    assert_eq!(out.source, ptc::ToolSource::Network);
    assert!(!out.stale);
    assert_eq!(out.etag, "e1");
    assert_eq!(out.fetched_at, 500.0);
    assert_eq!(out.tools.len(), 1);
}

#[test]
fn read_without_member_key_not_modified_is_invalid_response() {
    let client = FnClient {
        origin: "https://portal.test".to_string(),
        token: None,
        func: Box::new(|_, _| Ok(ptc::ToolsOutcome::NotModified(ptc::NotModified))),
    };
    let err = ptc::read_tools_at("gmail", &client, false, 1.0).expect_err("invalid");
    assert_eq!(err, ptc::ToolsCacheError::invalid_response());
    assert_eq!(err.message(), "portal tools unavailable");
    assert_eq!(err.code(), Some("INVALID_RESPONSE"));
}

#[test]
fn read_invalid_slug_never_calls_network() {
    let client = FnClient {
        origin: "https://portal.test".to_string(),
        token: None,
        func: Box::new(|_, _| panic!("network must not run")),
    };
    let err = ptc::read_tools_at("Bad Slug!", &client, false, 1.0).expect_err("slug");
    assert_eq!(err.message(), "connector must be a slug");
}

#[test]
fn read_fresh_cache_skips_network() {
    let tmp = temp("read_fresh_cache");
    let _ = std::fs::remove_dir_all(&tmp);
    with_home(&tmp, || {
        let token = jwt_with_sub("alice");
        let key = ptc::member_key(Some(&token)).unwrap();
        let path = ptc::cache_path("https://portal.test", &key, "gmail");
        ptc::store(
            &path,
            &ptc::ToolsRead {
                connector: "gmail".to_string(),
                toolkit_version: "v1".to_string(),
                etag: "e1".to_string(),
                fetched_at: 1000.0,
                source: ptc::ToolSource::Network,
                stale: false,
                tools: vec![sample_tool("gmail_search")],
            },
        )
        .unwrap();
        let client = FnClient {
            origin: "https://portal.test".to_string(),
            token: Some(token),
            func: Box::new(|_, _| panic!("fresh cache must skip network")),
        };
        let out = ptc::read_tools_at("gmail", &client, false, 1100.0).expect("cache");
        assert_eq!(out.source, ptc::ToolSource::Cache);
        assert!(!out.stale);
        assert_eq!(out.etag, "e1");
        assert_eq!(out.fetched_at, 1000.0);
    });
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn read_expired_cache_refetches_and_rewrites() {
    let tmp = temp("read_expired_refetch");
    let _ = std::fs::remove_dir_all(&tmp);
    with_home(&tmp, || {
        let token = jwt_with_sub("alice");
        let key = ptc::member_key(Some(&token)).unwrap();
        let path = ptc::cache_path("https://portal.test", &key, "gmail");
        ptc::store(
            &path,
            &ptc::ToolsRead {
                connector: "gmail".to_string(),
                toolkit_version: "v1".to_string(),
                etag: "old".to_string(),
                fetched_at: 0.0,
                source: ptc::ToolSource::Network,
                stale: false,
                tools: vec![sample_tool("gmail_search")],
            },
        )
        .unwrap();
        let client = network_client("https://portal.test", Some(token), sample_listing("new"));
        let out = ptc::read_tools_at("gmail", &client, false, 90000.0).expect("refetch");
        assert_eq!(out.source, ptc::ToolSource::Network);
        assert_eq!(out.etag, "new");
        assert_eq!(ptc::cached(&path).expect("rewritten").etag, "new");
    });
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn read_refresh_true_bypasses_fresh_cache() {
    let tmp = temp("read_refresh_bypass");
    let _ = std::fs::remove_dir_all(&tmp);
    with_home(&tmp, || {
        let token = jwt_with_sub("alice");
        let key = ptc::member_key(Some(&token)).unwrap();
        let path = ptc::cache_path("https://portal.test", &key, "gmail");
        ptc::store(
            &path,
            &ptc::ToolsRead {
                connector: "gmail".to_string(),
                toolkit_version: "v1".to_string(),
                etag: "old".to_string(),
                fetched_at: 1000.0,
                source: ptc::ToolSource::Network,
                stale: false,
                tools: vec![sample_tool("gmail_search")],
            },
        )
        .unwrap();
        let client = network_client("https://portal.test", Some(token), sample_listing("new2"));
        let out = ptc::read_tools_at("gmail", &client, true, 1100.0).expect("refresh");
        assert_eq!(out.etag, "new2");
        assert_eq!(out.source, ptc::ToolSource::Network);
    });
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn read_future_dated_cache_refetches() {
    let tmp = temp("read_future_refetch");
    let _ = std::fs::remove_dir_all(&tmp);
    with_home(&tmp, || {
        let token = jwt_with_sub("alice");
        let key = ptc::member_key(Some(&token)).unwrap();
        let path = ptc::cache_path("https://portal.test", &key, "gmail");
        ptc::store(
            &path,
            &ptc::ToolsRead {
                connector: "gmail".to_string(),
                toolkit_version: "v1".to_string(),
                etag: "old".to_string(),
                fetched_at: 5000.0,
                source: ptc::ToolSource::Network,
                stale: false,
                tools: vec![sample_tool("gmail_search")],
            },
        )
        .unwrap();
        let client = network_client("https://portal.test", Some(token), sample_listing("new3"));
        let out = ptc::read_tools_at("gmail", &client, false, 1000.0).expect("clock skew");
        assert_eq!(out.etag, "new3");
    });
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn read_gateway_unavailable_deletes_cache() {
    let tmp = temp("read_unavailable_deletes");
    let _ = std::fs::remove_dir_all(&tmp);
    with_home(&tmp, || {
        let token = jwt_with_sub("alice");
        let key = ptc::member_key(Some(&token)).unwrap();
        let path = ptc::cache_path("https://portal.test", &key, "gmail");
        ptc::store(
            &path,
            &ptc::ToolsRead {
                connector: "gmail".to_string(),
                toolkit_version: "v1".to_string(),
                etag: "e1".to_string(),
                fetched_at: 0.0,
                source: ptc::ToolSource::Network,
                stale: false,
                tools: vec![sample_tool("gmail_search")],
            },
        )
        .unwrap();
        assert!(path.exists());
        let client = FnClient {
            origin: "https://portal.test".to_string(),
            token: Some(token),
            func: Box::new(|_, _| {
                Err(ptc::ToolsCacheError::GatewayUnavailable {
                    message: "down".to_string(),
                    code: "GATEWAY_ERROR".to_string(),
                    status: None,
                    request_id: None,
                    retryable: true,
                })
            }),
        };
        let err = ptc::read_tools_at("gmail", &client, false, 90000.0).expect_err("down");
        assert_eq!(err.message(), "down");
        assert!(!path.exists(), "unavailable deletes the file");
    });
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn read_gateway_auth_keeps_cache_and_raises() {
    let tmp = temp("read_auth_keeps");
    let _ = std::fs::remove_dir_all(&tmp);
    with_home(&tmp, || {
        let token = jwt_with_sub("alice");
        let key = ptc::member_key(Some(&token)).unwrap();
        let path = ptc::cache_path("https://portal.test", &key, "gmail");
        ptc::store(
            &path,
            &ptc::ToolsRead {
                connector: "gmail".to_string(),
                toolkit_version: "v1".to_string(),
                etag: "e1".to_string(),
                fetched_at: 0.0,
                source: ptc::ToolSource::Network,
                stale: false,
                tools: vec![sample_tool("gmail_search")],
            },
        )
        .unwrap();
        let client = FnClient {
            origin: "https://portal.test".to_string(),
            token: Some(token),
            func: Box::new(|_, _| {
                Err(ptc::ToolsCacheError::GatewayAuthError {
                    message: "no token".to_string(),
                    code: "NO_TOKEN".to_string(),
                    status: Some(401),
                    request_id: None,
                    retryable: false,
                })
            }),
        };
        let err = ptc::read_tools_at("gmail", &client, false, 90000.0).expect_err("auth");
        assert_eq!(err.code(), Some("NO_TOKEN"));
        assert!(path.exists(), "auth keeps the file");
    });
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn read_gateway_failure_falls_back_stale_when_cached() {
    let tmp = temp("read_stale_fallback");
    let _ = std::fs::remove_dir_all(&tmp);
    with_home(&tmp, || {
        let token = jwt_with_sub("alice");
        let key = ptc::member_key(Some(&token)).unwrap();
        let path = ptc::cache_path("https://portal.test", &key, "gmail");
        ptc::store(
            &path,
            &ptc::ToolsRead {
                connector: "gmail".to_string(),
                toolkit_version: "v1".to_string(),
                etag: "e1".to_string(),
                fetched_at: 0.0,
                source: ptc::ToolSource::Network,
                stale: false,
                tools: vec![sample_tool("gmail_search")],
            },
        )
        .unwrap();
        for err in [
            ptc::ToolsCacheError::PortalToolsUnavailable {
                message: "portal tools unavailable".to_string(),
                code: "TRANSPORT_ERROR".to_string(),
                status: None,
                request_id: None,
                retryable: true,
            },
            ptc::ToolsCacheError::ToolGatewayError {
                message: "boom".to_string(),
                code: "GATEWAY_ERROR".to_string(),
                status: Some(500),
                request_id: None,
                retryable: true,
            },
        ] {
            let moved = err.clone();
            let client = FnClient {
                origin: "https://portal.test".to_string(),
                token: Some(token.clone()),
                func: Box::new(move |_, _| Err(moved.clone())),
            };
            let out = ptc::read_tools_at("gmail", &client, false, 90000.0).expect("stale");
            assert!(out.stale);
            assert_eq!(out.source, ptc::ToolSource::Cache);
            assert_eq!(out.etag, "e1");
        }
        let _ = path;
    });
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn read_gateway_failure_without_cache_propagates() {
    let token = jwt_with_sub("alice");
    let client = FnClient {
        origin: "https://portal.test".to_string(),
        token: Some(token),
        func: Box::new(|_, _| {
            Err(ptc::ToolsCacheError::PortalToolsUnavailable {
                message: "portal tools unavailable".to_string(),
                code: "TRANSPORT_ERROR".to_string(),
                status: None,
                request_id: None,
                retryable: true,
            })
        }),
    };
    let tmp = temp("read_nocache_propagates");
    let _ = std::fs::remove_dir_all(&tmp);
    with_home(&tmp, || {
        let err = ptc::read_tools_at("gmail", &client, false, 90000.0).expect_err("raise");
        assert_eq!(err.code(), Some("TRANSPORT_ERROR"));
    });
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn read_not_modified_revalidates_and_rewrites() {
    let tmp = temp("read_revalidated");
    let _ = std::fs::remove_dir_all(&tmp);
    with_home(&tmp, || {
        let token = jwt_with_sub("alice");
        let key = ptc::member_key(Some(&token)).unwrap();
        let path = ptc::cache_path("https://portal.test", &key, "gmail");
        ptc::store(
            &path,
            &ptc::ToolsRead {
                connector: "gmail".to_string(),
                toolkit_version: "v1".to_string(),
                etag: "e1".to_string(),
                fetched_at: 1000.0,
                source: ptc::ToolSource::Network,
                stale: false,
                tools: vec![sample_tool("gmail_search")],
            },
        )
        .unwrap();
        let client = FnClient {
            origin: "https://portal.test".to_string(),
            token: Some(token),
            func: Box::new(|_slug, if_none| {
                assert_eq!(if_none, Some("e1"));
                Ok(ptc::ToolsOutcome::NotModified(ptc::NotModified))
            }),
        };
        let out = ptc::read_tools_at("gmail", &client, true, 2000.0).expect("revalidated");
        assert_eq!(out.source, ptc::ToolSource::Revalidated);
        assert!(!out.stale);
        assert_eq!(out.fetched_at, 2000.0);
        assert_eq!(ptc::cached(&path).expect("file").fetched_at, 2000.0);
        assert_eq!(
            ptc::cached(&path).expect("file").source,
            ptc::ToolSource::Cache
        );
    });
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn read_not_modified_without_cache_is_invalid_response() {
    let token = jwt_with_sub("alice");
    let client = FnClient {
        origin: "https://portal.test".to_string(),
        token: Some(token),
        func: Box::new(|_, _| Ok(ptc::ToolsOutcome::NotModified(ptc::NotModified))),
    };
    let tmp = temp("read_304_nocache");
    let _ = std::fs::remove_dir_all(&tmp);
    with_home(&tmp, || {
        let err = ptc::read_tools_at("gmail", &client, false, 100.0).expect_err("304 alone");
        assert_eq!(err, ptc::ToolsCacheError::invalid_response());
    });
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn tool_wire_shapes_unknown_facet_lowercase_and_alias() {
    let tmp = temp("tool_wire_shapes");
    let _ = std::fs::remove_dir_all(&tmp);
    with_home(&tmp, || {
        let path = tmp.join("wire.json");
        std::fs::create_dir_all(tmp.as_path()).unwrap();
        std::fs::write(
            &path,
            json!({
                "connector": "gmail",
                "toolkit_version": "v1",
                "etag": "e1",
                "fetched_at": 10.0,
                "tools": [{
                    "slug": "t",
                    "name": "T",
                    "description": "D",
                    "facet": "weird-future",
                    "hints": [],
                    "categories": ["Mail", "CRM"],
                    "noAuth": true,
                    "deprecated": false,
                    "extra": "ignored",
                }],
            })
            .to_string(),
        )
        .unwrap();
        let hit = ptc::cached(&path).expect("wire");
        assert_eq!(hit.tools[0].facet, ptc::ToolFacet::Unclassified);
        assert_eq!(hit.tools[0].categories, vec!["mail".to_string(), "crm".to_string()]);
        assert!(hit.tools[0].no_auth);
        std::fs::write(
            &path,
            json!({
                "connector": "gmail",
                "toolkit_version": "v1",
                "etag": "e1",
                "fetched_at": 10.0,
                "tools": [{
                    "slug": "t",
                    "name": "T",
                    "description": "D",
                    "facet": "read",
                    "hints": [],
                    "categories": [],
                    "no_auth": true,
                    "deprecated": false,
                }],
            })
            .to_string(),
        )
        .unwrap();
        assert!(ptc::cached(&path).expect("snake alias").tools[0].no_auth);
        std::fs::write(
            &path,
            json!({
                "connector": "gmail",
                "toolkit_version": "v1",
                "etag": "e1",
                "fetched_at": 10.0,
                "tools": [{
                    "slug": "t",
                    "name": "T",
                    "description": "D",
                    "facet": 1,
                    "hints": [],
                    "categories": [],
                    "noAuth": true,
                    "deprecated": false,
                }],
            })
            .to_string(),
        )
        .unwrap();
        assert!(ptc::cached(&path).is_none(), "strict facet");
    });
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn ttl_boundary_is_expired() {
    assert_eq!(ptc::TTL_SECONDS, 86400.0);
    let tmp = temp("ttl_boundary");
    let _ = std::fs::remove_dir_all(&tmp);
    with_home(&tmp, || {
        let token = jwt_with_sub("alice");
        let key = ptc::member_key(Some(&token)).unwrap();
        let path = ptc::cache_path("https://portal.test", &key, "gmail");
        ptc::store(
            &path,
            &ptc::ToolsRead {
                connector: "gmail".to_string(),
                toolkit_version: "v1".to_string(),
                etag: "old".to_string(),
                fetched_at: 0.0,
                source: ptc::ToolSource::Network,
                stale: false,
                tools: vec![sample_tool("gmail_search")],
            },
        )
        .unwrap();
        let client = network_client("https://portal.test", Some(token), sample_listing("new"));
        let out = ptc::read_tools_at("gmail", &client, false, 86400.0).expect("boundary");
        assert_eq!(out.etag, "new", "age == TTL refetches");
    });
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn read_tools_default_clock_writes_network_entry() {
    let tmp = temp("read_default_clock");
    let _ = std::fs::remove_dir_all(&tmp);
    with_home(&tmp, || {
        let token = jwt_with_sub("alice");
        let client = network_client("https://portal.test", Some(token.clone()), sample_listing("e9"));
        let out = ptc::read_tools("gmail", &client, false).expect("network");
        assert_eq!(out.source, ptc::ToolSource::Network);
        assert!(!out.stale);
        let key = ptc::member_key(Some(&token)).unwrap();
        let path = ptc::cache_path("https://portal.test", &key, "gmail");
        assert!(path.exists());
    });
    let _ = std::fs::remove_dir_all(&tmp);
}
