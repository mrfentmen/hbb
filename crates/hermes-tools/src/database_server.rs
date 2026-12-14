//! Read-only SQLite MCP server template, ported from
//! `optional-skills/mcp/fastmcp/templates/database_server.py` @ a6d60ed
//! (77 LOC).
//!
//! Upstream exposes three FastMCP tools over a read-only SQLite connection:
//! `list_tables`, `describe_table(table_name)`, and `query(sql, limit)`.
//! This module owns the request/validation layer 1:1 plus the real
//! execution path: `rusqlite` is already a `hermes-tools` dependency, so no
//! executor seam is needed.
//!
//! DOCUMENTED DIVERGENCES:
//! - Upstream opens `sqlite3.connect(f"file:{DATABASE_PATH}?mode=ro",
//!   uri=True)`; here [`open_readonly`] uses
//!   `OpenFlags::SQLITE_OPEN_READ_ONLY` on the plain path. Same observable
//!   guarantee (no write, missing file errors instead of creating one)
//!   without URI-escaping the path.
//! - Upstream rows are `dict(zip(columns, row))` with raw sqlite3 values
//!   (bytes stay bytes). Here values map Null/Integer/Real/Text/Blob to
//!   JSON null/number/number/string/lossy-string, matching the
//!   `hermes-state` `row_to_value` precedent.
//! - `serde_json` is built with `preserve_order`, so each row object keeps
//!   column order like the upstream dict.
//! - `SQLITE_MAX_ROWS` parse failure is a typed [`DatabaseServerError`];
//!   upstream `int(os.getenv(...))` raises `ValueError`.

use rusqlite::{Connection, OpenFlags};
use serde_json::{json, Map, Value};

/// Env var for the database path. Default `./app.db` upstream.
pub const SQLITE_PATH_ENV: &str = "SQLITE_PATH";
/// Env var for the row cap. Default `200` upstream.
pub const SQLITE_MAX_ROWS_ENV: &str = "SQLITE_MAX_ROWS";
/// Default database path when `SQLITE_PATH` is unset.
pub const DEFAULT_DATABASE_PATH: &str = "./app.db";
/// Default row cap when `SQLITE_MAX_ROWS` is unset.
pub const DEFAULT_MAX_ROWS: usize = 200;
/// Default `query` limit (upstream `limit: int = 50`).
pub const DEFAULT_QUERY_LIMIT: i64 = 50;

/// Exact upstream introspection query: user tables only, name-ordered.
pub const LIST_TABLES_SQL: &str = "SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%' ORDER BY name";

/// Typed failures. Message strings match upstream `ValueError` text where
/// upstream has one, so callers can match on the variant, never the text.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum DatabaseServerError {
    /// Upstream `ValueError("Only SELECT queries are allowed")`.
    #[error("Only SELECT queries are allowed")]
    NonSelect,
    /// Upstream `ValueError("Invalid table name")`.
    #[error("Invalid table name")]
    InvalidTableName,
    /// Upstream `int(os.getenv("SQLITE_MAX_ROWS"))` raising `ValueError`.
    /// Carries the offending raw value only.
    #[error("invalid SQLITE_MAX_ROWS: {0}")]
    InvalidMaxRows(String),
    /// SQLite failure. Carries the message only, never the SQL text.
    #[error("sqlite error: {0}")]
    Sqlite(String),
}

impl From<rusqlite::Error> for DatabaseServerError {
    fn from(err: rusqlite::Error) -> Self {
        Self::Sqlite(err.to_string())
    }
}

/// Resolve the database path: env value when set, else `./app.db`.
pub fn database_path_from_env(raw: Option<&str>) -> &str {
    raw.unwrap_or(DEFAULT_DATABASE_PATH)
}

/// Parse a `SQLITE_MAX_ROWS` value. Empty string is invalid (upstream
/// `int("")` raises).
pub fn parse_max_rows(raw: &str) -> Result<usize, DatabaseServerError> {
    raw.parse::<usize>()
        .map_err(|_| DatabaseServerError::InvalidMaxRows(raw.to_string()))
}

/// Resolve the row cap: env value when set, else 200.
pub fn max_rows_from_env(raw: Option<&str>) -> Result<usize, DatabaseServerError> {
    match raw {
        None => Ok(DEFAULT_MAX_ROWS),
        Some(value) => parse_max_rows(value),
    }
}

/// Upstream `TABLE_NAME_RE = ^[A-Za-z_][A-Za-z0-9_]*$` as a predicate.
pub fn is_valid_table_name(name: &str) -> bool {
    let mut chars = name.chars();
    match chars.next() {
        Some(first) if first.is_ascii_alphabetic() || first == '_' => (),
        _ => return false,
    }
    name.chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Upstream `_validate_table_name`: return the name or raise.
pub fn validate_table_name(name: &str) -> Result<String, DatabaseServerError> {
    if is_valid_table_name(name) {
        Ok(name.to_string())
    } else {
        Err(DatabaseServerError::InvalidTableName)
    }
}

/// Upstream `_reject_mutation`: only statements whose stripped lowercase
/// form starts with `select` pass. The prefix check is intentionally naive
/// (1:1 with upstream).
pub fn reject_mutation(sql: &str) -> Result<(), DatabaseServerError> {
    if sql.trim().to_lowercase().starts_with("select") {
        Ok(())
    } else {
        Err(DatabaseServerError::NonSelect)
    }
}

/// Upstream `safe_limit = max(0, min(limit, MAX_ROWS))`.
pub fn clamp_limit(limit: i64, max_rows: usize) -> usize {
    let cap = i64::try_from(max_rows).unwrap_or(i64::MAX);
    limit.max(0).min(cap) as usize
}

/// Upstream `f"SELECT * FROM ({sql.strip().rstrip(';')}) LIMIT {safe_limit}"`.
pub fn build_wrapped_sql(sql: &str, safe_limit: usize) -> String {
    let inner = sql.trim().trim_end_matches(';');
    format!("SELECT * FROM ({inner}) LIMIT {safe_limit}")
}

/// One `PRAGMA table_info` row. Keys match the upstream dict
/// (`cid`, `name`, `type`, `notnull`, `default`, `pk`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ColumnInfo {
    pub cid: i64,
    pub name: String,
    pub col_type: String,
    pub notnull: bool,
    pub default_value: Option<String>,
    pub pk: bool,
}

impl ColumnInfo {
    /// Upstream dict shape for this column.
    pub fn to_json_value(&self) -> Value {
        let mut obj = Map::new();
        obj.insert("cid".to_string(), json!(self.cid));
        obj.insert("name".to_string(), json!(self.name));
        obj.insert("type".to_string(), json!(self.col_type));
        obj.insert("notnull".to_string(), json!(self.notnull));
        obj.insert(
            "default".to_string(),
            self.default_value
                .clone()
                .map_or(Value::Null, Value::String),
        );
        obj.insert("pk".to_string(), json!(self.pk));
        Value::Object(obj)
    }
}

/// Upstream `query` return: `{"limit": ..., "columns": ..., "rows": ...}`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueryResult {
    pub limit: usize,
    pub columns: Vec<String>,
    pub rows: Vec<Map<String, Value>>,
}

impl QueryResult {
    /// Upstream dict shape for this result.
    pub fn to_json_value(&self) -> Value {
        json!({
            "limit": self.limit,
            "columns": self.columns,
            "rows": self.rows,
        })
    }
}

fn sqlite_value_to_json(value: rusqlite::types::ValueRef<'_>) -> Value {
    match value {
        rusqlite::types::ValueRef::Null => Value::Null,
        rusqlite::types::ValueRef::Integer(n) => json!(n),
        rusqlite::types::ValueRef::Real(f) => json!(f),
        rusqlite::types::ValueRef::Text(t) => {
            Value::String(String::from_utf8_lossy(t).into_owned())
        }
        rusqlite::types::ValueRef::Blob(b) => {
            Value::String(String::from_utf8_lossy(b).into_owned())
        }
    }
}

/// Open a database read-only. A missing file errors; it is never created.
pub fn open_readonly(path: &str) -> Result<Connection, DatabaseServerError> {
    Ok(Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY,
    )?)
}

/// Upstream `list_tables`: user tables only, name-ordered.
pub fn list_tables(conn: &Connection) -> Result<Vec<String>, DatabaseServerError> {
    let mut stmt = conn.prepare(LIST_TABLES_SQL)?;
    let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
    let mut tables = Vec::new();
    for name in rows {
        tables.push(name?);
    }
    Ok(tables)
}

/// Upstream `describe_table`: `PRAGMA table_info` rows as [`ColumnInfo`].
pub fn describe_table(
    conn: &Connection,
    table_name: &str,
) -> Result<Vec<ColumnInfo>, DatabaseServerError> {
    let safe = validate_table_name(table_name)?;
    let pragma = format!("PRAGMA table_info({safe})");
    let mut stmt = conn.prepare(&pragma)?;
    let rows = stmt.query_map([], |row| {
        let default_raw: Option<rusqlite::types::Value> = row.get(4)?;
        let default_value = match default_raw {
            None => None,
            Some(rusqlite::types::Value::Null) => None,
            Some(rusqlite::types::Value::Integer(n)) => Some(n.to_string()),
            Some(rusqlite::types::Value::Real(f)) => Some(f.to_string()),
            Some(rusqlite::types::Value::Text(s)) => Some(s),
            Some(rusqlite::types::Value::Blob(b)) => {
                Some(String::from_utf8_lossy(&b).into_owned())
            }
        };
        Ok(ColumnInfo {
            cid: row.get(0)?,
            name: row.get(1)?,
            col_type: row.get(2)?,
            notnull: row.get::<_, i64>(3)? != 0,
            default_value,
            pk: row.get::<_, i64>(5)? != 0,
        })
    })?;
    let mut columns = Vec::new();
    for column in rows {
        columns.push(column?);
    }
    Ok(columns)
}

/// Upstream `query`: reject non-SELECT, clamp the limit, wrap the SQL so
/// the cap always applies, and return columns plus row objects.
pub fn query(
    conn: &Connection,
    sql: &str,
    limit: i64,
    max_rows: usize,
) -> Result<QueryResult, DatabaseServerError> {
    reject_mutation(sql)?;
    let safe_limit = clamp_limit(limit, max_rows);
    let wrapped = build_wrapped_sql(sql, safe_limit);
    let mut stmt = conn.prepare(&wrapped)?;
    let columns: Vec<String> = stmt.column_names().iter().map(|s| s.to_string()).collect();
    let rows = stmt.query_map([], |row| {
        let mut obj = Map::new();
        for (index, name) in columns.iter().enumerate() {
            obj.insert(name.clone(), sqlite_value_to_json(row.get_ref(index)?));
        }
        Ok(obj)
    })?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(QueryResult {
        limit: safe_limit,
        columns,
        rows: out,
    })
}

/// Open `path` read-only and list user tables.
pub fn list_tables_at(path: &str) -> Result<Vec<String>, DatabaseServerError> {
    let conn = open_readonly(path)?;
    list_tables(&conn)
}

/// Open `path` read-only and describe one table.
pub fn describe_table_at(
    path: &str,
    table_name: &str,
) -> Result<Vec<ColumnInfo>, DatabaseServerError> {
    validate_table_name(table_name)?;
    let conn = open_readonly(path)?;
    describe_table(&conn, table_name)
}

/// Open `path` read-only and run a capped SELECT.
pub fn query_at(
    path: &str,
    sql: &str,
    limit: i64,
    max_rows: usize,
) -> Result<QueryResult, DatabaseServerError> {
    reject_mutation(sql)?;
    let conn = open_readonly(path)?;
    query(&conn, sql, limit, max_rows)
}
