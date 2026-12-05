//! JSON schema for tool arguments (O20 task 3-4).
//!
//! Minimal real subset of JSON Schema used by M1 tools:
//! object with typed properties, required list, enum, and
//! additionalProperties control. Stable ordering via BTreeMap.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Single parameter type.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ParamType {
    String,
    Integer,
    Number,
    Boolean,
    Array,
    Object,
    Null,
}

impl ParamType {
    fn as_str(&self) -> &'static str {
        match self {
            ParamType::String => "string",
            ParamType::Integer => "integer",
            ParamType::Number => "number",
            ParamType::Boolean => "boolean",
            ParamType::Array => "array",
            ParamType::Object => "object",
            ParamType::Null => "null",
        }
    }

    fn matches(&self, v: &serde_json::Value) -> bool {
        match self {
            ParamType::String => v.is_string(),
            ParamType::Integer => v.as_i64().is_some(),
            ParamType::Number => v.is_number(),
            ParamType::Boolean => v.is_boolean(),
            ParamType::Array => v.is_array(),
            ParamType::Object => v.is_object(),
            ParamType::Null => v.is_null(),
        }
    }
}

/// One named argument.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ParameterSchema {
    /// JSON type name.
    #[serde(rename = "type")]
    pub param_type: ParamType,
    /// Human description shown to the model.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    /// Allowed values, when non-empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub allowed: Vec<serde_json::Value>,
}

impl ParameterSchema {
    /// String parameter with description.
    pub fn string(description: &str) -> Self {
        Self {
            param_type: ParamType::String,
            description: description.to_string(),
            allowed: Vec::new(),
        }
    }
}

/// Argument schema for one tool. Properties use BTreeMap so
/// serialization order is stable across runs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolSchema {
    /// Tool description (mirrors Tool::description).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    /// Named arguments in sorted order.
    #[serde(default)]
    pub properties: BTreeMap<String, ParameterSchema>,
    /// Required argument names in sorted order.
    #[serde(default)]
    pub required: Vec<String>,
    /// Reject unknown arguments when false.
    #[serde(default = "default_no_additional")]
    pub additional_properties: bool,
}

fn default_no_additional() -> bool {
    false
}

impl ToolSchema {
    /// Empty schema accepting no arguments.
    pub fn empty() -> Self {
        Self {
            description: String::new(),
            properties: BTreeMap::new(),
            required: Vec::new(),
            additional_properties: false,
        }
    }

    /// Stable JSON Schema object for the model.
    pub fn to_json(&self) -> serde_json::Value {
        let mut required = self.required.clone();
        required.sort();
        required.dedup();
        let mut props = serde_json::Map::new();
        for (k, p) in &self.properties {
            let mut o = serde_json::Map::new();
            o.insert(
                "type".to_string(),
                serde_json::Value::String(p.param_type.as_str().to_string()),
            );
            if !p.description.is_empty() {
                o.insert(
                    "description".to_string(),
                    serde_json::Value::String(p.description.clone()),
                );
            }
            if !p.allowed.is_empty() {
                o.insert(
                    "enum".to_string(),
                    serde_json::Value::Array(p.allowed.clone()),
                );
            }
            props.insert(k.clone(), serde_json::Value::Object(o));
        }
        let mut root = serde_json::Map::new();
        root.insert(
            "type".to_string(),
            serde_json::Value::String("object".to_string()),
        );
        root.insert("properties".to_string(), serde_json::Value::Object(props));
        root.insert(
            "required".to_string(),
            serde_json::Value::Array(
                required
                    .into_iter()
                    .map(serde_json::Value::String)
                    .collect(),
            ),
        );
        root.insert(
            "additionalProperties".to_string(),
            serde_json::Value::Bool(self.additional_properties),
        );
        serde_json::Value::Object(root)
    }

    /// Validate model arguments before execution.
    pub fn validate(&self, args: &serde_json::Value) -> Result<(), String> {
        let obj = args
            .as_object()
            .ok_or_else(|| "arguments must be a JSON object".to_string())?;
        for name in &self.required {
            if !obj.contains_key(name) {
                return Err(format!("missing required argument: {name}"));
            }
        }
        for (k, v) in obj {
            match self.properties.get(k) {
                None if !self.additional_properties => {
                    return Err(format!("unknown argument: {k}"));
                }
                None => {}
                Some(p) => {
                    if !p.param_type.matches(v) {
                        return Err(format!("argument {k} must be {}", p.param_type.as_str()));
                    }
                    if !p.allowed.is_empty() && !p.allowed.contains(v) {
                        return Err(format!("argument {k} has a disallowed value"));
                    }
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> ToolSchema {
        let mut properties = BTreeMap::new();
        properties.insert("path".to_string(), ParameterSchema::string("file path"));
        ToolSchema {
            description: "read".to_string(),
            properties,
            required: vec!["path".to_string()],
            additional_properties: false,
        }
    }

    #[test]
    fn stable_ordering() {
        let s = sample();
        let a = serde_json::to_string(&s.to_json()).unwrap();
        let b = serde_json::to_string(&s.to_json()).unwrap();
        assert_eq!(a, b);
        let pos_props = a.find("properties").unwrap();
        let pos_req = a.find("required").unwrap();
        assert!(pos_props < pos_req);
    }

    #[test]
    fn rejects_missing_required() {
        let s = sample();
        let err = s.validate(&serde_json::json!({})).unwrap_err();
        assert!(err.contains("path"));
    }

    #[test]
    fn rejects_unknown_arg() {
        let s = sample();
        let err = s
            .validate(&serde_json::json!({"path": "a", "zzz": 1}))
            .unwrap_err();
        assert!(err.contains("unknown argument"));
    }

    #[test]
    fn rejects_wrong_type() {
        let s = sample();
        let err = s.validate(&serde_json::json!({"path": 1})).unwrap_err();
        assert!(err.contains("must be string"));
    }

    #[test]
    fn accepts_valid() {
        let s = sample();
        assert!(s.validate(&serde_json::json!({"path": "a"})).is_ok());
    }
}
