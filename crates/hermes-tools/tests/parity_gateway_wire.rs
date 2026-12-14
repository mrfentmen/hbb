//! Parity oracles for `tools/connectors/gateway/wire.py` @ a6d60ed.
//!
//! Upstream ships no direct unit test for these models; the observable
//! contract is the validators in `wire.py` plus the callers that parse the
//! same shapes (`gateway/client.py`, `gateway/merge.py`) and the account
//! connect flows. Tests pin paths, error tables, alias handling, defaults,
//! strict types, Literal sets, `op`/`label` lengths, and round-trips.
//!
//! No executable check is run by the agent: `cargo test` is deferred to CI.

use hermes_tools::gateway_wire::{
    execute_error_family, execute_error_info, file_error_family, ConnectorAccount,
    ConnectorAccountsResponse, ConnectorConnectionResult, ConnectorConnectionStatus,
    ConnectorConnectionsRequest, ConnectorConnectionsResponse, ConnectorConnectionsSummary,
    ConnectorDataUse, ConnectorExecuteCall, ConnectorExecuteFailure, ConnectorExecuteRequest,
    ConnectorExecuteResponse, ConnectorExecuteResult, ConnectorExecuteSingleRequest,
    ConnectorExecuteSingleResponse, ConnectorExecuteSingleResult, ConnectorFileDescriptor,
    ConnectorFileUploadRequest, ConnectorFileUploadResponse, ConnectorInitiator,
    ConnectorListItem, ConnectorListResponse, ConnectorReturnTarget, ConnectorSchemasRequest,
    ConnectorSchemasResponse, ConnectorSearchQuery, ConnectorSearchRequest,
    ConnectorSearchResponse, ConnectorSearchResult, ConnectorToolError, ConnectorToolSchema,
    ConnectionResultStatus, ConnectionStatus, DataUseRequirement, RemovedConnectorAccount,
    CONNECTOR_ACCOUNTS_PATH, CONNECTOR_CONNECTIONS_PATH, CONNECTOR_EXECUTE_PATH,
    CONNECTOR_FILE_MAX_BYTES, CONNECTOR_FILE_UPLOAD_PATH, CONNECTOR_SCHEMAS_PATH,
    CONNECTOR_SEARCH_PATH, CONNECTORS_PATH, EXECUTE_ERROR_CODES, FILE_ERROR_FAMILIES,
};
use serde_json::json;

#[test]
fn paths_and_file_cap_match_wire() {
    assert_eq!(CONNECTORS_PATH, "v1/connectors");
    assert_eq!(CONNECTOR_SEARCH_PATH, "v1/connectors/search");
    assert_eq!(CONNECTOR_SCHEMAS_PATH, "v1/connectors/schemas");
    assert_eq!(CONNECTOR_EXECUTE_PATH, "v1/connectors/execute");
    assert_eq!(CONNECTOR_CONNECTIONS_PATH, "v1/connectors/connections");
    assert_eq!(CONNECTOR_ACCOUNTS_PATH, "v1/connectors/accounts");
    assert_eq!(CONNECTOR_FILE_UPLOAD_PATH, "v1/connectors/files/upload");
    assert_eq!(CONNECTOR_FILE_MAX_BYTES, 20 * 1024 * 1024);
}

#[test]
fn error_tables_cover_all_wire_codes() {
    assert_eq!(EXECUTE_ERROR_CODES.len(), 12);
    assert_eq!(FILE_ERROR_FAMILIES.len(), 4);
    assert_eq!(execute_error_info("TOOL_NOT_ALLOWED"), Some(("product", 403)));
    assert_eq!(execute_error_info("CONNECTION_REQUIRED"), Some(("product", 409)));
    assert_eq!(execute_error_info("CONNECTION_EXPIRED"), Some(("product", 409)));
    assert_eq!(execute_error_info("TOOL_NOT_FOUND"), Some(("product", 404)));
    assert_eq!(execute_error_info("PROVIDER_ERROR"), Some(("backend", 502)));
    assert_eq!(execute_error_info("PROVIDER_RATE_LIMITED"), Some(("backend", 429)));
    assert_eq!(execute_error_info("GATEWAY_ERROR"), Some(("backend", 500)));
    assert_eq!(execute_error_info("NOPE"), None);
    assert_eq!(file_error_family("FILE_NOT_ALLOWED"), Some("product"));
    assert_eq!(file_error_family("FILE_UPLOAD_FAILED"), Some("backend"));
    assert_eq!(file_error_family("NOPE"), None);
}

#[test]
fn execute_error_family_prefers_explicit_then_tables() {
    // Explicit gateway family wins even when the code is unknown.
    assert_eq!(execute_error_family("NOPE", Some("backend")), Some("backend".to_string()));
    assert_eq!(execute_error_family("TOOL_NOT_ALLOWED", Some("backend")), Some("backend".to_string()));
    // Unknown family falls through to the tables.
    assert_eq!(
        execute_error_family("TOOL_NOT_ALLOWED", Some("other")),
        Some("product".to_string())
    );
    assert_eq!(
        execute_error_family("CONNECTION_EXPIRED", None),
        Some("product".to_string())
    );
    assert_eq!(
        execute_error_family("PROVIDER_TIMEOUT", None),
        Some("backend".to_string())
    );
    assert_eq!(
        execute_error_family("FILE_TOO_LARGE", None),
        Some("product".to_string())
    );
    assert_eq!(
        execute_error_family("FILE_UPLOAD_FAILED", None),
        Some("backend".to_string())
    );
    assert_eq!(execute_error_family("NOPE", None), None);
    assert_eq!(execute_error_family("NOPE", Some("bogus")), None);
}

#[test]
fn search_query_alias_wins_and_extra_ignored() {
    let parsed = ConnectorSearchQuery::parse(&json!({
        "useCase": "alias-wins", "use_case": "ignored",
        "knownFields": "a,b", "future": "ignored",
    }))
    .expect("query must parse");
    assert_eq!(parsed.use_case, "alias-wins");
    assert_eq!(parsed.known_fields.as_deref(), Some("a,b"));
    assert_eq!(parsed.to_value()["useCase"], json!("alias-wins"));
    assert!(parsed.to_value().get("use_case").is_none());

    let snake = ConnectorSearchQuery::parse(&json!({"use_case": "snake"}))
        .expect("snake_case must parse");
    assert_eq!(snake.use_case, "snake");
    assert_eq!(snake.known_fields, None);

    let err = ConnectorSearchQuery::parse(&json!({})).expect_err("useCase is required");
    assert!(err.to_string().contains("useCase"));
}

#[test]
fn search_request_requires_queries_list() {
    let parsed = ConnectorSearchRequest::parse(&json!({
        "queries": [{"useCase": "u"}],
    }))
    .expect("request must parse");
    assert_eq!(parsed.queries.len(), 1);
    let round = ConnectorSearchRequest::parse(&parsed.to_value()).expect("reparse");
    assert_eq!(round, parsed);

    let err = ConnectorSearchRequest::parse(&json!({"queries": "nope"}))
        .expect_err("queries must be a list");
    assert!(err.to_string().contains("queries"));
}

#[test]
fn tool_schema_defaults_input_schema_and_dumps_alias() {
    let parsed = ConnectorToolSchema::parse(&json!({
        "connector": "gmail", "tool": "GMAIL_SEND_EMAIL",
    }))
    .expect("schema must parse");
    assert_eq!(parsed.description, "");
    assert!(parsed.input_schema.is_empty());
    let dumped = parsed.to_value();
    assert_eq!(dumped["inputSchema"], json!({}));
    assert!(dumped.get("input_schema").is_none());
    let round = ConnectorToolSchema::parse(&dumped).expect("reparse");
    assert_eq!(round, parsed);

    let err = ConnectorToolSchema::parse(&json!({
        "connector": "gmail", "tool": "T", "inputSchema": [],
    }))
    .expect_err("inputSchema must be an object");
    assert!(err.to_string().contains("inputSchema"));
}

#[test]
fn search_result_defaults_and_strict_index() {
    let parsed = ConnectorSearchResult::parse(&json!({"index": 0}))
        .expect("result must parse with defaults");
    assert_eq!(parsed.use_case, "");
    assert!(parsed.tools.is_empty());
    assert!(parsed.related_tools.is_empty());
    assert_eq!(parsed.to_value()["useCase"], json!(""));
    assert_eq!(parsed.to_value()["relatedTools"], json!([]));

    // Correlation uses array position, never wire index; index still parses.
    let positioned = ConnectorSearchResult::parse(&json!({
        "index": 7, "useCase": "u", "tools": ["T"],
    }))
    .expect("index must parse");
    assert_eq!(positioned.index, 7);

    for bad in [json!({"index": "0"}), json!({"index": 1.0}), json!({"index": null})] {
        let err = ConnectorSearchResult::parse(&bad).expect_err("index is strict");
        assert!(err.to_string().contains("index"), "{bad}");
    }
    let err = ConnectorSearchResult::parse(&json!({})).expect_err("index required");
    assert!(err.to_string().contains("index"));
}

#[test]
fn search_response_defaults_and_round_trip() {
    let parsed = ConnectorSearchResponse::parse(&json!({})).expect("empty must parse");
    assert!(parsed.results.is_empty());
    assert!(parsed.schemas.is_empty());
    assert!(parsed.next_steps.is_empty());
    let round = ConnectorSearchResponse::parse(&parsed.to_value()).expect("reparse");
    assert_eq!(round, parsed);

    let full = ConnectorSearchResponse::parse(&json!({
        "results": [{"index": 1, "useCase": "u"}],
        "schemas": {"T": {"connector": "gmail", "tool": "T"}},
        "connections": [{"connector": "gmail"}],
        "nextSteps": ["next"],
    }))
    .expect("full must parse");
    assert_eq!(full.results.len(), 1);
    assert_eq!(full.next_steps, vec!["next".to_string()]);
    assert_eq!(full.to_value()["nextSteps"], json!(["next"]));
}

#[test]
fn schemas_request_response_aliases() {
    let req = ConnectorSchemasRequest::parse(&json!({"tools": ["A", "B"]}))
        .expect("schemas request must parse");
    assert_eq!(req.tools, vec!["A".to_string(), "B".to_string()]);

    let parsed = ConnectorSchemasResponse::parse(&json!({
        "schemas": {"A": {"connector": "c", "tool": "A"}},
        "notFound": ["B"],
        "suggestions": {"B": ["A"]},
    }))
    .expect("schemas response must parse");
    assert_eq!(parsed.not_found, vec!["B".to_string()]);
    assert_eq!(parsed.suggestions["B"], vec!["A".to_string()]);
    let dumped = parsed.to_value();
    assert_eq!(dumped["notFound"], json!(["B"]));
    assert!(dumped.get("not_found").is_none());
    let round = ConnectorSchemasResponse::parse(&dumped).expect("reparse");
    assert_eq!(round, parsed);

    let snake = ConnectorSchemasResponse::parse(&json!({"not_found": ["B"]}))
        .expect("snake_case alias must parse");
    assert_eq!(snake.not_found, vec!["B".to_string()]);
}

#[test]
fn file_upload_shapes_use_aliases_and_strict_size() {
    let req = ConnectorFileUploadRequest::parse(&json!({
        "toolkit": "gmail", "tool": "T", "filename": "a.pdf",
        "mimetype": "application/pdf", "size": 10,
    }))
    .expect("upload request must parse");
    assert_eq!(req.size, 10);

    let err = ConnectorFileUploadRequest::parse(&json!({
        "toolkit": "gmail", "tool": "T", "filename": "a",
        "mimetype": "m", "size": "10",
    }))
    .expect_err("size is strict");
    assert!(err.to_string().contains("size"));

    let desc = ConnectorFileDescriptor::parse(&json!({
        "name": "a.pdf", "mimetype": "application/pdf", "s3key": "k",
    }))
    .expect("descriptor must parse");
    assert_eq!(desc.s3key, "k");

    let resp = ConnectorFileUploadResponse::parse(&json!({
        "uploadUrl": "https://up", "headers": {"a": "b"},
        "descriptor": {"name": "a.pdf", "mimetype": "m", "s3key": "k"},
        "expiresAt": "tomorrow",
    }))
    .expect("upload response must parse");
    assert_eq!(resp.upload_url, "https://up");
    assert_eq!(resp.headers["a"], "b");
    let dumped = resp.to_value();
    assert_eq!(dumped["uploadUrl"], json!("https://up"));
    assert_eq!(dumped["expiresAt"], json!("tomorrow"));
    let round = ConnectorFileUploadResponse::parse(&dumped).expect("reparse");
    assert_eq!(round, resp);
}

#[test]
fn tool_error_accepts_unknown_codes_and_failure_carries_request_id() {
    // Any string code renders: a newer gateway may add codes.
    let parsed = ConnectorToolError::parse(&json!({
        "code": "BRAND_NEW_CODE", "message": "m",
    }))
    .expect("unknown code must parse");
    assert_eq!(parsed.code, "BRAND_NEW_CODE");
    assert_eq!(parsed.connection_id, None);
    let dumped = parsed.to_value();
    assert_eq!(dumped["connectUrl"], json!(null));
    assert_eq!(dumped["connectionId"], json!(null));

    let full = ConnectorToolError::parse(&json!({
        "code": "CONNECTION_REQUIRED", "message": "connect",
        "connector": "gmail", "connectUrl": "https://l",
        "connectionId": "acct-1", "hint": "h", "family": "product",
    }))
    .expect("full error must parse");
    assert_eq!(full.connect_url.as_deref(), Some("https://l"));
    assert_eq!(full.connection_id.as_deref(), Some("acct-1"));

    let failure = ConnectorExecuteFailure::parse(&json!({
        "code": "TOOL_NOT_ALLOWED", "message": "no",
        "requestId": "r1",
    }))
    .expect("failure must parse");
    assert_eq!(failure.request_id.as_deref(), Some("r1"));
    assert_eq!(failure.to_value()["requestId"], json!("r1"));
    let round = ConnectorExecuteFailure::parse(&failure.to_value()).expect("reparse");
    assert_eq!(round, failure);
}

#[test]
fn execute_call_request_single_validate_op_and_return_to() {
    let call = ConnectorExecuteCall::parse(&json!({
        "connector": "gmail", "tool": "T", "arguments": {"a": 1},
    }))
    .expect("call must parse");
    assert!(call.arguments.contains_key("a"));
    assert_eq!(call.account, None);

    let req = ConnectorExecuteRequest::parse(&json!({
        "tools": [{"connector": "gmail", "tool": "T"}],
        "returnTo": "portal", "op": "op-1",
    }))
    .expect("execute request must parse");
    assert_eq!(req.return_to, Some(ConnectorReturnTarget::Portal));
    assert_eq!(req.to_value()["returnTo"], json!("portal"));

    let single = ConnectorExecuteSingleRequest::parse(&json!({
        "call": {"connector": "gmail", "tool": "T"},
    }))
    .expect("single request defaults");
    assert_eq!(single.return_to, None);
    assert_eq!(single.op, None);

    for bad_op in [json!(""), json!("x".repeat(129))] {
        let err = ConnectorExecuteRequest::parse(&json!({
            "tools": [], "op": bad_op,
        }))
        .expect_err("op length must be 1..=128");
        assert!(err.to_string().contains("op"));
    }
    let err = ConnectorExecuteRequest::parse(&json!({
        "tools": [], "returnTo": "nowhere",
    }))
    .expect_err("bad return target must fail");
    assert!(err.to_string().contains("returnTo"));

    let snake = ConnectorExecuteRequest::parse(&json!({
        "tools": [], "return_to": "hermes-desktop",
    }))
    .expect("snake_case return_to must parse");
    assert_eq!(snake.return_to, Some(ConnectorReturnTarget::HermesDesktop));
}

#[test]
fn data_use_requires_known_values() {
    let parsed = ConnectorDataUse::parse(&json!({"requires": ["no_training"]}))
        .expect("data use must parse");
    assert_eq!(parsed.requires, vec![DataUseRequirement::NoTraining]);
    let err = ConnectorDataUse::parse(&json!({"requires": ["forever"]}))
        .expect_err("bad requirement must fail");
    assert!(err.to_string().contains("requires"));
}

#[test]
fn single_result_response_and_execute_envelope() {
    let result = ConnectorExecuteSingleResult::parse(&json!({}))
        .expect("single result defaults");
    assert_eq!(result.connector, "");
    assert_eq!(result.data, None);
    let round = ConnectorExecuteSingleResult::parse(&result.to_value()).expect("reparse");
    assert_eq!(round, result);

    let with_data = ConnectorExecuteSingleResult::parse(&json!({
        "connector": "c", "tool": "T", "data": {"ok": true},
        "dataUse": {"requires": ["zero_retention"]},
    }))
    .expect("dataUse alias must parse");
    assert_eq!(with_data.data, Some(json!({"ok": true})));

    let resp = ConnectorExecuteSingleResponse::parse(&json!({
        "result": {"connector": "c", "tool": "T"},
    }))
    .expect("single response must parse");
    assert_eq!(resp.result.tool, "T");

    // Callers correlate by position, never wire index: default is 0.
    let entry = ConnectorExecuteResult::parse(&json!({
        "error": {"code": "CONNECTION_REQUIRED", "message": "connect gmail"},
    }))
    .expect("error entry must parse");
    assert_eq!(entry.index, 0);
    assert_eq!(entry.connector, "");
    assert_eq!(entry.error.as_ref().expect("error").code, "CONNECTION_REQUIRED");
    assert_eq!(entry.data, None);

    let envelope = ConnectorExecuteResponse::parse(&json!({
        "results": [
            {"index": 0, "connector": "c", "tool": "T", "data": 1},
            {"index": 1, "error": {"code": "TOOL_NOT_FOUND", "message": "no"}},
        ],
        "successCount": 1, "errorCount": 1, "totalCount": 2,
    }))
    .expect("envelope must parse");
    assert_eq!(envelope.success_count, 1);
    assert_eq!(envelope.total_count, 2);
    let dumped = envelope.to_value();
    assert_eq!(dumped["successCount"], json!(1));
    let round = ConnectorExecuteResponse::parse(&dumped).expect("reparse");
    assert_eq!(round, envelope);

    let empty = ConnectorExecuteResponse::parse(&json!({})).expect("empty defaults");
    assert!(empty.results.is_empty());
    assert_eq!(empty.success_count, 0);
}

#[test]
fn connections_request_names_initiator_and_validates_op() {
    let parsed = ConnectorConnectionsRequest::parse(&json!({
        "connectors": ["gmail"], "initiator": "agent_tool",
    }))
    .expect("connections request must parse");
    assert!(!parsed.reinitiate);
    assert_eq!(parsed.initiator, Some(ConnectorInitiator::AgentTool));
    assert_eq!(parsed.to_value()["initiator"], json!("agent_tool"));

    let err = ConnectorConnectionsRequest::parse(&json!({
        "connectors": ["gmail"], "initiator": "boss",
    }))
    .expect_err("bad initiator must fail");
    assert!(err.to_string().contains("initiator"));

    let aliased = ConnectorConnectionsRequest::parse(&json!({
        "connectors": ["gmail"], "connectionId": "c-1",
        "returnTo": "portal", "op": "op-9",
    }))
    .expect("aliases must parse");
    assert_eq!(aliased.connection_id.as_deref(), Some("c-1"));
}

#[test]
fn connection_result_status_is_closed_and_reinitiated_defaults() {
    let parsed = ConnectorConnectionResult::parse(&json!({
        "connector": "gmail", "status": "initiated",
        "connectUrl": "https://l",
    }))
    .expect("connection result must parse");
    assert_eq!(parsed.status, ConnectionResultStatus::Initiated);
    assert!(!parsed.reinitiated);
    assert_eq!(parsed.to_value()["connectUrl"], json!("https://l"));

    let err = ConnectorConnectionResult::parse(&json!({
        "connector": "gmail", "status": "pending",
    }))
    .expect_err("pending is not a connect-result status");
    assert!(err.to_string().contains("status"));
}

#[test]
fn list_item_defaults_and_connection_status_set() {
    let parsed = ConnectorListItem::parse(&json!({"connector": "gmail"}))
        .expect("list item defaults");
    assert!(parsed.enabled);
    assert!(!parsed.connected);
    assert_eq!(parsed.connection_status, None);
    assert!(parsed.gateway_disabled_tools.is_empty());
    assert_eq!(parsed.to_value()["disabledTools"], json!([]));

    let full = ConnectorListItem::parse(&json!({
        "connector": "gmail", "enabled": false, "connected": true,
        "connectionStatus": "active", "statusReason": "ok",
        "disabledTools": ["X"],
    }))
    .expect("full list item must parse");
    assert_eq!(full.connection_status, Some(ConnectionStatus::Active));
    let round = ConnectorListItem::parse(&full.to_value()).expect("reparse");
    assert_eq!(round, full);

    let err = ConnectorListItem::parse(&json!({
        "connector": "gmail", "connectionStatus": "bogus",
    }))
    .expect_err("bad connection status must fail");
    assert!(err.to_string().contains("connectionStatus"));

    let resp = ConnectorListResponse::parse(&json!({
        "items": [{"connector": "gmail"}], "nextCursor": "n1",
    }))
    .expect("list response must parse");
    assert_eq!(resp.next_cursor.as_deref(), Some("n1"));
    assert_eq!(resp.to_value()["nextCursor"], json!("n1"));
}

#[test]
fn account_requires_label_and_known_status_with_aliases() {
    let parsed = ConnectorAccount::parse(&json!({
        "connectionId": "c-1", "connector": "gmail", "status": "active",
        "label": "Work", "active": true,
        "createdAt": "t1", "updatedAt": "t2",
    }))
    .expect("account must parse");
    assert!(!parsed.disabled);
    assert_eq!(parsed.status, ConnectionStatus::Active);
    let dumped = parsed.to_value();
    assert_eq!(dumped["connectionId"], json!("c-1"));
    assert_eq!(dumped["createdAt"], json!("t1"));
    let round = ConnectorAccount::parse(&dumped).expect("reparse");
    assert_eq!(round, parsed);

    let err = ConnectorAccount::parse(&json!({
        "connectionId": "c-1", "connector": "gmail", "status": "active",
        "label": "", "active": true, "createdAt": "t1", "updatedAt": "t2",
    }))
    .expect_err("empty label must fail");
    assert!(err.to_string().contains("label"));

    let err = ConnectorAccount::parse(&json!({
        "connectionId": "c-1", "connector": "gmail", "status": "unknown",
        "label": "Work", "active": true, "createdAt": "t1", "updatedAt": "t2",
    }))
    .expect_err("unknown status must fail");
    assert!(err.to_string().contains("connectionStatus"));

    let resp = ConnectorAccountsResponse::parse(&json!({
        "accounts": [{
            "connectionId": "c-1", "connector": "gmail", "status": "pending",
            "label": "L", "active": false,
            "createdAt": "t1", "updatedAt": "t2",
        }],
    }))
    .expect("accounts response must parse");
    assert_eq!(resp.accounts.len(), 1);
}

#[test]
fn removed_account_status_is_fixed_and_summary_defaults() {
    let parsed = RemovedConnectorAccount::parse(&json!({
        "connectionId": "c-9", "connector": "gmail", "status": "removed",
    }))
    .expect("removed must parse");
    assert_eq!(parsed.to_value()["status"], json!("removed"));

    let err = RemovedConnectorAccount::parse(&json!({
        "connectionId": "c-9", "connector": "gmail", "status": "active",
    }))
    .expect_err("only removed is accepted");
    assert!(err.to_string().contains("status"));

    let summary = ConnectorConnectionsSummary::parse(&json!({})).expect("defaults");
    assert_eq!(summary.total, 0);
    let resp = ConnectorConnectionsResponse::parse(&json!({})).expect("defaults");
    assert!(resp.results.is_empty());
    assert_eq!(resp.summary, summary);
    let round = ConnectorConnectionsResponse::parse(&resp.to_value()).expect("reparse");
    assert_eq!(round, resp);
}

#[test]
fn strict_types_reject_coercion_and_null_for_required() {
    let err = ConnectorExecuteCall::parse(&json!({
        "connector": "gmail", "tool": "T", "arguments": [],
    }))
    .expect_err("arguments must be an object");
    assert!(err.to_string().contains("arguments"));

    let err = ConnectorConnectionStatus::parse(&json!({
        "connector": "gmail", "connected": "false",
    }))
    .expect_err("connected is strict");
    assert!(err.to_string().contains("connected"));

    let err = ConnectorFileUploadRequest::parse(&json!({
        "toolkit": "t", "tool": "T", "filename": "f",
        "mimetype": "m", "size": 1.0,
    }))
    .expect_err("1.0 is not an int");
    assert!(err.to_string().contains("size"));
}
