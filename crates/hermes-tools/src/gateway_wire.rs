//! Gateway connector wire models, ported from
//! `tools/connectors/gateway/wire.py` @ a6d60ed (306 LOC).
//!
//! Sibling note: `tools/connectors/gateway/errors.py` already lives on main
//! as `crate::gateway_errors` (envelope parsing, hints) and is not duplicated
//! here; this module owns only the request/response shapes the gateway client
//! sends and parses. Correlate results by array position, never by wire
//! `index`.
//!
//! Upstream contract mirrored here (`_Wire`: `extra="ignore"`,
//! `populate_by_name=True`):
//! - unknown fields are ignored on parse;
//! - camelCase aliases (`useCase`, `inputSchema`, `uploadUrl`, ...) and
//!   snake_case names are both accepted on parse, alias winning when both
//!   are present;
//! - dumps emit the alias form, matching `model_dump(by_alias=True)`;
//! - types are strict: no string-to-int/bool coercion, `1.0` is not an int,
//!   explicit `null` is not a missing field where a value is required;
//! - `op` is 1..=128 chars when present; `label` is non-empty;
//!   Literal fields reject values outside their sets.

use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::fmt;

/// Typed parse failure. Upstream raises pydantic `ValidationError`;
/// the message names the field and the expectation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WireError(pub String);

impl fmt::Display for WireError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for WireError {}

fn fail(expected: String) -> WireError {
    WireError(expected)
}

fn field_error(field: &str, expected: &str) -> WireError {
    fail(format!("field '{field}': expected {expected}"))
}

fn as_object(value: &Value) -> Result<&Map<String, Value>, WireError> {
    value
        .as_object()
        .ok_or_else(|| fail("response must be an object".to_string()))
}

/// Alias-aware lookup: alias wins when both spellings are present.
fn lookup<'a>(map: &'a Map<String, Value>, alias: &str, snake: &str) -> Option<&'a Value> {
    if alias == snake {
        return map.get(alias);
    }
    map.get(alias).or_else(|| map.get(snake))
}

fn required<'a>(map: &'a Map<String, Value>, field: &str) -> Result<&'a Value, WireError> {
    map.get(field)
        .ok_or_else(|| field_error(field, "a required value"))
}

fn required_str(map: &Map<String, Value>, field: &str) -> Result<String, WireError> {
    let value = required(map, field)?;
    value
        .as_str()
        .map(str::to_string)
        .ok_or_else(|| field_error(field, "a string"))
}

fn required_bool(map: &Map<String, Value>, field: &str) -> Result<bool, WireError> {
    let value = required(map, field)?;
    value.as_bool().ok_or_else(|| field_error(field, "a bool"))
}

fn required_i64(map: &Map<String, Value>, field: &str) -> Result<i64, WireError> {
    let value = required(map, field)?;
    strict_i64(value, field)
}

fn strict_i64(value: &Value, field: &str) -> Result<i64, WireError> {
    if let Some(n) = value.as_i64() {
        return Ok(n);
    }
    if let Some(n) = value.as_u64() {
        if n <= i64::MAX as u64 {
            return Ok(n as i64);
        }
    }
    Err(field_error(field, "an integer"))
}

fn required_str_list(map: &Map<String, Value>, field: &str) -> Result<Vec<String>, WireError> {
    let value = required(map, field)?;
    str_list(value, field)
}

fn str_list(value: &Value, field: &str) -> Result<Vec<String>, WireError> {
    let items = value
        .as_array()
        .ok_or_else(|| field_error(field, "a list of strings"))?;
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        match item.as_str() {
            Some(s) => out.push(s.to_string()),
            None => return Err(field_error(field, "a list of strings")),
        }
    }
    Ok(out)
}

fn optional_str(value: Option<&Value>, field: &str) -> Result<Option<String>, WireError> {
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.clone())),
        Some(_) => Err(field_error(field, "a string or null")),
    }
}

fn optional_str_list(value: Option<&Value>, field: &str) -> Result<Option<Vec<String>>, WireError> {
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(v) => Ok(Some(str_list(v, field)?)),
    }
}

fn default_str_list(map: &Map<String, Value>, field: &str) -> Result<Vec<String>, WireError> {
    match map.get(field) {
        None => Ok(Vec::new()),
        Some(Value::Null) => Err(field_error(field, "a list of strings")),
        Some(v) => str_list(v, field),
    }
}

fn default_bool(map: &Map<String, Value>, field: &str, default: bool) -> Result<bool, WireError> {
    match map.get(field) {
        None => Ok(default),
        Some(Value::Null) => Err(field_error(field, "a bool")),
        Some(Value::Bool(b)) => Ok(*b),
        Some(_) => Err(field_error(field, "a bool")),
    }
}

fn optional_data(value: Option<&Value>) -> Option<Value> {
    match value {
        None | Some(Value::Null) => None,
        Some(v) => Some(v.clone()),
    }
}

fn data_value(data: &Option<Value>) -> Value {
    data.clone().unwrap_or(Value::Null)
}

fn default_string_map(map: &Map<String, Value>, field: &str) -> Result<BTreeMap<String, Value>, WireError> {
    match map.get(field) {
        None => Ok(BTreeMap::new()),
        Some(Value::Null) => Err(field_error(field, "an object")),
        Some(Value::Object(entries)) => {
            let mut out = BTreeMap::new();
            for (k, v) in entries {
                out.insert(k.clone(), v.clone());
            }
            Ok(out)
        }
        Some(_) => Err(field_error(field, "an object")),
    }
}

/// Gateway route prefixes (`wire.py` top-level constants).
pub const CONNECTORS_PATH: &str = "v1/connectors";
pub const CONNECTOR_SEARCH_PATH: &str = "v1/connectors/search";
pub const CONNECTOR_SCHEMAS_PATH: &str = "v1/connectors/schemas";
pub const CONNECTOR_EXECUTE_PATH: &str = "v1/connectors/execute";
pub const CONNECTOR_CONNECTIONS_PATH: &str = "v1/connectors/connections";
pub const CONNECTOR_ACCOUNTS_PATH: &str = "v1/connectors/accounts";
pub const CONNECTOR_FILE_UPLOAD_PATH: &str = "v1/connectors/files/upload";
/// The gateway's cap on a staged file's declared size.
pub const CONNECTOR_FILE_MAX_BYTES: i64 = 20 * 1024 * 1024;

/// Single-call execute failures: code -> (family, HTTP status). The legacy
/// array envelope carries only `TOOL_NOT_ALLOWED`, `CONNECTION_REQUIRED`,
/// `TOOL_NOT_FOUND` and `PROVIDER_ERROR`, always under a 200.
pub const EXECUTE_ERROR_CODES: &[(&str, &str, u16)] = &[
    ("TOOL_NOT_ALLOWED", "product", 403),
    ("CONNECTION_REQUIRED", "product", 409),
    ("CONNECTION_EXPIRED", "product", 409),
    ("ALIAS_REQUIRED", "product", 422),
    ("ALIAS_UNKNOWN", "product", 422),
    ("INVALID_ARGUMENTS", "product", 422),
    ("TOOL_NOT_FOUND", "product", 404),
    ("PROVIDER_ERROR", "backend", 502),
    ("PROVIDER_RATE_LIMITED", "backend", 429),
    ("PROVIDER_TIMEOUT", "backend", 504),
    ("POLICY_UNAVAILABLE", "backend", 503),
    ("GATEWAY_ERROR", "backend", 500),
];

/// Failures the agent reports itself while staging a file input.
pub const FILE_ERROR_FAMILIES: &[(&str, &str)] = &[
    ("FILE_NOT_ALLOWED", "product"),
    ("FILE_NOT_FOUND", "product"),
    ("FILE_TOO_LARGE", "product"),
    ("FILE_UPLOAD_FAILED", "backend"),
];

/// `EXECUTE_ERROR_CODES[code]` as `(family, status)`.
pub fn execute_error_info(code: &str) -> Option<(&'static str, u16)> {
    EXECUTE_ERROR_CODES
        .iter()
        .find(|(c, _, _)| *c == code)
        .map(|(_, family, status)| (*family, *status))
}

/// `FILE_ERROR_FAMILIES[code]`.
pub fn file_error_family(code: &str) -> Option<&'static str> {
    FILE_ERROR_FAMILIES
        .iter()
        .find(|(c, _)| *c == code)
        .map(|(_, family)| *family)
}

/// The gateway's family when it sent one, else the table's; `None` for an
/// unknown code (`wire.py:execute_error_family`).
pub fn execute_error_family(code: &str, family: Option<&str>) -> Option<String> {
    if matches!(family, Some("product" | "backend")) {
        return family.map(str::to_string);
    }
    if let Some((known, _)) = execute_error_info(code) {
        return Some(known.to_string());
    }
    file_error_family(code).map(str::to_string)
}

/// The gateway's six-state account status. `INITIALIZING`/`INITIATED` both
/// arrive as `pending`; a value outside this set fails validation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnectionStatus {
    Pending,
    Active,
    Failed,
    Expired,
    Revoked,
    Inactive,
}

impl ConnectionStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Active => "active",
            Self::Failed => "failed",
            Self::Expired => "expired",
            Self::Revoked => "revoked",
            Self::Inactive => "inactive",
        }
    }

    pub fn parse(value: &Value) -> Result<Self, WireError> {
        let s = value
            .as_str()
            .ok_or_else(|| field_error("connectionStatus", "a connection status"))?;
        match s {
            "pending" => Ok(Self::Pending),
            "active" => Ok(Self::Active),
            "failed" => Ok(Self::Failed),
            "expired" => Ok(Self::Expired),
            "revoked" => Ok(Self::Revoked),
            "inactive" => Ok(Self::Inactive),
            _ => Err(field_error("connectionStatus", "a connection status")),
        }
    }
}

/// Where the vendor's done page sends the browser after consent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnectorReturnTarget {
    HermesDesktop,
    HermesDesktopDev,
    Portal,
}

impl ConnectorReturnTarget {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::HermesDesktop => "hermes-desktop",
            Self::HermesDesktopDev => "hermes-desktop-dev",
            Self::Portal => "portal",
        }
    }

    pub fn parse(value: &Value) -> Result<Self, WireError> {
        let s = value
            .as_str()
            .ok_or_else(|| field_error("returnTo", "a return target"))?;
        match s {
            "hermes-desktop" => Ok(Self::HermesDesktop),
            "hermes-desktop-dev" => Ok(Self::HermesDesktopDev),
            "portal" => Ok(Self::Portal),
            _ => Err(field_error("returnTo", "a return target")),
        }
    }
}

/// Who asked for a connect, so the gateway can attribute each minted link.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnectorInitiator {
    AgentTool,
    DesktopPage,
    CardRetry,
}

impl ConnectorInitiator {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::AgentTool => "agent_tool",
            Self::DesktopPage => "desktop_page",
            Self::CardRetry => "card_retry",
        }
    }

    pub fn parse(value: &Value) -> Result<Self, WireError> {
        let s = value
            .as_str()
            .ok_or_else(|| field_error("initiator", "a connector initiator"))?;
        match s {
            "agent_tool" => Ok(Self::AgentTool),
            "desktop_page" => Ok(Self::DesktopPage),
            "card_retry" => Ok(Self::CardRetry),
            _ => Err(field_error("initiator", "a connector initiator")),
        }
    }
}

/// What a model receiving this result must guarantee.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DataUseRequirement {
    NoTraining,
    ZeroRetention,
}

impl DataUseRequirement {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::NoTraining => "no_training",
            Self::ZeroRetention => "zero_retention",
        }
    }

    pub fn parse(value: &Value) -> Result<Self, WireError> {
        let s = value
            .as_str()
            .ok_or_else(|| field_error("requires", "a data-use requirement"))?;
        match s {
            "no_training" => Ok(Self::NoTraining),
            "zero_retention" => Ok(Self::ZeroRetention),
            _ => Err(field_error("requires", "a data-use requirement")),
        }
    }
}

/// `status` on a single connect result: `active`, `initiated` or `failed`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnectionResultStatus {
    Active,
    Initiated,
    Failed,
}

impl ConnectionResultStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Initiated => "initiated",
            Self::Failed => "failed",
        }
    }

    pub fn parse(value: &Value) -> Result<Self, WireError> {
        let s = value
            .as_str()
            .ok_or_else(|| field_error("status", "one of active, initiated, failed"))?;
        match s {
            "active" => Ok(Self::Active),
            "initiated" => Ok(Self::Initiated),
            "failed" => Ok(Self::Failed),
            _ => Err(field_error("status", "one of active, initiated, failed")),
        }
    }
}

fn parse_return_target(value: Option<&Value>) -> Result<Option<ConnectorReturnTarget>, WireError> {
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(v) => Ok(Some(ConnectorReturnTarget::parse(v)?)),
    }
}

fn parse_initiator(value: Option<&Value>) -> Result<Option<ConnectorInitiator>, WireError> {
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(v) => Ok(Some(ConnectorInitiator::parse(v)?)),
    }
}

fn parse_connection_status_opt(
    value: Option<&Value>,
) -> Result<Option<ConnectionStatus>, WireError> {
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(v) => Ok(Some(ConnectionStatus::parse(v)?)),
    }
}

fn parse_op(value: Option<&Value>) -> Result<Option<String>, WireError> {
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => {
            let len = s.chars().count();
            if (1..=128).contains(&len) {
                Ok(Some(s.clone()))
            } else {
                Err(field_error("op", "1..=128 characters"))
            }
        }
        Some(_) => Err(field_error("op", "1..=128 characters")),
    }
}

fn return_target_value(target: &Option<ConnectorReturnTarget>) -> Value {
    target.map_or(Value::Null, |t| Value::String(t.as_str().to_string()))
}

fn initiator_value(initiator: &Option<ConnectorInitiator>) -> Value {
    initiator.map_or(Value::Null, |i| Value::String(i.as_str().to_string()))
}

fn op_value(op: &Option<String>) -> Value {
    op.as_ref().map_or(Value::Null, |o| Value::String(o.clone()))
}

/// `ConnectorSearchQuery` (wire.py). `useCase` is required.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectorSearchQuery {
    pub use_case: String,
    pub known_fields: Option<String>,
}

impl ConnectorSearchQuery {
    pub fn parse(value: &Value) -> Result<Self, WireError> {
        let map = as_object(value)?;
        let use_case_value = lookup(map, "useCase", "use_case")
            .ok_or_else(|| field_error("useCase", "a required value"))?;
        let use_case = use_case_value
            .as_str()
            .map(str::to_string)
            .ok_or_else(|| field_error("useCase", "a string"))?;
        Ok(Self {
            use_case,
            known_fields: optional_str(lookup(map, "knownFields", "known_fields"), "knownFields")?,
        })
    }

    pub fn to_value(&self) -> Value {
        let mut map = Map::new();
        map.insert("useCase".to_string(), Value::String(self.use_case.clone()));
        map.insert(
            "knownFields".to_string(),
            self.known_fields
                .as_ref()
                .map_or(Value::Null, |s| Value::String(s.clone())),
        );
        Value::Object(map)
    }
}

/// `ConnectorSearchRequest` (wire.py). `queries` is required.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectorSearchRequest {
    pub queries: Vec<ConnectorSearchQuery>,
}

impl ConnectorSearchRequest {
    pub fn parse(value: &Value) -> Result<Self, WireError> {
        let map = as_object(value)?;
        let items = required(map, "queries")?
            .as_array()
            .ok_or_else(|| field_error("queries", "a list"))?;
        let mut queries = Vec::with_capacity(items.len());
        for item in items {
            queries.push(ConnectorSearchQuery::parse(item)?);
        }
        Ok(Self { queries })
    }

    pub fn to_value(&self) -> Value {
        Value::Object(
            [(
                "queries".to_string(),
                Value::Array(self.queries.iter().map(ConnectorSearchQuery::to_value).collect()),
            )]
            .into_iter()
            .collect(),
        )
    }
}

/// `ConnectorToolSchema` (wire.py).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectorToolSchema {
    pub connector: String,
    pub tool: String,
    pub description: String,
    pub input_schema: BTreeMap<String, Value>,
}

impl ConnectorToolSchema {
    pub fn parse(value: &Value) -> Result<Self, WireError> {
        let map = as_object(value)?;
        let description = match map.get("description") {
            None => String::new(),
            Some(Value::Null) => return Err(field_error("description", "a string")),
            Some(Value::String(s)) => s.clone(),
            Some(_) => return Err(field_error("description", "a string")),
        };
        Ok(Self {
            connector: required_str(map, "connector")?,
            tool: required_str(map, "tool")?,
            description,
            input_schema: match lookup(map, "inputSchema", "input_schema") {
                None => BTreeMap::new(),
                Some(Value::Null) => return Err(field_error("inputSchema", "an object")),
                Some(v) => {
                    let obj = v
                        .as_object()
                        .ok_or_else(|| field_error("inputSchema", "an object"))?;
                    obj.iter().map(|(k, val)| (k.clone(), val.clone())).collect()
                }
            },
        })
    }

    pub fn to_value(&self) -> Value {
        let mut map = Map::new();
        map.insert("connector".to_string(), Value::String(self.connector.clone()));
        map.insert("tool".to_string(), Value::String(self.tool.clone()));
        map.insert("description".to_string(), Value::String(self.description.clone()));
        map.insert(
            "inputSchema".to_string(),
            Value::Object(self.input_schema.iter().map(|(k, v)| (k.clone(), v.clone())).collect()),
        );
        Value::Object(map)
    }
}

/// `ConnectorSearchResult` (wire.py). Vendor passthrough; correlation uses
/// array position, never wire `index`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectorSearchResult {
    pub index: i64,
    pub use_case: String,
    pub tools: Vec<String>,
    pub related_tools: Vec<String>,
    pub connectors: Vec<String>,
    pub guidance: Option<String>,
    pub plan_steps: Option<Vec<String>>,
    pub pitfalls: Option<Vec<String>>,
    pub error: Option<String>,
}

impl ConnectorSearchResult {
    pub fn parse(value: &Value) -> Result<Self, WireError> {
        let map = as_object(value)?;
        let use_case = match lookup(map, "useCase", "use_case") {
            None => String::new(),
            Some(Value::Null) => return Err(field_error("useCase", "a string")),
            Some(Value::String(s)) => s.clone(),
            Some(_) => return Err(field_error("useCase", "a string")),
        };
        Ok(Self {
            index: required_i64(map, "index")?,
            use_case,
            tools: default_str_list(map, "tools")?,
            related_tools: match lookup(map, "relatedTools", "related_tools") {
                None => Vec::new(),
                Some(Value::Null) => return Err(field_error("relatedTools", "a list of strings")),
                Some(v) => str_list(v, "relatedTools")?,
            },
            connectors: default_str_list(map, "connectors")?,
            guidance: optional_str(map.get("guidance"), "guidance")?,
            plan_steps: optional_str_list(lookup(map, "planSteps", "plan_steps"), "planSteps")?,
            pitfalls: optional_str_list(map.get("pitfalls"), "pitfalls")?,
            error: optional_str(map.get("error"), "error")?,
        })
    }

    pub fn to_value(&self) -> Value {
        let mut map = Map::new();
        map.insert("index".to_string(), Value::from(self.index));
        map.insert("useCase".to_string(), Value::String(self.use_case.clone()));
        map.insert(
            "tools".to_string(),
            Value::Array(self.tools.iter().cloned().map(Value::String).collect()),
        );
        map.insert(
            "relatedTools".to_string(),
            Value::Array(self.related_tools.iter().cloned().map(Value::String).collect()),
        );
        map.insert(
            "connectors".to_string(),
            Value::Array(self.connectors.iter().cloned().map(Value::String).collect()),
        );
        map.insert(
            "guidance".to_string(),
            self.guidance.as_ref().map_or(Value::Null, |s| Value::String(s.clone())),
        );
        map.insert(
            "planSteps".to_string(),
            self.plan_steps.as_ref().map_or(Value::Null, |v| {
                Value::Array(v.iter().cloned().map(Value::String).collect())
            }),
        );
        map.insert(
            "pitfalls".to_string(),
            self.pitfalls.as_ref().map_or(Value::Null, |v| {
                Value::Array(v.iter().cloned().map(Value::String).collect())
            }),
        );
        map.insert(
            "error".to_string(),
            self.error.as_ref().map_or(Value::Null, |s| Value::String(s.clone())),
        );
        Value::Object(map)
    }
}

/// `ConnectorConnectionStatus` (wire.py).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectorConnectionStatus {
    pub connector: String,
    pub connected: bool,
    pub description: String,
}

impl ConnectorConnectionStatus {
    pub fn parse(value: &Value) -> Result<Self, WireError> {
        let map = as_object(value)?;
        let description = match map.get("description") {
            None => String::new(),
            Some(Value::Null) => return Err(field_error("description", "a string")),
            Some(Value::String(s)) => s.clone(),
            Some(_) => return Err(field_error("description", "a string")),
        };
        Ok(Self {
            connector: required_str(map, "connector")?,
            connected: default_bool(map, "connected", false)?,
            description,
        })
    }

    pub fn to_value(&self) -> Value {
        let mut map = Map::new();
        map.insert("connector".to_string(), Value::String(self.connector.clone()));
        map.insert("connected".to_string(), Value::Bool(self.connected));
        map.insert("description".to_string(), Value::String(self.description.clone()));
        Value::Object(map)
    }
}

/// `ConnectorSearchResponse` (wire.py).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ConnectorSearchResponse {
    pub results: Vec<ConnectorSearchResult>,
    pub schemas: BTreeMap<String, ConnectorToolSchema>,
    pub connections: Vec<ConnectorConnectionStatus>,
    pub next_steps: Vec<String>,
}

impl ConnectorSearchResponse {
    pub fn parse(value: &Value) -> Result<Self, WireError> {
        let map = as_object(value)?;
        let results = match map.get("results") {
            None => Vec::new(),
            Some(Value::Null) => return Err(field_error("results", "a list")),
            Some(v) => {
                let items = v.as_array().ok_or_else(|| field_error("results", "a list"))?;
                let mut out = Vec::with_capacity(items.len());
                for item in items {
                    out.push(ConnectorSearchResult::parse(item)?);
                }
                out
            }
        };
        let schemas = match map.get("schemas") {
            None => BTreeMap::new(),
            Some(Value::Null) => return Err(field_error("schemas", "an object")),
            Some(v) => {
                let entries = v.as_object().ok_or_else(|| field_error("schemas", "an object"))?;
                let mut out = BTreeMap::new();
                for (k, schema) in entries {
                    out.insert(k.clone(), ConnectorToolSchema::parse(schema)?);
                }
                out
            }
        };
        let connections = match map.get("connections") {
            None => Vec::new(),
            Some(Value::Null) => return Err(field_error("connections", "a list")),
            Some(v) => {
                let items = v.as_array().ok_or_else(|| field_error("connections", "a list"))?;
                let mut out = Vec::with_capacity(items.len());
                for item in items {
                    out.push(ConnectorConnectionStatus::parse(item)?);
                }
                out
            }
        };
        let next_steps = match lookup(map, "nextSteps", "next_steps") {
            None => Vec::new(),
            Some(Value::Null) => return Err(field_error("nextSteps", "a list of strings")),
            Some(v) => str_list(v, "nextSteps")?,
        };
        Ok(Self { results, schemas, connections, next_steps })
    }

    pub fn to_value(&self) -> Value {
        let mut map = Map::new();
        map.insert(
            "results".to_string(),
            Value::Array(self.results.iter().map(ConnectorSearchResult::to_value).collect()),
        );
        map.insert(
            "schemas".to_string(),
            Value::Object(
                self.schemas.iter().map(|(k, v)| (k.clone(), v.to_value())).collect(),
            ),
        );
        map.insert(
            "connections".to_string(),
            Value::Array(self.connections.iter().map(ConnectorConnectionStatus::to_value).collect()),
        );
        map.insert(
            "nextSteps".to_string(),
            Value::Array(self.next_steps.iter().cloned().map(Value::String).collect()),
        );
        Value::Object(map)
    }
}

/// `ConnectorSchemasRequest` (wire.py).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectorSchemasRequest {
    pub tools: Vec<String>,
}

impl ConnectorSchemasRequest {
    pub fn parse(value: &Value) -> Result<Self, WireError> {
        let map = as_object(value)?;
        Ok(Self { tools: required_str_list(map, "tools")? })
    }

    pub fn to_value(&self) -> Value {
        Value::Object(
            [(
                "tools".to_string(),
                Value::Array(self.tools.iter().cloned().map(Value::String).collect()),
            )]
            .into_iter()
            .collect(),
        )
    }
}

/// `ConnectorSchemasResponse` (wire.py).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ConnectorSchemasResponse {
    pub schemas: BTreeMap<String, ConnectorToolSchema>,
    pub not_found: Vec<String>,
    pub suggestions: BTreeMap<String, Vec<String>>,
}

impl ConnectorSchemasResponse {
    pub fn parse(value: &Value) -> Result<Self, WireError> {
        let map = as_object(value)?;
        let schemas = match map.get("schemas") {
            None => BTreeMap::new(),
            Some(Value::Null) => return Err(field_error("schemas", "an object")),
            Some(v) => {
                let entries = v.as_object().ok_or_else(|| field_error("schemas", "an object"))?;
                let mut out = BTreeMap::new();
                for (k, schema) in entries {
                    out.insert(k.clone(), ConnectorToolSchema::parse(schema)?);
                }
                out
            }
        };
        let not_found = match lookup(map, "notFound", "not_found") {
            None => Vec::new(),
            Some(Value::Null) => return Err(field_error("notFound", "a list of strings")),
            Some(v) => str_list(v, "notFound")?,
        };
        let suggestions = match map.get("suggestions") {
            None => BTreeMap::new(),
            Some(Value::Null) => return Err(field_error("suggestions", "an object")),
            Some(v) => {
                let entries = v.as_object().ok_or_else(|| field_error("suggestions", "an object"))?;
                let mut out = BTreeMap::new();
                for (k, list) in entries {
                    out.insert(k.clone(), str_list(list, "suggestions")?);
                }
                out
            }
        };
        Ok(Self { schemas, not_found, suggestions })
    }

    pub fn to_value(&self) -> Value {
        let mut map = Map::new();
        map.insert(
            "schemas".to_string(),
            Value::Object(
                self.schemas.iter().map(|(k, v)| (k.clone(), v.to_value())).collect(),
            ),
        );
        map.insert(
            "notFound".to_string(),
            Value::Array(self.not_found.iter().cloned().map(Value::String).collect()),
        );
        map.insert(
            "suggestions".to_string(),
            Value::Object(
                self.suggestions
                    .iter()
                    .map(|(k, v)| (k.clone(), Value::Array(v.iter().cloned().map(Value::String).collect())))
                    .collect(),
            ),
        );
        Value::Object(map)
    }
}

/// `ConnectorFileUploadRequest` (wire.py).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectorFileUploadRequest {
    pub toolkit: String,
    pub tool: String,
    pub filename: String,
    pub mimetype: String,
    pub size: i64,
}

impl ConnectorFileUploadRequest {
    pub fn parse(value: &Value) -> Result<Self, WireError> {
        let map = as_object(value)?;
        Ok(Self {
            toolkit: required_str(map, "toolkit")?,
            tool: required_str(map, "tool")?,
            filename: required_str(map, "filename")?,
            mimetype: required_str(map, "mimetype")?,
            size: required_i64(map, "size")?,
        })
    }

    pub fn to_value(&self) -> Value {
        let mut map = Map::new();
        map.insert("toolkit".to_string(), Value::String(self.toolkit.clone()));
        map.insert("tool".to_string(), Value::String(self.tool.clone()));
        map.insert("filename".to_string(), Value::String(self.filename.clone()));
        map.insert("mimetype".to_string(), Value::String(self.mimetype.clone()));
        map.insert("size".to_string(), Value::from(self.size));
        Value::Object(map)
    }
}

/// The value a `file_uploadable` tool input takes on the wire.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectorFileDescriptor {
    pub name: String,
    pub mimetype: String,
    pub s3key: String,
}

impl ConnectorFileDescriptor {
    pub fn parse(value: &Value) -> Result<Self, WireError> {
        let map = as_object(value)?;
        Ok(Self {
            name: required_str(map, "name")?,
            mimetype: required_str(map, "mimetype")?,
            s3key: required_str(map, "s3key")?,
        })
    }

    pub fn to_value(&self) -> Value {
        let mut map = Map::new();
        map.insert("name".to_string(), Value::String(self.name.clone()));
        map.insert("mimetype".to_string(), Value::String(self.mimetype.clone()));
        map.insert("s3key".to_string(), Value::String(self.s3key.clone()));
        Value::Object(map)
    }
}

/// `ConnectorFileUploadResponse` (wire.py).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectorFileUploadResponse {
    pub upload_url: String,
    pub headers: BTreeMap<String, String>,
    pub descriptor: ConnectorFileDescriptor,
    pub expires_at: String,
}

impl ConnectorFileUploadResponse {
    pub fn parse(value: &Value) -> Result<Self, WireError> {
        let map = as_object(value)?;
        let upload_url = match lookup(map, "uploadUrl", "upload_url") {
            None => return Err(field_error("uploadUrl", "a required value")),
            Some(Value::String(s)) => s.clone(),
            Some(_) => return Err(field_error("uploadUrl", "a string")),
        };
        let headers = match map.get("headers") {
            None => BTreeMap::new(),
            Some(Value::Null) => return Err(field_error("headers", "an object")),
            Some(v) => {
                let entries = v.as_object().ok_or_else(|| field_error("headers", "an object"))?;
                let mut out = BTreeMap::new();
                for (k, header) in entries {
                    match header.as_str() {
                        Some(s) => {
                            out.insert(k.clone(), s.to_string());
                        }
                        None => return Err(field_error("headers", "a string map")),
                    }
                }
                out
            }
        };
        let expires_at = match lookup(map, "expiresAt", "expires_at") {
            None => return Err(field_error("expiresAt", "a required value")),
            Some(Value::String(s)) => s.clone(),
            Some(_) => return Err(field_error("expiresAt", "a string")),
        };
        Ok(Self {
            upload_url,
            headers,
            descriptor: ConnectorFileDescriptor::parse(required(map, "descriptor")?)?,
            expires_at,
        })
    }

    pub fn to_value(&self) -> Value {
        let mut map = Map::new();
        map.insert("uploadUrl".to_string(), Value::String(self.upload_url.clone()));
        map.insert(
            "headers".to_string(),
            Value::Object(
                self.headers.iter().map(|(k, v)| (k.clone(), Value::String(v.clone()))).collect(),
            ),
        );
        map.insert("descriptor".to_string(), self.descriptor.to_value());
        map.insert("expiresAt".to_string(), Value::String(self.expires_at.clone()));
        Value::Object(map)
    }
}

/// `ConnectorToolError` (wire.py). `code` accepts any string: a newer
/// gateway may send codes this client does not know yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectorToolError {
    pub code: String,
    pub message: String,
    pub connector: Option<String>,
    pub connect_url: Option<String>,
    pub connection_id: Option<String>,
    pub hint: Option<String>,
    pub family: Option<String>,
}

impl ConnectorToolError {
    fn parse_map(map: &Map<String, Value>) -> Result<Self, WireError> {
        Ok(Self {
            code: required_str(map, "code")?,
            message: required_str(map, "message")?,
            connector: optional_str(map.get("connector"), "connector")?,
            connect_url: optional_str(lookup(map, "connectUrl", "connect_url"), "connectUrl")?,
            connection_id: optional_str(
                lookup(map, "connectionId", "connection_id"),
                "connectionId",
            )?,
            hint: optional_str(map.get("hint"), "hint")?,
            family: optional_str(map.get("family"), "family")?,
        })
    }

    pub fn parse(value: &Value) -> Result<Self, WireError> {
        Self::parse_map(as_object(value)?)
    }

    fn to_map(&self) -> Map<String, Value> {
        let mut map = Map::new();
        map.insert("code".to_string(), Value::String(self.code.clone()));
        map.insert("message".to_string(), Value::String(self.message.clone()));
        map.insert(
            "connector".to_string(),
            self.connector.as_ref().map_or(Value::Null, |s| Value::String(s.clone())),
        );
        map.insert(
            "connectUrl".to_string(),
            self.connect_url.as_ref().map_or(Value::Null, |s| Value::String(s.clone())),
        );
        map.insert(
            "connectionId".to_string(),
            self.connection_id.as_ref().map_or(Value::Null, |s| Value::String(s.clone())),
        );
        map.insert(
            "hint".to_string(),
            self.hint.as_ref().map_or(Value::Null, |s| Value::String(s.clone())),
        );
        map.insert(
            "family".to_string(),
            self.family.as_ref().map_or(Value::Null, |s| Value::String(s.clone())),
        );
        map
    }

    pub fn to_value(&self) -> Value {
        Value::Object(self.to_map())
    }
}

/// The body of a non-2xx single-call execute answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectorExecuteFailure {
    pub error: ConnectorToolError,
    pub request_id: Option<String>,
}

impl ConnectorExecuteFailure {
    pub fn parse(value: &Value) -> Result<Self, WireError> {
        let map = as_object(value)?;
        Ok(Self {
            error: ConnectorToolError::parse_map(map)?,
            request_id: optional_str(lookup(map, "requestId", "request_id"), "requestId")?,
        })
    }

    pub fn to_value(&self) -> Value {
        let mut map = self.error.to_map();
        map.insert(
            "requestId".to_string(),
            self.request_id.as_ref().map_or(Value::Null, |s| Value::String(s.clone())),
        );
        Value::Object(map)
    }
}

/// `ConnectorExecuteCall` (wire.py). The model picks an account with the
/// `connector_alias` argument, which the gateway strips and resolves itself;
/// `account` is never sent by hermes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectorExecuteCall {
    pub connector: String,
    pub tool: String,
    pub arguments: BTreeMap<String, Value>,
    pub account: Option<String>,
}

impl ConnectorExecuteCall {
    pub fn parse(value: &Value) -> Result<Self, WireError> {
        let map = as_object(value)?;
        Ok(Self {
            connector: required_str(map, "connector")?,
            tool: required_str(map, "tool")?,
            arguments: default_string_map(map, "arguments")?,
            account: optional_str(map.get("account"), "account")?,
        })
    }

    pub fn to_value(&self) -> Value {
        let mut map = Map::new();
        map.insert("connector".to_string(), Value::String(self.connector.clone()));
        map.insert("tool".to_string(), Value::String(self.tool.clone()));
        map.insert(
            "arguments".to_string(),
            Value::Object(self.arguments.iter().map(|(k, v)| (k.clone(), v.clone())).collect()),
        );
        map.insert(
            "account".to_string(),
            self.account.as_ref().map_or(Value::Null, |s| Value::String(s.clone())),
        );
        Value::Object(map)
    }
}

/// `ConnectorExecuteRequest` (wire.py).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectorExecuteRequest {
    pub tools: Vec<ConnectorExecuteCall>,
    pub return_to: Option<ConnectorReturnTarget>,
    pub op: Option<String>,
}

impl ConnectorExecuteRequest {
    pub fn parse(value: &Value) -> Result<Self, WireError> {
        let map = as_object(value)?;
        let items = required(map, "tools")?
            .as_array()
            .ok_or_else(|| field_error("tools", "a list"))?;
        let mut tools = Vec::with_capacity(items.len());
        for item in items {
            tools.push(ConnectorExecuteCall::parse(item)?);
        }
        Ok(Self {
            tools,
            return_to: parse_return_target(lookup(map, "returnTo", "return_to"))?,
            op: parse_op(map.get("op"))?,
        })
    }

    pub fn to_value(&self) -> Value {
        let mut map = Map::new();
        map.insert(
            "tools".to_string(),
            Value::Array(self.tools.iter().map(ConnectorExecuteCall::to_value).collect()),
        );
        map.insert("returnTo".to_string(), return_target_value(&self.return_to));
        map.insert("op".to_string(), op_value(&self.op));
        Value::Object(map)
    }
}

/// `ConnectorExecuteSingleRequest` (wire.py).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectorExecuteSingleRequest {
    pub call: ConnectorExecuteCall,
    pub return_to: Option<ConnectorReturnTarget>,
    pub op: Option<String>,
}

impl ConnectorExecuteSingleRequest {
    pub fn parse(value: &Value) -> Result<Self, WireError> {
        let map = as_object(value)?;
        Ok(Self {
            call: ConnectorExecuteCall::parse(required(map, "call")?)?,
            return_to: parse_return_target(lookup(map, "returnTo", "return_to"))?,
            op: parse_op(map.get("op"))?,
        })
    }

    pub fn to_value(&self) -> Value {
        let mut map = Map::new();
        map.insert("call".to_string(), self.call.to_value());
        map.insert("returnTo".to_string(), return_target_value(&self.return_to));
        map.insert("op".to_string(), op_value(&self.op));
        Value::Object(map)
    }
}

/// `ConnectorDataUse` (wire.py). Absent when the connector asks nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectorDataUse {
    pub requires: Vec<DataUseRequirement>,
}

impl ConnectorDataUse {
    pub fn parse(value: &Value) -> Result<Self, WireError> {
        let map = as_object(value)?;
        let items = required(map, "requires")?
            .as_array()
            .ok_or_else(|| field_error("requires", "a list"))?;
        let mut requires = Vec::with_capacity(items.len());
        for item in items {
            requires.push(DataUseRequirement::parse(item)?);
        }
        Ok(Self { requires })
    }

    pub fn to_value(&self) -> Value {
        Value::Object(
            [(
                "requires".to_string(),
                Value::Array(
                    self.requires.iter().map(|r| Value::String(r.as_str().to_string())).collect(),
                ),
            )]
            .into_iter()
            .collect(),
        )
    }
}

fn parse_data_use(value: Option<&Value>) -> Result<Option<ConnectorDataUse>, WireError> {
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(v) => Ok(Some(ConnectorDataUse::parse(v)?)),
    }
}

fn data_use_value(use_: &Option<ConnectorDataUse>) -> Value {
    use_.as_ref().map_or(Value::Null, ConnectorDataUse::to_value)
}

/// `ConnectorExecuteSingleResult` (wire.py).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectorExecuteSingleResult {
    pub connector: String,
    pub tool: String,
    pub data: Option<Value>,
    pub account: Option<String>,
    pub data_use: Option<ConnectorDataUse>,
}

impl ConnectorExecuteSingleResult {
    pub fn parse(value: &Value) -> Result<Self, WireError> {
        let map = as_object(value)?;
        let connector = match map.get("connector") {
            None => String::new(),
            Some(Value::Null) => return Err(field_error("connector", "a string")),
            Some(Value::String(s)) => s.clone(),
            Some(_) => return Err(field_error("connector", "a string")),
        };
        let tool = match map.get("tool") {
            None => String::new(),
            Some(Value::Null) => return Err(field_error("tool", "a string")),
            Some(Value::String(s)) => s.clone(),
            Some(_) => return Err(field_error("tool", "a string")),
        };
        Ok(Self {
            connector,
            tool,
            data: optional_data(map.get("data")),
            account: optional_str(map.get("account"), "account")?,
            data_use: parse_data_use(lookup(map, "dataUse", "data_use"))?,
        })
    }

    pub fn to_value(&self) -> Value {
        let mut map = Map::new();
        map.insert("connector".to_string(), Value::String(self.connector.clone()));
        map.insert("tool".to_string(), Value::String(self.tool.clone()));
        map.insert("data".to_string(), data_value(&self.data));
        map.insert(
            "account".to_string(),
            self.account.as_ref().map_or(Value::Null, |s| Value::String(s.clone())),
        );
        map.insert("dataUse".to_string(), data_use_value(&self.data_use));
        Value::Object(map)
    }
}

/// `ConnectorExecuteSingleResponse` (wire.py).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectorExecuteSingleResponse {
    pub result: ConnectorExecuteSingleResult,
}

impl ConnectorExecuteSingleResponse {
    pub fn parse(value: &Value) -> Result<Self, WireError> {
        let map = as_object(value)?;
        Ok(Self {
            result: ConnectorExecuteSingleResult::parse(required(map, "result")?)?,
        })
    }

    pub fn to_value(&self) -> Value {
        Value::Object(
            [("result".to_string(), self.result.to_value())]
                .into_iter()
                .collect(),
        )
    }
}

/// `ConnectorExecuteResult` (wire.py). Never correlate by wire index.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectorExecuteResult {
    pub index: i64,
    pub connector: String,
    pub tool: String,
    pub data: Option<Value>,
    pub error: Option<ConnectorToolError>,
    pub account: Option<String>,
    pub data_use: Option<ConnectorDataUse>,
}

impl ConnectorExecuteResult {
    pub fn parse(value: &Value) -> Result<Self, WireError> {
        let map = as_object(value)?;
        let index = match map.get("index") {
            None => 0,
            Some(Value::Null) => return Err(field_error("index", "an integer")),
            Some(v) => strict_i64(v, "index")?,
        };
        let connector = match map.get("connector") {
            None => String::new(),
            Some(Value::Null) => return Err(field_error("connector", "a string")),
            Some(Value::String(s)) => s.clone(),
            Some(_) => return Err(field_error("connector", "a string")),
        };
        let tool = match map.get("tool") {
            None => String::new(),
            Some(Value::Null) => return Err(field_error("tool", "a string")),
            Some(Value::String(s)) => s.clone(),
            Some(_) => return Err(field_error("tool", "a string")),
        };
        let error = match map.get("error") {
            None | Some(Value::Null) => None,
            Some(v) => Some(ConnectorToolError::parse(v)?),
        };
        Ok(Self {
            index,
            connector,
            tool,
            data: optional_data(map.get("data")),
            error,
            account: optional_str(map.get("account"), "account")?,
            data_use: parse_data_use(lookup(map, "dataUse", "data_use"))?,
        })
    }

    pub fn to_value(&self) -> Value {
        let mut map = Map::new();
        map.insert("index".to_string(), Value::from(self.index));
        map.insert("connector".to_string(), Value::String(self.connector.clone()));
        map.insert("tool".to_string(), Value::String(self.tool.clone()));
        map.insert("data".to_string(), data_value(&self.data));
        map.insert(
            "error".to_string(),
            self.error.as_ref().map_or(Value::Null, ConnectorToolError::to_value),
        );
        map.insert(
            "account".to_string(),
            self.account.as_ref().map_or(Value::Null, |s| Value::String(s.clone())),
        );
        map.insert("dataUse".to_string(), data_use_value(&self.data_use));
        Value::Object(map)
    }
}

/// `ConnectorExecuteResponse` (wire.py).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ConnectorExecuteResponse {
    pub results: Vec<ConnectorExecuteResult>,
    pub success_count: i64,
    pub error_count: i64,
    pub total_count: i64,
}

impl ConnectorExecuteResponse {
    pub fn parse(value: &Value) -> Result<Self, WireError> {
        let map = as_object(value)?;
        let results = match map.get("results") {
            None => Vec::new(),
            Some(Value::Null) => return Err(field_error("results", "a list")),
            Some(v) => {
                let items = v.as_array().ok_or_else(|| field_error("results", "a list"))?;
                let mut out = Vec::with_capacity(items.len());
                for item in items {
                    out.push(ConnectorExecuteResult::parse(item)?);
                }
                out
            }
        };
        let success_count = match lookup(map, "successCount", "success_count") {
            None => 0,
            Some(Value::Null) => return Err(field_error("successCount", "an integer")),
            Some(v) => strict_i64(v, "successCount")?,
        };
        let error_count = match lookup(map, "errorCount", "error_count") {
            None => 0,
            Some(Value::Null) => return Err(field_error("errorCount", "an integer")),
            Some(v) => strict_i64(v, "errorCount")?,
        };
        let total_count = match lookup(map, "totalCount", "total_count") {
            None => 0,
            Some(Value::Null) => return Err(field_error("totalCount", "an integer")),
            Some(v) => strict_i64(v, "totalCount")?,
        };
        Ok(Self { results, success_count, error_count, total_count })
    }

    pub fn to_value(&self) -> Value {
        let mut map = Map::new();
        map.insert(
            "results".to_string(),
            Value::Array(self.results.iter().map(ConnectorExecuteResult::to_value).collect()),
        );
        map.insert("successCount".to_string(), Value::from(self.success_count));
        map.insert("errorCount".to_string(), Value::from(self.error_count));
        map.insert("totalCount".to_string(), Value::from(self.total_count));
        Value::Object(map)
    }
}

/// `ConnectorConnectionsRequest` (wire.py).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectorConnectionsRequest {
    pub connectors: Vec<String>,
    pub reinitiate: bool,
    pub alias: Option<String>,
    pub connection_id: Option<String>,
    pub return_to: Option<ConnectorReturnTarget>,
    pub op: Option<String>,
    pub initiator: Option<ConnectorInitiator>,
}

impl ConnectorConnectionsRequest {
    pub fn parse(value: &Value) -> Result<Self, WireError> {
        let map = as_object(value)?;
        Ok(Self {
            connectors: required_str_list(map, "connectors")?,
            reinitiate: default_bool(map, "reinitiate", false)?,
            alias: optional_str(map.get("alias"), "alias")?,
            connection_id: optional_str(
                lookup(map, "connectionId", "connection_id"),
                "connectionId",
            )?,
            return_to: parse_return_target(lookup(map, "returnTo", "return_to"))?,
            op: parse_op(map.get("op"))?,
            initiator: parse_initiator(map.get("initiator"))?,
        })
    }

    pub fn to_value(&self) -> Value {
        let mut map = Map::new();
        map.insert(
            "connectors".to_string(),
            Value::Array(self.connectors.iter().cloned().map(Value::String).collect()),
        );
        map.insert("reinitiate".to_string(), Value::Bool(self.reinitiate));
        map.insert(
            "alias".to_string(),
            self.alias.as_ref().map_or(Value::Null, |s| Value::String(s.clone())),
        );
        map.insert(
            "connectionId".to_string(),
            self.connection_id.as_ref().map_or(Value::Null, |s| Value::String(s.clone())),
        );
        map.insert("returnTo".to_string(), return_target_value(&self.return_to));
        map.insert("op".to_string(), op_value(&self.op));
        map.insert("initiator".to_string(), initiator_value(&self.initiator));
        Value::Object(map)
    }
}

/// `ConnectorConnectionResult` (wire.py).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectorConnectionResult {
    pub connector: String,
    pub status: ConnectionResultStatus,
    pub connect_url: Option<String>,
    pub connection_id: Option<String>,
    pub alias: Option<String>,
    pub instruction: Option<String>,
    pub status_reason: Option<String>,
    pub reinitiated: bool,
}

impl ConnectorConnectionResult {
    pub fn parse(value: &Value) -> Result<Self, WireError> {
        let map = as_object(value)?;
        Ok(Self {
            connector: required_str(map, "connector")?,
            status: ConnectionResultStatus::parse(required(map, "status")?)?,
            connect_url: optional_str(lookup(map, "connectUrl", "connect_url"), "connectUrl")?,
            connection_id: optional_str(
                lookup(map, "connectionId", "connection_id"),
                "connectionId",
            )?,
            alias: optional_str(map.get("alias"), "alias")?,
            instruction: optional_str(map.get("instruction"), "instruction")?,
            status_reason: optional_str(
                lookup(map, "statusReason", "status_reason"),
                "statusReason",
            )?,
            reinitiated: default_bool(map, "reinitiated", false)?,
        })
    }

    pub fn to_value(&self) -> Value {
        let mut map = Map::new();
        map.insert("connector".to_string(), Value::String(self.connector.clone()));
        map.insert("status".to_string(), Value::String(self.status.as_str().to_string()));
        map.insert(
            "connectUrl".to_string(),
            self.connect_url.as_ref().map_or(Value::Null, |s| Value::String(s.clone())),
        );
        map.insert(
            "connectionId".to_string(),
            self.connection_id.as_ref().map_or(Value::Null, |s| Value::String(s.clone())),
        );
        map.insert(
            "alias".to_string(),
            self.alias.as_ref().map_or(Value::Null, |s| Value::String(s.clone())),
        );
        map.insert(
            "instruction".to_string(),
            self.instruction.as_ref().map_or(Value::Null, |s| Value::String(s.clone())),
        );
        map.insert(
            "statusReason".to_string(),
            self.status_reason.as_ref().map_or(Value::Null, |s| Value::String(s.clone())),
        );
        map.insert("reinitiated".to_string(), Value::Bool(self.reinitiated));
        Value::Object(map)
    }
}

/// `ConnectorListItem` (wire.py).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectorListItem {
    pub connector: String,
    pub enabled: bool,
    pub connected: bool,
    pub connection_status: Option<ConnectionStatus>,
    pub status_reason: Option<String>,
    pub gateway_disabled_tools: Vec<String>,
}

impl ConnectorListItem {
    pub fn parse(value: &Value) -> Result<Self, WireError> {
        let map = as_object(value)?;
        Ok(Self {
            connector: required_str(map, "connector")?,
            enabled: default_bool(map, "enabled", true)?,
            connected: default_bool(map, "connected", false)?,
            connection_status: parse_connection_status_opt(lookup(
                map,
                "connectionStatus",
                "connection_status",
            ))?,
            status_reason: optional_str(
                lookup(map, "statusReason", "status_reason"),
                "statusReason",
            )?,
            gateway_disabled_tools: match lookup(map, "disabledTools", "gateway_disabled_tools") {
                None => Vec::new(),
                Some(Value::Null) => return Err(field_error("disabledTools", "a list of strings")),
                Some(v) => str_list(v, "disabledTools")?,
            },
        })
    }

    pub fn to_value(&self) -> Value {
        let mut map = Map::new();
        map.insert("connector".to_string(), Value::String(self.connector.clone()));
        map.insert("enabled".to_string(), Value::Bool(self.enabled));
        map.insert("connected".to_string(), Value::Bool(self.connected));
        map.insert(
            "connectionStatus".to_string(),
            self.connection_status.map_or(Value::Null, |s| Value::String(s.as_str().to_string())),
        );
        map.insert(
            "statusReason".to_string(),
            self.status_reason.as_ref().map_or(Value::Null, |s| Value::String(s.clone())),
        );
        map.insert(
            "disabledTools".to_string(),
            Value::Array(self.gateway_disabled_tools.iter().cloned().map(Value::String).collect()),
        );
        Value::Object(map)
    }
}

/// `ConnectorListResponse` (wire.py).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectorListResponse {
    pub items: Vec<ConnectorListItem>,
    pub next_cursor: Option<String>,
}

impl ConnectorListResponse {
    pub fn parse(value: &Value) -> Result<Self, WireError> {
        let map = as_object(value)?;
        let items = required(map, "items")?
            .as_array()
            .ok_or_else(|| field_error("items", "a list"))?;
        let mut out = Vec::with_capacity(items.len());
        for item in items {
            out.push(ConnectorListItem::parse(item)?);
        }
        Ok(Self {
            items: out,
            next_cursor: optional_str(lookup(map, "nextCursor", "next_cursor"), "nextCursor")?,
        })
    }

    pub fn to_value(&self) -> Value {
        let mut map = Map::new();
        map.insert(
            "items".to_string(),
            Value::Array(self.items.iter().map(ConnectorListItem::to_value).collect()),
        );
        map.insert(
            "nextCursor".to_string(),
            self.next_cursor.as_ref().map_or(Value::Null, |s| Value::String(s.clone())),
        );
        Value::Object(map)
    }
}

/// `ConnectorAccount` (wire.py). Present only once the session binds an
/// account; `label` is non-empty; `active` marks the newest active account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectorAccount {
    pub connection_id: String,
    pub connector: String,
    pub status: ConnectionStatus,
    pub status_reason: Option<String>,
    pub label: String,
    pub alias: Option<String>,
    pub active: bool,
    pub disabled: bool,
    pub created_at: String,
    pub updated_at: String,
}

impl ConnectorAccount {
    pub fn parse(value: &Value) -> Result<Self, WireError> {
        let map = as_object(value)?;
        let connection_id = match lookup(map, "connectionId", "connection_id") {
            None => return Err(field_error("connectionId", "a required value")),
            Some(Value::String(s)) => s.clone(),
            Some(_) => return Err(field_error("connectionId", "a string")),
        };
        let status = match map.get("status") {
            None => return Err(field_error("status", "a required value")),
            Some(v) => ConnectionStatus::parse(v)?,
        };
        let label = match required(map, "label")? {
            Value::String(s) if !s.is_empty() => s.clone(),
            _ => return Err(field_error("label", "a non-empty string")),
        };
        let created_at = match lookup(map, "createdAt", "created_at") {
            None => return Err(field_error("createdAt", "a required value")),
            Some(Value::String(s)) => s.clone(),
            Some(_) => return Err(field_error("createdAt", "a string")),
        };
        let updated_at = match lookup(map, "updatedAt", "updated_at") {
            None => return Err(field_error("updatedAt", "a required value")),
            Some(Value::String(s)) => s.clone(),
            Some(_) => return Err(field_error("updatedAt", "a string")),
        };
        Ok(Self {
            connection_id,
            connector: required_str(map, "connector")?,
            status,
            status_reason: optional_str(
                lookup(map, "statusReason", "status_reason"),
                "statusReason",
            )?,
            label,
            alias: optional_str(map.get("alias"), "alias")?,
            active: required_bool(map, "active")?,
            disabled: default_bool(map, "disabled", false)?,
            created_at,
            updated_at,
        })
    }

    pub fn to_value(&self) -> Value {
        let mut map = Map::new();
        map.insert("connectionId".to_string(), Value::String(self.connection_id.clone()));
        map.insert("connector".to_string(), Value::String(self.connector.clone()));
        map.insert("status".to_string(), Value::String(self.status.as_str().to_string()));
        map.insert(
            "statusReason".to_string(),
            self.status_reason.as_ref().map_or(Value::Null, |s| Value::String(s.clone())),
        );
        map.insert("label".to_string(), Value::String(self.label.clone()));
        map.insert(
            "alias".to_string(),
            self.alias.as_ref().map_or(Value::Null, |s| Value::String(s.clone())),
        );
        map.insert("active".to_string(), Value::Bool(self.active));
        map.insert("disabled".to_string(), Value::Bool(self.disabled));
        map.insert("createdAt".to_string(), Value::String(self.created_at.clone()));
        map.insert("updatedAt".to_string(), Value::String(self.updated_at.clone()));
        Value::Object(map)
    }
}

/// `ConnectorAccountsResponse` (wire.py).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectorAccountsResponse {
    pub accounts: Vec<ConnectorAccount>,
}

impl ConnectorAccountsResponse {
    pub fn parse(value: &Value) -> Result<Self, WireError> {
        let map = as_object(value)?;
        let items = required(map, "accounts")?
            .as_array()
            .ok_or_else(|| field_error("accounts", "a list"))?;
        let mut accounts = Vec::with_capacity(items.len());
        for item in items {
            accounts.push(ConnectorAccount::parse(item)?);
        }
        Ok(Self { accounts })
    }

    pub fn to_value(&self) -> Value {
        Value::Object(
            [(
                "accounts".to_string(),
                Value::Array(self.accounts.iter().map(ConnectorAccount::to_value).collect()),
            )]
            .into_iter()
            .collect(),
        )
    }
}

/// `RemovedConnectorAccount` (wire.py). `status` is always `"removed"`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemovedConnectorAccount {
    pub connection_id: String,
    pub connector: String,
}

impl RemovedConnectorAccount {
    pub fn parse(value: &Value) -> Result<Self, WireError> {
        let map = as_object(value)?;
        let connection_id = match lookup(map, "connectionId", "connection_id") {
            None => return Err(field_error("connectionId", "a required value")),
            Some(Value::String(s)) => s.clone(),
            Some(_) => return Err(field_error("connectionId", "a string")),
        };
        match map.get("status") {
            Some(Value::String(s)) if s == "removed" => {}
            _ => return Err(field_error("status", r#"the string "removed""#)),
        }
        Ok(Self {
            connection_id,
            connector: required_str(map, "connector")?,
        })
    }

    pub fn to_value(&self) -> Value {
        let mut map = Map::new();
        map.insert("connectionId".to_string(), Value::String(self.connection_id.clone()));
        map.insert("connector".to_string(), Value::String(self.connector.clone()));
        map.insert("status".to_string(), Value::String("removed".to_string()));
        Value::Object(map)
    }
}

/// `ConnectorConnectionsSummary` (wire.py).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ConnectorConnectionsSummary {
    pub total: i64,
    pub active: i64,
    pub initiated: i64,
    pub failed: i64,
}

impl ConnectorConnectionsSummary {
    pub fn parse(value: &Value) -> Result<Self, WireError> {
        let map = as_object(value)?;
        Ok(Self {
            total: match map.get("total") {
                None => 0,
                Some(Value::Null) => return Err(field_error("total", "an integer")),
                Some(v) => strict_i64(v, "total")?,
            },
            active: match map.get("active") {
                None => 0,
                Some(Value::Null) => return Err(field_error("active", "an integer")),
                Some(v) => strict_i64(v, "active")?,
            },
            initiated: match map.get("initiated") {
                None => 0,
                Some(Value::Null) => return Err(field_error("initiated", "an integer")),
                Some(v) => strict_i64(v, "initiated")?,
            },
            failed: match map.get("failed") {
                None => 0,
                Some(Value::Null) => return Err(field_error("failed", "an integer")),
                Some(v) => strict_i64(v, "failed")?,
            },
        })
    }

    pub fn to_value(&self) -> Value {
        let mut map = Map::new();
        map.insert("total".to_string(), Value::from(self.total));
        map.insert("active".to_string(), Value::from(self.active));
        map.insert("initiated".to_string(), Value::from(self.initiated));
        map.insert("failed".to_string(), Value::from(self.failed));
        Value::Object(map)
    }
}

/// `ConnectorConnectionsResponse` (wire.py).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectorConnectionsResponse {
    pub results: Vec<ConnectorConnectionResult>,
    pub summary: ConnectorConnectionsSummary,
}

impl Default for ConnectorConnectionsResponse {
    fn default() -> Self {
        Self {
            results: Vec::new(),
            summary: ConnectorConnectionsSummary::default(),
        }
    }
}

impl ConnectorConnectionsResponse {
    pub fn parse(value: &Value) -> Result<Self, WireError> {
        let map = as_object(value)?;
        let results = match map.get("results") {
            None => Vec::new(),
            Some(Value::Null) => return Err(field_error("results", "a list")),
            Some(v) => {
                let items = v.as_array().ok_or_else(|| field_error("results", "a list"))?;
                let mut out = Vec::with_capacity(items.len());
                for item in items {
                    out.push(ConnectorConnectionResult::parse(item)?);
                }
                out
            }
        };
        let summary = match map.get("summary") {
            None => ConnectorConnectionsSummary::default(),
            Some(Value::Null) => return Err(field_error("summary", "an object")),
            Some(v) => ConnectorConnectionsSummary::parse(v)?,
        };
        Ok(Self { results, summary })
    }

    pub fn to_value(&self) -> Value {
        let mut map = Map::new();
        map.insert(
            "results".to_string(),
            Value::Array(self.results.iter().map(ConnectorConnectionResult::to_value).collect()),
        );
        map.insert("summary".to_string(), self.summary.to_value());
        Value::Object(map)
    }
}
