//! Transcript rescue for a store replaced under a live process: pending
//! messages go to a JSONL file instead.
//!
//! PARITY: `session_rescue.py` @ a6d60ed (whole module, 23 lines).

use std::fs::OpenOptions;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

/// Append pending messages to `<sessions_dir>/<id>.jsonl`, returning the path,
/// or `None` when there is no session id or no messages.
///
/// PARITY: `divert_session_transcript_jsonl` — the upstream `make_user_dir`
/// call is `mkdir(parents=True, exist_ok=True)` with its 0777/umask default;
/// IO exceptions propagate instead of being turned into a successful-looking
/// `None`.
pub fn divert_session_transcript_jsonl(
    session_id: &str,
    messages: &[Value],
    sessions_dir: &Path,
) -> io::Result<Option<PathBuf>> {
    let session_id = session_id.trim();
    if session_id.is_empty() || messages.is_empty() {
        return Ok(None);
    }

    make_user_dir(sessions_dir)?;
    let path = sessions_dir.join(format!("{session_id}.jsonl"));
    let mut handle = OpenOptions::new().create(true).append(true).open(&path)?;
    for message in messages {
        if message.is_null() {
            continue;
        }
        let record = match message {
            Value::Object(_) => message.clone(),
            Value::String(content) => json!({ "content": content }),
            other => json!({ "content": other.to_string() }),
        };
        let line = serde_json::to_string(&record)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        writeln!(handle, "{line}")?;
    }
    Ok(Some(path))
}

/// Create a directory (`parents=True, exist_ok=True`).
///
/// PARITY: `hermes_dir_acl.make_user_dir` off Windows and unelevated — the
/// default 0777 mode filtered through the process umask, not a forced 0700.
fn make_user_dir(path: &Path) -> io::Result<()> {
    std::fs::create_dir_all(path)
}
