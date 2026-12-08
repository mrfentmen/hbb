//! Parity oracles for `scripts/code_health/py_rules_sqlite.py` @ a6d60ed.
//! Covers the red/green shapes from
//! `tests/scripts/test_code_health_sqlite_rule.py::test_untracked_state_connect_shapes`.

use hermes_tools::py_rules_sqlite::untracked_state_connects;
use std::collections::HashSet;

fn flagged(src: &str) -> bool {
    !untracked_state_connects(src).is_empty()
}

fn hits(src: &str) -> Vec<usize> {
    untracked_state_connects(src)
}

#[test]
fn direct_state_db_string_is_flagged() {
    assert!(flagged("import sqlite3\nsqlite3.connect('state.db')\n"));
}

#[test]
fn state_db_inside_expression_is_flagged() {
    assert!(flagged(
        "import sqlite3\nsqlite3.connect(str(home / 'state.db'), timeout=1)\n"
    ));
}

#[test]
fn aliased_import_param_containing_state_db_is_flagged() {
    assert!(flagged(
        "import sqlite3 as s\ndef f(state_db_path):\n    return s.connect(state_db_path)\n"
    ));
}

#[test]
fn from_import_attribute_containing_state_db_is_flagged() {
    assert!(flagged(
        "from sqlite3 import connect\ndef f(self):\n    connect(self._state_db)\n"
    ));
}

#[test]
fn read_only_db_uri_helper_is_flagged() {
    assert!(flagged(
        "import sqlite3\ndef f(p):\n    return sqlite3.connect(read_only_db_uri(p), uri=True)\n"
    ));
}

#[test]
fn database_keyword_with_state_db_is_flagged() {
    assert!(flagged(
        "import sqlite3\nsqlite3.connect(database=f'file:{home}/state.db?mode=ro', uri=True)\n"
    ));
}

#[test]
fn nested_connect_inside_closing_is_flagged() {
    assert!(flagged(
        "import sqlite3, contextlib\nwith contextlib.closing(sqlite3.connect('state.db')) as c:\n    pass\n"
    ));
}

#[test]
fn local_bound_from_state_db_is_flagged() {
    assert!(flagged(
        "import sqlite3\ndef f(home):\n    db_path = home / 'state.db'\n    sqlite3.connect(str(db_path))\n"
    ));
}

#[test]
fn transitive_taint_through_resolve_is_flagged() {
    assert!(flagged(
        "import sqlite3\ndef f(home):\n    a = home / 'state.db'\n    b = a.resolve()\n    sqlite3.connect(b.as_uri() + '?mode=ro', uri=True)\n"
    ));
}

#[test]
fn outer_scope_binding_taints_inner_call() {
    assert!(flagged(
        "import sqlite3\ndb = HOME / 'state.db'\ndef f():\n    sqlite3.connect(db)\n"
    ));
}

#[test]
fn class_body_binding_taints_its_method() {
    assert!(flagged(
        "import sqlite3\nclass C:\n    db = HOME / 'state.db'\n    def f(self):\n        sqlite3.connect(db)\n"
    ));
}

#[test]
fn class_binding_does_not_taint_sibling_function() {
    assert!(!flagged(
        "import sqlite3\nclass C:\n    db = HOME / 'state.db'\ndef g(db):\n    sqlite3.connect(db)\n"
    ));
}

#[test]
fn memory_database_is_clean() {
    assert!(!flagged("import sqlite3\nsqlite3.connect(':memory:')\n"));
}

#[test]
fn other_database_is_clean() {
    assert!(!flagged(
        "import sqlite3\nsqlite3.connect(str(home / 'kanban.db'))\n"
    ));
}

#[test]
fn generic_path_param_is_clean() {
    assert!(!flagged(
        "import sqlite3\ndef f(path):\n    return sqlite3.connect(str(path))\n"
    ));
}

#[test]
fn tracked_helper_plumbing_is_clean() {
    assert!(!flagged(
        "import sqlite3\nconnect_tracked(state_db, connect_fn=sqlite3.connect)\n"
    ));
    assert!(!flagged(
        "import sqlite3\ndef f():\n    return _connect_tracked_db(state_db_path, timeout=1)\n"
    ));
}

#[test]
fn local_helper_sharing_connect_name_is_clean() {
    assert!(!flagged(
        "def connect(x):\n    return x\nconnect('state.db')\n"
    ));
}

#[test]
fn taint_does_not_leak_into_sibling_scope() {
    assert!(!flagged(
        "import sqlite3\ndef f(h):\n    p = h / 'state.db'\ndef g(p):\n    sqlite3.connect(p)\n"
    ));
}

#[test]
fn flagged_line_number_points_at_connect() {
    assert_eq!(
        hits("import sqlite3\nsqlite3.connect('state.db')\n"),
        vec![2]
    );
}

#[test]
fn names_state_helpers_match_upstream() {
    use hermes_tools::py_rules_sqlite::names_state;
    let empty: HashSet<String> = HashSet::new();
    assert!(names_state("'state.db'", &empty));
    assert!(names_state("state_db_path", &empty));
    assert!(names_state("self._state_db", &empty));
    assert!(names_state("read_only_db_uri(p)", &empty));
    assert!(!names_state("str(path)", &empty));
    assert!(!names_state("':memory:'", &empty));
    let mut tainted = HashSet::new();
    tainted.insert("db_path".to_string());
    assert!(names_state("str(db_path)", &tainted));
    assert!(!names_state("str(other)", &tainted));
}
