//! Matrix sync-loop error classification.
//!
//! PARITY: `plugins/platforms/matrix/adapter_sync.py` @ a6d60ed. Upstream
//! classifies a `MatrixRequestError` by its `errcode` and `http_status`
//! attributes only; the sync loop ignores display text so a 5xx HTML page or
//! a timeout message that happens to contain "401"/"403" stays retryable.

/// The two structured fields upstream reads from a Matrix request error.
/// Display text is deliberately absent: it must never affect classification.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MatrixErrorSignal {
    pub errcode: Option<String>,
    pub http_status: Option<u16>,
}

/// True only for genuine auth failures that must stop the Matrix sync loop.
///
/// A permanent errcode wins on any status; otherwise 401/403 stop the loop.
/// Everything else — timeouts, dropped connections, 5xx, rate limits — retries.
pub fn is_permanent_matrix_auth_error(err: &MatrixErrorSignal) -> bool {
    if let Some(code) = err.errcode.as_deref() {
        let lowered = code.trim().to_ascii_lowercase();
        if matches!(
            lowered.as_str(),
            "m_unknown_token" | "m_missing_token" | "m_forbidden"
        ) {
            return true;
        }
    }
    matches!(err.http_status, Some(401 | 403))
}
