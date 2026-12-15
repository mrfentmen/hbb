//! Path-component helpers shared by execution environment backends.
//!
//! PARITY: `terminal_backends/path_utils.py` @ a6d60ed — pure rename, no I/O.
//!
//! A persistent sandbox's host directory is named after the task id, and that
//! name becomes a Docker bind spec half or a plugin backend's writable overlay
//! directory. Every backend must use the same collision-safe mapping.

use sha2::{Digest, Sha256};

/// Maximum length of a generated sandbox directory name.
pub const SANDBOX_DIR_MAX_LEN: usize = 128;

const UNSAFE_REPLACEMENT: char = '_';
const HASH_LEN: usize = 12;

/// Bind-mountable directory name for `task_id`.
///
/// Already-safe names are returned verbatim so existing sandbox locations keep
/// resolving. Rewritten names carry a SHA-256 prefix because substitution alone
/// is not injective: `a:b` and `a_b` must not share state.
pub fn sanitize_task_id_for_path(task_id: &str) -> String {
    if task_id.is_empty() {
        return "default".to_string();
    }

    // Python's regex works on code points: one unsafe character -> one '_'.
    let cleaned: String = task_id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                UNSAFE_REPLACEMENT
            }
        })
        .collect();

    if cleaned == task_id
        && task_id.chars().count() <= SANDBOX_DIR_MAX_LEN
        && task_id != "."
        && task_id != ".."
        && !task_id.ends_with('.')
        && !task_id.ends_with(' ')
    {
        return task_id.to_string();
    }

    // hexdigest()[:12] is the first six bytes of the digest, in lower case.
    let digest = Sha256::digest(task_id.as_bytes());
    let hash: String = digest[..HASH_LEN / 2]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();

    let stem_len = SANDBOX_DIR_MAX_LEN - HASH_LEN - 1;
    let stem: String = cleaned.chars().take(stem_len).collect();
    let stem = stem.trim_matches(|c| c == '.' || c == '_');

    if stem.is_empty() {
        format!("task-{hash}")
    } else {
        format!("{stem}-{hash}")
    }
}
