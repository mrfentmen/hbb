//! `--query-file`: the single-query transport that never passes through a shell.
//!
//! PARITY: hermes_cli/main_query_file.py @ a6d60ed (`_read_query_file`).
//! PORT SEAM: upstream mutates an argparse namespace and calls `sys.exit(2)`;
//! this port returns the query or a typed error whose message and exit code
//! match. The CLI owner applies the error to the process exit.

use std::fs;
use std::io::Read;

/// Upstream's `sys.exit(2)` for every `--query-file` refusal.
pub const QUERY_FILE_EXIT_CODE: i32 = 2;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QueryFileError {
    MutuallyExclusive,
    ReadFailed { path: String, detail: String },
    Empty(String),
}

/// The exact stderr line for a query-file refusal.
pub fn query_file_error_message(error: &QueryFileError) -> String {
    match error {
        QueryFileError::MutuallyExclusive => {
            "Error: -q/--query and --query-file are mutually exclusive".to_string()
        }
        QueryFileError::ReadFailed { path, detail } => {
            format!("Error: cannot read --query-file {path}: {detail}")
        }
        QueryFileError::Empty(path) => format!("Error: --query-file {path} is empty"),
    }
}

/// Read the single query from a file (or stdin via `-`).
pub fn read_query_file<R: Read>(
    query_file: Option<&str>,
    query: Option<&str>,
    stdin: &mut R,
) -> Result<Option<String>, QueryFileError> {
    let Some(path) = query_file.filter(|value| !value.is_empty()) else {
        return Ok(query.map(str::to_string));
    };
    if query.is_some_and(|value| !value.is_empty()) {
        return Err(QueryFileError::MutuallyExclusive);
    }
    let bytes = if path == "-" {
        let mut buffer = Vec::new();
        stdin
            .read_to_end(&mut buffer)
            .map_err(|error| QueryFileError::ReadFailed {
                path: path.to_string(),
                detail: error.to_string(),
            })?;
        buffer
    } else {
        fs::read(path).map_err(|error| QueryFileError::ReadFailed {
            path: path.to_string(),
            detail: error.to_string(),
        })?
    };
    let mut text = String::from_utf8_lossy(&bytes).into_owned();
    if let Some(stripped) = text.strip_prefix('\u{feff}') {
        text = stripped.to_string();
    }
    if text.trim().is_empty() {
        return Err(QueryFileError::Empty(path.to_string()));
    }
    Ok(Some(text))
}
