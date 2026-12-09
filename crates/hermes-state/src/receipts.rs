//! The receipt-stream reads the owner makes outside any receipted
//! write, before it serves a worker request.
//!
//! PARITY: `persistence/workers/receipts.py` @ a6d60ed (whole module —
//! a `Protocol`, so the port is the trait and its documented contract).
//!
//! Only a compression publication moves a worker to another session,
//! and its receipt is the one that records the move
//! (`worker_assignment`: the parent it left and the child it moved
//! to). Both reads follow that record; neither takes an epoch nor
//! writes.

use std::collections::BTreeMap;

use serde_json::Value;

use crate::fences::ExecutionGeneration;

/// `SessionId` (upstream `persistence/core/identity.py`:
/// `SessionId = NewType("SessionId", str)`).
pub type SessionId = String;

/// `WorkerExecutionId`: the identity upstream's workers executions
/// module mints; the receipt reads compare/compare nothing about it
/// today beyond matching the recorded execution.
pub type WorkerExecutionId = String;

/// `JsonValue` mapping payload of a publication (upstream
/// `Mapping[str, JsonValue]`).
pub type JsonMap = BTreeMap<String, Value>;

/// The receipt-stream reads of the worker repository.
///
/// PARITY: `WorkerReceiptReads`.
pub trait WorkerReceiptReads {
    /// The session the execution's claim is bound to: the parent
    /// recorded by its lowest-sequence publication receipt, else
    /// `session_id` unchanged. Nothing is validated.
    fn claim_origin(&self, execution_id: &WorkerExecutionId, session_id: &SessionId) -> SessionId;

    /// The session a worker request addresses. Any `operation` other
    /// than `compression.publish` answers `session_id` without
    /// reading. For a publication, `operation` and `payload` are
    /// digest inputs only: when the receipt at `sequence` has the
    /// same digest and recorded a move from `session_id`, the
    /// worker's current session is resolved instead; then the
    /// assignment check runs (no such execution `not_found`, another
    /// session `permission_denied`, a generation other than the
    /// row's or the session's `stale_generation`) and the resolved
    /// session is returned.
    ///
    /// The refusal codes are the store lane's `AuthorityRefusal`
    /// taxonomy; this seam returns the resolved session or the
    /// refusal code string.
    fn publication_target(
        &self,
        execution_id: &WorkerExecutionId,
        session_id: &SessionId,
        generation: ExecutionGeneration,
        sequence: i64,
        operation: &str,
        payload: &JsonMap,
    ) -> Result<SessionId, String>;
}

/// The one operation that can address the worker's moved-to session.
///
/// PARITY: the `"compression.publish"` literal `publication_target`
/// branches on; every other operation echoes `session_id` unread.
pub const COMPRESSION_PUBLISH: &str = "compression.publish";

/// Echo used for a non-publication operation: `session_id` without
/// reading any receipt.
///
/// PARITY: `publication_target`'s first branch.
pub fn publication_target_unread(operation: &str, session_id: &SessionId) -> Option<SessionId> {
    if operation == COMPRESSION_PUBLISH {
        None
    } else {
        Some(session_id.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct FakeReads {
        origin: Option<String>,
        resolved: Option<String>,
    }

    impl WorkerReceiptReads for FakeReads {
        fn claim_origin(&self, _execution_id: &WorkerExecutionId, session_id: &SessionId) -> SessionId {
            self.origin.clone().unwrap_or_else(|| session_id.clone())
        }
        fn publication_target(
            &self,
            _execution_id: &WorkerExecutionId,
            session_id: &SessionId,
            _generation: ExecutionGeneration,
            _sequence: i64,
            operation: &str,
            _payload: &JsonMap,
        ) -> Result<SessionId, String> {
            if let Some(echo) = publication_target_unread(operation, session_id) {
                return Ok(echo);
            }
            self.resolved.clone().ok_or_else(|| "not_found".to_string())
        }
    }

    #[test]
    fn claim_origin_echoes_addressed_session_without_publication() {
        let reads = FakeReads {
            origin: None,
            resolved: None,
        };
        assert_eq!(reads.claim_origin(&"exec-1".into(), &"sess-a".into()), "sess-a");
    }

    #[test]
    fn claim_origin_follows_recorded_parent() {
        let reads = FakeReads {
            origin: Some("sess-parent".into()),
            resolved: None,
        };
        // Addressed at the child (or any id), the claim stays bound
        // to the recorded parent.
        assert_eq!(
            reads.claim_origin(&"exec-1".into(), &"sess-child".into()),
            "sess-parent"
        );
    }

    #[test]
    fn non_publication_operation_echoes_without_reading() {
        let reads = FakeReads {
            origin: None,
            resolved: Some("sess-child".into()),
        };
        let payload = JsonMap::new();
        assert_eq!(
            reads.publication_target(
                &"exec-1".into(),
                &"sess-a".into(),
                ExecutionGeneration::new(0),
                2,
                "worker.usage",
                &payload
            ),
            Ok("sess-a".to_string())
        );
        assert_eq!(publication_target_unread("anything", &"s".into()), Some("s".to_string()));
        assert_eq!(publication_target_unread(COMPRESSION_PUBLISH, &"s".into()), None);
    }

    #[test]
    fn publication_without_receipt_is_not_found() {
        let reads = FakeReads {
            origin: None,
            resolved: None,
        };
        let payload = JsonMap::new();
        assert_eq!(
            reads.publication_target(
                &"exec-1".into(),
                &"sess-a".into(),
                ExecutionGeneration::new(0),
                2,
                COMPRESSION_PUBLISH,
                &payload
            ),
            Err("not_found".to_string())
        );
    }
}
