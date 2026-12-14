//! Portal connector wire models, ported from
//! `tools/connectors/portal/wire.py` @ a6d60ed (138 LOC).
//!
//! Sibling note: `tools/connectors/portal/errors.py` (row 3) already lives on
//! main as `crate::portal_errors` and is not duplicated here. Transport and
//! gateway failures stay there; this module owns only the wire shapes the
//! portal client parses (`portal/client.py`) and the cache round-trips
//! (`portal/tools_cache.py`). Parsing failures here surface as [`WireError`];
//! the client maps them to `PortalToolsUnavailable` /
//! `PortalConnectorUnavailable` with `code="INVALID_RESPONSE"`, exactly like
//! upstream `_parse`.
//!
//! Upstream contract mirrored here (`_PortalWire`: `extra="ignore"`,
//! `populate_by_name=True`, `strict=True`):
//! - unknown fields are ignored on parse;
//! - camelCase aliases (`noAuth`, `toolkitVersion`, `logoUrl`,
//!   `disabledConnectors`, `issuedAtMs`) and snake_case names are both
//!   accepted on parse, alias winning when both are present;
//! - dumps emit the alias form, matching `model_dump(by_alias=True)` used by
//!   the tools cache store path;
//! - types are strict: no string-to-int/bool coercion, `1.0` is not an int,
//!   explicit `null` is not a missing field where a value is required.

use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::fmt;

/// Typed parse failure. Upstream raises pydantic `ValidationError` /
/// `ValueError`; the message names the field and the expectation.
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

fn optional_str_list(
    value: Option<&Value>,
    field: &str,
) -> Result<Option<Vec<String>>, WireError> {
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(v) => Ok(Some(str_list(v, field)?)),
    }
}

/// Tool facet. Unknown strings fold to `Unclassified`
/// (`_unknown_facet_is_unclassified`); non-strings are strict errors.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolFacet {
    Read,
    Write,
    Destructive,
    Unclassified,
}

impl ToolFacet {
    pub fn parse(value: &Value) -> Result<Self, WireError> {
        let s = value
            .as_str()
            .ok_or_else(|| field_error("facet", "a string"))?;
        Ok(match s {
            "read" => Self::Read,
            "write" => Self::Write,
            "destructive" => Self::Destructive,
            _ => Self::Unclassified,
        })
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::Write => "write",
            Self::Destructive => "destructive",
            Self::Unclassified => "unclassified",
        }
    }
}

/// `ConnectorTool` (wire.py:12-32).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectorTool {
    pub slug: String,
    pub name: String,
    pub description: String,
    pub facet: ToolFacet,
    pub hints: Vec<String>,
    pub categories: Vec<String>,
    pub no_auth: bool,
    pub deprecated: bool,
}

impl ConnectorTool {
    pub fn parse(value: &Value) -> Result<Self, WireError> {
        let map = as_object(value)?;
        let no_auth_value = lookup(map, "noAuth", "no_auth")
            .ok_or_else(|| field_error("noAuth", "a required value"))?;
        Ok(Self {
            slug: required_str(map, "slug")?,
            name: required_str(map, "name")?,
            description: required_str(map, "description")?,
            facet: ToolFacet::parse(required(map, "facet")?)?,
            hints: required_str_list(map, "hints")?,
            categories: required_str_list(map, "categories")?
                .into_iter()
                .map(|c| c.to_lowercase())
                .collect(),
            no_auth: no_auth_value
                .as_bool()
                .ok_or_else(|| field_error("noAuth", "a bool"))?,
            deprecated: required_bool(map, "deprecated")?,
        })
    }

    pub fn to_value(&self) -> Value {
        Value::Object(
            [
                ("slug", Value::String(self.slug.clone())),
                ("name", Value::String(self.name.clone())),
                ("description", Value::String(self.description.clone())),
                ("facet", Value::String(self.facet.as_str().to_string())),
                (
                    "hints",
                    Value::Array(self.hints.iter().cloned().map(Value::String).collect()),
                ),
                (
                    "categories",
                    Value::Array(self.categories.iter().cloned().map(Value::String).collect()),
                ),
                ("noAuth", Value::Bool(self.no_auth)),
                ("deprecated", Value::Bool(self.deprecated)),
            ]
            .into_iter()
            .map(|(k, v)| (k.to_string(), v))
            .collect(),
        )
    }
}

/// `ConnectorToolsListing` (wire.py:35-39).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectorToolsListing {
    pub connector: String,
    pub toolkit_version: String,
    pub etag: String,
    pub tools: Vec<ConnectorTool>,
}

impl ConnectorToolsListing {
    pub fn parse(value: &Value) -> Result<Self, WireError> {
        let map = as_object(value)?;
        let version_value = lookup(map, "toolkitVersion", "toolkit_version")
            .ok_or_else(|| field_error("toolkitVersion", "a required value"))?;
        let version = version_value
            .as_str()
            .map(str::to_string)
            .ok_or_else(|| field_error("toolkitVersion", "a string"))?;
        let tools_value = required(map, "tools")?;
        let items = tools_value
            .as_array()
            .ok_or_else(|| field_error("tools", "a list"))?;
        let mut tools = Vec::with_capacity(items.len());
        for item in items {
            tools.push(ConnectorTool::parse(item)?);
        }
        Ok(Self {
            connector: required_str(map, "connector")?,
            toolkit_version: version,
            etag: required_str(map, "etag")?,
            tools,
        })
    }

    pub fn to_value(&self) -> Value {
        Value::Object(
            [
                ("connector", Value::String(self.connector.clone())),
                ("toolkitVersion", Value::String(self.toolkit_version.clone())),
                ("etag", Value::String(self.etag.clone())),
                (
                    "tools",
                    Value::Array(self.tools.iter().map(ConnectorTool::to_value).collect()),
                ),
            ]
            .into_iter()
            .map(|(k, v)| (k.to_string(), v))
            .collect(),
        )
    }
}

/// `ConnectorCatalogRow` (wire.py:42-47). `logoUrl` defaults to null.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectorCatalogRow {
    pub slug: String,
    pub name: String,
    pub description: String,
    pub category: String,
    pub logo_url: Option<String>,
}

impl ConnectorCatalogRow {
    pub fn parse(value: &Value) -> Result<Self, WireError> {
        let map = as_object(value)?;
        let logo = lookup(map, "logoUrl", "logo_url");
        Ok(Self {
            slug: required_str(map, "slug")?,
            name: required_str(map, "name")?,
            description: required_str(map, "description")?,
            category: required_str(map, "category")?,
            logo_url: optional_str(logo, "logoUrl")?,
        })
    }

    pub fn to_value(&self) -> Value {
        let mut map = Map::new();
        map.insert("slug".to_string(), Value::String(self.slug.clone()));
        map.insert("name".to_string(), Value::String(self.name.clone()));
        map.insert("description".to_string(), Value::String(self.description.clone()));
        map.insert("category".to_string(), Value::String(self.category.clone()));
        map.insert(
            "logoUrl".to_string(),
            self.logo_url
                .as_ref()
                .map(|u| Value::String(u.clone()))
                .unwrap_or(Value::Null),
        );
        Value::Object(map)
    }
}

/// `ConnectorCatalogResponse` (wire.py:50-51).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectorCatalogResponse {
    pub connectors: Vec<ConnectorCatalogRow>,
}

impl ConnectorCatalogResponse {
    pub fn parse(value: &Value) -> Result<Self, WireError> {
        let map = as_object(value)?;
        let items = required(map, "connectors")?
            .as_array()
            .ok_or_else(|| field_error("connectors", "a list"))?;
        let mut connectors = Vec::with_capacity(items.len());
        for item in items {
            connectors.push(ConnectorCatalogRow::parse(item)?);
        }
        Ok(Self { connectors })
    }

    pub fn to_value(&self) -> Value {
        let mut map = Map::new();
        map.insert(
            "connectors".to_string(),
            Value::Array(self.connectors.iter().map(ConnectorCatalogRow::to_value).collect()),
        );
        Value::Object(map)
    }
}

/// `PolicyTags` (wire.py:54-56). Both lists default to null.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PolicyTags {
    pub enable: Option<Vec<String>>,
    pub disable: Option<Vec<String>>,
}

impl PolicyTags {
    pub fn parse(value: &Value) -> Result<Self, WireError> {
        let map = as_object(value)?;
        Ok(Self {
            enable: optional_str_list(map.get("enable"), "enable")?,
            disable: optional_str_list(map.get("disable"), "disable")?,
        })
    }

    pub fn to_value(&self) -> Value {
        let mut map = Map::new();
        map.insert(
            "enable".to_string(),
            self.enable.as_ref().map_or(Value::Null, |v| {
                Value::Array(v.iter().cloned().map(Value::String).collect())
            }),
        );
        map.insert(
            "disable".to_string(),
            self.disable.as_ref().map_or(Value::Null, |v| {
                Value::Array(v.iter().cloned().map(Value::String).collect())
            }),
        );
        Value::Object(map)
    }
}

/// `PolicyToolRule` (wire.py:67-68). `disable` defaults to `[]`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PolicyToolRule {
    pub disable: Vec<String>,
}

impl PolicyToolRule {
    pub fn parse(value: &Value) -> Result<Self, WireError> {
        let map = as_object(value)?;
        match map.get("disable") {
            None | Some(Value::Null) => Ok(Self { disable: Vec::new() }),
            Some(v) => Ok(Self {
                disable: str_list(v, "disable")?,
            }),
        }
    }

    pub fn to_value(&self) -> Value {
        let mut map = Map::new();
        map.insert(
            "disable".to_string(),
            Value::Array(self.disable.iter().cloned().map(Value::String).collect()),
        );
        Value::Object(map)
    }
}

fn parse_tools_map(
    map: &Map<String, Value>,
) -> Result<BTreeMap<String, PolicyToolRule>, WireError> {
    match map.get("tools") {
        None | Some(Value::Null) => Ok(BTreeMap::new()),
        Some(v) => {
            let entries = v
                .as_object()
                .ok_or_else(|| field_error("tools", "an object"))?;
            let mut out = BTreeMap::new();
            for (key, rule) in entries {
                out.insert(key.clone(), PolicyToolRule::parse(rule)?);
            }
            Ok(out)
        }
    }
}

fn tools_map_value(tools: &BTreeMap<String, PolicyToolRule>) -> Value {
    Value::Object(
        tools
            .iter()
            .map(|(k, v)| (k.clone(), v.to_value()))
            .collect(),
    )
}

fn optional_tags(map: &Map<String, Value>) -> Result<Option<PolicyTags>, WireError> {
    match map.get("tags") {
        None | Some(Value::Null) => Ok(None),
        Some(v) => Ok(Some(PolicyTags::parse(v)?)),
    }
}

/// `AllowPolicyBody` (wire.py:71-75).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AllowPolicyBody {
    pub connectors: Vec<String>,
    pub tools: BTreeMap<String, PolicyToolRule>,
    pub tags: Option<PolicyTags>,
}

impl AllowPolicyBody {
    fn parse_map(map: &Map<String, Value>) -> Result<Self, WireError> {
        Ok(Self {
            connectors: required_str_list(map, "connectors")?,
            tools: parse_tools_map(map)?,
            tags: optional_tags(map)?,
        })
    }

    fn to_map(&self) -> Map<String, Value> {
        let mut map = Map::new();
        map.insert("mode".to_string(), Value::String("allow".to_string()));
        map.insert(
            "connectors".to_string(),
            Value::Array(self.connectors.iter().cloned().map(Value::String).collect()),
        );
        map.insert("tools".to_string(), tools_map_value(&self.tools));
        map.insert(
            "tags".to_string(),
            self.tags.as_ref().map_or(Value::Null, PolicyTags::to_value),
        );
        map
    }
}

/// `DenyPolicyBody` (wire.py:78-82).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DenyPolicyBody {
    pub disabled_connectors: Vec<String>,
    pub tools: BTreeMap<String, PolicyToolRule>,
    pub tags: Option<PolicyTags>,
}

impl DenyPolicyBody {
    fn parse_map(map: &Map<String, Value>) -> Result<Self, WireError> {
        let disabled = lookup(map, "disabledConnectors", "disabled_connectors")
            .ok_or_else(|| field_error("disabledConnectors", "a required value"))?;
        Ok(Self {
            disabled_connectors: str_list(disabled, "disabledConnectors")?,
            tools: parse_tools_map(map)?,
            tags: optional_tags(map)?,
        })
    }

    fn to_map(&self) -> Map<String, Value> {
        let mut map = Map::new();
        map.insert("mode".to_string(), Value::String("deny".to_string()));
        map.insert(
            "disabledConnectors".to_string(),
            Value::Array(
                self.disabled_connectors
                    .iter()
                    .cloned()
                    .map(Value::String)
                    .collect(),
            ),
        );
        map.insert("tools".to_string(), tools_map_value(&self.tools));
        map.insert(
            "tags".to_string(),
            self.tags.as_ref().map_or(Value::Null, PolicyTags::to_value),
        );
        map
    }
}

/// `PolicyBody` union, discriminated by `mode` (wire.py:85).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PolicyBody {
    Unrestricted,
    DenyAll,
    Allow(AllowPolicyBody),
    Deny(DenyPolicyBody),
}

impl PolicyBody {
    pub fn mode(&self) -> &'static str {
        match self {
            Self::Unrestricted => "unrestricted",
            Self::DenyAll => "deny-all",
            Self::Allow(_) => "allow",
            Self::Deny(_) => "deny",
        }
    }

    pub fn parse(value: &Value) -> Result<Self, WireError> {
        let map = as_object(value)?;
        let mode = required_str(map, "mode")?;
        match mode.as_str() {
            "unrestricted" => Ok(Self::Unrestricted),
            "deny-all" => Ok(Self::DenyAll),
            "allow" => Ok(Self::Allow(AllowPolicyBody::parse_map(map)?)),
            "deny" => Ok(Self::Deny(DenyPolicyBody::parse_map(map)?)),
            _ => Err(field_error("mode", "a known policy mode")),
        }
    }

    pub fn to_value(&self) -> Value {
        match self {
            Self::Unrestricted => Value::Object(
                [("mode".to_string(), Value::String("unrestricted".to_string()))]
                    .into_iter()
                    .collect(),
            ),
            Self::DenyAll => Value::Object(
                [("mode".to_string(), Value::String("deny-all".to_string()))]
                    .into_iter()
                    .collect(),
            ),
            Self::Allow(body) => Value::Object(body.to_map()),
            Self::Deny(body) => Value::Object(body.to_map()),
        }
    }
}

fn parse_version(map: &Map<String, Value>) -> Result<(), WireError> {
    let value = required(map, "version")?;
    let is_one = value.as_u64() == Some(1) || value.as_i64() == Some(1);
    if is_one {
        Ok(())
    } else {
        Err(field_error("version", "the integer 1"))
    }
}

fn parse_issued_at(map: &Map<String, Value>) -> Result<i64, WireError> {
    let value = lookup(map, "issuedAtMs", "issued_at_ms")
        .ok_or_else(|| field_error("issuedAtMs", "a required value"))?;
    if let Some(n) = value.as_i64() {
        return Ok(n);
    }
    if let Some(n) = value.as_u64() {
        if n <= i64::MAX as u64 {
            return Ok(n as i64);
        }
    }
    Err(field_error("issuedAtMs", "an integer"))
}

/// Shared `version` / `revision` / `issuedAtMs` base for the four effective
/// variants (wire.py:88-92).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EffectiveBase {
    pub revision: String,
    pub issued_at_ms: i64,
}

impl EffectiveBase {
    fn parse_map(map: &Map<String, Value>) -> Result<Self, WireError> {
        parse_version(map)?;
        Ok(Self {
            revision: required_str(map, "revision")?,
            issued_at_ms: parse_issued_at(map)?,
        })
    }
}

/// `ConnectorPolicyEffective` union, discriminated by `mode` (wire.py:116-121).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConnectorPolicyEffective {
    Unrestricted(EffectiveBase),
    DenyAll(EffectiveBase),
    Allow(EffectiveBase, AllowPolicyBody),
    Deny(EffectiveBase, DenyPolicyBody),
}

impl ConnectorPolicyEffective {
    pub fn mode(&self) -> &'static str {
        match self {
            Self::Unrestricted(_) => "unrestricted",
            Self::DenyAll(_) => "deny-all",
            Self::Allow(_, _) => "allow",
            Self::Deny(_, _) => "deny",
        }
    }

    pub fn base(&self) -> &EffectiveBase {
        match self {
            Self::Unrestricted(base)
            | Self::DenyAll(base)
            | Self::Allow(base, _)
            | Self::Deny(base, _) => base,
        }
    }

    pub fn parse(value: &Value) -> Result<Self, WireError> {
        let map = as_object(value)?;
        let mode = required_str(map, "mode")?;
        match mode.as_str() {
            "unrestricted" => Ok(Self::Unrestricted(EffectiveBase::parse_map(map)?)),
            "deny-all" => Ok(Self::DenyAll(EffectiveBase::parse_map(map)?)),
            "allow" => Ok(Self::Allow(
                EffectiveBase::parse_map(map)?,
                AllowPolicyBody::parse_map(map)?,
            )),
            "deny" => Ok(Self::Deny(
                EffectiveBase::parse_map(map)?,
                DenyPolicyBody::parse_map(map)?,
            )),
            _ => Err(field_error("mode", "a known policy mode")),
        }
    }

    pub fn to_value(&self) -> Value {
        let mut map = Map::new();
        map.insert("version".to_string(), Value::from(1));
        map.insert(
            "revision".to_string(),
            Value::String(self.base().revision.clone()),
        );
        map.insert(
            "issuedAtMs".to_string(),
            Value::from(self.base().issued_at_ms),
        );
        match self {
            Self::Unrestricted(_) => {
                map.insert("mode".to_string(), Value::String("unrestricted".to_string()));
            }
            Self::DenyAll(_) => {
                map.insert("mode".to_string(), Value::String("deny-all".to_string()));
            }
            Self::Allow(_, body) => {
                for (k, v) in body.to_map() {
                    if k != "mode" {
                        map.insert(k, v);
                    }
                }
                map.insert("mode".to_string(), Value::String("allow".to_string()));
            }
            Self::Deny(_, body) => {
                for (k, v) in body.to_map() {
                    if k != "mode" {
                        map.insert(k, v);
                    }
                }
                map.insert("mode".to_string(), Value::String("deny".to_string()));
            }
        }
        Value::Object(map)
    }
}

/// Layer scope (`kind` in wire.py:124-129).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PolicyLayerKind {
    Org,
    Role,
    Member,
}

impl PolicyLayerKind {
    pub fn parse(value: &Value) -> Result<Self, WireError> {
        let s = value
            .as_str()
            .ok_or_else(|| field_error("kind", "a string"))?;
        match s {
            "org" => Ok(Self::Org),
            "role" => Ok(Self::Role),
            "member" => Ok(Self::Member),
            _ => Err(field_error("kind", "one of org, role, member")),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Org => "org",
            Self::Role => "role",
            Self::Member => "member",
        }
    }
}

/// `ConnectorPolicyLayer` (wire.py:124-129). `id` defaults to null.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectorPolicyLayer {
    pub kind: PolicyLayerKind,
    pub id: Option<String>,
    pub body: PolicyBody,
    pub revision: String,
}

impl ConnectorPolicyLayer {
    pub fn parse(value: &Value) -> Result<Self, WireError> {
        let map = as_object(value)?;
        Ok(Self {
            kind: PolicyLayerKind::parse(required(map, "kind")?)?,
            id: optional_str(map.get("id"), "id")?,
            body: PolicyBody::parse(required(map, "body")?)?,
            revision: required_str(map, "revision")?,
        })
    }

    pub fn to_value(&self) -> Value {
        let mut map = Map::new();
        map.insert(
            "kind".to_string(),
            Value::String(self.kind.as_str().to_string()),
        );
        map.insert(
            "id".to_string(),
            self.id
                .as_ref()
                .map(|v| Value::String(v.clone()))
                .unwrap_or(Value::Null),
        );
        map.insert("body".to_string(), self.body.to_value());
        map.insert(
            "revision".to_string(),
            Value::String(self.revision.clone()),
        );
        Value::Object(map)
    }
}

/// `ConnectorPolicyResponse` (wire.py:131-133).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectorPolicyResponse {
    pub layers: Vec<ConnectorPolicyLayer>,
    pub effective: ConnectorPolicyEffective,
}

impl ConnectorPolicyResponse {
    pub fn parse(value: &Value) -> Result<Self, WireError> {
        let map = as_object(value)?;
        let items = required(map, "layers")?
            .as_array()
            .ok_or_else(|| field_error("layers", "a list"))?;
        let mut layers = Vec::with_capacity(items.len());
        for item in items {
            layers.push(ConnectorPolicyLayer::parse(item)?);
        }
        Ok(Self {
            layers,
            effective: ConnectorPolicyEffective::parse(required(map, "effective")?)?,
        })
    }

    pub fn to_value(&self) -> Value {
        Value::Object(
            [
                (
                    "layers".to_string(),
                    Value::Array(
                        self.layers
                            .iter()
                            .map(ConnectorPolicyLayer::to_value)
                            .collect(),
                    ),
                ),
                ("effective".to_string(), self.effective.to_value()),
            ]
            .into_iter()
            .collect(),
        )
    }
}

/// `ConnectorPolicyWriteResponse` (wire.py:136-137).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectorPolicyWriteResponse {
    pub revision: String,
    pub effective: ConnectorPolicyEffective,
}

impl ConnectorPolicyWriteResponse {
    pub fn parse(value: &Value) -> Result<Self, WireError> {
        let map = as_object(value)?;
        Ok(Self {
            revision: required_str(map, "revision")?,
            effective: ConnectorPolicyEffective::parse(required(map, "effective")?)?,
        })
    }

    pub fn to_value(&self) -> Value {
        Value::Object(
            [
                ("revision".to_string(), Value::String(self.revision.clone())),
                ("effective".to_string(), self.effective.to_value()),
            ]
            .into_iter()
            .collect(),
        )
    }
}
