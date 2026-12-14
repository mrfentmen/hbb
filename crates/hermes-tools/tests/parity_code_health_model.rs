//! Parity oracles for `scripts/code_health/model.py` @ a6d60ed.
//! Upstream coverage: `tests/scripts/test_code_health.py` (measure/compare
//! exercise these shapes) and `test_code_health_identity.py` (hit identity).

use std::collections::HashMap;

use hermes_tools::code_health_model::{FileMeasure, Finding, Hit, Unit, MODULE_SCOPE};

#[test]
fn module_scope_marks_module_level_hits() {
    assert_eq!(MODULE_SCOPE, "<module>");
}

#[test]
fn unit_defaults_parent_and_end_line_to_none() {
    let unit = Unit::new("pkg.mod.fn", 10, HashMap::from([("cc".to_string(), 3)]), "abc123");
    assert_eq!(unit.qualname, "pkg.mod.fn");
    assert_eq!(unit.line, 10);
    assert_eq!(unit.metrics.get("cc"), Some(&3));
    assert_eq!(unit.body_hash, "abc123");
    assert_eq!(unit.parent, None);
    assert_eq!(unit.end_line, None);
}

#[test]
fn hit_is_value_compared_and_hashable() {
    let a = Hit::new("HX001", MODULE_SCOPE, "os.getenv");
    let b = Hit::new("HX001", MODULE_SCOPE, "os.getenv");
    assert_eq!(a, b);
    let mut map = HashMap::new();
    map.insert(a, 1usize);
    assert_eq!(map.get(&b), Some(&1));
}

#[test]
fn source_line_is_one_based_and_empty_out_of_range() {
    let mut m = FileMeasure::new("pkg/a.py");
    m.lines = vec!["x = 1\n".to_string(), "y = 2\n".to_string()];
    assert_eq!(m.source_line(1), "x = 1\n");
    assert_eq!(m.source_line(2), "y = 2\n");
    assert_eq!(m.source_line(0), "");
    assert_eq!(m.source_line(3), "");
    assert_eq!(m.source_line(-1), "");
}

#[test]
fn code_line_strips_comment_and_normalises_whitespace() {
    let mut m = FileMeasure::new("pkg/a.py");
    m.lines = vec!["x   =  1   # health: allow HX001 -- legacy\n".to_string()];
    m.comments.insert(1, "# health: allow HX001 -- legacy".to_string());
    assert_eq!(m.code_line(1), "x = 1");
}

#[test]
fn code_line_keeps_string_literal_that_mentions_allow() {
    // Allow directives live only in `comments`; a string literal that says
    // "health: allow" is code, not a waiver.
    let mut m = FileMeasure::new("pkg/a.py");
    m.lines = vec!["x = \"health: allow HX001\"\n".to_string()];
    assert_eq!(m.code_line(1), "x = \"health: allow HX001\"");
}

#[test]
fn add_hit_fingerprints_without_line_numbers() {
    let mut m = FileMeasure::new("pkg/a.py");
    m.lines = vec!["import os  # c\n".to_string(), "import os\n".to_string()];
    m.comments.insert(1, "# c".to_string());
    // Same code, different lines and comments: one shared fingerprint.
    m.add_hit("HX001", MODULE_SCOPE, 1);
    m.add_hit("HX001", MODULE_SCOPE, 2);
    assert_eq!(m.hits.len(), 1);
    let hit = Hit::new("HX001", MODULE_SCOPE, "import os");
    assert_eq!(m.hits.get(&hit), Some(&2));
    assert_eq!(m.hit_lines.get(&hit), Some(&vec![1, 2]));
}

#[test]
fn measurement_error_defaults_to_none() {
    let m = FileMeasure::new("pkg/a.py");
    assert_eq!(m.error, None);
    let mut gapped = FileMeasure::new("pkg/bad.py");
    gapped.error = Some("does not parse".to_string());
    assert_eq!(gapped.error.as_deref(), Some("does not parse"));
}

#[test]
fn finding_defaults_to_blocking_without_allowed_reason() {
    let f = Finding::new("pkg/a.py", "HX001", MODULE_SCOPE, 4, "detail");
    assert_eq!(f.line, 4);
    assert!(f.blocking);
    assert_eq!(f.allowed_reason, None);
}
