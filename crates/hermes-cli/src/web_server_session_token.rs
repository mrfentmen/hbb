//! The dashboard session token: where its value comes from.
//!
//! PARITY: `hermes_cli/web_server_session_token.py` @ a6d60ed (whole
//! module). The desktop shell mints the token via
//! `HERMES_DASHBOARD_SESSION_TOKEN`; a `"file:<path>"` value instead
//! names a file to read it from (the Nix modules render
//! `backend.sessionTokenFile` this way, so a path — not a secret — sits
//! in the service environment). With no variable, a fresh token is
//! minted per server start. It dies with the process and is injected
//! into the SPA HTML so only the web UI can use it.

use std::path::Path;

/// Why resolving the session token failed.
///
/// PARITY: the two `SystemExit`s upstream (unreadable / empty token
/// file). Callers at process start turn this into process exit.
#[derive(Debug, Clone, PartialEq)]
pub enum SessionTokenError {
    UnreadableFile { path: String, error: String },
    EmptyFile { path: String },
}

impl std::fmt::Display for SessionTokenError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SessionTokenError::UnreadableFile { path, error } => write!(
                f,
                "HERMES_DASHBOARD_SESSION_TOKEN names an unreadable token file ({path}): {error}"
            ),
            SessionTokenError::EmptyFile { path } => write!(
                f,
                "HERMES_DASHBOARD_SESSION_TOKEN names an empty token file ({path})"
            ),
        }
    }
}

impl std::error::Error for SessionTokenError {}

/// One `secrets.token_urlsafe(32)` draw: 32 random bytes, urlsafe
/// base64, padding stripped (upstream behaviour).
///
/// `rand` is already a hermes-cli dependency.
pub fn mint_token() -> String {
    use rand::RngCore;
    let mut bytes = [0u8; 32];
    rand::thread_rng().fill_bytes(&mut bytes);
    urlsafe_b64(&bytes)
}

fn urlsafe_b64(bytes: &[u8]) -> String {
    use base64::Engine;
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

/// Resolve the session token from the environment value.
///
/// PARITY: `resolve_session_token` — empty/unset mints a fresh token;
/// `file:<path>` reads the file (utf-8-sig, stripped; unreadable or
/// empty is a fatal error, never a silent fresh token, which would
/// desync the shell that holds the file's token); anything else is the
/// token itself.
pub fn resolve_session_token(env_token: Option<&str>) -> Result<String, SessionTokenError> {
    let Some(env_token) = env_token.filter(|t| !t.is_empty()) else {
        return Ok(mint_token());
    };
    let Some(token_file) = env_token.strip_prefix("file:") else {
        return Ok(env_token.to_string());
    };
    let raw = std::fs::read(token_file).map_err(|e| SessionTokenError::UnreadableFile {
        path: token_file.to_string(),
        error: e.to_string(),
    })?;
    let text = decode_utf8_sig(&raw).map_err(|e| SessionTokenError::UnreadableFile {
        path: token_file.to_string(),
        error: e,
    })?;
    let token = text.trim();
    if token.is_empty() {
        return Err(SessionTokenError::EmptyFile {
            path: token_file.to_string(),
        });
    }
    Ok(token.to_string())
}

fn decode_utf8_sig(bytes: &[u8]) -> Result<String, String> {
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    String::from_utf8(bytes.to_vec()).map_err(|e| e.to_string())
}

/// Resolve from the process environment (the entry point `web_server`
/// calls at startup). The read failure message matches upstream's
/// `SystemExit` text.
pub fn resolve_session_token_from_env() -> Result<String, SessionTokenError> {
    let env = std::env::var("HERMES_DASHBOARD_SESSION_TOKEN").ok();
    resolve_session_token(env.as_deref())
}

/// Path of a token file named inside an env value, if any (for status
/// surfaces that must not print the token itself).
pub fn token_file_path(env_token: &str) -> Option<&Path> {
    env_token
        .strip_prefix("file:")
        .map(Path::new)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_env_value_is_the_token() {
        assert_eq!(resolve_session_token(Some("abc123")).unwrap(), "abc123");
    }

    #[test]
    fn unset_or_empty_mints_fresh_urlsafe_tokens() {
        let a = resolve_session_token(None).unwrap();
        let b = resolve_session_token(Some("")).unwrap();
        assert_ne!(a, b);
        // 32 bytes -> 43 urlsafe chars, no padding.
        assert_eq!(a.len(), 43);
        assert!(a.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_'));
    }

    #[test]
    fn file_value_reads_and_strips_bom_and_whitespace() {
        let dir = std::env::temp_dir().join(format!("hbb-token-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("token.txt");
        let mut bytes = b"\xef\xbb\xbf".to_vec();
        bytes.extend_from_slice(b"  file-token\n");
        std::fs::write(&file, bytes).unwrap();
        let value = format!("file:{}", file.display());
        assert_eq!(resolve_session_token(Some(&value)).unwrap(), "file-token");
        assert_eq!(
            token_file_path(&value).map(|p| p == file.as_path()),
            Some(true)
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn unreadable_and_empty_token_files_are_fatal_not_fresh() {
        let missing = "/nonexistent-hbb/token";
        let err = resolve_session_token(Some(&format!("file:{missing}"))).unwrap_err();
        assert!(err.to_string().contains("unreadable token file"));
        assert!(err.to_string().contains(missing));

        let dir = std::env::temp_dir().join(format!("hbb-token-empty-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("empty.txt");
        std::fs::write(&file, "  \n").unwrap();
        let err = resolve_session_token(Some(&format!("file:{}", file.display()))).unwrap_err();
        assert_eq!(
            err,
            SessionTokenError::EmptyFile {
                path: file.display().to_string()
            }
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
