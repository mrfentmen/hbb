//! Read-only skill loader plus skill/delegation schemas (O23 tasks 20-21, 25).
//!
//! Skills are data: <skills-dir>/<name>/SKILL.md. The loader reads them,
//! never executes them. Names are single path components; traversal is a
//! typed error. Delegation has a schema only; wiring waits for the real
//! loop (Codex lane), so no delegation tool is advertised.

use std::collections::BTreeMap;
use std::path::Path;

use crate::{ParameterSchema, ToolError, ToolSchema};

/// Schema for a skill-loading tool: load one SKILL.md into context.
pub fn skill_tool_schema() -> ToolSchema {
    let mut properties = BTreeMap::new();
    properties.insert(
        "skill".to_string(),
        ParameterSchema::string("skill name to load"),
    );
    ToolSchema {
        description: "Load a bundled skill file into context (read-only)".to_string(),
        properties,
        required: vec!["skill".to_string()],
        additional_properties: false,
    }
}

/// Schema for a delegation/subagent tool. Schema only: the loop wire-up
/// lands with the real agent loop, so this is never registered yet.
pub fn delegation_schema() -> ToolSchema {
    let mut properties = BTreeMap::new();
    properties.insert(
        "task".to_string(),
        ParameterSchema::string("task to delegate"),
    );
    properties.insert(
        "context".to_string(),
        ParameterSchema::string("context for the subagent"),
    );
    ToolSchema {
        description: "Delegate a subtask (wired only with the real loop)".to_string(),
        properties,
        required: vec!["task".to_string()],
        additional_properties: false,
    }
}

/// Reject names that could escape the skills directory.
fn check_name(name: &str) -> Result<(), ToolError> {
    if name.is_empty()
        || name == "."
        || name == ".."
        || name.contains('/')
        || name.contains('\\')
        || name.contains('\0')
    {
        return Err(ToolError::InvalidArgs(format!("bad skill name: {name:?}")));
    }
    Ok(())
}

/// Read <skills-dir>/<name>/SKILL.md as text. Missing files and traversal
/// are typed errors, never empty success.
pub fn load_skill(skills_dir: &Path, name: &str) -> Result<String, ToolError> {
    check_name(name)?;
    let path = skills_dir.join(name).join("SKILL.md");
    std::fs::read_to_string(&path)
        .map_err(|e| ToolError::Internal(format!("cannot read skill {name:?}: {e}")))
}

/// List skill names that have a readable SKILL.md. Unreadable entries are
/// skipped; an unreadable directory is a typed error.
pub fn list_skills(skills_dir: &Path) -> Result<Vec<String>, ToolError> {
    let entries = std::fs::read_dir(skills_dir)
        .map_err(|e| ToolError::Internal(format!("cannot list skills: {e}")))?;
    let mut names = Vec::new();
    for entry in entries.flatten() {
        let dir = entry.path();
        if dir.is_dir() && dir.join("SKILL.md").is_file() {
            if let Some(n) = dir.file_name().and_then(|n| n.to_str()) {
                names.push(n.to_string());
            }
        }
    }
    names.sort();
    Ok(names)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schemas_validate() {
        let s = skill_tool_schema();
        assert!(s.validate(&serde_json::json!({"skill": "x"})).is_ok());
        assert!(s.validate(&serde_json::json!({})).is_err());
        let d = delegation_schema();
        assert!(d.validate(&serde_json::json!({"task": "t"})).is_ok());
    }

    #[test]
    fn rejects_traversal_names() {
        let dir = std::path::Path::new("/nonexistent");
        for bad in ["", ".", "..", "a/b", "a\\b", "../x"] {
            assert!(
                matches!(load_skill(dir, bad), Err(ToolError::InvalidArgs(_))),
                "name {bad:?} must fail"
            );
        }
    }
}
