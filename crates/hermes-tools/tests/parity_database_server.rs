//! Parity oracles for
//! `optional-skills/mcp/fastmcp/templates/database_server.py` @ a6d60ed.
//! Upstream ships no tests for the template; every assertion below pins the
//! template's observable behavior 1:1. Executable checks deferred to CI
//! (agent execution disabled).

use hermes_tools::database_server::{
    build_wrapped_sql, clamp_limit, database_path_from_env, describe_table, is_valid_table_name,
    list_tables, max_rows_from_env, open_readonly, parse_max_rows, query, reject_mutation,
    validate_table_name, DatabaseServerError, DEFAULT_DATABASE_PATH, DEFAULT_MAX_ROWS,
    SQLITE_MAX_ROWS_ENV, SQLITE_PATH_ENV,
};
use rusqlite::Connection;

fn memory_db() -> Connection {
    let conn = Connection::open_in_memory().expect("in-memory db");
    conn.execute_batch(
        "CREATE TABLE widgets (id INTEGER PRIMARY KEY, name TEXT NOT NULL DEFAULT 'unnamed', price REAL);
         CREATE TABLE users (id INTEGER PRIMARY KEY AUTOINCREMENT, email TEXT NOT NULL);
         INSERT INTO widgets (id, name, price) VALUES (1, 'gear', 2.5), (2, 'bolt', NULL);
         INSERT INTO users (email) VALUES ('a@example.com'), ('b@example.com'), ('c@example.com');",
    )
    .expect("fixture");
    conn
}

#[test]
fn env_defaults_match_upstream() {
    assert_eq!(SQLITE_PATH_ENV, "SQLITE_PATH");
    assert_eq!(SQLITE_MAX_ROWS_ENV, "SQLITE_MAX_ROWS");
    assert_eq!(DEFAULT_DATABASE_PATH, "./app.db");
    assert_eq!(DEFAULT_MAX_ROWS, 200);
    assert_eq!(database_path_from_env(None), "./app.db");
    assert_eq!(database_path_from_env(Some("/tmp/x.db")), "/tmp/x.db");
    assert_eq!(max_rows_from_env(None).expect("default"), 200);
    assert_eq!(max_rows_from_env(Some("50")).expect("parsed"), 50);
}

#[test]
fn invalid_max_rows_is_typed() {
    for raw in ["", "abc", "-1", "12.5"] {
        assert_eq!(
            parse_max_rows(raw),
            Err(DatabaseServerError::InvalidMaxRows(raw.to_string())),
            "raw={raw:?}"
        );
    }
}

#[test]
fn only_select_passes_mutation_guard() {
    for allowed in [
        "SELECT 1",
        "  select * from widgets",
        "Select id FROM users LIMIT 1;",
    ] {
        assert!(reject_mutation(allowed).is_ok(), "sql={allowed:?}");
    }
    for denied in [
        "",
        "INSERT INTO users (email) VALUES ('x')",
        "UPDATE widgets SET price = 1",
        "DELETE FROM widgets",
        "DROP TABLE widgets",
        "PRAGMA table_info(widgets)",
        "WITH x AS (SELECT 1) SELECT * FROM x",
    ] {
        assert_eq!(
            reject_mutation(denied),
            Err(DatabaseServerError::NonSelect),
            "sql={denied:?}"
        );
    }
    assert_eq!(
        reject_mutation("INSERT INTO t VALUES (1)").unwrap_err().to_string(),
        "Only SELECT queries are allowed"
    );
}

#[test]
fn table_name_gate_matches_upstream_regex() {
    for valid in ["widgets", "_private", "A1", "a_b_C9"] {
        assert!(is_valid_table_name(valid), "name={valid:?}");
        assert_eq!(validate_table_name(valid).expect("valid"), valid);
    }
    for invalid in [
        "",
        "1abc",
        "has space",
        "has-hyphen",
        "quoted\"",
        "semi;colon",
        "schema.table",
    ] {
        assert!(!is_valid_table_name(invalid), "name={invalid:?}");
        assert_eq!(
            validate_table_name(invalid),
            Err(DatabaseServerError::InvalidTableName),
            "name={invalid:?}"
        );
    }
    assert_eq!(
        validate_table_name("bad;DROP").unwrap_err().to_string(),
        "Invalid table name"
    );
}

#[test]
fn limit_clamp_matches_max_zero_min() {
    assert_eq!(clamp_limit(50, 200), 50);
    assert_eq!(clamp_limit(500, 200), 200);
    assert_eq!(clamp_limit(-5, 200), 0);
    assert_eq!(clamp_limit(0, 200), 0);
    assert_eq!(clamp_limit(7, 3), 3);
}

#[test]
fn wrapped_sql_strips_semicolons_and_applies_cap() {
    assert_eq!(
        build_wrapped_sql("SELECT * FROM widgets;", 50),
        "SELECT * FROM (SELECT * FROM widgets) LIMIT 50"
    );
    assert_eq!(
        build_wrapped_sql("  SELECT 1;;;", 0),
        "SELECT * FROM (SELECT 1) LIMIT 0"
    );
}

#[test]
fn list_tables_orders_and_skips_sqlite_internals() {
    let conn = memory_db();
    assert_eq!(list_tables(&conn).expect("tables"), vec!["users", "widgets"]);
}

#[test]
fn describe_table_reports_columns_upstream_shape() {
    let conn = memory_db();
    let columns = describe_table(&conn, "widgets").expect("describe");
    assert_eq!(columns.len(), 3);
    assert_eq!(columns[0].name, "id");
    assert_eq!(columns[0].col_type, "INTEGER");
    assert!(!columns[0].notnull);
    assert!(columns[0].pk);
    assert_eq!(columns[1].name, "name");
    assert!(columns[1].notnull);
    assert!(!columns[1].pk);
    assert_eq!(columns[1].default_value.as_deref(), Some("'unnamed'"));
    // Upstream dict keys survive the port.
    let value = columns[1].to_json_value();
    assert_eq!(value.get("name").and_then(|v| v.as_str()), Some("name"));
    assert_eq!(value.get("type").and_then(|v| v.as_str()), Some("TEXT"));
    assert_eq!(
        value.get("notnull").and_then(|v| v.as_bool()),
        Some(true)
    );
    assert_eq!(value.get("pk").and_then(|v| v.as_bool()), Some(false));
    assert!(describe_table(&conn, "nope;DROP").is_err());
}

#[test]
fn query_returns_columns_rows_and_clamped_limit() {
    let conn = memory_db();
    let result = query(&conn, "SELECT id, name FROM widgets ORDER BY id", 50, 200).expect("query");
    assert_eq!(result.limit, 50);
    assert_eq!(result.columns, vec!["id", "name"]);
    assert_eq!(result.rows.len(), 2);
    assert_eq!(
        result.rows[0].get("name").and_then(|v| v.as_str()),
        Some("gear")
    );
    assert_eq!(
        result.rows[0].get("id").and_then(|v| v.as_i64()),
        Some(1)
    );
    // Null survives as JSON null, not a missing key.
    let prices = query(&conn, "SELECT price FROM widgets ORDER BY id", 50, 200).expect("query");
    assert!(prices.rows[1].get("price").unwrap().is_null());

    // Cap always applies via the wrapped LIMIT.
    let capped = query(&conn, "SELECT email FROM users ORDER BY email", 500, 2).expect("capped");
    assert_eq!(capped.limit, 2);
    assert_eq!(capped.rows.len(), 2);

    // Rejection happens before any SQL runs.
    assert_eq!(
        query(&conn, "DELETE FROM widgets", 50, 200).unwrap_err(),
        DatabaseServerError::NonSelect
    );
}

#[test]
fn readonly_open_never_creates_a_missing_file() {
    let dir = tempfile::tempdir().expect("tempdir");
    let missing = dir.path().join("no-such.db");
    let missing = missing.to_str().expect("utf8");
    assert!(open_readonly(missing).is_err());
    assert!(!dir.path().join("no-such.db").exists());
}
