//! Browser tool schema (O23 task 24). Schema only, never a fake browser.
//!
//! There is no browser backend in M1, so no browser tool is implemented
//! or registered. This constructor fixes the intended model-facing shape
//! so the later implementation has a contract to meet.

use std::collections::BTreeMap;

use crate::{ParameterSchema, ToolSchema};

/// Schema for browser automation. No backend until after M1.
pub fn browser_schema() -> ToolSchema {
    let mut properties = BTreeMap::new();
    properties.insert(
        "action".to_string(),
        ParameterSchema::string("browser action: open, snapshot, or act"),
    );
    properties.insert(
        "target".to_string(),
        ParameterSchema::string("URL or snapshot reference"),
    );
    ToolSchema {
        description: "Drive a real browser (lands after M1; never faked)".to_string(),
        properties,
        required: vec!["action".to_string(), "target".to_string()],
        additional_properties: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn browser_schema_validates() {
        let s = browser_schema();
        assert!(s
            .validate(&serde_json::json!({"action": "open", "target": "https://x"}))
            .is_ok());
        assert!(s.validate(&serde_json::json!({"action": "open"})).is_err());
    }
}
