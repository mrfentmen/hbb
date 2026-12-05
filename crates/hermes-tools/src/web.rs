//! Web fetch/search schemas (O23 tasks 22-23). Schemas only.
//!
//! Real HTTP work lands after M1, so no web tool is implemented or
//! registered here. These constructors fix the model-facing shape early
//! without advertising a tool that does not work yet.

use std::collections::BTreeMap;

use crate::{ParameterSchema, ToolSchema};

/// Schema for fetching a URL to text. Not implemented until after M1.
pub fn web_fetch_schema() -> ToolSchema {
    let mut properties = BTreeMap::new();
    properties.insert("url".to_string(), ParameterSchema::string("URL to fetch"));
    ToolSchema {
        description: "Fetch a URL and return its text (lands after M1)".to_string(),
        properties,
        required: vec!["url".to_string()],
        additional_properties: false,
    }
}

/// Schema for web search. Not implemented until after M1.
pub fn web_search_schema() -> ToolSchema {
    let mut properties = BTreeMap::new();
    properties.insert("query".to_string(), ParameterSchema::string("search query"));
    ToolSchema {
        description: "Search the web (lands after M1)".to_string(),
        properties,
        required: vec!["query".to_string()],
        additional_properties: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn web_schemas_validate() {
        assert!(web_fetch_schema()
            .validate(&serde_json::json!({"url": "https://example.com"}))
            .is_ok());
        assert!(web_search_schema()
            .validate(&serde_json::json!({"query": "rust"}))
            .is_ok());
        assert!(web_fetch_schema().validate(&serde_json::json!({})).is_err());
    }
}
