//! Schema snapshot tests for every M1 tool (O22 task 29).
//!
//! Pinned here: the exact `arg_schema()` JSON Schema of each of the six M1
//! tools — `terminal`, `read`, `write`, `edit`, `search`, `todo` — as
//! associated functions on `TerminalTool`, `ReadTool`, `WriteTool`,
//! `EditTool`, `SearchTool`, and `TodoTool` in `crates/hermes-tools/src`.
//!
//! Every expected literal was derived field by field from the tool's
//! `arg_schema()` source at commit `f85f6d4` ("wire M1 local tool modules
//! into hermes-tools lib", which declared the modules in `lib.rs`). A
//! mismatch means a tool's schema changed and the snapshot must be
//! deliberately updated, not silently drifted past.
//!
//! Comparison is `serde_json::Value` equality, which ignores object key
//! order; the workspace `serde_json` enables `preserve_order`, but no
//! assertion here depends on serialization bytes.
//!
//! Not executed by the authoring agent (execution disabled in that
//! session); CI runs `cargo test -p hermes-tools` on the PR.

#[test]
fn terminal_schema_snapshot() {
    let actual = hermes_tools::terminal::TerminalTool::arg_schema();
    let expected = serde_json::json!({
        "type": "object",
        "required": ["argv"],
        "properties": {
            "argv": {"type": "array", "items": {"type": "string"}},
            "cwd": {"type": "string"},
            "timeout_ms": {"type": "integer", "minimum": 0},
            "stdin": {"type": "string"}
        }
    });
    assert_eq!(actual, expected);
}

#[test]
fn read_schema_snapshot() {
    let actual = hermes_tools::read::ReadTool::arg_schema();
    let expected = serde_json::json!({
        "type": "object",
        "required": ["path"],
        "properties": {
            "path": {"type": "string"},
            "start_line": {"type": "integer", "minimum": 1},
            "limit": {"type": "integer", "minimum": 1},
            "end_line": {"type": "integer", "minimum": 1},
            "max_bytes": {"type": "integer", "minimum": 1}
        }
    });
    assert_eq!(actual, expected);
}

#[test]
fn write_schema_snapshot() {
    let actual = hermes_tools::write::WriteTool::arg_schema();
    let expected = serde_json::json!({
        "type": "object",
        "required": ["path", "text"],
        "properties": {
            "path": {"type": "string"},
            "text": {"type": "string"}
        }
    });
    assert_eq!(actual, expected);
}

#[test]
fn edit_schema_snapshot() {
    let actual = hermes_tools::edit::EditTool::arg_schema();
    let expected = serde_json::json!({
        "type": "object",
        "required": ["path", "old", "new"],
        "properties": {
            "path": {"type": "string"},
            "old": {"type": "string"},
            "new": {"type": "string"}
        }
    });
    assert_eq!(actual, expected);
}

#[test]
fn search_schema_snapshot() {
    let actual = hermes_tools::search::SearchTool::arg_schema();
    let expected = serde_json::json!({
        "type": "object",
        "required": ["query"],
        "properties": {
            "dir": {"type": "string"},
            "query": {"type": "string"},
            "mode": {"type": "string", "enum": ["names", "literal", "regex"]},
            "max_results": {"type": "integer", "minimum": 1},
            "max_per_file": {"type": "integer", "minimum": 1}
        }
    });
    assert_eq!(actual, expected);
}

#[test]
fn todo_schema_snapshot() {
    let actual = hermes_tools::todo::TodoTool::arg_schema();
    let expected = serde_json::json!({
        "type": "object",
        "required": ["op"],
        "properties": {
            "op": {"type": "string", "enum": ["create", "update", "complete", "reopen", "delete", "list"]},
            "id": {"type": "integer", "minimum": 1},
            "text": {"type": "string"}
        }
    });
    assert_eq!(actual, expected);
}
