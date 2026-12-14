//! Parity oracles for `scripts/code_health/py_structure.py` @ a6d60ed.
//!
//! Upstream `tests/scripts/test_code_health_rules.py` pins the two behaviors
//! this module owns directly: recursive-rename `body_hash` normalization and
//! physical `else:` vs `elif` nesting. The remaining oracles pin the module's
//! own contract from its source: `#2` qualnames, parent links, decorator
//! spans, `FUNC_LINES` child adjustment, `FILE_LINES`, classes, `async def`,
//! and innermost scope lookup.
//!
//! Checks deferred to CI — agent execution disabled (RULES §0.1).

use hermes_tools::code_health_py_structure::{
    ScopeIndex, Span, body_hash, measure_structure, nesting_depth_text, FileMeasure, MODULE_SCOPE,
};

// --- nesting fixtures (upstream test_code_health_rules) ---

fn else_if(levels: usize, inert: bool) -> String {
    let mut out = vec!["def f(x):".to_string()];
    let mut pad = "    ".to_string();
    for k in 0..levels {
        if inert && k > 0 {
            out.push(format!("{pad}pass"));
        }
        out.push(format!("{pad}if x > {k}:"));
        out.push(format!("{pad}    return {k}"));
        out.push(format!("{pad}else:"));
        pad.push_str("    ");
    }
    out.push(format!("{pad}return -1"));
    out.join("\n") + "\n"
}

fn elif_chain(levels: usize) -> String {
    let mut out = vec!["def f(x):".to_string()];
    for k in 0..levels {
        let kw = if k == 0 { "if" } else { "elif" };
        out.push(format!("    {kw} x > {k}:"));
        out.push(format!("        return {k}"));
    }
    out.push("    else:".to_string());
    out.push("        return -1".to_string());
    out.join("\n") + "\n"
}

fn depth_of_func(src: &str) -> usize {
    let lines: Vec<String> = src.lines().map(|l| l.to_string()).collect();
    assert!(!lines.is_empty());
    nesting_depth_text(&lines[1..].to_vec())
}

#[test]
fn nesting_counts_physically_nested_else_if() {
    assert_eq!(depth_of_func(&else_if(7, false)), 7);
    assert_eq!(depth_of_func(&else_if(7, true)), 7);
    assert_eq!(depth_of_func(&else_if(6, false)), 6);
}

#[test]
fn nesting_does_not_count_elif() {
    assert_eq!(depth_of_func(&elif_chain(7)), 1);
}

#[test]
fn nesting_ignores_nested_defs() {
    let src = "def f():\n    def g():\n        if x:\n            return 1\n    if y:\n        return 2\n";
    assert_eq!(depth_of_func(src), 1);
}

// --- body_hash fixtures (upstream test_code_health_rules) ---

fn recursive(name: &str, inner: &str) -> String {
    let mut s = format!("def {name}(n):\n def identity({inner}):\n  return {inner}\n");
    for _ in 0..300 {
        s.push_str(" pass\n");
    }
    s.push_str(&format!(" return {name}(n-1) if n else identity(0)\n"));
    s
}

fn hash_with(src: &str, name: &str) -> String {
    body_hash(src, name)
}

#[test]
fn recursive_rename_ignores_nested_bindings() {
    assert_eq!(
        hash_with(&recursive("legacy", "legacy"), "legacy"),
        hash_with(&recursive("renamed", "legacy"), "renamed")
    );
    assert_eq!(
        hash_with(&recursive("legacy", "value"), "legacy"),
        hash_with(&recursive("renamed", "value"), "renamed")
    );
}

#[test]
fn recursive_rename_controls() {
    let stale = recursive("renamed", "legacy").replace("return renamed(", "return legacy(");
    assert_ne!(
        hash_with(&recursive("legacy", "legacy"), "legacy"),
        hash_with(&stale, "renamed")
    );
    let own_legacy = "def legacy(n):\n    legacy = n\n    return legacy\n";
    let own_renamed = "def renamed(n):\n    renamed = n\n    return renamed\n";
    assert_ne!(
        hash_with(own_legacy, "legacy"),
        hash_with(own_renamed, "renamed")
    );
    let closure_legacy =
        "def legacy(n):\n    def helper():\n        return legacy(n - 1)\n    return helper()\n";
    let closure_renamed =
        "def renamed(n):\n    def helper():\n        return renamed(n - 1)\n    return helper()\n";
    assert_eq!(
        hash_with(closure_legacy, "legacy"),
        hash_with(closure_renamed, "renamed")
    );
}

#[test]
fn body_hash_is_16_hex() {
    let h = hash_with("def f():\n    pass\n", "f");
    assert_eq!(h.len(), 16);
    assert!(h.chars().all(|c| c.is_ascii_hexdigit()));
}

// --- structure contract ---

fn measure(src: &str) -> (FileMeasure, ScopeIndex) {
    let mut fm = FileMeasure::new("pkg/a.py");
    let idx = measure_structure(&mut fm, src);
    (fm, idx)
}

#[test]
fn file_lines_counts_split_lines() {
    let (fm, _) = measure("def f():\n    pass\n");
    assert_eq!(fm.metrics.get("FILE_LINES"), Some(&2));
    assert_eq!(fm.lines.len(), 2);
}

#[test]
fn qualname_dedupes_repeated_defs() {
    let (fm, _) = measure("def f():\n    pass\n\ndef f():\n    pass\n");
    assert!(fm.units.contains_key("f"));
    assert!(fm.units.contains_key("f#2"));
    assert_eq!(fm.units.get("f").unwrap().line, 1);
    assert_eq!(fm.units.get("f#2").unwrap().line, 4);
}

#[test]
fn nested_func_parent_and_lines_adjusted() {
    let src = "def outer():\n    def inner():\n        pass\n    return inner\n";
    let (fm, _) = measure(src);
    let outer = fm.units.get("outer").unwrap();
    let inner = fm.units.get("outer.inner").unwrap();
    assert_eq!(inner.parent.as_deref(), Some("outer"));
    assert_eq!(outer.parent, None);
    assert_eq!(inner.metrics.get("FUNC_LINES"), Some(&2));
    assert_eq!(outer.metrics.get("FUNC_LINES"), Some(&2));
    assert_eq!(outer.end_line, Some(4));
    assert_eq!(inner.end_line, Some(3));
}

#[test]
fn class_has_no_metrics_but_has_span_and_hash() {
    let (fm, idx) = measure("class C:\n    x = 1\n");
    let unit = fm.units.get("C").unwrap();
    assert!(unit.metrics.is_empty());
    assert_eq!(unit.line, 1);
    assert_eq!(unit.end_line, Some(2));
    assert_eq!(unit.parent, None);
    assert_eq!(unit.body_hash.len(), 16);
    assert_eq!(idx.scope(1), "C");
    assert_eq!(idx.scope(2), "C");
}

#[test]
fn decorator_span_starts_at_decorator() {
    let (fm, idx) = measure("@deco\ndef f():\n    pass\n");
    let unit = fm.units.get("f").unwrap();
    assert_eq!(unit.line, 2);
    assert_eq!(unit.end_line, Some(3));
    assert_eq!(idx.scope(1), "f");
    assert_eq!(idx.scope(2), "f");
    assert_eq!(idx.scope(3), "f");
}

#[test]
fn async_def_is_a_func() {
    let (fm, _) = measure("async def f():\n    pass\n");
    let unit = fm.units.get("f").unwrap();
    assert_eq!(unit.metrics.get("FUNC_LINES"), Some(&2));
    assert_eq!(unit.metrics.get("NESTING"), Some(&0));
}

#[test]
fn scope_picks_innermost_and_module() {
    let src = "x = 1\ndef outer():\n    def inner():\n        pass\n    return inner\n";
    let (_, idx) = measure(src);
    assert_eq!(idx.scope(1), MODULE_SCOPE);
    assert_eq!(idx.scope(2), "outer");
    assert_eq!(idx.scope(3), "outer.inner");
    assert_eq!(idx.scope(4), "outer.inner");
    assert_eq!(idx.scope(5), "outer");
}

#[test]
fn scope_prefers_smallest_span() {
    let idx = ScopeIndex::new(vec![
        Span::new(1, 10, "outer"),
        Span::new(1, 3, "inner"),
    ]);
    assert_eq!(idx.scope(2), "inner");
    assert_eq!(idx.scope(5), "outer");
}

#[test]
fn nesting_metric_recorded() {
    let (fm, _) = measure(&else_if(3, false));
    assert_eq!(fm.units.get("f").unwrap().metrics.get("NESTING"), Some(&3));
    let (fm2, _) = measure(&elif_chain(3));
    assert_eq!(fm2.units.get("f").unwrap().metrics.get("NESTING"), Some(&1));
}
