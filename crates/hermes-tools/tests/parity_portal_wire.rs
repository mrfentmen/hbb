//! Parity oracles for `tools/connectors/portal/wire.py` @ a6d60ed.
//! Upstream ships no direct unit test for these models; the observable
//! contract is the validators in `wire.py` plus the callers that parse the
//! same shapes (`portal/client.py`, `portal/tools_cache.py`) and
//! `tests/tools/test_connector_wire_identity.py:217-232`.

use hermes_tools::portal_wire::{
    ConnectorCatalogResponse, ConnectorPolicyEffective, ConnectorPolicyLayer,
    ConnectorPolicyResponse, ConnectorPolicyWriteResponse, ConnectorTool,
    ConnectorToolsListing, PolicyBody, ToolFacet,
};
use serde_json::json;

fn tool(body: serde_json::Value) -> ConnectorTool {
    ConnectorTool::parse(&body).expect("tool must parse")
}

#[test]
fn unknown_facet_folds_to_unclassified() {
    let parsed = tool(json!({
        "slug": "gmail", "name": "Gmail", "description": "Mail",
        "facet": "superpower", "hints": [], "categories": [],
        "noAuth": false, "deprecated": false,
    }));
    assert_eq!(parsed.facet, ToolFacet::Unclassified);
    assert_eq!(parsed.to_value()["facet"], json!("unclassified"));
}

#[test]
fn facet_stays_strict_for_non_strings() {
    let err = ConnectorTool::parse(&json!({
        "slug": "gmail", "name": "G", "description": "d",
        "facet": 1, "hints": [], "categories": [],
        "noAuth": false, "deprecated": false,
    }))
    .expect_err("non-string facet must fail strict validation");
    assert!(err.to_string().contains("facet"));
}

#[test]
fn categories_lowercase_and_extra_fields_ignored() {
    let parsed = tool(json!({
        "slug": "gmail", "name": "Gmail", "description": "Mail",
        "facet": "read", "hints": ["H"], "categories": ["Mail", "GMAIL"],
        "noAuth": true, "deprecated": false, "future": "ignored",
    }));
    assert_eq!(parsed.categories, vec!["mail", "gmail"]);
    assert!(parsed.no_auth);
}

#[test]
fn no_auth_accepts_snake_case_and_dumps_alias() {
    let parsed = tool(json!({
        "slug": "gmail", "name": "Gmail", "description": "Mail",
        "facet": "write", "hints": [], "categories": [],
        "no_auth": true, "deprecated": false,
    }));
    assert!(parsed.no_auth);
    let dumped = parsed.to_value();
    assert_eq!(dumped["noAuth"], json!(true));
    assert!(dumped.get("no_auth").is_none());
}

#[test]
fn strict_types_reject_coercion() {
    let err = ConnectorTool::parse(&json!({
        "slug": "gmail", "name": "G", "description": "d",
        "facet": "read", "hints": [], "categories": [],
        "noAuth": "false", "deprecated": false,
    }))
    .expect_err("string bool must not coerce");
    assert!(err.to_string().contains("noAuth"));
}

#[test]
fn listing_accepts_toolkit_version_alias_and_round_trips() {
    let parsed = ConnectorToolsListing::parse(&json!({
        "connector": "gmail", "toolkitVersion": "v3", "etag": "e1",
        "tools": [{
            "slug": "send", "name": "Send", "description": "d",
            "facet": "write", "hints": [], "categories": ["MAIL"],
            "noAuth": false, "deprecated": false,
        }],
    }))
    .expect("listing must parse");
    assert_eq!(parsed.toolkit_version, "v3");
    assert_eq!(parsed.tools[0].categories, vec!["mail"]);
    let dumped = parsed.to_value();
    assert_eq!(dumped["toolkitVersion"], json!("v3"));
    let reparsed =
        ConnectorToolsListing::parse(&dumped).expect("alias dump must reparse");
    assert_eq!(reparsed, parsed);
}

#[test]
fn catalog_row_logo_url_defaults_to_null_and_dumps_alias() {
    let parsed = ConnectorCatalogResponse::parse(&json!({
        "connectors": [{
            "slug": "gmail", "name": "Gmail",
            "description": "Mail", "category": "mail",
        }],
    }))
    .expect("catalog must parse");
    assert_eq!(parsed.connectors[0].logo_url, None);
    assert_eq!(parsed.connectors[0].to_value()["logoUrl"], json!(null));
}

#[test]
fn policy_body_discriminates_on_mode_with_defaults() {
    let allow = PolicyBody::parse(&json!({
        "mode": "allow", "connectors": ["gmail"],
    }))
    .expect("allow body must parse");
    match &allow {
        PolicyBody::Allow(body) => {
            assert_eq!(body.connectors, vec!["gmail"]);
            assert!(body.tools.is_empty());
            assert!(body.tags.is_none());
        }
        _ => panic!("wrong variant"),
    }
    assert_eq!(allow.mode(), "allow");
    let dumped = allow.to_value();
    assert_eq!(dumped["mode"], json!("allow"));
    assert_eq!(
        PolicyBody::parse(&dumped).expect("dump must reparse").mode(),
        "allow"
    );

    let deny = PolicyBody::parse(&json!({
        "mode": "deny", "disabledConnectors": ["gmail"],
        "tools": {"gmail": {"disable": ["X"]}},
    }))
    .expect("deny body must parse");
    match deny {
        PolicyBody::Deny(body) => {
            assert_eq!(body.disabled_connectors, vec!["gmail"]);
            assert_eq!(
                body.tools["gmail"].disable,
                vec!["X".to_string()]
            );
        }
        _ => panic!("wrong variant"),
    }
}

#[test]
fn policy_body_rejects_unknown_mode() {
    let err = PolicyBody::parse(&json!({"mode": "maybe"}))
        .expect_err("unknown mode must fail");
    assert!(err.to_string().contains("mode"));
}

#[test]
fn effective_requires_version_one_and_alias_round_trip() {
    let parsed = ConnectorPolicyEffective::parse(&json!({
        "version": 1, "revision": "r1", "issuedAtMs": 7,
        "mode": "deny-all",
    }))
    .expect("effective deny-all must parse");
    assert_eq!(parsed.mode(), "deny-all");
    assert_eq!(parsed.base().revision, "r1");
    assert_eq!(parsed.base().issued_at_ms, 7);
    let dumped = parsed.to_value();
    assert_eq!(dumped["issuedAtMs"], json!(7));

    let bad = ConnectorPolicyEffective::parse(&json!({
        "version": 2, "revision": "r1", "issuedAtMs": 7,
        "mode": "deny-all",
    }))
    .expect_err("version 2 must fail");
    assert!(bad.to_string().contains("version"));
}

#[test]
fn layer_and_responses_parse_full_document() {
    let response = ConnectorPolicyResponse::parse(&json!({
        "layers": [{
            "kind": "member", "id": null,
            "body": {"mode": "unrestricted"}, "revision": "r0",
        }],
        "effective": {
            "version": 1, "revision": "r1", "issuedAtMs": 9,
            "mode": "allow", "connectors": ["gmail"],
        },
    }))
    .expect("policy response must parse");
    assert_eq!(response.layers.len(), 1);
    assert!(matches!(
        response.layers[0].body,
        PolicyBody::Unrestricted
    ));
    assert_eq!(response.effective.mode(), "allow");
    let round = ConnectorPolicyResponse::parse(&response.to_value())
        .expect("response dump must reparse");
    assert_eq!(round, response);

    let write = ConnectorPolicyWriteResponse::parse(&json!({
        "revision": "r2",
        "effective": {
            "version": 1, "revision": "r2", "issuedAtMs": 10,
            "mode": "unrestricted",
        },
    }))
    .expect("write response must parse");
    assert_eq!(write.revision, "r2");
    let kind_err = ConnectorPolicyLayer::parse(&json!({
        "kind": "bogus", "body": {"mode": "unrestricted"},
        "revision": "r0",
    }))
    .expect_err("bad kind must fail");
    assert!(kind_err.to_string().contains("kind"));
    let round = ConnectorPolicyWriteResponse::parse(&write.to_value())
        .expect("write dump must reparse");
    assert_eq!(round, write);
}
